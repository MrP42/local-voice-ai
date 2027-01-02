//! Rückfrage ohne Oberfläche, wenn diese nicht antwortet (lva#1375).

/// Zwei Antworten; Standard, Esc, Schließen und Fehler bedeuten `weiter`.
pub struct Frage<'a> {
    pub kopf: &'a str,
    pub text: &'a str,
    pub weiter: &'a str,
    pub tun: &'a str,
    /// Nur außerhalb von Windows, wirkt wie `weiter`.
    #[cfg_attr(windows, allow(dead_code))]
    pub abbrechen: &'a str,
}

fn nicht_gesichert(sprache: &str) -> Frage<'static> {
    if sprache.to_lowercase().starts_with("de") {
        Frage {
            kopf: "Local Voice konnte nicht prüfen, ob alles gesichert ist",
            text: "Das Fenster antwortet nicht. Beendest du jetzt, können ungesicherte Eingaben verloren gehen.",
            weiter: "Weiter warten",
            tun: "Ohne Sichern beenden",
            abbrechen: "Abbrechen",
        }
    } else {
        Frage {
            kopf: "Local Voice could not check whether everything is saved",
            text: "The window is not responding. If you quit now, unsaved input may be lost.",
            weiter: "Keep waiting",
            tun: "Quit without saving",
            abbrechen: "Cancel",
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

/// `true` nur bei „Ohne Sichern beenden“. Wartet auf die Wahl.
pub fn fragen(app: &tauri::AppHandle, sprache: &str) -> bool {
    zeigen(app, &nicht_gesichert(sprache))
}

/// Öffnet den Dialog und wartet auf die Wahl, also nur aus einem eigenen Thread. `true`
/// nur bei `tun`; Esc, Schließen, Sitzungsende und Fehler: `false`.
#[cfg(windows)]
pub fn zeigen(_app: &tauri::AppHandle, frage: &Frage) -> bool {
    windows_dialog::zeigen(frage).unwrap_or_else(|e| {
        log::error!("System dialog failed, changing nothing: {}", e);
        false
    })
}

#[cfg(not(windows))]
pub fn zeigen(app: &tauri::AppHandle, t: &Frage) -> bool {
    use tauri_plugin_dialog::{
        DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
    };
    let tun = t.tun.to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    app.dialog()
        .message(t.text)
        .title(t.kopf)
        .kind(MessageDialogKind::Warning)
        // Schließen, Esc und Fehler melden sich als der Text des letzten Knopfs. Der
        // Verzicht braucht deshalb einen eigenen, und der erste ist Standard.
        .buttons(MessageDialogButtons::YesNoCancelCustom(
            t.weiter.into(),
            t.tun.into(),
            t.abbrechen.into(),
        ))
        .show_with_result(move |ergebnis| {
            let _ = tx.send(matches!(ergebnis, MessageDialogResult::Custom(knopf) if knopf == tun));
        });
    // Kam der Dialog nicht zustande, ist der Sender fort.
    rx.recv().unwrap_or(false)
}

#[cfg(windows)]
mod windows_dialog {
    use std::sync::OnceLock;
    use windows::core::{s, w, HRESULT, HSTRING, PCWSTR};
    use windows::Win32::Foundation::{E_NOINTERFACE, HWND, LPARAM, S_OK, WPARAM};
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
    const TUN: i32 = 1002;

    type TaskDialogIndirect = unsafe extern "system" fn(
        *const TASKDIALOGCONFIG,
        *mut i32,
        *mut i32,
        *mut windows::core::BOOL,
    ) -> HRESULT;

    /// Zur Laufzeit geladen, einmal je Prozess: Testprogramme haben kein Manifest für
    /// comctl32 v6 und starteten mit einem festen Import nicht.
    fn dialog() -> windows::core::Result<TaskDialogIndirect> {
        static DIALOG: OnceLock<Option<TaskDialogIndirect>> = OnceLock::new();
        DIALOG
            // SAFETY: Signatur nach commctrl.h; das Modul bleibt geladen.
            .get_or_init(|| unsafe {
                let modul = LoadLibraryW(w!("comctl32.dll")).ok()?;
                let adresse = GetProcAddress(modul, s!("TaskDialogIndirect"))?;
                let dialog: TaskDialogIndirect = std::mem::transmute(adresse);
                Some(dialog)
            })
            .ok_or_else(|| E_NOINTERFACE.into())
    }

    /// `true` nur bei `tun`.
    pub fn zeigen(frage: &super::Frage) -> windows::core::Result<bool> {
        let kopf = HSTRING::from(frage.kopf);
        let text = HSTRING::from(frage.text);
        let weiter = HSTRING::from(frage.weiter);
        let tun = HSTRING::from(frage.tun);
        let knoepfe = [
            TASKDIALOG_BUTTON {
                nButtonID: WEITER,
                pszButtonText: PCWSTR(weiter.as_ptr()),
            },
            TASKDIALOG_BUTTON {
                nButtonID: TUN,
                pszButtonText: PCWSTR(tun.as_ptr()),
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
        let dialog = dialog()?;
        // SAFETY: alle Texte und Knöpfe leben bis zum Ende des Aufrufs, der erst mit
        // der Entscheidung zurückkehrt.
        unsafe {
            dialog(
                &config,
                &mut gewaehlt,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
            .ok()?;
        }
        Ok(gewaehlt == TUN)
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
