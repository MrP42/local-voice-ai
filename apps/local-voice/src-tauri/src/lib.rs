mod actions;
mod agent; // C1 (Goal Lokaler Agent)
pub mod agent_bridge; // A7
mod altprotokolle; // lva#1412: nach alten Protokollen fragen, nur Bestätigtes löschen
#[allow(dead_code)] // reine Helfer teils nur in Tests und Folgepaketen (P3/P4)
mod app_context; // Globaler Sprachassistent: Abrufindex über alle Inhalte
mod appdata_migration;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod apple_intelligence;
mod assistent; // ADR-0028 A2: Einstufung, Ansagen, Messung (wai-assistent)
mod audio_feedback;
mod bindings_stabil; // lva#1217: stabile bindings.ts
pub mod audio_toolkit;
mod background_activity; // lva#806 P1a
mod beenden; // lva#1360: erst sichern, dann beenden
mod book_ai; // lva#181: KI-Funktionen im Buch-Reader

/// Eval-Tor des Buch-Gesprächs (lva#324); Kern des Examples `book_talk_eval`.
pub mod book_talk_eval {
    pub use crate::book_ai::talk::adapter::*;
    pub use crate::book_ai::talk::eval::*;
}
mod ablage; // lva#407 D1, lva#408 D2: Dokumentenablage (Epic #395)
pub mod aufbereitung; // lva#659: Fassungsmodell der Textaufbereitung
mod books;
mod buch_dateien; // lva#365 P3: Notizen, Anhänge, Transkript im Buch-Ordner (Kern)
mod catalog;
pub mod cli;
mod clipboard;
mod commands;
#[cfg(windows)]
mod context_menu;
mod conversations; // U3: Sprachgespräche dauerhaft speichern
mod cover_art; // Eingebettete Cover aus Hörbuch-Dateien
pub mod deep_link; // TF3 (lva#845)
mod ebook; // lva#149: EPUB-Import, PDF-Reflow
mod helpers;
mod hoersync_live; // Hörbuch-Sync Stufe 2: Live-Abgleich
mod input;
mod isbn; // lva#149: Buchdaten per ISBN aus Open Library
mod keep_awake; // Vorlesen: Bildschirm wach halten (Sonnen-Knopf)
mod kindausgabe; // Ausgabe von Hilfsprozessen: nur im Arbeitsspeicher, ins Protokoll nur Kürzel
mod konto; // ADR-0024 Paket 1: Suite-Profil (lokal)
mod library; // lva#152: Bibliothek für Bücher und Hörbücher
mod library_export; // lva#236: Fassungen einzeln exportieren (EPUB, PDF, Word, M4B, MP3)
mod library_layout; // lva#365 P2a: Buch-Ordner-Ablage (Kern ohne Tauri)
mod opds;
mod live_uebersetzung; // lva#1158 Ü1: gemeinsamer, noch unverdrahteter Live-Kern
mod llm_client;
mod llm_keys;
mod llm_versand; // lva#604: Versandvertrag für Modellaufrufe (Infrastruktur, TP1)
mod local_update;
pub mod live_stand; // I4 (lva#1139): reiner Stand-Vertrag, keine Tauri-Befehle
mod update_gate;
mod update_install;
mod update_vermerk; // lva#941: SemVer-Vergleich und Vermerk-Zugriffe ohne Tauri
mod managers;
pub mod mcp; // M6-P6e
mod media;
mod media_translation; // lva#620 V1a: reine Logik der Live-Übersetzung (Fenster-Planer, Sätze, Cache, Ereignisse)
mod meeting_prompt; // M5-P5b
mod memory_guard;
mod model_lifecycle;
mod netz; // lva#573: Proxy wie Windows, verständliche Netzfehler
mod overlay;
mod paste_guard;
mod paste_session;
mod pdf_text; // lva#149: PDF-Zeilen mit Schriftgröße und Lesezeichen
pub mod portable;
pub mod portable_parts;
mod process_guard;
#[cfg(windows)]
mod prozessliste;
mod text_aufbereiten; // lva#658: Struktur und Format von Text
/// lva#408 D2: Einstieg des Extraktor-Unterprozesses (`lva-extrakt <pfad> <sha256> <typ>` bzw.
/// `local-voice-ai --lva-extrakt …`). Liefert den Exitcode.
pub fn lva_extrakt_main(args: &[String]) -> i32 {
    ablage::extrakt::haupt(args)
}
#[cfg(windows)]
mod sitzungsende; // lva#1356: Protokoll beim Abmelden abschließen
mod protokolle_aufraeumen; // lva#1356: eigene Protokolle, fünf vollständige bleiben
mod protokolldatei; // Protokoll: was darin steht, eine Datei je Lauf
mod projekte; // ADR-0026 PR-7: Suite-Projekte und Recherche
pub mod provision;
pub mod richtlinie; // lva#882: unveraenderliches Firmenprofil
mod refinement;
mod reader_live; // lva#782 A1: satzweise Live-Übersetzung beim Lesen
pub mod segmenter;
pub mod selftest;
mod settings;
mod shortcut;
mod signal_handle;
mod speech_learning; // Stufe 3: Lernen aus Korrekturen, Einrichtung durch Vorlesen
pub mod sprachdienst; // ADR-0021 S2
mod summarizer;
mod sync;
mod tagging;
#[cfg(test)]
mod testlog; // gemeinsamer Log-Fänger der Tests
mod transcription_coordinator;
mod translator;
mod tray;
mod tray_i18n;
mod tts_cli; // P3b (Goal tts-provider)
mod utils;
mod voice_call; // Sprachgespräch mit der KI
mod webview_args; // lva#1314: gleiche WebView2-Argumente für alle Fenster
mod webview_start; // lva#1318: Hauptfenster nach dem Update sicher öffnen

pub use cli::CliArgs;
// Ohne cfg-Gate: `export_bindings` (headless Export) braucht die Typen auch im
// Release-Build; sonst bricht `tauri build` ab (E0433).
use specta_typescript::{BigIntExportBehavior, Typescript};
use tauri_specta::{collect_commands, collect_events, Builder};

use env_filter::Builder as EnvFilterBuilder;
use managers::audio::AudioRecordingManager;
use managers::history::HistoryManager;
use managers::model::ModelManager;
use managers::transcription::TranscriptionManager;
#[cfg(unix)]
use signal_hook::consts::{SIGUSR1, SIGUSR2};
#[cfg(unix)]
use signal_hook::iterator::Signals;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;
use tauri::image::Image;
pub use transcription_coordinator::TranscriptionCoordinator;

use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Listener, Manager};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_log::{Builder as LogBuilder, Target, TargetKind};

use crate::settings::get_settings;

// Global atomic to store the file log level filter
// We use u8 to store the log::LevelFilter as a number
pub static FILE_LOG_LEVEL: AtomicU8 = AtomicU8::new(log::LevelFilter::Debug as u8);

/// When `true`, log records are also forwarded to the webview via the
/// `log://log` event for the debug panel's live log viewer. Gated on debug
/// mode — the live log viewer is its only consumer and only exists in debug
/// mode — so normal runs never broadcast log records (which can include file
/// paths or transcribed text) onto the frontend event bus. Synced at startup
/// and whenever debug mode is toggled (see `shortcut::change_debug_mode_setting`).
pub static WEBVIEW_LOG_STREAMING: AtomicBool = AtomicBool::new(false);

fn level_filter_from_u8(value: u8) -> log::LevelFilter {
    match value {
        0 => log::LevelFilter::Off,
        1 => log::LevelFilter::Error,
        2 => log::LevelFilter::Warn,
        3 => log::LevelFilter::Info,
        4 => log::LevelFilter::Debug,
        5 => log::LevelFilter::Trace,
        _ => log::LevelFilter::Trace,
    }
}

fn build_console_filter() -> env_filter::Filter {
    let mut builder = EnvFilterBuilder::new();

    match std::env::var("RUST_LOG") {
        Ok(spec) if !spec.trim().is_empty() => {
            if builder.try_parse(&spec).is_err() {
                log::warn!(
                    "Ignoring invalid RUST_LOG value. Falling back to info-level console logging"
                );
                builder.filter_level(log::LevelFilter::Info);
            }
        }
        _ => {
            builder.filter_level(log::LevelFilter::Info);
        }
    }

    builder.build()
}

/// Whether the main window has been placed on screen yet. The builder's
/// `.center()` does not survive to first paint — measured: the window came up
/// 1499 px off centre — so it is re-applied here, where the final size is
/// known. Only once: after that the position is the user's business.
static MAIN_WINDOW_PLACED: AtomicBool = AtomicBool::new(false);

/// Put the window in the middle of the primary monitor.
///
/// Computed rather than delegated: both `WebviewWindowBuilder::center()` and
/// `WebviewWindow::center()` left the window 1489 px off centre on this
/// two-monitor setup (primary 3840x2160 at 0,0 plus a portrait screen to its
/// right). Physical pixels throughout, so DPI scaling cannot skew it.
fn centre_on_primary_monitor(window: &tauri::WebviewWindow) {
    let Ok(Some(monitor)) = window.primary_monitor() else {
        log::warn!("No primary monitor reported; leaving the window where it is");
        return;
    };
    let Ok(size) = window.outer_size() else {
        log::warn!("Could not read the window size; leaving it where it is");
        return;
    };
    let screen = monitor.size();
    let origin = monitor.position();
    let x = origin.x + (screen.width as i32 - size.width as i32) / 2;
    let y = origin.y + (screen.height as i32 - size.height as i32) / 2;
    if let Err(e) = window.set_position(tauri::PhysicalPosition::new(x, y)) {
        log::warn!("Could not centre the main window: {}", e);
    }
}

fn show_main_window(app: &AppHandle) {
    if let Some(main_window) = app.get_webview_window("main") {
        if !MAIN_WINDOW_PLACED.swap(true, Ordering::AcqRel) {
            centre_on_primary_monitor(&main_window);
        }
        if let Err(e) = main_window.unminimize() {
            log::error!("Failed to unminimize webview window: {}", e);
        }
        if let Err(e) = main_window.show() {
            log::error!("Failed to show webview window: {}", e);
        }
        if let Err(e) = main_window.set_focus() {
            log::error!("Failed to focus webview window: {}", e);
        }
        #[cfg(target_os = "macos")]
        {
            if let Err(e) = app.set_activation_policy(tauri::ActivationPolicy::Regular) {
                log::error!("Failed to set activation policy to Regular: {}", e);
            }
        }
        return;
    }

    let webview_labels = app.webview_windows().keys().cloned().collect::<Vec<_>>();
    log::error!(
        "Main window not found. Webview labels: {:?}",
        webview_labels
    );
}

#[allow(unused_variables)]
fn should_force_show_permissions_window(app: &AppHandle) -> bool {
    #[cfg(target_os = "windows")]
    {
        let model_manager = app.state::<Arc<ModelManager>>();
        let has_downloaded_models = model_manager
            .get_available_models()
            .iter()
            .any(|model| model.is_downloaded);

        if !has_downloaded_models {
            return false;
        }

        let status = commands::audio::get_windows_microphone_permission_status();
        if status.supported && status.overall_access == commands::audio::PermissionAccess::Denied {
            log::info!(
                "Windows microphone permissions are denied; forcing main window visible for onboarding"
            );
            return true;
        }
    }

    false
}

fn initialize_core_logic(app_handle: &AppHandle) {
    // lva#365 P2a: ein offenes Journal der Buch-Ordner-Ablage auflösen, bevor
    // irgendetwas die Bibliothek oder die Seiten liest (Sync, Abrufindex,
    // Oberfläche). Hält bei Doppelung oder Fehlen an und verschiebt nichts.
    commands::library_layout::start_hook(app_handle);

    // Note: Enigo (keyboard/mouse simulation) is NOT initialized here.
    // The frontend is responsible for calling the `initialize_enigo` command
    // after onboarding completes. This avoids triggering permission dialogs
    // on macOS before the user is ready.

    // Initialize the managers. The audio recorder receives the streaming router
    // explicitly, so always-on microphone startup can wire live-preview frames
    // even before Tauri state is populated.
    let model_manager =
        Arc::new(ModelManager::new(app_handle).expect("Failed to initialize model manager"));
    let transcription_manager = Arc::new(
        TranscriptionManager::new(app_handle, model_manager.clone())
            .expect("Failed to initialize transcription manager"),
    );
    let recording_manager = Arc::new(
        AudioRecordingManager::new(app_handle, transcription_manager.stream_router())
            .expect("Failed to initialize recording manager"),
    );
    let history_manager =
        Arc::new(HistoryManager::new(app_handle).expect("Failed to initialize history manager"));
    let tts_manager = managers::tts::TtsManager::new(app_handle);
    // Piper-Katalog: Laufzeit- und Stimmen-Downloads (Paket B-E3). Getrennt
    // vom eigentlichen TtsManager (parallele Pakete bauen die Piper-Engine
    // selbst) — dieser Manager kennt nur Katalog + Downloads.
    let tts_model_manager = Arc::new(
        managers::tts::models::TtsModelManager::new(app_handle)
            .expect("Failed to initialize Piper model manager"),
    );
    // Lokales Sprachmodell: Laufzeit-Downloads + Serverprozess. Als globale
    // Zugriffe hinterlegt, weil `llm_client` keinen AppHandle hat, den
    // Server aber vor der ersten Anfrage starten koennen muss.
    let llm_runtime = Arc::new(
        managers::llm::LlmRuntimeManager::new(app_handle)
            .expect("Failed to initialize LLM runtime manager"),
    );
    // lva#573: eigener Download-Proxy aus den Einstellungen.
    netz::proxy::setze_eigenen(settings::get_settings(app_handle).download_proxy.as_deref());
    llm_runtime.set_model_dirs(settings::get_settings(app_handle).llm_model_dirs);
    let llm_server = Arc::new(managers::llm::LocalLlmServer::new());
    managers::llm::install_globals(llm_runtime.clone(), llm_server.clone());
    // Ablage D6: Modellordner und Schalter der semantischen Suche (das Modell lädt erst bei Bedarf).
    ablage::befehle::semantik_einrichten(app_handle);
    // Ablage D7: Dateibeobachter der verknüpften Ordner gleich beim Start (nur, wenn es welche gibt).
    ablage::befehle::beobachter_einrichten(app_handle);
    // Speicherwächter: faellt der freie RAM unter die Notgrenze, stoppt die
    // App ihre eigenen Server (fish-speech, llama-server), bevor Windows in
    // die Auslagerung kippt und unbedienbar wird (Ausfall 15.09.2026).
    {
        let tts = tts_manager.clone();
        let llm = llm_server.clone();
        let notify = app_handle.clone();
        process_guard::spawn_memory_watchdog(move |free_mb| {
            tts.stop_server();
            llm.stop();
            // M4-P4b: auch der zweite llama-server (Embedding-Modus).
            managers::llm::stop_embedding();
            log::error!("memory watchdog stopped TTS and LLM servers at {free_mb} MB free");
            crate::utils::show_transient_notice(&notify, "guard.memoryLow");
        });
    }
    // Leerlauf-Stopp des lokalen Chat-Modells: nach "Schliessen" lebt die App
    // im Infobereich weiter; ohne diesen Waechter bliebe das Modell bis zum
    // Beenden im RAM/VRAM. Grenze = "Modelle entladen nach" (mind. 2 Min.).
    {
        let notify = app_handle.clone();
        std::thread::Builder::new()
            .name("llm-idle-watch".into())
            .spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_secs(30));
                let limit = managers::llm::local_idle_limit(
                    get_settings(&notify).model_unload_timeout.to_seconds(),
                );
                tauri::async_runtime::block_on(managers::llm::stop_local_if_idle(limit));
            })
            .expect("llm idle watch thread");
    }
    // Verbrauchs-Ledger: jeder Sprachmodell-Aufruf wird gebucht. Global aus
    // demselben Grund wie der Server: `llm_client` bucht ohne AppHandle.
    let usage_ledger = Arc::new(
        managers::usage::UsageLedger::new(app_handle).expect("Failed to initialize usage ledger"),
    );
    let settings_handle = app_handle.clone();
    managers::usage::install_globals(
        usage_ledger.clone(),
        Arc::new(move || settings::get_settings(&settings_handle)),
    );
    // M5-P5b: Zustand des Hinweisfensters (auch ohne Store verwaltet: die Befehle
    // des Fensters brauchen ihn).
    app_handle.manage(meeting_prompt::MeetingPromptState::default());
    // Die Codex-CLI wird von der App nie aktualisiert (lva#745);
    // der Aufruf setzt nur den Hinweis-Kanal.
    managers::llm::cli_update::init(app_handle.clone());
    // Meetings (M8): the store is shared by recorder and commands. A store
    // that fails to open must not take the whole app down — dictation and TTS
    // work without it, so meetings degrade to "unavailable" instead.
    let meeting_store = match managers::meetings::store::MeetingStore::new(app_handle) {
        Ok(store) => {
            // G9a-2: Richtlinienspiegel fuer KI-Clients abgleichen (Codex #583 Fixrunde 2).
            if let Err(_) = store.ki_richtlinie_setzen(
                &managers::meetings::ki_freigabe::Richtlinie::aus_einstellungen(
                    &settings::get_settings(app_handle),
                ),
            ) {
                log::error!("Richtlinienspiegel fuer KI-Clients nicht geschrieben");
            }
            let store = Arc::new(store);
            // lva#601: produktive Freigabequelle fuer den Versandvertrag (ohne sie bleibt jeder
            // Cloud-Versand mit Besprechungsinhalt gesperrt).
            match portable::resolve_app_data(app_handle, settings::SETTINGS_STORE_PATH) {
                Ok(pfad) => {
                    llm_versand::pruefer::installieren(llm_versand::AppFreigabeQuelle::neu(
                        pfad,
                        Arc::clone(&store),
                    ));
                }
                Err(_) => log::error!("Freigabequelle fuer den Versand nicht installiert"),
            }
            Some(store)
        }
        Err(e) => {
            log::error!(
                "Failed to initialize meetings store: {}",
                managers::meetings::queue::database_error_class(&e)
            );
            None
        }
    };

    // Initialize the transcribe-cpp native backend (logging + backend module
    // registration) once, before any whisper model is loaded.
    managers::transcription::init_transcribe_backend();

    // Apply accelerator preferences before any model loads
    managers::transcription::apply_accelerator_settings(app_handle);

    // Add managers to Tauri's managed state
    app_handle.manage(recording_manager.clone());
    app_handle.manage(voice_call::schnittstellen::zustand::gemeinsam());
    app_handle.manage(Arc::new(voice_call::vad::VadSessions::default()));
    app_handle.manage(Arc::new(commands::bild::BildAuftraege::default()));
    app_handle.manage(Arc::new(
        media_translation::befehle::SitzungsVerwalter::default(),
    ));
    app_handle.manage(model_manager.clone());
    app_handle.manage(transcription_manager.clone());
    app_handle.manage(history_manager.clone());
    app_handle.manage(tts_manager);
    // Phonon mit Anton als Vorgabestimme, wenn Phonon schon freigegeben und eingerichtet ist
    // (einmalig; auch für bestehende Installationen).
    commands::tts_providers::spawn_default_voice(app_handle);
    app_handle.manage(tts_model_manager);
    app_handle.manage(llm_runtime);
    app_handle.manage(llm_server);
    app_handle.manage(usage_ledger);
    // U3: Gesprächsverlauf. Ein Speicher, der nicht aufgeht, nimmt die App nicht
    // mit: die Befehle melden dann „nicht verfügbar“.
    match conversations::store::ConversationStore::new(app_handle) {
        Ok(store) => {
            app_handle.manage(Arc::new(store));
        }
        Err(e) => log::error!(
            "Failed to initialize conversations store: {}",
            managers::meetings::queue::database_error_class(&e)
        ),
    }
    // Stufe 3: Lernspeicher der Spracherkennung. Fehlt er, melden die Befehle „nicht verfügbar“.
    match speech_learning::open_store(app_handle) {
        Ok(store) => {
            app_handle.manage(Arc::new(store));
        }
        Err(e) => log::error!(
            "Failed to initialize speech learning store: {}",
            managers::meetings::queue::database_error_class(&e)
        ),
    }
    app_handle.manage(commands::tts::AutoTagRun::default());
    app_handle.manage(Arc::new(reader_live::LiveState::default()));
    app_handle.manage(commands::tts::BuilderRun::default());
    // Geraete-Sync: Status-Objekt fuer die Oberflaeche; die Schleife startet
    // nach dem Setup und laeuft nur, wenn sync.json existiert.
    app_handle.manage(sync::SyncEngine::default());
    app_handle.manage(sync::pairing::PairingState::default());
    sync::start(app_handle.clone());
    // ADR-0024: gemeinsamer Kontospeicher der Suite (nur lokales Profil).
    konto::init(app_handle);
    // ADR-0026 PR-7: Suite-Projekte und Recherche (Dateien oeffnen beim ersten Gebrauch).
    app_handle.manage(projekte::zustand::ProjekteZustand::neu(app_handle.clone()));
    projekte::versandschutz::installieren(app_handle);
    app_handle.manage(tokio::sync::Mutex::new(opds::Opds::default()));
    projekte::zustand::pflege_starten(app_handle);
    app_handle.manage(tray::CurrentTrayIconState::new());

    // Entwuerfe des Stimmen-Baukastens aelter als 30 Tage entfernen:
    // Kandidaten-WAVs sind gross, und ein vergessener Entwurf haelt
    // sonst dauerhaft Platz. Best effort — ein Fehler hier darf den
    // Start nicht aufhalten.
    {
        let fish_dir =
            std::path::PathBuf::from(crate::settings::get_settings(app_handle).tts_fish_dir);
        let removed = crate::managers::tts::builder::prune_drafts(&fish_dir, 30);
        if removed > 0 {
            log::info!("Baukasten: {removed} alte Entwuerfe entfernt");
        }
    }

    // U8: "Mein Name" gilt ab dem ersten Bild; die Person dazu ist idempotent da.
    let own_name = crate::settings::get_settings(app_handle).meeting_self_name;
    managers::meetings::speakers::set_self_name(own_name.as_deref());
    if let (Some(store), Some(name)) = (&meeting_store, own_name.as_deref()) {
        if store.set_self_person(Some(name), Some(name)).is_err() {
            log::warn!("meetings: own person not prepared");
        }
    }

    if let Some(store) = meeting_store {
        let recorder = Arc::new(managers::meetings::recorder::MeetingRecorderManager::new(
            app_handle,
            store.clone(),
            transcription_manager.clone(),
        ));
        // U7: die Import-Warteschlange zuerst wiederherstellen: ein Import, der
        // beim Absturz noch vor dem ersten Audio lag, wartet wieder (und ist dann
        // keine Waise); einer mit Audio geht an die Wiederherstellung unten.
        match store.queue_recover() {
            Ok(report) if report != Default::default() => log::info!(
                "meetings: import queue recovered: {} requeued, {} handed to recovery, {} dropped",
                report.requeued.len(),
                report.handed_to_recovery.len(),
                report.dropped
            ),
            Ok(_) => {}
            Err(_) => log::warn!("meetings: import queue recovery failed"),
        }
        // A meeting still marked 'recording' means the app died mid recording:
        // repair the WAV headers and hand the meeting back as 'ready'.
        // #1219: before recovery opens any audio, then also while the app stays open.
        managers::meetings::retention::start(app_handle, &store);
        recorder.recover_orphans();
        // Mehrere Audiodateien: Gruppen, deren Teile schon fertig sind, zusammenfuehren.
        managers::meetings::parts::resume_pending_later(app_handle.clone(), store.clone());
        let index_store = store.clone(); // M4-P4b
        let calendar_store = store.clone(); // M5-P5b
        let workflow_store = store.clone(); // B2
                                            // A7: Agentenbruecke (Named Pipe, nur aktueller Benutzer). A8: die Werkzeuge der App
                                            // (Datei transkribieren, YouTube-Quelle, Vorlesen, Aufnahme, Sessions) sind die Handler;
                                            // sie loesen Warteschlange, Recorder und Sprachausgabe erst beim Aufruf auf. Eine neue
                                            // Freigabe fuer `start_recording` zeigt sofort die Bitte um Einwilligung (dasselbe
                                            // Hinweisfenster wie bei den Ablaeufen); alles andere entscheidet der Nutzer auf der
                                            // Seite Integrationen.
        let agent_tools: Arc<dyn agent_bridge::catalog::ToolHandler> =
            Arc::new(agent_bridge::tools::AppTools::new(
                store.clone(),
                Arc::new(agent_bridge::tools::app_host::AppHost::new(app_handle)),
            ));
        let approval_app = app_handle.clone();
        let approval_notifier: agent_bridge::bridge::ApprovalNotifier = Arc::new(move |tool| {
            if tool == managers::workflows::consent::AGENT_START_TOOL {
                if let Some(hub) =
                    approval_app.try_state::<Arc<managers::workflows::hub::WorkflowHub>>()
                {
                    hub.show_pending_consents(chrono::Utc::now().timestamp_millis());
                }
            }
        });
        app_handle.manage(agent_bridge::runtime::start_for_app_with(
            store.clone(),
            vec![agent_tools],
            Some(approval_notifier),
        ));
        // ADR-0021 S2: Sprachdienst (Opt-in, standardmaessig aus).
        app_handle.manage(sprachdienst::app::init(app_handle));
        // U7: die Import-Warteschlange (Aufnahme hat Vorrang, Enddurchlauf und
        // Wiederherstellung halten die gemeinsame Engine).
        let queue = {
            let recording = recorder.clone();
            let finishing = recorder.clone();
            Arc::new(managers::meetings::queue::ImportQueue::for_app(
                app_handle,
                store.clone(),
                transcription_manager.clone(),
                Arc::new(move || recording.is_recording()),
                Arc::new(move || finishing.final_jobs_active()),
                None,
            ))
        };
        app_handle.manage(queue);
        app_handle.manage(store);
        app_handle.manage(recorder);
        update_gate::geaendert(app_handle);
        // M1-P1f: KI-Notizen starten nach `TranscriptFinal` (Einstellung
        // `meeting_auto_enhance`); das Backend entscheidet, kein Fenster noetig.
        commands::meeting_enhance::register_auto_enhance(app_handle);
        // M4-P4b: Such-Index. Lexikalisch sofort, Vektoren im Hintergrund
        // hinter Gates; Nachholen beim Start, Ausloeser ueber MeetingEvent.
        managers::meetings::search::indexer::start_for_app(app_handle, index_store);
        // M5-P5b: Kalender-Sync (15 min), Erinnerung 1 min vorher, Hinweisfenster.
        // Legt auch den Geheimnisordner fest (`secret::init_dir`).
        let calendar =
            managers::calendar::service::CalendarService::spawn(app_handle.clone(), calendar_store);
        app_handle.manage(calendar);
        // B2: Workflow-Engine (Arbeiter, Ausloeser, Einwilligungsweg). Haengt am Takt der
        // Erinnerung (`CalendarService::remind_tick`); beendet wird sie bei `RunEvent::Exit`.
        let workflows = managers::workflows::hub::WorkflowHub::start(app_handle, &workflow_store);
        app_handle.manage(workflows);
        // Etappe 4b: Anfragen des WAI Presenters (Austauschordner der Presenter-Integrationen).
        commands::presenter::start_watcher(app_handle.clone());
        // A5: Microsoft-365-Konto (Zugriffstoken im Arbeitsspeicher, eine Anmeldung zur Zeit).
        app_handle.manage(Arc::new(
            managers::integrations::m365::M365Service::production(),
        ));
        app_handle.manage(Arc::new(managers::meetings::polls::PollRuntime::default()));
        managers::meetings::polls::start(app_handle.clone());
    }

    // M5-P5c: Ad-hoc-Erkennung laufender Besprechungen (nur Hinweis).
    managers::meeting_detect::start(app_handle);

    // Note: Shortcuts are NOT initialized here.
    // The frontend is responsible for calling the `initialize_shortcuts` command
    // after permissions are confirmed (on macOS) or after onboarding completes.
    // This matches the pattern used for Enigo initialization.

    #[cfg(unix)]
    let signals = Signals::new([SIGUSR1, SIGUSR2]).unwrap();
    // Set up signal handlers for toggling transcription
    #[cfg(unix)]
    signal_handle::setup_signal_handler(app_handle.clone(), signals);

    // Apply macOS Accessory policy if starting hidden and tray is available.
    // If the tray icon is disabled, keep the dock icon so the user can reopen.
    #[cfg(target_os = "macos")]
    {
        let settings = settings::get_settings(app_handle);
        if settings.start_hidden && settings.show_tray_icon {
            let _ = app_handle.set_activation_policy(tauri::ActivationPolicy::Accessory);
        }
    }
    // Get the current theme to set the appropriate initial icon
    let initial_theme = tray::get_current_theme(app_handle);

    // Choose the appropriate initial icon based on theme
    let initial_icon_path = tray::get_icon_path(initial_theme, tray::TrayIconState::Idle);

    let mut tray_builder = TrayIconBuilder::new()
        .icon(
            Image::from_path(
                app_handle
                    .path()
                    .resolve(initial_icon_path, tauri::path::BaseDirectory::Resource)
                    .unwrap(),
            )
            .unwrap(),
        )
        .tooltip(tray::tray_tooltip())
        .icon_as_template(true);

    // Windows notification-area convention: left click opens the app, right click
    // shows the menu. Elsewhere (macOS menu bar, Linux) the menu stays on left click.
    #[cfg(target_os = "windows")]
    {
        tray_builder = tray_builder
            .show_menu_on_left_click(false)
            .on_tray_icon_event(|tray, event| {
                use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
                let opens_window = matches!(
                    event,
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } | TrayIconEvent::DoubleClick {
                        button: MouseButton::Left,
                        ..
                    }
                );
                if opens_window {
                    show_main_window(tray.app_handle());
                }
            });
    }
    #[cfg(not(target_os = "windows"))]
    {
        tray_builder = tray_builder.show_menu_on_left_click(true);
    }

    let tray = tray_builder
        .on_menu_event(|app, event| match event.id.as_ref() {
            "settings" => {
                show_main_window(app);
            }
            "check_updates" => {
                // Auch ohne Online-Suche: der lokale Update-Ordner braucht
                // kein Netz, der Prüfer entscheidet selbst, was er abfragt.
                show_main_window(app);
                let _ = app.emit("check-for-updates", ());
            }
            "copy_last_transcript" => {
                tray::copy_last_transcript(app);
            }
            "unload_model" => {
                let transcription_manager = app.state::<Arc<TranscriptionManager>>();
                if !transcription_manager.is_model_loaded() {
                    log::warn!("No model is currently loaded.");
                    return;
                }
                match transcription_manager.unload_model() {
                    Ok(()) => log::info!("Model unloaded via tray."),
                    Err(e) => log::error!("Failed to unload model via tray: {}", e),
                }
            }
            "unload_llm" => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    model_lifecycle::unload_active_llm(&app).await;
                });
            }
            "cancel" => {
                use crate::utils::cancel_current_operation;

                // Use centralized cancellation that handles all operations
                cancel_current_operation(app);
            }
            "quit" => {
                beenden::anfordern(app, show_main_window);
            }
            id if id.starts_with("model_select:") => {
                let model_id = id.strip_prefix("model_select:").unwrap().to_string();
                let current_model = settings::get_settings(app).selected_model;
                if model_id == current_model {
                    return;
                }
                let app_clone = app.clone();
                std::thread::spawn(move || {
                    match commands::models::switch_active_model(&app_clone, &model_id) {
                        Ok(()) => {
                            log::info!("Model switched to {} via tray.", model_id);
                        }
                        Err(e) => {
                            log::error!("Failed to switch model via tray: {}", e);
                        }
                    }
                    tray::update_tray_menu(&app_clone, None);
                });
            }
            _ => {}
        })
        .build(app_handle)
        .unwrap();
    app_handle.manage(tray);

    // Initialize tray menu with idle state
    utils::update_tray_menu(app_handle, None);

    // Apply show_tray_icon setting
    let settings = settings::get_settings(app_handle);
    if !settings.show_tray_icon {
        tray::set_tray_visibility(app_handle, false);
    }

    // Refresh tray menu when model state changes
    let app_handle_for_listener = app_handle.clone();
    app_handle.listen("model-state-changed", move |_| {
        tray::update_tray_menu(&app_handle_for_listener, None);
    });
    model_lifecycle::start_monitor(app_handle);

    // Get the autostart manager and configure based on user setting
    let autostart_manager = app_handle.autolaunch();
    let settings = settings::get_settings(app_handle);

    let _ = richtlinie::autostart_schreiben_mit(richtlinie::aktuell(), settings.autostart_enabled, |an| if an {
        // Enable autostart if user has opted in
        autostart_manager.enable()
    } else if !richtlinie::autostart_nur_eigener(richtlinie::aktuell()) {
        // Unter Windows mit Richtlinie wurde bereits pfadgeprueft entfernt.
        // Disable autostart if user has opted out
        autostart_manager.disable()
    } else {
        Ok(())
    });

    // Create the recording overlay window (hidden by default)
    utils::create_recording_overlay(app_handle);
}

