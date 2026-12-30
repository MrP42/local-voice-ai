import { test, expect, type Page } from "@playwright/test";
import { diagnoseAn, geheZu, oeffneModellwahl, oeffneProfilmenue } from "./profilmenue";

// Suite-Rahmen nach ADR-0027 (Variante A): schlanke Fussleiste (24 px) mit
// Telefon, Mikrofon als Symbol und Speicher-Saeulen; Titelleiste nur mit
// Navigation, App und Fensterknoepfen; Profilkreis unten links mit Menue
// (Kontingent, Benachrichtigungen, Modelle, Integrationen, Einstellungen, Hilfe).
// Schreibt Abnahmebilder nach LVA_SHOTS (Standard test-results/shell).
const SHOTS = process.env.LVA_SHOTS ?? "test-results/shell";

async function setup(page: Page, theme: "light" | "dark") {
  page.on("pageerror", (error) => {
    throw error;
  });
  await page.addInitScript((THEME) => {
    const callbacks = new Map<number, unknown>();
    const listeners = new Map<number, { event: string; handler: number }>();
    let callback = 0;
    const calls: [string, unknown][] = [];
    (window as unknown as { __calls: typeof calls }).__calls = calls;
    const updateState = window as unknown as {
      __LV_REC?: boolean;
      __LV_ONLINE?: boolean;
      __LV_ONLINE_VERSION?: string;
      __LV_INSTALL_FAIL?: boolean; __LV_CLOSE_HAENGT?: boolean;
      __LV_DOWNLOAD_FAIL?: boolean;
      /** Freigabe: Fehler, keine Antwort oder erst auf `__antworte()`. */
      __LV_ABORT?: "fehler" | "stumm" | "spaet";
      __antworte?: () => void;
      __LV_UPDATED?: string;
      __LV_SIGNATUR?: string;
      __LV_ONLINE_NOTES?: string;
      __lvEmit: (event: string, payload: unknown) => void;
    };
    updateState.__lvEmit = (event, payload) => {
      for (const [id, entry] of listeners) {
        if (entry.event === event) {
          (callbacks.get(entry.handler) as (value: unknown) => void)?.({ event, id, payload });
        }
      }
    };
    // Die Sperre wie `Gate` in update_gate.rs, je Versuch eine Kennung. Sie übersteht wie der Kern
    // ein Neuladen der Seite. `kern` spricht auch für ein zweites Fenster.
    type Tor = { zuletzt: number; inst: { versuch: number; version: string; bestaetigt: boolean } | null };
    const tor = {
      lies: (): Tor => JSON.parse(sessionStorage.getItem("test.tor") ?? '{"zuletzt":0,"inst":null}'),
      setze: (neu: Partial<Tor>) => {
        sessionStorage.setItem("test.tor", JSON.stringify({ ...tor.lies(), ...neu }));
        updateState.__lvEmit("lv-update-gate", kern.status());
      },
    };
    const kern = {
      status: () => {
        const { inst } = tor.lies();
        return { belegt: !!inst || (updateState.__LV_REC ?? false), installation: !!inst, reserviert: inst && !inst.bestaetigt ? inst.versuch : undefined };
      },
      /** Beginn einer Aufnahme: `false`, solange die Sperre besteht. */
      aufnahme: () => !tor.lies().inst,
      begin: (version: string) => {
        if (updateState.__LV_REC) throw { code: "belegt", grund: "Diktat" };
        const { zuletzt, inst } = tor.lies();
        if (inst) throw { code: "update_laeuft" };
        tor.setze({ zuletzt: zuletzt + 1, inst: { versuch: zuletzt + 1, version, bestaetigt: false } });
        return zuletzt + 1;
      },
      bestaetigen: (versuch: number, version: string) => {
        const { inst } = tor.lies();
        if (inst?.versuch !== versuch || inst.version !== version || inst.bestaetigt) throw "update_sperre";
        tor.setze({ inst: { ...inst, bestaetigt: true } });
      },
      aufgeben: (versuch: number) => {
        const { inst } = tor.lies();
        if (inst && inst.versuch !== versuch) throw { code: "anderer_versuch" };
        if (inst?.bestaetigt) throw { code: "update_laeuft" };
        tor.setze({ inst: null });
      },
      /** Ende des Installers oder Ablauf der zehn Minuten. */
      frei: () => tor.setze({ inst: null }),
    };
    Object.assign(window, { __kern: kern });
    const settings: Record<string, unknown> = {
      onboarding_completed: true,
      app_language: "de",
      theme: THEME,
      show_whats_new_on_update: false,
      debug_mode: false,
      selected_model: "",
      memory_guard_enabled: true,
      memory_guard_percent: 90,
      bindings: {
        transcribe: { id: "transcribe", name: "Diktat", description: "", current_binding: "Ctrl+Space", default_binding: "Ctrl+Space" },
      },
      post_process_providers: [],
      post_process_prompts: [],
      custom_words: [],
      post_process_models: {},
      post_process_api_keys: {},
      llm_connections: [{ id: "local", kind: "local", label: "In der App", base_url: "http://127.0.0.1:0/v1", enabled: true }],
      llm_models: [{ id: "local:llm-qwen3-4b-q4", connection_id: "local", remote_id: "llm-qwen3-4b-q4", label: "Qwen3 4B", enabled: true, tags: [] }],
      llm_active_model_id: "local:llm-qwen3-4b-q4",
      push_to_talk: true,
    };
    Object.assign(window, {
      __TAURI_OS_PLUGIN_INTERNALS__: { platform: "windows", os_type: "windows", family: "windows", arch: "x86_64", version: "10.0.26200", eol: "\r\n" },
      __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: () => {} },
      __TAURI_INTERNALS__: {
        metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
        transformCallback: (fn: unknown) => { callbacks.set(++callback, fn); return callback; },
        unregisterCallback: (id: number) => callbacks.delete(id),
        convertFileSrc: (path: string) => path,
        invoke: async (cmd: string, args?: Record<string, unknown>) => {
          if (cmd.startsWith("change_memory_guard") || cmd === "release_memory") calls.push([cmd, args]);
          if (cmd === "change_memory_guard_enabled_setting") { settings.memory_guard_enabled = args?.enabled; return null; }
          if (cmd === "change_memory_guard_percent_setting") { settings.memory_guard_percent = args?.percent; return null; }
          if (cmd === "release_memory") return 1280;
          if (cmd === "get_app_settings" || cmd === "get_default_settings") return { ...settings, update_checks_enabled: updateState.__LV_ONLINE ?? false };
          if (cmd === "plugin:os|locale") return "de-DE";
          if (cmd === "plugin:app|version") return "0.21.30";
          if (cmd === "local_update_check") {
            const found = (window as unknown as { __LV_UPDATE?: Record<string, unknown> }).__LV_UPDATE;
            const version = localStorage.getItem("test.localVersion");
            return found ? version ? { ...found, version, notes: "- Neuer" } : found : null;
          }
          if (cmd.includes("permission")) return true;
          if (cmd === "plugin:event|listen") {
            const id = ++callback;
            listeners.set(id, { event: args?.event as string, handler: args?.handler as number });
            return id;
          }
          if (cmd === "plugin:event|unlisten") { listeners.delete(args?.eventId as number); return null; }
          if (cmd === "update_gate_status") {
            // `test.status`: abgefragte Kennungen; `test.status_stumm`: der Kern antwortet nicht.
            sessionStorage.setItem("test.status", `${sessionStorage.getItem("test.status") ?? ""}${kern.status().reserviert ?? 0},`);
            if (sessionStorage.getItem("test.status_stumm")) return new Promise(() => {});
            return kern.status();
          }
          if (cmd === "update_verlauf") return { spaeter: JSON.parse(localStorage.getItem("test.update_spaeter") ?? "null"), aktualisiert_auf: updateState.__LV_UPDATED ?? null };
          if (cmd === "update_spaeter") {
            localStorage.setItem("test.update_spaeter", JSON.stringify(args));
            return null;
          }
          if (cmd === "update_install_begin") {
            calls.push([cmd, args]);
            return kern.begin(args?.version as string);
          }
          if (cmd === "update_install_abort") {
            calls.push([cmd, args]);
            if (updateState.__LV_ABORT === "fehler") throw { code: "nicht_verfuegbar" };
            if (updateState.__LV_ABORT === "stumm") return new Promise(() => {});
            kern.aufgeben(args?.versuch as number);
            if (updateState.__LV_ABORT === "spaet") return new Promise((antwort) => { updateState.__antworte = () => antwort(null); });
            return null;
          }
          if (cmd === "plugin:process|restart") { calls.push([cmd, args]); return null; }
          if (cmd === "plugin:updater|check") {
            calls.push([cmd, args]);
            return updateState.__LV_ONLINE_VERSION ? { rid: 1, currentVersion: "0.21.30", version: updateState.__LV_ONLINE_VERSION, body: updateState.__LV_ONLINE_NOTES ?? "- Synthetische Aenderung", rawJson: {} } : null;
          }
          if (cmd === "update_angebot") return updateState.__LV_SIGNATUR ?? "sig-1";
          if (cmd === "update_download") {
            calls.push([cmd, args]);
            if (args?.angebot !== (updateState.__LV_SIGNATUR ?? "sig-1")) throw "update_angebot";
            if (updateState.__LV_DOWNLOAD_FAIL) throw "update_download";
            (window as unknown as { __lvEmit: (event: string, payload: unknown) => void }).__lvEmit("lv-update-progress", { geladen: 10, gesamt: 10 });
            return 2;
          }
          // Wie im Kern: bestätigen, installieren und danach in jedem Fall die Sperre lösen.
          if (cmd === "update_install_run") {
            calls.push([cmd, args]);
            kern.bestaetigen(args?.versuch as number, args?.version as string);
            try {
              if (updateState.__LV_INSTALL_FAIL) throw "update_install";
            } finally {
              kern.frei();
            }
            return null;
          }
          if (cmd === "plugin:resources|close" && updateState.__LV_CLOSE_HAENGT) return new Promise(() => {});
          if (cmd === "get_selected_model") return "";
          if (cmd === "meetings_is_recording" || cmd === "is_recording")
            return (window as unknown as { __LV_REC?: boolean }).__LV_REC ?? false;
          if (cmd === "local_update_install") { calls.push([cmd, args]); return null; }
          if (cmd === "tts_server_status") return { phase: "stopped", owns_server: false, message: null, server_up: false };
          if (cmd === "compliance_status")
            return { level: "green", profile: "eu", active_model: "Qwen3 4B", active: null, checks: [], plaintext_keys: 0 };
          if (cmd === "llm_local_status") return { phase: "ready", model_id: "llm-qwen3-4b-q4", backend: "vulkan", port: 18477, message: null };
          if (cmd === "system_memory")
            return { ram_total_mb: 32403, ram_used_mb: 20172, app_ram_mb: 6451, app_gpu_mb: 2200, gpus: [
              { name: "RTX 4070", budget_mb: 12288, used_mb: 5940, dedicated_mb: 12288, shared: false },
            ] };
          if (["tts_list_voices", "tts_list_voice_infos", "llm_ps", "tts_reading_list", "pages_list", "page_files", "tts_list_downloads", "llm_local_list"].includes(cmd)) return [];
          if (cmd.includes("history") || cmd.includes("models") || cmd.includes("devices") || cmd === "meetings_list") return [];
          // Listen liefert der Kern immer als Liste, nie null (lva#1259).
          if (cmd === "tts_list_voices" || cmd === "library_trash_list" || cmd === "library_backup_list")
            return [];
          if (cmd === "get_custom_sounds") return { start: false, stop: false };
          return null;
        },
      },
    });
  }, theme);
}

