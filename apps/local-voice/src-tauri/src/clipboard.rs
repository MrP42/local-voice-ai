use crate::input::{self, EnigoState};
use crate::paste_guard::{self, PasteFallback, PasteTarget};
#[cfg(target_os = "linux")]
use crate::settings::TypingTool;
use crate::settings::{get_settings, AutoSubmitKey, ClipboardHandling, PasteMethod};
use enigo::{Direction, Enigo, Key, Keyboard};
use log::{info, warn};
use std::process::Command;
use std::time::Duration;
use tauri::{AppHandle, Manager};
use tauri_plugin_clipboard_manager::ClipboardExt;

#[cfg(target_os = "linux")]
use crate::utils::{is_kde_wayland, is_wayland};

/// Pastes text using the clipboard: saves current content, writes text, sends paste keystroke, restores clipboard.
fn paste_via_clipboard(
    enigo: &mut Enigo,
    text: &str,
    app_handle: &AppHandle,
    paste_method: &PasteMethod,
    paste_delay_ms: u64,
    paste_delay_after_ms: u64,
) -> Result<(), String> {
    let clipboard = app_handle.clipboard();
    let saved_text = clipboard.read_text().ok().filter(|t| !t.is_empty());
    // Only probe for an image when there is no text to restore. Text is by far the
    // common case, and reading an image decodes the full bitmap, so this keeps the
    // text path exactly as cheap as it was before.
    let saved_image = if saved_text.is_none() {
        clipboard.read_image().ok().map(|image| image.to_owned())
    } else {
        None
    };

    // Write text to clipboard first
    // On Wayland, prefer wl-copy for better compatibility (especially with umlauts)
    #[cfg(target_os = "linux")]
    let write_result = if is_wayland() && is_wl_copy_available() {
        info!("Using wl-copy for clipboard write on Wayland");
        write_clipboard_via_wl_copy(text)
    } else {
        clipboard
            .write_text(text)
            .map_err(|e| format!("Failed to write to clipboard: {}", e))
    };

    #[cfg(not(target_os = "linux"))]
    let write_result = clipboard
        .write_text(text)
        .map_err(|e| format!("Failed to write to clipboard: {}", e));

    write_result?;

    std::thread::sleep(Duration::from_millis(paste_delay_ms));

    // Send paste key combo
    #[cfg(target_os = "linux")]
    let key_combo_sent = try_send_key_combo_linux(paste_method)?;

    #[cfg(not(target_os = "linux"))]
    let key_combo_sent = false;

    // Fall back to enigo if no native tool handled it
    if !key_combo_sent {
        match paste_method {
            PasteMethod::CtrlV => input::send_paste_ctrl_v(enigo)?,
            PasteMethod::CtrlShiftV => input::send_paste_ctrl_shift_v(enigo)?,
            PasteMethod::ShiftInsert => input::send_paste_shift_insert(enigo)?,
            _ => return Err("Invalid paste method for clipboard paste".into()),
        }
    }

    std::thread::sleep(Duration::from_millis(paste_delay_after_ms));

    // Restore original clipboard content.
    // Text takes priority so this path stays identical to the previous behavior;
    // an image is only restored when the clipboard held no text at all, which is
    // the case that used to silently wipe screenshots.
    if let Some(clipboard_content) = saved_text {
        // On Wayland, prefer wl-copy for better compatibility
        #[cfg(target_os = "linux")]
        if is_wayland() && is_wl_copy_available() {
            let _ = write_clipboard_via_wl_copy(&clipboard_content);
        } else {
            let _ = clipboard.write_text(&clipboard_content);
        }

        #[cfg(not(target_os = "linux"))]
        let _ = clipboard.write_text(&clipboard_content);
    } else if let Some(image) = saved_image {
        info!("Restoring image to clipboard");
        let _ = clipboard.write_image(&image);
    } else {
        // Nothing was there to begin with — don't leave the transcription behind.
        let _ = clipboard.clear();
    }

    Ok(())
}

/// Attempts to send a key combination using Linux-native tools.
/// Returns `Ok(true)` if a native tool handled it, `Ok(false)` to fall back to enigo.
#[cfg(target_os = "linux")]
fn try_send_key_combo_linux(paste_method: &PasteMethod) -> Result<bool, String> {
    if is_wayland() {
        // Wayland: prefer wtype (but not on KDE), then dotool, then ydotool
        // Note: wtype doesn't work on KDE (no zwp_virtual_keyboard_manager_v1 support)
        if !is_kde_wayland() && is_wtype_available() {
            info!("Using wtype for key combo");
            send_key_combo_via_wtype(paste_method)?;
            return Ok(true);
        }
        if is_dotool_available() {
            info!("Using dotool for key combo");
            send_key_combo_via_dotool(paste_method)?;
            return Ok(true);
        }
        if is_ydotool_available() {
            info!("Using ydotool for key combo");
            send_key_combo_via_ydotool(paste_method)?;
            return Ok(true);
        }
    } else {
        // X11: prefer xdotool, then ydotool
        if is_xdotool_available() {
            info!("Using xdotool for key combo");
            send_key_combo_via_xdotool(paste_method)?;
            return Ok(true);
        }
        if is_ydotool_available() {
            info!("Using ydotool for key combo");
            send_key_combo_via_ydotool(paste_method)?;
            return Ok(true);
        }
    }

    Ok(false)
}

