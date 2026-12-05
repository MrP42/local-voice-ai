use super::*;

fn kern(ziele: &[&str]) -> Kern {
    Kern::neu(
        "mikrofon-1".into(),
        "de".into(),
        ziele.iter().map(|s| s.to_string()).collect(),
        CacheProfil::default(),
        Routenvorgabe::NurLokal,
    )
    .unwrap()
}

fn eingang(id: u64, von_ms: u64, bis_ms: u64, text: &str, stand: Stand) -> Erkennung {
    Erkennung {
        epoche: 0,
        kennung: id,
        von_ms,
        bis_ms,
        text: text.into(),
        stand,
    }
}

struct Lokal;
impl Uebersetzer for Lokal {
    fn route(&self) -> Route {
        Route::Lokal
    }
    fn uebersetzen(&mut self, auftrag: &Auftrag) -> Result<String, Fehler> {
        Ok(format!("{}:{}", auftrag.zielsprache(), auftrag.text()))
    }
}

fn erledigen(kern: &mut Kern, position: u64) -> Vec<Untertitel> {
    loop {
        let jobs = kern.auftraege(position, &Lokal).unwrap();
        if jobs.is_empty() {
            break;
        }
        for job in jobs {
            let result = job.ausfuehren(&mut Lokal);
            assert!(kern.annehmen(&job, result));
        }
    }
    kern.ereignisse()
}

#[test]
fn endgueltig_ersetzt_vorlaeufig_und_wiederholung_bleibt_stumm() {
    let mut k = kern(&["en"]);
    k.eingang(eingang(1, 0, 100, "Guten Tag,", Stand::Vorlaeufig))
        .unwrap();
    let vor = erledigen(&mut k, 0);
    assert_eq!(vor.len(), 1);
    k.eingang(eingang(1, 0, 150, "Guten Tag!", Stand::Endgueltig))
        .unwrap();
    let ende = erledigen(&mut k, 0);
    assert_eq!(ende.len(), 2);
    assert_eq!(ende[0].quelle.text, "Guten Tag,");
    assert_eq!(ende[0].stand, Stand::Vorlaeufig);
    assert_eq!(ende[0].bis_ms, 150);
    let ende = &ende[1..];
    assert_eq!(ende.len(), 1);
    assert_eq!(ende[0].nr, vor[0].nr);
    assert_eq!(ende[0].stand, Stand::Endgueltig);
    assert_eq!(ende[0].quelle.text, "Guten Tag!");
    k.eingang(eingang(1, 0, 150, "Guten Tag!", Stand::Endgueltig))
        .unwrap();
    assert!(erledigen(&mut k, 0).is_empty());
}

#[test]
fn epoche_verwirft_auftraege_ergebnisse_und_alte_eingaenge() {
    let mut k = kern(&["en"]);
    k.eingang(eingang(1, 100, 200, "Alt.", Stand::Endgueltig))
        .unwrap();
    let alt = k.auftraege(0, &Lokal).unwrap().remove(0);
    assert_eq!(k.wechseln(), 1);
    assert!(!k.annehmen(&alt, Ok("late".into())));
    assert!(!k.annehmen(&alt, Err(Fehler::Uebersetzung)));
    assert_eq!(
        k.eingang(eingang(2, 0, 50, "Alt.", Stand::Endgueltig)),
        Err(Fehler::AlteEpoche)
    );
    let mut neu = eingang(1, 0, 50, "Neu.", Stand::Endgueltig);
    neu.epoche = 1;
    k.eingang(neu).unwrap();
    let events = erledigen(&mut k, 0);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].epoche, 1);
    assert_eq!(events[0].von_ms, 0);
}

#[test]
fn zwei_sprachen_und_vertauschte_ergebnisse_bleiben_zeitlich_geordnet() {
    let mut k = kern(&["en", "fr", "en"]);
    k.eingang(eingang(1, 100, 200, "Eins.", Stand::Endgueltig))
        .unwrap();
    k.eingang(eingang(2, 150, 300, "Zwei.", Stand::Endgueltig))
        .unwrap();
    let jobs = k.auftraege(0, &Lokal).unwrap();
    assert_eq!(jobs.len(), 4);
    for job in jobs.iter().rev() {
        assert!(k.annehmen(job, job.ausfuehren(&mut Lokal)));
    }
    let events = k.ereignisse();
    assert_eq!(events.len(), 4);
    for lang in ["en", "fr"] {
        let events: Vec<_> = events.iter().filter(|e| e.ziel.sprache == lang).collect();
        assert_eq!(events.len(), 2);
        assert!(events[0].bis_ms <= events[1].von_ms);
        assert!(events[0].nr < events[1].nr);
    }
}

