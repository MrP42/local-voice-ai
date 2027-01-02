import { test, expect, type Page } from "@playwright/test";
import {
  initials,
  orderParticipants,
  peopleErrorKey,
} from "../src/lib/meetingPeople";
import { meetingRow } from "./meetingRow";

// M5-P5d/P5e: Personen (Chips, Popover, "Personen verwalten", Personenfilter der
// Liste, Fragen zu einer Person) und der Pre-Meeting-Brief ("Vorbereiten" an
// der Terminkarte und aus dem Hinweisfenster) gegen die Tauri-Attrappe. Die
// Attrappe fuehrt Umbenennen und Zusammenfuehren selbst aus und merkt sich
// jeden Aufruf in `window.__calls`; `window.__emit` loest Ereignisse aus.

test.use({ timezoneId: "Europe/Berlin", locale: "de-DE" });

type Call = { cmd: string; args: Record<string, any> };

const NOW = Date.parse("2026-09-29T09:00:00+02:00");
const START = Date.parse("2026-09-29T14:00:00+02:00");

const calls = (page: Page, cmd: string) =>
  page.evaluate(
    (c) => (window as any).__calls.filter((x: Call) => x.cmd === c) as Call[],
    cmd,
  );

test.beforeEach(async ({ page }) => {
  page.on("pageerror", (error) => {
    // Nur der Test mit `__listenFail` lässt die Anmeldung der Hörer scheitern.
    if (error.message.includes("listen_failed")) return;
    throw error;
  });
  await page.clock.setFixedTime(NOW);
  await page.addInitScript(
    ({ start }) => {
      const w = window as any;
      const callbacks = new Map<number, (e: unknown) => void>();
      const listeners: Record<string, number[]> = {};
      const handlerOf = new Map<number, { event: string; handler: number }>();
      let callback = 0;
      w.__settings = {
        onboarding_completed: true,
        app_language: "de",
        theme: "light",
        show_whats_new_on_update: false,
        debug_mode: false,
        selected_model: "",
        bindings: {},
        post_process_provider_id: "local",
        post_process_providers: [
          { id: "local", label: "Lokal", base_url: "http://127.0.0.1:0/v1" },
        ],
        post_process_prompts: [],
        custom_words: [],
        post_process_models: {},
        post_process_api_keys: {},
        push_to_talk: true,
        meeting_capture_system: true,
        meeting_reminder_lead_s: 60,
        meeting_reminder_all_events: false,
      };
      const meeting = (id: string, title: string, started: number) => ({
        id,
        title,
        status: "ready",
        source: "live",
        started_at: started,
        ended_at: started + 600,
        language: "de",
        mic_audio_path: null,
        system_audio_path: null,
        duration_ms: 600000,
        consent_confirmed_at: started,
        audio_retention_until: null,
        created_at: started,
        source_path: null,
        deleted_at: null,
      });
      w.__calls = [];
      w.__meetings = [
        meeting("m1", "Kundentermin Meyer", 1790000000),
        meeting("m2", "Teamrunde", 1790100000),
      ];
      // Personen: Anna nahm an beiden Besprechungen teil, Bernd an einer.
      w.__people = [
        {
          id: "h1",
          name: "Anna Berg",
          email: "anna@firma.de",
          company: "firma.de",
          is_self: false,
          meeting_count: 2,
        },
        {
          id: "h2",
          name: "Bernd Alt",
          email: "bernd@kunde.de",
          company: "kunde.de",
          is_self: false,
          meeting_count: 1,
        },
        {
          id: "h3",
          name: "Bernd Altmann",
          email: null,
          company: null,
          is_self: false,
          meeting_count: 1,
        },
        {
          id: "h9",
          name: "Patrick Wolff",
          email: "ich@wolff.de",
          company: "wolff.de",
          is_self: true,
          meeting_count: 2,
        },
      ];
      const part = (id: string, role: string, source: string) => {
        const p = w.__people.find((x: any) => x.id === id);
        return {
          human_id: id,
          name: p.name,
          email: p.email,
          company: p.company,
          role,
          source,
          is_self: p.is_self,
          meeting_count: p.meeting_count,
        };
      };
      w.__participants = {
        m1: [
          part("h1", "organizer", "calendar"),
          part("h2", "attendee", "calendar"),
          part("h9", "attendee", "calendar"),
        ],
        m2: [],
      } as Record<string, any[]>;
      w.__upcoming = [
        {
          source_id: "ics-1",
          all_day: false,
          cancelled: false,
          location: null,
          join_url: null,
          description: null,
          attendees: [
            {
              email: "anna@firma.de",
              name: "Anna Berg",
              organizer: true,
              is_self: false,
              partstat: null,
            },
            {
              email: "bernd@kunde.de",
              name: "Bernd Alt",
              organizer: false,
              is_self: false,
              partstat: null,
            },
          ],
          key: "ics-1:serie:1",
          uid: "serie",
          title: "Jour fixe Vertrieb",
          starts_at: start,
          ends_at: start + 3_600_000,
        },
      ];
      w.__brief = {
        event_key: "ics-1:serie:1",
        event_title: "Jour fixe Vertrieb",
        names: ["Anna Berg", "Bernd Alt"],
        shared_meetings: 2,
        filter: {
          meeting_ids: ["m2", "m1"],
          folder_id: null,
          person: null,
          person_id: null,
          from: null,
          to: null,
          event_uid: "serie",
        },
        recipe_id: "builtin:vorbereitung-termin",
        recipe_var: "teilnehmende",
        recipe_value: "Anna Berg, Bernd Alt",
        thread_id: null,
      };
      w.__pendingBrief = null;
      w.__threadMessages = {};
      w.__threads = [];
      w.__askAnswer = null;
      w.__recipes = [
        {
          id: "builtin:vorbereitung-termin",
          title: "Vorbereitung auf den Termin mit {{teilnehmende}}",
          builtin: true,
          spec: {
            version: 1,
            prompt: "Bereite mich auf den Termin mit {{teilnehmende}} vor.",
            variables: [
              {
                name: "teilnehmende",
                label: "Teilnehmende",
                kind: "text",
                required: true,
                default: null,
              },
            ],
            scope: "global",
            live_ok: false,
          },
          updated_at: 0,
        },
      ];
      w.__emit = (event: string, payload: unknown) =>
        (listeners[event] ?? []).forEach((h) =>
          callbacks.get(h)?.({ event, id: 0, payload }),
        );

      Object.assign(window, {
        __TAURI_OS_PLUGIN_INTERNALS__: {
          platform: "windows",
          os_type: "windows",
          family: "windows",
          arch: "x86_64",
          version: "11",
          eol: "\r\n",
        },
        __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: () => {} },
        __TAURI_INTERNALS__: {
          metadata: {
            currentWindow: { label: "main" },
            currentWebview: { label: "main" },
          },
          transformCallback: (fn: (e: unknown) => void) => {
            callbacks.set(++callback, fn);
            return callback;
          },
          unregisterCallback: (id: number) => callbacks.delete(id),
          convertFileSrc: (p: string) => p,
          invoke: async (cmd: string, args: Record<string, any> = {}) => {
            w.__calls.push({ cmd, args: JSON.parse(JSON.stringify(args)) });
            switch (cmd) {
              case "get_app_settings":
              case "get_default_settings":
                return w.__settings;
              case "plugin:os|locale":
                return "de-DE";
              case "plugin:app|version":
                return "0.14.0";
              case "plugin:event|listen": {
                if (w.__listenFail === args.event) throw "listen_failed";
                (listeners[args.event as string] ??= []).push(
                  args.handler as number,
                );
                const eventId = ++callback;
                handlerOf.set(eventId, {
                  event: args.event as string,
                  handler: args.handler as number,
                });
                return eventId;
              }
              case "plugin:event|unlisten": {
                const entry = handlerOf.get(args.eventId as number);
                if (entry) {
                  listeners[entry.event] = (
                    listeners[entry.event] ?? []
                  ).filter((h) => h !== entry.handler);
                  handlerOf.delete(args.eventId as number);
                }
                return null;
              }
              case "meetings_is_recording":
                return w.__recording ?? false;
              case "meetings_recording_id":
                return w.__recording ? "m1" : null;
              case "meetings_recording_position":
                return w.__recording
                  ? { meeting_id: "m1", position_ms: 195_000 }
                  : null;
              // Speichert wirklich: erneutes Laden liefert den letzten Stand.
              case "meeting_notes_save": {
                w.__notes ??= {};
                const revision = (w.__notes[args.meetingId]?.revision ?? 0) + 1;
                w.__notes[args.meetingId] = {
                  meeting_id: args.meetingId,
                  blocks: args.blocks,
                  revision,
                  updated_at: revision,
                };
                return { revision, updated_at: revision };
              }
              case "meetings_list":
                return w.__meetings;
              case "meetings_get":
                return (
                  w.__meetings.find((m: any) => m.id === args.meetingId) ?? null
                );
              case "meetings_search": {
                const f = args.filter;
                const list = w.__meetings.filter(
                  (m: any) =>
                    !f.person_id ||
                    (w.__participants[m.id] ?? []).some(
                      (p: any) => p.human_id === f.person_id,
                    ),
                );
                return {
                  items: list.map((m: any) => ({
                    meeting: m,
                    snippet: null,
                    hit_source: null,
                  })),
                  total: list.length,
                  truncated: false,
                };
              }
              case "meeting_folders_list":
                return [];
              case "meetings_get_segments":
                return [
                  {
                    segment_index: 0,
                    text: "Guten Morgen.",
                    start_ms: 0,
                    end_ms: 3000,
                    channel: 0,
                    speaker_index: null,
                  },
                ];
              case "meetings_segment_epoch":
                return 1;
              case "meetings_get_documents":
                if (w.__docsHold)
                  await new Promise((r) => (w.__releaseDocs = r));
                if (w.__failDocs) throw "io_error";
                return args.meetingId === "m1" ? (w.__documents ?? []) : [];
              case "meeting_notes_update_enhanced": {
                w.__speichertJetzt = (w.__speichertJetzt ?? 0) + 1;
                w.__speichertHoechstens = Math.max(
                  w.__speichertHoechstens ?? 0,
                  w.__speichertJetzt,
                );
                if (w.__updateHold)
                  await new Promise((r) => (w.__releaseUpdate = r));
                w.__speichertJetzt -= 1;
                if (w.__failUpdate) throw "io_error";
                const doc = w.__documents.find(
                  (d: any) => d.id === args.documentId,
                );
                if (args.expectedUpdatedAt !== doc.updated_at)
                  throw "stale_document";
                const notes = structuredClone(args.notes);
                let nr = Math.max(
                  0,
                  ...notes.sections
                    .flatMap((s: any) => s.entries)
                    .map((e: any) => Number(/^E(\d+)$/.exec(e.id)?.[1] ?? 0)),
                );
                for (const s of notes.sections)
                  for (const e of s.entries)
                    if (e.id.startsWith("new-")) e.id = `E${++nr}`;
                w.__documents = w.__documents.map((d: any) =>
                  d === doc
                    ? {
                        ...d,
                        body: JSON.stringify(notes),
                        updated_at: d.updated_at + 1,
                      }
                    : d,
                );
                return w.__documents.find((d: any) => d.id === doc.id);
              }
              case "action_items_list":
              case "meeting_speakers_list":
              case "meeting_speaker_notices":
                return [];
              case "meeting_notes_get":
                return (
                  w.__notes?.[args.meetingId] ?? {
                    meeting_id: args.meetingId,
                    blocks: [],
                    revision: 0,
                    updated_at: 0,
                  }
                );
              // Personen
              case "meeting_participants":
                return w.__participants[args.meetingId] ?? [];
              case "people_list": {
                const q = (args.query ?? "").toLowerCase();
                return w.__people.filter(
                  (p: any) => !q || p.name.toLowerCase().includes(q),
                );
              }
              case "people_get": {
                const p = w.__people.find((x: any) => x.id === args.id);
                if (!p) throw "person_not_found";
                return {
                  ...p,
                  other_emails: [],
                  recent_meetings: [],
                };
              }
              case "people_update": {
                const p = w.__people.find((x: any) => x.id === args.id);
                if (!p) throw "person_not_found";
                if (!String(args.name).trim()) throw "person_name_invalid";
                if (
                  args.email &&
                  w.__people.some(
                    (x: any) => x.id !== args.id && x.email === args.email,
                  )
                )
                  throw "person_email_taken";
                p.name = String(args.name).trim();
                if (args.email !== null) p.email = args.email || null;
                for (const list of Object.values(w.__participants) as any[]) {
                  for (const row of list)
                    if (row.human_id === args.id) {
                      row.name = p.name;
                      row.email = p.email;
                    }
                }
                return null;
              }
              case "people_merge": {
                const gone = w.__people.find((x: any) => x.id === args.gone);
                const keep = w.__people.find((x: any) => x.id === args.keep);
                if (!gone || !keep) throw "person_not_found";
                keep.meeting_count = Math.max(
                  keep.meeting_count,
                  gone.meeting_count,
                );
                w.__people = w.__people.filter((x: any) => x.id !== args.gone);
                for (const key of Object.keys(w.__participants)) {
                  const rows = w.__participants[key];
                  const seen = new Set<string>();
                  w.__participants[key] = rows
                    .map((row: any) =>
                      row.human_id === args.gone
                        ? {
                            ...row,
                            human_id: keep.id,
                            name: keep.name,
                            email: keep.email,
                          }
                        : row,
                    )
                    .filter((row: any) => {
                      if (seen.has(row.human_id)) return false;
                      seen.add(row.human_id);
                      return true;
                    });
                }
                return null;
              }
              // Brief
              case "people_brief_info":
                if (args.eventKey !== w.__brief.event_key)
                  throw "calendar_event_not_found";
                return w.__brief;
              case "people_brief_open":
                w.__pendingBrief = args.eventKey;
                return null;
              case "people_brief_pending": {
                const key = w.__pendingBrief;
                w.__pendingBrief = null;
                return key;
              }
              // Chat
              case "meeting_chat_ask":
                return (
                  w.__askAnswer ?? {
                    thread_id: "t-brief",
                    message_id: "a1",
                    text: "Der Brief.",
                    citations: [],
                    coverage: {
                      meetings_in_scope: 2,
                      meetings_with_hits: 2,
                      meetings_read: 2,
                      excerpts_read: 4,
                      lexical_only: true,
                      rounds: 1,
                      truncated: false,
                      live: false,
                      dropped_citations: 0,
                      cpu_limited: false,
                    },
                    not_found: false,
                    uncited: false,
                  }
                );
              case "meeting_chat_cancel":
                return true;
              case "meeting_chat_threads":
                return w.__threads;
              case "meeting_chat_thread":
                return w.__threadMessages[args.threadId] ?? [];
              case "chat_recipes_list":
                return w.__recipes;
              // Kalender
              case "calendar_sources_list":
                return [
                  {
                    id: "ics-1",
                    kind: "ics",
                    label: "Outlook",
                    account_hint: "outlook.office365.com",
                    enabled: true,
                    has_attendee_data: true,
                    last_sync_at: 1,
                    last_ok_at: 1,
                    last_error: null,
                    event_count: 1,
                  },
                ];
              case "calendar_upcoming":
                return w.__upcoming;
              case "calendar_suggest_event":
                return null;
              case "get_selected_model":
                return "";
              case "tts_server_status":
                return { phase: "stopped", message: null };
              case "get_custom_sounds":
                return { start: false, stop: false };
              case "pages_list":
              case "page_files":
              case "tts_list_voices":
              case "tts_list_voice_infos":
              case "llm_ps":
              case "tts_reading_list":
              case "tts_list_downloads":
              case "llm_local_list":
              case "meeting_templates_list":
                return [];
            }
            if (
              cmd.includes("permission") ||
              cmd.includes("history") ||
              cmd.includes("models") ||
              cmd.includes("devices")
            )
              return cmd.includes("permission") ? true : [];
            return null;
          },
        },
      });
      localStorage.setItem("lva.ui.settings.tab", "dictation");
    },
    { start: START },
  );
});

