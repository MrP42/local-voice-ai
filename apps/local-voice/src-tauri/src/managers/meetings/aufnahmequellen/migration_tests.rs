//! Der Schritt auf den Stand mit Aufnahmequellen (lva#1344): Sicherung, Rueckweg, Abbruch und
//! die Loeschfaelle fuer Altdaten (lva#1223).

use super::{nach_loeschen, MIGRATION};
use crate::managers::meetings::store::{MeetingStore, MIGRATIONS};
use rusqlite::Connection;
use rusqlite_migration::{Migrations, M};
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// Stand vor diesem Schritt. Seine Nummer ergibt sich allein aus dem Platz in `MIGRATIONS`.
fn vorher() -> usize {
    MIGRATIONS
        .iter()
        .position(|m| *m == M::up(MIGRATION))
        .unwrap()
}

fn alter_stand(dir: &TempDir) -> PathBuf {
    let path = dir.path().join("meetings.db");
    let quelle = dir.path().join("meeting-import-alt.wav");
    std::fs::write(&quelle, "vom Nutzer").unwrap();
    let mut conn = Connection::open(&path).unwrap();
    Migrations::new(MIGRATIONS[..vorher()].to_vec())
        .to_latest(&mut conn)
        .unwrap();
    conn.execute_batch(&format!(
        "INSERT INTO meetings (id, title, status, source, source_path, created_at, updated_at)
           VALUES ('ALT', 'Größe', 'ready', 'import', '{}', 1790000000, 1790000000),
                  ('WARTET', 'Wartet', 'queued', 'import', '/in/b.wav', 1790000001, 1790000001);
         INSERT INTO import_queue (meeting_id, seq, state, enqueued_at)
           VALUES ('WARTET', 1, 'waiting', 1790000001);",
        quelle.display()
    ))
    .unwrap();
    path
}

fn zahl(path: &Path, sql: &str) -> i64 {
    Connection::open(path)
        .unwrap()
        .query_row(sql, [], |r| r.get(0))
        .unwrap()
}

fn titel(path: &Path) -> String {
    Connection::open(path)
        .unwrap()
        .query_row("SELECT title FROM meetings WHERE id = 'ALT'", [], |r| {
            r.get(0)
        })
        .unwrap()
}

const TABELLEN: &str = "SELECT COUNT(*) FROM sqlite_master
     WHERE name IN ('import_sources', 'import_source_known', 'import_source_unread',
                    'import_copies', 'import_deleted')";

#[test]
fn altdaten_sicherung_und_rueckweg() {
    let dir = tempfile::tempdir().unwrap();
    let path = alter_stand(&dir);
    let store = MeetingStore::open_at(&path).unwrap();
    assert_eq!(zahl(&path, "PRAGMA user_version"), MIGRATIONS.len() as i64);
    assert_eq!((zahl(&path, TABELLEN), titel(&path).as_str()), (5, "Größe"));
    assert_eq!(zahl(&path, "SELECT COUNT(*) FROM import_copies"), 0);
    assert_eq!(store.queue_rows().unwrap().len(), 1, "die Reihe bleibt");
    assert_eq!(zahl(&path, "SELECT attempts FROM import_queue"), 0);
    drop(store);

    let sicherung = dir.path().join(format!("meetings.db.bak-v{}", vorher()));
    assert_eq!(zahl(&sicherung, "PRAGMA user_version"), vorher() as i64);
    assert_eq!(
        (zahl(&sicherung, TABELLEN), titel(&sicherung).as_str()),
        (0, "Größe")
    );
    assert_eq!(
        zahl(
            &sicherung,
            "SELECT COUNT(*) FROM pragma_integrity_check WHERE integrity_check = 'ok'"
        ),
        1
    );

    // Rueckweg: die Sicherung an die Stelle der Datenbank legen. Der vorige Stand der App
    // oeffnet sie ohne Schritt, die neue App hebt sie erneut.
    for anhang in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(dir.path().join(format!("meetings.db{anhang}")));
    }
    std::fs::copy(&sicherung, &path).unwrap();
    let mut conn = Connection::open(&path).unwrap();
    Migrations::new(MIGRATIONS[..vorher()].to_vec())
        .to_latest(&mut conn)
        .unwrap();
    drop(conn);
    assert_eq!((zahl(&path, TABELLEN), titel(&path).as_str()), (0, "Größe"));
    drop(MeetingStore::open_at(&path).unwrap());
    drop(MeetingStore::open_at(&path).unwrap());
    assert_eq!((zahl(&path, TABELLEN), titel(&path).as_str()), (5, "Größe"));
}

