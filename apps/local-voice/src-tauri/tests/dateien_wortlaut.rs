//! #1424. Alle Zeichenketten im App-Code zählen, auch in Attributen und Makros.

use regex::Regex;
use std::path::Path;

fn testdatei(name: &str) -> bool {
    name == "tests.rs"
        || name == "test.rs"
        || name.starts_with("tests_")
        || name.starts_with("test_")
        || name.ends_with("_tests.rs")
        || name.ends_with("_test.rs")
        || name.ends_with("_quelltests.rs")
        || matches!(name, "ablage_vektoren.rs" | "ablage_vektoren_zusatz.rs")
}

// Kommentare und Literale zuerst erkennen. Damit bleiben auch //, /* und Klammern
// innerhalb eines Literals Teil des Texts. Rohstrings enden mit derselben Zahl #.
fn dekodieren(text: &str) -> String {
    let mut zeichen = text.chars().peekable();
    let mut sichtbar = String::new();
    while let Some(c) = zeichen.next() {
        if c != '\\' {
            sichtbar.push(c);
            continue;
        }
        let c = match zeichen.next().unwrap() {
            'x' => {
                let hex = zeichen.by_ref().take(2).collect::<String>();
                char::from(u8::from_str_radix(&hex, 16).unwrap())
            }
            'u' => {
                assert_eq!(zeichen.next(), Some('{'));
                let hex = zeichen
                    .by_ref()
                    .take_while(|&c| c != '}')
                    .filter(|&c| c != '_')
                    .collect::<String>();
                char::from_u32(u32::from_str_radix(&hex, 16).unwrap()).unwrap()
            }
            '\n' => {
                while zeichen.next_if(|c| c.is_ascii_whitespace()).is_some() {}
                continue;
            }
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            '0' => '\0',
            c => c,
        };
        sichtbar.push(c);
    }
    sichtbar
}

fn literale(quelle: &str, token: &Regex) -> Vec<(usize, String)> {
    let mut funde = Vec::new();
    let mut verkettungen = Vec::<(usize, String)>::new();
    let mut pos = 0;
    let mut test = false;
    let mut tiefe = 0;
    while let Some(treffer) = token.find_at(quelle, pos) {
        let wort = treffer.as_str();
        pos = treffer.end();
        if wort == "/*" {
            let mut offen = 1;
            while offen > 0 {
                if quelle[pos..].starts_with("/*") {
                    offen += 1;
                    pos += 2;
                } else if quelle[pos..].starts_with("*/") {
                    offen -= 1;
                    pos += 2;
                } else {
                    pos += quelle[pos..].chars().next().unwrap().len_utf8();
                }
            }
        } else if wort.starts_with("//") {
            continue;
        } else if wort.starts_with('r') {
            let ende = format!("\"{}", &wort[1..wort.len() - 1]);
            let laenge = quelle[pos..].find(&ende).expect("Rohstring ohne Ende");
            if !test {
                let text = &quelle[pos..pos + laenge];
                if let Some((_, gesamt)) = verkettungen.last_mut() {
                    gesamt.push_str(text);
                } else {
                    funde.push((treffer.start(), text.to_owned()));
                }
            }
            pos += laenge + ende.len();
        } else if wort.starts_with('"') {
            if !test {
                let text = dekodieren(&wort[1..wort.len() - 1]);
                if let Some((_, gesamt)) = verkettungen.last_mut() {
                    gesamt.push_str(&text);
                } else {
                    funde.push((treffer.start(), text));
                }
            }
        } else if !test && wort.starts_with("concat") {
            verkettungen.push((treffer.start(), String::new()));
        } else if !test && !verkettungen.is_empty() && matches!(wort, ")" | "]" | "}") {
            let (start, text) = verkettungen.pop().unwrap();
            if let Some((_, gesamt)) = verkettungen.last_mut() {
                gesamt.push_str(&text);
            } else {
                funde.push((start, text));
            }
        } else if !test && wort.starts_with('\'') && !verkettungen.is_empty() {
            let text = dekodieren(&wort[1..wort.len() - 1]);
            verkettungen.last_mut().unwrap().1.push_str(&text);
        } else if wort.starts_with('#') && !test {
            test = true;
        } else if test {
            match wort {
                "{" => tiefe += 1,
                "}" => {
                    tiefe -= 1;
                    test = tiefe > 0;
                }
                ";" if tiefe == 0 => test = false,
                _ => {}
            }
        }
    }
    funde
}

