//! Zustand der Suite-Projekte in der Tauri-App: Dienste werden beim ersten Gebrauch geoeffnet.
//!
//! `projekte.db` und `recherche.db` liegen im Datenordner der App (wie in Corporate LLM PR-6; der
//! gemeinsame Suite-Pfad nach ADR-0026 E1 folgt mit dem Suite-Konto). Das Oeffnen ist traege, damit ein
//! defekter Speicher weder den Start noch Diktat und Vorlesen verhindert: die Befehle melden dann
//! "nicht verfuegbar".

use super::audit::RegisterAudit;
use super::dienst::ProjektDienst;
use super::dokument::Entwurfsablage;
use super::quellen::{Inhalt, ProdQuellen, SeiteKurz};
use super::recherche::{ModellQuelle, RechercheDienst, RechercheStore, RueckrufModell, SearxngWeb};
use super::tor::{Abbruch, DateiAblage, ProjektTor, Ziel, ZielQuelle};
use super::tor_ziel;
use super::{lokaler_principal, Fehler, Res};
use crate::ablage::speicher::AblageEntwurf;
use crate::ablage::zusammenfuehren::Klasse as AblageKlasse;
use crate::managers::meetings::store::MeetingStore;
use crate::voice_call::projekt::LlmWeg;
use async_trait::async_trait;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Manager};
use tokio::sync::OnceCell;
use wai_recherche::Modell;

/// Die Dienste, gemeinsam geoeffnet. `tor` ist das Versandtor der Projekt-KI (lva#365 P4c).
pub struct Dienste {
    pub projekte: Arc<ProjektDienst>,
    pub recherche: Arc<RechercheDienst>,
    pub tor: Arc<ProjektTor>,
}

pub struct ProjekteZustand {
    app: AppHandle,
    verzeichnis: OnceCell<super::aussehen::Speicher>,
    dienste: OnceCell<Arc<Dienste>>,
}

/// Jede Freigabe liest die aktuelle Zuordnung. Fehlende Dienste, Seiten oder
/// unlesbare Bestände erlauben ausschließlich lokale Verarbeitung.
pub(crate) async fn seitenklasse(app: &AppHandle, id: &str) -> wai_projekte::Klasse {
    use crate::commands::pages;
    use wai_projekte::Klasse;
    let Some(zustand) = app.try_state::<ProjekteZustand>() else {
        return Klasse::Restricted;
    };
    let Ok(dienste) = zustand.dienste().await else {
        return Klasse::Restricted;
    };
    let Ok(data) = pages::data_root(app) else {
        return Klasse::Restricted;
    };
    let _g = super::versandschutz::lesen().await;
    if crate::library_layout::gueltige_seite(id) && pages::page_path(app, id).is_err() {
        return Klasse::Restricted;
    }
    dienste.projekte.seitenklasse_gesperrt(&data, id).await
}

/// Ein einmal geschützter Lauf bleibt geschützt. Ein zunächst freier Lauf
/// braucht vor jeder weiteren Netznutzung eine frische Freigabe.
#[derive(Clone)]
pub(crate) struct Seitenbindung {
    id: String,
    quelle: Seitenquelle,
    anfang: wai_projekte::Klasse,
}

#[derive(Clone)]
enum Seitenquelle {
    App(AppHandle),
    #[cfg(test)]
    Test(Arc<std::sync::atomic::AtomicI64>),
}

impl Seitenbindung {
    pub(crate) async fn neu(app: &AppHandle, id: &str) -> Self {
        Self {
            id: id.to_owned(),
            quelle: Seitenquelle::App(app.clone()),
            anfang: seitenklasse(app, id).await,
        }
    }

    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    pub(super) fn vorhanden(&self, _dienst: &ProjektDienst) -> bool {
        match &self.quelle {
            Seitenquelle::App(app) => crate::commands::pages::page_path(app, &self.id).is_ok(),
            #[cfg(test)]
            Seitenquelle::Test(_) => {
                _dienst
                    .quellen
                    .seiten()
                    .ok()
                    .flatten()
                    .is_some_and(|seiten| {
                        seiten
                            .iter()
                            .any(|seite| seite.id == self.id && seite.lesbar)
                    })
            }
        }
    }

