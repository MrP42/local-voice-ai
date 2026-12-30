#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use crate::apple_intelligence;
use crate::audio_feedback::{play_feedback_sound, play_feedback_sound_blocking, SoundType};
use crate::audio_toolkit::{is_microphone_access_denied, is_no_input_device_error, VadPolicy};
use crate::clipboard::GuardedPasteOutcome;
use crate::managers::audio::{AudioRecordingManager, CAPTURE_READY_TIMEOUT};
use crate::managers::history::HistoryManager;
use crate::managers::model::ModelManager;
use crate::managers::transcription::StreamWorkKind;
use crate::managers::transcription::TranscriptionManager;
use crate::paste_guard::PasteFallback;
use crate::paste_session::HeldOutcome;
use crate::settings::{get_settings, AppSettings, OverlayStyle, APPLE_INTELLIGENCE_PROVIDER_ID};
use crate::shortcut;
use crate::tray::{change_tray_icon, TrayIconState};
use crate::utils::{
    self, show_processing_overlay, show_recording_overlay, show_transcribing_overlay,
};
use crate::TranscriptionCoordinator;
use ferrous_opencc::{config::BuiltinConfig, OpenCC};
use log::{debug, error, warn};
use once_cell::sync::Lazy;
use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::Manager;
use tauri::{AppHandle, Emitter};

const CANCELLATION_POLL_INTERVAL: Duration = Duration::from_millis(25);

#[derive(Clone, serde::Serialize)]
struct RecordingErrorEvent {
    error_type: String,
    detail: Option<String>,
}

/// Payload of the `paste-fallback` event: a finished dictation that was not
/// (or not verifiably) inserted. The frontend turns this into a visible,
/// actionable notice.
#[derive(Clone, serde::Serialize)]
struct PasteFallbackEvent {
    reason: String,
    transcript_in_clipboard: bool,
    /// Only the rest of a continuous-injection run (sentence mode, live
    /// injection) was kept back; the earlier part IS in the target window.
    partial: bool,
}

/// Stable event key per fallback reason; the frontend maps it to a localized
/// message.
fn paste_fallback_reason(reason: PasteFallback) -> &'static str {
    match reason {
        PasteFallback::NoTarget => "no_target",
        PasteFallback::FocusChanged => "focus_changed",
        PasteFallback::FocusChangedDuringPaste => "focus_changed_during_paste",
        PasteFallback::TargetElevated => "target_elevated",
        PasteFallback::InjectionFailed => "injection_failed",
        PasteFallback::AccessibilityDenied => "accessibility_denied",
        PasteFallback::ClipboardUnverified => "clipboard_unverified",
    }
}

/// Reason keys for a run that inserted continuously. They differ from the
/// batch wording where "when the recording stopped" / "while transcribing"
/// would be wrong: here the target is the window of the FIRST insertion and
/// the focus moved while the user was still speaking.
fn live_fallback_reason(reason: PasteFallback) -> &'static str {
    match reason {
        PasteFallback::NoTarget => "live_no_target",
        PasteFallback::FocusChanged => "live_focus_changed",
        other => paste_fallback_reason(other),
    }
}

/// What the user is told when the injection worker could not hand over its
/// buffer (worker gone or stuck): the text then only exists in the history.
const LOST_REMAINDER_REASON: PasteFallback = PasteFallback::ClipboardUnverified;

/// Tell the user that (the rest of) a dictation was not inserted: an event for
/// the main window (toast) plus the overlay notice, which is the one that
/// reliably reaches the screen. The caller must not hide the overlay
/// afterwards, the notice hides itself.
fn announce_paste_fallback(ah: &AppHandle, reason: PasteFallback, partial: bool) {
    let key = if partial {
        live_fallback_reason(reason)
    } else {
        paste_fallback_reason(reason)
    };
    let in_clipboard = reason.transcript_in_clipboard();
    let _ = ah.emit(
        "paste-fallback",
        PasteFallbackEvent {
            reason: key.to_string(),
            transcript_in_clipboard: in_clipboard,
            partial,
        },
    );
    utils::show_paste_fallback_notice(ah, key, in_clipboard, partial);
}

/// End of a continuous-injection run (sentence mode or live injection): hand
/// over the text the guard kept out of the target window, once. Returns `true`
/// when a notice took over the overlay (it must then not be hidden).
///
/// Where nothing was attempted for the buffered text (focus had moved, target
/// elevated), the guarded paste gets ONE more try at the run's target window:
/// if the user is back there it simply lands, otherwise the guard parks it in
/// the clipboard. Where an attempt with an unknown outcome came first, the text
/// is only parked, so it can never be inserted twice (D7).
fn finish_held_remainder(ah: &AppHandle, held: HeldOutcome) -> bool {
    let reason = match held {
        HeldOutcome::Nothing => return false,
        HeldOutcome::Lost => {
            error!("Continuous injection: buffered remainder could not be retrieved");
            LOST_REMAINDER_REASON
        }
        HeldOutcome::Held(remainder) => {
            if remainder.untouched() {
                match crate::clipboard::paste_transcript_guarded(
                    remainder.text,
                    ah.clone(),
                    remainder.target,
                ) {
                    GuardedPasteOutcome::Pasted | GuardedPasteOutcome::NothingToDo => {
                        debug!("Continuous injection: remainder inserted at the end");
                        return false;
                    }
                    GuardedPasteOutcome::Fallback(reason) => reason,
                }
            } else {
                crate::clipboard::park_in_clipboard(&remainder.text, ah, remainder.reason)
            }
        }
    };
    error!("Continuous injection: rest of the dictation not inserted: {reason:?}");
    announce_paste_fallback(ah, reason, true);
    true
}

/// Drop guard that notifies the [`TranscriptionCoordinator`] when the
/// transcription pipeline finishes — whether it completes normally or panics.
struct FinishGuard(AppHandle);
impl Drop for FinishGuard {
    fn drop(&mut self) {
        if let Some(c) = self.0.try_state::<TranscriptionCoordinator>() {
            c.notify_processing_finished();
        }
    }
}

// Shortcut Action Trait
pub trait ShortcutAction: Send + Sync {
    fn start(&self, app: &AppHandle, binding_id: &str, shortcut_str: &str);
    fn stop(&self, app: &AppHandle, binding_id: &str, shortcut_str: &str);
}

// Transcribe Action
struct TranscribeAction {
    post_process: bool,
}

/// Field name for structured output JSON schema
const TRANSCRIPTION_FIELD: &str = "transcription";

/// Strip invisible Unicode characters that some LLMs may insert
fn strip_invisible_chars(s: &str) -> String {
    s.replace(['\u{200B}', '\u{200C}', '\u{200D}', '\u{FEFF}'], "")
}

/// Build a system prompt from the user's prompt template.
/// Removes `${output}` placeholder since the transcription is sent as the user message.
fn build_system_prompt(prompt_template: &str) -> String {
    prompt_template.replace("${output}", "").trim().to_string()
}

