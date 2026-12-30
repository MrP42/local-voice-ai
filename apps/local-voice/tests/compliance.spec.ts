import { test, expect, type Page } from "@playwright/test";
import { geheZu } from "./profilmenue";
import { diagnoseAn, oeffneModellwahl } from "./profilmenue";

// Speicher, Fish-Server und Schild stehen nur bei eingeschalteter Diagnose
// in der Statusleiste (ADR-0027 E7).
test.beforeEach(async ({ page }) => {
  await diagnoseAn(page);
});

// Regelwerk und Schild (06.10.2026): Cloud-Modelle tragen Wolke und Flagge,
// gesperrte Modelle sind in der Auswahl nicht waehlbar, das Schild unten rechts
// zeigt die Ampel und erklaert sie auf Klick.
test.beforeEach(async ({ page }) => {
  page.on("pageerror", (error) => {
    throw error;
  });
  await page.addInitScript(() => {
    const callbacks = new Map<number, unknown>();
    let callback = 0;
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
      compliance_profile: "eu",
      llm_connections: [
        {
          id: "local",
          kind: "local",
          label: "In der App",
          base_url: "http://127.0.0.1:0/v1",
          enabled: true,
        },
        {
          id: "claude",
          kind: "claude_cli",
          label: "Claude-Abo",
          base_url: "cli://claude",
          enabled: true,
        },
        {
          id: "bedrock",
          kind: "bedrock_mantle",
          label: "Bedrock",
          base_url: "https://bedrock-mantle.eu-central-1.api.aws/v1",
          enabled: true,
        },
      ],
      llm_models: [
        {
          id: "local:qwen",
          connection_id: "local",
          remote_id: "qwen",
          label: "Qwen3 4B",
          enabled: true,
          tags: [],
        },
        {
          id: "claude:sonnet",
          connection_id: "claude",
          remote_id: "sonnet",
          label: "sonnet",
          enabled: true,
          tags: [],
        },
        {
          id: "bedrock:claude",
          connection_id: "bedrock",
          remote_id: "claude",
          label: "Claude (Bedrock)",
          enabled: true,
          tags: [],
        },
      ],
      llm_active_model_id: "local:qwen",
      push_to_talk: true,
    };
    const saved: Record<string, unknown> = {};
    const status = {
      level: "green",
      profile: "eu",
      active_model: "Qwen3 4B",
      active: {
        verdict: "allowed",
        cloud: false,
        countries: [],
        reasons: ["local"],
        sources: [],
        checked: null,
      },
      checks: [
        { id: "profile_eu", level: "green", detail: null },
        { id: "model_local", level: "green", detail: "Qwen3 4B" },
        { id: "keys_protected", level: "green", detail: null },
      ],
    };
    const assessments = [
      { model_id: "local:qwen", assessment: status.active },
      {
        model_id: "claude:sonnet",
        assessment: {
          verdict: "blocked",
          cloud: true,
          countries: ["US"],
          reasons: ["no_dpa", "third_country_no_safeguard"],
          sources: [],
          checked: "2026-10-06",
        },
      },
      {
        model_id: "bedrock:claude",
        assessment: {
          verdict: "allowed",
          cloud: true,
          countries: ["DE"],
          reasons: ["eu_ok"],
          sources: [],
          checked: "2026-10-06",
        },
      },
    ];
    Object.assign(window, { saved, __status: status });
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
          if (cmd === "get_app_settings" || cmd === "get_default_settings")
            return settings;
          if (cmd === "plugin:os|locale") return "de-DE";
          if (cmd === "plugin:app|version") return "0.21.3";
          if (cmd.includes("permission")) return true;
          if (cmd === "plugin:event|listen") return ++callback;
          if (cmd === "get_selected_model") return "";
          if (cmd === "meetings_is_recording") return false;
          if (cmd === "tts_server_status")
            return { phase: "stopped", message: null };
          if (cmd === "llm_local_status")
            return {
              phase: "ready",
              model_id: "qwen",
              backend: "cuda",
              port: 1,
              message: null,
            };
          if (cmd === "compliance_status")
            return JSON.parse(
              JSON.stringify(
                (window as unknown as { __status: unknown }).__status,
              ),
            );
          if (cmd === "compliance_assess_models")
            return JSON.parse(JSON.stringify(assessments));
          if (cmd === "compliance_set_profile") {
            if ((window as unknown as { __profilFehler?: boolean }).__profilFehler)
              throw "besprechung_cloud_gesperrt:nur_lokal";
            saved.profile = args?.profile;
            settings.compliance_profile = args?.profile;
            return null;
          }
          if (cmd === "llm_set_active_model") {
            saved.active = args?.id;
            settings.llm_active_model_id = args?.id;
            return null;
          }
          if (cmd === "system_memory")
            return { ram_total_mb: 65536, ram_used_mb: 1000, gpus: [] };
          if (
            cmd.includes("history") ||
            cmd.includes("models") ||
            cmd.includes("devices") ||
            cmd.includes("list") ||
            cmd === "meetings_list"
          )
            return [];
          if (cmd === "get_custom_sounds") return { start: false, stop: false };
          return null;
        },
      },
    });
  });
});

