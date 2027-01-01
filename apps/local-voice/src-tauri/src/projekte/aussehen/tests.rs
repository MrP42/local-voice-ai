use super::*;
use crate::projekte::{lokaler_principal, tests_1211::env};
use serde_json::json;
use std::fs;
use wai_projekte::Klasse;

async fn setzen(s: &Speicher, id: &str, symbol: Option<&str>, farbe: Option<&str>) -> Res<()> {
    s.setzen(
        &lokaler_principal(),
        id.to_owned(),
        symbol.map(str::to_owned),
        farbe.map(str::to_owned),
        |_| {},
    )
    .await
}

#[tokio::test]
async fn abnahme_1_beide_sichten_und_ordnerfarbe() {
    let e = env().await;
    let d = &e.projekte;
    let p = d.anlegen("A", Klasse::Personal, false).await.unwrap();
    let f = e.store.folder_save(None, "B", Some("#123456")).unwrap();
    e.store.ordner_projekt_setzen(&f.id, Some(&p.id)).unwrap();
    e.store.folder_save(None, "C", None).unwrap();
    let s = &d.aussehen;
    let (sender, empfang) = tokio::sync::oneshot::channel();
    s.setzen(
        &lokaler_principal(),
        p.id.clone(),
        Some("stern".into()),
        Some("blau".into()),
        move |a| {
            let _ = sender.send(serde_json::to_value(a).unwrap());
        },
    )
    .await
    .unwrap();
    assert_eq!(
        empfang.await.unwrap(),
        json!({"id": p.id, "symbol": "stern", "farbe": "blau"})
    );
    for (symbol, farbe) in [
        (Some("stern"), Some("blau")),
        (Some("stern"), None),
        (None, Some("blau")),
        (None, None),
    ] {
        setzen(s, &p.id, symbol, farbe).await.unwrap();
        let mut projekte = d.projekte().await.unwrap();
        let mut ordner = e.store.folders_list().unwrap();
        s.lesen().await.projekte(&mut projekte);
        s.lesen().await.ordner(&mut ordner);
        let projekt = &projekte[0];
        let folder = ordner.iter().find(|o| o.id == f.id).unwrap();
        assert_eq!(
            (projekt.symbol.as_deref(), projekt.farbe.as_deref()),
            (symbol, farbe)
        );
        assert_eq!(
            (folder.symbol.as_deref(), folder.farbe.as_deref()),
            (symbol, farbe)
        );
        assert_eq!(folder.color.as_deref(), Some("#123456"));
        let frei = ordner.iter().find(|o| o.projekt_id.is_none()).unwrap();
        assert!(frei.symbol.is_none() && frei.farbe.is_none());
        assert_eq!(projekt.revision, p.revision);
    }
    assert!(s.lesen().await.projekte.is_empty());
}

#[tokio::test]
async fn abnahme_2_schluessel_und_projektpruefung() {
    let e = env().await;
    let d = &e.projekte;
    let p = d.anlegen("A", Klasse::Personal, false).await.unwrap();
    let s = &d.aussehen;
    let lang = "a".repeat(32);
    setzen(s, &p.id, Some("neu-9"), Some(&lang)).await.unwrap();
    let vorher = fs::read(&s.datei).unwrap();
    let zu_lang = "a".repeat(33);
    for ungueltig in [
        "",
        "A",
        "1a",
        "-a",
        "a_",
        "a\n",
        "aä",
        "a b",
        zu_lang.as_str(),
    ] {
        for (symbol, farbe) in [(Some(ungueltig), None), (None, Some(ungueltig))] {
            assert_eq!(
                setzen(s, &p.id, symbol, farbe).await.unwrap_err().code,
                "projekte.invalid"
            );
        }
    }
    assert_eq!(
        setzen(s, "../x", None, None).await.unwrap_err().code,
        "projekte.invalid"
    );
    assert_eq!(
        setzen(s, "prj_01HZZZZZZZZZZZZZZZZZZZZZZZ", None, None)
            .await
            .unwrap_err()
            .code,
        "projekte.not_found"
    );
    d.archivieren_fuer_test(&p.id).await.unwrap();
    assert_eq!(
        setzen(s, &p.id, None, None).await.unwrap_err().code,
        "projekte.archived"
    );
    assert_eq!(fs::read(&s.datei).unwrap(), vorher);
    let werte = s.lesen().await;
    assert_eq!(werte.projekte[&p.id].symbol.as_deref(), Some("neu-9"));
    assert_eq!(werte.projekte[&p.id].farbe.as_deref(), Some(lang.as_str()));
}

