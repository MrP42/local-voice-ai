pub mod agent_bridge; // A7
pub mod audio;
pub mod aufbereitung; // lva#701 A2a
pub mod besprechungsplanung; // lva#534 (P3)
pub mod big_stack; // Hotfix 0.21.1: lange Auftraege auf eigenem Thread mit grossem Stack
pub mod bild; // lva#619: Bildauswertung, Abbruch, Temp-Dateien
pub mod book_folder; // lva#365 P3b: Notizen und Anhänge im Buch-Ordner
pub mod calendar; // M5-P5b
pub mod compliance; // Regelwerk + Schild
pub mod history;
pub mod integration_targets; // A6
pub mod integrations; // A4
pub mod integrations_m365; // A5
pub mod polls; // TF2
pub mod library_layout; // lva#365 P2a: Buch-Ordner-Ablage (Tauri-Hüllen)
pub mod library_transcription; // lva#806 P1a
pub mod llm;
pub mod meeting_chat; // M4-P4c
pub mod meeting_diarization; // Sprechertrennung: Modell laden (05.11.2026)
pub mod meeting_documents; // Dokumenttypen neben dem Protokoll
pub mod meeting_enhance;
pub mod meeting_jobs; // P8a
pub mod meeting_language; // G5
pub mod meeting_mcp; // M6-P6e
pub mod meeting_minutes; // P1k
pub mod meeting_notes;
pub mod meeting_notice; // G2 (#497): Hinweis an Teilnehmende
pub mod meeting_prep; // G4 (#499)
pub mod meeting_parts; // Mehrere Audiodateien je Besprechung
pub mod meeting_queue; // U7
pub mod meeting_search;
pub mod meeting_slides; // D1 (#70, M7)
pub mod meeting_speakers; // M3-P3c
pub mod meeting_variants; // A3
pub mod meeting_voiceprint; // Stimmprofile 2a: Vorschlaege aus Stimmabdruecken
pub mod meetings;
pub mod models;
pub mod pages;
pub mod pages_package;
pub mod people; // M5-P5d
pub mod phonon_voices;
pub mod presenter; // Etappe 4: Uebergabe an den WAI Presenter
pub mod project_minutes; // G3 (#70)
pub mod provenance; // A1
pub mod sprachdienst; // ADR-0021 S2
pub mod text_aufbereiten; // lva#658 A1 3b
pub mod transcription;
pub mod tts;
pub mod tts_providers;
pub mod usage;
pub mod voice_tools; // Sprachgespraech Stufe 2
pub mod workflows; // B7
pub mod youtube; // A2

use crate::settings::{get_settings, write_settings, AppSettings, LogLevel};
use crate::utils::cancel_current_operation;
use tauri::{AppHandle, Manager};
use tauri_plugin_opener::OpenerExt;

#[tauri::command]
#[specta::specta]
pub fn cancel_operation(app: AppHandle) {
    cancel_current_operation(&app);
}

#[tauri::command]
#[specta::specta]
pub fn is_portable() -> bool {
    crate::portable::is_portable()
}

/// lva#1091: System-Doppelklickzeit fuer Transkriptzeilen, in Millisekunden.
#[tauri::command]
#[specta::specta]
pub fn get_double_click_time_ms() -> f64 {
    #[cfg(target_os = "windows")]
    {
        // SAFETY: GetDoubleClickTime hat keine Parameter oder Vorbedingungen.
        unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() as f64 }
    }
    #[cfg(target_os = "macos")]
    {
        use std::ffi::{c_char, c_void};

        #[link(name = "AppKit", kind = "framework")]
        extern "C" {}
        #[link(name = "objc")]
        extern "C" {
            fn objc_getClass(name: *const c_char) -> *mut c_void;
            fn sel_registerName(name: *const c_char) -> *mut c_void;
            // NSEvent.doubleClickInterval liefert NSTimeInterval (double).
            // Auf Intel x86_64 und Apple Silicon benutzt double objc_msgSend.
            #[link_name = "objc_msgSend"]
            fn double_click_interval(class: *mut c_void, selector: *mut c_void) -> f64;
        }

        // SAFETY: AppKit ist gelinkt, Namen sind NUL-terminiert. Die bekannte
        // Klassenmethode hat keine Argumente und liefert Sekunden als double.
        unsafe {
            let class = objc_getClass(c"NSEvent".as_ptr());
            if class.is_null() {
                return 500.0;
            }
            let selector = sel_registerName(c"doubleClickInterval".as_ptr());
            double_click_interval(class, selector) * 1000.0
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        500.0
    }
}

/// Subscribe the main window to microphone level events.
///
/// Off by default: the levels fire at audio-callback rate, and delivering them
/// to a webview that draws nothing is pure overhead (see the note on issue
/// #1279 in overlay.rs). The dictation test turns this on while it is visible
/// and off again when it is not.
#[tauri::command]
#[specta::specta]
pub fn set_level_monitoring(enabled: bool) {
    crate::overlay::set_main_window_level_monitoring(enabled);
}

#[tauri::command]
#[specta::specta]
pub fn get_app_dir_path(app: AppHandle) -> Result<String, String> {
    let app_data_dir = crate::portable::app_data_dir(&app)
        .map_err(|e| format!("Failed to get app data directory: {}", e))?;

    Ok(app_data_dir.to_string_lossy().to_string())
}

