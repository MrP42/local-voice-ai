// Echte Navigations-Handler mit synthetischem Ansichtszustand, ohne App/Server.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { runInNewContext } from "node:vm";
import test from "node:test";

const require = createRequire(import.meta.url);
const ts = require("typescript");
const read = (file) => readFileSync(new URL(`../src/components/settings/meetings/${file}.tsx`, import.meta.url), "utf8").replaceAll("\r\n", "\n");
const settings = read("MeetingsSettings");
const list = read("MeetingList");

function handler(source, name, scope) {
  const tree = ts.createSourceFile("component.tsx", source, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
  let initializer;
  const visit = (node) => {
    if (ts.isVariableDeclaration(node) && node.name.getText(tree) === name) initializer = node.initializer;
    ts.forEachChild(node, visit);
  };
  visit(tree);
  assert.ok(initializer, `Handler ${name} fehlt`);
  const js = ts.transpileModule(`const result = ${initializer.getText(tree)};`, {
    compilerOptions: { target: ts.ScriptTarget.ES2022 },
  }).outputText;
  return runInNewContext(`(() => { ${js}\nreturn result; })()`, scope);
}

function rig(source = settings) {
  const state = { selected: null, trash: true, pm: "synthetic-pm", suite: "synthetic-suite", tab: "chat", drawer: true, project: "synthetic-project" };
  const scope = {
    useCallback: (fn) => fn,
    setSelected: (value) => { state.selected = value; },
    setSelectedId: () => {},
    setTrashOpen: (value) => { state.trash = value; },
    setOpenPm: (value) => { state.pm = value; },
    setOpenSuite: (value) => { state.suite = value; },
    setRightTab: (value) => { state.tab = value; },
    setBriefRun: () => {}, setGlobalFilter: () => {},
    notesTabRef: { current: "ai" }, trashOpener: { current: null },
    projects: { select: (id) => { state.project = id; } },
    layout: { drawer: { setOpen: (value) => { state.drawer = value; } } },
    document: { activeElement: null }, HTMLElement: class {},
    requestAnimationFrame: () => {}, ALL_PROJECTS: "all",
  };
  scope.select = handler(source, "select", scope);
  scope.showOverview = handler(source, "showOverview", scope);
  return { state, scope, run: (name, ...args) => handler(source, name, scope)(...args) };
}

function checkReturn(source) {
  for (const action of ["showOverview", "closeTrash", "goToProject"]) {
    const r = rig(source);
    r.run(action, "synthetic-folder");
    assert.equal(r.state.trash, false, `${action}: Papierkorb muss weichen`);
    assert.equal(r.state.selected, null);
    assert.equal(r.state.pm, null, `${action}: altes Projektprotokoll muss weichen`);
    assert.equal(r.state.suite, null, `${action}: alte Projektseite muss weichen`);
    assert.equal(r.state.tab, "ai", `${action}: gemerkter Notizreiter statt verdeckter Uebersicht`);
    assert.equal(r.state.drawer, false);
    if (action === "closeTrash") assert.equal(r.state.project, "all");
    if (action === "goToProject") assert.equal(r.state.project, "synthetic-folder");
  }
}

test("Papierkorb kehrt ueber Zurueck und Projektauswahl zur Uebersicht zurueck", () => checkReturn(settings));
test("Gegenprobe: nur Papierkorb schliessen laesst alte Inhalte vor der Uebersicht", () => {
  const broken = settings.replace("    showOverview();\n    projects.select(ALL_PROJECTS);", "    setTrashOpen(false);\n    projects.select(ALL_PROJECTS);");
  assert.ok(broken !== settings, "Gegenprobe muss den Rueckweg aendern");
  assert.throws(() => checkReturn(broken), /altes Projektprotokoll/);
});

function checkOpen(source) {
  const r = rig(source);
  r.run("openTrash");
  assert.equal(r.state.trash, true);
  assert.equal(r.state.pm, null, "Papierkorb darf keine alte Projektansicht behalten");
  assert.equal(r.state.suite, null);
  assert.equal(r.state.tab, "ai");
  assert.equal(r.state.drawer, false);
}

test("Papierkorb oeffnet aus Projektansicht und Fragen mit sauberem Rueckweg", () => checkOpen(settings));
test("Gegenprobe: nur die Aufnahme abwaehlen behaelt die alte Projektansicht", () => {
  const broken = settings.replace("    showOverview();\n    setTrashOpen(true);", "    select(null);\n    setTrashOpen(true);");
  assert.ok(broken !== settings, "Gegenprobe muss den Einstieg aendern");
  assert.throws(() => checkOpen(broken), /alte Projektansicht/);
});

function checkDestinations(source) {
  for (const action of ["openPmDoc", "openPmRun", "openSuiteProject", "openGlobal", "openBrief"]) {
    const r = rig(source);
    r.run(action, action === "openBrief" ? { filter: {}, thread_id: "synthetic-thread" } : "synthetic-target");
    assert.equal(r.state.trash, false, `${action}: Ziel darf nicht vom Papierkorb verdeckt bleiben`);
    if (action === "openGlobal" || action === "openBrief") assert.equal(r.state.tab, "chat");
  }
}

test("Projektprotokoll, Projektseite und Fragen verlassen den Papierkorb", () => checkDestinations(settings));
test("Gegenprobe: Fragen ohne Ansichtswechsel bleiben vom Papierkorb verdeckt", () => {
  const broken = settings.replace('        setTrashOpen(false);\n        setRightTab("chat");', '        setRightTab("chat");');
  assert.ok(broken !== settings, "Gegenprobe muss die Fragen-Navigation aendern");
  assert.throws(() => checkDestinations(broken), /openGlobal: Ziel/);
});

function checkActivate(source) {
  const r = rig();
  let overviewCalls = 0;
  handler(source, "activate", {
    ...r.scope, selection: "synthetic-folder", setListOpen: () => {},
    onBrowse: () => {}, onOverview: () => { overviewCalls++; r.scope.showOverview(); },
  })("synthetic-folder");
  assert.equal(overviewCalls, 1, "Auch das bereits gewaehlte Projekt muss die Uebersicht oeffnen");
  assert.equal(r.state.trash, false);
}

test("Bereits gewaehltes Projekt fuehrt aus Detail und Papierkorb zur Uebersicht", () => checkActivate(list));
test("Gegenprobe: altes Aufklappen kehrt vor dem Ansichtswechsel zurueck", () => {
  const broken = list.replace('  const activate = (id: string) => {', '  const activate = (id: string) => {\n    if (selection === id) return;');
  assert.ok(broken !== list, "Gegenprobe muss die Projektauswahl aendern");
  assert.throws(() => checkActivate(broken), /bereits gewaehlte Projekt/);
});
