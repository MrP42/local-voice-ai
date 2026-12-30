import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import { runInNewContext } from "node:vm";

// Ohne installiertes Vitest auch direkt mit node --test ausführbar.
const { test } = await import("vitest").catch((error) => {
  if (error.code !== "ERR_MODULE_NOT_FOUND") throw error;
  return import("node:test");
});
const read = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), "utf8");
const source = read("src/lib/library/importFile.ts");
const tracksOf = (audio) => audio?.tracks?.length ? audio.tracks : audio ? [audio] : [];

// Nur die Systemgrenze ersetzen: Import und Auftragsstart laufen im Original.
function library(code = source, initial = null) {
  let book = initial;
  const started = [];
  const deleted = [];
  const context = {
    tracksOf,
    pendingJobs: (b) => tracksOf(b.audio).flatMap((t) => t.transcript_job ? [t.transcript_job] : []),
    jobsOfTrack: (t) => t.transcript_job ? [{ job: t.transcript_job }] : [],
    planSections: () => [],
    kindOfFile: () => "audio",
    fileNameOf: (path) => path.split("/").at(-1),
    primaryAudioKey: () => "synthetic-progress",
    removeProgress() {},
    commands: {
      pagesCreate: async () => ({ status: "ok", data: { id: "page_epub" } }),
      pageStateSave: async () => ({ status: "ok" }),
      libraryCoverFromFile: async () => ({ status: "ok", data: book }),
      libraryList: async () => ({ status: "ok", data: book ? [book] : [] }),
      librarySave: async (next) => {
        book = { ...next, id: "synthetic-book" };
        return { status: "ok", data: book };
      },
      libraryAudioImport: async (_id, path) => {
        book = { ...book, audio: { file: path, duration_ms: 1000, transcript_job: null }, audio_path: path };
        return { status: "ok", data: book };
      },
      libraryAudioImportTracks: async (_id, paths, append) => {
        book = {
          ...book,
          audio: { tracks: [
            ...(append ? tracksOf(book.audio) : []),
            ...paths.map((path) => ({ file: path, duration_ms: 1000, transcript_job: null })),
          ] },
          audio_path: paths[0],
          audio_paths: [...(append ? book.audio_paths ?? [] : []), ...paths],
        };
        return { status: "ok", data: book };
      },
      libraryCoverFromAudio: async () => ({ status: "ok", data: book }),
      meetingsImportAudiobookPart: async (path) => {
        started.push(path);
        return { status: "ok", data: `synthetic-job-${started.length}` };
      },
      meetingsDelete: async (id) => deleted.push(id),
    },
  };
  const executable = code.replace(/import[\s\S]*?from "[^"]+";/g, "").replace(/^export /gm, "");
  runInNewContext(stripTypeScriptTypes(executable), context);
  return { api: context, started, deleted, book: () => book };
}

const file = { path: "synthetic/one.mp3", name: "one.mp3", kind: "audio", title: "Synthetic", authors: [] };
const group = { paths: [file.path, "synthetic/two.mp3"], title: file.title, authors: [] };

for (const [name, invoke] of [
  ["Einzeldatei", (api, options) => api.addToLibrary(file, options)],
  ["Gruppe", (api, options) => api.addAudioGroup(group, options)],
  ["Gruppe mit einer Datei", (api, options) => api.addAudioGroup({ ...group, paths: [file.path] }, options)],
]) {
  test(`${name} mit EPUB startet nur auf Wunsch und behält die Leseseite`, async () => {
    const epub = { id: "synthetic-book", title: "Test", text: { page_id: "page_epub", origin: "document" } };
    for (const transcribe of [false, true]) {
      const current = library(source, epub);
      await invoke(current.api, { attachTo: epub, transcribe });
      assert.equal(current.started.length > 0, transcribe);
      assert.equal(current.book().text.page_id, "page_epub");
    }
  });

  test(`${name}: Import ohne Auftrag; ausdrückliche Auswahl startet Transkription`, async () => {
    const plain = library();
    await invoke(plain.api);
    assert.equal(plain.started.length, 0);
    assert.equal(plain.book().text, null);
    assert.ok(plain.book().audio);
    const optedIn = library();
    await invoke(optedIn.api, { transcribe: true });
    assert.ok(optedIn.started.length > 0);
    // Gegenprobe: die bisherige Vorgabe startet ungefragt.
    const old = library(source.replaceAll("transcribe = false", "transcribe = true"));
    await invoke(old.api);
    assert.ok(old.started.length > 0);
  });
}

