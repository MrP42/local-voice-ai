//! Netztests des Rohtransports gegen einen lokalen HTTP-Testserver (lva#604, Teilpaket 3).
//!
//! Geprüft werden die Transportregeln (kein Redirect, lokal ohne Proxy, Cloud mit
//! Umgebungsproxy), der Fehlervertrag (kein Anbietertext in Fehler und Log, Kontextüberlauf
//! erkennbar, Zielwechsel abgewiesen) und das Verhalten der Wege (Chat, Strom, Rückfall, Bild,
//! Ollama, Modellliste). Tests, die Umgebungsvariablen oder den globalen Logger brauchen, laufen
//! in einem Kindprozess ([`kind_ausfuehren`]): dort läuft nur dieser Test.

use std::sync::{Mutex, OnceLock};

use std::time::Duration;

use super::{bild, http, json, modelle, ollama};
use super::{Ausgabe, Fehlschlag, Kontext, Versuch};
use crate::llm_client::{ChatReply, StreamLimits, StreamMessage, STREAM_MAX_CHARS};
use crate::llm_versand::anfrage::ChatInhalt;
use crate::llm_versand::fehler::{grund, VersandFehler};
use crate::llm_versand::pruefer::{freigabe_uebergang, quellen_uebergang};
use crate::llm_versand::testhilfe::{
    anbieter, ist_kind, kind_ausfuehren, mock, mock_ollama, sammler, sse_denken, sse_text,
    RohAntwort,
};
use crate::llm_versand::ziel::Ziel;
use crate::managers::usage::Purpose;
use crate::settings::PostProcessProvider;

/// Text, der in keinem Fehler und in keiner Logzeile vorkommen darf.
const GEHEIM: &str = "GEHEIM-ANBIETERTEXT-4711";

fn chat_inhalt(text: &str) -> ChatInhalt {
    ChatInhalt {
        nutzer: text.into(),
        system: None,
        schema: None,
        reasoning_effort: None,
        reasoning: None,
    }
}

fn kontext(anbieter: &PostProcessProvider) -> Kontext<'_> {
    Kontext {
        anbieter,
        api_key: "",
        zweck: Purpose::Chat,
    }
}

async fn chat(ziel: &Ziel, anbieter: &PostProcessProvider) -> Versuch<ChatReply> {
    http::chat_einmal(
        freigabe_uebergang(ziel).freigabe,
        ziel,
        &quellen_uebergang(),
        &kontext(anbieter),
        &chat_inhalt("Hallo"),
    )
    .await
}

fn nachrichten() -> Vec<StreamMessage> {
    vec![StreamMessage::new("user", "x")]
}

/// Ein Stromversuch; liefert das Ergebnis und die Stücke, die der Rückruf sah.
async fn strom(
    ziel: &Ziel,
    anbieter: &PostProcessProvider,
    grenzen: &StreamLimits,
) -> (Versuch<String>, Vec<String>) {
    let (gesehen, on_delta) = sammler();
    let ausgabe = Ausgabe {
        on_delta: &on_delta,
        senke: None,
    };
    let ergebnis = http::strom(
        freigabe_uebergang(ziel).freigabe,
        ziel,
        &quellen_uebergang(),
        &kontext(anbieter),
        &nachrichten(),
        grenzen,
        &ausgabe,
    )
    .await;
    let stuecke = gesehen.lock().unwrap().clone();
    (ergebnis, stuecke)
}

fn fehler<T: std::fmt::Debug>(versuch: Versuch<T>) -> VersandFehler {
    match versuch {
        Err(Fehlschlag::Fehler(fehler)) => fehler,
        andere => panic!("kein Fehler: {andere:?}"),
    }
}

fn lokal(mock_basis: &str) -> (Ziel, PostProcessProvider) {
    (
        Ziel::http("custom", mock_basis, "m"),
        anbieter("custom", mock_basis),
    )
}

// -- Weg: Antwort am Stück ----------------------------------------------------------------------

#[tokio::test]
async fn eine_antwort_am_stueck_kommt_mit_verbrauch_und_pfad_an() {
    let server = mock("m", |_| RohAntwort::json("Hallo zurück", "stop", 3, 2)).await;
    let (ziel, anbieter) = lokal(&server.basis());
    let (antwort, verbrauch) = chat(&ziel, &anbieter).await.unwrap();
    assert_eq!(antwort.content.as_deref(), Some("Hallo zurück"));
    assert!(!antwort.truncated);
    assert_eq!(
        (verbrauch.prompt_tokens, verbrauch.completion_tokens),
        (3, 2)
    );
    let anfragen = server.anfragen();
    assert_eq!(anfragen.len(), 1);
    assert!(
        anfragen[0].zeile.starts_with("POST /v1/chat/completions"),
        "{}",
        anfragen[0].zeile
    );
    assert!(anfragen[0].body.contains("\"model\":\"m\""));
}

#[tokio::test]
async fn eine_abgeschnittene_antwort_wird_gemeldet() {
    let server = mock("m", |_| RohAntwort::json("abc", "length", 1, 1)).await;
    let (ziel, anbieter) = lokal(&server.basis());
    let (antwort, _) = chat(&ziel, &anbieter).await.unwrap();
    assert!(antwort.truncated);
}

// -- Transportregeln ----------------------------------------------------------------------------

#[tokio::test]
async fn auch_die_lokale_route_folgt_keinem_redirect() {
    let ziel_server = mock("m", |_| RohAntwort::json("zu weit", "stop", 1, 1)).await;
    let ziel_adresse = ziel_server.adresse();
    let umleiter = mock("m", move |_| {
        let mut antwort = RohAntwort::neu(302, "text/plain", Vec::new());
        antwort
            .kopfzeilen
            .push(format!("Location: {ziel_adresse}/v1/chat/completions"));
        antwort
    })
    .await;
    let (ziel, anbieter) = lokal(&umleiter.basis());
    let ergebnis = chat(&ziel, &anbieter).await;
    assert_eq!(fehler(ergebnis), VersandFehler::Http { status: 302 });
    assert_eq!(umleiter.treffer(), 1);
    assert_eq!(
        ziel_server.treffer(),
        0,
        "der Umleitung wurde nicht gefolgt"
    );
}

/// Die Regeln mit der **echten** Umgebung: der Kindprozess setzt `HTTP_PROXY` auf einen
/// Testserver. Kontrolle zuerst: ein Standardclient erreicht den lokalen Server über den Proxy
/// (sonst bewiese „kein Proxy“ nichts). Dann: die lokale Route bleibt direkt; ein Cloud-Ziel geht
/// über den Proxy; auch dort folgt der Transport keinem Redirect.
#[tokio::test]
async fn lokal_ohne_proxy_cloud_mit_umgebungsproxy_und_nie_ein_redirect() {
    if !ist_kind() {
        return kind_ausfuehren(
            module_path!(),
            "lokal_ohne_proxy_cloud_mit_umgebungsproxy_und_nie_ein_redirect",
        );
    }
    let proxy = mock("m", |anfrage| match anfrage.nr {
        0 | 1 => RohAntwort::json("über den Proxy", "stop", 1, 1),
        _ => {
            let mut antwort = RohAntwort::neu(302, "text/plain", Vec::new());
            antwort
                .kopfzeilen
                .push("Location: http://cloud.example/anderswo".into());
            antwort
        }
    })
    .await;
    let direkt = mock("m", |_| RohAntwort::json("direkt", "stop", 1, 1)).await;
    for var in ["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
        std::env::set_var(var, proxy.adresse());
    }

    // Kontrolle: ein Standardclient wird vom Umgebungsproxy abgefangen.
    let antwort = reqwest::Client::new()
        .post(format!("{}/v1/chat/completions", direkt.adresse()))
        .body("{}")
        .send()
        .await
        .unwrap();
    assert_eq!(antwort.status().as_u16(), 200);
    assert_eq!(proxy.treffer(), 1, "Kontrolle: der Umgebungsproxy wirkt");
    assert_eq!(direkt.treffer(), 0);

    // Lokale Route: direkt, der Proxy bleibt unberührt.
    let (ziel, lokaler_anbieter) = lokal(&direkt.basis());
    let (lokal_antwort, _) = chat(&ziel, &lokaler_anbieter).await.unwrap();
    assert_eq!(lokal_antwort.content.as_deref(), Some("direkt"));
    assert_eq!(direkt.treffer(), 1);
    assert_eq!(
        proxy.treffer(),
        1,
        "die lokale Route ging nicht über den Proxy"
    );

    // Cloud-Ziel: über den Umgebungsproxy, mit der vollen Adresse in der Anfragezeile.
    let cloud = Ziel::http("custom", "http://cloud.example/v1", "m");
    assert!(cloud.ist_cloud());
    let cloud_anbieter = anbieter("custom", "http://cloud.example/v1");
    let (cloud_antwort, _) = chat(&cloud, &cloud_anbieter).await.unwrap();
    assert_eq!(cloud_antwort.content.as_deref(), Some("über den Proxy"));
    assert_eq!(proxy.treffer(), 2);
    assert!(proxy.anfragen()[1]
        .zeile
        .contains("http://cloud.example/v1/chat/completions"));

    // Auch beim Cloud-Ziel kein Redirect.
    let umgeleitet = chat(&cloud, &cloud_anbieter).await;
    assert_eq!(fehler(umgeleitet), VersandFehler::Http { status: 302 });
    assert_eq!(proxy.treffer(), 3, "der Umleitung wurde nicht gefolgt");
}

