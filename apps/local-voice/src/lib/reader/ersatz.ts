// lva#1256: Ersetzen eines Hörbuchs verwirft dessen Transkript-Seite. Vorher
// wird der Vorgang dauerhaft vermerkt; weiter geschrieben wird nur, wenn die
// alte Zuordnung von Buch und Seite nachweislich unverändert ist, auch nach
// Abbruch oder Neustart.
import { commands, type LibraryBook } from "@/bindings";

export type ErsatzVermerk = {
  seite: string;
  buch: string;
  titel: string;
  /** Zuordnung vor dem Ersetzen. */
  zeuge: string;
};

const PRAEFIX = "lv.ersatz.";

/** Transkript-Seite, die ein Ersetzen verwirft (wie `cleanupReplaced`). */
export function verworfeneSeite(buch: LibraryBook): string | null {
  const transkript =
    buch.text?.origin === "transcript"
      ? buch.text.page_id
      : buch.audio?.transcript_page_id;
  return transkript &&
    (buch.text?.origin === "transcript" || buch.text?.page_id !== transkript)
    ? transkript
    : null;
}

export const zeuge = (buch: LibraryBook): string =>
  JSON.stringify([
    verworfeneSeite(buch),
    buch.text?.page_id ?? null,
    buch.text?.origin ?? null,
    buch.audio?.file ?? null,
    (buch.audio?.tracks ?? []).map((t) => t.file),
  ]);

/** `false`: nicht abgelegt; dann darf nicht ersetzt werden. */
export function schreibeVermerk(v: ErsatzVermerk): boolean {
  try {
    window.localStorage.setItem(PRAEFIX + v.seite, JSON.stringify(v));
    return true;
  } catch {
    return false;
  }
}

export function loescheVermerk(seite: string): void {
  try {
    window.localStorage.removeItem(PRAEFIX + seite);
  } catch {
    // Speicher nicht erreichbar: dann steht dort auch nichts.
  }
}

export function leseVermerke(): ErsatzVermerk[] {
  const gefunden: ErsatzVermerk[] = [];
  try {
    const s = window.localStorage;
    for (let i = 0; i < s.length; i += 1) {
      const name = s.key(i);
      if (!name?.startsWith(PRAEFIX)) continue;
      try {
        const v = JSON.parse(s.getItem(name) ?? "") as ErsatzVermerk;
        if (
          typeof v.seite === "string" &&
          typeof v.buch === "string" &&
          typeof v.titel === "string" &&
          typeof v.zeuge === "string"
        )
          gefunden.push(v);
      } catch {
        // Unlesbarer Eintrag: bleibt liegen.
      }
    }
  } catch {
    return gefunden;
  }
  return gefunden;
}

/** Ist die alte Zuordnung nachweislich unverändert? Nicht prüfbar: nein. */
export async function unveraendert(v: ErsatzVermerk): Promise<boolean> {
  try {
    const r = await commands.libraryList();
    if (r.status !== "ok") return false;
    const buch = r.data?.find((b) => b.id === v.buch);
    return !!buch && zeuge(buch) === v.zeuge;
  } catch {
    return false;
  }
}
