//! Opt-in-Tor ohne Audio: echte Ü2/Ü1-Kette und derselbe Versand wie Desktop.
use super::{pruefer::TestQuelle, testhilfe::anbieter, Ziel};
use crate::live_uebersetzung::{
    Auftrag, CacheProfil, Erkennung, Fehler, Route, Stand, Uebersetzer,
};
use crate::managers::meetings::ki_freigabe::KiSperre;
use crate::untertitel::Sitzung;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

fn lokale_basis(adresse: &str) -> Result<String, &'static str> {
    let url = url::Url::parse(adresse).map_err(|_| "Ungültige Ollama-URL")?;
    if !Ziel::http("custom", adresse, "test").ist_lokal()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !matches!(url.path(), "" | "/" | "/v1" | "/v1/")
    {
        return Err("Nur eine Ollama-HTTP(S)-URL auf Loopback mit optionalem /v1 ist erlaubt");
    }
    Ok(format!(
        "{}/v1",
        adresse.trim_end_matches('/').trim_end_matches("/v1")
    ))
}

#[test]
fn latenztest_erlaubt_ausschliesslich_loopback() {
    for url in [
        "https://example.org",
        "http://192.168.1.2:11434",
        "cli://localhost",
        "http://localhost.example.org",
        "http://localhost@evil.example",
        "http://localhost/v1?ziel=extern",
    ] {
        assert!(lokale_basis(url).is_err(), "{url}");
    }
    for url in [
        "http://localhost:11434",
        "http://127.0.0.1:11434/v1/",
        "http://[::1]:11434/",
    ] {
        assert!(lokale_basis(url).unwrap().ends_with("/v1"));
    }
}