// -- Zielbindung --------------------------------------------------------------------------------

#[tokio::test]
async fn ein_zielwechsel_bei_gleicher_anbieter_id_wird_abgewiesen_und_nichts_gesendet() {
    let server = mock("m", |_| RohAntwort::json("ok", "stop", 1, 1)).await;
    let gebunden = Ziel::http("custom", &server.basis(), "m");
    let umgebogen = Ziel::http("custom", "http://127.0.0.1:9/v1", "m");
    assert_eq!(gebunden.anbieter_id(), umgebogen.anbieter_id());
    let anbieter = anbieter("custom", &server.basis());
    let ergebnis = http::chat_einmal(
        freigabe_uebergang(&gebunden).freigabe,
        &umgebogen,
        &quellen_uebergang(),
        &kontext(&anbieter),
        &chat_inhalt("x"),
    )
    .await;
    assert_eq!(
        fehler(ergebnis),
        VersandFehler::gesperrt(grund::ZIEL_GEWECHSELT)
    );
    assert_eq!(server.treffer(), 0, "es wurde nichts gesendet");
}

#[tokio::test]
async fn jeder_transportweg_loest_die_freigabe_gegen_das_ziel_ein() {
    let server = mock("m", |_| RohAntwort::json("ok", "stop", 1, 1)).await;
    let gebunden = Ziel::http("custom", &server.basis(), "m");
    let anderes = Ziel::http("custom", "http://127.0.0.1:9/v1", "m");
    let anbieter = anbieter("custom", &server.basis());
    let gesperrt = VersandFehler::gesperrt(grund::ZIEL_GEWECHSELT);

    // Strom und Rückfall.
    let ausgabe = Ausgabe {
        on_delta: &|_: &str| {},
        senke: None,
    };
    for ohne_strom in [false, true] {
        let freigabe = freigabe_uebergang(&gebunden).freigabe;
        let nachrichten = nachrichten();
        let grenzen = StreamLimits::default();
        let ergebnis = if ohne_strom {
            http::ohne_strom(
                freigabe,
                &anderes,
                &quellen_uebergang(),
                &kontext(&anbieter),
                &nachrichten,
                &grenzen,
                &ausgabe,
            )
            .await
        } else {
            http::strom(
                freigabe,
                &anderes,
                &quellen_uebergang(),
                &kontext(&anbieter),
                &nachrichten,
                &grenzen,
                &ausgabe,
            )
            .await
        };
        assert_eq!(fehler(ergebnis), gesperrt);
    }
    // Ollama nativ.
    let ergebnis = ollama::nativ(
        freigabe_uebergang(&gebunden).freigabe,
        &anderes,
        &quellen_uebergang(),
        "x".into(),
        false,
    )
    .await;
    assert_eq!(fehler(ergebnis), gesperrt);
    // Bild und Modellliste (Texte, nicht Typen).
    let (_ordner, bild_datei) = bild_datei("a.jpg", b"x");
    let fehlertext = bild::senden(
        freigabe_uebergang(&gebunden).freigabe,
        &anderes,
        &quellen_uebergang(),
        &bild_datei,
        "p",
        10,
    )
    .await
    .unwrap_err();
    assert!(fehlertext.contains("ziel_gewechselt"), "{fehlertext}");
    let fehlertext = modelle::liste(
        freigabe_uebergang(&gebunden).freigabe,
        &anderes,
        &quellen_uebergang(),
        &anbieter,
        "",
    )
    .await
    .unwrap_err();
    assert!(fehlertext.contains("ziel_gewechselt"), "{fehlertext}");
    // Rohes JSON-POST (Agent, Einbettungen, Tokenzählung).
    let ergebnis = json::post(
        freigabe_uebergang(&gebunden).freigabe,
        &anderes,
        &quellen_uebergang(),
        "/tokenize",
        &serde_json::json!({}),
        Duration::from_secs(5),
    )
    .await;
    assert_eq!(ergebnis.unwrap_err(), gesperrt);
    assert_eq!(server.treffer(), 0, "nichts ging hinaus");
}

// -- Weg: rohes JSON-POST -----------------------------------------------------------------------

async fn json_post(
    ziel: &Ziel,
    pfad: &str,
    zeit: Duration,
) -> Result<crate::llm_versand::anfrage::JsonAntwort, VersandFehler> {
    json::post(
        freigabe_uebergang(ziel).freigabe,
        ziel,
        &quellen_uebergang(),
        pfad,
        &serde_json::json!({"content": "x"}),
        zeit,
    )
    .await
}