#[tokio::test]
async fn abnahme_4_zwei_fenster_und_unabhaengige_dateigriffe() {
    let e = env().await;
    let d = &e.projekte;
    let a = d.anlegen("A", Klasse::Personal, false).await.unwrap().id;
    let b = d.anlegen("B", Klasse::Personal, false).await.unwrap().id;
    let s = &d.aussehen;
    let zweites = Speicher::oeffnen(&e.dir.path().join("projekte.db"))
        .await
        .unwrap();
    let sperre = Gesperrt::oeffnen(s.datei.clone(), Duration::ZERO).unwrap();
    let fehler = Gesperrt::oeffnen(zweites.datei.clone(), Duration::ZERO)
        .err()
        .unwrap();
    assert_eq!(fehler.code, "projekte.aussehen.belegt");
    assert!(!s.datei.exists());
    drop(sperre);
    let (links, rechts) = tokio::join!(
        setzen(s, &a, Some("stern"), None),
        setzen(&zweites, &b, None, Some("blau")),
    );
    links.unwrap();
    rechts.unwrap();
    setzen(&zweites, &a, Some("haus"), None).await.unwrap();
    let werte = s.lesen().await;
    assert_eq!(werte.projekte[&a].symbol.as_deref(), Some("haus"));
    assert_eq!(werte.projekte[&b].farbe.as_deref(), Some("blau"));
    for eintrag in fs::read_dir(e.dir.path()).unwrap() {
        let name = eintrag.unwrap().file_name();
        assert!(!suite_id_gueltig(&name.to_string_lossy()));
    }
}

#[tokio::test]
async fn abnahme_5_abbruch_und_teilerfolg() {
    let e = env().await;
    let d = &e.projekte;
    let id = d.anlegen("A", Klasse::Personal, false).await.unwrap().id;
    let s = &d.aussehen;
    setzen(s, &id, Some("stern"), None).await.unwrap();
    let alt = fs::read(&s.datei).unwrap();
    let mut stand = Gesperrt::oeffnen(s.datei.clone(), Duration::ZERO).unwrap();
    stand.werte.projekte.get_mut(&id).unwrap().farbe = Some("blau".into());
    let neu = serde_json::to_vec(&stand.werte).unwrap();
    let tmp = vorbereiten(&s.datei, &neu).unwrap();
    assert!(!suite_id_gueltig(
        tmp.path().file_name().unwrap().to_str().unwrap()
    ));
    drop(tmp);
    assert_eq!(fs::read(&s.datei).unwrap(), alt);
    let bytes = stand.haupt_speichern().unwrap();
    assert_eq!(fs::read(&s.datei).unwrap(), neu);
    let kopie = s.datei.with_extension("json.bak");
    assert_eq!(fs::read(&kopie).unwrap(), alt);
    fs::remove_file(&kopie).unwrap();
    fs::create_dir(&kopie).unwrap();
    let mut gemeldet = false;
    let fehler = stand
        .sichern_und_melden(&bytes, || gemeldet = true)
        .unwrap_err();
    assert_eq!(fehler.code, "projekte.aussehen.sicherung");
    assert!(gemeldet);
    assert_eq!(fs::read(&s.datei).unwrap(), neu);
    drop(stand);
    fs::remove_dir(&kopie).unwrap();
    s.pflegen(&d.principal).await.unwrap();
    assert_eq!(fs::read(&kopie).unwrap(), neu);
}

#[tokio::test]
async fn abnahme_6_archiv_loeschung_und_pflege() {
    let e = env().await;
    let d = &e.projekte;
    let archiv = d.anlegen("A", Klasse::Personal, false).await.unwrap().id;
    let geloescht = d.anlegen("B", Klasse::Personal, false).await.unwrap().id;
    let abbruch = d.anlegen("C", Klasse::Personal, false).await.unwrap().id;
    let s = &d.aussehen;
    for id in [&archiv, &geloescht, &abbruch] {
        setzen(s, id, Some("stern"), None).await.unwrap();
    }
    d.archivieren_fuer_test(&archiv).await.unwrap();
    d.loeschen(&geloescht).await.unwrap();
    let kopie = s.datei.with_extension("json.bak");
    for pfad in [&s.datei, &kopie] {
        let werte = lesen_eine(pfad, 0).unwrap().unwrap();
        assert!(!werte.projekte.contains_key(&geloescht));
        assert!(werte.projekte.contains_key(&abbruch));
    }
    d.verzeichnis()
        .projekt_loeschen(&d.principal, &abbruch)
        .await
        .unwrap();
    s.pflegen(&d.principal).await.unwrap();
    for pfad in [&s.datei, &kopie] {
        let werte = lesen_eine(pfad, 0).unwrap().unwrap();
        assert_eq!(werte.projekte.len(), 1);
        assert_eq!(werte.projekte[&archiv].symbol.as_deref(), Some("stern"));
    }
}

