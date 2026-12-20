import React, {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useTranslation } from "react-i18next";
import { Checkbox } from "@fluentui/react-components";
import { Loader2, Play, Square } from "lucide-react";
import {
  commands,
  type DraftCandidate,
  type DraftVersion,
  type KeyStatus,
  type OwnVoice,
  type PhononDraft,
  type PhononVoiceError,
} from "@/bindings";
import { Button } from "@/components/ui/Button";
import { Dialog } from "@/components/ui/Dialog";
import { Input } from "@/components/ui/Input";
import { Select } from "@/components/ui/Select";
import { Textarea } from "@/components/ui/Textarea";
import { stopSample } from "@/lib/voices/samplePlayer";
import {
  ACCENTS,
  AGES,
  CHARACTER_MAX,
  CHARACTER_MIN,
  DESIGN_LANGUAGES,
  DRAFT_NAME_MAX,
  FREE_TEXT_MAX,
  GENDERS,
  MOODS,
  PACES,
  PHONON_DESIGN_PRESETS,
  PITCHES,
  PROBE_MAX,
  PROMPT_MAX,
  ROLE_MAX,
  SAMPLES_DEFAULT,
  SAMPLES_MAX,
  SAMPLES_MIN,
  TIMBRES,
  buildPrompt,
  canAdopt,
  candidateExpired,
  clampCharacter,
  clampSamples,
  activate,
  begin,
  beginClose,
  beginDelete,
  busyOf,
  cancelBusy,
  closeGuard,
  createGuard,
  createLedger,
  deleteFailed,
  deleteSucceeded,
  emptyTraits,
  end,
  finishClose,
  isHidden,
  live,
  mayShow,
  mayWrite,
  openGuard,
  parseTraits,
  serializeTraits,
  startNet,
  weightOf,
  type ActionKind,
  type ActionTicket,
  type DesignPreset,
  type VoiceTraits,
} from "./phononDesignModel";
import { asPhononError } from "./phononVoicesModel";
import { DEFAULT_PREVIEW_KEY } from "./providerModel";
import {
  stopTry,
  toggleTry,
  tryKey,
  useTryingKey,
  type VoiceTryTarget,
} from "./voiceTry";

interface Props {
  open: boolean;
  /** „Bearbeiten“ an einer eigenen Stimme: deren Entwurf öffnen (oder anlegen). */
  voiceId: string | null;
  keyStatus: KeyStatus | null;
  onClose: () => void;
  /** Eine Version wurde als eigene Stimme gespeichert. */
  onPublished: (voice: OwnVoice) => void;
}

/** Ein gescheiterter Speicherversuch, der dem Nutzer die Wahl lässt (nichts geschieht von selbst). */
interface SaveProblem {
  message: string;
  fromClose: boolean;
}

type Res<T> =
  { status: "ok"; data: T } | { status: "error"; error: PhononVoiceError };

/** Was gerade läuft (sperrt die passenden Knöpfe, zeigt den Kreisel). */
type Busy =
  | null
  | "load"
  | "close"
  | "save"
  | "switch"
  | "generate"
  | "tune"
  | "publish"
  | `audition:${string}`
  | `adopt:${string}`;

interface Form {
  name: string;
  language: string;
  traits: VoiceTraits;
  manualPrompt: boolean;
  prompt: string;
  probeText: string;
}

const P = "tts.providers.phononDesign";
const TOUCH = "max-sm:min-h-[44px] pointer-coarse:min-h-[44px]";

const formOf = (d: PhononDraft): Form => {
  const doc = parseTraits(d.traits);
  const built = buildPrompt(doc.traits);
  return {
    name: d.name,
    language: d.language || "de",
    traits: doc.traits,
    manualPrompt: doc.manualPrompt || (d.prompt !== "" && d.prompt !== built),
    prompt: d.prompt || built,
    probeText: d.probe_text,
  };
};

const byUpdated = (a: PhononDraft, b: PhononDraft) =>
  b.updated_at.localeCompare(a.updated_at);

/** Ein Befehl, der ausnahmsweise wirft, liefert trotzdem ein Ergebnis. */
const run = <T,>(p: Promise<Res<T>>): Promise<Res<T>> =>
  p.catch((e) => ({ status: "error" as const, error: asPhononError(e) }));

const phononTarget = (path: string): VoiceTryTarget => ({
  kind: "provider",
  providerId: "phonon",
  voice: path,
});

/**
 * Stimmen-Designer für Phonon (lva#1235): eine Stimme aus Merkmalen, Rolle und
 * Freitext beschreiben, bei Gradium Kandidaten erzeugen und probehören, einen
 * Kandidaten als Version übernehmen, Versionen lokal mischen und im Charakter
 * verstärken, mit dem lokalen Phonon anhören und vergleichen, und eine Version
 * als eigene Stimme speichern. Nur „Kandidaten erzeugen“, „Neu anhören“ und
 * „Übernehmen“ gehen ins Netz (Gradium); alles andere bleibt auf dem Rechner.
 */