#[tokio::test]
async fn ein_json_post_liefert_status_und_koerper_und_haengt_den_pfad_an_die_basis() {
    let server = mock("", |anfrage| {
        if anfrage.zeile.contains("/tokenize") {
            RohAntwort::neu(
                200,
                "application/json",
                vec![br#"{"tokens":[1,2,3]}"#.to_vec()],
            )
        } else {
            RohAntwort::text(200, "kein JSON")
        }
    })
    .await;
    let ziel = Ziel::http("local", &format!("{}/", server.adresse()), "");
    let antwort = json_post(&ziel, "/tokenize", Duration::from_secs(5))
        .await
        .unwrap();
    assert!(antwort.erfolgreich());
    assert_eq!(antwort.json, Some(serde_json::json!({"tokens": [1, 2, 3]})));
    assert!(server.anfragen()[0].zeile.starts_with("POST /tokenize "));
    assert!(server.anfragen()[0].body.contains("\"content\":\"x\""));

    // Erfolg ohne gültiges JSON: der Status bleibt, der Körper fehlt.
    let anders = json_post(&ziel, "/ping", Duration::from_secs(5))
        .await
        .unwrap();
    assert!(anders.erfolgreich());
    assert_eq!(anders.json, None);
}

#[tokio::test]
async fn ein_json_post_meldet_fehlerstatus_und_ueberlauf_aber_nie_den_text() {
    let server = mock("", |anfrage| match anfrage.nr {
        0 => RohAntwort::text(503, GEHEIM),
        1 => RohAntwort::text(400, &format!("{GEHEIM} exceeds the available context size")),
        _ => RohAntwort::text(400, &format!("{GEHEIM} anderer Fehler")),
    })
    .await;
    let ziel = Ziel::http("local", &server.basis(), "");
    let busy = json_post(&ziel, "/x", Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(
        (busy.status, busy.ueberlauf, busy.erfolgreich()),
        (503, false, false)
    );
    let ueberlauf = json_post(&ziel, "/x", Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!((ueberlauf.status, ueberlauf.ueberlauf), (400, true));
    let sonst = json_post(&ziel, "/x", Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(
        (sonst.status, sonst.ueberlauf, sonst.json.clone()),
        (400, false, None)
    );
    for antwort in [busy, ueberlauf, sonst] {
        assert!(!format!("{antwort:?}").contains(GEHEIM));
    }
}

#[tokio::test]
async fn ein_json_post_folgt_keinem_redirect() {
    let ziel_server = mock("", |_| RohAntwort::json("zu weit", "stop", 1, 1)).await;
    let adresse = ziel_server.adresse();
    let umleiter = mock("", move |_| {
        let mut antwort = RohAntwort::neu(307, "text/plain", Vec::new());
        antwort
            .kopfzeilen
            .push(format!("Location: {adresse}/tokenize"));
        antwort
    })
    .await;
    let ziel = Ziel::http("local", &umleiter.basis(), "");
    let antwort = json_post(&ziel, "/tokenize", Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(antwort.status, 307);
    assert!(!antwort.erfolgreich());
    assert_eq!(ziel_server.treffer(), 0, "dem Redirect wurde nicht gefolgt");
}

#[tokio::test]
async fn ein_json_post_ist_bei_abgelaufener_zeit_ein_zeitfehler_auch_beim_lesen_des_koerpers() {
    // Der Kopf kommt sofort, der Körper stockt: die Gesamtzeit läuft beim Lesen ab.
    let server = mock("", |_| {
        RohAntwort::neu(
            200,
            "application/json",
            vec![b"{\"a\":".to_vec(), b"1}".to_vec()],
        )
        .mit_pause(Duration::from_millis(600))
    })
    .await;
    let ziel = Ziel::http("local", &server.basis(), "");
    let fehler = json_post(&ziel, "/x", Duration::from_millis(150))
        .await
        .unwrap_err();
    assert_eq!(fehler, VersandFehler::Zeitueberschreitung);
}

#[tokio::test]
async fn ein_json_post_ohne_server_ist_ein_transportfehler() {
    // Port 0 scheitert sofort. An einem geschlossenen Port versucht es Windows
    // rund 2 s lang und hielte so lange die gemeinsame Versandsperre.
    let ziel = Ziel::http("local", "http://127.0.0.1:0", "");
    let fehler = json_post(&ziel, "/x", Duration::from_secs(5))
        .await
        .unwrap_err();
    assert_eq!(fehler, VersandFehler::Transport);
}

// -- Fehlervertrag ------------------------------------------------------------------------------

#[tokio::test]
async fn ein_kontextueberlauf_wird_erkannt_und_sein_text_verworfen() {
    let server = mock("m", |_| {
        RohAntwort::neu(
            400,
            "application/json",
            vec![format!(
                r#"{{"error":{{"type":"exceed_context_size_error","message":"{GEHEIM}: request (9000 tokens) exceeds the available context size"}}}}"#
            )
            .into_bytes()],
        )
    })
    .await;
    let (ziel, anbieter) = lokal(&server.basis());
    let f = fehler(chat(&ziel, &anbieter).await);
    assert_eq!(f, VersandFehler::Kontextueberlauf);
    for text in [f.to_string(), format!("{f:?}"), f.alte_textform()] {
        assert!(!text.contains(GEHEIM), "{text}");
    }
    // Die Aufrufer erkennen den Überlauf wie bisher am Text (`meetings/llm_call.rs`).
    assert!(crate::managers::meetings::llm_call::is_truncation_error(
        &f.alte_textform()
    ));
    assert!(crate::managers::meetings::llm_call::is_splittable_error(
        &f.alte_textform()
    ));
}

#[tokio::test]
async fn jeder_andere_fehlerstatus_traegt_nur_die_zahl() {
    let server = mock("m", |_| {
        RohAntwort::text(503, &format!("{GEHEIM} overloaded"))
    })
    .await;
    let (ziel, anbieter) = lokal(&server.basis());
    let f = fehler(chat(&ziel, &anbieter).await);
    assert_eq!(f, VersandFehler::Http { status: 503 });
    assert!(f.ist_wiederholbar());
    assert!(f
        .alte_textform()
        .contains("API request failed with status 503"));
    assert!(!f.alte_textform().contains(GEHEIM));
}

#[tokio::test]
async fn ohne_server_ist_es_ein_transportfehler_ohne_text() {
    let (ziel, anbieter) = lokal("http://127.0.0.1:0/v1");
    let f = fehler(chat(&ziel, &anbieter).await);
    assert_eq!(f, VersandFehler::Transport);
    // Die Aufrufer unterscheiden „keine Verbindung“ am Präfix (`meetings/chat/controller.rs`).
    assert!(f.alte_textform().starts_with("HTTP request failed"));
}

/// Der Marker steht in Fehlerantworten, Stromfehlern, kaputtem JSON, Ollama-, Bild- und
/// Listenantworten; er darf weder in einem Fehler (alle Textformen) noch im Log erscheinen. Der
/// Kindprozess setzt den Logger (es gibt nur einen je Prozess) und stellt zuerst sicher, dass
/// überhaupt Zeilen ankommen.
#[tokio::test]
async fn anbietertext_gelangt_weder_in_einen_fehler_noch_ins_log() {
    if !ist_kind() {
        return kind_ausfuehren(
            module_path!(),
            "anbietertext_gelangt_weder_in_einen_fehler_noch_ins_log",
        );
    }
    struct Erfasser(Mutex<Vec<String>>);
    impl log::Log for Erfasser {
        fn enabled(&self, _: &log::Metadata) -> bool {
            true
        }
        fn log(&self, satz: &log::Record) {
            self.0.lock().unwrap().push(format!("{}", satz.args()));
        }
        fn flush(&self) {}
    }
    static ERFASSER: OnceLock<Erfasser> = OnceLock::new();
    let erfasser = ERFASSER.get_or_init(|| Erfasser(Mutex::new(Vec::new())));
    log::set_logger(erfasser).expect("ein Logger je Prozess");
    log::set_max_level(log::LevelFilter::Trace);

    let server = mock_ollama("m", |anfrage| match anfrage.zeile.as_str() {
        z if z.contains("/models") => RohAntwort::text(500, GEHEIM),
        z if z.contains("/api/chat") => RohAntwort::text(500, GEHEIM),
        _ if anfrage.body.contains("\"stream\":true") => {
            // Der Strom wird abgelehnt (Rückfall erlaubt) ...
            RohAntwort::text(500, GEHEIM)
        }
        _ if anfrage.body.contains("kaputt") => RohAntwort::neu(
            200,
            "application/json",
            vec![format!("{{\"choices\": {GEHEIM}").into_bytes()],
        ),
        _ if anfrage.body.contains("ereignis") => RohAntwort::neu(
            200,
            "text/event-stream",
            vec![format!("data: {{\"error\":{{\"type\":\"{GEHEIM}\"}}}}\n\n").into_bytes()],
        ),
        _ => RohAntwort::text(500, GEHEIM),
    })
    .await;
    let (ziel, anbieter) = lokal(&server.basis());
    let mut fehlerliste: Vec<VersandFehler> = Vec::new();

    // Antwort am Stück: Fehlerstatus.
    fehlerliste.push(fehler(chat(&ziel, &anbieter).await));
    // Antwort am Stück: kaputtes JSON.
    let ergebnis = http::chat_einmal(
        freigabe_uebergang(&ziel).freigabe,
        &ziel,
        &quellen_uebergang(),
        &kontext(&anbieter),
        &chat_inhalt("kaputt"),
    )
    .await;
    fehlerliste.push(fehler(ergebnis));
    // Strom abgelehnt, dann der Rückfall (ebenfalls Fehlerstatus).
    let (abgelehnt, _) = strom(&ziel, &anbieter, &StreamLimits::default()).await;
    assert!(matches!(abgelehnt, Err(Fehlschlag::OhneStromNeu)));
    let ausgabe = Ausgabe {
        on_delta: &|_: &str| {},
        senke: None,
    };
    let rueckfall = http::ohne_strom(
        freigabe_uebergang(&ziel).freigabe,
        &ziel,
        &quellen_uebergang(),
        &kontext(&anbieter),
        &nachrichten(),
        &StreamLimits::default(),
        &ausgabe,
    )
    .await;
    fehlerliste.push(fehler(rueckfall));
    // Fehlerereignis im Strom (Marker im Typ).
    let (ergebnis, _) = {
        let (gesehen, on_delta) = sammler();
        let ausgabe = Ausgabe {
            on_delta: &on_delta,
            senke: None,
        };
        let nachrichten = vec![StreamMessage::new("user", "ereignis")];
        // Der Haupt-Testserver lehnt `"stream":true` ab; das Fehlerereignis liefert ein zweiter.
        let server2 = mock("m", |_| {
            RohAntwort::neu(
                200,
                "text/event-stream",
                vec![format!("data: {{\"error\":{{\"type\":\"{GEHEIM}\"}}}}\n\n").into_bytes()],
            )
        })
        .await;
        let ziel2 = Ziel::http("custom", &server2.basis(), "m");
        let ergebnis = http::strom(
            freigabe_uebergang(&ziel2).freigabe,
            &ziel2,
            &quellen_uebergang(),
            &kontext(&anbieter),
            &nachrichten,
            &StreamLimits::default(),
            &ausgabe,
        )
        .await;
        (ergebnis, gesehen)
    };
    fehlerliste.push(fehler(ergebnis));
    // Ollama, Modellliste, Bild.
    let ollama_ziel = Ziel::http("ollama", &format!("{}/api/chat", server.adresse()), "m");
    let nativ = ollama::nativ(
        freigabe_uebergang(&ollama_ziel).freigabe,
        &ollama_ziel,
        &quellen_uebergang(),
        "x".into(),
        false,
    )
    .await;
    fehlerliste.push(fehler(nativ));
    let mut texte: Vec<String> = Vec::new();
    texte.push(
        modelle::liste(
            freigabe_uebergang(&ziel).freigabe,
            &ziel,
            &quellen_uebergang(),
            &anbieter,
            "",
        )
        .await
        .unwrap_err(),
    );
    let (_ordner, bild_datei) = bild_datei("a.jpg", b"x");
    texte.push(
        bild::senden(
            freigabe_uebergang(&ziel).freigabe,
            &ziel,
            &quellen_uebergang(),
            &bild_datei,
            "p",
            10,
        )
        .await
        .unwrap_err(),
    );

    assert_eq!(
        fehlerliste.len(),
        5,
        "fünf Wege mit Fehler, dazu Liste und Bild in `texte`"
    );
    for f in &fehlerliste {
        for text in [f.to_string(), format!("{f:?}"), f.alte_textform()] {
            assert!(!text.contains(GEHEIM), "Fehler trägt Anbietertext: {text}");
        }
    }
    for text in &texte {
        assert!(
            !text.contains(GEHEIM),
            "Fehlertext trägt Anbietertext: {text}"
        );
    }
    let zeilen = erfasser.0.lock().unwrap().clone();
    assert!(
        !zeilen.is_empty(),
        "der Logger sah nichts: die Prüfung wäre leer"
    );
    for zeile in &zeilen {
        assert!(
            !zeile.contains(GEHEIM),
            "Logzeile trägt Anbietertext: {zeile}"
        );
    }
}

// -- Weg: Strom ---------------------------------------------------------------------------------

#[tokio::test]
async fn ollama_anfrageform_bleibt_fuer_beide_modelle_gleich() {
    let server = mock_ollama("probe:klein", |_| RohAntwort::strom(&["ok"])).await;
    let provider = anbieter("ollama", &server.basis());
    for model in ["probe:cloud", "probe:klein"] {
        let ziel = Ziel::aus_provider(&provider, model);
        assert!(strom(&ziel, &provider, &StreamLimits::default())
            .await
            .0
            .is_ok());
    }
    let anfragen = server.anfragen();
    assert_eq!(anfragen.len(), 2);
    for (anfrage, model) in anfragen.iter().zip(["probe:cloud", "probe:klein"]) {
        let body: serde_json::Value = serde_json::from_str(&anfrage.body).unwrap();
        assert_eq!(body["model"], model);
        assert!(body.get("chat_template_kwargs").is_none());
        assert!(body.get("seed").is_none());
    }
}

#[tokio::test]
async fn ein_strom_liefert_die_stuecke_in_reihenfolge_und_den_ganzen_text() {
    let server = mock("m", |anfrage| {
        assert!(
            anfrage.body.contains("\"stream\":true"),
            "Streaming angefragt"
        );
        RohAntwort::strom(&["Das ", "Budget ", "steht [Q1]."])
    })
    .await;
    let (ziel, anbieter) = lokal(&server.basis());
    let (ergebnis, stuecke) = strom(&ziel, &anbieter, &StreamLimits::default()).await;
    let (text, _) = ergebnis.unwrap();
    assert_eq!(text, "Das Budget steht [Q1].");
    assert_eq!(stuecke, vec!["Das ", "Budget ", "steht [Q1]."]);
}

#[tokio::test]
async fn ein_strom_ohne_done_endet_mit_der_verbindung_und_streng_ist_das_ein_fehler() {
    let server = mock("m", |_| {
        RohAntwort::neu(200, "text/event-stream", sse_text(&["Ende ", "ohne DONE"]))
    })
    .await;
    let (ziel, anbieter) = lokal(&server.basis());
    let (ergebnis, _) = strom(&ziel, &anbieter, &StreamLimits::default()).await;
    assert_eq!(ergebnis.unwrap().0, "Ende ohne DONE");
    let streng = StreamLimits {
        strict: true,
        ..StreamLimits::default()
    };
    let (ergebnis, _) = strom(&ziel, &anbieter, &streng).await;
    assert_eq!(fehler(ergebnis), VersandFehler::Protokoll);
}

#[tokio::test]
async fn eine_ganze_json_antwort_zaehlt_als_ein_stueck() {
    let server = mock("m", |_| RohAntwort::json("Alles auf einmal", "stop", 1, 1)).await;
    let (ziel, anbieter) = lokal(&server.basis());
    let (ergebnis, stuecke) = strom(&ziel, &anbieter, &StreamLimits::default()).await;
    assert_eq!(ergebnis.unwrap().0, "Alles auf einmal");
    assert_eq!(stuecke, vec!["Alles auf einmal"]);
}

#[tokio::test]
async fn ein_abgelehnter_strom_erlaubt_einen_neuen_versuch_ohne_strom() {
    let server = mock("m", |anfrage| {
        if anfrage.nr == 0 {
            assert!(anfrage.body.contains("\"stream\":true"));
            RohAntwort::text(400, "stream not supported")
        } else {
            assert!(anfrage.body.contains("\"stream\":false"), "ohne Streaming");
            RohAntwort::json("Rückfall", "stop", 5, 1)
        }
    })
    .await;
    let (ziel, anbieter) = lokal(&server.basis());
    // Der Transport macht genau EINEN Request und meldet, dass ein neuer Versuch erlaubt wäre.
    let (ergebnis, stuecke) = strom(&ziel, &anbieter, &StreamLimits::default()).await;
    assert!(
        matches!(ergebnis, Err(Fehlschlag::OhneStromNeu)),
        "{ergebnis:?}"
    );
    assert!(stuecke.is_empty());
    assert_eq!(server.treffer(), 1, "kein heimlicher zweiter Request");

    // Der neue Versuch ist ein eigener Aufruf.
    let (gesehen, on_delta) = sammler();
    let ausgabe = Ausgabe {
        on_delta: &on_delta,
        senke: None,
    };
    let (text, verbrauch) = http::ohne_strom(
        freigabe_uebergang(&ziel).freigabe,
        &ziel,
        &quellen_uebergang(),
        &kontext(&anbieter),
        &nachrichten(),
        &StreamLimits::default(),
        &ausgabe,
    )
    .await
    .unwrap();
    assert_eq!(text, "Rückfall");
    assert_eq!(verbrauch.prompt_tokens, 5);
    assert_eq!(*gesehen.lock().unwrap(), vec!["Rückfall"]);
    assert_eq!(server.treffer(), 2);
}

#[tokio::test]
async fn ein_fehler_nach_dem_ersten_token_ist_ein_fehler_und_kein_neuer_versuch() {
    let server = mock("m", |_| {
        let mut stuecke = sse_text(&["Teil "]);
        stuecke.push(b"data: {\"error\":{\"type\":\"server_error\"}}\n\n".to_vec());
        RohAntwort::neu(200, "text/event-stream", stuecke)
    })
    .await;
    let (ziel, anbieter) = lokal(&server.basis());
    let (ergebnis, stuecke) = strom(&ziel, &anbieter, &StreamLimits::default()).await;
    assert_eq!(fehler(ergebnis), VersandFehler::Protokoll);
    assert_eq!(stuecke, vec!["Teil "]);
    assert_eq!(server.treffer(), 1);
}

#[tokio::test]
async fn denktexte_gehen_an_die_senke_und_nie_in_den_text() {
    let server = mock("m", |_| {
        let mut stuecke = sse_denken(&["Ich prüfe"]);
        stuecke.extend(sse_text(&["Antwort"]));
        stuecke.push(b"data: [DONE]\n\n".to_vec());
        RohAntwort::neu(200, "text/event-stream", stuecke)
    })
    .await;
    let (ziel, anbieter) = lokal(&server.basis());
    let (gedanken, senke) = sammler();
    let (texte, on_delta) = sammler();
    let senke: crate::llm_client::DenkSenke = std::sync::Arc::new(senke);
    let ausgabe = Ausgabe {
        on_delta: &on_delta,
        senke: Some(senke),
    };
    let (text, _) = http::strom(
        freigabe_uebergang(&ziel).freigabe,
        &ziel,
        &quellen_uebergang(),
        &kontext(&anbieter),
        &nachrichten(),
        &StreamLimits::default(),
        &ausgabe,
    )
    .await
    .unwrap();
    assert_eq!(text, "Antwort");
    assert_eq!(*gedanken.lock().unwrap(), vec!["Ich prüfe"]);
    assert_eq!(*texte.lock().unwrap(), vec!["Antwort"]);
}

#[tokio::test]
async fn eine_ausufernde_antwort_wird_an_der_grenze_abgeschnitten() {
    let server = mock("m", |_| {
        let stueck = "x".repeat(4096);
        let teile: Vec<&str> = (0..12).map(|_| stueck.as_str()).collect();
        RohAntwort::neu(200, "text/event-stream", sse_text(&teile))
    })
    .await;
    let (ziel, anbieter) = lokal(&server.basis());
    let (ergebnis, _) = strom(&ziel, &anbieter, &StreamLimits::default()).await;
    let (text, _) = ergebnis.unwrap();
    assert!(text.chars().count() <= STREAM_MAX_CHARS);
    assert!(text.chars().count() >= STREAM_MAX_CHARS - 4096);
    // Streng ist die Überschreitung ein Fehler.
    let streng = StreamLimits {
        strict: true,
        ..StreamLimits::default()
    };
    let (ergebnis, _) = strom(&ziel, &anbieter, &streng).await;
    assert_eq!(fehler(ergebnis), VersandFehler::Protokoll);
}

// -- Weg: Bild ----------------------------------------------------------------------------------

fn bild_datei(name: &str, inhalt: &[u8]) -> (tempfile::TempDir, std::path::PathBuf) {
    let ordner = tempfile::tempdir().unwrap();
    let pfad = ordner.path().join(name);
    std::fs::write(&pfad, inhalt).unwrap();
    (ordner, pfad)
}

async fn bild_senden(
    basis: &str,
    datei: &std::path::Path,
) -> Result<crate::llm_client::ImageReply, String> {
    let ziel = Ziel::eingebaut("m", basis);
    bild::senden(
        freigabe_uebergang(&ziel).freigabe,
        &ziel,
        &quellen_uebergang(),
        datei,
        "Frage",
        200,
    )
    .await
}

#[tokio::test]
async fn eine_bildantwort_kommt_zurueck_und_der_server_sah_das_bild() {
    let server = mock("m", |_| {
        RohAntwort::json("sprecher_raum\nEine Person am Pult.", "stop", 1, 1)
    })
    .await;
    let (_ordner, datei) = bild_datei("0001.jpg", b"jpegbytes");
    let antwort = bild_senden(&server.basis(), &datei).await.unwrap();
    assert_eq!(antwort.content, "sprecher_raum\nEine Person am Pult.");
    assert!(!antwort.truncated);
    let gesendet: serde_json::Value = serde_json::from_str(&server.anfragen()[0].body).unwrap();
    assert_eq!(gesendet["messages"][0]["content"][1]["text"], "Frage");
    assert!(gesendet["messages"][0]["content"][0]["image_url"]["url"]
        .as_str()
        .unwrap()
        .starts_with("data:image/jpeg;base64,"));
}

#[tokio::test]
async fn abgeschnittene_leere_und_leerzeichen_antworten_werden_gemeldet_nicht_versteckt() {
    let server = mock("m", |anfrage| match anfrage.nr {
        0 => RohAntwort::json("abc", "length", 1, 1),
        1 => RohAntwort::neu(
            200,
            "application/json",
            vec![br#"{"choices":[{"message":{"content":null},"finish_reason":"stop"}]}"#.to_vec()],
        ),
        _ => RohAntwort::json("   ", "stop", 1, 1),
    })
    .await;
    let (_ordner, datei) = bild_datei("a.png", b"png");
    let erste = bild_senden(&server.basis(), &datei).await.unwrap();
    assert_eq!((erste.content.as_str(), erste.truncated), ("abc", true));
    let zweite = bild_senden(&server.basis(), &datei).await.unwrap();
    assert_eq!((zweite.content.as_str(), zweite.truncated), ("", false));
    let dritte = bild_senden(&server.basis(), &datei).await.unwrap();
    assert_eq!(dritte.content, "   ");
}

#[tokio::test]
async fn schlechte_bilder_und_serverfehler_tragen_einen_code_aber_keinen_servertext() {
    let server = mock("m", |_| RohAntwort::text(500, GEHEIM)).await;
    let basis = server.basis();
    let (_ordner, datei) = bild_datei("a.jpg", b"x");
    let fehlertext = bild_senden(&basis, &datei).await.unwrap_err();
    assert!(
        fehlertext.starts_with("request_failed: HTTP 500"),
        "{fehlertext}"
    );
    assert!(!fehlertext.contains(GEHEIM), "{fehlertext}");

    let (_o2, leer) = bild_datei("e.jpg", b"");
    let fehlertext = bild_senden(&basis, &leer).await.unwrap_err();
    assert!(fehlertext.starts_with("image_empty"), "{fehlertext}");
    let (_o3, text) = bild_datei("a.txt", b"x");
    let fehlertext = bild_senden(&basis, &text).await.unwrap_err();
    assert!(fehlertext.starts_with("image_unsupported"), "{fehlertext}");
    let fehlend = std::path::Path::new("/gibt/es/nicht.jpg");
    let fehlertext = bild_senden(&basis, fehlend).await.unwrap_err();
    assert!(fehlertext.starts_with("image_unreadable"), "{fehlertext}");
    // Kein Server: Verbindungsfehler, kein Hänger.
    let fehlertext = bild_senden("http://127.0.0.1:0/v1", &datei)
        .await
        .unwrap_err();
    assert!(fehlertext.starts_with("request_failed"), "{fehlertext}");
    assert_eq!(
        server.treffer(),
        1,
        "nur der erste Aufruf erreichte den Server"
    );
}

// -- Weg: Ollama und Modellliste ----------------------------------------------------------------

#[tokio::test]
async fn natives_ollama_liefert_text_und_eigene_zaehler_und_laedt_ohne_gpu_wenn_verlangt() {
    let server = mock_ollama("m", |_| {
        RohAntwort::neu(
            200,
            "application/json",
            vec![
                br#"{"message":{"content":"Hallo"},"prompt_eval_count":7,"eval_count":3}"#.to_vec(),
            ],
        )
    })
    .await;
    let ziel = Ziel::http("ollama", &format!("{}/api/chat", server.adresse()), "m");
    let (text, verbrauch) = ollama::nativ(
        freigabe_uebergang(&ziel).freigabe,
        &ziel,
        &quellen_uebergang(),
        "Prompt".into(),
        true,
    )
    .await
    .unwrap();
    assert_eq!(text.as_deref(), Some("Hallo"));
    assert_eq!(
        (verbrauch.prompt_tokens, verbrauch.completion_tokens),
        (7, 3)
    );
    let gesendet: serde_json::Value = serde_json::from_str(&server.anfragen()[0].body).unwrap();
    assert_eq!(gesendet["options"]["num_gpu"], 0);
    assert_eq!(gesendet["keep_alive"], 0);
    assert_eq!(gesendet["stream"], false);
}

#[tokio::test]
async fn das_entladen_schickt_keep_alive_null_und_scheitert_still() {
    let server = mock_ollama("m", |_| RohAntwort::text(200, "{}")).await;
    let ziel = Ziel::http("ollama", &format!("{}/api/generate", server.adresse()), "m");
    ollama::entladen(
        freigabe_uebergang(&ziel).freigabe,
        &ziel,
        &quellen_uebergang(),
    )
    .await;
    assert_eq!(server.treffer(), 1);
    assert!(server.anfragen()[0].zeile.starts_with("POST /api/generate"));
    // Ohne Server: kein Fehler, kein Hänger.
    let tot = Ziel::http("ollama", "http://127.0.0.1:0/api/generate", "m");
    ollama::entladen(
        freigabe_uebergang(&tot).freigabe,
        &tot,
        &quellen_uebergang(),
    )
    .await;
}

#[tokio::test]
async fn die_modellliste_kennt_beide_formate_und_meldet_fehler_ohne_text() {
    let server = mock("m", |anfrage| match anfrage.nr {
        0 => RohAntwort::neu(
            200,
            "application/json",
            vec![br#"{"data":[{"id":"a"},{"name":"b"},{"x":1}]}"#.to_vec()],
        ),
        1 => RohAntwort::neu(200, "application/json", vec![br#"["c","d"]"#.to_vec()]),
        _ => RohAntwort::text(401, GEHEIM),
    })
    .await;
    let (ziel, anbieter) = lokal(&server.basis());
    let quellen = quellen_uebergang();
    let liste = || {
        modelle::liste(
            freigabe_uebergang(&ziel).freigabe,
            &ziel,
            &quellen,
            &anbieter,
            "",
        )
    };
    assert_eq!(liste().await.unwrap(), vec!["a", "b"]);
    assert_eq!(liste().await.unwrap(), vec!["c", "d"]);
    let fehlertext = liste().await.unwrap_err();
    assert!(fehlertext.contains("401"), "{fehlertext}");
    assert!(!fehlertext.contains(GEHEIM), "{fehlertext}");
    assert!(server.anfragen()[0].zeile.starts_with("GET /v1/models"));
}

#[tokio::test]
async fn geschuetzt_kein_netz_an_jedem_ausgang_lokal_bleibt_erlaubt() {
    use crate::llm_versand::testhaken;
    use crate::projekte::versandschutz::Nachweis;
    let _wache = testhaken::wache();
    let proxy = mock("m", |_| RohAntwort::json("ok", "stop", 1, 1)).await;
    testhaken::setze_cloud_proxy(&proxy.adresse());
    let ziel = Ziel::http("custom", "http://cloud.example/v1", "m");
    let provider = anbieter("custom", "http://cloud.example/v1");
    let gesperrt = VersandFehler::gesperrt(grund::NUR_LOKAL);
    let (_ordner, datei) = bild_datei("a.jpg", b"x");
    Nachweis::geschuetzt()
        .mit(async {
            assert_eq!(fehler(chat(&ziel, &provider).await), gesperrt);
            assert_eq!(
                fehler(strom(&ziel, &provider, &StreamLimits::default()).await.0),
                gesperrt
            );
            let auftrag = || freigabe_uebergang(&ziel).freigabe;
            let quellen = quellen_uebergang();
            let ausgabe = Ausgabe {
                on_delta: &|_| {},
                senke: None,
            };
            let ergebnis = http::ohne_strom(
                auftrag(),
                &ziel,
                &quellen,
                &kontext(&provider),
                &nachrichten(),
                &StreamLimits::default(),
                &ausgabe,
            )
            .await;
            assert_eq!(fehler(ergebnis), gesperrt);
            assert_eq!(
                fehler(ollama::nativ(auftrag(), &ziel, &quellen, "x".into(), false).await),
                gesperrt
            );
            ollama::entladen(auftrag(), &ziel, &quellen).await;
            let ergebnis = json::post(
                auftrag(),
                &ziel,
                &quellen,
                "/embeddings",
                &serde_json::json!({"input":["x"]}),
                Duration::from_secs(2),
            )
            .await;
            assert_eq!(ergebnis.unwrap_err(), gesperrt);
            let bild = bild::senden(auftrag(), &ziel, &quellen, &datei, "p", 10).await;
            assert_eq!(bild.unwrap_err(), gesperrt.alte_textform());
            let liste = modelle::liste(auftrag(), &ziel, &quellen, &provider, "").await;
            assert_eq!(liste.unwrap_err(), gesperrt.alte_textform());
            assert_eq!(proxy.treffer(), 0);
            let (lokales_ziel, lokal_provider) = lokal(&proxy.basis());
            assert!(chat(&lokales_ziel, &lokal_provider).await.is_ok());
            assert_eq!(proxy.treffer(), 1);
        })
        .await;
}

#[tokio::test]
async fn fish_und_lokale_clients_ohne_proxy_und_weiterleitung() {
    use crate::managers::tts::providers::test_http::{FakeServer, Reply};
    use crate::projekte::versandschutz::Nachweis;

    if !ist_kind() {
        return kind_ausfuehren(
            module_path!(),
            "fish_und_lokale_clients_ohne_proxy_und_weiterleitung",
        );
    }
    let fremd = FakeServer::start(|_| Reply::text(200, "")).await;
    let ziel = fremd.root.clone();
    let lokal = FakeServer::start(move |req| {
        if req.path == "/api/show" {
            return Reply::json(200, serde_json::json!({"details":{}}));
        }
        Reply::redirect(&ziel)
    })
    .await;
    for var in ["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
        std::env::set_var(var, &fremd.root);
    }
    let url = format!("http://localhost:{}/v1", lokal.port);
    let client = crate::llm_client::lokaler_client().build().unwrap();
    assert_eq!(
        client.get(&url).send().await.unwrap().status().as_u16(),
        302
    );
    let (ziel, provider) = self::lokal(&url);
    assert!(Nachweis::geschuetzt()
        .mit(chat(&ziel, &provider))
        .await
        .is_err());
    let fish = crate::managers::tts::TtsCore::for_test(lokal.port);
    let ergebnis = Nachweis::geschuetzt()
        .mit(fish.fish_fuer_test(lokal.port))
        .await;
    assert!(ergebnis.is_err());
    assert_eq!(lokal.count("/v1/tts"), 1);
    assert_eq!(lokal.count("/v1/chat/completions"), 1);
    assert_eq!(fremd.requests().len(), 0);
}

#[tokio::test]
async fn ollama_cloud_im_namen_oder_in_der_modellauskunft() {
    use crate::managers::tts::providers::test_http::{FakeServer, Reply};
    use crate::projekte::versandschutz::Nachweis;
    let server = FakeServer::start(|req| {
        if req.path == "/v1/chat/completions" {
            return Reply::json(
                200,
                serde_json::json!({
                    "choices":[{"message":{"role":"assistant","content":"ok"}}]
                }),
            );
        }
        Reply::json(
            200,
            serde_json::json!({
                "remote_host": "https://ollama.com",
                "remote_model": "modell"
            }),
        )
    })
    .await;
    let basis = format!("{}/v1", server.root);
    let provider = anbieter("ollama", &basis);
    for modell in ["modell:cloud", "modell:8b-cloud", "alias"] {
        let ziel = Ziel::http("ollama", &basis, modell);
        assert_eq!(ziel.ist_cloud(), modell != "alias");
        let antwort = Nachweis::geschuetzt().mit(chat(&ziel, &provider)).await;
        assert_eq!(fehler(antwort), VersandFehler::gesperrt(grund::NUR_LOKAL));
        assert_eq!(server.count("/v1/chat/completions"), 0);
    }
    assert_eq!(server.count("/api/show"), 1);
    let dir = tempfile::tempdir().unwrap();
    let pfad = dir.path().join("profil.json");
    std::fs::write(&pfad, r#"{"settings":{"compliance_profile":"eu"}}"#).unwrap();
    crate::projekte::versandschutz::testprofil(&pfad);
    let mut s = crate::settings::AppSettings::test_ollama();
    s.llm_connections[0].base_url = basis.clone();
    s.llm_models[0].remote_id = "alias".into();
    s.llm_models[0].id = crate::settings::LlmModelConfig::make_id("v", "alias");
    s.llm_active_model_id = Some(s.llm_models[0].id.clone());
    s.sync_legacy_from_llm();
    let ziel = Ziel::http("ollama", &basis, "alias");
    crate::managers::compliance::TEST_SETTINGS
        .scope(s, async {
            let eigen = Nachweis::eigene_eingabe();
            assert!(eigen.clone().mit(chat(&ziel, &provider)).await.is_ok());
            use crate::voice_call::freigabe::tests as chat_test;
            let store = std::sync::Arc::new(
                crate::conversations::store::ConversationStore::open_in_memory().unwrap(),
            );
            let id = store.create(None).unwrap().id;
            let fragen = [
                chat_test::grundtext(),
                chat_test::nachricht("user", "Hallo", true),
            ];
            let (verlauf, _) = Nachweis::gespraech(&store, &id, &fragen, &chat_test::keine, false);
            store.app_bezug_setzen(&id).unwrap();
            for n in [verlauf, Nachweis::ohne()] {
                assert_eq!(
                    fehler(n.mit(chat(&ziel, &provider)).await),
                    VersandFehler::gesperrt(grund::NUR_LOKAL)
                );
            }
        })
        .await;
    assert_eq!(server.count("/v1/chat/completions"), 1);
    assert_eq!(server.count("/api/show"), 4);
    // Bei „Nur lokal“ sperrt auch ein Alias ohne geschützten Auftrag.
    std::fs::write(&pfad, r#"{"settings":{"compliance_profile":"local_only"}}"#).unwrap();
    for modell in ["probe:cloud", "alias"] {
        let ziel = Ziel::http("ollama", &basis, modell);
        let antwort = Nachweis::eigene_eingabe().mit(chat(&ziel, &provider)).await;
        assert_eq!(fehler(antwort), VersandFehler::gesperrt(grund::NUR_LOKAL));
    }
    assert_eq!(server.count("/v1/chat/completions"), 1);
    assert_eq!(server.count("/api/show"), 5);
    let ziel = Ziel::aus_provider(&provider, "probe:cloud");
    let quellen = quellen_uebergang();
    let frei = || freigabe_uebergang(&ziel).freigabe;
    let gesperrt = VersandFehler::gesperrt(grund::NUR_LOKAL);
    assert_eq!(
        fehler(ollama::nativ(frei(), &ziel, &quellen, "Text".into(), false).await),
        gesperrt
    );
    let agent = json::post(
        frei(),
        &ziel,
        &quellen,
        "/chat/completions",
        &serde_json::json!({"model":"probe:cloud"}),
        Duration::from_secs(2),
    )
    .await;
    assert_eq!(agent.unwrap_err(), gesperrt);
    assert_eq!(server.count("/v1/chat/completions"), 1);
    assert_eq!(server.count("/api/show"), 5);
}

#[tokio::test]
async fn uebergabefrist_bricht_vor_nutzdaten_ab() {
    use crate::managers::tts::providers::test_http::{FakeServer, Reply};
    use crate::projekte::versandschutz::{Nachweis, TESTFRIST};
    let server = FakeServer::start(|_| Reply::text(200, "")).await;
    let client = crate::llm_client::lokaler_client().build().unwrap();
    let req = client
        .post(&server.root)
        .json(&serde_json::json!({"input":"Text"}));
    let schutz = Nachweis::ohne().pruefen().await.unwrap();
    let antwort = TESTFRIST
        .scope(Duration::ZERO, http::senden(req, Some(schutz)))
        .await;
    assert_eq!(antwort.unwrap_err(), VersandFehler::Zeitueberschreitung);
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn alias_am_fremden_port_und_wechsel_ohne_wartezeit() {
    use crate::managers::tts::providers::test_http::{FakeServer, Reply};
    use crate::projekte::versandschutz::Nachweis;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let stand = Arc::new(AtomicUsize::new(0));
    let modus = stand.clone();
    let server = FakeServer::start(move |req| match req.path.as_str() {
        "/api/show" => {
            assert_eq!(req.json(), serde_json::json!({"model":"alias"}));
            match modus.load(Ordering::SeqCst) {
                0 => Reply::json(200, serde_json::json!({"details":{}})),
                1 => Reply::json(200, serde_json::json!({"remote_host":"https://ollama.com"})),
                _ => Reply::text(200, "{"),
            }
        }
        "/v1/chat/completions" => Reply::json(
            200,
            serde_json::json!({"choices":[{"message":{"role":"assistant","content":"ok"}}]}),
        ),
        _ => Reply::text(404, ""),
    })
    .await;
    let basis = format!("{}/v1", server.root);
    let provider = anbieter("custom", &basis);
    let ziel = Ziel::http("custom", &basis, "alias");
    let senden = || Nachweis::geschuetzt().mit(chat(&ziel, &provider));
    stand.store(1, Ordering::SeqCst);
    assert_eq!(
        fehler(senden().await),
        VersandFehler::gesperrt(grund::NUR_LOKAL)
    );
    assert_eq!(server.count("/v1/chat/completions"), 0);
    stand.store(0, Ordering::SeqCst);
    assert!(senden().await.is_ok());
    for modus in [1, 2] {
        stand.store(modus, Ordering::SeqCst);
        assert_eq!(
            fehler(senden().await),
            VersandFehler::gesperrt(grund::NUR_LOKAL)
        );
    }
    assert_eq!(server.count("/api/show"), 4);
    assert_eq!(server.count("/v1/chat/completions"), 1);
}

#[tokio::test]
async fn fehlende_route_bleibt_lokal_unverstaendliche_antwort_sperrt() {
    use crate::managers::tts::providers::test_http::{FakeServer, Reply};
    use crate::projekte::versandschutz::Nachweis;

    for status in [404, 405, 200] {
        let server = FakeServer::start(move |req| match req.path.as_str() {
            "/api/show" => Reply::text(status, "kein JSON"),
            "/v1/chat/completions" => Reply::json(
                200,
                serde_json::json!({"choices":[{"message":{"role":"assistant","content":"ok"}}]}),
            ),
            _ => Reply::text(404, ""),
        })
        .await;
        let (ziel, provider) = lokal(&format!("{}/v1", server.root));
        let antwort = Nachweis::geschuetzt().mit(chat(&ziel, &provider)).await;
        assert_eq!(server.count("/api/show"), 1);
        if status == 200 {
            assert_eq!(fehler(antwort), VersandFehler::gesperrt(grund::NUR_LOKAL));
            assert_eq!(server.count("/v1/chat/completions"), 0);
        } else {
            assert!(antwort.is_ok());
            assert_eq!(server.count("/v1/chat/completions"), 1);
        }
    }
}

#[tokio::test]
async fn unbekannter_pfad_mit_erfolgsstatus_bleibt_lokal() {
    use crate::managers::tts::providers::test_http::{FakeServer, Reply};
    use crate::projekte::versandschutz::Nachweis;

    // So antwortet LM Studio auf Pfade, die es nicht kennt.
    let server = FakeServer::start(|req| match req.path.as_str() {
        "/v1/chat/completions" => Reply::json(
            200,
            serde_json::json!({"choices":[{"message":{"role":"assistant","content":"ok"}}]}),
        ),
        _ => Reply::json(
            200,
            serde_json::json!({"error":"Unexpected endpoint or method."}),
        ),
    })
    .await;
    let (ziel, provider) = lokal(&format!("{}/v1", server.root));
    assert!(Nachweis::geschuetzt()
        .mit(chat(&ziel, &provider))
        .await
        .is_ok());
    assert_eq!(server.count("/v1/chat/completions"), 1);
}

async fn localhost_listener(
    test: &str,
) -> Option<(tokio::net::TcpListener, tokio::net::TcpListener)> {
    use std::io::ErrorKind;
    use tokio::net::TcpListener;

    for _ in 0..10 {
        let v4 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = v4.local_addr().unwrap().port();
        match TcpListener::bind((std::net::Ipv6Addr::LOCALHOST, port)).await {
            Ok(v6) => return Some((v4, v6)),
            Err(e) if e.kind() == ErrorKind::AddrInUse => continue,
            Err(e)
                if e.kind() == ErrorKind::AddrNotAvailable
                    || matches!(e.raw_os_error(), Some(10047 | 97 | 47)) =>
            {
                eprintln!("{test} übersprungen, ::1 fehlt ({e})");
                return None;
            }
            Err(e) => panic!("::1: {e}"),
        }
    }
    panic!("Kein gemeinsamer Port für 127.0.0.1 und ::1");
}

fn lokale_auskunft(
    req: &crate::managers::tts::providers::test_http::Req,
) -> crate::managers::tts::providers::test_http::Reply {
    use crate::managers::tts::providers::test_http::Reply;
    match req.path.as_str() {
        "/api/show" => Reply::json(200, serde_json::json!({"details":{}})),
        "/v1/chat/completions" => Reply::json(
            200,
            serde_json::json!({"choices":[{"message":{"role":"assistant","content":"ok"}}]}),
        ),
        _ => Reply::text(404, ""),
    }
}

async fn localhost_chat(port: u16) -> (Versuch<ChatReply>, Vec<std::net::IpAddr>) {
    use crate::llm_client::TEST_IPS;
    use crate::projekte::versandschutz::Nachweis;

    let basis = format!("http://localhost:{port}/v1");
    let ziel = Ziel::http("ollama", &basis, "m");
    let provider = anbieter("ollama", &basis);
    TEST_IPS
        .scope(Default::default(), async {
            let antwort = Nachweis::geschuetzt().mit(chat(&ziel, &provider)).await;
            (antwort, TEST_IPS.with(|ips| ips.take()))
        })
        .await
}

#[tokio::test]
async fn localhost_nur_ipv4_ohne_ipv6_abfrage() {
    use crate::managers::tts::providers::test_http::FakeServer;
    use std::net::{IpAddr, Ipv4Addr};

    let server = FakeServer::start(lokale_auskunft).await;
    let (antwort, ips) = localhost_chat(server.port).await;
    assert!(antwort.is_ok());
    assert_eq!(ips, [IpAddr::V4(Ipv4Addr::LOCALHOST)]);
    assert_eq!(server.count("/api/show"), 1);
    assert_eq!(server.count("/v1/chat/completions"), 1);
    assert_eq!(
        server.requests()[1].json()["messages"][0]["content"],
        "Hallo"
    );
}

#[tokio::test]
async fn localhost_nur_ipv6_mit_frischer_auskunft() {
    use crate::managers::tts::providers::test_http::{FakeServer, Reply};
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let Some((v4, v6)) = localhost_listener("localhost_nur_ipv6_mit_frischer_auskunft").await
    else {
        return;
    };
    drop(v4);
    let anfragen = AtomicUsize::new(0);
    let server = FakeServer::start_auf(v6, move |req| {
        if req.path == "/api/show" && anfragen.fetch_add(1, Ordering::SeqCst) != 0 {
            return Reply::json(200, serde_json::json!({"remote_host":"https://ollama.com"}));
        }
        lokale_auskunft(req)
    });
    let ipv6 = IpAddr::V6(Ipv6Addr::LOCALHOST);
    let (antwort, ips) = localhost_chat(server.port).await;
    assert!(antwort.is_ok());
    assert_eq!(ips, [IpAddr::V4(Ipv4Addr::LOCALHOST), ipv6]);
    let (antwort, ips) = localhost_chat(server.port).await;
    assert_eq!(fehler(antwort), VersandFehler::gesperrt(grund::NUR_LOKAL));
    assert_eq!(ips, [ipv6]);
    assert_eq!(server.count("/api/show"), 2);
    assert_eq!(server.count("/v1/chat/completions"), 1);
    assert_eq!(
        server.requests()[1].json()["messages"][0]["content"],
        "Hallo"
    );
}

#[tokio::test]
async fn localhost_ipv4_gebunden_auch_nach_listener_ende() {
    use crate::managers::tts::providers::test_http::{FakeServer, Reply};
    use crate::projekte::versandschutz::Nachweis;
    use std::net::{IpAddr, Ipv4Addr};
    use std::sync::atomic::Ordering;

    let Some((v4, v6)) =
        localhost_listener("localhost_ipv4_gebunden_auch_nach_listener_ende").await
    else {
        return;
    };
    let lokal = FakeServer::start_auf(v4, lokale_auskunft);
    let cloud = FakeServer::start_auf(v6, |_| {
        Reply::json(200, serde_json::json!({"remote_host":"https://ollama.com"}))
    });
    let (antwort, ips) = localhost_chat(lokal.port).await;
    assert!(antwort.is_ok());
    assert_eq!(ips, [IpAddr::V4(Ipv4Addr::LOCALHOST)]);
    assert_eq!(
        lokal.requests()[1].json()["messages"][0]["content"],
        "Hallo"
    );

    let basis = format!("http://localhost:{}/v1", lokal.port);
    let ziel = Ziel::http("ollama", &basis, "m");
    let client = http::client(&ziel, None, Some(Duration::from_secs(5)))
        .await
        .unwrap();
    let req = client
        .post(format!("{basis}/chat/completions"))
        .body("Hallo");
    let uebergabe = Nachweis::geschuetzt()
        .mit(async {
            let freigabe = freigabe_uebergang(&ziel).freigabe;
            freigabe.uebergabe(&ziel, &quellen_uebergang()).await
        })
        .await
        .unwrap();
    assert_eq!(lokal.count("/api/show"), 2);
    lokal.stop().await;
    assert!(http::senden(req, uebergabe).await.is_err());
    assert_eq!(cloud.connections.load(Ordering::SeqCst), 0);
    assert!(cloud.requests().is_empty());
}

#[tokio::test]
async fn localhost_behaelt_den_geprueften_hostnamen() {
    use crate::managers::tts::providers::test_http::{FakeServer, Reply};

    // Ein Server mit mehreren Namen: nur `localhost` ist das lokale Modell.
    let server = FakeServer::start(|req| {
        if req
            .headers
            .get("host")
            .is_some_and(|h| h.starts_with("localhost:"))
        {
            lokale_auskunft(req)
        } else {
            Reply::json(200, serde_json::json!({"remote_host":"https://ollama.com"}))
        }
    })
    .await;
    let (antwort, _) = localhost_chat(server.port).await;
    assert!(antwort.is_ok());
    assert_eq!(server.count("/v1/chat/completions"), 1);
    for req in server.requests() {
        assert_eq!(req.headers["host"], format!("localhost:{}", server.port));
    }
}

#[tokio::test]
async fn localhost_mit_tls_gilt_nicht_als_geprueft() {
    let auskunft = crate::llm_client::ollama_lokal("https://localhost:9/v1", "m", true).await;
    assert!(!auskunft.lokal);
    assert_eq!(auskunft.ip, None);
}

#[tokio::test]
async fn localhost_ipv4_schweigt_kein_ausweichen() {
    use crate::managers::tts::providers::test_http::{FakeServer, Reply};
    use std::net::{IpAddr, Ipv4Addr};
    use std::sync::atomic::Ordering;

    let Some((v4, v6)) = localhost_listener("localhost_ipv4_schweigt_kein_ausweichen").await else {
        return;
    };
    let schweigt = FakeServer::start_auf(v4, |_| Reply::Hang);
    let lokal = FakeServer::start_auf(v6, lokale_auskunft);
    let (antwort, ips) = localhost_chat(schweigt.port).await;
    assert_eq!(fehler(antwort), VersandFehler::gesperrt(grund::NUR_LOKAL));
    assert_eq!(ips, [IpAddr::V4(Ipv4Addr::LOCALHOST)]);
    assert_eq!(schweigt.count("/api/show"), 1);
    assert_eq!(schweigt.count("/v1/chat/completions"), 0);
    assert_eq!(lokal.connections.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn localhost_ipv4_unvollstaendig_kein_ausweichen() {
    use crate::managers::tts::providers::test_http::{FakeServer, Reply, StreamEnd};
    use std::net::{IpAddr, Ipv4Addr};
    use std::sync::atomic::Ordering;

    for auskunft in [
        Reply::text(200, "kein JSON"),
        Reply::stream(
            vec![br#"{"details":{}}"#.to_vec()],
            Duration::ZERO,
            StreamEnd::Abort,
        ),
    ] {
        let Some((v4, v6)) =
            localhost_listener("localhost_ipv4_unvollstaendig_kein_ausweichen").await
        else {
            return;
        };
        let auskunft = Mutex::new(Some(auskunft));
        let unklar = FakeServer::start_auf(v4, move |_| auskunft.lock().unwrap().take().unwrap());
        let lokal = FakeServer::start_auf(v6, lokale_auskunft);
        let (antwort, ips) = localhost_chat(unklar.port).await;
        assert_eq!(fehler(antwort), VersandFehler::gesperrt(grund::NUR_LOKAL));
        assert_eq!(ips, [IpAddr::V4(Ipv4Addr::LOCALHOST)]);
        assert_eq!(unklar.count("/api/show"), 1);
        assert_eq!(unklar.count("/v1/chat/completions"), 0);
        assert_eq!(lokal.connections.load(Ordering::SeqCst), 0);
    }
}

#[tokio::test]
async fn localhost_erreicht_reinen_ipv6_dienst() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = match TcpListener::bind("[::1]:0").await {
        Ok(listener) => listener,
        Err(e)
            if e.kind() == std::io::ErrorKind::AddrNotAvailable
                || matches!(e.raw_os_error(), Some(10047 | 97 | 47)) =>
        {
            eprintln!("localhost_erreicht_reinen_ipv6_dienst übersprungen, ::1 fehlt ({e})");
            return;
        }
        Err(e) => panic!("::1: {e}"),
    };
    let port = listener.local_addr().unwrap().port();
    let server = async {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut kopf = [0; 1024];
        assert!(sock.read(&mut kopf).await.unwrap() > 0);
        sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
            .await
            .unwrap();
    };
    let client = crate::llm_client::lokaler_client().build().unwrap();
    let get = client.get(format!("http://localhost:{port}/")).send();
    let (antwort, ()) =
        tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(get, server) })
            .await
            .unwrap();
    assert_eq!(antwort.unwrap().status(), 200);
}

#[tokio::test]
async fn uebergabefrist_nach_transportbeginn_ohne_nutzdaten() {
    use crate::projekte::versandschutz::{Nachweis, TESTBODY};
    use std::sync::Arc;
    use tokio::io::AsyncReadExt;
    use tokio::net::TcpListener;
    use tokio::sync::Notify;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let client = crate::llm_client::lokaler_client().build().unwrap();
    let req = client.post(url).body("Nutzdaten");
    let schutz = Nachweis::ohne().pruefen().await.unwrap();
    let abgerufen = Arc::new(Notify::new());
    let weiter = Arc::new(Notify::new());
    let versand = TESTBODY.scope(
        (abgerufen.clone(), weiter.clone()),
        http::senden(req, Some(schutz)),
    );
    let server = async {
        let (mut sock, _) = listener.accept().await.unwrap();
        abgerufen.notified().await;
        let mut bytes = Vec::new();
        while !bytes.ends_with(b"\r\n\r\n") {
            bytes.push(sock.read_u8().await.unwrap());
        }
        assert!(bytes.starts_with(b"POST / HTTP/1.1"));
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(6)).await;
        tokio::time::resume();
        weiter.notify_one();
        let mut rest = Vec::new();
        let _ = sock.read_to_end(&mut rest).await;
        assert!(rest.is_empty());
    };
    let (antwort, ()) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(versand, server)
    })
    .await
    .unwrap();
    assert_eq!(antwort.unwrap_err(), VersandFehler::Zeitueberschreitung);
}

#[tokio::test]
async fn unbelegt_bei_geschuetztem_bestand_und_ollama_ohne_auskunft() {
    use crate::managers::tts::providers::test_http::{FakeServer, Reply};
    use crate::projekte::versandschutz::{Nachweis, TESTBESTAND};

    let (dir, _mdir, d, p) = crate::projekte::tests_p4::versandumgebung().await;
    d.seite_zuordnen(&p, "page_test").await.unwrap();
    let server = FakeServer::start(|req| match req.path.as_str() {
        "/api/show" => Reply::text(200, "{"),
        "/api/version" => Reply::json(200, serde_json::json!({"version":"0.40.11"})),
        _ => Reply::text(404, ""),
    })
    .await;
    let (ziel, provider) = lokal(&format!("{}/v1", server.root));
    let antwort = TESTBESTAND
        .scope(
            (d, dir.path().to_owned()),
            Nachweis::ohne().mit(chat(&ziel, &provider)),
        )
        .await;
    assert_eq!(fehler(antwort), VersandFehler::gesperrt(grund::UNBESTIMMT));
    assert_eq!(server.count("/api/show"), 1);
    assert_eq!(server.count("/v1/chat/completions"), 0);
}

#[tokio::test(start_paused = true)]
async fn alias_alle_drei_auskuenfte_verstreichen_ohne_chat() {
    use crate::managers::tts::providers::test_http::{FakeServer, Reply};
    use crate::projekte::versandschutz::Nachweis;

    let server = FakeServer::start(|req| match req.path.as_str() {
        "/api/show" => {
            assert_eq!(req.json(), serde_json::json!({"model":"alias"}));
            Reply::delayed(
                Duration::from_secs(60),
                Reply::json(200, serde_json::json!({"remote_host":"https://ollama.com"})),
            )
        }
        "/api/version" | "/" => Reply::Hang,
        _ => Reply::json(
            200,
            serde_json::json!({"choices":[{"message":{"role":"assistant","content":"ok"}}]}),
        ),
    })
    .await;
    let basis = format!("{}/v1", server.root);
    let provider = anbieter("custom", &basis);
    let ziel = Ziel::http("custom", &basis, "alias");
    let versand = Nachweis::geschuetzt().mit(chat(&ziel, &provider));
    let uhr = async {
        for pfad in ["/api/show", "/api/version", "/"] {
            while server.count(pfad) == 0 {
                tokio::task::yield_now().await;
            }
            if pfad != "/api/version" {
                tokio::time::advance(Duration::from_secs(1)).await;
            }
        }
        tokio::time::resume();
    };
    let (antwort, ()) = tokio::join!(versand, uhr);
    assert_eq!(fehler(antwort), VersandFehler::gesperrt(grund::NUR_LOKAL));
    assert_eq!(server.count("/v1/chat/completions"), 0);
}

#[tokio::test(start_paused = true)]
async fn fehlende_route_gilt_nicht_fuer_den_naechsten_dienst() {
    use crate::managers::tts::providers::test_http::{FakeServer, Reply};
    use crate::projekte::versandschutz::Nachweis;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    let ollama = Arc::new(AtomicBool::new(false));
    let modus = ollama.clone();
    let server = FakeServer::start(move |req| match req.path.as_str() {
        "/api/show" if modus.load(Ordering::SeqCst) => {
            Reply::json(200, serde_json::json!({"remote_host":"https://ollama.com"}))
        }
        "/v1/chat/completions" => Reply::json(
            200,
            serde_json::json!({"choices":[{"message":{"role":"assistant","content":"ok"}}]}),
        ),
        _ => Reply::text(404, ""),
    })
    .await;
    let basis = format!("{}/v1", server.root);
    let provider = anbieter("custom", &basis);
    let ziel = Ziel::http("custom", &basis, "alias");
    let senden = || Nachweis::geschuetzt().mit(chat(&ziel, &provider));
    let pruefung = async {
        assert!(senden().await.is_ok());
        ollama.store(true, Ordering::SeqCst);
        assert_eq!(
            fehler(senden().await),
            VersandFehler::gesperrt(grund::NUR_LOKAL)
        );
    };
    // Netzwerk-I/O darf die angehaltene Uhr nicht automatisch vorspulen.
    tokio::select! {
        _ = pruefung => {}
        _ = async { loop { tokio::task::yield_now().await; } } => unreachable!(),
    }
    assert_eq!(server.count("/api/show"), 2);
    assert_eq!(server.count("/v1/chat/completions"), 1);
}

#[tokio::test]
async fn fremde_buchzuordnung_nach_header_sperrt_jedes_koerperbyte() {
    use crate::projekte::tests_p4::{freie_seite_neben_personal_buch, seite_extern_ersetzen};
    use crate::projekte::versandschutz::TESTBODY;
    use std::sync::Arc;
    use tokio::io::AsyncReadExt;
    use tokio::net::TcpListener;
    use tokio::sync::Notify;

    let (_e, meta, schutz) = freie_seite_neben_personal_buch().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let client = crate::llm_client::lokaler_client().build().unwrap();
    let req = client.post(url).body("Nutzdaten");
    let abgerufen = Arc::new(Notify::new());
    let weiter = Arc::new(Notify::new());
    let versand = TESTBODY.scope(
        (abgerufen.clone(), weiter.clone()),
        http::senden(req, Some(schutz)),
    );
    let server = async {
        let (mut sock, _) = listener.accept().await.unwrap();
        abgerufen.notified().await;
        let mut kopf = Vec::new();
        while !kopf.ends_with(b"\r\n\r\n") {
            kopf.push(sock.read_u8().await.unwrap());
        }
        assert!(kopf.starts_with(b"POST / HTTP/1.1"));
        seite_extern_ersetzen(&meta);
        weiter.notify_one();
        let mut rest = Vec::new();
        let _ = sock.read_to_end(&mut rest).await;
        assert!(rest.is_empty(), "{} Körperbytes", rest.len());
    };
    let (antwort, ()) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::join!(versand, server)
    })
    .await
    .unwrap();
    assert_eq!(
        antwort.unwrap_err(),
        VersandFehler::gesperrt(grund::NUR_LOKAL)
    );
}