#[tokio::test]
async fn abnahme_8_altbestand_und_lokale_datei() {
    let e = env().await;
    let d = &e.projekte;
    let s = &d.aussehen;
    let p = d.anlegen("A", Klasse::Personal, false).await.unwrap();
    assert!(s.lesen().await.projekte.is_empty());
    assert!(!s.datei.exists());
    let mut alt =
        serde_json::to_value(e.store.folder_save(None, "A", Some("#fff")).unwrap()).unwrap();
    let objekt = alt.as_object_mut().unwrap();
    objekt.remove("symbol");
    objekt.remove("farbe");
    let folder: Folder = serde_json::from_value(alt).unwrap();
    assert_eq!(folder.color.as_deref(), Some("#fff"));
    assert!(folder.symbol.is_none() && folder.farbe.is_none());
    let bindungen = e.dir.path().join("projektbindungen.json");
    fs::write(&bindungen, b"Probe").unwrap();
    setzen(s, &p.id, None, Some("blau")).await.unwrap();
    assert_eq!(fs::read(bindungen).unwrap().as_slice(), b"Probe");
    let kopie = s.datei.with_extension("json.bak");
    assert_eq!(fs::read(&s.datei).unwrap(), fs::read(&kopie).unwrap());
    fs::remove_file(&s.datei).unwrap();
    assert_eq!(
        s.lesen().await.projekte[&p.id].farbe.as_deref(),
        Some("blau")
    );
    assert!(!s.datei.exists());
    fs::write(&kopie, b"{").unwrap();
    assert!(s.lesen().await.projekte.is_empty());
    assert_eq!(
        s.pflegen(&d.principal).await.unwrap_err().code,
        "projekte.aussehen.unlesbar"
    );
    assert_eq!(fs::read(&kopie).unwrap().as_slice(), b"{");
    assert!(!s.datei.exists());
    let erneut = Speicher::oeffnen(&e.dir.path().join("projekte.db"))
        .await
        .unwrap();
    assert_eq!(
        erneut
            .verzeichnis
            .projekt_lesen(&d.principal, &p.id)
            .await
            .unwrap()
            .revision
            .to_string(),
        p.revision
    );
}

#[tokio::test]
async fn alle_projekte_nachlesen() {
    let e = env().await;
    let d = &e.projekte;
    let p = d.anlegen("A", Klasse::Personal, false).await.unwrap();
    d.anlegen("B", Klasse::Personal, false).await.unwrap();
    let s = &d.aussehen;
    // Ohne gespeicherte Wahl: leer, und es entsteht keine Datei.
    assert!(s.lesen_alle().await.unwrap().is_empty());
    assert!(!s.datei.exists());
    setzen(s, &p.id, Some("stern"), None).await.unwrap();
    assert_eq!(
        serde_json::to_value(s.lesen_alle().await.unwrap()).unwrap(),
        json!({&p.id: {"symbol": "stern", "farbe": null}})
    );
    // Eine unlesbare Datei darf nicht wie „keine Wahl“ aussehen.
    fs::write(&s.datei, b"{").unwrap();
    assert_eq!(
        s.lesen_alle().await.unwrap_err().code,
        "projekte.aussehen.unlesbar"
    );
}

#[tokio::test]
async fn uebergrosse_datei_wird_weder_gelesen_noch_geschrieben() {
    let e = env().await;
    let d = &e.projekte;
    let p = d.anlegen("A", Klasse::Personal, false).await.unwrap();
    let s = &d.aussehen;
    // Gültiger Inhalt, nur durch Leerraum zu groß: allein die Grenze lehnt ab.
    let leer = serde_json::to_vec(&Werte::default()).unwrap();
    let mut gross = leer.clone();
    gross.resize(MAX_BYTES as usize, b' ');
    fs::write(&s.datei, &gross).unwrap();
    assert!(s.lesen_alle().await.unwrap().is_empty());
    gross.push(b' ');
    fs::write(&s.datei, &gross).unwrap();
    assert_eq!(
        s.lesen_alle().await.unwrap_err().code,
        "projekte.aussehen.unlesbar"
    );
    assert!(s.lesen().await.projekte.is_empty());
    assert_eq!(d.projekte().await.unwrap().len(), 1);
    assert!(setzen(s, &p.id, Some("stern"), None).await.is_err());
    assert_eq!(fs::read(&s.datei).unwrap(), gross);

    // Beim Schreiben gilt dieselbe Grenze, der alte Stand bleibt.
    fs::write(&s.datei, &leer).unwrap();
    let mut stand = Gesperrt::oeffnen(s.datei.clone(), FRIST).unwrap();
    stand
        .werte
        .projekte
        .insert("x".repeat(MAX_BYTES as usize), Aussehen::default());
    assert_eq!(
        stand.haupt_speichern().unwrap_err().code,
        "projekte.aussehen.schreiben"
    );
    assert_eq!(fs::read(&s.datei).unwrap(), leer);
}

