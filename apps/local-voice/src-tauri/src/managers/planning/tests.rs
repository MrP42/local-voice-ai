//! Tests der Besprechungsplanung in der App (P3): Migrationskette, Fremdschluessel, Befehle und
//! der Abgleich-Lauf von Adapter C mit synthetischen Terminen (Domains `example.*`).
//!
//! Jeder Test legt eine eigene Datenbank in einem Temp-Verzeichnis an; produktive Daten werden nie
//! beruehrt.

use besprechungsplanung::consent::StartModus;
use besprechungsplanung::invitation::{Einladung, Gestaltung};
use besprechungsplanung::model::{
    AdapterKind, AgendaItem, Consent, ConsentChannel, ConsentState, GoalType, Hints, Plan,
    PlanInput, PlanLink, PlanStatus, Roles, SyncState,
};
use besprechungsplanung::store as plan_store;
use besprechungsplanung::sync::Ereignis;
use rusqlite::types::Value;
use rusqlite::Connection;
use rusqlite_migration::Migrations;

use super::adapter_c::{self, abgleich_lauf, klartext, termin_waehlen, AbgleichBericht};
use super::*;
use crate::managers::calendar::model::{event_key, Attendee, CalEvent, CalendarKind};
use crate::managers::meetings::store::{MeetingStore, SyncMeta, MIGRATIONS};

const NOW: i64 = 1_790_000_000_000;
const H: i64 = 3_600_000;
const D: i64 = 24 * H;
const SRC: &str = "src1";

struct Fix {
    _dir: tempfile::TempDir,
    store: MeetingStore,
}

fn fix() -> Fix {
    let dir = tempfile::tempdir().unwrap();
    let store = MeetingStore::open_at(&dir.path().join("meetings.db")).unwrap();
    store
        .calendar_source_add(SRC, CalendarKind::Ics, "Kalender", None, NOW)
        .unwrap();
    Fix { _dir: dir, store }
}

fn eingabe() -> PlanInput {
    PlanInput {
        title: "Abstimmung Posteingang".into(),
        goal_type: GoalType::Entscheiden,
        goal_text: "Wir entscheiden, ob der Pilot im Januar startet.".into(),
        expected_result: Some("Entscheidung mit Termin".into()),
        duration_min: 25,
        classification: "intern".into(),
        agenda: vec![AgendaItem {
            minutes: 25,
            topic: "Optionen".into(),
            owner: None,
        }],
        roles: Roles::default(),
        materials: vec![],
        hints: Hints::default(),
        transcription_planned: true,
        minutes_template_id: None,
    }
}

/// Planung im Status `uebergeben` samt Einladungstext.
fn uebergeben(s: &MeetingStore) -> (Plan, Einladung) {
    let p = plan_anlegen(s, &eingabe(), NOW).unwrap();
    let e = einladung_erzeugen(s, &p.id, &Gestaltung::default(), NOW).unwrap();
    (plan_laden(s, &p.id).unwrap().unwrap(), e)
}

/// So steht der Block im Termin: eigener Text davor, Teams-Hinweis dahinter.
fn beschreibung(e: &Einladung) -> String {
    format!("Hallo zusammen,\n\n{}\n\nTeilnahme per Teams.", e.text)
}

fn person(email: &str) -> Attendee {
    Attendee {
        email: Some(email.into()),
        name: None,
        organizer: false,
        is_self: false,
        partstat: None,
    }
}

fn termin(uid: &str, start: i64, beschreibung: Option<String>) -> CalEvent {
    CalEvent {
        key: event_key(SRC, uid, start),
        source_id: SRC.into(),
        uid: uid.into(),
        title: "Abstimmung".into(),
        starts_at: start,
        ends_at: start + H,
        all_day: false,
        cancelled: false,
        location: None,
        join_url: None,
        description: beschreibung,
        instance_start: None,
        attendees: vec![],
    }
}

fn instanz(uid: &str, start: i64, original: i64, beschreibung: Option<String>) -> CalEvent {
    CalEvent {
        instance_start: Some(original),
        ..termin(uid, start, beschreibung)
    }
}

fn cache(s: &MeetingStore, events: &[CalEvent]) {
    s.calendar_replace_events(
        SRC,
        events,
        &SyncMeta {
            has_attendee_data: true,
            etag: None,
            last_modified: None,
            now_ms: NOW,
        },
    )
    .unwrap();
}

fn lauf(s: &MeetingStore) -> AbgleichBericht {
    abgleich_lauf(s, NOW).unwrap()
}

fn status(s: &MeetingStore, id: &str) -> PlanStatus {
    plan_laden(s, id).unwrap().unwrap().status
}

fn link(s: &MeetingStore, id: &str) -> PlanLink {
    verknuepfung_laden(s, id).unwrap().unwrap()
}

fn arten(b: &AbgleichBericht) -> Vec<Ereignis> {
    b.ereignisse.iter().map(|e| e.ereignis.clone()).collect()
}

fn personen(s: &MeetingStore, id: &str) -> Vec<(String, ConsentState)> {
    einwilligungen(s, id)
        .unwrap()
        .into_iter()
        .map(|c| (c.person, c.state))
        .collect()
}

/// Eine verknuepfte Planung: Termin `uid` bei `NOW + 2 Tage`, Marke im Text.
fn verknuepft(f: &Fix, uid: &str) -> (Plan, CalEvent) {
    let (p, e) = uebergeben(&f.store);
    let t = termin(uid, NOW + 2 * D, Some(beschreibung(&e)));
    cache(&f.store, std::slice::from_ref(&t));
    assert_eq!(lauf(&f.store).geaendert, 1);
    assert_eq!(status(&f.store, &p.id), PlanStatus::Verknuepft);
    (p, t)
}

// ---------------------------------------------------------------------------
// Migrationskette
// ---------------------------------------------------------------------------

/// Die Kette haengt jeden Schritt des Crates an (Index 16 ff.). Waechst das Crate um einen Schritt,
/// muss er in `store.rs` `MIGRATIONS` ergaenzt werden; dieser Test erinnert daran.
#[test]
fn planning_steps_follow_the_crate() {
    assert_eq!(
        besprechungsplanung::store::MIGRATIONS.len(),
        1,
        "neuer Schritt im Crate: in managers/meetings/store.rs MIGRATIONS hinter dem letzten \
         Planungsschritt anhaengen und diese Zahl anheben"
    );
    assert!(
        MIGRATIONS.len() >= 19,
        "Index 16 = Planung, 17 = Kalender-Instanz, 18 = Bindungen des Einwilligungs-Tors"
    );
}

fn dump(conn: &Connection, table: &str) -> Vec<String> {
    // #1219 ergänzt den Zustand und den hier unbekannten Aufnahmestart.
    let columns =
        if table == "meetings" && conn.prepare("SELECT audio_state FROM meetings").is_err() {
            "*, 'kept', NULL"
        } else {
            "*"
        };
    let mut st = conn
        .prepare(&format!("SELECT {columns} FROM {table} ORDER BY rowid"))
        .unwrap();
    let n = st.column_count();
    st.query_map([], |row| {
        let mut parts = Vec::new();
        for i in 0..n {
            let v: Value = row.get(i)?;
            parts.push(format!("{v:?}"));
        }
        Ok(parts.join("|"))
    })
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

fn table_exists(conn: &Connection, name: &str) -> bool {
    conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        [name],
        |r| r.get::<_, i64>(0),
    )
    .unwrap()
        > 0
}

fn user_version(conn: &Connection) -> i64 {
    conn.query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap()
}

