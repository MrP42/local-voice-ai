//! Leseschutz für Projektbestand, Bibliotheksfassung und Transportübergabe.
use super::dienst::{klasse_aus_text, ProjektDienst};
use super::herkunft::{besprechung_link, buch_id, buch_link, recherche_link, seite_link};
use super::tor::{klasse_wirksam, Projektbindung};
use super::tor_herkunft::Generation;
use super::zustand::{ProjekteZustand, Seitenbindung};
use crate::library_layout::Fingerabdruck;
use crate::llm_versand::{fehler::grund, VersandFehler};
use crate::managers::compliance::ComplianceProfile;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use tauri::{AppHandle, Manager};
use tokio::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};
use wai_projekte::Klasse;

// Reihenfolge: Ablageänderung, Versandsperre, Ablagesperre, Lauftabelle.
pub(super) static ABLAGE_AENDERUNG: RwLock<()> = RwLock::const_new(());
static SPERRE: RwLock<()> = RwLock::const_new(());
static FASSUNG: AtomicU64 = AtomicU64::new(0);
static APP: OnceLock<Option<AppHandle>> = OnceLock::new();

// Auch die Kommandozeile braucht das Profil, bevor die Projektverwaltung startet.
static PROFIL: OnceLock<(AppHandle, PathBuf)> = OnceLock::new();
static PROFILSTAND: AtomicU64 = AtomicU64::new(0);
static PROFILWECHSEL: AtomicU64 = AtomicU64::new(0);
static ONLINE_ABBRUCH: tokio::sync::Notify = tokio::sync::Notify::const_new();
static ONLINE_LESER: AtomicU64 = AtomicU64::new(0);

pub(crate) fn profil_installieren(app: &AppHandle) {
    if let Ok(pfad) = crate::portable::resolve_app_data(app, crate::settings::SETTINGS_STORE_PATH) {
        let _ = PROFIL.set((app.clone(), pfad));
    }
}

// Auch bei Timeout, Abbruch des Futures oder fehlgeschlagenem Speichern
// wieder freigeben. Mehrere gleichzeitig wartende Schreiber zählen einzeln.
struct Anmeldung;

impl Drop for Anmeldung {
    fn drop(&mut self) {
        PROFILWECHSEL.fetch_sub(1, Ordering::SeqCst);
    }
}

pub(crate) struct Profilwechsel {
    _guard: RwLockWriteGuard<'static, ()>,
    _anmeldung: Anmeldung,
}

/// Vor der Einstellungssperre aufrufen. Die Herkunftsprüfung, die erneute
/// Webprüfung und die Übergabe haben je 5 s. Projektleser (z. B. kontext_bauen)
/// und der CLI-Prozessstart haben keine durchgehende Frist.
pub(crate) async fn profil_gewechselt() -> Result<Profilwechsel, String> {
    PROFILWECHSEL.fetch_add(1, Ordering::SeqCst);
    let anmeldung = Anmeldung;
    PROFILSTAND.fetch_add(1, Ordering::SeqCst);
    ONLINE_ABBRUCH.notify_waiters();
    let guard = tokio::time::timeout(std::time::Duration::from_secs(15), SPERRE.write())
        .await
        .map_err(|_| gesperrt().alte_textform())?;
    Ok(Profilwechsel {
        _guard: guard,
        _anmeldung: anmeldung,
    })
}

// Nur Open Library weicht synchronen Schreibern. Die Sprachmodellwege
// behalten ihre bisherige Sperre und ihre bisherigen Abbruchbedingungen.
pub(crate) struct OnlineLeser;

impl Drop for OnlineLeser {
    fn drop(&mut self) {
        ONLINE_LESER.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Auch Bibliotheksschreiber wecken die Netzwache. Nur ein Profilwechsel
/// entwertet den Stand eines laufenden CLI-Downloads.
pub(crate) async fn profil_abbruch(stand: u64) {
    loop {
        let abbruch = ONLINE_ABBRUCH.notified();
        if PROFILSTAND.load(Ordering::SeqCst) != stand {
            return;
        }
        abbruch.await;
    }
}

/// Profilprüfung und Beginn der Netzanfrage unter derselben Sperre. Ein
/// Profilwechsel liegt damit vor dem Beginn (keine Anfrage) oder danach, dann
/// bricht `profil_abbruch` sie ab. Die Sperre gilt nur für den ersten Schritt.
pub(crate) async fn beginnen<F: std::future::Future>(stand: u64, anfrage: F) -> Option<F::Output> {
    tokio::pin!(anfrage);
    let guard = lesen().await;
    if profilstand() != Some(stand) {
        return None;
    }
    let erster = futures_util::poll!(anfrage.as_mut());
    drop(guard);
    match erster {
        std::task::Poll::Ready(wert) => Some(wert),
        std::task::Poll::Pending => Some(anfrage.await),
    }
}

// Bibliotheks- und CLI-Tests teilen die prozessweite Versandsperre.
#[cfg(test)]
pub(crate) static ONLINE_TESTS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub(crate) fn online_leser() -> (OnlineLeser, impl std::future::Future<Output = ()>) {
    let abbruch = ONLINE_ABBRUCH.notified();
    ONLINE_LESER.fetch_add(1, Ordering::SeqCst);
    (OnlineLeser, abbruch)
}

#[cfg(test)]
thread_local! {
    pub(crate) static TESTPROFIL: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Streng von der Platte lesen. Der Store kann eine Änderung schon vor dem
/// verzögerten Speichern enthalten. Beide Stände müssen den Versand erlauben.
pub(crate) fn profilstand() -> Option<u64> {
    let stand = PROFILSTAND.load(Ordering::SeqCst);
    (PROFILWECHSEL.load(Ordering::SeqCst) == 0
        && profil_erlaubt_netz()
        && stand == PROFILSTAND.load(Ordering::SeqCst))
    .then_some(stand)
}

/// Unklare oder unlesbare Einstellungen erlauben nichts.
pub(crate) fn profil_erlaubt_netz() -> bool {
    profil() != ComplianceProfile::LocalOnly
}

fn profil() -> ComplianceProfile {
    use tauri_plugin_store::StoreExt;
    let datei = |pfad: &Path| {
        crate::mcp::read_settings_value(pfad)
            .map(|e| crate::settings::kundenprofil_streng(e.get("compliance_profile")))
            .unwrap_or(ComplianceProfile::LocalOnly)
    };
    #[cfg(test)]
    if let Some(pfad) = TESTPROFIL.with(|p| p.borrow().clone()) {
        return datei(&pfad);
    }
    let Some((app, pfad)) = PROFIL.get() else {
        return if cfg!(test) {
            ComplianceProfile::None
        } else {
            ComplianceProfile::LocalOnly
        };
    };
    let gespeichert = datei(pfad);
    let Ok(store) = app.store(crate::portable::store_path(
        crate::settings::SETTINGS_STORE_PATH,
    )) else {
        return ComplianceProfile::LocalOnly;
    };
    let aktuell = store
        .get("settings")
        .filter(|roh| roh.is_object())
        .map(|e| crate::settings::kundenprofil_streng(e.get("compliance_profile")))
        .unwrap_or(ComplianceProfile::LocalOnly);
    match (gespeichert, aktuell) {
        (ComplianceProfile::LocalOnly, _) | (_, ComplianceProfile::LocalOnly) => {
            ComplianceProfile::LocalOnly
        }
        (ComplianceProfile::Eu, _) | (_, ComplianceProfile::Eu) => ComplianceProfile::Eu,
        _ => ComplianceProfile::None,
    }
}

#[cfg(test)]
pub(crate) fn testprofil(pfad: &Path) {
    TESTPROFIL.with(|p| *p.borrow_mut() = Some(pfad.to_owned()));
}

pub(crate) fn installieren(app: &AppHandle) {
    let _ = APP.set(Some(app.clone()));
}

pub(crate) fn headless() {
    let _ = APP.set(None);
}

pub(super) async fn lesen() -> RwLockReadGuard<'static, ()> {
    SPERRE.read().await
}

pub(crate) async fn ablage_schreiben() -> RwLockWriteGuard<'static, ()> {
    ABLAGE_AENDERUNG.write().await
}

pub(crate) async fn schreiben() -> RwLockWriteGuard<'static, ()> {
    let guard = SPERRE.write().await;
    FASSUNG.fetch_add(1, Ordering::Relaxed);
    guard
}

