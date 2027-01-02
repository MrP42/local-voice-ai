//! Die Log-Grenze nimmt ausschließlich geschlossene Codes und eine numerische Dauer an.
//! Keine Strings vom Aufrufer: Inhalte können diese Schnittstelle nicht passieren.
use super::{Code, Verwerfgrund, Weg};

pub(super) fn zeile(weg: Weg, code: Code, dauer_ms: u128) -> String {
    let weg = match weg {
        Weg::VorVersand => "vor_versand", Weg::Cli => "cli",
        Weg::Http => "http", Weg::Lokal => "lokal",
    };
    format!("voice_call: weg={weg} code={} dauer_ms={dauer_ms}", code.text())
}

pub(super) fn schreiben(weg: Weg, code: Code, dauer_ms: u128) {
    let zeile = zeile(weg, code, dauer_ms);
    if code == Code::Abgebrochen { log::info!("{zeile}"); }
    else { log::warn!("{zeile}"); }
}

pub(super) fn verworfen_zeile(grund: Verwerfgrund, dauer_ms: u32) -> String {
    let grund = match grund {
        Verwerfgrund::KeinBeginn => "kein_beginn", Verwerfgrund::ZuKurz => "zu_kurz",
        Verwerfgrund::KiSpricht => "ki_spricht", Verwerfgrund::KeinTon => "kein_ton",
        Verwerfgrund::Hoechstdauer => "hoechstdauer", Verwerfgrund::OhneText => "ohne_text",
    };
    format!("voice_call: aeusserung_verworfen grund={grund} dauer_ms={dauer_ms}")
}

pub(super) fn verworfen_schreiben(grund: Verwerfgrund, dauer_ms: u32) {
    let zeile = verworfen_zeile(grund, dauer_ms);
    log::info!("{zeile}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verworfene_aeusserung_nennt_nur_grund_und_dauer() {
        for name in ["kein_beginn", "zu_kurz", "ki_spricht", "kein_ton", "hoechstdauer", "ohne_text"] {
            let grund: Verwerfgrund = serde_json::from_value(name.into()).unwrap();
            assert_eq!(verworfen_zeile(grund, 180),
                format!("voice_call: aeusserung_verworfen grund={name} dauer_ms=180"));
        }
        // Freier Text kommt an der Schnittstelle nicht vorbei.
        assert!(serde_json::from_value::<Verwerfgrund>("hallo".into()).is_err());
    }

    #[test]
    fn alle_wege_und_codes_liefern_nur_feste_werte_und_zahlen() {
        for (weg, name) in [
            (Weg::VorVersand, "vor_versand"), (Weg::Cli, "cli"),
            (Weg::Http, "http"), (Weg::Lokal, "lokal"),
        ] {
            for (code, text) in [
                (Code::CliMissing, "cli_missing"), (Code::CliLogin, "cli_login"),
                (Code::CliLimit, "cli_limit"),
                (Code::Zeitueberschreitung, "zeitueberschreitung"),
                (Code::Abgebrochen, "abgebrochen"), (Code::TorVerworfen, "tor_verworfen"),
                (Code::SchutzGesperrt, "schutz_gesperrt"), (Code::NurLokal, "nur_lokal"),
                (Code::SchutzHerkunft, "schutz_herkunft"),
                (Code::SchutzLesefehler, "schutz_lesefehler"), (Code::SchutzZeit, "schutz_zeit"),
                (Code::SchutzAltbestand, "schutz_altbestand"),
                (Code::SchutzAppBezug, "schutz_app_bezug"),
                (Code::SchutzAnweisung, "schutz_anweisung"),
                (Code::Einstufung, "einstufung"), (Code::AnbieterFehlt, "anbieter_fehlt"),
                (Code::Netz, "netz"), (Code::Http(407), "http_status=407"),
                (Code::Unbekannt, "unbekannt"),
            ] {
                for dauer in [0, 12, u128::MAX] {
                    assert_eq!(zeile(weg, code, dauer),
                        format!("voice_call: weg={name} code={text} dauer_ms={dauer}"));
                }
            }
        }
    }
}