#[tauri::command]
#[specta::specta]
fn trigger_update_check(app: AppHandle) -> Result<(), String> {
    app.emit("check-for-updates", ())
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
#[specta::specta]
fn show_main_window_command(app: AppHandle) -> Result<(), String> {
    show_main_window(&app);
    Ok(())
}

/// Convert an unexpected panic on the headless worker into a normal CLI
/// failure. Without this guard the Tauri event loop remains alive after the
/// worker exits, leaving `--transcribe-file` hung indefinitely.
fn run_headless_guarded<F>(operation: F) -> i32
where
    F: FnOnce() -> i32,
{
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(operation)) {
        Ok(code) => code,
        Err(_) => {
            eprintln!("error: headless transcription panicked");
            1
        }
    }
}

#[cfg(test)]
mod headless_guard_tests {
    use super::run_headless_guarded;

    #[test]
    fn preserves_normal_exit_codes() {
        assert_eq!(run_headless_guarded(|| 2), 2);
    }

    #[test]
    fn converts_worker_panics_to_runtime_failures() {
        assert_eq!(run_headless_guarded(|| panic!("simulated failure")), 1);
    }
}

#[cfg(test)]
mod make_orphan_gate_tests {
    use super::make_orphan_allowed;

    /// The case that matters: a release build is what users run, and
    /// `--make-orphan` fabricates rows in whatever meetings.db it finds.
    /// Hiding the flag from `--help` is not a control, so without the
    /// explicit opt-in it must refuse.
    #[test]
    fn release_without_the_env_var_is_refused() {
        assert!(!make_orphan_allowed(false, false));
    }

    #[test]
    fn release_with_the_env_var_is_allowed_for_the_harness() {
        assert!(make_orphan_allowed(false, true));
    }

    #[test]
    fn debug_builds_stay_unrestricted() {
        assert!(make_orphan_allowed(true, false));
        assert!(make_orphan_allowed(true, true));
    }
}

/// Headless one-shot transcription for the `--transcribe-file` / `--list-devices`
/// path. Drives the same `TranscriptionManager::transcribe` the app uses; no
/// mic, no VAD, no download. Returns a process exit code (0 ok, 1 runtime
/// failure, 2 bad input/usage).
/// Emit a result payload to stdout and, when asked, to a file.
///
/// The file is what an automated caller actually reads: this binary targets
/// the Windows GUI subsystem, so its stdout reaches a terminal but not a
/// calling script's pipe.
fn emit_headless_payload(payload: &serde_json::Value, out: Option<&std::path::Path>) {
    println!("{}", payload);
    if let Some(path) = out {
        match std::fs::write(
            path,
            serde_json::to_string_pretty(payload).unwrap_or_default(),
        ) {
            Ok(()) => eprintln!("wrote {}", path.display()),
            Err(e) => eprintln!("error: could not write {}: {}", path.display(), e),
        }
    }
}

/// Drive the live streaming path headlessly and report when text appeared.
///
/// Audio is pushed straight into the stream router in 100 ms frames, paced in
/// real time, so the model sees the same arrival pattern it would from a
/// microphone — a stream fed as fast as the disk allows would report latencies
/// that nobody can ever experience.
///
/// Nothing is injected anywhere: `stream_injection` governs typing into the
/// focused window, and this path deliberately never touches it. The only
/// output is the measurement.
fn run_headless_stream(
    app: &AppHandle,
    samples: &[f32],
    audio_secs: f64,
    model_id: &str,
    load_ms: u64,
    args: &CliArgs,
) -> i32 {
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    use tauri::Listener;

    let tm = app.state::<Arc<TranscriptionManager>>();

    // Timestamp every committed growth. The event carries the whole committed
    // prefix, so a growth is "longer than last time"; the model also rewrites
    // the tentative tail constantly, which is not what we are timing.
    let observed: Arc<Mutex<(Vec<u64>, String)>> =
        Arc::new(Mutex::new((Vec::new(), String::new())));
    let start = Instant::now();
    let sink = Arc::clone(&observed);
    let listener = app.listen("stream-text-event", move |event| {
        let Ok(payload) = serde_json::from_str::<serde_json::Value>(event.payload()) else {
            return;
        };
        let committed = payload
            .get("committed")
            .and_then(|c| c.as_str())
            .unwrap_or_default();
        let mut guard = sink.lock().unwrap_or_else(|e| e.into_inner());
        if committed.len() > guard.1.len() {
            guard.0.push(start.elapsed().as_millis() as u64);
            guard.1 = committed.to_string();
        }
    });

    tm.start_stream();

    // 100 ms of 16 kHz mono audio per frame, paced to wall clock.
    const FRAME: usize = 1_600;
    let mut next_due = start;
    for chunk in samples.chunks(FRAME) {
        tm.stream_router().feed(chunk);
        next_due += Duration::from_millis(100);
        let now = Instant::now();
        if next_due > now {
            std::thread::sleep(next_due - now);
        }
    }

    let text = match tm.finalize_stream() {
        Ok(Some(text)) => text,
        Ok(None) => {
            eprintln!(
                "error: the stream produced nothing — is '{}' a streaming-capable model?",
                model_id
            );
            app.unlisten(listener);
            return 1;
        }
        Err(e) => {
            eprintln!("error: finalize failed: {}", e);
            app.unlisten(listener);
            return 1;
        }
    };
    let total_ms = start.elapsed().as_millis() as u64;
    app.unlisten(listener);

    let commit_times = observed.lock().unwrap_or_else(|e| e.into_inner()).0.clone();
    let scored = crate::selftest::SelfTestResult::build(
        args.reference.as_deref().unwrap_or_default(),
        &text,
        commit_times,
        total_ms,
        audio_secs,
    );

    if args.json {
        let mut payload = serde_json::json!({
            "model": model_id,
            "mode": "stream",
            "load_ms": load_ms,
            "audio_secs": audio_secs,
        });
        payload["score"] = serde_json::to_value(&scored).unwrap_or_default();
        emit_headless_payload(&payload, args.out.as_deref());
    } else {
        if let Some(path) = args.out.as_deref() {
            let mut payload = serde_json::json!({ "model": model_id, "mode": "stream" });
            payload["score"] = serde_json::to_value(&scored).unwrap_or_default();
            emit_headless_payload(&payload, Some(path));
        }
        println!(
            "model={} mode=stream audio={:.2}s load={}ms total={}ms",
            model_id, audio_secs, load_ms, total_ms
        );
        println!(
            "updates={} first_text={} median_gap={}",
            scored.commit_times_ms.len(),
            scored
                .first_text_ms
                .map(|v| format!("{v}ms"))
                .unwrap_or_else(|| "never".into()),
            scored
                .median_gap_ms
                .map(|v| format!("{v}ms"))
                .unwrap_or_else(|| "-".into()),
        );
        if args.reference.is_some() {
            println!(
                "accuracy={:.1}% ({} of {} words; {} wrong, {} missing, {} extra)",
                scored.accuracy * 100.0,
                scored.correct,
                scored.reference_words,
                scored.substitutions,
                scored.deletions,
                scored.insertions,
            );
        }
        println!("text: {}", text);
    }
    0
}

/// Headless meetings path (`--import-meeting` / `--dump-meeting` /
/// `--make-orphan`), the M8 counterpart to `run_headless_transcription`.
///
/// Every run first performs the *same* startup housekeeping
/// `initialize_core_logic` does for the real app — `recover_orphans()` then
/// `retention::purge_due_audio()` — because that is precisely what the
/// acceptance harness needs to observe: "restart the app and see that the
/// due audio is gone / the orphan was repaired" becomes "run the CLI a
/// second time". Skipping it here would make the headless path a different
/// program from the one being accepted.
///
/// stdout carries only machine-readable lines (`MEETING_ID=`, `DB=`, or one
/// JSON object); logs already go to stderr in headless mode.
fn run_headless_meetings(app: &AppHandle, args: &CliArgs) -> i32 {
    // Same first move as every other headless entry point: this process must
    // never paste into a foreign window.
    crate::selftest::begin_headless_run();

    use managers::meetings::{retention, store::MeetingStore};

    // M2-P2c2: the simulation writes a whole fabricated meeting; it must never
    // land in a user's real meetings.db, so it only runs in a sandbox.
    if args.simulate_meeting
        && std::env::var(managers::meetings::MEETINGS_DIR_ENV)
            .map(|v| v.trim().is_empty())
            .unwrap_or(true)
    {
        eprintln!(
            "error: --simulate-meeting only runs in a sandbox: set {}=<empty temp dir>",
            managers::meetings::MEETINGS_DIR_ENV
        );
        return 2;
    }

    // P8a: die Steuerhaken (Skript, Fortsetzen) laufen nur in der Sandbox.
    if (args.job_script.is_some()
        || args.continue_meeting.is_some()
        || !args.import_queue.is_empty())
        && std::env::var(managers::meetings::MEETINGS_DIR_ENV)
            .map(|v| v.trim().is_empty())
            .unwrap_or(true)
    {
        eprintln!(
            "error: --job-script / --continue-meeting / --import-queue only run in a sandbox: set {}=<empty temp dir>",
            managers::meetings::MEETINGS_DIR_ENV
        );
        return 2;
    }
    let job_script = match args
        .job_script
        .as_deref()
        .map(managers::meetings::job_harness::parse_script)
    {
        Some(Ok(steps)) => Some(steps),
        Some(Err(e)) => {
            eprintln!("error: --job-script: {e}");
            return 2;
        }
        None => None,
    };
    let job_log = match args
        .job_events
        .as_deref()
        .map(managers::meetings::job_harness::EventLog::create)
    {
        Some(Ok(log)) => {
            managers::meetings::job_harness::attach_event_log(app, Arc::clone(&log));
            managers::meetings::job_harness::attach_queue_log(app, Arc::clone(&log)); // U7
            Some(log)
        }
        Some(Err(e)) => {
            eprintln!("error: --job-events: {e}");
            return 2;
        }
        None => None,
    };
    // Das Skript laeuft nebenher und steuert den ersten Auftrag, der erscheint.
    let start_job_script = move || {
        if let Some(steps) = job_script.clone() {
            let log = job_log.clone();
            std::thread::spawn(move || {
                managers::meetings::job_harness::run_script(
                    managers::meetings::job::global(),
                    &steps,
                    managers::meetings::job_harness::WAIT_FOR_JOB,
                    &|line| {
                        if let Some(log) = &log {
                            log.write(line);
                        }
                    },
                );
            });
        }
    };

    let store = match MeetingStore::new(app) {
        Ok(store) => Arc::new(store),
        Err(e) => {
            eprintln!("error: meetings store unavailable: {e}");
            return 1;
        }
    };
    println!("DB={}", store.db_path().display());

    let tm = app.state::<Arc<TranscriptionManager>>().inner().clone();

    // --- startup housekeeping, mirroring initialize_core_logic -------------
    let recorder = Arc::new(managers::meetings::recorder::MeetingRecorderManager::new(
        app,
        Arc::clone(&store),
        Arc::clone(&tm),
    ));
    recorder.recover_orphans();
    // M2-P2d: Nachholen/Enddurchlauf laufen im Hintergrund; dieser Prozess
    // endet sonst, bevor die Besprechung `ready` ist.
    recorder.wait_final_jobs();
    match retention::purge_due_audio(&store, chrono::Utc::now().timestamp()) {
        Ok(deleted) => eprintln!("meetings: startup retention purge deleted {deleted} file(s)"),
        Err(e) => eprintln!("warning: startup retention purge failed: {e}"),
    }

    if let Some(source) = args.make_orphan.clone() {
        // `--make-orphan` writes fabricated data into whatever meetings.db it
        // finds — normally a real user's. `hide = true` keeps it out of
        // `--help`, but hiding is not a control: the harness runs against the
        // RELEASE binary, so anyone who learns the flag name could corrupt
        // production data with it. Hence an explicit opt-in in release
        // builds. The check lives here rather than in clap so the refusal can
        // say what to do about it.
        if !make_orphan_allowed(
            cfg!(debug_assertions),
            std::env::var(HARNESS_DESTRUCTIVE_ENV).as_deref() == Ok("1"),
        ) {
            eprintln!(
                "error: --make-orphan writes fabricated test data into the meetings database \
                 and is disabled in release builds. Set {HARNESS_DESTRUCTIVE_ENV}=1 to allow it \
                 (scripts/m8-verify.ps1 does this for the orphan-recovery scenario only)."
            );
            return 3;
        }
        return make_orphan_meeting(&store, &source, args.out.as_deref());
    }

    if args.simulate_meeting {
        return run_simulate_meeting(app, &store, &tm, args);
    }

    // U7: die Import-Warteschlange wie in der App, ohne Fenster.
    if !args.import_queue.is_empty() {
        return run_headless_import_queue(app, &store, &tm, &recorder, args);
    }

    // P8a: "Fortsetzen" eines gestoppten Imports, wie der Knopf es ausloest.
    if let Some(id) = args.continue_meeting.clone() {
        start_job_script();
        let started = std::time::Instant::now();
        if let Err(e) = recorder.continue_processing(&id) {
            eprintln!("error: continue failed: {e}");
            return 1;
        }
        recorder.wait_final_jobs();
        println!("CONTINUE_MS={}", started.elapsed().as_millis());
        if args.dump_meeting.is_none() {
            let mut payload = meeting_payload(&store, &id).unwrap_or_else(|| serde_json::json!({}));
            payload["meeting_id"] = serde_json::json!(id);
            payload["continue_ms"] = serde_json::json!(started.elapsed().as_millis() as u64);
            emit_headless_payload(&payload, args.out.as_deref());
        }
    }

    if let Some(path) = args.import_meeting.clone() {
        if !path.exists() {
            eprintln!("error: no such file: {}", path.display());
            return 2;
        }
        // Audio/video imports go through `tm.transcribe_segments`, which —
        // unlike `transcribe()` — does NOT load a model on demand. The app
        // never hits this because the UI path has one loaded already; a cold
        // headless process does, so load it here (same call and the same
        // `--model` / `--device-index` semantics as `--transcribe-file`).
        // Subtitle imports never touch the model, so they must not require one.
        let is_subtitle = matches!(
            path.extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default()
                .to_lowercase()
                .as_str(),
            "vtt" | "srt"
        );
        if !is_subtitle {
            let model_id = args
                .model
                .clone()
                .unwrap_or_else(|| get_settings(app).selected_model);
            if model_id.is_empty() {
                eprintln!("error: no model selected (pass --model or pick one in the app)");
                return 2;
            }
            let load_start = std::time::Instant::now();
            if let Err(e) = tm.load_model_with_device(&model_id, args.device_index) {
                eprintln!("error: load_model('{model_id}') failed: {e}");
                return 1;
            }
            println!("MODEL={model_id}");
            println!("LOAD_MS={}", load_start.elapsed().as_millis());
        }

        let started = std::time::Instant::now();
        start_job_script(); // P8a: Pause/Stopp wie die Knoepfe (nur mit --job-script)
                            // Consent is confirmed by the caller: a headless import is an
                            // explicit, deliberate act by whoever typed the flag (the UI gate
                            // itself is covered by the consent-gate scenario, not by this path).
        let result = tauri::async_runtime::block_on(managers::meetings::import::import_media_file(
            app,
            Arc::clone(&store),
            Arc::clone(&tm),
            path.clone(),
            true,
        ));
        match result {
            Ok(meeting_id) => {
                println!("MEETING_ID={meeting_id}");
                println!("IMPORT_MS={}", started.elapsed().as_millis());
                // The release binary targets the Windows GUI subsystem, where
                // a calling script cannot reliably capture stdout (see
                // scripts/selftest-matrix.ps1) — so --out is the dependable
                // channel back to the harness. `--dump-meeting` in the same
                // run owns the file instead; the harness never combines them.
                if args.dump_meeting.is_none() {
                    // The full post-import state, not just the id: with a
                    // short retention policy the audio can already be gone by
                    // the time a *second* process could look, because every
                    // meetings run purges at startup. Observing "the audio
                    // was there and had an expiry" is therefore only possible
                    // from inside the run that created it.
                    let mut payload = meeting_payload(&store, &meeting_id)
                        .unwrap_or_else(|| serde_json::json!({}));
                    payload["meeting_id"] = serde_json::json!(meeting_id);
                    payload["db"] = serde_json::json!(store.db_path().display().to_string());
                    payload["import_ms"] = serde_json::json!(started.elapsed().as_millis() as u64);
                    payload["source_file"] = serde_json::json!(path.display().to_string());
                    payload["audio_file_exists"] = serde_json::json!(payload["mic_audio_path"]
                        .as_str()
                        .map(|p| std::path::Path::new(p).exists())
                        .unwrap_or(false));
                    emit_headless_payload(&payload, args.out.as_deref());
                }
            }
            Err(e) => {
                eprintln!(
                    "error: import failed: {}",
                    managers::meetings::import::import_error_class(&e)
                );
                return 1;
            }
        }
    }

    if let Some(id) = args.dump_meeting.clone() {
        return dump_meeting(&store, &id, args.out.as_deref());
    }

    0
}

/// `--simulate-meeting` (M2-P2c2): two WAVs through the live DSP thread and
/// transcription worker, one JSON object out. Exit 0 ok, 1 runtime error,
/// 2 bad input.
fn run_simulate_meeting(
    app: &AppHandle,
    store: &Arc<managers::meetings::store::MeetingStore>,
    tm: &Arc<TranscriptionManager>,
    args: &CliArgs,
) -> i32 {
    use managers::meetings::simulate::{read_pcm16_mono, SimulateOptions};

    // M2-P2b2: benchmark scenes (mic + system + reference.json) instead of
    // --mic/--system; the reference texts give live WER and far-word leak.
    let scene = if args.scene.is_empty() {
        None
    } else {
        if args.mic.is_some() || args.system.is_some() {
            eprintln!("error: --scene replaces --mic/--system, pass one or the other");
            return 2;
        }
        let mic_file = args.scene_mic.as_deref().unwrap_or("mic_echo.wav");
        match managers::meetings::simulate::load_scenes(&args.scene, mic_file) {
            Ok(s) => Some(s),
            Err(e) => {
                eprintln!("error: {e}");
                return 2;
            }
        }
    };
    if let Some(scene) = scene {
        return run_simulate_opts(
            app,
            store,
            tm,
            args,
            SimulateOptions {
                title: "Simulation".to_string(),
                mic: scene.mic,
                system: Some(scene.system),
                aec: !args.no_aec,
                system_delay_ms: args.system_delay_ms.unwrap_or(0),
                far_text: Some(scene.far_text),
                near_text: Some(scene.near_text),
                realtime: args.realtime,
            },
            Some(scene.utterances),
        );
    }

    let Some(mic_path) = args.mic.as_deref() else {
        eprintln!("error: --simulate-meeting needs --mic <wav>");
        return 2;
    };
    let mic = match read_pcm16_mono(mic_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {e}");
            return 2;
        }
    };
    let system = match args.system.as_deref().map(read_pcm16_mono).transpose() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {e}");
            return 2;
        }
    };
    let read_text = |p: &Option<std::path::PathBuf>| -> Result<Option<String>, String> {
        p.as_deref()
            .map(|p| std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display())))
            .transpose()
    };
    let (far_text, near_text) = match (read_text(&args.far_text), read_text(&args.near_text)) {
        (Ok(f), Ok(n)) => (f, n),
        (Err(e), _) | (_, Err(e)) => {
            eprintln!("error: {e}");
            return 2;
        }
    };

    let opts = SimulateOptions {
        title: "Simulation".to_string(),
        mic,
        system,
        aec: !args.no_aec,
        system_delay_ms: args.system_delay_ms.unwrap_or(0),
        far_text,
        near_text,
        realtime: args.realtime, // M2-P2b2
    };
    run_simulate_opts(app, store, tm, args, opts, None)
}

