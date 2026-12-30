//! Die Kopien der App und ihr Ende.
//!
//! Geloescht wird ausschliesslich die Datei, die die App selbst angelegt und mit ihrer Kennung in
//! `import_copies` eingetragen hat. Alles andere bleibt liegen, auch wenn es genauso heisst, und
//! was im privaten Ordner liegt, liest die App nur mit gueltigem Eintrag. Was mit einem geloeschten
//! Gespraech geht und was bleibt, regeln die Trigger in `schema.sql` in dessen Transaktion.

use super::storage::{ausfuehren, spalte, verbindung};
use super::{scan, MeetingStore, Result};
use crate::ablage::eintrag::{self, Loeschung, OeffnenArt, OeffnenFehler, Ordner};
use crate::managers::workflows::trigger::folder::{self, HashGrenzen};
use rusqlite::{Connection, OptionalExtension};
use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::File;
use std::io::{ErrorKind, Seek};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// Privater Ordner der Kopien, neben der Datenbank, zu der sie gehoeren.
pub(super) fn ordner(store: &MeetingStore) -> Result<PathBuf> {
    let dir = store.db_path().parent().ok_or("app_daten")?;
    Ok(dir.join("meeting-imports"))
}

/// Der private Ordner als gehaltenes Handle, ueber keine Verknuepfung erreicht. `None`: es gibt ihn
/// nicht.
fn privat(store: &MeetingStore) -> Result<Option<Arc<Ordner>>> {
    let pfad = ordner(store)?;
    match std::fs::symlink_metadata(&pfad) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        _ => scan::verzeichnis(&pfad).map(Some),
    }
}

pub(super) fn ist_privat(store: &MeetingStore, dir: &Ordner) -> Result<bool> {
    // Ein ersetzter privater Ordner ist keiner mehr.
    privat(store)
        .ok()
        .flatten()
        .map_or(Ok(false), |p| p.gleich(dir))
        .map_err(|_| "nicht_lesbar".into())
}

