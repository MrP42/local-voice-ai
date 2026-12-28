use crate::input;
use crate::settings;
use crate::settings::{OverlayPosition, OverlayStyle};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize};

#[cfg(not(target_os = "macos"))]
use log::debug;

#[cfg(not(target_os = "macos"))]
use tauri::WebviewWindowBuilder;

#[cfg(target_os = "macos")]
use tauri::WebviewUrl;

#[cfg(target_os = "macos")]
use tauri_nspanel::{tauri_panel, CollectionBehavior, PanelBuilder, PanelLevel, StyleMask};

#[cfg(target_os = "linux")]
use gtk_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

#[cfg(target_os = "linux")]
use std::env;

#[cfg(target_os = "macos")]
tauri_panel! {
    panel!(RecordingOverlayPanel {
        config: {
            can_become_key_window: false,
            is_floating_panel: true
        }
    })
}

// Native overlay window sizes (logical points). One window is reused for every
// state and resized in `show_overlay_state`; each size need only be at least as
// large as the card it hosts (the `--ov-*` vars in RecordingOverlay.css). The
// card is CSS-anchored flush to the screen edge, so window height doesn't move
// where the card sits — only OVERLAY_TOP_OFFSET / OVERLAY_BOTTOM_OFFSET do. Keep
// these in sync with the CSS card geometry.
//
// Compact overlay (Minimal / transcribing / processing): the 40h pill animates
// width from 172 (--ov-rest-w) to 216 (--ov-work-w) and expands from center, so
// the window must fit the widest state plus a little slack.
const OVERLAY_WIDTH: f64 = 256.0;
const OVERLAY_HEIGHT: f64 = 46.0;

// Actual is 394x118, just a little extra
const OVERLAY_STREAM_WIDTH: f64 = 400.0;
const OVERLAY_STREAM_HEIGHT: f64 = 120.0;

// The paste-fallback notice carries two lines of prose plus a title, so it
// needs more room than the pill.
const OVERLAY_NOTICE_WIDTH: f64 = 440.0;
const OVERLAY_NOTICE_HEIGHT: f64 = 132.0;

// #848: the meeting recording indicator is a small pill (--ov-meet-* in
// RecordingOverlay.css) flush to the screen edge. The window is taller than the
// pill only to leave room for its hover tooltip, which the webview draws itself
// (a native `title` tooltip is unreliable in a window that never activates).
const OVERLAY_MEETING_WIDTH: f64 = 264.0;
const OVERLAY_MEETING_HEIGHT: f64 = 88.0;

/// How long the paste-fallback notice stays on screen. Long enough to read and
/// act on ("your text is in the clipboard"), short enough not to linger.
const NOTICE_VISIBLE: std::time::Duration = std::time::Duration::from_secs(9);

/// Overlay window size (logical) for a given UI state.
fn overlay_dimensions(state: &str) -> (f64, f64) {
    match state {
        "streaming" => (OVERLAY_STREAM_WIDTH, OVERLAY_STREAM_HEIGHT),
        "notice" => (OVERLAY_NOTICE_WIDTH, OVERLAY_NOTICE_HEIGHT),
        "meeting" => (OVERLAY_MEETING_WIDTH, OVERLAY_MEETING_HEIGHT),
        _ => (OVERLAY_WIDTH, OVERLAY_HEIGHT),
    }
}

/// States that show even at `overlay_style: none`: the paste-fallback notice
/// (suppressing it would turn a visible failure into silent text loss) and the
/// meeting recording indicator (Spec A1: a recording machine must show it).
fn shows_despite_style_none(state: &str) -> bool {
    matches!(state, "notice" | "meeting")
}

static LAST_MIC_LEVEL_EMIT: AtomicU64 = AtomicU64::new(0);
const EMIT_THROTTLE_MS: u64 = 33; // ~30 FPS

#[cfg(target_os = "macos")]
const OVERLAY_TOP_OFFSET: f64 = 46.0;
#[cfg(any(target_os = "windows", target_os = "linux"))]
const OVERLAY_TOP_OFFSET: f64 = 4.0;

#[cfg(target_os = "macos")]
const OVERLAY_BOTTOM_OFFSET: f64 = 15.0;

#[cfg(any(target_os = "windows", target_os = "linux"))]
const OVERLAY_BOTTOM_OFFSET: f64 = 40.0;

#[cfg(target_os = "linux")]
fn update_gtk_layer_shell_anchors(overlay_window: &tauri::webview::WebviewWindow) {
    let window_clone = overlay_window.clone();
    let _ = overlay_window.run_on_main_thread(move || {
        // Try to get the GTK window from the Tauri webview
        if let Ok(gtk_window) = window_clone.gtk_window() {
            let settings = settings::get_settings(window_clone.app_handle());
            match settings.overlay_position {
                OverlayPosition::Top => {
                    gtk_window.set_anchor(Edge::Top, true);
                    gtk_window.set_anchor(Edge::Bottom, false);
                }
                OverlayPosition::Bottom => {
                    gtk_window.set_anchor(Edge::Bottom, true);
                    gtk_window.set_anchor(Edge::Top, false);
                }
            }
        }
    });
}

/// Returns true when the environment variable is set to a truthy value
/// (e.g. "1", "true", "yes", "on").
/// "0", "false", "no", "off" and empty string are treated as falsy (case-insensitive).
/// Returns false when the variable is not set.
#[cfg(target_os = "linux")]
fn env_flag_enabled(name: &str) -> bool {
    match env::var(name) {
        Ok(v) => !matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "" | "0" | "false" | "no" | "off"
        ),
        Err(_) => false,
    }
}