/// Loads the live model and runs the simulation (shared by --mic and --scene).
fn run_simulate_opts(
    app: &AppHandle,
    store: &Arc<managers::meetings::store::MeetingStore>,
    tm: &Arc<TranscriptionManager>,
    args: &CliArgs,
    opts: managers::meetings::simulate::SimulateOptions,
    utterances: Option<usize>,
) -> i32 {
    use managers::meetings::simulate::simulate_with_app;

    let model_id = args
        .model
        .clone()
        .unwrap_or_else(|| tm.meeting_model_target(&get_settings(app)));
    if model_id.is_empty() {
        eprintln!("error: no model selected (pass --model or pick one in the app)");
        return 2;
    }
    let load_start = std::time::Instant::now();
    if let Err(e) = tm.load_model_with_device(&model_id, args.device_index) {
        eprintln!("error: load_model('{model_id}') failed: {e}");
        return 1;
    }
    let load_ms = load_start.elapsed().as_millis() as u64;

    match simulate_with_app(app, Arc::clone(store), Arc::clone(tm), opts) {
        Ok(mut payload) => {
            payload["model"] = serde_json::json!(model_id);
            payload["load_ms"] = serde_json::json!(load_ms);
            payload["scenes"] = serde_json::json!(args.scene); // M2-P2b2
            payload["reference_utterances"] = serde_json::json!(utterances);
            // M2-P2d: Enddurchlauf auf derselben Besprechung.
            if let (Some(final_model), Some(id)) =
                (args.final_model.as_deref(), payload["meeting_id"].as_str())
            {
                let id = id.to_string();
                payload["final"] = managers::meetings::simulate::final_pass_with_app(
                    app,
                    Arc::clone(store),
                    Arc::clone(tm),
                    &id,
                    final_model,
                );
            }
            // M7-P7b: KI-Notizen wie der Auto-Lauf nach `TranscriptFinal`.
            if let (true, Some(id)) = (args.notes, payload["meeting_id"].as_str()) {
                // Das STT-Modell bleibt geladen wie in der App (Entladen erst
                // nach `model_unload_timeout`).
                let id = id.to_string();
                payload["notes"] = simulate_notes(app, store, &id, args.notes_model.as_deref());
            }
            emit_headless_payload(&payload, args.out.as_deref());
            0
        }
        Err(e) => {
            eprintln!("error: simulation failed: {e}");
            1
        }
    }
}

/// M7-P7b (QG3): KI-Notizen nach dem Enddurchlauf wie der Auto-Lauf nach
/// `TranscriptFinal` (`on_transcript_final`: Entscheidung, Vorlage,
/// `enhance_meeting`), mit Zeitmessung. Der lokale Server wird wie in
/// `--eval-notes` eingerichtet (samt Speicherwaechter) und am Ende gestoppt.
/// Kein Notiztext im Ergebnis (D9), nur Kennzahlen.
fn simulate_notes(
    app: &AppHandle,
    store: &Arc<managers::meetings::store::MeetingStore>,
    meeting_id: &str,
    model_override: Option<&str>,
) -> serde_json::Value {
    use commands::meeting_enhance::{auto_enhance_decision, AutoEnhanceDecision};
    use managers::meetings::notes::enhance;

    let mut settings = get_settings(app);
    if let Some(model) = model_override.map(str::trim).filter(|m| !m.is_empty()) {
        managers::meetings::notes::eval::apply_model_override(&mut settings, model);
    }
    // Die Messung laeuft immer, auch ohne Nutzernotizen.
    let decision = auto_enhance_decision(&settings, "live", false, true);
    let provider = managers::meetings::llm_call::resolve_provider_coded(&settings)
        .ok()
        .map(|(p, model, _)| format!("{}:{model}", p.id));
    if decision != AutoEnhanceDecision::Run {
        return serde_json::json!({
            "ran": false,
            "decision": format!("{decision:?}"),
            "provider": provider,
        });
    }
    let llm_runtime = match managers::llm::LlmRuntimeManager::new(app) {
        Ok(runtime) => {
            runtime.set_model_dirs(settings::get_settings(app).llm_model_dirs);
            Arc::new(runtime)
        }
        Err(e) => return serde_json::json!({ "ran": false, "error": format!("llm runtime: {e}") }),
    };
    let llm_server = Arc::new(managers::llm::LocalLlmServer::new());
    managers::llm::install_globals(llm_runtime, llm_server.clone());
    {
        let llm = llm_server.clone();
        process_guard::spawn_memory_watchdog(move |free_mb| {
            llm.stop();
            eprintln!("error: memory watchdog stopped the LLM server at {free_mb} MB free");
        });
    }
    let template = settings
        .meeting_default_template_id
        .clone()
        .filter(|t| !t.trim().is_empty());
    let steps = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let steps_in = Arc::clone(&steps);
    let started = std::time::Instant::now();
    let result = tauri::async_runtime::block_on(enhance::enhance_meeting(
        &settings,
        Arc::clone(store),
        meeting_id,
        template.as_deref(),
        move |_, total| steps_in.store(total, std::sync::atomic::Ordering::Relaxed),
    ));
    let ms = started.elapsed().as_millis() as u64;
    llm_server.stop();
    // P1i: `ok` allein sagt nicht, ob die Notizen das ganze Transkript abdecken.
    // Teile (nach dem Halbieren), die nicht auswertbar waren, stehen hier;
    // `incomplete` ist genau das Kennzeichen, das die Oberflaeche als Warnung zeigt.
    let stats = result
        .as_ref()
        .ok()
        .and_then(|doc| enhance::parse_enhanced(doc).ok())
        .map(|notes| notes.stats);
    serde_json::json!({
        "ran": true,
        "ok": result.is_ok(),
        "ms": ms,
        "provider": provider,
        "template": template,
        "steps": steps.load(std::sync::atomic::Ordering::Relaxed),
        "error_code": result.as_ref().err().map(|e| enhance::event_code(e)),
        "document_id": result.as_ref().ok().map(|d| d.id.clone()),
        "single_pass": stats.as_ref().map(|s| s.single_pass),
        "chunks_total": stats.as_ref().map(|s| s.chunks_total),
        "chunks_failed": stats.as_ref().map(|s| s.chunks_failed.clone()),
        "incomplete": stats.as_ref().map(|s| !s.chunks_failed.is_empty()),
    })
}

/// `--dump-meeting`: one JSON object describing what the store actually
/// holds for `id`. Deliberately includes the derived numbers the harness
/// asserts on (segment count, first/last segment times, channel set) so the
/// assertions live in one place instead of being re-derived from raw rows.
fn dump_meeting(
    store: &Arc<managers::meetings::store::MeetingStore>,
    id: &str,
    out: Option<&std::path::Path>,
) -> i32 {
    match meeting_payload(store, id) {
        Some(payload) => {
            emit_headless_payload(&payload, out);
            0
        }
        None => {
            eprintln!("error: no meeting {id}");
            2
        }
    }
}

/// Shared by `--dump-meeting` and the `--import-meeting` result: everything
/// the harness asserts on, including the derived numbers (segment count,
/// first/last segment times, the set of channels used), so those derivations
/// live in one place instead of being re-done in PowerShell.
/// U7: `--import-queue`: die Dateien in der angegebenen Reihenfolge in die
/// Warteschlange stellen (wie das Symbol und die Ablage der Oberflaeche), warten,
/// bis sie leer ist, und je Besprechung den Stand ausgeben. Die Reihenfolge und
/// Gleichzeitigkeit der Laeufe steht in der Logdatei (`--job-events`: Zustand,
/// Fortschritt und Warteschlange mit Zeit seit dem Start).
fn run_headless_import_queue(
    app: &AppHandle,
    store: &Arc<managers::meetings::store::MeetingStore>,
    tm: &Arc<TranscriptionManager>,
    recorder: &Arc<managers::meetings::recorder::MeetingRecorderManager>,
    args: &CliArgs,
) -> i32 {
    use managers::meetings::queue::{self, ImportQueue};

    for path in &args.import_queue {
        if !path.is_file() {
            eprintln!("error: no such file: {}", path.display());
            return 2;
        }
    }
    // Die gemeinsame Engine laedt der Aufruf wie bei --import-meeting; weitere
    // Laeufe laden ihre eigene (Speicher-Tor der Warteschlange).
    let model_id = args
        .model
        .clone()
        .unwrap_or_else(|| tm.meeting_model_target(&get_settings(app)));
    if model_id.is_empty() {
        eprintln!("error: no model selected (pass --model or pick one in the app)");
        return 2;
    }
    let load_start = std::time::Instant::now();
    if let Err(e) = tm.load_model_with_device(&model_id, args.device_index) {
        eprintln!("error: load_model('{model_id}') failed: {e}");
        return 1;
    }
    println!("MODEL={model_id}");
    println!("LOAD_MS={}", load_start.elapsed().as_millis());

    let (recording, finishing) = (recorder.clone(), recorder.clone());
    let queue = ImportQueue::for_app(
        app,
        Arc::clone(store),
        Arc::clone(tm),
        Arc::new(move || recording.is_recording()),
        Arc::new(move || finishing.final_jobs_active()),
        args.queue_parallel.map(|n| queue::clamp_limit(n)),
    );
    let started = std::time::Instant::now();
    let consent_at = Some(chrono::Utc::now().timestamp());
    let mut ids: Vec<String> = Vec::new();
    for path in &args.import_queue {
        let Some(source) = path.to_str() else {
            eprintln!("error: path is not valid UTF-8: {}", path.display());
            return 2;
        };
        match queue.enqueue(&queue::title_from_path(path), source, consent_at) {
            Ok(meeting) => {
                println!("QUEUED={} {}", meeting.id, path.display());
                ids.push(meeting.id);
            }
            Err(e) => {
                eprintln!("error: enqueue failed: {e}");
                return 1;
            }
        }
    }
    let idle = queue.wait_idle(std::time::Duration::from_secs(45 * 60));
    let elapsed_ms = started.elapsed().as_millis() as u64;
    println!("QUEUE_MS={elapsed_ms}");
    let meetings: Vec<serde_json::Value> = ids
        .iter()
        .map(|id| meeting_payload(store, id).unwrap_or_else(|| serde_json::json!({ "id": id })))
        .collect();
    let payload = serde_json::json!({
        "model": model_id,
        "parallel": args.queue_parallel,
        "order": ids,
        "idle": idle,
        "queue_ms": elapsed_ms,
        "db": store.db_path().display().to_string(),
        "meetings": meetings,
    });
    emit_headless_payload(&payload, args.out.as_deref());
    if idle && meetings.iter().all(|m| m["status"] == "ready") {
        0
    } else {
        1
    }
}

fn meeting_payload(
    store: &Arc<managers::meetings::store::MeetingStore>,
    id: &str,
) -> Option<serde_json::Value> {
    let meeting = match store.get_meeting(id) {
        Ok(Some(m)) => m,
        Ok(None) => return None,
        Err(e) => {
            eprintln!("error: meeting lookup failed: {e}");
            return None;
        }
    };
    let segments = match store.get_segments(id) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: segment lookup failed: {e}");
            return None;
        }
    };
    let documents = store.get_documents(id).unwrap_or_default();

    let mut channels: Vec<u8> = segments.iter().map(|s| s.channel).collect();
    channels.sort_unstable();
    channels.dedup();

    Some(serde_json::json!({
        "id": meeting.id,
        "title": meeting.title,
        "status": meeting.status,
        "source": meeting.source,
        "duration_ms": meeting.duration_ms,
        "ended_at": meeting.ended_at,
        "mic_audio_path": meeting.mic_audio_path,
        "system_audio_path": meeting.system_audio_path,
        "audio_retention_until": meeting.audio_retention_until,
        "consent_confirmed_at": meeting.consent_confirmed_at,
        "segment_count": segments.len(),
        "channels": channels,
        "first_start_ms": segments.first().map(|s| s.start_ms),
        "last_start_ms": segments.last().map(|s| s.start_ms),
        "last_end_ms": segments.last().map(|s| s.end_ms),
        "total_text_chars": segments.iter().map(|s| s.text.len()).sum::<usize>(),
        "document_kinds": documents.iter().map(|d| d.kind.clone()).collect::<Vec<_>>(),
        // G5: Sprache (Spalte und gespeicherte Herkunft), Modell der Transkription, Fassungen.
        "language": meeting.language,
        "language_detail": managers::meetings::language_run::stored_language(store, id),
        "variants": store
            .get_connection()
            .ok()
            .and_then(|mut conn| managers::meetings::variants::list(&mut conn, id).ok())
            .unwrap_or_default(),
        "segments": segments,
    }))
}

/// Opt-in switch for `--make-orphan` in release builds.
pub const HARNESS_DESTRUCTIVE_ENV: &str = "LVA_HARNESS_DESTRUCTIVE";

/// May `--make-orphan` run? Pure, so the rule is testable without a build
/// flag or a process environment.
///
/// A debug build is already a developer's own machine, so the flag stays as
/// convenient as it was. A release build is what the harness — and every
/// user — actually runs, so there it takes a deliberate
/// `LVA_HARNESS_DESTRUCTIVE=1` before it will fabricate rows in a real
/// meetings database.
fn make_orphan_allowed(is_debug: bool, env_set: bool) -> bool {
    is_debug || env_set
}

/// `--make-orphan`: fabricates exactly the on-disk situation a crash during
/// a live recording leaves behind — a meeting row still on `recording`,
/// already-appended segments, and a WAV whose RIFF/data size fields were
/// never patched because `finalize()` never ran. The recovery itself is NOT
/// simulated: the next run goes through the real `recover_orphans()` above.
fn make_orphan_meeting(
    store: &Arc<managers::meetings::store::MeetingStore>,
    source: &std::path::Path,
    out: Option<&std::path::Path>,
) -> i32 {
    use audio_toolkit::audio::wav_writer::StreamingWavWriter;
    use managers::meetings::store::{MeetingSource, StoredSegment, TranscriptDelta};

    // The live recorder writes i16 PCM; read_wav_samples hands back f32, so
    // scale back to what StreamingWavWriter actually appends.
    let samples: Vec<i16> = match crate::audio_toolkit::read_wav_samples(source) {
        Ok(s) => s
            .into_iter()
            .map(|v| (v.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)
            .collect(),
        Err(e) => {
            eprintln!("error: cannot read {}: {e}", source.display());
            return 2;
        }
    };

    let meeting = match store.create_meeting("Crash-Test", MeetingSource::Live, Some(0)) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error: create_meeting failed: {e}");
            return 1;
        }
    };

    // Temp, not next to the source fixture: a harness that dies mid-run must
    // not leave debris in the repo.
    let dir = std::env::temp_dir().join(format!(
        "m8-orphan-{}",
        &meeting.id[meeting.id.len().saturating_sub(8)..]
    ));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("error: orphan dir failed: {e}");
        return 1;
    }
    let wav_path = dir.join("mic.wav");

    // Write and flush, then drop WITHOUT finalize — that is the crash.
    {
        let mut writer = match StreamingWavWriter::create(&wav_path, 16_000) {
            Ok(w) => w,
            Err(e) => {
                eprintln!("error: wav writer failed: {e}");
                return 1;
            }
        };
        if let Err(e) = writer.append(&samples) {
            eprintln!("error: wav append failed: {e}");
            return 1;
        }
        // No flush_header() either: the sizes stay at 0, the worst case.
    }

    let segment = StoredSegment {
        segment_index: 0,
        text: "Vor dem Absturz aufgezeichnet.".to_string(),
        start_ms: 0,
        end_ms: 3_000,
        channel: 0,
        speaker_index: None,
        words: None,
    };
    if let Err(e) = store.append_delta(
        &meeting.id,
        &TranscriptDelta {
            new_segments: vec![segment],
        },
    ) {
        eprintln!("error: append_delta failed: {e}");
        return 1;
    }
    if let Err(e) = store.set_audio_paths(&meeting.id, wav_path.to_str(), None, None) {
        eprintln!("error: set_audio_paths failed: {e}");
        return 1;
    }

    println!("MEETING_ID={}", meeting.id);
    println!("ORPHAN_WAV={}", wav_path.display());
    emit_headless_payload(
        &serde_json::json!({
            "meeting_id": meeting.id,
            "orphan_wav": wav_path.display().to_string(),
            "samples": samples.len(),
        }),
        out,
    );
    0
}

fn run_headless_transcription(app: &AppHandle, args: &CliArgs) -> i32 {
    // Before anything else: this process must not paste into any window.
    crate::selftest::begin_headless_run();

    use std::time::Instant;

    // --list-devices: print registered compute devices (with indices) and exit.
    // Useful on multi-GPU machines to discover the index for --device-index.
    if args.list_devices {
        let devices = crate::managers::transcription::describe_compute_devices();
        if devices.is_empty() {
            println!("No transcribe-cpp compute devices registered.");
        } else {
            println!("transcribe-cpp compute devices:");
            for d in &devices {
                println!("  {}", d);
            }
        }
        if args.transcribe_file.is_none() {
            return 0;
        }
    }

    // --list-models: print the model registry (catalog + on-disk + custom) with
    // their ids — the same ids `--model` accepts — then exit. `--json` emits the
    // full ModelInfo array for scripting.
    if args.list_models {
        let model_manager = app.state::<Arc<ModelManager>>();
        let models = model_manager.get_available_models();
        if args.json {
            match serde_json::to_string_pretty(&models) {
                Ok(s) => println!("{}", s),
                Err(e) => {
                    eprintln!("error: failed to serialize models: {}", e);
                    return 1;
                }
            }
        } else if models.is_empty() {
            println!("No models available.");
        } else {
            println!("Available models (✓ = installed):");
            let width = models.iter().map(|m| m.id.len()).max().unwrap_or(0);
            for m in &models {
                let mark = if m.is_downloaded { "✓" } else { " " };
                let rec = if m.is_recommended {
                    "  [recommended]"
                } else {
                    ""
                };
                println!(
                    "  {}  {:<width$}  {}{}",
                    mark,
                    m.id,
                    m.name,
                    rec,
                    width = width
                );
            }
        }
        if args.transcribe_file.is_none() {
            return 0;
        }
    }

    let Some(wav) = args.transcribe_file.clone() else {
        return 0;
    };

    // read_wav_samples reads 16-bit int samples and does no validation; the app
    // only ever saves 16 kHz mono 16-bit PCM, so reject anything else rather than
    // transcribe garbage / mis-time / mis-decode.
    match hound::WavReader::open(&wav) {
        Ok(reader) => {
            let spec = reader.spec();
            if spec.sample_rate != 16_000
                || spec.channels != 1
                || spec.bits_per_sample != 16
                || spec.sample_format != hound::SampleFormat::Int
            {
                eprintln!(
                    "error: expected 16 kHz mono 16-bit PCM WAV, got {} Hz / {} ch / {}-bit {:?}",
                    spec.sample_rate, spec.channels, spec.bits_per_sample, spec.sample_format
                );
                return 2;
            }
        }
        Err(e) => {
            eprintln!("error: cannot open {}: {}", wav.display(), e);
            return 2;
        }
    }

    let samples = match crate::audio_toolkit::read_wav_samples(&wav) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: failed to read {}: {}", wav.display(), e);
            return 2;
        }
    };
    let audio_secs = samples.len() as f64 / 16_000.0;

    let tm = app.state::<Arc<TranscriptionManager>>();

    let model_id = args
        .model
        .clone()
        .unwrap_or_else(|| get_settings(app).selected_model);
    if model_id.is_empty() {
        eprintln!("error: no model selected (pass --model or pick one in the app)");
        return 2;
    }

    // --device-index hard-selects a compute device by its --list-devices registry
    // index (transcribe-cpp / whisper-family models only; not persisted). Omit it
    // to use the persisted accelerator setting.
    let device_index = args.device_index;
    let requested_device = match device_index {
        Some(idx) => format!("index {}", idx),
        None => "settings".to_string(),
    };

    // Cold load (timed).
    let load_start = Instant::now();
    if let Err(e) = tm.load_model_with_device(&model_id, device_index) {
        eprintln!("error: load_model('{}') failed: {}", model_id, e);
        return 1;
    }
    let load_ms = load_start.elapsed().as_millis() as u64;
    let bound_backend = tm.current_backend();

    if args.stream {
        return run_headless_stream(app, &samples, audio_secs, &model_id, load_ms, &args);
    }

    let runs = args.repeat.unwrap_or(1).max(1);
    let mut times_ms: Vec<u64> = Vec::new();
    let mut text = String::new();
    for i in 0..runs {
        // If the model's unload-timeout is "Immediately", transcribe() unloads
        // the engine after each run; reload (untimed) so repeats keep working
        // and the inference timing below stays clean.
        if !tm.is_model_loaded() {
            if let Err(e) = tm.load_model_with_device(&model_id, device_index) {
                eprintln!("error: reload before run {} failed: {}", i + 1, e);
                return 1;
            }
        }
        let t = Instant::now();
        match tm.transcribe(samples.clone()) {
            Ok(out) => text = out,
            Err(e) => {
                eprintln!("error: transcribe failed: {}", e);
                return 1;
            }
        }
        times_ms.push(t.elapsed().as_millis() as u64);
    }
    let best_ms = times_ms.iter().copied().min().unwrap_or(0);
    let rtf = if best_ms > 0 {
        audio_secs / (best_ms as f64 / 1000.0)
    } else {
        0.0
    };

    if args.json {
        let mut payload = serde_json::json!({
            "model": model_id,
            "requested_device": requested_device,
            "bound_backend": bound_backend,
            "audio_secs": audio_secs,
            "load_ms": load_ms,
            "transcribe_ms": times_ms,
            "best_ms": best_ms,
            "rtf": rtf,
            "text": text,
        });
        if let Some(reference) = args.reference.as_deref() {
            let scored = crate::selftest::SelfTestResult::build(
                reference,
                &text,
                Vec::new(),
                best_ms,
                audio_secs,
            );
            payload["score"] = serde_json::to_value(&scored).unwrap_or_default();
        }
        emit_headless_payload(&payload, args.out.as_deref());
    } else if let Some(reference) = args.reference.as_deref() {
        let scored = crate::selftest::SelfTestResult::build(
            reference,
            &text,
            Vec::new(),
            best_ms,
            audio_secs,
        );
        println!(
            "model={} backend={} audio={:.2}s best={}ms rtf={:.2}x",
            model_id,
            bound_backend.as_deref().unwrap_or("?"),
            audio_secs,
            best_ms,
            rtf,
        );
        println!(
            "accuracy={:.1}% ({} of {} words; {} wrong, {} missing, {} extra)",
            scored.accuracy * 100.0,
            scored.correct,
            scored.reference_words,
            scored.substitutions,
            scored.deletions,
            scored.insertions,
        );
        println!("text: {}", text);
    } else {
        println!(
            "model={} device={} backend={} audio={:.2}s load={}ms best={}ms rtf={:.2}x",
            model_id,
            requested_device,
            bound_backend.as_deref().unwrap_or("?"),
            audio_secs,
            load_ms,
            best_ms,
            rtf,
        );
        println!("text: {}", text);
    }
    0
}

