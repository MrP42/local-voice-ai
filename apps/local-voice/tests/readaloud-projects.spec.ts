import { test, expect, type Page } from "@playwright/test";
import { installLiveMock } from "./recLiveMock";

// lva#1242: Projektbedienung in der Vorlesen-Leiste wie in „Gespräche“
// (Umbenennen, Sortieren, Projektfarbe, Kontextmenü, „Neu hier“) und per
// Tastatur erreichbare Seitenzeilen. Die Attrappe spielt nur nach, was das
// Backend tut; die Regeln des Umbenennens prüft `projekte/tests_1211.rs`.
// Nur synthetische Daten.

const installVorlesenProjekte = async (page: Page) => {
  await installLiveMock(page);
  await page.addInitScript(() => {
    const w = window as any;
    const inner = w.__TAURI_INTERNALS__.invoke;
    const now = Date.now();
    const projekt = (id: string, title: string, dataClass = "PERSONAL") => ({
      id,
      title,
      goal: null,
      instructions: null,
      instructionsConfirmed: false,
      dataClass,
      specialCategory: false,
      archived: false,
      webResearchEnabled: false,
      entryCount: 0,
      revision: "1",
    });
    const ordner = (
      id: string,
      name: string,
      projekt_id: string,
      color: string | null,
    ) => ({
      id,
      name,
      color,
      sort: 0,
      meeting_count: 0,
      created_at: 1,
      updated_at: 1,
      projekt_id,
    });
    const s = (w.__vp = {
      // Reihenfolge der Projektliste (nach Anlage) und der Ordner (in
      // „Gespräche“ sortiert) sind absichtlich verschieden.
      projekte: [
        projekt("p-a", "Alpha Lesekreis"),
        projekt("p-b", "Beta Kunde"),
        projekt("p-c", "Gamma Archiv", "INTERNAL"),
      ],
      ordner: [
        ordner("fb", "Beta Kunde", "p-b", "#498205"),
        ordner("fa", "Alpha Lesekreis", "p-a", null),
      ],
      seiten: [
        {
          id: "s1",
          title: "KI-Verordnung Art. 4",
          preview: "Art. 4 verlangt KI-Kompetenz …",
          modified_ms: now - 60_000,
        },
        {
          id: "s2",
          title: "Rundschreiben Posteingang",
          preview: "Neue Regeln für die Poststelle …",
          modified_ms: now - 3_600_000,
        },
        {
          id: "s3",
          title: "Die drei Feen",
          preview: "Mara: Aber Wünsche sind doch schön.",
          modified_ms: now - 86_400_000,
        },
      ],
      zuordnung: { "p-a": ["s1", "s2"] } as Record<string, string[]>,
      // Offene Umbenennungen wie `projekt_umbenennungskonflikte` (Codex 1337).
      konflikte: [] as any[],
      calls: [] as { cmd: string; args: any }[],
      seq: 0,
    });
    // Verzögerungen je Befehl (Millisekunden), von Tests gesetzt.
    // Eine Liste gilt je Aufruf (der erste Wert für den nächsten Aufruf).
    const warte = (was: string) => {
      const v = (s as any).verzoegerung?.[was];
      const ms = Array.isArray(v) ? (v.shift() ?? 0) : (v ?? 0);
      return new Promise((r) => setTimeout(r, ms));
    };
    w.__TAURI_INTERNALS__.invoke = async (cmd: string, args: any) => {
      const log = () => s.calls.push({ cmd, args });
      switch (cmd) {
        case "projekte_liste":
          return s.projekte.map((p) => ({ ...p }));
        case "projekt_eintraege":
          return (s.zuordnung[args.suiteId] ?? []).map((id) => ({
            id: `e-${args.suiteId}-${id}`,
            kind: "note",
            title: s.seiten.find((x) => x.id === id)?.title ?? id,
            subtitle: null,
            originApp: "lva",
            dataClass: "PERSONAL",
            available: true,
            assignedAt: "2026-11-05T09:15:00Z",
            assignedBy: "person",
            link: `wai://lva/seite/${id}`,
          }));
        case "projekt_umbenennen": {
          log();
          await warte("umbenennen");
          const taken = s.projekte.some(
            (p) =>
              p.id !== args.id &&
              p.title.toLowerCase() === String(args.titel).toLowerCase(),
          );
          if (taken) throw "folder_name_taken";
          const p = s.projekte.find((x) => x.id === args.id)!;
          p.title = args.titel;
          for (const f of s.ordner)
            if (f.projekt_id === args.id) f.name = args.titel;
          return { ...p };
        }
        case "projekt_umbenennungskonflikte":
          if ((s as any).konflikteFehler) throw "projekte.unreadable";
          return s.konflikte.map((k) => ({ ...k }));
        case "projekt_umbenennung_klaeren": {
          log();
          await warte("klaeren");
          const k = s.konflikte.find((x) => x.projektId === args.projektId);
          const p = s.projekte.find((x) => x.id === args.projektId)!;
          const f = s.ordner.find((x) => x.projekt_id === args.projektId)!;
          if (
            !k ||
            p.title !== args.projektName ||
            f.name !== args.ordnerName ||
            (args.name !== k.alt && args.name !== k.neu)
          )
            throw "projekte.conflict: Umbenennung offen. Bitte den Namenskonflikt klären.";
          p.title = args.name;
          f.name = args.name;
          s.konflikte = s.konflikte.filter((x) => x !== k);
          return null;
        }
        case "meeting_folders_list": {
          // Momentaufnahme beim Aufruf: eine verzögerte Antwort ist dann alt.
          const stand = s.ordner.map((f, i) => ({ ...f, sort: i + 1 }));
          await warte("liste");
          return stand;
        }
        case "meeting_folders_save": {
          log();
          await warte("ordner");
          const f = s.ordner.find((x) => x.id === args.id)!;
          f.name = args.name;
          return { ...f };
        }
        case "meeting_folders_reorder":
          log();
          await warte("reorder");
          s.ordner = args.ids.map((id: string) =>
            s.ordner.find((f) => f.id === id)!,
          );
          return null;
        case "pages_list":
          return s.seiten.map((p) => ({ ...p }));
        case "pages_create": {
          log();
          const neu = {
            id: `neu-${++s.seq}`,
            title: `Neue Seite ${s.seq}`,
            preview: "",
            modified_ms: Date.now(),
          };
          s.seiten.unshift(neu);
          return neu;
        }
        case "pages_rename":
          log();
          await warte("seite");
          s.seiten.find((p) => p.id === args.id)!.title = args.title;
          return null;
        case "projekt_seite_zuordnen":
          log();
          (s.zuordnung[args.suiteId] ??= []).push(args.seiteId);
          return null;
        default:
          return inner(cmd, args);
      }
    };
    localStorage.setItem("lva.ui.tts.folder", "all");
    localStorage.setItem("lva.ui.tts.activePage", "s3");
  });
};