pub(crate) async fn bibliothek_schreiben() -> RwLockWriteGuard<'static, ()> {
    schreiben().await
}

fn synchron_schreiben() -> Result<RwLockWriteGuard<'static, ()>, String> {
    if let Ok(guard) = SPERRE.try_write() {
        return Ok(guard);
    }
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return Ok(SPERRE.blocking_write());
    };
    if ONLINE_LESER.load(Ordering::SeqCst) != 0
        && handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread
    {
        // Der Laufzeitthread muss die abgebrochenen Futures weiter ausführen können.
        return Ok(tokio::task::block_in_place(|| SPERRE.blocking_write()));
    }
    SPERRE.try_write().map_err(|_| gesperrt().alte_textform())
}

/// Synchrone Dateibefehle nehmen die Sperre vor den Bibliotheks- und Seitensperren.
pub(crate) fn bibliothek() -> Result<RwLockWriteGuard<'static, ()>, String> {
    if ONLINE_LESER.load(Ordering::SeqCst) != 0 {
        ONLINE_ABBRUCH.notify_waiters();
    }
    let guard = synchron_schreiben()?;
    FASSUNG.fetch_add(1, Ordering::Relaxed);
    Ok(guard)
}

#[derive(Clone)]
pub(super) struct Bestand {
    fassung: u64,
    klassen: Klassen,
    zuordnungen: Vec<(String, String)>,
}

pub(super) struct Buchindex {
    data: PathBuf,
    fassung: u64,
    stand: Fingerabdruck,
    pub(super) buecher: BTreeMap<String, BTreeSet<String>>,
}

fn buchstand(data: &Path) -> Option<Fingerabdruck> {
    crate::library_layout::versand_stand(data, None)
}

/// Prüfsumme und Zuordnung stammen aus denselben gelesenen Bytes. Der zweite
/// Durchgang erkennt eine Änderung während des ersten.
pub(super) fn buchindex_lesen(
    data: PathBuf,
    fassung: u64,
    alt: Option<Arc<Buchindex>>,
) -> Option<Arc<Buchindex>> {
    if let Some(index) = alt {
        if index.stand == buchstand(&data)? {
            return Some(index);
        }
    }
    let mut buecher = BTreeMap::new();
    let stand = crate::library_layout::versand_stand(&data, Some(&mut buecher))?;
    if stand != buchstand(&data)? {
        return None;
    }
    Some(Arc::new(Buchindex {
        data,
        fassung,
        stand,
        buecher,
    }))
}

#[derive(Clone)]
pub(crate) struct Klassen {
    index: Option<Arc<Buchindex>>,
    einzelbuch: Option<(String, [u8; 32])>,
    ablage: Option<BTreeSet<String>>,
    links: HashMap<String, Klasse>,
    buchprojekte: BTreeMap<String, Klasse>,
    projekte: HashMap<String, Klasse>,
    befuellt: BTreeSet<String>,
    gespraeche: HashMap<String, (Option<String>, Klasse)>,
}

impl Klassen {
    pub(super) fn buchklasse(&self, id: &str) -> Klasse {
        self.links
            .get(&buch_link(id))
            .copied()
            .unwrap_or(Klasse::Restricted)
    }

    pub(super) fn klasse(&self, link: &str) -> Klasse {
        self.links.get(link).copied().unwrap_or(Klasse::Public)
    }

    fn projekt(&self, id: &str) -> Option<Klasse> {
        self.projekte.get(id).copied()
    }

    pub(crate) fn seite_frei(&self, s: &Seitenbindung, dienst: &ProjektDienst, buch: bool) -> bool {
        let id = s.id();
        s.anfang_frei()
            && if buch {
                self.links
                    .get(&buch_link(id))
                    .is_some_and(|klasse| *klasse <= Klasse::Internal)
            } else {
                crate::library_layout::gueltige_seite(id)
                    && self.klasse(&seite_link(id)) <= Klasse::Internal
                    && s.vorhanden(dienst)
            }
    }

    async fn recherche_frei(&self, dienst: &ProjektDienst, id: &str, text: [u8; 32]) -> bool {
        let Ok(Some(d)) = dienst.recherchen.lesen(&dienst.principal, id).await else {
            return false;
        };
        let Some(projekt) = d.project_id.as_deref() else {
            return false;
        };
        d.id == id
            && !d.special_category
            && d.data_class.web_erlaubt()
            && self.klasse(&recherche_link(id)) <= Klasse::Internal
            && self
                .projekt(projekt)
                .is_some_and(|klasse| klasse <= Klasse::Internal)
            && dienst.projekt(projekt).await.is_ok_and(|p| !p.archived)
            && crate::voice_call::projekt::merkmal(&super::recherche::vorlese_text(&d)) == text
    }

    pub(crate) fn gespraech_frei(&self, id: &str, projekt: Option<&str>) -> bool {
        self.gespraeche
            .get(id)
            .is_some_and(|(p, klasse)| p.as_deref() == projekt && *klasse <= Klasse::Internal)
            && projekt.is_none_or(|p| {
                self.projekt(p)
                    .is_some_and(|klasse| klasse <= Klasse::Internal)
            })
    }

    pub(crate) fn geschuetzt(&self) -> bool {
        self.befuellt
            .iter()
            .any(|id| self.projekt(id) > Some(Klasse::Internal))
            || self.links.values().any(|k| *k > Klasse::Internal)
            || self.gespraeche.values().any(|(_, k)| *k > Klasse::Internal)
    }
}

// Journale hängen auch von der Existenz weiterer Dateien ab. Deshalb
// immer neu lesen und vor der Freigabe den tatsächlichen Bestand vergleichen.
async fn ablagebestand(ablage: &Path) -> Option<BTreeSet<String>> {
    let ablage = ablage.to_owned();
    let dateien = tokio::task::spawn_blocking(move || super::dateien::bestand(&ablage))
        .await
        .ok()?;
    if dateien.unvollstaendig || !dateien.unklar.is_empty() {
        return None;
    }
    Some(dateien.lebend.into_iter().map(|(p, _)| p).collect())
}

// Ohne Projekte genügt die einzelne Buchdatei. Auch dieser Sonderfall
// muss beim Transport noch dieselbe Datei vorfinden.
async fn einzelbuch(data: &Path, id: &str) -> Option<[u8; 32]> {
    let data = data.to_owned();
    let id = id.to_owned();
    tokio::task::spawn_blocking(move || {
        let mut gefunden = None;
        for ordner in [crate::library_layout::BIBLIOTHEK, "books"] {
            let pfad = data
                .join(ordner)
                .join(&id)
                .join(crate::library_layout::BUCH_JSON);
            if !pfad.try_exists().ok()? {
                continue;
            }
            let roh = std::fs::read(pfad).ok()?;
            let wert: serde_json::Value = serde_json::from_slice(&roh).ok()?;
            if gefunden.is_some() || wert.get("id")?.as_str()? != id {
                return None;
            }
            gefunden = Some(Sha256::digest(roh).into());
        }
        gefunden
    })
    .await
    .ok()?
}

