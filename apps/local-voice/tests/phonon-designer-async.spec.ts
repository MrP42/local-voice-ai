import { test, expect, type Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { geheZu } from "./profilmenue";

// Phonon-Stimmen-Designer: asynchrone Aktionen mit VERZÖGERTEN Antworten. Die Attrappe hält
// einen Befehl auf Wunsch an (`__hold`), bis der Test ihn freigibt (`__release`); so lässt sich
// der Dialog währenddessen bedienen (Entwurf wechseln, tippen, schließen, wieder öffnen).
// Geprüft wird je Aktion, dass eine späte Antwort
//  (a) das Formular des inzwischen gewählten Entwurfs nicht überschreibt und nichts abspielt,
//  (b) nach Schließen und Wiederöffnen nichts abspielt und die Bedienung nicht sperrt,
//  (c) wenn der Dialog beim Speichern vor dem Netzauftrag schließt, keinen Netzauftrag
//      (`phonon_design_*`) mehr startet.
// Scheitert das Speichern, bleiben Dialog und Eingaben, die Aktion bricht ab, und der Nutzer wählt
// (Erneut versuchen, Als neuen Entwurf speichern, Verwerfen und schließen); nichts wird von selbst
// angelegt. Ein bestätigtes Löschen schreibt den Entwurf nie mehr, auch nicht beim Schließen.
// Ton: `HTMLMediaElement.play` und `tts_provider_preview` werden gezählt. Es gibt keinen echten
// Aufruf an Gradium.

const REAL = JSON.parse(
  readFileSync(
    resolve(process.cwd(), "tests", "fixtures", "tts-providers-real.json"),
    "utf8",
  ),
) as unknown[];

async function setup(page: Page) {
  page.on("pageerror", (error) => {
    throw error;
  });
  await page.setViewportSize({ width: 1100, height: 1700 });
  await page.addInitScript((real: unknown[]) => {
    const callbacks = new Map<number, unknown>();
    let callback = 0;
    const w = window as unknown as Record<string, any>;
    w.__calls = [] as unknown[];
    w.__plays = [] as string[];
    HTMLMediaElement.prototype.play = function () {
      w.__plays.push(this.src);
      return Promise.resolve();
    };
    const listeners: Record<string, number[]> = {};
    w.__emit = (name: string, payload: unknown) =>
      (listeners[name] ?? []).forEach((id) =>
        (callbacks.get(id) as (e: unknown) => void)?.({
          event: name,
          id: 0,
          payload,
        }),
      );

    // Angehaltene Befehle: `__hold(cmd)` hält ab jetzt jeden Aufruf an, `__release(cmd)` gibt alle
    // frei (die Antwort wird erst dann berechnet) und hebt das Anhalten auf. `__releaseAt(cmd, n)`
    // gibt nur den n-ten angehaltenen Aufruf frei (gezählt ab 1, in der Reihenfolge des
    // Eintreffens) und lässt das Anhalten bestehen; `__unhold(cmd)` hebt es auf, ohne etwas
    // freizugeben. `__failNext(cmd)` lässt den nächsten Aufruf mit einem Fehler antworten.
    const held = new Set<string>();
    const pending: Record<string, Map<number, () => void>> = {};
    const arrivals: Record<string, number> = {};
    const failing = new Set<string>();
    w.__hold = (cmd: string) => held.add(cmd);
    w.__unhold = (cmd: string) => held.delete(cmd);
    w.__failNext = (cmd: string) => failing.add(cmd);
    w.__release = (cmd: string) => {
      held.delete(cmd);
      const open = pending[cmd] ?? new Map<number, () => void>();
      const all = [...open.values()];
      open.clear();
      all.forEach((resolveCall) => resolveCall());
    };
    w.__releaseAt = (cmd: string, n: number) => {
      const resolveCall = pending[cmd]?.get(n);
      pending[cmd]?.delete(n);
      resolveCall?.();
    };

    const entries = (JSON.parse(JSON.stringify(real)) as any[]).map((e) => {
      e.visible_voices = e.visible_voices ?? [];
      e.selected = e.descriptor.id === "fish";
      e.blocked = null;
      if (e.descriptor.id === "phonon") {
        e.enabled = true;
        e.license_acked = true;
      }
      return e;
    });

    w.__own = {
      voices: [] as any[],
      models: ["phonon-40m-de"],
      languages: ["en", "fr", "de", "es", "pt"],
      busy: false,
    };
    w.__key = { supported: true, present: true, problem: null };

    // ---- Entwürfe ----------------------------------------------------------------------------
    let tick = 100;
    const stamp = () =>
      new Date(Date.UTC(2026, 11, 1, 10, 0, 0) + ++tick * 1000).toISOString();
    // Merkmale so gespeichert, wie die Oberfläche sie aus leerem Baukasten und eigener
    // Beschreibung ableitet (sonst gälte der Entwurf von Anfang an als geändert).
    const TRAITS =
      '{"v":1,"gender":null,"age":null,"pitch":null,"timbre":[],"pace":null,"moods":[],"accent":null,"role":"","freeText":"","manualPrompt":true}';
    const draft = (
      id: string,
      name: string,
      extra: Record<string, unknown>,
    ) => ({
      id,
      name,
      language: "de",
      traits: TRAITS,
      prompt: `Beschreibung von ${name}.`,
      probe_text: `Probetext von ${name}.`,
      candidates: [],
      versions: [],
      published_voice: null,
      published_version: null,
      source: null,
      created_at: "2026-12-01T09:00:00.000Z",
      updated_at: stamp(),
      ...extra,
    });
    const version = (id: string, label: string) => ({
      id,
      label,
      file: `${id}.safetensors`,
      origin: "design",
      note: "",
      created_at: "2026-12-01T09:30:00.000Z",
    });
    // B ist älter, A neuer: beim Öffnen gilt A.
    w.__drafts = [
      draft("dB", "Entwurf B", {
        versions: [version("v1", "B-Version")],
      }),
      draft("dA", "Entwurf A", {
        candidates: [
          {
            embedding_id: "vox_emb_1",
            prompt: "Beschreibung von Entwurf A.",
            audio_file: "cand1.wav",
            expires_at: "2099-01-01T00:00:00.000Z",
            created_at: "2026-12-01T09:40:00.000Z",
            adopted: false,
            remote_uid: null,
          },
        ],
        versions: [version("v1", "Version 1"), version("v2", "Version 2")],
      }),
    ];
    const find = (id: string) => w.__drafts.find((d: any) => d.id === id);
    const sorted = () =>
      JSON.parse(JSON.stringify(w.__drafts)).sort((a: any, b: any) =>
        b.updated_at.localeCompare(a.updated_at),
      );
    const touch = (d: any) => {
      d.updated_at = stamp();
      return JSON.parse(JSON.stringify(d));
    };
    const err = (kind: string, message: string) => ({ kind, message });

    const settings: Record<string, unknown> = {
      onboarding_completed: true,
      app_language: "de",
      theme: "light",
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
      tts_engine: "fish",
      tts_piper_voice: null,
      tts_fish_dir: "C:\\AI\\fish-speech",
      tts_providers: { voices: {} },
    };
    const configs: Record<string, unknown> = {
      phonon: {
        exe_path: "ptts",
        model: "C:\\Daten\\tts\\phonon\\models\\phonon-40m-de",
        quant: "q8",
        lang: "de",
        voice: null,
        threads: null,
        hf_home: null,
        allow_network: false,
      },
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
        invoke: async (cmd: string, args?: Record<string, any>) => {
          (w.__calls as unknown[]).push([cmd, args]);
          if (held.has(cmd)) {
            const n = (arrivals[cmd] = (arrivals[cmd] ?? 0) + 1);
            await new Promise<void>((resolveCall) =>
              (pending[cmd] ??= new Map()).set(n, resolveCall),
            );
          }
          if (failing.delete(cmd))
            throw { kind: "io", message: "Speichern fehlgeschlagen." };
          const copy = <T>(x: T): T => JSON.parse(JSON.stringify(x));
          if (cmd === "get_app_settings" || cmd === "get_default_settings")
            return copy(settings);
          if (cmd === "plugin:os|locale") return "de-DE";
          if (cmd === "plugin:app|version") return "0.21.22";
          if (cmd.includes("permission")) return true;
          if (cmd === "plugin:event|listen") {
            const name = String(args?.event);
            (listeners[name] ??= []).push(Number(args?.handler));
            return ++callback;
          }
          if (cmd === "get_selected_model") return "";
          if (cmd === "meetings_is_recording") return false;
          if (cmd === "tts_server_status")
            return { phase: "stopped", message: null };
          if (cmd === "tts_runtime_status")
            return {
              platform: "windows-x64",
              piper: { supported: true, ready: true, missing: [] },
              fish: { supported: true, ready: true, missing: [] },
              fish_dir: "C:\\AI\\fish-speech",
            };
          if (cmd === "tts_list_voice_infos") return [];
          if (cmd === "tts_list_voices" || cmd === "tts_list_downloads")
            return [];
          if (cmd === "pages_list") return [{ id: "p1", title: "Seite" }];
          if (cmd === "get_custom_sounds") return { start: false, stop: false };

          // --- Anbieter (nur, was die Phonon-Einstellungen brauchen) ---
          if (cmd === "tts_providers_list") return copy(entries);
          if (cmd === "tts_provider_health") {
            const e = entries.find((x: any) => x.descriptor.id === args?.id);
            return copy(e.health);
          }
          if (cmd === "tts_provider_voices") return [];
          if (cmd === "tts_provider_get_config")
            return JSON.stringify(configs[String(args?.id)]);
          if (cmd === "tts_provider_inspect_model_folder")
            return { is_dir: true, has_f32: false, has_q8: true };
          if (cmd === "tts_provider_voice_options") return [];
          if (cmd === "tts_provider_preview") return "req-1";
          if (cmd === "tts_provider_cancel") return true;
          if (cmd === "phonon_own_voices_list") return copy(w.__own);
          if (cmd === "phonon_gradium_key_status") return copy(w.__key);

          // --- Entwürfe und Gradium (Attrappe) ---
          if (cmd === "phonon_drafts_list") return sorted();
          if (cmd === "phonon_draft_for_voice") return sorted()[0];
          if (cmd === "phonon_draft_create") {
            const d = draft(`dN${w.__drafts.length}`, String(args?.name), {});
            d.prompt = String(args?.prompt);
            d.language = String(args?.language);
            d.traits = String(args?.traits);
            d.probe_text = String(args?.probeText);
            w.__drafts.push(d);
            return copy(d);
          }
          if (cmd === "phonon_draft_update") {
            const d = find(String(args?.id));
            // Wie das Original: ein Entwurf, den es nicht (mehr) gibt, ist ein Fehler.
            if (!d)
              throw err("invalid_name", "Diesen Entwurf gibt es nicht (mehr).");
            const patch = (args?.patch ?? {}) as Record<string, string | null>;
            for (const k of Object.keys(patch))
              if (patch[k] !== null) d[k] = patch[k];
            return touch(d);
          }
          if (cmd === "phonon_draft_delete") {
            w.__drafts = w.__drafts.filter((d: any) => d.id !== args?.id);
            return null;
          }
          if (cmd === "phonon_draft_remove_candidate") {
            const d = find(String(args?.id));
            d.candidates = d.candidates.filter(
              (c: any) => c.embedding_id !== args?.embeddingId,
            );
            return touch(d);
          }
          if (cmd === "phonon_draft_remove_version") {
            const d = find(String(args?.id));
            d.versions = d.versions.filter((v: any) => v.id !== args?.version);
            return touch(d);
          }
          if (cmd === "phonon_draft_rename_version") {
            const d = find(String(args?.id));
            d.versions.forEach((v: any) => {
              if (v.id === args?.version) v.label = args?.label;
            });
            return touch(d);
          }
          if (cmd === "phonon_draft_candidate_audio") return [82, 73, 70, 70];
          if (cmd === "phonon_draft_version_path")
            return `C:\\Entwuerfe\\${args?.id}\\${args?.version}.safetensors`;
          if (cmd === "phonon_draft_tune") {
            const d = find(String(args?.id));
            d.versions.push(
              version(
                `v${d.versions.length + 1}`,
                String(args?.request?.label),
              ),
            );
            return touch(d);
          }
          if (cmd === "phonon_draft_publish") {
            const d = find(String(args?.id));
            d.published_voice = "meine-stimme";
            d.published_version = String(args?.version);
            const voice = {
              id: "meine-stimme",
              name: String(args?.name),
              origin: "design",
              voice_id: "",
              language: "de",
              created_at: "2026-12-01T10:00:00Z",
              consent_at: null,
              source_note: null,
              license: "eigene/unbekannt",
              verified: false,
              in_models: ["phonon-40m-de"],
            };
            w.__own.voices = [voice];
            touch(d);
            return copy(voice);
          }
          if (cmd === "phonon_design_generate") {
            const d = find(String(args?.id));
            d.candidates.push({
              embedding_id: `vox_emb_n${d.candidates.length + 1}`,
              prompt: d.prompt,
              audio_file: "neu.wav",
              expires_at: "2099-01-01T00:00:00.000Z",
              created_at: "2026-12-01T09:50:00.000Z",
              adopted: false,
              remote_uid: null,
            });
            return touch(d);
          }
          if (cmd === "phonon_design_audition") {
            if (!find(String(args?.id)))
              throw err("not_own", "Entwurf unbekannt");
            touch(find(String(args?.id)));
            return [82, 73, 70, 70];
          }
          if (cmd === "phonon_design_adopt") {
            const d = find(String(args?.id));
            d.versions.push(version(`v${d.versions.length + 1}`, "Kandidat 1"));
            d.candidates.forEach((c: any) => {
              if (c.embedding_id === args?.embeddingId) c.adopted = true;
            });
            return touch(d);
          }
          if (cmd === "phonon_design_cancel") return null;

          if (
            cmd.includes("history") ||
            cmd.includes("models") ||
            cmd.includes("devices") ||
            cmd === "meetings_list" ||
            cmd === "llm_ps" ||
            cmd === "tts_reading_list" ||
            cmd === "page_files"
          )
            return [];
          return null;
        },
      },
    });
    try {
      localStorage.setItem("lva.ui.settings.tab", "output");
    } catch {
      /* egal */
    }
  }, REAL);
}