/// Initializes GTK layer shell for Linux overlay window
/// Returns true if layer shell was successfully initialized, false otherwise
#[cfg(target_os = "linux")]
fn init_gtk_layer_shell(overlay_window: &tauri::webview::WebviewWindow) -> bool {
    if env_flag_enabled("HANDY_NO_GTK_LAYER_SHELL") {
        debug!("Skipping GTK layer shell init (HANDY_NO_GTK_LAYER_SHELL is enabled)");
        return false;
    }

    if !gtk_layer_shell::is_supported() {
        return false;
    }

    // Try to get the GTK window from the Tauri webview
    if let Ok(gtk_window) = overlay_window.gtk_window() {
        // Initialize layer shell
        gtk_window.init_layer_shell();
        gtk_window.set_layer(Layer::Overlay);
        gtk_window.set_keyboard_mode(KeyboardMode::None);
        gtk_window.set_exclusive_zone(0);

        update_gtk_layer_shell_anchors(overlay_window);

        return true;
    }
    false
}

/// Forces a window to be topmost using Win32 API (Windows only)
/// This is more reliable than Tauri's set_always_on_top which can be overridden
#[cfg(target_os = "windows")]
fn force_overlay_topmost(overlay_window: &tauri::webview::WebviewWindow) {
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    };

    // Clone because run_on_main_thread takes 'static
    let overlay_clone = overlay_window.clone();

    // Make sure the Win32 call happens on the UI thread
    let _ = overlay_clone.clone().run_on_main_thread(move || {
        if let Ok(hwnd) = overlay_clone.hwnd() {
            unsafe {
                // Force Z-order: make this window topmost without changing size/pos or stealing focus
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
        }
    });
}

fn get_monitor_with_cursor(app_handle: &AppHandle) -> Option<tauri::Monitor> {
    if let Some(mouse_location) = input::get_cursor_position(app_handle) {
        if let Ok(monitors) = app_handle.available_monitors() {
            for monitor in monitors {
                // On Windows both the cursor (enigo -> GetCursorPos) and the
                // monitor bounds are physical pixels, so compare them directly.
                #[cfg(target_os = "windows")]
                if is_mouse_within_monitor(mouse_location, monitor.position(), monitor.size()) {
                    return Some(monitor);
                }

                // macOS/Linux: enigo returns logical coords, so scale the bounds down.
                #[cfg(not(target_os = "windows"))]
                {
                    let scale = monitor.scale_factor();
                    let pos = PhysicalPosition::new(
                        (monitor.position().x as f64 / scale) as i32,
                        (monitor.position().y as f64 / scale) as i32,
                    );
                    let size = PhysicalSize::new(
                        (monitor.size().width as f64 / scale) as u32,
                        (monitor.size().height as f64 / scale) as u32,
                    );
                    if is_mouse_within_monitor(mouse_location, &pos, &size) {
                        return Some(monitor);
                    }
                }
            }
        }
    }

    app_handle.primary_monitor().ok().flatten()
}

fn is_mouse_within_monitor(
    mouse_pos: (i32, i32),
    monitor_pos: &PhysicalPosition<i32>,
    monitor_size: &PhysicalSize<u32>,
) -> bool {
    let (mouse_x, mouse_y) = mouse_pos;
    let PhysicalPosition {
        x: monitor_x,
        y: monitor_y,
    } = *monitor_pos;
    let PhysicalSize {
        width: monitor_width,
        height: monitor_height,
    } = *monitor_size;

    mouse_x >= monitor_x
        && mouse_x < (monitor_x + monitor_width as i32)
        && mouse_y >= monitor_y
        && mouse_y < (monitor_y + monitor_height as i32)
}

/// Returns overlay position in logical coordinates (points on macOS).
///
/// The Bottom anchor uses the macOS work area (visibleFrame) so the overlay
/// tracks the Dock — above it when shown, at the screen edge when hidden.
/// This relies on tauri 2.11's work_area.position.y fix (#14655), the same
/// bug that led PR #969 to abandon work_area for full monitor bounds. Top and
/// the other platforms keep full monitor bounds plus the fixed offsets
/// (work_area is unreliable on Wayland; Windows' offset clears the taskbar).
///
/// We must use LogicalPosition (not PhysicalPosition) because Tauri/tao
/// converts PhysicalPosition using the scale factor of the monitor the window
/// is *currently* on, which is wrong when moving cross-monitor. Windows uses
/// `place_windows_overlay` instead (no single logical space across mixed DPI).
fn calculate_overlay_position(
    app_handle: &AppHandle,
    width: f64,
    height: f64,
) -> Option<(f64, f64)> {
    let monitor = get_monitor_with_cursor(app_handle)?;
    let scale = monitor.scale_factor();
    let monitor_x = monitor.position().x as f64 / scale;
    let monitor_y = monitor.position().y as f64 / scale;
    let monitor_width = monitor.size().width as f64 / scale;

    let settings = settings::get_settings(app_handle);

    let x = monitor_x + (monitor_width - width) / 2.0;
    let y = match settings.overlay_position {
        OverlayPosition::Top => monitor_y + OVERLAY_TOP_OFFSET,
        OverlayPosition::Bottom => {
            // work_area.position shares monitor.position's global coordinate
            // space, so no monitor offset is added.
            #[cfg(target_os = "macos")]
            let bottom = {
                let wa = monitor.work_area();
                (wa.position.y as f64 + wa.size.height as f64) / scale
            };
            #[cfg(not(target_os = "macos"))]
            let bottom = monitor_y + monitor.size().height as f64 / scale;

            bottom - height - OVERLAY_BOTTOM_OFFSET
        }
    };

    Some((x, y))
}

/// Current overlay window size in logical units (points), for repositioning
/// without assuming a fixed size (compact vs. streaming).
#[cfg(not(target_os = "windows"))]
fn current_overlay_logical_size(window: &tauri::webview::WebviewWindow) -> Option<(f64, f64)> {
    let size = window.inner_size().ok()?;
    let scale = window.scale_factor().ok()?;
    Some((size.width as f64 / scale, size.height as f64 / scale))
}

/// Overlay states whose window size differs, by index (Windows repositioning).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const SIZED_STATES: [&str; 4] = ["recording", "streaming", "notice", "meeting"];

