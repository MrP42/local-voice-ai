//! A1 mit echten lokalen Beständen und erfundenen Daten.

use super::tests_p4c::{env_mit_ablage, projekt, Env};
use crate::ablage::speicher::{
    Ablage, AblageArt, AblageEinstellungen, AblageKollisionswahl, AblageOrdner, Eingang,
    OrdnerVorschau, Schritt, ABBRUCH, JOURNAL,
};
use crate::ablage::{freigabe, neue_id, PRAEFIX_ORDNER};
use crate::sync::ablage::Teilnahme;
use std::fs;
use wai_projekte::{Aenderung, Klasse};

fn ablage(e: &Env) -> Ablage {
    Ablage::neu(e.ablage_dir.clone())
}

async fn wurzel(e: &Env, p: &str) -> AblageOrdner {
    let sicht = e.dienst.ablage_sicht().await.unwrap();
    assert!(!sicht.projektordner_unklar);
    let mut treffer = sicht
        .ordner
        .into_iter()
        .filter(|o| o.projekt.as_ref().is_some_and(|b| b.id == p));
    let o = treffer.next().unwrap();
    assert!(treffer.next().is_none());
    assert!(o.eltern.is_none() && o.nur_geraet);
    o
}

async fn stand(e: &Env, p: &str) -> String {
    match e.dienst.projekt_ordner_vorschau(p).await {
        OrdnerVorschau::Bereit { stand, .. } => stand,
        OrdnerVorschau::Unklar => panic!("Vorschau fehlt"),
    }
}

fn datei(e: &Env, ordner: &str, name: &str, wahl: Option<AblageKollisionswahl>) -> String {
    let quelle = e.ablage_dir.parent().unwrap().join(name);
    fs::write(&quelle, b"Probe").unwrap();
    ablage(e).importieren(&quelle, ordner, wahl).unwrap()[0]
        .dat
        .clone()
        .unwrap()
}

#[tokio::test]
async fn kontext_schuetzt_datei_bis_zum_setzen() {
    use super::dienst::VOR_KONTEXT_SETZEN;
    use crate::ablage::zusammenfuehren::Klasse as AblageKlasse;
    use wai_projekte::ZugeordnetDurch;

    let e = env_mit_ablage().await;
    let p = projekt(&e, Klasse::Internal).await;
    let dat = datei(&e, &wurzel(&e, &p).await.id, "Probe.txt", None);
    let d = &e.dienst;
    d.ablage_zuordnen(
        &p,
        &dat,
        "Probe",
        AblageKlasse::Internal,
        ZugeordnetDurch::Automation,
    )
    .await
    .unwrap();
    let eintrag = d.eintraege(&p).await.unwrap().remove(0).id;
    let a = ablage(&e);
    let versuch = ablage(&e);
    let id = dat.clone();
    let (signal, ergebnis) = tokio::sync::oneshot::channel();
    let haken: Box<dyn FnOnce() + Send> = Box::new(move || {
        // Genau nach dem Lesen des Mitglieds versucht ein anderer Vorgang,
        // die Datei zu verschieben. Ohne Schutz gelingt das vor dem Setzen.
        let frei = crate::ablage::versuchen().is_some();
        if frei {
            versuch.in_papierkorb(AblageArt::Datei, &id).unwrap();
        }
        signal.send(frei).unwrap();
    });
    let stand = VOR_KONTEXT_SETZEN
        .scope(
            std::cell::RefCell::new(Some(haken)),
            d.kontext_schalten(&p, &eintrag, true, None, None),
        )
        .await
        .unwrap();
    assert!(!ergebnis.await.unwrap());
    assert!(stand.rows.iter().any(|z| z.id == eintrag && z.on));

    d.kontext_schalten(&p, &eintrag, false, None, None)
        .await
        .unwrap();
    a.in_papierkorb(AblageArt::Datei, &dat).unwrap();
    assert!(d
        .kontext_schalten(&p, &eintrag, true, None, None)
        .await
        .is_err());
    assert!(!d
        .kontext_uebersicht(&p)
        .await
        .unwrap()
        .rows
        .iter()
        .any(|z| z.on));
}

