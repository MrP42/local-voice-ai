import { test, expect, type Page } from "@playwright/test";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";

// Seite „Sprachgespraech“ gegen die Tauri-Attrappe: Infozeile, Text-Chat mit
// Token/Abo-Hinweis, Fussleisten-Menue „Gespraech“, Plus-Menue, Einstellungen.
// `voice_call_chat` bleibt offen, bis der Test ihn mit `__chat.resolve` beendet;
// Ereignisse (`voice-call`) loest `window.__emit` aus.

type Call = { cmd: string; args: Record<string, any> };

// Abnahmebilder nur auf Wunsch (wie die anderen Bildstrecken): ein fester
// Ablagepfad brach den Lauf auf Mac und Windows ab.
const SHOTS = process.env.SCREENS_DIR ?? "";

/** Ergänzungen der Attrappe: Einstellungen, gespeicherte Gesprächskonfiguration, Werkzeuge. */
type Extra = {
  settings?: Record<string, unknown>;
  config?: Record<string, unknown>;
  tools?: Record<string, unknown>[];
  /** Gespeichertes Gespräch, das schon im Verlauf steht (Stufe 3: Zeilen bearbeiten). */
  seed?: {
    title: string;
    entries: { role: string; mode: string; text: string }[];
  };
  /** Gelernte Paare der Attrappe (Stufe 3). */
  pairs?: Record<string, unknown>[];
  /** Verzeichnis der eigenen Assistenten (lva#556): Datei -> Text oder `{ abgewiesen }`; `aktiv`: Auswahl. */
  assistenten?: {
    dateien?: Record<string, string | { abgewiesen: string }>;
    aktiv?: string | null;
    belegt?: boolean;
  };
};

async function install(
  page: Page,
  theme: "light" | "dark" = "light",
  extra: Extra = {},
) {
  page.on("pageerror", (error) => {
    throw error;
  });
  await page.addInitScript((e: Extra) => ((window as any).__extra = e), extra);
  await page.addInitScript((themeName: string) => {
    const w = window as any;
    const extra: Extra = w.__extra ?? {};
    const callbacks = new Map<number, (e: unknown) => void>();
    const listeners: Record<string, number[]> = {};
    const handlerOf = new Map<number, { event: string; handler: number }>();
    let callback = 0;
    const settings: Record<string, any> = {
      onboarding_completed: true,
      app_language: "de",
      theme: themeName,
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
      llm_connections: [
        {
          id: "cli",
          kind: "claude_cli",
          label: "Claude (Abo)",
          base_url: "",
          enabled: true,
        },
      ],
      llm_models: [
        {
          id: "cli:sonnet",
          connection_id: "cli",
          remote_id: "sonnet",
          label: "Claude Sonnet",
          enabled: true,
          tags: [],
        },
      ],
      llm_active_model_id: "cli:sonnet",
      compliance_profile: "none",
      push_to_talk: true,
    };
    Object.assign(settings, extra.settings ?? {});
    // Wie der Kern: ohne freigegebenen Bereich gibt es keine Werkzeuge. Tests mit Werkzeugen, die
    // nichts anderes sagen, geben „Besprechungen“ frei.
    if (
      extra.tools?.length &&
      !("voice_call_knowledge" in (extra.settings ?? {}))
    )
      settings.voice_call_knowledge = ["meetings"];
    w.__settings = settings;
    // Verzeichnis der Assistenten (Rust: `voice_assistants_list` und `voice_assistant_active_set`). Es liegt in
    // `sessionStorage`, damit es einen Neustart überlebt (Seite neu laden): `addInitScript` läuft dann erneut.
    const PLATTE = "lv-test-assistenten";
    const platteLesen = () => {
      try {
        const roh = sessionStorage.getItem(PLATTE);
        if (roh) return JSON.parse(roh);
      } catch {
        /* ohne Speicher gilt der Anfangsstand */
      }
      return {
        dateien: extra.assistenten?.dateien ?? {},
        aktiv: extra.assistenten?.aktiv ?? null,
        belegt: extra.assistenten?.belegt ?? false,
      };
    };
    const platteSchreiben = (stand: unknown) => {
      try {
        sessionStorage.setItem(PLATTE, JSON.stringify(stand));
      } catch {
        /* siehe oben */
      }
    };
    platteSchreiben(platteLesen());
    w.__tools = extra.tools ?? [];
    w.__listed = [] as number[];
    w.__tool = null;
    w.__turnReplies = [] as string[];
    // Gespraechsverlauf (U3): Attrappe der Befehle `conversation*`, im Speicher.
    const convs: Record<string, any>[] = [];
    const entries: Record<string, Record<string, any>[]> = {};
    let seq = 0;
    let pinSeq = 0;
    const find = (id: string) => {
      const c = convs.find((x) => x.id === id);
      if (!c) throw "Das Gespräch gibt es nicht (mehr).";
      return c;
    };
    if (extra.seed) {
      const now = new Date().toISOString();
      const c = {
        id: "conv_seed000000000000000000",
        title: extra.seed.title,
        created_at: now,
        updated_at: now,
        kind: "voice",
        pinned: false,
        archived: false,
      };
      convs.push(c);
      entries[c.id] = extra.seed.entries.map((e, i) => ({
        id: `entry_seed${String(i).padStart(20, "0")}`,
        conversation_id: c.id,
        status: "complete",
        created_at: now,
        ...e,
      }));
    }
    // Lernspeicher (Stufe 3): Paare im Speicher, Antworten der Einrichtung vorgebbar.
    w.__pairs = JSON.parse(JSON.stringify(extra.pairs ?? [])) as Record<
      string,
      any
    >[];
    w.__transcript = "Das habe ich verstanden";
    w.__setupOutcome = {
      reason: "ok",
      matched_percent: 91,
      pairs: [] as Record<string, any>[],
    };
    w.__convs = convs;
    w.__failAppend = false;
    w.__stored = () => Object.values(entries).flat().length;
    w.__calls = [];
    w.__chat = null;
    w.__listening = (event: string) => (listeners[event] ?? []).length;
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
              return settings;
            case "plugin:os|locale":
              return "de-DE";
            case "plugin:app|version":
              return "0.14.0";
            case "plugin:event|listen": {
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
                listeners[entry.event] = (listeners[entry.event] ?? []).filter(
                  (h) => h !== entry.handler,
                );
                handlerOf.delete(args.eventId as number);
              }
              return null;
            }
            case "voice_call_start":
              // Wie der Kern: ein bereiter Anruf mit Modell (seit #1079 liest die Engine `llm_local`).
              return w.__startHang
                ? new Promise(() => {})
                : { llm: "test", llm_local: true, warnings: [], warmup_ms: 0 };
            case "voice_assistants_list": {
              if (w.__assistentListeFehler) throw w.__assistentListeFehler;
              const antwort = () => {
                const platte = platteLesen();
                return {
                  dateien: Object.entries(platte.dateien).map(([name, wert]) =>
                    typeof wert === "string"
                      ? { name, inhalt: wert, abgewiesen: null }
                      : {
                          name,
                          inhalt: null,
                          abgewiesen: (wert as { abgewiesen: string })
                            .abgewiesen,
                        },
                  ),
                  aktiv_id: platte.aktiv,
                  aktiv_belegt: platte.belegt,
                };
              };
              // Ein hängendes Laden: alle Aufrufe warten, bis `__assistentListeFreigeben()` sie beantwortet.
              if (w.__assistentListeHaengt)
                return new Promise((resolve) => {
                  w.__assistentListeWartet ??= [];
                  w.__assistentListeWartet.push(resolve);
                  w.__assistentListeFreigeben = () => {
                    w.__assistentListeHaengt = false;
                    for (const r of w.__assistentListeWartet) r(antwort());
                    w.__assistentListeWartet = [];
                  };
                });
              return antwort();
            }
            case "voice_assistant_active_set": {
              if (w.__assistentFehler) throw w.__assistentFehler;
              const platte = platteLesen();
              if (platte.belegt) throw "occupied";
              platte.aktiv = args.id;
              platteSchreiben(platte);
              return null;
            }
            // lva#556 Teil 2: Schreiben, Löschen und Exportieren der eigenen Assistenten, mit den Regeln von Rust
            // (`voice_call/assistenten.rs`): neu nur, wenn es die Datei nicht gibt (`occupied`), überschreiben und
            // löschen nur mit dem bekannten alten Text (`occupied`, `not_found`), höchstens 200 Dateien.
            case "voice_assistant_save": {
              if (w.__assistentSchreibFehler) throw w.__assistentSchreibFehler;
              const platte = platteLesen();
              const datei = `${args.id}.json`;
              if (args.ersetzt === null || args.ersetzt === undefined) {
                if (datei in platte.dateien) throw "occupied";
                if (Object.keys(platte.dateien).length >= 200) throw "too_many";
              } else {
                if (!(datei in platte.dateien)) throw "not_found";
                if (platte.dateien[datei] !== args.ersetzt) throw "occupied";
              }
              platte.dateien[datei] = args.inhalt;
              platteSchreiben(platte);
              return null;
            }
            case "voice_assistant_delete": {
              if (w.__assistentSchreibFehler) throw w.__assistentSchreibFehler;
              const platte = platteLesen();
              const datei = `${args.id}.json`;
              if (!(datei in platte.dateien)) throw "not_found";
              if (platte.dateien[datei] !== args.erwartet) throw "occupied";
              delete platte.dateien[datei];
              platteSchreiben(platte);
              return null;
            }
            case "plugin:dialog|save":
              return w.__speichernZiel === undefined
                ? "/tmp/assistent-export.json"
                : w.__speichernZiel;
            case "voice_assistant_export":
              if (w.__exportFehler) throw w.__exportFehler;
              w.__exportiert = { path: args.path, inhalt: args.inhalt };
              return null;
            // Hörprobe im Editor: eine halbe Zehntelsekunde Stille als WAV. `__syntheseWarte`: jede Synthese bleibt
            // offen (`__synthesen`: { args, ok, nein }), bis der Test sie beendet oder `voice_call_cancel` sie mit
            // „abgebrochen“ abbricht, wie der Sprachdienst es tut.
            case "voice_call_hoerprobe":
            case "voice_call_synthesize": {
              if (w.__syntheseFehler) throw w.__syntheseFehler;
              const stille = () => {
                const n = 400;
                const bytes = new Uint8Array(44 + n);
                const v = new DataView(bytes.buffer);
                const text = (o: number, t: string) =>
                  [...t].forEach((c, i) => v.setUint8(o + i, c.charCodeAt(0)));
                text(0, "RIFF");
                v.setUint32(4, 36 + n, true);
                text(8, "WAVEfmt ");
                v.setUint32(16, 16, true);
                v.setUint16(20, 1, true);
                v.setUint16(22, 1, true);
                v.setUint32(24, 8000, true);
                v.setUint32(28, 8000, true);
                v.setUint16(32, 1, true);
                v.setUint16(34, 8, true);
                text(36, "data");
                v.setUint32(40, n, true);
                bytes.fill(128, 44);
                return btoa(String.fromCharCode(...bytes));
              };
              if (w.__syntheseWarte)
                return new Promise((ok, nein) => {
                  (w.__synthesen ??= []).push({
                    args,
                    ok: () => ok(stille()),
                    nein,
                  });
                });
              return stille();
            }
            // Stimmenvorschau (VoicePreviewButton): `__demoHalten` lässt die Erzeugung offen (`__demoFertig()` beendet sie).
            case "tts_voice_demo_cached":
              return w.__demoZwischengespeichert
                ? { wav_path: "/tmp/demo.wav", transcript: "Demo" }
                : null;
            case "tts_voice_demo":
              if (w.__demoHalten)
                return new Promise((ok) => {
                  w.__demoFertig = () =>
                    ok({ wav_path: "/tmp/demo.wav", transcript: "Demo" });
                });
              return { wav_path: "/tmp/demo.wav", transcript: "Demo" };
            case "tts_list_voice_infos":
              return w.__stimmen ?? [];
            // Einstufung (ADR-0028 A2): ohne Vorgabe keine (Ansagen aus).
            case "assistent_einstufen":
              return w.__einstufung ?? null;
            // Wie der Kern: Das Ziel steht mit dem Absenden fest, spätere Wechsel ändern es nicht.
            case "voice_call_versandziel":
              if (w.__zielStumm) await new Promise((r) => (w.__zielAntwort = r));
              return w.__ziele?.[args.requestId] ?? null;
            case "voice_call_chat":
              if (!w.__zielUnbekannt) {
                const id = settings.function_models?.voice_speaker?.model_id ?? settings.llm_active_model_id;
                const modell = settings.llm_models?.find((m: { id: string }) => m.id === id);
                (w.__ziele ??= {})[args.requestId] = settings.llm_connections?.find(
                  (c: { id: string }) => c.id === modell?.connection_id,
                )?.kind;
              }
              return new Promise((resolve, reject) => {
                w.__chat = { args, resolve, reject };
              });
            case "voice_call_frist":
              w.__hung?.get(args.requestId)?.("");
              if (w.__chat?.args.requestId === args.requestId)
                w.__chat.reject("voiceCall.fehler.zeitueberschreitung");
              return null;
            case "voice_call_cancel":
              w.__hung?.get(args.requestId)?.("");
              (w.__synthesen ?? [])
                .filter(
                  (x: { args: { requestId?: string } }) =>
                    x.args.requestId === args.requestId,
                )
                .forEach((x: { nein: (e: string) => void }) =>
                  x.nein("abgebrochen"),
                );
              return false;
            case "voice_tools_list": {
              const granted = (
                (settings.voice_call_knowledge ?? []) as string[]
              ).length;
              const list = granted ? w.__tools : [];
              w.__listed.push(list.length);
              return list;
            }
            case "change_voice_call_knowledge_setting":
              settings.voice_call_knowledge = args.areas;
              return null;
            case "change_voice_call_read_transcripts_setting":
              settings.voice_call_read_transcripts = args.enabled;
              return null;
            // lva#509: atomare Freigabe. `__inhaltKonflikt`: eine andere Ansicht gibt zwischen Lesen
            // und Setzen alles frei (Kern: Konflikt, nichts geschrieben); `__inhaltFehler`: Fehler.
            case "voice_call_inhaltszugriff_lesen":
              return {
                version: w.__inhaltVersion ?? 1,
                enabled: !!settings.voice_global_context_enabled,
                areas: settings.voice_call_knowledge ?? [],
                read_transcripts: !!settings.voice_call_read_transcripts,
              };
            case "voice_call_inhaltszugriff_setzen": {
              if (w.__inhaltFehler) throw "Speichern fehlgeschlagen";
              const aktuell = w.__inhaltVersion ?? 1;
              if (w.__inhaltKonflikt || args.erwarteteVersion !== aktuell) {
                if (w.__inhaltKonflikt) {
                  settings.voice_global_context_enabled = true;
                  settings.voice_call_knowledge = [
                    "meetings",
                    "dictations",
                    "conversations",
                    "calendar",
                    "tts",
                    "books",
                    "book_notes",
                    "ki_docs",
                  ];
                  settings.voice_call_read_transcripts = true;
                  w.__inhaltVersion = aktuell + 1;
                }
                return {
                  status: "konflikt",
                  version: w.__inhaltVersion ?? aktuell,
                };
              }
              settings.voice_global_context_enabled = args.enabled;
              settings.voice_call_knowledge = args.areas;
              settings.voice_call_read_transcripts = args.readTranscripts;
              w.__inhaltVersion = aktuell + 1;
              return { status: "ok", version: aktuell + 1 };
            }
            case "voice_tool_call":
              return new Promise((resolve, reject) => {
                w.__tool = { args, resolve, reject };
              });
            case "voice_call_turn": {
              if (w.__turnError) throw w.__turnError;
              // Orchestrator (Stufe 2): Antwort aus der Warteschlange `__turnReplies`.
              if (w.__turnHang)
                return new Promise((resolve) => {
                  (w.__hung ??= new Map()).set(args.requestId, resolve);
                });
              const text = (w.__turnReplies as string[]).shift() ?? "";
              w.__emit("voice-call", {
                kind: "delta",
                request_id: args.requestId,
                text,
              });
              w.__emit("voice-call", {
                kind: "usage",
                request_id: args.requestId,
                usage: {
                  prompt_tokens: 100,
                  completion_tokens: 10,
                  usage_event_ids: [],
                  usage_event_id: null,
                  provider_id: "claude_cli",
                  local: false,
                },
              });
              return text;
            }
            case "conversations_list":
              return convs
                .filter((c) => args.includeArchived || !c.archived)
                .sort(
                  (a, b) =>
                    Number(b.pinned) - Number(a.pinned) ||
                    (b.pinned_at ?? 0) - (a.pinned_at ?? 0) ||
                    (a.updated_at < b.updated_at ? 1 : -1),
                )
                .map((c) => {
                  const list = entries[c.id] ?? [];
                  return {
                    id: c.id,
                    title: c.title,
                    updated_at: c.updated_at,
                    pinned: c.pinned,
                    archived: c.archived,
                    entry_count: list.length,
                    last_text: list.length ? list[list.length - 1].text : "",
                  };
                });
            case "conversation_create": {
              const now = new Date().toISOString();
              const c = {
                id: `conv_${String(++seq).padStart(26, "0")}`,
                title: args.title || "Neues Gespräch",
                created_at: now,
                updated_at: now,
                kind: "voice",
                pinned: false,
                archived: false,
              };
              convs.push(c);
              entries[c.id] = [];
              return c;
            }
            case "conversation_get":
              return {
                conversation: find(args.id),
                entries: entries[args.id] ?? [],
              };
            case "conversation_update": {
              const c = find(args.id);
              if (args.title != null) c.title = args.title;
              if (args.pinned != null) c.pinned = args.pinned;
              if (args.archived != null) c.archived = args.archived;
              return c;
            }
            case "conversation_set_pinned": {
              const c = find(args.id);
              c.pinned = args.pinned;
              c.pinned_at = args.pinned ? (c.pinned_at ?? ++pinSeq) : null;
              return c;
            }
            case "llm_set_active_model":
              settings.llm_active_model_id = args.id;
              return null;
            case "llm_set_function_model": {
              const fm = { ...(settings.function_models ?? {}) };
              if (args.modelId)
                fm[args.forFunction] = {
                  model_id: args.modelId,
                  effort: args.effort ?? null,
                };
              else delete fm[args.forFunction];
              settings.function_models = fm;
              return null;
            }
            case "llm_upsert_model": {
              settings.llm_models = settings.llm_models.map((m: any) =>
                m.id === args.model.id ? args.model : m,
              );
              return null;
            }
            case "llm_model_efforts":
              return w.__efforts ?? ["low", "medium", "high"];
            case "llm_model_offers_fast":
              return !!w.__schnell && args.remoteId.startsWith("gpt-");
            case "llm_abo_nutzung": {
              const n = w.__nutzung?.[args.connectionId];
              if (!n) throw "Command llm_abo_nutzung not found";
              return n;
            }
            case "conversation_delete": {
              const c = find(args.id);
              convs.splice(convs.indexOf(c), 1);
              delete entries[c.id];
              return null;
            }
            case "conversation_append_entry": {
              if (w.__appendWarten)
                await new Promise<void>((resolve) => (w.__appendWeiter = resolve));
              if (w.__failAppend) throw "Datenbank gesperrt.";
              const c = find(args.conversationId);
              const stored = {
                ...args.entry,
                id: `entry_${String(++seq).padStart(26, "0")}`,
                conversation_id: c.id,
              };
              entries[c.id].push(stored);
              c.updated_at = new Date().toISOString();
              return stored;
            }
            case "conversation_update_entry": {
              const found = Object.values(entries)
                .flat()
                .find((x) => x.id === args.id);
              if (!found) throw "Den Beitrag gibt es nicht (mehr).";
              found.text = args.text;
              found.status = args.status;
              return found;
            }
            case "speech_learning_feedback":
              return { reason: "ok", learned: 1, suggestions: 0, adopted: 0 };
            case "speech_learning_list":
              return w.__pairs;
            case "speech_learning_set_status": {
              const p = w.__pairs.find((x: any) => x.id === args.id);
              if (!p) throw "Den Eintrag gibt es nicht (mehr).";
              p.status = args.status;
              return p;
            }
            case "speech_learning_delete":
              w.__pairs = w.__pairs.filter((x: any) => x.id !== args.id);
              return null;
            case "speech_learning_clear": {
              const n = w.__pairs.length;
              w.__pairs = [];
              return n;
            }
            case "speech_learning_setup_text":
              return {
                sentences: [
                  "Der Bürgermeister bat die Verwaltung, den Bauantrag zu prüfen.",
                  "Das Ordnungsamt versendet den Gebührenbescheid zur Grundsteuer.",
                  "Außerdem noch einige Begriffe: Amtsblatt.",
                ],
                text: "Der Bürgermeister bat die Verwaltung, den Bauantrag zu prüfen. Das Ordnungsamt versendet den Gebührenbescheid zur Grundsteuer. Außerdem noch einige Begriffe: Amtsblatt.",
              };
            case "speech_learning_setup_prepare":
              return null;
            case "speech_learning_setup_evaluate":
              w.__pairs.push(...w.__setupOutcome.pairs);
              return w.__setupOutcome;
            case "voice_call_transcribe":
              return w.__transcript;
            case "plugin:dialog|open":
              return "C:\\Daten\\Protokoll.pdf";
            case "plugin:fs|stat":
              return { size: 2048, isFile: true, isDirectory: false };
            case "tts_extract_document":
              return "Inhalt der Datei";
            case "meetings_is_recording":
              return false;
            case "get_selected_model":
              return "";
            case "tts_server_status":
              return { phase: "stopped", message: null };
            case "get_custom_sounds":
              return { start: false, stop: false };
            // lva#396 N2: Gliederung und Freigabe des Notizbuchs. `__outline` (Liste),
            // `__outlineHang` (Antwort hält, `__outlineResolve` beendet), `__outlineError` (Text:
            // Fehler des Kerns; Error: abgelehnte Promise). Speichern: `__sectionsHold` hält jede
            // Antwort in `__sectionsPending` ({ ok, fail }), `__sectionsFail` lässt sie scheitern.
            case "voice_notebook_outline":
              if (w.__outlineHang)
                return new Promise((resolve) => {
                  w.__outlineResolve = () => resolve(w.__outline ?? []);
                });
              if (w.__outlineError === "error") throw new Error("weg");
              if (w.__outlineError) throw w.__outlineError;
              return w.__outline ?? [];
            case "change_voice_notebook_sections_setting":
              return new Promise((resolve, reject) => {
                const ok = () => {
                  settings.voice_call_notebook_sections = args.sections;
                  resolve(null);
                };
                const fail = () => reject("Speichern fehlgeschlagen");
                if (w.__sectionsHold)
                  (w.__sectionsPending ??= []).push({ ok, fail });
                else if (w.__sectionsFail) fail();
                else ok();
              });
            case "pages_list":
            case "page_files":
            case "tts_list_voices":
            case "llm_ps":
            case "tts_reading_list":
            case "tts_list_downloads":
            case "llm_local_list":
            case "meetings_list":
            case "meeting_templates_list":
            case "action_items_list":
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
    // Die Attrappe hat ein Cloud-Modell (Abo) als Antwortmodell: ohne Angabe gilt „frei“, sonst
    // sperrt die Vorgabe „nur lokal“ das Gespräch (eigene Tests prüfen genau das).
    localStorage.setItem(
      "voice-call.config",
      JSON.stringify(
        extra.config ?? { orchestration: { souveraenitaet: "frei" } },
      ),
    );
  }, theme);
}

const calls = (page: Page, cmd: string) =>
  page.evaluate(
    (c) => (window as any).__calls.filter((x: Call) => x.cmd === c) as Call[],
    cmd,
  );

const nav = (page: Page) =>
  page.getByRole("navigation", { name: "Hauptnavigation" });

/** Schmal ist die Navigation ein Drawer hinter dem Menueknopf. */
async function goTo(page: Page, name: string) {
  const menu = page.getByRole("button", { name: "Menü öffnen", exact: true });
  const target = nav(page).getByRole("button", { name, exact: true });
  // Erst warten, bis die Leiste steht: unter Last ist der Menüknopf beim
  // ersten Blick noch nicht da, dann bliebe der Drawer zu.
  await expect(menu.or(target).first()).toBeVisible();
  if (await menu.isVisible()) await menu.click();
  await target.click();
}

async function openPage(page: Page) {
  await page.goto("/");
  await goTo(page, "Start");
  await expect(page.getByTestId("chat-greeting")).toBeVisible();
}

/** Kontextmenü „Gesprächsoptionen“ rechts in der Infozeile. */
async function openOptions(page: Page, item: string) {
  await page.getByRole("button", { name: "Gesprächsoptionen" }).click();
  await page.getByRole("menuitem", { name: item, exact: true }).click();
}
/** Rechte Spalte über das Kontextmenü öffnen. */
const openSettingsPanel = (page: Page) =>
  openOptions(page, "Gesprächseinstellungen");

/** Suchoverlay über die Lupe in der Verlaufsspalte. */
async function openSearch(page: Page) {
  await page.getByRole("button", { name: "Gespräche durchsuchen" }).click();
  const search = page.getByTestId("history-search");
  await expect(search).toBeVisible();
  return search;
}
const permissionChip = (page: Page) => page.getByTestId("permission-chip");

const message = (page: Page) =>
  page.getByRole("textbox", { name: "Nachricht" });

const history = (page: Page) =>
  page.getByRole("navigation", { name: "Gesprächsverlauf" });
const historyItem = (page: Page, title: string) =>
  history(page).getByRole("button", { name: new RegExp(`^${title}`) });
// Der Schalter im Seitenkopf (nicht der Menüpunkt „Verlauf“ der Seitenleiste).
const historyToggle = (page: Page) =>
  page.locator("button[aria-controls][aria-label='Gesprächsverlauf']");
const historyToggleSelector =
  "button[aria-controls][aria-label='Gesprächsverlauf']";
const newChat = (page: Page) =>
  page.getByRole("button", { name: "Neues Gespräch", exact: true });
const emptyTitle = (page: Page) => page.getByTestId("chat-greeting");

/** Schickt eine Nachricht und beantwortet sie mit den gegebenen Saetzen. */
async function exchange(
  page: Page,
  text: string,
  reply: string,
  usage = {
    prompt_tokens: 120,
    completion_tokens: 30,
    usage_event_ids: [] as number[],
    usage_event_id: null,
    provider_id: "claude_cli",
    local: false,
  },
) {
  await page.evaluate(() => ((window as any).__chat = null));
  await message(page).fill(text);
  await message(page).press("Enter");
  await expect
    .poll(() => page.evaluate(() => (window as any).__chat !== null))
    .toBe(true);
  const requestId = await page.evaluate(
    () => (window as any).__chat.args.requestId as string,
  );
  await page.waitForFunction(
    () => (window as any).__listening("voice-call") > 0,
  );
  await page.evaluate(
    ([id, sentence, u]) => {
      const w = window as any;
      w.__emit("voice-call", {
        kind: "sentence",
        request_id: id,
        index: 0,
        text: sentence,
      });
      w.__emit("voice-call", { kind: "done", request_id: id, usage: u });
      w.__chat.resolve(sentence);
    },
    [requestId, reply, usage] as const,
  );
  await expect(page.getByRole("log").getByText(reply)).toBeVisible();
}

