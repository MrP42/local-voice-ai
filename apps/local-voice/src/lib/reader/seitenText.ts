import type { SeitenText } from "@/bindings";

/**
 * Text einer Vorlesen-Seite samt ihrer Kennung (lva#1242). Der Kern prüft damit vor jedem
 * Versand an ein Ziel außerhalb dieses Rechners die aktuelle Klasse genau dieser Seite. Ohne
 * Kennung (keine Seite offen) sperrt er solche Ziele.
 */
export const seitenText = (
  text: string,
  seiteId: string | null | undefined,
): SeitenText => ({ text, herkunft: { art: "seite", id: seiteId ?? "" } });

/** Text, der nicht von einer Vorlesen-Seite stammt (Besprechung, Bibliothek, Hilfetexte). */
export const freierText = (text: string): SeitenText => ({
  text,
  herkunft: { art: "frei" },
});
