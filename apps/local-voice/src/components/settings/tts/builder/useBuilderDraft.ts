import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { commands, type BuilderDraft } from "@/bindings";
import {
  ausstandSichern,
  ausstandSichernAb,
  ausstandVerwerfen,
  ausstandWert,
  hatAusstand,
  vormerken,
} from "@/lib/ausstand";

/** Wie lange nach der letzten Eingabe gewartet wird, bevor der Entwurf auf
 *  die Platte geht. Kurz genug, dass ein Absturz hoechstens einen Satz
 *  kostet, lang genug, dass Tippen keine Schreiblast erzeugt. */
const SAVE_DEBOUNCE_MS = 600;

type Aenderungen = Partial<BuilderDraft>;
const ANFANG = "stimmen-baukasten:";
const schluessel = (id: string) => ANFANG + id;

/** Entwürfe, an denen der Kern gerade arbeitet: er schreibt am Ende seinen
 *  eigenen Stand, Eingaben warten deshalb bis danach. */
const inArbeit = new Set<string>();

/** Entwürfe, aus denen der Kern gerade eine Stimme macht; danach sind sie weg.
 *  Eingaben kaemen nirgends mehr an und sind solange gesperrt. */
const uebernahmen = new Set<string>();
export const wirdUebernommen = (id: string): boolean => uebernahmen.has(id);

/** Der Stand des Kerns mit dem, was hier noch nicht gespeichert ist. */
const mitOffenem = (d: BuilderDraft): BuilderDraft => ({
  ...d,
  ...ausstandWert<Aenderungen>(schluessel(d.id)),
});

/** Zählt bestätigte Speicherungen: Eine Liste, die vorher angefragt wurde, kann
 *  den alten Stand tragen, obwohl hier nichts mehr aussteht. */
let speicherungen = 0;
type ListeAendern = (liste: BuilderDraft[]) => BuilderDraft[];
const nachSpeichern = new Set<(sofort: ListeAendern) => void>();

/** `sofort` berichtigt gezeigte Listen schon, bevor sie neu gelesen sind: Ein
 *  Klick auf einen alten Eintrag nähme sonst veraltete Angaben auf. */
const kernGeaendert = (sofort: ListeAendern = (l) => l): void => {
  speicherungen += 1;
  nachSpeichern.forEach((h) => h(sofort));
};

/** Der Kern hat den Entwurf gelöscht, auch als Folge einer Übernahme. */
const entfernt = (id: string): void =>
  kernGeaendert((l) => l.filter((d) => d.id !== id));

/** Die Entwürfe des Kerns, nie älter als die letzte Speicherung; sonst `null`. */
async function entwuerfeLesen(): Promise<BuilderDraft[] | null> {
  for (let versuch = 0; versuch < 5; versuch += 1) {
    const vorher = speicherungen;
    const alle = await commands.ttsBuilderListDrafts();
    if (vorher === speicherungen) return alle;
  }
  return null;
}

/** Schreibt nur die Änderungen auf den aktuellen Stand, nie alte Kandidaten. */
async function speichern(id: string, changes: Aenderungen): Promise<boolean> {
  const stand = (await commands.ttsBuilderListDrafts()).find(
    (d) => d.id === id,
  );
  if (!stand) return false;
  const neu = { ...stand, ...changes };
  const res = await commands.ttsBuilderUpdateDraft(neu);
  if (res.status !== "ok") return false;
  kernGeaendert((l) => l.map((d) => (d.id === id ? neu : d)));
  return true;
}

const offeneEntwuerfeSichern = (): Promise<void> =>
  inArbeit.size ? Promise.resolve() : ausstandSichernAb(ANFANG);

export interface BuilderProgress {
  done: number;
  total: number;
}

/**
 * Der Entwurf lebt im Backend, nicht hier: dieser Hook ist nur die Anzeige
 * davon plus das entprellte Zurueckschreiben. Ein Absturz kostet damit
 * hoechstens die letzte halbe Sekunde Tippen — nie die gewuerfelten
 * Kandidaten, die nicht reproduzierbar waeren. Schliessen und Beenden kosten
 * nichts: Offenes steht in `lib/ausstand.ts` (lva#1449).
 */
