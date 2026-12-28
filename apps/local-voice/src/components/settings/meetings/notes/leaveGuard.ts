import { useEffect } from "react";

/**
 * Wächter vor dem Verlassen einer Besprechung: jede offene Ansicht mit
 * ungesicherten Änderungen meldet sich hier an und sichert auf Anfrage.
 * `true` heißt gesichert (oder nichts zu sichern), `false` heißt: bleiben.
 */
type LeaveGuard = () => Promise<boolean>;

const guards = new Set<LeaveGuard>();

export function useLeaveGuard(guard: LeaveGuard): void {
  useEffect(() => {
    guards.add(guard);
    return () => {
      guards.delete(guard);
    };
  }, [guard]);
}

/** Sichert alle angemeldeten Ansichten; `false`, wenn eine scheitert. */
export async function saveBeforeLeave(): Promise<boolean> {
  const results = await Promise.all(
    [...guards].map((guard) => guard().catch(() => false)),
  );
  return results.every(Boolean);
}