/// Returns `true` when a transcription has no meaningful content to
/// post-process (empty or whitespace-only). Used to skip the post-processing
/// LLM call when nothing was actually transcribed, which would otherwise make
/// the model reply with an error message such as "you need to provide the
/// transcription".
fn is_blank_transcription(transcription: &str) -> bool {
    transcription.trim().is_empty()
}

async fn complete_unless_cancelled<F, C>(operation: F, is_cancelled: C) -> Option<F::Output>
where
    F: Future,
    C: Fn() -> bool,
{
    tokio::pin!(operation);

    loop {
        if is_cancelled() {
            return None;
        }

        if let Ok(result) =
            tokio::time::timeout(CANCELLATION_POLL_INTERVAL, operation.as_mut()).await
        {
            return Some(result);
        }
    }
}

fn should_use_streaming_overlay(style: OverlayStyle, is_streaming: bool) -> bool {
    style == OverlayStyle::Live && is_streaming
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TranscriptionSource {
    Segmenter,
    StreamOrBatch,
}

impl TranscriptionSource {
    fn for_segmenter(is_running: bool) -> Self {
        if is_running {
            Self::Segmenter
        } else {
            Self::StreamOrBatch
        }
    }
}

fn should_start_segmenter(segment_injection: bool, model_supports_streaming: bool) -> bool {
    segment_injection && !model_supports_streaming
}

fn should_suppress_final_paste(source: TranscriptionSource, stream_injected_any: bool) -> bool {
    source == TranscriptionSource::Segmenter || stream_injected_any
}

/// Was die Nachbearbeitung braucht, um einen Anbieter zu fragen.
struct PostProcessSetup {
    provider: crate::settings::PostProcessProvider,
    model: String,
    prompt: String,
}

/// Ist die Nachbearbeitung fuer diesen Text eingerichtet? `None` heisst "wird
/// uebersprungen" (leerer Text, kein Anbieter, kein Modell, kein Prompt) und ist
/// kein Fehler. `settings` ist schon die Sicht der Funktion (`for_function`).
fn post_process_setup(settings: &AppSettings, transcription: &str) -> Option<PostProcessSetup> {
    if is_blank_transcription(transcription) {
        debug!("Post-processing skipped because the transcription is empty");
        return None;
    }

    let provider = match settings.active_post_process_provider().cloned() {
        Some(provider) => provider,
        None => {
            debug!("Post-processing enabled but no provider is selected");
            return None;
        }
    };

    let model = settings
        .post_process_models
        .get(&provider.id)
        .cloned()
        .unwrap_or_default();

    if model.trim().is_empty() {
        debug!(
            "Post-processing skipped because provider '{}' has no model configured",
            provider.id
        );
        return None;
    }

    let selected_prompt_id = match &settings.post_process_selected_prompt_id {
        Some(id) => id.clone(),
        None => {
            debug!("Post-processing skipped because no prompt is selected");
            return None;
        }
    };

    let prompt = match settings
        .post_process_prompts
        .iter()
        .find(|prompt| prompt.id == selected_prompt_id)
    {
        Some(prompt) => prompt.prompt.clone(),
        None => {
            debug!(
                "Post-processing skipped because prompt '{}' was not found",
                selected_prompt_id
            );
            return None;
        }
    };

    if prompt.trim().is_empty() {
        debug!("Post-processing skipped because the selected prompt is empty");
        return None;
    }

    Some(PostProcessSetup {
        provider,
        model,
        prompt,
    })
}

#[allow(deprecated)]
async fn post_process_transcription(settings: &AppSettings, transcription: &str) -> Option<String> {
    // Modelle je Funktion: die Nachbearbeitung nutzt ihr eigenes Modell, falls gewaehlt.
    let settings = &settings.for_function(crate::settings::FN_DICTATION_REFINE);
    let PostProcessSetup {
        provider,
        model,
        prompt,
    } = post_process_setup(settings, transcription)?;

    debug!(
        "Starting LLM post-processing with provider '{}' (model: {})",
        provider.id, model
    );

    let api_key = settings
        .post_process_api_keys
        .get(&provider.id)
        .cloned()
        .unwrap_or_default();

    // Disable reasoning for providers where post-processing rarely benefits from it.
    // - custom: top-level reasoning_effort (works for local OpenAI-compat servers)
    // - openrouter: nested reasoning object; exclude:true also keeps reasoning text
    //   out of the response so it can't pollute structured-output JSON parsing
    let (reasoning_effort, reasoning) = match provider.id.as_str() {
        "custom" => (Some("none".to_string()), None),
        "openrouter" => (
            None,
            Some(crate::llm_client::ReasoningConfig {
                effort: Some("none".to_string()),
                exclude: Some(true),
            }),
        ),
        _ => (None, None),
    };

    if provider.supports_structured_output {
        debug!("Using structured outputs for provider '{}'", provider.id);

        let system_prompt = build_system_prompt(&prompt);
        let user_content = transcription.to_string();

        // Handle Apple Intelligence separately since it uses native Swift APIs
        if provider.id == APPLE_INTELLIGENCE_PROVIDER_ID {
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            {
                if !apple_intelligence::check_apple_intelligence_availability() {
                    debug!(
                        "Apple Intelligence selected but not currently available on this device"
                    );
                    return None;
                }

                let token_limit = model.trim().parse::<i32>().unwrap_or(0);
                return match apple_intelligence::process_text_with_system_prompt(
                    &system_prompt,
                    &user_content,
                    token_limit,
                ) {
                    Ok(result) => {
                        if result.trim().is_empty() {
                            debug!("Apple Intelligence returned an empty response");
                            None
                        } else {
                            let result = strip_invisible_chars(&result);
                            debug!(
                                "Apple Intelligence post-processing succeeded. Output length: {} chars",
                                result.len()
                            );
                            Some(result)
                        }
                    }
                    Err(err) => {
                        error!("Apple Intelligence post-processing failed: {}", err);
                        None
                    }
                };
            }

            #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
            {
                debug!("Apple Intelligence provider selected on unsupported platform");
                return None;
            }
        }

        // Define JSON schema for transcription output
        let json_schema = serde_json::json!({
            "type": "object",
            "properties": {
                (TRANSCRIPTION_FIELD): {
                    "type": "string",
                    "description": "The cleaned and processed transcription text"
                }
            },
            "required": [TRANSCRIPTION_FIELD],
            "additionalProperties": false
        });

        match crate::llm_versand::uebergang::send_chat_completion_with_schema(
            crate::managers::usage::Purpose::PostProcess,
            &provider,
            api_key.clone(),
            &model,
            user_content,
            Some(system_prompt),
            Some(json_schema),
            reasoning_effort.clone(),
            reasoning.clone(),
        )
        .await
        {
            Ok(Some(content)) => {
                // Parse the JSON response to extract the transcription field
                match serde_json::from_str::<serde_json::Value>(&content) {
                    Ok(json) => {
                        if let Some(transcription_value) =
                            json.get(TRANSCRIPTION_FIELD).and_then(|t| t.as_str())
                        {
                            let result = strip_invisible_chars(transcription_value);
                            debug!(
                                "Structured output post-processing succeeded for provider '{}'. Output length: {} chars",
                                provider.id,
                                result.len()
                            );
                            return Some(result);
                        } else {
                            error!("Structured output response missing 'transcription' field");
                            return Some(strip_invisible_chars(&content));
                        }
                    }
                    Err(e) => {
                        error!(
                            "Failed to parse structured output JSON: {}. Returning raw content.",
                            e
                        );
                        return Some(strip_invisible_chars(&content));
                    }
                }
            }
            Ok(None) => {
                error!("LLM API response has no content");
                return None;
            }
            Err(e) if crate::llm_versand::ist_gesperrt_text(&e) => return None,
            Err(e) => {
                warn!(
                    "Structured output failed for provider '{}': {}. Falling back to legacy mode.",
                    provider.id, e
                );
                // Fall through to legacy mode below
            }
        }
    }

    // Legacy mode: Replace ${output} variable in the prompt with the actual text
    let processed_prompt = prompt.replace("${output}", transcription);
    debug!("Processed prompt length: {} chars", processed_prompt.len());

    match crate::llm_versand::uebergang::send_chat_completion(
        crate::managers::usage::Purpose::PostProcess,
        &provider,
        api_key,
        &model,
        processed_prompt,
        reasoning_effort,
        reasoning,
    )
    .await
    {
        Ok(Some(content)) => {
            let content = strip_invisible_chars(&content);
            debug!(
                "LLM post-processing succeeded for provider '{}'. Output length: {} chars",
                provider.id,
                content.len()
            );
            Some(content)
        }
        Ok(None) => {
            error!("LLM API response has no content");
            None
        }
        Err(e) => {
            error!(
                "LLM post-processing failed for provider '{}': {}. Falling back to original transcription.",
                provider.id,
                e
            );
            None
        }
    }
}

async fn maybe_convert_chinese_variant(
    effective_language: &str,
    transcription: &str,
) -> Option<String> {
    // Gate on the language the model actually transcribed in (the effective
    // language), not the persisted intent. A leftover zh-Hans/zh-Hant intent
    // from a previously selected model must not run OpenCC S2T/T2S over output a
    // non-Chinese model produced — that would silently rewrite any shared CJK
    // characters (e.g. Japanese kanji) in the result.
    let is_simplified = effective_language == "zh-Hans";
    let is_traditional = effective_language == "zh-Hant";

    if !is_simplified && !is_traditional {
        debug!("effective language is not Simplified or Traditional Chinese; skipping conversion");
        return None;
    }

    debug!(
        "Starting Chinese variant conversion using OpenCC for language: {}",
        effective_language
    );

    // Use OpenCC to convert based on selected language
    let config = if is_simplified {
        // Convert Traditional Chinese to Simplified Chinese
        BuiltinConfig::Tw2sp
    } else {
        // Convert Simplified Chinese to Traditional Chinese
        BuiltinConfig::S2tw
    };

    match OpenCC::from_config(config) {
        Ok(converter) => {
            let converted = converter.convert(transcription);
            debug!(
                "OpenCC translation completed. Input length: {}, Output length: {}",
                transcription.len(),
                converted.len()
            );
            Some(converted)
        }
        Err(e) => {
            error!("Failed to initialize OpenCC converter: {}. Falling back to original transcription.", e);
            None
        }
    }
}

pub(crate) struct ProcessedTranscription {
    pub final_text: String,
    pub post_processed_text: Option<String>,
    pub post_process_prompt: Option<String>,
    /// Die Nachbearbeitung war verlangt und eingerichtet, lieferte aber nichts
    /// (Anbieterfehler, leere Antwort). Nicht gesetzt, wenn sie nur uebersprungen
    /// wurde (nicht verlangt oder nicht eingerichtet).
    pub post_process_failed: bool,
}

/// Siehe [`ProcessedTranscription::post_process_failed`].
fn post_process_failed(requested: bool, set_up: bool, delivered: bool) -> bool {
    requested && set_up && !delivered
}

/// Resolve the persisted language *intent* into the language the currently-loaded
/// model will actually use — the same capability-aware coercion the transcription
/// paths apply (see [`crate::managers::model::effective_language`]). Post-processing
/// resolves it independently so it agrees with the language the transcription ran
/// in, without threading a value through the pipeline.
fn resolve_effective_language(
    app: &AppHandle,
    settings: &AppSettings,
    ran_with: Option<&str>,
) -> String {
    let tm = app.state::<Arc<TranscriptionManager>>();
    let model_manager = app.state::<Arc<ModelManager>>();
    // `ran_with`: der Lauf rechnete mit einer eigenen Engine (genaues Modell,
    // lva#579); dann zaehlt deren Modell, nicht das gerade geladene Diktatmodell.
    let active_model = match ran_with {
        Some(id) => id.to_string(),
        None => tm
            .get_current_model()
            .unwrap_or_else(|| settings.selected_model.clone()),
    };
    match model_manager.get_model_info(&active_model) {
        Some(info) => crate::managers::model::effective_language(
            &settings.selected_language,
            &info.supported_languages,
            info.supports_language_detection,
        ),
        None => settings.selected_language.clone(),
    }
}

pub(crate) async fn process_transcription_output(
    app: &AppHandle,
    transcription: &str,
    post_process: bool,
) -> ProcessedTranscription {
    process_transcription_output_for_model(app, transcription, post_process, None).await
}

/// Wie [`process_transcription_output`]; `ran_with` nennt das Modell, mit dem die
/// Transkription tatsaechlich lief, wenn es nicht das geladene Diktatmodell war.
pub(crate) async fn process_transcription_output_for_model(
    app: &AppHandle,
    transcription: &str,
    post_process: bool,
    ran_with: Option<&str>,
) -> ProcessedTranscription {
    let settings = get_settings(app);
    let mut final_text = transcription.to_string();
    let mut post_processed_text: Option<String> = None;
    let mut post_process_prompt: Option<String> = None;

    // Resolve the language the transcription actually ran in (the persisted
    // intent coerced against the loaded model's capabilities) so OpenCC keys off
    // the effective language rather than a possibly-stale intent.
    let effective_language = resolve_effective_language(app, &settings, ran_with);
    if let Some(converted_text) =
        maybe_convert_chinese_variant(&effective_language, transcription).await
    {
        final_text = converted_text;
    }

    let mut failed = false;
    if post_process {
        let set_up = post_process_setup(
            &settings.for_function(crate::settings::FN_DICTATION_REFINE),
            &final_text,
        )
        .is_some();
        let result = post_process_transcription(&settings, &final_text).await;
        failed = post_process_failed(true, set_up, result.is_some());
        if let Some(processed_text) = result {
            post_processed_text = Some(processed_text.clone());
            final_text = processed_text;

            if let Some(prompt_id) = &settings.post_process_selected_prompt_id {
                if let Some(prompt) = settings
                    .post_process_prompts
                    .iter()
                    .find(|prompt| &prompt.id == prompt_id)
                {
                    post_process_prompt = Some(prompt.prompt.clone());
                }
            }
        }
    } else if final_text != transcription {
        post_processed_text = Some(final_text.clone());
    }

    ProcessedTranscription {
        final_text,
        post_processed_text,
        post_process_prompt,
        post_process_failed: failed,
    }
}

/// Shows the overlay for a starting recording. Sizing follows the advertised
/// model capability: a model that doesn't stream (or whose capability is not
/// known yet) gets the compact pill instead of an oversized live window.
fn show_start_overlay(app: &AppHandle, style: OverlayStyle, model_supports_streaming: bool) {
    match style {
        OverlayStyle::Live if model_supports_streaming => utils::show_streaming_overlay(app),
        OverlayStyle::Live | OverlayStyle::Minimal => show_recording_overlay(app),
        OverlayStyle::None => {} // show_overlay_state no-ops on None anyway
    }
}

impl ShortcutAction for TranscribeAction {
    fn start(&self, app: &AppHandle, binding_id: &str, _shortcut_str: &str) {
        let start_time = Instant::now();
        debug!("TranscribeAction::start called for binding: {}", binding_id);

        // A meeting recording owns the microphone, the overlay and the tray
        // state. Starting a dictation on top of it would cut both recordings
        // short, so the hotkey is refused with a visible notice instead.
        if let Some(recorder) =
            app.try_state::<Arc<crate::managers::meetings::recorder::MeetingRecorderManager>>()
        {
            if recorder.is_recording() {
                debug!("Dictation refused: a meeting recording is running");
                utils::show_transient_notice(app, "meetings.dictationBlocked");
                return;
            }
        }

        // Load model in the background
        let tm = app.state::<Arc<TranscriptionManager>>();
        let rm = app.state::<Arc<AudioRecordingManager>>();

        // Load ASR model and VAD model in parallel
        let kickoff_started = Instant::now();
        tm.initiate_model_load();
        let rm_clone = Arc::clone(&rm);
        std::thread::spawn(move || {
            if let Err(e) = rm_clone.preload_vad() {
                debug!("VAD pre-load failed: {}", e);
            }
        });
        let kickoff_elapsed = kickoff_started.elapsed();

        let binding_id = binding_id.to_string();
        let tray_started = Instant::now();
        change_tray_icon(app, TrayIconState::Recording);
        let tray_elapsed = tray_started.elapsed();

        // Get the microphone mode to determine audio feedback timing
        let plan_started = Instant::now();
        let settings = get_settings(app);
        let is_always_on = settings.always_on_microphone;

        let selected_model_info = app
            .state::<Arc<ModelManager>>()
            .get_model_info(&settings.selected_model);

        // Use the app-facing model capability as the single pre-recording source
        // for live streaming decisions. Unknown support is represented as false
        // until the model registry is updated by discovery or runtime load.
        let model_supports_streaming = selected_model_info
            .as_ref()
            .map(|m| m.supports_streaming)
            .unwrap_or(false);
        let vad_policy = if !settings.vad_enabled {
            VadPolicy::Disabled
        } else if model_supports_streaming {
            VadPolicy::Streaming
        } else {
            VadPolicy::Offline
        };
        if model_supports_streaming {
            tm.start_stream();
        }
        let plan_elapsed = plan_started.elapsed();

        // Everything above runs before capture can begin, so each span here is
        // added keypress->capture latency. The overlay is no longer part of it:
        // in on-demand mode it appears once audio really flows (see below), in
        // always-on mode right away.
        debug!(
            "start-path pre-recording steps: model_kickoff={:?} tray={:?} settings+stream_plan={:?}",
            kickoff_elapsed,
            tray_elapsed,
            plan_elapsed,
        );
        debug!("Microphone mode - always_on: {}", is_always_on);

        let mut recording_error: Option<String> = None;
        if is_always_on {
            show_start_overlay(app, settings.overlay_style, model_supports_streaming);
            // Always-on mode: Play audio feedback immediately, then apply mute after sound finishes
            debug!("Always-on mode: Playing audio feedback immediately");
            let rm_clone = Arc::clone(&rm);
            let app_clone = app.clone();
            // The blocking helper exits immediately if audio feedback is disabled,
            // so we can always reuse this thread to ensure mute happens right after playback.
            std::thread::spawn(move || {
                play_feedback_sound_blocking(&app_clone, SoundType::Start);
                rm_clone.apply_mute();
            });

            if let Err(e) = rm.try_start_recording_at(&binding_id, vad_policy, start_time) {
                debug!("Recording failed: {}", e);
                recording_error = Some(e);
            }
        } else {
            // On-demand mode: start capture first; overlay, start sound and mute
            // follow once the first audio chunk has actually been captured. A
            // freshly opened WASAPI stream delivers nothing for 200-600 ms, and
            // signalling "recording" before that invited the user to speak into
            // a gap. `ready_seq` is taken before the start so a chunk that
            // lands immediately is not missed.
            debug!("On-demand mode: Starting recording first, then audio feedback");
            let recording_start_time = Instant::now();
            let ready_seq = rm.capture_ready_seq();
            match rm.try_start_recording_at(&binding_id, vad_policy, start_time) {
                Ok(()) => {
                    debug!("Recording started in {:?}", recording_start_time.elapsed());
                    // Sentence mode: emit each sentence as the speaker pauses rather
                    // than pasting one block at the end. Armed here, after capture is
                    // confirmed, so a failed start never leaves a live segmenter.
                    if should_start_segmenter(settings.segment_injection, model_supports_streaming)
                    {
                        rm.segmenter.start(app.clone(), Arc::clone(&tm));
                    }
                    let app_clone = app.clone();
                    let rm_clone = Arc::clone(&rm);
                    let overlay_style = settings.overlay_style;
                    std::thread::spawn(move || {
                        let ready = rm_clone.wait_capture_ready(ready_seq, CAPTURE_READY_TIMEOUT);
                        debug!(
                            "capture ready={} {:?} after hotkey; showing overlay and start sound now",
                            ready,
                            start_time.elapsed()
                        );
                        // A very short press may already have stopped the
                        // recording; then neither overlay nor sound belong here.
                        if !rm_clone.is_recording() {
                            return;
                        }
                        show_start_overlay(&app_clone, overlay_style, model_supports_streaming);
                        // Helper handles disabled audio feedback by returning early, so we reuse it
                        // to keep mute sequencing consistent in every mode.
                        play_feedback_sound_blocking(&app_clone, SoundType::Start);
                        rm_clone.apply_mute();
                    });
                }
                Err(e) => {
                    debug!("Failed to start recording: {}", e);
                    recording_error = Some(e);
                }
            }
        }

        if recording_error.is_none() {
            // Dynamically register the cancel shortcut in a separate task to avoid deadlock
            shortcut::register_cancel_shortcut(app);
        } else {
            // Starting failed (for example due to blocked microphone permissions).
            // Revert UI state so we don't stay stuck in the recording overlay.
            tm.cancel_stream();
            rm.segmenter.cancel();
            utils::hide_recording_overlay(app);
            change_tray_icon(app, TrayIconState::Idle);
            if let Some(err) = recording_error {
                let error_type = if is_microphone_access_denied(&err) {
                    "microphone_permission_denied"
                } else if is_no_input_device_error(&err) {
                    "no_input_device"
                } else {
                    "unknown"
                };
                let _ = app.emit(
                    "recording-error",
                    RecordingErrorEvent {
                        error_type: error_type.to_string(),
                        detail: Some(err),
                    },
                );
            }
        }

        debug!(
            "TranscribeAction::start completed in {:?}",
            start_time.elapsed()
        );
    }

    fn stop(&self, app: &AppHandle, binding_id: &str, _shortcut_str: &str) {
        // Unregister the cancel shortcut when transcription stops
        shortcut::unregister_cancel_shortcut(app);

        let stop_time = Instant::now();
        debug!("TranscribeAction::stop called for binding: {}", binding_id);

        let ah = app.clone();
        let rm = Arc::clone(&app.state::<Arc<AudioRecordingManager>>());
        let tm = Arc::clone(&app.state::<Arc<TranscriptionManager>>());
        let hm = Arc::clone(&app.state::<Arc<HistoryManager>>());

        change_tray_icon(app, TrayIconState::Transcribing);
        // Stop should give immediate visual feedback. Live streaming can keep
        // the larger panel, but it still switches from listening to a working
        // spinner while the stream finalizes. Non-streaming paths use the
        // compact transcribing pill (None no-ops in show_*).
        let style = get_settings(app).overlay_style;
        // Capture this before finalizing the stream so every later working state
        // targets the same overlay that was shown for this transcription.
        let use_streaming_overlay = should_use_streaming_overlay(style, tm.is_streaming());
        if use_streaming_overlay {
            tm.emit_stream_working(StreamWorkKind::Transcribing);
        } else {
            show_transcribing_overlay(app);
        }

        // Unmute before playing audio feedback so the stop sound is audible
        rm.remove_mute();

        // Play audio feedback for recording stop
        play_feedback_sound(app, SoundType::Stop);

        let binding_id = binding_id.to_string(); // Clone binding_id for the async task
        let post_process = self.post_process;
        let cancel_generation = rm.cancel_generation();
        // The window the user was in when they stopped speaking. Captured here,
        // synchronously on the stop path, because transcription runs afterwards
        // and the foreground window can change meanwhile — pasting into
        // whatever happens to be focused later is exactly the silent data loss
        // this path must avoid.
        let paste_target = crate::paste_guard::capture_paste_target();
        // Which live-injection run this stop belongs to. Read here, not in the
        // task: a new dictation may start while this one is still finishing.
        let injection_run_id = tm.injection_run_id();

        tauri::async_runtime::spawn(async move {
            let _guard = FinishGuard(ah.clone());
            debug!(
                "Starting async transcription task for binding: {}",
                binding_id
            );

            let stop_recording_time = Instant::now();
            if let Some(samples) = rm.stop_recording(&binding_id, cancel_generation) {
                debug!(
                    "Recording stopped and samples retrieved in {:?}, sample count: {}",
                    stop_recording_time.elapsed(),
                    samples.len()
                );

                if rm.was_cancelled_since(cancel_generation) {
                    debug!("Transcription operation cancelled after recording stop");
                    tm.cancel_stream();
                    rm.segmenter.cancel();
                    utils::hide_recording_overlay(&ah);
                    change_tray_icon(&ah, TrayIconState::Idle);
                    return;
                }

                if samples.is_empty() {
                    debug!("Recording produced no audio samples; skipping persistence");
                    // Tear down any streaming worker so its channel doesn't leak
                    // and block the next start_stream.
                    tm.cancel_stream();
                    rm.segmenter.cancel();
                    utils::hide_recording_overlay(&ah);
                    change_tray_icon(&ah, TrayIconState::Idle);
                } else {
                    // Save WAV concurrently with transcription
                    let sample_count = samples.len();
                    let file_name = format!("handy-{}.wav", chrono::Utc::now().timestamp());
                    let wav_path = hm.recordings_dir().join(&file_name);
                    let wav_path_for_verify = wav_path.clone();
                    let samples_for_wav = samples.clone();
                    let wav_handle = tauri::async_runtime::spawn_blocking(move || {
                        crate::audio_toolkit::save_wav_file(&wav_path, &samples_for_wav)
                    });

                    // Transcribe concurrently with WAV save. If a live stream was
                    // running, finalize it and use its text (all audio was already
                    // fed to the stream); otherwise batch-transcribe the samples.
                    let transcription_time = Instant::now();

                    // The sentence segmenter owns non-streaming runs only. Streaming
                    // runs must always reach finalize, even when they already injected
                    // committed text, so buffered audio is flushed and the worker
                    // returns its engine.
                    let transcription_source =
                        TranscriptionSource::for_segmenter(rm.segmenter.is_running());
                    // Text a continuous-injection run kept out of the target
                    // window (focus moved, elevated target, failed paste).
                    let mut held = HeldOutcome::Nothing;
                    let transcription_result =
                        if transcription_source == TranscriptionSource::Segmenter {
                            let finished = rm.segmenter.finish(&ah, &tm);
                            debug!(
                                "Segment mode: {} segment(s) emitted, combined {} chars",
                                rm.segmenter.segments_emitted(),
                                finished.text.len()
                            );
                            if let Some(remainder) = finished.remainder {
                                held = HeldOutcome::Held(remainder);
                            }
                            Ok(finished.text)
                        } else {
                            match tm.finalize_stream() {
                                // A finalized stream with usable text wins. An empty result
                                // (no active stream, produced nothing, or a finalize error
                                // after the engine was returned) falls back to a full batch
                                // transcription of the same audio. A finalize timeout is
                                // surfaced instead — the worker may still hold the engine,
                                // so a batch fallback would contend with it.
                                Ok(Some(text)) if !text.trim().is_empty() => Ok(text),
                                Ok(_) => tm.transcribe(samples),
                                Err(err) => Err(err),
                            }
                        };
                    let suppress_final_paste =
                        should_suppress_final_paste(transcription_source, tm.stream_injected_any());
                    if transcription_source == TranscriptionSource::StreamOrBatch
                        && tm.stream_injected_any()
                    {
                        // Drains the injection queue first: every fragment of
                        // this run is inserted or buffered when this returns.
                        held = tm.take_held_stream_text(injection_run_id).await;
                    }

                    // Await WAV save and verify
                    let wav_saved = match wav_handle.await {
                        Ok(Ok(())) => {
                            match crate::audio_toolkit::verify_wav_file(
                                &wav_path_for_verify,
                                sample_count,
                            ) {
                                Ok(()) => true,
                                Err(e) => {
                                    error!("WAV verification failed: {}", e);
                                    false
                                }
                            }
                        }
                        Ok(Err(e)) => {
                            error!("Failed to save WAV file: {}", e);
                            false
                        }
                        Err(e) => {
                            error!("WAV save task panicked: {}", e);
                            false
                        }
                    };

                    if rm.was_cancelled_since(cancel_generation) {
                        debug!("Transcription operation cancelled before output handling");
                        utils::hide_recording_overlay(&ah);
                        change_tray_icon(&ah, TrayIconState::Idle);
                        return;
                    }

                    match transcription_result {
                        Ok(transcription) => {
                            // The transcript is the user's spoken content; a
                            // production build logs only its length. Content
                            // appears in debug builds alone.
                            #[cfg(debug_assertions)]
                            debug!(
                                "Transcription completed in {:?}: '{}'",
                                transcription_time.elapsed(),
                                transcription
                            );
                            #[cfg(not(debug_assertions))]
                            debug!(
                                "Transcription completed in {:?} ({} chars)",
                                transcription_time.elapsed(),
                                transcription.chars().count()
                            );

                            if suppress_final_paste {
                                let Some(()) = complete_unless_cancelled(
                                    tm.refine_final_injected_text(),
                                    || rm.was_cancelled_since(cancel_generation),
                                )
                                .await
                                else {
                                    debug!(
                                        "Transcription operation cancelled during final refinement"
                                    );
                                    utils::hide_recording_overlay(&ah);
                                    change_tray_icon(&ah, TrayIconState::Idle);
                                    return;
                                };
                            }

                            if post_process {
                                if use_streaming_overlay {
                                    tm.emit_stream_working(StreamWorkKind::Polishing);
                                } else {
                                    show_processing_overlay(&ah);
                                }
                            }
                            let Some(processed) = complete_unless_cancelled(
                                process_transcription_output(&ah, &transcription, post_process),
                                || rm.was_cancelled_since(cancel_generation),
                            )
                            .await
                            else {
                                debug!("Transcription operation cancelled during output handling");
                                utils::hide_recording_overlay(&ah);
                                change_tray_icon(&ah, TrayIconState::Idle);
                                return;
                            };

                            if rm.was_cancelled_since(cancel_generation) {
                                debug!("Transcription operation cancelled before paste");
                                utils::hide_recording_overlay(&ah);
                                change_tray_icon(&ah, TrayIconState::Idle);
                                return;
                            }

                            // Save to history if WAV was saved
                            if wav_saved {
                                if let Err(err) = hm.save_entry(
                                    file_name,
                                    transcription,
                                    post_process,
                                    processed.post_processed_text.clone(),
                                    processed.post_process_prompt.clone(),
                                ) {
                                    error!("Failed to save history entry: {}", err);
                                }
                            }

                            let has_held = !matches!(held, HeldOutcome::Nothing);
                            if processed.final_text.is_empty() && !has_held {
                                utils::hide_recording_overlay(&ah);
                                change_tray_icon(&ah, TrayIconState::Idle);
                            } else {
                                let ah_clone = ah.clone();
                                let paste_time = Instant::now();
                                let final_text = processed.final_text;
                                let rm_for_paste = Arc::clone(&rm);
                                ah.run_on_main_thread(move || {
                                    if rm_for_paste.was_cancelled_since(cancel_generation) {
                                        debug!("Transcription operation cancelled before paste");
                                        utils::hide_recording_overlay(&ah_clone);
                                        change_tray_icon(&ah_clone, TrayIconState::Idle);
                                        return;
                                    }

                                    if suppress_final_paste {
                                        // Streaming committed text or sentence-mode
                                        // segments already landed in the target app.
                                        // What the guard kept back is reported once,
                                        // and the notice then owns the overlay.
                                        debug!("Continuous injection: skipping final paste");
                                        if !finish_held_remainder(&ah_clone, held) {
                                            utils::hide_recording_overlay(&ah_clone);
                                        }
                                        change_tray_icon(&ah_clone, TrayIconState::Idle);
                                        return;
                                    }

                                    match crate::clipboard::paste_transcript_guarded(
                                        final_text,
                                        ah_clone.clone(),
                                        paste_target,
                                    ) {
                                        GuardedPasteOutcome::Pasted => debug!(
                                            "Text pasted successfully in {:?}",
                                            paste_time.elapsed()
                                        ),
                                        GuardedPasteOutcome::NothingToDo => {
                                            debug!("Paste method is None; nothing inserted")
                                        }
                                        GuardedPasteOutcome::Fallback(reason) => {
                                            // Not a crash and not silent: the
                                            // transcript is parked and the user
                                            // is told what happened.
                                            error!("Automatic paste not performed: {:?}", reason);
                                            // The overlay owns the visible
                                            // notice and hides itself again;
                                            // the toast only reaches the main
                                            // window when it happens to be open.
                                            announce_paste_fallback(&ah_clone, reason, false);
                                            change_tray_icon(&ah_clone, TrayIconState::Idle);
                                            return;
                                        }
                                    }
                                    utils::hide_recording_overlay(&ah_clone);
                                    change_tray_icon(&ah_clone, TrayIconState::Idle);
                                })
                                .unwrap_or_else(|e| {
                                    error!("Failed to run paste on main thread: {:?}", e);
                                    utils::hide_recording_overlay(&ah);
                                    change_tray_icon(&ah, TrayIconState::Idle);
                                });
                            }
                        }
                        Err(err) => {
                            if rm.was_cancelled_since(cancel_generation) {
                                debug!(
                                    "Transcription operation cancelled after transcription error"
                                );
                                utils::hide_recording_overlay(&ah);
                                change_tray_icon(&ah, TrayIconState::Idle);
                                return;
                            }

                            error!("Transcription failed: {}", err);
                            // Surface the failure to the UI (toast). The full
                            // message is also in handy.log via the line above.
                            let _ = ah.emit("transcription-error", err.to_string());
                            // Save entry with empty text so user can retry
                            if wav_saved {
                                if let Err(save_err) = hm.save_entry(
                                    file_name,
                                    String::new(),
                                    post_process,
                                    None,
                                    None,
                                ) {
                                    error!("Failed to save failed history entry: {}", save_err);
                                }
                            }
                            utils::hide_recording_overlay(&ah);
                            change_tray_icon(&ah, TrayIconState::Idle);
                        }
                    }
                }
            } else {
                debug!("No samples retrieved from recording stop");
                // Tear down any streaming worker so its channel doesn't leak.
                tm.cancel_stream();
                rm.segmenter.cancel();
                rm.segmenter.cancel();
                utils::hide_recording_overlay(&ah);
                change_tray_icon(&ah, TrayIconState::Idle);
            }
        });

        debug!(
            "TranscribeAction::stop completed in {:?}",
            stop_time.elapsed()
        );
    }
}

/// Zweiter Druck während des Sprechens = Stopp; in jeder anderen Phase ist
/// der Druck ein (neuer) Sprechauftrag.
pub(crate) fn speak_press_should_cancel(phase: crate::managers::tts::state::TtsPhase) -> bool {
    phase == crate::managers::tts::state::TtsPhase::Speaking
}

/// Liest die Zwischenablage über den lokalen Fish-Speech-Server vor (TP1).
struct SpeakClipboardAction;

impl ShortcutAction for SpeakClipboardAction {
    fn start(&self, app: &AppHandle, _binding_id: &str, _shortcut_str: &str) {
        let tts = Arc::clone(&app.state::<Arc<crate::managers::tts::TtsManager>>());
        let app = app.clone();
        if speak_press_should_cancel(tts.status().phase) {
            tts.cancel();
            return;
        }
        tauri::async_runtime::spawn(async move {
            use tauri_plugin_clipboard_manager::ClipboardExt;
            let text = match app.clipboard().read_text() {
                Ok(t) => t,
                Err(e) => {
                    warn!("speak_clipboard: clipboard read failed: {e}");
                    return;
                }
            };
            // speak_text sichert selbst: Cache-Offline-Pfad oder Serverstart.
            if let Err(e) = tts.speak_text(&text).await {
                // Kein Text im Log — nur der Fehlergrund.
                warn!("speak_clipboard: {e}");
            }
        });
    }

    fn stop(&self, _app: &AppHandle, _binding_id: &str, _shortcut_str: &str) {}
}

/// Ereignis an das Hauptfenster: das Tastenkuerzel „Hauptgespraech“ wurde gedrueckt.
pub const VOICE_CALL_HOTKEY_EVENT: &str = "voice-call-hotkey";

/// Hauptgespraech per Tastenkuerzel: startet oder beendet das Sprachgespraech im
/// festen Hauptgespraech. Das Gespraech selbst (Mikrofon, Erkennung, Stimme) laeuft
/// im Hauptfenster, auch wenn es verborgen ist; hier geht nur der Anstoss hin.
/// Kein Diktat: es wird nichts in ein Feld eingefuegt.
struct VoiceCallAction;

/// Zeitpunkt (ms seit Epoche) des letzten angenommenen Drucks auf „Hauptgespraech“.
static VOICE_CALL_LAST_PRESS_MS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

/// Kuerzer hintereinander gilt ein Druck als Tastenwiederholung und wird verworfen;
/// sonst schaltete gehaltenes Kuerzel das Gespraech an, aus, an …
const VOICE_CALL_REPEAT_MS: u64 = 600;

/// Rein: ist dieser Druck eine Wiederholung des letzten?
pub(crate) fn voice_call_is_repeat(last_ms: u64, now_ms: u64) -> bool {
    last_ms != 0 && now_ms.saturating_sub(last_ms) < VOICE_CALL_REPEAT_MS
}

/// Rein: Ein Kuerzel mit Strg+Alt kommt unter Windows auch von AltGr (= linke
/// Strg + rechte Alt). Ist die rechte Alt-Taste gedrueckt, tippt jemand ein
/// Zeichen (z. B. „@“, „€“) und meint kein Gespraech.
pub(crate) fn voice_call_is_altgr(shortcut: &str, right_alt_down: bool) -> bool {
    let parts: Vec<String> = shortcut
        .split('+')
        .map(|p| p.trim().to_ascii_lowercase())
        .collect();
    let has = |k: &str| {
        parts
            .iter()
            .any(|p| p == k || p.starts_with(&format!("{k}_")))
    };
    right_alt_down && has("ctrl") && has("alt")
}

#[cfg(target_os = "windows")]
fn right_alt_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_RMENU};
    (unsafe { GetAsyncKeyState(i32::from(VK_RMENU.0)) } as u16 & 0x8000) != 0
}

