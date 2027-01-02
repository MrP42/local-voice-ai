import { test, expect, type Page } from "@playwright/test";
import { geheZu, oeffneModellwahl } from "./profilmenue";

// Fussleiste -> Einstellungen: "Anbieter-Einstellungen ..." am Ende der Liste
// und im Rechtsklick-Menue fuehren in den Reiter KI-Modelle & Anbieter, zu den
// Verbindungen -- auch bei schon geoeffneten Einstellungen in einem anderen Reiter.
async function setup(page: Page) {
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
        transcribe: { id: "transcribe", name: "Diktat", description: "", current_binding: "Ctrl+Space", default_binding: "Ctrl+Space" },
      },
      post_process_providers: [],
      post_process_prompts: [],
      custom_words: [],
      post_process_models: {},
      post_process_api_keys: {},
      llm_connections: [],
      llm_models: [],
      llm_active_model_id: null,
    };
    Object.assign(window, {
      __TAURI_OS_PLUGIN_INTERNALS__: { platform: "windows", os_type: "windows", family: "windows", arch: "x86_64", version: "10.0.26200", eol: "\r\n" },
      __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: () => {} },
      __TAURI_INTERNALS__: {
        metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
        transformCallback: (fn: unknown) => {
          callbacks.set(++callback, fn);
          return callback;
        },
        unregisterCallback: (id: number) => callbacks.delete(id),
        convertFileSrc: (path: string) => path,
        invoke: async (cmd: string) => {
          if (cmd === "get_app_settings" || cmd === "get_default_settings") return settings;
          if (cmd === "plugin:os|locale") return "de-DE";
          if (cmd === "plugin:app|version") return "0.21.10";
          if (cmd.includes("permission")) return true;
          if (cmd === "plugin:event|listen") return ++callback;
          if (cmd === "get_selected_model") return "";
          if (cmd === "meetings_is_recording") return false;
          // Der Kern liefert immer einen Stand bzw. eine Liste, nie null (lva#1259).
          if (cmd === "tts_list_voices") return [];
          if (cmd === "tts_server_status") return { phase: "stopped", owns_server: false, message: null, server_up: false };
          if (cmd === "get_custom_sounds") return { start: false, stop: false };
          if (cmd.includes("history") || cmd.includes("models") || cmd.includes("devices") || cmd === "meetings_list") return [];
          return null;
        },
      },
    });
  });
}

const connectionsVisible = async (page: Page) => {
  // Das Profilmenü (ADR-0027) bleibt nach dem Sprung offen und macht die Seite für die
  // Barrierefreiheit unzugänglich (Escape schließt es dort nicht): per Klick daneben schließen.
  if (await page.locator(".wai-konto-menue").isVisible()) await page.mouse.click(800, 20);
  await expect(page.locator(".wai-konto-menue")).toHaveCount(0);
  await expect(page.getByRole("tab", { name: "KI-Modelle & Anbieter", exact: true })).toHaveAttribute("aria-selected", "true");
  await expect(page.locator('[data-settings-anchor="connections"]')).toBeInViewport();
};

test("Liste: letzter Eintrag fuehrt zu den Anbieter-Einstellungen", async ({ page }) => {
  await setup(page);
  await page.goto("/");
  await oeffneModellwahl(page);
  await page.locator("[data-llm-selector]").click();
  await page.locator("[data-llm-provider-settings-link]").click();
  await connectionsVisible(page);
});

test("Rechtsklick auf das Modellfeld: Menue mit Sprung", async ({ page }) => {
  await setup(page);
  await page.goto("/");
  await oeffneModellwahl(page);
  await page.locator("[data-llm-selector]").click({ button: "right" });
  await expect(page.locator("[data-llm-context-menu]")).toBeVisible();
  // In der Fußleiste liegt der Rollen-Tooltip über dem Menü, solange der
  // Zeiger auf dem Modellfeld steht: Zeiger erst wegbewegen (wie von Hand).
  await page.mouse.move(700, 300);
  await page.locator("[data-llm-provider-settings]").click();
  await connectionsVisible(page);
});

test("bei geoeffneten Einstellungen in anderem Reiter wechselt der Sprung den Reiter", async ({ page }) => {
  await setup(page);
  await page.goto("/");
  await geheZu(page, "Einstellungen");
  await page.getByRole("tab", { name: "Ausgabe", exact: true }).click();
  await oeffneModellwahl(page);
  await page.locator("[data-llm-selector]").click({ button: "right" });
  await page.locator("[data-llm-provider-settings]").click();
  await connectionsVisible(page);
});

test("Escape schliesst das Rechtsklick-Menue", async ({ page }) => {
  await setup(page);
  await page.goto("/");
  await oeffneModellwahl(page);
  await page.locator("[data-llm-selector]").click({ button: "right" });
  await page.keyboard.press("Escape");
  await expect(page.locator("[data-llm-context-menu]")).toHaveCount(0);
});
