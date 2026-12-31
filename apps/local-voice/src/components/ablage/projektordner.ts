import { invoke } from "@tauri-apps/api/core";
import type { AblageOrdner, LoeschErgebnis } from "@/bindings";
import type { BaumKnoten } from "./logik";

// Projektordner (Paket A1, Plan 2026-12-31): Der Kern meldet am Wurzelordner, zu welchem Projekt er
// gehört. Bis der Kern das Feld liefert, fehlt es, und die Seite verhält sich wie bisher.
// Mit dem Kern ersetzen die erzeugten Bindings `ProjektBindung` und `projektLoeschenMitOrdner`.

export interface ProjektBindung {
  id: string;
  titel: string;
  archiviert: boolean;
  /** Stand des Projekts; Umbenennen auf altem Stand weist der Kern ab. */
  revision: string;
}

/** Was beim Löschen des Projekts mit seinem Ordner geschieht. */
export type OrdnerVerbleib = "behalten" | "papierkorb";

/** Bindung des Ordners selbst; Unterordner eines Projektordners haben keine eigene. */
export function projektVon(o: AblageOrdner | null): ProjektBindung | null {
  if (!o || o.eltern) return null;
  return (o as { projekt?: ProjektBindung | null }).projekt ?? null;
}

/** Teilt die obersten Ordner in Projekte, archivierte Projekte und eigene Ordner. */
export function wurzelnTeilen(wurzeln: BaumKnoten[]): {
  projekte: BaumKnoten[];
  archivierte: BaumKnoten[];
  meine: BaumKnoten[];
} {
  const projekte: BaumKnoten[] = [];
  const archivierte: BaumKnoten[] = [];
  const meine: BaumKnoten[] = [];
  for (const k of wurzeln) {
    const p = projektVon(k.ordner);
    (!p ? meine : p.archiviert ? archivierte : projekte).push(k);
  }
  return { projekte, archivierte, meine };
}

/** Liegt `id` in diesem Teilbaum? */
export const enthaelt = (k: BaumKnoten, id: string | null): boolean =>
  k.ordner.id === id || k.kinder.some((c) => enthaelt(c, id));

/** Startansicht: der erste eigene Ordner, sonst irgendein Ordner. */
export const ersterOrdner = (ordner: AblageOrdner[]): AblageOrdner | null =>
  ordner.find((o) => !o.eltern && !o.wiederhergestellt && !projektVon(o)) ??
  ordner[0] ??
  null;

/** Ordner eines Projekts mit der Zahl aller Dateien und Unterordner darin. */
export function projektInhalt(
  ordner: AblageOrdner[],
  projektId: string,
): { ordner: AblageOrdner; dateien: number; unterordner: number } | null {
  const wurzel = ordner.find((o) => projektVon(o)?.id === projektId);
  if (!wurzel) return null;
  const gesehen = new Set([wurzel.id]);
  let dateien = wurzel.dateien;
  for (let neu = true; neu;) {
    neu = false;
    for (const o of ordner) {
      if (!o.eltern || gesehen.has(o.id) || !gesehen.has(o.eltern)) continue;
      gesehen.add(o.id);
      dateien += o.dateien;
      neu = true;
    }
  }
  return { ordner: wurzel, dateien, unterordner: gesehen.size - 1 };
}

/** Fehlt die Zuordnung der Projektordner oder stimmt sie nicht, ruhen die betroffenen Ordner. */
export const zuordnungUnklar = (sicht: object): boolean =>
  (sicht as { projektordner_unklar?: boolean }).projektordner_unklar === true;

/** Am Projektordner benennt Umbenennen das Projekt um. */
export const projektOrdnerUmbenennen = (
  id: string,
  name: string,
  revision: string,
) => invoke<null>("ablage_ordner_umbenennen", { id, name, revision });

/**
 * Projekt löschen und sagen, was mit dem Ordner geschieht. `erwartet` ist der Inhalt, den der Dialog
 * gezeigt hat; hat er sich geändert, löscht der Kern nichts.
 */
export const projektLoeschenMitOrdner = (
  id: string,
  ordner: OrdnerVerbleib,
  erwartet: { dateien: number; unterordner: number },
) => invoke<LoeschErgebnis>("projekt_loeschen", { id, ordner, erwartet });