type Call = [string, Record<string, unknown> | undefined];
const calls = (page: Page, cmd: string) =>
  page.evaluate(
    (c) =>
      ((window as unknown as { __calls: Call[] }).__calls ?? []).filter(
        ([name]) => name === c,
      ),
    cmd,
  );
const count = async (page: Page, cmd: string) =>
  (await calls(page, cmd)).length;
const callsStarting = (page: Page, prefix: string) =>
  page.evaluate(
    (p) =>
      ((window as unknown as { __calls: Call[] }).__calls ?? []).filter(
        ([name]) => name.startsWith(p),
      ),
    prefix,
  );
const plays = (page: Page) =>
  page.evaluate(() => (window as unknown as { __plays: string[] }).__plays);
const hold = (page: Page, cmd: string) =>
  page.evaluate(
    (c) => (window as unknown as { __hold: (c: string) => void }).__hold(c),
    cmd,
  );
const releaseAt = (page: Page, cmd: string, n: number) =>
  page.evaluate(
    ([c, i]) =>
      (
        window as unknown as { __releaseAt: (c: string, n: number) => void }
      ).__releaseAt(c as string, i as number),
    [cmd, n] as const,
  );
const unhold = (page: Page, cmd: string) =>
  page.evaluate(
    (c) => (window as unknown as { __unhold: (c: string) => void }).__unhold(c),
    cmd,
  );
