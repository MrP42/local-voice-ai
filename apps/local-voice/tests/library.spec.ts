import { test, expect, type Page } from "@playwright/test";
import { join } from "node:path";
import { writeFileSync } from "node:fs";
import { oeffneProfilmenue } from "./profilmenue";
import { installLibraryTranscriptionMock } from "./libraryTranscriptionMock";

// Bibliothek (lva#152): ein Buch = ein Eintrag, Raster mit Weiterhören,
// Produktseite, Hinzufügen mit Dublettenerkennung, dauerhafter Fortschritt.
const shot = (name: string) =>
  join(process.env.LV_SHOT_DIR ?? "test-results", name);

const BOOKS = [
  {
    id: "book_1",
    title: "Effi Briest",
    subtitle: null,
    authors: ["Theodor Fontane"],
    language: "Deutsch",
    isbn: "9783150069616",
    publisher: "Reclam",
    publish_date: "1895",
    pages: 336,
    description: "Die siebzehnjährige Effi heiratet den Baron von Innstetten.",
    metadata_source: "openlibrary",
    cover_source: "generated",
    text: { page_id: "page_1", origin: "document", source_name: "effi.epub" },
    audio: null,
    added_ms: 2,
    finished: false,
    cover_path: null,
    audio_path: null,
  },
  {
    id: "book_2",
    title: "Der Schimmelreiter",
    subtitle: null,
    authors: ["Theodor Storm"],
    language: null,
    isbn: null,
    publisher: null,
    publish_date: null,
    pages: null,
    description: null,
    metadata_source: "manual",
    cover_source: "generated",
    text: null,
    audio: { file: "hoerbuch.m4b", duration_ms: null, narrator: null, transcript_job: "m1" },
    added_ms: 1,
    finished: false,
    cover_path: null,
    audio_path: "C:/lib/book_2/audio/hoerbuch.m4b",
  },
  {
    id: "book_3",
    title: "Die Verwandlung",
    subtitle: null,
    authors: ["Franz Kafka"],
    language: "Deutsch",
    isbn: null,
    publisher: null,
    publish_date: "1915",
    pages: 96,
    description: null,
    metadata_source: "manual",
    cover_source: "generated",
    // Textfassung, im Vorlesen vertont (Audiodateien im Seitenordner).
    text: { page_id: "page_3", origin: "document", source_name: "kafka.epub" },
    audio: null,
    added_ms: 3,
    finished: false,
    cover_path: null,
    audio_path: null,
  },
];

test.beforeEach(async ({ page }) => {
  await installLibraryTranscriptionMock(page);
  page.on("pageerror", (error) => {
    throw error;
  });
  await page.addInitScript((books) => {
    const callbacks = new Map<number, unknown>();
    let callback = 0;
    const settings = {
      onboarding_completed: true,
      app_language: "de",
      theme: "light",
      show_whats_new_on_update: false,
      debug_mode: false,
      selected_model: "",
      bindings: {},
      post_process_providers: [],
      post_process_prompts: [],
      custom_words: [],
      post_process_models: {},
      post_process_api_keys: {},
      push_to_talk: true,
      tts_engine: "piper",
      compliance_profile: "eu",
    };
    const w = window as unknown as Record<string, unknown>;
    w.__calls = [] as unknown[];
    const listeners: Record<string, number[]> = {};
    w.__emit = (event: string, payload: unknown) =>
      (listeners[event] ?? []).forEach((h) =>
        (callbacks.get(h) as ((e: unknown) => void) | undefined)?.({
          event,
          id: 0,
          payload,
        }),
      );
    w.__books = books;
    w.__settings = settings;
    // Hilfs-Besprechungen der Transkription (lva#204): Kennung → Stand.
    w.__jobs = [] as string[];
    w.__jobStatus = {} as Record<string, string>;
    w.__jobDuration = {} as Record<string, number>;
    w.__segments = {} as Record<string, unknown[]>;
    w.__pageText = {} as Record<string, string>;
    let jobCounter = 1;
    // Fortschritt des Readers: Effi zu 40 % gehört.
    window.localStorage.setItem(
      "lva.ui.progress.text:page_1:original",
      JSON.stringify({
        offset: 400,
        length: 1000,
        heard: [[0, 400]],
        read: [],
        updated: Date.now(),
      }),
    );
    window.localStorage.setItem("lva.ui.section", "library");
    Object.assign(window, {
      __TAURI_OS_PLUGIN_INTERNALS__: {
        platform: "windows",
        os_type: "windows",
        family: "windows",
        arch: "x86_64",
        version: "10.0.26200",
        eol: "\r\n",
      },
      __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: () => {} },
      __TAURI_INTERNALS__: {
        metadata: {
          currentWindow: { label: "main" },
          currentWebview: { label: "main" },
        },
        transformCallback: (fn: unknown) => {
          callbacks.set(++callback, fn);
          return callback;
        },
        unregisterCallback: (id: number) => callbacks.delete(id),
        convertFileSrc: (path: string) => `asset://${path}`,
        invoke: async (cmd: string, args?: Record<string, unknown>) => {
          (w.__calls as unknown[]).push([cmd, args]);
          const list = w.__books as Record<string, unknown>[];
          if (cmd === "get_app_settings" && (w as { __settingsFehler?: boolean }).__settingsFehler)
            throw "settings_unreadable";
          if (cmd === "get_app_settings" || cmd === "get_default_settings")
            return JSON.parse(JSON.stringify(settings));
          // Profilwechsel: bis zur Freigabe durch den Test zurückhalten.
          if (cmd === "compliance_set_profile") {
            if ((w as { __profilHalten?: boolean }).__profilHalten)
              await new Promise((r) => ((w as { __profilLos?: unknown }).__profilLos = r));
            (settings as Record<string, unknown>).compliance_profile = args?.profile;
            return null;
          }
          if (cmd === "plugin:os|locale") return "de-DE";
          if (cmd === "plugin:app|version") return "0.23.0";
          if (cmd.includes("permission")) return true;
          if (cmd === "plugin:event|listen") {
            (listeners[String(args?.event)] ??= []).push(Number(args?.handler));
            return Number(args?.handler);
          }
          if (cmd === "plugin:event|unlisten") {
            const list = listeners[String(args?.event)] ?? [];
            listeners[String(args?.event)] = list.filter((h) => h !== Number(args?.eventId));
            return null;
          }
          if (cmd === "pages_create")
            return { id: "page_new", title: String(args?.title ?? ""), modified_ms: 0, preview: "" };
          if (cmd === "tts_extract_document")
            return (w as { __extracted?: string }).__extracted ?? "# Ein Buch\n\nText.";
          if (cmd === "library_list") return list;
          if (cmd.startsWith("library_transcription_"))
            return (w as any).__libraryTranscriptionMock(cmd, args);
          // Kurzbuch (lva#205): Dokumente und Text aus window.__kidocs / __docText.
          if (cmd === "book_ai_documents") return (w as { __kidocs?: unknown[] }).__kidocs ?? [];
          if (cmd === "book_ai_document_text") return (w as { __docText?: string }).__docText ?? "";
          if (cmd === "library_progress_load") return {};
          // Hörbuch-Sync (Live-Abgleich): Antwort aus window.__liveWindow, sonst
          // „nicht verfügbar“ wie ohne Erkennungsmodell.
          if (cmd === "audiosync_load")
            return (
              (w as { __liveCache?: unknown }).__liveCache ?? {
                text_key: "",
                points: [],
                inserts: [],
                covered: [],
                anchors: [],
              }
            );
          if (cmd === "audiosync_anchor") {
            const a = args as { chars: number; ms: number };
            return {
              text_key: "",
              points: [],
              inserts: [],
              covered: [],
              anchors: [{ chars: a.chars, ms: a.ms }],
            };
          }
          if (cmd === "audiosync_window") {
            const live = (w as { __liveWindow?: (a: unknown) => unknown }).__liveWindow;
            if (!live) throw "Kein Erkennungsmodell";
            return live(args);
          }
          if (cmd === "library_progress_put") return null;
          if (cmd === "page_files")
            return args?.id === "page_3"
              ? [{ name: "teil-01.mp3", size: 1, modified_ms: 0 }]
              : [];
          if (cmd === "meetings_list")
            return [
              { id: "m1", title: "x", status: "processing" },
              ...(w.__jobs as string[]).map((id) => ({
                id,
                title: "x",
                status: (w.__jobStatus as Record<string, string>)[id] ?? "processing",
                duration_ms: (w.__jobDuration as Record<string, number>)[id] ?? null,
              })),
            ];
          if (cmd === "meetings_progress_list")
            return (w as { __progress?: unknown[] }).__progress ?? [];
          if (cmd === "meetings_get_status") {
            const id = String(args?.meetingId);
            if (id === "m1") return "processing";
            return (w.__jobs as string[]).includes(id)
              ? ((w.__jobStatus as Record<string, string>)[id] ?? "processing")
              : null;
          }
          if (cmd === "meetings_get_segments")
            return (w.__segments as Record<string, unknown[]>)[String(args?.meetingId)] ?? [];
          if (cmd === "meetings_continue") {
            const id = String(args?.meetingId);
            const error = (w as { __continueError?: string }).__continueError;
            if (error) throw error;
            (w.__jobStatus as Record<string, string>)[id] = "queued";
            return null;
          }
          if (cmd === "plugin:dialog|open")
            return (w as { __pick?: string }).__pick ?? null;
          if (cmd === "library_find_duplicate") {
            const t = String(args?.title ?? "").toLowerCase();
            return list.find((b) => String(b.title).toLowerCase() === t) ?? null;
          }
          if (cmd === "library_save") {
            const b = args?.book as Record<string, unknown>;
            const saved = { ...b, id: b.id || "book_new" };
            w.__books = [...list.filter((x) => x.id !== saved.id), saved];
            return saved;
          }
          if (cmd === "library_audio_import") {
            const b = list.find((x) => x.id === args?.id)!;
            // Wie der Kern: die Audiofassung wird am Buch gespeichert.
            const withAudio = {
              ...b,
              audio: {
                file: "hoerbuch.mp3",
                duration_ms: (w as { __audioDuration?: number }).__audioDuration ?? null,
                narrator: null,
                transcript_job: null,
              },
              audio_path: "C:/lib/x/audio/hoerbuch.mp3",
            };
            w.__books = [...list.filter((x) => x.id !== b.id), withAudio];
            return withAudio;
          }
          if (cmd === "meetings_import_audiobook_part") {
            const id = `m${++jobCounter}`;
            (w.__jobs as string[]).push(id);
            return id;
          }
          if (cmd === "library_audio_import_tracks") {
            const b = list.find((x) => x.id === args?.id) as Record<string, any>;
            const old = b.audio?.tracks?.length
              ? b.audio.tracks
              : b.audio
                ? [{ file: b.audio.file, title: "hoerbuch", duration_ms: null, transcript_job: null }]
                : [];
            const base = args?.append ? old : [];
            const fresh = (args?.paths as string[]).map((p, i) => ({
              file: `teil_${String(base.length + i + 1).padStart(3, "0")}.mp3`,
              title: (p.split("/").pop() ?? p).replace(/\.[^.]+$/, ""),
              duration_ms: null,
              transcript_job: null,
            }));
            const tracks = [...base, ...fresh];
            const withTracks = {
              ...b,
              audio: {
                file: tracks[0].file,
                duration_ms: null,
                narrator: null,
                transcript_job: null,
                tracks,
                sync: [],
              },
              audio_paths: tracks.map((t: { file: string }) => `C:/lib/${b.id}/audio/${t.file}`),
              audio_path: `C:/lib/${b.id}/audio/${tracks[0].file}`,
            };
            w.__books = [...list.filter((x) => x.id !== b.id), withTracks];
            return withTracks;
          }
          // Papierkorb (Entfernen mit Rückgängig).
          if (cmd === "library_trash") {
            const ids = new Set(args?.ids as string[]);
            const trash = ((w as { __trash?: unknown[] }).__trash ??= []) as Record<string, unknown>[];
            trash.push(...list.filter((x) => ids.has(String(x.id))));
            w.__books = list.filter((x) => !ids.has(String(x.id)));
            // Je Buch die Kennung des eingelegten Ordners (ohne Kennung: null, lva#1312).
            const noIds = (w as { __noIds?: boolean }).__noIds;
            return [...ids].map((id) => ({ id, folder: noIds ? null : `f-${id}` }));
          }
          if (cmd === "library_purge_supported") {
            return !(w as { __noIds?: boolean }).__noIds;
          }
          if (cmd === "library_restore") {
            const ids = new Set(args?.ids as string[]);
            const trash = ((w as { __trash?: unknown[] }).__trash ?? []) as Record<string, unknown>[];
            // `__restoreSkip`: das Backend überspringt diese Bücher ohne Fehler; wie in
            // `restore_in` liegen sie danach nicht mehr im Papierkorb.
            const skip = new Set(((w as { __restoreSkip?: string[] }).__restoreSkip ?? []) as string[]);
            const back = trash.filter((x) => ids.has(String(x.id)) && !skip.has(String(x.id)));
            (w as { __trash?: unknown[] }).__trash = trash.filter((x) => !ids.has(String(x.id)));
            w.__books = [...list, ...back];
            return {
              books: back,
              rescued: (w as { __rescued?: string[] }).__rescued ?? [],
            };
          }
          if (cmd === "library_trash_list") {
            const trash = ((w as { __trash?: unknown[] }).__trash ?? []) as Record<string, unknown>[];
            const noIds = (w as { __noIds?: boolean }).__noIds;
            return trash.map((book) => ({
              book,
              removed_ms: 1_793_000_000_000,
              bytes: book.audio ? 10_485_760 : 49_152,
              interrupted: false,
              folder: noIds ? null : `f-${book.id}`,
              deletable: !noIds,
            }));
          }
          if (cmd === "library_sizes") {
            // Mit Hörbuch-Kopie 10 MB, sonst nur Angaben und Cover (48 KB).
            return (args?.ids as string[]).map((id) =>
              list.find((x) => x.id === id)?.audio ? 10_485_760 : 49_152,
            );
          }
          if (cmd === "library_purge") {
            // Nur gewählte Bücher mit der Ordnerkennung aus der Liste (lva#1312).
            const picks = args?.picks as { id: string; folder: string | null }[] | null;
            if (picks) {
              if (picks.some((p) => p.folder !== `f-${p.id}`))
                throw "Ordnerkennung passt nicht; nichts gelöscht.";
              const gone = new Set(picks.map((p) => p.id));
              const trash = ((w as { __trash?: unknown[] }).__trash ?? []) as Record<string, unknown>[];
              (w as { __trash?: unknown[] }).__trash = trash.filter((x) => !gone.has(String(x.id)));
            }
            // Wie `purge_in`: die Kennungen der abgeschlossenen Löschungen.
            return (picks ?? []).map((p) => p.id);
          }
          if (cmd === "library_merge_audio") {
            const target = list.find((x) => x.id === args?.targetId) as Record<string, any>;
            const parts = (b: Record<string, any>) =>
              b.audio?.tracks?.length
                ? b.audio.tracks
                : b.audio
                  ? [{ file: b.audio.file, title: b.title, duration_ms: b.audio.duration_ms, transcript_job: b.audio.transcript_job }]
                  : [];
            const sources = (args?.sourceIds as string[]).map(
              (id) => list.find((x) => x.id === id) as Record<string, any>,
            );
            const tracks = [...parts(target), ...sources.flatMap(parts)].map((t, i) => ({
              ...t,
              file: `teil_${String(i + 1).padStart(3, "0")}.mp3`,
            }));
            const merged = {
              ...target,
              audio: { file: tracks[0].file, duration_ms: null, narrator: null, transcript_job: null, tracks, sync: [] },
              audio_paths: tracks.map((t: { file: string }) => `C:/lib/${target.id}/audio/${t.file}`),
              audio_path: `C:/lib/${target.id}/audio/${tracks[0].file}`,
            };
            const gone = new Set(args?.sourceIds as string[]);
            w.__books = [...list.filter((x) => x.id !== target.id && !gone.has(String(x.id))), merged];
            return merged;
          }
          // Das Vorlesen nach „Lesen“/Play braucht seine Grunddaten.
          if (cmd === "tts_server_status") return { phase: "stopped", message: null };
          if (cmd === "pages_list")
            return [
              { id: "page_1", title: "Effi Briest" },
              { id: "page_3", title: "Die Verwandlung" },
            ];
          if (cmd === "page_state_load") {
            const custom = (w.__pageText as Record<string, string>)[String(args?.id)];
            return JSON.stringify({
              text: custom ?? "# Effi Briest\n\nIn Front des Herrenhauses.",
              tab: "original",
            });
          }
          if (cmd === "page_dir") return "C:/projects/page_1";
          if (cmd === "get_custom_sounds") return { start: false, stop: false };
          if (cmd === "meetings_is_recording") return false;
          if (cmd === "get_selected_model") return "";
          if (
            cmd.endsWith("_list") ||
            cmd.startsWith("tts_list") ||
            cmd === "tts_reading_list" ||
            cmd === "llm_ps"
          )
            return [];
          if (cmd === "library_description") {
            if ((w as { __beschrHalten?: boolean }).__beschrHalten)
              await new Promise((r) => ((w as { __beschrLos?: unknown }).__beschrLos = r));
            return "Klappentext.";
          }
          if (cmd === "library_metadata_search") {
            if ((w as { __metaHalten?: boolean }).__metaHalten)
              await new Promise((r) => ((w as { __metaLos?: unknown }).__metaLos = r));
            return (w as { __metaHits?: unknown[] }).__metaHits ?? [];
          }
          // Geprüfte Vorschau aus dem Kern: window.__vorschau[cover_id] ist eine
          // Data-URL oder ein Fehlercode (beginnt mit "!").
          if (cmd === "library_cover_preview") {
            const v = ((w as { __vorschau?: Record<string, string> }).__vorschau ?? {})[
              String(args?.coverId)
            ];
            if (v === undefined || v.startsWith("!")) throw v ? v.slice(1) : "library_cover_preview_failed";
            return v;
          }
          // Cover ändern: Vorschläge aus window.__coverCandidates.
          if (cmd === "library_cover_candidates") {
            const sperre = (w as { __coverSperre?: string }).__coverSperre;
            if (args?.online && sperre) throw sperre;
            // Netzantwort zurückhalten, bis der Test sie freigibt.
            if (args?.online && (w as { __coverHalten?: boolean }).__coverHalten)
              await new Promise((r) => ((w as { __coverLos?: unknown }).__coverLos = r));
            const all = ((w as { __coverCandidates?: Record<string, unknown>[] })
              .__coverCandidates ?? []);
            return args?.online ? all : all.filter((c) => c.source === "audio");
          }
          if (
            cmd === "library_cover_fetch" ||
            cmd === "library_cover_from_audio" ||
            cmd === "library_cover_from_file" ||
            cmd === "library_cover_clear"
          ) {
            const b = list.find((x) => x.id === args?.id)!;
            const source =
              cmd === "library_cover_fetch"
                ? "openlibrary"
                : cmd === "library_cover_from_audio"
                  ? "audio"
                  : cmd === "library_cover_from_file"
                    ? "file"
                    : "generated";
            const changed = {
              ...b,
              cover_source: source,
              cover_path:
                source === "generated"
                  ? null
                  : `C:/lib/${b.id}/cover.jpg?v=${args?.coverId ?? source}`,
            };
            w.__books = [...list.filter((x) => x.id !== b.id), changed];
            return changed;
          }
          if (cmd.includes("models") || cmd.includes("history") || cmd.includes("devices"))
            return [];
          return null;
        },
      },
    });
  }, BOOKS);
});

const calls = (page: Page, cmd: string) =>
  page.evaluate(
    (cmd) =>
      ((window as unknown as { __calls: [string, Record<string, unknown>][] })
        .__calls ?? [])
        .filter(([c]) => c === cmd)
        .map(([, a]) => a),
    cmd,
  );

for (const unavailable of ["null", "unknown", "rejected"] as const) {
  test(`Fehlender Steuerungsstatus (${unavailable}): Bibliothek bleibt ohne Steuerknopfe bedienbar`, async ({ page }) => {
    await page.addInitScript((mode) => {
      const w = window as any;
      const original = w.__TAURI_INTERNALS__.invoke;
      w.__TAURI_INTERNALS__.invoke = async (cmd: string, args: unknown) => {
        if (cmd === "library_transcription_status") {
          w.__calls.push([cmd, args]);
          if (mode === "rejected") throw "synthetic unsupported command";
          return mode === "null" ? null : { state: "future", generations: [] };
        }
        return original(cmd, args);
      };
    }, unavailable);
    await page.goto("/");
    await expect(page.getByTestId("library-card")).toHaveCount(3);
    await expect.poll(async () => (await calls(page, "library_transcription_status")).length).toBeGreaterThan(0);
    await expect(page.getByTestId("transcription-toggle")).toHaveCount(0);
    await expect(page.getByTestId("transcription-cancel")).toHaveCount(0);
    expect((await calls(page, "library_transcription_status")).every((a) => a.bookId === "book_2")).toBe(true);
    await page.getByTestId("library-filter-noAudio").click();
    await expect(page.getByTestId("library-card")).toHaveCount(1);
  });
}

test("Transkriptionskarte: Pause und Fortsetzen steuern dasselbe Buch", async ({ page }) => {
  await page.clock.install();
  await page.goto("/");
  const row = page.locator(".library-job").filter({ hasText: "Der Schimmelreiter" });
  const toggle = row.getByTestId("transcription-toggle");
  await expect(toggle).toHaveAccessibleName("Anhalten");
  await toggle.click();
  await expect.poll(() => calls(page, "library_transcription_pause")).toEqual([{ bookId: "book_2" }]);
  await page.clock.runFor(5100);
  await expect(toggle).toHaveAccessibleName("Fortsetzen");
  await expect(row).toContainText("Pausiert");
  await toggle.click();
  await expect.poll(() => calls(page, "library_transcription_resume")).toEqual([{ bookId: "book_2" }]);
  await page.clock.runFor(5100);
  await expect(toggle).toHaveAccessibleName("Anhalten");
});

for (const keepPartial of [true, false]) {
  test(`Transkriptionskarte: Abbrechen mit ${keepPartial ? "Behalten" : "Verwerfen"}`, async ({ page }) => {
    await page.clock.install();
    await page.goto("/");
    const row = page.locator(".library-job").filter({ hasText: "Der Schimmelreiter" });
    await row.getByTestId("transcription-cancel").click();
    await expect(row.getByTestId("transcription-cancel-keep")).toBeFocused();
    await row.getByTestId(keepPartial ? "transcription-cancel-keep" : "transcription-cancel-discard").click();
    await expect.poll(() => calls(page, "library_transcription_cancel")).toEqual([{ bookId: "book_2", keepPartial }]);
    await page.clock.runFor(5100);
    await expect(row).toContainText("Abgebrochen");
    await expect(row.getByTestId("transcription-toggle")).toHaveAccessibleName("Fortsetzen");
    // Abgebrochen: statt „Abbrechen“ steht „Entfernen“ da (Patrick 26.11.2026).
    await expect(row.getByTestId("transcription-cancel")).toHaveCount(0);
    await expect(row.getByTestId("transcription-remove")).toBeEnabled();
  });
}

test("Transkriptionskarte: fehlgeschlagen zeigt Erneut versuchen und Entfernen statt Anhalten", async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as any;
    const original = w.__TAURI_INTERNALS__.invoke;
    w.__TAURI_INTERNALS__.invoke = async (cmd: string, args: unknown) => {
      const result = await original(cmd, args);
      if (cmd === "meetings_list" && w.__failM1)
        return (result as { id: string }[]).map((m) => (m.id === "m1" ? { ...m, status: "failed" } : m));
      return result;
    };
  });
  await page.clock.install();
  await page.goto("/");
  const row = page.locator(".library-job").filter({ hasText: "Der Schimmelreiter" });
  await expect(row.getByTestId("transcription-toggle")).toHaveAccessibleName("Anhalten");
  await page.evaluate(() => {
    (window as unknown as { __failM1: boolean }).__failM1 = true;
  });
  await page.clock.runFor(5100);
  await expect(row.getByTestId("transcription-toggle")).toHaveCount(0);
  await expect(row.getByTestId("transcription-cancel")).toHaveCount(0);
  await expect(row.getByTestId("transcription-retry")).toHaveAccessibleName("Erneut versuchen");
  await row.getByTestId("transcription-remove").click();
  await expect(row.getByTestId("transcription-remove-confirm")).toBeFocused();
  await row.getByTestId("transcription-remove-confirm").click();
  await expect.poll(() => calls(page, "library_transcription_cancel")).toEqual([{ bookId: "book_2", keepPartial: false }]);
  // Entfernen nimmt den Auftrag wirklich heraus (Codex zu #944): keine Verweise mehr, keine Zeile.
  await expect(page.locator(".library-job").filter({ hasText: "Der Schimmelreiter" })).toHaveCount(0);
  const saved = await page.evaluate(
    () => (window as unknown as { __books: { id: string; audio: { transcript_job: string | null } | null }[] }).__books.find((b) => b.id === "book_2")?.audio?.transcript_job,
  );
  expect(saved).toBeNull();
});

test("Transkriptionskarte: Escape schliesst nur die Abbruchfrage", async ({ page }) => {
  await page.goto("/");
  const row = page.locator(".library-job").filter({ hasText: "Der Schimmelreiter" });
  await row.getByTestId("transcription-cancel").click();
  await expect(row.getByTestId("transcription-cancel-keep")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(row.getByTestId("transcription-cancel-keep")).toHaveCount(0);
  await expect(row.getByTestId("transcription-cancel")).toBeFocused();
  expect(await calls(page, "library_transcription_cancel")).toHaveLength(0);
  await expect(row.getByTestId("transcription-toggle")).toHaveAccessibleName("Anhalten");
});

test("Raster: ein Eintrag je Buch mit Text-/Audio-Kennzeichen und Fortschritt", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const cards = page.getByTestId("library-card");
  await expect(cards).toHaveCount(3);
  await page.screenshot({ path: shot("bibliothek-raster-mehrere-1440.png") });
  const effi = cards.filter({ hasText: "Effi Briest" });
  // Je Fassung eine Zeile mit eigenem Fortschritt (Patrick 04.11.).
  const effiText = effi.locator('[data-testid^="library-fmt-text-"]');
  await expect(effiText).toContainText("Text");
  await expect(effiText).toContainText("40 %");
  // Ohne Audio keine Hörbuch-Zeile, kein Abspielen, sondern Lesen.
  await expect(effi.locator('[data-testid^="library-fmt-audiobook-"]')).toHaveCount(0);
  await expect(effi.getByTestId("library-play")).toHaveCount(0);
  await expect(effi.getByTestId("library-read-quick")).toBeVisible();
  const kafka = cards.filter({ hasText: "Die Verwandlung" });
  await expect(kafka.getByTestId("library-play")).toBeVisible();
  const storm = cards.filter({ hasText: "Der Schimmelreiter" });
  await expect(storm).toContainText("Hörbuch");
  await expect(storm).toContainText("Wird transkribiert");
  // Weitermachen zeigt das begonnene Buch, „In Arbeit“ die Transkription.
  await expect(page.getByRole("heading", { name: /Weitermachen/ })).toBeVisible();
  await expect(page.getByRole("heading", { name: /In Arbeit/ })).toBeVisible();
  await expect(page.locator(".library-jobs")).toContainText("Wird transkribiert");
  // Filter „Ohne Audio“: nur Effi (Text ohne vertonte Dateien).
  await page.getByTestId("library-filter-noAudio").click();
  await expect(cards).toHaveCount(1);
  await expect(cards.first()).toContainText("Effi Briest");
  await page.screenshot({ path: shot("bibliothek-raster-1440.png") });
});

test("Klick aufs Cover öffnet die Produktseite, Lesen springt ins Vorlesen", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await page.getByRole("button", { name: "„Effi Briest“: Details öffnen" }).click();
  const detail = page.getByTestId("library-detail");
  await expect(detail.getByRole("heading", { name: "Effi Briest" })).toBeVisible();
  // Ohne Audio kein Abspielen; Lesen ist die Hauptaktion.
  await expect(page.getByTestId("library-detail-play")).toHaveCount(0);
  await detail.getByRole("tab", { name: "Fassungen" }).click();
  const status = page.getByTestId("library-status");
  await expect(status).toContainText("Kein Audio");
  await expect(status).toContainText("Nicht erzeugt");
  await expect(status).toContainText("Nicht nötig");
  await detail.getByRole("tab", { name: "Übersicht" }).click();
  await expect(detail).toContainText("Reclam");
  await expect(detail).toContainText("Die siebzehnjährige Effi");
  await page.screenshot({ path: shot("bibliothek-detail-1440.png") });
  await page.getByTestId("library-detail-read").click();
  await expect
    .poll(() => page.evaluate(() => window.localStorage.getItem("lva.ui.tts.activePage")))
    .toBe("page_1");
  await expect
    .poll(() => page.evaluate(() => window.localStorage.getItem("lva.ui.section")))
    .toBe("tts");
  // lva#1011: Der Leser gehört zur Bibliothek – Navigation bleibt auf
  // „Bibliothek“, keine Vorlesen-Seitenliste, „Bibliothek“ führt zum Buch zurück.
  const nav = page.getByRole("navigation", { name: /Navigation|Hauptnavigation/ }).first();
  await expect(page.locator('[aria-current="page"]').first()).toContainText("Bibliothek");
  await expect(page.getByTestId("reader-library-bar")).toBeVisible();
  await expect(page.getByTestId("pages-expand")).toHaveCount(0);
  await page.screenshot({ path: shot("bibliothek-leser-1440.png") });
  // Die Zurück-Leiste kürzt die Arbeitsfläche, statt sie unten herausragen zu
  // lassen – auch bei hohen Fenstern (Codex-Review #1021).
  await page.setViewportSize({ width: 1440, height: 1300 });
  const box = await page.locator(".tts-workspace--fill").boundingBox();
  expect(box!.y + box!.height).toBeLessThanOrEqual(1300);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.getByTestId("reader-library-back").click();
  await expect(page.getByTestId("library-detail")).toBeVisible();
  await expect(page.getByTestId("library-detail").getByRole("heading", { name: "Effi Briest" })).toBeVisible();
  // „Vorlesen“ in der Navigation: lose Seiten, die Seitenliste ist wieder da.
  await nav.getByText("Vorlesen", { exact: true }).click();
  await expect(page.getByTestId("reader-library-bar")).toHaveCount(0);
  await expect(page.locator('[aria-current="page"]').first()).toContainText("Vorlesen");
});

test("Play auf der Karte startet sofort: Vorlesen mit Autostart", async ({ page }) => {
  await page.goto("/");
  await page
    .getByTestId("library-card")
    .filter({ hasText: "Die Verwandlung" })
    .getByTestId("library-play")
    .click();
  // Das Vorlesen übernimmt den Auftrag und spricht sofort los.
  await expect
    .poll(() => page.evaluate(() => window.localStorage.getItem("lva.ui.section")))
    .toBe("tts");
  await expect
    .poll(async () =>
      (await calls(page, "tts_speak_text")).length +
      (await calls(page, "tts_speak_resume")).length,
    )
    .toBeGreaterThan(0);
  expect(
    await page.evaluate(() => window.sessionStorage.getItem("lva.library.autoplay")),
  ).toBeNull();
});

test("Wiedergabeleiste: Vorlesen läuft weiter, auch wenn man in der Bibliothek blättert (lva#1011)", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await page
    .getByTestId("library-card")
    .filter({ hasText: "Die Verwandlung" })
    .getByTestId("library-play")
    .click();
  await expect
    .poll(async () =>
      (await calls(page, "tts_speak_text")).length +
      (await calls(page, "tts_speak_resume")).length,
    )
    .toBeGreaterThan(0);
  await emit(page, "tts-state-changed", { phase: "speaking", message: null });
  await emit(page, "tts-speak-progress", { position: 2, total: 12 });
  await expect(page.getByTestId("reader-library-bar")).toBeVisible();
  // Ein anderer Reiter im Leser darf die Leiste nicht auf einen anderen Text
  // umlenken (Codex-Review #1021).
  await page.getByRole("tab", { name: "Übersetzung" }).first().click();
  await page.getByTestId("reader-library-back").click();
  // „← Bibliothek“ führt zur Buchseite des gelesenen Buchs.
  await expect(
    page.getByTestId("library-detail").getByRole("heading", { name: "Die Verwandlung" }),
  ).toBeVisible();
  const player = page.getByTestId("library-reader-player");
  await expect(player).toBeVisible();
  await expect(player).toContainText("Die Verwandlung");
  await expect(page.getByTestId("library-reader-player-sub")).toContainText("Wird vorgelesen");
  await expect(player.getByRole("status")).toHaveText("Wird vorgelesen");
  await page.screenshot({ path: shot("bibliothek-wiedergabeleiste-1440.png") });
  // Pause aus der Leiste hält den Leser an.
  const before =
    (await calls(page, "tts_cancel")).length + (await calls(page, "tts_speak_pause")).length;
  await page.getByTestId("library-reader-player-toggle").click();
  await expect
    .poll(
      async () =>
        (await calls(page, "tts_cancel")).length +
        (await calls(page, "tts_speak_pause")).length,
    )
    .toBeGreaterThan(before);
  await emit(page, "tts-state-changed", { phase: "stopped", message: null });
  await expect(player.getByRole("status")).toHaveText("Angehalten");
  // Fortsetzen nimmt die angehaltene Sitzung auf, statt neu zu starten.
  const starts = (await calls(page, "tts_speak_text")).length;
  await page.getByTestId("library-reader-player-toggle").click();
  await expect.poll(async () => (await calls(page, "tts_speak_resume")).length).toBeGreaterThan(0);
  expect((await calls(page, "tts_speak_text")).length).toBe(starts);
  // „Zum Leser“ führt zurück ins Buch.
  await page.getByTestId("library-reader-player-open").click();
  await expect
    .poll(() => page.evaluate(() => window.localStorage.getItem("lva.ui.section")))
    .toBe("tts");
  await expect(page.getByTestId("reader-library-bar")).toBeVisible();
});