/// Eine Datenbank auf dem Stand VOR der Planung (Index 0 bis 15) mit Altdaten bekommt die
/// Planungstabellen und die Instanzspalte; jede Altzeile bleibt byte-gleich, nichts geht verloren.
#[test]
fn the_planning_migration_is_appended_and_keeps_old_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("meetings.db");
    let alt = 16;
    {
        let mut conn = Connection::open(&path).unwrap();
        Migrations::new(MIGRATIONS[..alt].to_vec())
            .to_latest(&mut conn)
            .unwrap();
        assert_eq!(user_version(&conn), alt as i64);
        assert!(!table_exists(&conn, "meeting_plans"));
        conn.execute(
            "INSERT INTO meetings (id, title, status, source, created_at, updated_at)
             VALUES ('m1', 'Altbestand', 'ready', 'live', 1, 1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO calendar_sources (id, kind, label, created_at, updated_at)
             VALUES ('s1', 'ics', 'Kalender', 1, 1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO calendar_events (key, source_id, uid, title, starts_at, ends_at, description,
                fetched_at)
             VALUES ('s1:u1:5', 's1', 'u1', 'Alt', 5, 6, 'Text', 1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO calendar_event_attendees (event_key, email, name)
             VALUES ('s1:u1:5', 'anna@example.com', '')",
            [],
        )
        .unwrap();
    }
    let vorher: Vec<(&str, Vec<String>)> = {
        let conn = Connection::open(&path).unwrap();
        ["meetings", "calendar_sources", "calendar_event_attendees"]
            .iter()
            .map(|t| (*t, dump(&conn, t)))
            .collect()
    };
    let spalten_alt = {
        let conn = Connection::open(&path).unwrap();
        dump(&conn, "calendar_events")
    };

    let s = MeetingStore::open_at(&path).unwrap();
    let conn = s.get_connection().unwrap();
    assert_eq!(user_version(&conn), MIGRATIONS.len() as i64);
    for t in [
        "meeting_plans",
        "meeting_plan_links",
        "meeting_plan_consents",
        "meeting_plan_consent_log",
    ] {
        assert!(table_exists(&conn, t), "{t}");
        assert_eq!(dump(&conn, t), Vec::<String>::new(), "{t} startet leer");
    }
    for (t, zeilen) in &vorher {
        assert_eq!(&dump(&conn, t), zeilen, "{t} bleibt unveraendert");
    }
    // calendar_events: dieselben Werte, dazu die neue Spalte (NULL).
    let nach = dump(&conn, "calendar_events");
    assert_eq!(nach.len(), spalten_alt.len());
    assert_eq!(nach[0], format!("{}|Null", spalten_alt[0]));
    assert_eq!(
        conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_cal_events_uid'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
    drop(conn);

    // Zweiter Start: nichts mehr zu tun, nichts aendert sich.
    drop(s);
    let s2 = MeetingStore::open_at(&path).unwrap();
    let conn = s2.get_connection().unwrap();
    assert_eq!(user_version(&conn), MIGRATIONS.len() as i64);
    assert_eq!(dump(&conn, "calendar_events"), nach);
}

/// Der SQL-Text kommt aus dem Crate: die Tabellen entsprechen seinem Schema (Spalten je Tabelle).
#[test]
fn a_fresh_database_has_the_crate_schema() {
    let f = fix();
    let conn = f.store.get_connection().unwrap();
    let ref_conn = Connection::open_in_memory().unwrap();
    plan_store::migrieren(&ref_conn).unwrap();
    for t in [
        "meeting_plans",
        "meeting_plan_links",
        "meeting_plan_consents",
        "meeting_plan_consent_log",
    ] {
        let sql = |c: &Connection| -> String {
            c.query_row("SELECT sql FROM sqlite_master WHERE name = ?1", [t], |r| {
                r.get(0)
            })
            .unwrap()
        };
        assert_eq!(sql(&conn), sql(&ref_conn), "{t}");
    }
}

// ---------------------------------------------------------------------------
// Fremdschluessel
// ---------------------------------------------------------------------------

/// Das gebuendelte SQLite hat die Vorgabe `foreign_keys = ON` (`SQLITE_DEFAULT_FOREIGN_KEYS=1` in
/// libsqlite3-sys): auch eine Verbindung ohne eigenen PRAGMA hat sie. `open_connection` setzt sie
/// trotzdem ausdruecklich, damit die Zusage nicht an der SQLite-Fassung haengt. Fuer die
/// bestehenden Tabellen ist das keine Aenderung.
#[test]
fn foreign_keys_are_on_by_default_and_on_every_store_connection() {
    let plain = Connection::open_in_memory().unwrap();
    let default: i64 = plain
        .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
        .unwrap();
    assert_eq!(default, 1, "gebuendeltes SQLite: Vorgabe an");

    let f = fix();
    let conn = verbindung(&f.store).unwrap();
    let an: i64 = conn
        .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
        .unwrap();
    assert_eq!(an, 1);
    conn.pragma_update(None, "foreign_keys", false).unwrap();
    assert_eq!(
        fremdschluessel_pruefen(&conn).unwrap_err(),
        "foreign_keys_nicht_aktiv"
    );
}

/// Endgueltiges Loeschen einer Planung nimmt Verknuepfung, Einwilligungen und Verlauf mit
/// (`ON DELETE CASCADE`): Personendaten bleiben nicht liegen.
#[test]
fn deleting_a_plan_row_cascades_to_links_consents_and_log() {
    let f = fix();
    let (p, e) = uebergeben(&f.store);
    cache(
        &f.store,
        &[CalEvent {
            attendees: vec![person("anna@example.com")],
            ..termin("u1", NOW + D, Some(beschreibung(&e)))
        }],
    );
    lauf(&f.store);
    assert_eq!(personen(&f.store, &p.id).len(), 1);

    let conn = verbindung(&f.store).unwrap();
    let zaehlen = |t: &str| -> i64 {
        conn.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(zaehlen("meeting_plan_links"), 1);
    assert_eq!(zaehlen("meeting_plan_consents"), 1);
    assert_eq!(zaehlen("meeting_plan_consent_log"), 1);
    conn.execute("DELETE FROM meeting_plans WHERE id = ?1", [&p.id])
        .unwrap();
    assert_eq!(zaehlen("meeting_plan_links"), 0);
    assert_eq!(zaehlen("meeting_plan_consents"), 0);
    assert_eq!(zaehlen("meeting_plan_consent_log"), 0);
}

// ---------------------------------------------------------------------------
// Planung, Status, Einladung
// ---------------------------------------------------------------------------

#[test]
fn plans_can_be_created_changed_listed_and_deleted() {
    let f = fix();
    let p = plan_anlegen(&f.store, &eingabe(), NOW).unwrap();
    assert_eq!(p.status, PlanStatus::Entwurf);
    assert!(besprechungsplanung::store::gueltige_id(&p.id));

    let mut neu = eingabe();
    neu.title = "Geaendert".into();
    let q = plan_aendern(&f.store, &p.id, &neu, NOW + 1).unwrap();
    assert_eq!(q.title, "Geaendert");
    assert_eq!(plan_liste(&f.store).unwrap().len(), 1);

    let mut kaputt = eingabe();
    kaputt.title = "  ".into();
    assert_eq!(
        plan_anlegen(&f.store, &kaputt, NOW).unwrap_err(),
        "titel_leer"
    );
    assert_eq!(
        plan_aendern(&f.store, "gibt-es-nicht", &eingabe(), NOW).unwrap_err(),
        "plan_nicht_gefunden"
    );

    plan_loeschen(&f.store, &p.id, NOW + 2).unwrap();
    assert!(plan_laden(&f.store, &p.id).unwrap().is_none());
    assert!(plan_liste(&f.store).unwrap().is_empty());
    assert_eq!(
        plan_loeschen(&f.store, &p.id, NOW + 3).unwrap_err(),
        "plan_nicht_gefunden"
    );
}

#[test]
fn the_status_is_set_by_hand_only_where_the_calendar_does_not_decide() {
    let f = fix();
    let p = plan_anlegen(&f.store, &eingabe(), NOW).unwrap();
    for s in [
        PlanStatus::Verschoben,
        PlanStatus::Abgesagt,
        PlanStatus::Verknuepft,
    ] {
        assert_eq!(
            status_setzen(&f.store, &p.id, s, NOW).unwrap_err(),
            "status_nur_durch_abgleich"
        );
    }
    status_setzen(&f.store, &p.id, PlanStatus::Uebergeben, NOW).unwrap();
    assert_eq!(status(&f.store, &p.id), PlanStatus::Uebergeben);
    status_setzen(&f.store, &p.id, PlanStatus::Durchgefuehrt, NOW).unwrap();
    // Nach der Durchfuehrung nur vorwaerts.
    assert_eq!(
        status_setzen(&f.store, &p.id, PlanStatus::Uebergeben, NOW).unwrap_err(),
        "status_uebergang_ungueltig"
    );
    status_setzen(&f.store, &p.id, PlanStatus::Protokolliert, NOW).unwrap();
    assert_eq!(
        status_setzen(&f.store, &p.id, PlanStatus::Durchgefuehrt, NOW).unwrap_err(),
        "status_uebergang_ungueltig"
    );
    assert_eq!(
        status_setzen(&f.store, "gibt-es-nicht", PlanStatus::Entwurf, NOW).unwrap_err(),
        "plan_nicht_gefunden"
    );
}

/// Der Statuswechsel prueft im UPDATE, dass der Status noch der gelesene ist.
#[test]
fn a_status_change_checks_the_status_it_read() {
    let f = fix();
    let p = plan_anlegen(&f.store, &eingabe(), NOW).unwrap();
    let conn = verbindung(&f.store).unwrap();
    // Gelesen "uebergeben", tatsaechlich "entwurf": ein anderer hat es geaendert.
    assert_eq!(
        status_wechseln(
            &conn,
            &p.id,
            PlanStatus::Uebergeben,
            PlanStatus::Verknuepft,
            NOW
        )
        .unwrap_err(),
        "status_geaendert"
    );
    assert_eq!(status(&f.store, &p.id), PlanStatus::Entwurf);
    status_wechseln(
        &conn,
        &p.id,
        PlanStatus::Entwurf,
        PlanStatus::Uebergeben,
        NOW,
    )
    .unwrap();
    assert_eq!(status(&f.store, &p.id), PlanStatus::Uebergeben);
    // Ein abgeschlossener Status ist hier nie Ausgangspunkt.
    assert_eq!(
        status_wechseln(
            &conn,
            &p.id,
            PlanStatus::Durchgefuehrt,
            PlanStatus::Uebergeben,
            NOW
        )
        .unwrap_err(),
        "status_uebergang_ungueltig"
    );
}

#[test]
fn the_invitation_hands_the_plan_over_and_is_repeatable() {
    let f = fix();
    let p = plan_anlegen(&f.store, &eingabe(), NOW).unwrap();
    assert!(verknuepfung_laden(&f.store, &p.id).unwrap().is_none());
    let e = einladung_erzeugen(&f.store, &p.id, &Gestaltung::default(), NOW).unwrap();
    assert!(e.text.contains(&format!("lva-plan:{}", p.id)));
    assert_eq!(status(&f.store, &p.id), PlanStatus::Uebergeben);
    let l = link(&f.store, &p.id);
    assert_eq!(l.adapter, AdapterKind::IcsMarker);
    assert_eq!(l.body_hash.as_deref(), Some(e.block_hash.as_str()));
    assert!(!hat_termin(&l));

    // Wiederholt: dasselbe, und eine erkannte Verknuepfung bleibt.
    let e2 = einladung_erzeugen(&f.store, &p.id, &Gestaltung::default(), NOW + 1).unwrap();
    assert_eq!(e2, e);
    cache(&f.store, &[termin("u1", NOW + D, Some(beschreibung(&e)))]);
    lauf(&f.store);
    let gebunden = link(&f.store, &p.id);
    assert!(hat_termin(&gebunden));
    einladung_erzeugen(&f.store, &p.id, &Gestaltung::default(), NOW + 2).unwrap();
    assert_eq!(link(&f.store, &p.id), gebunden);
    assert_eq!(status(&f.store, &p.id), PlanStatus::Verknuepft);

    assert_eq!(
        einladung_erzeugen(&f.store, "gibt-es-nicht", &Gestaltung::default(), NOW).unwrap_err(),
        "plan_nicht_gefunden"
    );
    status_setzen(&f.store, &p.id, PlanStatus::Durchgefuehrt, NOW).unwrap();
    assert_eq!(
        einladung_erzeugen(&f.store, &p.id, &Gestaltung::default(), NOW).unwrap_err(),
        "plan_abgeschlossen"
    );
}

// ---------------------------------------------------------------------------
// Adapter C: Erstverknuepfung
// ---------------------------------------------------------------------------

#[test]
fn a_calendar_event_with_the_marker_is_linked_and_its_attendees_become_open_consents() {
    let f = fix();
    let (p, e) = uebergeben(&f.store);
    let mut t = termin("u1", NOW + 2 * D, Some(beschreibung(&e)));
    t.location = Some("Raum 2.14".into());
    t.attendees = vec![
        person("anna@example.com"),
        person("Bert@Example.org"),
        Attendee {
            email: None,
            name: Some("Chris Ohne Adresse".into()),
            organizer: false,
            is_self: false,
            partstat: None,
        },
    ];
    cache(&f.store, &[t.clone()]);

    let b = lauf(&f.store);
    assert_eq!((b.geprueft, b.geaendert), (1, 1));
    assert_eq!(arten(&b), [Ereignis::Verknuepft]);
    assert!(b.fehler.is_empty() && b.mehrdeutig.is_empty());

    let l = link(&f.store, &p.id);
    assert_eq!(l.remote_id.as_deref(), Some("u1"));
    assert_eq!(l.ical_uid.as_deref(), Some("u1"));
    assert_eq!(l.source_id.as_deref(), Some(SRC));
    assert_eq!(l.starts_at, Some(t.starts_at));
    assert_eq!(l.ends_at, Some(t.ends_at));
    assert_eq!(l.location.as_deref(), Some("Raum 2.14"));
    assert_eq!(l.instanz, None);
    assert_eq!(l.sync_state, SyncState::Ok);
    assert_eq!(status(&f.store, &p.id), PlanStatus::Verknuepft);
    // Nur Personen mit Adresse; ein Name allein ist keine Identitaet.
    assert_eq!(
        personen(&f.store, &p.id),
        [
            ("anna@example.com".to_string(), ConsentState::Offen),
            ("bert@example.org".to_string(), ConsentState::Offen)
        ]
    );

    // Ein zweiter Lauf aendert nichts und schreibt nichts.
    let vorher = plan_laden(&f.store, &p.id).unwrap().unwrap();
    let b2 = lauf(&f.store);
    assert_eq!((b2.geprueft, b2.geaendert), (1, 0));
    assert!(b2.ereignisse.is_empty());
    assert_eq!(plan_laden(&f.store, &p.id).unwrap().unwrap(), vorher);
    assert_eq!(link(&f.store, &p.id), l);
}

#[test]
fn without_the_marker_nothing_is_linked() {
    let f = fix();
    let (p, e) = uebergeben(&f.store);
    // Kein Block; Marke einer anderen Planung; Marke ausserhalb eines Blocks (nur die Zeile).
    cache(
        &f.store,
        &[
            termin("a", NOW + D, Some("Agenda folgt".into())),
            termin(
                "b",
                NOW + 2 * D,
                Some(beschreibung(&Einladung {
                    text: e.text.replace(&p.id, "ANDEREPLANUNG"),
                    ..e.clone()
                })),
            ),
            termin("c", NOW + 3 * D, Some(format!("lva-plan:{}", p.id))),
            termin("d", NOW + 4 * D, None),
        ],
    );
    let b = lauf(&f.store);
    assert_eq!((b.geprueft, b.geaendert, b.uebersprungen), (1, 0, 1));
    assert!(!hat_termin(&link(&f.store, &p.id)));
    assert_eq!(status(&f.store, &p.id), PlanStatus::Uebergeben);
}

#[test]
fn the_marker_is_read_from_html_descriptions_as_plain_text() {
    let f = fix();
    let (p, e) = uebergeben(&f.store);
    let html: String = e
        .text
        .lines()
        .map(|z| {
            format!(
                "<p>{}</p>",
                z.replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;")
            )
        })
        .collect();
    assert!(html.contains("<p>"), "Test-Aufbau");
    cache(
        &f.store,
        &[termin(
            "u1",
            NOW + D,
            Some(format!("<html><body>{html}</body></html>")),
        )],
    );
    assert_eq!(lauf(&f.store).geaendert, 1);
    assert_eq!(status(&f.store, &p.id), PlanStatus::Verknuepft);
}

#[test]
fn only_html_looking_descriptions_are_converted() {
    // Gewoehnlicher Text mit < und > bleibt, wie er ist.
    let t = "Budget < 5 Mio und > 2 Mio\nlva-plan:ABC";
    assert_eq!(klartext(t), t);
    assert_eq!(
        klartext("<div>Zeile 1</div><div>lva-plan:ABC</div>"),
        "Zeile 1\nlva-plan:ABC"
    );
    // Zeichenreferenzen nur im HTML-Zweig: Dezimal, hexadezimal und benannt.
    assert_eq!(klartext("<p>lva&#45;plan&#58;ABC</p>"), "lva-plan:ABC");
    assert_eq!(klartext("<p>lva&#x2d;plan&#x3A;ABC</p>"), "lva-plan:ABC");
    assert_eq!(klartext("<p>lva&hyphen;plan&colon;ABC</p>"), "lva-plan:ABC");
    assert_eq!(klartext("<p>x&#99999999;y</p>"), "x&#99999999;y");
    assert_eq!(klartext("lva&#58;ABC"), "lva&#58;ABC");
}

#[test]
fn an_ambiguous_marker_links_nothing_until_the_user_chooses() {
    let f = fix();
    let (p, e) = uebergeben(&f.store);
    let text = beschreibung(&e);
    let a = termin("serie-a", NOW + D, Some(text.clone()));
    let b = termin("serie-b", NOW + 2 * D, Some(text.clone()));
    cache(&f.store, &[a.clone(), b.clone()]);

    let bericht = lauf(&f.store);
    assert_eq!(bericht.mehrdeutig, std::slice::from_ref(&p.id));
    assert_eq!(bericht.geaendert, 0);
    assert!(!hat_termin(&link(&f.store, &p.id)));
    assert_eq!(status(&f.store, &p.id), PlanStatus::Uebergeben);

    // Auswahl: nur ein Termin mit DIESER Marke, der keiner anderen Planung gehoert.
    assert_eq!(
        termin_waehlen(&f.store, &p.id, "gibt-es-nicht", NOW).unwrap_err(),
        "termin_nicht_gefunden"
    );
    let ohne = termin("ohne", NOW + 3 * D, Some("kein Block".into()));
    cache(&f.store, &[a.clone(), b.clone(), ohne.clone()]);
    assert_eq!(
        termin_waehlen(&f.store, &p.id, &ohne.key, NOW).unwrap_err(),
        "marke_fehlt"
    );
    let ereignisse = termin_waehlen(&f.store, &p.id, &b.key, NOW).unwrap();
    assert_eq!(ereignisse, [Ereignis::Verknuepft]);
    assert_eq!(link(&f.store, &p.id).remote_id.as_deref(), Some("serie-b"));
    assert_eq!(status(&f.store, &p.id), PlanStatus::Verknuepft);

    // Danach bleibt es bei dieser Wahl, auch wenn der andere Termin weiter die Marke traegt.
    let b2 = lauf(&f.store);
    assert!(b2.ereignisse.is_empty() && b2.mehrdeutig.is_empty());
    assert_eq!(link(&f.store, &p.id).remote_id.as_deref(), Some("serie-b"));

    // Ein Termin, den schon eine andere Planung hat, ist nicht waehlbar.
    let q = plan_anlegen(&f.store, &eingabe(), NOW).unwrap();
    let eq = einladung_erzeugen(&f.store, &q.id, &Gestaltung::default(), NOW).unwrap();
    cache(
        &f.store,
        &[
            a.clone(),
            termin("serie-b", NOW + 2 * D, Some(beschreibung(&eq))),
        ],
    );
    assert_eq!(
        termin_waehlen(&f.store, &q.id, &b.key, NOW).unwrap_err(),
        "termin_belegt"
    );
    // ... und die Erstverknuepfung ueber die Marke nimmt ihn auch nicht weg.
    lauf(&f.store);
    assert!(!hat_termin(&link(&f.store, &q.id)));
}

// ---------------------------------------------------------------------------
// Adapter C: Verschiebung, Absage, Marke weg, Termin weg
// ---------------------------------------------------------------------------

#[test]
fn a_moved_event_updates_the_plan_until_the_move_is_confirmed() {
    let f = fix();
    let (p, t) = verknuepft(&f, "u1");
    let (alt, neu) = (t.starts_at, t.starts_at + D);
    cache(&f.store, &[termin("u1", neu, t.description.clone())]);

    let b = lauf(&f.store);
    assert_eq!(
        arten(&b),
        [Ereignis::Verschoben {
            alt_beginn: Some(alt),
            neu_beginn: neu
        }]
    );
    let l = link(&f.store, &p.id);
    assert_eq!(l.starts_at, Some(neu));
    assert!(l.verschiebung_offen);
    assert_eq!(l.sync_state, SyncState::Verschoben);
    assert_eq!(status(&f.store, &p.id), PlanStatus::Verschoben);

    // Noch unbestaetigt: ein weiterer Lauf meldet nichts Neues.
    assert!(lauf(&f.store).ereignisse.is_empty());
    assert_eq!(status(&f.store, &p.id), PlanStatus::Verschoben);

    let l = verschiebung_bestaetigen(&f.store, &p.id, NOW).unwrap();
    assert!(!l.verschiebung_offen);
    assert_eq!(l.sync_state, SyncState::Ok);
    assert_eq!(status(&f.store, &p.id), PlanStatus::Verknuepft);
    assert!(lauf(&f.store).ereignisse.is_empty());
    assert_eq!(status(&f.store, &p.id), PlanStatus::Verknuepft);
}

#[test]
fn a_cancelled_event_marks_the_plan_cancelled_and_a_restore_is_recognised() {
    let f = fix();
    let (p, t) = verknuepft(&f, "u1");
    cache(
        &f.store,
        &[CalEvent {
            cancelled: true,
            ..t.clone()
        }],
    );
    assert_eq!(arten(&lauf(&f.store)), [Ereignis::Abgesagt]);
    assert_eq!(status(&f.store, &p.id), PlanStatus::Abgesagt);
    assert!(link(&f.store, &p.id).abgesagt);

    cache(&f.store, &[t]);
    assert_eq!(arten(&lauf(&f.store)), [Ereignis::Wiederhergestellt]);
    assert_eq!(status(&f.store, &p.id), PlanStatus::Verknuepft);
}

#[test]
fn a_removed_marker_orphans_the_link_and_a_returning_marker_relinks_it() {
    let f = fix();
    let (p, t) = verknuepft(&f, "u1");
    // Marke weg; zugleich kommt eine neue Teilnehmerin. Fuer einen verwaisten Termin entsteht
    // keine Einwilligung.
    cache(
        &f.store,
        &[CalEvent {
            description: Some("Text ohne Block".into()),
            attendees: vec![person("dora@example.com")],
            ..t.clone()
        }],
    );
    assert_eq!(arten(&lauf(&f.store)), [Ereignis::Verwaist]);
    assert_eq!(link(&f.store, &p.id).sync_state, SyncState::Verwaist);
    assert!(personen(&f.store, &p.id).is_empty());

    // Marke zurueck: wieder verknuepft, jetzt mit der Einwilligung.
    cache(
        &f.store,
        &[CalEvent {
            attendees: vec![person("dora@example.com")],
            ..t
        }],
    );
    assert_eq!(arten(&lauf(&f.store)), [Ereignis::Wiederverknuepft]);
    assert_eq!(link(&f.store, &p.id).sync_state, SyncState::Ok);
    assert_eq!(
        personen(&f.store, &p.id),
        [("dora@example.com".to_string(), ConsentState::Offen)]
    );
}

#[test]
fn a_missing_event_is_orphaned_only_where_the_cache_would_show_it() {
    let f = fix();
    // Plan 1: Beginn im Fenster.
    let (p1, t1) = verknuepft(&f, "u1");
    // Plan 2: Beginn weit in der Zukunft, ausserhalb des Abruffensters (+-30 Tage).
    let (p2, e2) = uebergeben(&f.store);
    let weit = termin("u2", NOW + 60 * D, Some(beschreibung(&e2)));
    cache(&f.store, &[t1, weit.clone()]);
    assert_eq!(lauf(&f.store).geaendert, 1);
    assert_eq!(link(&f.store, &p2.id).starts_at, Some(weit.starts_at));

    // Der Cache zeigt beide nicht mehr.
    cache(&f.store, &[]);
    let b = lauf(&f.store);
    assert_eq!(arten(&b), [Ereignis::Verwaist]);
    assert_eq!(b.ereignisse[0].plan_id, p1.id);
    assert_eq!(link(&f.store, &p1.id).sync_state, SyncState::Verwaist);
    assert_eq!(b.uebersprungen, 1, "Plan 2: keine Aussage");
    assert_eq!(link(&f.store, &p2.id).sync_state, SyncState::Ok);
    assert_eq!(status(&f.store, &p2.id), PlanStatus::Verknuepft);
}

#[test]
fn a_disabled_or_removed_source_says_nothing_about_the_event() {
    let f = fix();
    let (p, t) = verknuepft(&f, "u1");
    f.store
        .calendar_source_set_enabled(SRC, false, NOW)
        .unwrap();
    let b = lauf(&f.store);
    assert_eq!((b.geprueft, b.uebersprungen), (1, 1));
    assert_eq!(link(&f.store, &p.id).sync_state, SyncState::Ok);

    f.store.calendar_source_set_enabled(SRC, true, NOW).unwrap();
    let b = lauf(&f.store);
    assert!(b.ereignisse.is_empty(), "wieder sichtbar: unveraendert");
    assert_eq!(link(&f.store, &p.id).starts_at, Some(t.starts_at));

    f.store.calendar_source_remove(SRC, NOW).unwrap();
    let b = lauf(&f.store);
    assert_eq!(b.uebersprungen, 1);
    assert_eq!(link(&f.store, &p.id).sync_state, SyncState::Ok);
}

#[test]
fn a_finished_plan_is_not_changed_by_the_calendar() {
    let f = fix();
    let (p, t) = verknuepft(&f, "u1");
    status_setzen(&f.store, &p.id, PlanStatus::Durchgefuehrt, NOW).unwrap();
    cache(
        &f.store,
        &[CalEvent {
            cancelled: true,
            ..t
        }],
    );
    let b = lauf(&f.store);
    assert_eq!(b.geprueft, 0);
    assert_eq!(status(&f.store, &p.id), PlanStatus::Durchgefuehrt);
    assert!(!link(&f.store, &p.id).abgesagt);
}

// ---------------------------------------------------------------------------
// Adapter C: Instanzen
// ---------------------------------------------------------------------------

const I1: i64 = NOW + D;
const I2: i64 = NOW + 8 * D;
const I3: i64 = NOW + 15 * D;

fn serie(text: &str, instanzen: &[i64]) -> Vec<CalEvent> {
    instanzen
        .iter()
        .map(|i| instanz("serie", *i, *i, Some(text.to_string())))
        .collect()
}

/// Eine Planung an Instanz 2 einer Serie gebunden (Auswahl bei mehrdeutiger Marke).
fn an_instanz2(f: &Fix) -> (Plan, String) {
    let (p, e) = uebergeben(&f.store);
    let text = beschreibung(&e);
    cache(&f.store, &serie(&text, &[I1, I2, I3]));
    assert_eq!(lauf(&f.store).mehrdeutig, std::slice::from_ref(&p.id));
    termin_waehlen(&f.store, &p.id, &event_key(SRC, "serie", I2), NOW).unwrap();
    let l = link(&f.store, &p.id);
    assert_eq!((l.instanz, l.starts_at), (Some(I2), Some(I2)));
    (p, text)
}

#[test]
fn a_deleted_instance_in_a_running_series_is_orphaned_and_never_replaced_by_another() {
    let f = fix();
    let (p, text) = an_instanz2(&f);
    // Instanz 2 fehlt im Cache, die anderen sind da: Fremdinstanz melden (verworfen, einmal) und
    // Abwesenheit pruefen (verwaist) sind getrennte Schritte; die Bindung bleibt Instanz 2.
    cache(&f.store, &serie(&text, &[I1, I3]));
    let b = lauf(&f.store);
    assert_eq!(
        arten(&b),
        [
            Ereignis::AndererTermin {
                erwartet: Some(I2),
                gesehen: Some(I1)
            },
            Ereignis::Verwaist
        ]
    );
    let l = link(&f.store, &p.id);
    assert_eq!(
        (l.instanz, l.starts_at),
        (Some(I2), Some(I2)),
        "Bindung bleibt, keine andere Instanz springt ein"
    );
    assert!(l.fremd_beobachtet);
    assert_eq!(l.sync_state, SyncState::Verwaist);
    assert!(lauf(&f.store).ereignisse.is_empty(), "nur einmal gemeldet");

    // Auch ohne jede andere Instanz im Cache: verwaist (kein Treffer, nichts zu melden).
    cache(&f.store, &[]);
    assert!(lauf(&f.store).ereignisse.is_empty(), "schon verwaist");
    assert_eq!(link(&f.store, &p.id).sync_state, SyncState::Verwaist);

    // Die richtige Instanz ist wieder da: der Merker faellt, die Verknuepfung lebt wieder.
    cache(&f.store, &serie(&text, &[I1, I2, I3]));
    assert_eq!(arten(&lauf(&f.store)), [Ereignis::Wiederverknuepft]);
    let l = link(&f.store, &p.id);
    assert!(!l.fremd_beobachtet);
    assert_eq!(l.sync_state, SyncState::Ok);
}

#[test]
fn a_deleted_instance_without_other_instances_is_orphaned() {
    let f = fix();
    let (p, text) = an_instanz2(&f);
    // Nur Instanz 1 und 3 fallen weg, eine Instanz einer ANDEREN Serie bleibt im Cache.
    let andere = instanz("andere-serie", I2, I2, Some(text));
    cache(&f.store, &[andere]);
    assert_eq!(arten(&lauf(&f.store)), [Ereignis::Verwaist]);
    assert_eq!(link(&f.store, &p.id).sync_state, SyncState::Verwaist);
    assert_eq!(link(&f.store, &p.id).instanz, Some(I2));
}

#[test]
fn a_moved_instance_is_found_by_its_original_start() {
    let f = fix();
    let (p, text) = an_instanz2(&f);
    let verschoben = I2 + 3 * H;
    let mut events = serie(&text, &[I1, I3]);
    events.push(instanz("serie", verschoben, I2, Some(text)));
    cache(&f.store, &events);
    let b = lauf(&f.store);
    assert_eq!(
        arten(&b),
        [Ereignis::Verschoben {
            alt_beginn: Some(I2),
            neu_beginn: verschoben
        }]
    );
    let l = link(&f.store, &p.id);
    assert_eq!((l.instanz, l.starts_at), (Some(I2), Some(verschoben)));
    assert_eq!(status(&f.store, &p.id), PlanStatus::Verschoben);
}

#[test]
fn a_single_event_is_not_silently_replaced_by_a_series_instance() {
    let f = fix();
    let (p, t) = verknuepft(&f, "u1");
    cache(
        &f.store,
        &[instanz(
            "u1",
            t.starts_at,
            t.starts_at,
            t.description.clone(),
        )],
    );
    // Der Einzeltermin (UID, ohne Instanz) ist weg; die Serie mit gleicher UID ersetzt ihn nie.
    assert_eq!(
        arten(&lauf(&f.store)),
        [
            Ereignis::AndererTermin {
                erwartet: None,
                gesehen: Some(t.starts_at)
            },
            Ereignis::Verwaist
        ]
    );
    assert_eq!(link(&f.store, &p.id).instanz, None);
}

#[test]
fn releasing_the_identity_of_a_series_instance_needs_a_new_choice() {
    let f = fix();
    let (p, _) = an_instanz2(&f);
    assert_eq!(
        identitaet_loesen(&f.store, "gibt-es-nicht", NOW).unwrap_err(),
        "plan_nicht_gefunden"
    );
    let l = identitaet_loesen(&f.store, &p.id, NOW).unwrap();
    assert!(!hat_termin(&l));
    assert_eq!(l.source_id, None);
    assert_eq!(l.adapter, AdapterKind::IcsMarker);
    assert_eq!(status(&f.store, &p.id), PlanStatus::Uebergeben);

    // Wieder mehrdeutig (Serie): erst die Auswahl bindet neu, jetzt an Instanz 3.
    assert_eq!(lauf(&f.store).mehrdeutig, std::slice::from_ref(&p.id));
    termin_waehlen(&f.store, &p.id, &event_key(SRC, "serie", I3), NOW).unwrap();
    assert_eq!(link(&f.store, &p.id).instanz, Some(I3));
    assert_eq!(status(&f.store, &p.id), PlanStatus::Verknuepft);

    // Direkt auf eine andere Instanz: die Auswahl loest die alte Bindung selbst.
    termin_waehlen(&f.store, &p.id, &event_key(SRC, "serie", I1), NOW).unwrap();
    assert_eq!(link(&f.store, &p.id).instanz, Some(I1));
    assert_eq!(status(&f.store, &p.id), PlanStatus::Verknuepft);
}

#[test]
fn releasing_the_identity_of_a_single_event_relinks_it_through_the_marker() {
    let f = fix();
    let (p, t) = verknuepft(&f, "einzeln");
    identitaet_loesen(&f.store, &p.id, NOW).unwrap();
    assert_eq!(status(&f.store, &p.id), PlanStatus::Uebergeben);
    let b = lauf(&f.store);
    assert_eq!(arten(&b), [Ereignis::Verknuepft]);
    assert_eq!(link(&f.store, &p.id).starts_at, Some(t.starts_at));
    assert_eq!(status(&f.store, &p.id), PlanStatus::Verknuepft);
}

// ---------------------------------------------------------------------------
// Transaktion
// ---------------------------------------------------------------------------

/// Scheitert das Speichern einer Planung mitten im Abgleich (hier: Einwilligung), rollt ALLES
/// dieser Planung zurueck: Verknuepfung, Planstatus, Einwilligungen und Verlauf. Die anderen
/// Planungen werden trotzdem abgeglichen.
#[test]
fn a_failing_save_rolls_back_the_whole_plan_and_leaves_the_others_alone() {
    let f = fix();
    let (p1, e1) = uebergeben(&f.store);
    let (p2, e2) = uebergeben(&f.store);
    cache(
        &f.store,
        &[
            CalEvent {
                attendees: vec![person("anna@example.com")],
                ..termin("u1", NOW + D, Some(beschreibung(&e1)))
            },
            termin("u2", NOW + 2 * D, Some(beschreibung(&e2))),
        ],
    );
    {
        let conn = verbindung(&f.store).unwrap();
        conn.execute_batch(
            "CREATE TRIGGER p3_boom BEFORE INSERT ON meeting_plan_consents
             BEGIN SELECT RAISE(ABORT, 'boom'); END;",
        )
        .unwrap();
    }
    let b = lauf(&f.store);
    assert_eq!(b.geprueft, 2);
    assert_eq!(b.fehler.len(), 1);
    assert_eq!(b.fehler[0].plan_id, p1.id);
    assert!(b.fehler[0].code.contains("boom"), "{}", b.fehler[0].code);

    // Plan 1: nichts davon steht in der Datenbank.
    assert!(!hat_termin(&link(&f.store, &p1.id)));
    assert_eq!(status(&f.store, &p1.id), PlanStatus::Uebergeben);
    assert!(personen(&f.store, &p1.id).is_empty());
    assert!(einwilligungs_verlauf(&f.store, &p1.id).unwrap().is_empty());
    // Plan 2 ist verknuepft.
    assert_eq!(status(&f.store, &p2.id), PlanStatus::Verknuepft);
    assert_eq!(b.geaendert, 1);

    // Ohne den Fehler holt der naechste Lauf es nach.
    {
        let conn = verbindung(&f.store).unwrap();
        conn.execute_batch("DROP TRIGGER p3_boom;").unwrap();
    }
    let b = lauf(&f.store);
    assert!(b.fehler.is_empty());
    assert_eq!(status(&f.store, &p1.id), PlanStatus::Verknuepft);
    assert_eq!(personen(&f.store, &p1.id).len(), 1);
}

/// Aendert eine andere Verbindung den Status, nachdem der Abgleich ihn gelesen hat, schreibt der
/// Abgleich nicht darueber: `anwenden` mit einem veralteten Plan scheitert an der Pruefung im UPDATE
/// und rollt zurueck.
#[test]
fn applying_a_stale_status_fails_and_changes_nothing() {
    let f = fix();
    let (p, t) = verknuepft(&f, "u1");
    let stale = plan_laden(&f.store, &p.id).unwrap().unwrap();
    // Andere Verbindung: Absage von Hand ist nicht erlaubt; stattdessen Status zurueck auf uebergeben.
    {
        let conn = verbindung(&f.store).unwrap();
        status_wechseln(
            &conn,
            &p.id,
            PlanStatus::Verknuepft,
            PlanStatus::Uebergeben,
            NOW + 1,
        )
        .unwrap();
    }
    let l = link(&f.store, &p.id);
    let mut conn = verbindung(&f.store).unwrap();
    let tx = schreib_tx(&mut conn).unwrap();
    let neu = adapter_c_test_termin(&t, true);
    let err = adapter_c::anwenden(&tx, &stale, &l, Some(&neu), NOW + 2)
        .err()
        .expect("veralteter Status");
    assert_eq!(err, "status_geaendert");
    drop(tx);
    assert_eq!(status(&f.store, &p.id), PlanStatus::Uebergeben);
    assert!(
        !link(&f.store, &p.id).abgesagt,
        "die Verknuepfung ist nicht halb geschrieben"
    );
}

fn adapter_c_test_termin(t: &CalEvent, abgesagt: bool) -> adapter_c::Termin {
    adapter_c::Termin {
        key: t.key.clone(),
        source_id: t.source_id.clone(),
        uid: t.uid.clone(),
        starts_at: t.starts_at,
        ends_at: t.ends_at,
        cancelled: abgesagt,
        location: None,
        join_url: None,
        text: t.description.clone().unwrap_or_default(),
        instance_start: t.instance_start,
        teilnehmende: vec![],
    }
}

// ---------------------------------------------------------------------------
// Kalender-Cache: Instanz
// ---------------------------------------------------------------------------

#[test]
fn the_instance_is_stored_in_the_calendar_cache() {
    let f = fix();
    cache(
        &f.store,
        &[
            instanz("serie", NOW + 3 * H, NOW, None),
            termin("einzeln", NOW + D, None),
        ],
    );
    let events = f.store.calendar_events_between(0, i64::MAX, true).unwrap();
    let von = |uid: &str| events.iter().find(|e| e.uid == uid).unwrap().instance_start;
    assert_eq!(von("serie"), Some(NOW));
    assert_eq!(von("einzeln"), None);
    let e = f
        .store
        .calendar_event(&event_key(SRC, "serie", NOW + 3 * H))
        .unwrap()
        .unwrap();
    assert_eq!(e.instance_start, Some(NOW));
}

// ---------------------------------------------------------------------------
// Einwilligungen und Startmodus
// ---------------------------------------------------------------------------

#[test]
fn consents_need_proof_and_keep_a_history() {
    let f = fix();
    let p = plan_anlegen(&f.store, &eingabe(), NOW).unwrap();
    let zustimmung = |person: &str, nachweis: bool| Consent {
        plan_id: p.id.clone(),
        person: person.into(),
        state: ConsentState::Zugestimmt,
        channel: nachweis.then_some(ConsentChannel::Einladung),
        recorded_at: nachweis.then_some(NOW),
    };
    assert_eq!(
        einwilligung_setzen(&f.store, &zustimmung("anna@example.com", false), NOW).unwrap_err(),
        "einwilligung_nachweis_fehlt"
    );
    assert_eq!(
        einwilligung_setzen(&f.store, &zustimmung("Anzeigename", true), NOW).unwrap_err(),
        "person_ohne_identitaet"
    );
    einwilligung_setzen(&f.store, &zustimmung("Anna@Example.com", true), NOW).unwrap();
    // Widerruf: neuer Eintrag, der Verlauf bleibt.
    einwilligung_setzen(
        &f.store,
        &Consent {
            state: ConsentState::Abgelehnt,
            ..zustimmung("anna@example.com", true)
        },
        NOW + 5,
    )
    .unwrap();
    assert_eq!(
        personen(&f.store, &p.id),
        [("anna@example.com".to_string(), ConsentState::Abgelehnt)]
    );
    let verlauf = einwilligungs_verlauf(&f.store, &p.id).unwrap();
    assert_eq!(verlauf.len(), 2);
    assert_eq!(verlauf[0].einwilligung.state, ConsentState::Zugestimmt);
    assert_eq!(verlauf[1].festgehalten_am, NOW + 5);
}

#[test]
fn the_start_mode_follows_the_consents_of_this_plan() {
    let f = fix();
    let p = plan_anlegen(&f.store, &eingabe(), NOW).unwrap();
    let anwesend = vec!["anna@example.com".to_string()];
    assert!(matches!(
        start_modus(&f.store, &p.id, &anwesend).unwrap(),
        StartModus::NurNotizen { ref offen, .. } if offen == &["anna@example.com".to_string()]
    ));
    einwilligung_setzen(
        &f.store,
        &Consent {
            plan_id: p.id.clone(),
            person: "anna@example.com".into(),
            state: ConsentState::Zugestimmt,
            channel: Some(ConsentChannel::MuendlichBeiStart),
            recorded_at: Some(NOW),
        },
        NOW,
    )
    .unwrap();
    assert_eq!(
        start_modus(&f.store, &p.id, &anwesend).unwrap(),
        StartModus::MitTranskription
    );
    assert_eq!(
        start_modus(&f.store, "gibt-es-nicht", &anwesend).unwrap_err(),
        "plan_nicht_gefunden"
    );
}

// ---------------------------------------------------------------------------
// Marke in kodiertem HTML (Vorauswahl nach der Normalisierung)
// ---------------------------------------------------------------------------

#[test]
fn a_marker_with_html_entities_is_found_after_normalising_the_description() {
    let f = fix();
    let (p, e) = uebergeben(&f.store);
    let html: String = e
        .text
        .lines()
        .map(|z| {
            // Der Doppelpunkt und der Bindestrich der Marke kommen kodiert an: `lva&#45;plan&#58;ID`.
            format!(
                "<p>{}</p>",
                z.replace(':', "&#58;").replace("lva-plan", "lva&#45;plan")
            )
        })
        .collect();
    assert!(
        !html.contains("lva-plan"),
        "Test-Aufbau: roh steht keine Marke im Text"
    );
    assert!(html.contains("&#58;"), "Test-Aufbau");
    cache(
        &f.store,
        &[termin(
            "u1",
            NOW + D,
            Some(format!("<html><body>{html}</body></html>")),
        )],
    );
    assert_eq!(lauf(&f.store).geaendert, 1);
    assert_eq!(status(&f.store, &p.id), PlanStatus::Verknuepft);

    // Nur der Doppelpunkt kodiert (Rohtext traegt noch `lva-plan`): ebenso.
    let f = fix();
    let (p, e) = uebergeben(&f.store);
    let html: String = e
        .text
        .lines()
        .map(|z| format!("<p>{}</p>", z.replace(':', "&#58;")))
        .collect();
    cache(
        &f.store,
        &[termin("u2", NOW + D, Some(format!("<div>{html}</div>")))],
    );
    assert_eq!(lauf(&f.store).geaendert, 1);
    assert_eq!(status(&f.store, &p.id), PlanStatus::Verknuepft);
}

// ---------------------------------------------------------------------------
// Einwilligung gilt je Termin und Person
// ---------------------------------------------------------------------------

fn zustimmen(f: &Fix, plan_id: &str, email: &str) {
    einwilligung_setzen(
        &f.store,
        &Consent {
            plan_id: plan_id.into(),
            person: email.into(),
            state: ConsentState::Zugestimmt,
            channel: Some(ConsentChannel::Einladung),
            recorded_at: Some(NOW),
        },
        NOW,
    )
    .unwrap();
}

/// Eine Planung an Termin `uid` mit zwei Teilnehmenden (Einwilligungen `offen`).
fn mit_teilnehmenden(f: &Fix, uid: &str) -> (Plan, CalEvent) {
    let (p, e) = uebergeben(&f.store);
    let mut t = termin(uid, NOW + 2 * D, Some(beschreibung(&e)));
    t.attendees = vec![person("anna@example.com"), person("bert@example.org")];
    cache(&f.store, std::slice::from_ref(&t));
    assert_eq!(lauf(&f.store).geaendert, 1);
    assert_eq!(personen(&f.store, &p.id).len(), 2);
    (p, t)
}

#[test]
fn a_consent_for_one_event_does_not_carry_over_when_the_identity_is_released() {
    let f = fix();
    let (p, _) = mit_teilnehmenden(&f, "termin-a");
    zustimmen(&f, &p.id, "anna@example.com");
    zustimmen(&f, &p.id, "bert@example.org");
    let anwesend = vec![
        "anna@example.com".to_string(),
        "bert@example.org".to_string(),
    ];
    assert_eq!(
        start_modus(&f.store, &p.id, &anwesend).unwrap(),
        StartModus::MitTranskription
    );
    let verlauf_vorher = einwilligungs_verlauf(&f.store, &p.id).unwrap().len();

    identitaet_loesen(&f.store, &p.id, NOW + 10).unwrap();

    // Alle offen, ohne Nachweis; je Person eine Verlaufszeile, die alten Nachweise bleiben im Log.
    let aktuell = einwilligungen(&f.store, &p.id).unwrap();
    assert_eq!(aktuell.len(), 2);
    assert!(aktuell
        .iter()
        .all(|c| c.state == ConsentState::Offen && c.channel.is_none() && c.recorded_at.is_none()));
    let verlauf = einwilligungs_verlauf(&f.store, &p.id).unwrap();
    assert_eq!(verlauf.len(), verlauf_vorher + 2);
    assert!(verlauf
        .iter()
        .any(|v| v.einwilligung.state == ConsentState::Zugestimmt
            && v.einwilligung.recorded_at == Some(NOW)));
    assert_eq!(
        verlauf
            .iter()
            .filter(|v| v.festgehalten_am == NOW + 10 && v.einwilligung.state == ConsentState::Offen)
            .count(),
        2
    );
    assert!(matches!(
        start_modus(&f.store, &p.id, &anwesend).unwrap(),
        StartModus::NurNotizen { .. }
    ));
}

#[test]
fn a_consent_for_event_a_does_not_hold_after_choosing_event_b() {
    let f = fix();
    let (p, a) = mit_teilnehmenden(&f, "termin-a");
    zustimmen(&f, &p.id, "anna@example.com");
    zustimmen(&f, &p.id, "bert@example.org");
    let anwesend = vec![
        "anna@example.com".to_string(),
        "bert@example.org".to_string(),
    ];

    // Termin B traegt dieselbe Marke (Einladung weitergeleitet): die Nutzerin waehlt ihn.
    let mut b = termin("termin-b", NOW + 5 * D, a.description.clone());
    b.attendees = vec![person("anna@example.com"), person("bert@example.org")];
    cache(&f.store, &[a.clone(), b.clone()]);
    termin_waehlen(&f.store, &p.id, &b.key, NOW + 20).unwrap();
    assert_eq!(link(&f.store, &p.id).remote_id.as_deref(), Some("termin-b"));
    assert!(personen(&f.store, &p.id)
        .iter()
        .all(|(_, s)| *s == ConsentState::Offen));
    assert!(matches!(
        start_modus(&f.store, &p.id, &anwesend).unwrap(),
        StartModus::NurNotizen { .. }
    ));
    // Der Nachweis fuer Termin A bleibt im Verlauf.
    assert!(einwilligungs_verlauf(&f.store, &p.id)
        .unwrap()
        .iter()
        .any(|v| v.einwilligung.state == ConsentState::Zugestimmt));

    // Fuer Termin B neu zugestimmt; dieselbe Wahl noch einmal entwertet das nicht.
    zustimmen(&f, &p.id, "anna@example.com");
    termin_waehlen(&f.store, &p.id, &b.key, NOW + 30).unwrap();
    assert!(personen(&f.store, &p.id)
        .contains(&("anna@example.com".to_string(), ConsentState::Zugestimmt)));
}

#[test]
fn a_consent_for_one_series_instance_does_not_hold_for_another() {
    let f = fix();
    let (p, text) = an_instanz2(&f);
    let mut i3 = instanz("serie", I3, I3, Some(text));
    i3.attendees = vec![person("anna@example.com")];
    zustimmen(&f, &p.id, "anna@example.com");
    cache(&f.store, &[i3.clone()]);
    termin_waehlen(&f.store, &p.id, &i3.key, NOW + 5).unwrap();
    assert_eq!(link(&f.store, &p.id).instanz, Some(I3));
    assert!(personen(&f.store, &p.id)
        .iter()
        .all(|(_, s)| *s == ConsentState::Offen));
}

// ---------------------------------------------------------------------------
// Einwilligungs-Tor am Start der Besprechung
// ---------------------------------------------------------------------------

fn tor(f: &Fix, event: &CalEvent) -> Result<(), String> {
    start_tor(&f.store, Some(event), None)
}

#[test]
fn without_a_plan_the_start_is_unchanged() {
    let f = fix();
    let frei = termin("ohne-planung", NOW + D, None);
    assert_eq!(start_tor(&f.store, Some(&frei), None), Ok(()));
    assert_eq!(start_tor(&f.store, None, None), Ok(()));
    // Eine Besprechung ohne Terminverknuepfung als Ziel: ebenfalls unveraendert.
    let m = f.store.create_empty_meeting("Leer", None).unwrap();
    assert_eq!(start_tor(&f.store, None, Some(&m.id)), Ok(()));
}

#[test]
fn open_or_refused_consents_block_the_start() {
    let f = fix();
    let (p, t) = mit_teilnehmenden(&f, "u1");
    // Offen (noch niemand gefragt).
    assert_eq!(tor(&f, &t), Err("nur_notizen: offen".to_string()));
    // Eine Person stimmt zu, die andere lehnt ab: die Ablehnung sperrt.
    zustimmen(&f, &p.id, "anna@example.com");
    einwilligung_setzen(
        &f.store,
        &Consent {
            plan_id: p.id.clone(),
            person: "bert@example.org".into(),
            state: ConsentState::Abgelehnt,
            channel: Some(ConsentChannel::Einladung),
            recorded_at: Some(NOW),
        },
        NOW,
    )
    .unwrap();
    assert_eq!(tor(&f, &t), Err("nur_notizen: abgelehnt".to_string()));
}

#[test]
fn a_revocation_after_a_positive_query_blocks_at_the_start() {
    let f = fix();
    let (p, t) = mit_teilnehmenden(&f, "u1");
    zustimmen(&f, &p.id, "anna@example.com");
    zustimmen(&f, &p.id, "bert@example.org");
    let anwesend = vec![
        "anna@example.com".to_string(),
        "bert@example.org".to_string(),
    ];
    // Die Abfrage sagt "mit Transkription" ...
    assert_eq!(
        start_modus(&f.store, &p.id, &anwesend).unwrap(),
        StartModus::MitTranskription
    );
    // ... bis Bert widerruft; der Start liest den aktuellen Stand und sperrt.
    einwilligung_setzen(
        &f.store,
        &Consent {
            plan_id: p.id.clone(),
            person: "bert@example.org".into(),
            state: ConsentState::Abgelehnt,
            channel: Some(ConsentChannel::MuendlichBeiStart),
            recorded_at: Some(NOW + 1),
        },
        NOW + 1,
    )
    .unwrap();
    assert_eq!(tor(&f, &t), Err("nur_notizen: abgelehnt".to_string()));
}

#[test]
fn an_unknown_person_blocks_the_start() {
    let f = fix();
    let (p, mut t) = mit_teilnehmenden(&f, "u1");
    zustimmen(&f, &p.id, "anna@example.com");
    zustimmen(&f, &p.id, "bert@example.org");
    assert_eq!(
        tor(&f, &t),
        Ok(()),
        "Aufbau: beide bekannten Personen stimmen zu"
    );
    // Eine Teilnehmerin nur mit Namen (keine Adresse): kann nicht zugestimmt haben. Das Tor liest
    // den Termin aus dem Cache, also kommt sie dort an.
    t.attendees.push(Attendee {
        email: None,
        name: Some("Chris Ohne Adresse".into()),
        organizer: false,
        is_self: false,
        partstat: None,
    });
    cache(&f.store, std::slice::from_ref(&t));
    assert_eq!(tor(&f, &t), Err("nur_notizen: offen".to_string()));
    // Auch eine Planung ohne erfasste Anwesende erlaubt keine Transkription.
    t.attendees.clear();
    cache(&f.store, std::slice::from_ref(&t));
    assert_eq!(tor(&f, &t), Err("nur_notizen: offen".to_string()));
}

#[test]
fn a_stale_snapshot_cannot_hide_a_person_added_to_the_event_since() {
    let f = fix();
    let (p, alt) = mit_teilnehmenden(&f, "u1");
    zustimmen(&f, &p.id, "anna@example.com");
    zustimmen(&f, &p.id, "bert@example.org");
    // Der Aufrufer behaelt den alten Schnappschuss (nur zustimmende Personen) ...
    assert_eq!(tor(&f, &alt), Ok(()));
    // ... der Kalenderabruf ergaenzt danach eine unbekannte Person im Cache.
    let mut neu = alt.clone();
    neu.attendees.push(Attendee {
        email: None,
        name: Some("Dora Ohne Adresse".into()),
        organizer: false,
        is_self: false,
        partstat: None,
    });
    cache(&f.store, std::slice::from_ref(&neu));
    // Mit dem ALTEN Schnappschuss als Schluessel: gesperrt; ebenso mit einer neuen Person mit
    // Adresse, die noch nicht zugestimmt hat.
    assert_eq!(tor(&f, &alt), Err("nur_notizen: offen".to_string()));
    let mut mit_adresse = alt.clone();
    mit_adresse.attendees.push(person("eva@example.com"));
    cache(&f.store, std::slice::from_ref(&mit_adresse));
    assert_eq!(tor(&f, &alt), Err("nur_notizen: offen".to_string()));
    // Fehlt der Termin im Cache ganz: gesperrt (keine Anwesenden), solange eine Planung dazugehoert.
    cache(&f.store, &[]);
    assert_eq!(tor(&f, &alt), Err("nur_notizen: offen".to_string()));
    // Ein Termin ohne Planung ist davon nicht betroffen.
    let frei = termin("ohne-planung", NOW + D, None);
    assert_eq!(tor(&f, &frei), Ok(()));
}

#[test]
fn all_consents_with_proof_start_with_transcription() {
    let f = fix();
    let (p, t) = mit_teilnehmenden(&f, "u1");
    zustimmen(&f, &p.id, "anna@example.com");
    zustimmen(&f, &p.id, "bert@example.org");
    assert_eq!(tor(&f, &t), Ok(()));
    // Eine geplante Transkription ist Voraussetzung.
    let mut eing = eingabe();
    eing.transcription_planned = false;
    plan_aendern(&f.store, &p.id, &eing, NOW + 1).unwrap();
    assert_eq!(tor(&f, &t), Err("nur_notizen: nicht_geplant".to_string()));
}

#[test]
fn the_gate_finds_the_plan_through_the_meeting_link_of_the_target_entry() {
    let f = fix();
    let (p, t) = mit_teilnehmenden(&f, "u1");
    let m = f.store.create_empty_meeting("Ziel", None).unwrap();
    let im_cache = f.store.calendar_event(&t.key).unwrap().unwrap();
    f.store
        .link_meeting_event(&m.id, &im_cache, "prompt", NOW)
        .unwrap();
    // Ohne Termin im Aufruf: der Zieleintrag fuehrt ueber `meeting_calendar_links` zur Planung.
    assert_eq!(
        start_tor(&f.store, None, Some(&m.id)),
        Err("nur_notizen: offen".to_string())
    );
    zustimmen(&f, &p.id, "anna@example.com");
    zustimmen(&f, &p.id, "bert@example.org");
    assert_eq!(start_tor(&f.store, None, Some(&m.id)), Ok(()));

    // Der Termin ist aus dem Cache gefallen: nur noch die UID ist bekannt, Anwesende fehlen: sperrt.
    cache(&f.store, &[]);
    assert_eq!(
        start_tor(&f.store, None, Some(&m.id)),
        Err("nur_notizen: offen".to_string())
    );
}

#[test]
fn the_gate_is_per_series_instance() {
    let f = fix();
    let (p, text) = an_instanz2(&f);
    let mut i1 = instanz("serie", I1, I1, Some(text.clone()));
    let mut i2 = instanz("serie", I2, I2, Some(text));
    i1.attendees = vec![person("anna@example.com")];
    i2.attendees = vec![person("anna@example.com")];
    // Das Tor liest die Teilnehmenden aus dem Cache.
    cache(&f.store, &[i1.clone(), i2.clone()]);
    // Die Planung gehoert zu Instanz 2; Instanz 1 hat keine Planung und startet wie bisher.
    assert_eq!(tor(&f, &i1), Ok(()));
    assert_eq!(tor(&f, &i2), Err("nur_notizen: offen".to_string()));
    zustimmen(&f, &p.id, "anna@example.com");
    assert_eq!(tor(&f, &i2), Ok(()));
}

// ---------------------------------------------------------------------------
// Tor und wirksamer Beginn sind atomar (Sperre), alle Einstiege laufen durchs Tor
// ---------------------------------------------------------------------------

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

/// Eine Planung mit Zustimmung beider Personen; Termin im Cache.
fn alle_zugestimmt(f: &Fix) -> (Plan, CalEvent) {
    let (p, t) = mit_teilnehmenden(f, "u1");
    zustimmen(f, &p.id, "anna@example.com");
    zustimmen(f, &p.id, "bert@example.org");
    (p, t)
}

fn widerruf(plan_id: &str, jetzt: i64) -> Consent {
    Consent {
        plan_id: plan_id.into(),
        person: "bert@example.org".into(),
        state: ConsentState::Abgelehnt,
        channel: Some(ConsentChannel::MuendlichBeiStart),
        recorded_at: Some(jetzt),
    }
}

#[test]
fn a_refused_gate_never_runs_the_start() {
    let f = fix();
    let (p, t) = mit_teilnehmenden(&f, "u1");
    let gestartet = AtomicBool::new(false);
    let r = mit_tor(&f.store, Some(&t), None, |_| {
        gestartet.store(true, Ordering::SeqCst);
        Ok(())
    });
    assert_eq!(r, Err("nur_notizen: offen".to_string()));
    assert!(
        !gestartet.load(Ordering::SeqCst),
        "weder Aufnahme noch Transkription"
    );
    zustimmen(&f, &p.id, "anna@example.com");
    zustimmen(&f, &p.id, "bert@example.org");
    assert_eq!(mit_tor(&f.store, Some(&t), None, |_| Ok(7)), Ok(7));
}

/// Schreibt `schreiber` waehrend eines laufenden Starts und prueft die Sperrordnung ohne Zeitraten:
///
/// 1. Der Start besteht das Tor und bleibt IM wirksamen Beginn stehen (Sperre gehalten).
/// 2. Der Schreiber laeuft in einem eigenen Thread; ein Haken in `tor_sperre()` meldet, dass er den
///    Sperrversuch WIRKLICH erreicht hat (ein Schreiber ohne Sperre meldet nie: der Test scheitert
///    dann am Warten, nicht an einer Schaetzung).
/// 3. Erst danach darf der Start enden. Weil `tor_sperre()` ein `Mutex` ist, kann der Schreiber nur
///    nach dem Start fertig werden: das Protokoll muss das zeigen.
fn schreiber_wartet_auf_start(
    f: &Fix,
    event: &CalEvent,
    schreiber: impl FnOnce(&MeetingStore) + Send,
) {
    let log: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let (im_start_tx, im_start_rx) = mpsc::channel::<()>();
    let (weiter_tx, weiter_rx) = mpsc::channel::<()>();
    let (versucht_tx, versucht_rx) = mpsc::channel::<()>();

    std::thread::scope(|s| {
        let (store, protokoll) = (&f.store, &log);
        let start = s.spawn(move || {
            mit_tor(store, Some(event), None, |_| {
                protokoll.lock().unwrap().push("tor_bestanden");
                im_start_tx.send(()).unwrap();
                weiter_rx.recv().unwrap();
                protokoll.lock().unwrap().push("start_wirksam");
                Ok(())
            })
        });
        im_start_rx.recv().unwrap();

        let schreibender = s.spawn(move || {
            VERSUCH.with(|v| {
                *v.borrow_mut() = Some(Box::new(move || {
                    let _ = versucht_tx.send(());
                }))
            });
            schreiber(store);
            protokoll.lock().unwrap().push("schreiber_fertig");
        });
        // Der Schreiber hat die Sperre erreicht (und haengt dort, solange der Start sie haelt).
        versucht_rx.recv().unwrap();
        assert!(
            !log.lock().unwrap().contains(&"schreiber_fertig"),
            "der Schreiber darf waehrend des Starts nicht fertig sein"
        );

        weiter_tx.send(()).unwrap();
        assert_eq!(start.join().unwrap(), Ok(()));
        schreibender.join().unwrap();
    });

    assert_eq!(
        *log.lock().unwrap(),
        ["tor_bestanden", "start_wirksam", "schreiber_fertig"]
    );
}

/// Der Widerruf kommt NACH dem erfolgreichen Tor und VOR dem wirksamen Beginn: er kann nicht
/// dazwischen gespeichert werden, der laufende Start ist legitim, der naechste sperrt.
#[test]
fn a_revocation_between_the_gate_and_the_effective_start_waits_until_after_the_start() {
    let f = fix();
    let (p, t) = alle_zugestimmt(&f);
    schreiber_wartet_auf_start(&f, &t, |store| {
        einwilligung_setzen(store, &widerruf(&p.id, NOW + 1), NOW + 1).unwrap();
    });
    // Der Widerruf gilt fuer den NAECHSTEN Start.
    let gestartet = AtomicBool::new(false);
    let r = mit_tor(&f.store, Some(&t), None, |_| {
        gestartet.store(true, Ordering::SeqCst);
        Ok(())
    });
    assert_eq!(r, Err("nur_notizen: abgelehnt".to_string()));
    assert!(!gestartet.load(Ordering::SeqCst));
}

#[test]
fn changing_the_plan_waits_for_a_running_start() {
    let f = fix();
    let (p, t) = alle_zugestimmt(&f);
    schreiber_wartet_auf_start(&f, &t, |store| {
        plan_aendern(store, &p.id, &eingabe(), NOW + 2).unwrap();
    });
}

#[test]
fn releasing_the_identity_waits_for_a_running_start() {
    let f = fix();
    let (p, t) = alle_zugestimmt(&f);
    schreiber_wartet_auf_start(&f, &t, |store| {
        identitaet_loesen(store, &p.id, NOW + 3).unwrap();
    });
}

#[test]
fn choosing_another_event_waits_for_a_running_start() {
    let f = fix();
    let (p, t) = alle_zugestimmt(&f);
    schreiber_wartet_auf_start(&f, &t, |store| {
        // Egal, ob die Wahl gelingt: sie nimmt die Sperre, bevor sie etwas prueft oder schreibt.
        let _ = termin_waehlen(store, &p.id, &t.key, NOW + 4);
    });
}

#[test]
fn the_calendar_reconciliation_waits_for_a_running_start() {
    let f = fix();
    let (_p, t) = alle_zugestimmt(&f);
    schreiber_wartet_auf_start(&f, &t, |store| {
        abgleich_lauf(store, NOW).unwrap();
    });
}

/// Der ECHTE Schreiber des Kalender-Caches (ICS-Abruf), nicht ein Nachbau mit eigener Sperre.
#[test]
fn the_real_calendar_cache_writer_waits_for_a_running_start() {
    let f = fix();
    let (_p, t) = alle_zugestimmt(&f);
    schreiber_wartet_auf_start(&f, &t, |store| {
        crate::managers::calendar::service::apply_body(
            store,
            SRC,
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nEND:VCALENDAR\r\n".to_string(),
            None,
            None,
            NOW,
            "UTC",
        )
        .unwrap();
    });
}

// ---------------------------------------------------------------------------
// Sperrordnung: unter der Tor-Sperre kein Warten auf Threads, kein Modell
// ---------------------------------------------------------------------------

fn paniktext(f: impl FnOnce() + std::panic::UnwindSafe) -> String {
    let err = std::panic::catch_unwind(f).expect_err("es muss ein Verstoss gemeldet werden");
    err.downcast_ref::<String>()
        .cloned()
        .or_else(|| err.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default()
}

#[test]
fn the_lock_order_check_fires_for_a_join_or_a_model_call_under_the_gate_lock() {
    assert!(!unter_tor_sperre());
    ohne_tor_sperre("Modellaufruf"); // ohne Sperre: still
    {
        let _sperre = tor_sperre();
        assert!(unter_tor_sperre());
        let text = paniktext(|| ohne_tor_sperre("join des Enddurchlaufs"));
        assert!(text.contains("Sperrordnung verletzt"), "{text}");
        assert!(text.contains("join"), "{text}");
    }
    assert!(!unter_tor_sperre(), "die Merkung faellt mit der Sperre");
    ohne_tor_sperre("Modellaufruf");

    // Ein Modellaufruf unter der Sperre meldet sich ebenso (hier ueber den echten Weg).
    let f = fix();
    let id = f.store.create_empty_meeting("x", None).unwrap().id;
    let store = &f.store;
    let text = paniktext(std::panic::AssertUnwindSafe(|| {
        let _sperre = tor_sperre();
        let _ = modell_lauf(store, &id, |_frei| Ok(()));
    }));
    assert!(text.contains("Modellaufruf unter der Tor-Sperre"), "{text}");
    // Die Panik hat die Sperre freigegeben (Drop beim Abwickeln): der Thread ist wieder frei.
    assert!(!unter_tor_sperre());
}

#[test]
fn the_gate_lock_is_not_reentrant_and_says_so() {
    let text = paniktext(|| {
        let _a = tor_sperre();
        let _b = tor_sperre();
    });
    assert!(text.contains("zweiten Mal"), "{text}");
    assert!(!unter_tor_sperre());
}

// ---------------------------------------------------------------------------
// modell_lauf: Tor vor und nach dem Modellaufruf, nie darin
// ---------------------------------------------------------------------------

#[test]
fn a_model_run_checks_the_gate_before_and_after_and_never_holds_the_lock_inside() {
    let f = fix();
    let (p, id) = aufnahme_mit_planung(&f);
    zustimmen(&f, &p.id, "anna@example.com");
    zustimmen(&f, &p.id, "bert@example.org");
    let _arbeit = Modellarbeit::beginnen(&id);

    // Erlaubt: der Aufruf laeuft, und die Sperre ist darin FREI (ein Widerruf kann also
    // waehrend des Modells gespeichert werden, ohne auf es zu warten).
    let r = modell_lauf(&f.store, &id, |_frei| {
        assert!(
            !unter_tor_sperre(),
            "das Modell laeuft nie unter der Sperre"
        );
        Ok(5)
    });
    assert_eq!(r, Ok(5));

    // Widerruf WAEHREND des Aufrufs: der Schreiber kommt durch (kein Deadlock), das Ergebnis wird
    // verworfen.
    let verworfen = modell_lauf(&f.store, &id, |_frei| {
        einwilligung_setzen(&f.store, &widerruf(&p.id, NOW + 1), NOW + 1).unwrap();
        Ok("ergebnis")
    });
    assert_eq!(verworfen, Err("nur_notizen: abgelehnt".to_string()));

    // Danach ruft niemand mehr das Modell.
    let aufgerufen = AtomicBool::new(false);
    let r = modell_lauf(&f.store, &id, |_frei| {
        aufgerufen.store(true, Ordering::SeqCst);
        Ok(())
    });
    assert_eq!(r, Err("nur_notizen: abgelehnt".to_string()));
    assert!(!aufgerufen.load(Ordering::SeqCst), "kein Modellaufruf");

    // Fehler des Aufrufs selbst gehen unveraendert durch; ohne Planung ist alles frei.
    let frei = f.store.create_empty_meeting("Frei", None).unwrap();
    let _arbeit_frei = Modellarbeit::beginnen(&frei.id);
    assert_eq!(
        modell_lauf::<()>(&f.store, &frei.id, |_frei| Err("kaputt".into())),
        Err("kaputt".to_string())
    );
    assert_eq!(modell_lauf(&f.store, &frei.id, |_frei| Ok(1)), Ok(1));
}

// ---------------------------------------------------------------------------
// lva#544, Fixrunde 5: die Durchsetzungspunkte (Modell, Schreiben, Zuordnung)
// ---------------------------------------------------------------------------

/// Die Nachpruefung laeuft IMMER: auch wenn der Modellaufruf mit einem Fehler oder einer Panik
/// endet. Ein Widerruf waehrend eines gescheiterten Aufrufs wird damit zur Ablehnung (der
/// Aufrufer wiederholt nicht und schreibt keine Luecke); ohne Widerruf gehen Fehler und Panik
/// unveraendert durch.
#[test]
fn the_check_after_the_model_call_also_runs_after_an_error_and_after_a_panic() {
    let f = fix();
    let (p, id) = aufnahme_mit_planung(&f);
    zustimmen(&f, &p.id, "anna@example.com");
    zustimmen(&f, &p.id, "bert@example.org");
    let _arbeit = Modellarbeit::beginnen(&id);

    // Ohne Widerruf: der Fehler des Aufrufs geht durch, eine Panik ebenso.
    assert_eq!(
        modell_lauf::<()>(&f.store, &id, |_frei| Err("kaputt".into())),
        Err("kaputt".to_string())
    );
    let store = &f.store;
    let text = paniktext(std::panic::AssertUnwindSafe(|| {
        let _ = modell_lauf::<()>(store, &id, |_frei| panic!("engine exploded"));
    }));
    assert!(text.contains("engine exploded"), "{text}");
    assert!(!unter_tor_sperre());

    // Widerruf im Aufruf, der dann mit einem FEHLER endet: Ablehnung statt Fehler.
    let r = modell_lauf::<()>(&f.store, &id, |_frei| {
        einwilligung_setzen(&f.store, &widerruf(&p.id, NOW + 1), NOW + 1).unwrap();
        Err("kaputt".into())
    });
    assert_eq!(r, Err("nur_notizen: abgelehnt".to_string()));

    // Widerruf im Aufruf, der dann mit einer PANIK endet: Ablehnung, keine Panik.
    zustimmen(&f, &p.id, "bert@example.org");
    let r = modell_lauf::<()>(&f.store, &id, |_frei| {
        einwilligung_setzen(&f.store, &widerruf(&p.id, NOW + 2), NOW + 2).unwrap();
        panic!("engine exploded");
    });
    assert_eq!(r, Err("nur_notizen: abgelehnt".to_string()));
    assert!(!unter_tor_sperre());
    assert!(ist_ablehnung(&r.unwrap_err()));
}

/// Eine Freigabe aus dem Tor gilt fuer GENAU EINE Inferenz; nur `modell_lauf` erzeugt sie. Der
/// benannte Ausweg (Ton ohne Besprechung) ist beliebig oft gueltig.
#[test]
fn a_release_from_the_gate_is_good_for_exactly_one_inference() {
    let f = fix();
    let id = f.store.create_empty_meeting("x", None).unwrap().id;
    let _arbeit = Modellarbeit::beginnen(&id);
    let r = modell_lauf(&f.store, &id, |frei| {
        assert_eq!(frei.einloesen(), Ok(()));
        assert_eq!(frei.einloesen(), Err(FREIGABE_VERBRAUCHT.to_string()));
        assert_eq!(frei.einloesen(), Err(FREIGABE_VERBRAUCHT.to_string()));
        Ok(())
    });
    assert_eq!(r, Ok(()));
    // Jeder `modell_lauf` gibt eine neue.
    assert_eq!(modell_lauf(&f.store, &id, |frei| frei.einloesen()), Ok(()));
    let frei = Freigabe::ohne_besprechung(OhneBesprechung::Aufwaermen);
    assert_eq!(frei.einloesen(), Ok(()));
    assert_eq!(frei.einloesen(), Ok(()));
}

/// Ohne laufende Modellarbeit DIESES Threads fuer DIESE Besprechung gibt es keinen Modellaufruf.
/// Damit kann kein Pfad ein Modell rufen, dessen Schreiben der Speicher nicht prueft.
#[test]
fn a_model_run_needs_model_work_of_this_thread_for_this_meeting() {
    let f = fix();
    let a = f.store.create_empty_meeting("a", None).unwrap().id;
    let b = f.store.create_empty_meeting("b", None).unwrap().id;
    let aufrufe = std::sync::atomic::AtomicUsize::new(0);
    let lauf = |id: &str| {
        modell_lauf(&f.store, id, |_frei| {
            aufrufe.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    };
    let ohne = Err("nur_notizen: ohne_modellarbeit".to_string());
    assert_eq!(lauf(&a), ohne);
    {
        let _arbeit_b = Modellarbeit::beginnen(&b);
        assert_eq!(
            lauf(&a),
            ohne,
            "Modellarbeit fuer eine ANDERE Besprechung zaehlt nicht"
        );
        assert_eq!(lauf(&b), Ok(()));
        {
            let _innen = Modellarbeit::beginnen(&a);
            assert!(in_modellarbeit(&a) && in_modellarbeit(&b));
            assert_eq!(lauf(&a), Ok(()));
        }
        assert!(!in_modellarbeit(&a) && in_modellarbeit(&b));
        // Ein anderer Thread erbt den Abschnitt nicht.
        let (store, a2, b2) = (&f.store, a.clone(), b.clone());
        std::thread::scope(|s| {
            s.spawn(move || {
                assert!(!in_modellarbeit(&b2));
                assert_eq!(
                    modell_lauf(store, &a2, |_frei| Ok(())),
                    Err("nur_notizen: ohne_modellarbeit".to_string())
                );
            });
        });
    }
    assert!(!in_modellarbeit(&b));
    assert_eq!(lauf(&b), ohne);
    assert_eq!(aufrufe.load(Ordering::SeqCst), 2);
}

fn bindungs_zeilen(f: &Fix, meeting_id: &str) -> Vec<(String, String)> {
    let conn = f.store.get_connection().unwrap();
    let mut st = conn
        .prepare(
            "SELECT plan_id, attendees_json FROM meeting_plan_bindings
             WHERE meeting_id = ?1 ORDER BY plan_id",
        )
        .unwrap();
    let rows = st
        .query_map([meeting_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    rows.map(|r| r.unwrap()).collect()
}

/// Eine WEITERE verknuepfte Planung mit eigenem Termin; die schon gecachten Termine bleiben.
fn weitere_planung(f: &Fix, uid: &str) -> (Plan, CalEvent) {
    let (p, e) = uebergeben(&f.store);
    let mut t = termin(uid, NOW + 5 * D, Some(beschreibung(&e)));
    t.attendees = vec![person("anna@example.com"), person("bert@example.org")];
    let mut alle = f.store.calendar_events_between(0, i64::MAX, false).unwrap();
    alle.push(t.clone());
    cache(&f.store, &alle);
    assert_eq!(lauf(&f.store).geaendert, 1);
    let im_cache = f.store.calendar_event(&t.key).unwrap().unwrap();
    (p, im_cache)
}

/// Zuordnung: das bestandene Tor BINDET die gepruefte Planung an die Besprechung. Die Bindung
/// ueberlebt, dass die Verknuepfung mit dem Termin ersetzt wird (`link_meeting_event` ist ein
/// `INSERT OR REPLACE`): ein spaeterer Widerruf sperrt weiter. Ohne bestandenes Tor entsteht
/// keine Bindung.
#[test]
fn a_passed_gate_binds_the_plan_and_the_binding_survives_a_replaced_link() {
    let f = fix();
    let (p, id) = aufnahme_mit_planung(&f);
    // Offen: das Tor lehnt ab und bindet nichts.
    assert_eq!(
        tor_pruefen_besprechung(&f.store, &id),
        Err("nur_notizen: offen".to_string())
    );
    assert!(
        bindungs_zeilen(&f, &id).is_empty(),
        "abgelehnt: keine Bindung"
    );
    zustimmen(&f, &p.id, "anna@example.com");
    zustimmen(&f, &p.id, "bert@example.org");
    assert_eq!(tor_pruefen_besprechung(&f.store, &id), Ok(()));
    let zeilen = bindungs_zeilen(&f, &id);
    assert_eq!(zeilen.len(), 1);
    assert_eq!(zeilen[0].0, p.id);
    assert_eq!(zeilen[0].1, r#"["anna@example.com","bert@example.org"]"#);
    // Zweite Pruefung: dieselbe Bindung, keine zweite Zeile.
    assert_eq!(tor_pruefen_besprechung(&f.store, &id), Ok(()));
    assert_eq!(bindungs_zeilen(&f, &id), zeilen);

    // Die Verknuepfung wird ERSETZT (anderer Termin ohne Planung): die laufende Quelle faellt weg.
    let anderer = fremder_termin(&f, "ohne-planung");
    f.store
        .link_meeting_event(&id, &anderer, "prompt", NOW + 1)
        .unwrap();
    assert_eq!(
        start_tor(&f.store, None, Some(&id)),
        Ok(()),
        "noch zugestimmt"
    );
    einwilligung_setzen(&f.store, &widerruf(&p.id, NOW + 2), NOW + 2).unwrap();
    assert_eq!(
        tor_pruefen_besprechung(&f.store, &id),
        Err("nur_notizen: abgelehnt".to_string()),
        "die Bindung haelt die Planung an der Besprechung"
    );
    let _arbeit = Modellarbeit::beginnen(&id);
    let aufrufe = std::sync::atomic::AtomicUsize::new(0);
    let r = modell_lauf(&f.store, &id, |_frei| {
        aufrufe.fetch_add(1, Ordering::SeqCst);
        Ok(())
    });
    assert_eq!(r, Err("nur_notizen: abgelehnt".to_string()));
    assert_eq!(aufrufe.load(Ordering::SeqCst), 0);
}

/// Gegenprobe zur Bindung: OHNE sie (die Besprechung wurde nie unter der Planung geprueft)
/// gaelte nach dem Ersetzen der Verknuepfung nur noch der neue Termin. Genau diese Luecke
/// schliesst die Bindung beim Start.
#[test]
fn without_a_binding_a_replaced_link_would_lose_the_plan() {
    let f = fix();
    let (p, id) = aufnahme_mit_planung(&f);
    zustimmen(&f, &p.id, "anna@example.com");
    zustimmen(&f, &p.id, "bert@example.org");
    // Nur die unverriegelte Momentaufnahme: sie bindet nichts.
    assert_eq!(start_tor(&f.store, None, Some(&id)), Ok(()));
    assert!(bindungs_zeilen(&f, &id).is_empty());
    let anderer = fremder_termin(&f, "ohne-planung-2");
    f.store
        .link_meeting_event(&id, &anderer, "prompt", NOW + 1)
        .unwrap();
    einwilligung_setzen(&f.store, &widerruf(&p.id, NOW + 2), NOW + 2).unwrap();
    assert_eq!(tor_pruefen_besprechung(&f.store, &id), Ok(()));
}

/// Start mit ZWEI Quellen (uebergebener Termin mit Planung A, Zieleintrag verknuepft mit Planung
/// B): beide werden gebunden. `bindung_verwerfen` nimmt nach einem gescheiterten Start nur, was
/// dieser Start neu gebunden hat.
#[test]
fn a_start_binds_every_source_and_a_failed_start_drops_only_its_own_bindings() {
    let f = fix();
    let (b, id) = aufnahme_mit_planung(&f);
    let (a, termin_a) = weitere_planung(&f, "termin-a");
    for plan in [&a, &b] {
        zustimmen(&f, &plan.id, "anna@example.com");
        zustimmen(&f, &plan.id, "bert@example.org");
    }
    // B ist schon gebunden (frueher bestandene Pruefung).
    assert_eq!(tor_pruefen_besprechung(&f.store, &id), Ok(()));
    assert_eq!(bindungs_zeilen(&f, &id).len(), 1);

    let gebunden = mit_tor(&f.store, Some(&termin_a), Some(&id), |tor| {
        tor.binden(&f.store, &id)
    })
    .unwrap();
    let plaene: Vec<String> = bindungs_zeilen(&f, &id).into_iter().map(|z| z.0).collect();
    let mut erwartet = vec![a.id.clone(), b.id.clone()];
    erwartet.sort();
    assert_eq!(plaene, erwartet, "beide Planungen gebunden");

    // Gescheiterter Start: nur A (neu) faellt weg, B (aelter) bleibt.
    bindung_verwerfen(&f.store, gebunden);
    let plaene: Vec<String> = bindungs_zeilen(&f, &id).into_iter().map(|z| z.0).collect();
    assert_eq!(plaene, vec![b.id.clone()]);
}

/// Start in eine NEUE Besprechung aus einem Termin: die Bindung entsteht fuer die neue Zeile
/// unter der Sperre des Tors, bevor irgendeine Verknuepfung mit dem Termin existiert.
#[test]
fn a_start_into_a_new_meeting_binds_the_plan_of_the_event() {
    let f = fix();
    let (p, t) = mit_teilnehmenden(&f, "neu");
    zustimmen(&f, &p.id, "anna@example.com");
    zustimmen(&f, &p.id, "bert@example.org");
    let t = f.store.calendar_event(&t.key).unwrap().unwrap();
    let (id, gebunden) = mit_tor(&f.store, Some(&t), None, |tor| {
        assert!(unter_tor_sperre());
        let m = f
            .store
            .create_empty_meeting("neu", None)
            .map_err(|e| e.to_string())?;
        let g = tor.binden(&f.store, &m.id)?;
        Ok((m.id, g))
    })
    .unwrap();
    assert_eq!(gebunden.meeting_id(), id);
    assert_eq!(bindungs_zeilen(&f, &id).len(), 1);
    assert!(f.store.meeting_calendar_link(&id).unwrap().is_none());
    // Der wirksame Beginn prueft erneut: nach einem Widerruf wird nie geschaltet.
    let geschaltet = AtomicBool::new(false);
    assert_eq!(
        gebunden.wirksam(&f.store, || geschaltet.store(true, Ordering::SeqCst)),
        Ok(())
    );
    assert!(geschaltet.swap(false, Ordering::SeqCst));
    einwilligung_setzen(&f.store, &widerruf(&p.id, NOW + 1), NOW + 1).unwrap();
    assert_eq!(
        gebunden.wirksam(&f.store, || geschaltet.store(true, Ordering::SeqCst)),
        Err("nur_notizen: abgelehnt".to_string())
    );
    assert!(!geschaltet.load(Ordering::SeqCst));
    assert_eq!(
        tor_pruefen_besprechung(&f.store, &id),
        Err("nur_notizen: abgelehnt".to_string())
    );
}

fn start_termin_zeilen(f: &Fix, meeting_id: &str) -> Vec<(String, String)> {
    let conn = f.store.get_connection().unwrap();
    let mut st = conn
        .prepare(
            "SELECT event_key, uid FROM meeting_start_events
             WHERE meeting_id = ?1 ORDER BY event_key",
        )
        .unwrap();
    let rows = st
        .query_map([meeting_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    rows.map(|r| r.unwrap()).collect()
}

fn sperrstand_vor_bindung(f: &Fix, id: &str) -> i64 {
    f.store
        .get_connection()
        .unwrap()
        .query_row(
            "SELECT COALESCE(MAX(block_generation), 0)
             FROM meeting_recording_blocks WHERE meeting_id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap()
}

testhilfe::aufnahme_test! {
    capture_remembers_a_block_when_a_plan_joins_the_start_event_between_packets;

    #[derive(Debug, PartialEq)]
    enum Luecke {
        Keine,
        ZustimmungFehlt,
        Widerruf,
        TranskriptionAus,
        UnbekannterBeitritt,
        AdresseEntfernt,
    }
    use Luecke::*;

    for (kalenderlink, luecke) in [false, true].into_iter().flat_map(|link| {
        [
            Keine,
            ZustimmungFehlt,
            Widerruf,
            TranskriptionAus,
            UnbekannterBeitritt,
            AdresseEntfernt,
        ]
        .map(|fall| (link, fall))
    }) {
        let f = fix();
        let mut t = termin("nachtrag", NOW + 2 * D, None);
        t.attendees = vec![person("bert@example.org")];
        cache(&f.store, std::slice::from_ref(&t));
        let id = f.store.create_empty_meeting("Ziel", None).unwrap().id;
        if kalenderlink {
            // start_into übergibt nur die Ziel-ID, keinen Starttermin.
            f.store.link_meeting_event(&id, &t, "prompt", NOW).unwrap();
            mit_tor_besprechung(&f.store, &id, |tor| tor.binden(&f.store, &id)).unwrap();
            assert!(start_termin_zeilen(&f, &id).is_empty());
        } else {
            mit_tor(&f.store, Some(&t), None, |tor| tor.binden(&f.store, &id)).unwrap();
        }
        let store = MeetingStore::open_at(f.store.db_path()).unwrap();
        let mut erlaubt = aufnahme_tor(store, id.clone()).unwrap();
        assert!(erlaubt());
        let stand = sperrstand_vor_bindung(&f, &id);

        let (p, e) = uebergeben(&f.store);
        if luecke != ZustimmungFehlt {
            zustimmen(&f, &p.id, "bert@example.org");
        }
        t.description = Some(beschreibung(&e));
        cache(&f.store, std::slice::from_ref(&t));
        assert_eq!(lauf(&f.store).geaendert, 1);
        assert_eq!(
            sperrstand_vor_bindung(&f, &id) > stand,
            luecke == ZustimmungFehlt
        );
        if luecke == UnbekannterBeitritt {
            // Für den kurzen Beitritt gibt es weder Toraufruf noch Einwilligungseintrag.
            let mut mit_gast = t.clone();
            mit_gast.attendees.push(Attendee {
                email: None,
                name: Some("Chris Ohne Adresse".into()),
                organizer: false,
                is_self: false,
                partstat: None,
            });
            cache(&f.store, &[mit_gast]);
        }
        if luecke == AdresseEntfernt {
            let db = f.store.get_connection().unwrap();
            assert_eq!(
                db.execute(
                    "UPDATE calendar_event_attendees SET email = '' WHERE event_key = ?1",
                    [&t.key],
                )
                .unwrap(),
                1
            );
        }
        if matches!(luecke, Keine | UnbekannterBeitritt | AdresseEntfernt) {
            cache(&f.store, &[t]);
            assert_eq!(sperrstand_vor_bindung(&f, &id) > stand, luecke != Keine);
        }
        if luecke == Widerruf {
            einwilligung_setzen(&f.store, &widerruf(&p.id, NOW), NOW).unwrap();
        }
        if luecke == TranskriptionAus {
            let mut input = eingabe();
            input.transcription_planned = false;
            plan_aendern(&f.store, &p.id, &input, NOW).unwrap();
            plan_aendern(&f.store, &p.id, &eingabe(), NOW).unwrap();
        }
        if matches!(luecke, ZustimmungFehlt | Widerruf) {
            zustimmen(&f, &p.id, "bert@example.org");
        }
        assert!(bindungs_zeilen(&f, &id).is_empty());
        // Die erste Prüfung bindet die inzwischen freigegebene Planung.
        tor_pruefen_besprechung(&f.store, &id).unwrap();
        assert_eq!(bindungs_zeilen(&f, &id)[0].0, p.id);
        assert_eq!(
            erlaubt(),
            luecke == Keine,
            "Kalenderlink={kalenderlink}, {luecke:?}"
        );
    }
}

// lva#1217 (Codex HOCH zu #1218): Wer ohne Zustimmung nachgemeldet wird, sperrt dauerhaft.
// Auch wenn die Planung danach gelöscht wird, gibt die nächste Prüfung keinen Ton mehr frei.
testhilfe::aufnahme_test! {
    capture_stays_blocked_after_an_unconsented_attendee_and_a_deleted_plan;

    for zugestimmt in [false, true] {
        let f = fix();
        let (p, id) = aufnahme_mit_planung(&f);
        zustimmen(&f, &p.id, "anna@example.com");
        zustimmen(&f, &p.id, "bert@example.org");
        if zugestimmt {
            zustimmen(&f, &p.id, "carl@example.net");
        }
        mit_tor_besprechung(&f.store, &id, |tor| tor.binden(&f.store, &id)).unwrap();
        let store = MeetingStore::open_at(f.store.db_path()).unwrap();
        let mut erlaubt = aufnahme_tor(store, id.clone()).unwrap();
        assert!(erlaubt());
        anwesende_ergaenzen(&f.store, &id, &p.id, &["carl@example.net".to_string()]).unwrap();
        if !zugestimmt {
            plan_loeschen(&f.store, &p.id, NOW).unwrap();
        }
        assert_eq!(erlaubt(), zugestimmt, "zugestimmt={zugestimmt}");
    }
}

testhilfe::aufnahme_test! {
    capture_remembers_missing_consent_to_a_second_plan_deleted_after_join;

    let f = fix();
    let (a, id) = aufnahme_mit_planung(&f);
    let (b, termin_b) = weitere_planung(&f, "u2");
    for plan in [&a, &b] {
        zustimmen(&f, &plan.id, "anna@example.com");
        zustimmen(&f, &plan.id, "bert@example.org");
        zustimmen(&f, &plan.id, "dora@example.net");
    }
    zustimmen(&f, &a.id, "carl@example.net");
    mit_tor(&f.store, Some(&termin_b), Some(&id), |tor| {
        tor.binden(&f.store, &id)
    })
    .unwrap();
    assert_eq!(bindungs_zeilen(&f, &id).len(), 2);
    let store = MeetingStore::open_at(f.store.db_path()).unwrap();
    let mut erlaubt = aufnahme_tor(store, id.clone()).unwrap();
    assert!(erlaubt());

    anwesende_ergaenzen(&f.store, &id, &a.id, &["dora@example.net".into()]).unwrap();
    assert!(erlaubt(), "Dora hat beiden Planungen zugestimmt");

    // Zwischen zwei Tonblöcken fehlt kurz die Zustimmung zu B.
    anwesende_ergaenzen(&f.store, &id, &a.id, &["carl@example.net".into()]).unwrap();
    plan_loeschen(&f.store, &b.id, NOW).unwrap();
    tor_pruefen_besprechung(&f.store, &id).unwrap();
    assert!(!erlaubt(), "Gepufferter Ton bleibt gesperrt");
}

// lva#1217: Eine kurz belegte Datenbank stoppt eine zugestimmte Aufnahme nicht.
// Erst wenn sie über die Nachfrist hinaus belegt bleibt, sperrt das Tor (fail-closed).
testhilfe::aufnahme_test! {
    capture_gate_waits_out_a_short_busy_database_but_closes_after_the_grace_period;

    for halten in [
        std::time::Duration::from_millis(300),
        AUFNAHME_TOR_NACHFRIST + std::time::Duration::from_millis(600),
    ] {
        let f = fix();
        let mut t = termin("nachtrag", NOW + 2 * D, None);
        t.attendees = vec![person("bert@example.org")];
        cache(&f.store, std::slice::from_ref(&t));
        let id = f.store.create_empty_meeting("Ziel", None).unwrap().id;
        mit_tor(&f.store, Some(&t), None, |tor| tor.binden(&f.store, &id)).unwrap();
        let store = MeetingStore::open_at(f.store.db_path()).unwrap();
        let mut erlaubt = aufnahme_tor(store, id.clone()).unwrap();
        assert!(erlaubt());
        let (p, e) = uebergeben(&f.store);
        zustimmen(&f, &p.id, "bert@example.org");
        t.description = Some(beschreibung(&e));
        cache(&f.store, std::slice::from_ref(&t));
        assert_eq!(lauf(&f.store).geaendert, 1);
        // Die nächste Prüfung muss die Bindung schreiben, ein anderer Schreiber hält die Sperre.
        assert!(bindungs_zeilen(&f, &id).is_empty());
        let sperre = f.store.get_connection().unwrap();
        sperre.execute_batch("BEGIN IMMEDIATE").unwrap();
        let freigeben = std::thread::spawn(move || {
            std::thread::sleep(halten);
            sperre.execute_batch("ROLLBACK").unwrap();
        });
        TEST_WARTEZEIT.with(|c| c.set(Some(std::time::Duration::from_millis(1))));
        let beginn = std::time::Instant::now();
        let frei = erlaubt();
        let dauer = beginn.elapsed();
        TEST_WARTEZEIT.with(|c| c.set(None));
        freigeben.join().unwrap();
        if halten < AUFNAHME_TOR_NACHFRIST {
            assert!(frei, "kurz belegt darf nicht sperren");
            assert!(dauer >= std::time::Duration::from_millis(250), "{dauer:?}");
            assert_eq!(bindungs_zeilen(&f, &id)[0].0, p.id);
        } else {
            assert!(!frei, "dauerhaft belegt sperrt");
            assert!(dauer >= AUFNAHME_TOR_NACHFRIST - 2 * AUFNAHME_TOR_TAKT, "{dauer:?}");
        }
    }
}

testhilfe::aufnahme_test! {
    capture_checks_bound_attendees_of_other_plans_when_linking_the_start_event;

    for (vorher, widerrufen) in [(false, false), (true, false), (true, true)] {
        let f = fix();
        let (a, id) = aufnahme_mit_planung(&f);
        zustimmen(&f, &a.id, "anna@example.com");
        zustimmen(&f, &a.id, "bert@example.org");
        let mut termine = f.store.calendar_events_between(0, i64::MAX, false).unwrap();
        let mut t = termin("nachtrag", NOW + 5 * D, None);
        t.attendees = vec![person("anna@example.com")];
        termine.push(t.clone());
        cache(&f.store, &termine);
        mit_tor(&f.store, Some(&t), Some(&id), |tor| {
            tor.binden(&f.store, &id)
        })
        .unwrap();
        let store = MeetingStore::open_at(f.store.db_path()).unwrap();
        let mut erlaubt = aufnahme_tor(store, id.clone()).unwrap();
        assert!(erlaubt());
        // Die ersten Zusagen für A liegen bereits vor dem Aufnahmestart.
        let stand = sperrstand_vor_bindung(&f, &id);

        // Bert ist nur über A gebunden. Auch die neue Planung B braucht seine Zustimmung.
        let (b, e) = uebergeben(&f.store);
        zustimmen(&f, &b.id, "anna@example.com");
        if vorher {
            zustimmen(&f, &b.id, "bert@example.org");
        }
        termine.last_mut().unwrap().description = Some(beschreibung(&e));
        cache(&f.store, &termine);
        assert_eq!(lauf(&f.store).geaendert, 1);
        let bindungen = bindungs_zeilen(&f, &id);
        assert_eq!(bindungen.len(), 1);
        assert_eq!(bindungen[0].0, a.id);
        assert_eq!(sperrstand_vor_bindung(&f, &id) > stand, !vorher);
        if widerrufen {
            einwilligung_setzen(&f.store, &widerruf(&b.id, NOW), NOW).unwrap();
            assert!(sperrstand_vor_bindung(&f, &id) > stand);
        }
        zustimmen(&f, &b.id, "bert@example.org");
        assert_eq!(erlaubt(), vorher && !widerrufen);
        tor_pruefen_besprechung(&f.store, &id).unwrap();
    }
}

/// Zuordnung, Quelle "Termin des Starts": der Start bindet auch den uebergebenen TERMIN an die
/// Besprechung, unter der Sperre und vor dem wirksamen Beginn. Eine Planung, die diesem Termin
/// erst NACH dem Start zugeordnet wird (hier: bevor irgendeine Verknuepfung mit dem Termin
/// existiert, also in der Zeit bis `finish_start` oder nach dessen Fehler), sperrt den naechsten
/// Modellaufruf und den wirksamen Beginn. Ohne uebergebenen Termin bleibt alles frei.
#[test]
fn a_plan_attached_to_the_start_event_after_the_start_blocks_without_any_link() {
    let f = fix();
    // Der Termin steht OHNE Planung im Cache.
    let mut t = termin("spaeter-geplant", NOW + 2 * D, None);
    t.attendees = vec![person("anna@example.com"), person("bert@example.org")];
    cache(&f.store, std::slice::from_ref(&t));
    let t = f.store.calendar_event(&t.key).unwrap().unwrap();
    let (id, gebunden) = mit_tor(&f.store, Some(&t), None, |tor| {
        let m = f
            .store
            .create_empty_meeting("neu", None)
            .map_err(|e| e.to_string())?;
        let g = tor.binden(&f.store, &m.id)?;
        Ok((m.id, g))
    })
    .unwrap();
    assert!(
        bindungs_zeilen(&f, &id).is_empty(),
        "keine Planung: keine Planungs-Bindung"
    );
    assert_eq!(
        start_termin_zeilen(&f, &id),
        vec![(t.key.clone(), "spaeter-geplant".to_string())],
        "der Termin des Starts ist gebunden"
    );
    assert!(f.store.meeting_calendar_link(&id).unwrap().is_none());
    // Gegenprobe: eine Besprechung, die ohne Termin startete.
    let (ohne, _g) = mit_tor(&f.store, None, None, |tor| {
        let m = f
            .store
            .create_empty_meeting("frei", None)
            .map_err(|e| e.to_string())?;
        let g = tor.binden(&f.store, &m.id)?;
        Ok((m.id, g))
    })
    .unwrap();
    assert!(start_termin_zeilen(&f, &ohne).is_empty());

    let _arbeit = Modellarbeit::beginnen(&id);
    let _arbeit_ohne = Modellarbeit::beginnen(&ohne);
    let aufrufe = std::sync::atomic::AtomicUsize::new(0);
    let block = |id: &str| {
        modell_lauf(&f.store, id, |_frei| {
            aufrufe.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    };
    assert_eq!(block(&id), Ok(()), "noch keine Planung am Termin");
    assert_eq!(aufrufe.load(Ordering::SeqCst), 1);

    // JETZT bekommt der Termin eine Planung (Einladung im Termin, Abgleich): Einwilligungen offen.
    let (p, e) = uebergeben(&f.store);
    let mut mit_block = termin("spaeter-geplant", NOW + 2 * D, Some(beschreibung(&e)));
    mit_block.attendees = t.attendees.clone();
    assert_eq!(mit_block.key, t.key);
    cache(&f.store, std::slice::from_ref(&mit_block));
    assert_eq!(lauf(&f.store).geaendert, 1);
    assert_eq!(
        link(&f.store, &p.id).remote_id.as_deref(),
        Some("spaeter-geplant")
    );

    assert_eq!(block(&id), Err("nur_notizen: offen".to_string()));
    assert_eq!(
        aufrufe.load(Ordering::SeqCst),
        1,
        "kein weiterer Modellaufruf"
    );
    assert_eq!(
        gebunden.wirksam(&f.store, || panic!("darf nie schalten")),
        Err("nur_notizen: offen".to_string())
    );
    assert_eq!(block(&ohne), Ok(()), "ohne Termin gestartet: unberuehrt");

    // Mit Zustimmung aller laeuft es wieder, und die Planung ist dann auch gebunden.
    zustimmen(&f, &p.id, "anna@example.com");
    zustimmen(&f, &p.id, "bert@example.org");
    assert_eq!(block(&id), Ok(()));
    assert_eq!(bindungs_zeilen(&f, &id).len(), 1);
}

/// Der gebundene Termin eines Starts ueberlebt eine ersetzte Verknuepfung, faellt nach einem
/// gescheiterten Start wieder weg (nur der eigene) und geht beim Zusammenfuehren auf das Ziel ueber.
#[test]
fn the_start_event_binding_survives_a_replaced_link_and_follows_a_failed_start_and_a_merge() {
    let f = fix();
    let mut a = termin("start-a", NOW + 2 * D, None);
    a.attendees = vec![person("anna@example.com")];
    let mut b = termin("start-b", NOW + 3 * D, None);
    b.attendees = vec![person("anna@example.com")];
    cache(&f.store, &[a.clone(), b.clone()]);
    let a = f.store.calendar_event(&a.key).unwrap().unwrap();
    let b = f.store.calendar_event(&b.key).unwrap().unwrap();
    let id = f.store.create_empty_meeting("Aufnahme", None).unwrap().id;

    // Erster Start unter Termin A; danach ersetzt die Verknuepfung auf B nichts an der Bindung.
    let _erster = mit_tor(&f.store, Some(&a), Some(&id), |tor| {
        tor.binden(&f.store, &id)
    })
    .unwrap();
    f.store
        .link_meeting_event(&id, &b, "prompt", NOW + 1)
        .unwrap();
    assert_eq!(start_termin_zeilen(&f, &id).len(), 1);
    // Zweiter Start unter B scheitert vor der Aufnahme: nur SEINE Zeile faellt weg.
    let zweiter = mit_tor(&f.store, Some(&b), Some(&id), |tor| {
        tor.binden(&f.store, &id)
    })
    .unwrap();
    assert_eq!(start_termin_zeilen(&f, &id).len(), 2);
    bindung_verwerfen(&f.store, zweiter);
    assert_eq!(
        start_termin_zeilen(&f, &id),
        vec![(a.key.clone(), "start-a".to_string())]
    );
    // Derselbe Termin noch einmal: keine zweite Zeile, und ein Verwerfen nimmt die alte nicht mit.
    let wieder = mit_tor(&f.store, Some(&a), Some(&id), |tor| {
        tor.binden(&f.store, &id)
    })
    .unwrap();
    bindung_verwerfen(&f.store, wieder);
    assert_eq!(start_termin_zeilen(&f, &id).len(), 1);

    // Zusammenfuehren: der Termin des Teils gilt danach fuer das Ziel.
    let ziel = f.store.create_empty_meeting("Ziel", None).unwrap().id;
    uebertragen(&f, &ziel, &[], std::slice::from_ref(&id));
    assert_eq!(start_termin_zeilen(&f, &ziel), start_termin_zeilen(&f, &id));
    // Eine Planung, die Termin A spaeter bekommt, sperrt Teil UND Ziel.
    let (_p, e) = uebergeben(&f.store);
    let mut a_geplant = termin("start-a", NOW + 2 * D, Some(beschreibung(&e)));
    a_geplant.attendees = vec![person("anna@example.com")];
    cache(&f.store, &[a_geplant, b.clone()]);
    assert_eq!(lauf(&f.store).geaendert, 1);
    for besprechung in [&id, &ziel] {
        assert_eq!(
            tor_pruefen_besprechung(&f.store, besprechung),
            Err("nur_notizen: offen".to_string())
        );
    }
}

/// [`bindungen_uebertragen`] wie beim Zusammenfuehren (`parts::apply_merge`): unter der Tor-Sperre
/// und in der Transaktion des Aufrufers.
fn uebertragen(f: &Fix, ziel: &str, quellen: &[Paar], teile: &[String]) {
    let _sperre = tor_sperre();
    uebertragen_unter_sperre(f, ziel, quellen, teile);
}

fn uebertragen_unter_sperre(f: &Fix, ziel: &str, quellen: &[Paar], teile: &[String]) {
    assert!(unter_tor_sperre());
    let conn = f.store.get_connection().unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    bindungen_uebertragen(&tx, ziel, quellen, teile).unwrap();
    tx.commit().unwrap();
}

/// Beim Zusammenfuehren geht der Bezug der Teile auf das Ziel ueber, auch der laufende (Termin
/// des Teils), und eine Person ohne Identitaet faellt dabei nicht still weg.
#[test]
fn merging_carries_the_plans_of_the_parts_over_to_the_target() {
    let f = fix();
    let (p, teil) = aufnahme_mit_planung(&f);
    let ziel = f.store.create_empty_meeting("Ziel", None).unwrap().id;
    assert_eq!(
        tor_pruefen_besprechung(&f.store, &ziel),
        Ok(()),
        "ohne Planung frei"
    );
    {
        let _sperre = tor_sperre();
        let quellen = bezug_der_besprechung(&f.store, &teil).unwrap();
        assert_eq!(
            quellen.len(),
            1,
            "der laufende Bezug des Teils (nie gebunden)"
        );
        uebertragen_unter_sperre(&f, &ziel, &quellen, std::slice::from_ref(&teil));
    }
    assert_eq!(bindungs_zeilen(&f, &ziel).len(), 1);
    assert_eq!(
        tor_pruefen_besprechung(&f.store, &ziel),
        Err("nur_notizen: offen".to_string()),
        "das Ziel steht jetzt unter der Planung des Teils"
    );
    zustimmen(&f, &p.id, "anna@example.com");
    zustimmen(&f, &p.id, "bert@example.org");
    assert_eq!(tor_pruefen_besprechung(&f.store, &ziel), Ok(()));

    // Eine Person ohne Identitaet bleibt als `unbekannt` stehen und sperrt.
    let ziel2 = f.store.create_empty_meeting("Ziel 2", None).unwrap().id;
    let quellen = vec![(
        p.id.clone(),
        vec!["anna@example.com".to_string(), "ohne adresse".to_string()],
    )];
    uebertragen(&f, &ziel2, &quellen, &[]);
    assert_eq!(
        bindungs_zeilen(&f, &ziel2)[0].1,
        r#"["anna@example.com","unbekannt"]"#
    );
    assert!(tor_pruefen_besprechung(&f.store, &ziel2).is_err());
}

/// R5-3, der Durchsetzungspunkt: laesst sich das Tor nicht pruefen (hier ein ECHTER
/// Datenbankfehler: die Tabelle der Bindungen ist nicht lesbar), sperrt es wie eine Ablehnung.
/// Jeder Weg liefert den Code des Tors (`nur_notizen: tor_nicht_pruefbar`), nie den Fehlertext der
/// Datenbank, und fuer Schleifen mit Wiederholung ist es als TYP ein Fehler des Tors
/// (`LaufFehler::Tor`), nie einer des Aufrufs. Nichts startet, kein Modell laeuft, nichts wird
/// geschrieben; ist die Datenbank wieder da, geht alles wieder.
#[test]
fn a_gate_that_cannot_be_checked_refuses_everywhere_and_is_never_a_model_error() {
    let f = fix();
    let (p, id) = aufnahme_mit_planung(&f);
    zustimmen(&f, &p.id, "anna@example.com");
    zustimmen(&f, &p.id, "bert@example.org");
    assert_eq!(tor_pruefen_besprechung(&f.store, &id), Ok(()));
    let conn = f.store.get_connection().unwrap();
    let code = Err("nur_notizen: tor_nicht_pruefbar".to_string());
    let _arbeit = Modellarbeit::beginnen(&id);
    let delta = || crate::managers::meetings::store::TranscriptDelta {
        new_segments: vec![crate::managers::meetings::store::StoredSegment {
            segment_index: 0,
            text: "Guten Tag".into(),
            start_ms: 0,
            end_ms: 900,
            channel: 0,
            speaker_index: None,
            words: None,
        }],
    };

    conn.execute_batch("ALTER TABLE meeting_plan_bindings RENAME TO bindungen_weg")
        .unwrap();
    assert_eq!(tor_pruefen_besprechung(&f.store, &id), code);
    assert_eq!(start_tor(&f.store, None, Some(&id)), code);
    let mut gestartet = false;
    let r = mit_tor_besprechung(&f.store, &id, |_tor| {
        gestartet = true;
        Ok(())
    });
    assert_eq!(r, code);
    assert!(!gestartet, "nichts startet");
    let mut aufrufe = 0;
    let r = modell_versuch(&f.store, &id, |_frei| {
        aufrufe += 1;
        Ok(())
    });
    assert_eq!(r, Err(LaufFehler::Tor(TorFehler::NichtPruefbar)));
    assert_eq!(modell_lauf(&f.store, &id, |_frei| Ok(())), code);
    assert_eq!(aufrufe, 0, "kein Modell");
    let geschrieben = f.store.append_delta(&id, &delta());
    assert!(
        ist_ablehnung(&geschrieben.unwrap_err().to_string()),
        "der Schreibschutz sperrt mit dem Code des Tors"
    );
    assert!(f.store.get_segments(&id).unwrap().is_empty());

    // Die Datenbank ist wieder da.
    conn.execute_batch("ALTER TABLE bindungen_weg RENAME TO meeting_plan_bindings")
        .unwrap();
    assert_eq!(tor_pruefen_besprechung(&f.store, &id), Ok(()));
    // Ein Fehler des AUFRUFS bleibt einer des Aufrufs (er darf wiederholt werden) ...
    let r: Result<(), LaufFehler> = modell_versuch(&f.store, &id, |frei| {
        frei.einloesen()?;
        Err("boom".to_string())
    });
    assert_eq!(r, Err(LaufFehler::Aufruf("boom".to_string())));
    // ... ausser das Tor ist NACH dem Aufruf nicht pruefbar: dann gewinnt das Tor, auch ueber
    // ein Ergebnis (ein Lesevorgang gestoert: die Nachpruefung).
    let r = modell_versuch(&f.store, &id, |frei| {
        frei.einloesen()?;
        TOR_STOERUNG.with(|c| c.set(1));
        Ok(7)
    });
    assert_eq!(r, Err(LaufFehler::Tor(TorFehler::NichtPruefbar)));
    assert_eq!(TOR_STOERUNG.with(|c| c.get()), 0);
    assert_eq!(modell_versuch(&f.store, &id, |_frei| Ok(7)), Ok(7));
    assert!(f.store.append_delta(&id, &delta()).is_ok());
}

/// Testhaken fuer R6: verweigert den ZWEITEN Schreibzugriff (INSERT oder UPDATE) auf die Tabelle
/// der Bindungen, deterministisch per Trigger (`RAISE(ABORT)`), egal welche Planung zuerst
/// geschrieben wird. Gezaehlt wird in einer Hilfstabelle: nimmt die Transaktion des Vorgangs den
/// ersten Zugriff zurueck, steht der Zaehler wieder auf null, und JEDER Versuch scheitert erneut
/// an seinem zweiten Zugriff.
fn zweiten_bindungszugriff_verweigern(conn: &Connection) {
    conn.execute_batch(
        "CREATE TABLE test_bindungszugriffe (n INTEGER NOT NULL);
         CREATE TRIGGER test_bindung_insert AFTER INSERT ON meeting_plan_bindings BEGIN
             INSERT INTO test_bindungszugriffe VALUES (1);
             SELECT RAISE(ABORT, 'zweiter Bindungszugriff verweigert (Test)')
             WHERE (SELECT COUNT(*) FROM test_bindungszugriffe) >= 2;
         END;
         CREATE TRIGGER test_bindung_update AFTER UPDATE ON meeting_plan_bindings BEGIN
             INSERT INTO test_bindungszugriffe VALUES (1);
             SELECT RAISE(ABORT, 'zweiter Bindungszugriff verweigert (Test)')
             WHERE (SELECT COUNT(*) FROM test_bindungszugriffe) >= 2;
         END;",
    )
    .unwrap();
}

fn bindungszugriff_freigeben(conn: &Connection) {
    conn.execute_batch(
        "DROP TRIGGER test_bindung_insert;
         DROP TRIGGER test_bindung_update;
         DROP TABLE test_bindungszugriffe;",
    )
    .unwrap();
}

/// Stand beider Bindungstabellen, Zeile fuer Zeile.
fn bindungs_stand(conn: &Connection) -> (Vec<String>, Vec<String>) {
    (
        dump(conn, "meeting_plan_bindings"),
        dump(conn, "meeting_start_events"),
    )
}

/// R6: alle Bindungsaenderungen EINES Tor-Vorgangs stehen in einer Transaktion. Zwei bestandene
/// Planungen gelten fuer dieselbe Besprechung (eigene Verknuepfung und die des Anhaenge-Ziels);
/// der ZWEITE Schreibzugriff auf die Bindungen wird von der Datenbank verweigert. Auf jedem Weg
/// (Pruefung, Start, Modellaufruf, Schreibschutz) lehnt das Tor ab
/// (`nur_notizen: tor_nicht_pruefbar`), kein Modell laeuft, nichts wird geschrieben, und KEINE
/// Bindungszeile ist veraendert: auch die erste, schon geschriebene, ist zurueckgenommen. Ohne die
/// Stoerung gelingt derselbe Vorgang. Erst fuer neue Zeilen (INSERT), dann fuer die Erweiterung
/// der Anwesenden vorhandener Zeilen (UPDATE).
#[test]
fn a_binding_refused_halfway_is_taken_back_whole_and_the_gate_can_be_repeated() {
    let f = fix();
    let (b, ziel) = aufnahme_mit_planung(&f);
    let (a, termin_a) = weitere_planung(&f, "termin-a");
    let teil = f
        .store
        .queue_enqueue("Teil", "C:/synthetisch/teil.m4a", Some(1))
        .unwrap()
        .id;
    f.store
        .link_meeting_event(&teil, &termin_a, "prompt", NOW)
        .unwrap();
    f.store.append_pending_add(&teil, &ziel).unwrap();
    for plan in [&a, &b] {
        zustimmen(&f, &plan.id, "anna@example.com");
        zustimmen(&f, &plan.id, "bert@example.org");
    }
    let conn = f.store.get_connection().unwrap();
    let code = Err("nur_notizen: tor_nicht_pruefbar".to_string());
    let _arbeit = Modellarbeit::beginnen(&teil);
    let delta = || crate::managers::meetings::store::TranscriptDelta {
        new_segments: vec![crate::managers::meetings::store::StoredSegment {
            segment_index: 0,
            text: "Guten Tag".into(),
            start_ms: 0,
            end_ms: 900,
            channel: 0,
            speaker_index: None,
            words: None,
        }],
    };
    let aufrufe = std::cell::Cell::new(0);
    // Jeder Weg durch das Tor, der bindet; keiner darf etwas hinterlassen.
    let alle_wege_abgelehnt = |vorher: &(Vec<String>, Vec<String>)| {
        // Die Regel selbst besteht (nur Lesen): die Ablehnung kommt allein vom Schreiben.
        assert_eq!(start_tor(&f.store, None, Some(&teil)), Ok(()));
        assert_eq!(tor_pruefen_besprechung(&f.store, &teil), code);
        assert_eq!(&bindungs_stand(&conn), vorher, "nach der Pruefung");
        let mut gestartet = false;
        let r = mit_tor_besprechung(&f.store, &teil, |_tor| {
            gestartet = true;
            Ok(())
        });
        assert_eq!(r, code);
        assert!(!gestartet, "nichts startet");
        assert_eq!(&bindungs_stand(&conn), vorher, "nach dem Startversuch");
        let r = modell_versuch(&f.store, &teil, |_frei| {
            aufrufe.set(aufrufe.get() + 1);
            Ok(())
        });
        assert_eq!(r, Err(LaufFehler::Tor(TorFehler::NichtPruefbar)));
        let r = modell_lauf(&f.store, &teil, |_frei| {
            aufrufe.set(aufrufe.get() + 1);
            Ok(())
        });
        assert_eq!(r, code);
        assert_eq!(&bindungs_stand(&conn), vorher, "nach den Modellversuchen");
        let geschrieben = f.store.append_delta(&teil, &delta());
        assert!(ist_ablehnung(&geschrieben.unwrap_err().to_string()));
        assert!(f.store.get_segments(&teil).unwrap().is_empty());
        assert_eq!(&bindungs_stand(&conn), vorher, "nach dem Schreibversuch");
        let zaehler: i64 = conn
            .query_row("SELECT COUNT(*) FROM test_bindungszugriffe", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(
            zaehler, 0,
            "auch der erste Schreibzugriff ist zurueckgenommen"
        );
    };
    let gebunden = |meeting_id: &str| -> Vec<String> {
        bindungs_zeilen(&f, meeting_id)
            .into_iter()
            .map(|z| z.0)
            .collect()
    };
    let mut beide = vec![a.id.clone(), b.id.clone()];
    beide.sort();

    // 1. Neue Zeilen: zwei INSERT, der zweite wird verweigert.
    let leer = bindungs_stand(&conn);
    assert!(leer.0.is_empty() && leer.1.is_empty());
    zweiten_bindungszugriff_verweigern(&conn);
    alle_wege_abgelehnt(&leer);
    assert_eq!(aufrufe.get(), 0, "kein Modell");
    // Die Stoerung ist weg: DERSELBE Vorgang gelingt und bindet beide Planungen.
    bindungszugriff_freigeben(&conn);
    let r = modell_versuch(&f.store, &teil, |frei| {
        frei.einloesen()?;
        aufrufe.set(aufrufe.get() + 1);
        Ok(7)
    });
    assert_eq!(r, Ok(7));
    assert_eq!(aufrufe.get(), 1);
    assert_eq!(gebunden(&teil), beide);
    assert!(gebunden(&ziel).is_empty(), "nur der Teil wurde geprueft");

    // 2. Vorhandene Zeilen: an beiden Terminen kommt eine Person dazu (mit Zustimmung), beide
    //    Bindungen muessen erweitert werden (zwei UPDATE), das zweite wird verweigert.
    let mut termine = f.store.calendar_events_between(0, i64::MAX, false).unwrap();
    assert_eq!(termine.len(), 2);
    for t in &mut termine {
        t.attendees.push(person("carla@example.net"));
    }
    cache(&f.store, &termine);
    lauf(&f.store);
    for plan in [&a, &b] {
        zustimmen(&f, &plan.id, "carla@example.net");
    }
    let vorher = bindungs_stand(&conn);
    assert_eq!(vorher.0.len(), 2);
    assert!(vorher.0.iter().all(|z| !z.contains("carla@example.net")));
    zweiten_bindungszugriff_verweigern(&conn);
    alle_wege_abgelehnt(&vorher);
    assert_eq!(aufrufe.get(), 1, "kein weiterer Modellaufruf");
    bindungszugriff_freigeben(&conn);
    assert_eq!(tor_pruefen_besprechung(&f.store, &teil), Ok(()));
    let danach = bindungs_zeilen(&f, &teil);
    assert_eq!(danach.len(), 2);
    for (_, anwesende) in &danach {
        assert_eq!(
            anwesende,
            r#"["anna@example.com","bert@example.org","carla@example.net"]"#
        );
    }
    assert!(f.store.append_delta(&teil, &delta()).is_ok());
}

/// R6, Startereignis: der Termin des Starts wird in DERSELBEN Transaktion gebunden wie die
/// Planungen. Verweigert die Datenbank den Termin, ist auch die (zuvor geschriebene) Planung
/// nicht gebunden, der Start laeuft nicht, und der Fehler ist der des Tors. Fuer den Start in
/// einen vorhandenen Eintrag (gebunden wird VOR `start`) und in eine neue Besprechung (gebunden
/// wird in [`TorNachweis::binden`]); ohne die Stoerung gelingt derselbe Start.
#[test]
fn the_start_event_is_bound_together_with_the_plans_or_not_at_all() {
    let f = fix();
    let (b, id) = aufnahme_mit_planung(&f);
    let (a, termin_a) = weitere_planung(&f, "termin-a");
    for plan in [&a, &b] {
        zustimmen(&f, &plan.id, "anna@example.com");
        zustimmen(&f, &plan.id, "bert@example.org");
    }
    // B ist schon gebunden (frueher bestandene Pruefung); A und der Termin kaemen neu dazu.
    assert_eq!(tor_pruefen_besprechung(&f.store, &id), Ok(()));
    let conn = f.store.get_connection().unwrap();
    let vorher = bindungs_stand(&conn);
    assert_eq!((vorher.0.len(), vorher.1.len()), (1, 0));
    let code = "nur_notizen: tor_nicht_pruefbar".to_string();
    conn.execute_batch(
        "CREATE TRIGGER test_termin BEFORE INSERT ON meeting_start_events BEGIN
             SELECT RAISE(ABORT, 'Termin verweigert (Test)');
         END;",
    )
    .unwrap();

    // Vorhandener Eintrag.
    assert_eq!(start_tor(&f.store, Some(&termin_a), Some(&id)), Ok(()));
    let mut gestartet = false;
    let r = mit_tor(&f.store, Some(&termin_a), Some(&id), |tor| {
        gestartet = true;
        tor.binden(&f.store, &id).map(|_| ())
    });
    assert_eq!(r, Err(code.clone()));
    assert!(!gestartet, "der Start laeuft nicht");
    assert_eq!(bindungs_stand(&conn), vorher, "weder Planung A noch Termin");

    // Neue Besprechung: die Bindung entsteht in `TorNachweis::binden`.
    let mut neu_id = None;
    let r = mit_tor(&f.store, Some(&termin_a), None, |tor| {
        let m = f
            .store
            .create_empty_meeting("neu", None)
            .map_err(|e| e.to_string())?;
        neu_id = Some(m.id.clone());
        tor.binden(&f.store, &m.id).map(|_| ())
    });
    assert_eq!(r, Err(code));
    let neu_id = neu_id.expect("das Tor selbst besteht, der Start beginnt");
    assert!(bindungs_zeilen(&f, &neu_id).is_empty());
    assert_eq!(bindungs_stand(&conn), vorher, "nichts gebunden");

    // Ohne die Stoerung: dieselben Starts gelingen, jeweils Planung UND Termin.
    conn.execute_batch("DROP TRIGGER test_termin").unwrap();
    let gebunden = mit_tor(&f.store, Some(&termin_a), Some(&id), |tor| {
        tor.binden(&f.store, &id)
    })
    .unwrap();
    assert_eq!(bindungs_zeilen(&f, &id).len(), 2);
    assert_eq!(start_termin_zeilen(&f, &id).len(), 1);
    mit_tor(&f.store, Some(&termin_a), None, |tor| {
        tor.binden(&f.store, &neu_id).map(|_| ())
    })
    .unwrap();
    assert_eq!(bindungs_zeilen(&f, &neu_id).len(), 1);
    assert_eq!(start_termin_zeilen(&f, &neu_id).len(), 1);

    // Verwerfen eines gescheiterten Starts: ebenfalls alles oder nichts. Laesst sich der Termin
    // nicht loeschen, bleibt auch die Planung A gebunden (sperrend), nie nur eines von beiden.
    let voll = bindungs_stand(&conn);
    conn.execute_batch(
        "CREATE TRIGGER test_termin_bleibt BEFORE DELETE ON meeting_start_events BEGIN
             SELECT RAISE(ABORT, 'Loeschen verweigert (Test)');
         END;",
    )
    .unwrap();
    bindung_verwerfen(&f.store, gebunden);
    assert_eq!(bindungs_stand(&conn), voll, "nichts verworfen");
    conn.execute_batch("DROP TRIGGER test_termin_bleibt")
        .unwrap();
    // Mit einem neuen Nachweis desselben Starts ist nichts mehr NEU: das Verwerfen nimmt nichts.
    let wieder = mit_tor(&f.store, Some(&termin_a), Some(&id), |tor| {
        tor.binden(&f.store, &id)
    })
    .unwrap();
    bindung_verwerfen(&f.store, wieder);
    assert_eq!(bindungs_stand(&conn), voll);
}

// ---------------------------------------------------------------------------
// lva#552: Pruefung und Bindung ueber Prozessgrenzen, Commitfehler, Busy-Timeout
// ---------------------------------------------------------------------------

/// Raeumt die Testhaken des Threads auf, auch wenn der Test vorher scheitert.
struct HakenAus;

impl Drop for HakenAus {
    fn drop(&mut self) {
        ZWISCHEN_LESEN_UND_SCHREIBEN.with(|h| *h.borrow_mut() = None);
        VOR_COMMIT.with(|h| *h.borrow_mut() = None);
        TEST_WARTEZEIT.with(|c| c.set(None));
    }
}

/// Eine Aenderung "eines anderen Prozesses" genau zwischen dem Lesen des Tors und der
/// Schreib-Transaktion der Bindung: eine EIGENE Verbindung (ohne Tor-Sperre, wie ein fremder
/// Prozess) führt `aenderung` in einer eigenen Schreib-Transaktion aus und committet unmittelbar
/// vor dem `BEGIN IMMEDIATE` in `schreib_tx`.
/// Deterministisch: kein Thread, keine Zeit. Gibt die Zahl der Aufrufe zurueck.
fn fremde_aenderung_in_der_luecke(
    f: &Fix,
    aenderung: impl Fn(&Transaction<'_>) + 'static,
) -> std::rc::Rc<std::cell::Cell<u32>> {
    let aufrufe = std::rc::Rc::new(std::cell::Cell::new(0));
    let zaehler = std::rc::Rc::clone(&aufrufe);
    let pfad = f._dir.path().join("meetings.db");
    ZWISCHEN_LESEN_UND_SCHREIBEN.with(|h| {
        *h.borrow_mut() = Some(Box::new(move || {
            zaehler.set(zaehler.get() + 1);
            let mut conn = crate::managers::meetings::store::open_connection(&pfad).unwrap();
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .unwrap();
            aenderung(&tx);
            tx.commit().unwrap();
        }));
    });
    aufrufe
}

#[test]
fn a_plan_deleted_just_before_the_write_transaction_rejects_late_attendees() {
    let f = fix();
    let (a, id) = zugestimmte_aufnahme(&f);
    let (b, termin_b) = weitere_planung(&f, "u2");
    zustimmen(&f, &b.id, "anna@example.com");
    zustimmen(&f, &b.id, "bert@example.org");
    mit_tor(&f.store, Some(&termin_b), Some(&id), |tor| {
        tor.binden(&f.store, &id)
    })
    .unwrap();
    let vorher = bindungs_zeilen(&f, &id);
    assert_eq!(vorher.len(), 2);

    // Carl hat weder A noch B zugestimmt. Eine Bindung an das gelöschte A
    // wäre für das Tor von B unsichtbar.
    let _aus = HakenAus;
    let plan_id = a.id.clone();
    let aufrufe = fremde_aenderung_in_der_luecke(&f, move |tx| {
        plan_store::plan_loeschen(tx, &plan_id, NOW).unwrap();
    });
    let ergebnis = anwesende_ergaenzen(&f.store, &id, &a.id, &["carl@example.net".into()]);
    assert_eq!(aufrufe.get(), 1);
    assert_eq!(ergebnis, Err("besprechung_ohne_planung".into()));
    assert_eq!(bindungs_zeilen(&f, &id), vorher);
}

/// Der Widerruf der Person `bert` fuer die Planung `plan_id`, geschrieben von einer fremden
/// Verbindung ([`fremde_aenderung_in_der_luecke`]).
fn fremder_widerruf(plan_id: &str) -> impl Fn(&Transaction<'_>) + 'static {
    let plan_id = plan_id.to_string();
    move |tx| {
        plan_store::einwilligung_setzen(tx, &widerruf(&plan_id, NOW + 5), NOW + 5).unwrap();
    }
}

/// Laesst den COMMIT jeder Schreib-Transaktion der Planung scheitern: eine Zeile, die gegen den
/// Fremdschluessel verstoesst, wird mit aufgeschobener Pruefung geschrieben und erst beim
/// `COMMIT` abgewiesen (`FOREIGN KEY constraint failed`). Alles davor ist geschrieben, die
/// Transaktion bleibt offen und wird beim Fallenlassen zurueckgerollt: derselbe Weg wie bei
/// einem Commitfehler der Platte. Gibt die Zahl der Commits zurueck, die so scheiterten.
fn commit_scheitern_lassen() -> std::rc::Rc<std::cell::Cell<u32>> {
    let zaehler = std::rc::Rc::new(std::cell::Cell::new(0));
    let z = std::rc::Rc::clone(&zaehler);
    VOR_COMMIT.with(|h| {
        *h.borrow_mut() = Some(Box::new(move |tx: &Transaction<'_>| {
            z.set(z.get() + 1);
            tx.execute_batch(
                "PRAGMA defer_foreign_keys = ON;
                 INSERT INTO meeting_plan_bindings (meeting_id, plan_id, attendees_json, created_at)
                 VALUES ('fremd', 'plan-gibt-es-nicht', '[]', 1);",
            )
            .unwrap();
        }));
    });
    zaehler
}

fn segment_delta() -> crate::managers::meetings::store::TranscriptDelta {
    crate::managers::meetings::store::TranscriptDelta {
        new_segments: vec![crate::managers::meetings::store::StoredSegment {
            segment_index: 0,
            text: "Guten Tag".into(),
            start_ms: 0,
            end_ms: 900,
            channel: 0,
            speaker_index: None,
            words: None,
        }],
    }
}

/// Die Wege, auf denen das Tor an eine Besprechung bindet.
#[derive(Clone, Copy, Debug)]
enum Weg {
    Pruefung,
    Start,
    Modell,
    Schreiben,
}

const WEGE: [Weg; 4] = [Weg::Pruefung, Weg::Start, Weg::Modell, Weg::Schreiben];

/// Geht EINEN Weg unter dem Tor. Gibt das Ergebnis zurueck und wie oft das lief, was das Tor
/// schuetzt (der Start, der Modellaufruf, die geschriebenen Segmente): bei einer Ablehnung null.
fn weg_gehen(f: &Fix, id: &str, weg: Weg) -> (Result<(), String>, usize) {
    let ausgefuehrt = std::cell::Cell::new(0usize);
    let _arbeit = Modellarbeit::beginnen(id);
    let r = match weg {
        Weg::Pruefung => tor_pruefen_besprechung(&f.store, id),
        Weg::Start => mit_tor_besprechung(&f.store, id, |_tor| {
            ausgefuehrt.set(ausgefuehrt.get() + 1);
            Ok(())
        }),
        Weg::Modell => modell_lauf(&f.store, id, |frei| {
            frei.einloesen()?;
            ausgefuehrt.set(ausgefuehrt.get() + 1);
            Ok(())
        }),
        Weg::Schreiben => f
            .store
            .append_delta(id, &segment_delta())
            .map(|_| ())
            .map_err(|e| e.to_string()),
    };
    if matches!(weg, Weg::Schreiben) {
        ausgefuehrt.set(f.store.get_segments(id).unwrap().len());
    }
    (r, ausgefuehrt.get())
}

/// Eine geplante Aufnahme, der alle Anwesenden zugestimmt haben (das Lesen des Tors besteht).
fn zugestimmte_aufnahme(f: &Fix) -> (Plan, String) {
    let (p, id) = aufnahme_mit_planung(f);
    zustimmen(f, &p.id, "anna@example.com");
    zustimmen(f, &p.id, "bert@example.org");
    (p, id)
}

/// Atomaritaet ueber Prozessgrenzen: die Tor-Sperre schuetzt nur Schreiber desselben Prozesses.
/// Widerruft ein ANDERER Prozess nach dem Lesen und vor dem Schreiben der Bindung, entscheidet die
/// erneute Pruefung in der Schreib-Transaktion (`BEGIN IMMEDIATE`): das Tor lehnt mit dem Grund
/// der Regel ab (`nur_notizen: abgelehnt`), nichts steht gebunden, Start, Modell und Schreiben
/// laufen nie. Auf jedem Weg, der bindet. Ohne den Haken besteht dasselbe Tor (Gegenprobe).
#[test]
fn a_revocation_between_reading_and_binding_is_caught_in_the_write_transaction() {
    for weg in WEGE {
        let f = fix();
        let (p, id) = zugestimmte_aufnahme(&f);
        assert_eq!(
            start_tor(&f.store, None, Some(&id)),
            Ok(()),
            "{weg:?}: gelesen besteht es"
        );
        let _aus = HakenAus;
        let aufrufe = fremde_aenderung_in_der_luecke(&f, fremder_widerruf(&p.id));

        let (r, ausgefuehrt) = weg_gehen(&f, &id, weg);
        assert_eq!(r, Err("nur_notizen: abgelehnt".to_string()), "{weg:?}");
        assert_eq!(ausgefuehrt, 0, "{weg:?}: nichts laeuft");
        assert_eq!(
            aufrufe.get(),
            1,
            "{weg:?}: das Lesen davor bestand, der Widerruf kam danach"
        );
        assert!(
            bindungs_zeilen(&f, &id).is_empty(),
            "{weg:?}: nichts gebunden"
        );
        assert!(
            start_termin_zeilen(&f, &id).is_empty(),
            "{weg:?}: kein Termin gebunden"
        );
        assert!(
            personen(&f.store, &p.id)
                .iter()
                .any(|(_, s)| *s == ConsentState::Abgelehnt),
            "{weg:?}: der fremde Widerruf steht in der Datenbank"
        );
    }

    // Gegenprobe: ohne die fremde Aenderung bindet derselbe Vorgang.
    let f = fix();
    let (_p, id) = zugestimmte_aufnahme(&f);
    assert_eq!(tor_pruefen_besprechung(&f.store, &id), Ok(()));
    assert_eq!(bindungs_zeilen(&f, &id).len(), 1);
}

/// Dasselbe fuer die Teilnehmenden: ergaenzt ein anderer Prozess nach dem Lesen eine Person im
/// Kalender-Cache, die nicht zugestimmt hat, lehnt die erneute Pruefung ab (`offen`), nichts steht
/// gebunden. Hat die Person zugestimmt, bindet die Transaktion den FRISCHEN Stand (mit ihr), nicht
/// die vorher gelesene Liste.
#[test]
fn an_attendee_added_between_reading_and_binding_is_checked_and_bound_fresh() {
    let ergaenzen = |key: String| {
        move |tx: &Transaction<'_>| {
            tx.execute(
                "INSERT OR IGNORE INTO calendar_event_attendees
                   (event_key, email, name, organizer, partstat)
                 VALUES (?1, 'carla@example.net', '', 0, NULL)",
                [&key],
            )
            .unwrap();
        }
    };
    let ereignis = |f: &Fix| {
        f.store
            .calendar_events_between(0, i64::MAX, false)
            .unwrap()
            .remove(0)
            .key
    };

    // Ohne Zustimmung der neuen Person.
    for weg in WEGE {
        let f = fix();
        let (_p, id) = zugestimmte_aufnahme(&f);
        let _aus = HakenAus;
        let aufrufe = fremde_aenderung_in_der_luecke(&f, ergaenzen(ereignis(&f)));
        let (r, ausgefuehrt) = weg_gehen(&f, &id, weg);
        assert_eq!(r, Err("nur_notizen: offen".to_string()), "{weg:?}");
        assert_eq!(ausgefuehrt, 0, "{weg:?}");
        assert_eq!(aufrufe.get(), 1, "{weg:?}");
        assert!(
            bindungs_zeilen(&f, &id).is_empty(),
            "{weg:?}: nichts gebunden"
        );
    }

    // Mit Zustimmung: gebunden wird, was IN der Transaktion gelesen wurde.
    let f = fix();
    let (p, id) = zugestimmte_aufnahme(&f);
    zustimmen(&f, &p.id, "carla@example.net");
    let _aus = HakenAus;
    let aufrufe = fremde_aenderung_in_der_luecke(&f, ergaenzen(ereignis(&f)));
    assert_eq!(tor_pruefen_besprechung(&f.store, &id), Ok(()));
    assert_eq!(aufrufe.get(), 1);
    let zeilen = bindungs_zeilen(&f, &id);
    assert_eq!(zeilen.len(), 1);
    assert_eq!(
        zeilen[0].1, r#"["anna@example.com","bert@example.org","carla@example.net"]"#,
        "der frische Stand, nicht die Liste vor der Aenderung"
    );
}

/// Eine NEUE Besprechung aus einem Termin (`TorNachweis::binden`, kein Ziel): auch dort prueft die
/// Schreib-Transaktion das Tor erneut. Widerruft ein anderer Prozess vorher, ist der Fehler der
/// Code des Tors, nichts steht gebunden (weder Planung noch Termin), und der Start geht nicht weiter.
#[test]
fn a_revocation_before_binding_a_new_meeting_binds_nothing() {
    let f = fix();
    let (p, t) = mit_teilnehmenden(&f, "neu");
    zustimmen(&f, &p.id, "anna@example.com");
    zustimmen(&f, &p.id, "bert@example.org");
    let t = f.store.calendar_event(&t.key).unwrap().unwrap();
    let _aus = HakenAus;
    let aufrufe = fremde_aenderung_in_der_luecke(&f, fremder_widerruf(&p.id));

    let mut neu_id = None;
    let r = mit_tor(&f.store, Some(&t), None, |tor| {
        let m = f
            .store
            .create_empty_meeting("neu", None)
            .map_err(|e| e.to_string())?;
        neu_id = Some(m.id.clone());
        tor.binden(&f.store, &m.id).map(|_| ())
    });
    assert_eq!(r, Err("nur_notizen: abgelehnt".to_string()));
    assert_eq!(aufrufe.get(), 1);
    let neu_id = neu_id.expect("das Tor besteht beim Lesen, der Start beginnt");
    assert!(bindungs_zeilen(&f, &neu_id).is_empty());
    assert!(start_termin_zeilen(&f, &neu_id).is_empty());
}

/// Commitfehler: scheitert der COMMIT der Bindung (nach allen Schreibzugriffen), steht NICHTS
/// gebunden, das Tor lehnt auf jedem Weg mit `nur_notizen: tor_nicht_pruefbar` ab (fail-closed:
/// ein Fehler der Datenbank ist nie eine Freigabe), kein Start, kein Modell, kein Schreiben. Ist die
/// Stoerung weg, gelingt derselbe Vorgang und bindet.
#[test]
fn a_failed_commit_binds_nothing_and_refuses_the_gate_on_every_path() {
    for weg in WEGE {
        let f = fix();
        let (_p, id) = zugestimmte_aufnahme(&f);
        let conn = f.store.get_connection().unwrap();
        let leer = bindungs_stand(&conn);
        assert!(leer.0.is_empty() && leer.1.is_empty());
        let _aus = HakenAus;
        let commits = commit_scheitern_lassen();

        let (r, ausgefuehrt) = weg_gehen(&f, &id, weg);
        assert_eq!(
            r,
            Err("nur_notizen: tor_nicht_pruefbar".to_string()),
            "{weg:?}"
        );
        assert_eq!(ausgefuehrt, 0, "{weg:?}: nichts laeuft");
        assert_eq!(
            commits.get(),
            1,
            "{weg:?}: der Commit wurde erreicht und scheiterte"
        );
        assert_eq!(bindungs_stand(&conn), leer, "{weg:?}: nichts gebunden");

        VOR_COMMIT.with(|h| *h.borrow_mut() = None);
        let (r, _) = weg_gehen(&f, &id, weg);
        assert_eq!(r, Ok(()), "{weg:?}: ohne Stoerung gelingt derselbe Vorgang");
        assert_eq!(bindungs_zeilen(&f, &id).len(), 1, "{weg:?}");
    }
}

/// Busy-Timeout: ist die Datenbank beim Schreiben der Bindung von einer anderen Verbindung
/// gesperrt (ein anderer Prozess haelt die Schreibsperre), scheitert `BEGIN IMMEDIATE` nach der
/// Wartezeit. Das Tor lehnt auf jedem Weg mit `nur_notizen: tor_nicht_pruefbar` ab, nichts steht
/// gebunden, nichts laeuft. Die Wartezeit ist im Test kurz (Testhaken), die Sperre haelt eine
/// zweite Verbindung: kein Warten auf die 30 Sekunden der App, keine Zeitabhaengigkeit. Ist die
/// Sperre weg, gelingt derselbe Vorgang.
#[test]
fn a_database_locked_by_another_connection_refuses_the_gate_and_binds_nothing() {
    for weg in WEGE {
        let f = fix();
        let (_p, id) = zugestimmte_aufnahme(&f);
        let sperrer = f.store.get_connection().unwrap();
        let leer = bindungs_stand(&sperrer);
        assert!(leer.0.is_empty() && leer.1.is_empty());
        let _aus = HakenAus;
        TEST_WARTEZEIT.with(|c| c.set(Some(std::time::Duration::from_millis(30))));
        sperrer.execute_batch("BEGIN IMMEDIATE").unwrap();

        let (r, ausgefuehrt) = weg_gehen(&f, &id, weg);
        assert_eq!(
            r,
            Err("nur_notizen: tor_nicht_pruefbar".to_string()),
            "{weg:?}"
        );
        assert_eq!(ausgefuehrt, 0, "{weg:?}: nichts laeuft");
        assert_eq!(bindungs_stand(&sperrer), leer, "{weg:?}: nichts gebunden");

        sperrer.execute_batch("ROLLBACK").unwrap();
        let (r, _) = weg_gehen(&f, &id, weg);
        assert_eq!(r, Ok(()), "{weg:?}: ohne Sperre gelingt derselbe Vorgang");
        assert_eq!(bindungs_zeilen(&f, &id).len(), 1, "{weg:?}");
    }
}

/// `bindung_verwerfen` bei einem Commitfehler und bei gesperrter Datenbank: fail-closed. Es
/// bleibt ALLES stehen (keine halb verworfene Bindung), die Bindung sperrt weiter (ein spaeterer
/// Widerruf wirkt noch), und es gibt keinen Absturz. Ohne Stoerung faellt genau das weg, was der
/// Start neu gebunden hat.
#[test]
fn discarding_a_binding_that_cannot_be_committed_or_locked_keeps_everything() {
    let f = fix();
    let (b, id) = aufnahme_mit_planung(&f);
    let (a, termin_a) = weitere_planung(&f, "termin-a");
    for plan in [&a, &b] {
        zustimmen(&f, &plan.id, "anna@example.com");
        zustimmen(&f, &plan.id, "bert@example.org");
    }
    assert_eq!(tor_pruefen_besprechung(&f.store, &id), Ok(()));
    mit_tor(&f.store, Some(&termin_a), Some(&id), |tor| {
        tor.binden(&f.store, &id).map(|_| ())
    })
    .unwrap();
    let neu = || Gebunden {
        meeting_id: id.clone(),
        neu: vec![a.id.clone()],
        termin_neu: Some(termin_a.key.clone()),
        _nur_hier: (),
    };
    let conn = f.store.get_connection().unwrap();
    let voll = bindungs_stand(&conn);
    assert_eq!((voll.0.len(), voll.1.len()), (2, 1), "A, B und der Termin");
    let _aus = HakenAus;

    // 1. Der Commit scheitert: alle DELETE sind zurueckgenommen.
    let commits = commit_scheitern_lassen();
    bindung_verwerfen(&f.store, neu());
    assert_eq!(commits.get(), 1, "der Commit wurde erreicht und scheiterte");
    assert_eq!(
        bindungs_stand(&conn),
        voll,
        "nichts verworfen (Commitfehler)"
    );
    VOR_COMMIT.with(|h| *h.borrow_mut() = None);

    // 2. Die Datenbank ist gesperrt: das Verwerfen scheitert nach der Wartezeit.
    TEST_WARTEZEIT.with(|c| c.set(Some(std::time::Duration::from_millis(30))));
    let sperrer = f.store.get_connection().unwrap();
    sperrer.execute_batch("BEGIN IMMEDIATE").unwrap();
    bindung_verwerfen(&f.store, neu());
    assert_eq!(
        bindungs_stand(&sperrer),
        voll,
        "nichts verworfen (gesperrt)"
    );
    sperrer.execute_batch("ROLLBACK").unwrap();
    TEST_WARTEZEIT.with(|c| c.set(None));

    // Die stehengebliebene Bindung sperrt weiter: A erreicht die Besprechung nur ueber sie.
    einwilligung_setzen(&f.store, &widerruf(&a.id, NOW + 3), NOW + 3).unwrap();
    assert_eq!(
        tor_pruefen_besprechung(&f.store, &id),
        Err("nur_notizen: abgelehnt".to_string()),
        "fail-closed: die Bindung von A gilt"
    );

    // Ohne Stoerung faellt weg, was der Start neu gebunden hat, und nur das.
    bindung_verwerfen(&f.store, neu());
    let rest = bindungs_zeilen(&f, &id);
    assert_eq!(
        rest.iter().map(|z| z.0.clone()).collect::<Vec<_>>(),
        vec![b.id.clone()]
    );
    assert!(start_termin_zeilen(&f, &id).is_empty());
    assert_eq!(tor_pruefen_besprechung(&f.store, &id), Ok(()));
}

/// Der Aufbau der Schema-Zeilen (Art, Name, Tabelle, SQL), sortiert: so laesst sich "das Schema
/// ist unveraendert" ohne Annahmen ueber einzelne Tabellen pruefen.
fn schema_von(conn: &Connection) -> Vec<String> {
    let mut st = conn
        .prepare("SELECT type, name, tbl_name, sql FROM sqlite_master ORDER BY type, name")
        .unwrap();
    st.query_map([], |r| {
        Ok(format!(
            "{}|{}|{}|{}",
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, Option<String>>(3)?.unwrap_or_default()
        ))
    })
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

/// Migration Index 18 legt ZWEI Tabellen an (`meeting_plan_bindings`, `meeting_start_events`).
/// Scheitert sie nach der ersten, rollt die Migrations-Transaktion alles zurueck: `user_version`
/// und Schema (jede Zeile von `sqlite_master`) sind unveraendert, die Altdaten auch, und nach
/// Behebung der Ursache gelingt der naechste Start und legt beide Tabellen an. Die Stoerung ist
/// ein INDEX mit dem Namen der zweiten Tabelle: SQLite verweigert dann `CREATE TABLE IF NOT
/// EXISTS meeting_start_events` auch mit `IF NOT EXISTS` ("there is already an index named ...").
#[test]
fn a_migration_aborted_between_the_two_binding_tables_changes_nothing_and_the_next_start_succeeds()
{
    let alt = 18;
    // Kontrolle der Stoerung: ohne die schuetzende Transaktion bliebe die erste Tabelle stehen,
    // der Abbruch trifft also tatsaechlich NACH ihr.
    {
        let mut probe = Connection::open_in_memory().unwrap();
        Migrations::new(MIGRATIONS[..alt].to_vec())
            .to_latest(&mut probe)
            .unwrap();
        probe
            .execute_batch("CREATE INDEX meeting_start_events ON meetings(created_at)")
            .unwrap();
        let fehler = probe.execute_batch(BINDUNGEN_MIGRATION).unwrap_err();
        assert!(
            fehler.to_string().contains("meeting_start_events"),
            "die zweite Tabelle scheitert: {fehler}"
        );
        assert!(
            table_exists(&probe, "meeting_plan_bindings"),
            "ohne Transaktion stuende die erste Tabelle"
        );
    }

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("meetings.db");
    {
        let mut conn = Connection::open(&path).unwrap();
        Migrations::new(MIGRATIONS[..alt].to_vec())
            .to_latest(&mut conn)
            .unwrap();
        conn.execute(
            "INSERT INTO meetings (id, title, status, source, created_at, updated_at)
             VALUES ('m1', 'Alt', 'ready', 'live', 1, 1)",
            [],
        )
        .unwrap();
        conn.execute_batch("CREATE INDEX meeting_start_events ON meetings(created_at)")
            .unwrap();
    }
    let (schema_vorher, meetings_vorher) = {
        let conn = Connection::open(&path).unwrap();
        assert_eq!(user_version(&conn), alt as i64);
        (schema_von(&conn), dump(&conn, "meetings"))
    };
    assert!(!meetings_vorher.is_empty());

    // Der Start scheitert (der Fehler nennt die Ursache), die Datenbank bleibt, wie sie war.
    let fehler = MeetingStore::open_at(&path)
        .err()
        .expect("die Migration scheitert")
        .to_string();
    assert!(fehler.contains("meeting_start_events"), "{fehler}");
    {
        let conn = Connection::open(&path).unwrap();
        assert_eq!(user_version(&conn), alt as i64, "user_version unveraendert");
        assert_eq!(schema_von(&conn), schema_vorher, "Schema unveraendert");
        assert!(!table_exists(&conn, "meeting_plan_bindings"));
        assert!(!table_exists(&conn, "meeting_start_events"));
        assert_eq!(
            dump(&conn, "meetings"),
            meetings_vorher,
            "Altdaten unveraendert"
        );
        // Ursache beheben.
        conn.execute_batch("DROP INDEX meeting_start_events")
            .unwrap();
    }

    // Der naechste Start gelingt und legt beide Tabellen an; die Altdaten bleiben.
    let s = MeetingStore::open_at(&path).unwrap();
    let conn = s.get_connection().unwrap();
    assert_eq!(user_version(&conn), MIGRATIONS.len() as i64);
    for t in ["meeting_plan_bindings", "meeting_start_events"] {
        assert!(table_exists(&conn, t), "{t}");
        assert_eq!(dump(&conn, t), Vec::<String>::new(), "{t} startet leer");
    }
    assert_eq!(dump(&conn, "meetings"), meetings_vorher);
}

/// Eine AELTERE Programmversion (Migrationskette bis Index 17, ohne die Bindungen) auf einer
/// Datenbank, die schon die Bindungstabellen hat: sie verweigert den Start (`to_latest` meldet,
/// dass die Datenbank neuer ist) und aendert nichts, weder `user_version` noch Schema noch Zeilen.
/// Kein stiller Betrieb ohne das Tor, keine Beschaedigung.
#[test]
fn an_older_program_refuses_a_database_with_the_bindings_and_leaves_it_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("meetings.db");
    drop(MeetingStore::open_at(&path).unwrap());
    let mut conn = Connection::open(&path).unwrap();
    assert!(table_exists(&conn, "meeting_plan_bindings"));
    let version = user_version(&conn);
    let schema = schema_von(&conn);

    let alt = 18;
    let fehler = Migrations::new(MIGRATIONS[..alt].to_vec())
        .to_latest(&mut conn)
        .expect_err("die aeltere Kette kennt die Datenbank nicht");
    assert!(
        matches!(
            fehler,
            rusqlite_migration::Error::MigrationDefinition(
                rusqlite_migration::MigrationDefinitionError::DatabaseTooFarAhead
            )
        ),
        "{fehler:?}"
    );
    assert_eq!(user_version(&conn), version, "user_version unveraendert");
    assert_eq!(schema_von(&conn), schema, "Schema unveraendert");
}

/// R5-Hinweis Migration: eine BEFUELLTE Datenbank auf dem Stand vor den Bindungen (Index 0 bis
/// 17, mit Besprechungen, einer Planung samt Einwilligung und Kalenderdaten) bekommt die beiden
/// neuen Tabellen leer dazu; jede Altzeile bleibt byte-gleich. Das Tor entscheidet danach ueber
/// die alten Daten (geplante Besprechung ohne Anwesende: gesperrt, nichts gebunden; ungeplante:
/// frei), und ein zweiter Start aendert nichts.
#[test]
fn a_filled_database_is_upgraded_to_the_bindings_migration_and_keeps_old_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("meetings.db");
    let alt = 18;
    let plan_id = "01JABCDEFGHJKMNPQRSTVWXYZ0";
    {
        let mut conn = Connection::open(&path).unwrap();
        Migrations::new(MIGRATIONS[..alt].to_vec())
            .to_latest(&mut conn)
            .unwrap();
        assert_eq!(user_version(&conn), alt as i64);
        assert!(table_exists(&conn, "meeting_plans"), "Planung ist schon da");
        assert!(!table_exists(&conn, "meeting_plan_bindings"));
        assert!(!table_exists(&conn, "meeting_start_events"));
        for (id, titel) in [("m1", "Geplant"), ("m2", "Ungeplant")] {
            conn.execute(
                "INSERT INTO meetings (id, title, status, source, created_at, updated_at)
                 VALUES (?1, ?2, 'ready', 'live', 1, 1)",
                [id, titel],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO calendar_sources (id, kind, label, created_at, updated_at)
             VALUES ('s1', 'ics', 'Kalender', 1, 1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO calendar_events (key, source_id, uid, title, starts_at, ends_at, description,
                fetched_at)
             VALUES ('s1:u1:5', 's1', 'u1', 'Alt', 5, 6, 'Text', 1)",
            [],
        )
        .unwrap();
        plan_store::plan_anlegen(&conn, plan_id, &eingabe(), &Regeln::default(), NOW).unwrap();
        plan_store::plan_besprechung_setzen(&conn, plan_id, Some("m1"), NOW).unwrap();
        plan_store::einwilligung_setzen(
            &conn,
            &Consent {
                plan_id: plan_id.into(),
                person: "anna@example.com".into(),
                state: ConsentState::Zugestimmt,
                channel: Some(ConsentChannel::Einladung),
                recorded_at: Some(NOW),
            },
            NOW,
        )
        .unwrap();
    }
    let alte_tabellen = [
        "meetings",
        "calendar_sources",
        "calendar_events",
        "meeting_plans",
        "meeting_plan_consents",
        "meeting_plan_consent_log",
    ];
    let vorher: Vec<(&str, Vec<String>)> = {
        let conn = Connection::open(&path).unwrap();
        alte_tabellen.iter().map(|t| (*t, dump(&conn, t))).collect()
    };
    for (t, zeilen) in &vorher {
        assert!(!zeilen.is_empty(), "{t} ist befuellt");
    }

    let s = MeetingStore::open_at(&path).unwrap();
    let conn = s.get_connection().unwrap();
    assert_eq!(user_version(&conn), MIGRATIONS.len() as i64);
    for t in ["meeting_plan_bindings", "meeting_start_events"] {
        assert!(table_exists(&conn, t), "{t}");
        assert_eq!(dump(&conn, t), Vec::<String>::new(), "{t} startet leer");
    }
    for (t, zeilen) in &vorher {
        assert_eq!(&dump(&conn, t), zeilen, "{t} bleibt unveraendert");
    }
    // Das Tor arbeitet auf den alten Daten: die Planung fuehrt `m1` ausdruecklich, Anwesende
    // sind keine bekannt (gesperrt, nichts gebunden); `m2` gehoert zu keiner Planung.
    assert!(ist_ablehnung(
        &tor_pruefen_besprechung(&s, "m1").unwrap_err()
    ));
    assert_eq!(tor_pruefen_besprechung(&s, "m2"), Ok(()));
    assert_eq!(dump(&conn, "meeting_plan_bindings"), Vec::<String>::new());
    drop(conn);

    // Zweiter Start: nichts mehr zu tun, nichts aendert sich.
    drop(s);
    let s2 = MeetingStore::open_at(&path).unwrap();
    let conn = s2.get_connection().unwrap();
    assert_eq!(user_version(&conn), MIGRATIONS.len() as i64);
    for (t, zeilen) in &vorher {
        assert_eq!(&dump(&conn, t), zeilen, "{t} bleibt unveraendert");
    }
}

/// Anhaengen: ein zum Anhaengen vorgemerkter Teil steht unter den Planungen seines Ziels (sein
/// Ton laeuft sonst ungeprueft durch das Modell und landet beim Zusammenfuehren im Transkript
/// der geplanten Besprechung). Ohne Zustimmung laeuft fuer ihn kein Modell und nichts wird
/// gebunden; mit Zustimmung wird die Planung an den TEIL gebunden und bleibt es, auch wenn die
/// Vormerkung spaeter faellt.
#[test]
fn a_part_marked_for_appending_stands_under_the_plans_of_its_target() {
    let f = fix();
    let (p, ziel) = aufnahme_mit_planung(&f);
    let teil = f
        .store
        .queue_enqueue("Teil", "C:/synthetisch/teil.m4a", Some(1))
        .unwrap()
        .id;
    assert_eq!(
        tor_pruefen_besprechung(&f.store, &teil),
        Ok(()),
        "ohne Vormerkung eine eigene Besprechung ohne Planung"
    );
    f.store.append_pending_add(&teil, &ziel).unwrap();
    assert_eq!(
        tor_pruefen_besprechung(&f.store, &teil),
        Err("nur_notizen: offen".to_string())
    );
    let _arbeit = Modellarbeit::beginnen(&teil);
    let mut aufrufe = 0;
    let r = modell_lauf(&f.store, &teil, |_frei| {
        aufrufe += 1;
        Ok(())
    });
    assert_eq!(r, Err("nur_notizen: offen".to_string()));
    assert_eq!(aufrufe, 0, "kein Modell ueber den Ton des Teils");
    assert!(
        bindungs_zeilen(&f, &teil).is_empty(),
        "ohne bestandenes Tor wird nichts gebunden"
    );
    {
        // Fuers Zusammenfuehren zaehlt nur der eigene Bezug des Teils (das Ziel hat seinen schon).
        let _sperre = tor_sperre();
        assert!(bezug_der_besprechung(&f.store, &teil).unwrap().is_empty());
    }

    zustimmen(&f, &p.id, "anna@example.com");
    zustimmen(&f, &p.id, "bert@example.org");
    let r = modell_lauf(&f.store, &teil, |frei| {
        frei.einloesen()?;
        aufrufe += 1;
        Ok(())
    });
    assert_eq!(r, Ok(()));
    assert_eq!(aufrufe, 1);
    assert_eq!(
        bindungs_zeilen(&f, &teil)
            .iter()
            .map(|(plan, _)| plan.as_str())
            .collect::<Vec<_>>(),
        vec![p.id.as_str()],
        "die Planung des Ziels ist jetzt an den Teil gebunden"
    );

    // Der Teil wird doch eine eigene Besprechung: die Bindung bleibt, ein Widerruf sperrt weiter.
    assert!(f.store.append_pending_remove(&teil).unwrap());
    einwilligung_setzen(&f.store, &widerruf(&p.id, NOW + 1), NOW + 1).unwrap();
    assert_eq!(
        tor_pruefen_besprechung(&f.store, &teil),
        Err("nur_notizen: abgelehnt".to_string())
    );
}

/// Die Tabelle der Bindungen ist eine angehaengte Migration (Index 18): eine frische Datenbank
/// hat sie, eine geloeschte Planung nimmt ihre Bindungen mit (Fremdschluessel), und eine weich
/// geloeschte Planung sperrt nicht mehr (wie bei den laufenden Quellen).
#[test]
fn the_bindings_table_is_migrated_and_follows_the_plan() {
    let f = fix();
    let conn = f.store.get_connection().unwrap();
    assert!(table_exists(&conn, "meeting_plan_bindings"));
    assert!(table_exists(&conn, "meeting_start_events"));
    assert!(user_version(&conn) >= 19);
    let (p, id) = aufnahme_mit_planung(&f);
    zustimmen(&f, &p.id, "anna@example.com");
    zustimmen(&f, &p.id, "bert@example.org");
    assert_eq!(tor_pruefen_besprechung(&f.store, &id), Ok(()));
    einwilligung_setzen(&f.store, &widerruf(&p.id, NOW + 1), NOW + 1).unwrap();
    assert!(tor_pruefen_besprechung(&f.store, &id).is_err());
    plan_loeschen(&f.store, &p.id, NOW + 2).unwrap();
    assert_eq!(
        tor_pruefen_besprechung(&f.store, &id),
        Ok(()),
        "weich geloeschte Planung: kein Bezug mehr"
    );
    conn.execute("DELETE FROM meeting_plans WHERE id = ?1", [&p.id])
        .unwrap();
    assert!(bindungs_zeilen(&f, &id).is_empty(), "ON DELETE CASCADE");
}

// ---------------------------------------------------------------------------
// Zuordnung: ALLE Quellen zusammen (uebergebener Termin, Verknuepfung des Ziels, Planung der Besprechung)
// ---------------------------------------------------------------------------

/// Ein Termin ohne Planung (anderer Kalendereintrag).
fn fremder_termin(f: &Fix, uid: &str) -> CalEvent {
    let mut t = termin(uid, NOW + 3 * D, None);
    t.attendees = vec![person("anna@example.com")];
    let mut alle = f.store.calendar_events_between(0, i64::MAX, false).unwrap();
    alle.push(t.clone());
    cache(&f.store, &alle);
    f.store.calendar_event(&t.key).unwrap().unwrap()
}

/// Blocker 4: der uebergebene Termin hat KEINE Planung, die Zielbesprechung ist aber ueber
/// `meeting_calendar_links` mit einem Termin einer abgelehnten Planung verknuepft: das Tor muss
/// sperren (der Termin darf die Verknuepfung nicht verdecken).
#[test]
fn a_passed_event_does_not_hide_the_calendar_link_of_the_target() {
    let f = fix();
    let (p, id) = aufnahme_mit_planung(&f);
    zustimmen(&f, &p.id, "anna@example.com");
    einwilligung_setzen(&f.store, &widerruf(&p.id, NOW), NOW).unwrap();
    let anderer = fremder_termin(&f, "u-ohne-plan");

    // Der andere Termin allein startet wie bisher.
    assert_eq!(mit_tor(&f.store, Some(&anderer), None, |_| Ok(())), Ok(()));
    // Mit dem Ziel zusammen sperrt die abgelehnte Planung des Ziel-Termins.
    let gestartet = AtomicBool::new(false);
    let r = mit_tor(&f.store, Some(&anderer), Some(&id), |_| {
        gestartet.store(true, Ordering::SeqCst);
        Ok(())
    });
    assert_eq!(r, Err("nur_notizen: abgelehnt".to_string()));
    assert!(!gestartet.load(Ordering::SeqCst), "kein Start");
    // Reihenfolge der Quellen spielt keine Rolle: das Ziel allein sperrt ebenso.
    assert_eq!(
        start_tor(&f.store, None, Some(&id)),
        Err("nur_notizen: abgelehnt".to_string())
    );
    // Stimmen beide zu, startet auch die Kombination.
    zustimmen(&f, &p.id, "bert@example.org");
    assert_eq!(start_tor(&f.store, Some(&anderer), Some(&id)), Ok(()));
}

/// Mehrere Planungen aus verschiedenen Quellen: jede einzelne Sperre sperrt, nur alle zusammen
/// erlauben.
#[test]
fn with_several_plans_from_all_sources_each_single_block_blocks() {
    let f = fix();
    // Planung A: Termin `u1`, an den die Zielbesprechung verknuepft ist.
    let (a, id) = aufnahme_mit_planung(&f);
    // Planung B: eigener Termin `u2`, wird als Termin uebergeben.
    let (b, tb) = {
        let (p, e) = uebergeben(&f.store);
        let mut t = termin("u2", NOW + 4 * D, Some(beschreibung(&e)));
        t.attendees = vec![person("carla@example.com")];
        let mut alle = f.store.calendar_events_between(0, i64::MAX, false).unwrap();
        alle.push(t.clone());
        cache(&f.store, &alle);
        assert!(lauf(&f.store).geaendert >= 1);
        assert_eq!(status(&f.store, &p.id), PlanStatus::Verknuepft);
        (p, f.store.calendar_event(&t.key).unwrap().unwrap())
    };
    // Planung C: fuehrt die Zielbesprechung ausdruecklich (`meeting_plans.meeting_id`).
    let c = plan_anlegen(&f.store, &eingabe(), NOW).unwrap();
    f.store
        .get_connection()
        .unwrap()
        .execute(
            "UPDATE meeting_plans SET meeting_id = ?2 WHERE id = ?1",
            params![c.id, id],
        )
        .unwrap();

    let alle_erlauben = |f: &Fix| start_tor(&f.store, Some(&tb), Some(&id));
    // Nichts zugestimmt: gesperrt.
    assert!(alle_erlauben(&f).is_err());

    // Alle drei Quellen stimmen zu: frei. (C sieht die Anwesenden aller bekannten Termine.)
    zustimmen(&f, &a.id, "anna@example.com");
    zustimmen(&f, &a.id, "bert@example.org");
    zustimmen(&f, &b.id, "carla@example.com");
    for wer in ["anna@example.com", "bert@example.org", "carla@example.com"] {
        zustimmen(&f, &c.id, wer);
    }
    assert_eq!(alle_erlauben(&f), Ok(()));

    // Jede einzelne Ablehnung sperrt, egal aus welcher Quelle sie kommt.
    for (plan, wer) in [
        (&a.id, "bert@example.org"),
        (&b.id, "carla@example.com"),
        (&c.id, "anna@example.com"),
    ] {
        let vorher = einwilligungen(&f.store, plan)
            .unwrap()
            .into_iter()
            .find(|e| e.person == wer)
            .unwrap();
        let abgelehnt = Consent {
            state: ConsentState::Abgelehnt,
            channel: Some(ConsentChannel::MuendlichBeiStart),
            recorded_at: Some(NOW + 9),
            ..vorher.clone()
        };
        einwilligung_setzen(&f.store, &abgelehnt, NOW + 9).unwrap();
        assert_eq!(
            alle_erlauben(&f),
            Err("nur_notizen: abgelehnt".to_string()),
            "Ablehnung in {plan}"
        );
        einwilligung_setzen(&f.store, &vorher, NOW + 10).unwrap();
        assert_eq!(alle_erlauben(&f), Ok(()), "wieder frei nach {plan}");
    }
}

#[test]
fn the_gate_without_an_event_finds_the_plan_through_the_target_link() {
    let f = fix();
    let (p, t) = mit_teilnehmenden(&f, "u1");
    let m = f.store.create_empty_meeting("Ziel", None).unwrap();
    let im_cache = f.store.calendar_event(&t.key).unwrap().unwrap();
    f.store
        .link_meeting_event(&m.id, &im_cache, "prompt", NOW)
        .unwrap();
    let gestartet = AtomicBool::new(false);
    // Innerster Start OHNE Termin (z. B. `meetings_start` in einen verknuepften Eintrag).
    let r = mit_tor(&f.store, None, Some(&m.id), |_| {
        gestartet.store(true, Ordering::SeqCst);
        Ok(())
    });
    assert_eq!(r, Err("nur_notizen: offen".to_string()));
    assert!(!gestartet.load(Ordering::SeqCst));
    zustimmen(&f, &p.id, "anna@example.com");
    zustimmen(&f, &p.id, "bert@example.org");
    assert_eq!(mit_tor(&f.store, None, Some(&m.id), |_| Ok(())), Ok(()));
    // Ohne Termin und ohne Ziel: nichts zu pruefen (freie Aufnahme, wie bisher).
    assert_eq!(mit_tor(&f.store, None, None, |_| Ok(())), Ok(()));
}

#[test]
fn the_gate_with_an_event_decides_before_the_start() {
    let f = fix();
    let (p, t) = mit_teilnehmenden(&f, "u1");
    let gestartet = AtomicBool::new(false);
    let r = mit_tor(&f.store, Some(&t), None, |_| {
        gestartet.store(true, Ordering::SeqCst);
        Ok(())
    });
    assert_eq!(r, Err("nur_notizen: offen".to_string()));
    assert!(!gestartet.load(Ordering::SeqCst));
    einwilligung_setzen(&f.store, &widerruf(&p.id, NOW), NOW).unwrap();
    assert_eq!(
        mit_tor(&f.store, Some(&t), None, |_| Ok(())),
        Err("nur_notizen: abgelehnt".to_string())
    );
}

// --- nachtraegliche Transkription: Neu-Transkription, Import, Enddurchlauf/Fortsetzen ---

/// Eine fertige, einer Planung zugeordnete Aufnahme (Termin `u1`, zwei Teilnehmende).
fn aufnahme_mit_planung(f: &Fix) -> (Plan, String) {
    let (p, t) = mit_teilnehmenden(f, "u1");
    let m = f.store.create_empty_meeting("Aufnahme", None).unwrap();
    f.store
        .set_status(
            &m.id,
            crate::managers::meetings::store::MeetingStatus::Ready,
        )
        .unwrap();
    let im_cache = f.store.calendar_event(&t.key).unwrap().unwrap();
    f.store
        .link_meeting_event(&m.id, &im_cache, "prompt", NOW)
        .unwrap();
    (p, m.id)
}

fn kein_emit() -> crate::managers::meetings::job::EmitFn {
    Arc::new(|_| {})
}

#[test]
fn a_refusal_stops_the_retranscription_before_any_job_or_status_change() {
    use crate::managers::meetings::{job, retranscribe::begin_run};
    let f = fix();
    let (p, id) = aufnahme_mit_planung(&f);
    zustimmen(&f, &p.id, "anna@example.com");
    einwilligung_setzen(&f.store, &widerruf(&p.id, NOW), NOW).unwrap();
    let vorher = f.store.get_meeting(&id).unwrap().unwrap().status;

    let r = begin_run(&f.store, &id, None, kein_emit());
    assert_eq!(r.err(), Some("nur_notizen: abgelehnt".to_string()));
    // Kein Auftrag, kein Status `processing`: Speech-to-Text kann gar nicht anlaufen.
    assert!(!job::global().is_running(&id));
    assert_eq!(f.store.get_meeting(&id).unwrap().unwrap().status, vorher);
}

/// Sperrordnung: ein Auftrag, der unter der Tor-Sperre entstand und dann doch nicht beginnt (hier
/// laesst sich die Marke nicht schreiben: die Besprechung gibt es nicht), meldet sein Ende erst
/// NACH der Sperre. Unter ihr laeuft nur Datenbankarbeit, nie ein Ruf an die Oberflaeche.
#[test]
fn a_run_that_cannot_begin_reports_its_end_outside_the_gate_lock() {
    use crate::managers::meetings::recorder::MeetingEvent;
    use crate::managers::meetings::{job, retranscribe::begin_run};
    let f = fix();
    let id = "lva544-gibt-es-nicht";
    let gemeldet: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
    let g = Arc::clone(&gemeldet);
    let emit: job::EmitFn = Arc::new(move |e| {
        if matches!(e, MeetingEvent::JobEnded { .. }) {
            g.lock().unwrap().push(unter_tor_sperre());
        }
    });
    let r = begin_run(&f.store, id, None, emit);
    assert!(r.is_err(), "ohne Besprechung beginnt kein Lauf");
    assert!(!job::global().is_running(id), "der Auftrag ist wieder frei");
    assert_eq!(
        *gemeldet.lock().unwrap(),
        [false],
        "genau ein Ende, gemeldet ohne Tor-Sperre"
    );
}

#[test]
fn with_all_consents_the_retranscription_begins_and_without_a_plan_nothing_changes() {
    use crate::managers::meetings::{job, retranscribe::begin_run};
    let f = fix();
    let (p, id) = aufnahme_mit_planung(&f);
    zustimmen(&f, &p.id, "anna@example.com");
    zustimmen(&f, &p.id, "bert@example.org");
    {
        let (auftrag, _vorher) = begin_run(&f.store, &id, None, kein_emit()).unwrap();
        assert!(job::global().is_running(&id));
        drop(auftrag);
    }
    assert!(!job::global().is_running(&id));

    // Eine Besprechung ohne zugeordnete Planung: unveraendert.
    let frei = f.store.create_empty_meeting("Frei", None).unwrap();
    f.store
        .set_status(
            &frei.id,
            crate::managers::meetings::store::MeetingStatus::Ready,
        )
        .unwrap();
    let (auftrag, _) = begin_run(&f.store, &frei.id, None, kein_emit()).unwrap();
    drop(auftrag);
}

#[test]
fn a_revocation_after_a_positive_query_blocks_the_retranscription_too() {
    use crate::managers::meetings::retranscribe::begin_run;
    let f = fix();
    let (p, id) = aufnahme_mit_planung(&f);
    zustimmen(&f, &p.id, "anna@example.com");
    zustimmen(&f, &p.id, "bert@example.org");
    let anwesend = vec![
        "anna@example.com".to_string(),
        "bert@example.org".to_string(),
    ];
    assert_eq!(
        start_modus(&f.store, &p.id, &anwesend).unwrap(),
        StartModus::MitTranskription
    );
    einwilligung_setzen(&f.store, &widerruf(&p.id, NOW + 1), NOW + 1).unwrap();
    assert_eq!(
        begin_run(&f.store, &id, None, kein_emit()).err(),
        Some("nur_notizen: abgelehnt".to_string())
    );
}

#[test]
fn an_import_into_a_linked_entry_needs_the_consent_at_every_model_call() {
    // Der Import (`import::run_import`) beginnt mit `Modellarbeit` und `tor_pruefen_besprechung`
    // und schickt danach jeden Versuch eines Blocks durch `modell_lauf`.
    let f = fix();
    let (p, id) = aufnahme_mit_planung(&f);
    let _arbeit = Modellarbeit::beginnen(&id);
    let begonnen = AtomicBool::new(false);
    let block = || {
        modell_lauf(&f.store, &id, |_frei| {
            begonnen.store(true, Ordering::SeqCst);
            Ok(())
        })
    };
    assert_eq!(
        tor_pruefen_besprechung(&f.store, &id),
        Err("nur_notizen: offen".to_string())
    );
    assert_eq!(block(), Err("nur_notizen: offen".to_string()));
    assert!(!begonnen.load(Ordering::SeqCst), "keine Transkription");
    zustimmen(&f, &p.id, "anna@example.com");
    zustimmen(&f, &p.id, "bert@example.org");
    assert_eq!(tor_pruefen_besprechung(&f.store, &id), Ok(()));
    assert_eq!(block(), Ok(()));
    assert!(begonnen.load(Ordering::SeqCst));
    // Ein frischer Import ohne Zuordnung (Datei ohne Zieleintrag) bleibt wie bisher.
    let frei = f.store.create_empty_meeting("Import", None).unwrap();
    let _arbeit_frei = Modellarbeit::beginnen(&frei.id);
    assert_eq!(modell_lauf(&f.store, &frei.id, |_frei| Ok(7)), Ok(7));
}
