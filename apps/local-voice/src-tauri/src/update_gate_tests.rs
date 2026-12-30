use super::*;

#[test]
fn installationswechsel_melden_unter_sperre_auch_identische_folgezustaende() {
    let jetzt = Instant::now();
    let mutex = Mutex::new(Gate::default());
    let mut meldungen = Vec::new();
    let mut melden = |gate: &Gate| {
        assert!(mutex.try_lock().is_err());
        meldungen.push(gate.status(None));
    };
    let mut gate = mutex.lock().unwrap();
    gate.aendern(|g| g.begin("1.2.3".into(), None, jetzt), &mut melden).unwrap();
    gate.aendern(|g| g.install(1, "1.2.3", jetzt), &mut melden).unwrap();
    // Commit darf auch nach der Frist nicht freigeben.
    gate.aendern(|g| g.expire(jetzt + FRIST), &mut melden);
    gate.aendern(|g| g.beendet(1), &mut melden);
    gate.aendern(|g| g.begin("1.2.4".into(), None, jetzt), &mut melden).unwrap();
    gate.aendern(|g| g.expire(jetzt + FRIST - Duration::from_nanos(1)), &mut melden);
    gate.aendern(|g| g.expire(jetzt + FRIST), &mut melden);
    drop(gate);
    let belegt: Vec<_> = meldungen.iter().map(|m| (m.belegt, m.installation, m.grund)).collect();
    assert_eq!(belegt, vec![
        (true, true, None), (true, true, None), (true, true, None),
        (false, false, None), (true, true, None), (true, true, None),
        (false, false, None),
    ]);
    // Gegenprobe fuer Thread-Claude: in Gate::aendern `melden(self)` entfernen;
    // dann bleibt diese Folge leer. Ohne installation im Status sind Begin/Commit frei.
}

#[test]
fn vier_zustaende_und_unlesbare_sperren_sind_belegt() {
    assert_eq!(erster_grund([Ok(false); 4]), None);
    for (i, grund) in GRUENDE.iter().enumerate() {
        for wert in [Ok(true), Err(())] {
            let mut zustand = [Ok(false); 4];
            zustand[i] = wert;
            assert_eq!(erster_grund(zustand), Some(*grund));
        }
    }
}

#[test]
fn installation_blockiert_alle_startpfade_bis_abort_oder_frist() {
    let jetzt = Instant::now();
    let mut gate = Gate::default();
    gate.begin("1.2.3".into(), None, jetzt).unwrap();
    for grund in GRUENDE {
        assert_eq!(gate.start(grund, jetzt), Err("update_laeuft"));
    }
    assert_eq!(gate.start(Grund::Diktat, jetzt + FRIST - Duration::from_secs(1)), Err("update_laeuft"));
    assert!(gate.start(Grund::Diktat, jetzt + FRIST).is_ok());
    gate.installation = None;
    gate.begin("1.2.3".into(), None, jetzt).unwrap_err();
    gate.starts.clear();
    let versuch = gate.begin("1.2.3".into(), None, jetzt).unwrap();
    gate.aufgeben(versuch).unwrap();
    assert!(gate.start(Grund::Vorlesen, jetzt).is_ok());
}

#[test]
fn startreservierung_und_belegte_manager_verhindern_installation() {
    let jetzt = Instant::now();
    for grund in GRUENDE {
        let mut gate = Gate::default();
        assert_eq!(gate.begin("1.2.3".into(), Some(grund), jetzt), Err(UpdateGateFehler::Belegt(grund)));
        let id = gate.start(grund, jetzt).unwrap();
        assert_eq!(gate.begin("1.2.3".into(), None, jetzt), Err(UpdateGateFehler::Belegt(grund)));
        gate.starts.remove(&id);
        assert!(gate.begin("1.2.3".into(), None, jetzt).is_ok());
        assert!(gate.begin("1.2.3".into(), None, jetzt).is_err());
    }
}

#[test]
fn vergifteter_mutex_wird_nicht_als_frei_gelesen() {
    let mutex = Mutex::new(false);
    let _ = std::panic::catch_unwind(|| {
        let _guard = mutex.lock().unwrap();
        panic!("synthetisch");
    });
    assert_eq!(erster_grund([mutex.lock().map(|v| *v).map_err(|_| ()), Ok(false), Ok(false), Ok(false)]), Some(Grund::Diktat));
}