for (const multipart of [false, true]) {
  test(`Wiedergabeleiste: ${multipart ? "Teilwechsel ohne Ende-Ansage, danach echtes Ende" : "das Ende wird angesagt, nicht jeder Satz"} (lva#1033)`, async ({
    page,
  }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.addInitScript((multipart) => {
      const w = window as any;
      const invoke = w.__TAURI_INTERNALS__.invoke;
      if (multipart) {
        w.__books.find((book: { id: string }) => book.id === "book_3").editions = [
          { id: "ed_first", lang: "de", title: "Die Verwandlung", audio_paths: [],
            text: { page_id: "page_3", origin: "document", source_name: "kafka.epub" } },
          { id: "ed_next", lang: "de", title: "Teil 2", audio_paths: [],
            text: { page_id: "page_1", origin: "document", source_name: "kafka.epub" } },
        ];
      }
      w.__TAURI_INTERNALS__.invoke = (cmd: string, args: Record<string, unknown> = {}) => {
        if (cmd === "books_list" && multipart)
          return Promise.resolve([{ id: "parts", title: "Die Verwandlung", created_ms: 0,
            page_ids: ["page_3", "page_1"], characters: [] }]);
        if (["tts_speak_text", "tts_speak_text_from", "tts_speak_resume"].includes(cmd)) {
          void invoke(cmd, args);
          return new Promise((resolve) => { w.__endSpeak = () => resolve(null); });
        }
        if (cmd === "page_state_load" && args.id === "page_1" && w.__holdNextPart)
          return new Promise((resolve) => {
            w.__loadNextPart = async () => resolve(await invoke(cmd, args));
          });
        return invoke(cmd, args);
      };
    }, multipart);
    await page.goto("/");
    await page
      .getByTestId("library-card")
      .filter({ hasText: "Die Verwandlung" })
      .getByTestId("library-play")
      .click();
    await expect
      .poll(async () =>
        (await calls(page, "tts_speak_text")).length +
        (await calls(page, "tts_speak_resume")).length,
      )
      .toBeGreaterThan(0);
    await emit(page, "tts-state-changed", { phase: "speaking", message: null });
    await emit(page, "tts-speak-progress", { position: 2, total: 12 });
    await expect(page.getByTestId("reader-library-bar")).toBeVisible();
    await page.getByTestId("reader-library-back").click();
    const player = page.getByTestId("library-reader-player");
    await expect(player).toBeVisible();
    // Die Statusregion hängt dauerhaft in der Bibliothek, ist leer und liest
    // den Satzzähler nicht vor.
    const ended = page.getByTestId("library-reader-ended");
    await expect(ended).toHaveAttribute("role", "status");
    await expect(ended).toHaveText("");
    await emit(page, "tts-speak-progress", { position: 5, total: 12 });
    await expect(player).toContainText("Satz 6 von 12");
    await expect(ended).toHaveText("");
    // Auch eine kurz eingefügte Ansage wäre für die Live-Region falsch.
    await ended.evaluate((region) => {
      const w = window as any;
      w.__endedAnnouncements = [];
      new MutationObserver((records) => {
        for (const record of records) {
          for (const node of record.addedNodes)
            if (node.textContent) w.__endedAnnouncements.push(node.textContent);
          if (record.type === "characterData" && record.target.textContent)
            w.__endedAnnouncements.push(record.target.textContent);
        }
      }).observe(region, { childList: true, characterData: true, subtree: true });
    });
    if (multipart) {
      await page.evaluate(() => { (window as any).__holdNextPart = true; });
      await emit(page, "tts-speak-progress", { position: 12, total: 12 });
      await emit(page, "tts-state-changed", { phase: "stopped", message: null });
      await page.evaluate(() => (window as any).__endSpeak());
      await expect.poll(() => page.evaluate(() => typeof (window as any).__loadNextPart)).toBe("function");
      await expect(ended).toHaveText("");
      await page.evaluate(() => (window as any).__loadNextPart());
      await expect.poll(async () =>
        (await calls(page, "tts_speak_text")).length +
        (await calls(page, "tts_speak_text_from")).length,
      ).toBe(2);
      await emit(page, "tts-state-changed", { phase: "speaking", message: null });
      await emit(page, "tts-speak-progress", { position: 1, total: 12 });
      await expect(ended).toHaveText("");
      expect(await page.evaluate(() => (window as any).__endedAnnouncements)).toEqual([]);
    }
    // Letzter Satz fertig, Leser steht: die Leiste verschwindet, die
    // Statusregion bleibt und sagt das Ende an.
    await emit(page, "tts-speak-progress", { position: 12, total: 12 });
    await emit(page, "tts-state-changed", { phase: "stopped", message: null });
    await page.evaluate(() => (window as any).__endSpeak());
    await expect(player).toHaveCount(0);
    await expect(ended).toHaveText("Vorlesen beendet");
    // Startet das Vorlesen erneut, wird die alte Meldung zurückgenommen.
    await emit(page, "tts-state-changed", { phase: "speaking", message: null });
    await emit(page, "tts-speak-progress", { position: 1, total: 12 });
    await expect(player).toBeVisible();
    await expect(ended).toHaveText("");
  });
}

test("Hörbuch zu vorhandenem Buch: wird angehängt, kein zweiter Eintrag", async ({
  page,
}) => {
  await page.addInitScript(() => {
    (window as unknown as { __pick: string }).__pick = "C:/hoerbuecher/Effi_Briest.mp3";
  });
  await page.goto("/");
  await page.getByTestId("library-add").click();
  await page.getByTestId("library-add-pick").click();
  await expect(page.getByTestId("library-add-title")).toHaveValue("Effi Briest");
  await expect(page.getByTestId("library-duplicate")).toContainText(
    "bekommt dieses Hörbuch als Audiofassung",
  );
  await page.screenshot({ path: shot("bibliothek-hinzufuegen.png") });
  await page.getByTestId("library-add-submit").click();
  await expect
    .poll(async () => (await calls(page, "library_audio_import")).map((a) => a.id))
    .toEqual(["book_1"]);
  const saves = await calls(page, "library_save");
  expect(saves.every((a) => (a.book as { id: string }).id === "book_1")).toBe(true);
  // Effi hat schon Text: keine Transkription nötig.
  expect(await calls(page, "meetings_import_audiobook_part")).toHaveLength(0);
});

test("Neues Hörbuch: ausdrückliche Auswahl stellt Transkription in die Warteschlange", async ({
  page,
}) => {
  await page.addInitScript(() => {
    (window as unknown as { __pick: string }).__pick =
      "C:/hoerbuecher/Franz Kafka - Der Prozess.m4b";
  });
  await page.goto("/");
  await page.getByTestId("library-add").click();
  await page.getByTestId("library-add-pick").click();
  await expect(page.getByTestId("library-add-title")).toHaveValue("Der Prozess");
  await expect(page.getByTestId("library-add-authors")).toHaveValue("Franz Kafka");
  await expect(page.getByTestId("library-duplicate")).toHaveCount(0);
  await expect(page.getByTestId("library-add-transcribe")).not.toBeChecked();
  await page.getByTestId("library-add-transcribe").check();
  await page.getByTestId("library-add-submit").click();
  await expect
    .poll(async () => (await calls(page, "meetings_import_audiobook_part")).length)
    .toBe(1);
  const saves = await calls(page, "library_save");
  expect((saves[0].book as { id: string }).id).toBe("");
  expect(
    saves.some((a) => (a.book as { audio?: { transcript_job?: string } }).audio?.transcript_job === "m2"),
  ).toBe(true);
});

for (const startButton of ["library-detail-transcribe", "kurzbuch-transcribe"]) {
  test(`Import ohne Transkript: ${startButton} startet erst auf Wunsch`, async ({ page }) => {
    await page.addInitScript(() => {
      (window as unknown as { __pick: string }).__pick = "C:/synthetic/Example - Sample.m4b";
    });
    await page.goto("/");
    await page.getByTestId("library-add").click();
    await page.getByTestId("library-add-pick").click();
    await expect(page.getByTestId("library-add-transcribe")).not.toBeChecked();
    await page.getByTestId("library-add-submit").click();
    await expect(page.getByTestId("library-detail")).toBeVisible();
    await expect(page.getByTestId("library-detail-transcribe")).toHaveText("Transkript erstellen");
    await expect(page.getByTestId("kurzbuch-transcribe")).toHaveText("Transkript erstellen");
    expect(await calls(page, "meetings_import_audiobook_part")).toHaveLength(0);
    expect(await page.evaluate(() => {
      const book = (window as unknown as { __books: { id: string; text: unknown }[] }).__books.find((b) => b.id === "book_new");
      return book?.text;
    })).toBeNull();
    await page.getByTestId(startButton).click();
    await expect.poll(async () => (await calls(page, "meetings_import_audiobook_part")).length).toBe(1);
    await expect(page.getByTestId("library-detail-transcribe")).toHaveCount(0);
    await expect(page.getByTestId("kurzbuch-transcribe")).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Bibliothek", exact: true })).toHaveCount(1);
    await page.getByRole("button", { name: "Zur Bibliothek", exact: true }).click();
    await expect(page.getByTestId("library-detail")).toHaveCount(0);
    await page.getByTestId("library-add").click();
    await page.getByTestId("library-add-pick").click();
    await expect(page.getByTestId("library-add-transcribe")).not.toBeChecked();
  });
}

test("390 px: zwei Spalten, keine waagerechte Scrollleiste", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/");
  const cards = page.getByTestId("library-card");
  await expect(cards).toHaveCount(3);
  const [a, b] = await Promise.all([cards.nth(0).boundingBox(), cards.nth(1).boundingBox()]);
  expect(Math.abs((a?.y ?? 0) - (b?.y ?? 1))).toBeLessThan(2);
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  expect(overflow).toBeLessThanOrEqual(0);
  await page.screenshot({ path: shot("bibliothek-raster-390.png"), fullPage: true });
});

test("390 px: Produktseite gestapelt, ohne waagerechte Scrollleiste", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/");
  await page.getByRole("button", { name: "„Der Schimmelreiter“: Details öffnen" }).click();
  const detail = page.getByTestId("library-detail");
  await expect(detail.getByRole("heading", { name: "Der Schimmelreiter" })).toBeVisible();
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  expect(overflow).toBeLessThanOrEqual(0);
  await page.screenshot({ path: shot("bibliothek-detail-390.png"), fullPage: true });
  await detail.getByRole("tab", { name: "Fassungen" }).click();
  await expect(page.getByTestId("library-status")).toContainText("Wird transkribiert");
  // Ganze Reiterseite im Bild: Fenster so hoch wie der Inhalt.
  await page.getByTestId("library-status").scrollIntoViewIfNeeded();
  await page.setViewportSize({ width: 390, height: 1500 });
  await expect(page.locator(".library-versions")).toBeInViewport({ ratio: 1 });
  await page.screenshot({ path: shot("bibliothek-fassungen-390.png") });
});

for (const width of [1440, 390]) {
  test(`Mini-Player (${width} px) verdeckt keinen Inhalt`, async ({ page }) => {
    await page.setViewportSize({ width, height: width > 500 ? 900 : 844 });
    await page.goto("/");
    await page
      .getByTestId("library-card")
      .filter({ hasText: "Der Schimmelreiter" })
      .getByTestId("library-play")
      .click();
    const bar = page.locator(".library-audiobar");
    await expect(bar).toBeVisible();
    // Touchflächen: Mehrmenü der Karten und alle Knöpfe der Hörleiste ≥ 44 px.
    const targets = [
      ...(await bar.locator("button").all()),
      ...(await page.locator(".library-touch button").all()),
    ];
    expect(targets.length).toBeGreaterThanOrEqual(7);
    // Keine eingebaute Audioleiste; Schieber mit voller Trefferhöhe.
    await expect(bar.locator("audio")).toBeHidden();
    expect(await bar.locator("audio").getAttribute("controls")).toBeNull();
    const seek = await bar.getByTestId("library-audiobar-seek").boundingBox();
    expect(seek?.height ?? 0).toBeGreaterThanOrEqual(44);
    expect(seek?.width ?? 0).toBeGreaterThanOrEqual(120);
    for (const target of targets) {
      const box = await target.boundingBox();
      expect(box?.width ?? 0).toBeGreaterThanOrEqual(44);
      expect(box?.height ?? 0).toBeGreaterThanOrEqual(44);
    }
    // Bis ans Ende gescrollt, liegt die letzte Karte ganz über der Leiste.
    const last = page.getByTestId("library-card").last();
    await last.scrollIntoViewIfNeeded();
    await page.evaluate(() =>
      document.querySelectorAll("*").forEach((el) => {
        if (el.scrollHeight > el.clientHeight + 1) el.scrollTop = el.scrollHeight;
      }),
    );
    const [cardBox, barBox] = await Promise.all([last.boundingBox(), bar.boundingBox()]);
    expect((cardBox?.y ?? 0) + (cardBox?.height ?? 0)).toBeLessThanOrEqual((barBox?.y ?? 0) + 1);
    await page.screenshot({ path: shot(`bibliothek-miniplayer-${width}.png`) });
  });
}

// ---------------------------------------------------------------------------
// Drag & Drop (Patrick 01.11.)
// ---------------------------------------------------------------------------

const emit = (page: Page, event: string, payload: unknown) =>
  page.evaluate(
    ([e, p]) => (window as unknown as { __emit: (e: string, p: unknown) => void }).__emit(e, p),
    [event, payload] as const,
  );

const centerOf = async (page: Page, locator: ReturnType<Page["locator"]>) => {
  const b = (await locator.boundingBox())!;
  return { x: b.x + b.width / 2, y: b.y + b.height / 2 };
};

const dragTo = async (
  page: Page,
  at: { x: number; y: number },
  paths: string[],
  release = true,
) => {
  await emit(page, "tauri://drag-enter", { paths, position: at });
  await emit(page, "tauri://drag-over", { position: at });
  if (release) await emit(page, "tauri://drag-drop", { paths, position: at });
};

const effiCover = (page: Page) =>
  page.getByTestId("library-card").filter({ hasText: "Effi Briest" }).locator(".library-card__open");

test("Ablegen auf ein Buch ohne Audio: Hörbuch wird ohne Rückfrage angehängt", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const at = await centerOf(page, effiCover(page));
  await dragTo(page, at, ["C:/Downloads/track01.mp3"], false);
  await expect(page.getByTestId("library-drop-hint")).toContainText("zu „Effi Briest“ hinzufügen");
  await expect(page.locator(".library-card--drop")).toHaveCount(1);
  await page.screenshot({ path: shot("bibliothek-drop-auf-buch-1440.png") });
  await emit(page, "tauri://drag-drop", { paths: ["C:/Downloads/track01.mp3"], position: at });
  await expect
    .poll(async () => (await calls(page, "library_audio_import")).map((a) => a.id))
    .toEqual(["book_1"]);
  await expect(page.getByTestId("library-drop-question")).toHaveCount(0);
  // Effi hat schon Text: keine Transkription.
  expect(await calls(page, "meetings_import_audiobook_part")).toHaveLength(0);
  // Ergebnis sichtbar: Hinweis „angehängt“, Karte zeigt jetzt Audio.
  await expect(page.getByText("An „Effi Briest“ angehängt.")).toBeVisible();
  await expect(
    page.getByTestId("library-card").filter({ hasText: "Effi Briest" }),
  ).toContainText("Hörbuch");
  await page.waitForTimeout(500);
  await page.screenshot({ path: shot("bibliothek-drop-angehaengt-1440.png") });
});

test("Ablegen auf ein Buch mit gleicher Fassung: Rückfrage, „Als neues Buch“ legt neu an", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await page.evaluate(() => {
    (window as unknown as { __extracted: string }).__extracted =
      "# Effi Briest\n\nvon Theodor Fontane\n\nEs war Mittag.";
  });
  await dragTo(page, await centerOf(page, effiCover(page)), ["C:/Buecher/effi.epub"]);
  const question = page.getByTestId("library-drop-question");
  await expect(question).toContainText("effi.epub");
  await expect(page.getByTestId("library-drop-attach")).toHaveText("Textfassung ersetzen");
  await expect(page.getByTestId("library-drop-consequence")).toContainText(
    "Lesefortschritt beginnt von vorn",
  );
  await expect(page.getByTestId("library-drop-consequence")).toContainText(
    "bleibt als Seite im Vorlesen erhalten",
  );
  await expect(page.getByTestId("library-drop-progress")).toContainText("%");
  await page.screenshot({ path: shot("bibliothek-drop-rueckfrage-1440.png") });
  await page.getByTestId("library-drop-new").click();
  await expect
    .poll(async () => (await calls(page, "library_save")).map((a) => (a.book as { id: string }).id))
    .toContain("");
  expect(await calls(page, "pages_create")).toHaveLength(1);
});

test("Ablegen auf freie Fläche: bekanntes Werk → Rückfrage, Anhängen hängt an", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const free = await centerOf(page, page.getByRole("heading", { name: /Alle Titel/ }));
  await dragTo(page, { x: free.x + 400, y: free.y }, ["C:/Hoerbuecher/Effi Briest.mp3"]);
  await expect(page.getByTestId("library-drop-question")).toContainText("Effi Briest");
  await page.getByTestId("library-drop-attach").click();
  await expect
    .poll(async () => (await calls(page, "library_audio_import")).map((a) => a.id))
    .toEqual(["book_1"]);
});

test("Ablegen auf freie Fläche: unbekanntes Hörbuch wird ohne Transkription aufgenommen", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/");
  const free = await centerOf(page, page.getByRole("heading", { name: /Alle Titel/ }));
  await dragTo(page, free, ["C:/Hoerbuecher/Franz Kafka - Der Prozess.m4b"], false);
  await expect(page.getByTestId("library-drop-hint")).toContainText("neues Buch");
  await page.screenshot({ path: shot("bibliothek-drop-frei-390.png") });
  await emit(page, "tauri://drag-drop", {
    paths: ["C:/Hoerbuecher/Franz Kafka - Der Prozess.m4b"],
    position: free,
  });
  await expect.poll(async () => (await calls(page, "library_audio_import")).length).toBe(1);
  expect(await calls(page, "meetings_import_audiobook_part")).toHaveLength(0);
  expect(await page.getByTestId("library-drop-question").count()).toBe(0);
  const saves = await calls(page, "library_save");
  expect((saves[0].book as { id: string; title: string }).id).toBe("");
  expect((saves[0].book as { title: string }).title).toBe("Der Prozess");
});

test("Vorlesen: Buch ablegen öffnet es, Hörbuch geht in die Bibliothek", async ({ page }) => {
  await page.addInitScript(() => window.localStorage.setItem("lva.ui.section", "tts"));
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const ws = page.locator(".tts-workspace");
  await expect(ws).toBeVisible();
  const at = await centerOf(page, ws);
  await dragTo(page, at, ["C:/Buecher/kafka.epub"], false);
  await expect(page.getByTestId("reader-drop-hint")).toBeVisible();
  await page.screenshot({ path: shot("vorlesen-drop-1440.png") });
  await emit(page, "tauri://drag-drop", { paths: ["C:/Buecher/kafka.epub"], position: at });
  await expect
    .poll(async () => (await calls(page, "tts_extract_document")).map((a) => a.path))
    .toEqual(["C:/Buecher/kafka.epub"]);
  await dragTo(page, at, ["C:/Hoerbuecher/Franz Kafka - Der Prozess.mp3"]);
  await expect.poll(async () => (await calls(page, "library_audio_import")).length).toBe(1);
  await expect(page.getByText("in die Bibliothek aufgenommen")).toBeVisible();
  expect(await calls(page, "meetings_import_audiobook_part")).toHaveLength(0);
  const action = page.getByRole("button", { name: "Zur Bibliothek" });
  await expect(action).toBeVisible();
  // Toast samt Aktion vollständig über der Statusleiste.
  const status = (await page.locator(".workspace-status").boundingBox())!;
  // Toast-Unterkante mindestens 44 px über der Statusleiste.
  await expect
    .poll(async () => {
      const toast = (await page.locator("[data-sonner-toast]").first().boundingBox())!;
      const gap = Math.round(status.y - (toast.y + toast.height));
      console.log(`Abstand Toast-Unterkante zur Statusleiste: ${gap} px`);
      return gap;
    })
    .toBeGreaterThanOrEqual(44);
  expect((await action.boundingBox())!.height).toBeGreaterThanOrEqual(28);
  await page.waitForTimeout(500);
  await page.screenshot({ path: shot("vorlesen-drop-hoerbuch-toast-1440.png") });
});

test("Sortierung „Zuletzt hinzugefügt“: neueste zuerst, Wahl bleibt nach Neuladen (lva#474)", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const titles = page.getByTestId("library-card").locator(".library-title");
  // Standard „Zuletzt gehört“: Effi (40 % gehört) vor den übrigen.
  await expect(titles).toHaveText(["Effi Briest", "Die Verwandlung", "Der Schimmelreiter"]);
  await page.locator(".library-sort .app-select__control").click();
  await page.locator(".app-select__option", { hasText: "Zuletzt hinzugefügt" }).click();
  // Importdatum (added_ms 3, 2, 1), neueste zuerst – unabhängig vom Fortschritt.
  await expect(titles).toHaveText(["Die Verwandlung", "Effi Briest", "Der Schimmelreiter"]);
  await expect
    .poll(() => page.evaluate(() => window.localStorage.getItem("lva.ui.library.sort")))
    .toBe("added");
  await page.reload();
  await expect(page.locator(".library-sort")).toContainText("Zuletzt hinzugefügt");
  await expect(titles).toHaveText(["Die Verwandlung", "Effi Briest", "Der Schimmelreiter"]);
});

test("390 px: Filter-Chips, Sortierung und Menüknöpfe haben Trefferflächen ≥ 44 px", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/");
  const targets = [
    page.getByTestId("library-add"),
    page.locator(".library-bar__search input"),
    ...(await page.locator(".library-chip").all()),
    page.locator(".library-sort .app-select__control"),
    ...(await page.locator(".library-card .library-touch button").all()),
  ];
  expect(targets.length).toBeGreaterThan(5);
  for (const target of targets) {
    const box = (await target.boundingBox())!;
    expect(box.width, await target.evaluate((e) => e.className)).toBeGreaterThanOrEqual(44);
    expect(box.height, await target.evaluate((e) => e.className)).toBeGreaterThanOrEqual(44);
  }
  // Der Sortierpfeil liegt in der 44 px hohen Fläche, die als Ganzes öffnet;
  // er selbst ist mindestens 44 px breit.
  const arrow = (await page
    .locator(".library-sort .app-select__dropdown-indicator")
    .boundingBox())!;
  expect(arrow.width).toBeGreaterThanOrEqual(44);
  await page.locator(".library-sort .app-select__dropdown-indicator").click();
  await expect(page.locator(".app-select__menu")).toBeVisible();
  await page.keyboard.press("Escape");
  await page.screenshot({ path: shot("bibliothek-trefferflaechen-390.png") });
  // Menüknopf einer Karte sichtbar und geöffnet.
  const menu = page.locator(".library-card .library-touch button").first();
  await menu.scrollIntoViewIfNeeded();
  const mb = (await menu.boundingBox())!;
  console.log(`Menüknopf 390 px: ${Math.round(mb.width)}×${Math.round(mb.height)} px`);
  await menu.click();
  await expect(page.getByRole("menu")).toBeVisible();
  await page.waitForTimeout(300);
  await page.screenshot({ path: shot("bibliothek-menue-390.png") });
});

test("Mehrere Dateien auf ein Buch: alle Audiodateien werden Teile, Fehler halten die Warteschlange nicht an", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await dragTo(page, await centerOf(page, effiCover(page)), [
    "C:/x/kaputt.xyz",
    "C:/Downloads/teil2.mp3",
    "C:/Downloads/teil1.mp3",
  ]);
  // Beide Hörteile gehören zu Effi (in Hörreihenfolge), kein neues Buch.
  await expect
    .poll(async () => await calls(page, "library_audio_import_tracks"))
    .toEqual([
      {
        id: "book_1",
        paths: ["C:/Downloads/teil1.mp3", "C:/Downloads/teil2.mp3"],
        append: false,
      },
    ]);
  expect(await calls(page, "library_audio_import")).toHaveLength(0);
  await expect(page.getByText(/Dateityp .xyz|\.xyz/).first()).toBeVisible();
});


// ---------------------------------------------------------------------------
// Mehrteilige Hörbücher, Mitlesen, Zusammenführen, AAX (lva#204)
// ---------------------------------------------------------------------------

/** Suchleiste setzen: nativer Setter plus input-Ereignis, damit React die Änderung sieht. */
const seekTo = (page: Page, seconds: number) =>
  page.getByTestId("library-audiobar-seek").evaluate((el, v) => {
    const input = el as HTMLInputElement;
    const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
    set.call(input, String(v));
    input.dispatchEvent(new Event("input", { bubbles: true }));
  }, seconds);

const pad = (n: number, width = 2) => String(n).padStart(width, "0");

/** Stilles WAV (8 kHz, 8 Bit, mono) der gewünschten Länge. */
const wav = (seconds: number): Buffer => {
  const rate = 8000;
  const n = rate * seconds;
  const head = Buffer.alloc(44);
  head.write("RIFF", 0);
  head.writeUInt32LE(36 + n, 4);
  head.write("WAVEfmt ", 8);
  head.writeUInt32LE(16, 16);
  head.writeUInt16LE(1, 20);
  head.writeUInt16LE(1, 22);
  head.writeUInt32LE(rate, 24);
  head.writeUInt32LE(rate, 28);
  head.writeUInt16LE(1, 32);
  head.writeUInt16LE(8, 34);
  head.write("data", 36);
  head.writeUInt32LE(n, 40);
  return Buffer.concat([head, Buffer.alloc(n, 0x80)]);
};

/** Echte Hördateien für die Hörleiste: `/__audio/<datei>` liefert stilles WAV mit Range. */
const serveAudio = async (page: Page, seconds: Record<string, number>) => {
  await page.addInitScript(() => {
    const internals = (
      window as unknown as { __TAURI_INTERNALS__: Record<string, unknown> }
    ).__TAURI_INTERNALS__;
    internals.convertFileSrc = (path: string) => `/__audio/${path.split("/").pop()}`;
  });
  await page.route("**/__audio/**", async (route) => {
    const name = new URL(route.request().url()).pathname.split("/").pop() ?? "";
    const body = wav(seconds[name] ?? 5);
    const range = /bytes=(\d+)-(\d*)/.exec(route.request().headers().range ?? "");
    if (!range) {
      return route.fulfill({
        status: 200,
        contentType: "audio/wav",
        headers: { "accept-ranges": "bytes" },
        body,
      });
    }
    const from = Number(range[1]);
    const to = range[2] ? Number(range[2]) : body.length - 1;
    return route.fulfill({
      status: 206,
      contentType: "audio/wav",
      headers: {
        "accept-ranges": "bytes",
        "content-range": `bytes ${from}-${to}/${body.length}`,
      },
      body: body.subarray(from, to + 1),
    });
  });
};

type Extra = Record<string, unknown>;
const addBooks = (page: Page, extra: Extra[]) =>
  page.addInitScript((books) => {
    const w = window as unknown as { __books: unknown[] };
    w.__books = [...w.__books, ...books];
  }, extra);

const baseBook = (id: string, title: string, over: Extra = {}): Extra => ({
  id,
  title,
  subtitle: null,
  authors: [],
  language: null,
  isbn: null,
  publisher: null,
  publish_date: null,
  pages: null,
  description: null,
  metadata_source: "manual",
  cover_source: "generated",
  text: null,
  audio: null,
  added_ms: 10,
  finished: false,
  cover_path: null,
  audio_path: null,
  audio_paths: [],
  ...over,
});

const track = (n: number, title: string, ms: number | null, job: string | null = null) => ({
  file: `teil_${pad(n, 3)}.wav`,
  title,
  duration_ms: ms,
  transcript_job: job,
});

const multiAudio = (
  id: string,
  tracks: ReturnType<typeof track>[],
  sync: { chars: number; ms: number }[] = [],
): Extra => ({
  audio: {
    file: tracks[0].file,
    duration_ms: null,
    narrator: null,
    transcript_job: null,
    tracks,
    sync,
  },
  audio_path: `C:/lib/${id}/audio/${tracks[0].file}`,
  audio_paths: tracks.map((t) => `C:/lib/${id}/audio/${t.file}`),
});

const legacyAudio = (id: string): Extra => ({
  audio: { file: "hoerbuch.mp3", duration_ms: null, narrator: null, transcript_job: null },
  audio_path: `C:/lib/${id}/audio/hoerbuch.mp3`,
});

const richDadFiles = () => {
  const files: string[] = [];
  [11, 12, 13].forEach((count, d) => {
    for (let t = 1; t <= count; t++)
      files.push(
        `C:/Hoerbuecher/Rich Dad/Robert Kiyosaki - Rich Dad Poor Dad Disc ${d + 1} - ${pad(t)} - Track ${pad(t)}.mp3`,
      );
  });
  return files;
};

test("Ablegen von 36 Dateien einer CD-Box: Import ohne Transkript, Start im Buch auf Wunsch", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const files = richDadFiles();
  expect(files).toHaveLength(36);
  const free = await centerOf(page, page.getByRole("heading", { name: /Alle Titel/ }));
  // Durcheinander abgelegt: die Reihenfolge stellt das Gruppieren her.
  await dragTo(page, { x: free.x + 400, y: free.y }, [...files].reverse());
  await expect.poll(async () => (await calls(page, "library_audio_import_tracks")).length).toBe(1);
  expect(await calls(page, "meetings_import_audiobook_part")).toHaveLength(0);
  const imports = await calls(page, "library_audio_import_tracks");
  expect(imports).toHaveLength(1);
  expect(imports[0].paths).toEqual(files);
  expect(imports[0].append).toBe(false);
  expect(await calls(page, "library_audio_import")).toHaveLength(0);
  const saves = await calls(page, "library_save");
  const created = saves[0].book as { id: string; title: string; authors: string[] };
  expect(created).toMatchObject({
    id: "",
    title: "Rich Dad Poor Dad",
    authors: ["Robert Kiyosaki"],
  });
  const cards = page.getByTestId("library-card").filter({ hasText: "Rich Dad Poor Dad" });
  await expect(cards).toHaveCount(1);
  await cards.locator(".library-card__open").click();
  await expect(page.getByTestId("library-detail-transcribe")).toHaveText("Transkript erstellen");
  await page.getByTestId("library-detail-transcribe").click();
  await expect.poll(async () => (await calls(page, "meetings_import_audiobook_part")).length).toBe(36);
  await expect(page.getByTestId("library-detail-transcribe")).toHaveCount(0);
  await expect(page.getByTestId("kurzbuch-transcribe")).toHaveCount(0);
  // Die Aufträge landen je Teil am Buch.
  await expect
    .poll(async () => {
      const all = await calls(page, "library_save");
      const last = all[all.length - 1].book as {
        audio: { tracks: { transcript_job: string | null }[] };
      };
      return new Set(last.audio.tracks.map((t) => t.transcript_job)).size;
    })
    .toBe(36);
  // Ein Eintrag, Status „Transkription 0 von 36“.
  await expect(page.getByRole("button", { name: "Bibliothek", exact: true })).toHaveCount(1);
  await page.getByRole("button", { name: "Zur Bibliothek", exact: true }).click();
  await expect(page.getByTestId("library-detail")).toHaveCount(0);
  await expect(cards).toHaveCount(1);
  await expect(cards).toContainText("Transkription 0 von 36");
  await expect(page.getByTestId("library-merge-bar")).toHaveCount(0);
});