/// Attempts to type text directly using Linux-native tools.
/// Returns `Ok(true)` if a native tool handled it, `Ok(false)` to fall back to enigo.
#[cfg(target_os = "linux")]
fn try_direct_typing_linux(text: &str, preferred_tool: TypingTool) -> Result<bool, String> {
    // If user specified a tool, try only that one
    if preferred_tool != TypingTool::Auto {
        return match preferred_tool {
            TypingTool::Wtype if is_wtype_available() => {
                info!("Using user-specified wtype");
                type_text_via_wtype(text)?;
                Ok(true)
            }
            TypingTool::Kwtype if is_kwtype_available() => {
                info!("Using user-specified kwtype");
                type_text_via_kwtype(text)?;
                Ok(true)
            }
            TypingTool::Dotool if is_dotool_available() => {
                info!("Using user-specified dotool");
                type_text_via_dotool(text)?;
                Ok(true)
            }
            TypingTool::Ydotool if is_ydotool_available() => {
                info!("Using user-specified ydotool");
                type_text_via_ydotool(text)?;
                Ok(true)
            }
            TypingTool::Xdotool if is_xdotool_available() => {
                info!("Using user-specified xdotool");
                type_text_via_xdotool(text)?;
                Ok(true)
            }
            _ => Err(format!(
                "Typing tool {:?} is not available on this system",
                preferred_tool
            )),
        };
    }

    // Auto mode - existing fallback chain
    if is_wayland() {
        // KDE Wayland: prefer kwtype (uses KDE Fake Input protocol, supports umlauts)
        if is_kde_wayland() && is_kwtype_available() {
            info!("Using kwtype for direct text input on KDE Wayland");
            type_text_via_kwtype(text)?;
            return Ok(true);
        }
        // Wayland: prefer wtype, then dotool, then ydotool
        // Note: wtype doesn't work on KDE (no zwp_virtual_keyboard_manager_v1 support)
        if !is_kde_wayland() && is_wtype_available() {
            info!("Using wtype for direct text input");
            type_text_via_wtype(text)?;
            return Ok(true);
        }
        if is_dotool_available() {
            info!("Using dotool for direct text input");
            type_text_via_dotool(text)?;
            return Ok(true);
        }
        if is_ydotool_available() {
            info!("Using ydotool for direct text input");
            type_text_via_ydotool(text)?;
            return Ok(true);
        }
    } else {
        // X11: prefer xdotool, then ydotool
        if is_xdotool_available() {
            info!("Using xdotool for direct text input");
            type_text_via_xdotool(text)?;
            return Ok(true);
        }
        if is_ydotool_available() {
            info!("Using ydotool for direct text input");
            type_text_via_ydotool(text)?;
            return Ok(true);
        }
    }

    Ok(false)
}

/// Returns the list of available typing tools on this system.
/// Always includes "auto" as the first entry.
#[cfg(target_os = "linux")]
pub fn get_available_typing_tools() -> Vec<String> {
    let mut tools = vec!["auto".to_string()];
    if is_wtype_available() {
        tools.push("wtype".to_string());
    }
    if is_kwtype_available() {
        tools.push("kwtype".to_string());
    }
    if is_dotool_available() {
        tools.push("dotool".to_string());
    }
    if is_ydotool_available() {
        tools.push("ydotool".to_string());
    }
    if is_xdotool_available() {
        tools.push("xdotool".to_string());
    }
    tools
}

