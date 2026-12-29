//! lva#1211: eine Projektliste für Gespräche, Vorlesen und Start. Echter `MeetingStore` und echtes
//! Projektverzeichnis in Tempordnern, nur synthetische Namen.

use super::dienst::ProjektDienst;
use super::gemeinsam::{Merkzettel, DATEI};
use super::lokaler_principal;
use super::quellen::{Inhalt, ProdQuellen};
use super::recherche::RechercheStore;
use crate::managers::meetings::search::index::tests::{ready_meeting, tmp_store};
use crate::managers::meetings::store::MeetingStore;
use std::sync::Arc;
use wai_projekte::Klasse;

struct Env {
    dir: tempfile::TempDir,
    _meetings_dir: tempfile::TempDir,
    store: Arc<MeetingStore>,
    projekte: ProjektDienst,
}

async fn env() -> Env {
    super::tls_anbieter();
    let dir = tempfile::tempdir().unwrap();
    let (meetings_dir, store) = tmp_store();
    let store = Arc::new(store);
    let quellen = Arc::new(ProdQuellen::neu(store.clone(), || Ok(Vec::<Inhalt>::new())));
    let rstore = RechercheStore::open(dir.path().join("recherche.db"))
        .await
        .unwrap();
    let projekte = ProjektDienst::open(
        dir.path().join("projekte.db"),
        quellen,
        rstore,
        lokaler_principal(),
    )
    .await
    .unwrap()
    .with_ablage(dir.path());
    Env {
        dir,
        _meetings_dir: meetings_dir,
        store,
        projekte,
    }
}

fn verweise(e: &Env) -> Vec<(String, Option<String>)> {
    let mut v: Vec<_> = e
        .store
        .ordner_verweise()
        .unwrap()
        .into_iter()
        .map(|o| (o.name, o.projekt_id))
        .collect();
    v.sort();
    v
}

/// Patricks Fall: drei Besprechungsordner, kein Projekt.
#[tokio::test]
async fn drei_ordner_ohne_projekt_bekommen_je_ein_projekt_und_ein_zweiter_lauf_aendert_nichts() {
    let e = env().await;
    let m = ready_meeting(&e.store, "Auftakt", 1_750_000_000).id;
    let mut ordner = Vec::new();
    for name in ["Seminar Alpha", "Kunde Beta", "Intern Gamma"] {
        ordner.push(e.store.folder_save(None, name, None).unwrap().id);
    }
    e.store
        .set_meeting_folders(&m, std::slice::from_ref(&ordner[0]))
        .unwrap();
    assert!(e.projekte.projekte().await.unwrap().is_empty());

    let b = e.projekte.gemeinsam_angleichen().await.unwrap();
    assert_eq!((b.projekte_angelegt, b.ordner_angelegt), (3, 0));
    let liste = e.projekte.projekte().await.unwrap();
    assert_eq!(liste.len(), 3);
    // Strengste Klasse der Besprechungen: der Schutz wird nicht gelockert.
    assert!(liste.iter().all(|p| p.data_class == "PERSONAL"));
    let mut titel: Vec<_> = liste.iter().map(|p| p.title.clone()).collect();
    titel.sort();
    assert_eq!(titel, ["Intern Gamma", "Kunde Beta", "Seminar Alpha"]);
    // Jeder Ordner zeigt auf das Projekt seines Namens.
    for (name, id) in verweise(&e) {
        let p = liste.iter().find(|p| Some(&p.id) == id.as_ref()).unwrap();
        assert_eq!(p.title, name);
    }
    // Die Besprechung ist dem Projekt als Verweis zugeordnet, nichts wurde verschoben.
    let alpha = liste.iter().find(|p| p.title == "Seminar Alpha").unwrap();
    let eintraege = e.projekte.eintraege(&alpha.id).await.unwrap();
    assert_eq!(eintraege.len(), 1);
    assert_eq!(e.store.besprechungen_kurz().unwrap().len(), 1);
    assert_eq!(e.store.besprechungen_im_ordner(&ordner[0]).unwrap(), [m]);

    // Wiederholbar: kein Doppel, keine neuen Ordner.
    let vorher = verweise(&e);
    let b = e.projekte.gemeinsam_angleichen().await.unwrap();
    assert!(!b.geaendert(), "{b:?}");
    assert_eq!(e.projekte.projekte().await.unwrap().len(), 3);
    assert_eq!(verweise(&e), vorher);
    let zettel = Merkzettel::lesen(&e.dir.path().join(DATEI)).unwrap();
    assert_eq!((zettel.ordner.len(), zettel.projekte.len()), (3, 3));
}

