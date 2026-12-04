// lva#943: Prüf- und Listenlogik des Aussprache-Dialogs (src/lib/reader/lexikon.ts).
// Die Regeln müssen dem Backend entsprechen (managers/tts/lexikon/mod.rs: ist_wort,
// ist_aussprache, validieren). Lauf: node --test scripts/lexikon-ui.test.mjs (Node >= 22.6).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import * as modul from "node:module";
import test from "node:test";
import { runInNewContext } from "node:vm";

modul.register("./test-stubs/hooks.mjs", import.meta.url);

const l = await import("../src/lib/reader/lexikon.ts");
const e = (wort, aussprache, gross_klein = false) => ({
  wort,
  aussprache,
  gross_klein,
});

// Den echten Sitzungs-Lader ausführen, ohne React oder Tauri zu starten.
const quelle = readFileSync(
  new URL("../src/components/settings/tts/TtsSettings.tsx", import.meta.url),
  "utf8",
);
const initialisierer = modul.stripTypeScriptTypes(
  quelle.match(/let lexikonSitzung[\s\S]+?(?=let lexikonEpoche = 0;)/)[0],
);
const seitenladung = (commands, speicher = new Map(), gesperrt = false) =>
  runInNewContext(`${initialisierer}\nladeLexikonSitzung`, {
    commands,
    localStorage: {
      getItem: (key) => {
        if (gesperrt) throw new Error("Speicher gesperrt");
        return speicher.get(key) ?? null;
      },
      setItem: (key, wert) => speicher.set(key, wert),
    },
    crypto: {
      getRandomValues: (werte) => {
        werte[0] = 4_000_000_000;
        return werte;
      },
    },
  });

for (const wert of [null, "NaN", "ungültig", "4000000000"]) {
  test(`Sitzung folgt dem laufenden Backend bei Speicherwert ${wert}`, async () => {
    let aktuell = 17;
    const commands = {
      lexikonSitzung: async () => ({ status: "ok", data: ++aktuell }),
    };
    const speicher = new Map(wert === null ? [] : [["lexikon-sitzung", wert]]);
    const laden = seitenladung(commands, speicher);
    assert.equal(await laden(), 18);
    assert.equal(await laden(), 18, "eine Sitzung pro Seitenladung");
    speicher.clear();
    assert.equal(await seitenladung(commands, speicher)(), 19);
  });
}

test("Gesperrter Speicher erzeugt keinen zufälligen Sitzungssprung", async () => {
  let aktuell = 3;
  const commands = {
    lexikonSitzung: async () => ({ status: "ok", data: ++aktuell }),
  };
  assert.equal(await seitenladung(commands, new Map(), true)(), 4);
  assert.equal(await seitenladung(commands)(), 5);
});

test("Gleichzeitige Kontexte teilen eine noch ausstehende Sitzung", async () => {
  let aufloesen;
  const laden = seitenladung({
    lexikonSitzung: () =>
      new Promise((r) => {
        aufloesen = r;
      }),
  });
  const a = laden();
  const b = laden();
  assert.equal(a, b);
  aufloesen({ status: "ok", data: 23 });
  assert.equal(await a, 23);
});

test("Fehlgeschlagene Sitzungsvergabe kann erneut versucht werden", async () => {
  let versuch = 0;
  const laden = seitenladung({
    lexikonSitzung: async () =>
      ++versuch === 1
        ? { status: "error", error: "vorübergehend" }
        : { status: "ok", data: 8 },
  });
  await assert.rejects(async () => laden(), /vorübergehend/);
  assert.equal(await laden(), 8);
});

test("Wort: gültige Formen", () => {
  for (const w of ["Microsoft", "GE", "A4", "Rock’n’Roll", "O'Neill", "E-Mail", "Ärzte"])
    assert.equal(l.wortBefund(w), null, w);
});

test("Wort: ungültige Formen", () => {
  assert.equal(l.wortBefund(""), "wort_leer");
  assert.equal(l.wortBefund("zwei Wörter"), "wort_zeichen");
  assert.equal(l.wortBefund("123"), "wort_zeichen");
  assert.equal(l.wortBefund("-ab"), "wort_zeichen");
  assert.equal(l.wortBefund("x".repeat(81)), "wort_zu_lang");
  assert.equal(l.wortBefund("ä".repeat(80)), null);
});

