import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { test, expect, type Page } from "@playwright/test";
import { installLibraryTranscriptionMock } from "./libraryTranscriptionMock";

// lva#976: Buchmodus von „Text aufbereiten“ (Buchregeln, KI kapitelweise mit
// Fortschritt, Pause, Fortsetzen, Stopp). Nur erfundene Inhalte.
const TEXT =
  "{{S. 1}}\nFiktivas Idee\n\nEin Feler steht im ersten Kapitl.\n\n{{S. 2}}\n17\n\nDas zweite Kapitel endet hier.";
const SHOTS = process.env.BUCH_SHOTS === "1";
const SHOT_DIR = process.env.LV_SHOT_DIR ?? "docs/vorschau/buch-aufbereiten";
type Theme = "light" | "dark";
type Buch = {
  calls: string[];
  regeln: unknown[];
  cloud: boolean;
  schnell: boolean;
  starts: { ki_freigegeben: boolean; fortsetzen: boolean }[];
  steuerung: string[];
};

async function bruecke(page: Page, theme: Theme = "light") {
  await installLibraryTranscriptionMock(page);
  page.on("pageerror", (error) => {
    throw error;
  });
  await page.emulateMedia({ colorScheme: theme });
  await page.addInitScript(
    ({ theme }) => {
      const callbacks = new Map<number, unknown>();
      let callback = 0;
      const calls: string[] = [];
      const kontexte: unknown[] = [];
      // Künstliche Wartezeit (ms) für Vorschläge und Speichern, je Test setzbar.
      const verzoegerung = { vorschlaege: 0, speichern: 0 };
      const listeners: Record<string, number[]> = {};
      const emit = (event: string, payload: unknown) =>
        (listeners[event] ?? []).forEach((h) =>
          (callbacks.get(h) as ((e: unknown) => void) | undefined)?.({
            event,
            id: 0,
            payload,
          }),
        );
      const regelnArgs: unknown[] = [];
      const starts: { ki_freigegeben: boolean; fortsetzen: boolean }[] = [];
      const steuerung: string[] = [];
      // schnell: Der Lauf meldet „fertig“, bevor der Start antwortet (Cache).
      const buchZustand = { cloud: false, schnell: false };
      type Job = {
        id: string;
        phase: string;
        kapitel_fertig: number;
        kapitel_gesamt: number;
        prozent: number;
        rest_sekunden: number | null;
        aenderungen: unknown[];
        fehler: string | null;
      };
      let job: Job | null = null;
      let entwurf: { id: string; aenderungen: Record<string, unknown>[] } | null =
        null;
      let basisText = "";
      const enc = new TextEncoder();
      const byteBereich = (start: number, ende: number): [number, number] => [
        enc.encode(basisText.slice(0, start)).length,
        enc.encode(basisText.slice(0, ende)).length,
      ];
      // Zwei Änderungen einer Zeile: der Kern fasst sie zu einer Gruppe zusammen.
      const kiVorschlaege = () =>
        [
          ["Feler", "Fehler"],
          ["Kapitl", "Kapitel"],
        ].map(([alt, neu], i) => {
          const start = basisText.indexOf(alt);
          return {
            id: `ki-${i}`,
            art: "sprache",
            bereich: byteBereich(start, start + alt.length),
            alt,
            neu,
            grund_code: "rechtschreibung",
            zaehler: null,
            gruppe: "ki-gruppe-1",
            status: "offen",
          };
        });
      const regelEntwurf = (mitKi: boolean) => {
        const start = basisText.indexOf("17\n");
        const aenderungen: Record<string, unknown>[] = [
          {
            id: "buch-buch_seitenzahl-0",
            art: { regel: "buch_seitenzahl" },
            bereich: byteBereich(start, start + 3),
            alt: "17\n",
            neu: "",
            grund_code: "buch_seitenzahl",
            zaehler: 1,
            gruppe: "buch-buch_seitenzahl-0",
            status: "offen",
          },
        ];
        if (mitKi) aenderungen.unshift(...kiVorschlaege());
        return {
          id: mitKi ? "entwurf-ki" : "entwurf-regeln",
          dokument: { art: "buch", id: "b1", fassung_id: null },
          status: "entwurf",
          basis: { sha256: "x", laenge: basisText.length },
          schritte: [],
          aenderungen,
        };
      };
      const utf16 = () =>
        (entwurf?.aenderungen ?? []).map((a) => {
          const [s, e] = a.bereich as [number, number];
          const bytes = enc.encode(basisText);
          const dec = new TextDecoder();
          return [
            dec.decode(bytes.slice(0, s)).length,
            dec.decode(bytes.slice(0, e)).length,
          ];
        });
      // true: lexikon_kontext schlägt fehl (Kontext lässt sich nicht einstellen).
      const stoerung = { kontext: false };
      const gespeichert: unknown[] = [];
      const vorschlagTexte: number[] = [];
      const lexika: Record<string, unknown[]> = {
        "buch:b1": [
          { wort: "Microsoft", aussprache: "Maikrosoft", gross_klein: false },
        ],
        global: [
          { wort: "Meeting", aussprache: "Mieting", gross_klein: false },
          { wort: "Team", aussprache: "Tiem", gross_klein: false },
        ],
      };
      // 0,05 s Stille, 8 kHz, 8 Bit: ein gültiges WAV für die Probe.
      const n = 400;
      const wav = new Uint8Array(44 + n);
      const dv = new DataView(wav.buffer);
      const str = (o: number, s: string) =>
        [...s].forEach((c, i) => dv.setUint8(o + i, c.charCodeAt(0)));
      str(0, "RIFF");
      dv.setUint32(4, 36 + n, true);
      str(8, "WAVEfmt ");
      dv.setUint32(16, 16, true);
      dv.setUint16(20, 1, true);
      dv.setUint16(22, 1, true);
      dv.setUint32(24, 8000, true);
      dv.setUint32(28, 8000, true);
      dv.setUint16(32, 1, true);
      dv.setUint16(34, 8, true);
      str(36, "data");
      dv.setUint32(40, n, true);
      wav.fill(128, 44);
      const buch = {
        id: "b1",
        title: "Fiktivas Idee",
        subtitle: null,
        authors: ["Fiktiva Muster"],
        language: "de",
        isbn: null,
        publisher: null,
        publish_date: null,
        pages: null,
        description: null,
        metadata_source: "manual",
        cover_source: "generated",
        text: { page_id: "p1", origin: "document", source_name: null },
        audio: null,
        added_ms: 0,
        finished: false,
        cover_path: null,
        audio_path: null,
        schema: 2,
        editions: [],
        edition_tombstones: [],
        alignments: [],
        aussprache_lexikon: [],
        audio_paths: [],
      };
      Object.assign(window, {
        __lexikon: {
          kontexte,
          gespeichert,
          vorschlagTexte,
          lexika,
          verzoegerung,
          stoerung,
          calls,
        },
        __buch: {
          calls,
          regeln: regelnArgs,
          starts,
          steuerung,
          get cloud() {
            return buchZustand.cloud;
          },
          set cloud(v: boolean) {
            buchZustand.cloud = v;
          },
          get schnell() {
            return buchZustand.schnell;
          },
          set schnell(v: boolean) {
            buchZustand.schnell = v;
          },
          emit,
          // Kapitel abschließen: Fortschritt wie im Kern (ein Event je Kapitel).
          kapitel: (fertig: number, phase = "laeuft") => {
            if (!job) return;
            job = {
              ...job,
              phase,
              kapitel_fertig: fertig,
              prozent: (fertig * 100) / job.kapitel_gesamt,
              rest_sekunden: phase === "laeuft" ? 90 : null,
              aenderungen: fertig >= 1 ? kiVorschlaege() : [],
            };
            emit("aufbereitung-buch-fortschritt", structuredClone(job));
          },
        },
      });
      const settings = {
        onboarding_completed: true,
        app_language: "de",
        theme,
        show_whats_new_on_update: false,
        debug_mode: false,
        selected_model: "",
        bindings: {
          transcribe: {
            id: "transcribe",
            name: "Diktat",
            description: "",
            current_binding: "Ctrl+Space",
            default_binding: "Ctrl+Space",
          },
        },
        post_process_providers: [],
        post_process_prompts: [],
        custom_words: [],
        post_process_models: {},
        post_process_api_keys: {},
        push_to_talk: true,
        tts_voice: null,
        tts_engine: "piper",
        tts_piper_voice: null,
        tts_script_check: true,
      };
      Object.assign(window, {
        __TAURI_OS_PLUGIN_INTERNALS__: {
          platform: "windows",
          os_type: "windows",
          family: "windows",
          arch: "x86_64",
          version: "10.0.26200",
          eol: "\r\n",
        },
        __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: () => {} },
        __TAURI_INTERNALS__: {
          metadata: {
            currentWindow: { label: "main" },
            currentWebview: { label: "main" },
          },
          transformCallback: (fn: unknown) => {
            callbacks.set(++callback, fn);
            return callback;
          },
          unregisterCallback: (id: number) => callbacks.delete(id),
          convertFileSrc: (path: string) => path,
          invoke: async (cmd: string, args?: Record<string, unknown>) => {
            if (cmd.startsWith("library_transcription_"))
              return (window as any).__libraryTranscriptionMock(cmd, args);
            calls.push(cmd);
            switch (cmd) {
              case "lexikon_kontext":
                if (stoerung.kontext) throw "kontext_gestoert";
                kontexte.push(args?.kontext);
                return null;
              case "lexikon_laden": {
                const ziel = args?.ziel as { art: string; id?: string };
                return structuredClone(
                  lexika[
                    ziel.art === "global" ? "global" : `${ziel.art}:${ziel.id}`
                  ] ?? [],
                );
              }
              case "lexikon_speichern": {
                await new Promise((r) => setTimeout(r, verzoegerung.speichern));
                const ziel = args?.ziel as { art: string; id?: string };
                const k =
                  ziel.art === "global" ? "global" : `${ziel.art}:${ziel.id}`;
                lexika[k] = structuredClone(args?.eintraege) as never;
                gespeichert.push({ ziel: k, eintraege: args?.eintraege });
                return null;
              }
              case "lexikon_vorschlaege":
                vorschlagTexte.push(String(args?.dokument).length);
                await new Promise((r) =>
                  setTimeout(r, verzoegerung.vorschlaege),
                );
                return {
                  vorschlaege: [
                    {
                      wort: "Workflow",
                      aussprache: "Wörkflo",
                      gross_klein: false,
                    },
                    { wort: "GE", aussprache: "Dschi-Ie", gross_klein: true },
                    {
                      wort: "Fiktivia",
                      aussprache: "Fiktiwia",
                      gross_klein: false,
                    },
                  ],
                  woerterbuch_verfuegbar: false,
                };
              case "plugin:event|listen":
                (listeners[args?.event as string] ??= []).push(
                  args?.handler as number,
                );
                return ++callback;
              case "aufbereitung_entwurf_anlegen":
                basisText = String(args?.text);
                regelnArgs.push(args?.regeln);
                entwurf = regelEntwurf(false);
                return structuredClone(entwurf);
              case "aufbereitung_buch_entwurf_aus_job":
                basisText = String(args?.text);
                entwurf = regelEntwurf(true);
                return structuredClone(entwurf);
              case "aufbereitung_utf16_bereiche":
                return utf16();
              case "aufbereitung_entscheiden":
                if (entwurf)
                  entwurf.aenderungen = entwurf.aenderungen.map((a) =>
                    a.gruppe === args?.gruppe
                      ? { ...a, status: String(args?.entscheidung) }
                      : a,
                  );
                return structuredClone(entwurf);
              case "aufbereitung_original":
                return null;
              case "aufbereitung_liste":
                return [];
              case "aufbereitung_buch_umfang":
                return {
                  zeichen: String(args?.text).length,
                  kapitel: 2,
                  anfragen: 2,
                  ziel: "ziel-1",
                  cloud: buchZustand.cloud,
                  ki_explizit_noetig: false,
                };
              case "aufbereitung_buch_status":
                if (!job) throw "job_not_found";
                return structuredClone(job);
              case "aufbereitung_buch_start":
              case "aufbereitung_buch_fortsetzen": {
                const fortsetzen = cmd === "aufbereitung_buch_fortsetzen";
                starts.push({
                  ki_freigegeben: Boolean(args?.kiFreigegeben),
                  fortsetzen,
                });
                if (!args?.kiFreigegeben) throw "ki_opt_in_required";
                job = {
                  id: "job-b1",
                  phase: "laeuft",
                  kapitel_fertig: job?.kapitel_fertig ?? 0,
                  kapitel_gesamt: 2,
                  prozent: job?.prozent ?? 0,
                  rest_sekunden: null,
                  aenderungen: job?.aenderungen ?? [],
                  fehler: null,
                };
                const antwort = structuredClone(job);
                emit("aufbereitung-buch-fortschritt", structuredClone(job));
                if (buchZustand.schnell) {
                  // Seitentext mit Beleg (lva#1242): der Text steckt in `text.text`.
                  const gesendet = args?.text as
                    | { text?: unknown; herkunft?: { art?: unknown } }
                    | undefined;
                  if (gesendet?.herkunft?.art !== "beleg")
                    throw "seite_unbelegt";
                  basisText = String(gesendet.text ?? "");
                  job = {
                    ...job,
                    phase: "fertig",
                    kapitel_fertig: 2,
                    prozent: 100,
                    aenderungen: kiVorschlaege(),
                  };
                  emit("aufbereitung-buch-fortschritt", structuredClone(job));
                }
                return antwort;
              }
              case "aufbereitung_uebernehmen": {
                const bereiche = utf16();
                let neu = basisText;
                const liste = entwurf?.aenderungen ?? [];
                for (let i = liste.length - 1; i >= 0; i--) {
                  if (liste[i].status !== "angenommen") continue;
                  const [a, e] = bereiche[i];
                  neu = neu.slice(0, a) + String(liste[i].neu) + neu.slice(e);
                }
                return {
                  text: neu,
                  aufbereitung: { ...structuredClone(entwurf), status: "aktiv" },
                  warnung: null,
                };
              }
              case "aufbereitung_buch_pausieren":
              case "aufbereitung_buch_stoppen":
                steuerung.push(cmd);
                // Wie im Kern: Ein laufender Job hält erst nach der Anfrage an.
                return structuredClone(job);
              case "tts_wort_probe":
                return Array.from(wav);
              case "page_state_save":
                sessionStorage.setItem(`__ps_${args?.id}`, String(args?.state));
                return null;
              case "page_state_load":
                return sessionStorage.getItem(`__ps_${args?.id}`);
              case "get_app_settings":
              case "get_default_settings":
                return settings;
              case "seite_beleg":
                return `beleg-${String(args?.id ?? "")}`;
              case "plugin:os|locale":
                return "de-DE";
              case "plugin:app|version":
                return "0.16.0";
              case "get_selected_model":
                return "";
              case "meetings_is_recording":
                return false;
              case "tts_server_status":
                return { phase: "stopped", message: null };
              case "library_list":
                return [buch];
              case "pages_list":
                return [{ id: "p1", title: "Fiktivas Idee" }];
              case "books_list":
              case "books_templates":
              case "books_memory_read":
              case "page_files":
              case "tts_list_downloads":
              case "tts_list_voices":
              case "tts_list_voice_infos":
              case "llm_ps":
              case "tts_reading_list":
              case "meetings_list":
                return [];
              case "page_dir":
                return "C:/projects/p1";
              case "get_custom_sounds":
                return { start: false, stop: false };
            }
            if (cmd.includes("permission")) return true;
            if (
              cmd.includes("history") ||
              cmd.includes("models") ||
              cmd.includes("devices")
            )
              return [];
            return null;
          },
        },
      });
    },
    { theme },
  );
}

