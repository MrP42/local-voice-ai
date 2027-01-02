//! Ein gemeinsamer Log-Fänger für Tests (nur `cfg(test)`). `log` erlaubt einen Logger je Prozess;
//! mehrere Tests, die prüfen, dass keine Inhalte im Log stehen, teilen sich deshalb diesen.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

struct Fang;

static NAECHSTE: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static KENNUNG: u64 = NAECHSTE.fetch_add(1, Ordering::Relaxed);
}

/// 0, wenn der Thread gerade endet: dann gibt es seine Kennung nicht mehr.
fn dieser_thread() -> u64 {
    KENNUNG.try_with(|k| *k).unwrap_or(0)
}

static ZEILEN: Mutex<Vec<(u64, String)>> = Mutex::new(Vec::new());

impl log::Log for Fang {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, r: &log::Record) {
        ZEILEN
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((dieser_thread(), format!("{} {}", r.target(), r.args())));
    }
    fn flush(&self) {}
}

static FANG: Fang = Fang;

/// Installiert den Fänger (einmal je Prozess; weitere Aufrufe sind folgenlos) auf Stufe Trace.
pub fn installieren() {
    let _ = log::set_logger(&FANG);
    log::set_max_level(log::LevelFilter::Trace);
}

/// Alle bisher gefangenen Zeilen (aller Tests dieses Prozesses).
pub fn zeilen() -> Vec<String> {
    ZEILEN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|(_, zeile)| zeile.clone())
        .collect()
}

/// Nur die synchron auf dem aufrufenden Thread protokollierten Ereignisse.
pub fn zeilen_dieses_threads() -> Vec<String> {
    let id = dieser_thread();
    ZEILEN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter(|(thread, _)| *thread == id)
        .map(|(_, zeile)| zeile.clone())
        .collect()
}
