import type { TFunction } from "i18next";
import { SLIDE_ERROR_KEYS } from "@/lib/meetingSlides";

/**
 * Nur eigene Eintraege einer Nachschlagetabelle: ein Objektliteral erbt den Prototyp, `constructor`
 * oder `toString` waeren sonst "bekannte" Codes und lieferten eine Funktion statt eines Schluessels
 * (Codex-Review zu lva#706).
 */
const ownKey = (table: Record<string, string>, code: string) =>
  Object.hasOwn(table, code) ? table[code] : undefined;

/**
 * Backend error/status codes for meeting recording and import, mapped to
 * their i18n keys. The recorder's `delta_store_failed` command error comes
 * back as `"delta_store_failed: <details>"` (the store's own error message
 * is appended after a colon), while the same code arrives verbatim as an
 * event payload — so the code is normalized by taking everything before the
 * first colon before looking it up.
 *
 * Convention (#15): every error a command returns is `"<code>"` or
 * `"<code>: <detail>"` with a snake_case ASCII code. The code is the only part
 * the user ever sees (translated here); the detail is the cause for the log and
 * a bug report. Backend prose in any language (German strings of the minutes
 * run, English strings of the store) is therefore not part of the contract:
 * database and storage failures are `store_failed`, a store that did not open
 * at start-up is `meetings_unavailable`. Unknown codes still fall back to the
 * raw text, so nothing is hidden that a user might need to report.
 */