test("Anhängen an ein Transkript startet weder im Drop noch im Detail neue Aufträge", async () => {
  for (const detail of [false, true]) {
    const setup = library();
    await setup.api.addAudioGroup(group, { transcribe: false });
    const before = { ...setup.book(), text: { page_id: "synthetic-page", origin: "transcript" } };
    const current = library(source, before);
    if (detail) await current.api.importAudioParts(before, ["synthetic/three.mp3"], true);
    else await current.api.addAudioGroup({ ...group, paths: ["synthetic/three.mp3"] }, { attachTo: before, append: true });
    assert.equal(current.started.length, 0);
    assert.equal(tracksOf(current.book().audio).length, 3);
    assert.equal(current.book().text.page_id, "synthetic-page");
    const oldSource = detail
      ? source.replace("  return withCover;", `
  if (append && before.text?.origin === "transcript") {
    const next = await transcribeTracks(book.id, undefined, tracksOf(before.audio).length);
    if (next) return next;
  }
  return withCover;`)
      : source.replaceAll("transcribe = false", "transcribe = true");
    const old = library(oldSource, before);
    if (detail) await old.api.importAudioParts(before, ["synthetic/three.mp3"], true);
    else await old.api.addAudioGroup({ ...group, paths: ["synthetic/three.mp3"] }, { attachTo: before, append: true });
    assert.equal(old.started.length, 1);
  }
});

test("Expliziter Start übernimmt vorhandene Aufträge und ergänzt nur fehlende Teile", async () => {
  const current = library();
  await current.api.addAudioGroup(group, { transcribe: false });
  current.book().audio.tracks[0].transcript_job = "synthetic-existing";
  await current.api.transcribeTracks("synthetic-book");
  assert.deepEqual(current.started, ["synthetic/two.mp3"]);
  assert.equal(current.book().audio.tracks[0].transcript_job, "synthetic-existing");
  assert.equal(current.deleted.length, 0);
});

test("Dialog startet und öffnet erneut ohne Transkript-Auswahl", () => {
  const dialog = read("src/components/library/AddBookDialog.tsx");
  const initial = dialog.match(/\[transcribe, setTranscribe\] = useState\((true|false)\)/)?.[1];
  assert.equal(initial, "false");
  assert.match(dialog, /setTranscribe\(false\)/);
  assert.notEqual(dialog.replace("[transcribe, setTranscribe] = useState(false)", "[transcribe, setTranscribe] = useState(true)").match(/\[transcribe, setTranscribe\] = useState\((true|false)\)/)?.[1], "false");
});

test("EPUB nach Hörbuch behält die Verknüpfung zum alten Transkript", async () => {
  const before = {
    id: "synthetic-book", title: "Test", text: { page_id: "page_old", origin: "transcript" },
    audio: { file: file.name, sync: [{ chars: 5, ms: 310 }] },
  };
  const current = library(source, before);
  await current.api.addToLibrary({ ...file, path: "test.epub", kind: "text", text: "Test." }, { attachTo: before });
  assert.equal(current.book().text.page_id, "page_epub");
  assert.equal(current.book().audio.transcript_page_id, "page_old");
  assert.deepEqual(current.book().audio.sync, before.audio.sync);
});