/// Alle Commands und Events für tauri-specta (eine Quelle für App und Bindings-Export).
fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        .typ::<managers::llm::cli_install::InstallFortschritt>()
        .typ::<text_aufbereiten::buch_job::BuchKapitelVorschlaege>()
        .commands(collect_commands![
            richtlinie::richtlinie_lesen,
            deep_link::deep_link_ready,
            commands::system::system_doppelklickzeit,
            shortcut::change_binding,
            shortcut::reset_binding,
            shortcut::change_ptt_setting,
            shortcut::change_audio_feedback_setting,
            shortcut::change_audio_feedback_volume_setting,
            shortcut::change_sound_theme_setting,
            shortcut::change_theme_setting,
            shortcut::change_appearance_setting,
            shortcut::change_start_hidden_setting,
            shortcut::change_autostart_setting,
            shortcut::change_translate_to_english_setting,
            shortcut::change_selected_language_setting,
            shortcut::change_tts_fish_dir_setting,
            shortcut::change_tts_port_setting,
            shortcut::change_tts_seed_setting,
            shortcut::change_tts_idle_minutes_setting,
            shortcut::change_tts_max_chars_setting,
            shortcut::change_tts_voice_setting,
            shortcut::change_tts_compile_setting,
            shortcut::change_tts_translate_lang_setting,
            shortcut::change_tts_volume_setting,
            shortcut::change_tts_normalize_setting,
            shortcut::change_tts_prewarm_setting,
            shortcut::change_tts_enhance_setting,
            shortcut::change_tts_reference_auto_transcribe_setting,
            shortcut::change_tts_enhance_strength_setting,
            commands::llm::llm_upsert_connection,
            commands::llm::llm_remove_connection,
            commands::llm::llm_upsert_model,
            commands::llm::llm_remove_model,
            commands::llm::llm_set_active_model,
            commands::llm::llm_list_remote_models,
            commands::llm::llm_check_new_models,
            commands::llm::llm_answer_model_updates,
            commands::llm::llm_set_auto_update_models,
            commands::llm::llm_cli_status,
            commands::llm::llm_abo_nutzung,
            commands::llm::llm_availability,
            commands::llm::llm_cli_login,
            commands::llm::llm_cli_setup,
            commands::llm::llm_cli_download,
            commands::llm::llm_cli_cancel_download,
            commands::llm::llm_cli_set_path,
            commands::llm::llm_cli_set_download_policy,
            commands::llm::llm_cli_install_info,
            commands::llm::llm_set_cli_auto_update,
            commands::llm::llm_model_efforts,
            commands::llm::llm_set_default_effort,
            commands::llm::llm_set_function_model,
            commands::llm::llm_model_offers_fast,
            commands::llm::llm_set_api_key,
            commands::llm::llm_local_list,
            commands::llm::llm_local_download,
            commands::llm::llm_local_cancel,
            commands::llm::llm_local_delete,
            commands::llm::llm_local_status,
            commands::llm::llm_local_start,
            commands::llm::llm_local_stop,
            commands::llm::llm_local_backend,
            commands::llm::llm_local_activate,
            commands::llm::llm_set_model_dirs,
            commands::llm::llm_suggest_model_dirs,
            commands::llm::llm_rescan_model_dirs,
            commands::llm::llm_probe_external,
            commands::compliance::compliance_status,
            commands::compliance::compliance_assess_models,
            commands::compliance::compliance_set_profile,
            commands::compliance::compliance_set_training_opt_out,
            // G2 (#497): Hinweis an Teilnehmende
            commands::meeting_notice::meeting_notice_dialog_open,
            commands::meeting_notice::meeting_notice_dialog_close,
            commands::meeting_notice::meeting_notice_preview,
            commands::meeting_notice::meeting_notice_template,
            commands::meeting_notice::meeting_notice_check_template,
            commands::meeting_notice::meeting_notice_status,
            commands::meeting_notice::meeting_notice_copy,
            commands::meeting_notice::meeting_notice_oral,
            commands::meeting_notice::meeting_notice_paste,
            commands::meeting_notice::meeting_notice_cancel_paste,
            commands::meeting_notice::change_meeting_notice_setting,
            commands::llm::system_memory,
            memory_guard::release_memory,
            memory_guard::change_memory_guard_enabled_setting,
            memory_guard::change_memory_guard_percent_setting,
            memory_guard::memory_guard_allow_once,
            commands::llm::llm_local_fit,
            commands::usage::usage_summary,
            commands::usage::usage_events,
            commands::usage::usage_cost_of,
            commands::usage::usage_clear,
            commands::usage::usage_budget_states,
            sync::sync_login,
            sync::booktalk_relay::change_book_talk_relay_setting,
            sync::booktalk_relay::model_chat::model_chat_relay_authorize,
            sync::booktalk_relay::model_chat::model_chat_relay_pair,
            sync::booktalk_relay::booktalk_relay_grants,
            sync::booktalk_relay::booktalk_relay_models,
            sync::booktalk_relay::booktalk_relay_authorize,
            sync::booktalk_relay::booktalk_relay_renew_code,
            sync::booktalk_relay::booktalk_relay_revoke,
            sync::sync_logout,
            sync::uebernahme::sync_anmeldung_offen,
            sync::uebernahme::sync_anmeldung_entscheiden,
            sync::uebernahme::sync_anmeldung_abbrechen,
            sync::uebernahme::sync_sicherungen,
            sync::uebernahme::sync_sicherung_wiederherstellen,
            sync::uebernahme::sync_sicherung_einstellungen,
            sync::uebernahme::sync_sicherung_loeschen,
            sync::uebernahme::sync_nur_lokal_uebernehmen,
            sync::sync_status,
            sync::sync_now,
            sync::sync_touch,
            sync::sync_default_device_name,
            konto::konto_status,
            konto::konto_aendern,
            konto::konto_aktivieren,
            konto::konto_anlegen,
            konto::konto_bild_setzen,
            konto::konto_bild_entfernen,
            konto::konto_bild_lesen,
            ablage::befehle::ablage_stand,
            ablage::befehle::ablage_ordner_anlegen,
            ablage::befehle::ablage_ordner_umbenennen,
            ablage::befehle::ablage_ordner_verschieben,
            ablage::befehle::ablage_ordner_einstellungen,
            ablage::befehle::ablage_ki_setzen,
            ablage::befehle::ablage_freigaben_neu_festlegen,
            ablage::befehle::ablage_cloud_ausnahme_setzen,
            ablage::befehle::ablage_cloud_anbieter,
            ablage::befehle::ablage_entwurf_anlegen,
            ablage::befehle::ablage_importieren,
            ablage::befehle::ablage_in_papierkorb,
            ablage::befehle::ablage_wiederherstellen,
            ablage::befehle::ablage_endgueltig_loeschen,
            ablage::befehle::ablage_papierkorb_leeren,
            ablage::befehle::ablage_fassungen,
            ablage::befehle::ablage_datei_umbenennen,
            ablage::befehle::ablage_datei_verschieben,
            ablage::befehle::ablage_bestand_neu_aufbauen,
            ablage::befehle::ablage_gefundene_aufnehmen,
            ablage::befehle::ablage_suchen,
            ablage::befehle::ablage_index_neu_aufbauen,
            ablage::befehle::ablage_text_abbrechen,
            ablage::befehle::ablage_sync_stand,
            ablage::befehle::ablage_semantik_stand,
            ablage::befehle::ablage_semantik_setzen,
            ablage::befehle::ablage_semantik_laden,
            ablage::befehle::ablage_semantik_abbrechen,
            ablage::befehle::ablage_semantik_loeschen,
            ablage::befehle::ablage_verknuepfen,
            ablage::befehle::ablage_verknuepfung_loesen,
            ablage::befehle::ablage_verknuepft_abtasten,
            assistent::assistent_einstufen,
            assistent::assistent_messung_melden,
            assistent::assistent_letzte_ausgabe,
            assistent::assistent_ausgabe_vergessen,
            assistent::change_assistent_einstufung_aktiv_setting,
            projekte::befehle::projekte_liste,
            projekte::befehle::projekte_aussehen_lesen,
            projekte::befehle::projekt_aussehen_setzen,
            projekte::befehle::projekt_anlegen,
            projekte::befehle::projekt_web_freigabe,
            projekte::befehle::projekt_einstellungen,
            projekte::befehle::projekt_loeschen,
            projekte::befehle::projekt_eintraege,
            projekte::befehle::projekt_ordner_verknuepfen,
            projekte::befehle::projekt_ordner_loesen,
            projekte::befehle::projekt_abgleichen,
            projekte::befehle::projekt_buch_zuordnen,
            projekte::befehle::projekt_seite_zuordnen,
            projekte::befehle::projekt_seite_entfernen,
            projekte::befehle::projekt_dateien_hinzufuegen,
            projekte::befehle::projekt_datei_entfernen,
            projekte::befehle::projekt_dateien_gefunden,
            projekte::befehle::projekt_dateien_lage,
            projekte::befehle::projekt_dateien_neu_aufbauen,
            projekte::befehle::projekt_datei_gefunden_aufnehmen,
            projekte::befehle::projekt_kontext_uebersicht,
            projekte::befehle::projekt_quellenraum,
            projekte::befehle::projekt_ki_dokument_erstellen,
            projekte::befehle::projekt_kontext_schalten,
            projekte::befehle::projekt_buch_entfernen,
            projekte::befehle::projekt_besprechung_zuordnen,
            projekte::befehle::projekt_besprechung_entfernen,
            projekte::befehle::projekte_der_besprechung,
            projekte::befehle::recherche_status,
            projekte::befehle::recherche_adresse_setzen,
            projekte::befehle::recherche_starten,
            projekte::befehle::recherche_freigaben,
            projekte::befehle::recherche_freigabe_entscheiden,
            projekte::befehle::recherche_liste,
            projekte::befehle::recherche_lesen,
            projekte::befehle::recherche_loeschen,
            sync::sync_hub_status,
            sync::pairing::pair_start,
            sync::pairing::pair_poll,
            sync::pairing::pair_approve,
            sync::pairing::pair_cancel,
            sync::pairing::sync_devices,
            sync::pairing::sync_revoke_device,
            shortcut::change_tts_engine_setting,
            shortcut::change_tts_piper_voice_setting,
            shortcut::change_tts_piper_auto_language_setting,
            shortcut::change_tts_script_check_setting,
            shortcut::change_tts_speed_setting,
            shortcut::change_tts_flow_setting,
            shortcut::change_tts_export_format_setting,
            shortcut::change_tts_export_bitrate_setting,
            shortcut::change_tts_context_menu_setting,
            shortcut::change_tts_tag_favorites_setting,
            shortcut::change_tts_autotag_presets_setting,
            shortcut::change_tts_tag_language_setting,
            shortcut::change_tts_autotag_last_setting,
            shortcut::change_tts_tag_provider_setting,
            shortcut::change_tts_tag_device_setting,
            shortcut::change_tts_tag_model_setting,
            shortcut::change_overlay_position_setting,
            shortcut::change_overlay_style_setting,
            shortcut::change_debug_mode_setting,
            shortcut::change_word_correction_threshold_setting,
            shortcut::change_extra_recording_buffer_setting,
            shortcut::change_paste_delay_ms_setting,
            shortcut::change_paste_delay_after_ms_setting,
            shortcut::change_paste_method_setting,
            shortcut::get_available_typing_tools,
            shortcut::change_typing_tool_setting,
            shortcut::change_external_script_path_setting,
            shortcut::change_clipboard_handling_setting,
            shortcut::change_auto_submit_setting,
            shortcut::change_auto_submit_key_setting,
            shortcut::change_post_process_enabled_setting,
            shortcut::change_experimental_enabled_setting,
            shortcut::change_post_process_base_url_setting,
            shortcut::change_post_process_api_key_setting,
            shortcut::change_post_process_model_setting,
            shortcut::set_post_process_provider,
            shortcut::fetch_post_process_models,
            shortcut::add_post_process_prompt,
            shortcut::update_post_process_prompt,
            shortcut::delete_post_process_prompt,
            shortcut::set_post_process_selected_prompt,
            shortcut::update_custom_words,
            shortcut::suspend_binding,
            shortcut::resume_binding,
            shortcut::change_mute_while_recording_setting,
            shortcut::change_dictation_audio_setting,
            shortcut::change_dictation_audio_duck_percent_setting,
            shortcut::change_local_update_dir_setting,
            shortcut::change_download_proxy_setting,
            netz::befehle::update_proxy,
            netz::befehle::netz_ziele,
            netz::befehle::netz_ziele_text,
            local_update::local_update_check,
            local_update::local_update_install,
            update_gate::update_gate_status,
            update_gate::update_install_begin,
            update_install::update_angebot,
            update_install::update_download,
            update_install::update_install_run,
            update_gate::update_install_abort,
            update_gate::update_call_begin,
            update_gate::update_call_end,
            update_gate::update_verlauf,
            update_gate::update_spaeter,
            beenden::quit_attempt,
            shortcut::change_append_trailing_space_setting,
            shortcut::change_lazy_stream_close_setting,
            shortcut::change_refine_enabled_setting,
            shortcut::change_vad_enabled_setting,
            shortcut::change_app_language_setting,
            shortcut::change_update_checks_setting,
            shortcut::change_show_whats_new_on_update_setting,
            shortcut::change_whats_new_last_seen_version_setting,
            shortcut::change_keyboard_implementation_setting,
            shortcut::get_keyboard_implementation,
            shortcut::change_show_tray_icon_setting,
            shortcut::change_transcribe_accelerator_setting,
            shortcut::change_ort_accelerator_setting,
            shortcut::change_transcribe_gpu_device,
            shortcut::get_available_accelerators,
            shortcut::change_meeting_audio_retention_setting,
            shortcut::change_meeting_language_setting,
            shortcut::change_meeting_model_setting,
            shortcut::change_accurate_model_setting,
            // M1-P1f
            shortcut::change_meeting_capture_system_setting,
            shortcut::change_meeting_auto_enhance_setting,
            shortcut::change_meeting_default_template_setting,
            shortcut::change_meeting_echo_cancellation_setting,
            shortcut::change_meeting_final_model_setting,
            // M5-P5c
            shortcut::change_meeting_detect_mode_setting,
            shortcut::change_meeting_detect_ignored_apps_setting,
            shortcut::meeting_detect_available,
            shortcut::handy_keys::start_handy_keys_recording,
            shortcut::handy_keys::stop_handy_keys_recording,
            trigger_update_check,
            show_main_window_command,
            commands::cancel_operation,
            commands::is_portable,
            commands::set_level_monitoring,
            commands::get_app_dir_path,
            commands::get_app_settings,
            commands::get_default_settings,
            commands::get_log_dir_path,
            commands::protokoll_stoerung,
            altprotokolle::altprotokolle_stand,
            altprotokolle::altprotokolle_behalten,
            altprotokolle::altprotokolle_spaeter,
            altprotokolle::altprotokolle_loeschen,
            altprotokolle::altprotokolle_ordner,
            commands::set_log_level,
            commands::open_recordings_folder,
            commands::open_log_dir,
            commands::open_app_data_dir,
            commands::check_apple_intelligence_available,
            commands::initialize_enigo,
            commands::initialize_shortcuts,
            commands::models::get_available_models,
            commands::models::get_model_info,
            commands::models::download_model,
            commands::models::delete_model,
            commands::models::cancel_download,
            commands::models::set_active_model,
            commands::models::get_current_model,
            commands::models::get_transcription_model_status,
            commands::models::is_model_loading,
            commands::models::rescan_local_models,
            commands::audio::update_microphone_mode,
            commands::audio::get_microphone_mode,
            commands::audio::get_windows_microphone_permission_status,
            commands::audio::open_microphone_privacy_settings,
            commands::audio::get_available_microphones,
            commands::audio::set_selected_microphone,
            commands::audio::get_selected_microphone,
            commands::audio::get_available_output_devices,
            commands::audio::set_selected_output_device,
            commands::audio::get_selected_output_device,
            commands::audio::play_test_sound,
            commands::audio::check_custom_sounds,
            commands::audio::set_clamshell_microphone,
            commands::audio::get_clamshell_microphone,
            commands::audio::is_recording,
            commands::transcription::set_model_unload_timeout,
            commands::transcription::get_model_load_status,
            commands::transcription::unload_model_manually,
            commands::history::get_history_entries,
            commands::history::toggle_history_entry_saved,
            commands::history::get_audio_file_path,
            commands::history::delete_history_entry,
            commands::history::retry_history_entry_transcription,
            commands::history::retry_history_entry_with_accurate_model,
            commands::history::update_history_limit,
            commands::history::update_recording_retention_period,
            commands::meetings::meetings_start,
            commands::meetings::meetings_create_empty, // G1 (#70)
            commands::meetings::meetings_start_playback_capture, // #537
            commands::meetings::meetings_cancel_start, // lva#538
            commands::meetings::meetings_pause,
            commands::meetings::meetings_resume,
            commands::meetings::meetings_stop,
            commands::meetings::meetings_stop_erwartet,
            commands::meetings::meetings_is_recording,
            commands::meetings::meetings_recording_id,
            commands::meetings::meetings_list,
            commands::meetings::meetings_get,
            commands::meetings::meetings_get_segments,
            commands::meetings::meetings_update_segment,
            commands::meetings::meetings_rename,
            commands::meetings::meetings_retranscribe,
            commands::meetings::meetings_trim_audio,
            commands::meeting_jobs::meetings_progress_list, // P8a
            commands::meeting_jobs::meetings_job_pause,
            commands::library_transcription::library_transcription_pause,
            commands::library_transcription::library_transcription_resume,
            commands::library_transcription::library_transcription_cancel,
            commands::library_transcription::library_transcription_finish,
            commands::library_transcription::library_transcription_claim,
            commands::library_transcription::library_transcription_release,
            commands::library_transcription::library_transcription_status,
            commands::library_transcription::change_audiobook_tempo_setting,
            commands::meeting_jobs::meetings_job_resume,
            commands::meeting_jobs::meetings_job_stop,
            commands::meeting_jobs::meetings_continue,
            commands::meetings::meetings_get_documents,
            commands::meetings::meetings_delete_audio,
            commands::meetings::meetings_delete,
            commands::meetings::meetings_import_file,
            commands::meetings::meetings_import_audiobook_part,
            commands::meetings::meetings_get_status,
            // U7
            commands::meeting_queue::meetings_queue_list,
            commands::meeting_queue::meetings_queue_remove,
            commands::meeting_queue::meetings_queue_to_front,
            commands::meeting_queue::meetings_update_metadata,
            commands::meeting_queue::change_meeting_import_parallel_setting,
            commands::meeting_queue::get_meeting_import_parallel_recommendation,
            // Mehrere Audiodateien je Besprechung
            commands::meeting_parts::meetings_parts_info,
            commands::meeting_parts::meetings_merge,
            commands::meeting_parts::meetings_append_files,
            commands::meeting_parts::meetings_append_detach,
            commands::meetings::meetings_generate_minutes,
            commands::meetings::meetings_minutes_file,
            // P1k
            commands::meeting_minutes::meetings_minutes_state,
            commands::meeting_minutes::meetings_minutes_cancel,
            commands::meeting_minutes::meetings_minutes_meta,
            commands::meeting_minutes::meetings_get_auto_template,
            commands::meeting_documents::meetings_document_types,
            commands::meeting_documents::meetings_document_meta,
            commands::meeting_documents::meetings_generate_document,
            commands::meeting_documents::meetings_export_document_as,
            commands::meeting_documents::meetings_update_document_text,
            commands::meeting_documents::letterheads_list,
            commands::meeting_documents::letterhead_save,
            commands::meeting_documents::letterhead_delete,
            commands::meeting_documents::letterhead_set_logo,
            commands::meeting_documents::letterhead_export_sample,
            commands::meeting_documents::change_document_letterhead_setting,
            commands::presenter::presenter_send,
            commands::presenter::presenter_write_catalog,
            // G3 (#70): Projekt-Protokoll
            commands::project_minutes::project_minutes_candidates,
            commands::project_minutes::project_minutes_list,
            commands::project_minutes::project_minutes_get,
            commands::project_minutes::project_minutes_delete,
            commands::project_minutes::project_minutes_state,
            commands::project_minutes::project_minutes_cancel,
            commands::project_minutes::project_minutes_generate,
            // D1 (#70, M7): Folien aus Videos
            commands::meeting_slides::detect_meeting_slides,
            commands::meeting_slides::list_meeting_slides,
            commands::meeting_slides::set_meeting_slide_hidden,
            commands::meeting_slides::meeting_slides_dir,
            commands::meeting_slides::change_meeting_slide_vision_setting,
            commands::meeting_slides::meeting_slide_vision_status,
            commands::meeting_slides::meeting_slide_vision_download,
            commands::meetings::meetings_export_document,
            // M1-P1c
            commands::provenance::provenance_get, // A1
            // A4: Seite Integrationen
            commands::integrations::integrations_list,
            commands::integrations::integration_create,
            commands::integrations::integration_update,
            commands::integrations::integration_delete,
            commands::integrations::integration_set_grant,
            commands::integrations::integration_test,
            commands::integrations::integrations_audit_list,
            commands::integrations::approvals_pending,
            commands::integrations::approval_decide,
            // A6: SMTP, Ordner, Obsidian-Vault, Wissensbasis
            commands::integration_targets::integration_create_with_settings,
            commands::integration_targets::integration_update_settings,
            commands::integration_targets::integration_services,
            commands::integration_targets::integration_send_test_mail,
            commands::integration_targets::wissen_suchen,
            commands::integration_targets::integration_export_to_folder,
            commands::integration_targets::integration_save_to_vault,
            // A2: YouTube als Quelle
            commands::youtube::youtube_normalize_link,
            commands::youtube::youtube_add_source,
            commands::youtube::youtube_source_get,
            commands::youtube::youtube_tool_detect,
            commands::youtube::youtube_subtitle_tracks, // A3
            commands::youtube::youtube_subtitles_fetch,
            commands::youtube::youtube_own_transcription,
            commands::youtube::youtube_set_duration,
            commands::meeting_variants::transcript_variants,
            commands::meeting_variants::transcript_variant_activate,
            commands::meeting_variants::transcript_variant_segments,
            commands::meeting_variants::transcript_variants_merge,
            commands::meeting_variants::transcript_variant_translate, // G5
            commands::meeting_variants::transcript_variant_report,
            commands::meeting_language::meetings_language_info,
            commands::meeting_language::meetings_set_language,
            commands::meeting_language::meetings_model_for_language,
            commands::meeting_language::meetings_document_basis,
            commands::youtube::change_meeting_youtube_private_setting,
            commands::youtube::change_meeting_youtube_tool_path_setting,
            commands::meeting_notes::meeting_notes_get,
            commands::meeting_notes::meeting_notes_save,
            commands::meeting_notes::meetings_recording_position,
            commands::meeting_notes::meetings_set_template,
            commands::meeting_notes::meetings_get_template,
            commands::meeting_notes::meeting_templates_list,
            commands::meeting_notes::meeting_templates_save,
            commands::meeting_notes::meeting_templates_duplicate,
            commands::meeting_notes::meeting_templates_delete,
            commands::meeting_notes::meeting_templates_export,
            commands::meeting_notes::meeting_templates_import,
            commands::meeting_notes::action_items_list,
            commands::meeting_notes::action_items_set_status,
            // M1-P1b: KI-Notizen-Motor
            commands::meeting_enhance::meeting_notes_enhance,
            commands::meeting_enhance::meeting_notes_apply_instruction,
            commands::meeting_enhance::meeting_notes_update_enhanced,
            commands::meeting_enhance::meeting_notes_markdown,
            // M1-P1d
            commands::meeting_enhance::meetings_segment_epoch,
            // M4-P4d: Suche und Ordner in der Besprechungsliste
            commands::meeting_search::meetings_search,
            commands::meeting_search::meeting_folders_list,
            commands::meeting_search::meeting_folders_save,
            commands::meeting_search::meeting_folders_delete,
            commands::meeting_search::meeting_folders_reorder,
            commands::meeting_search::meeting_folders_counts,
            commands::meeting_search::meetings_set_folders,
            commands::meeting_search::meetings_get_folders,
            // M4-P4b: Index-Status, Embedding-Modell, Einstellung
            commands::meeting_search::meeting_index_status,
            commands::meeting_search::meeting_embedding_model_download,
            commands::meeting_search::change_meeting_semantic_search_setting,
            // M4-P4c: Chat-Motor
            voice_call::voice_call_start,
            voice_call::voice_call_transcribe,
            voice_call::voice_call_chat,
            voice_call::voice_call_frist,
            voice_call::voice_call_diagnose_ende,
            voice_call::voice_call_aeusserung_verworfen,
            voice_call::turn::voice_call_turn,
            voice_call::voice_call_versandziel,
            voice_call::voice_call_cancel,
            voice_call::vad::voice_call_vad_open,
            voice_call::vad::voice_call_vad_push,
            voice_call::vad::voice_call_vad_close,
            voice_call::schnittstellen::ipc::voice_call_interface_begin,
            voice_call::schnittstellen::ipc::voice_call_interface_call,
            voice_call::schnittstellen::ipc::voice_call_interface_end,
            voice_call::schnittstellen::ipc::voice_call_interface_utterance,
            voice_call::voice_call_synthesize,
            voice_call::voice_call_hoerprobe,
            // lva#556 (G2): Speicher der eigenen Assistenten-Profile (Dateien, nicht Inhalt)
            voice_call::assistenten::voice_assistants_list,
            voice_call::assistenten::voice_assistant_read,
            voice_call::assistenten::voice_assistant_save,
            voice_call::assistenten::voice_assistant_delete,
            voice_call::assistenten::voice_assistant_active_get,
            voice_call::assistenten::voice_assistant_active_set,
            voice_call::assistenten::voice_assistant_export,
            overlay::voice_call_overlay,
            conversations::conversations_list,
            conversations::conversation_get,
            conversations::conversation_create,
            conversations::conversation_update,
            conversations::conversation_set_pinned,
            conversations::conversation_delete,
            conversations::conversation_append_entry,
            conversations::conversation_update_entry,
            commands::meeting_chat::meeting_chat_ask,
            commands::meeting_chat::meeting_chat_cancel,
            commands::meeting_chat::meeting_chat_threads,
            commands::meeting_chat::meeting_chat_thread,
            commands::meeting_chat::meeting_chat_thread_delete,
            commands::meeting_chat::chat_recipes_list,
            commands::meeting_chat::chat_recipes_save,
            commands::meeting_chat::chat_recipes_delete,
            commands::meeting_chat::chat_recipes_duplicate,
            // M6-P6a: Export einer Besprechung
            commands::meetings::meetings_export,
            commands::meetings::meetings_copy_formatted,
            // M3-P3c: Sprecher benennen, zusammenfuehren, zuordnen
            commands::meeting_speakers::meeting_speakers_list,
            commands::meeting_speakers::meeting_speaker_rename,
            commands::meeting_speakers::meeting_speaker_merge,
            commands::meeting_speakers::meeting_speaker_merges,
            commands::meeting_speakers::meeting_speaker_unmerge,
            commands::meeting_voiceprint::meeting_voice_matches,
            commands::meeting_voiceprint::meeting_voice_match_dismiss,
            commands::meeting_diarization::meeting_diarization_model_status,
            commands::meeting_diarization::meeting_diarization_model_download,
            commands::meeting_diarization::meeting_diarization_model_cancel,
            commands::meeting_voiceprint::meeting_voiceprint_status,
            commands::meeting_voiceprint::meeting_voiceprint_download,
            commands::meeting_voiceprint::change_meeting_voice_suggestions_setting,
            commands::meeting_speakers::meeting_segment_set_speaker,
            commands::meeting_speakers::meeting_speaker_notices,
            commands::meeting_speakers::meeting_speaker_suggestions,
            commands::meeting_speakers::meeting_speaker_suggestion_dismiss,
            commands::meeting_speakers::change_meeting_self_name_setting,
            commands::meeting_speakers::meetings_set_diarize_mic,
            commands::meeting_speakers::change_meeting_diarization_setting,
            // M6-P6c: Follow-up-Mail
            commands::meetings::meeting_followup_draft,
            commands::meetings::meeting_followup_open,
            commands::meetings::change_meeting_self_emails_setting,
            // lva#534 (P3): Besprechungsplanung
            commands::besprechungsplanung::besprechungsplanung_anlegen,
            commands::besprechungsplanung::besprechungsplanung_aendern,
            commands::besprechungsplanung::besprechungsplanung_laden,
            commands::besprechungsplanung::besprechungsplanung_liste,
            commands::besprechungsplanung::besprechungsplanung_loeschen,
            commands::besprechungsplanung::besprechungsplanung_status_setzen,
            commands::besprechungsplanung::besprechungsplanung_einladung,
            commands::besprechungsplanung::besprechungsplanung_pruefen,
            commands::besprechungsplanung::besprechungsplanung_vorschau,
            commands::besprechungsplanung::besprechungsplanung_verknuepfung,
            commands::besprechungsplanung::besprechungsplanung_einwilligung_setzen,
            commands::besprechungsplanung::besprechungsplanung_einwilligungen,
            commands::besprechungsplanung::besprechungsplanung_einwilligungs_verlauf,
            commands::besprechungsplanung::besprechungsplanung_start_modus,
            commands::besprechungsplanung::besprechungsplanung_notizen_starten,
            commands::besprechungsplanung::besprechungsplanung_anwesende_ergaenzen,
            commands::besprechungsplanung::besprechungsplanung_verschiebung_bestaetigen,
            commands::besprechungsplanung::besprechungsplanung_identitaet_loesen,
            commands::besprechungsplanung::besprechungsplanung_termin_waehlen,
            commands::besprechungsplanung::besprechungsplanung_abgleichen,
            // lva#736 (P5): Protokoll aus der Agenda, Ziel erreicht, Freigabe, Entwurf
            commands::besprechungsplanung::besprechungsplanung_protokoll_stand,
            commands::besprechungsplanung::besprechungsplanung_protokollvorlage,
            commands::besprechungsplanung::besprechungsplanung_erreicht_setzen,
            commands::besprechungsplanung::besprechungsplanung_protokoll_freigeben,
            commands::besprechungsplanung::besprechungsplanung_protokoll_entwurf,
            // M5-P5b: Kalender, Erinnerung, Hinweisfenster, Start aus Termin
            commands::calendar::calendar_sources_list,
            commands::calendar::calendar_source_add_ics,
            commands::calendar::calendar_source_remove,
            commands::calendar::calendar_sync_now,
            commands::calendar::calendar_upcoming,
            commands::calendar::calendar_suggest_event,
            commands::calendar::calendar_open_join_url,
            commands::calendar::change_meeting_reminder_lead_setting,
            commands::calendar::change_meeting_reminder_all_events_setting,
            // M5-P5f: Microsoft Graph
            commands::calendar::calendar_graph_sign_in,
            commands::calendar::calendar_graph_cancel_sign_in,
            commands::calendar::calendar_graph_sign_out,
            commands::calendar::change_calendar_graph_client_id_setting,
            commands::calendar::change_calendar_graph_tenant_setting,
            // A5: Microsoft-365-Konto
            commands::integrations_m365::m365_status,
            commands::integrations_m365::m365_create,
            commands::integrations_m365::m365_update_settings,
            commands::integrations_m365::m365_sign_in,
            commands::integrations_m365::m365_cancel_sign_in,
            commands::integrations_m365::m365_sign_out,
            commands::integrations_m365::m365_test,
            commands::integrations_m365::m365_send_test_mail,
            commands::integrations_m365::m365_upload_test_file,
            commands::integrations_m365::meeting_followup_send_m365,
            commands::integrations_m365::m365_event_note,
            commands::polls::poll_create,
            commands::polls::poll_update,
            commands::polls::poll_rank,
            commands::polls::poll_get,
            commands::polls::poll_list,
            commands::polls::poll_availability,
            commands::polls::poll_send,
            commands::polls::poll_answer_confirm,
            commands::polls::poll_answer_set,
            commands::polls::poll_close,
            commands::polls::poll_decide,
            // M6-P6e
            commands::meeting_mcp::change_meeting_mcp_enabled_setting,
            commands::meeting_mcp::change_meeting_mcp_include_transcript_setting,
            commands::meeting_mcp::meeting_mcp_info,
            commands::meeting_mcp::meeting_ai_release_status,
            commands::meeting_mcp::meeting_ai_release_confirm,
            commands::meeting_mcp::meeting_ai_release_revoke,
            commands::meeting_mcp::change_meeting_own_domains_setting,
            commands::meeting_mcp::meeting_own_domains_suggestion,
            commands::meeting_mcp::change_meeting_cloud_with_externals_setting,
            // A7: Agentenbruecke (Zugaenge, Werkzeugrechte, Zustand)
            commands::agent_bridge::agent_client_create,
            commands::agent_bridge::agent_client_list,
            commands::agent_bridge::agent_client_revoke,
            commands::agent_bridge::agent_client_delete,
            commands::agent_bridge::agent_client_set_tool_mode,
            commands::agent_bridge::agent_bridge_status,
            // Sprachgespraech Stufe 2: lesende Werkzeuge fuer den Orchestrator
            commands::voice_tools::voice_tools_list,
            commands::voice_tools::change_voice_call_read_transcripts_setting,
            commands::voice_tools::change_voice_call_knowledge_setting,
            commands::voice_tools::change_voice_notebook_sections_setting,
            commands::voice_tools::voice_notebook_outline,
            commands::voice_tools::voice_tool_call,
            // Sprachgespraech Stufe 3: Lernen aus Korrekturen, Einrichtung durch Vorlesen
            speech_learning::speech_learning_feedback,
            speech_learning::speech_learning_list,
            speech_learning::speech_learning_set_status,
            speech_learning::speech_learning_delete,
            speech_learning::speech_learning_clear,
            speech_learning::speech_learning_setup_text,
            speech_learning::speech_learning_setup_prepare,
            speech_learning::speech_learning_setup_evaluate,
            speech_learning::change_speech_learning_enabled_setting,
            speech_learning::change_speech_learning_auto_apply_setting,
            commands::sprachdienst::sprachdienst_status,
            commands::sprachdienst::sprachdienst_aktiv_setzen,
            commands::sprachdienst::sprachdienst_zugaenge,
            commands::sprachdienst::sprachdienst_recht_setzen,
            commands::sprachdienst::sprachdienst_widerrufen,
            commands::sprachdienst::sprachdienst_entfernen,
            commands::sprachdienst::sprachdienst_kopplungen,
            commands::sprachdienst::sprachdienst_kopplung_entscheiden,
            commands::meetings::meetings_start_from_event,
            meeting_prompt::meeting_prompt_current,
            meeting_prompt::meeting_prompt_ready,
            meeting_prompt::meeting_prompt_dismiss,
            meeting_prompt::meeting_prompt_workflow_decide, // B2
            // B7: Oberflaeche Automationen
            commands::workflows::workflow_list,
            commands::workflows::workflow_catalog,
            commands::workflows::workflow_templates,
            commands::workflows::workflow_validate,
            commands::workflows::workflow_save,
            commands::workflows::workflow_delete,
            commands::workflows::workflow_set_enabled,
            commands::workflows::workflow_set_armed,
            commands::workflows::workflow_plan,
            commands::workflows::workflow_run_start,
            commands::workflows::workflow_runs,
            commands::workflows::workflow_run_detail,
            commands::workflows::workflow_run_cancel,
            commands::workflows::workflow_run_retry,
            commands::workflows::workflow_approvals_changed,
            commands::workflows::workflow_export,
            commands::workflows::workflow_export_file,
            commands::workflows::workflow_read_file,
            commands::workflows::workflow_import,
            commands::workflows::workflow_status,
            commands::workflows::workflow_agent_tools,
            commands::workflows::workflow_agent_preview,
            // M5-P5d/P5e
            commands::people::people_list,
            commands::people::people_get,
            commands::people::people_merge,
            commands::people::people_update,
            commands::people::meeting_participants,
            commands::people::people_brief_info,
            commands::people::people_brief_open,
            commands::people::people_brief_pending,
            commands::meeting_prep::meeting_prep_get,
            commands::meeting_prep::change_meeting_prep_enabled_setting,
            commands::meeting_prep::change_meeting_prep_prefetch_setting,
            commands::tts::tts_speak_text,
            commands::tts::tts_wort_probe,
            managers::tts::lexikon::speicher::lexikon_laden,
            managers::tts::lexikon::speicher::lexikon_speichern,
            managers::tts::lexikon::speicher::lexikon_sitzung,
            managers::tts::lexikon::speicher::lexikon_kontext,
            managers::tts::lexikon::lexikon_vorschlaege,
            commands::tts::tts_speak_clipboard,
            commands::tts::tts_cancel,
            commands::tts::tts_server_kill,
            commands::tts::tts_translate,
            commands::tts::tts_translate_job,
            commands::tts::tts_cached_translation,
            reader_live::reader_live_translate,
            reader_live::reader_live_cancel,
            commands::tts::tts_live_speak,
            commands::tts::tts_live_push,
            commands::tts::tts_live_cancel,
            commands::tts::tts_save_seed_voice,
            commands::tts::llm_ps,
            commands::tts::llm_unload,
            commands::tts::llm_warm,
            commands::pages::pages_list,
            book_ai::book_ai_templates,
            book_ai::book_ai_template_save,
            book_ai::book_ai_template_delete,
            book_ai::book_ai_template_export,
            book_ai::book_ai_template_import,
            book_ai::book_ai_summarize,
            book_ai::book_ai_cancel,
            book_ai::book_ai_estimate,
            book_ai::book_ai_documents,
            book_ai::book_ai_document_text,
            book_ai::book_ai_document_update,
            book_ai::book_ai_document_delete,
            book_ai::book_ai_terms_extract,
            book_ai::book_ai_terms,
            book_ai::book_ai_term_save,
            book_ai::book_ai_term_hits,
            book_ai::book_ai_document_import,
            book_ai::book_ai_document_export,
            // lva#308
            book_ai::talk::book_talk_ask,
            book_ai::talk::book_talk_cancel,
            book_ai::talk::book_talk_history,
            book_ai::talk::book_talk_clear,
            book_ai::talk::book_talk_command,
            book_ai::talk::change_book_talk_enabled_setting,
            book_ai::talk::change_book_talk_subscription_preview_setting,
            book_ai::talk::book_talk_preview_status,
            book_ai::talk::change_book_talk_cloud_consent_setting,
            // lva#325: globaler Sprachassistent (Abrufindex)
            app_context::service::app_context_warm,
            app_context::service::app_context_status,
            app_context::service::app_context_retrieve,
            app_context::service::app_context_message,
            app_context::service::app_context_verify,
            app_context::service::change_voice_global_context_enabled_setting,
            app_context::service::voice_call_inhaltszugriff_lesen,
            app_context::service::voice_call_inhaltszugriff_setzen,
            library_export::library_export_text,
            library_export::library_ffmpeg_available,
            library_export::library_export_audio,
            books::books_list,
            books::books_create,
            books::books_update,
            books::books_delete,
            books::books_add_page,
            books::books_memory_read,
            books::books_memory_write,
            books::books_templates,
            books::books_template_save,
            books::books_template_reset,
            books::books_generate,
            books::books_export_preview,
            books::books_export,
            books::books_inspect,
            books::books_import,
            commands::pages_package::pages_export_preview,
            commands::pages_package::pages_export,
            commands::pages_package::pages_package_inspect,
            commands::pages_package::pages_import,
            commands::pages::pages_create,
            commands::pages::pages_rename,
            commands::pages::pages_delete,
            commands::pages::pages_reorder,
            commands::pages::page_state_load,
            commands::pages::page_state_save,
            commands::pages::page_dir,
            commands::pages::page_files,
            commands::pages::page_audio_note,
            commands::pages::page_file_delete,
            commands::pages::page_file_rename,
            commands::pages::page_file_add,
            commands::pages::page_file_open,
            commands::tts::tts_dictate_start,
            commands::tts::tts_dictate_stop,
            commands::tts::tts_server_start,
            commands::tts::tts_server_stop,
            commands::tts::tts_speak_text_from,
            commands::tts::tts_speak_text_at,
            commands::tts::tts_prewarm,
            commands::tts::tts_prewarm_cancel,
            commands::tts::tts_prefetch_head,
            commands::tts::screen_keep_awake,
            commands::tts::tts_server_status,
            commands::tts::tts_list_voices,
            commands::tts::tts_voice_demo,
            commands::tts::tts_voice_demo_cached,
            commands::tts::tts_record_reference_start,
            commands::tts::tts_record_reference_stop,
            commands::tts::tts_transcribe_reference,
            commands::tts::tts_save_voice,
            commands::tts::tts_import_voice,
            commands::tts::tts_delete_voice,
            commands::tts::tts_translate_speak,
            commands::tts::tts_record_translate_start,
            commands::tts::tts_record_translate_stop,
            commands::tts::tts_reading_open,
            commands::tts::tts_reading_play,
            commands::tts::tts_reading_pause,
            commands::tts::tts_reading_list,
            commands::tts::tts_reading_reset,
            commands::tts::tts_reading_remove,
            commands::tts::tts_reading_seek,
            commands::tts::tts_speak_resume,
            commands::tts::tts_export_format,
            commands::tts::tts_summarize_text,
            commands::tts::tts_transform_cancel,
            commands::tts::tts_voice_changed,
            commands::tts::tts_store_translation,
            commands::tts::tts_piper_voice_for_text,
            commands::tts::tts_tidy_text,
            commands::tts::tts_text_assist,
            commands::tts::tts_prep_target,
            commands::tts::tts_prep_begin,
            commands::tts::tts_prep_cancel,
            commands::tts::tts_prep_spelling,
            commands::tts::tts_prep_tidy,
            commands::text_aufbereiten::text_regeln_vorschlagen,
            commands::text_aufbereiten::aufbereitung_buch_regeln,
            commands::text_aufbereiten::aufbereitung_quelle_erkennen,
            commands::text_aufbereiten::aufbereitung_buch_umfang,
            commands::text_aufbereiten::aufbereitung_buch_start,
            commands::text_aufbereiten::aufbereitung_buch_fortsetzen,
            commands::text_aufbereiten::aufbereitung_buch_pausieren,
            commands::text_aufbereiten::aufbereitung_buch_stoppen,
            commands::text_aufbereiten::aufbereitung_buch_status,
            commands::aufbereitung::aufbereitung_buch_entwurf_aus_job,
            commands::aufbereitung::aufbereitung_entwurf_anlegen,
            commands::aufbereitung::aufbereitung_entscheiden,
            commands::aufbereitung::aufbereitung_entscheiden_regel,
            commands::aufbereitung::aufbereitung_uebernehmen,
            commands::aufbereitung::aufbereitung_rueckgaengig,
            commands::aufbereitung::aufbereitung_liste,
            commands::aufbereitung::aufbereitung_original,
            commands::aufbereitung::aufbereitung_utf16_bereiche,
            commands::tts::tts_speech_text,
            commands::tts::tts_extract_document,
            commands::tts::tts_extract_url,
            isbn::isbn_lookup,
            library::library_list,
            opds::opds_status,
            opds::opds_addresses,
            opds::opds_enable,
            opds::opds_disable,
            opds::opds_set_collections,
            library::timeline::library_timeline,
            library::library_save,
            library::pdf::library_prepare_pdf,
            library::pdf::library_store_pdf,
            library::library_delete,
            library::library_trash,
            library::library_restore,
            library::library_trash_list,
            library::library_sizes,
            library::library_purge,
            library::library_find_duplicate,
            library::library_join_editions,
            library::library_split_edition,
            library::library_remove_edition,
            library::library_restore_edition,
            library::library_set_primary_edition,
            library::library_set_reading,
            library::library_set_alignment,
            library::library_language_pairs,
            library::library_metadata_search,
            library::library_description,
            library::library_epub_description,
            library::library_cover_fetch,
            library::library_cover_from_file,
            library::library_cover_clear,
            library::library_cover_candidates,
            library::library_cover_from_audio,
            library::library_cover_preview,
            library::library_cover_preview_clear,
            library::library_audio_import,
            library::library_audio_import_tracks,
            library::library_merge_audio,
            library::library_progress_load,
            library::library_progress_put,
            commands::library_layout::library_layout_status,
            commands::library_layout::library_layout_migrate,
            commands::library_layout::library_layout_rollback,
            commands::library_layout::library_backup_list,
            commands::library_layout::library_backup_restore,
            commands::library_layout::library_backup_restore_best_effort,
            commands::library_layout::library_backup_sync_check,
            commands::library_layout::library_backup_export,
            commands::library_layout::library_backup_delete,
            commands::library_layout::library_book_files,
            commands::library_layout::library_book_reveal,
            commands::book_folder::library_book_folder_files,
            commands::book_folder::library_book_note_create,
            commands::book_folder::library_book_attachments_add,
            commands::book_folder::library_book_file_open,
            commands::book_folder::library_book_file_remove,
            commands::book_folder::library_book_file_restore,
            hoersync_live::audiosync_load,
            hoersync_live::audiosync_window,
            hoersync_live::audiosync_anchor,
            commands::tts::tts_voicechange_record_start,
            commands::tts::tts_voicechange_record_stop,
            commands::tts::tts_voicechange_file,
            commands::tts::tts_speak_to_file,
            commands::tts::tts_export_cancel,
            commands::tts::tts_speak_seek,
            commands::tts::tts_synthesize_to_file,
            commands::tts::tts_list_downloads,
            commands::tts::tts_runtime_status,
            commands::tts::tts_download_model,
            commands::tts::tts_cancel_download,
            commands::tts::tts_hf_access_status,
            commands::tts::tts_hf_access_from_clipboard,
            commands::tts::tts_hf_access_verify,
            commands::tts::tts_hf_access_delete,
            commands::tts::tts_delete_model,
            commands::tts::tts_list_voice_infos,
            commands::tts::tts_get_voice_meta,
            commands::tts::tts_set_voice_meta,
            commands::tts::tts_set_voice_avatar,
            commands::tts::tts_clear_voice_avatar,
            commands::tts::tts_save_style_reference,
            commands::tts::tts_delete_style,
            commands::tts::tts_analyze_reference,
            commands::tts::tts_analyze_pending_reference,
            commands::tts::tts_seed_preview,
            commands::tts::tts_save_seed_voice_v2,
            commands::tts::tts_auto_tag,
            commands::tts::tts_auto_tag_cancel,
            commands::tts::tts_builder_create_draft,
            commands::tts::tts_builder_list_drafts,
            commands::tts::tts_builder_update_draft,
            commands::tts::tts_builder_delete_draft,
            commands::tts::tts_builder_generate,
            commands::tts::tts_builder_cancel,
            commands::tts::tts_builder_candidate_wav,
            commands::tts::tts_builder_add_wav,
            commands::tts::tts_builder_commit,
            commands::tts::tts_export_voice,
            commands::tts::tts_export_voices,
            commands::tts::tts_inspect_voice_archive,
            commands::tts::tts_import_voice_archive,
            commands::tts::tts_rename_voice_id,
            // Sprachausgabe-Anbieter (Goal tts-provider, P3a)
            commands::tts_providers::tts_providers_list,
            commands::tts_providers::tts_provider_health,
            commands::tts_providers::tts_provider_voices,
            commands::tts_providers::tts_provider_voice_samples,
            commands::tts_providers::tts_provider_get_config,
            commands::tts_providers::tts_provider_inspect_model_folder,
            commands::tts_providers::tts_provider_set_config,
            commands::tts_providers::tts_provider_set_enabled,
            commands::tts_providers::tts_provider_acknowledge_license,
            commands::tts_providers::tts_provider_set_allow_remote,
            commands::tts_providers::tts_provider_set_visible_voices,
            commands::tts_providers::tts_provider_set_voice_name,
            commands::tts_providers::tts_provider_voice_options,
            commands::tts_providers::tts_provider_speakers,
            commands::tts_providers::tts_provider_select,
            commands::tts_providers::tts_provider_preview,
            commands::tts_providers::tts_provider_cancel,
            // Eigene Phonon-Stimmen (nur Oberflaeche; siehe commands/phonon_voices.rs)
            commands::phonon_design::phonon_drafts_list,
            commands::phonon_design::phonon_draft_create,
            commands::phonon_design::phonon_draft_update,
            commands::phonon_design::phonon_draft_delete,
            commands::phonon_design::phonon_draft_remove_candidate,
            commands::phonon_design::phonon_draft_remove_version,
            commands::phonon_design::phonon_draft_rename_version,
            commands::phonon_design::phonon_draft_candidate_audio,
            commands::phonon_design::phonon_draft_version_path,
            commands::phonon_design::phonon_draft_tune,
            commands::phonon_design::phonon_draft_publish,
            commands::phonon_design::phonon_draft_for_voice,
            commands::phonon_design::phonon_design_generate,
            commands::phonon_design::phonon_design_audition,
            commands::phonon_design::phonon_design_adopt,
            commands::phonon_design::phonon_design_cancel,
            commands::phonon_voices::phonon_own_voices_list,
            commands::phonon_voices::phonon_own_voice_import,
            commands::phonon_voices::phonon_own_voice_remove,
            commands::phonon_voices::phonon_voice_clone,
            commands::phonon_voices::phonon_voice_clone_cancel,
            media_translation::befehle::medien_uebersetzung_starten,
            media_translation::befehle::medien_uebersetzung_spulen,
            media_translation::befehle::medien_uebersetzung_abspielen,
            media_translation::befehle::medien_uebersetzung_stoppen,
            media_translation::befehle::medien_uebersetzung_status,
            media_translation::befehle::medien_uebersetzung_satz_text,
            commands::phonon_voices::phonon_gradium_key_status,
            commands::bild::bild_beschreibung_status,
            commands::bild::bild_auswerten,
            commands::bild::bild_abbrechen,
            commands::bild::bild_temp_ablegen,
            commands::bild::bild_temp_loeschen,
            commands::phonon_voices::phonon_gradium_key_set,
            commands::phonon_voices::phonon_gradium_key_delete,
            commands::phonon_voices::phonon_voice_record_start,
            commands::phonon_voices::phonon_voice_record_stop,
            commands::phonon_voices::phonon_voice_record_discard,
            helpers::clamshell::is_laptop,
        ])
        .typ::<besprechungsplanung::terminfindung::FreiBelegt>()
        .events(collect_events![
            managers::meetings::polls::PollUpdated,
            managers::history::HistoryUpdatePayload,
            managers::meetings::recorder::MeetingEvent,
            // U7
            managers::meetings::queue::ImportQueueEvent,
            // M1-P1b
            commands::meeting_enhance::MeetingNotesEvent,
            // P1k
            commands::meeting_minutes::MinutesEvent,
            commands::meeting_documents::DocumentEvent,
            // G3 (#70)
            commands::project_minutes::ProjectMinutesEvent,
            // D1 (#70, M7)
            commands::meeting_slides::MeetingSlidesEvent,
            // M4-P4b
            managers::meetings::search::indexer::MeetingIndexEvent,
            // M5-P5c
            managers::meeting_detect::MeetingDetectEvent,
            // M4-P4c
            commands::meeting_chat::MeetingChatEvent,
            // lva#308
            book_ai::talk::BookTalkEvent,
            reader_live::ReaderLiveSentence,
            // M3-P3c
            commands::meeting_speakers::SpeakersChanged,
            // M5-P5b
            managers::calendar::service::CalendarSyncEvent,
            meeting_prompt::MeetingPromptEvent,
            commands::people::BriefRequestEvent,
            managers::transcription::StreamTextEvent,
            // Goal tts-provider, P3a: Verlauf der Probestimme
            managers::tts::providers::preview::TtsProviderPreview,
            managers::tts::providers::samples::TtsProviderVoiceSample,
            managers::transcription::StreamPhaseEvent,
        ])
}