const open = async (page: Page, width = 1280) => {
  await page.setViewportSize({ width, height: 900 });
  await page.goto("/");
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Vorlesen", exact: true })
    .click();
  const leiste = page.getByTestId("reader-folders");
  await expect(leiste.locator('[data-folder^="projekt:"]')).toHaveCount(3);
  return leiste;
};

const callsOf = (page: Page, cmd: string) =>
  page.evaluate(
    (c) =>
      ((window as any).__vp.calls as { cmd: string; args: any }[])
        .filter((x) => x.cmd === c)
        .map((x) => x.args),
    cmd,
  );

const projectRows = (page: Page) =>
  page.getByTestId("reader-folders").locator('[data-folder^="projekt:"]');

const row = (page: Page, key: string) =>
  page.getByTestId("reader-folders").locator(`[data-folder="${key}"]`);

const names = (page: Page) =>
  projectRows(page).locator("span.min-w-0.flex-1.truncate");

test.beforeEach(async ({ page }) => {
  page.on("pageerror", (error) => {
    throw error;
  });
  await installVorlesenProjekte(page);
});

test("Reihenfolge und Projektfarbe wie in „Gespräche“", async ({ page }) => {
  await open(page);
  await expect(names(page)).toHaveText([
    "Beta Kunde",
    "Alpha Lesekreis",
    "Gamma Archiv",
  ]);
  const icon = (key: string) => row(page, key).getByTestId("project-color");
  await expect(icon("projekt:p-b")).toHaveCSS("color", "rgb(73, 130, 5)");
  // Ohne gespeicherte Farbe: die aus der Ordnerkennung, wie in „Gespräche“.
  await expect(icon("projekt:p-a")).toHaveAttribute("style", /color:/);
  // Ohne Besprechungsordner gibt es keine Farbe.
  await expect(icon("projekt:p-c")).not.toHaveAttribute("style", /color:/);
});