fn token() -> Regex {
    Regex::new(concat!(
        r#"//[^\n]*|/\*|r#*"|"(?:\\[\s\S]|[^"\\])*""#,
        r#"|'(?:\\(?:u\{[\da-fA-F_]+\}|x[\da-fA-F]{2}|.)|[^'\\\n])'"#,
        r"|#\s*\[\s*(?:\w+::)*test\s*(?:\([^\]]*\))?\s*\]",
        r"|#\s*\[\s*cfg\s*\(\s*(?:all\s*\(\s*(?:\w+\s*,\s*)*)?test\b[^\]]*\]",
        r"|\bconcat\s*!\s*[(\[{]|[)\]{};]",
    ))
    .unwrap()
}

// Jede Ausnahme gilt für genau einen Wortlaut in einer Datei.
fn ausnahme(datei: &str, text: &str) -> bool {
    // Stabile Fehlercodes, auch vor einem Meldungstext. Der Text bleibt prüfbar.
    let (code, meldung) = text.split_once(": ").unwrap_or((text, ""));
    if matches!(
        code,
        "ablage.abbruch_test"
            | "ablage.anbieter_nicht_zugelassen"
            | "ablage.ausnahme_klasse"
            | "ablage.datei_im_papierkorb"
            | "ablage.datenstrom"
            | "ablage.entwurf_geaendert"
            | "ablage.entwurf_klasse"
            | "ablage.entwurf_quelle"
            | "ablage.entwurf_zu_gross"
            | "ablage.freigabe_klar"
            | "ablage.freigabe_nicht_neu"
            | "ablage.freigabe_unklar"
            | "ablage.geraet"
            | "ablage.hartlink"
            | "ablage.index"
            | "ablage.journal_defekt"
            | "ablage.journal_fehlt"
            | "ablage.journal_lesbar"
            | "ablage.journal_neuer"
            | "ablage.journal_nicht_lesbar"
            | "ablage.kein_ordner"
            | "ablage.kein_zielordner"
            | "ablage.keine_datei"
            | "ablage.konflikt"
            | "ablage.loeschen_offen"
            | "ablage.name_ungueltig"
            | "ablage.name_vorhanden"
            | "ablage.nicht_erreichbar"
            | "ablage.nicht_gefunden"
            | "ablage.nicht_im_papierkorb"
            | "ablage.nicht_neu_aufbaubar"
            | "ablage.nur_geraet_geerbt"
            | "ablage.nur_online"
            | "ablage.ordner_im_papierkorb"
            | "ablage.projektordner"
            | "ablage.projektordner_geaendert"
            | "ablage.projektordner_unklar"
            | "ablage.pruefsumme"
            | "ablage.quelle_nicht_lesbar"
            | "ablage.quelle_ungueltig"
            | "ablage.schon_im_papierkorb"
            | "ablage.speicher"
            | "ablage.ungueltig"
            | "ablage.verknuepft_datenordner"
            | "ablage.verknuepft_defekt"
            | "ablage.verknuepft_doppelt"
            | "ablage.verknuepft_nur_lesen"
            | "ablage.verknuepft_wurzel"
            | "ablage.verknuepfung"
            | "ablage.zaehler_erschoepft"
            | "ablage.zu_tief"
            | "ablage.zu_viele"
            | "ablage.zyklus"
            | "ablage.semantik"
    ) && !meldung.to_ascii_lowercase().contains("ablage")
    {
        return true;
    }
    match datei {
        "ablage/befehle.rs" => match text {
            "ablage" => true, // Datei oder Ordner im Datenverzeichnis
            "ablage-semantik" => true, // Ereignisname
            "ablage-semantik-fortschritt" => true, // Ereignisname
            "ablage-sync" => true, // Ereignisname
            "ablage-text" => true, // Ereignisname
            "ablage_cloud_ausnahme_setzen" => true, // Befehlskennung
            "ablage_datei_verschieben" => true, // Befehlskennung
            "ablage_endgueltig_loeschen" => true, // Befehlskennung
            "ablage_freigaben_neu_festlegen" => true, // Befehlskennung
            "ablage_in_papierkorb" => true, // Befehlskennung
            "ablage_ki_setzen" => true, // Befehlskennung
            "ablage_ordner_einstellungen" => true, // Befehlskennung
            "ablage_ordner_verschieben" => true, // Befehlskennung
            "ablage_papierkorb_leeren" => true, // Befehlskennung
            "ablage: Indexabgleich (Wiederholung): {}" => true, // Entwicklerprotokoll
            "ablage: Indexabgleich: {}" => true, // Entwicklerprotokoll
            "ablage: Rückweg lokal → sync: {}" => true, // Entwicklerprotokoll
            "ablage: verknüpfter Ordner nicht abgetastet: {}" => true, // Entwicklerprotokoll
            _ => false,
        },
        "ablage/eintrag.rs" => match text {
            "ablage: Abrufsperre nicht setzbar ({was}, errno {fehler}); verknüpfte Ordner werden nicht gelesen" => true, // Entwicklerprotokoll
            _ => false,
        },
        "ablage/index.rs" => match text {
            "DELETE FROM ablage_dok WHERE dat = ?1" => true, // SQL-Tabellen des Indexes
            "DELETE FROM ablage_stueck WHERE dat = ?1" => true, // SQL-Tabellen des Indexes
            "DELETE FROM ablage_stueck WHERE dat NOT IN (SELECT dat FROM ablage_dok)" => true, // SQL-Tabellen des Indexes
            "INSERT INTO ablage_stueck(dat, seite, abschnitt, anker, pfad) VALUES(?1,?2,?3,?4,?5)" => true, // SQL-Tabellen des Indexes
            "SELECT COUNT(*) FROM ablage_stueck" => true, // SQL-Tabellen des Indexes
            "SELECT anker, pfad FROM ablage_stueck WHERE dat = ?1 AND seite = ?2" => true, // SQL-Tabellen des Indexes
            "SELECT dat, fas, textrev FROM ablage_dok" => true, // SQL-Tabellen des Indexes
            "SELECT dat, stempel, version FROM ablage_dok" => true, // SQL-Tabellen des Indexes
            "ablage" => true, // Indexkennung
            "ablage-ki-{w}-{}" => true, // Indexkennung
            "ablage-suche" => true, // Indexkennung
            "ablage: Textfassung gekürzt indiziert ({})" => true, // Entwicklerprotokoll
            "ablage: erster Abschnitt der Textfassung gekürzt" => true, // Entwicklerprotokoll
            "CREATE TABLE IF NOT EXISTS ablage_dok(\n            dat TEXT PRIMARY KEY, stempel TEXT NOT NULL, version INTEGER NOT NULL,\n            fas TEXT NOT NULL, textrev TEXT, ordnerkette TEXT NOT NULL, klasse TEXT NOT NULL,\n            nur_geraet INTEGER NOT NULL, papierkorb INTEGER NOT NULL, stand TEXT NOT NULL);\n         CREATE TABLE IF NOT EXISTS ablage_stueck(\n            dat TEXT NOT NULL, seite INTEGER NOT NULL, abschnitt INTEGER NOT NULL,\n            anker TEXT NOT NULL, pfad TEXT NOT NULL, PRIMARY KEY(dat, seite));" => true, // SQL-Tabellen des Indexes
            "INSERT OR REPLACE INTO ablage_dok(dat, stempel, version, fas, textrev, ordnerkette,\n                        klasse, nur_geraet, papierkorb, stand) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)" => true, // SQL-Tabellen des Indexes
            "SELECT s.anker, s.pfad, d.papierkorb FROM ablage_stueck s\n                 JOIN ablage_dok d ON d.dat = s.dat WHERE s.dat = ?1 AND s.seite = ?2" => true, // SQL-Tabellen des Indexes
            _ => false,
        },
        "ablage/ki.rs" => match text {
            "wai://lva/ablage/" => true, // Herkunftslink
            "ablage: Indexabgleich vor dem KI-Abruf gescheitert" => true, // Entwicklerprotokoll
            _ => false,
        },
        "ablage/semantik/mod.rs" => match text {
            "ablage-e5-small" => true, // Modellkennung oder Modellordner
            "ablage-einbettung" => true, // Modellkennung oder Modellordner
            "ablage-vektoren" => true, // Threadname
            "ablage: Vektoren nachziehen: {}" => true, // Entwicklerprotokoll
            "ablage: semantische Suche nicht verfügbar ({code})" => true, // Entwicklerprotokoll
            _ => false,
        },
        "ablage/speicher.rs" => match text {
            "ablage.json" => true, // Datei oder Ordner im Datenverzeichnis
            _ => false,
        },
        "ablage/speicher_projektsicherung.rs" => match text {
            "ablage" => true, // Ordner in der Sicherung
            "ablage/{rel}" => true, // Pfad in der Sicherung
            _ => false,
        },
        "ablage/speicher_uebergang.rs" => match text {
            "ablage: Indexabgleich nach Rückweg: {}" => true, // Entwicklerprotokoll
            "ablage: Rückweg nicht fortgesetzt: {}" => true, // Entwicklerprotokoll
            "ablage: Übergangsjournal unlesbar, bleibt liegen" => true, // Entwicklerprotokoll
            _ => false,
        },
        "ablage/textfassung.rs" => match text {
            "ablage-text" => true, // Threadname
            "ablage: Extraktor nicht gefunden" => true, // Entwicklerprotokoll
            "ablage: Textarbeiter nicht gestartet" => true, // Entwicklerprotokoll
            "ablage: Textfassungen ok={} kein_text={} fehler={} abgebrochen={}" => true, // Entwicklerprotokoll
            "ablage: Textlauf beendet mit {}" => true, // Entwicklerprotokoll
            _ => false,
        },
        "ablage/verknuepft.rs" => match text {
            "ablage-verknuepft" => true, // Threadname
            "ablage: Beobachter verknüpfter Ordner nicht gestartet" => true, // Entwicklerprotokoll
            "ablage: Indexabgleich (verknüpft): {}" => true, // Entwicklerprotokoll
            _ => false,
        },
        "buch_dateien.rs" => match text {
            "Zwischenablage nicht anlegbar: {e}" => true, // Zwischenordner für Buchdateien
            _ => false,
        },
        "commands/meetings.rs" => match text {
            "Follow-up: Zwischenablage fehlgeschlagen ({e})" => true, // Entwicklerprotokoll
            _ => false,
        },
        "managers/compliance/notice.rs" => match text {
            "Hinweis an Teilnehmende: am {at} bereitgestellt (in die Zwischenablage gelegt, {text_app}, {text_lang})." => true, // Systemzwischenablage
            _ => false,
        },
        "managers/integrations/folder.rs" => match text {
            "Der Pfad muss vollständig sein (zum Beispiel C:\\Ablage)." => true, // Beispielpfad für Integrationen
            _ => false,
        },
        "managers/meetings/doc_types.rs" => match text {
            "Stakeholder, Wissensablage" => true, // Zielgruppe für Besprechungsdokumente
            "Teilnehmende, Ablage" => true, // Zielgruppe für Besprechungsdokumente
            _ => false,
        },
        "managers/tts/hf_access.rs" => match text {
            "In der Zwischenablage liegt kein Hugging-Face-Zugang (er beginnt mit „hf_“). Zugang auf huggingface.co kopieren und erneut übernehmen." => true, // Systemzwischenablage
            _ => false,
        },
        "managers/tts/mod.rs" => match text {
            "Kein Ablageort für Hörproben" => true, // Speicherort für Hörproben
            _ => false,
        },
        "projekte/kontext.rs" => text == "ablage", // Debug-Feld
        "projekte/dokument.rs" => match text {
            "projekt.dokument_ablage" => true, // Fehlercode
            _ => false,
        },
        "projekte/herkunft.rs" => match text {
            "wai://lva/ablage/" => true, // Herkunftslink
            "{ABLAGE}{id}" => true, // Herkunftslink
            _ => false,
        },
        "projekte/quellenraum.rs" => match text {
            "ablage" => true, // Quellenart
            _ => false,
        },
        "projekte/tor.rs" => match text {
            "projekt.ablage" => true, // Fehlercode
            "ablage_marken" => true, // Debug-Feld
            _ => false,
        },
        "projekte/zustand.rs" => match text {
            "ablage" => true, // Datei oder Ordner im Datenverzeichnis
            _ => false,
        },
        "settings.rs" => match text {
            "default_ablage_semantische_suche" => true, // Serde-Vorgabe
            _ => false,
        },
        "sync/ablage.rs" => match text {
            "Ablage: " => true, // Gespeicherter Sync-Text oder Vergleich bei der Anzeige
            "Ablage: Objekte mit anderem Schlüssel im Konto" => true, // Gespeicherter Sync-Text oder Vergleich bei der Anzeige
            "Ablage: Speicher im Konto voll, Hochladen angehalten" => true, // Gespeicherter Sync-Text oder Vergleich bei der Anzeige
            "Ablage: ein Eintrag ist zu groß für den Hub" => true, // Gespeicherter Sync-Text oder Vergleich bei der Anzeige
            "Ablage: ein Eintrag vom Hub ist hier nicht lesbar und ruht" => true, // Gespeicherter Sync-Text oder Vergleich bei der Anzeige
            "Ablage: ein Eintrag wurde vom Hub abgewiesen" => true, // Gespeicherter Sync-Text oder Vergleich bei der Anzeige
            "Ablage: ein Grabstein ohne gültiges Siegel wurde ignoriert" => true, // Gespeicherter Sync-Text oder Vergleich bei der Anzeige
            "Ablage: eine Datei vom Hub passte nicht" => true, // Gespeicherter Sync-Text oder Vergleich bei der Anzeige
            "Ablage: zu viele Dateien im Konto, Hochladen ruht" => true, // Gespeicherter Sync-Text oder Vergleich bei der Anzeige
            "Pull ohne Ende (Ablage)" => true, // Gespeicherter Sync-Text oder Vergleich bei der Anzeige
            "Pull ohne Fortschritt (Ablage)" => true, // Gespeicherter Sync-Text oder Vergleich bei der Anzeige
            "ablage" => true, // Datei oder Ordner im Datenverzeichnis
            "ablage.journal_defekt: Das Ablagejournal ist nicht lesbar; nichts angefasst." => true, // Gespeicherter Sync-Text oder Vergleich bei der Anzeige
            "ablage.journal_fehlt: Das Ablagejournal fehlt, obwohl Dateien vorhanden sind; nichts angefasst." => true, // Gespeicherter Sync-Text oder Vergleich bei der Anzeige
            "ablage.journal_neuer: Das Ablagejournal stammt von einer neueren App-Version." => true, // Gespeicherter Sync-Text oder Vergleich bei der Anzeige
            "ablage.journal_nicht_lesbar: Ablagejournal oder Ablageordner gerade nicht lesbar; nichts angefasst." => true, // Gespeicherter Sync-Text oder Vergleich bei der Anzeige
            "ablage.speicher: Ablagejournal nicht speicherbar." => true, // Gespeicherter Sync-Text oder Vergleich bei der Anzeige
            "ablage.speicher: Ablageordner nicht anlegbar." => true, // Gespeicherter Sync-Text oder Vergleich bei der Anzeige
            "ablage.zaehler_erschoepft: Die Ablage kann gerade keine Änderungen mehr aufnehmen." => true, // Gespeicherter Sync-Text oder Vergleich bei der Anzeige
            "ablage_datei" => true, // Sammlung des Abgleichs
            "ablage_ordner" => true, // Sammlung des Abgleichs
            "lv-ablage-allgemein" => true, // Abgleichkennung
            "ablage-sync: Aufbewahrung {}: {}" => true, // Entwicklerprotokoll
            "ablage-sync: Blob nicht vermerkt: {}" => true, // Entwicklerprotokoll
            "ablage-sync: Download für {} noch nicht möglich" => true, // Entwicklerprotokoll
            "ablage-sync: Hochladen für {} fehlgeschlagen" => true, // Entwicklerprotokoll
            "ablage-sync: Indexabgleich: {}" => true, // Entwicklerprotokoll
            "ablage-sync: Rückweg lokal → sync: {}" => true, // Entwicklerprotokoll
            "ablage-sync: Standardordner nicht umgezogen: {}" => true, // Entwicklerprotokoll
            "ablage-sync: {coll}/{} Grabstein ohne Siegel, angehalten" => true, // Entwicklerprotokoll
            "ablage-sync: {coll}/{} fremder Schlüssel, angehalten" => true, // Entwicklerprotokoll
            "ablage-sync: {coll}/{} ungültig, übersprungen" => true, // Entwicklerprotokoll
            "ablage-sync: {coll}/{} unlesbar, angehalten" => true, // Entwicklerprotokoll
            "ablage-sync: {was} für {} noch nicht möglich" => true, // Entwicklerprotokoll
            "ablage-sync: {} nicht abgelegt: {}" => true, // Entwicklerprotokoll
            "ablage-sync: {}/{} abgewiesen ({})" => true, // Entwicklerprotokoll
            "ablage-sync: {}/{} too_large (Klartext {} Bytes, Nutzlast {} Bytes)" => true, // Entwicklerprotokoll
            _ => false,
        },
        "sync/blobs.rs" => match text {
            "Datei zu groß für die Dateiablage" => true, // Blob-Speicher des Hubs
            _ => false,
        },
        "sync/booktalk_relay.rs" => match text {
            "Relay-Ablage defekt und nicht beiseite zu legen: {e}" => true, // Speicher des Buch-Relays
            "Relay-Ablage nicht lesbar" => true, // Speicher des Buch-Relays
            "Buch-Relay: Ablage unlesbar, beiseite gelegt; das Relay bleibt aus, bis neu freigegeben wird" => true, // Entwicklerprotokoll
            _ => false,
        },
        "sync/crypto.rs" => match text {
            "lv-ablage-siegel-nonce\x1f" => true, // Abgleichkennung
            _ => false,
        },
        "sync/engine.rs" => match text {
            "Sync: Ablage-Lauf nicht abgeschlossen" => true, // Entwicklerprotokoll
            _ => false,
        },
        "voice_call/diagnose.rs" => match text {
            "projekt.ablage" => true, // Fehlercode
            _ => false,
        },
        _ => false,
    }
}