#[test]
fn bestaetigte_version_und_installationsbeginn_schuetzen_die_sperre() {
    let jetzt = Instant::now();
    let mut gate = Gate::default();
    gate.begin("1.2.3".into(), None, jetzt).unwrap();
    assert!(gate.install(1, "1.2.4", jetzt).is_err());
    gate.install(1, "1.2.3", jetzt).unwrap();
    assert_eq!(gate.start(Grund::Anruf, jetzt + FRIST), Err("update_laeuft"));
    gate.beendet(1);
    assert!(gate.start(Grund::Anruf, jetzt + FRIST).is_ok());
    gate.starts.clear();
    let versuch = gate.begin("1.2.3".into(), None, jetzt).unwrap();
    assert!(gate.install(versuch, "1.2.3", jetzt + FRIST).is_err());
}

#[test]
fn alle_produktiven_startpfade_reservieren_vor_der_vorbereitung() {
    let pfade = [
        (include_str!("managers/audio.rs"), "pub fn try_start_recording_at(", "let mut state"),
        (include_str!("managers/meetings/recorder.rs"), "pub fn start_for_event(", "consent_gate("),
        (include_str!("managers/meetings/recorder.rs"), "pub fn start_playback_capture(", "crate::richtlinie::erlauben("),
        (include_str!("managers/tts/mod.rs"), "pub async fn speak_text_at(", "let max_chars"),
        (include_str!("managers/tts/mod.rs"), "pub async fn speak_text_from(", "let prepared"),
        (include_str!("managers/tts/mod.rs"), "async fn run_speak_session(", "let _ = self.app.emit("),
        (include_str!("managers/tts/mod.rs"), "pub fn reading_play(", "let (key, title"),
        (include_str!("voice_call/mod.rs"), "pub async fn voice_call_start(", "let started"),
    ];
    for (quelle, start, vorbereitung) in pfade {
        let rumpf = quelle.split_once(start).unwrap().1;
        let davor = rumpf.split_once(vorbereitung).unwrap().0;
        assert!(davor.contains("crate::update_gate::pruefe_start("), "{start}");
        // Gegenprobe: Entfernen der Reservierung muss denselben Vertrag verletzen.
        assert!(!davor.replace("crate::update_gate::pruefe_start(", "entfernt(").contains("crate::update_gate::pruefe_start("));
    }
}

#[test]
fn beenden_und_installation_schliessen_sich_aus() {
    let jetzt = Instant::now();
    let mut gate = Gate::default();
    assert!(gate.beenden_beginnen(jetzt));
    assert_eq!(gate.begin("1.2.3".into(), None, jetzt), Err(UpdateGateFehler::Belegt(Grund::Beenden)));
    let status = gate.status(None);
    assert_eq!((status.belegt, status.installation, status.grund), (true, false, Some(Grund::Beenden)));
    gate.beenden_abbrechen();
    assert!(!gate.status(None).belegt);
    gate.begin("1.2.3".into(), None, jetzt).unwrap();
    assert!(!gate.beenden_beginnen(jetzt), "schon vor dem Commit");
    // Unbestaetigt verfaellt sie, bestaetigt nie: der Installer kann noch laufen.
    assert!(gate.beenden_beginnen(jetzt + FRIST));
    assert!(gate.install(1, "1.2.3", jetzt + FRIST).is_err());
    gate.beenden_abbrechen();
    gate.begin("1.2.3".into(), None, jetzt).unwrap();
    gate.install(2, "1.2.3", jetzt).unwrap();
    assert!(!gate.beenden_beginnen(jetzt + 100 * FRIST));
    gate.beendet(2);
    assert!(gate.beenden_beginnen(jetzt));
}

#[test]
fn freigabe_loest_auch_eine_vergiftete_sperre() {
    let jetzt = Instant::now();
    let gate = Mutex::new(Gate::default());
    let _ = std::panic::catch_unwind(|| {
        let mut gate = gate.lock().unwrap();
        gate.begin("1.2.3".into(), None, jetzt).unwrap();
        panic!("synthetisch");
    });
    assert!(gate.lock().is_err());
    gesundet(&gate).aufgeben(1).unwrap();
    assert!(gate.lock().unwrap().start(Grund::Diktat, jetzt).is_ok());
}

#[test]
fn nur_die_eigene_kennung_gibt_auf_oder_installiert() {
    let jetzt = Instant::now();
    let mut gate = Gate::default();
    assert_eq!(gate.begin("1.2.3".into(), None, jetzt), Ok(1));
    assert_eq!(gate.status(None).reserviert, Some(1));
    // Fenster A: abgelaufen. Fenster B reserviert dieselbe Version.
    assert_eq!(gate.begin("1.2.3".into(), None, jetzt + FRIST), Ok(2));
    assert_eq!(gate.aufgeben(1), Err(UpdateGateFehler::AndererVersuch));
    assert_eq!(gate.install(1, "1.2.3", jetzt), Err(UpdateGateFehler::AndererVersuch));
    gate.beendet(1);
    assert_eq!(gate.status(None).reserviert, Some(2), "die alte Kennung ändert nichts");
    gate.install(2, "1.2.3", jetzt + FRIST).unwrap();
    assert_eq!(gate.status(None).reserviert, None, "eine laufende Installation gibt niemand auf");
    assert_eq!(gate.aufgeben(2), Err(UpdateGateFehler::UpdateLaeuft));
    assert_eq!(gate.aufgeben(1), Err(UpdateGateFehler::AndererVersuch));
    assert!(!gate.beenden_beginnen(jetzt + FRIST), "der Installer laeuft weiter");
    gate.beendet(2);
    assert_eq!(gate.aufgeben(2), Ok(()), "nichts mehr zu loesen");
    assert_eq!(gate.begin("1.2.3".into(), None, jetzt), Ok(3));
}