export const PhononDesigner: React.FC<Props> = ({
  open,
  voiceId,
  keyStatus,
  onClose,
  onPublished,
}) => {
  const { t, i18n } = useTranslation();
  const [drafts, setDrafts] = useState<PhononDraft[]>([]);
  const [draft, setDraft] = useState<PhononDraft | null>(null);
  const [form, setForm] = useState<Form | null>(null);
  // Zählt bei jedem Laden hoch: das Formular folgt dem Entwurf auch dann neu, wenn derselbe
  // Entwurf nach dem Öffnen wieder aktiv wird (verworfene Eingaben kommen nicht wieder).
  const [formEpoch, setFormEpoch] = useState(0);
  const [busy, setBusy] = useState<Busy>(null);
  const [error, setError] = useState<string | null>(null);
  // Speichern gescheitert: Meldung und ob es beim Schließen war (dann schließt „Erneut versuchen“
  // nach dem Speichern). Solange es besteht, bleiben Dialog und Eingaben stehen.
  const [saveProblem, setSaveProblem] = useState<SaveProblem | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [samples, setSamples] = useState(SAMPLES_DEFAULT);
  const [adoptAsk, setAdoptAsk] = useState<string | null>(null);
  const [deleteRemote, setDeleteRemote] = useState(true);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [renaming, setRenaming] = useState<{
    version: string;
    label: string;
  } | null>(null);
  const [tuneA, setTuneA] = useState<string>("");
  const [tuneB, setTuneB] = useState<string>("");
  const [tuneShare, setTuneShare] = useState(30);
  const [character, setCharacter] = useState(1);
  const [tuneLabel, setTuneLabel] = useState("");
  const [abA, setAbA] = useState<string>("");
  const [abB, setAbB] = useState<string>("");
  const [pubVersion, setPubVersion] = useState<string>("");
  const [pubName, setPubName] = useState("");
  const [askOverwrite, setAskOverwrite] = useState(false);
  const [paths, setPaths] = useState<Record<string, string>>({});
  const [playingCand, setPlayingCand] = useState<string | null>(null);
  const audio = useRef<{ el: HTMLAudioElement; url: string } | null>(null);
  // Nach dem Ende von A startet B von selbst; die Marke ist die des A/B-Klicks.
  const abQueue = useRef<{ version: string; ticket: ActionTicket } | null>(
    null,
  );
  const tryingKey = useTryingKey();
  const prevTrying = useRef<string | null>(null);
  // Gemeinsamer Zustand aller asynchronen Aktionen (Marken, Sperre `busy`, aktiver Entwurf).
  const guard = useRef(createGuard());
  // Die Entwurfsliste als Ref, damit Fortsetzungen nach einem `await` den neuesten Stand sehen.
  const draftsRef = useRef<PhononDraft[]>([]);
  // Gelöschte und gerade zu löschende Entwürfe: überlebt das Schließen des Dialogs. „Wird
  // gelöscht“ gilt ab der Bestätigung (nie mehr schreiben, nicht anzeigen), „gelöscht“ erst nach
  // einem erfolgreichen Löschbefehl (die Antwort einer Listenabfrage kann älter sein als die
  // Löschung).
  const ledger = useRef(createLedger());
  // Entwurf, nach dessen Aktivierung das Formular NICHT neu aus dem Entwurf geladen wird
  // („Als neuen Entwurf speichern“: das Formular bleibt, samt allem, was inzwischen getippt ist).
  const keepForm = useRef<string | null>(null);
  // Meldung für den Entwurf, der als Nächstes aktiv wird (der Wechsel setzt alle Meldungen
  // zurück, deshalb kommt sie erst danach).
  const noticeNext = useRef<string | null>(null);

  const keyPresent = keyStatus?.present === true;
  const netBlocked = !keyPresent || keyStatus?.supported === false;
  const working = busy !== null;
  // Solange gespeichert, gewechselt oder geschlossen wird, sind die Felder gesperrt: was dabei
  // getippt würde, ginge mit dem Wechsel oder Schließen verloren.
  const locked = busy === "save" || busy === "switch" || busy === "close";

  const fail = (e: PhononVoiceError) => {
    if (e.kind === "cancelled") return;
    setError(e.message);
  };

  // ---- Marken ----------------------------------------------------------------------------------
  // Jede asynchrone Aktion beginnt mit `act(...)` und prüft nach JEDEM `await` mit `isLive`,
  // BEVOR sie Zustand setzt, einen Netzauftrag (`commands.phononDesign*`) startet oder Ton
  // abspielt. Eine Aktion mit Sperre (`busy`) gibt sie in `release` frei; das geht auch mit
  // ungültiger Marke, damit nichts hängen bleibt, und nur für die eigene Sperre.

  /** Neue Aktion (mit `busyValue`: sie sperrt die Oberfläche). `null`: es läuft schon eine. */
  const act = (
    kind: ActionKind,
    busyValue: Busy = null,
  ): ActionTicket | null => {
    const tk = begin(guard.current, kind, busyValue);
    if (tk && busyValue !== null) setBusy(busyValue);
    return tk;
  };

  /** Gilt die Marke noch (Dialog offen, gleiche Sitzung, gleicher aktiver Entwurf)? */
  const isLive = (tk: ActionTicket): boolean => live(guard.current, tk);

  /** Sperre der Aktion freigeben (nur, wenn sie ihr noch gehört). */
  const release = (tk: ActionTicket) => {
    if (end(guard.current, tk)) setBusy(null);
  };

  /** Fehlermeldung nur zeigen, wenn die Aktion noch zur Anzeige gehört. */
  const failFor = (tk: ActionTicket, e: PhononVoiceError) => {
    if (isLive(tk)) fail(e);
  };

  // ---- Liste und aktiver Entwurf ---------------------------------------------------------------

  const putDrafts = (next: PhononDraft[]) => {
    draftsRef.current = next;
    setDrafts(next);
  };

  /** Ein Ergebnis in die Liste aufnehmen (neu oder aktualisiert); ältere Stände verdrängen nichts. */
  const upsert = (d: PhononDraft) => {
    if (isHidden(ledger.current, d.id)) return;
    const cur = draftsRef.current.find((x) => x.id === d.id);
    if (cur && cur.updated_at > d.updated_at) return;
    putDrafts(
      [d, ...draftsRef.current.filter((x) => x.id !== d.id)].sort(byUpdated),
    );
  };

  /**
   * Ergebnis einer Aktion: immer in die Liste, aber nur mit gültiger Marke und für den aktiven
   * Entwurf auch in die Anzeige. Antworten von Listenabfragen laufen ebenfalls hierüber.
   */
  const show = (d: PhononDraft, tk: ActionTicket) => {
    if (isHidden(ledger.current, d.id)) return;
    upsert(d);
    if (!mayShow(guard.current, tk, d.id)) return;
    setDraft(draftsRef.current.find((x) => x.id === d.id) ?? d);
  };

  /** Anderen (oder keinen) Entwurf aktiv setzen: nur eine Aktion mit gültiger Marke darf das. */
  const go = (d: PhononDraft | null, tk: ActionTicket) => {
    if (d) upsert(d);
    if (activate(guard.current, tk, d?.id ?? null)) setDraft(d);
  };

  // ---- Wiedergabe ------------------------------------------------------------------------------

  const stopCandidate = useCallback(() => {
    const cur = audio.current;
    if (cur) {
      cur.el.pause();
      URL.revokeObjectURL(cur.url);
      audio.current = null;
    }
    setPlayingCand(null);
  }, []);

  const stopAll = useCallback(() => {
    abQueue.current = null;
    stopCandidate();
    stopTry();
    stopSample();
  }, [stopCandidate]);

  const playWav = async (
    bytes: number[],
    embeddingId: string,
    tk: ActionTicket,
  ) => {
    if (!isLive(tk)) return;
    stopAll();
    const blob = new Blob([new Uint8Array(bytes)], { type: "audio/wav" });
    const url = URL.createObjectURL(blob);
    const el = new Audio(url);
    audio.current = { el, url };
    el.onended = () => {
      if (audio.current?.el === el) stopCandidate();
    };
    setPlayingCand(embeddingId);
    try {
      await el.play();
    } catch (e) {
      stopCandidate();
      if (isLive(tk)) setError(e instanceof Error ? e.message : String(e));
    }
  };

  const playCandidate = async (c: DraftCandidate) => {
    if (!draft) return;
    if (playingCand === c.embedding_id) {
      stopCandidate();
      return;
    }
    const tk = act("playCandidate");
    if (!tk) return;
    const r = await run(
      commands.phononDraftCandidateAudio(draft.id, c.embedding_id),
    );
    if (!isLive(tk)) return;
    if (r.status === "ok") await playWav(r.data, c.embedding_id, tk);
    else fail(r.error);
  };

  const pathKey = (draftId: string, version: string) => `${draftId}:${version}`;

  const versionPath = async (
    version: string,
    tk: ActionTicket,
  ): Promise<string | null> => {
    if (!draft) return null;
    const key = pathKey(draft.id, version);
    if (paths[key]) return paths[key];
    const r = await run(commands.phononDraftVersionPath(draft.id, version));
    if (!isLive(tk)) return null;
    if (r.status === "error") {
      fail(r.error);
      return null;
    }
    setPaths((p) => ({ ...p, [key]: r.data }));
    return r.data;
  };

  const probeText = () =>
    form?.probeText.trim() ? form.probeText.trim() : t(DEFAULT_PREVIEW_KEY);

  /**
   * Version mit dem lokalen Phonon und dem Probetext des Entwurfs anhören (zweiter Klick
   * stoppt). Beim A/B-Vergleich kommt die Marke des Vergleichs mit.
   */
  const playVersion = async (
    version: string,
    opts: { keepQueue?: boolean; ticket?: ActionTicket } = {},
  ) => {
    const tk = opts.ticket ?? act("playVersion");
    if (!tk) return;
    if (!opts.keepQueue) abQueue.current = null;
    stopCandidate();
    const path = await versionPath(version, tk);
    if (!path || !isLive(tk)) return;
    await toggleTry(phononTarget(path), probeText());
  };

  const versionPlaying = (version: string): boolean => {
    if (!draft || !tryingKey) return false;
    const path = paths[pathKey(draft.id, version)];
    return !!path && tryingKey === tryKey(phononTarget(path));
  };

  useEffect(() => {
    const g = guard.current;
    return () => {
      closeGuard(g);
      abQueue.current = null;
    };
  }, []);

  // A/B: nach dem Ende von A startet B von selbst (nur mit noch gültiger Marke).
  useEffect(() => {
    const before = prevTrying.current;
    prevTrying.current = tryingKey;
    if (before && !tryingKey && abQueue.current) {
      const next = abQueue.current;
      abQueue.current = null;
      if (isLive(next.ticket)) {
        void playVersion(next.version, {
          keepQueue: true,
          ticket: next.ticket,
        });
      }
    }
    // playVersion hängt an Zustand, der hier nur gelesen wird.
  }, [tryingKey]);

  const playAB = async () => {
    if (!abA || !abB) return;
    const tk = act("ab");
    if (!tk) return;
    stopAll();
    await playVersion(abA, { keepQueue: true, ticket: tk });
    if (isLive(tk)) abQueue.current = { version: abB, ticket: tk };
  };

  // ---- Laden und Speichern ---------------------------------------------------------------------

  const resetSections = useCallback(() => {
    setAdoptAsk(null);
    setConfirmDelete(false);
    setRenaming(null);
    setAskOverwrite(false);
    setNotice(null);
    setError(null);
    setSaveProblem(null);
  }, []);

  // Formular folgt dem gewählten Entwurf (nicht jeder neuen Antwort desselben Entwurfs).
  useEffect(() => {
    if (!draft) {
      setForm(null);
      return;
    }
    if (keepForm.current === draft.id) keepForm.current = null;
    else setForm(formOf(draft));
    const versions = draft.versions;
    const last = versions[versions.length - 1]?.id ?? "";
    setTuneA(draft.published_version ?? last);
    setTuneB("");
    setTuneShare(30);
    setCharacter(1);
    setTuneLabel("");
    setAbA(versions[0]?.id ?? "");
    setAbB(versions[1]?.id ?? "");
    setPubVersion(draft.published_version ?? last);
    setPubName(draft.name);
    resetSections();
    if (noticeNext.current) {
      setNotice(noticeNext.current);
      noticeNext.current = null;
    }
  }, [draft?.id, formEpoch]);

  // Auswahl gültig halten, wenn Versionen dazukommen oder verschwinden.
  useEffect(() => {
    if (!draft) return;
    const ids = draft.versions.map((v) => v.id);
    const last = ids[ids.length - 1] ?? "";
    if (!ids.includes(tuneA)) setTuneA(last);
    if (tuneB && !ids.includes(tuneB)) setTuneB("");
    if (abA && !ids.includes(abA)) setAbA("");
    if (abB && !ids.includes(abB)) setAbB("");
    if (!ids.includes(pubVersion)) setPubVersion(last);
  }, [draft?.versions]);

  // Laden: jedes Öffnen beginnt eine neue Sitzung; eine Antwort der alten gilt nicht mehr.
  useEffect(() => {
    const g = guard.current;
    if (!open) {
      closeGuard(g);
      stopAll();
      return;
    }
    openGuard(g);
    const tk = act("load", "load");
    if (!tk) return;
    setDraft(null);
    putDrafts([]);
    setPaths({});
    setSamples(SAMPLES_DEFAULT);
    setDeleteRemote(true);
    resetSections();
    keepForm.current = null;
    noticeNext.current = null;
    void (async () => {
      try {
        const list = await run(commands.phononDraftsList());
        if (!isLive(tk)) return;
        const all =
          list.status === "ok"
            ? list.data
                .filter((d) => !isHidden(ledger.current, d.id))
                .sort(byUpdated)
            : [];
        if (list.status === "error") fail(list.error);
        let current: PhononDraft | null = all[0] ?? null;
        if (voiceId) {
          const r = await run(commands.phononDraftForVoice(voiceId));
          if (!isLive(tk)) return;
          if (r.status === "ok") {
            if (!isHidden(ledger.current, r.data.id)) current = r.data;
          } else fail(r.error);
        }
        putDrafts(
          current
            ? [current, ...all.filter((d) => d.id !== current?.id)].sort(
                byUpdated,
              )
            : all,
        );
        setFormEpoch((n) => n + 1);
        go(current, tk);
      } finally {
        release(tk);
      }
    })();
  }, [open, voiceId]);

  useEffect(() => () => stopCandidate(), [stopCandidate]);

  const dirty = useMemo(() => {
    if (!draft || !form) return false;
    return (
      form.name !== draft.name ||
      form.language !== draft.language ||
      form.prompt !== draft.prompt ||
      form.probeText !== draft.probe_text ||
      serializeTraits(form.traits, form.manualPrompt) !== draft.traits
    );
  }, [draft, form]);

  // Nichts mehr zu speichern (Eingaben zurückgenommen): dann gibt es auch kein Problem mehr.
  useEffect(() => {
    if (!dirty) setSaveProblem(null);
  }, [dirty]);

  const raiseProblem = (e: PhononVoiceError, fromClose: boolean) =>
    setSaveProblem({ message: e.message, fromClose });

  /**
   * Das Formular in den Entwurf schreiben (`null`: nichts zu tun, auch wenn der Entwurf gerade
   * gelöscht wird). Ohne Marke; die Aufrufer prüfen danach selbst. Scheitert das Speichern, wird
   * NICHTS angelegt: der Aufrufer meldet das Problem, der Nutzer entscheidet.
   */
  const writeDraft = async (): Promise<Res<PhononDraft> | null> => {
    if (!draft || !form || !dirty || !mayWrite(ledger.current, draft.id))
      return null;
    return run(
      commands.phononDraftUpdate(draft.id, {
        name: form.name.trim() || draft.name,
        language: form.language,
        traits: serializeTraits(form.traits, form.manualPrompt),
        prompt: form.prompt,
        probe_text: form.probeText,
      }),
    );
  };

  type Persisted =
    { state: "ok"; draft: PhononDraft } | { state: "failed" | "stale" };

  /**
   * Entwurf mit dem aktuellen Formular speichern. `ok`: gespeichert (oder nichts zu speichern),
   * die Marke gilt noch; `failed`: Fehler, das Problem ist gemeldet; `stale`: die Marke ist
   * inzwischen ungültig. In beiden letzten Fällen bricht die Aktion ab, bevor sie etwas Weiteres
   * startet. Die Antwort setzt nie das Formular, nur Liste und Anzeige des Entwurfs.
   */
  const persist = async (tk: ActionTicket): Promise<Persisted> => {
    if (!draft || !form || !isLive(tk)) return { state: "stale" };
    const w = await writeDraft();
    if (w === null) return { state: "ok", draft };
    if (w.status === "error") {
      if (isLive(tk)) raiseProblem(w.error, false);
      return isLive(tk) ? { state: "failed" } : { state: "stale" };
    }
    show(w.data, tk);
    if (!isLive(tk)) return { state: "stale" };
    setSaveProblem(null);
    return { state: "ok", draft: w.data };
  };

  const save = async () => {
    const tk = act("save", "save");
    if (!tk) return;
    try {
      setError(null);
      const p = await persist(tk);
      if (p.state === "ok" && isLive(tk)) {
        setNotice(t(`${P}.saved`, { name: p.draft.name }));
      }
    } finally {
      release(tk);
    }
  };

  /**
   * „Als neuen Entwurf speichern“ (nur auf Klick): das Formular als neuer Entwurf. Danach ist nur
   * die aktive Kennung der neue Entwurf; das Formular wird nicht neu geladen, was inzwischen
   * getippt wurde, bleibt stehen und ist ungespeichert. Gesperrt, solange etwas läuft: kein
   * zweiter Entwurf durch Doppelklick.
   */
  const saveAsNew = async () => {
    if (!draft || !form) return;
    const tk = act("saveAsNew", "save");
    if (!tk) return;
    try {
      const r = await run(
        commands.phononDraftCreate(
          form.name.trim() || draft.name,
          form.language,
          serializeTraits(form.traits, form.manualPrompt),
          form.prompt,
          form.probeText,
        ),
      );
      if (r.status === "error") {
        if (isLive(tk)) {
          setSaveProblem((p) => ({
            message: r.error.message,
            fromClose: p?.fromClose ?? false,
          }));
        }
        return;
      }
      upsert(r.data);
      if (!isLive(tk)) return;
      keepForm.current = r.data.id;
      noticeNext.current = t(`${P}.saved`, { name: r.data.name });
      go(r.data, tk);
    } finally {
      release(tk);
    }
  };

  /** „Erneut versuchen“: nochmals speichern; kam der Fehler beim Schließen, danach schließen. */
  const retrySave = () => {
    if (saveProblem?.fromClose) requestClose(false);
    else void save();
  };

  const switchTo = async (id: string) => {
    if (draft?.id === id) return;
    const tk = act("switch", "switch");
    if (!tk) return;
    try {
      stopAll();
      if (draft && (await persist(tk)).state !== "ok") return;
      if (!isLive(tk)) return;
      go(draftsRef.current.find((d) => d.id === id) ?? null, tk);
    } finally {
      release(tk);
    }
  };

  const createDraft = async (preset: DesignPreset | null) => {
    const tk = act("create", "switch");
    if (!tk) return;
    try {
      stopAll();
      if (draft && (await persist(tk)).state !== "ok") return;
      if (!isLive(tk)) return;
      setError(null);
      const traits = preset ? preset.traits : emptyTraits();
      const r = await run(
        commands.phononDraftCreate(
          preset ? t(`${P}.presets.${preset.id}`) : t(`${P}.draft.newName`),
          preset?.language ?? "de",
          serializeTraits(traits, false),
          buildPrompt(traits),
          preset?.probeText ?? "",
        ),
      );
      if (r.status === "ok") go(r.data, tk);
      else failFor(tk, r.error);
    } finally {
      release(tk);
    }
  };

  const deleteDraft = async () => {
    if (!draft) return;
    const doomed = draft;
    const id = doomed.id;
    const tk = act("delete", "save");
    if (!tk) return;
    // Ab jetzt wird der Entwurf nie mehr gespeichert (auch nicht beim Schließen) und nicht mehr
    // angezeigt, auch von einem Dialog, der währenddessen neu öffnet. „Gelöscht“ ist er erst,
    // wenn der Befehl gelang.
    beginDelete(ledger.current, id);
    try {
      stopAll();
      const r = await run(commands.phononDraftDelete(id));
      if (r.status === "ok") {
        deleteSucceeded(ledger.current, id);
        putDrafts(draftsRef.current.filter((d) => d.id !== id));
      } else {
        deleteFailed(ledger.current, id);
        upsert(doomed);
      }
      if (!isLive(tk)) return;
      setConfirmDelete(false);
      if (r.status === "error") {
        fail(r.error);
        return;
      }
      go(draftsRef.current[0] ?? null, tk);
    } finally {
      release(tk);
    }
  };

  /**
   * Schließen: erst speichern; scheitert das, bleibt der Dialog offen und fragt (`SaveProblem`).
   * `discard`: ohne Speichern schließen („Verwerfen und schließen“).
   */
  const requestClose = (discard: boolean) => {
    const g = guard.current;
    const holding = busyOf(g);
    if (holding === "generate" || holding?.startsWith("adopt:")) return;
    // Eigene Marke: alles, was gerade läuft, verliert seine Marke und startet nichts mehr; ein
    // zweites Schließen, solange eines läuft, wird nicht angenommen.
    const tk = beginClose(g);
    if (!tk) return;
    setBusy("close");
    if (holding?.startsWith("audition:")) void commands.phononDesignCancel();
    stopAll();
    void (async () => {
      try {
        const w = discard ? null : await writeDraft();
        if (w?.status === "ok") upsert(w.data);
        const failed = w?.status === "error" ? w.error : null;
        // Nur das aktuelle Schließen darf den Dialog schließen oder wieder aufnehmen.
        if (!finishClose(g, tk, failed === null)) return;
        // Schlägt das Speichern fehl, bleibt der Dialog offen und fragt, was geschehen soll.
        if (failed) raiseProblem(failed, true);
        else onClose();
      } finally {
        release(tk);
      }
    })();
  };

  const close = () => requestClose(false);

  // ---- Formular --------------------------------------------------------------------------------

  const patchForm = (patch: Partial<Form>) =>
    setForm((f) => (f ? { ...f, ...patch } : f));

  const setTraits = (next: VoiceTraits) =>
    setForm((f) =>
      f
        ? {
            ...f,
            traits: next,
            prompt: f.manualPrompt ? f.prompt : buildPrompt(next),
          }
        : f,
    );

  const rebuildPrompt = () =>
    setForm((f) =>
      f ? { ...f, manualPrompt: false, prompt: buildPrompt(f.traits) } : f,
    );

  // ---- Gradium (Netz) ------------------------------------------------------------------------

  /**
   * „Abbrechen“: vermerkt es an der laufenden Aktion (sie startet dann keinen Auftrag mehr, auch
   * wenn sie noch speichert) und bricht einen schon laufenden Auftrag bei Gradium ab.
   */
  const cancelRun = () => {
    cancelBusy(guard.current);
    void commands.phononDesignCancel();
  };

  const generate = async () => {
    if (!draft) return;
    const tk = act("generate", "generate");
    if (!tk) return;
    try {
      stopAll();
      setError(null);
      setNotice(null);
      const p = await persist(tk);
      if (p.state !== "ok" || !startNet(guard.current, tk)) return;
      const r = await run(
        commands.phononDesignGenerate(p.draft.id, clampSamples(samples), null),
      );
      release(tk);
      if (r.status === "ok") show(r.data, tk);
      if (!isLive(tk)) return;
      if (r.status === "ok") setNotice(t(`${P}.candidates.generated`));
      else fail(r.error);
    } finally {
      release(tk);
    }
  };

  const audition = async (c: DraftCandidate) => {
    if (!draft) return;
    const tk = act("audition", `audition:${c.embedding_id}`);
    if (!tk) return;
    try {
      stopAll();
      setError(null);
      const p = await persist(tk);
      if (p.state !== "ok" || !startNet(guard.current, tk)) return;
      const r = await run(
        commands.phononDesignAudition(p.draft.id, c.embedding_id),
      );
      // Sperre immer abschließen, auch wenn der Dialog inzwischen zu war.
      release(tk);
      if (!isLive(tk)) return;
      if (r.status === "error") {
        fail(r.error);
        return;
      }
      // Die neue Hörprobe liegt jetzt im Entwurf; Liste auffrischen.
      const list = await run(commands.phononDraftsList());
      if (list.status === "ok") {
        const fresh = list.data.find((d) => d.id === p.draft.id);
        if (fresh) show(fresh, tk);
      }
      await playWav(r.data, c.embedding_id, tk);
    } finally {
      release(tk);
    }
  };

  const adopt = async (c: DraftCandidate) => {
    if (!draft) return;
    const tk = act("adopt", `adopt:${c.embedding_id}`);
    if (!tk) return;
    try {
      stopAll();
      setError(null);
      setNotice(null);
      const p = await persist(tk);
      if (p.state !== "ok" || !startNet(guard.current, tk)) return;
      const before = new Set(p.draft.versions.map((v) => v.id));
      const r = await run(
        commands.phononDesignAdopt(p.draft.id, c.embedding_id, deleteRemote),
      );
      release(tk);
      if (r.status === "ok") show(r.data, tk);
      if (!isLive(tk)) return;
      setAdoptAsk(null);
      if (r.status === "error") {
        fail(r.error);
        return;
      }
      const added = r.data.versions.find((v) => !before.has(v.id));
      setNotice(t(`${P}.candidates.adopted`, { label: added?.label ?? "" }));
    } finally {
      release(tk);
    }
  };

  const removeCandidate = async (c: DraftCandidate) => {
    if (!draft) return;
    const tk = act("removeCandidate");
    if (!tk) return;
    if (playingCand === c.embedding_id) stopCandidate();
    const r = await run(
      commands.phononDraftRemoveCandidate(draft.id, c.embedding_id),
    );
    if (r.status === "ok") show(r.data, tk);
    else failFor(tk, r.error);
  };

  // ---- Versionen (lokal) -----------------------------------------------------------------------

  const removeVersion = async (v: DraftVersion) => {
    if (!draft) return;
    const tk = act("removeVersion");
    if (!tk) return;
    stopAll();
    const r = await run(commands.phononDraftRemoveVersion(draft.id, v.id));
    if (r.status === "ok") show(r.data, tk);
    else failFor(tk, r.error);
  };

  const renameVersion = async () => {
    if (!draft || !renaming) return;
    const label = renaming.label.trim();
    if (!label) return;
    const tk = act("renameVersion");
    if (!tk) return;
    const r = await run(
      commands.phononDraftRenameVersion(draft.id, renaming.version, label),
    );
    if (r.status === "ok") {
      show(r.data, tk);
      if (isLive(tk)) setRenaming(null);
    } else failFor(tk, r.error);
  };

  const tune = async () => {
    if (!draft || !tuneA) return;
    const tk = act("tune", "tune");
    if (!tk) return;
    try {
      stopAll();
      setError(null);
      setNotice(null);
      const p = await persist(tk);
      if (p.state !== "ok") return;
      const saved = p.draft;
      const before = new Set(saved.versions.map((v) => v.id));
      const b = tuneB && tuneB !== tuneA ? tuneB : null;
      const label =
        tuneLabel.trim() ||
        t(`${P}.tune.defaultLabel`, { n: saved.versions.length + 1 });
      const r = await run(
        commands.phononDraftTune(saved.id, {
          a: tuneA,
          b,
          weight: b ? weightOf(tuneShare) : 0,
          character: clampCharacter(character),
          label: label.slice(0, DRAFT_NAME_MAX),
        }),
      );
      release(tk);
      if (r.status === "ok") show(r.data, tk);
      if (!isLive(tk)) return;
      if (r.status === "error") {
        fail(r.error);
        return;
      }
      setTuneLabel("");
      const added = r.data.versions.find((v) => !before.has(v.id));
      if (added) {
        setNotice(t(`${P}.tune.created`, { label: added.label }));
        // Sofort anhören: dafür den Pfad direkt holen (der Zustand ist noch alt).
        const pr = await run(
          commands.phononDraftVersionPath(r.data.id, added.id),
        );
        if (!isLive(tk) || pr.status !== "ok") return;
        setPaths((x) => ({ ...x, [pathKey(r.data.id, added.id)]: pr.data }));
        await toggleTry(phononTarget(pr.data), probeText());
      }
    } finally {
      release(tk);
    }
  };

  // ---- Veröffentlichen ------------------------------------------------------------------------

  const publish = async (overwrite: boolean) => {
    if (!draft || !pubVersion || !pubName.trim()) return;
    const tk = act("publish", "publish");
    if (!tk) return;
    try {
      stopAll();
      setError(null);
      setNotice(null);
      const p = await persist(tk);
      if (p.state !== "ok") return;
      const r = await run(
        commands.phononDraftPublish(
          p.draft.id,
          pubVersion,
          pubName.trim(),
          overwrite,
        ),
      );
      release(tk);
      // Die Stimme gibt es jetzt: die Stimmenliste darüber informieren, wie der Dialog auch steht.
      if (r.status === "ok") onPublished(r.data);
      if (!isLive(tk)) return;
      if (r.status === "error") {
        if (r.error.kind === "exists") {
          setAskOverwrite(true);
          return;
        }
        setAskOverwrite(false);
        fail(r.error);
        return;
      }
      setAskOverwrite(false);
      setNotice(t(`${P}.publish.done`, { name: r.data.name }));
      const list = await run(commands.phononDraftsList());
      if (list.status === "ok") {
        const fresh = list.data.find((d) => d.id === p.draft.id);
        if (fresh) show(fresh, tk);
      }
    } finally {
      release(tk);
    }
  };

  // ---- Anzeige ----------------------------------------------------------------------------------

  const languageName = (code: string) => {
    try {
      return (
        new Intl.DisplayNames([i18n.language], { type: "language" }).of(code) ??
        code
      );
    } catch {
      return code;
    }
  };
  const languageOptions = useMemo(
    () =>
      DESIGN_LANGUAGES.map((code) => ({
        value: code,
        label: languageName(code),
      })),
    [i18n.language],
  );
  const draftOptions = drafts.map((d) => ({
    value: d.id,
    label: d.published_voice
      ? t(`${P}.draft.publishedName`, { name: d.name })
      : d.name,
  }));
  const presetOptions = PHONON_DESIGN_PRESETS.map((p) => ({
    value: p.id,
    label: t(`${P}.presets.${p.id}`),
  }));
  const versions = draft?.versions ?? [];
  const versionOptions = versions.map((v) => ({ value: v.id, label: v.label }));
  const candidates = draft?.candidates ?? [];

  const footer = (
    <>
      <Button
        type="button"
        variant="primary"
        disabled={!draft || !dirty || working}
        data-testid="phonon-design-save"
        onClick={() => void save()}
      >
        {t(`${P}.draft.save`)}
      </Button>
      <Button
        type="button"
        variant="secondary"
        disabled={busy === "generate" || !!busy?.startsWith("adopt:")}
        onClick={close}
      >
        {t("common.close")}
      </Button>
    </>
  );

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) close();
      }}
      title={t(`${P}.title`)}
      description={t(`${P}.description`)}
      closeLabel={t("common.close")}
      dismissible={busy !== "generate" && !busy?.startsWith("adopt:")}
      className="max-w-3xl"
      footer={footer}
    >
      <div
        className="min-w-0 space-y-5 text-sm"
        data-testid="phonon-design-dialog"
      >
        {/* Kopf: Entwurf wählen oder anlegen */}
        <section
          aria-label={t(`${P}.draft.title`)}
          className="space-y-2"
          data-testid="phonon-design-head"
        >
          <div className="grid gap-2 sm:grid-cols-[minmax(0,1fr)_auto]">
            <div className="min-w-0 space-y-1">
              <span className="block text-xs font-medium text-text/80">
                {t(`${P}.draft.label`)}
              </span>
              <Select
                value={draft?.id ?? null}
                options={draftOptions}
                isClearable={false}
                menuPortal
                disabled={working}
                placeholder={t(`${P}.draft.none`)}
                ariaLabel={t(`${P}.draft.label`)}
                onChange={(v) => v && void switchTo(v)}
              />
            </div>
            <div className="flex flex-wrap items-end gap-2">
              <Button
                type="button"
                variant="secondary"
                size="sm"
                className={TOUCH}
                disabled={working}
                data-testid="phonon-design-new"
                onClick={() => void createDraft(null)}
              >
                {t(`${P}.draft.new`)}
              </Button>
              <div className="w-48 max-w-full">
                <Select
                  value={null}
                  options={presetOptions}
                  isClearable={false}
                  menuPortal
                  disabled={working}
                  placeholder={t(`${P}.draft.fromPreset`)}
                  ariaLabel={t(`${P}.draft.fromPreset`)}
                  onChange={(v) => {
                    const preset = PHONON_DESIGN_PRESETS.find(
                      (p) => p.id === v,
                    );
                    if (preset) void createDraft(preset);
                  }}
                />
              </div>
            </div>
          </div>

          {busy === "load" && (
            <p role="status" className="text-xs text-text/70">
              {t(`${P}.loading`)}
            </p>
          )}

          {!draft && busy !== "load" && (
            <div className="space-y-2" data-testid="phonon-design-start">
              <p className="text-xs text-text/70">{t(`${P}.draft.empty`)}</p>
              <div className="flex flex-wrap gap-2">
                {PHONON_DESIGN_PRESETS.map((p) => (
                  <Button
                    key={p.id}
                    type="button"
                    variant={p.id === "santa" ? "primary" : "secondary"}
                    size="sm"
                    className={TOUCH}
                    disabled={working}
                    data-testid={`phonon-design-preset-${p.id}`}
                    onClick={() => void createDraft(p)}
                  >
                    {t(`${P}.presets.${p.id}`)}
                  </Button>
                ))}
              </div>
            </div>
          )}

          {draft && form && (
            <div className="grid gap-2 sm:grid-cols-2">
              <div className="min-w-0 space-y-1">
                <label
                  htmlFor="phonon-design-name"
                  className="block text-xs font-medium text-text/80"
                >
                  {t(`${P}.draft.name`)}
                </label>
                <Input
                  id="phonon-design-name"
                  type="text"
                  value={form.name}
                  maxLength={DRAFT_NAME_MAX}
                  autoComplete="off"
                  className="w-full"
                  disabled={locked}
                  data-testid="phonon-design-name"
                  onChange={(e) => patchForm({ name: e.target.value })}
                />
              </div>
              <div className="min-w-0 space-y-1">
                <span className="block text-xs font-medium text-text/80">
                  {t(`${P}.draft.language`)}
                </span>
                <Select
                  value={form.language}
                  options={languageOptions}
                  isClearable={false}
                  menuPortal
                  disabled={locked}
                  ariaLabel={t(`${P}.draft.language`)}
                  onChange={(v) => patchForm({ language: v ?? "de" })}
                />
              </div>
            </div>
          )}
          {draft && (
            <div className="flex flex-wrap items-center gap-2">
              {draft.published_voice && (
                <span
                  className="rounded bg-green-600/15 px-2 py-0.5 text-xs text-text"
                  data-testid="phonon-design-published"
                >
                  {t(`${P}.draft.isPublished`)}
                </span>
              )}
              {dirty && (
                <span className="text-xs text-text/70">
                  {t(`${P}.draft.unsaved`)}
                </span>
              )}
              {confirmDelete ? (
                <span className="flex flex-wrap items-center gap-2">
                  <span className="text-xs" role="alert">
                    {t(`${P}.draft.deleteAsk`, { name: draft.name })}
                  </span>
                  <Button
                    type="button"
                    variant="danger"
                    size="sm"
                    className={TOUCH}
                    data-testid="phonon-design-delete-confirm"
                    onClick={() => void deleteDraft()}
                  >
                    {t(`${P}.draft.delete`)}
                  </Button>
                  <Button
                    type="button"
                    variant="secondary"
                    size="sm"
                    className={TOUCH}
                    onClick={() => setConfirmDelete(false)}
                  >
                    {t("common.cancel")}
                  </Button>
                </span>
              ) : (
                <Button
                  type="button"
                  variant="danger-ghost"
                  size="sm"
                  className={TOUCH}
                  disabled={working}
                  data-testid="phonon-design-delete"
                  onClick={() => setConfirmDelete(true)}
                >
                  {t(`${P}.draft.delete`)}
                </Button>
              )}
            </div>
          )}
        </section>

        {draft && form && (
          <>
            {/* 1. Beschreiben */}
            <Section
              title={t(`${P}.describe.title`)}
              testId="phonon-design-describe"
            >
              <ChipGroup
                legend={t(`${P}.traits.gender.label`)}
                disabled={locked}
                group="gender"
                values={GENDERS}
                selected={form.traits.gender ? [form.traits.gender] : []}
                onToggle={(v) =>
                  setTraits({
                    ...form.traits,
                    gender: form.traits.gender === v ? null : v,
                  })
                }
              />
              <ChipGroup
                legend={t(`${P}.traits.age.label`)}
                disabled={locked}
                group="age"
                values={AGES}
                selected={form.traits.age ? [form.traits.age] : []}
                onToggle={(v) =>
                  setTraits({
                    ...form.traits,
                    age: form.traits.age === v ? null : v,
                  })
                }
              />
              <ChipGroup
                legend={t(`${P}.traits.pitch.label`)}
                disabled={locked}
                group="pitch"
                values={PITCHES}
                selected={form.traits.pitch ? [form.traits.pitch] : []}
                onToggle={(v) =>
                  setTraits({
                    ...form.traits,
                    pitch: form.traits.pitch === v ? null : v,
                  })
                }
              />
              <ChipGroup
                legend={t(`${P}.traits.timbre.label`)}
                hint={t(`${P}.multi`)}
                disabled={locked}
                group="timbre"
                values={TIMBRES}
                selected={form.traits.timbre}
                onToggle={(v) =>
                  setTraits({
                    ...form.traits,
                    timbre: TIMBRES.filter((x) =>
                      x === v
                        ? !form.traits.timbre.includes(v)
                        : form.traits.timbre.includes(x),
                    ),
                  })
                }
              />
              <ChipGroup
                legend={t(`${P}.traits.pace.label`)}
                disabled={locked}
                group="pace"
                values={PACES}
                selected={form.traits.pace ? [form.traits.pace] : []}
                onToggle={(v) =>
                  setTraits({
                    ...form.traits,
                    pace: form.traits.pace === v ? null : v,
                  })
                }
              />
              <ChipGroup
                legend={t(`${P}.traits.mood.label`)}
                hint={t(`${P}.multi`)}
                disabled={locked}
                group="mood"
                values={MOODS}
                selected={form.traits.moods}
                onToggle={(v) =>
                  setTraits({
                    ...form.traits,
                    moods: MOODS.filter((x) =>
                      x === v
                        ? !form.traits.moods.includes(v)
                        : form.traits.moods.includes(x),
                    ),
                  })
                }
              />
              <ChipGroup
                legend={t(`${P}.traits.accent.label`)}
                disabled={locked}
                group="accent"
                values={ACCENTS}
                selected={form.traits.accent ? [form.traits.accent] : []}
                onToggle={(v) =>
                  setTraits({
                    ...form.traits,
                    accent: form.traits.accent === v ? null : v,
                  })
                }
              />
              <div className="grid gap-3 sm:grid-cols-2">
                <div className="min-w-0 space-y-1">
                  <label
                    htmlFor="phonon-design-role"
                    className="block text-xs font-medium text-text/80"
                  >
                    {t(`${P}.traits.role`)}
                  </label>
                  <Input
                    id="phonon-design-role"
                    type="text"
                    value={form.traits.role}
                    maxLength={ROLE_MAX}
                    placeholder={t(`${P}.traits.rolePlaceholder`)}
                    className="w-full"
                    disabled={locked}
                    data-testid="phonon-design-role"
                    onChange={(e) =>
                      setTraits({ ...form.traits, role: e.target.value })
                    }
                  />
                </div>
                <div className="min-w-0 space-y-1">
                  <label
                    htmlFor="phonon-design-free"
                    className="block text-xs font-medium text-text/80"
                  >
                    {t(`${P}.traits.freeText`)}
                  </label>
                  <Input
                    id="phonon-design-free"
                    type="text"
                    value={form.traits.freeText}
                    maxLength={FREE_TEXT_MAX}
                    placeholder={t(`${P}.traits.freeTextPlaceholder`)}
                    className="w-full"
                    disabled={locked}
                    data-testid="phonon-design-free"
                    onChange={(e) =>
                      setTraits({ ...form.traits, freeText: e.target.value })
                    }
                  />
                </div>
              </div>

              <div className="space-y-1">
                <div className="flex flex-wrap items-baseline justify-between gap-2">
                  <label
                    htmlFor="phonon-design-prompt"
                    className="text-xs font-medium text-text/80"
                  >
                    {t(`${P}.describe.prompt`)}
                  </label>
                  <span
                    className={`text-xs tabular-nums ${
                      form.prompt.length > PROMPT_MAX
                        ? "text-red-600 dark:text-red-400"
                        : "text-text/70"
                    }`}
                    aria-live="polite"
                  >
                    {t(`${P}.count`, {
                      current: form.prompt.length,
                      max: PROMPT_MAX,
                    })}
                  </span>
                </div>
                <Textarea
                  id="phonon-design-prompt"
                  rows={4}
                  value={form.prompt}
                  maxLength={PROMPT_MAX}
                  className="w-full"
                  disabled={locked}
                  data-testid="phonon-design-prompt"
                  onChange={(e) =>
                    patchForm({ prompt: e.target.value, manualPrompt: true })
                  }
                />
                <div className="flex flex-wrap items-center gap-2">
                  {form.manualPrompt && (
                    <span className="text-xs text-text/70">
                      {t(`${P}.describe.manual`)}
                    </span>
                  )}
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    className={TOUCH}
                    disabled={locked}
                    data-testid="phonon-design-rebuild"
                    onClick={rebuildPrompt}
                  >
                    {t(`${P}.describe.rebuild`)}
                  </Button>
                </div>
              </div>

              <div className="space-y-1">
                <div className="flex flex-wrap items-baseline justify-between gap-2">
                  <label
                    htmlFor="phonon-design-probe"
                    className="text-xs font-medium text-text/80"
                  >
                    {t(`${P}.describe.probe`)}
                  </label>
                  <span
                    className="text-xs tabular-nums text-text/70"
                    aria-live="polite"
                  >
                    {t(`${P}.count`, {
                      current: form.probeText.length,
                      max: PROBE_MAX,
                    })}
                  </span>
                </div>
                <Textarea
                  id="phonon-design-probe"
                  rows={3}
                  value={form.probeText}
                  maxLength={PROBE_MAX}
                  className="w-full"
                  disabled={locked}
                  data-testid="phonon-design-probe"
                  onChange={(e) => patchForm({ probeText: e.target.value })}
                />
                <p className="text-xs text-text/70">
                  {t(`${P}.describe.probeHint`)}
                </p>
              </div>
            </Section>

            {/* 2. Kandidaten (Gradium) */}
            <Section
              title={t(`${P}.candidates.title`)}
              testId="phonon-design-candidates"
            >
              <p
                className="rounded-md border border-yellow-500/40 bg-yellow-500/10 p-2 text-xs text-text"
                id="phonon-design-net-note"
              >
                {t(`${P}.candidates.netNote`)}
              </p>
              <div className="flex flex-wrap items-end gap-2">
                <div className="space-y-1">
                  <label
                    htmlFor="phonon-design-samples"
                    className="block text-xs font-medium text-text/80"
                  >
                    {t(`${P}.candidates.count`)}
                  </label>
                  <Input
                    id="phonon-design-samples"
                    type="number"
                    min={SAMPLES_MIN}
                    max={SAMPLES_MAX}
                    step={1}
                    value={String(samples)}
                    className="w-20"
                    disabled={working}
                    data-testid="phonon-design-samples"
                    onChange={(e) =>
                      setSamples(clampSamples(Number(e.target.value)))
                    }
                  />
                </div>
                {busy === "generate" ? (
                  <Button
                    type="button"
                    variant="secondary"
                    size="sm"
                    className={TOUCH}
                    data-testid="phonon-design-cancel"
                    onClick={cancelRun}
                  >
                    {t(`${P}.candidates.cancel`)}
                  </Button>
                ) : (
                  <Button
                    type="button"
                    variant="primary"
                    size="sm"
                    className={TOUCH}
                    disabled={
                      working ||
                      netBlocked ||
                      !form.prompt.trim() ||
                      !form.probeText.trim()
                    }
                    aria-describedby={
                      netBlocked
                        ? "phonon-design-nokey"
                        : "phonon-design-net-note"
                    }
                    data-testid="phonon-design-generate"
                    onClick={() => void generate()}
                  >
                    {t(`${P}.candidates.generate`)}
                  </Button>
                )}
              </div>
              {busy === "generate" && (
                <p
                  role="status"
                  className="flex items-center gap-2 text-xs text-text/80"
                  data-testid="phonon-design-generating"
                >
                  <Loader2
                    className="h-3.5 w-3.5 animate-spin"
                    aria-hidden="true"
                  />
                  {t(`${P}.candidates.generating`, { count: samples })}
                </p>
              )}
              {netBlocked && (
                <p
                  id="phonon-design-nokey"
                  className="text-xs text-amber-800 dark:text-amber-300"
                  data-testid="phonon-design-nokey"
                >
                  {keyStatus?.supported === false
                    ? t("tts.providers.phononVoices.cloneBlocked")
                    : t(`${P}.candidates.noKey`)}
                </p>
              )}

              {candidates.length === 0 ? (
                <p className="text-xs text-text/70">
                  {t(`${P}.candidates.empty`)}
                </p>
              ) : (
                <ul
                  className="divide-y divide-mid-gray/15 rounded-md border border-mid-gray/20"
                  data-testid="phonon-design-candidate-list"
                >
                  {candidates.map((c, i) => {
                    const n = i + 1;
                    const expired = candidateExpired(c.expires_at);
                    const auditioning = busy === `audition:${c.embedding_id}`;
                    const adopting = busy === `adopt:${c.embedding_id}`;
                    return (
                      <li
                        key={c.embedding_id}
                        className="space-y-2 px-3 py-2"
                        data-testid={`phonon-design-candidate-${n}`}
                      >
                        <div className="flex flex-wrap items-center gap-2">
                          <PlayToggle
                            playing={playingCand === c.embedding_id}
                            disabled={!c.audio_file}
                            label={
                              playingCand === c.embedding_id
                                ? t(`${P}.stopNamed`, {
                                    name: t(`${P}.candidates.name`, { n }),
                                  })
                                : t(`${P}.playNamed`, {
                                    name: t(`${P}.candidates.name`, { n }),
                                  })
                            }
                            onClick={() => void playCandidate(c)}
                          />
                          <div className="min-w-0 flex-1">
                            <span className="font-medium">
                              {t(`${P}.candidates.name`, { n })}
                            </span>
                            <span className="ml-2 text-xs text-text/70">
                              {c.adopted
                                ? t(`${P}.candidates.isAdopted`)
                                : expired
                                  ? t(`${P}.candidates.expired`)
                                  : !c.audio_file
                                    ? t(`${P}.candidates.noAudio`)
                                    : ""}
                            </span>
                          </div>
                          <Button
                            type="button"
                            variant="ghost"
                            size="sm"
                            className={TOUCH}
                            disabled={working || netBlocked || expired}
                            data-testid={`phonon-design-audition-${n}`}
                            onClick={() => void audition(c)}
                          >
                            {auditioning
                              ? t(`${P}.candidates.auditioning`)
                              : t(`${P}.candidates.audition`)}
                          </Button>
                          <Button
                            type="button"
                            variant="secondary"
                            size="sm"
                            className={TOUCH}
                            disabled={working || netBlocked || !canAdopt(c)}
                            data-testid={`phonon-design-adopt-${n}`}
                            onClick={() => setAdoptAsk(c.embedding_id)}
                          >
                            {t(`${P}.candidates.adopt`)}
                          </Button>
                          <Button
                            type="button"
                            variant="danger-ghost"
                            size="sm"
                            className={TOUCH}
                            disabled={working}
                            data-testid={`phonon-design-candidate-remove-${n}`}
                            onClick={() => void removeCandidate(c)}
                          >
                            {t(`${P}.remove`)}
                          </Button>
                        </div>
                        {adoptAsk === c.embedding_id && (
                          <div
                            className="space-y-2 rounded-md border border-yellow-500/40 bg-yellow-500/10 p-2"
                            data-testid="phonon-design-adopt-ask"
                          >
                            <p className="text-xs text-text">
                              {t(`${P}.candidates.adoptNote`)}
                            </p>
                            <Checkbox
                              checked={deleteRemote}
                              disabled={adopting}
                              onChange={(_e, data) =>
                                setDeleteRemote(data.checked === true)
                              }
                              label={t(`${P}.candidates.deleteRemote`)}
                              data-testid="phonon-design-delete-remote"
                            />
                            <p className="text-xs text-text/80">
                              {t(`${P}.candidates.deleteRemoteHint`)}
                            </p>
                            <div className="flex flex-wrap gap-2">
                              <Button
                                type="button"
                                variant="primary"
                                size="sm"
                                className={TOUCH}
                                disabled={working}
                                data-testid="phonon-design-adopt-confirm"
                                onClick={() => void adopt(c)}
                              >
                                {adopting
                                  ? t(`${P}.candidates.adopting`)
                                  : t(`${P}.candidates.adoptConfirm`)}
                              </Button>
                              {adopting ? (
                                <Button
                                  type="button"
                                  variant="secondary"
                                  size="sm"
                                  className={TOUCH}
                                  onClick={cancelRun}
                                >
                                  {t(`${P}.candidates.cancel`)}
                                </Button>
                              ) : (
                                <Button
                                  type="button"
                                  variant="secondary"
                                  size="sm"
                                  className={TOUCH}
                                  onClick={() => setAdoptAsk(null)}
                                >
                                  {t("common.cancel")}
                                </Button>
                              )}
                            </div>
                          </div>
                        )}
                      </li>
                    );
                  })}
                </ul>
              )}
            </Section>

            {/* 3. Versionen (lokal) */}
            <Section
              title={t(`${P}.versions.title`)}
              testId="phonon-design-versions"
            >
              <p className="text-xs text-text/70">{t(`${P}.versions.hint`)}</p>
              {versions.length === 0 ? (
                <p className="text-xs text-text/70">
                  {t(`${P}.versions.empty`)}
                </p>
              ) : (
                <ul
                  className="divide-y divide-mid-gray/15 rounded-md border border-mid-gray/20"
                  data-testid="phonon-design-version-list"
                >
                  {versions.map((v) => {
                    const playing = versionPlaying(v.id);
                    const isRenaming = renaming?.version === v.id;
                    return (
                      <li
                        key={v.id}
                        className="flex flex-wrap items-center gap-2 px-3 py-2"
                        data-testid={`phonon-design-version-${v.id}`}
                      >
                        <PlayToggle
                          playing={playing}
                          label={
                            playing
                              ? t(`${P}.stopNamed`, { name: v.label })
                              : t(`${P}.playNamed`, { name: v.label })
                          }
                          onClick={() => void playVersion(v.id)}
                        />
                        {isRenaming ? (
                          <div className="flex min-w-0 flex-1 flex-wrap items-center gap-2">
                            <Input
                              type="text"
                              value={renaming.label}
                              maxLength={DRAFT_NAME_MAX}
                              aria-label={t(`${P}.versions.newLabel`)}
                              className="w-48 max-w-full"
                              data-testid="phonon-design-rename-input"
                              onChange={(e) =>
                                setRenaming({
                                  version: v.id,
                                  label: e.target.value,
                                })
                              }
                              onKeyDown={(e) => {
                                if (e.key === "Enter") void renameVersion();
                              }}
                            />
                            <Button
                              type="button"
                              variant="primary"
                              size="sm"
                              className={TOUCH}
                              disabled={!renaming.label.trim()}
                              data-testid="phonon-design-rename-save"
                              onClick={() => void renameVersion()}
                            >
                              {t(`${P}.versions.renameSave`)}
                            </Button>
                            <Button
                              type="button"
                              variant="secondary"
                              size="sm"
                              className={TOUCH}
                              onClick={() => setRenaming(null)}
                            >
                              {t("common.cancel")}
                            </Button>
                          </div>
                        ) : (
                          <>
                            <div className="min-w-0 flex-1">
                              <div className="flex flex-wrap items-baseline gap-x-2">
                                <span className="font-medium">{v.label}</span>
                                <span className="text-xs text-text/70">
                                  {t(`${P}.versions.origin.${v.origin}`, {
                                    defaultValue: v.origin,
                                  })}
                                </span>
                                {draft.published_version === v.id && (
                                  <span className="rounded bg-green-600/15 px-1.5 text-xs text-text">
                                    {t(`${P}.versions.published`)}
                                  </span>
                                )}
                              </div>
                              {v.note && (
                                <p
                                  className="truncate text-xs text-text/70"
                                  title={v.note}
                                >
                                  {v.note}
                                </p>
                              )}
                            </div>
                            <Button
                              type="button"
                              variant="ghost"
                              size="sm"
                              className={TOUCH}
                              disabled={working}
                              data-testid={`phonon-design-rename-${v.id}`}
                              onClick={() =>
                                setRenaming({ version: v.id, label: v.label })
                              }
                            >
                              {t(`${P}.versions.rename`)}
                            </Button>
                            <Button
                              type="button"
                              variant="danger-ghost"
                              size="sm"
                              className={TOUCH}
                              disabled={working}
                              data-testid={`phonon-design-version-remove-${v.id}`}
                              onClick={() => void removeVersion(v)}
                            >
                              {t(`${P}.remove`)}
                            </Button>
                          </>
                        )}
                      </li>
                    );
                  })}
                </ul>
              )}

              {versions.length >= 2 && (
                <div
                  className="space-y-2 rounded-md border border-mid-gray/20 p-2"
                  data-testid="phonon-design-ab"
                >
                  <h5 className="text-xs font-medium text-text/80">
                    {t(`${P}.ab.title`)}
                  </h5>
                  <div className="grid gap-2 sm:grid-cols-2">
                    <VersionSelect
                      label={t(`${P}.ab.a`)}
                      value={abA}
                      options={versionOptions}
                      onChange={setAbA}
                    />
                    <VersionSelect
                      label={t(`${P}.ab.b`)}
                      value={abB}
                      options={versionOptions}
                      onChange={setAbB}
                    />
                  </div>
                  <div className="flex flex-wrap gap-2">
                    <Button
                      type="button"
                      variant="secondary"
                      size="sm"
                      className={TOUCH}
                      disabled={!abA}
                      onClick={() => void playVersion(abA)}
                    >
                      {t(`${P}.ab.playA`)}
                    </Button>
                    <Button
                      type="button"
                      variant="secondary"
                      size="sm"
                      className={TOUCH}
                      disabled={!abB}
                      onClick={() => void playVersion(abB)}
                    >
                      {t(`${P}.ab.playB`)}
                    </Button>
                    <Button
                      type="button"
                      variant="primary-soft"
                      size="sm"
                      className={TOUCH}
                      disabled={!abA || !abB || abA === abB}
                      data-testid="phonon-design-ab-play"
                      onClick={() => void playAB()}
                    >
                      {t(`${P}.ab.playBoth`)}
                    </Button>
                    {tryingKey && (
                      <Button
                        type="button"
                        variant="ghost"
                        size="sm"
                        className={TOUCH}
                        onClick={stopAll}
                      >
                        {t(`${P}.ab.stop`)}
                      </Button>
                    )}
                  </div>
                </div>
              )}
            </Section>

            {/* 4. Feintuning (lokal) */}
            {versions.length > 0 && (
              <Section title={t(`${P}.tune.title`)} testId="phonon-design-tune">
                <p className="text-xs text-text/70">{t(`${P}.tune.hint`)}</p>
                <div className="grid gap-2 sm:grid-cols-2">
                  <VersionSelect
                    label={t(`${P}.tune.a`)}
                    value={tuneA}
                    options={versionOptions}
                    onChange={setTuneA}
                  />
                  <VersionSelect
                    label={t(`${P}.tune.b`)}
                    value={tuneB}
                    options={versionOptions.filter((o) => o.value !== tuneA)}
                    clearable
                    placeholder={t(`${P}.tune.bNone`)}
                    onChange={setTuneB}
                  />
                </div>
                <Range
                  id="phonon-design-share"
                  label={t(`${P}.tune.share`)}
                  value={tuneShare}
                  min={0}
                  max={100}
                  step={5}
                  disabled={!tuneB || tuneB === tuneA}
                  display={t(`${P}.tune.shareValue`, { value: tuneShare })}
                  onChange={setTuneShare}
                />
                <Range
                  id="phonon-design-character"
                  label={t(`${P}.tune.character`)}
                  value={character}
                  min={CHARACTER_MIN}
                  max={CHARACTER_MAX}
                  step={0.05}
                  display={character.toLocaleString(i18n.language, {
                    minimumFractionDigits: 2,
                    maximumFractionDigits: 2,
                  })}
                  minLabel={t(`${P}.tune.characterLow`)}
                  maxLabel={t(`${P}.tune.characterHigh`)}
                  onChange={(v) => setCharacter(clampCharacter(v))}
                />
                <div className="flex flex-wrap items-end gap-2">
                  <div className="min-w-0 space-y-1">
                    <label
                      htmlFor="phonon-design-tune-label"
                      className="block text-xs font-medium text-text/80"
                    >
                      {t(`${P}.tune.label`)}
                    </label>
                    <Input
                      id="phonon-design-tune-label"
                      type="text"
                      value={tuneLabel}
                      maxLength={DRAFT_NAME_MAX}
                      placeholder={t(`${P}.tune.defaultLabel`, {
                        n: versions.length + 1,
                      })}
                      className="w-56 max-w-full"
                      data-testid="phonon-design-tune-label"
                      onChange={(e) => setTuneLabel(e.target.value)}
                    />
                  </div>
                  <Button
                    type="button"
                    variant="primary"
                    size="sm"
                    className={TOUCH}
                    disabled={working || !tuneA}
                    data-testid="phonon-design-tune-run"
                    onClick={() => void tune()}
                  >
                    {busy === "tune"
                      ? t(`${P}.tune.running`)
                      : t(`${P}.tune.run`)}
                  </Button>
                </div>
              </Section>
            )}

            {/* 5. Veröffentlichen */}
            {versions.length > 0 && (
              <Section
                title={t(`${P}.publish.title`)}
                testId="phonon-design-publish"
              >
                <p className="text-xs text-text/70">{t(`${P}.publish.hint`)}</p>
                <div className="grid gap-2 sm:grid-cols-2">
                  <VersionSelect
                    label={t(`${P}.publish.version`)}
                    value={pubVersion}
                    options={versionOptions}
                    onChange={(v) => {
                      setPubVersion(v);
                      setAskOverwrite(false);
                    }}
                  />
                  <div className="min-w-0 space-y-1">
                    <label
                      htmlFor="phonon-design-pub-name"
                      className="block text-xs font-medium text-text/80"
                    >
                      {t(`${P}.publish.name`)}
                    </label>
                    <Input
                      id="phonon-design-pub-name"
                      type="text"
                      value={pubName}
                      maxLength={DRAFT_NAME_MAX}
                      autoComplete="off"
                      className="w-full"
                      data-testid="phonon-design-pub-name"
                      onChange={(e) => {
                        setPubName(e.target.value);
                        setAskOverwrite(false);
                      }}
                    />
                  </div>
                </div>
                {askOverwrite && (
                  <p
                    role="alert"
                    className="text-xs text-amber-800 dark:text-amber-300"
                    data-testid="phonon-design-overwrite"
                  >
                    {t(`${P}.publish.overwrite`, { name: pubName.trim() })}
                  </p>
                )}
                <div className="flex flex-wrap gap-2">
                  <Button
                    type="button"
                    variant="primary"
                    size="sm"
                    className={TOUCH}
                    disabled={working || !pubVersion || !pubName.trim()}
                    data-testid="phonon-design-publish-run"
                    onClick={() => void publish(askOverwrite)}
                  >
                    {askOverwrite
                      ? t(`${P}.publish.replace`)
                      : t(`${P}.publish.run`)}
                  </Button>
                  {askOverwrite && (
                    <Button
                      type="button"
                      variant="secondary"
                      size="sm"
                      className={TOUCH}
                      onClick={() => setAskOverwrite(false)}
                    >
                      {t("common.cancel")}
                    </Button>
                  )}
                </div>
              </Section>
            )}
          </>
        )}

        {notice && (
          <p
            role="status"
            className="text-xs text-text/80"
            data-testid="phonon-design-notice"
          >
            {notice}
          </p>
        )}
        {saveProblem && (
          <div
            role="alert"
            className="space-y-2 rounded-md border border-red-500/40 bg-red-500/10 p-2"
            data-testid="phonon-design-save-problem"
          >
            <p
              className="text-xs text-red-600 dark:text-red-400"
              data-testid="phonon-design-error"
            >
              {saveProblem.message}
            </p>
            <p className="text-xs text-text/80">{t(`${P}.saveProblem.hint`)}</p>
            <div className="flex flex-wrap gap-2">
              <Button
                type="button"
                variant="primary"
                size="sm"
                className={TOUCH}
                disabled={working}
                data-testid="phonon-design-save-retry"
                onClick={retrySave}
              >
                {t(`${P}.saveProblem.retry`)}
              </Button>
              <Button
                type="button"
                variant="secondary"
                size="sm"
                className={TOUCH}
                disabled={working}
                data-testid="phonon-design-save-as-new"
                onClick={() => void saveAsNew()}
              >
                {t(`${P}.saveProblem.asNew`)}
              </Button>
              <Button
                type="button"
                variant="danger-ghost"
                size="sm"
                className={TOUCH}
                disabled={working}
                data-testid="phonon-design-save-discard"
                onClick={() => requestClose(true)}
              >
                {t(`${P}.saveProblem.discard`)}
              </Button>
            </div>
          </div>
        )}
        {error && !saveProblem && (
          <p
            role="alert"
            className="text-xs text-red-600 dark:text-red-400"
            data-testid="phonon-design-error"
          >
            {error}
          </p>
        )}
      </div>
    </Dialog>
  );
};

