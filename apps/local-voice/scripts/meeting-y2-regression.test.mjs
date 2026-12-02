import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import { runInNewContext } from "node:vm";
import test from "node:test";

const read = (file) => readFileSync(new URL(`../src/${file}`, import.meta.url), "utf8").replaceAll("\r\n", "\n");
const settings = read("components/settings/meetings/MeetingsSettings.tsx");
const detail = read("components/settings/meetings/MeetingDetail.tsx");
const progress = read("components/settings/meetings/ProgressLine.tsx");
const tabs = read("lib/meetingTabs.ts");

// Die echten Prop-Ausdruecke auswerten: der Live-Start darf bei "notes" als
// Unteransicht nicht nachtraeglich den Blattreiter "transcript" ueberschreiben.
const checkLive = (source) => {
  let center = "transcript";
  let lower = "ai";
  const expression = source.match(/onLowerTab=\{(setRightTab|\(tab\) => \{[\s\S]*?\n          \})\}/)?.[1];
  assert.ok(expression, "Unterreiter-Handler fehlt");
  const handler = runInNewContext(`(${expression})`, {
    setRightTab: (value) => { lower = value; },
    setCenterTab: (value) => { center = value; },
  });
  handler("notes");
  assert.equal(lower, "notes");
  assert.equal(center, "transcript");
};
test("Live-Start behaelt das sichtbare Transkript", () => checkLive(settings));
test("Gegenprobe: gekoppelter Unterreiter verdraengt das Live-Transkript", () => {
  const broken = settings.replace("onLowerTab={setRightTab}", 'onLowerTab={(tab) => {\n            setRightTab(tab);\n            setCenterTab(tab === "ai" ? "minutes" : "notes");\n          }}');
  assert.ok(broken !== settings, "Gegenprobe muss den Handler veraendern");
  assert.throws(() => checkLive(broken));
});

const checkNoteNavigation = (source) => {
  const citationCode = source.match(/if \(citation.source === "user_notes" \|\| citation.source === "ai_notes"\) \{([\s\S]*?)if \(citation.ref_key\)/)?.[1];
  const enhanceCode = source.match(/const regenerateNotes = [^\n]+\{([\s\S]*?)\/\/ G5:/)?.[1];
  assert.ok(citationCode && enhanceCode);
  for (const [kind, wantedCenter, wantedLower] of [["user_notes", "notes", "notes"], ["ai_notes", "minutes", "ai"]]) {
    let center = "transcript";
    let lower = "notes";
    const scope = {
      citation: { source: kind },
      onLowerTab: (value) => { lower = value; },
      setCenterTab: (value) => { center = value; },
    };
    runInNewContext(citationCode, scope);
    assert.equal(center, wantedCenter);
    assert.equal(lower, wantedLower);
    center = "transcript";
    runInNewContext(enhanceCode, scope);
    assert.equal(center, "minutes");
    assert.equal(lower, "ai");
  }
};
test("Notizbelege und KI-Erzeugung oeffnen ihre sichtbare Blattansicht", () => checkNoteNavigation(detail));
test("Gegenprobe: reine Unterreiterwahl laesst das Transkript sichtbar", () => {
  const broken = detail.replace('setCenterTab(citation.source === "user_notes" ? "notes" : "minutes");', "");
  assert.ok(broken !== detail, "Gegenprobe muss die Belegnavigation veraendern");
  assert.throws(() => checkNoteNavigation(broken));
  const enhanceBroken = detail.replace('onLowerTab("ai");\n    setCenterTab("minutes");', 'onLowerTab("ai");');
  assert.ok(enhanceBroken !== detail, "Gegenprobe muss die KI-Navigation veraendern");
  assert.throws(() => checkNoteNavigation(enhanceBroken));
});

const checkPhase = (source) => {
  const expression = source.match(/data-testid="progress-line"[\s\S]*?data-phase=\{([^}]+)\}/)?.[1];
  assert.ok(expression, "Phase am Fortschrittsbereich fehlt");
  for (const value of ["translation", "slides", undefined]) {
    assert.equal(runInNewContext(`(${expression})`, { progress: value ? { phase: value } : undefined }), value);
  }
};
test("Fortschrittsbereich kennzeichnet Uebersetzung und Folien", () => checkPhase(progress));
test("Gegenprobe: ohne Phasenattribut ist der Vertrag verletzt", () => {
  const broken = progress.replace(/\s+data-phase=\{[^}]+\}/, "");
  assert.ok(broken !== progress, "Gegenprobe muss das Phasenattribut entfernen");
  assert.throws(() => checkPhase(broken));
});

