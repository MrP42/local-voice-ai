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
    std::fs::remove_file(e.dir.path().join(DATEI)).unwrap();
    let oid = e.store.ordner_verweise().unwrap()[0].id.clone();
    e.store.ordner_projekt_setzen(&oid, None).unwrap();
    let b = e.projekte.gemeinsam_angleichen().await.unwrap();
    assert_eq!((b.projekte_angelegt, b.projekte_verknuepft), (0, 1));
    assert_eq!(e.projekte.projekte().await.unwrap().len(), 1);
}
