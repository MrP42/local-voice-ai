import { invoke } from "@tauri-apps/api/core";
import type { Result } from "@/bindings";

/** Fehlercodes, mit denen der Kern Netzwege der Bibliothek sperrt (lva#1384). */
export const ONLINE_GESPERRT = {
  library_online_blocked_local_only: "localOnly",
  library_online_blocked_project: "project",
} as const;

export type Sperre =
  (typeof ONLINE_GESPERRT)[keyof typeof ONLINE_GESPERRT] | "unknown";

/** Sperrgrund aus einem Kernfehler (`code` oder `code:zusatz`), sonst `null`. */
export const sperreAus = (error: string): Sperre | null =>
  (ONLINE_GESPERRT as Record<string, Sperre>)[error.split(":")[0]] ?? null;

/**
 * Vorschaubild eines Open-Library-Covers, vom Kern geprüft geladen und als
 * Data-URL (JPEG, PNG oder WebP) geliefert. `id` ist der Bibliothekseintrag,
 * ohne Eintrag `null`.
 *
 * Übergang: ruft den Befehl direkt auf, bis `bindings.ts` neu erzeugt ist;
 * danach durch `commands.libraryCoverPreview` ersetzen.
 */
export async function libraryCoverPreview(
  coverId: number,
  id: string | null,
): Promise<Result<string, string>> {
  try {
    return {
      status: "ok",
      data: await invoke<string>("library_cover_preview", { coverId, id }),
    };
  } catch (e) {
    if (e instanceof Error) throw e;
    return { status: "error", error: e as string };
  }
}

/** Nur Data-URLs der erlaubten Bildarten werden angezeigt. */
export const istVorschau = (url: string): boolean =>
  /^data:image\/(jpeg|png|webp);base64,[A-Za-z0-9+/]+={0,2}$/.test(url);