const failNext = (page: Page, cmd: string) =>
  page.evaluate(
    (c) =>
      (window as unknown as { __failNext: (c: string) => void }).__failNext(c),
    cmd,
  );
/** Ein Entwurf verschwindet im Hintergrund (gelöscht in einem anderen Fenster). */
const dropDraft = (page: Page, id: string) =>
  page.evaluate((i) => {
    const w = window as unknown as { __drafts: Array<{ id: string }> };
    w.__drafts = w.__drafts.filter((d) => d.id !== i);
  }, id);
const release = (page: Page, cmd: string) =>
  page.evaluate(
    (c) =>
      (window as unknown as { __release: (c: string) => void }).__release(c),
    cmd,
  );
/** Wartet, bis der Aufruf (angehalten) eingetroffen ist. */
const arrived = (page: Page, cmd: string, n = 1) =>
  expect.poll(() => count(page, cmd)).toBeGreaterThanOrEqual(n);
/** Kurze Ruhe für Verneinungen („es passiert nichts mehr“). */
const settle = (page: Page) => page.waitForTimeout(300);

const openDesigner = async (page: Page) => {
  await page.addInitScript(() => {
    try {
      localStorage.setItem("lva.ui.models.area", "voices");
      localStorage.setItem("lva.ui.models.voices.view", "providers");
    } catch {
      /* egal */
    }
  });
  await page.goto("/");
  await geheZu(page, "Modelle");
  await page.getByTestId("tts-provider-open-phonon").click();
  await expect(page.getByTestId("phonon-own-voices")).toBeVisible();
  await page.getByTestId("phonon-own-voices-toggle").click();
  await openDialog(page);
};

const openDialog = async (page: Page) => {
  await page.getByTestId("phonon-design-button").click();
  await expect(page.getByTestId("phonon-design-dialog")).toBeVisible();
  await expect(page.getByTestId("phonon-design-name")).toHaveValue("Entwurf A");
};

const closeButton = (page: Page) =>
  page
    .getByTestId("dialog-footer")
    .last()
    .getByRole("button", { name: "Schließen" });

const closeDialog = async (page: Page) => {
  await closeButton(page).click();
  await expect(page.getByTestId("phonon-design-dialog")).toHaveCount(0);
};

const draftSelect = (page: Page) =>
  page.getByRole("combobox", { name: "Entwurf", exact: true });

/** Beschriftung des gewählten Entwurfs im Auswahlfeld. */
const selectedDraft = (page: Page) =>
  page
    .getByTestId("phonon-design-head")
    .locator(".app-select__single-value")
    .first();

/** Das Auswahlfeld des Entwurfs ist gesperrt (react-select setzt dann `--is-disabled`). */
const expectDraftLocked = async (page: Page, locked: boolean) => {
  const locks = page
    .getByTestId("phonon-design-head")
    .locator(".app-select--is-disabled");
  if (locked) await expect(locks.first()).toBeVisible();
  else await expect(locks).toHaveCount(0);
};

const switchToB = async (page: Page) => {
  await draftSelect(page).click();
  await page.getByRole("option", { name: "Entwurf B" }).click();
  await expect(page.getByTestId("phonon-design-name")).toHaveValue("Entwurf B");
};

const typeName = (page: Page, value: string) =>
  page.getByTestId("phonon-design-name").fill(value);

/** Verlässt die Einstellungen über das Profilmenü (der Dialog wird dabei ausgehängt). */
const leaveSettings = async (page: Page) => {
  // Der Dialog liegt davor; die Klicks gehen deshalb direkt an die Elemente.
  await page
    .locator('[aria-label^="Profil:"]')
    .first()
    .evaluate((el: HTMLElement) => el.click());
  await page
    .locator(".wai-konto-menue button", { hasText: /^Integrationen$/ })
    .evaluate((el: HTMLElement) => el.click());
  await expect(page.getByTestId("phonon-design-dialog")).toHaveCount(0);
};

const audition = (page: Page) => page.getByTestId("phonon-design-audition-1");

// ---------------------------------------------------------------------------------------------

test("Neu anhören (a): Entwurf wechseln und tippen, späte Antwort ändert nichts", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  // Die Auffrischung der Liste nach dem Anhören bleibt hängen; die Sperre ist dann schon frei.
  await hold(page, "phonon_drafts_list");
  await audition(page).click();
  await arrived(page, "phonon_drafts_list", 2);

  await switchToB(page);
  await typeName(page, "B getippt");
  await release(page, "phonon_drafts_list");
  await settle(page);

  await expect(page.getByTestId("phonon-design-name")).toHaveValue("B getippt");
  await expect(selectedDraft(page)).toHaveText("Entwurf B");
  expect(await plays(page)).toEqual([]);
  await expect(
    page.getByRole("button", { name: "Anhören: Kandidat 1" }),
  ).toHaveCount(0);
});