#[test]
fn abgebrochener_schritt_laesst_den_alten_stand() {
    let dir = tempfile::tempdir().unwrap();
    let path = alter_stand(&dir);
    let kaputt: &'static str =
        Box::leak(format!("{MIGRATION}\nINSERT INTO gibt_es_nicht VALUES (1);").into_boxed_str());
    let mut kette = MIGRATIONS[..vorher()].to_vec();
    kette.push(M::up(kaputt));
    let mut conn = Connection::open(&path).unwrap();
    assert!(Migrations::new(kette).to_latest(&mut conn).is_err());
    drop(conn);
    assert_eq!(zahl(&path, "PRAGMA user_version"), vorher() as i64);
    assert_eq!((zahl(&path, TABELLEN), titel(&path).as_str()), (0, "Größe"));
    assert_eq!(
        zahl(
            &path,
            "SELECT COUNT(*) FROM pragma_table_info('import_queue') WHERE name = 'attempts'"
        ),
        0
    );
    drop(MeetingStore::open_at(&path).unwrap());
    assert_eq!(zahl(&path, TABELLEN), 5);
}

/// Loeschfaelle: aelteren Importen fehlt der Beleg. Nichts wird gesperrt, keine Datei geloescht,
/// auch wenn sie den frueheren Namensanfang traegt.
#[test]
fn geloeschte_altdaten_sperren_und_loeschen_nichts() {
    let dir = tempfile::tempdir().unwrap();
    let path = alter_stand(&dir);
    let store = MeetingStore::open_at(&path).unwrap();
    store.soft_delete_meeting("ALT").unwrap();
    store
        .get_connection()
        .unwrap()
        .execute(
            "UPDATE meetings SET audio_state = 'revoked' WHERE id = 'WARTET'",
            [],
        )
        .unwrap();
    assert!(nach_loeschen(&store));
    assert_eq!(
        zahl(
            &path,
            "SELECT (SELECT COUNT(*) FROM import_deleted) + (SELECT COUNT(*) FROM import_copies)"
        ),
        0
    );
    assert!(dir.path().join("meeting-import-alt.wav").exists());
}

/// Loeschfaelle: Widerruf und reines Tonloeschen eines neuen Imports.
#[test]
fn widerruf_und_tonloeschung_lassen_nur_den_hash() {
    let dir = tempfile::tempdir().unwrap();
    let path = alter_stand(&dir);
    let store = MeetingStore::open_at(&path).unwrap();
    let conn = store.get_connection().unwrap();
    let ordner = dir.path().join("meeting-imports");
    std::fs::create_dir(&ordner).unwrap();
    for (id, name) in [("ALT", "a.wav"), ("WARTET", "b.wav")] {
        let datei = ordner.join(name);
        std::fs::write(&datei, "Ton").unwrap();
        let kennung = super::loeschen::kennung(&std::fs::File::open(&datei).unwrap()).unwrap();
        conn.execute(
            "INSERT INTO import_copies (path, sha256, meeting_id, state, file_id)
             VALUES (?1, ?2, ?3, 'kept', ?4)",
            [datei.to_str().unwrap(), name, id, &kennung],
        )
        .unwrap();
    }
    conn.execute_batch(
        "UPDATE meetings SET audio_state = 'deleted' WHERE id = 'ALT';
         UPDATE meetings SET audio_state = 'revoked' WHERE id = 'WARTET';",
    )
    .unwrap();
    assert!(nach_loeschen(&store));
    assert_eq!(std::fs::read_dir(&ordner).unwrap().count(), 0);
    let text = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, String>(0)).unwrap();
    assert_eq!(
        text("SELECT meeting_id || state FROM import_copies"),
        "ALTgone",
        "das Gespraech besteht weiter und belegt seinen Inhalt"
    );
    assert_eq!(text("SELECT sha256 FROM import_deleted"), "b.wav");
}
