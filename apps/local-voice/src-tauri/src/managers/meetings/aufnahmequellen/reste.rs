//! Dateien im privaten Ordner, ueber die der Nutzer entscheiden muss: nach Ruecksicherung oder
//! PC-Wechsel ist nicht mehr belegt, dass die App sie angelegt hat.

use super::loeschen::{self, austragen, oeffnen, ohne_leser};
use super::storage::{ausfuehren, schreiben, verbindung};
use super::transfer::Kopien;
use super::{Auftrag, MeetingStore, Result};
use crate::ablage::eintrag::Loeschung;
use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use specta::Type;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum Restart {
    /// Gehoert zu einem geloeschten Gespraech, der Inhalt stimmt: loeschen oder behalten.
    Loeschbar,
    /// Der Inhalt ist ein anderer: die App loescht sie nicht.
    Geaendert,
    /// Liess sich gerade nicht pruefen.
    NichtLesbar,
    /// Die Kopie eines bestehenden Gespraechs fehlt oder ist eine andere.
    KopieFehlt,
}

#[derive(Clone, Debug, Serialize, Type)]
pub struct Rest {
    pub pfad: String,
    pub name: String,
    pub groesse: Option<u64>,
    pub art: Restart,
    /// Titel des Gespraechs, dem die Kopie fehlt.
    pub titel: Option<String>,
}

pub fn reste(store: &MeetingStore, job: &Auftrag) -> Result<Vec<Rest>> {
    let conn = verbindung(store)?;
    let lesen = || -> rusqlite::Result<Vec<(String, String, bool, Option<String>)>> {
        conn.prepare(
            "SELECT c.path, c.sha256, c.state = 'lost', m.title
             FROM import_copies c LEFT JOIN meetings m ON m.id = c.meeting_id
             WHERE c.state IN ('unclear', 'lost') ORDER BY c.path",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect()
    };
    let zeilen = lesen().map_err(|_| "datenbank")?;
    let gesamt = zeilen.len();
    let mut reste = Vec::new();
    for (i, (pfad, sha, verloren, titel)) in zeilen.into_iter().enumerate() {
        job.pruefen()?;
        let datei = Path::new(&pfad);
        let (art, groesse) = if verloren {
            (Restart::KopieFehlt, None)
        } else {
            let gemessen = beurteilen(store, datei, &sha, &|fertig, _| {
                job.melden("hash", i, gesamt, fertig >> 20);
                job.abgebrochen()
            });
            match gemessen {
                Ok(x) => x,
                Err(e) if e == "kopie_fehlt" => {
                    austragen(&conn, &pfad)?;
                    continue;
                }
                Err(e) if e == "abgebrochen" => return Err(e),
                Err(_) => (Restart::NichtLesbar, None),
            }
        };
        reste.push(Rest {
            name: datei
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            pfad,
            groesse,
            art,
            titel: titel.filter(|_| verloren),
        });
    }
    Ok(reste)
}

fn beurteilen(
    store: &MeetingStore,
    pfad: &Path,
    sha: &str,
    schritt: loeschen::Schritt,
) -> Result<(Restart, Option<u64>)> {
    let dir = loeschen::im_privaten(store, pfad)?.ok_or("nicht_lesbar")?;
    let (datei, _) = oeffnen(&dir, pfad.file_name().ok_or("nicht_lesbar")?)?;
    let groesse = datei.metadata().ok().map(|m| m.len());
    let art = if loeschen::messen(&datei, pfad, schritt)? == sha {
        Restart::Loeschbar
    } else {
        Restart::Geaendert
    };
    Ok((art, groesse))
}

/// Die Antwort des Nutzers zu einer Restdatei. Geloescht wird nur auf ausdruecklichen Wunsch und
/// nur die Datei, deren ganzer Inhalt eben noch der belegte war. Sonst bleibt sie liegen, und die
/// App fragt nicht erneut.
pub fn rest_klaeren(store: &MeetingStore, job: &Auftrag, pfad: &str, weg: bool) -> Result<()> {
    let conn = verbindung(store)?;
    let sha: String = conn
        .query_row(
            "SELECT sha256 FROM import_copies WHERE path = ?1 AND state = 'unclear'",
            [pfad],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| "datenbank")?
        .ok_or("rest_fehlt")?;
    let datei = Path::new(pfad);
    if weg {
        let dir = loeschen::im_privaten(store, datei)?.ok_or("nicht_lesbar")?;
        let name = datei.file_name().ok_or("nicht_lesbar")?;
        let (offen, id) = oeffnen(&dir, name)?;
        let gemessen = loeschen::messen(&offen, datei, &|fertig, _| {
            job.melden("hash", 0, 1, fertig >> 20);
            job.abgebrochen()
        })?;
        if gemessen != sha {
            return Err("rest_geaendert".into());
        }
        // Windows loescht erst, wenn kein Handle das Loeschen sperrt.
        drop(offen);
        let ergebnis = ohne_leser(datei, || {
            dir.loeschen(name, &id).map_err(|_| "nicht_lesbar".into())
        })?;
        if ergebnis == Loeschung::Anders {
            return Err("rest_geaendert".into());
        }
    }
    austragen(&conn, pfad)
}

/// Gibt einem Gespraech, dessen Kopie fehlt, eine neue aus einer Datei des Nutzers. Sie muss
/// denselben Inhalt haben. Was unter dem alten Namen liegt, bleibt.
pub fn kopie_erneuern(store: &MeetingStore, job: &Auftrag, pfad: &str, quelle: &str) -> Result<()> {
    let conn = verbindung(store)?;
    let sha: String = conn
        .query_row(
            "SELECT sha256 FROM import_copies WHERE path = ?1 AND state = 'lost'",
            [pfad],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| "datenbank")?
        .ok_or("rest_fehlt")?;
    let mut kopien = Kopien::neu(store)?;
    let neu = kopien.uebernehmen(job, Path::new(quelle), &sha)?;
    let alt_da = Path::new(pfad).symlink_metadata().is_ok();
    job.uebergeben(|| {
        schreiben(store, |tx| {
            let id: Option<String> = tx
                .query_row(
                    "SELECT meeting_id FROM import_copies WHERE path = ?1 AND state = 'lost'",
                    [pfad],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|_| "datenbank")?
                .flatten();
            let id = id.ok_or("rest_fehlt")?;
            ausfuehren(
                tx,
                "UPDATE import_copies SET meeting_id = NULL, state = 'unclear' WHERE path = ?1",
                [pfad],
            )?;
            if !alt_da {
                austragen(tx, pfad)?;
            }
            ausfuehren(
                tx,
                "UPDATE import_copies SET meeting_id = ?2, state = 'kept' WHERE path = ?1",
                params![neu, id],
            )?;
            for tabelle in ["meetings", "meeting_parts"] {
                ausfuehren(
                    tx,
                    &format!("UPDATE {tabelle} SET source_path = ?2 WHERE source_path = ?1"),
                    [pfad, &neu],
                )?;
            }
            Ok(())
        })
    })
}