// ---------------------------------------------------------------------------------------------

const Section: React.FC<{
  title: string;
  testId: string;
  children: React.ReactNode;
}> = ({ title, testId, children }) => (
  <section
    aria-label={title}
    className="space-y-3 border-t border-mid-gray/20 pt-3"
    data-testid={testId}
  >
    <h4 className="text-sm font-semibold text-text">{title}</h4>
    {children}
  </section>
);

/** Merkmalsgruppe als Schaltflächen (aria-pressed); ein zweiter Klick nimmt die Auswahl zurück. */
function ChipGroup<T extends string>({
  legend,
  hint,
  group,
  values,
  selected,
  disabled = false,
  onToggle,
}: {
  legend: string;
  hint?: string;
  group: string;
  disabled?: boolean;
  values: readonly T[];
  selected: readonly T[];
  onToggle: (value: T) => void;
}) {
  const { t } = useTranslation();
  return (
    <fieldset className="min-w-0 space-y-1">
      <legend className="text-xs font-medium text-text/80">
        {legend}
        {hint && <span className="ml-2 font-normal text-text/70">{hint}</span>}
      </legend>
      <div className="flex flex-wrap gap-1.5">
        {values.map((v) => {
          const on = selected.includes(v);
          return (
            <button
              key={v}
              type="button"
              aria-pressed={on}
              disabled={disabled}
              data-testid={`phonon-design-trait-${group}-${v}`}
              className={`rounded-full border px-3 py-1 text-xs transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary disabled:cursor-default disabled:opacity-60 ${TOUCH} ${
                on
                  ? "border-logo-primary bg-logo-primary/20 font-medium text-text"
                  : "border-mid-gray/40 text-text/80 hover:bg-mid-gray/15 hover:text-text"
              }`}
              onClick={() => onToggle(v)}
            >
              {t(`${P}.traits.${group}.${v}`)}
            </button>
          );
        })}
      </div>
    </fieldset>
  );
}