#[tauri::command]
#[specta::specta]
pub fn get_app_settings(app: AppHandle) -> Result<AppSettings, String> {
    Ok(get_settings(&app))
}

#[tauri::command]
#[specta::specta]
pub fn get_default_settings() -> Result<AppSettings, String> {
    Ok(crate::settings::get_default_settings())
}

#[tauri::command]
#[specta::specta]
pub fn get_log_dir_path(app: AppHandle) -> Result<String, String> {
    let log_dir = crate::portable::app_log_dir(&app)
        .map_err(|e| format!("Failed to get log directory: {}", e))?;

    Ok(log_dir.to_string_lossy().to_string())
}

#[specta::specta]
#[tauri::command]
pub fn set_log_level(app: AppHandle, level: LogLevel) -> Result<(), String> {
    let tauri_log_level: tauri_plugin_log::LogLevel = level.into();
    let log_level: log::Level = tauri_log_level.into();
    // Update the file log level atomic so the filter picks up the new level
    crate::FILE_LOG_LEVEL.store(
        log_level.to_level_filter() as u8,
        std::sync::atomic::Ordering::Relaxed,
    );

    let mut settings = get_settings(&app);
    settings.log_level = level;
    write_settings(&app, settings);

    Ok(())
}

#[specta::specta]
#[tauri::command]
pub fn open_recordings_folder(app: AppHandle) -> Result<(), String> {
    let app_data_dir = crate::portable::app_data_dir(&app)
        .map_err(|e| format!("Failed to get app data directory: {}", e))?;

    let recordings_dir = app_data_dir.join("recordings");

    let path = recordings_dir.to_string_lossy().as_ref().to_string();
    app.opener()
        .open_path(path, None::<String>)
        .map_err(|e| format!("Failed to open recordings folder: {}", e))?;

    Ok(())
}

#[specta::specta]
#[tauri::command]
pub fn open_log_dir(app: AppHandle) -> Result<(), String> {
    let log_dir = crate::portable::app_log_dir(&app)
        .map_err(|e| format!("Failed to get log directory: {}", e))?;

    let path = log_dir.to_string_lossy().as_ref().to_string();
    app.opener()
        .open_path(path, None::<String>)
        .map_err(|e| format!("Failed to open log directory: {}", e))?;

    Ok(())
}

#[specta::specta]
#[tauri::command]
pub fn open_app_data_dir(app: AppHandle) -> Result<(), String> {
    let app_data_dir = crate::portable::app_data_dir(&app)
        .map_err(|e| format!("Failed to get app data directory: {}", e))?;

    let path = app_data_dir.to_string_lossy().as_ref().to_string();
    app.opener()
        .open_path(path, None::<String>)
        .map_err(|e| format!("Failed to open app data directory: {}", e))?;

    Ok(())
}

/// Check if Apple Intelligence is available on this device.
/// Called by the frontend when the user selects Apple Intelligence provider.
#[specta::specta]
#[tauri::command]
pub fn check_apple_intelligence_available() -> bool {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        crate::apple_intelligence::check_apple_intelligence_availability()
    }
    #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
    {
        false
    }
}

/// Try to initialize Enigo (keyboard/mouse simulation).
/// On macOS, this will return an error if accessibility permissions are not granted.
#[specta::specta]
#[tauri::command]
pub fn initialize_enigo(app: AppHandle) -> Result<(), String> {
    use crate::input::EnigoState;

    // Check if already initialized
    if app.try_state::<EnigoState>().is_some() {
        log::debug!("Enigo already initialized");
        return Ok(());
    }

    // Try to initialize
    match EnigoState::new() {
        Ok(enigo_state) => {
            app.manage(enigo_state);
            log::info!("Enigo initialized successfully after permission grant");
            Ok(())
        }
        Err(e) => {
            if cfg!(target_os = "macos") {
                log::warn!(
                    "Failed to initialize Enigo: {} (accessibility permissions may not be granted)",
                    e
                );
            } else {
                log::warn!("Failed to initialize Enigo: {}", e);
            }
            Err(format!("Failed to initialize input system: {}", e))
        }
    }
}

/// Marker state to track if shortcuts have been initialized.
pub struct ShortcutsInitialized;

static SHORTCUT_INITIALIZATION: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Initialize keyboard shortcuts.
/// On macOS, this should be called after accessibility permissions are granted.
/// This is idempotent - calling it multiple times is safe.
#[specta::specta]
#[tauri::command]
pub fn initialize_shortcuts(app: AppHandle) -> Result<(), String> {
    let _initialization = SHORTCUT_INITIALIZATION
        .try_lock()
        .map_err(|_| String::from("Shortcut initialization busy or lock poisoned"))?;
    // Check if already initialized
    if app.try_state::<ShortcutsInitialized>().is_some() {
        log::debug!("Shortcuts already initialized");
        return Ok(());
    }

    // Initialize shortcuts
    let result = crate::shortcut::init_shortcuts(&app);

    if result.is_ok() {
        app.manage(ShortcutsInitialized);
        log::info!("Shortcuts initialized successfully");
    }
    result
}