/// Check if wtype is available (Wayland text input tool)
#[cfg(target_os = "linux")]
fn is_wtype_available() -> bool {
    Command::new("which")
        .arg("wtype")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

/// Check if dotool is available (another Wayland text input tool)
#[cfg(target_os = "linux")]
fn is_dotool_available() -> bool {
    Command::new("which")
        .arg("dotool")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

/// Check if ydotool is available (uinput-based, works on both Wayland and X11)
#[cfg(target_os = "linux")]
fn is_ydotool_available() -> bool {
    Command::new("which")
        .arg("ydotool")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn is_xdotool_available() -> bool {
    Command::new("which")
        .arg("xdotool")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

/// Check if kwtype is available (KDE Wayland virtual keyboard input tool)
#[cfg(target_os = "linux")]
fn is_kwtype_available() -> bool {
    Command::new("which")
        .arg("kwtype")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

/// Check if wl-copy is available (Wayland clipboard tool)
#[cfg(target_os = "linux")]
fn is_wl_copy_available() -> bool {
    Command::new("which")
        .arg("wl-copy")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

/// Type text directly via wtype on Wayland.
#[cfg(target_os = "linux")]
fn type_text_via_wtype(text: &str) -> Result<(), String> {
    let output = Command::new("wtype")
        .arg("--") // Protect against text starting with -
        .arg(text)
        .output()
        .map_err(|e| format!("Failed to execute wtype: {}", e))?;

    if !output.status.success() {
        return Err(fehlschlag("wtype", &output));
    }

    Ok(())
}

/// Type text directly via xdotool on X11.
#[cfg(target_os = "linux")]
fn type_text_via_xdotool(text: &str) -> Result<(), String> {
    let output = Command::new("xdotool")
        .arg("type")
        .arg("--clearmodifiers")
        .arg("--")
        .arg(text)
        .output()
        .map_err(|e| format!("Failed to execute xdotool: {}", e))?;

    if !output.status.success() {
        return Err(fehlschlag("xdotool", &output));
    }

    Ok(())
}

/// Type text directly via dotool (works on both Wayland and X11 via uinput).
#[cfg(target_os = "linux")]
fn type_text_via_dotool(text: &str) -> Result<(), String> {
    use std::io::Write;
    use std::process::Stdio;

    let mut child = Command::new("dotool")
        .stdin(Stdio::piped())
        // Sonst stünde seine Ausgabe, womöglich mit dem Text, unmittelbar auf der Konsole.
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to spawn dotool: {}", e))?;

    if let Some(mut stdin) = child.stdin.take() {
        // dotool uses "type <text>" command
        writeln!(stdin, "type {}", text)
            .map_err(|e| format!("Failed to write to dotool stdin: {}", e))?;
    }

    let output = child
        .wait_with_output()
        .map_err(|e| format!("Failed to wait for dotool: {}", e))?;

    if !output.status.success() {
        return Err(fehlschlag("dotool", &output));
    }

    Ok(())
}

/// Type text directly via ydotool (uinput-based, requires ydotoold daemon).
#[cfg(target_os = "linux")]
fn type_text_via_ydotool(text: &str) -> Result<(), String> {
    let output = Command::new("ydotool")
        .arg("type")
        .arg("--")
        .arg(text)
        .output()
        .map_err(|e| format!("Failed to execute ydotool: {}", e))?;

    if !output.status.success() {
        return Err(fehlschlag("ydotool", &output));
    }

    Ok(())
}

/// Type text directly via kwtype (KDE Wayland virtual keyboard, uses KDE Fake Input protocol).
#[cfg(target_os = "linux")]
fn type_text_via_kwtype(text: &str) -> Result<(), String> {
    let output = Command::new("kwtype")
        .arg("--")
        .arg(text)
        .output()
        .map_err(|e| format!("Failed to execute kwtype: {}", e))?;

    if !output.status.success() {
        return Err(fehlschlag("kwtype", &output));
    }

    Ok(())
}

/// Write text to clipboard via wl-copy (Wayland clipboard tool).
/// Uses Stdio::null() to avoid blocking on repeated calls — wl-copy forks a
/// daemon that inherits piped fds, causing read_to_end to hang indefinitely.
#[cfg(target_os = "linux")]
fn write_clipboard_via_wl_copy(text: &str) -> Result<(), String> {
    use std::process::Stdio;
    let status = Command::new("wl-copy")
        .arg("--")
        .arg(text)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("Failed to execute wl-copy: {}", e))?;

    if !status.success() {
        return Err("wl-copy failed".into());
    }

    Ok(())
}

/// Send a key combination (e.g., Ctrl+V) via wtype on Wayland.
#[cfg(target_os = "linux")]
fn send_key_combo_via_wtype(paste_method: &PasteMethod) -> Result<(), String> {
    let args: Vec<&str> = match paste_method {
        PasteMethod::CtrlV => vec!["-M", "ctrl", "-k", "v"],
        PasteMethod::ShiftInsert => vec!["-M", "shift", "-k", "Insert"],
        PasteMethod::CtrlShiftV => vec!["-M", "ctrl", "-M", "shift", "-k", "v"],
        _ => return Err("Unsupported paste method".into()),
    };

    let output = Command::new("wtype")
        .args(&args)
        .output()
        .map_err(|e| format!("Failed to execute wtype: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("wtype failed: {}", stderr));
    }

    Ok(())
}

/// Send a key combination (e.g., Ctrl+V) via dotool.
#[cfg(target_os = "linux")]
fn send_key_combo_via_dotool(paste_method: &PasteMethod) -> Result<(), String> {
    let command;
    match paste_method {
        PasteMethod::CtrlV => command = "echo key ctrl+v | dotool",
        PasteMethod::ShiftInsert => command = "echo key shift+insert | dotool",
        PasteMethod::CtrlShiftV => command = "echo key ctrl+shift+v | dotool",
        _ => return Err("Unsupported paste method".into()),
    }
    use std::process::Stdio;
    let status = Command::new("sh")
        .arg("-c")
        .arg(command)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("Failed to execute dotool: {}", e))?;
    if !status.success() {
        return Err("dotool failed".into());
    }

    Ok(())
}

/// Send a key combination (e.g., Ctrl+V) via ydotool (requires ydotoold daemon).
#[cfg(target_os = "linux")]
fn send_key_combo_via_ydotool(paste_method: &PasteMethod) -> Result<(), String> {
    // ydotool uses Linux input event keycodes with format <keycode>:<pressed>
    // where pressed is 1 for down, 0 for up. Keycodes: ctrl=29, shift=42, v=47, insert=110
    let args: Vec<&str> = match paste_method {
        PasteMethod::CtrlV => vec!["key", "29:1", "47:1", "47:0", "29:0"],
        PasteMethod::ShiftInsert => vec!["key", "42:1", "110:1", "110:0", "42:0"],
        PasteMethod::CtrlShiftV => vec!["key", "29:1", "42:1", "47:1", "47:0", "42:0", "29:0"],
        _ => return Err("Unsupported paste method".into()),
    };

    let output = Command::new("ydotool")
        .args(&args)
        .output()
        .map_err(|e| format!("Failed to execute ydotool: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("ydotool failed: {}", stderr));
    }

    Ok(())
}

/// Send a key combination (e.g., Ctrl+V) via xdotool on X11.
#[cfg(target_os = "linux")]
fn send_key_combo_via_xdotool(paste_method: &PasteMethod) -> Result<(), String> {
    let key_combo = match paste_method {
        PasteMethod::CtrlV => "ctrl+v",
        PasteMethod::CtrlShiftV => "ctrl+shift+v",
        PasteMethod::ShiftInsert => "shift+Insert",
        _ => return Err("Unsupported paste method".into()),
    };

    let output = Command::new("xdotool")
        .arg("key")
        .arg("--clearmodifiers")
        .arg(key_combo)
        .output()
        .map_err(|e| format!("Failed to execute xdotool: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("xdotool failed: {}", stderr));
    }

    Ok(())
}

/// Fehlermeldung eines Programms, das den Text bekommen hat. Seine Ausgabe kann ihn enthalten und die Meldung landet
/// im Protokoll: darum nur Rückgabewert und Längen.
fn fehlschlag(programm: &str, output: &std::process::Output) -> String {
    format!(
        "{programm} failed with exit code {:?} (stderr: {} bytes, stdout: {} bytes)",
        output.status.code(),
        output.stderr.len(),
        output.stdout.len()
    )
}

/// Pastes text by invoking an external script.
/// The script receives the text to paste as a single argument.
fn paste_via_external_script(text: &str, script_path: &str) -> Result<(), String> {
    info!("Pasting via external script: {}", script_path);

    let output = Command::new(script_path)
        .arg(text)
        .output()
        .map_err(|e| format!("Failed to execute external script '{}': {}", script_path, e))?;

    if !output.status.success() {
        return Err(fehlschlag(
            &format!("External script '{script_path}'"),
            &output,
        ));
    }

    Ok(())
}

/// Types text directly by simulating individual key presses.
fn paste_direct(
    enigo: &mut Enigo,
    text: &str,
    #[cfg(target_os = "linux")] typing_tool: TypingTool,
) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        if try_direct_typing_linux(text, typing_tool)? {
            return Ok(());
        }
        info!("Falling back to enigo for direct text input");
    }

    input::paste_text_direct(enigo, text)
}

fn send_return_key(enigo: &mut Enigo, key_type: AutoSubmitKey) -> Result<(), String> {
    match key_type {
        AutoSubmitKey::Enter => {
            enigo
                .key(Key::Return, Direction::Press)
                .map_err(|e| format!("Failed to press Return key: {}", e))?;
            enigo
                .key(Key::Return, Direction::Release)
                .map_err(|e| format!("Failed to release Return key: {}", e))?;
        }
        AutoSubmitKey::CtrlEnter => {
            enigo
                .key(Key::Control, Direction::Press)
                .map_err(|e| format!("Failed to press Control key: {}", e))?;
            enigo
                .key(Key::Return, Direction::Press)
                .map_err(|e| format!("Failed to press Return key: {}", e))?;
            enigo
                .key(Key::Return, Direction::Release)
                .map_err(|e| format!("Failed to release Return key: {}", e))?;
            enigo
                .key(Key::Control, Direction::Release)
                .map_err(|e| format!("Failed to release Control key: {}", e))?;
        }
        AutoSubmitKey::CmdEnter => {
            enigo
                .key(Key::Meta, Direction::Press)
                .map_err(|e| format!("Failed to press Meta/Cmd key: {}", e))?;
            enigo
                .key(Key::Return, Direction::Press)
                .map_err(|e| format!("Failed to press Return key: {}", e))?;
            enigo
                .key(Key::Return, Direction::Release)
                .map_err(|e| format!("Failed to release Return key: {}", e))?;
            enigo
                .key(Key::Meta, Direction::Release)
                .map_err(|e| format!("Failed to release Meta/Cmd key: {}", e))?;
        }
    }

    Ok(())
}

/// Schickt dieser Einfuegeweg Tasten (und muss deshalb auf das Loslassen der
/// Hotkey-Tasten warten)? `None` und `ExternalScript` senden keine.
fn paste_method_sends_keys(paste_method: PasteMethod) -> bool {
    !matches!(
        paste_method,
        PasteMethod::None | PasteMethod::ExternalScript
    )
}

/// Wartet vor dem Einfuegen, bis die Umschalttasten des Hotkeys losgelassen sind
/// (hoechstens `max`), aber nur bei Wegen, die Tasten senden. Eine Stapel-
/// Transkription ist ~80 ms nach dem Stopp-Druck fertig, also bevor der Nutzer
/// Strg/Win losgelassen hat; in ein Ziel mit gehaltenem Strg getippter oder
/// eingefuegter Text geht verloren (Chromium-Ziele lesen ihn als Tastenkuerzel).
/// Ein Ort fuer beide Einfuegepfade (`paste` und der geschuetzte Windows-Zweig):
/// vorher stand die Wartezeit nur im alten Pfad (#15). `held` ist die
/// Tastaturabfrage (im Test simuliert).
fn wait_for_chord_release(
    paste_method: PasteMethod,
    held: &mut dyn FnMut() -> bool,
    max: Duration,
    poll: Duration,
) -> Duration {
    if !paste_method_sends_keys(paste_method) {
        return Duration::ZERO;
    }
    input::wait_for_modifiers_released_with(held, max, poll)
}

/// Die Wartezeit mit der echten Tastatur: von beiden Einfuegepfaden vor dem ersten
/// Tastendruck gerufen. Logt, wenn es spuerbar gewartet hat.
fn wait_before_keystrokes(paste_method: PasteMethod) -> Duration {
    let waited = wait_for_chord_release(
        paste_method,
        &mut input::modifiers_physically_held,
        input::MODIFIER_RELEASE_TIMEOUT,
        Duration::from_millis(10),
    );
    if waited > Duration::from_millis(20) {
        info!("paste: waited {waited:?} for modifier keys to be released");
    }
    waited
}

fn should_send_auto_submit(auto_submit: bool, paste_method: PasteMethod) -> bool {
    auto_submit && paste_method != PasteMethod::None
}

/// Outcome of the guarded dictation paste.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardedPasteOutcome {
    /// Every observable check passed and exactly one paste was delivered.
    Pasted,
    /// The user configured `PasteMethod::None`; nothing was attempted.
    NothingToDo,
    /// The paste was not (or not verifiably) delivered. Unless the reason says
    /// otherwise, the full transcript was left in the clipboard on purpose and
    /// the caller must show a visible notice.
    Fallback(PasteFallback),
}

/// `AXIsProcessTrusted` — whether macOS lets this process post synthetic
/// input events. Querying it does NOT show the permission prompt.
#[cfg(target_os = "macos")]
fn macos_accessibility_trusted() -> bool {
    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> u8;
    }
    unsafe { AXIsProcessTrusted() != 0 }
}

/// Write `text` to the clipboard and verify it landed there by reading it
/// back. One silent retry, because another process can hold the clipboard
/// open for a moment.
fn write_clipboard_verified(app_handle: &AppHandle, text: &str) -> bool {
    let clipboard = app_handle.clipboard();
    for attempt in 0..2 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(60));
        }
        if clipboard.write_text(text).is_err() {
            continue;
        }
        if clipboard.read_text().is_ok_and(|readback| readback == text) {
            return true;
        }
    }
    false
}

