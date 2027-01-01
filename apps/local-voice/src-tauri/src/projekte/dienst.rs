//! Suite-Projekte in Local Voice AI: Verknuepfung der Besprechungsordner und Buecher, Abgleich der
//! Loeschung (ADR-0026 PR-7).
//!
//! Ein Besprechungsordner kann auf ein Suite-Projekt zeigen (`meeting_folders.projekt_id`). Seine
//! Besprechungen erscheinen im Projektordner als Eintraege `wai://lva/besprechung/<id>` (Art
//! `meeting`), die nur auf die Besprechung zeigen. Buecher der Bibliothek lassen sich einem Projekt
//! zuordnen (`wai://lva/buch/<id>`, Art `book`); das ist nur der Verweis. Recherchen liegen als
//! `wai://lva/recherche/<id>` (Art `document`: `research` ist laut Vertrag Corporate LLM vorbehalten).
//!
//! Sicherheitsentscheidungen:
//! - Mandant und Person kommen aus dem `Principal`; fremde Datensaetze sind "nicht gefunden".
//! - Die Datenklasse des Suite-Projekts begrenzt die Zuordnung (`KlasseUeberProjekt`): Besprechungen
//!   (`PERSONAL`) werden in ein niedriger eingestuftes Projekt nicht still aufgenommen, sondern
//!   uebersprungen und gezaehlt.
//! - Rechte werden bei jedem Auflisten neu geprueft (`LvaHerkunft` ist eine frische Momentaufnahme).
//! - Loeschkaskade: verschwindet die Herkunft, entfernt `abgleich` den Eintrag und stellt eine
//!   Meldung in die Outbox; dieser Dienst bestaetigt nur Meldungen fuer Verweise der eigenen App
//!   (`wai://lva/`) und laesst fremde stehen. Wird das Suite-Projekt geloescht, loest der Dienst die
//!   Verknuepfung der Ordner und loescht dessen Recherche-Dokumente.
//! - Protokoll ohne Inhalte.

use super::audit::{AuditEreignis, AuditSenke};
use super::dateien;
use super::gemeinsam;
use super::herkunft::{
    ablage_id, ablage_klasse, ablage_link, besprechung_id, besprechung_link, buch_id, buch_link,
    id_gueltig, projektdatei_id, projektdatei_link, recherche_id, recherche_link, seite_link,
    suite_id_gueltig, LvaHerkunft, KLASSE_BESPRECHUNG, KLASSE_BUCH, KLASSE_DATEI, KLASSE_SEITE,
    LINK_APP,
};
use super::kontext::{self, Form, Kontext, KontextForm, Mitglied, Schalter, Sorte};
use super::quellen::LvaQuellen;
use super::recherche::RechercheStore;
use super::{Fehler, Res};
use crate::ablage::speicher::{Ablage, AblageSicht, OrdnerVorschau};
use serde::Serialize;
use specta::Type;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use wai_projekte::{
    Aenderung, Art, Eintragsansicht, Klasse, LoeschBericht, NeuerEintrag, NeuesProjekt, Projekt,
    ProjektFehler, Projektverzeichnis, ZugeordnetDurch,
};
use wai_security::Principal;

/// Hoechstlaenge von Titeln in Eintraegen (Vertrag `project-entry.title`).
const MAX_TITEL: usize = 300;
/// Freischaltung der KI im Projekt (lva#365 P4c-4, Codex-Auflage 3). Alle Wege (Chat, Sprache,
/// Recherche, KI-Dokument, Stapel) laufen über das Versandtor (`tor.rs`); erst damit ist die Sperre
/// aufgehoben.
///
/// **Rückbau:** Dieser eine Wert. Mit `false` liefert `kontext_fuer_ki` nichts, und das Tor bricht jeden
/// Weg vor dem Versand mit `projekt.ki_gesperrt` ab („in dieser Version abgeschaltet“); die Daten bleiben
/// unverändert. Die Oberfläche fragt den Wert nicht ab: Die Einstiege bleiben bedienbar und melden die
/// Abschaltung beim Senden mit dem Text dieses Codes. Die Tests bleiben dabei grün: Die Funktionstests
/// laufen über eine Testquelle (`tests_p4c::TestQuelle`) und kennen den Wert nicht; die Abnahme gegen den
/// echten Dienst (`abnahme_9_*`, `ohne_tor_kein_kontext`) setzt `true` voraus und prüft bei `false` stattdessen,
/// dass nichts herauskommt; den Rückbau stellen die Tests `gesetzte_sperre_*` je Weg nach.
const PROJEKT_KI_FREIGEGEBEN: bool = true;

/// Ist die Sperre der Projekt-KI aufgehoben? Das Versandtor (`tor.rs`) fragt vor allem anderen.
pub(super) const fn ki_freigegeben() -> bool {
    PROJEKT_KI_FREIGEGEBEN
}

/// Meldet, dass sich der Kontext eines Projekts geändert hat (`"*"` = aller Projekte): das Versandtor
/// bricht dann laufende Antworten ab (P4c, Widerruf).
pub type Widerruf = Arc<dyn Fn(&str) + Send + Sync>;

impl From<ProjektFehler> for Fehler {
    fn from(e: ProjektFehler) -> Self {
        let (code, message) = match &e {
            ProjektFehler::NichtGefunden => ("projekte.not_found", "Nicht gefunden".to_string()),
            ProjektFehler::RevisionKonflikt { .. } => (
                "projekte.conflict",
                "Das Projekt wurde zwischenzeitlich geändert. Bitte neu laden.".to_string(),
            ),
            ProjektFehler::KlasseUeberProjekt => (
                "projekte.class",
                "Die Datenklasse liegt über der des Suite-Projekts. Das Projekt müsste zuerst hochgestuft werden."
                    .to_string(),
            ),
            ProjektFehler::KeinHerkunftsrecht => (
                "projekte.denied",
                "Kein Leserecht an der Herkunft des Eintrags.".to_string(),
            ),
            ProjektFehler::Archiviert => (
                "projekte.archived",
                "Das Suite-Projekt ist archiviert.".to_string(),
            ),
            ProjektFehler::SchemaNeuer { .. } => return schema_neuer(),
            ProjektFehler::Doppelt => (
                "projekte.duplicate",
                "Der Eintrag ist dem Projekt bereits zugeordnet.".to_string(),
            ),
            ProjektFehler::Ungueltig(_)
            | ProjektFehler::LinkUngueltig(_)
            | ProjektFehler::ArtPasstNichtZurApp
            | ProjektFehler::HerabstufenGesperrt
            | ProjektFehler::PlanVergeben
            | ProjektFehler::ProjektHatPlan => ("projekte.invalid", e.to_string()),
            ProjektFehler::Speicher(m) => ("projekte.storage", m.clone()),
        };
        Fehler { code, message }
    }
}

pub(super) fn schema_neuer() -> Fehler {
    Fehler::neu(
        "projekte.schema",
        "Das Projektverzeichnis stammt von einer neueren App-Version. Bitte die App aktualisieren (nur lesend).",
    )
}

fn clip(s: &str, n: usize) -> String {
    s.trim().chars().take(n).collect()
}

/// Klasse in der Schreibweise des Vertrags (`DataClass`), wie sie die Oberflaeche erwartet.
pub fn klasse_text(k: Klasse) -> &'static str {
    match k {
        Klasse::Public => "PUBLIC",
        Klasse::Internal => "INTERNAL",
        Klasse::Personal => "PERSONAL",
        Klasse::Special => "SPECIAL",
        Klasse::Restricted => "RESTRICTED",
    }
}

pub fn klasse_aus_text(s: &str) -> Option<Klasse> {
    Some(match s {
        "PUBLIC" => Klasse::Public,
        "INTERNAL" => Klasse::Internal,
        "PERSONAL" => Klasse::Personal,
        "SPECIAL" => Klasse::Special,
        "RESTRICTED" => Klasse::Restricted,
        _ => return None,
    })
}

fn art_text(a: Art) -> String {
    serde_json::to_value(a)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| "document".into())
}

// ---------------------------------------------------------------- Sichten fuer die Oberflaeche

/// Suite-Projekt in der Sicht der Oberflaeche.
#[derive(Debug, Clone, Serialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SuiteProjekt {
    pub symbol: Option<String>,
    pub farbe: Option<String>,
    #[serde(rename = "projektordner")]
    pub projektordner: bool,
    pub id: String,
    pub title: String,
    pub goal: Option<String>,
    pub data_class: String,
    pub special_category: bool,
    pub archived: bool,
    /// Web ist fuer dieses Projekt freigegeben (Opt-in, protokolliert).
    pub web_research_enabled: bool,
    pub entry_count: u32,
    pub revision: String,
}

/// Eintrag des Projektordners. Ohne Leserecht fehlen `title` und `subtitle` (`available` = false).
#[derive(Debug, Clone, Serialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EintragSicht {
    pub id: String,
    pub kind: String,
    pub title: Option<String>,
    pub subtitle: Option<String>,
    pub origin_app: Option<String>,
    pub data_class: Option<String>,
    pub available: bool,
    pub assigned_at: Option<String>,
    /// `person` oder `automation`.
    pub assigned_by: Option<String>,
    /// Verweis auf die Herkunft (`wai://lva/...`), nur bei lesbaren Eintraegen.
    pub link: Option<String>,
}

/// Datei im Projektordner ohne Journaleintrag (Absturz), zum bewussten Aufnehmen angeboten.
#[derive(Debug, Clone, Serialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GefundeneDatei {
    pub id: String,
    pub name: String,
    pub size: f64,
}

/// Ergebnis des Abgleichs eines Ordners mit seinem Suite-Projekt.
#[derive(Debug, Clone, Default, Serialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncBericht {
    /// Neu zugeordnete Besprechungen.
    pub zugeordnet: u32,
    /// Bereits zugeordnete Besprechungen.
    pub bereits: u32,
    /// Nicht zugeordnet, weil ihre Datenklasse ueber der des Suite-Projekts liegt.
    pub uebersprungen: u32,
    /// Eintraege, die den Ordner verlassen haben oder deren Herkunft nicht mehr existiert.
    pub entfernt: u32,
    /// Nicht zugeordnet, weil das Herkunftsrecht fehlt (lva#1211: Ordner bleibt im Angleich offen).
    #[serde(skip)]
    #[specta(skip)]
    pub ohne_recht: u32,
}

/// Was beim Loeschen eines Suite-Projekts mitging.
#[derive(Debug, Clone, Default, Serialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LoeschErgebnis {
    pub eintraege_entfernt: u32,
    pub ordner_geloest: u32,
    pub recherchen_geloescht: u32,
    pub externe_kopien: u32,
}

// ---------------------------------------------------------------- Dienst

type Dokumentverweis = (String, bool, crate::ablage::zusammenfuehren::Klasse);

// Reihenfolge für A1: Projektvorgang, Versandsperre, Ablage (nur try_lock).
// Für lange Ablagearbeit die Versandsperre vorher abgeben.
// Der Vorgang bleibt bis zur Auflösung eines Löschauftrags exklusiv.
static PROJEKTVORGANG: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

type Vorgang = Arc<tokio::sync::MutexGuard<'static, ()>>;
type Schreibschutz = (
    tokio::sync::RwLockWriteGuard<'static, ()>,
    Option<tokio::sync::oneshot::Sender<()>>,
);

#[cfg(test)]
tokio::task_local! {
    pub(crate) static IM_ANGLEICH: std::cell::RefCell<Option<(
        tokio::sync::oneshot::Sender<()>,
        std::sync::mpsc::Receiver<()>,
    )>>;
    pub(crate) static VOR_KONTEXT_SETZEN: std::cell::RefCell<Option<Box<dyn FnOnce() + Send>>>;
    pub(crate) static ABLAGE_BELEGT: std::cell::RefCell<Option<tokio::sync::oneshot::Sender<()>>>;
    pub(crate) static VOR_PROJEKTARBEIT: std::cell::RefCell<Option<(
        tokio::sync::oneshot::Sender<()>,
        tokio::sync::oneshot::Receiver<()>,
    )>>;
}

