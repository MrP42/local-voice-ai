import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import { runInNewContext } from "node:vm";
import test from "node:test";
import { mergeSections } from "../src/lib/library/sections.ts";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const imports = read("src/lib/library/importFile.ts").replaceAll("\r\n", "\n");

function functionSource(source, name) {
  const start = source.indexOf(name);
  assert.ok(start >= 0);
  return source.slice(start, source.indexOf("\n}", start) + 2);
}

async function retry(source, status, sectioned = false, resumeError = false) {
  const part = { job: "synthetic-job", start_ms: 0, end_ms: null, from_ms: 0, to_ms: null };
  const track = { file: "synthetic.wav", duration_ms: 1000, transcript_job: sectioned ? null : part.job, transcript_jobs: sectioned ? [part] : [] };
  const book = { id: "synthetic-book", text: null, audio: { tracks: [track] }, audio_paths: ["synthetic.wav"] };
  const calls = [];
  const warnings = [];
  const context = {
    readBook: async () => ({ ok: true, book }),
    emptyResult: (b) => ({ book: b, started: 0, continued: 0, warnings: [], superseded: false, busy: false, running: 0, gone: !b?.audio, unreadable: 0 }),
    // Anlegen und Verknüpfen im Kern (lva#1266); hier immer unverändert.
    startJobs: async (_read, tracks) => {
      calls.push(["start", tracks[0]]);
      return { status: "ok", book: { ...book, audio: { tracks } } };
    },
    pendingJobs: () => [part.job],
    statusOfJob: async () => status,
    RESTART_STATUSES: new Set(["failed", "cancelled", "missing"]),
    tracksOf: (audio) => audio.tracks,
    pathsOf: () => book.audio_paths,
    jobsOfTrack: () => [part],
    isSectioned: () => sectioned,
    durationOfTrack: async () => 1000,
    placeholders: () => () => {
      calls.push("replacement");
      return "new:0";
    },
    planTrackJobs: (_duration, next) => ({ job: next(), parts: [] }),
    plannedIds: (started) => [...started].flatMap((s) => (s.job ? [s.job] : s.parts.map((p) => p.job))),
    withTracks: (book, tracks) => ({ ...book, audio: { tracks } }),
    commands: {
      meetingsContinue: async (id) => {
        calls.push(["resume", id]);
        if (resumeError === "throw") throw new Error("synthetic");
        if (resumeError === "job_stopping") return { status: "error", error: "job_stopping" };
        return resumeError ? { status: "error", error: "synthetic" } : { status: "ok" };
      },
      meetingsImportAudiobookPart: async () => calls.push("direct-import"),
      librarySave: async () => calls.push("direct-save"),
      meetingsDelete: async (id) => calls.push(["delete", id]),
    },
  };
  runInNewContext(stripTypeScriptTypes(source), context);
  const outcome = await context.resumeLocked(book.id);
  warnings.push(...outcome.warnings);
  return { calls, result: outcome.book, outcome, book, warnings };
}

const resumeSource = functionSource(imports, "async function resumeLocked");
const withoutResume = resumeSource.replace(
  /  \/\/ Bestehende Hörbuchimporte[\s\S]*?  const tracks = tracksOf/,
  "  const tracks = tracksOf",
);
// Gegenprobe: ohne „bleibt bei Ablehnung“ und mit der alten Ersatzregel.
const keepGuard = '} else {\n          statuses.set(id, "stopping");';
const throwGuard = '} catch (e) {\n        statuses.set(id, "stopping");';
const goneRule = "const gone = (job: string) => statuses.get(job) === null;";
const replacingSource = resumeSource
  .replace(keepGuard, "} else {")
  .replace(throwGuard, "} catch (e) {")
  .replace(goneRule, "const gone = (job: string) => statuses.get(job) === null || RESTART_STATUSES.has(statuses.get(job));");

for (const sectioned of [false, true]) {
  for (const status of ["cancelled", "failed"]) {
    test(`retry continues the same ${sectioned ? "section" : "track"} after ${status}, with counterprobe`, async () => {
      const actual = await retry(resumeSource, status, sectioned);
      assert.deepEqual(actual.calls, [["resume", "synthetic-job"]]);
      assert.equal(actual.result, actual.book);
      assert.equal(actual.outcome.continued, 1);
      const counter = await retry(withoutResume, status, sectioned);
      assert.deepEqual(counter.calls, [], "removing the fix must not continue");
    });
  }
}