#[cfg(not(target_os = "windows"))]
fn right_alt_down() -> bool {
    false
}

impl ShortcutAction for VoiceCallAction {
    fn start(&self, app: &AppHandle, _binding_id: &str, shortcut_str: &str) {
        if voice_call_is_altgr(shortcut_str, right_alt_down()) {
            debug!("voice_call: AltGr erkannt, kein Gespraech");
            return;
        }
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let last_ms = VOICE_CALL_LAST_PRESS_MS.load(std::sync::atomic::Ordering::Acquire);
        if voice_call_is_repeat(last_ms, now_ms) {
            return;
        }
        VOICE_CALL_LAST_PRESS_MS.store(now_ms, std::sync::atomic::Ordering::Release);
        if let Err(e) = app.emit_to("main", VOICE_CALL_HOTKEY_EVENT, ()) {
            warn!("voice_call: Hauptfenster nicht erreichbar: {e}");
        }
    }

    fn stop(&self, _app: &AppHandle, _binding_id: &str, _shortcut_str: &str) {}
}

// Cancel Action
struct CancelAction;

impl ShortcutAction for CancelAction {
    fn start(&self, app: &AppHandle, _binding_id: &str, _shortcut_str: &str) {
        utils::cancel_current_operation(app);
    }

    fn stop(&self, _app: &AppHandle, _binding_id: &str, _shortcut_str: &str) {
        // Nothing to do on stop for cancel
    }
}

