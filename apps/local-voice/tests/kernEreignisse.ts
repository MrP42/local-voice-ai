// Ereignisse eines Übersetzungsauftrags, wie der Kern sie kennzeichnet
// (lva#1256): Auftragsnummer und angeschlossene Startkennungen. `kennung` ist
// die frühere Form (Text und Sprache); sie bleibt, damit Gegenproben auf
// älteren Ständen dieselben Ereignisse sehen.
import type { Page } from "@playwright/test";

const OFFSET = 0xcbf29ce484222325n;
const PRIME = 0x100000001b3n;
const MASK = 0xffffffffffffffffn;

/** Frühere Stromkennung: FNV-1a über getrimmtes Original, Nullzeichen, Sprache. */
export const stromKennung = (original: string, lang: string): string => {
  const bytes = new TextEncoder().encode(`${original.trim()}\u0000${lang}`);
  let hash = OFFSET;
  for (const byte of bytes) {
    hash ^= BigInt(byte);
    hash = (hash * PRIME) & MASK;
  }
  return hash.toString(16).padStart(16, "0");
};

/** Ohne eigene Angabe gehört das Ereignis zum letzten `tts_translate`. */
export const mitKennung = async (
  page: Page,
  name: string,
  payload: unknown,
) => {
  const p = payload as Record<string, unknown>;
  const fortschritt =
    name === "tts-transform-progress" && p.kind === "translation";
  if (!name.startsWith("tts-translate-") && !fortschritt) return payload;
  const letzte = await page.evaluate(() =>
    (
      (window as unknown as { __calls: [string, Record<string, unknown>][] })
        .__calls ?? []
    )
      .filter(([c]) => c === "tts_translate")
      .at(-1),
  );
  if (!letzte) return payload;
  const args = letzte[1] as {
    text: string;
    targetLang: string;
    jobId: string | null;
  };
  return {
    kennung: stromKennung(args.text, args.targetLang),
    ...(args.jobId ? { auftrag: args.jobId, tickets: [args.jobId] } : {}),
    ...p,
  };
};