async function openEditor(page: Page, theme: Theme = "light") {
  await page.goto("/");
  await expect(page.locator("html")).toHaveAttribute("data-theme", theme);
  if ((page.viewportSize()?.width ?? 1280) < 768) {
    await page.getByRole("button", { name: "Menü öffnen" }).click();
  }
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Vorlesen", exact: true })
    .click();
  const editor = page.locator("textarea").first();
  await editor.fill(TEXT);
  return editor;
}

const buch = (page: Page) =>
  page.evaluate(() => {
    const b = (window as unknown as { __buch: Buch }).__buch;
    return {
      calls: [...b.calls],
      regeln: [...b.regeln],
      cloud: b.cloud,
      schnell: b.schnell,
      starts: [...b.starts],
      steuerung: [...b.steuerung],
    };
  });

async function kapitel(page: Page, fertig: number, phase = "laeuft") {
  await page.evaluate(
    ({ fertig, phase }) =>
      (
        window as unknown as {
          __buch: { kapitel(f: number, p: string): void };
        }
      ).__buch.kapitel(fertig, phase),
    { fertig, phase },
  );
}

async function oeffnen(page: Page) {
  await page.getByTestId("editor-menu-cleanup").click();
  await page.getByTestId("editor-menu-aufbereiten").click();
  const dialog = page.getByTestId("aufbereiten-dialog");
  await expect(dialog).toBeVisible();
  await expect(page.getByTestId("buch-ki-umfang")).toBeVisible();
  return dialog;
}

