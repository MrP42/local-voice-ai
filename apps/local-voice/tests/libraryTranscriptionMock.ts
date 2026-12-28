import type { Page } from "@playwright/test";

/** Buchsteuerung fuer die Bibliotheks-Attrappen, ohne echte Auftraege. */
export async function installLibraryTranscriptionMock(page: Page) {
  await page.addInitScript(() => {
    const states = new Map<string, string>();
    const generations = new Map<string, number>();
    const claims = new Map<string, string>();
    const w = window as unknown as Record<string, any>;
    w.__libraryTranscriptionMock = async (
      cmd: string,
      args: Record<string, any> = {},
    ) => {
      const id = String(args.bookId ?? args.book?.id);
      const state = states.get(id) ?? "running";
      if (cmd === "library_transcription_status") {
        const books = await w.__TAURI_INTERNALS__.invoke("library_list");
        const book = books.find((b: any) => b.id === id);
        const tracks = book?.audio?.tracks?.length
          ? book.audio.tracks : [book?.audio];
        const ids = [...new Set<string>(tracks.flatMap((t: any) =>
          t?.transcript_jobs?.length
            ? t.transcript_jobs.map((p: any) => p.job)
            : t?.transcript_job ? [t.transcript_job] : [],
        ))].sort();
        return {
          book_id: id,
          state,
          generations: ids.map((job) => [job, generations.get(id) ?? 0]),
        };
      }
      if (cmd === "library_transcription_claim") {
        const current = await w.__libraryTranscriptionMock("library_transcription_status", { bookId: id });
        if (state !== "running" || claims.has(id) || !current.generations.length ||
            JSON.stringify(args.generations) !== JSON.stringify(current.generations))
          throw "stale_audiobook_completion";
        const token = `synthetic-claim-${id}`;
        claims.set(id, token);
        return token;
      }
      if (cmd === "library_transcription_release") {
        if (claims.get(id) === args.token) claims.delete(id);
        return null;
      }
      if (cmd === "library_transcription_finish") {
        if (claims.get(id) !== args.token) throw "stale_audiobook_completion";
        const saved = await w.__TAURI_INTERNALS__.invoke("library_save", { book: args.book });
        // Gespeichert, aber die Antwort geht verloren bzw. meldet Unklarheit.
        const unclear = w.__finishUnclear as string | undefined;
        if (unclear) throw unclear;
        claims.delete(id);
        return saved;
      }
      if (cmd === "library_transcription_book") {
        // Streng gelesen (Codex #1266): ein Lesefehler ist kein „Buch weg“.
        const fail = w.__bookReadError as string | undefined;
        if (fail) throw fail;
        const books = await w.__TAURI_INTERNALS__.invoke("library_list");
        return books.find((b: any) => b.id === id) ?? null;
      }
      if (cmd === "library_transcription_start") {
        // Wie der Kern (lva#1266): Prüfen, Einreihen und Verknüpfen in einem
        // Schritt; nur Platzhalter werden angelegt, nichts wird gelöscht.
        const fail = w.__startError as string | undefined;
        if (fail) throw fail;
        const books = await w.__TAURI_INTERNALS__.invoke("library_list");
        const book = books.find((b: any) => b.id === id);
        if (!book) throw "book_not_found";
        if (!book.audio) throw "audio_missing";
        const audio = book.audio;
        const current: any[] = audio.tracks?.length
          ? audio.tracks
          : audio.file ? [{ file: audio.file, transcript_job: audio.transcript_job ?? null, transcript_jobs: [] }] : [];
        const ids = [...new Set<string>(current.flatMap((t: any) =>
          t.transcript_jobs?.length
            ? t.transcript_jobs.map((p: any) => p.job)
            : t.transcript_job ? [t.transcript_job] : [],
        ))].sort();
        const want = [...new Set<string>(args.expected ?? [])].sort();
        const page = audio.transcript_page_id ??
          (book.text?.origin === "transcript" ? book.text.page_id : null);
        const next: any[] = args.tracks ?? [];
        if (JSON.stringify(ids) !== JSON.stringify(want) ||
            (page ?? null) !== (args.expectedPage ?? null) ||
            JSON.stringify(current.map((t) => t.file)) !== JSON.stringify(next.map((t) => t.file)))
          throw "stale_audiobook_jobs";
        const entries = (t: any) => t.transcript_jobs?.length
          ? t.transcript_jobs : t.transcript_job ? [{ job: t.transcript_job }] : [];
        const kept = new Set<string>();
        for (const [i, t] of next.entries())
          for (const p of entries(t)) {
            if (String(p.job).startsWith("new:")) continue;
            const own = entries(current[i] ?? {}).find((o: any) => o.job === p.job);
            if (!own || kept.has(p.job) ||
                ["start_ms", "end_ms", "from_ms", "to_ms"].some((k) => (own[k] ?? null) !== (p[k] ?? null)))
              throw "foreign_audiobook_job";
            kept.add(p.job);
          }
        for (const t of current)
          for (const p of entries(t))
            if (!kept.has(p.job) &&
                (await w.__TAURI_INTERNALS__.invoke("meetings_get_status", { meetingId: p.job })) !== null)
              throw "stale_audiobook_jobs";
        const created = new Map<string, string>();
        for (const [i, t] of next.entries()) {
          const path = book.audio_paths?.[i] || (i === 0 ? book.audio_path : null);
          for (const p of entries(t)) {
            if (!String(p.job).startsWith("new:")) continue;
            if (!path) throw "import_source_missing";
            const whole = !t.transcript_jobs?.length;
            created.set(p.job, await w.__TAURI_INTERNALS__.invoke("meetings_import_audiobook_part", {
              path,
              startMs: whole ? null : p.start_ms,
              endMs: whole ? null : (p.end_ms ?? null),
            }));
          }
        }
        const real = (job: any) => (created.get(job) ?? job);
        const filled = next.map((t: any) => ({
          ...t,
          transcript_job: t.transcript_job ? real(t.transcript_job) : null,
          transcript_jobs: (t.transcript_jobs ?? []).map((p: any) => ({ ...p, job: real(p.job) })),
        }));
        let linked: any;
        if (audio.tracks?.length) {
          linked = { ...book, audio: { ...audio, tracks: audio.tracks.map((t: any, i: number) => ({
            ...t,
            transcript_job: filled[i].transcript_job ?? null,
            transcript_jobs: filled[i].transcript_jobs ?? [],
          })) } };
        } else {
          const only = filled[0];
          linked = !only ? book : only.transcript_jobs?.length
            ? { ...book, audio: { ...audio, transcript_job: null, tracks: [only] } }
            : { ...book, audio: { ...audio, transcript_job: only.transcript_job ?? null } };
        }
        // Unklarer Ausgang beim Speichern: wie der Kern die eigenen Aufträge
        // anhalten (Status „cancelled“), nichts löschen.
        const saveFail = w.__startSaveError as string | undefined;
        if (saveFail) {
          for (const job of created.values()) if (w.__jobStatus) w.__jobStatus[job] = "cancelled";
          throw saveFail;
        }
        return w.__TAURI_INTERNALS__.invoke("library_save", { book: linked });
      }
      if (claims.has(id)) throw "audiobook_adopting";
      if (cmd === "library_transcription_pause") states.set(id, "paused");
      else if (cmd === "library_transcription_resume") states.set(id, "running");
      else if (cmd === "library_transcription_cancel") {
        states.set(id, "cancelled");
        if (!args.keepPartial) generations.set(id, (generations.get(id) ?? 0) + 1);
      } else throw "unknown_library_transcription_command";
      return null;
    };
  });
}