#[tokio::test]
async fn projekt_aus_vorlesen_bekommt_einen_ordner_und_geloeschtes_kommt_nicht_wieder() {
    let e = env().await;
    let p = e
        .projekte
        .anlegen("Lesekreis", Klasse::Personal, false)
        .await
        .unwrap();
    let b = e.projekte.gemeinsam_angleichen().await.unwrap();
    assert_eq!((b.projekte_angelegt, b.ordner_angelegt), (0, 1));
    assert_eq!(
        verweise(&e),
        [("Lesekreis".to_string(), Some(p.id.clone()))]
    );

    // Ordner in „Gespräche“ gelöscht: der nächste Lauf legt ihn nicht wieder an.
    let oid = e.store.ordner_verweise().unwrap()[0].id.clone();
    e.store.folder_delete(&oid).unwrap();
    let b = e.projekte.gemeinsam_angleichen().await.unwrap();
    assert!(!b.geaendert(), "{b:?}");
    assert!(verweise(&e).is_empty());
    assert_eq!(e.projekte.projekte().await.unwrap().len(), 1);
}

#[tokio::test]
async fn geloeschtes_projekt_kommt_nicht_wieder_und_der_ordner_bleibt() {
    let e = env().await;
    e.store.folder_save(None, "Kunde Beta", None).unwrap();
    e.projekte.gemeinsam_angleichen().await.unwrap();
    let id = e.projekte.projekte().await.unwrap()[0].id.clone();
    e.projekte.loeschen(&id).await.unwrap();
    let b = e.projekte.gemeinsam_angleichen().await.unwrap();
    assert!(!b.geaendert(), "{b:?}");
    assert!(e.projekte.projekte().await.unwrap().is_empty());
    assert_eq!(verweise(&e), [("Kunde Beta".to_string(), None)]);
}

#[tokio::test]
async fn gleichnamiges_freies_projekt_wird_verknuepft_statt_verdoppelt() {
    let e = env().await;
    let p = e
        .projekte
        .anlegen("kunde beta", Klasse::Personal, false)
        .await
        .unwrap();
    e.store.folder_save(None, "Kunde Beta", None).unwrap();
    let b = e.projekte.gemeinsam_angleichen().await.unwrap();
    assert_eq!(
        (
            b.projekte_angelegt,
            b.projekte_verknuepft,
            b.ordner_angelegt
        ),
        (0, 1, 0)
    );
    assert_eq!(e.projekte.projekte().await.unwrap().len(), 1);
    assert_eq!(verweise(&e), [("Kunde Beta".to_string(), Some(p.id))]);
}

/// Bricht ein Lauf nach dem Anlegen ab (Merkzettel fehlt), findet der nächste das Projekt über den
/// Namen und legt kein zweites an.
#[tokio::test]
async fn ohne_merkzettel_entsteht_kein_doppel() {
    let e = env().await;
    e.store.folder_save(None, "Seminar Alpha", None).unwrap();
    e.projekte.gemeinsam_angleichen().await.unwrap();
    ohne_zettel(&e);
    let oid = e.store.ordner_verweise().unwrap()[0].id.clone();
    e.store.ordner_projekt_setzen(&oid, None).unwrap();
    let b = e.projekte.gemeinsam_angleichen().await.unwrap();
    assert_eq!((b.projekte_angelegt, b.projekte_verknuepft), (0, 1));
    assert_eq!(e.projekte.projekte().await.unwrap().len(), 1);
}

/// Zettel samt Sicherungskopie weg: so steht es nach einem Abbruch vor dem ersten Schreiben.
fn ohne_zettel(e: &Env) {
    let pfad = e.dir.path().join(DATEI);
    let _ = std::fs::remove_file(&pfad);
    let _ = std::fs::remove_file(super::gemeinsam::sicherung(&pfad));
}