for (const sectioned of [false, true]) {
  for (const failure of [true, "throw", "job_stopping"]) {
    test(`a rejected resume (${failure}) keeps the original ${sectioned ? "section" : "track"}, with counterprobe`, async () => {
      const actual = await retry(resumeSource, sectioned ? "cancelled" : "failed", sectioned, failure);
      assert.deepEqual(actual.calls, [["resume", "synthetic-job"]]);
      assert.deepEqual(actual.warnings, [failure === "job_stopping" ? "job_stopping" : "synthetic"]);
      assert.equal(actual.result, actual.book);
      for (const guard of [keepGuard, throwGuard, goneRule]) assert.ok(resumeSource.includes(guard));
      const counter = await retry(replacingSource, sectioned ? "cancelled" : "failed", sectioned, failure);
      assert.ok(counter.calls.includes("replacement"), "without the guards the original is replaced");
    });
  }
  test(`deleted helper restarts and links the ${sectioned ? "section" : "track"} in the core without continue or delete`, async () => {
    const actual = await retry(resumeSource, null, sectioned);
    assert.equal(actual.calls[0], "replacement");
    assert.equal(actual.calls[1][0], "start");
    assert.equal(actual.calls.length, 2);
    assert.equal(actual.outcome.started, 1);
  });
}

test("queued, processing and ready parts are unchanged", async () => {
  for (const status of ["queued", "processing", "ready"]) {
    assert.deepEqual((await retry(resumeSource, status)).calls, []);
  }
});

test("a genuinely missing task is planned again, nothing imported or deleted directly", async () => {
  const actual = await retry(resumeSource, null);
  assert.ok(actual.calls.includes("replacement"));
  assert.ok(!actual.calls.some((c) => c === "direct-import" || c === "direct-save" || (Array.isArray(c) && c[0] === "delete")));
});

