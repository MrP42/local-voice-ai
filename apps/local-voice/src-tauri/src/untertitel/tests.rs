use super::*;
use crate::live_uebersetzung::{Route, Stand};

#[test]
fn systemton_nur_auf_windows_vor_jedem_start_verfuegbar() {
    for plattform in ["macos", "linux", "ios", "android", "unbekannt"] {
        assert_eq!(
            pruefe_quelle(true, plattform),
            Err("quelle_nicht_verfuegbar")
        );
        assert_eq!(pruefe_quelle(false, plattform), Ok(()));
    }
    assert_eq!(pruefe_quelle(true, "windows"), Ok(()));
}

struct Fake;
impl Uebersetzer for Fake {
    fn route(&self) -> Route {
        Route::Lokal
    }
    fn uebersetzen(&mut self, a: &Auftrag) -> Result<String, Fehler> {
        Ok(format!("{}: {}", a.zielsprache(), a.text()))
    }
}

fn sitzung() -> Sitzung {
    Sitzung::neu(
        "test".into(),
        "de".into(),
        vec!["en".into(), "fr".into()],
        CacheProfil::default(),
    )
    .unwrap()
}
fn erkannt(stand: Stand, text: &str) -> Erkennung {
    Erkennung {
        epoche: 0,
        kennung: 1,
        von_ms: 0,
        bis_ms: 800,
        text: text.into(),
        stand,
    }
}

#[test]
fn fake_erkennung_original_sofort_uebersetzungen_ersetzen_vorlaeufig() {
    let mut s = sitzung();
    let mut events = Vec::new();
    s.eingang(erkannt(Stand::Vorlaeufig, "Hallo,"), |e| events.push(e))
        .unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].ziel.text, "Hallo,");
    assert_eq!(events[0].stand, Stand::Vorlaeufig);
    for a in s.auftraege(&Fake).unwrap() {
        let r = a.ausfuehren(&mut Fake);
        s.annehmen(&a, r, |e| events.push(e));
    }
    s.eingang(erkannt(Stand::Endgueltig, "Hallo, Welt!"), |e| {
        events.push(e)
    })
    .unwrap();
    loop {
        let jobs = s.auftraege(&Fake).unwrap();
        if jobs.is_empty() {
            break;
        }
        for a in jobs {
            let r = a.ausfuehren(&mut Fake);
            s.annehmen(&a, r, |e| events.push(e));
        }
    }
    for lang in ["en", "fr"] {
        let translated: Vec<_> = events.iter().filter(|e| e.ziel.sprache == lang).collect();
        assert!(translated.len() >= 3);
        let finals: Vec<_> = translated
            .iter()
            .filter(|e| e.stand == Stand::Endgueltig)
            .collect();
        assert_eq!(finals.len(), 2);
        assert_eq!(translated[0].nr, finals[0].nr);
        assert!(finals[0].nr < finals[1].nr);
    }
}

#[test]
fn stopp_verwirft_laufende_antwort_und_weitere_erkennung() {
    let mut s = sitzung();
    s.eingang(erkannt(Stand::Endgueltig, "Hallo."), |_| {})
        .unwrap();
    let jobs = s.auftraege(&Fake).unwrap();
    s.stoppen();
    s.stoppen();
    let mut events = Vec::new();
    for a in jobs {
        s.annehmen(&a, Ok("zu spät".into()), |e| events.push(e));
    }
    assert!(s
        .eingang(erkannt(Stand::Endgueltig, "spät"), |e| events.push(e))
        .is_err());
    assert!(s.auftraege(&Fake).unwrap().is_empty());
    assert!(events.is_empty());
}

#[test]
fn befehle_startfehler_belegt_stopp_neustart() {
    let mut slot = Steuerung::<u8>::default();
    let mut starts = 0;
    assert_eq!(
        slot.starten(false, || {
            starts += 1;
            Ok(1)
        }),
        Err("no_local_model")
    );
    assert_eq!(starts, 0);
    assert_eq!(
        slot.starten(true, || Err("capture_failed")),
        Err("capture_failed")
    );
    assert!(slot.starten(true, || Ok(1)).is_ok());
    assert_eq!(
        slot.starten(true, || panic!("kein zweiter Capture")),
        Err("already_running")
    );
    assert_eq!(slot.stoppen(), Some(1));
    assert_eq!(slot.stoppen(), None);
    assert!(slot.starten(true, || Ok(2)).is_ok());
}