/// Ein vorhandener Verweis wird nie überschrieben: weder auf ein archiviertes noch auf ein Projekt
/// anderen Namens, auch ohne Merkzettel nicht.
#[tokio::test]
async fn vorhandene_verweise_bleiben_auch_archivierte() {
    let e = env().await;
    let alt = e
        .projekte
        .anlegen("Altprojekt", Klasse::Personal, false)
        .await
        .unwrap();
    let anders = e
        .projekte
        .anlegen("Anderer Name", Klasse::Personal, false)
        .await
        .unwrap();
    let o1 = e.store.folder_save(None, "Archivordner", None).unwrap().id;
    let o2 = e.store.folder_save(None, "Fremdordner", None).unwrap().id;
    e.store.ordner_projekt_setzen(&o1, Some(&alt.id)).unwrap();
    e.store
        .ordner_projekt_setzen(&o2, Some(&anders.id))
        .unwrap();
    e.projekte.archivieren_fuer_test(&alt.id).await.unwrap();
    ohne_zettel(&e);

    let b = e.projekte.gemeinsam_angleichen().await.unwrap();
    assert_eq!(
        (
            b.projekte_angelegt,
            b.projekte_verknuepft,
            b.ordner_angelegt
        ),
        (0, 0, 0),
        "{b:?}"
    );
    assert_eq!(
        verweise(&e),
        [
            ("Archivordner".to_string(), Some(alt.id.clone())),
            ("Fremdordner".to_string(), Some(anders.id.clone())),
        ]
    );
}

/// Projekte schwächerer Klasse als die Besprechungen werden weder verknüpft noch bekommen sie einen
/// Ordner; mehrdeutige Namen bleiben offen statt zu raten.
#[tokio::test]
async fn schwaechere_klasse_und_mehrdeutige_namen_bleiben_offen() {
    let e = env().await;
    let schwach = e
        .projekte
        .anlegen("Kunde Beta", Klasse::Internal, false)
        .await
        .unwrap();
    e.projekte
        .anlegen("Nur intern", Klasse::Internal, false)
        .await
        .unwrap();
    for _ in 0..2 {
        e.projekte
            .anlegen("Doppelt", Klasse::Personal, false)
            .await
            .unwrap();
    }
    e.store.folder_save(None, "Kunde Beta", None).unwrap();
    e.store.folder_save(None, "Doppelt", None).unwrap();

    let b = e.projekte.gemeinsam_angleichen().await.unwrap();
    assert_eq!(
        (
            b.projekte_angelegt,
            b.projekte_verknuepft,
            b.ordner_angelegt
        ),
        (0, 0, 0),
        "{b:?}"
    );
    assert!(b.offen >= 3, "{b:?}");
    assert_eq!(e.projekte.projekte().await.unwrap().len(), 4);
    assert_eq!(
        verweise(&e),
        [
            ("Doppelt".to_string(), None),
            ("Kunde Beta".to_string(), None)
        ]
    );
    assert!(e.projekte.eintraege(&schwach.id).await.unwrap().is_empty());
    // Offenes wird nicht als erledigt gemerkt: ein zweiter Lauf ändert ebenfalls nichts.
    let b = e.projekte.gemeinsam_angleichen().await.unwrap();
    assert!(!b.geaendert(), "{b:?}");
}

/// Abbruch nach dem Setzen des Verweises, vor der Zuordnung und vor dem Merkzettel: der nächste Lauf
/// ordnet die Besprechung zu und hängt nichts um.
#[tokio::test]
async fn abbruch_nach_dem_verweis_ordnet_beim_naechsten_lauf_zu() {
    let e = env().await;
    let p = e
        .projekte
        .anlegen("Seminar Alpha", Klasse::Personal, false)
        .await
        .unwrap();
    let o = e.store.folder_save(None, "Seminar Alpha", None).unwrap().id;
    let m = ready_meeting(&e.store, "Auftakt", 1_750_000_000).id;
    e.store
        .set_meeting_folders(&m, std::slice::from_ref(&o))
        .unwrap();
    e.store.ordner_projekt_setzen(&o, Some(&p.id)).unwrap();
    assert!(e.projekte.eintraege(&p.id).await.unwrap().is_empty());

    e.projekte.gemeinsam_angleichen().await.unwrap();
    assert_eq!(e.projekte.eintraege(&p.id).await.unwrap().len(), 1);
    assert_eq!(e.projekte.projekte().await.unwrap().len(), 1);
    assert_eq!(verweise(&e), [("Seminar Alpha".to_string(), Some(p.id))]);
    let zettel = Merkzettel::lesen(&e.dir.path().join(DATEI)).unwrap();
    assert!(zettel.ordner.contains(&o));
}