test("Umbenennen: Doppelklick, F2 und Kontextmenü", async ({ page }) => {
  await open(page);
  const input = page.getByTestId("project-edit-row").getByRole("textbox");

  await row(page, "projekt:p-a").dblclick();
  await expect(input).toHaveValue("Alpha Lesekreis");
  await input.fill("Alpha Neu");
  await input.press("Enter");
  await expect(row(page, "projekt:p-a")).toContainText("Alpha Neu");
  expect(await callsOf(page, "projekt_umbenennen")).toEqual([
    { id: "p-a", titel: "Alpha Neu" },
  ]);

  // Der erste Klick klappt die Liste über den Projekten zu; der Doppelklick
  // gilt trotzdem der angeklickten Zeile (nicht der, die nachgerückt ist).
  await expect(page.getByTestId("project-edit-row")).toHaveCount(0);

  await row(page, "projekt:p-b").press("F2");
  await expect(input).toHaveValue("Beta Kunde");
  await input.press("Escape");
  await expect(row(page, "projekt:p-b")).toContainText("Beta Kunde");
  expect(await callsOf(page, "projekt_umbenennen")).toHaveLength(1);

  await row(page, "projekt:p-b").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Umbenennen" }).click();
  await input.fill("alpha neu");
  await input.press("Enter");
  await expect(page.getByRole("alert")).toContainText(
    "Ein Projekt mit diesem Namen gibt es schon.",
  );
  await expect(input).toBeVisible();
});

test("Sortieren mit Alt+Pfeil, Menü ohne Löschen", async ({ page }) => {
  await open(page);
  await row(page, "projekt:p-b").focus();
  await page.keyboard.press("Alt+ArrowDown");
  await expect(names(page)).toHaveText([
    "Alpha Lesekreis",
    "Beta Kunde",
    "Gamma Archiv",
  ]);
  await expect(row(page, "projekt:p-b")).toBeFocused();
  expect(await callsOf(page, "meeting_folders_reorder")).toEqual([
    { ids: ["fa", "fb"] },
  ]);

  const items = page.getByRole("menu").getByRole("menuitem");
  await row(page, "projekt:p-a").click({ button: "right" });
  await expect(items).toHaveText([
    "Neue Seite hier",
    "Projektraum öffnen",
    "Umbenennen",
    "Nach unten",
  ]);
  await page.keyboard.press("Escape");
  await row(page, "projekt:p-b").click({ button: "right" });
  await expect(items).toHaveText([
    "Neue Seite hier",
    "Projektraum öffnen",
    "Umbenennen",
    "Nach oben",
  ]);
  await page.getByRole("menuitem", { name: "Nach oben" }).click();
  await expect(names(page)).toHaveText([
    "Beta Kunde",
    "Alpha Lesekreis",
    "Gamma Archiv",
  ]);
  // Ohne Besprechungsordner gibt es keinen Platz in der Reihenfolge.
  await row(page, "projekt:p-c").click({ button: "right" });
  await expect(items).toHaveText([
    "Neue Seite hier",
    "Projektraum öffnen",
    "Umbenennen",
  ]);
});

test("Umbenennen: Enter und Blur speichern einmal, Fokus kehrt zurück (Codex 1337)", async ({
  page,
}) => {
  await open(page);
  await page.evaluate(() => {
    (window as any).__vp.verzoegerung = { umbenennen: 400 };
  });
  const input = page.getByTestId("project-edit-row").getByRole("textbox");
  await row(page, "projekt:p-a").press("F2");
  await input.fill("Alpha Neu");
  await input.press("Enter");
  // Während das Speichern läuft, verlässt der Fokus das Feld (blur).
  await page.keyboard.press("Tab");
  await expect(row(page, "projekt:p-a")).toContainText("Alpha Neu");
  expect(await callsOf(page, "projekt_umbenennen")).toEqual([
    { id: "p-a", titel: "Alpha Neu" },
  ]);

  // Per Tastatur beendet: der Fokus steht wieder auf der Zeile.
  await page.evaluate(() => {
    (window as any).__vp.verzoegerung = {};
  });
  await row(page, "projekt:p-b").press("F2");
  await input.fill("Beta Neu");
  await input.press("Enter");
  await expect(row(page, "projekt:p-b")).toContainText("Beta Neu");
  await expect(row(page, "projekt:p-b")).toBeFocused();
  await row(page, "projekt:p-b").press("F2");
  await input.press("Escape");
  await expect(row(page, "projekt:p-b")).toBeFocused();
});

