import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const ts = require("typescript");
const React = require("react");
const source = readFileSync(new URL("../../src/components/settings/meetings/RecWorkspace.tsx", import.meta.url), "utf8");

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
