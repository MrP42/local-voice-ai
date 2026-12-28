import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { commands, type LibraryBook } from "@/bindings";
import { getPageStateStore } from "@/lib/reader/pageStore";
import { CHANGED_EVENT, HYDRATED_EVENT } from "@/lib/library/progress";
import {
  assetUrl,
  pendingJobs,
  textWithSync,
  tracksOf,
  transcriptParagraphs,
  type TranscriptSegment,
} from "@/lib/library/books";
import { toast } from "sonner";
import { listen } from "@tauri-apps/api/event";
import i18n from "@/i18n";
import { probeDuration } from "@/lib/library/probe";
import { editionsOf } from "@/lib/library/editions";
import {
  resumeTranscriptionResult,
  transcribeTracks,
  type ResumeResult,
} from "@/lib/library/importFile";
import { useMeetingProgress } from "@/hooks/useMeetingJobs";
import type { ProgressMap } from "@/lib/meetingJobs";
import {
  aggregateStatus,
  isSectioned,
  jobKey,
  jobsOfTrack,
  mergeSections,
  RESTART_STATUSES,
} from "@/lib/library/sections";

/** Nach so vielen Fehlversuchen gilt die Übernahme als fehlgeschlagen. */
const MAX_FAILURES = 3;
/** Fehler der Übernahme, nachdem der Kern womöglich schon gespeichert hat. */
const ADOPTION_UNCLEAR = "adoption_unclear";

/** Zwischenzeitlich geändertes Buch: die Übernahme wird still verworfen. */
class Superseded extends Error {}

async function freshBook(id: string): Promise<LibraryBook | null> {
  const result = await commands.libraryList();
  if (result.status !== "ok") return null;
  return (result.data ?? []).find((b) => b.id === id) ?? null;
}

const AUDIO_EXT = /\.(mp3|m4a|m4b|aac|wav|flac|ogg|opus|wma)$/i;
const POLL_MS = 5000;

export interface TranscriptJob {
  bookId: string;
  status: string;
  controlState?: string;
  /** 0…1, wenn bekannt. */
  progress: number | null;
  /** Aufträge (Teile oder Abschnitte) mit fertigem Transkript und Aufträge insgesamt. */
  done: number;
  total: number;
  /** Davon gerade in Arbeit (gleichzeitig) und fehlgeschlagen oder verschwunden. */
  running: number;
  failed: number;
  /** Aufträge ohne fertiges Transkript (für den anteiligen Fortschritt). */
  open: string[];
}

const READY = new Set(["ready", "done"]);

/**
 * Anteil der fertigen Transkription eines Buchs (0…1): fertige Aufträge zählen
 * ganz, laufende mit ihrem Stand aus `MeetingEvent::Progress` (Millisekunden
 * Audio), wartende gar nicht. Ohne Aufträge `null`.
 */
export function transcriptFraction(
  job: Pick<TranscriptJob, "done" | "total" | "open">,
  live: ProgressMap,
): number | null {
  if (!(job.total > 0)) return null;
  let partial = 0;
  // Nur offene Aufträge: fertige zählen schon in `done`.
  for (const id of job.open) {
    const p = live[id];
    if (!p || p.phase === "prepare") continue;
    if (p.phase !== "transcription") partial += 1;
    else if (p.total > 0) partial += Math.min(1, p.done / p.total);
  }
  return Math.min(1, (job.done + partial) / job.total);
}

export { aggregateStatus };

/**
 * Bücher, Fortschritt und laufende Transkriptionen der Bibliothek.
 *
 * Ist ein Hörbuch fertig transkribiert, wird der Text als Vorlesen-Seite
 * angelegt und als Textfassung an das Buch gehängt; die Hilfs-Besprechung der
 * Import-Warteschlange wird danach entfernt, damit das Hörbuch nicht unter
 * „Aufnahmen“ auftaucht.
 */