test("Umbenennen: ein spätes Ende schließt keine neu geöffnete Eingabe, auch nicht in „Gespräche“ (Codex 1337)", async ({
  page,
}) => {
  await open(page);
  await page.evaluate(() => {
    (window as any).__vp.verzoegerung = { umbenennen: [1200] };
  });
  const input = page.getByTestId("project-edit-row").getByRole("textbox");
  // Vorlesen: Alpha speichert langsam; inzwischen Beta und dann wieder Alpha öffnen.
  await row(page, "projekt:p-a").press("F2");
  await input.fill("Alpha Eins");
  await input.press("Enter");
  await row(page, "projekt:p-b").press("F2");
  await expect(input).toHaveValue("Beta Kunde");
  await page.keyboard.press("Escape");
  await row(page, "projekt:p-a").press("F2");
  await expect(input).toBeVisible();
  // Das Ende der ersten Eingabe schließt die neue nicht.
  await expect
    .poll(() => page.evaluate(() => (window as any).__vp.projekte[0].title))
    .toBe("Alpha Eins");
  await page.waitForTimeout(300);
  await expect(input).toBeVisible();
  await input.fill("Alpha Zwei");
  await input.press("Enter");
  await expect(row(page, "projekt:p-a")).toContainText("Alpha Zwei");
  expect(await callsOf(page, "projekt_umbenennen")).toEqual([
    { id: "p-a", titel: "Alpha Eins" },
    { id: "p-a", titel: "Alpha Zwei" },
  ]);

  // Gespräche: Alpha speichert langsam, Beta ist inzwischen offen und bleibt es.
  await page.evaluate(() => {
    (window as any).__vp.verzoegerung = { ordner: [1200] };
  });
  await page.getByRole("button", { name: "Gespräche", exact: true }).click();
  const gRow = (id: string) =>
    page.locator(`[data-testid="project-row"][data-project-id="${id}"]`);
  const gInput = page.getByTestId("project-edit-row").getByRole("textbox");
  await gRow("fa").press("F2");
  await gInput.fill("Alpha Drei");
  await gInput.press("Enter");
  await gRow("fb").press("F2");
  await expect(gInput).toHaveValue("Beta Kunde");
  await expect
    .poll(() => callsOf(page, "meeting_folders_save"))
    .toHaveLength(1);
  await expect
    .poll(() =>
      page.evaluate(
        () => (window as any).__vp.ordner.find((f: any) => f.id === "fa").name,
      ),
    )
    .toBe("Alpha Drei");
  await page.waitForTimeout(300);
  await expect(gInput).toHaveValue("Beta Kunde");
});

test("Seiten umbenennen: Enter und Blur speichern einmal, unverändert und Escape gar nicht (Codex 1337)", async ({
  page,
}) => {
  await open(page);
  await row(page, "projekt:p-a").click();
  const opener = (id: string) =>
    page.locator(`[data-page-row="${id}"] [data-page-open]`);
  const input = page.locator('[data-page-row="s1"] input');
  await page.evaluate(() => {
    (window as any).__vp.verzoegerung = { seite: 400 };
  });
  await opener("s1").focus();
  await page.keyboard.press("F2");
  await input.fill("KI-Kompetenz");
  await input.press("Enter");
  // Während das Speichern läuft, verlässt der Fokus das Feld (blur).
  await page.keyboard.press("Tab");
  await expect(opener("s1")).toContainText("KI-Kompetenz");
  await page.waitForTimeout(600);
  expect(await callsOf(page, "pages_rename")).toEqual([
    { id: "s1", title: "KI-Kompetenz" },
  ]);

  // Unverändert bestätigt oder mit Escape verworfen: kein weiteres Speichern.
  await opener("s1").focus();
  await page.keyboard.press("F2");
  await input.press("Enter");
  await expect(input).toHaveCount(0);
  await opener("s1").focus();
  await page.keyboard.press("F2");
  await input.fill("Verworfen");
  await input.press("Escape");
  await expect(input).toHaveCount(0);
  await page.waitForTimeout(600);
  expect(await callsOf(page, "pages_rename")).toHaveLength(1);
  await expect(opener("s1")).toContainText("KI-Kompetenz");
});

