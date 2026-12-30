//! K1. Zeitangaben an der Schnittstelle in Unix-Millisekunden.
//! Der Bestand wird bei jedem Import neu ermittelt. Auftragskennungen gelten
//! nur fuer die Laufzeit eines Befehls, auch bei Abbruch des wartenden Clients.

mod automatik;
mod loeschen;
mod media;
#[cfg(test)]
mod migration_tests;
mod reste;
mod scan;
mod storage;
#[cfg(test)]
mod tests;
mod transfer;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, TryLockError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Emitter};

use super::store::MeetingStore;
use crate::managers::calendar::model::CalEvent;

pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(rename = "Aufnahmequelle")] // sonst Namenskollision in bindings.ts
pub struct Quelle {
    pub id: String,
    pub pfad: String,
    pub name: String,
    pub projekt_id: Option<String>,
    pub automatisch: bool,
    pub ab_ms: Option<i64>,
    pub dauerbestaetigt_ms: Option<i64>,
    /// Stand dieser Quelle (`schema.sql`). Bleibt in der App.
    #[serde(skip)]
    pub generation: i64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum Zustand {
    Neu,
    Vorhanden,
    Papierkorb,
    InWarteschlange,
    NurOnline,
    NichtLesbar,
    VermutlichVorhanden,
}

#[derive(Clone, Copy, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum Zeitquelle {
    Metadaten,
    Aenderungszeit,
}

#[derive(Serialize, Type)]
pub struct Aufnahme {
    pub quelle_id: Option<String>,
    pub pfad: String,
    pub name: String,
    pub groesse: Option<u64>,
    pub beginn_ms: Option<i64>,
    pub zeitquelle: Option<Zeitquelle>,
    pub dauer_ms: Option<u64>,
    pub sha256: Option<String>,
    pub zustand: Zustand,
    pub meeting_id: Option<String>,
    pub titel: Option<String>,
}

#[derive(Serialize, Type)]
pub struct Bestand {
    pub aufnahmen: Vec<Aufnahme>,
    pub gruppen: Vec<Vec<String>>,
}

#[derive(Deserialize, Type)]
pub struct Auswahl {
    pub pfad: String,
    pub sha256: String,
}

#[derive(Clone, Serialize)]
struct Fortschritt<'a> {
    auftrag: &'a str,
    phase: &'static str,
    fertig: usize,
    gesamt: usize,
    bloecke: u64,
}

static AUFTRAEGE: OnceLock<Mutex<HashMap<String, Arc<AtomicBool>>>> = OnceLock::new();
static SCAN: Mutex<()> = Mutex::new(());

fn auftraege() -> &'static Mutex<HashMap<String, Arc<AtomicBool>>> {
    AUFTRAEGE.get_or_init(Default::default)
}

pub fn abbrechen(id: &str) -> bool {
    let Ok(liste) = auftraege().lock() else {
        return false;
    };
    let Some(flag) = liste.get(id) else {
        return false;
    };
    flag.store(true, Ordering::Relaxed);
    true
}

/// Ende der App: bricht jeden laufenden Auftrag ab. Wartet eine begonnene Uebergabe an die
/// Datenbank ab; danach beginnt keine mehr.
pub fn alle_abbrechen() {
    if let Ok(liste) = auftraege().lock() {
        for flag in liste.values() {
            flag.store(true, Ordering::Relaxed);
        }
    }
}

pub struct Auftrag {
    id: String,
    flag: Arc<AtomicBool>,
    app: Option<AppHandle>,
}

impl Drop for Auftrag {
    fn drop(&mut self) {
        if let Ok(mut liste) = auftraege().lock() {
            liste.remove(&self.id);
        }
    }
}

impl Auftrag {
    pub fn neu(id: String, app: Option<AppHandle>) -> Result<Self> {
        if id.is_empty()
            || id.len() > 80
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        {
            return Err("auftrag_ungueltig".into());
        }
        let mut liste = auftraege().lock().map_err(|_| "intern")?;
        if liste.contains_key(&id) {
            return Err("beschaeftigt".into());
        }
        let flag = Arc::new(AtomicBool::new(false));
        liste.insert(id.clone(), flag.clone());
        Ok(Self { id, flag, app })
    }

    fn abgebrochen(&self) -> bool {
        self.flag.load(Ordering::Relaxed)
    }

    fn pruefen(&self) -> Result<()> {
        if self.abgebrochen() {
            Err("abgebrochen".into())
        } else {
            Ok(())
        }
    }

    /// Schreibt in die Datenbank, sofern bis hierhin niemand abgebrochen hat. `abbrechen` nimmt
    /// dieselbe Sperre: es wirkt ganz oder kommt nach dem Commit.
    fn uebergeben<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let _abbrechen = auftraege().lock().map_err(|_| "intern")?;
        self.pruefen()?;
        if crate::model_lifecycle::is_exiting() {
            return Err("abgebrochen".into());
        }
        f()
    }

    fn melden(&self, phase: &'static str, fertig: usize, gesamt: usize, bloecke: u64) {
        if let Some(app) = &self.app {
            let _ = app.emit(
                "meeting-sources-progress",
                Fortschritt {
                    auftrag: &self.id,
                    phase,
                    fertig,
                    gesamt,
                    bloecke,
                },
            );
        }
    }

    pub fn ausfuehren<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        // Wer selbst klickt, geht vor: der Automatik-Takt bricht ab und holt es spaeter nach.
        let frist = Instant::now() + Duration::from_secs(10);
        let _sperre = loop {
            match SCAN.try_lock() {
                Ok(sperre) => break sperre,
                Err(TryLockError::Poisoned(e)) => break e.into_inner(),
                Err(TryLockError::WouldBlock) => {}
            }
            if self.id == automatik::AUFTRAG
                || !abbrechen(automatik::AUFTRAG)
                || Instant::now() >= frist
            {
                return Err("beschaeftigt".into());
            }
            self.pruefen()?;
            std::thread::sleep(Duration::from_millis(20));
        };
        self.pruefen()?;
        f()
    }
}