const checkDetail = (source) => {
  const calculations = source.match(/  const amount = [\s\S]*?(?=  const \[confirmStop)/)?.[0];
  assert.ok(calculations);
  const text = runInNewContext(`${calculations}\ndetail`, {
    progress: { phase: "slides", total: 3540000, done: 1180000 }, now: 0,
    t: (key, values) => key.endsWith("videoOf") ? `${values.done} von ${values.total} Video` : `Laufzeit ${values.time}`,
    countsAudio: () => true,
    formatClock: (ms) => ms === 1180000 ? "19:40" : ms === 3540000 ? "59:00" : "0:01",
    liveElapsedMs: () => 1000,
  });
  assert.equal(text, "19:40 von 59:00 Video · Laufzeit 0:01");
  // Strukturvertrag zusaetzlich zum berechneten Text; Sichtbarkeit pruefen die
  // Playwright-Specs (hier wird weder React noch ein Browser nachgebaut).
  assert.ok(/<span[^>]*data-testid="progress-line-detail"[^>]*>\{detail\}<\/span>/.test(source), "Sichtbarer Fortschrittstext fehlt");
};
test("Menge und Laufzeit werden als Fortschrittstext ausgegeben", () => checkDetail(progress));
test("Gegenprobe: nur Tooltip verliert die sichtbare Mengenangabe", () => {
  const broken = progress.replace(/<span[^>]*data-testid="progress-line-detail"[^>]*>\{detail\}<\/span>/, "");
  assert.ok(broken !== progress, "Gegenprobe muss den sichtbaren Text entfernen");
  assert.throws(() => checkDetail(broken));
});

const checkMigration = (source) => {
  const js = stripTypeScriptTypes(source).replaceAll("export ", "");
  const migrate = runInNewContext(`${js}\ncenterFromLegacy`);
  assert.equal(migrate("ai"), "minutes");
  assert.equal(migrate("notes"), "notes");
  assert.equal(migrate(null), "transcript");
  assert.equal(migrate("compare"), "compare");
};
test("Migration zeigt die alten Notizen in ihrem neuen Blattreiter", () => checkMigration(tabs));
test("Gegenprobe: alte Verteilung verbirgt die gewaehlten Notizen", () => {
  const broken = tabs.replace(/midTab === "ai" \? "minutes" : midTab === "notes" \? "notes" :/, "");
  assert.ok(broken !== tabs, "Gegenprobe muss die Migration veraendern");
  assert.throws(() => checkMigration(broken));
});

// #505: Der Blatt-Slot und der bisherige Platz teilen sich denselben Kontext.
const checkPrep = (source, settingsSource = settings) => {
  const pane = source.match(/data-testid="mid-panel-notes"[\s\S]*?(?=<div hidden=\{centerTab !== "minutes"\})/)?.[0];
  assert.ok(pane);
  assert.ok(/ref=\{onPrepSlot\}[\s\S]*?data-testid="meeting-prep-slot"/.test(pane));
  assert.ok(/aria-live="polite"/.test(pane));
  assert.equal(source.includes("errorCodesSlot"), false);
  const expression = settingsSource.match(/<PrepSlotContext.Provider value=\{([^}]+)\}>/)?.[1];
  assert.ok(expression, "Vorbereitungs-Provider fehlt");
  const prepSlot = { id: "sheet" };
  const overviewPrepSlot = { id: "overview" };
  for (const [selected, wanted] of [["synthetic-meeting", prepSlot], [null, overviewPrepSlot]]) {
    assert.equal(runInNewContext(`(${expression})`, { selected, prepSlot, overviewPrepSlot }), wanted);
  }
  assert.ok(/onPrepSlot=\{setPrepSlot\}/.test(settingsSource));
  assert.ok(/onOverviewPrepSlot=\{setOverviewPrepSlot\}/.test(settingsSource));
};
test("Vorbereitung nutzt den PrepSlotContext-Anschluss in Meine Notizen", () => checkPrep(detail));
test("Gegenprobe: ohne Notiz-Slot fehlt der Anschluss fuer PrepCard", () => {
  const broken = detail.replace('data-testid="meeting-prep-slot"', 'data-testid="removed"');
  assert.ok(broken !== detail, "Gegenprobe muss den Vorbereitungs-Slot entfernen");
  assert.throws(() => checkPrep(broken));
});

