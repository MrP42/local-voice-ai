import React, { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { listen } from "@tauri-apps/api/event";
import { toast } from "sonner";
import { Sparkles, X } from "lucide-react";
import { useSettings } from "@/hooks/useSettings";
import { Button } from "@/components/ui/Button";
import { Select } from "@/components/ui/Select";
import { commands, type AutoTagOptions } from "@/bindings";
import { AutoTagDialog } from "./AutoTagDialog";
import {
  TAG_REGISTRY,
  resolveTag,
  tagInsertFor,
  worksWithoutStyleTags,
} from "@/lib/tags/registry";
import { useEngineCaps } from "../useEngineCaps";
import { useTagLanguage } from "./tagLanguage";
import type { ChipEditorSuggestion } from "../editor/TtsChipEditor";

// ---------------------------------------------------------------------------
// Reine Hilfsfunktionen (leicht testbar, hier ohne React) — der eigentliche
// Grund, warum Auto-Tagging ein eigenes Modul ist statt Inline-Code in
// TtsSettings.tsx: Offset-Umrechnung und Splice-Logik sind die Stellen, an
// denen ein Fehler einen falsch platzierten Tag bedeutet.
// ---------------------------------------------------------------------------

/**
 * Rechnet einen char-Offset (Unicode-Skalarwerte, wie Rust `chars().count()`
 * zählt — das liefert das Backend als `offset_chars`) in einen UTF-16-Offset
 * um, wie ihn JS-Strings (und damit `textarea.selectionStart`/`slice`)
 * verwenden. `for…of` iteriert über Codepoints (behandelt Surrogatpaare als
 * EIN Schritt); `ch.length` ist für Zeichen jenseits der Basisebene (Emoji
 * u. Ä.) 2, sonst 1 — genau der Unterschied, den die Umrechnung ausgleicht.
 */
export function charOffsetToUtf16(text: string, charOffset: number): number {
  let utf16 = 0;
  let chars = 0;
  for (const ch of text) {
    if (chars >= charOffset) break;
    utf16 += ch.length;
    chars += 1;
  }
  return utf16;
}

/** Ein Insertion-Eintrag, wie ihn `commands.ttsAutoTag` liefert (nur die
 *  fürs Frontend relevanten Felder). */
export interface AutoTagInsertion {
  offset_chars: number;
  tag: string;
}

let suggestionCounter = 0;

/** Stabile, eindeutige Id je Vorschlag — `crypto.randomUUID` wo vorhanden,
 *  sonst ein Zähler+Zeitstempel-Fallback (ältere Webviews). */
function makeSuggestionId(): string {
  if (typeof crypto !== "undefined" && "randomUUID" in crypto) {
    return crypto.randomUUID();
  }
  suggestionCounter += 1;
  return `autotag-${Date.now()}-${suggestionCounter}`;
}

/** Backend-Insertions (char-Offsets) → Editor-Suggestions (UTF-16-Offsets). */
export function insertionsToSuggestions(
  text: string,
  insertions: AutoTagInsertion[],
): ChipEditorSuggestion[] {
  return insertions.map((insertion) => ({
    id: makeSuggestionId(),
    offset: charOffsetToUtf16(text, insertion.offset_chars),
    tag: insertion.tag,
  }));
}

/**
 * Einen einzelnen Vorschlag annehmen oder verwerfen. Annehmen splict das Tag
 * an seinem Offset in den Text UND zieht alle VERBLEIBENDEN Vorschläge nach,
 * deren Offset auf oder hinter der Einfügestelle liegt (die eingefügte Länge
 * in UTF-16-Einheiten — schon die richtige Einheit, weil `offset` hier schon
 * UTF-16 ist). Verwerfen entfernt nur den Vorschlag, der Text bleibt unberührt.
 */
/** Vorschlag des Modells (englisch) in der Tag-Sprache des Nutzers. */
export const tagTextForName = (name: string, lang: string): string => {
  const tag = resolveTag(name);
  return tag ? `[${tagInsertFor(tag, lang)}]` : `[${name}]`;
};

export function resolveSuggestion(
  text: string,
  suggestions: ChipEditorSuggestion[],
  id: string,
  accept: boolean,
  tagLang = "en",
): { text: string; suggestions: ChipEditorSuggestion[]; inserted: boolean } {
  const target = suggestions.find((s) => s.id === id);
  if (!target) {
    return { text, suggestions, inserted: false };
  }
  const remaining = suggestions.filter((s) => s.id !== id);
  if (!accept) {
    return { text, suggestions: remaining, inserted: false };
  }
  const insertText = tagTextForName(target.tag, tagLang);
  const nextText =
    text.slice(0, target.offset) + insertText + text.slice(target.offset);
  const shifted = remaining.map((s) =>
    s.offset >= target.offset
      ? { ...s, offset: s.offset + insertText.length }
      : s,
  );
  return { text: nextText, suggestions: shifted, inserted: true };
}

/**
 * "Alle annehmen"/"Alle verwerfen": bei Annahme wird in OFFSET-ABSTEIGENDER
 * Reihenfolge gesplict — jede Einfügestelle liegt dann noch unberührt vom
 * Text davor, also ist keine Nachziehe-Rechnung nötig (Brief-Vorgabe).
 */
export function resolveAllSuggestions(
  text: string,
  suggestions: ChipEditorSuggestion[],
  accept: boolean,
  tagLang = "en",
): { text: string; suggestions: ChipEditorSuggestion[]; count: number } {
  const count = suggestions.length;
  if (count === 0) {
    return { text, suggestions, count: 0 };
  }
  if (!accept) {
    return { text, suggestions: [], count };
  }
  const descending = [...suggestions].sort((a, b) => b.offset - a.offset);
  let nextText = text;
  for (const s of descending) {
    nextText =
      nextText.slice(0, s.offset) +
      tagTextForName(s.tag, tagLang) +
      nextText.slice(s.offset);
  }
  return { text: nextText, suggestions: [], count };
}

// ---------------------------------------------------------------------------
// Die Leiste
// ---------------------------------------------------------------------------

/** UI-Sentinel fuer "Standard-KI" — leerer String gilt der Select-Komponente
 *  als "nichts gewaehlt" und zeigte den Platzhalter statt des Labels (gleiche
 *  Falle wie bei der Stimmenwahl weiter oben in TtsSettings.tsx, dort schon
 *  mit demselben Muster geloest). Settings-Wert bleibt "" — nur die UI-Seite
 *  bekommt den Sentinel. */
const DEFAULT_PROVIDER_UI_VALUE = "@default";

export interface AutoTagBarProps {
  /** Der Text des AKTIVEN Reiters (nur der Original-Reiter montiert diese
   *  Leiste — siehe TtsSettings.tsx). */
  text: string;
  /** Kennung des geladenen Stands (Seite und Ladenummer, lva#1249). Ändert sie
   *  sich während eines Laufs, gehören seine Vorschläge nicht mehr hierher. */
  inhalt?: string | null;
  /** Offene Vorschläge, UTF-16-Offsets — dieselbe Liste, die der Editor als
   *  `suggestions`-Prop bekommt. */
  suggestions: ChipEditorSuggestion[];
  /** Text, gegen den `suggestions`-Offsets aktuell gültig sind — `null` ohne
   *  offene Liste. Weicht `text` davon ab, hat der Nutzer seit der letzten
   *  Anwendung getippt: Annehmen würde blind splicen (Review-Befund 2). */
  sourceText: string | null;
  onSuggestionsChange: (
    next: ChipEditorSuggestion[],
    sourceText: string | null,
  ) => void;
  /** Text wirklich ändern (Annehmen) — bekommt den vorherigen Text mit, damit
   *  der Aufrufer einen Undo-Toast anbieten kann. */
  onApplyText: (nextText: string, previousText: string, count: number) => void;
  /** Anbieter- und Geraetewahl mit anzeigen. Aus, wenn sie woanders stehen
   *  (Einstellungen -> Vorlesen), damit die Leiste nur noch der Knopf ist. */
  showSettings?: boolean;
  /** Einstellungen des Laufs (je Seite persistiert) und ihre Aenderung. */
  options: AutoTagOptions;
  onOptionsChange: (next: AutoTagOptions) => void;
  uiLang: string;
  /** Dialog von außen steuern (z. B. aus einem Menüeintrag der Bedienspalte).
   *  Ohne Angabe verwaltet die Leiste ihn selbst über ihren Knopf. */
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  /** Eigenen Knopf weglassen: die Leiste zeigt dann nur noch Fortschritt,
   *  Abbrechen, Vorschlagszähler und Fehler. */
  hideTrigger?: boolean;
  /** Meldet den Ladezustand nach außen, damit der auslösende Menüeintrag ihn
   *  anzeigen kann. */
  onLoadingChange?: (loading: boolean) => void;
}

export const DEFAULT_TAG_PROVIDER_UI_VALUE = DEFAULT_PROVIDER_UI_VALUE;

export const AutoTagBar: React.FC<AutoTagBarProps> = ({
  showSettings = true,
  text,
  inhalt = null,
  suggestions,
  sourceText,
  onSuggestionsChange,
  onApplyText,
  options,
  onOptionsChange,
  uiLang,
  open,
  onOpenChange,
  hideTrigger = false,
  onLoadingChange,
}) => {
  const engineCaps = useEngineCaps();
  const { t } = useTranslation();
  const { getSetting, updateSetting } = useSettings();
  const tagLang = useTagLanguage();
  const [loading, setLoading] = useState(false);
  // Der Knopf oeffnet erst den Dialog; gestartet wird aus dem Dialog.
  const [internalOpen, setInternalOpen] = useState(false);
  const dialogOpen = open ?? internalOpen;
  const setDialogOpen = onOpenChange ?? setInternalOpen;
  useEffect(() => {
    onLoadingChange?.(loading);
  }, [loading, onLoadingChange]);
  const [error, setError] = useState<string | null>(null);
  /** Fortschritt des laufenden Auto-Taggings (Abschnitte), null = kein Lauf. */
  const [progress, setProgress] = useState<{
    done: number;
    total: number;
  } | null>(null);

  // Immer der ZULETZT gerenderte Text — anders als eine in runAutoTag()
  // eingefangene Variable bleibt ein Ref waehrend eines laufenden `await`
  // aktuell, wenn der Nutzer zwischenzeitlich weiterschreibt (Review-Befund 2).
  const textRef = useRef(text);
  useEffect(() => {
    textRef.current = text;
  }, [text]);
  const inhaltRef = useRef(inhalt);
  inhaltRef.current = inhalt;

  const providerValue = getSetting("tts_tag_provider") ?? "";
  const activeProviderId = getSetting("post_process_provider_id") ?? "";
  const anthropicKey =
    (
      getSetting("post_process_api_keys") as Record<string, string> | undefined
    )?.["anthropic"] ?? "";
  // Wirksamer Provider fürs Auto-Tagging: die Select-Wahl, oder — bei "" —
  // was ohnehin fürs Post-Processing aktiv ist. Nur DANN kann der fehlende
  // Anthropic-Key vorab (ohne Netzwerk-Anfrage) erkannt werden.
  const effectiveProviderId = providerValue || activeProviderId;
  const missingAnthropicKey =
    effectiveProviderId === "anthropic" && anthropicKey.trim() === "";

  // Claude erscheint nur, wenn ein Anthropic-Schluessel hinterlegt ist. Ohne
  // Schluessel waere der Eintrag ein Versprechen, das beim ersten Klick bricht.
  const providerOptions = [
    {
      value: DEFAULT_PROVIDER_UI_VALUE,
      label: t("tts.autotag.providerDefault"),
    },
    ...(anthropicKey.trim() !== ""
      ? [{ value: "anthropic", label: t("tts.autotag.providerClaude") }]
      : []),
  ];

  // Geraetewahl fuers LOKALE Ollama (bei entfernten Anbietern wirkungslos):
  // auto = GPU nur, wenn der TTS-Server sie nicht braucht; cpu/gpu = fest.
  const deviceValue = getSetting("tts_tag_device") ?? "auto";
  const deviceOptions = [
    { value: "auto", label: t("tts.autotag.deviceAuto") },
    { value: "cpu", label: t("tts.autotag.deviceCpu") },
    { value: "gpu", label: t("tts.autotag.deviceGpu") },
  ];

  const runAutoTag = async (runOptions: AutoTagOptions) => {
    if (!text.trim() || loading) return;
    if (missingAnthropicKey) {
      setError(t("tts.autotag.missingApiKey"));
      return;
    }
    setError(null);
    setLoading(true);
    setProgress(null);
    const textAtStart = text;
    const inhaltAtStart = inhaltRef.current;
    const anderer = () => inhaltRef.current !== inhaltAtStart;
    // Ohne Stil-Tags (Phonon) nur, was wirkt: Pausen und bei `pace_tags` Tempo.
    // Das Backend schreibt dann den Vortrags-Prompt für Satzbetonung statt Emotionen.
    const allowedTags = (
      engineCaps.styleTags
        ? TAG_REGISTRY
        : TAG_REGISTRY.filter((tag) =>
            worksWithoutStyleTags(tag, engineCaps.paceTags),
          )
    ).map((tag) => tag.insert);

    // Abschnittsweise Vorschlaege: das Backend meldet je fertigem Abschnitt
    // ein Event mit dessen Insertions — die erscheinen SOFORT als Vorschlaege
    // (Tag fuer Tag statt alles am Ende). `accumulated` sammelt sie, weil die
    // `suggestions`-Prop waehrend eines laufenden await veraltet sein kann.
    const accumulated: ChipEditorSuggestion[] = [];
    const unlisten = await listen<{
      done: number;
      total: number;
      insertions: AutoTagInsertion[];
    }>("tts-autotag-progress", (e) => {
      setProgress({ done: e.payload.done, total: e.payload.total });
      // Race (Review-Befund 2): tippt der Nutzer waehrenddessen, sind die
      // Offsets gegen den FALSCHEN Text berechnet — Events dann ignorieren.
      if (textRef.current !== textAtStart || anderer()) return;
      if (e.payload.insertions.length > 0) {
        accumulated.push(
          ...insertionsToSuggestions(textAtStart, e.payload.insertions),
        );
        onSuggestionsChange([...accumulated], textAtStart);
      }
    });

    const result = await commands.ttsAutoTag(
      textAtStart,
      allowedTags,
      providerValue || null,
      runOptions,
    );
    unlisten();
    setLoading(false);
    setProgress(null);
    if (result.status === "error") {
      setError(result.error);
      return;
    }
    // Inzwischen ein anderer geladener Stand: dessen Vorschläge nicht anfassen.
    if (anderer()) return;
    // Dieselbe Race-Pruefung fuers Endergebnis: weicht der Text inzwischen
    // ab, werden die Vorschlaege verworfen statt falsch positioniert gezeigt.
    if (textRef.current !== textAtStart) {
      setError(t("tts.autotag.textChangedDuringRun"));
      onSuggestionsChange([], null);
      return;
    }
    // Autoritative Endliste (bei Abbruch: das bis dahin Gesammelte) —
    // ersetzt die per Event aufgelaufenen Vorschlaege deckungsgleich.
    onSuggestionsChange(
      insertionsToSuggestions(textAtStart, result.data),
      textAtStart,
    );
  };

  const cancelAutoTag = () => {
    void commands.ttsAutoTagCancel();
  };

  const acceptAll = () => {
    if (suggestions.length === 0) return;
    if (sourceText !== null && text !== sourceText) {
      // Seit der letzten Anwendung wurde getippt — die Offsets sind nicht
      // mehr vertrauenswuerdig: verwerfen statt blind zu splicen.
      onSuggestionsChange([], null);
      toast.info(t("tts.autotag.staleSuggestionsDiscarded"));
      return;
    }
    const outcome = resolveAllSuggestions(text, suggestions, true, tagLang);
    onSuggestionsChange(outcome.suggestions, null);
    if (outcome.text !== text) {
      onApplyText(outcome.text, text, outcome.count);
    }
  };

  const rejectAll = () => {
    onSuggestionsChange(
      resolveAllSuggestions(text, suggestions, false).suggestions,
      null,
    );
  };

  return (
    <div
      className={
        showSettings
          ? "flex flex-wrap items-center gap-2 rounded-lg border border-mid-gray/20 px-2 py-1.5"
          : "flex flex-col items-stretch gap-2 empty:hidden"
      }
    >
      {!hideTrigger && (
        <Button
          variant="secondary"
          size="sm"
          className={showSettings ? undefined : "w-full justify-start"}
          onClick={() => setDialogOpen(true)}
          disabled={loading || !text.trim()}
          data-testid="autotag-open"
          title={t("tts.autotag.button")}
          aria-label={t("tts.autotag.button")}
        >
          <Sparkles
            width={14}
            height={14}
            className={loading ? "animate-spin" : ""}
          />
          {t("tts.autotag.button")}
        </Button>
      )}
      {showSettings && (
        <>
          <div className="w-40">
            <Select
              value={
                providerValue === "" ? DEFAULT_PROVIDER_UI_VALUE : providerValue
              }
              options={providerOptions}
              isClearable={false}
              onChange={(value) => {
                void updateSetting(
                  "tts_tag_provider",
                  value === DEFAULT_PROVIDER_UI_VALUE ? "" : (value ?? ""),
                );
              }}
            />
          </div>
          <div className="w-40" title={t("tts.autotag.deviceHint")}>
            <Select
              value={deviceValue}
              options={deviceOptions}
              isClearable={false}
              onChange={(value) => {
                void updateSetting("tts_tag_device", value ?? "auto");
              }}
            />
          </div>
        </>
      )}
      {loading && (
        <>
          <span className="text-xs text-text/60" aria-live="polite">
            {progress
              ? t("tts.autotag.progress", {
                  done: progress.done,
                  total: progress.total,
                })
              : t("tts.autotag.starting")}
          </span>
          <Button
            variant="secondary"
            size="sm"
            onClick={cancelAutoTag}
            title={t("tts.autotag.cancel")}
            aria-label={t("tts.autotag.cancel")}
          >
            <X width={14} height={14} />
            {t("tts.autotag.cancel")}
          </Button>
        </>
      )}
      {suggestions.length > 0 && (
        <>
          <span className="text-xs text-text/60">
            {t("tts.autotag.counter", { count: suggestions.length })}
          </span>
          <Button variant="secondary" size="sm" onClick={acceptAll}>
            {t("tts.autotag.acceptAll")}
          </Button>
          <Button variant="secondary" size="sm" onClick={rejectAll}>
            {t("tts.autotag.rejectAll")}
          </Button>
        </>
      )}
      {error && (
        <p className="w-full text-xs text-red-500 break-words">{error}</p>
      )}
      <AutoTagDialog
        open={dialogOpen}
        onOpenChange={setDialogOpen}
        options={options}
        onOptionsChange={onOptionsChange}
        onRun={(o) => void runAutoTag(o)}
        uiLang={uiLang}
      />
    </div>
  );
};
