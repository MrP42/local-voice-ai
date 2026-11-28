/**
 * Buchmodus von „Text aufbereiten“ (lva#976): reine Logik der Oberfläche für den
 * kapitelweisen KI-Job im Kern (`text_aufbereiten/buch_job.rs`).
 */
import type { BuchJobStatus } from "@/bindings";

export interface BuchSchritte {
  starten: boolean;
  pausieren: boolean;
  fortsetzen: boolean;
  stoppen: boolean;
  pruefen: boolean;
}

/**
 * Welche Knöpfe der Job in seiner Phase anbietet. Ein gestoppter Lauf lässt sich
 * fortsetzen (der Kern hält die fertigen Abschnitte); neu starten geht nur ohne
 * Lauf oder nach einem Fehler, sonst meldet der Kern `job_exists`.
 */
export function buchSchritte(status: BuchJobStatus | null): BuchSchritte {
  const phase = status?.phase ?? null;
  return {
    starten: phase === null || phase === "fehler",
    pausieren: phase === "laeuft",
    fortsetzen: phase === "pausiert" || phase === "gestoppt",
    stoppen: phase === "laeuft" || phase === "pausiert",
    pruefen: phase !== null && phase !== "laeuft",
  };
}

/** Restzeit gerundet: unter einer Minute Sekunden, unter zwei Stunden Minuten. */
export function buchRestzeit(
  sekunden: number | null,
): { einheit: "sekunden" | "minuten" | "stunden"; wert: number } | null {
  if (sekunden === null || !Number.isFinite(sekunden) || sekunden < 0) return null;
  if (sekunden < 60) return { einheit: "sekunden", wert: Math.max(1, Math.round(sekunden)) };
  if (sekunden < 7200) return { einheit: "minuten", wert: Math.round(sekunden / 60) };
  return { einheit: "stunden", wert: Math.round(sekunden / 3600) };
}

const BEKANNT = [
  "text_too_large",
  "ziel_gewechselt",
  "ki_opt_in_required",
  "job_running",
  "job_exists",
  "job_not_found",
  "basis_geaendert",
  "unsupported_document",
  "storage",
] as const;

/** Fehlercode des Kerns auf einen Übersetzungsschlüssel; Unbekanntes wird „general“. */
export function buchFehler(code: string): string {
  return (BEKANNT as readonly string[]).includes(code) ? code : "general";
}
