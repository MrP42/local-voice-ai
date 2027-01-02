import { ausstandSichern } from "@/lib/ausstand";

/** Der Kern legt Übersetzungen unter dem gekürzten Text ab: gleicher Leerraum-Begriff
 *  wie `str::trim` in Rust, sonst schreiben zwei Aufträge dieselbe Datei. */
const wieImKern = (text: string) =>
  text.replace(/^\p{White_Space}+|\p{White_Space}+$/gu, "");

/** Schlüssel einer noch nicht abgelegten Korrektur (lib/ausstand.ts). */
export const uebersetzungAusstand = (text: string, lang: string) =>
  `uebersetzung:${wieImKern(text)}\u0000${lang}`;

/** Vor jedem Übersetzen: Der Kern antwortet aus seinem Speicher, eine noch nicht
 *  abgelegte Korrektur ginge sonst im alten Treffer unter. `false`: abbrechen. */
export const korrekturAblegen = (text: string, lang: string) =>
  ausstandSichern(uebersetzungAusstand(text, lang));