/// Schreibt `bindings.ts` ohne App-Start (headless, z. B. im Windows-Tor):
/// `cargo run --example bindings_export -- ../src/bindings.ts`.
pub fn export_bindings(path: &std::path::Path) -> Result<(), String> {
    let fehler = |e: &dyn std::fmt::Display| {
        format!(
            "Bindings-Export nach {} fehlgeschlagen: {e}",
            path.display()
        )
    };
    specta_builder()
        .export(
            Typescript::default().bigint(BigIntExportBehavior::Number),
            path,
        )
        .map_err(|e| fehler(&e))?;
    // lva#1217: auf jedem Rechner dieselben Bytes (Typreihenfolge, Zeilenenden).
    let roh = std::fs::read_to_string(path).map_err(|e| fehler(&e))?;
    std::fs::write(path, bindings_stabil::bindings_stabil(&roh)).map_err(|e| fehler(&e))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run(cli_args: CliArgs) {
    richtlinie::initialisieren();
    // Detect portable mode before anything else
    portable::init();
    // Offline-Paket: auf mehrere ZIPs verteilte Modelle (> 2 GiB) wieder zusammensetzen.
    if let Some(dir) = portable::data_dir() {
        portable_parts::assemble_all(dir);
    }

    // Parse console logging directives from RUST_LOG, falling back to info-level logging
    // when the variable is unset
    let console_filter = build_console_filter();

    let specta_builder = specta_builder();

    #[cfg(debug_assertions)] // <- Only export on non-release builds
    specta_builder
        .export(
            Typescript::default().bigint(BigIntExportBehavior::Number),
            "../src/bindings.ts",
        )
        .expect("Failed to export typescript bindings");
    #[cfg(debug_assertions)]
    if let Ok(roh) = std::fs::read_to_string("../src/bindings.ts") {
        let _ = std::fs::write("../src/bindings.ts", bindings_stabil::bindings_stabil(&roh));
    }

    let invoke_handler = specta_builder.invoke_handler();

    // The headless path must run as its own instance (see the single-instance
    // note below), not forward to an already-running app.
    let headless_mode = cli_args.transcribe_file.is_some()
        || cli_args.list_devices
        || cli_args.list_models
        || !cli_args.provision.is_empty() // portables Offline-Paket
        || cli_args.tts_test
        || cli_args.tts_providers // P3b
        || cli_args.tts_voices // P3b
        || cli_args.tts_bench // P3b
        || cli_args.import_meeting.is_some()
        || !cli_args.import_queue.is_empty() // U7
        || cli_args.dump_meeting.is_some()
        || cli_args.continue_meeting.is_some() // P8a
        || cli_args.make_orphan.is_some()
        || cli_args.bench_search // M4-P4a
        || cli_args.simulate_meeting // M2-P2c2
        || cli_args.eval_notes.is_some() // M1-P1e
        || cli_args.eval_minutes.is_some() // M1-P1k
        || cli_args.reindex_meetings // M4-P4b
        || cli_args.eval_diarization.is_some() // M3-P3a
        || cli_args.eval_chat.is_some() // M4-P4f
        || cli_args.eval_agent // C1
        || cli_args.agent_extract.is_some() // C2
        || cli_args.export_meeting.is_some() // M6-P6a
        || cli_args.followup_draft.is_some() // P6f
        || cli_args.translate_meeting.is_some() // G5
        || cli_args.calendar_dump.is_some() // M5-P5a
        || cli_args.integrations_dump // A1
        || cli_args.audit_dump // A8
        || cli_args.add_youtube.is_some() // A2
        || cli_args.workflow_run.is_some() // B1
        || cli_args.agent_bridge_serve // A7
        || cli_args.detect_mic; // M5-P5c

    // Rebranding-Umzug der App-Daten (Settings, Verlauf, Modelle) — muss vor
    // dem ersten Store-Zugriff laufen und ist idempotent. Lässt sich ein alter
    // Ordner nicht übernehmen, endet der Start hier (lva#1412).
    appdata_migration::migrate_legacy_app_data(headless_mode);

    #[allow(unused_mut)]
    let mut builder = tauri::Builder::default()
        .manage(deep_link::State::default())
        .on_page_load(|webview, payload| {
            beenden::seite_laedt(webview.label(), payload.event());
            deep_link::page_started(webview, payload);
        })
        .device_event_filter(tauri::DeviceEventFilter::Always)
        .plugin(tauri_plugin_dialog::init())
        // Vor dem Log-Plugin: Plugins starten in dieser Reihenfolge, der Schreiber braucht den Ordner.
        .plugin(
            tauri::plugin::Builder::<tauri::Wry>::new("protokollordner")
                .setup(|app, _| {
                    // Nicht aus dem Schreiber heraus senden: Der hält gerade die Sperre des Protokolls.
                    let (fenster, angelegt) = (app.clone(), app.clone());
                    protokolldatei::einrichten(
                        portable::app_log_dir(app).ok(),
                        move |stoerung| {
                            let fenster = fenster.clone();
                            tauri::async_runtime::spawn(async move {
                                let _ = fenster.emit("protokoll-stoerung", stoerung.kuerzel());
                            });
                        },
                        move || {
                            let fenster = angelegt.clone();
                            tauri::async_runtime::spawn(async move {
                                let _ = fenster.emit("protokoll-angelegt", ());
                            });
                        },
                    );
                    Ok(())
                })
                .build(),
        )
        .plugin(
            LogBuilder::new()
                .level(log::LevelFilter::Trace) // Set to most verbose level globally
                .clear_targets()
                .targets([
                    // Console output respects RUST_LOG environment variable. In
                    // headless mode (--transcribe-file/--list-devices/--list-models)
                    // stdout carries only the result (JSON or plain), so send console
                    // logs to stderr instead to keep stdout clean for CI parsing.
                    Target::new(if headless_mode {
                        TargetKind::Stderr
                    } else {
                        TargetKind::Stdout
                    })
                    .filter({
                        let console_filter = console_filter.clone();
                        move |metadata| {
                            console_filter.enabled(metadata) && !protokolldatei::tippt(metadata)
                        }
                    }),
                    // File logs respect the user's settings (stored in FILE_LOG_LEVEL atomic)
                    // Eigener Schreiber statt des Plugin-Ziels: Das würde Vorhandenes leeren und verlängern.
                    Target::new(TargetKind::Dispatch(
                        tauri_plugin_log::fern::Dispatch::new().chain(
                            tauri_plugin_log::fern::Output::writer(
                                Box::new(protokolldatei::Schreiber::neu()),
                                "\n",
                            ),
                        ),
                    ))
                    .filter(|metadata| {
                        let file_level = FILE_LOG_LEVEL.load(Ordering::Relaxed);
                        protokolldatei::erlaubt(metadata, level_filter_from_u8(file_level))
                    }),
                    // Stream logs to the webview (via the `log://log` event) so the
                    // debug panel's live log viewer can show them in real time. Only
                    // active while debug mode is on (its sole consumer), and shares the
                    // file log level so the "Log Level" setting controls verbosity.
                    Target::new(TargetKind::Webview).filter(|metadata| {
                        WEBVIEW_LOG_STREAMING.load(Ordering::Relaxed)
                            && protokolldatei::erlaubt(
                                metadata,
                                level_filter_from_u8(FILE_LOG_LEVEL.load(Ordering::Relaxed)),
                            )
                    }),
                ])
                .build(),
        );

    #[cfg(target_os = "macos")]
    {
        builder = builder.plugin(tauri_nspanel::init());
    }

    // Single-instance forwards CLI args to an already-running Handy and exits.
    // That would make the headless path
    // (--transcribe-file/--list-devices/--list-models) a silent no-op whenever the
    // app is already open, so skip it in headless mode and run a standalone
    // instance instead.
    if !headless_mode {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if deep_link::is_url_launch(&args.iter().skip(1).cloned().collect::<Vec<_>>()) {
                deep_link::receive_args(app, args.iter().skip(1));
                return;
            }
            if args.iter().any(|a| a == "--toggle-transcription") {
                signal_handle::send_transcription_input(app, "transcribe", "CLI");
            } else if args.iter().any(|a| a == "--toggle-post-process") {
                signal_handle::send_transcription_input(app, "transcribe_with_post_process", "CLI");
            } else if args.iter().any(|a| a == "--cancel") {
                crate::utils::cancel_current_operation(app);
            } else if let Some(pos) = args.iter().position(|a| a == "--read-file") {
                // Explorer-Kontextmenü bei bereits laufender App: Dokument
                // öffnen und sofort vorlesen.
                if let Some(path) = args.get(pos + 1).cloned() {
                    show_main_window(app);
                    let tts = app
                        .state::<Arc<managers::tts::TtsManager>>()
                        .inner()
                        .clone();
                    match tts.reading_open(&path) {
                        Ok(_) => {
                            if tts.reading_play().is_err() {
                                log::error!("--read-file play failed");
                            }
                        }
                        Err(_) => log::error!("--read-file open failed: document_read_failed"),
                    }
                }
            } else {
                show_main_window(app);
            }
        }));
    }

    // In-app updates and remembered window geometry. Both are desktop-only and
    // pointless in a headless run (no window, no user to prompt).
    if !headless_mode {
        builder = builder
            .plugin(richtlinie::plugin(tauri_plugin_updater::Builder::new().build()))
            // The recording overlay places itself (overlay.rs) — restoring a
            // saved position would fight that logic, so it is excluded.
            .plugin(
                tauri_plugin_window_state::Builder::default()
                    .with_denylist(&["recording_overlay"])
                    // Never restore the frame flag: the main window is
                    // frameless (`decorations(false)` below) and a state file
                    // saved by an older, framed build would otherwise bring
                    // the native title bar back on top of the in-app one.
                    .with_state_flags(
                        tauri_plugin_window_state::StateFlags::all()
                            .difference(tauri_plugin_window_state::StateFlags::DECORATIONS),
                    )
                    .build(),
            );
    }

    builder
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_os::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_macos_permissions::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_store::Builder::default().build())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(richtlinie::plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec![]),
        )))
        .manage(cli_args.clone())
        .setup(move |app| {
            richtlinie::protokollieren();
            // Auch Headless-Starts entfernen ausschliesslich den eigenen Eintrag.
            if richtlinie::autostart_entfernen(app.handle()).is_err() {
                log::warn!("Autostart nicht entfernt; erneuter Versuch beim naechsten App-Start.");
            }
            specta_builder.mount_events(app);
            // lva#654: Schalter und Grenze des Speicherschutzes auch fuer die Headless-Pfade
            // (sie verlassen diesen Zweig vor `initialize_core_logic`).
            memory_guard::sync_config(app.handle());

            // Headless one-shot path (`--transcribe-file` / `--list-devices` /
            // `--list-models`): initialize only what transcription needs — the
            // store/paths plugins, the model + transcription managers, and the
            // transcribe-cpp backend + accelerator settings — then run on a worker
            // thread and exit. Deliberately skips the window, tray, overlay, audio
            // recorder (so it never opens the mic, even with always_on_microphone),
            // signal handlers, and autostart that initialize_core_logic sets up.
            projekte::versandschutz::profil_installieren(app.handle());
            if headless_mode {
                projekte::versandschutz::headless();
                // TTS-Selbsttest: braucht weder Modelle noch Mikrofon — nur den
                // TtsManager. Misst Serverstart und Synthese, validiert das WAV
                // und beendet den Prozess mit einem CI-tauglichen Exit-Code.
                if cli_args.tts_test
                    || cli_args.tts_providers
                    || cli_args.tts_voices
                    || cli_args.tts_bench
                {
                    let app_handle = app.handle().clone();
                    let args = cli_args.clone();
                    std::thread::spawn(move || {
                        let code = run_headless_guarded(|| {
                            crate::selftest::begin_headless_run();
                            // P3b: Anbieter-Betriebsarten (--tts-providers, --tts-voices,
                            // --tts-bench, --tts-test mit --tts-provider). Ohne sie läuft
                            // das bisherige Fish-Selbsttest unverändert weiter.
                            if let Some(code) =
                                crate::tts_cli::run_provider_modes(&app_handle, &args)
                            {
                                return code;
                            }
                            let tts = managers::tts::TtsManager::new(&app_handle);
                            let text = args.tts_text.clone().unwrap_or_else(|| {
                                "Dies ist der Selbsttest der lokalen Sprachausgabe.".to_string()
                            });
                            let result = tauri::async_runtime::block_on(
                                tts.bench_fetch(&text, args.tts_voice.as_deref()),
                            );
                            let code = match result {
                                Ok((wav, start_ms, tts_ms)) => {
                                    let bytes = wav.len();
                                    if let Some(path) = args.tts_out_wav.as_deref() {
                                        match std::fs::write(path, &wav) {
                                            Ok(()) => eprintln!("wrote {}", path.display()),
                                            Err(e) => eprintln!(
                                                "error: could not write {}: {}",
                                                path.display(),
                                                e
                                            ),
                                        }
                                    }
                                    let payload = serde_json::json!({
                                        "mode": "tts",
                                        "wav_bytes": bytes,
                                        "server_start_ms": start_ms,
                                        "tts_ms": tts_ms,
                                    });
                                    if args.json {
                                        emit_headless_payload(&payload, args.out.as_deref());
                                    } else {
                                        if let Some(path) = args.out.as_deref() {
                                            emit_headless_payload(&payload, Some(path));
                                        }
                                        println!(
                                            "tts ok: {} bytes, server_start={}ms, tts={}ms",
                                            bytes, start_ms, tts_ms
                                        );
                                    }
                                    0
                                }
                                Err(e) => {
                                    eprintln!("error: tts self-test failed: {e}");
                                    1
                                }
                            };
                            // Nur selbst gestartete Server wieder stoppen.
                            tts.stop_server();
                            code
                        });
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                        let _ = std::io::stderr().flush();
                        protokolldatei::beenden(code);
                    });
                    return Ok(());
                }

                // M5-P5a: Kalender lesen (ICS-Datei oder Adresse), Serien
                // expandieren, Termine ausgeben. Keine Datenbank, keine Modelle.
                if cli_args.calendar_dump.is_some() {
                    let args = cli_args.clone();
                    std::thread::spawn(move || {
                        let code = run_headless_guarded(|| run_headless_calendar_dump(&args));
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                        let _ = std::io::stderr().flush();
                        protokolldatei::beenden(code);
                    });
                    return Ok(());
                }

                // A1: Stand des Integrations-Registers als JSON (nur Sandbox).
                if cli_args.integrations_dump {
                    let app_handle = app.handle().clone();
                    let args = cli_args.clone();
                    std::thread::spawn(move || {
                        let code = run_headless_guarded(|| {
                            run_headless_integrations_dump(&app_handle, &args)
                        });
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                        let _ = std::io::stderr().flush();
                        protokolldatei::beenden(code);
                    });
                    return Ok(());
                }

                // A2: YouTube-Link als Quelle anlegen (nur Sandbox, ein oEmbed-Abruf).
                if cli_args.add_youtube.is_some() {
                    let app_handle = app.handle().clone();
                    let args = cli_args.clone();
                    std::thread::spawn(move || {
                        let code =
                            run_headless_guarded(|| run_headless_add_youtube(&app_handle, &args));
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                        let _ = std::io::stderr().flush();
                        protokolldatei::beenden(code);
                    });
                    return Ok(());
                }

                // B1: Trockenlauf einer Workflow-Definition (nur Sandbox, nur lesend).
                if cli_args.workflow_run.is_some() {
                    let app_handle = app.handle().clone();
                    let args = cli_args.clone();
                    std::thread::spawn(move || {
                        let code =
                            run_headless_guarded(|| run_headless_workflow_run(&app_handle, &args));
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                        let _ = std::io::stderr().flush();
                        protokolldatei::beenden(code);
                    });
                    return Ok(());
                }

                // A8: Audit-Dump (nur Sandbox, nur lesend).
                if cli_args.audit_dump {
                    let app_handle = app.handle().clone();
                    let args = cli_args.clone();
                    std::thread::spawn(move || {
                        let code =
                            run_headless_guarded(|| run_headless_audit_dump(&app_handle, &args));
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                        let _ = std::io::stderr().flush();
                        protokolldatei::beenden(code);
                    });
                    return Ok(());
                }

                // A7: Agentenbruecke headless bedienen (nur Sandbox; fuer ctl-Tests gegen die EXE).
                if cli_args.agent_bridge_serve {
                    let app_handle = app.handle().clone();
                    let args = cli_args.clone();
                    std::thread::spawn(move || {
                        let code =
                            run_headless_guarded(|| run_headless_agent_bridge(&app_handle, &args));
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                        let _ = std::io::stderr().flush();
                        protokolldatei::beenden(code);
                    });
                    return Ok(());
                }

                // M5-P5c: Mikrofonnutzung beobachten (Registry, nur lesend).
                // Keine Datenbank, keine Modelle, kein Mikrofonzugriff.
                if cli_args.detect_mic {
                    let args = cli_args.clone();
                    std::thread::spawn(move || {
                        let code = run_headless_guarded(|| run_headless_detect_mic(&args));
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                        let _ = std::io::stderr().flush();
                        protokolldatei::beenden(code);
                    });
                    return Ok(());
                }

                // M4-P4a: Performance des Such-Index auf einer synthetischen
                // Sandbox-DB im Temp-Verzeichnis (nie die produktive meetings.db).
                // Braucht weder Modelle noch Mikrofon; Exit 0 ok, 1 Fehler,
                // 3 wenn ein p95 die 500-ms-Grenze erreicht.
                if cli_args.bench_search {
                    let args = cli_args.clone();
                    std::thread::spawn(move || {
                        let code = run_headless_guarded(|| run_headless_bench_search(&args));
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                        let _ = std::io::stderr().flush();
                        protokolldatei::beenden(code);
                    });
                    return Ok(());
                }

                // M4-P4b: Such-Index neu aufbauen (lexikalisch + Vektoren) und
                // den Embedding-Server am Ende beenden. Braucht kein Mikrofon
                // und kein Sprachmodell fuer die Transkription.
                if cli_args.reindex_meetings {
                    let app_handle = app.handle().clone();
                    let args = cli_args.clone();
                    std::thread::spawn(move || {
                        let code = run_headless_guarded(|| {
                            run_headless_reindex_meetings(&app_handle, &args)
                        });
                        // Nie einen Kindprozess zuruecklassen, auch nach Panik.
                        managers::llm::stop_embedding();
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                        let _ = std::io::stderr().flush();
                        protokolldatei::beenden(code);
                    });
                    return Ok(());
                }

                // M1-P1e: KI-Notizen-Eval (AK3) auf synthetischen Fixtures in
                // einem Sandbox-Store; braucht nur das Sprachmodell.
                if let Some(dir) = cli_args.eval_notes.clone() {
                    let app_handle = app.handle().clone();
                    let args = cli_args.clone();
                    std::thread::spawn(move || {
                        let code = run_headless_guarded(|| {
                            run_headless_eval_notes(&app_handle, &args, &dir)
                        });
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                        let _ = std::io::stderr().flush();
                        protokolldatei::beenden(code);
                    });
                    return Ok(());
                }

                // M1-P1k: Vorlagenwahl und Protokoll auf synthetischen Fixtures in
                // einem Sandbox-Store; braucht nur das Sprachmodell.
                if let Some(dir) = cli_args.eval_minutes.clone() {
                    let app_handle = app.handle().clone();
                    let args = cli_args.clone();
                    std::thread::spawn(move || {
                        let code = run_headless_guarded(|| {
                            run_headless_eval_minutes(&app_handle, &args, &dir)
                        });
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                        let _ = std::io::stderr().flush();
                        protokolldatei::beenden(code);
                    });
                    return Ok(());
                }

                // C1: Werkzeugwahl des lokalen Agenten (60 eingebettete Aufgaben);
                // braucht nur das Sprachmodell.
                if cli_args.eval_agent {
                    let app_handle = app.handle().clone();
                    let args = cli_args.clone();
                    std::thread::spawn(move || {
                        let code =
                            run_headless_guarded(|| run_headless_eval_agent(&app_handle, &args));
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                        let _ = std::io::stderr().flush();
                        protokolldatei::beenden(code);
                    });
                    return Ok(());
                }

                // C2: Extraktion auf einer Fixture mit dem echten lokalen Modell;
                // braucht nur das Sprachmodell.
                if let Some(path) = cli_args.agent_extract.clone() {
                    let app_handle = app.handle().clone();
                    let args = cli_args.clone();
                    std::thread::spawn(move || {
                        let code = run_headless_guarded(|| {
                            run_headless_agent_extract(&app_handle, &args, &path)
                        });
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                        let _ = std::io::stderr().flush();
                        protokolldatei::beenden(code);
                    });
                    return Ok(());
                }

                // M4-P4f: Chat-Eval (AK8) auf synthetischen Fixtures in einem
                // Sandbox-Store; Sprachmodell und Embedding-Server werden am
                // Ende beendet.
                if let Some(dir) = cli_args.eval_chat.clone() {
                    let app_handle = app.handle().clone();
                    let args = cli_args.clone();
                    std::thread::spawn(move || {
                        let code = run_headless_guarded(|| {
                            run_headless_eval_chat(&app_handle, &args, &dir)
                        });
                        // Nach Panik: Embedding-Server ausdruecklich; der
                        // LLM-Server stirbt mit dem Job-Objekt (KILL_ON_JOB_CLOSE).
                        managers::llm::stop_embedding();
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                        let _ = std::io::stderr().flush();
                        protokolldatei::beenden(code);
                    });
                    return Ok(());
                }

                // M3-P3a: Sprechertrennung (DER, AK7) auf Paaren
                // <name>.wav + <name>.rttm; braucht nur das Diarisierungsmodell.
                if let Some(dir) = cli_args.eval_diarization.clone() {
                    let app_handle = app.handle().clone();
                    let args = cli_args.clone();
                    std::thread::spawn(move || {
                        let code = run_headless_guarded(|| {
                            run_headless_eval_diarization(&app_handle, &args, &dir)
                        });
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                        let _ = std::io::stderr().flush();
                        protokolldatei::beenden(code);
                    });
                    return Ok(());
                }

                // G5: Uebersetzung einer Sandbox-Besprechung als neue Fassung.
                if let Some(id) = cli_args.translate_meeting.clone() {
                    let app_handle = app.handle().clone();
                    let args = cli_args.clone();
                    std::thread::spawn(move || {
                        let code = run_headless_guarded(|| {
                            run_headless_translate_meeting(&app_handle, &args, &id)
                        });
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                        let _ = std::io::stderr().flush();
                        protokolldatei::beenden(code);
                    });
                    return Ok(());
                }

                // P6f (B13): Follow-up-Entwurf einer Sandbox-Besprechung.
                if let Some(id) = cli_args.followup_draft.clone() {
                    let app_handle = app.handle().clone();
                    let args = cli_args.clone();
                    std::thread::spawn(move || {
                        let code = run_headless_guarded(|| {
                            run_headless_followup_draft(&app_handle, &args, &id)
                        });
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                        let _ = std::io::stderr().flush();
                        protokolldatei::beenden(code);
                    });
                    return Ok(());
                }

                // Portables Offline-Paket: Modelle vorinstallieren und beenden.
                if !cli_args.provision.is_empty() {
                    let app_handle = app.handle().clone();
                    let ids = cli_args.provision.clone();
                    std::thread::spawn(move || {
                        let code =
                            run_headless_guarded(|| crate::provision::run(&app_handle, &ids));
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                        let _ = std::io::stderr().flush();
                        protokolldatei::beenden(code);
                    });
                    return Ok(());
                }

                // M6-P6a: Export einer Besprechung. Nur lesend: kein Modell,
                // keine Aufnahme, keine Aufraeumarbeiten beim Start.
                if let Some(id) = cli_args.export_meeting.clone() {
                    let app_handle = app.handle().clone();
                    let args = cli_args.clone();
                    std::thread::spawn(move || {
                        let code = run_headless_guarded(|| {
                            run_headless_export_meeting(&app_handle, &args, &id)
                        });
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                        let _ = std::io::stderr().flush();
                        protokolldatei::beenden(code);
                    });
                    return Ok(());
                }

                let app_handle = app.handle().clone();
                let model_manager = Arc::new(
                    ModelManager::new(&app_handle).expect("Failed to initialize model manager"),
                );
                let transcription_manager = Arc::new(
                    TranscriptionManager::new(&app_handle, model_manager.clone())
                        .expect("Failed to initialize transcription manager"),
                );
                app_handle.manage(model_manager);
                app_handle.manage(transcription_manager);
                managers::transcription::init_transcribe_backend();
                managers::transcription::apply_accelerator_settings(&app_handle);

                let handle = app_handle.clone();
                let args = cli_args.clone();
                let meetings_mode = args.import_meeting.is_some()
                    || !args.import_queue.is_empty() // U7
                    || args.dump_meeting.is_some()
                    || args.continue_meeting.is_some()
                    || args.make_orphan.is_some()
                    || args.simulate_meeting;
                std::thread::spawn(move || {
                    let code = if meetings_mode {
                        run_headless_guarded(|| run_headless_meetings(&handle, &args))
                    } else {
                        run_headless_guarded(|| run_headless_transcription(&handle, &args))
                    };
                    // Drop the loaded engine before teardown: ggml-metal's global
                    // device free asserts (SIGABRT) if a model's Metal resources
                    // are still alive at C++ static-destructor time.
                    if let Some(tm) = handle.try_state::<Arc<TranscriptionManager>>() {
                        let _ = tm.unload_model();
                    }
                    // process::exit (not app.exit, which exits 0 regardless) so the
                    // exit code propagates to the shell for CI gating. Flush first
                    // since process::exit runs no destructors / buffer flushes.
                    use std::io::Write;
                    let _ = std::io::stdout().flush();
                    let _ = std::io::stderr().flush();
                    protokolldatei::beenden(code);
                });
                return Ok(());
            }

            // Create main window programmatically so we can set data_directory
            // for portable mode (redirects WebView2 cache to portable Data dir)
            let mut win_builder =
                tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::App("/".into()))
                    .title("Local Voice AI")
                    .additional_browser_args(crate::webview_args::BROWSER_ARGS)
                    // Start size; the persisted geometry (tauri-plugin-window-state)
                    // overrides this from the second launch on.
                    .inner_size(800.0, 600.0)
                    // Deliberately well below the start size: the layout is
                    // responsive down to a single narrow column (sidebar
                    // collapses to icons), so the window may be made small.
                    .min_inner_size(480.0, 420.0)
                    .resizable(true)
                    .maximizable(true)
                    // Frameless: the in-app title bar (App.tsx) is the only
                    // one and carries its own Windows 11 caption buttons, so
                    // the product name is not shown twice. Its close button
                    // calls `close()`, which runs the same CloseRequested
                    // handler below as the native X (hide to tray).
                    .decorations(false)
                    // Centred rather than wherever Windows would cascade it.
                    // The window is built hidden and shown later, so this is
                    // the placement the user sees on first appearance.
                    .center()
                    .visible(false);

            // Set the taskbar icon explicitly. Windows does not fall back to
            // the executable's icon for a window whose icon was never set, so
            // without this the frame kept showing the icon of whatever was
            // baked in previously — and no amount of rebuilding changes that.
            // Embedded at compile time so it cannot go missing next to an
            // unbundled binary.
            match Image::from_bytes(include_bytes!("../icons/128x128.png")) {
                Ok(icon) => win_builder = win_builder.icon(icon).expect("window icon"),
                Err(_) => log::warn!("Could not load the window icon"),
            }

            if let Some(data_dir) = portable::data_dir() {
                win_builder = win_builder.data_directory(data_dir.join("webview"));
            }

            #[allow(unused_variables)]
            let hauptfenster = win_builder.build()?;
            #[cfg(windows)]
            beenden::kanal_beobachten(&hauptfenster);
            #[cfg(windows)]
            if !hauptfenster
                .hwnd()
                .is_ok_and(|h| sitzungsende::beobachten(h, protokolldatei::abschliessen))
            {
                log::warn!("Cannot watch for the end of the Windows session");
            }

            let mut settings = get_settings(app.handle());

            // Vor allem Weiteren: ohne Fenster neu starten oder Hinweis zeigen (lva#1318).
            #[cfg(windows)]
            webview_start::absichern(&hauptfenster, &settings.app_language);

            // Apply the persisted appearance theme to the Windows title bar before
            // the window is shown, so it matches the in-app palette without a flash
            // of the wrong theme. On macOS/Linux, Tauri themes are app-wide and
            // would also affect windows that intentionally keep the system theme.
            #[cfg(target_os = "windows")]
            shortcut::apply_window_theme(app.handle(), settings.theme);

            // CLI --debug flag overrides debug_mode and log level (runtime-only, not persisted)
            if cli_args.debug {
                settings.debug_mode = true;
                settings.log_level = settings::LogLevel::Trace;
            }

            let tauri_log_level: tauri_plugin_log::LogLevel = settings.log_level.into();
            let file_log_level: log::Level = tauri_log_level.into();
            // Store the file log level in the atomic for the filter to use
            FILE_LOG_LEVEL.store(file_log_level.to_level_filter() as u8, Ordering::Relaxed);
            // Only forward logs to the webview while debug mode is on (the live log
            // viewer is the sole consumer and only exists in debug mode). This also
            // honors the runtime `--debug` override applied to `settings` above.
            WEBVIEW_LOG_STREAMING.store(settings.debug_mode, Ordering::Relaxed);
            let app_handle = app.handle().clone();
            app.manage(TranscriptionCoordinator::new(app_handle.clone()));

            initialize_core_logic(&app_handle);

            // Kontextmenü-Eintrag mit dem Setting synchronisieren (aktualisiert
            // auch den EXE-Pfad, wenn Builds wandern).
            #[cfg(windows)]
            if context_menu::sync(settings.tts_context_menu).is_err() {
                log::warn!("context menu sync failed");
            }

            // Kontextmenü-/CLI-Start mit Dokument: öffnen und sofort vorlesen.
            if let Some(path) = cli_args.read_file.clone() {
                let handle = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    let tts = handle
                        .state::<Arc<managers::tts::TtsManager>>()
                        .inner()
                        .clone();
                    match tts.reading_open(&path.to_string_lossy()) {
                        Ok(_) => {
                            if tts.reading_play().is_err() {
                                log::error!("--read-file play failed");
                            }
                        }
                        Err(_) => log::error!("--read-file open failed: document_read_failed"),
                    }
                });
            }

            // Populate the overlay-enabled cache from initial settings so the
            // audio path (overlay::emit_levels, called ~24 Hz during recording)
            // can do a single atomic load instead of reading the Tauri store.
            // Kept in sync by shortcut::change_overlay_style_setting.
            overlay::update_overlay_enabled_cache(
                settings.overlay_style != settings::OverlayStyle::None,
            );

            // Pre-warm GPU/accelerator enumeration on a background thread. The first
            // get_available_accelerators call enumerates ORT execution providers and
            // transcribe-cpp compute devices, which can take a moment; without this
            // the cost is paid synchronously when the user first opens Advanced
            // settings, freezing the UI. Result is cached in a OnceLock.
            std::thread::spawn(|| {
                let _ = crate::managers::transcription::get_available_accelerators();
            });

            // Hide tray icon if --no-tray was passed
            if cli_args.no_tray {
                tray::set_tray_visibility(&app_handle, false);
            }

            // Show main window only if not starting hidden.
            // CLI --start-hidden flag overrides the setting.
            // But if permission onboarding is required, always show the window.
            // After an update confirmed in the GUI, start visible (lva#869).
            // Read on every start so the marker never outlives this launch.
            let nach_update = update_gate::nach_update_zeigen(&app_handle);
            let should_hide = (settings.start_hidden || cli_args.start_hidden) && !nach_update;
            let should_force_show = should_force_show_permissions_window(&app_handle);

            // If start_hidden but tray is disabled, we must show the window
            // anyway. Without a tray icon, the dock is the only way back in.
            let tray_available = settings.show_tray_icon && !cli_args.no_tray;
            if should_force_show || !should_hide || !tray_available {
                show_main_window(&app_handle);
            }

            if deep_link::is_url_launch(&std::env::args().skip(1).collect::<Vec<_>>()) {
                deep_link::receive_args(&app_handle, std::env::args().skip(1));
            }

            Ok(())
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                let _res = window.hide();

                #[cfg(target_os = "macos")]
                {
                    let settings = get_settings(window.app_handle());
                    let tray_visible =
                        settings.show_tray_icon && !window.app_handle().state::<CliArgs>().no_tray;
                    if tray_visible {
                        // Tray is available: hide the dock icon, app lives in the tray
                        let res = window
                            .app_handle()
                            .set_activation_policy(tauri::ActivationPolicy::Accessory);
                        if let Err(e) = res {
                            log::error!("Failed to set activation policy: {}", e);
                        }
                    }
                    // No tray: keep the dock icon visible so the user can reopen
                }
            }
            tauri::WindowEvent::ThemeChanged(theme) => {
                log::info!("Theme changed to: {:?}", theme);
                // Re-apply the current tray state with the new theme's icon set
                utils::refresh_tray_icon(window.app_handle());
            }
            _ => {}
        })
        .invoke_handler(invoke_handler)
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| match &event {
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Opened { urls } => {
                for url in urls {
                    deep_link::receive(app, url.as_str());
                }
            }
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => {
                show_main_window(app);
            }
            // Teardown transcribe.cpp before exit
            tauri::RunEvent::Exit => {
                managers::llm::abo::beenden();
                model_lifecycle::begin_exit();
                // B2: die Workflow-Arbeiter zuerst (hoechstens 3 s); ein laufender Lauf wird
                // beim naechsten Start fortgesetzt.
                if let Some(hub) = app.try_state::<Arc<managers::workflows::hub::WorkflowHub>>() {
                    hub.shutdown();
                }
                if let Some(tm) = app.try_state::<Arc<TranscriptionManager>>() {
                    let _ = tm.unload_model();
                }
                model_lifecycle::unload_ollama_on_exit();
                // Der lokale Sprachmodell-Server ist unser Kind: er stirbt mit
                // der App, ueber seine PID, nie ueber den Prozessnamen.
                if let Some(llm) = app.try_state::<Arc<managers::llm::LocalLlmServer>>() {
                    llm.stop();
                }
                // M4-P4b: der Embedding-Server ebenso.
                managers::llm::stop_embedding();
                // Kein Serverprozess ueberlebt die Anwendung — auch keiner,
                // den wir nur adoptiert haben. Er haelt rund 17 GB VRAM, und
                // nach dem Ende der App gibt es niemanden mehr, der ihn
                // beenden koennte: der Nutzer muesste in den Taskmanager.
                // `stop_server` beendet den eigenen Prozessbaum UND alles,
                // was noch auf dem TTS-Port lauscht.
                if let Some(tts) = app.try_state::<Arc<managers::tts::TtsManager>>() {
                    tts.stop_server();
                }
                protokolldatei::abschliessen();
            }
            _ => {}
        });
}

