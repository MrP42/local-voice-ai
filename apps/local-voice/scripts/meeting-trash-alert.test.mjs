// Echte Papierkorb-Komponente mit synthetischen IPC-Antworten, ohne App/Server.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import vm from "node:vm";

const require = createRequire(import.meta.url);
const ts = require("typescript");
const React = require("react");
const { renderToStaticMarkup } = require("react-dom/server");
const read = (file) => readFileSync(new URL(`../src/components/${file}`, import.meta.url), "utf8");
const source = read("settings/meetings/TrashView.tsx");

function evaluate(code, imports) {
  const context = { exports: {}, require: (id) => imports[id] ?? require(id), requestAnimationFrame: () => {} };
  const js = ts.transpileModule(code, { compilerOptions: {
    module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022, jsx: ts.JsxEmit.React, esModuleInterop: true,
  } }).outputText;
  vm.runInNewContext(js, context);
  return context.exports;
}

function rig(code, fail) {
  let cursor = 0;
  let mounted = false;
  const slots = [];
  const effects = [];
  const state = { fail };
  const slot = (initial) => {
    const index = cursor++;
    if (!(index in slots)) slots[index] = initial;
    return [slots[index], (value) => { slots[index] = typeof value === "function" ? value(slots[index]) : value; }];
  };
  const hooks = { ...React,
    useState: slot,
    useRef: (current) => slot({ current })[0],
    useCallback: (fn) => fn,
    useEffect: (fn) => { if (!mounted) effects.push(fn); },
  };
  const reply = (operation, data) => async () => state.fail === operation
    ? { status: "error", error: "synthetic" } : { status: "ok", data };
  const { TrashView } = evaluate(code, {
    react: hooks,
    "react-i18next": { useTranslation: () => ({ t: (key) => key }) },
    "@/bindings": { commands: {
      meetingsListTrash: reply("list", [{ id: "synthetic-id", title: "Synthetic" }]),
      meetingsRestore: reply("restore", null), meetingsPurge: reply("purge", null),
    } },
    "@/lib/meetingsBus": { notifyMeetingsChanged: () => {}, useMeetingsChanged: () => {} },
    "../../ui/Alert": evaluate(read("ui/Alert.tsx"), {}),
    "../../ui/Button": { Button: (props) => React.createElement("button", props) },
    "../../ui/Dialog": { Dialog: () => null },
    "./notes/useNotesAutosave": { discardNotesDraft: () => {} },
  });
  const render = () => { cursor = 0; const tree = TrashView({ onClose: () => {} }); mounted = true; return tree; };
  const find = (node, predicate) => {
    if (!node || typeof node !== "object") return;
    if (predicate(node)) return node;
    for (const child of React.Children.toArray(node.props?.children)) {
      const found = find(child, predicate);
      if (found) return found;
    }
  };
  render();
  effects.forEach((effect) => effect());
  return { state, render, find, settle: () => new Promise(setImmediate) };
}

async function checkAlert(code, operation) {
  const r = rig(code, operation);
  await r.settle();
  if (operation === "restore") {
    const restore = r.find(r.render(), (node) => node.props?.children === "meetings.trash.restore");
    restore.props.onClick();
    await r.settle();
  }
  const tree = r.render();
  const alert = r.find(tree, (node) => node.props?.role === "alert");
  assert.ok(alert, `${operation}: Fehler muss als Alert erreichbar sein`);
  assert.match(renderToStaticMarkup(alert), new RegExp(`meetings.trash.${operation === "list" ? "loadFailed" : "restoreFailed"}`));
  if (operation === "restore") assert.ok(r.find(tree, (node) => node.props?.["data-testid"] === "trash-row"));
  r.state.fail = null;
  const retry = r.find(tree, (node) => node.props?.children === `meetings.trash.${operation === "list" ? "retry" : "restore"}`);
  retry.props.onClick();
  await r.settle();
  assert.equal(r.find(r.render(), (node) => node.props?.role === "alert"), undefined);
}

for (const operation of ["list", "restore"]) {
  test(`Y9 ${operation}: Fehler ist ein Alert und erneuter Versuch gelingt`, () => checkAlert(source, operation));
  test(`Gegenprobe ${operation}: ohne Alert-Semantik bleibt der Fehler unerreichbar`, async () => {
    const broken = source.replaceAll(' role="alert"', "");
    assert.notEqual(broken, source);
    await assert.rejects(() => checkAlert(broken, operation), /Fehler muss als Alert erreichbar sein/);
  });
}

const actions = read("settings/meetings/MeetingActions.tsx");
function checkLiveAction(code) {
  const { MeetingActions } = evaluate(code, {
    "react-i18next": { useTranslation: () => ({ t: (key) => key }) },
    "../../ui/ActionMenu": { ActionMenu: () => null },
    "../../ui/IconAction": { IconAction: () => null },
    "./ask/useAskFloat": { ASK_KEY_ARIA: "synthetic" },
  });
  for (const live of [true, false]) {
    const tree = MeetingActions({ mode: "menu-all", live });
    const menu = React.Children.toArray(tree.props.children).find((node) => node.props.trigger.testId === "meeting-menu");
    const move = menu.props.items.find((item) => item.testId === "menu-delete");
    assert.equal(move.label, "meetings.trash.move");
    assert.equal(move.disabled, live, "Nur die laufende Aufnahme muss gesperrt bleiben");
  }
}

test("Live-Menue sperrt In den Papierkorb waehrend der Aufnahme", () => checkLiveAction(actions));
test("Gegenprobe: ohne Live-Sperre kann die laufende Aufnahme verschoben werden", () => {
  const broken = actions.replaceAll("disabled: live,", "disabled: false,");
  assert.notEqual(broken, actions);
  assert.throws(() => checkLiveAction(broken), /laufende Aufnahme muss gesperrt bleiben/);
});