test("Offene Umbenennung: Wahl zwischen beiden Namen, beschädigter Vermerk ohne Wahl (Codex 1337)", async ({
  page,
}) => {
  await page.addInitScript(() => {
    const w = window as any;
    const setze = () => {
      const s = w.__vp;
      if (!s) return void setTimeout(setze, 0);
      // Absturz mitten im Umbenennen: Projekt schon neu, Ordner noch alt.
      s.projekte.find((p: any) => p.id === "p-a").title = "Alpha Neu";
      s.konflikte = [
        {
          projektId: "p-a",
          projektName: "Alpha Neu",
          ordnerName: "Alpha Lesekreis",
          alt: "Alpha Lesekreis",
          neu: "Alpha Neu",
          beschaedigt: false,
        },
        {
          projektId: "p-c",
          projektName: "Gamma Archiv",
          ordnerName: null,
          alt: null,
          neu: null,
          beschaedigt: true,
        },
      ];
    };
    setze();
  });
  await open(page);
  const konflikte = page.getByTestId("umbenennung-konflikt");
  await expect(konflikte).toHaveCount(2);
  const erster = page.locator(
    '[data-testid="umbenennung-konflikt"][data-projekt="p-a"]',
  );
  const zweiter = page.locator(
    '[data-testid="umbenennung-konflikt"][data-projekt="p-c"]',
  );
  await expect(erster.getByTestId("umbenennung-stand")).toHaveText(
    "Das Projekt heißt gerade „Alpha Neu“, sein Ordner „Alpha Lesekreis“. Vermerkt ist eine Umbenennung von „Alpha Lesekreis“ zu „Alpha Neu“. Welcher Name soll gelten?",
  );
  await expect(erster.getByTestId("umbenennung-wahl")).toHaveText([
    "„Alpha Lesekreis“ behalten",
    "„Alpha Neu“ übernehmen",
  ]);
  await expect(zweiter).toContainText("Gamma Archiv");
  await expect(zweiter.getByTestId("umbenennung-wahl")).toHaveCount(0);

  // Hat sich der Stand inzwischen geändert, lehnt der Kern ab: Meldung, Liste neu.
  await page.evaluate(() => {
    (window as any).__vp.ordner.find((f: any) => f.id === "fa").name =
      "Alpha X";
  });
  await erster.getByTestId("umbenennung-wahl").first().click();
  await expect(erster.getByRole("alert")).toContainText(
    /Konflikt|konflikt|offen/,
  );
  await page.evaluate(() => {
    const s = (window as any).__vp;
    s.ordner.find((f: any) => f.id === "fa").name = "Alpha Lesekreis";
  });

  await erster.getByTestId("umbenennung-wahl").first().click();
  await expect(erster).toHaveCount(0);
  const klaeren = await callsOf(page, "projekt_umbenennung_klaeren");
  expect(klaeren.at(-1)).toEqual({
    projektId: "p-a",
    projektName: "Alpha Neu",
    ordnerName: "Alpha Lesekreis",
    name: "Alpha Lesekreis",
  });
  await expect(row(page, "projekt:p-a")).toContainText("Alpha Lesekreis");
  await expect(zweiter).toBeVisible();
});

test("Sortieren: schnelle Tauschfolge, alte Listenantwort überschreibt nichts (Codex 1337)", async ({
  page,
}) => {
  await open(page);
  await page.evaluate(() => {
    // Die erste Listenabfrage nach dem ersten Tausch antwortet zuletzt, mit
    // dem Stand dazwischen.
    (window as any).__vp.verzoegerung = { reorder: 250, liste: [1200] };
  });
  await row(page, "projekt:p-b").focus();
  await page.keyboard.press("Alt+ArrowDown");
  await page.keyboard.press("Alt+ArrowUp");
  await expect
    .poll(() => callsOf(page, "meeting_folders_reorder"))
    .toEqual([{ ids: ["fa", "fb"] }, { ids: ["fb", "fa"] }]);
  // Nach allen verspäteten Antworten steht die zuletzt gewählte Reihenfolge.
  await page.waitForTimeout(2000);
  await expect(names(page)).toHaveText([
    "Beta Kunde",
    "Alpha Lesekreis",
    "Gamma Archiv",
  ]);
});

