import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import { runInNewContext } from "node:vm";
import test from "node:test";

const read = (file) => readFileSync(new URL(`../src/components/settings/meetings/${file}`, import.meta.url), "utf8").replaceAll("\r\n", "\n");
const editor = read("notes/NoteBlocksEditor.tsx");
const ask = read("ask/AskFloat.tsx");

// Den echten Effekt mit synthetischen Layoutwerten ausfuehren. Ein verborgen
// eingehaengter Block muss nach dem Reiterwechsel wieder eine Zeilenhoehe haben.
const checkHeight = (source) => {
  const body = source.match(/\/\/ Hoehe folgt[\s\S]*?useLayoutEffect\(\(\) => \{([\s\S]*?)\n  \}, \[block.text, block.kind\]\);/)?.[1];
  assert.ok(body);
  let visible = false;
  let height = 24;
  let resize;
  let observed;
  let disconnected = false;
  const parent = {};
  const el = { style: {}, parentElement: parent, get scrollHeight() { return visible ? height : 0; } };
  const cleanup = runInNewContext(`(() => {${body}\n})()`, {
    ref: { current: el },
    ResizeObserver: class {
      constructor(callback) { resize = callback; }
      observe(target) { observed = target; }
      disconnect() { disconnected = true; }
    },
  });
  visible = true;
  resize?.();
  assert.equal(el.style.height, "24px", "Reiterwechsel muss den verborgenen Block neu messen");
  assert.equal(observed, parent);
  height = 48;
  resize();
  assert.equal(el.style.height, "48px", "Umbruch nach Breitenwechsel muss mitwachsen");
  cleanup();
  assert.equal(disconnected, true);
};

test("Notizblock misst nach Sichtbarwerden und Breitenwechsel neu", () => checkHeight(editor));
test("Gegenprobe: einmalige Messung laesst verborgene Notizen bei null Pixeln", () => {
  const broken = editor.replace(/    const observer = new ResizeObserver\(measure\);[\s\S]*?return \(\) => observer.disconnect\(\);/, "");
  assert.ok(broken !== editor, "Gegenprobe muss die Neumessung entfernen");
  assert.throws(() => checkHeight(broken), /Reiterwechsel/);
});

const checkEscape = (source) => {
  const handler = source.match(/    const onKey = \(event: KeyboardEvent\) => \{[\s\S]*?\n    \};/)?.[0];
  assert.ok(handler);
  let closed = 0;
  let modalVisible = false;
  class Node {}
  class Element extends Node {
    constructor(modal = false) { super(); this.modal = modal; }
    closest() { return this.modal ? this : null; }
  }
  const onKey = runInNewContext(`${stripTypeScriptTypes(handler)}\nonKey`, {
    Node, Element,
    frame: { current: { contains: () => false } },
    document: { querySelectorAll: () => modalVisible ? [{ getClientRects: () => [1] }] : [] },
    onCloseRef: { current: () => { closed++; } },
  });
  const press = (overrides = {}) => {
    let prevented = false;
    onKey({ key: "Escape", target: new Element(), preventDefault: () => { prevented = true; }, ...overrides });
    return prevented;
  };
  assert.equal(press(), true, "Esc muss auch nach dem Wechsel zum Blattreiter schliessen");
  assert.equal(closed, 1);
  for (const overrides of [{ defaultPrevented: true }, { isComposing: true }, { key: "Enter" }, { target: new Element(true) }]) {
    assert.equal(press(overrides), false);
  }
  modalVisible = true;
  assert.equal(press(), false);
  assert.equal(closed, 1, "Menues, IME und modale Dialoge behalten ihre Taste");
};

test("Esc schliesst Fragen nach Reiterwechsel und respektiert Dialoge und IME", () => checkEscape(ask));
test("Gegenprobe: Fokusbindung laesst Fragen nach Reiterwechsel offen", () => {
  const broken = ask.replace('      event.preventDefault();', '      if (!(target instanceof Node) || !frame.current?.contains(target)) return;\n      event.preventDefault();');
  assert.ok(broken !== ask, "Gegenprobe muss die Fokusbindung einfuegen");
  assert.throws(() => checkEscape(broken), /Esc muss/);
});
