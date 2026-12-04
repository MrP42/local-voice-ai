/// Doppelklickzeit des Systems in Millisekunden (lva#1091).
#[tauri::command]
#[specta::specta]
pub fn system_doppelklickzeit() -> u32 {
    #[cfg(target_os = "windows")]
    {
        // SAFETY: GetDoubleClickTime hat keine Parameter oder Vorbedingungen.
        unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() }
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
            #[link_name = "objc_msgSend"]
            fn double_click_interval(class: *mut c_void, selector: *mut c_void) -> f64;
        }

        // SAFETY: AppKit ist geladen, Namen sind nullterminiert. Die Signatur
        // entspricht +[NSEvent doubleClickInterval] auf arm64 und x86_64.
        unsafe {
            let class = objc_getClass(b"NSEvent\0".as_ptr().cast());
            if class.is_null() {
                return 500;
            }
            let selector = sel_registerName(b"doubleClickInterval\0".as_ptr().cast());
            let ms = double_click_interval(class, selector) * 1000.0;
            if ms.is_finite() && ms > 0.0 {
                return ms.ceil() as u32;
            }
        }
        500
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        500
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn system_doppelklickzeit_ist_in_millisekunden() {
        let ms = super::system_doppelklickzeit();
        #[cfg(target_os = "windows")]
        assert_eq!(ms, unsafe {
            windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime()
        });
        #[cfg(target_os = "macos")]
        assert!(ms > 0);
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        assert_eq!(ms, 500);
    }
}
