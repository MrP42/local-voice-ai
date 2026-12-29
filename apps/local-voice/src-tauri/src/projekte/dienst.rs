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
use super::quellen::{LvaQuellen, OrdnerKurz};
use super::recherche::RechercheStore;
use super::{anweisungen, Fehler, Res};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use specta::Type;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use wai_projekte::{
    Aenderung, Art, Eintragsansicht, Klasse, LoeschBericht, NeuerEintrag, NeuesProjekt, Projekt,
    ProjektFehler, Projektverzeichnis, ZugeordnetDurch,
};
use wai_security::Principal;

/// Hoechstlaenge von Titeln in Eintraegen (Vertrag `project-entry.title`).
const MAX_TITEL: usize = 300;
/// Hoechstlaenge der Raum-Anweisungen in Zeichen (lva#1242 X1).
pub const MAX_ANWEISUNGEN: usize = 4000;
/// Hoechstlaenge des Raumtitels in Zeichen (lva#1242 X2); längere Titel werden abgelehnt, nicht gekürzt.
pub const MAX_RAUMTITEL: usize = 200;
/// Raum-Einstellungen und Web-Freigabe laufen nacheinander, vom Lesen des Stands bis zum Schreiben der
/// Bestätigung (lva#1242 X1): Eine zweite Änderung dazwischen könnte die Bestätigung sonst verfehlen.
static RAUM_AENDERUNG: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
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
            ProjektFehler::SchemaNeuer { .. } => (
                "projekte.schema",
                "Das Projektverzeichnis stammt von einer neueren App-Version. Bitte die App aktualisieren (nur lesend)."
                    .to_string(),
            ),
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
    pub id: String,
    pub title: String,
    pub goal: Option<String>,
    /// Anweisungen der Person für den Raum (lva#1242 X1); das Versandtor setzt sie als eigene Nutzernachricht direkt vor die letzte Frage.
    pub instructions: Option<String>,
    /// Die Anweisungen sind auf diesem Gerät bestätigt und wirken im Versand (lva#1242 X1).
    pub instructions_confirmed: bool,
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

/// Fehlende Werte kennzeichnen ein beschädigtes Journal oder eine gelöschte Seite.
#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UmbenennungsKonflikt {
    pub projekt_id: String,
    pub projekt_name: Option<String>,
    pub ordner_name: Option<String>,
    pub alt: Option<String>,
    pub neu: Option<String>,
    pub beschaedigt: bool,
}

/// Eine ausdrückliche Wahl darf auch einen dritten Namen ersetzen. Für einen
/// erneuten Absturz zählen dann genau die beiden bei der Wahl gesehenen Namen.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wahl {
    projekt: String,
    ordner: String,
    ziel: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Umbenennung {
    projekt_id: String,
    ordner_id: String,
    alt: String,
    neu: String,
    konflikt: bool,
    wahl: Option<Wahl>,
}

fn umbenennungskonflikt() -> Fehler {
    Fehler::neu(
        "projekte.conflict",
        "Umbenennung offen. Bitte den Namenskonflikt klären.",
    )
}

fn name_pruefen(name: &str) -> Res<()> {
    if name.trim() != name
        || name.is_empty()
        || name.chars().count() > 60
        || name.chars().any(char::is_control)
    {
        return Err(Fehler::neu("folder_name_invalid", "Der Name ist ungültig."));
    }
    Ok(())
}

impl Umbenennung {
    fn lesen(pfad: &Path, id: &str) -> Res<Self> {
        if !fs::symlink_metadata(pfad)
            .map_err(Fehler::speicher)?
            .is_file()
        {
            return Err(umbenennungskonflikt());
        }
        let roh = fs::read_to_string(pfad).map_err(Fehler::speicher)?;
        let (summe, json) = roh.split_once('\n').ok_or_else(umbenennungskonflikt)?;
        if summe != format!("{:x}", Sha256::digest(json.as_bytes())) {
            return Err(umbenennungskonflikt());
        }
        let v: Self = serde_json::from_str(json).map_err(|_| umbenennungskonflikt())?;
        if v.projekt_id != id
            || !suite_id_gueltig(id)
            || !id_gueltig(&v.ordner_id)
            || v.alt.is_empty()
            || name_pruefen(&v.neu).is_err()
            || v.wahl
                .as_ref()
                .is_some_and(|w| w.ziel != v.alt && w.ziel != v.neu)
        {
            return Err(umbenennungskonflikt());
        }
        Ok(v)
    }

