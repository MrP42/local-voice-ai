//! Alle Dateien sind erfunden und liegen in eigenen Testordnern.
use super::datei::{name_einordnen, quellen, Art, Name};
use super::*;
use crate::appdata_migration::{NEW_IDENTIFIER, OLD_IDENTIFIER};
use std::fs;
use std::path::Path;

const JETZT: i64 = 1_798_000_000;
const TAG: i64 = 86_400;
const MERKWORT: &str = "Merkwort-Zimtstern";

struct Ort {
    _temp: tempfile::TempDir,
    wurzel: PathBuf,
}

impl Ort {
    fn neu() -> Self {
        let temp = tempfile::tempdir().unwrap();
        // Auf dem Mac liegt der Testordner selbst hinter einem Verweis.
        let wurzel = fs::canonicalize(temp.path()).unwrap();
        // Ohne das `\\?\` von canonicalize, so wie Windows die App-Ordner nennt.
        let wurzel = PathBuf::from(wurzel.to_str().unwrap().trim_start_matches(r"\\?\"));
        let ort = Self {
            _temp: temp,
            wurzel,
        };
        fs::create_dir_all(ort.logs()).unwrap();
        ort
    }
    fn daten(&self) -> PathBuf {
        self.wurzel.join(NEW_IDENTIFIER)
    }
    fn logs(&self) -> PathBuf {
        self.daten().join("logs")
    }
    /// Wie ein eigener Prozess: teilt mit anderen nur den Datenträger.
    fn verwaltung(&self) -> Verwaltung {
        Verwaltung::neu(
            quellen(&self.logs(), &self.daten(), false),
            self.daten().join("altprotokolle"),
        )
    }
    fn protokoll(&self, name: &str) -> PathBuf {
        let pfad = self.logs().join(name);
        fs::write(&pfad, inhalt("local_voice_ai_lib::input")).unwrap();
        pfad
    }
}

fn inhalt(modul: &str) -> String {
    format!("[2026-08-17][12:03:04][{modul}][DEBUG] getippt: {MERKWORT}\n")
}

fn namen(stand: &Stand) -> Vec<&str> {
    stand.dateien.iter().map(|d| d.name.as_str()).collect()
}

fn einzige(stand: &Stand) -> &Datei {
    assert_eq!(stand.dateien.len(), 1, "{:?}", namen(stand));
    &stand.dateien[0]
}

/// Auswählen und bestätigen.
fn weg(v: &Verwaltung, stand: &Stand, ids: &[u32]) -> Result<Vec<Option<Grund>>, Grund> {
    let freigabe = v.freigeben(&stand.liste, ids)?;
    Ok(v.loeschen(freigabe, JETZT)?
        .into_iter()
        .map(|e| e.grund)
        .collect())
}

fn vorgaenge(v: &Verwaltung) -> Vec<Vorgang> {
    v.nachweis
        .lesen()
        .unwrap()
        .eintraege
        .iter()
        .map(|e| e.vorgang)
        .collect()
}

// ---------------------------------------------------------------- Eigene Läufe (lva#1356)

/// Ein Programmstart, der abstürzt oder regulär endet.
fn lauf(ort: &Ort, nr: u32, ende: bool) -> PathBuf {
    use std::io::Write;
    let zeit = format!("202701020000{nr:02}");
    let mut neu = crate::protokolldatei::oeffnen(&ort.logs(), &zeit, 7).unwrap();
    if ende {
        let schluss = neu.zaehler.as_ref().unwrap().schluss();
        neu.datei.write_all(schluss.as_bytes()).unwrap();
    }
    ort.logs().join(neu.name)
}

#[test]
fn unvollstaendige_laeufe_draengen_erst_ab_zehn_und_gehen_nur_nach_auswahl() {
    let ort = Ort::neu();
    lauf(&ort, 50, true);
    let pfade: Vec<_> = (1..=9).map(|nr| lauf(&ort, nr, false)).collect();
    // Ein laufendes Programm steht nie zur Wahl.
    let offen = crate::protokolldatei::oeffnen(&ort.logs(), "20270102000060", 7).unwrap();
    let v = ort.verwaltung();
    let stand = v.erfassen(JETZT);
    assert_eq!(stand.dateien.len(), 9);
    assert!(!stand.fragen);
    assert!(stand
        .dateien
        .iter()
        .all(|d| d.lauf && !d.draengt && d.hindernis.is_none()));
    drop(offen);

    // Der zehnte. Jetzt stehen auch die vollständigen zur Wahl.
    let stand = v.erfassen(JETZT);
    assert!(stand.fragen && stand.dateien.iter().all(|d| d.draengt));
    assert_eq!(stand.dateien.len(), 11);

    // Gelöscht wird genau das Gewählte, und nur in der gezeigten Fassung.
    let freigabe = v.freigeben(&stand.liste, &[0, 1]).unwrap();
    let text = fs::read_to_string(&pfade[1]).unwrap();
    fs::write(&pfade[1], text + "Notiz\n").unwrap();
    let gruende: Vec<_> = v.loeschen(freigabe, JETZT).unwrap();
    assert_eq!(gruende[0].grund, None);
    assert_eq!(gruende[1].grund, Some(Grund::Geaendert));
    assert!(!pfade[0].exists() && pfade[1..].iter().all(|p| p.exists()));
    assert!(!v.erfassen(JETZT).fragen);
}

#[test]
fn vierzig_megabyte_draengen_auch_mit_fremder_belegung_und_reservierung() {
    use crate::protokolldatei::{MAX_JE_LAUF, NACHFRAGE_AB};
    let ort = Ort::neu();
    lauf(&ort, 1, false);
    lauf(&ort, 2, true);
    let v = ort.verwaltung();
    let gross = ort.logs().join("local-voice-20270102000040-7.log");
    let fremd = fs::File::create(&gross).unwrap();
    fs::write(&gross, inhalt("local_voice_ai_lib::alt")).unwrap();
    fremd.set_len(NACHFRAGE_AB - MAX_JE_LAUF).unwrap();
    drop(fremd);
    assert!(!v.erfassen(JETZT).fragen);
    let laufend = crate::protokolldatei::oeffnen(&ort.logs(), "20270102000060", 7).unwrap();
    let stand = v.erfassen(JETZT);
    assert!(stand.fragen);
    assert_eq!(stand.dateien.len(), 3);
    drop(laufend);
    assert!(!v.erfassen(JETZT).fragen);
}

#[test]
fn abweichungen_an_eigenen_laeufen_werden_gemeldet_fruehere_formate_nicht() {
    let ort = Ort::neu();
    let v = ort.verwaltung();
    let pfad = |nr: u32| {
        ort.logs()
            .join(format!("local-voice-202701020000{nr:02}-7.log"))
    };
    // Von Version 0.31.37 ohne Kopf: bleibt unlöschbar liegen, ohne Nachfrage.
    fs::write(pfad(1), inhalt("local_voice_ai_lib::input")).unwrap();
    let stand = v.erfassen(JETZT);
    assert!(!stand.fragen);
    assert_eq!(einzige(&stand).hindernis, Some(Grund::Herkunft));
    fs::remove_file(pfad(1)).unwrap();

    let echt = lauf(&ort, 50, true);
    let faelle: [(&str, Grund, &dyn Fn()); 3] = [
        ("Kopie", Grund::Geaendert, &|| {
            fs::copy(&echt, pfad(2)).unwrap();
        }),
        ("fremd", Grund::Herkunft, &|| {
            fs::write(pfad(2), "Einkaufsliste\n").unwrap();
        }),
        ("zweiter Name", Grund::MehrereNamen, &|| {
            fs::hard_link(lauf(&ort, 3, true), ort.logs().join("zweiter.txt")).unwrap();
        }),
    ];
    for (fall, grund, eingriff) in faelle {
        eingriff();
        let stand = v.erfassen(JETZT);
        assert!(stand.fragen, "{fall}");
        let datei = einzige(&stand);
        assert_eq!(datei.hindernis, Some(grund), "{fall}");
        assert_eq!(v.freigeben(&stand.liste, &[0]).unwrap_err(), grund);
        // Einmal entschieden, ist Ruhe.
        v.entscheiden(&stand.liste, &[0], Vorgang::Behalten, JETZT)
            .unwrap();
        assert!(!v.erfassen(JETZT).fragen, "{fall}");
        fs::remove_file(ort.logs().join(&datei.name)).unwrap();
    }
}

// ---------------------------------------------------------------- Erfassen

#[test]
fn nur_exakte_namen_und_nachgewiesene_herkunft_sind_loeschbar() {
    for name in [
        "handy.log",
        "Handy.LOG",
        "handy_2026-08-17_12-03-04.log",
        "handy_2026-08-17_12-03-04.log.bak",
        "handy.log.vor-m3-2026-08-17",
        "handy - Kopie.log",
        "handy - Kopie (2).log",
        "handy Kopie 2.log",
    ] {
        assert_eq!(name_einordnen(name, Art::App), Some(Name::Genau), "{name}");
    }
    for name in ["handy.log.txt", "handy_2026.log", "handy - Notizen.log"] {
        assert_eq!(
            name_einordnen(name, Art::App),
            Some(Name::Aehnlich),
            "{name}"
        );
    }
    for name in [
        "handynotizen.log",
        "notiz.txt",
        "local-voice-20261230120000-7.log",
        "server.log",
    ] {
        assert_eq!(name_einordnen(name, Art::App), None, "{name}");
    }
    assert_eq!(name_einordnen("handy.log", Art::Stimmserver), None);

    let ort = Ort::neu();
    ort.protokoll("handy.log");
    ort.protokoll("handy.log.txt");
    let schreibe = |name: &str, text: String| fs::write(ort.logs().join(name), text).unwrap();
    // Kein Kopf, fremdes Programm, nur ein Zeitstempel, ähnlicher Modulname.
    schreibe("handy.log.alt", format!("Handyliste {MERKWORT}\n"));
    schreibe("handy.log.old", inhalt("fremdes_programm"));
    schreibe(
        "handy.log.1",
        format!("[2026-08-17][12:03:04][ {MERKWORT}\n"),
    );
    schreibe("handy.log.2", inhalt("local_voice_ai_library"));
    schreibe("handy_2026.log", "fremd\n".into());
    schreibe("handy.log.3", String::new());
    fs::create_dir(ort.logs().join("handy.log.bak")).unwrap();

    let stand = ort.verwaltung().erfassen(JETZT);
    let gruende: Vec<_> = stand
        .dateien
        .iter()
        .map(|d| (d.name.as_str(), d.hindernis))
        .collect();
    assert_eq!(
        gruende,
        [
            ("handy.log", None),
            ("handy.log.1", Some(Grund::Herkunft)),
            ("handy.log.2", Some(Grund::Herkunft)),
            ("handy.log.alt", Some(Grund::Herkunft)),
            ("handy.log.old", Some(Grund::Herkunft)),
            ("handy.log.txt", Some(Grund::Name)),
        ]
    );
}

#[test]
fn erfasst_werden_beide_kennungen_serverausgaben_nur_zur_anzeige() {
    let ort = Ort::neu();
    let alt = ort.wurzel.join(OLD_IDENTIFIER).join("logs");
    fs::create_dir_all(&alt).unwrap();
    fs::create_dir_all(ort.daten().join("llm")).unwrap();
    ort.protokoll("handy.log");
    fs::write(alt.join("handy.log"), inhalt("sprechstift_app_lib")).unwrap();
    fs::write(
        ort.daten().join("llm/server.crash.log"),
        "llama_model_loader: x\n",
    )
    .unwrap();
    fs::write(
        ort.daten().join("fish-speech-start.log"),
        "  File \"tools/api_server.py\"\n",
    )
    .unwrap();
    let gefunden = |portabel| {
        let quellen = quellen(&ort.logs(), &ort.daten(), portabel);
        let funde = Verwaltung::neu(quellen, ort.daten().join("x")).suchen().0;
        let paar = |f: &Fund| (f.pfad(), f.hindernis);
        funde.iter().map(paar).collect::<Vec<_>>()
    };
    // Auch mit typischer Serverzeile: Die kann jedes Programm schreiben.
    let fremd = Some(Grund::Herkunft);
    let eigene = vec![
        (ort.daten().join("fish-speech-start.log"), fremd),
        (ort.daten().join("llm").join("server.crash.log"), fremd),
        (ort.logs().join("handy.log"), None),
    ];
    // Portabel gibt es nur den Ordner neben dem Programm.
    assert_eq!(gefunden(true), eigene);
    assert_eq!(
        gefunden(false),
        [eigene, vec![(alt.join("handy.log"), None)]].concat()
    );
}

#[test]
fn ohne_bestaetigung_aendert_sich_an_keiner_datei_etwas() {
    let ort = Ort::neu();
    let pfad = ort.protokoll("handy.log");
    let bild = || {
        let m = fs::metadata(&pfad).unwrap();
        (fs::read(&pfad).unwrap(), m.modified().unwrap())
    };
    let vorher = bild();
    let v = ort.verwaltung();
    let stand = v.erfassen(JETZT);
    assert!(stand.fragen && stand.nachweis.is_none());
    // Nachsehen legt auch keinen Nachweis an.
    assert!(!ort.daten().join("altprotokolle").exists());
    v.entscheiden(&stand.liste, &[0], Vorgang::Spaeter, JETZT)
        .unwrap();
    let stand = v.erfassen(JETZT);
    v.freigeben(&stand.liste, &[0]).unwrap();
    v.entscheiden(&stand.liste, &[0], Vorgang::Behalten, JETZT)
        .unwrap();
    assert_eq!(bild(), vorher);
}

// ---------------------------------------------------------------- Später und Behalten

#[test]
fn spaeter_gilt_sieben_tage_und_keine_zurueckgestellte_uhr_verlaengert_es() {
    let ort = Ort::neu();
    ort.protokoll("handy.log");
    let v = ort.verwaltung();
    let stand = v.erfassen(JETZT);
    v.entscheiden(&stand.liste, &[0], Vorgang::Spaeter, JETZT)
        .unwrap();
    for (jetzt, fragen) in [
        (JETZT, false),
        (JETZT + 7 * TAG - 1, false),
        (JETZT + 7 * TAG, true),
        (JETZT - 1, true),
        (JETZT - 300 * TAG, true),
    ] {
        // Ein neuer Start fragt wie der laufende.
        let stand = ort.verwaltung().erfassen(jetzt);
        assert_eq!(stand.fragen, fragen, "{}", jetzt - JETZT);
        // Der Hinweis bleibt in jedem Fall stehen.
        assert_ne!(einzige(&stand).entscheidung, Entscheidung::Behalten);
    }
}

#[test]
fn behalten_gilt_nur_fuer_diese_fassung() {
    let ort = Ort::neu();
    let pfad = ort.protokoll("handy.log");
    let v = ort.verwaltung();
    let stand = v.erfassen(JETZT);
    v.entscheiden(&stand.liste, &[0], Vorgang::Behalten, JETZT)
        .unwrap();
    let spaeter = ort.verwaltung().erfassen(JETZT + 400 * TAG);
    assert!(!spaeter.fragen);
    assert_eq!(einzige(&spaeter).entscheidung, Entscheidung::Behalten);
    // Eine ältere Version schreibt weiter hinein, oder es kommt eine Datei dazu.
    let mehr = inhalt("local_voice_ai_lib").repeat(2);
    fs::write(&pfad, mehr).unwrap();
    let stand = v.erfassen(JETZT);
    assert!(stand.fragen);
    assert_eq!(einzige(&stand).entscheidung, Entscheidung::Offen);
    v.entscheiden(&stand.liste, &[0], Vorgang::Behalten, JETZT)
        .unwrap();
    ort.protokoll("handy - Kopie.log");
    let stand = v.erfassen(JETZT);
    assert!(stand.fragen);
    assert_eq!(stand.dateien[0].entscheidung, Entscheidung::Offen);
    assert_eq!(stand.dateien[1].entscheidung, Entscheidung::Behalten);
}

// ---------------------------------------------------------------- Löschen

#[test]
fn geloescht_wird_nur_das_ausgewaehlte_und_nur_mit_freigabe() {
    let ort = Ort::neu();
    let bleibt = ort.protokoll("handy.log");
    let geht = ort.protokoll("handy.log.alt");
    let v = ort.verwaltung();
    let stand = v.erfassen(JETZT);
    // Erfundene Listen und Nummern.
    let abgelehnt = |liste: &str, ids: &[u32]| v.freigeben(liste, ids).err();
    assert_eq!(abgelehnt("erfunden", &[0]), Some(Grund::Veraltet));
    assert_eq!(abgelehnt(&stand.liste, &[7]), Some(Grund::Veraltet));
    assert_eq!(abgelehnt(&stand.liste, &[]), Some(Grund::Veraltet));

    let freigabe = v.freigeben(&stand.liste, &[1, 1]).unwrap();
    assert!(geht.exists(), "die Auswahl allein löscht nichts");
    let ergebnis = v.loeschen(freigabe, JETZT).unwrap();
    assert_eq!(ergebnis.len(), 1);
    assert_eq!(
        (ergebnis[0].name.as_str(), ergebnis[0].grund),
        ("handy.log.alt", None)
    );
    assert!(bleibt.exists() && !geht.exists());
    assert_eq!(vorgaenge(&v), [Vorgang::Bestaetigt, Vorgang::Geloescht]);
    // Die Liste ist verbraucht.
    assert_eq!(abgelehnt(&stand.liste, &[0]), Some(Grund::Veraltet));
}

#[test]
fn das_fenster_nennt_jede_datei_die_der_durchgang_loescht() {
    let ort = Ort::neu();
    for nr in 0..MAX_JE_FRAGE + 2 {
        ort.protokoll(&format!("handy_2026-08-17_12-03-{nr:02}.log"));
    }
    let v = ort.verwaltung();
    let stand = v.erfassen(JETZT);
    let alle: Vec<u32> = stand.dateien.iter().map(|d| d.id).collect();
    let freigabe = v.freigeben(&stand.liste, &alle).unwrap();
    let (kopf, text) = bestaetigungstext(&freigabe.funde, true);
    assert_eq!(kopf, "Diese 40 Dateien endgültig löschen?");
    assert_eq!(text.matches(&*ort.logs().to_string_lossy()).count(), 1);
    assert!(freigabe.funde.iter().all(|f| text.contains(&f.name)));
    assert!(!text.contains(MERKWORT));
    assert_eq!(v.loeschen(freigabe, JETZT).unwrap().len(), MAX_JE_FRAGE);
    assert_eq!(v.erfassen(JETZT).dateien.len(), 2);
}

#[test]
fn eine_abgelaufene_oder_ueberholte_freigabe_gilt_nicht() {
    let ort = Ort::neu();
    let pfad = ort.protokoll("handy.log");
    let v = ort.verwaltung();
    let stand = v.erfassen(JETZT);
    if let Some(frueher) = Instant::now().checked_sub(FREIGABE_GILT) {
        let mut alt = v.freigeben(&stand.liste, &[0]).unwrap();
        alt.seit = frueher;
        assert_eq!(v.loeschen(alt, JETZT), Err(Grund::Veraltet));
    }
    // „Später“, während das Bestätigungsfenster noch offen ist.
    let offen = v.freigeben(&stand.liste, &[0]).unwrap();
    v.entscheiden(&stand.liste, &[0], Vorgang::Spaeter, JETZT)
        .unwrap();
    assert_eq!(v.loeschen(offen, JETZT), Err(Grund::Veraltet));
    assert!(pfad.exists());
}

#[test]
fn jede_aenderung_nach_der_bestaetigung_rettet_die_datei() {
    type Eingriff = fn(&Path);
    let gleich_lang = |p: &Path| {
        let zeit = fs::metadata(p).unwrap().modified().unwrap();
        let anders = fs::read_to_string(p).unwrap().replace("Zimt", "Zucker")[..]
            .chars()
            .take(fs::metadata(p).unwrap().len() as usize)
            .collect::<String>();
        fs::write(p, anders).unwrap();
        // Auch die Änderungszeit ist zurückgesetzt: Der Fingerabdruck merkt es trotzdem.
        fs::File::options()
            .write(true)
            .open(p)
            .unwrap()
            .set_modified(zeit)
            .unwrap();
    };
    let ausgetauscht = |p: &Path| {
        // Gleicher Inhalt, gleiche Zeit, aber ein anderes Objekt.
        let zeit = fs::metadata(p).unwrap().modified().unwrap();
        let text = fs::read(p).unwrap();
        fs::rename(p, p.with_file_name("weg.txt")).unwrap();
        fs::write(p, text).unwrap();
        fs::File::options()
            .write(true)
            .open(p)
            .unwrap()
            .set_modified(zeit)
            .unwrap();
    };
    let eingriffe: [(Eingriff, Grund); 4] = [
        (gleich_lang, Grund::Geaendert),
        (ausgetauscht, Grund::Geaendert),
        (
            |p| fs::hard_link(p, p.with_file_name("zweiter.txt")).unwrap(),
            Grund::MehrereNamen,
        ),
        (|p| fs::remove_file(p).unwrap(), Grund::Geaendert),
    ];
    for (nr, (eingriff, grund)) in eingriffe.into_iter().enumerate() {
        let ort = Ort::neu();
        let pfad = ort.protokoll("handy.log");
        let v = ort.verwaltung();
        let stand = v.erfassen(JETZT);
        let freigabe = v.freigeben(&stand.liste, &[0]).unwrap();
        eingriff(&pfad);
        let bild = fs::read(&pfad).ok();
        let ergebnis = v.loeschen(freigabe, JETZT).unwrap();
        assert_eq!(ergebnis[0].grund, Some(grund), "Eingriff {nr}");
        assert_eq!(fs::read(&pfad).ok(), bild, "Eingriff {nr}");
        assert_eq!(
            vorgaenge(&v),
            [Vorgang::Bestaetigt, Vorgang::Fehlgeschlagen]
        );
    }
}

#[test]
fn hardlinks_sind_nicht_waehlbar_aber_entscheidbar() {
    let ort = Ort::neu();
    let pfad = ort.protokoll("handy.log");
    fs::hard_link(&pfad, ort.logs().join("zweiter.txt")).unwrap();
    let v = ort.verwaltung();
    let stand = v.erfassen(JETZT);
    assert_eq!(einzige(&stand).hindernis, Some(Grund::MehrereNamen));
    assert_eq!(
        v.freigeben(&stand.liste, &[0]).err(),
        Some(Grund::MehrereNamen)
    );
    v.entscheiden(&stand.liste, &[0], Vorgang::Behalten, JETZT)
        .unwrap();
    assert!(!v.erfassen(JETZT).fragen);
}

#[cfg(unix)]
#[test]
fn verweisen_folgt_die_app_nirgends() {
    use std::os::unix::fs::symlink;
    let ort = Ort::neu();
    let ziel = ort.wurzel.join("fremd.txt");
    fs::write(&ziel, inhalt("local_voice_ai_lib")).unwrap();
    symlink(&ziel, ort.logs().join("handy.log")).unwrap();
    let v = ort.verwaltung();
    let stand = v.erfassen(JETZT);
    assert_eq!(einzige(&stand).hindernis, Some(Grund::Verweis));
    assert_eq!(v.freigeben(&stand.liste, &[0]).err(), Some(Grund::Verweis));

    // Umgeleitet irgendwo darüber: Die App sieht nicht hinein und sagt es einmal.
    let ort = Ort::neu();
    ort.protokoll("handy.log");
    let verweis = ort.wurzel.join("verweis");
    symlink(ort.daten(), &verweis).unwrap();
    let v = Verwaltung::neu(
        quellen(&verweis.join("logs"), &verweis, true),
        verweis.join("altprotokolle"),
    );
    let stand = v.erfassen(JETZT);
    assert!(stand.dateien.is_empty());
    let grund = Grund::Verweis;
    let pfad = verweis.to_string_lossy().into_owned();
    assert_eq!(stand.ungeprueft, [Ordner { pfad, grund }]);

    // Nach der Bestätigung umgeleitet: Es bleibt alles.
    let ort = Ort::neu();
    ort.protokoll("handy.log");
    let v = ort.verwaltung();
    let stand = v.erfassen(JETZT);
    let freigabe = v.freigeben(&stand.liste, &[0]).unwrap();
    let beiseite = ort.daten().join("beiseite");
    fs::rename(ort.logs(), &beiseite).unwrap();
    symlink(&beiseite, ort.logs()).unwrap();
    assert_eq!(
        v.loeschen(freigabe, JETZT).unwrap()[0].grund,
        Some(Grund::Verweis)
    );
    assert!(beiseite.join("handy.log").exists());
}

// ---------------------------------------------------------------- Zwei Fenster, Absturz, Nachweis

#[test]
fn eine_entscheidung_anderswo_macht_liste_und_freigabe_ungueltig() {
    let ort = Ort::neu();
    let pfad = ort.protokoll("handy.log");
    let (a, b) = (ort.verwaltung(), ort.verwaltung());
    let (stand_a, stand_b) = (a.erfassen(JETZT), b.erfassen(JETZT));
    let freigabe = a.freigeben(&stand_a.liste, &[0]).unwrap();
    b.entscheiden(&stand_b.liste, &[0], Vorgang::Behalten, JETZT)
        .unwrap();
    assert_eq!(a.loeschen(freigabe, JETZT), Err(Grund::Veraltet));
    assert_eq!(
        a.freigeben(&stand_a.liste, &[0]).err(),
        Some(Grund::Veraltet)
    );
    assert_eq!(
        a.entscheiden(&stand_a.liste, &[0], Vorgang::Spaeter, JETZT),
        Err(Grund::Veraltet)
    );
    assert!(pfad.exists());
    assert_eq!(vorgaenge(&a), [Vorgang::Behalten]);
}

#[test]
fn arbeitet_ein_anderes_fenster_gerade_entscheidet_keines_daneben() {
    let ort = Ort::neu();
    let pfad = ort.protokoll("handy.log");
    let (a, b) = (ort.verwaltung(), ort.verwaltung());
    let stand = a.erfassen(JETZT);
    let freigabe = a.freigeben(&stand.liste, &[0]).unwrap();
    let sperre = b.nachweis.sperren().unwrap();
    assert_eq!(a.loeschen(freigabe, JETZT), Err(Grund::Benutzt));
    assert!(pfad.exists() && vorgaenge(&a).is_empty());
    drop(sperre);
    // Gleichzeitig: Genau eine von beiden Bestätigungen gilt.
    let stand_b = b.erfassen(JETZT);
    let freigabe_a = a.freigeben(&stand.liste, &[0]).unwrap();
    let freigabe_b = b.freigeben(&stand_b.liste, &[0]).unwrap();
    let ergebnisse = std::thread::scope(|s| {
        let a = s.spawn(|| a.loeschen(freigabe_a, JETZT));
        let b = s.spawn(|| b.loeschen(freigabe_b, JETZT));
        [a.join().unwrap(), b.join().unwrap()]
    });
    assert_eq!(ergebnisse.iter().filter(|e| e.is_ok()).count(), 1);
    assert!(ergebnisse.contains(&Err(Grund::Veraltet)));
    assert!(!pfad.exists());
}

#[test]
fn nach_einem_absturz_wird_nie_von_selbst_weitergeloescht() {
    let ort = Ort::neu();
    let da = ort.protokoll("handy.log");
    let weg = ort.protokoll("handy.log.alt");
    let v = ort.verwaltung();
    let stand = v.erfassen(JETZT);
    v.freigeben(&stand.liste, &[0, 1]).unwrap();
    // Absturz: Die Bestätigung steht fest, eine Datei ist schon weg, kein Ergebnis mehr geschrieben.
    let bestaetigt: Vec<Eintrag> = v
        .auswahl(&stand.liste, &[0, 1])
        .unwrap()
        .0
        .iter()
        .map(|f| Eintrag::neu(f, Vorgang::Bestaetigt, None, JETZT))
        .collect();
    let sperre = v.nachweis.sperren().unwrap();
    v.nachweis.anhaengen(&sperre, &bestaetigt).unwrap();
    drop(sperre);
    fs::remove_file(&weg).unwrap();

    let neu = ort.verwaltung();
    let stand = neu.erfassen(JETZT);
    assert!(da.exists() && stand.fragen);
    assert!(einzige(&stand).abgebrochen);
    use Vorgang::{Abgebrochen, Bestaetigt, Verschwunden};
    let erwartet = [Bestaetigt, Bestaetigt, Abgebrochen, Verschwunden];
    assert_eq!(vorgaenge(&neu), erwartet);
    // Nur einmal nachgetragen.
    neu.erfassen(JETZT);
    assert_eq!(vorgaenge(&neu), erwartet);
}

#[test]
fn ohne_nachweis_wird_nichts_geloescht() {
    let ort = Ort::neu();
    let pfad = ort.protokoll("handy.log");
    // Statt der Datei liegt dort ein Ordner.
    fs::create_dir_all(ort.daten().join("altprotokolle/entscheidungen.jsonl")).unwrap();
    let v = ort.verwaltung();
    let stand = v.erfassen(JETZT);
    assert!(stand.fragen);
    assert_eq!(weg(&v, &stand, &[0]), Err(Grund::Nachweis));
    assert_eq!(
        v.entscheiden(&stand.liste, &[0], Vorgang::Behalten, JETZT),
        Err(Grund::Nachweis)
    );
    assert!(pfad.exists());
}

#[test]
fn der_nachweis_nennt_alles_ausser_dem_inhalt_und_uebersteht_halbe_zeilen() {
    let ort = Ort::neu();
    ort.protokoll("handy.log");
    let v = ort.verwaltung();
    let stand = v.erfassen(JETZT);
    v.entscheiden(&stand.liste, &[0], Vorgang::Spaeter, JETZT)
        .unwrap();
    let pfad = v.nachweis.pfad();
    let ganz = fs::read_to_string(&pfad).unwrap();
    // Absturz mitten in der nächsten Zeile.
    fs::write(&pfad, format!("{ganz}{}", &ganz[..ganz.len() / 2])).unwrap();
    let stand = v.erfassen(JETZT);
    assert!(!stand.fragen);
    assert_eq!(weg(&v, &stand, &[0]), Ok(vec![None]));
    use Vorgang::{Bestaetigt, Geloescht, Spaeter};
    assert_eq!(vorgaenge(&v), [Spaeter, Bestaetigt, Geloescht]);
    let text = fs::read_to_string(&pfad).unwrap();
    assert!(!text.contains(MERKWORT) && !text.contains("getippt"));
    for feld in [
        "handy.log",
        "sha256",
        "volume",
        "groesse",
        "geaendert",
        "zeit",
        "app",
    ] {
        assert!(text.contains(feld), "{feld}");
    }
}

// ---------------------------------------------------------------- Nur Windows

#[cfg(windows)]
#[test]
fn windows_zusatzstroeme_und_geoeffnete_dateien_bleiben() {
    let ort = Ort::neu();
    let pfad = ort.protokoll("handy.log");
    let v = ort.verwaltung();
    let stand = v.erfassen(JETZT);
    assert_eq!(einzige(&stand).hindernis, None);

    // Geöffnet von einem anderen Programm.
    let freigabe = v.freigeben(&stand.liste, &[0]).unwrap();
    let offen = fs::File::open(&pfad).unwrap();
    assert_eq!(
        v.loeschen(freigabe, JETZT).unwrap()[0].grund,
        Some(Grund::Benutzt)
    );
    drop(offen);

    // Ein Zusatzstrom kommt nach der Bestätigung dazu. Er ändert auch die Zeit, gemeldet wird der Strom.
    let stand = v.erfassen(JETZT);
    let freigabe = v.freigeben(&stand.liste, &[0]).unwrap();
    let strom = format!("{}:notiz", pfad.display());
    fs::write(&strom, "wichtig").unwrap();
    assert_eq!(
        v.loeschen(freigabe, JETZT).unwrap()[0].grund,
        Some(Grund::Zusatz)
    );
    assert_eq!(fs::read_to_string(&strom).unwrap(), "wichtig");
    let stand = v.erfassen(JETZT);
    assert_eq!(einzige(&stand).hindernis, Some(Grund::Zusatz));
}

#[cfg(windows)]
#[test]
fn windows_junctions_werden_nicht_verfolgt() {
    let junction = |von: &Path, nach: &Path| {
        let ok = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(von)
            .arg(nach)
            .output()
            .unwrap();
        assert!(ok.status.success());
    };
    let ort = Ort::neu();
    ort.protokoll("handy.log");
    let v = ort.verwaltung();
    let stand = v.erfassen(JETZT);
    let freigabe = v.freigeben(&stand.liste, &[0]).unwrap();
    let beiseite = ort.daten().join("beiseite");
    fs::rename(ort.logs(), &beiseite).unwrap();
    junction(&ort.logs(), &beiseite);
    assert_eq!(
        v.loeschen(freigabe, JETZT).unwrap()[0].grund,
        Some(Grund::Verweis)
    );
    let stand = v.erfassen(JETZT);
    assert!(stand.dateien.is_empty());
    assert_eq!(stand.ungeprueft[0].grund, Grund::Verweis);
    assert!(beiseite.join("handy.log").exists());
}