impl ProjektDienst {
    // Nur die unter Schreibschutz veränderten Datenbankstände teilen.
    async fn bestand(&self) -> Option<Bestand> {
        let fassung = FASSUNG.load(Ordering::Relaxed);
        let mut slot = self.versandbestand.lock().await;
        if let Some(alt) = slot.as_ref().filter(|alt| alt.fassung == fassung) {
            return Some(alt.clone());
        }
        let bestand = self.datenbank(fassung).await?;
        *slot = Some(bestand.clone());
        Some(bestand)
    }

    async fn buchindex(&self, data: &Path) -> Option<Arc<Buchindex>> {
        let mut slot = self.verz_index.lock().await;
        let fassung = FASSUNG.load(Ordering::Relaxed);
        let alt = slot
            .take()
            .filter(|index| index.data == data && index.fassung == fassung);
        let data = data.to_owned();
        let index = tokio::task::spawn_blocking(move || buchindex_lesen(data, fassung, alt))
            .await
            .ok()??;
        *slot = Some(index.clone());
        Some(index)
    }

    async fn datenbank(&self, fassung: u64) -> Option<Bestand> {
        let alle = self
            .verz
            .projekte_auflisten(&self.principal, true)
            .await
            .ok()?;
        let mut k = Klassen {
            index: None,
            einzelbuch: None,
            ablage: None,
            links: HashMap::new(),
            buchprojekte: BTreeMap::new(),
            projekte: HashMap::new(),
            befuellt: BTreeSet::new(),
            gespraeche: HashMap::new(),
        };
        for p in alle {
            k.projekte.insert(
                p.id,
                klasse_wirksam(Klasse::Public, p.data_class, p.special_category),
            );
        }
        if k.projekte.is_empty() {
            // Auch ohne ein einziges Projekt können Gespräche gelöschter Projekte übrig sein. Zum
            // geschützten Bestand zählen sie nur mit ihrer eigenen Klasse.
            if let Some(store) = &self.gespraeche {
                for (id, projekt, scope) in store.projektgespraeche().ok()? {
                    let klasse = scope
                        .and_then(|s| Some((klasse_aus_text(&s.data_class)?, s.special_category)))
                        .map_or(Klasse::Restricted, |(klasse, art9)| {
                            klasse_wirksam(klasse, Klasse::Public, art9)
                        });
                    k.gespraeche.insert(id, (Some(projekt), klasse));
                }
            }
            return Some(Bestand {
                fassung,
                klassen: k,
                zuordnungen: Vec::new(),
            });
        }
        let zuordnungen = self.verz.zuordnungsklassen(&self.principal).await.ok()?;
        #[cfg(test)]
        pause(1).await;
        for (projekt, link, eintrag, klasse, art9) in &zuordnungen {
            let wirksam = klasse_wirksam(*eintrag, *klasse, *art9);
            k.projekt(projekt)?;
            k.befuellt.insert(projekt.clone());
            k.links
                .entry(link.clone())
                .and_modify(|alt| *alt = (*alt).max(wirksam))
                .or_insert(wirksam);
            if let Some(id) = buch_id(link) {
                if !crate::library_layout::gueltiges_buch(id) {
                    return None;
                }
            }
        }
        for (projekt, klasse) in self.recherchen.projektklassen(&self.principal).await.ok()? {
            let raum = k.projekte.get_mut(&projekt)?;
            *raum = (*raum).max(klasse);
            k.befuellt.insert(projekt);
        }
        if self.gespraeche.is_none() && (self.gespraeche_fehlen || APP.get().is_some()) {
            return None;
        }
        if let Some(store) = &self.gespraeche {
            for (id, scope) in store.versandbereiche().ok()? {
                let klasse = klasse_wirksam(
                    klasse_aus_text(&scope.data_class)?,
                    Klasse::Public,
                    scope.special_category,
                );
                if let Some(projekt) = &scope.project_id {
                    // Das Gespräch eines gelöschten Projekts (lva#1439) sperrt nur sich selbst: Ohne sein
                    // Projekt gibt es `gespraech_frei` nie frei, zum Bestand zählt nur seine eigene Klasse.
                    if let Some(raum) = k.projekte.get_mut(projekt) {
                        *raum = (*raum).max(klasse);
                        k.befuellt.insert(projekt.clone());
                    }
                }
                k.gespraeche.insert(id, (scope.project_id, klasse));
            }
        }
        Some(Bestand {
            fassung,
            klassen: k,
            zuordnungen: zuordnungen.into_iter().map(|(p, l, ..)| (p, l)).collect(),
        })
    }