fn pruefen(datei: &str, quelle: &str, token: &Regex, funde: &mut Vec<String>) {
    for (pos, text) in literale(quelle, token) {
        if text.to_ascii_lowercase().contains("ablage") && !ausnahme(datei, &text) {
            let zeile = quelle[..pos].bytes().filter(|&b| b == b'\n').count() + 1;
            funde.push(format!("{datei}:{zeile}"));
        }
    }
}

fn durchsuchen(wurzel: &Path, pfad: &Path, token: &Regex, funde: &mut Vec<String>) {
    let name = pfad.file_name().unwrap().to_string_lossy();
    if name.to_ascii_lowercase().contains("sperrliste") {
        return;
    }
    if pfad.is_dir() {
        if matches!(name.as_ref(), "tests" | "sonden") {
            return;
        }
        for eintrag in std::fs::read_dir(pfad).unwrap() {
            let eintrag = eintrag.unwrap();
            if !eintrag.file_type().unwrap().is_symlink() {
                durchsuchen(wurzel, &eintrag.path(), token, funde);
            }
        }
    } else if name.ends_with(".rs") && !testdatei(&name) {
        let datei = pfad
            .strip_prefix(wurzel)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let quelle = std::fs::read_to_string(pfad).unwrap().replace("\r\n", "\n");
        pruefen(&datei, &quelle, token, funde);
    }
}