/// Der Ordner, falls `pfad` im privaten Ordner liegt, gleich in welcher Schreibweise.
pub(super) fn im_privaten(store: &MeetingStore, pfad: &Path) -> Result<Option<Arc<Ordner>>> {
    let Some(dir) = pfad.parent().and_then(|p| scan::verzeichnis(p).ok()) else {
        return Ok(None);
    };
    Ok(ist_privat(store, &dir)?.then_some(dir))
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

/// Eine Kopie, die waehrend des Lesens dieselbe bleibt. Windows: solange das Handle offen ist, kann
/// sie niemand aendern, umbenennen oder ersetzen.
pub(crate) struct Kopie {
    _datei: File,
    _ordner: Arc<Ordner>,
    _leser: Leser,
}

pub(super) fn kennung(datei: &File) -> Result<String> {
    eintrag::bleibende_kennung(datei).map_err(|_| "kopie".into())
}

/// Oeffnet `name` im privaten Ordner, ohne einer Verknuepfung zu folgen, und liefert die Kennung.
pub(super) fn oeffnen(dir: &Ordner, name: &OsStr) -> Result<(File, String)> {
    let art = OeffnenArt {
        teilen: 1,
        ..scan::art()
    };
    let datei = dir
        .datei_oeffnen(name, art, eintrag::reparse_urteil)
        .map_err(|e| match e {
            OeffnenFehler::Io(e) if e.kind() == ErrorKind::NotFound => "kopie_fehlt",
            _ => "nicht_lesbar",
        })?;
    let id = kennung(&datei)?;
    Ok((datei, id))
}

/// Oeffnet die gerade angelegte Kopie erneut zum Lesen.
pub(super) fn halten(
    dir: &Arc<Ordner>,
    name: &OsStr,
    file_id: &str,
    leser: Leser,
) -> Result<Kopie> {
    let (datei, id) = oeffnen(dir, name)?;
    if id != file_id {
        return Err("kopie_geaendert".into());
    }
    Ok(Kopie {
        _datei: datei,
        _ordner: dir.clone(),
        _leser: leser,
    })
}

/// Meldet gelesene und alle Bytes; `true` bricht ab.
pub(crate) type Schritt<'a> = &'a dyn Fn(u64, u64) -> bool;

/// SHA-256 am offenen Handle, blockweise.
pub(super) fn messen(datei: &File, pfad: &Path, schritt: Schritt) -> Result<String> {
    let gesamt = datei.metadata().map_err(|_| "nicht_lesbar")?.len();
    let gelesen = Cell::new(0);
    let abgebrochen = Cell::new(false);
    let grenzen = HashGrenzen {
        max_bytes: u64::MAX,
        frist: Duration::MAX,
        abbruch: &|| {
            abgebrochen.set(schritt(gelesen.get(), gesamt));
            gelesen.set(gesamt.min(gelesen.get() + folder::HASH_BLOCK as u64));
            abgebrochen.get()
        },
    };
    let mut leser = datei.try_clone().map_err(|_| "nicht_lesbar")?;
    leser.rewind().map_err(|_| "nicht_lesbar")?;
    match folder::hash_aus(leser, &grenzen, pfad) {
        Ok(h) => Ok(h.hash),
        Err(_) if abgebrochen.get() => Err("abgebrochen".into()),
        Err(_) => Err("nicht_lesbar".into()),
    }
}

/// Vor dem Lesen der Quelle eines Gespraechs. `None`: liegt nicht im privaten Ordner. Dort liest
/// die App nur, was eingetragen ist und nicht geloescht wird.
///
/// Nach Ruecksicherung oder PC-Wechsel haben die Dateien neue Kennungen. Dann genuegt zum Lesen,
/// dass der ganze Inhalt der belegte ist; loeschen darf die App die Datei damit nicht.
pub(crate) fn lesen(store: &MeetingStore, pfad: &Path, schritt: Schritt) -> Result<Option<Kopie>> {
    let Some(dir) = im_privaten(store, pfad)? else {
        return Ok(None);
    };
    let name = pfad.file_name().ok_or("pfad_ungueltig")?;
    let text = pfad.to_str().ok_or("pfad_ungueltig")?;
    let conn = verbindung(store)?;
    let mut liste = leser();
    let (file_id, read_id, sha): (String, Option<String>, String) = conn
        .query_row(
            "SELECT file_id, read_id, sha256 FROM import_copies
             WHERE path = ?1 AND state IN ('kept', 'lost')",
            [text],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|_| "datenbank")?
        .ok_or("kopie_geloescht")?;
    let leser = Leser::eintragen(&mut liste, pfad);
    drop(liste);
    let pruefen = || -> Result<File> {
        let (datei, id) = oeffnen(&dir, name)?;
        if id == file_id || read_id.as_ref() == Some(&id) {
            return Ok(datei);
        }
        if messen(&datei, pfad, schritt)? != sha {
            return Err("kopie_geaendert".into());
        }
        let gilt = ausfuehren(
            &conn,
            "UPDATE import_copies SET read_id = ?2, state = 'kept'
             WHERE path = ?1 AND sha256 = ?3 AND state IN ('kept', 'lost')",
            [text, &id, &sha],
        )?;
        if gilt == 0 {
            return Err("kopie_geloescht".into());
        }
        Ok(datei)
    };
    match pruefen() {
        Ok(datei) => Ok(Some(Kopie {
            _datei: datei,
            _ordner: dir,
            _leser: leser,
        })),
        Err(e) => {
            if e == "kopie_fehlt" || e == "kopie_geaendert" {
                ausfuehren(
                    &conn,
                    "UPDATE import_copies SET state = 'lost' WHERE path = ?1 AND state = 'kept'",
                    [text],
                )?;
            }
            Err(e)
        }
    }
}

/// Wartet, bis niemand mehr `pfad` liest, und haelt neue Leser so lange fern, wie `f` laeuft.
pub(super) fn ohne_leser<T>(pfad: &Path, f: impl FnOnce() -> Result<T>) -> Result<T> {
    let liste = leser();
    if liste.as_ref().is_some_and(|l| l.contains_key(pfad)) {
        return Err("beschaeftigt".into());
    }
    f()
}

/// Traegt eine Kopie aus, die es nicht mehr gibt. Solange das Gespraech besteht, bleibt der Beleg
/// fuer seinen Inhalt.
pub(super) fn austragen(conn: &Connection, pfad: &str) -> Result<()> {
    ausfuehren(
        conn,
        "DELETE FROM import_copies
         WHERE path = ?1 AND state IN ('removing', 'unclear') AND meeting_id IS NULL",
        [pfad],
    )?;
    ausfuehren(
        conn,
        "UPDATE import_copies SET state = 'gone'
         WHERE path = ?1 AND state IN ('removing', 'unclear')",
        [pfad],
    )?;
    Ok(())
}

/// Loescht die vorgemerkten Kopien, die niemand mehr liest, erst die Datei, dann den Eintrag. Was
/// nicht belegt die eingetragene Datei ist, bleibt und wird dem Nutzer vorgelegt (`reste`).
/// Liefert die Zahl der geloeschten Dateien und ob nichts zurueckblieb.
fn bereinigen(store: &MeetingStore, gespraech: Option<&str>) -> Result<(u32, bool)> {
    let conn = verbindung(store)?;
    let offen = || -> rusqlite::Result<Vec<(String, String)>> {
        conn.prepare(
            "SELECT path, file_id FROM import_copies
             WHERE state = 'removing' AND (?1 IS NULL OR meeting_id = ?1)",
        )?
        .query_map([gespraech], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect()
    };
    let offen = offen().map_err(|_| "datenbank")?;
    if offen.is_empty() {
        return Ok((0, true));
    }
    let ordner = ordner(store)?;
    let privat = privat(store)?;
    let liste = leser();
    let (mut zahl, mut ganz) = (0, true);
    for (pfad, file_id) in offen {
        let datei = Path::new(&pfad);
        if liste.as_ref().is_some_and(|l| l.contains_key(datei)) {
            ganz = false;
            continue;
        }
        if let (Some(dir), Some(name)) = (&privat, datei.file_name()) {
            if datei.parent() == Some(&ordner) {
                match dir.loeschen(name, &file_id) {
                    Ok(Loeschung::Geloescht) => zahl += 1,
                    Ok(Loeschung::NichtDa) => {}
                    Ok(Loeschung::Anders) => {
                        ausfuehren(
                            &conn,
                            "UPDATE import_copies SET state = 'unclear'
                             WHERE path = ?1 AND state = 'removing'",
                            [&pfad],
                        )?;
                        continue;
                    }
                    Err(_) => {
                        ganz = false;
                        continue;
                    }
                }
            }
        }
        austragen(&conn, &pfad)?;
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