test("Aussprache: Zeichen und Ränder", () => {
  assert.equal(l.ausspracheBefund("Maikrosoft"), null);
  assert.equal(l.ausspracheBefund("Dschi-Ie, Punkt."), null);
  assert.equal(l.ausspracheBefund(" Mai"), "aussprache_zeichen");
  assert.equal(l.ausspracheBefund("Mai!"), "aussprache_zeichen");
  assert.equal(l.ausspracheBefund("[lachen]"), "aussprache_zeichen");
  assert.equal(l.ausspracheBefund("42"), "aussprache_zeichen");
  assert.equal(l.ausspracheBefund(""), "aussprache_leer");
  assert.equal(l.ausspracheBefund("a".repeat(161)), "aussprache_zu_lang");
});

test("Doppelt: Groß/Klein-Regel wie validieren()", () => {
  const b = (liste) => l.befunde(liste).map((z) => z.wort);
  assert.deepEqual(b([e("GE", "a"), e("ge", "b")]), [null, "doppelt"]);
  assert.deepEqual(b([e("GE", "a", true), e("ge", "b", true)]), [null, null]);
  assert.deepEqual(b([e("GE", "a", true), e("GE", "b", true)]), [null, "doppelt"]);
  assert.deepEqual(b([e("GE", "a", true), e("ge", "b")]), [null, "doppelt"]);
});

test("Leerzeilen, Vergleich, Vorschläge übernehmen", () => {
  assert.deepEqual(l.ohneLeerzeilen([e("", ""), e("A", "b")]), [e("A", "b")]);
  assert.equal(l.gleich([e("A", "b")], [e("A", "b")]), true);
  assert.equal(l.gleich([e("A", "b")], [e("A", "b", true)]), false);
  const neu = l.vorschlaegeUebernehmen(
    [e("Microsoft", "Maikrosoft")],
    [e("microsoft", "x"), e("Meeting", "Mieting"), e("meeting", "y")],
  );
  assert.deepEqual(
    neu.map((x) => x.wort),
    ["Microsoft", "Meeting"],
  );
});

test("Markierung als Startwort", () => {
  assert.equal(l.wortAusMarkierung("  „Microsoft“, "), "Microsoft");
  assert.equal(l.wortAusMarkierung("zwei Wörter"), "");
  assert.equal(l.wortAusMarkierung(null), "");
});

test("Dokument wird auf die Byte-Grenze gekürzt, ohne Zeichen zu zerschneiden", () => {
  const kurz = "ä".repeat(10);
  assert.equal(l.dokumentFuerVorschlaege(kurz), kurz);
  const lang = "ä".repeat(l.MAX_DOKUMENT_BYTES / 2 + 1);
  const out = l.dokumentFuerVorschlaege(lang);
  assert.ok(new TextEncoder().encode(out).length <= l.MAX_DOKUMENT_BYTES);
  assert.ok(!out.includes("�"));
});

test("NFC: zerlegte Eingaben gelten wie zusammengesetzte (wie das Backend)", () => {
  const zerlegt = "Ku\u0308ndigung";
  assert.equal(l.wortBefund(zerlegt), null);
  assert.equal(l.ausspracheBefund("Ku\u0308n-di-gung"), null);
  assert.deepEqual(
    l.befunde([e("K\u00fcndigung", "a"), e(zerlegt, "b", true)]).map((z) => z.wort),
    [null, "doppelt"],
  );
  const mit = l.vorschlaegeUebernehmen([e("K\u00fcndigung", "a")], [e(zerlegt, "b", true)]);
  assert.equal(mit.length, 1);
});

test("NFC: gespeicherte Liste ist normalisiert, Leerzeilen fallen weg", () => {
  const liste = l.ohneLeerzeilen([e("Ku\u0308ndigung", "Ku\u0308n"), e("", "")]);
  assert.deepEqual(liste, [e("K\u00fcndigung", "K\u00fcn")]);
});