test("Buch: Buchregeln statt Regelauswahl, der Kern wählt die Regeln", async ({
  page,
}) => {
  await bruecke(page);
  await openEditor(page);
  const dialog = await oeffnen(page);
  await expect(dialog.getByTestId("aufbereiten-buchregeln")).toContainText(
    "Seitenzahlen",
  );
  await expect(dialog.getByTestId("aufbereiten-regel-nfc")).toHaveCount(0);
  await expect(
    dialog.getByTestId("aufbereiten-gruppe-buch_seitenzahl"),
  ).toContainText("Seitenzahlen · 1 Änderungen");
  // Jeder Entwurf (auch der doppelte Effektlauf im Entwicklungsmodus) ohne Regelliste.
  const regeln = (await buch(page)).regeln;
  expect(regeln.length).toBeGreaterThan(0);
  expect(regeln.every((r) => r === null)).toBe(true);
  await expect(dialog.getByTestId("buch-ki-umfang")).toContainText(
    "2 Kapitel, 2 Anfragen",
  );
});

test("KI kapitelweise: Fortschritt, Pause, Fortsetzen, Stopp", async ({ page }) => {
  await bruecke(page);
  await openEditor(page);
  await oeffnen(page);
  await page.getByTestId("buch-ki-start").click();
  const stand = page.getByTestId("buch-ki-stand");
  await expect(stand).toContainText("Läuft · Kapitel 0 von 2 (0 %)");
  await kapitel(page, 1);
  await expect(stand).toContainText("Kapitel 1 von 2 (50 %)");
  await expect(stand).toContainText("noch etwa 2 Minuten");
  await expect(stand).toContainText("1 Vorschlag");
  await expect(
    page.getByRole("progressbar", { name: "Fortschritt der KI-Korrektur" }),
  ).toHaveAttribute("aria-valuenow", "50");
  await page.getByTestId("buch-ki-pause").click();
  await expect(stand).toContainText("hält nach dem aktuellen Abschnitt an");
  await expect(page.getByTestId("buch-ki-pause")).toBeDisabled();
  await kapitel(page, 1, "pausiert");
  await expect(stand).toContainText("Pausiert · Kapitel 1 von 2");
  await expect(page.getByTestId("buch-ki-pause")).toHaveCount(0);
  await page.getByTestId("buch-ki-fortsetzen").click();
  await expect(stand).toContainText("Läuft · Kapitel 1 von 2");
  await page.getByTestId("buch-ki-stopp").click();
  await kapitel(page, 1, "gestoppt");
  await expect(stand).toContainText("Gestoppt");
  await expect(page.getByTestId("buch-ki-fortsetzen")).toBeVisible();
  const b = await buch(page);
  expect(b.starts).toEqual([
    { ki_freigegeben: true, fortsetzen: false },
    { ki_freigegeben: true, fortsetzen: true },
  ]);
  expect(b.steuerung).toEqual([
    "aufbereitung_buch_pausieren",
    "aufbereitung_buch_stoppen",
  ]);
});