test("cloud models carry cloud and flag, blocked ones cannot be chosen", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto("/");
  await oeffneModellwahl(page);
  await page.locator("[data-llm-selector]").click();
  const blocked = page.locator('[data-llm-option="claude:sonnet"]');
  await expect(blocked.locator("[data-model-badges]")).toHaveAttribute(
    "data-verdict",
    "blocked",
  );
  await expect(blocked.locator('[data-flag="US"]')).toBeVisible();
  await expect(blocked).toHaveAttribute("aria-disabled", "true");
  // Erzwungen: auch ein Klick auf das gesperrte Element waehlt nichts.
  await blocked.click({ force: true });
  expect(
    await page.evaluate(
      () =>
        (window as unknown as { saved: Record<string, unknown> }).saved.active,
    ),
  ).toBeUndefined();

  const eu = page.locator('[data-llm-option="bedrock:claude"]');
  await expect(eu.locator('[data-flag="DE"]')).toBeVisible();
  await expect(eu.locator("[data-model-badges]")).toHaveAttribute(
    "data-cloud",
    "true",
  );
  await eu.click();
  await expect
    .poll(() =>
      page.evaluate(
        () =>
          (window as unknown as { saved: Record<string, unknown> }).saved
            .active,
      ),
    )
    .toBe("bedrock:claude");
});

test("the shield is green when all is well and explains itself on click", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto("/");
  const shield = page.locator("[data-compliance-shield]");
  await expect(shield).toHaveAttribute("data-compliance-shield", "green");
  await shield.click();
  const panel = page.locator("[data-compliance-panel]");
  await expect(panel).toContainText("Sicher und regelkonform");
  await expect(panel.locator('[data-check="profile_eu"]')).toContainText(
    "EU-KI-VO",
  );
  await expect(panel.locator('[data-check="model_local"]')).toContainText(
    "Qwen3 4B",
  );
});

test("screenshots for review (only with SCREENS_DIR)", async ({ page }) => {
  const dir = process.env.SCREENS_DIR;
  test.skip(!dir, "nur fuer Abnahmebilder");
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto("/");
  await oeffneModellwahl(page);
  await page.locator("[data-llm-selector]").click();
  await page.locator('[data-llm-option="bedrock:claude"]').waitFor();
  await page.screenshot({
    path: `${dir}/modellauswahl.png`,
    animations: "disabled",
    clip: { x: 0, y: 480, width: 760, height: 320 },
  });
  await page.keyboard.press("Escape");
  await page.mouse.click(640, 300);
  await page.locator("[data-compliance-shield]").click();
  await page.locator("[data-compliance-panel]").waitFor();
  await page.screenshot({
    path: `${dir}/schild.png`,
    animations: "disabled",
    clip: { x: 760, y: 380, width: 520, height: 420 },
  });
});

test("the shield turns red on a blocked call and says why", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.addInitScript(() => {
    const w = window as unknown as { __status: Record<string, unknown> };
    // Wird nach dem Basis-Skript ausgefuehrt: Status ueberschreiben.
    setTimeout(() => {
      w.__status.level = "red";
      (w.__status.checks as unknown[]).push({
        id: "blocked_calls",
        level: "red",
        detail: "2 × Claude-Abo",
      });
    }, 0);
  });
  await page.goto("/");
  const shield = page.locator('[data-compliance-shield="red"]');
  await expect(shield).toBeVisible();
  await shield.click();
  await expect(page.locator('[data-check="blocked_calls"]')).toContainText(
    "2 × Claude-Abo",
  );
  await expect(page.locator("[data-compliance-panel]")).toContainText(
    "Verstoß gegen das Regelwerk",
  );
});

test("a failed rule set change is reported and the old one stays", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto("/");
  await page.evaluate(() => {
    (window as unknown as { __profilFehler?: boolean }).__profilFehler = true;
  });
  await geheZu(page, "Einstellungen");
  await page
    .getByRole("tab", { name: "KI-Modelle & Anbieter", exact: true })
    .click();
  const auswahl = page.locator("[data-compliance-profile]");
  await auswahl.getByRole("combobox").click();
  await page.getByRole("option", { name: "Nur lokal" }).click();
  await expect(
    page.getByText("Das Regelwerk „Nur lokal“ wurde nicht übernommen."),
  ).toBeVisible();
  await expect(auswahl).toHaveAttribute("data-compliance-profile", "eu");
  await expect(auswahl).toContainText("EU (EU-KI-VO, DSGVO)");
});

/// Zaehlt alle Befehle, die ein Abo-Programm starten koennen (lva#1405).
const aboStarts = (page: Page) =>
  page.evaluate(() => (window as unknown as { __abo: string[] }).__abo);