pub struct ProjektDienst {
    pub(super) verz: Arc<Projektverzeichnis>,
    pub(crate) aussehen: super::aussehen::Speicher,
    pub(super) quellen: Arc<dyn LvaQuellen>,
    pub(super) recherchen: RechercheStore,
    pub(super) principal: Principal,
    audit: Option<Arc<dyn AuditSenke>>,
    /// Projektordner der App (`projekte/`): Kontextauswahl und Projektdateien (lva#365 P4).
    pub(super) ablage: Option<PathBuf>,
    /// Dokumentenablage (`<Datenordner>/ablage`): Leserecht und Klasse der Verweisart `ablage`
    /// (Spec Ablage §11, D3-Vorbau).
    dokumentenablage: Option<PathBuf>,
    /// Widerruf nach jeder Änderung, die den Kontext eines Projekts betrifft (P4c-1).
    widerruf: Option<Widerruf>,
    /// Buchfassungen derselben Bibliotheksversion. Nur unter der Versandsperre verwenden.
    pub(super) versandbestand: tokio::sync::Mutex<Option<super::versandschutz::Bestand>>,
    pub(super) verz_index: tokio::sync::Mutex<Option<Arc<super::versandschutz::Buchindex>>>,
    pub(super) gespraeche: Option<Arc<crate::conversations::store::ConversationStore>>,
    /// Der Gesprächsspeicher der App ging nicht auf: Seine Sperren lassen sich nicht sichern.
    pub(super) gespraeche_fehlen: bool,
}

pub(super) fn proj_aus(p: &Projekt, anzahl: u32) -> SuiteProjekt {
    SuiteProjekt {
        symbol: None,
        farbe: None,
        projektordner: true,
        id: p.id.clone(),
        title: p.title.clone(),
        goal: p.goal.clone(),
        data_class: klasse_text(p.data_class).into(),
        special_category: p.special_category,
        archived: p.archived,
        web_research_enabled: p.web_research_enabled == Some(true),
        entry_count: anzahl,
        revision: p.revision.to_string(),
    }
}

fn zuordnung_unklar() -> Fehler {
    Fehler::neu(
        "ablage.projektordner_unklar",
        "Die Zuordnung der Projektordner ist unklar.",
    )
}

fn dateien_belegt() -> Fehler {
    Fehler::neu(
        "projekte.dateien_belegt",
        "Die Dateien sind noch beschäftigt. Bitte erneut versuchen.",
    )
}

fn loeschfehler(e: crate::ablage::Fehler) -> Fehler {
    if e.code == "ablage.projektordner_geaendert" {
        return Fehler::neu("ablage.projektordner_geaendert", e.message);
    }
    zuordnung_unklar()
}

fn quelle(e: String) -> Fehler {
    Fehler::neu("projekte.quelle", e)
}

/// Die angezeigte Auswahl ist nicht mehr die gespeicherte (Code für die Oberfläche: neu laden).
fn stand_veraltet() -> Fehler {
    Fehler::neu(
        "projekte.stand_veraltet",
        "Die Auswahl hat sich seit der Anzeige geändert. Bitte neu laden.",
    )
}

impl ProjektDienst {
    /// Oeffnet (und migriert) das Projektverzeichnis. Eine neuere Schemaversion oeffnet nur lesend.
    #[cfg(test)]
    pub async fn open(
        pfad: impl AsRef<Path>,
        quellen: Arc<dyn LvaQuellen>,
        recherchen: RechercheStore,
        principal: Principal,
    ) -> Res<Self> {
        let aussehen = super::aussehen::Speicher::oeffnen(pfad.as_ref()).await?;
        Ok(Self::mit_verzeichnis(
            aussehen, quellen, recherchen, principal,
        ))
    }

    pub(super) fn mit_verzeichnis(
        aussehen: super::aussehen::Speicher,
        quellen: Arc<dyn LvaQuellen>,
        recherchen: RechercheStore,
        principal: Principal,
    ) -> Self {
        Self {
            verz: aussehen.verzeichnis.clone(),
            aussehen,
            quellen,
            recherchen,
            principal,
            audit: None,
            ablage: None,
            dokumentenablage: None,
            widerruf: None,
            versandbestand: tokio::sync::Mutex::new(None),
            verz_index: tokio::sync::Mutex::new(None),
            gespraeche: None,
            gespraeche_fehlen: false,
        }
    }

    #[cfg(test)]
    pub(crate) fn gespraeche_fuer_test(
        &mut self,
        store: Arc<crate::conversations::store::ConversationStore>,
    ) {
        self.gespraeche = Some(store);
    }

    /// Projektordner für Kontextauswahl und Projektdateien (lva#365 P4).
    pub fn with_ablage(mut self, ablage: impl Into<PathBuf>) -> Self {
        self.ablage = Some(ablage.into());
        self
    }

    /// Dokumentenablage für die Verweisart `ablage` (D3-Vorbau).
    pub fn with_dokumentenablage(mut self, dir: impl Into<PathBuf>) -> Self {
        self.dokumentenablage = Some(dir.into());
        self
    }

    /// Widerruf für das Versandtor: wird nach jeder Änderung am Kontext eines Projekts gerufen
    /// (Schalten, Form/Fassung, Entfernen, Lösen eines Ordners, Löschen, Abgleich, Web-Freigabe). Er
    /// muss schnell und ohne Warten sein. Ein Quelltest (`tests_p4c`) hält fest, welche Pfade ihn rufen.
    /// Eine Änderung der Klasse oder die Archivierung eines Projekts gibt es in der App noch nicht
    /// (`wai-projekte` kennt sie, der Dienst bietet keinen Pfad dafür an); das Tor prüft beides beim
    /// Abschluss ohnehin neu. Kommt ein solcher Pfad dazu, muss er hier widerrufen.
    pub fn with_widerruf(mut self, f: Widerruf) -> Self {
        self.widerruf = Some(f);
        self
    }

    fn widerrufen(&self, projekt: &str) {
        if let Some(f) = &self.widerruf {
            f(projekt);
        }
    }

    fn ablage(&self) -> Res<&Path> {
        self.ablage
            .as_deref()
            .ok_or_else(|| Fehler::neu("projekte.storage", "Kein Projektordner verfügbar."))
    }

    pub fn with_audit(mut self, a: Arc<dyn AuditSenke>) -> Self {
        self.audit = Some(a);
        self
    }

    #[cfg(test)]
    pub fn verzeichnis(&self) -> &Projektverzeichnis {
        &self.verz
    }

    fn protokoll(&self, aktion: &str, objekt: &str, status: &str, code: &str) {
        if let Some(a) = &self.audit {
            a.aufzeichnen(AuditEreignis {
                aktion: aktion.into(),
                objekt: objekt.into(),
                status: status.into(),
                code: code.into(),
                dauer_ms: 0,
            });
        }
    }

    /// Frische Momentaufnahme aller Urspruenge: Besprechungen, Buecher und Recherchen.
    pub async fn herkunft(&self) -> Res<LvaHerkunft> {
        let (_g, dokumente) = self.lesen_mit_dokumenten().await?;
        self.herkunft_mit(&dokumente).await
    }

    async fn dokumentverweise(&self) -> Res<Option<Vec<Dokumentverweis>>> {
        if self.dokumentenablage.is_none() {
            return Ok(Some(Vec::new()));
        }
        let a = self.dokumente()?;
        tokio::task::spawn_blocking(move || {
            let _ablage = crate::ablage::versuchen()?;
            Some(a.verweise_gesperrt().map_err(|_| zuordnung_unklar()))
        })
        .await
        .map_err(|_| zuordnung_unklar())?
        .transpose()
    }

    // Ein abgebender Worker kann die Ablage noch kurz halten. Nur außerhalb
    // der Lesesperre erneut versuchen, auch bei parallelen Ansichten.
    async fn lesen_mit_dokumenten(
        &self,
    ) -> Res<(
        tokio::sync::RwLockReadGuard<'static, ()>,
        Vec<Dokumentverweis>,
    )> {
        for versuch in 0..=50 {
            let lesen = super::versandschutz::lesen().await;
            if let Some(dokumente) = self.dokumentverweise().await? {
                return Ok((lesen, dokumente));
            }
            drop(lesen);
            if versuch < 50 {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        }
        Err(dateien_belegt())
    }

    /// Der synchrone Mutex bleibt auf seinem Worker. Beim Verlassen des
    /// Schreibwegs (auch bei Abbruch) beendet der Sender die Haltezeit.
    async fn schreiben_mit_ablage<T: Send + 'static>(
        &self,
        pruefen: impl Fn(&Ablage) -> Res<T> + Send + Sync + 'static,
    ) -> Res<(Schreibschutz, T)> {
        let pruefen = Arc::new(pruefen);
        for versuch in 0..=50 {
            let versand = super::versandschutz::schreiben().await;
            let a = self.dokumente()?;
            let pruefen = pruefen.clone();
            let (bereit, ergebnis) = tokio::sync::oneshot::channel();
            let (freigabe, warten) = tokio::sync::oneshot::channel();
            tokio::task::spawn_blocking(move || {
                let Some(_ablage) = crate::ablage::versuchen() else {
                    let _ = bereit.send(None);
                    return;
                };
                if bereit.send(Some(pruefen(&a))).is_ok() {
                    let _ = warten.blocking_recv();
                }
            });
            if let Some(stand) = ergebnis.await.map_err(|_| zuordnung_unklar())? {
                let stand = stand?;
                return Ok(((versand, Some(freigabe)), stand));
            }
            drop(freigabe);
            drop(versand);
            if versuch < 50 {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        }
        Err(dateien_belegt())
    }

    async fn schreiben_mit_dokumenten(&self) -> Res<(Schreibschutz, Vec<Dokumentverweis>)> {
        if self.dokumentenablage.is_none() {
            return Ok(((self.schreiben_gesichert().await?, None), Vec::new()));
        }
        let stand = self
            .schreiben_mit_ablage(|a| a.verweise_gesperrt().map_err(|_| zuordnung_unklar()))
            .await?;
        self.gespraechssperren_sichern().await?;
        Ok(stand)
    }

    async fn herkunft_mit(&self, dokumente: &[Dokumentverweis]) -> Res<LvaHerkunft> {
        let mut h = LvaHerkunft::neu(&self.principal.tenant().0);
        for b in self.quellen.besprechungen().map_err(quelle)? {
            if id_gueltig(&b.id) {
                h.hinzufuegen(besprechung_link(&b.id), true, KLASSE_BESPRECHUNG);
            }
        }
        for b in self.quellen.buecher().map_err(quelle)? {
            if id_gueltig(&b.id) {
                h.hinzufuegen(buch_link(&b.id), true, KLASSE_BUCH);
            }
        }
        if let Some(seiten) = self.quellen.seiten().map_err(quelle)? {
            h.seiten_beurteilen();
            for s in seiten {
                if id_gueltig(&s.id) {
                    h.hinzufuegen(seite_link(&s.id), s.lesbar, KLASSE_SEITE);
                }
            }
        }
        if let Some(ablage) = &self.ablage {
            let b = dateien::bestand(ablage);
            for p in &b.gelesen {
                h.projektdateien_beurteilen(p);
            }
            for (p, d) in &b.lebend {
                if id_gueltig(d) {
                    h.hinzufuegen(projektdatei_link(p, d), true, KLASSE_DATEI);
                }
            }
        }
        // Ablage-Verweise: Leserecht und Klasse. Sie werden nie „beurteilt“ (bleiben im Abgleich
        // `Unbekannt`): eine D4-Umbenennung oder ein Lesefehler entfernt keine Mitgliedschaft.
        for (id, lebend, klasse) in dokumente {
            let k = ablage_klasse(*klasse);
            h.hinzufuegen(ablage_link(id), *lebend && k != Klasse::Restricted, k);
        }
        h.erweitern(self.recherchen.herkunft(&self.principal).await?);
        Ok(h)
    }

    // ---- Projekte

    fn dokumente(&self) -> Res<Ablage> {
        self.dokumentenablage
            .as_ref()
            .map(|dir| Ablage::neu(dir.clone()))
            .ok_or_else(zuordnung_unklar)
    }

    async fn alle_projekte(&self) -> Res<Vec<Projekt>> {
        self.verz
            .projekte_auflisten(&self.principal, true)
            .await
            .map_err(|_| zuordnung_unklar())
    }

    /// Der Projektvorgang schützt Änderungen auch bei Abbruch des aufrufenden Futures.
    /// Die Versandsperre gilt nur für die beiden kurzen Prüfungen der Projektliste.
    async fn projektarbeit<T: Send + 'static>(
        &self,
        vorgang: Option<&Vorgang>,
        arbeit: impl Fn(&Ablage, Vec<Projekt>) -> Res<T> + Send + Sync + 'static,
    ) -> Res<T> {
        #[cfg(test)]
        if let Ok(Some((bereit, weiter))) = VOR_PROJEKTARBEIT.try_with(|h| h.borrow_mut().take()) {
            let _ = bereit.send(());
            let _ = weiter.await;
        }
        let arbeit = Arc::new(arbeit);
        loop {
            let lesen = super::versandschutz::lesen().await;
            let alle = self.alle_projekte().await?;
            drop(lesen);
            let stand: BTreeMap<_, _> = alle
                .iter()
                .map(|p| {
                    (
                        p.id.clone(),
                        (p.revision, p.data_class, p.special_category, p.archived),
                    )
                })
                .collect();
            let a = self.dokumente()?;
            let vorgang = vorgang.cloned();
            let arbeit = arbeit.clone();
            #[cfg(test)]
            let abbruch = crate::ablage::speicher::ABBRUCH.with(|h| h.get());
            let ergebnis = tokio::task::spawn_blocking(move || {
                let _vorgang = vorgang;
                let _ablage = crate::ablage::versuchen()?;
                #[cfg(test)]
                crate::ablage::speicher::ABBRUCH.with(|h| h.set(abbruch));
                let ergebnis = arbeit(&a, alle);
                #[cfg(test)]
                crate::ablage::speicher::ABBRUCH.with(|h| h.set(None));
                Some(ergebnis)
            })
            .await
            .map_err(|_| zuordnung_unklar())?;
            if let Some(ergebnis) = ergebnis {
                let wert = ergebnis?;
                let _lesen = super::versandschutz::lesen().await;
                let aktuell = self.alle_projekte().await?;
                if stand.len() != aktuell.len()
                    || aktuell.iter().any(|p| {
                        let schutz = (p.revision, p.data_class, p.special_category, p.archived);
                        stand.get(&p.id) != Some(&schutz)
                    })
                {
                    return Err(stand_veraltet());
                }
                return Ok(wert);
            }
            #[cfg(test)]
            let _ = ABLAGE_BELEGT.try_with(|h| {
                if let Some(signal) = h.borrow_mut().take() {
                    let _ = signal.send(());
                }
            });
            tokio::task::spawn_blocking(|| drop(crate::ablage::sperren()))
                .await
                .map_err(|_| zuordnung_unklar())?;
        }
    }