#[tokio::test]
async fn a1_1_zwei_starts_und_fenster() {
    let e = env_mit_ablage().await;
    let d = &e.dienst;
    let p = d
        .verzeichnis()
        .projekt_anlegen(
            &super::lokaler_principal(),
            wai_projekte::NeuesProjekt::neu("Probe", Klasse::Internal),
        )
        .await
        .unwrap()
        .id;
    let mut erste: Option<String> = None;
    for _ in 0..2 {
        let tor = std::sync::Arc::new(std::sync::Barrier::new(2));
        let fenster = || {
            let tor = tor.clone();
            let projekt = std::sync::Arc::clone(d);
            tokio::task::spawn_blocking(move || {
                let handle = tokio::runtime::Handle::current();
                tor.wait();
                handle.block_on(projekt.projektordner_angleichen()).unwrap();
            })
        };
        let (a, b) = tokio::join!(fenster(), fenster());
        a.unwrap();
        b.unwrap();
        let id = wurzel(&e, &p).await.id;
        assert_eq!(erste.get_or_insert(id.clone()).as_str(), id.as_str());
    }
}

#[tokio::test]
async fn a1_2_abbruch_nach_reservierung() {
    let e = env_mit_ablage().await;
    ABBRUCH.with(|a| a.set(Some(Schritt::ProjektReserviert)));
    let p = projekt(&e, Klasse::Public).await;
    ABBRUCH.with(|a| a.set(None));
    let roh = fs::read(e.ablage_dir.join("projektbindungen.json")).unwrap();
    let z: serde_json::Value = serde_json::from_slice(&roh).unwrap();
    assert!(ablage(&e).sync_bestand().is_err());
    e.dienst.projektordner_angleichen().await.unwrap();
    assert_eq!(
        wurzel(&e, &p).await.id,
        z["eintraege"][0]["ordner"].as_str().unwrap()
    );
}

#[tokio::test]
async fn erster_angeleich_uebersteht_jeden_schreibschritt() {
    for mit_projekt in [false, true] {
        for schritt in [
            Schritt::ProjektVorbereitet,
            Schritt::ProjektReserviert,
            Schritt::ProjektAbgeschlossen,
        ] {
            let e = env_mit_ablage().await;
            let p = if mit_projekt {
                Some(
                    e.dienst
                        .verzeichnis()
                        .projekt_anlegen(
                            &super::lokaler_principal(),
                            wai_projekte::NeuesProjekt::neu("Probe", Klasse::Internal),
                        )
                        .await
                        .unwrap()
                        .id,
                )
            } else {
                None
            };
            let journal = e.ablage_dir.join(JOURNAL);
            let bindung = e.ablage_dir.join("projektbindungen.json");
            ABBRUCH.with(|a| a.set(Some(schritt)));
            let abbruch = e.dienst.projektordner_angleichen().await;
            ABBRUCH.with(|a| a.set(None));
            assert!(abbruch.is_err());
            let anfang: serde_json::Value =
                serde_json::from_slice(&fs::read(&journal).unwrap()).unwrap();
            let reserviert = if schritt == Schritt::ProjektVorbereitet {
                assert!(!bindung.exists());
                anfang["projektanker"]["erste_reservierung"].clone()
            } else {
                serde_json::from_slice(&fs::read(&bindung).unwrap()).unwrap()
            };
            let anzahl = if mit_projekt { 1 } else { 0 };
            assert_eq!(reserviert["eintraege"].as_array().unwrap().len(), anzahl);
            if schritt != Schritt::ProjektAbgeschlossen {
                assert!(ablage(&e).ki_bestand().is_err());
            }
            e.dienst.projektordner_angleichen().await.unwrap();
            let fertig: serde_json::Value =
                serde_json::from_slice(&fs::read(&bindung).unwrap()).unwrap();
            assert!(fertig == reserviert);
            if let Some(p) = p {
                assert_eq!(
                    wurzel(&e, &p).await.id,
                    fertig["eintraege"][0]["ordner"].as_str().unwrap()
                );
            }
            let vorher = fs::read(&journal).unwrap();
            let abgeschlossen: serde_json::Value = serde_json::from_slice(&vorher).unwrap();
            assert!(abgeschlossen["projektanker"]["erste_reservierung"].is_null());
            fs::remove_file(&bindung).unwrap();
            assert!(e.dienst.projektordner_angleichen().await.is_err());
            assert!(!bindung.exists());
            fs::write(&bindung, b"{").unwrap();
            assert!(e.dienst.projektordner_angleichen().await.is_err());
            assert_eq!(fs::read(&bindung).unwrap(), b"{");
            assert_eq!(fs::read(&journal).unwrap(), vorher);
        }
    }
}

