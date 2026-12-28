/**
 * Kennung eines Übersetzungsstroms (lva#1256): FNV-1a, 64 Bit, hex, über das
 * getrimmte Original, ein Nullzeichen und die Sprache. Dieselbe Rechnung steht
 * im Kern (`strom_kennung` in managers/tts/mod.rs); der Rust-Test
 * `strom_kennung_wie_in_der_oberflaeche` und scripts/strom-kennung.test.mjs
 * prüfen dieselben Werte.
 */
const OFFSET = 0xcbf29ce484222325n;
const PRIME = 0x100000001b3n;
const MASK = 0xffffffffffffffffn;

export const stromKennung = (original: string, lang: string): string => {
  const bytes = new TextEncoder().encode(`${original.trim()}\u0000${lang}`);
  let hash = OFFSET;
  for (const byte of bytes) {
    hash ^= BigInt(byte);
    hash = (hash * PRIME) & MASK;
  }
  return hash.toString(16).padStart(16, "0");
};