test("Startknopf nur bei Audio ohne Transkript und ohne vorhandenen Auftrag", () => {
  const detail = read("src/components/library/BookDetail.tsx");
  const declarations = detail.match(/  const transcribing = [^\n]+\n  const hasTranscript = [^\n]+\n  const canTranscribe = [^\n]+/)?.[0];
  assert.ok(declarations);
  const canStart = runInNewContext(`(book, job) => { ${declarations} return canTranscribe; }`, {
    pendingJobs: (b) => tracksOf(b.audio).flatMap((t) => t.transcript_job ? [t.transcript_job] : []),
  });
  const book = { audio_path: "synthetic/one.mp3", audio: { transcript_job: null }, text: null };
  assert.equal(canStart(book), true);
  assert.equal(canStart({ ...book, text: { origin: "document" } }), true);
  assert.equal(canStart({ ...book, text: { origin: "document" }, audio: { transcript_page_id: "page_old" } }), false);
  assert.equal(canStart({ ...book, text: { origin: "transcript" } }), false);
  assert.equal(canStart({ ...book, audio: { transcript_job: "synthetic-existing" } }), false);
  assert.equal(canStart(book, { status: "processing" }), false);
  assert.equal(canStart({ ...book, audio_path: null }), false);
  assert.match(detail, /\{canTranscribe && \([\s\S]*?onClick=\{\(\) => void transcribe\(\)\}/);
  // Gegenprobe: ein fehlender Auftrags-Guard bietet einen zweiten Start an.
  const old = runInNewContext(`(book, job) => { ${declarations.replace(" && !transcribing", "")} return canTranscribe; }`, { pendingJobs: () => ["synthetic-existing"] });
  assert.equal(old(book), true);
});

// lva#1284: Ein gescheiterter Hörbuchimport löscht nie den Buchordner, auch nicht
// bei einem neu angelegten Buch. Der echte Importweg läuft, nur die Systemgrenze
// scheitert.
for (const [name, invoke] of [
  ["Einzeldatei", (api) => api.addToLibrary(file)],
  ["Gruppe", (api) => api.addAudioGroup(group)],
]) {
  test(`${name}: gescheiterter Import ruft nie libraryDelete auf, mit Gegenprobe`, async () => {
    const run = async (code) => {
      const current = library(code);
      const removed = [];
      current.api.commands.libraryDelete = async (id) => {
        removed.push(id);
        return { status: "ok", data: null };
      };
      const refuse = async () => ({ status: "error", error: "synthetisch: Bucheintrag fehlgeschlagen" });
      current.api.commands.libraryAudioImport = refuse;
      current.api.commands.libraryAudioImportTracks = refuse;
      await assert.rejects(() => invoke(current.api), /Bucheintrag fehlgeschlagen/);
      return { removed, book: current.book() };
    };
    const actual = await run(source);
    assert.deepEqual(actual.removed, []);
    assert.ok(actual.book, "das leere Buch bleibt stehen");
    const old = source.replaceAll(
      "throw new ImportError(imported.error);",
      "if (!current) await commands.libraryDelete(book.id);\n    throw new ImportError(imported.error);",
    );
    const counter = await run(old);
    assert.deepEqual(counter.removed, ["synthetic-book"], "die Gegenprobe muss den alten Löschweg finden");
  });
}

// lva#1284: Neue Hilfsaufträge weichen nur, wenn der Kern sicher nicht geschrieben hat.
test("Aufträge bleiben, wenn das Buch geschrieben, aber nicht lesbar ist, mit Gegenprobe", async () => {
  const initial = {
    id: "synthetic-book",
    title: "Synthetic",
    text: null,
    audio: { tracks: [{ file: "teil_001.mp3", duration_ms: 1000, transcript_job: null }] },
    audio_paths: ["synthetic/teil_001.mp3"],
  };
  const run = async (error) => {
    const current = library(source, initial);
    current.api.commands.librarySave = async () => ({ status: "error", error });
    current.api.pathsOf = (b) => b.audio_paths;
    await current.api.transcribeTracks("synthetic-book", () => {});
    return current;
  };
  const written = await run("book_saved_unreadable");
  assert.ok(written.started.length > 0);
  assert.deepEqual(written.deleted, [], "das Buch kann schon auf die Aufträge zeigen");
  const refused = await run("Ein Buch braucht einen Titel.");
  assert.equal(refused.deleted.length, refused.started.length, "nicht geschrieben: Aufträge weichen");
});

// lva#1284 Runde 6: Auch Seiten und Text bleiben, wenn der Kern schon geschrieben hat.
test("Geschrieben, aber nicht lesbar: Importseite und Transkriptseite bleiben", () => {
  const importFile = read("src/lib/library/importFile.ts");
  assert.match(
    importFile,
    /file\.kind === "text" && book\.text && saved\.error !== SAVED_UNREADABLE\)\s*await commands\.pagesDelete/,
  );
  const useLibrary = read("src/components/library/useLibrary.ts");
  const guard = useLibrary.indexOf("saved.error === SAVED_UNREADABLE");
  const drop = useLibrary.indexOf("if (created) await commands.pagesDelete(created)");
  assert.ok(guard > 0 && drop > guard, "Fall vor dem Aufräumen behandelt");
  const branch = useLibrary.slice(guard, useLibrary.indexOf("throw new Error(saveErrorText(saved.error))", guard));
  assert.match(branch, /created = null;/);
  assert.match(branch, /restore = null;/);
  assert.doesNotMatch(branch, /meetingsDelete/);
});

// lva#1284 Runde 8: Importseite wirklich ausgeführt, mit Gegenprobe.
test("Textimport: Seite bleibt bei book_saved_unreadable, weicht bei anderem Fehler", async () => {
  const run = async (error) => {
    const current = library(source, null);
    const removed = [];
    current.api.commands.pagesDelete = async (id) => removed.push(id);
    current.api.commands.librarySave = async () => ({ status: "error", error });
    current.api.detectLanguage = () => null;
    current.api.langName = () => "";
    const text = { path: "synthetic/a.txt", name: "a.txt", kind: "text", text: "Synthetisch.", title: "T", authors: [] };
    const err = await current.api.addToLibrary(text, {}).then(() => null, (e) => e);
    return { err, removed };
  };
  const written = await run("book_saved_unreadable");
  assert.deepEqual(written.removed, [], "das Buch zeigt schon auf die Seite");
  assert.equal(written.err.message, "Buch nach dem Speichern unlesbar.");
  const refused = await run("Ein Buch braucht einen Titel.");
  assert.deepEqual(refused.removed, ["page_epub"]);
});

// lva#1406: Ein Fortsetzen, in das ein Abbruch fällt, ersetzt keine Aufträge.
function resumeSetup(parts, code = source) {
  const paths = Array.from({ length: parts }, (_, i) => `synthetic/part-${i + 1}.mp3`);
  const tracks = paths.map((file, i) => ({ file, duration_ms: 1000, transcript_job: `synthetic-old-${i + 1}` }));
  const book = {
    id: "synthetic-book",
    title: "Synthetic",
    text: null,
    audio: parts === 1 ? tracks[0] : { tracks },
    audio_path: paths[0],
    audio_paths: paths,
  };
  const current = library(code, book);
  const status = new Map(tracks.map((t) => [t.transcript_job, "failed"]));
  const warnings = [];
  const saves = [];
  Object.assign(current.api, {
    RESTART_STATUSES: new Set(["failed", "cancelled", "missing"]),
    isSectioned: (t) => !!t.transcript_jobs?.length,
    i18n: { t: (key) => key },
  });
  const save = current.api.commands.librarySave;
  current.api.commands.librarySave = async (next) => {
    saves.push(next);
    return save(next);
  };
  current.api.commands.meetingsGetStatus = async (id) => ({ status: "ok", data: status.get(id) ?? null });
  return { ...current, status, warnings, saves, warn: (m) => warnings.push(m) };
}

for (const parts of [1, 3]) {
  test(`Fortsetzen mit ${parts} Teil(en): Abbruch in der Wartezeit ersetzt nichts, mit Gegenprobe`, async () => {
    for (const fixed of [true, false]) {
      const code = fixed
        ? source
        : source.replace("if (error === CONTROL_CHANGED || (await statusOfJob(id)) !== before) {", "if (false) {");
      if (!fixed) assert.notEqual(code, source);
      const setup = resumeSetup(parts, code);
      // Der Kern lehnt das Fortsetzen ab, weil inzwischen abgebrochen wurde.
      setup.api.commands.meetingsContinue = async (id) => {
        for (const key of setup.status.keys()) setup.status.set(key, "cancelled");
        return { status: "error", error: "audiobook_control_changed" };
      };
      await setup.api.resumeTranscription("synthetic-book", setup.warn);
      if (fixed) {
        assert.equal(setup.started.length, 0);
        assert.equal(setup.deleted.length, 0);
        assert.equal(setup.saves.length, 0);
        assert.deepEqual(setup.warnings, ["library.resumeChanged"]);
      } else {
        assert.ok(setup.started.length > 0);
        assert.ok(setup.deleted.length > 0);
      }
    }
  });

  test(`Fortsetzen mit ${parts} Teil(en): anderer Fehler ersetzt nur bei unverändertem Stand`, async () => {
    // Stand inzwischen abgebrochen: nichts ersetzen.
    const changed = resumeSetup(parts);
    changed.api.commands.meetingsContinue = async (id) => {
      changed.status.set(id, "cancelled");
      return { status: "error", error: "queue_busy" };
    };
    await changed.api.resumeTranscription("synthetic-book", changed.warn);
    assert.equal(changed.started.length, 0);
    assert.equal(changed.deleted.length, 0);
    assert.deepEqual(changed.warnings, ["library.resumeChanged"]);
    // Stand unverändert fehlgeschlagen: bisheriger Teil-Neustart.
    const same = resumeSetup(parts);
    same.api.commands.meetingsContinue = async () => ({ status: "error", error: "queue_busy" });
    await same.api.resumeTranscription("synthetic-book", same.warn);
    assert.equal(same.started.length, parts);
    assert.equal(same.deleted.length, parts);
    assert.deepEqual(same.warnings, []);
  });
}