    pub(crate) fn text_passt(&self, text: [u8; 32]) -> bool {
        match &self.quelle {
            Seitenquelle::App(app) => crate::commands::pages::page_path(app, &self.id)
                .and_then(|dir| crate::book_ai::page_text(&dir))
                .is_ok_and(|original| crate::voice_call::projekt::merkmal(&original) == text),
            #[cfg(test)]
            Seitenquelle::Test(_) => true,
        }
    }

    pub(crate) fn nachweis(&self) -> super::versandschutz::Nachweis {
        super::versandschutz::Nachweis::seite(self)
    }

    pub(crate) fn anfang_frei(&self) -> bool {
        self.anfang <= wai_projekte::Klasse::Internal
    }

    pub(crate) async fn netz_erlaubt(&self) -> bool {
        if !self.anfang_frei() {
            return false;
        }
        let klasse = match &self.quelle {
            Seitenquelle::App(app) => seitenklasse(app, &self.id).await,
            #[cfg(test)]
            Seitenquelle::Test(klasse) => {
                wai_projekte::Klasse::aus_zahl(klasse.load(std::sync::atomic::Ordering::Acquire))
            }
        };
        klasse <= wai_projekte::Klasse::Internal
    }

    #[cfg(test)]
    pub(crate) fn test(klasse: wai_projekte::Klasse) -> (Self, Arc<std::sync::atomic::AtomicI64>) {
        Self::test_mit_id("page_test", klasse)
    }

    #[cfg(test)]
    pub(crate) fn test_mit_id(
        id: &str,
        klasse: wai_projekte::Klasse,
    ) -> (Self, Arc<std::sync::atomic::AtomicI64>) {
        let aktuell = Arc::new(std::sync::atomic::AtomicI64::new(klasse.zahl()));
        let seite = Self {
            id: id.into(),
            quelle: Seitenquelle::Test(aktuell.clone()),
            anfang: klasse,
        };
        (seite, aktuell)
    }
}

impl ProjekteZustand {
    pub fn neu(app: AppHandle) -> Self {
        Self {
            app,
            verzeichnis: OnceCell::new(),
            dienste: OnceCell::new(),
        }
    }

    /// Auch beim ersten Speichern nur das Verzeichnis öffnen. Der Start der
    /// übrigen Dienste kann Gesprächssperren sichern.
    pub(super) async fn verzeichnis(&self) -> Res<&super::aussehen::Speicher> {
        self.verzeichnis
            .get_or_try_init(|| async {
                let ordner = crate::portable::app_data_dir(&self.app)
                    .map_err(Fehler::speicher)?
                    .join("projekte");
                std::fs::create_dir_all(&ordner).map_err(Fehler::speicher)?;
                super::aussehen::Speicher::oeffnen(&ordner.join("projekte.db")).await
            })
            .await
    }

    pub(crate) async fn aussehen(&self) -> super::aussehen::Werte {
        match self.verzeichnis().await {
            Ok(speicher) => speicher.lesen().await,
            Err(e) => {
                log::warn!("Projektaussehen nicht verfügbar ({})", e.code);
                Default::default()
            }
        }
    }

    /// Die Dienste; beim ersten Aufruf werden die Dateien geoeffnet.
    pub async fn dienste(&self) -> Result<Arc<Dienste>, String> {
        // Ein Fehler wird nicht gemerkt: der naechste Aufruf versucht es erneut.
        self.dienste
            .get_or_try_init(|| self.oeffnen())
            .await
            .cloned()
    }