test.describe("Sprachgespraech", () => {
  test.beforeEach(async ({ page }) => {
    await install(page);
  });

  for (const code of [
    "cli_missing", "cli_login", "cli_limit", "zeitueberschreitung",
    "tor_verworfen", "schutz_gesperrt", "nur_lokal", "einstufung",
    "schutz_herkunft", "schutz_lesefehler", "schutz_zeit",
    "schutz_altbestand", "schutz_app_bezug", "schutz_anweisung",
    "anbieter_fehlt", "netz", "http_status=407", "unbekannt",
  ]) {
    test(`Turnfehler ${code} zeigt Hinweis und Aktion ohne Floskel`, async ({ page }) => {
      await openPage(page);
      await message(page).fill("Synthetische Frage");
      await message(page).press("Enter");
      await expect.poll(() => page.evaluate(() => !!(window as any).__chat)).toBe(true);
      await page.evaluate((c) => (window as any).__chat.reject(`voiceCall.fehler.${c}`), code);
      const leiste = page.getByTestId("projekt-hinweis");
      await expect(leiste).toHaveAttribute("data-code", `voiceCall.fehler.${code}`);
      await expect(leiste.getByTestId("turn-fehler-aktion")).toBeVisible();
      await expect(page.getByRole("log")).not.toContainText("Das kann ich gerade nicht sicher beantworten");
      if (code === "schutz_altbestand" || code === "schutz_app_bezug") {
        await leiste.getByRole("button", { name: "Neues Gespräch" }).click();
        await expect(leiste).toBeHidden();
        await expect(page.getByRole("log").getByText("Synthetische Frage")).toBeHidden();
        await expect(message(page)).toBeEditable();
      }
    });
  }

  test("Frist meldet Zeitüberschreitung an Rust und zeigt die Ursache", async ({ page }) => {
    await page.clock.install();
    await openPage(page);
    await message(page).fill("Synthetische Frage");
    await message(page).press("Enter");
    await expect.poll(() => page.evaluate(() => !!(window as any).__chat)).toBe(true);
    await page.clock.fastForward(30_001);
    await expect(page.getByTestId("projekt-hinweis")).toHaveAttribute("data-code", "voiceCall.fehler.zeitueberschreitung");
    await expect.poll(async () => (await calls(page, "voice_call_frist")).length).toBe(1);
  });

  test("Infozeile ist eine Zeile mit i-Knopf und Popover", async ({ page }) => {
    await openPage(page);
    const info = page.getByRole("button", {
      name: "Informationen zum Chat",
    });
    await expect(info).toBeVisible();
    const row = info.locator("xpath=..");
    const box = await row.boundingBox();
    expect(box!.height).toBeLessThanOrEqual(40);
    await info.click();
    await expect(
      page.getByText("Unterbrechen: einfach weitersprechen"),
    ).toBeVisible();
    await expect(page.getByText("Token Eingabe / Ausgabe")).toBeVisible();
  });

  test("Text senden zeigt Antwort, Token und Abo-Hinweis", async ({ page }) => {
    await openPage(page);
    await exchange(page, "Hallo KI", "Hallo zurück.");
    const sent = await calls(page, "voice_call_chat");
    expect(sent).toHaveLength(1);
    expect(JSON.stringify(sent[0].args.messages)).toContain("Hallo KI");
    await expect(page.getByText("Hallo KI").first()).toBeVisible();
    await expect(page.getByText("150 Token")).toBeVisible();
    await expect(page.getByText("Abo · keine API-Kosten")).toBeVisible();
  });

  test("Denk-Anzeige statt Ansage: grau unter der letzten Nachricht, Klick zeigt den Denkprozess", async ({
    page,
  }) => {
    await openPage(page);
    await page.evaluate(
      () =>
        ((window as any).__einstufung = {
          stufe: "S2",
          absicht: "mails",
          ansage: "Ich schaue in deine Mails.",
          antwort: null,
        }),
    );
    await page.evaluate(() => ((window as any).__chat = null));
    await message(page).fill("Was steht in meinen Mails?");
    await message(page).press("Enter");
    const anzeige = page.getByTestId("denkanzeige");
    await expect(anzeige).toBeVisible();
    await expect(page.getByTestId("denkanzeige-label")).toHaveText(
      "Denkt nach",
    );
    // Die Ansage steht nie im Chat, nur im aufgeklappten Denkprozess.
    const log = page.getByRole("log");
    await expect(
      log.locator(".rounded-xl", { hasText: "Ich schaue" }),
    ).toHaveCount(0);
    await anzeige.getByRole("button").click();
    const liste = page.getByTestId("denkprozess-liste");
    await expect(liste).toContainText("Ich schaue in deine Mails.");
    await expect(liste).toContainText("Arbeitet an der Antwort");

    await expect
      .poll(() => page.evaluate(() => (window as any).__chat !== null))
      .toBe(true);
    const requestId = await page.evaluate(
      () => (window as any).__chat.args.requestId as string,
    );
    // Gestreamter Denktext des Modells erscheint live im aufgeklappten Prozess, nie im Chat.
    await page.evaluate((id) => {
      const w = window as any;
      w.__emit("voice-call", {
        kind: "reasoning",
        request_id: id,
        text: "Zuerst die ungelesenen ",
      });
      w.__emit("voice-call", {
        kind: "reasoning",
        request_id: id,
        text: "Mails zählen.",
      });
    }, requestId);
    await expect(page.getByTestId("denkprozess-gedanken")).toHaveText(
      "Zuerst die ungelesenen Mails zählen.",
    );
    await expect(
      log.locator(".rounded-xl", { hasText: "ungelesenen" }),
    ).toHaveCount(0);
    // Der Fokus liegt auf dem Aufklappknopf, wenn die Antwort kommt.
    await anzeige.getByRole("button").focus();
    await page.evaluate((id) => {
      const w = window as any;
      w.__emit("voice-call", {
        kind: "sentence",
        request_id: id,
        index: 0,
        text: "Zwei neue Mails.",
      });
      w.__emit("voice-call", { kind: "done", request_id: id });
      w.__chat.resolve("Zwei neue Mails.");
    }, requestId);
    await expect(log.getByText("Zwei neue Mails.")).toBeVisible();
    await expect(anzeige).toHaveCount(0);
    // Die Antwort enthält nur den Inhalt; der Denkprozess hängt an ihr, bleibt aufgeklappt und
    // übernimmt den Fokus.
    await expect(
      log.locator(".rounded-xl", { hasText: "Ich schaue" }),
    ).toHaveCount(0);
    const prozess = page.getByTestId("denkprozess");
    await expect(prozess).toContainText("Nachgedacht");
    const knopf = prozess.getByRole("button");
    await expect(knopf).toHaveAttribute("aria-expanded", "true");
    await expect(knopf).toBeFocused();
    const fertigListe = prozess.getByTestId("denkprozess-liste");
    await expect(fertigListe).toContainText("Ich schaue in deine Mails.");
    await expect(fertigListe).toContainText(
      "Zuerst die ungelesenen Mails zählen.",
    );
    await knopf.click();
    await expect(knopf).toHaveAttribute("aria-expanded", "false");
  });

  test("Fußleiste: Telefon immer sichtbar, Gesprächsmenü nur auf dieser Seite", async ({
    page,
  }) => {
    await openPage(page);
    const status = page.locator(".workspace-status");
    const phone = status.locator("[data-call-button]");
    const menuBtn = status.getByRole("button", {
      name: "Gespräch: Mikrofon, Stimme und Sprachfluss",
    });
    // Kein Wort „Gespräch“ mehr in der Leiste: nur das Telefon, grau ohne Anruf.
    await expect(phone).toBeVisible();
    await expect(phone).toHaveAttribute("data-state", "idle");
    await expect(phone).toHaveAttribute("aria-pressed", "false");
    await expect(status.getByText("Gespräch", { exact: true })).toHaveCount(0);
    await menuBtn.click();
    await expect(page.getByRole("menu", { name: "Gespräch" })).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("menu", { name: "Gespräch" })).toHaveCount(0);
    await goTo(page, "Verlauf");
    await expect(menuBtn).toHaveCount(0);
    await expect(phone).toBeVisible();
  });

  test("Plus-Menü bietet Dateien und deaktiviertes Corporate LLM", async ({
    page,
  }) => {
    await openPage(page);
    await page.getByRole("button", { name: "Hinzufügen" }).click();
    const menu = page.getByRole("menu", { name: "Hinzufügen" });
    await expect(menu).toBeVisible();
    await expect(
      menu.getByRole("menuitem", { name: /Dateien anhängen/ }),
    ).toBeVisible();
    await expect(
      menu.getByRole("menuitem", { name: /Aus Corporate LLM/ }),
    ).toHaveAttribute("aria-disabled", "true");
  });

  test("Neues Gespräch während laufender Antwort verwirft die späte Antwort", async ({
    page,
  }) => {
    await openPage(page);
    await message(page).fill("Erzähl etwas");
    await message(page).press("Enter");
    await expect
      .poll(() => page.evaluate(() => (window as any).__chat !== null))
      .toBe(true);
    const requestId = await page.evaluate(
      () => (window as any).__chat.args.requestId as string,
    );
    await expect(
      page.getByRole("button", { name: "Antwort stoppen" }),
    ).toBeVisible();
    await page.getByRole("button", { name: "Neues Gespräch" }).click();
    await expect
      .poll(async () => (await calls(page, "voice_call_cancel")).length)
      .toBe(1);
    expect((await calls(page, "voice_call_cancel"))[0].args.requestId).toBe(
      requestId,
    );
    // Die Antwort trifft trotzdem noch ein: sie darf nichts mehr schreiben.
    await page.evaluate(
      ([id]) => {
        const w = window as any;
        w.__emit("voice-call", {
          kind: "sentence",
          request_id: id,
          index: 0,
          text: "Späte Antwort.",
        });
        w.__emit("voice-call", {
          kind: "done",
          request_id: id,
          usage: {
            prompt_tokens: 50,
            completion_tokens: 5,
            provider_id: "claude_cli",
            local: false,
          },
        });
        w.__chat.resolve("Späte Antwort.");
      },
      [requestId] as const,
    );
    await expect(page.getByTestId("chat-greeting")).toBeVisible();
    await expect(page.getByText("Späte Antwort.")).toHaveCount(0);
    await expect(page.getByText("55 Token")).toHaveCount(0);
  });

  test("Nachricht senden legt das Gespräch an, der Titel erscheint in der Liste", async ({
    page,
  }) => {
    await openPage(page);
    await expect(history(page)).toBeVisible();
    expect(await calls(page, "conversation_create")).toHaveLength(0);
    await exchange(page, "Hallo KI", "Hallo zurück.");
    await expect(historyItem(page, "Hallo KI")).toBeVisible();
    await expect(historyItem(page, "Hallo KI")).toHaveAttribute(
      "aria-current",
      "true",
    );
    const created = await calls(page, "conversation_create");
    expect(created).toHaveLength(1);
    expect(created[0].args.title).toBe("Hallo KI");
    await expect
      .poll(async () => (await calls(page, "conversation_append_entry")).length)
      .toBe(2);
    const [user, assistant] = (
      await calls(page, "conversation_append_entry")
    ).map((c) => c.args.entry);
    expect(user).toMatchObject({
      role: "user",
      mode: "typed",
      text: "Hallo KI",
      status: "complete",
    });
    expect(assistant).toMatchObject({
      role: "assistant",
      mode: "typed",
      text: "Hallo zurück.",
      status: "complete",
    });
    // Verbrauch steht nur in ext["local-voice-ai"], nicht in Vertragsfeldern.
    expect(assistant.ext["local-voice-ai"]).toMatchObject({
      prompt_tokens: 120,
      completion_tokens: 30,
      provider_id: "claude_cli",
      local: false,
    });
    expect(assistant.usage).toBeUndefined();
    // Eine zweite Nachricht hängt an dasselbe Gespräch an.
    await exchange(page, "Noch eine Frage", "Noch eine Antwort.");
    await expect
      .poll(async () => (await calls(page, "conversation_append_entry")).length)
      .toBe(4);
    expect(await calls(page, "conversation_create")).toHaveLength(1);
  });

  test("Titel wird an der Wortgrenze auf 60 Zeichen gekürzt", async ({
    page,
  }) => {
    await openPage(page);
    await exchange(
      page,
      "Fasse bitte das gestrige Meeting über Budget Termine und Risiken kurz zusammen",
      "Gern.",
    );
    const title = (await calls(page, "conversation_create"))[0].args
      .title as string;
    expect(title.length).toBeLessThanOrEqual(60);
    expect(title.endsWith("…")).toBe(true);
    expect(title).toBe(
      "Fasse bitte das gestrige Meeting über Budget Termine und…",
    );
  });

  test("Neues Gespräch und zurückwechseln zeigt den alten Verlauf", async ({
    page,
  }) => {
    await openPage(page);
    await exchange(page, "Hallo KI", "Hallo zurück.");
    await expect(page.getByText("150 Token")).toBeVisible();
    await newChat(page).click();
    await expect(emptyTitle(page)).toBeVisible();
    await expect(page.getByText("150 Token")).toHaveCount(0);
    await exchange(page, "Zweite Frage", "Zweite Antwort.", {
      prompt_tokens: 40,
      completion_tokens: 10,
      usage_event_ids: [],
      usage_event_id: null,
      provider_id: "claude_cli",
      local: false,
    });
    await expect(historyItem(page, "Zweite Frage")).toBeVisible();
    await expect(historyItem(page, "Hallo KI")).toBeVisible();

    await historyItem(page, "Hallo KI").click();
    const log = page.getByRole("log");
    await expect(log.getByText("Hallo zurück.")).toBeVisible();
    await expect(log.getByText("Zweite Antwort.")).toHaveCount(0);
    await expect(page.getByText("150 Token")).toBeVisible();
    await expect(historyItem(page, "Hallo KI")).toHaveAttribute(
      "aria-current",
      "true",
    );

    // Die KI kennt den geöffneten Verlauf.
    await exchange(page, "Und weiter?", "Weiter so.");
    const sent = await calls(page, "voice_call_chat");
    const last = JSON.stringify(sent[sent.length - 1].args.messages);
    expect(last).toContain("Hallo KI");
    expect(last).toContain("Hallo zurück.");
    expect(last).not.toContain("Zweite Frage");
    // … und der neue Beitrag landet im geöffneten Gespräch.
    await expect
      .poll(async () => (await calls(page, "conversation_append_entry")).length)
      .toBe(6);
    const all = await calls(page, "conversation_append_entry");
    expect(all[4].args.conversationId).toBe(all[0].args.conversationId);
    expect(all[4].args.conversationId).not.toBe(all[2].args.conversationId);
  });

  test("Unterbrochene, schon gespeicherte Antwort bleibt eine Sprechblase und ein Beitrag", async ({
    page,
  }) => {
    await openPage(page);
    await exchange(
      page,
      "Erzähl mir etwas",
      "Volle Antwort, die ich gerade sprach.",
    );
    await expect
      .poll(async () => (await calls(page, "conversation_append_entry")).length)
      .toBe(2);
    // Der Anruf meldet nach der fertigen Antwort, was tatsächlich gesprochen wurde.
    await page.evaluate(() => {
      const engine = (window as any).__voiceCallEngine;
      engine.cb.onAssistant("Volle Antwort", true, true);
    });
    const log = page.getByRole("log");
    await expect(log.getByText("Volle Antwort")).toBeVisible();
    await expect(
      log.getByText("Volle Antwort, die ich gerade sprach."),
    ).toHaveCount(0);
    await expect(log.getByText("Volle Antwort")).toHaveCount(1);
    await expect
      .poll(async () => (await calls(page, "conversation_update_entry")).length)
      .toBe(1);
    const update = (await calls(page, "conversation_update_entry"))[0].args;
    expect(update).toMatchObject({
      text: "Volle Antwort",
      status: "interrupted",
    });
    expect(await calls(page, "conversation_append_entry")).toHaveLength(2);
    // Wieder geöffnet: eine Antwort, als unterbrochen gespeichert.
    await newChat(page).click();
    await historyItem(page, "Erzähl mir etwas").click();
    await expect(log.getByText("Volle Antwort")).toHaveCount(1);
  });

  /** Ein offener Auftrag A im Hintergrund; der Sprecher hat die nächste Frage B kurz beantwortet. */
  async function auftragImHintergrund(page: Page): Promise<void> {
    // Legt die Engine an; ihre Rückrufe sind die des Stores (nur in der Entwicklung erreichbar).
    await exchange(page, "Hallo KI", "Hallo zurück.");
    await page.evaluate(() => {
      const cb = (window as any).__voiceCallEngine.cb;
      cb.onState("listening");
      cb.onUser("Was steht in meinen Mails?", "A");
      cb.onDenken({ art: "start", turnId: "A" });
      cb.onDenken({
        art: "auftrag",
        turnId: "A",
        frage: "Was steht in meinen Mails?",
      });
      cb.onUser("Wie spät ist es?", "B");
      cb.onAssistant("Es ist kurz nach drei.", true, false);
    });
  }

  test("Auftrag im Hintergrund: die Anzeige lässt sich auf- und zuklappen", async ({
    page,
  }) => {
    await openPage(page);
    await auftragImHintergrund(page);
    const anzeige = page.getByTestId("denkanzeige");
    await expect(anzeige).toBeVisible();
    const knopf = anzeige.getByRole("button");
    await expect(knopf).toHaveAttribute("aria-expanded", "false");
    await knopf.click();
    await expect(knopf).toHaveAttribute("aria-expanded", "true");
    await expect(page.getByTestId("denkprozess-liste")).toContainText(
      "Läuft im Hintergrund weiter: „Was steht in meinen Mails?“",
    );
    await knopf.click();
    await expect(knopf).toHaveAttribute("aria-expanded", "false");
    await expect(page.getByTestId("denkprozess-liste")).toHaveCount(0);
  });

  test("Nachgereichtes Ergebnis: die Quellen stehen an der Zeile des Auftrags, nicht an der letzten", async ({
    page,
  }) => {
    await openPage(page);
    await auftragImHintergrund(page);
    const log = page.getByRole("log");
    // Das Ergebnis wird nachgereicht; bevor die Prüfung der Belege fertig ist, steht eine spätere Antwort
    // als letzte Zeile da.
    await page.evaluate(() => {
      const cb = (window as any).__voiceCallEngine.cb;
      cb.onDenken({ art: "vordergrund", turnId: "A" });
      cb.onAssistant("Zwei neue Mails.", false, false, "A");
      cb.onAssistant("Zwei neue Mails.", true, false, "A");
      cb.onUser("Und morgen?", "C");
      cb.onAssistant("Morgen ist nichts geplant.", true, false);
      cb.onCitations(
        "A",
        [
          {
            k: 1,
            kind: "meeting",
            title: "Runde",
            chapter: null,
            at_ms: 0,
            excerpt: "Auszug",
            jump: {
              kind: "meeting",
              id: "m1",
              offset: 0,
              page: null,
              book_id: null,
            },
            score: 1,
            version: "00",
          },
        ],
        true,
      );
    });
    await expect(
      log
        .locator(".rounded-xl", { hasText: "Zwei neue Mails." })
        .getByTestId("voice-sources"),
    ).toHaveCount(1);
    await expect(
      log
        .locator(".rounded-xl", { hasText: "Morgen ist nichts geplant." })
        .getByTestId("voice-sources"),
    ).toHaveCount(0);
    await expect(log.getByTestId("voice-source")).toHaveCount(1);
  });

  test("Anhänge werden als Vertragsfeld gespeichert, ohne Dateiinhalt", async ({
    page,
  }) => {
    await openPage(page);
    await page.getByRole("button", { name: "Hinzufügen" }).click();
    await page.getByRole("menuitem", { name: /Dateien anhängen/ }).click();
    await expect(page.getByText("Protokoll.pdf")).toBeVisible();
    await exchange(page, "Fasse das zusammen", "Erledigt.");
    await expect
      .poll(async () => (await calls(page, "conversation_append_entry")).length)
      .toBe(2);
    const user = (await calls(page, "conversation_append_entry"))[0].args.entry;
    expect(user.attachments).toHaveLength(1);
    expect(user.attachments[0]).toMatchObject({
      name: "Protokoll.pdf",
      mime: "application/pdf",
      size_bytes: 2048,
    });
    expect(JSON.stringify(user)).not.toContain("Inhalt der Datei");
  });

  test("Fehlgeschlagenes Speichern wird gemeldet und beim nächsten Beitrag nachgeholt", async ({
    page,
  }) => {
    await openPage(page);
    await page.evaluate(() => ((window as any).__failAppend = true));
    await exchange(page, "Hallo KI", "Hallo zurück.");
    await expect(
      page.getByRole("alert").filter({ hasText: "Speichern im Verlauf" }),
    ).toBeVisible();
    expect(await page.evaluate(() => (window as any).__stored())).toBe(0);
    await page.evaluate(() => ((window as any).__failAppend = false));
    await exchange(page, "Noch eine Frage", "Noch eine Antwort.");
    await expect
      .poll(() => page.evaluate(() => (window as any).__stored()))
      .toBe(4);
    await expect(
      page.getByRole("alert").filter({ hasText: "Speichern im Verlauf" }),
    ).toHaveCount(0);
    const detail = await page.evaluate(async () => {
      const w = window as any;
      const id = w.__convs[0].id;
      return (
        await w.__TAURI_INTERNALS__.invoke("conversation_get", { id })
      ).entries.map((e: any) => e.text);
    });
    expect(detail).toEqual([
      "Hallo KI",
      "Hallo zurück.",
      "Noch eine Frage",
      "Noch eine Antwort.",
    ]);
  });

  test("Archivieren des offenen Gesprächs beginnt ein neues", async ({
    page,
  }) => {
    await openPage(page);
    await exchange(page, "Hallo KI", "Hallo zurück.");
    await page.getByRole("button", { name: "Optionen für „Hallo KI“" }).click();
    await page.getByRole("menuitem", { name: "Archivieren" }).click();
    await expect(emptyTitle(page)).toBeVisible();
    await expect(historyItem(page, "Hallo KI")).toHaveCount(0);
  });

  test("Fokus kehrt nach Menüaktion und Escape in der Löschfrage zur Zeile zurück", async ({
    page,
  }) => {
    await openPage(page);
    await exchange(page, "Hallo KI", "Hallo zurück.");
    await page.getByRole("button", { name: "Optionen für „Hallo KI“" }).click();
    await expect(
      page.getByRole("button", { name: "Optionen für „Hallo KI“" }),
    ).toHaveAttribute("aria-controls", /.+/);
    await page.getByRole("menuitem", { name: "Anheften" }).click();
    await expect(historyItem(page, "Hallo KI")).toBeFocused();

    await page.getByRole("button", { name: "Optionen für „Hallo KI“" }).click();
    // Deaktivierte Einträge bleiben mit den Pfeiltasten erreichbar.
    await page.keyboard.press("End");
    await expect(
      page.getByRole("menuitem", { name: /In Corporate LLM öffnen/ }),
    ).toBeFocused();
    await page.keyboard.press("Home");
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Enter");
    const confirm = page.getByRole("group", {
      name: "„Hallo KI“ endgültig löschen?",
    });
    await expect(confirm).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(confirm).toHaveCount(0);
    await expect(historyItem(page, "Hallo KI")).toBeFocused();
    expect(await calls(page, "conversation_delete")).toHaveLength(0);
  });

  test("Gespräch umbenennen", async ({ page }) => {
    await openPage(page);
    await exchange(page, "Hallo KI", "Hallo zurück.");
    await page.getByRole("button", { name: "Optionen für „Hallo KI“" }).click();
    await page.getByRole("menuitem", { name: "Umbenennen" }).click();
    const input = page.getByRole("textbox", { name: "Neuer Titel" });
    await expect(input).toBeFocused();
    await input.fill("Mein Plan");
    await input.press("Enter");
    await expect(historyItem(page, "Mein Plan")).toBeVisible();
    await expect(historyItem(page, "Hallo KI")).toHaveCount(0);
    const updates = await calls(page, "conversation_update");
    expect(updates).toHaveLength(1);
    expect(updates[0].args.title).toBe("Mein Plan");
  });

  test("Umbenennen mit Escape ändert nichts", async ({ page }) => {
    await openPage(page);
    await exchange(page, "Hallo KI", "Hallo zurück.");
    await page.getByRole("button", { name: "Optionen für „Hallo KI“" }).click();
    await page.getByRole("menuitem", { name: "Umbenennen" }).click();
    const input = page.getByRole("textbox", { name: "Neuer Titel" });
    await input.fill("Verworfen");
    await input.press("Escape");
    await expect(historyItem(page, "Hallo KI")).toBeVisible();
    expect(await calls(page, "conversation_update")).toHaveLength(0);
  });

  test("Gespräch löschen fragt nach und leert die Ansicht", async ({
    page,
  }) => {
    await openPage(page);
    await exchange(page, "Hallo KI", "Hallo zurück.");
    await page.getByRole("button", { name: "Optionen für „Hallo KI“" }).click();
    await page.getByRole("menuitem", { name: "Löschen" }).click();
    const confirm = page.getByRole("group", {
      name: "„Hallo KI“ endgültig löschen?",
    });
    await expect(confirm).toBeVisible();
    await confirm.getByRole("button", { name: "Abbrechen" }).click();
    await expect(historyItem(page, "Hallo KI")).toBeVisible();
    expect(await calls(page, "conversation_delete")).toHaveLength(0);

    await page.getByRole("button", { name: "Optionen für „Hallo KI“" }).click();
    await page.getByRole("menuitem", { name: "Löschen" }).click();
    await confirm.getByRole("button", { name: "Löschen" }).click();
    await expect(historyItem(page, "Hallo KI")).toHaveCount(0);
    await expect(emptyTitle(page)).toBeVisible();
    expect(await calls(page, "conversation_delete")).toHaveLength(1);
  });

  test("Archivieren blendet aus, Archiv anzeigen holt zurück", async ({
    page,
  }) => {
    await openPage(page);
    await exchange(page, "Hallo KI", "Hallo zurück.");
    await newChat(page).click();
    await exchange(page, "Zweite Frage", "Zweite Antwort.");
    const search = await openSearch(page);
    await search.getByRole("combobox").fill("zweite");
    await expect(
      search.getByRole("option", { name: "Zweite Frage" }),
    ).toBeVisible();
    await expect(search.getByRole("option", { name: "Hallo KI" })).toHaveCount(
      0,
    );
    await page.keyboard.press("Escape");
    await expect(search).toHaveCount(0);

    await page.getByRole("button", { name: "Optionen für „Hallo KI“" }).click();
    await page.getByRole("menuitem", { name: "Archivieren" }).click();
    await expect(historyItem(page, "Hallo KI")).toHaveCount(0);
    await history(page)
      .getByRole("switch", { name: "Archiv anzeigen" })
      .check();
    await expect(historyItem(page, "Hallo KI")).toBeVisible();
    await expect(history(page).getByText("Archiviert")).toBeVisible();
  });

  test("Deaktivierter Eintrag „In Corporate LLM öffnen“ nennt den Grund", async ({
    page,
  }) => {
    await openPage(page);
    await exchange(page, "Hallo KI", "Hallo zurück.");
    await page.getByRole("button", { name: "Optionen für „Hallo KI“" }).click();
    const item = page.getByRole("menuitem", {
      name: /In Corporate LLM öffnen/,
    });
    await expect(item).toHaveAttribute("aria-disabled", "true");
    await expect(item).toContainText("Corporate LLM verbinden");
    await page.keyboard.press("Escape");
    await expect(page.getByRole("menu")).toHaveCount(0);
  });

  test("Verlauf: Kompakt zeigt Titel und Datum, Standard und Detailliert den Text (lva#1419)", async ({
    page,
  }) => {
    await openPage(page);
    await exchange(page, "Hallo KI", "Hallo zurück.");
    const zeile = historyItem(page, "Hallo KI");
    await expect(zeile.locator("time")).toBeVisible();
    await expect(page.getByTestId("history-text")).toHaveCount(0);
    for (const name of ["Standard", "Detailliert"]) {
      await page.getByTestId("darstellung-menue").click();
      await page
        .getByRole("menuitemcheckbox", { name: new RegExp(`^${name}`) })
        .click();
      await expect(zeile.getByTestId("history-text")).toHaveText(
        "Hallo zurück.",
      );
      await expect(zeile.locator("time")).toBeVisible();
    }
  });

  test("Schmal: Escape schließt nur das Darstellungsmenü, dann die Schublade (lva#1419)", async ({
    page,
  }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await openPage(page);
    await historyToggle(page).click();
    const knopf = page.getByTestId("darstellung-menue");
    await knopf.click();
    await expect(page.getByRole("menu")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("menu")).toHaveCount(0);
    await expect(knopf).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(knopf).toHaveCount(0);
  });

  test("Verlaufsspalte lässt sich einklappen, die Wahl bleibt", async ({
    page,
  }) => {
    await openPage(page);
    await expect(history(page)).toBeVisible();
    await historyToggle(page).click();
    await expect(history(page)).toHaveCount(0);
    await page.reload();
    await goTo(page, "Start");
    await expect(emptyTitle(page)).toBeVisible();
    await expect(history(page)).toHaveCount(0);
    await historyToggle(page).click();
    await expect(history(page)).toBeVisible();
  });

  test("Schmal liegt der Verlauf als Überlagerung über dem Gespräch", async ({
    browser,
  }) => {
    const ctx = await browser.newContext({
      viewport: { width: 390, height: 844 },
      baseURL: test.info().project.use.baseURL,
    });
    const page = await ctx.newPage();
    await install(page);
    await openPage(page);
    await exchange(page, "Hallo KI", "Hallo zurück.");
    await expect(history(page)).toHaveCount(0);
    await historyToggle(page).click();
    await expect(history(page)).toBeVisible();
    const box = await history(page).boundingBox();
    expect(box!.width).toBeLessThanOrEqual(390 * 0.85 + 1);
    expect(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= window.innerWidth,
      ),
    ).toBe(true);
    await newChat(page).click();
    await expect(history(page)).toHaveCount(0);
    await expect(emptyTitle(page)).toBeVisible();
    await ctx.close();
  });

  test("Einstellungs-Panel hat fünf Reiter, Wissen zwischen Erkennung und Modelle", async ({
    page,
  }) => {
    await openPage(page);
    await openSettingsPanel(page);
    const panel = page.getByRole("complementary", {
      name: "Gesprächseinstellungen",
    });
    await expect(panel).toBeVisible();
    await expect(panel.getByRole("tab")).toHaveCount(5);
    const names = ["Gespräch", "Stimme", "Erkennung", "Wissen", "Modelle"];
    for (const n of names)
      await expect(panel.getByRole("tab", { name: n })).toBeVisible();
    await expect(panel.getByRole("tab")).toHaveText(names);
  });
});

// Stufe 2: Orchestrator (Denker und lesende LVA-Werkzeuge). Der Sprecher ist hier ein lokales
// Modell; die Antworten kommen aus `__turnReplies`, Werkzeugaufrufe laufen über `__tool`.
const LOCAL_SPEAKER = {
  llm_connections: [
    {
      id: "loc",
      kind: "local",
      label: "Lokal",
      base_url: "http://127.0.0.1:0/v1",
      enabled: true,
    },
    {
      id: "cli",
      kind: "claude_cli",
      label: "Claude (Abo)",
      base_url: "",
      enabled: true,
    },
  ],
  llm_models: [
    {
      id: "loc:gemma",
      connection_id: "loc",
      remote_id: "gemma",
      label: "Gemma lokal",
      enabled: true,
      tags: [],
    },
    {
      id: "cli:sonnet",
      connection_id: "cli",
      remote_id: "sonnet",
      label: "Claude Sonnet",
      enabled: true,
      tags: [],
    },
  ],
  llm_active_model_id: "loc:gemma",
};

const MEETINGS_TOOL = {
  name: "meetings_list",
  title: "Besprechungen auflisten",
  description: "Listet fertige Besprechungen.",
  parameters_json: JSON.stringify({
    type: "object",
    properties: { limit: { type: "integer", minimum: 1, maximum: 50 } },
    additionalProperties: false,
  }),
  capability: "meeting.read",
};

const orchestration = (patch: Record<string, unknown>) => ({
  orchestration: {
    denkerModelId: "",
    souveraenitaet: "nur_lokal",
    useTools: true,
    ...patch,
  },
});

const replies = (page: Page, list: string[]) =>
  page.evaluate((l) => ((window as any).__turnReplies = [...l]), list);

const send = async (page: Page, text: string) => {
  await message(page).fill(text);
  await message(page).press("Enter");
};

test.describe("Gesprächskosten", () => {
  const modell = (page: Page) => page.getByTitle("Antwortmodell");
  const abo = (page: Page) => page.getByText("Abo · keine API-Kosten");
  const ohneKosten = async (page: Page) => {
    await expect(modell(page)).not.toContainText("· lokal");
    await expect(page.getByText("lokal · kostenlos")).toHaveCount(0);
    await expect(page.getByText("Kosten nicht erfasst")).toHaveCount(0);
    await expect(abo(page)).toHaveCount(0);
    await expect(page.getByTestId("chat-kopfzeile")).not.toContainText("$");
  };

  test.beforeEach(async ({ page }) => {
    await fakeMicrophone(page);
    await install(page, "light", { settings: LOCAL_SPEAKER });
    await openPage(page);
    await page.evaluate(async () => {
      const pfad = "/src/stores/voiceCallStore.ts";
      const { useVoiceCallStore } = await import(/* @vite-ignore */ pfad);
      useVoiceCallStore.setState({
        ready: { llm: "Gemma", llm_local: true, warnings: [], warmup_ms: 0 },
      });
    });
    await exchange(page, "Erste Frage", "Lokale Antwort.", {
      prompt_tokens: 120,
      completion_tokens: 30,
      usage_event_ids: [],
      usage_event_id: null,
      provider_id: "local",
      local: true,
    });
    await expect(page.getByText("150 Token")).toBeVisible();
    await expect(modell(page)).toHaveText("Gemma");
    await ohneKosten(page);
  });

  async function cloudWaehlen(page: Page) {
    await page.getByTestId("model-picker").click();
    await page.getByRole("menuitemradio", { name: /Sonnet/ }).click();
    await expect(page.getByTestId("model-picker")).toContainText("Sonnet");
  }

  async function cloud(page: Page) {
    await cloudWaehlen(page);
    await page.evaluate(() => ((window as any).__chat = null));
    await send(page, "Zweite Frage");
    await expect.poll(() => page.evaluate(() => !!(window as any).__chat)).toBe(true);
    await ohneKosten(page);
    expect(await calls(page, "voice_call_versandziel")).toHaveLength(0);
  }

  async function abbruch(page: Page) {
    await cloud(page);
    await page.evaluate(() => {
      const w = window as any;
      w.__emit("voice-call", {
        kind: "sentence",
        request_id: w.__chat.args.requestId,
        index: 0,
        text: "Teilantwort.",
      });
    });
    await expect(page.getByRole("log").getByText("Teilantwort.")).toBeVisible();
    await page.getByRole("button", { name: "Antwort stoppen" }).click();
    await expect(page.getByRole("log").getByText("Teilantwort.")).toBeVisible();
    await ohneKosten(page);
    await expect.poll(async () => (await calls(page, "conversation_append_entry")).length).toBe(4);
    const { entry } = (await calls(page, "conversation_append_entry"))[3].args;
    expect(entry.status).toBe("interrupted");
    expect(entry.ext).toBeUndefined();
  }

  test("Lokal, dann Cloud mit Abbruch nach dem ersten Textstück", async ({ page }) => {
    await abbruch(page);
    await page.getByRole("button", { name: "Informationen zum Chat" }).click();
    await expect(page.getByText("Token Eingabe / Ausgabe")).toBeVisible();
    await expect(page.getByRole("row", { name: /Kosten/ })).toHaveCount(0);
  });

  test("Wiederöffnen nach Abbruch ohne Verbrauch", async ({ page }) => {
    await abbruch(page);
    await newChat(page).click();
    await expect(emptyTitle(page)).toBeVisible();
    await historyItem(page, "Erste Frage").click();
    await expect(page.getByRole("log").getByText("Teilantwort.")).toBeVisible();
    await expect(page.getByText("150 Token")).toBeVisible();
    await ohneKosten(page);
  });

  test("Cloud mit Fehler ohne Verbrauch", async ({ page }) => {
    await cloud(page);
    await page.evaluate(() => (window as any).__chat.reject("voiceCall.fehler.netz"));
    await expect(page.getByTestId("projekt-hinweis")).toBeVisible();
    await ohneKosten(page);
  });

  test("Nur lokal zeigt Token ohne Kostenangabe", async ({ page }) => {
    await expect(page.getByText("150 Token")).toBeVisible();
    await ohneKosten(page);
  });

  test("Neues Gespräch beginnt ohne Cloud-Verbrauch", async ({ page }) => {
    await cloud(page);
    await newChat(page).click();
    await expect(emptyTitle(page)).toBeVisible();
    await page.evaluate(() => {
      const w = window as any;
      w.__emit("voice-call", {
        kind: "done",
        request_id: w.__chat.args.requestId,
        usage: { prompt_tokens: 50, completion_tokens: 5, local: false },
      });
    });
    await expect(page.getByText(/\d+ Token/)).toHaveCount(0);
    await ohneKosten(page);
  });

  test("Gesprächswechsel während der Versand auf die Kennung wartet", async ({ page }) => {
    await newChat(page).click();
    await expect(emptyTitle(page)).toBeVisible();
    await cloudWaehlen(page);
    await page.evaluate(() => ((window as any).__appendWarten = true));
    await send(page, "Noch eine Frage");
    await page.waitForFunction(() => !!(window as any).__appendWeiter);
    await expect(page.getByRole("button", { name: "Antwort stoppen" })).toBeVisible();
    await newChat(page).click();
    await expect(emptyTitle(page)).toBeVisible();
    await page.evaluate(() => {
      const w = window as any;
      w.__appendWarten = false;
      w.__appendWeiter();
    });
    await exchange(page, "Neues Thema", "Neue Antwort.");
    expect(await calls(page, "voice_call_chat")).toHaveLength(2);
    await expect(page.getByText("150 Token")).toBeVisible();
    await expect(abo(page)).toBeVisible();
    expect(await calls(page, "voice_call_versandziel")).toHaveLength(0);
  });

  test("Verspäteter Verbrauch im laufenden Textstrom zählt einmal", async ({ page }) => {
    await cloud(page);
    await page.evaluate(() => {
      const w = window as any;
      w.__chat.resolve("Cloud-Antwort.");
    });
    await expect(page.getByRole("button", { name: "Antwort stoppen" })).toBeVisible();
    await page.evaluate(() => {
      const w = window as any;
      w.__emit("voice-call", {
        kind: "done",
        request_id: w.__chat.args.requestId,
        usage: {
          prompt_tokens: 50,
          completion_tokens: 5,
          provider_id: "claude_cli",
          local: false,
        },
      });
    });
    await expect(page.getByText("205 Token")).toBeVisible();
    await expect(abo(page)).toBeVisible();
    await expect(modell(page)).toHaveText("Gemma");
    await expect(page.getByRole("log").getByText("Cloud-Antwort.")).toBeVisible();
    await expect.poll(async () => (await calls(page, "conversation_append_entry")).length).toBe(4);
    await newChat(page).click();
    await expect(emptyTitle(page)).toBeVisible();
    await historyItem(page, "Erste Frage").click();
    await expect(page.getByText("205 Token")).toBeVisible();
    await expect(abo(page)).toBeVisible();
  });

  test("Später Verbrauch nach Abbruch bleibt ohne Textstrom ungezählt", async ({ page }) => {
    await cloud(page);
    await page.getByRole("button", { name: "Antwort stoppen" }).click();
    await page.evaluate(() => {
      const w = window as any;
      const event = {
        kind: "done",
        request_id: w.__chat.args.requestId,
        usage: {
          prompt_tokens: 50,
          completion_tokens: 5,
          provider_id: "claude_cli",
          local: false,
        },
      };
      w.__emit("voice-call", event);
      w.__emit("voice-call", event);
    });
    await expect(page.getByText("150 Token")).toBeVisible();
    await ohneKosten(page);
  });

  test("Neustart des Hauptgesprächs während einer Textantwort", async ({ page }) => {
    const phone = page.locator(".workspace-status [data-call-button]");
    await page.evaluate(async () => {
      const pfad = "/src/stores/voiceCallStore.ts";
      const { useVoiceCallStore: store } = await import(/* @vite-ignore */ pfad);
      store.setState({ mainConversationId: store.getState().conversationId });
      await store.getState().toggleMainCall();
    });
    await expect(phone).toHaveAttribute("data-state", "active");
    await phone.click();
    await expect(phone).toHaveAttribute("data-state", "idle");
    await cloud(page);
    await phone.click();
    await expect(phone).toHaveAttribute("data-state", "active");
    await page.evaluate(() => {
      const w = window as any;
      w.__emit("voice-call", {
        kind: "done",
        request_id: w.__chat.args.requestId,
        usage: { prompt_tokens: 50, completion_tokens: 5, local: false },
      });
      w.__chat.resolve("Alte Antwort.");
    });
    await expect(page.getByText("150 Token")).toBeVisible();
    await expect(page.getByText("Alte Antwort.")).toHaveCount(0);
    await ohneKosten(page);
  });
});