const openRecordings = async (page: Page) => {
  await page.setViewportSize({ width: 1280, height: 1000 });
  await page.goto("/");
  await page.getByRole("button", { name: "Gespräche", exact: true }).click();
};

const kiNotiz = () => {
  const flags = { needs_review: false, edited: false, unsourced: false };
  const notes = {
    format: "enhanced@1",
    template_id: "builtin:vertrieb",
    template_title: "Kundengespräch / Vertrieb",
    segment_epoch: 1,
    sections: [
      {
        id: "kernpunkte",
        title: "Kernpunkte",
        kind: "text",
        entries: [
          {
            id: "E1",
            origin: "ai",
            text: "Preis zu hoch",
            note_id: null,
            source_segment_ids: [],
            assignee: null,
            due: null,
            flags,
          },
        ],
      },
    ],
    stats: {
      user_notes_total: 0,
      user_notes_by_model: 0,
      user_notes_by_fallback: 0,
      ai_entries: 1,
      ai_entries_sourced: 0,
      dropped_source_ids: 0,
      chunks_total: 1,
      chunks_failed: [],
      single_pass: true,
    },
  };
  const w = window as any;
  w.__documents = [
    {
      id: "d1",
      meeting_id: "m1",
      kind: "enhanced_notes",
      body_format: "enhanced@1",
      body: JSON.stringify(notes),
      version: 1,
      created_at: 1790000700,
      template_id: "builtin:vertrieb",
      updated_at: 100,
    },
  ];
};

const openDetail = async (page: Page) => {
  await openRecordings(page);
  await meetingRow(page, "Kundentermin Meyer").click();
  await expect(page.getByTestId("participants-chip")).toBeVisible();
};

// G4: ein Chip "N Teilnehmende: ..." im Kopf; ein Klick oeffnet das Popover mit
// einer Zeile je Person (Filter, Fragen, Entfernen) und dem Feld zum Hinzufuegen.
const openPeople = async (page: Page) => {
  await page.getByTestId("participants-chip").click();
  await expect(page.getByTestId("participants-popover")).toBeVisible();
};

const chip = (page: Page, name: string) =>
  page.getByTestId("participant-row").filter({ hasText: name });