/// Index into [`SIZED_STATES`] for a state; every other state uses the pill size.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn sized_state_index(state: &str) -> u8 {
    SIZED_STATES.iter().position(|s| *s == state).unwrap_or(0) as u8
}

#[cfg(target_os = "windows")]
static WINDOWS_OVERLAY_STATE: AtomicU8 = AtomicU8::new(0);

/// Overlay rectangle in the destination monitor's physical pixels, so nothing
/// is converted through the window's previous-monitor DPI.
#[cfg(target_os = "windows")]
fn windows_overlay_bounds(
    monitor_position: PhysicalPosition<i32>,
    monitor_size: PhysicalSize<u32>,
    scale: f64,
    logical_width: f64,
    logical_height: f64,
    overlay_position: OverlayPosition,
) -> (i32, i32, i32, i32) {
    let width = (logical_width * scale).round().max(1.0) as i32;
    let height = (logical_height * scale).round().max(1.0) as i32;
    let x = (monitor_position.x as f64 + (monitor_size.width as f64 - width as f64) / 2.0).round()
        as i32;
    let y = match overlay_position {
        OverlayPosition::Top => {
            (monitor_position.y as f64 + OVERLAY_TOP_OFFSET * scale).round() as i32
        }
        OverlayPosition::Bottom => (monitor_position.y as f64 + monitor_size.height as f64
            - height as f64
            - OVERLAY_BOTTOM_OFFSET * scale)
            .round() as i32,
    };

    (x, y, width, height)
}

/// Moves and sizes the overlay in one native SetWindowPos, bypassing tao's
/// current-DPI logical conversion that mislands cross-monitor moves.
#[cfg(target_os = "windows")]
fn place_windows_overlay(
    app_handle: &AppHandle,
    overlay_window: &tauri::webview::WebviewWindow,
    logical_width: f64,
    logical_height: f64,
) -> Result<(), String> {
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER};

    let monitor = get_monitor_with_cursor(app_handle)
        .ok_or_else(|| "failed to determine the monitor containing the cursor".to_string())?;
    let (x, y, width, height) = windows_overlay_bounds(
        *monitor.position(),
        *monitor.size(),
        monitor.scale_factor(),
        logical_width,
        logical_height,
        settings::get_settings(app_handle).overlay_position,
    );
    let hwnd = overlay_window
        .hwnd()
        .map_err(|error| format!("failed to get overlay window handle: {error}"))?;

    unsafe {
        SetWindowPos(
            hwnd,
            None,
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )
        .map_err(|error| format!("failed to set overlay bounds: {error}"))?;
    }

    log::debug!(
        "windows overlay bounds: x={} y={} width={} height={} scale={}",
        x,
        y,
        width,
        height,
        monitor.scale_factor()
    );
    Ok(())
}

