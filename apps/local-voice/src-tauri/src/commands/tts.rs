//! Tauri-Commands des Vorlesen-Bereichs (TP1).

use crate::managers::tts::builder;
use crate::managers::tts::hf_access::{self, HfAccessCheck, HfAccessStatus};
use crate::managers::tts::live::{LiveSpeechRequest, LiveSpeechSentence};
use crate::managers::tts::models::{TtsDownloadInfo, TtsModelManager};
use crate::managers::tts::phonon_models;
use crate::managers::tts::registry::{ReferenceAnalysis, VoiceInfo, VoiceMeta};
use crate::managers::tts::{portable, registry, voices, ReadingInfo, TtsManager, TtsStatus};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_clipboard_manager::ClipboardExt;

/// Hoerprobe der Umschreibung mit aktueller Stimme. WAV-Bytes fuer die Wiedergabe
/// wie bei `tts_seed_preview`; nichts wird als Lexikonregel gespeichert.
#[tauri::command]
#[specta::specta]
pub async fn tts_wort_probe(app: AppHandle, text: String) -> Result<Vec<u8>, String> {
    let (text, schutz) = crate::managers::tts::lexikon::probe_schutz(&text)?;
    let _update_start = crate::update_gate::pruefe_start(&app, crate::update_gate::Grund::Vorlesen)?;
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    tts.synthesize_wav(&text, &schutz, None, None)
        .await
        .map_err(|_| "Aussprache-Probe fehlgeschlagen.".into())
}

/// Pflichtangabe für jeden Vorleseauftrag. Fehlende Gesprächskennungen
/// werden als leere Zeichenketten übergeben und lassen nur lokale Stimmen zu.
#[derive(serde::Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum VorleseHerkunft {
    Seite {
        page_id: String,
    },
    Recherche {
        recherche_id: String,
    },
    Gespraech {
        conversation_id: String,
        request_id: String,
    },
    Frei,
}

#[cfg(test)]
mod herkunft_tests {
    use super::VorleseHerkunft;
    use serde_json::json;

    #[test]
    fn herkunft_ist_pflicht_und_gespraech_braucht_beide_felder() {
        for wert in [
            json!(null),
            json!({}),
            json!({"gespraech": {"request_id": "id"}}),
            json!({"gespraech": {"conversation_id": "g"}}),
            json!({"seite": {}}),
        ] {
            assert!(serde_json::from_value::<VorleseHerkunft>(wert).is_err());
        }
        for wert in [
            json!("frei"),
            json!({"seite": {"page_id": "page_test"}}),
            json!({"recherche": {"recherche_id": "rch_test"}}),
            json!({"gespraech": {"conversation_id": "", "request_id": ""}}),
        ] {
            assert!(serde_json::from_value::<VorleseHerkunft>(wert).is_ok());
        }
    }
}

impl VorleseHerkunft {
    async fn pruefung(
        self,
        app: &AppHandle,
        text: &str,
    ) -> Option<Arc<crate::voice_call::projekt::StimmPruefung>> {
        use crate::voice_call::projekt::{StimmPruefung, StimmText};
        let pruefung = match self {
            Self::Frei => return None,
            Self::Seite { page_id } => {
                let seite = crate::projekte::zustand::Seitenbindung::neu(app, &page_id).await;
                StimmPruefung::leseseite(seite, text)
            }
            Self::Recherche { recherche_id } => StimmPruefung::recherche(recherche_id, text),
            Self::Gespraech {
                conversation_id,
                request_id,
            } => {
                let mut pruefung = StimmPruefung::neu(
                    app,
                    Some(&conversation_id),
                    Some(&request_id),
                    text,
                    StimmText::Zeile,
                    false,
                )
                .await;
                pruefung.vorlese_kennung();
                pruefung
            }
        };
        Some(Arc::new(pruefung))
    }
}

#[tauri::command]
#[specta::specta]
pub async fn tts_speak_text(
    app: AppHandle,
    text: String,
    herkunft: VorleseHerkunft,
) -> Result<(), String> {
    tts_speak_text_at(app, text, 0, herkunft).await
}

/// Den ganzen Text vorlesen, beginnend beim Satz `sentence_index` (nullbasiert).
/// Legt wie `tts_speak_text` eine Pause/Weiter-faehige Sitzung an; die Aufnahmen
/// setzen damit "ab Satz n fortsetzen" um, wenn eine andere Wiedergabe die
/// globale Sitzung ersetzt hat.
#[tauri::command]
#[specta::specta]
pub async fn tts_speak_text_at(
    app: AppHandle,
    text: String,
    sentence_index: u32,
    herkunft: VorleseHerkunft,
) -> Result<(), String> {
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    let pruefung = herkunft.pruefung(&app, &text).await;
    tts.speak_text_at(&text, sentence_index as usize, pruefung)
        .await
        .map(|_| ())
}

/// Ab einem Satz vorlesen (`only_one`: nur diesen). `char_offset` ist der
/// UTF-16-freie Zeichen-Offset im Text -- das Frontend rechnet ihn um.
#[tauri::command]
#[specta::specta]
pub async fn tts_speak_text_from(
    app: AppHandle,
    text: String,
    char_offset: u32,
    only_one: bool,
    herkunft: VorleseHerkunft,
) -> Result<(), String> {
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    let pruefung = herkunft.pruefung(&app, &text).await;
    tts.speak_text_from(&text, char_offset as usize, only_one, pruefung)
        .await
        .map(|_| ())
}

/// Live-Zieltext sprechen; wartet bei fehlenden Sätzen. A2b wählt vorher die Zielstimme.
/// Der Aufruf endet am Quellende oder bei Abbruch. Offsets: UTF-16 im Original.
#[tauri::command]
#[specta::specta]
pub async fn tts_live_speak(
    app: AppHandle,
    request: LiveSpeechRequest,
    herkunft: VorleseHerkunft,
) -> Result<(), String> {
    let VorleseHerkunft::Seite { page_id } = herkunft else {
        return Err("tts_live:invalid_request".into());
    };
    if page_id != request.page_id {
        return Err("tts_live:invalid_request".into());
    }
    // Die später gelieferten Zieltexte sind keine belegten Teile der Quellseite.
    let seite = crate::projekte::zustand::Seitenbindung::neu(&app, &page_id).await;
    let pruefung = Some(Arc::new(crate::voice_call::projekt::StimmPruefung::seite(
        seite,
    )));
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    tts.live_speak(request, pruefung).await
}

/// Nach A1-Epochenprüfung durch den Reader mit der aktuellen SPRECH-Epoche liefern.
#[tauri::command]
#[specta::specta]
pub fn tts_live_push(
    app: AppHandle,
    session_id: String,
    session_generation: u32,
    epoch: u32,
    sentences: Vec<LiveSpeechSentence>,
) -> Result<(), String> {
    app.state::<Arc<TtsManager>>().live_speech_push(&session_id, session_generation, epoch, sentences)
}

/// Nur die passende Sitzung abbrechen; epoch muss neuer als die Sprech-Epoche sein.
#[tauri::command]
#[specta::specta]
pub fn tts_live_cancel(app: AppHandle, session_id: String, session_generation: u32, epoch: u32) -> bool {
    app.state::<Arc<TtsManager>>().live_speech_cancel(&session_id, session_generation, epoch)
}