// ---------------------------------------------------------------------------
// Reine Logik
// ---------------------------------------------------------------------------

test.describe("Personen Logik", () => {
  test("Fehlercodes werden übersetzt, Unbekanntes wird allgemein", () => {
    expect(peopleErrorKey("person_email_taken")).toBe(
      "meetings.people.errors.emailTaken",
    );
    expect(peopleErrorKey("person_not_found: x")).toBe(
      "meetings.people.errors.notFound",
    );
    expect(peopleErrorKey("kaputt")).toBe("meetings.people.errors.failed");
  });

  test("Initialen und Reihenfolge (ich zuletzt)", () => {
    expect(initials("Anna Berg")).toBe("AB");
    expect(initials("  clara  ")).toBe("C");
    expect(initials("")).toBe("");
    const list = [
      { n: "ich", is_self: true },
      { n: "a", is_self: false },
      { n: "b", is_self: false },
    ];
    expect(orderParticipants(list).map((p) => p.n)).toEqual(["a", "b", "ich"]);
  });
});

// ---------------------------------------------------------------------------
// Personen (P5d)
// ---------------------------------------------------------------------------

test.describe("Personen", () => {
  test("Teilnehmenden-Chip: Organisator vorn, „ich“ am Ende und gekennzeichnet", async ({
    page,
  }) => {
    await openDetail(page);
    await expect(page.getByTestId("participants-chip")).toHaveText(
      /^3 Teilnehmende:\s*Anna Berg, Bernd Alt, Patrick Wolff \(ich\)$/,
    );
    await openPeople(page);
    const chips = page.getByTestId("participant-row");
    await expect(chips).toHaveCount(3);
    await expect(chips.nth(0)).toContainText("Anna Berg");
    await expect(chips.nth(0)).toHaveAttribute("data-role", "organizer");
    await expect(chips.nth(1)).toContainText("Bernd Alt");
    await expect(chips.nth(2)).toContainText("Patrick Wolff");
    await expect(chips.nth(2)).toContainText("(ich)");
    expect((await calls(page, "meeting_participants"))[0].args).toEqual({
      meetingId: "m1",
    });
  });

  test("Besprechung ohne Teilnehmende bietet das Hinzufuegen an", async ({
    page,
  }) => {
    await openRecordings(page);
    await meetingRow(page, "Teamrunde").click();
    await expect(page.locator('[data-segment-index="0"]')).toBeVisible();
    const chip = page.getByTestId("participants-chip");
    await expect(chip).toHaveText("Teilnehmende hinzufügen");
    await expect(chip).toHaveAttribute("data-count", "0");
    await chip.click();
    await expect(page.getByTestId("participants-list")).toHaveCount(0);
    await expect(page.getByTestId("participant-add-input")).toBeVisible();
  });

  test("Klick auf den Chip: Popover mit Rolle, E-Mail, Firma und Besprechungen je Person", async ({
    page,
  }) => {
    await openDetail(page);
    await openPeople(page);
    const pop = page.getByTestId("participants-popover");
    const anna = chip(page, "Anna Berg");
    await expect(anna.getByTestId("participant-name")).toHaveText("Anna Berg");
    await expect(anna).toContainText("Organisator");
    await expect(anna).toContainText("Aus dem Kalender");
    await expect(anna).toContainText("anna@firma.de");
    await expect(anna).toContainText("firma.de");
    await expect(anna.getByTestId("person-meetings")).toHaveAttribute(
      "aria-label",
      "2 Besprechungen mit Anna Berg",
    );
    // Das Popover steht sichtbar unter dem Chip, nicht ausserhalb des Fensters.
    await expect
      .poll(async () => (await pop.boundingBox())?.y ?? -1)
      .toBeGreaterThan(0);
    const box = (await pop.boundingBox())!;
    const chipBox = (await page
      .getByTestId("participants-chip")
      .boundingBox())!;
    expect(box.y).toBeGreaterThanOrEqual(chipBox.y + chipBox.height);
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.y + box.height).toBeLessThanOrEqual(1000);
    await page.keyboard.press("Escape");
    await expect(pop).toBeHidden();
    await expect(page.getByTestId("participants-chip")).toBeFocused();
    // Eine Person mit einer Besprechung nennt es in der Einzahl.
    await openPeople(page);
    await expect(
      chip(page, "Bernd Alt").getByTestId("person-meetings"),
    ).toHaveAttribute("aria-label", "1 Besprechung mit Bernd Alt");
  });

  test("„Besprechungen mit …“ grenzt die Liste ein (Personen-Chip, person_id)", async ({
    page,
  }) => {
    await openDetail(page);
    await openPeople(page);
    await chip(page, "Bernd Alt").getByTestId("person-meetings").click();
    // Die Liste links zeigt den Chip "Person: Bernd Alt"; die Detailansicht
    // bleibt daneben offen.
    const list = page.getByTestId("rec-sessions");
    await expect(page.getByTestId("person-filter-chip")).toContainText(
      "Person: Bernd Alt",
    );
    await expect(
      list.getByText("Kundentermin Meyer", { exact: true }),
    ).toBeVisible();
    await expect(list.getByText("Teamrunde", { exact: true })).toHaveCount(0);
    const search = await calls(page, "meetings_search");
    expect(search[search.length - 1].args.filter).toMatchObject({
      person_id: "h2",
    });
    // Chip entfernen: alle Besprechungen wieder.
    await page.getByTestId("person-filter-remove").click();
    await expect(page.getByTestId("person-filter-chip")).toHaveCount(0);
    await expect(list.getByText("Teamrunde", { exact: true })).toBeVisible();
  });

  for (const breite of [1400, 800, 480])
    test(`„Besprechungen mit …“ lässt Besprechung und Eingaben stehen (${breite} px)`, async ({
      page,
    }) => {
      await openDetail(page);
      await page
        .getByRole("tab", { name: "Meine Notizen", exact: true })
        .click();
      await page.setViewportSize({ width: breite, height: 900 });
      await page.getByTestId("note-starter").click();
      await page.keyboard.type("Angebot bis Freitag");
      // Marke am Bereich der Besprechung: wird er neu aufgebaut, ist sie weg.
      await page
        .getByTestId("participants-chip")
        .evaluate((el) => el.setAttribute("data-marke", "1"));
      await openPeople(page);
      await chip(page, "Bernd Alt").getByTestId("person-meetings").click();
      // Chip und Treffer sind zu sehen, ohne dass die Besprechung schließt.
      const list = page.getByTestId("rec-sessions");
      await expect(list.getByTestId("person-filter-chip")).toBeVisible();
      await expect(
        list.getByText("Kundentermin Meyer", { exact: true }),
      ).toBeVisible();
      await expect(list.getByText("Teamrunde", { exact: true })).toHaveCount(0);
      await expect(page.locator('[data-marke="1"]')).toHaveCount(1);
      await expect(
        page.getByRole("textbox", { name: "Notiz", exact: true }),
      ).toHaveValue("Angebot bis Freitag");
      await expect
        .poll(async () => {
          const last = (await calls(page, "meeting_notes_save")).at(-1);
          return [
            (last?.args as any)?.meetingId,
            (last?.args as any)?.blocks?.[0]?.text,
          ];
        })
        .toEqual(["m1", "Angebot bis Freitag"]);
    });

  test("„Besprechungen mit …“ lässt eine laufende Aufnahme weiterlaufen", async ({
    page,
  }) => {
    await page.addInitScript(() => {
      (window as any).__recording = true;
    });
    await openDetail(page);
    await expect(page.getByTestId("rec-live")).toHaveAttribute(
      "data-state",
      "recording",
    );
    await openPeople(page);
    await chip(page, "Bernd Alt").getByTestId("person-meetings").click();
    await expect(page.getByTestId("person-filter-chip")).toBeVisible();
    await page.waitForTimeout(500);
    await expect(page.getByTestId("rec-live")).toHaveAttribute(
      "data-state",
      "recording",
    );
    expect(await calls(page, "meetings_stop")).toHaveLength(0);
    expect(await calls(page, "meetings_pause")).toHaveLength(0);
  });

  test("Verspätete Abfrage nach A → B öffnet A nicht wieder und lässt den Entwurf in B stehen", async ({
    page,
  }) => {
    await openDetail(page);
    await page.evaluate(() => {
      const w = window as any;
      const invoke = w.__TAURI_INTERNALS__.invoke;
      w.__TAURI_INTERNALS__.invoke = async (cmd: string, args: any) => {
        // Nur die Abfrage zu A wartet; B lädt beim Öffnen selbst.
        if (cmd !== "meetings_get" || args.meetingId !== "m1")
          return invoke(cmd, args);
        await new Promise((r) => (w.__releaseGet = r));
        const antwort = await invoke(cmd, args);
        // Zwei Makrotasks nach der Antwort ist sie im Fenster verarbeitet.
        setTimeout(() => setTimeout(() => (w.__getDone = antwort?.id), 0), 0);
        return antwort;
      };
      w.__emit("meeting-event", {
        kind: "state",
        meeting_id: "m1",
        status: "ready",
      });
    });
    await expect
      .poll(() => page.evaluate(() => typeof (window as any).__releaseGet))
      .toBe("function");
    await meetingRow(page, "Teamrunde").click();
    await expect(page.getByTestId("participants-chip")).toHaveText(
      "Teilnehmende hinzufügen",
    );
    await page.getByRole("tab", { name: "Meine Notizen", exact: true }).click();
    await page.getByTestId("note-starter").click();
    await page.keyboard.type("Entwurf in B");
    await page.evaluate(() => {
      const w = window as any;
      w.__releaseGet();
    });
    await expect
      .poll(() => page.evaluate(() => (window as any).__getDone))
      .toBe("m1");
    await expect(page.getByTestId("participants-chip")).toHaveText(
      "Teilnehmende hinzufügen",
    );
    await expect(page.getByText("Entwurf in B")).toBeVisible();
  });

  test("Statuswechsel laden genau diese Besprechung, und nur die jüngste Antwort gilt", async ({
    page,
  }) => {
    await openDetail(page);
    // Wie bei mehr als 200 Besprechungen: die Liste enthält m1 nicht. Jede
    // Antwort auf meetings_get wartet, bis der Test sie freigibt.
    await page.evaluate(() => {
      const w = window as any;
      w.__offen = [];
      w.__fertig = 0;
      const invoke = w.__TAURI_INTERNALS__.invoke;
      w.__TAURI_INTERNALS__.invoke = async (cmd: string, args: any) => {
        if (cmd === "meetings_list")
          return w.__meetings.filter((m: any) => m.id !== "m1");
        if (cmd !== "meetings_get") return invoke(cmd, args);
        const stand = { ...(await invoke(cmd, args)) };
        await new Promise<void>((r) => w.__offen.push(r));
        setTimeout(() => setTimeout(() => (w.__fertig += 1), 0), 0);
        return stand;
      };
    });
    const wechsel = (status: string) =>
      page.evaluate((status) => {
        const w = window as any;
        w.__meetings.find((m: any) => m.id === "m1").status = status;
        w.__emit("meeting-event", { kind: "state", meeting_id: "m1", status });
      }, status);
    const offen = () => page.evaluate(() => (window as any).__offen.length);
    const freigeben = (i: number) =>
      page.evaluate((i) => (window as any).__offen[i](), i);
    const fertig = () => page.evaluate(() => (window as any).__fertig);

    await wechsel("queued");
    await expect.poll(offen).toBe(1);
    await wechsel("processing");
    await expect.poll(offen).toBe(2);
    await freigeben(1);
    const status = page.getByTestId("status-chip");
    await expect(status).toHaveAttribute("data-state", "processing");
    // Die ältere Antwort (queued) kommt zuletzt und ändert nichts mehr.
    await freigeben(0);
    await expect.poll(fertig).toBe(2);
    await expect(status).toHaveAttribute("data-state", "processing");
  });

  const tippeInKiNotiz = async (page: Page) => {
    await openDetail(page);
    await page.getByRole("tab", { name: "Protokoll", exact: true }).click();
    await page.getByRole("tab", { name: "KI-Notizen", exact: true }).click();
    const entry = page.locator(
      '[data-testid=enhanced-entry][data-entry-id="E1"]',
    );
    await entry.getByTestId("entry-text").click();
    await expect(entry.getByTestId("entry-editor")).toBeFocused();
    await page.keyboard.type(" (geprüft)");
    return entry;
  };
  const gespeicherterText = (page: Page) =>
    page.evaluate(
      () =>
        JSON.parse((window as any).__documents[0].body).sections[0].entries[0]
          .text,
    );
  const treffer = (page: Page, titel: string) =>
    page
      .getByTestId("person-meetings-list")
      .getByTestId("project-meeting-row")
      .filter({ has: page.getByText(titel, { exact: true }) });
  /** Trefferliste mit einer zweiten Besprechung derselben Person. */
  const filtereNachBernd = async (page: Page) => {
    await page.evaluate(() => {
      const w = window as any;
      w.__participants.m2 = w.__participants.m1;
    });
    await openPeople(page);
    await chip(page, "Bernd Alt").getByTestId("person-meetings").click();
    await expect(treffer(page, "Teamrunde")).toBeVisible();
  };
  const titel = (page: Page) => page.getByTestId("meeting-title");

  test("Öffnen während eines Listenabrufs zeigt den aktuellen Status", async ({
    page,
  }) => {
    await openDetail(page);
    await filtereNachBernd(page);
    // Ab jetzt hängt jeder Listenabruf: die Zeile behält ihren alten Stand.
    await page.evaluate(() => {
      const w = window as any;
      const invoke = w.__TAURI_INTERNALS__.invoke;
      w.__listenHaengen = 0;
      w.__TAURI_INTERNALS__.invoke = (cmd: string, args: any) => {
        if (cmd !== "meetings_list" && cmd !== "meetings_search")
          return invoke(cmd, args);
        w.__listenHaengen += 1;
        return new Promise(() => {});
      };
      const m = w.__meetings.find((m: any) => m.id === "m2");
      w.__meetings[w.__meetings.indexOf(m)] = { ...m, status: "processing" };
      w.__emit("meeting-event", {
        kind: "state",
        meeting_id: "m2",
        status: "processing",
      });
    });
    await expect
      .poll(() => page.evaluate(() => (window as any).__listenHaengen))
      .toBeGreaterThan(0);
    await treffer(page, "Teamrunde").click();
    await expect(titel(page)).toContainText("Teamrunde");
    await expect(page.getByTestId("status-chip")).toHaveAttribute(
      "data-state",
      "processing",
    );
  });

  test("Klick auf einen anderen Treffer: scheitert das Speichern, bleibt die Besprechung samt Entwurf offen", async ({
    page,
  }) => {
    await page.addInitScript(kiNotiz);
    await page.addInitScript(() => ((window as any).__failUpdate = true));
    const entry = await tippeInKiNotiz(page);
    await filtereNachBernd(page);
    await treffer(page, "Teamrunde").click();
    await expect(
      page.getByText("Die KI-Notizen ließen sich nicht sichern", {
        exact: false,
      }),
    ).toBeVisible();
    await expect(titel(page)).toContainText("Kundentermin Meyer");
    await expect(entry).toContainText("Preis zu hoch (geprüft)");
    // Wieder erreichbar: derselbe Klick sichert und wechselt.
    await page.evaluate(() => ((window as any).__failUpdate = false));
    await treffer(page, "Teamrunde").click();
    await expect(titel(page)).toContainText("Teamrunde");
    expect(await gespeicherterText(page)).toBe("Preis zu hoch (geprüft)");
  });

  test("Klick auf einen anderen Treffer wartet auf das laufende Speichern", async ({
    page,
  }) => {
    await page.addInitScript(kiNotiz);
    await page.addInitScript(() => ((window as any).__updateHold = true));
    await tippeInKiNotiz(page);
    await filtereNachBernd(page);
    await treffer(page, "Teamrunde").click();
    await expect
      .poll(() => page.evaluate(() => !!(window as any).__releaseUpdate))
      .toBe(true);
    await expect(titel(page)).toContainText("Kundentermin Meyer");
    await page.evaluate(() => {
      const w = window as any;
      w.__updateHold = false;
      w.__releaseUpdate();
    });
    await expect(titel(page)).toContainText("Teamrunde");
    expect(await gespeicherterText(page)).toBe("Preis zu hoch (geprüft)");
  });

  test("Klick auf einen anderen Treffer: war ein anderes Fenster schneller, bleibt die Besprechung mit beiden Ständen offen", async ({
    page,
  }) => {
    await page.addInitScript(kiNotiz);
    await page.addInitScript(() => ((window as any).__updateHold = true));
    const entry = await tippeInKiNotiz(page);
    await filtereNachBernd(page);
    await expect
      .poll(() => page.evaluate(() => !!(window as any).__releaseUpdate))
      .toBe(true);
    // Das Sichern läuft noch, da speichert das andere Fenster einen Eintrag.
    await page.evaluate(() => {
      const w = window as any;
      const doc = w.__documents[0];
      const notes = JSON.parse(doc.body);
      const [erster] = notes.sections[0].entries;
      notes.sections[0].entries.push({
        ...erster,
        id: "E2",
        text: "Aus dem anderen Fenster",
      });
      w.__documents = [
        { ...doc, body: JSON.stringify(notes), updated_at: 200 },
      ];
    });
    await treffer(page, "Teamrunde").click();
    await page.evaluate(() => {
      const w = window as any;
      w.__updateHold = false;
      w.__releaseUpdate();
    });
    await expect(
      page.getByText("Die KI-Notizen ließen sich nicht sichern", {
        exact: false,
      }),
    ).toBeVisible();
    await expect(titel(page)).toContainText("Kundentermin Meyer");
    await expect(
      page.getByText("Die KI-Notizen wurden zwischenzeitlich geändert", {
        exact: false,
      }),
    ).toBeVisible();
    await expect(entry).toContainText("Preis zu hoch (geprüft)");
    await expect(
      page.locator('[data-testid=enhanced-entry][data-entry-id="E2"]'),
    ).toContainText("Aus dem anderen Fenster");
    await expect(page.getByTestId("person-filter-chip")).toContainText(
      "Person: Bernd Alt",
    );
    // Der Hinweis hält nur einmal auf: derselbe Klick wechselt jetzt.
    await treffer(page, "Teamrunde").click();
    await expect(titel(page)).toContainText("Teamrunde");
    expect(
      await page.evaluate(() =>
        JSON.parse((window as any).__documents[0].body).sections[0].entries.map(
          (e: any) => e.text,
        ),
      ),
    ).toEqual(["Preis zu hoch (geprüft)", "Aus dem anderen Fenster"]);
  });

  test("Klick auf einen anderen Treffer: hängt das Speichern, bleibt die Besprechung nach der Frist offen", async ({
    page,
  }) => {
    await page.addInitScript(kiNotiz);
    await page.addInitScript(() => ((window as any).__updateHold = true));
    const entry = await tippeInKiNotiz(page);
    await filtereNachBernd(page);
    await treffer(page, "Teamrunde").click();
    await expect(
      page.getByText("Die KI-Notizen ließen sich nicht sichern", {
        exact: false,
      }),
    ).toBeVisible({ timeout: 12_000 });
    await expect(titel(page)).toContainText("Kundentermin Meyer");
    await expect(entry).toContainText("Preis zu hoch (geprüft)");
    await expect(page.getByTestId("person-filter-chip")).toContainText(
      "Person: Bernd Alt",
    );
    // Die späte Antwort sichert noch, wechselt aber nicht mehr von selbst.
    await page.evaluate(() => {
      const w = window as any;
      w.__updateHold = false;
      w.__releaseUpdate();
    });
    await expect(page.getByTestId("enhanced-status")).toHaveAttribute(
      "data-status",
      "saved",
    );
    await expect(titel(page)).toContainText("Kundentermin Meyer");
    expect(await gespeicherterText(page)).toBe("Preis zu hoch (geprüft)");
    await treffer(page, "Teamrunde").click();
    await expect(titel(page)).toContainText("Teamrunde");
  });

  test("Personenfilter A, dann B: die verspätete Antwort zu A ändert die Liste zu B nicht", async ({
    page,
  }) => {
    await openDetail(page);
    await page.evaluate(() => {
      const w = window as any;
      const person = (name: string) =>
        w.__participants.m1.find((p: any) => p.name === name);
      const m2 = w.__meetings.find((m: any) => m.id === "m2");
      w.__meetings.push({ ...m2, id: "m3", title: "Nachbesprechung" });
      w.__participants.m2 = [person("Anna Berg")];
      w.__participants.m3 = [person("Bernd Alt")];
      const invoke = w.__TAURI_INTERNALS__.invoke;
      w.__TAURI_INTERNALS__.invoke = async (cmd: string, args: any) => {
        const antwort = await invoke(cmd, args);
        if (
          cmd !== "meetings_search" ||
          args.filter.person_id !== person("Bernd Alt").human_id
        )
          return antwort;
        await new Promise<void>((r) => (w.__releaseA = r));
        // Zwei Makrotasks nach der Antwort ist sie im Fenster verarbeitet.
        setTimeout(() => setTimeout(() => (w.__aDa = true), 0), 0);
        return antwort;
      };
    });
    await openPeople(page);
    await chip(page, "Bernd Alt").getByTestId("person-meetings").click();
    await expect
      .poll(() => page.evaluate(() => typeof (window as any).__releaseA))
      .toBe("function");
    await openPeople(page);
    await chip(page, "Anna Berg").getByTestId("person-meetings").click();
    await expect(treffer(page, "Teamrunde")).toBeVisible();
    await page.evaluate(() => (window as any).__releaseA());
    await expect
      .poll(() => page.evaluate(() => (window as any).__aDa))
      .toBe(true);
    await expect(page.getByTestId("person-filter-chip")).toContainText(
      "Person: Anna Berg",
    );
    await expect(treffer(page, "Teamrunde")).toBeVisible();
    await expect(treffer(page, "Nachbesprechung")).toHaveCount(0);
  });

  test("Nach A → B gescheitert und Klick auf C wirkt „Ohne Sichern wechseln“ zu B nicht mehr", async ({
    page,
  }) => {
    await page.addInitScript(kiNotiz);
    await page.addInitScript(() => ((window as any).__failUpdate = true));
    const entry = await tippeInKiNotiz(page);
    await page.evaluate(() => {
      const w = window as any;
      const m2 = w.__meetings.find((m: any) => m.id === "m2");
      w.__meetings.push({ ...m2, id: "m3", title: "Nachbesprechung" });
      w.__participants.m3 = w.__participants.m1;
    });
    await filtereNachBernd(page);
    await treffer(page, "Teamrunde").click();
    const knopf = page.getByRole("button", { name: "Ohne Sichern wechseln" });
    await expect(knopf).toBeVisible();
    await page.evaluate(() => ((window as any).__updateHold = true));
    // Klick auf C und sofort der alte Knopf, noch bevor er verschwinden kann.
    const alt = await knopf.elementHandle();
    await treffer(page, "Nachbesprechung").evaluate((zeile, alt) => {
      (zeile as HTMLElement).click();
      (alt as HTMLElement).click();
    }, alt);
    await expect(knopf).toHaveCount(0);
    await expect(titel(page)).toContainText("Kundentermin Meyer");
    await expect(entry).toContainText("Preis zu hoch (geprüft)");
    // Das Sichern scheitert auch für C: die neue Meldung führt zu C.
    await page.evaluate(() => {
      const w = window as any;
      w.__updateHold = false;
      w.__releaseUpdate();
    });
    await knopf.click();
    await expect(titel(page)).toContainText("Nachbesprechung");
  });

  test("Erneuter Klick auf die offene Besprechung übernimmt keine veraltete Listenzeile", async ({
    page,
  }) => {
    await openDetail(page);
    await filtereNachBernd(page);
    await page.evaluate(() => {
      const w = window as any;
      const invoke = w.__TAURI_INTERNALS__.invoke;
      const alt = w.__meetings.find((m: any) => m.id === "m1");
      w.__meetings[w.__meetings.indexOf(alt)] = {
        ...alt,
        status: "processing",
      };
      // Die Listenantwort stammt von vor dem Statuswechsel und kommt zuletzt.
      w.__TAURI_INTERNALS__.invoke = async (cmd: string, args: any) => {
        const antwort = await invoke(cmd, args);
        if (cmd !== "meetings_search") return antwort;
        await new Promise<void>((r) => (w.__releaseListe = r));
        setTimeout(() => setTimeout(() => (w.__listeDa = true), 0), 0);
        return {
          ...antwort,
          items: antwort.items.map((i: any) =>
            i.meeting.id === "m1" ? { ...i, meeting: alt } : i,
          ),
        };
      };
      w.__emit("meeting-event", {
        kind: "state",
        meeting_id: "m1",
        status: "processing",
      });
    });
    const status = page.getByTestId("status-chip");
    await expect(status).toHaveAttribute("data-state", "processing");
    await expect
      .poll(() => page.evaluate(() => !!(window as any).__releaseListe))
      .toBe(true);
    await page.evaluate(() => (window as any).__releaseListe());
    await expect
      .poll(() => page.evaluate(() => !!(window as any).__listeDa))
      .toBe(true);
    await treffer(page, "Kundentermin Meyer").click();
    await page.waitForTimeout(500);
    await expect(status).toHaveAttribute("data-state", "processing");
  });

  test("Ohne Ereignis-Hörer lädt das Öffnen trotzdem den aktuellen Status", async ({
    page,
  }) => {
    await openRecordings(page);
    const zeile = meetingRow(page, "Kundentermin Meyer");
    await expect(zeile).toBeVisible();
    await page.evaluate(() => {
      const w = window as any;
      w.__listenFail = "meeting-event";
      const i = w.__meetings.findIndex((m: any) => m.id === "m1");
      w.__meetings[i] = { ...w.__meetings[i], status: "processing" };
    });
    await zeile.click();
    await expect(page.getByTestId("status-chip")).toHaveAttribute(
      "data-state",
      "processing",
    );
  });

  // lva#1360: eine neue Fassung legt sich als erste in die Liste.
  const neueFassung = (page: Page) =>
    page.evaluate(() => {
      const w = window as any;
      w.__documents.push({ ...w.__documents[0], id: "d2", version: 2 });
      w.__emit("meeting-notes-event", {
        kind: "done",
        meeting_id: "m1",
        document_id: "d2",
      });
    });
  const fassung = (page: Page) => page.getByTestId("version-picker");

  test("Neue Fassung während des Tippens: der Entwurf steht gesichert in der alten", async ({
    page,
  }) => {
    await page.addInitScript(kiNotiz);
    const entry = await tippeInKiNotiz(page);
    await neueFassung(page);
    await expect(fassung(page)).toContainText("2");
    await expect(entry.getByTestId("entry-text")).toHaveText("Preis zu hoch");
    expect(await gespeicherterText(page)).toBe("Preis zu hoch (geprüft)");
  });

  test("Neue Fassung, Speichern scheitert: die alte bleibt mit dem Entwurf offen", async ({
    page,
  }) => {
    await page.addInitScript(kiNotiz);
    await page.addInitScript(() => ((window as any).__failUpdate = true));
    const entry = await tippeInKiNotiz(page);
    await neueFassung(page);
    await expect(fassung(page)).toBeVisible();
    await expect(page.getByTestId("enhanced-status")).toHaveAttribute(
      "data-status",
      "error",
    );
    await expect(entry).toContainText("Preis zu hoch (geprüft)");
  });

  test("Beenden wartet auf das Speichern und meldet einen offenen Entwurf", async ({
    page,
  }) => {
    await page.addInitScript(kiNotiz);
    await page.addInitScript(() => ((window as any).__failUpdate = true));
    await tippeInKiNotiz(page);
    const antworten = async () =>
      (await calls(page, "plugin:event|emit"))
        .map((c) => c.args as any)
        .filter((a) => a.event === "app-quit-ready")
        .map((a) => [a.payload.nummer, a.payload.gesichert]);
    const beenden = (nummer: number) =>
      page.evaluate(
        (n) => (window as any).__emit("app-quit-requested", n),
        nummer,
      );
    await beenden(7);
    await expect.poll(antworten).toEqual([[7, false]]);
    // Erst wenn der Kern die Antwort annimmt, erscheint die Meldung.
    const meldung = page.getByText("Local Voice bleibt offen", {
      exact: false,
    });
    await page.waitForTimeout(300);
    await expect(meldung).toHaveCount(0);
    await page.evaluate(() => (window as any).__emit("app-quit-held", 7));
    await expect(meldung).toBeVisible();
    // Der Kern antwortet erst auf Zuruf: so lange gibt es keine Freigabe.
    await page.evaluate(() => {
      const w = window as any;
      w.__failUpdate = false;
      w.__updateHold = true;
      w.__releaseUpdate = undefined;
    });
    await beenden(8);
    await expect
      .poll(() => page.evaluate(() => !!(window as any).__releaseUpdate))
      .toBe(true);
    expect(await antworten()).toEqual([[7, false]]);
    await expect(meldung).toHaveCount(0);
    await page.evaluate(() => (window as any).__releaseUpdate());
    await expect.poll(antworten).toEqual([
      [7, false],
      [8, true],
    ]);
    expect(await gespeicherterText(page)).toBe("Preis zu hoch (geprüft)");
  });

  /** Kern-Seite des Beendens; der Entwurf lässt sich nie sichern. */
  const beendenOhneSichern = async (page: Page) => {
    await page.addInitScript(kiNotiz);
    await page.addInitScript(() => ((window as any).__failUpdate = true));
    const entry = await tippeInKiNotiz(page);
    const gesendet = async (event: string) =>
      (await calls(page, "plugin:event|emit"))
        .map((c) => c.args as any)
        .filter((a) => a.event === event)
        .map((a) => a.payload);
    const kern = (event: string, nummer: number) =>
      page.evaluate(([e, n]) => (window as any).__emit(e, n), [
        event,
        nummer,
      ] as const);
    const versuch = async (nummer: number) => {
      await kern("app-quit-requested", nummer);
      await expect
        .poll(() => gesendet("app-quit-ready"))
        .toContainEqual({ nummer, gesichert: false });
    };
    const knopf = page.getByRole("button", { name: "Ohne Sichern beenden" });
    return { entry, gesendet, kern, versuch, knopf };
  };

  test("„Ohne Sichern beenden“ nennt dem Kern seinen Versuch und beendet nicht selbst", async ({
    page,
  }) => {
    const { gesendet, kern, versuch, knopf } = await beendenOhneSichern(page);
    await versuch(1);
    await versuch(2);
    await kern("app-quit-held", 1);
    await page.waitForTimeout(300);
    await expect(knopf).toHaveCount(0);
    await kern("app-quit-held", 2);
    await knopf.click();
    await expect
      .poll(() => gesendet("app-quit-discard"))
      .toEqual([{ nummer: 2 }]);
    expect(await calls(page, "plugin:process|exit")).toHaveLength(0);
  });

  test("Neue Eingabe, Freigabe durch den Kern und ein neuer Versuch schließen die Meldung", async ({
    page,
  }) => {
    const { entry, gesendet, kern, versuch, knopf } =
      await beendenOhneSichern(page);
    await versuch(1);
    await kern("app-quit-held", 1);
    await expect(knopf).toBeVisible();
    await entry.click();
    await entry.locator("textarea").fill("Preis zu hoch (neu)");
    await expect(knopf).toHaveCount(0);
    expect(await gesendet("app-quit-invalidated")).toEqual([{ nummer: 1 }]);

    await versuch(2);
    await kern("app-quit-held", 2);
    await expect(knopf).toBeVisible();
    await kern("app-quit-released", 1);
    await page.waitForTimeout(300);
    await expect(knopf).toBeVisible();
    await kern("app-quit-released", 2);
    await expect(knopf).toHaveCount(0);

    await versuch(3);
    await kern("app-quit-held", 3);
    await expect(knopf).toBeVisible();
    await kern("app-quit-requested", 4);
    await expect(knopf).toHaveCount(0);
    expect(await gesendet("app-quit-discard")).toEqual([]);
  });

  test("Ein spätes Ergebnis nach der Rücknahme überschreibt den neueren Versuch nicht", async ({
    page,
  }) => {
    const { entry, gesendet, kern, versuch, knopf } =
      await beendenOhneSichern(page);
    // Versuch 1 hängt im Speichern, der Kern nimmt ihn zurück.
    await page.evaluate(() => ((window as any).__updateHold = true));
    await kern("app-quit-requested", 1);
    await expect
      .poll(() => page.evaluate(() => !!(window as any).__releaseUpdate))
      .toBe(true);
    await kern("app-quit-released", 1);
    await kern("app-quit-requested", 2);
    await page.evaluate(() => {
      (window as any).__updateHold = false;
      (window as any).__releaseUpdate();
    });
    await expect
      .poll(() => gesendet("app-quit-ready"))
      .toEqual([{ nummer: 2, gesichert: false }]);
    await kern("app-quit-held", 2);
    await expect(knopf).toBeVisible();
    await entry.click();
    await entry.locator("textarea").fill("Preis zu hoch (neu)");
    await expect(knopf).toHaveCount(0);
    expect(await gesendet("app-quit-invalidated")).toEqual([{ nummer: 2 }]);
    await versuch(3);
  });

  test("Beenden wartet auch auf das Sichern einer eben geschlossenen Besprechung", async ({
    page,
  }) => {
    await page.addInitScript(kiNotiz);
    await page.addInitScript(() => ((window as any).__updateHold = true));
    await tippeInKiNotiz(page);
    // Andere Seite: die Ansicht schließt, ihr letztes Sichern läuft noch.
    await page
      .getByRole("navigation", { name: "Hauptnavigation" })
      .getByRole("button", { name: "Verlauf", exact: true })
      .click();
    await expect(page.getByTestId("enhanced-entry")).toHaveCount(0);
    await expect
      .poll(() => page.evaluate(() => !!(window as any).__releaseUpdate))
      .toBe(true);
    const antworten = async () =>
      (await calls(page, "plugin:event|emit")).filter(
        (c) => (c.args as any).event === "app-quit-ready",
      );
    await page.evaluate(() => (window as any).__emit("app-quit-requested", 1));
    await page.waitForTimeout(500);
    expect(await antworten()).toHaveLength(0);
    await page.evaluate(() => (window as any).__releaseUpdate());
    await expect.poll(async () => (await antworten()).length).toBe(1);
    expect(await gespeicherterText(page)).toBe("Preis zu hoch (geprüft)");
  });

  test("Gescheitertes Sichern beim Schließen: hält das Beenden auf, der Entwurf kommt beim Öffnen zurück", async ({
    page,
  }) => {
    await page.addInitScript(kiNotiz);
    await page.addInitScript(() => ((window as any).__failUpdate = true));
    await tippeInKiNotiz(page);
    const nav = page.getByRole("navigation", { name: "Hauptnavigation" });
    await nav.getByRole("button", { name: "Verlauf", exact: true }).click();
    await expect(page.getByTestId("enhanced-entry")).toHaveCount(0);
    await expect
      .poll(
        async () => (await calls(page, "meeting_notes_update_enhanced")).length,
      )
      .toBeGreaterThan(0);
    const antworten = async () =>
      (await calls(page, "plugin:event|emit"))
        .map((c) => c.args as any)
        .filter((a) => a.event === "app-quit-ready")
        .map((a) => a.payload.gesichert);
    const beenden = (nummer: number) =>
      page.evaluate(
        (n) => (window as any).__emit("app-quit-requested", n),
        nummer,
      );
    await beenden(1);
    await expect.poll(antworten).toEqual([false]);
    await page.evaluate(() => ((window as any).__failUpdate = false));
    await nav.getByRole("button", { name: "Gespräche", exact: true }).click();
    await meetingRow(page, "Kundentermin Meyer").click();
    await page.getByRole("tab", { name: "Protokoll", exact: true }).click();
    await page.getByRole("tab", { name: "KI-Notizen", exact: true }).click();
    await expect(eintrag(page)).toContainText("Preis zu hoch (geprüft)");
    await beenden(2);
    await expect.poll(antworten).toEqual([false, true]);
    expect(await gespeicherterText(page)).toBe("Preis zu hoch (geprüft)");
  });

  test("Nach „Ohne Sichern wechseln“ hält der aufgegebene Entwurf das Beenden nicht auf", async ({
    page,
  }) => {
    await page.addInitScript(kiNotiz);
    await page.addInitScript(() => ((window as any).__failUpdate = true));
    await tippeInKiNotiz(page);
    await filtereNachBernd(page);
    await treffer(page, "Teamrunde").click();
    await page.getByRole("button", { name: "Ohne Sichern wechseln" }).click();
    await expect(titel(page)).toContainText("Teamrunde");
    await page.evaluate(() => (window as any).__emit("app-quit-requested", 1));
    await expect
      .poll(async () =>
        (await calls(page, "plugin:event|emit"))
          .map((c) => c.args as any)
          .filter((a) => a.event === "app-quit-ready")
          .map((a) => a.payload.gesichert),
      )
      .toEqual([true]);
  });

  test("Neue Einträge behalten ihre endgültige Kennung, auch beim Weitertippen und bei fremdem Stand", async ({
    page,
  }) => {
    await page.addInitScript(kiNotiz);
    await oeffneKiNotizen(page);
    const gespeichert = () =>
      page.evaluate(() =>
        JSON.parse((window as any).__documents[0].body).sections[0].entries.map(
          (e: any) => `${e.id} ${e.text}`,
        ),
      );
    const neu = async (text: string) => {
      await page.getByRole("button", { name: "Eintrag hinzufügen" }).click();
      await page.keyboard.type(text);
      await page.keyboard.press("Enter");
    };
    // Beide neuen Einträge gehen in einem Vorgang hinaus: der erste hängt.
    await page.evaluate(() => ((window as any).__updateHold = true));
    await neu("Rabatt anbieten");
    await neu("Termin klären");
    // Ab hier hängt auch jedes Nachladen.
    await page.evaluate(() => {
      const w = window as any;
      w.__docsHold = true;
      w.__updateHold = false;
      w.__releaseUpdate();
    });
    await expect
      .poll(gespeichert)
      .toEqual(["E1 Preis zu hoch", "E2 Rabatt anbieten", "E3 Termin klären"]);
    // Weitertippen, während ein zweites Fenster einen Eintrag ergänzt.
    await page.getByText("Termin klären", { exact: true }).click();
    await page.keyboard.type(" bis Freitag");
    await page.evaluate(() => {
      const w = window as any;
      const doc = w.__documents[0];
      const notes = JSON.parse(doc.body);
      const entries = notes.sections[0].entries;
      entries.push({ ...entries[0], id: "E4", text: "Fremder Eintrag" });
      w.__documents = [
        {
          ...doc,
          body: JSON.stringify(notes),
          updated_at: doc.updated_at + 1,
        },
      ];
      w.__docsHold = false;
      w.__releaseDocs?.();
    });
    await page.keyboard.press("Enter");
    await expect
      .poll(gespeichert)
      .toEqual([
        "E1 Preis zu hoch",
        "E2 Rabatt anbieten",
        "E3 Termin klären bis Freitag",
        "E4 Fremder Eintrag",
      ]);
  });

  const zweiFassungen = () => {
    const w = window as any;
    const notes = JSON.parse(w.__documents[0].body);
    notes.sections[0].entries[0].text = "Neue Fassung";
    w.__documents.push({
      ...w.__documents[0],
      id: "d2",
      version: 2,
      body: JSON.stringify(notes),
    });
  };
  const waehleFassung = async (page: Page, nr: number) => {
    await fassung(page).getByRole("combobox").click();
    await page
      .getByRole("option", { name: new RegExp(`Version ${nr}\\b`) })
      .click();
  };
  const eintrag = (page: Page) =>
    page.locator('[data-testid=enhanced-entry][data-entry-id="E1"]');
  const oeffneKiNotizen = async (page: Page) => {
    await openDetail(page);
    await page.getByRole("tab", { name: "Protokoll", exact: true }).click();
    await page.getByRole("tab", { name: "KI-Notizen", exact: true }).click();
    await expect(eintrag(page)).toBeVisible();
  };

  test("Fassungswechsel: Auswahl und Text wechseln gemeinsam, ein Ladefehler lässt beides stehen", async ({
    page,
  }) => {
    await page.addInitScript(kiNotiz);
    await page.addInitScript(zweiFassungen);
    await oeffneKiNotizen(page);
    await expect(eintrag(page)).toContainText("Neue Fassung");
    await waehleFassung(page, 1);
    await expect(eintrag(page)).toContainText("Preis zu hoch");
    // Zurück zur neuesten, das Laden hängt: noch gilt die alte, nur lesend.
    await page.evaluate(() => ((window as any).__docsHold = true));
    await waehleFassung(page, 2);
    await expect
      .poll(() => page.evaluate(() => !!(window as any).__releaseDocs))
      .toBe(true);
    await expect(fassung(page)).toContainText("Version 1");
    await eintrag(page).getByText("Preis zu hoch").click();
    await expect(page.getByTestId("entry-editor")).toHaveCount(0);
    // Das Laden scheitert: weiter die alte Fassung.
    await page.evaluate(() => {
      const w = window as any;
      w.__docsHold = false;
      w.__failDocs = true;
      w.__releaseDocs();
    });
    await expect(page.getByText("io_error", { exact: false })).toBeVisible();
    await expect(fassung(page)).toContainText("Version 1");
    await expect(eintrag(page)).toContainText("Preis zu hoch");
    await page.evaluate(() => ((window as any).__failDocs = false));
    await waehleFassung(page, 2);
    await expect(fassung(page)).toContainText("Version 2");
    await expect(eintrag(page)).toContainText("Neue Fassung");
  });

  test("Mehrere Wartende speichern nacheinander, nie zugleich", async ({
    page,
  }) => {
    await page.addInitScript(kiNotiz);
    await page.addInitScript(() => ((window as any).__updateHold = true));
    await tippeInKiNotiz(page);
    const sichern = () =>
      page.evaluate(() => window.dispatchEvent(new Event("blur")));
    await sichern();
    await page.keyboard.type(" und bestätigt");
    // Zwei weitere Anstöße warten auf den ersten Vorgang.
    await sichern();
    await sichern();
    await page.evaluate(() => (window as any).__releaseUpdate());
    await expect
      .poll(
        async () => (await calls(page, "meeting_notes_update_enhanced")).length,
      )
      .toBeGreaterThan(1);
    await page.waitForTimeout(300);
    expect(
      await page.evaluate(() => (window as any).__speichertHoechstens),
    ).toBe(1);
    await page.evaluate(() => {
      const w = window as any;
      w.__updateHold = false;
      w.__releaseUpdate();
    });
    await expect
      .poll(() => gespeicherterText(page))
      .toBe("Preis zu hoch (geprüft) und bestätigt");
  });

  test("Beenden sichert auch einen angefangenen neuen Eintrag", async ({
    page,
  }) => {
    await page.addInitScript(kiNotiz);
    await oeffneKiNotizen(page);
    await page.getByRole("button", { name: "Eintrag hinzufügen" }).click();
    await page.keyboard.type("Rabatt anbieten");
    await page.evaluate(() => (window as any).__emit("app-quit-requested", 1));
    await expect
      .poll(() =>
        page.evaluate(() =>
          JSON.parse(
            (window as any).__documents[0].body,
          ).sections[0].entries.map((e: any) => e.text),
        ),
      )
      .toEqual(["Preis zu hoch", "Rabatt anbieten"]);
  });

  test("Verlassen des Fensters sichert sofort", async ({ page }) => {
    await page.addInitScript(kiNotiz);
    await tippeInKiNotiz(page);
    await page.evaluate(() => window.dispatchEvent(new Event("blur")));
    // Vor Ablauf der Entprellung: der Aufruf ist schon unterwegs.
    expect(await calls(page, "meeting_notes_update_enhanced")).toHaveLength(1);
  });

  test("Zweites Fenster war schneller: der Entwurf wird übertragen statt verworfen", async ({
    page,
  }) => {
    await page.addInitScript(kiNotiz);
    const entry = await tippeInKiNotiz(page);
    // Derselbe Eintrag wurde anderswo geändert und zuerst gespeichert.
    await page.evaluate(() => {
      const w = window as any;
      const doc = w.__documents[0];
      const notes = JSON.parse(doc.body);
      notes.sections[0].entries[0].text = "Preis ist verhandelbar";
      w.__documents = [
        { ...doc, body: JSON.stringify(notes), updated_at: doc.updated_at + 5 },
      ];
    });
    await expect(entry).toContainText("Preis ist verhandelbar");
    await expect(
      page.getByText("Preis zu hoch (geprüft)", { exact: false }),
    ).toBeVisible();
    await expect
      .poll(() =>
        page.evaluate(() =>
          JSON.parse(
            (window as any).__documents[0].body,
          ).sections[0].entries.map((e: any) => e.text),
        ),
      )
      .toEqual(["Preis ist verhandelbar", "Preis zu hoch (geprüft)"]);
  });

  test("„Fragen“ öffnet den Chat über diese Person (person_id im Scope)", async ({
    page,
  }) => {
    await openDetail(page);
    await openPeople(page);
    await chip(page, "Anna Berg").getByTestId("person-ask").click();
    const panel = page.getByTestId("chat-panel");
    await expect(panel).toBeVisible();
    await expect(panel).toContainText("Person: Anna Berg");
    const threads = await calls(page, "meeting_chat_threads");
    expect(threads[threads.length - 1].args.scope).toMatchObject({
      kind: "global",
      filter: { person_id: "h1" },
    });
  });

  test("Personen verwalten: Umbenennen aktualisiert die Chips", async ({
    page,
  }) => {
    await openDetail(page);
    await openPeople(page);
    await page.getByTestId("person-manage").click();
    const dialog = page.getByTestId("people-dialog");
    await expect(dialog.getByTestId("people-row")).toHaveCount(4);
    await dialog.getByTestId("people-search").fill("bernd");
    await expect(dialog.getByTestId("people-row")).toHaveCount(2);
    await dialog.getByTestId("people-row").first().click();
    await dialog.getByTestId("person-name-input").fill("Bernd Alt-Meyer");
    await dialog.getByTestId("person-save").click();
    await expect(dialog.getByTestId("people-status")).toHaveText(
      "Gespeichert.",
    );
    expect((await calls(page, "people_update"))[0].args).toEqual({
      id: "h2",
      name: "Bernd Alt-Meyer",
      email: "bernd@kunde.de",
    });
    // Schliessen: der Chip im Kopf der Besprechung zeigt den neuen Namen.
    await page.getByRole("button", { name: "Schließen" }).last().click();
    await expect(page.getByTestId("participants-chip")).toContainText(
      "Bernd Alt-Meyer",
    );
  });

  test("Personen verwalten: Fehler (Adresse vergeben) erscheinen im Dialog", async ({
    page,
  }) => {
    await openDetail(page);
    await openPeople(page);
    await page.getByTestId("person-manage").click();
    const dialog = page.getByTestId("people-dialog");
    await dialog.getByTestId("people-row").nth(1).click();
    await dialog.getByTestId("person-email-input").fill("anna@firma.de");
    await dialog.getByTestId("person-save").click();
    await expect(dialog.getByRole("alert")).toContainText(
      "Diese Adresse gehört einer anderen Person",
    );
  });

  test("Zusammenführen: Rückfrage, dann people_merge(keep, gone); Abbrechen ändert nichts", async ({
    page,
  }) => {
    await openDetail(page);
    await openPeople(page);
    await page.getByTestId("person-manage").click();
    const dialog = page.getByTestId("people-dialog");
    // "Bernd Altmann" (ohne Adresse) geht in "Bernd Alt" auf.
    await dialog.getByTestId("people-search").fill("altmann");
    await expect(dialog.getByTestId("people-row")).toHaveCount(1);
    await dialog.getByTestId("people-row").first().click();
    await expect(dialog.getByTestId("merge-start")).toBeDisabled();
    await dialog.getByTestId("merge-target").click();
    await page.getByText("Bernd Alt (bernd@kunde.de)", { exact: true }).click();
    await dialog.getByTestId("merge-start").click();
    await expect(dialog.getByTestId("merge-confirm")).toContainText(
      "„Bernd Altmann“ in „Bernd Alt“ zusammenführen?",
    );
    await dialog.getByRole("button", { name: "Abbrechen" }).click();
    expect(await calls(page, "people_merge")).toHaveLength(0);
    await dialog.getByTestId("merge-start").click();
    await dialog.getByTestId("merge-do").click();
    await expect(dialog.getByTestId("people-status")).toHaveText(
      "Zusammengeführt.",
    );
    expect((await calls(page, "people_merge"))[0].args).toEqual({
      keep: "h2",
      gone: "h3",
    });
    // Danach zeigt der Dialog die verbleibende Person.
    await expect(dialog.getByTestId("person-name-input")).toHaveValue(
      "Bernd Alt",
    );
  });
});