const PlayToggle: React.FC<{
  playing: boolean;
  label: string;
  disabled?: boolean;
  onClick: () => void;
}> = ({ playing, label, disabled = false, onClick }) => (
  <button
    type="button"
    aria-label={label}
    title={label}
    disabled={disabled}
    className={`flex min-h-[44px] min-w-[44px] shrink-0 cursor-pointer items-center justify-center rounded-md transition-colors hover:bg-mid-gray/15 hover:text-text focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary disabled:cursor-default disabled:opacity-50 md:min-h-9 md:min-w-9 ${
      playing ? "text-logo-primary" : "text-text/70"
    }`}
    onClick={onClick}
  >
    {playing ? (
      <Square width={16} height={16} aria-hidden="true" />
    ) : (
      <Play width={16} height={16} aria-hidden="true" />
    )}
  </button>
);

const VersionSelect: React.FC<{
  label: string;
  value: string;
  options: { value: string; label: string }[];
  clearable?: boolean;
  placeholder?: string;
  onChange: (value: string) => void;
}> = ({ label, value, options, clearable = false, placeholder, onChange }) => (
  <div className="min-w-0 space-y-1">
    <span className="block text-xs font-medium text-text/80">{label}</span>
    <Select
      value={value || null}
      options={options}
      isClearable={clearable}
      menuPortal
      placeholder={placeholder}
      ariaLabel={label}
      onChange={(v) => onChange(v ?? "")}
    />
  </div>
);