/// Leave `text` in the clipboard because inserting it is off the table, and
/// name the reason to show. For text a multi-insert run (sentence mode, live
/// injection) kept back: the run already knows it must not insert, or an
/// insertion attempt has an unknown outcome and a second one could duplicate
/// the text (D7). Returns `reason` when the clipboard verifiably holds the
/// text, `ClipboardUnverified` otherwise (then it only survives in the
/// history).
pub fn park_in_clipboard(
    text: &str,
    app_handle: &AppHandle,
    reason: PasteFallback,
) -> PasteFallback {
    // Same transform as the guarded paste applies, so parked content and a
    // delivered paste are byte-identical.
    let parked = if get_settings(app_handle).append_trailing_space {
        format!("{} ", text)
    } else {
        text.to_string()
    };
    if write_clipboard_verified(app_handle, &parked) {
        reason
    } else {
        PasteFallback::ClipboardUnverified
    }
}

/// G2 (#497): legt `text` in die Zwischenablage und prueft es per Rueckles.
pub fn copy_text_verified(app_handle: &AppHandle, text: &str) -> bool {
    write_clipboard_verified(app_handle, text)
}

/// Prueft nach den Wartezeiten erneut das Zielfenster, unmittelbar vor Ctrl+V.
fn notice_paste_focus_check(
    target: Option<PasteTarget>,
    current_foreground: Option<isize>,
) -> Result<(), PasteFallback> {
    let target = target.ok_or(PasteFallback::NoTarget)?;
    if current_foreground != Some(target.hwnd) {
        return Err(PasteFallback::FocusChanged);
    }
    Ok(())
}