#[tokio::test]
async fn fehlende_spaetere_reservierung_bleibt_unklar() {
    let e = env_mit_ablage().await;
    e.dienst.projektordner_angleichen().await.unwrap();
    ABBRUCH.with(|a| a.set(Some(Schritt::ProjektVorbereitet)));
    projekt(&e, Klasse::Public).await;
    ABBRUCH.with(|a| a.set(None));
    let pfad = e.ablage_dir.join("projektbindungen.json");
    fs::remove_file(&pfad).unwrap();
    assert!(e.dienst.projektordner_angleichen().await.is_err());
    assert!(!pfad.exists());
}

#[tokio::test]
async fn entwurf_ohne_ziel_meidet_gleichnamige_projekte() {
    let e = env_mit_ablage().await;
    let a = ablage(&e);
    for titel in ["KI-Entwürfe", "KI-Entwürfe (nur dieses Gerät)"] {
        let p = e
            .dienst
            .anlegen(titel, Klasse::Internal, false)
            .await
            .unwrap();
        let id = wurzel(&e, &p.id).await.id;
        let quellen = if titel.ends_with(')') {
            vec![datei(&e, &id, "Probe.txt", None)]
        } else {
            vec![]
        };
        let entwurf = a
            .entwurf_anlegen(None, "Probe", "Text", &quellen, None)
            .unwrap();
        let bestand = a.ki_bestand().unwrap();
        assert_ne!(entwurf.ordner, id);
        assert_eq!(bestand.ordner[&entwurf.ordner].name, format!("{titel} (2)"));
        assert!(!bestand.ordner[&id].zielordner_ki);
        assert_eq!(bestand.dateien[&entwurf.dat].ordner, entwurf.ordner);
    }
}

#[tokio::test]
async fn a1_3_ohne_konto_und_kontowechsel() {
    let e = env_mit_ablage().await;
    let p = projekt(&e, Klasse::Personal).await;
    let id = wurzel(&e, &p).await.id;
    let dat = datei(&e, &id, "A.txt", None);
    let a = ablage(&e);
    for key in [[1; 32], [2; 32]] {
        let ziel = crate::sync::ablage::standard_id(&key);
        a.standard_umziehen(&ziel, &|_| false).unwrap();
        e.dienst.projektordner_angleichen().await.unwrap();
        assert_eq!(wurzel(&e, &p).await.id, id);
        assert_eq!(fs::read(a.original_pfad(&dat).unwrap()).unwrap(), b"Probe");
    }
}

