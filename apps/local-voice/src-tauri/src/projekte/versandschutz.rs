//! Eine Sperre für Projektbestand, Bibliotheksfassung und Transportübergabe.
use super::dienst::{klasse_aus_text, ProjektDienst};
use super::herkunft::{besprechung_link, buch_id, buch_link, recherche_link, seite_link};
use super::tor::klasse_wirksam;
use super::zustand::{ProjekteZustand, Seitenbindung};
use crate::llm_versand::{fehler::grund, VersandFehler};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use tauri::{AppHandle, Manager};
use tokio::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};
use wai_projekte::Klasse;

static SPERRE: RwLock<()> = RwLock::const_new(());
static FASSUNG: AtomicU64 = AtomicU64::new(0);
static APP: OnceLock<Option<AppHandle>> = OnceLock::new();

// Auch die Kommandozeile braucht das Profil, bevor die Projektverwaltung startet.
static PROFIL: OnceLock<(AppHandle, PathBuf)> = OnceLock::new();
static PROFILSTAND: AtomicU64 = AtomicU64::new(0);

pub(crate) fn profil_installieren(app: &AppHandle) {
    if let Ok(pfad) = crate::portable::resolve_app_data(app, crate::settings::SETTINGS_STORE_PATH) {
        let _ = PROFIL.set((app.clone(), pfad));
    }
}

pub(crate) fn profil_gewechselt() {
    PROFILSTAND.fetch_add(1, Ordering::SeqCst);
}

#[cfg(test)]
thread_local! {
    pub(crate) static TESTPROFIL: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Streng von der Platte lesen. Der Store kann eine Änderung schon vor dem
/// verzögerten Speichern enthalten. Beide Stände müssen den Versand erlauben.
pub(crate) fn profilstand() -> Option<u64> {
    use tauri_plugin_store::StoreExt;
    let stand = PROFILSTAND.load(Ordering::SeqCst);
    #[cfg(test)]
    if let Some(pfad) = TESTPROFIL.with(|p| p.borrow().clone()) {
        return (!crate::mcp::read_ki_sperre(&pfad).ganz_gesperrt()).then_some(0);
    }
    let Some((app, pfad)) = PROFIL.get() else {
        #[cfg(test)]
        return Some(0);
        #[cfg(not(test))]
        return None;
    };
    if crate::mcp::read_ki_sperre(pfad).ganz_gesperrt() {
        return None;
    }
    let store = app
        .store(crate::portable::store_path(
            crate::settings::SETTINGS_STORE_PATH,
        ))
        .ok()?;
    let roh = store.get("settings")?;
    let profil = crate::settings::kundenprofil_streng(roh.as_object()?.get("compliance_profile"));
    (profil != crate::managers::compliance::ComplianceProfile::LocalOnly
        && stand == PROFILSTAND.load(Ordering::SeqCst))
    .then_some(stand)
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

pub(crate) async fn schreiben() -> RwLockWriteGuard<'static, ()> {
    let guard = SPERRE.write().await;
    FASSUNG.fetch_add(1, Ordering::Relaxed);
    guard
}

pub(crate) async fn bibliothek_schreiben() -> RwLockWriteGuard<'static, ()> {
    schreiben().await
}

/// Synchrone Dateibefehle nehmen die Sperre vor den Bibliotheks- und Seitensperren.
/// Auf einem Laufzeitthread darf ein wartender Schreiber den Leser nicht blockieren.
pub(crate) fn bibliothek() -> Result<RwLockWriteGuard<'static, ()>, String> {
    let guard = if tokio::runtime::Handle::try_current().is_ok() {
        SPERRE.try_write().map_err(|_| gesperrt().alte_textform())?
    } else {
        SPERRE.blocking_write()
    };
    FASSUNG.fetch_add(1, Ordering::Relaxed);
    Ok(guard)
}