// Test Action
struct TestAction;

impl ShortcutAction for TestAction {
    fn start(&self, app: &AppHandle, binding_id: &str, shortcut_str: &str) {
        log::info!(
            "Shortcut ID '{}': Started - {} (App: {})", // Changed "Pressed" to "Started" for consistency
            binding_id,
            shortcut_str,
            app.package_info().name
        );
    }

    fn stop(&self, app: &AppHandle, binding_id: &str, shortcut_str: &str) {
        log::info!(
            "Shortcut ID '{}': Stopped - {} (App: {})", // Changed "Released" to "Stopped" for consistency
            binding_id,
            shortcut_str,
            app.package_info().name
        );
    }
}

// Static Action Map
pub static ACTION_MAP: Lazy<HashMap<String, Arc<dyn ShortcutAction>>> = Lazy::new(|| {
    let mut map = HashMap::new();
    map.insert(
        "transcribe".to_string(),
        Arc::new(TranscribeAction {
            post_process: false,
        }) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        "transcribe_with_post_process".to_string(),
        Arc::new(TranscribeAction { post_process: true }) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        "cancel".to_string(),
        Arc::new(CancelAction) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        "speak_clipboard".to_string(),
        Arc::new(SpeakClipboardAction) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        "voice_call".to_string(),
        Arc::new(VoiceCallAction) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        "test".to_string(),
        Arc::new(TestAction) as Arc<dyn ShortcutAction>,
    );
    map
});

