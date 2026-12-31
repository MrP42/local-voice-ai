import type { LlmConnection, LlmModelConfig } from "@/bindings";
import { modelLabel } from "../modelNames.ts";

export interface Waehlbar {
  model: LlmModelConfig;
  connection: LlmConnection;
}

export interface Modellgruppe {
  connection: LlmConnection;
  models: LlmModelConfig[];
}

/** Abos zuerst, dann Cloud-Schlüssel, zuletzt die Modelle auf dem eigenen Rechner. */
const RANG: Record<string, number> = {
  claude_cli: 0,
  codex_cli: 1,
  ollama: 3,
  local: 4,
};
const rang = (c: LlmConnection): number => RANG[c.kind] ?? 2;

const vergleiche = (a: string, b: string): number =>
  a.localeCompare(b, "de", { numeric: true, sensitivity: "base" });

/** „Claude Opus 5.6“ und „GPT-6.3-Astra“ in Baureihe und Version zerlegen. */
function baureihe(name: string): { reihe: string; version: number[] } | null {
  const m =
    /^Claude (?<reihe>[a-z]+) (?<version>\d+(?:\.\d+)*)$/i.exec(name) ??
    /^GPT-(?<version>\d+(?:\.\d+)*)(?:-(?<reihe>.+))?$/i.exec(name);
  if (!m?.groups) return null;
  return {
    reihe: m.groups.reihe ?? "",
    version: m.groups.version.split(".").map(Number),
  };
}

/** Namen nach dem Alphabet; innerhalb einer Baureihe von Claude oder GPT die neueste Version zuerst. */
export function vergleicheModellnamen(a: string, b: string): number {
  const x = baureihe(a);
  const y = baureihe(b);
  if (!x || !y) return vergleiche(a, b);
  const reihe = vergleiche(x.reihe, y.reihe);
  if (reihe !== 0) return reihe;
  for (let i = 0; i < Math.max(x.version.length, y.version.length); i++) {
    const d = (y.version[i] ?? 0) - (x.version[i] ?? 0);
    if (d !== 0) return d;
  }
  return 0;
}

/** Freigegebene Modelle eingeschalteter Verbindungen: nach Anbieter geordnet, darin nach Namen. */
export function waehlbareModelle(
  connections: LlmConnection[],
  models: LlmModelConfig[],
): Waehlbar[] {
  const an = new Map(
    connections
      .filter((c) => c.enabled !== false)
      .map((c, position) => [c.id, { c, position }]),
  );
  return models
    .flatMap((model) => {
      const v = an.get(model.connection_id);
      return v && model.enabled !== false
        ? [
            {
              model,
              connection: v.c,
              position: v.position,
              name: modelLabel(model.remote_id, model.label),
            },
          ]
        : [];
    })
    .sort(
      (a, b) =>
        rang(a.connection) - rang(b.connection) ||
        a.position - b.position ||
        vergleicheModellnamen(a.name, b.name),
    )
    .map(({ model, connection }) => ({ model, connection }));
}

/** Dieselbe Reihenfolge, je Verbindung eine Gruppe. */
export function modellgruppen(sortiert: Waehlbar[]): Modellgruppe[] {
  const gruppen: Modellgruppe[] = [];
  for (const { model, connection } of sortiert) {
    const letzte = gruppen[gruppen.length - 1];
    if (letzte?.connection.id === connection.id) letzte.models.push(model);
    else gruppen.push({ connection, models: [model] });
  }
  return gruppen;
}
