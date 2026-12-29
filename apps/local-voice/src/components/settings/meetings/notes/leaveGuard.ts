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
/** Entwürfe schon geschlossener Ansichten, bis ihr Sichern gelungen ist. */
const nachlauf = new Set<() => Promise<boolean>>();
/** Ansichten, die der Nutzer ausdrücklich ohne Sichern verlassen hat. */
const verzichtet = new WeakSet<LeaveGuard>();

const versuche = async (sichern: () => Promise<boolean>): Promise<boolean> => {
  const gesichert = await sichern().catch(() => false);
  if (gesichert) nachlauf.delete(sichern);
  return gesichert;
};

/**
 * Beim Schließen einer Ansicht: ihr letztes Sichern. Scheitert es, bleibt der
 * Entwurf vorgemerkt; das Beenden und das nächste Öffnen versuchen es erneut.
 */
export function nachlaufend(
  guard: LeaveGuard,
  sichern: () => Promise<boolean>,
): void {
  if (!verzichtet.has(guard)) nachlauf.add(sichern);
  void versuche(sichern);
}

/** Vorgemerkte Entwürfe sichern; `true`, wenn es welche gab. */
export async function nachholen(): Promise<boolean> {
  const offen = [...nachlauf];
  await Promise.all(offen.map(versuche));
  return offen.length > 0;
}

/** „Ohne Sichern wechseln“: die offenen Ansichten nicht vormerken. */
export function ohneSichern(): void {
  guards.forEach((guard) => verzichtet.add(guard));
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

/**
 * Sichert alle angemeldeten Ansichten; `false`, wenn eine scheitert. Beim Wechsel
 * der Besprechung (`nurOffene`) hält ein vorgemerkter Entwurf nicht auf, er
 * bleibt ja erhalten.
 */
export async function saveBeforeLeave(nurOffene = false): Promise<boolean> {
  let frist: ReturnType<typeof setTimeout> | undefined;
  const results = await Promise.race([
    Promise.all([
      ...(nurOffene ? [] : [...nachlauf].map(versuche)),
      ...[...guards].map((guard) => guard.sichern().catch(() => false)),
    ]),
    new Promise<boolean[]>((resolve) => {
      frist = setTimeout(() => resolve([false]), FRIST_MS);
    }),
  ]);
  clearTimeout(frist);
  return results.every(Boolean);
}