pub(super) struct Bestand {
    data: PathBuf,
    buch: Option<String>,
    fassung: u64,
    gelesen: std::time::Instant,
    klassen: Arc<Klassen>,
}

pub(super) struct Buchindex {
    data: PathBuf,
    fassung: u64,
    gelesen: std::time::Instant,
    buecher: BTreeMap<String, BTreeSet<String>>,
}

pub(crate) struct Klassen {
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

impl ProjektDienst {
    // Nur unter Leseschutz. Fremde Dateisystemänderungen haben keine
    // Versionsnummer, deshalb auch ohne Schreibzugriff regelmäßig neu lesen.
    async fn bestand(&self, data: &Path, buch: Option<&str>) -> Option<Arc<Klassen>> {
        let fassung = FASSUNG.load(Ordering::Relaxed);
        let mut slot = self.versandbestand.lock().await;
        if let Some(alt) = slot.as_ref() {
            if alt.data == data
                && alt.buch.as_deref() == buch
                && alt.fassung == fassung
                && alt.gelesen.elapsed() < std::time::Duration::from_secs(1)
            {
                return Some(alt.klassen.clone());
            }
        }
        *slot = None;
        let gelesen = std::time::Instant::now();
        let klassen = Arc::new(self.versandklassen(data, buch).await?);
        *slot = Some(Bestand {
            data: data.to_owned(),
            buch: buch.map(str::to_owned),
            fassung,
            gelesen,
            klassen: klassen.clone(),
        });
        Some(klassen)
    }

    async fn buchindex(&self, data: &Path) -> Option<Arc<Buchindex>> {
        let mut slot = self.verz_index.lock().await;
        let fassung = FASSUNG.load(Ordering::Relaxed);
        if let Some(index) = slot.as_ref() {
            if index.data == data
                && index.fassung == fassung
                && index.gelesen.elapsed() < std::time::Duration::from_secs(1)
            {
                return Some(index.clone());
            }
        }
        let data = data.to_owned();
        let index = tokio::task::spawn_blocking(move || {
            let gelesen = std::time::Instant::now();
            let buecher = crate::library_layout::versand_buecher(&data)?;
            Some(Arc::new(Buchindex {
                data,
                fassung,
                gelesen,
                buecher,
            }))
        })
        .await
        .ok()??;
        *slot = Some(index.clone());
        Some(index)
    }

