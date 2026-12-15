import { test, expect, type Page } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";
import { existsSync, mkdirSync } from "node:fs";
import { resolve } from "node:path";
import { calls, installTauriMock } from "./calendarMock";
import { installIntegrationsMock, NOW } from "./integrationsMock";
import { geheZu } from "./profilmenue";

// lva#1210 U3: OPDS-Freigabe auf der Seite Integrationen gegen eine Tauri-Attrappe.
// Netz, Anmeldung, Drosselung, Sammlungsfilter und EDR-Grenzen prüfen die Rust-Tests
// (`cargo test --lib opds`). Bilder nur mit LVA_SCREENS=1.

test.use({ timezoneId: "Europe/Berlin", locale: "de-DE" });

const URL = "http://192.168.178.20:41733/opds/";
const PASSWORD = "abcd-efgh-ijkm-npqr-stuv";

const installOpdsMock = async (
  page: Page,
  options: { enabled?: boolean; addresses?: string[] } = {},
) => {
  await page.addInitScript(
    ({ options, now, url, password }) => {
      const w = window as any;
      const state = {
        enabled: options.enabled ?? false,
        ids: options.enabled ? ["p-1"] : ([] as string[]),
      };
      const status = () =>
        state.enabled
          ? {
              enabled: true,
              url,
              user: "lesen",
              password,
              passwordExpiresMs: now + 3_600_000,
              collectionIds: [...state.ids],
              requests: 3,
              recentMs: [now - 600_000],
            }
          : {
              enabled: false,
              url: null,
              user: null,
              password: null,
              passwordExpiresMs: null,
              collectionIds: [],
              requests: 0,
              recentMs: [],
            };
      const projects = [
        ["p-1", "Romane 2026"],
        ["p-2", "Fachbücher Verwaltung"],
        ["p-3", "Hörbücher für die Fahrt"],
      ].map(([id, title]) => ({
        id,
        title,
        goal: null,
        dataClass: "intern",
        specialCategory: false,
        archived: false,
        webResearchEnabled: false,
        entryCount: 4,
        revision: "1",
      }));
      const original = w.__TAURI_INTERNALS__.invoke;
      w.__TAURI_INTERNALS__.invoke = async (
        cmd: string,
        args: Record<string, unknown> = {},
      ) => {
        switch (cmd) {
          case "opds_status":
            return status();
          case "opds_addresses":
            return options.addresses ?? ["192.168.178.20"];
          case "projekte_liste":
            return projects;
          case "opds_enable":
            w.__calls.push({ cmd, args });
            state.enabled = true;
            state.ids = [...(args.collectionIds as string[])];
            return status();
          case "opds_set_collections":
            w.__calls.push({ cmd, args });
            state.ids = [...(args.collectionIds as string[])];
            state.enabled = state.ids.length > 0;
            return status();
          case "opds_disable":
            w.__calls.push({ cmd, args });
            state.enabled = false;
            state.ids = [];
            return status();
          default:
            return original(cmd, args);
        }
      };
    },
    { options, now: NOW, url: URL, password: PASSWORD },
  );
};

const setup = async (
  page: Page,
  options: { enabled?: boolean; addresses?: string[]; theme?: string } = {},
) => {
  await page.clock.setFixedTime(NOW);
  await installTauriMock(page, "main");
  await installIntegrationsMock(page, { integrations: [] });
  await installOpdsMock(page, options);
  if (options.theme) {
    await page.addInitScript((value) => {
      (window as any).__settings.theme = value;
    }, options.theme);
  }
  await page.setViewportSize({ width: 1280, height: 1100 });
  await page.goto("/");
  await geheZu(page, "Integrationen");
  await expect(page.getByTestId("opds")).toBeVisible();
  await page.getByTestId("opds").scrollIntoViewIfNeeded();
};