/// G2 (#497): fuegt einen Hinweistext auf ausdruecklichen Knopfdruck in das
/// fokussierte Chatfeld des Fensters `target` ein.
///
/// Immer Ctrl+V (Cmd+V auf dem Mac), unabhaengig von der Einfuegemethode des
/// Diktats, und NIE Enter oder "Auto-Senden": gesendet wird nur, wenn der Nutzer
/// es selbst tut. Sonst dieselben Sicherungen wie beim Diktat (`paste_guard`:
/// Fokus, Rechte, Berechtigung). Der Aufrufer hat `target` schon als
/// Besprechungs-App oder Browser geprueft (`compliance::notice::paste_target_decision`).
///
/// Zwischenablage, Soll: scheitert eine Sicherung, bleibt der Hinweistext
/// ABSICHTLICH in der Zwischenablage (und ersetzt deren frueheren Inhalt), damit
/// der Nutzer ihn selbst einfuegen kann; der Grund wird gemeldet, und die
/// Meldung der Oberflaeche sagt, dass der Text in der Zwischenablage liegt.
/// Den frueheren Inhalt stellt NUR ein gelungenes Einfuegen wieder her.
pub fn paste_notice_guarded(
    text: &str,
    app_handle: AppHandle,
    target: Option<PasteTarget>,
) -> GuardedPasteOutcome {
    let park = |reason: PasteFallback| -> GuardedPasteOutcome {
        if write_clipboard_verified(&app_handle, text) {
            GuardedPasteOutcome::Fallback(reason)
        } else {
            GuardedPasteOutcome::Fallback(PasteFallback::ClipboardUnverified)
        }
    };

    #[cfg(target_os = "macos")]
    if !macos_accessibility_trusted() {
        warn!("notice paste: macOS Accessibility permission missing");
        return park(PasteFallback::AccessibilityDenied);
    }

    // Ob das Ziel unveraendert im Vordergrund steht, sieht nur Windows.
    if cfg!(target_os = "windows") {
        let foreground = paste_guard::current_foreground();
        let self_is_elevated = paste_guard::self_elevated();
        let target_is_elevated = target.and_then(|t| paste_guard::process_elevated(t.pid));
        if let Err(reason) =
            paste_guard::preflight(target, foreground, |_| target_is_elevated, self_is_elevated)
        {
            return park(reason);
        }
    }

    let settings = get_settings(&app_handle);
    wait_before_keystrokes(PasteMethod::CtrlV);

    let clipboard = app_handle.clipboard();
    let saved_text = clipboard.read_text().ok().filter(|t| !t.is_empty());
    let saved_image = if saved_text.is_none() {
        clipboard.read_image().ok().map(|image| image.to_owned())
    } else {
        None
    };

    if !write_clipboard_verified(&app_handle, text) {
        return GuardedPasteOutcome::Fallback(PasteFallback::ClipboardUnverified);
    }

    let Some(enigo_state) = app_handle.try_state::<EnigoState>() else {
        warn!("notice paste: Enigo state not initialized");
        return GuardedPasteOutcome::Fallback(PasteFallback::InjectionFailed);
    };
    let mut enigo = match enigo_state.0.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };

    std::thread::sleep(Duration::from_millis(settings.paste_delay_ms));

    if cfg!(target_os = "windows") {
        if let Err(reason) = notice_paste_focus_check(target, paste_guard::current_foreground()) {
            return GuardedPasteOutcome::Fallback(reason);
        }
    }

    // Genau ein Versuch, und nur der Einfuege-Tastendruck.
    if let Err(error) = input::send_paste_ctrl_v(&mut enigo) {
        warn!("notice paste: injection failed: {error}");
        return GuardedPasteOutcome::Fallback(PasteFallback::InjectionFailed);
    }
    drop(enigo);

    // Dem Ziel Zeit lassen, bevor die Zwischenablage sich wieder aendert.
    std::thread::sleep(Duration::from_millis(
        settings.paste_delay_after_ms.max(150),
    ));

    if cfg!(target_os = "windows") && paste_guard::current_foreground() != target.map(|t| t.hwnd) {
        return GuardedPasteOutcome::Fallback(PasteFallback::FocusChangedDuringPaste);
    }

    if let Some(previous) = saved_text {
        let _ = clipboard.write_text(&previous);
    } else if let Some(image) = saved_image {
        let _ = clipboard.write_image(&image);
    } else {
        let _ = clipboard.clear();
    }
    GuardedPasteOutcome::Pasted
}

