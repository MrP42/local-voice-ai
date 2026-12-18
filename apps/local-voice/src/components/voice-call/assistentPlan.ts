import { bedienung, type Bedienung } from "./bedienung.ts";
import type { EinstufungDto, MessungDto, StufeDto, WegDto } from "@/bindings";

// ADR-0028 A2: was der Sprachanruf aus der lokalen Einstufung macht. Reine Logik ohne Tauri-Aufrufe
// (Test: scripts/assistent-plan.test.mjs); die Aufrufe selbst stehen in `assistent.ts`.
//
// Das Tor vor dem Modell steht in Rust (`assistent::tor`): Rust stuft selbst ein und verweigert das
// Modell bei leerem oder zu langem Text. S0 bleibt Routinginformation und verhindert keinen Aufruf.
// Die Oberfläche führt nur echte Bedienbefehle lokal aus; Antworten kommen vom Modell.

export type Sprache = "de" | "en";

/** Sprache der Vorlagen aus dem Sprachcode der App (alles außer Englisch: Deutsch). */
export function sprachwahl(code: string | null | undefined): Sprache {
  return /^en([-_]|$)/i.test(code ?? "") ? "en" : "de";
}

export type VorlageName = "wiederhole" | "nichts-zu-wiederholen";

const VORLAGEN: Record<VorlageName, Record<Sprache, string>> = {
  wiederhole: {
    de: "Ich wiederhole.",
    en: "I'll repeat that.",
  },
  "nichts-zu-wiederholen": {
    de: "Ich habe noch nichts gesagt, das ich wiederholen kann.",
    en: "I haven't said anything yet that I could repeat.",
  },
};

/** Feste Vorlage; sie kommt nie vom Modell und gehört nie in den Verlauf. */
export function vorlage(name: VorlageName, sprache: Sprache): string {
  return VORLAGEN[name][sprache];
}

/** Ergebnis der optionalen Einstufung für Ansagen und lokale Bedienung. */
export type EinstufungErgebnis =
  { art: "ok"; einstufung: EinstufungDto | null } | { art: "fehler" };

export type AssistentPlan =
  /** Kein Eingriff: Modell (Ansagen und Vorlagen aus, S1 ohne Ansage, Fortsetzung). Das Tor in Rust gilt trotzdem. */
  | { kind: "weiter" }
  /** S0 lauter/leiser/schneller/langsamer: lokal ausführen, wahre Meldung, KEIN Modellaufruf. */
  | { kind: "bedienung"; art: Bedienung }
  /** S0 „wiederholen“: nur die letzte vom Tor freigegebene Ausgabe, nicht ins Modell, nicht in den Verlauf. */
  | { kind: "wiederholen" }
  /** S1–S3: Ansage sofort, danach das Modell. */
  | { kind: "ansage"; text: string; stufe: StufeDto; absicht: string };

/** Lokale Bedienbefehle, die keine Modellantwort erzeugen. */
export type VorlagePlan = Extract<
  AssistentPlan,
  { kind: "wiederholen" | "bedienung" }
>;

export function istVorlage(plan: AssistentPlan): plan is VorlagePlan {
  return plan.kind === "wiederholen" || plan.kind === "bedienung";
}

export function planAssistent(
  r: EinstufungErgebnis,
  _sprache: Sprache,
): AssistentPlan {
  // Eine optionale UI-Einstufung darf eine Nachricht nicht durch eine Floskel ersetzen.
  if (r.art === "fehler") return { kind: "weiter" };
  const e = r.einstufung;
  if (!e) return { kind: "weiter" };
  if (e.stufe === "S0") {
    if (e.absicht === "wiederholen") return { kind: "wiederholen" };
    const art = bedienung(e.absicht);
    if (art) return { kind: "bedienung", art };
    return { kind: "weiter" };
  }
  if (!e.ansage) return { kind: "weiter" };
  return { kind: "ansage", text: e.ansage, stufe: e.stufe, absicht: e.absicht };
}

/** Stufe der Einstufung, falls es eine gibt (für die Messung). */
export function stufeVon(r: EinstufungErgebnis): StufeDto | null {
  return r.art === "ok" && r.einstufung ? r.einstufung.stufe : null;
}

/** Zeitmarken eines Schritts auf einer Uhr (ms, `performance.now()`-Basis). */
export interface Marken {
  start: number;
  ansage?: number;
  inhalt?: number;
  fertig?: number;
}

/** Merkmale der Messung, die die Engine kennt: Modell schon warm, Weg der Antwort. */
export interface MessArt {
  warm: boolean;
  weg: WegDto;
}

function relativ(start: number, t: number | undefined): number | null {
  if (t === undefined) return null;
  return Math.max(0, Math.round(t - start));
}

/** Messpunkte nach ADR-0028 E9 (nur Zeiten und Merkmale, keine Inhalte). */
export function baueMessung(
  beitragId: string,
  m: Marken,
  stufe: StufeDto,
  art: MessArt,
): MessungDto {
  return {
    beitrag_id: beitragId,
    erste_ansage_ms: relativ(m.start, m.ansage),
    erster_inhalt_ms: relativ(m.start, m.inhalt),
    fertig_ms: relativ(m.start, m.fertig),
    warm: art.warm,
    weg: art.weg,
    stufe,
  };
}