    /// Schreibsperre für jede Änderung am Bestand. Solange es geschützte Inhalte gibt, werden vorher alle
    /// nicht freien Gespräche dauerhaft gesperrt: Fällt mit der Änderung der letzte geschützte Inhalt weg,
    /// darf sein Text nicht über ein altes Gespräch hinausgehen. Misslingt das, unterbleibt die Änderung.
    pub(super) async fn schreiben_gesichert(
        &self,
    ) -> Result<RwLockWriteGuard<'static, ()>, super::Fehler> {
        let guard = schreiben().await;
        if self.gespraeche.is_none() && !self.gespraeche_fehlen {
            return Ok(guard);
        }
        if self.bestand_geschuetzt().await && !self.sperren_sichern().await.unwrap_or(false) {
            return Err(super::Fehler::neu(
                "projekte.storage",
                "Die Gesprächssperren ließen sich nicht sichern. Es wurde nichts geändert.",
            ));
        }
        Ok(guard)
    }

    /// Wie [`ConversationStore::unfreie_sperren`]; ohne Gesprächsspeicher ist nichts gesichert.
    ///
    /// [`ConversationStore::unfreie_sperren`]: crate::conversations::store::ConversationStore::unfreie_sperren
    async fn sperren_sichern(&self) -> Result<bool, String> {
        let store = self.gespraeche.clone().ok_or_else(String::new)?;
        tokio::task::spawn_blocking(move || store.unfreie_sperren())
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())
    }

    /// Beim Öffnen: Die Klasse eines Projekts kann später außerhalb dieser App sinken, ohne dass davor noch
    /// etwas geprüft oder geändert wurde.
    pub(super) async fn sperren_beim_start(&self) {
        if self.gespraeche.is_some()
            && self.bestand_geschuetzt().await
            && !self.sperren_sichern().await.unwrap_or(false)
        {
            log::warn!("Die Gesprächssperren ließen sich beim Start nicht sichern.");
        }
    }

    /// Wie `geschuetzt()` auf dem Bestand des Versands, ohne Buchindex: Er gibt nur Klassen weiter, die es
    /// schon gibt. Der geteilte Bestand bleibt unberührt, denn die Änderung folgt erst. Unlesbar gilt als
    /// geschützt.
    async fn bestand_geschuetzt(&self) -> bool {
        let Some(Bestand { mut klassen, .. }) = self.datenbank(0).await else {
            return true;
        };
        if klassen.projekte.is_empty() {
            return klassen.geschuetzt();
        }
        if let Some(ablage) = &self.ablage {
            let Some(lebend) = ablagebestand(ablage).await else {
                return true;
            };
            klassen.befuellt.extend(lebend);
        }
        klassen.geschuetzt()
    }

    /// Vermerk und Zuordnung zählen frisch unter der Lesesperre, nicht aus dem geteilten Bestand:
    /// App-Inhalte können seit der Zuordnung der Nachrichten dazugekommen sein. `unbelegt` nennt, warum
    /// der Verlauf nicht als eigene Eingabe gilt; das zählt nur neben geschütztem Bestand.
    fn gespraechssperre(
        &self,
        id: &str,
        unbelegt: Option<&'static str>,
        geschuetzt: bool,
    ) -> Option<&'static str> {
        use crate::conversations::store::Versandstand;
        let Some(store) = &self.gespraeche else {
            return Some(grund::UNBESTIMMT);
        };
        // Die Klasse eines Projekts kann auch außerhalb dieser App sinken. Deshalb sichert jede Prüfung
        // neben geschütztem Bestand die Sperren, nicht erst die nächste eigene Änderung. Der Vermerk am
        // Gespräch genügt hier; ohne ihn geht nichts hinaus.
        if geschuetzt && store.unfreie_sperren().is_err() {
            return Some(grund::LESEFEHLER);
        }
        let Ok(bereich) = store.versandbereich(id) else {
            return Some(grund::LESEFEHLER);
        };
        let Some((scope, stand)) = bereich else {
            return Some(grund::UNBESTIMMT);
        };
        if !bereich_frei(&scope) {
            return Some(grund::NUR_LOKAL);
        }
        let app_bezug = unbelegt
            .filter(|g| *g == grund::ANWEISUNG)
            .or(Some(grund::APP_BEZUG));
        match stand {
            // Eine eigene Rolle ist auch vermerkt; der genauere Grund bleibt sichtbar.
            Versandstand::Gesperrt { app_bezug: true } => app_bezug,
            Versandstand::Gesperrt { app_bezug: false } | Versandstand::Ungueltig => {
                Some(grund::ALTBESTAND)
            }
            _ if !geschuetzt => None,
            Versandstand::Frei => unbelegt,
            Versandstand::AppBezug => app_bezug,
            Versandstand::Fehlt => Some(grund::ALTBESTAND),
        }
    }

    /// Die Dateianteile werden für jede Prüfung aus dem aktuellen Stand ergänzt.
    pub(super) async fn versandklassen(&self, data: &Path, buch: Option<&str>) -> Option<Klassen> {
        let Bestand {
            mut klassen,
            zuordnungen,
            ..
        } = self.bestand().await?;
        let k = &mut klassen;
        if k.projekte.is_empty() {
            if let Some(id) = buch {
                let merkmal = einzelbuch(data, id).await?;
                k.einzelbuch = Some((id.to_owned(), merkmal));
                k.links.insert(buch_link(id), Klasse::Public);
            }
            return Some(klassen);
        }
        if buch.is_some() || zuordnungen.iter().any(|(_, link)| buch_id(link).is_some()) {
            let index = self.buchindex(data).await?;
            k.index = Some(index.clone());
            let direkt = k.links.clone();
            for (id, seiten) in &index.buecher {
                let link = buch_link(id);
                let mut maximum = k.klasse(&link);
                for seite in seiten {
                    let ref_ = seite_link(seite);
                    let klasse = direkt.get(&ref_).copied().unwrap_or(Klasse::Public);
                    maximum = maximum.max(klasse);
                    let eintrag = k.links.entry(ref_).or_insert(Klasse::Public);
                    *eintrag = (*eintrag).max(direkt.get(&link).copied().unwrap_or(Klasse::Public));
                }
                k.links.insert(link, maximum);
            }
            if zuordnungen
                .iter()
                .filter_map(|(_, l, ..)| buch_id(l))
                .any(|id| !index.buecher.contains_key(id))
            {
                return None;
            }
        }
        for (projekt, link, ..) in &zuordnungen {
            let klasse = k.klasse(link);
            let raum = k.projekte.get_mut(projekt)?;
            *raum = (*raum).max(klasse);
        }
        if let Some(ablage) = &self.ablage {
            let lebend = ablagebestand(ablage).await?;
            k.befuellt.extend(lebend.iter().cloned());
            k.ablage = Some(lebend);
        }
        if let Some(id) = buch {
            let index = k.index.clone()?;
            let mut links: BTreeSet<_> = index
                .buecher
                .get(id)?
                .iter()
                .map(|s| seite_link(s))
                .collect();
            links.insert(buch_link(id));
            for (projekt, link) in &zuordnungen {
                if links.contains(link) {
                    let klasse = k.projekt(projekt)?;
                    k.buchprojekte
                        .entry(id.to_owned())
                        .and_modify(|alt| *alt = (*alt).max(klasse))
                        .or_insert(klasse);
                }
            }
        }
        Some(klassen)
    }

    #[cfg(test)]
    pub(crate) async fn geschuetzter_bestand(&self, data: &Path) -> bool {
        let _g = lesen().await;
        self.versandklassen(data, None)
            .await
            .is_none_or(|k| k.geschuetzt())
    }
}

/// Gewöhnliches Gespräch: ohne Projekt und ohne geschützte Datenklasse.
fn bereich_frei(scope: &crate::conversations::store::ConversationScope) -> bool {
    scope.project_id.is_none() && !klasse_geschuetzt(scope)
}

fn klasse_geschuetzt(scope: &crate::conversations::store::ConversationScope) -> bool {
    klasse_aus_text(&scope.data_class).is_none_or(|k| {
        klasse_wirksam(k, Klasse::Public, scope.special_category) > Klasse::Internal
    })
}

