/**
 * Gespräch im Projekt (lva#365 P4c-2): Hinweise aus dem Projektweg und die Bindung des Gesprächs.
 *
 * Die Hinweise tragen nur Codes, Zähler und Anteile des Budgets, nie Inhalte. Die Bindung (`id`) stammt
 * aus dem gespeicherten Gespräch (`scope.project_id`), nicht aus einer Eingabe der Oberfläche; der
 * Kern in Rust liest sie ohnehin selbst aus dem Speicher.
 */

/** Anteile des Budgets beim Stopp „zu viel Kontext“ (Token). */
export interface ProjektBudget {
  fenster: number;
  benoetigt: number;
  system: number;
  kontext: number;
  historie: number;
  auszuege: number;
  zwischen: number;
  frage: number;
  puffer: number;
  ausgabe: number;
}

export interface ProjektHinweis {
  /** Ursprung eines Turnfehlers; keine Gesprächsinhalte. */
  turnId?: string;
  conversationId?: string | null;
  /** Nur bei erreichtem Abo-Limit: Art der Verbindung, an die die Anfrage laut Kern ging (`claude_cli`, …). */
  versandziel?: Promise<string | null>;
  /** `projekt.budget`, `projekt.stand_veraltet`, `projekt.zurueckgesetzt`, … */
  code: string;
  /** Der Verlauf wurde verworfen: nur die neue Frage ging an das Modell. */
  zurueckgesetzt?: boolean;
  /** Anzahl ersetzter oder verworfener Antworten und Blöcke. */
  entzogen?: number;
  budget?: ProjektBudget | null;
}

/** Wiederholt ausschließlich die Nutzerzeile des fehlgeschlagenen Turns im selben Gespräch. */
export function wiederholungsFrage<
  T extends { role: string; turnId?: string; text: string },
>(
  h: ProjektHinweis,
  conversationId: string | null,
  lines: readonly T[],
): T | null {
  if (!h.turnId || (h.conversationId != null && h.conversationId !== conversationId))
    return null;
  return lines.find((l) => l.role === "user" && l.turnId === h.turnId) ?? null;
}

/** Das Projekt des offenen Gesprächs und der Stand der Auswahl, den die Person gesehen hat. */
export interface ProjektBindung {
  id: string;
  /** `stand` der Übersicht; weicht er beim Senden ab, antwortet das Tor mit `projekt.stand_veraltet`. */
  stand: string | null;
}

/** Codes, die nur informieren (die Antwort kam trotzdem); alle anderen stoppen den Versand. */
export const INFO_CODES: readonly string[] = [
  "projekt.zurueckgesetzt",
  "projekt.entzogen",
];

export const istInfo = (h: ProjektHinweis): boolean =>
  INFO_CODES.includes(h.code);

const CODE = /^(projekt\.[a-z0-9_]+):/;

/** Der Code einer abgelehnten Anfrage (`<code>: <Text>`), sonst `null`. */
export function codeAusFehler(e: unknown): string | null {
  const text = e instanceof Error ? e.message : String(e ?? "");
  return CODE.exec(text.trim())?.[1] ?? null;
}

/** Hinweis aus der Ablehnung einer Anfrage; ohne Projektcode `null`. */
export function hinweisAusFehler(e: unknown): ProjektHinweis | null {
  const code = codeAusFehler(e);
  if (code) return { code };
  const text = e instanceof Error ? e.message : String(e ?? "");
  if (text === "voiceCall.fehler.abgebrochen") return null;
  const name = /^voiceCall\.fehler\.(cli_missing|cli_login|cli_limit|zeitueberschreitung|tor_verworfen|schutz_gesperrt|schutz_herkunft|schutz_lesefehler|schutz_zeit|schutz_altbestand|schutz_app_bezug|schutz_anweisung|nur_lokal|einstufung|anbieter_fehlt|netz|unbekannt|http_status=[1-5][0-9]{2})$/.exec(text)?.[1];
  return { code: `voiceCall.fehler.${name ?? "unbekannt"}` };
}

/** Aktion der Hinweisleiste; es werden ausschließlich Codes ausgewertet. */
export function fehlerAktion(code: string): "anmelden" | "einrichten" | "erneut" | "modell" | "neu" {
  if (code === "voiceCall.fehler.cli_login") return "anmelden";
  if (code === "voiceCall.fehler.cli_missing") return "einrichten";
  // Diese Gespräche bleiben gesperrt, ein neues nicht (lva#1414).
  if (["schutz_altbestand", "schutz_app_bezug"].some((c) => code === `voiceCall.fehler.${c}`)) return "neu";
  return ["nur_lokal", "anbieter_fehlt", "schutz_gesperrt", "schutz_herkunft", "schutz_anweisung", "einstufung"].some(
    (c) => code === `voiceCall.fehler.${c}`,
  ) ? "modell" : "erneut";
}

/** Hinweis aus dem Ereignis `projekt` des Kerns. */
export function hinweisAusEreignis(e: {
  code?: string;
  zurueckgesetzt?: boolean;
  entzogen?: number;
  budget?: ProjektBudget | null;
}): ProjektHinweis | null {
  if (e.code?.startsWith("voiceCall.fehler.")) return hinweisAusFehler(e.code);
  if (!e.code || !e.code.startsWith("projekt.")) return null;
  return {
    code: e.code,
    zurueckgesetzt: e.zurueckgesetzt === true,
    entzogen: typeof e.entzogen === "number" ? e.entzogen : 0,
    budget: e.budget ?? null,
  };
}

/**
 * Führt zwei Hinweise zum selben Vorgang zusammen: Das Ereignis (mit Budgetanteilen) und die
 * Ablehnung (nur Code) treffen in beliebiger Reihenfolge ein; der reichere gewinnt.
 */
export function zusammen(
  alt: ProjektHinweis | null,
  neu: ProjektHinweis,
): ProjektHinweis {
  if (alt && alt.code === neu.code)
    return {
      ...alt,
      ...neu,
      budget: neu.budget ?? alt.budget ?? null,
      // Das Abo gehört zur zuletzt gescheiterten Anfrage; das alte gilt nur im selben Turn weiter.
      versandziel:
        neu.versandziel ??
        (alt.turnId === neu.turnId ? alt.versandziel : undefined),
    };
  // Ein Folgefehler desselben Turns darf den ersten konkreten Grund nicht verdecken.
  if (
    alt && alt.turnId === neu.turnId && alt.conversationId === neu.conversationId &&
    !istInfo(alt) && !istInfo(neu) && alt.code !== "voiceCall.fehler.unbekannt"
  )
    return alt;
  return neu;
}
