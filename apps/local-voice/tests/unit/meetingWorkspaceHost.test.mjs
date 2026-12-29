import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const ts = require("typescript");
const React = require("react");
const source = readFileSync(new URL("../../src/components/settings/meetings/RecWorkspace.tsx", import.meta.url), "utf8").replaceAll("\r\n", "\n");

function parsesWorkspace(text) {
  const parsed = ts.createSourceFile("RecWorkspace.tsx", text, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
  assert.deepEqual(parsed.parseDiagnostics.map((diagnostic) => diagnostic.code), [], "Workspace muss gueltiges TSX sein");
}

test("Zusammengefuehrter Workspace ist gueltiges TSX", () => parsesWorkspace(source));

test("Gegenprobe: Konfliktmarker machen den Workspace ungueltig", () => {
  const baseline = source.replace("  const chatSeen =", "<<<<<<< HEAD\n=======\n>>>>>>> origin/main\n  const chatSeen =");
  assert.notEqual(baseline, source, "Gegenprobe muss Konfliktmarker einfuegen");
  assert.throws(() => parsesWorkspace(baseline), /gueltiges TSX/);
});

// Die echten JSX-Zweige auswerten: React darf einen Portal-Host mit manuell
// eingehaengten Kindern nicht fuer einen anderen Inhalt wiederverwenden.
function hosts(text) {
  const expression = text.match(/\{detailActive \? \(([\s\S]*?)\) : \(\s*idleContent\s*\)\}/);
  assert.ok(expression, "Inhaltszweige muessen vorhanden sein");
  const detail = ts.transpileModule(`const host = (${expression[1]});`, {
    compilerOptions: { jsx: ts.JsxEmit.React, target: ts.ScriptTarget.ES2022 },
  }).outputText;
  return [React.createElement("div"), new Function("React", "slotRefs", "dockPad", `${detail}; return host;`)(React, { content() {} }, 0)];
}

function separateHosts(text) {
  const [overview, detail] = hosts(text);
  assert.equal(overview.type, detail.type);
  assert.notEqual(overview.key, detail.key, "Uebersicht und Detail brauchen verschiedene React-Identitaeten");
}

test("Uebersicht und Detail teilen keinen DOM-Host", () => separateHosts(source));

test("Gegenprobe: ohne Schluessel bleibt der Uebersichtsknoten im Detail", () => {
  const baseline = source.replace('key="meeting-detail"', "");
  assert.ok(baseline !== source, "Gegenprobe muss den Schluessel entfernen");
  assert.throws(() => separateHosts(baseline), /verschiedene React-Identitaeten/);
});

const oldChatLatch = `const [chatSeen, setChatSeen] = useState(rightTab === "chat");
  const chatMounted = chatSeen || rightTab === "chat" || askOpen;
  useEffect(() => {
    if (rightTab === "chat" || askOpen) setChatSeen(true);
  }, [rightTab, askOpen]);`;

function keepsChat(text) {
  const block = text.match(/  const (?:\[chatSeen[^]*?|chatSeen =[^]*?)\n\n  \/\/ Das Feld/);
  assert.ok(block, "Chat-Merker muss vorhanden sein");
  const body = block[0].replace(/\n\n  \/\/ Das Feld$/, "");
  const render = new Function("rightTab", "askOpen", "useRef", "useState", "useEffect", `${body}; return chatMounted;`);
  const ref = { current: false };
  // Schliessen vor dem passiven Effekt: der erste geoeffnete Render muss
  // den Chat bereits fuer spaetere Render behalten (samt synthetischem Entwurf).
  const run = (open) => render("notes", open, () => ref, () => [false, () => {}], () => {});
  assert.equal(run(true), true);
  assert.equal(run(false), true, "Chat darf beim schnellen Schliessen nicht aushaengen");
}

test("Chat bleibt schon vor passiven Effekten eingehaengt", () => keepsChat(source));

test("Gegenprobe: passiver Chat-Merker verliert die erste schnelle Eingabe", () => {
  const baseline = source.replace(/  const (?:\[chatSeen[^]*?|chatSeen =[^]*?)\n\n  \/\/ Das Feld/, `  ${oldChatLatch}\n\n  // Das Feld`);
  keepsChat(source);
  assert.throws(() => keepsChat(baseline), /schnellen Schliessen/);
});

// Nur Hooks und Portal-Anschluesse ersetzen; die Layout-Zweige kommen aus
// RecWorkspace. Start und Import sind synthetische Kinder der Aufnahmekarte.
function renderWorkspace(text, { mode = "narrow", detailActive = false, overview = true } = {}) {
  const slots = [];
  const portals = [];
  const noop = () => {};
  const react = {
    ...React,
    useRef: (current) => ({ current }),
    useState: (value) => [value, noop],
    useEffect: noop,
    useLayoutEffect: noop,
    useCallback: (fn) => fn,
    useContext: () => null,
  };
  const imports = {
    react,
    "react-dom": { createPortal: (children, target) => { portals.push({ children, target }); return null; } },
    "react-i18next": { useTranslation: () => ({ t: (key) => key }) },
    "lucide-react": Object.fromEntries(["PanelLeftClose", "PanelLeftOpen", "PanelRightClose", "PanelRightOpen", "ChevronDown", "ChevronUp", "X"].map((name) => [name, "svg"])),
    "../../ui/IconButton": { IconButton: "button" },
    "../../ui/ResizeHandle": { ResizeHandle: "separator" },
    "../../ui/TabList": { TabList: "tabs" },
    "./people/prepSlot": { PrepSlotContext: { Provider: "provider" } },
    "./ask/AskFloat": { AskFloat: "ask" },
    "./RecordingCapsule": { RecordingCapsuleSlot: { Provider: "provider" } },
    "./useStableSlot": { useStableSlot: () => {
      const slot = { host: noop.bind(null), el: {} };
      slots.push(slot);
      return slot;
    } },
  };
  const compiled = ts.transpileModule(text, {
    compilerOptions: { jsx: ts.JsxEmit.React, target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS, esModuleInterop: true },
  }).outputText;
  const module = { exports: {} };
  new Function("require", "module", "exports", compiled)((id) => {
    assert.ok(id in imports, `Unerwarteter Import: ${id}`);
    return imports[id];
  }, module, module.exports);
  const controls = React.createElement("div", null,
    React.createElement("button", { "data-testid": "synthetic-start" }),
    React.createElement("button", { "data-testid": "synthetic-import" }));
  const tree = module.exports.RecWorkspace({
    layout: { mode, ref: noop, sessions: {}, right: {}, split: { value: 50 }, drawer: { open: false, setOpen: noop }, sessionsColumn: false },
    detailActive, overview, controls, slotRefs: {}, rightTab: "notes",
    projectsRail: noop,
  });
  const nodes = [];
  const visit = (node) => {
    if (!React.isValidElement(node)) return;
    nodes.push(node);
    React.Children.forEach(node.props.children, visit);
  };
  visit(tree);
  return { nodes, slots, portals, controls };
}

function narrowOverviewControls(text) {
  const { nodes, slots, portals, controls } = renderWorkspace(text);
  const strip = nodes.filter((node) => node.props["data-testid"] === "rec-strip");
  assert.equal(strip.length, 1, "Schmale Uebersicht braucht eine Aufnahmezeile");
  assert.equal(strip[0].props.role, "region");
  assert.equal(strip[0].props["aria-label"], "meetings.layout.controls");
  assert.equal(strip[0].ref, slots[1].host, "Die Aufnahmezeile muss den Bedienungs-Host tragen");
  const portal = portals.find((entry) => entry.target === slots[1].el);
  assert.equal(portal.children.props.children[0], controls, "Start und Import muessen in diesem Host bleiben");
}

test("Schmale Uebersicht behaelt Start und Import in der benannten Aufnahmezeile", () => narrowOverviewControls(source));

test("Gegenprobe: ohne Aufnahmezeile fehlen Start und Import im schmalen Bedienbereich", () => {
  const baseline = source.replace('data-testid={narrow && !detailActive ? "rec-strip" : undefined}', "");
  assert.ok(baseline !== source, "Gegenprobe muss die Aufnahmezeile entfernen");
  assert.throws(() => narrowOverviewControls(baseline), /braucht eine Aufnahmezeile/);
});

test("Breite Uebersicht und Detailblatt bekommen keine schmale Aufnahmezeile", () => {
  for (const props of [{ mode: "wide" }, { detailActive: true, overview: false }]) {
    const { nodes } = renderWorkspace(source, props);
    assert.equal(nodes.filter((node) => node.props["data-testid"] === "rec-strip").length, 0);
  }
});