#[tokio::test]
async fn a1_4_lokal_und_alte_journalversion() {
    let e = env_mit_ablage().await;
    let p = projekt(&e, Klasse::Public).await;
    let a = ablage(&e);
    let id = wurzel(&e, &p).await.id;
    let kind = a.ordner_anlegen(Some(&id), "Teil").unwrap();
    let dat = datei(&e, &kind, "A.txt", None);
    let b = a.sync_bestand().unwrap();
    let t = b.teilnahmen();
    for k in [&id, &kind, &dat] {
        assert_eq!(t[k], Teilnahme::Lokal);
    }
    let mut fremd = b.ordner[&id].clone();
    fremd.nur_geraet.wert = false;
    fremd.nur_geraet.zaehler += 1;
    let mut neu = fremd.clone();
    neu.eltern.wert = Some(kind.clone());
    neu.id = neue_id(PRAEFIX_ORDNER);
    let r = a
        .sync_einspielen(&[
            Eingang::Ordner(fremd),
            Eingang::Ordner(neu),
            Eingang::Grab(dat.clone()),
        ])
        .unwrap();
    assert_eq!(r.gehalten.len(), 3);
    let mut markiert = b.ordner[&kind].clone();
    markiert.id = neue_id(PRAEFIX_ORDNER);
    markiert
        .extra
        .insert("lva_projekt_v1".into(), serde_json::json!({}));
    let anderes = tempfile::tempdir().unwrap();
    let zweite = Ablage::neu(anderes.path());
    assert_eq!(
        zweite
            .sync_einspielen(&[Eingang::Ordner(markiert)])
            .unwrap()
            .verworfen
            .len(),
        1
    );
    let sendbar = a
        .sync_noch_synchron(&[id.clone(), kind.clone(), dat.clone()])
        .unwrap();
    assert!(sendbar.is_empty());
    assert_eq!(a.sync_bestand().unwrap().dateien[&dat], b.dateien[&dat]);
    let mut alt: serde_json::Value =
        serde_json::from_slice(&fs::read(e.ablage_dir.join(JOURNAL)).unwrap()).unwrap();
    assert_eq!(alt["v"], 1);
    alt.as_object_mut().unwrap().remove("projektanker");
    let zweites = tempfile::tempdir().unwrap();
    let kopie = Ablage::neu(zweites.path());
    fs::write(
        zweites.path().join(JOURNAL),
        serde_json::to_vec(&alt).unwrap(),
    )
    .unwrap();
    assert!(kopie
        .ansicht()
        .unwrap()
        .ordner
        .iter()
        .any(|o| o.id == id && o.nur_geraet));
    assert!(a
        .ordner_einstellungen(
            &id,
            &AblageEinstellungen {
                nur_geraet: Some(false),
                ..Default::default()
            }
        )
        .is_err());
    assert!(a
        .ordner_einstellungen(
            &kind,
            &AblageEinstellungen {
                nur_geraet: Some(false),
                ..Default::default()
            }
        )
        .is_err());
    assert_eq!(
        a.ordner_verschieben(&id, None).unwrap_err().code,
        "ablage.projektordner"
    );
    assert_eq!(
        a.in_papierkorb(AblageArt::Ordner, &id).unwrap_err().code,
        "ablage.projektordner"
    );
    let eigen = a.ordner_anlegen(None, "Eigen").unwrap();
    let synchron = datei(&e, &eigen, "B.txt", None);
    assert!(a.datei_verschieben(&synchron, &id).is_err());
    a.ordner_einstellungen(
        &eigen,
        &AblageEinstellungen {
            nur_geraet: Some(true),
            ..Default::default()
        },
    )
    .unwrap();
    a.datei_verschieben(&synchron, &id).unwrap();
}

#[tokio::test]
async fn a1_5_kollision_revision_und_archiv() {
    let e = env_mit_ablage().await;
    let a = ablage(&e);
    let eigen = a.ordner_anlegen(None, "Wärmeplanung").unwrap();
    let p = projekt(&e, Klasse::Internal).await;
    let o = wurzel(&e, &p).await;
    assert_eq!(o.name, "Wärmeplanung (2)");
    let rev = o.projekt.unwrap().revision;
    a.ordner_anlegen(None, "Neu").unwrap();
    e.dienst
        .ordner_umbenennen(&o.id, "Neu", Some(&rev))
        .await
        .unwrap();
    assert!(e
        .dienst
        .ordner_umbenennen(&o.id, "Alt", Some(&rev))
        .await
        .is_err());
    e.dienst.archivieren_fuer_test(&p).await.unwrap();
    e.dienst.projektordner_angleichen().await.unwrap();
    let neu = wurzel(&e, &p).await;
    assert_eq!((neu.id, neu.name), (o.id, String::from("Neu (2)")));
    assert!(neu.projekt.unwrap().archiviert);
    assert_eq!(
        a.sync_bestand().unwrap().ordner[&eigen].name.wert,
        "Wärmeplanung"
    );
}

#[tokio::test]
async fn a1_6_behalten_papierkorb_und_wiederanlauf() {
    for papierkorb in [false, true] {
        let e = env_mit_ablage().await;
        let p = projekt(&e, Klasse::Personal).await;
        let id = wurzel(&e, &p).await.id;
        let a = ablage(&e);
        let kind = a.ordner_anlegen(Some(&id), "Teil").unwrap();
        let dat = datei(&e, &kind, "A.txt", None);
        let vorher = stand(&e, &p).await;
        let projekt = e.dienst.projekt(&p).await.unwrap();
        a.projekt_loeschung_vorbereiten(
            &projekt,
            std::slice::from_ref(&projekt),
            papierkorb,
            Some(&vorher),
        )
        .unwrap();
        assert!(a.ordner_anlegen(Some(&id), "Spät").is_err());
        e.dienst.projektordner_angleichen().await.unwrap();
        assert_eq!(wurzel(&e, &p).await.id, id);
        a.projekt_loeschung_vorbereiten(
            &projekt,
            std::slice::from_ref(&projekt),
            papierkorb,
            Some(&vorher),
        )
        .unwrap();
        e.dienst
            .verzeichnis()
            .projekt_loeschen(&super::lokaler_principal(), &p)
            .await
            .unwrap();
        e.dienst.projektordner_angleichen().await.unwrap();
        let b = a.sync_bestand().unwrap();
        assert_eq!(b.ordner[&id].papierkorb.wert.is_some(), papierkorb);
        assert!(b.ordner[&id].nur_geraet.wert);
        assert_eq!(b.dateien[&dat].klasse_min.wert, "personal");
        assert_eq!(a.projekt_id(&id).unwrap(), None);
        assert!(b.originale.iter().any(|(d, _)| d == &dat));
    }
}