test("Ablegen auf ein Buch ohne Audio: alle Dateien werden Teile in Hörreihenfolge", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await dragTo(page, await centerOf(page, effiCover(page)), [
    "C:/Downloads/Effi - Track 10.mp3",
    "C:/Downloads/Effi - Track 02.mp3",
    "C:/Downloads/Effi - Track 01.mp3",
  ]);
  await expect
    .poll(async () => await calls(page, "library_audio_import_tracks"))
    .toEqual([
      {
        id: "book_1",
        paths: [
          "C:/Downloads/Effi - Track 01.mp3",
          "C:/Downloads/Effi - Track 02.mp3",
          "C:/Downloads/Effi - Track 10.mp3",
        ],
        append: false,
      },
    ]);
  await expect(page.getByTestId("library-drop-question")).toHaveCount(0);
  // Effi hat Text: keine Transkription.
  expect(await calls(page, "meetings_import_audiobook_part")).toHaveLength(0);
  await expect(page.getByText("3 Teile an „Effi Briest“ angehängt.")).toBeVisible();
});

test("Ablegen auf ein Buch mit Audio: Rückfrage mit drei Wahlmöglichkeiten", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const storm = page.getByTestId("library-card").filter({ hasText: "Der Schimmelreiter" });
  await dragTo(page, await centerOf(page, storm.locator(".library-card__open")), [
    "C:/Downloads/Schimmelreiter - Teil 2.mp3",
    "C:/Downloads/Schimmelreiter - Teil 3.mp3",
  ]);
  const question = page.getByTestId("library-drop-question");
  await expect(question).toContainText("2 Dateien");
  await expect(page.getByTestId("library-drop-attach")).toHaveText("Hörbuch ersetzen");
  await expect(page.getByTestId("library-drop-append")).toHaveText("Als weitere Teile anhängen");
  await expect(page.getByTestId("library-drop-new")).toHaveText("Als neues Buch");
  // Ersetzen zerstört das vorhandene Hörbuch: nur Anhängen ist primär.
  await expect(page.getByTestId("library-drop-append")).toHaveAttribute("data-variant", "primary");
  await expect(page.getByTestId("library-drop-attach")).not.toHaveAttribute(
    "data-variant",
    "primary",
  );
  await page.screenshot({ path: shot("drop-rueckfrage-drei-wahlen-1440.png") });
  await page.getByTestId("library-drop-append").click();
  await expect
    .poll(async () => await calls(page, "library_audio_import_tracks"))
    .toEqual([
      {
        id: "book_2",
        paths: [
          "C:/Downloads/Schimmelreiter - Teil 2.mp3",
          "C:/Downloads/Schimmelreiter - Teil 3.mp3",
        ],
        append: true,
      },
    ]);
});

/** Nur im Dev-Server: hebt die Sperre des Zusammenführens für Tests seiner Abläufe auf (lva#1297). */
async function unlockMerge(page: Page) {
  await page.addInitScript(() => {
    (window as unknown as { __lvaMergeUnlocked?: boolean }).__lvaMergeUnlocked = true;
  });
}

const MERGE_DISABLED_TEXT =
  "Hörbücher zusammenführen ist vorübergehend gesperrt, weil dabei Dateien verloren gehen können.";

test("Zusammenführen gesperrt (lva#1297): Hinweisbalken zeigt die Meldung, nichts wird geändert", async ({
  page,
}) => {
  const parts = [3, 1, 2].map((n) =>
    baseBook(
      `book_p${n}`,
      `Robert Kiyosaki - Rich Dad Poor Dad Disc 1 - ${pad(n)} - Track ${pad(n)}`,
      { added_ms: 100 + n, ...legacyAudio(`book_p${n}`) },
    ),
  );
  await addBooks(page, parts);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const bar = page.getByTestId("library-merge-bar");
  await expect(bar).toHaveCount(1);
  const cards = page.getByTestId("library-card");
  const before = await cards.count();
  await bar.getByTestId("library-merge-start").click();
  await expect(page.getByText(MERGE_DISABLED_TEXT)).toBeVisible();
  await expect(page.getByTestId("library-merge-dialog")).toHaveCount(0);
  // Erst nach dem Einblenden der Meldung aufnehmen.
  await page.waitForTimeout(600);
  await page.screenshot({ path: shot("merge-gesperrt-1440.png") });
  expect(await calls(page, "library_merge_audio")).toHaveLength(0);
  expect(await calls(page, "library_save")).toHaveLength(0);
  await expect(cards).toHaveCount(before);
  await expect(bar).toHaveCount(1);
});

test("Zusammenführen gesperrt (lva#1297): auch aus der Auswahl nur die Meldung", async ({ page }) => {
  const parts = [1, 2].map((n) =>
    baseBook(`book_p${n}`, `Rich Dad Poor Dad - Teil ${n}`, legacyAudio(`book_p${n}`)),
  );
  await addBooks(page, parts);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await page.getByTestId("library-select-start").click();
  await page.locator('[data-drop-book="book_p1"] [data-testid="library-select"]').check();
  await page.locator('[data-drop-book="book_p2"] [data-testid="library-select"]').check();
  await page.getByTestId("library-select-merge").click();
  await expect(page.getByText(MERGE_DISABLED_TEXT)).toBeVisible();
  await expect(page.getByTestId("library-merge-dialog")).toHaveCount(0);
  expect(await calls(page, "library_merge_audio")).toHaveLength(0);
  expect(await calls(page, "library_save")).toHaveLength(0);
  expect(await calls(page, "meetings_delete")).toHaveLength(0);
});

test("Reihenbände ohne Teil-Angabe lösen keinen Zusammenführen-Hinweis aus", async ({ page }) => {
  await addBooks(
    page,
    [1, 2].map((n) => baseBook(`book_h${n}`, `Harry Potter ${n}`, legacyAudio(`book_h${n}`))),
  );
  await page.goto("/");
  await expect(page.getByTestId("library-card")).toHaveCount(5);
  await expect(page.getByTestId("library-merge-bar")).toHaveCount(0);
});

test("AAX: Toast mit DRM-Hinweis beim Ablegen und im Dialog „Hinzufügen“", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const free = await centerOf(page, page.getByRole("heading", { name: /Alle Titel/ }));
  await dragTo(page, { x: free.x + 400, y: free.y }, ["C:/Audible/Das Buch.aax"]);
  await expect(
    page.getByText(
      "„Das Buch.aax“ ist mit Audible-DRM geschützt und kann nicht importiert werden. Verwende eine DRM-freie Fassung (MP3, M4B).",
    ),
  ).toBeVisible();
  expect(await calls(page, "library_audio_import")).toHaveLength(0);
  expect(await calls(page, "library_audio_import_tracks")).toHaveLength(0);
  // Der Toast liegt nach dem Einblenden vollständig im Fenster und ist lesbar.
  const toast = page.locator("[data-sonner-toast]").first();
  await expect(toast).toHaveCSS("opacity", "1");
  await page.waitForTimeout(600);
  const box = (await toast.boundingBox())!;
  expect(box.x).toBeGreaterThanOrEqual(0);
  expect(box.y).toBeGreaterThanOrEqual(0);
  expect(box.x + box.width).toBeLessThanOrEqual(1440);
  expect(box.y + box.height).toBeLessThanOrEqual(900);
  const status = (await page.locator(".workspace-status").boundingBox())!;
  expect(status.y - (box.y + box.height)).toBeGreaterThanOrEqual(44);
  const contrast = await toast.evaluate((el) => {
    const rgb = (c: string) => (c.match(/[\d.]+/g) ?? []).slice(0, 3).map(Number);
    const lum = ([r, g, b]: number[]) => {
      const f = (v: number) => {
        const x = v / 255;
        return x <= 0.03928 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4;
      };
      return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
    };
    const cs = getComputedStyle(el);
    const a = lum(rgb(cs.color));
    const b = lum(rgb(cs.backgroundColor));
    return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
  });
  expect(contrast).toBeGreaterThanOrEqual(4.5);
  await page.screenshot({ path: shot("aax-hinweis-1440.png") });
  // Dialog: nur eine AAX gewählt → Meldung im Dialog.
  await page.evaluate(() => {
    (window as unknown as { __pick: string[] }).__pick = ["C:/Audible/Anderes.aaxc"];
  });
  await page.getByTestId("library-add").click();
  await page.getByTestId("library-add-pick").click();
  await expect(page.getByRole("alert")).toContainText(
    "„Anderes.aaxc“ ist mit Audible-DRM geschützt",
  );
  await expect(page.getByTestId("library-add-title")).toHaveCount(0);
});

test("Dialog „Hinzufügen“ mit Mehrfachauswahl: eine Gruppe wird ein Buch mit Teilen", async ({
  page,
}) => {
  const files = richDadFiles().slice(0, 4);
  await page.addInitScript((picked) => {
    (window as unknown as { __pick: string[] }).__pick = picked;
  }, [...files].reverse());
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await page.getByTestId("library-add").click();
  await page.getByTestId("library-add-pick").click();
  await expect(page.getByTestId("library-add-title")).toHaveValue("Rich Dad Poor Dad");
  await expect(page.getByTestId("library-add-authors")).toHaveValue("Robert Kiyosaki");
  await expect(page.locator(".library-add__drop")).toContainText("4 Dateien");
  await page.getByTestId("library-add-transcribe").check();
  await page.getByTestId("library-add-submit").click();
  await expect
    .poll(async () => await calls(page, "library_audio_import_tracks"))
    .toEqual([{ id: "book_new", paths: files, append: false }]);
  await expect.poll(async () => (await calls(page, "meetings_import_audiobook_part")).length).toBe(4);
});

test("Hörleiste mehrteilig: durchgehende Zeit, Teilwahl, ±30 s über Teilgrenzen", async ({
  page,
}) => {
  const tracks = [
    track(1, "Disc 1 - Track 01", 10_000),
    track(2, "Disc 1 - Track 02", 20_000),
    track(3, "Disc 1 - Track 03", 30_000),
  ];
  await serveAudio(page, { "teil_001.wav": 10, "teil_002.wav": 20, "teil_003.wav": 30 });
  await addBooks(page, [
    baseBook("book_a", "Rich Dad Poor Dad", {
      authors: ["Robert Kiyosaki"],
      ...multiAudio("book_a", tracks),
    }),
  ]);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await page
    .getByTestId("library-card")
    .filter({ hasText: "Rich Dad Poor Dad" })
    .getByTestId("library-play")
    .click();
  const bar = page.getByTestId("library-audiobar");
  await expect(bar).toBeVisible();
  await expect(page.getByTestId("library-audiobar-sub")).toHaveText("Teil 1 von 3");
  const seek = page.getByTestId("library-audiobar-seek");
  // Gesamtzeit über alle Teile: 60 s.
  await expect(seek).toHaveAttribute("max", "60");
  // Teilwahl: Liste der Teile, Klick springt an den Anfang des Teils.
  await page.getByTestId("library-audiobar-parts").click();
  const items = page.getByTestId("library-parts-item");
  await expect(items).toHaveCount(3);
  await page.screenshot({ path: shot("hoerleiste-teilwahl-1440.png") });
  await items.nth(1).click();
  await expect(page.getByTestId("library-audiobar-sub")).toHaveText("Teil 2 von 3");
  await expect(seek).toHaveValue(/^(10|11)$/);
  // +30 s von 10 s: 40 s liegen schon im dritten Teil.
  await page.getByTestId("library-audiobar-forward").click();
  await expect(page.getByTestId("library-audiobar-sub")).toHaveText("Teil 3 von 3");
  await expect(seek).toHaveValue(/^(40|41)$/);
  // −30 s zurück über die Grenze: 10 s = Anfang des zweiten Teils.
  await page.getByTestId("library-audiobar-back").click();
  await expect(page.getByTestId("library-audiobar-sub")).toHaveText("Teil 2 von 3");
  await expect(seek).toHaveValue(/^(10|11)$/);
  // Suchleiste über alle Teile.
  await seekTo(page, 55);
  await expect(page.getByTestId("library-audiobar-sub")).toHaveText("Teil 3 von 3");
  await expect(seek).toHaveValue(/^(55|56)$/);
  // Gesicherte Stelle: Gesamt-ms im Fortschritt `audio:<buch>`.
  await expect
    .poll(() =>
      page.evaluate(() => {
        const raw = window.localStorage.getItem("lva.ui.progress.audio:book_a");
        return raw ? Math.round((JSON.parse(raw).offset as number) / 1000) : null;
      }),
    )
    .toBeGreaterThanOrEqual(54);
  const saved = await page.evaluate(() =>
    JSON.parse(window.localStorage.getItem("lva.ui.progress.audio:book_a") ?? "{}"),
  );
  expect(saved.length).toBe(60_000);
  expect(saved.unit).toBe("ms");
});

test("Hörleiste: fehlende Dauern werden ermittelt und am Buch gesichert", async ({ page }) => {
  await serveAudio(page, { "teil_001.wav": 4, "teil_002.wav": 6 });
  await addBooks(page, [
    baseBook("book_d", "Der Prozess", {
      ...multiAudio("book_d", [track(1, "Eins", null), track(2, "Zwei", null)]),
    }),
  ]);
  await page.goto("/");
  await page
    .getByTestId("library-card")
    .filter({ hasText: "Der Prozess" })
    .getByTestId("library-play")
    .click();
  await expect(page.getByTestId("library-audiobar-seek")).toHaveAttribute("max", "10");
  await expect
    .poll(async () => {
      const saves = await calls(page, "library_save");
      const withDurations = saves
        .map((a) => a.book as { audio?: { tracks?: { duration_ms: number | null }[] } })
        .find((b) => b.audio?.tracks?.every((t) => t.duration_ms));
      return withDurations?.audio?.tracks?.map((t) => t.duration_ms);
    })
    .toEqual([4000, 6000]);
});

/** Text mit zwölf langen Absätzen und Zeitachse (Absatz k beginnt bei k × 2,5 s). */
const followText = () => {
  const paragraphs = Array.from(
    { length: 12 },
    (_, k) =>
      `Absatz ${k + 1}: ${"Der Text läuft hier ein gutes Stück weiter, damit die Lesefläche scrollen muss. ".repeat(3).trim()}`,
  );
  const prefix = "# Der Prozess\n\nvon Franz Kafka\n\n";
  let text = prefix;
  const sync: { chars: number; ms: number }[] = [];
  paragraphs.forEach((p, k) => {
    if (k > 0) text += "\n\n";
    sync.push({ chars: text.length, ms: k * 2500 });
    text += p;
  });
  return { text, sync, prefix };
};

const mitlesenBook = (withSync: boolean): Extra => {
  const { sync } = followText();
  return baseBook("book_m", "Der Prozess", {
    authors: ["Franz Kafka"],
    text: { page_id: "page_m", origin: withSync ? "transcript" : "document", source_name: null },
    ...multiAudio(
      "book_m",
      [track(1, "Teil 1", 10_000), track(2, "Teil 2", 20_000)],
      withSync ? sync : [],
    ),
  });
};

const mitlesenSetup = async (page: Page, withSync = true) => {
  const { text } = followText();
  await serveAudio(page, { "teil_001.wav": 10, "teil_002.wav": 20 });
  await addBooks(page, [mitlesenBook(withSync)]);
  await page.addInitScript((t) => {
    (window as unknown as { __pageText: Record<string, string> }).__pageText["page_m"] = t;
  }, text);
};

const openDetail = (page: Page) =>
  page.getByRole("button", { name: "„Der Prozess“: Details öffnen" }).click();

const openFollow = async (page: Page) => {
  await openDetail(page);
  await page.getByTestId("library-detail-listen-follow").click();
  await expect(page.getByTestId("library-follow")).toBeVisible();
};

const activeText = (page: Page) => page.locator(".library-follow__p--now").first().innerText();

test("Mitlesen: der gehörte Absatz ist hervorgehoben, Klick springt, gemeinsame Position", async ({
  page,
}) => {
  await mitlesenSetup(page);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await openFollow(page);
  expect(
    await page.evaluate(() => window.localStorage.getItem("lva.ui.library.followText")),
  ).toBe("on");
  // Ab 1024 px als Bereich über der Leiste (kein Vollbild).
  const player = page.getByTestId("library-player");
  expect((await player.boundingBox())!.height).toBeLessThan(700);
  await expect(page.locator(".library-follow__p--now")).toHaveCount(1);
  await expect.poll(() => activeText(page)).toMatch(/^Absatz 1:/);
  // 17 s liegen im Absatz 7 (Beginn 15 s).
  const seek = page.getByTestId("library-audiobar-seek");
  await seekTo(page, 17);
  await expect.poll(() => activeText(page)).toMatch(/^Absatz 7:/);
  await expect(page.locator(".library-follow__p--now")).toBeInViewport();
  // Klick auf Absatz 3 (Beginn 5 s) springt im Audio dorthin.
  await page.locator(".library-follow__p", { hasText: /^Absatz 3:/ }).dispatchEvent("click");
  await expect(seek).toHaveValue(/^(5|6)$/);
  await expect.poll(() => activeText(page)).toMatch(/^Absatz 3:/);
  // Gemeinsame Position: der Textfortschritt steht am Beginn von Absatz 3.
  const { text, sync } = followText();
  // Beide Grenzen gemeinsam abwarten: der alte Stand aus Absatz 7 erfüllt
  // die Untergrenze bereits, bevor seeked die neue Stelle gesichert hat.
  await expect
    .poll(async () => {
      const offset = await page.evaluate(() => {
        const raw = window.localStorage.getItem("lva.ui.progress.text:page_m:original");
        return raw ? (JSON.parse(raw).offset as number) : null;
      });
      return offset !== null && offset >= sync[2].chars - 2 && offset < sync[3].chars;
    })
    .toBe(true);
  expect(
    await page.evaluate(() => window.localStorage.getItem("lva.ui.tts.resume.page_m:original")),
  ).not.toBeNull();
  expect(text.length).toBeGreaterThan(sync[11].chars);
  // Genaue Zeitachse: keine „ungefähr“-Kennzeichnung.
  await expect(page.getByTestId("library-follow-approx")).toHaveCount(0);
  await page.screenshot({ path: shot("mitlesen-1440-hell.png") });
});

test("Mitlesen ohne Transkript: der Live-Abgleich setzt die Stelle genau", async ({ page }) => {
  await mitlesenSetup(page, false);
  const { sync } = followText();
  // Gesprochen wird langsamer als geschätzt: Absatz k beginnt bei k × 1 s
  // (anteilig wären es k × 2,5 s). Das Fenster liefert die Stützpunkte.
  await page.addInitScript((points) => {
    (window as unknown as { __liveWindow: (a: { fromMs: number; lenMs: number }) => unknown }).__liveWindow = (
      a,
    ) => ({
      points: points.filter((p) => p.ms >= a.fromMs && p.ms < a.fromMs + a.lenMs),
      inserts: [],
      coverage: 0.95,
      next_hint: null,
      from_ms: a.fromMs,
      to_ms: Math.min(a.fromMs + a.lenMs, 30_000),
    });
  }, sync.map((p, k) => ({ chars: p.chars, ms: k * 1000 })));
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await openFollow(page);
  // Ohne Abgleich erst „ungefähr“, mit Abgleich nicht mehr.
  await expect
    .poll(() =>
      page.evaluate(
        () =>
          (window as unknown as { __calls: [string, Record<string, unknown>][] }).__calls.filter(
            ([c]) => c === "audiosync_window",
          ).length,
      ),
    )
    .toBeGreaterThan(0);
  await expect(page.getByTestId("library-follow-approx")).toHaveCount(0);
  const call = await page.evaluate(
    () =>
      (window as unknown as { __calls: [string, Record<string, unknown>][] }).__calls.find(
        ([c]) => c === "audiosync_window",
      )![1],
  );
  expect(call.bookId).toBe("book_m");
  expect(call.fromMs).toBeLessThan(2000);
  // 5,5 s: nach Live-Abgleich Absatz 6 (Beginn 5 s), geschätzt wäre es Absatz 3.
  // Anhalten, sonst läuft die Zeit (Absatz je Sekunde) weiter.
  await page.getByTestId("library-audiobar-toggle").click();
  await expect(page.getByTestId("library-audiobar-toggle")).toHaveAccessibleName("Abspielen");
  await seekTo(page, 5);
  await expect.poll(() => activeText(page)).toMatch(/^Absatz 6:/);
});

for (const durations of ["bekannt", "unbekannt"] as const)
  test(`„Hören und mitlesen“ startet an der gelesenen Stelle (Dauern ${durations})`, async ({
    page,
  }) => {
    const { text, sync } = followText();
    await serveAudio(page, { "teil_001.wav": 10, "teil_002.wav": 20 });
    const known = durations === "bekannt";
    await addBooks(page, [
      baseBook("book_m", "Der Prozess", {
        authors: ["Franz Kafka"],
        text: { page_id: "page_m", origin: "transcript", source_name: null },
        ...multiAudio(
          "book_m",
          [track(1, "Teil 1", known ? 10_000 : null), track(2, "Teil 2", known ? 20_000 : null)],
          sync,
        ),
      }),
    ]);
    // Zuletzt gelesen: Absatz 7 (Beginn 15 s); gehört wurde vorher nur bis 2 s.
    await page.addInitScript(
      ([t, at]) => {
        const w = window as unknown as { __pageText: Record<string, string> };
        w.__pageText["page_m"] = t as string;
        if (sessionStorage.getItem("seeded")) return;
        sessionStorage.setItem("seeded", "1");
        const now = Date.now();
        localStorage.setItem(
          "lva.ui.progress.audio:book_m",
          JSON.stringify({ offset: 2000, length: 30_000, heard: [], read: [], updated: now - 60_000, unit: "ms" }),
        );
        localStorage.setItem(
          "lva.ui.progress.text:page_m:original",
          JSON.stringify({ offset: (at as number) + 5, length: (t as string).length, heard: [], read: [], updated: now - 1000 }),
        );
      },
      [text, sync[6].chars] as const,
    );
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto("/");
    await openDetail(page);
    await page.getByTestId("library-detail-listen-follow").click();
    await expect(page.getByTestId("library-follow")).toBeVisible();
    await expect.poll(() => activeText(page)).toMatch(/^Absatz 7:/);
    await expect
      .poll(async () => Number(await page.getByTestId("library-audiobar-seek").inputValue()))
      .toBeGreaterThanOrEqual(15);
  });

const liveCalls = (page: Page, cmd: string) =>
  page.evaluate(
    (c) =>
      (window as unknown as { __calls: [string, Record<string, unknown>][] }).__calls
        .filter(([n]) => n === c)
        .map(([, a]) => a),
    cmd,
  );

const pause = async (page: Page) => {
  const toggle = page.getByTestId("library-audiobar-toggle");
  // Erst laufen lassen (Autoplay), dann anhalten: sonst läuft die Zeit weiter.
  await expect(toggle).toHaveAccessibleName("Pause");
  await toggle.click();
  await expect(toggle).toHaveAccessibleName("Abspielen");
};

test("Textzeile über der Hörleiste: ruhiger Abschnitt, gehörter Satz markiert, Klick öffnet Mitlesen", async ({ page }) => {
  await mitlesenSetup(page);
  await page.addInitScript(() => localStorage.setItem("lva.ui.library.followText", JSON.stringify("off")));
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await page
    .getByTestId("library-card")
    .filter({ hasText: "Der Prozess" })
    .getByTestId("library-play")
    .click();
  const line = page.getByTestId("library-audiobar-line");
  const now = page.getByTestId("library-audiobar-now");
  await expect(line).toBeVisible();
  await pause(page);
  // 15 s: Beginn von Absatz 7 – der Abschnitt zeigt mehr als den einen Satz.
  await seekTo(page, 15);
  await expect(now).toHaveText(/^Absatz 7: Der Text läuft hier.*muss\.$/);
  const passage = page.getByTestId("library-audiobar-passage");
  const before = await passage.innerText();
  expect(before.length).toBeGreaterThan((await now.innerText()).length + 40);
  // Zwei Zeilen, feste Höhe: die Leiste springt nicht.
  const h = (await line.boundingBox())!.height;
  expect(h).toBeGreaterThanOrEqual(44);
  // Weiterhören innerhalb des Abschnitts: der Text bleibt stehen, nur die
  // Markierung wandert (kein Umblättern im Halbsatztakt).
  // Einen normalen Zeitfortschritt melden, ohne seeking und ohne Abhängigkeit
  // von der Echtzeit-Wiedergabe im parallelen Chromium-Lauf. Teil 2: 6 s = 16 s.
  const audio = page.locator('[data-testid="library-audiobar"] audio');
  await expect.poll(() => audio.evaluate((el: HTMLAudioElement) => !el.seeking)).toBe(true);
  await audio.evaluate((el: HTMLAudioElement) => {
    Object.defineProperty(el, "currentTime", { configurable: true, value: 6 });
    try {
      el.dispatchEvent(new Event("timeupdate"));
    } finally {
      delete (el as unknown as { currentTime?: number }).currentTime;
    }
  });
  await expect(now).toHaveText(/^Der Text läuft hier/);
  expect(await passage.innerText()).toBe(before);
  expect((await line.boundingBox())!.height).toBe(h);
  await expect(page.locator(".library-audiobar__done")).toHaveCount(1);
  // Sprung: die Anzeige folgt sofort; 17 s ist der dritte Satz.
  await seekTo(page, 17);
  await expect(now).toHaveText(/^Der Text läuft hier.*muss\.$/);
  await expect(line).not.toContainText("Absatz 7");
  // Genaue Zeitachse: kein „≈“.
  await expect(page.getByTestId("library-audiobar-line-approx")).toHaveCount(0);
  // Der gehörte Satz ist vollständig sichtbar.
  const visible = await now.evaluate((el) => {
    const clip = el.closest(".library-audiobar__clip") as HTMLElement;
    const a = el.getBoundingClientRect();
    const b = clip.getBoundingClientRect();
    return a.top >= b.top - 1 && a.bottom <= b.bottom + 1;
  });
  expect(visible).toBe(true);
  await line.click();
  await expect(page.getByTestId("library-follow")).toBeVisible();
  await expect(line).toHaveCount(0);
});

test("Textzeile: ohne Abgleich ein Hinweis statt geschätztem Text", async ({ page }) => {
  await mitlesenSetup(page, false);
  // Das Erkennen dauert: bis dahin ist die Stelle nur geschätzt.
  await page.addInitScript(() => {
    (window as unknown as { __liveWindow: () => Promise<unknown> }).__liveWindow = () =>
      new Promise(() => {});
  });
  await page.addInitScript(() => localStorage.setItem("lva.ui.library.followText", JSON.stringify("off")));
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await page
    .getByTestId("library-card")
    .filter({ hasText: "Der Prozess" })
    .getByTestId("library-play")
    .click();
  const line = page.getByTestId("library-audiobar-line");
  await expect(line).toContainText("Stelle wird mit dem Text abgeglichen");
  await expect(line).not.toContainText("Absatz");
  if (process.env.LV_SHOT_DIR) {
    await page.waitForTimeout(300);
    await page.screenshot({ path: shot("textzeile-1440-hell-abgleich.png") });
  }
});

test("Textzeile: Abschnitt steht still, Rücksprünge ohne Sprung erst nach 1,5 s", async ({ page }) => {
  await page.goto("/");
  const r = await page.evaluate(async () => {
    const m = await import("/src/lib/library/passage.ts");
    const units = [0, 1, 2, 3, 4, 5].map((i) => ({ start: i * 50, end: i * 50 + 48 }));
    const go = (prev: unknown, chars: number, now: number, seek = false) =>
      m.stepPassage(prev as never, { para: 0, units, chars, budget: 160, seek, now });
    const a = go(null, 10, 0)!; // Abschnitt Einheit 0–2
    const b = go(a, 60, 100)!; // Einheit 1: gleicher Abschnitt
    const c = go(b, 110, 200)!; // Einheit 2: gleicher Abschnitt
    const d = go(c, 60, 300)!; // Zittern zurück: bleibt bei 2
    const e = go(d, 60, 1700)!; // 1,4 s später: noch immer 2
    const f = go(e, 60, 1900)!; // > 1,5 s: folgt
    const g = go(f, 160, 2000)!; // Abschnittsende: umblättern
    const h = go(g, 10, 2100, true)!; // echter Sprung: sofort
    const i = go(h, 60, 2200, true)!; // Sprung im Abschnitt: Text bleibt
    return {
      a: [a.from, a.units.length, a.cur],
      b: [b.from, b.cur, b.units === a.units],
      c: [c.from, c.cur, c.units === a.units],
      d: [d.cur, d.units === a.units],
      e: e.cur,
      f: f.cur,
      g: [g.from, g.cur],
      h: [h.from, h.cur],
      i: [i.from, i.cur],
    };
  });
  expect(r).toEqual({
    a: [0, 3, 0],
    b: [0, 1, true],
    c: [0, 2, true],
    d: [2, true],
    e: 2,
    f: 1,
    g: [3, 0],
    h: [0, 0],
    i: [0, 1],
  });
});

/** Vorschau Textzeile: lesbarer Beispieltext statt Wiederholungen. */
const zeileText = () => {
  const paras = [
    "Am Morgen lag Nebel über dem Fluss. Die Fähre wartete am Steg, und der Fährmann zählte leise die Münzen in seiner Hand. Niemand sprach. Erst als die Glocke vom Kirchturm schlug, löste er das Seil.",
    "Auf der anderen Seite stand eine Frau mit einem Koffer. Sie hob die Hand, als wolle sie grüßen, ließ sie dann aber wieder sinken. Der Fährmann kannte sie nicht. Trotzdem hatte er das Gefühl, dass sie schon lange auf ihn wartete.",
    "„Sie sind spät“, sagte sie, als das Boot anlegte. Er nickte nur. Der Nebel hatte sich inzwischen gelichtet, und die Sonne lag flach auf dem Wasser.",
  ];
  let text = "# Die Fähre\n\n";
  const sync: { chars: number; ms: number }[] = [];
  paras.forEach((p, k) => {
    if (k > 0) text += "\n\n";
    sync.push({ chars: text.length, ms: k * 10_000 });
    text += p;
  });
  return { text, sync };
};

for (const theme of ["hell", "dunkel"] as const)
  for (const width of [390, 1440])
    test(`vorschau textzeile ${theme} ${width}`, async ({ page }) => {
      test.skip(!process.env.LV_SHOT_DIR, "nur mit LV_SHOT_DIR");
      const { text, sync } = zeileText();
      await serveAudio(page, { "teil_001.wav": 10, "teil_002.wav": 20 });
      await addBooks(page, [
        baseBook("book_m", "Die Fähre", {
          authors: ["Beispieltext"],
          text: { page_id: "page_m", origin: "transcript", source_name: null },
          ...multiAudio("book_m", [track(1, "Teil 1", 10_000), track(2, "Teil 2", 20_000)], sync),
        }),
      ]);
      await page.addInitScript(
        ([t, dark]) => {
          const w = window as unknown as {
            __pageText: Record<string, string>;
            __settings: { theme: string };
          };
          w.__pageText["page_m"] = t as string;
          if (dark) w.__settings.theme = "dark";
          localStorage.setItem("lva.ui.library.followText", JSON.stringify("off"));
        },
        [text, theme === "dunkel"] as const,
      );
      await page.setViewportSize({ width, height: width < 800 ? 844 : 900 });
      await page.goto("/");
      await page
        .getByTestId("library-card")
        .filter({ hasText: "Die Fähre" })
        .getByTestId("library-play")
        .click();
      await pause(page);
      const now = page.getByTestId("library-audiobar-now");
      await seekTo(page, 11);
      await expect(now).toBeVisible();
      await page.waitForTimeout(400);
      await page.screenshot({ path: shot(`textzeile-${width}-${theme}-1.png`) });
      // Weiterhören: gleicher Abschnitt, Markierung auf dem nächsten Satz.
      await page.getByTestId("library-audiobar-toggle").click();
      await expect(now).toHaveText(/^Sie hob die Hand/, { timeout: 6000 });
      await pause(page);
      await page.waitForTimeout(300);
      await page.screenshot({ path: shot(`textzeile-${width}-${theme}-2.png`) });
      if (theme === "hell") {
        const ids = [
          "library-audiobar-line",
          "library-audiobar-back",
          "library-audiobar-toggle",
          "library-audiobar-forward",
          "library-audiobar-parts",
          "library-audiobar-follow",
          "library-audiobar-close",
        ];
        const rows: string[] = [];
        for (const id of ids) {
          const b = (await page.getByTestId(id).boundingBox())!;
          expect(b.width).toBeGreaterThanOrEqual(44);
          expect(b.height).toBeGreaterThanOrEqual(44);
          rows.push(`${id}\t${Math.round(b.width)}\t${Math.round(b.height)}`);
        }
        writeFileSync(
          shot(`touchziele-textzeile-${width}.txt`),
          `Element\tBreite px\tHöhe px (${width} px Fensterbreite)\n${rows.join("\n")}\n`,
        );
      }
    });

