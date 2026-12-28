// lva#1256: EINE Warteschlange der
// Übersetzungskorrekturen für die ganze App. Jede Ansicht (auch eine neu
// eingehängte) sieht dieselben offenen Texte; ein älterer Schreibauftrag einer
// ausgehängten Ansicht kann einen neueren deshalb nicht überholen. Beim
// Verstecken oder Schließen des Fensters wird sofort geschrieben, und jeder
// unbestätigte Text steht außerdem im `localStorage` (Neuladen, Absturz).
import { toast } from "sonner";

import { commands } from "@/bindings";
import i18n from "@/i18n";

import {
  korrekturAblage,
  speicherVormerkung,
  unterSicherung,
  type KorrekturSchluessel,
} from "./korrekturAblage";
import { stripPageMarks } from "./spokenScript";

/** So lange wartet ein Übersetzungsstart auf die Bestätigung offener Korrekturen. */
export const KORREKTUR_FRIST_MS = 10000;

type Gespeichert = (schluessel: KorrekturSchluessel, wert: string) => void;

const hoerer = new Set<Gespeichert>();

export const appAblage = korrekturAblage(
  async (k, wert) => {
    const r = await commands.ttsStoreTranslation(k.seite, k.text, k.lang, wert);
    return r.status === "ok" ? { ok: true } : { ok: false, fehler: r.error };
  },
  {
    gespeichert: (k, wert) => {
      for (const h of hoerer) h(k, wert);
    },
    // Eine Meldung, solange die Wiederholungen scheitern.
    fehler: (_k, meldung) =>
      toast.error(meldung, { id: "tts-korrektur-ablage" }),
    vormerkung: speicherVormerkung(() =>
      typeof window === "undefined" ? null : window.localStorage,
    ),
    nichtVorgemerkt: () =>
      toast.error(i18n.t("tts.translationStatus.correctionNotBuffered"), {
        id: "tts-korrektur-vormerkung",
      }),
  },
);

/** Gibt es die Seite eines offenen Textes noch? Seiten eines Buchs im
 *  Papierkorb zählen nicht. Nicht prüfbar heißt: nein. */
async function seiteFehlt(k: KorrekturSchluessel): Promise<boolean> {
  const r = await commands.pagesList();
  return r.status === "error" || !r.data.some((p) => p.id === k.seite);
}

/** Texte aus einer früheren Sitzung schreiben oder als verwaist anbieten. */
export const nimmVormerkungWiederAuf = () =>
  appAblage.wiederaufnehmen(seiteFehlt);

/** Original der Seite, wie sie jetzt gespeichert ist (alter Stand: reiner Text). */
async function originalDer(seite: string): Promise<string> {
  const r = await commands.pageStateLoad(seite);
  if (r.status === "error") throw new Error(r.error);
  try {
    const { text } = JSON.parse(r.data) as { text?: unknown };
    return typeof text === "string" ? text : "";
  } catch {
    return r.data;
  }
}

/**
 * Buch löschen oder Zusammenführen (lva#1256): alle offenen Texte vorher
 * festhalten und danach jedes Ziel prüfen, nicht nur die Seite, die die Aktion
 * nennt (Nebenfassungen, Quellseiten). `neuesOriginal` ist die Seite, deren
 * Original die Aktion ersetzen kann.
 */
export function beiBuchAenderung<T>(
  aktion: () => Promise<T>,
  neuesOriginal: string | null = null,
): Promise<T> {
  return unterSicherung(
    appAblage,
    () => true,
    aktion,
    async (k) =>
      (await seiteFehlt(k)) ||
      (k.seite === neuesOriginal &&
        (await originalDer(k.seite)).trim() !== k.text.trim()),
  );
}

/** Meldet jedes gelungene Schreiben; gibt die Abmeldung zurück. */
export const beiGespeichert = (h: Gespeichert): (() => void) => {
  hoerer.add(h);
  return () => {
    hoerer.delete(h);
  };
};