/// Paste a finished dictation with fail-closed guards (Windows).
///
/// The contract behind it: a successfully finished dictation either lands in
/// the window the user stopped in, or the full transcript stays in the
/// clipboard and the caller shows a visible notice. Silent loss is the one
/// outcome this function must never produce; the invisible failure modes that
/// remain (a target that ignores Ctrl+V) are documented, and the transcript
/// additionally survives in the history window.
///
/// On non-Windows targets the guards cannot observe anything, so this
/// delegates to the legacy [`paste`] unchanged.
pub fn paste_transcript_guarded(
    text: String,
    app_handle: AppHandle,
    target: Option<PasteTarget>,
) -> GuardedPasteOutcome {
    if !cfg!(target_os = "windows") {
        let settings = get_settings(&app_handle);
        // What a manual paste should insert: same trailing-space transform
        // that paste() applies internally, so parked clipboard content and a
        // delivered paste are byte-identical.
        let parked_text = if settings.append_trailing_space {
            format!("{} ", text)
        } else {
            text.clone()
        };

        if settings.paste_method == PasteMethod::None {
            // Same shape as the Windows branch below: honour the opt-in
            // copy-to-clipboard side effect (which paste() would also do,
            // but the guarded outcome must say NothingToDo, not Pasted).
            if settings.clipboard_handling == ClipboardHandling::CopyToClipboard {
                let _ = app_handle.clipboard().write_text(&parked_text);
            }
            return GuardedPasteOutcome::NothingToDo;
        }

        // Without the Accessibility permission macOS drops synthetic
        // keystrokes WITHOUT an error: paste() would report success, and its
        // clipboard-restore step would then remove the transcript again —
        // the text would survive only in history. Park it instead and tell
        // the user what is missing. (Ad-hoc-signed builds lose the granted
        // permission on every update, so this is a common state, not an
        // edge case.) ExternalScript stays exempt: a user script needs no
        // Accessibility permission and may be exactly the workaround for it.
        #[cfg(target_os = "macos")]
        if settings.paste_method != PasteMethod::ExternalScript && !macos_accessibility_trusted() {
            warn!(
                "paste: macOS Accessibility permission missing — parking transcript in clipboard"
            );
            if write_clipboard_verified(&app_handle, &parked_text) {
                return GuardedPasteOutcome::Fallback(PasteFallback::AccessibilityDenied);
            }
            return GuardedPasteOutcome::Fallback(PasteFallback::ClipboardUnverified);
        }

        return match paste(text.clone(), app_handle.clone()) {
            Ok(()) => GuardedPasteOutcome::Pasted,
            Err(_) => {
                // paste() only errors BEFORE delivering the keystroke (post-
                // paste steps log instead of erroring, see its tail), and its
                // clipboard restore has then already run — re-park so the
                // fallback notice's "the text is in the clipboard" is true.
                if write_clipboard_verified(&app_handle, &parked_text) {
                    GuardedPasteOutcome::Fallback(PasteFallback::InjectionFailed)
                } else {
                    GuardedPasteOutcome::Fallback(PasteFallback::ClipboardUnverified)
                }
            }
        };
    }

    let settings = get_settings(&app_handle);
    let paste_method = settings.paste_method;
    if paste_method == PasteMethod::None {
        // The user opted out of auto-paste entirely; keep the legacy
        // copy-to-clipboard side effect and do nothing else.
        if settings.clipboard_handling == ClipboardHandling::CopyToClipboard {
            let _ = app_handle.clipboard().write_text(&text);
        }
        return GuardedPasteOutcome::NothingToDo;
    }

    let text = if settings.append_trailing_space {
        format!("{} ", text)
    } else {
        text
    };

    // #15 (finding from G2a): this path did not wait for the hotkey chord to be
    // released, unlike `paste`. A batch transcription is ready ~80 ms after the
    // stop press; Ctrl+V or typed text sent while Ctrl/Win are still physically
    // held is swallowed by Chromium-based targets. Waiting HERE, before the
    // foreground is read for the preflight, keeps the guard's view of the target
    // as close as possible to the moment of injection. Timed out (a key held on
    // purpose): carry on, exactly one attempt follows.
    wait_before_keystrokes(paste_method);

    // Log the inputs of the decision, never the transcript. Without this a
    // guard that silently decides "fine, paste it" is indistinguishable from
    // one that never ran.
    let foreground = paste_guard::current_foreground();
    let self_is_elevated = paste_guard::self_elevated();
    let target_is_elevated = target.and_then(|t| paste_guard::process_elevated(t.pid));
    info!(
        "paste guard: target={:?} foreground={:?} self_elevated={} target_elevated={:?}",
        target, foreground, self_is_elevated, target_is_elevated
    );

    let target = match paste_guard::preflight(
        target,
        foreground,
        |_| target_is_elevated,
        self_is_elevated,
    ) {
        Ok(target) => target,
        Err(reason) => {
            // No paste attempt. Park the transcript in the clipboard so the
            // user can insert it manually — and only claim that in the notice
            // if the clipboard verifiably holds it.
            if write_clipboard_verified(&app_handle, &text) {
                return GuardedPasteOutcome::Fallback(reason);
            }
            return GuardedPasteOutcome::Fallback(PasteFallback::ClipboardUnverified);
        }
    };

    // Save the previous clipboard for the success path. Text has priority;
    // an image is only probed when there is no text (same policy as the
    // legacy paste path).
    let clipboard = app_handle.clipboard();
    let saved_text = clipboard.read_text().ok().filter(|t| !t.is_empty());
    let saved_image = if saved_text.is_none() {
        clipboard.read_image().ok().map(|image| image.to_owned())
    } else {
        None
    };

    let uses_clipboard = matches!(
        paste_method,
        PasteMethod::CtrlV | PasteMethod::CtrlShiftV | PasteMethod::ShiftInsert
    );
    if uses_clipboard && !write_clipboard_verified(&app_handle, &text) {
        return GuardedPasteOutcome::Fallback(PasteFallback::ClipboardUnverified);
    }

    let enigo_state = match app_handle.try_state::<EnigoState>() {
        Some(state) => state,
        None => {
            warn!("guarded paste: Enigo state not initialized");
            return GuardedPasteOutcome::Fallback(PasteFallback::InjectionFailed);
        }
    };
    let mut enigo = match enigo_state.0.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            warn!("guarded paste: Enigo mutex poisoned, recovering");
            poisoned.into_inner()
        }
    };

    std::thread::sleep(Duration::from_millis(settings.paste_delay_ms));

    // Exactly one attempt, no matter what.
    let injection = match paste_method {
        PasteMethod::CtrlV => input::send_paste_ctrl_v(&mut enigo),
        PasteMethod::CtrlShiftV => input::send_paste_ctrl_shift_v(&mut enigo),
        PasteMethod::ShiftInsert => input::send_paste_shift_insert(&mut enigo),
        PasteMethod::Direct => paste_direct(
            &mut enigo,
            &text,
            #[cfg(target_os = "linux")]
            settings.typing_tool,
        ),
        PasteMethod::ExternalScript => {
            let script = settings
                .external_script_path
                .as_deref()
                .filter(|path| !path.is_empty());
            match script {
                Some(path) => paste_via_external_script(&text, path),
                None => Err("External script path is not configured".to_string()),
            }
        }
        PasteMethod::None => unreachable!("handled above"),
    };
    if let Err(error) = injection {
        warn!("guarded paste: injection failed: {error}");
        drop(enigo);
        // For non-clipboard methods the transcript is not in the clipboard
        // yet; park it there so the notice can point somewhere real.
        if uses_clipboard || write_clipboard_verified(&app_handle, &text) {
            return GuardedPasteOutcome::Fallback(PasteFallback::InjectionFailed);
        }
        return GuardedPasteOutcome::Fallback(PasteFallback::ClipboardUnverified);
    }

    // Give the target time to service the paste before the clipboard changes
    // again. The floor matters: pasting is asynchronous, and restoring the old
    // clipboard too early makes the target read the OLD content.
    std::thread::sleep(Duration::from_millis(
        settings.paste_delay_after_ms.max(150),
    ));

    if paste_guard::current_foreground() != Some(target.hwnd) {
        // Focus moved while the paste was in flight; whether the right window
        // received it is unknowable. Keep the transcript in the clipboard and
        // say so instead of restoring.
        return GuardedPasteOutcome::Fallback(PasteFallback::FocusChangedDuringPaste);
    }

    if should_send_auto_submit(settings.auto_submit, paste_method) {
        std::thread::sleep(Duration::from_millis(50));
        if let Err(error) = send_return_key(&mut enigo, settings.auto_submit_key) {
            warn!("guarded paste: auto-submit failed: {error}");
        }
    }
    drop(enigo);

    // Success path: restore the previous clipboard only now, per setting.
    if uses_clipboard {
        match settings.clipboard_handling {
            ClipboardHandling::CopyToClipboard => {
                // Transcript intentionally stays in the clipboard.
            }
            _ => {
                if let Some(previous) = saved_text {
                    let _ = clipboard.write_text(&previous);
                } else if let Some(image) = saved_image {
                    let _ = clipboard.write_image(&image);
                } else {
                    let _ = clipboard.clear();
                }
            }
        }
    } else if settings.clipboard_handling == ClipboardHandling::CopyToClipboard {
        let _ = clipboard.write_text(&text);
    }

    GuardedPasteOutcome::Pasted
}