test("Mitlesen: der gehörte Satz ist hervorgehoben (ohne Umbruchwechsel)", async ({ page }) => {
  await mitlesenSetup(page);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await openFollow(page);
  await pause(page);
  await seekTo(page, 15);
  // Highlight-API im Einsatz (kein wandernder Span).
  await expect.poll(() => page.evaluate(() => CSS.highlights.has("follow-cur"))).toBe(true);
  const painted = () =>
    page.evaluate(() => {
      const h = CSS.highlights.get("follow-cur");
      if (!h) return null;
      return [...h].map((r) => (r as Range).toString()).join("");
    });
  await expect.poll(painted).toMatch(/^Absatz 7: Der Text läuft hier.*muss\.$/);
  const html = await page.locator(".library-follow__p--now").innerHTML();
  await seekTo(page, 17);
  await expect.poll(painted).toMatch(/^Der Text läuft hier.*muss\.$/);
  // Der Absatz selbst bleibt unverändert (kein wandernder Span).
  expect(await page.locator(".library-follow__p--now").innerHTML()).toBe(html);
});

test("Mitlesen: Text nur im Hörbuch steht farbig an seiner Stelle", async ({ page }) => {
  await mitlesenSetup(page, false);
  const { sync, text } = followText();
  await page.addInitScript(
    ([at, end]) => {
      (window as unknown as { __liveCache: unknown }).__liveCache = {
        text_key: "",
        points: [],
        inserts: [
          { at, start_ms: 4000, end_ms: 6000, text: "Kapitel drei, gelesen von Anna" },
          // Nach dem letzten Absatz (Abspann): hängt hinten an.
          { at: end, start_ms: 29_000, end_ms: 30_000, text: "Ende des Hörbuchs" },
        ],
        covered: [],
        anchors: [],
      };
    },
    [sync[2].chars + 9, text.length] as const,
  );
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await openFollow(page);
  await expect(page.getByTestId("library-follow-insert")).toHaveCount(2);
  await expect(
    page.locator(".library-follow__p", { hasText: /^Absatz 12:/ }).getByTestId("library-follow-insert"),
  ).toContainText("Ende des Hörbuchs");
  const ins = page.getByTestId("library-follow-insert").first();
  await expect(ins).toContainText("Kapitel drei, gelesen von Anna");
  await expect(ins).toHaveAttribute("title", "Nur im Hörbuch");
  // Im dritten Absatz, nach „Absatz 3:“.
  const para = page.locator(".library-follow__p", { hasText: /^Absatz 3:/ });
  expect(await para.textContent()).toMatch(/^Absatz 3:Nur im Hörbuch: Kapitel drei, gelesen von Anna Der Text/);
  const color = await ins.evaluate((el) => getComputedStyle(el).color);
  const plain = await para.evaluate((el) => getComputedStyle(el).color);
  expect(color).not.toBe(plain);
});

test("Mitlesen: Stelle von Hand korrigieren setzt den gehörten Satz", async ({ page }) => {
  await mitlesenSetup(page, false);
  const { sync } = followText();
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await openFollow(page);
  await pause(page);
  await seekTo(page, 6);
  await expect.poll(() => activeText(page)).toMatch(/^Absatz 3:/);
  await expect(page.getByTestId("library-follow-approx")).toBeVisible();
  await page.getByTestId("library-follow-correct").click();
  await expect(page.getByTestId("library-follow-correct-hint")).toBeVisible();
  await page.locator(".library-follow__p", { hasText: /^Absatz 9:/ }).dispatchEvent("click");
  await expect(page.getByTestId("library-follow-correct-hint")).toHaveCount(0);
  await expect.poll(() => activeText(page)).toMatch(/^Absatz 9:/);
  const [call] = await liveCalls(page, "audiosync_anchor");
  expect(call.bookId).toBe("book_m");
  expect(call.chars).toBe(sync[8].chars);
  expect(Math.abs((call.ms as number) - 6000)).toBeLessThan(1500);
  // Die Hörstelle bleibt, nur der Text folgt ihr jetzt genau.
  await expect(page.getByTestId("library-audiobar-seek")).toHaveValue("6");
  await expect(page.getByTestId("library-follow-approx")).toHaveCount(0);
});

test("„Hören und mitlesen“ ohne Transkript sucht die gelesene Stelle im Hörbuch", async ({ page }) => {
  await mitlesenSetup(page, false);
  const { text, sync } = followText();
  // Im Hörbuch: 4 s Vorspann, dann Absatz k bei 4 s + k × 2 s (anteilig
  // geschätzt läge Absatz 7 woanders).
  await page.addInitScript(
    ([points, t, at]) => {
      const w = window as unknown as {
        __liveWindow: (a: { fromMs: number; lenMs: number }) => unknown;
      };
      w.__liveWindow = (a) => ({
        points: (points as { chars: number; ms: number }[]).filter(
          (p) => p.ms >= a.fromMs && p.ms < a.fromMs + a.lenMs,
        ),
        inserts: [],
        coverage: 0.9,
        next_hint: null,
        from_ms: a.fromMs,
        to_ms: Math.min(a.fromMs + a.lenMs, 30_000),
      });
      if (sessionStorage.getItem("seeded")) return;
      sessionStorage.setItem("seeded", "1");
      localStorage.setItem(
        "lva.ui.progress.text:page_m:original",
        JSON.stringify({
          offset: at,
          length: (t as string).length,
          heard: [],
          read: [],
          updated: Date.now() - 1000,
        }),
      );
    },
    [sync.map((p, k) => ({ chars: p.chars, ms: 4000 + k * 2000 })), text, sync[6].chars] as const,
  );
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await openDetail(page);
    await page.getByTestId("library-detail-listen-follow").click();
  await expect(page.getByTestId("library-follow")).toBeVisible();
  // Absatz 7 beginnt im Hörbuch bei 16 s.
  await expect
    .poll(async () => Number(await page.getByTestId("library-audiobar-seek").inputValue()))
    .toBeGreaterThanOrEqual(16);
  expect(Number(await page.getByTestId("library-audiobar-seek").inputValue())).toBeLessThanOrEqual(17);
  await expect.poll(() => activeText(page)).toMatch(/^Absatz 7:/);
  const calls = await liveCalls(page, "audiosync_window");
  expect(calls[0].lenMs).toBe(15_000);
  expect(calls[0].hintChars).toBe(sync[6].chars);
});

for (const theme of ["hell", "dunkel"] as const)
  for (const width of [390, 1440])
    test(`vorschau mitlesen-sync ${theme} ${width}`, async ({ page }) => {
      test.skip(!process.env.LV_SHOT_DIR, "nur mit LV_SHOT_DIR");
      await mitlesenSetup(page, false);
      const { sync } = followText();
      await page.addInitScript(
        ([at, dark]) => {
          const w = window as unknown as {
            __liveCache: unknown;
            __settings: { theme: string };
            __liveWindow: (a: { fromMs: number; lenMs: number }) => unknown;
          };
          if (dark) w.__settings.theme = "dark";
          w.__liveCache = {
            text_key: "",
            points: [],
            inserts: [{ at, start_ms: 13_000, end_ms: 15_000, text: "Ende des dritten Kapitels" }],
            covered: [{ from_ms: 0, to_ms: 30_000 }],
            anchors: [],
          };
        },
        [sync[5].chars + 9, theme === "dunkel"] as const,
      );
      await page.setViewportSize({ width, height: width < 800 ? 844 : 900 });
      await page.goto("/");
      await page
        .getByTestId("library-card")
        .filter({ hasText: "Der Prozess" })
        .getByTestId("library-play")
        .click();
      await pause(page);
      await seekTo(page, 16);
      await page.getByTestId("library-audiobar-follow").click();
      await expect(page.getByTestId("library-follow")).toBeVisible();
      await page.waitForTimeout(600);
      await page.screenshot({ path: shot(`mitlesen-satz-${width}-${theme}.png`) });
      await page.getByTestId("library-follow-correct").click();
      await page.waitForTimeout(200);
      await page.screenshot({ path: shot(`mitlesen-korrektur-${width}-${theme}.png`) });
      await page.getByTestId("library-follow-close").click();
      await expect(page.getByTestId("library-audiobar-line")).toBeVisible();
      await page.waitForTimeout(300);
      await page.screenshot({ path: shot(`satzzeile-${width}-${theme}.png`) });
      // Touchziele ≥ 44 px (Beleg touchziele.txt, nur hell).
      const lineBox = (await page.getByTestId("library-audiobar-line").boundingBox())!;
      const sentenceCut = await page
        .locator(".library-audiobar__sentence")
        .evaluate((el) => el.scrollHeight > el.clientHeight + 1);
      expect(sentenceCut).toBe(false);
      await page.getByTestId("library-audiobar-line").click();
      await expect(page.getByTestId("library-follow")).toBeVisible();
      const ids = [
        "library-follow-correct",
        "library-follow-close",
        "library-audiobar-toggle",
        "library-audiobar-follow",
        "library-audiobar-close",
      ];
      const rows = [`library-audiobar-line\t${Math.round(lineBox.width)}\t${Math.round(lineBox.height)}`];
      expect(lineBox.height).toBeGreaterThanOrEqual(44);
      for (const id of ids) {
        const b = (await page.getByTestId(id).boundingBox())!;
        expect(b.width).toBeGreaterThanOrEqual(44);
        expect(b.height).toBeGreaterThanOrEqual(44);
        rows.push(`${id}\t${Math.round(b.width)}\t${Math.round(b.height)}`);
      }
      if (theme === "hell")
        writeFileSync(
          shot(`touchziele-${width}.txt`),
          `Element\tBreite px\tHöhe px (${width} px Fensterbreite)\n${rows.join("\n")}\n`,
        );
    });

test("Mitlesen ohne Erkennungsmodell bleibt bei der Schätzung", async ({ page }) => {
  await mitlesenSetup(page, false);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await openFollow(page);
  await expect(page.getByTestId("library-follow-approx")).toBeVisible();
  await seekTo(page, 6);
  // anteilig: 6 s von 30 s = 20 % des Texts.
  await expect.poll(() => activeText(page)).toMatch(/^Absatz 3:/);
});

test("Mitlesen im dunklen Erscheinungsbild (1440 px)", async ({ page }) => {
  await mitlesenSetup(page);
  await page.addInitScript(() => {
    (window as unknown as { __settings: { theme: string } }).__settings.theme = "dark";
  });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await openFollow(page);
  await seekTo(page, 17);
  await expect.poll(() => activeText(page)).toMatch(/^Absatz 7:/);
  await page.waitForTimeout(400);
  await page.screenshot({ path: shot("mitlesen-1440-dunkel.png") });
});

test("Mitlesen bei 390 px: Vollbild-Blatt mit bedienbarer Leiste, Trefferflächen ≥ 44 px", async ({
  page,
}) => {
  await mitlesenSetup(page);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/");
  await openFollow(page);
  await seekTo(page, 17);
  await expect.poll(() => activeText(page)).toMatch(/^Absatz 7:/);
  // Das Blatt füllt das Fenster, die Hörleiste bleibt unten sichtbar.
  const sheet = (await page.getByTestId("library-player").boundingBox())!;
  expect(sheet.height).toBeGreaterThan(800);
  const bar = (await page.getByTestId("library-audiobar").boundingBox())!;
  expect(bar.y + bar.height).toBeLessThanOrEqual(844 + 1);
  for (const id of [
    "library-audiobar-toggle",
    "library-audiobar-back",
    "library-audiobar-forward",
    "library-audiobar-parts",
    "library-audiobar-follow",
    "library-audiobar-close",
    "library-follow-close",
  ]) {
    const box = (await page.getByTestId(id).boundingBox())!;
    expect(box.width, id).toBeGreaterThanOrEqual(44);
    expect(box.height, id).toBeGreaterThanOrEqual(44);
  }
  // Titel und Teil-Angabe: eigene Zeile, kaum gekürzt, „Teil 1 von 2“ in einer Zeile.
  const title = (await page.locator(".library-audiobar .library-title").boundingBox())!;
  expect(title.width).toBeGreaterThan(200);
  const sub = (await page.getByTestId("library-audiobar-sub").boundingBox())!;
  expect(sub.height).toBeLessThanOrEqual(20);
  expect(sub.width).toBeGreaterThan(60);
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  expect(overflow).toBeLessThanOrEqual(0);
  // Keine doppelten Scrollleisten: nur die Lesefläche scrollt im Blatt.
  const scrollers = await page.evaluate(() =>
    [...document.querySelectorAll(".library-player *")]
      .filter((el) => {
        const o = getComputedStyle(el).overflowY;
        return (o === "auto" || o === "scroll") && el.scrollHeight > el.clientHeight + 1;
      })
      .map((el) => el.className),
  );
  expect(scrollers).toEqual(["library-follow__text"]);
  await page.waitForTimeout(400);
  await page.screenshot({ path: shot("mitlesen-390.png") });
  // Schließen der Lesefläche: zurück zur Leiste.
  await page.getByTestId("library-follow-close").click();
  await expect(page.getByTestId("library-follow")).toHaveCount(0);
  expect(
    await page.evaluate(() => window.localStorage.getItem("lva.ui.library.followText")),
  ).toBe("off");
});

test("Mitlesen: Scrollen des Nutzers pausiert das Mitscrollen, danach „Zur aktuellen Stelle“", async ({
  page,
}) => {
  await mitlesenSetup(page);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await openFollow(page);
  const seek = page.getByTestId("library-audiobar-seek");
  // Ohne Eingriff scrollt die Lesefläche zum gehörten Absatz.
  await seekTo(page, 27);
  await expect.poll(() => activeText(page)).toMatch(/^Absatz 11:/);
  await expect(page.locator(".library-follow__p--now")).toBeInViewport({ ratio: 0.9 });
  // Der Nutzer scrollt nach oben: das Hören läuft an eine andere Stelle,
  // die Fläche folgt nicht.
  const text = page.getByTestId("library-follow-text");
  // Das sanfte Mitscrollen erst auslaufen lassen: „im Bild“ ist der Absatz schon
  // vor dem Ende der Fahrt, und ein Setzen von scrollTop mitten in der Fahrt hält
  // Chromium nicht zuverlässig auf (blieb bei 12 bis 19 px stehen).
  await expect
    .poll(async () => {
      const a = await text.evaluate((el) => el.scrollTop);
      await page.waitForTimeout(100);
      return a === (await text.evaluate((el) => el.scrollTop));
    })
    .toBe(true);
  await text.dispatchEvent("wheel", { deltaY: -200 });
  await text.evaluate((el) => (el.scrollTop = 0));
  await seekTo(page, 5);
  await expect.poll(() => activeText(page)).toMatch(/^Absatz 3:/);
  await page.waitForTimeout(600);
  expect(await text.evaluate((el) => el.scrollTop)).toBe(0);
  await expect(page.getByTestId("library-follow-now")).toHaveCount(0);
  // Nach 5 s erscheint der Weg zurück.
  await expect(page.getByTestId("library-follow-now")).toBeVisible({ timeout: 8000 });
  await seekTo(page, 27);
  await expect.poll(() => activeText(page)).toMatch(/^Absatz 11:/);
  expect(await text.evaluate((el) => el.scrollTop)).toBe(0);
  await page.getByTestId("library-follow-now").dispatchEvent("click");
  await expect(page.locator(".library-follow__p--now")).toBeInViewport({ ratio: 0.9 });
  await expect(page.getByTestId("library-follow-now")).toHaveCount(0);
});

test("Mitlesen ohne Zeitachse (EPUB-Text + Hörbuch): anteilig und als „ungefähr“ gekennzeichnet", async ({
  page,
}) => {
  await mitlesenSetup(page, false);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await openFollow(page);
  await expect(page.getByTestId("library-follow-approx")).toBeVisible();
  const { text } = followText();
  // Absatz 7 beginnt bei etwa 55 % des Textes → etwa 16–17 s von 30 s.
  const start = text.indexOf("Absatz 7:");
  const expected = (start / text.length) * 30;
  await page.locator(".library-follow__p", { hasText: /^Absatz 7:/ }).dispatchEvent("click");
  await expect
    .poll(async () => Math.abs(Number(await page.getByTestId("library-audiobar-seek").inputValue()) - expected))
    .toBeLessThanOrEqual(1.5);
});

// lva#1208/#1209: Die Satz-Zeitleiste ersetzt die anteilige Schätzung. Absatz 7
// steht hier bewusst bei 25 s (anteilig wären es etwa 16 s).
const withTimeline = async (page: Page) => {
  const { text } = followText();
  const starts = Array.from({ length: 12 }, (_, k) =>
    text.indexOf(`Absatz ${k + 1}:`),
  );
  const entries = starts.map((start, k) => ({
    chapter: 0,
    sentence: k,
    start_ms: k < 6 ? k * 2000 : 25_000 + (k - 6) * 800,
    end_ms: k < 6 ? k * 2000 + 1900 : 25_000 + (k - 6) * 800 + 700,
    text_start: start,
    text_end: start + 8,
  }));
  await page.addInitScript((rows) => {
    const w = window as unknown as {
      __TAURI_INTERNALS__: {
        invoke: (cmd: string, args?: unknown) => Promise<unknown>;
      };
      __timelineCalls?: unknown[];
    };
    const original = w.__TAURI_INTERNALS__.invoke;
    w.__timelineCalls = [];
    w.__TAURI_INTERNALS__.invoke = async (cmd: string, args?: unknown) => {
      if (cmd === "library_timeline") {
        w.__timelineCalls!.push(args);
        return { page_id: "page_m", fallback: false, entries: rows };
      }
      return original(cmd, args);
    };
  }, entries);
};

test("Mitlesen mit Satz-Zeitleiste: Klick springt an die genaue Satzzeit, keine Schätzung", async ({
  page,
}) => {
  await mitlesenSetup(page, false);
  await withTimeline(page);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await openFollow(page);
  await page
    .locator(".library-follow__p", { hasText: /^Absatz 7:/ })
    .dispatchEvent("click");
  const seek = page.getByTestId("library-audiobar-seek");
  await expect
    .poll(async () => Math.abs(Number(await seek.inputValue()) - 25))
    .toBeLessThanOrEqual(1);
  await expect(page.getByTestId("library-follow-approx")).toBeHidden();
  await expect.poll(() => activeText(page)).toMatch(/^Absatz 7:/);
  expect(
    await page.evaluate(
      () =>
        (window as unknown as { __timelineCalls: unknown[] }).__timelineCalls
          .length,
    ),
  ).toBeGreaterThan(0);
});

test("Wechsel Lesen → Hören mit Satz-Zeitleiste: Start an der gelesenen Satzstelle", async ({
  page,
}) => {
  await mitlesenSetup(page, false);
  await withTimeline(page);
  const { text } = followText();
  const chars = text.indexOf("Absatz 8:");
  await page.addInitScript(
    ([length, offset]) => {
      window.localStorage.setItem(
        "lva.ui.progress.text:page_m:original",
        JSON.stringify({
          offset,
          length,
          heard: [],
          read: [],
          updated: Date.now(),
          unit: "chars",
        }),
      );
    },
    [text.length, chars] as const,
  );
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await openDetail(page);
  await page.getByTestId("library-detail-play").click();
  const seek = page.getByTestId("library-audiobar-seek");
  // Absatz 8 beginnt laut Zeitleiste bei 25,8 s, ohne Suche im Hörbuch.
  await expect
    .poll(async () => Math.abs(Number(await seek.inputValue()) - 25.8))
    .toBeLessThanOrEqual(1);
});

test("Gerätewechsel mit Satz-Zeitleiste: am iPhone Gehörtes wird am PC zur Lesestelle und umgekehrt", async ({
  page,
}) => {
  await mitlesenSetup(page, false);
  await withTimeline(page);
  const { text } = followText();
  const start9 = text.indexOf("Absatz 9:");
  const start4 = text.indexOf("Absatz 4:");
  // iPhone hat zuletzt gehört: Mitte von Absatz 9 (26,6–27,3 s).
  await page.addInitScript(
    ([length]) => {
      const now = Date.now();
      const put = (key: string, rec: object) =>
        window.localStorage.setItem(`lva.ui.progress.${key}`, JSON.stringify(rec));
      put("text:page_m:original", {
        offset: 0,
        length,
        heard: [],
        read: [],
        updated: now - 600_000,
        unit: "chars",
      });
      put("audio:book_m", {
        offset: 26_950,
        length: 30_000,
        heard: [],
        read: [],
        updated: now - 1000,
        unit: "ms",
      });
    },
    [text.length] as const,
  );
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const offsetOf = (key: string) =>
    page.evaluate(
      (k) =>
        JSON.parse(window.localStorage.getItem(`lva.ui.progress.${k}`) ?? "{}")
          .offset as number,
      key,
    );
  await expect
    .poll(() => offsetOf("text:page_m:original"), { timeout: 10_000 })
    .toBe(start9 + 4);
  // „Weiterlesen“ im Reader schlägt dieselbe Stelle auf.
  expect(
    await page.evaluate(() =>
      JSON.parse(
        window.localStorage.getItem("lva.ui.tts.resume.page_m:original") ??
          "{}",
      ),
    ),
  ).toEqual({ offset: start9 + 4, anchor: "" });
  // Danach am PC weitergelesen: der Hörstand folgt für das iPhone.
  await page.evaluate(
    ([offset, length]) => {
      const key = "lva.ui.progress.text:page_m:original";
      const rec = JSON.parse(window.localStorage.getItem(key) ?? "{}");
      window.localStorage.setItem(
        key,
        JSON.stringify({ ...rec, offset, length, updated: Date.now() + 5000 }),
      );
      window.dispatchEvent(
        new CustomEvent("lv-progress-changed", {
          detail: { key: "text:page_m:original" },
        }),
      );
    },
    [start4 + 2, text.length] as const,
  );
  // Absatz 4 liegt laut Zeitleiste bei 6,0–7,9 s.
  await expect
    .poll(() => offsetOf("audio:book_m"), { timeout: 10_000 })
    .toBe(6000 + Math.round((2 / 8) * 1900));
});

test("Satz-Zeitleiste lädt gespeicherte Handkorrekturen des Live-Abgleichs", async ({
  page,
}) => {
  await mitlesenSetup(page, false);
  await withTimeline(page);
  await page.addInitScript(() => {
    const w = window as unknown as {
      __TAURI_INTERNALS__: {
        invoke: (cmd: string, args?: unknown) => Promise<unknown>;
      };
      __audiosyncLoads?: number;
    };
    const original = w.__TAURI_INTERNALS__.invoke;
    w.__audiosyncLoads = 0;
    w.__TAURI_INTERNALS__.invoke = async (cmd: string, args?: unknown) => {
      if (cmd === "audiosync_load") w.__audiosyncLoads! += 1;
      return original(cmd, args);
    };
  });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await openFollow(page);
  await expect
    .poll(() =>
      page.evaluate(
        () =>
          (window as unknown as { __audiosyncLoads: number }).__audiosyncLoads,
      ),
    )
    .toBeGreaterThan(0);
});

const progressAtStart = async (page: Page, audioAge: number, textAge: number) => {
  const { text, sync } = followText();
  await page.addInitScript(
    ([length, chars, audioAgeMs, textAgeMs]) => {
      const now = Date.now();
      window.localStorage.setItem(
        "lva.ui.progress.audio:book_m",
        JSON.stringify({
          offset: 4000,
          length: 30000,
          heard: [],
          read: [],
          updated: now - audioAgeMs,
          unit: "ms",
        }),
      );
      window.localStorage.setItem(
        "lva.ui.progress.text:page_m:original",
        JSON.stringify({
          offset: chars,
          length,
          heard: [],
          read: [],
          updated: now - textAgeMs,
          unit: "chars",
        }),
      );
    },
    [text.length, sync[8].chars, audioAge, textAge] as const,
  );
};

test("Start der Hörleiste: ist der Textfortschritt neuer, startet das Audio an der abgebildeten Stelle", async ({
  page,
}) => {
  await mitlesenSetup(page);
  await progressAtStart(page, 60_000, 0);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await openDetail(page);
  // Ohne Mitlesen starten: die gemeinsame Position gilt trotzdem.
  await page.getByTestId("library-detail-play").click();
  await expect(page.getByTestId("library-audiobar")).toBeVisible();
  // Absatz 9 beginnt bei 20 s.
  const seek = page.getByTestId("library-audiobar-seek");
  await expect
    .poll(async () => Number(await seek.inputValue()))
    .toBeGreaterThanOrEqual(19);
  expect(Number(await seek.inputValue())).toBeLessThanOrEqual(21);
});

test("Start der Hörleiste: ist das Hören neuer, bleibt es bei der Hörstelle", async ({ page }) => {
  await mitlesenSetup(page);
  await progressAtStart(page, 0, 60_000);
  await page.goto("/");
  await openDetail(page);
  await page.getByTestId("library-detail-play").click();
  const seek = page.getByTestId("library-audiobar-seek");
  await expect
    .poll(async () => Number(await seek.inputValue()))
    .toBeGreaterThanOrEqual(3);
  expect(Number(await seek.inputValue())).toBeLessThanOrEqual(6);
});

test("Transkription je Teil: sind alle fertig, entstehen Text und Zeitachse mit Versatz, Hilfsaufnahmen verschwinden", async ({
  page,
}) => {
  await addBooks(page, [
    baseBook("book_t", "Das Schloss", {
      authors: ["Franz Kafka"],
      ...multiAudio("book_t", [
        track(1, "Eins", 10_000, "m21"),
        track(2, "Zwei", 20_000, "m22"),
        track(3, "Drei", null, "m23"),
      ]),
    }),
  ]);
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    w.__jobs.push("m21", "m22", "m23");
    for (const id of ["m21", "m22", "m23"]) w.__jobStatus[id] = "ready";
    w.__jobDuration["m23"] = 15_000;
    const seg = (i: number, text: string, from: number, to: number) => ({
      segment_index: i,
      text,
      start_ms: from,
      end_ms: to,
      channel: 0,
      speaker_index: null,
    });
    w.__segments["m21"] = [seg(0, "Eins.", 0, 1000), seg(1, "Zwei.", 5000, 6000)];
    w.__segments["m22"] = [seg(0, "Drei.", 0, 1000)];
    w.__segments["m23"] = [seg(0, "Vier.", 2000, 3000)];
  });
  await page.goto("/");
  await expect.poll(async () => (await calls(page, "page_state_save")).length).toBe(1);
  const stored = JSON.parse((await calls(page, "page_state_save"))[0].state as string) as {
    text: string;
  };
  const prefix = "# Das Schloss\n\nvon Franz Kafka\n\n";
  expect(stored.text).toBe(`${prefix}Eins.\n\nZwei.\n\nDrei.\n\nVier.`);
  const saves = await calls(page, "library_save");
  const book = saves[saves.length - 1].book as {
    text: { origin: string };
    audio: {
      sync: { chars: number; ms: number }[];
      tracks: { transcript_job: string | null; duration_ms: number | null }[];
    };
  };
  expect(book.text.origin).toBe("transcript");
  // Versatz = Summe der vorigen Teildauern: 0 / 10 s / 30 s (+ 2 s im dritten Teil).
  expect(book.audio.sync.map((p) => p.ms)).toEqual([0, 5000, 10_000, 32_000]);
  expect(book.audio.sync[0].chars).toBe(prefix.length);
  expect(book.audio.tracks.map((t) => t.transcript_job)).toEqual([null, null, null]);
  // Fehlende Teildauer aus der Hilfsaufnahme übernommen.
  expect(book.audio.tracks[2].duration_ms).toBe(15_000);
  await expect
    .poll(async () => (await calls(page, "meetings_delete")).map((a) => a.meetingId).sort())
    .toEqual(["m21", "m22", "m23"]);
});


const transcriptBook = (jobOnFirst: string | null = null): Extra =>
  baseBook("book_m", "Der Prozess", {
    authors: ["Franz Kafka"],
    text: { page_id: "page_m", origin: "transcript", source_name: null },
    ...multiAudio(
      "book_m",
      [track(1, "Teil 1", 10_000, jobOnFirst), track(2, "Teil 2", 20_000)],
      followText().sync,
    ),
  });

test("Anhängen an ein Buch mit Transkript: neue Teile bleiben ohne Transkriptionsauftrag", async ({
  page,
}) => {
  await addBooks(page, [transcriptBook()]);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const card = page.getByTestId("library-card").filter({ hasText: "Der Prozess" });
  await dragTo(page, await centerOf(page, card.locator(".library-card__open")), [
    "C:/Downloads/Prozess - Teil 3.mp3",
  ]);
  await page.getByTestId("library-drop-append").click();
  await expect.poll(async () => (await calls(page, "library_audio_import_tracks")).length).toBe(1);
  expect(await calls(page, "meetings_import_audiobook_part")).toHaveLength(0);
});

test("Ersetzen des Hörbuchs löscht Aufträge und die Transkript-Seite des alten Hörbuchs", async ({
  page,
}) => {
  await addBooks(page, [transcriptBook("m7")]);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const card = page.getByTestId("library-card").filter({ hasText: "Der Prozess" });
  await dragTo(page, await centerOf(page, card.locator(".library-card__open")), [
    "C:/Downloads/Prozess - Teil 1.mp3",
    "C:/Downloads/Prozess - Teil 2.mp3",
  ]);
  await page.getByTestId("library-drop-attach").click();
  await expect
    .poll(async () => (await calls(page, "meetings_delete")).map((a) => a.meetingId))
    .toEqual(["m7"]);
  await expect
    .poll(async () => (await calls(page, "pages_delete")).map((a) => a.id))
    .toEqual(["page_m"]);
});

test("Fertiges Transkript angehängter Teile ergänzt Text und Zeitachse am Ende", async ({
  page,
}) => {
  const { text, sync } = followText();
  await addBooks(page, [
    baseBook("book_m", "Der Prozess", {
      authors: ["Franz Kafka"],
      text: { page_id: "page_m", origin: "transcript", source_name: null },
      ...multiAudio(
        "book_m",
        [
          track(1, "Teil 1", 10_000),
          track(2, "Teil 2", 20_000),
          track(3, "Teil 3", 15_000, "m31"),
        ],
        sync,
      ),
    }),
  ]);
  await page.addInitScript(
    ([t]) => {
      const w = window as unknown as Record<string, any>;
      w.__pageText["page_m"] = t;
      w.__jobs.push("m31");
      w.__jobStatus["m31"] = "ready";
      w.__segments["m31"] = [
        { segment_index: 0, text: "Neu.", start_ms: 2000, end_ms: 3000, channel: 0, speaker_index: null },
      ];
    },
    [text],
  );
  await page.goto("/");
  await expect.poll(async () => (await calls(page, "page_state_save")).length).toBe(1);
  const stored = JSON.parse((await calls(page, "page_state_save"))[0].state as string) as {
    text: string;
  };
  expect(stored.text).toBe(`${text}\n\nNeu.`);
  const saves = await calls(page, "library_save");
  const book = saves[saves.length - 1].book as {
    text: { page_id: string; origin: string };
    audio: {
      sync: { chars: number; ms: number }[];
      tracks: { transcript_job: string | null }[];
    };
  };
  expect(book.text.page_id).toBe("page_m");
  // Versatz = bisherige Gesamtdauer 30 s, dazu 2 s im neuen Teil.
  expect(book.audio.sync).toHaveLength(sync.length + 1);
  expect(book.audio.sync[sync.length]).toEqual({ chars: text.length + 2, ms: 32_000 });
  expect(book.audio.tracks.map((t) => t.transcript_job)).toEqual([null, null, null]);
  await expect
    .poll(async () => (await calls(page, "meetings_delete")).map((a) => a.meetingId))
    .toEqual(["m31"]);
});

// Kurzbuch (lva#205): Karte in der Übersicht des Buchs.
test("die Produktseite zeigt das Kurzbuch mit Dauer und Anhören",async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__kidocs = [
      {
        id: "01KURZBUCH000000000000000001",
        title: "Kurzbuch – Ganzes Buch",
        template_id: "builtin:kurzbuch",
        template_title: "Kurzbuch",
        source: { kind: "book" },
        source_label: "Ganzes Buch",
        created_ms: 1,
        modified_ms: 1,
        words: 400,
        model: "ollama/x",
      },
    ];
    w.__docText = [
      "## Worum es geht", "", "Eine Ehe und ihre Folgen.", "",
      "## Für wen", "", "- Leser von Klassikern", "- Schulen", "- Alle", "",
      "## Pflicht: Die Ehe folgt der Konvention.", "", "Text. ".repeat(150), "",
      "## Folgen: Ein Brieffund verändert alles.", "", "Text. ".repeat(150), "",
      "## Fazit", "", "Ende.",
    ].join("\n");
  });
  await page.goto("/");
  await page.getByRole("button", { name: "„Effi Briest“: Details öffnen" }).click();
  const card = page.getByRole("region", { name: "Kurzbuch" });
  await expect(card).toContainText("2 Kernaussagen");
  await expect(card.getByRole("button", { name: "Anhören" })).toBeVisible();
  await page.screenshot({ path: "docs/vorschau/buch-ki-b7/05-app-bibliothek.png" });
});