    async fn oeffnen(&self) -> Result<Arc<Dienste>, String> {
        let store = self
            .app
            .try_state::<Arc<MeetingStore>>()
            .map(|s| s.inner().clone())
            .ok_or_else(|| "Der Besprechungsspeicher ist nicht verfügbar.".to_string())?;
        let verzeichnis = self.verzeichnis().await.map_err(|e| e.message)?.clone();
        let ordner = verzeichnis.ordner().to_owned();
        let dokumentenablage = crate::portable::app_data_dir(&self.app)
            .map_err(|e| e.to_string())?
            .join("ablage");
        let app = self.app.clone();
        let app_seiten = self.app.clone();
        let app_texte = self.app.clone();
        let store_texte = store.clone();
        let quellen = Arc::new(
            ProdQuellen::neu(store.clone(), move || {
                crate::library::library_list(app.clone()).map(|buecher| {
                    buecher
                        .into_iter()
                        .map(|b| Inhalt {
                            id: b.id,
                            titel: b.title,
                        })
                        .collect()
                })
            })
            .mit_seiten(move || {
                crate::commands::pages::seiten_bestand(&app_seiten).map(|alle| {
                    alle.into_iter()
                        .map(|(id, titel, lesbar, _lose)| SeiteKurz { id, titel, lesbar })
                        .collect()
                })
            })
            .mit_texten(move |link, wahl| {
                super::texte::lesen(&app_texte, &store_texte, link, wahl)
            }),
        );
        let audit = Arc::new(RegisterAudit(store));
        let tor_zelle: Arc<OnceLock<Arc<ProjektTor>>> = Arc::new(OnceLock::new());
        let recherche_zelle: Arc<OnceLock<Arc<RechercheDienst>>> = Arc::new(OnceLock::new());
        let rstore = RechercheStore::open(ordner.join("recherche.db"))
            .await
            .map_err(|e| e.message)?;
        let projekte = ProjektDienst::mit_verzeichnis(
            verzeichnis,
            quellen,
            rstore.clone(),
            lokaler_principal(),
        )
        .with_audit(audit.clone())
        .with_ablage(ordner.clone())
        .with_dokumentenablage(dokumentenablage.clone())
        .with_widerruf({
            // Das Tor entsteht erst nach dem Dienst (es liest ihn als Kontextquelle): bis dahin gibt
            // es keinen Lauf, den ein Widerruf treffen koennte.
            let (zelle, rzelle, app) =
                (tor_zelle.clone(), recherche_zelle.clone(), self.app.clone());
            Arc::new(move |projekt: &str| {
                if let Some(tor) = zelle.get() {
                    widerruf_melden(&app, &tor.widerrufen(projekt));
                }
                // Gehaltene Recherchen mit Projektkontext verlieren dabei ihre Texte (lva#365 P4c-3).
                if let Some(r) = rzelle.get() {
                    r.halte_widerrufen();
                }
            })
        });
        let mut projekte = projekte;
        projekte.gespraeche = self
            .app
            .try_state::<Arc<crate::conversations::store::ConversationStore>>()
            .map(|s| s.inner().clone());
        projekte.gespraeche_fehlen = projekte.gespraeche.is_none();
        projekte.sperren_beim_start().await;
        let projekte = Arc::new(projekte);
        let tor = Arc::new(ProjektTor::neu(
            projekte.clone(),
            Arc::new(AppZiel {
                app: self.app.clone(),
            }),
            Arc::new(DateiAblage::neu(dokumentenablage)),
            ordner.clone(),
        ));
        let _ = tor_zelle.set(tor.clone());
        let recherche = RechercheDienst::open(
            rstore,
            projekte.clone(),
            Arc::new(AppModelle {
                app: self.app.clone(),
            }),
            Arc::new(SearxngWeb::default()),
            lokaler_principal(),
        )
        .await
        .map_err(|e| e.message)?
        .with_audit(audit)
        // Recherche mit Projektkontext (P4c-3): Kontext, Klassen und Ziel vom Tor, Versand über den
        // einen Sendeweg der Projekt-KI.
        .with_projekt_ki(tor.clone(), Arc::new(LlmWeg));
        let recherche = Arc::new(recherche);
        // Halte mit Projekttexten verfallen auch dann, wenn niemand die Oberfläche öffnet.
        recherche.aufraeumen_aktivieren();
        let _ = recherche_zelle.set(recherche.clone());
        Ok(Arc::new(Dienste {
            projekte,
            recherche,
            tor,
        }))
    }

    /// Bricht laufende Projektläufe mit Ablage-Inhalten ab (Freigaben, Klassen, Papierkorb oder
    /// Ordner der Ablage haben sich geändert). Sind die Dienste noch nicht geöffnet, kann es keinen
    /// Lauf geben.
    pub fn widerrufen_ablage(&self) {
        if let Some(d) = self.dienste.get() {
            widerruf_melden(&self.app, &d.tor.widerrufen_ablage());
            d.recherche.halte_widerrufen();
        }
    }
}