#[test]
fn satzgrenzen_komma_pause_und_zwoelf_woerter() {
    let mut k = kern(&["en"]);
    k.eingang(eingang(1, 0, 1300, "Dr. Müller hat 3.14 Euro, eins zwei drei vier fünf sechs sieben acht neun zehn elf zwölf Rest", Stand::Vorlaeufig)).unwrap();
    let events = erledigen(&mut k, 0);
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].quelle.text, "Dr. Müller hat 3.14 Euro,");
    assert_eq!(
        events[1].quelle.text,
        "eins zwei drei vier fünf sechs sieben acht neun zehn elf zwölf"
    );
    assert!(k.pause(0, 1649).unwrap().is_none());
    assert!(k.pause(0, 1650).unwrap().is_some());
    let events = erledigen(&mut k, 0);
    assert_eq!(events.last().unwrap().quelle.text, "Rest");
    assert!(events.iter().all(|e| e.stand == Stand::Vorlaeufig));
}

#[test]
fn vorlauf_begrenzt_auftraege_und_neue_revision_verwirft_alte() {
    let mut k = kern(&["en"]);
    k.eingang(eingang(1, 30_001, 31_000, "Hallo,", Stand::Vorlaeufig))
        .unwrap();
    assert!(k.auftraege(0, &Lokal).unwrap().is_empty());
    let alt = k.auftraege(1, &Lokal).unwrap().remove(0);
    k.eingang(eingang(1, 30_001, 31_000, "Welt.", Stand::Endgueltig))
        .unwrap();
    assert!(!k.annehmen(&alt, Ok("veraltet".into())));
    let events = erledigen(&mut k, 1);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].quelle.text, "Welt.");
}

#[test]
fn nur_endgueltige_ergebnisse_im_digest_cache() {
    let mut k = kern(&["en"]);
    k.eingang(eingang(1, 0, 100, "Hallo,", Stand::Vorlaeufig))
        .unwrap();
    erledigen(&mut k, 0);
    k.wechseln();
    let mut e = eingang(1, 0, 100, "Hallo,", Stand::Endgueltig);
    e.epoche = 1;
    k.eingang(e.clone()).unwrap();
    assert_eq!(k.auftraege(0, &Lokal).unwrap().len(), 1); // Vorläufiges war kein Cachetreffer.
    k.wechseln();
    e.epoche = 2;
    k.eingang(e.clone()).unwrap();
    erledigen(&mut k, 0);
    k.wechseln();
    e.epoche = 3;
    k.eingang(e).unwrap();
    assert!(k.auftraege(0, &Lokal).unwrap().is_empty());
    assert_eq!(k.ereignisse().len(), 1);
}

#[test]
fn fehler_geben_keine_inhalte_aus_und_blockieren_folgesaetze_nicht() {
    let mut k = kern(&["en"]);
    k.eingang(eingang(1, 0, 100, "GEHEIM.", Stand::Endgueltig))
        .unwrap();
    k.eingang(eingang(2, 100, 200, "Weiter.", Stand::Endgueltig))
        .unwrap();
    let jobs = k.auftraege(0, &Lokal).unwrap();
    assert!(!format!("{:?}", jobs[0]).contains("GEHEIM"));
    k.annehmen(&jobs[0], Err(Fehler::Uebersetzung));
    k.annehmen(&jobs[1], Ok("Next.".into()));
    assert_eq!(k.ereignisse()[0].quelle.text, "Weiter.");
    assert!(!format!("{:?}", Fehler::Uebersetzung).contains("GEHEIM"));
}

#[test]
fn fixtures_bilden_den_vertrag_ab() {
    for fixture in [
        include_str!("fixtures/vorlaeufig.json"),
        include_str!("fixtures/endgueltig.json"),
    ] {
        let e: Untertitel = serde_json::from_str(fixture).unwrap();
        assert_eq!(e.strom, "mikrofon-1");
        assert_eq!(e.nr, 41);
        assert_eq!(
            serde_json::to_value(&e).unwrap(),
            serde_json::from_str::<serde_json::Value>(fixture).unwrap()
        );
    }
    assert_eq!(EREIGNIS, "lva.untertitel/1");
}

