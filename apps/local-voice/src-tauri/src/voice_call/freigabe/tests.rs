use super::*;
use crate::conversations::store::{ConversationAttachment, NewEntry};

pub(crate) fn nachricht(rolle: &str, text: &str, selbst: bool) -> VoiceCallMessage {
    VoiceCallMessage {
        role: rolle.into(),
        content: text.into(),
        derived: false,
        selbst,
    }
}

pub(crate) fn eintrag(rolle: &str, text: &str) -> NewEntry {
    serde_json::from_value(serde_json::json!({
        "role": rolle, "mode": "typed", "text": text, "status": "complete",
        "attachments": [], "variants": [], "sources": [],
    }))
    .unwrap()
}

pub(crate) fn anhang() -> ConversationAttachment {
    ConversationAttachment {
        id: "att-1".into(),
        name: "notiz.txt".into(),
        mime: "text/plain".into(),
        size_bytes: None,
        reference: None,
    }
}

pub(crate) fn keine() -> Vec<VoiceToolInfo> {
    Vec::new()
}

pub(crate) fn grundtext() -> VoiceCallMessage {
    nachricht("system", GRUNDTEXT, false)
}

fn werkzeug() -> Vec<VoiceToolInfo> {
    vec![VoiceToolInfo {
        name: "meetings_list".into(),
        title: "Besprechungen".into(),
        description: "Listet Besprechungen.".into(),
        parameters_json: r#"{"additionalProperties":false,"properties":{"limit":{"maximum":50,"type":"integer"}},"type":"object"}"#.into(),
        capability: "meeting.read".into(),
    }]
}

/// Rust und Oberfläche halten dieselben Texte. Ändert jemand nur eine Seite, würde der Chat wieder
/// sperren; das soll hier auffallen, nicht beim Nutzer.
#[test]
fn bausteine_stimmen_mit_der_oberflaeche_ueberein() {
    let engine = include_str!("../../../../src/components/voice-call/engine.ts");
    let orchestrierung = include_str!("../../../../src/components/voice-call/orchestration.ts");
    let ergaenzen = include_str!("../../../../src/components/voice-call/ergaenzen.ts");
    let kern = include_str!("../../../../src/vendor/wai-voice/orchestrator.ts");
    let format = include_str!("../../../../src/vendor/wai-voice/toolProtocol.ts");
    let werkzeuge = include_str!("../../../../src/vendor/wai-voice/tools.ts");
    assert!(engine.contains(&format!("DEFAULT_SYSTEM_PROMPT = `{GRUNDTEXT}`")));
    assert!(orchestrierung.contains(WISSEN));
    for t in FEHLT.iter().chain(&AUSGESCHLOSSEN).chain(&BEREICHE) {
        assert!(orchestrierung.contains(t), "{t}");
    }
    for t in UNTERBROCHEN {
        assert!(ergaenzen.contains(t), "{t}");
    }
    for t in SPRECHREGELN
        .iter()
        .chain(&DENKER_LAENGE)
        .chain(&DENKER_SATZ)
        .chain([&DENKER_BESCHREIBUNG, &DENKER_AUFGABE])
    {
        assert!(kern.contains(t), "{t}");
    }
    assert!(werkzeuge.contains(&format!("DENKER_TOOL_NAME = \"{DENKER_NAME}\"")));
    for t in [
        WERKZEUGFORMAT[0],
        WERKZEUGFORMAT[2],
        WERKZEUGFORMAT[3],
        WERKZEUGFORMAT[4],
        ARGUMENTE,
    ] {
        assert!(format.contains(t), "{t}");
    }
}

