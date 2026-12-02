// lva#1105: Rückweg aus dem Buch und globale Navigation müssen unterscheidbar sein.
// Lauf: node --test scripts/library-navigation.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

for (const language of ["de", "en"]) {
  test(`${language}: Buch-Rückweg hat einen anderen zugänglichen Namen als die Navigation`, () => {
    const strings = JSON.parse(readFileSync(
      new URL(`../src/i18n/locales/${language}/translation.json`, import.meta.url),
      "utf8",
    ));
    // BookDetail und Leser verwenden library.back, Sidebar verwendet sidebar.library.
    const back = strings.library.back.trim();
    const navigation = strings.sidebar.library.trim();
    assert.ok(back.length > 0);
    assert.ok(navigation.length > 0);
    assert.notEqual(back, navigation);
  });
}