// M5-P5a: `--calendar-dump <datei|url> [--from D] [--to D]`. Liest einen
// Kalender wie der Sync-Dienst (Abruf, Parser, Serienexpansion) und gibt die
// Termine im Fenster aus; die Adresse erscheint nie in der Ausgabe. JSON auf
// stdout mit `--json`, sonst eine Tabelle; `--out` schreibt das JSON in eine
// Datei (das Release-Binary hat kein Konsolen-Subsystem). Exit 0 gelesen,
// 1 Lese-/Abruf-/Parse-Fehler, 2 falscher Aufruf.
fn run_headless_calendar_dump(args: &CliArgs) -> i32 {
    let target = args.calendar_dump.clone().unwrap_or_default();
    let (code, payload) = managers::calendar::dump::run_cli(
        &target,
        args.cal_from.as_deref(),
        args.cal_to.as_deref(),
        chrono::Utc::now().timestamp_millis(),
    );
    if let Some(error) = payload.get("error").and_then(|e| e.as_str()) {
        eprintln!("error: calendar-dump failed: {error}");
    }
    if args.json {
        emit_headless_payload(&payload, args.out.as_deref());
    } else {
        println!("{}", managers::calendar::dump::format_table(&payload));
        if let Some(path) = args.out.as_deref() {
            match std::fs::write(
                path,
                serde_json::to_string_pretty(&payload).unwrap_or_default(),
            ) {
                Ok(()) => eprintln!("wrote {}", path.display()),
                Err(e) => eprintln!("error: could not write {}: {}", path.display(), e),
            }
        }
    }
    code
}