#[cfg(windows)]
#[tokio::test]
async fn kurz_gesperrte_datei_wird_erneut_gelesen() {
    use std::os::windows::fs::OpenOptionsExt;
    let e = env().await;
    let d = &e.projekte;
    let p = d.anlegen("A", Klasse::Personal, false).await.unwrap();
    let s = &d.aussehen;
    setzen(s, &p.id, Some("stern"), None).await.unwrap();
    let sperren = || {
        fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&s.datei)
            .unwrap()
    };
    // Ein anderes Programm hält die Datei nur kurz.
    let griff = sperren();
    let frei = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(40));
        drop(griff);
    });
    assert_eq!(s.lesen_alle().await.unwrap().len(), 1);
    frei.join().unwrap();
    // Bleibt sie gesperrt, kommt die Meldung statt der Standardansicht.
    let griff = sperren();
    assert_eq!(
        s.lesen_alle().await.unwrap_err().code,
        "projekte.aussehen.unlesbar"
    );
    drop(griff);
    assert_eq!(s.lesen_alle().await.unwrap().len(), 1);
}

#[test]
fn inhalt_baut_keinen_beliebigen_baum_auf() {
    let dir = tempfile::tempdir().unwrap();
    let datei = dir.path().join(DATEI);
    let code = |roh: String| {
        fs::write(&datei, roh).unwrap();
        lesen_eine(&datei, 0).unwrap_err().code
    };
    // Viele tief verschachtelte Objekte unter der Dateigrenze.
    let tief = format!("{}0{}", r#"{"":"#.repeat(80), "}".repeat(80));
    let falle = vec![tief; 4000].join(",");
    assert!((falle.len() as u64) < MAX_BYTES);
    for roh in [
        format!(r#"{{"version":1,"projekte":{{"a":[{falle}]}}}}"#),
        format!(r#"{{"version":1,"projekte":[{falle}]}}"#),
        format!(r#"{{"version":1,"projekte":{{}},"mehr":[{falle}]}}"#),
        r#"[1,{}]"#.to_owned(),
        r#"{"version":1,"projekte":{"a":["stern",null]}}"#.to_owned(),
        r#"{"version":1,"version":2,"projekte":{}}"#.to_owned(),
    ] {
        assert_eq!(code(roh), "projekte.aussehen.unlesbar");
    }
    // Eine neuere Fassung bleibt als solche erkennbar, gleich wie sie aufgebaut ist.
    assert_eq!(
        code(format!(r#"{{"mehr":[{falle}],"version":2}}"#)),
        "projekte.aussehen.version"
    );
}

#[test]
fn hoechstzahl_passt_in_die_dateigrenze() {
    let dir = tempfile::tempdir().unwrap();
    let datei = dir.path().join(DATEI);
    let lang = Some("a".repeat(32));
    let eintrag = |i: usize| {
        (
            format!("prj_{i:026}"),
            Aussehen {
                symbol: lang.clone(),
                farbe: lang.clone(),
            },
        )
    };
    let mut stand = Gesperrt::oeffnen(datei.clone(), Duration::ZERO).unwrap();
    stand.werte.projekte = (0..MAX_PROJEKTE).map(eintrag).collect();
    stand.haupt_speichern().unwrap();
    assert_eq!(
        lesen_eine(&datei, 0).unwrap().unwrap().projekte.len(),
        MAX_PROJEKTE
    );
    let vorher = fs::read(&datei).unwrap();
    let (id, a) = eintrag(MAX_PROJEKTE);
    stand.werte.projekte.insert(id, a);
    assert_eq!(
        stand.haupt_speichern().unwrap_err().code,
        "projekte.aussehen.schreiben"
    );
    assert_eq!(fs::read(&datei).unwrap(), vorher);
}
