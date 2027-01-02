//! Nur die strukturierten Nutzungsfelder auswerten. Freitext, Kontodaten und
//! die restlichen Ereignisse sind keine Quelle fuer die Anzeige.
use serde_json::Value;

use super::{AboFenster, AboNutzung, Cli};

fn prozent(wert: &Value) -> Option<f64> {
    wert.as_f64().filter(|p| (0.0..=100.0).contains(p))
}

fn claude_fenster(limit: &Value) -> Option<AboFenster> {
    let art = match limit["kind"].as_str()? {
        "session" => "sitzung",
        "weekly_all" => "woche",
        "weekly_scoped" => "woche_modell",
        _ => return None,
    };
    let fuer = if art == "woche_modell" {
        limit["scope"]["model"]["display_name"]
            .as_str()
            .filter(|s| !s.trim().is_empty() && !s.chars().any(char::is_control))
            .map(str::to_owned)
    } else {
        None
    };
    let zurueck_um = match &limit["resets_at"] {
        Value::Null => None,
        zeit => Some(
            chrono::DateTime::parse_from_rfc3339(zeit.as_str()?)
                .ok()?
                .timestamp(),
        ),
    };
    Some(AboFenster {
        art: art.into(),
        fuer,
        prozent: prozent(&limit["percent"])?,
        zurueck_um,
        dauer_min: None,
    })
}

pub(super) fn claude(ereignis: &Value) -> Option<AboNutzung> {
    let mut nutzung = AboNutzung::neu(Cli::Claude, "nicht_verfuegbar");
    match ereignis["type"].as_str()? {
        "assistant" => {
            if ereignis["error"] == "authentication_failed" {
                nutzung.status = "nicht_angemeldet".into();
            } else if let Some(limits) =
                ereignis["usage_report"]["rate_limits"]["limits"].as_array()
            {
                nutzung.status = "ok".into();
                nutzung.fenster = limits.iter().filter_map(claude_fenster).collect();
            } else if ereignis.get("usage_report").is_none() {
                // Ein weiteres assistant-Ereignis kann den Bericht noch tragen.
                return None;
            }
        }
        "result" => {
            if ereignis["error"] == "authentication_failed" {
                nutzung.status = "nicht_angemeldet".into();
            }
        }
        _ => return None,
    }
    Some(nutzung.aktuell(chrono::Utc::now().timestamp()))
}

fn codex_fenster(limit: &Value) -> Option<AboFenster> {
    let dauer_min = limit["windowDurationMins"].as_i64().filter(|d| *d > 0);
    let art = match dauer_min {
        Some(300) => "sitzung",
        Some(10080) => "woche",
        _ => "sonstig",
    };
    let zurueck_um = match &limit["resetsAt"] {
        Value::Null => None,
        zeit => Some(zeit.as_i64()?),
    };
    Some(AboFenster {
        art: art.into(),
        fuer: None,
        prozent: prozent(&limit["usedPercent"])?,
        zurueck_um,
        dauer_min,
    })
}