#[cfg(test)]
mod tests {
    use super::{
        complete_unless_cancelled, is_blank_transcription, live_fallback_reason,
        paste_fallback_reason, should_start_segmenter, should_suppress_final_paste,
        should_use_streaming_overlay, TranscriptionSource, LOST_REMAINDER_REASON,
    };
    use crate::paste_guard::PasteFallback;
    use crate::settings::OverlayStyle;
    use std::future;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn a_skipped_post_processing_is_not_a_failed_one() {
        use super::{post_process_failed, post_process_setup};
        // Verlangt und eingerichtet, aber nichts geliefert: Fehler.
        assert!(post_process_failed(true, true, false));
        // Geliefert, nicht eingerichtet oder nicht verlangt: kein Fehler.
        assert!(!post_process_failed(true, true, true));
        assert!(!post_process_failed(true, false, false));
        assert!(!post_process_failed(false, true, false));

        // "Eingerichtet" haengt an Anbieter, Modell und Prompt, und am Text.
        let mut s = crate::settings::get_default_settings();
        s.post_process_selected_prompt_id = None;
        assert!(post_process_setup(&s, "Text").is_none(), "kein Prompt");
        let provider = s.post_process_providers[0].id.clone();
        s.post_process_provider_id = provider.clone();
        s.post_process_models.insert(provider, "modell".into());
        s.post_process_prompts = vec![crate::settings::LLMPrompt {
            id: "p".into(),
            name: "P".into(),
            prompt: "Bitte glaetten.".into(),
        }];
        s.post_process_selected_prompt_id = Some("p".into());
        let setup = post_process_setup(&s, "Text").expect("eingerichtet");
        assert_eq!(setup.model, "modell");
        assert_eq!(setup.prompt, "Bitte glaetten.");
        assert!(post_process_setup(&s, "   ").is_none(), "leerer Text");
        s.post_process_models.clear();
        assert!(post_process_setup(&s, "Text").is_none(), "kein Modell");
    }