test("Gegenprobe: nur der Blatt-Slot verliert die Vorbereitung in der Uebersicht", () => {
  const broken = settings.replace("selected ? prepSlot : overviewPrepSlot", "prepSlot");
  assert.notEqual(broken, settings, "Gegenprobe muss den Uebersichts-Slot entfernen");
  assert.throws(() => checkPrep(detail, broken), { code: "ERR_ASSERTION" });
});

const workspace = read("components/settings/meetings/RecWorkspace.tsx");
const checkPrepRouting = (source) => {
  assert.match(source, /const sheetPrepSlot = React.useContext\(PrepSlotContext\)/);
  const expression = source.match(/<PrepSlotContext.Provider value=\{([^}]+)\}>/)?.[1];
  assert.ok(expression, "Vorbereitungs-Provider fehlt");
  const sheetPrepSlot = { id: "sheet" };
  const prepSlot = { id: "legacy" };
  for (const [detailActive, overview, sheet, wanted] of [
    [true, false, sheetPrepSlot, sheetPrepSlot],
    [false, true, sheetPrepSlot, sheetPrepSlot],
    [false, false, sheetPrepSlot, prepSlot],
    [true, false, null, null],
    [false, true, null, null],
    [false, false, null, prepSlot],
  ]) {
    assert.equal(runInNewContext(`(${expression})`, {
      detailActive, overview, sheetPrepSlot: sheet, prepSlot,
    }), wanted);
  }
};
test("PrepCard erreicht in Blatt und Uebersicht den aeusseren Slot, sonst den bisherigen Platz", () => checkPrepRouting(workspace));
test("Gegenprobe: der innere Provider verdeckt den Blatt-Anschluss", () => {
  const broken = workspace.replace(/<PrepSlotContext.Provider value=\{[^}]+\}>/, '<PrepSlotContext.Provider value={prepSlot}>');
  assert.notEqual(broken, workspace, "Gegenprobe muss den Provider veraendern");
  assert.throws(() => checkPrepRouting(broken));
  const overviewBroken = workspace.replace("detailActive || overview ? sheetPrepSlot : prepSlot", "detailActive ? sheetPrepSlot : prepSlot");
  assert.notEqual(overviewBroken, workspace, "Gegenprobe muss das Uebersichts-Routing entfernen");
  assert.throws(() => checkPrepRouting(overviewBroken));
});

const checkPrepPosition = (source) => {
  const slot = source.match(/ref=\{onPrepSlot\}[\s\S]*?className="([^"]+)"/)?.[1];
  assert.ok(slot);
  assert.match(slot, /\babsolute\b/);
  assert.match(slot, /\btop-2\b/);
  assert.doesNotMatch(slot, /\bbottom-2\b/);
};
test("Vorbereitung schwebt oben in Meine Notizen ohne den Editor zu verschieben", () => checkPrepPosition(detail));
test("Gegenprobe: der alte untere Platz verletzt die Y2-Platzierung", () => {
  const broken = detail.replace('data-testid="meeting-prep-slot"\n          aria-live="polite"\n          className="pointer-events-none absolute inset-x-2 top-2 z-10"', 'data-testid="meeting-prep-slot"\n          aria-live="polite"\n          className="pointer-events-none absolute inset-x-2 bottom-2 z-10"');
  assert.notEqual(broken, detail, "Gegenprobe muss die Platzierung veraendern");
  assert.throws(() => checkPrepPosition(broken));
});