    pub(crate) async fn projektordner_angleichen(&self) -> Res<()> {
        if self.dokumentenablage.is_none() {
            return Ok(());
        }
        let vorgang = Arc::new(PROJEKTVORGANG.lock().await);
        let widerruf = self.widerruf.clone();
        #[cfg(test)]
        let haken = std::sync::Mutex::new(
            IM_ANGLEICH
                .try_with(|h| h.borrow_mut().take())
                .ok()
                .flatten(),
        );
        self.projektarbeit(Some(&vorgang), move |a, alle| {
            #[cfg(test)]
            if let Some((bereit, weiter)) = haken.lock().unwrap().take() {
                let _ = bereit.send(());
                let _ = weiter.recv();
            }
            a.projekte_angleichen_gesperrt(&alle, || {
                if let Some(f) = &widerruf {
                    f("*");
                }
            })
            .map_err(|_| zuordnung_unklar())
        })
        .await
    }

    /// Gemeinsame, lokale Sicherung in ein neues Verzeichnis. Während des
    /// Datenbankabzugs und der Dateikopie bleiben Projektänderungen gesperrt.
    pub async fn projektordner_sichern(&self, ziel: &Path) -> Res<()> {
        use crate::ablage::speicher::projektsicherung;
        let _g = super::versandschutz::lesen().await;
        let alle = self.alle_projekte().await?;
        let a = self.dokumente()?;
        let arbeit = projektsicherung::vorbereiten(ziel).map_err(|_| zuordnung_unklar())?;
        self.verz
            .sichern(arbeit.join("projekte/projekte.db"))
            .await
            .map_err(|_| zuordnung_unklar())?;
        self.recherchen
            .sichern(&arbeit.join("projekte/recherche.db"))
            .await?;
        projektsicherung::sichern(&a, self.ablage()?, &alle, &arbeit, ziel)
            .map_err(|_| zuordnung_unklar())
    }

    /// Die Wiederherstellung erzeugt einen neuen Ordner mit dem gesicherten A1-Bestand.
    /// Ein geöffneter Profilordner darf nicht als Ziel dienen.
    pub fn projektordner_wiederherstellen(quelle: &Path, ziel: &Path) -> Res<()> {
        crate::ablage::speicher::projektsicherung::wiederherstellen(quelle, ziel)
            .map_err(|_| zuordnung_unklar())
    }

    pub(crate) async fn ablage_sicht(&self) -> Res<AblageSicht> {
        self.projektarbeit(None, |a, alle| {
            a.ansicht_mit_projekten_gesperrt(&alle)
                .map_err(|_| zuordnung_unklar())
        })
        .await
    }

    pub(crate) async fn projekt_ordner_vorschau(&self, id: &str) -> OrdnerVorschau {
        let id = id.to_owned();
        self.projektarbeit(None, move |a, alle| {
            let p = alle
                .iter()
                .find(|p| p.id == id)
                .ok_or_else(zuordnung_unklar)?;
            a.projekt_vorschau_gesperrt(p, &alle).map_err(loeschfehler)
        })
        .await
        .unwrap_or(OrdnerVorschau::Unklar)
    }

    pub(crate) async fn ordner_umbenennen(
        &self,
        id: &str,
        name: &str,
        revision: Option<&str>,
    ) -> Res<()> {
        let vorgang = PROJEKTVORGANG.lock().await;
        let id = id.to_owned();
        let (schutz, projekt) = self
            .schreiben_mit_ablage(move |a| {
                a.projekt_id_gesperrt(&id)
                    .map_err(|_| zuordnung_unklar())?
                    .ok_or_else(zuordnung_unklar)
            })
            .await?;
        let alt = self.projekt(&projekt).await?;
        if revision.and_then(|r| r.parse::<i64>().ok()) != Some(alt.revision) {
            return Err(stand_veraltet());
        }
        let titel = crate::library_layout::bereinigter_name(name)
            .map_err(|_| Fehler::ungueltig("Ungültiger Name."))?;
        self.projekt_aendern(
            schutz,
            &alt,
            Aenderung {
                title: Some(titel),
                ..Default::default()
            },
        )
        .await?;
        drop(vorgang);
        self.projektordner_angleichen().await
    }

    /// Den höheren Schutz vor dem Datenbankwechsel sichern und frisch prüfen.
    async fn anstieg_vorbereiten(
        &self,
        vorgang: &Vorgang,
        alt: &Projekt,
        a: &Aenderung,
    ) -> Res<Schreibschutz> {
        let klasse = a.data_class.unwrap_or(alt.data_class);
        let art9 = a.special_category.unwrap_or(alt.special_category);
        if klasse > alt.data_class || (art9 && !alt.special_category) {
            let id = alt.id.clone();
            let revision = alt.revision;
            let widerruf = self.widerruf.clone();
            self.projektarbeit(Some(vorgang), move |ablage, mut alle| {
                let p = alle
                    .iter_mut()
                    .find(|p| p.id == id)
                    .ok_or_else(zuordnung_unklar)?;
                if p.revision != revision {
                    return Err(stand_veraltet());
                }
                p.data_class = klasse;
                p.special_category = art9;
                ablage
                    .projekte_angleichen_gesperrt(&alle, || {
                        if let Some(f) = &widerruf {
                            f("*");
                        }
                    })
                    .map_err(|_| zuordnung_unklar())
            })
            .await?;
            let mut ziel = alt.clone();
            ziel.data_class = klasse;
            ziel.special_category = art9;
            let (schutz, ()) = self
                .schreiben_mit_ablage(move |a| {
                    a.projektschutz_pruefen_gesperrt(&ziel)
                        .map_err(|_| zuordnung_unklar())
                })
                .await?;
            return Ok(schutz);
        }
        Ok((super::versandschutz::schreiben().await, None))
    }

    /// Der Aufrufer hält den Projektvorgang. Die Datenbank prüft die Revision
    /// beim Schreiben erneut. Vorher den Schutzstand unter Schreibsperre sichern.
    async fn projekt_aendern(
        &self,
        _schutz: Schreibschutz,
        alt: &Projekt,
        a: Aenderung,
    ) -> Res<Projekt> {
        if self.projekt(&alt.id).await?.revision != alt.revision {
            return Err(stand_veraltet());
        }
        self.gespraechssperren_sichern().await?;
        let p = self
            .verz
            .projekt_aendern(&self.principal, &alt.id, alt.revision, a)
            .await?;
        self.widerrufen(&alt.id);
        Ok(p)
    }

    #[cfg(test)]
    pub(crate) async fn versandbestand_leeren_fuer_test(&self) {
        *self.versandbestand.lock().await = None;
    }

    #[cfg(test)]
    pub(crate) fn dokumentenablage_fuer_test(&mut self, dir: PathBuf) {
        self.dokumentenablage = Some(dir);
    }

    #[cfg(test)]
    pub(crate) async fn aendern_fuer_test(&self, id: &str, a: Aenderung) -> Res<()> {
        let vorgang = Arc::new(PROJEKTVORGANG.lock().await);
        let alt = self.projekt(id).await?;
        let schutz = self.anstieg_vorbereiten(&vorgang, &alt, &a).await?;
        self.projekt_aendern(schutz, &alt, a).await?;
        Ok(())
    }

    async fn anzahl(&self, id: &str, h: &LvaHerkunft) -> u32 {
        self.verz
            .eintraege_auflisten(&self.principal, id, h)
            .await
            .map_or(0, |e| e.len() as u32)
    }

    /// Links aus der Datenbank lesen, ohne den Abgleich oder die Sichtfilter der UI.
    #[cfg(test)]
    pub(crate) async fn seitenklasse(&self, data: &Path, id: &str) -> Klasse {
        let _g = super::versandschutz::lesen().await;
        self.seitenklasse_gesperrt(data, id).await
    }

    pub(super) async fn seitenklasse_gesperrt(&self, data: &Path, id: &str) -> Klasse {
        use crate::library_layout::{gueltige_seite, gueltiges_buch};
        if !gueltige_seite(id) && !gueltiges_buch(id) {
            return Klasse::Restricted;
        }
        let Some(klassen) = self
            .versandklassen(data, gueltiges_buch(id).then_some(id))
            .await
        else {
            return Klasse::Restricted;
        };
        if gueltiges_buch(id) {
            klassen.buchklasse(id)
        } else {
            klassen.klasse(&seite_link(id))
        }
    }

    pub async fn projekte(&self) -> Res<Vec<SuiteProjekt>> {
        let h = self.herkunft().await?;
        let alle = self.verz.projekte_auflisten(&self.principal, true).await?;
        let mut out = Vec::with_capacity(alle.len());
        for p in &alle {
            out.push(proj_aus(p, self.anzahl(&p.id, &h).await));
        }
        Ok(out)
    }

    pub async fn projekt(&self, id: &str) -> Res<Projekt> {
        Ok(self.verz.projekt_lesen(&self.principal, id).await?)
    }

    pub async fn anlegen(
        &self,
        titel: &str,
        klasse: Klasse,
        besondere_kategorie: bool,
    ) -> Res<SuiteProjekt> {
        let vorgang = PROJEKTVORGANG.lock().await;
        let _g = self.schreiben_gesichert().await?;
        let titel = titel.trim();
        if titel.is_empty() {
            return Err(Fehler::ungueltig("Der Titel darf nicht leer sein."));
        }
        let mut neu = NeuesProjekt::neu(&clip(titel, 200), klasse);
        neu.special_category = besondere_kategorie;
        let p = self.verz.projekt_anlegen(&self.principal, neu).await?;
        drop(_g);
        drop(vorgang);
        let _ = self.projektordner_angleichen().await;
        Ok(proj_aus(&p, 0))
    }