/** Lässt die Sperre im Kern eine Aufnahme zu? */
const aufnahmeMoeglich = (page: Page) =>
  page.evaluate(() => (window as unknown as { __kern: { aufnahme: () => boolean } }).__kern.aufnahme());

const callsOf = (page: Page) =>
  page.evaluate(() => (window as unknown as { __calls: [string, unknown][] }).__calls);

test("Fussleiste: 24 px, Modelle des Moduls links, Version ganz rechts", async ({ page }) => {
  await setup(page, "light");
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  // lva#394: Start ist der Chat (Antwortmodell im Chatkopf); die Fußleiste mit
  // Sprach- und KI-Modell zeigt eine Seite ohne eigene Modellwahl, z. B. Verlauf.
  await page
    .getByRole("navigation", { name: "Hauptnavigation" })
    .getByRole("button", { name: "Verlauf", exact: true })
    .click();
  const bar = page.locator(".lv-statusbar");
  expect((await bar.boundingBox())!.height).toBe(24);
  expect(await bar.evaluate((el) => getComputedStyle(el).fontSize)).toBe("12px");
  for (const b of await bar.locator("button.lv-status-btn").all())
    expect((await b.boundingBox())!.height).toBe(22);

  // Patrick 02.11. (löst ADR-0027 E7 ab): die Modelle des geöffneten Moduls
  // stehen links unten. Patrick 05.11. (#281): die Version immer ganz rechts.
  await expect(bar.getByTestId("fuss-modelle")).toHaveAttribute("data-modul", "history");
  await expect(bar.locator("[data-llm-selector]")).toHaveCount(1);
  await expect(bar.locator("[data-model-status]")).toHaveCount(1);
  const version = bar.getByTestId("footer-version");
  await expect(version).toHaveText("v0.21.30");
  await expect(version).toHaveAccessibleName("v0.21.30, Nach Updates suchen");
  await expect(version).toHaveAttribute("title", "Nach Updates suchen");
  const barBox = (await bar.boundingBox())!;
  const versionBox = (await version.boundingBox())!;
  expect(barBox.x + barBox.width - (versionBox.x + versionBox.width)).toBeLessThan(16);

  // Mikrofon: nur Symbol und Pfeil, Name im Tooltip
  const mic = bar.locator("[data-mic-selector]");
  await expect(mic).toHaveAttribute("aria-label", /Mikrofon: Systemvorgabe/);
  await expect(mic).toHaveText("");

  // Codex 01.11.: rechts Mikrofon und Telefon; Speicher/GPU und Fish-Server
  // nur als bewusst eingeschaltete Diagnose, einklappbar. Das Schild steht
  // immer da, ganz rechts vor der Version (Patrick 08.11.2026).
  await expect(bar.locator("[data-resource-meter]")).toHaveCount(0);
  await expect(bar.locator("[data-compliance-shield]")).toBeVisible();
  await expect(bar.locator("[data-fish-server]")).toHaveCount(0);
  await expect(bar.getByTestId("statusbar-diagnose")).toHaveCount(0);
  const x = async (sel: string) => (await bar.locator(sel).first().boundingBox())!.x;
  expect(await x("[data-mic-selector]")).toBeLessThan(await x(".lv-call-group"));
  // Patrick 08.11.2026: Schild ganz rechts, nach dem Telefon und direkt vor der Version.
  expect(await x(".lv-call-group")).toBeLessThan(await x("[data-compliance-shield]"));
  expect(await x("[data-compliance-shield]")).toBeLessThan(versionBox.x);

  // Profilmenü ▸ Hilfe ▸ Diagnose: Knopf erscheint, ausgeklappt mit Speicher
  await oeffneProfilmenue(page);
  const menue = page.locator(".wai-konto-menue");
  await menue.getByRole("button", { name: "Hilfe", exact: true }).click();
  const schalter = menue.locator('[data-profilmenue="diagnose"]');
  await schalter.click();
  await expect(schalter).toHaveAttribute("aria-pressed", "true");
  await page.keyboard.press("Escape");
  const diagnose = bar.getByTestId("statusbar-diagnose");
  await expect(diagnose).toHaveAttribute("aria-expanded", "true");
  await expect(bar.locator("[data-resource-meter]")).toBeVisible();
  // Einklappen behält nur den Knopf
  await diagnose.click();
  await expect(diagnose).toHaveAttribute("aria-expanded", "false");
  await expect(bar.locator("[data-resource-meter]")).toHaveCount(0);
  await expect(bar.locator("[data-compliance-shield]")).toBeVisible();
  await expect(bar.locator("[data-fish-server]")).toHaveCount(0);
  // Eingeklappt bleibt eingeklappt (auch nach Neustart), Ausklappen holt alles zurück
  await page.reload();
  await expect(bar.getByTestId("statusbar-diagnose")).toHaveAttribute("aria-expanded", "false");
  await expect(bar.locator("[data-resource-meter]")).toHaveCount(0);
  await bar.getByTestId("statusbar-diagnose").click();
  await expect(bar.locator("[data-resource-meter]")).toBeVisible();
  await expect(bar.locator("[data-compliance-shield]")).toBeVisible();
  // Abschalten im Menü entfernt auch den Knopf
  await oeffneProfilmenue(page);
  await menue.getByRole("button", { name: "Hilfe", exact: true }).click();
  await menue.locator('[data-profilmenue="diagnose"]').click();
  await page.keyboard.press("Escape");
  await expect(bar.getByTestId("statusbar-diagnose")).toHaveCount(0);
  await expect(bar.locator("[data-resource-meter]")).toHaveCount(0);
});