const mitAboProtokoll = (page: Page, profil: string, kernSperrt = false) =>
  page.addInitScript(
    ({ profil, kernSperrt }) => {
      const w = window as any;
      w.__abo = [];
      const echt = w.__TAURI_INTERNALS__.invoke;
      let gesetzt = false;
      w.__TAURI_INTERNALS__.invoke = async (cmd: string, args: any, o: unknown) => {
        if (/^llm_(cli_(status|login|download)|abo_nutzung)$/.test(cmd)) {
          w.__abo.push(cmd);
          const s = await echt("get_app_settings");
          if (kernSperrt || s.compliance_profile === "local_only") throw "nur_lokal";
          return cmd === "llm_cli_status" ? { installed: true, logged_in: true } : null;
        }
        if (cmd === "llm_cli_install_info")
          return {
            kind: args.kind, found: true, path: null, docs_url: "https://example.org",
            configured_path: null, configured_path_invalid: false,
            download_disabled: false, downloading: false,
          };
        const antwort = await echt(cmd, args, o);
        if (cmd === "get_app_settings" && !gesetzt) {
          gesetzt = true;
          antwort.compliance_profile = profil;
        }
        return antwort;
      };
    },
    { profil, kernSperrt },
  );

const oeffneAboVerbindung = async (page: Page) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto("/");
  await geheZu(page, "Einstellungen");
  await page
    .getByRole("tab", { name: "KI-Modelle & Anbieter", exact: true })
    .click();
  await page.getByRole("button", { name: "Claude-Abo", exact: true }).click();
};

test("Nur lokal: die Abo-Verbindung fragt keinen Status ab, nach dem Wechsel ohne Neustart", async ({
  page,
}) => {
  await mitAboProtokoll(page, "local_only");
  await oeffneAboVerbindung(page);
  const status = page.locator("[data-cli-status]");
  await expect(status).toHaveAttribute("data-cli-status", "local-only");
  await expect(status).toContainText("startet die App das Abo-Programm nicht");
  await expect(page.locator("[data-cli-install]")).toHaveCount(0);
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  expect(await aboStarts(page)).toEqual([]);

  const auswahl = page.locator("[data-compliance-profile]");
  await auswahl.getByRole("combobox").click();
  await page.getByRole("option", { name: "Keine Einschränkung" }).click();
  await expect(status).toHaveAttribute("data-cli-status", "logged-in");
  const vorher = await aboStarts(page);
  expect(vorher).toContain("llm_cli_status");

  await auswahl.getByRole("combobox").click();
  await page.getByRole("option", { name: "Nur lokal" }).click();
  await expect(status).toHaveAttribute("data-cli-status", "local-only");
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await page.waitForTimeout(300);
  expect(await aboStarts(page)).toEqual(vorher);
});

test("Anbieterwechsel entfernt den alten Anmeldestatus vor der neuen Antwort", async ({
  page,
}) => {
  await mitAboProtokoll(page, "eu");
  await oeffneAboVerbindung(page);
  const status = page.locator("[data-cli-status]");
  await expect(status).toHaveAttribute("data-cli-status", "logged-in");
  await page.evaluate(async () => {
    const w = window as any;
    const echt = w.__TAURI_INTERNALS__.invoke;
    w.__TAURI_INTERNALS__.invoke = async (cmd: string, args: any, o: unknown) => {
      if (cmd === "llm_cli_status" && args.kind === "codex_cli") {
        await new Promise((resolve) => (w.__statusLos = resolve));
        return { installed: true, logged_in: false };
      }
      return echt(cmd, args, o);
    };
    const pfad = "/src/stores/settingsStore.ts";
    const { useSettingsStore } = await import(pfad);
    const store = useSettingsStore.getState();
    store.setSettings({
      ...store.settings,
      llm_connections: store.settings.llm_connections.map((c: any) =>
        c.id === "claude" ? { ...c, kind: "codex_cli" } : c,
      ),
    });
  });
  await expect.poll(() => page.evaluate(() => !!(window as any).__statusLos)).toBe(true);
  await expect(status).toHaveCount(0);
  await page.evaluate(() => (window as any).__statusLos());
  await expect(status).toHaveAttribute("data-cli-status", "logged-out");
});

test("Lehnt der Kern den Status mit nur_lokal ab, steht weder „nicht angemeldet“ noch ein Installationsfehler da", async ({
  page,
}) => {
  await mitAboProtokoll(page, "eu", true);
  await oeffneAboVerbindung(page);
  await expect(page.locator("[data-cli-status]")).toHaveAttribute(
    "data-cli-status",
    "local-only",
  );
  expect(await aboStarts(page)).toContain("llm_cli_status");
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect(page.locator("[data-cli-install]")).toHaveCount(0);
});

test("Nur lokal: die Modellauswahl der Fußleiste fragt keine Abo-Nutzung ab", async ({
  page,
}) => {
  await mitAboProtokoll(page, "local_only");
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto("/");
  await oeffneModellwahl(page);
  await page.locator("[data-llm-selector]").click();
  await expect(page.locator('[data-llm-option="claude:sonnet"]')).toBeVisible();
  await page.waitForTimeout(500);
  expect(await aboStarts(page)).toEqual([]);
});