#[test]
fn pause_widerruft_keinen_unveraenderten_job_und_gibt_nicht_doppelt_aus() {
    let mut k = kern(&["en"]);
    k.eingang(eingang(1, 0, 100, "Hallo,", Stand::Vorlaeufig))
        .unwrap();
    let job = k.auftraege(0, &Lokal).unwrap().remove(0);
    k.pause(0, 450).unwrap();
    assert!(k.annehmen(&job, Ok("Hello,".into())));
    assert_eq!(k.ereignisse().len(), 1);
    k.pause(0, 800).unwrap();
    assert!(erledigen(&mut k, 0).is_empty());
}

#[test]
fn korrigierte_grenzen_loeschen_ueberzaehlige_zeilen_mit_derselben_nummer() {
    let mut k = kern(&["en"]);
    k.eingang(eingang(1, 0, 200, "Hallo, Welt!", Stand::Vorlaeufig))
        .unwrap();
    let vorher = erledigen(&mut k, 0);
    assert_eq!(vorher.len(), 2);
    k.eingang(eingang(1, 0, 200, "Hallo Welt!", Stand::Endgueltig))
        .unwrap();
    let nachher = erledigen(&mut k, 0);
    assert_eq!(nachher.len(), 4);
    // Zuerst beide Vorgänger auf die neue Zeitachse setzen, dann Texte ersetzen.
    assert_eq!(nachher[0].quelle.text, "Hallo,");
    assert_eq!(nachher[1].quelle.text, "Welt!");
    assert!(nachher[..2].iter().all(|e| e.stand == Stand::Vorlaeufig));
    assert_eq!((nachher[0].bis_ms, nachher[1].von_ms), (200, 200));
    let nachher = &nachher[2..];
    assert_eq!(nachher.len(), 2);
    assert_eq!(nachher[0].nr, vorher[0].nr);
    assert_eq!(nachher[1].nr, vorher[1].nr);
    assert_eq!(nachher[1].quelle.text, "");
    assert_eq!(nachher[1].ziel.text, "");
    assert!(nachher[0].bis_ms <= nachher[1].von_ms);
}

#[test]
fn bereits_geleerte_einheiten_erhalten_bei_jeder_revision_aktuelle_zeiten() {
    let mut k = kern(&["en"]);
    k.eingang(eingang(1, 0, 100, "A, B,", Stand::Vorlaeufig))
        .unwrap();
    assert_eq!(erledigen(&mut k, 0).len(), 2);
    k.eingang(eingang(1, 0, 200, "AB,", Stand::Vorlaeufig))
        .unwrap();
    // Zwischen den letzten beiden Revisionen keine Ereignisse abholen.
    k.eingang(eingang(1, 0, 300, "ABC,", Stand::Vorlaeufig))
        .unwrap();
    let events = erledigen(&mut k, 0);
    assert_eq!(events.len(), 4);
    assert_eq!(events[0].quelle.text, "A,");
    assert_eq!(events[1].quelle.text, "B,");
    let events = &events[2..];
    assert_eq!(events.len(), 2);
    assert_eq!((events[0].nr, events[0].bis_ms), (1, 300));
    assert_eq!(
        (events[1].nr, events[1].von_ms, events[1].bis_ms),
        (2, 300, 300)
    );
    assert!(events[1].quelle.text.is_empty());
    assert!(events[1].ziel.text.is_empty());

    // Auch eine bereits ausgegebene Leerzeile braucht ein Zeitupdate.
    k.eingang(eingang(1, 0, 400, "ABC,", Stand::Vorlaeufig))
        .unwrap();
    let events = erledigen(&mut k, 0);
    assert_eq!(events.len(), 2);
    assert_eq!((events[1].von_ms, events[1].bis_ms), (400, 400));
    k.eingang(eingang(1, 0, 400, "ABC,", Stand::Vorlaeufig))
        .unwrap();
    assert!(erledigen(&mut k, 0).is_empty());
    k.pause(0, 750).unwrap();
    assert!(erledigen(&mut k, 0).is_empty());
}