export function useLibrary() {
  const [books, setBooks] = useState<LibraryBook[] | null>(null);
  const [pageAudio, setPageAudio] = useState<Record<string, boolean>>({});
  const [jobs, setJobs] = useState<Record<string, TranscriptJob>>({});
  const [tick, setTick] = useState(0);
  /** Jobs in Übernahme oder übernommen: nie zweimal verarbeiten. */
  const finishing = useRef(new Set<string>());
  /** Übernahmen, die gerade laufen (dürfen beim Wiederholen nicht freigegeben werden). */
  const inFlight = useRef(new Set<string>());
  /** Freigabe-Timer gescheiterter Übernahmen; „Erneut versuchen“ entwertet sie. */
  const releaseTimers = useRef(new Map<string, number>());

  /** Laufnummer: ein veraltetes Ergebnis überschreibt kein neueres. */
  const loadSeq = useRef(0);

  const reload = useCallback(async () => {
    const seq = ++loadSeq.current;
    const result = await commands.libraryList();
    if (seq !== loadSeq.current) return;
    if (result.status !== "ok") {
      setBooks([]);
      return;
    }
    // Robust gegen leere Antworten (z. B. Testmocks ohne Bibliothek).
    const list = result.data ?? [];
    setBooks(list);
    // Vertonte Dateien im Seitenordner = Audiofassung einer Textfassung.
    // Auch die Seiten der übrigen Sprachfassungen (lva#344).
    const pageIds = [
      ...new Set(
        list.flatMap((b) =>
          editionsOf(b).flatMap((e) => (e.text ? [e.text.page_id] : [])),
        ),
      ),
    ];
    const entries = await Promise.all(
      pageIds.map(async (pageId) => {
        const files = await commands.pageFiles(pageId);
        return [
          pageId,
          files.status === "ok" &&
            (files.data ?? []).some((f) => AUDIO_EXT.test(f.name)),
        ] as const;
      }),
    );
    if (seq !== loadSeq.current) return;
    setPageAudio(Object.fromEntries(entries));
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  // Geräte-Sync (lva#210): Bücher von anderen Geräten erscheinen sofort.
  useEffect(() => {
    const unlisten = listen("sync-changed", () => void reload());
    return () => {
      void unlisten.then((fn) => fn()).catch(() => {});
    };
  }, [reload]);

  // Fortschritt geändert (Reader, Hörleiste, Abgleich beim Start): neu rechnen.
  useEffect(() => {
    const bump = () => setTick((n) => n + 1);
    window.addEventListener(CHANGED_EVENT, bump);
    window.addEventListener(HYDRATED_EVENT, bump);
    return () => {
      window.removeEventListener(CHANGED_EVENT, bump);
      window.removeEventListener(HYDRATED_EVENT, bump);
    };
  }, []);

  /**
   * Buch ändern: `update` bekommt den frisch gelesenen Stand, damit ein alter
   * Schnappschuss der Oberfläche keine inzwischen übernommene Textfassung,
   * kein Cover und keinen Job überschreibt.
   */
  const save = useCallback(
    async (
      id: string,
      update: (fresh: LibraryBook) => LibraryBook,
    ): Promise<LibraryBook | null> => {
      const fresh = await freshBook(id);
      if (!fresh) throw new Error("Buch nicht gefunden.");
      const result = await commands.librarySave(update(fresh));
      if (result.status !== "ok") throw new Error(result.error);
      await reload();
      return result.data;
    },
    [reload],
  );

  /** Fehlversuche je Buch; nach {@link MAX_FAILURES} wird nicht mehr versucht. */
  const failures = useRef(new Map<string, number>());
  const [gaveUp, setGaveUp] = useState<ReadonlySet<string>>(new Set());
  const gaveUpRef = useRef(gaveUp);
  gaveUpRef.current = gaveUp;
  /** Fehlende Teil-Aufträge wurden für dieses Buch schon einmal nachgestartet. */
  const restarted = useRef(new Set<string>());

  const giveUp = useCallback((bookId: string, message: string) => {
    gaveUpRef.current = new Set(gaveUpRef.current).add(bookId);
    setGaveUp((prev) => new Set(prev).add(bookId));
    toast.error(message);
  }, []);

  const finishTranscript = useCallback(
    async (bookId: string, durations: Map<string, number | null>) => {
      if (gaveUpRef.current.has(bookId)) return;
      const start = await freshBook(bookId);
      if (!start?.audio) return;
      const startTracks = tracksOf(start.audio);
      const withJob = startTracks.filter((t) => jobsOfTrack(t).length);
      if (!withJob.length) return;
      // Anhängen an ein Transkript: der Text wächst, sonst entsteht er neu.
      const appendTo = start.text?.origin === "transcript"
        ? start.text.page_id
        : start.audio.transcript_page_id;
      if (appendTo && start.text?.origin === "document" && appendTo === start.text.page_id) return;
      // Fehlt einem Teil der Auftrag (z. B. Abbruch beim Starten), nachstarten
      // statt ewig zu warten; ein zweites Mal meldet es sich als Fehler.
      if (!appendTo && withJob.length < startTracks.length) {
        if (restarted.current.has(bookId)) {
          giveUp(bookId, i18n.t("library.job.missingParts"));
          return;
        }
        restarted.current.add(bookId);
        await transcribeTracks(bookId, (m) => toast.error(m));
        await reload();
        return;
      }
      const jobs = pendingJobs(start);
      const guard = `${bookId}:${jobs.join(",")}`;
      if (finishing.current.has(guard)) return;
      finishing.current.add(guard);
      inFlight.current.add(guard);
      let done = false;
      let created: string | null = null;
      let restore: { pageId: string; text: unknown; written: string } | null = null;
      let claimToken: string | null = null;
      let finishCalled = false;
      try {
        // Generationen VOR dem Lesen des Texts; der dauerhafte Backend-Claim
        // prueft sie vor der ersten Seitenaenderung gegen Pause und Abbruch.
        const control = await commands.libraryTranscriptionStatus(bookId);
        if (control?.status !== "ok" || control.data?.state !== "running" || !Array.isArray(control.data.generations))
          throw new Superseded();
        if (control.data.generations.map(([id]) => id).sort().join(",") !== [...jobs].sort().join(","))
          throw new Superseded();
        const book = start;
        const tracks = startTracks;
        const evaluated = withJob.flatMap((t) =>
          jobsOfTrack(t).map((p) => ({ file: t.file, job: p.job })),
        );
        /** Datei → ausgewertete Aufträge; ändert sich einer, wird verworfen. */
        const evaluatedKeys = new Map(withJob.map((t) => [t.file, jobKey(t)] as const));
        const isEvaluated = (t: (typeof tracks)[number]) =>
          evaluatedKeys.get(t.file) === jobKey(t);
        const first = tracks.findIndex((t) => jobsOfTrack(t).length);
        const paths = book.audio_paths ?? [];
        // Dauer je Teil: gespeichert, aus der Datei, aus dem Auftrag; das Ende
        // des letzten Segments ist nur der letzte Rückfall und wird nicht gesichert.
        const lengths: number[] = [];
        const storable: (number | null)[] = [];
        for (let i = 0; i < tracks.length; i++) {
          const track = tracks[i];
          let ms: number | null = track.duration_ms ?? null;
          if (!(ms && ms > 0)) {
            const url = assetUrl(paths[i]);
            ms = url ? await probeDuration(url) : null;
          }
          if (!(ms && ms > 0) && !isSectioned(track) && track.transcript_job)
            ms = durations.get(track.transcript_job) ?? null;
          storable.push(ms && ms > 0 ? ms : null);
          lengths.push(ms && ms > 0 ? ms : 0);
        }
        // Segmente der neuen Teile, jeder um die Dauer der vorigen Teile versetzt.
        const shifted: TranscriptSegment[] = [];
        let offset = lengths.slice(0, appendTo ? first : 0).reduce((a, b) => a + b, 0);
        if (appendTo && lengths.slice(0, first).some((l) => !(l > 0)))
          throw new Error(i18n.t("library.job.unknownDuration"));
        for (let i = appendTo ? first : 0; i < tracks.length; i++) {
          const track = tracks[i];
          const trackJobs = jobsOfTrack(track);
          if (!trackJobs.length) continue;
          // Abschnitte einer langen Datei: jeder Auftrag liefert seinen Bereich,
          // zusammengeführt entsteht die Folge der ganzen Datei.
          const sections = [];
          for (const part of trackJobs) {
            const result = await commands.meetingsGetSegments(part.job);
            if (result.status !== "ok") throw new Error(result.error);
            sections.push({ part, segments: result.data });
          }
          const fileSegments = mergeSections(sections);
          if (!(lengths[i] > 0))
            lengths[i] = fileSegments.reduce((m, x) => Math.max(m, x.end_ms), 0);
          for (const x of fileSegments)
            shifted.push({
              text: x.text,
              start_ms: x.start_ms + offset,
              end_ms: x.end_ms + offset,
              words: x.words?.map((w) => ({
                text: w.text,
                start_ms: Math.round(w.start_ms + offset),
                end_ms: Math.round(w.end_ms + offset),
              })),
            });
          offset += lengths[i];
        }
        // Dieselbe Reihenfolge für Absatztext und Satzzeiten, auch an Abschnittsnähten.
        shifted.sort((a, b) => a.start_ms - b.start_ms);
        const paragraphs = transcriptParagraphs(shifted);
        const claim = await commands.libraryTranscriptionClaim(bookId, control.data.generations);
        if (claim.status !== "ok") {
          if (claim.error === "stale_audiobook_completion") throw new Superseded();
          throw new Error(claim.error);
        }
        claimToken = claim.data;
        let text: string;
        let sync: { chars: number; ms: number }[];
        let pageId: string;
        if (appendTo) {
          pageId = appendTo;
          // Wie bisher in die Datei, nur über den einen Schreibpfad (Kette,
          // frisch gelesen): eine gesicherte Rohfassung der Seite bleibt erhalten.
          const outcome: {
            grown: ReturnType<typeof textWithSync> | null;
            empty: boolean;
          } = { grown: null, empty: false };
          const written = await getPageStateStore().mutate(
            pageId,
            (state, raw) => {
              // Wie zuvor: eine leere Datei ist ein Fehler (dort scheiterte
              // JSON.parse), ebenso ein Text, der keine Zeichenkette ist.
              if (raw.trim() === "") return false;
              const old = ((state.text as string | undefined) ?? "").replace(
                /\s+$/,
                "",
              );
              const next = textWithSync(paragraphs, `${old}\n\n`);
              if (!next.sync.length) {
                outcome.empty = true;
                return false;
              }
              outcome.grown = next;
              const before = state.text;
              state.text = next.text;
              restore = { pageId, text: before, written: next.text };
              return true;
            },
          );
          const done = outcome.grown;
          if (!written || !done)
            throw new Error(
              i18n.t(
                outcome.empty
                  ? "library.job.emptyTranscript"
                  : "library.job.pageNotWritten",
              ),
            );
          text = done.text;
          sync = [...(book.audio?.sync ?? []), ...done.sync];
        } else {
          const author = book.authors.length ? `\n\nvon ${book.authors.join(", ")}` : "";
          ({ text, sync } = textWithSync(paragraphs, `# ${book.title}${author}\n\n`));
          if (!sync.length) throw new Error(i18n.t("library.job.emptyTranscript"));
          const page = await commands.pagesCreate(book.title);
          if (page.status !== "ok") throw new Error(page.error);
          pageId = page.data.id;
          created = pageId;
          const stored = await commands.pageStateSave(
            pageId,
            JSON.stringify({ text, summary: "", sourceUrl: "", tab: "original" }),
          );
          if (stored.status !== "ok") throw new Error(stored.error);
        }
        // Unmittelbar vor dem Schreiben noch einmal frisch lesen: hat sich
        // inzwischen etwas geändert (Text, Teile, Aufträge), wird verworfen.
        // Inzwischen entfernt (Papierkorb): nichts schreiben.
        const fresh = await freshBook(bookId);
        if (!fresh) {
          done = true;
          throw new Superseded();
        }
        const latest = fresh;
        const latestTracks = tracksOf(latest.audio);
        const unchanged =
          !!latest.audio &&
          [...evaluatedKeys].every(([file, key]) =>
            latestTracks.some((t) => t.file === file && jobKey(t) === key),
          ) &&
          latest.text?.page_id === start.text?.page_id &&
          latest.text?.origin === start.text?.origin &&
          latest.audio.transcript_page_id === start.audio.transcript_page_id;
        if (!unchanged || !latest.audio) {
          done = true;
          throw new Superseded();
        }
        const multi = !!latest.audio.tracks?.length;
        // Ab hier kann der Kern gespeichert haben, auch wenn keine Antwort kommt.
        finishCalled = true;
        const saved = await commands.libraryTranscriptionFinish({
          ...latest,
          text: latest.text ?? { page_id: pageId, origin: "transcript", source_name: latest.audio.file ?? null },
          audio: {
            ...latest.audio,
            transcript_page_id: pageId,
            transcript_job: null,
            sync,
            duration_ms: multi
              ? latest.audio.duration_ms
              : (latest.audio.duration_ms ?? storable[0] ?? null),
            tracks: multi
              ? latestTracks.map((t) => {
                  const i = tracks.findIndex((x) => x.file === t.file);
                  const keep = t.duration_ms ?? storable[i] ?? null;
                  return isEvaluated(t)
                    ? { ...t, transcript_job: null, transcript_jobs: [], duration_ms: keep }
                    : { ...t, duration_ms: keep };
                })
              : [],
          },
        }, claimToken, shifted.map(({ text, start_ms, end_ms, words }) => ({
          text,
          start_ms: Math.round(start_ms),
          end_ms: Math.round(end_ms),
          words: words ?? null,
        })));
        // Vor dem Speichern abgelehnt: der Ausgang ist klar, Rücknahme erlaubt.
        if (saved.status === "error" && !saved.error.startsWith(ADOPTION_UNCLEAR)) finishCalled = false;
        if (saved.status === "error" && saved.error === "stale_audiobook_completion")
          throw new Superseded();
        if (saved.status !== "ok") throw new Error(saved.error);
        created = null;
        restore = null;
        done = true;
        // Gespeichert: ein späterer Fehler beim Aufräumen ist kein unklarer Ausgang.
        finishCalled = false;
        // Erst jetzt, wo der Text sicher am Buch hängt, die ausgewerteten
        // Hilfsaufnahmen weg.
        for (const e of evaluated) await commands.meetingsDelete(e.job);
        failures.current.delete(bookId);
        await reload();
      } catch (e) {
        if (finishCalled) {
          // Ausgang der Übernahme unklar (Codex #1266): Der Text kann schon am
          // Buch hängen. Nichts zurücknehmen und nicht von selbst wiederholen.
          done = true;
          giveUp(bookId, i18n.t("library.job.adoptionUnclear"));
          await reload();
          return;
        }
        if (created) await commands.pagesDelete(created);
        if (restore) {
          // Nur den eigenen Text zuruecknehmen; fremde Felder bleiben erhalten.
          // Bei unklarem Textstand darf kein automatischer Versuch erneut anhaengen.
          const back = restore;
          let alreadyRestored = false;
          const restored = await getPageStateStore().mutate(back.pageId, (state) => {
            if (state.text === back.text) {
              alreadyRestored = true;
              return false;
            }
            if (state.text !== back.written) return false;
            if (back.text === undefined) delete state.text;
            else state.text = back.text;
            return true;
          }).catch(() => false);
          if (!restored && !alreadyRestored) {
            done = true;
            giveUp(bookId, i18n.t("library.job.adoptionUnclear"));
            await reload();
            return;
          }
        }
        if (e instanceof Superseded) {
          await reload();
        } else {
          const n = (failures.current.get(bookId) ?? 0) + 1;
          failures.current.set(bookId, n);
          const message = e instanceof Error ? e.message : String(e);
          if (n >= MAX_FAILURES) {
            done = true;
            giveUp(bookId, message);
          }
        }
      } finally {
        if (claimToken) {
          for (let attempt = 0; attempt < 3; attempt++) {
            const released = await commands.libraryTranscriptionRelease(bookId, claimToken).catch(() => null);
            if (released?.status === "ok") break;
            if (attempt === 2) toast.error(i18n.t("library.transcriptionControls.error"));
          }
        }
        // Erfolgreich übernommene Jobs bleiben gesperrt; fehlgeschlagene
        // dürfen erst nach einer Pause erneut versucht werden.
        inFlight.current.delete(guard);
        if (!done) {
          const old = releaseTimers.current.get(guard);
          if (old !== undefined) window.clearTimeout(old);
          const timer = window.setTimeout(() => {
            if (releaseTimers.current.get(guard) !== timer) return;
            releaseTimers.current.delete(guard);
            // Ein inzwischen neu gestarteter Versuch behält seine Sperre.
            if (!inFlight.current.has(guard)) finishing.current.delete(guard);
          }, 60_000);
          releaseTimers.current.set(guard, timer);
        }
      }
    },
    [reload, giveUp],
  );

  // Laufende Transkriptionen beobachten, solange es welche gibt.
  const pendingIds = (books ?? [])
    .flatMap((b) => pendingJobs(b))
    .join(",");
  useEffect(() => {
    if (!pendingIds) {
      setJobs({});
      return;
    }
    let stop = false;
    let handle = 0;
    const poll = async () => {
      const result = await commands.meetingsList(0, 2000);
      if (stop || result.status !== "ok") return;
      const byId = new Map((result.data ?? []).map((m) => [m.id, m]));
      const durations = new Map(
        [...byId].map(([id, m]) => [id, m.duration_ms ?? null] as const),
      );
      const next: Record<string, TranscriptJob> = {};
      for (const book of books ?? []) {
        const ids = pendingJobs(book);
        if (!ids.length) continue;
        const statuses = ids.map((id) => byId.get(id)?.status ?? "missing");
        const control = await commands.libraryTranscriptionStatus(book.id).catch(() => null);
        if (stop) return;
        const controlState = control?.status === "ok" && ["running", "pausing", "paused", "stopping", "cancelled"].includes(control.data?.state)
          ? control.data.state : undefined;
        const status = controlState && controlState !== "running"
          ? controlState
          : gaveUpRef.current.has(book.id) ? "failed" : aggregateStatus(statuses);
        next[book.id] = {
          bookId: book.id,
          status,
          controlState,
          progress: null,
          done: statuses.filter((s) => READY.has(s)).length,
          total: ids.length,
          running: statuses.filter((s) => s === "processing" || s === "transcribing").length,
          failed: statuses.filter((s) => RESTART_STATUSES.has(s)).length,
          open: ids.filter((_, i) => !READY.has(statuses[i])),
        };
        if (status === "ready" && controlState === "running") void finishTranscript(book.id, durations);
      }
      setJobs(next);
      // Nichts läuft mehr (alles fehlgeschlagen oder verschwunden): nicht weiter abfragen.
      const live = Object.values(next);
      if (live.length && live.every((j) => j.status === "failed" || j.status === "missing")) {
        stop = true;
        window.clearInterval(handle);
      }
    };
    void poll();
    handle = window.setInterval(() => void poll(), POLL_MS);
    return () => {
      stop = true;
      window.clearInterval(handle);
    };
  }, [pendingIds, books, finishTranscript, gaveUp]);

  /**
   * Gescheiterte Transkription erneut anstoßen: Fehlversuche vergessen,
   * fehlgeschlagene oder verschwundene Aufträge neu starten. Waren alle
   * Aufträge fertig und nur die Übernahme scheiterte, versucht die nächste
   * Abfrage sie erneut.
   */
  const retryTranscript = useCallback(
    async (bookId: string, report?: (result: ResumeResult) => void): Promise<ResumeResult> => {
      failures.current.delete(bookId);
      restarted.current.delete(bookId);
      for (const [guard, timer] of [...releaseTimers.current])
        if (guard.startsWith(`${bookId}:`)) {
          window.clearTimeout(timer);
          releaseTimers.current.delete(guard);
        }
      for (const guard of [...finishing.current])
        if (guard.startsWith(`${bookId}:`) && !inFlight.current.has(guard))
          finishing.current.delete(guard);
      setGaveUp((prev) => {
        if (!prev.has(bookId)) return prev;
        const next = new Set(prev);
        next.delete(bookId);
        return next;
      });
      const result = await resumeTranscriptionResult(bookId);
      if (report) report(result);
      else for (const w of result.warnings) toast.error(w);
      await reload();
      return result;
    },
    [reload],
  );

  /**
   * Transkription beenden und aus „In Arbeit“ nehmen (Patrick 26.11.2026,
   * „Entfernen“): laufende Blöcke abbrechen, Teilergebnis verwerfen und die
   * Auftragsverweise am Hörbuch löschen. Scheitert der Abbruch (z. B.
   * `partial_rerun`, Datenbankfehler), bleiben die Verweise stehen (Codex zu
   * #944): sonst liefe ein Auftrag ohne Zeile weiter.
   */
  const removeTranscript = useCallback(
    async (bookId: string) => {
      const cancelled = await commands.libraryTranscriptionCancel(bookId, false);
      if (cancelled.status !== "ok") throw new Error(cancelled.error);
      await save(bookId, (fresh) =>
        fresh.audio
          ? {
              ...fresh,
              audio: {
                ...fresh.audio,
                transcript_job: null,
                tracks: (fresh.audio.tracks ?? []).map((t) => ({
                  ...t,
                  transcript_job: null,
                  transcript_jobs: [],
                })),
              },
            }
          : fresh,
      );
      failures.current.delete(bookId);
      setGaveUp((prev) => {
        if (!prev.has(bookId)) return prev;
        const next = new Set(prev);
        next.delete(bookId);
        return next;
      });
    },
    [save],
  );

  // Fortschritt je Buch aus dem Stand der einzelnen Aufträge.
  const live = useMeetingProgress();
  const withProgress = useMemo(() => {
    const out: Record<string, TranscriptJob> = {};
    for (const [id, job] of Object.entries(jobs)) {
      out[id] = { ...job, progress: transcriptFraction(job, live) };
    }
    return out;
  }, [jobs, live]);

  return {
    books,
    pageAudio,
    jobs: withProgress,
    reload,
    save,
    tick,
    retryTranscript,
    removeTranscript,
  };
}