    #[test]
    fn voice_call_ignores_key_repeat_but_not_a_later_press() {
        assert!(!super::voice_call_is_repeat(0, 1_000));
        assert!(super::voice_call_is_repeat(1_000, 1_300));
        assert!(!super::voice_call_is_repeat(1_000, 1_700));
    }

    #[test]
    fn voice_call_ignores_altgr_only_for_ctrl_alt_shortcuts() {
        assert!(super::voice_call_is_altgr("ctrl+alt+g", true));
        assert!(super::voice_call_is_altgr("ctrl_left+alt_right+g", true));
        assert!(!super::voice_call_is_altgr("ctrl+alt+g", false));
        assert!(!super::voice_call_is_altgr("ctrl+shift+g", true));
    }

    #[test]
    fn blank_transcription_is_detected() {
        assert!(is_blank_transcription(""));
        assert!(is_blank_transcription("   "));
        assert!(is_blank_transcription("\t\n  \r\n"));
    }

    #[test]
    fn non_blank_transcription_is_kept() {
        assert!(!is_blank_transcription("hello"));
        assert!(!is_blank_transcription("  hello  "));
    }

    #[test]
    fn completed_operation_returns_its_output() {
        let result = tauri::async_runtime::block_on(complete_unless_cancelled(
            future::ready("done"),
            || false,
        ));

        assert_eq!(result, Some("done"));
    }