// A1: `--integrations-dump [--json] [--out F]`. Nur mit Sandbox
// (`LVA_MEETINGS_DIR`): der Aufruf oeffnet und migriert den Store dort und liest
// nie die produktive Datenbank. Geheimnisse erscheinen nur als Zustand.
fn run_headless_integrations_dump(app: &AppHandle, args: &CliArgs) -> i32 {
    use managers::meetings::store::MeetingStore;

    crate::selftest::begin_headless_run();
    let sandbox = std::env::var(managers::meetings::MEETINGS_DIR_ENV)
        .ok()
        .filter(|v| !v.trim().is_empty());
    if sandbox.is_none() {
        eprintln!(
            "error: --integrations-dump requires {} (sandbox); it never reads the productive store",
            managers::meetings::MEETINGS_DIR_ENV
        );
        return 2;
    }
    let store = match MeetingStore::new(app) {
        Ok(store) => store,
        Err(e) => {
            eprintln!("error: meetings store unavailable: {e}");
            return 1;
        }
    };
    let conn = match store.get_connection() {
        Ok(conn) => conn,
        Err(e) => {
            eprintln!("error: {e}");
            return 1;
        }
    };
    let secrets_dir = managers::calendar::secret::secrets_dir_for(app).ok();
    let payload = match managers::integrations::dump::build(
        &conn,
        secrets_dir.as_deref(),
        Some(store.db_path()),
    ) {
        Ok(payload) => payload,
        Err(e) => {
            eprintln!("error: integrations-dump failed: {e}");
            return 1;
        }
    };
    if args.json {
        emit_headless_payload(&payload, args.out.as_deref());
    } else {
        println!("{}", managers::integrations::dump::format_table(&payload));
        if let Some(path) = args.out.as_deref() {
            if let Err(e) = std::fs::write(
                path,
                serde_json::to_string_pretty(&payload).unwrap_or_default(),
            ) {
                eprintln!("error: could not write {}: {}", path.display(), e);
            }
        }
    }
    0
}

// A8: `--audit-dump [--audit-limit N] [--json] [--out F]`. Nur mit Sandbox
// (`LVA_MEETINGS_DIR`): der Aufruf oeffnet und migriert den Store dort und liest nie die
// produktive Datenbank. Das Audit enthaelt nie Geheimnisse.
fn run_headless_audit_dump(app: &AppHandle, args: &CliArgs) -> i32 {
    use managers::meetings::store::MeetingStore;

    crate::selftest::begin_headless_run();
    let sandbox = std::env::var(managers::meetings::MEETINGS_DIR_ENV)
        .ok()
        .filter(|v| !v.trim().is_empty());
    if sandbox.is_none() {
        eprintln!(
            "error: --audit-dump requires {} (sandbox); it never reads the productive store",
            managers::meetings::MEETINGS_DIR_ENV
        );
        return 2;
    }
    let store = match MeetingStore::new(app) {
        Ok(store) => store,
        Err(e) => {
            eprintln!("error: meetings store unavailable: {e}");
            return 1;
        }
    };
    let conn = match store.get_connection() {
        Ok(conn) => conn,
        Err(e) => {
            eprintln!("error: {e}");
            return 1;
        }
    };
    let payload = match managers::integrations::dump::build_audit(
        &conn,
        Some(store.db_path()),
        args.audit_limit,
    ) {
        Ok(payload) => payload,
        Err(e) => {
            eprintln!("error: audit-dump failed: {e}");
            return 1;
        }
    };
    if args.json {
        emit_headless_payload(&payload, args.out.as_deref());
    } else {
        println!(
            "{}",
            managers::integrations::dump::format_audit_table(&payload)
        );
        if let Some(path) = args.out.as_deref() {
            if let Err(e) = std::fs::write(
                path,
                serde_json::to_string_pretty(&payload).unwrap_or_default(),
            ) {
                eprintln!("error: could not write {}: {}", path.display(), e);
            }
        }
    }
    0
}

// A7: `--agent-bridge-serve [--seconds N]`. Nur mit Sandbox (`LVA_MEETINGS_DIR`): bedient die
// Pipe der Agentenbruecke gegen die Sandbox-Datenbank und meldet `AGENT_BRIDGE_READY pipe=...`.
// Mit `LVA_AGENT_TEST_TOOLS=1` stehen Echo-Werkzeuge bereit; sonst gibt es keine Werkzeuge.
fn run_headless_agent_bridge(app: &AppHandle, args: &CliArgs) -> i32 {
    use managers::meetings::store::MeetingStore;

    crate::selftest::begin_headless_run();
    let sandbox = std::env::var(managers::meetings::MEETINGS_DIR_ENV)
        .ok()
        .filter(|v| !v.trim().is_empty());
    if sandbox.is_none() {
        eprintln!(
            "error: --agent-bridge-serve requires {} (sandbox); it never serves the productive store",
            managers::meetings::MEETINGS_DIR_ENV
        );
        return 2;
    }
    let store = match MeetingStore::new(app) {
        Ok(store) => Arc::new(store),
        Err(e) => {
            eprintln!("error: meetings store unavailable: {e}");
            return 1;
        }
    };
    let mut handlers: Vec<Arc<dyn agent_bridge::catalog::ToolHandler>> = Vec::new();
    if agent_bridge::test_tools::test_tools_enabled() {
        // A7: nur Echo-Werkzeuge (ctl-Exit-Codes, Rechte, Freigaben ohne echte Wirkung).
        handlers.push(Arc::new(agent_bridge::test_tools::EchoTools));
    } else if let Some(dir) = sandbox.as_deref() {
        // A8: die echten Handler gegen die Sandbox-Datenbank, mit der Attrappe des Hosts
        // (keine Warteschlange, kein Recorder, ein Testton statt der Sprach-Engine).
        let pages =
            agent_bridge::tools::sandbox::SandboxHost::pages_dir_for(std::path::Path::new(dir));
        let host = Arc::new(agent_bridge::tools::sandbox::SandboxHost::new(
            store.clone(),
            pages,
        ));
        host.start_workflow_worker(); // B8: Laeufe der Automationen werden fertig
        handlers.push(Arc::new(agent_bridge::tools::AppTools::new(
            store.clone(),
            host,
        )));
    }
    agent_bridge::runtime::run_headless(store, handlers, args.seconds)
}

// A2: `--add-youtube URL [--json] [--out F]`. Nur mit Sandbox
// (`LVA_MEETINGS_DIR`): der Aufruf oeffnet und migriert den Store dort und schreibt
// nie in die produktive Datenbank. Genau ein oEmbed-Abruf (Zeitlimit 10 s).
fn run_headless_add_youtube(app: &AppHandle, args: &CliArgs) -> i32 {
    use managers::meetings::store::MeetingStore;
    use managers::youtube::source::{add_youtube_source, AddOptions};
    use managers::youtube::YoutubeError;

    crate::selftest::begin_headless_run();
    let Some(url) = args.add_youtube.clone() else {
        return 2;
    };
    let sandbox = std::env::var(managers::meetings::MEETINGS_DIR_ENV)
        .ok()
        .filter(|v| !v.trim().is_empty());
    if sandbox.is_none() {
        eprintln!(
            "error: --add-youtube requires {} (sandbox); it never writes to the productive store",
            managers::meetings::MEETINGS_DIR_ENV
        );
        return 2;
    }
    let store = match MeetingStore::new(app) {
        Ok(store) => store,
        Err(e) => {
            eprintln!("error: meetings store unavailable: {e}");
            return 1;
        }
    };
    let options = AddOptions::production();
    let started = std::time::Instant::now();
    let result = tauri::async_runtime::block_on(add_youtube_source(&store, &url, None, &options));
    match result {
        Ok(added) => {
            println!("MEETING_ID={}", added.meeting.id);
            let payload = serde_json::json!({
                "meeting_id": added.meeting.id,
                "source": added.meeting.source,
                "video_id": added.video.video_id,
                "url": added.video.canonical_url(),
                "title": added.meta.title,
                "channel": added.meta.channel,
                "thumbnail_url": added.meta.thumbnail_url,
                "oembed_ms": started.elapsed().as_millis() as u64,
                "db": store.db_path().display().to_string(),
            });
            if args.json || args.out.is_some() {
                emit_headless_payload(&payload, args.out.as_deref());
            } else {
                println!("TITLE={}", added.meta.title);
                println!("CHANNEL={}", added.meta.channel);
            }
            0
        }
        Err(e) => {
            eprintln!("error: {} ({})", e, e.code());
            match e {
                YoutubeError::Link(_) | YoutubeError::Project | YoutubeError::Busy => 2,
                YoutubeError::Unavailable
                | YoutubeError::RateLimited
                | YoutubeError::Timeout
                | YoutubeError::Network(_)
                | YoutubeError::Http(_)
                | YoutubeError::BadResponse(_) => 3,
                _ => 1,
            }
        }
    }
}

// B1: `--workflow-run FILE --dry-run [--json] [--out F]`. Nur mit Sandbox
// (`LVA_MEETINGS_DIR`): der Aufruf oeffnet und migriert den Store dort und liest nur
// das Register. Plant die Definition (kein Baustein laeuft, nichts wird geschrieben,
// kein Modell startet). Exit 0 / 3 siehe `managers::workflows::cli`, 2 falscher Aufruf.
fn run_headless_workflow_run(app: &AppHandle, args: &CliArgs) -> i32 {
    use managers::meetings::store::MeetingStore;
    use managers::workflows::cli as wf_cli;

    crate::selftest::begin_headless_run();
    let Some(path) = args.workflow_run.clone() else {
        return 2;
    };
    if !args.dry_run {
        eprintln!("error: --workflow-run runs only together with --dry-run in this version (nothing is executed)");
        return 2;
    }
    let sandbox = std::env::var(managers::meetings::MEETINGS_DIR_ENV)
        .ok()
        .filter(|v| !v.trim().is_empty());
    if sandbox.is_none() {
        eprintln!(
            "error: --workflow-run requires {} (sandbox); it never reads the productive store",
            managers::meetings::MEETINGS_DIR_ENV
        );
        return 2;
    }
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("error: could not read {}: {e}", path.display());
            return 2;
        }
    };
    let store = match MeetingStore::new(app) {
        Ok(store) => store,
        Err(e) => {
            eprintln!("error: meetings store unavailable: {e}");
            return 1;
        }
    };
    let conn = match store.get_connection() {
        Ok(conn) => conn,
        Err(e) => {
            eprintln!("error: {e}");
            return 1;
        }
    };
    let result = wf_cli::dry_run(&conn, &text);
    if args.json {
        emit_headless_payload(&result.payload, args.out.as_deref());
    } else {
        println!("{}", wf_cli::format_text(&result));
        if let Some(path) = args.out.as_deref() {
            if let Err(e) = std::fs::write(
                path,
                serde_json::to_string_pretty(&result.payload).unwrap_or_default(),
            ) {
                eprintln!("error: could not write {}: {}", path.display(), e);
            }
        }
    }
    result.exit_code
}

// M5-P5c: `--detect-mic --seconds N [--all-apps] [--json] [--out F]`. Beobachtet
// N Sekunden lang, welche Programme das Mikrofon oeffnen, mit denselben Regeln
// wie der Watcher (5 s Entprellung, Eigenfilter, Leichen, webview2), nur mit
// 1 s statt 2 s Abfrageabstand, damit eine Messung nach dem Oeffnen schneller
// ein Ergebnis hat. `--all-apps` meldet auch Programme ausserhalb des
// Katalogs. Nur lesend. Exit 0 beobachtet, 1 Registry nicht lesbar,
// 2 falscher Aufruf.
fn run_headless_detect_mic(args: &CliArgs) -> i32 {
    let (code, payload) = managers::meeting_detect::run_cli(
        args.seconds.unwrap_or(15),
        args.all_apps,
        std::time::Duration::from_secs(1),
    );
    if let Some(error) = payload.get("error").and_then(|e| e.as_str()) {
        eprintln!("error: detect-mic failed: {error}");
    }
    if args.json {
        emit_headless_payload(&payload, args.out.as_deref());
    } else {
        println!("{}", managers::meeting_detect::format_table(&payload));
        if let Some(path) = args.out.as_deref() {
            if let Err(e) = std::fs::write(
                path,
                serde_json::to_string_pretty(&payload).unwrap_or_default(),
            ) {
                eprintln!("error: could not write {}: {}", path.display(), e);
            }
        }
    }
    code
}

// M4-P4a: `--bench-search`. Misst Listensuche, Wortsuche und hybride Suche auf
// einer synthetischen Sandbox-Datenbank (Temp-Ordner, wird danach geloescht).
// Ausgabe wie die anderen Headless-Laeufe: JSON auf stdout und mit `--out` in
// eine Datei (das Release-Binary hat kein Konsolen-Subsystem). Exit 0 bestanden,
// 1 Fehler, 3 wenn `ui_search_p95_ms` oder `hybrid_p95_ms` 500 ms erreichen.
fn run_headless_bench_search(args: &CliArgs) -> i32 {
    let (code, payload) = managers::meetings::search::bench::run_cli(
        args.meetings,
        args.chunks,
        args.repeat,
        args.bench_dir.clone(),
    );
    if let Some(error) = payload.get("error").and_then(|e| e.as_str()) {
        eprintln!("error: bench-search failed: {error}");
    }
    emit_headless_payload(&payload, args.out.as_deref());
    code
}

// M6-P6a: `--export-meeting <id> --format <f> --out <datei>`. Liest die
// Besprechung (`LVA_MEETINGS_DIR` wird beachtet) und schreibt sie im Format;
// ohne Modell, ohne Aufraeumen beim Start. Exit 0 ok, 1 Fehler, 2 Eingabe
// (unbekannte Besprechung oder Format, kein --out).
fn run_headless_export_meeting(app: &AppHandle, args: &CliArgs, id: &str) -> i32 {
    use managers::meetings::export::{build_bundle, write_export, ExportFormat, ExportParts};
    use managers::meetings::store::MeetingStore;

    crate::selftest::begin_headless_run();
    let Some(out) = args.out.as_deref() else {
        eprintln!("error: --export-meeting needs --out <file>");
        return 2;
    };
    let format = match args.format.as_deref() {
        Some(name) => match ExportFormat::from_extension(name) {
            Some(format) => format,
            None => {
                eprintln!(
                    "error: unknown --format '{name}' (md, txt, docx, html, pdf, srt, vtt, json)"
                );
                return 2;
            }
        },
        None => ExportFormat::from_path(out),
    };
    let store = match MeetingStore::new(app) {
        Ok(store) => store,
        Err(e) => {
            eprintln!("error: meetings store unavailable: {e}");
            return 1;
        }
    };
    let bundle = match build_bundle(&store, id) {
        Ok(bundle) => bundle,
        Err(e) if e.starts_with("meeting_not_found") => {
            eprintln!("error: no meeting {id}");
            return 2;
        }
        Err(e) => {
            eprintln!("error: {e}");
            return 1;
        }
    };
    match write_export(out, format, &bundle, &ExportParts::all()) {
        Ok(()) => {
            eprintln!("wrote {}", out.display());
            0
        }
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

// G5: `--translate-meeting <id> --target-language <code>`. Uebersetzt die aktive Fassung einer
// Sandbox-Besprechung (`LVA_MEETINGS_DIR` ist Pflicht) mit dem eingestellten oder per `--model`
// gewaehlten lokalen Sprachmodell als NEUE Fassung. Beweis fuer "nie destruktiv": Hash der
// Original-Segmente vor und nach dem Lauf, Fassungsliste (das Original bleibt aktiv). Server und
// Speicherwaechter wie in `run_headless_followup_draft`; der Server wird am Ende gestoppt.
// Ausgabe: JSON auf stdout, mit `--out` auch in eine Datei. Exit 0 uebersetzt, 3 nichts zu
// uebersetzen oder verworfen, 1 Fehler, 2 Eingabe (keine Sandbox, unbekannte Besprechung,
// keine Zielsprache).
fn run_headless_translate_meeting(app: &AppHandle, args: &CliArgs, id: &str) -> i32 {
    use managers::meetings::store::MeetingStore;
    use managers::meetings::variants;
    use std::hash::{Hash, Hasher};

    crate::selftest::begin_headless_run();
    let sandbox = std::env::var(managers::meetings::MEETINGS_DIR_ENV)
        .ok()
        .filter(|v| !v.trim().is_empty());
    if sandbox.is_none() {
        eprintln!(
            "error: --translate-meeting requires {} (sandbox); it never reads the productive store",
            managers::meetings::MEETINGS_DIR_ENV
        );
        return 2;
    }
    let Some(target) = args
        .target_language
        .as_deref()
        .and_then(managers::meetings::language::normalize_code)
    else {
        eprintln!("error: --translate-meeting needs --target-language <code> (for example de)");
        return 2;
    };
    let mut settings = get_settings(app);
    if let Some(model) = args.model.as_deref().filter(|m| !m.trim().is_empty()) {
        managers::meetings::notes::eval::apply_model_override(&mut settings, model.trim());
    }
    let store = match MeetingStore::new(app) {
        Ok(store) => Arc::new(store),
        Err(e) => {
            eprintln!("error: meetings store unavailable: {e}");
            return 1;
        }
    };
    match store.get_meeting(id) {
        Ok(Some(_)) => {}
        Ok(None) => {
            eprintln!("error: no meeting {id}");
            return 2;
        }
        Err(e) => {
            eprintln!("error: {e}");
            return 1;
        }
    }
    let llm_runtime = match managers::llm::LlmRuntimeManager::new(app) {
        Ok(runtime) => {
            runtime.set_model_dirs(settings::get_settings(app).llm_model_dirs);
            Arc::new(runtime)
        }
        Err(e) => {
            eprintln!("error: LLM runtime unavailable: {e}");
            return 1;
        }
    };
    let llm_server = Arc::new(managers::llm::LocalLlmServer::new());
    managers::llm::install_globals(llm_runtime, llm_server.clone());
    {
        let llm = llm_server.clone();
        process_guard::spawn_memory_watchdog(move |free_mb| {
            llm.stop();
            eprintln!("error: memory watchdog stopped the LLM server at {free_mb} MB free");
        });
    }
    let (source, original_segments, hash_before) = {
        let mut conn = match store.get_connection() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("error: {e}");
                return 1;
            }
        };
        let list = match variants::list(&mut conn, id) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("error: {e}");
                return 1;
            }
        };
        let Some(active) = list.into_iter().find(|v| v.active) else {
            eprintln!("error: meeting {id} has no transcript");
            return 3;
        };
        let (_, segments) = match variants::get_segments(&conn, &active.id) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("error: {e}");
                return 1;
            }
        };
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        serde_json::to_string(&segments)
            .unwrap_or_default()
            .hash(&mut hasher);
        (active, segments, hasher.finish())
    };
    let started = std::time::Instant::now();
    // Hotfix 0.21.1 (#73): derselbe Weg wie der Command `transcript_variant_translate`
    // (`translate_job`: Auftrag auf eigenem Thread mit grossem Stack), aufgerufen wie die
    // Huelle des Commands es tut -- per `spawn` von einem Thread mit nur 1 MiB Stack (der
    // Haupt-Thread unter Windows). Beleg, dass das Release-Binary den Aufruf ohne
    // Stack-Ueberlauf uebersteht (`STATUS_STACK_OVERFLOW` in 0.21.0).
    let emit: managers::meetings::job::EmitFn = Arc::new(|event| {
        if let managers::meetings::recorder::MeetingEvent::Progress { done, total, .. } = event {
            eprintln!("translate: block {done}/{total}");
        }
    });
    let result = {
        let (store, settings, id, source_id, target) = (
            Arc::clone(&store),
            Arc::new(settings),
            id.to_string(),
            source.id.clone(),
            target.clone(),
        );
        let caller = std::thread::Builder::new()
            .name("translate-command-caller".to_string())
            .stack_size(1024 * 1024)
            .spawn(move || {
                tauri::async_runtime::block_on(tauri::async_runtime::spawn(async move {
                    commands::meeting_variants::translate_job(
                        emit, settings, store, id, source_id, target,
                    )
                    .await
                }))
            });
        match caller.map(|handle| handle.join()) {
            Ok(Ok(Ok(result))) => result,
            Ok(Ok(Err(e))) => Err(format!("translate_task_failed: {e}")),
            Ok(Err(_)) => Err("translate_caller_panicked".to_string()),
            Err(e) => Err(format!("translate_caller_not_started: {e}")),
        }
    };
    llm_server.stop();
    let elapsed_ms = started.elapsed().as_millis() as u64;
    match result {
        Ok(variant) => {
            let (hash_after, excerpt, report) = {
                let conn = match store.get_connection() {
                    Ok(c) => c,
                    Err(e) => {
                        eprintln!("error: {e}");
                        return 1;
                    }
                };
                let after = variants::get_segments(&conn, &source.id)
                    .map(|(_, s)| s)
                    .unwrap_or_default();
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                serde_json::to_string(&after)
                    .unwrap_or_default()
                    .hash(&mut hasher);
                let translated = variants::get_segments(&conn, &variant.id)
                    .map(|(_, s)| s)
                    .unwrap_or_default();
                let excerpt: Vec<serde_json::Value> = original_segments
                    .iter()
                    .zip(translated.iter())
                    .take(12)
                    .map(|(o, t)| {
                        serde_json::json!({
                            "segment_index": o.segment_index,
                            "start_ms": o.start_ms,
                            "original": o.text,
                            "translation": t.text,
                        })
                    })
                    .collect();
                let report = variants::get_meta(&conn, &variant.id)
                    .ok()
                    .flatten()
                    .and_then(|m| serde_json::from_str::<serde_json::Value>(&m).ok());
                (hasher.finish(), excerpt, report)
            };
            let all = store
                .get_connection()
                .ok()
                .and_then(|mut conn| variants::list(&mut conn, id).ok())
                .unwrap_or_default();
            let payload = serde_json::json!({
                "meeting_id": id,
                "source_variant": source.id,
                "source_language": source.language,
                "target_language": target,
                "original_unchanged": hash_before == hash_after,
                "original_still_active": all.iter().any(|v| v.id == source.id && v.active),
                "translation": variant,
                "variants": all,
                "report": report,
                "excerpt": excerpt,
                "elapsed_ms": elapsed_ms,
            });
            emit_headless_payload(&payload, args.out.as_deref());
            0
        }
        Err(code) => {
            eprintln!("error: translation failed: {code}");
            if code.starts_with("translate_empty")
                || code.starts_with("translate_rejected")
                || code.starts_with("translate_same_language")
            {
                3
            } else {
                1
            }
        }
    }
}