#[test]
fn teilfertige_revision_korrigiert_alle_sichtbaren_zeiten_atomar() {
    let mut k = kern(&["en"]);
    k.eingang(eingang(1, 0, 100, "A, B,", Stand::Vorlaeufig))
        .unwrap();
    let vorher = erledigen(&mut k, 0);
    assert_eq!(vorher.len(), 2);
    assert_eq!(vorher[1].von_ms, 40);
    k.eingang(eingang(1, 0, 200, "A, C,", Stand::Vorlaeufig))
        .unwrap();
    let jobs = k.auftraege(0, &Lokal).unwrap();
    assert_eq!(jobs.len(), 1);
    // Kein erledigen(): C ist noch offen, B bleibt als Vorgängertext sichtbar.
    let korrektur = k.ereignisse();
    assert_eq!(korrektur.len(), 2);
    let eins = korrektur.iter().find(|e| e.nr == 1).unwrap();
    let zwei = korrektur.iter().find(|e| e.nr == 2).unwrap();
    assert_eq!((eins.von_ms, eins.bis_ms), (0, 80));
    assert_eq!((zwei.von_ms, zwei.bis_ms), (80, 200));
    assert_eq!(zwei.quelle.text, "B,");
    assert_eq!(zwei.ziel.text, "en:B,");
    assert!(k.ereignisse().is_empty());
    assert!(k.annehmen(&jobs[0], jobs[0].ausfuehren(&mut Lokal)));
    let neu = k.ereignisse();
    assert_eq!(neu.len(), 1);
    assert_eq!(neu[0].nr, 2);
    assert_eq!(neu[0].quelle.text, "C,");
    assert_eq!((neu[0].von_ms, neu[0].bis_ms), (80, 200));
}

#[test]
fn zufaellige_revisionen_erhalten_monotone_zeitachsen_je_sprache() {
    // Fester Seed und eigener Generator: reproduzierbar ohne neue Abhängigkeit.
    let mut seed = 0x1158_cafe_f00d_u64;
    let mut zufall = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        seed >> 32
    };
    let texte = [
        "A, B, C, D,",
        "AB, C,",
        "ABC,",
        "Änderung, mit Rest",
        "Ohne Grenze",
        "",
        "Neu. Noch ein Satz!",
        "eins zwei drei vier fünf sechs sieben acht neun zehn elf zwölf Rest",
    ];
    for folge in 0..64 {
        let mut k = kern(&["en", "fr"]);
        let mut zeilen = BTreeMap::new();
        let mut ausgaben = 0;
        let mut jobs = Vec::new();
        let mut mit_offenen_jobs = 0;
        for revision in 0..64 {
            let text = texte[zufall() as usize % texte.len()];
            let von = zufall() % 1000;
            let bis = von + zufall() % 2000;
            let stand = if revision == 63 {
                Stand::Endgueltig
            } else {
                Stand::Vorlaeufig
            };
            k.eingang(eingang(1, von, bis, text, stand)).unwrap();
            // Abruf unmittelbar nach Revision, Planung und jeder zufälligen
            // Erledigung; insbesondere keine vollständige Entleerung vorab.
            for schritt in 0..8 {
                if schritt == 1 {
                    jobs.extend(k.auftraege(0, &Lokal).unwrap());
                } else if schritt > 1 && !jobs.is_empty() && zufall() % 3 != 0 {
                    let index = zufall() as usize % jobs.len();
                    let job = jobs.swap_remove(index);
                    let ergebnis = if zufall() % 5 == 0 {
                        Err(Fehler::Uebersetzung)
                    } else {
                        job.ausfuehren(&mut Lokal)
                    };
                    // Überholte Jobs dürfen ebenfalls später fertig werden.
                    k.annehmen(&job, ergebnis);
                }
                if !k.offen.is_empty() {
                    mit_offenen_jobs += 1;
                }
                let events = k.ereignisse();
                ausgaben += events.len();
                for event in events {
                    zeilen.insert((event.ziel.sprache.clone(), event.nr), event);
                }
                // Konsumenten ersetzen Zeilen nach Sprache und Nummer. Daher die
                // gesamte aktuelle Ansicht prüfen, auch bei nur teilweiser Ausgabe.
                for sprache in ["en", "fr"] {
                    let mut ende = 0;
                    for ((ziel, nr), event) in &zeilen {
                        if ziel != sprache {
                            continue;
                        }
                        assert!(
                            ende <= event.von_ms && event.von_ms <= event.bis_ms,
                            "Folge {folge}, Revision {revision}, {sprache}, Nr. {nr}: \
                         Schritt {schritt}, vorheriges Ende {ende}, Zeit {}–{}",
                            event.von_ms,
                            event.bis_ms
                        );
                        ende = event.bis_ms;
                    }
                }
            }
        }
        assert!(ausgaben > 0);
        assert!(mit_offenen_jobs > 0);
    }
}

