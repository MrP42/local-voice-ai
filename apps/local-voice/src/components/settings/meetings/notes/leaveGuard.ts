import { useEffect } from "react";

/**
 * Wächter vor dem Verlassen einer Besprechung: jede offene Ansicht, deren
 * Entwurf beim Schließen verloren gehen kann, meldet sich hier an.
 */
export interface LeaveGuard {
  /** Gibt es Eingaben, die noch nicht gespeichert sind? */
  offen: () => boolean;
  /** Sichert; `true` heißt gesichert, `false` heißt: Besprechung offen lassen. */
  sichern: () => Promise<boolean>;
}

/** Hängt das Speichern länger, gilt es als gescheitert (der Entwurf bleibt). */
const FRIST_MS = 8000;

const guards = new Set<LeaveGuard>();
/** Sicherungen schon geschlossener Ansichten, die noch laufen. */
const nachlauf = new Set<Promise<boolean>>();

/** Beim Schließen einer Ansicht: ihr letztes Sichern zählt bis zum Ende mit. */
export function nachlaufend(sicherung: Promise<boolean>): void {
  const lauf = sicherung.catch(() => false);
  nachlauf.add(lauf);
  void lauf.then(() => nachlauf.delete(lauf));
}

export function useLeaveGuard(guard: LeaveGuard): void {
  useEffect(() => {
    guards.add(guard);
    return () => {
      guards.delete(guard);
    };
  }, [guard]);
}

/** Muss vor dem Verlassen erst gesichert werden? */
export const hatOffeneEntwuerfe = (): boolean =>
  [...guards].some((guard) => guard.offen());

/** Sichert alle angemeldeten Ansichten; `false`, wenn eine scheitert. */
export async function saveBeforeLeave(): Promise<boolean> {
  let frist: ReturnType<typeof setTimeout> | undefined;
  const results = await Promise.race([
    Promise.all([
      ...nachlauf,
      ...[...guards].map((guard) => guard.sichern().catch(() => false)),
    ]),
    new Promise<boolean[]>((resolve) => {
      frist = setTimeout(() => resolve([false]), FRIST_MS);
    }),
  ]);
  clearTimeout(frist);
  return results.every(Boolean);
}