/// `ausfuehren` mit Zaehler: was gemeldet und vermerkt wurde.
fn ausgefuehrt(
    gate: &Mutex<Gate>,
    versuch: u32,
    absturz_beim: &str,
    installieren: impl FnOnce() -> Result<(), UpdateGateFehler>,
) -> (Option<Result<(), UpdateGateFehler>>, Vec<bool>) {
    let vermerke = std::cell::RefCell::new(Vec::new());
    let ergebnis = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ausfuehren(
            gate,
            versuch,
            "1.2.3",
            |_| assert_ne!(absturz_beim, "melden", "synthetisch"),
            |setzen| {
                vermerke.borrow_mut().push(setzen);
                assert_ne!(absturz_beim, "vermerken", "synthetisch");
            },
            installieren,
        )
    }));
    (ergebnis.ok(), vermerke.into_inner())
}

#[test]
fn das_ende_der_installation_gibt_in_jedem_fall_frei() {
    let jetzt = Instant::now();
    let abgelehnt = || Err(UpdateGateFehler::NichtVerfuegbar);
    // Der Absturz trifft jede Stelle zwischen Bestaetigen und Ende.
    for (stelle, vermerkt) in [
        ("gelungen", vec![true]),
        ("fehler", vec![true, false]),
        ("installieren", vec![true, false]),
        ("melden", vec![false]),
        ("vermerken", vec![true, false]),
    ] {
        let gate = Mutex::new(Gate::default());
        gate.lock().unwrap().begin("1.2.3".into(), None, jetzt).unwrap();
        let mut installiert = false;
        let (ergebnis, vermerke) = ausgefuehrt(&gate, 1, stelle, || {
            installiert = true;
            assert!(!gate.lock().unwrap().beenden_beginnen(jetzt + 100 * FRIST));
            assert_ne!(stelle, "installieren", "synthetisch");
            if stelle == "fehler" { abgelehnt() } else { Ok(()) }
        });
        let erwartet = match stelle {
            "gelungen" => Some(Ok(())),
            "fehler" => Some(abgelehnt()),
            _ => None,
        };
        assert_eq!((ergebnis, vermerke), (erwartet, vermerkt), "{stelle}");
        assert_eq!(installiert, !["melden", "vermerken"].contains(&stelle), "{stelle}");
        let mut gate = gate.lock().expect("die Sperre ist wieder benutzbar");
        assert!(gate.beenden_beginnen(jetzt), "{stelle}");
    }
}

#[test]
fn hoechstens_eine_installation_je_reservierung() {
    let jetzt = Instant::now();
    let gate = Mutex::new(Gate::default());
    gate.lock().unwrap().begin("1.2.3".into(), None, jetzt).unwrap();
    let nie = || -> Result<(), UpdateGateFehler> { panic!("zweiter Installer") };
    let (erste, _) = ausgefuehrt(&gate, 1, "", || {
        // Waehrend der ersten: dieselbe Version, dieselbe und eine fremde Kennung.
        let (zweite, vermerke) = ausgefuehrt(&gate, 1, "", nie);
        assert_eq!((zweite, vermerke), (Some(Err(UpdateGateFehler::UpdateLaeuft)), vec![]));
        let (fremde, _) = ausgefuehrt(&gate, 2, "", nie);
        assert_eq!(fremde, Some(Err(UpdateGateFehler::AndererVersuch)));
        // Die Abgewiesenen haben das Tor der ersten nicht freigegeben.
        let mut gate = gate.lock().unwrap();
        assert!(!gate.beenden_beginnen(jetzt));
        assert_eq!(gate.start(Grund::Diktat, jetzt), Err("update_laeuft"));
        Ok(())
    });
    assert_eq!(erste, Some(Ok(())));
    assert!(gate.lock().unwrap().start(Grund::Diktat, jetzt).is_ok());
    // Ohne neue Reservierung beginnt keine weitere.
    let (danach, _) = ausgefuehrt(&gate, 1, "", nie);
    assert_eq!(danach, Some(Err(UpdateGateFehler::NichtVerfuegbar)));
}