#[test]
fn neue_teilfassung_darf_vorlaeufige_grenzen_wieder_oeffnen() {
    let mut k = kern(&["en"]);
    k.eingang(eingang(1, 0, 100, "Hallo,", Stand::Vorlaeufig))
        .unwrap();
    let vor = erledigen(&mut k, 0);
    k.eingang(eingang(1, 0, 150, "Hallo Welt", Stand::Vorlaeufig))
        .unwrap();
    let leer = erledigen(&mut k, 0);
    assert_eq!(leer.len(), 2);
    assert_eq!(leer[0].quelle.text, "Hallo,");
    assert_eq!((leer[0].von_ms, leer[0].bis_ms), (150, 150));
    assert_eq!(leer[1].nr, vor[0].nr);
    assert_eq!(leer[1].stand, Stand::Vorlaeufig);
    assert!(leer[1].ziel.text.is_empty());
    k.eingang(eingang(1, 0, 200, "Hallo Welt.", Stand::Endgueltig))
        .unwrap();
    let ende = erledigen(&mut k, 0);
    assert_eq!(ende.len(), 2);
    assert!(ende[0].ziel.text.is_empty());
    assert_eq!(ende[1].nr, vor[0].nr);
    assert_eq!(ende[1].quelle.text, "Hallo Welt.");
}

#[test]
fn mehr_als_vier_sprachen_werden_nacheinander_abgearbeitet() {
    let mut k = kern(&["en", "fr", "es", "it", "pt"]);
    k.eingang(eingang(1, 0, 100, "Hallo!", Stand::Endgueltig))
        .unwrap();
    let jobs = k.auftraege(0, &Lokal).unwrap();
    assert_eq!(jobs.len(), 4);
    assert!(k.auftraege(0, &Lokal).unwrap().is_empty());
    for j in jobs {
        assert!(k.annehmen(&j, j.ausfuehren(&mut Lokal)));
    }
    assert_eq!(erledigen(&mut k, 0).len(), 5);
}

#[test]
fn leere_antwort_und_doppelte_annahme_werden_abgewiesen() {
    let mut k = kern(&["en"]);
    k.eingang(eingang(1, 0, 100, "Hallo!", Stand::Endgueltig))
        .unwrap();
    let job = k.auftraege(0, &Lokal).unwrap().remove(0);
    assert!(k.annehmen(&job, Ok("  ".into())));
    assert!(!k.annehmen(&job, Ok("Hello!".into())));
    assert!(k.ereignisse().is_empty());
}

#[test]
fn fehler_der_endfassung_entfernt_die_sichtbare_vorlaeufige_zeile() {
    let mut k = kern(&["en"]);
    k.eingang(eingang(1, 0, 100, "Ja,", Stand::Vorlaeufig))
        .unwrap();
    let vor = erledigen(&mut k, 0);
    k.eingang(eingang(1, 0, 150, "Nein!", Stand::Endgueltig))
        .unwrap();
    let job = k.auftraege(0, &Lokal).unwrap().remove(0);
    k.annehmen(&job, Err(Fehler::Uebersetzung));
    let ende = k.ereignisse();
    assert_eq!(ende.len(), 2);
    assert_eq!(ende[0].quelle.text, "Ja,");
    assert_eq!(ende[0].stand, Stand::Vorlaeufig);
    assert_eq!(ende[1].nr, vor[0].nr);
    assert_eq!(ende[1].stand, Stand::Endgueltig);
    assert!(ende[1].quelle.text.is_empty());
    assert!(ende[1].ziel.text.is_empty());
    assert!(k.ereignisse().is_empty());
}