// ---------------------------------------------------------------------------
// Pre-Meeting-Brief (P5e)
// ---------------------------------------------------------------------------

test.describe("Vorbereiten", () => {
  test("Vorbereiten an der Terminkarte: meeting_chat_ask mit Recipe-ID und meeting_ids", async ({
    page,
  }) => {
    await openRecordings(page);
    const button = page.getByTestId("upcoming-brief");
    await expect(button).toBeEnabled();
    await expect(button).toHaveAttribute("data-shared", "2");
    await button.click();
    await expect
      .poll(async () => (await calls(page, "meeting_chat_ask")).length)
      .toBe(1);
    const req = (await calls(page, "meeting_chat_ask"))[0].args.req;
    expect(req.recipe).toEqual({
      recipe_id: "builtin:vorbereitung-termin",
      values: { teilnehmende: "Anna Berg, Bernd Alt" },
    });
    expect(req.scope.kind).toBe("global");
    expect(req.scope.filter.meeting_ids).toEqual(["m2", "m1"]);
    expect(req.scope.filter.event_uid).toBe("serie");
    expect(req.thread_id).toBeNull();
    // Die Frage steht mit den Namen im Verlauf, die Antwort darunter.
    const panel = page.getByTestId("chat-panel");
    await expect(panel).toContainText(
      "Vorbereitung auf den Termin mit Anna Berg, Bernd Alt",
    );
    await expect(panel).toContainText("Der Brief.");
    expect((await calls(page, "people_brief_info"))[0].args).toEqual({
      eventKey: "ics-1:serie:1",
    });
  });

  test("ohne gemeinsame Besprechungen ist der Knopf deaktiviert und sagt warum", async ({
    page,
  }) => {
    await page.addInitScript(() => {
      const w = window as any;
      // Nach dem Laden der Attrappe (addInitScript-Reihenfolge) ueberschreiben.
      w.__brief = { ...w.__brief, shared_meetings: 0 };
      w.__brief.filter = { ...w.__brief.filter, meeting_ids: [] };
    });
    await openRecordings(page);
    const button = page.getByTestId("upcoming-brief");
    await expect(button).toBeDisabled();
    await expect(button).toHaveAttribute("data-shared", "0");
    await expect(button.locator("xpath=..")).toHaveAttribute(
      "title",
      "Keine früheren Besprechungen mit diesen Teilnehmenden.",
    );
    expect(await calls(page, "meeting_chat_ask")).toHaveLength(0);
  });

  test("zweiter Klick öffnet den gespeicherten Brief statt neu zu fragen", async ({
    page,
  }) => {
    await page.addInitScript(() => {
      const w = window as any;
      w.__brief = { ...w.__brief, thread_id: "t-alt" };
      w.__threadMessages = {
        "t-alt": [
          {
            id: "u0",
            role: "user",
            text: "Vorbereitung auf den Termin mit Anna Berg, Bernd Alt",
            citations: [],
            coverage: null,
            not_found: false,
            uncited: false,
            created_at: 1,
          },
          {
            id: "a0",
            role: "assistant",
            text: "Gespeicherter Brief von gestern.",
            citations: [],
            coverage: null,
            not_found: false,
            uncited: false,
            created_at: 2,
          },
        ],
      };
    });
    await openRecordings(page);
    const button = page.getByTestId("upcoming-brief");
    await expect(button).toHaveAttribute("data-saved", "true");
    await expect(button.locator("xpath=..")).toHaveAttribute(
      "title",
      "Gespeicherten Brief öffnen",
    );
    await button.click();
    await expect(page.getByTestId("chat-panel")).toContainText(
      "Gespeicherter Brief von gestern.",
    );
    expect(
      (await calls(page, "meeting_chat_thread")).map((c) => c.args.threadId),
    ).toContain("t-alt");
    expect(await calls(page, "meeting_chat_ask")).toHaveLength(0);
  });

  test("„Vorbereiten“ im Hinweisfenster: das Hauptfenster holt den Termin und öffnet den Brief", async ({
    page,
  }) => {
    await openRecordings(page);
    // Das Backend hat den Wunsch gemerkt und meldet ihn dem Hauptfenster.
    await page.evaluate(() => {
      const w = window as any;
      w.__pendingBrief = "ics-1:serie:1";
      w.__emit("brief-request-event", { event_key: "ics-1:serie:1" });
    });
    await expect
      .poll(async () => (await calls(page, "meeting_chat_ask")).length)
      .toBe(1);
    const req = (await calls(page, "meeting_chat_ask"))[0].args.req;
    expect(req.recipe.recipe_id).toBe("builtin:vorbereitung-termin");
    expect(req.scope.filter.meeting_ids).toEqual(["m2", "m1"]);
    // Der Wunsch ist abgeholt: ein zweites Ereignis fragt nicht noch einmal.
    await page.evaluate(() =>
      (window as any).__emit("brief-request-event", {
        event_key: "ics-1:serie:1",
      }),
    );
    await page.waitForTimeout(200);
    expect(await calls(page, "meeting_chat_ask")).toHaveLength(1);
  });

  test("ein beim Start schon gemerkter Wunsch öffnet den Brief nach dem Laden der Seite", async ({
    page,
  }) => {
    await page.addInitScript(() => {
      (window as any).__pendingBrief = "ics-1:serie:1";
    });
    await openRecordings(page);
    await expect
      .poll(async () => (await calls(page, "meeting_chat_ask")).length)
      .toBe(1);
  });
});