test("Neu anhören (b): schließen und wieder öffnen, Antwort spielt nichts, nichts bleibt gesperrt", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await hold(page, "phonon_design_audition");
  await audition(page).click();
  await arrived(page, "phonon_design_audition");
  // Während des Anhörens darf der Dialog schließen (das Anhören wird abgebrochen).
  await closeDialog(page);
  expect(await count(page, "phonon_design_cancel")).toBe(1);
  await openDialog(page);

  await release(page, "phonon_design_audition");
  await settle(page);

  expect(await plays(page)).toEqual([]);
  // Die Auffrischung nach dem Anhören läuft nicht mehr: nur die zwei Ladevorgänge.
  expect(await count(page, "phonon_drafts_list")).toBe(2);
  await expect(audition(page)).toBeEnabled();
  await expect(page.getByTestId("phonon-design-generate")).toBeEnabled();
  await expectDraftLocked(page, false);
});

test("Neu anhören (c): Schließen während des Speicherns startet keinen Gradium-Auftrag", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await typeName(page, "A geändert");
  await hold(page, "phonon_draft_update");
  await audition(page).click();
  await arrived(page, "phonon_draft_update");
  // Das Schließen speichert selbst noch einmal; beide Aufrufe hängen.
  await closeButton(page).click();
  await arrived(page, "phonon_draft_update", 2);
  await release(page, "phonon_draft_update");
  await expect(page.getByTestId("phonon-design-dialog")).toHaveCount(0);
  await settle(page);

  // Nur das Abbrechen geht hinaus; Gradium wird nie gerufen.
  expect(
    (await callsStarting(page, "phonon_design_")).map(([name]) => name),
  ).toEqual(["phonon_design_cancel"]);
  expect(await plays(page)).toEqual([]);
});

test("Kandidat abspielen (a): Entwurf wechseln und tippen, späte Antwort spielt nichts", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  const play = page.getByRole("button", { name: "Anhören: Kandidat 1" });

  // (a) während der Antwort Entwurf wechseln und tippen
  await hold(page, "phonon_draft_candidate_audio");
  await play.click();
  await arrived(page, "phonon_draft_candidate_audio");
  await switchToB(page);
  await typeName(page, "B getippt");
  await release(page, "phonon_draft_candidate_audio");
  await settle(page);
  expect(await plays(page)).toEqual([]);
  await expect(page.getByTestId("phonon-design-name")).toHaveValue("B getippt");
});

test("Kandidat abspielen (b): schließen und öffnen, späte Antwort spielt nichts", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await hold(page, "phonon_draft_candidate_audio");
  await page.getByRole("button", { name: "Anhören: Kandidat 1" }).click();
  await arrived(page, "phonon_draft_candidate_audio");
  await closeDialog(page);
  await openDialog(page);
  await release(page, "phonon_draft_candidate_audio");
  await settle(page);
  expect(await plays(page)).toEqual([]);
  // Und es geht wieder: ein neuer Klick spielt.
  await page.getByRole("button", { name: "Anhören: Kandidat 1" }).click();
  await expect.poll(() => plays(page).then((p) => p.length)).toBe(1);
});

test("Version abspielen (a): Entwurf wechseln und tippen, kein Ton", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  const play = page.getByRole("button", { name: "Anhören: Version 1" });

  // (a) Entwurf wechseln, tippen
  await hold(page, "phonon_draft_version_path");
  await play.click();
  await arrived(page, "phonon_draft_version_path");
  await switchToB(page);
  await typeName(page, "B getippt");
  await release(page, "phonon_draft_version_path");
  await settle(page);
  expect(await count(page, "tts_provider_preview")).toBe(0);
  await expect(page.getByTestId("phonon-design-name")).toHaveValue("B getippt");
});

test("Version abspielen (b): schließen und öffnen, kein Ton, Bedienung frei", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await hold(page, "phonon_draft_version_path");
  await page.getByRole("button", { name: "Anhören: Version 2" }).click();
  await arrived(page, "phonon_draft_version_path");
  await closeDialog(page);
  await openDialog(page);
  await release(page, "phonon_draft_version_path");
  await settle(page);
  expect(await count(page, "tts_provider_preview")).toBe(0);
  // Bedienung frei: jetzt spielt ein neuer Klick.
  await page.getByRole("button", { name: "Anhören: Version 1" }).click();
  await expect.poll(() => count(page, "tts_provider_preview")).toBe(1);
});

test("A/B: eine alte Marke startet nach Schließen und Öffnen kein B", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await hold(page, "phonon_draft_version_path");
  await page.getByTestId("phonon-design-ab-play").click();
  await arrived(page, "phonon_draft_version_path");
  await closeDialog(page);
  await openDialog(page);
  await release(page, "phonon_draft_version_path");
  await settle(page);
  expect(await count(page, "tts_provider_preview")).toBe(0);
  await expect(page.getByTestId("phonon-design-ab-play")).toBeEnabled();
});

test("Erzeugen: gesperrt statt wechselbar; Schließen und Seitenwechsel starten nichts", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);

  // Während des Erzeugens kann man weder wechseln noch schließen (Guthaben, Ergebnis).
  await hold(page, "phonon_design_generate");
  await page.getByTestId("phonon-design-generate").click();
  await arrived(page, "phonon_design_generate");
  await expectDraftLocked(page, true);
  await expect(closeButton(page)).toBeDisabled();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("phonon-design-dialog")).toBeVisible();
  await release(page, "phonon_design_generate");
  await expect(page.getByTestId("phonon-design-notice")).toBeVisible();
  await expect(page.getByTestId("phonon-design-candidate-2")).toBeVisible();
  await expectDraftLocked(page, false);
  await expect(page.getByTestId("phonon-design-generate")).toBeEnabled();
});

test("Erzeugen (c): Dialog weg während des Speicherns, kein Gradium-Auftrag", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await typeName(page, "A geändert");
  await hold(page, "phonon_draft_update");
  await page.getByTestId("phonon-design-generate").click();
  await arrived(page, "phonon_draft_update");
  await leaveSettings(page);
  await release(page, "phonon_draft_update");
  await settle(page);
  expect(await callsStarting(page, "phonon_design_")).toEqual([]);
});

test("Übernehmen: während der Antwort gesperrt (kein Wechsel, kein Schließen)", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await page.getByTestId("phonon-design-adopt-1").click();

  await hold(page, "phonon_design_adopt");
  await page.getByTestId("phonon-design-adopt-confirm").click();
  await arrived(page, "phonon_design_adopt");
  await expectDraftLocked(page, true);
  await expect(closeButton(page)).toBeDisabled();
  await release(page, "phonon_design_adopt");
  await expect(page.getByTestId("phonon-design-notice")).toContainText(
    "Übernommen als Version „Kandidat 1“.",
  );
  await expectDraftLocked(page, false);
});