test("Offene Umbenennung: tatsächlicher Stand, dritter Name, gleiche Namen, Ladefehler (Codex 1337)", async ({
  page,
}) => {
  await page.addInitScript(() => {
    const w = window as any;
    const setze = () => {
      const s = w.__vp;
      if (!s) return void setTimeout(setze, 0);
      // Ordner hat inzwischen einen dritten Namen, der keiner der vermerkten ist.
      s.ordner.find((f: any) => f.id === "fa").name = "Alpha Dritt";
      s.konflikte = [
        {
          projektId: "p-a",
          projektName: "Alpha Lesekreis",
          ordnerName: "Alpha Dritt",
          alt: "Alpha Lesekreis",
          neu: "Alpha Neu",
          beschaedigt: false,
        },
        {
          projektId: "p-b",
          projektName: "Alpha Lesekreis",
          ordnerName: "Alpha Lesekreis",
          alt: "Alpha Lesekreis",
          neu: "Alpha Neu",
          beschaedigt: false,
        },
        {
          projektId: "p-c",
          projektName: "Gamma Archiv",
          ordnerName: "Gamma Archiv",
          alt: "Gamma",
          neu: "Gamma Archiv",
          beschaedigt: false,
        },
      ];
    };
    setze();
  });
  await open(page);
  const konflikt = (id: string) =>
    page.locator(`[data-testid="umbenennung-konflikt"][data-projekt="${id}"]`);
  const a = konflikt("p-a");
  await expect(a.getByTestId("umbenennung-stand")).toContainText(
    "Das Projekt heißt gerade „Alpha Lesekreis“, sein Ordner „Alpha Dritt“.",
  );
  await expect(a.getByTestId("umbenennung-verlust")).toHaveText(
    "Achtung: „Alpha Dritt“ ist keiner der vermerkten Namen und wird bei jeder Wahl überschrieben.",
  );
  await expect(a.getByTestId("umbenennung-folge")).toHaveText([
    "Ändert: Ordner „Alpha Dritt“ → „Alpha Lesekreis“",
    "Ändert: Projekt „Alpha Lesekreis“ → „Alpha Neu“, Ordner „Alpha Dritt“ → „Alpha Neu“",
  ]);
  // Gleichlautende Konflikte tragen ihre Kennung, eindeutige nicht.
  await expect(a.getByTestId("umbenennung-kennung")).toHaveText(
    "Projektkennung: p-a",
  );
  await expect(konflikt("p-b").getByTestId("umbenennung-kennung")).toHaveText(
    "Projektkennung: p-b",
  );
  const c = konflikt("p-c");
  await expect(c.getByTestId("umbenennung-kennung")).toHaveCount(0);
  // Gleiche Namen erscheinen nicht als verschieden.
  await expect(c.getByTestId("umbenennung-stand")).toContainText(
    "Projekt und Ordner heißen beide „Gamma Archiv“.",
  );
  await expect(c.getByTestId("umbenennung-verlust")).toHaveCount(0);
  await expect(c.getByTestId("umbenennung-folge").last()).toHaveText(
    "Ändert keinen Namen, schließt nur die Umbenennung ab.",
  );

  // Liste nicht lesbar: Meldung, alte Knöpfe gesperrt, bis sie wieder geladen ist.
  await page.evaluate(() => {
    (window as any).__vp.konflikteFehler = true;
    window.dispatchEvent(
      new CustomEvent("lva:projekte", { detail: { art: "projekte" } }),
    );
  });
  await expect(page.getByTestId("umbenennung-ladefehler")).toBeVisible();
  for (const b of await page.getByTestId("umbenennung-wahl").all())
    await expect(b).toBeDisabled();
  await page.evaluate(() => {
    (window as any).__vp.konflikteFehler = false;
  });
  await page
    .getByTestId("umbenennung-ladefehler")
    .getByRole("button", { name: "Erneut laden" })
    .click();
  await expect(page.getByTestId("umbenennung-ladefehler")).toHaveCount(0);
  await expect(a.getByTestId("umbenennung-wahl").first()).toBeEnabled();

  // Die sichtbare Wahl überschreibt den dritten Namen, wie angekündigt.
  await a.getByTestId("umbenennung-wahl").first().click();
  await expect(a).toHaveCount(0);
  expect((await callsOf(page, "projekt_umbenennung_klaeren")).at(-1)).toEqual({
    projektId: "p-a",
    projektName: "Alpha Lesekreis",
    ordnerName: "Alpha Dritt",
    name: "Alpha Lesekreis",
  });
});

test("Sortieren: Tausch in „Gespräche“ während eines Tauschs in „Vorlesen“ geht nicht verloren (Codex 1337)", async ({
  page,
}) => {
  await page.addInitScript(() => {
    const w = window as any;
    const setze = () => {
      const s = w.__vp;
      if (!s) return void setTimeout(setze, 0);
      s.ordner.push({
        ...s.ordner[0],
        id: "fc",
        name: "Gamma Archiv",
        projekt_id: "p-c",
        color: null,
      });
    };
    setze();
  });
  await open(page);
  await page.evaluate(() => {
    (window as any).__vp.verzoegerung = { reorder: [1500] };
  });
  // Vorlesen: Beta nach unten, die Antwort kommt spät.
  await row(page, "projekt:p-b").focus();
  await page.keyboard.press("Alt+ArrowDown");
  // Gespräche: vom selben Ausgangsstand Gamma nach oben.
  await page.getByRole("button", { name: "Gespräche", exact: true }).click();
  const gamma = page.locator(
    '[data-testid="project-row"][data-project-id="fc"]',
  );
  await expect(gamma).toBeVisible();
  await gamma.focus();
  await page.keyboard.press("Alt+ArrowUp");
  // Beide Tausche bleiben: der zweite rechnet aus dem gespeicherten ersten.
  await expect
    .poll(() => callsOf(page, "meeting_folders_reorder"), { timeout: 8000 })
    .toEqual([{ ids: ["fa", "fb", "fc"] }, { ids: ["fa", "fc", "fb"] }]);
  await expect
    .poll(() =>
      page.evaluate(() =>
        ((window as any).__vp.ordner as { id: string }[]).map((f) => f.id),
      ),
    )
    .toEqual(["fa", "fc", "fb"]);
});

