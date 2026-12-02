import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
const prep = read("../../src-tauri/src/managers/people/prep.rs");
const model = read("../../src-tauri/src/managers/calendar/model.rs");
const chat = read("../meeting-chat.spec.ts");

function completeEvent(source) {
  const fields = [...model.match(/pub struct CalEvent \{([^]*?)\n\}/)[1].matchAll(/pub (\w+):/g)].map((match) => match[1]);
  const fixture = source.match(/fn event\(uid: &str, start_ms: i64, attendees: Vec<Attendee>\) -> CalEvent \{\s*CalEvent \{([^]*?)\n        \}/)[1];
  const supplied = [...fixture.matchAll(/^\s*(\w+)(?=:|,)/gm)].map((match) => match[1]);
  assert.deepEqual(fields.filter((field) => !supplied.includes(field)), [], "Kalender-Fixture muss alle CalEvent-Felder setzen");
  assert.match(fixture, /instance_start: None,/, "Einzeltermin hat keine Serieninstanz");
}

test("Vorbereitungs-Fixture ist ein vollstaendiger Einzeltermin", () => completeEvent(prep));

test("Gegenprobe: fehlende Serieninstanz macht die Kalender-Fixture unvollstaendig", () => {
  const baseline = prep.replace(/(description: None,\s*)instance_start: None,(\s*attendees,)/, "$1$2");
  assert.ok(baseline !== prep, "Gegenprobe muss das Instanzfeld entfernen");
  assert.throws(() => completeEvent(baseline), /alle CalEvent-Felder/);
});

// Die echten Chat-Helfer mit zwei synthetischen Titel-Treffern ausfuehren:
// einer in der Uebersicht, einer in der Modulleiste. Jede Aktion bleibt strikt.
async function opensOverviewMeeting(source) {
  const helpers = source.match(/const openRecordings =[^]*?(?=const panel =)/)[0];
  const compiled = stripTypeScriptTypes(helpers);
  const rows = [
    { region: "meeting-overview", text: "Kundentermin Meyer" },
    { region: "module-recent", text: "Kundentermin Meyer" },
    { region: "status-ask", text: "Fragen" },
  ];
  let clicked;
  const locator = (matches) => ({
    getByText: (text) => locator(matches.filter((row) => row.text === text)),
    getByTestId: (id) => locator(matches.filter((row) => row.region === id)),
    click: async () => {
      assert.equal(matches.length, 1, "Klick braucht genau einen Treffer");
      clicked = matches[0].region;
    },
    visible: () => assert.equal(matches.length, 1, "Sichtbarkeit braucht genau einen Treffer"),
  });
  const page = {
    ...locator(rows),
    setViewportSize: async () => {},
    goto: async () => {},
    getByRole: () => ({ click: async () => {} }),
  };
  const expect = (target) => ({ toBeVisible: async () => target.visible() });
  await new Function("expect", `${compiled}; return openDetail;`)(expect)(page);
  assert.equal(clicked, "meeting-overview", "Chat muss die Aufnahme aus der Uebersicht oeffnen");
}

test("Chat oeffnet die Uebersichtsaufnahme trotz gleichem Titel in Zuletzt", () => opensOverviewMeeting(chat));

test("Gegenprobe: globale Titel-Locators sind bei zwei Anzeigen mehrdeutig", async () => {
  const baseline = chat.replaceAll('page.getByTestId("meeting-overview").getByText', "page.getByText");
  assert.ok(baseline !== chat, "Gegenprobe muss den Suchbereich entfernen");
  await assert.rejects(opensOverviewMeeting(baseline), /genau einen Treffer/);
});

// Die echte Ordner-Pruefung ausfuehren: „Zuletzt“ bleibt projektuebergreifend,
// die Uebersicht muss dagegen genau den zugeordneten Termin enthalten.
async function checksFolderOverview(source, overviewTitles = ["Kundentermin Meyer"]) {
  const folderTest = source.slice(source.indexOf('test("„Alle Besprechungen fragen“'));
  const checks = folderTest.match(/\.click\(\);\n([^]*?)    await page/)?.[1];
  assert.ok(checks, "Ordner-Pruefung fehlt");
  const rows = [
    ...overviewTitles.map((text) => ({ region: "meeting-overview", text })),
    { region: "module-recent", text: "Kundentermin Meyer" },
    { region: "module-recent", text: "Teamrunde" },
  ];
  const locator = (matches) => ({
    getByText: (text) => locator(matches.filter((row) => row.text === text)),
    getByTestId: (id) => locator(matches.filter((row) => row.region === id)),
    count: () => matches.length,
  });
  const expect = (target) => ({
    toHaveCount: async (count) => assert.equal(target.count(), count, "Ordneruebersicht muss genau die zugeordneten Termine zeigen"),
  });
  await new Function("page", "expect", `return (async () => { ${checks} })();`)(locator(rows), expect);
}

test("Chat prueft den Ordner unabhaengig von Zuletzt", () => checksFolderOverview(chat));

test("Gegenprobe: ungefilterte und leere Ordneruebersichten bleiben rot", async () => {
  await assert.rejects(checksFolderOverview(chat, ["Kundentermin Meyer", "Teamrunde"]), /genau die zugeordneten/);
  await assert.rejects(checksFolderOverview(chat, []), /genau die zugeordneten/);
});

test("Gegenprobe: globale Ordner-Pruefung zaehlt Zuletzt mit", async () => {
  const baseline = chat.replace('overview.getByText("Teamrunde")', 'page.getByText("Teamrunde")');
  assert.ok(baseline !== chat, "Gegenprobe muss den Suchbereich entfernen");
  await assert.rejects(checksFolderOverview(baseline), /genau die zugeordneten/);
});