test("Übernehmen (c): Dialog weg während des Speicherns, kein Gradium-Auftrag", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await typeName(page, "A geändert");
  await page.getByTestId("phonon-design-adopt-1").click();
  await hold(page, "phonon_draft_update");
  await page.getByTestId("phonon-design-adopt-confirm").click();
  await arrived(page, "phonon_draft_update");
  await leaveSettings(page);
  await release(page, "phonon_draft_update");
  await settle(page);
  expect(await callsStarting(page, "phonon_design_")).toEqual([]);
});

test("Feintuning (a): Entwurf wechseln und tippen, späte Wiedergabe bleibt aus", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await hold(page, "phonon_draft_version_path");
  await page.getByTestId("phonon-design-tune-run").click();
  await arrived(page, "phonon_draft_version_path");
  await expect(page.getByTestId("phonon-design-tune-run")).toBeEnabled();

  await switchToB(page);
  await typeName(page, "B getippt");
  await release(page, "phonon_draft_version_path");
  await settle(page);

  expect(await count(page, "tts_provider_preview")).toBe(0);
  await expect(page.getByTestId("phonon-design-name")).toHaveValue("B getippt");
  await expect(page.getByTestId("phonon-design-notice")).toHaveCount(0);
});

test("Feintuning (b): schließen und öffnen, keine Wiedergabe, nichts gesperrt", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await hold(page, "phonon_draft_tune");
  await page.getByTestId("phonon-design-tune-run").click();
  await arrived(page, "phonon_draft_tune");
  await closeDialog(page);
  await openDialog(page);
  await release(page, "phonon_draft_tune");
  await settle(page);

  expect(await count(page, "tts_provider_preview")).toBe(0);
  // Die Wiedergabe der neuen Version wurde nicht einmal vorbereitet.
  expect(await count(page, "phonon_draft_version_path")).toBe(0);
  await expect(page.getByTestId("phonon-design-tune-run")).toBeEnabled();
  await expect(page.getByTestId("phonon-design-notice")).toHaveCount(0);
});

test("Feintuning (c): Schließen während des Speicherns legt keine Version an", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await typeName(page, "A geändert");
  await hold(page, "phonon_draft_update");
  await page.getByTestId("phonon-design-tune-run").click();
  await arrived(page, "phonon_draft_update");
  await closeButton(page).click();
  await arrived(page, "phonon_draft_update", 2);
  await release(page, "phonon_draft_update");
  await expect(page.getByTestId("phonon-design-dialog")).toHaveCount(0);
  await settle(page);
  expect(await count(page, "phonon_draft_tune")).toBe(0);
});

test("Veröffentlichen (a): Entwurf wechseln und tippen, späte Auffrischung ändert nichts", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await hold(page, "phonon_drafts_list");
  await page.getByTestId("phonon-design-publish-run").click();
  await arrived(page, "phonon_drafts_list", 2);
  await expect(page.getByTestId("phonon-design-publish-run")).toBeEnabled();

  await switchToB(page);
  await typeName(page, "B getippt");
  await release(page, "phonon_drafts_list");
  await settle(page);

  await expect(page.getByTestId("phonon-design-name")).toHaveValue("B getippt");
  await expect(selectedDraft(page)).toHaveText("Entwurf B");
});

test("Veröffentlichen (b): schließen und öffnen, Sperre frei, Stimmenliste erfährt es doch", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await hold(page, "phonon_draft_publish");
  await page.getByTestId("phonon-design-publish-run").click();
  await arrived(page, "phonon_draft_publish");
  await closeDialog(page);
  await openDialog(page);
  await release(page, "phonon_draft_publish");
  await settle(page);

  // Die Stimme gibt es jetzt; die Liste dahinter zeigt sie (Hinweis im Seitenblatt).
  await expect(page.getByTestId("phonon-own-notice")).toContainText(
    "Stimme „Entwurf A“ gespeichert.",
  );
  // Im neu geöffneten Dialog erscheint nichts von der alten Aktion, und er ist bedienbar.
  await expect(page.getByTestId("phonon-design-notice")).toHaveCount(0);
  await expect(page.getByTestId("phonon-design-publish-run")).toBeEnabled();
  await expectDraftLocked(page, false);
  // Keine Auffrischung der alten Aktion: nur die zwei Ladevorgänge.
  expect(await count(page, "phonon_drafts_list")).toBe(2);
});

test("Veröffentlichen (c): Schließen während des Speicherns veröffentlicht nichts", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await typeName(page, "A geändert");
  await hold(page, "phonon_draft_update");
  await page.getByTestId("phonon-design-publish-run").click();
  await arrived(page, "phonon_draft_update");
  await closeButton(page).click();
  await arrived(page, "phonon_draft_update", 2);
  await release(page, "phonon_draft_update");
  await expect(page.getByTestId("phonon-design-dialog")).toHaveCount(0);
  await settle(page);
  expect(await count(page, "phonon_draft_publish")).toBe(0);
});

test("Version entfernen: späte Antwort für A ändert das Formular von B nicht", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await hold(page, "phonon_draft_remove_version");
  await page
    .getByTestId("phonon-design-version-v1")
    .getByRole("button", { name: /^Entfernen/ })
    .click();
  await arrived(page, "phonon_draft_remove_version");

  await switchToB(page);
  await typeName(page, "B getippt");
  await release(page, "phonon_draft_remove_version");
  await settle(page);

  await expect(page.getByTestId("phonon-design-name")).toHaveValue("B getippt");
  await expect(page.getByTestId("phonon-design-version-v1")).toContainText(
    "B-Version",
  );
});

test("Entwurf anlegen: während der Antwort gesperrt; nach Schließen und Öffnen bleibt A aktiv", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await hold(page, "phonon_draft_create");
  await page.getByTestId("phonon-design-new").click();
  await arrived(page, "phonon_draft_create");
  await expectDraftLocked(page, true);
  await closeDialog(page);
  await openDialog(page);
  await release(page, "phonon_draft_create");
  await settle(page);

  // Der neue Entwurf wurde angelegt, aber die alte Aktion macht ihn nicht zum aktiven.
  await expect(page.getByTestId("phonon-design-name")).toHaveValue("Entwurf A");
  await expectDraftLocked(page, false);
  await draftSelect(page).click();
  await expect(page.getByRole("option", { name: "Neue Stimme" })).toBeVisible();
});

