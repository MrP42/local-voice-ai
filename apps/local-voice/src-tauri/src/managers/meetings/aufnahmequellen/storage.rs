//! Quellen und Stand der Automatik in der Gespraeche-Datenbank (`schema.sql`).

use super::{scan, MeetingStore, Quelle, Result};
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction, TransactionBehavior};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use ulid::Ulid;

pub(super) fn verbindung(store: &MeetingStore) -> Result<Connection> {
    store.get_connection().map_err(|_| "datenbank".into())
}

/// Alles in einer Schreibtransaktion; bei einem Fehler bleibt nichts zurueck.
pub(super) fn schreiben<T>(
    store: &MeetingStore,
    f: impl FnOnce(&Transaction) -> Result<T>,
) -> Result<T> {
    let mut conn = verbindung(store)?;
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|_| "datenbank")?;
    let wert = f(&tx)?;
    tx.commit().map_err(|_| "datenbank")?;
    Ok(wert)
}

pub(super) fn ausfuehren(
    conn: &Connection,
    sql: &str,
    werte: impl rusqlite::Params,
) -> Result<usize> {
    conn.execute(sql, werte).map_err(|_| "datenbank".into())
}

pub(super) fn spalte(
    conn: &Connection,
    sql: &str,
    werte: impl rusqlite::Params,
) -> Result<Vec<String>> {
    let lesen = || -> rusqlite::Result<Vec<String>> {
        conn.prepare(sql)?.query_map(werte, |r| r.get(0))?.collect()
    };
    lesen().map_err(|_| "datenbank".into())
}

/// Was beim Einschalten der Automatik schon im Ordner lag.
#[derive(Default)]
pub(super) struct Ausgang {
    /// SHA-256 der Inhalte.
    pub inhalte: HashSet<String>,
    /// Damals nicht lesbar (nur online): unter dem SHA-256 des Namens Groesse und Zeit. Beim
    /// ersten Lesen wandert der Inhalt nach `inhalte`.
    pub ungelesen: HashMap<String, String>,
}

fn gueltig(q: &Quelle) -> bool {
    scan::absolut(Path::new(&q.pfad))
        && !q.name.trim().is_empty()
        && q.projekt_id.as_ref().is_none_or(|id| !id.trim().is_empty())
}

fn zeile(r: &Row) -> rusqlite::Result<Quelle> {
    Ok(Quelle {
        id: r.get(0)?,
        pfad: r.get(1)?,
        name: r.get(2)?,
        projekt_id: r.get(3)?,
        automatisch: r.get(4)?,
        ab_ms: r.get(5)?,
        dauerbestaetigt_ms: r.get(6)?,
    })
}

const FELDER: &str = "SELECT id, path, name, project_id, auto, since_ms, confirmed_ms
     FROM import_sources";

pub fn liste(store: &MeetingStore) -> Result<Vec<Quelle>> {
    let conn = verbindung(store)?;
    let lesen = || -> rusqlite::Result<Vec<Quelle>> {
        conn.prepare(&format!("{FELDER} ORDER BY rowid"))?
            .query_map([], zeile)?
            .collect()
    };
    lesen().map_err(|_| "datenbank".into())
}

pub(super) fn eine(conn: &Connection, id: &str) -> Result<Quelle> {
    conn.query_row(&format!("{FELDER} WHERE id = ?1"), [id], zeile)
        .optional()
        .map_err(|_| "datenbank")?
        .ok_or_else(|| "quelle_fehlt".into())
}

pub(super) fn quellen(store: &MeetingStore, ids: &[String]) -> Result<Vec<Quelle>> {
    let mut liste = liste(store)?;
    if !ids.is_empty() {
        if ids.iter().any(|id| !liste.iter().any(|q| q.id == *id)) {
            return Err("quelle_fehlt".into());
        }
        liste.retain(|q| ids.contains(&q.id));
    }
    Ok(liste)
}

pub fn speichern(store: &MeetingStore, quelle: Quelle) -> Result<Quelle> {
    if !gueltig(&quelle) {
        return Err("quelle_ungueltig".into());
    }
    scan::verzeichnis(Path::new(&quelle.pfad))?;
    schreiben(store, |tx| {
        let id = if quelle.id.is_empty() {
            let id = Ulid::new().to_string();
            ausfuehren(
                tx,
                "INSERT INTO import_sources (id, path, name, project_id) VALUES (?1, ?2, ?3, ?4)",
                params![id, quelle.pfad, quelle.name, quelle.projekt_id],
            )?;
            id
        } else {
            // Die Automatik schaltet nur `automatik_setzen`; hier gilt der gespeicherte Stand,
            // und in einem anderen Ordner beginnt sie ausgeschaltet.
            if eine(tx, &quelle.id)?.pfad != quelle.pfad {
                ausfuehren(
                    tx,
                    "UPDATE import_sources SET auto = 0, since_ms = NULL, confirmed_ms = NULL
                     WHERE id = ?1",
                    [&quelle.id],
                )?;
                ausgang_setzen(tx, &quelle.id, &Ausgang::default())?;
            }
            ausfuehren(
                tx,
                "UPDATE import_sources SET path = ?2, name = ?3, project_id = ?4 WHERE id = ?1",
                params![quelle.id, quelle.pfad, quelle.name, quelle.projekt_id],
            )?;
            quelle.id.clone()
        };
        eine(tx, &id)
    })
}

