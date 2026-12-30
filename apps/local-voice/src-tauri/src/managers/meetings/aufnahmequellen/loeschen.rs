//! Was von einem geloeschten Gespraech bleibt: nur ein Fingerabdruck des Inhalts gegen erneuten
//! Import. Die Kopie der Aufnahme und ihr Name gehen mit dem Gespraech.
//!
//! Geloescht wird ausschliesslich, was dieses Modul selbst angelegt hat (Praefix, direkt im
//! Ordner der Datenbank), nie eine Datei des Nutzers.

use super::storage;
use super::{MeetingStore, Result};
use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) const PRAEFIX: &str = "meeting-import-";

/// Kopien und Fingerabdruecke liegen neben der Datenbank, zu der sie gehoeren.
pub(super) fn ablage(store: &MeetingStore) -> Result<&Path> {
    store.db_path().parent().ok_or_else(|| "app_daten".into())
}

fn eigene(dir: &Path, pfad: &str) -> bool {
    let p = Path::new(pfad);
    p.parent() == Some(dir)
        && p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(PRAEFIX))
}

fn weg(p: &Path) -> bool {
    match std::fs::remove_file(p) {
        Ok(()) => true,
        Err(e) => e.kind() == ErrorKind::NotFound,
    }
}

const QUELLEN: &str = "SELECT id AS meeting_id, source_path FROM meetings
     WHERE source_path IS NOT NULL
     UNION ALL
     SELECT meeting_id, source_path FROM meeting_parts WHERE source_path IS NOT NULL";

/// Quellpfade lebender und geloeschter (oder widerrufener) Gespraeche. Ein Pfad, den noch ein
/// lebendes Gespraech nennt, zaehlt nur dort: beim Zusammenlegen wandert er mit.
fn lage(store: &MeetingStore) -> Result<(HashSet<String>, HashSet<String>)> {
    let conn = store.get_connection().map_err(|_| "datenbank")?;
    let mut stmt = conn
        .prepare(&format!(
            "SELECT q.source_path, m.deleted_at IS NOT NULL OR m.audio_state = 'revoked'
             FROM ({QUELLEN}) q JOIN meetings m ON m.id = q.meeting_id"
        ))
        .map_err(|_| "datenbank")?;
    let zeilen = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)))
        .map_err(|_| "datenbank")?;
    let (mut lebend, mut fort) = (HashSet::new(), HashSet::new());
    for zeile in zeilen {
        let (pfad, geloescht) = zeile.map_err(|_| "datenbank")?;
        let ziel = if geloescht { &mut fort } else { &mut lebend };
        ziel.insert(pfad);
    }
    fort.retain(|p| !lebend.contains(p));
    Ok((lebend, fort))
}

fn kopien(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut liste = Vec::new();
    for e in std::fs::read_dir(dir).map_err(|_| "kopie_loeschen")? {
        let p = e.map_err(|_| "kopie_loeschen")?.path();
        if p.to_str().is_some_and(|s| eigene(dir, s)) {
            liste.push(p);
        }
    }
    Ok(liste)
}

/// Entfernt Kopie und Namen aller geloeschten Gespraeche; behaelt den Fingerabdruck.
fn vergessen(store: &MeetingStore) -> Result<()> {
    let dir = ablage(store)?;
    let (_, fort) = lage(store)?;
    if fort.is_empty() {
        return Ok(());
    }
    if storage::cache(dir)?
        .eintraege
        .keys()
        .any(|p| fort.contains(p))
    {
        storage::cache_aendern(dir, |c| {
            for p in &fort {
                if let Some(h) = c.eintraege.remove(p) {
                    c.geloescht.insert(h.sha256);
                }
            }
        })?;
    }
    let mut alle = true;
    for p in kopien(dir)? {
        if p.to_str().is_some_and(|s| fort.contains(s)) {
            alle &= weg(&p);
        }
    }
    if alle {
        Ok(())
    } else {
        Err("kopie_loeschen".into())
    }
}

/// Offen beim Start der App und solange eine Kopie noch gesperrt war.
static OFFEN: AtomicBool = AtomicBool::new(true);

pub(super) fn vormerken() {
    OFFEN.store(true, Ordering::Release);
}

/// Holt offenes Vergessen nach (Takt der Tonloeschung). `false`: es bleibt offen.
pub(crate) fn nachholen(store: &MeetingStore) -> bool {
    if OFFEN.swap(false, Ordering::AcqRel) && vergessen(store).is_err() {
        vormerken();
        return false;
    }
    true
}

/// Nach dem Loeschen oder Widerrufen eines Gespraechs. `false`: der naechste Takt versucht es
/// erneut (die Kopie war noch in Gebrauch).
pub(crate) fn nach_loeschen(store: &MeetingStore) -> bool {
    vormerken();
    vergessen(store).is_ok()
}

/// Mit dem Ton eines weiter bestehenden Gespraechs gehen auch die Kopien seiner Aufnahmen.
/// Liefert die Zahl und ob nichts zurueckblieb.
pub(crate) fn kopien_loeschen(store: &MeetingStore, id: &str) -> (u32, bool) {
    let pfade = || -> Result<Vec<String>> {
        let conn = store.get_connection().map_err(|_| "datenbank")?;
        // Eine Kopie, die auch ein anderes lebendes Gespraech nennt, gehoert nicht nur ihm.
        let mut stmt = conn
            .prepare(&format!(
                "WITH q AS ({QUELLEN})
                 SELECT DISTINCT source_path FROM q WHERE meeting_id = ?1
                 AND NOT EXISTS (SELECT 1 FROM q x JOIN meetings m ON m.id = x.meeting_id
                     WHERE x.source_path = q.source_path AND x.meeting_id <> ?1
                       AND m.deleted_at IS NULL AND m.audio_state = 'kept')"
            ))
            .map_err(|_| "datenbank")?;
        let zeilen = stmt
            .query_map([id], |r| r.get(0))
            .map_err(|_| "datenbank")?;
        zeilen
            .collect::<std::result::Result<_, _>>()
            .map_err(|_| "datenbank".into())
    };
    let (Ok(dir), Ok(pfade)) = (ablage(store), pfade()) else {
        return (0, false);
    };
    let mut ergebnis = (0, true);
    for p in pfade.iter().filter(|p| eigene(dir, p)).map(Path::new) {
        if p.exists() {
            let ok = weg(p);
            ergebnis = (ergebnis.0 + u32::from(ok), ergebnis.1 && ok);
        }
    }
    ergebnis
}

/// Nur unter der Auftragssperre (kein Import unterwegs): dazu Kopien und Eintraege, deren
/// Import vor der Uebergabe an die Datenbank abbrach.
pub(super) fn aufraeumen(store: &MeetingStore) -> Result<()> {
    let _ = vergessen(store);
    let dir = ablage(store)?;
    let (lebend, fort) = lage(store)?;
    let verwaist = |p: &str| !lebend.contains(p) && !fort.contains(p);
    if storage::cache(dir)?.eintraege.keys().any(|p| verwaist(p)) {
        storage::cache_aendern(dir, |c| c.eintraege.retain(|p, _| !verwaist(p)))?;
    }
    for p in kopien(dir)? {
        if p.to_str().is_some_and(verwaist) {
            let _ = weg(&p);
        }
    }
    Ok(())
}