test("Fußleiste ▸ Modelle: Rollen-Tooltips und Modellwahl", async ({ page }) => {
  await setup(page, "light");
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  // lva#394: Start ist der Chat (Antwortmodell im Chatkopf); die Fußleiste mit
  // Sprach- und KI-Modell zeigt eine Seite ohne eigene Modellwahl, z. B. Verlauf.
  await page
    .getByRole("navigation", { name: "Hauptnavigation" })
    .getByRole("button", { name: "Verlauf", exact: true })
    .click();
  await oeffneModellwahl(page);
  const modelle = page.getByTestId("fuss-modelle");
  await modelle.locator("[data-model-status]").hover();
  const tip = page.getByRole("tooltip");
  await expect(tip.locator("strong")).toHaveText("Spracherkennung");
  await expect(tip).toContainText("Wandelt Gesprochenes in Text um");
  await modelle.locator("[data-llm-selector]").hover();
  await expect(page.getByRole("tooltip").locator("strong")).toHaveText("KI-Modell");
  await expect(page.getByRole("tooltip")).toContainText("Qwen3 4B");
});

test("Speicher-Popover: Verteilung, freigeben, Speicherschutz", async ({ page }) => {
  await setup(page, "light");
  await diagnoseAn(page);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const meter = page.locator("[data-resource-meter]");
  await expect(meter.locator(".lv-meter__bar")).toHaveCount(2);
  // Schutzgrenze als Linie nur an der RAM-Saeule, bei 90 %
  await expect(meter.locator("[data-meter-col=ram] .lv-meter__limit")).toHaveCount(1);
  await expect(meter.locator("[data-meter-col=gpu] .lv-meter__limit")).toHaveCount(0);
  await meter.click();
  const pop = page.locator("[data-memory-popover]");
  await expect(pop).toContainText("Arbeitsspeicher");
  await expect(pop).toContainText("19,7 von 31,6 GB (62 %)");
  await expect(pop).toContainText("Grafikspeicher");
  await expect(pop).toContainText("RTX 4070 · Treiberbudget");
  await expect(pop).toContainText("Die App lädt kein Modell, das die Grenze überschreiten würde, und entlädt vorher ungenutzte.");
  await expect(pop.locator("[data-memory-guard-switch]")).toBeChecked();
  await expect(pop.locator("[data-memory-guard-slider]")).toHaveAttribute("min", "60");
  await expect(pop.locator("[data-memory-guard-warning]")).toHaveCount(0);
  await page.screenshot({ path: `${SHOTS}/light-1440-speicher.png`, animations: "disabled" });

  await pop.locator("[data-release-memory]").click();
  await expect(pop).toContainText("1280 MB freigegeben");
  expect((await callsOf(page)).some(([c]) => c === "release_memory")).toBe(true);

  await pop.locator("[data-memory-guard-switch]").uncheck();
  await expect(pop.locator("[data-memory-guard-warning]")).toContainText(
    "Ohne Speicherschutz können große Modelle den Arbeitsspeicher füllen. Der PC kann dann stocken, einfrieren oder Programme beenden.",
  );
  expect(await callsOf(page)).toContainEqual(["change_memory_guard_enabled_setting", { enabled: false }]);
  await expect(meter.locator(".lv-meter__limit")).toHaveCount(0);
});

test("Titelleiste ohne Werkzeuge, Profilmenü unten links (ADR-0027)", async ({ page }) => {
  await setup(page, "light");
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const bar = page.locator(".lv-titlebar");
  await expect(bar.locator(".lv-titlebar__name")).toHaveText("Local Voice AI");
  expect(await bar.innerText()).not.toMatch(/WAI/);
  // E3: keine Suche, Glocke, Hilfe, Zahnrad, Profil, Rückgängig in der Titelleiste
  await expect(bar.getByRole("searchbox")).toHaveCount(0);
  await expect(bar.getByRole("button", { name: /Benachrichtigungen|Hilfe|Einstellungen|Profil|Rückgängig/ })).toHaveCount(0);

  // E1: Profilkreis unten in der Navigation
  const nav = page.getByRole("navigation", { name: "Hauptnavigation" });
  const kreis = nav.getByRole("button", { name: /^Profil:/ });
  const navBox = (await nav.boundingBox())!;
  const kreisBox = (await kreis.boundingBox())!;
  expect(kreisBox.y + kreisBox.height).toBeGreaterThan(navBox.y + navBox.height - 60);
  // Modelle, Integrationen, Einstellungen sind keine Navigationseinträge mehr
  for (const name of ["Modelle", "Integrationen", "Einstellungen"])
    await expect(nav.getByRole("button", { name, exact: true })).toHaveCount(0);

  // E2: Menü mit festen Einträgen
  await oeffneProfilmenue(page);
  const menue = page.locator(".wai-konto-menue");
  await expect(menue).toContainText("Lokales Profil");
  for (const name of ["Benachrichtigungen", "Modelle", "Integrationen", "Einstellungen", "Hilfe"])
    await expect(menue.getByRole("button", { name, exact: true })).toBeVisible();
  await page.screenshot({ path: `${SHOTS}/light-1440-profilmenue.png`, animations: "disabled" });

  // Benachrichtigungen: Unterebene mit Zurück
  await menue.getByRole("button", { name: "Benachrichtigungen", exact: true }).click();
  await expect(menue).toContainText("Keine Benachrichtigungen");
  await menue.getByRole("button", { name: "Zurück", exact: true }).click();

  // Hilfe ▸ Über
  await menue.getByRole("button", { name: "Hilfe", exact: true }).click();
  await expect(menue.getByRole("button", { name: "Hilfe zu dieser Seite", exact: true })).toBeVisible();
  await page.screenshot({ path: `${SHOTS}/light-1440-profilmenue-hilfe.png`, animations: "disabled" });
  await menue.getByRole("button", { name: "Über Local Voice AI", exact: true }).click();
  const about = page.getByRole("dialog");
  await expect(about).toContainText("WAI Local Voice AI");
  await expect(about).toContainText("Version 0.21.30");
  await page.keyboard.press("Escape");

  // Einstellungen über das Menü, dann Strg+, von überall
  await oeffneProfilmenue(page);
  await page.locator(".wai-konto-menue").getByRole("button", { name: "Einstellungen", exact: true }).click();
  await expect(page.locator("#page-title")).toHaveText("Einstellungen");
  await nav.getByRole("button", { name: "Verlauf", exact: true }).click();
  await expect(page.locator("#page-title")).toHaveText("Verlauf");
  const isMac = await page.evaluate(() => /Mac|iPhone|iPad/.test(navigator.platform));
  await page.keyboard.press(isMac ? "Meta+," : "Control+,");
  await expect(page.locator("#page-title")).toHaveText("Einstellungen");
});

test("Modulwerkzeuge in der Titelleiste: ⓘ nur Kurzbeschreibung, Suche je Modul, kein Hilfe-Knopf", async ({ page }) => {
  await setup(page, "light");
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const nav = page.getByRole("navigation", { name: "Hauptnavigation" });
  const isMac = await page.evaluate(() => /Mac|iPhone|iPad/.test(navigator.platform));

  // Verlauf: Suche an, Strg+K springt hinein
  await nav.getByRole("button", { name: "Verlauf", exact: true }).click();
  // Keine Titelzeile im Modul (Patrick 02.11.): ⓘ und Suche stehen in der
  // Titelleiste, der Name nur noch unsichtbar als h1 und in der Navigation.
  const kopf = page.locator(".lv-titlebar .page-shell__head");
  await expect(kopf).toBeVisible();
  await expect(page.locator("#page-title")).toHaveText("Verlauf");
  await expect(page.locator("#page-title")).toHaveClass(/sr-only/);
  await expect(page.locator(".page-shell__description")).toHaveCount(0);
  // Titel-ⓘ: nur die Kurzbeschreibung, als Beschreibung am Knopf verknüpft
  const info = kopf.getByTestId("page-info");
  await info.hover();
  const tip = page.getByRole("tooltip");
  await expect(tip).toHaveText("Texte wiederfinden, kopieren und Aufnahmen anhören.");
  await expect(info).toHaveAccessibleDescription("Texte wiederfinden, kopieren und Aufnahmen anhören.");
  await expect(tip.locator("a, button")).toHaveCount(0);
  await page.keyboard.press(isMac ? "Meta+k" : "Control+k");
  await expect(kopf.getByRole("searchbox")).toBeFocused();
  // E4: kein Hilfe-Knopf auf der Seite, F1 öffnet die Seitenhilfe
  await expect(page.getByRole("button", { name: "Hilfe zu dieser Seite" })).toHaveCount(0);
  await page.keyboard.press("F1");
  await expect(page.locator(".lv-helpdock__panel")).toBeVisible();
  await page.screenshot({ path: `${SHOTS}/light-1440-verlauf-suche-hilfe.png`, animations: "disabled" });
  await page.keyboard.press("F1");
  await expect(page.locator(".lv-helpdock__panel")).toHaveCount(0);

  // Vorlesen: Suche aus, kein Strg+K-Feld
  await nav.getByRole("button", { name: "Vorlesen", exact: true }).click();
  await expect(page.locator("#page-title")).toHaveText("Vorlesen");
  await expect(page.locator(".page-shell__head").getByRole("searchbox")).toHaveCount(0);
});