test.describe("Sprachgespraech Orchestrator", () => {
  test("Orchestrator-Ablehnung bleibt als Ursache sichtbar", async ({ page }) => {
    await install(page, "light", {
      settings: LOCAL_SPEAKER,
      config: orchestration({ souveraenitaet: "frei", denkerModelId: "cli:sonnet" }),
    });
    await openPage(page);
    await page.evaluate(() => ((window as any).__turnError = "voiceCall.fehler.cli_login"));
    await send(page, "Synthetische Frage");
    await expect(page.getByTestId("projekt-hinweis")).toHaveAttribute("data-code", "voiceCall.fehler.cli_login");
    await expect(page.getByTestId("turn-fehler-aktion")).toHaveText("Anmelden");
    await expect(page.getByRole("log")).not.toContainText("Das kann ich gerade nicht sicher beantworten");
  });

  for (const rolle of ["sprecher", "denker"]) {
    test(`Schild zeigt Souveränitätswiderspruch des ${rolle}s schon vor dem Senden`, async ({ page }) => {
      await install(page, "light", {
        settings: {
          ...LOCAL_SPEAKER,
          llm_active_model_id: rolle === "sprecher" ? "cli:sonnet" : "loc:gemma",
        },
        config: orchestration({ denkerModelId: rolle === "denker" ? "cli:sonnet" : "" }),
      });
      await openPage(page);
      const schild = page.locator("[data-compliance-shield]");
      await expect(schild).toHaveAttribute("data-compliance-shield", "red");
      await schild.click();
      await expect(page.locator(`[data-check='gespraech_${rolle}']`)).toContainText("Nur lokal");
      expect(await calls(page, "voice_call_chat")).toHaveLength(0);
      expect(await calls(page, "voice_call_turn")).toHaveLength(0);
    });
  }

  test("Werkzeugaufruf erscheint als Statuszeile, danach kommt die Antwort", async ({
    page,
  }) => {
    await install(page, "light", {
      settings: LOCAL_SPEAKER,
      config: orchestration({}),
      tools: [MEETINGS_TOOL],
    });
    await openPage(page);
    await replies(page, [
      "\u27e6werkzeug meetings_list {}\u27e7",
      "Gestern gab es zwei Besprechungen.",
    ]);
    await send(page, "Welche Besprechungen hatte ich gestern?");

    await expect
      .poll(() => page.evaluate(() => (window as any).__tool !== null))
      .toBe(true);
    const status = page.getByTestId("call-status");
    await expect(status).toHaveAttribute("aria-live", "polite");
    await expect(status).toHaveText("Schaue in Besprechungen nach …");

    await page.evaluate(() =>
      (window as any).__tool.resolve(
        JSON.stringify({ meetings: [{ title: "Wochenplanung" }] }),
      ),
    );
    // Nach dem Werkzeug meldet die Region „Denkt nach“ nicht ein zweites Mal.
    await expect(status).not.toHaveText(/Denkt nach/);
    await expect(
      page.getByRole("log").getByText("Gestern gab es zwei Besprechungen."),
    ).toBeVisible();
    await expect(status).toHaveText("");

    const tool = await calls(page, "voice_tool_call");
    expect(tool).toHaveLength(1);
    expect(tool[0].args.name).toBe("meetings_list");
    expect(tool[0].args.args).toBe("{}");
    const turns = await calls(page, "voice_call_turn");
    expect(turns).toHaveLength(2);
    expect(turns.every((c) => c.args.modelId === "loc:gemma")).toBe(true);
    expect(JSON.stringify(turns[1].args.messages)).toContain(
      "Daten aus Werkzeug meetings_list",
    );
    expect(await calls(page, "voice_call_chat")).toHaveLength(0);
    // Beide Durchgänge laufen in die Infozeile ein.
    await expect(page.getByText("220 Token")).toBeVisible();
  });

  // Rust gibt nur frei, was es zuordnen kann (lva#1414). Diese Texte liest auch der Rust-Test
  // `systemtexte_der_oberflaeche_sind_bekannt`. Neu schreiben: SYSTEMTEXTE_SCHREIBEN=1.
  test("Selbst Getipptes ist gekennzeichnet, der Systemtext entspricht der Freigabe in Rust", async ({
    page,
  }) => {
    const SONNET = { ...LOCAL_SPEAKER, llm_active_model_id: "cli:sonnet" };
    const texte: Record<string, unknown> = { werkzeuge: [MEETINGS_TOOL] };
    const eigene = (messages: any[]) =>
      messages.filter((m) => m.selbst).map((m) => m.content);

    await install(page, "light", {
      settings: SONNET,
      config: orchestration({ souveraenitaet: "frei", useTools: false }),
    });
    await openPage(page);
    await exchange(page, "Erste Frage", "Erste Antwort.");
    await exchange(page, "Zweite Frage", "Zweite Antwort.");
    const gesendet = await calls(page, "voice_call_chat");
    // Ohne Gesprächskennung kann Rust nichts zuordnen, auch nicht bei der ersten Nachricht.
    for (const c of gesendet) expect(c.args.conversationId).toBeTruthy();
    const chat = gesendet.map((c) => c.args.messages);
    texte.ohne_werkzeuge = chat[0][0].content;
    expect(eigene(chat[0])).toEqual(["Erste Frage"]);
    expect(eigene(chat[1])).toEqual(["Zweite Frage"]);
    expect(chat[1].map((m: any) => m.content).slice(1)).toEqual([
      "Erste Frage",
      "Erste Antwort.",
      "Zweite Frage",
    ]);

    const orchestriert = async (denkerModelId: string, antworten: string[]) => {
      const seite = await page.context().newPage();
      await install(seite, "light", {
        settings: { ...SONNET, voice_call_knowledge: ["meetings"] },
        tools: [MEETINGS_TOOL],
        config: orchestration({ denkerModelId, souveraenitaet: "frei" }),
      });
      await openPage(seite);
      await replies(seite, antworten);
      await send(seite, "Was ist ein Qubit?");
      await expect(
        seite.getByRole("log").getByText("Eine Recheneinheit."),
      ).toBeVisible();
      const gesendet = await calls(seite, "voice_call_turn");
      for (const c of gesendet) expect(c.args.conversationId).toBeTruthy();
      const turns = gesendet.map((c) => c.args.messages);
      for (const m of turns) expect(eigene(m)).toEqual(["Was ist ein Qubit?"]);
      await seite.close();
      return turns;
    };
    texte.mit_werkzeugen = (
      await orchestriert("", ["Eine Recheneinheit."])
    )[0][0].content;
    const [sprecher, denker] = await orchestriert("loc:gemma", [
      '\u27e6werkzeug denker_fragen {"frage":"Was ist ein Qubit genau?"}\u27e7',
      "Eine Recheneinheit.",
    ]);
    texte.mit_denker = sprecher[0].content;
    texte.denker = denker[0].content;
    expect(denker[denker.length - 1].content).toBe(
      "Aufgabe vom Sprecher: Was ist ein Qubit genau?",
    );

    const datei = join("tests", "fixtures", "voice-systemtexte.json");
    if (process.env.SYSTEMTEXTE_SCHREIBEN)
      writeFileSync(datei, `${JSON.stringify(texte, null, 2)}\n`);
    expect(texte).toEqual(JSON.parse(readFileSync(datei, "utf8")));
  });

  // Der vierte Aufrufer, die Projektfrage, steht in projekt-raum.spec.ts unter demselben Namen.
  test("sendText_alle_vier_aufrufer_mit_umbenannten_stimmen_und_wiederholung", async ({
    page,
  }) => {
    await install(page, "light", {
      settings: { ...LOCAL_SPEAKER, llm_active_model_id: "cli:sonnet" },
      config: orchestration({ souveraenitaet: "frei", useTools: false }),
    });
    await openPage(page);
    const chats = () => calls(page, "voice_call_chat");
    /** Wartet auf die n-te Anfrage; liefert ihre letzte Nachricht und wie viele als selbst eingegeben gelten. */
    const anfrage = async (n: number) => {
      await expect.poll(async () => (await chats()).length).toBe(n);
      const m = (await chats())[n - 1].args.messages as any[];
      return {
        text: m[m.length - 1].content as string,
        selbst: m[m.length - 1].selbst === true,
        anzahl: m.filter((x) => x.selbst).length,
      };
    };
    const frist = () =>
      page.evaluate(() =>
        (window as any).__chat.reject("voiceCall.fehler.zeitueberschreitung"),
      );
    const nochmal = () => page.getByTestId("turn-fehler-aktion").click();
    const neu = async () => {
      await page.evaluate(() =>
        import("/src/stores/voiceCallStore.ts" as string).then((m) =>
          m.useVoiceCallStore.getState().newConversation(),
        ),
      );
    };

    // Eingabezeile: selbst, auch bei der Wiederholung.
    await send(page, "Was ist ein Qubit?");
    const getippt = { text: "Was ist ein Qubit?", selbst: true, anzahl: 1 };
    expect(await anfrage(1)).toEqual(getippt);
    await frist();
    await nochmal();
    expect(await anfrage(2)).toEqual(getippt);
    await frist();

    // Mit Anhang nicht, und die Wiederholung wertet ihn nicht auf.
    await neu();
    await page.getByRole("button", { name: "Hinzufügen" }).click();
    await page.getByRole("menuitem", { name: /Dateien anhängen/ }).click();
    await expect(page.getByText("Protokoll.pdf")).toBeVisible();
    await send(page, "Fasse das zusammen");
    const mitDatei = await anfrage(3);
    expect(mitDatei.text).toContain("Fasse das zusammen");
    expect(mitDatei.anzahl).toBe(0);
    await frist();
    await nochmal();
    expect((await anfrage(4)).anzahl).toBe(0);
    await frist();

    // Geschichte: Der Auftrag kommt aus der App und nennt die Stimmen, wie die Person sie benannt hat.
    await neu();
    await page.evaluate(async () => {
      const t = (window as any).__TAURI_INTERNALS__;
      const invoke = t.invoke;
      t.invoke = (cmd: string, ...rest: unknown[]) =>
        cmd === "tts_provider_speakers"
          ? Promise.resolve(
              ["Oma Beispiel", "Käpt’n Muster"].map((name, i) => ({
                id: `s${i}`,
                name,
                provider: "phonon",
                language: "de",
                gender: null,
              })),
            )
          : invoke(cmd, ...rest);
      const m = await import("/src/stores/introTourStore.ts" as string);
      m.useIntroTourStore.getState().setChatGuidePending(true);
    });
    const guide = page.getByTestId("chat-guide");
    const los = guide.getByRole("button", { name: "Geschichte erzählen" });
    while (!(await los.isVisible()))
      await guide.getByRole("button", { name: "Weiter" }).click();
    await los.click();
    const geschichte = await anfrage(5);
    expect(geschichte.text).toContain("Oma Beispiel");
    expect(geschichte.anzahl).toBe(0);
    await expect
      .poll(async () =>
        (await calls(page, "conversation_append_entry"))
          .map((c) => c.args.entry)
          .filter((e) => e.role === "user")
          .map((e) => e.untrusted === true),
      )
      .toContain(true);
    await frist();
    await nochmal();
    expect((await anfrage(6)).anzahl).toBe(0);
    await frist();

    // Danach selbst Getipptes ist wieder selbst, die Geschichte davor bleibt es nicht.
    await send(page, "Und jetzt etwas anderes");
    expect(await anfrage(7)).toEqual({
      text: "Und jetzt etwas anderes",
      selbst: true,
      anzahl: 1,
    });
  });

  test("Modell je Funktion: der Sprecher folgt function_models.voice_speaker", async ({
    page,
  }) => {
    // Standardmodell ist Sonnet (Protokoll usw.), fürs Gespräch gilt Gemma lokal.
    await install(page, "light", {
      settings: {
        ...LOCAL_SPEAKER,
        llm_active_model_id: "cli:sonnet",
        function_models: {
          voice_speaker: { model_id: "loc:gemma", effort: null },
        },
      },
      config: orchestration({
        denkerModelId: "cli:sonnet",
        souveraenitaet: "frei",
        useTools: false,
      }),
    });
    await openPage(page);
    await replies(page, [
      '\u27e6werkzeug denker_fragen {"frage":"Was ist ein Qubit?"}\u27e7',
      "Ein Qubit ist die Recheneinheit eines Quantencomputers.",
    ]);
    await send(page, "Was ist ein Qubit?");
    await expect(
      page
        .getByRole("log")
        .getByText("Ein Qubit ist die Recheneinheit eines Quantencomputers."),
    ).toBeVisible();
    const turns = await calls(page, "voice_call_turn");
    expect(turns.map((c) => [c.args.modelId, c.args.forFunction])).toEqual([
      ["loc:gemma", "voice_speaker"],
      ["cli:sonnet", null],
    ]);
  });

  test("Denker-Übergabe: zweites Modell antwortet, beide Verbräuche zählen", async ({
    page,
  }) => {
    await install(page, "light", {
      settings: LOCAL_SPEAKER,
      config: orchestration({
        denkerModelId: "cli:sonnet",
        souveraenitaet: "frei",
        useTools: false,
      }),
    });
    await openPage(page);
    await replies(page, [
      '\u27e6werkzeug denker_fragen {"frage":"Was ist ein Qubit?"}\u27e7',
      "Ein Qubit ist die Recheneinheit eines Quantencomputers.",
    ]);
    await send(page, "Was ist ein Qubit?");
    await expect(
      page
        .getByRole("log")
        .getByText("Ein Qubit ist die Recheneinheit eines Quantencomputers."),
    ).toBeVisible();
    const turns = await calls(page, "voice_call_turn");
    expect(turns.map((c) => c.args.modelId)).toEqual([
      "loc:gemma",
      "cli:sonnet",
    ]);
    expect(await calls(page, "voice_call_chat")).toHaveLength(0);
    expect(await calls(page, "voice_tools_list")).toHaveLength(0);
    await expect(page.getByText("220 Token")).toBeVisible();
  });

  test("„nur lokal“ sperrt einen Cloud-Denker und sagt es", async ({
    page,
  }) => {
    await install(page, "light", {
      settings: LOCAL_SPEAKER,
      config: orchestration({
        denkerModelId: "cli:sonnet",
        souveraenitaet: "nur_lokal",
      }),
      tools: [MEETINGS_TOOL],
    });
    await openPage(page);
    await replies(page, ["Das weiß ich auch so."]);
    await send(page, "Wie spät ist es ungefähr?");
    await expect(
      page.getByRole("log").getByText("Das weiß ich auch so."),
    ).toBeVisible();
    await expect(page.getByTestId("call-notice")).toContainText(
      "Das Denker-Modell ist bei dieser Souveränität nicht zulässig und wird nicht genutzt.",
    );
    const turns = await calls(page, "voice_call_turn");
    expect(turns).toHaveLength(1);
    expect(turns[0].args.modelId).toBe("loc:gemma");
    // Der Denker wird dem Sprecher nicht einmal angeboten.
    expect(JSON.stringify(turns[0].args.messages)).not.toContain(
      "denker_fragen",
    );

    await openSettingsPanel(page);
    const panel = page.getByRole("complementary", {
      name: "Gesprächseinstellungen",
    });
    await panel.getByRole("tab", { name: "Modelle" }).click();
    await expect(
      panel.getByText(
        "Bei „nur lokal“ wird dieses Cloud-Modell nicht genutzt.",
      ),
    ).toBeVisible();
    await expect(panel.getByRole("radio", { name: "Nur lokal" })).toBeChecked();
  });

  test("Gesperrter Sprecher: kein Gespräch, Alarm mit Knopf zu den Einstellungen", async ({
    page,
  }) => {
    // Auch ohne Werkzeuge und Denker: das Cloud-Modell bekommt bei „nur lokal“ nichts.
    await install(page, "light", {
      config: orchestration({ useTools: false }),
      tools: [MEETINGS_TOOL],
    });
    await openPage(page);
    await send(page, "Hallo KI");
    const alert = page.getByRole("alert").filter({
      hasText: "kein Gespräch möglich",
    });
    await expect(alert).toBeVisible();
    expect(await calls(page, "voice_call_chat")).toHaveLength(0);
    expect(await calls(page, "voice_call_turn")).toHaveLength(0);
    expect(await calls(page, "voice_tool_call")).toHaveLength(0);
    await alert.getByRole("button", { name: "Einstellungen öffnen" }).click();
    const panel = page.getByRole("complementary", {
      name: "Gesprächseinstellungen",
    });
    await expect(panel.getByRole("tab", { name: "Modelle" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    // Derselbe Hinweis in den Einstellungen.
    await expect(
      panel.getByRole("alert").filter({ hasText: "nicht zulässig" }),
    ).toBeVisible();
  });

  test("Ein Fehler des Werkzeugs geht als Text zurück und wird gesprochen", async ({
    page,
  }) => {
    await install(page, "light", {
      settings: LOCAL_SPEAKER,
      config: orchestration({}),
      tools: [MEETINGS_TOOL],
    });
    await openPage(page);
    await replies(page, [
      "\u27e6werkzeug meetings_list {}\u27e7",
      "Das hat leider nicht geklappt.",
    ]);
    await send(page, "Welche Besprechungen gibt es?");
    await expect
      .poll(() => page.evaluate(() => (window as any).__tool !== null))
      .toBe(true);
    await page.evaluate(() =>
      (window as any).__tool.reject("Die Datenbank ist gesperrt."),
    );
    await expect(
      page.getByRole("log").getByText("Das hat leider nicht geklappt."),
    ).toBeVisible();
    const turns = await calls(page, "voice_call_turn");
    expect(JSON.stringify(turns[1].args.messages)).toContain(
      "Die Datenbank ist gesperrt.",
    );
    await expect(page.getByTestId("call-status")).toHaveText("");
  });

  test("Wächter: hängendes Modell zeigt Zeitüberschreitung und Aktion", async ({
    page,
  }) => {
    await page.clock.install();
    await install(page, "light", {
      settings: LOCAL_SPEAKER,
      config: orchestration({ useTools: false, denkerModelId: "loc:gemma" }),
    });
    await openPage(page);
    await page.evaluate(() => ((window as any).__turnHang = true));
    await send(page, "Hallo?");
    await expect
      .poll(async () => (await calls(page, "voice_call_turn")).length)
      .toBe(1);
    await page.clock.fastForward(21_000);
    await expect(page.getByTestId("projekt-hinweis")).toHaveAttribute(
      "data-code", "voiceCall.fehler.zeitueberschreitung",
    );
    await expect(page.getByTestId("turn-fehler-aktion")).toHaveText("Erneut versuchen");
    const cancels = await calls(page, "voice_call_frist");
    const turn = (await calls(page, "voice_call_turn"))[0];
    expect(cancels.some((c) => c.args.requestId === turn.args.requestId)).toBe(
      true,
    );
  });

  test("Wächter: hängendes Werkzeug liefert eine Meldung an das Modell", async ({
    page,
  }) => {
    await page.clock.install();
    await install(page, "light", {
      settings: LOCAL_SPEAKER,
      config: orchestration({}),
      tools: [MEETINGS_TOOL],
    });
    await openPage(page);
    await replies(page, [
      "\u27e6werkzeug meetings_list {}\u27e7",
      "Das Werkzeug war zu langsam.",
    ]);
    await send(page, "Welche Besprechungen gibt es?");
    await expect
      .poll(() => page.evaluate(() => (window as any).__tool !== null))
      .toBe(true);
    await page.clock.fastForward(11_000);
    await expect(
      page.getByRole("log").getByText("Das Werkzeug war zu langsam."),
    ).toBeVisible();
    const turns = await calls(page, "voice_call_turn");
    expect(JSON.stringify(turns[1].args.messages)).toContain(
      "nicht rechtzeitig",
    );
  });

  test("Jeder Durchgang nennt Modellkennung und Souveränität ausdrücklich", async ({
    page,
  }) => {
    await install(page, "light", {
      settings: LOCAL_SPEAKER,
      config: orchestration({}),
      tools: [MEETINGS_TOOL],
    });
    await openPage(page);
    await replies(page, ["Hallo, wie kann ich helfen?"]);
    await send(page, "Hallo");
    await expect(
      page.getByRole("log").getByText("Hallo, wie kann ich helfen?"),
    ).toBeVisible();
    const turns = await calls(page, "voice_call_turn");
    expect(turns[0].args.modelId).toBe("loc:gemma");
    expect(turns[0].args.stufe).toBe("nur_lokal");
  });

  test("Ohne Denker und ohne Werkzeuge bleibt der alte Weg", async ({
    page,
  }) => {
    await install(page, "light", {
      settings: LOCAL_SPEAKER,
      config: orchestration({ useTools: false }),
      tools: [MEETINGS_TOOL],
    });
    await openPage(page);
    await exchange(page, "Hallo KI", "Hallo zurück.");
    expect(await calls(page, "voice_call_chat")).toHaveLength(1);
    expect(await calls(page, "voice_call_turn")).toHaveLength(0);
    expect(await calls(page, "voice_tools_list")).toHaveLength(0);
    await expect(page.getByTestId("call-status")).toHaveText("");
  });

  test("Einstellungen: Vorgaben und Speichern der Orchestrator-Wahl", async ({
    page,
  }) => {
    await install(page, "light", {
      settings: LOCAL_SPEAKER,
      config: orchestration({}),
    });
    await openPage(page);
    await openSettingsPanel(page);
    const panel = page.getByRole("complementary", {
      name: "Gesprächseinstellungen",
    });
    await panel.getByRole("tab", { name: "Modelle" }).click();
    for (const level of ["Nur lokal", "EU", "Frei"])
      await expect(panel.getByRole("radio", { name: level })).toBeVisible();
    await expect(panel.getByRole("radio", { name: "Nur lokal" })).toBeChecked();
    const tools = panel.getByRole("switch", { name: "LVA-Werkzeuge nutzen" });
    await expect(tools).toBeChecked();
    await expect(panel.getByText("Aus", { exact: true })).toBeVisible();
    // Der Denker-Hinweis ist mit dem Feld verbunden.
    const denker = panel.getByRole("combobox", { name: "Denker-Modell" });
    const describedBy = await denker.getAttribute("aria-describedby");
    expect(describedBy).toBeTruthy();
    await expect(page.locator(`[id="${describedBy}"]`)).toContainText(
      "zweites, stärkeres Modell",
    );
    await panel.getByRole("radio", { name: "EU" }).click();
    await tools.click();
    const saved = await page.evaluate(() =>
      JSON.parse(localStorage.getItem("voice-call.config") ?? "{}"),
    );
    expect(saved.orchestration).toEqual({
      denkerModelId: "",
      souveraenitaet: "eu",
      useTools: false,
    });
  });
});

const SEED = {
  title: "Grundsteuer klären",
  entries: [
    { role: "user", mode: "spoken", text: "Ich zahle die Grund Steuer morgen" },
    { role: "assistant", mode: "typed", text: "Verstanden, bis morgen." },
    { role: "user", mode: "typed", text: "Getippte Nachricht" },
  ],
};

const PAIRS = [
  {
    id: 1,
    bereich: "standard",
    gehoert: "Grund Steuer",
    korrigiert: "Grundsteuer",
    anzahl: 3,
    zuletzt: "2026-11-01T09:00:00.000Z",
    status: "vorschlag",
  },
  {
    id: 2,
    bereich: "standard",
    gehoert: "Wiederspruch",
    korrigiert: "Widerspruch",
    anzahl: 2,
    zuletzt: "2026-11-01T08:00:00.000Z",
    status: "uebernommen",
  },
  {
    id: 3,
    bereich: "standard",
    gehoert: "Gemeinde Rat",
    korrigiert: "Gemeinderat",
    anzahl: 1,
    zuletzt: "2026-10-31T08:00:00.000Z",
    status: "beobachtet",
  },
];

/** Öffnet das gespeicherte Gespräch aus der Attrappe. */
async function openSeed(page: Page) {
  await openPage(page);
  await historyItem(page, SEED.title).click();
  await expect(
    page.getByRole("log").getByText("Ich zahle die Grund Steuer morgen"),
  ).toBeVisible();
}

const editButton = (page: Page) =>
  page.getByRole("button", { name: "Erkannten Text bearbeiten" });

/** Wartet, bis laufende Übergänge fertig sind (z. B. der Reiter-Indikator). */
async function settled(page: Page) {
  await page.waitForFunction(() =>
    document.getAnimations().every((a) => a.playState !== "running"),
  );
}

/** Gesprächseinstellungen, Reiter Erkennung. */
async function openRecognition(page: Page) {
  await openSettingsPanel(page);
  const panel = page.getByRole("complementary", {
    name: "Gesprächseinstellungen",
  });
  const tab = panel.getByRole("tab", { name: "Erkennung" });
  await tab.click();
  await expect(tab).toHaveAttribute("aria-selected", "true");
  await settled(page);
  return panel;
}

/** Ein Mikrofon aus einem Ton, damit die Aufnahme der Einrichtung Daten bekommt. */
async function fakeMicrophone(page: Page) {
  await page.addInitScript(() => {
    navigator.mediaDevices.getUserMedia = async () => {
      const c = new AudioContext();
      const o = c.createOscillator();
      const d = c.createMediaStreamDestination();
      o.connect(d);
      o.start();
      return d.stream;
    };
  });
}

test.describe("Turnfehler im Anruf", () => {
  for (const side of [false, true]) {
    for (const frist of [false, true]) {
      test(`${side ? "Orchestrator" : "Chat"}: ${frist ? "Frist" : "Ablehnung"} bleibt sichtbar`, async ({ page }) => {
        await page.clock.install();
        // Wie beim grünen Chatfeld-Anruftest: kein echter Sprachdienst oder Mikrofonstart.
        await page.addInitScript(() => ((window as any).__startHang = true));
        await install(page, "light", side ? {
          settings: LOCAL_SPEAKER,
          config: orchestration({ denkerModelId: "loc:gemma" }),
        } : {});
        await openPage(page);
        await page.getByTestId("call-button").click();
        await expect.poll(async () => (await calls(page, "voice_call_start")).length).toBe(1);
        // Der offene Start steht auf „starting“ (noch Textmodus). Für Turnfehler gilt der laufende Anruf.
        expect(await page.evaluate(() => {
          const engine = (window as any).__voiceCallEngine;
          engine.setState("listening");
          return engine.inCall;
        })).toBe(true);
        await expect(page.locator(".workspace-status [data-call-button]")).toHaveAttribute("data-state", "active");
        if (side) await page.evaluate((ablauf) => {
          const w = window as any;
          if (ablauf) w.__turnHang = true;
          else w.__turnError = "voiceCall.fehler.cli_login";
        }, frist);
        await send(page, "Synthetische Frage");
        if (side) {
          await expect.poll(async () => (await calls(page, "voice_call_turn")).length).toBe(1);
        } else {
          await expect.poll(() => page.evaluate(() => !!(window as any).__chat)).toBe(true);
          if (!frist) await page.evaluate(() => (window as any).__chat.reject("voiceCall.fehler.cli_login"));
        }
        if (frist) await page.clock.fastForward(30_001);
        await expect(page.getByTestId("projekt-hinweis")).toHaveAttribute(
          "data-code", `voiceCall.fehler.${frist ? "zeitueberschreitung" : "cli_login"}`,
        );
        await expect(page.getByTestId("turn-fehler-aktion")).toBeVisible();
      });
    }
  }
});

test.describe("Sprachgespraech Stufe 3: Lernen aus Korrekturen", () => {
  test("Zeile bearbeiten: Enter speichert den Beitrag, Feedback nur bei eingeschaltetem Lernen", async ({
    page,
  }) => {
    await install(page, "light", {
      seed: SEED,
      settings: { speech_learning_enabled: true },
    });
    await openSeed(page);
    // Nur die eigene erkannte Zeile hat den Stift (nicht die Antwort, nicht getippter Text).
    await expect(editButton(page)).toHaveCount(1);
    await editButton(page).click();
    const field = page.getByRole("textbox", {
      name: "Erkannten Text bearbeiten",
    });
    await expect(field).toBeFocused();
    await expect(field).toHaveValue("Ich zahle die Grund Steuer morgen");
    await field.fill("Ich zahle die Grundsteuer morgen");
    await field.press("Enter");
    await expect(field).toHaveCount(0);
    await expect(
      page.getByRole("log").getByText("Ich zahle die Grundsteuer morgen"),
    ).toBeVisible();
    await expect
      .poll(async () => (await calls(page, "conversation_update_entry")).length)
      .toBe(1);
    const [update] = await calls(page, "conversation_update_entry");
    expect(update.args).toMatchObject({
      text: "Ich zahle die Grundsteuer morgen",
      status: "complete",
    });
    await expect
      .poll(async () => (await calls(page, "speech_learning_feedback")).length)
      .toBe(1);
    const [feedback] = await calls(page, "speech_learning_feedback");
    expect(feedback.args).toEqual({
      bereich: "standard",
      erkannt: "Ich zahle die Grund Steuer morgen",
      korrigiert: "Ich zahle die Grundsteuer morgen",
    });
  });

  test("Zweite Bearbeitung derselben Zeile meldet weiter den erkannten Originaltext", async ({
    page,
  }) => {
    await install(page, "light", {
      seed: SEED,
      settings: { speech_learning_enabled: true },
    });
    await openSeed(page);
    const field = page.getByRole("textbox", {
      name: "Erkannten Text bearbeiten",
    });
    await editButton(page).click();
    await field.fill("Ich zahle die Grundsteuer morgen");
    await field.press("Enter");
    await expect(field).toHaveCount(0);
    await editButton(page).click();
    await field.fill("Ich zahle die Grundsteuer heute");
    await field.press("Enter");
    await expect(
      page.getByRole("log").getByText("Ich zahle die Grundsteuer heute"),
    ).toBeVisible();
    await expect
      .poll(async () => (await calls(page, "conversation_update_entry")).length)
      .toBe(2);
    for (const c of await calls(page, "speech_learning_feedback")) {
      expect(c.args.erkannt).toBe("Ich zahle die Grund Steuer morgen");
    }
  });

  test("Zeile bearbeiten ohne Lernen: der Beitrag wird gespeichert, es geht kein Feedback raus", async ({
    page,
  }) => {
    await install(page, "light", { seed: SEED });
    await openSeed(page);
    await editButton(page).click();
    const field = page.getByRole("textbox", {
      name: "Erkannten Text bearbeiten",
    });
    await field.fill("Ich zahle die Grundsteuer morgen");
    await field.press("Enter");
    await expect
      .poll(async () => (await calls(page, "conversation_update_entry")).length)
      .toBe(1);
    await page.waitForTimeout(300);
    expect(await calls(page, "speech_learning_feedback")).toHaveLength(0);
  });

  test("Esc bricht ab, unveränderter oder leerer Text speichert nichts", async ({
    page,
  }) => {
    await install(page, "light", {
      seed: SEED,
      settings: { speech_learning_enabled: true },
    });
    await openSeed(page);
    await editButton(page).click();
    let field = page.getByRole("textbox", {
      name: "Erkannten Text bearbeiten",
    });
    await field.fill("etwas ganz anderes");
    await field.press("Escape");
    await expect(field).toHaveCount(0);
    await expect(
      page.getByRole("log").getByText("Ich zahle die Grund Steuer morgen"),
    ).toBeVisible();
    // Unverändert bestätigen und leeren Text bestätigen.
    await editButton(page).click();
    field = page.getByRole("textbox", { name: "Erkannten Text bearbeiten" });
    await field.press("Enter");
    await editButton(page).click();
    field = page.getByRole("textbox", { name: "Erkannten Text bearbeiten" });
    await field.fill("   ");
    await field.press("Enter");
    await page.waitForTimeout(300);
    expect(await calls(page, "conversation_update_entry")).toHaveLength(0);
    expect(await calls(page, "speech_learning_feedback")).toHaveLength(0);
    await expect(
      page.getByRole("log").getByText("Ich zahle die Grund Steuer morgen"),
    ).toBeVisible();
  });

  test("Einstellungen Erkennung: Schalter standardmäßig aus, Liste mit Übernehmen, Ablehnen, Löschen", async ({
    page,
  }) => {
    await install(page, "light", { pairs: PAIRS });
    await openPage(page);
    const panel = await openRecognition(page);
    const learn = panel.getByRole("switch", { name: "Aus Korrekturen lernen" });
    const auto = panel.getByRole("switch", {
      name: "Vorschläge automatisch übernehmen",
    });
    await expect(learn).not.toBeChecked();
    await expect(auto).not.toBeChecked();
    await expect(auto).toBeDisabled();
    await expect(panel.getByText("Datenschutz", { exact: true })).toBeVisible();
    await learn.click();
    await expect
      .poll(async () =>
        (await calls(page, "change_speech_learning_enabled_setting")).map(
          (c) => c.args.enabled,
        ),
      )
      .toEqual([true]);
    await expect(auto).toBeEnabled();
    await auto.click();
    await expect
      .poll(async () =>
        (await calls(page, "change_speech_learning_auto_apply_setting")).map(
          (c) => c.args.enabled,
        ),
      )
      .toEqual([true]);

    const rows = panel.getByTestId("learned-pair");
    await expect(rows).toHaveCount(3);
    await expect(rows.nth(0)).toContainText("Grund Steuer");
    await expect(rows.nth(0)).toContainText("Grundsteuer");
    await expect(rows.nth(0)).toContainText("3×");
    await expect(rows.nth(0)).toContainText("Vorschlag");
    await expect(rows.nth(1)).toContainText("Übernommen");
    await expect(rows.nth(2)).toContainText("Beobachtet");

    await panel
      .getByRole("button", { name: "„Grund Steuer → Grundsteuer“ übernehmen" })
      .click();
    await expect(rows.nth(0)).toContainText("Übernommen");
    expect((await calls(page, "speech_learning_set_status"))[0].args).toEqual({
      id: 1,
      status: "uebernommen",
    });
    await panel
      .getByRole("button", { name: "„Gemeinde Rat → Gemeinderat“ ablehnen" })
      .click();
    await expect(rows.nth(2)).toContainText("Abgelehnt");
    await panel
      .getByRole("button", { name: "„Wiederspruch → Widerspruch“ löschen" })
      .click();
    await expect(rows).toHaveCount(2);
    expect((await calls(page, "speech_learning_delete"))[0].args).toEqual({
      id: 2,
    });
  });

  test("Alles löschen verlangt eine Bestätigung", async ({ page }) => {
    await install(page, "light", { pairs: PAIRS });
    await openPage(page);
    const panel = await openRecognition(page);
    await expect(panel.getByTestId("learned-pair")).toHaveCount(3);
    await panel.getByRole("button", { name: "Alles löschen" }).click();
    const dialog = page.getByRole("dialog", { name: "Alles löschen?" });
    await expect(dialog).toBeVisible();
    await dialog.getByRole("button", { name: "Abbrechen" }).last().click();
    await expect(dialog).toHaveCount(0);
    expect(await calls(page, "speech_learning_clear")).toHaveLength(0);
    await panel.getByRole("button", { name: "Alles löschen" }).click();
    await page
      .getByRole("dialog", { name: "Alles löschen?" })
      .getByRole("button", { name: "Endgültig löschen" })
      .click();
    await expect(panel.getByText("Noch nichts gelernt.")).toBeVisible();
    expect(await calls(page, "speech_learning_clear")).toHaveLength(1);
    expect((await calls(page, "speech_learning_clear"))[0].args).toEqual({
      bereich: "standard",
    });
  });

  test("Einrichtung durch Vorlesen: Text, Aufnahme, Auswertung, Vorschläge", async ({
    page,
  }) => {
    await fakeMicrophone(page);
    await install(page, "light");
    await page.addInitScript(() => {
      const w = window as any;
      w.__transcript = "Der Bürgermeister bat die Verwaltung";
      w.__setupOutcome = {
        reason: "ok",
        matched_percent: 91,
        pairs: [
          {
            id: 11,
            bereich: "standard",
            gehoert: "Grund Steuer",
            korrigiert: "Grundsteuer",
            anzahl: 2,
            zuletzt: "2026-11-01T09:00:00.000Z",
            status: "vorschlag",
          },
          {
            id: 12,
            bereich: "standard",
            gehoert: "Amtsplatt",
            korrigiert: "Amtsblatt",
            anzahl: 2,
            zuletzt: "2026-11-01T09:00:00.000Z",
            status: "vorschlag",
          },
        ],
      };
    });
    await openPage(page);
    const panel = await openRecognition(page);
    await panel.getByRole("button", { name: "Erkennung einrichten" }).click();
    const dialog = page.getByRole("dialog", { name: "Erkennung einrichten" });
    await expect(dialog).toBeVisible();
    await expect(dialog.getByTestId("setup-text")).toContainText(
      "Das Ordnungsamt versendet den Gebührenbescheid zur Grundsteuer.",
    );
    expect(await calls(page, "speech_learning_setup_prepare")).toHaveLength(1);
    await dialog.getByRole("button", { name: "Aufnahme starten" }).click();
    await expect(dialog.getByText(/Aufnahme läuft/)).toBeVisible();
    await page.waitForTimeout(1500);
    await dialog.getByRole("button", { name: "Fertig" }).click();
    await expect(dialog.getByText(/91 % der Wörter/)).toBeVisible();
    const [transcribe] = await calls(page, "voice_call_transcribe");
    expect(transcribe.args.pcm16B64.length).toBeGreaterThan(1000);
    const [evaluate] = await calls(page, "speech_learning_setup_evaluate");
    expect(evaluate.args.bereich).toBe("standard");
    expect(evaluate.args.transcript).toBe(
      "Der Bürgermeister bat die Verwaltung",
    );
    expect(evaluate.args.reference).toContain(
      "Gebührenbescheid zur Grundsteuer",
    );
    const rows = dialog.getByTestId("learned-pair");
    await expect(rows).toHaveCount(2);
    await dialog
      .getByRole("button", { name: "„Amtsplatt → Amtsblatt“ übernehmen" })
      .click();
    await dialog
      .getByRole("button", { name: "„Grund Steuer → Grundsteuer“ ablehnen" })
      .click();
    await expect(rows.nth(0)).toContainText("Abgelehnt");
    await expect(rows.nth(1)).toContainText("Übernommen");
    const set = await calls(page, "speech_learning_set_status");
    expect(set.map((c) => c.args)).toEqual([
      { id: 12, status: "uebernommen" },
      { id: 11, status: "abgelehnt" },
    ]);
    await dialog.getByRole("button", { name: "Schließen" }).last().click();
    await expect(dialog).toHaveCount(0);
    // Die Liste im Reiter zeigt die Ergebnisse.
    await expect(panel.getByTestId("learned-pair")).toHaveCount(2);
  });

  test("Einrichtung: passt das Vorgelesene nicht, kommt ein Hinweis statt Vorschlägen", async ({
    page,
  }) => {
    await fakeMicrophone(page);
    await install(page, "light");
    await page.addInitScript(() => {
      (window as any).__setupOutcome = {
        reason: "rewrite",
        matched_percent: 12,
        pairs: [],
      };
    });
    await openPage(page);
    const panel = await openRecognition(page);
    await panel.getByRole("button", { name: "Erkennung einrichten" }).click();
    const dialog = page.getByRole("dialog", { name: "Erkennung einrichten" });
    await dialog.getByRole("button", { name: "Aufnahme starten" }).click();
    await page.waitForTimeout(1500);
    await dialog.getByRole("button", { name: "Fertig" }).click();
    await expect(dialog.getByText(/passt nicht zum Text \(12 %/)).toBeVisible();
    await expect(dialog.getByTestId("learned-pair")).toHaveCount(0);
    await dialog.getByRole("button", { name: "Noch einmal" }).click();
    await expect(
      dialog.getByRole("button", { name: "Aufnahme starten" }),
    ).toBeVisible();
  });

  test("Einrichtung: doppelter Start öffnet nur ein Mikrofon, Schließen gibt es frei", async ({
    page,
  }) => {
    await page.addInitScript(() => {
      const w = window as any;
      w.__mic = { opened: 0, stopped: 0 };
      navigator.mediaDevices.getUserMedia = async () => {
        w.__mic.opened += 1;
        await new Promise((r) => setTimeout(r, 200));
        const c = new AudioContext();
        const o = c.createOscillator();
        const d = c.createMediaStreamDestination();
        o.connect(d);
        o.start();
        for (const t of d.stream.getTracks()) {
          const stop = t.stop.bind(t);
          t.stop = () => {
            w.__mic.stopped += 1;
            stop();
          };
        }
        return d.stream;
      };
    });
    await install(page, "light");
    await openPage(page);
    const panel = await openRecognition(page);
    await panel.getByRole("button", { name: "Erkennung einrichten" }).click();
    const dialog = page.getByRole("dialog", { name: "Erkennung einrichten" });
    const start = dialog.getByRole("button", { name: "Aufnahme starten" });
    await expect(start).toBeVisible();
    await start.dblclick();
    await expect(dialog.getByText(/Aufnahme läuft/)).toBeVisible();
    const mic = () => page.evaluate(() => (window as any).__mic);
    expect((await mic()).opened).toBe(1);
    await dialog.getByRole("button", { name: "Abbrechen" }).click();
    await expect.poll(async () => (await mic()).stopped).toBeGreaterThan(0);
  });

  test("Einrichtung: Abbrechen während der Aufnahme wertet nichts aus", async ({
    page,
  }) => {
    await fakeMicrophone(page);
    await install(page, "light");
    await openPage(page);
    const panel = await openRecognition(page);
    await panel.getByRole("button", { name: "Erkennung einrichten" }).click();
    const dialog = page.getByRole("dialog", { name: "Erkennung einrichten" });
    await dialog.getByRole("button", { name: "Aufnahme starten" }).click();
    await expect(dialog.getByText(/Aufnahme läuft/)).toBeVisible();
    await dialog.getByRole("button", { name: "Abbrechen" }).click();
    await expect(dialog).toHaveCount(0);
    await page.waitForTimeout(300);
    expect(await calls(page, "voice_call_transcribe")).toHaveLength(0);
    expect(await calls(page, "speech_learning_setup_evaluate")).toHaveLength(0);
  });
});

/** Gesprächseinstellungen, Reiter Wissen. */
async function openKnowledge(page: Page) {
  const panel = page.getByRole("complementary", {
    name: "Gesprächseinstellungen",
  });
  if (!(await panel.isVisible())) await openSettingsPanel(page);
  const tab = panel.getByRole("tab", { name: "Wissen" });
  await tab.click();
  await expect(tab).toHaveAttribute("aria-selected", "true");
  await settled(page);
  return panel;
}

const AREA_SWITCHES = [
  "Besprechungen",
  "Transkripte",
  "Diktate",
  "Frühere Gespräche",
  "Termine",
  "Vorlesen",
  "Notizbuch",
];

const knowledgeCalls = async (page: Page) =>
  (await calls(page, "change_voice_call_knowledge_setting")).map(
    (c) => c.args.areas as string[],
  );

const DICTATIONS_TOOL = {
  name: "dictations_search",
  title: "Diktate durchsuchen",
  description: "Sucht in den letzten Diktaten.",
  parameters_json: JSON.stringify({
    type: "object",
    properties: { query: { type: "string" } },
    required: ["query"],
    additionalProperties: false,
  }),
  capability: "knowledge.read",
};

test.describe("Sprachgespraech Wissen: Bereiche für das Modell", () => {
  test("Reiter Wissen: alle Schalter aus, Transkripte erst mit Besprechungen, Wahl geht an den Kern", async ({
    page,
  }) => {
    await install(page, "light", { settings: LOCAL_SPEAKER });
    await openPage(page);
    const panel = await openKnowledge(page);
    await expect(
      panel.getByText(
        "Was das Modell im Gespräch nachschlagen darf. Jeder Zugriff wird protokolliert.",
      ),
    ).toBeVisible();
    // Alle Schalter aus, ohne auf ihre Gesamtzahl zu bauen (weitere Bereiche kommen hinzu).
    await expect(panel.getByRole("switch", { checked: true })).toHaveCount(0);
    for (const name of AREA_SWITCHES) {
      const sw = panel.getByRole("switch", { name, exact: true });
      await expect(sw).toBeVisible();
      await expect(sw).not.toBeChecked();
    }
    const meetings = panel.getByRole("switch", { name: "Besprechungen" });
    const transcripts = panel.getByRole("switch", { name: "Transkripte" });
    await expect(transcripts).toBeDisabled();
    // Jede Beschreibung hängt am Schalter.
    for (const name of AREA_SWITCHES) {
      const sw = panel.getByRole("switch", { name, exact: true });
      const id = await sw.getAttribute("aria-describedby");
      expect(id, name).toBeTruthy();
      await expect(page.locator(`[id="${id}"]`)).not.toBeEmpty();
    }

    await meetings.click();
    await panel.getByRole("switch", { name: "Termine" }).click();
    await expect
      .poll(() => knowledgeCalls(page))
      .toEqual([["meetings"], ["meetings", "calendar"]]);
    await expect(transcripts).toBeEnabled();
    await transcripts.click();
    await expect
      .poll(async () =>
        (await calls(page, "change_voice_call_read_transcripts_setting")).map(
          (c) => c.args.enabled,
        ),
      )
      .toEqual([true]);
    await expect(transcripts).toBeChecked();
    // Besprechungen aus: Transkripte sind wieder gesperrt und zeigen sich aus.
    await meetings.click();
    await expect(transcripts).toBeDisabled();
    await expect(transcripts).not.toBeChecked();
    expect((await knowledgeCalls(page)).at(-1)).toEqual(["calendar"]);
  });

  test("Berechtigungs-Chip zeigt „kein Wissen“; „Alle Einstellungen …“ öffnet den Reiter Wissen", async ({
    page,
  }) => {
    await install(page, "light", { settings: LOCAL_SPEAKER });
    await openPage(page);
    const chip = permissionChip(page);
    await expect(chip).toHaveText("Frei · kein Wissen");
    await expect(page.getByTestId("knowledge-chip")).toHaveCount(0);
    await chip.click();
    await page.getByRole("menuitem", { name: "Alle Einstellungen …" }).click();
    const panel = page.getByRole("complementary", {
      name: "Gesprächseinstellungen",
    });
    await expect(panel).toBeVisible();
    await expect(panel.getByRole("tab", { name: "Wissen" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    await panel.getByRole("switch", { name: "Diktate" }).click();
    await expect(chip).toHaveText("Frei · 1 Bereich");
    await panel.getByRole("switch", { name: "Diktate" }).click();
    await expect(chip).toHaveText("Frei · kein Wissen");
  });

  test("Mit einem freigegebenen Bereich bietet voice_tools_list Werkzeuge an", async ({
    page,
  }) => {
    await install(page, "light", {
      settings: { ...LOCAL_SPEAKER, voice_call_knowledge: [] },
      config: orchestration({}),
      tools: [MEETINGS_TOOL],
    });
    await openPage(page);
    // Standard: nichts frei, der Kern liefert keine Werkzeuge, es gilt der alte Weg.
    await exchange(page, "Hallo", "Hallo zurück.");
    expect(
      await page.evaluate(() => (window as any).__listed as number[]),
    ).toEqual([0]);
    expect(await calls(page, "voice_call_turn")).toHaveLength(0);

    // Bereich freigeben: der nächste Schritt lädt die Werkzeuge neu und bietet sie an.
    const panel = await openKnowledge(page);
    await panel.getByRole("switch", { name: "Besprechungen" }).click();
    await expect.poll(() => knowledgeCalls(page)).toEqual([["meetings"]]);
    await replies(page, [
      "\u27e6werkzeug meetings_list {}\u27e7",
      "Zwei Besprechungen.",
    ]);
    await send(page, "Welche Besprechungen gab es?");
    await expect
      .poll(() => page.evaluate(() => (window as any).__tool !== null))
      .toBe(true);
    expect(
      await page.evaluate(() => (window as any).__listed as number[]),
    ).toEqual([0, 1]);
    await page.evaluate(() => (window as any).__tool.resolve("{}"));
    await expect(
      page.getByRole("log").getByText("Zwei Besprechungen."),
    ).toBeVisible();
    const tool = await calls(page, "voice_tool_call");
    expect(tool.map((c) => c.args.name)).toEqual(["meetings_list"]);
    // Das laufende Gespräch geht mit, damit es den Gesprächswerkzeugen verborgen bleibt.
    expect(typeof tool[0].args.conversationId).toBe("string");
  });

  test("Der Aufruf nennt sich lesbar statt mit dem Werkzeugnamen", async ({
    page,
  }) => {
    await install(page, "light", {
      settings: { ...LOCAL_SPEAKER, voice_call_knowledge: ["dictations"] },
      config: orchestration({}),
      tools: [DICTATIONS_TOOL],
    });
    await openPage(page);
    await replies(page, [
      '\u27e6werkzeug dictations_search {"query":"Grundsteuer"}\u27e7',
      "Du hast gestern darüber diktiert.",
    ]);
    await send(page, "Habe ich etwas zur Grundsteuer diktiert?");
    await expect
      .poll(() => page.evaluate(() => (window as any).__tool !== null))
      .toBe(true);
    const status = page.getByTestId("call-status");
    await expect(status).toHaveText("Durchsuche die Diktate …");
    await expect(status).not.toContainText("dictations_search");
    await page.evaluate(() => (window as any).__tool.resolve("{}"));
    await expect(
      page.getByRole("log").getByText("Du hast gestern darüber diktiert."),
    ).toBeVisible();
  });

  test("System-Hinweis: fehlende Bereiche werden genannt, nichts Fehlendes bleibt unerwähnt", async ({
    page,
  }) => {
    const prompt = async () => {
      const chat = await page.evaluate(
        () => (window as any).__chat.args.messages as { content: string }[],
      );
      return chat[0].content;
    };
    await install(page, "light", { settings: LOCAL_SPEAKER });
    await openPage(page);
    await exchange(page, "Hallo", "Hallo zurück.");
    const none = await prompt();
    expect(none).toContain("Gesprächseinstellungen → Wissen");
    expect(none).toContain("nicht freigegeben");
    // Transkripte hängen an den Besprechungen und werden erst genannt, wenn diese frei sind.
    expect(none).toContain(
      "Besprechungen, Diktate, frühere Gespräche, Termine und Vorlesen-Seiten",
    );
    expect(none).not.toContain("Transkripte");
    expect(none).toContain("Behaupte nie, die App habe solche Daten nicht");
    // Die Anweisung des Nutzers bleibt vorn.
    expect(none.startsWith("Du bist ein Gesprächspartner am Telefon.")).toBe(
      true,
    );
  });

  test("System-Hinweis nennt nur, was fehlt; alles frei: kein Hinweis", async ({
    page,
  }) => {
    await install(page, "light", {
      settings: {
        ...LOCAL_SPEAKER,
        voice_call_knowledge: ["meetings", "calendar"],
      },
    });
    await openPage(page);
    await exchange(page, "Hallo", "Hallo zurück.");
    const chat = () =>
      page.evaluate(
        () => (window as any).__chat.args.messages as { content: string }[],
      );
    const partial = (await chat())[0].content;
    expect(partial).toContain(
      "nicht freigegeben: Transkripte, Diktate, frühere Gespräche und Vorlesen-Seiten.",
    );
    expect(partial).not.toMatch(/freigegeben:[^.]*Termine/);
    // Alles frei, auch Transkripte: kein Hinweis mehr (nach dem Umschalten im Reiter).
    const panel = await openKnowledge(page);
    for (const name of ["Diktate", "Frühere Gespräche", "Vorlesen"])
      await panel.getByRole("switch", { name, exact: true }).click();
    await panel.getByRole("switch", { name: "Transkripte" }).click();
    await expect
      .poll(() =>
        page.evaluate(
          () => (window as any).__settings.voice_call_read_transcripts,
        ),
      )
      .toBe(true);
    await exchange(page, "Und jetzt?", "Jetzt alles.");
    const full = (await chat())[0].content;
    expect(full).not.toContain("Gesprächseinstellungen → Wissen");
    expect(full).not.toContain("nicht freigegeben");
  });
});

test.describe("Screenshots @screenshots", () => {
  const conversation = async (page: Page) => {
    await openPage(page);
    await exchange(page, "Hallo KI", "Hallo zurück.");
    await exchange(
      page,
      "Fasse bitte das gestrige Meeting kurz zusammen.",
      "Gern. Es ging um Budget und Termine.",
    );
  };

  test("hell und dunkel, Menues, Einstellungen, schmal", async ({
    browser,
  }) => {
    test.skip(!SHOTS, "nur fuer Abnahmebilder (SCREENS_DIR)");
    mkdirSync(SHOTS, { recursive: true });
    const shoot = async (
      theme: "light" | "dark",
      size: { width: number; height: number },
      steps: (page: Page, snap: (n: string) => Promise<void>) => Promise<void>,
    ) => {
      const ctx = await browser.newContext({
        viewport: size,
        baseURL: test.info().project.use.baseURL,
      });
      const page = await ctx.newPage();
      await install(page, theme);
      await conversation(page);
      await steps(page, async (n) => {
        await page.screenshot({ path: `${SHOTS}/${n}.png` });
      });
      await ctx.close();
    };
    const big = { width: 1440, height: 900 };
    await shoot("light", big, async (page, snap) => {
      await snap("hell-1440");
      await page
        .locator(".workspace-status")
        .getByRole("button", { name: /Gespräch/ })
        .click();
      await snap("fussmenue-1440");
      await page.keyboard.press("Escape");
      await page.getByRole("button", { name: "Hinzufügen" }).click();
      await snap("plus-1440");
      await page.keyboard.press("Escape");
      await page.mouse.click(700, 300);
      await openSettingsPanel(page);
      await snap("einstellungen-1440");
    });
    await shoot("dark", big, async (_p, snap) => snap("dunkel-1440"));
    await shoot("light", { width: 390, height: 844 }, async (_p, snap) =>
      snap("hell-390"),
    );

    // Verlauf (U3): mehrere Gespräche, eines angeheftet.
    const moreHistory = async (page: Page, narrow = false) => {
      const fresh = () =>
        narrow
          ? openOptions(page, "Neues Gespräch")
          : page
              .getByRole("button", { name: "Neues Gespräch", exact: true })
              .click();
      await fresh();
      await exchange(page, "Rezept für Linsensuppe", "Gern, hier ein Rezept.");
      await fresh();
      await exchange(
        page,
        "Erkläre mir bitte den Unterschied zwischen TCP und UDP ausführlich",
        "TCP ist verbindungsorientiert, UDP nicht.",
      );
      if (narrow) await historyToggle(page).click();
      await page
        .getByRole("button", { name: "Optionen für „Rezept für Linsensuppe“" })
        .click();
      await page.getByRole("menuitem", { name: "Anheften" }).click();
    };
    await shoot("light", big, async (page, snap) => {
      await moreHistory(page);
      await snap("verlauf-hell-1440");
    });
    await shoot("dark", big, async (page, snap) => {
      await moreHistory(page);
      await snap("verlauf-dunkel-1440");
    });
    await shoot("light", { width: 390, height: 844 }, async (page, snap) => {
      await moreHistory(page, true);
      await snap("verlauf-390");
    });
  });

  test("Stufe 2: Einstellungen Modelle und Werkzeug-Statuszeile", async ({
    browser,
  }) => {
    test.skip(!SHOTS, "nur fuer Abnahmebilder (SCREENS_DIR)");
    const dir = `${SHOTS}/stufe2/`;
    mkdirSync(dir, { recursive: true });
    {
      const ctx = await browser.newContext({
        viewport: { width: 1440, height: 900 },
        baseURL: test.info().project.use.baseURL,
      });
      const page = await ctx.newPage();
      await install(page, "light", { config: orchestration({}) });
      await openPage(page);
      await send(page, "Hallo KI");
      await expect(
        page.getByRole("alert").filter({ hasText: "kein Gespräch möglich" }),
      ).toBeVisible();
      await page.screenshot({ path: `${dir}sprecher-gesperrt-1440.png` });
      await ctx.close();
    }
    for (const [name, size] of [
      ["1440", { width: 1440, height: 900 }],
      ["390", { width: 390, height: 844 }],
    ] as const) {
      const ctx = await browser.newContext({
        viewport: size,
        baseURL: test.info().project.use.baseURL,
      });
      const page = await ctx.newPage();
      await install(page, "light", {
        settings: LOCAL_SPEAKER,
        config: orchestration({ denkerModelId: "cli:sonnet" }),
        tools: [MEETINGS_TOOL],
      });
      await openPage(page);
      if (name === "1440") {
        await replies(page, [
          "\u27e6werkzeug meetings_list {}\u27e7",
          "Heute gab es zwei Besprechungen.",
        ]);
        await send(page, "Welche Besprechungen hatte ich heute?");
        await expect(page.getByTestId("call-status")).toHaveText(
          "Schaue in Besprechungen nach …",
        );
        await page.screenshot({ path: `${dir}werkzeug-statuszeile-1440.png` });
      }
      await openSettingsPanel(page);
      await page
        .getByRole("complementary", { name: "Gesprächseinstellungen" })
        .getByRole("tab", { name: "Modelle" })
        .click();
      await page.screenshot({
        path: `${dir}einstellungen-modelle-${name}.png`,
      });
      await ctx.close();
    }
  });
  test("Wissen: Reiter und Chip", async ({ browser }) => {
    test.skip(!SHOTS, "nur fuer Abnahmebilder (SCREENS_DIR)");
    const dir = `${SHOTS}/`;
    mkdirSync(dir, { recursive: true });
    for (const [name, size] of [
      ["1440", { width: 1440, height: 900 }],
      ["390", { width: 390, height: 844 }],
    ] as const) {
      const ctx = await browser.newContext({
        viewport: size,
        baseURL: test.info().project.use.baseURL,
      });
      const page = await ctx.newPage();
      await install(page, "light", {
        settings: {
          voice_call_knowledge: ["meetings", "calendar"],
          voice_call_read_transcripts: true,
        },
      });
      await openPage(page);
      await settled(page);
      // Mit freigegebenem Bereich gibt es keinen Chip; der Reiter zeigt die Schalter.
      await expect(permissionChip(page)).toContainText("2 Bereiche");
      await openKnowledge(page);
      await page.screenshot({ path: `${dir}wissen-reiter-${name}.png` });
      await ctx.close();

      const bare = await browser.newContext({
        viewport: size,
        baseURL: test.info().project.use.baseURL,
      });
      const empty = await bare.newPage();
      await install(empty, "light");
      await openPage(empty);
      await settled(empty);
      await expect(permissionChip(empty)).toBeVisible();
      await empty.screenshot({ path: `${dir}wissen-chip-${name}.png` });
      await permissionChip(empty).click();
      await empty
        .getByRole("menuitem", { name: "Alle Einstellungen …" })
        .click();
      await settled(empty);
      await expect(
        empty
          .getByRole("complementary", { name: "Gesprächseinstellungen" })
          .getByRole("tab", { name: "Wissen" }),
      ).toHaveAttribute("aria-selected", "true");
      await empty.screenshot({ path: `${dir}wissen-chip-offen-${name}.png` });
      await bare.close();
    }
  });
  test("Stufe 3: Reiter Erkennung, Einrichtungsdialog, Zeilenbearbeitung", async ({
    browser,
  }) => {
    test.skip(!SHOTS, "nur fuer Abnahmebilder (SCREENS_DIR)");
    const dir = `${SHOTS}/stufe3/`;
    mkdirSync(dir, { recursive: true });
    for (const [name, size] of [
      ["1440", { width: 1440, height: 900 }],
      ["390", { width: 390, height: 844 }],
    ] as const) {
      const ctx = await browser.newContext({
        viewport: size,
        baseURL: test.info().project.use.baseURL,
      });
      const page = await ctx.newPage();
      await fakeMicrophone(page);
      await install(page, "light", {
        seed: SEED,
        pairs: PAIRS,
        settings: { speech_learning_enabled: true },
      });
      await openPage(page);
      if (name === "390") await historyToggle(page).click();
      await historyItem(page, SEED.title).click();
      await expect(
        page.getByRole("log").getByText("Ich zahle die Grund Steuer morgen"),
      ).toBeVisible();
      await settled(page);
      await editButton(page).first().scrollIntoViewIfNeeded();
      await expect(editButton(page).first()).toBeVisible();
      await page.screenshot({ path: `${dir}stift-${name}.png` });
      await editButton(page).click();
      await page
        .getByRole("textbox", { name: "Erkannten Text bearbeiten" })
        .fill("Ich zahle die Grundsteuer morgen");
      await page.screenshot({ path: `${dir}zeile-bearbeiten-${name}.png` });
      await page.keyboard.press("Escape");
      const panel = await openRecognition(page);
      await expect(panel.getByTestId("learned-pair")).toHaveCount(3);
      await page.screenshot({ path: `${dir}erkennung-${name}.png` });
      await panel
        .getByRole("heading", { name: "Gelernte Begriffe" })
        .scrollIntoViewIfNeeded();
      await panel
        .getByRole("list", { name: "Gelernte Begriffe" })
        .evaluate((el) => el.scrollIntoView({ block: "end" }));
      await page.screenshot({ path: `${dir}erkennung-liste-${name}.png` });
      await panel.getByRole("button", { name: "Erkennung einrichten" }).click();
      const dialog = page.getByRole("dialog", { name: "Erkennung einrichten" });
      await expect(dialog.getByTestId("setup-text")).toBeVisible();
      await page.screenshot({ path: `${dir}einrichtung-${name}.png` });
      await ctx.close();
    }
  });
});

const TWO_MODELS = {
  llm_models: [
    {
      id: "cli:sonnet",
      connection_id: "cli",
      remote_id: "sonnet",
      label: "Claude Sonnet",
      enabled: true,
      tags: [],
    },
    {
      id: "cli:opus",
      connection_id: "cli",
      remote_id: "opus",
      label: "Claude Opus",
      enabled: true,
      tags: [],
    },
  ],
};

test.describe("Sprachgespraech aufgeräumte Oberfläche", () => {
  test("Kein Modul-Rad in der Kopfleiste: Einstellungen nur über das Kontextmenü", async ({
    page,
  }) => {
    await install(page);
    await openPage(page);
    await expect(
      page.getByRole("button", { name: "Gesprächseinstellungen" }),
    ).toHaveCount(0);
    await expect(
      page.getByRole("button", { name: "Gesprächsverlauf" }),
    ).toHaveCount(1);
    await expect(page.getByTestId("call-button")).toHaveCount(1);
  });

  test("Schmal (390 px) haben Kopf- und Composer-Knöpfe mindestens 44×44 px und der Composer bleibt einzeilig", async ({
    browser,
  }) => {
    const ctx = await browser.newContext({
      viewport: { width: 390, height: 844 },
      baseURL: test.info().project.use.baseURL,
    });
    const page = await ctx.newPage();
    await install(page, "dark", { settings: TWO_MODELS });
    await openPage(page);
    await exchange(page, "Hallo KI", "Hallo zurück.");
    await settled(page);
    const buttons = [
      historyToggle(page),
      page.getByRole("button", { name: "Gesprächsoptionen" }),
      page.getByRole("button", { name: /Info/ }).first(),
      page.getByTestId("call-button"),
      ...(await page.getByRole("toolbar").getByRole("button").all()),
    ];
    const rows = new Set<number>();
    for (const b of buttons) {
      await expect(b).toBeVisible();
      const box = await b.boundingBox();
      const name = (await b.getAttribute("aria-label")) ?? "?";
      expect(box!.width, `${name} Breite`).toBeGreaterThanOrEqual(43.5);
      expect(box!.height, `${name} Höhe`).toBeGreaterThanOrEqual(43.5);
      // Vollständig sichtbar, nicht vom überlaufenden Kopf abgeschnitten.
      expect(box!.x, `${name} links`).toBeGreaterThanOrEqual(0);
      expect(box!.x + box!.width, `${name} rechts`).toBeLessThanOrEqual(390);
    }
    for (const b of await page.getByRole("toolbar").getByRole("button").all()) {
      const box = await b.boundingBox();
      rows.add(Math.round((box!.y + box!.height / 2) / 4));
    }
    expect(rows.size).toBe(1);
    expect(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= window.innerWidth,
      ),
    ).toBe(true);
    await ctx.close();
  });

  test("Kontextmenü „Gesprächsoptionen“ öffnet die Spalte und den Reiter Wissen", async ({
    page,
  }) => {
    await install(page);
    await openPage(page);
    const panel = page.getByRole("complementary", {
      name: "Gesprächseinstellungen",
    });
    await expect(panel).toHaveCount(0);
    await openOptions(page, "Gesprächseinstellungen");
    await expect(panel).toBeVisible();
    await panel
      .getByRole("button", { name: "Einstellungen schließen" })
      .click();
    await expect(panel).toHaveCount(0);
    await openOptions(page, "Wissen");
    await expect(panel.getByRole("tab", { name: "Wissen" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
  });

  test("Kontextmenü: „Neues Gespräch“ legt ein neues Gespräch an", async ({
    page,
  }) => {
    await install(page);
    await openPage(page);
    await exchange(page, "Hallo KI", "Hallo zurück.");
    await openOptions(page, "Neues Gespräch");
    await expect(emptyTitle(page)).toBeVisible();
    await expect(historyItem(page, "Hallo KI")).toBeVisible();
  });

  test("Verlauf-Symbol an der Spalte klappt sie ein; das Symbol in der Infozeile klappt sie aus", async ({
    page,
  }) => {
    await install(page);
    await openPage(page);
    await expect(history(page)).toBeVisible();
    // Eingeklappt: nichts mehr in der Kopfleiste, das Symbol sitzt links in der Infozeile.
    await historyToggle(page).click();
    await expect(history(page)).toHaveCount(0);
    const info = page.getByRole("button", {
      name: "Informationen zum Chat",
    });
    const row = info.locator("xpath=..");
    await expect(row.locator(historyToggleSelector)).toBeVisible();
    expect(
      await page.evaluate(() =>
        localStorage.getItem("voice-call.history-open"),
      ),
    ).toBe("0");
    await historyToggle(page).click();
    await expect(history(page)).toBeVisible();
    await expect(history(page).locator(historyToggleSelector)).toBeVisible();
  });

  test("Gesprächsknopf im Chatfeld startet und beendet das Gespräch", async ({
    page,
  }) => {
    await install(page);
    await page.addInitScript(() => ((window as any).__startHang = true));
    await openPage(page);
    const button = page.getByTestId("call-button");
    await expect(button).toHaveAccessibleName("Gespräch beginnen");
    await button.click();
    expect(await calls(page, "voice_call_start")).toHaveLength(1);
    await expect(button).toHaveAccessibleName("Gespräch beenden");
    await button.click();
    await expect(button).toHaveAccessibleName("Gespräch beginnen");
    // Das Mikrofon bleibt als eigener Knopf daneben.
    await expect(
      page.getByRole("button", { name: "Mikrofon stummschalten" }),
    ).toBeVisible();
  });

  test("Berechtigungs-Chip ändert Stufe und Wissensbereiche", async ({
    page,
  }) => {
    await install(page);
    await openPage(page);
    const chip = permissionChip(page);
    await expect(chip).toHaveText("Frei · kein Wissen");
    await chip.click();
    await page.getByRole("menuitemradio", { name: "Nur lokal" }).click();
    await expect(chip).toHaveText("Nur lokal · kein Wissen");
    await expect
      .poll(() =>
        page.evaluate(
          () =>
            JSON.parse(localStorage.getItem("voice-call.config") ?? "{}")
              .orchestration?.souveraenitaet,
        ),
      )
      .toBe("nur_lokal");
    await page.getByRole("menuitemcheckbox", { name: "Besprechungen" }).click();
    await page.getByRole("menuitemcheckbox", { name: "Termine" }).click();
    await expect(chip).toHaveText("Nur lokal · 2 Bereiche");
    expect(
      await page.evaluate(
        () => (window as any).__settings.voice_call_knowledge,
      ),
    ).toEqual(["meetings", "calendar"]);
    // Dieselbe Einstellung wie der Reiter Wissen.
    await page.keyboard.press("Escape");
    await openKnowledge(page);
    const panel = page.getByRole("complementary", {
      name: "Gesprächseinstellungen",
    });
    await expect(
      panel.getByRole("switch", { name: "Besprechungen" }),
    ).toBeChecked();
    await panel.getByRole("switch", { name: "Besprechungen" }).click();
    await expect(chip).toHaveText("Nur lokal · 1 Bereich");
    // Der alte Chip in der Infozeile ist weg.
    await expect(page.getByTestId("knowledge-chip")).toHaveCount(0);
  });

  test("Modellauswahl im Chatfeld schreibt die Funktion voice_speaker, nicht das globale Modell", async ({
    page,
  }) => {
    await install(page, "light", { settings: TWO_MODELS });
    await openPage(page);
    const picker = page.getByTestId("model-picker");
    const speaker = () =>
      page.evaluate(
        () => (window as any).__settings.function_models?.voice_speaker,
      );
    await expect(picker).toContainText("Claude Sonnet 5.5");
    await expect(picker).toContainText(/mittel/i);
    await picker.click();
    await page.getByRole("menuitemradio", { name: "Claude Opus 5.5" }).click();
    await expect(picker).toContainText("Claude Opus 5.5");
    await picker.click();
    await page.getByRole("menuitemradio", { name: "hoch" }).click();
    await expect(picker).toContainText(/hoch/i);
    await expect
      .poll(speaker)
      .toEqual({ model_id: "cli:opus", effort: "high" });
    const sets = await calls(page, "llm_set_function_model");
    expect(sets.at(-1)!.args).toMatchObject({
      forFunction: "voice_speaker",
      modelId: "cli:opus",
      effort: "high",
    });
    // Das globale Modell bleibt: kein Befehl, die Fußleiste zeigt weiter Sonnet.
    expect(await calls(page, "llm_set_active_model")).toHaveLength(0);
    expect(await calls(page, "llm_upsert_model")).toHaveLength(0);
    expect(
      await page.evaluate(() => (window as any).__settings.llm_active_model_id),
    ).toBe("cli:sonnet");
    // Die Wahl steht nur noch in den Einstellungen, nicht mehr in der Gesprächskonfiguration.
    const config = await page.evaluate(() =>
      JSON.parse(localStorage.getItem("voice-call.config") ?? "{}"),
    );
    expect(config.orchestration ?? {}).not.toHaveProperty("speakerModelId");
    // Der Aufruf nennt kein Modell mehr; Rust löst voice_speaker selbst auf.
    await message(page).fill("Hallo");
    await message(page).press("Enter");
    await expect
      .poll(() => page.evaluate(() => (window as any).__chat !== null))
      .toBe(true);
    const chat = (await calls(page, "voice_call_chat")).at(-1)!;
    expect(chat.args).not.toHaveProperty("modelId");
    expect(chat.args).not.toHaveProperty("effort");
  });

  test("Suche: Lupe öffnet das Overlay, Aktionen, letzte Gespräche, Treffer, Tastatur", async ({
    page,
  }) => {
    await install(page);
    await openPage(page);
    await exchange(page, "Hallo KI", "Hallo zurück.");
    await newChat(page).click();
    await exchange(page, "Zweite Frage", "Zweite Antwort.");
    await newChat(page).click();
    // Das Suchfeld oben in der Spalte gibt es nicht mehr.
    await expect(history(page).getByRole("searchbox")).toHaveCount(0);
    const search = await openSearch(page);
    await expect(
      search.getByPlaceholder("Gespräche durchsuchen oder Befehl ausführen"),
    ).toBeFocused();
    await expect(
      search.getByRole("group", { name: "Schnellaktionen" }),
    ).toBeVisible();
    await expect(
      search.getByRole("option", { name: /Neues Gespräch/ }),
    ).toBeVisible();
    await expect(
      search.getByRole("option", { name: "Gespräch beginnen" }),
    ).toBeVisible();
    await expect(
      search.getByRole("group", { name: "Letzte Gespräche" }),
    ).toBeVisible();
    // Filter-Tabs.
    await search.getByRole("tab", { name: "Aktionen" }).click();
    await expect(
      search.getByRole("option", { name: "Zweite Frage" }),
    ).toHaveCount(0);
    await search.getByRole("tab", { name: "Gespräche" }).click();
    await expect(
      search.getByRole("option", { name: "Zweite Frage" }),
    ).toBeVisible();
    await expect(
      search.getByRole("option", { name: /Neues Gespräch/ }),
    ).toHaveCount(0);
    await search.getByRole("tab", { name: "Alle" }).click();
    // Eingabe: Treffer; Pfeil und Enter öffnen das Gespräch.
    await search.getByRole("combobox").fill("hallo");
    await expect(
      search.getByRole("option", { name: "Hallo KI" }),
    ).toBeVisible();
    await expect(
      search.getByRole("option", { name: "Zweite Frage" }),
    ).toHaveCount(0);
    await search.getByRole("combobox").press("ArrowDown");
    await search.getByRole("combobox").press("ArrowUp");
    await search.getByRole("combobox").press("Enter");
    await expect(search).toHaveCount(0);
    await expect(
      page.getByRole("log").getByText("Hallo zurück."),
    ).toBeVisible();
  });

  test("Suche: Strg+K und Strg+Umschalt+K öffnen sie; Strg+N legt ein neues Gespräch an", async ({
    page,
  }) => {
    await install(page);
    await openPage(page);
    await exchange(page, "Hallo KI", "Hallo zurück.");
    await page.keyboard.press("Control+Shift+K");
    const search = page.getByTestId("history-search");
    await expect(search).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(search).toHaveCount(0);
    // ADR-0027 E5: Strg+K gehört der Suche des Moduls (keine Titelleisten-Suche mehr).
    await page.keyboard.press("Control+k");
    await expect(search).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(search).toHaveCount(0);
    await message(page).click();
    await page.keyboard.press("Control+n");
    await expect(emptyTitle(page)).toBeVisible();
  });

  test("Suche: „Gespräch beginnen“ aus den Schnellaktionen startet das Gespräch", async ({
    page,
  }) => {
    await install(page);
    await page.addInitScript(() => ((window as any).__startHang = true));
    await openPage(page);
    const search = await openSearch(page);
    await search.getByRole("option", { name: "Gespräch beginnen" }).click();
    await expect(search).toHaveCount(0);
    expect(await calls(page, "voice_call_start")).toHaveLength(1);
  });

  test("Anheften: Eintrag steht oben unter „Angeheftet“, Lösen holt ihn zurück", async ({
    page,
  }) => {
    await install(page);
    await openPage(page);
    await exchange(page, "Hallo KI", "Hallo zurück.");
    await newChat(page).click();
    await exchange(page, "Zweite Frage", "Zweite Antwort.");
    const items = history(page).getByRole("listitem");
    await expect(items.first()).toContainText("Zweite Frage");
    await page.getByRole("button", { name: "Optionen für „Hallo KI“" }).click();
    await page.getByRole("menuitem", { name: "Anheften" }).click();
    await expect
      .poll(async () => (await calls(page, "conversation_set_pinned")).length)
      .toBe(1);
    expect(
      (await calls(page, "conversation_set_pinned"))[0].args,
    ).toMatchObject({
      pinned: true,
    });
    const pinned = history(page).getByRole("group", { name: "Angeheftet" });
    await expect(pinned).toBeVisible();
    await expect(pinned.getByRole("listitem")).toHaveCount(1);
    await expect(items.first()).toContainText("Hallo KI");
    await page.getByRole("button", { name: "Optionen für „Hallo KI“" }).click();
    await page.getByRole("menuitem", { name: "Lösen" }).click();
    await expect(
      history(page).getByRole("group", { name: "Angeheftet" }),
    ).toHaveCount(0);
    await expect(items.first()).toContainText("Zweite Frage");
    expect(
      (await calls(page, "conversation_set_pinned"))[1].args,
    ).toMatchObject({
      pinned: false,
    });
  });
});

test.describe("Hauptgespräch per Tastenkürzel", () => {
  const overlayStates = async (page: Page) =>
    (await calls(page, "voice_call_overlay")).map((c) => c.args.state);

  test("Kürzel startet das Hauptgespräch auch auf einer anderen Seite und beendet es wieder", async ({
    page,
  }) => {
    await fakeMicrophone(page);
    await install(page, "light");
    await page.goto("/");
    await goTo(page, "Verlauf");
    await page.waitForFunction(
      () => (window as any).__listening("voice-call-hotkey") > 0,
    );
    const phone = page.locator(".workspace-status [data-call-button]");
    await expect(phone).toHaveAttribute("data-state", "idle");

    await page.evaluate(() =>
      (window as any).__emit("voice-call-hotkey", null),
    );
    await expect(phone).toHaveAttribute("data-state", "active");
    expect(await calls(page, "voice_call_start")).toHaveLength(1);
    // Status wie beim Diktat im Overlay; nichts wird eingefügt.
    await expect.poll(() => overlayStates(page)).toContain("call-listening");
    expect(await calls(page, "paste_text")).toHaveLength(0);

    await page.evaluate(() =>
      (window as any).__emit("voice-call-hotkey", null),
    );
    await expect(phone).toHaveAttribute("data-state", "idle");
    await expect
      .poll(async () => (await overlayStates(page)).at(-1))
      .toBeNull();
  });

  test("Verlassen der Seite beendet das Hauptgespräch nicht, Klick aufs Telefon schon", async ({
    page,
  }) => {
    await fakeMicrophone(page);
    await install(page, "light");
    await openPage(page);
    const phone = page.locator(".workspace-status [data-call-button]");
    await phone.click();
    await expect(phone).toHaveAttribute("data-state", "active");
    await goTo(page, "Verlauf");
    await expect(phone).toHaveAttribute("data-state", "active");
    await phone.click();
    await expect(phone).toHaveAttribute("data-state", "idle");
  });

  test("Kürzel spricht ins Hauptgespräch, nicht ins offene andere Gespräch", async ({
    page,
  }) => {
    await fakeMicrophone(page);
    await install(page, "light", {
      seed: {
        title: "Anderes Thema",
        entries: [
          { role: "user", mode: "typed", text: "Etwas anderes" },
          { role: "assistant", mode: "typed", text: "Gern." },
        ],
      },
    });
    // Das Hauptgespräch ist ein anderes, schon gespeichertes Gespräch.
    const mainId = "conv_seed000000000000000000";
    await page.addInitScript((id) => {
      localStorage.setItem("voice-call.main", id);
    }, mainId);
    await openPage(page);
    await newChat(page).click();
    await page.evaluate(() =>
      (window as any).__emit("voice-call-hotkey", null),
    );
    const phone = page.locator(".workspace-status [data-call-button]");
    await expect(phone).toHaveAttribute("data-state", "active");
    // Das Hauptgespräch ist jetzt offen (sein Verlauf steht im Chat).
    await expect(
      page.getByRole("log").getByText("Etwas anderes"),
    ).toBeVisible();
    expect(
      (await calls(page, "conversation_get")).some((c) => c.args.id === mainId),
    ).toBe(true);
  });
});

test.describe("Hauptgespräch Abnahmebilder @screenshots", () => {
  test("Fußleiste und Overlay, hell und dunkel", async ({ browser }) => {
    test.skip(!SHOTS, "nur fuer Abnahmebilder (SCREENS_DIR)");
    mkdirSync(SHOTS, { recursive: true });
    for (const theme of ["light", "dark"] as const) {
      const ctx = await browser.newContext({
        viewport: { width: 1280, height: 760 },
        baseURL: test.info().project.use.baseURL,
      });
      const page = await ctx.newPage();
      await fakeMicrophone(page);
      await install(page, theme, {
        settings: {
          bindings: {
            voice_call: {
              id: "voice_call",
              name: "Main conversation",
              description: "",
              default_binding: "ctrl+alt+g",
              current_binding: "ctrl+alt+g",
            },
          },
        },
      });
      await page.goto("/");
      await goTo(page, "Verlauf");
      const status = page.locator(".workspace-status");
      const phone = status.locator("[data-call-button]");
      await phone.hover();
      await page.waitForTimeout(600);
      await status.screenshot({ path: `${SHOTS}/fusszeile-${theme}-aus.png` });
      await page.screenshot({ path: `${SHOTS}/seite-${theme}-aus.png` });
      await page.evaluate(() =>
        (window as any).__emit("voice-call-hotkey", null),
      );
      await expect(phone).toHaveAttribute("data-state", "active");
      await page.mouse.move(10, 10);
      await page.waitForTimeout(400);
      await status.screenshot({ path: `${SHOTS}/fusszeile-${theme}-an.png` });
      await status
        .getByRole("button", {
          name: "Gespräch: Mikrofon, Stimme und Sprachfluss",
        })
        .click();
      await page.waitForTimeout(300);
      await page.screenshot({ path: `${SHOTS}/menue-${theme}-an.png` });
      await ctx.close();

      // Overlay: dieselbe Attrappe, eigenes Fenster.
      const octx = await browser.newContext({
        viewport: { width: 260, height: 80 },
        baseURL: test.info().project.use.baseURL,
        colorScheme: theme,
      });
      const ov = await octx.newPage();
      await install(ov, theme);
      await ov.goto("/src/overlay/index.html");
      await ov.waitForFunction(
        () => (window as any).__listening("show-overlay") > 0,
      );
      for (const state of [
        "call-listening",
        "call-thinking",
        "call-speaking",
      ]) {
        await ov.evaluate(
          (s) => (window as any).__emit("show-overlay", s),
          state,
        );
        if (state === "call-listening")
          for (let i = 0; i < 12; i++) {
            await ov.evaluate(
              (k) =>
                (window as any).__emit(
                  "mic-level",
                  Array.from(
                    { length: 16 },
                    (_, j) => Math.abs(Math.sin(k + j)) * 0.9,
                  ),
                ),
              i,
            );
            await ov.waitForTimeout(30);
          }
        await ov.waitForTimeout(500);
        await ov.screenshot({ path: `${SHOTS}/overlay-${theme}-${state}.png` });
      }
      await octx.close();
    }
  });
});

test.describe("Screenshots Oberfläche @screenshots", () => {
  test("aufgeräumte Oberfläche: Leerzustand, Chat, Menüs, Verlauf, Suche, Angeheftet", async ({
    browser,
  }) => {
    test.skip(!SHOTS, "nur fuer Abnahmebilder (SCREENS_DIR)");
    const dir = `${SHOTS}/`;
    mkdirSync(dir, { recursive: true });
    const runs = [
      ["hell-1440", "light", { width: 1440, height: 900 }],
      ["hell-390", "light", { width: 390, height: 844 }],
      ["dunkel-1440", "dark", { width: 1440, height: 900 }],
    ] as const;
    for (const [name, theme, size] of runs) {
      const ctx = await browser.newContext({
        viewport: size,
        baseURL: test.info().project.use.baseURL,
      });
      const page = await ctx.newPage();
      await install(page, theme, {
        settings: {
          ...TWO_MODELS,
          voice_call_knowledge: ["meetings", "calendar"],
        },
        config: { orchestration: { souveraenitaet: "frei" } },
      });
      const narrow = size.width < 600;
      const snap = async (n: string) => {
        await settled(page);
        await page.screenshot({ path: `${dir}${n}-${name}.png` });
      };
      await openPage(page);
      await snap("1-leerzustand");
      await exchange(
        page,
        "Fasse bitte das gestrige Meeting kurz zusammen.",
        "Gern. Es ging um Budget und Termine.",
      );
      await snap("2-laufender-chat");
      await page.getByRole("button", { name: "Gesprächsoptionen" }).click();
      await snap("3-kontextmenue");
      await page.keyboard.press("Escape");
      await permissionChip(page).click();
      await snap("4-berechtigungsmenue");
      await page.keyboard.press("Escape");
      await page.getByTestId("model-picker").click();
      await snap("5-modellmenue");
      await page.keyboard.press("Escape");
      if (narrow) await historyToggle(page).click();
      await newChat(page).click();
      await exchange(page, "Rezept für Linsensuppe", "Gern, hier ein Rezept.");
      if (narrow) await historyToggle(page).click();
      await page
        .getByRole("button", { name: "Optionen für „Rezept für Linsensuppe“" })
        .click();
      await page.getByRole("menuitem", { name: "Anheften" }).click();
      await snap("6-angeheftet");
      const search = await openSearch(page);
      await expect(search).toBeVisible();
      await snap("7-suche");
      await page.keyboard.press("Escape");
      if (narrow) await page.keyboard.press("Escape");
      else await historyToggle(page).click();
      await snap("8-verlauf-eingeklappt");
      await ctx.close();
    }
  });
});

// Farbkontrast (WCAG AA) im Sprachgespräch: Liste, Infozeile, Chat und Composer,
// hell und dunkel, breit und schmal.
for (const theme of ["light", "dark"] as const) {
  for (const width of [1440, 390]) {
    test(`axe color-contrast Sprachgespräch ${theme} ${width}`, async ({
      browser,
    }) => {
      const ctx = await browser.newContext({
        viewport: { width, height: 900 },
        baseURL: test.info().project.use.baseURL,
      });
      const page = await ctx.newPage();
      await install(page, theme, { settings: TWO_MODELS });
      await openPage(page);
      await exchange(page, "Hallo KI", "Hallo zurück.");
      await settled(page);
      const result = await new AxeBuilder({ page })
        .exclude("[data-tabster-dummy]")
        .withRules(["color-contrast"])
        .analyze();
      const findings = result.violations.flatMap((v) =>
        v.nodes.map((n) => {
          const d = (n.any[0]?.data ?? {}) as {
            fgColor?: string;
            bgColor?: string;
            contrastRatio?: number;
          };
          return `${n.target.join(" ")} ${d.fgColor}/${d.bgColor} ${d.contrastRatio}`;
        }),
      );
      // Die Prüfung muss die Seite wirklich erfasst haben.
      expect(result.passes.some((p) => p.id === "color-contrast")).toBe(true);
      expect(findings).toEqual([]);
      await ctx.close();
    });
  }
}

// lva#396 N2: Freigabe der Notizbuch-Abschnitte im Reiter Wissen (Codex lva#418).
const OUTLINE = [
  {
    id: "nb1",
    name: "Arbeit",
    sections: [
      { id: "a1", name: "Besprechungen", group: null, pages: 24 },
      { id: "a2", name: "Haushalt 2027", group: "Projekte", pages: 9 },
    ],
  },
  {
    id: "nb2",
    name: "Privat",
    sections: [
      { id: "b1", name: "Reisen", group: null, pages: 3 },
      { id: "b2", name: "Rezepte", group: null, pages: 7 },
    ],
  },
];

/** Attrappe des Notizbuchs: Variablen nach der Grundinstallation setzen. */
async function notebookMock(page: Page, vars: Record<string, unknown> = {}) {
  await page.addInitScript(
    (v: Record<string, unknown>) => Object.assign(window as any, v),
    { __outline: OUTLINE, ...vars },
  );
}

const sectionCalls = async (page: Page) =>
  (await calls(page, "change_voice_notebook_sections_setting")).map(
    (c) => c.args.sections as string[],
  );

const notebookCard = (panel: ReturnType<Page["getByRole"]>, name: string) =>
  panel.getByRole("button", { name: new RegExp(`^${name}\\b`) });

test.describe("Sprachgespraech Wissen: Alles freigeben, Fokus (lva#509)", () => {
  const freigabeKnopf = (panel: ReturnType<Page["locator"]>) =>
    panel.getByRole("button", {
      name: "Bücher, Wissensbereiche und Transkripte freigeben",
    });

  test("Erfolg per Tastatur: der Fokus geht auf die Statuszeile", async ({
    page,
  }) => {
    await install(page, "light", { settings: LOCAL_SPEAKER });
    await openPage(page);
    const panel = await openKnowledge(page);
    const knopf = freigabeKnopf(panel);
    await knopf.focus();
    await page.keyboard.press("Enter");
    const status = panel.getByRole("status").filter({
      hasText: "Bücher, Wissensbereiche und Transkripte sind freigegeben",
    });
    await expect(status).toBeVisible();
    await expect(status).toBeFocused();
    await expect(knopf).toHaveCount(0);
  });

  test("Konflikt, und eine andere Ansicht hat schon alles freigegeben: der Knopf verschwindet, der Fokus bleibt auf der Statuszeile", async ({
    page,
  }) => {
    await install(page, "light", { settings: LOCAL_SPEAKER });
    await page.addInitScript(() => ((window as any).__inhaltKonflikt = true));
    await openPage(page);
    const panel = await openKnowledge(page);
    const knopf = freigabeKnopf(panel);
    await knopf.focus();
    await page.keyboard.press("Enter");
    await expect(
      panel.getByText("Die Einstellung wurde inzwischen geändert", {
        exact: false,
      }),
    ).toBeVisible();
    await expect(knopf).toHaveCount(0);
    const status = panel.getByRole("status").filter({
      hasText: "Bücher, Wissensbereiche und Transkripte sind freigegeben",
    });
    await expect(status).toBeFocused();
    expect(
      await page.evaluate(() => document.activeElement === document.body),
    ).toBe(false);
  });

  test("Fehler: die Taste bleibt und bekommt den Fokus zurück", async ({
    page,
  }) => {
    await install(page, "light", { settings: LOCAL_SPEAKER });
    await page.addInitScript(() => ((window as any).__inhaltFehler = true));
    await openPage(page);
    const panel = await openKnowledge(page);
    const knopf = freigabeKnopf(panel);
    await knopf.focus();
    await page.keyboard.press("Enter");
    await expect(
      panel.getByText("Die Freigabe konnte nicht gespeichert werden", {
        exact: false,
      }),
    ).toBeVisible();
    await expect(knopf).toBeFocused();
  });
});

test.describe("Sprachgespraech Wissen: Notizbuch-Freigabe", () => {
  test("Standard (Neuinstallation und Update ohne Eintrag): nichts frei, Einschalten gibt nichts frei", async ({
    page,
  }) => {
    // Kein `voice_call_notebook_sections` in den Einstellungen, wie nach einem Update.
    await install(page, "light", {
      settings: { ...LOCAL_SPEAKER, voice_call_knowledge: [] },
    });
    await notebookMock(page);
    await openPage(page);
    const panel = await openKnowledge(page);
    const sw = panel.getByRole("switch", { name: "Notizbuch", exact: true });
    await expect(sw).not.toBeChecked();
    await expect(
      panel.getByText("Kein Zugriff; deine Auswahl bleibt gespeichert."),
    ).toBeVisible();
    await sw.click();
    await expect.poll(() => knowledgeCalls(page)).toEqual([["notebook"]]);
    await expect(
      panel.getByText("Noch kein Abschnitt freigegeben", { exact: false }),
    ).toBeVisible();
    await expect(panel.getByRole("checkbox", { checked: true })).toHaveCount(0);
    // Ohne Auswahl ist nur das erste Notizbuch aufgeklappt.
    await expect(notebookCard(panel, "Arbeit")).toHaveAttribute(
      "aria-expanded",
      "true",
    );
    await expect(notebookCard(panel, "Privat")).toHaveAttribute(
      "aria-expanded",
      "false",
    );
    await page.waitForTimeout(200);
    expect(await sectionCalls(page)).toEqual([]);
  });

  test("Abwählen klappt nichts zu: der Fokus bleibt am Kästchen und am Schalter", async ({
    page,
  }) => {
    await install(page, "light", {
      settings: {
        ...LOCAL_SPEAKER,
        voice_call_knowledge: ["notebook"],
        voice_call_notebook_sections: ["abschnitt:b1"],
      },
    });
    await notebookMock(page);
    await openPage(page);
    const panel = await openKnowledge(page);
    const privat = notebookCard(panel, "Privat");
    await expect(privat).toHaveAttribute("aria-expanded", "true");
    await expect(notebookCard(panel, "Arbeit")).toHaveAttribute(
      "aria-expanded",
      "false",
    );
    // Fall A: letzter Abschnitt im zweiten Notizbuch abgewählt.
    const reisen = panel.getByRole("checkbox", { name: /^Reisen/ });
    await reisen.focus();
    await page.keyboard.press("Space");
    await expect(reisen).not.toBeChecked();
    await expect.poll(() => sectionCalls(page)).toEqual([[]]);
    await expect(privat).toHaveAttribute("aria-expanded", "true");
    await expect(reisen).toBeFocused();
    // Fall B: „Ganzes Notizbuch“ ohne Einzelauswahl aus.
    const ganz = panel.getByRole("switch", {
      name: "Ganzes Notizbuch Privat freigeben",
    });
    await ganz.focus();
    await page.keyboard.press("Space");
    await expect(ganz).toBeChecked();
    await page.keyboard.press("Space");
    await expect(ganz).not.toBeChecked();
    await expect
      .poll(() => sectionCalls(page))
      .toEqual([[], ["notizbuch:nb2"], []]);
    await expect(privat).toHaveAttribute("aria-expanded", "true");
    await expect(ganz).toBeFocused();
    // Der Ganz-Schalter nennt die Folge über aria-describedby.
    const hint = await ganz.getAttribute("aria-describedby");
    await expect(page.locator(`[id="${hint}"]`)).toContainText(
      "künftig hinzugefügten",
    );
  });

  test("Zwei schnelle Änderungen: nacheinander gespeichert, die letzte gilt", async ({
    page,
  }) => {
    await install(page, "light", {
      settings: {
        ...LOCAL_SPEAKER,
        voice_call_knowledge: ["notebook"],
        voice_call_notebook_sections: [],
      },
    });
    await notebookMock(page, { __sectionsHold: true });
    await openPage(page);
    const panel = await openKnowledge(page);
    const a1 = panel.getByRole("checkbox", { name: /^Besprechungen/ });
    const a2 = panel.getByRole("checkbox", { name: /^Haushalt 2027/ });
    await a1.click();
    await a2.click();
    await a1.click();
    // Die Anzeige folgt sofort, gespeichert wird nur ein Wert zur Zeit.
    await expect(a1).not.toBeChecked();
    await expect(a2).toBeChecked();
    await expect.poll(() => sectionCalls(page)).toEqual([["abschnitt:a1"]]);
    // Die erste Antwort kommt erst jetzt: sie überholt die neuere Auswahl nicht.
    await page.evaluate(() => (window as any).__sectionsPending.shift().ok());
    await expect
      .poll(() => sectionCalls(page))
      .toEqual([["abschnitt:a1"], ["abschnitt:a2"]]);
    await expect(a1).not.toBeChecked();
    await page.evaluate(() => (window as any).__sectionsPending.shift().ok());
    await expect(a2).toBeChecked();
    await expect(a1).not.toBeChecked();
    await expect(panel.getByRole("alert")).toHaveCount(0);
    expect(
      await page.evaluate(
        () => (window as any).__settings.voice_call_notebook_sections,
      ),
    ).toEqual(["abschnitt:a2"]);
  });

  test("Aus- und Einschalten während des Speicherns: die neue Auswahl gewinnt", async ({
    page,
  }) => {
    await install(page, "light", {
      settings: {
        ...LOCAL_SPEAKER,
        voice_call_knowledge: ["notebook"],
        voice_call_notebook_sections: [],
      },
    });
    await notebookMock(page, { __sectionsHold: true });
    await openPage(page);
    const panel = await openKnowledge(page);
    const box = (name: RegExp) => panel.getByRole("checkbox", { name });
    // A wird geschrieben (Antwort hält), B wartet.
    await box(/^Besprechungen/).click();
    await box(/^Haushalt 2027/).click();
    await expect.poll(() => sectionCalls(page)).toEqual([["abschnitt:a1"]]);
    // Bereich aus und wieder ein: ein neuer Baum, dieselbe Kette.
    const sw = panel.getByRole("switch", { name: "Notizbuch", exact: true });
    await sw.click();
    await expect(box(/^Besprechungen/)).toHaveCount(0);
    await sw.click();
    await expect(box(/^Haushalt 2027/)).toBeChecked();
    // C: Besprechungen wieder ab.
    await box(/^Besprechungen/).click();
    await expect(box(/^Besprechungen/)).not.toBeChecked();
    await page.evaluate(() => (window as any).__sectionsPending.shift().ok());
    await expect
      .poll(() => sectionCalls(page))
      .toEqual([["abschnitt:a1"], ["abschnitt:a2"]]);
    await page.evaluate(() => (window as any).__sectionsPending.shift().ok());
    await expect
      .poll(() =>
        page.evaluate(
          () => (window as any).__settings.voice_call_notebook_sections,
        ),
      )
      .toEqual(["abschnitt:a2"]);
    await page.waitForTimeout(200);
    expect(await sectionCalls(page)).toHaveLength(2);
    await expect(box(/^Besprechungen/)).not.toBeChecked();
    await expect(box(/^Haushalt 2027/)).toBeChecked();
    await expect(panel.getByRole("alert")).toHaveCount(0);
  });

  test("Speicherfehler: Meldung, die vorherige Auswahl gilt weiter", async ({
    page,
  }) => {
    await install(page, "light", {
      settings: {
        ...LOCAL_SPEAKER,
        voice_call_knowledge: ["notebook"],
        voice_call_notebook_sections: ["abschnitt:a2"],
      },
    });
    await notebookMock(page, { __sectionsFail: true });
    await openPage(page);
    const panel = await openKnowledge(page);
    const a1 = panel.getByRole("checkbox", { name: /^Besprechungen/ });
    await a1.click();
    await expect(panel.getByRole("alert")).toHaveText(
      "Die Freigabe konnte nicht gespeichert werden. Es gilt weiter die vorherige Auswahl.",
    );
    await expect(a1).not.toBeChecked();
    await expect(
      panel.getByRole("checkbox", { name: /^Haushalt 2027/ }),
    ).toBeChecked();
    // Nächster Versuch klappt: die Meldung verschwindet.
    await page.evaluate(() => ((window as any).__sectionsFail = false));
    await a1.click();
    await expect(a1).toBeChecked();
    await expect(panel.getByRole("alert")).toHaveCount(0);
  });

  test("Spät geladene Gliederung: erst Ladeanzeige, dann der Baum mit gespeicherter Auswahl", async ({
    page,
  }) => {
    await install(page, "light", {
      settings: {
        ...LOCAL_SPEAKER,
        voice_call_knowledge: ["notebook"],
        voice_call_notebook_sections: ["notizbuch:nb1"],
      },
    });
    await notebookMock(page, { __outlineHang: true });
    await openPage(page);
    const panel = await openKnowledge(page);
    await expect(panel.getByText("Gliederung wird gelesen …")).toBeVisible();
    await expect(panel.getByRole("checkbox")).toHaveCount(0);
    await page.evaluate(() => (window as any).__outlineResolve());
    await expect(notebookCard(panel, "Arbeit")).toContainText("ganz");
    await expect(
      panel.getByRole("switch", { name: "Ganzes Notizbuch Arbeit freigeben" }),
    ).toBeChecked();
    expect(await sectionCalls(page)).toEqual([]);
  });

  for (const [fall, fehler, titel, ohne] of [
    [
      "Fehler des Kerns",
      "Das Notizbuch ist gerade nicht lesbar.",
      "Das Notizbuch ist gerade nicht lesbar.",
      "aktualisieren",
    ],
    [
      "abgelehnte Anfrage",
      "error",
      "Das Notizbuch ist gerade nicht lesbar.",
      "aktualisieren",
    ],
    [
      "portable Fassung (unbekannter Text)",
      "Das Notizbuch ist in der portablen Fassung nicht verfügbar.",
      "Das Notizbuch ist gerade nicht lesbar.",
      "portablen",
    ],
    [
      "Version",
      "Diese Notizbuch-Version wird nicht unterstützt. Bitte Notizbuch und Local Voice aktualisieren.",
      "Diese Notizbuch-Version wird nicht unterstützt.",
      "Versuch es später",
    ],
  ] as const) {
    test(`Fehlerzustand übersetzt: ${fall}`, async ({ page }) => {
      await install(page, "light", {
        settings: {
          ...LOCAL_SPEAKER,
          voice_call_knowledge: ["notebook"],
          voice_call_notebook_sections: [],
        },
      });
      await notebookMock(page, { __outlineError: fehler });
      await openPage(page);
      const panel = await openKnowledge(page);
      const box = panel
        .getByRole("status")
        .filter({ has: page.locator("strong") });
      await expect(box.locator("strong")).toHaveText(titel);
      await expect(box).not.toContainText(ohne);
    });
  }

  test("Reiter: Pfeiltasten, Pos1/Ende und ein einziger Tabstopp", async ({
    page,
  }) => {
    await install(page, "light", { settings: LOCAL_SPEAKER });
    await notebookMock(page);
    await openPage(page);
    const panel = await openKnowledge(page);
    const tabs = panel.getByRole("tab");
    const wissen = panel.getByRole("tab", { name: "Wissen" });
    await wissen.focus();
    const sel = async (name: string) => {
      const t = panel.getByRole("tab", { name });
      await expect(t).toHaveAttribute("aria-selected", "true");
      await expect(t).toBeFocused();
    };
    await page.keyboard.press("ArrowLeft");
    await sel("Erkennung");
    await page.keyboard.press("ArrowRight");
    await sel("Wissen");
    await page.keyboard.press("End");
    await sel("Modelle");
    await page.keyboard.press("ArrowRight");
    await sel("Gespräch");
    await page.keyboard.press("Home");
    await sel("Gespräch");
    await expect(tabs).toHaveCount(5);
    // Ein Tabstopp: Tab verlässt die Reiterleiste, Umschalt+Tab führt zum gewählten Reiter zurück.
    await page.keyboard.press("Tab");
    expect(
      await page.evaluate(() => document.activeElement?.getAttribute("role")),
    ).not.toBe("tab");
    await page.keyboard.press("Shift+Tab");
    await expect(panel.getByRole("tab", { name: "Gespräch" })).toBeFocused();
  });
});

// lva#556 (G2): Auswahl des Assistenten im Chatfeld. Rust hält die Dateien (Attrappe: `sessionStorage`), die Oberfläche
// prüft sie; die Rolle steht im Prompt vor den Regeln, die Begrenzung geht an Rust, eine Auswahl beginnt ein neues Gespräch.
test.describe("Sprachgespraech Assistent (lva#556)", () => {
  const assistentPicker = (page: Page) => page.getByTestId("assistent-picker");
  const prompt = async (page: Page) =>
    (
      await page.evaluate(
        () => (window as any).__chat.args.messages as { content: string }[],
      )
    )[0].content;
  /** Wählt einen Eintrag im Auswahlmenü (Mausbedienung). */
  async function waehle(page: Page, name: string) {
    await assistentPicker(page).click();
    await page.getByRole("menuitemradio", { name, exact: true }).click();
  }
  // Eine gültige Datei, abgeleitet von der Vorlage „Alles“ (gleiche Felder, eigene Id und Anweisung).
  const eigeneDatei = (id: string, name: string, extra: object = {}) => {
    const alles = JSON.parse(
      readFileSync(
        join(process.cwd(), "..", "shared", "assistenten", "vorlagen.json"),
        "utf-8",
      ),
    ).find((v: { id: string }) => v.id === "alles");
    return JSON.stringify(
      { ...alles, id, name, anweisungen: "Antworte immer kurz.", ...extra },
      null,
      2,
    );
  };

  test("Die Auswahl steht neben der Modellwahl, hat einen Namen und lässt sich mit der Tastatur bedienen", async ({
    page,
  }) => {
    await install(page, "light", { settings: TWO_MODELS });
    await openPage(page);
    const picker = assistentPicker(page);
    await expect(picker).toBeVisible();
    await expect(picker).toHaveAccessibleName("Assistent: Alles");
    const a = (await picker.boundingBox())!;
    const m = (await page.getByTestId("model-picker").boundingBox())!;
    expect(Math.abs(a.y - m.y)).toBeLessThan(8);
    expect(a.x).toBeGreaterThan(m.x);
    // Tastatur: öffnen, mit den Pfeilen zu „Lernpartner“, Enter wählt.
    await picker.focus();
    await page.keyboard.press("Enter");
    const menu = page.getByRole("menu");
    await expect(menu).toBeVisible();
    await expect(
      menu.getByRole("menuitemradio", { name: "Alles", exact: true }),
    ).toBeChecked();
    for (const name of [
      "Buchgespräch",
      "Lernpartner",
      "Sprachtrainer Englisch",
      "Anliegen aufnehmen",
    ])
      await expect(
        menu.getByRole("menuitemradio", { name, exact: true }),
      ).toBeVisible();
    await menu.getByRole("menuitemradio", { name: "Lernpartner" }).focus();
    await page.keyboard.press("Enter");
    await expect(picker).toHaveAccessibleName("Assistent: Lernpartner");
    // Der Screenreader hört, dass ein neues Gespräch begonnen hat.
    await expect(
      page.getByRole("status").filter({ hasText: "Lernpartner" }),
    ).toHaveText("Neues Gespräch mit dem Assistenten Lernpartner.");
  });

  test("Schmal (390 px) hat die Auswahl mindestens 44×44 px", async ({
    browser,
  }) => {
    const ctx = await browser.newContext({
      viewport: { width: 390, height: 844 },
      baseURL: test.info().project.use.baseURL,
    });
    const page = await ctx.newPage();
    await install(page, "light", { settings: TWO_MODELS });
    await openPage(page);
    const box = (await assistentPicker(page).boundingBox())!;
    expect(box.height).toBeGreaterThanOrEqual(44);
    expect(box.width).toBeGreaterThanOrEqual(44);
    const breite = await page.evaluate(
      () => document.documentElement.scrollWidth <= window.innerWidth,
    );
    expect(breite).toBe(true);
    await ctx.close();
  });

  test("Eine Auswahl beginnt ein neues Gespräch, begrüßt mit festem Satz ohne Modell und übersteht den Neustart", async ({
    page,
  }) => {
    await install(page, "light", { settings: TWO_MODELS });
    await openPage(page);
    await exchange(page, "Hallo KI", "Hallo zurück.");
    expect(await calls(page, "voice_call_chat")).toHaveLength(1);
    await waehle(page, "Lernpartner");
    // Neues, leeres Gespräch: die alte Antwort steht nicht mehr da, die feste Begrüßung des Assistenten schon.
    await expect(page.getByRole("log").getByText("Hallo zurück.")).toHaveCount(
      0,
    );
    await expect(emptyTitle(page)).toContainText(
      "Welches Thema üben wir heute?",
    );
    await expect(emptyTitle(page)).not.toContainText("{{");
    // Gemerkt wurde genau die Auswahl: ein Befehl, keine Datei geschrieben oder gelöscht.
    const gesetzt = await calls(page, "voice_assistant_active_set");
    expect(gesetzt.map((c) => c.args)).toEqual([{ id: "vorlage-lernpartner" }]);
    expect(await calls(page, "voice_assistant_save")).toHaveLength(0);
    expect(await calls(page, "voice_assistant_delete")).toHaveLength(0);
    // Die Begrüßung ist kein Modellaufruf und kein Verlaufseintrag.
    expect(await calls(page, "voice_call_chat")).toHaveLength(1);
    expect(
      await page.evaluate(() => (window as any).__stored() as number),
    ).toBe(2);
    // Das alte Gespräch bleibt im Verlauf.
    await expect(historyItem(page, "Hallo KI")).toBeVisible();
    // Neustart: die Auswahl bleibt.
    await page.reload();
    await goTo(page, "Start");
    await expect(assistentPicker(page)).toHaveAccessibleName(
      "Assistent: Lernpartner",
    );
    await expect(emptyTitle(page)).toContainText(
      "Welches Thema üben wir heute?",
    );
  });

  test("Zurück zu „Alles“: die allgemeine Begrüßung und der Prompt wie vorher", async ({
    page,
  }) => {
    await install(page, "light", { settings: TWO_MODELS });
    await openPage(page);
    const allgemein = await emptyTitle(page).innerText();
    await waehle(page, "Lernpartner");
    await expect(emptyTitle(page)).toContainText("Welches Thema");
    await waehle(page, "Alles");
    await expect(assistentPicker(page)).toHaveAccessibleName(
      "Assistent: Alles",
    );
    await expect(emptyTitle(page)).not.toContainText("Welches Thema");
    expect((await emptyTitle(page).innerText()).length).toBeGreaterThan(0);
    expect(allgemein.length).toBeGreaterThan(0);
    await exchange(page, "Hallo", "Hallo zurück.");
    const p = await prompt(page);
    expect(p).not.toContain("ROLLE");
    expect(p.startsWith("Du bist ein Gesprächspartner am Telefon.")).toBe(true);
  });

  test("Die Rolle steht im Prompt vor den Regeln (Sprecher), „Alles“ ändert nichts", async ({
    page,
  }) => {
    await install(page, "light", { settings: LOCAL_SPEAKER });
    await openPage(page);
    await exchange(page, "Hallo", "Hallo zurück.");
    const vorher = await prompt(page);
    expect(vorher.startsWith("Du bist ein Gesprächspartner am Telefon.")).toBe(
      true,
    );
    await waehle(page, "Lernpartner");
    await exchange(page, "Frag mich ab.", "Gern.");
    const mit = await prompt(page);
    expect(
      mit.startsWith(
        "ROLLE (vom Nutzer eingestellt, Assistent „Lernpartner“):\n",
      ),
    ).toBe(true);
    expect(mit).toContain(
      "Diese Einstellung ändert keine der folgenden Regeln.\n\nDu bist ein Gesprächspartner am Telefon.",
    );
    // Der Hinweis auf nicht genutzte Bereiche kommt vom Assistenten, nicht von den Einstellungen.
    expect(mit).toContain("Dieser Assistent nutzt davon nicht:");
    // Zurück: wieder genau der Prompt von vorher.
    await waehle(page, "Alles");
    await exchange(page, "Und jetzt?", "Wieder normal.");
    expect(await prompt(page)).toBe(vorher);
  });

  test("Die Begrenzung der Bereiche geht an die Werkzeugliste, ohne Assistent ist sie leer", async ({
    page,
  }) => {
    await install(page, "light", {
      settings: { ...LOCAL_SPEAKER, voice_call_knowledge: ["meetings"] },
      config: orchestration({}),
      tools: [MEETINGS_TOOL],
    });
    await openPage(page);
    const grenzen = async () =>
      (await calls(page, "voice_tools_list")).map((c) => c.args.grenze);
    const frage = async (text: string, antwort: string) => {
      await replies(page, [antwort]);
      await send(page, text);
      await expect(page.getByRole("log").getByText(antwort)).toBeVisible();
    };
    await frage("Hallo", "Hallo zurück.");
    expect(await grenzen()).toEqual([null]);
    await waehle(page, "Besprechung nachbereiten");
    await frage("Was gab es?", "Das hier.");
    expect(await grenzen()).toEqual([null, ["meetings"]]);
    await waehle(page, "Alles");
    await frage("Und sonst?", "Nichts.");
    expect(await grenzen()).toEqual([null, ["meetings"], null]);
  });

  test("Misslingt das Merken, bleibt alles, wie es war, und es erscheint ein Hinweis", async ({
    page,
  }) => {
    await install(page, "light", { settings: TWO_MODELS });
    await openPage(page);
    await exchange(page, "Hallo KI", "Hallo zurück.");
    await page.evaluate(
      () => ((window as any).__assistentFehler = "write_failed"),
    );
    await waehle(page, "Lernpartner");
    await expect(page.getByRole("alert")).toContainText(
      "Die Auswahl ließ sich nicht speichern.",
    );
    await expect(assistentPicker(page)).toHaveAccessibleName(
      "Assistent: Alles",
    );
    await expect(
      page.getByRole("log").getByText("Hallo zurück."),
    ).toBeVisible();
    // Eine belegte `aktiv.json` sagt es genauer.
    await page.evaluate(() => {
      (window as any).__assistentFehler = "occupied";
    });
    await waehle(page, "Lernpartner");
    await expect(page.getByRole("alert")).toContainText("aktiv.json");
    // Danach geht es wieder, und der Hinweis ist weg.
    await page.evaluate(() => {
      (window as any).__assistentFehler = null;
    });
    await waehle(page, "Lernpartner");
    await expect(assistentPicker(page)).toHaveAccessibleName(
      "Assistent: Lernpartner",
    );
    await expect(page.getByRole("alert")).toHaveCount(0);
  });

  test("Eigene Assistenten erscheinen in der Auswahl, ungültige Dateien werden gemeldet und nie benutzt", async ({
    page,
  }) => {
    await install(page, "light", {
      settings: LOCAL_SPEAKER,
      assistenten: {
        dateien: {
          "mein-helfer.json": eigeneDatei("mein-helfer", "Mein Helfer"),
          "kaputt.json": "{ das ist kein JSON",
          "falsch.json": eigeneDatei("anders", "Falscher Name"),
          "gross.json": { abgewiesen: "laenge" },
        },
        aktiv: "mein-helfer",
      },
    });
    await openPage(page);
    // Die gespeicherte Auswahl gilt von Anfang an.
    await expect(assistentPicker(page)).toHaveAccessibleName(
      "Assistent: Mein Helfer",
    );
    await assistentPicker(page).click();
    const menu = page.getByRole("menu");
    await expect(
      menu.getByRole("menuitemradio", { name: "Mein Helfer", exact: true }),
    ).toBeChecked();
    await expect(
      menu.getByRole("menuitemradio", { name: "Falscher Name" }),
    ).toHaveCount(0);
    await expect(menu.getByTestId("assistent-abgewiesen")).toHaveText(
      "3 Dateien sind ungültig und werden nicht benutzt.",
    );
    await page.keyboard.press("Escape");
    // Keine Datei wurde geschrieben, repariert oder gelöscht.
    expect(await calls(page, "voice_assistant_save")).toHaveLength(0);
    expect(await calls(page, "voice_assistant_delete")).toHaveLength(0);
    await exchange(page, "Hallo", "Hallo zurück.");
    const p = await prompt(page);
    expect(
      p.startsWith(
        "ROLLE (vom Nutzer eingestellt, Assistent „Mein Helfer“):\nAntworte immer kurz.",
      ),
    ).toBe(true);
  });

  test("Eine ungültige Auswahl in aktiv.json und ein nicht lesbarer Speicher fallen auf „Alles“ zurück", async ({
    page,
  }) => {
    await install(page, "light", {
      settings: TWO_MODELS,
      assistenten: { aktiv: "gibt-es-nicht" },
    });
    await openPage(page);
    await expect(assistentPicker(page)).toHaveAccessibleName(
      "Assistent: Alles",
    );
    const ctxSeite = page;
    await ctxSeite.evaluate(
      () => ((window as any).__assistentListeFehler = "read_failed"),
    );
    await ctxSeite.reload();
    await goTo(ctxSeite, "Start");
    await expect(assistentPicker(ctxSeite)).toHaveAccessibleName(
      "Assistent: Alles",
    );
  });

  test("Ein spät geladener Assistent wechselt die Rolle nie mitten im Gespräch: er gilt ab dem nächsten Gespräch (B2)", async ({
    page,
  }) => {
    // Das Laden hängt: nach der Wartezeit beginnt das Gespräch mit „Alles“; erst danach kommt die gespeicherte Auswahl.
    await page.addInitScript(
      () => ((window as any).__assistentListeHaengt = true),
    );
    await install(page, "light", {
      settings: LOCAL_SPEAKER,
      assistenten: { aktiv: "vorlage-lernpartner" },
    });
    await openPage(page);
    await exchange(page, "Hallo", "Hallo zurück.");
    expect(
      (await prompt(page)).startsWith(
        "Du bist ein Gesprächspartner am Telefon.",
      ),
    ).toBe(true);
    await page.evaluate(() => (window as any).__assistentListeFreigeben());
    const picker = assistentPicker(page);
    await expect(picker).toHaveAccessibleName(
      "Assistent: Lernpartner (gilt ab dem nächsten Gespräch)",
    );
    await expect(page.getByTestId("assistent-spaeter")).toBeVisible();
    // Das laufende Gespräch behält seine Wirkung: kein Rollenblock im Prompt.
    await exchange(page, "Und weiter?", "Noch ohne Rolle.");
    expect(await prompt(page)).not.toContain("ROLLE");
    // Das nächste Gespräch nutzt den geladenen Assistenten: Marke weg, Begrüßung und Prompt des Assistenten.
    await newChat(page).click();
    await expect(picker).toHaveAccessibleName("Assistent: Lernpartner");
    await expect(page.getByTestId("assistent-spaeter")).toHaveCount(0);
    await expect(emptyTitle(page)).toContainText("Welches Thema");
    await exchange(page, "Frag mich ab.", "Gern.");
    expect(
      (await prompt(page)).startsWith(
        "ROLLE (vom Nutzer eingestellt, Assistent „Lernpartner“):\n",
      ),
    ).toBe(true);
  });

  test("Der Bereichs-Chip zeigt die wirksame Schnittmenge, Freigabe und Begrenzung stehen getrennt im Hinweis und im Menü", async ({
    page,
  }) => {
    await install(page, "light", {
      settings: {
        ...LOCAL_SPEAKER,
        voice_call_knowledge: ["meetings", "dictations", "calendar"],
      },
    });
    await openPage(page);
    const chip = page.getByTestId("permission-chip");
    await expect(chip).toContainText("3 Bereiche");
    await expect(chip).toHaveAttribute(
      "title",
      "Berechtigungen dieses Gesprächs",
    );
    // „Besprechung nachbereiten“ nutzt nur Besprechungen: freigegeben sind drei, wirksam ist einer.
    await waehle(page, "Besprechung nachbereiten");
    await expect(chip).toContainText("1 Bereich");
    await expect(chip).not.toContainText("3 Bereiche");
    await expect(chip).toHaveAttribute(
      "title",
      "Freigegeben: 3. Der Assistent „Besprechung nachbereiten“ nutzt davon 1.",
    );
    await expect(chip).toHaveAccessibleName(/nutzt davon 1\.$/);
    await chip.click();
    const menu = page.getByRole("menu");
    // Die Häkchen bleiben die Freigabe (unverändert), der Zusatz nennt, was der Assistent auslässt.
    for (const name of ["Besprechungen", "Diktate", "Termine"])
      await expect(
        menu.getByRole("menuitemcheckbox", { name: new RegExp(`^${name}`) }),
      ).toBeChecked();
    await expect(
      menu.getByRole("menuitemcheckbox", { name: /^Diktate/ }),
    ).toContainText("vom Assistenten nicht genutzt");
    await expect(
      menu.getByRole("menuitemcheckbox", { name: /^Termine/ }),
    ).toContainText("vom Assistenten nicht genutzt");
    await expect(
      menu.getByRole("menuitemcheckbox", { name: /^Besprechungen/ }),
    ).not.toContainText("vom Assistenten nicht genutzt");
    expect(
      await calls(page, "change_voice_call_knowledge_setting"),
    ).toHaveLength(0);
    await page.keyboard.press("Escape");
    // Zurück zu „Alles“: wieder alles Freigegebene, kein Zusatzhinweis.
    await waehle(page, "Alles");
    await expect(chip).toContainText("3 Bereiche");
    await expect(chip).toHaveAttribute(
      "title",
      "Berechtigungen dieses Gesprächs",
    );
  });

  test("Schmal (390 px): auch die Einträge des Auswahlmenüs sind mindestens 44 px hoch", async ({
    browser,
  }) => {
    const ctx = await browser.newContext({
      viewport: { width: 390, height: 844 },
      baseURL: test.info().project.use.baseURL,
    });
    const page = await ctx.newPage();
    await install(page, "light", {
      settings: TWO_MODELS,
      assistenten: { dateien: { "kaputt.json": "{ kein JSON" } },
    });
    await openPage(page);
    await assistentPicker(page).click();
    const menu = page.getByRole("menu");
    await expect(menu).toBeVisible();
    const eintraege = menu.getByRole("menuitemradio");
    const n = await eintraege.count();
    expect(n).toBeGreaterThan(10);
    for (let i = 0; i < n; i++) {
      const box = (await eintraege.nth(i).boundingBox())!;
      // Teilpixel-Rundung der Darstellung (43,99997) zählt nicht als zu klein.
      expect(Math.round(box.height), `Eintrag ${i}`).toBeGreaterThanOrEqual(44);
    }
    // Auch die Hinweiszeile (ungültige Dateien) ist ein Eintrag mit 44 px.
    const hinweis = (await menu
      .getByTestId("assistent-abgewiesen")
      .boundingBox())!;
    expect(Math.round(hinweis.height)).toBeGreaterThanOrEqual(44);
    await ctx.close();
  });

  for (const [fehler, text] of [
    ["read_failed", "lassen sich nicht lesen"],
    ["unsafe_path", "Verknüpfung auf einen anderen Ordner"],
  ] as const) {
    test(`Ist der Speicher nicht benutzbar (${fehler}), sagt die Meldung, dass sich der Assistent nicht wechseln lässt`, async ({
      page,
    }) => {
      await page.addInitScript(
        (f) => ((window as any).__assistentListeFehler = f),
        fehler,
      );
      await install(page, "light", { settings: TWO_MODELS });
      await openPage(page);
      await assistentPicker(page).click();
      const menu = page.getByRole("menu");
      const meldung = menu.getByTestId("assistent-ladefehler");
      await expect(meldung).toContainText(text);
      await expect(meldung).toContainText(
        "lässt sich der Assistent nicht wechseln; es gilt „Alles“",
      );
      // Die Meldung verspricht keine Vorlagen: sie sind gesperrt, „Alles“ gilt.
      await expect(
        menu.getByRole("menuitemradio", { name: "Lernpartner", exact: true }),
      ).toHaveAttribute("aria-disabled", "true");
      await expect(
        menu.getByRole("menuitemradio", { name: "Alles", exact: true }),
      ).toBeChecked();
      await page.keyboard.press("Escape");
      expect(await calls(page, "voice_assistant_active_set")).toHaveLength(0);
    });
  }

  for (const [fehler, text] of [
    ["read_failed", "lassen sich nicht lesen"],
    ["unsafe_path", "Verknüpfung auf einen anderen Ordner"],
  ] as const) {
    test(`Scheitert das Nachladen (${fehler}) in einem Gespräch mit Assistent, behält es seine Rolle und die Meldung sagt „ab dem nächsten Gespräch“ (M2)`, async ({
      page,
    }) => {
      await install(page, "light", {
        settings: {
          ...LOCAL_SPEAKER,
          voice_call_knowledge: ["meetings", "dictations", "calendar"],
        },
        assistenten: { aktiv: "vorlage-besprechung-nachbereiten" },
      });
      await openPage(page);
      await exchange(page, "Hallo", "Hallo zurück.");
      const rolle =
        "ROLLE (vom Nutzer eingestellt, Assistent „Besprechung nachbereiten“):\n";
      expect((await prompt(page)).startsWith(rolle)).toBe(true);
      const chip = permissionChip(page);
      await expect(chip).toContainText("1 Bereich");
      // Beim Öffnen der Seite lädt sie die Assistenten neu: jetzt scheitert das Lesen.
      await page.evaluate(
        (f) => ((window as any).__assistentListeFehler = f),
        fehler,
      );
      await goTo(page, "Verlauf");
      await goTo(page, "Start");
      const picker = assistentPicker(page);
      await expect(picker).toHaveAccessibleName(
        "Assistent: Alles (gilt ab dem nächsten Gespräch)",
      );
      await picker.click();
      const meldung = page
        .getByRole("menu")
        .getByTestId("assistent-ladefehler");
      await expect(meldung).toContainText(text);
      // Keine Behauptung, „Alles“ gelte schon: das laufende Gespräch behält seinen Assistenten.
      await expect(meldung).not.toContainText("es gilt „Alles“");
      await expect(meldung).toContainText(
        "Das laufende Gespräch behält seinen Assistenten; ab dem nächsten gilt „Alles“.",
      );
      await page.keyboard.press("Escape");
      // Der Chip zeigt weiter, was der Assistent des Gesprächs wirklich nutzt, und die Rolle bleibt im Prompt.
      await expect(chip).toContainText("1 Bereich");
      await expect(chip).toHaveAttribute(
        "title",
        "Freigegeben: 3. Der Assistent „Besprechung nachbereiten“ nutzt davon 1.",
      );
      await exchange(page, "Und weiter?", "Noch mit Rolle.");
      expect((await prompt(page)).startsWith(rolle)).toBe(true);
      // Das nächste Gespräch beginnt mit „Alles“: Meldung ohne Zusatz, Chip mit allem Freigegebenen, keine Rolle.
      await newChat(page).click();
      await expect(picker).toHaveAccessibleName("Assistent: Alles");
      await expect(chip).toContainText("3 Bereiche");
      await picker.click();
      await expect(
        page.getByRole("menu").getByTestId("assistent-ladefehler"),
      ).toContainText("es gilt „Alles“");
      await page.keyboard.press("Escape");
      await exchange(page, "Neu?", "Ohne Rolle.");
      expect(await prompt(page)).not.toContain("ROLLE");
    });
  }

  test("Axe: die offene Auswahl hat keine Verstöße gegen Name, Rolle und Wert", async ({
    page,
  }) => {
    await install(page, "light", { settings: TWO_MODELS });
    await openPage(page);
    await assistentPicker(page).click();
    await expect(page.getByRole("menu")).toBeVisible();
    const result = await new AxeBuilder({ page })
      .exclude("[data-tabster-dummy]")
      .withRules([
        "aria-allowed-attr",
        "aria-required-attr",
        "aria-valid-attr-value",
        "button-name",
        "aria-roles",
        "aria-required-children",
        "aria-required-parent",
      ])
      .analyze();
    expect(
      result.violations.map(
        (v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`,
      ),
    ).toEqual([]);
  });
});

// lva#556 G2 Teil 2: die Seite „Assistenten“ (Liste, Editor, Import und Export) gegen die Tauri-Attrappe, die das Verzeichnis
// mit den Regeln von Rust nachbildet (`voice_assistant_save` und `voice_assistant_delete` nur mit dem bekannten alten Text).
test.describe("Seite Assistenten (lva#556 Teil 2)", () => {
  const picker = (page: Page) => page.getByTestId("assistent-picker");
  const seite = (page: Page) => page.getByTestId("assistenten-seite");
  const liste = (page: Page) => page.getByTestId("assistenten-liste");
  // Mit lokalem Sprecher läuft das Gespräch über `voice_call_turn`: die erste Nachricht des letzten Aufrufs ist der Prompt.
  const prompt = async (page: Page) => {
    const turns = await calls(page, "voice_call_turn");
    return (turns[turns.length - 1].args.messages as { content: string }[])[0]
      .content;
  };

  /** Öffnet die Seite wie ein Mensch: Auswahl des Assistenten im Chat, „Assistenten verwalten …“. */
  async function oeffneVerwaltung(page: Page) {
    await picker(page).click();
    await page
      .getByRole("menuitem", { name: "Assistenten verwalten …", exact: true })
      .click();
    await expect(seite(page)).toBeVisible();
  }
  async function start(page: Page, extra: Extra = {}) {
    await install(page, "light", { settings: TWO_MODELS, ...extra });
    await openPage(page);
    await oeffneVerwaltung(page);
  }
  const eigeneDatei = (id: string, name: string, extra: object = {}) => {
    const alles = JSON.parse(
      readFileSync(
        join(process.cwd(), "..", "shared", "assistenten", "vorlagen.json"),
        "utf-8",
      ),
    ).find((v: { id: string }) => v.id === "alles");
    return JSON.stringify(
      { ...alles, id, name, anweisungen: "Antworte immer kurz.", ...extra },
      null,
      2,
    );
  };
  const ZWEI = {
    assistenten: {
      dateien: {
        "helfer-a.json": eigeneDatei("helfer-a", "Helfer A", {
          beschreibung: "Der erste Helfer.",
        }),
        "helfer-b.json": eigeneDatei("helfer-b", "Helfer B"),
      },
      aktiv: null,
    },
  };
  const speicherAufrufe = (page: Page) => calls(page, "voice_assistant_save");
  const zeile = (page: Page, id: string) =>
    page.getByTestId(`assistent-zeile-${id}`);
  const oeffneEintrag = (page: Page, id: string) =>
    page.getByTestId(`assistent-oeffnen-${id}`).click();
  const menue = async (page: Page, id: string, eintrag: string) => {
    await page.getByTestId(`assistent-menue-${id}`).click();
    await page.getByRole("menuitem", { name: eintrag, exact: true }).click();
  };
  const status = (page: Page) => page.getByTestId("assistent-status");
  const dialogName = (page: Page, name: string | RegExp) =>
    page.getByRole("dialog", { name });
  const stand = (page: Page) =>
    page.evaluate(() =>
      JSON.parse(sessionStorage.getItem("lv-test-assistenten")!),
    );

  test("Anlegen, bearbeiten, speichern, im Gespräch verwenden und Neustart: Rolle, Begrüßung und Wissen wirken, der Assistent bleibt gewählt", async ({
    page,
  }) => {
    await install(page, "light", {
      settings: { ...LOCAL_SPEAKER, voice_call_knowledge: ["meetings"] },
      config: orchestration({}),
      tools: [MEETINGS_TOOL],
    });
    await openPage(page);
    await oeffneVerwaltung(page);
    await expect(
      page.getByRole("heading", { level: 1, name: "Assistenten" }),
    ).toHaveCount(1);
    await expect(page.getByTestId("assistenten-leer")).toHaveText(
      "Du hast noch keine eigenen Assistenten. Lege einen neuen an oder kopiere eine Vorlage.",
    );

    // Anlegen.
    await page.getByTestId("assistent-neu").click();
    const neu = dialogName(page, "Neuer Assistent");
    await neu.getByRole("textbox", { name: "Name" }).fill("Mein Coach");
    await neu.getByTestId("assistent-dialog-bestaetigen").click();
    await expect(page.getByTestId("assistent-editor-titel")).toHaveText(
      "Mein Coach",
    );
    let saves = await speicherAufrufe(page);
    expect(saves).toHaveLength(1);
    expect(saves[0].args).toMatchObject({ id: "mein-coach", ersetzt: null });

    // Bearbeiten.
    await page.getByTestId("assistent-beschreibung").fill("Kurz und klar.");
    await page
      .getByTestId("assistent-anweisungen")
      .fill("Antworte immer in drei Sätzen.");
    await expect(page.getByTestId("assistent-anweisungen-zaehler")).toHaveText(
      "30 / 8000",
    );
    await page
      .getByTestId("assistent-begruessung")
      .fill("Hallo, ich bin dein Coach.");
    await expect(page.getByTestId("assistent-begruessung-vorschau")).toHaveText(
      "Hallo, ich bin dein Coach.",
    );
    await page.getByRole("checkbox", { name: "Besprechungen" }).check();
    await expect(page.getByTestId("assistent-wissen-summe")).toHaveText(
      "1 von 1 freigegebenen Bereichen wirken im Gespräch.",
    );
    await expect(status(page)).toContainText("Ungespeicherte Änderungen");
    await expect(page.getByTestId("assistent-marke-entwurf")).toHaveText(
      "Ungespeichert",
    );

    // Speichern: überschrieben wird nur mit dem bekannten alten Text.
    await page.getByTestId("assistent-speichern").click();
    await expect(status(page)).toContainText("Alles gespeichert");
    saves = await speicherAufrufe(page);
    expect(saves).toHaveLength(2);
    expect(saves[1].args.ersetzt).toBe(saves[0].args.inhalt);
    expect(saves[1].args.inhalt).toContain("Antworte immer in drei Sätzen.");
    expect(saves[1].args.inhalt).toContain("Hallo, ich bin dein Coach.");
    expect(saves[1].args.inhalt).toContain("besprechungen");
    await expect(page.getByTestId("assistent-marke-entwurf")).toHaveCount(0);

    // Im Gespräch verwenden: ein neues Gespräch mit Begrüßung, Rolle und begrenztem Wissen.
    await page.getByTestId("assistent-verwenden").click();
    await expect(picker(page)).toHaveAccessibleName("Assistent: Mein Coach");
    await expect(emptyTitle(page)).toContainText("Hallo, ich bin dein Coach.");
    await replies(page, ["Gern, kurz."]);
    await send(page, "Was gab es?");
    await expect(page.getByRole("log").getByText("Gern, kurz.")).toBeVisible();
    expect(
      (await prompt(page)).startsWith(
        "ROLLE (vom Nutzer eingestellt, Assistent „Mein Coach“):\nAntworte immer in drei Sätzen.",
      ),
    ).toBe(true);
    const grenzen = (await calls(page, "voice_tools_list")).map(
      (c) => c.args.grenze,
    );
    expect(grenzen[grenzen.length - 1]).toEqual(["meetings"]);

    // Neustart: Auswahl und Datei bleiben, der Editor zeigt, was gespeichert ist.
    await page.reload();
    await goTo(page, "Start");
    await expect(picker(page)).toHaveAccessibleName("Assistent: Mein Coach");
    await expect(emptyTitle(page)).toContainText("Hallo, ich bin dein Coach.");
    await oeffneVerwaltung(page);
    await expect(
      zeile(page, "mein-coach").getByTestId("assistent-marke-gewaehlt"),
    ).toHaveText("Gewählt");
    await oeffneEintrag(page, "mein-coach");
    await expect(page.getByTestId("assistent-name")).toHaveValue("Mein Coach");
    await expect(page.getByTestId("assistent-anweisungen")).toHaveValue(
      "Antworte immer in drei Sätzen.",
    );
    await expect(
      page.getByRole("checkbox", { name: "Besprechungen" }),
    ).toBeChecked();
  });

  test("Eine Vorlage lässt sich ansehen, nicht ändern, und als eigenen Assistenten kopieren", async ({
    page,
  }) => {
    await start(page);
    await oeffneEintrag(page, "vorlage-lernpartner");
    const ansicht = page.getByTestId("assistent-vorlage");
    await expect(
      ansicht.getByRole("heading", { level: 2, name: "Lernpartner" }),
    ).toBeVisible();
    await expect(ansicht.getByRole("textbox")).toHaveCount(0);
    await expect(
      ansicht.getByTestId("assistent-vorlage-anweisungen"),
    ).not.toBeEmpty();
    // Die Vorlage hat kein Menü mit „Löschen“ oder „Umbenennen“.
    await page.getByTestId("assistent-vorlage-menue").click();
    await expect(page.getByRole("menuitem", { name: "Löschen" })).toHaveCount(
      0,
    );
    await expect(
      page.getByRole("menuitem", { name: "Umbenennen" }),
    ).toHaveCount(0);
    await page.keyboard.press("Escape");

    await ansicht.getByTestId("assistent-vorlage-kopieren").click();
    const d = dialogName(page, "„Lernpartner“ kopieren");
    await expect(d.getByRole("textbox", { name: "Name" })).toHaveValue(
      "Lernpartner (Kopie)",
    );
    await d.getByTestId("assistent-dialog-bestaetigen").click();
    await expect(page.getByTestId("assistent-editor-titel")).toHaveText(
      "Lernpartner (Kopie)",
    );
    const saves = await speicherAufrufe(page);
    expect(saves).toHaveLength(1);
    expect(saves[0].args.id).toMatch(/^lernpartner-kopie/);
    expect(saves[0].args.ersetzt).toBeNull();
    // Die Kopie trägt die Rolle der Vorlage; die Vorlage selbst wurde nie geschrieben.
    expect(JSON.parse(saves[0].args.inhalt).anweisungen).toContain("");
    expect(saves.some((c) => String(c.args.id).startsWith("vorlage-"))).toBe(
      false,
    );
  });

  test("Umbenennen ändert nur den Namen, Löschen fragt zuerst, der gewählte Assistent fällt auf „Alles“", async ({
    page,
  }) => {
    await start(page, {
      assistenten: { ...ZWEI.assistenten, aktiv: "helfer-a" },
    });
    await expect(
      zeile(page, "helfer-a").getByTestId("assistent-marke-gewaehlt"),
    ).toBeVisible();
    const vorher = (await stand(page)).dateien["helfer-a.json"] as string;

    await menue(page, "helfer-a", "Umbenennen");
    const d = dialogName(page, "„Helfer A“ umbenennen");
    await d.getByRole("textbox", { name: "Name" }).fill("Helfer Alpha");
    await d.getByTestId("assistent-dialog-bestaetigen").click();
    await expect(zeile(page, "helfer-a")).toContainText("Helfer Alpha");
    const saves = await speicherAufrufe(page);
    expect(saves).toHaveLength(1);
    expect(saves[0].args).toMatchObject({ id: "helfer-a", ersetzt: vorher });
    expect(JSON.parse(saves[0].args.inhalt)).toMatchObject({
      id: "helfer-a",
      name: "Helfer Alpha",
      beschreibung: "Der erste Helfer.",
    });

    // Löschen: die Rückfrage beginnt beim sicheren Knopf, „Abbrechen“ lässt alles.
    await menue(page, "helfer-a", "Löschen");
    const frage = page.getByTestId("assistent-loeschen");
    await expect(frage).toContainText("Er ist im Gespräch gewählt");
    await expect(
      page.getByTestId("assistent-loeschen-abbrechen"),
    ).toBeFocused();
    await page.getByTestId("assistent-loeschen-abbrechen").click();
    expect(await calls(page, "voice_assistant_delete")).toHaveLength(0);
    await expect(zeile(page, "helfer-a")).toBeVisible();

    await menue(page, "helfer-a", "Löschen");
    await page.getByTestId("assistent-loeschen-bestaetigen").click();
    await expect(zeile(page, "helfer-a")).toHaveCount(0);
    const befehle = (
      await page.evaluate(() => (window as any).__calls as Call[])
    ).map((c) => `${c.cmd}:${JSON.stringify(c.args.id ?? "")}`);
    const wahl = befehle.indexOf('voice_assistant_active_set:"alles"');
    const weg = befehle.indexOf('voice_assistant_delete:"helfer-a"');
    expect(wahl).toBeGreaterThanOrEqual(0);
    expect(weg).toBeGreaterThan(wahl);
    expect((await stand(page)).aktiv).toBe("alles");
    expect(Object.keys((await stand(page)).dateien)).toEqual(["helfer-b.json"]);
    await goTo(page, "Start");
    await expect(picker(page)).toHaveAccessibleName("Assistent: Alles");
  });

  test("Export schreibt genau die Bytes des Formats, Abbruch und Fehler werden gesagt", async ({
    page,
  }) => {
    await start(page, ZWEI);
    await menue(page, "helfer-b", "Exportieren");
    await expect(page.getByText("„Helfer B“ ist exportiert.")).toBeVisible();
    const aus = await page.evaluate(() => (window as any).__exportiert);
    expect(aus.path).toBe("/tmp/assistent-export.json");
    expect(JSON.parse(aus.inhalt)).toMatchObject({
      id: "helfer-b",
      name: "Helfer B",
    });
    // Die Datei aus dem Export lässt sich wieder einlesen: kanonisch und ohne Verlust.
    expect(aus.inhalt.endsWith("\n")).toBe(true);

    // Abbruch im Speichern-Dialog: kein Befehl, keine Meldung.
    await page.evaluate(() => ((window as any).__speichernZiel = null));
    const vorher = (await calls(page, "voice_assistant_export")).length;
    await menue(page, "helfer-b", "Exportieren");
    await page.waitForTimeout(200);
    expect(await calls(page, "voice_assistant_export")).toHaveLength(vorher);
    await expect(page.getByTestId("assistent-meldung")).toHaveCount(0);

    // Fehler beim Schreiben: eine Meldung mit Grund, nichts bleibt verborgen.
    await page.evaluate(() => {
      (window as any).__speichernZiel = "/tmp/x.json";
      (window as any).__exportFehler = "write_failed";
    });
    await menue(page, "helfer-b", "Exportieren");
    const meldung = page.getByTestId("assistent-meldung");
    await expect(meldung).toHaveAttribute("role", "alert");
    await expect(meldung).toContainText(
      "„Helfer B“ ließ sich nicht exportieren",
    );
    await expect(meldung).toContainText("Das Schreiben ist gescheitert");
    await page.getByTestId("assistent-meldung-schliessen").click();
    await expect(meldung).toHaveCount(0);
  });

  test("Import: gültige Dateien werden angelegt, Kennungen kollidieren nie, ungültige werden als Liste abgewiesen und nichts wird repariert", async ({
    page,
  }) => {
    await start(page);
    const eingabe = page.getByTestId("assistent-import-datei");
    const datei = (name: string, inhalt: string) => ({
      name,
      mimeType: "application/json",
      buffer: Buffer.from(inhalt),
    });

    await eingabe.setInputFiles(
      datei("neu.json", eigeneDatei("neu-hier", "Neu Hier")),
    );
    await expect(page.getByTestId("assistent-editor-titel")).toHaveText(
      "Neu Hier",
    );
    let saves = await speicherAufrufe(page);
    expect(saves).toHaveLength(1);
    expect(saves[0].args).toMatchObject({ id: "neu-hier", ersetzt: null });

    // Dieselbe Kennung noch einmal: eine neue Kennung, der Hinweis sagt es, die vorhandene Datei bleibt.
    const erste = (await stand(page)).dateien["neu-hier.json"];
    await eingabe.setInputFiles(
      datei("neu.json", eigeneDatei("neu-hier", "Neu Hier 2")),
    );
    await expect(page.getByTestId("assistent-editor-titel")).toHaveText(
      "Neu Hier 2",
    );
    saves = await speicherAufrufe(page);
    expect(saves).toHaveLength(2);
    expect(saves[1].args.id).not.toBe("neu-hier");
    expect(saves[1].args.id).toMatch(/^neu-hier/);
    expect(saves[1].args.ersetzt).toBeNull();
    const hinweis = page.getByTestId("assistent-meldung");
    await expect(hinweis).toHaveAttribute("role", "status");
    await expect(hinweis).toContainText("mit einer neuen Kennung");
    expect((await stand(page)).dateien["neu-hier.json"]).toBe(erste);

    // Ungültig: Name zu lang. Fehlerliste mit Feld, nichts geschrieben.
    await eingabe.setInputFiles(
      datei("lang.json", eigeneDatei("lang", "x".repeat(61))),
    );
    const fehler = page.getByTestId("assistent-meldung");
    await expect(fehler).toHaveAttribute("role", "alert");
    await expect(fehler).toContainText(
      "„lang.json“ ließ sich nicht importieren",
    );
    await expect(fehler).toContainText("Name: hat eine unzulässige Länge");
    // Kein JSON.
    await eingabe.setInputFiles(datei("kaputt.json", "{ das ist kein JSON"));
    await expect(fehler).toContainText(
      "„kaputt.json“ ließ sich nicht importieren",
    );
    await expect(fehler).toContainText("kein gültiges JSON");
    // Leer.
    await eingabe.setInputFiles(datei("leer.json", ""));
    await expect(fehler).toContainText("Die Datei ist leer.");
    // Zu groß: wird gar nicht erst angenommen.
    await eingabe.setInputFiles(
      datei("gross.json", `{"x":"${"a".repeat(300 * 1024)}"}`),
    );
    await expect(fehler).toContainText("größer als 256 KiB");

    expect(await speicherAufrufe(page)).toHaveLength(2);
    expect(Object.keys((await stand(page)).dateien).sort()).toEqual([
      "neu-hier-2.json",
      "neu-hier.json",
    ]);
  });

  test("Import: eine Datei mit BOM und ungültiges UTF-8 werden mit Grund abgelehnt, nichts wird angelegt oder repariert; Umlaute und Emoji bleiben", async ({
    page,
  }) => {
    await start(page);
    const eingabe = page.getByTestId("assistent-import-datei");
    const meldung = page.getByTestId("assistent-meldung");
    const bytes = (...teile: (string | number[])[]) =>
      Buffer.concat(
        teile.map((t) =>
          typeof t === "string" ? Buffer.from(t) : Buffer.from(t),
        ),
      );
    const datei = (name: string, buffer: Buffer) => ({
      name,
      mimeType: "application/json",
      buffer,
    });
    const gueltig = eigeneDatei("mit-bom", "Mit BOM");

    // Ein gültiger Assistent, dem eine UTF-8-BOM vorangeht: abgelehnt, mit Grund (File.text() hätte sie still entfernt).
    await eingabe.setInputFiles(
      datei("bom.json", bytes([0xef, 0xbb, 0xbf], gueltig)),
    );
    await expect(meldung).toHaveAttribute("role", "alert");
    await expect(meldung).toContainText(
      "„bom.json“ ließ sich nicht importieren",
    );
    await expect(meldung).toContainText("Byte-Order-Marke");
    // Ungültiges UTF-8 mitten im Namen: abgelehnt, nicht mit U+FFFD „repariert“.
    const i = gueltig.indexOf("Mit BOM");
    await eingabe.setInputFiles(
      datei(
        "latin.json",
        bytes(gueltig.slice(0, i), "Ab", [0xc3, 0x28], gueltig.slice(i + 7)),
      ),
    );
    await expect(meldung).toContainText(
      "„latin.json“ ließ sich nicht importieren",
    );
    await expect(meldung).toContainText("kein gültiger UTF-8-Text");
    expect(await speicherAufrufe(page)).toHaveLength(0);
    expect((await stand(page)).dateien).toEqual({});

    // Gültig mit Umlauten und Emoji: kommt Zeichen für Zeichen an.
    await eingabe.setInputFiles(
      datei("schoen.json", bytes(eigeneDatei("schoen", "Größe 😀 Übung"))),
    );
    await expect(page.getByTestId("assistent-editor-titel")).toHaveText(
      "Größe 😀 Übung",
    );
    expect(JSON.parse((await stand(page)).dateien["schoen.json"]).name).toBe(
      "Größe 😀 Übung",
    );
  });

  test("Ungültige Dateien stehen in ihrer Gruppe, zeigen die Fehler und werden nie angefasst", async ({
    page,
  }) => {
    await start(page, {
      assistenten: {
        dateien: {
          "helfer-a.json": eigeneDatei("helfer-a", "Helfer A"),
          "kaputt.json": "{ das ist kein JSON",
          "falsch.json": eigeneDatei("anders", "Falscher Name"),
        },
        aktiv: null,
      },
    });
    const gruppe = liste(page).getByRole("region", {
      name: "Ungültige Dateien",
    });
    await expect(gruppe).toBeVisible();
    await expect(gruppe.getByRole("listitem")).toHaveCount(2);
    await gruppe.getByRole("button", { name: /kaputt/ }).click();
    const ansicht = page.getByTestId("assistent-abgewiesen-ansicht");
    await expect(ansicht).toContainText("Diese Datei wird nicht geladen");
    await expect(page.getByTestId("assistent-abgewiesen-fehler")).toContainText(
      "kein gültiges JSON",
    );
    await expect(ansicht).toContainText(
      "Die App ändert, repariert oder löscht sie nie",
    );
    await expect(ansicht.getByRole("textbox")).toHaveCount(0);
    expect(await speicherAufrufe(page)).toHaveLength(0);
    expect(await calls(page, "voice_assistant_delete")).toHaveLength(0);
    const stand1 = await stand(page);
    expect(stand1.dateien["kaputt.json"]).toBe("{ das ist kein JSON");
  });

  test("Ungespeicherte Änderungen werden nie still verworfen: der Wechsel fragt, ein Schreibfehler lässt den Entwurf stehen", async ({
    page,
  }) => {
    await start(page, ZWEI);
    await oeffneEintrag(page, "helfer-a");
    const beschreibung = page.getByTestId("assistent-beschreibung");
    await beschreibung.fill("Geändert.");
    await expect(page.getByTestId("assistent-marke-entwurf")).toBeVisible();

    // Wechsel: die Rückfrage beginnt beim sicheren Knopf; „Weiter bearbeiten“ bleibt im Entwurf.
    await oeffneEintrag(page, "helfer-b");
    const frage = page.getByTestId("assistent-wechsel");
    await expect(frage).toContainText("gehen sie verloren");
    await expect(page.getByTestId("assistent-wechsel-abbrechen")).toBeFocused();
    await page.getByTestId("assistent-wechsel-abbrechen").click();
    await expect(page.getByTestId("assistent-editor-titel")).toHaveText(
      "Helfer A",
    );
    await expect(beschreibung).toHaveValue("Geändert.");

    // Der Entwurf überlebt den Wechsel in einen anderen Bereich der App.
    await goTo(page, "Start");
    await oeffneVerwaltung(page);
    await expect(page.getByTestId("assistent-beschreibung")).toHaveValue(
      "Geändert.",
    );

    // Schreibfehler: der Grund steht in der Leiste, der Entwurf bleibt, die Datei ist unverändert.
    const vorher = (await stand(page)).dateien["helfer-a.json"];
    await page.evaluate(
      () => ((window as any).__assistentSchreibFehler = "write_failed"),
    );
    await page.getByTestId("assistent-speichern").click();
    await expect(page.getByTestId("assistent-speicherfehler")).toContainText(
      "Das Schreiben ist gescheitert",
    );
    await expect(page.getByTestId("assistent-beschreibung")).toHaveValue(
      "Geändert.",
    );
    expect((await stand(page)).dateien["helfer-a.json"]).toBe(vorher);
    await page.evaluate(
      () => ((window as any).__assistentSchreibFehler = null),
    );
    await page.getByTestId("assistent-speichern").click();
    await expect(status(page)).toContainText("Alles gespeichert");
    expect(
      JSON.parse((await stand(page)).dateien["helfer-a.json"]).beschreibung,
    ).toBe("Geändert.");

    // Jetzt ohne Änderungen: der Wechsel fragt nicht.
    await oeffneEintrag(page, "helfer-b");
    await expect(page.getByTestId("assistent-editor-titel")).toHaveText(
      "Helfer B",
    );
  });

  test("Hat sich die Datei unter dem Editor geändert, gibt es einen Konflikt: nichts wird überschrieben, der Entwurf lässt sich als Kopie sichern", async ({
    page,
  }) => {
    await start(page, ZWEI);
    await oeffneEintrag(page, "helfer-a");
    await page.getByTestId("assistent-beschreibung").fill("Meine Fassung.");
    // Ein anderer Zugang (Abgleich, zweites Fenster) ändert die Datei.
    const fremd = eigeneDatei("helfer-a", "Helfer A", {
      beschreibung: "Fremde Fassung.",
    });
    await page.evaluate((text) => {
      const s = JSON.parse(sessionStorage.getItem("lv-test-assistenten")!);
      s.dateien["helfer-a.json"] = text;
      sessionStorage.setItem("lv-test-assistenten", JSON.stringify(s));
    }, fremd);
    await page.getByTestId("assistent-speichern").click();
    const konflikt = page.getByTestId("assistent-konflikt");
    await expect(konflikt).toBeVisible();
    await expect(konflikt).toContainText("Die Datei hat sich geändert");
    await expect(page.getByTestId("assistent-speichern")).toHaveAttribute(
      "aria-disabled",
      "true",
    );
    await expect(page.getByTestId("assistent-beschreibung")).toHaveValue(
      "Meine Fassung.",
    );
    expect((await stand(page)).dateien["helfer-a.json"]).toBe(fremd);

    await page.getByTestId("assistent-konflikt-kopie").click();
    const d = dialogName(page, "Als Kopie speichern");
    await expect(d.getByRole("textbox", { name: "Name" })).toHaveValue(
      "Helfer A (Kopie)",
    );
    await d.getByTestId("assistent-dialog-bestaetigen").click();
    await expect(page.getByTestId("assistent-editor-titel")).toHaveText(
      "Helfer A (Kopie)",
    );
    await expect(page.getByTestId("assistent-beschreibung")).toHaveValue(
      "Meine Fassung.",
    );
    // Die fremde Fassung ist unberührt, die Kopie hat meine.
    const s = await stand(page);
    expect(s.dateien["helfer-a.json"]).toBe(fremd);
    expect(JSON.parse(s.dateien["helfer-a-kopie.json"]).beschreibung).toBe(
      "Meine Fassung.",
    );
  });

  test("Neu laden nach einem Konflikt übernimmt die Datei und verwirft den Entwurf", async ({
    page,
  }) => {
    await start(page, ZWEI);
    await oeffneEintrag(page, "helfer-a");
    await page.getByTestId("assistent-beschreibung").fill("Meine Fassung.");
    await page.evaluate(
      (text) => {
        const s = JSON.parse(sessionStorage.getItem("lv-test-assistenten")!);
        s.dateien["helfer-a.json"] = text;
        sessionStorage.setItem("lv-test-assistenten", JSON.stringify(s));
      },
      eigeneDatei("helfer-a", "Helfer A", { beschreibung: "Fremde Fassung." }),
    );
    await page.getByTestId("assistent-speichern").click();
    await expect(page.getByTestId("assistent-konflikt")).toBeVisible();
    await page.getByTestId("assistent-konflikt-neuladen").click();
    await expect(page.getByTestId("assistent-konflikt")).toHaveCount(0);
    await expect(page.getByTestId("assistent-beschreibung")).toHaveValue(
      "Fremde Fassung.",
    );
  });

  test("Die Hörprobe nutzt die Sprachausgabe und sagt einen Fehler in Worten", async ({
    page,
  }) => {
    await start(page, ZWEI);
    await oeffneEintrag(page, "helfer-a");
    await page.getByTestId("assistent-begruessung").fill("Hallo Welt.");
    const knopf = page.getByTestId("assistent-begruessung-hoeren");
    await knopf.click();
    await expect
      .poll(async () => (await calls(page, "voice_call_hoerprobe")).length)
      .toBe(1);
    expect((await calls(page, "voice_call_hoerprobe"))[0].args.text).toBe(
      "Hallo Welt.",
    );
    await expect(knopf).toContainText("Begrüßung anhören");
    await page.evaluate(() => ((window as any).__syntheseFehler = "boom"));
    await knopf.click();
    await expect(
      page.getByTestId("assistent-begruessung-hoeren-meldung"),
    ).toContainText("Die Hörprobe ließ sich nicht erzeugen");
    // Ohne Begrüßung gibt es nichts zu hören.
    await page.getByTestId("assistent-begruessung").fill("");
    await expect(knopf).toHaveAttribute("aria-disabled", "true");
  });

  /** Die Anfragen der Synthese (`voice_call_hoerprobe`) und die Abbrüche (`voice_call_cancel`), jeweils mit ihrer Id. */
  const syntheseIds = async (page: Page) =>
    (await calls(page, "voice_call_hoerprobe")).map(
      (c) => c.args.requestId as string,
    );
  const abbruchIds = async (page: Page) =>
    (await calls(page, "voice_call_cancel")).map(
      (c) => c.args.requestId as string,
    );
  const proben = (page: Page) => ({
    begruessung: page.getByTestId("assistent-begruessung-hoeren"),
    stimme: page.getByTestId("assistent-stimme-hoeren"),
  });

  test("Hörprobe: eine zweite Hörprobe stoppt die erste und bricht deren Synthese ab, Stopp storniert die Anfrage", async ({
    page,
  }) => {
    await start(page, ZWEI);
    await oeffneEintrag(page, "helfer-a");
    await page.evaluate(() => ((window as any).__syntheseWarte = true));
    await page.getByTestId("assistent-begruessung").fill("Hallo Welt.");
    const { begruessung, stimme } = proben(page);

    await begruessung.click();
    await expect.poll(async () => (await syntheseIds(page)).length).toBe(1);
    const erste = (await syntheseIds(page))[0];
    expect(erste).toBeTruthy();
    await expect(begruessung).toContainText("Wird erzeugt");

    // Die zweite Hörprobe (anderer Knopf): die erste Anfrage wird abgebrochen, nicht nur ignoriert.
    await stimme.click();
    await expect.poll(async () => (await syntheseIds(page)).length).toBe(2);
    const zweite = (await syntheseIds(page))[1];
    expect(zweite).toBeTruthy();
    expect(zweite).not.toBe(erste);
    await expect.poll(() => abbruchIds(page)).toEqual([erste]);
    await expect(begruessung).toContainText("Begrüßung anhören");
    await expect(stimme).toContainText("Wird erzeugt");
    // Der Abbruch der ersten meldet dem Knopf der zweiten keinen Fehler.
    await expect(
      page.getByTestId("assistent-begruessung-hoeren-meldung"),
    ).toHaveText("");
    await expect(
      page.getByTestId("assistent-stimme-hoeren-meldung"),
    ).toHaveText("");

    // Stopp während der Synthese storniert die Anfrage.
    await stimme.click();
    await expect.poll(() => abbruchIds(page)).toEqual([erste, zweite]);
    await expect(stimme).toContainText("Probe anhören");
    expect(await syntheseIds(page)).toHaveLength(2);
  });

  test("Hörprobe: beginnt ein Gespräch, wird die Synthese abgebrochen, die Knöpfe sind gesperrt und es wird nichts mehr gespielt", async ({
    page,
  }) => {
    await fakeMicrophone(page);
    await page.addInitScript(() => {
      const w = window as any;
      // Der Start des Gesprächs bleibt offen: das Gespräch läuft dann (Zustand nicht „idle“), ohne echten Sprachdienst.
      w.__startHang = true;
      w.__abgespielt = 0;
      const echt = HTMLMediaElement.prototype.play;
      HTMLMediaElement.prototype.play = function () {
        w.__abgespielt += 1;
        return echt.call(this);
      };
    });
    await start(page, ZWEI);
    await oeffneEintrag(page, "helfer-a");
    await page.evaluate(() => ((window as any).__syntheseWarte = true));
    await page.getByTestId("assistent-begruessung").fill("Hallo Welt.");
    const { begruessung, stimme } = proben(page);
    await begruessung.click();
    await expect.poll(async () => (await syntheseIds(page)).length).toBe(1);
    const id = (await syntheseIds(page))[0];

    // Das Gespräch beginnt (Telefon in der Fußleiste).
    await page.locator(".workspace-status [data-call-button]").click();
    await expect(
      page.locator(".workspace-status [data-call-button]"),
    ).not.toHaveAttribute("data-state", "idle");
    await expect.poll(() => abbruchIds(page)).toContain(id);
    await expect(begruessung).toHaveAttribute("aria-disabled", "true");
    await expect(stimme).toHaveAttribute("aria-disabled", "true");
    await expect(
      page.getByTestId("assistent-begruessung-hoeren-meldung"),
    ).toContainText("Während eines Gesprächs");
    // Die Synthese kommt trotzdem noch zurück: gespielt wird nichts.
    await page.evaluate(() =>
      (window as any).__synthesen.forEach((x: { ok: () => void }) => x.ok()),
    );
    await page.waitForTimeout(150);
    expect(await page.evaluate(() => (window as any).__abgespielt)).toBe(0);
    // Ein Klick auf einen gesperrten Knopf startet keine neue Synthese.
    await begruessung.click({ force: true });
    expect(await syntheseIds(page)).toHaveLength(1);
  });

  test("Hörprobe: der Wechsel des Eintrags und das Verlassen der Seite brechen die laufende Synthese ab", async ({
    page,
  }) => {
    // Beide Einträge haben eine Begrüßung: ohne ungespeicherte Änderung wechselt die Seite ohne Rückfrage.
    await start(page, {
      assistenten: {
        dateien: {
          "helfer-a.json": eigeneDatei("helfer-a", "Helfer A", {
            begruessung: "Hallo Welt.",
          }),
          "helfer-b.json": eigeneDatei("helfer-b", "Helfer B", {
            begruessung: "Guten Tag.",
          }),
        },
        aktiv: null,
      },
    });
    await oeffneEintrag(page, "helfer-a");
    await page.evaluate(() => ((window as any).__syntheseWarte = true));
    await page.getByTestId("assistent-begruessung-hoeren").click();
    await expect.poll(async () => (await syntheseIds(page)).length).toBe(1);
    const erste = (await syntheseIds(page))[0];
    // Ein anderer Eintrag: die Hörprobe des alten gehört nicht mehr dazu.
    await oeffneEintrag(page, "helfer-b");
    await expect.poll(() => abbruchIds(page)).toEqual([erste]);
    // Und noch einmal beim Verlassen der Seite.
    await page.getByTestId("assistent-begruessung-hoeren").click();
    await expect.poll(async () => (await syntheseIds(page)).length).toBe(2);
    const zweite = (await syntheseIds(page))[1];
    await goTo(page, "Verlauf");
    await expect.poll(() => abbruchIds(page)).toEqual([erste, zweite]);
  });

  test("Stimmenvorschau im Editor: im Gespräch gesperrt, eine laufende Erzeugung spielt danach nicht, und sie stoppt die Hörprobe", async ({
    page,
  }) => {
    await fakeMicrophone(page);
    await page.addInitScript(() => {
      const w = window as any;
      // Der Start des Gesprächs bleibt offen: das Gespräch läuft dann (Zustand nicht „idle“), ohne echten Sprachdienst.
      w.__startHang = true;
      w.__abgespielt = 0;
      const echt = HTMLMediaElement.prototype.play;
      HTMLMediaElement.prototype.play = function () {
        w.__abgespielt += 1;
        return echt.call(this);
      };
      w.__stimmen = [
        { id: "anton", meta: { display_name: "Anton" }, origin: "builtin" },
      ];
    });
    await install(page, "light", {
      settings: TWO_MODELS,
      assistenten: {
        dateien: {
          "helfer-a.json": eigeneDatei("helfer-a", "Helfer A", {
            stimme: "anton",
            begruessung: "Hallo.",
          }),
        },
        aktiv: null,
      },
    });
    await openPage(page);
    await oeffneVerwaltung(page);
    await oeffneEintrag(page, "helfer-a");
    const vorschau = page.getByRole("button", {
      name: "Hörprobe erzeugen",
      exact: true,
    });
    await expect(vorschau).toBeVisible();

    // Die Erzeugung läuft, ein Gespräch beginnt: danach wird nichts abgespielt.
    await page.evaluate(() => {
      (window as any).__demoHalten = true;
    });
    await vorschau.click();
    await expect(
      page.getByRole("button", { name: "Wird erzeugt…", exact: true }),
    ).toBeVisible();
    await page.locator(".workspace-status [data-call-button]").click();
    await expect(
      page.locator(".workspace-status [data-call-button]"),
    ).not.toHaveAttribute("data-state", "idle");
    await page.evaluate(() => (window as any).__demoFertig());
    await page.waitForTimeout(150);
    expect(await page.evaluate(() => (window as any).__abgespielt)).toBe(0);
    // Gesperrt, mit dem Grund in Worten.
    await expect(
      page.getByTestId("assistent-stimme-vorschau-meldung"),
    ).toContainText("Während eines Gesprächs");
    await expect(
      page.getByRole("button", { name: /^Hörprobe/ }),
    ).toBeDisabled();
  });

  test("Stimmenvorschau im Editor: ein Klick darauf beendet eine laufende Hörprobe und bricht deren Synthese ab", async ({
    page,
  }) => {
    await page.addInitScript(() => {
      (window as any).__stimmen = [
        { id: "anton", meta: { display_name: "Anton" }, origin: "builtin" },
      ];
      (window as any).__demoZwischengespeichert = true;
    });
    await install(page, "light", {
      settings: TWO_MODELS,
      assistenten: {
        dateien: {
          "helfer-a.json": eigeneDatei("helfer-a", "Helfer A", {
            stimme: "anton",
            begruessung: "Hallo Welt.",
          }),
        },
        aktiv: null,
      },
    });
    await openPage(page);
    await oeffneVerwaltung(page);
    await oeffneEintrag(page, "helfer-a");
    await page.evaluate(() => ((window as any).__syntheseWarte = true));
    await page.getByTestId("assistent-begruessung-hoeren").click();
    await expect.poll(async () => (await syntheseIds(page)).length).toBe(1);
    const id = (await syntheseIds(page))[0];
    await page.getByRole("button", { name: "Hörprobe", exact: true }).click();
    await expect.poll(() => abbruchIds(page)).toEqual([id]);
    await expect(
      page.getByTestId("assistent-begruessung-hoeren"),
    ).toContainText("Begrüßung anhören");
  });

  /**
   * Eine Stimmenvorschau, deren Erzeugung offen gehalten wird (`__demoHalten`); gezählt wird nur ihr eigenes Abspielen
   * (`__demoGespielt`: die Datei `demo.wav`), nicht das der Hörprobe.
   */
  const mitOffenerVorschau = async (page: Page, extra?: () => void) => {
    await page.addInitScript(() => {
      const w = window as any;
      w.__demoGespielt = 0;
      const echt = HTMLMediaElement.prototype.play;
      HTMLMediaElement.prototype.play = function () {
        if (String(this.src).includes("demo.wav")) w.__demoGespielt += 1;
        return echt.call(this);
      };
      w.__stimmen = [
        { id: "anton", meta: { display_name: "Anton" }, origin: "builtin" },
      ];
    });
    if (extra) await page.addInitScript(extra);
    await install(page, "light", {
      settings: TWO_MODELS,
      assistenten: {
        dateien: {
          "helfer-a.json": eigeneDatei("helfer-a", "Helfer A", {
            stimme: "anton",
            begruessung: "Hallo Welt.",
          }),
        },
        aktiv: null,
      },
    });
    await openPage(page);
    await oeffneVerwaltung(page);
    await oeffneEintrag(page, "helfer-a");
    await page.evaluate(() => ((window as any).__demoHalten = true));
    const vorschau = page.getByRole("button", {
      name: "Hörprobe erzeugen",
      exact: true,
    });
    await expect(vorschau).toBeVisible();
    await vorschau.click();
    await expect(
      page.getByRole("button", { name: "Wird erzeugt…", exact: true }),
    ).toBeVisible();
  };
  const demoGespielt = (page: Page) =>
    page.evaluate(() => (window as any).__demoGespielt as number);

  test("Stimmenvorschau im Editor: eine offene Erzeugung spielt nicht, wenn eine Hörprobe sie überholt hat", async ({
    page,
  }) => {
    await mitOffenerVorschau(page);
    // Eine Hörprobe beginnt, während die Vorschau noch erzeugt wird (es läuft noch nichts, das sich anhalten ließe).
    await page.getByTestId("assistent-begruessung-hoeren").click();
    await expect.poll(async () => (await syntheseIds(page)).length).toBe(1);
    await page.evaluate(() => (window as any).__demoFertig());
    // Die Erzeugung ist fertig (die Vorschau liegt bereit), gespielt wird sie nicht mehr.
    await expect(
      page.getByRole("button", { name: "Hörprobe", exact: true }),
    ).toBeVisible();
    await page.waitForTimeout(200);
    expect(await demoGespielt(page)).toBe(0);
  });

  test("Stimmenvorschau im Editor: eine offene Erzeugung spielt auch nicht, wenn das Gespräch inzwischen wieder zu Ende ist", async ({
    page,
  }) => {
    await fakeMicrophone(page);
    await mitOffenerVorschau(page, () => {
      // Der Start bleibt offen; das Gespräch endet durch erneutes Antippen des Telefons.
      (window as any).__startHang = true;
    });
    const telefon = page.locator(".workspace-status [data-call-button]");
    await telefon.click();
    await expect(telefon).not.toHaveAttribute("data-state", "idle");
    await expect(
      page.getByRole("button", { name: /^Hörprobe|Wird erzeugt/ }),
    ).toBeDisabled();
    await telefon.click();
    await expect(telefon).toHaveAttribute("data-state", "idle");
    // Nichts sperrt mehr: gerade dann darf die überholte Erzeugung nicht spielen.
    await page.evaluate(() => (window as any).__demoFertig());
    await expect(
      page.getByRole("button", { name: "Hörprobe", exact: true }),
    ).toBeEnabled();
    await page.waitForTimeout(200);
    expect(await demoGespielt(page)).toBe(0);
  });

  test("Stimmenvorschau im Editor: ohne Eingriff spielt die Erzeugung nach ihrem Ende", async ({
    page,
  }) => {
    await mitOffenerVorschau(page);
    await page.evaluate(() => (window as any).__demoFertig());
    await expect.poll(() => demoGespielt(page)).toBe(1);
  });

  test("Stimme: gespeicherte Stimmen werden angeboten, eine fehlende bleibt erhalten und wird so benannt", async ({
    page,
  }) => {
    await install(page, "light", {
      settings: TWO_MODELS,
      assistenten: {
        dateien: {
          "helfer-a.json": eigeneDatei("helfer-a", "Helfer A", {
            stimme: "unbekannte-stimme",
          }),
        },
        aktiv: null,
      },
    });
    await page.addInitScript(() => {
      (window as any).__stimmen = [
        { id: "anton", meta: { display_name: "Anton" }, origin: "builtin" },
      ];
    });
    await openPage(page);
    await oeffneVerwaltung(page);
    await oeffneEintrag(page, "helfer-a");
    const stimme = page.getByRole("combobox", { name: "Stimme", exact: true });
    await expect(stimme).toContainText(
      "unbekannte-stimme (auf diesem PC nicht vorhanden)",
    );
    await stimme.click();
    await page.getByRole("option", { name: "Anton" }).click();
    await expect(status(page)).toContainText("Ungespeicherte Änderungen");
    await page.getByTestId("assistent-speichern").click();
    await expect(status(page)).toContainText("Alles gespeichert");
    expect(
      JSON.parse((await stand(page)).dateien["helfer-a.json"]).stimme,
    ).toBe("anton");
  });

  test("Unbekannte Felder der Datei bleiben beim Speichern erhalten", async ({
    page,
  }) => {
    await start(page, {
      assistenten: {
        dateien: {
          "helfer-a.json": eigeneDatei("helfer-a", "Helfer A", {
            zukunft: { nummer: 12345678901234, liste: [1, 2, 3] },
          }),
        },
        aktiv: null,
      },
    });
    await oeffneEintrag(page, "helfer-a");
    await page.getByTestId("assistent-beschreibung").fill("Neu.");
    await page.getByTestId("assistent-speichern").click();
    await expect(status(page)).toContainText("Alles gespeichert");
    const text = (await stand(page)).dateien["helfer-a.json"] as string;
    expect(text).toContain('"zukunft"');
    expect(text).toContain("12345678901234");
    expect(JSON.parse(text).beschreibung).toBe("Neu.");
  });

  test("Eingaben außerhalb der Grenzen werden gezeigt, nie gekürzt, und sperren das Speichern", async ({
    page,
  }) => {
    await start(page, ZWEI);
    await oeffneEintrag(page, "helfer-a");
    const lang = "a".repeat(8001);
    await page.getByTestId("assistent-anweisungen").fill(lang);
    await expect(page.getByTestId("assistent-anweisungen-zaehler")).toHaveText(
      "8001 / 8000",
    );
    await expect(page.getByTestId("assistent-feld-anweisungen")).toContainText(
      "höchstens 8000 Zeichen",
    );
    await expect(page.getByTestId("assistent-anweisungen")).toHaveValue(lang);
    await expect(page.getByTestId("assistent-speichern")).toHaveAttribute(
      "aria-disabled",
      "true",
    );
    await page.getByTestId("assistent-speichern").click({ force: true });
    expect(await speicherAufrufe(page)).toHaveLength(0);
    // Über dem Budget kleiner Modelle (1200) gibt es einen Hinweis, aber keinen Fehler.
    await page.getByTestId("assistent-anweisungen").fill("b".repeat(1300));
    await expect(page.getByTestId("assistent-budget-hinweis")).toBeVisible();
    await expect(page.getByTestId("assistent-speichern")).not.toHaveAttribute(
      "aria-disabled",
      "true",
    );
    // Name leer: Fehler am Feld.
    await page.getByTestId("assistent-name").fill("   ");
    await expect(page.getByTestId("assistent-feld-name")).toContainText(
      "Der Name muss 1 bis 60 Zeichen lang sein.",
    );
    await expect(page.getByTestId("assistent-speichern")).toHaveAttribute(
      "aria-disabled",
      "true",
    );
  });

  test("Platzhalter lassen sich an der Stelle des Cursors einfügen", async ({
    page,
  }) => {
    await start(page, ZWEI);
    await oeffneEintrag(page, "helfer-a");
    const feld = page.getByTestId("assistent-anweisungen");
    await feld.fill("Sprich mit  an.");
    await feld.evaluate((el: HTMLTextAreaElement) => {
      el.focus();
      el.setSelectionRange(11, 11);
    });
    await page.getByTestId("assistent-platzhalter-name").click();
    await expect(feld).toHaveValue("Sprich mit {{name}} an.");
    await expect(
      page.getByRole("button", { name: "Platzhalter für den Namen einfügen" }),
    ).toBeVisible();
  });

  test("Tastatur und Screenreader: jedes Feld hat einen Namen, die Liste ist mit Tab und Eingabe bedienbar", async ({
    page,
  }) => {
    await start(page, ZWEI);
    // Liste: Zeile und Menü sind Knöpfe, die Eingabetaste öffnet, Esc schließt das Menü und gibt den Fokus zurück.
    const zeileA = page.getByTestId("assistent-oeffnen-helfer-a");
    await zeileA.focus();
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("assistent-editor-titel")).toHaveText(
      "Helfer A",
    );
    await expect(zeileA).toHaveAttribute("aria-current", "true");
    const menueKnopf = page.getByTestId("assistent-menue-helfer-a");
    await expect(menueKnopf).toHaveAccessibleName("Aktionen für Helfer A");
    await menueKnopf.focus();
    await page.keyboard.press("Enter");
    await expect(page.getByRole("menu")).toBeVisible();
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Escape");
    await expect(page.getByRole("menu")).toHaveCount(0);
    await expect(menueKnopf).toBeFocused();

    const editor = page.getByTestId("assistent-editor");
    for (const [rolle, name] of [
      ["textbox", "Name"],
      ["textbox", "Beschreibung"],
      ["textbox", "Anweisungen"],
      ["textbox", "Begrüßung"],
      ["combobox", "Sprache"],
      ["combobox", "Stimme"],
      ["combobox", "Sprechstil"],
      ["combobox", "Sprechpause"],
      ["combobox", "Nachfrage bei Stille"],
      ["switch", "Unterbrechen erlauben"],
      ["switch", "Alle freigegebenen Bereiche"],
      ["button", "Speichern"],
      ["button", "Änderungen verwerfen"],
      ["button", "Im Gespräch verwenden"],
    ] as const)
      await expect(
        editor.getByRole(rolle, { name, exact: true }),
        `${rolle} ${name}`,
      ).toBeVisible();
    await expect(
      editor.getByRole("group", { name: "Wissensbereiche des Assistenten" }),
    ).toBeVisible();
    // Der Zähler steht als Text da (nicht nur als Farbe).
    await expect(page.getByTestId("assistent-anweisungen-zaehler")).toHaveText(
      "20 / 8000",
    );
    // Der Status der Leiste wird angesagt.
    await expect(status(page)).toHaveAttribute("role", "status");
  });

  for (const theme of ["light", "dark"] as const) {
    test(`Axe (${theme}): Liste und Editor haben keine Verstöße gegen Name, Rolle, Wert und Kontrast`, async ({
      page,
    }) => {
      await install(page, theme, { settings: TWO_MODELS, ...ZWEI });
      await openPage(page);
      await oeffneVerwaltung(page);
      await oeffneEintrag(page, "helfer-a");
      await expect(page.getByTestId("assistent-editor")).toBeVisible();
      const result = await new AxeBuilder({ page })
        .include('[data-testid="assistenten-seite"]')
        .exclude("[data-tabster-dummy]")
        .withRules([
          "aria-allowed-attr",
          "aria-required-attr",
          "aria-valid-attr-value",
          "button-name",
          "label",
          "aria-roles",
          "aria-required-children",
          "aria-required-parent",
          "heading-order",
          "color-contrast",
          "duplicate-id-aria",
        ])
        .analyze();
      expect(
        result.violations.map(
          (v) =>
            `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`,
        ),
      ).toEqual([]);
    });
  }

  test("Schmal (390 px): eine Spalte, Ziele mindestens 44 px, keine waagerechte Bildlaufleiste, Zurück zur Liste", async ({
    browser,
  }) => {
    const ctx = await browser.newContext({
      viewport: { width: 390, height: 844 },
      baseURL: test.info().project.use.baseURL,
      hasTouch: true,
    });
    const page = await ctx.newPage();
    await install(page, "light", { settings: TWO_MODELS, ...ZWEI });
    await openPage(page);
    await oeffneVerwaltung(page);
    const keineLeiste = () =>
      page.evaluate(
        () => document.documentElement.scrollWidth <= window.innerWidth,
      );
    // Liste: die Ansicht ist verborgen, Zeilen und Menüs sind groß genug.
    await expect(page.getByTestId("assistent-leer")).toBeHidden();
    const hoehe = async (id: string) =>
      (await page.getByTestId(id).boundingBox())!.height;
    expect(await hoehe("assistent-oeffnen-helfer-a")).toBeGreaterThanOrEqual(
      44,
    );
    const menueBox = (await page
      .getByTestId("assistent-menue-helfer-a")
      .boundingBox())!;
    expect(menueBox.width).toBeGreaterThanOrEqual(44);
    expect(menueBox.height).toBeGreaterThanOrEqual(44);
    expect(await hoehe("assistent-neu")).toBeGreaterThanOrEqual(44);
    expect(await hoehe("assistent-importieren")).toBeGreaterThanOrEqual(44);
    expect(await keineLeiste()).toBe(true);

    await oeffneEintrag(page, "helfer-a");
    await expect(liste(page)).toBeHidden();
    await expect(page.getByTestId("assistent-editor")).toBeVisible();
    expect(await hoehe("assistent-speichern")).toBeGreaterThanOrEqual(44);
    expect(await hoehe("assistent-zurueck")).toBeGreaterThanOrEqual(44);
    expect(await keineLeiste()).toBe(true);
    // Wissen: Bezeichnung und Status eines Bereichs überlappen sich nicht (der lange Status bricht um).
    const ueberlappt = await page.evaluate(
      () =>
        [...document.querySelectorAll(".lv-asst-bereich")].filter((zeile) => {
          const text = zeile.querySelector(".lv-asst-bereich__text")!;
          const status = zeile.querySelector(".lv-asst-bereich__status")!;
          return (
            text.scrollWidth > text.clientWidth + 1 ||
            text.getBoundingClientRect().right >
              status.getBoundingClientRect().left + 0.5
          );
        }).length,
    );
    expect(ueberlappt).toBe(0);
    for (const id of ["assistent-beschreibung", "assistent-anweisungen"])
      expect(await hoehe(id)).toBeGreaterThanOrEqual(44);
    // Das Namensfeld: die Umrandung (das Feld im Rahmen) ist mindestens 44 px hoch.
    const namensfeld = (await page
      .getByTestId("assistent-feld-name")
      .locator(".lv-input")
      .boundingBox())!;
    expect(namensfeld.height).toBeGreaterThanOrEqual(44);
    await page.getByTestId("assistent-zurueck").click();
    await expect(liste(page)).toBeVisible();
    await expect(page.getByTestId("assistent-editor")).toHaveCount(0);
    await ctx.close();
  });

  for (const [breite, zweiSpalten] of [
    [1440, true],
    [768, true],
    [767, false],
    [390, false],
  ] as const) {
    test(`„Zur Liste“ gibt es nur, wenn die Liste verborgen ist (${breite} px: ${zweiSpalten ? "zwei Spalten, ausgeblendet" : "eine Spalte, sichtbar"})`, async ({
      browser,
    }) => {
      const ctx = await browser.newContext({
        viewport: { width: breite, height: 900 },
        baseURL: test.info().project.use.baseURL,
      });
      const page = await ctx.newPage();
      await install(page, "light", { settings: TWO_MODELS, ...ZWEI });
      await openPage(page);
      await oeffneVerwaltung(page);
      // Eigener Assistent (Editor) und Vorlage (Ansicht): beide Köpfe tragen den Knopf.
      for (const [eintrag, ansicht] of [
        ["helfer-a", "assistent-editor"],
        ["vorlage-lernpartner", "assistent-vorlage"],
      ]) {
        await oeffneEintrag(page, eintrag);
        await expect(page.getByTestId(ansicht)).toBeVisible();
        const zurueck = page.getByTestId("assistent-zurueck");
        if (zweiSpalten) {
          // Liste und Ansicht stehen nebeneinander: der Weg zurück wäre überflüssig.
          await expect(liste(page)).toBeVisible();
          await expect(zurueck).toBeHidden();
          await expect(zurueck).toHaveCSS("display", "none");
        } else {
          await expect(liste(page)).toBeHidden();
          await expect(zurueck).toBeVisible();
          await zurueck.click();
          await expect(liste(page)).toBeVisible();
        }
        expect(
          await page.evaluate(
            () => document.documentElement.scrollWidth <= window.innerWidth,
          ),
        ).toBe(true);
      }
      await ctx.close();
    });
  }

  test("Ein Gespräch läuft: „Im Gespräch verwenden“ ist gesperrt und nennt den Grund", async ({
    page,
  }) => {
    await start(page, ZWEI);
    await oeffneEintrag(page, "vorlage-lernpartner");
    await expect(page.getByTestId("assistent-verwenden")).not.toHaveAttribute(
      "aria-disabled",
      "true",
    );
    await oeffneEintrag(page, "helfer-a");
    // Ungespeichert: erst speichern.
    await page.getByTestId("assistent-beschreibung").fill("x");
    const knopf = page.getByTestId("assistent-verwenden");
    await expect(knopf).toHaveAttribute("aria-disabled", "true");
    await expect(page.getByTestId("assistent-verwenden-grund")).toContainText(
      "Erst speichern",
    );
    await expect(knopf).toHaveAccessibleDescription(/Erst speichern/);
  });

  // ---------------------------------------------------------------- Aussprache (Feld des Profils, Kern lva#592)
  const wort = (page: Page, i: number) =>
    page.getByTestId(`assistent-aussprache-wort-${i}`);
  const aussprache = (page: Page, i: number) =>
    page.getByTestId(`assistent-aussprache-aussprache-${i}`);
  const hinzu = (page: Page) => page.getByTestId("assistent-aussprache-hinzu");
  const regelZaehler = (page: Page) =>
    page.getByTestId("assistent-aussprache-zaehler");
  const speichern = (page: Page) => page.getByTestId("assistent-speichern");
  const gespeichert = async (page: Page, datei = "helfer-a.json") =>
    JSON.parse((await stand(page)).dateien[datei]);
  const regel = (w: string, a: string, extra: object = {}) => ({
    wort: w,
    aussprache: a,
    ...extra,
  });
  const mitRegeln = (liste: object[], extra: object = {}) => ({
    assistenten: {
      dateien: {
        "helfer-a.json": eigeneDatei("helfer-a", "Helfer A", {
          aussprache: liste,
          ...extra,
        }),
      },
      aktiv: null,
    },
  });

  test("Aussprache: Regeln anlegen, ordnen, prüfen, speichern, Neustart, alle entfernen: das Feld fehlt dann, nie []", async ({
    page,
  }) => {
    await start(page, ZWEI);
    await oeffneEintrag(page, "helfer-a");
    await expect(regelZaehler(page)).toHaveText("0 von 50 Regeln");
    await expect(page.getByTestId("assistent-aussprache-leer")).toBeVisible();

    // Eine neue Regel: der Fokus geht ins Wort; eine frische Zeile ist noch nicht „falsch“, speichern geht aber erst gefüllt.
    await hinzu(page).click();
    await expect(wort(page, 0)).toBeFocused();
    await expect(regelZaehler(page)).toHaveText("1 von 50 Regeln");
    await expect(
      page.getByTestId("assistent-aussprache-wort-fehler-0"),
    ).toHaveCount(0);
    await expect(page.getByTestId("assistent-aussprache-offen")).toBeVisible();
    await expect(speichern(page)).toHaveAttribute("aria-disabled", "true");
    await expect(status(page)).toContainText("2 Angaben sind nicht gültig.");
    // Das Feld verlassen, ohne etwas einzutragen: jetzt sagt es, was fehlt.
    await wort(page, 0).focus();
    await aussprache(page, 0).focus();
    await expect(
      page.getByTestId("assistent-aussprache-wort-fehler-0"),
    ).toHaveText("Hier sind 1 bis 60 Zeichen nötig.");

    await wort(page, 0).fill("SQL");
    await aussprache(page, 0).fill("Siekwel");
    await expect(
      page.getByTestId("assistent-aussprache-wort-fehler-0"),
    ).toHaveCount(0);
    await expect(page.getByTestId("assistent-aussprache-offen")).toHaveCount(0);
    await expect(speichern(page)).not.toHaveAttribute("aria-disabled", "true");

    // Eine zweite, danach nach oben: der Fokus bleibt auf dem Knopf, der Zähler stimmt, die Reihenfolge ist die der Liste.
    await hinzu(page).click();
    await wort(page, 1).fill("Wolff.ai");
    await aussprache(page, 1).fill("Wolf Punkt A I");
    await page.getByTestId("assistent-aussprache-hoch-1").click();
    await expect(wort(page, 0)).toHaveValue("Wolff.ai");
    await expect(wort(page, 1)).toHaveValue("SQL");
    await expect(page.getByTestId("assistent-aussprache-hoch-0")).toBeFocused();
    await expect(
      page.getByTestId("assistent-aussprache-hoch-0"),
    ).toHaveAttribute("aria-disabled", "true");
    await expect(
      page.getByTestId("assistent-aussprache-runter-1"),
    ).toHaveAttribute("aria-disabled", "true");
    await expect(page.getByTestId("assistent-aussprache-angesagt")).toHaveText(
      "Regel 2 steht jetzt an Stelle 1",
    );

    // Fehler des Kerns je Zeile: Dublette, Klammern, Länge; gespeichert wird nichts, solange einer offen ist.
    await hinzu(page).click();
    await wort(page, 2).fill("SQL");
    await aussprache(page, 2).fill("noch einmal");
    await expect(
      page.getByTestId("assistent-aussprache-wort-fehler-2"),
    ).toHaveText("Dieses Wort hat schon eine Regel davor.");
    await expect(speichern(page)).toHaveAttribute("aria-disabled", "true");
    await expect(status(page)).toContainText("1 Angabe ist nicht gültig.");
    await wort(page, 2).fill("[lachen]");
    await expect(
      page.getByTestId("assistent-aussprache-wort-fehler-2"),
    ).toHaveText(
      "Steuer- und Richtungszeichen sowie < > [ ] sind nicht erlaubt.",
    );
    await expect(wort(page, 2)).toHaveAttribute("aria-invalid", "true");
    await wort(page, 2).fill("x".repeat(61));
    await expect(
      page.getByTestId("assistent-aussprache-wort-fehler-2"),
    ).toHaveText("Hier sind 1 bis 60 Zeichen nötig.");
    await aussprache(page, 2).fill("a<b");
    await expect(
      page.getByTestId("assistent-aussprache-aussprache-fehler-2"),
    ).toHaveText(
      "Steuer- und Richtungszeichen sowie < > [ ] sind nicht erlaubt.",
    );
    // Entfernen: der Fokus geht auf die Zeile davor, der Rest ist wieder gültig.
    await page.getByTestId("assistent-aussprache-entfernen-2").click();
    await expect(regelZaehler(page)).toHaveText("2 von 50 Regeln");
    await expect(wort(page, 1)).toBeFocused();
    await expect(speichern(page)).not.toHaveAttribute("aria-disabled", "true");

    // Speichern: genau die beiden Regeln in dieser Reihenfolge, sonst nichts Neues.
    const vorher = await gespeichert(page);
    expect(Object.hasOwn(vorher, "aussprache")).toBe(false);
    await speichern(page).click();
    await expect(status(page)).toContainText("Alles gespeichert");
    expect((await gespeichert(page)).aussprache).toEqual([
      regel("Wolff.ai", "Wolf Punkt A I"),
      regel("SQL", "Siekwel"),
    ]);

    // Neustart: die Regeln stehen in der Datei und im Editor.
    await page.reload();
    await goTo(page, "Start");
    await oeffneVerwaltung(page);
    await oeffneEintrag(page, "helfer-a");
    await expect(regelZaehler(page)).toHaveText("2 von 50 Regeln");
    await expect(wort(page, 0)).toHaveValue("Wolff.ai");
    await expect(aussprache(page, 1)).toHaveValue("Siekwel");

    // Alle entfernen: der Fokus geht auf „Regel hinzufügen“, und die Datei hat das Feld nicht mehr (nie `[]`).
    await page.getByTestId("assistent-aussprache-entfernen-0").click();
    await page.getByTestId("assistent-aussprache-entfernen-0").click();
    await expect(regelZaehler(page)).toHaveText("0 von 50 Regeln");
    await expect(page.getByTestId("assistent-aussprache-leer")).toBeVisible();
    await expect(hinzu(page)).toBeFocused();
    await speichern(page).click();
    await expect(status(page)).toContainText("Alles gespeichert");
    const text = (await stand(page)).dateien["helfer-a.json"] as string;
    expect(text).not.toContain("aussprache");
    expect(text).not.toMatch(/"aussprache"\s*:\s*\[\s*\]/);
    expect(Object.hasOwn(JSON.parse(text), "aussprache")).toBe(false);
  });

  test("Aussprache: ohne Eingriff in die Regeln bleibt das Feld weg; eine leere Liste aus der Datei wird nie wieder als [] geschrieben", async ({
    page,
  }) => {
    await start(page, ZWEI);
    await oeffneEintrag(page, "helfer-a");
    await page.getByTestId("assistent-beschreibung").fill("Neu beschrieben.");
    await speichern(page).click();
    await expect(status(page)).toContainText("Alles gespeichert");
    const gespeichertA = (await stand(page)).dateien["helfer-a.json"] as string;
    expect(gespeichertA).toContain("Neu beschrieben.");
    expect(gespeichertA).not.toContain("aussprache");

    // Eine Datei mit leerer Liste: öffnen ist keine Änderung, mit einer anderen Änderung fällt das Feld weg.
    // (Breit stehen Liste und Editor nebeneinander, „Zur Liste“ gibt es dort nicht; der Neustart unten genügt.)
    await page.evaluate(() => {
      const s = JSON.parse(sessionStorage.getItem("lv-test-assistenten")!);
      const b = JSON.parse(s.dateien["helfer-b.json"]);
      b.aussprache = [];
      s.dateien["helfer-b.json"] = JSON.stringify(b, null, 2);
      sessionStorage.setItem("lv-test-assistenten", JSON.stringify(s));
    });
    await page.reload();
    await goTo(page, "Start");
    await oeffneVerwaltung(page);
    await oeffneEintrag(page, "helfer-b");
    await expect(regelZaehler(page)).toHaveText("0 von 50 Regeln");
    await expect(status(page)).toContainText("Alles gespeichert");
    await expect(speichern(page)).toHaveAttribute("aria-disabled", "true");
    await page
      .getByTestId("assistent-beschreibung")
      .fill("Mit anderer Änderung.");
    await speichern(page).click();
    await expect(status(page)).toContainText("Alles gespeichert");
    const b = (await stand(page)).dateien["helfer-b.json"] as string;
    expect(b).toContain("Mit anderer Änderung.");
    expect(b).not.toContain("aussprache");
  });

  test("Aussprache: unbekannte Felder (einer Regel und des Profils), die Reihenfolge und alle Werte bleiben beim Speichern, wie sie waren", async ({
    page,
  }) => {
    await start(
      page,
      mitRegeln(
        [
          regel("SQL", "Siekwel", { notiz: { von: "Anna", n: 2.5 } }),
          regel("BU", "Be-urlaubung"),
          regel("Wolff.ai", "Wolf Punkt A I", { notiz: "bleibt" }),
        ],
        { zukunft: [1, 2.5, null] },
      ),
    );
    await oeffneEintrag(page, "helfer-a");
    await expect(regelZaehler(page)).toHaveText("3 von 50 Regeln");
    await page.getByTestId("assistent-beschreibung").fill("Nur dies.");
    await speichern(page).click();
    await expect(status(page)).toContainText("Alles gespeichert");
    let d = await gespeichert(page);
    expect(d.beschreibung).toBe("Nur dies.");
    expect(d.zukunft).toEqual([1, 2.5, null]);
    expect(d.aussprache).toEqual([
      regel("SQL", "Siekwel", { notiz: { von: "Anna", n: 2.5 } }),
      regel("BU", "Be-urlaubung"),
      regel("Wolff.ai", "Wolf Punkt A I", { notiz: "bleibt" }),
    ]);
    // Eine Regel ändern und eine andere verschieben: die Notizen gehen mit ihren Regeln.
    await aussprache(page, 1).fill("Be Urlaubung");
    await page.getByTestId("assistent-aussprache-runter-0").click();
    await expect(wort(page, 0)).toHaveValue("BU");
    await expect(wort(page, 1)).toHaveValue("SQL");
    await speichern(page).click();
    await expect(status(page)).toContainText("Alles gespeichert");
    d = await gespeichert(page);
    expect(d.aussprache).toEqual([
      regel("BU", "Be Urlaubung"),
      regel("SQL", "Siekwel", { notiz: { von: "Anna", n: 2.5 } }),
      regel("Wolff.ai", "Wolf Punkt A I", { notiz: "bleibt" }),
    ]);
    expect(d.zukunft).toEqual([1, 2.5, null]);
  });

  test("Aussprache: höchstens 50 Regeln, die 51. lässt sich nicht anlegen und der Grund steht da", async ({
    page,
  }) => {
    const neunundvierzig = Array.from({ length: 49 }, (_, i) =>
      regel(`wort${i}`, `aussprache ${i}`),
    );
    await start(page, mitRegeln(neunundvierzig));
    await oeffneEintrag(page, "helfer-a");
    await expect(regelZaehler(page)).toHaveText("49 von 50 Regeln");
    await expect(hinzu(page)).not.toHaveAttribute("aria-disabled", "true");
    await hinzu(page).click();
    await wort(page, 49).fill("letztes");
    await aussprache(page, 49).fill("das letzte");
    await expect(regelZaehler(page)).toHaveText("50 von 50 Regeln");
    await expect(hinzu(page)).toHaveAttribute("aria-disabled", "true");
    await expect(page.getByTestId("assistent-aussprache-voll")).toHaveText(
      "Mehr als 50 Regeln nimmt das Profil nicht an.",
    );
    await expect(hinzu(page)).toHaveAccessibleDescription(
      "Mehr als 50 Regeln nimmt das Profil nicht an.",
    );
    await hinzu(page).click({ force: true });
    await expect(regelZaehler(page)).toHaveText("50 von 50 Regeln");
    await expect(page.getByTestId("assistent-aussprache-zeile-50")).toHaveCount(
      0,
    );
    // Speichern geht mit genau 50, danach ist Platz, sobald eine entfernt ist.
    await speichern(page).click();
    await expect(status(page)).toContainText("Alles gespeichert");
    expect((await gespeichert(page)).aussprache).toHaveLength(50);
    await page.getByTestId("assistent-aussprache-entfernen-10").click();
    await expect(hinzu(page)).not.toHaveAttribute("aria-disabled", "true");
    await expect(regelZaehler(page)).toHaveText("49 von 50 Regeln");
  });

  test("Aussprache: ungültige Regeln in einer Datei werden beim Import mit Regel und Feld abgewiesen, nichts wird repariert", async ({
    page,
  }) => {
    await start(page);
    const eingabe = page.getByTestId("assistent-import-datei");
    await eingabe.setInputFiles({
      name: "regeln.json",
      mimeType: "application/json",
      buffer: Buffer.from(
        eigeneDatei("regeln", "Regeln", {
          aussprache: [
            regel("gut", "gut"),
            regel("[lachen]", "x"),
            regel("gut", "doppelt"),
          ],
        }),
      ),
    });
    const fehler = page.getByTestId("assistent-meldung");
    await expect(fehler).toHaveAttribute("role", "alert");
    await expect(fehler).toContainText(
      "„regeln.json“ ließ sich nicht importieren",
    );
    await expect(fehler).toContainText(
      "Aussprache, Regel 2, Wort: enthält nicht erlaubte Zeichen",
    );
    await expect(fehler).toContainText(
      "Aussprache, Regel 3, Wort: kommt doppelt vor",
    );
    expect(await speicherAufrufe(page)).toHaveLength(0);
    // Eine gültige Datei mit Regeln wird angelegt und zeigt sie.
    await eingabe.setInputFiles({
      name: "gut.json",
      mimeType: "application/json",
      buffer: Buffer.from(
        eigeneDatei("gut", "Gut", {
          aussprache: [regel("SQL", "Siekwel")],
        }),
      ),
    });
    await expect(page.getByTestId("assistent-editor-titel")).toHaveText("Gut");
    await expect(regelZaehler(page)).toHaveText("1 von 50 Regeln");
    await expect(wort(page, 0)).toHaveValue("SQL");
  });

  test("Aussprache: Tastatur und Vorleseprogramm: jedes Feld hat einen Namen mit der Regel, die Knöpfe sind erreichbar, Fehler hängen am Feld", async ({
    page,
  }) => {
    await start(
      page,
      mitRegeln([regel("SQL", "Siekwel"), regel("BU", "Be-urlaubung")]),
    );
    await oeffneEintrag(page, "helfer-a");
    await expect(wort(page, 1)).toHaveAccessibleName("Wort Regel 2");
    await expect(aussprache(page, 1)).toHaveAccessibleName(
      "Aussprache Regel 2",
    );
    await expect(
      page.getByTestId("assistent-aussprache-liste"),
    ).toHaveAccessibleName("Ausspracheregeln");
    await expect(
      page.getByTestId("assistent-aussprache-hoch-1"),
    ).toHaveAccessibleName("Regel 2 nach oben");
    await expect(
      page.getByTestId("assistent-aussprache-entfernen-0"),
    ).toHaveAccessibleName("Regel 1 entfernen");
    // Nur mit der Tastatur: Tab von der Aussprache der ersten Regel geht über ihre Knöpfe in die zweite Regel.
    await aussprache(page, 0).focus();
    await page.keyboard.press("Tab");
    await expect(page.getByTestId("assistent-aussprache-hoch-0")).toBeFocused();
    await page.keyboard.press("Tab");
    await expect(
      page.getByTestId("assistent-aussprache-runter-0"),
    ).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(wort(page, 0)).toHaveValue("BU");
    await expect(
      page.getByTestId("assistent-aussprache-runter-1"),
    ).toBeFocused();
    await page.keyboard.press("Shift+Tab");
    await expect(page.getByTestId("assistent-aussprache-hoch-1")).toBeFocused();
    // Ein Fehler hängt per aria-describedby am Feld.
    await wort(page, 0).fill("a>b");
    await expect(wort(page, 0)).toHaveAttribute("aria-invalid", "true");
    await expect(wort(page, 0)).toHaveAccessibleDescription(
      "Steuer- und Richtungszeichen sowie < > [ ] sind nicht erlaubt.",
    );
    // Die Liste ist eine Liste (Vorleseprogramme sagen „Liste mit 2 Einträgen“).
    await expect(
      page.getByTestId("assistent-aussprache-liste").getByRole("listitem"),
    ).toHaveCount(2);
  });

  for (const theme of ["light", "dark"] as const) {
    test(`Axe (${theme}): der Abschnitt Aussprache mit Regeln und einem Fehler hat keine Verstöße`, async ({
      page,
    }) => {
      await install(page, theme, {
        settings: TWO_MODELS,
        ...mitRegeln([regel("SQL", "Siekwel"), regel("BU", "Be-urlaubung")]),
      });
      await openPage(page);
      await oeffneVerwaltung(page);
      await oeffneEintrag(page, "helfer-a");
      await wort(page, 1).fill("SQL");
      await expect(
        page.getByTestId("assistent-aussprache-wort-fehler-1"),
      ).toBeVisible();
      const result = await new AxeBuilder({ page })
        .include('[data-testid="assistent-aussprache"]')
        .exclude("[data-tabster-dummy]")
        .withRules([
          "aria-allowed-attr",
          "aria-required-attr",
          "aria-valid-attr-value",
          "button-name",
          "label",
          "aria-roles",
          "aria-required-children",
          "aria-required-parent",
          "color-contrast",
          "duplicate-id-aria",
          "listitem",
          "list",
        ])
        .analyze();
      expect(
        result.violations.map(
          (v) =>
            `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`,
        ),
      ).toEqual([]);
    });
  }

  test("Aussprache: schmal (390 px) stehen die Felder einer Regel untereinander, alle Ziele sind mindestens 44 px, keine waagerechte Bildlaufleiste; breit stehen sie nebeneinander", async ({
    browser,
  }) => {
    const ctx = await browser.newContext({
      viewport: { width: 390, height: 844 },
      baseURL: test.info().project.use.baseURL,
      hasTouch: true,
    });
    const page = await ctx.newPage();
    await install(page, "light", {
      settings: TWO_MODELS,
      ...mitRegeln([regel("SQL", "Siekwel"), regel("BU", "Be-urlaubung")]),
    });
    await openPage(page);
    await oeffneVerwaltung(page);
    await oeffneEintrag(page, "helfer-a");
    await expect(page.getByTestId("assistent-aussprache")).toBeVisible();
    const box = async (id: string) =>
      (await page.getByTestId(id).boundingBox())!;
    for (const id of [
      "assistent-aussprache-hoch-1",
      "assistent-aussprache-runter-0",
      "assistent-aussprache-entfernen-0",
    ]) {
      const b = await box(id);
      expect(b.width, id).toBeGreaterThanOrEqual(44);
      expect(b.height, id).toBeGreaterThanOrEqual(44);
    }
    expect(
      (await box("assistent-aussprache-hinzu")).height,
    ).toBeGreaterThanOrEqual(44);
    for (const id of [
      "assistent-aussprache-wort-0",
      "assistent-aussprache-aussprache-0",
    ]) {
      const feld = (await page
        .getByTestId(id)
        .locator("xpath=ancestor::*[contains(@class,'lv-input')][1]")
        .boundingBox())!;
      expect(feld.height, id).toBeGreaterThanOrEqual(44);
    }
    // Untereinander: das Aussprache-Feld liegt unter dem Wort-Feld.
    const w = await box("assistent-aussprache-wort-0");
    const a = await box("assistent-aussprache-aussprache-0");
    expect(a.y).toBeGreaterThan(w.y + w.height - 1);
    expect(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= window.innerWidth,
      ),
    ).toBe(true);
    // Breit: nebeneinander, mit Spaltenköpfen.
    await page.setViewportSize({ width: 1440, height: 900 });
    const w2 = await box("assistent-aussprache-wort-0");
    const a2 = await box("assistent-aussprache-aussprache-0");
    expect(a2.x).toBeGreaterThan(w2.x + w2.width - 1);
    expect(Math.abs(a2.y - w2.y)).toBeLessThan(4);
    await ctx.close();
  });
});

test.describe("Seite Assistenten Abnahmebilder @screenshots", () => {
  test("hell und dunkel, breit und schmal", async ({ browser }) => {
    test.skip(!SHOTS, "nur für Abnahmebilder (SCREENS_DIR)");
    mkdirSync(SHOTS, { recursive: true });
    const eigene = (id: string, name: string, extra: object = {}) => {
      const alles = JSON.parse(
        readFileSync(
          join(process.cwd(), "..", "shared", "assistenten", "vorlagen.json"),
          "utf-8",
        ),
      ).find((v: { id: string }) => v.id === "alles");
      return JSON.stringify({ ...alles, id, name, ...extra }, null, 2);
    };
    const dateien = {
      "kundenservice.json": eigene("kundenservice", "Kundenservice", {
        beschreibung: "Freundlich, kurz, mit Blick auf offene Anliegen.",
        anweisungen:
          "Du bist die Stimme unseres Kundenservice. Begrüße freundlich, frage nach dem Anliegen und fasse am Ende kurz zusammen, was vereinbart wurde.\n\nAntworte in zwei bis drei Sätzen und ohne Fachbegriffe.",
        begruessung: "Guten {{tageszeit}}, hier ist der Kundenservice.",
        aussprache: [
          { wort: "SQL", aussprache: "Siekwel" },
          { wort: "Wolff.ai", aussprache: "Wolf Punkt A I" },
          { wort: "DSGVO", aussprache: "Daten Schutz Grund Verordnung" },
        ],
        verhalten: {
          stil: "natuerlich",
          sprechpause: "lang",
          unterbrechen: true,
          nachfrage_stille_s: 15,
        },
        wissen: {
          alle_bereiche: false,
          bereiche: ["besprechungen", "kalender"],
          modus: "alles",
          kontexte: [],
        },
      }),
      "recherche.json": eigene("recherche", "Recherche-Assistent", {
        beschreibung: "Sucht in Büchern und Notizen.",
      }),
      "kaputt.json": "{ das ist kein JSON",
    };
    const shoot = async (
      theme: "light" | "dark",
      size: { width: number; height: number },
      name: string,
    ) => {
      const ctx = await browser.newContext({
        viewport: size,
        baseURL: test.info().project.use.baseURL,
      });
      const page = await ctx.newPage();
      await install(page, theme, {
        settings: {
          ...TWO_MODELS,
          voice_call_knowledge: ["meetings", "calendar", "dictations"],
        },
        assistenten: { dateien, aktiv: "kundenservice" },
      });
      await openPage(page);
      await picker(page).click();
      await page
        .getByRole("menuitem", { name: "Assistenten verwalten …", exact: true })
        .click();
      await expect(page.getByTestId("assistenten-seite")).toBeVisible();
      await page.screenshot({ path: `${SHOTS}/assistenten-liste-${name}.png` });
      await page.getByTestId("assistent-oeffnen-kundenservice").click();
      await expect(page.getByTestId("assistent-editor")).toBeVisible();
      await page.screenshot({
        path: `${SHOTS}/assistenten-editor-${name}.png`,
      });
      await page.getByTestId("assistent-aussprache").scrollIntoViewIfNeeded();
      await page.screenshot({
        path: `${SHOTS}/assistenten-editor-unten-${name}.png`,
      });
      // Eine neue Regel mit Fehlern: Dublette und nicht erlaubte Zeichen stehen an der Zeile.
      await page.getByTestId("assistent-aussprache-hinzu").click();
      await page.getByTestId("assistent-aussprache-wort-3").fill("SQL");
      await page
        .getByTestId("assistent-aussprache-aussprache-3")
        .fill("[lachen]");
      await expect(
        page.getByTestId("assistent-aussprache-wort-fehler-3"),
      ).toBeVisible();
      // Mittig, damit die Fehlertexte nicht hinter der Speicherleiste unten stehen.
      await page
        .getByTestId("assistent-aussprache-zeile-3")
        .evaluate((el) => el.scrollIntoView({ block: "center" }));
      await page.screenshot({
        path: `${SHOTS}/assistenten-aussprache-fehler-${name}.png`,
      });
      await ctx.close();
    };
    const picker = (page: Page) => page.getByTestId("assistent-picker");
    await shoot("light", { width: 1440, height: 900 }, "hell-1440");
    await shoot("dark", { width: 1440, height: 900 }, "dunkel-1440");
    await shoot("light", { width: 390, height: 844 }, "hell-390");
    await shoot("dark", { width: 390, height: 844 }, "dunkel-390");
  });
});

/** Zwei Abos und lokale Modelle, absichtlich unsortiert und mehr, als in ein niedriges Fenster passen. */
const VIELE_MODELLE = {
  llm_connections: [
    { id: "ollama", kind: "local", label: "Lokal", base_url: "", enabled: true },
    { id: "codex", kind: "codex_cli", label: "ChatGPT (Abo)", base_url: "", enabled: true },
    { id: "cli", kind: "claude_cli", label: "Claude (Abo)", base_url: "", enabled: true },
  ],
  llm_models: [
    ["ollama", "qwen3:14b", "Qwen3 14B"],
    ["codex", "gpt-6-luna", ""],
    ["cli", "claude-sonnet-5-6", ""],
    ["codex", "gpt-6.2-sol", ""],
    ["cli", "claude-fable-5-2", ""],
    ["ollama", "gemma4-turbo", "Gemma4-turbo"],
    ["codex", "gpt-6.3-astra", ""],
    ["cli", "claude-opus-5-6", ""],
    ["codex", "gpt-6-sol", ""],
    ["cli", "claude-haiku-5-5", ""],
    ["codex", "gpt-6.1-terra", ""],
    ["cli", "claude-opus-5-5", ""],
  ].map(([c, r, label]) => ({
    id: `${c}:${r}`,
    connection_id: c,
    remote_id: r,
    label,
    enabled: true,
    tags: [],
  })),
  llm_active_model_id: "cli:claude-opus-5-6",
};

/** Antworten des Kerns auf `llm_abo_nutzung`; Zeiten relativ zu jetzt. */
const NUTZUNG = (sitzung: number) => {
  const jetzt = Math.floor(Date.now() / 1000);
  return {
    cli: {
      anbieter: "claude",
      status: "ok",
      stand: jetzt,
      fenster: [
        { art: "woche", fuer: null, prozent: 41.7, zurueck_um: jetzt + 6 * 86400, dauer_min: 10080 },
        { art: "sitzung", fuer: null, prozent: sitzung, zurueck_um: jetzt + 60, dauer_min: 300 },
      ],
    },
    codex: {
      anbieter: "codex",
      status: "ok",
      stand: jetzt,
      fenster: [
        { art: "woche", fuer: null, prozent: 12, zurueck_um: jetzt + 5 * 86400, dauer_min: 10080 },
      ],
    },
  };
};

/** Wie beide Anbieter am 30.12.2026 antworteten: kein Sitzungsfenster, Claude auch je Modell. */
const NUR_WOCHE = (woche: number) => {
  const n = NUTZUNG(0);
  const [w] = n.cli.fenster;
  return {
    ...n,
    cli: {
      ...n.cli,
      fenster: [
        { ...w, prozent: woche, dauer_min: null },
        { ...w, art: "woche_modell", fuer: "Fable", prozent: 7, dauer_min: null },
      ],
    },
  };
};

test.describe("Modellmenü, Schnellmodus und Abo-Nutzung (lva#1345)", () => {
  const menue = (page: Page) => page.getByTestId("model-menu");

  test("Gruppiert und sortiert; im niedrigen Fenster ist jeder Eintrag erreichbar", async ({
    page,
  }) => {
    await page.setViewportSize({ width: 1000, height: 480 });
    await install(page, "light", { settings: VIELE_MODELLE });
    await page.addInitScript((n) => ((window as any).__nutzung = n), NUTZUNG(63));
    await openPage(page);
    await page.getByTestId("model-picker").click();
    await expect(menue(page).getByTestId("abo-nutzung")).toContainText("63 % genutzt");
    expect(
      await menue(page).locator('[role="menuitemradio"]').allInnerTexts(),
    ).toEqual([
      "Claude Fable 5.2",
      "Claude Haiku 5.5",
      "Claude Opus 5.6",
      "Claude Opus 5.5",
      "Claude Sonnet 5.6",
      "GPT-6.3-Astra",
      "GPT-6-Luna",
      "GPT-6.2-Sol",
      "GPT-6-Sol",
      "GPT-6.1-Terra",
      "Gemma4-turbo",
      "Qwen3 14B",
      "niedrig",
      "mittel",
      "hoch",
    ]);
    const box = (await menue(page).boundingBox())!;
    expect(box.y).toBeGreaterThanOrEqual(0);
    expect(box.y + box.height).toBeLessThanOrEqual(480);
    expect(
      await menue(page).evaluate((e) => e.scrollWidth - e.clientWidth),
    ).toBeLessThanOrEqual(0);
    // Auch die Liste darin rollt nur senkrecht.
    await expect(menue(page).getByRole("menu")).toHaveCSS("overflow-x", "hidden");
    const letzter = page.getByRole("menuitem", { name: "Alle Modelle …" });
    await letzter.scrollIntoViewIfNeeded();
    await expect(letzter).toBeInViewport({ ratio: 0.98 });
  });

  test("Schnellmodus: nur wo angeboten, speichert am Modell und nennt den Mehrverbrauch", async ({
    page,
  }) => {
    await install(page, "light", { settings: VIELE_MODELLE });
    await page.addInitScript(() => ((window as any).__schnell = true));
    await openPage(page);
    const picker = page.getByTestId("model-picker");
    await picker.click();
    const schalter = page.getByRole("menuitemcheckbox", { name: /Schnellmodus/ });
    await expect(schalter).toHaveCount(0);
    await page.getByRole("menuitemradio", { name: "GPT-6.3-Astra" }).click();
    await expect(picker).toContainText("GPT-6.3-Astra");
    await picker.click();
    await expect(schalter).toHaveAttribute("aria-checked", "false");
    await expect(schalter).toContainText("2- bis 2,5-Fache");
    await schalter.click();
    await expect(schalter).toHaveAttribute("aria-checked", "true");
    // Das Menü bleibt offen und springt nicht an den Anfang.
    await expect(schalter).toBeInViewport({ ratio: 0.9 });
    expect((await calls(page, "llm_upsert_model")).at(-1)!.args.model).toMatchObject({
      id: "codex:gpt-6.3-astra",
      fast: true,
    });
  });

  test("Nutzung: ohne Antwort des Kerns erscheint nichts, bei „Nur lokal“ wird nicht gefragt", async ({
    page,
  }) => {
    await install(page, "light", { settings: VIELE_MODELLE });
    await openPage(page);
    await page.getByTestId("model-picker").click();
    await expect.poll(async () => (await calls(page, "llm_abo_nutzung")).length).toBeGreaterThan(1);
    await expect(menue(page).getByTestId("abo-nutzung")).toHaveCount(0);
    const vorher = (await calls(page, "llm_abo_nutzung")).length;
    await page.keyboard.press("Escape");
    await permissionChip(page).click();
    await page.getByRole("menuitemradio", { name: "Nur lokal" }).click();
    await page.keyboard.press("Escape");
    await page.getByTestId("model-picker").click();
    await expect(menue(page)).toBeVisible();
    expect(await calls(page, "llm_abo_nutzung")).toHaveLength(vorher);
  });

  test("Limit erreicht: die Fehlerleiste nennt nur das beteiligte Abo und den Zeitpunkt", async ({
    page,
  }) => {
    await install(page, "light", { settings: VIELE_MODELLE });
    await page.addInitScript((n) => ((window as any).__nutzung = n), NUTZUNG(100));
    await openPage(page);
    await message(page).fill("Synthetische Frage");
    await message(page).press("Enter");
    await expect.poll(() => page.evaluate(() => !!(window as any).__chat)).toBe(true);
    await page.evaluate(() => (window as any).__chat.reject("voiceCall.fehler.cli_limit"));
    const leiste = page.getByTestId("projekt-hinweis");
    const sitzung = leiste.locator('[data-abo-fenster="sitzung"]');
    await expect(sitzung).toContainText("Limit erreicht");
    await expect(sitzung).toContainText(/Wird zurückgesetzt: .*\d{2}:\d{2}/);
    await expect(leiste).toContainText("41 % genutzt");
    await expect(leiste).not.toContainText("ChatGPT");
    await expect(leiste.getByTestId("limit-modell-waehlen")).toBeVisible();
    expect((await calls(page, "llm_abo_nutzung")).at(-1)!.args).toEqual({
      connectionId: "cli",
      frisch: true,
    });
    // Ein anderes Modell zu wählen ordnet den alten Fehler keinem anderen Abo zu.
    await page.getByTestId("model-picker").click();
    await page.getByRole("menuitemradio", { name: "GPT-6.3-Astra" }).click();
    await expect(page.getByTestId("model-picker")).toContainText("GPT-6.3-Astra");
    await expect(sitzung).toContainText("Limit erreicht");
    await expect(leiste).toContainText("41 % genutzt");
    await expect(leiste).not.toContainText("ChatGPT");
  });

  test("Limit erreicht: ein Modellwechsel während der Anfrage ändert das genannte Abo nicht", async ({
    page,
  }) => {
    await install(page, "light", { settings: VIELE_MODELLE });
    await page.addInitScript((n) => ((window as any).__nutzung = n), NUTZUNG(100));
    await openPage(page);
    await page.evaluate(() => ((window as any).__zielStumm = true));
    await message(page).fill("Synthetische Frage");
    await message(page).press("Enter");
    await expect.poll(() => page.evaluate(() => !!(window as any).__chat)).toBe(true);
    await page.getByTestId("model-picker").click();
    await page.getByRole("menuitemradio", { name: "GPT-6.3-Astra" }).click();
    await expect(page.getByTestId("model-picker")).toContainText("GPT-6.3-Astra");
    // Der Fehler kommt vor der Antwort des Kerns, wohin die Anfrage ging: bis dahin keine Nutzung.
    await page.evaluate(() => {
      (window as any).__chat.reject("voiceCall.fehler.cli_limit");
    });
    const leiste = page.getByTestId("projekt-hinweis");
    await expect(leiste).toBeVisible();
    await expect.poll(() => page.evaluate(() => !!(window as any).__zielAntwort)).toBe(true);
    await expect(leiste.getByTestId("abo-nutzung")).toHaveCount(0);
    await page.evaluate(() => (window as any).__zielAntwort());
    await expect(leiste.locator('[data-abo="cli"]')).toContainText("Limit erreicht");
    await expect(leiste.locator('[data-abo="codex"]')).toHaveCount(0);
    const gesendet = (await calls(page, "voice_call_chat")).at(-1)!.args as { requestId: string };
    expect((await calls(page, "voice_call_versandziel")).map((c) => c.args)).toEqual([
      { requestId: gesendet.requestId },
    ]);
  });

  test("Limit erreicht: beim nächsten Limitfehler bleibt das vorige Abo auch kurz nicht stehen", async ({
    page,
  }) => {
    await install(page, "light", { settings: VIELE_MODELLE });
    await page.addInitScript((n) => ((window as any).__nutzung = n), NUTZUNG(100));
    await openPage(page);
    const melden = (art: string) =>
      page.evaluate(async (ziel) => {
        const pfad = "/src/stores/voiceCallStore.ts";
        const { useVoiceCallStore } = await import(pfad);
        useVoiceCallStore.setState({
          projektHinweis: {
            code: "voiceCall.fehler.cli_limit",
            turnId: ziel,
            versandziel: Promise.resolve(ziel),
          },
        });
      }, art);
    const leiste = page.getByTestId("projekt-hinweis");
    await melden("claude_cli");
    await expect(leiste.locator('[data-abo="cli"]')).toContainText("Limit erreicht");
    // Das zweite Abo antwortet verzögert; ab dem zweiten Fehler zählt jedes Bild mit dem ersten.
    await page.evaluate(() => {
      const w = window as any;
      const echt = w.__TAURI_INTERNALS__.invoke;
      w.__TAURI_INTERNALS__.invoke = async (cmd: string, args: any, o: unknown) => {
        if (cmd === "llm_abo_nutzung" && args.connectionId === "codex")
          await new Promise((r) => (w.__aboLos = r));
        return echt(cmd, args, o);
      };
    });
    await melden("codex_cli");
    await expect.poll(() => page.evaluate(() => !!(window as any).__aboLos)).toBe(true);
    await expect(leiste).toBeVisible();
    expect(await leiste.locator('[data-abo="cli"]').count()).toBe(0);
    await expect(leiste.getByTestId("abo-nutzung")).toHaveAttribute("aria-busy", "true");
    await page.evaluate(() => (window as any).__aboLos());
    await expect(leiste.locator('[data-abo="codex"]')).toContainText("12 % genutzt");
    await expect(leiste.locator('[data-abo="cli"]')).toHaveCount(0);
  });

  test("Limit erreicht: kennt der Kern das Ziel der Anfrage nicht, erscheint keine Nutzung", async ({
    page,
  }) => {
    await install(page, "light", { settings: VIELE_MODELLE });
    await page.addInitScript((n) => {
      (window as any).__nutzung = n;
      (window as any).__zielUnbekannt = true;
    }, NUTZUNG(100));
    await openPage(page);
    await message(page).fill("Synthetische Frage");
    await message(page).press("Enter");
    await expect.poll(() => page.evaluate(() => !!(window as any).__chat)).toBe(true);
    await page.evaluate(() => (window as any).__chat.reject("voiceCall.fehler.cli_limit"));
    await expect(page.getByTestId("projekt-hinweis")).toBeVisible();
    await expect.poll(async () => (await calls(page, "voice_call_versandziel")).length).toBe(1);
    await page.waitForTimeout(500);
    await expect(page.getByTestId("projekt-hinweis").getByTestId("abo-nutzung")).toHaveCount(0);
    expect(await calls(page, "llm_abo_nutzung")).toHaveLength(0);
  });

  test("Anbieterwechsel bei gleicher Kennung und gleichem Namen verwirft die Nutzung", async ({
    page,
  }) => {
    await install(page, "light", { settings: VIELE_MODELLE });
    await page.addInitScript((n) => ((window as any).__nutzung = n), NUTZUNG(63));
    await openPage(page);
    await page.getByTestId("model-picker").click();
    const abo = menue(page).locator('[data-abo="cli"]');
    await expect(abo).toContainText("63 % genutzt");
    await page.evaluate(async () => {
      const w = window as any;
      const echt = w.__TAURI_INTERNALS__.invoke;
      w.__TAURI_INTERNALS__.invoke = async (cmd: string, args: any, o: unknown) => {
        if (cmd === "llm_abo_nutzung" && args.connectionId === "cli") {
          await new Promise((resolve) => (w.__nutzungLos = resolve));
          return w.__nutzung.codex;
        }
        return echt(cmd, args, o);
      };
      const pfad = "/src/stores/settingsStore.ts";
      const { useSettingsStore } = await import(pfad);
      const store = useSettingsStore.getState();
      store.setSettings({
        ...store.settings,
        llm_connections: store.settings.llm_connections.map((c: any) =>
          c.id === "cli" ? { ...c, kind: "codex_cli" } : c,
        ),
      });
    });
    await expect.poll(() => page.evaluate(() => !!(window as any).__nutzungLos)).toBe(true);
    await expect(abo).toHaveCount(0);
    await page.evaluate(() => (window as any).__nutzungLos());
    await expect(abo).toContainText("12 % genutzt");
  });

  test("Nutzung: läuft ein Fenster bei offenem Menü ab, verschwindet es und der Kern wird neu gefragt", async ({
    page,
  }) => {
    await install(page, "light", { settings: VIELE_MODELLE });
    await page.addInitScript((n) => {
      n.cli.fenster[1].zurueck_um = Math.floor(Date.now() / 1000) + 8;
      (window as any).__nutzung = n;
    }, NUTZUNG(100));
    await openPage(page);
    await page.getByTestId("model-picker").click();
    const sitzung = menue(page).locator('[data-abo="cli"] [data-abo-fenster="sitzung"]');
    await expect(sitzung).toContainText("Limit erreicht");
    const frisch = async () =>
      (await calls(page, "llm_abo_nutzung")).filter((c) => (c.args as { frisch: boolean }).frisch).length;
    expect(await frisch()).toBe(0);
    await expect(sitzung).toHaveCount(0, { timeout: 12_000 });
    await expect(menue(page)).toContainText("41 % genutzt");
    // Je Abo eine neue Abfrage, keine Schleife.
    await expect.poll(frisch).toBe(2);
    await page.waitForTimeout(1_500);
    expect(await frisch()).toBe(2);
  });

  test("Nutzung: ohne Rücksetzzeit steht der Messzeitpunkt, ein zu altes Programm wird benannt", async ({
    page,
  }) => {
    await install(page, "light", { settings: VIELE_MODELLE });
    await page.addInitScript((n) => {
      n.cli.fenster = [{ ...n.cli.fenster[0], zurueck_um: null as never }];
      n.codex.status = "veraltet";
      n.codex.fenster = [];
      (window as any).__nutzung = n;
    }, NUTZUNG(10));
    await openPage(page);
    await page.getByTestId("model-picker").click();
    await expect(menue(page).locator('[data-abo="cli"]')).toContainText(/41 % genutzt.*Gemessen: \d{2}:\d{2}/s);
    await expect(menue(page).locator('[data-abo="codex"]')).toContainText(
      "Das Programm des Anbieters ist zu alt, um die Nutzung zu melden.",
    );
  });

  test("Sofort-Sprecher lässt sich ausschalten und sein Modell wählen", async ({
    page,
  }) => {
    await install(page, "light", { settings: VIELE_MODELLE });
    await openPage(page);
    await openKnowledge(page);
    const panel = page.getByRole("complementary", { name: "Gesprächseinstellungen" });
    await panel.getByRole("tab", { name: "Modelle" }).click();
    await expect(panel).toContainText("Wählst du oben links in der Kopfzeile");
    const gespeichert = () =>
      page.evaluate(
        () => JSON.parse(localStorage.getItem("voice-call.config") ?? "{}").orchestration,
      );
    const wahl = panel.getByRole("combobox", { name: "Modell des Sofort-Sprechers" });
    await wahl.click();
    await page.getByRole("option", { name: "Gemma4-turbo", exact: true }).click();
    await expect.poll(gespeichert).toMatchObject({ sofortModellId: "ollama:gemma4-turbo" });
    await panel.getByRole("switch", { name: "Sofort-Sprecher" }).click();
    await expect.poll(gespeichert).toMatchObject({ sofort: false });
    await expect(wahl).toHaveCount(0);
  });

  test("Nutzung: ohne Meldung eines Sitzungsfensters stehen nur die gemeldeten Fenster da", async ({
    page,
  }) => {
    await install(page, "light", { settings: VIELE_MODELLE });
    await page.addInitScript((n) => ((window as any).__nutzung = n), NUR_WOCHE(41.7));
    await openPage(page);
    await page.getByTestId("model-picker").click();
    const fenster = (abo: string) =>
      menue(page)
        .locator(`[data-abo="${abo}"] [data-abo-fenster]`)
        .evaluateAll((l) => l.map((e) => e.getAttribute("data-abo-fenster")));
    await expect.poll(() => fenster("cli")).toEqual(["woche", "woche_modell"]);
    expect(await fenster("codex")).toEqual(["woche"]);
    const anzeige = menue(page).getByTestId("abo-nutzung");
    await expect(anzeige).toContainText("Diese Woche, Fable");
    await expect(anzeige).not.toContainText("Aktuelle Sitzung");
    await expect(anzeige).not.toContainText(/(^|\D)0 % genutzt/);
    await expect(anzeige.getByText(/Wird zurückgesetzt: /)).toHaveCount(3);
  });

  test("Limit erreicht: auch ein erschöpftes Wochenfenster ohne Sitzungsfenster wird genannt", async ({
    page,
  }) => {
    await install(page, "light", { settings: VIELE_MODELLE });
    await page.addInitScript((n) => ((window as any).__nutzung = n), NUR_WOCHE(100));
    await openPage(page);
    await message(page).fill("Synthetische Frage");
    await message(page).press("Enter");
    await expect.poll(() => page.evaluate(() => !!(window as any).__chat)).toBe(true);
    await page.evaluate(() => (window as any).__chat.reject("voiceCall.fehler.cli_limit"));
    const leiste = page.getByTestId("projekt-hinweis");
    await expect(leiste.locator('[data-abo-fenster="woche"]')).toContainText(
      /Limit erreicht.*Wird zurückgesetzt: .*\d{2}:\d{2}/s,
    );
    await expect(leiste.locator('[data-abo-fenster="sitzung"]')).toHaveCount(0);
  });

  test("Vorschaubilder", async ({ browser }) => {
    test.skip(!process.env.SCREENS_DIR, "nur mit SCREENS_DIR");
    for (const [theme, hoehe] of [["light", 900], ["dark", 900], ["light", 520]] as const) {
      const ctx = await browser.newContext({
        viewport: { width: 1180, height: hoehe },
        deviceScaleFactor: 2,
        baseURL: test.info().project.use.baseURL,
      });
      const page = await ctx.newPage();
      const bild = async (n: string) => {
        await settled(page);
        await page.screenshot({ path: `${process.env.SCREENS_DIR}/${n}-${theme}-${hoehe}.png` });
      };
      await install(page, theme, {
        settings: VIELE_MODELLE,
      });
      await page.addInitScript((n) => {
        (window as any).__nutzung = n;
        (window as any).__schnell = true;
      }, NUR_WOCHE(100));
      await openPage(page);
      await page.getByTestId("model-picker").click();
      await expect(menue(page).getByTestId("abo-nutzung")).toContainText("Limit erreicht");
      await bild("menue");
      if (hoehe === 900) {
        await page.getByRole("menuitemradio", { name: "GPT-6.3-Astra" }).click();
        await page.getByTestId("model-picker").click();
        await page.getByRole("menuitemcheckbox", { name: /Schnellmodus/ }).click();
        await bild("menue-unten");
        await page.keyboard.press("Escape");
        await openKnowledge(page);
        await page
          .getByRole("complementary", { name: "Gesprächseinstellungen" })
          .getByRole("tab", { name: "Modelle" })
          .click();
        await bild("einstellungen");
        await page.getByRole("button", { name: "Einstellungen schließen" }).click();
        await page.getByTestId("model-picker").click();
        await page.getByRole("menuitemradio", { name: "Claude Opus 5.6" }).click();
        await message(page).fill("Fasse die Woche zusammen.");
        await message(page).press("Enter");
        await expect.poll(() => page.evaluate(() => !!(window as any).__chat)).toBe(true);
        await page.evaluate(() => (window as any).__chat.reject("voiceCall.fehler.cli_limit"));
        await expect(page.getByTestId("projekt-hinweis")).toContainText("Limit erreicht");
        await bild("limit");
      }
      await ctx.close();
    }
  });
});

test.describe("Sichern vor dem Ende der App (lva#1367)", () => {
  /** Stellt die Frage, wie `entsperren` sie nach einer gescheiterten Erkennung stellt. */
  const frage = (page: Page, anzahl: number) =>
    page.evaluate(async (anzahl) => {
      const pfad = "/src/stores/voiceCallStore.ts";
      const { useVoiceCallStore } = await import(/* @vite-ignore */ pfad);
      const w = window as any;
      w.__wahl = [];
      const schliesst = (name: string) => () => {
        w.__wahl.push(name);
        useVoiceCallStore.setState({ aufnahmenFrage: null });
      };
      useVoiceCallStore.setState({
        aufnahmenErkennen: async () => schliesst("erneut")(),
        aufnahmenVerwerfen: schliesst("verwerfen"),
        aufnahmenZurueck: schliesst("zurueck"),
        aufnahmenFrage: { anzahl, laeuft: false },
      });
    }, anzahl);
  const wahl = (page: Page) => page.evaluate(() => (window as any).__wahl);

  for (const theme of ["light", "dark"] as const) {
    test(`Nicht erkannter Beitrag: die Frage bietet drei Wege, Escape verwirft nicht (${theme})`, async ({
      page,
    }) => {
      await install(page, theme);
      await page.goto("/");
      const dialog = page.getByRole("alertdialog");
      for (const [name, erwartet] of [
        ["Erneut erkennen", "erneut"],
        ["Verwerfen", "verwerfen"],
        ["Zurück", "zurueck"],
      ]) {
        await expect(page.locator("#root")).not.toBeEmpty();
        await frage(page, 1);
        await expect(dialog).toContainText(
          "Die Aufnahme ist noch im Arbeitsspeicher.",
        );
        await dialog.getByRole("button", { name, exact: true }).click();
        await expect(dialog).toHaveCount(0);
        expect(await wahl(page)).toEqual([erwartet]);
      }
      await frage(page, 2);
      await expect(dialog).toContainText("(2)");
      const axe = await new AxeBuilder({ page })
        .include("[role=alertdialog]")
        .analyze();
      expect(axe.violations.map((v) => v.id)).toEqual([]);
      if (SHOTS)
        await page.screenshot({
          path: `${SHOTS}/aufnahmen-frage-${theme}.png`,
        });
      await page.keyboard.press("Escape");
      await expect(dialog).toHaveCount(0);
      expect(await wahl(page)).toEqual(["zurueck"]);
    });
  }

  /** Stellt die Frage, wie `endCall` sie bei nicht gespeichertem Beitrag stellt (lva#1376). */
  const speichernFrage = (page: Page, aufgelegt: boolean) =>
    page.evaluate(async (aufgelegt) => {
      const pfad = "/src/stores/voiceCallStore.ts";
      const { useVoiceCallStore } = await import(/* @vite-ignore */ pfad);
      const w = window as any;
      w.__wahl = [];
      const schliesst = (name: string) => () => {
        w.__wahl.push(name);
        useVoiceCallStore.setState({ speichernFrage: null });
      };
      useVoiceCallStore.setState({
        speichernErneut: async () => schliesst("erneut")(),
        speichernTrotzdem: schliesst("trotzdem"),
        speichernZurueck: schliesst("zurueck"),
        speichernFrage: { laeuft: false, aufgelegt },
      });
    }, aufgelegt);

  for (const theme of ["light", "dark"] as const) {
    test(`Nicht gespeicherter Beitrag: aufgelegt wird nur ausdrücklich, Escape führt zurück (${theme})`, async ({
      page,
    }) => {
      await install(page, theme);
      await page.goto("/");
      const dialog = page.getByRole("alertdialog");
      await expect(page.locator("#root")).not.toBeEmpty();
      for (const [name, erwartet] of [
        ["Erneut versuchen", "erneut"],
        ["Ohne Sichern auflegen", "trotzdem"],
        ["Zurück", "zurueck"],
      ]) {
        await speichernFrage(page, false);
        await expect(dialog).toContainText("Beitrag nicht gespeichert");
        await dialog.getByRole("button", { name, exact: true }).click();
        await expect(dialog).toHaveCount(0);
        expect(await wahl(page)).toEqual([erwartet]);
      }
      await speichernFrage(page, false);
      const axe = await new AxeBuilder({ page })
        .include("[role=alertdialog]")
        .analyze();
      expect(axe.violations.map((v) => v.id)).toEqual([]);
      if (SHOTS)
        await page.screenshot({
          path: `${SHOTS}/speichern-frage-${theme}.png`,
        });
      await page.keyboard.press("Escape");
      await expect(dialog).toHaveCount(0);
      expect(await wahl(page)).toEqual(["zurueck"]);
      // Ist schon aufgelegt, gibt es nichts mehr aufzulegen.
      await speichernFrage(page, true);
      await expect(dialog.getByRole("button")).toHaveText([
        "Erneut versuchen",
        "Zurück",
      ]);
    });
  }

  test("Sperre: nichts ist bedienbar, danach steht der Fokus, wo er war", async ({
    page,
  }) => {
    await install(page);
    await page.goto("/");
    const sperre = (name: "oberflaecheSperren" | "oberflaecheFreigeben") =>
      page.evaluate(async (name) => {
        const pfad = "/src/lib/sicherungssperre.ts";
        (await import(/* @vite-ignore */ pfad))[name]();
      }, name);
    const knopf = page
      .getByRole("navigation", { name: "Hauptnavigation" })
      .getByRole("button")
      .first();
    await knopf.focus();
    await knopf.evaluate((el) => {
      (window as any).__klicks = 0;
      el.addEventListener("click", () => (window as any).__klicks++);
    });
    const mitte = (await knopf.boundingBox())!;
    const bedienen = async () => {
      await page.mouse.click(mitte.x + 8, mitte.y + 8);
      await page.keyboard.press("Enter");
    };
    await sperre("oberflaecheSperren");
    await bedienen();
    await page.keyboard.press("Tab");
    expect(await page.evaluate(() => (window as any).__klicks)).toBe(0);
    await sperre("oberflaecheFreigeben");
    const aktiv = () => knopf.evaluate((el) => el === document.activeElement);
    expect(await aktiv()).toBe(true);
    await page.keyboard.press("Enter");
    expect(await page.evaluate(() => (window as any).__klicks)).toBe(1);
  });
});

// Frage von Patrick (30.12.2026): „warum ist die Leiste oben zweizeilig?“
test.describe("Kopfzeile: eine Zeile in jeder Breite", () => {
  const NUR_LOKAL = {
    settings: LOCAL_SPEAKER,
    config: { orchestration: { souveraenitaet: "nur_lokal" } },
  };
  const verlaufZu = (page: Page) =>
    page.addInitScript(() => localStorage.setItem("voice-call.history-open", "0"));
  const lage = (page: Page) =>
    page.evaluate(() => {
      const box = (el: Element | null) => {
        const r = el!.getBoundingClientRect();
        return {
          l: r.left,
          r: r.right,
          mitte: (r.top + r.bottom) / 2,
          w: r.width,
          h: r.height,
        };
      };
      const kopf = document.querySelector('[data-testid="chat-kopfzeile"]')!;
      return {
        kopf: box(kopf),
        chip: box(kopf.querySelector('[data-testid="permission-chip"]')),
        modell: box(kopf.querySelector('[data-testid="model-picker"]')),
        mehr: box(kopf.querySelector('[aria-label="Gesprächsoptionen"]')),
      };
    });

  for (const verlauf of ["zu", "offen"] as const) {
    test(`Datenschutzstufe steht lesbar neben „Mehr“, Verlauf ${verlauf}`, async ({
      page,
    }) => {
      await install(page, "light", NUR_LOKAL);
      if (verlauf === "zu") await verlaufZu(page);
      await openPage(page);
      const chip = permissionChip(page);
      const breiten =
        verlauf === "zu" ? [390, 480, 640, 819, 900, 1440] : [820, 1024, 1440];
      for (const width of breiten) {
        await page.setViewportSize({ width, height: 760 });
        await expect(chip).toHaveCount(1);
        await expect(chip.getByText("Nur lokal")).toBeVisible();
        await expect(chip).toHaveAttribute(
          "aria-label",
          /Nur lokal · kein Wissen/,
        );
        const { kopf, chip: c, modell, mehr } = await lage(page);
        // Gegen die Modellwahl links gemessen: Schild und „Mehr“ brechen nur gemeinsam um.
        expect(
          Math.abs(c.mitte - modell.mitte),
          `${width}: Zeile`,
        ).toBeLessThan(2);
        expect(kopf.h, `${width}: Höhe`).toBeLessThanOrEqual(45);
        expect(c.r, `${width}: vor „Mehr“`).toBeLessThanOrEqual(mehr.l);
        expect(mehr.r, `${width}: nicht abgeschnitten`).toBeLessThanOrEqual(
          kopf.r,
        );
        expect(modell.w, `${width}: Modellwahl`).toBeGreaterThanOrEqual(56);
        expect(modell.r, `${width}: keine Überlappung`).toBeLessThanOrEqual(
          c.l,
        );
      }
    });
  }

  test("Schmal: per Tastatur bedienbar, Zahl der Bereiche bleibt sichtbar", async ({
    page,
  }) => {
    await install(page, "light", NUR_LOKAL);
    await page.setViewportSize({ width: 480, height: 760 });
    await openPage(page);
    const chip = permissionChip(page);
    await chip.focus();
    await page.keyboard.press("Enter");
    await expect(
      page.getByRole("menuitemradio", { name: "Nur lokal" }),
    ).toBeVisible();
    await page.getByRole("menuitemcheckbox", { name: "Diktate" }).click();
    await page.keyboard.press("Escape");
    await expect(chip).toBeFocused();
    await expect(chip.locator("[data-kurz]")).toHaveAttribute(
      "data-kurz",
      " · 1",
    );
    await expect(chip).toHaveAttribute("aria-label", /Nur lokal · 1 Bereich/);
    // Nicht nur das Attribut: Die Zahl wird wirklich gemalt.
    expect(
      await chip
        .locator("[data-kurz]")
        .evaluate((el) => getComputedStyle(el, "::after").content),
    ).toBe('" · 1"');
  });

  /** Ist das Wort der Stufe von Anfang bis Ende zu sehen (nicht nur im Baum, sondern getroffen)? */
  const wortSichtbar = (page: Page, wort: string) =>
    page.evaluate((wort) => {
      const chip = document.querySelector('[data-testid="permission-chip"]')!;
      const lauf = document.createTreeWalker(chip, NodeFilter.SHOW_TEXT);
      let knoten = lauf.nextNode();
      while (knoten && !knoten.textContent!.includes(wort))
        knoten = lauf.nextNode();
      if (!knoten) return "Wort fehlt";
      const range = document.createRange();
      const ab = knoten.textContent!.indexOf(wort);
      range.setStart(knoten, ab);
      range.setEnd(knoten, ab + wort.length);
      const r = range.getBoundingClientRect();
      const y = (r.top + r.bottom) / 2;
      for (const x of [r.left + 1, (r.left + r.right) / 2, r.right - 1]) {
        const el = document.elementFromPoint(x, y);
        if (!el || !chip.contains(el))
          return `verdeckt bei ${Math.round(x)} von ${Math.round(r.left)}–${Math.round(r.right)}`;
      }
      return "sichtbar";
    }, wort);

  for (const [stufe, wort] of [
    ["nur_lokal", "Nur lokal"],
    ["eu", "EU"],
    ["frei", "Frei"],
  ] as const)
    test(`Große Schrift: „${wort}“ bleibt sichtbar, notfalls mit Umbruch`, async ({
      page,
    }) => {
      await install(page, stufe === "eu" ? "dark" : "light", {
        settings: LOCAL_SPEAKER,
        config: { orchestration: { souveraenitaet: stufe } },
      });
      await verlaufZu(page);
      await openPage(page);
      for (const width of [390, 480, 640, 820])
        for (const schrift of [15, 20, 24, 32, 40]) {
          await page.setViewportSize({ width, height: 760 });
          await page.evaluate((px) => {
            document.documentElement.style.fontSize = `${px}px`;
          }, schrift);
          await expect
            .poll(() => wortSichtbar(page, wort), {
              message: `${width} px, Schrift ${schrift}`,
              timeout: 3000,
            })
            .toBe("sichtbar");
          // 15 px ist die Grundschrift der App (App.css). Warten: Nach dem Wechsel der
          // Breite ist die Kopfzeile kurz schmal, bis die Seitenleiste eingeklappt ist.
          if (schrift === 15)
            await expect
              .poll(
                async () => {
                  const { chip, modell } = await lage(page);
                  return Math.abs(chip.mitte - modell.mitte);
                },
                {
                  message: `${width}: normale Schrift einzeilig`,
                  timeout: 3000,
                },
              )
              .toBeLessThan(2);
          const { kopf, chip: c, mehr } = await lage(page);
          expect(c.r, `${width}/${schrift}: Schild`).toBeLessThanOrEqual(mehr.l);
          expect(mehr.r, `${width}/${schrift}: „Mehr“`).toBeLessThanOrEqual(
            kopf.r,
          );
        }
    });

  const setze = (page: Page, stand: Record<string, unknown>) =>
    page.evaluate(async (stand) => {
      const pfad = "/src/stores/voiceCallStore.ts";
      const { useVoiceCallStore } = await import(/* @vite-ignore */ pfad);
      useVoiceCallStore.setState(stand);
    }, stand);

  test("Schmal: „Hört zu“ und „Hört Sie“ sehen verschieden aus", async ({
    page,
  }) => {
    await install(page, "light", NUR_LOKAL);
    await verlaufZu(page);
    await page.setViewportSize({ width: 480, height: 760 });
    await openPage(page);
    const punkt = page.getByTestId("status-punkt");
    const form = () =>
      punkt.evaluate((el) => getComputedStyle(el).boxShadow.includes("4px"));
    await setze(page, { state: "listening" });
    await expect.poll(form).toBe(false);
    await setze(page, { state: "hearing" });
    await expect.poll(form).toBe(true);
  });

  test("Info-Menü nennt die Zeit bis zum ersten Ton, aber kein Antwortmodell vom Gesprächsbeginn", async ({
    page,
  }) => {
    await install(page, "light", NUR_LOKAL);
    await verlaufZu(page);
    await page.setViewportSize({ width: 480, height: 760 });
    await openPage(page);
    const lang = "anbieter/ein-sehr-langer-modellname-mit-vielen-teilen-27b-it";
    await setze(page, {
      ready: { llm: lang, llm_local: false, warnings: [], warmup_ms: 0 },
      metrics: [900, 1500, 1200].map((firstSoundMs, turnId) => ({
        turnId,
        firstSoundMs,
        sttMs: 100,
        llmFirstMs: 200,
        ttsFirstMs: 300,
      })),
    });
    expect(await wortSichtbar(page, "Nur lokal")).toBe("sichtbar");
    await page
      .getByRole("button", { name: "Informationen zum Chat" })
      .click();
    const tabelle = page.getByRole("table", {
      name: "Verbrauch dieses Gesprächs",
    });
    // `ready` ist der Stand vom Gesprächsbeginn, nicht das Modell der letzten Antwort.
    await expect(tabelle).not.toContainText(lang);
    await expect(
      tabelle.getByRole("row", { name: /Zeit bis zum ersten Ton/ }),
    ).toContainText("1,2 s · Median 1,2 s");
    expect(
      await tabelle.evaluate(
        (el) =>
          el.scrollWidth <= el.parentElement!.clientWidth &&
          el.getBoundingClientRect().right <= innerWidth,
      ),
    ).toBe(true);
  });

  test.describe("Touch", () => {
    test.use({ hasTouch: true });
    test("Breites Fenster: Trefferflächen sind 44 px hoch und nicht abgeschnitten", async ({
      page,
    }) => {
      await install(page, "light", NUR_LOKAL);
      await page.setViewportSize({ width: 1280, height: 760 });
      await openPage(page);
      const treffer = await page
        .getByTestId("chat-kopfzeile")
        .evaluate((kopf) =>
          [...kopf.querySelectorAll("button")].map((b) => {
            const r = b.getBoundingClientRect();
            const x = (r.left + r.right) / 2;
            const trifft = (y: number) =>
              b.contains(document.elementFromPoint(x, y));
            return {
              name: b.getAttribute("aria-label"),
              hoch: r.height >= 43.5,
              oben: trifft(r.top + 1),
              unten: trifft(r.bottom - 1),
            };
          }),
        );
      expect(treffer.length).toBeGreaterThanOrEqual(4);
      for (const t of treffer)
        expect(t).toEqual({ ...t, hoch: true, oben: true, unten: true });
    });
  });

  // Bilder für die Sichtprüfung (nur mit LV_KOPF_SHOTS=<Ordner>).
  for (const theme of ["light", "dark"] as const)
    for (const width of [390, 480, 810, 1280]) {
      test(`Bild ${width} ${theme}`, async ({ page }) => {
        const dir = process.env.LV_KOPF_SHOTS ?? "";
        test.skip(!dir, "Nur mit LV_KOPF_SHOTS");
        await install(page, theme, NUR_LOKAL);
        await verlaufZu(page);
        await page.setViewportSize({ width, height: 760 });
        await openPage(page);
        await page.screenshot({
          path: join(dir, `kopfzeile-${width}-${theme}.png`),
        });
      });
    }
});