#[test]
fn sichtbare_texte_und_modellkontexte_nennen_den_dateibereich() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let src = manifest.join("src");
    let token = token();
    let mut funde = Vec::new();
    durchsuchen(&src, &src, &token, &mut funde);
    durchsuchen(manifest, &manifest.join("build.rs"), &token, &mut funde);
    funde.sort();
    assert!(
        funde.is_empty(),
        "Alter Bereichsname in {}",
        funde.join(", ")
    );
}

#[test]
fn gegenprobe_fuer_verkettungen_und_escapes() {
    let quelle = r##"concat!("Abla", "ge")
"\x41blage"
concat!("Ab", /* "x" */ concat![r"la", "ge"])
"\u{41}blage"
r"\x41blage"
"\\x41blage"
concat!("Abla", "x", "ge")
"Abla" "ge"
"Dateien"
"##;
    let mut funde = Vec::new();
    pruefen("probe.rs", quelle, &token(), &mut funde);
    assert_eq!(
        funde,
        ["probe.rs:1", "probe.rs:2", "probe.rs:3", "probe.rs:4"]
    );
}

#[test]
fn gegenprobe_fuer_kommentare_tests_und_neue_texte() {
    let quelle = r###"
// "Ablage"
/* "Ablage" /* "Ablage" */ */
#[cfg(test)]
mod tests { const TEST: &str = "Ablage"; }
#[test]
fn probe() { assert_eq!("Ablage", "Ablage"); }
const TEXT: &str = "Dateien"; // "Ablage"
#[error("Die Dokumentenablage ist gesperrt.")]
fn meldung() {
    format!("In der
             Ablage: {name}");
    let beschreibung = r##"// Ablageordner"##;
    let code = "ablage.speicher: Die Ablage ist gesperrt.";
    let name = "Abla\
                ge";
}
"###;
    let mut funde = Vec::new();
    pruefen("ablage/befehle.rs", quelle, &token(), &mut funde);
    assert_eq!(
        funde,
        [
            "ablage/befehle.rs:9",
            "ablage/befehle.rs:11",
            "ablage/befehle.rs:13",
            "ablage/befehle.rs:14",
            "ablage/befehle.rs:15",
        ]
    );
}
