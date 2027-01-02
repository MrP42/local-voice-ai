//! Abmelden und Herunterfahren (lva#1356): Windows beendet den Prozess danach, ohne dass `RunEvent::Exit` kommt.
//!
//! Erst `WM_ENDSESSION` mit `TRUE` ist das bestätigte Ende. Die Frage davor (`WM_QUERYENDSESSION`) und ein
//! abgebrochenes Herunterfahren (`FALSE`) lösen nichts aus.
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::WM_ENDSESSION;

const KENNUNG: usize = 0x1356;

/// Ruft `tun` beim bestätigten Ende der Sitzung auf. Aus dem Faden des Fensters aufrufen.
pub fn beobachten(fenster: HWND, tun: fn()) -> bool {
    // SAFETY: `melden` hat die verlangte Signatur, `tun` ist ein Funktionszeiger und lebt so lange wie der Prozess.
    unsafe { SetWindowSubclass(fenster, Some(melden), KENNUNG, tun as usize).as_bool() }
}

unsafe extern "system" fn melden(
    fenster: HWND,
    meldung: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _kennung: usize,
    tun: usize,
) -> LRESULT {
    if meldung == WM_ENDSESSION && wparam.0 != 0 {
        // SAFETY: Den Wert hat `beobachten` aus einem `fn()` gemacht.
        let tun: fn() = std::mem::transmute(tun);
        tun();
    }
    DefSubclassProc(fenster, meldung, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, SendMessageW, WINDOW_EX_STYLE, WINDOW_STYLE,
        WM_QUERYENDSESSION,
    };

    #[test]
    fn nur_das_bestaetigte_ende_der_sitzung_zaehlt() {
        static GERUFEN: AtomicUsize = AtomicUsize::new(0);
        let gerufen = || GERUFEN.load(Ordering::SeqCst);
        // SAFETY: eigenes, unsichtbares Fenster dieses Fadens.
        unsafe {
            let fenster = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("lva-test"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            assert!(beobachten(fenster, || {
                GERUFEN.fetch_add(1, Ordering::SeqCst);
            }));
            SendMessageW(fenster, WM_QUERYENDSESSION, None, None);
            SendMessageW(fenster, WM_ENDSESSION, Some(WPARAM(0)), None);
            assert_eq!(gerufen(), 0);
            SendMessageW(fenster, WM_ENDSESSION, Some(WPARAM(1)), None);
            assert_eq!(gerufen(), 1);
            DestroyWindow(fenster).unwrap();
        }
    }
}