#[test]
#[ignore = "benötigt lokales Ollama; LVA_UNTERTITEL_LATENZ_OLLAMA setzen"]
fn untertitel_latenz_ollama() {
    let adresse = std::env::var("LVA_UNTERTITEL_LATENZ_OLLAMA")
        .expect("LVA_UNTERTITEL_LATENZ_OLLAMA=http://localhost:11434 setzen");
    let basis = lokale_basis(&adresse).expect("Ollama muss auf localhost laufen");
    let modell =
        std::env::var("LVA_UNTERTITEL_LATENZ_MODELL").unwrap_or_else(|_| "mistral-nemo:12b".into());
    assert!(!modell.trim().is_empty(), "Modell darf nicht leer sein");
    let provider = anbieter("custom", &basis);
    let ziel = Ziel::http(&provider.id, &basis, &modell);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let quelle = TestQuelle::neu(0, KiSperre::Offen);
    let abbruch = AtomicBool::new(false);

    struct Ollama<F>(F);
    impl<F: FnMut(&Auftrag) -> Result<String, Fehler>> Uebersetzer for Ollama<F> {
        fn route(&self) -> Route {
            Route::Lokal
        }
        fn uebersetzen(&mut self, a: &Auftrag) -> Result<String, Fehler> {
            (self.0)(a)
        }
    }
    let mut u = Ollama(|a: &Auftrag| {
        runtime.block_on(crate::untertitel_app::uebersetzen_lokal(
            &quelle,
            &ziel,
            &provider,
            String::new(),
            &abbruch,
            a,
        ))
    });
    let mut s = Sitzung::neu(
        "latenztor".into(),
        "de".into(),
        vec!["en".into()],
        CacheProfil {
            modellrevision: format!("{basis}|{modell}"),
            prompt_version: "translator/1".into(),
            kontext: String::new(),
        },
    )
    .unwrap();
    // Zwei echte Warmläufe; danach zwanzig verschiedene Sätze ohne Cache-Treffer.
    let saetze = [
        "Das Modell wird jetzt für die Übersetzung vorbereitet.",
        "Wir prüfen zunächst den vollständigen Versandweg.",
        "Guten Morgen und willkommen zur heutigen Besprechung.",
        "Bitte öffnen Sie das Fenster im großen Besprechungsraum.",
        "Die nächste Sitzung beginnt heute um zehn Uhr.",
        "Unsere Gäste kommen morgen mit dem Zug an.",
        "Könnten Sie den letzten Satz noch einmal wiederholen?",
        "Die Übersetzung erscheint direkt unter dem deutschen Original.",
        "Für diese Aufgabe benötigen wir keine Internetverbindung.",
        "Alle Unterlagen liegen bereits auf Ihrem Schreibtisch.",
        "Heute besprechen wir die Ergebnisse der vergangenen Woche.",
        "Das neue Gebäude befindet sich gegenüber dem Bahnhof.",
        "Wir möchten die Qualität unserer Arbeit weiter verbessern.",
        "Vielen Dank für Ihre Unterstützung bei diesem Projekt.",
        "Die Lieferung wird voraussichtlich am Freitag eintreffen.",
        "Bitte vergessen Sie Ihren Schlüssel im Büro nicht.",
        "Nach der Pause beantworten wir Ihre offenen Fragen.",
        "Der nächste Schritt ist die gemeinsame Prüfung der Zahlen.",
        "Diese Änderung erleichtert die tägliche Arbeit erheblich.",
        "Am Nachmittag erwarten wir weitere Informationen vom Kunden.",
        "Sie können die Einstellungen jederzeit wieder ändern.",
        "Damit schließen wir unsere heutige Besprechung ab.",
    ];
    let mut messungen = Vec::new();
    for (i, text) in saetze.iter().enumerate() {
        let ende = Instant::now(); // Synthetisches Satzende, ohne Mikrofon/VAD/ASR.
        s.eingang(
            Erkennung {
                epoche: 0,
                kennung: i as u64 + 1,
                von_ms: i as u64 * 1000,
                bis_ms: (i as u64 + 1) * 1000,
                text: (*text).into(),
                stand: Stand::Endgueltig,
            },
            |_| {},
        )
        .unwrap();
        let mut ausgaben = Vec::new();
        let mut aufrufe = 0;
        loop {
            let jobs = s.auftraege(&u).unwrap();
            s.ausgeben(|_| panic!("Unerwarteter Cache-Treffer statt Modellaufruf"));
            if jobs.is_empty() {
                break;
            }
            for a in jobs {
                aufrufe += 1;
                let ergebnis = a.ausfuehren(&mut u);
                assert!(
                    ergebnis.is_ok(),
                    "Ollama-Übersetzung fehlgeschlagen: {ergebnis:?}"
                );
                assert!(s.annehmen(&a, ergebnis, |e| {
                    assert_eq!(e.ziel.sprache, "en");
                    assert_eq!(e.stand, Stand::Endgueltig);
                    assert!(!e.ziel.text.trim().is_empty());
                    ausgaben.push(ende.elapsed());
                }));
            }
        }
        assert_eq!(aufrufe, 1, "Genau ein echter Modellaufruf je Satz");
        assert_eq!(ausgaben.len(), 1, "Genau ein Übersetzungsereignis je Satz");
        let dauer = ausgaben[0];
        println!(
            "Satz {}: {:.1} ms{}",
            i + 1,
            dauer.as_secs_f64() * 1000.0,
            if i < 2 { " (Warmlauf)" } else { "" }
        );
        if i >= 2 {
            messungen.push(dauer);
        }
    }
    s.stoppen();
    messungen.sort_unstable();
    let quantil = |prozent: usize| messungen[(messungen.len() * prozent).div_ceil(100) - 1];
    let p95 = quantil(95);
    println!(
        "Modell: {modell}; n={}; p50={:.1} ms; p95={:.1} ms; max={:.1} ms",
        messungen.len(),
        quantil(50).as_secs_f64() * 1000.0,
        p95.as_secs_f64() * 1000.0,
        messungen.last().unwrap().as_secs_f64() * 1000.0
    );
    assert!(
        p95 <= Duration::from_millis(1500),
        "Latenztor verfehlt: p95={p95:?}"
    );
}