#[test]
fn gleiche_woerter_mit_neuen_zeiten_brauchen_keinen_neuen_modellaufruf() {
    let mut k = kern(&["en"]);
    k.eingang(eingang(1, 0, 100, "Hallo,", Stand::Vorlaeufig))
        .unwrap();
    let job = k.auftraege(0, &Lokal).unwrap().remove(0);
    k.eingang(eingang(1, 0, 200, "Hallo,", Stand::Vorlaeufig))
        .unwrap();
    assert!(k.annehmen(&job, Ok("Hello,".into())));
    assert!(k.auftraege(0, &Lokal).unwrap().is_empty());
    assert_eq!(k.ereignisse()[0].bis_ms, 200);
    k.eingang(eingang(1, 0, 250, "Hallo,", Stand::Vorlaeufig))
        .unwrap();
    assert!(k.auftraege(0, &Lokal).unwrap().is_empty());
    assert_eq!(k.ereignisse()[0].bis_ms, 250);
}

#[test]
fn konfigurationswechsel_fuehrt_epoche_fort_und_verwirft_auch_identische_jobs() {
    let mut k = kern(&["en"]);
    k.eingang(eingang(1, 0, 100, "Hallo!", Stand::Endgueltig))
        .unwrap();
    let alt = k.auftraege(0, &Lokal).unwrap().remove(0);
    assert_eq!(
        k.konfigurieren(
            "de".into(),
            vec!["en".into()],
            CacheProfil::default(),
            Routenvorgabe::NurLokal
        ),
        Ok(1)
    );
    let mut e = eingang(1, 0, 100, "Hallo!", Stand::Endgueltig);
    e.epoche = 1;
    k.eingang(e).unwrap();
    assert!(!k.annehmen(&alt, Ok("old".into())));
    assert_eq!(erledigen(&mut k, 0)[0].epoche, 1);
    assert_eq!(
        k.konfigurieren(
            "de".into(),
            vec!["fr".into()],
            CacheProfil::default(),
            Routenvorgabe::NurLokal
        ),
        Ok(2)
    );
    let mut e = eingang(1, 0, 100, "Hallo!", Stand::Endgueltig);
    e.epoche = 2;
    k.eingang(e).unwrap();
    let events = erledigen(&mut k, 0);
    assert_eq!(events[0].ziel.sprache, "fr");
    assert_eq!(events[0].epoche, 2);
}

#[test]
fn nur_lokal_sperrt_externe_route_vor_dem_aufruf() {
    let mut k = kern(&["en"]);
    k.eingang(eingang(1, 0, 100, "Privat.", Stand::Endgueltig))
        .unwrap();
    let mut extern_ = Zaehler {
        route: Route::Extern,
        aufrufe: 0,
    };
    assert_eq!(k.auftraege(0, &extern_), Err(Fehler::NichtLokal));
    assert_eq!(extern_.aufrufe, 0);
    assert!(k.ereignisse().is_empty());
    let job = k.auftraege(0, &Lokal).unwrap().remove(0);
    assert_eq!(job.ausfuehren(&mut extern_), Err(Fehler::NichtLokal));
    assert_eq!(extern_.aufrufe, 0);
    let mut lokal = Zaehler {
        route: Route::Lokal,
        aufrufe: 0,
    };
    assert!(k.annehmen(&job, job.ausfuehren(&mut lokal)));
    assert_eq!(lokal.aufrufe, 1);
    assert_eq!(k.ereignisse()[0].ziel.text, "translated");
}

struct Zaehler {
    route: Route,
    aufrufe: usize,
}
impl Uebersetzer for Zaehler {
    fn route(&self) -> Route {
        self.route
    }
    fn uebersetzen(&mut self, _: &Auftrag) -> Result<String, Fehler> {
        self.aufrufe += 1;
        Ok("translated".into())
    }
}

#[test]
fn gleiche_endfassung_ersetzt_teilfassung_ohne_dessen_cache_zu_nutzen() {
    let mut k = kern(&["en"]);
    k.eingang(eingang(1, 10, 100, "Hallo,", Stand::Vorlaeufig))
        .unwrap();
    let alt = k.auftraege(0, &Lokal).unwrap().remove(0);
    assert!(k.annehmen(&alt, Ok("provisional".into())));
    let vor = k.ereignisse().remove(0);
    k.eingang(eingang(1, 10, 200, "Hallo,", Stand::Endgueltig))
        .unwrap();
    let neu = k.auftraege(0, &Lokal).unwrap().remove(0);
    assert!(!k.annehmen(&alt, Ok("late provisional".into())));
    assert!(k.annehmen(&neu, Ok("final".into())));
    let mut ausgaben = k.ereignisse();
    assert_eq!(ausgaben.len(), 2);
    assert_eq!(ausgaben[0].ziel.text, "provisional");
    assert_eq!(ausgaben[0].stand, Stand::Vorlaeufig);
    let ende = ausgaben.pop().unwrap();
    assert_eq!(vor.nr, ende.nr);
    assert_eq!(vor.stand, Stand::Vorlaeufig);
    assert_eq!(ende.stand, Stand::Endgueltig);
    assert_eq!((ende.von_ms, ende.bis_ms), (10, 200));
    let epoche = k.wechseln();
    let mut e = eingang(1, 0, 100, "Hallo,", Stand::Endgueltig);
    e.epoche = epoche;
    k.eingang(e).unwrap();
    assert!(k.auftraege(0, &Lokal).unwrap().is_empty());
    assert_eq!(k.ereignisse()[0].ziel.text, "final");
}