test("Externer Anbieter: Start erst nach Zustimmung", async ({ page }) => {
  await bruecke(page);
  await page.addInitScript(() => {
    (window as unknown as { __buch: Buch }).__buch.cloud = true;
  });
  await openEditor(page);
  await oeffnen(page);
  await expect(page.getByTestId("buch-ki-umfang")).toContainText(
    "externen Anbieter",
  );
  await expect(page.getByTestId("buch-ki-start")).toBeDisabled();
  await page.getByTestId("buch-ki-zustimmung").check();
  await page.getByTestId("buch-ki-start").click();
  await expect(page.getByTestId("buch-ki-stand")).toContainText("Läuft");
  expect((await buch(page)).starts).toEqual([
    { ki_freigegeben: true, fortsetzen: false },
  ]);
});

test("Vorschläge prüfen: eine Gruppe gemeinsam annehmen und übernehmen", async ({
  page,
}) => {
  await bruecke(page);
  await openEditor(page);
  await oeffnen(page);
  await page.getByTestId("buch-ki-start").click();
  await kapitel(page, 2, "fertig");
  await expect(page.getByTestId("buch-ki-stand")).toContainText("Fertig");
  await page.getByTestId("buch-ki-pruefen").click();
  const liste = page.getByTestId("aufbereiten-ki-liste");
  await expect(liste).toContainText("Vorschläge der KI · 1 Vorschlag");
  // Beide Änderungen der Zeile stehen in EINEM Eintrag und gelten nur gemeinsam.
  const zeile = liste.getByTestId("aufbereiten-ki-vorschlag");
  await expect(zeile).toHaveCount(1);
  await expect(zeile).toContainText("Eine Zeile, 2 Änderungen, nur gemeinsam");
  await expect(zeile).toContainText("Feler");
  await expect(zeile).toContainText("Kapitl");
  await zeile.getByRole("button", { name: "Annehmen" }).click();
  await expect(zeile).toContainText("Angenommen");
  expect((await buch(page)).calls).toContain("aufbereitung_buch_entwurf_aus_job");
  await page.getByTestId("aufbereiten-uebernehmen").click();
  await expect(page.getByTestId("aufbereiten-dialog")).toBeHidden();
  const editor = page.locator("textarea").first();
  await expect(editor).toHaveValue(/Ein Fehler steht im ersten Kapitel\./);
  // Die Seitenzahl wurde nicht angenommen und bleibt stehen.
  await expect(editor).toHaveValue(/\n17\n/);
});

