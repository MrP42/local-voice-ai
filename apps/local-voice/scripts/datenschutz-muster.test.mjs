// lva#1110: Doku-Vertraege; Gegenproben veraendern nur Kopien im Speicher.
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import test from "node:test";

const root = new URL("../../../", import.meta.url);
const folder = "docs/datenschutz/";
const files = [
  "README.md",
  "dsfa.md",
  "information-teilnehmende.md",
  "einwilligung-protokollierung.md",
  "einwilligung-sprecherwiedererkennung.md",
  "tom.md",
];
const read = (path) => readFileSync(new URL(path, root), "utf8");
const load = () => new Map(files.map((file) => [file, read(folder + file)]));
const requireText = (text, pattern, message) => {
  assert.ok(pattern.test(text), message);
};

function warnings(documents) {
  for (const file of files) {
    const text = documents.get(file);
    assert.ok(typeof text === "string", `Dokument fehlt: ${file}`);
    requireText(text, /Entwurf/, `Entwurfsstatus fehlt: ${file}`);
    requireText(text, /keine Rechtsberatung/i, `Beratungsgrenze fehlt: ${file}`);
    requireText(text, /vor Einsatz.*Datenschutz/i, `Pruefpflicht fehlt: ${file}`);
    assert.ok(!text.includes("\r"), `LF erforderlich: ${file}`);
  }
}

function links(documents, present = existsSync) {
  for (const [file, text] of documents) {
    for (const match of text.matchAll(/\[[^\]]+\]\(([^)]+)\)/g)) {
      assert.ok(!/^[a-z]+:/i.test(match[1]), `Lokaler Beleg erwartet: ${file}`);
      const target = new URL(match[1], new URL(folder + file, root));
      target.hash = "";
      assert.ok(present(fileURLToPath(target)), `Linkziel fehlt in ${file}`);
    }
  }
}

test("Paket vollstaendig, Entwurf und Pruefpflicht in jedem einzeln nutzbaren Muster", () => {
  const documents = load();
  warnings(documents);
  for (const file of files) {
    for (const marker of [/Entwurf/g, /keine Rechtsberatung/gi, /vor Einsatz[^\n]*Datenschutz/gi]) {
      const changed = new Map(documents);
      changed.set(file, documents.get(file).replace(marker, ""));
      assert.throws(() => warnings(changed), assert.AssertionError);
    }
    const missing = new Map(documents);
    missing.delete(file);
    assert.throws(() => warnings(missing), assert.AssertionError);
  }
});

test("Alle geaenderten Dateien haben LF; CR-Gegenprobe wird abgewiesen", () => {
  const lf = (text) => assert.ok(!text.includes("\r"), "LF erforderlich");
  const paths = ["docs/README.md", "apps/local-voice/scripts/datenschutz-muster.test.mjs", ...files.map((file) => folder + file)];
  for (const path of paths) {
    const text = read(path);
    lf(text);
    assert.throws(() => lf(text + "\r\n"), assert.AssertionError);
  }
});

test("Muster und technische Belege sind lokal verlinkt; fehlendes Ziel wird erkannt", () => {
  const documents = load();
  links(documents);
  assert.throws(() => links(new Map([["README.md", "[Beleg](nicht-vorhanden.md)"]]), () => false), assert.AssertionError);
  const index = read("docs/README.md");
  requireText(index, /\]\(datenschutz\/README\.md\)/, "Doku-Index muss das Paket erschliessen");
  assert.throws(() => requireText(index.replaceAll("datenschutz/README.md", "fehlt.md"), /\]\(datenschutz\/README\.md\)/, "Paket fehlt"), assert.AssertionError);
});

const requirements = {
  "README.md": [
    /## Datenflüsse und Codebelege/,
    /meetings\.db/,
    /mic_aec\.wav/,
    /AfterMinutes/,
    /soft_delete_meeting/,
    /globale Chatverläufe/,
    /AVV/,
    /Unterauftragnehmer/,
    /#1022/,
    /#534/,
    /participant_notice/,
    /consent_confirmed_at/,
    /MCP/,
    /Sync/,
  ],
  "dsfa.md": [/## Erforderlichkeit und Verhältnismäßigkeit/, /## Risiken und Maßnahmen/, /## Restrisiko und Entscheidung/, /\[Datenschutz-Votum\]/],
  "information-teilnehmende.md": [/\[Verantwortlicher/, /\[Datenschutzkontakt\]/, /\[konkrete gesetzliche Grundlage\]/, /\[Empfänger/, /\[Löschfrist/, /\[Aufsichtsbehörde/, /Widerspruch/, /§ 201/],
  "einwilligung-protokollierung.md": [/## Erklärung/, /\[ \] Ich willige/, /freiwillig/, /Widerruf/, /\[Widerrufskontakt\]/, /ohne Aufnahme/, /keine Sprecherwiedererkennung/i],
  "einwilligung-sprecherwiedererkennung.md": [/## Verfügbarkeit und Grenze/, /nur innerhalb derselben Besprechung/, /noch nicht umgesetzt/, /Art\. 9/, /ausdrücklich/, /Widerruf/, /\[Widerrufskontakt\]/, /ohne Sprecherwiedererkennung/],
  "tom.md": [/## Maßnahmen und Nachweise/, /Geräteverschlüsselung/, /Backups/, /Lösch/, /Zugriff/, /keine Zusicherung/i],
};

for (const [file, patterns] of Object.entries(requirements)) {
  test(`${file}: fachlicher Mindestumfang mit Gegenprobe je Anforderung`, () => {
    const text = read(folder + file);
    for (const pattern of patterns) {
      requireText(text, pattern, `Mindestumfang fehlt: ${file}`);
      const changed = text.replace(new RegExp(pattern.source, pattern.flags + "g"), "");
      assert.throws(() => requireText(changed, pattern, "Gegenprobe"), assert.AssertionError);
    }
  });
}
