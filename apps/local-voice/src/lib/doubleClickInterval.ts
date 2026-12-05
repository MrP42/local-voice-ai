export const DEFAULT_DOUBLE_CLICK_INTERVAL_MS = 500;

/** Die Systemzeit gilt auch für langsame Doppelklicks; IPC-Fehler sind unkritisch. */
export async function loadDoubleClickInterval(
  readSystemInterval: () => Promise<number>,
): Promise<number> {
  try {
    const interval = await readSystemInterval();
    if (Number.isFinite(interval) && interval > 0) return interval;
  } catch {
    // Beispielsweise in einer Browser-Vorschau ohne Tauri.
  }
  return DEFAULT_DOUBLE_CLICK_INTERVAL_MS;
}