/// Entzieht einem Gespräch die Freigabe, bevor es App-Inhalte bekommt. Eine laufende Übergabe endet
/// zuerst, jede spätere sieht den Vermerk. Neben geschütztem Bestand gilt er sofort als dauerhafte
/// Sperre: Der Bestand kann wegfallen, ohne dass davor noch etwas geprüft wird. Der Vermerk am Gespräch
/// genügt; ein Fehler heißt, dass auch er nicht steht. Die Schreibsperre gehört danach dem Aufrufer.
pub(crate) async fn freigabe_entziehen(
    store: &Arc<crate::conversations::store::ConversationStore>,
    id: &str,
) -> Result<RwLockWriteGuard<'static, ()>, String> {
    // Vor der Sperre: Das erste Öffnen der Dienste darf nicht auf sie warten.
    let lage = Bestandslage::holen().await;
    let guard = schreiben().await;
    let (s, id) = (store.clone(), id.to_owned());
    let geschuetzt = lage.geschuetzt().await;
    tauri::async_runtime::spawn_blocking(move || {
        s.app_bezug_setzen(&id)?;
        if geschuetzt {
            s.unfreie_sperren()?;
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    Ok(guard)
}

/// Der Projektbestand, wie ihn auch der Versand prüft.
pub(crate) enum Bestandslage {
    Dienst(Arc<ProjektDienst>),
    /// Nicht erreichbar: gilt als geschützt.
    Unbekannt,
    /// Test ohne Projektbestand.
    #[cfg(test)]
    Ohne,
}

impl Bestandslage {
    pub(crate) async fn holen() -> Self {
        #[cfg(test)]
        if let Ok((dienst, _)) = TESTBESTAND.try_with(Clone::clone) {
            return Self::Dienst(dienst);
        }
        #[cfg(test)]
        if APP.get().is_none() {
            return Self::Ohne;
        }
        let Some(z) = APP
            .get()
            .and_then(Option::as_ref)
            .and_then(|app| app.try_state::<ProjekteZustand>())
        else {
            return Self::Unbekannt;
        };
        match z.dienste().await {
            Ok(d) => Self::Dienst(d.projekte.clone()),
            Err(_) => Self::Unbekannt,
        }
    }

    pub(crate) async fn geschuetzt(&self) -> bool {
        match self {
            Self::Dienst(d) => d.bestand_geschuetzt().await,
            Self::Unbekannt => true,
            #[cfg(test)]
            Self::Ohne => false,
        }
    }
}

/// Zählt das Gespräch selbst zum geschützten Bestand? Unlesbar gilt als geschützt.
pub(crate) fn gespraech_geschuetzt(
    store: &crate::conversations::store::ConversationStore,
    id: &str,
) -> bool {
    match store.versandbereich(id) {
        Ok(bereich) => bereich.is_some_and(|(scope, _)| klasse_geschuetzt(&scope)),
        Err(_) => true,
    }
}

struct Dateistand {
    data: PathBuf,
    index: Option<Arc<Buchindex>>,
    einzelbuch: Option<(String, [u8; 32])>,
    ablage: Option<(PathBuf, BTreeSet<String>)>,
    projekt: Option<Projektbindung>,
    stimme: Option<Arc<crate::voice_call::projekt::StimmPruefung>>,
    generation: Option<Generation>,
}

impl Dateistand {
    async fn gleich(&self) -> bool {
        if let Some((pfad, alt)) = &self.ablage {
            if ablagebestand(pfad).await.as_ref() != Some(alt) {
                return false;
            }
        }
        if let Some((id, alt)) = &self.einzelbuch {
            if einzelbuch(&self.data, id).await != Some(*alt) {
                return false;
            }
        }
        if let Some(index) = &self.index {
            let data = self.data.clone();
            let stand = tokio::task::spawn_blocking(move || buchstand(&data)).await;
            if !matches!(stand, Ok(Some(aktuell)) if aktuell == index.stand) {
                return false;
            }
        }
        self.stimme.as_ref().is_none_or(|p| p.bindung_gueltig())
            && self.projekt.as_ref().is_none_or(Projektbindung::gueltig)
            && self.generation.as_ref().is_none_or(|g| g.sperren().is_some())
    }
}

pub(crate) struct Versandschutz {
    _guard: RwLockReadGuard<'static, ()>,
    _ablage: Option<RwLockReadGuard<'static, ()>>,
    stand: Option<Dateistand>,
}

pub(crate) const UEBERGABEFRIST: std::time::Duration = std::time::Duration::from_secs(5);

impl Versandschutz {
    #[cfg(test)]
    pub(crate) fn hat_ablageschutz(&self) -> bool {
        self._ablage.is_some()
    }

    pub(super) async fn aktuell(&self, dauer: std::time::Duration) -> bool {
        let Some(stand) = &self.stand else {
            return true;
        };
        let frist = tokio::time::Instant::now() + dauer;
        matches!(
            tokio::time::timeout_at(frist, stand.gleich()).await,
            Ok(true)
        ) && tokio::time::Instant::now() < frist
    }

    /// Beide CLI-Pfade laufen auf einem blockierenden Thread. Der Leser
    /// bleibt auch zwischen Prozessstart und Übergabe an stdin gehalten.
    pub(crate) fn vor_prozess(&self, rest: std::time::Duration) -> Result<(), String> {
        let dauer = rest.min(UEBERGABEFRIST);
        if tauri::async_runtime::block_on(self.aktuell(dauer)) {
            Ok(())
        } else {
            Err(gesperrt().alte_textform())
        }
    }
}

/// Die Zieladresse gehört nur zu diesem Versand, auch bei lokaler Freigabe.
pub(crate) struct Uebergabe {
    pub netzschutz: Option<Versandschutz>,
    ip: Option<std::net::IpAddr>,
}

impl From<Option<Versandschutz>> for Uebergabe {
    fn from(schutz: Option<Versandschutz>) -> Self {
        Self {
            netzschutz: schutz,
            ip: None,
        }
    }
}

/// Bei einer gepufferten Anfrage übernimmt der HTTP-Transport den ganzen
/// Körper mit genau einem Poll. Danach darf die Antwort beliebig lange dauern.
/// Der Stream ist nicht wiederholbar. Auch ein nach Abbruch noch gepollter
/// Stream darf keine Nutzdaten mehr liefern.
pub(crate) async fn senden<E>(
    anfrage: reqwest::RequestBuilder,
    uebergabe: impl Into<Uebergabe>,
    fehler: impl FnOnce(reqwest::Error) -> E,
    fristfehler: E,
    sperrfehler: E,
) -> Result<reqwest::Response, E> {
    let Uebergabe { netzschutz, ip } = uebergabe.into();
    let (client, anfrage) = anfrage.build_split();
    let mut anfrage = match anfrage {
        Ok(anfrage) => anfrage,
        Err(e) => return Err(fehler(e)),
    };
    if let Some(ip) = ip {
        // Der Host-Kopf bleibt wie bei der Prüfung, sonst könnte ein Server
        // mit mehreren Namen an derselben Adresse einen anderen Dienst wählen.
        let url = anfrage.url_mut();
        let host = match url.port() {
            Some(port) => format!("localhost:{port}"),
            None => "localhost".to_owned(),
        };
        let Ok(host) = reqwest::header::HeaderValue::from_str(&host) else {
            return Err(sperrfehler);
        };
        if url.scheme() != "http"
            || url.host_str() != Some("localhost")
            || url.set_ip_host(ip).is_err()
        {
            return Err(sperrfehler);
        }
        anfrage.headers_mut().insert(reqwest::header::HOST, host);
    }
    let Some(mut guard) = netzschutz else {
        return client.execute(anfrage).await.map_err(fehler);
    };
    let stand = guard.stand.take();
    let dauer = UEBERGABEFRIST;
    #[cfg(test)]
    let dauer = TESTFRIST.try_with(|d| *d).unwrap_or(dauer);
    let frist = tokio::time::Instant::now() + dauer;
    let bytes = match anfrage.body() {
        Some(body) => match body.as_bytes() {
            Some(bytes) => bytes.to_vec(),
            None => return Err(fristfehler),
        },
        None => Vec::new(),
    };
    if bytes.is_empty() {
        // Ohne explizites Framing überspringt HTTP/1 den Body-Poll bei GET.
        anfrage.headers_mut().insert(
            reqwest::header::TRANSFER_ENCODING,
            "chunked".parse().unwrap(),
        );
    } else {
        anfrage
            .headers_mut()
            .insert(reqwest::header::CONTENT_LENGTH, bytes.len().into());
    }
    if tokio::time::Instant::now() >= frist {
        return Err(fristfehler);
    }
    // Beim Abbruch fällt der Empfänger vor dem Leseschutz.
    let (mut sender, mut empfang) = tokio::sync::oneshot::channel();
    #[cfg(test)]
    let testbody = TESTBODY.try_with(Clone::clone).ok();
    #[cfg(test)]
    let testuebergabe = TESTUEBERGABE.try_with(Clone::clone).ok();
    let body = futures_util::stream::once(async move {
        #[cfg(test)]
        if let Some((abgerufen, weiter)) = testbody {
            abgerufen.notify_one();
            weiter.notified().await;
        }
        if let Some(stand) = &stand {
            let gleich = tokio::select! {
                _ = sender.closed() => false,
                gleich = tokio::time::timeout_at(frist, stand.gleich()) => {
                    match gleich {
                        Ok(gleich) => gleich,
                        Err(_) => return Err(std::io::Error::from(std::io::ErrorKind::TimedOut)),
                    }
                }
            };
            if !gleich {
                let _ = sender.send(false);
                return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
            }
        }
        #[cfg(test)]
        if let Some((geprueft, weiter)) = testuebergabe {
            geprueft.notify_one();
            weiter.notified().await;
        }
        // Die Registersperre bis zur Bestätigung halten.
        let register = stand.as_ref().and_then(|s| s.generation.as_ref()).map(Generation::sperren);
        if matches!(&register, Some(None)) {
            let _ = sender.send(false);
            return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        }
        if tokio::time::Instant::now() >= frist || sender.send(true).is_err() {
            return Err(std::io::Error::from(std::io::ErrorKind::TimedOut));
        }
        Ok(bytes)
    });
    *anfrage.body_mut() = Some(reqwest::Body::wrap_stream(body));
    let antwort = client.execute(anfrage);
    tokio::pin!(antwort);
    tokio::select! {
        biased;
        ergebnis = antwort.as_mut() => {
            if matches!(empfang.try_recv(), Ok(false)) {
                return Err(sperrfehler);
            }
            if ergebnis.is_err() && tokio::time::Instant::now() >= frist {
                return Err(fristfehler);
            }
            return ergebnis.map_err(fehler);
        }
        uebernommen = tokio::time::timeout_at(frist, &mut empfang) => {
            match uebernommen {
                Ok(Ok(true)) => {}
                Ok(Ok(false)) => return Err(sperrfehler),
                _ => return Err(fristfehler),
            }
        }
    }
    drop(guard);
    antwort.await.map_err(fehler)
}

pub(crate) fn gesperrt() -> VersandFehler {
    VersandFehler::gesperrt(grund::NUR_LOKAL)
}

/// Die Herkunft ist privat. Ein freier Versand entsteht erst bei der erneuten
/// Prüfung unter Leseschutz. Ein einmal geschützter Lauf bleibt geschützt.
#[derive(Clone)]
pub(crate) struct Nachweis(Herkunft);

#[derive(Clone)]
enum Herkunft {
    /// Gesperrt; der Text nennt, warum.
    Geschuetzt(&'static str),
    /// Ohne eigene Herkunft; der Text nennt, warum.
    Ohne(&'static str),
    /// Eigene Eingabe ohne Gesprächskennung, z. B. das gerade gesprochene Diktat.
    Eigen,
    Buch(String),
    Seite(Seitenbindung),
    Leseseite(Seitenbindung, Option<[u8; 32]>),
    Recherche(String, [u8; 32]),
    Stimme(Arc<crate::voice_call::projekt::StimmPruefung>),
    /// Gewöhnliches Gespräch. Den Vermerk im ursprünglichen Speicher erneut lesen.
    Gespraech(
        String,
        Option<&'static str>,
        std::sync::Weak<crate::conversations::store::ConversationStore>,
    ),
    Projekt(super::tor::Projektbindung),
    Besprechungen(Vec<String>),
    Gemischt(Box<Herkunft>),
}

tokio::task_local! {
    static HERKUNFT: Nachweis;
}

impl Nachweis {
    pub(crate) fn ohne() -> Self {
        Self(Herkunft::Ohne(grund::UNBESTIMMT))
    }

    pub(crate) fn eigene_eingabe() -> Self {
        Self(Herkunft::Eigen)
    }

    pub(crate) fn eingabe(text: &str, selbst: Option<bool>, derived: Option<bool>) -> Self {
        if selbst == Some(true)
            && derived == Some(false)
            && !text.trim().is_empty()
            && !text.lines().any(crate::assistent::tor::werkzeugdaten)
        {
            Self::eigene_eingabe()
        } else {
            Self::ohne()
        }
    }

    pub(crate) fn eigener_text(&self) -> bool {
        use crate::conversations::store::Versandstand;
        match &self.0 {
            Herkunft::Eigen => true,
            Herkunft::Gespraech(id, None, store) => store.upgrade().is_some_and(|s| {
                matches!(s.versandbereich(id), Ok(Some((scope, Versandstand::Frei))) if bereich_frei(&scope))
            }),
            _ => false,
        }
    }

    pub(crate) fn buch(id: &str) -> Self {
        if crate::library_layout::gueltiges_buch(id) {
            Self(Herkunft::Buch(id.to_owned()))
        } else {
            Self::geschuetzt()
        }
    }

    pub(crate) fn geschuetzt() -> Self {
        Self(Herkunft::Geschuetzt(grund::NUR_LOKAL))
    }

    pub(crate) fn seite(seite: &Seitenbindung) -> Self {
        if seite.anfang_frei() {
            Self(Herkunft::Seite(seite.clone()))
        } else {
            Self::geschuetzt()
        }
    }

    pub(crate) fn leseseite(seite: &Seitenbindung, text: Option<[u8; 32]>) -> Self {
        if seite.anfang_frei() {
            Self(Herkunft::Leseseite(seite.clone(), text))
        } else {
            Self::geschuetzt()
        }
    }

    pub(crate) fn recherche(id: String, text: [u8; 32]) -> Self {
        Self(Herkunft::Recherche(id, text))
    }

    pub(crate) fn stimme(pruefung: &crate::voice_call::projekt::StimmPruefung) -> Self {
        Self(Herkunft::Stimme(Arc::new(pruefung.clone())))
    }

    /// Der zweite Wert verlangt den App-Vermerk vor jeder Antwort: Die Nachrichten enthalten Text, den die
    /// Person nicht selbst eingegeben hat, oder ihre Herkunft ließ sich nicht prüfen.
    pub(crate) fn gespraech(
        store: &Arc<crate::conversations::store::ConversationStore>,
        id: &str,
        nachrichten: &[crate::voice_call::VoiceCallMessage],
        werkzeuge: &dyn Fn() -> Vec<crate::agent_bridge::voice::VoiceToolInfo>,
        sofort: bool,
    ) -> (Self, bool) {
        use crate::conversations::store::Versandstand;
        let (scope, stand) = match store.versandbereich(id) {
            Ok(Some(bereich)) => bereich,
            // Eine Kennung aus dem Fenster allein belegt nichts.
            Ok(None) => return (Self::ohne(), false),
            Err(_) => return (Self(Herkunft::Geschuetzt(grund::LESEFEHLER)), true),
        };
        if !bereich_frei(&scope) {
            return (Self::geschuetzt(), false);
        }
        let Ok(gespraech) = store.get(id) else {
            // Mit einem beschädigten Vermerk lässt sich das Gespräch nicht mehr lesen; ein neues hilft.
            let warum = match stand {
                Versandstand::Ungueltig | Versandstand::Gesperrt { app_bezug: false } => {
                    grund::ALTBESTAND
                }
                _ => grund::LESEFEHLER,
            };
            return (Self(Herkunft::Geschuetzt(warum)), true);
        };
        let belegt =
            crate::voice_call::freigabe::belegt(&gespraech, nachrichten, werkzeuge, sofort);
        let fremdtext = belegt.as_ref().is_err_and(|u| u.fremdtext);
        let unbelegt = belegt.err().map(|u| u.grund);
        (
            Self(Herkunft::Gespraech(
                id.to_owned(),
                unbelegt,
                Arc::downgrade(store),
            )),
            fremdtext,
        )
    }

    #[cfg(test)]
    pub(super) fn gespraech_fuer_test(id: &str) -> Self {
        Self(Herkunft::Gespraech(
            id.to_owned(),
            None,
            std::sync::Weak::new(),
        ))
    }

    /// Freie Frage und unbelegter Verlauf haben wie im Sprachgespräch ohne
    /// Gesprächskennung keine eigene Herkunft. Der belegte Teil bleibt prüfbar.
    pub(crate) fn mit_freitext(self) -> Self {
        match self.0 {
            Herkunft::Ohne(_) | Herkunft::Geschuetzt(_) | Herkunft::Gemischt(_) => self,
            teil => Self(Herkunft::Gemischt(Box::new(teil))),
        }
    }

    pub(crate) fn besprechungen(ids: impl Iterator<Item = String>) -> Self {
        let ids: Vec<_> = ids.collect();
        if ids.is_empty() {
            return Self::ohne();
        }
        Self(Herkunft::Besprechungen(ids))
    }

    pub(super) fn projekt(bindung: super::tor::Projektbindung) -> Self {
        Self(Herkunft::Projekt(bindung))
    }

    pub(crate) fn auftrag() -> Self {
        HERKUNFT
            .try_with(Clone::clone)
            .unwrap_or_else(|_| Self::ohne())
    }

    pub(crate) fn aktuell(quellen: &crate::llm_versand::Quellen) -> Self {
        let scope = Self::auftrag();
        let ids: Vec<_> = quellen.besprechungs_ids().map(str::to_owned).collect();
        if matches!(scope.0, Herkunft::Geschuetzt(_)) {
            return scope;
        }
        if !ids.is_empty() {
            if !matches!(scope.0, Herkunft::Ohne(_)) {
                return Self::geschuetzt();
            }
            return Self(Herkunft::Besprechungen(ids));
        }
        scope
    }

    pub(crate) async fn mit<T>(self, lauf: impl std::future::Future<Output = T>) -> T {
        let nachweis = HERKUNFT
            .try_with(Clone::clone)
            .ok()
            .filter(|n| matches!(n.0, Herkunft::Geschuetzt(_)))
            .unwrap_or(self);
        HERKUNFT.scope(nachweis, lauf).await
    }

    /// Für Einstiege, die selbst auf die Laufzeit warten.
    #[cfg(test)]
    pub(crate) fn mit_synchron<T>(self, lauf: impl FnOnce() -> T) -> T {
        HERKUNFT.sync_scope(self, lauf)
    }

    /// Die Modellauskunft läuft ohne Leseschutz. Nur für eine Netzroute
    /// folgt die Herkunftsprüfung mit Leser bis zur Übergabe.
    pub(crate) async fn ollama(
        self,
        ziel: &crate::llm_versand::Ziel,
    ) -> Result<Uebergabe, VersandFehler> {
        let basis = ziel.basis_url().ok_or(VersandFehler::Transport)?;
        // Die isolierten Rohtransporttests ohne Projektbestand benutzen
        // die bereits vorhandene synthetische Netzfreigabe. Mit einem
        // Testbestand gilt auch für unbelegten Text der echte Prüfweg.
        #[cfg(test)]
        if matches!(self.0, Herkunft::Ohne(_))
            && APP.get().is_none()
            && TESTBESTAND.try_with(|_| ()).is_err()
            && TESTPROFIL.with(|p| p.borrow().is_none())
        {
            return self.pruefen().await.map(|schutz| Some(schutz).into());
        }
        let auskunft =
            crate::llm_client::ollama_lokal(basis, ziel.modell(), ziel.erwartet_ollama()).await;
        let schutz = if auskunft.lokal {
            None
        } else {
            Some(self.cloud_fuer(Some(ziel)).await?)
        };
        Ok(Uebergabe {
            netzschutz: schutz,
            ip: auskunft.ip,
        })
    }

    /// Die Übergabe hält den Leser bis zur Übernahme der Nutzdaten.
    pub(crate) async fn pruefen(self) -> Result<Versandschutz, VersandFehler> {
        self.pruefen_fuer(None).await
    }

    /// Für ein Sprachmodell außerhalb dieses Rechners. Die Auswahl des Modells
    /// kann vor einem Wechsel auf „Nur lokal“ liegen, deshalb zählt das Profil
    /// unter der Lesesperre. Ein Wechsel wartet bis zur Übergabe.
    #[cfg(test)]
    pub(crate) async fn cloud(self) -> Result<Versandschutz, VersandFehler> {
        self.cloud_fuer(None).await
    }

    pub(crate) async fn cloud_fuer(
        self,
        ziel: Option<&crate::llm_versand::Ziel>,
    ) -> Result<Versandschutz, VersandFehler> {
        let schutz = self.clone().pruefen().await?;
        let profil = profil();
        if profil == ComplianceProfile::LocalOnly {
            return Err(gesperrt());
        }
        // Auch beim Alias zählt der Vermerk erst unter dem Leser endgültig.
        // Die Angebotsabfrage hat kein Modell und enthält keinen Nutztext.
        if let Some(ziel) = ziel.filter(|z| {
            !z.modell().is_empty()
                && z.basis_url()
                    .is_some_and(crate::llm_client::is_loopback_url)
        }) {
            if !crate::managers::compliance::allows_forwarding(profil, ziel, &self) {
                return Err(gesperrt());
            }
        }
        Ok(schutz)
    }

    pub(super) async fn web(self, projekt: &str) -> Result<Versandschutz, VersandFehler> {
        let schutz = self.pruefen_fuer(Some(projekt)).await?;
        if !schutz.aktuell(UEBERGABEFRIST).await {
            return Err(gesperrt());
        }
        Ok(schutz)
    }

    async fn pruefen_fuer(self, web: Option<&str>) -> Result<Versandschutz, VersandFehler> {
        if let Herkunft::Geschuetzt(warum) = self.0 {
            return Err(VersandFehler::gesperrt(warum));
        }
        #[cfg(test)]
        if let Ok((dienst, data)) = TESTBESTAND.try_with(Clone::clone) {
            return self.pruefen_mit(&dienst, &data, web).await;
        }
        let Some(Some(app)) = APP.get() else {
            #[cfg(test)]
            if APP.get().is_none() {
                return self.leseschutz().await.map(|(schutz, _)| schutz);
            }
            return Err(gesperrt());
        };
        let z = app.try_state::<ProjekteZustand>().ok_or_else(gesperrt)?;
        let d = z.dienste().await.map_err(|_| gesperrt())?;
        let data = crate::commands::pages::data_root(app).map_err(|_| gesperrt())?;
        self.pruefen_mit(&d.projekte, &data, web).await
    }

    async fn leseschutz(&self) -> Result<(Versandschutz, Option<Generation>), VersandFehler> {
        let herkunft = match &self.0 {
            Herkunft::Gemischt(teil) => teil.as_ref(),
            teil => teil,
        };
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            let mut generation = None;
            let mit_ablage = match herkunft {
                Herkunft::Projekt(b) => b.hat_dateien(),
                Herkunft::Stimme(p) if p.hat_projektantwort() => {
                    generation = p.dateilose_generation().await;
                    generation.is_none()
                }
                _ => false,
            };
            let ablage = if mit_ablage {
                Some(ABLAGE_AENDERUNG.read().await)
            } else {
                None
            };
            let schutz = Versandschutz {
                _guard: lesen().await,
                _ablage: ablage,
                stand: None,
            };
            (schutz, generation)
        })
        .await
        .map_err(|_| VersandFehler::gesperrt(grund::PRUEFZEIT))
    }

    async fn pruefen_mit(
        self,
        dienst: &ProjektDienst,
        data: &Path,
        web: Option<&str>,
    ) -> Result<Versandschutz, VersandFehler> {
        let (mut schutz, generation) = self.leseschutz().await?;
        let stand = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            self.freigabe(dienst, data, web, schutz._ablage.is_some(), generation),
        )
        .await
        .map_err(|_| VersandFehler::gesperrt(grund::PRUEFZEIT))??;
        schutz.stand = Some(stand);
        Ok(schutz)
    }

    async fn freigabe(
        self,
        dienst: &ProjektDienst,
        data: &Path,
        web: Option<&str>,
        mit_ablage: bool,
        generation: Option<Generation>,
    ) -> Result<Dateistand, VersandFehler> {
        let (herkunft, freitext) = match self.0 {
            Herkunft::Gemischt(teil) => (*teil, true),
            teil => (teil, false),
        };
        let buch = match &herkunft {
            Herkunft::Buch(id) => Some(id.as_str()),
            Herkunft::Seite(s) | Herkunft::Leseseite(s, _)
                if crate::library_layout::gueltiges_buch(s.id()) =>
            {
                Some(s.id())
            }
            Herkunft::Stimme(p) => p
                .buch_id()
                .filter(|id| crate::library_layout::gueltiges_buch(id)),
            _ => None,
        };
        let k = dienst
            .versandklassen(data, buch)
            .await
            .ok_or_else(|| VersandFehler::gesperrt(grund::LESEFEHLER))?;
        if let Some(id) = web {
            let projekt = dienst.projekt(id).await.map_err(|_| gesperrt())?;
            if projekt.archived
                || projekt.web_research_enabled != Some(true)
                || k.projekt(id).is_none_or(|klasse| klasse > Klasse::Internal)
            {
                return Err(gesperrt());
            }
        }
        let ist_buch = buch.is_some();
        let freitext_frei = || !k.geschuetzt();
        let gespraechssperre = match &herkunft {
            Herkunft::Gespraech(id, unbelegt, _) => {
                dienst.gespraechssperre(id, *unbelegt, k.geschuetzt())
            }
            _ => None,
        };
        // Ein konkreter Gesprächsgrund hat Vorrang vor dem unbelegten Freitext.
        let sperrgrund = gespraechssperre.unwrap_or(match &herkunft {
            _ if freitext && !freitext_frei() => grund::UNBESTIMMT,
            Herkunft::Ohne(warum) if !freitext_frei() => warum,
            _ => grund::NUR_LOKAL,
        });
        let mut projekt = None;
        let mut stimme = None;
        let frei = match herkunft {
            Herkunft::Geschuetzt(_) | Herkunft::Gemischt(_) => false,
            Herkunft::Ohne(_) | Herkunft::Eigen => freitext_frei(),
            Herkunft::Buch(id) => {
                k.buchklasse(&id) <= Klasse::Internal
                    && k.buchprojekte
                        .get(&id)
                        .map_or_else(freitext_frei, |klasse| *klasse <= Klasse::Internal)
            }
            Herkunft::Seite(s) => k.seite_frei(&s, dienst, ist_buch),
            Herkunft::Leseseite(s, text) => {
                k.seite_frei(&s, dienst, ist_buch)
                    && (!k.geschuetzt() || text.is_some_and(|m| s.text_passt(m)))
            }
            Herkunft::Recherche(id, text) => k.recherche_frei(dienst, &id, text).await,
            Herkunft::Stimme(p) => {
                let frei = p.unter_sperre(dienst, &k, mit_ablage).await;
                if p.hat_projektantwort() {
                    stimme = Some(p);
                }
                frei
            }
            Herkunft::Gespraech(..) => gespraechssperre.is_none(),
            Herkunft::Projekt(b) => {
                let frei = k
                    .projekt(&b.projekt)
                    .is_some_and(|klasse| klasse <= Klasse::Internal)
                    && dienst.projekt(&b.projekt).await.is_ok_and(|p| !p.archived)
                    && b.gueltig()
                    && b.dateien_frei(dienst, &k).await;
                projekt = Some(b);
                frei
            }
            Herkunft::Besprechungen(ids) => {
                let alle = dienst.quellen.besprechungen().map_err(|_| gesperrt())?;
                ids.iter().all(|id| {
                    alle.iter().any(|b| b.id == *id)
                        && k.klasse(&besprechung_link(id)) <= Klasse::Internal
                })
            }
        };
        #[cfg(test)]
        pause(2).await;
        if !frei || (freitext && !freitext_frei()) {
            return Err(VersandFehler::gesperrt(sperrgrund));
        }
        // Nach allen asynchronen Quellenprüfungen nochmals abgleichen.
        let stand = Dateistand {
            data: data.to_owned(),
            index: k.index,
            einzelbuch: k.einzelbuch,
            projekt,
            stimme,
            generation,
            ablage: match k.ablage {
                Some(alt) => Some((dienst.ablage.clone().ok_or_else(gesperrt)?, alt)),
                None => None,
            },
        };
        if !stand.gleich().await {
            return Err(gesperrt());
        }
        Ok(stand)
    }
}

#[cfg(test)]
tokio::task_local! {
    pub(crate) static TESTBESTAND: (Arc<ProjektDienst>, PathBuf);
    pub(crate) static TESTFRIST: std::time::Duration;
    pub(crate) static TESTBODY: (Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>);
    pub(crate) static TESTUEBERGABE: (Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>);
}

/// Der Zähler gilt für den ganzen Testprozess, auch andere Tests erhöhen ihn.
#[cfg(test)]
pub(crate) fn testfassung() -> u64 {
    FASSUNG.load(Ordering::SeqCst)
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static TESTPAUSE: (u8, Arc<tokio::sync::Barrier>, Arc<tokio::sync::Barrier>);
}

#[cfg(test)]
mod beginn_tests {
    use super::*;

    fn umgebung(profil: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let pfad = dir.path().join("profil.json");
        let inhalt = serde_json::json!({"settings": {"compliance_profile": profil}});
        std::fs::write(&pfad, inhalt.to_string()).unwrap();
        testprofil(&pfad);
        dir
    }

    #[tokio::test]
    async fn anfrage_beginnt_unter_der_profilsperre() {
        let _test = ONLINE_TESTS.lock().await;
        let _dir = umgebung("eu");
        let mut schritt = 0;
        let anfrage = std::future::poll_fn(|cx| {
            schritt += 1;
            if schritt == 1 {
                assert!(SPERRE.try_write().is_err());
                cx.waker().wake_by_ref();
                return std::task::Poll::Pending;
            }
            std::task::Poll::Ready(())
        });
        let stand = profilstand().unwrap();
        assert_eq!(beginnen(stand, anfrage).await, Some(()));
        assert_eq!(schritt, 2);
    }

    #[tokio::test]
    async fn wechsel_vor_beginn_startet_keine_anfrage() {
        let _test = ONLINE_TESTS.lock().await;
        let _dir = umgebung("eu");
        let stand = profilstand().unwrap();
        let wechsel = profil_gewechselt().await.unwrap();
        let begonnen = std::cell::Cell::new(false);
        let anfrage = beginnen(stand, async { begonnen.set(true) });
        tokio::pin!(anfrage);
        assert!(futures_util::poll!(anfrage.as_mut()).is_pending());
        drop(wechsel);
        assert_eq!(anfrage.await, None);
        assert!(!begonnen.get());
    }
}

#[cfg(test)]
async fn pause(stelle: u8) {
    if let Ok((punkt, erreicht, weiter)) = TESTPAUSE.try_with(Clone::clone) {
        if punkt == stelle {
            erreicht.wait().await;
            weiter.wait().await;
        }
    }
}
