//! Die Kopien der App und ihr Ende.
//!
//! Geloescht wird ausschliesslich, was in `import_copies` steht und im privaten Ordner liegt.
//! Eine Datei ohne Eintrag bleibt liegen, gleich wie sie heisst. Was mit einem geloeschten
//! Gespraech geht und was bleibt, regeln die Trigger in `schema.sql` in dessen Transaktion.

use super::storage::{ausfuehren, spalte, verbindung};
use super::{MeetingStore, Result};
use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

/// Privater Ordner der Kopien, neben der Datenbank, zu der sie gehoeren.
pub(super) fn ordner(store: &MeetingStore) -> Result<PathBuf> {
    let dir = store.db_path().parent().ok_or("app_daten")?;
    Ok(dir.join("meeting-imports"))
}

/// Kopien, die gerade jemand liest oder schreibt.
static LESER: Mutex<Option<HashMap<PathBuf, usize>>> = Mutex::new(None);

fn leser() -> MutexGuard<'static, Option<HashMap<PathBuf, usize>>> {
    LESER.lock().unwrap_or_else(|e| e.into_inner())
}

/// Haelt eine Kopie, solange sie gelesen oder geschrieben wird.
pub(crate) struct Leser(PathBuf);

impl Leser {
    fn eintragen(liste: &mut Option<HashMap<PathBuf, usize>>, pfad: &Path) -> Self {
        *liste
            .get_or_insert_default()
            .entry(pfad.to_path_buf())
            .or_default() += 1;
        Self(pfad.to_path_buf())
    }

    /// Fuer eine Kopie, die gleich entsteht.
    pub(super) fn neu(pfad: &Path) -> Self {
        Self::eintragen(&mut leser(), pfad)
    }
}

impl Drop for Leser {
    fn drop(&mut self) {
        if let Some(liste) = leser().as_mut() {
            if let Some(n) = liste.get_mut(&self.0) {
                *n -= 1;
                if *n == 0 {
                    liste.remove(&self.0);
                }
            }
        }
        // Vielleicht wartete das Loeschen auf uns.
        vormerken();
    }
}

/// Vor dem Lesen der Quelle eines Gespraechs. `None`: keine Kopie der App. Eine Kopie, die
/// geloescht wird, liest niemand mehr.
pub(crate) fn lesen(store: &MeetingStore, pfad: &Path) -> Result<Option<Leser>> {
    let mut liste = leser();
    let zustand = spalte(
        &verbindung(store)?,
        "SELECT state FROM import_copies WHERE path = ?1",
        [pfad.to_str().ok_or("pfad_ungueltig")?],
    )?;
    match zustand.first().map(String::as_str) {
        None => Ok(None),
        Some("kept") => Ok(Some(Leser::eintragen(&mut liste, pfad))),
        Some(_) => Err("kopie_geloescht".into()),
    }
}

/// Loescht die vorgemerkten Kopien, die niemand mehr liest, erst die Datei, dann den Eintrag.
/// Liefert die Zahl der geloeschten Dateien und ob nichts zurueckblieb.
fn bereinigen(store: &MeetingStore, gespraech: Option<&str>) -> Result<(u32, bool)> {
    let conn = verbindung(store)?;
    let pfade = spalte(
        &conn,
        "SELECT path FROM import_copies
         WHERE state = 'removing' AND (?1 IS NULL OR meeting_id = ?1)",
        [gespraech],
    )?;
    let privat = ordner(store)?;
    let liste = leser();
    let (mut zahl, mut ganz) = (0, true);
    for pfad in pfade {
        let datei = Path::new(&pfad);
        if liste.as_ref().is_some_and(|l| l.contains_key(datei)) {
            ganz = false;
            continue;
        }
        if datei.parent() == Some(&privat) {
            match std::fs::remove_file(datei) {
                Ok(()) => zahl += 1,
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(_) => {
                    ganz = false;
                    continue;
                }
            }
        }
        // Solange das Gespraech besteht, bleibt der Beleg fuer seinen Inhalt.
        ausfuehren(
            &conn,
            "DELETE FROM import_copies WHERE path = ?1 AND state = 'removing' AND meeting_id IS NULL",
            [&pfad],
        )?;
        ausfuehren(
            &conn,
            "UPDATE import_copies SET state = 'gone' WHERE path = ?1 AND state = 'removing'",
            [&pfad],
        )?;
    }
    Ok((zahl, ganz))
}

/// Offen beim Start der App und solange eine Kopie noch gelesen wurde oder gesperrt war.
static OFFEN: AtomicBool = AtomicBool::new(true);

fn vormerken() {
    OFFEN.store(true, Ordering::Release);
}

/// Loescht, was vorgemerkt ist. `false`: es blieb etwas zurueck, der naechste Takt versucht es
/// erneut.
pub(crate) fn nach_loeschen(store: &MeetingStore) -> bool {
    let ganz = bereinigen(store, None).is_ok_and(|(_, ganz)| ganz);
    if !ganz {
        vormerken();
    }
    ganz
}

/// Holt offenes Loeschen nach (Takt der Tonloeschung).
pub(crate) fn nachholen(store: &MeetingStore) -> bool {
    !OFFEN.swap(false, Ordering::AcqRel) || nach_loeschen(store)
}

/// Mit dem Ton eines weiter bestehenden Gespraechs gehen auch die Kopien seiner Aufnahmen.
pub(crate) fn kopien_loeschen(store: &MeetingStore, id: &str) -> (u32, bool) {
    let ergebnis = bereinigen(store, Some(id)).unwrap_or((0, false));
    if !ergebnis.1 {
        vormerken();
    }
    ergebnis
}

/// Traegt Kopien wieder aus, die nie an die Datenbank uebergeben wurden.
pub(super) fn verwerfen(store: &MeetingStore, pfade: &[String]) -> Result<()> {
    let conn = verbindung(store)?;
    for pfad in pfade {
        ausfuehren(
            &conn,
            "UPDATE import_copies SET state = 'removing' WHERE path = ?1 AND state = 'writing'",
            [pfad],
        )?;
    }
    nach_loeschen(store);
    Ok(())
}

/// Dazu Kopien, deren Import vor der Uebergabe an die Datenbank abbrach. Was gerade entsteht,
/// haelt ein `Leser`.
pub(super) fn aufraeumen(store: &MeetingStore) -> Result<()> {
    let conn = verbindung(store)?;
    for pfad in spalte(
        &conn,
        "SELECT path FROM import_copies WHERE state = 'writing'",
        [],
    )? {
        let liste = leser();
        if !liste
            .as_ref()
            .is_some_and(|l| l.contains_key(Path::new(&pfad)))
        {
            ausfuehren(
                &conn,
                "UPDATE import_copies SET state = 'removing' WHERE path = ?1 AND state = 'writing'",
                [&pfad],
            )?;
        }
    }
    nach_loeschen(store);
    Ok(())
}