export function useBuilderDraft() {
  const [draft, setDraftState] = useState<BuilderDraft | null>(null);
  const [drafts, setDrafts] = useState<BuilderDraft[]>([]);
  const [progress, setProgress] = useState<BuilderProgress | null>(null);
  const [error, setError] = useState<string | null>(null);
  const aktuell = useRef<BuilderDraft | null>(null);

  /** Zeigt einen Entwurf des Kerns, noch nicht Gespeichertes obenauf. */
  const setDraft = useCallback((d: BuilderDraft | null) => {
    aktuell.current = d && mitOffenem(d);
    setDraftState(aktuell.current);
  }, []);

  const listeLesen = useCallback(async () => {
    const alle = await entwuerfeLesen();
    if (alle) setDrafts(alle);
    return alle;
  }, []);

  const reloadDrafts = useCallback(() => {
    // Erst das Offene schreiben, sonst zeigt die Liste einen alten Stand.
    void offeneEntwuerfeSichern()
      .then(listeLesen)
      .catch(() => undefined);
  }, [listeLesen]);

  useEffect(() => {
    reloadDrafts();
    // Eine Speicherung kann nach dem Oeffnen enden, etwa nach dem Erzeugen.
    const h = (sofort: ListeAendern) => {
      setDrafts(sofort);
      void listeLesen().catch(() => undefined);
    };
    nachSpeichern.add(h);
    return () => void nachSpeichern.delete(h);
  }, [reloadDrafts, listeLesen]);

  // Der Fortschritt kommt als Ereignis, weil das Erzeugen Minuten dauert und
  // die Kandidaten einzeln erscheinen sollen.
  useEffect(() => {
    const un = listen<{ done: number; total: number }>(
      "tts-builder-progress",
      (event) => {
        setProgress({ done: event.payload.done, total: event.payload.total });
        void listeLesen()
          .then((all) => {
            const neu = all?.find((d) => d.id === aktuell.current?.id);
            if (neu) setDraft(neu);
          })
          .catch(() => undefined);
      },
    );
    return () => {
      void un.then((f) => f());
    };
  }, [listeLesen, setDraft]);

  // Beim Schliessen sofort schreiben, statt die Wartezeit abzuwarten.
  useEffect(
    () => () => {
      const id = aktuell.current?.id;
      if (id && !inArbeit.has(id)) void ausstandSichern(schluessel(id));
    },
    [],
  );

  /** Aendert den Entwurf sofort in der Anzeige und entprellt das Schreiben. */
  const patch = useCallback((changes: Partial<BuilderDraft>) => {
    const current = aktuell.current;
    if (!current) return;
    const { id } = current;
    aktuell.current = { ...current, ...changes };
    setDraftState(aktuell.current);
    vormerken<Aenderungen>({
      schluessel: schluessel(id),
      wert: { ...ausstandWert<Aenderungen>(schluessel(id)), ...changes },
      schreiben: (wert) => speichern(id, wert),
      warten: inArbeit.has(id) ? null : SAVE_DEBOUNCE_MS,
      grund: "tts.builder.quitBlocked",
    });
  }, []);

  /**
   * Laesst den Kern am Entwurf arbeiten: vorher das Offene speichern, damit er
   * den aktuellen Stand nimmt, danach das waehrenddessen Eingegebene. `null`:
   * das Speichern davor ist gescheitert, der Kern wurde nicht gefragt.
   */
  const imKern = useCallback(
    async <T>(id: string, auftrag: () => Promise<T>): Promise<T | null> => {
      if (!(await ausstandSichern(schluessel(id)))) return null;
      inArbeit.add(id);
      try {
        return await auftrag();
      } finally {
        inArbeit.delete(id);
        if (hatAusstand(schluessel(id))) void ausstandSichern(schluessel(id));
      }
    },
    [],
  );

  /** Wie `imKern`, und die Felder des Entwurfs sind bis zum Ende gesperrt. */
  const uebernehmen = useCallback(
    async <T>(id: string, auftrag: () => Promise<T>): Promise<T | null> => {
      uebernahmen.add(id);
      try {
        return await imKern(id, auftrag);
      } finally {
        uebernahmen.delete(id);
        kernGeaendert();
      }
    },
    [imKern],
  );

  /** Der Entwurf ist weg oder wird geloescht: Offenes nicht mehr schreiben. */
  const vergessen = useCallback(
    (id: string) => ausstandVerwerfen(schluessel(id)),
    [],
  );

  return {
    draft,
    setDraft,
    drafts,
    reloadDrafts,
    progress,
    setProgress,
    error,
    setError,
    patch,
    imKern,
    uebernehmen,
    vergessen,
    entfernt,
  };
}