/// Abbruch nach dem Anlegen des Ordners für ein Projekt, vor dem Verweis: der nächste Lauf verknüpft
/// genau diesen Ordner, es entsteht kein zweiter Ordner und kein zweites Projekt.
#[tokio::test]
async fn abbruch_nach_ordneranlage_verknuepft_ohne_doppel() {
    let e = env().await;
    let p = e
        .projekte
        .anlegen("Lesekreis", Klasse::Personal, false)
        .await
        .unwrap();
    e.store.folder_save(None, "Lesekreis", None).unwrap();
    for _ in 0..2 {
        e.projekte.gemeinsam_angleichen().await.unwrap();
    }
    assert_eq!(verweise(&e), [("Lesekreis".to_string(), Some(p.id))]);
    assert_eq!(e.projekte.projekte().await.unwrap().len(), 1);
}

/// Projekttitel, die nicht unverkürzt als Ordnername passen, bekommen keinen Ordner (sonst fände ein
/// Wiederanlauf ihn nicht und legte ein Doppel an).
#[tokio::test]
async fn zu_langer_titel_bekommt_keinen_ordner() {
    let e = env().await;
    e.projekte
        .anlegen(&"L".repeat(61), Klasse::Personal, false)
        .await
        .unwrap();
    let b = e.projekte.gemeinsam_angleichen().await.unwrap();
    assert_eq!((b.ordner_angelegt, b.offen), (0, 1));
    assert!(verweise(&e).is_empty());
}

/// Der automatische Lauf ordnet nur zu; die allgemeine Bereinigung verwaister Einträge läuft dort nicht.
#[test]
fn angleich_bereinigt_nicht_allgemein() {
    let q = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/projekte/dienst.rs"),
    )
    .unwrap()
    .replace("\r\n", "\n");
    let start = q.find("pub async fn gemeinsam_angleichen(").unwrap();
    let rest = &q[start..];
    let rumpf = &rest[..rest.find("\n    }\n").unwrap()];
    assert!(!rumpf.contains("abgleich_ohne_sperre"));
    assert!(!rumpf.contains("sync_ohne_sperre(&id, true)"));
    assert!(rumpf.contains("sync_ohne_sperre(&id, false)"));
}

/// Ein Verweis auf ein unbekanntes Projekt (etwa nach abgebrochenem Löschen) bleibt offen: nichts wird
/// überschrieben oder neu angelegt.
#[tokio::test]
async fn verweis_auf_unbekanntes_projekt_bleibt_offen() {
    let e = env().await;
    let o = e.store.folder_save(None, "Kunde Beta", None).unwrap().id;
    let fremd = "01JZZZZZZZZZZZZZZZZZZZZZZZ";
    e.store.ordner_projekt_setzen(&o, Some(fremd)).unwrap();
    let b = e.projekte.gemeinsam_angleichen().await.unwrap();
    assert_eq!((b.projekte_angelegt, b.offen), (0, 1), "{b:?}");
    assert!(e.projekte.projekte().await.unwrap().is_empty());
    assert_eq!(
        verweise(&e),
        [("Kunde Beta".to_string(), Some(fremd.to_string()))]
    );
}

/// Unterordner werden nicht über den Namen verknüpft oder angelegt.
#[tokio::test]
async fn unterordner_bleiben_offen() {
    let e = env().await;
    let oben = e.store.folder_save(None, "Oben", None).unwrap().id;
    let unten = e.store.folder_save(None, "Unten", None).unwrap().id;
    e.store
        .get_connection()
        .unwrap()
        .execute(
            "UPDATE meeting_folders SET parent_id = ?1 WHERE id = ?2",
            [&oben, &unten],
        )
        .unwrap();
    let b = e.projekte.gemeinsam_angleichen().await.unwrap();
    assert_eq!((b.projekte_angelegt, b.offen), (1, 1), "{b:?}");
    let titel: Vec<_> = e
        .projekte
        .projekte()
        .await
        .unwrap()
        .into_iter()
        .map(|p| p.title)
        .collect();
    assert_eq!(titel, ["Oben"]);
}