const Range: React.FC<{
  id: string;
  label: string;
  value: number;
  min: number;
  max: number;
  step: number;
  display: string;
  disabled?: boolean;
  minLabel?: string;
  maxLabel?: string;
  onChange: (value: number) => void;
}> = ({
  id,
  label,
  value,
  min,
  max,
  step,
  display,
  disabled = false,
  minLabel,
  maxLabel,
  onChange,
}) => (
  <div className="min-w-0 space-y-1">
    <div className="flex items-baseline justify-between gap-2">
      <label htmlFor={id} className="text-xs font-medium text-text/80">
        {label}
      </label>
      <span className="text-xs tabular-nums text-text/80">{display}</span>
    </div>
    <input
      id={id}
      type="range"
      min={min}
      max={max}
      step={step}
      value={value}
      disabled={disabled}
      aria-valuetext={display}
      className={`w-full cursor-pointer accent-logo-primary disabled:cursor-not-allowed disabled:opacity-50 ${TOUCH}`}
      onChange={(e) => onChange(Number(e.target.value))}
    />
    {(minLabel || maxLabel) && (
      <div className="flex justify-between gap-2 text-xs text-text/70">
        <span>{minLabel}</span>
        <span>{maxLabel}</span>
      </div>
    )}
  </div>
);