/// Creates the recording overlay window and keeps it hidden by default
#[cfg(not(target_os = "macos"))]
pub fn create_recording_overlay(app_handle: &AppHandle) {
    // On Linux (Wayland), monitor detection often fails, but we don't need exact coordinates
    // for Layer Shell as we use anchors. On other platforms, we require a monitor.
    #[cfg(not(target_os = "linux"))]
    {
        let position = calculate_overlay_position(app_handle, OVERLAY_WIDTH, OVERLAY_HEIGHT);
        if position.is_none() {
            debug!("Failed to determine overlay position, not creating overlay window");
            return;
        }
    }

    // Position starts unset — update_overlay_position() sets the correct
    // LogicalPosition before the overlay is shown.
    let mut builder = WebviewWindowBuilder::new(
        app_handle,
        "recording_overlay",
        tauri::WebviewUrl::App("src/overlay/index.html".into()),
    )
    .title("Recording")
    .additional_browser_args(crate::webview_args::BROWSER_ARGS)
    .resizable(false)
    .inner_size(OVERLAY_WIDTH, OVERLAY_HEIGHT)
    .shadow(false)
    .maximizable(false)
    .minimizable(false)
    .closable(false)
    .accept_first_mouse(true)
    .decorations(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .transparent(true)
    .focusable(false)
    .focused(false)
    .visible(false);

    if let Some(data_dir) = crate::portable::data_dir() {
        builder = builder.data_directory(data_dir.join("webview"));
    }

    #[allow(unused_variables)]
    match builder.build() {
        Ok(window) => {
            #[cfg(target_os = "linux")]
            {
                // Try to initialize GTK layer shell, ignore errors if compositor doesn't support it
                if init_gtk_layer_shell(&window) {
                    debug!("GTK layer shell initialized for overlay window");
                } else {
                    debug!("GTK layer shell not available, falling back to regular window");
                }
            }

            debug!("Recording overlay window created successfully (hidden)");
        }
        Err(e) => {
            debug!("Failed to create recording overlay window: {}", e);
        }
    }
}

/// Creates the recording overlay panel and keeps it hidden by default (macOS)
#[cfg(target_os = "macos")]
pub fn create_recording_overlay(app_handle: &AppHandle) {
    if let Some((x, y)) = calculate_overlay_position(app_handle, OVERLAY_WIDTH, OVERLAY_HEIGHT) {
        // PanelBuilder creates a Tauri window then converts it to NSPanel.
        // The window remains registered, so get_webview_window() still works.
        match PanelBuilder::<_, RecordingOverlayPanel>::new(app_handle, "recording_overlay")
            .url(WebviewUrl::App("src/overlay/index.html".into()))
            .title("Recording")
            .position(tauri::Position::Logical(tauri::LogicalPosition { x, y }))
            .level(PanelLevel::Status)
            .size(tauri::Size::Logical(tauri::LogicalSize {
                width: OVERLAY_WIDTH,
                height: OVERLAY_HEIGHT,
            }))
            .has_shadow(false)
            .transparent(true)
            .no_activate(true)
            .corner_radius(0.0)
            .style_mask(StyleMask::empty().borderless().nonactivating_panel())
            .with_window(|w| w.decorations(false).transparent(true).focusable(false))
            .collection_behavior(
                CollectionBehavior::new()
                    .can_join_all_spaces()
                    .full_screen_auxiliary(),
            )
            .build()
        {
            Ok(panel) => {
                panel.hide();
            }
            Err(e) => {
                log::error!("Failed to create recording overlay panel: {}", e);
            }
        }
    }
}

/// Bumped on every overlay state change. The notice's auto-hide timer compares
/// against it so it never closes an overlay that a later recording has since
/// taken over.
static OVERLAY_STATE_GENERATION: AtomicU64 = AtomicU64::new(0);

fn show_overlay_state(app_handle: &AppHandle, state: &str) {
    OVERLAY_STATE_GENERATION.fetch_add(1, Ordering::AcqRel);
    // Diktat, Hinweis oder Besprechungsanzeige uebernehmen das Overlay: das
    // Gespraech zeigt sich erst wieder, wenn sie es freigegeben haben.
    if !state.starts_with("call-") {
        CALL_OVERLAY_SHOWN.store(false, Ordering::Release);
        OTHER_OVERLAY_ACTIVE.store(true, Ordering::Release);
    }

    // Whether the overlay shows at all is governed by overlay_style; position
    // only chooses Top vs Bottom placement. The "notice" state is exempt: it
    // reports that a finished dictation could NOT be inserted, and suppressing
    // it would turn a visible failure into silent text loss.
    let settings = settings::get_settings(app_handle);
    if settings.overlay_style == OverlayStyle::None && !shows_despite_style_none(state) {
        return;
    }

    // Size the overlay for this state (compact vs. streaming), then position it.
    let (width, height) = overlay_dimensions(state);
    if let Some(overlay_window) = app_handle.get_webview_window("recording_overlay") {
        #[cfg(target_os = "linux")]
        update_gtk_layer_shell_anchors(&overlay_window);

        let size_started = std::time::Instant::now();
        #[cfg(not(target_os = "windows"))]
        let _ = overlay_window.set_size(tauri::Size::Logical(tauri::LogicalSize { width, height }));
        #[cfg(target_os = "windows")]
        WINDOWS_OVERLAY_STATE.store(sized_state_index(state), Ordering::Relaxed);
        let size_elapsed = size_started.elapsed();

        let pos_started = std::time::Instant::now();
        #[cfg(not(target_os = "windows"))]
        let set_pos_elapsed =
            if let Some((x, y)) = calculate_overlay_position(app_handle, width, height) {
                let set_pos_started = std::time::Instant::now();
                let _ = overlay_window
                    .set_position(tauri::Position::Logical(tauri::LogicalPosition { x, y }));
                set_pos_started.elapsed()
            } else {
                std::time::Duration::ZERO
            };
        #[cfg(target_os = "windows")]
        let set_pos_elapsed = {
            let set_pos_started = std::time::Instant::now();
            if let Err(error) = place_windows_overlay(app_handle, &overlay_window, width, height) {
                log::error!("Failed to place recording overlay: {error}");
            }
            set_pos_started.elapsed()
        };
        let pos_calc_elapsed = pos_started.elapsed() - set_pos_elapsed;

        let show_started = std::time::Instant::now();
        let _ = overlay_window.show();
        let show_elapsed = show_started.elapsed();

        // On Windows, aggressively re-assert "topmost" in the native Z-order after showing
        #[cfg(target_os = "windows")]
        force_overlay_topmost(&overlay_window);

        // Re-assert bounds after show(): the pre-show move crosses the DPI
        // boundary, and tao's WM_DPICHANGED reflow clobbers the first placement.
        #[cfg(target_os = "windows")]
        if let Err(error) = place_windows_overlay(app_handle, &overlay_window, width, height) {
            log::error!("Failed to re-assert recording overlay position: {error}");
        }

        let _ = overlay_window.emit("show-overlay", state);
        log::debug!(
            "overlay '{}': set_size={:?} pos_calc={:?} set_pos={:?} show={:?}",
            state,
            size_elapsed,
            pos_calc_elapsed,
            set_pos_elapsed,
            show_elapsed
        );
    }
}

/// Shows the recording overlay window with fade-in animation
pub fn show_recording_overlay(app_handle: &AppHandle) {
    show_overlay_state(app_handle, "recording");
}

/// Shows the larger streaming overlay that displays live transcription text
pub fn show_streaming_overlay(app_handle: &AppHandle) {
    show_overlay_state(app_handle, "streaming");
}

/// Shows the transcribing overlay window
pub fn show_transcribing_overlay(app_handle: &AppHandle) {
    show_overlay_state(app_handle, "transcribing");
}

/// Shows the processing overlay window
pub fn show_processing_overlay(app_handle: &AppHandle) {
    show_overlay_state(app_handle, "processing");
}

/// Show the paste-fallback notice: a finished dictation that was not inserted.
///
/// `partial` marks a run that inserted continuously (sentence mode, live
/// injection) and kept back only the rest: the notice then says that the rest
/// is in the clipboard, not the whole text.
///
/// The overlay carries this rather than a toast in the main window, because
/// the main window is normally hidden while dictating — a notice nobody can
/// see is the same as no notice at all. It hides itself after [`NOTICE_VISIBLE`].
pub fn show_paste_fallback_notice(
    app_handle: &AppHandle,
    reason: &str,
    transcript_in_clipboard: bool,
    partial: bool,
) {
    if let Some(overlay_window) = app_handle.get_webview_window("recording_overlay") {
        // Payload first, so the webview already has it when the state flips.
        let _ = overlay_window.emit(
            "paste-fallback-notice",
            serde_json::json!({
                "reason": reason,
                "transcriptInClipboard": transcript_in_clipboard,
                "partial": partial,
            }),
        );
    }
    show_overlay_state(app_handle, "notice");

    // Only this notice may be auto-hidden. If a new recording started in the
    // meantime, its overlay owns the window and must stay up.
    let generation = OVERLAY_STATE_GENERATION.load(Ordering::Acquire);
    let app_handle = app_handle.clone();
    std::thread::spawn(move || {
        std::thread::sleep(NOTICE_VISIBLE);
        if OVERLAY_STATE_GENERATION.load(Ordering::Acquire) == generation {
            hide_recording_overlay(&app_handle);
        }
    });
}

/// #848: which sources a meeting records. Only these two flags reach the
/// overlay (event `meeting-indicator`), never names or audio. The pill draws one
/// coloured level track per source; the levels come from `MeetingEvent::Levels`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct MeetingSources {
    /// The user's own microphone.
    pub mic: bool,
    /// System audio (the other side of a call, a played video).
    pub system: bool,
}