test("Wiederöffnen: pausierter externer Lauf fragt die Zustimmung erneut", async ({
  page,
}) => {
  await bruecke(page);
  await page.addInitScript(() => {
    (window as unknown as { __buch: Buch }).__buch.cloud = true;
  });
  await openEditor(page);
  await oeffnen(page);
  await page.getByTestId("buch-ki-zustimmung").check();
  await page.getByTestId("buch-ki-start").click();
  await page.getByTestId("buch-ki-pause").click();
  await kapitel(page, 1, "pausiert");
  await expect(page.getByTestId("buch-ki-stand")).toContainText("Pausiert");
  await page.getByTestId("aufbereiten-schliessen").click();
  await expect(page.getByTestId("aufbereiten-dialog")).toBeHidden();
  await oeffnen(page);
  await expect(page.getByTestId("buch-ki-stand")).toContainText(
    "Pausiert · Kapitel 1 von 2",
  );
  await expect(page.getByTestId("buch-ki-fortsetzen")).toBeDisabled();
  await page.getByTestId("buch-ki-zustimmung").check();
  await page.getByTestId("buch-ki-fortsetzen").click();
  await expect(page.getByTestId("buch-ki-stand")).toContainText("Läuft");
  expect((await buch(page)).starts.at(-1)).toEqual({
    ki_freigegeben: true,
    fortsetzen: true,
  });
});