/// Werden Besprechungen übersprungen (Klasse über dem Projekt), gilt der Ordner nicht als erledigt.
#[tokio::test]
async fn teilzuordnung_laesst_den_ordner_offen() {
    let e = env().await;
    let p = e
        .projekte
        .anlegen("Intern", Klasse::Internal, false)
        .await
        .unwrap();
    let o = e.store.folder_save(None, "Teamrunde", None).unwrap().id;
    let m = ready_meeting(&e.store, "Runde", 1_750_000_000).id;
    e.store
        .set_meeting_folders(&m, std::slice::from_ref(&o))
        .unwrap();
    e.store.ordner_projekt_setzen(&o, Some(&p.id)).unwrap();
    let b = e.projekte.gemeinsam_angleichen().await.unwrap();
    assert!(b.offen >= 1, "{b:?}");
    let zettel = Merkzettel::lesen(&e.dir.path().join(DATEI)).unwrap();
    assert!(!zettel.ordner.contains(&o));
    assert_eq!(verweise(&e), [("Teamrunde".to_string(), Some(p.id))]);
    assert_eq!(e.store.besprechungen_im_ordner(&o).unwrap(), [m]);
}

/// Zwei gleichnamige Projekte ohne Ordner: keins bekommt automatisch einen Ordner.
#[tokio::test]
async fn zwei_gleichnamige_projekte_ohne_ordner_bleiben_offen() {
    let e = env().await;
    for _ in 0..2 {
        e.projekte
            .anlegen("Lesekreis", Klasse::Personal, false)
            .await
            .unwrap();
    }
    let b = e.projekte.gemeinsam_angleichen().await.unwrap();
    assert_eq!((b.ordner_angelegt, b.offen), (0, 2), "{b:?}");
    assert!(verweise(&e).is_empty());
}

/// Fehlt der Zettel, gilt die Sicherungskopie: ein gelöschter Ordner kommt nicht wieder, und keine
/// Besprechung geht verloren.
#[tokio::test]
async fn fehlender_zettel_nimmt_die_sicherung_und_verliert_nichts() {
    let e = env().await;
    let m = ready_meeting(&e.store, "Auftakt", 1_750_000_000).id;
    let o = e.store.folder_save(None, "Seminar Alpha", None).unwrap().id;
    e.store
        .set_meeting_folders(&m, std::slice::from_ref(&o))
        .unwrap();
    e.projekte
        .anlegen("Lesekreis", Klasse::Personal, false)
        .await
        .unwrap();
    e.projekte.gemeinsam_angleichen().await.unwrap();
    let lese = e
        .store
        .ordner_verweise()
        .unwrap()
        .into_iter()
        .find(|x| x.name == "Lesekreis")
        .unwrap()
        .id;
    e.store.folder_delete(&lese).unwrap();
    std::fs::remove_file(e.dir.path().join(DATEI)).unwrap();

    let b = e.projekte.gemeinsam_angleichen().await.unwrap();
    assert!(!b.geaendert(), "{b:?}");
    assert_eq!(verweise(&e).len(), 1);
    assert_eq!(e.projekte.projekte().await.unwrap().len(), 2);
    assert_eq!(e.store.besprechungen_kurz().unwrap().len(), 1);
    assert_eq!(e.store.besprechungen_im_ordner(&o).unwrap(), [m]);
}

/// lva#1242: Umbenennen aus der Vorlesen-Leiste hält beide Seiten gleich, mit den Namensregeln aus
/// „Gespräche“; Ordnerfarbe und bestätigte Anweisungen bleiben.
#[tokio::test]
async fn umbenennen_wirkt_auf_projekt_und_ordner_und_behaelt_farbe_und_bestaetigung() {
    let e = env().await;
    let ordner = e
        .store
        .folder_save(None, "Kunde Beta", Some("#498205"))
        .unwrap();
    e.projekte.gemeinsam_angleichen().await.unwrap();
    let p = e.projekte.projekte().await.unwrap().remove(0);
    let p = e
        .projekte
        .einstellungen(&p.id, "Kunde Beta", "Kurz antworten.", false, &p.revision)
        .await
        .unwrap();
    assert!(p.instructions_confirmed);

    let neu = e
        .projekte
        .umbenennen(&p.id, "  Kunde Delta ")
        .await
        .unwrap();
    assert_eq!(neu.title, "Kunde Delta");
    assert_eq!(neu.instructions.as_deref(), Some("Kurz antworten."));
    assert!(neu.instructions_confirmed, "Umbenennen hebt nichts auf");
    assert_eq!(
        verweise(&e),
        [("Kunde Delta".to_string(), Some(p.id.clone()))]
    );
    let f = e.store.folders_list().unwrap().remove(0);
    assert_eq!((f.id, f.color.as_deref()), (ordner.id, Some("#498205")));
    // Der Angleich legt danach nichts doppelt an.
    assert!(!e.projekte.gemeinsam_angleichen().await.unwrap().geaendert());
}