test("Keine Titelzeile im Modul: Inhalt beginnt direkt unter der Titelleiste", async ({ page }) => {
  await setup(page, "light");
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const nav = page.getByRole("navigation", { name: "Hauptnavigation" });
  for (const label of ["Verlauf", "Gespräche", "Vorlesen", "Bibliothek"]) {
    await nav.getByRole("button", { name: label, exact: true }).click();
    const titel = page.getByRole("heading", { level: 1, name: label, exact: true });
    await expect(titel).toHaveCount(1);
    // Nur für Screenreader: 1 px, ohne eigene Zeile.
    const box = (await titel.boundingBox())!;
    expect(box.height).toBeLessThanOrEqual(1);
    // Im Inhalt steht keine Werkzeugzeile mehr; sie liegt in der Titelleiste.
    await expect(page.locator(".lv-content .page-shell__head")).toHaveCount(0);
  }
});

for (const theme of ["dark", "light"] as const) {
  test(`Abnahmebild Rahmen (${theme})`, async ({ page }) => {
    await setup(page, theme);
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto("/");
    // Standard (Codex 01.11.): Statusleiste nur Mikrofon und Telefon.
    await page.screenshot({ path: `${SHOTS}/${theme}-1440-rahmen.png`, animations: "disabled" });
    // Modelle je Modul stehen links in der Fußleiste (Patrick 02.11.).
    await oeffneModellwahl(page);
    const leiste = (await page.locator(".lv-statusbar").boundingBox())!;
    for (const knopf of await page.getByTestId("fuss-modelle").locator("button.lv-status-btn").all()) {
      const b = (await knopf.boundingBox())!;
      expect(b.y).toBeGreaterThanOrEqual(leiste.y - 1);
      expect(b.y + b.height).toBeLessThanOrEqual(leiste.y + leiste.height + 1);
    }
    await page.screenshot({ path: `${SHOTS}/${theme}-1440-fussleiste-modelle.png`, animations: "disabled" });
    await page.getByRole("navigation", { name: "Hauptnavigation" }).getByRole("button", { name: "Vorlesen", exact: true }).click();
    await expect(page.locator("#page-title")).toHaveText("Vorlesen");
    await page.screenshot({ path: `${SHOTS}/${theme}-1440-vorlesen.png`, animations: "disabled" });
    await page.getByRole("navigation", { name: "Hauptnavigation" }).getByRole("button", { name: "Start", exact: true }).click();
    await page.setViewportSize({ width: 390, height: 844 });
    // Auch schmal: Version sichtbar ganz rechts, auf der Höhe der einzeiligen Leiste.
    const schmal = (await page.locator(".lv-statusbar").boundingBox())!;
    const v = (await page.locator(".lv-statusbar").getByTestId("footer-version").boundingBox())!;
    expect(v.y).toBeGreaterThanOrEqual(schmal.y - 1);
    expect(v.y + v.height).toBeLessThanOrEqual(schmal.y + schmal.height + 1);
    expect(v.x + v.width).toBeLessThanOrEqual(390);
    expect(v.x + v.width).toBeGreaterThan(390 - 16);
    await page.screenshot({ path: `${SHOTS}/${theme}-390-rahmen.png`, animations: "disabled" });
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    expect(overflow).toBeLessThanOrEqual(0);
  });
}

// Seitenhilfe: auf allen Seiten dieselbe volle Spalte ganz rechts im Dock;
// bei Vorlesen bleibt die Dateiliste, wo sie ist.
for (const theme of ["light", "dark"] as const) {
  test(`Seitenhilfe dockt rechts an (${theme})`, async ({ page }) => {
    await setup(page, theme);
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto("/");
    const nav = page.getByRole("navigation", { name: "Hauptnavigation" });
    for (const [label, id] of [["Einstellungen", "einstellungen"], ["Vorlesen", "vorlesen"], ["Gespräche", "aufnahmen"]] as const) {
      if (label === "Einstellungen") await geheZu(page, "Einstellungen");
      else await nav.getByRole("button", { name: label, exact: true }).click();
      await expect(page.locator("#page-title")).toHaveText(label);
      const dock = page.locator(".lv-helpdock");
      if (id === "vorlesen") await page.evaluate(() => localStorage.removeItem("lva.ui.tts.helpOpen"));
      // ADR-0027 E4: Hilfe nur über F1 bzw. Profilmenü ▸ Hilfe
      await page.keyboard.press("F1");
      const panel = dock.locator(".lv-helpdock__panel");
      await expect(panel).toBeVisible();
      const box = (await panel.boundingBox())!;
      expect(box.x + box.width).toBeGreaterThan(1440 - 2);
      // Die Hilfe sitzt nicht in der zentrierten Spalte
      await expect(page.locator("#workspace-content .lv-helpdock__panel")).toHaveCount(0);
      if (id === "vorlesen") await expect(page.getByTestId("tts-files")).toBeVisible();
      await page.screenshot({ path: `${SHOTS}/hilfe-${id}-${theme}.png`, animations: "disabled" });
      await page.getByRole("button", { name: "Hilfe schließen" }).click();
      await expect(panel).toHaveCount(0);
    }
  });
}

// Version in der Fußleiste (#281, Codex zu lva#282): Fokus sichtbar,
// Update-Angebot mit ↑, Touchziel ≥ 44 px. Bilder nach LVA_SHOTS.
const fussClip = async (page: Page) => {
  const b = (await page.locator(".lv-statusbar").boundingBox())!;
  const w = page.viewportSize()!.width;
  const breite = Math.min(w, 700);
  return { x: w - breite, y: Math.max(0, b.y - 8), width: breite, height: b.height + 8 };
};
const angebot = (page: Page) =>
  page.addInitScript(() => {
    (window as unknown as { __LV_UPDATE: unknown }).__LV_UPDATE = {
      version: "0.23.0", path: "C:/Updates/local-voice_0.23.0.exe", file_name: "local-voice_0.23.0.exe", notes: "- Version wieder rechts",
    };
  });

for (const theme of ["light", "dark"] as const) {
  test(`Fußleiste ▸ Version: Fokus und Update-Angebot (${theme})`, async ({ page }) => {
    await setup(page, theme);
    await angebot(page);
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto("/");
    // Das Angebot meldet sich einmal von selbst; „Später“ lässt es in der Leiste stehen.
    await page.getByRole("button", { name: "Später" }).first().click();
    const version = page.locator(".lv-statusbar").getByTestId("footer-version");
    await expect(version).toContainText("v0.21.30");
    await expect(version).toContainText("↑");
    await expect(version).toHaveAccessibleName("v0.21.30, Version 0.23.0 ist verfügbar – klicken zum Installieren");
    await expect(version).toHaveAttribute("title", "Version 0.23.0 ist verfügbar – klicken zum Installieren");
    // Hervorgehoben: Akzentschrift statt der Farbe der Nachbarknöpfe.
    const farbe = await version.evaluate((el) => getComputedStyle(el).color);
    const mikro = await page.locator(".lv-statusbar [data-mic-selector]").evaluate((el) => getComputedStyle(el).color);
    expect(farbe).not.toBe(mikro);
    await page.screenshot({ path: `${SHOTS}/version-angebot-${theme}-1440.png`, clip: await fussClip(page), animations: "disabled" });

    // Tastaturfokus: sichtbarer Rahmen um die Version.
    await page.keyboard.press("Shift");
    await version.focus();
    expect(await version.evaluate((el) => getComputedStyle(el).outlineStyle)).toBe("solid");
    await page.screenshot({ path: `${SHOTS}/version-fokus-${theme}-1440.png`, clip: await fussClip(page), animations: "disabled" });

    await page.setViewportSize({ width: 390, height: 844 });
    const v = (await version.boundingBox())!;
    expect(v.x + v.width).toBeLessThanOrEqual(390);
    await page.screenshot({ path: `${SHOTS}/version-angebot-${theme}-390.png`, clip: await fussClip(page), animations: "disabled" });
  });
}

test.describe("Fußleiste ▸ Version mit Touch", () => {
  test.use({ hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 } });
  for (const theme of ["light", "dark"] as const) {
    test(`Touchziel ≥ 44 px (${theme})`, async ({ page }) => {
      await setup(page, theme);
      await page.goto("/");
      expect(await page.evaluate(() => matchMedia("(pointer: coarse)").matches)).toBe(true);
      const version = page.locator(".lv-statusbar").getByTestId("footer-version");
      await expect(version).toHaveText("v0.21.30");
      const b = (await version.boundingBox())!;
      console.log(`touchziel ${theme} 390: ${b.width.toFixed(1)} x ${b.height.toFixed(1)} px`);
      expect(b.height).toBeGreaterThanOrEqual(44);
      expect(b.width).toBeGreaterThanOrEqual(44);
      expect(b.x + b.width).toBeLessThanOrEqual(390);
      await page.screenshot({ path: `${SHOTS}/version-touch-${theme}-390.png`, clip: await fussClip(page), animations: "disabled" });
    });
  }
});