test("Früher Abschluss: Fertig-Event vor der Startantwort bleibt sichtbar", async ({
  page,
}) => {
  await bruecke(page);
  await page.addInitScript(() => {
    (window as unknown as { __buch: Buch }).__buch.schnell = true;
  });
  await openEditor(page);
  await oeffnen(page);
  await page.getByTestId("buch-ki-start").click();
  await expect(page.getByTestId("buch-ki-stand")).toContainText(
    "Fertig · Kapitel 2 von 2 (100 %)",
  );
  await expect(page.getByTestId("buch-ki-pruefen")).toBeVisible();
  await expect(page.getByTestId("buch-ki-pause")).toHaveCount(0);
});

test("Zauberstab: Buch bietet den Buchmodus statt des Ganztext-Schritts", async ({
  page,
}) => {
  await bruecke(page);
  await openEditor(page);
  await page.getByTestId("tts-action-menu").first().click();
  await page.getByTestId("tidy-run").click();
  await expect(page.getByTestId("tts-prep-buch")).toBeVisible();
  await expect(page.getByTestId("tts-prep-layout")).toHaveCount(0);
  await page.getByTestId("tts-prep-buch-open").click();
  await expect(page.getByTestId("aufbereiten-dialog")).toBeVisible();
  await expect(page.getByTestId("buch-ki")).toBeVisible();
});