test("„Neue Seite hier“ auf Projekt, „Alle Texte“ und „Ohne Projekt“", async ({
  page,
}) => {
  await open(page);
  const newHere = async (key: string) => {
    await row(page, key).click({ button: "right" });
    await page.getByRole("menuitem", { name: "Neue Seite hier" }).click();
  };

  await newHere("projekt:p-b");
  await expect(row(page, "projekt:p-b")).toHaveAttribute(
    "aria-current",
    "true",
  );
  await expect(page.locator('[data-page-row="neu-1"]')).toHaveClass(
    /bg-logo-primary\/15/,
  );
  expect(await callsOf(page, "projekt_seite_zuordnen")).toEqual([
    { suiteId: "p-b", seiteId: "neu-1" },
  ]);
  await expect(row(page, "projekt:p-b")).toContainText("1");

  await newHere("ohne-projekt");
  await expect(row(page, "ohne-projekt")).toHaveAttribute(
    "aria-current",
    "true",
  );
  await expect(page.locator('[data-page-row="neu-2"]')).toHaveClass(
    /bg-logo-primary\/15/,
  );

  await newHere("all");
  await expect(row(page, "all")).toHaveAttribute("aria-current", "true");
  await expect(page.locator('[data-page-row="neu-3"]')).toHaveClass(
    /bg-logo-primary\/15/,
  );
  expect(await callsOf(page, "projekt_seite_zuordnen")).toHaveLength(1);
});

test("Seite per Ziehen auf ein Projekt legen, Esc bricht ab (lva#1242)", async ({
  page,
}) => {
  await open(page);
  await row(page, "all").click();
  const seite = page.locator('[data-page-row="s1"]');
  // s1 liegt schon in Alpha (p-a), noch nicht in Beta (p-b).
  const ziel = row(page, "projekt:p-b");
  const ziehe = async (nach = ziel) => {
    const a = (await seite.boundingBox())!;
    const b = (await nach.boundingBox())!;
    await page.mouse.move(a.x + 20, a.y + a.height / 2);
    await page.mouse.down();
    await page.mouse.move(a.x + 40, a.y + a.height / 2 + 14, { steps: 3 });
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2, { steps: 6 });
  };

  // Esc bricht ab: nichts wird zugeordnet, die Seite öffnet sich nicht.
  await ziehe();
  await expect(page.getByTestId("drag-ghost")).toHaveAttribute(
    "data-additive",
    "true",
  );
  await expect(ziel).toHaveClass(/border-logo-primary/);
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await expect(page.getByTestId("drag-ghost")).toHaveCount(0);
  expect(await callsOf(page, "projekt_seite_zuordnen")).toHaveLength(0);

  // Loslassen über dem Projekt legt die Seite dazu, ohne sie zu öffnen.
  await ziehe();
  await page.mouse.up();
  await expect(page.getByTestId("drag-ghost")).toHaveCount(0);
  await expect
    .poll(() => callsOf(page, "projekt_seite_zuordnen"))
    .toEqual([{ suiteId: "p-b", seiteId: "s1" }]);
  await expect(row(page, "all")).toHaveAttribute("aria-current", "true");

  // Liegt die Seite schon im Projekt, geschieht nichts (keine Doppelzuordnung).
  await ziehe(row(page, "projekt:p-a"));
  await page.mouse.up();
  await page.waitForTimeout(300);
  expect(await callsOf(page, "projekt_seite_zuordnen")).toHaveLength(1);

  // „Alle Texte“ und „Ohne Projekt“ sind keine Ablageziele.
  await expect(row(page, "all")).not.toHaveAttribute("data-project-drop");
  await expect(row(page, "ohne-projekt")).not.toHaveAttribute(
    "data-project-drop",
  );
});

test("Seite ziehen: Zeiger eingefangen, Fangverlust bricht ab (lva#1242)", async ({
  page,
}) => {
  await open(page);
  await row(page, "all").click();
  const seite = page.locator('[data-page-row="s1"]');
  const a = (await seite.boundingBox())!;
  const b = (await row(page, "projekt:p-b").boundingBox())!;
  await page.mouse.move(a.x + 20, a.y + a.height / 2);
  await page.mouse.down();
  await page.mouse.move(a.x + 40, a.y + a.height / 2 + 14, { steps: 3 });
  await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2, { steps: 6 });
  await expect(page.getByTestId("drag-ghost")).toBeVisible();
  expect(await seite.evaluate((el) => el.hasPointerCapture(1))).toBe(true);
  await seite.evaluate((el) =>
    el.dispatchEvent(new PointerEvent("lostpointercapture", { pointerId: 1 })),
  );
  await expect(page.getByTestId("drag-ghost")).toHaveCount(0);
  await page.mouse.up();
  await page.waitForTimeout(200);
  expect(await callsOf(page, "projekt_seite_zuordnen")).toHaveLength(0);
});