#[tokio::test]
async fn a1_7_art9_entzieht_ausnahmen_und_widerruft() {
    let e = env_mit_ablage().await;
    let p = projekt(&e, Klasse::Internal).await;
    let a = ablage(&e);
    let id = wurzel(&e, &p).await.id;
    let kind = a.ordner_anlegen(Some(&id), "Teil").unwrap();
    a.ordner_einstellungen(
        &kind,
        &AblageEinstellungen {
            datenklasse: Some("confidential".into()),
            ..Default::default()
        },
    )
    .unwrap();
    a.cloud_ausnahme_setzen(&kind, "probe", true).unwrap();
    let dat = datei(&e, &kind, "A.txt", None);
    let art9 = Aenderung {
        special_category: Some(true),
        ..Default::default()
    };
    ABBRUCH.with(|a| a.set(Some(Schritt::ProjektReserviert)));
    let r = e.dienst.aendern_fuer_test(&p, art9.clone()).await;
    ABBRUCH.with(|a| a.set(None));
    assert!(r.is_err());
    assert!(!e.dienst.projekt(&p).await.unwrap().special_category);
    assert!(a.sync_bestand().is_err());
    let freigabe::Lage::Gueltig(f) = freigabe::laden(a.dir()) else {
        panic!("Freigabe fehlt")
    };
    assert!(!f.ausnahmen.contains_key(&kind));
    assert!(e.widerrufe.lock().unwrap().iter().any(|id| id == "*"));
    e.dienst.aendern_fuer_test(&p, art9).await.unwrap();
    assert_eq!(wurzel(&e, &p).await.klasse, "personal");
    let ziel = a.ordner_anlegen(None, "Eigen").unwrap();
    a.datei_verschieben(&dat, &ziel).unwrap();
    a.ordner_verschieben(&kind, None).unwrap();
    let b = a.sync_bestand().unwrap();
    assert_eq!(b.ordner[&kind].datenklasse.wert, "personal");
    assert_eq!(b.dateien[&dat].klasse_min.wert, "personal");
}

#[tokio::test]
async fn zuordnung_fehlt_defekt_widerspruechlich_oder_veraltet() {
    for fall in 0..4 {
        let e = env_mit_ablage().await;
        let p = projekt(&e, Klasse::Internal).await;
        let pfad = e.ablage_dir.join("projektbindungen.json");
        let alt = fs::read(&pfad).unwrap();
        projekt(&e, Klasse::Personal).await;
        let journal = e.ablage_dir.join(JOURNAL);
        let vorher = fs::read(&journal).unwrap();
        match fall {
            0 => fs::remove_file(&pfad).unwrap(),
            1 => fs::write(&pfad, b"{").unwrap(),
            2 => {
                let mut z: serde_json::Value = serde_json::from_slice(&alt).unwrap();
                z["geraet"] = serde_json::json!("unbekannt");
                fs::write(&pfad, serde_json::to_vec(&z).unwrap()).unwrap();
            }
            _ => fs::write(&pfad, alt).unwrap(),
        }
        assert!(e.dienst.projektordner_angleichen().await.is_err());
        assert!(matches!(
            e.dienst.projekt_ordner_vorschau(&p).await,
            OrdnerVorschau::Unklar
        ));
        assert_eq!(
            e.dienst.loeschen(&p).await.unwrap_err().code,
            "ablage.projektordner_unklar"
        );
        assert!(e.dienst.projekt(&p).await.is_ok());
        assert!(ablage(&e).sync_bestand().is_err());
        assert_eq!(fs::read(journal).unwrap(), vorher);
    }
}

