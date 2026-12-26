// Vertrag lva#1242 (Codex zum Entwurf Runde 4): Text der Vorlesen-Seiten, Bücher und Bibliothek
// reist mit Beleg oder unbelegt, nie als eigener Text. Eigene Zwecke gehören Besprechung,
// Gespräch, Hilfe und Hörprobe.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";

const wurzel = new URL("..", import.meta.url).pathname;
const SEITEN = [
  "src/components/settings/tts",
  "src/components/library",
  "src/lib/reader",
  "src/lib/library",
];
const AUSNAHMEN = new Set(["src/lib/reader/seitenText.ts"]);
const EIGEN = /eigenerText\s*\(|art:\s*["']eigen["']|art:\s*["']frei["']/;

const dateien = (dir) =>
  readdirSync(dir).flatMap((n) => {
    const p = join(dir, n);
    if (statSync(p).isDirectory()) return dateien(p);
    return /\.(ts|tsx)$/.test(n) ? [p] : [];
  });

test("Seitenansichten geben ihren Text nie als eigenen Text aus", () => {
  const funde = SEITEN.flatMap((d) => dateien(join(wurzel, d)))
    .map((p) => relative(wurzel, p).replaceAll("\\", "/"))
    .filter((p) => !AUSNAHMEN.has(p) && !/\.test\.tsx?$/.test(p))
    .filter((p) => EIGEN.test(readFileSync(join(wurzel, p), "utf8")));
  assert.deepEqual(funde, []);
});

test("die Form `frei` gibt es nicht mehr", () => {
  const s = readFileSync(join(wurzel, "src/bindings.ts"), "utf8");
  const typ = s.match(/export type TextHerkunft =[\s\S]*?\nexport /)?.[0] ?? "";
  assert.ok(typ.includes('"beleg"') && typ.includes('"unbelegt"'), typ);
  assert.ok(!typ.includes('"frei"'), typ);
});