/// Meldet der Oberfläche abgebrochene Projektläufe (Ereignis `revoked` je Anfrage, stoppt auch die
/// Sprachausgabe dieser Anfrage). Es trifft genau die Anfragen, die das Tor nennt; ohne abgebrochenen
/// Lauf geschieht nichts. Antworten mit App-Kontext, Notizbuch und anderer Projekte bleiben.
fn widerruf_melden(app: &AppHandle, ids: &[String]) {
    if !ids.is_empty() {
        crate::voice_call::revoke_requests(app, ids);
    }
}

/// Darf ein Gespräch an dieses Projekt gebunden werden? Die Kennung muss gültig sein, das Projekt muss
/// es geben und darf nicht archiviert sein (lva#365 P4c-2). Der Fehlertext enthält keine Titel. Bei
/// Erfolg: Datenklasse und Sonderkategorie des Projekts für das neue Gespräch.
pub async fn projekt_fuer_gespraech(app: &AppHandle, id: &str) -> Result<(String, bool), String> {
    if !super::herkunft::suite_id_gueltig(id) {
        return Err("projekt.ungueltig: Das Projekt ist nicht verfügbar.".to_string());
    }
    let z = app
        .try_state::<ProjekteZustand>()
        .ok_or_else(|| "Die Projekte sind nicht verfügbar.".to_string())?;
    let p = z
        .dienste()
        .await?
        .projekte
        .projekt(id)
        .await
        .map_err(|_| "projekt.ungueltig: Das Projekt ist nicht verfügbar.".to_string())?;
    let sicht = super::dienst::proj_aus(&p, 0);
    if sicht.archived {
        return Err("projekt.ungueltig: Das Projekt ist nicht verfügbar.".to_string());
    }
    Ok((sicht.data_class, sicht.special_category))
}

/// Nach einer Änderung an der Dokumentenablage (Befehle in `ablage/befehle.rs`): laufende Projektläufe
/// mit Ablage-Inhalten abbrechen.
pub fn ablage_geaendert(app: &AppHandle) {
    if let Some(z) = app.try_state::<ProjekteZustand>() {
        z.widerrufen_ablage();
    }
}

/// Die Dokumentenablage der App für KI-Entwürfe des Projekts (lva#365 P4c-3): wie der Befehl der Ablage
/// mit Index-Abgleich und Textarbeiter, aber mit der Mindestklasse des Tors als festem Parameter.
pub struct AppEntwurf(pub AppHandle);

/// Der Code einer Fehlermeldung der Ablage (`<code>: <text>`); nur der Code verlässt diese Stelle, nie
/// der Text.
fn ablage_code(meldung: &str) -> String {
    let code = meldung.split(':').next().unwrap_or_default();
    let sauber = !code.is_empty()
        && code
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.'));
    let ergebnis = if sauber { code } else { "ablage.speicher" };
    ergebnis.to_string()
}

#[async_trait]
impl Entwurfsablage for AppEntwurf {
    async fn anlegen(
        &self,
        ordner: Option<&str>,
        name: &str,
        inhalt_md: &str,
        quellen: &[String],
        mindestklasse: AblageKlasse,
    ) -> Result<AblageEntwurf, String> {
        crate::ablage::befehle::entwurf_fuer_projekt(
            &self.0,
            ordner.map(str::to_string),
            name.to_string(),
            inhalt_md.to_string(),
            quellen.to_vec(),
            mindestklasse,
        )
        .await
        .map_err(|e| ablage_code(&e))
    }
}

/// Ziel des Versandtors: aus den Einstellungen bestimmt, nie aus der Oberflaeche. Ein lokales Ziel
/// startet den Server vor dem Kontextlesen und bindet die Adresse (`pinned_local`).
struct AppZiel {
    app: AppHandle,
}

#[async_trait]
impl ZielQuelle for AppZiel {
    async fn ziel(&self, funktion: &str, modell: Option<&str>) -> Result<Ziel, Abbruch> {
        let einstellungen = crate::settings::get_settings(&self.app);
        let heute = crate::managers::compliance::today();
        let ziel = tor_ziel::aus_einstellungen(&einstellungen, funktion, modell, &heute, None)?;
        if !ziel.anbieter.lokal {
            return Ok(ziel);
        }
        let unklar = Abbruch::ZielUnklar {
            code: tor_ziel::CODE_ZIEL_LOKAL,
        };
        let adresse = crate::managers::llm::ensure_local(&ziel.modell)
            .await
            .map_err(|_| unklar.clone())?;
        let kontext = crate::managers::llm::context_for_model(&ziel.modell).await;
        let mut ziel =
            tor_ziel::aus_einstellungen(&einstellungen, funktion, modell, &heute, Some(kontext))?;
        ziel.pinned_local = Some(adresse);
        Ok(ziel)
    }
}