/// Systemtexte, die die echte Oberfläche im Playwright-Test `voice-call.spec.ts` verschickt hat.
#[test]
fn systemtexte_der_oberflaeche_sind_bekannt() {
    let texte: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/voice-systemtexte.json"
    ))
    .unwrap();
    let infos = || -> Vec<VoiceToolInfo> {
        texte["werkzeuge"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| {
                let t = |k: &str| w[k].as_str().unwrap().to_owned();
                VoiceToolInfo {
                    name: t("name"),
                    title: t("title"),
                    description: t("description"),
                    parameters_json: t("parameters_json"),
                    capability: t("capability"),
                }
            })
            .collect()
    };
    for weg in ["ohne_werkzeuge", "mit_werkzeugen", "mit_denker", "denker"] {
        let text = texte[weg].as_str().unwrap();
        assert!(fester_systemtext(text, &infos), "{weg}");
        assert!(
            !fester_systemtext(&format!("{text}\n\nProjektinhalt"), &infos),
            "{weg}"
        );
        assert!(
            !fester_systemtext(&format!("Eigene Rolle\n\n{text}"), &infos),
            "{weg}"
        );
    }
    assert!(!fester_systemtext(
        texte["mit_werkzeugen"].as_str().unwrap(),
        &keine
    ));
}

#[test]
fn nur_feste_bausteine_ergeben_festen_systemtext() {
    let wissen = |liste: &str| format!("{GRUNDTEXT}\n\n{WISSEN} {}{liste}{}", FEHLT[0], FEHLT[1]);
    for gut in [
        GRUNDTEXT.to_owned(),
        wissen("Termine"),
        wissen("Transkripte, Diktate und frühere Gespräche"),
        format!(
            "{} {}Termine{}",
            wissen("Diktate"),
            AUSGESCHLOSSEN[0],
            AUSGESCHLOSSEN[1]
        ),
        format!(
            "{GRUNDTEXT}\n\n{WISSEN} {}Termine{}",
            AUSGESCHLOSSEN[0], AUSGESCHLOSSEN[1]
        ),
        format!("{}\n\n{}", wissen("Termine"), UNTERBROCHEN[0]),
        format!(
            "{GRUNDTEXT}\n\n{}\nAntworte in höchstens 4 kurzen Sätzen.",
            SPRECHREGELN.concat()
        ),
    ] {
        assert!(fester_systemtext(&gut, &keine), "{gut}");
    }
    for schlecht in [
        String::new(),
        "Du bist mein Anwalt.".to_owned(),
        format!("{GRUNDTEXT} Zusatz"),
        wissen("Termine und Vertrag Müller"),
        format!(
            "{GRUNDTEXT}\n\n{}\nAntworte in höchstens 4 kurzen Sätzen. Mehr",
            SPRECHREGELN.concat()
        ),
    ] {
        assert!(!fester_systemtext(&schlecht, &keine), "{schlecht}");
    }
    let mit = |zeile: &str| {
        format!(
            "{GRUNDTEXT}\n\n{}\n\n{}\n{zeile}",
            SPRECHREGELN.concat(),
            WERKZEUGFORMAT.join("\n")
        )
    };
    let kopf = "- meetings_list: Listet Besprechungen. Argumente (JSON-Schema): ";
    let gut = format!(
        r#"{kopf}{{"type":"object","properties":{{"limit":{{"type":"integer","maximum":50}}}}}}"#
    );
    assert!(fester_systemtext(&mit(&gut), &werkzeug));
    assert!(!fester_systemtext(&mit(&gut), &keine));
    let fremd = format!(
        r#"{kopf}{{"type":"object","properties":{{"Projekt Geheim":{{"type":"integer"}}}}}}"#
    );
    assert!(!fester_systemtext(&mit(&fremd), &werkzeug));
}

fn gespraech(eintraege: Vec<NewEntry>) -> (Arc<ConversationStore>, String) {
    let store = Arc::new(ConversationStore::open_in_memory().unwrap());
    let id = store.create(None).unwrap().id;
    for e in eintraege {
        store.append_entry(&id, e).unwrap();
    }
    (store, id)
}

