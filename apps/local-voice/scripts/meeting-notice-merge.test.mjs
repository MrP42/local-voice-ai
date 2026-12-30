// G2 (#497): Anschlussvertraege nach dem Merge der Aufnahme-Lebenszyklen.
// Ergaenzt die Verhaltenstests in compliance::notice, meetings::notice und
// meeting-notes.spec.ts. Jede Gegenprobe entfernt genau den gesicherten Anschluss.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const app = new URL("../", import.meta.url);
// Windows-Checkouts tragen \r\n; die Gegenproben suchen Quelltext mit \n.
const read = (path) => readFileSync(new URL(path, app), "utf8").replace(/\r\n/g, "\n");
const section = (source, start, end) => {
  const at = source.indexOf(start);
  assert.ok(at >= 0, `Abschnitt fehlt: ${start}`);
  const until = source.indexOf(end, at + start.length);
  assert.ok(until > at, `Abschnittsende fehlt: ${end}`);
  return source.slice(at, until);
};

function contract(name, path, check, before, after = "") {
  test(name, () => {
    const source = read(path);
    check(source);
    assert.ok(source.includes(before), "Gegenprobe muss den Anschluss veraendern");
    assert.throws(() => check(source.replace(before, after)), "Gegenprobe bleibt rot");
  });
}

const recorder = "src-tauri/src/managers/meetings/recorder.rs";
contract("Hinweis ist im Rust-Standard ausgeschaltet", "src-tauri/src/managers/compliance/notice.rs", (source) => {
  const defaults = section(source, "impl Default for MeetingNoticeSettings", "impl MeetingNoticeSettings");
  assert.match(defaults, /enabled: false,/);
}, "            enabled: false,", "            enabled: true,");

contract("Hinweis ist auch im TS-Fallback ausgeschaltet", "src/lib/meetingNotice.ts", (source) => {
  const defaults = section(source, "export const DEFAULT_MEETING_NOTICE", "export const NOTICE_APPS");
  assert.match(defaults, /enabled: false,/);
  assert.match(source, /\.\.\.DEFAULT_MEETING_NOTICE, \.\.\.\(raw \?\? \{\}\)/);
}, "  enabled: false,", "  enabled: true,");

const capsuleNote = "Gespräche: Die laufende Aufnahme erscheint als kompakte Kapsel mit Uhr, Pegel, Pause und Beenden; Warnungen zum Mikrofon stehen direkt darüber";
contract("Hotfix nennt die Aufnahmekapsel", "../../docs/releases/0.31.18.md", (source) => {
  assert.ok(source.includes(capsuleNote));
}, capsuleNote);

