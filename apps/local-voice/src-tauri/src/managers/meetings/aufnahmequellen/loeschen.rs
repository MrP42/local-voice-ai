//! Was von einem geloeschten Gespraech bleibt: nur ein Fingerabdruck des Inhalts gegen erneuten
//! Import. Die Kopie der Aufnahme und ihr Name gehen mit dem Gespraech.
//!
//! Geloescht wird ausschliesslich, was `transfer::kopie` vor dem Anlegen eingetragen hat. Eine
//! Datei ohne Eintrag bleibt liegen, gleich wie sie heisst und wo sie liegt.

use super::storage;
use super::{MeetingStore, Result};
use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// Privater Ordner der Kopien.
pub(super) const ORDNER: &str = "meeting-imports";

/// Kopien und Fingerabdruecke liegen neben der Datenbank, zu der sie gehoeren.
pub(super) fn ablage(store: &MeetingStore) -> Result<&Path> {
    store.db_path().parent().ok_or_else(|| "app_daten".into())
}

/// Hat die App diese Datei angelegt? Es zaehlt der Eintrag, dazu der private Ordner.
fn eigene(dir: &Path, cache: &storage::Cache, pfad: &str) -> bool {
    cache.eintraege.get(pfad).is_some_and(|h| h.eigen)
        && Path::new(pfad).parent() == Some(&dir.join(ORDNER))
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
    let fort = fort_sql(&conn)?;
    let mut stmt = conn
        .prepare(&format!(
            "SELECT q.source_path, {fort}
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

/// Entfernt Kopie und Namen aller geloeschten Gespraeche; behaelt den Fingerabdruck.
fn vergessen(store: &MeetingStore) -> Result<()> {
    let (_, fort) = lage(store)?;
    austragen(ablage(store)?, |p| fort.contains(p), true)
}

/// Loescht die eingetragenen Kopien, dann ihren Eintrag. Laesst sich eine Datei nicht loeschen,
/// bleibt ihr Eintrag stehen: nur er belegt, dass sie uns gehoert.
fn austragen(dir: &Path, betroffen: impl Fn(&str) -> bool, sperren: bool) -> Result<()> {
    let cache = storage::cache(dir)?;
    let pfade: Vec<&String> = cache.eintraege.keys().filter(|p| betroffen(p)).collect();
    if pfade.is_empty() {
        return Ok(());
    }
    let (erledigt, offen): (Vec<&String>, Vec<&String>) = pfade
        .into_iter()
        .partition(|p| !eigene(dir, &cache, p) || weg(Path::new(p)));
    storage::cache_aendern(dir, |c| {
        if sperren {
            let inhalte = erledigt.iter().chain(&offen).map(|p| &cache.eintraege[*p]);
            c.geloescht.extend(inhalte.map(|h| h.sha256.clone()));
        }
        for p in &erledigt {
            c.eintraege.remove(*p);
        }
    })?;
    if offen.is_empty() {
        Ok(())
    } else {
        Err("kopie_loeschen".into())
    }
}

/// Traegt Kopien wieder aus, die nie an die Datenbank uebergeben wurden.
pub(super) fn verwerfen(dir: &Path, pfade: &[String]) -> Result<()> {
    austragen(dir, |p| pfade.iter().any(|x| x == p), false)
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
        let behalten = if hat_audio_state(&conn)? {
            "m.audio_state = 'kept'"
        } else {
            "1"
        };
        let mut stmt = conn
            .prepare(&format!(
                "WITH q AS ({QUELLEN})
                 SELECT DISTINCT source_path FROM q WHERE meeting_id = ?1
                 AND NOT EXISTS (SELECT 1 FROM q x JOIN meetings m ON m.id = x.meeting_id
                     WHERE x.source_path = q.source_path AND x.meeting_id <> ?1
                       AND m.deleted_at IS NULL AND {behalten})"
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
    let Ok(cache) = storage::cache(dir) else {
        return (0, false);
    };
    let mut ergebnis = (0, true);
    for p in pfade.iter().filter(|p| eigene(dir, &cache, p)).map(Path::new) {
        if p.exists() {
            let ok = weg(p);
            ergebnis = (ergebnis.0 + u32::from(ok), ergebnis.1 && ok);
        }
    }
    ergebnis
}

/// Nur unter der Auftragssperre (kein Import unterwegs): dazu eingetragene Kopien, deren Import
/// vor der Uebergabe an die Datenbank abbrach.
pub(super) fn aufraeumen(store: &MeetingStore) -> Result<()> {
    let _ = vergessen(store);
    let (lebend, fort) = lage(store)?;
    // Eine noch gesperrte Kopie haelt den Abgleich nicht auf; der naechste versucht es erneut.
    match austragen(
        ablage(store)?,
        |p| !lebend.contains(p) && !fort.contains(p),
        false,
    ) {
        Err(e) if e == "kopie_loeschen" => Ok(()),
        ergebnis => ergebnis,
    }
}

/// Die Spalte kommt erst mit der Tonloeschung (#1219); aeltere Datenbanken kennen sie nicht.
fn hat_audio_state(conn: &rusqlite::Connection) -> Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info('meetings') WHERE name = 'audio_state')",
        [],
        |r| r.get(0),
    )
    .map_err(|_| "datenbank".into())
}

/// SQL-Bedingung: das Gespraech `m` ist geloescht oder seine Einwilligung widerrufen.
pub(super) fn fort_sql(conn: &rusqlite::Connection) -> Result<&'static str> {
    Ok(if hat_audio_state(conn)? {
        "(m.deleted_at IS NOT NULL OR m.audio_state = 'revoked')"
    } else {
        "(m.deleted_at IS NOT NULL)"
    })
}