    /// Aufruf unter der gemeinsamen Sperre. Alle direkten Zuordnungen zuerst,
    /// anschließend die Buchfassungen in beiden Richtungen aus demselben Stand.
    pub(super) async fn versandklassen(&self, data: &Path, buch: Option<&str>) -> Option<Klassen> {
        let alle = self
            .verz
            .projekte_auflisten(&self.principal, true)
            .await
            .ok()?;
        let mut k = Klassen {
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
            if let Some(id) = buch {
                let mut gefunden = false;
                for ordner in [crate::library_layout::BIBLIOTHEK, "books"] {
                    let pfad = data
                        .join(ordner)
                        .join(id)
                        .join(crate::library_layout::BUCH_JSON);
                    if !pfad.try_exists().ok()? {
                        continue;
                    }
                    let roh = std::fs::read(pfad).ok()?;
                    let wert: serde_json::Value = serde_json::from_slice(&roh).ok()?;
                    if gefunden || wert.get("id")?.as_str()? != id {
                        return None;
                    }
                    gefunden = true;
                }
                if !gefunden {
                    return None;
                }
                k.links.insert(buch_link(id), Klasse::Public);
            }
            return Some(k);
        }
        let zuordnungen = self.verz.zuordnungsklassen(&self.principal).await.ok()?;
        #[cfg(test)]
        pause(1).await;
        let mut hat_buch = buch.is_some();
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
                hat_buch = true;
            }
        }
        let index = if hat_buch {
            Some(self.buchindex(data).await?)
        } else {
            None
        };
        if let Some(index) = &index {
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
        for (projekt, klasse) in self.recherchen.projektklassen(&self.principal).await.ok()? {
            let raum = k.projekte.get_mut(&projekt)?;
            *raum = (*raum).max(klasse);
            k.befuellt.insert(projekt);
        }
        if self.gespraeche.is_none() && APP.get().is_some() {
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
                    let raum = k.projekte.get_mut(projekt)?;
                    *raum = (*raum).max(klasse);
                    k.befuellt.insert(projekt.clone());
                }
                k.gespraeche.insert(id, (scope.project_id, klasse));
            }
        }
        if let Some(ablage) = &self.ablage {
            let ablage = ablage.clone();
            let dateien = tokio::task::spawn_blocking(move || super::dateien::bestand(&ablage))
                .await
                .ok()?;
            if dateien.unvollstaendig || !dateien.unklar.is_empty() {
                return None;
            }
            k.befuellt
                .extend(dateien.lebend.into_iter().map(|(p, _)| p));
        }
        if let Some(id) = buch {
            let seiten = index.as_ref()?.buecher.get(id)?;
            let mut links: BTreeSet<_> = seiten.iter().map(|s| seite_link(s)).collect();
            links.insert(buch_link(id));
            for (projekt, link, ..) in &zuordnungen {
                if links.contains(link) {
                    let klasse = k.projekt(projekt)?;
                    k.buchprojekte
                        .entry(id.to_owned())
                        .and_modify(|alt| *alt = (*alt).max(klasse))
                        .or_insert(klasse);
                }
            }
        }
        Some(k)
    }

    #[cfg(test)]
    pub(crate) async fn geschuetzter_bestand(&self, data: &Path) -> bool {
        let _g = lesen().await;
        self.versandklassen(data, None)
            .await
            .is_none_or(|k| k.geschuetzt())
    }
}

/// Bei einer gepufferten Anfrage übernimmt der HTTP-Transport den ganzen
/// Körper mit genau einem Poll. Danach darf die Antwort beliebig lange dauern.
/// Der Stream ist nicht wiederholbar. Auch ein nach Abbruch noch gepollter
/// Stream darf keine Nutzdaten mehr liefern.
pub(crate) async fn senden<E>(
    anfrage: reqwest::RequestBuilder,
    schutz: Option<RwLockReadGuard<'static, ()>>,
    fehler: impl FnOnce(reqwest::Error) -> E,
    fristfehler: E,
) -> Result<reqwest::Response, E> {
    let Some(guard) = schutz else {
        return anfrage.send().await.map_err(fehler);
    };
    let dauer = std::time::Duration::from_secs(5);
    #[cfg(test)]
    let dauer = TESTFRIST.try_with(|d| *d).unwrap_or(dauer);
    let frist = tokio::time::Instant::now() + dauer;
    let (client, anfrage) = anfrage.build_split();
    let mut anfrage = match anfrage {
        Ok(anfrage) => anfrage,
        Err(e) => return Err(fehler(e)),
    };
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
    let (sender, empfang) = tokio::sync::oneshot::channel();
    let body = futures_util::stream::once(async move {
        if tokio::time::Instant::now() >= frist || sender.send(()).is_err() {
            return Err(std::io::Error::from(std::io::ErrorKind::TimedOut));
        }
        Ok(bytes)
    });
    *anfrage.body_mut() = Some(reqwest::Body::wrap_stream(body));
    let antwort = client.execute(anfrage);
    tokio::pin!(antwort);
    tokio::select! {
        biased;
        ergebnis = antwort.as_mut() => return ergebnis.map_err(fehler),
        uebernommen = tokio::time::timeout_at(frist, empfang) => {
            if !matches!(uebernommen, Ok(Ok(()))) {
                return Err(fristfehler);
            }
        }
    }
    drop(guard);
    antwort.await.map_err(fehler)
}

fn gesperrt() -> VersandFehler {
    VersandFehler::gesperrt(grund::NUR_LOKAL)
}

