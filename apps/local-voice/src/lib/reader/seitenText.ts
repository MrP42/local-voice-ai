import { commands, type EigenerZweck, type SeitenText } from "@/bindings";

/**
 * Herkunft von Text beim Versand (lva#1242, Codex zum Entwurf Runde 4).
 *
 * Rust entscheidet, nicht die Oberfläche: Seitentext reist mit dem Beleg, den Rust beim Laden und
 * Speichern der Seite ausstellt (`seite_beleg`). Rust prüft, dass der Text aus dem belegten Stand
 * stammt. Ohne passenden Beleg geht er nur an Ziele auf diesem Rechner. Eine falsche Angabe kann
 * deshalb nur sperren, nie freigeben.
 */

const belege = new Map<string, string>();

/** Holt den Beleg für den gespeicherten Stand der Seite (nach Laden oder Speichern). */
export async function belegHolen(seite: string): Promise<string | null> {
  const r = await commands.seiteBeleg(seite).catch(() => null);
  if (!r || r.status !== "ok" || typeof r.data !== "string") return null;
  belege.set(seite, r.data);
  return r.data;
}

/** Der zuletzt geholte Beleg der Seite; `null`, solange keiner vorliegt. */
export const belegFuer = (seite: string | null | undefined): string | null =>
  seite ? (belege.get(seite) ?? null) : null;

/**
 * Text einer Vorlesen-Seite mit ihrem Beleg. Ohne Beleg ist er unbelegt und geht nur an Ziele
 * auf diesem Rechner.
 */
export const seitenText = (
  text: string,
  beleg: string | null | undefined,
): SeitenText => ({
  text,
  herkunft: beleg ? { art: "beleg", beleg } : { art: "unbelegt" },
});

/** Text der offenen Seite: der Beleg kommt aus dem letzten Laden oder Speichern dieser Seite. */
export const textDerSeite = (
  text: string,
  seite: string | null | undefined,
): SeitenText => seitenText(text, belegFuer(seite));

/**
 * Eigener Text außerhalb der Vorlesen-Seiten (Besprechung, Gesprächszeile, Hilfe, Hörprobe,
 * Gesprächsantwort). Seitenansichten verwenden ihn nicht (Vertragstest).
 */
export const eigenerText = (text: string, zweck: EigenerZweck): SeitenText => ({
  text,
  herkunft: { art: "eigen", zweck },
});

/** Text ohne belegte Herkunft: nur Ziele auf diesem Rechner. */
export const unbelegterText = (text: string): SeitenText => ({
  text,
  herkunft: { art: "unbelegt" },
});