impl MeetingSources {
    fn to_bits(self) -> u8 {
        u8::from(self.mic) | (u8::from(self.system) << 1)
    }

    fn from_bits(bits: u8) -> Self {
        Self {
            mic: bits & 1 != 0,
            system: bits & 2 != 0,
        }
    }
}

/// Sources of the running meeting, kept so that every re-assert after a hide
/// (see [`hide_decision`]) shows the same pill again.
static MEETING_SOURCES: AtomicU8 = AtomicU8::new(0);

/// Show the meeting recording indicator (Spec A1): a small pill with one level
/// track per active source, no text (tooltip on hover). Like the notices it
/// shows even at `overlay_style: none`, and nothing hides it automatically.
pub fn show_meeting_indicator(app_handle: &AppHandle, sources: MeetingSources) {
    MEETING_SOURCES.store(sources.to_bits(), Ordering::Release);
    emit_meeting_sources(app_handle, sources);
    show_overlay_state(app_handle, "meeting");
}

/// A source went away mid-recording (loopback died): the pill drops its track.
/// Changes only the payload; the overlay state stays as it is.
pub fn meeting_system_source_lost(app_handle: &AppHandle) {
    let mut sources = MeetingSources::from_bits(MEETING_SOURCES.load(Ordering::Acquire));
    sources.system = false;
    MEETING_SOURCES.store(sources.to_bits(), Ordering::Release);
    emit_meeting_sources(app_handle, sources);
}

fn emit_meeting_sources(app_handle: &AppHandle, sources: MeetingSources) {
    if let Some(overlay_window) = app_handle.get_webview_window("recording_overlay") {
        // Payload first, so the webview already has it when the state flips.
        let _ = overlay_window.emit("meeting-indicator", sources);
    }
}

/// What a hide request should actually do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HideDecision {
    /// Hide the overlay window.
    Hide,
    /// Do not hide — put the meeting recording indicator back up instead.
    RestoreMeetingIndicator,
}

/// Pure: the indicator that a meeting is recording (Spec A1) must survive
/// every other overlay episode. Anything that hides the overlay mid-meeting —
/// a transient notice expiring, a dictation or TTS overlay ending — would
/// otherwise silently remove it for the rest of the recording.
pub fn hide_decision(meeting_recording: bool) -> HideDecision {
    if meeting_recording {
        HideDecision::RestoreMeetingIndicator
    } else {
        HideDecision::Hide
    }
}

/// Ablauf eines Hide-Wunsches als reine Folge von Entscheidungen, damit das
/// Wettlauffenster pruefbar ist (#15, "Zombie-Indikator"). `recording` fragt, ob
/// eine Besprechung laeuft; `restore` stellt den Aufnahme-Indikator wieder auf;
/// `hide` blendet das Fenster aus.
///
/// Der Wettlauf: die Frage "laeuft eine Besprechung?" (ja) und das Wiederaufstellen
/// sind nicht atomar. Endet die Besprechung dazwischen (`stop()` stellt den
/// Zustand zuerst auf Idle und versteckt dann selbst), stuende der Indikator
/// danach fuer immer: niemand versteckt ihn mehr. Darum wird nach dem
/// Wiederaufstellen noch einmal gefragt; ist die Aufnahme inzwischen zu Ende,
/// geht es doch in den Hide.
pub(crate) fn run_hide(
    recording: &mut dyn FnMut() -> bool,
    restore: &mut dyn FnMut(),
    hide: &mut dyn FnMut(),
) {
    if hide_decision(recording()) == HideDecision::RestoreMeetingIndicator {
        restore();
        // Zweite Frage gegen den Wettlauf: laeuft die Besprechung noch, bleibt der
        // Indikator stehen; sonst hat `stop()` zwischendurch beendet und versteckt nur
        // einmal, also hier.
        if recording() {
            return;
        }
    }
    hide();
}

/// Darf das verzoegerte `window.hide()` noch laufen? Nur, wenn seit dem
/// Ausblenden kein anderer Overlay-Zustand uebernommen hat (neue Aufnahme,
/// Notiz, Meeting-Start): sonst verschwaende ein frisch gezeigter Indikator.
pub(crate) fn deferred_hide_allowed(scheduled_generation: u64, current_generation: u64) -> bool {
    scheduled_generation == current_generation
}

/// True while a meeting recording is running. `try_state` keeps this a no-op
/// in builds/tests where no recorder is managed.
fn meeting_is_recording(app_handle: &AppHandle) -> bool {
    app_handle
        .try_state::<std::sync::Arc<crate::managers::meetings::recorder::MeetingRecorderManager>>()
        .map(|recorder| recorder.is_recording())
        .unwrap_or(false)
}

/// Show a notice that stays until something else takes the overlay over —
/// used by the meetings recorder for the "this machine is recording"
/// indicator (M8 Spec A1). Like the paste-fallback notice it uses the
/// `notice` state, so it appears even at `overlay_style: none`; unlike it,
/// nothing hides it automatically. `i18n_key` is resolved in the overlay
/// webview, so the notice follows the app language without a backend lookup.
pub fn show_persistent_notice(app_handle: &AppHandle, i18n_key: &str) {
    if let Some(overlay_window) = app_handle.get_webview_window("recording_overlay") {
        // Payload first, so the webview already has it when the state flips.
        let _ = overlay_window.emit("persistent-notice", serde_json::json!({ "key": i18n_key }));
    }
    show_overlay_state(app_handle, "notice");
}