test("Laden: Schließen und Öffnen vor der Antwort, die alte Antwort wählt nichts", async ({
  page,
}) => {
  await setup(page);
  // Die Liste der Entwürfe hängt von Anfang an (erst der Test gibt sie frei).
  await page.addInitScript(() =>
    (window as unknown as { __hold: (c: string) => void }).__hold(
      "phonon_drafts_list",
    ),
  );
  await page.addInitScript(() => {
    try {
      localStorage.setItem("lva.ui.models.area", "voices");
      localStorage.setItem("lva.ui.models.voices.view", "providers");
    } catch {
      /* egal */
    }
  });
  await page.goto("/");
  await geheZu(page, "Modelle");
  await page.getByTestId("tts-provider-open-phonon").click();
  await page.getByTestId("phonon-own-voices-toggle").click();
  await page.getByTestId("phonon-design-button").click();
  await arrived(page, "phonon_drafts_list");
  // Beim Laden ist der Dialog schon offen; Schließen ist erlaubt.
  await closeDialog(page);
  await page.getByTestId("phonon-design-button").click();
  await arrived(page, "phonon_drafts_list", 2);
  await release(page, "phonon_drafts_list");
  await expect(page.getByTestId("phonon-design-name")).toHaveValue("Entwurf A");
  await expectDraftLocked(page, false);
});

// ---- Zweite Runde: Schließen, Löschen, Abbrechen, Auswahl ------------------------------------

const switchToA = async (page: Page) => {
  await draftSelect(page).click();
  await page.getByRole("option", { name: "Entwurf A" }).click();
  await expect(page.getByTestId("phonon-design-name")).toHaveValue("Entwurf A");
};

/** Zweiter Schließen-Versuch, ohne auf die Bedienbarkeit des Knopfs zu warten. */
const closeAgain = (page: Page) =>
  closeButton(page).evaluate((el: HTMLElement) => el.click());

test("Schließen: zweimal versucht läuft nur einmal; eine späte Antwort schließt den neuen Dialog nicht", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await typeName(page, "A geändert");
  await hold(page, "phonon_draft_update");
  await closeButton(page).click();
  await arrived(page, "phonon_draft_update");
  // Zweiter Versuch (Knopf, Esc): angenommen wird er nicht.
  await closeAgain(page);
  await page.keyboard.press("Escape");
  await settle(page);
  expect(await count(page, "phonon_draft_update")).toBe(1);

  // Die erste Antwort schließt den Dialog; nach dem Öffnen und Tippen kommt nichts mehr nach.
  await releaseAt(page, "phonon_draft_update", 1);
  await expect(page.getByTestId("phonon-design-dialog")).toHaveCount(0);
  await page.getByTestId("phonon-design-button").click();
  await expect(page.getByTestId("phonon-design-dialog")).toBeVisible();
  await expect(page.getByTestId("phonon-design-name")).toHaveValue(
    "A geändert",
  );
  await typeName(page, "Neu getippt");
  await releaseAt(page, "phonon_draft_update", 2);
  await settle(page);
  await expect(page.getByTestId("phonon-design-dialog")).toBeVisible();
  await expect(page.getByTestId("phonon-design-name")).toHaveValue(
    "Neu getippt",
  );
  expect(await count(page, "phonon_draft_update")).toBe(1);
});

test("Löschen läuft, Dialog zu und wieder auf: gelöschter Entwurf erscheint nicht, nichts blockiert", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await hold(page, "phonon_draft_delete");
  await page.getByTestId("phonon-design-delete").click();
  await page.getByTestId("phonon-design-delete-confirm").click();
  await arrived(page, "phonon_draft_delete");
  await closeDialog(page);

  // Die Löschung ist noch nicht durch: die Liste kennt A noch, der Dialog blendet ihn aus.
  await page.getByTestId("phonon-design-button").click();
  await expect(page.getByTestId("phonon-design-name")).toHaveValue("Entwurf B");
  await release(page, "phonon_draft_delete");
  await settle(page);
  await expect(page.getByTestId("phonon-design-name")).toHaveValue("Entwurf B");
  await draftSelect(page).click();
  await expect(page.getByRole("option", { name: "Entwurf A" })).toHaveCount(0);
  await page.keyboard.press("Escape");

  // Speichern, Anlegen und Schließen gehen; nie wurde A gespeichert.
  await typeName(page, "B getippt");
  await page.getByTestId("phonon-design-save").click();
  await expect(page.getByTestId("phonon-design-notice")).toBeVisible();
  await page.getByTestId("phonon-design-new").click();
  await expect(page.getByTestId("phonon-design-name")).toHaveValue(
    "Neue Stimme",
  );
  await closeDialog(page);
  const updated = (await calls(page, "phonon_draft_update")).map(
    ([, a]) => a?.id,
  );
  expect(updated).not.toContain("dA");
});

// ---- Speichern scheitert: nichts wird von selbst angelegt -------------------------------------

const creates = (page: Page) => calls(page, "phonon_draft_create");
const updates = (page: Page) => calls(page, "phonon_draft_update");
const problemBox = (page: Page) =>
  page.getByTestId("phonon-design-save-problem");
const retryButton = (page: Page) =>
  page.getByTestId("phonon-design-save-retry");
const asNewButton = (page: Page) =>
  page.getByTestId("phonon-design-save-as-new");
const discardButton = (page: Page) =>
  page.getByTestId("phonon-design-save-discard");

/** Meldung und alle drei Knöpfe sind da, der Dialog steht. */
const expectProblem = async (
  page: Page,
  message = "Speichern fehlgeschlagen.",
) => {
  await expect(problemBox(page)).toBeVisible();
  await expect(page.getByTestId("phonon-design-error")).toContainText(message);
  await expect(
    page.getByRole("button", { name: "Erneut versuchen" }),
  ).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Als neuen Entwurf speichern" }),
  ).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Verwerfen und schließen" }),
  ).toBeVisible();
  await expect(page.getByTestId("phonon-design-dialog")).toBeVisible();
};

test("Speichern scheitert beim Schließen: Dialog und Eingaben bleiben, Erneut versuchen speichert und schließt", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await typeName(page, "A geändert");
  await failNext(page, "phonon_draft_update");
  await closeButton(page).click();

  await expectProblem(page);
  await expect(page.getByTestId("phonon-design-name")).toHaveValue(
    "A geändert",
  );
  await expect(page.getByTestId("phonon-design-name")).toBeEnabled();
  await settle(page);
  expect(await creates(page)).toHaveLength(0);

  await retryButton(page).click();
  await expect(page.getByTestId("phonon-design-dialog")).toHaveCount(0);
  expect(await updates(page)).toHaveLength(2);
  expect(await creates(page)).toHaveLength(0);
});

test("Speichern scheitert beim Erzeugen: kein Auftrag, Erneut versuchen speichert nur", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await typeName(page, "A geändert");
  await failNext(page, "phonon_draft_update");
  await page.getByTestId("phonon-design-generate").click();

  await expectProblem(page);
  await settle(page);
  expect(await callsStarting(page, "phonon_design_")).toEqual([]);
  expect(await creates(page)).toHaveLength(0);
  await expectDraftLocked(page, false);
  await expect(page.getByTestId("phonon-design-generate")).toBeEnabled();

  await retryButton(page).click();
  await expect(problemBox(page)).toHaveCount(0);
  await expect(page.getByTestId("phonon-design-notice")).toContainText(
    "Entwurf „A geändert“ gespeichert.",
  );
  await settle(page);
  // Gespeichert, aber der abgebrochene Auftrag startet nicht von selbst.
  expect(await callsStarting(page, "phonon_design_")).toEqual([]);
  expect(await creates(page)).toHaveLength(0);
  await expect(page.getByTestId("phonon-design-dialog")).toBeVisible();
});