// lva#869 (Hotfix 0.29.1): während einer Aufnahme geht das Update-Fenster nicht von selbst auf,
// und „Installieren“ startet den Installer erst, wenn die Aufnahme endet.
test("Update-Angebot: kein Fenster und keine Installation während einer Aufnahme", async ({ page }) => {
  await setup(page, "light");
  await angebot(page);
  await page.addInitScript(() => {
    (window as unknown as { __LV_REC: boolean }).__LV_REC = true;
  });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const version = page.locator(".lv-statusbar").getByTestId("footer-version");
  await expect(version).toContainText("↑");
  await expect(page.getByTestId("update-install")).toHaveCount(0);

  // Auf Wunsch öffnet es sich trotzdem; „Installieren“ wartet aber auf das Ende der Aufnahme.
  await version.click();
  await page.getByTestId("update-install").click();
  await page.waitForTimeout(1500);
  expect((await callsOf(page)).filter(([c]) => c === "local_update_install")).toHaveLength(0);
  await page.evaluate(() => {
    (window as unknown as { __LV_REC: boolean }).__LV_REC = false;
    (window as unknown as { __lvEmit: (event: string, payload: unknown) => void }).__lvEmit("lv-update-gate", { belegt: false });
  });
  await expect
    .poll(async () => (await callsOf(page)).filter(([c]) => c === "local_update_install").length, { timeout: 10_000 })
    .toBe(1);
});

test("Update H3: 30-Minuten-Pruefung, Fokusfrist und Aufwachen", async ({ page }) => {
  await setup(page, "light");
  await page.addInitScript(() => { Object.assign(window, { __LV_ONLINE: true }); });
  await page.clock.install();
  await page.goto("/");
  const checks = async () => (await callsOf(page)).filter(([c]) => c === "plugin:updater|check").length;
  await expect.poll(checks).toBe(1);
  await page.clock.runFor(29 * 60_000);
  expect(await checks()).toBe(1);
  await page.clock.runFor(60_000);
  await expect.poll(checks).toBe(2);
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  expect(await checks()).toBe(2);
  await page.clock.runFor(5 * 60_000);
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await expect.poll(checks).toBe(3);
  await page.clock.fastForward(3 * 60_000);
  await expect.poll(checks).toBe(4);
});

test("Update H3: Spaeter ueberlebt Neustart, neuere Version fragt sofort", async ({ page }) => {
  await setup(page, "light");
  await angebot(page);
  await page.clock.install();
  await page.goto("/");
  await page.getByRole("button", { name: "Später", exact: true }).first().click();
  await expect.poll(() => page.evaluate(() => !!localStorage.getItem("test.update_spaeter"))).toBe(true);
  await page.reload();
  await expect(page.getByTestId("footer-version")).toContainText("↑");
  await expect(page.getByTestId("update-install")).toHaveCount(0);
  // Manuell bleibt dieselbe Version erreichbar.
  await page.getByTestId("footer-version").click();
  await expect(page.getByTestId("update-install")).toBeVisible();
  await page.getByRole("button", { name: "Später", exact: true }).first().click();
  await page.evaluate(() => localStorage.setItem("test.localVersion", "0.24.0"));
  await page.reload();
  await expect(page.getByTestId("update-install")).toBeVisible();
  await expect(page.getByTestId("update-notes")).toContainText("Neuer");
});

test("Update H3: Aufschub endet nach vier Stunden", async ({ page }) => {
  await setup(page, "light");
  await angebot(page);
  const now = Date.now();
  await page.clock.install({ time: now });
  await page.clock.pauseAt(now + 1000);
  await page.goto("/");
  await page.getByRole("button", { name: "Später", exact: true }).first().click();
  await expect.poll(() => page.evaluate(() => !!localStorage.getItem("test.update_spaeter"))).toBe(true);
  const bis = await page.evaluate(() => JSON.parse(localStorage.getItem("test.update_spaeter")!).bis as number);
  await page.clock.setSystemTime(bis - 60_000);
  await page.reload();
  await expect(page.getByTestId("footer-version")).toContainText("↑");
  await expect(page.getByTestId("update-install")).toHaveCount(0);
  // Ohne Onlinepruefungen und ohne erneutes Laden muss allein die Frist wecken.
  // Gegenprobe: ohne Aufschub-Timer bleibt update-install auch nach der Frist aus.
  await page.clock.runFor(59_999);
  await expect(page.getByTestId("update-install")).toHaveCount(0);
  await page.clock.runFor(1);
  await expect(page.getByTestId("update-install")).toBeVisible();
});

test("Update H3: Installation wartet bei verlorenem Frei-Event hoechstens 30 Sekunden", async ({ page }) => {
  await setup(page, "light");
  await angebot(page);
  await page.addInitScript(() => { Object.assign(window, { __LV_REC: true }); });
  const now = Date.now();
  await page.clock.install({ time: now });
  await page.clock.pauseAt(now + 1000);
  await page.goto("/");
  await page.getByTestId("footer-version").click();
  await page.getByTestId("update-install").click();
  await expect.poll(async () => (await callsOf(page)).filter(([c]) => c === "update_install_begin").length).toBe(1);
  // Gegenprobe: ohne Timeout-Nachpruefung kommt hier nie local_update_install.
  await page.evaluate(() => { Object.assign(window, { __LV_REC: false }); });
  await page.clock.runFor(29_999);
  expect((await callsOf(page)).some(([c]) => c === "local_update_install")).toBe(false);
  await page.clock.runFor(1);
  await expect.poll(async () => (await callsOf(page)).filter(([c]) => c === "local_update_install").length).toBe(1);
});

test("Update H3: vorgemerktes Angebot erscheint beim Frei-Event", async ({ page }) => {
  await setup(page, "light");
  await angebot(page);
  await page.addInitScript(() => { Object.assign(window, { __LV_REC: true }); });
  await page.goto("/");
  await expect(page.getByTestId("footer-version")).toContainText("↑");
  await expect(page.getByTestId("update-install")).toHaveCount(0);
  await page.evaluate(() => {
    const state = window as unknown as { __LV_REC: boolean; __lvEmit: (event: string, payload: unknown) => void };
    state.__LV_REC = false;
    state.__lvEmit("lv-update-gate", { belegt: false });
  });
  await expect(page.getByTestId("update-install")).toBeVisible();
});

for (const fail of [false, true]) {
  test(`Update H3: Download vor Gate, begin vor install, Fehlerfreigabe ${fail}`, async ({ page }) => {
    await setup(page, "light");
    await page.addInitScript((fail) => { Object.assign(window, { __LV_ONLINE: true, __LV_ONLINE_VERSION: "0.31.0", __LV_REC: true, __LV_INSTALL_FAIL: fail }); }, fail);
    await page.goto("/");
    await expect(page.getByTestId("footer-version")).toContainText("↑");
    await page.getByTestId("footer-version").click();
    await page.getByTestId("update-install").click();
    await expect.poll(async () => (await callsOf(page)).some(([c]) => c === "update_install_begin")).toBe(true);
    expect((await callsOf(page)).some(([c]) => c === "update_install_run")).toBe(false);
    await page.evaluate(() => {
      const state = window as unknown as { __LV_REC: boolean; __lvEmit: (event: string, payload: unknown) => void };
      state.__LV_REC = false;
      state.__lvEmit("lv-update-gate", { belegt: false });
    });
    await expect.poll(async () => (await callsOf(page)).some(([c]) => c === (fail ? "update_install_abort" : "plugin:process|restart"))).toBe(true);
    const calls = (await callsOf(page)).map(([c]) => c);
    expect(calls.indexOf("update_download")).toBeLessThan(calls.indexOf("update_install_begin"));
    expect(calls.lastIndexOf("update_install_begin")).toBeLessThan(calls.indexOf("update_install_run"));
    // Bestätigen, Installieren und Lösen der Sperre ist ein einziger Kernaufruf (lva#1375).
    expect((await callsOf(page)).filter(([c]) => c === "update_install_run")).toEqual([
      ["update_install_run", { rid: 1, paket: 2, versuch: 1, version: "0.31.0" }],
    ]);
    expect(calls.filter((c) => c.startsWith("plugin:updater|") && c !== "plugin:updater|check")).toEqual([]);
    expect(calls.includes("plugin:process|restart")).toBe(!fail);
    if (fail) await expect.poll(() => aufnahmeMoeglich(page)).toBe(true);
  });
}