/// Show a self-hiding notice carrying only an i18n key — for backend paths
/// that need to tell the user "not now" while the main window is hidden
/// (e.g. a dictation hotkey pressed during a meeting recording).
pub fn show_transient_notice(app_handle: &AppHandle, i18n_key: &str) {
    show_persistent_notice(app_handle, i18n_key);

    // Same generation guard as the paste-fallback notice: never hide an
    // overlay that a later state change has since taken over.
    let generation = OVERLAY_STATE_GENERATION.load(Ordering::Acquire);
    let app_handle = app_handle.clone();
    std::thread::spawn(move || {
        std::thread::sleep(NOTICE_VISIBLE);
        if OVERLAY_STATE_GENERATION.load(Ordering::Acquire) == generation {
            hide_recording_overlay(&app_handle);
        }
    });
}

/// Updates the overlay window position based on current settings
pub fn update_overlay_position(app_handle: &AppHandle) {
    if let Some(overlay_window) = app_handle.get_webview_window("recording_overlay") {
        #[cfg(target_os = "linux")]
        {
            update_gtk_layer_shell_anchors(&overlay_window);
        }

        #[cfg(target_os = "windows")]
        {
            let index = WINDOWS_OVERLAY_STATE.load(Ordering::Relaxed) as usize;
            let state = SIZED_STATES.get(index).copied().unwrap_or("recording");
            let (width, height) = overlay_dimensions(state);
            if let Err(error) = place_windows_overlay(app_handle, &overlay_window, width, height) {
                log::error!("Failed to update recording overlay position: {error}");
            }
        }

        #[cfg(not(target_os = "windows"))]
        {
            // Use the window's current size so centering stays correct whether the
            // overlay is in compact or streaming layout.
            let (width, height) = current_overlay_logical_size(&overlay_window)
                .unwrap_or((OVERLAY_WIDTH, OVERLAY_HEIGHT));
            if let Some((x, y)) = calculate_overlay_position(app_handle, width, height) {
                let _ = overlay_window
                    .set_position(tauri::Position::Logical(tauri::LogicalPosition { x, y }));
            }
        }
    }
}

/// Hides the recording overlay window with fade-out animation — unless a
/// meeting is recording, in which case its indicator goes back up instead.
/// This is the single central re-assert: every hide path (transient notice
/// expiry, dictation end, TTS) runs through here, so no caller has to
/// remember the meeting.
pub fn hide_recording_overlay(app_handle: &AppHandle) {
    run_hide(
        &mut || meeting_is_recording(app_handle),
        &mut || {
            show_meeting_indicator(
                app_handle,
                MeetingSources::from_bits(MEETING_SOURCES.load(Ordering::Acquire)),
            )
        },
        &mut || hide_overlay_window(app_handle),
    );
}

/// Blendet das Overlay-Fenster aus (Ausblend-Animation, dann `hide()`).
///
/// #15: das verzoegerte `hide()` gilt nur fuer den Zustand, der beim Ausblenden
/// aktuell war. Zeigt in den 300 ms ein anderer Zustand das Overlay (der
/// Meeting-Indikator einer neu gestarteten Aufnahme, ein Hinweis, ein Diktat), hat
/// der den Zaehler erhoeht, und das alte `hide()` laesst das Fenster stehen.
fn hide_overlay_window(app_handle: &AppHandle) {
    // Always hide the overlay regardless of settings - if setting was changed while recording,
    // we still want to hide it properly
    OTHER_OVERLAY_ACTIVE.store(false, Ordering::Release);
    CALL_OVERLAY_SHOWN.store(false, Ordering::Release);
    if let Some(overlay_window) = app_handle.get_webview_window("recording_overlay") {
        let generation = OVERLAY_STATE_GENERATION.load(Ordering::Acquire);
        // Emit event to trigger fade-out animation
        let _ = overlay_window.emit("hide-overlay", ());
        // Hide the window after a short delay to allow animation to complete
        let window_clone = overlay_window.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            if deferred_hide_allowed(generation, OVERLAY_STATE_GENERATION.load(Ordering::Acquire)) {
                let _ = window_clone.hide();
            }
        });
    }
}

// Cached "overlay is enabled" flag, kept in sync with overlay_style. Avoids
// reading the Tauri store on every audio callback (~24 Hz during recording).
// Defaults to false so the audio path doesn't emit until lib.rs::setup
// populates the cache from initial settings.
static OVERLAY_ENABLED: AtomicBool = AtomicBool::new(false);

/// Update the cached overlay-enabled flag. Called from `lib.rs` at
/// startup after settings load, and from `change_overlay_style_setting`
/// whenever the user changes whether the overlay is shown.
pub fn update_overlay_enabled_cache(enabled: bool) {
    OVERLAY_ENABLED.store(enabled, Ordering::Relaxed);
}

/// Set by the main window while a view that draws the microphone level is on
/// screen (the dictation test). Without it the level only ever reaches the
/// overlay, and with `overlay_style: none` it is not emitted at all.
static MAIN_WINDOW_WANTS_LEVELS: AtomicBool = AtomicBool::new(false);

pub fn set_main_window_level_monitoring(enabled: bool) {
    MAIN_WINDOW_WANTS_LEVELS.store(enabled, Ordering::Relaxed);
}