test("Speichern scheitert beim Wechseln und Anlegen: kein Wechsel, nichts angelegt", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await typeName(page, "A geändert");
  await failNext(page, "phonon_draft_update");
  await draftSelect(page).click();
  await page.getByRole("option", { name: "Entwurf B" }).click();

  await expectProblem(page);
  await expect(page.getByTestId("phonon-design-name")).toHaveValue(
    "A geändert",
  );
  await expect(selectedDraft(page)).toHaveText("Entwurf A");

  await failNext(page, "phonon_draft_update");
  await page.getByTestId("phonon-design-new").click();
  await expectProblem(page);
  await expect(page.getByTestId("phonon-design-name")).toHaveValue(
    "A geändert",
  );
  await expect(selectedDraft(page)).toHaveText("Entwurf A");
  await settle(page);
  expect(await creates(page)).toHaveLength(0);
});

const GONE = "Diesen Entwurf gibt es nicht (mehr).";

test("Entwurf verschwunden: Meldung mit Wahl, nie ein Ersatzentwurf von selbst", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await typeName(page, "A geändert");
  await dropDraft(page, "dA");

  // Schließen: der Dialog bleibt.
  await closeButton(page).click();
  await expectProblem(page, GONE);
  await expect(page.getByTestId("phonon-design-name")).toHaveValue(
    "A geändert",
  );
  // Erzeugen: kein Auftrag.
  await page.getByTestId("phonon-design-generate").click();
  await expectProblem(page, GONE);
  // Wechseln: kein Wechsel.
  await draftSelect(page).click();
  await page.getByRole("option", { name: "Entwurf B" }).click();
  await expectProblem(page, GONE);
  await expect(page.getByTestId("phonon-design-name")).toHaveValue(
    "A geändert",
  );
  await settle(page);
  expect(await creates(page)).toHaveLength(0);
  expect(await callsStarting(page, "phonon_design_")).toEqual([]);
});

test("Als neuen Entwurf speichern: genau ein Anlegen, nur die Kennung wechselt, Formular bleibt", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await typeName(page, "A geändert");
  await failNext(page, "phonon_draft_update");
  await page.getByTestId("phonon-design-save").click();
  await expectProblem(page);
  expect(await creates(page)).toHaveLength(0);

  await asNewButton(page).click();
  await expect(problemBox(page)).toHaveCount(0);
  const made = await creates(page);
  expect(made).toHaveLength(1);
  expect(made[0][1]).toMatchObject({
    name: "A geändert",
    language: "de",
    prompt: "Beschreibung von Entwurf A.",
    probeText: "Probetext von Entwurf A.",
  });
  expect(String(made[0][1]?.traits)).toContain('"v":1');
  await expect(selectedDraft(page)).toHaveText("A geändert");
  await expect(page.getByTestId("phonon-design-name")).toHaveValue(
    "A geändert",
  );
  await expect(page.getByTestId("phonon-design-notice")).toContainText(
    "Entwurf „A geändert“ gespeichert.",
  );
  await expect(page.getByText("Ungespeicherte Änderungen")).toHaveCount(0);

  // Weitergetipptes ist ungespeichert und geht in den NEUEN Entwurf, nie in den alten.
  await typeName(page, "A noch mal");
  await expect(page.getByText("Ungespeicherte Änderungen")).toBeVisible();
  await page.getByTestId("phonon-design-save").click();
  await expect(page.getByTestId("phonon-design-notice")).toContainText(
    "Entwurf „A noch mal“ gespeichert.",
  );
  const ids = (await updates(page)).map(([, a]) => a?.id);
  expect(ids).toEqual(["dA", "dN2"]);
  expect(await creates(page)).toHaveLength(1);
});

test("Als neuen Entwurf speichern: Felder gesperrt, Doppelklick legt nur einen an", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await typeName(page, "A geändert");
  await failNext(page, "phonon_draft_update");
  await closeButton(page).click();
  await expectProblem(page);

  await hold(page, "phonon_draft_create");
  await asNewButton(page).evaluate((el: HTMLElement) => {
    el.click();
    el.click();
  });
  await arrived(page, "phonon_draft_create");
  // Während des Versuchs: alle drei Knöpfe und die Felder gesperrt.
  await expect(retryButton(page)).toBeDisabled();
  await expect(asNewButton(page)).toBeDisabled();
  await expect(discardButton(page)).toBeDisabled();
  await expect(page.getByTestId("phonon-design-name")).toBeDisabled();
  await asNewButton(page).evaluate((el: HTMLElement) => el.click());
  await settle(page);
  await release(page, "phonon_draft_create");
  await expect(problemBox(page)).toHaveCount(0);
  await settle(page);

  expect(await creates(page)).toHaveLength(1);
  await expect(selectedDraft(page)).toHaveText("A geändert");
  await expect(page.getByTestId("phonon-design-name")).toBeEnabled();
  await expect(page.getByTestId("phonon-design-name")).toHaveValue(
    "A geändert",
  );
  // Der Dialog blieb offen (auch wenn der Fehler beim Schließen kam).
  await expect(page.getByTestId("phonon-design-dialog")).toBeVisible();
});

test("Verwerfen und schließen: ohne Speichern zu, nichts angelegt", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await typeName(page, "A geändert");
  await failNext(page, "phonon_draft_update");
  await closeButton(page).click();
  await expectProblem(page);

  await discardButton(page).click();
  await expect(page.getByTestId("phonon-design-dialog")).toHaveCount(0);
  await settle(page);
  expect(await creates(page)).toHaveLength(0);
  expect(await updates(page)).toHaveLength(1);
  // Verworfen: der Entwurf ist unverändert.
  await openDialog(page);
});

