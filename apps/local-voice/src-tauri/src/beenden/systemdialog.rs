//! Rückfrage ohne Oberfläche, wenn diese nicht antwortet (lva#1375).

struct Texte {
    kopf: &'static str,
    text: &'static str,
    weiter: &'static str,
    ohne_sichern: &'static str,
}

fn texte(sprache: &str) -> Texte {
    if sprache.to_lowercase().starts_with("de") {
        Texte {
            kopf: "Local Voice konnte nicht prüfen, ob alles gesichert ist",
            text: "Das Fenster antwortet nicht. Beendest du jetzt, können ungesicherte Eingaben verloren gehen.",
            weiter: "Weiter warten",
            ohne_sichern: "Ohne Sichern beenden",
        }
    } else {
        Texte {
            kopf: "Local Voice could not check whether everything is saved",
            text: "The window is not responding. If you quit now, unsaved input may be lost.",
            weiter: "Keep waiting",
            ohne_sichern: "Quit without saving",
        }
    }
}

/// Windows meldet ab oder fährt herunter.
#[cfg(windows)]
pub fn sitzung_endet() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN};
    // SAFETY: ohne Zeiger, jederzeit aufrufbar.
    unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) != 0 }
}

#[cfg(not(windows))]
pub fn sitzung_endet() -> bool {
    false
}

/// Öffnet den Dialog und kehrt sofort zurück. `fertig(true)` nur bei „Ohne
/// Sichern beenden“; Esc, Schließen, Sitzungsende und Fehler ergeben `false`.
#[cfg(windows)]
pub fn fragen(_app: &tauri::AppHandle, sprache: &str, fertig: impl FnOnce(bool) + Send + 'static) {
    let texte = texte(sprache);
    // Eigener Thread mit eigener Nachrichtenschleife: der Hauptthread bleibt frei.
    std::thread::spawn(move || {
        let ohne_sichern = windows_dialog::zeigen(&texte).unwrap_or_else(|e| {
            log::error!("Quit dialog failed, staying open: {}", e);
            false
        });
        fertig(ohne_sichern);
    });
}

#[cfg(not(windows))]
pub fn fragen(app: &tauri::AppHandle, sprache: &str, fertig: impl FnOnce(bool) + Send + 'static) {
    use tauri_plugin_dialog::{
        DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
    };
    let t = texte(sprache);
    app.dialog()
        .message(t.text)
        .title(t.kopf)
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            t.weiter.into(),
            t.ohne_sichern.into(),
        ))
        .show_with_result(move |ergebnis| {
            fertig(
                matches!(ergebnis, MessageDialogResult::Custom(knopf) if knopf == t.ohne_sichern),
            );
        });
}

#[cfg(windows)]
mod windows_dialog {
    use windows::core::{s, w, Error, HRESULT, HSTRING, PCWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, S_OK, WPARAM};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::Win32::UI::Controls::{
        TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TASKDIALOG_BUTTON, TASKDIALOG_NOTIFICATIONS,
        TDF_ALLOW_DIALOG_CANCELLATION, TDF_CALLBACK_TIMER, TDM_CLICK_BUTTON, TDN_CREATED,
        TDN_TIMER, TD_WARNING_ICON,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        PostMessageW, SetForegroundWindow, SetWindowPos, HWND_TOPMOST, IDCANCEL, SWP_NOMOVE,
        SWP_NOSIZE,
    };

    const WEITER: i32 = 1001;
    const OHNE_SICHERN: i32 = 1002;

    type TaskDialogIndirect = unsafe extern "system" fn(
        *const TASKDIALOGCONFIG,
        *mut i32,
        *mut i32,
        *mut windows::core::BOOL,
    ) -> HRESULT;

    /// `true` nur bei „Ohne Sichern beenden“.
    pub fn zeigen(texte: &super::Texte) -> windows::core::Result<bool> {
        let kopf = HSTRING::from(texte.kopf);
        let text = HSTRING::from(texte.text);
        let weiter = HSTRING::from(texte.weiter);
        let ohne_sichern = HSTRING::from(texte.ohne_sichern);
        let knoepfe = [
            TASKDIALOG_BUTTON {
                nButtonID: WEITER,
                pszButtonText: PCWSTR(weiter.as_ptr()),
            },
            TASKDIALOG_BUTTON {
                nButtonID: OHNE_SICHERN,
                pszButtonText: PCWSTR(ohne_sichern.as_ptr()),
            },
        ];
        let config = TASKDIALOGCONFIG {
            cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
            dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_CALLBACK_TIMER,
            pszWindowTitle: w!("Local Voice AI"),
            Anonymous1: TASKDIALOGCONFIG_0 {
                pszMainIcon: TD_WARNING_ICON,
            },
            pszMainInstruction: PCWSTR(kopf.as_ptr()),
            pszContent: PCWSTR(text.as_ptr()),
            cButtons: knoepfe.len() as u32,
            pButtons: knoepfe.as_ptr(),
            nDefaultButton: WEITER,
            pfCallback: Some(rueckruf),
            ..Default::default()
        };
        let mut gewaehlt = 0;
        // Zur Laufzeit geladen: Testprogramme haben kein Manifest für comctl32 v6
        // und starteten mit einem festen Import nicht.
        // SAFETY: Signatur nach commctrl.h; alle Texte und Knöpfe leben bis zum
        // Ende des Aufrufs, der erst mit der Entscheidung zurückkehrt.
        unsafe {
            let modul = LoadLibraryW(w!("comctl32.dll"))?;
            let adresse =
                GetProcAddress(modul, s!("TaskDialogIndirect")).ok_or_else(Error::from_win32)?;
            let dialog: TaskDialogIndirect = std::mem::transmute(adresse);
            dialog(
                &config,
                &mut gewaehlt,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
            .ok()?;
        }
        Ok(gewaehlt == OHNE_SICHERN)
    }

    /// Holt den Dialog nach vorn (das Hauptfenster kann verborgen sein) und
    /// schließt ihn, sobald Windows abmeldet oder herunterfährt.
    unsafe extern "system" fn rueckruf(
        hwnd: HWND,
        meldung: TASKDIALOG_NOTIFICATIONS,
        _wparam: WPARAM,
        _lparam: LPARAM,
        _daten: isize,
    ) -> HRESULT {
        if meldung == TDN_CREATED {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE,
            );
            let _ = SetForegroundWindow(hwnd);
        } else if meldung == TDN_TIMER && super::sitzung_endet() {
            let _ = PostMessageW(
                Some(hwnd),
                TDM_CLICK_BUTTON.0 as u32,
                WPARAM(IDCANCEL.0 as usize),
                LPARAM(0),
            );
        }
        S_OK
    }
}