/// Die Herkunft ist privat. Ein freier Versand entsteht erst bei der erneuten
/// Prüfung unter Leseschutz. Ein einmal geschützter Lauf bleibt geschützt.
#[derive(Clone)]
pub(crate) struct Nachweis(Herkunft);

#[derive(Clone)]
enum Herkunft {
    Geschuetzt,
    Ohne,
    Buch(String),
    Seite(Seitenbindung),
    Leseseite(Seitenbindung, Option<[u8; 32]>),
    Recherche(String, [u8; 32]),
    Stimme(Arc<crate::voice_call::projekt::StimmPruefung>),
    Gespraech(String),
    Projekt(super::tor::Projektbindung),
    Besprechungen(Vec<String>),
    Gemischt(Box<Herkunft>),
}

tokio::task_local! {
    static HERKUNFT: Nachweis;
}

impl Nachweis {
    pub(crate) fn ohne() -> Self {
        Self(Herkunft::Ohne)
    }

    pub(crate) fn buch(id: &str) -> Self {
        if crate::library_layout::gueltiges_buch(id) {
            Self(Herkunft::Buch(id.to_owned()))
        } else {
            Self::geschuetzt()
        }
    }

    pub(crate) fn geschuetzt() -> Self {
        Self(Herkunft::Geschuetzt)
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

    pub(crate) fn gespraech(
        app: &AppHandle,
        id: Option<&str>,
        nachrichten: &[crate::voice_call::VoiceCallMessage],
    ) -> Self {
        let Some(id) = id else {
            return Self::ohne();
        };
        let Some(store) = app.try_state::<Arc<crate::conversations::store::ConversationStore>>()
        else {
            return Self::geschuetzt();
        };
        let Ok(gespraech) = store.get(id) else {
            return Self::ohne();
        };
        let scope = &gespraech.conversation.scope;
        if scope.project_id.is_some()
            || scope.special_category
            || klasse_aus_text(&scope.data_class).is_none_or(|k| k > Klasse::Internal)
        {
            return Self::geschuetzt();
        }
        // Eine Kennung aus dem Fenster allein belegt den Verlauf nicht.
        if nachrichten.is_empty()
            || nachrichten.iter().any(|n| {
                !gespraech
                    .entries
                    .iter()
                    .any(|e| e.role == n.role && e.text == n.content)
            })
        {
            return Self::ohne();
        }
        Self(Herkunft::Gespraech(id.to_owned()))
    }

    /// Freie Frage und unbelegter Verlauf haben wie im Sprachgespräch ohne
    /// Gesprächskennung keine eigene Herkunft. Der belegte Teil bleibt prüfbar.
    pub(crate) fn mit_freitext(self) -> Self {
        match self.0 {
            Herkunft::Ohne | Herkunft::Geschuetzt | Herkunft::Gemischt(_) => self,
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
        if matches!(scope.0, Herkunft::Geschuetzt) {
            return scope;
        }
        if !ids.is_empty() {
            if !matches!(scope.0, Herkunft::Ohne) {
                return Self::geschuetzt();
            }
            return Self(Herkunft::Besprechungen(ids));
        }
        scope
    }

    pub(crate) async fn mit<T>(self, lauf: impl std::future::Future<Output = T>) -> T {
        let nachweis = if HERKUNFT
            .try_with(|n| matches!(n.0, Herkunft::Geschuetzt))
            .unwrap_or(false)
        {
            Self::geschuetzt()
        } else {
            self
        };
        HERKUNFT.scope(nachweis, lauf).await
    }

    /// Ist unbelegter Text erlaubt, bleibt diese Freigabe bis zur Übergabe
    /// bestehen. Sonst liefert nur eine lokale Modellauskunft den Lokalbeleg.
    pub(crate) async fn ollama(
        self,
        basis: &str,
        modell: &str,
    ) -> Result<Option<RwLockReadGuard<'static, ()>>, VersandFehler> {
        if crate::llm_client::cloud_modell(modell) {
            return self.pruefen().await.map(Some);
        }
        if matches!(self.0, Herkunft::Ohne) {
            if let Ok(guard) = Self::ohne().pruefen().await {
                return Ok(Some(guard));
            }
        }
        if crate::llm_client::ollama_lokal(basis, modell).await {
            return Ok(None);
        }
        self.pruefen().await.map(Some)
    }

    /// Die Übergabe hält den Leser bis zur Übernahme der Nutzdaten.
    pub(crate) async fn pruefen(self) -> Result<RwLockReadGuard<'static, ()>, VersandFehler> {
        self.pruefen_fuer(None).await
    }

