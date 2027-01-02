import { useSyncExternalStore } from "react";
import {
  commands,
  type AltprotokollDatei,
  type AltprotokollGrund,
  type AltprotokollStand,
} from "@/bindings";

/** Protokolle, über die jemand entscheiden muss: alte, die Diktate im Klartext
 *  enthalten können (lva#1412), und eigene, die die App nicht von selbst
 *  löscht (lva#1356). Alle
 *  Ansichten teilen sich einen Stand: Jede Entscheidung gilt nur für die Liste,
 *  die der Kern zuletzt ausgegeben hat. */

interface Zustand {
  /** `null`: noch nicht gelesen. */
  stand: AltprotokollStand | null;
  /** Der Kern konnte gar nicht nachsehen. */
  fehler: boolean;
  /** Ausdrücklich geöffnet, über den Hinweis oder die Einstellungen. */
  verwalten: boolean;
}

let zustand: Zustand = { stand: null, fehler: false, verwalten: false };
const hoerer = new Set<() => void>();
const setzen = (neu: Partial<Zustand>) => {
  zustand = { ...zustand, ...neu };
  hoerer.forEach((h) => h());
};

export const useAltprotokolle = (): Zustand =>
  useSyncExternalStore(
    (h) => {
      hoerer.add(h);
      return () => hoerer.delete(h);
    },
    () => zustand,
  );

export const altprotokolleVerwalten = (offen: boolean) =>
  setzen({ verwalten: offen });

let laeuft: Promise<void> | null = null;

/** Nachsehen lassen. Gleichzeitige Aufrufe teilen sich einen Lauf. */
export function altprotokolleLesen(): Promise<void> {
  laeuft ??= commands
    .altprotokolleStand()
    .then(
      (r) => {
        if (r?.status === "error") setzen({ fehler: true });
        // Attrappen ohne diesen Befehl antworten leer.
        else if (Array.isArray(r?.data?.dateien))
          setzen({ stand: r.data, fehler: false });
      },
      () => setzen({ fehler: true }),
    )
    .finally(() => {
      laeuft = null;
    });
  return laeuft;
}

/** Der Kern hat den Platz dieses Laufs vergeben. Ein Blick, der schon läuft,
 *  kann davor begonnen haben und zählt deshalb nicht. */
export const altprotokolleNeuLesen = async () => {
  await laeuft;
  await altprotokolleLesen();
};

type Antwort<T> =
  { status: "ok"; data: T } | { status: "error"; error: AltprotokollGrund };

/** Führt einen Befehl aus; eine Ausnahme zählt als Fehler beim Festhalten. */
export const ausfuehren = async <T>(
  befehl: Promise<Antwort<T>>,
): Promise<Antwort<T>> => {
  try {
    return await befehl;
  } catch {
    return { status: "error", error: "nachweis" };
  }
};

export const unentschieden = (stand: AltprotokollStand | null) =>
  (stand?.dateien ?? []).filter(
    (d: AltprotokollDatei) => d.draengt && d.entscheidung !== "behalten",
  );

/** Nur Protokolle früherer Starts? Darin steht kein diktierter Text, also
 *  warnt die App auch nicht davor. */
export const nurLaeufe = (dateien: AltprotokollDatei[]) =>
  dateien.length > 0 && dateien.every((d) => d.lauf);
