import { commands, type Altbestand } from "@/bindings";

/** Alte Protokolle; ein Fehler zählt als „nicht ganz lesbar“, nicht als „nichts da“ (lva#1356). */
export const altbestandLesen = (): Promise<Altbestand> =>
  commands.protokollAltbestand().then(
    (r) => {
      if (r.status === "error") return { dateien: [], vollstaendig: false };
      // Attrappen ohne diesen Befehl antworten leer.
      return Array.isArray(r.data?.dateien)
        ? r.data
        : { dateien: [], vollstaendig: true };
    },
    () => ({ dateien: [], vollstaendig: false }),
  );
