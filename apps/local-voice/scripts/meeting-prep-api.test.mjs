import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const root = new URL("../src-tauri/src/", import.meta.url);
const source = readFileSync(new URL("commands/meeting_prep.rs", root), "utf8");

// Offline tripwire for the merge regression; Rust compilation remains the type check.
function checkModelApi(text) {
  const body = text.match(/async fn call_model\([\s\S]*?\n}\r?\n/);
  assert.ok(body, "call_model must exist");
  const names = new Set([...body[0].matchAll(/\b(\w*chat\w*)\s*\(/g)].map((m) => m[1]));
  assert.ok(names.size > 0, "call_model must call the model");
  for (const name of names) {
    const use = [...text.matchAll(/^use crate::([\w:]+)::(?:\{([^}]*)\}|(\w+));/gm)]
      .find((m) => (m[2] ?? m[3]).split(",").some((n) => n.trim() === name));
    assert.ok(use, `${name} must be imported by an explicit crate path`);
    const module = readFileSync(new URL(`${use[1].split("::").join("/")}.rs`, root), "utf8");
    assert.ok(new RegExp(`pub async fn ${name}\\s*\\(`).test(module),
      "model entry point must exist in the current API");
  }
}

test("meeting preparation calls an existing model API", () => {
  checkModelApi(source);
});

test("counterprobe: the pre-merge llm_client entry point is rejected", () => {
  const old = source.replaceAll(/\bchat_geprueft\b/g, "send_chat_completion_checked")
    .replace("llm_versand::anwendung::", "llm_client::");
  assert.notEqual(old, source);
  assert.throws(() => checkModelApi(old), /must exist in the current API/);
});