// 29.11.2026: Fenster per Klick auf die Version geöffnet (nicht automatisch gefragt), Gate frei.
// Der erste Klick auf „Jetzt installieren“ schloss das Fenster, die automatische Nachfrage
// öffnete es sofort wieder. Ein Doppelklick darf nur eine Installation starten.
test("Update: Jetzt installieren schließt das Fenster beim ersten Klick, Doppelklick ohne Folgen", async ({ page }) => {
  await setup(page, "light");
  await page.addInitScript(() => { Object.assign(window, { __LV_ONLINE: true, __LV_ONLINE_VERSION: "0.31.0", __LV_REC: true }); });
  await page.goto("/");
  const version = page.getByTestId("footer-version");
  await expect(version).toContainText("↑");
  await expect(page.getByTestId("update-install")).toHaveCount(0);
  await version.click();
  await expect(page.getByTestId("update-install")).toBeVisible();
  await page.evaluate(() => {
    const state = window as unknown as { __LV_REC: boolean; __lvEmit: (event: string, payload: unknown) => void };
    state.__LV_REC = false;
    state.__lvEmit("lv-update-gate", { belegt: false });
  });
  await page.waitForTimeout(300);
  await page.getByTestId("update-install").dblclick();
  await expect(page.getByTestId("update-install")).toHaveCount(0);
  await expect.poll(async () => (await callsOf(page)).some(([c]) => c === "plugin:process|restart")).toBe(true);
  await page.waitForTimeout(500);
  await expect(page.getByTestId("update-install")).toHaveCount(0);
  const calls = (await callsOf(page)).map(([c]) => c);
  expect(calls.filter((c) => c === "update_download")).toHaveLength(1);
  expect(calls.filter((c) => c === "update_install_run")).toHaveLength(1);
});

// #1063: Ein fehlgeschlagener Download war nur in der Konsole sichtbar. Jetzt meldet ein Toast den
// Fehler; "Erneut versuchen" startet genau eine neue Installation (Sperre zurückgesetzt).
test("Update: Downloadfehler zeigt Toast, Erneut versuchen startet genau eine Installation", async ({ page }) => {
  await setup(page, "light");
  await page.addInitScript(() => { Object.assign(window, { __LV_ONLINE: true, __LV_ONLINE_VERSION: "0.31.0", __LV_DOWNLOAD_FAIL: true }); });
  await page.goto("/");
  await expect(page.getByTestId("update-install")).toBeVisible();
  await page.getByTestId("update-install").click();
  const toast = page.locator("[data-sonner-toast]");
  await expect(toast).toContainText("Update fehlgeschlagen");
  const calls1 = (await callsOf(page)).map(([c]) => c);
  expect(calls1.filter((c) => c === "update_download")).toHaveLength(1);
  expect(calls1.filter((c) => c === "update_install_run")).toHaveLength(0);
  await page.evaluate(() => { (window as unknown as { __LV_DOWNLOAD_FAIL: boolean }).__LV_DOWNLOAD_FAIL = false; });
  await toast.getByRole("button", { name: "Erneut versuchen" }).click();
  await expect.poll(async () => (await callsOf(page)).some(([c]) => c === "plugin:process|restart")).toBe(true);
  await page.waitForTimeout(300);
  const calls2 = (await callsOf(page)).map(([c]) => c);
  expect(calls2.filter((c) => c === "update_download")).toHaveLength(2);
  expect(calls2.filter((c) => c === "update_install_run")).toHaveLength(1);
});

// lva#1367: Das Installieren beendet die App. Vorher sichert derselbe Weg wie beim Beenden.
test("Update: ist das Gespräch nicht gesichert, wird nicht installiert, der Grund steht da, danach geht es", async ({ page }) => {
  await setup(page, "light");
  await page.addInitScript(() => { Object.assign(window, { __LV_ONLINE: true, __LV_ONLINE_VERSION: "0.31.0" }); });
  await page.goto("/");
  await expect(page.getByTestId("update-install")).toBeVisible();
  const gesichert = (wert: boolean) =>
    page.evaluate(async (wert) => {
      const pfad = "/src/stores/voiceCallStore.ts";
      const { useVoiceCallStore } = await import(/* @vite-ignore */ pfad);
      useVoiceCallStore.setState({ sichern: async () => wert, gesichertAuflegen: () => wert });
    }, wert);
  await gesichert(false);
  await page.getByTestId("update-install").click();
  const toast = page.locator("[data-sonner-toast]");
  await expect(toast).toContainText("Das Gespräch ließ sich nicht vollständig speichern");
  await expect.poll(async () => (await callsOf(page)).some(([c]) => c === "update_install_abort")).toBe(true);
  const calls1 = (await callsOf(page)).map(([c]) => c);
  expect(calls1).not.toContain("update_install_run");
  await gesichert(true);
  await toast.getByRole("button", { name: "Erneut versuchen" }).click();
  await expect.poll(async () => (await callsOf(page)).some(([c]) => c === "plugin:process|restart")).toBe(true);
});

// lva#1383: Der Installer startet nicht. Die App bleibt offen, und „Erneut versuchen“ greift sofort,
// auch wenn das Aufräumen des alten Pakets noch läuft.
test("Update: Installer startet nicht, sofortiges Erneut versuchen installiert", async ({ page }) => {
  await setup(page, "light");
  await page.addInitScript(() => { Object.assign(window, { __LV_ONLINE: true, __LV_ONLINE_VERSION: "0.31.0", __LV_INSTALL_FAIL: true }); });
  await page.goto("/");
  await expect(page.getByTestId("update-install")).toBeVisible();
  // Erst jetzt: Auch die Updatesuche schließt ihr Paket.
  await page.evaluate(() => { Object.assign(window, { __LV_CLOSE_HAENGT: true }); });
  await page.getByTestId("update-install").click();
  const toast = page.locator("[data-sonner-toast]");
  await expect(toast).toContainText("Update fehlgeschlagen");
  expect((await callsOf(page)).some(([c]) => c === "plugin:process|restart")).toBe(false);
  expect(await aufnahmeMoeglich(page)).toBe(true);
  await page.evaluate(() => { (window as unknown as { __LV_INSTALL_FAIL: boolean }).__LV_INSTALL_FAIL = false; });
  // Gesichert war schon (lva#1367): die Sperre ist wieder aufgehoben.
  expect(await page.evaluate(async () => {
    const pfad = "/src/stores/voiceCallStore.ts";
    const { useVoiceCallStore } = await import(/* @vite-ignore */ pfad);
    return useVoiceCallStore.getState().sichert;
  })).toBe(false);
  await toast.getByRole("button", { name: "Erneut versuchen" }).click();
  await expect.poll(async () => (await callsOf(page)).some(([c]) => c === "plugin:process|restart")).toBe(true);
  expect((await callsOf(page)).filter(([c]) => c === "update_install_run")).toHaveLength(2);
});

// lva#1377: Eine gescheiterte Freigabe blieb unbemerkt, solange startete keine Aufnahme. Die Sperre
// entsteht hier wie im Kern; `kern` spielt auch das zweite Fenster und den Ablauf der Frist.
type Kern = {
  aufnahme: () => boolean;
  status: () => { reserviert?: number };
  begin: (version: string) => number;
  bestaetigen: (versuch: number, version: string) => void;
  aufgeben: (versuch: number) => void;
  frei: () => void;
};
type Fenster = { __kern: Kern; __LV_ABORT?: string; __antworte: () => void };
const reserviert = (page: Page) => page.evaluate(() => (window as unknown as Fenster).__kern.status().reserviert ?? null);
const freigabeAntwort = (page: Page, art?: string) => page.evaluate((art) => { (window as unknown as Fenster).__LV_ABORT = art; }, art);
const abbrueche = async (page: Page) =>
  (await callsOf(page)).filter(([c]) => c === "update_install_abort").map(([, args]) => (args as { versuch: number }).versuch);
const loesen = (page: Page) => page.getByRole("button", { name: "Sperre lösen" });

/** Der lokale Weg: reserviert, zeigt den Ordner und gibt wieder auf. `art` bestimmt, wie das scheitert. */
async function haengendeSperre(page: Page, art: "fehler" | "stumm") {
  await setup(page, "light");
  await angebot(page);
  await page.goto("/");
  await freigabeAntwort(page, art);
  await page.getByTestId("update-install").click();
  await expect(loesen(page)).toBeVisible({ timeout: 20_000 });
  expect(await reserviert(page)).toBe(1);
  expect(await aufnahmeMoeglich(page)).toBe(false);
}

