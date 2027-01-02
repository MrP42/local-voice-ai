import test from "node:test";
import assert from "node:assert/strict";
import {
  modellgruppen,
  vergleicheModellnamen,
  waehlbareModelle,
} from "../../src/lib/llm/modellReihenfolge.ts";
import type { LlmConnection, LlmModelConfig } from "../../src/bindings.ts";

const verbindung = (id: string, kind: string, enabled = true): LlmConnection => ({
  id, kind, label: id, base_url: "", enabled,
});
const modell = (connection_id: string, remote_id: string, label = remote_id, enabled = true): LlmModelConfig => ({
  id: `${connection_id}:${remote_id}`, connection_id, remote_id, label, enabled,
});

test("Baureihen nach dem Alphabet, darin die neueste Version zuerst", () => {
  const namen = [
    "GPT-6-Sol", "GPT-6.2-Sol", "GPT-6.10-Sol", "GPT-6-Astra", "GPT-6.3-Astra", "GPT-6-Luna",
  ];
  assert.deepEqual([...namen].sort(vergleicheModellnamen), [
    "GPT-6.3-Astra", "GPT-6-Astra", "GPT-6-Luna", "GPT-6.10-Sol", "GPT-6.2-Sol", "GPT-6-Sol",
  ]);
  assert.deepEqual(
    ["Claude Sonnet 5.6", "Claude Opus 5.5", "Claude Fable 5.2", "Claude Opus 5.6"].sort(vergleicheModellnamen),
    ["Claude Fable 5.2", "Claude Opus 5.6", "Claude Opus 5.5", "Claude Sonnet 5.6"],
  );
});

test("Andere Namen alphabetisch mit Zahlen als Zahlen", () => {
  assert.deepEqual(["Qwen3 14B", "gemma4", "Qwen3 4B"].sort(vergleicheModellnamen), ["gemma4", "Qwen3 4B", "Qwen3 14B"]);
});

test("Claude, GPT, Cloud, lokal; abgeschaltete Verbindungen und Modelle fehlen", () => {
  const v = [
    verbindung("lokal", "ollama"), verbindung("mistral", "mistral"), verbindung("codex", "codex_cli"),
    verbindung("claude", "claude_cli"), verbindung("aus", "openai", false),
  ];
  const m = [
    modell("lokal", "qwen"), modell("codex", "gpt-6-sol"), modell("lokal", "gemma"), modell("claude", "claude-opus-5-6"),
    modell("mistral", "large"), modell("aus", "x"), modell("codex", "gpt-6-luna", "x", false), modell("codex", "gpt-6.3-astra"),
  ];
  const liste = waehlbareModelle(v, m);
  assert.deepEqual(modellgruppen(liste).map((g) => [g.connection.id, g.models.map((x) => x.remote_id)]), [
    ["claude", ["claude-opus-5-6"]],
    ["codex", ["gpt-6.3-astra", "gpt-6-sol"]],
    ["mistral", ["large"]],
    ["lokal", ["gemma", "qwen"]],
  ]);
});
