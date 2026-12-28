// Läuft ohne Zusatzwerkzeuge: node --experimental-strip-types --test tests/unit/languages.test.ts
// lva#1265: Freigabeliste aus src/i18n/languages.json. Gespeicherte Präferenz (Datumsformate,
// fachliche Werte) und wirksame Oberflächensprache sind zwei verschiedene Werte.
import test from "node:test";
import assert from "node:assert/strict";
import { readdirSync } from "node:fs";
import {
  LANGUAGES,
  RELEASED_LANGUAGES,
  isReleased,
  resolveLanguage,
  uiLanguage,
} from "../../src/i18n/languages.ts";

test("nur Deutsch und Englisch sind freigegeben (Produktentscheidung lva#1265)", () => {
  assert.deepEqual(RELEASED_LANGUAGES.map((l) => l.code).sort(), ["de", "en"]);
});

test("jede Sprache mit Verzeichnis steht im Manifest, keine fällt still heraus", () => {
  const dirs = readdirSync(
    new URL("../../src/i18n/locales/", import.meta.url),
    {
      withFileTypes: true,
    },
  )
    .filter((e) => e.isDirectory())
    .map((e) => e.name);
  assert.deepEqual(LANGUAGES.map((l) => l.code).sort(), dirs.sort());
});

test("die Auflösung der Präferenz bleibt wie bisher, auch für nicht freigegebene Sprachen", () => {
  const erwartet: Array<[string | null | undefined, string | null]> = [
    ["de", "de"],
    ["de-AT", "de"],
    ["DE_ch", "de"],
    ["en-US", "en"],
    ["fr", "fr"],
    ["fr_CA", "fr"],
    ["ar-EG", "ar"],
    ["he-IL", "he"],
    ["zh", "zh"],
    ["zh-CN", "zh"],
    ["zh-TW", "zh-TW"],
    ["zh-tw", "zh-TW"],
    ["zh-HK", "zh-TW"],
    ["zh-Hant-CN", "zh-TW"],
    ["zh-Hans-TW", "zh"],
    ["yue", "zh-TW"],
    ["yue-Hans", "zh"],
    ["sw-KE", null],
    ["", null],
    [null, null],
    [undefined, null],
  ];
  for (const [eingabe, ziel] of erwartet)
    assert.equal(resolveLanguage(eingabe), ziel, String(eingabe));
});

test("wirksame Oberflächensprache: freigegeben bleibt, alles andere wird Englisch", () => {
  assert.equal(uiLanguage("de"), "de");
  assert.equal(uiLanguage("de-DE"), "de");
  assert.equal(uiLanguage("en-GB"), "en");
  for (const code of LANGUAGES.filter((l) => !l.freigegeben).map((l) => l.code))
    assert.equal(uiLanguage(code), "en", code);
  for (const code of ["zh-Hant-HK", "sw", "", null, undefined])
    assert.equal(uiLanguage(code), "en", String(code));
});

test("isReleased kennt nur exakte Codes aus dem Manifest", () => {
  assert.equal(isReleased("de"), true);
  assert.equal(isReleased("de-DE"), false);
  assert.equal(isReleased("fr"), false);
  assert.equal(isReleased("toString"), false);
});