pub fn emit_levels(app_handle: &AppHandle, levels: &[f32]) {
    // Skip emission when the overlay is disabled. The recording_overlay
    // window is created at boot regardless of overlay_style, so without this
    // guard a hidden overlay's WebKit subprocess still
    // processes every event. Each event drives some kind of WebKit
    // C++ allocation that accumulates without bound (mechanism not
    // directly characterized; see issue #1279 for the investigation).
    // For users with `overlay_style: none` (the Linux default) this skip
    // eliminates the upstream driver of that accumulation.
    let main_wants_levels = MAIN_WINDOW_WANTS_LEVELS.load(Ordering::Relaxed);
    if !OVERLAY_ENABLED.load(Ordering::Relaxed) && !main_wants_levels {
        return;
    }

    // Throttle to ~30 FPS. Even with the overlay enabled, the raw audio
    // callback fires far faster than the UI needs; capping emission rate
    // cuts the per-frame `eval_script`/IPC volume that drives the wry
    // memory growth in issue #1279 (upstream tauri-apps/wry#1489).
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let last = LAST_MIC_LEVEL_EMIT.load(Ordering::Relaxed);
    if now.saturating_sub(last) < EMIT_THROTTLE_MS {
        return;
    }
    LAST_MIC_LEVEL_EMIT.store(now, Ordering::Relaxed);

    // Target only the overlay window. In Tauri 2 both `AppHandle::emit`
    // and `WebviewWindow::emit` broadcast to all webviews; Tauri's
    // listener filter then skips webviews with no registered listener
    // for the event, so the settings webview never received `mic-level`.
    // But the previous dual-call pattern still produced two `eval_script`
    // calls to the overlay per audio callback (one from each .emit()).
    // `emit_to` with the overlay's window label produces a single
    // eval_script call per callback, cutting the per-callback WebKit
    // dispatch work in half.
    if OVERLAY_ENABLED.load(Ordering::Relaxed) {
        let _ = app_handle.emit_to("recording_overlay", "mic-level", levels);
    }
    if main_wants_levels {
        let _ = app_handle.emit_to("main", "mic-level", levels);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_meeting_indicator_and_the_notice_show_even_with_the_overlay_off() {
        assert!(shows_despite_style_none("meeting"));
        assert!(shows_despite_style_none("notice"));
        assert!(!shows_despite_style_none("recording"));
        assert!(!shows_despite_style_none("call-hearing"));
    }

    #[test]
    fn the_meeting_pill_window_is_small_but_fits_its_tooltip() {
        let (w, h) = overlay_dimensions("meeting");
        // Smaller than the old text notice, never bigger than the Live panel.
        assert!(w < OVERLAY_NOTICE_WIDTH && h < OVERLAY_NOTICE_HEIGHT);
        assert!(w <= OVERLAY_STREAM_WIDTH && h <= OVERLAY_STREAM_HEIGHT);
        assert_eq!(
            SIZED_STATES[sized_state_index("meeting") as usize],
            "meeting"
        );
        assert_eq!(sized_state_index("call-hearing"), 0);
    }

    #[test]
    fn meeting_sources_survive_the_round_trip_through_the_atomic() {
        for mic in [false, true] {
            for system in [false, true] {
                let s = MeetingSources { mic, system };
                assert_eq!(MeetingSources::from_bits(s.to_bits()), s);
            }
        }
        // Only numbers reach the webview: two flags, nothing else.
        assert_eq!(
            serde_json::to_value(MeetingSources {
                mic: true,
                system: false
            })
            .unwrap(),
            serde_json::json!({ "mic": true, "system": false })
        );
    }

    #[test]
    fn a_hide_during_a_meeting_restores_the_recording_indicator() {
        // Spec A1: the indicator must outlive every other overlay episode —
        // a transient notice expiring must not silently end it.
        assert_eq!(hide_decision(true), HideDecision::RestoreMeetingIndicator);
        assert_eq!(hide_decision(false), HideDecision::Hide);
    }

    fn run(answers: &[bool]) -> (u32, u32, u32) {
        let asked = std::cell::Cell::new(0usize);
        let restored = std::cell::Cell::new(0u32);
        let hidden = std::cell::Cell::new(0u32);
        run_hide(
            &mut || {
                let i = asked.get();
                asked.set(i + 1);
                // Nach der letzten Antwort gilt sie weiter.
                answers[i.min(answers.len() - 1)]
            },
            &mut || restored.set(restored.get() + 1),
            &mut || hidden.set(hidden.get() + 1),
        );
        (asked.get() as u32, restored.get(), hidden.get())
    }

    #[test]
    fn a_running_meeting_gets_its_indicator_back_and_the_overlay_stays() {
        let (asked, restored, hidden) = run(&[true, true]);
        assert_eq!((restored, hidden), (1, 0));
        assert_eq!(
            asked, 2,
            "einmal fuer die Entscheidung, einmal gegen den Wettlauf"
        );
    }

    #[test]
    fn without_a_meeting_the_overlay_is_simply_hidden() {
        let (asked, restored, hidden) = run(&[false]);
        assert_eq!((asked, restored, hidden), (1, 0, 1));
    }

    /// Der Wettlauf: `stop()` stellt den Zustand zwischen der Frage und dem
    /// Wiederaufstellen auf Idle. Ohne die zweite Frage bliebe der Indikator als
    /// Zombie stehen, ohne dass ihn noch jemand ausblendet.
    #[test]
    fn a_meeting_that_ends_between_the_check_and_the_restore_leaves_no_zombie_indicator() {
        let (_, restored, hidden) = run(&[true, false]);
        assert_eq!(restored, 1, "es wurde (zu Recht) wieder aufgestellt");
        assert_eq!(hidden, 1, "und danach doch ausgeblendet");
    }

    #[test]
    fn a_delayed_hide_never_closes_an_overlay_a_later_state_has_taken_over() {
        assert!(deferred_hide_allowed(7, 7));
        // Meeting-Start (Indikator), Diktat oder Hinweis haben den Zaehler erhoeht.
        assert!(!deferred_hide_allowed(7, 8));
        assert!(!deferred_hide_allowed(7, 9));
    }

    #[test]
    fn monitor_hit_test_uses_half_open_physical_bounds() {
        let position = PhysicalPosition::new(-2560, -200);
        let size = PhysicalSize::new(2560, 1440);

        assert!(is_mouse_within_monitor((-2560, -200), &position, &size));
        assert!(is_mouse_within_monitor((-1, 1239), &position, &size));
        assert!(!is_mouse_within_monitor((0, 0), &position, &size));
        assert!(!is_mouse_within_monitor((-1, 1240), &position, &size));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_cursor_hit_test_does_not_scale_physical_monitor_bounds() {
        let position = PhysicalPosition::new(1920, 0);
        let size = PhysicalSize::new(3840, 2160);
        let cursor = (5000, 1000);

        assert!(is_mouse_within_monitor(cursor, &position, &size));

        // This is the old mixed-coordinate comparison. It excludes a cursor
        // that is visibly inside a secondary display running at 150%.
        let scale = 1.5;
        let logical_position = PhysicalPosition::new(
            (position.x as f64 / scale) as i32,
            (position.y as f64 / scale) as i32,
        );
        let logical_size = PhysicalSize::new(
            (size.width as f64 / scale) as u32,
            (size.height as f64 / scale) as u32,
        );
        assert!(!is_mouse_within_monitor(
            cursor,
            &logical_position,
            &logical_size
        ));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_overlay_bounds_use_destination_monitor_scale() {
        let monitor_position = PhysicalPosition::new(1920, 0);
        let monitor_size = PhysicalSize::new(3840, 2160);

        assert_eq!(
            windows_overlay_bounds(
                monitor_position,
                monitor_size,
                1.5,
                OVERLAY_WIDTH,
                OVERLAY_HEIGHT,
                OverlayPosition::Bottom,
            ),
            (3648, 2031, 384, 69)
        );
        assert_eq!(
            windows_overlay_bounds(
                monitor_position,
                monitor_size,
                1.5,
                OVERLAY_WIDTH,
                OVERLAY_HEIGHT,
                OverlayPosition::Top,
            ),
            (3648, 6, 384, 69)
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_overlay_bounds_support_negative_monitor_origins() {
        assert_eq!(
            windows_overlay_bounds(
                PhysicalPosition::new(-2560, -200),
                PhysicalSize::new(2560, 1440),
                1.25,
                OVERLAY_STREAM_WIDTH,
                OVERLAY_STREAM_HEIGHT,
                OverlayPosition::Bottom,
            ),
            (-1530, 1040, 500, 150)
        );
    }
}

/// Zustaende des Sprachgespraechs im Overlay (Hauptgespraech per Tastenkuerzel).
const CALL_OVERLAY_STATES: [&str; 4] = [
    "call-listening",
    "call-hearing",
    "call-thinking",
    "call-speaking",
];

/// Zeigt das Overlay gerade ein Gespraech? Nur dann darf ein Ende des Gespraechs
/// es ausblenden (ein Diktat oder Hinweis, das inzwischen uebernommen hat, bleibt).
static CALL_OVERLAY_SHOWN: AtomicBool = AtomicBool::new(false);

/// Ein anderer Zustand (Diktat, Transkription, Hinweis, Besprechung) besitzt das
/// Overlay, bis es ausgeblendet wird. Solange zeigt das Gespraech nichts.
static OTHER_OVERLAY_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Rein: Was soll ein Gespraechszustand am Overlay tun? `None` = nichts.
/// `blocked`: ein Diktat, Hinweis oder die Besprechungsanzeige besitzt das Overlay,
/// oder es ist abgeschaltet; dann zeigt und verbirgt das Gespraech nichts.
/// Unbekannte Zustaende werden verworfen.
pub(crate) fn call_overlay_action(
    state: Option<&str>,
    blocked: bool,
    call_shown: bool,
) -> Option<Option<&'static str>> {
    if blocked {
        return None;
    }
    match state {
        Some(s) => CALL_OVERLAY_STATES
            .iter()
            .find(|k| **k == s)
            .map(|k| Some(*k)),
        None if call_shown => Some(None),
        None => None,
    }
}

/// Status des Sprachgespraechs im Overlay, wie beim Diktat: Hoert zu, Hoert,
/// Denkt nach, Spricht. `None` blendet es aus (nur, wenn es ein Gespraech zeigt).
/// Das Hauptfenster ruft das auf, auch wenn es verborgen ist.
#[tauri::command]
#[specta::specta]
pub fn voice_call_overlay(app: AppHandle, state: Option<String>) {
    let dictating = app
        .try_state::<std::sync::Arc<crate::managers::audio::AudioRecordingManager>>()
        .map(|m| m.is_recording())
        .unwrap_or(false);
    let shown = CALL_OVERLAY_SHOWN.load(Ordering::Acquire);
    let style_off = settings::get_settings(&app).overlay_style == OverlayStyle::None;
    let blocked = dictating || style_off || OTHER_OVERLAY_ACTIVE.load(Ordering::Acquire);
    match call_overlay_action(state.as_deref(), blocked, shown) {
        Some(Some(s)) => {
            CALL_OVERLAY_SHOWN.store(true, Ordering::Release);
            show_overlay_state(&app, s);
        }
        Some(None) => {
            CALL_OVERLAY_SHOWN.store(false, Ordering::Release);
            hide_recording_overlay(&app);
        }
        None => {}
    }
}

#[cfg(test)]
mod call_overlay_tests {
    use super::call_overlay_action;

    #[test]
    fn known_call_states_show() {
        assert_eq!(
            call_overlay_action(Some("call-speaking"), false, false),
            Some(Some("call-speaking"))
        );
    }

    #[test]
    fn unknown_states_and_dictation_are_ignored() {
        assert_eq!(call_overlay_action(Some("recording"), false, false), None);
        assert_eq!(call_overlay_action(Some("call-hearing"), true, true), None);
    }

    #[test]
    fn hide_only_when_a_call_is_shown() {
        assert_eq!(call_overlay_action(None, false, true), Some(None));
        assert_eq!(call_overlay_action(None, false, false), None);
    }
}