// Y5: Der Hinweis lebt einmalig an der Kapsel statt am wechselnden Blatt.
contract("Kapsel bekommt den Hinweis der laufenden statt der gewaehlten Aufnahme", "src/components/settings/meetings/RecorderCard.tsx", (source) => {
  const capsule = section(source, "          <RecordingCapsule>", "          </RecordingCapsule>");
  assert.match(capsule, /recordingIdRef\.current && \(\s*<ParticipantNoticeButton meetingId=\{recordingIdRef\.current\}/);
  assert.doesNotMatch(read("src/components/settings/meetings/MeetingsSettings.tsx"), /<ParticipantNoticeButton/);
}, "<ParticipantNoticeButton meetingId={recordingIdRef.current}", "<ParticipantNoticeButton meetingId={target?.id}");

contract("Kapsel nutzt den festen Dockknoten statt den wechselnden Blattkopf", "src/components/settings/meetings/RecordingCapsule.tsx", (source) => {
  assert.match(source, /useContext\(RecordingCapsuleSlot\)/);
  assert.match(source, /createPortal\(children, slot\)/);
}, "createPortal(children, slot)", "children");

contract("Befehlsmodule fuer Hinweis UND Vorbereitung bleiben erreichbar", "src-tauri/src/commands/mod.rs", (source) => {
  assert.doesNotMatch(source, /^(?:<<<<<<<|=======|>>>>>>>)/m);
  assert.match(source, /^pub mod meeting_notice;/m);
  assert.match(source, /^pub mod meeting_prep;/m);
}, "pub mod meeting_notice;");

contract("Vorbereitung darf beim Zusammenfuehren nicht entfallen", "src-tauri/src/commands/mod.rs", (source) => {
  assert.match(source, /^pub mod meeting_notice;/m);
  assert.match(source, /^pub mod meeting_prep;/m);
}, "pub mod meeting_prep;");

contract("Start ohne Termin reicht das Dialogtoken weiter", recorder, (source) => {
  const body = section(source, "pub fn start_into(", "pub fn start_for_event(");
  assert.match(body, /target_meeting_id,\s*None,\s*notice_token,/);
}, "            notice_token,", "            None,");

contract("Besprechungsstart prueft und uebernimmt den Nachweis am Planungstor", recorder, (source) => {
  const body = section(source, "pub fn start_for_event(", "pub fn start_playback_capture(");
  assert.match(body, /event: Option<[^\n]+,\s*notice_token: Option<&str>/);
  assert.match(body, /let evidence = notice_evidence\([\s\S]*?notice_token,[\s\S]*?\)\?;[\s\S]*?self\.core\.begin_start\(None, target_meeting_id\)/);
  assert.match(body, /let started = start_hinter_tor\([\s\S]*?\n            event,/);
  assert.match(body, /if let Ok\(meeting\) = &started \{\s*super::notice::finish_start\([\s\S]*?notice_token,\s*&evidence,/);
  assert.doesNotMatch(body, /self\.start_guard|begin_start\(\)/);
  const playback = section(source, "pub fn start_playback_capture(", "pub fn cancel_start(");
  assert.match(playback, /CaptureMode::PlaybackOnly/);
  assert.doesNotMatch(playback, /notice_token|notice::finish_start/);
}, "        if let Ok(meeting) = &started {", "        if let Err(meeting) = &started {");

contract("Terminbefehl erhaelt Termin UND Dialogtoken", "src-tauri/src/commands/meetings.rs", (source) => {
  assert.match(source, /recorder\.start_for_event\([\s\S]*?target_meeting_id\.as_deref\(\),\s*plan\.event\.as_ref\(\),\s*notice_token\.as_deref\(\),/);
}, "            plan.event.as_ref(),");

contract("Ablauf erhaelt den Termin ohne fremdes Dialogtoken", "src-tauri/src/managers/workflows/hub.rs", (source) => {
  assert.match(source, /recorder\.start_for_event\(\s*plan\.title\.clone\(\),\s*true,\s*capture_system,\s*None,\s*plan\.event\.as_ref\(\),\s*None,/);
}, "            plan.event.as_ref(),");

contract("Startdialog behaelt Firmenrichtlinie und Teilnehmerhinweis", "src/components/settings/meetings/StartRecordingDialog.tsx", (source) => {
  assert.match(source, /import \{ ParticipantNotice \}/);
  assert.match(source, /useFirmenrichtlinie\(\)\.gesperrt\("kein_systemton"\)/);
  assert.match(source, /disabled=\{busy \|\| noticeBlocks\}/);
  assert.match(source, /<ParticipantNotice\s+meetingId=\{null\}\s+dialogToken=\{dialogToken\}/);
  assert.match(source, /onConfirm\(dialogToken\)/);
}, "  const systemtonGesperrt = useFirmenrichtlinie().gesperrt(\"kein_systemton\");");

contract("Fehlertexte fuer Start UND Loeschen bleiben exportiert", "src/components/settings/meetings/meetingErrors.ts", (source) => {
  assert.match(source, /export const translateStartError[\s\S]*?noticeRequiredElsewhere/);
  assert.match(source, /export const deleteErrorText[\s\S]*?recording_busy[\s\S]*?delete_in_progress/);
}, "export const deleteErrorText", "const deleteErrorText");

contract("Hinweisfenster behaelt Planungsansicht und Startfehlermeldung", "src/meeting-prompt/MeetingPrompt.tsx", (source) => {
  assert.match(source, /import \{ translateStartError \}/);
  assert.match(source, /import \{ StartPanel \}/);
  assert.match(source, /import \{ PlanHinweis \}/);
  assert.match(source, /setError\(translateStartError\(result.error, t\)\)/);
}, "import { StartPanel }", "import { MissingPanel }");

contract("Planungsstart uebergibt das zusaetzliche optionale Token", "src/components/planung/api.ts", (source) => {
  const body = section(source, "  startAusTermin:", "  /** Übergabe an Outlook:");
  assert.match(body, /targetMeetingId,\s*\/\/[^\n]*\n\s*null,/);
}, "        null,\n      ),", "      ),");

contract("Zielpruefung nutzt die Prozessliste ohne sysinfo", "src-tauri/src/commands/meeting_notice.rs", (source) => {
  assert.match(source, /crate::prozessliste::snapshot\(\)/);
  assert.match(source, /\.find\(\|entry\| entry.pid == pid\)/);
  assert.doesNotMatch(source, /use sysinfo|System::new|refresh_processes/);
  assert.match(source, /#\[cfg\(not\(target_os = "windows"\)\)\]\s*fn process_name\(_pid: u32\) -> Option<String> \{\s*None/);
}, "crate::prozessliste::snapshot()", "System::new()");