/**
 * Eine Seite löschen, ohne offene Korrekturen still zu verlieren (lva#1256):
 * Während des Löschens wird nichts geschrieben. Gelingt es, bleiben noch nicht
 * bestätigte Texte erreichbar (`appAblage.verwaiste`), bis sie verworfen sind;
 * scheitert es, geht es weiter wie zuvor.
 */
export async function loescheSeite(seite: string) {
  const passt = (k: KorrekturSchluessel) => k.seite === seite;
  appAblage.anhalten(passt);
  let r;
  try {
    r = await commands.pagesDelete(seite);
  } catch (e) {
    appAblage.fortsetzen(passt);
    throw e;
  }
  if (r.status === "error") appAblage.fortsetzen(passt);
  else appAblage.verwaisen(passt);
  return r;
}

export type Gelesen =
  { ok: true; wert: string | null } | { ok: false; fehler: string };

/** Führt die Seite diese Sprache als übersetzt (`translatedLangs`)? Ein nicht
 *  lesbarer Stand ist ein Fehler, ein alter reiner Text kein Beleg. */
async function kenntSprache(seite: string, lang: string): Promise<boolean> {
  const r = await commands.pageStateLoad(seite);
  if (r.status === "error") throw new Error(r.error);
  try {
    const { translatedLangs } = JSON.parse(r.data) as {
      translatedLangs?: unknown;
    };
    return Array.isArray(translatedLangs) && translatedLangs.includes(lang);
  } catch {
    return false;
  }
}

/**
 * Die eine schlüsselgebundene Lesung einer Übersetzung (lva#1249, lva#1256):
 * zuerst die Warteschlange, dann der Kern, am Ende noch einmal die
 * Warteschlange (während des Wartens kann getippt worden sein). Das Feld
 * und die Fassungen der Bibliothek lesen alle hierüber. „Nicht lesbar“ ist
 * kein „nicht vorhanden“.
 *
 * Liefert der Kern nichts, führt die Seite die Sprache aber als übersetzt,
 * liegt der Text noch in der Fassung v2 (ohne Seite, wie in main): der Kern
 * übernimmt ihn als Korrektur dieser Seite. Ohne diesen Beleg bleibt es beim
 * Angebot „Frühere Korrektur gefunden“.
 */
export async function leseUebersetzung(
  seite: string | null,
  original: string,
  lang: string,
): Promise<Gelesen> {
  const offen = () =>
    seite ? appAblage.offen({ seite, text: original, lang }) : null;
  const vorher = offen();
  if (vorher !== null) return { ok: true, wert: vorher };
  try {
    // Erst mit Seitenmarken, dann ohne: Übersetzungen vor der Marken-Erhaltung
    // liegen unter dem gestrippten Text. Mit der Seite: deren Korrektur geht vor.
    const lies = async (text: string) => {
      const r = await commands.ttsCachedTranslation(seite, text, lang);
      if (r.status === "error") throw new Error(r.error);
      return r.data;
    };
    let hit = await lies(original);
    const stripped = stripPageMarks(original);
    if (hit === null && stripped !== original) hit = await lies(stripped);
    if (hit === null && seite && (await kenntSprache(seite, lang))) {
      const r = await commands.ttsAdoptEarlierTranslation(
        seite,
        stripped === original ? [original] : [original, stripped],
        lang,
      );
      if (r.status === "error") throw new Error(r.error);
      hit = r.data;
    }
    return { ok: true, wert: offen() ?? hit };
  } catch (e) {
    return { ok: false, fehler: e instanceof Error ? e.message : String(e) };
  }
}

if (typeof window !== "undefined") {
  const sofort = () => appAblage.jetzt();
  window.addEventListener("pagehide", sofort);
  window.addEventListener("beforeunload", sofort);
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "hidden") sofort();
  });
}