test("pause labels take precedence over multipart progress, with counterprobe", () => {
  const page = read("src/components/library/LibraryPage.tsx");
  const source = functionSource(page, "function jobBase");
  const context = {};
  const t = (key) => key;
  runInNewContext(stripTypeScriptTypes(source), context);
  const job = { controlState: "paused", status: "processing", total: 4, failed: 0, done: 0, running: 2 };
  assert.equal(context.jobBase(t, job), "library.transcriptionControls.paused");
  const counter = {};
  runInNewContext(stripTypeScriptTypes(source.replace(/  if \(job\?\.controlState[\s\S]*?  if \(job &&/, "  if (job &&")), counter);
  assert.equal(counter.jobBase(t, job), "library.job.partsParallel");
});

test("EN and DE contain the same control and tempo keys", () => {
  const en = JSON.parse(read("src/i18n/locales/en/translation.json")).library.transcriptionControls;
  const de = JSON.parse(read("src/i18n/locales/de/translation.json")).library.transcriptionControls;
  for (const controls of [en, de]) {
    for (const key of ["pause", "resume", "cancelled", "adopting", "error", "cancelKeep", "cancelDiscard", "back", "cancelAsk"])
      assert.equal(typeof controls?.[key], "string", key);
  }
  assert.deepEqual(Object.keys(en).sort(), Object.keys(de).sort());
});

const hook = read("src/components/library/useLibrary.ts").replaceAll("\r\n", "\n");
const finish = hook.slice(
  hook.indexOf("async (bookId: string, durations:"),
  hook.indexOf("\n    [reload, giveUp]", hook.indexOf("const finishTranscript")),
).trim().replace(/,$/, "");
const retryAdoption = hook.slice(
  hook.indexOf("async (bookId: string, report?", hook.indexOf("const retryTranscript")),
  hook.indexOf("\n    [reload]", hook.indexOf("const retryTranscript")),
).trim().replace(/,$/, "");

async function finishDuringDiscard(source, { document = false, append = false, editAfterWrite = false, editText = false, failFinish = false, discardDuringRead = true, secondAttempt = false, explicitRetry = false, rollbackFailure = false, firstWriteFailure = false, unclearFinish = false } = {}) {
  const track = { file: "synthetic.wav", duration_ms: 1000, transcript_job: "job" };
  const book = { id: "book", title: "Synthetic", authors: [], text: null, audio: { tracks: [track] } };
  const calls = [];
  const messages = [];
  let generation = 0;
  let claimed = false;
  let page = { text: "before", summary: "before-summary" };
  if (append) {
    book.text = { page_id: "page", origin: "transcript" };
    book.audio.tracks.unshift({ file: "first.wav", duration_ms: 5000, transcript_job: null });
  }
  if (document) book.text = { page_id: "epub", origin: "document" };
  const context = {
    Map, Set, Error,
    Superseded: class extends Error {},
    gaveUpRef: { current: new Set() },
    freshBook: async () => book,
    tracksOf: (audio) => audio.tracks,
    jobsOfTrack: (t) => t.transcript_job ? [{ job: t.transcript_job, start_ms: 0, from_ms: 0 }] : [],
    pendingJobs: () => ["job"],
    jobKey: (t) => t.transcript_job,
    isSectioned: () => false,
    finishing: { current: new Set() },
    inFlight: { current: new Set() },
    releaseTimers: { current: new Map() },
    failures: { current: new Map() },
    restarted: { current: new Set() },
    setGaveUp: (update) => { context.gaveUpRef.current = update(context.gaveUpRef.current); },
    resumeTranscription: async () => {},
    resumeTranscriptionResult: async () => ({ warnings: [] }),
    toast: { error: () => {} },
    i18n: { t: (key) => key },
    giveUp: (id, message) => {
      context.gaveUpRef.current.add(id);
      messages.push(message);
    },
    MAX_FAILURES: 3,
    ADOPTION_UNCLEAR: hook.match(/const ADOPTION_UNCLEAR = "([^"]+)";/)[1],
    getPageStateStore: () => ({ mutate: async (_id, change) => {
      if (rollbackFailure && calls.includes("write-page")) return false;
      const next = { ...page };
      if (!change(next, JSON.stringify(page))) return false;
      if (firstWriteFailure) {
        firstWriteFailure = false;
        calls.push("failed-write-page");
        return false;
      }
      page = next;
      calls.push("write-page");
      if (editAfterWrite && calls.filter((c) => c === "write-page").length === 1) {
        page.summary = "edited-summary";
        page.einfuegungen = [{ roh: "synthetic-paste" }];
        if (editText) page.text += " edited";
      }
      return true;
    } }),
    mergeSections,
    transcriptParagraphs: (segments) => segments,
    textWithSync: (_paragraphs, prefix) => ({ text: `${prefix}synthetic`, sync: [{ chars: 0, ms: 0 }] }),
    reload: async () => {},
    window: { setTimeout: () => 1, clearTimeout: () => {} },
    commands: {
      libraryTranscriptionStatus: async () => ({ status: "ok", data: { state: "running", generations: [["job", generation]] } }),
      libraryTranscriptionClaim: async (_book, generations) => {
        if (generations[0][1] !== generation) return { status: "error", error: "stale_audiobook_completion" };
        claimed = true;
        calls.push("claimed");
        return { status: "ok", data: "token" };
      },
      libraryTranscriptionRelease: async () => { claimed = false; calls.push("released"); return { status: "ok" }; },
      meetingsGetSegments: async () => {
        // Poll war fertig, der Text wird gelesen, danach verwirft der Nutzer.
        if (discardDuringRead) generation++;
        return { status: "ok", data: [
          { text: "synthetic", start_ms: 500.5, end_ms: 1000,
            words: [{ text: "synthetic", start_ms: 900, end_ms: 970 }] },
          { text: "synthetic", start_ms: 0, end_ms: 500.5 },
        ] };
      },
      pagesCreate: async () => ({ status: "ok", data: { id: "page" } }),
      pageStateSave: async () => {
        calls.push("write-page");
        if (!claimed) generation++;
        return { status: "ok" };
      },
      pagesDelete: async () => calls.push("rollback-page"),
      libraryTranscriptionFinish: async (_book, token, segments) => {
        // Der Kern hat womöglich gespeichert, die Antwort ist unklar.
        if (unclearFinish === "throw") throw new Error("synthetic lost answer");
        if (unclearFinish) return { status: "error", error: "adoption_unclear: synthetic" };
        if (failFinish || token !== "token" || !claimed)
          return { status: "error", error: failFinish ? "synthetic-save-failure" : "stale_audiobook_completion" };
        context.segments = segments;
        context.saved = _book;
        calls.push("saved-book");
        return { status: "ok" };
      },
      librarySave: async () => { calls.push("saved-book"); return { status: "ok" }; },
      meetingsDelete: async () => calls.push("deleted-job"),
    },
  };
  runInNewContext(`finish = ${stripTypeScriptTypes(source)}`, context);
  await context.finish("book", new Map());
  const afterFailure = structuredClone(page);
  if (secondAttempt) {
    // Nach Ablauf der Wiederholpause; die Auftragsverknuepfungen bestehen weiter.
    context.finishing.current.clear();
    failFinish = false;
    if (explicitRetry) {
      runInNewContext(`retryAdoption = ${stripTypeScriptTypes(retryAdoption)}`, context);
      await context.retryAdoption("book");
    }
    await context.finish("book", new Map());
  }
  return { calls, page, afterFailure, messages, segments: context.segments, saved: context.saved };
}

test("EPUB first keeps the document and adopts a separate transcript", async () => {
  const { saved, calls } = await finishDuringDiscard(finish, { document: true, discardDuringRead: false });
  assert.ok(calls.includes("saved-book"));
  assert.equal(saved.text.page_id, "epub");
  assert.equal(saved.audio.transcript_page_id, "page");
});

test("word times survive a section seam and the file offset", () => {
  const segment = (base) => ({
    text: "eins zwei drei vier",
    start_ms: base, end_ms: base + 4000,
    words: ["eins", "zwei", "drei", "vier"].map((text, i) => ({
      text, start_ms: base + 1000 * i + 100, end_ms: base + 1000 * i + 900,
    })),
  });
  const merged = mergeSections([
    { part: { start_ms: 0, from_ms: 0 }, segments: [segment(1000)] },
    { part: { start_ms: 1000, from_ms: 3000 }, segments: [segment(0)] },
  ]);
  assert.deepEqual(merged.flatMap(s => s.words), segment(1000).words);
});

test("adoption passes merged segment times before deleting the helper job", async () => {
  const { calls, segments } = await finishDuringDiscard(finish, { discardDuringRead: false });
  assert.equal(segments?.length, 2);
  assert.equal(segments[0].start_ms, 0);
  assert.equal(segments[0].end_ms, 501);
  assert.equal(segments[1].start_ms, 501);
  assert.equal(segments[1].end_ms, 1000);
  assert.equal(segments[1].words?.[0].start_ms, 900);
  assert.ok(calls.indexOf("saved-book") < calls.indexOf("deleted-job"));
});

test("appended track shifts segment and word times by the preceding duration", async () => {
  const { segments } = await finishDuringDiscard(finish, { append: true, discardDuringRead: false });
  assert.equal(segments[1].start_ms, 5501);
  assert.equal(segments[1].words[0].start_ms, 5900);
  assert.equal(segments[1].words[0].end_ms, 5970);
});

test("discard after reading ready segments prevents transfer and job deletion, with counterprobe", async () => {
  assert.deepEqual((await finishDuringDiscard(finish)).calls, []);
  const old = finish.replace("commands.libraryTranscriptionFinish(", "commands.librarySave(");
  // Ohne Claim kann das alte Finish trotz des inzwischen verworfenen Texts speichern.
  const withoutClaim = old.replace(/        const claim = await commands.libraryTranscriptionClaim[\s\S]*?        claimToken = claim.data;/, "");
  assert.ok((await finishDuringDiscard(withoutClaim)).calls.includes("saved-book"));
});

test("a valid claim precedes the first page write and is released on failure", async () => {
  const actual = await finishDuringDiscard(finish, { discardDuringRead: false, failFinish: true });
  assert.deepEqual(actual.calls, ["claimed", "write-page", "rollback-page", "released"]);
});

const wholePageRollback = (source) => source
  .replace("const before = state.text;", "const before = JSON.stringify(state);")
  .replace("restore = { pageId, text: before, written: next.text };", "restore = { pageId, text: before, written: JSON.stringify(state) };")
  .replace(
    /            if \(state.text !== back.written\) return false;\n            if \(back.text === undefined\) delete state.text;\n            else state.text = back.text;/,
    "            if (JSON.stringify(state) !== back.written) return false;\n            for (const key of Object.keys(state)) delete state[key];\n            Object.assign(state, JSON.parse(back.text));",
  )
  .replace(/          if \(!restored(?: && !alreadyRestored)?\) \{[\s\S]*?\n          \}/, "");

test("a failed first page write leaves the original text and permits retry, with counterprobe", async () => {
  const options = { append: true, firstWriteFailure: true, discardDuringRead: false, secondAttempt: true };
  const actual = await finishDuringDiscard(finish, options);
  assert.equal(actual.afterFailure.text, "before");
  assert.equal(actual.page.text, "before\n\nsynthetic");
  assert.deepEqual(actual.messages, []);
  assert.deepEqual(actual.calls, ["claimed", "failed-write-page", "released", "claimed", "write-page", "saved-book", "deleted-job", "released"]);
  const withoutCheck = finish.replace(/            if \(state.text === back.text\) \{[\s\S]*?\n            \}\n/, "");
  const counter = await finishDuringDiscard(withoutCheck, options);
  assert.deepEqual(counter.messages, ["library.job.adoptionUnclear"]);
  assert.equal(counter.page.text, "before");
});

test("rollback restores only its text and retry appends once, with counterprobe", async () => {
  const options = { append: true, editAfterWrite: true, failFinish: true, discardDuringRead: false, secondAttempt: true };
  const actual = await finishDuringDiscard(finish, options);
  assert.equal(actual.afterFailure.text, "before");
  assert.equal(actual.page.summary, "edited-summary");
  assert.deepEqual(actual.page.einfuegungen, [{ roh: "synthetic-paste" }]);
  assert.equal(actual.page.text, "before\n\nsynthetic");
  assert.equal(actual.messages.length, 0);
  assert.ok(actual.calls.includes("released"));
  const counter = await finishDuringDiscard(wholePageRollback(finish), options);
  assert.notEqual(counter.afterFailure.text, "before");
  assert.equal(counter.page.text, "before\n\nsynthetic\n\nsynthetic");
});

test("an intervening text edit blocks automatic adoption until explicit retry, with counterprobe", async () => {
  const options = { append: true, editAfterWrite: true, editText: true, failFinish: true, discardDuringRead: false, secondAttempt: true };
  const actual = await finishDuringDiscard(finish, options);
  assert.equal(actual.page.text, "before\n\nsynthetic edited");
  assert.deepEqual(actual.messages, ["library.job.adoptionUnclear"]);
  assert.equal(actual.calls.filter((c) => c === "claimed").length, 1);
  assert.equal(actual.page.summary, "edited-summary");
  // Die Sperre nach fehlgeschlagener Rücknahme (nicht die bei unklarem Speichern).
  const withoutBlock = finish.replace('            giveUp(bookId, i18n.t("library.job.adoptionUnclear"));', "");
  const counter = await finishDuringDiscard(withoutBlock, options);
  assert.equal(counter.calls.filter((c) => c === "claimed").length, 2);
  const explicit = await finishDuringDiscard(finish, { ...options, explicitRetry: true });
  assert.equal(explicit.calls.filter((c) => c === "claimed").length, 2);
});

for (const unclear of ["error", "throw"]) {
  test(`an unclear adoption (${unclear}) rolls nothing back and never retries automatically, with counterprobe`, async () => {
    const options = { append: true, discardDuringRead: false, secondAttempt: true, unclearFinish: unclear };
    const actual = await finishDuringDiscard(finish, options);
    assert.deepEqual(actual.messages, ["library.job.adoptionUnclear"]);
    assert.ok(!actual.calls.includes("rollback-page"));
    assert.equal(actual.page.text, "before\n\nsynthetic");
    assert.equal(actual.calls.filter((c) => c === "claimed").length, 1);
    assert.ok(actual.calls.includes("released"));
    const guard = "        if (finishCalled) {";
    assert.ok(finish.includes(guard));
    const counter = await finishDuringDiscard(finish.replace(guard, "        if (false) {"), options);
    assert.ok(counter.page.text !== "before\n\nsynthetic" || counter.calls.includes("rollback-page") ||
      counter.calls.filter((c) => c === "claimed").length > 1, "without the guard the text is rolled back or retried");
  });
}

test("a failed rollback also blocks automatic adoption", async () => {
  const actual = await finishDuringDiscard(finish, { append: true, failFinish: true, discardDuringRead: false, secondAttempt: true, rollbackFailure: true });
  assert.deepEqual(actual.messages, ["library.job.adoptionUnclear"]);
  assert.equal(actual.calls.filter((c) => c === "claimed").length, 1);
  assert.ok(actual.calls.includes("released"));
});

test("successful adoption links the book before deleting helper jobs", async () => {
  assert.deepEqual((await finishDuringDiscard(finish, { discardDuringRead: false })).calls,
    ["claimed", "write-page", "saved-book", "deleted-job", "released"]);
});

test("an unchanged page is restored before releasing a failed adoption", async () => {
  const actual = await finishDuringDiscard(finish, { append: true, failFinish: true, discardDuringRead: false });
  assert.equal(actual.page.text, "before");
  assert.deepEqual(actual.calls, ["claimed", "write-page", "write-page", "released"]);
});