test("standardmäßig aus; Freigeben braucht mindestens ein Projekt", async ({
  page,
}) => {
  await setup(page);
  await expect(page.getByTestId("opds-status")).toHaveAttribute(
    "data-enabled",
    "false",
  );
  await expect(page.getByTestId("opds-url")).toHaveCount(0);
  // Vor dem Einschalten: Hinweise zu unverschlüsseltem LAN und Firewall.
  const notices = page.getByTestId("opds-notices");
  await expect(notices).toContainText("unverschlüsselt (HTTP)");
  await expect(notices).toContainText("Firewall nicht selbst");
  await expect(notices).toContainText("Firmenrichtlinie");
  const enable = page.getByTestId("opds-enable");
  await expect(enable).toBeDisabled();
  await page.getByTestId("opds-project-p-2").check();
  await expect(enable).toBeEnabled();
  await enable.click();
  await expect(page.getByTestId("opds-url")).toHaveText(URL);
  await expect(page.getByTestId("opds-user")).toHaveText("lesen");
  await expect(page.getByTestId("opds-password")).toHaveText(PASSWORD);
  await expect(page.getByTestId("opds-expires")).toContainText("Gilt bis");
  // Das Kennwort steht nicht in der Adresse.
  expect(URL).not.toContain(PASSWORD);
  await expect(page.getByTestId("opds-notices")).not.toContainText("Firewall");
  expect((await calls(page, "opds_enable")).map((c) => c.args)).toEqual([
    { address: "192.168.178.20", collectionIds: ["p-2"] },
  ]);
});

test("Projektwahl wirkt sofort, leere Auswahl beendet die Freigabe", async ({
  page,
}) => {
  await setup(page, { enabled: true });
  await expect(page.getByTestId("opds-requests")).toContainText("3 Abrufe");
  await page.getByTestId("opds-project-p-3").check();
  await page.getByTestId("opds-project-p-1").uncheck();
  await page.getByTestId("opds-project-p-3").uncheck();
  await expect(page.getByTestId("opds-status")).toHaveAttribute(
    "data-enabled",
    "false",
  );
  expect(
    (await calls(page, "opds_set_collections")).map((c) => c.args),
  ).toEqual([
    { collectionIds: ["p-1", "p-3"] },
    { collectionIds: ["p-3"] },
    { collectionIds: [] },
  ]);
});

test("ohne privates Netz kein Freigeben", async ({ page }) => {
  await setup(page, { addresses: [] });
  await expect(page.getByTestId("opds-no-network")).toBeVisible();
  await page.getByTestId("opds-project-p-1").check();
  await expect(page.getByTestId("opds-enable")).toBeDisabled();
});

test("Beenden schließt die Freigabe", async ({ page }) => {
  await setup(page, { enabled: true });
  await page.getByTestId("opds-disable").click();
  await expect(page.getByTestId("opds-url")).toHaveCount(0);
  expect(await calls(page, "opds_disable")).toHaveLength(1);
});

for (const theme of ["light", "dark"] as const) {
  test(`Kontrast AA im Bereich (${theme})`, async ({ page }) => {
    await setup(page, { enabled: true, theme });
    await page.addStyleTag({
      content:
        "*,*::before,*::after{transition:none!important;animation:none!important}",
    });
    const result = await new AxeBuilder({ page })
      .include("[data-testid=opds]")
      .withRules(["color-contrast"])
      .analyze();
    expect(
      result.violations.flatMap((v) => v.nodes.map((n) => n.target)),
    ).toEqual([]);
  });
}

test("Bilder: 390/768/1440/2560 hell und dunkel", async ({ page }) => {
  test.skip(!process.env.LVA_SCREENS, "Bilder nur mit LVA_SCREENS=1");
  const out = process.env.LVA_SCREENS_DIR ?? "/mnt/project-files/opds-1210";
  if (!existsSync(out)) mkdirSync(out, { recursive: true });
  for (const theme of ["hell", "dunkel"] as const) {
    for (const enabled of [false, true]) {
      await setup(page, {
        enabled,
        theme: theme === "hell" ? "light" : "dark",
      });
      await page.addStyleTag({
        content:
          "*,*::before,*::after{transition:none!important;animation:none!important}",
      });
      for (const width of [390, 768, 1440, 2560]) {
        await page.setViewportSize({ width, height: 1000 });
        await page.getByTestId("opds").scrollIntoViewIfNeeded();
        await page.waitForTimeout(200);
        const overflow = await page.evaluate(
          () => document.documentElement.scrollWidth > window.innerWidth,
        );
        expect(overflow, `Querscrollen bei ${width}px`).toBe(false);
        await page.getByTestId("opds").screenshot({
          path: resolve(
            out,
            `opds-${enabled ? "an" : "aus"}-${width}-${theme}.png`,
          ),
          animations: "disabled",
        });
      }
    }
  }
});