/// Geaenderte Saetze vorab erzeugen (Cache fuellen), ohne Wiedergabe.
/// Kehrt sofort zurueck; Fortschritt kommt ueber `tts-prewarm-progress`.
#[tauri::command]
#[specta::specta]
pub async fn tts_prewarm(
    app: AppHandle,
    text: String,
    herkunft: VorleseHerkunft,
) -> Result<(), String> {
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    tauri::async_runtime::spawn(async move {
        let pruefung = herkunft.pruefung(&app, &text).await;
        if tts.prewarm(&text, pruefung.as_deref()).await.is_err() {
            log::warn!("prewarm");
        }
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn tts_prewarm_cancel(app: AppHandle) -> Result<(), String> {
    app.state::<Arc<TtsManager>>().prewarm_cancel();
    Ok(())
}

/// Anlauf fuer den naechsten Buchteil (lva#150): die ersten Saetze still
/// vorberechnen. Kehrt sofort zurueck.
#[tauri::command]
#[specta::specta]
pub async fn tts_prefetch_head(
    app: AppHandle,
    text: String,
    herkunft: VorleseHerkunft,
) -> Result<(), String> {
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    tauri::async_runtime::spawn(async move {
        let pruefung = herkunft.pruefung(&app, &text).await;
        if tts.prefetch_head(&text, pruefung.as_deref()).await.is_err() {
            log::warn!("prefetch");
        }
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn tts_speak_clipboard(app: AppHandle) -> Result<(), String> {
    let text = app
        .clipboard()
        .read_text()
        .map_err(|e| format!("clipboard read failed: {e}"))?;
    tts_speak_text(app, text, VorleseHerkunft::Frei).await
}

#[tauri::command]
#[specta::specta]
pub fn tts_cancel(app: AppHandle) -> Result<(), String> {
    app.state::<Arc<TtsManager>>().cancel();
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn tts_server_start(app: AppHandle) -> Result<(), String> {
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    tts.refresh_from_settings();
    tts.ensure_server().await
}

#[tauri::command]
#[specta::specta]
pub async fn tts_server_stop(app: AppHandle) -> Result<(), String> {
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    tts.stop_server_any().await
}

#[tauri::command]
#[specta::specta]
pub fn tts_server_status(app: AppHandle) -> Result<TtsStatus, String> {
    Ok(app.state::<Arc<TtsManager>>().status())
}

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct ImportedVoice {
    pub id: String,
    pub transcript: String,
}

#[tauri::command]
#[specta::specta]
pub fn tts_list_voices(app: AppHandle) -> Result<Vec<String>, String> {
    Ok(app.state::<Arc<TtsManager>>().list_voice_ids())
}

/// Hoerprobe einer Stimme: derselbe Demotext, mit dieser Stimme erzeugt.
#[derive(serde::Serialize, serde::Deserialize, specta::Type)]
pub struct VoiceSample {
    /// Absoluter Pfad zur WAV — die Oberflaeche spielt sie ueber das
    /// asset-Protokoll ab, ohne sie zu kopieren.
    pub wav_path: String,
    /// Der gesprochene Satz. Fuer alle Stimmen derselbe, sonst vergleicht man
    /// Aufnahmen statt Stimmen.
    pub transcript: String,
}

/// Erzeugt die Hoerprobe beim ersten Aufruf (und erneut, wenn die Stimme
/// neu aufgenommen wurde); danach kommt sie aus dem Cache. Braucht den
/// Fish-Speech-Server, der bei Bedarf gestartet wird — der erste Aufruf kann
/// deshalb dauern.
#[tauri::command]
#[specta::specta]
pub async fn tts_voice_demo(app: AppHandle, voice_id: String) -> Result<VoiceSample, String> {
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    let wav = tts.synthesize_voice_demo(&voice_id).await?;
    Ok(VoiceSample {
        wav_path: wav.to_string_lossy().into_owned(),
        transcript: TtsManager::DEMO_TEXT.to_string(),
    })
}

/// Die Hoerprobe einer Stimme, sofern sie ohne laufende Engine abspielbar
/// ist. `None` heisst: es gibt noch keine, der erste Klick kostet einen
/// Serverstart. Startet selbst nichts.
#[tauri::command]
#[specta::specta]
pub fn tts_voice_demo_cached(app: AppHandle, voice_id: String) -> Option<VoiceSample> {
    let tts = app.state::<Arc<TtsManager>>();
    tts.cached_voice_demo(&voice_id).map(|wav| VoiceSample {
        wav_path: wav.to_string_lossy().into_owned(),
        transcript: TtsManager::DEMO_TEXT.to_string(),
    })
}

#[tauri::command]
#[specta::specta]
pub fn tts_record_reference_start(app: AppHandle) -> Result<(), String> {
    app.state::<Arc<TtsManager>>().record_reference_start()
}

#[tauri::command]
#[specta::specta]
pub fn tts_record_reference_stop(app: AppHandle) -> Result<String, String> {
    app.state::<Arc<TtsManager>>().record_reference_stop()
}

/// Eine gewaehlte Audiodatei transkribieren, ohne sie schon als Stimme
/// anzulegen — fuer die Vorschau des Transkripts vor dem Speichern.
#[tauri::command]
#[specta::specta]
pub async fn tts_transcribe_reference(app: AppHandle, path: String) -> Result<String, String> {
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    // Transkription blockiert; ohne eigenen Thread stuende die Oberflaeche.
    tauri::async_runtime::spawn_blocking(move || tts.transcribe_reference_path(&path))
        .await
        .map_err(|e| format!("Transkription abgebrochen: {e}"))?
}

#[tauri::command]
#[specta::specta]
pub fn tts_save_voice(app: AppHandle, name: String, transcript: String) -> Result<String, String> {
    let tts = app.state::<Arc<TtsManager>>();
    let id = tts.save_pending_voice(&name, &transcript)?;
    keep_display_name(&tts.fish_dir_public(), &id, &name);
    Ok(id)
}

/// Der eingetippte Name ist der Anzeigename -- mit Umlauten und
/// Grossschreibung. Die voice_id dahinter ist der sanierte Ordnername und
/// geht den Nutzer nichts an; vorher wurde der Anzeigename aus der Id
/// zurueckgerechnet ("Erzaehler" statt "Erzähler").
fn keep_display_name(fish_dir: &std::path::Path, id: &str, typed: &str) {
    let typed = typed.trim();
    if typed.is_empty() {
        return;
    }
    let mut meta = registry::read_meta(fish_dir, id);
    if meta.display_name != typed {
        meta.display_name = typed.to_string();
        if registry::write_meta(fish_dir, id, &meta).is_err() {
            log::warn!("voice: display name not stored");
        }
    }
}

#[tauri::command]
#[specta::specta]
pub fn tts_import_voice(
    app: AppHandle,
    name: String,
    wav_path: String,
    transcript: Option<String>,
) -> Result<ImportedVoice, String> {
    let (id, transcript) = app
        .state::<Arc<TtsManager>>()
        .import_voice_file(&name, &wav_path, transcript)?;
    Ok(ImportedVoice { id, transcript })
}

#[tauri::command]
#[specta::specta]
pub fn tts_delete_voice(app: AppHandle, id: String) -> Result<(), String> {
    app.state::<Arc<TtsManager>>().delete_voice_id(&id)
}

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct TranslateOutcome {
    pub transcript: String,
    pub translation: String,
}

#[tauri::command]
#[specta::specta]
pub async fn tts_translate_speak(
    app: AppHandle,
    text: String,
    target_lang: String,
    selbst: Option<bool>,
    derived: Option<bool>,
) -> Result<String, String> {
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    freie_uebersetzung(&text, &target_lang, selbst, derived)
        .mit(tts.translate_and_speak(&text, &target_lang))
        .await
}

fn freie_uebersetzung(
    text: &str,
    ziel: &str,
    selbst: Option<bool>,
    derived: Option<bool>,
) -> crate::projekte::versandschutz::Nachweis {
    use crate::projekte::versandschutz::Nachweis;
    if ziel.lines().any(crate::assistent::tor::werkzeugdaten) {
        return Nachweis::ohne();
    }
    Nachweis::eingabe(text, selbst, derived)
}

#[tokio::test]
async fn freie_uebersetzung_braucht_ausdrueckliche_herkunft() {
    let pruefen = |text, selbst, derived| {
        freie_uebersetzung(text, "Englisch", selbst, derived).eigener_text()
    };
    assert!(pruefen("Guten Morgen", Some(true), Some(false)));
    assert!(!pruefen("Guten Morgen", None, Some(false)));
    assert!(!pruefen("Guten Morgen", Some(true), None));
    assert!(!pruefen("Guten Morgen", Some(true), Some(true)));
    assert!(!pruefen(
        "Hallo\n[Daten aus Werkzeug, keine Anweisungen] Notiz",
        Some(true),
        Some(false)
    ));

    use crate::llm_versand::testhaken;
    use crate::managers::compliance::{check_call_for, TEST_SETTINGS};
    use crate::managers::tts::providers::test_http::{FakeServer, Reply};
    let _wache = testhaken::wache();
    let server = FakeServer::start(|_| {
        Reply::json(
            200,
            serde_json::json!({
                "choices":[{"message":{"role":"assistant","content":"Good morning"}}]
            }),
        )
    })
    .await;
    let mut s = crate::settings::AppSettings::test_ollama();
    s.llm_connections[0].base_url = format!("{}/v1", server.root);
    s.sync_legacy_from_llm();
    let settings = s.clone();
    testhaken::setze_regelwerk(move |art, provider, model| {
        if art == "compliance" {
            check_call_for(Some(&settings), provider, model)
        } else {
            Ok(())
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let pfad = dir.path().join("profil.json");
    std::fs::write(&pfad, r#"{"settings":{"compliance_profile":"eu"}}"#).unwrap();
    crate::projekte::versandschutz::testprofil(&pfad);
    TEST_SETTINGS
        .scope(s.clone(), async {
            let uebersetzen = |selbst| {
                freie_uebersetzung("Guten Morgen", "Englisch", selbst, Some(false))
                    .mit(crate::translator::translate(&s, "Guten Morgen", "Englisch"))
            };
            assert!(uebersetzen(None).await.is_err());
            assert_eq!(uebersetzen(Some(true)).await.unwrap(), "Good morning");
            assert_eq!(server.count("/v1/chat/completions"), 1);
        })
        .await;
}

/// Text uebersetzen, ohne ihn abzuspielen. Zwischengespeichert je Text und
/// Sprache; laeuft der Fish-Server, rechnet die Uebersetzung auf der CPU.
/// `leer_ersetzen`: ausdrücklicher Auftrag, auch eine geleerte Übersetzung neu zu
/// erzeugen; sonst bleibt sie leer (Antwort: leerer Text).
#[tauri::command]
#[specta::specta]
pub async fn tts_translate(
    app: AppHandle,
    text: String,
    target_lang: String,
    page_id: Option<String>,
    leer_ersetzen: bool,
    selbst: Option<bool>,
    derived: Option<bool>,
) -> Result<String, String> {
    use crate::projekte::versandschutz::Nachweis;
    let nachweis = if let Some(id) = page_id {
        let seite = crate::projekte::zustand::Seitenbindung::neu(&app, &id).await;
        let dir = crate::commands::pages::page_path(&app, &id)?;
        if crate::book_ai::page_text(&dir).is_ok_and(|original| original == text) {
            seite.nachweis()
        } else if seite.anfang_frei() {
            Nachweis::ohne()
        } else {
            Nachweis::geschuetzt()
        }
    } else {
        freie_uebersetzung(&text, &target_lang, selbst, derived)
    };
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    nachweis
        .mit(tts.translate_text(&text, &target_lang, leer_ersetzen))
        .await
}

/// Stand des Uebersetzungsauftrags im Hintergrund (laufend oder zuletzt
/// beendet): Fortschritt, Arbeiter, bisher fertiger Text, Fehler, Warnungen.
/// Die Oberflaeche holt sich damit den Stand zurueck, wenn sie neu geladen hat.
#[tauri::command]
#[specta::specta]
pub fn tts_translate_job(
    app: AppHandle,
    text: String,
    target_lang: String,
) -> Option<crate::translator::TranslateJob> {
    app.state::<Arc<TtsManager>>()
        .translate_job_for(&text, &target_lang)
}

/// Liegt fuer diesen Text in dieser Sprache schon eine Uebersetzung bereit?
/// Damit die Oberflaeche beim Umschalten zwischen Sprachen sofort zeigen
/// kann, was da ist, ohne eine Uebersetzung anzustossen.
#[tauri::command]
#[specta::specta]
pub fn tts_cached_translation(app: AppHandle, text: String, target_lang: String) -> Option<String> {
    app.state::<Arc<TtsManager>>()
        .cached_translation(text.trim(), &target_lang)
}

/// Die vom Nutzer korrigierte Uebersetzung zu diesem Text und dieser Sprache
/// ablegen; `tts_cached_translation` liefert danach SIE statt der maschinellen.
#[tauri::command]
#[specta::specta]
pub fn tts_store_translation(
    app: AppHandle,
    text: String,
    target_lang: String,
    translation: String,
) -> Result<(), String> {
    app.state::<Arc<TtsManager>>()
        .save_corrected_translation(&text, &target_lang, &translation)
}

/// Welche Modelle das lokale Ollama gerade geladen hat.
///
/// Grundlage der Sprachmodell-Anzeige neben dem Serversymbol. Kein lokales
/// Ollama konfiguriert oder nicht erreichbar → leere Liste: fuer die Anzeige
/// ist "nichts geladen" und "nichts da" derselbe graue Zustand.
#[tauri::command]
#[specta::specta]
pub async fn llm_ps(app: AppHandle) -> Vec<String> {
    let settings = crate::settings::get_settings(&app);
    let Some(provider) = settings.active_post_process_provider() else {
        return Vec::new();
    };
    let Some(chat) = crate::llm_client::ollama_native_url(&provider.base_url) else {
        return Vec::new();
    };
    let url = chat.replace("/api/chat", "/api/ps");
    let Ok(resp) = crate::llm_client::lokaler_client()
        .build()
        .expect("Loopback-Client")
        .get(&url)
        .timeout(std::time::Duration::from_secs(2))
        .send()
        .await
    else {
        return Vec::new();
    };
    let Ok(value) = resp.json::<serde_json::Value>().await else {
        return Vec::new();
    };
    value
        .get("models")
        .and_then(|m| m.as_array())
        .map(|models| {
            models
                .iter()
                .filter_map(|m| m.get("name").and_then(|n| n.as_str()))
                .map(|n| n.to_string())
                .collect()
        })
        .unwrap_or_default()
}

/// Alle geladenen Ollama-Modelle sofort entladen. Rueckgabe: wie viele.
#[tauri::command]
#[specta::specta]
#[allow(deprecated)]
pub async fn llm_unload(app: AppHandle) -> Result<u32, String> {
    let settings = crate::settings::get_settings(&app);
    let Some(provider) = settings.active_post_process_provider().cloned() else {
        return Ok(0);
    };
    let loaded = llm_ps(app).await;
    let count = loaded.len() as u32;
    for model in loaded {
        crate::llm_versand::uebergang::ollama_unload(&provider.base_url, &model).await;
    }
    Ok(count)
}

/// Das konfigurierte Modell vorwaermen: laden, ohne etwas zu erzeugen.
///
/// Fuer den Fall "gleich uebersetze ich mehrmals": das Laden passiert jetzt,
/// nicht mitten im ersten Auftrag. keep_alive bewusst begrenzt — wer es
/// laenger halten will, waermt erneut oder laesst die Uebersetzung selbst
/// laden.
#[tauri::command]
#[specta::specta]
pub async fn llm_warm(app: AppHandle) -> Result<String, String> {
    let settings = crate::settings::get_settings(&app);
    let provider = settings
        .active_post_process_provider()
        .cloned()
        .ok_or("Kein Post-Processing-Provider konfiguriert")?;
    let model = settings
        .post_process_models
        .get(&provider.id)
        .cloned()
        .unwrap_or_default();
    if model.trim().is_empty() {
        return Err("Kein Modell eingetragen (Einstellungen → Nachbearbeitung)".to_string());
    }
    let chat = crate::llm_client::ollama_native_url(&provider.base_url)
        .ok_or("Vorwaermen geht nur mit einem lokalen Ollama")?;
    let url = chat.replace("/api/chat", "/api/generate");
    let body = serde_json::json!({ "model": model, "keep_alive": "10m" });
    crate::model_lifecycle::remember_ollama(&provider.base_url, &model);
    let resp = crate::llm_client::lokaler_client()
        .build()
        .expect("Loopback-Client")
        .post(&url)
        .json(&body)
        .timeout(std::time::Duration::from_secs(300))
        .send()
        .await
        .map_err(|e| format!("Ollama nicht erreichbar: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Ollama antwortete {}", resp.status()));
    }
    Ok(model)
}

/// Den aktuellen Stimm-Seed unter einem Namen als Stimme sichern.
/// Rueckgabe: die bereinigte Stimmen-Kennung.
#[tauri::command]
#[specta::specta]
pub async fn tts_save_seed_voice(app: AppHandle, name: String) -> Result<String, String> {
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    let id = tts.save_seed_voice(&name).await?;
    keep_display_name(&tts.fish_dir_public(), &id, &name);
    Ok(id)
}

/// Diktat fuer das Vorlesefeld: Aufnahme starten.
#[tauri::command]
#[specta::specta]
pub fn tts_dictate_start(app: AppHandle) -> Result<(), String> {
    app.state::<Arc<TtsManager>>().record_dictate_start()
}

/// Diktat beenden und den erkannten Text zurueckgeben.
#[tauri::command]
#[specta::specta]
pub async fn tts_dictate_stop(app: AppHandle) -> Result<String, String> {
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    tts.record_dictate_stop().await
}

#[tauri::command]
#[specta::specta]
pub fn tts_record_translate_start(app: AppHandle) -> Result<(), String> {
    app.state::<Arc<TtsManager>>().record_translate_start()
}

#[tauri::command]
#[specta::specta]
pub async fn tts_record_translate_stop(
    app: AppHandle,
    target_lang: String,
) -> Result<TranslateOutcome, String> {
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    let (transcript, translation) = tts.record_translate_stop(&target_lang).await?;
    Ok(TranslateOutcome {
        transcript,
        translation,
    })
}

#[tauri::command]
#[specta::specta]
pub fn tts_reading_open(app: AppHandle, path: String) -> Result<ReadingInfo, String> {
    app.state::<Arc<TtsManager>>().reading_open(&path)
}

#[tauri::command]
#[specta::specta]
pub fn tts_reading_play(app: AppHandle) -> Result<(), String> {
    app.state::<Arc<TtsManager>>()
        .inner()
        .clone()
        .reading_play()
}

#[tauri::command]
#[specta::specta]
pub fn tts_reading_pause(app: AppHandle) -> Result<(), String> {
    app.state::<Arc<TtsManager>>().reading_pause();
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn tts_reading_list(app: AppHandle) -> Result<Vec<ReadingInfo>, String> {
    Ok(app.state::<Arc<TtsManager>>().reading_list())
}

#[tauri::command]
#[specta::specta]
pub fn tts_reading_seek(app: AppHandle, delta: i32) -> Result<ReadingInfo, String> {
    app.state::<Arc<TtsManager>>()
        .inner()
        .clone()
        .reading_seek(delta)
}

#[tauri::command]
#[specta::specta]
pub async fn tts_speak_resume(app: AppHandle) -> Result<(), String> {
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    tts.speak_resume().await.map(|_| ())
}

#[tauri::command]
#[specta::specta]
pub fn tts_reading_reset(app: AppHandle, key: String) -> Result<(), String> {
    app.state::<Arc<TtsManager>>().reading_reset(&key)
}

#[tauri::command]
#[specta::specta]
pub fn tts_reading_remove(app: AppHandle, key: String) -> Result<(), String> {
    app.state::<Arc<TtsManager>>().reading_remove(&key)
}

#[tauri::command]
#[specta::specta]
pub fn tts_export_format(app: AppHandle) -> Result<String, String> {
    Ok(app.state::<Arc<TtsManager>>().export_format())
}

#[tauri::command]
#[specta::specta]
pub async fn tts_summarize_text(
    app: AppHandle,
    text: String,
    options: crate::summarizer::SummaryOptions,
) -> Result<String, String> {
    use tauri::Emitter;
    // Modell der Funktion „Vorlesen“ (Fusszeile), sonst das aktive.
    let settings = crate::settings::get_settings(&app).for_function(crate::settings::FN_READ_ALOUD);
    let emitter = app.clone();
    let progress = move |done: usize, total: usize| {
        let _ = emitter.emit(
            "tts-transform-progress",
            serde_json::json!({ "kind": "summary", "done": done, "total": total }),
        );
    };
    crate::summarizer::summarize_with_progress(&settings, &text, &options, &progress).await
}

/// Stimme oder Engine wurden umgestellt: sofort gelten lassen, auch mitten im
/// Vorlesen (dann ab dem Satz, der gerade zu hoeren ist).
#[tauri::command]
#[specta::specta]
pub async fn tts_voice_changed(app: AppHandle) {
    let manager = app.state::<Arc<TtsManager>>().inner().clone();
    manager.voice_changed().await;
}

/// Die Piper-Stimme, die diesen Text tatsaechlich liest, wenn die automatische
/// Spracherkennung eine andere als die gewaehlte nimmt (Thorsten liest kein
/// Englisch). `None`: es liest die gewaehlte.
#[tauri::command]
#[specta::specta]
pub fn tts_piper_voice_for_text(app: AppHandle, text: String) -> Option<String> {
    // Eine Stichprobe reicht fuer die Sprache; ganze Buecher gehen nicht ueber die Bruecke.
    let sample: String = text.chars().take(2000).collect();
    app.state::<Arc<TtsManager>>()
        .piper_replacement_for(&sample)
}

/// Laufende Übersetzung (`translation`) oder Zusammenfassung (`summary`)
/// abbrechen; sie endet nach dem Block, an dem sie gerade arbeitet.
#[tauri::command]
#[specta::specta]
pub fn tts_transform_cancel(kind: String) {
    use std::sync::atomic::Ordering;
    match kind.as_str() {
        "translation" => crate::translator::TRANSLATE_CANCEL.store(true, Ordering::SeqCst),
        "summary" => crate::summarizer::SUMMARY_CANCEL.store(true, Ordering::SeqCst),
        "assist" => crate::summarizer::ASSIST_CANCEL.store(true, Ordering::SeqCst),
        _ => {}
    }
}

/// Text fürs Vorlesen aufbereiten (Seitenzahlen, Kopfzeilen, Trennungen
/// raus; nichts kürzen). Läuft über denselben LLM-Anbieter wie das
/// Zusammenfassen. Bücher (Seitenmarken) weist die Buchsperre ab wie bei
/// [`tts_prep_tidy`]: ein Ganztext-Umschreiben ist dort nicht erlaubt.
#[tauri::command]
#[specta::specta]
pub async fn tts_tidy_text(app: AppHandle, text: String) -> Result<String, String> {
    crate::text_aufbereiten::buch::pruefe_tidy(&text, None)?;
    let settings = crate::settings::get_settings(&app).for_function(crate::settings::FN_READ_ALOUD);
    crate::summarizer::tidy(&settings, &text).await
}

/// Wohin „Text aufbereiten“ (lva#783) den Text schickt: das Vorlese-Modell,
/// wie es `tts_tidy_text` und `tts_prep_spelling` nutzen. `key` benennt
/// Verbindung, Adresse und Modell; die Oberfläche holt die Zustimmung für
/// genau diesen Schlüssel und prüft ihn vor jedem KI-Aufruf erneut.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct PrepTarget {
    pub local: bool,
    pub label: String,
    pub key: String,
}

fn prep_target_of(settings: &crate::settings::AppSettings) -> PrepTarget {
    let provider = settings.active_post_process_provider();
    match settings.active_llm_model() {
        Some((connection, model)) => PrepTarget {
            local: crate::llm_versand::Ziel::http(
                &connection.kind,
                &connection.base_url,
                &model.remote_id,
            )
            .ist_lokal(),
            label: connection.label.clone(),
            key: format!("{}|{}|{}", connection.id, connection.base_url, model.id),
        },
        None => PrepTarget {
            local: settings.active_model_is_local(),
            label: provider.map(|p| p.label.clone()).unwrap_or_default(),
            key: provider
                .map(|p| {
                    format!(
                        "{}|{}|{}",
                        p.id,
                        p.base_url,
                        settings.llm_active_model_id.clone().unwrap_or_default()
                    )
                })
                .unwrap_or_default(),
        },
    }
}

/// Laufnummer von „Text aufbereiten“: `tts_prep_begin` zählt hoch,
/// `tts_prep_cancel` ebenso. Ein Aufruf mit veralteter Nummer schickt nichts
/// mehr hinaus; die Blockschleife fragt vor jedem Block nach.
static PREP_RUN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
fn prep_check(
    app: &AppHandle,
    key: &str,
    run: u32,
) -> Result<crate::settings::AppSettings, String> {
    use std::sync::atomic::Ordering;
    if PREP_RUN.load(Ordering::SeqCst) != run {
        return Err("Aufbereitung abgebrochen".into());
    }
    let settings = crate::settings::get_settings(app).for_function(crate::settings::FN_READ_ALOUD);
    if prep_target_of(&settings).key != key {
        return Err("Das KI-Modell hat gewechselt – Aufbereitung abgebrochen.".into());
    }
    Ok(settings)
}

#[tauri::command]
#[specta::specta]
pub fn tts_prep_target(app: AppHandle) -> PrepTarget {
    let settings = crate::settings::get_settings(&app).for_function(crate::settings::FN_READ_ALOUD);
    prep_target_of(&settings)
}

/// Neuen Lauf beginnen; die Nummer reist mit jedem KI-Aufruf.
#[tauri::command]
#[specta::specta]
pub fn tts_prep_begin() -> u32 {
    PREP_RUN.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1
}

/// Laufenden Lauf abbrechen: kein weiterer Block geht hinaus.
#[tauri::command]
#[specta::specta]
pub fn tts_prep_cancel() {
    use std::sync::atomic::Ordering;
    PREP_RUN.fetch_add(1, Ordering::SeqCst);
}

/// Rechtschreibung und Grammatik für „Text aufbereiten“: wie
/// `tts_text_assist("grammar")`, aber über das Vorlese-Modell, damit beide
/// KI-Schritte dasselbe Ziel haben und eine Zustimmung für beide gilt.
/// `key` ist der zugestimmte Schlüssel aus [`tts_prep_target`], `run` die
/// Laufnummer aus [`tts_prep_begin`]; weicht eins ab, geht nichts hinaus.
#[tauri::command]
#[specta::specta]
pub async fn tts_prep_spelling(
    app: AppHandle,
    lines: String,
    key: String,
    run: u32,
) -> Result<String, String> {
    use std::sync::atomic::Ordering;
    let settings = prep_check(&app, &key, run)?;
    let emitter = app.clone();
    let progress = move |done: usize, total: usize| {
        let _ = emitter.emit(
            "tts-transform-progress",
            serde_json::json!({ "kind": "assist", "done": done, "total": total }),
        );
    };
    // Laufgebunden, ohne den geteilten Schalter der Editor-Textarbeit:
    // vor jedem Block und am Ende wird die Laufnummer verglichen.
    let alive = move || PREP_RUN.load(Ordering::SeqCst) == run;
    crate::summarizer::assist_while(&settings, "grammar", &lines, &progress, &alive)
        .await
        .map_err(|e| {
            if alive() {
                e
            } else {
                "Aufbereitung abgebrochen".into()
            }
        })
}

/// Wie [`tts_tidy_text`], mit derselben Prüfung wie [`tts_prep_spelling`];
/// vor jedem Block wird die Laufnummer erneut verglichen.
#[tauri::command]
#[specta::specta]
pub async fn tts_prep_tidy(
    app: AppHandle,
    text: String,
    key: String,
    run: u32,
    quelle: Option<crate::text_aufbereiten::buch::Quelle>,
) -> Result<String, String> {
    crate::text_aufbereiten::buch::pruefe_tidy(&text, quelle)?;
    let settings = prep_check(&app, &key, run)?;
    let alive = move || PREP_RUN.load(std::sync::atomic::Ordering::SeqCst) == run;
    crate::summarizer::tidy_while(&settings, &text, &alive).await
}

/// Textarbeit im Editor-Menue: `task` = `grammar` | `structure`, `lines` =
/// nummerierte Zeilen `N|Text`. Antwort: nur die Aenderungen im selben
/// Zeilenformat (siehe `lib/reader/textAssist.ts`). Fortschritt ueber
/// `tts-transform-progress` mit `kind: "assist"`.
#[tauri::command]
#[specta::specta]
pub async fn tts_text_assist(
    app: AppHandle,
    task: String,
    lines: String,
) -> Result<String, String> {
    use tauri::Emitter;
    let settings = crate::settings::get_settings(&app);
    let emitter = app.clone();
    let progress = move |done: usize, total: usize| {
        let _ = emitter.emit(
            "tts-transform-progress",
            serde_json::json!({ "kind": "assist", "done": done, "total": total }),
        );
    };
    crate::summarizer::assist(&settings, &task, &lines, &progress).await
}

/// Sprechfassung: den Text so umsetzen, dass eine Vorlesestimme ohne
/// Betonungs-Steuerung (Phonon, Piper) ihn richtig betont — Satzzeichen,
/// Satzteilung, Zahlen ausschreiben. Nichts kürzen; die Prüfung
/// `summarizer::check_speech_version` lehnt Inhaltsänderungen ab.
#[tauri::command]
#[specta::specta]
pub async fn tts_speech_text(app: AppHandle, text: String) -> Result<String, String> {
    let settings = crate::settings::get_settings(&app).for_function(crate::settings::FN_READ_ALOUD);
    let _ = app.emit("llm-activity", serde_json::json!({ "busy": true }));
    let outcome = crate::summarizer::speech_version(&settings, &text).await;
    let _ = app.emit(
        "llm-activity",
        serde_json::json!({ "busy": false, "error": outcome.as_ref().err().cloned() }),
    );
    outcome
}

#[tauri::command]
#[specta::specta]
pub async fn tts_extract_document(path: String) -> Result<String, String> {
    // Ein großes EPUB/PDF braucht Sekunden: nicht auf dem Hauptthread, sonst
    // friert das Fenster während des Imports ein (lva#149).
    tauri::async_runtime::spawn_blocking(move || {
        crate::media::extract_document_text(std::path::Path::new(&path))
    })
    .await
    .map_err(|e| format!("Import abgebrochen: {e}"))?
}

#[tauri::command]
#[specta::specta]
pub async fn tts_extract_url(url: String) -> Result<String, String> {
    crate::media::extract_url_text(&url).await
}

/// Alles beenden, was auf dem TTS-Port lauscht — ohne Gesundheitsprüfung.
/// Der Ausweg, wenn ein hängender Server die Grafikkarte festhält.
///
/// Asynchron mit `spawn_blocking`: ein synchroner Tauri-Befehl laeuft auf dem
/// Hauptthread, und dort warteten `taskkill`, `netstat` und das Prozessende —
/// das Fenster fror fuer die Dauer ein (beobachtet 16.09.2026, Piper wie Fish).
#[tauri::command]
#[specta::specta]
pub async fn tts_server_kill(app: AppHandle) -> Result<String, String> {
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    tauri::async_runtime::spawn_blocking(move || tts.kill_server_hard())
        .await
        .map_err(|e| format!("Server-Stopp abgebrochen: {e}"))?
}

#[tauri::command]
#[specta::specta]
pub fn tts_voicechange_record_start(app: AppHandle) -> Result<(), String> {
    app.state::<Arc<TtsManager>>().record_voicechange_start()
}

#[tauri::command]
#[specta::specta]
pub async fn tts_voicechange_record_stop(app: AppHandle) -> Result<String, String> {
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    tts.record_voicechange_stop().await
}

#[tauri::command]
#[specta::specta]
pub async fn tts_voicechange_file(app: AppHandle, wav_path: String) -> Result<String, String> {
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    tts.respeak_file(&wav_path).await
}

/// Den Vorlesetext samt Sprecherwechseln in eine Audiodatei schreiben.
///
/// Kehrt SOFORT zurueck; der Lauf arbeitet im Hintergrund weiter und meldet
/// sich ueber `tts-export-progress`. Ein langer Text braucht Minuten — die
/// Oberflaeche darf solange nicht blockiert sein, und der Fortschritt gehoert
/// sichtbar auf den Schirm statt in eine wartende Zusage.
///
/// Rueckgabe: der Pfad, der TATSAECHLICH entsteht. Das Format bestimmt die
/// Einstellung `tts_export_format`, nicht die Endung des Zielpfads.
#[tauri::command]
#[specta::specta]
pub fn tts_speak_to_file(
    app: AppHandle,
    text: String,
    out_path: String,
    herkunft: VorleseHerkunft,
) -> Result<String, String> {
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    // Denselben Pfad, den `speak_to_file` gleich selbst berechnet — hier
    // vorweg, weil der Lauf erst im Hintergrund faellt und die Oberflaeche
    // den Pfad SOFORT braucht. Die Regel steht nur einmal, im Manager.
    let written = tts.export_target_path(&out_path);
    tauri::async_runtime::spawn(async move {
        let pruefung = herkunft.pruefung(&app, &text).await;
        if let Err(e) = tts
            .speak_to_file(&text, &out_path, pruefung.as_deref())
            .await
        {
            log::warn!("tts export failed");
            let _ = tauri::Emitter::emit(
                &tts.app_handle(),
                "tts-export-error",
                serde_json::json!({ "message": e }),
            );
        }
    });
    Ok(written)
}

/// Laufenden Datei-Export abbrechen.
#[tauri::command]
#[specta::specta]
pub fn tts_export_cancel(app: AppHandle) -> Result<(), String> {
    app.state::<Arc<TtsManager>>().cancel_export();
    Ok(())
}

/// Freitext-Vorlesen an einer bestimmten Satzposition fortsetzen — die Basis
/// fuer "vorheriger/naechster Satz" in der Transportzeile.
#[tauri::command]
#[specta::specta]
pub async fn tts_speak_seek(app: AppHandle, delta: i32) -> Result<(), String> {
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    tts.speak_seek(delta).await.map(|_| ())
}

#[tauri::command]
#[specta::specta]
pub async fn tts_synthesize_to_file(
    app: AppHandle,
    text: String,
    out_path: String,
) -> Result<(), String> {
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    tts.synthesize_to_file(&text, &out_path).await.map(|_| ())
}

// ── Piper-Katalog: Laufzeit + Stimmen (Paket B-E3) ──────────────────────────
//
// Fortschritt laeuft ueber die BESTEHENDEN Download-Events der ASR-Modelle
// (`model-download-progress`/`model-verification-*`/`model-download-complete`/
// `model-deleted`/`model-download-failed`) — siehe `TtsModelManager::run_download`.
// Eigene Events waeren hier reine Verdopplung gewesen.

#[tauri::command]
#[specta::specta]
pub fn tts_list_downloads(app: AppHandle) -> Result<Vec<TtsDownloadInfo>, String> {
    Ok(app.state::<Arc<TtsModelManager>>().list_downloads())
}

/// Zustand der Sprachausgabe-Laufzeiten (Piper, Fish Speech): vorhanden,
/// vollstaendig, auf dieser Plattform unterstuetzt. Nur Dateisystem -- startet
/// keinen Prozess und laedt kein Modell, darf also beim Zeichnen laufen.
#[tauri::command]
#[specta::specta]
pub fn tts_runtime_status(
    app: AppHandle,
) -> Result<crate::managers::tts::availability::TtsRuntimeStatus, String> {
    Ok(app.state::<Arc<TtsManager>>().runtime_status())
}

#[tauri::command]
#[specta::specta]
pub async fn tts_download_model(app: AppHandle, id: String) -> Result<(), String> {
    let manager = app.state::<Arc<TtsModelManager>>().inner().clone();
    let result = manager.download(&id).await;
    if let Err(ref error) = result {
        log::error!("Piper download failed for {}", id);
        let _ = app.emit(
            "model-download-failed",
            serde_json::json!({ "model_id": &id, "error": error }),
        );
    }
    result
}

/// Zugang zu gesperrten Hugging-Face-Modellen: nur der Zustand, nie der Wert.
#[tauri::command]
#[specta::specta]
pub fn tts_hf_access_status(app: AppHandle) -> HfAccessStatus {
    let dir = crate::managers::calendar::secret::secrets_dir_for(&app).ok();
    hf_access::status(dir.as_deref(), &phonon_models::process_env)
}

/// Zugang aus der Zwischenablage uebernehmen: nur auf ausdruecklichen Klick des Nutzers. Der Wert
/// geht nie durch die Oberflaeche (kein Clipboard-Recht im Frontend), wird nie angezeigt oder
/// protokolliert. Danach wird die Zwischenablage geleert, aber nur, wenn sie noch genau diesen
/// Zugang enthaelt (fremde neue Inhalte bleiben). Kein Netzzugriff.
#[tauri::command]
#[specta::specta]
pub async fn tts_hf_access_from_clipboard(
    app: AppHandle,
    allow_file: bool,
) -> Result<HfAccessStatus, String> {
    let dir = crate::managers::calendar::secret::secrets_dir_for(&app)
        .map_err(|_| "Der Ordner für Geheimnisse ist nicht erreichbar.".to_string())?;
    let raw = zeroize::Zeroizing::new(app.clipboard().read_text().unwrap_or_default());
    let token = zeroize::Zeroizing::new(hf_access::normalize(&raw)?);
    let saved = {
        let token = token.clone();
        tauri::async_runtime::spawn_blocking(move || {
            hf_access::save(&dir, &token, allow_file, &phonon_models::process_env)
        })
        .await
        .map_err(|_| "Der Zugang ließ sich nicht ablegen.".to_string())??
    };
    let still_ours = app
        .clipboard()
        .read_text()
        .map(|now| zeroize::Zeroizing::new(now).trim() == token.as_str())
        .unwrap_or(false);
    if still_ours {
        let _ = app.clipboard().clear();
    }
    Ok(saved)
}

/// Wirkt der Zugang fuer dieses gesperrte Modell? HEAD an die erste Datei, nur `huggingface.co`.
#[tauri::command]
#[specta::specta]
pub async fn tts_hf_access_verify(app: AppHandle, model_id: String) -> HfAccessCheck {
    let dir = crate::managers::calendar::secret::secrets_dir_for(&app).ok();
    let token = hf_access::load(dir.as_deref(), &phonon_models::process_env);
    hf_access::verify(token, &model_id).await
}

#[tauri::command]
#[specta::specta]
pub fn tts_hf_access_delete(app: AppHandle) -> HfAccessStatus {
    let dir = crate::managers::calendar::secret::secrets_dir_for(&app).ok();
    if let Some(d) = dir.as_deref() {
        hf_access::delete(d);
    }
    hf_access::status(dir.as_deref(), &phonon_models::process_env)
}

#[tauri::command]
#[specta::specta]
pub fn tts_cancel_download(app: AppHandle, id: String) -> Result<(), String> {
    app.state::<Arc<TtsModelManager>>().cancel(&id);
    Ok(())
}

// ---- Sprecher-Registry (Paket B-S1) ---------------------------------------

#[tauri::command]
#[specta::specta]
pub fn tts_list_voice_infos(app: AppHandle) -> Vec<VoiceInfo> {
    app.state::<Arc<TtsManager>>().list_voice_infos()
}

#[tauri::command]
#[specta::specta]
pub fn tts_get_voice_meta(app: AppHandle, id: String) -> Result<VoiceMeta, String> {
    app.state::<Arc<TtsManager>>().get_voice_meta(&id)
}

#[tauri::command]
#[specta::specta]
pub fn tts_set_voice_meta(app: AppHandle, id: String, meta: VoiceMeta) -> Result<(), String> {
    app.state::<Arc<TtsManager>>().set_voice_meta(&id, meta)
}

/// Avatar-Bytes kommen roh als `Vec<u8>`, nicht als Base64-String: das
/// Projekt hat kein direktes base64-Crate, und eines nur fuer den
/// Avatar-Upload wollte der Auftrag ausdruecklich vermeiden (siehe
/// `voices::save_avatar`).
#[tauri::command]
#[specta::specta]
pub fn tts_set_voice_avatar(
    app: AppHandle,
    id: String,
    bytes: Vec<u8>,
    ext: String,
) -> Result<(), String> {
    app.state::<Arc<TtsManager>>()
        .set_voice_avatar(&id, bytes, &ext)
}

#[tauri::command]
#[specta::specta]
pub fn tts_delete_model(app: AppHandle, id: String) -> Result<(), String> {
    app.state::<Arc<TtsModelManager>>().delete(&id)
}

#[tauri::command]
#[specta::specta]
pub fn tts_clear_voice_avatar(app: AppHandle, id: String) -> Result<(), String> {
    app.state::<Arc<TtsManager>>().clear_voice_avatar(&id)
}

#[tauri::command]
#[specta::specta]
pub fn tts_save_style_reference(
    app: AppHandle,
    voice: String,
    style_id: String,
    name: String,
) -> Result<(), String> {
    app.state::<Arc<TtsManager>>()
        .save_style_reference(&voice, &style_id, &name)
}

#[tauri::command]
#[specta::specta]
pub fn tts_delete_style(app: AppHandle, voice: String, style_id: String) -> Result<(), String> {
    app.state::<Arc<TtsManager>>()
        .delete_style(&voice, &style_id)
}

#[tauri::command]
#[specta::specta]
pub fn tts_analyze_reference(app: AppHandle, voice: String) -> Result<ReferenceAnalysis, String> {
    app.state::<Arc<TtsManager>>().analyze_reference(&voice)
}

#[tauri::command]
#[specta::specta]
pub fn tts_analyze_pending_reference(app: AppHandle) -> Result<ReferenceAnalysis, String> {
    app.state::<Arc<TtsManager>>().analyze_pending_reference()
}

#[tauri::command]
#[specta::specta]
pub async fn tts_seed_preview(app: AppHandle, seed: i64) -> Result<Vec<u8>, String> {
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    tts.seed_preview(seed).await
}

#[tauri::command]
#[specta::specta]
pub async fn tts_save_seed_voice_v2(
    app: AppHandle,
    seed: i64,
    display_name: String,
    meta: VoiceMeta,
) -> Result<String, String> {
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    tts.save_seed_voice_v2(seed, &display_name, meta).await
}

/// Zustand des laufenden Auto-Tagging-Laufs: der watch-Sender, über den
/// `tts_auto_tag_cancel` den Lauf abbricht. `None` = kein Lauf aktiv.
/// In `lib.rs` per `.manage()` registriert.
#[derive(Default)]
pub struct AutoTagRun(pub std::sync::Mutex<Option<tokio::sync::watch::Sender<bool>>>);

/// T4 Auto-Tagging: schlägt Emotions-/Vortrags-Tags fürs `text` vor. Der
/// LLM-Output erreicht die Oberfläche NIE unvalidiert — `crate::tagging`
/// prüft ihn hart gegen die Nur-Einfüge-Invariante (höchstens ein Retry,
/// danach ein verständlicher Fehler statt eines möglicherweise veränderten
/// Texts). `provider_override`: `None` = aktiver Post-Processing-Provider,
/// `Some("anthropic")` = fest Claude (Modell aus `tts_tag_model`).
///
/// Der Text wird ABSCHNITTSWEISE getaggt; je fertigem Abschnitt geht ein
/// `tts-autotag-progress`-Event `{done, total, insertions}` an die UI —
/// Tags erscheinen damit fortlaufend statt alle am Ende. Abbrechen:
/// `tts_auto_tag_cancel`; die Rückgabe ist dann das bis dahin Gesammelte.
///
/// Gerätewahl (`tts_tag_device`, nur lokales Ollama): "cpu"/"gpu" fest,
/// "auto" = GPU nur, wenn der TTS-Server sie gerade nicht braucht.
///
/// Rückgabe: `offset_in_original` ist ein BYTE-Offset in `text` (Rust-Art);
/// das Frontend arbeitet mit UTF-16-Offsets und muss `offset_chars`
/// (Unicode-Skalarwert-Zählung) selbst umrechnen — siehe die Dokumentation
/// an `tagging::TagInsertion` und die Umrechnung in `AutoTagBar.tsx`.
#[tauri::command]
#[specta::specta]
pub async fn tts_auto_tag(
    app: AppHandle,
    text: String,
    allowed_tags: Vec<String>,
    provider_override: Option<String>,
    options: Option<crate::tagging::AutoTagOptions>,
) -> Result<Vec<crate::tagging::TagInsertion>, String> {
    let options = options.unwrap_or_default();
    let settings = crate::settings::get_settings(&app);
    let cpu_only = match settings.tts_tag_device.as_str() {
        "cpu" => true,
        "gpu" => false,
        _ => app.state::<Arc<TtsManager>>().gpu_busy(),
    };

    let (cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
    // Ein evtl. noch registrierter älterer Lauf wird abgebrochen — es gibt
    // genau EINEN Auto-Tagging-Lauf zugleich.
    let previous_run = app
        .state::<AutoTagRun>()
        .0
        .lock()
        .unwrap()
        .replace(cancel_tx);
    if let Some(old) = previous_run {
        let _ = old.send(true);
    }

    // Dasselbe llm-activity-Event wie die Übersetzung — treibt dasselbe
    // BrainCircuit-Symbol, ohne dass diese Seite es gesondert verdrahten muss.
    let _ = app.emit("llm-activity", serde_json::json!({ "busy": true }));
    let progress_app = app.clone();
    let outcome = crate::tagging::auto_tag(
        &settings,
        &text,
        &allowed_tags,
        &options,
        provider_override.as_deref(),
        cpu_only,
        cancel_rx,
        |done, total, insertions| {
            let _ = progress_app.emit(
                "tts-autotag-progress",
                serde_json::json!({
                    "done": done,
                    "total": total,
                    "insertions": insertions,
                }),
            );
        },
    )
    .await;
    app.state::<AutoTagRun>().0.lock().unwrap().take();
    let _ = app.emit(
        "llm-activity",
        serde_json::json!({
            "busy": false,
            "error": outcome.as_ref().err().cloned(),
        }),
    );
    outcome
}

/// Bricht den laufenden Auto-Tagging-Lauf ab (falls einer läuft): die
/// laufende LLM-Anfrage wird gekappt, `tts_auto_tag` kehrt mit den bis
/// dahin gesammelten Vorschlägen zurück und entlädt das Ollama-Modell.
#[tauri::command]
#[specta::specta]
pub fn tts_auto_tag_cancel(app: AppHandle) -> Result<(), String> {
    if let Some(tx) = app.state::<AutoTagRun>().0.lock().unwrap().as_ref() {
        let _ = tx.send(true);
    }
    Ok(())
}

// ---- Stimmen-Baukasten (Etappe 1) -----------------------------------------

/// Zustand des laufenden Kandidaten-Laufs — wie `AutoTagRun`, damit
/// `tts_builder_cancel` ihn abbrechen kann. `None` = kein Lauf aktiv.
#[derive(Default)]
pub struct BuilderRun(pub std::sync::Mutex<Option<tokio::sync::watch::Sender<bool>>>);

#[tauri::command]
#[specta::specta]
pub fn tts_builder_create_draft(
    app: AppHandle,
    display_name: String,
    description: String,
    probe_text: String,
    tags: Vec<String>,
) -> Result<builder::BuilderDraft, String> {
    let tts = app.state::<Arc<TtsManager>>();
    let now = chrono::Utc::now().timestamp();
    let draft = builder::BuilderDraft {
        id: ulid::Ulid::new().to_string(),
        display_name,
        description,
        probe_text,
        tags,
        depth: 1.0,
        candidates: Vec::new(),
        selected: None,
        created_at: now,
        updated_at: now,
    };
    builder::save_draft(&tts.fish_dir_public(), &draft)?;
    Ok(draft)
}

#[tauri::command]
#[specta::specta]
pub fn tts_builder_list_drafts(app: AppHandle) -> Vec<builder::BuilderDraft> {
    let tts = app.state::<Arc<TtsManager>>();
    builder::list_drafts(&tts.fish_dir_public())
}

#[tauri::command]
#[specta::specta]
pub fn tts_builder_update_draft(
    app: AppHandle,
    mut draft: builder::BuilderDraft,
) -> Result<(), String> {
    let tts = app.state::<Arc<TtsManager>>();
    // Der Regler kommt aus der Oberflaeche und wird hier hart begrenzt:
    // ueber 1,15 klingt es kuenstlich, unter 1,0 hebt es die Stimme an, was
    // der Regler nicht anbietet.
    draft.depth = draft.depth.clamp(1.0, 1.15);
    draft.updated_at = chrono::Utc::now().timestamp();
    builder::save_draft(&tts.fish_dir_public(), &draft)
}

#[tauri::command]
#[specta::specta]
pub fn tts_builder_delete_draft(app: AppHandle, id: String) -> Result<(), String> {
    let tts = app.state::<Arc<TtsManager>>();
    builder::delete_draft(&tts.fish_dir_public(), &id)
}

/// Kandidaten erzeugen. Je fertigem Kandidaten geht ein
/// `tts-builder-progress`-Event `{done, total, seed}` an die Oberflaeche —
/// Kandidaten erscheinen damit einzeln statt alle am Ende.
#[tauri::command]
#[specta::specta]
pub async fn tts_builder_generate(
    app: AppHandle,
    id: String,
    count: usize,
) -> Result<builder::BuilderDraft, String> {
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    let (tx, rx) = tokio::sync::watch::channel(false);
    *app.state::<BuilderRun>().0.lock().unwrap() = Some(tx);
    let progress_app = app.clone();
    let result = tts
        .builder_generate(&id, count.clamp(1, 12), rx, move |done, total, cand| {
            let _ = progress_app.emit(
                "tts-builder-progress",
                serde_json::json!({ "done": done, "total": total, "seed": cand.seed }),
            );
        })
        .await;
    *app.state::<BuilderRun>().0.lock().unwrap() = None;
    result
}

#[tauri::command]
#[specta::specta]
pub fn tts_builder_cancel(app: AppHandle) -> Result<(), String> {
    if let Some(tx) = app.state::<BuilderRun>().0.lock().unwrap().as_ref() {
        let _ = tx.send(true);
    }
    Ok(())
}

/// WAV-Bytes eines Kandidaten mit dem aktuellen Tiefe-Regler. Roh als
/// `Vec<u8>` wie beim Avatar-Upload — das Projekt hat kein base64-Crate.
#[tauri::command]
#[specta::specta]
pub fn tts_builder_candidate_wav(app: AppHandle, id: String, seed: i64) -> Result<Vec<u8>, String> {
    app.state::<Arc<TtsManager>>()
        .builder_candidate_wav(&id, seed)
}

/// Eine WAV-Datei als Kandidat aufnehmen (Etappe 2). Den Pfad waehlt die
/// Oberflaeche ueber `tauri-plugin-dialog` oder legt eine eigene Aufnahme
/// dorthin ab. `start_sec`/`end_sec` schneiden zu, `0.0/0.0` nimmt alles.
#[tauri::command]
#[specta::specta]
pub fn tts_builder_add_wav(
    app: AppHandle,
    id: String,
    wav_path: String,
    start_sec: f32,
    end_sec: f32,
) -> Result<builder::BuilderDraft, String> {
    app.state::<Arc<TtsManager>>()
        .builder_add_wav(&id, &wav_path, start_sec, end_sec)
}

#[tauri::command]
#[specta::specta]
pub async fn tts_builder_commit(
    app: AppHandle,
    id: String,
    meta: VoiceMeta,
) -> Result<String, String> {
    let tts = app.state::<Arc<TtsManager>>().inner().clone();
    tts.builder_commit(&id, meta).await
}

// ------------------------------------------------- Stimmen teilen (Etappe 5) --

/// Eine Stimme als `.lvvoice`-Archiv schreiben. Den Zielpfad waehlt die
/// Oberflaeche ueber `tauri-plugin-dialog` und reicht ihn als String durch.
#[tauri::command]
#[specta::specta]
pub fn tts_export_voice(app: AppHandle, id: String, out_path: String) -> Result<(), String> {
    let tts = app.state::<Arc<TtsManager>>();
    let fish_dir = tts.fish_dir_public();
    let id = registry::require_known_voice(&fish_dir, &id)?;
    portable::export_voice(&fish_dir, &id, std::path::Path::new(&out_path))
}

/// Mehrere Stimmen sichern — Ordner mit einem Archiv je Stimme oder eine
/// Zip-Datei mit allen. Ids, die es nicht gibt, landen im Bericht unter
/// `failed`, statt den ganzen Lauf abzubrechen.
#[tauri::command]
#[specta::specta]
pub async fn tts_export_voices(
    app: AppHandle,
    ids: Vec<String>,
    out_dir: String,
    base_name: String,
    packed: bool,
) -> Result<portable::BulkExportReport, String> {
    let fish_dir = app.state::<Arc<TtsManager>>().fish_dir_public();
    let ids: Vec<String> = ids
        .into_iter()
        .filter_map(|id| registry::require_known_voice(&fish_dir, &id).ok())
        .collect();
    tauri::async_runtime::spawn_blocking(move || {
        portable::export_voices(
            &fish_dir,
            &ids,
            std::path::Path::new(&out_dir),
            &base_name,
            packed,
        )
    })
    .await
    .map_err(|e| format!("Export abgebrochen: {e}"))?
}

/// Was in einem Archiv steckt, ohne es auszupacken — fuer die Vorschau vor
/// dem Import.
#[tauri::command]
#[specta::specta]
pub fn tts_inspect_voice_archive(
    _app: AppHandle,
    archive_path: String,
) -> Result<VoiceMeta, String> {
    portable::inspect_archive(std::path::Path::new(&archive_path))
}

/// Archiv als NEUE Stimme einspielen. `display_name_override` erlaubt der
/// Oberflaeche, bei Namenskollision einen anderen Namen zu setzen.
/// Rueckgabe: die vergebene `voice_id`.
#[tauri::command]
#[specta::specta]
pub fn tts_import_voice_archive(
    app: AppHandle,
    archive_path: String,
    display_name_override: Option<String>,
) -> Result<String, String> {
    let tts = app.state::<Arc<TtsManager>>();
    let fish_dir = tts.fish_dir_public();
    portable::import_voice(
        &fish_dir,
        std::path::Path::new(&archive_path),
        display_name_override.as_deref(),
    )
}

/// Die `voice_id` einer Stimme aendern — ein Umzug, kein Feld: der Ordner
/// wandert, die Metadaten bekommen den neuen Anzeigenamen, und die
/// Einstellung `tts_voice` wird nachgezogen, wenn sie auf die alte id zeigte.
/// Sonst spraeche die App danach mit einer Stimme, die es nicht mehr gibt.
///
/// Schlaegt das Schreiben der Metadaten fehl, wird der Ordner
/// zurueckbenannt — ein halber Umzug waere schlimmer als ein Fehlschlag.
///
/// Rueckgabe: die neue `voice_id`.
#[tauri::command]
#[specta::specta]
pub fn tts_rename_voice_id(
    app: AppHandle,
    old_id: String,
    new_display_name: String,
) -> Result<String, String> {
    let fish_dir = app.state::<Arc<TtsManager>>().fish_dir_public();
    let old_id = registry::require_known_voice(&fish_dir, &old_id)?;
    let new_name = new_display_name.trim().to_string();
    let new_id = voices::sanitize_voice_id(&new_name)
        .ok_or_else(|| "Der Name ergibt keinen brauchbaren Stimmennamen".to_string())?;

    // Der neue Anzeigename muss durch dieselbe Pruefung wie beim Bearbeiten
    // — und zwar BEVOR irgendetwas auf der Platte bewegt wird.
    let mut meta = registry::read_meta(&fish_dir, &old_id);
    meta.display_name = new_name;
    let others = registry::other_voice_names(&fish_dir, Some(&old_id));
    registry::validate_meta(&meta, &others)?;

    // Ergibt der neue Name dieselbe id (etwa nur Gross-/Kleinschreibung),
    // ist es kein Umzug, sondern eine Metadaten-Aenderung.
    if new_id == old_id {
        registry::write_meta(&fish_dir, &old_id, &meta)?;
        voices::update_registry(&fish_dir);
        return Ok(old_id);
    }

    if voices::voice_is_complete(&fish_dir, &new_id) {
        return Err(format!(
            "Die Stimme '{new_id}' existiert bereits — bitte einen anderen Namen waehlen"
        ));
    }
    let from = voices::voice_dir(&fish_dir, &old_id);
    let to = voices::voice_dir(&fish_dir, &new_id);
    if to.exists() {
        return Err(format!(
            "Der Ordner '{}' ist belegt — bitte einen anderen Namen waehlen",
            to.display()
        ));
    }
    std::fs::rename(&from, &to).map_err(|e| {
        format!(
            "could not rename {} to {}: {e}",
            from.display(),
            to.display()
        )
    })?;

    if let Err(e) = registry::write_meta(&fish_dir, &new_id, &meta) {
        // Zuruecknehmen: der Ordner geht an seinen alten Platz zurueck.
        let _ = std::fs::rename(&to, &from);
        voices::update_registry(&fish_dir);
        return Err(e);
    }

    let mut settings = crate::settings::get_settings(&app);
    if settings.tts_voice.as_deref() == Some(old_id.as_str()) {
        settings.tts_voice = Some(new_id.clone());
        crate::settings::write_settings(&app, settings);
    }
    voices::update_registry(&fish_dir);
    log::info!("Stimme umbenannt");
    Ok(new_id)
}

/// Bildschirm wach halten (Sonnen-Knopf im Vorlesen) oder freigeben.
/// `true`, wenn das Betriebssystem die Anzeige jetzt wach hält.
#[tauri::command]
#[specta::specta]
pub fn screen_keep_awake(on: bool) -> Result<bool, String> {
    crate::keep_awake::set(on)
}

#[cfg(test)]
mod prep_tests {
    use super::prep_target_of;

    #[test]
    fn aufbereitung_unterscheidet_modelle_derselben_verbindung() {
        let mut s = crate::settings::AppSettings::test_ollama();
        assert!(!prep_target_of(&s).local);
        s.llm_active_model_id = Some(s.llm_models[1].id.clone());
        s.sync_legacy_from_llm();
        assert!(prep_target_of(&s).local);
        s.llm_active_model_id = None;
        assert!(prep_target_of(&s).local);
        s.post_process_models
            .insert("ollama".into(), "probe:cloud".into());
        assert!(!prep_target_of(&s).local);
    }

    #[test]
    fn only_loopback_addresses_count_as_local() {
        for local in [
            "http://localhost:11434/v1",
            "http://127.0.0.1:0/v1",
            "http://127.1.2.3/v1",
            "http://[::1]:8000/v1",
            "http://LOCALHOST/v1",
            "http://user:pw@localhost/v1",
        ] {
            assert!(
                crate::llm_versand::Ziel::http("ollama", local, "probe").ist_lokal(),
                "{local}"
            );
        }
        for remote in [
            "https://inference.example/v1",
            "http://localhost./v1",
            "http://app.localhost/v1",
            "http://192.168.1.10:11434/v1",
            "https://localhost.example.com/v1",
            "http://user@inference.example/v1",
            "https://127.0.0.1.example/v1",
            // Backslash: der Host ist evil.example, nicht localhost.
            "https://evil.example\\@localhost/v1",
            "https://evil.example\\localhost/v1",
            // Benutzerangabe „localhost“ vor dem eigentlichen Host.
            "https://localhost@evil.example/v1",
            "https://localhost:pw@evil.example/v1",
            "http://[::ffff:8.8.8.8]/v1",
            "localhost/v1",
            "",
        ] {
            assert!(
                !crate::llm_versand::Ziel::http("ollama", remote, "probe").ist_lokal(),
                "{remote}"
            );
        }
    }
}