test("Seitenzeilen: per Tab erreichbar, sichtbarer Fokus, Enter, F2, Menü", async ({
  page,
}) => {
  await open(page);
  await row(page, "all").click();
  const opener = (id: string) =>
    page.locator(`[data-page-row="${id}"] [data-page-open]`);

  // Von der gewählten Zeile aus mit Tab in die Seiten darunter.
  await row(page, "all").focus();
  await page.keyboard.press("Tab");
  await expect(opener("s1")).toBeFocused();
  await expect(page.locator('[data-page-row="s1"]')).not.toHaveCSS(
    "box-shadow",
    "none",
  );

  // Ein Mausklick lässt die schwebenden Zeilenknöpfe nicht stehen.
  await opener("s2").click();
  await page.mouse.move(1200, 880);
  await expect(
    page
      .locator('[data-page-row="s2"]')
      .getByRole("button", { name: "Umbenennen" }),
  ).toBeHidden();

  await row(page, "projekt:p-a").click();
  await opener("s2").focus();
  await page.keyboard.press("Enter");
  await expect(opener("s2")).toHaveAttribute("aria-current", "true");

  await opener("s1").focus();
  await page.keyboard.press("Space");
  await expect(opener("s1")).toHaveAttribute("aria-current", "true");

  await page.keyboard.press("F2");
  const input = page.locator('[data-page-row="s1"] input');
  await expect(input).toHaveValue("KI-Verordnung Art. 4");
  await input.fill("KI-Kompetenz");
  await input.press("Enter");
  await expect(opener("s1")).toContainText("KI-Kompetenz");
  await expect(opener("s1")).toBeFocused();
  expect(await callsOf(page, "pages_rename")).toEqual([
    { id: "s1", title: "KI-Kompetenz" },
  ]);

  await page.keyboard.press("Shift+F10");
  await expect(
    page.getByRole("menuitem", { name: "Umbenennen" }),
  ).toBeVisible();
});

// Bilder für die Sichtprüfung (nur mit LV_1242_SHOTS=<Ordner>).
test.describe("Vorschau lva#1242", () => {
  const dir = process.env.LV_1242_SHOTS ?? "";
  test.skip(!dir, "Nur mit LV_1242_SHOTS");

  for (const [theme, name] of [
    ["light", "hell"],
    ["dark", "dunkel"],
  ] as const) {
    for (const breite of [1280, 390])
      test(`Leiste ${breite} ${name}`, async ({ page }) => {
        await page.addInitScript((t) => {
          (window as any).__settings.theme = t;
          localStorage.setItem("lva.ui.tts.folder", "projekt:p-a");
          localStorage.setItem("lva.ui.tts.activePage", "s1");
        }, theme);
        await page.setViewportSize({ width: breite, height: 900 });
        await page.goto("/");
        if (breite < 820)
          await page
            .getByRole("button", { name: /Menü|Navigation/ })
            .first()
            .click();
        await page
          .getByRole("navigation")
          .getByRole("button", { name: "Vorlesen", exact: true })
          .click();
        const narrow = breite <= 620;
        if (narrow) {
          await page.getByTestId("mback-reader").click();
          await page.getByTestId("mback-list").click();
        }
        const shot = async (szene: string) => {
          await page.waitForTimeout(400);
          await page.screenshot({
            path: `${dir}/${szene}-${breite}-${name}.png`,
          });
        };
        await expect(projectRows(page)).toHaveCount(3);
        await shot("farben");

        await row(page, "projekt:p-a").click({ button: "right" });
        await expect(page.getByRole("menu")).toBeVisible();
        await shot("kontextmenue");
        await page.keyboard.press("Escape");

        await row(page, "projekt:p-a").press("F2");
        await expect(page.getByTestId("project-edit-row")).toBeVisible();
        await shot("umbenennen");
        await page.keyboard.press("Escape");

        // Im schmalen Fenster stehen die Seiten eine Ebene tiefer.
        if (narrow) await row(page, "projekt:p-a").click();
        const opener = page.locator('[data-page-row="s1"] [data-page-open]');
        await expect(opener).toBeVisible();
        await row(page, narrow ? "projekt:p-a" : "projekt:p-b")
          .focus()
          .catch(() => {});
        await opener.focus();
        await page.keyboard.press("Shift+Tab");
        await page.keyboard.press("Tab");
        await expect(opener).toBeFocused();
        await page.mouse.move(breite - 2, 890);
        await shot("fokus-seite");
        expect(
          await page.evaluate(
            () => document.documentElement.scrollWidth <= innerWidth,
          ),
        ).toBe(true);
      });
  }
});