async function aufnahme(page: Page, zustand: string, breite: number, theme: Theme) {
  if (!SHOTS) return;
  mkdirSync(SHOT_DIR, { recursive: true });
  const name = theme === "light" ? "hell" : "dunkel";
  await page.screenshot({
    path: join(SHOT_DIR, `${zustand}-${breite}-${name}.png`),
  });
}

if (SHOTS) {
  for (const theme of ["light", "dark"] as const) {
    for (const breite of [1440, 768, 390]) {
      test(`Vorschau Buch aufbereiten ${breite} ${theme}`, async ({ page }) => {
        await page.setViewportSize({ width: breite, height: 900 });
        await bruecke(page, theme);
        await openEditor(page, theme);
        await oeffnen(page);
        await aufnahme(page, "1-start", breite, theme);
        await page.getByTestId("buch-ki-start").click();
        await kapitel(page, 1);
        await aufnahme(page, "2-laeuft", breite, theme);
        await kapitel(page, 2, "fertig");
        await page.getByTestId("buch-ki-pruefen").click();
        await expect(page.getByTestId("aufbereiten-ki-liste")).toBeVisible();
        await page.getByTestId("aufbereiten-ki-liste").scrollIntoViewIfNeeded();
        await aufnahme(page, "3-pruefen", breite, theme);
      });
    }
  }
}