#[test]
fn externe_ergebnisse_sind_kein_lokaler_cachetreffer() {
    let mut k = Kern::neu(
        "mikrofon-1".into(),
        "de".into(),
        vec!["en".into()],
        CacheProfil::default(),
        Routenvorgabe::ExternErlaubt,
    )
    .unwrap();
    let mut extern_ = Zaehler {
        route: Route::Extern,
        aufrufe: 0,
    };
    k.eingang(eingang(1, 0, 100, "Hallo!", Stand::Endgueltig))
        .unwrap();
    let job = k.auftraege(0, &extern_).unwrap().remove(0);
    assert!(k.annehmen(&job, job.ausfuehren(&mut extern_)));
    assert_eq!(extern_.aufrufe, 1);
    assert_eq!(k.ereignisse().len(), 1);
    let epoche = k
        .konfigurieren(
            "de".into(),
            vec!["en".into()],
            CacheProfil::default(),
            Routenvorgabe::NurLokal,
        )
        .unwrap();
    let mut e = eingang(1, 0, 100, "Hallo!", Stand::Endgueltig);
    e.epoche = epoche;
    k.eingang(e).unwrap();
    assert_eq!(k.auftraege(0, &extern_), Err(Fehler::NichtLokal));
    assert_eq!(k.auftraege(0, &Lokal).unwrap().len(), 1);
    assert!(k.ereignisse().is_empty());
}

#[test]
fn routenwechsel_nach_der_planung_ruft_keinen_uebersetzer_auf() {
    let mut k = Kern::neu(
        "mikrofon-1".into(),
        "de".into(),
        vec!["en".into()],
        CacheProfil::default(),
        Routenvorgabe::ExternErlaubt,
    )
    .unwrap();
    k.eingang(eingang(1, 0, 100, "Hallo!", Stand::Endgueltig))
        .unwrap();
    let job = k.auftraege(0, &Lokal).unwrap().remove(0);
    let mut extern_ = Zaehler {
        route: Route::Extern,
        aufrufe: 0,
    };
    assert_eq!(job.ausfuehren(&mut extern_), Err(Fehler::RouteGeaendert));
    assert_eq!(extern_.aufrufe, 0);
    assert!(k.annehmen(&job, Err(Fehler::RouteGeaendert)));
    assert!(k.ereignisse().is_empty());
}

#[test]
fn wechsel_der_routenvorgabe_verwirft_laufende_externe_jobs() {
    let mut k = Kern::neu(
        "mikrofon-1".into(),
        "de".into(),
        vec!["en".into()],
        CacheProfil::default(),
        Routenvorgabe::ExternErlaubt,
    )
    .unwrap();
    let extern_ = Zaehler {
        route: Route::Extern,
        aufrufe: 0,
    };
    k.eingang(eingang(1, 0, 100, "Hallo!", Stand::Endgueltig))
        .unwrap();
    let alt = k.auftraege(0, &extern_).unwrap().remove(0);
    assert_eq!(
        k.konfigurieren(
            "de".into(),
            vec!["en".into()],
            CacheProfil::default(),
            Routenvorgabe::NurLokal,
        ),
        Ok(1)
    );
    assert!(!k.annehmen(&alt, Ok("late external".into())));
    assert!(k.ereignisse().is_empty());
    let mut e = eingang(1, 0, 100, "Hallo!", Stand::Endgueltig);
    e.epoche = 1;
    k.eingang(e).unwrap();
    assert_eq!(k.auftraege(0, &Lokal).unwrap().len(), 1);
}