test("Update: gescheiterte Freigabe bleibt sichtbar und lässt sich ohne Neustart nachholen", async ({ page }) => {
  await haengendeSperre(page, "fehler");
  expect(await abbrueche(page)).toEqual([1, 1]);
  // Wieder gescheitert: die Meldung bleibt stehen.
  await loesen(page).click();
  await expect.poll(() => abbrueche(page)).toEqual([1, 1, 1, 1]);
  await page.waitForTimeout(500);
  await expect(loesen(page)).toBeVisible();
  expect(await aufnahmeMoeglich(page)).toBe(false);
  await freigabeAntwort(page);
  await loesen(page).click();
  await expect(loesen(page)).toHaveCount(0);
  expect(await abbrueche(page)).toEqual([1, 1, 1, 1, 1]);
  expect(await aufnahmeMoeglich(page)).toBe(true);
});

test("Update: ein einzelner Aussetzer der Freigabe löst sich von selbst", async ({ page }) => {
  await setup(page, "light");
  await angebot(page);
  await page.goto("/");
  await freigabeAntwort(page, "stumm");
  await page.getByTestId("update-install").click();
  await expect.poll(() => abbrueche(page)).toEqual([1]);
  await freigabeAntwort(page);
  await expect.poll(() => abbrueche(page), { timeout: 10_000 }).toEqual([1, 1]);
  await expect.poll(() => aufnahmeMoeglich(page)).toBe(true);
  await expect(loesen(page)).toHaveCount(0);
});

test("Update: bleibt die Antwort des Kerns aus, endet jeder Freigabeversuch nach einer Frist", async ({ page }) => {
  await haengendeSperre(page, "stumm");
  expect(await abbrueche(page)).toEqual([1, 1]);
  await freigabeAntwort(page);
  await loesen(page).click();
  await expect(loesen(page)).toHaveCount(0);
  expect(await aufnahmeMoeglich(page)).toBe(true);
});

test("Update: läuft die Reservierung im Kern ab, verschwindet die Meldung", async ({ page }) => {
  await haengendeSperre(page, "fehler");
  await page.evaluate(() => (window as unknown as Fenster).__kern.frei());
  await expect(loesen(page)).toHaveCount(0);
  expect(await aufnahmeMoeglich(page)).toBe(true);
});

test("Update: zwei Fenster, die alte Kennung trifft nie die Installation des anderen", async ({ page }) => {
  await haengendeSperre(page, "fehler");
  // Die alte Sperre läuft ab, Fenster B reserviert und installiert. Die Meldung an dieses Fenster geht verloren.
  await page.evaluate(() => {
    sessionStorage.setItem("test.tor", JSON.stringify({ zuletzt: 2, inst: { versuch: 2, version: "0.31.0", bestaetigt: false } }));
    (window as unknown as Fenster).__LV_ABORT = undefined;
  });
  await loesen(page).click();
  await expect(loesen(page)).toHaveCount(0);
  expect((await abbrueche(page)).at(-1)).toBe(1);
  expect(await reserviert(page)).toBe(2);
  // Auch die laufende Installation bleibt geschützt, mit fremder wie mit eigener Kennung.
  const abgewiesen = await page.evaluate(() => {
    const { __kern: kern } = window as unknown as Fenster;
    kern.bestaetigen(2, "0.31.0");
    return [1, 2].map((versuch) => {
      try {
        kern.aufgeben(versuch);
        return "gelöst";
      } catch (e) {
        return (e as { code: string }).code;
      }
    });
  });
  expect(abgewiesen).toEqual(["anderer_versuch", "update_laeuft"]);
  expect(await aufnahmeMoeglich(page)).toBe(false);
});

test("Update: eine späte Antwort schließt keine neuere Meldung", async ({ page }) => {
  await haengendeSperre(page, "fehler");
  await freigabeAntwort(page, "spaet");
  await loesen(page).click();
  // Der Kern hat gelöst, nur die Antwort fehlt noch. Seine Meldung schließt die alte Warnung.
  await expect(loesen(page)).toHaveCount(0);
  await freigabeAntwort(page, "fehler");
  await page.getByTestId("footer-version").click();
  await page.getByTestId("update-install").click();
  await expect(loesen(page)).toBeVisible();
  expect(await reserviert(page)).toBe(2);
  await page.evaluate(() => (window as unknown as Fenster).__antworte());
  await page.waitForTimeout(500);
  await expect(loesen(page)).toBeVisible();
  await freigabeAntwort(page);
  await loesen(page).click();
  await expect(loesen(page)).toHaveCount(0);
  expect((await abbrueche(page)).at(-1)).toBe(2);
  expect(await aufnahmeMoeglich(page)).toBe(true);
});

test("Update: nach dem Neuladen erscheint die Warnung wieder und löst die alte Reservierung", async ({ page }) => {
  test.setTimeout(60_000);
  await haengendeSperre(page, "fehler");
  await page.reload();
  await expect(loesen(page)).toBeVisible({ timeout: 25_000 });
  await loesen(page).click();
  await expect(loesen(page)).toHaveCount(0);
  expect(await abbrueche(page)).toEqual([1]);
  expect(await aufnahmeMoeglich(page)).toBe(true);
});

// Gegenproben zur Suche nach dem Laden: Wer nur die zuerst gelesene Kennung prüft oder nach einer
// fehlenden Antwort aufhört, zeigt hier nie eine Warnung.
const statusAbfragen = (page: Page) => page.evaluate(() => (sessionStorage.getItem("test.status") ?? "").split(",").filter(Boolean).map(Number));
const statusStumm = (page: Page, stumm: boolean) => page.evaluate((stumm) => {
  if (stumm) sessionStorage.setItem("test.status_stumm", "1");
  else sessionStorage.removeItem("test.status_stumm");
}, stumm);

test("Update: wechselt die Kennung beim Laden zwischen zwei Abfragen, folgt die Suche der neuen", async ({ page }) => {
  test.setTimeout(60_000);
  await haengendeSperre(page, "fehler");
  await page.evaluate(() => sessionStorage.removeItem("test.status"));
  await page.reload();
  await expect.poll(async () => (await statusAbfragen(page)).length).toBeGreaterThanOrEqual(2);
  expect(new Set(await statusAbfragen(page))).toEqual(new Set([1]));
  // Reservierung 1 lief ab, 2 ist verwaist; das Ereignis dazu ging verloren.
  await page.evaluate(() => sessionStorage.setItem("test.tor", JSON.stringify({ zuletzt: 2, inst: { versuch: 2, version: "0.31.0", bestaetigt: false } })));
  await expect(loesen(page)).toBeVisible({ timeout: 35_000 });
  await loesen(page).click();
  await expect(loesen(page)).toHaveCount(0);
  expect(await abbrueche(page)).toEqual([2]);
  expect(await aufnahmeMoeglich(page)).toBe(true);
});

test("Update: bleibt die Antwort beim Laden aus, sucht die Oberfläche weiter", async ({ page }) => {
  test.setTimeout(90_000);
  await haengendeSperre(page, "fehler");
  await statusStumm(page, true);
  await page.evaluate(() => sessionStorage.removeItem("test.status"));
  await page.reload();
  // Beim Laden fragen zwei Stellen, die dritte Abfrage ist die Wiederholung nach der Frist.
  await expect.poll(async () => (await statusAbfragen(page)).length, { timeout: 25_000 }).toBeGreaterThanOrEqual(3);
  await expect(loesen(page)).toHaveCount(0);
  await statusStumm(page, false);
  await expect(loesen(page)).toBeVisible({ timeout: 40_000 });
  await loesen(page).click();
  await expect(loesen(page)).toHaveCount(0);
  expect(await aufnahmeMoeglich(page)).toBe(true);
});

test("Update: ein verspäteter Fehlschlag überschreibt die Warnung vor der neueren Kennung nicht", async ({ page }) => {
  test.setTimeout(60_000);
  await haengendeSperre(page, "fehler");
  await freigabeAntwort(page, "stumm");
  await loesen(page).click();
  // Die Freigabe von 1 hängt. Im Kern läuft 1 ab, danach scheitert auch die Freigabe von 2.
  await page.evaluate(() => (window as unknown as Fenster).__kern.frei());
  await expect(loesen(page)).toHaveCount(0);
  await freigabeAntwort(page, "fehler");
  await page.getByTestId("footer-version").click();
  await page.getByTestId("update-install").click();
  await expect(loesen(page)).toBeVisible();
  expect(await reserviert(page)).toBe(2);
  // Jetzt scheitert 1 endgültig: zweiter Versuch abgewiesen, Statusabfrage ohne Antwort.
  await statusStumm(page, true);
  await expect.poll(async () => (await abbrueche(page)).filter((v) => v === 1).length, { timeout: 10_000 }).toBe(4);
  await page.waitForTimeout(6_000);
  await expect(loesen(page)).toBeVisible();
  await freigabeAntwort(page);
  await loesen(page).click();
  await expect(loesen(page)).toHaveCount(0);
  expect((await abbrueche(page)).at(-1)).toBe(2);
  expect(await aufnahmeMoeglich(page)).toBe(true);
});