pub use automatik::{auto_stand, automatik_setzen, AutoStand, Automatik};
pub(crate) use loeschen::{kopien_loeschen, nach_loeschen, nachholen};
pub use reste::{kopie_erneuern, rest_klaeren, reste, Rest};
pub(crate) use scan::{gleicher_ordner, untertitel, zugaenglich};
pub use storage::{entfernen, liste, speichern};
pub(crate) use transfer::zugang;
pub use transfer::{alle, auswahl};

pub(super) const MIGRATION: &str = include_str!("schema.sql");

/// Schluessel in `meetings.metadata_json`: worauf die Einwilligung eines Imports beruht.
const EINWILLIGUNG: &str = "import_consent";

/// Kennzeichnung eines Gespraechs, das die Automatik geladen hat: die Einwilligung stammt aus
/// der dauerhaften Bestaetigung fuer den Ordner, nicht aus einer Bestaetigung fuer diese
/// Aufnahme. Sie ist keine Einzelfreigabe fuer die Verarbeitung durch eine KI.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Type)]
pub struct Ordnerbestaetigung {
    pub quelle_id: String,
    pub quelle_name: String,
    pub bestaetigt_ms: i64,
}

pub fn ordnerbestaetigung(store: &MeetingStore, id: &str) -> Result<Option<Ordnerbestaetigung>> {
    Ok(store
        .metadata_json(id)
        .map_err(|_| "datenbank")?
        .and_then(|m| serde_json::from_value(m.get(EINWILLIGUNG)?.clone()).ok()))
}

/// Liegt hier eine Kopie der App? Im Zweifel ja: dann gelten ihre Regeln.
pub(crate) fn ist_kopie(store: &MeetingStore, pfad: &std::path::Path) -> bool {
    loeschen::im_privaten(store, pfad).map_or(true, |dir| dir.is_some())
}

/// Einmal beim Start: Reste abgebrochener Importe und geloeschter Gespraeche.
pub fn aufraeumen(store: &MeetingStore) -> Result<()> {
    Auftrag::neu(automatik::AUFTRAG.into(), None)?.ausfuehren(|| loeschen::aufraeumen(store))
}

pub fn bestand(store: &MeetingStore, job: &Auftrag, ids: &[String]) -> Result<Bestand> {
    let quellen = storage::quellen(store, ids)?;
    let kandidaten = scan::ordner(&quellen, job)?;
    pruefen(store, job, kandidaten)
}

pub fn pfade(store: &MeetingStore, job: &Auftrag, pfade: Vec<String>) -> Result<Bestand> {
    let kandidaten = pfade.into_iter().map(|pfad| (pfad, None)).collect();
    pruefen(store, job, kandidaten)
}

fn pruefen(
    store: &MeetingStore,
    job: &Auftrag,
    kandidaten: Vec<scan::Kandidat>,
) -> Result<Bestand> {
    let aufnahmen = scan::bestand(store, job, kandidaten)?;
    let mut neu: Vec<_> = aufnahmen
        .iter()
        .filter(|a| a.zustand == Zustand::Neu && a.beginn_ms.is_some())
        .collect();
    neu.sort_by_key(|a| a.beginn_ms);
    let gruppen = if let (Some(erste), Some(letzte)) = (neu.first(), neu.last()) {
        let termine = store
            .calendar_events_between(
                erste.beginn_ms.unwrap(),
                letzte.beginn_ms.unwrap() + 1,
                false,
            )
            .map_err(|_| "datenbank")?;
        vorschlaege(&neu, &termine)
    } else {
        Vec::new()
    };
    Ok(Bestand { aufnahmen, gruppen })
}

// Kalenderintervalle und Pausen auf der UTC-Zeitachse. Bei ueberlappenden
// Aufnahmen zaehlt das spaeteste Ende. Ohne Dauer ist keine Pause belegbar.
fn vorschlaege(neu: &[&Aufnahme], termine: &[CalEvent]) -> Vec<Vec<String>> {
    let mut gruppen = Vec::new();
    let mut gruppe = Vec::new();
    let mut ende: Option<i64> = None;
    let mut gemeinsam = HashSet::new();
    for a in neu {
        let Some(start) = a.beginn_ms else { continue };
        let aktuell: HashSet<_> = termine
            .iter()
            .filter(|t| !t.all_day && t.starts_at <= start && start < t.ends_at)
            .map(|t| &t.key)
            .collect();
        if gemeinsam.is_disjoint(&aktuell)
            && !ende.is_some_and(|e| start <= e.saturating_add(1_800_000))
        {
            if gruppe.len() > 1 {
                gruppen.push(std::mem::take(&mut gruppe));
            }
            gruppe.clear();
            ende = None;
        }
        gemeinsam = aktuell;
        gruppe.push(a.pfad.clone());
        if let Some(dauer) = a.dauer_ms.and_then(|d| i64::try_from(d).ok()) {
            ende = ende.max(Some(start.saturating_add(dauer)));
        }
    }
    if gruppe.len() > 1 {
        gruppen.push(gruppe);
    }
    gruppen
}
