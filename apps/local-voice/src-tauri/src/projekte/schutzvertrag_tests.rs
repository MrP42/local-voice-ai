use super::schutzvertrag::{abgleich, entscheiden, waehlen, Schutz, Ziel};

#[test]
fn gemeinsame_vektoren() {
    let daten: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../tooling/fixtures/versandtor/vectors.json"
    ))
    .unwrap();
    let mut katalog = std::collections::BTreeSet::new();
    for v in daten["vectors"].as_array().unwrap() {
        let s: Schutz = serde_json::from_value(v["state"].clone()).unwrap();
        let z: Ziel = serde_json::from_value(v["target"].clone()).unwrap();
        assert_eq!(
            entscheiden(&s, &z),
            v["expected"].as_str().unwrap(),
            "{}",
            v["id"]
        );
        if let Some(klasse) = v["expected_result_class"].as_str() {
            assert_eq!(
                super::schutzvertrag::hoechste_klasse(&s.classes),
                super::schutzvertrag::hoechste_klasse(&[klasse.to_string()]),
                "{}",
                v["id"]
            );
        }
        if let Some(n) = v["catalog_case"].as_u64().filter(|n| *n > 0) {
            katalog.insert(n);
        }
    }
    assert_eq!(katalog, (1..=8).collect());
}

#[test]
fn klassenfilter_vor_ranking_und_abgleich() {
    let daten: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../tooling/fixtures/versandtor/vectors.json"
    ))
    .unwrap();
    let mut s: Schutz = serde_json::from_value(daten["vectors"][0]["state"].clone()).unwrap();
    s.online = Some(true);
    s.classes = vec!["personal".into()];
    let cloud: Ziel = serde_json::from_value(daten["vectors"][1]["target"].clone()).unwrap();
    let local: Ziel = serde_json::from_value(daten["vectors"][0]["target"].clone()).unwrap();
    assert_eq!(waehlen(&s, &[cloud, local]).unwrap().id, "local");
    for (klasse, erwartet) in [
        ("public", "sync"),
        ("internal", "sync"),
        ("confidential", "local"),
        ("personal", "local"),
        ("?", "hold"),
    ] {
        assert_eq!(abgleich(&[klasse.to_string()]), erwartet);
    }
    assert_eq!(abgleich(&[]), "hold");
    assert_eq!(abgleich(&["public".into(), "personal".into()]), "local");
}

#[test]
fn quelltest_projektmodelle_nur_hinter_dem_tor() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|p| p.join("apps/local-voice/src-tauri/src").is_dir())
        .unwrap();
    let src = root.join("apps/local-voice/src-tauri/src");
    let lesen = |datei: &str| std::fs::read_to_string(src.join(datei)).unwrap();
    let tor = lesen("projekte/tor.rs");
    assert!(tor.contains("self.schutz_pruefen("));
    assert!(tor.contains("if schutz != s.schutz"));
    assert!(tor.contains("if frisch.id != s.schutz_ziel.id"));
    let sprache = lesen("voice_call/projekt.rs");
    assert!(sprache.contains(".vor_versand("));
    assert!(sprache.contains(".abschliessen("));
    let recherche = lesen("projekte/recherche.rs");
    assert!(recherche.contains("ziel: FreigegebenesZiel"));
    assert!(recherche.contains(".fortsetzen("));
    let dokument = lesen("projekte/dokument.rs");
    assert!(dokument.contains(".einzellauf("));
    let alt = lesen("projekte/zustand.rs");
    let senden = alt
        .find("crate::llm_versand::uebergang::send_chat_completion_checked(")
        .unwrap();
    let sperre = alt[..senden].rfind("if !lokal {").unwrap();
    assert!(alt[sperre..senden].contains("return Err(\"projekt.schutzvertrag\".to_string())"));

    // Neue direkte Versandstellen in Projektmodulen müssen diesen Test bewusst durchlaufen.
    let mut direkt = Vec::new();
    for entry in std::fs::read_dir(src.join("projekte")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|x| x != "rs") {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if name.starts_with("tests") || name.ends_with("_tests.rs") {
            continue;
        }
        let text = std::fs::read_to_string(path).unwrap();
        if text.contains("llm_versand::uebergang::send_") || text.contains(".senden(") {
            direkt.push(name);
        }
    }
    direkt.sort();
    assert_eq!(
        direkt,
        ["dokument.rs", "recherche.rs", "tor.rs", "zustand.rs"]
    );
}