// lva#1382: Bestätigt ist das angezeigte Paket samt Änderungen, nicht nur seine Version.
for (const [was, neu] of [
  ["Paket", { __LV_SIGNATUR: "sig-2" }],
  ["Änderungen", { __LV_ONLINE_NOTES: "- Andere Aenderung" }],
] as const) {
  test(`Update: gleiche Version, anderes Angebot (${was}) wird erst wieder gezeigt`, async ({ page }) => {
    await setup(page, "light");
    await page.addInitScript(() => { Object.assign(window, { __LV_ONLINE: true, __LV_ONLINE_VERSION: "0.31.0" }); });
    await page.goto("/");
    await expect(page.getByTestId("update-install")).toBeVisible();
    await page.evaluate((neu) => { Object.assign(window, neu); }, neu);
    await page.getByTestId("update-install").click();
    await expect(page.locator("[data-sonner-toast]")).toContainText("Update hat sich inzwischen geändert");
    await expect(page.getByTestId("update-install")).toBeEnabled();
    await expect(page.getByTestId("update-notes")).toContainText("__LV_ONLINE_NOTES" in neu ? "Andere" : "Synthetische");
    expect((await callsOf(page)).some(([c]) => c === "update_download" || c === "update_install_begin")).toBe(false);
    await page.getByTestId("update-install").click();
    await expect.poll(async () => (await callsOf(page)).some(([c]) => c === "plugin:process|restart")).toBe(true);
    expect((await callsOf(page)).filter(([c]) => c === "update_download")).toEqual([
      ["update_download", { rid: 1, angebot: "__LV_SIGNATUR" in neu ? "sig-2" : "sig-1" }],
    ]);
  });
}

test("Update: nach dem Neuladen keine Warnung, wenn nichts oder ein Installer läuft", async ({ page }) => {
  test.setTimeout(60_000);
  await setup(page, "light");
  await page.goto("/");
  await expect(page.getByTestId("footer-version")).toBeVisible();
  await page.evaluate(() => {
    const { __kern: kern } = window as unknown as Fenster;
    kern.bestaetigen(kern.begin("0.31.0"), "0.31.0");
  });
  await page.reload();
  await expect(page.getByTestId("footer-version")).toBeVisible();
  await page.waitForTimeout(11_000);
  await expect(loesen(page)).toHaveCount(0);
  await page.evaluate(() => (window as unknown as Fenster).__kern.frei());
  await page.reload();
  await expect(page.getByTestId("footer-version")).toBeVisible();
  await page.waitForTimeout(11_000);
  await expect(loesen(page)).toHaveCount(0);
  expect(await abbrueche(page)).toEqual([]);
});

test("Update: ein neuer Versuch löst zuerst die hängende Sperre", async ({ page }) => {
  await haengendeSperre(page, "fehler");
  await freigabeAntwort(page);
  const vorher = (await callsOf(page)).length;
  await page.getByTestId("footer-version").click();
  await page.getByTestId("update-install").click();
  await expect.poll(async () => (await callsOf(page)).slice(vorher).filter(([c]) => c.startsWith("update_install")).map(([c, args]) => [c, (args as { versuch?: number }).versuch])).toEqual([
    ["update_install_abort", 1],
    ["update_install_begin", undefined],
    ["update_install_abort", 2],
  ]);
  await expect(loesen(page)).toHaveCount(0);
  expect(await aufnahmeMoeglich(page)).toBe(true);
});

test("Update H3: geaenderte Version verlangt neue Bestaetigung", async ({ page }) => {
  await setup(page, "light");
  await page.addInitScript(() => { Object.assign(window, { __LV_ONLINE: true, __LV_ONLINE_VERSION: "0.31.0" }); });
  await page.goto("/");
  await expect(page.getByTestId("update-install")).toBeVisible();
  await page.evaluate(() => { (window as unknown as { __LV_ONLINE_VERSION: string }).__LV_ONLINE_VERSION = "0.32.0"; });
  await page.getByTestId("update-install").click();
  await expect(page.getByRole("dialog")).toContainText("0.32.0");
  expect((await callsOf(page)).some(([c]) => c === "update_download" || c === "update_install_begin")).toBe(false);
});

test("Update H3: aktualisierte Version steht fuer die Anzeige bereit", async ({ page }) => {
  await setup(page, "light");
  await page.addInitScript(() => {
    Object.assign(window, { __LV_UPDATED: "0.30.0" });
    window.addEventListener("lv-update-installed", (event) => {
      Object.assign(window, { __installedDetail: (event as CustomEvent).detail });
    });
  });
  await page.goto("/");
  await expect(page.locator('[data-aktualisiert-auf="0.30.0"]')).toHaveCount(1);
  expect(await page.evaluate(() => (window as unknown as { __installedDetail: unknown }).__installedDetail)).toEqual({ version: "0.30.0" });
});

// lva#869 H3 Oberflaeche: Hotfix-Titel, Abschnitt der Aenderungen, Wartehinweis, Meldung nach dem Neustart.
for (const theme of ["light", "dark"] as const) {
  test(`Update H3 UI: Hotfix-Fenster mit Aenderungen und Wartehinweis (${theme})`, async ({ page }) => {
    await setup(page, theme);
    await page.addInitScript(() => { Object.assign(window, { __LV_ONLINE: true, __LV_ONLINE_VERSION: "0.30.1", __LV_REC: true }); });
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto("/");
    await page.getByTestId("footer-version").click();
    const dialog = page.getByRole("dialog");
    await expect(dialog).toContainText("Hotfix 0.30.1 ist verfügbar");
    await expect(dialog).toContainText("Was sich ändert");
    await expect(page.getByTestId("update-wartet")).toBeVisible();
    await page.screenshot({ path: `${SHOTS}/update-hotfix-wartet-${theme}-1440.png`, animations: "disabled" });
    await page.evaluate(() => {
      const state = window as unknown as { __LV_REC: boolean; __lvEmit: (event: string, payload: unknown) => void };
      state.__LV_REC = false;
      state.__lvEmit("lv-update-gate", { belegt: false });
    });
    await expect(page.getByTestId("update-wartet")).toHaveCount(0);
    await page.setViewportSize({ width: 390, height: 844 });
    await page.screenshot({ path: `${SHOTS}/update-hotfix-${theme}-390.png`, animations: "disabled" });
  });
}

test("Update H3 UI: Minor-Version ohne Hotfix-Titel", async ({ page }) => {
  await setup(page, "light");
  await page.addInitScript(() => { Object.assign(window, { __LV_ONLINE: true, __LV_ONLINE_VERSION: "0.31.0" }); });
  await page.goto("/");
  await expect(page.getByRole("dialog")).toContainText("Version 0.31.0 ist verfügbar");
});

test("Update H3 UI: Meldung „Aktualisiert auf X“ nach dem Neustart", async ({ page }) => {
  await setup(page, "light");
  await page.addInitScript(() => { Object.assign(window, { __LV_UPDATED: "0.30.1" }); });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await expect(page.getByText("Aktualisiert auf 0.30.1")).toHaveCount(1);
  await page.screenshot({ path: `${SHOTS}/update-aktualisiert-light-1440.png`, animations: "disabled" });
});

test("Update H3 UI: Fußleiste meldet Warten auf die Aufnahme als Status", async ({ page }) => {
  await setup(page, "light");
  await page.addInitScript(() => { Object.assign(window, { __LV_ONLINE: true, __LV_ONLINE_VERSION: "0.30.1", __LV_REC: true }); });
  await page.goto("/");
  await page.getByTestId("footer-version").click();
  await page.getByTestId("update-install").click();
  const status = page.locator(".lv-statusbar").getByRole("status");
  await expect(status).toHaveText("Wird nach der Aufnahme installiert …");
  await expect(status).toHaveAttribute("aria-live", "polite");
});

for (const [skalierung, geraetepixel] of [[1, 20], [1.25, 24], [1.5, 30]] as const) {
  test.describe(`Skalierung ${skalierung * 100} %`, () => {
    test.use({ deviceScaleFactor: skalierung });
    // lucide zeichnet auf 24 Einheiten: nur 24 Geraetepixel treffen das Raster (lva#1314).
    test(`Leistensymbole sind ${geraetepixel} Gerätepixel groß`, async ({ page }) => {
      await setup(page, "dark");
      await page.goto("/");
      const symbole = page.locator(".workspace-nav__item svg");
      await expect(symbole.first()).toBeVisible();
      const breiten = await symbole.evaluateAll((alle) =>
        alle.map((svg) => svg.getBoundingClientRect().width * window.devicePixelRatio),
      );
      for (const breite of breiten) expect(Math.abs(breite - geraetepixel)).toBeLessThan(0.1);
    });
  });
}