// P6f (B13): `--followup-draft <id>`. Entwurf der Follow-up-Mail einer
// Sandbox-Besprechung (`LVA_MEETINGS_DIR` ist Pflicht, damit nie die
// produktive meetings.db gelesen wird) mit dem eingestellten oder per
// `--model` gewaehlten lokalen Sprachmodell. Globale Zugriffe des lokalen
// Servers und Speicherwaechter wie in `run_headless_eval_notes`; der Server
// wird am Ende gestoppt. Ausgabe: JSON (`to`, `subject`, `body_text`) auf
// stdout, mit `--out` auch in eine Datei. Exit 0 Entwurf, 3 kein Inhalt oder
// leere Antwort, 1 Fehler, 2 Eingabe (keine Sandbox, unbekannte Besprechung).
fn run_headless_followup_draft(app: &AppHandle, args: &CliArgs, id: &str) -> i32 {
    use managers::meetings::followup::{draft, RunLimits, CODE_EMPTY, CODE_NO_CONTENT};
    use managers::meetings::mail::participant_recipients;
    use managers::meetings::store::MeetingStore;

    crate::selftest::begin_headless_run();
    let sandbox = std::env::var(managers::meetings::MEETINGS_DIR_ENV)
        .ok()
        .filter(|v| !v.trim().is_empty());
    if sandbox.is_none() {
        eprintln!(
            "error: --followup-draft requires {} (sandbox); it never reads the productive store",
            managers::meetings::MEETINGS_DIR_ENV
        );
        return 2;
    }
    let mut settings = get_settings(app);
    if let Some(model) = args.model.as_deref().filter(|m| !m.trim().is_empty()) {
        managers::meetings::notes::eval::apply_model_override(&mut settings, model.trim());
    }
    let store = match MeetingStore::new(app) {
        Ok(store) => Arc::new(store),
        Err(e) => {
            eprintln!("error: meetings store unavailable: {e}");
            return 1;
        }
    };
    match store.get_meeting(id) {
        Ok(Some(_)) => {}
        Ok(None) => {
            eprintln!("error: no meeting {id}");
            return 2;
        }
        Err(e) => {
            eprintln!("error: {e}");
            return 1;
        }
    }
    let llm_runtime = match managers::llm::LlmRuntimeManager::new(app) {
        Ok(runtime) => {
            runtime.set_model_dirs(settings::get_settings(app).llm_model_dirs);
            Arc::new(runtime)
        }
        Err(e) => {
            eprintln!("error: LLM runtime unavailable: {e}");
            return 1;
        }
    };
    let llm_server = Arc::new(managers::llm::LocalLlmServer::new());
    managers::llm::install_globals(llm_runtime, llm_server.clone());
    {
        let llm = llm_server.clone();
        process_guard::spawn_memory_watchdog(move |free_mb| {
            llm.stop();
            eprintln!("error: memory watchdog stopped the LLM server at {free_mb} MB free");
        });
    }
    let (recipients, addressee) =
        match participant_recipients(&store, id, &settings.meeting_self_emails) {
            Ok(r) if !r.names.is_empty() => {
                let names = r.names.join(", ");
                (r, names)
            }
            Ok(r) => (r, "die Teilnehmenden".to_string()),
            Err(e) => {
                eprintln!("error: {e}");
                return 1;
            }
        };
    let result = tauri::async_runtime::block_on(draft(
        &settings,
        store.clone(),
        id,
        &addressee,
        recipients.emails,
        RunLimits::default(),
    ));
    llm_server.stop();
    match result {
        Ok(d) => {
            let payload = serde_json::json!({
                "to": d.to,
                "subject": d.subject,
                "body_text": d.body_text,
            });
            emit_headless_payload(&payload, args.out.as_deref());
            0
        }
        Err(e) => {
            eprintln!("error: follow-up draft failed: {e}");
            if e.code == CODE_NO_CONTENT || e.code == CODE_EMPTY {
                3
            } else {
                1
            }
        }
    }
}

// M4-P4b: `--reindex-meetings [--seed-meetings DIR]`. Baut den Such-Index der
// Besprechungen (`LVA_MEETINGS_DIR` wird beachtet) neu auf: Chunks und FTS
// sofort, dann Vektoren ueber den Embedding-Server, der am Ende beendet wird.
// Ausgabe wie die anderen Headless-Laeufe: JSON auf stdout und mit `--out` in
// eine Datei. Exit 0 fertig (ohne Modell nur lexikalisch), 1 Fehler, 2 falscher
// Aufruf, 3 Modell vorhanden, aber nicht alle Chunks eingebettet.
fn run_headless_reindex_meetings(app: &AppHandle, args: &CliArgs) -> i32 {
    crate::selftest::begin_headless_run();
    use managers::meetings::search::{embed::LlamaEmbedder, indexer, vectors::global_cache};
    use managers::meetings::store::MeetingStore;

    let sandbox = std::env::var(managers::meetings::MEETINGS_DIR_ENV)
        .ok()
        .filter(|v| !v.trim().is_empty());
    if args.seed_meetings.is_some() && sandbox.is_none() {
        eprintln!(
            "error: --seed-meetings writes test meetings and requires {} (sandbox)",
            managers::meetings::MEETINGS_DIR_ENV
        );
        return 2;
    }
    let store = match MeetingStore::new(app) {
        Ok(store) => Arc::new(store),
        Err(e) => {
            eprintln!("error: meetings store unavailable: {e}");
            return 1;
        }
    };
    eprintln!("DB={}", store.db_path().display());
    let mut seeded = 0usize;
    if let Some(dir) = args.seed_meetings.as_deref() {
        match seed_meetings_from_fixtures(&store, dir) {
            Ok(n) => seeded = n,
            Err(e) => {
                eprintln!("error: --seed-meetings failed: {e}");
                return 1;
            }
        }
    }
    let runtime = match managers::llm::LlmRuntimeManager::new(app) {
        Ok(runtime) => {
            runtime.set_model_dirs(settings::get_settings(app).llm_model_dirs);
            Arc::new(runtime)
        }
        Err(e) => {
            eprintln!("error: llm runtime unavailable: {e}");
            return 1;
        }
    };
    managers::llm::install_globals(runtime, Arc::new(managers::llm::LocalLlmServer::new()));
    // Auch headless gilt der Speicherwaechter: faellt der freie RAM unter die
    // Notgrenze, wird der Embedding-Server beendet (die Charge scheitert dann
    // mit einem Code, nichts Halbes wird gespeichert).
    process_guard::spawn_memory_watchdog(|free_mb| {
        managers::llm::stop_embedding();
        eprintln!("memory watchdog stopped the embedding server at {free_mb} MB free");
    });
    let embed = Arc::new(LlamaEmbedder::new(managers::llm::EMBED_MODEL_ID));
    let report = indexer::reindex_all(store.clone(), embed, global_cache(), true, &|| {
        managers::llm::embedding_pid()
    });
    managers::llm::stop_embedding();
    match report {
        Ok(report) => {
            let mut payload = serde_json::to_value(&report).unwrap_or_default();
            payload["mode"] = serde_json::json!("reindex_meetings");
            payload["seeded"] = serde_json::json!(seeded);
            payload["db"] = serde_json::json!(store.db_path().display().to_string());
            payload["embed_server_running"] = serde_json::json!(managers::llm::embedding_running());
            emit_headless_payload(&payload, args.out.as_deref());
            if report.model_ready && report.vectors != report.chunks {
                3
            } else {
                0
            }
        }
        Err(e) => {
            eprintln!("error: reindex failed: {e}");
            1
        }
    }
}

/// Eine Besprechungs-Fixture (Format der M1-Eval, `tests/fixtures/notes`).
#[derive(serde::Deserialize)]
struct MeetingFixture {
    title: String,
    segments: Vec<managers::meetings::store::StoredSegment>,
    #[serde(default)]
    notes: Vec<managers::meetings::notes::model::NoteBlock>,
}

/// Legt je `*.json` in `dir` eine fertige Besprechung (Import) an. Nur fuer
/// die Sandbox (`LVA_MEETINGS_DIR`), siehe `run_headless_reindex_meetings`.
fn seed_meetings_from_fixtures(
    store: &managers::meetings::store::MeetingStore,
    dir: &std::path::Path,
) -> anyhow::Result<usize> {
    use managers::meetings::store::{MeetingSource, MeetingStatus, TranscriptDelta};
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    let mut count = 0usize;
    for file in files {
        let fixture: MeetingFixture = match serde_json::from_str(&std::fs::read_to_string(&file)?) {
            Ok(f) => f,
            Err(_) => {
                eprintln!(
                    "seed: {} ist keine Besprechungs-Fixture, uebersprungen",
                    file.display()
                );
                continue;
            }
        };
        let meeting = store.create_meeting(
            &fixture.title,
            MeetingSource::Import,
            Some(chrono::Utc::now().timestamp()),
        )?;
        store.append_delta(
            &meeting.id,
            &TranscriptDelta {
                new_segments: fixture.segments,
            },
        )?;
        if !fixture.notes.is_empty() {
            store.save_notes(&meeting.id, &fixture.notes, 0)?;
        }
        store.set_status(&meeting.id, MeetingStatus::Ready)?;
        count += 1;
    }
    Ok(count)
}

// M4-P4f: `--eval-chat <dir> [--lexical-only]`. Chat ueber Besprechungen
// gegen synthetische Fixtures (AK8) mit dem eingestellten (oder per `--model`
// gewaehlten lokalen) Sprachmodell. Sandbox-Store im Temp-Ordner, nie die
// produktive meetings.db. Globale Zugriffe des lokalen Servers wie in
// `run_headless_eval_notes`, Speicherwaechter fuer beide llama-server; beide
// werden am Ende gestoppt. Exit 0 Soll erfuellt, 3 verfehlt, 1 Fehler.
fn run_headless_eval_chat(app: &AppHandle, args: &CliArgs, dir: &std::path::Path) -> i32 {
    use managers::meetings::chat::eval;

    crate::selftest::begin_headless_run();
    let mut settings = get_settings(app);
    if let Some(model) = args.model.as_deref().filter(|m| !m.trim().is_empty()) {
        managers::meetings::notes::eval::apply_model_override(&mut settings, model.trim());
    }
    let llm_runtime = match managers::llm::LlmRuntimeManager::new(app) {
        Ok(runtime) => {
            runtime.set_model_dirs(settings::get_settings(app).llm_model_dirs);
            Arc::new(runtime)
        }
        Err(e) => {
            eprintln!("error: LLM runtime unavailable: {e}");
            return 1;
        }
    };
    let llm_server = Arc::new(managers::llm::LocalLlmServer::new());
    managers::llm::install_globals(llm_runtime.clone(), llm_server.clone());
    {
        let llm = llm_server.clone();
        process_guard::spawn_memory_watchdog(move |free_mb| {
            llm.stop();
            managers::llm::stop_embedding();
            eprintln!("error: memory watchdog stopped the LLM servers at {free_mb} MB free");
        });
    }
    let backend_cpu = tauri::async_runtime::block_on(llm_runtime.resolve_runtime())
        .map(|(_, backend, _)| backend == "cpu")
        .unwrap_or(true);
    let sandbox = match tempfile::Builder::new().prefix("lva-eval-chat-").tempdir() {
        Ok(dir) => dir,
        Err(e) => {
            eprintln!("error: no sandbox directory: {e}");
            return 1;
        }
    };
    eprintln!("eval-chat: Sandbox {}", sandbox.path().display());
    let (code, payload) = eval::run_cli(
        settings,
        dir,
        sandbox.path(),
        eval::CliOptions {
            lexical_only: args.lexical_only,
            backend_cpu,
        },
    );
    managers::llm::stop_embedding();
    llm_server.stop();

    if args.json {
        emit_headless_payload(&payload, args.out.as_deref());
    } else {
        for line in eval::summary_lines(&payload) {
            println!("{line}");
        }
        if let Some(path) = args.out.as_deref() {
            match std::fs::write(
                path,
                serde_json::to_string_pretty(&payload).unwrap_or_default(),
            ) {
                Ok(()) => eprintln!("wrote {}", path.display()),
                Err(e) => eprintln!("error: could not write {}: {}", path.display(), e),
            }
        }
    }
    code
}

// C1 (Goal Lokaler Agent): `--eval-agent --model <id>`. Werkzeugwahl im
// Schema-Modus auf dem eingebetteten Datensatz. Der lokale Server startet nur
// ueber den Manager (RAM-Gate, Job-Objekt), mit Speicherwaechter wie in
// `run_headless_eval_notes`, und wird am Ende gestoppt. Keine Einstellungen,
// keine Besprechungsdaten. Exit 0 Gate erfuellt, 3 verfehlt, 1 Fehler, 2 ohne --model.
fn run_headless_eval_agent(app: &AppHandle, args: &CliArgs) -> i32 {
    crate::selftest::begin_headless_run();
    let Some(model) = args
        .model
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
    else {
        eprintln!("error: --eval-agent needs --model <id> (see --list-models)");
        return 2;
    };
    let llm_runtime = match managers::llm::LlmRuntimeManager::new(app) {
        Ok(runtime) => {
            runtime.set_model_dirs(settings::get_settings(app).llm_model_dirs);
            Arc::new(runtime)
        }
        Err(e) => {
            eprintln!("error: LLM runtime unavailable: {e}");
            return 1;
        }
    };
    let llm_server = Arc::new(managers::llm::LocalLlmServer::new());
    managers::llm::install_globals(llm_runtime, llm_server.clone());
    {
        let llm = llm_server.clone();
        process_guard::spawn_memory_watchdog(move |free_mb| {
            llm.stop();
            eprintln!("error: memory watchdog stopped the LLM server at {free_mb} MB free");
        });
    }
    let (code, payload) = tauri::async_runtime::block_on(agent::eval::run_cli(model));
    llm_server.stop();

    if args.json {
        emit_headless_payload(&payload, args.out.as_deref());
    } else {
        for line in agent::eval::summary_lines(&payload) {
            println!("{line}");
        }
        if let Some(path) = args.out.as_deref() {
            match std::fs::write(
                path,
                serde_json::to_string_pretty(&payload).unwrap_or_default(),
            ) {
                Ok(()) => eprintln!("wrote {}", path.display()),
                Err(e) => eprintln!("error: could not write {}: {}", path.display(), e),
            }
        }
    }
    code
}

// C2 (Goal Lokaler Agent): `--agent-extract <datei> --model <id>`. `agent.extract` auf einer
// Fixture mit dem echten lokalen Modell. Der Server startet nur ueber den Manager (RAM-Gate,
// Job-Objekt), mit Speicherwaechter wie bei `--eval-agent`, und wird am Ende gestoppt. Keine
// Einstellungen, keine Besprechungsdaten. Exit 0 Ergebnis, 3 no_action, 1 Fehler, 2 ohne --model.
fn run_headless_agent_extract(app: &AppHandle, args: &CliArgs, path: &std::path::Path) -> i32 {
    crate::selftest::begin_headless_run();
    let Some(model) = args
        .model
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
    else {
        eprintln!("error: --agent-extract needs --model <id> (see --list-models)");
        return 2;
    };
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) => {
            eprintln!("error: could not read {}: {}", path.display(), e);
            return 1;
        }
    };
    let llm_runtime = match managers::llm::LlmRuntimeManager::new(app) {
        Ok(runtime) => {
            runtime.set_model_dirs(settings::get_settings(app).llm_model_dirs);
            Arc::new(runtime)
        }
        Err(e) => {
            eprintln!("error: LLM runtime unavailable: {e}");
            return 1;
        }
    };
    let llm_server = Arc::new(managers::llm::LocalLlmServer::new());
    managers::llm::install_globals(llm_runtime, llm_server.clone());
    {
        let llm = llm_server.clone();
        process_guard::spawn_memory_watchdog(move |free_mb| {
            llm.stop();
            eprintln!("error: memory watchdog stopped the LLM server at {free_mb} MB free");
        });
    }
    let (code, payload) = tauri::async_runtime::block_on(agent::extract::run_cli(model, &text));
    llm_server.stop();

    if args.json {
        emit_headless_payload(&payload, args.out.as_deref());
    } else {
        println!(
            "{}",
            payload["summary"]
                .as_str()
                .unwrap_or("agent-extract: kein Ergebnis")
        );
        if let Some(path) = args.out.as_deref() {
            match std::fs::write(
                path,
                serde_json::to_string_pretty(&payload).unwrap_or_default(),
            ) {
                Ok(()) => eprintln!("wrote {}", path.display()),
                Err(e) => eprintln!("error: could not write {}: {}", path.display(), e),
            }
        }
    }
    code
}

// M1-P1e: `--eval-notes <dir>`. KI-Notizen gegen die synthetischen Fixtures,
// mit dem eingestellten (oder per `--model` gewaehlten lokalen) Sprachmodell.
// Sandbox-Store im Temp-Ordner, nie die produktive meetings.db. Die globalen
// Zugriffe des lokalen Servers werden wie in `initialize_core_logic` gesetzt
// (ohne sie scheitert der lokale Anbieter headless mit "nicht initialisiert"),
// samt Speicherwaechter; der Server wird am Ende gestoppt. Exit 0 Soll
// erfuellt, 3 verfehlt, 1 Fehler.
fn run_headless_eval_notes(app: &AppHandle, args: &CliArgs, dir: &std::path::Path) -> i32 {
    use managers::meetings::notes::eval;

    crate::selftest::begin_headless_run();
    let mut settings = get_settings(app);
    if let Some(model) = args.model.as_deref().filter(|m| !m.trim().is_empty()) {
        eval::apply_model_override(&mut settings, model.trim());
    }

    let llm_runtime = match managers::llm::LlmRuntimeManager::new(app) {
        Ok(runtime) => {
            runtime.set_model_dirs(settings::get_settings(app).llm_model_dirs);
            Arc::new(runtime)
        }
        Err(e) => {
            eprintln!("error: LLM runtime unavailable: {e}");
            return 1;
        }
    };
    let llm_server = Arc::new(managers::llm::LocalLlmServer::new());
    managers::llm::install_globals(llm_runtime, llm_server.clone());
    {
        let llm = llm_server.clone();
        process_guard::spawn_memory_watchdog(move |free_mb| {
            llm.stop();
            eprintln!("error: memory watchdog stopped the LLM server at {free_mb} MB free");
        });
    }

    let sandbox = match tempfile::Builder::new().prefix("lva-eval-notes-").tempdir() {
        Ok(dir) => dir,
        Err(e) => {
            eprintln!("error: no sandbox directory: {e}");
            return 1;
        }
    };
    eprintln!("eval-notes: Sandbox {}", sandbox.path().display());
    let (code, payload) =
        tauri::async_runtime::block_on(eval::run_cli(settings, dir, sandbox.path()));
    llm_server.stop();

    if args.json {
        emit_headless_payload(&payload, args.out.as_deref());
    } else {
        for line in eval::summary_lines(&payload) {
            println!("{line}");
        }
        if let Some(path) = args.out.as_deref() {
            match std::fs::write(
                path,
                serde_json::to_string_pretty(&payload).unwrap_or_default(),
            ) {
                Ok(()) => eprintln!("wrote {}", path.display()),
                Err(e) => eprintln!("error: could not write {}: {}", path.display(), e),
            }
        }
    }
    code
}

// M1-P1k: `--eval-minutes <dir> [--model id] [--minutes-template id|auto]`. Vorlagenwahl
// und Protokoll gegen synthetische Fixtures mit dem eingestellten (oder per
// `--model` gewaehlten lokalen) Sprachmodell. Sandbox-Store im Temp-Ordner, nie
// die produktive meetings.db; Server-Zugriffe und Speicherwaechter wie in
// `run_headless_eval_notes`. Exit 0 ok, 3 falsche Vorlage oder Luecke, 1 Fehler.
fn run_headless_eval_minutes(app: &AppHandle, args: &CliArgs, dir: &std::path::Path) -> i32 {
    use managers::meetings::notes::{eval, eval_minutes};

    crate::selftest::begin_headless_run();
    let mut settings = get_settings(app);
    if let Some(model) = args.model.as_deref().filter(|m| !m.trim().is_empty()) {
        eval::apply_model_override(&mut settings, model.trim());
    }
    let llm_runtime = match managers::llm::LlmRuntimeManager::new(app) {
        Ok(runtime) => {
            runtime.set_model_dirs(settings::get_settings(app).llm_model_dirs);
            Arc::new(runtime)
        }
        Err(e) => {
            eprintln!("error: LLM runtime unavailable: {e}");
            return 1;
        }
    };
    let llm_server = Arc::new(managers::llm::LocalLlmServer::new());
    managers::llm::install_globals(llm_runtime, llm_server.clone());
    {
        let llm = llm_server.clone();
        process_guard::spawn_memory_watchdog(move |free_mb| {
            llm.stop();
            eprintln!("error: memory watchdog stopped the LLM server at {free_mb} MB free");
        });
    }
    let sandbox = match tempfile::Builder::new()
        .prefix("lva-eval-minutes-")
        .tempdir()
    {
        Ok(dir) => dir,
        Err(e) => {
            eprintln!("error: no sandbox directory: {e}");
            return 1;
        }
    };
    eprintln!("eval-minutes: Sandbox {}", sandbox.path().display());
    let template = args
        .minutes_template
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .unwrap_or("auto");
    let (code, payload) = tauri::async_runtime::block_on(eval_minutes::run_cli(
        settings,
        dir,
        sandbox.path(),
        template,
    ));
    llm_server.stop();

    if args.json {
        emit_headless_payload(&payload, args.out.as_deref());
    } else {
        for line in eval_minutes::summary_lines(&payload) {
            println!("{line}");
        }
        if let Some(path) = args.out.as_deref() {
            match std::fs::write(
                path,
                serde_json::to_string_pretty(&payload).unwrap_or_default(),
            ) {
                Ok(()) => eprintln!("wrote {}", path.display()),
                Err(e) => eprintln!("error: could not write {}: {}", path.display(), e),
            }
        }
    }
    code
}

// M3-P3a: `--eval-diarization <dir> [--model id|pfad] [--collar s] [--rttm-out dir]`.
// DER je Datei und gewichtet je Gruppe (de / ami_dev / ami_test). Ein Modell
// zur Zeit (Diarisierer-Platz, RAM-Gate), das Modell wird einmal geladen und
// am Ende entladen. `--out` wird erst in eine Nachbardatei geschrieben und
// dann umbenannt. Exit 0 Ziele erfuellt, 3 verfehlt, 1 Fehler, 2 Eingabe/Modell.
fn run_headless_eval_diarization(app: &AppHandle, args: &CliArgs, dir: &std::path::Path) -> i32 {
    use managers::meetings::diarize::{self, der, DiarizeError};

    let models_root = match crate::portable::app_data_dir(app) {
        Ok(d) => d.join("models"),
        Err(e) => {
            eprintln!("error: no app data dir: {e}");
            return 1;
        }
    };
    let model_path = diarize::resolve_model_path(&models_root, args.model.as_deref());
    managers::transcription::init_transcribe_backend();
    let params = diarize::DiarizeParams::new(&model_path);
    eprintln!(
        "eval-diarization: Modell {} ({}, {} Threads)",
        model_path.display(),
        diarize::engine::EngineKind::of_path(&model_path)
            .map_or("unbekannter Dateityp", |k| k.label()),
        params.threads
    );
    let (code, payload) = match diarize::Diarizer::load(&model_path, params.threads) {
        Ok(mut diarizer) => {
            let opts = der::EvalOptions {
                collar_s: args.collar.unwrap_or(der::DEFAULT_COLLAR_S),
                rttm_out: args.rttm_out.clone(),
                model: model_path.display().to_string(),
            };
            der::run_eval(&mut diarizer, dir, &params, &opts, |p| {
                managers::tts::voices::load_wav_mono_16k(p)
            })
        }
        Err(e) => {
            eprintln!("error: {e}");
            let code = if matches!(
                e,
                DiarizeError::ModelMissing(_) | DiarizeError::WrongModel(_)
            ) {
                2
            } else {
                1
            };
            (
                code,
                serde_json::json!({"mode": "eval_diarization", "error": e.to_string()}),
            )
        }
    };

    if args.json {
        println!("{payload}");
    } else {
        for line in der::summary_lines(&payload) {
            println!("{line}");
        }
    }
    if let Some(path) = args.out.as_deref() {
        let text = serde_json::to_string_pretty(&payload).unwrap_or_default();
        match der::write_atomic(path, &text) {
            Ok(()) => eprintln!("wrote {}", path.display()),
            Err(e) => {
                eprintln!("error: could not write {e}");
                return 1;
            }
        }
    }
    code
}