#[tokio::test]
async fn umbenennen_weist_vergebene_und_ungueltige_namen_ab_ohne_etwas_zu_aendern() {
    let e = env().await;
    e.store.folder_save(None, "Kunde Beta", None).unwrap();
    e.store.folder_save(None, "Intern Gamma", None).unwrap();
    e.projekte.gemeinsam_angleichen().await.unwrap();
    // Ein Projekt ohne Ordner (schwächere Klasse) zählt als vergebener Name.
    e.projekte
        .anlegen("Lesekreis", Klasse::Internal, false)
        .await
        .unwrap();
    let liste = e.projekte.projekte().await.unwrap();
    let beta = liste.iter().find(|p| p.title == "Kunde Beta").unwrap();
    let vorher = verweise(&e);
    let zu_lang = "x".repeat(61);
    for (name, code) in [
        ("intern gamma", "folder_name_taken"),
        ("LESEKREIS", "folder_name_taken"),
        ("   ", "folder_name_invalid"),
        (zu_lang.as_str(), "folder_name_invalid"),
    ] {
        let f = e.projekte.umbenennen(&beta.id, name).await.unwrap_err();
        assert_eq!(f.code, code, "{name}");
    }
    assert_eq!(verweise(&e), vorher);
    assert_eq!(
        e.projekte.projekt(&beta.id).await.unwrap().title,
        "Kunde Beta"
    );
}

#[tokio::test]
async fn umbenennen_ohne_ordner_aendert_nur_das_projekt() {
    let e = env().await;
    let p = e
        .projekte
        .anlegen("Lesekreis", Klasse::Internal, false)
        .await
        .unwrap();
    let neu = e.projekte.umbenennen(&p.id, "Lesezirkel").await.unwrap();
    assert_eq!(neu.title, "Lesezirkel");
    assert!(verweise(&e).is_empty());
}

async fn namenspaar() -> (Env, String, String) {
    let e = env().await;
    let o = e.store.folder_save(None, "Alt", Some("#498205")).unwrap();
    e.projekte.gemeinsam_angleichen().await.unwrap();
    let p = e.projekte.projekte().await.unwrap().remove(0);
    (e, p.id, o.id)
}

fn journal(e: &Env, id: &str) -> std::path::PathBuf {
    e.dir.path().join(format!("umbenennung-{id}.json"))
}

async fn neu_oeffnen(e: &Env) -> ProjektDienst {
    let quellen = Arc::new(ProdQuellen::neu(e.store.clone(), || Ok(Vec::new())));
    let rstore = RechercheStore::open(e.dir.path().join("recherche.db"))
        .await
        .unwrap();
    ProjektDienst::open(
        e.dir.path().join("projekte.db"),
        quellen,
        rstore,
        lokaler_principal(),
    )
    .await
    .unwrap()
    .with_ablage(e.dir.path())
}

async fn abbruch(e: &mut Env, id: &str, stelle: &'static str) {
    e.projekte.umbenennungsschritt = Some(Box::new(move |schritt| {
        if schritt == stelle {
            return Err(super::Fehler::speicher("Abbruch"));
        }
        Ok(())
    }));
    assert!(e.projekte.umbenennen(id, "Neu").await.is_err());
    assert!(journal(e, id).is_file());
}