const ERROR_KEY_MAP: Record<string, string> = {
  audiobook_model_not_installed: "audiobook.errors.audiobook_model_not_installed",
  audiobook_no_installed_model: "audiobook.errors.audiobook_no_installed_model",
  audiobook_run_missing: "audiobook.errors.audiobook_run_missing",
  audiobook_language_invalid: "audiobook.errors.audiobook_language_invalid",
  consent_required: "meetings.errors.consentRequired",
  // G2 (#497)
  notice_required: "meetings.errors.noticeRequired",
  dictation_active: "meetings.errors.dictationActive",
  delta_store_failed: "meetings.errors.deltaStoreFailed",
  chunk_transcription_failed: "meetings.errors.chunkTranscriptionFailed",
  loopback_start_timeout: "meetings.errors.loopbackStartTimeout",
  loopback_start_failed: "meetings.errors.loopbackStartFailed",
  loopback_died: "meetings.errors.loopbackDied",
  // lva#665 B: Standard-Besprechungsmodell fehlt, die Mitschrift nutzt den Rueckfall
  meeting_model_fallback: "meetings.errors.meetingModelFallback",
  // #537: Mitschnitt des Systemtons (YouTube); anders als in der Besprechung gibt
  // es kein Mikrofon, auf das die Aufnahme zurueckfaellt.
  playback_capture_failed: "meetings.errors.playbackCaptureFailed",
  playback_capture_timeout: "meetings.errors.playbackCaptureTimeout",
  playback_capture_died: "meetings.errors.playbackCaptureDied",
  // lva#538: Abbruch des Starts, Schreibfehler der WAV (Live-Aufnahmen auch)
  start_cancelled: "meetings.errors.startCancelled",
  start_busy: "meetings.errors.startBusy",
  // lva#538: Loeschen waehrend einer Aufnahme (nichts wurde geloescht) und fehlende Vorgangs-Id
  recording_busy: "meetings.errors.recordingBusy",
  delete_in_progress: "meetings.errors.deleteInProgress",
  invalid_operation: "meetings.errors.invalidOperation",
  audio_write_failed: "meetings.errors.audioWriteFailed",
  audio_paths_failed: "meetings.errors.storeFailed",
  mic_stream_error: "meetings.errors.micStreamError",
  import_failed: "meetings.errors.importFailed",
  already_recording: "meetings.errors.alreadyRecording",
  not_recording: "meetings.errors.notRecording",
  meeting_not_found: "meetings.errors.notFound",
  no_audio: "meetings.errors.noAudio",
  audio_missing: "meetings.errors.audioMissing",
  retranscribe_failed: "meetings.errors.retranscribeFailed",
  // M2-P2d
  final_pass_skipped: "meetings.errors.finalPassSkipped",
  // P8a
  final_pass_stopped: "meetings.errors.finalPassStopped",
  meeting_busy: "meetings.errors.meetingBusy",
  job_busy: "meetings.progress.errors.busy",
  no_job: "meetings.progress.errors.noJob",
  not_pausable: "meetings.progress.errors.notPausable",
  job_stopping: "meetings.progress.errors.stopping",
  not_cancelled: "meetings.progress.errors.notCancelled",
  transcription_failed: "meetings.errors.chunkTranscriptionFailed",
  // U7
  import_source_missing: "meetings.errors.importSourceMissing",
  import_path_invalid: "meetings.errors.importPathInvalid",
  import_panicked: "meetings.errors.importFailed",
  not_in_queue: "meetings.queue.errors.notInQueue",
  not_queued: "meetings.queue.errors.notQueued",
  // G1 (#70)
  target_not_empty: "meetings.errors.targetNotEmpty",
  // #15
  meetings_unavailable: "meetings.errors.meetingsUnavailable",
  store_failed: "meetings.errors.storeFailed",
  subtitle_unreadable: "meetings.errors.subtitleUnreadable",
  subtitle_invalid: "meetings.errors.subtitleInvalid",
  // B2: Bitte eines Ablaufs um die Einwilligung zur Aufnahme
  consent_not_pending: "meetings.errors.consentNotPending",
  consent_invalid: "meetings.errors.consentInvalid",
  // Mehrere Audiodateien je Besprechung (parts.rs)
  parts_too_few: "meetings.parts.errors.tooFew",
  parts_too_many: "meetings.parts.errors.tooMany",
  parts_not_ready: "meetings.parts.errors.notReady",
  parts_no_audio: "meetings.parts.errors.noAudio",
  parts_audio_missing: "meetings.parts.errors.audioMissing",
  parts_mixed_sources: "meetings.parts.errors.mixedSources",
  parts_has_variants: "meetings.parts.errors.hasVariants",
  parts_changed: "meetings.parts.errors.changed",
  parts_busy: "meetings.parts.errors.busy",
  parts_failed: "meetings.parts.errors.failed",
  parts_subtitle: "meetings.parts.errors.subtitle",
  parts_target_invalid: "meetings.parts.errors.targetInvalid",
  // lva#522: Bereich transkribieren und Aufnahme zuschneiden
  invalid_range: "meetings.errors.invalidRange",
  nothing_to_trim: "meetings.errors.nothingToTrim",
  trim_changed: "meetings.errors.trimChanged",
  trim_failed: "meetings.errors.trimFailed",
  metadata_unreadable: "meetings.errors.metadataUnreadable",
  rerun_pending: "meetings.errors.rerunPending",
  partial_rerun_range_damaged: "meetings.errors.rerunRangeDamaged",
  wav_unreadable: "meetings.errors.wavUnreadable",
  wav_write_failed: "meetings.errors.wavWriteFailed",
  // lva#552: Einwilligungs-Tor, wenn nur der Grund ohne `nur_notizen:` ankommt
  tor_nicht_pruefbar: "meetings.errors.gateUnverifiable",
  // D4: Folienerkennung (recording_active, meeting_not_finished, slides_*)
  ...SLIDE_ERROR_KEYS,
};

/**
 * Einwilligungs-Tor der Besprechungsplanung (lva#534, lva#544, lva#552): Gehoert eine Besprechung zu
 * einer Planung, in der nicht alle Anwesenden der Transkription zugestimmt haben, antworten Befehle
 * mit `"nur_notizen: <grund>"`; Ereignisse tragen den Code ohne Grund (`"nur_notizen"`). Der Grund
 * steht hinter dem ersten Doppelpunkt (nie ein Name): `nicht_geplant`, `abgelehnt`, `offen`, oder
 * `aufnahme_beendet` (eine laufende Aufnahme wurde angehalten, lva#1217) oder
 * `tor_nicht_pruefbar`, wenn sich die Einwilligungen nicht lesen oder die Zuordnung sich nicht
 * schreiben liess (das Tor sperrt dann, nichts startet). Jeder andere Grund (etwa
 * `ohne_modellarbeit`, ein Fehler des Programms) bekommt den allgemeinen Text.
 */
