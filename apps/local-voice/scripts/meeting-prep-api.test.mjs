import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const root = new URL("../src-tauri/src/", import.meta.url);
const source = readFileSync(new URL("commands/meeting_prep.rs", root), "utf8");

// Offline tripwire for the merge regression; Rust compilation remains the type check.
function checkModelApi(text) {
  const call = text.match(/let call = crate::([\w:]+)\(/);
  assert.ok(call, "model call must use an explicit crate path");
  const path = call[1].split("::");
  const name = path.pop();
  const module = readFileSync(new URL(`${path.join("/")}.rs`, root), "utf8");
  assert.ok(new RegExp(`pub async fn ${name}\\s*\\(`).test(module),
    "model entry point must exist in the current API");
}

test("meeting preparation calls an existing model API", () => {
  checkModelApi(source);
});

test("counterprobe: the pre-merge llm_client entry point is rejected", () => {
  const old = source.replace(/let call = crate::[\w:]+\(/,
    "let call = crate::llm_client::send_chat_completion_checked(");
  assert.throws(() => checkModelApi(old), assert.AssertionError);
});