test("ohne Kurzbuch bietet die Produktseite das Erstellen an", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "„Effi Briest“: Details öffnen" }).click();
  const card = page.getByRole("region", { name: "Kurzbuch" });
  await expect(card.getByRole("button", { name: "Kurzbuch erstellen" })).toBeVisible();
  // lva#217: Sprache vorher wählbar, vorbelegt mit der App-Sprache.
  await expect(card.getByRole("combobox", { name: "Sprache des Kurzbuchs" })).toBeVisible();
  await expect(card).toContainText("Deutsch");
});

// lva#217: Kurzbücher in mehreren Sprachen je Buch.
test("die Produktseite zeigt Kurzbücher je Sprache und bietet weitere an", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    const base = {
      template_id: "builtin:kurzbuch",
      template_title: "Kurzbuch",
      source: { kind: "book" },
      source_label: "Ganzes Buch",
      created_ms: 1,
      words: 400,
      model: "ollama/x",
    };
    w.__kidocs = [
      { ...base, id: "01KURZBUCHEN", title: "Kurzbuch – Ganzes Buch", modified_ms: 2, language: "en" },
      { ...base, id: "01KURZBUCHDE", title: "Kurzbuch – Ganzes Buch", modified_ms: 1, language: "de" },
    ];
    w.__docText = [
      "## Worum es geht", "", "Eine Ehe und ihre Folgen.", "",
      "## Für wen", "", "- Leser von Klassikern", "- Schulen", "- Alle", "",
      "## Pflicht: Die Ehe folgt der Konvention.", "", "Text. ".repeat(150), "",
      "## Folgen: Ein Brieffund verändert alles.", "", "Text. ".repeat(150), "",
      "## Fazit", "", "Ende.",
    ].join("\n");
  });
  await page.goto("/");
  await page.getByRole("button", { name: "„Effi Briest“: Details öffnen" }).click();
  const card = page.getByRole("region", { name: "Kurzbuch" });
  const langs = card.getByRole("group", { name: "Vorhandene Sprachen" });
  // Bevorzugt: die App-Sprache, auch wenn das englische neuer ist.
  await expect(langs.getByRole("button", { name: "Kurzbuch auf Deutsch zeigen" })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  await expect(card.getByRole("heading", { name: /Kurzbuch/ })).toContainText("Deutsch");
  await langs.getByRole("button", { name: "Kurzbuch auf English zeigen" }).click();
  await expect(card.getByRole("heading", { name: /Kurzbuch/ })).toContainText("English");
  await card.getByRole("button", { name: "Weitere Sprache" }).click();
  await expect(card.getByRole("combobox", { name: "Sprache des Kurzbuchs" })).toBeVisible();
  await expect(card.getByRole("button", { name: "Erstellen", exact: true })).toBeVisible();
  // Vorbelegt mit einer Sprache, die es noch nicht gibt.
  await expect(card.locator(".library-kurzbuch__lang-select")).toContainText("Français");
  await page.screenshot({ path: "docs/vorschau/kurzbuch-sprache/04-bibliothek-1440.png" });
  await page.setViewportSize({ width: 390, height: 844 });
  await card.scrollIntoViewIfNeeded();
  // Mobil alle Ziele der Karte mindestens 44 × 44 px (Codex).
  const targets = [
    ...(await card.getByRole("button").all()),
    card.locator(".app-select__control"),
  ];
  expect(targets.length).toBeGreaterThan(5);
  for (const target of targets) {
    const box = await target.boundingBox();
    const name = await target.evaluate((e) => (e.textContent ?? "").trim().slice(0, 30));
    expect(box?.height ?? 0, `Höhe von „${name}“`).toBeGreaterThanOrEqual(44);
    expect(box?.width ?? 0, `Breite von „${name}“`).toBeGreaterThanOrEqual(44);
  }
  await page.screenshot({ path: "docs/vorschau/kurzbuch-sprache/05-bibliothek-390.png" });
});
// ---------------------------------------------------------------------------
// lva#208: lange Einzeldatei in Abschnitten, Zusammenführen, Fortsetzen
// ---------------------------------------------------------------------------

const MIN = 60_000;

const sectionPart = (
  job: string,
  start_ms: number,
  end_ms: number | null,
  from_ms: number,
  to_ms: number | null,
) => ({ job, start_ms, end_ms, from_ms, to_ms });

const sectioned = (
  id: string,
  title: string,
  parts: ReturnType<typeof sectionPart>[],
  durationMs = 200_000,
): Extra =>
  baseBook(id, title, {
    authors: ["Franz Kafka"],
    ...multiAudio(id, [
      { ...track(1, "Das Schloss", durationMs, null), transcript_jobs: parts } as ReturnType<
        typeof track
      >,
    ]),
  });

const segmentOf = (i: number, text: string, from: number, to: number) => ({
  segment_index: i,
  text,
  start_ms: from,
  end_ms: to,
  channel: 0,
  speaker_index: null,
});

test("Lange Einzeldatei: bis zu vier Abschnitte, ein Hörbuch-Auftrag je Bereich", async ({
  page,
}) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__pick = "C:/hoerbuecher/Franz Kafka - Das Schloss.m4b";
    w.__audioDuration = 100 * 60_000;
  });
  await page.goto("/");
  await page.getByTestId("library-add").click();
  await page.getByTestId("library-add-pick").click();
  await page.getByTestId("library-add-transcribe").check();
  await page.getByTestId("library-add-submit").click();
  await expect
    .poll(async () => (await calls(page, "meetings_import_audiobook_part")).length)
    .toBe(4);
  const parts = await calls(page, "meetings_import_audiobook_part");
  const path = "C:/lib/x/audio/hoerbuch.mp3";
  expect(parts.every((p) => p.path === path)).toBe(true);
  // 100 min / 4 = 25 min je Abschnitt, 2 s Überlappung an inneren Grenzen.
  expect(parts.map((p) => p.startMs)).toEqual([0, 25 * MIN - 12_000, 50 * MIN - 12_000, 75 * MIN - 12_000]);
  expect(parts.map((p) => p.endMs)).toEqual([
    25 * MIN + 12_000,
    50 * MIN + 12_000,
    75 * MIN + 12_000,
    null,
  ]);
  // Der Kern kennt nur diese Art von Auftrag für Bibliotheks-Teile.
  expect(await calls(page, "meetings_import_file")).toHaveLength(0);
  await expect
    .poll(async () => {
      const saves = await calls(page, "library_save");
      const last = saves[saves.length - 1].book as {
        audio: { transcript_job: string | null; tracks?: { transcript_jobs?: unknown[] }[] };
      };
      return [last.audio.transcript_job, last.audio.tracks?.[0]?.transcript_jobs?.length];
    })
    .toEqual([null, 4]);
  // Das neue Buch öffnet sich; vier Abschnitte laufen gleichzeitig.
  await expect(page.getByText("Transkription 0 von 4 · 4 parallel").first()).toBeVisible();
  // Die Kurzbuch-Karte zeigt denselben Stand (Patrick 07.11.).
  await expect(page.getByTestId("kurzbuch-transcript-progress")).toContainText(
    "Transkription 0 von 4 · 4 parallel",
  );
});

test("Kurze Einzeldatei (30 min): ein Auftrag für die ganze Datei, kein Bereich", async ({
  page,
}) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__pick = "C:/hoerbuecher/Franz Kafka - Das Urteil.m4b";
    w.__audioDuration = 30 * 60_000;
  });
  await page.goto("/");
  await page.getByTestId("library-add").click();
  await page.getByTestId("library-add-pick").click();
  await page.getByTestId("library-add-transcribe").check();
  await page.getByTestId("library-add-submit").click();
  await expect
    .poll(async () => (await calls(page, "meetings_import_audiobook_part")).length)
    .toBe(1);
  const [only] = await calls(page, "meetings_import_audiobook_part");
  expect(only.startMs).toBeNull();
  expect(only.endMs).toBeNull();
});

test("Abschnitte fertig: Text und Zeitachse ohne doppelten Satz an der Naht", async ({ page }) => {
  await addBooks(page, [
    sectioned("book_s", "Das Schloss", [
      sectionPart("m41", 0, 102_000, 0, 100_000),
      sectionPart("m42", 98_000, 260_000, 100_000, null),
    ]),
  ]);
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    w.__jobs.push("m41", "m42");
    for (const id of ["m41", "m42"]) w.__jobStatus[id] = "ready";
    const seg = (i: number, text: string, from: number, to: number) => ({
      segment_index: i,
      text,
      start_ms: from,
      end_ms: to,
      channel: 0,
      speaker_index: null,
    });
    w.__segments["m41"] = [
      seg(0, "Erster Satz.", 0, 10_000),
      seg(1, "Zweiter Satz vor der Grenze.", 90_000, 99_000),
      seg(2, "Dritter Satz an der Grenze und danach.", 99_000, 102_000),
    ];
    // Relativ zu 98 s: der dritte Satz steht in beiden Abschnitten.
    w.__segments["m42"] = [
      seg(0, "Dritter Satz an der Grenze und danach.", 1_000, 4_000),
      seg(1, "Vierter Satz.", 5_000, 15_000),
    ];
  });
  await page.goto("/");
  await expect.poll(async () => (await calls(page, "page_state_save")).length).toBe(1);
  const stored = JSON.parse((await calls(page, "page_state_save"))[0].state as string) as {
    text: string;
  };
  const prefix = "# Das Schloss\n\nvon Franz Kafka\n\n";
  expect(stored.text).toBe(
    `${prefix}Erster Satz.\n\nZweiter Satz vor der Grenze. Dritter Satz an der Grenze und danach. Vierter Satz.`,
  );
  const saves = await calls(page, "library_save");
  const book = saves[saves.length - 1].book as {
    text: { origin: string };
    audio: {
      sync: { ms: number }[];
      tracks: { transcript_job: string | null; transcript_jobs: unknown[] }[];
    };
  };
  expect(book.text.origin).toBe("transcript");
  expect(book.audio.sync.map((p) => p.ms)).toEqual([0, 90_000]);
  expect(book.audio.tracks[0].transcript_job).toBeNull();
  expect(book.audio.tracks[0].transcript_jobs).toEqual([]);
  await expect
    .poll(async () => (await calls(page, "meetings_delete")).map((a) => a.meetingId).sort())
    .toEqual(["m41", "m42"]);
});

test("In Arbeit: Stand „12 von 36“ nennt, wie viele parallel laufen", async ({ page }) => {
  const ids = Array.from({ length: 36 }, (_, i) => `m${100 + i}`);
  await addBooks(page, [
    baseBook("book_big", "Rich Dad Poor Dad", {
      authors: ["Robert Kiyosaki"],
      ...multiAudio(
        "book_big",
        ids.map((id, i) => track(i + 1, `Track ${i + 1}`, 60_000, id)),
      ),
    }),
  ]);
  await page.addInitScript((ids) => {
    const w = window as unknown as Record<string, any>;
    w.__jobs.push(...ids);
    ids.forEach((id, i) => {
      w.__jobStatus[id] = i < 12 ? "ready" : i < 16 ? "processing" : "queued";
    });
  }, ids);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const card = page.getByTestId("library-card").filter({ hasText: "Rich Dad Poor Dad" });
  await expect(card).toContainText("Transkription 12 von 36 · 4 parallel");
});

for (const restart of [false, true]) {
  test(`Fortsetzen: nur der fehlgeschlagene Abschnitt wird ${restart ? "bei Ablehnung neu gestartet" : "am Cursor fortgesetzt"}`, async ({ page }) => {
    const parts = [
      sectionPart("m51", 0, 62_000, 0, 60_000),
      sectionPart("m52", 58_000, 122_000, 60_000, 120_000),
      sectionPart("m53", 118_000, 182_000, 120_000, 180_000),
      sectionPart("m54", 178_000, 300_000, 180_000, null),
    ];
    await addBooks(page, [sectioned("book_r", "Das Schloss", parts, 240_000)]);
    await page.addInitScript((restart) => {
      const w = window as unknown as Record<string, any>;
      w.__jobs.push("m51", "m52", "m53", "m54");
      w.__jobStatus["m51"] = "ready";
      w.__jobStatus["m52"] = "failed";
      w.__jobStatus["m53"] = "queued";
      w.__jobStatus["m54"] = "ready";
      if (restart) w.__continueError = "audio_missing";
    }, restart);
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto("/");
    await page.getByRole("button", { name: "„Das Schloss“: Details öffnen" }).click();
    const detail = page.getByTestId("library-detail");
    await detail.getByRole("tab", { name: "Fassungen" }).click();
    await expect(detail).toContainText("Transkription 2 von 4 · 1 fehlgeschlagen");
    await detail.getByRole("button", { name: "Fehlende Teile transkribieren" }).click();
    await expect.poll(() => calls(page, "meetings_continue")).toEqual([{ meetingId: "m52" }]);
    if (!restart) {
      expect(await calls(page, "meetings_import_audiobook_part")).toHaveLength(0);
      expect(await calls(page, "meetings_delete")).toHaveLength(0);
      expect(await calls(page, "library_save")).toHaveLength(0);
      return;
    }
    await expect
      .poll(async () => (await calls(page, "meetings_import_audiobook_part")).length)
      .toBe(1);
    const [restarted] = await calls(page, "meetings_import_audiobook_part");
    expect(restarted).toEqual({
      path: "C:/lib/book_r/audio/teil_001.wav",
      startMs: 58_000,
      endMs: 122_000,
    });
    await expect
      .poll(async () => {
        const saves = await calls(page, "library_save");
        const last = saves[saves.length - 1]?.book as {
          audio: { tracks: { transcript_jobs: { job: string }[] }[] };
        };
        return last?.audio.tracks[0].transcript_jobs.map((p) => p.job);
      })
      .toEqual(["m51", "m2", "m53", "m54"]);
    await expect
      .poll(async () => (await calls(page, "meetings_delete")).map((a) => a.meetingId))
      .toEqual(["m52"]);
  });

  // Patrick 07.11.: gescheiterte Transkription auf der Übersicht wiederholen,
  // Fortschritt der Transkription sichtbar.
  test(`Transkription unterbrochen: „Fortsetzen“ ${restart ? "startet bei Ablehnung nur Fehlendes neu" : "setzt vorhandene Aufträge fort"}`, async ({
    page,
  }) => {
    const parts = [
      sectionPart("m51", 0, 62_000, 0, 60_000),
      sectionPart("m52", 58_000, 122_000, 60_000, 120_000),
      sectionPart("m53", 118_000, 182_000, 120_000, 180_000),
      sectionPart("m54", 178_000, 300_000, 180_000, null),
    ];
    await addBooks(page, [sectioned("book_f", "Das Schloss", parts, 240_000)]);
    await page.addInitScript((restart) => {
      const w = window as unknown as Record<string, any>;
      w.__jobs.push("m51", "m52", "m53", "m54");
      w.__jobStatus["m51"] = "ready";
      w.__jobStatus["m52"] = "failed";
      w.__jobStatus["m53"] = "cancelled";
      w.__jobStatus["m54"] = "ready";
      if (restart) w.__continueError = "import_source_missing";
    }, restart);
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto("/");
    await page.getByRole("button", { name: "„Das Schloss“: Details öffnen" }).click();
    const card = page.getByRole("region", { name: "Kurzbuch" });
    await expect(card).toContainText("Die Transkription ist unterbrochen.");
    await expect(card).not.toContainText("wird transkribiert");
    await card.getByRole("button", { name: "Fortsetzen" }).click();
    await expect.poll(() => calls(page, "meetings_continue")).toEqual([{ meetingId: "m52" }, { meetingId: "m53" }]);
    if (!restart) {
      expect(await calls(page, "meetings_import_audiobook_part")).toHaveLength(0);
      expect(await calls(page, "meetings_delete")).toHaveLength(0);
      return;
    }
    await expect
      .poll(async () => (await calls(page, "meetings_import_audiobook_part")).length)
      .toBe(2);
    await expect
      .poll(async () => (await calls(page, "meetings_delete")).map((a) => a.meetingId).sort())
      .toEqual(["m52", "m53"]);
  });

  test(`Transkription komplett fehlgeschlagen: „Erneut versuchen“ ${restart ? "startet bei Ablehnung neu" : "setzt vorhandene Aufträge fort"}`, async ({
    page,
  }) => {
    const parts = [
      sectionPart("m61", 0, 62_000, 0, 60_000),
      sectionPart("m62", 58_000, 122_000, 60_000, null),
    ];
    await addBooks(page, [sectioned("book_g", "Der Prozess", parts, 120_000)]);
    await page.addInitScript((restart) => {
      const w = window as unknown as Record<string, any>;
      w.__jobs.push("m61", "m62");
      w.__jobStatus["m61"] = "failed";
      w.__jobStatus["m62"] = "failed";
      if (restart) w.__continueError = "not_cancelled";
    }, restart);
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto("/");
    await page.getByRole("button", { name: "„Der Prozess“: Details öffnen" }).click();
    const card = page.getByRole("region", { name: "Kurzbuch" });
    await expect(card).toContainText("Die Transkription ist fehlgeschlagen.");
    const retry = card.getByRole("button", { name: "Erneut versuchen" });
    await page.setViewportSize({ width: 390, height: 844 });
    const box = (await retry.boundingBox())!;
    expect(box.height).toBeGreaterThanOrEqual(44);
    await retry.dblclick();
    // Doppelklick setzt jeden Auftrag nur einmal fort.
    await expect.poll(() => calls(page, "meetings_continue")).toEqual([{ meetingId: "m61" }, { meetingId: "m62" }]);
    if (!restart) {
      await page.waitForTimeout(500);
      expect(await calls(page, "meetings_continue")).toHaveLength(2);
      expect(await calls(page, "meetings_import_audiobook_part")).toHaveLength(0);
      expect(await calls(page, "meetings_delete")).toHaveLength(0);
      return;
    }
    await expect
      .poll(async () => (await calls(page, "meetings_import_audiobook_part")).length)
      .toBe(2);
    await page.waitForTimeout(500);
    expect(await calls(page, "meetings_import_audiobook_part")).toHaveLength(2);
    await expect.poll(async () => (await calls(page, "meetings_delete")).map((a) => a.meetingId).sort()).toEqual(["m61", "m62"]);
  });
}

test("Fortschritt: laufender Abschnitt zählt anteilig, Karte und Produktseite zeigen Prozent und Balken", async ({
  page,
}) => {
  const parts = [
    sectionPart("m71", 0, 62_000, 0, 60_000),
    sectionPart("m72", 58_000, 122_000, 60_000, 120_000),
    sectionPart("m73", 118_000, 182_000, 120_000, 180_000),
    sectionPart("m74", 178_000, 300_000, 180_000, null),
  ];
  await addBooks(page, [sectioned("book_p", "Amerika", parts, 240_000)]);
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    w.__jobs.push("m71", "m72", "m73", "m74");
    w.__jobStatus["m71"] = "ready";
    w.__jobStatus["m72"] = "processing";
    w.__jobStatus["m73"] = "queued";
    w.__jobStatus["m74"] = "queued";
    w.__progress = [
      {
        meeting_id: "m72",
        phase: "transcription",
        done: 30_000,
        total: 60_000,
        elapsed_ms: 10_000,
        eta_ms: 10_000,
        state: "running",
        pausable: false,
      },
    ];
  });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const libCard = page.getByTestId("library-card").filter({ hasText: "Amerika" });
  await expect(libCard).toContainText("38 %");
  await page.getByRole("button", { name: "„Amerika“: Details öffnen" }).click();
  const card = page.getByRole("region", { name: "Kurzbuch" });
  const run = card.getByTestId("kurzbuch-transcript-progress");
  await expect(run).toContainText("Transkription 1 von 4 · 38 %");
  await expect(
    run.getByRole("progressbar", { name: "Fortschritt der Transkription von Amerika" }),
  ).toHaveAttribute("aria-valuenow", "38");
  await page.evaluate(() =>
    (window as unknown as { __emit: (e: string, p: unknown) => void }).__emit(
      "meeting-event",
      {
        kind: "progress",
        meeting_id: "m72",
        phase: "transcription",
        done: 60_000,
        total: 60_000,
        elapsed_ms: 20_000,
        eta_ms: 0,
        state: "running",
        pausable: false,
      },
    ),
  );
  await expect(run).toContainText("50 %");
  if (process.env.LV_SHOT_DIR)
    await page.screenshot({ path: shot("transkription-fortschritt-1440.png") });
});

for (const width of [1440, 390])
  for (const theme of ["light", "dark"] as const)
    test(`Vorschau Transkription ${width} ${theme}: unterbrochen und laufend`, async ({ page }) => {
      test.skip(!process.env.LV_SHOT_DIR, "nur mit LV_SHOT_DIR");
      const four = (p: string) => [
        sectionPart(`${p}1`, 0, 62_000, 0, 60_000),
        sectionPart(`${p}2`, 58_000, 122_000, 60_000, 120_000),
        sectionPart(`${p}3`, 118_000, 182_000, 120_000, 180_000),
        sectionPart(`${p}4`, 178_000, 300_000, 180_000, null),
      ];
      await addBooks(page, [
        sectioned("book_f", "Der einfache Weg zum Reichtum", four("mf"), 240_000),
        sectioned("book_p", "Rich Dad Poor Dad", four("mp"), 240_000),
      ]);
      await page.addInitScript((dark) => {
        const w = window as unknown as Record<string, any>;
        if (dark) w.__settings.theme = "dark";
        w.__jobs.push("mf1", "mf2", "mf3", "mf4", "mp1", "mp2", "mp3", "mp4");
        Object.assign(w.__jobStatus, {
          mf1: "ready", mf2: "failed", mf3: "failed", mf4: "ready",
          mp1: "ready", mp2: "processing", mp3: "processing", mp4: "queued",
        });
        const run = (id: string, done: number) => ({
          meeting_id: id, phase: "transcription", done, total: 60_000,
          elapsed_ms: 10_000, eta_ms: 20_000, state: "running", pausable: false,
        });
        w.__progress = [run("mp2", 40_000), run("mp3", 12_000)];
      }, theme === "dark");
      await page.setViewportSize({ width, height: width < 500 ? 844 : 900 });
      await page.goto("/");
      const tag = `${width}-${theme === "dark" ? "dunkel" : "hell"}`;
      await expect(page.getByTestId("library-card").first()).toBeVisible();
      await page.waitForTimeout(300);
      await page.screenshot({ path: shot(`transkription-01-bibliothek-${tag}.png`) });
      await page.getByRole("button", { name: "„Der einfache Weg zum Reichtum“: Details öffnen" }).click();
      await expect(page.getByRole("region", { name: "Kurzbuch" })).toContainText("unterbrochen");
      await page.getByRole("region", { name: "Kurzbuch" }).scrollIntoViewIfNeeded();
      await page.waitForTimeout(300);
      await page.screenshot({ path: shot(`transkription-02-unterbrochen-${tag}.png`) });
      await page.getByTestId("library-detail").getByRole("button", { name: "Bibliothek" }).first().click();
      await page.getByRole("button", { name: "„Rich Dad Poor Dad“: Details öffnen" }).click();
      await expect(page.getByTestId("kurzbuch-transcript-progress")).toContainText("%");
      await page.getByRole("region", { name: "Kurzbuch" }).scrollIntoViewIfNeeded();
      await page.waitForTimeout(300);
      await page.screenshot({ path: shot(`transkription-03-laeuft-${tag}.png`) });
    });

// ---------------------------------------------------------------------------
// Aufräumen (Patrick 02.11.): Entfernen, Zusammenführen von Hand, Titel
// ---------------------------------------------------------------------------

const partWithTranscript = (id: string, title: string, ms: number): Extra => ({
  ...baseBook(id, title, {
    authors: ["Robert Kiyosaki"],
    text: { page_id: `page_${id}`, origin: "transcript", source_name: null },
    audio: {
      file: "hoerbuch.mp3",
      duration_ms: ms,
      narrator: null,
      transcript_job: null,
      tracks: [],
      sync: [{ chars: title.length + 4, ms: 0 }],
    },
    audio_path: `C:/lib/${id}/audio/hoerbuch.mp3`,
  }),
});

test("Entfernen über ⋮: Papierkorb mit Umfang, Rückgängig im Hinweis holt den Eintrag zurück", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await expect(page.getByTestId("library-card")).toHaveCount(3);
  await page.getByTestId("library-more-book_2").click();
  await page.getByTestId("library-remove-book_2").click();
  const dialog = page.getByTestId("library-remove-dialog");
  await expect(dialog).toBeVisible();
  await expect(page.getByRole("dialog")).toContainText("„Der Schimmelreiter“ entfernen?");
  await expect(page.getByTestId("library-remove-summary")).toContainText("10 MB");
  await expect(page.getByTestId("library-remove-scope-trash")).toBeChecked();
  await expect(dialog).toContainText("bis du ihn dort endgültig löschst");
  await expect(dialog).not.toContainText("30 Tage");
  // lva#1312: Beim Öffnen der Bibliothek räumt nichts den Papierkorb ab.
  expect(await calls(page, "library_purge")).toEqual([]);
  await expect(dialog).toContainText("Originaldateien");
  await expect(page.getByTestId("library-remove-confirm")).toHaveText("In den Papierkorb legen");
  await page.screenshot({ path: shot("entfernen-dialog-1440.png") });
  await page.getByTestId("library-remove-confirm").click();
  await expect(page.getByTestId("library-card")).toHaveCount(2);
  expect(await calls(page, "library_trash")).toEqual([{ ids: ["book_2"] }]);
  const toast = page.locator(".library-undo-toast");
  await expect(toast).toContainText("„Der Schimmelreiter“ liegt im Papierkorb.");
  await expect(toast).toContainText("Papierkorb");
  await expect(page.getByTestId("library-trash-open")).toContainText("Papierkorb (1)");
  await page.mouse.move(0, 0);
  await page.waitForTimeout(800);
  await page.screenshot({ path: shot("entfernen-rueckgaengig-1440.png") });
  await toast.getByRole("button", { name: "Rückgängig" }).click();
  await expect(page.getByTestId("library-card")).toHaveCount(3);
  expect(await calls(page, "library_restore")).toEqual([{ ids: ["book_2"] }]);
  await page.waitForTimeout(300);
  // Nichts wird endgültig gelöscht (nur das Aufräumen alter Reste ohne Kennungen).
  expect((await calls(page, "library_purge")).filter((a) => a.picks)).toEqual([]);
});

test("Zurückholen: ein Ordner ohne Buchdaten im Weg wird gerettet, der Hinweis nennt den Ort", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await expect(page.getByTestId("library-card")).toHaveCount(3);
  await page.getByTestId("library-more-book_2").click();
  await page.getByTestId("library-remove-book_2").click();
  await page.getByTestId("library-remove-confirm").click();
  await expect(page.getByTestId("library-card")).toHaveCount(2);
  const ort = "/bibliothek/.verwaist-book_2-1700000000000";
  await page.evaluate((p) => {
    (window as { __rescued?: string[] }).__rescued = [p];
  }, ort);
  await page.locator(".library-undo-toast").getByRole("button", { name: "Rückgängig" }).click();
  await expect(page.getByTestId("library-card")).toHaveCount(3);
  await expect(page.getByText(`liegt jetzt unter ${ort}`)).toBeVisible();
  expect((await calls(page, "library_purge")).filter((a) => a.picks)).toEqual([]);
});

test("Endgültig löschen: eigene Bestätigung mit Zahl und Größe, sofort samt Text im Vorlesen", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await page.getByTestId("library-more-book_1").click();
  await page.getByTestId("library-remove-book_1").click();
  await page.getByTestId("library-remove-scope-delete").check();
  const confirm = page.getByTestId("library-remove-confirm");
  await expect(confirm).toHaveText("Endgültig löschen");
  await expect(confirm).toBeDisabled();
  await expect(page.getByTestId("library-remove-sure")).toBeVisible();
  await expect(page.getByTestId("library-remove-dialog")).toContainText("endgültig gelöscht");
  // lva#1312: Die Bestätigung sagt, dass das Löschen auch andere Geräte betrifft.
  await expect(page.getByTestId("library-remove-delete-hint")).toContainText(
    "gilt das Löschen auch für deine anderen Geräte",
  );
  // lva#1312 Altseiten: auch die Pflichtbestätigung nennt, was als loser Text bleibt.
  await expect(page.getByTestId("library-remove-sure")).toContainText(
    "Was davon zusätzlich außerhalb des Eintrags gespeichert ist, bleibt unter „Texte“.",
  );
  await page.getByTestId("library-remove-sure").check();
  await expect(confirm).toBeEnabled();
  await page.screenshot({ path: shot("endgueltig-loeschen-1440.png") });
  await confirm.click();
  await expect(page.getByTestId("library-card")).toHaveCount(2);
  await expect
    .poll(async () => await calls(page, "library_purge"))
    .toContainEqual({ picks: [{ id: "book_1", folder: "f-book_1" }] });
  await expect(page.getByText("„Effi Briest“ endgültig gelöscht.")).toBeVisible();
  // Die Seite trägt das Backend mit der bestätigten Löschung aus; die Oberfläche
  // löscht keine Seite nach Kennung (lva#1312 A3).
  expect(await calls(page, "pages_delete")).toEqual([]);
  // Kein Rückgängig bei endgültigem Löschen.
  await expect(page.locator(".library-undo-toast")).toHaveCount(0);
});

test("Papierkorb: Liste, Wiederherstellen und einzeln endgültig löschen", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await page.getByTestId("library-select-start").click();
  await page.locator('[data-drop-book="book_1"] [data-testid="library-select"]').check();
  await page.locator('[data-drop-book="book_2"] [data-testid="library-select"]').check();
  await page.getByTestId("library-select-remove").click();
  await expect(page.getByTestId("library-remove-confirm")).toHaveText("2 in den Papierkorb legen");
  await page.getByTestId("library-remove-confirm").click();
  await expect(page.getByTestId("library-card")).toHaveCount(1);
  await page.getByTestId("library-trash-open").click();
  const dialog = page.getByTestId("library-trash-dialog");
  await expect(page.getByRole("dialog")).toContainText("Papierkorb: 2 Einträge");
  await expect(page.getByTestId("library-trash-item")).toHaveCount(2);
  // Offener Papierkorb: kein Hinweis unten rechts darüber.
  await expect(page.locator("[data-sonner-toast]")).toHaveCount(0);
  await page.screenshot({ path: shot("papierkorb-1440.png") });
  await page.getByTestId("library-trash-item").filter({ hasText: "Effi Briest" })
    .getByTestId("library-trash-restore").click();
  await expect(page.getByTestId("library-card")).toHaveCount(2);
  expect(await calls(page, "library_restore")).toEqual([{ ids: ["book_1"] }]);
  await expect(page.getByTestId("library-trash-item")).toHaveCount(1);
  // Ergebnis steht im Dialog, nicht als Hinweis darüber.
  await expect(page.getByTestId("library-trash-notice")).toHaveText("„Effi Briest“ wiederhergestellt.");
  await page.getByTestId("library-trash-delete").click();
  await expect(dialog).toContainText("lässt sich nicht rückgängig machen");
  await expect(dialog).toContainText("gilt das Löschen auch für deine anderen Geräte");
  await page.mouse.move(0, 0);
  await page.waitForTimeout(400);
  await expect(page.locator("[data-sonner-toast]")).toHaveCount(0);
  await page.screenshot({ path: shot("papierkorb-loeschen-1440.png") });
  await page.getByTestId("library-trash-delete-confirm").click();
  await expect
    .poll(async () => await calls(page, "library_purge"))
    .toContainEqual({ picks: [{ id: "book_2", folder: "f-book_2" }] });
  await expect(page.getByTestId("library-trash-none")).toBeVisible();
  await expect(page.getByTestId("library-trash-notice")).toHaveText("„Der Schimmelreiter“ endgültig gelöscht.");
  await expect(page.locator("[data-sonner-toast]")).toHaveCount(0);
});

test("Papierkorb leeren: alle Fassungen genannt, jede Wahl mit Ordnerkennung, keine Seite nach Kennung gelöscht", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await page.getByTestId("library-select-start").click();
  await page.locator('[data-drop-book="book_1"] [data-testid="library-select"]').check();
  await page.locator('[data-drop-book="book_2"] [data-testid="library-select"]').check();
  await page.getByTestId("library-select-remove").click();
  await page.getByTestId("library-remove-confirm").click();
  await expect(page.getByTestId("library-card")).toHaveCount(1);
  await page.getByTestId("library-trash-open").click();
  const dialog = page.getByTestId("library-trash-dialog");
  await expect(page.getByTestId("library-trash-item")).toHaveCount(2);
  await page.getByTestId("library-trash-empty").click();
  await expect(dialog).toContainText("mit allen Sprachfassungen");
  await expect(dialog).toContainText("lässt sich nicht rückgängig machen");
  await page.getByTestId("library-trash-empty-confirm").click();
  // Je Buch ein Aufruf mit seiner Kennung: scheitert eines, wird für die schon
  // gelöschten trotzdem aufgeräumt.
  const picked = async () =>
    ((await calls(page, "library_purge")) as { picks?: { id: string; folder: string | null }[] }[])
      .flatMap((a) => a.picks ?? []);
  await expect.poll(async () => (await picked()).length).toBe(2);
  const picks = await picked();
  expect([...picks].sort((a, b) => a.id.localeCompare(b.id))).toEqual([
    { id: "book_1", folder: "f-book_1" },
    { id: "book_2", folder: "f-book_2" },
  ]);
  await expect(page.getByTestId("library-trash-none")).toBeVisible();
  await expect(page.getByTestId("library-trash-notice")).toHaveText("2 Einträge endgültig gelöscht.");
  expect(await calls(page, "pages_delete")).toEqual([]);
});