const NOTES_ONLY_REASON_KEYS: Record<string, string> = {
  nicht_geplant: "meetings.errors.notesOnlyNotPlanned",
  abgelehnt: "meetings.errors.notesOnlyRefused",
  offen: "meetings.errors.notesOnlyOpen",
  tor_nicht_pruefbar: "meetings.errors.gateUnverifiable",
  // lva#1217: Das Tor hat eine laufende Aufnahme beendet (Ton angehalten).
  aufnahme_beendet: "meetings.errors.notesOnlyRecordingStopped",
};

/** Der Grund hinter `nur_notizen:` (leer, wenn keiner dasteht). */
const notesOnlyReason = (code: string): string => {
  const colon = code.indexOf(":");
  return colon < 0
    ? ""
    : code
        .slice(colon + 1)
        .split(":")[0]
        .trim();
};

/** U7: Fehlercodes beim Bearbeiten der Metadaten als i18n-Schluessel. */
const METADATA_ERROR_KEYS: Record<string, string> = {
  meeting_not_found: "meetings.metadata.errors.meetingNotFound",
  title_empty: "meetings.metadata.errors.titleEmpty",
  title_too_long: "meetings.metadata.errors.titleTooLong",
  description_too_long: "meetings.metadata.errors.descriptionTooLong",
  date_invalid: "meetings.metadata.errors.dateInvalid",
  person_not_found: "meetings.metadata.errors.personNotFound",
  folder_not_found: "meetings.metadata.errors.folderNotFound",
};

/** i18n-Schluessel eines Fehlers beim Bearbeiten der Metadaten (sonst ein allgemeiner). */
export const metadataErrorKey = (code: string): string =>
  ownKey(METADATA_ERROR_KEYS, code.split(":")[0].trim()) ??
  "meetings.metadata.errors.unknown";

/**
 * Translates a raw backend error/status code into a user-facing message.
 * Unknown codes (arbitrary I/O or DB error strings that aren't part of the
 * fixed vocabulary above) fall back to the raw string rather than hiding
 * information the user might need to report a bug.
 */
export const translateMeetingError = (code: string, t: TFunction): string => {
  const loss = /^delta_store_lost:(\d+):(\d+)$/.exec(code);
  if (loss) {
    const time = (ms: string) => {
      const seconds = Math.floor(Number(ms) / 1000);
      return `${Math.floor(seconds / 60).toString().padStart(2, "0")}:${(seconds % 60).toString().padStart(2, "0")}`;
    };
    return t("meetings.errors.deltaStoreLost", {
      start: time(loss[1]),
      end: time(loss[2]),
    });
  }
  const normalized = code.split(":")[0].trim();
  if (normalized === "nur_notizen") {
    return t(
      ownKey(NOTES_ONLY_REASON_KEYS, notesOnlyReason(code)) ??
        "meetings.errors.notesOnly",
    );
  }
  const key = ownKey(ERROR_KEY_MAP, normalized);
  return key ? t(key) : code;
};

/**
 * Fehler eines Starts ohne Startdialog (Hinweisfenster, Ablauf, Agent): Dort gibt
 * es keine Stelle für den Hinweis an Teilnehmende. Fehlt er bei Pflicht, führt die
 * Meldung zur Seite "Aufnahmen" (G2, #497); alles andere übersetzt wie sonst.
 */
export const translateStartError = (code: string, t: TFunction): string =>
  code.split(":")[0].trim() === "notice_required"
    ? t("meetings.errors.noticeRequiredElsewhere")
    : translateMeetingError(code, t);

/**
 * Text zu einem gescheiterten Loeschen (lva#538): Die beiden Codes, bei denen NICHTS geloescht
 * wurde und ein neuer Versuch sinnvoll ist (die Aufnahme wird noch beendet, es laeuft schon ein
 * Loeschen), bekommen ihre eigene Meldung; alles andere bleibt der allgemeine Text.
 */
export const deleteErrorText = (raw: string, t: TFunction): string => {
  const code = raw.split(":")[0].trim();
  return code === "recording_busy" || code === "delete_in_progress"
    ? translateMeetingError(raw, t)
    : t("meetings.errors.deleteFailed");
};