/// Startet die Pflege im Hintergrund: Abgleich der Loeschungen und Aufbewahrung der Recherchen, danach
/// stuendlich. Fehler werden nur als Code protokolliert (keine Inhalte).
pub fn pflege_starten(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Some(z) = app.try_state::<ProjekteZustand>() {
            if let Ok(d) = z.dienste().await {
                let _ = d.projekte.projektordner_angleichen().await;
            }
        }
        // Der Besprechungsspeicher wird erst spaeter im Start bereitgestellt.
        tokio::time::sleep(Duration::from_secs(60)).await;
        loop {
            if let Some(z) = app.try_state::<ProjekteZustand>() {
                if let Ok(d) = z.dienste().await {
                    pflege(&d).await;
                }
            }
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
    });
}

async fn pflege(d: &Dienste) {
    if let Err(e) = d.projekte.aussehen.pflegen(&d.projekte.principal).await {
        log::warn!("Pflege des Projektaussehens fehlgeschlagen ({})", e.code);
    }
    let _ = d.projekte.projektordner_angleichen().await;
    if let Err(e) = d.projekte.dateien_wiederanlauf().await {
        log::warn!(
            "projekte: Wiederanlauf der Projektdateien fehlgeschlagen ({})",
            e.code
        );
    }
    if let Err(e) = d.projekte.abgleichen().await {
        log::warn!("projekte: Abgleich fehlgeschlagen ({})", e.code);
    }
    if let Err(e) = d.projekte.aufbewahrung_recherchen().await {
        log::warn!("projekte: Aufbewahrung fehlgeschlagen ({})", e.code);
    }
    if let Err(e) = d.projekte.verwaiste_recherchen_raeumen().await {
        log::warn!(
            "projekte: Aufraeumen verwaister Dokumente fehlgeschlagen ({})",
            e.code
        );
    }
    if let Err(e) = d.projekte.verwaiste_projektordner_raeumen().await {
        log::warn!(
            "projekte: Aufraeumen verwaister Projektordner fehlgeschlagen ({})",
            e.code
        );
    }
}

/// Sprachmodell der Recherche: der in den Einstellungen gewaehlte Anbieter, aufgeloest beim Aufruf.
/// Die Klassenregel (Cloud-Modell nur bis INTERNAL) prueft `RueckrufModell`.
struct AppModelle {
    app: AppHandle,
}

impl ModellQuelle for AppModelle {
    #[allow(deprecated)]
    fn modell(&self, _model_id: &str) -> Arc<dyn Modell> {
        let einstellungen = crate::settings::get_settings(&self.app);
        let aufgeloest = crate::managers::meetings::llm_call::resolve_provider(&einstellungen);
        let lokal = aufgeloest
            .as_ref()
            .map(|(p, _, _)| crate::managers::llm::is_local(p))
            .unwrap_or(false);
        let name = aufgeloest
            .as_ref()
            .map(|(_, m, _)| m.clone())
            .unwrap_or_else(|_| "kein-modell".into());
        Arc::new(RueckrufModell::neu(
            &name,
            lokal,
            move |anweisung, eingabe| {
                let aufgeloest = aufgeloest.clone();
                Box::pin(async move {
                    let (provider, modell, schluessel) = aufgeloest?;
                    let antwort = crate::llm_versand::uebergang::send_chat_completion_checked(
                        crate::managers::usage::Purpose::Chat,
                        &provider,
                        schluessel,
                        &modell,
                        eingabe,
                        Some(anweisung),
                        None,
                        None,
                        None,
                    )
                    .await?;
                    antwort
                        .content
                        .ok_or_else(|| "Antwort ohne Inhalt".to_string())
                })
            },
        ))
    }
}

/// Ist ein Anbieter mit Modell eingestellt? Sonst der verstaendliche Grund (ohne Inhalte).
pub fn modell_bereit(app: &AppHandle) -> Res<()> {
    let einstellungen = crate::settings::get_settings(app);
    crate::managers::meetings::llm_call::resolve_provider(&einstellungen)
        .map(|_| ())
        .map_err(|m| super::Fehler::neu("recherche.no_model", m))
}