test("Datenträger ohne Ordnerkennung: Papierkorb ja, endgültig löschen nicht, vorher gesagt", async ({
  page,
}) => {
  await page.addInitScript(() => {
    (window as unknown as { __noIds?: boolean }).__noIds = true;
  });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await page.getByTestId("library-more-book_2").click();
  await page.getByTestId("library-remove-book_2").click();
  await expect(page.getByTestId("library-remove-scope-delete")).toBeDisabled();
  await expect(page.getByTestId("library-remove-delete-hint")).toContainText(
    "keine Ordnerkennung liefert",
  );
  await expect(page.getByTestId("library-remove-confirm")).toHaveText("In den Papierkorb legen");
  await page.getByTestId("library-remove-confirm").click();
  await expect(page.getByTestId("library-card")).toHaveCount(2);
  await page.getByTestId("library-trash-open").click();
  const item = page.getByTestId("library-trash-item");
  await expect(item).toHaveCount(1);
  await expect(item.getByTestId("library-trash-not-deletable")).toContainText(
    "Endgültig löschen ist hier nicht möglich",
  );
  await expect(item.getByTestId("library-trash-delete")).toBeDisabled();
  await expect(item.getByTestId("library-trash-restore")).toBeEnabled();
  await expect(page.getByTestId("library-trash-empty")).toHaveCount(0);
  await page.screenshot({ path: shot("papierkorb-ohne-kennung-1440.png") });
  expect((await calls(page, "library_purge")).filter((a) => a.picks)).toEqual([]);
});

test("Rückgängig: ein übersprungenes Buch wird nicht als wiederhergestellt gemeldet", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await page.getByTestId("library-select-start").click();
  await page.locator('[data-drop-book="book_1"] [data-testid="library-select"]').check();
  await page.locator('[data-drop-book="book_2"] [data-testid="library-select"]').check();
  await page.getByTestId("library-select-remove").click();
  await page.getByTestId("library-remove-confirm").click();
  await expect(page.getByTestId("library-card")).toHaveCount(1);
  await page.evaluate(() => {
    (window as unknown as { __restoreSkip?: string[] }).__restoreSkip = ["book_2"];
  });
  const toast = page.locator(".library-undo-toast");
  await toast.getByRole("button", { name: "Rückgängig" }).click();
  await expect(page.getByTestId("library-card")).toHaveCount(2);
  expect(await calls(page, "library_restore")).toEqual([{ ids: ["book_1", "book_2"] }]);
  const shown = page.locator("[data-sonner-toast]").filter({ hasText: "nicht wiederhergestellt" });
  await expect(shown).toContainText("„Effi Briest“ wiederhergestellt.");
  await expect(shown).toContainText(
    "„Der Schimmelreiter“ konnte nicht wiederhergestellt werden und liegt nicht mehr im Papierkorb.",
  );
  await expect(shown).not.toContainText("im Papierkorb nachsehen");
  await expect(page.getByText("2 Einträge wiederhergestellt.")).toHaveCount(0);
});

test("Mehrfachauswahl: drei Einträge entfernen, Leiste zeigt die Zahl", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await page.getByTestId("library-select-start").click();
  const boxes = page.getByTestId("library-select");
  await expect(boxes).toHaveCount(3);
  await page.getByRole("button", { name: "Alle auswählen" }).click();
  await expect(page.getByTestId("library-selectbar")).toContainText("3 ausgewählt");
  await expect(page.getByTestId("library-select-merge")).toBeEnabled();
  await page.screenshot({ path: shot("auswahl-leiste-1440.png") });
  await page.getByTestId("library-select-remove").click();
  await expect(page.getByRole("dialog")).toContainText("3 Einträge entfernen?");
  await page.getByTestId("library-remove-scope-delete").check();
  await expect(page.getByTestId("library-remove-sure")).toContainText(
    "3 Einträge mit allen Sprachfassungen (",
  );
  await expect(page.getByTestId("library-remove-sure")).toContainText(
    "außerhalb der Einträge gespeichert ist, bleibt unter „Texte“.",
  );
  await page.screenshot({ path: shot("endgueltig-mehrere-1440.png") });
  await page.getByTestId("library-remove-scope-trash").check();
  await page.getByTestId("library-remove-confirm").click();
  await expect(page.getByTestId("library-card")).toHaveCount(0);
  expect((await calls(page, "library_trash"))[0].ids).toHaveLength(3);
});

test("Zusammenführen von Hand: Teile mit Transkript werden ein Text mit Zeitachse", async ({
  page,
}) => {
  const titles = [2, 1].map(
    (n) => `Robert Kiyosaki - Rich Dad Poor Dad Disc 3 - ${pad(n)} - Track ${pad(n)}`,
  );
  await addBooks(page, [
    partWithTranscript("book_t2", titles[0], 60_000),
    partWithTranscript("book_t1", titles[1], 30_000),
  ]);
  await page.addInitScript((titles) => {
    const w = window as unknown as { __pageText: Record<string, string> };
    w.__pageText.page_book_t1 = `# ${titles[1]}\n\nAnfang des Buchs.`;
    w.__pageText.page_book_t2 = `# ${titles[0]}\n\nZweiter Teil.`;
  }, titles);
  await page.setViewportSize({ width: 1440, height: 900 });
  await unlockMerge(page);
  await page.goto("/");
  // Der Vorschlag erscheint auch für Teile mit Transkript.
  await expect(page.getByTestId("library-merge-bar")).toContainText("Rich Dad Poor Dad");
  await page.getByTestId("library-select-start").click();
  for (const id of ["book_t1", "book_t2"])
    await page.locator(`[data-drop-book="${id}"] [data-testid="library-select"]`).check();
  await page.getByTestId("library-select-merge").click();
  const order = page.getByTestId("library-merge-item");
  await expect(order).toHaveCount(2);
  await expect(order.nth(0)).toContainText("Track 01");
  await expect(page.getByRole("dialog")).toContainText(
    "Zu einem Hörbuch zusammenführen: Rich Dad Poor Dad",
  );
  await expect(page.getByTestId("library-merge-transcripts")).toContainText(
    "zu einem Text in dieser Reihenfolge verbunden",
  );
  await page.screenshot({ path: shot("zusammenfuehren-hand-1440.png") });
  await page.getByTestId("library-merge-confirm").click();
  await expect
    .poll(async () => await calls(page, "library_merge_audio"))
    .toEqual([{ targetId: "book_t1", sourceIds: ["book_t2"], replace: false }]);
  // Gemeinsamer Text in der Seite des ersten Teils, Teil 2 mit Versatz 30 s.
  await expect
    .poll(async () =>
      (await calls(page, "page_state_save")).filter((a) => a.id === "page_book_t1").length,
    )
    .toBe(1);
  const saved = (await calls(page, "page_state_save")).find((a) => a.id === "page_book_t1")!;
  const text = JSON.parse(String(saved.state)).text as string;
  expect(text).toContain("## Teil 1\n\nAnfang des Buchs.\n\n## Teil 2\n\nZweiter Teil.");
  const last = (await calls(page, "library_save")).at(-1)!.book as {
    text: { page_id: string };
    audio: { sync: { chars: number; ms: number }[] };
  };
  expect(last.text.page_id).toBe("page_book_t1");
  expect(last.audio.sync.map((p) => p.ms)).toEqual([0, 30_000]);
  expect(last.audio.sync[1].chars).toBe(text.indexOf("Zweiter Teil."));
  // Die Seite des zweiten Teils ist im gemeinsamen Text aufgegangen.
  await expect
    .poll(async () => (await calls(page, "pages_delete")).map((a) => a.id))
    .toEqual(["page_book_t2"]);
});

/**
 * lva#568: Ein Teil, dessen Transkriptseite sich nicht lesen lässt (Lesefehler,
 * Ablehnung des Aufrufs, kaputtes oder fremdes JSON, Rohtext, leerer Zustand),
 * bricht das Zusammenführen ab, bevor etwas geändert wird. Früher fiel der Teil
 * still aus dem Text, danach wurde seine Seite gelöscht.
 */
const MERGE_TITLES = [2, 1].map(
  (n) => `Robert Kiyosaki - Rich Dad Poor Dad Disc 3 - ${pad(n)} - Track ${pad(n)}`,
);

/** Was `page_state_load` für die Seite des zweiten Teils liefert (`none` = der Mock). */
const BROKEN_PAGES = {
  none: null,
  "Fehlerstatus": { throws: "Seite nicht lesbar" },
  "abgelehnter Aufruf (Error)": { rejects: "Seite nicht lesbar" },
  "kaputtes JSON": { returns: "{kaputt" },
  "Array als JSON": { returns: "[]" },
  "null als JSON": { returns: "null" },
  "Zahl als JSON": { returns: "42" },
  "Rohtext (Altformat)": { returns: "Nur Rohtext ohne JSON." },
  "leerer Zustand": { returns: "" },
} as const;
type Broken = keyof typeof BROKEN_PAGES;

/** Bücher und Seitentexte des Mocks, vollständig, zum Vergleichen vorher/nachher. */
const mergeSnapshot = (page: Page) =>
  page.evaluate(() => {
    const w = window as unknown as Record<string, unknown>;
    return JSON.stringify({ books: w.__books, pages: w.__pageText });
  });

async function startManualMerge(page: Page, broken: Broken) {
  await addBooks(page, [
    partWithTranscript("book_t2", MERGE_TITLES[0], 60_000),
    partWithTranscript("book_t1", MERGE_TITLES[1], 30_000),
  ]);
  await page.addInitScript(
    ([titles, fault]) => {
      const w = window as unknown as Record<string, any>;
      w.__pageText.page_book_t1 = `# ${titles[1]}\n\nAnfang des Buchs.`;
      w.__pageText.page_book_t2 = `# ${titles[0]}\n\nZweiter Teil.`;
      const internals = w.__TAURI_INTERNALS__;
      const orig = internals.invoke;
      internals.invoke = async (cmd: string, args: Record<string, any>) => {
        if (cmd === "page_state_load" && args.id === "page_book_t2" && fault) {
          if ("throws" in fault) throw fault.throws;
          if ("rejects" in fault) throw new Error(fault.rejects);
          return fault.returns;
        }
        return orig(cmd, args);
      };
    },
    [MERGE_TITLES, BROKEN_PAGES[broken]] as const,
  );
  await page.setViewportSize({ width: 1440, height: 900 });
  await unlockMerge(page);
  await page.goto("/");
  await page.getByTestId("library-select-start").click();
  for (const id of ["book_t1", "book_t2"])
    await page.locator(`[data-drop-book="${id}"] [data-testid="library-select"]`).check();
  await page.getByTestId("library-select-merge").click();
  const before = await mergeSnapshot(page);
  await page.getByTestId("library-merge-confirm").click();
  return before;
}

for (const broken of Object.keys(BROKEN_PAGES).filter((b) => b !== "none") as Broken[])
  test(`Zusammenführen: ${broken} der Transkriptseite eines Teils bricht ab, nichts wird verändert`, async ({
    page,
  }) => {
    const before = await startManualMerge(page, broken);
    const toast = page.locator("[data-sonner-toast]").first();
    await expect(toast).toContainText("Das Transkript von „");
    await expect(toast).toContainText(MERGE_TITLES[0]);
    await expect(toast).toContainText("lässt sich nicht lesen");
    await expect(toast).toContainText("Das Zusammenführen wurde abgebrochen");
    await expect(toast).toContainText("Es wurde nichts verändert");
    await expect(
      page.locator('[data-drop-book="book_t1"], [data-drop-book="book_t2"]'),
    ).toHaveCount(2);
    // Nichts wurde gespeichert, zusammengeführt oder gelöscht.
    for (const cmd of [
      "library_save",
      "library_merge_audio",
      "pages_delete",
      "meetings_delete",
      "page_state_save",
      "pages_create",
    ])
      expect(await calls(page, cmd), cmd).toEqual([]);
    // Alle Bücher und Seitentexte bleiben vollständig, wie sie waren.
    expect(JSON.parse(await mergeSnapshot(page))).toEqual(JSON.parse(before));
  });

test("Zusammenführen ohne Lesefehler läuft wie bisher: Audio zusammen, Seite des zweiten Teils weg, gemeinsamer Text mit Zeitachse, kein Fehler", async ({
  page,
}) => {
  await startManualMerge(page, "none");
  await expect
    .poll(async () => await calls(page, "library_merge_audio"))
    .toEqual([{ targetId: "book_t1", sourceIds: ["book_t2"], replace: false }]);
  await expect
    .poll(async () => (await calls(page, "pages_delete")).map((a) => a.id))
    .toEqual(["page_book_t2"]);
  await expect(page.locator('[data-drop-book="book_t2"]')).toHaveCount(0);
  await expect(page.locator('[data-drop-book="book_t1"]')).toHaveCount(1);
  await expect(
    page
      .locator("[data-sonner-toast]")
      .filter({ hasText: "lässt sich nicht lesen" }),
  ).toHaveCount(0);
  // Vollständiger Zieltext in der Seite des ersten Teils, Zeitachse mit Versatz 30 s.
  const saves = (await calls(page, "page_state_save")).filter((a) => a.id === "page_book_t1");
  expect(saves).toHaveLength(1);
  const text = JSON.parse(String(saves[0].state)).text as string;
  expect(text).toBe(
    "# Rich Dad Poor Dad\n\nvon Robert Kiyosaki\n\n## Teil 1\n\nAnfang des Buchs.\n\n## Teil 2\n\nZweiter Teil.",
  );
  const last = (await calls(page, "library_save")).at(-1)!.book as {
    text: { page_id: string };
    audio: { sync: { chars: number; ms: number }[] };
  };
  expect(last.text.page_id).toBe("page_book_t1");
  expect(last.audio.sync).toEqual([
    { chars: text.indexOf("Anfang des Buchs."), ms: 0 },
    { chars: text.indexOf("Zweiter Teil."), ms: 30_000 },
  ]);
});

test("Titel bereinigen: Hinweis, alt → neu, Speichern ohne ASIN und Format", async ({ page }) => {
  await addBooks(page, [
    baseBook("book_g", "Genesis B0DD7W1VFS LC 128 44100 Stereo", legacyAudio("book_g")),
    baseBook("book_i", "Alles Idioten! 3732455823 LC 128 44100 Stereo", legacyAudio("book_i")),
  ]);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const bar = page.getByTestId("library-clean-bar");
  await expect(bar).toContainText("2 Titel enthalten Kennungen");
  await page.screenshot({ path: shot("titel-hinweis-1440.png") });
  await bar.getByTestId("library-clean-start").click();
  await expect(page.getByTestId("library-clean-new")).toHaveText(["Genesis", "Alles Idioten!"]);
  await page.screenshot({ path: shot("titel-dialog-1440.png") });
  await page.getByTestId("library-clean-confirm").click();
  await expect
    .poll(async () =>
      (await calls(page, "library_save")).map((a) => (a.book as { title: string }).title),
    )
    .toEqual(["Genesis", "Alles Idioten!"]);
  await expect(page.getByTestId("library-clean-bar")).toHaveCount(0);
});

test("Text und Hörbuch eines Titels: Zusammenführen hängt das Hörbuch ans Buch", async ({
  page,
}) => {
  await addBooks(page, [
    baseBook("book_a", "Effi Briest (Hörbuch)", { authors: ["Theodor Fontane"], ...legacyAudio("book_a") }),
  ]);
  await page.setViewportSize({ width: 1440, height: 900 });
  await unlockMerge(page);
  await page.goto("/");
  await page.getByTestId("library-select-start").click();
  await page.locator('[data-drop-book="book_1"] [data-testid="library-select"]').check();
  await page.locator('[data-drop-book="book_a"] [data-testid="library-select"]').check();
  await page.getByTestId("library-select-merge").click();
  await expect(page.getByTestId("library-merge-target")).toContainText("„Effi Briest“");
  await page.getByTestId("library-merge-confirm").click();
  await expect
    .poll(async () => await calls(page, "library_merge_audio"))
    .toEqual([{ targetId: "book_1", sourceIds: ["book_a"], replace: false }]);
});

test("390 px: Auswahl-Leiste und Rückfrage ohne waagerechte Scrollleiste, Ziele ≥ 44 px", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/");
  await page.getByTestId("library-select-start").click();
  const box = await page.locator(".library-select").first().boundingBox();
  expect(box!.width).toBeGreaterThanOrEqual(44);
  expect(box!.height).toBeGreaterThanOrEqual(44);
  await page.locator(".library-select input").first().check();
  const selectbar: { ziel: string; text: string | null; breite: number; hoehe: number }[] = [];
  for (const el of await page.locator(".library-selectbar button").all()) {
    const r = (await el.boundingBox())!;
    expect(r.height).toBeGreaterThanOrEqual(44);
    selectbar.push({ ziel: "Auswahlleiste", text: (await el.innerText()).trim(), breite: Math.round(r.width), hoehe: Math.round(r.height) });
  }
  await page.screenshot({ path: shot("auswahl-390.png") });
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth > document.documentElement.clientWidth,
  );
  expect(overflow).toBe(false);
  await page.getByTestId("library-select-remove").click();
  await expect(page.getByTestId("library-remove-dialog")).toBeVisible();
  await page.getByTestId("library-remove-scope-delete").check();
  // Belege für die Abnahme: jede Trefferfläche mit Maßen, Schließen auch in der Breite.
  const measure = async (name: string, selector: string, wide = false) => {
    const all = await page.locator(selector).all();
    expect(all.length, name).toBeGreaterThan(0);
    const out = [];
    for (const el of all) {
      const r = (await el.boundingBox())!;
      const label = (await el.innerText()).split("\n")[0].trim() || (await el.getAttribute("aria-label"));
      expect(r.height, `${name}: ${label}`).toBeGreaterThanOrEqual(44);
      if (wide) expect(r.width, `${name}: ${label}`).toBeGreaterThanOrEqual(44);
      out.push({ ziel: name, text: label, breite: Math.round(r.width), hoehe: Math.round(r.height) });
    }
    return out;
  };
  const belege = [
    ...selectbar,
    ...(await measure("Schließen", ".lv-dialog.library-dialog-touch .fui-DialogTitle__action button", true)),
    ...(await measure("Option", ".library-remove__option")),
    ...(await measure("Dialogknopf", ".lv-dialog.library-dialog-touch .lv-dialog__actions button")),
  ];
  await page.screenshot({ path: shot("entfernen-dialog-390.png") });
  await page.getByTestId("library-remove-scope-trash").check();
  await page.getByTestId("library-remove-confirm").click();
  await page.getByTestId("library-trash-open").click();
  await expect(page.getByTestId("library-trash-item")).toHaveCount(1);
  await expect(page.locator("[data-sonner-toast]")).toHaveCount(0);
  belege.push(
    ...(await measure("Papierkorb-Schließen", ".lv-dialog.library-dialog-touch .fui-DialogTitle__action button", true)),
    ...(await measure("Papierkorb-Aktion", ".library-trash__actions button")),
    ...(await measure("Papierkorb-Dialogknopf", ".lv-dialog.library-dialog-touch .lv-dialog__actions button")),
  );
  await page.screenshot({ path: shot("papierkorb-390.png") });
  writeFileSync(shot("trefferflaechen-390.json"), JSON.stringify(belege, null, 2) + "\n");
});

test("Dunkel 1440: Patricks Fall mit Auswahl, Titelhinweis und Rückfrage", async ({ page }) => {
  await addBooks(page, [
    baseBook("book_g", "Genesis B0DD7W1VFS LC 128 44100 Stereo", legacyAudio("book_g")),
    ...[3, 2, 1].map((n) =>
      partWithTranscript(
        `book_r${n}`,
        `Robert Kiyosaki - Rich Dad Poor Dad Disc 3 - ${pad(n)} - Track ${pad(n)}`,
        60_000,
      ),
    ),
  ]);
  await page.addInitScript(() => {
    (window as unknown as { __settings: { theme: string } }).__settings.theme = "dark";
  });
  await page.setViewportSize({ width: 1440, height: 900 });
  await unlockMerge(page);
  await page.goto("/");
  await expect(page.getByTestId("library-clean-bar")).toBeVisible();
  await expect(page.getByTestId("library-merge-bar")).toBeVisible();
  await page.screenshot({ path: shot("hinweise-1440-dunkel.png") });
  await page.getByTestId("library-select-start").click();
  for (const n of [1, 2, 3])
    await page.locator(`[data-drop-book="book_r${n}"] [data-testid="library-select"]`).check();
  await page.screenshot({ path: shot("auswahl-1440-dunkel.png") });
  await page.getByTestId("library-select-merge").click();
  await expect(page.getByTestId("library-merge-item")).toHaveCount(3);
  await page.screenshot({ path: shot("zusammenfuehren-1440-dunkel.png") });
  await page.getByRole("dialog").getByRole("button", { name: "Abbrechen" }).last().click();
  await page.getByTestId("library-select-remove").click();
  await page.getByTestId("library-remove-scope-delete").check();
  await page.getByTestId("library-remove-sure").check();
  await page.screenshot({ path: shot("entfernen-dialog-1440-dunkel.png") });
  await page.getByTestId("library-remove-scope-trash").check();
  await page.getByTestId("library-remove-confirm").click();
  await page.getByTestId("library-trash-open").click();
  await expect(page.getByTestId("library-trash-item")).toHaveCount(3);
  await expect(page.locator("[data-sonner-toast]")).toHaveCount(0);
  await page.screenshot({ path: shot("papierkorb-1440-dunkel.png") });
});

// ---------------------------------------------------------------------------
// Eigene Cover und Titel bearbeiten
// ---------------------------------------------------------------------------

const VORSCHAU = "docs/vorschau/cover-titel";

/** Farbiges SVG als Ersatz für Cover aus dem Netz (Tests laufen offline). */
const svgCover = (label: string, hue: number) =>
  `<svg xmlns="http://www.w3.org/2000/svg" width="180" height="270" viewBox="0 0 180 270">` +
  `<defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="hsl(${hue} 55% 46%)"/>` +
  `<stop offset="1" stop-color="hsl(${(hue + 30) % 360} 60% 22%)"/></linearGradient></defs>` +
  `<rect width="180" height="270" fill="url(#g)"/><rect x="12" y="12" width="156" height="246" fill="none" stroke="#fff" stroke-opacity=".5"/>` +
  `<text x="90" y="120" fill="#fff" font-family="Georgia" font-size="19" font-weight="700" text-anchor="middle">${label}</text>` +
  `<text x="90" y="150" fill="#fff" font-family="Georgia" font-size="12" text-anchor="middle" opacity=".85">Robert T. Kiyosaki</text></svg>`;

/** Cover-Bilder: Open Library und lokale Dateien (asset://) über eine Testadresse. */
const serveCovers = async (page: Page) => {
  await page.addInitScript(() => {
    const internals = (window as unknown as { __TAURI_INTERNALS__: Record<string, unknown> })
      .__TAURI_INTERNALS__;
    internals.convertFileSrc = (path: string) =>
      `https://lva.test/asset/${encodeURIComponent(path)}`;
  });
  const hues: Record<string, number> = { "1": 205, "2": 28, "3": 350, "4": 140, "5": 265, "6": 48 };
  await page.route("https://covers.openlibrary.org/**", (route) => {
    const id = route.request().url().match(/\/id\/(\d+)/)?.[1] ?? "1";
    if (id === "999") return route.fulfill({ status: 404, body: "" });
    return route.fulfill({
      contentType: "image/svg+xml",
      body: svgCover(id === "5" ? "Reicher Vater" : "Rich Dad", hues[id.slice(-1)] ?? 200),
    });
  });
  await page.route("https://lva.test/asset/**", (route) =>
    route.fulfill({
      contentType: "image/svg+xml",
      body: route.request().url().includes("cover.jpg")
        ? svgCover("Rich Dad", 205)
        : svgCover("Hörbuch", 140),
    }),
  );
};

const RICH_DAD_CANDIDATES = [
  { source: "audio", cover_id: null, isbn: null, preview: "C:/lib/book_rd/vorschau-hoerbuch-1.jpg", label: "" },
  ...[1, 2, 3, 5, 6].map((id) => ({
    source: "openlibrary",
    cover_id: id,
    isbn: id === 1 ? "9781612680194" : null,
    preview: `https://covers.openlibrary.org/b/id/${id}-M.jpg`,
    label: ["Rich Dad Poor Dad · 1997 · Warner", "Rich Dad Poor Dad · 2017 · Plata", "Rich Dad Poor Dad · 2011", "Rich Dad Poor Dad (dt.) · 2014 · FinanzBuch", "Rich Dad Poor Dad · 2000"][[1, 2, 3, 5, 6].indexOf(id)],
  })),
  // Ein Cover, das nicht lädt, erscheint gar nicht erst.
  { source: "openlibrary", cover_id: 999, isbn: null, preview: "https://covers.openlibrary.org/b/id/999-M.jpg", label: "kaputt" },
];

const richDad = (title = "Rich Dad Poor Dad") =>
  baseBook("book_rd", title, {
    authors: ["Robert T. Kiyosaki"],
    ...legacyAudio("book_rd"),
  });

const withCandidates = (page: Page) =>
  page.addInitScript((c) => {
    (window as unknown as { __coverCandidates: unknown }).__coverCandidates = c;
  }, RICH_DAD_CANDIDATES);

test("Cover ändern: Hörbuch-Cover und mehrere Ausgaben zur Wahl, Übernehmen lädt das gewählte", async ({
  page,
}) => {
  await addBooks(page, [richDad()]);
  await withCandidates(page);
  await serveCovers(page);
  const netz: string[] = [];
  page.on("request", (r) => {
    if (r.url().includes("openlibrary.org")) netz.push(r.url());
  });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await page.getByTestId("library-more-book_rd").click();
  await page.getByTestId("library-cover-book_rd").click();
  const dialog = page.getByTestId("library-cover-dialog");
  await expect(dialog).toBeVisible();
  // Beim Öffnen nur lokal: Aktuell + Hörbuch, nichts geht ins Netz.
  await expect(dialog.getByTestId("library-cover-tile")).toHaveCount(2);
  await expect(dialog.getByRole("status")).toHaveText("1 Cover gefunden.");
  expect((await calls(page, "library_cover_candidates")).map((a) => a.online)).toEqual([false]);
  // Vor dem Klick steht da, was wohin geht.
  await expect(page.getByTestId("library-cover-online-hint")).toHaveText(
    "Bisher wurde nur im Hörbuch selbst gesucht. Auf Klick fragt die App Open Library an " +
      "(openlibrary.org, Internet Archive, USA) und sendet dabei der Titel „Rich Dad Poor Dad“ " +
      "und die Autoren „Robert T. Kiyosaki“. Für die Vorschaubilder sendet die App die Cover-IDs an " +
      "covers.openlibrary.org und folgt möglichen Weiterleitungen zu archive.org und Servern unter " +
      "*.us.archive.org. Ohne Klick verlässt nichts dieses Gerät.",
  );
  await page.getByTestId("library-cover-online").click();
  // Aktuell + Hörbuch + 6 Ausgaben, alle als Platzhalter: kein Bild aus dem Netz.
  await expect(dialog.getByTestId("library-cover-tile")).toHaveCount(8);
  await expect(dialog.getByTestId("library-cover-placeholder")).toHaveCount(6);
  await expect(dialog.locator('[data-cover="audio"]')).toContainText("Aus dem Hörbuch");
  await expect(dialog.getByRole("status")).toHaveText("7 Cover gefunden.");
  await expect(page.getByTestId("library-cover-online-hint")).toContainText(
    "Bei Open Library gesucht (openlibrary.org, Internet Archive, USA); gesendet wurden der Titel",
  );
  await expect(page.getByTestId("library-cover-online-hint")).not.toContainText("Bisher wurde nur");
  expect(netz).toEqual([]);
  // Online gesucht wird genau einmal, und erst nach dem Klick.
  const asked = await calls(page, "library_cover_candidates");
  expect(asked.map((a) => a.online)).toEqual([false, true]);
  await expect(page.getByTestId("library-cover-online")).toHaveText("Erneut bei Open Library suchen");
  await expect(page.getByTestId("library-cover-apply")).toBeDisabled();
  await dialog.locator('[data-cover="ol-5"]').click();
  await expect(dialog.locator('[data-cover="ol-5"]')).toHaveAttribute("aria-pressed", "true");
  await expect(page.getByTestId("library-cover-apply")).toBeEnabled();
  await page.waitForTimeout(400); // Übergang der Knopffarbe abwarten
  await page.screenshot({ path: `${VORSCHAU}/cover-dialog-1440.png` });
  await page.getByTestId("library-cover-apply").click();
  await expect(dialog).toHaveCount(0);
  await expect.poll(() => calls(page, "library_cover_fetch")).toEqual([
    { id: "book_rd", coverId: 5, isbn: null },
  ]);
  await expect(page.getByText("Cover geändert.")).toBeVisible();
});

for (const fall of [
  {
    name: "Profil „Nur lokal“",
    vorher: (w: Record<string, unknown>) => {
      (w.__settings as Record<string, unknown>).compliance_profile = "local_only";
    },
    online: [false],
    text: "Die Suche bei Open Library ist gesperrt, weil das Profil „Nur lokal“ eingestellt ist.",
  },
  {
    name: "unbekanntes Profil",
    vorher: (w: Record<string, unknown>) => {
      delete (w.__settings as Record<string, unknown>).compliance_profile;
    },
    online: [false],
    text: "Noch steht nicht fest, welches Datenschutzprofil gilt (es wird geladen oder gerade gewechselt). Bis dahin ist die Suche bei Open Library gesperrt.",
  },
  {
    name: "geschütztes Projekt mit Zusatz im Code",
    vorher: (w: Record<string, unknown>) => {
      w.__coverSperre = "library_online_blocked_project:proj_7";
    },
    online: [false, true],
    text: "Die Suche bei Open Library ist für diesen Eintrag gesperrt, weil er zu einem geschützten Projekt gehört.",
  },
  {
    name: "geschütztes Projekt (Kern lehnt ab)",
    vorher: (w: Record<string, unknown>) => {
      w.__coverSperre = "library_online_blocked_project";
    },
    online: [false, true],
    text: "Die Suche bei Open Library ist für diesen Eintrag gesperrt, weil er zu einem geschützten Projekt gehört.",
  },
]) {
  test(`Cover ändern: ${fall.name} sperrt die Suche bei Open Library mit Hinweis`, async ({ page }) => {
    await page.addInitScript(`(${fall.vorher.toString()})(window)`);
    await addBooks(page, [richDad()]);
    await withCandidates(page);
    await serveCovers(page);
    await page.goto("/");
    await page.getByTestId("library-more-book_rd").click();
    await page.getByTestId("library-cover-book_rd").click();
    const dialog = page.getByTestId("library-cover-dialog");
    const knopf = page.getByTestId("library-cover-online");
    if (fall.online.length > 1) await knopf.click();
    await expect(page.getByTestId("library-cover-online-hint")).toContainText(fall.text);
    if (!fall.name.startsWith("unbekannt"))
      await expect(page.getByTestId("library-cover-online-hint")).toContainText(
        "Titel und Autoren bleiben auf diesem Gerät.",
      );
    await expect(knopf).toBeDisabled();
    // Nur lokale Vorschläge, kein Fehler als Meldung.
    await expect(dialog.getByTestId("library-cover-tile")).toHaveCount(2);
    await expect(dialog.getByRole("alert")).toHaveCount(0);
    expect((await calls(page, "library_cover_candidates")).map((a) => a.online)).toEqual(
      fall.online,
    );
    // Das Bild aus der Hördatei geht weiterhin.
    await dialog.locator('[data-cover="audio"]').click();
    await page.getByTestId("library-cover-apply").click();
    await expect.poll(() => calls(page, "library_cover_from_audio")).toEqual([{ id: "book_rd" }]);
  });
}

test("Cover ändern: der Hinweis nennt genau, was der Kern sendet (ISBN normalisiert, Titel gekürzt)", async ({
  page,
}) => {
  const lang = "T".repeat(230);
  await addBooks(page, [
    baseBook("book_i", lang, {
      authors: ["Ada Beispiel", "Bo Muster"],
      isbn: "ISBN 978-3-16-148410-0",
      ...legacyAudio("book_i"),
    }),
    baseBook("book_x", "Ohne gültige ISBN", {
      authors: [],
      isbn: "978-3-16-148410-9",
      ...legacyAudio("book_x"),
    }),
  ]);
  await page.goto("/");
  await page.getByTestId("library-more-book_i").click();
  await page.getByTestId("library-cover-book_i").click();
  const hint = page.getByTestId("library-cover-online-hint");
  await expect(hint).toContainText(
    `sendet dabei die ISBN 9783161484100 und in einer zweiten Anfrage der Titel „${"T".repeat(200)}“ und die Autoren „Ada Beispiel Bo Muster“.`,
  );
  await page.keyboard.press("Escape");
  await page.getByTestId("library-more-book_x").click();
  await page.getByTestId("library-cover-book_x").click();
  await expect(hint).toContainText("sendet dabei der Titel „Ohne gültige ISBN“. Für die Vorschaubilder sendet");
  await expect(hint).not.toContainText("ISBN 978");
});