    #[test]
    fn pending_operation_stops_after_cancellation() {
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancelled_for_thread = Arc::clone(&cancelled);
        let cancel_thread = thread::spawn(move || {
            thread::sleep(Duration::from_millis(10));
            cancelled_for_thread.store(true, Ordering::Release);
        });

        let result = tauri::async_runtime::block_on(complete_unless_cancelled(
            future::pending::<()>(),
            || cancelled.load(Ordering::Acquire),
        ));

        cancel_thread.join().unwrap();
        assert_eq!(result, None);
    }

    #[test]
    fn live_overlay_uses_streaming_states_only_for_streaming_models() {
        assert!(should_use_streaming_overlay(OverlayStyle::Live, true));
        assert!(!should_use_streaming_overlay(OverlayStyle::Live, false));
        assert!(!should_use_streaming_overlay(OverlayStyle::Minimal, true));
        assert!(!should_use_streaming_overlay(OverlayStyle::None, true));
    }

    #[test]
    fn streamed_injection_suppresses_only_the_final_paste() {
        let source = TranscriptionSource::for_segmenter(false);

        assert_eq!(source, TranscriptionSource::StreamOrBatch);
        assert!(!should_suppress_final_paste(source, false));
        assert!(should_suppress_final_paste(source, true));
        assert!(should_suppress_final_paste(
            TranscriptionSource::Segmenter,
            false
        ));
    }