#[tokio::test]
async fn loeschung_prueft_unterbaum_statt_anzahlen() {
    for fall in 0..4 {
        let e = env_mit_ablage().await;
        let p = projekt(&e, Klasse::Internal).await;
        let id = wurzel(&e, &p).await.id;
        let a = ablage(&e);
        let kind = if fall == 3 {
            String::new()
        } else {
            a.ordner_anlegen(Some(&id), "Teil").unwrap()
        };
        let dat = if fall != 3 {
            datei(&e, &id, "A.txt", None)
        } else {
            String::new()
        };
        let vorher = stand(&e, &p).await;
        match fall {
            0 => {
                a.in_papierkorb(AblageArt::Datei, &dat).unwrap();
                a.endgueltig_loeschen(AblageArt::Datei, &dat).unwrap();
                datei(&e, &id, "B.txt", None);
            }
            1 => {
                datei(&e, &id, "A.txt", Some(AblageKollisionswahl::NeueFassung));
            }
            2 => a.datei_verschieben(&dat, &kind).unwrap(),
            _ => {
                datei(&e, &id, "B.txt", None);
            }
        }
        let journal = e.ablage_dir.join(JOURNAL);
        let roh = fs::read(&journal).unwrap();
        let fehler = e
            .dienst
            .loeschen_mit_ordner(&p, Some("papierkorb"), Some(&vorher))
            .await
            .unwrap_err();
        assert_eq!(fehler.code, "ablage.projektordner_geaendert");
        assert_eq!(fs::read(journal).unwrap(), roh);
        assert!(e.dienst.projekt(&p).await.is_ok());
    }
}

#[tokio::test]
async fn vorschau_und_abbruch_sind_nur_lesend() {
    let e = env_mit_ablage().await;
    let p = projekt(&e, Klasse::Internal).await;
    let id = wurzel(&e, &p).await.id;
    let a = ablage(&e);
    let dat = datei(&e, &id, "A.txt", None);
    let original = a.original_pfad(&dat).unwrap();
    let journal = e.ablage_dir.join(JOURNAL);
    let bindung = e.ablage_dir.join("projektbindungen.json");
    let korb = e.ablage_dir.join("papierkorb");
    let vorher = [&original, &journal, &bindung].map(|pfad| fs::read(pfad).unwrap());
    assert!(matches!(
        e.dienst.projekt_ordner_vorschau(&p).await,
        OrdnerVorschau::Bereit {
            dateien: 1,
            unterordner: 0,
            ..
        }
    ));
    assert_eq!(
        vorher,
        [&original, &journal, &bindung].map(|pfad| fs::read(pfad).unwrap())
    );
    assert_eq!(fs::read_dir(korb).unwrap().count(), 0);
}

#[tokio::test]
async fn gemeinsamer_abzug_und_wiederherstellung() {
    let e = env_mit_ablage().await;
    let p = projekt(&e, Klasse::Personal).await;
    let id = wurzel(&e, &p).await.id;
    let dat = datei(&e, &id, "A.txt", None);
    let tmp = tempfile::tempdir().unwrap();
    let sicherung = tmp.path().join("Sicherung");
    let ziel = tmp.path().join("Wiederherstellung");
    e.dienst.projektordner_sichern(&sicherung).await.unwrap();
    super::dienst::ProjektDienst::projektordner_wiederherstellen(&sicherung, &ziel).unwrap();
    let a = Ablage::neu(ziel.join("ablage"));
    assert_eq!(a.projekt_id(&id).unwrap(), Some(p.clone()));
    assert_eq!(fs::read(a.original_pfad(&dat).unwrap()).unwrap(), b"Probe");
    let db = wai_projekte::Projektverzeichnis::oeffnen(ziel.join("projekte/projekte.db"))
        .await
        .unwrap();
    assert_eq!(
        db.projekt_lesen(&super::lokaler_principal(), &p)
            .await
            .unwrap()
            .id,
        p
    );
    let original = Ablage::neu(sicherung.join("ablage"))
        .original_pfad(&dat)
        .unwrap();
    fs::write(original, b"Fehler").unwrap();
    let zweites = tmp.path().join("Fehler");
    assert!(
        super::dienst::ProjektDienst::projektordner_wiederherstellen(&sicherung, &zweites).is_err()
    );
    assert!(!zweites.exists());
}

