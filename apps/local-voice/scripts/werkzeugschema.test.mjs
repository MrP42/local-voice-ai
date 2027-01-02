// Rust baut die Werkzeugliste des Systemtexts nach, um sie zu erkennen (`freigabe.rs`, lva#1414). Hier prüft
// die Oberfläche dieselben registrierten Schemata: gleiche Bytes. Lauf: node --test scripts/werkzeugschema.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const { validateToolSchema } = await import("../src/vendor/wai-voice/schema.ts");

test("Registrierte Schemata: Rust erzeugt dieselben Bytes wie die Oberfläche", () => {
  const datei = new URL(
    "../tests/fixtures/voice-werkzeugschemata.json",
    import.meta.url,
  );
  const faelle = JSON.parse(readFileSync(datei, "utf8"));
  assert.ok(faelle.length > 10);
  for (const { name, roh, soll } of faelle)
    assert.equal(JSON.stringify(validateToolSchema(JSON.parse(roh))), soll, name);
});