    #[test]
    fn streaming_models_do_not_start_the_batch_segmenter() {
        assert!(should_start_segmenter(true, false));
        assert!(!should_start_segmenter(true, true));
        assert!(!should_start_segmenter(false, false));
    }

    #[test]
    fn speak_clipboard_press_toggles_between_speak_and_cancel() {
        use crate::managers::tts::state::TtsPhase;
        assert!(super::speak_press_should_cancel(TtsPhase::Speaking));
        assert!(!super::speak_press_should_cancel(TtsPhase::Ready));
        assert!(!super::speak_press_should_cancel(TtsPhase::Stopped));
        assert!(
            !super::speak_press_should_cancel(TtsPhase::Starting),
            "Start nicht abwürgen"
        );
    }

    /// Each fallback reason must reach the UI as its own key, otherwise two
    /// different failures would produce the same (then wrong) advice.
    #[test]
    fn every_paste_fallback_reason_has_a_distinct_event_key() {
        let reasons = [
            PasteFallback::NoTarget,
            PasteFallback::FocusChanged,
            PasteFallback::FocusChangedDuringPaste,
            PasteFallback::TargetElevated,
            PasteFallback::InjectionFailed,
            PasteFallback::AccessibilityDenied,
            PasteFallback::ClipboardUnverified,
        ];
        let keys: Vec<&str> = reasons.iter().copied().map(paste_fallback_reason).collect();

        let mut unique = keys.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), keys.len(), "duplicate keys in {keys:?}");
        assert!(keys.iter().all(|key| !key.is_empty()));
    }

    const ALL_REASONS: [PasteFallback; 7] = [
        PasteFallback::NoTarget,
        PasteFallback::FocusChanged,
        PasteFallback::FocusChangedDuringPaste,
        PasteFallback::TargetElevated,
        PasteFallback::InjectionFailed,
        PasteFallback::AccessibilityDenied,
        PasteFallback::ClipboardUnverified,
    ];

    /// Continuous runs reuse the batch keys except where the batch wording
    /// ("when the recording stopped", "while transcribing") would be wrong.
    #[test]
    fn live_runs_have_their_own_wording_for_target_and_focus_only() {
        assert_eq!(
            live_fallback_reason(PasteFallback::NoTarget),
            "live_no_target"
        );
        assert_eq!(
            live_fallback_reason(PasteFallback::FocusChanged),
            "live_focus_changed"
        );
        for reason in ALL_REASONS {
            if !matches!(
                reason,
                PasteFallback::NoTarget | PasteFallback::FocusChanged
            ) {
                assert_eq!(live_fallback_reason(reason), paste_fallback_reason(reason));
            }
        }
    }

    #[test]
    fn an_unreachable_remainder_is_announced_as_history_only() {
        // The worker could not hand the text over, so the clipboard never got
        // it: the notice must point at the history, not claim the clipboard.
        assert!(!LOST_REMAINDER_REASON.transcript_in_clipboard());
    }

    /// The overlay and the toast fall back to the "injection failed" advice for
    /// an unknown key, which would be wrong advice for the notice they replace.
    #[test]
    fn every_notice_key_is_translated_in_german_and_english() {
        for lang in ["de", "en"] {
            let path = format!(
                "{}/../src/i18n/locales/{lang}/translation.json",
                env!("CARGO_MANIFEST_DIR")
            );
            let json: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&path).expect("translation file"))
                    .expect("valid json");
            let notice = &json["overlay"]["notice"];
            for reason in ALL_REASONS {
                for key in [paste_fallback_reason(reason), live_fallback_reason(reason)] {
                    assert!(
                        notice["reason"][key].is_string(),
                        "{lang}: overlay.notice.reason.{key} missing"
                    );
                }
            }
            for key in ["titlePartial", "partialInClipboard", "partialInHistory"] {
                assert!(
                    notice[key].is_string(),
                    "{lang}: overlay.notice.{key} missing"
                );
            }
        }
    }
}
