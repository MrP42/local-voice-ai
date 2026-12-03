import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import test from "node:test";
import { runInNewContext } from "node:vm";

const source = readFileSync(
  new URL("../src/components/settings/meetings/MeetingDetail.tsx", import.meta.url),
  "utf8",
);

// Die echten Handler mit synthetischer Uhr ausfuehren, ohne WebView oder Player.
function harness(text = source, load = () => Promise.resolve(900)) {
  const block = text.slice(
    text.indexOf("  const rowClickTimer ="),
    text.indexOf("  const slideMarksBySegment ="),
  );
  const constant = text.match(/const ROW_CLICK_DELAY_MS = \d+;/)?.[0] ?? "";
  let now = 0;
  let nextId = 0;
  const timers = new Map();
  const effects = [];
  const seeks = [];
  class Element {
    closest() { return false; }
  }
  const row = new Element();
  const onClick = runInNewContext(
    stripTypeScriptTypes(`${constant}\n${block}\nonRowClick;`),
    {
      useRef: (current) => ({ current }),
      useEffect: (effect) => effects.push(effect),
      invoke: (command) => {
        assert.equal(command, "get_double_click_time_ms");
        return load();
      },
      setTimeout: (callback, delay) => {
        const id = ++nextId;
        timers.set(id, { at: now + delay, callback });
        return id;
      },
      clearTimeout: (id) => timers.delete(id),
      Element,
      selectsIn: () => false,
      player: { canSeek: true },
      playerRef: { current: { seek: (...args) => seeks.push(args) } },
      editingIndex: null,
    },
  );
  const cleanup = effects.map((effect) => effect());
  return {
    seeks,
    click: (detail = 1) => onClick(
      { detail, target: row, currentTarget: row },
      { segment_index: 0, start_ms: 1200, channel: 1 },
    ),
    advance(ms) {
      now += ms;
      for (const [id, timer] of timers) {
        if (timer.at <= now) {
          timers.delete(id);
          timer.callback();
        }
      }
    },
    unmount: () => cleanup.forEach((fn) => fn?.()),
  };
}

async function checkSlowDoubleClick(text = source) {
  const h = harness(text);
  await Promise.resolve();
  h.click();
  h.advance(700);
  assert.deepEqual(h.seeks, [], "vor dem zweiten Klick darf kein Sprung erfolgen");
  h.click(2);
  h.advance(1000);
  assert.deepEqual(h.seeks, []);
}

test("900 ms Systemzeit: langsamer Doppelklick springt nicht", async () => {
  await checkSlowDoubleClick();
});

test("Einzelklick wartet auf die Systemzeit und spielt genau einmal ab", async () => {
  for (const delay of [250, 900, 1200]) {
    const h = harness(source, () => Promise.resolve(delay));
    await Promise.resolve();
    h.click();
    h.advance(delay - 1);
    assert.deepEqual(h.seeks, []);
    h.advance(1);
    assert.deepEqual(h.seeks, [[1200, 1]]);
    h.advance(2000);
    assert.equal(h.seeks.length, 1);
  }
});

test("fehlende oder ungueltige Systemzeit: Rueckfall auf 500 ms", async () => {
  for (const load of [
    () => Promise.reject(new Error("synthetic")),
    ...[0, -1, NaN, Infinity, undefined, "900"].map(
      (value) => () => Promise.resolve(value),
    ),
    () => new Promise(() => {}),
  ]) {
    const h = harness(source, load);
    await Promise.resolve();
    await Promise.resolve();
    h.click();
    h.advance(499);
    assert.deepEqual(h.seeks, []);
    h.advance(1);
    assert.deepEqual(h.seeks, [[1200, 1]]);
  }
});

test("Aushaengen bricht einen wartenden Zeilenklick ab", async () => {
  const h = harness();
  await Promise.resolve();
  h.click();
  h.unmount();
  h.advance(2000);
  assert.deepEqual(h.seeks, []);
});

test("Gegenprobe: feste 500 ms lassen den langsamen Doppelklick springen", async () => {
  const broken = source.replace(
    /invoke<number>\("get_double_click_time_ms"\)/,
    "Promise.resolve(500)",
  );
  assert.notEqual(broken, source, "Gegenprobe muss die Systemabfrage ersetzen");
  await assert.rejects(checkSlowDoubleClick(broken), /vor dem zweiten Klick/);
});