    fn schreiben(&self, pfad: &Path) -> Res<()> {
        let ordner = pfad.parent().ok_or_else(umbenennungskonflikt)?;
        let mut tmp = tempfile::NamedTempFile::new_in(ordner).map_err(Fehler::speicher)?;
        let json = serde_json::to_string(self).map_err(Fehler::speicher)?;
        writeln!(tmp, "{:x}", Sha256::digest(json.as_bytes())).map_err(Fehler::speicher)?;
        tmp.write_all(json.as_bytes()).map_err(Fehler::speicher)?;
        tmp.as_file().sync_all().map_err(Fehler::speicher)?;
        tmp.persist(pfad).map_err(Fehler::speicher)?;
        #[cfg(unix)]
        fs::File::open(ordner)
            .and_then(|f| f.sync_all())
            .map_err(Fehler::speicher)?;
        Ok(())
    }

    fn ziel(&self) -> &str {
        self.wahl
            .as_ref()
            .map_or(self.neu.as_str(), |w| w.ziel.as_str())
    }

    fn passt(&self, projekt: &str, ordner: &str) -> bool {
        let (p, o) = self
            .wahl
            .as_ref()
            .map_or((self.alt.as_str(), self.alt.as_str()), |w| {
                (w.projekt.as_str(), w.ordner.as_str())
            });
        (projekt == p || projekt == self.ziel()) && (ordner == o || ordner == self.ziel())
    }
}

// ---------------------------------------------------------------- Dienst

pub struct ProjektDienst {
    verz: Projektverzeichnis,
    journal_ordner: PathBuf,
    #[cfg(test)]
    pub(super) umbenennungsschritt: Option<Box<dyn Fn(&str) -> Res<()> + Send + Sync>>,
    quellen: Arc<dyn LvaQuellen>,
    recherchen: RechercheStore,
    principal: Principal,
    audit: Option<Arc<dyn AuditSenke>>,
    /// Projektordner der App (`projekte/`): Kontextauswahl und Projektdateien (lva#365 P4).
    ablage: Option<PathBuf>,
    /// Dokumentenablage (`<Datenordner>/ablage`): Leserecht und Klasse der Verweisart `ablage`
    /// (Spec Ablage §11, D3-Vorbau).
    dokumentenablage: Option<PathBuf>,
    /// Widerruf nach jeder Änderung, die den Kontext eines Projekts betrifft (P4c-1).
    widerruf: Option<Widerruf>,
    widerrufe: tokio::sync::broadcast::Sender<String>,
    /// Serialisiert Zuordnen und Abgleich: sonst koennte eine Momentaufnahme veralten, waehrend ein
    /// Eintrag fuer eine gerade angelegte Herkunft entsteht, und der Abgleich ihn faelschlich entfernen.
    sperre: tokio::sync::Mutex<()>,
}