pub fn paste(text: String, app_handle: AppHandle) -> Result<(), String> {
    let settings = get_settings(&app_handle);
    let paste_method = settings.paste_method;
    let paste_delay_ms = settings.paste_delay_ms;
    let paste_delay_after_ms = settings.paste_delay_after_ms;

    // Append trailing space if setting is enabled
    let text = if settings.append_trailing_space {
        format!("{} ", text)
    } else {
        text
    };

    info!(
        "Using paste method: {:?}, delay before: {}ms, delay after: {}ms",
        paste_method, paste_delay_ms, paste_delay_after_ms
    );

    // Get the managed Enigo instance
    let enigo_state = app_handle
        .try_state::<EnigoState>()
        .ok_or("Enigo state not initialized")?;
    let mut enigo = enigo_state
        .0
        .lock()
        .map_err(|e| format!("Failed to lock Enigo: {}", e))?;

    // Streaming/segment callers reach paste() directly (segmenter.rs), so the
    // Accessibility probe must also live here: without it macOS swallows the
    // keystroke silently, this function reports Ok, and the clipboard restore
    // wipes the text. Fail loudly instead. ExternalScript needs no permission.
    #[cfg(target_os = "macos")]
    if !matches!(
        paste_method,
        PasteMethod::None | PasteMethod::ExternalScript
    ) && !macos_accessibility_trusted()
    {
        return Err(
            "macOS Accessibility permission missing; synthetic keystrokes would be dropped"
                .to_string(),
        );
    }

    // A batch transcription of a short dictation is ready ~80 ms after the
    // stop press — before the hotkey chord is released. Typing or Ctrl+V
    // into a target while Ctrl/Win are physically held loses the text (see
    // input::wait_for_modifiers_released). Applies to every method that
    // sends keystrokes; None and ExternalScript return before this matters.
    // The guarded Windows path calls the same function (#15).
    wait_before_keystrokes(paste_method);

    // Perform the paste operation
    match paste_method {
        PasteMethod::None => {
            info!("PasteMethod::None selected - skipping paste action");
        }
        PasteMethod::Direct => {
            paste_direct(
                &mut enigo,
                &text,
                #[cfg(target_os = "linux")]
                settings.typing_tool,
            )?;
        }
        PasteMethod::CtrlV | PasteMethod::CtrlShiftV | PasteMethod::ShiftInsert => {
            paste_via_clipboard(
                &mut enigo,
                &text,
                &app_handle,
                &paste_method,
                paste_delay_ms,
                paste_delay_after_ms,
            )?
        }
        PasteMethod::ExternalScript => {
            let script_path = settings
                .external_script_path
                .as_ref()
                .filter(|p| !p.is_empty())
                .ok_or("External script path is not configured")?;
            paste_via_external_script(&text, script_path)?;
        }
    }

    // Everything below runs AFTER the text was delivered. These steps must
    // not turn into an Err: callers treat Err as "nothing was inserted"
    // (paste_transcript_guarded re-parks the clipboard and tells the user to
    // paste manually — which would duplicate the already-inserted text).
    if should_send_auto_submit(settings.auto_submit, paste_method) {
        std::thread::sleep(Duration::from_millis(50));
        if let Err(e) = send_return_key(&mut enigo, settings.auto_submit_key) {
            warn!("paste: auto-submit keystroke failed after successful paste: {e}");
        }
    }

    // After pasting, optionally copy to clipboard based on settings
    if settings.clipboard_handling == ClipboardHandling::CopyToClipboard {
        if let Err(e) = app_handle.clipboard().write_text(&text) {
            warn!("paste: copy-to-clipboard after successful paste failed: {e}");
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ein Einfügeskript, das seinen Text ausgibt und scheitert, bringt ihn nicht ins Protokoll.
    #[test]
    fn gescheitertes_einfuegeskript_verraet_den_text_nicht() {
        let temp = tempfile::tempdir().unwrap();
        #[cfg(windows)]
        let (name, inhalt) = ("skript.cmd", "@echo %1\r\n@echo %1 1>&2\r\n@exit /b 3\r\n");
        #[cfg(not(windows))]
        let (name, inhalt) = (
            "skript.sh",
            "#!/bin/sh\necho \"$1\"\necho \"$1\" >&2\nexit 3\n",
        );
        let skript = temp.path().join(name);
        std::fs::write(&skript, inhalt).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&skript, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let fehler =
            paste_via_external_script("Merkwort-Zimtstern", skript.to_str().unwrap()).unwrap_err();
        assert!(!fehler.contains("Zimtstern"), "{fehler}");
        assert!(fehler.contains("exit code Some(3)"), "{fehler}");
        assert!(!fehler.contains("stdout: 0 bytes"), "{fehler}");
    }

    #[test]
    fn notice_paste_focus_check_allows_the_same_window() {
        let target = PasteTarget { hwnd: 11, pid: 42 };
        assert_eq!(notice_paste_focus_check(Some(target), Some(11)), Ok(()));
    }

    #[test]
    fn notice_paste_focus_check_rejects_a_changed_or_missing_window() {
        let target = PasteTarget { hwnd: 11, pid: 42 };
        for foreground in [Some(12), None] {
            assert_eq!(
                notice_paste_focus_check(Some(target), foreground),
                Err(PasteFallback::FocusChanged)
            );
        }
        assert_eq!(
            notice_paste_focus_check(None, None),
            Err(PasteFallback::NoTarget)
        );
    }

    const POLL: Duration = Duration::from_millis(2);

    /// Simulierte Tastatur: Strg/Win sind fuer die ersten `polls_held` Abfragen unten.
    fn keyboard(polls_held: u32) -> (impl FnMut() -> bool, std::rc::Rc<std::cell::Cell<u32>>) {
        let polls = std::rc::Rc::new(std::cell::Cell::new(0u32));
        let seen = std::rc::Rc::clone(&polls);
        (
            move || {
                seen.set(seen.get() + 1);
                seen.get() <= polls_held
            },
            polls,
        )
    }

    /// #15 (Befund aus G2a): der Windows-Zweig von `paste_transcript_guarded` wartete
    /// nicht auf das Loslassen der Tasten wie `paste`; kam der Stopp-Druck zu frueh,
    /// verschluckte das Ziel den Text. Beide Pfade rufen jetzt dieselbe Wartefunktion.
    #[test]
    fn every_key_sending_paste_method_waits_for_the_hotkey_to_be_released() {
        for method in [
            PasteMethod::CtrlV,
            PasteMethod::CtrlShiftV,
            PasteMethod::ShiftInsert,
            PasteMethod::Direct,
        ] {
            let (mut held, polls) = keyboard(3);
            let waited = wait_for_chord_release(method, &mut held, Duration::from_secs(5), POLL);
            assert_eq!(polls.get(), 4, "{method:?}: 3x gehalten, dann frei");
            assert!(waited >= POLL * 3, "{method:?}: {waited:?}");
        }
    }

    #[test]
    fn methods_without_keystrokes_never_wait_even_if_a_key_is_held() {
        for method in [PasteMethod::None, PasteMethod::ExternalScript] {
            let (mut held, polls) = keyboard(u32::MAX);
            let waited = wait_for_chord_release(method, &mut held, Duration::from_secs(5), POLL);
            assert_eq!(
                polls.get(),
                0,
                "{method:?}: die Tastatur wird gar nicht gefragt"
            );
            assert!(
                waited < Duration::from_millis(500),
                "{method:?}: {waited:?}"
            );
        }
    }

    #[test]
    fn a_chord_that_is_never_released_ends_at_the_limit_and_the_paste_goes_on() {
        let mut held = || true;
        let limit = Duration::from_millis(40);
        let waited = wait_for_chord_release(PasteMethod::CtrlV, &mut held, limit, POLL);
        assert!(
            waited >= limit && waited < Duration::from_secs(2),
            "{waited:?}"
        );
    }

    /// Der geschuetzte Pfad wird nur mit einem `AppHandle` und einem Fenster
    /// ausgefuehrt, ist also hier nicht aufrufbar. Dieser Test sichert, dass sein
    /// Windows-Zweig die Wartefunktion tatsaechlich VOR dem Einfuegen ruft (der Fehler
    /// war genau ihr Fehlen) und dass beide Pfade dieselbe Funktion benutzen.
    #[test]
    fn the_guarded_windows_branch_waits_for_the_hotkey_before_it_injects() {
        // Der Checkout kann CRLF haben (Windows): vergleichen mit LF.
        let source = include_str!("clipboard.rs").replace("\r\n", "\n");
        let guarded = source
            .split("pub fn paste_transcript_guarded(")
            .nth(1)
            .and_then(|rest| rest.split("\npub fn paste(").next())
            .expect("paste_transcript_guarded gefunden");
        let windows_branch = guarded
            .split("let settings = get_settings(&app_handle);\n    let paste_method = settings.paste_method;")
            .nth(1)
            .expect("Windows-Zweig gefunden");
        let wait = windows_branch
            .find("wait_before_keystrokes(")
            .expect("der Windows-Zweig wartet auf das Loslassen der Tasten");
        let inject = windows_branch
            .find("// Exactly one attempt, no matter what.")
            .expect("Einfuegestelle gefunden");
        assert!(wait < inject, "die Wartezeit steht VOR dem Einfuegen");
        let legacy = source
            .split("\npub fn paste(")
            .nth(1)
            .and_then(|rest| rest.split("\n#[cfg(test)]").next())
            .expect("paste gefunden");
        assert!(
            legacy.contains("wait_before_keystrokes("),
            "der alte Pfad benutzt dieselbe Funktion"
        );
    }

    #[test]
    fn auto_submit_requires_setting_enabled() {
        assert!(!should_send_auto_submit(false, PasteMethod::CtrlV));
        assert!(!should_send_auto_submit(false, PasteMethod::Direct));
    }

    #[test]
    fn auto_submit_skips_none_paste_method() {
        assert!(!should_send_auto_submit(true, PasteMethod::None));
    }

    #[test]
    fn auto_submit_runs_for_active_paste_methods() {
        assert!(should_send_auto_submit(true, PasteMethod::CtrlV));
        assert!(should_send_auto_submit(true, PasteMethod::Direct));
        assert!(should_send_auto_submit(true, PasteMethod::CtrlShiftV));
        assert!(should_send_auto_submit(true, PasteMethod::ShiftInsert));
    }
}