    /// Web-Freigabe je Projekt (Opt-in, ADR-0026 Abschnitt 4); jede Aenderung wird protokolliert.
    pub async fn web_freigabe(&self, id: &str, an: bool) -> Res<SuiteProjekt> {
        let vorgang = Arc::new(PROJEKTVORGANG.lock().await);
        let alt = self.verz.projekt_lesen(&self.principal, id).await?;
        let a = Aenderung {
            web_research_enabled: Some(Some(an)),
            ..Default::default()
        };
        let schutz = self.anstieg_vorbereiten(&vorgang, &alt, &a).await?;
        let p = self.projekt_aendern(schutz, &alt, a).await?;
        drop(vorgang);
        self.protokoll(
            "web_freigabe",
            id,
            if an { "an" } else { "aus" },
            "konfiguration_geaendert",
        );
        let h = self.herkunft().await?;
        Ok(proj_aus(&p, self.anzahl(id, &h).await))
    }

    // ---- Eine Projektliste für Gespräche, Vorlesen und Start (lva#1211)

    /// Gleicht Besprechungsordner und Suite-Projekte an (siehe [`super::gemeinsam`]). Ohne
    /// Projektordner der App (`with_ablage`) gibt es keinen Merkzettel und damit keinen Lauf.
    ///
    /// Vorsichtig, weil der Lauf auf echte Daten geht (Codex zu #1241):
    /// * Ein vorhandener Verweis wird nie überschrieben, auch nicht auf ein archiviertes Projekt. Nur ein
    ///   Verweis auf ein Projekt, das es nicht mehr gibt, gilt als leer (wie `ordner_verknuepfen`).
    /// * Mehrdeutige Namen (zwei Ordner oder zwei freie Projekte mit derselben Vergleichsform), zu lange
    ///   Namen und Projekte schwächerer Klasse als die Besprechungen bleiben offen (`offen`); sie werden
    ///   weder verknüpft noch angelegt.
    /// * Eine Seite gilt erst als erledigt, wenn ihre Besprechungen zugeordnet sind; der Zettel wird
    ///   nach jeder erledigten Seite geschrieben. Ein Abbruch dazwischen wird im nächsten Lauf über den
    ///   Verweis bzw. den eindeutigen Namen fortgesetzt, ohne Doppel.
    /// * Die allgemeine Bereinigung verwaister Einträge läuft hier nicht.
    pub async fn gemeinsam_angleichen(&self) -> Res<gemeinsam::Angleich> {
        let ergebnis = self.gemeinsam_angleichen_intern().await;
        let _ = self.projektordner_angleichen().await;
        ergebnis
    }

    async fn gemeinsam_angleichen_intern(&self) -> Res<gemeinsam::Angleich> {
        let Some(ordner_app) = &self.ablage else {
            return Ok(gemeinsam::Angleich::default());
        };
        let _vorgang = PROJEKTVORGANG.lock().await;
        let pfad = ordner_app.join(gemeinsam::DATEI);
        let (_g, dokumente) = self.schreiben_mit_dokumenten().await?;
        let mut zettel = gemeinsam::Merkzettel::lesen(&pfad).map_err(quelle)?;
        let mut b = gemeinsam::Angleich::default();

        // Alle Projekte des Mandanten, auch archivierte (für die Zählung freier Namen).
        let alle: Vec<Projekt> = self.verz.projekte_auflisten(&self.principal, true).await?;
        let mut lebend: Vec<Projekt> = alle.into_iter().filter(|p| !p.archived).collect();
        let mut ordner = self.quellen.ordner().map_err(quelle)?;
        // Jeder gesetzte Verweis zählt, auch auf ein unbekanntes Projekt (abgebrochenes Löschen):
        // geschrieben wird nur in einen leeren Verweis.
        let mut belegt: HashSet<String> =
            ordner.iter().filter_map(|o| o.projekt_id.clone()).collect();
        let mut ordner_je_name: HashMap<String, u32> = HashMap::new();
        for o in &ordner {
            *ordner_je_name
                .entry(gemeinsam::name_schluessel(&o.name))
                .or_default() += 1;
        }
        let stark_genug = |p: &Projekt| p.data_class >= KLASSE_BESPRECHUNG;
        let ohne_steuerzeichen = |t: &str| !t.chars().any(char::is_control);
        // Eine Seite ist erst erledigt, wenn alle ihre Besprechungen zugeordnet sind.
        let vollstaendig = |s: &SyncBericht| s.uebersprungen == 0 && s.ohne_recht == 0;

        // 1. Ordner: vorhandenen Verweis behalten; nur ohne Verweis eindeutiges freies Projekt
        // verknüpfen oder anlegen. Unterordner nie über den Namen.
        for o in &mut ordner {
            if zettel.ordner.contains(&o.id) {
                continue;
            }
            let id = match o.projekt_id.clone() {
                Some(id) => {
                    // Verweis besteht (auch nach Abbruch vor dem Zettel): nur bei lebendem Projekt
                    // die Besprechungen zuordnen, nichts umhängen. Unbekannt oder archiviert: offen
                    // bzw. unverändert lassen.
                    if lebend.iter().any(|p| p.id == id) {
                        let s = self.sync_ohne_sperre(&dokumente, &id, false).await?;
                        if !vollstaendig(&s) {
                            b.offen += 1;
                            continue;
                        }
                    } else {
                        b.offen += 1;
                        continue;
                    }
                    zettel.ordner.insert(o.id.clone());
                    zettel.projekte.insert(id);
                    zettel.schreiben(&pfad).map_err(quelle)?;
                    continue;
                }
                None => {
                    let schluessel = gemeinsam::name_schluessel(&o.name);
                    let name = o.name.trim();
                    if schluessel.is_empty()
                        || o.parent_id.is_some()
                        || !ohne_steuerzeichen(name)
                        || name.chars().count() > 200
                        || ordner_je_name.get(&schluessel).copied().unwrap_or(0) > 1
                    {
                        b.offen += 1;
                        continue;
                    }
                    let treffer: Vec<(String, bool)> = lebend
                        .iter()
                        .filter(|p| {
                            !belegt.contains(&p.id)
                                && gemeinsam::name_schluessel(&p.title) == schluessel
                        })
                        .map(|p| (p.id.clone(), stark_genug(p)))
                        .collect();
                    match treffer.as_slice() {
                        [] => {
                            let neu = NeuesProjekt::neu(name, KLASSE_BESPRECHUNG);
                            let p = self.verz.projekt_anlegen(&self.principal, neu).await?;
                            b.projekte_angelegt += 1;
                            let id = p.id.clone();
                            lebend.push(p);
                            id
                        }
                        [(id, true)] => {
                            b.projekte_verknuepft += 1;
                            id.clone()
                        }
                        _ => {
                            b.offen += 1;
                            continue;
                        }
                    }
                }
            };
            // Nur ein leerer Verweis wird gesetzt (siehe oben).
            self.quellen
                .ordner_projekt_setzen(&o.id, Some(&id))
                .map_err(quelle)?;
            o.projekt_id = Some(id.clone());
            belegt.insert(id.clone());
            let s = self.sync_ohne_sperre(&dokumente, &id, false).await?;
            if !vollstaendig(&s) {
                b.offen += 1;
                continue;
            }
            zettel.ordner.insert(o.id.clone());
            zettel.projekte.insert(id);
            zettel.schreiben(&pfad).map_err(quelle)?;
        }

        // 2. Projekte ohne Ordner (aus Vorlesen oder Start): Ordner gleichen Namens anlegen. Nur wenn
        // der Titel unverkürzt als Ordnername passt und kein zweites freies Projekt gleich heißt, damit
        // ein Wiederanlauf ihn eindeutig über den Namen findet.
        let mut frei_je_name: HashMap<String, u32> = HashMap::new();
        for p in lebend.iter().filter(|p| !belegt.contains(&p.id)) {
            *frei_je_name
                .entry(gemeinsam::name_schluessel(&p.title))
                .or_default() += 1;
        }
        for p in &lebend {
            if zettel.projekte.contains(&p.id) {
                continue;
            }
            if belegt.contains(&p.id) {
                zettel.projekte.insert(p.id.clone());
                zettel.schreiben(&pfad).map_err(quelle)?;
                continue;
            }
            let name = gemeinsam::ordnername(&p.title);
            let schluessel = gemeinsam::name_schluessel(&name);
            if name.is_empty()
                || name != p.title.trim()
                || !ohne_steuerzeichen(&name)
                || !stark_genug(p)
                || frei_je_name.get(&schluessel).copied().unwrap_or(0) > 1
                || ordner_je_name.contains_key(&schluessel)
            {
                b.offen += 1;
                continue;
            }
            // `None`: Name inzwischen vergeben; bleibt offen, nichts wird als erledigt gemerkt.
            let Some(oid) = self.quellen.ordner_anlegen(&name).map_err(quelle)? else {
                b.offen += 1;
                continue;
            };
            ordner_je_name.insert(schluessel, 1);
            self.quellen
                .ordner_projekt_setzen(&oid, Some(&p.id))
                .map_err(quelle)?;
            b.ordner_angelegt += 1;
            zettel.ordner.insert(oid);
            zettel.projekte.insert(p.id.clone());
            zettel.schreiben(&pfad).map_err(quelle)?;
        }

        if b.geaendert() {
            self.protokoll("gemeinsam_angeglichen", "-", "ok", "angeglichen");
        }
        Ok(b)
    }

    /// Archiviert ein Projekt (nur Tests; die Oberfläche hat dafür keinen Befehl).
    #[cfg(test)]
    pub(crate) async fn archivieren_fuer_test(&self, id: &str) -> Res<()> {
        let _vorgang = PROJEKTVORGANG.lock().await;
        let _g = self.schreiben_gesichert().await?;
        let p = self.verz.projekt_lesen(&self.principal, id).await?;
        self.verz
            .archivieren(&self.principal, id, p.revision, true)
            .await?;
        Ok(())
    }

    // ---- Besprechungsordner <-> Suite-Projekt

