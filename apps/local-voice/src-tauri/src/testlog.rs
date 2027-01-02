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

#[test]
fn protokollstellen_ohne_freie_texte() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = [
        "lib.rs",
        "clipboard.rs",
        "local_update.rs",
        "library.rs",
        "library_layout.rs",
        "netz/proxy_auth.rs",
        "commands/library_layout.rs",
        "commands/meetings.rs",
        "commands/pages_package.rs",
        "commands/tts.rs",
        "managers/calendar/service.rs",
        "managers/meeting_detect/mod.rs",
        "managers/integrations/folder/handle.rs",
        "managers/meetings/queue.rs",
        "managers/meetings/import.rs",
        "managers/meetings/retranscribe.rs",
        "managers/meetings/final_pass.rs",
        "managers/meetings/pdf.rs",
        "managers/tts/notes.rs",
        "managers/tts/mod.rs",
        "managers/tts/voices.rs",
        "managers/tts/portable.rs",
        "managers/tts/providers/samples.rs",
        "managers/workflows/agent_actions.rs",
        "managers/workflows/agent_notes.rs",
        "managers/workflows/agent_route.rs",
        "managers/workflows/app_actions.rs",
        "managers/workflows/knowledge.rs",
        "managers/workflows/engine.rs",
        "managers/workflows/hub.rs",
        "managers/workflows/recording.rs",
        "managers/workflows/import_app.rs",
        "managers/workflows/trigger.rs",
        "managers/workflows/trigger/folder.rs",
        "managers/workflows/trigger/youtube_channel.rs",
        "managers/workflows/trigger/calendar.rs",
        "sync/engine.rs",
        "sync/booktalk_relay.rs",
        "sync/ablage.rs",
        "sync/uebernahme.rs",
    ];
    let mut findings = Vec::new();
    for file in files {
        let source = std::fs::read_to_string(src.join(file)).unwrap();
        let mut lines = source.lines().enumerate();
        while let Some((index, line)) = lines.next() {
            let Some((prefix, _)) = line.split_once("!(") else {
                continue;
            };
            if !["warn", "info", "error", "debug", "trace", "log"]
                .iter()
                .any(|name| prefix.ends_with(name))
            {
                continue;
            }
            // Mehrzeilige Aufrufe bis zur schließenden Klammer, wie einzeilig geschrieben.
            let mut call = line.trim().to_string();
            while call.matches('(').count() > call.matches(')').count() {
                let Some((_, next)) = lines.next() else { break };
                call.push(' ');
                call.push_str(next.trim());
            }
            let call = call
                .replace("( ", "(")
                .replace(", )", ")")
                .replace(" )", ")");
            let suspicious = [
                "display()",
                ".path",
                "{path",
                "{id}",
                "{line}",
                "{w}",
                "{e}",
                "{e:",
                "{err",
                "{msg",
                "{message",
                "{clean",
                "{problem",
                "{last_error",
                "{text",
                "{reason",
                "{name",
                "{title",
                "{subject",
                "{meeting_id",
                "{step_id",
                "{trigger_key",
                "{workflow_id",
                ".message",
                ".name",
                ".title",
                ".subject",
                ".channel_id",
                ".voice_id",
                "step.id",
                "meeting.id",
                "job.meeting_id",
                ", e)",
                ", e,",
                ", err)",
                ", error)",
                ", message)",
                ", path)",
                ", name)",
                "e.message",
                "error.message",
                "voice.id",
                "{voice",
                "{channel",
            ];
            if !suspicious.iter().any(|pattern| call.contains(pattern)) {
                continue;
            }
            // Unberührte Fenster- und Modellfehler in lib.rs liegen außerhalb des Hotfixes.
            if file == "lib.rs"
                && [
                    "webview window:",
                    "centre the main window:",
                    "activation policy",
                    "model via tray:",
                ]
                .iter()
                .any(|s| call.contains(s))
            {
                continue;
            }
            // Nur feste Klassen aus segment_wav und KeepReason.
            if file == "managers/meetings/final_pass.rs"
                && (call.contains("could not read a track: {e}") || call.contains("({reason:?})"))
            {
                continue;
            }
            findings.push(format!("{file}:{}", index + 1));
        }
    }
    assert!(
        findings.is_empty(),
        "Protokoll prüfen: {}",
        findings.join(", ")
    );
}