    pub(super) async fn web(
        self,
        projekt: &str,
    ) -> Result<RwLockReadGuard<'static, ()>, VersandFehler> {
        self.pruefen_fuer(Some(projekt)).await
    }

    async fn pruefen_fuer(
        self,
        web: Option<&str>,
    ) -> Result<RwLockReadGuard<'static, ()>, VersandFehler> {
        if matches!(self.0, Herkunft::Geschuetzt) {
            return Err(gesperrt());
        }
        #[cfg(test)]
        if let Ok((dienst, data)) = TESTBESTAND.try_with(Clone::clone) {
            return self.pruefen_mit(&dienst, &data, web).await;
        }
        let Some(Some(app)) = APP.get() else {
            #[cfg(test)]
            if APP.get().is_none() {
                return Ok(lesen().await);
            }
            return Err(gesperrt());
        };
        let z = app.try_state::<ProjekteZustand>().ok_or_else(gesperrt)?;
        let d = z.dienste().await.map_err(|_| gesperrt())?;
        let data = crate::commands::pages::data_root(app).map_err(|_| gesperrt())?;
        self.pruefen_mit(&d.projekte, &data, web).await
    }

    async fn pruefen_mit(
        self,
        dienst: &ProjektDienst,
        data: &Path,
        web: Option<&str>,
    ) -> Result<RwLockReadGuard<'static, ()>, VersandFehler> {
        let guard = tokio::time::timeout(std::time::Duration::from_secs(3), lesen())
            .await
            .map_err(|_| gesperrt())?;
        let frei = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            self.freigabe(dienst, data, web),
        )
        .await
        .map_err(|_| gesperrt())??;
        if frei {
            Ok(guard)
        } else {
            Err(gesperrt())
        }
    }

    async fn freigabe(
        self,
        dienst: &ProjektDienst,
        data: &Path,
        web: Option<&str>,
    ) -> Result<bool, VersandFehler> {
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
        let k = dienst.bestand(data, buch).await.ok_or_else(gesperrt)?;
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
        let frei = match herkunft {
            Herkunft::Geschuetzt | Herkunft::Gemischt(_) => false,
            Herkunft::Ohne => freitext_frei(),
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
            Herkunft::Stimme(p) => p.unter_sperre(dienst, &k).await,
            Herkunft::Gespraech(id) => match k.gespraeche.get(&id) {
                Some((None, klasse)) => *klasse <= Klasse::Internal,
                Some((Some(_), _)) => false,
                None => k.projekte.is_empty(),
            },
            Herkunft::Projekt(b) => {
                k.projekt(&b.projekt)
                    .is_some_and(|klasse| klasse <= Klasse::Internal)
                    && dienst.projekt(&b.projekt).await.is_ok_and(|p| !p.archived)
                    && dienst.stand_frei(&b.projekt, &b.stand).await
                    && b.gueltig()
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
        Ok(frei && (!freitext || freitext_frei()))
    }
}

#[cfg(test)]
tokio::task_local! {
    pub(crate) static TESTBESTAND: (Arc<ProjektDienst>, PathBuf);
    pub(crate) static TESTFRIST: std::time::Duration;
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static TESTPAUSE: (u8, Arc<tokio::sync::Barrier>, Arc<tokio::sync::Barrier>);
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