pub fn entfernen(store: &MeetingStore, id: &str) -> Result<()> {
    schreiben(store, |tx| {
        match ausfuehren(tx, "DELETE FROM import_sources WHERE id = ?1", [id])? {
            0 => Err("quelle_fehlt".into()),
            _ => Ok(()),
        }
    })
}

/// Schaltet die Automatik; `an` nennt den Ausgangsbestand und den Zeitpunkt der Bestaetigung.
pub(super) fn schalten(
    store: &MeetingStore,
    vorher: &Quelle,
    an: Option<(&Ausgang, i64)>,
) -> Result<Quelle> {
    schreiben(store, |tx| {
        if eine(tx, &vorher.id)?.pfad != vorher.pfad {
            return Err("quelle_ungueltig".into());
        }
        match an {
            Some((ausgang, jetzt)) => {
                ausgang_setzen(tx, &vorher.id, ausgang)?;
                // Jede Bestaetigung ist eine eigene, auch in derselben Millisekunde.
                ausfuehren(
                    tx,
                    "UPDATE import_sources SET auto = 1, since_ms = ?2,
                         confirmed_ms = max(?2, coalesce(confirmed_ms, 0) + 1) WHERE id = ?1",
                    params![vorher.id, jetzt],
                )?;
            }
            None => {
                ausfuehren(
                    tx,
                    "UPDATE import_sources SET auto = 0 WHERE id = ?1",
                    [&vorher.id],
                )?;
            }
        }
        eine(tx, &vorher.id)
    })
}

/// Gilt die Dauerbestaetigung, mit der `q` gelesen wurde, noch? In der Transaktion des Einreihens.
pub(super) fn freigegeben(conn: &Connection, q: &Quelle) -> Result<()> {
    match eine(conn, &q.id) {
        Ok(jetzt)
            if jetzt.automatisch
                && jetzt.pfad == q.pfad
                && jetzt.dauerbestaetigt_ms == q.dauerbestaetigt_ms =>
        {
            Ok(())
        }
        Err(e) if e != "quelle_fehlt" => Err(e),
        _ => Err("ausgeschaltet".into()),
    }
}

fn ausgang_setzen(conn: &Connection, id: &str, ausgang: &Ausgang) -> Result<()> {
    for tabelle in ["import_source_known", "import_source_unread"] {
        ausfuehren(
            conn,
            &format!("DELETE FROM {tabelle} WHERE source_id = ?1"),
            [id],
        )?;
    }
    for sha in &ausgang.inhalte {
        ausfuehren(
            conn,
            "INSERT INTO import_source_known (source_id, sha256) VALUES (?1, ?2)",
            [id, sha],
        )?;
    }
    for (name, stand) in &ausgang.ungelesen {
        ausfuehren(
            conn,
            "INSERT INTO import_source_unread (source_id, name_hash, stamp) VALUES (?1, ?2, ?3)",
            [id, name, stand],
        )?;
    }
    Ok(())
}

pub(super) fn ausgang(store: &MeetingStore, id: &str) -> Result<Ausgang> {
    let conn = verbindung(store)?;
    let inhalte = spalte(
        &conn,
        "SELECT sha256 FROM import_source_known WHERE source_id = ?1",
        [id],
    )?;
    let ungelesen = || -> rusqlite::Result<HashMap<String, String>> {
        conn.prepare("SELECT name_hash, stamp FROM import_source_unread WHERE source_id = ?1")?
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
    };
    Ok(Ausgang {
        inhalte: inhalte.into_iter().collect(),
        ungelesen: ungelesen().map_err(|_| "datenbank")?,
    })
}

/// Eine beim Einschalten nicht lesbare Datei ist gelesen: ihr Inhalt gehoert zum Ausgangsbestand.
pub(super) fn nachgelesen(store: &MeetingStore, id: &str, name: &str, sha: &str) -> Result<()> {
    schreiben(store, |tx| {
        ausfuehren(
            tx,
            "INSERT OR IGNORE INTO import_source_known (source_id, sha256)
             SELECT source_id, ?3 FROM import_source_unread WHERE source_id = ?1 AND name_hash = ?2",
            [id, name, sha],
        )?;
        ausfuehren(
            tx,
            "DELETE FROM import_source_unread WHERE source_id = ?1 AND name_hash = ?2",
            [id, name],
        )?;
        Ok(())
    })
}