// 1×1-PNG als geprüfte Vorschau des Kerns.
const PNG =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

test("Cover ändern: Vorschaubilder kommen geprüft als Daten aus dem Kern, nie direkt aus dem Netz", async ({
  page,
}) => {
  await addBooks(page, [richDad()]);
  await withCandidates(page);
  await serveCovers(page);
  await page.addInitScript((png) => {
    (window as unknown as { __vorschau: Record<string, string> }).__vorschau = {
      // Erlaubt: Data-URL; abgelehnt: Webadresse, falsche Bildart, Fehler.
      "1": png,
      "2": png.replace("image/png", "image/webp"),
      "3": "https://covers.openlibrary.org/b/id/3-M.jpg",
      "5": png.replace("image/png", "image/svg+xml"),
      "6": "!network_error",
    };
  }, PNG);
  const netz: string[] = [];
  page.on("request", (r) => {
    if (r.url().includes("openlibrary.org")) netz.push(r.url());
  });
  await page.goto("/");
  await page.getByTestId("library-more-book_rd").click();
  await page.getByTestId("library-cover-book_rd").click();
  const dialog = page.getByTestId("library-cover-dialog");
  await expect(dialog.getByTestId("library-cover-tile")).toHaveCount(2);
  // Vor dem Klick wird keine Vorschau angefragt.
  expect(await calls(page, "library_cover_preview")).toEqual([]);
  await page.getByTestId("library-cover-online").click();
  await expect(dialog.getByTestId("library-cover-tile")).toHaveCount(8);
  await expect(dialog.getByTestId("library-cover-image")).toHaveCount(2);
  await expect(dialog.locator('[data-cover="ol-1"] img')).toHaveAttribute("src", PNG);
  await expect(dialog.getByTestId("library-cover-placeholder")).toHaveCount(4);
  // Jede Vorschau mit der Kennung des Eintrags.
  await expect
    .poll(async () => [
      ...new Set((await calls(page, "library_cover_preview")).map((a) => `${a.coverId}:${a.id}`)),
    ].sort())
    .toEqual(["1:book_rd", "2:book_rd", "3:book_rd", "5:book_rd", "6:book_rd", "999:book_rd"]);
  // Kein img zeigt auf eine Webadresse (außer der lokalen Hördatei-Vorschau).
  const quellen = await dialog.locator("img").evaluateAll((l) =>
    l.map((i) => (i as HTMLImageElement).getAttribute("src") ?? ""),
  );
  expect(
    quellen.filter((q) => /^https?:/i.test(q) && !q.startsWith("https://lva.test/asset/")),
  ).toEqual([]);
  await page.waitForTimeout(300);
  expect(netz).toEqual([]);
});

test("Cover ändern: sperrt der Kern die Vorschau, steht der Platzhalter und der Hinweis nennt den Grund", async ({
  page,
}) => {
  await addBooks(page, [richDad()]);
  await withCandidates(page);
  await serveCovers(page);
  await page.addInitScript((png) => {
    (window as unknown as { __vorschau: Record<string, string> }).__vorschau = {
      "5": png,
      "6": "!library_online_blocked_project:proj_7",
    };
  }, PNG);
  await page.goto("/");
  await page.getByTestId("library-more-book_rd").click();
  await page.getByTestId("library-cover-book_rd").click();
  await page.getByTestId("library-cover-online").click();
  const dialog = page.getByTestId("library-cover-dialog");
  await expect(page.getByTestId("library-cover-online-hint")).toContainText(
    "für diesen Eintrag gesperrt, weil er zu einem geschützten Projekt gehört",
  );
  await expect(page.getByTestId("library-cover-online")).toBeDisabled();
  await expect(dialog.locator('[data-cover="ol-6"] img')).toHaveCount(0);
});

test("Cover ändern: Profilwechsel während eine Vorschau lädt, verwirft das späte Bild", async ({
  page,
}) => {
  await addBooks(page, [richDad()]);
  await withCandidates(page);
  await serveCovers(page);
  await page.addInitScript((png) => {
    const w = window as unknown as {
      __vorschau: Record<string, string>;
      __profilHalten: boolean;
    };
    w.__vorschau = { "5": png };
    w.__profilHalten = true;
  }, PNG);
  await page.goto("/");
  await page.getByTestId("library-more-book_rd").click();
  await page.getByTestId("library-cover-book_rd").click();
  await page.getByTestId("library-cover-online").click();
  const dialog = page.getByTestId("library-cover-dialog");
  await expect(dialog.getByTestId("library-cover-image")).toHaveCount(1);
  await page.evaluate(() => {
    void import("/src/stores/complianceStore.ts").then((m) =>
      m.useComplianceStore.getState().setProfile("local_only"),
    );
  });
  // Ab Beginn des Wechsels kein Netzbild mehr, auch keine Netzkachel.
  await expect(dialog.getByTestId("library-cover-image")).toHaveCount(0);
  await expect(dialog.getByTestId("library-cover-tile")).toHaveCount(2);
});

test("Metadaten suchen: Vorschauen kommen aus dem Kern, mit der Kennung des Eintrags", async ({
  page,
}) => {
  await addBooks(page, [richDad()]);
  await page.addInitScript((png) => {
    const w = window as unknown as {
      __vorschau: Record<string, string>;
      __metaHits: unknown[];
    };
    w.__vorschau = { "41": png };
    const hit = (title: string, cover_id: number | null) => ({
      title,
      subtitle: null,
      authors: ["Robert T. Kiyosaki"],
      first_publish_year: 1997,
      publisher: null,
      isbn: null,
      language: null,
      pages: null,
      cover_id,
      work_key: `/works/${title}`,
    });
    w.__metaHits = [hit("A", 41), hit("B", 42), hit("C", null)];
  }, PNG);
  const netz: string[] = [];
  page.on("request", (r) => {
    if (r.url().includes("openlibrary.org")) netz.push(r.url());
  });
  await page.goto("/");
  await page.getByRole("button", { name: "„Rich Dad Poor Dad“: Details öffnen" }).click();
  await page.getByRole("tab", { name: "Metadaten" }).click();
  await page.getByTestId("library-detail").getByTestId("library-meta-search").click();
  await expect(page.getByTestId("library-candidate")).toHaveCount(3);
  await expect(page.getByTestId("library-candidate-image")).toHaveCount(1);
  await expect(page.getByTestId("library-candidate-placeholder")).toHaveCount(2);
  await expect
    .poll(async () => [
      ...new Set((await calls(page, "library_cover_preview")).map((a) => `${a.coverId}:${a.id}`)),
    ].sort())
    .toEqual(["41:book_rd", "42:book_rd"]);
  expect(netz).toEqual([]);
});

test("Metadaten suchen: Buchwechsel während der Suche verwirft die Treffer, keine Vorschau mit fremder Kennung", async ({
  page,
}) => {
  await addBooks(page, [richDad(), baseBook("book_b", "Anderes Buch", { authors: ["Bea Beispiel"] })]);
  await page.addInitScript((png) => {
    const w = window as unknown as {
      __vorschau: Record<string, string>;
      __metaHits: unknown[];
      __metaHalten: boolean;
    };
    w.__vorschau = { "41": png };
    w.__metaHalten = true;
    w.__metaHits = [
      {
        title: "A",
        subtitle: null,
        authors: ["Robert T. Kiyosaki"],
        first_publish_year: 1997,
        publisher: null,
        isbn: null,
        language: null,
        pages: null,
        cover_id: 41,
        work_key: "/works/A",
      },
    ];
  }, PNG);
  await page.goto("/");
  await page.getByRole("button", { name: "„Rich Dad Poor Dad“: Details öffnen" }).click();
  await page.getByRole("tab", { name: "Metadaten" }).click();
  await page.getByTestId("library-detail").getByTestId("library-meta-search").click();
  await expect.poll(async () => (await calls(page, "library_metadata_search")).length).toBe(1);
  // Während die Suche für A läuft, wechselt die Seite auf B (Rückweg aus dem Leser).
  await page.evaluate(async () => {
    const m = await import("/src/lib/library/readerOrigin.ts");
    m.requestLibraryBook("book_b");
  });
  await expect(
    page.getByTestId("library-detail").getByRole("heading", { name: "Anderes Buch" }),
  ).toBeVisible();
  await page.evaluate(() => (window as unknown as { __metaLos: () => void }).__metaLos());
  await page.waitForTimeout(300);
  await expect(page.getByTestId("library-candidate")).toHaveCount(0);
  expect(await calls(page, "library_cover_preview")).toEqual([]);
});

test("Cover ändern: erneute Suche räumt alte Netztreffer, eine alte Vorschau erscheint nicht mehr", async ({
  page,
}) => {
  await addBooks(page, [richDad()]);
  await withCandidates(page);
  await serveCovers(page);
  await page.addInitScript((png) => {
    const w = window as unknown as {
      __vorschau: Record<string, string>;
      __vorschauHalten: boolean;
    };
    w.__vorschau = { "1": png };
  }, PNG);
  await page.goto("/");
  await page.getByTestId("library-more-book_rd").click();
  await page.getByTestId("library-cover-book_rd").click();
  const dialog = page.getByTestId("library-cover-dialog");
  await page.getByTestId("library-cover-online").click();
  await expect(dialog.locator('[data-cover="ol-1"] img')).toHaveAttribute("src", PNG);
  await dialog.locator('[data-cover="ol-1"]').click();
  await expect(page.getByTestId("library-cover-apply")).toBeEnabled();
  // Zweite Suche wird zurückgehalten: Die alten Netztreffer und die Wahl sind
  // sofort weg, nur Aktuell und Hörbuch bleiben.
  await page.evaluate(() => ((window as unknown as { __coverHalten: boolean }).__coverHalten = true));
  await page.getByTestId("library-cover-online").click();
  await expect(dialog.getByTestId("library-cover-tile")).toHaveCount(2);
  await expect(dialog.getByTestId("library-cover-image")).toHaveCount(0);
  await expect(page.getByTestId("library-cover-apply")).toBeDisabled();
  // Neue Antwort: jede Vorschau wird neu beim Kern angefragt.
  const vorher = (await calls(page, "library_cover_preview")).filter((a) => a.coverId === 1).length;
  await page.evaluate(() => (window as unknown as { __coverLos: () => void }).__coverLos());
  await expect(dialog.getByTestId("library-cover-tile")).toHaveCount(8);
  await expect
    .poll(async () => (await calls(page, "library_cover_preview")).filter((a) => a.coverId === 1).length)
    .toBeGreaterThan(vorher);
});

const META_HIT = (title: string, cover_id: number | null) => ({
  title,
  subtitle: null,
  authors: ["Robert T. Kiyosaki"],
  first_publish_year: 1997,
  publisher: null,
  isbn: null,
  language: null,
  pages: null,
  cover_id,
  work_key: `/works/${title}`,
});

test("Metadaten suchen: nach dem Buchwechsel zeigt schon das erste Bild keine alten Treffer, keine Vorschau mit fremder Kennung", async ({
  page,
}) => {
  await addBooks(page, [richDad(), baseBook("book_b", "Anderes Buch", { authors: ["Bea Beispiel"] })]);
  await page.addInitScript(
    ({ png, hits }) => {
      const w = window as unknown as { __vorschau: Record<string, string>; __metaHits: unknown[] };
      w.__vorschau = { "41": png };
      w.__metaHits = hits;
    },
    { png: PNG, hits: [META_HIT("A", 41)] },
  );
  await page.goto("/");
  await page.getByRole("button", { name: "„Rich Dad Poor Dad“: Details öffnen" }).click();
  await page.getByRole("tab", { name: "Metadaten" }).click();
  await page.getByTestId("library-detail").getByTestId("library-meta-search").click();
  await expect(page.getByTestId("library-candidate-image")).toHaveCount(1);
  await page.evaluate(async () => {
    const m = await import("/src/lib/library/readerOrigin.ts");
    m.requestLibraryBook("book_b");
  });
  await expect(
    page.getByTestId("library-detail").getByRole("heading", { name: "Anderes Buch" }),
  ).toBeVisible();
  await page.waitForTimeout(300);
  await expect(page.getByTestId("library-candidate")).toHaveCount(0);
  const ids = (await calls(page, "library_cover_preview")).map((a) => a.id);
  expect(ids.length).toBeGreaterThan(0);
  expect(ids.filter((id) => id !== "book_rd")).toEqual([]);
});

test("Metadaten übernehmen: eine während des Klappentext-Abrufs verworfene Wahl wird nicht gespeichert", async ({
  page,
}) => {
  await addBooks(page, [richDad()]);
  await page.addInitScript((hits) => {
    const w = window as unknown as { __metaHits: unknown[]; __beschrHalten: boolean };
    w.__metaHits = hits;
    w.__beschrHalten = true;
  }, [META_HIT("A", null), META_HIT("B", null)]);
  await page.goto("/");
  await page.getByRole("button", { name: "„Rich Dad Poor Dad“: Details öffnen" }).click();
  await page.getByRole("tab", { name: "Metadaten" }).click();
  const detail = page.getByTestId("library-detail");
  await detail.getByTestId("library-meta-search").click();
  await expect(page.getByTestId("library-candidate")).toHaveCount(2);
  await page.getByTestId("library-candidate").first().click();
  await detail.getByRole("button", { name: "Übernehmen", exact: true }).click();
  await expect.poll(async () => (await calls(page, "library_description")).length).toBe(1);
  // Während der Klappentext lädt, wählt der Nutzer um.
  await page.getByTestId("library-candidate").nth(1).click();
  await page.evaluate(() => (window as unknown as { __beschrLos: () => void }).__beschrLos());
  await page.waitForTimeout(300);
  expect(await calls(page, "library_save")).toEqual([]);
});

test("Metadaten übernehmen: wer den Reiter verlässt, bevor der Klappentext da ist, bekommt später nichts gespeichert (lva#1392)", async ({
  page,
}) => {
  await addBooks(page, [richDad()]);
  await page.addInitScript((hits) => {
    const w = window as unknown as { __metaHits: unknown[]; __beschrHalten: boolean };
    w.__metaHits = hits;
    w.__beschrHalten = true;
  }, [META_HIT("A", null)]);
  await page.goto("/");
  await page.getByRole("button", { name: "„Rich Dad Poor Dad“: Details öffnen" }).click();
  await page.getByRole("tab", { name: "Metadaten" }).click();
  const detail = page.getByTestId("library-detail");
  await detail.getByTestId("library-meta-search").click();
  await page.getByTestId("library-candidate").first().click();
  await detail.getByRole("button", { name: "Übernehmen", exact: true }).click();
  await expect.poll(async () => (await calls(page, "library_description")).length).toBe(1);
  // Reiter verlassen: die Suche hängt aus.
  await page.getByRole("tab", { name: "Übersicht" }).click();
  await expect(page.getByTestId("library-meta-search")).toHaveCount(0);
  await page.evaluate(() => (window as unknown as { __beschrLos: () => void }).__beschrLos());
  await page.waitForTimeout(300);
  expect(await calls(page, "library_save")).toEqual([]);
});

test("Cover ändern: Antwort genau zwischen Beginn des Profilwechsels und dem nächsten Zeichnen wird verworfen", async ({
  page,
}) => {
  await addBooks(page, [richDad()]);
  await withCandidates(page);
  await serveCovers(page);
  await page.goto("/");
  await page.getByTestId("library-more-book_rd").click();
  await page.getByTestId("library-cover-book_rd").click();
  const dialog = page.getByTestId("library-cover-dialog");
  await expect(dialog.getByTestId("library-cover-tile")).toHaveCount(2);
  const m = "/src/stores/complianceStore.ts";
  await page.evaluate(async (pfad) => {
    const w = window as unknown as { __coverHalten: boolean; __profilHalten: boolean };
    w.__coverHalten = true;
    w.__profilHalten = true;
    await import(pfad);
  }, m);
  await page.getByTestId("library-cover-online").click();
  await expect
    .poll(async () => (await calls(page, "library_cover_candidates")).map((a) => a.online))
    .toEqual([false, true]);
  // Im selben Takt: Wechsel beginnt, Antwort trifft ein; React hat noch nicht
  // gezeichnet. Die Antwort darf nicht übernommen werden.
  const uebernommen = await page.evaluate(async (pfad) => {
    const w = window as unknown as { __coverLos: () => void };
    const store = (await import(pfad)).useComplianceStore;
    // Jede auch nur kurz gezeichnete Netzkachel zählt.
    let gesehen = 0;
    const beob = new MutationObserver((liste) => {
      for (const m of liste)
        for (const n of Array.from(m.addedNodes))
          if (
            n instanceof Element &&
            (n.matches('[data-testid="library-cover-placeholder"]') ||
              n.querySelector('[data-testid="library-cover-placeholder"]'))
          )
            gesehen++;
    });
    beob.observe(document.body, { childList: true, subtree: true });
    void store.getState().setProfile("none");
    w.__coverLos();
    await new Promise((r) => setTimeout(r, 300));
    beob.disconnect();
    return gesehen;
  }, m);
  expect(uebernommen).toBe(0);
  await page.waitForTimeout(300);
  await expect(dialog.getByTestId("library-cover-tile")).toHaveCount(2);
  await expect(dialog.getByTestId("library-cover-placeholder")).toHaveCount(0);
  await expect(page.getByTestId("library-cover-online")).toBeDisabled();
});

test("Cover ändern: Profilwechsel sperrt ab Beginn, verwirft die laufende Netzsuche, der Hinweis bleibt wahr", async ({
  page,
}) => {
  await addBooks(page, [richDad()]);
  await withCandidates(page);
  await serveCovers(page);
  await page.goto("/");
  await page.getByTestId("library-more-book_rd").click();
  await page.getByTestId("library-cover-book_rd").click();
  const dialog = page.getByTestId("library-cover-dialog");
  const knopf = page.getByTestId("library-cover-online");
  const hint = page.getByTestId("library-cover-online-hint");
  await expect(dialog.getByTestId("library-cover-tile")).toHaveCount(2);
  await page.evaluate(() => {
    const w = window as unknown as { __coverHalten: boolean; __profilHalten: boolean };
    w.__coverHalten = true;
    w.__profilHalten = true;
  });
  await knopf.click();
  await expect
    .poll(async () => (await calls(page, "library_cover_candidates")).map((a) => a.online))
    .toEqual([false, true]);
  // Wechsel eu → none beginnt; der Kern hat noch nicht geantwortet.
  await page.evaluate(() => {
    void import("/src/stores/complianceStore.ts").then((m) =>
      m.useComplianceStore.getState().setProfile("none"),
    );
  });
  await expect(knopf).toBeDisabled();
  await expect(hint).toContainText("Noch steht nicht fest, welches Datenschutzprofil gilt");
  // Die Netzantwort trifft während des Wechsels ein und wird verworfen.
  await page.evaluate(() => (window as unknown as { __coverLos: () => void }).__coverLos());
  await page.waitForTimeout(300);
  await expect(dialog.getByTestId("library-cover-tile")).toHaveCount(2);
  await expect(dialog.getByTestId("library-cover-placeholder")).toHaveCount(0);
  // Wechsel fertig und neu gelesen: frei, und der Hinweis sagt, dass schon
  // etwas hinausging (nicht „bisher nur lokal“).
  await page.evaluate(() => (window as unknown as { __profilLos: () => void }).__profilLos());
  await expect(knopf).toBeEnabled();
  await expect(hint).toContainText("Bei Open Library gesucht");
  await expect(hint).not.toContainText("Bisher wurde nur im Hörbuch selbst gesucht");
  await expect(knopf).toHaveText("Erneut bei Open Library suchen");
});

test("Cover ändern: scheitert das Neulesen nach dem Profilwechsel, bleibt die Suche gesperrt", async ({
  page,
}) => {
  await addBooks(page, [richDad()]);
  await withCandidates(page);
  await serveCovers(page);
  await page.goto("/");
  await page.getByTestId("library-more-book_rd").click();
  await page.getByTestId("library-cover-book_rd").click();
  const knopf = page.getByTestId("library-cover-online");
  await expect(knopf).toBeEnabled();
  await page.evaluate(async () => {
    (window as unknown as { __settingsFehler: boolean }).__settingsFehler = true;
    const m = await import("/src/stores/complianceStore.ts");
    await m.useComplianceStore.getState().setProfile("none");
  });
  await expect(knopf).toBeDisabled();
  await expect(page.getByTestId("library-cover-online-hint")).toContainText(
    "Noch steht nicht fest, welches Datenschutzprofil gilt",
  );
  await expect
    .poll(async () => (await calls(page, "library_cover_candidates")).map((a) => a.online))
    .toEqual([false]);
});

test("Cover ändern: scheitert die Netzsuche nach dem Versand, sagt der Hinweis nicht „nur lokal“", async ({
  page,
}) => {
  await addBooks(page, [richDad()]);
  await withCandidates(page);
  await serveCovers(page);
  await page.addInitScript(() => {
    (window as unknown as { __coverSperre: string }).__coverSperre = "network_error";
  });
  await page.goto("/");
  await page.getByTestId("library-more-book_rd").click();
  await page.getByTestId("library-cover-book_rd").click();
  const hint = page.getByTestId("library-cover-online-hint");
  await expect(hint).toContainText("Bisher wurde nur im Hörbuch selbst gesucht");
  await page.getByTestId("library-cover-online").click();
  await expect(hint).toContainText("Bei Open Library gesucht");
  await expect(hint).not.toContainText("Bisher wurde nur im Hörbuch selbst gesucht");
});

test("Cover ändern: Wechsel auf „Nur lokal“ während der Netzsuche verwirft die späte Antwort, Fokus auf dem Hinweis", async ({
  page,
}) => {
  await addBooks(page, [richDad()]);
  await withCandidates(page);
  await serveCovers(page);
  await page.goto("/");
  await page.getByTestId("library-more-book_rd").click();
  await page.getByTestId("library-cover-book_rd").click();
  const dialog = page.getByTestId("library-cover-dialog");
  const knopf = page.getByTestId("library-cover-online");
  const hint = page.getByTestId("library-cover-online-hint");
  await expect(dialog.getByTestId("library-cover-tile")).toHaveCount(2);
  await page.evaluate(() => ((window as unknown as { __coverHalten: boolean }).__coverHalten = true));
  // Tastatur: Knopf fokussieren und mit Enter auslösen.
  await knopf.focus();
  await page.keyboard.press("Enter");
  await expect
    .poll(async () => (await calls(page, "library_cover_candidates")).map((a) => a.online))
    .toEqual([false, true]);
  // Profil wechselt, während die Antwort noch aussteht.
  await page.evaluate(async () => {
    const w = window as unknown as { __settings: Record<string, unknown> };
    w.__settings.compliance_profile = "local_only";
    const mod = await import("/src/stores/settingsStore.ts");
    await mod.useSettingsStore.getState().refreshSettings();
  });
  await expect(knopf).toBeDisabled();
  await expect(hint).toContainText("weil das Profil „Nur lokal“ eingestellt ist");
  await expect(hint).toBeFocused();
  // Die späte Antwort kommt an und wird verworfen.
  await page.evaluate(() => (window as unknown as { __coverLos: () => void }).__coverLos());
  await page.waitForTimeout(300);
  await expect(dialog.getByTestId("library-cover-tile")).toHaveCount(2);
  await expect(dialog.getByTestId("library-cover-placeholder")).toHaveCount(0);
  await expect(hint).not.toContainText("Bei Open Library gesucht");
  // Escape schließt den Dialog.
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
});

test("Cover ändern: der Hinweis auf Englisch", async ({ page }) => {
  await page.addInitScript(() => {
    (window as unknown as { __settings: Record<string, unknown> }).__settings.app_language = "en";
  });
  await addBooks(page, [richDad()]);
  await withCandidates(page);
  await serveCovers(page);
  await page.goto("/");
  await page.getByTestId("library-more-book_rd").click();
  await page.getByTestId("library-cover-book_rd").click();
  await expect(page.getByTestId("library-cover-online-hint")).toHaveText(
    "So far only the audiobook itself was searched. On click the app queries Open Library " +
      '(openlibrary.org, Internet Archive, USA) and sends the title "Rich Dad Poor Dad" and the authors ' +
      '"Robert T. Kiyosaki". For the preview images the app sends the cover IDs to ' +
      "covers.openlibrary.org and follows possible redirects to archive.org and servers under " +
      "*.us.archive.org. Without a click nothing leaves this device.",
  );
  await expect(page.getByTestId("library-cover-online")).toHaveText("Search Open Library");
});

test("Cover ändern: das Bild aus dem Hörbuch übernehmen, eigenes Bild von der Platte", async ({
  page,
}) => {
  await addBooks(page, [richDad()]);
  await withCandidates(page);
  await serveCovers(page);
  await page.goto("/");
  await page.getByTestId("library-more-book_rd").click();
  await page.getByTestId("library-cover-book_rd").click();
  const dialog = page.getByTestId("library-cover-dialog");
  await dialog.locator('[data-cover="audio"]').click();
  await page.getByTestId("library-cover-apply").click();
  await expect.poll(() => calls(page, "library_cover_from_audio")).toEqual([{ id: "book_rd" }]);
  // Eigenes Bild: Dateiauswahl, dann sofort übernommen.
  await page.evaluate(() => {
    (window as unknown as { __pick: string }).__pick = "C:/Bilder/rich-dad.jpg";
  });
  await page.getByTestId("library-more-book_rd").click();
  await page.getByTestId("library-cover-book_rd").click();
  // Jetzt hat das Buch ein Cover: „Generiert“ steht zur Wahl.
  await expect(page.locator('[data-cover="generated"]')).toBeVisible();
  await page.getByTestId("library-cover-file").click();
  await expect.poll(() => calls(page, "library_cover_from_file")).toEqual([
    { id: "book_rd", path: "C:/Bilder/rich-dad.jpg" },
  ]);
  await expect(page.getByTestId("library-cover-dialog")).toHaveCount(0);
});

test("Produktseite: Klick aufs Cover öffnet die Auswahl, im dunklen Erscheinungsbild", async ({
  page,
}) => {
  await page.addInitScript(() => {
    (window as unknown as { __settings: { theme: string } }).__settings.theme = "dark";
  });
  await addBooks(page, [richDad()]);
  await withCandidates(page);
  await serveCovers(page);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await page.getByRole("button", { name: "„Rich Dad Poor Dad“: Details öffnen" }).click();
  await page.getByTestId("library-detail-cover").click();
  const dialog = page.getByTestId("library-cover-dialog");
  await page.getByTestId("library-cover-online").click();
  await expect(dialog.getByTestId("library-cover-tile")).toHaveCount(8);
  await dialog.locator('[data-cover="ol-1"]').click();
  await expect(page.getByTestId("library-cover-apply")).toBeEnabled();
  await page.waitForTimeout(400); // Übergang der Knopffarbe abwarten
  await page.screenshot({ path: `${VORSCHAU}/cover-dialog-1440-dunkel.png` });
  await page.getByTestId("library-cover-apply").click();
  await expect.poll(() => calls(page, "library_cover_fetch")).toEqual([
    { id: "book_rd", coverId: 1, isbn: "9781612680194" },
  ]);
  await page.screenshot({ path: `${VORSCHAU}/produktseite-mit-cover-1440-dunkel.png` });
});

test("Titel bearbeiten: Stift auf der Produktseite, Vorschlag ohne ASIN, Enter speichert", async ({
  page,
}) => {
  await addBooks(page, [richDad("Rich Dad Poor Dad B0DD7W1VFS LC 128 44100 Stereo")]);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await page
    .getByRole("button", {
      name: "„Rich Dad Poor Dad B0DD7W1VFS LC 128 44100 Stereo“: Details öffnen",
    })
    .click();
  await page.getByTestId("library-title-edit").click();
  const input = page.getByTestId("library-title-input");
  await expect(input).toBeFocused();
  await expect(input).toHaveValue("Rich Dad Poor Dad B0DD7W1VFS LC 128 44100 Stereo");
  await expect(page.getByTestId("library-title-suggestion")).toContainText("Rich Dad Poor Dad");
  await page.screenshot({ path: `${VORSCHAU}/titel-bearbeiten-1440.png` });
  await page.getByTestId("library-title-suggestion").click();
  await expect(input).toHaveValue("Rich Dad Poor Dad");
  await expect(page.getByTestId("library-title-suggestion")).toHaveCount(0);
  await input.press("End");
  await input.type(" (Hörbuch)");
  await input.press("Enter");
  await expect
    .poll(async () => (await calls(page, "library_save")).map((a) => (a.book as { title: string }).title))
    .toEqual(["Rich Dad Poor Dad (Hörbuch)"]);
  await expect(page.getByTestId("library-title-editor")).toHaveCount(0);
  await expect(page.locator(".library-hero__title")).toHaveText("Rich Dad Poor Dad (Hörbuch)");
});

test("Titel bearbeiten über ⋮: Produktseite öffnet mit dem Titelfeld, Esc bricht ab", async ({
  page,
}) => {
  await addBooks(page, [richDad()]);
  await page.goto("/");
  await page.getByTestId("library-more-book_rd").click();
  await page.getByTestId("library-title-book_rd").click();
  const input = page.getByTestId("library-title-input");
  await expect(input).toBeFocused();
  // Unverändert: Speichern bleibt aus, kein Vorschlag.
  await expect(page.getByTestId("library-title-save")).toBeDisabled();
  await expect(page.getByTestId("library-title-suggestion")).toHaveCount(0);
  await input.press("Escape");
  await expect(page.getByTestId("library-title-editor")).toHaveCount(0);
  await expect(page.getByTestId("library-detail")).toBeVisible();
  expect(await calls(page, "library_save")).toEqual([]);
});

test("390 px: Cover-Auswahl und Titelfeld ohne waagerechte Scrollleiste, Ziele ≥ 44 px", async ({
  page,
}) => {
  await addBooks(page, [
    {
      ...richDad("Rich Dad Poor Dad B0DD7W1VFS LC 128 44100 Stereo"),
      cover_source: "openlibrary",
      cover_path: "C:/lib/book_rd/cover.jpg?v=1",
    },
  ]);
  await withCandidates(page);
  await serveCovers(page);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/");
  await page.getByTestId("library-more-book_rd").click();
  await page.getByTestId("library-title-book_rd").click();
  const field = page.getByTestId("library-title-input");
  await expect(field).toBeVisible();
  // Mehrzeilig: der lange Rohtitel ist ganz sichtbar, nichts abgeschnitten.
  const fit = await field.evaluate((el: HTMLTextAreaElement) => ({
    full: el.scrollHeight <= el.clientHeight + 1 && el.scrollWidth <= el.clientWidth + 1,
    lines: el.clientHeight / parseFloat(getComputedStyle(el).lineHeight),
  }));
  expect(fit.full).toBe(true);
  expect(fit.lines).toBeGreaterThanOrEqual(1.9);
  await expect(page.getByTestId("library-title-suggestion")).toContainText(
    "Vorschlag übernehmen: Rich Dad Poor Dad",
  );
  for (const id of ["library-title-suggestion", "library-title-save"]) {
    const box = (await page.getByTestId(id).boundingBox())!;
    expect(box.height, id).toBeGreaterThanOrEqual(44);
  }
  const noScroll = () =>
    page.evaluate(() => {
      const els = [document.documentElement, ...document.querySelectorAll<HTMLElement>("main, [role=dialog]")];
      return els.every((e) => e.scrollWidth <= e.clientWidth + 1);
    });
  expect(await noScroll()).toBe(true);
  await page.screenshot({ path: `${VORSCHAU}/titel-bearbeiten-390.png` });
  await page.getByRole("button", { name: "Abbrechen" }).click();
  // Fokus kehrt auf den Stift zurück; auch er ist groß genug.
  await expect(page.getByTestId("library-title-edit")).toBeFocused();
  // Alle Knöpfe der Produktseite (Stift, Kurzbuch „Transkribieren“ …) ≥ 44 px hoch.
  for (const b of await page
    .locator(".library-hero__title-edit, .library-kurzbuch__actions button, .library-hero .library-actions button")
    .all()) {
    const box = (await b.boundingBox())!;
    expect(box.height, await b.innerText()).toBeGreaterThanOrEqual(44);
  }
  const pen = (await page.getByTestId("library-title-edit").boundingBox())!;
  expect(pen.width).toBeGreaterThanOrEqual(44);
  await page.getByTestId("library-detail-cover").click();
  const dialog = page.getByTestId("library-cover-dialog");
  await page.getByTestId("library-cover-online").click();
  // Aktuell + Generiert + Hörbuch + 6 Ausgaben (Platzhalter).
  await expect(dialog.getByTestId("library-cover-tile")).toHaveCount(9);
  await expect(page.getByTestId("library-cover-restore")).toBeVisible();
  expect(await noScroll()).toBe(true);
  // Schließen-X ausdrücklich (Codex-Auflage): ≥ 44 × 44 px bei 390 px.
  const closeX = page.locator(".lv-dialog .fui-DialogTitle__action button");
  await expect(closeX).toHaveCount(1);
  const xBox = (await closeX.boundingBox())!;
  console.log(`Schließen-X bei 390 px: ${xBox.width} × ${xBox.height} px`);
  expect(xBox.width).toBeGreaterThanOrEqual(44);
  expect(xBox.height).toBeGreaterThanOrEqual(44);
  // Jeder Knopf im Dialog, auch Schließen-X, Übernehmen, Abbrechen, Eigenes Bild.
  const buttons = page.getByRole("dialog").getByRole("button");
  expect(await buttons.count()).toBeGreaterThanOrEqual(13);
  for (const b of await buttons.all()) {
    await b.scrollIntoViewIfNeeded();
    const box = (await b.boundingBox())!;
    const name = (await b.getAttribute("aria-label")) ?? (await b.innerText());
    expect(box.height, name).toBeGreaterThanOrEqual(44);
    expect(box.width, name).toBeGreaterThanOrEqual(44);
  }
  await expect(page.getByTestId("library-cover-consequence")).toContainText("Abbrechen");
  await dialog.locator('[data-cover="ol-2"]').click();
  await expect(page.getByTestId("library-cover-consequence")).toContainText(
    "ersetzt das bisherige Cover",
  );
  // Mobil stehen Titel, Jahr und Verlag vollständig da.
  await expect(dialog.locator('[data-cover="ol-5"] .library-meta')).toHaveText(
    "Rich Dad Poor Dad (dt.) · 2014 · FinanzBuch",
  );
  const clipped = await dialog
    .locator('[data-cover="ol-5"] .library-meta')
    .evaluate((el) => el.scrollHeight > el.clientHeight + 1);
  expect(clipped).toBe(false);
  await expect(page.getByTestId("library-cover-apply")).toBeEnabled();
  await page.locator(".library-cover-pick__grid").evaluate((el) => el.scrollTo(0, 0));
  await page.locator(".lv-dialog__content").evaluate((el) => el.scrollTo(0, 0));
  await page.waitForTimeout(400); // Übergang der Knopffarbe abwarten
  await page.screenshot({ path: `${VORSCHAU}/cover-dialog-390.png` });
});

