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

/** Der Stand des Kerns mit dem, was hier noch nicht gespeichert ist. */
const mitOffenem = (d: BuilderDraft): BuilderDraft => ({
  ...d,
  ...ausstandWert<Aenderungen>(schluessel(d.id)),
});

/** Schreibt nur die Änderungen auf den aktuellen Stand, nie alte Kandidaten. */
async function speichern(id: string, changes: Aenderungen): Promise<boolean> {
  const stand = (await commands.ttsBuilderListDrafts()).find(
    (d) => d.id === id,
  );
  if (!stand) return false;
  const res = await commands.ttsBuilderUpdateDraft({ ...stand, ...changes });
  return res.status === "ok";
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

  const reloadDrafts = useCallback(() => {
    // Erst das Offene schreiben, sonst zeigt die Liste einen alten Stand.
    void offeneEntwuerfeSichern()
      .then(() => commands.ttsBuilderListDrafts())
      .then(setDrafts)
      .catch(() => undefined);
  }, []);

  useEffect(() => {
    reloadDrafts();
  }, [reloadDrafts]);

  // Der Fortschritt kommt als Ereignis, weil das Erzeugen Minuten dauert und
  // die Kandidaten einzeln erscheinen sollen.
  useEffect(() => {
    const un = listen<{ done: number; total: number }>(
      "tts-builder-progress",
      (event) => {
        setProgress({ done: event.payload.done, total: event.payload.total });
        void commands
          .ttsBuilderListDrafts()
          .then((all) => {
            setDrafts(all);
            const neu = all.find((d) => d.id === aktuell.current?.id);
            if (neu) setDraft(neu);
          })
          .catch(() => undefined);
      },
    );
    return () => {
      void un.then((f) => f());
    };
  }, [setDraft]);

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
    async <T,>(id: string, auftrag: () => Promise<T>): Promise<T | null> => {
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
    vergessen,
  };
}