#[tokio::test]
async fn wiederanlauf_an_jeder_schreibgrenze() {
    for (stelle, projekt, ordner) in [
        ("journal", "Alt", "Alt"),
        ("ordner", "Alt", "Neu"),
        ("projekt", "Neu", "Neu"),
    ] {
        let (mut e, id, _) = namenspaar().await;
        abbruch(&mut e, &id, stelle).await;
        let p = e.projekte.projekt(&id).await.unwrap();
        assert_eq!(p.title, projekt);
        assert_eq!(verweise(&e)[0].0, ordner);
        let d = neu_oeffnen(&e).await;
        let danach = d.projekt(&id).await.unwrap();
        assert_eq!(danach.title, "Neu");
        let erwartet = if projekt == "Alt" {
            p.revision + 1
        } else {
            p.revision
        };
        assert_eq!(danach.revision, erwartet);
        assert_eq!(verweise(&e), [("Neu".into(), Some(id.clone()))]);
        assert!(!journal(&e, &id).exists());
        assert!(d.umbenennungskonflikte().await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn wiederanlauf_nur_ordner_fehlt() {
    let (mut e, id, oid) = namenspaar().await;
    abbruch(&mut e, &id, "projekt").await;
    e.store.folder_save(Some(&oid), "Alt", None).unwrap();
    let p = e.projekte.projekt(&id).await.unwrap();
    let d = neu_oeffnen(&e).await;
    assert_eq!(d.projekt(&id).await.unwrap().revision, p.revision);
    assert_eq!(verweise(&e)[0].0, "Neu");
    assert!(!journal(&e, &id).exists());
}

#[tokio::test]
async fn beschaedigtes_journal_bleibt_ohne_schreibzugriff_sichtbar() {
    for zerstoert in [true, false] {
        let (mut e, id, _) = namenspaar().await;
        abbruch(&mut e, &id, "journal").await;
        let pfad = journal(&e, &id);
        let roh = std::fs::read_to_string(&pfad).unwrap();
        let kaputt = if zerstoert {
            "{".to_owned()
        } else {
            roh.replace("Neu", "Falsch")
        };
        std::fs::write(&pfad, &kaputt).unwrap();
        let d = neu_oeffnen(&e).await;
        assert_eq!(d.projekt(&id).await.unwrap().title, "Alt");
        assert_eq!(verweise(&e)[0].0, "Alt");
        let k = d.umbenennungskonflikte().await.unwrap().remove(0);
        assert!(k.beschaedigt);
        assert_eq!(k.projekt_id, id);
        assert!(k.alt.is_none() && k.neu.is_none());
        assert!(d
            .umbenennung_klaeren(&id, "Alt", "Alt", "Neu")
            .await
            .is_err());
        assert_eq!(std::fs::read_to_string(pfad).unwrap(), kaputt);
    }
}

#[tokio::test]
async fn dritter_name_auf_jeder_seite_nur_mit_ausdruecklicher_wahl() {
    for projekt in [true, false] {
        let (mut e, id, oid) = namenspaar().await;
        abbruch(&mut e, &id, "ordner").await;
        let (p, o, ziel) = if projekt {
            let rev = e.projekte.projekt(&id).await.unwrap().revision.to_string();
            e.projekte
                .einstellungen(&id, "Dritter", "", false, &rev)
                .await
                .unwrap();
            ("Dritter", "Neu", "Alt")
        } else {
            e.store.folder_save(Some(&oid), "Dritter", None).unwrap();
            ("Alt", "Dritter", "Neu")
        };
        let d = neu_oeffnen(&e).await;
        assert_eq!(d.projekt(&id).await.unwrap().title, p);
        assert_eq!(verweise(&e)[0].0, o);
        let k = d.umbenennungskonflikte().await.unwrap().remove(0);
        assert_eq!(k.projekt_id, id);
        assert_eq!(k.projekt_name.as_deref(), Some(p));
        assert_eq!(k.ordner_name.as_deref(), Some(o));
        assert_eq!(k.alt.as_deref(), Some("Alt"));
        assert_eq!(k.neu.as_deref(), Some("Neu"));
        assert!(d.umbenennung_klaeren(&id, p, o, "Fremd").await.is_err());
        assert!(d
            .umbenennung_klaeren(&id, p, "Veraltet", ziel)
            .await
            .is_err());
        d.umbenennung_klaeren(&id, p, o, ziel).await.unwrap();
        assert_eq!(d.projekt(&id).await.unwrap().title, ziel);
        assert_eq!(verweise(&e)[0].0, ziel);
        assert!(!journal(&e, &id).exists());
    }
}

fn projektfehler(e: &Env) {
    let conn = rusqlite::Connection::open(e.dir.path().join("projekte.db")).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER fehler BEFORE UPDATE OF title ON projekte
         BEGIN SELECT RAISE(ABORT, 'Testfehler'); END;",
    )
    .unwrap();
}

#[tokio::test]
async fn projektfehler_nach_ordner_commit_nimmt_nur_namen_zurueck() {
    let (mut e, id, oid) = namenspaar().await;
    projektfehler(&e);
    let store = e.store.clone();
    e.projekte.umbenennungsschritt = Some(Box::new(move |schritt| {
        if schritt == "ordner" {
            assert_eq!(store.folders_list().unwrap()[0].name, "Neu");
            store
                .folder_save(Some(&oid), "Neu", Some("#334455"))
                .unwrap();
        }
        Ok(())
    }));
    assert!(e.projekte.umbenennen(&id, "Neu").await.is_err());
    assert_eq!(e.projekte.projekt(&id).await.unwrap().title, "Alt");
    let o = e.store.folders_list().unwrap().remove(0);
    assert_eq!(o.name, "Alt");
    assert_eq!(o.color.as_deref(), Some("#334455"));
    assert!(!journal(&e, &id).exists());
}

#[tokio::test]
async fn gespraeche_wechsel_vor_ruecknahme_bleibt_konflikt() {
    for verweis in [false, true] {
        let (mut e, id, oid) = namenspaar().await;
        projektfehler(&e);
        let store = e.store.clone();
        e.projekte.umbenennungsschritt = Some(Box::new(move |schritt| {
            if schritt == "ordner" {
                if verweis {
                    store.ordner_projekt_setzen(&oid, None).unwrap();
                } else {
                    store
                        .folder_save(Some(&oid), "Dritter", Some("#334455"))
                        .unwrap();
                }
            }
            Ok(())
        }));
        let err = e.projekte.umbenennen(&id, "Neu").await.unwrap_err();
        assert_eq!(err.code, "projekte.conflict");
        assert_eq!(e.projekte.projekt(&id).await.unwrap().title, "Alt");
        let d = neu_oeffnen(&e).await;
        assert_eq!(d.umbenennungskonflikte().await.unwrap().len(), 1);
        ohne_zettel(&e);
        d.gemeinsam_angleichen().await.unwrap();
        assert_eq!(d.projekte().await.unwrap().len(), 1);
        if verweis {
            assert_eq!(verweise(&e), [("Neu".into(), None)]);
        } else {
            assert_eq!(verweise(&e), [("Dritter".into(), Some(id))]);
            assert_eq!(
                e.store.folders_list().unwrap()[0].color.as_deref(),
                Some("#334455")
            );
        }
    }
}

#[tokio::test]
async fn gespraeche_wechsel_vor_ordnerschreiben_verhindert_aenderung() {
    for verweis in [false, true] {
        let (mut e, id, oid) = namenspaar().await;
        let store = e.store.clone();
        e.projekte.umbenennungsschritt = Some(Box::new(move |schritt| {
            if schritt == "journal" {
                if verweis {
                    store.ordner_projekt_setzen(&oid, None).unwrap();
                } else {
                    store
                        .folder_save(Some(&oid), "Dritter", Some("#334455"))
                        .unwrap();
                }
            }
            Ok(())
        }));
        let err = e.projekte.umbenennen(&id, "Neu").await.unwrap_err();
        assert_eq!(err.code, "projekte.conflict");
        assert_eq!(e.projekte.projekt(&id).await.unwrap().title, "Alt");
        let o = e.store.folders_list().unwrap().remove(0);
        if verweis {
            assert_eq!(o.name, "Alt");
            assert!(o.projekt_id.is_none());
        } else {
            assert_eq!(o.name, "Dritter");
            assert_eq!(o.color.as_deref(), Some("#334455"));
        }
        assert_eq!(e.projekte.umbenennungskonflikte().await.unwrap().len(), 1);
    }
}

#[tokio::test]
async fn farbwechsel_vor_ordnerschreiben_bleibt_erhalten() {
    let (mut e, id, oid) = namenspaar().await;
    let store = e.store.clone();
    e.projekte.umbenennungsschritt = Some(Box::new(move |schritt| {
        if schritt == "journal" {
            store
                .folder_save(Some(&oid), "Alt", Some("#334455"))
                .unwrap();
        }
        Ok(())
    }));
    e.projekte.umbenennen(&id, "Neu").await.unwrap();
    let o = e.store.folders_list().unwrap().remove(0);
    assert_eq!(o.name, "Neu");
    assert_eq!(o.color.as_deref(), Some("#334455"));
}

#[tokio::test]
async fn archiviertes_projekt_schreibt_keinen_ordner() {
    let (e, id, _) = namenspaar().await;
    e.projekte.archivieren_fuer_test(&id).await.unwrap();
    e.store
        .get_connection()
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER fehler BEFORE UPDATE ON meeting_folders
         BEGIN SELECT RAISE(ABORT, 'Kein Ordnerschreiben erlaubt'); END;",
        )
        .unwrap();
    let err = e.projekte.umbenennen(&id, "Neu").await.unwrap_err();
    assert_eq!(err.code, "projekte.archived");
    assert_eq!(verweise(&e)[0].0, "Alt");
    assert!(!journal(&e, &id).exists());
}