#[tokio::test]
async fn loeschung_mit_offenem_auftrag_und_ohne_auswahl() {
    let e = env_mit_ablage().await;
    let p = projekt(&e, Klasse::Internal).await;
    let id = wurzel(&e, &p).await.id;
    let vorher = stand(&e, &p).await;
    let a = ablage(&e);
    let quelle = e.ablage_dir.parent().unwrap().join("Probe.txt");
    fs::write(&quelle, b"Probe").unwrap();
    ABBRUCH.with(|a| a.set(Some(Schritt::NachJournal)));
    let _ = a.importieren(&quelle, &id, None);
    ABBRUCH.with(|a| a.set(None));
    let r = e
        .dienst
        .loeschen_mit_ordner(&p, Some("papierkorb"), Some(&vorher))
        .await;
    assert_eq!(r.unwrap_err().code, "ablage.projektordner_geaendert");
    assert!(e.dienst.projekt(&p).await.is_ok());
    assert!(a.wartung().is_none());
    e.dienst.loeschen(&p).await.unwrap();
    let b = a.sync_bestand().unwrap();
    assert!(b.ordner[&id].papierkorb.wert.is_none());
    assert_eq!(b.dateien.len(), 1);
}

#[tokio::test]
async fn fehlender_ordner_hat_einen_eigenen_stand() {
    let e = env_mit_ablage().await;
    e.dienst.projektordner_angleichen().await.unwrap();
    let p = e
        .dienst
        .verzeichnis()
        .projekt_anlegen(
            &super::lokaler_principal(),
            wai_projekte::NeuesProjekt::neu("Probe", Klasse::Internal),
        )
        .await
        .unwrap();
    let vorher = stand(&e, &p.id).await;
    e.dienst.projektordner_angleichen().await.unwrap();
    assert_ne!(stand(&e, &p.id).await, vorher);
    let r = e
        .dienst
        .loeschen_mit_ordner(&p.id, Some("behalten"), Some(&vorher))
        .await;
    assert_eq!(r.unwrap_err().code, "ablage.projektordner_geaendert");
    let id = wurzel(&e, &p.id).await.id;
    e.dienst.loeschen(&p.id).await.unwrap();
    assert!(ablage(&e).sync_bestand().unwrap().ordner[&id]
        .papierkorb
        .wert
        .is_some());
}

#[tokio::test]
async fn beschaedigter_loeschauftrag_gibt_keinen_papierkorb_frei() {
    let e = env_mit_ablage().await;
    let p = projekt(&e, Klasse::Internal).await;
    let id = wurzel(&e, &p).await.id;
    datei(&e, &id, "A.txt", None);
    let vorher = stand(&e, &p).await;
    let projekt = e.dienst.projekt(&p).await.unwrap();
    let a = ablage(&e);
    a.projekt_loeschung_vorbereiten(
        &projekt,
        std::slice::from_ref(&projekt),
        false,
        Some(&vorher),
    )
    .unwrap();
    e.dienst
        .verzeichnis()
        .projekt_loeschen(&super::lokaler_principal(), &p)
        .await
        .unwrap();
    let journal = e.ablage_dir.join(JOURNAL);
    let mut st: serde_json::Value = serde_json::from_slice(&fs::read(&journal).unwrap()).unwrap();
    st["projektanker"]["loeschung"]["papierkorb"] = serde_json::json!(true);
    let roh = serde_json::to_vec(&st).unwrap();
    fs::write(&journal, &roh).unwrap();
    assert!(e.dienst.projektordner_angleichen().await.is_err());
    assert_eq!(fs::read(journal).unwrap(), roh);
}

#[tokio::test]
async fn befreiter_nachkomme_bleibt_gesperrt() {
    let e = env_mit_ablage().await;
    let p = projekt(&e, Klasse::Internal).await;
    let id = wurzel(&e, &p).await.id;
    let a = ablage(&e);
    let kind = a.ordner_anlegen(Some(&id), "Teil").unwrap();
    let journal = e.ablage_dir.join(JOURNAL);
    let mut st: serde_json::Value = serde_json::from_slice(&fs::read(&journal).unwrap()).unwrap();
    st["befreit"] = serde_json::json!([kind]);
    let roh = serde_json::to_vec(&st).unwrap();
    fs::write(&journal, &roh).unwrap();
    assert!(a.sync_bestand().is_err());
    assert!(e.dienst.projektordner_angleichen().await.is_err());
    assert_eq!(fs::read(journal).unwrap(), roh);
}
