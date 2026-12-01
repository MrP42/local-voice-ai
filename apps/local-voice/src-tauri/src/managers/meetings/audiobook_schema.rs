//! lva#862: das Hoerbuchschema schemabasiert pruefen und nachholen, unabhaengig von `user_version`.
//!
//! `to_latest` zaehlt nur die Version. Eine Datenbank aus Zwischenstaenden des P5-Zweigs (P5 an
//! frueherer Stelle der Kette als heute) kann deshalb bei der heutigen Version stehen, ohne dass
//! die Hoerbuch-Schritte (Index 21 und 22) je gelaufen sind: Pfad `7c504ea0b` -> `fa3c2f91` ->
//! Kopf `3c456f9d`. Beim zweiten Lauf (P5 als Index 23, `user_version` 24) lief der Claim-Schritt
//! (Index 22) gegen eine fehlende Steuertabelle, der erste Hoerbuch-Schritt (Index 21) nie; die
//! Angleichung in `store::adopt_p5_first_database` erkennt diesen Stand allein an der Version und
//! nimmt an, das Hoerbuch sei da.
//!
//! Hier steht das Sicherheitsnetz dahinter: nach den Migrationen wird das Ist-Schema gegen das
//! Soll-Schema der beiden Hoerbuch-Schritte gehalten, und was fehlt, wird angelegt. Das Soll-Schema
//! entsteht aus den Schritten selbst (in einer leeren Speicherdatenbank angewendet), nicht aus
//! einem kopierten SQL-Text: ein Schritt, der sich aendert, aendert auch das Soll.
//!
//! Nur additiv und idempotent: es werden nur FEHLENDE Objekte angelegt (Tabellen, Trigger), kein
//! vorhandenes Objekt und keine vorhandene Zeile wird veraendert oder geloescht (auch nicht die
//! Zeilen in `audiobook_adoption`). Nach jedem Nachholen werden fehlende Steuerzeilen wie im
//! Schritt aus den vorhandenen Hoerbuch-Teilen der Warteschlange zurueckgefuellt (auch bei
//! vorhandener Tabelle mit fehlendem Einfuegetrigger). Alles in EINER Transaktion unter
//! der Schreibsperre: bei einem Fehler oder Abbruch bleibt die Datenbank wie vorher.

use std::collections::HashSet;

use anyhow::Result;
use rusqlite::{params, Connection, TransactionBehavior};

use super::audiobook::MIGRATION as AUDIOBOOK_MIGRATION;
use super::store::{AUDIOBOOK_ADOPTION_MIGRATION, MIGRATIONS};

/// Rueckfuellung wie im Schritt (`audiobook.sql`), nur als `INSERT OR IGNORE`: eine Zeile, die es
/// schon gibt, bleibt unberuehrt. Laeuft bei jedem Nachholen, nicht nur mit der Steuertabelle.
const BACKFILL: &str = "INSERT OR IGNORE INTO audiobook_control (meeting_id)
    SELECT meeting_id FROM import_part WHERE kind = 'audiobook';";

/// Ein Objekt des Schemas: Art (`table`, `trigger`, `index`), Name, `CREATE`-Anweisung.
struct Objekt {
    art: String,
    name: String,
    sql: String,
}

/// Das Soll-Schema der Hoerbuch-Schritte, in Anlegereihenfolge. `import_part` steht nur als
/// Platzhalter da, damit die Trigger und die Rueckfuellung des Schritts laufen; es gehoert nicht
/// zum Soll.
fn soll_schema() -> Result<Vec<Objekt>> {
    let referenz = Connection::open_in_memory()?;
    referenz.execute_batch(
        "CREATE TABLE import_part (meeting_id TEXT NOT NULL, kind TEXT NOT NULL);",
    )?;
    referenz.execute_batch(AUDIOBOOK_MIGRATION)?;
    referenz.execute_batch(AUDIOBOOK_ADOPTION_MIGRATION)?;
    let mut stmt = referenz.prepare(
        "SELECT type, name, sql FROM sqlite_master
         WHERE sql IS NOT NULL AND name NOT LIKE 'sqlite_%' AND name <> 'import_part'
         ORDER BY rowid",
    )?;
    let objekte = stmt
        .query_map([], |row| {
            Ok(Objekt {
                art: row.get(0)?,
                name: row.get(1)?,
                sql: row.get(2)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(objekte)
}

/// Die Objekte des Solls, die `conn` nicht hat (Art und Name entscheiden).
fn fehlende<'a>(conn: &Connection, soll: &'a [Objekt]) -> Result<Vec<&'a Objekt>> {
    let mut stmt = conn.prepare("SELECT type, name FROM sqlite_master")?;
    let da = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<HashSet<_>, _>>()?;
    Ok(soll
        .iter()
        .filter(|o| !da.contains(&(o.art.clone(), o.name.clone())))
        .collect())
}

fn user_version(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("PRAGMA user_version", [], |row| row.get(0))?)
}

/// Legt fehlende Objekte der Hoerbuch-Schritte an. `Ok(true)`, wenn etwas nachgeholt wurde,
/// `Ok(false)`, wenn das Schema vollstaendig ist (der Normalfall) oder die Datenbank noch nicht
/// bei der letzten Version steht (dann legen die Migrationen die Objekte selbst an; sie
/// vorwegzunehmen liesse den Schritt scheitern).
///
/// Wird NACH `to_latest` aufgerufen. Ein `Err` laesst die Datenbank unveraendert (eine
/// Transaktion) und ist ein Grund, den Start abzubrechen, wie bei der P5-Angleichung: der Kernpfad
/// der Warteschlange (`queue_mark_running`, `queue_recover`) liest `audiobook_control` und
/// `audiobook_adoption`, mit einem unvollstaendigen Schema scheiterten auch normale Importe erst
/// zur Laufzeit. Der Fehler nennt die Ursache, der naechste Start versucht es erneut.
pub(super) fn repair_audiobook_schema(conn: &mut Connection) -> Result<bool> {
    let soll = soll_schema()?;
    // Schneller Vorabtest ohne Sperre: fast jede Datenbank ist vollstaendig.
    if user_version(conn)? < MIGRATIONS.len() as i64 || fehlende(conn, &soll)?.is_empty() {
        return Ok(false);
    }
    // Unter der Schreibsperre noch einmal pruefen: ein zweiter Prozess (Import-CLI neben der App)
    // kann gleichzeitig nachholen.
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let fehlend = fehlende(&tx, &soll)?;
    if fehlend.is_empty() {
        return Ok(false);
    }
    for objekt in &fehlend {
        tx.execute_batch(&objekt.sql)?;
    }
    // Jeder Hoerbuch-Teil gehoert zu einer Steuerzeile. Sie fehlt fuer Teile, die ankamen, als die
    // Steuertabelle oder der Einfuegetrigger fehlte; vorhandene Zeilen bleiben (`OR IGNORE`).
    tx.execute(BACKFILL, params![])?;
    tx.commit()?;
    Ok(true)
}