pub(super) fn proj_aus(p: &Projekt, anzahl: u32) -> SuiteProjekt {
    SuiteProjekt {
        id: p.id.clone(),
        title: p.title.clone(),
        goal: p.goal.clone(),
        instructions: p.instructions.clone(),
        instructions_confirmed: false,
        data_class: klasse_text(p.data_class).into(),
        special_category: p.special_category,
        archived: p.archived,
        web_research_enabled: p.web_research_enabled == Some(true),
        entry_count: anzahl,
        revision: p.revision.to_string(),
    }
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
    pub async fn open(
        pfad: impl AsRef<Path>,
        quellen: Arc<dyn LvaQuellen>,
        recherchen: RechercheStore,
        principal: Principal,
    ) -> Res<Self> {
        let pfad = pfad.as_ref();
        let dienst = Self {
            verz: Projektverzeichnis::oeffnen(pfad).await?,
            #[cfg(test)]
            umbenennungsschritt: None,
            journal_ordner: pfad
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."))
                .to_path_buf(),
            quellen,
            recherchen,
            principal,
            audit: None,
            ablage: None,
            dokumentenablage: None,
            widerruf: None,
            widerrufe: tokio::sync::broadcast::channel(16).0,
            sperre: tokio::sync::Mutex::new(()),
        };
        dienst.umbenennungen_fortsetzen().await;
        Ok(dienst)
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

    pub(crate) fn widerrufe(&self) -> tokio::sync::broadcast::Receiver<String> {
        self.widerrufe.subscribe()
    }

    fn widerrufen(&self, projekt: &str) {
        let _ = self.widerrufe.send(projekt.to_owned());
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

    #[cfg_attr(not(test), allow(dead_code))]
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
        if let Some(dir) = &self.dokumentenablage {
            let a = crate::ablage::speicher::Ablage::neu(dir.clone());
            if let Ok(alle) = tokio::task::spawn_blocking(move || a.verweise()).await {
                for (id, lebend, klasse) in alle.unwrap_or_default() {
                    let k = ablage_klasse(klasse);
                    let lesbar = lebend && k != Klasse::Restricted;
                    h.hinzufuegen(ablage_link(&id), lesbar, k);
                }
            }
        }
        h.erweitern(self.recherchen.herkunft(&self.principal).await?);
        Ok(h)
    }

    // ---- Projekte

    async fn anzahl(&self, id: &str, h: &LvaHerkunft) -> u32 {
        self.verz
            .eintraege_auflisten(&self.principal, id, h)
            .await
            .map_or(0, |e| e.len() as u32)
    }

    pub async fn projekte(&self) -> Res<Vec<SuiteProjekt>> {
        let h = self.herkunft().await?;
        let alle = self.verz.projekte_auflisten(&self.principal, true).await?;
        let mut out = Vec::with_capacity(alle.len());
        for p in &alle {
            out.push(self.mit_bestaetigung(proj_aus(p, self.anzahl(&p.id, &h).await)));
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
        let titel = titel.trim();
        if titel.is_empty() {
            return Err(Fehler::ungueltig("Der Titel darf nicht leer sein."));
        }
        let mut neu = NeuesProjekt::neu(&clip(titel, 200), klasse);
        neu.special_category = besondere_kategorie;
        let p = self.verz.projekt_anlegen(&self.principal, neu).await?;
        Ok(proj_aus(&p, 0))
    }

    /// Setzt `instructions_confirmed` nach der gerätelokalen Bestätigung (siehe [`super::anweisungen`]):
    /// genau dieser Text zu genau dieser Revision. Ohne Projektordner der App ist nichts bestätigt.
    pub(super) fn mit_bestaetigung(&self, mut sp: SuiteProjekt) -> SuiteProjekt {
        sp.instructions_confirmed = match (&self.ablage, sp.instructions.as_deref()) {
            (Some(o), Some(a)) => sp.revision.parse::<i64>().is_ok_and(|rev| {
                anweisungen::Bestaetigungen::lesen(&o.join(anweisungen::DATEI))
                    .bestaetigt(&sp.id, a, rev)
            }),
            _ => false,
        };
        sp
    }

    /// Ändert die gerätelokalen Bestätigungen. Ein Schreibfehler hebt nichts auf, was vorher nicht
    /// galt: Ohne neue Bestätigung ist der Raum danach unbestätigt (fail-closed), und die Antwort sagt
    /// es über `instructions_confirmed`.
    fn bestaetigungen_aendern(&self, id: &str, f: impl FnOnce(&mut anweisungen::Bestaetigungen)) {
        let Some(o) = &self.ablage else { return };
        if anweisungen::Bestaetigungen::aendern(&o.join(anweisungen::DATEI), f).is_err() {
            self.protokoll(
                "einstellungen",
                id,
                "fehler",
                "bestaetigung_nicht_gespeichert",
            );
        }
    }

    /// Raum-Einstellungen (lva#1242 X1/X2): Titel, Anweisungen und Web-Freigabe in einem Schreibvorgang.
    /// `revision` ist der Stand, den die Oberfläche gesehen hat; weicht er ab, scheitert die Änderung und
    /// nichts wird überschrieben. Leere Anweisungen entfernen sie. Laufende Läufe des Projekts werden
    /// widerrufen, damit keiner mit alten Anweisungen endet.
    pub async fn einstellungen(
        &self,
        id: &str,
        titel: &str,
        anweisungen: &str,
        web: bool,
        revision: &str,
    ) -> Res<SuiteProjekt> {
        let titel = titel.trim();
        if titel.is_empty() {
            return Err(Fehler::ungueltig("Der Titel darf nicht leer sein."));
        }
        if titel.chars().count() > MAX_RAUMTITEL {
            return Err(Fehler::ungueltig("Der Titel ist zu lang."));
        }
        let anweisungen = anweisungen.trim();
        if anweisungen.chars().count() > MAX_ANWEISUNGEN {
            return Err(Fehler::ungueltig("Die Anweisungen sind zu lang."));
        }
        let revision: i64 = revision.parse().map_err(|_| stand_veraltet())?;
        let _reihe = RAUM_AENDERUNG.lock().await;
        let alt = self.verz.projekt_lesen(&self.principal, id).await?;
        let web_alt = alt.web_research_enabled == Some(true);
        let p = self
            .verz
            .projekt_aendern(
                &self.principal,
                id,
                revision,
                Aenderung {
                    title: Some(titel.to_string()),
                    instructions: Some((!anweisungen.is_empty()).then(|| anweisungen.to_string())),
                    web_research_enabled: (web != web_alt).then_some(Some(web)),
                    ..Default::default()
                },
            )
            .await?;
        self.widerrufen(id);
        // Speichern in den Einstellungen ist die ausdrückliche Bestätigung auf diesem Gerät, gebunden an
        // die neue Revision.
        self.bestaetigungen_aendern(id, |b| b.setzen(id, anweisungen, p.revision));
        self.protokoll("einstellungen", id, "ok", "konfiguration_geaendert");
        if web != web_alt {
            self.protokoll(
                "web_freigabe",
                id,
                if web { "an" } else { "aus" },
                "konfiguration_geaendert",
            );
        }
        let h = self.herkunft().await?;
        Ok(self.mit_bestaetigung(proj_aus(&p, self.anzahl(id, &h).await)))
    }

    /// Web-Freigabe je Projekt (Opt-in, ADR-0026 Abschnitt 4); jede Aenderung wird protokolliert.
    pub async fn web_freigabe(&self, id: &str, an: bool) -> Res<SuiteProjekt> {
        let reihe = RAUM_AENDERUNG.lock().await;
        let alt = self.verz.projekt_lesen(&self.principal, id).await?;
        let p = self
            .verz
            .projekt_aendern(
                &self.principal,
                id,
                alt.revision,
                Aenderung {
                    web_research_enabled: Some(Some(an)),
                    ..Default::default()
                },
            )
            .await?;
        // Die Projektregeln haben sich geändert: laufende Läufe prüfen frisch.
        self.widerrufen(id);
        // Die Anweisungen sind unberührt: eine gültige Bestätigung gilt für die neue Revision weiter.
        self.bestaetigungen_aendern(id, |b| b.mitnehmen(id, alt.revision, p.revision));
        drop(reihe);
        self.protokoll(
            "web_freigabe",
            id,
            if an { "an" } else { "aus" },
            "konfiguration_geaendert",
        );
        let h = self.herkunft().await?;
        Ok(self.mit_bestaetigung(proj_aus(&p, self.anzahl(id, &h).await)))
    }

    /// Umbenennen aus der Seitenleiste (lva#1242): nur der Titel. Zeigt ein Besprechungsordner auf
    /// das Projekt, bekommt er denselben Namen, damit „Gespräche“ und Vorlesen dieselbe Liste zeigen
    /// (lva#1211). Namen gelten wie in „Gespräche“: 1 bis 60 Zeichen, keine Steuerzeichen, unter
    /// Ordnern und laufenden Projekten nicht doppelt. Die Anweisungen sind unberührt, ihre
    /// Bestätigung gilt weiter; der Titel geht nicht in einen Lauf ein, also wird nichts widerrufen.
    pub async fn umbenennen(&self, id: &str, titel: &str) -> Res<SuiteProjekt> {
        let name = titel.trim();
        name_pruefen(name)?;
        let reihe = RAUM_AENDERUNG.lock().await;
        let sperre = self.sperre.lock().await;
        let alt = self.projekt(id).await?;
        if alt.archived {
            return Err(ProjektFehler::Archiviert.into());
        }
        if !suite_id_gueltig(id)
            || self
                .journal_pfad(id)
                .try_exists()
                .map_err(Fehler::speicher)?
        {
            return Err(umbenennungskonflikt());
        }
        let ordner = self.quellen.ordner().map_err(quelle)?;
        // Bei mehreren Verweisen: der Ordner mit dem bisherigen Namen, sonst der erste.
        let verwiesen = || {
            ordner
                .iter()
                .filter(|o| o.projekt_id.as_deref() == Some(id))
        };
        let eigener = verwiesen()
            .find(|o| gemeinsam::name_schluessel(&o.name) == gemeinsam::name_schluessel(&alt.title))
            .or_else(|| verwiesen().next());
        let p = if let Some(o) = eigener {
            let v = Umbenennung {
                projekt_id: id.to_owned(),
                ordner_id: o.id.clone(),
                alt: alt.title.clone(),
                neu: name.to_owned(),
                konflikt: false,
                wahl: None,
            };
            self.umbenennung_ausfuehren(v, alt, o, true).await?
        } else {
            self.name_frei(id, None, name).await?;
            self.titel_setzen(&alt, name).await?
        };
        drop(sperre);
        drop(reihe);
        self.protokoll("umbenennen", id, "ok", "konfiguration_geaendert");
        let h = self.herkunft().await?;
        Ok(self.mit_bestaetigung(proj_aus(&p, self.anzahl(id, &h).await)))
    }

    fn journal_pfad(&self, id: &str) -> PathBuf {
        self.journal_ordner.join(format!("umbenennung-{id}.json"))
    }

    fn journal_ids(&self) -> Res<Vec<String>> {
        let mut ids = Vec::new();
        for eintrag in fs::read_dir(&self.journal_ordner).map_err(Fehler::speicher)? {
            let name = eintrag.map_err(Fehler::speicher)?.file_name();
            if let Some(id) = name
                .to_str()
                .and_then(|n| n.strip_prefix("umbenennung-"))
                .and_then(|n| n.strip_suffix(".json"))
                .filter(|id| suite_id_gueltig(id))
            {
                ids.push(id.to_owned());
            }
        }
        Ok(ids)
    }

    async fn name_frei(&self, id: &str, ordner_id: Option<&str>, name: &str) -> Res<()> {
        name_pruefen(name)?;
        let neu = gemeinsam::name_schluessel(name);
        let ordner = self.quellen.ordner().map_err(quelle)?;
        let projekte = self.verz.projekte_auflisten(&self.principal, false).await?;
        if ordner
            .iter()
            .any(|o| Some(o.id.as_str()) != ordner_id && gemeinsam::name_schluessel(&o.name) == neu)
            || projekte
                .iter()
                .any(|p| p.id != id && gemeinsam::name_schluessel(&p.title) == neu)
        {
            return Err(Fehler::neu("folder_name_taken", "Den Namen gibt es schon."));
        }
        Ok(())
    }

    async fn titel_setzen(&self, alt: &Projekt, name: &str) -> Res<Projekt> {
        let p = self
            .verz
            .projekt_titel_setzen(&self.principal, &alt.id, alt.revision, &alt.title, name)
            .await?;
        self.bestaetigungen_aendern(&alt.id, |b| b.mitnehmen(&alt.id, alt.revision, p.revision));
        Ok(p)
    }

    fn verknuepfter_ordner(&self, v: &Umbenennung) -> Res<OrdnerKurz> {
        self.quellen
            .ordner()
            .map_err(quelle)?
            .into_iter()
            .find(|o| o.id == v.ordner_id && o.projekt_id.as_deref() == Some(v.projekt_id.as_str()))
            .ok_or_else(umbenennungskonflikt)
    }

    async fn umbenennung_ausfuehren(
        &self,
        mut v: Umbenennung,
        alt: Projekt,
        ordner: &OrdnerKurz,
        erstversuch: bool,
    ) -> Res<Projekt> {
        let pfad = self.journal_pfad(&v.projekt_id);
        let ziel = v.ziel().to_owned();
        if alt.archived {
            return Err(ProjektFehler::Archiviert.into());
        }
        if !v.passt(&alt.title, &ordner.name) {
            v.konflikt = true;
            v.schreiben(&pfad)?;
            return Err(umbenennungskonflikt());
        }
        if alt.title == ziel && ordner.name == ziel && !erstversuch {
            fs::remove_file(pfad).map_err(Fehler::speicher)?;
            return Ok(alt);
        }
        self.name_frei(&alt.id, Some(&ordner.id), &ziel).await?;
        v.schreiben(&pfad)?;
        #[cfg(test)]
        if let Some(schritt) = &self.umbenennungsschritt {
            schritt("journal")?;
        }
        let ordner_geaendert = ordner.name != ziel;
        if ordner_geaendert {
            if let Err(e) = self
                .quellen
                .ordner_umbenennen(&ordner.id, &alt.id, &ordner.name, &ziel)
            {
                if erstversuch
                    && self
                        .verknuepfter_ordner(&v)
                        .is_ok_and(|o| o.name == ordner.name)
                {
                    fs::remove_file(&pfad).map_err(Fehler::speicher)?;
                    return Err(quelle(e));
                }
                v.konflikt = true;
                v.schreiben(&pfad)?;
                return Err(umbenennungskonflikt());
            }
        }
        #[cfg(test)]
        if let Some(schritt) = &self.umbenennungsschritt {
            schritt("ordner")?;
        }
        let p = if alt.title == ziel && !erstversuch {
            alt
        } else {
            match self.titel_setzen(&alt, &ziel).await {
                Ok(p) => p,
                Err(e) => {
                    // Ein Commitfehler kann einen bereits gespeicherten Titel hinterlassen.
                    // Nur bei nachweislich altem Projektstand darf der Ordner zurück.
                    let unveraendert = self.projekt(&alt.id).await.is_ok_and(|p| {
                        p.title == alt.title && p.revision == alt.revision && !p.archived
                    });
                    if erstversuch
                        && unveraendert
                        && (!ordner_geaendert
                            || self
                                .quellen
                                .ordner_umbenennen(&ordner.id, &alt.id, &ziel, &ordner.name)
                                .is_ok())
                    {
                        fs::remove_file(&pfad).map_err(Fehler::speicher)?;
                        return Err(e);
                    }
                    v.konflikt = true;
                    v.schreiben(&pfad)?;
                    return Err(umbenennungskonflikt());
                }
            }
        };
        #[cfg(test)]
        if let Some(schritt) = &self.umbenennungsschritt {
            schritt("projekt")?;
        }
        if !self.verknuepfter_ordner(&v).is_ok_and(|o| o.name == ziel) {
            v.konflikt = true;
            v.schreiben(&pfad)?;
            return Err(umbenennungskonflikt());
        }
        fs::remove_file(pfad).map_err(Fehler::speicher)?;
        Ok(p)
    }

    async fn umbenennungen_fortsetzen(&self) {
        let _reihe = RAUM_AENDERUNG.lock().await;
        let _sperre = self.sperre.lock().await;
        let Ok(ids) = self.journal_ids() else { return };
        for id in ids {
            let Ok(v) = Umbenennung::lesen(&self.journal_pfad(&id), &id) else {
                continue;
            };
            if v.konflikt {
                continue;
            }
            let Ok(p) = self.projekt(&id).await else {
                continue;
            };
            let Ok(o) = self.verknuepfter_ordner(&v) else {
                continue;
            };
            if let Err(e) = self.umbenennung_ausfuehren(v, p, &o, false).await {
                self.protokoll("umbenennen", &id, "fehler", e.code);
            }
        }
    }

    /// Offene Vorgänge mit dem aktuellen Stand beider Speicher.
    pub async fn umbenennungskonflikte(&self) -> Res<Vec<UmbenennungsKonflikt>> {
        let _sperre = self.sperre.lock().await;
        let ids = self.journal_ids()?;
        let mut konflikte = Vec::new();
        if ids.is_empty() {
            return Ok(konflikte);
        }
        let ordner = self.quellen.ordner().ok();
        for id in ids {
            let v = Umbenennung::lesen(&self.journal_pfad(&id), &id).ok();
            let ordner_name = v.as_ref().and_then(|v| {
                ordner
                    .as_ref()?
                    .iter()
                    .find(|o| o.id == v.ordner_id)
                    .map(|o| o.name.clone())
            });
            konflikte.push(UmbenennungsKonflikt {
                projekt_name: self.projekt(&id).await.ok().map(|p| p.title),
                projekt_id: id,
                ordner_name,
                beschaedigt: v.is_none(),
                alt: v.as_ref().map(|v| v.alt.clone()),
                neu: v.map(|v| v.neu),
            });
        }
        Ok(konflikte)
    }

    /// Die Wahl gilt nur für den angezeigten Stand und einen der beiden vermerkten Namen.
    pub async fn umbenennung_klaeren(
        &self,
        id: &str,
        projekt_name: &str,
        ordner_name: &str,
        name: &str,
    ) -> Res<()> {
        let _reihe = RAUM_AENDERUNG.lock().await;
        let _sperre = self.sperre.lock().await;
        if !suite_id_gueltig(id) {
            return Err(umbenennungskonflikt());
        }
        let mut v = Umbenennung::lesen(&self.journal_pfad(id), id)?;
        let p = self.projekt(id).await?;
        let o = self.verknuepfter_ordner(&v)?;
        if p.title != projekt_name || o.name != ordner_name || (name != v.alt && name != v.neu) {
            return Err(umbenennungskonflikt());
        }
        v.konflikt = false;
        v.wahl = Some(Wahl {
            projekt: p.title.clone(),
            ordner: o.name.clone(),
            ziel: name.to_owned(),
        });
        self.umbenennung_ausfuehren(v, p, &o, false).await?;
        Ok(())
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
        let Some(ordner_app) = &self.ablage else {
            return Ok(gemeinsam::Angleich::default());
        };
        let pfad = ordner_app.join(gemeinsam::DATEI);
        let _g = self.sperre.lock().await;
        let mut zettel = gemeinsam::Merkzettel::lesen(&pfad).map_err(quelle)?;
        let mut b = gemeinsam::Angleich::default();
        // Offene Vorgänge dürfen beim Angleich weder neue Verweise noch Doppel erzeugen.
        let mut offen = HashSet::new();
        let mut offene_ordner = HashSet::new();
        for id in self.journal_ids()? {
            let v = Umbenennung::lesen(&self.journal_pfad(&id), &id)?;
            offen.insert(id);
            offene_ordner.insert(v.ordner_id);
        }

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
            if offene_ordner.contains(&o.id)
                || o.projekt_id.as_ref().is_some_and(|id| offen.contains(id))
            {
                b.offen += 1;
                continue;
            }
            if zettel.ordner.contains(&o.id) {
                continue;
            }
            let id = match o.projekt_id.clone() {
                Some(id) => {
                    // Verweis besteht (auch nach Abbruch vor dem Zettel): nur bei lebendem Projekt
                    // die Besprechungen zuordnen, nichts umhängen. Unbekannt oder archiviert: offen
                    // bzw. unverändert lassen.
                    if lebend.iter().any(|p| p.id == id) {
                        let s = self.sync_ohne_sperre(&id, false).await?;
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
            let s = self.sync_ohne_sperre(&id, false).await?;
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
            if offen.contains(&p.id) {
                continue;
            }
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
        let p = self.verz.projekt_lesen(&self.principal, id).await?;
        self.verz
            .archivieren(&self.principal, id, p.revision, true)
            .await?;
        Ok(())
    }

    // ---- Besprechungsordner <-> Suite-Projekt

    /// Verknuepft den Besprechungsordner mit dem Suite-Projekt und ordnet seine Besprechungen zu.
    pub async fn ordner_verknuepfen(&self, ordner_id: &str, suite_id: &str) -> Res<SyncBericht> {
        let _g = self.sperre.lock().await;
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
        self.sync_ohne_sperre(suite_id, true).await
    }

    /// Gleicht die Besprechungen aller Ordner eines Suite-Projekts mit dessen Projektordner ab.
    pub async fn projekt_abgleichen(&self, suite_id: &str) -> Res<SyncBericht> {
        let _g = self.sperre.lock().await;
        self.verz.projekt_lesen(&self.principal, suite_id).await?;
        self.sync_ohne_sperre(suite_id, true).await
    }

    /// `bereinigen`: zusätzlich verwaiste Einträge des Mandanten entfernen (nicht im automatischen
    /// Angleich, lva#1211).
    async fn sync_ohne_sperre(&self, suite_id: &str, bereinigen: bool) -> Res<SyncBericht> {
        let h = self.herkunft().await?;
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
        let _g = self.sperre.lock().await;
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
        let entfernt = self.sync_ohne_sperre(&suite, true).await?.entfernt;
        self.ausgang_bestaetigen().await?;
        Ok(entfernt)
    }

    // ---- Eintraege

    /// Eintraege des Suite-Projekts; vorher laeuft der Abgleich, damit Geloeschtes nicht erscheint.
    pub async fn eintraege(&self, suite_id: &str) -> Res<Vec<EintragSicht>> {
        let _g = self.sperre.lock().await;
        let h = self.herkunft().await?;
        self.abgleich_ohne_sperre(&h).await?;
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
        suite_id: &str,
        art: Art,
        ref_: String,
        titel: &str,
        klasse: Klasse,
        durch: ZugeordnetDurch,
    ) -> Res<Option<String>> {
        let h = self.herkunft().await?;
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
    async fn verweis_entfernen(&self, suite_id: &str, ref_: &str) -> Res<bool> {
        let r = self.verweis_entfernen_roh(suite_id, ref_).await;
        if r.is_err() {
            self.widerrufen(suite_id);
        }
        r
    }

    async fn verweis_entfernen_roh(&self, suite_id: &str, ref_: &str) -> Res<bool> {
        let h = self.herkunft().await?;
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
        let _g = self.sperre.lock().await;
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
        let _g = self.sperre.lock().await;
        self.verweis_entfernen(suite_id, &buch_link(buch_id)).await
    }

    /// Ordnet einem Projekt eine einzelne Besprechung zu (ohne Ordner). Idempotent.
    pub async fn besprechung_zuordnen(&self, suite_id: &str, meeting_id: &str) -> Res<()> {
        let _g = self.sperre.lock().await;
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
        let _g = self.sperre.lock().await;
        self.verweis_entfernen(suite_id, &besprechung_link(meeting_id))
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
        let _g = self.sperre.lock().await;
        let titel = if titel.trim().is_empty() {
            "Recherche"
        } else {
            titel
        };
        self.verweis_zuordnen(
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
        let _g = self.sperre.lock().await;
        if !crate::ablage::id_gueltig(crate::ablage::PRAEFIX_DATEI, dat_id) {
            return Err(Fehler::ungueltig("Kennung der Datei ungültig."));
        }
        let titel = if titel.trim().is_empty() {
            "Dokument"
        } else {
            titel
        };
        self.verweis_zuordnen(
            suite_id,
            Art::Document,
            ablage_link(dat_id),
            titel,
            ablage_klasse(klasse),
            durch,
        )
        .await
        .map(|_| ())
    }

    // ---- Texte, Projektdateien und Kontext (lva#365 P4)

    /// Ordnet einem Projekt eine Vorlesen-Seite zu (`wai://lva/seite/<id>`). Idempotent.
    pub async fn seite_zuordnen(&self, suite_id: &str, seite_id: &str) -> Res<()> {
        let _g = self.sperre.lock().await;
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
        let _g = self.sperre.lock().await;
        self.verweis_entfernen(suite_id, &seite_link(seite_id))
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
        let _g = self.sperre.lock().await;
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
            self.datei_eintragen(&ablage, suite_id, &id, &name).await?;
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
        ablage: &Path,
        suite_id: &str,
        id: &str,
        name: &str,
    ) -> Res<()> {
        let link = projektdatei_link(suite_id, id);
        let neu = self
            .verweis_zuordnen(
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
                .eintrag_mit_link(suite_id, &link)
                .await?
                .ok_or_else(|| Fehler::neu("projekte.not_found", "Nicht gefunden"))?,
        };
        dateien::eingetragen(ablage, suite_id, id, &eintrag).map_err(quelle)
    }

    async fn eintrag_mit_link(&self, suite_id: &str, link: &str) -> Res<Option<String>> {
        let h = self.herkunft().await?;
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
        let _g = self.sperre.lock().await;
        Self::projekt_pruefen(suite_id)?;
        let ablage = self.ablage()?.to_path_buf();
        let begonnen = dateien::entfernen_beginnen(&ablage, suite_id, datei_id).map_err(quelle);
        // Die Datei ist ab hier (halb) entfernt, auch wenn das Beginnen scheitert: Laufende Läufe
        // prüfen frisch, bevor die Mitgliedschaft fällt.
        self.widerrufen(suite_id);
        begonnen?;
        let weg = self
            .verweis_entfernen(suite_id, &projektdatei_link(suite_id, datei_id))
            .await?;
        // Ohne Eintrag (Abbruch davor, Abgleich): der Abgleich räumt nach, die Herkunft ist weg.
        if !weg {
            let h = self.herkunft().await?;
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
        let _g = self.sperre.lock().await;
        Self::projekt_pruefen(suite_id)?;
        self.verz.projekt_lesen(&self.principal, suite_id).await?;
        let ablage = self.ablage()?.to_path_buf();
        let n = dateien::neu_aufbauen(&ablage, suite_id).map_err(quelle)?;
        self.protokoll("dateien_neu_aufgebaut", suite_id, "ok", &format!("n{n}"));
        Ok(n)
    }

    /// Bewusst aufnehmen, was der Wiederanlauf im Projektordner gefunden hat.
    pub async fn gefundene_datei_aufnehmen(&self, suite_id: &str, datei_id: &str) -> Res<()> {
        let _g = self.sperre.lock().await;
        Self::projekt_pruefen(suite_id)?;
        let ablage = self.ablage()?.to_path_buf();
        let name = dateien::gefundene_aufnehmen(&ablage, suite_id, datei_id).map_err(quelle)?;
        self.datei_eintragen(&ablage, suite_id, datei_id, &name)
            .await
    }

    /// Wiederanlauf der Projektdateien aller Projekte (Start und Pflege): unterbrochene Entfernungen
    /// fortsetzen, abgelegte Dateien eintragen, verwaiste Kopien als gefunden vermerken. Liefert die
    /// Zahl der Projekte mit Befund.
    pub async fn dateien_wiederanlauf(&self) -> Res<u32> {
        let _g = self.sperre.lock().await;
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
                            .datei_eintragen(&ablage, &p, id, &d.name)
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
            let h = self.herkunft().await?;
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
        let liste = self.eintraege(suite_id).await?;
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
        Self::projekt_pruefen(suite_id)?;
        let ablage = self.ablage()?.to_path_buf();
        let liste = self.eintraege(suite_id).await?;
        let mitglieder = Self::mitglieder(&liste);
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
        // Version der Schalterdatei VOR dem Lesen des Stands: ändert jemand dazwischen, scheitert das
        // Schreiben mit Konflikt.
        let version = Schalter::laden(&ablage).version();
        if let Some(erwartet) = erwartet {
            let aktuell = self.kontext_uebersicht(suite_id).await?.stand;
            if aktuell != erwartet {
                return Err(stand_veraltet());
            }
        }
        let liste = self.eintraege(suite_id).await?;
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
        self.kontext_uebersicht(suite_id).await
    }

    // ---- Loeschkaskade und Aufbewahrung

    /// Entfernt Eintraege, deren Herkunft nicht mehr existiert; liefert deren Zahl.
    pub async fn abgleichen(&self) -> Res<usize> {
        let _g = self.sperre.lock().await;
        let h = self.herkunft().await?;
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
    pub async fn loeschen(&self, suite_id: &str) -> Res<LoeschErgebnis> {
        let _g = self.sperre.lock().await;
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
        let _g = self.sperre.lock().await;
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
            let h = self.herkunft().await?;
            self.abgleich_ohne_sperre(&h).await?;
        }
        Ok(n)
    }

    /// Legt Projektordner, deren Suite-Projekt nicht mehr existiert (Absturz mitten im Löschen), in
    /// den Papierkorb. Liefert deren Zahl.
    pub async fn verwaiste_projektordner_raeumen(&self) -> Res<u32> {
        let _g = self.sperre.lock().await;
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
        let _g = self.sperre.lock().await;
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