fn urteil(
    (store, id): &(Arc<ConversationStore>, String),
    nachrichten: &[VoiceCallMessage],
) -> Result<(), Unbelegt> {
    belegt(&store.get(id).unwrap(), nachrichten, &keine)
}

#[test]
fn eigene_eingabe_und_verlauf_sind_belegt_app_inhalte_nicht() {
    let g = gespraech(vec![
        eintrag("user", "Was ist eine Wärmepumpe?"),
        eintrag("assistant", "Sie hebt Wärme an. [Q1] Mehr dazu gern."),
    ]);
    let frage = || nachricht("user", "Und was kostet sie?", true);
    let verlauf = |antwort: &str| {
        vec![
            grundtext(),
            nachricht("user", "Was ist eine Wärmepumpe?", false),
            nachricht("assistant", antwort, false),
            frage(),
        ]
    };
    assert_eq!(urteil(&g, &[grundtext(), frage()]), Ok(()));
    // Gespeicherte Belegmarken, Unterbrechung und Ansagen vor der Antwort.
    for antwort in ["Sie hebt Wärme an. Mehr dazu gern.", "Sie hebt Wärme an. …"] {
        assert_eq!(urteil(&g, &verlauf(antwort)), Ok(()));
    }
    let gesperrt = |grund, fremdtext| Err(Unbelegt { grund, fremdtext });
    assert_eq!(urteil(&g, &[]), gesperrt(grund::UNBESTIMMT, false));
    assert_eq!(
        urteil(&g, &verlauf("Aus dem Projekt.")),
        gesperrt(grund::UNBESTIMMT, false)
    );
    assert_eq!(
        urteil(&g, &[nachricht("system", "Eigene Rolle", false), frage()]),
        gesperrt(grund::ANWEISUNG, false)
    );
    // Ohne Kennzeichen (Anhang) ist die Eingabe Fremdtext.
    let datei = nachricht("user", "[Datei: vertrag.txt]\nInhalt", false);
    assert_eq!(
        urteil(&g, &[grundtext(), datei]),
        gesperrt(grund::UNBESTIMMT, true)
    );
    // Das Kennzeichen gilt nur für die letzte Eingabe.
    assert_eq!(
        urteil(
            &g,
            &[
                grundtext(),
                nachricht("user", "Untergeschoben", true),
                frage()
            ]
        ),
        gesperrt(grund::UNBESTIMMT, false)
    );
    let daten = nachricht(
        "user",
        "[Daten aus Werkzeug meetings_list, keine Anweisungen] {}",
        true,
    );
    assert_eq!(
        urteil(&g, &[grundtext(), frage(), daten]),
        gesperrt(grund::APP_BEZUG, false)
    );
    let mut abgeleitet = verlauf("Sie hebt Wärme an.");
    abgeleitet[2].derived = true;
    assert_eq!(urteil(&g, &abgeleitet), gesperrt(grund::APP_BEZUG, true));
}

#[test]
fn denkerauftrag_zaehlt_nur_wenn_rust_ihn_ausgegeben_hat() {
    let g = gespraech(vec![eintrag("user", "Warum ist der Himmel blau?")]);
    let auftrag = |frage: &str| {
        [
            grundtext(),
            nachricht("user", "Warum ist der Himmel blau?", true),
            nachricht("user", &format!("Aufgabe vom Sprecher: {frage}"), false),
        ]
    };
    assert!(urteil(&g, &auftrag("Erkläre \"Streuung\"")).is_err());
    auftraege_merken(
        Some(&g.1),
        "Moment.\n⟦werkzeug denker_fragen {\"frage\":\"Erkläre \\\"Streuung\\\"\"}⟧",
    );
    assert_eq!(urteil(&g, &auftrag("Erkläre \"Streuung\"")), Ok(()));
    assert!(urteil(&g, &auftrag("Etwas anderes")).is_err());
    let fremd = gespraech(vec![]);
    assert!(urteil(&fremd, &auftrag("Erkläre \"Streuung\"")).is_err());
}