#[test]
fn externe_route_versendet_nichts() {
    struct Cloud;
    impl Uebersetzer for Cloud {
        fn route(&self) -> Route {
            Route::Extern
        }
        fn uebersetzen(&mut self, _: &Auftrag) -> Result<String, Fehler> {
            panic!("Cloud verboten")
        }
    }
    let mut s = sitzung();
    s.eingang(erkannt(Stand::Endgueltig, "Hallo."), |_| {})
        .unwrap();
    assert_eq!(s.auftraege(&Cloud).unwrap_err(), Fehler::NichtLokal);
}

#[test]
fn momentaufnahme_veraendert_weder_vad_noch_endfassung() {
    use crate::managers::meetings::segmenter::{test_support::*, SegmenterConfig, VadSegmenter};
    let cfg = SegmenterConfig {
        hangover_ms: 350,
        min_speech_ms: 120,
        ..Default::default()
    };
    let mut mit = VadSegmenter::new(EnergyVad::boxed(), cfg.clone());
    let mut ohne = VadSegmenter::new(EnergyVad::boxed(), cfg);
    let audio = loud(600);
    assert!(mit.push(&audio).is_empty());
    assert!(ohne.push(&audio).is_empty());
    let teil = mit.momentaufnahme().unwrap();
    assert_eq!(teil.samples, audio);
    assert_eq!(teil.vad_end_ms, 600);
    assert_eq!(mit.momentaufnahme().unwrap(), teil);
    let pause = zeros(360);
    let enden = mit.push(&pause);
    assert_eq!(enden, ohne.push(&pause));
    assert_eq!(enden.len(), 1);
    assert_eq!(enden[0].offset_ms, teil.offset_ms);
    assert_eq!(enden[0].vad_end_ms, teil.vad_end_ms);
    assert!(mit.momentaufnahme().is_none());
    assert!(mit.flush().is_empty());
}

#[test]
fn echte_nebenlaeufigkeit_stopp_wartet_nicht_auf_uebersetzer() {
    use std::sync::{mpsc, Arc, Mutex};
    let s = Arc::new(Mutex::new(sitzung()));
    s.lock()
        .unwrap()
        .eingang(erkannt(Stand::Endgueltig, "Hallo."), |_| {})
        .unwrap();
    let a = s.lock().unwrap().auftraege(&Fake).unwrap().remove(0);
    let (fertig_tx, fertig_rx) = mpsc::channel();
    let (start_tx, start_rx) = mpsc::channel();
    let worker = s.clone();
    let h = std::thread::spawn(move || {
        start_tx.send(()).unwrap();
        fertig_rx.recv().unwrap(); // Fake einer noch laufenden nativen Inferenz.
        worker
            .lock()
            .unwrap()
            .annehmen(&a, Ok("verspätet".into()), |_| panic!("späte Ausgabe"));
    });
    start_rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap();
    s.lock().unwrap().stoppen();
    fertig_tx.send(()).unwrap();
    h.join().unwrap();
}

#[test]
fn ueberholter_uebersetzungsfehler_wird_nicht_angenommen() {
    let mut s = sitzung();
    s.eingang(erkannt(Stand::Vorlaeufig, "Hallo,"), |_| {})
        .unwrap();
    let a = s.auftraege(&Fake).unwrap().remove(0);
    s.eingang(erkannt(Stand::Endgueltig, "Guten Tag!"), |_| {})
        .unwrap();
    assert!(!s.annehmen(&a, Err(Fehler::Uebersetzung), |_| panic!(
        "veraltete Ausgabe"
    )));
    assert!(!s.auftraege(&Fake).unwrap().is_empty());
}

#[test]
fn langsame_uebersetzung_begrenzt_auch_den_kernrueckstand() {
    let mut s = sitzung();
    s.eingang(erkannt(Stand::Endgueltig, "Hallo."), |_| {})
        .unwrap();
    let mut spaet = erkannt(Stand::Endgueltig, "Zu spät.");
    spaet.kennung = 2;
    spaet.von_ms = 31_000;
    spaet.bis_ms = 32_000;
    assert_eq!(
        s.eingang(spaet.clone(), |_| {}),
        Err("translation_overflow")
    );
    for a in s.auftraege(&Fake).unwrap() {
        let r = a.ausfuehren(&mut Fake);
        s.annehmen(&a, r, |_| {});
    }
    // Nach Auslieferung wird auch nach langer Stille wieder angenommen.
    assert!(s.eingang(spaet, |_| {}).is_ok());
}