test("Cover ändern: generiertes Cover wiederherstellen mit einem Klick", async ({ page }) => {
  await addBooks(page, [
    { ...richDad(), cover_source: "audio", cover_path: "C:/lib/book_rd/cover.jpg?v=1" },
  ]);
  await withCandidates(page);
  await serveCovers(page);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await page.getByTestId("library-more-book_rd").click();
  await page.getByTestId("library-cover-book_rd").click();
  const dialog = page.getByTestId("library-cover-dialog");
  await expect(dialog.locator('[data-cover="current"]')).toContainText("Aus dem Hörbuch");
  await expect(dialog.locator('[data-cover="generated"]')).toBeVisible();
  await expect(page.getByTestId("library-cover-consequence")).toBeVisible();
  await page.waitForTimeout(400);
  await page.screenshot({ path: `${VORSCHAU}/cover-dialog-wiederherstellen-1440.png` });
  await page.getByTestId("library-cover-restore").click();
  await expect.poll(() => calls(page, "library_cover_clear")).toEqual([{ id: "book_rd" }]);
  await expect(dialog).toHaveCount(0);
});

test("Neues Hörbuch ablegen: ein eingebettetes Cover wird gleich übernommen (lokal)", async ({
  page,
}) => {
  let net = 0;
  await page.route(/openlibrary\.org/, (route) => {
    net++;
    return route.abort();
  });
  await page.goto("/");
  const free = await centerOf(page, page.getByRole("heading", { name: /Alle Titel/ }));
  await emit(page, "tauri://drag-drop", {
    paths: ["C:/Hoerbuecher/Franz Kafka - Der Prozess.m4b"],
    position: free,
  });
  await expect.poll(async () => (await calls(page, "library_cover_from_audio")).length).toBe(1);
  // Ins Netz geht dabei nichts.
  expect(await calls(page, "library_cover_candidates")).toEqual([]);
  expect(await calls(page, "library_cover_fetch")).toEqual([]);
  expect(await calls(page, "library_metadata_search")).toEqual([]);
  expect(net).toBe(0);
});

test("Titel per Stift bei offenem Metadatenformular: Formular-Speichern setzt ihn nicht zurück", async ({
  page,
}) => {
  await addBooks(page, [richDad("Rich Dad Poor Dad B0DD7W1VFS")]);
  await page.goto("/");
  await page.getByRole("button", { name: "„Rich Dad Poor Dad B0DD7W1VFS“: Details öffnen" }).click();
  await page.getByRole("tab", { name: "Metadaten" }).click();
  await page.getByLabel("Verlag").fill("Plata");
  await page.getByTestId("library-title-edit").click();
  await page.getByTestId("library-title-input").fill("Rich Dad Poor Dad");
  await page.getByTestId("library-title-input").press("Enter");
  await expect(page.getByTestId("library-title-editor")).toHaveCount(0);
  await page.getByRole("button", { name: "Speichern", exact: true }).click();
  await expect
    .poll(async () => (await calls(page, "library_save")).map((a) => (a.book as { title: string; publisher: string | null }).title + "|" + (a.book as { publisher: string | null }).publisher))
    .toEqual(["Rich Dad Poor Dad|null", "Rich Dad Poor Dad|Plata"]);
});

test("Anhängen weiterer Teile holt ein bewusst entferntes Cover nicht zurück", async ({ page }) => {
  await addBooks(page, [richDad()]);
  await page.addInitScript(() => {
    (window as unknown as { __pick: string[] }).__pick = ["C:/Hoerbuecher/Teil 2.mp3"];
  });
  await page.goto("/");
  await page.getByRole("button", { name: "„Rich Dad Poor Dad“: Details öffnen" }).click();
  await page.getByRole("tab", { name: "Fassungen" }).click();
  await page.getByRole("button", { name: /Teile anhängen/ }).click();
  await expect.poll(async () => (await calls(page, "library_audio_import_tracks")).length).toBe(1);
  expect(await calls(page, "library_cover_from_audio")).toEqual([]);
});

test("Favoriten: Stern oben rechts (≥ 44 px) holt das Buch nach vorn und filtert", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/");
  const cards = page.getByTestId("library-card");
  await expect(cards).toHaveCount(3);
  const titles = () =>
    cards.locator(".library-title").allInnerTexts();
  // Zuletzt gehört: Effi (40 %), dann nach Hinzufügen.
  expect(await titles()).toEqual(["Effi Briest", "Die Verwandlung", "Der Schimmelreiter"]);

  const star = page.getByTestId("library-star-book_2");
  await expect(star).toHaveAttribute("aria-pressed", "false");
  await expect(star).toHaveAccessibleName("Favorit: „Der Schimmelreiter“");
  const box = (await star.boundingBox())!;
  expect(box.width).toBeGreaterThanOrEqual(44);
  expect(box.height).toBeGreaterThanOrEqual(44);
  // Oben rechts auf dem Cover.
  const cover = (await cards
    .filter({ hasText: "Der Schimmelreiter" })
    .locator(".library-card__open")
    .boundingBox())!;
  expect(box.y - cover.y).toBeLessThan(8);
  expect(cover.x + cover.width - (box.x + box.width)).toBeLessThan(8);

  await star.click();
  await expect(page.getByTestId("library-star-book_2")).toHaveAttribute("aria-pressed", "true");
  const saved = (await calls(page, "library_save")).at(-1) as { book: { id: string; favorite: boolean } };
  expect(saved.book).toMatchObject({ id: "book_2", favorite: true });
  await expect.poll(titles).toEqual(["Der Schimmelreiter", "Effi Briest", "Die Verwandlung"]);
  await page.screenshot({ path: shot("bibliothek-favorit-390.png") });

  // Filter „Favoriten“ zeigt nur ihn.
  await page.getByTestId("library-filter-favorites").click();
  await expect(cards).toHaveCount(1);
  await expect(cards.first()).toContainText("Der Schimmelreiter");
  await expect(page.getByTestId("library-filter-favorites")).toContainText("1");

  // Wieder entfernen.
  await page.getByTestId("library-filter-all").click();
  await page.getByTestId("library-star-book_2").click();
  await expect(page.getByTestId("library-star-book_2")).toHaveAttribute("aria-pressed", "false");
  await expect.poll(titles).toEqual(["Effi Briest", "Die Verwandlung", "Der Schimmelreiter"]);
});

for (const [width, height, theme] of [
  [390, 844, "hell"],
  [390, 844, "dunkel"],
  [1440, 900, "hell"],
  [1440, 900, "dunkel"],
] as const) {
  test(`Stern und Auswahl ${width} ${theme}: ≥ 44 × 44 px, ohne Überlappung; Papierkorb mit Stern`, async ({
    page,
  }) => {
    if (theme === "dunkel")
      await page.addInitScript(() => {
        (window as unknown as { __settings: { theme: string } }).__settings.theme = "dark";
      });
    await page.setViewportSize({ width, height });
    await page.goto("/");
    await page.getByTestId("library-star-book_2").click();
    await expect(page.getByTestId("library-star-book_2")).toHaveAttribute("aria-pressed", "true");
    const card = page.locator('[data-drop-book="book_2"]');
    const r = (b: { x: number; y: number; width: number; height: number }) => ({
      x: Math.round(b.x),
      y: Math.round(b.y),
      breite: Math.round(b.width),
      hoehe: Math.round(b.height),
    });
    const overlap = (
      a: { x: number; y: number; width: number; height: number },
      b: { x: number; y: number; width: number; height: number },
    ) =>
      a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;
    const star = (await page.getByTestId("library-star-book_2").boundingBox())!;
    const play = await card.locator(".library-card__play").boundingBox();
    const cover = (await card.locator(".library-card__open").boundingBox())!;
    expect(star.width).toBeGreaterThanOrEqual(44);
    expect(star.height).toBeGreaterThanOrEqual(44);
    // Stern liegt auf dem Cover der Karte, nicht über dem Abspielknopf.
    expect(star.x).toBeGreaterThanOrEqual(cover.x - 1);
    expect(star.x + star.width).toBeLessThanOrEqual(cover.x + cover.width + 1);
    if (play) expect(overlap(star, play)).toBe(false);

    // Auswahlmodus: Checkbox ≥ 44 × 44, Stern und Abspielknopf ausgeblendet.
    await page.getByTestId("library-select-start").click();
    const check = card.locator(".library-select");
    const box = (await check.boundingBox())!;
    // Die Auswahlleiste verschiebt das Raster; verglichen wird relativ zum Cover.
    const coverSel = (await card.locator(".library-card__open").boundingBox())!;
    const rel = (
      b: { x: number; y: number; width: number; height: number },
      c: { x: number; y: number },
    ) => ({ x: b.x - c.x, y: b.y - c.y, width: b.width, height: b.height });
    const starRel = rel(star, cover);
    const boxRel = rel(box, coverSel);
    expect(box.width).toBeGreaterThanOrEqual(44);
    expect(box.height).toBeGreaterThanOrEqual(44);
    expect(boxRel.x).toBeGreaterThanOrEqual(-1);
    expect(boxRel.y).toBeGreaterThanOrEqual(-1);
    expect(boxRel.x + boxRel.width).toBeLessThanOrEqual(coverSel.width + 1);
    await expect(page.getByTestId("library-star-book_2")).toHaveCount(0);
    await expect(card.locator(".library-card__play")).toHaveCount(0);
    // Checkbox (links oben) und Stern (rechts oben) teilen sich keine Fläche.
    expect(overlap(boxRel, starRel)).toBe(false);
    if (play) expect(overlap(boxRel, rel(play, cover))).toBe(false);
    for (const other of await page.locator(".library-select").all()) {
      if ((await other.boundingBox())!.x === box.x && (await other.boundingBox())!.y === box.y) continue;
      expect(overlap(box, (await other.boundingBox())!)).toBe(false);
    }
    await check.locator("input").check();
    await page.screenshot({ path: shot(`auswahl-stern-${width}-${theme}.png`) });
    writeFileSync(
      shot(`stern-auswahl-${width}-${theme}.json`),
      JSON.stringify(
        {
          breite: width,
          theme,
          hinweis: "x/y relativ zur linken oberen Ecke des Covers",
          cover: { breite: Math.round(cover.width), hoehe: Math.round(cover.height) },
          stern: r(starRel),
          auswahl: r(boxRel),
          abspielen: play && r(rel(play, cover)),
        },
        null,
        2,
      ) + "\n",
    );

    // Papierkorb mit Stern: anderen Eintrag entfernen, Favorit bleibt mit Stern sichtbar.
    await page.getByTestId("library-select-end").click();
    await page.getByTestId("library-more-book_1").click();
    await page.getByTestId("library-remove-book_1").click();
    await page.getByTestId("library-remove-confirm").click();
    await expect(page.getByTestId("library-star-book_2")).toHaveAttribute("aria-pressed", "true");
    await page.getByTestId("library-trash-open").click();
    await expect(page.getByTestId("library-trash-item")).toHaveCount(1);
    await expect(page.locator("[data-sonner-toast]")).toHaveCount(0);
    await page.screenshot({ path: shot(`papierkorb-stern-${width}-${theme}.png`) });
  });
}

// Patrick 03.11.: Weitermachen kompakt, ganze Karte öffnet die Produktseite.
test("Weitermachen: kompakte Karte, Klick irgendwo auf die Karte öffnet die Produktseite", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const card = page.getByTestId("library-continue-card").filter({ hasText: "Effi Briest" });
  await expect(card).toBeVisible();
  const box = (await card.boundingBox())!;
  expect(box.width).toBeLessThanOrEqual(420);
  await expect(card.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "40");
  await page.screenshot({ path: shot("bibliothek-weitermachen-1440.png") });
  // Unten links auf den Fortschritt, nicht auf den Titel: öffnet trotzdem.
  await card.click({ position: { x: box.width / 2, y: box.height - 14 } });
  await expect(
    page.getByTestId("library-detail").getByRole("heading", { name: "Effi Briest" }),
  ).toBeVisible();
});

test("Weitermachen 390: eine Spalte, keine waagerechte Scrollleiste, Lesen ≥ 44 px", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/");
  const card = page.getByTestId("library-continue-card").first();
  await expect(card).toBeVisible();
  const quick = card.getByTestId("library-read-quick");
  const q = (await quick.boundingBox())!;
  expect(q.width).toBeGreaterThanOrEqual(44);
  expect(q.height).toBeGreaterThanOrEqual(44);
  expect(
    await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth),
  ).toBe(true);
});

const nav = (page: Page, name: string) =>
  page.getByRole("navigation").getByRole("button", { name, exact: true });

test("Hin und her zwischen Bibliothek und Vorlesen: kein Neuladen, Zustand bleibt, Buchtitel oben", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const search = page.getByRole("searchbox").or(page.getByPlaceholder(/Titel, Autor/)).first();
  await search.fill("Effi");
  await expect(page.getByTestId("library-card")).toHaveCount(1);

  await nav(page, "Vorlesen").click();
  await expect(page.getByTestId("reader-book").or(page.locator(".tts-workspace")).first()).toBeVisible();
  // Geöffnetes Buch steht in der Titelleiste.
  const context = page.locator(".lv-titlebar").getByTestId("page-context");
  await expect(context).toContainText("Effi Briest");
  await expect(context).toHaveAttribute("aria-label", "Geöffnetes Buch: Effi Briest");
  await page.screenshot({ path: shot("vorlesen-buchtitel-1440.png") });
  // Merkmal am Lesetext: überlebt nur, wenn Vorlesen nicht neu eingehängt wird.
  await page.getByTestId("reader-book").evaluate((el) => el.setAttribute("data-probe", "1"));

  await nav(page, "Bibliothek").click();
  // Die Suche ist noch da, der Buchtitel des Vorlesens nicht mehr.
  await expect(search).toHaveValue("Effi");
  await expect(page.getByTestId("library-card")).toHaveCount(1);
  await expect(page.locator(".lv-titlebar").getByTestId("page-context")).toHaveCount(0);
  // Hinzufügen ist dezent: nur das Plus, der Name steht im Tooltip.
  const add = page.locator(".lv-titlebar").getByRole("button", { name: /Hinzufügen/ });
  await expect(add).toHaveCount(1);
  await expect(add).toHaveText("");

  await nav(page, "Vorlesen").click();
  await expect(context).toContainText("Effi Briest");
  // Nicht neu eingehängt: derselbe Lesetext, sofort sichtbar, nichts geleert.
  await expect(page.locator("[data-testid=reader-book][data-probe='1']")).toBeVisible({
    timeout: 1000,
  });
  // Die Werkzeuge der verdeckten Bibliothek bleiben aus der Titelleiste.
  await expect(
    page.locator(".lv-titlebar").getByRole("button", { name: /Hinzufügen/ }),
  ).toHaveCount(0);
});

test("Vorlesen bleibt erhalten und übernimmt trotzdem ein anderes Buch aus der Bibliothek", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await nav(page, "Vorlesen").click();
  const context = page.locator(".lv-titlebar").getByTestId("page-context");
  await expect(context).toContainText("Effi Briest");
  await nav(page, "Bibliothek").click();
  await page
    .getByTestId("library-card")
    .filter({ hasText: "Die Verwandlung" })
    .getByTestId("library-play")
    .click();
  await expect(context).toContainText("Die Verwandlung");
  await expect
    .poll(async () =>
      (await calls(page, "tts_speak_text")).length +
      (await calls(page, "tts_speak_resume")).length,
    )
    .toBeGreaterThan(0);
});

test("Profilmenü: kein Kontingent, Modelle führt direkt zur Verwaltung", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await oeffneProfilmenue(page);
  const menue = page.locator(".wai-konto-menue");
  await expect(menue.locator("[data-profilmenue=kontingent]")).toHaveCount(0);
  await expect(menue.getByText(/Kontingent/)).toHaveCount(0);
  await menue.getByRole("button", { name: "Modelle", exact: true }).click();
  await expect(menue).toHaveCount(0);
  await expect
    .poll(() => page.evaluate(() => window.localStorage.getItem("lva.ui.section")))
    .toBe("models");
});

// Belege für die Abnahme (Patrick 03.11.): Weitermachen mit drei Büchern,
// Buchtitel im Vorlesen, Profilmenü – 390/1440, hell/dunkel.
for (const [width, height] of [
  [1440, 900],
  [390, 844],
] as const) {
  for (const theme of ["hell", "dunkel"] as const) {
    test(`Belege Weitermachen und Buchtitel ${width} ${theme}`, async ({ page }) => {
      await page.addInitScript((dark) => {
        const w = window as unknown as { __settings: { theme: string } };
        if (dark) w.__settings.theme = "dark";
        const now = Date.now();
        window.localStorage.setItem(
          "lva.ui.progress.text:page_3:original",
          JSON.stringify({ offset: 120, length: 1000, heard: [[0, 120]], read: [], updated: now - 5000 }),
        );
        window.localStorage.setItem(
          "lva.ui.progress.audio:book_2",
          JSON.stringify({ offset: 1800000, length: 31260000, unit: "ms", heard: [[0, 1800000]], read: [], updated: now - 9000 }),
        );
      }, theme === "dunkel");
      await page.setViewportSize({ width, height });
      await page.goto("/");
      await expect(page.getByTestId("library-continue-card")).toHaveCount(3);
      await expect(page.getByTestId("library-continue-card").first()).toBeVisible();
      await page.screenshot({ path: shot(`vorschau-weitermachen-${width}-${theme}.png`) });
      if (width < 768) await page.locator(".lv-titlebar__hamburger").click();
      await nav(page, "Vorlesen").click();
      await expect(page.locator(".lv-titlebar").getByTestId("page-context")).toBeVisible();
      await page.screenshot({ path: shot(`vorschau-vorlesen-titel-${width}-${theme}.png`) });
      expect(
        await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth),
      ).toBe(true);
      await oeffneProfilmenue(page);
      await page.screenshot({ path: shot(`vorschau-profilmenue-${width}-${theme}.png`) });
    });
  }
}

// Codex-Auflagen (03.11.): Spielerleiste bei 390 ganz sichtbar, Tooltip des
// Plus, Touchziele ≥ 44 px mit Messwerten.
for (const theme of ["hell", "dunkel"] as const) {
  test(`390 ${theme}: Spielerleiste im Vorlesen vollständig über der Statusleiste`, async ({
    page,
  }) => {
    if (theme === "dunkel")
      await page.addInitScript(() => {
        (window as unknown as { __settings: { theme: string } }).__settings.theme = "dark";
      });
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto("/");
    await page.locator(".lv-titlebar__hamburger").click();
    await nav(page, "Vorlesen").click();
    const player = page.getByTestId("reader-player");
    await expect(player).toBeVisible();
    const status = (await page.locator(".lv-statusbar").boundingBox())!;
    const buttons = await player.locator("button:visible").all();
    expect(buttons.length).toBeGreaterThan(3);
    for (const b of buttons) {
      const box = (await b.boundingBox())!;
      expect(box.y + box.height, await b.getAttribute("aria-label")).toBeLessThanOrEqual(status.y + 0.5);
      expect(box.y).toBeGreaterThanOrEqual(0);
    }
    await page.screenshot({ path: shot(`vorschau-vorlesen-titel-390-${theme}.png`) });
    // Ganz nach unten gerollt: der Inhalt (Seitenfußzeile) steht vollständig
    // über der festen Spielerleiste (Codex 03.11.).
    await page.locator("#workspace-content").evaluate((el) => (el.scrollTop = el.scrollHeight));
    const footer = page.getByTestId("reader-book").getByText("Seite 1 von 1");
    await expect(footer).toBeVisible();
    const f = (await footer.boundingBox())!;
    const p = (await player.boundingBox())!;
    expect(f.y + f.height).toBeLessThanOrEqual(p.y);
    await page.screenshot({ path: shot(`vorschau-vorlesen-titel-390-${theme}-unten.png`) });
  });
}

test("Plus in der Titelleiste: Tooltip „Hinzufügen“ beim Überfahren", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const add = page.getByTestId("library-add");
  await add.hover();
  await expect(page.getByRole("tooltip").filter({ hasText: "Hinzufügen" })).toBeVisible();
  await page.screenshot({ path: shot("vorschau-plus-tooltip-1440-hell.png") });
});

test("Touchziele ≥ 44 px: Plus, Weitermachen-Karte, Profilmenü (390), Messwerte", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/");
  const messung: string[] = [];
  const pruefe = async (name: string, loc: import("@playwright/test").Locator) => {
    const b = (await loc.boundingBox())!;
    messung.push(`${name}: ${Math.round(b.width)} × ${Math.round(b.height)} px`);
    expect(b.width, name).toBeGreaterThanOrEqual(44);
    expect(b.height, name).toBeGreaterThanOrEqual(44);
  };
  await pruefe("Plus (Hinzufügen)", page.getByTestId("library-add"));
  const card = page.getByTestId("library-continue-card").first();
  await pruefe("Weitermachen-Karte", card);
  await pruefe("Weitermachen-Karte: Lesen/Abspielen", card.locator(".library-ccard__play"));
  await oeffneProfilmenue(page);
  for (const id of ["benachrichtigungen", "modelle", "integrationen", "einstellungen", "hilfe"])
    await pruefe(`Profilmenü ${id}`, page.locator(`.wai-konto-menue [data-profilmenue=${id}]`));
  writeFileSync(shot("touchziele-390.txt"), messung.join("\n") + "\n");
  console.log(messung.join("\n"));
});


test("Erhaltenes Vorlesen übernimmt still einen in der Bibliothek geänderten Text", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await nav(page, "Vorlesen").click();
  await expect(page.getByTestId("reader-book")).toContainText("In Front des Herrenhauses");
  await nav(page, "Bibliothek").click();
  await page.waitForTimeout(700);
  await page.evaluate(() => {
    (window as unknown as { __pageText: Record<string, string> }).__pageText.page_1 =
      "# Effi Briest\n\nZusammengeführt aus der Bibliothek.";
  });
  await nav(page, "Vorlesen").click();
  await expect(page.getByTestId("reader-book")).toContainText("Zusammengeführt aus der Bibliothek");
});

/**
 * Vorbestehend, nicht Teil von lva#530 (Codex Runde 6, Fälle 4 und 5): Texte, die
 * ein Fremdschreiber zwischendurch an der Seite ändert, gehen beim Zurückrollen
 * eines Anhängens (4) bzw. beim Zusammenführen (5) verloren, weil beide mit
 * einem früher gelesenen Stand arbeiten. Die Tests beschreiben das gewünschte
 * Verhalten (die Änderung bleibt) und sind als erwarteter Fehlschlag markiert;
 * auf origin/main schlagen sie genauso fehl. Siehe lva#546.
 */
test("Anhängen scheitert und rollt zurück: eine zwischendurch geänderte Seite behält ihren Text", async ({
  page,
}) => {
  test.fail(true, "vorbestehend auf main (Text bei fremden Schreibern), lva#546");
  const { text, sync } = followText();
  await addBooks(page, [
    baseBook("book_m", "Der Prozess", {
      authors: ["Franz Kafka"],
      text: { page_id: "page_m", origin: "transcript", source_name: null },
      ...multiAudio(
        "book_m",
        [
          track(1, "Teil 1", 10_000),
          track(2, "Teil 2", 20_000),
          track(3, "Teil 3", 15_000, "m31"),
        ],
        sync,
      ),
    }),
  ]);
  await page.addInitScript(
    ([t]) => {
      const w = window as unknown as Record<string, any>;
      w.__pageText["page_m"] = t;
      w.__jobs.push("m31");
      w.__jobStatus["m31"] = "ready";
      w.__segments["m31"] = [
        { segment_index: 0, text: "Neu.", start_ms: 2000, end_ms: 3000, channel: 0, speaker_index: null },
      ];
      // Zustand der Seiten wie im Kern; beim Speichern des Buchs (scheitert einmal)
      // ändert ein Fremdschreiber zwischendurch den Text der Seite.
      const internals = w.__TAURI_INTERNALS__;
      const orig = internals.invoke;
      const store: Record<string, string> = {};
      let saves = 0;
      let failed = false;
      internals.invoke = async (cmd: string, args: Record<string, any>) => {
        if (cmd === "page_state_load" && store[args.id]) {
          await orig(cmd, args);
          return store[args.id];
        }
        if (cmd === "page_state_save") {
          const result = await orig(cmd, args);
          store[args.id] = args.state;
          if (++saves === 2) w.__nachRollback = args.state;
          return result;
        }
        if (cmd === "library_save" && !failed) {
          failed = true;
          store["page_m"] = JSON.stringify({
            ...JSON.parse(store["page_m"]),
            text: "Fremd geändert.",
          });
          throw "Platte voll";
        }
        return orig(cmd, args);
      };
    },
    [text],
  );
  await page.goto("/");
  await expect
    .poll(
      async () =>
        page.evaluate(() => (window as unknown as { __nachRollback?: string }).__nachRollback ?? null),
      { timeout: 15_000 },
    )
    .not.toBeNull();
  const after = await page.evaluate(
    () => (window as unknown as { __nachRollback: string }).__nachRollback,
  );
  expect(JSON.parse(after).text).toBe("Fremd geändert.");
});

test("Zusammenführen: eine zwischendurch geänderte Seite des Ziels behält ihren Text", async ({
  page,
}) => {
  test.fail(true, "vorbestehend auf main (Text bei fremden Schreibern), lva#546");
  const titles = [2, 1].map(
    (n) => `Robert Kiyosaki - Rich Dad Poor Dad Disc 3 - ${pad(n)} - Track ${pad(n)}`,
  );
  await addBooks(page, [
    partWithTranscript("book_t2", titles[0], 60_000),
    partWithTranscript("book_t1", titles[1], 30_000),
  ]);
  await page.addInitScript((titles) => {
    const w = window as unknown as Record<string, any>;
    w.__pageText.page_book_t1 = `# ${titles[1]}\n\nAnfang des Buchs.`;
    w.__pageText.page_book_t2 = `# ${titles[0]}\n\nZweiter Teil.`;
    // Zustand der Seiten wie im Kern; nachdem die Texte gelesen sind (beim
    // Zusammenführen der Hörbücher), ändert ein Fremdschreiber die Seite des Ziels.
    const internals = w.__TAURI_INTERNALS__;
    const orig = internals.invoke;
    const store: Record<string, string> = {};
    internals.invoke = async (cmd: string, args: Record<string, any>) => {
      if (cmd === "page_state_load" && store[args.id]) {
        await orig(cmd, args);
        return store[args.id];
      }
      if (cmd === "page_state_save") {
        const result = await orig(cmd, args);
        store[args.id] = args.state;
        if (args.id === "page_book_t1") w.__gespeichert = args.state;
        return result;
      }
      if (cmd === "library_merge_audio")
        store["page_book_t1"] = JSON.stringify({
          text: "Fremd geändert.",
          tab: "original",
        });
      return orig(cmd, args);
    };
  }, titles);
  await page.setViewportSize({ width: 1440, height: 900 });
  await unlockMerge(page);
  await page.goto("/");
  await page.getByTestId("library-select-start").click();
  for (const id of ["book_t1", "book_t2"])
    await page.locator(`[data-drop-book="${id}"] [data-testid="library-select"]`).check();
  await page.getByTestId("library-select-merge").click();
  await page.getByTestId("library-merge-confirm").click();
  await expect
    .poll(
      async () =>
        page.evaluate(() => (window as unknown as { __gespeichert?: string }).__gespeichert ?? null),
      { timeout: 15_000 },
    )
    .not.toBeNull();
  const saved = await page.evaluate(
    () => (window as unknown as { __gespeichert: string }).__gespeichert,
  );
  expect(JSON.parse(saved).text).toContain("Fremd geändert.");
});

/**
 * lva#530: Das Zurückrollen eines gescheiterten Anhängens stellt den Text wie
 * bisher auf den Stand von vorher, dreht aber gesicherte Rohfassungen
 * (`einfuegungen`) nicht zurück, die inzwischen an der Seite hängen.
 */
test("Anhängen scheitert und rollt zurück: gesicherte Rohfassungen der Seite bleiben", async ({
  page,
}) => {
  const { text, sync } = followText();
  await addBooks(page, [
    baseBook("book_m", "Der Prozess", {
      authors: ["Franz Kafka"],
      text: { page_id: "page_m", origin: "transcript", source_name: null },
      ...multiAudio(
        "book_m",
        [
          track(1, "Teil 1", 10_000),
          track(2, "Teil 2", 20_000),
          track(3, "Teil 3", 15_000, "m31"),
        ],
        sync,
      ),
    }),
  ]);
  await page.addInitScript(
    ([t]) => {
      const w = window as unknown as Record<string, any>;
      w.__pageText["page_m"] = t;
      w.__jobs.push("m31");
      w.__jobStatus["m31"] = "ready";
      w.__segments["m31"] = [
        { segment_index: 0, text: "Neu.", start_ms: 2000, end_ms: 3000, channel: 0, speaker_index: null },
      ];
      const internals = w.__TAURI_INTERNALS__;
      const orig = internals.invoke;
      const store: Record<string, string> = {};
      let saves = 0;
      let failed = false;
      internals.invoke = async (cmd: string, args: Record<string, any>) => {
        if (cmd === "page_state_load" && store[args.id]) {
          await orig(cmd, args);
          return store[args.id];
        }
        if (cmd === "page_state_save") {
          const result = await orig(cmd, args);
          store[args.id] = args.state;
          if (++saves === 2) w.__nachRollback = args.state;
          return result;
        }
        if (cmd === "library_save" && !failed) {
          failed = true;
          // Zwischendurch wird eine Rohfassung an der Seite gesichert.
          store["page_m"] = JSON.stringify({
            ...JSON.parse(store["page_m"]),
            einfuegungen: [{ zeit: "2026-01-01T00:00:00.000Z", roh: "Roh" }],
          });
          throw "Platte voll";
        }
        return orig(cmd, args);
      };
    },
    [text],
  );
  await page.goto("/");
  await expect
    .poll(
      async () =>
        page.evaluate(() => (window as unknown as { __nachRollback?: string }).__nachRollback ?? null),
      { timeout: 15_000 },
    )
    .not.toBeNull();
  const after = JSON.parse(
    await page.evaluate(() => (window as unknown as { __nachRollback: string }).__nachRollback),
  ) as { text: string; einfuegungen?: { roh: string }[] };
  expect(after.text).toBe(text);
  expect(after.einfuegungen?.map((e) => e.roh)).toEqual(["Roh"]);
});