    /// Verknuepft den Besprechungsordner mit dem Suite-Projekt und ordnet seine Besprechungen zu.
    pub async fn ordner_verknuepfen(&self, ordner_id: &str, suite_id: &str) -> Res<SyncBericht> {
        let (_g, dokumente) = self.schreiben_mit_dokumenten().await?;
        if !suite_id_gueltig(suite_id) {
            return Err(Fehler::ungueltig("Kennung des Suite-Projekts ungültig."));
        }
        let suite = self.verz.projekt_lesen(&self.principal, suite_id).await?;
        if suite.archived {
            return Err(ProjektFehler::Archiviert.into());
        }
        let ordner = self
            .quellen
            .ordner()
            .map_err(quelle)?
            .into_iter()
            .find(|o| o.id == ordner_id)
            .ok_or_else(|| Fehler::neu("projekte.not_found", "Nicht gefunden"))?;
        match ordner.projekt_id.as_deref() {
            Some(s) if s == suite_id => {}
            Some(alt) => {
                // Ein haengender Verweis (das alte Suite-Projekt existiert nicht mehr) wird ersetzt.
                match self.verz.projekt_lesen(&self.principal, alt).await {
                    Err(ProjektFehler::NichtGefunden) => {
                        self.quellen
                            .ordner_projekt_setzen(ordner_id, Some(suite_id))
                            .map_err(quelle)?;
                    }
                    Ok(_) => {
                        return Err(Fehler::ungueltig(
                            "Der Ordner ist bereits mit einem anderen Suite-Projekt verknüpft. Bitte zuerst lösen.",
                        ));
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            None => {
                self.quellen
                    .ordner_projekt_setzen(ordner_id, Some(suite_id))
                    .map_err(quelle)?;
            }
        }
        self.protokoll("ordner_verknuepft", suite_id, "ok", "verknuepft");
        self.sync_ohne_sperre(&dokumente, suite_id, true).await
    }

    /// Gleicht die Besprechungen aller Ordner eines Suite-Projekts mit dessen Projektordner ab.
    pub async fn projekt_abgleichen(&self, suite_id: &str) -> Res<SyncBericht> {
        let (_g, dokumente) = self.schreiben_mit_dokumenten().await?;
        self.verz.projekt_lesen(&self.principal, suite_id).await?;
        self.sync_ohne_sperre(&dokumente, suite_id, true).await
    }

    /// `bereinigen`: zusätzlich verwaiste Einträge des Mandanten entfernen (nicht im automatischen
    /// Angleich, lva#1211).
    async fn sync_ohne_sperre(
        &self,
        dokumente: &[Dokumentverweis],
        suite_id: &str,
        bereinigen: bool,
    ) -> Res<SyncBericht> {
        let h = self.herkunft_mit(dokumente).await?;
        let titel: HashMap<String, String> = self
            .quellen
            .besprechungen()
            .map_err(quelle)?
            .into_iter()
            .map(|b| (b.id, b.titel))
            .collect();
        // Soll: Besprechungen aller Ordner, die auf dieses Projekt zeigen.
        let mut soll: BTreeMap<String, String> = BTreeMap::new();
        for o in self
            .quellen
            .ordner()
            .map_err(quelle)?
            .into_iter()
            .filter(|o| o.projekt_id.as_deref() == Some(suite_id))
        {
            for id in self
                .quellen
                .besprechungen_im_ordner(&o.id)
                .map_err(quelle)?
            {
                if let Some(t) = titel.get(&id) {
                    soll.insert(besprechung_link(&id), t.clone());
                }
            }
        }
        // Ist: bereits zugeordnete Besprechungen (Ref -> (Eintrag, durch)).
        let mut ist: HashMap<String, (String, ZugeordnetDurch)> = HashMap::new();
        for e in self
            .verz
            .eintraege_auflisten(&self.principal, suite_id, &h)
            .await?
        {
            match e {
                Eintragsansicht::Sichtbar(e) if e.kind == Art::Meeting => {
                    ist.insert(e.ref_, (e.id, e.assigned_by));
                }
                _ => {}
            }
        }
        let mut b = SyncBericht::default();
        for (ref_, t) in &soll {
            if ist.contains_key(ref_) {
                b.bereits += 1;
                continue;
            }
            let neu = NeuerEintrag {
                kind: Art::Meeting,
                title: clip(t, MAX_TITEL),
                origin_app: LINK_APP.into(),
                ref_: ref_.clone(),
                data_class: KLASSE_BESPRECHUNG,
                assigned_by: ZugeordnetDurch::Automation,
                preview: None,
                external_copies: vec![],
            };
            match self
                .verz
                .eintrag_zuordnen(&self.principal, suite_id, neu, &h)
                .await
            {
                Ok(_) => b.zugeordnet += 1,
                Err(ProjektFehler::KlasseUeberProjekt) => b.uebersprungen += 1,
                Err(ProjektFehler::Doppelt) => b.bereits += 1,
                Err(ProjektFehler::KeinHerkunftsrecht) => b.ohne_recht += 1,
                Err(e) => return Err(e.into()),
            }
        }
        // Besprechungen, die den Ordner verlassen haben: nur automatisch zugeordnete Eintraege gehen.
        for (ref_, (eintrag, durch)) in &ist {
            if !soll.contains_key(ref_) && *durch == ZugeordnetDurch::Automation {
                self.verz
                    .eintrag_entfernen(&self.principal, eintrag)
                    .await?;
                self.widerrufen(suite_id);
                b.entfernt += 1;
            }
        }
        if bereinigen {
            b.entfernt += self.abgleich_ohne_sperre(&h).await? as u32;
        }
        Ok(b)
    }

    /// Loest die Verknuepfung des Ordners. Die automatisch zugeordneten Eintraege seiner Besprechungen
    /// verlassen den Projektordner (die Besprechungen selbst bleiben), soweit kein anderer Ordner
    /// desselben Projekts sie noch traegt; liefert deren Zahl.
    pub async fn ordner_loesen(&self, ordner_id: &str) -> Res<u32> {
        let (_g, dokumente) = self.schreiben_mit_dokumenten().await?;
        let alle = self.quellen.ordner().map_err(quelle)?;
        let ordner = alle
            .iter()
            .find(|o| o.id == ordner_id)
            .ok_or_else(|| Fehler::neu("projekte.not_found", "Nicht gefunden"))?;
        let Some(suite) = ordner.projekt_id.clone() else {
            return Ok(0);
        };
        self.quellen
            .ordner_projekt_setzen(ordner_id, None)
            .map_err(quelle)?;
        // Die Besprechungen des Ordners verlassen das Projekt; laufende Läufe werden sofort
        // abgebrochen, der Abgleich widerruft für jeden entfernten Eintrag noch einmal.
        self.widerrufen(&suite);
        self.protokoll("ordner_geloest", &suite, "ok", "geloest");
        // Existiert das Suite-Projekt nicht mehr, ist die Verknuepfung trotzdem geloest.
        if self
            .verz
            .projekt_lesen(&self.principal, &suite)
            .await
            .is_err()
        {
            return Ok(0);
        }
        let entfernt = self
            .sync_ohne_sperre(&dokumente, &suite, true)
            .await?
            .entfernt;
        self.ausgang_bestaetigen().await?;
        Ok(entfernt)
    }

    // ---- Eintraege

    /// Eintraege des Suite-Projekts; vorher laeuft der Abgleich, damit Geloeschtes nicht erscheint.
    pub async fn eintraege(&self, suite_id: &str) -> Res<Vec<EintragSicht>> {
        let (_g, dokumente) = self.lesen_mit_dokumenten().await?;
        self.eintraege_mit(suite_id, &dokumente).await
    }

    /// Für die Oberfläche: erst abgleichen, damit Gelöschtes nicht erscheint, dann lesen. Der Versand
    /// nimmt [`Self::eintraege`] beziehungsweise den Kontext, dort wird nie geschrieben.
    pub async fn eintraege_abgeglichen(&self, suite_id: &str) -> Res<Vec<EintragSicht>> {
        self.abgleichen().await?;
        self.eintraege(suite_id).await
    }

    async fn eintraege_mit(
        &self,
        suite_id: &str,
        dokumente: &[Dokumentverweis],
    ) -> Res<Vec<EintragSicht>> {
        let h = self.herkunft_mit(dokumente).await?;
        let liste = self
            .verz
            .eintraege_auflisten(&self.principal, suite_id, &h)
            .await?;
        Ok(liste
            .into_iter()
            .map(|e| match e {
                Eintragsansicht::Sichtbar(e) => EintragSicht {
                    id: e.id,
                    kind: art_text(e.kind),
                    subtitle: untertitel(e.kind, &e.ref_),
                    title: Some(e.title),
                    origin_app: Some(e.origin_app),
                    data_class: Some(klasse_text(e.data_class).into()),
                    available: true,
                    assigned_at: Some(e.assigned_at),
                    assigned_by: Some(
                        match e.assigned_by {
                            ZugeordnetDurch::Person => "person",
                            ZugeordnetDurch::Automation => "automation",
                        }
                        .into(),
                    ),
                    link: Some(e.ref_),
                },
                Eintragsansicht::NichtVerfuegbar { id, kind, .. } => EintragSicht {
                    id,
                    kind: art_text(kind),
                    title: None,
                    subtitle: None,
                    origin_app: None,
                    data_class: None,
                    available: false,
                    assigned_at: None,
                    assigned_by: None,
                    link: None,
                },
            })
            .collect())
    }

    /// Ordnet zu; liefert die ID eines neu angelegten Eintrags (`None`, wenn er schon bestand).
    /// Von der Person zugeordnet: der Eintrag startet als Kontext eingeschaltet (bewusstes Zuordnen,
    /// sichtbarer Schalter); ein vorhandener Stand bleibt unverändert.
    async fn verweis_zuordnen(
        &self,
        dokumente: &[Dokumentverweis],
        suite_id: &str,
        art: Art,
        ref_: String,
        titel: &str,
        klasse: Klasse,
        durch: ZugeordnetDurch,
    ) -> Res<Option<String>> {
        let h = self.herkunft_mit(dokumente).await?;
        let neu = NeuerEintrag {
            kind: art,
            title: clip(titel, MAX_TITEL),
            origin_app: LINK_APP.into(),
            ref_: ref_.clone(),
            data_class: klasse,
            assigned_by: durch,
            preview: None,
            external_copies: vec![],
        };
        match self
            .verz
            .eintrag_zuordnen(&self.principal, suite_id, neu, &h)
            .await
        {
            Ok(e) => {
                if durch == ZugeordnetDurch::Person {
                    if let Some(ablage) = &self.ablage {
                        // Scheitert das Speichern, bleibt der Eintrag ohne Stand und damit aus.
                        if kontext::anlegen(ablage, suite_id, &e.id, &ref_, true).is_err() {
                            self.protokoll("kontext_anlegen", suite_id, "fehler", "speicher");
                        }
                    }
                }
                Ok(Some(e.id))
            }
            Err(ProjektFehler::Doppelt) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Nimmt einen Verweis aus dem Projekt und widerruft laufende Läufe: sofort nach dem Entfernen und
    /// auch, wenn die Entfernung scheitert (eine halb ausgeführte Änderung kann den Stand schon
    /// verändert haben). Wurde nichts entfernt, ändert sich nichts und es wird nichts abgebrochen.
    async fn verweis_entfernen(
        &self,
        dokumente: &[Dokumentverweis],
        suite_id: &str,
        ref_: &str,
    ) -> Res<bool> {
        let r = self.verweis_entfernen_roh(dokumente, suite_id, ref_).await;
        if r.is_err() {
            self.widerrufen(suite_id);
        }
        r
    }

    async fn verweis_entfernen_roh(
        &self,
        dokumente: &[Dokumentverweis],
        suite_id: &str,
        ref_: &str,
    ) -> Res<bool> {
        let h = self.herkunft_mit(dokumente).await?;
        for e in self
            .verz
            .eintraege_auflisten(&self.principal, suite_id, &h)
            .await?
        {
            match e {
                Eintragsansicht::Sichtbar(e) if e.ref_ == ref_ => {
                    self.verz.eintrag_entfernen(&self.principal, &e.id).await?;
                    // Sofort nach dem Entfernen, vor allem anderen: laufende Antworten mit diesem
                    // Inhalt brechen ab.
                    self.widerrufen(suite_id);
                    self.ausgang_bestaetigen().await?;
                    if let Some(ablage) = &self.ablage {
                        let _ = kontext::vergessen(ablage, std::slice::from_ref(&e.id));
                    }
                    return Ok(true);
                }
                _ => {}
            }
        }
        Ok(false)
    }

    /// Ordnet einem Projekt ein Buch der Bibliothek zu (`wai://lva/buch/<id>`). Idempotent.
    pub async fn buch_zuordnen(&self, suite_id: &str, buch_id: &str) -> Res<()> {
        let (_g, dokumente) = self.schreiben_mit_dokumenten().await?;
        if !id_gueltig(buch_id) {
            return Err(Fehler::ungueltig("Kennung des Buchs ungültig."));
        }
        let titel = self
            .quellen
            .buecher()
            .map_err(quelle)?
            .into_iter()
            .find(|b| b.id == buch_id)
            .ok_or_else(|| Fehler::neu("projekte.not_found", "Nicht gefunden"))?
            .titel;
        self.verweis_zuordnen(
            &dokumente,
            suite_id,
            Art::Book,
            buch_link(buch_id),
            &titel,
            KLASSE_BUCH,
            ZugeordnetDurch::Person,
        )
        .await
        .map(|_| ())
    }

    /// Nimmt ein Buch aus dem Projekt (nie aus der Bibliothek). `true`, wenn es zugeordnet war.
    pub async fn buch_entfernen(&self, suite_id: &str, buch_id: &str) -> Res<bool> {
        let (_g, dokumente) = self.schreiben_mit_dokumenten().await?;
        self.verweis_entfernen(&dokumente, suite_id, &buch_link(buch_id))
            .await
    }

    /// Ordnet einem Projekt eine einzelne Besprechung zu (ohne Ordner). Idempotent.
    pub async fn besprechung_zuordnen(&self, suite_id: &str, meeting_id: &str) -> Res<()> {
        let (_g, dokumente) = self.schreiben_mit_dokumenten().await?;
        if !id_gueltig(meeting_id) {
            return Err(Fehler::ungueltig("Kennung der Besprechung ungültig."));
        }
        let titel = self
            .quellen
            .besprechungen()
            .map_err(quelle)?
            .into_iter()
            .find(|b| b.id == meeting_id)
            .ok_or_else(|| Fehler::neu("projekte.not_found", "Nicht gefunden"))?
            .titel;
        self.verweis_zuordnen(
            &dokumente,
            suite_id,
            Art::Meeting,
            besprechung_link(meeting_id),
            &titel,
            KLASSE_BESPRECHUNG,
            ZugeordnetDurch::Person,
        )
        .await
        .map(|_| ())
    }

    /// Nimmt eine Besprechung aus dem Projekt (nie aus der Aufnahmenliste).
    pub async fn besprechung_entfernen(&self, suite_id: &str, meeting_id: &str) -> Res<bool> {
        let (_g, dokumente) = self.schreiben_mit_dokumenten().await?;
        self.verweis_entfernen(&dokumente, suite_id, &besprechung_link(meeting_id))
            .await
    }

    /// Legt eine Recherche als Eintrag `wai://lva/recherche/<id>` ab. Idempotent.
    pub async fn recherche_zuordnen(
        &self,
        suite_id: &str,
        recherche_id: &str,
        titel: &str,
        klasse: Klasse,
        durch: ZugeordnetDurch,
    ) -> Res<()> {
        let (_g, dokumente) = self.schreiben_mit_dokumenten().await?;
        let titel = if titel.trim().is_empty() {
            "Recherche"
        } else {
            titel
        };
        self.verweis_zuordnen(
            &dokumente,
            suite_id,
            Art::Document,
            recherche_link(recherche_id),
            titel,
            klasse,
            durch,
        )
        .await
        .map(|_| ())
    }

    /// Legt eine Datei der Dokumentenablage als Eintrag `wai://lva/ablage/<dat>` ab (KI-Dokument,
    /// lva#365 P4c-3). Idempotent. Von der Automation zugeordnet entsteht kein Stand: Der Eintrag ist im
    /// Projekt **aus**, und die Ausgabe der KI speist sich nicht selbst wieder in den Kontext ein, bis die
    /// Person ihn einschaltet. Die Klasse ist die wirksame Klasse der Datei (unbekannt gilt als hoechste).
    pub async fn ablage_zuordnen(
        &self,
        suite_id: &str,
        dat_id: &str,
        titel: &str,
        klasse: crate::ablage::zusammenfuehren::Klasse,
        durch: ZugeordnetDurch,
    ) -> Res<()> {
        let _vorgang = PROJEKTVORGANG.lock().await;
        let (_g, dokumente) = self.schreiben_mit_dokumenten().await?;
        if !crate::ablage::id_gueltig(crate::ablage::PRAEFIX_DATEI, dat_id) {
            return Err(Fehler::ungueltig("Kennung der Datei ungültig."));
        }
        let aktuell = dokumente
            .iter()
            .find(|(id, lebend, _)| id == dat_id && *lebend)
            .ok_or(ProjektFehler::KeinHerkunftsrecht)?;
        let klasse = ablage_klasse(klasse).max(ablage_klasse(aktuell.2));
        if klasse == Klasse::Restricted {
            return Err(ProjektFehler::KeinHerkunftsrecht.into());
        }
        let titel = if titel.trim().is_empty() {
            "Dokument"
        } else {
            titel
        };
        self.verweis_zuordnen(
            &dokumente,
            suite_id,
            Art::Document,
            ablage_link(dat_id),
            titel,
            klasse,
            durch,
        )
        .await
        .map(|_| ())
    }

    // ---- Texte, Projektdateien und Kontext (lva#365 P4)

    /// Ordnet einem Projekt eine Vorlesen-Seite zu (`wai://lva/seite/<id>`). Idempotent.
    pub async fn seite_zuordnen(&self, suite_id: &str, seite_id: &str) -> Res<()> {
        let (_g, dokumente) = self.schreiben_mit_dokumenten().await?;
        if !id_gueltig(seite_id) {
            return Err(Fehler::ungueltig("Kennung der Seite ungültig."));
        }
        let titel = self
            .quellen
            .seiten()
            .map_err(quelle)?
            .ok_or_else(|| Fehler::neu("projekte.quelle", "Seiten nicht verfügbar."))?
            .into_iter()
            .find(|s| s.id == seite_id && s.lesbar)
            .ok_or_else(|| Fehler::neu("projekte.not_found", "Nicht gefunden"))?
            .titel;
        let titel = if titel.trim().is_empty() {
            "Text".to_string()
        } else {
            titel
        };
        self.verweis_zuordnen(
            &dokumente,
            suite_id,
            Art::Document,
            seite_link(seite_id),
            &titel,
            KLASSE_SEITE,
            ZugeordnetDurch::Person,
        )
        .await
        .map(|_| ())
    }

    /// Nimmt eine Seite aus dem Projekt (nie aus Vorlesen).
    pub async fn seite_entfernen(&self, suite_id: &str, seite_id: &str) -> Res<bool> {
        let (_g, dokumente) = self.schreiben_mit_dokumenten().await?;
        self.verweis_entfernen(&dokumente, suite_id, &seite_link(seite_id))
            .await
    }

    fn projekt_pruefen(suite_id: &str) -> Res<()> {
        if suite_id_gueltig(suite_id) {
            Ok(())
        } else {
            Err(Fehler::ungueltig("Kennung des Projekts ungültig."))
        }
    }

    /// Kopiert fremde Dateien in den Projektordner und trägt sie danach ein (Spec §5.1). Liefert
    /// die Datei-IDs. Bricht beim ersten Fehler ab; schon kopierte Dateien bleiben eingetragen.
    pub async fn dateien_hinzufuegen(
        &self,
        suite_id: &str,
        quellen: &[PathBuf],
    ) -> Res<Vec<String>> {
        let (_g, dokumente) = self.schreiben_mit_dokumenten().await?;
        Self::projekt_pruefen(suite_id)?;
        // Das Projekt muss existieren und beschreibbar sein, bevor kopiert wird.
        let p = self.verz.projekt_lesen(&self.principal, suite_id).await?;
        if p.archived {
            return Err(ProjektFehler::Archiviert.into());
        }
        let ablage = self.ablage()?.to_path_buf();
        let mut ids = Vec::new();
        for q in quellen {
            let (id, name) = dateien::hinzufuegen(&ablage, suite_id, q).map_err(quelle)?;
            self.datei_eintragen(&dokumente, &ablage, suite_id, &id, &name)
                .await?;
            ids.push(id);
        }
        self.protokoll(
            "dateien_hinzugefuegt",
            suite_id,
            "ok",
            &format!("n{}", ids.len()),
        );
        Ok(ids)
    }

    async fn datei_eintragen(
        &self,
        dokumente: &[Dokumentverweis],
        ablage: &Path,
        suite_id: &str,
        id: &str,
        name: &str,
    ) -> Res<()> {
        let link = projektdatei_link(suite_id, id);
        let neu = self
            .verweis_zuordnen(
                dokumente,
                suite_id,
                Art::Document,
                link.clone(),
                name,
                KLASSE_DATEI,
                ZugeordnetDurch::Person,
            )
            .await?;
        let eintrag = match neu {
            Some(e) => e,
            None => self
                .eintrag_mit_link(dokumente, suite_id, &link)
                .await?
                .ok_or_else(|| Fehler::neu("projekte.not_found", "Nicht gefunden"))?,
        };
        dateien::eingetragen(ablage, suite_id, id, &eintrag).map_err(quelle)
    }

    async fn eintrag_mit_link(
        &self,
        dokumente: &[Dokumentverweis],
        suite_id: &str,
        link: &str,
    ) -> Res<Option<String>> {
        let h = self.herkunft_mit(dokumente).await?;
        Ok(self
            .verz
            .eintraege_auflisten(&self.principal, suite_id, &h)
            .await?
            .into_iter()
            .find_map(|e| match e {
                Eintragsansicht::Sichtbar(e) if e.ref_ == link => Some(e.id),
                _ => None,
            }))
    }

    /// Entfernt eine Projektdatei: Kopie in den Papierkorb des Projekts, dann Mitgliedschaft weg.
    pub async fn datei_entfernen(&self, suite_id: &str, datei_id: &str) -> Res<bool> {
        let (_g, dokumente) = self.schreiben_mit_dokumenten().await?;
        Self::projekt_pruefen(suite_id)?;
        let ablage = self.ablage()?.to_path_buf();
        let begonnen = dateien::entfernen_beginnen(&ablage, suite_id, datei_id).map_err(quelle);
        // Die Datei ist ab hier (halb) entfernt, auch wenn das Beginnen scheitert: Laufende Läufe
        // prüfen frisch, bevor die Mitgliedschaft fällt.
        self.widerrufen(suite_id);
        begonnen?;
        let weg = self
            .verweis_entfernen(&dokumente, suite_id, &projektdatei_link(suite_id, datei_id))
            .await?;
        // Ohne Eintrag (Abbruch davor, Abgleich): der Abgleich räumt nach, die Herkunft ist weg.
        if !weg {
            let h = self.herkunft_mit(&dokumente).await?;
            self.abgleich_ohne_sperre(&h).await?;
        }
        // `false`: nicht sicher entfernt (abgelehnt, Datei liegt weiter im Projektordner und wird
        // als gefunden angeboten).
        let sicher = !dateien::liste(&ablage, suite_id)
            .map_err(quelle)?
            .get(datei_id)
            .is_some_and(|d| d.nicht_sicher);
        self.protokoll(
            "datei_entfernt",
            suite_id,
            "ok",
            if sicher { "papierkorb" } else { "abgelehnt" },
        );
        Ok(sicher)
    }

    /// Dateien im Projektordner, die der Wiederanlauf ohne Journaleintrag fand.
    pub async fn gefundene_dateien(&self, suite_id: &str) -> Res<Vec<GefundeneDatei>> {
        Self::projekt_pruefen(suite_id)?;
        self.verz.projekt_lesen(&self.principal, suite_id).await?;
        let ablage = self.ablage()?;
        Ok(dateien::liste(ablage, suite_id)
            .map_err(quelle)?
            .into_iter()
            .filter(|(_, d)| d.status == dateien::Status::Gefunden)
            .map(|(id, d)| GefundeneDatei {
                id,
                name: d.name,
                size: d.groesse as f64,
            })
            .collect())
    }

    /// Zustand des Dateijournals eines Projekts für die Oberfläche: `None` = lesbar. Bei `fehlt`
    /// oder `defekt` bietet die Projektseite „Bestand neu aufbauen“ an.
    pub async fn dateien_lage(&self, suite_id: &str) -> Res<Option<dateien::JournalLage>> {
        Self::projekt_pruefen(suite_id)?;
        self.verz.projekt_lesen(&self.principal, suite_id).await?;
        let ablage = self.ablage()?;
        dateien::lage(ablage, suite_id).map_err(quelle)
    }

    /// Ausdrücklicher Neuaufbau des Dateijournals (nur bei `fehlt`/`defekt`). Dateien werden als
    /// gefunden angeboten, nicht still aufgenommen. Liefert ihre Zahl.
    pub async fn dateien_neu_aufbauen(&self, suite_id: &str) -> Res<u32> {
        let _g = self.schreiben_gesichert().await?;
        Self::projekt_pruefen(suite_id)?;
        self.verz.projekt_lesen(&self.principal, suite_id).await?;
        let ablage = self.ablage()?.to_path_buf();
        let n = dateien::neu_aufbauen(&ablage, suite_id).map_err(quelle)?;
        self.protokoll("dateien_neu_aufgebaut", suite_id, "ok", &format!("n{n}"));
        Ok(n)
    }

    /// Bewusst aufnehmen, was der Wiederanlauf im Projektordner gefunden hat.
    pub async fn gefundene_datei_aufnehmen(&self, suite_id: &str, datei_id: &str) -> Res<()> {
        let (_g, dokumente) = self.schreiben_mit_dokumenten().await?;
        Self::projekt_pruefen(suite_id)?;
        let ablage = self.ablage()?.to_path_buf();
        let name = dateien::gefundene_aufnehmen(&ablage, suite_id, datei_id).map_err(quelle)?;
        self.datei_eintragen(&dokumente, &ablage, suite_id, datei_id, &name)
            .await
    }

    /// Wiederanlauf der Projektdateien aller Projekte (Start und Pflege): unterbrochene Entfernungen
    /// fortsetzen, abgelegte Dateien eintragen, verwaiste Kopien als gefunden vermerken. Liefert die
    /// Zahl der Projekte mit Befund.
    pub async fn dateien_wiederanlauf(&self) -> Res<u32> {
        let (_g, dokumente) = self.schreiben_mit_dokumenten().await?;
        let Some(ablage) = self.ablage.clone() else {
            return Ok(0);
        };
        let mut n = 0;
        for p in dateien::bestand(&ablage).gelesen {
            let w = match dateien::wiederanlauf(&ablage, &p) {
                Ok(w) => w,
                Err(_) => {
                    self.protokoll("dateien_wiederanlauf", &p, "fehler", "journal");
                    continue;
                }
            };
            let befund = w.gefunden + w.entfernt + w.teile + w.einzutragen.len() as u32;
            let lebt = matches!(
                self.verz.projekt_lesen(&self.principal, &p).await,
                Ok(x) if !x.archived
            );
            if lebt {
                let alle = dateien::liste(&ablage, &p).map_err(quelle)?;
                for id in &w.einzutragen {
                    if let Some(d) = alle.get(id) {
                        if self
                            .datei_eintragen(&dokumente, &ablage, &p, id, &d.name)
                            .await
                            .is_err()
                        {
                            self.protokoll("dateien_wiederanlauf", &p, "fehler", "eintragen");
                        }
                    }
                }
            }
            if befund > 0 {
                n += 1;
                self.protokoll("dateien_wiederanlauf", &p, "ok", &format!("n{befund}"));
            }
        }
        if n > 0 {
            let h = self.herkunft_mit(&dokumente).await?;
            self.abgleich_ohne_sperre(&h).await?;
        }
        Ok(n)
    }

    /// Mitgliedschaften eines Projekts in der Sicht des Kontexts.
    fn mitglieder(liste: &[EintragSicht]) -> Vec<Mitglied> {
        liste
            .iter()
            .map(|e| {
                let link = e.link.clone().unwrap_or_default();
                let sorte = if buch_id(&link).is_some() {
                    Sorte::Buch
                } else if besprechung_id(&link).is_some() {
                    Sorte::Aufnahme
                } else if ablage_id(&link).is_some() {
                    Sorte::Ablage
                } else {
                    Sorte::Sonst
                };
                Mitglied {
                    id: e.id.clone(),
                    art: e.kind.clone(),
                    sorte,
                    titel: e.title.clone().unwrap_or_default(),
                    lesbar: e.available && !link.is_empty(),
                    // Fail-closed: eine fehlende oder unlesbare Klasse zählt als höchste.
                    klasse: e
                        .data_class
                        .as_deref()
                        .and_then(klasse_aus_text)
                        .unwrap_or(Klasse::Restricted),
                    link,
                }
            })
            .collect()
    }

    /// Übersicht „Als Kontext“ für die Oberfläche: Schalter, Form, Token, Stand, ohne Inhalte.
    pub async fn kontext_uebersicht(&self, suite_id: &str) -> Res<kontext::KontextUebersicht> {
        Ok(self.kontext_bauen(suite_id).await?.uebersicht)
    }

    /// Quellenraum mit lokalen Versionen, ohne Inhalte und ohne Änderung der Kontextauswahl.
    pub async fn quellenraum(&self, suite_id: &str) -> Res<super::quellenraum::QuellenraumSicht> {
        Self::projekt_pruefen(suite_id)?;
        let ablage = self.ablage()?.to_path_buf();
        let liste = self.eintraege_abgeglichen(suite_id).await?;
        let mitglieder = Self::mitglieder(&liste);
        // Nur der Schalterbestand, nie die Kontextübersicht: sie liest jede lesbare Quelle (Tokens,
        // Hinweise). Der Quellenraum liest allein ausgewählte Quellen (Leitplanke N1).
        let schalter = Schalter::laden(&ablage);
        let (epoche, gen) = schalter.version();
        let zeilen: Vec<kontext::KontextZeile> = mitglieder
            .iter()
            .map(|m| {
                let w = schalter.wahl(suite_id, m);
                kontext::KontextZeile {
                    id: m.id.clone(),
                    on: w.an,
                    form: w.form,
                    forms: kontext::formen(m.sorte).to_vec(),
                    edition: w.fassung,
                    tokens: None,
                    hint: None,
                    hint_text: None,
                }
            })
            .collect();
        let uebersicht = kontext::KontextUebersicht {
            count: zeilen.iter().filter(|z| z.on).count() as u32,
            rows: zeilen,
            tokens: 0,
            stand: format!("quellenraum:{epoche}:{gen}"),
            reset: schalter.lage() == kontext::Lage::Defekt,
        };
        let mut recherchen = HashMap::new();
        for m in mitglieder.iter().filter(|m| m.lesbar) {
            let ausgewaehlt = uebersicht.rows.iter().any(|z| z.id == m.id && z.on);
            if !ausgewaehlt {
                continue;
            }
            if let Some(rid) = recherche_id(&m.link) {
                let form = match self.recherchen.lesen(&self.principal, rid).await {
                    Ok(Some(d)) => {
                        let v = super::recherche::sicht(&d);
                        Form::Text(format!("{}\n\n{}", v.question, v.read_aloud))
                    }
                    Ok(None) => Form::Fehlt(kontext::hinweis::FEHLT),
                    Err(_) => Form::Fehlt(kontext::hinweis::NICHT_LESBAR),
                };
                recherchen.insert(m.id.clone(), form);
            }
        }
        Ok(super::quellenraum::sicht_bauen(
            &ablage,
            &mitglieder,
            &uebersicht,
            &mut |m, w| {
                if m.sorte == Sorte::Ablage {
                    return Form::Auszuege;
                }
                if let Some(f) = recherchen.get(&m.id) {
                    return f.clone();
                }
                if let Some((p, d)) = projektdatei_id(&m.link) {
                    if p != suite_id {
                        return Form::Fehlt(kontext::hinweis::NICHT_LESBAR);
                    }
                    return dateien::kontext_text(&ablage, p, d);
                }
                self.quellen.kontext_text(&m.link, w)
            },
        ))
    }

    /// Einziger Zugang der KI-Wege zum Projektkontext (`projekt_kontext`, Spec §5.2). Nur das
    /// Versandtor (`tor.rs`) ruft ihn; Quelltests in `tests_p4` und `tests_p4c` halten das fest. Ist die
    /// Sperre `PROJEKT_KI_FREIGEGEBEN` gesetzt, liefert er nichts, nur einen Fehler.
    pub(super) async fn kontext_fuer_ki(&self, suite_id: &str) -> Res<Kontext> {
        Self::projekt_pruefen(suite_id)?;
        if !PROJEKT_KI_FREIGEGEBEN {
            return Err(Fehler::neu(
                "projekte.ki_gesperrt",
                "Die KI im Projekt ist in dieser Version abgeschaltet.",
            ));
        }
        self.kontext_bauen(suite_id).await
    }

    /// Nur für Tests: der Kontext mit Inhalten, auch bei gesetzter Sperre (sie stellen den Rückbau nach).
    #[cfg(test)]
    pub(super) async fn kontext_fuer_test(&self, suite_id: &str) -> Res<Kontext> {
        self.kontext_bauen(suite_id).await
    }

    /// Der KI-Kontext eines Projekts (Spec §5.2) mit Inhalten. Privat: aufgerufen nur aus
    /// `kontext_fuer_ki` (KI-Wege, nur über das Tor), `kontext_uebersicht` (nur die Übersicht ohne
    /// Inhalte) und dem Testzugang; ein Allowlist-Test in `tests_p4` prüft das.
    async fn kontext_bauen(&self, suite_id: &str) -> Res<Kontext> {
        let (_g, dokumente) = self.lesen_mit_dokumenten().await?;
        self.kontext_mit(suite_id, &dokumente).await
    }

    pub(super) async fn stand_frei(&self, id: &str, stand: &str) -> bool {
        PROJEKT_KI_FREIGEGEBEN
            && self.kontext_lesen(id).await.is_ok_and(|kontext| {
                kontext.uebersicht.stand == stand
                    && kontext.texte.iter().all(|t| t.klasse <= Klasse::Internal)
            })
    }

    pub(super) async fn kontext_lesen(&self, suite_id: &str) -> Res<Kontext> {
        let dokumente = self.dokumentverweise().await?.ok_or_else(dateien_belegt)?;
        self.kontext_mit(suite_id, &dokumente).await
    }

    async fn kontext_mit(&self, suite_id: &str, dokumente: &[Dokumentverweis]) -> Res<Kontext> {
        Self::projekt_pruefen(suite_id)?;
        let ablage = self.ablage()?.to_path_buf();
        let liste = self.eintraege_mit(suite_id, dokumente).await?;
        let mut mitglieder = Self::mitglieder(&liste);
        let klassen = self
            .versandklassen(ablage.parent().unwrap_or(&ablage), None)
            .await;
        for m in &mut mitglieder {
            let klasse = klassen
                .as_ref()
                .map_or(Klasse::Restricted, |k| k.klasse(&m.link));
            m.klasse = m.klasse.max(klasse);
        }
        let schalter = Schalter::laden(&ablage);
        let mut recherchen = HashMap::new();
        for m in mitglieder.iter().filter(|m| m.lesbar) {
            if let Some(rid) = recherche_id(&m.link) {
                let form = match self.recherchen.lesen(&self.principal, rid).await {
                    Ok(Some(d)) => {
                        let v = super::recherche::sicht(&d);
                        Form::Text(format!("{}\n\n{}", v.question, v.read_aloud))
                    }
                    Ok(None) => Form::Fehlt(kontext::hinweis::FEHLT),
                    Err(_) => Form::Fehlt(kontext::hinweis::NICHT_LESBAR),
                };
                recherchen.insert(m.id.clone(), form);
            }
        }
        let quellen = self.quellen.clone();
        Ok(kontext::bauen(
            suite_id,
            &mitglieder,
            &schalter,
            &mut |m, w| {
                if m.sorte == Sorte::Ablage {
                    // Keine festen Inhalte: Auszüge je Frage (P4c, `ablage::ki::auszuege`).
                    return Form::Auszuege;
                }
                if let Some(f) = recherchen.get(&m.id) {
                    return f.clone();
                }
                if let Some((p, d)) = projektdatei_id(&m.link) {
                    if p != suite_id {
                        return Form::Fehlt(kontext::hinweis::NICHT_LESBAR);
                    }
                    return dateien::kontext_text(&ablage, p, d);
                }
                quellen.kontext_text(&m.link, w)
            },
        ))
    }

    /// Schaltet „Als Kontext“ eines Eintrags und setzt optional Form und Fassung. Liefert die neue
    /// Übersicht (mit neuem `stand`). Ohne Erwartung an den Stand; die App ruft
    /// [`Self::kontext_schalten_mit_stand`].
    #[cfg_attr(not(test), allow(dead_code))]
    pub async fn kontext_schalten(
        &self,
        suite_id: &str,
        eintrag_id: &str,
        an: bool,
        form: Option<KontextForm>,
        fassung: Option<Option<String>>,
    ) -> Res<kontext::KontextUebersicht> {
        self.kontext_schalten_mit_stand(suite_id, eintrag_id, an, form, fassung, None)
            .await
    }

    /// Wie [`Self::kontext_schalten`]. Mit `erwartet` (der `stand` der angezeigten Übersicht) wird nur
    /// geschaltet, wenn die Auswahl seitdem unverändert ist; sonst `projekte.stand_veraltet`, und es
    /// ändert sich nichts. Die Prüfung gegen die Schalterdatei läuft unter derselben Sperre wie das
    /// Schreiben, zwei Schaltvorgänge überschreiben einander also nicht.
    pub async fn kontext_schalten_mit_stand(
        &self,
        suite_id: &str,
        eintrag_id: &str,
        an: bool,
        form: Option<KontextForm>,
        fassung: Option<Option<String>>,
        erwartet: Option<&str>,
    ) -> Res<kontext::KontextUebersicht> {
        Self::projekt_pruefen(suite_id)?;
        let ablage = self.ablage()?.to_path_buf();
        let _vorgang = PROJEKTVORGANG.lock().await;
        let (_g, dokumente) = self.schreiben_mit_dokumenten().await?;
        // Version der Schalterdatei VOR dem Lesen des Stands: ändert jemand dazwischen, scheitert das
        // Schreiben mit Konflikt.
        let version = Schalter::laden(&ablage).version();
        if let Some(erwartet) = erwartet {
            let aktuell = self
                .kontext_mit(suite_id, &dokumente)
                .await?
                .uebersicht
                .stand;
            if aktuell != erwartet {
                return Err(stand_veraltet());
            }
        }
        let liste = self.eintraege_mit(suite_id, &dokumente).await?;
        let m = Self::mitglieder(&liste)
            .into_iter()
            .find(|m| m.id == eintrag_id)
            .ok_or_else(|| Fehler::neu("projekte.not_found", "Nicht gefunden"))?;
        if !m.lesbar && an {
            return Err(ProjektFehler::KeinHerkunftsrecht.into());
        }
        if let Some(Some(f)) = &fassung {
            if !id_gueltig(f) {
                return Err(Fehler::ungueltig("Kennung der Fassung ungültig."));
            }
        }
        #[cfg(test)]
        if let Ok(Some(haken)) = VOR_KONTEXT_SETZEN.try_with(|h| h.borrow_mut().take()) {
            haken();
        }
        let erwartete_version = erwartet.map(|_| &version);
        kontext::setzen_wenn(&ablage, suite_id, &m, an, form, fassung, erwartete_version).map_err(
            |e| {
                if e == kontext::KONFLIKT {
                    stand_veraltet()
                } else {
                    quelle(e)
                }
            },
        )?;
        self.widerrufen(suite_id);
        self.protokoll(
            "kontext_geschaltet",
            suite_id,
            "ok",
            if an { "an" } else { "aus" },
        );
        Ok(self.kontext_mit(suite_id, &dokumente).await?.uebersicht)
    }

    // ---- Loeschkaskade und Aufbewahrung

    /// Entfernt Eintraege, deren Herkunft nicht mehr existiert; liefert deren Zahl.
    pub async fn abgleichen(&self) -> Res<usize> {
        let (_g, dokumente) = self.schreiben_mit_dokumenten().await?;
        let h = self.herkunft_mit(&dokumente).await?;
        self.abgleich_ohne_sperre(&h).await
    }

    async fn abgleich_ohne_sperre(&self, h: &LvaHerkunft) -> Res<usize> {
        let b = self.verz.abgleich(&self.principal, h).await?;
        if !b.waisen_entfernt.is_empty() {
            // Der Bericht nennt kein Projekt: alle Läufe prüfen frisch (selten, nur bei verwaisten Einträgen).
            self.widerrufen("*");
        }
        self.ausgang_bestaetigen().await?;
        Ok(b.waisen_entfernt.len())
    }

    /// Loescht ein Suite-Projekt samt Eintraegen, loest die Verknuepfung aller Ordner und loescht die
    /// Recherche-Dokumente des Projekts (Datenschutzloeschung).
    #[cfg(test)]
    pub async fn loeschen(&self, suite_id: &str) -> Res<LoeschErgebnis> {
        self.loeschen_mit_ordner(suite_id, None, None).await
    }

    pub async fn loeschen_mit_ordner(
        &self,
        suite_id: &str,
        ordner: Option<&str>,
        erwartet: Option<&str>,
    ) -> Res<LoeschErgebnis> {
        let mut geloescht = false;
        let ergebnis = self
            .loeschen_mit_ordner_intern(suite_id, ordner, erwartet, &mut geloescht)
            .await;
        // Projektvorgang, Versandschutz und Ablage sind hier wieder frei.
        if geloescht {
            if let Err(e) = self.aussehen.entfernen(suite_id).await {
                log::warn!("Projektaussehen entfernen fehlgeschlagen ({})", e.code);
            }
        }
        ergebnis
    }

    async fn loeschen_mit_ordner_intern(
        &self,
        suite_id: &str,
        ordner: Option<&str>,
        erwartet: Option<&str>,
        geloescht: &mut bool,
    ) -> Res<LoeschErgebnis> {
        let papierkorb = match ordner {
            None | Some("behalten") => false,
            Some("papierkorb") => true,
            _ => {
                return Err(Fehler::ungueltig(
                    "Unbekannte Auswahl für den Projektordner.",
                ))
            }
        };
        if self.dokumentenablage.is_none() {
            let _g = self.schreiben_gesichert().await?;
            return self.loeschen_intern(suite_id, geloescht).await;
        }

        let vorgang = Arc::new(PROJEKTVORGANG.lock().await);
        let id = suite_id.to_owned();
        let erwartet = erwartet.map(str::to_owned);
        let revision = self
            .projektarbeit(Some(&vorgang), move |a, alle| {
                let p = alle
                    .iter()
                    .find(|p| p.id == id)
                    .ok_or_else(zuordnung_unklar)?;
                a.projekt_loeschung_vorbereiten_gesperrt(p, &alle, papierkorb, erwartet.as_deref())
                    .map_err(loeschfehler)?;
                Ok(p.revision)
            })
            .await?;

        // Der Auftrag sperrt den Dateibereich auch zwischen den beiden Sperren.
        let ergebnis = self
            .loeschen_bestaetigt(suite_id, revision, geloescht)
            .await;
        self.projektarbeit(Some(&vorgang), |a, alle| {
            a.projekt_loeschung_abschliessen_gesperrt(&alle)
                .map_err(loeschfehler)
        })
        .await?;
        ergebnis
    }

    async fn loeschen_bestaetigt(
        &self,
        suite_id: &str,
        revision: i64,
        geloescht: &mut bool,
    ) -> Res<LoeschErgebnis> {
        let id = suite_id.to_owned();
        let (_g, ()) = self
            .schreiben_mit_ablage(move |a| {
                a.loeschauftrag_pruefen_gesperrt(&id).map_err(loeschfehler)
            })
            .await?;
        if self.projekt(suite_id).await?.revision != revision {
            return Err(stand_veraltet());
        }
        self.gespraechssperren_sichern().await?;
        self.loeschen_intern(suite_id, geloescht).await
    }

    async fn loeschen_intern(&self, suite_id: &str, geloescht: &mut bool) -> Res<LoeschErgebnis> {
        // Erst die Dokumente, dann das Projekt: scheitert das Loeschen des Projekts, bleibt kein
        // verwaistes Dokument zurueck, das niemand mehr erreicht.
        let recherchen_geloescht = self
            .recherchen
            .loeschen_projekt(&self.principal, suite_id)
            .await? as u32;
        let bericht: LoeschBericht = self
            .verz
            .projekt_loeschen(&self.principal, suite_id)
            .await?;
        *geloescht = true;
        self.widerrufen(suite_id);
        if let Some(ablage) = &self.ablage {
            // Antwortregister des Tors: Merkmale dieses Projekts entfernen (Aufräumen; scheitert es,
            // bleiben nur gesalzene Merkmale ohne Klartext liegen, die das Register begrenzt).
            if suite_id_gueltig(suite_id)
                && super::tor_herkunft::Register::neu(ablage)
                    .projekt_vergessen(suite_id)
                    .is_err()
            {
                self.protokoll("projekt_geloescht", suite_id, "fehler", "register");
            }
        }
        let ordner_geloest = self
            .quellen
            .ordner_projekt_loesen_alle(suite_id)
            .map_err(quelle)?;
        // Projektdateien und Kontextauswahl: der Projektordner geht in den Papierkorb. Scheitert
        // das, räumt die Pflege den verwaisten Ordner später weg (nie endgültig gelöscht).
        if let Some(ablage) = &self.ablage {
            if suite_id_gueltig(suite_id)
                && dateien::projekt_in_papierkorb(ablage, suite_id).is_err()
            {
                self.protokoll("projekt_geloescht", suite_id, "fehler", "ordner");
            }
        }
        self.ausgang_bestaetigen().await?;
        self.protokoll("projekt_geloescht", suite_id, "ok", "geloescht");
        Ok(LoeschErgebnis {
            eintraege_entfernt: bericht.eintraege_entfernt as u32,
            ordner_geloest,
            recherchen_geloescht,
            externe_kopien: bericht.externe_kopien.len() as u32,
        })
    }

    /// Aufbewahrung: gilt `retention_days` eines Suite-Projekts, gilt sie auch fuer dessen Recherche-
    /// Dokumente (nach Anlage). Liefert die Zahl der geloeschten Dokumente.
    pub async fn aufbewahrung_recherchen(&self) -> Res<u64> {
        let (_g, dokumente) = self.schreiben_mit_dokumenten().await?;
        let jetzt = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let mut n = 0;
        for p in self.verz.projekte_auflisten(&self.principal, true).await? {
            let Some(tage) = p.retention_days else {
                continue;
            };
            let grenze = jetzt.saturating_sub(tage.saturating_mul(86_400_000));
            n += self
                .recherchen
                .loeschen_aelter(&self.principal, &p.id, grenze)
                .await?;
        }
        if n > 0 {
            let h = self.herkunft_mit(&dokumente).await?;
            self.abgleich_ohne_sperre(&h).await?;
        }
        Ok(n)
    }

    /// Legt Projektordner, deren Suite-Projekt nicht mehr existiert (Absturz mitten im Löschen), in
    /// den Papierkorb. Liefert deren Zahl.
    pub async fn verwaiste_projektordner_raeumen(&self) -> Res<u32> {
        let _g = self.schreiben_gesichert().await?;
        let Some(ablage) = self.ablage.clone() else {
            return Ok(0);
        };
        let bekannt: HashSet<String> = self
            .verz
            .projekte_auflisten(&self.principal, true)
            .await?
            .into_iter()
            .map(|p| p.id)
            .collect();
        let b = dateien::bestand(&ablage);
        let mut n = 0;
        for p in b.gelesen.iter().chain(b.unklar.iter()) {
            if !bekannt.contains(p) && dateien::projekt_in_papierkorb(&ablage, p).unwrap_or(false) {
                n += 1;
            }
        }
        if n > 0 {
            self.protokoll(
                "projektordner_aufgeraeumt",
                "verwaist",
                "ok",
                &format!("n{n}"),
            );
        }
        Ok(n)
    }

    /// Raeumt Recherche-Dokumente weg, deren Suite-Projekt nicht mehr existiert (z. B. nach einem
    /// Absturz mitten in der Loeschung oder einem Lauf, der ein geloeschtes Projekt traf). Liefert die
    /// Zahl der entfernten Dokumente.
    pub async fn verwaiste_recherchen_raeumen(&self) -> Res<u64> {
        let _g = self.schreiben_gesichert().await?;
        let bekannt: HashSet<String> = self
            .verz
            .projekte_auflisten(&self.principal, true)
            .await?
            .into_iter()
            .map(|p| p.id)
            .collect();
        let mut n = 0;
        for k in self.recherchen.liste(&self.principal, None).await? {
            let Some(pid) = k.project_id else { continue };
            if !bekannt.contains(&pid) && self.recherchen.loeschen(&self.principal, &k.id).await? {
                n += 1;
            }
        }
        if n > 0 {
            self.protokoll("recherchen_aufgeraeumt", "verwaist", "ok", &format!("n{n}"));
        }
        Ok(n)
    }

    #[cfg(test)]
    pub fn verz_fuer_test(&self) -> &Projektverzeichnis {
        &self.verz
    }

    /// Bestaetigt Loeschmeldungen fuer Verweise der eigenen App; fremde Meldungen bleiben stehen,
    /// bis deren App sie anwendet.
    async fn ausgang_bestaetigen(&self) -> Res<usize> {
        let prefix = format!("wai://{LINK_APP}/");
        let mut n = 0;
        for m in self.verz.ausstehende_loeschungen(&self.principal).await? {
            if m.ref_.as_deref().is_some_and(|r| r.starts_with(&prefix)) {
                self.verz.bestaetigen(&self.principal, m.id).await?;
                n += 1;
            }
        }
        Ok(n)
    }

    /// Fuer Tests und die Diagnose: offene Loeschmeldungen (nur Kennungen und Verweis).
    #[cfg_attr(not(test), allow(dead_code))]
    pub async fn offene_meldungen(&self) -> Res<Vec<(String, Option<String>)>> {
        Ok(self
            .verz
            .ausstehende_loeschungen(&self.principal)
            .await?
            .into_iter()
            .map(|m| (m.projekt_id, m.ref_))
            .collect())
    }

    /// Kennungen der Suite-Projekte, die in Frage kommen, wenn eine Besprechung etwas recherchiert:
    /// die Projekte ihrer Ordner, die noch existieren und nicht archiviert sind.
    pub async fn projekte_der_besprechung(&self, meeting_id: &str) -> Res<Vec<String>> {
        let ids = self
            .quellen
            .projekte_der_besprechung(meeting_id)
            .map_err(quelle)?;
        let mut out = Vec::new();
        let mut gesehen = HashSet::new();
        for id in ids {
            if !gesehen.insert(id.clone()) {
                continue;
            }
            if matches!(
                self.verz.projekt_lesen(&self.principal, &id).await,
                Ok(p) if !p.archived
            ) {
                out.push(id);
            }
        }
        Ok(out)
    }
}

fn untertitel(kind: Art, ref_: &str) -> Option<String> {
    if super::herkunft::recherche_id(ref_).is_some() {
        return Some("Recherche · Schnell".into());
    }
    match kind {
        Art::Meeting => Some("Besprechung".into()),
        Art::Book => Some("Buch".into()),
        _ => None,
    }
}