pub(super) fn codex(antwort: &Value) -> AboNutzung {
    let mut nutzung = AboNutzung::neu(Cli::Codex, "nicht_verfuegbar");
    let fehler = &antwort["error"];
    if !fehler.is_null() {
        match fehler["code"].as_i64() {
            Some(-32601) => nutzung.status = "veraltet".into(),
            Some(401) => nutzung.status = "nicht_angemeldet".into(),
            _ => {}
        }
        return nutzung;
    }
    let ergebnis = &antwort["result"];
    let bevorzugt = &ergebnis["rateLimitsByLimitId"]["codex"];
    let limits = if bevorzugt.is_object() {
        bevorzugt
    } else {
        &ergebnis["rateLimits"]
    };
    if limits.is_object() && (limits.get("primary").is_some() || limits.get("secondary").is_some())
    {
        nutzung.status = "ok".into();
        nutzung.fenster = ["primary", "secondary"]
            .iter()
            .filter_map(|&name| codex_fenster(&limits[name]))
            .collect();
    }
    nutzung.aktuell(chrono::Utc::now().timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn bericht(limits: Value) -> AboNutzung {
        claude(&json!({
            "type": "assistant",
            "usage_report": {"rate_limits": {"limits": limits}}
        }))
        .unwrap()
    }

    #[test]
    fn claude_ordnet_nur_nach_kind_ein() {
        let wert = bericht(json!([
            {"kind":"session","percent":12.5,"resets_at":"2099-01-01T01:00:00+01:00"},
            {"kind":"weekly_all","percent":100,"resets_at":null},
            {"kind":"weekly_scoped","percent":4,"scope":{"model":{"display_name":"Opus"}}}
        ]));
        assert_eq!(wert.status, "ok");
        assert_eq!(wert.fenster.len(), 3);
        let sitzung = &wert.fenster[0];
        assert_eq!(sitzung.art, "sitzung");
        assert_eq!(sitzung.prozent, 12.5);
        assert_eq!(sitzung.zurueck_um, Some(4070908800));
        assert_eq!(sitzung.dauer_min, None);
        assert_eq!(wert.fenster[1].art, "woche");
        assert_eq!(wert.fenster[1].zurueck_um, None);
        assert_eq!(wert.fenster[2].art, "woche_modell");
        assert_eq!(wert.fenster[2].fuer.as_deref(), Some("Opus"));
        assert_eq!(wert.aktuell(4070908800).fenster.len(), 2);
    }

    #[test]
    fn claude_fehlende_und_leere_berichte() {
        assert!(claude(&json!({"type":"assistant","message":"42%"})).is_none());
        for ereignis in [
            json!({"type":"result","result":"42%"}),
            json!({"type":"assistant","usage_report":{"rate_limits":null}}),
            json!({"type":"assistant","usage_report":{"rate_limits":{"limits":null}}}),
        ] {
            let wert = claude(&ereignis).unwrap();
            assert_eq!(wert.status, "nicht_verfuegbar");
            assert!(wert.fenster.is_empty());
        }
        let leer = bericht(json!([]));
        assert_eq!(leer.status, "ok");
        assert!(leer.fenster.is_empty());
    }

    #[test]
    fn claude_unbekannte_und_abgelaufene_fenster_entfallen() {
        let wert = bericht(json!([
            {"kind":"neu","percent":23},
            {"kind":"session","percent":-1},
            {"kind":"session","percent":101},
            {"kind":"session"},
            {"kind":"session","percent":1,"resets_at":"ungueltig"},
            {"kind":"weekly_all","percent":50,"resets_at":"2000-01-01T00:00:00Z"}
        ]));
        assert_eq!(wert.status, "ok");
        assert!(wert.fenster.is_empty());
    }

    #[test]
    fn codex_bevorzugt_codex_und_erkennt_dauern() {
        let wert = codex(&json!({"result":{
            "rateLimits":{"primary":{"usedPercent":90}},
            "rateLimitsByLimitId":{"codex":{
                "primary":{"usedPercent":25,"windowDurationMins":300,"resetsAt":4070908800i64},
                "secondary":{"usedPercent":9,"windowDurationMins":10080,"resetsAt":null}
            }}
        }}));
        assert_eq!(wert.status, "ok");
        assert_eq!(wert.fenster.len(), 2);
        assert_eq!(wert.fenster[0].art, "sitzung");
        assert_eq!(wert.fenster[0].prozent, 25.0);
        assert_eq!(wert.fenster[0].zurueck_um, Some(4070908800));
        assert_eq!(wert.fenster[1].art, "woche");
        assert_eq!(wert.fenster[1].dauer_min, Some(10080));
    }

    #[test]
    fn codex_nur_primary_und_keine_schaetzung() {
        let wert = codex(&json!({"result":{"rateLimits":{
            "primary":{"usedPercent":3.5,"windowDurationMins":60}
        }}}));
        assert_eq!(wert.fenster.len(), 1);
        assert_eq!(wert.fenster[0].art, "sonstig");
        assert_eq!(wert.fenster[0].dauer_min, Some(60));
        assert_eq!(wert.fenster[0].zurueck_um, None);
        let wert = codex(&json!({"result":{"rateLimits":{
            "primary":{"usedPercent":11,"resetsAt":1},
            "secondary":{"windowDurationMins":300}
        }}}));
        assert!(wert.fenster.is_empty());
        assert_eq!(codex(&json!({"error":{"code":-32601}})).status, "veraltet");
        assert_eq!(codex(&json!({"result":{}})).status, "nicht_verfuegbar");
    }
}