test("Tippen während des Speicherns: Speichern sperrt die Felder, sonst bleibt Getipptes stehen", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);

  // Speichern: Felder gesperrt, danach wieder frei, nichts geht verloren.
  await typeName(page, "A geändert");
  await hold(page, "phonon_draft_update");
  await page.getByTestId("phonon-design-save").click();
  await arrived(page, "phonon_draft_update");
  await expect(page.getByTestId("phonon-design-name")).toBeDisabled();
  await expect(page.getByTestId("phonon-design-prompt")).toBeDisabled();
  await expect(page.getByTestId("phonon-design-role")).toBeDisabled();
  await release(page, "phonon_draft_update");
  await expect(page.getByTestId("phonon-design-name")).toBeEnabled();
  await expect(page.getByTestId("phonon-design-name")).toHaveValue(
    "A geändert",
  );
  await expect(page.getByTestId("phonon-design-notice")).toBeVisible();

  // Erzeugen: das Speichern davor sperrt nichts; was dabei getippt wird, bleibt stehen
  // (die Antwort setzt das Formular nie) und ist ungespeichert.
  await typeName(page, "A zweiter Stand");
  await hold(page, "phonon_draft_update");
  await page.getByTestId("phonon-design-generate").click();
  await arrived(page, "phonon_draft_update", 2);
  await typeName(page, "A während getippt");
  await release(page, "phonon_draft_update");
  await expect(page.getByTestId("phonon-design-candidate-2")).toBeVisible();
  await settle(page);
  await expect(page.getByTestId("phonon-design-name")).toHaveValue(
    "A während getippt",
  );
  await expect(page.getByText("Ungespeicherte Änderungen")).toBeVisible();
  const patches = (await updates(page)).map(
    ([, a]) => (a?.patch as { name: string }).name,
  );
  expect(patches).toEqual(["A geändert", "A zweiter Stand"]);
});

test("Schließen während bestätigtem Löschen: der Entwurf wird weder gespeichert noch neu angelegt", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await typeName(page, "A geändert");
  await hold(page, "phonon_draft_delete");
  await page.getByTestId("phonon-design-delete").click();
  await page.getByTestId("phonon-design-delete-confirm").click();
  await arrived(page, "phonon_draft_delete");

  await closeButton(page).click();
  await expect(page.getByTestId("phonon-design-dialog")).toHaveCount(0);
  await release(page, "phonon_draft_delete");
  await settle(page);

  expect(await updates(page)).toHaveLength(0);
  expect(await creates(page)).toHaveLength(0);
  expect(await count(page, "phonon_draft_delete")).toBe(1);

  // Wieder offen: A ist weg.
  await page.getByTestId("phonon-design-button").click();
  await expect(page.getByTestId("phonon-design-name")).toHaveValue("Entwurf B");
  await draftSelect(page).click();
  await expect(page.getByRole("option", { name: "Entwurf A" })).toHaveCount(0);
});

test("Löschen scheitert: der Entwurf ist wieder normal speicherbar", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await failNext(page, "phonon_draft_delete");
  await page.getByTestId("phonon-design-delete").click();
  await page.getByTestId("phonon-design-delete-confirm").click();
  await expect(page.getByTestId("phonon-design-error")).toContainText(
    "Speichern fehlgeschlagen.",
  );
  await expect(page.getByTestId("phonon-design-name")).toHaveValue("Entwurf A");

  await typeName(page, "A neu");
  await page.getByTestId("phonon-design-save").click();
  await expect(page.getByTestId("phonon-design-notice")).toContainText(
    "Entwurf „A neu“ gespeichert.",
  );
  expect((await updates(page)).map(([, a]) => a?.id)).toEqual(["dA"]);
  expect(await creates(page)).toHaveLength(0);
});

test("Löschen scheitert nach Schließen und Öffnen: der Entwurf kehrt zurück und lässt sich speichern", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await hold(page, "phonon_draft_delete");
  await page.getByTestId("phonon-design-delete").click();
  await page.getByTestId("phonon-design-delete-confirm").click();
  await arrived(page, "phonon_draft_delete");
  await closeDialog(page);

  // Solange der Befehl läuft, ist A ausgeblendet; B ist aktiv.
  await page.getByTestId("phonon-design-button").click();
  await expect(page.getByTestId("phonon-design-name")).toHaveValue("Entwurf B");
  await failNext(page, "phonon_draft_delete");
  await release(page, "phonon_draft_delete");
  await settle(page);

  await switchToA(page);
  await typeName(page, "A neu");
  await page.getByTestId("phonon-design-save").click();
  await expect(page.getByTestId("phonon-design-notice")).toContainText(
    "Entwurf „A neu“ gespeichert.",
  );
  expect((await updates(page)).map(([, a]) => a?.id)).toEqual(["dA"]);
  expect(await creates(page)).toHaveLength(0);
});

test("Abbrechen beim Speichern (Erzeugen): kein Gradium-Auftrag, Sperre frei", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await typeName(page, "A geändert");
  await hold(page, "phonon_draft_update");
  await page.getByTestId("phonon-design-generate").click();
  await arrived(page, "phonon_draft_update");
  await page.getByTestId("phonon-design-cancel").click();
  await release(page, "phonon_draft_update");
  await settle(page);

  expect(
    (await callsStarting(page, "phonon_design_")).map(([name]) => name),
  ).toEqual(["phonon_design_cancel"]);
  await expect(page.getByTestId("phonon-design-generate")).toBeEnabled();
  await expectDraftLocked(page, false);
  await expect(page.getByTestId("phonon-design-error")).toHaveCount(0);
});

test("Abbrechen beim Speichern (Übernehmen): kein Gradium-Auftrag, Sperre frei", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await typeName(page, "A geändert");
  await page.getByTestId("phonon-design-adopt-1").click();
  await hold(page, "phonon_draft_update");
  await page.getByTestId("phonon-design-adopt-confirm").click();
  await arrived(page, "phonon_draft_update");
  await page
    .getByTestId("phonon-design-adopt-ask")
    .getByRole("button", { name: "Abbrechen" })
    .click();
  await release(page, "phonon_draft_update");
  await settle(page);

  expect(
    (await callsStarting(page, "phonon_design_")).map(([name]) => name),
  ).toEqual(["phonon_design_cancel"]);
  await expectDraftLocked(page, false);
  await expect(page.getByTestId("phonon-design-adopt-1")).toBeEnabled();
});

test("Auswahl A, B, A: eine alte Wiedergabe von A spielt nach der Rückkehr nicht", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await hold(page, "phonon_draft_version_path");
  await page.getByRole("button", { name: "Anhören: Version 1" }).click();
  await arrived(page, "phonon_draft_version_path");

  await switchToB(page);
  await switchToA(page);
  await release(page, "phonon_draft_version_path");
  await settle(page);

  expect(await count(page, "tts_provider_preview")).toBe(0);
  // Und es geht wieder: ein neuer Klick spielt.
  await page.getByRole("button", { name: "Anhören: Version 1" }).click();
  await expect.poll(() => count(page, "tts_provider_preview")).toBe(1);
});

test("Auswahl A, B, A: eine alte Kandidaten-Wiedergabe von A spielt nach der Rückkehr nicht", async ({
  page,
}) => {
  await setup(page);
  await openDesigner(page);
  await hold(page, "phonon_draft_candidate_audio");
  await page.getByRole("button", { name: "Anhören: Kandidat 1" }).click();
  await arrived(page, "phonon_draft_candidate_audio");

  await switchToB(page);
  await switchToA(page);
  await release(page, "phonon_draft_candidate_audio");
  await settle(page);
  expect(await plays(page)).toEqual([]);
});
