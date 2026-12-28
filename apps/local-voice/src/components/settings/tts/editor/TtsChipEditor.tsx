import React, {
  useCallback,
  useEffect,
  useImperativeHandle,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { Check, X } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import type { TagDef } from "@/lib/tags/types";
import { tagInsertFor } from "@/lib/tags/registry";
import { cleanPasted, type PasteCleanResult } from "@/lib/reader/pasteCleanup";
import {
  fitsEntry,
  makeOversizedEntry,
  makePasteEntry,
  rawExceedsEntryLimit,
  type PasteLogEntry,
} from "@/lib/reader/pasteLog";
import { useTagLanguage } from "../tags/tagLanguage";
import {
  TagAutocomplete,
  type TagAutocompleteHandle,
} from "../tags/TagAutocomplete";
import { TagContextMenu } from "../tags/TagContextMenu";
import { Play, PlayCircle, Replace } from "lucide-react";
import { ReplaceAllDialog } from "./ReplaceAllDialog";
import { eingabenGesperrt } from "@/lib/eingabeSperre";
import { alsMutation, beginneMutation } from "@/lib/mutationen";

// ---------------------------------------------------------------------------
// BINDENDER Vertrag (Paket-Brief B-T3): Ein späteres Paket baut einen
// Sprecher-Provider gegen genau diese Schnittstellen. Felder nicht umbenennen,
// nichts Verpflichtendes ergänzen — optionale Erweiterungen sind erlaubt und
// als solche kommentiert.
// ---------------------------------------------------------------------------

/** Ein Fund eines Providers im Text. `start`/`end` sind UTF-16-Offsets
 *  (String-Indizes, wie `slice` sie nimmt), `raw` der exakte Ausschnitt. */
/** Ergebnis von `onPasteRecord`: gesichert, gescheitert oder Protokoll voll. */
export type PasteRecordResult = "saved" | "failed" | "full";

export interface ChipMatch {
  start: number;
  end: number;
  raw: string;
}

export interface ChipRenderSpec {
  label: string;
  /** CSS-Custom-Property-Name (ohne führendes `--`) einer Palettenfarbe.
   *  Ohne Token (und ohne `color`) gilt das dezente Gelb der Tag-Chips. */
  colorToken?: string;
  /** Fertige CSS-Farbe (z. B. aus der Stimmen-Registry, die Palette-Keys
   *  statt Theme-Variablen führt). Schlägt `colorToken`. */
  color?: string;
  /** Gesetzt heißt: dieser Chip eröffnet eine Strecke. Der Text AB dem Chip
   *  bis zum nächsten Chip mit `rangeColor` bekommt diese Farbe als sehr
   *  blassen Hintergrund — so ist auf einen Blick zu sehen, welcher Sprecher
   *  welchen Text spricht. */
  rangeColor?: string;
  state: "ok" | "invalid" | "suggestion";
  icon?: LucideIcon;
}

export interface ChipPopoverApi {
  close(): void;
  replaceRange(start: number, end: number, insert: string): void;
}

/** Was ein Provider-Abschnitt im Kontextmenü tun darf. */
export interface ChipMenuApi {
  /** Ersetzt die Selektion zum Zeitpunkt des Rechtsklicks (bzw. fügt am
   *  Caret ein) — mit nativem Undo-Schritt. Schließt das Menü. */
  insertAtSelection(text: string): void;
  close(): void;
  /** Optionale Erweiterung (Sprecher ändern): Text und Caret zum Zeitpunkt
   *  des Rechtsklicks. */
  text?: string;
  caret?: number;
  /** Optionale Erweiterung: Bereich ersetzen (nativer Undo-Schritt), bzw.
   *  den ganzen Text in EINEM Schritt ersetzen. Beide schließen das Menü. */
  replaceRange?(start: number, end: number, insert: string): void;
  replaceText?(next: string): void;
  /** Optionale Erweiterung: den Sprecher mit diesem Namen auf ALLEN Seiten
   *  ersetzen (oeffnet den Dialog der Seite). Schliesst das Menue. */
  replaceEverywhere?(name: string): void;
}

export interface ChipProvider {
  /** "tag" oder "speaker". */
  id: string;
  scan(text: string): ChipMatch[];
  render(m: ChipMatch): ChipRenderSpec;
  popover?(m: ChipMatch, api: ChipPopoverApi): React.ReactNode;
  /** Optionale Erweiterung: Meldungstext für `state:"invalid"`-Chips
   *  (landet in `onIssues`); ohne sie dient das Render-Label als Meldung. */
  issueMessage?(m: ChipMatch): string;
  /** Optionaler eigener Abschnitt im Kontextmenü des Editors — so bringt
   *  jeder Provider sein Einfügen selbst mit, ohne dass der Editor die
   *  Domäne kennen muss. */
  menuSection?(api: ChipMenuApi): React.ReactNode;
}

export interface ChipEditorIssue {
  providerId: string;
  match: ChipMatch;
  message: string;
}

/** Auto-Tagging-Vorschau (späteres Paket liefert sie): ein vorgeschlagenes
 *  Tag an einem Text-Offset, das noch NICHT im Text steht. */
export interface ChipEditorSuggestion {
  id: string;
  offset: number;
  tag: string;
}

export interface ChipEditorInsertApi {
  insertAtCursor(text: string): void;
  /** Optionale Erweiterung (Skript-Pruefung): Bereich ersetzen -- mit
   *  nativem Undo-Schritt, wie die Chip-Popover es tun. */
  replaceRange?(start: number, end: number, text: string): void;
  /** Optionale Erweiterung (Skript-Pruefung): Stelle in den sichtbaren
   *  Bereich scrollen, Textfeld fokussieren und den Bereich markieren. */
  revealRange?(start: number, end: number): void;
  /** Optionale Erweiterung über den Vertrag hinaus (Palette-Drag):
   *  Einfügen an Viewport-Koordinaten. `false`, wenn der Punkt nicht über
   *  dem Editor liegt. Optionales Member, damit ein wörtlich gegen den
   *  Brief-Vertrag (`{ insertAtCursor }`) typisierter Consumer kompiliert —
   *  dieser Editor stellt es immer bereit. */
  insertAtPoint?(x: number, y: number, text: string): boolean;
  /** Optionale Erweiterung (Editor-Menü): aktuelle Markierung. */
  getSelection?(): { start: number; end: number };
}

/** Ein Befund der Skript-Pruefung, den der Editor sichtbar macht: wellig
 *  unterstrichen im Text plus Marke am linken Rand der Zeile. Der Editor
 *  kennt die Art des Befunds nicht -- nur die Stelle und den Hinweistext. */
export interface ChipEditorFinding {
  start: number;
  end: number;
  message: string;
}

interface TtsChipEditorProps {
  value: string;
  onChange: (t: string) => void;
  providers: ChipProvider[];
  /** Aggregiert alle `state:"invalid"`-Chips — damit die Seite Play/Export
   *  blockieren kann (Brief-Zusicherung 3). */
  onIssues?: (issues: ChipEditorIssue[]) => void;
  rows?: number;
  placeholder?: string;
  /** Gesperrt, etwa solange die Seite lädt oder nicht gelesen werden konnte. */
  readOnly?: boolean;
  lang?: string;
  className?: string;
  insertApiRef?: React.Ref<ChipEditorInsertApi>;
  suggestions?: ChipEditorSuggestion[];
  onResolveSuggestion?: (id: string, accept: boolean) => void;
  /** Optionale Erweiterung: Befunde der Skript-Pruefung (siehe
   *  `ChipEditorFinding`). Ohne Liste aendert sich nichts am Rendering. */
  findings?: ChipEditorFinding[];
  /** Eigene Historie der Seite (useTextHistory): Strg+Z / Strg+Y bzw.
   *  Strg+Umschalt+Z landen hier statt in der nativen Textarea-Historie,
   *  damit ALLE Aenderungen (auch programmatische) einen Schritt haben. */
  onUndo?: () => void;
  onRedo?: () => void;
  /** Vorlesen ab der Rechtsklick-Stelle (bzw. nur diesen Satz). Der Offset
   *  ist ein Zeichen-Offset (Codepoints), wie ihn das Backend erwartet. */
  onSpeakFrom?: (charOffset: number, onlyOne: boolean) => void;
  /** Sprecher `<Name>` auf allen Seiten ersetzen (Rechtsklick auf den Marker). */
  onReplaceSpeakerEverywhere?: (name: string) => void;
  /** Kontextmenü bietet nur Pausen-Tags an (Engine ohne Stil-Tags). */
  pausesOnly?: boolean;
  /** Name der Engine für den Hinweis bei `pausesOnly`. */
  engineLabel?: string;
  /** Rechtschreibprüfung des Systems (Editor-Menü), Standard an. */
  spellCheck?: boolean;
  /** Eingefügten Text nach festen Regeln bereinigen (Seitenzahlen, Kopfzeilen,
   *  Web-Reste, unsichtbare Zeichen). Hinweis mit „Rückgängig“; nur der
   *  Original-Editor einer Vorlesen-Seite setzt das. */
  cleanPaste?: boolean;
  /** Rohfassung einer Einfügung sichern, BEVOR bereinigt wird (Seitenzustand).
   *  `failed`: Sichern gescheitert; `full`: Grenze der Rohfassungen erreicht
   *  (es wird nichts verdrängt). Der Text wird dann unverändert eingefügt. */
  onPasteRecord?: (entry: PasteLogEntry) => Promise<PasteRecordResult>;
  /** Öffnet den Dialog „Letzte Einfügungen“ (Aktion im Hinweis „Rohfassungen voll“). */
  onOpenPasteLog?: () => void;
  /** Kennung des Dokuments (Seiten-ID): eine ausstehende Einfügung ändert
   *  nur das Dokument, in dem sie begonnen hat. */
  docKey?: string;
}

// ---------------------------------------------------------------------------
// Metrik-Deckungsgleichheit Mirror ↔ textarea
// ---------------------------------------------------------------------------

/**
 * Exakt die Klassen von `ui/Textarea` (Basis, dann Default-Variante, gleiche
 * Reihenfolge). Mirror und textarea tragen DENSELBEN String — wie auch immer
 * Tailwind die px-2/px-3-Doppelung der Vorlage auflöst, es löst sie für beide
 * gleich auf, und damit bleiben Padding, Font und Umbruch zeichenidentisch.
 * `whitespace-pre-wrap`/`break-words` sind für die textarea ohnehin die
 * UA-Defaults; explizit gesetzt gelten sie garantiert auch für den Mirror.
 */
const METRIC_CLASSES =
  "px-2 py-1 text-sm font-semibold px-3 py-2 text-start whitespace-pre-wrap break-words";

/** Sichtbarkeit/Interaktion der textarea — identisch zu `ui/Textarea`
 *  (default-Variante), plus w-full/block für den Overlay-Aufbau. */
const TEXTAREA_CLASSES =
  "block w-full bg-mid-gray/10 border border-mid-gray/80 rounded-md " +
  "transition-[background-color,border-color] duration-150 " +
  "hover:bg-logo-primary/10 hover:border-logo-primary " +
  "focus:outline-none focus:bg-logo-primary/10 focus:border-logo-primary " +
  "resize-y min-h-[100px] caret-text";

type AnchorRect = { left: number; top: number; bottom: number };

const toAnchor = (r: DOMRect): AnchorRect => ({
  left: r.left,
  top: r.top,
  bottom: r.bottom,
});

// ---------------------------------------------------------------------------
// Popover-Rahmen: fixiert, per Anker-Rect positioniert, an den Viewport
// geklemmt. Escape und Außenklick schließen. Keine Animationen — damit ist
// `prefers-reduced-motion` trivially erfüllt.
// ---------------------------------------------------------------------------

const AnchoredPopover: React.FC<{
  anchor: AnchorRect;
  onClose: () => void;
  ariaLabel: string;
  className?: string;
  children: React.ReactNode;
}> = ({ anchor, onClose, ariaLabel, className = "", children }) => {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const width = el.offsetWidth;
    const height = el.offsetHeight;
    const left = Math.min(
      Math.max(8, anchor.left),
      Math.max(8, window.innerWidth - width - 8),
    );
    let top = anchor.bottom + 4;
    if (top + height > window.innerHeight - 8) {
      top = Math.max(8, anchor.top - height - 4);
    }
    setPos({ left, top });
  }, [anchor]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        onClose();
      }
    };
    const onPointerDown = (event: PointerEvent) => {
      if (ref.current && !ref.current.contains(event.target as Node)) {
        onClose();
      }
    };
    // Scrollt die SEITE (nicht eine Liste im Popover selbst), stünde das
    // fixierte Popover an veralteten Viewport-Koordinaten — schließen.
    // capture, weil scroll-Ereignisse nicht bubbeln.
    const onScroll = (event: Event) => {
      if (
        ref.current &&
        event.target instanceof Node &&
        ref.current.contains(event.target)
      ) {
        return;
      }
      onClose();
    };
    document.addEventListener("keydown", onKey, true);
    document.addEventListener("pointerdown", onPointerDown, true);
    document.addEventListener("scroll", onScroll, true);
    return () => {
      document.removeEventListener("keydown", onKey, true);
      document.removeEventListener("pointerdown", onPointerDown, true);
      document.removeEventListener("scroll", onScroll, true);
    };
  }, [onClose]);

  return createPortal(
    <div
      ref={ref}
      role="dialog"
      aria-label={ariaLabel}
      tabIndex={-1}
      style={
        pos
          ? { left: pos.left, top: pos.top }
          : { left: -9999, top: 0, visibility: "hidden" }
      }
      className={`fixed z-50 rounded-lg border border-mid-gray/40 bg-background shadow-lg ${className}`}
    >
      {children}
    </div>,
    document.body,
  );
};

// ---------------------------------------------------------------------------
// Mirror-Segmente
// ---------------------------------------------------------------------------

interface RenderedMatch {
  providerId: string;
  match: ChipMatch;
  spec: ChipRenderSpec;
  hasPopover: boolean;
  message: string;
}

type Segment =
  | {
      kind: "text";
      start: number;
      text: string;
      color?: string;
      /** Index in `findings`, wenn das Stueck in einem Befund liegt. */
      finding?: number;
    }
  | { kind: "chip"; rendered: RenderedMatch }
  | { kind: "suggestion"; suggestion: ChipEditorSuggestion; offset: number }
  | { kind: "caret"; offset: number };

/** Chips färben den Originaltext ein, sie ersetzen ihn nicht: Hintergrund
 *  per Klasse, Rand per Outline (nach innen versetzt) — beides ohne
 *  Layout-Breite, damit die Metrik zeichenidentisch zur textarea bleibt. */
const chipStateClasses = (state: ChipRenderSpec["state"]): string => {
  switch (state) {
    case "invalid":
      return "bg-red-500/15 outline-solid outline-1 -outline-offset-1 outline-red-500/50";
    case "suggestion":
      return "bg-logo-primary/10 outline-dashed outline-1 -outline-offset-1 outline-logo-primary/60";
    default:
      // Dezentes Gelb + Ink — die TagChip-Stile aus A2, nur ohne Padding/Rand.
      return "bg-logo-primary/15 dark:bg-logo-primary/20 outline-solid outline-1 -outline-offset-1 outline-logo-primary/40";
  }
};

const chipColorStyle = (
  spec: ChipRenderSpec,
): React.CSSProperties | undefined => {
  const color = spec.color ?? (spec.colorToken && `var(--${spec.colorToken})`);
  if (!color) return undefined;
  return {
    backgroundColor: `color-mix(in srgb, ${color} 18%, transparent)`,
    outlineColor: `color-mix(in srgb, ${color} 45%, transparent)`,
  };
};

/** Hintergrund einer Sprecherstrecke — deutlich blasser als ein Chip, damit
 *  der Text lesbar bleibt und die Chips die Blickpunkte bleiben. */
const rangeStyle = (color: string): React.CSSProperties => ({
  backgroundColor: `color-mix(in srgb, ${color} 9%, transparent)`,
});

/** Wellige rote Unterstreichung wie ein Rechtschreibfehler in Word. Nur
 *  Dekoration, keine Layout-Breite -- die Metrik bleibt zeichenidentisch. */
const FINDING_CLASSES =
  "underline decoration-wavy decoration-red-500 decoration-[1.5px] underline-offset-2 [text-decoration-skip-ink:none]";

type PopoverState =
  | { kind: "chip"; rendered: RenderedMatch; anchor: AnchorRect }
  | {
      kind: "suggestion";
      suggestion: ChipEditorSuggestion;
      anchor: AnchorRect;
    };

// ---------------------------------------------------------------------------
// Der Editor
// ---------------------------------------------------------------------------

/**
 * Mirror-Overlay-Editor: Die native textarea bleibt die einzige Wahrheit
 * (Undo/IME/RTL/Screenreader nativ); ein zeichenidentischer Mirror liegt
 * darüber und färbt Provider-Funde als Chips ein. Der Mirror ist
 * `pointer-events: none` — nur Chip-Spans (und Vorschlags-Anker) fangen
 * Zeigerereignisse.
 */
export const TtsChipEditor: React.FC<TtsChipEditorProps> = ({
  value,
  onChange,
  providers,
  onIssues,
  rows,
  placeholder,
  readOnly = false,
  lang,
  className = "",
  insertApiRef,
  suggestions,
  onResolveSuggestion,
  findings,
  onUndo,
  onRedo,
  onSpeakFrom,
  onReplaceSpeakerEverywhere,
  pausesOnly,
  engineLabel,
  spellCheck = true,
  cleanPaste = false,
  onPasteRecord,
  onOpenPasteLog,
  docKey,
}) => {
  const { t } = useTranslation();
  const tagLang = useTagLanguage();
  const taRef = useRef<HTMLTextAreaElement>(null);
  const mirrorRef = useRef<HTMLDivElement>(null);

  const valueRef = useRef(value);
  /** Schreibschutz auch für den Ersatzweg und programmatisches Einfügen
   *  (lva#1256): `readOnly` der textarea hält nur Tastatur und Maus auf. */
  const readOnlyRef = useRef(readOnly);
  readOnlyRef.current = readOnly;
  useEffect(() => {
    valueRef.current = value;
  }, [value]);
  const onChangeRef = useRef(onChange);
  onChangeRef.current = onChange;
  const docKeyRef = useRef(docKey);
  docKeyRef.current = docKey;

  const [composing, setComposing] = useState(false);
  const composingRef = useRef(false);

  const [popover, setPopover] = useState<PopoverState | null>(null);

  /** Autocomplete: Caret steht hinter einem ungeschlossenen `[`. */
  const [ac, setAc] = useState<{ bracket: number; caret: number } | null>(null);
  const [acRect, setAcRect] = useState<AnchorRect | null>(null);
  const acHandleRef = useRef<TagAutocompleteHandle>(null);
  /** Per Escape verworfen — für DIESE Klammer nicht wieder öffnen. */
  const dismissedRef = useRef<number | null>(null);

  /** Kontextmenü: Ort + die Selektion zum Zeitpunkt des Rechtsklicks. */
  const [menu, setMenu] = useState<{
    x: number;
    y: number;
    selStart: number;
    selEnd: number;
    /** `docKey` beim Öffnen: Offsets und Text gelten nur für dieses Dokument. */
    doc: string | null | undefined;
  } | null>(null);

  /** Zwingt Anker-Neuvermessung (Scroll/Resize) ohne Layout-Umbau. */
  const [tick, setTick] = useState(0);

  // ---- Scan + Überlappungsregel (Brief-Zusicherung 1) --------------------

  const rendered = useMemo<RenderedMatch[]>(() => {
    const all: Array<{ providerId: string; match: ChipMatch }> = [];
    for (const provider of providers) {
      for (const match of provider.scan(value)) {
        all.push({ providerId: provider.id, match });
      }
    }
    // Stabil nach Start sortiert; bei Überlapp gewinnt der frühere Start
    // (bei gleichem Start der zuerst gelistete Provider).
    all.sort((a, b) => a.match.start - b.match.start);
    const result: RenderedMatch[] = [];
    let lastEnd = 0;
    for (const entry of all) {
      if (entry.match.start < lastEnd && result.length > 0) continue;
      const provider = providers.find((p) => p.id === entry.providerId);
      if (!provider) continue;
      const spec = provider.render(entry.match);
      result.push({
        providerId: entry.providerId,
        match: entry.match,
        spec,
        hasPopover: typeof provider.popover === "function",
        message:
          spec.state === "invalid"
            ? (provider.issueMessage?.(entry.match) ?? spec.label)
            : "",
      });
      lastEnd = entry.match.end;
    }
    return result;
  }, [providers, value]);

  // ---- onIssues (Brief-Zusicherung 3) ------------------------------------

  const issues = useMemo<ChipEditorIssue[]>(
    () =>
      rendered
        .filter((r) => r.spec.state === "invalid")
        .map((r) => ({
          providerId: r.providerId,
          match: r.match,
          message: r.message,
        })),
    [rendered],
  );
  const issuesKey = issues
    .map((i) => `${i.providerId}:${i.match.start}:${i.match.end}:${i.message}`)
    .join("|");
  const lastIssuesKey = useRef<string | null>(null);
  useEffect(() => {
    if (!onIssues) return;
    if (lastIssuesKey.current === issuesKey) return;
    lastIssuesKey.current = issuesKey;
    onIssues(issues);
    // issuesKey deckt den Inhalt von issues vollständig ab.
  }, [issuesKey, onIssues]);

  // ---- Einfügen mit nativer Undo-Historie (Brief-Zusicherung 2) ----------

  /**
   * Einfügen/Ersetzen über `document.execCommand('insertText')` in der
   * fokussierten textarea, damit Strg+Z funktioniert; Löschen über
   * `execCommand('delete')` (insertText mit Leerstring meldet Chromium als
   * Fehlschlag). Fallback: manueller Offset-Splice per setState — dann ohne
   * nativen Undo-Schritt.
   */
  const execInsert = useCallback(
    (ta: HTMLTextAreaElement, start: number, end: number, insert: string) => {
      if (readOnlyRef.current) return;
      if (insert === "" && start === end) return;
      ta.focus();
      ta.setSelectionRange(start, end);
      let ok = false;
      // Unter der Eingabesperre vor dem Beenden (lva#1256) schluckt sie
      // `beforeinput` und nimmt den Fokus: dann direkt einsetzen.
      try {
        ok = eingabenGesperrt()
          ? false
          : insert === ""
            ? document.execCommand("delete")
            : document.execCommand("insertText", false, insert);
      } catch {
        ok = false;
      }
      if (!ok) {
        const current = valueRef.current;
        const next = current.slice(0, start) + insert + current.slice(end);
        valueRef.current = next;
        onChangeRef.current(next);
        const caret = start + insert.length;
        window.requestAnimationFrame(() => {
          ta.setSelectionRange(caret, caret);
        });
      }
    },
    [],
  );

  const replaceRange = useCallback(
    (start: number, end: number, insert: string) => {
      const ta = taRef.current;
      if (!ta) return;
      execInsert(ta, start, end, insert);
    },
    [execInsert],
  );

  const insertAtCursor = useCallback(
    (text: string) => {
      const ta = taRef.current;
      if (!ta) return;
      execInsert(ta, ta.selectionStart, ta.selectionEnd, text);
    },
    [execInsert],
  );

  /** Rohfassungen voll: der Text kommt unverändert ins Dokument, der Hinweis
   *  führt zum Aufräumen („Letzte Einfügungen“). Nichts wird verdrängt. */
  const noteFull = useCallback(
    () =>
      toast(t("tts.editorMenu.pasteFull"), {
        id: "paste-cleanup",
        duration: 15000,
        action: onOpenPasteLog
          ? {
              label: t("tts.editorMenu.pasteFullAction"),
              onClick: onOpenPasteLog,
            }
          : undefined,
      }),
    [onOpenPasteLog, t],
  );

  /**
   * Eingefügten Text bereinigen. Ein abgefangenes Einfügen endet nie ohne
   * eingefügten Text UND ohne gesicherte Rohfassung, deshalb in dieser Reihenfolge:
   * 1. Sofort (noch im Ereignis) kommt der ROHTEXT nach `[start, end)`. Er steht
   *    damit im Ursprungsdokument und geht mit dessen Autosave nie verloren,
   *    auch nicht bei Seitenwechsel, Tippen oder Fehlern.
   * 2. Danach wird die Rohfassung gesichert (Seitenzustand, `onPasteRecord`).
   * 3. Nur bei `saved`, gleichem Dokument und gleicher textarea und wenn an
   *    `[start, start + Rohtext.length)` noch GENAU der Rohtext steht, ersetzt
   *    `execInsert` ihn durch die bereinigte Fassung (Hinweis mit „Rückgängig“;
   *    Strg+Z macht zuerst die Bereinigung rückgängig). Der Rückgängig-Hinweis
   *    gilt nur für diese Einfügung und nur, solange der Editor GENAU den Text
   *    von direkt nach dem Bereinigen enthält.
   * 4. Sonst bleibt der Rohtext stehen, mit Hinweis: zu groß, Grenze der
   *    Rohfassungen erreicht (`full`, mit Weg zum Aufräumen, nichts wird
   *    verdrängt), Sichern gescheitert, oder gesichert, aber nicht bereinigt,
   *    mit dem jeweiligen Grund: Text inzwischen geändert, Eingabekomposition
   *    (IME) läuft, Fokus verloren.
   */
  const insertCleaned = useCallback(
    async (
      ta: HTMLTextAreaElement,
      start: number,
      end: number,
      raw: string,
      result: PasteCleanResult,
    ) => {
      const doc = docKeyRef.current;
      const original = raw.replace(/\r\n?/g, "\n");
      const cleaned = result.text;
      const rawEnd = start + original.length;
      execInsert(ta, start, end, original);
      // Scheitert irgendein Schritt der Sicherung (Prüfsumme, Schreiben), gilt die
      // Rohfassung als nicht gesichert: der Rohtext steht schon im Dokument, mit
      // Hinweis (nie stilles Nichts).
      let tooLarge = false;
      let recorded: PasteRecordResult = "failed";
      try {
        let entry = await makePasteEntry(original, cleaned, result.items);
        tooLarge = !fitsEntry(entry);
        if (tooLarge) entry = await makeOversizedEntry(original);
        // Ohne Prüfsumme (kein WebCrypto) ließe sich die Rohfassung später nicht
        // prüfen, also nicht gesichert.
        recorded =
          entry.sha256 === ""
            ? "failed"
            : onPasteRecord
              ? await onPasteRecord(entry)
              : "saved";
      } catch {
        recorded = "failed";
      }
      if (tooLarge) {
        toast(t("tts.editorMenu.pasteTooLarge"));
        return;
      }
      if (recorded === "full") {
        noteFull();
        return;
      }
      if (recorded !== "saved") {
        toast.error(t("tts.editorMenu.pasteNotSaved"));
        return;
      }
      // Nur bereinigen, wenn der Nutzer inzwischen nichts am Einfügen vorbei
      // getan hat: andere Seite oder Textarea, geänderter Text, laufende
      // IME-Komposition oder verlorener Fokus (execInsert würde ihn holen)
      // lassen den Rohtext stehen.
      const sameText =
        taRef.current === ta &&
        docKeyRef.current === doc &&
        valueRef.current.slice(start, rawEnd) === original;
      if (!sameText) {
        toast(t("tts.editorMenu.pasteNotCleaned"));
        return;
      }
      if (composingRef.current) {
        toast(t("tts.editorMenu.pasteNotCleanedComposing"));
        return;
      }
      if (document.activeElement !== ta && !eingabenGesperrt()) {
        toast(t("tts.editorMenu.pasteNotCleanedFocus"));
        return;
      }
      // Auswahl des Nutzers beibehalten: davor bleibt sie, dahinter rückt sie um
      // den Längenunterschied nach, im ersetzten Bereich endet sie hinter dem Ergebnis.
      const { selectionStart, selectionEnd, selectionDirection } = ta;
      const shift = cleaned.length - original.length;
      const mapPos = (pos: number) =>
        pos <= start
          ? pos
          : pos >= rawEnd
            ? pos + shift
            : start + Math.min(pos - start, cleaned.length);
      execInsert(ta, start, rawEnd, cleaned);
      const restoreSelection = () =>
        ta.setSelectionRange(
          mapPos(selectionStart),
          mapPos(selectionEnd),
          selectionDirection ?? undefined,
        );
      restoreSelection();
      const cleanedValue = valueRef.current;
      // Das Neuzeichnen kann die Auswahl zurücksetzen; im nächsten Bild wird sie
      // deshalb noch einmal gesetzt, aber nur, wenn der Nutzer sie seit dem
      // Einfügen nicht selbst bewegt hat (Taste, Zeiger, Eingabe) und der Fokus
      // noch im Editor liegt.
      let userMoved = false;
      const noteUserMove = () => {
        userMoved = true;
      };
      const moveEvents = ["keydown", "pointerdown", "beforeinput"] as const;
      for (const type of moveEvents)
        ta.addEventListener(type, noteUserMove, { capture: true, once: true });
      window.requestAnimationFrame(() => {
        for (const type of moveEvents)
          ta.removeEventListener(type, noteUserMove, { capture: true });
        if (
          !userMoved &&
          taRef.current === ta &&
          document.activeElement === ta &&
          valueRef.current === cleanedValue &&
          !composingRef.current
        )
          restoreSelection();
      });
      // Stand direkt nach dem Einfügen (valueRef folgt dem input-Ereignis sofort).
      const after = valueRef.current;
      const to = start + cleaned.length;
      toast(t("tts.editorMenu.pasteCleaned", { count: result.changes }), {
        // Ein Hinweis je Editor: eine neue Einfügung ersetzt den alten.
        id: "paste-cleanup",
        duration: 10000,
        action: {
          label: t("tts.editorMenu.pasteUndo"),
          onClick: () => {
            const current = taRef.current;
            if (
              !current ||
              docKeyRef.current !== doc ||
              valueRef.current !== after
            ) {
              toast(t("tts.editorMenu.pasteUndoStale"));
              return;
            }
            execInsert(current, start, to, original);
          },
        },
      });
    },
    [execInsert, noteFull, onPasteRecord, t],
  );

  /** Zu großen Text nicht bereinigen: unverändert einfügen, Prüfsumme vermerken
   *  (ist das Protokoll voll, bleibt der Vermerk weg; es wird nichts verdrängt). */
  const noteOversized = useCallback(
    async (raw: string) => {
      toast(t("tts.editorMenu.pasteTooLarge"));
      try {
        await onPasteRecord?.(await makeOversizedEntry(raw));
      } catch {
        /* Prüfsumme oder Schreiben gescheitert: der Text ist schon unverändert eingefügt */
      }
    },
    [onPasteRecord, t],
  );

  /**
   * Einfügen übernehmen: `true`, wenn der Editor es selbst erledigt (fügt den
   * Rohtext sofort ein und bereinigt ihn nach dem Sichern der Rohfassung),
   * `false`, wenn der Aufrufer den
   * Text unverändert einfügen soll (nichts zu bereinigen, Schalter aus, zu groß).
   * Bereinigt wird genau einmal je Einfügung.
   */
  const takePaste = (
    ta: HTMLTextAreaElement,
    start: number,
    end: number,
    raw: string,
  ): boolean => {
    if (!cleanPaste || !raw) return false;
    // Grenzen zählen UTF-8-Bytes (Näheres bei rawExceedsEntryLimit).
    if (rawExceedsEntryLimit(raw)) {
      void alsMutation(() => noteOversized(raw));
      return false;
    }
    const result = cleanPasted(raw);
    if (result.changes === 0) return false;
    // Sichern, Bereinigen und Einsetzen zählen als laufende Mutation (lva#1256).
    void alsMutation(() => insertCleaned(ta, start, end, raw, result));
    return true;
  };

  const handlePaste = (event: React.ClipboardEvent<HTMLTextAreaElement>) => {
    if (readOnlyRef.current) {
      event.preventDefault();
      return;
    }
    const ta = event.currentTarget;
    const raw = event.clipboardData.getData("text/plain");
    if (takePaste(ta, ta.selectionStart, ta.selectionEnd, raw))
      event.preventDefault();
  };

  // ---- Punkt → Offset (Palette-Drag) -------------------------------------

  const offsetFromPoint = useCallback((x: number, y: number): number | null => {
    const mir = mirrorRef.current;
    if (!mir) return null;
    const rect = mir.getBoundingClientRect();
    if (x < rect.left || x > rect.right || y < rect.top || y > rect.bottom) {
      return null;
    }
    // caretRangeFromPoint überspringt pointer-events:none-Elemente — den
    // Mirror für die Messung kurz anfassbar machen.
    const prev = mir.style.pointerEvents;
    mir.style.pointerEvents = "auto";
    let node: Node | null = null;
    let nodeOffset = 0;
    try {
      type CaretPoint = { offsetNode: Node; offset: number };
      const doc = document as Document & {
        caretRangeFromPoint?: (x: number, y: number) => Range | null;
        caretPositionFromPoint?: (x: number, y: number) => CaretPoint | null;
      };
      if (typeof doc.caretRangeFromPoint === "function") {
        const range = doc.caretRangeFromPoint(x, y);
        if (range) {
          node = range.startContainer;
          nodeOffset = range.startOffset;
        }
      } else if (typeof doc.caretPositionFromPoint === "function") {
        const posAt = doc.caretPositionFromPoint(x, y);
        if (posAt) {
          node = posAt.offsetNode;
          nodeOffset = posAt.offset;
        }
      }
    } finally {
      mir.style.pointerEvents = prev;
    }
    const length = valueRef.current.length;
    if (!node || !mir.contains(node)) return length;
    const el =
      node.nodeType === Node.TEXT_NODE ? node.parentElement : (node as Element);
    const span = el?.closest?.("[data-off]") ?? null;
    if (!span || !mir.contains(span)) return length;
    const base = Number(span.getAttribute("data-off"));
    if (Number.isNaN(base)) return length;
    // Vorschlags-Anker: nur der Basis-Offset zählt (Inhalt ist schwebend).
    if (span.getAttribute("data-anchor") === "1") return base;
    if (node.nodeType !== Node.TEXT_NODE) return base;
    // Mitten in einem Chip landet nichts: an die nähere Kante schnappen,
    // damit ein Drop nie ein Tag zerreißt.
    if (span.getAttribute("data-chip") === "1") {
      const rawLength = span.textContent?.length ?? 0;
      return nodeOffset < rawLength / 2 ? base : base + rawLength;
    }
    return Math.min(base + nodeOffset, length);
  }, []);

  const insertAtPoint = useCallback(
    (x: number, y: number, text: string): boolean => {
      const ta = taRef.current;
      if (!ta) return false;
      const offset = offsetFromPoint(x, y);
      if (offset === null) return false;
      execInsert(ta, offset, offset, text);
      return true;
    },
    [execInsert, offsetFromPoint],
  );

  /** Stelle sichtbar machen: textarea so scrollen, dass die Zeile in der
   *  Mitte steht, dann fokussieren und den Bereich markieren. Die Zeile
   *  findet sich ueber den Mirror-Span, der genau an `start` beginnt --
   *  Befund-Stuecke bekommen immer einen eigenen Span. */
  const revealRange = useCallback((start: number, end: number) => {
    const ta = taRef.current;
    if (!ta) return;
    // Zuerst markieren, dann scrollen -- und das Scrollen erst nach dem
    // naechsten Layout: wenn gerade das Befund-Panel aufgeht oder der
    // Mirror neu rendert, stimmt offsetTop sonst noch nicht, und der
    // erste Klick markierte nur, der zweite sprang (beobachtet 21.09.2026).
    ta.focus();
    ta.setSelectionRange(start, end);
    const scrollToStart = () => {
      const mir = mirrorRef.current;
      if (!mir) return;
      // Nicht nur der Span, der exakt bei `start` beginnt: der naechste
      // davor genuegt -- Befund-Grenzen und Chip-Grenzen fallen nicht
      // immer zusammen.
      let best: HTMLElement | null = null;
      let bestOff = -1;
      for (const el of mir.querySelectorAll<HTMLElement>(
        "[data-off]:not([data-anchor])",
      )) {
        const off = Number(el.dataset.off);
        if (off <= start && off > bestOff) {
          best = el;
          bestOff = off;
        }
      }
      if (best) {
        ta.scrollTop = Math.max(0, best.offsetTop - ta.clientHeight / 2);
      }
      ta.scrollIntoView({ block: "nearest" });
    };
    window.requestAnimationFrame(() =>
      window.requestAnimationFrame(scrollToStart),
    );
  }, []);

  const getSelection = useCallback(() => {
    const ta = taRef.current;
    return ta
      ? { start: ta.selectionStart, end: ta.selectionEnd }
      : { start: 0, end: 0 };
  }, []);

  useImperativeHandle(
    insertApiRef,
    () => ({
      insertAtCursor,
      insertAtPoint,
      replaceRange,
      revealRange,
      getSelection,
    }),
    [insertAtCursor, insertAtPoint, replaceRange, revealRange, getSelection],
  );

  // ---- Autocomplete-Erkennung (onChange + selectionchange) ---------------

  const detectAutocomplete = useCallback(() => {
    const ta = taRef.current;
    if (
      !ta ||
      composingRef.current ||
      document.activeElement !== ta ||
      ta.selectionStart !== ta.selectionEnd
    ) {
      setAc(null);
      return;
    }
    const caret = ta.selectionStart;
    const text = valueRef.current;
    let bracket = -1;
    for (let i = caret - 1; i >= 0; i--) {
      const c = text[i];
      if (c === "[") {
        bracket = i;
        break;
      }
      if (c === "]" || c === "\n") break;
    }
    if (bracket === -1) {
      dismissedRef.current = null;
      setAc(null);
      return;
    }
    // "Ungeschlossen" heißt: vorwärts bis Zeilenende kommt kein `]`, bevor
    // eine neue Klammer beginnt. Steht der Caret in einem fertigen Tag,
    // ist das Popover zuständig, nicht das Autocomplete.
    for (let i = caret; i < text.length; i++) {
      const c = text[i];
      if (c === "]") {
        setAc(null);
        return;
      }
      if (c === "[" || c === "\n") break;
    }
    if (dismissedRef.current === bracket) {
      setAc(null);
      return;
    }
    setAc((prev) =>
      prev && prev.bracket === bracket && prev.caret === caret
        ? prev
        : { bracket, caret },
    );
  }, []);

  useEffect(() => {
    const handler = () => detectAutocomplete();
    document.addEventListener("selectionchange", handler);
    return () => document.removeEventListener("selectionchange", handler);
  }, [detectAutocomplete]);

  // Scrollt die SEITE (oder irgendein Container darüber), wandert der
  // Caret-Anker im Viewport mit — das offene Autocomplete misst neu
  // (capture, weil scroll-Ereignisse nicht bubbeln). Die eigene textarea
  // ist über handleScroll ohnehin abgedeckt; ein doppeltes tick++ ist
  // harmlos, der Rect-Vergleich verhindert Zustands-Flattern.
  useEffect(() => {
    if (!ac) return;
    const onAnyScroll = () => setTick((n) => n + 1);
    document.addEventListener("scroll", onAnyScroll, true);
    return () => document.removeEventListener("scroll", onAnyScroll, true);
  }, [ac]);

  // ---- Mirror-Segmente ----------------------------------------------------

  const segments = useMemo<Segment[]>(() => {
    const clamp = (n: number) => Math.max(0, Math.min(n, value.length));
    // Eine Strecke beginnt HINTER ihrem Chip und endet vor dem nächsten
    // Strecken-Chip. Chips überlappen nicht und Textstücke liegen immer
    // ZWISCHEN Chips — ein Textstück kann deshalb nie zwei Farben tragen,
    // und ein Aufteilen erübrigt sich.
    const rangeChips = rendered
      .filter((r) => r.spec.rangeColor)
      .map((r) => ({ end: r.match.end, color: r.spec.rangeColor as string }));
    const colorAt = (offset: number): string | undefined => {
      let color: string | undefined;
      for (const chip of rangeChips) {
        if (chip.end > offset) break;
        color = chip.color;
      }
      return color;
    };
    const anchors: Array<{ offset: number; seg: Segment }> = [];
    for (const s of suggestions ?? []) {
      let offset = clamp(s.offset);
      // Fällt ein Vorschlag mitten in einen Chip, rückt er an dessen Anfang.
      const covering = rendered.find(
        (r) => r.match.start < offset && offset < r.match.end,
      );
      if (covering) offset = covering.match.start;
      anchors.push({
        offset,
        seg: { kind: "suggestion", suggestion: s, offset },
      });
    }
    if (ac) {
      const offset = clamp(ac.caret);
      anchors.push({ offset, seg: { kind: "caret", offset } });
    }
    anchors.sort((a, b) => a.offset - b.offset);

    const out: Segment[] = [];
    let ai = 0;
    const emitText = (from: number, to: number) => {
      let cur = from;
      while (ai < anchors.length && anchors[ai].offset <= to) {
        const { offset, seg } = anchors[ai];
        if (offset >= from) {
          if (offset > cur) {
            out.push({
              kind: "text",
              start: cur,
              text: value.slice(cur, offset),
              color: colorAt(cur),
            });
            cur = offset;
          }
          out.push(seg);
        }
        ai++;
      }
      if (to > cur) {
        out.push({
          kind: "text",
          start: cur,
          text: value.slice(cur, to),
          color: colorAt(cur),
        });
      }
    };
    let pos = 0;
    for (const r of rendered) {
      emitText(pos, r.match.start);
      out.push({ kind: "chip", rendered: r });
      pos = r.match.end;
    }
    emitText(pos, value.length);
    if (!findings || findings.length === 0) return out;
    // Befunde zerschneiden Textstuecke an ihren Grenzen, damit die
    // Unterstreichung genau die Stelle trifft. Chips werden nicht
    // zerschnitten -- ein Befund auf einem Chip wird beim Rendern erkannt.
    // Befunde sind nach Position sortiert und die Segmente auch: ein
    // Zeiger laeuft mit (O(segmente + befunde)), statt je Segment die
    // ganze Befundliste zu durchsuchen -- bei 100 KB Text mit Dutzenden
    // Befunden war das sonst bei jedem Tastendruck spuerbar.
    const cuts: Segment[] = [];
    let fi = 0;
    for (const seg of out) {
      if (seg.kind !== "text") {
        cuts.push(seg);
        continue;
      }
      let cur = seg.start;
      const segEnd = seg.start + seg.text.length;
      while (fi < findings.length && clamp(findings[fi].end) <= seg.start) fi++;
      for (let i = fi; i < findings.length; i++) {
        const f = findings[i];
        if (clamp(f.start) >= segEnd) break;
        const fs = Math.max(clamp(f.start), cur);
        const fe = Math.min(clamp(f.end), segEnd);
        if (fe <= fs) continue;
        if (fs > cur) {
          cuts.push({ ...seg, start: cur, text: value.slice(cur, fs) });
        }
        cuts.push({ ...seg, start: fs, text: value.slice(fs, fe), finding: i });
        cur = fe;
      }
      if (cur < segEnd) {
        cuts.push({ ...seg, start: cur, text: value.slice(cur, segEnd) });
      }
    }
    return cuts;
  }, [value, rendered, suggestions, ac, findings]);

  /** Befund-Index, der einen Chip vollstaendig abdeckt (sonst -1). */
  const findingOnChip = (m: ChipMatch): number => {
    if (!findings) return -1;
    return findings.findIndex((f) => f.start <= m.start && m.end <= f.end);
  };

  // ---- Randmarken je Befund (Position der ersten Zeile des Spans) --------

  const [marks, setMarks] = useState<number[]>([]);
  useLayoutEffect(() => {
    const mir = mirrorRef.current;
    if (!mir || !findings || findings.length === 0) {
      setMarks((prev) => (prev.length === 0 ? prev : []));
      return;
    }
    const tops: number[] = [];
    const seen = new Set<string>();
    for (const el of Array.from(
      mir.querySelectorAll<HTMLElement>("[data-finding]"),
    )) {
      const idx = el.getAttribute("data-finding") ?? "";
      if (seen.has(idx)) continue;
      seen.add(idx);
      tops.push(el.offsetTop);
    }
    setMarks((prev) =>
      prev.length === tops.length && prev.every((v, i) => v === tops[i])
        ? prev
        : tops,
    );
  }, [segments, findings, tick]);

  // ---- Geometrie- und Scroll-Sync ----------------------------------------

  /**
   * Der Mirror wird auf die CLIENT-Fläche der textarea gelegt (innerhalb des
   * Rands, ohne Scrollleiste): `clientWidth` schrumpft mit erscheinender
   * Scrollleiste, damit bricht der Mirror exakt wie die textarea um. In RTL
   * legt Chromium die Scrollleiste links an — dann verschiebt sich die
   * Client-Fläche entsprechend.
   */
  const syncGeometry = useCallback(() => {
    const ta = taRef.current;
    const mir = mirrorRef.current;
    if (!ta || !mir) return;
    const cs = getComputedStyle(ta);
    const borderLeft = parseFloat(cs.borderLeftWidth) || 0;
    const borderRight = parseFloat(cs.borderRightWidth) || 0;
    const borderTop = parseFloat(cs.borderTopWidth) || 0;
    const scrollbar =
      ta.offsetWidth - ta.clientWidth - borderLeft - borderRight;
    const left =
      cs.direction === "rtl"
        ? ta.offsetLeft + borderLeft + Math.max(0, scrollbar)
        : ta.offsetLeft + borderLeft;
    mir.style.top = `${ta.offsetTop + borderTop}px`;
    mir.style.left = `${left}px`;
    mir.style.width = `${ta.clientWidth}px`;
    mir.style.height = `${ta.clientHeight}px`;
    mir.scrollTop = ta.scrollTop;
    mir.scrollLeft = ta.scrollLeft;
  }, []);

  // Nach jedem Render: billig, und deckt Wert-, Layout- und Themewechsel ab.
  useLayoutEffect(() => {
    syncGeometry();
  });

  useEffect(() => {
    const ta = taRef.current;
    if (!ta) return;
    const ro = new ResizeObserver(() => {
      syncGeometry();
      setPopover(null);
      setTick((n) => n + 1);
    });
    ro.observe(ta);
    return () => ro.disconnect();
  }, [syncGeometry]);

  const handleScroll = () => {
    const ta = taRef.current;
    const mir = mirrorRef.current;
    if (ta && mir) {
      mir.scrollTop = ta.scrollTop;
      mir.scrollLeft = ta.scrollLeft;
    }
    // Chip-/Vorschlags-Popover hätte einen veralteten Anker — schließen;
    // das Autocomplete folgt dem Caret über die Neuvermessung.
    setPopover(null);
    if (ac) setTick((n) => n + 1);
  };

  // ---- Autocomplete-Anker (Caret-Span im Mirror) -------------------------

  useLayoutEffect(() => {
    if (!ac) {
      setAcRect(null);
      return;
    }
    const el = mirrorRef.current?.querySelector("[data-caret]");
    if (!el) {
      setAcRect(null);
      return;
    }
    const r = (el as HTMLElement).getBoundingClientRect();
    setAcRect((prev) =>
      prev &&
      Math.abs(prev.left - r.left) < 0.5 &&
      Math.abs(prev.top - r.top) < 0.5 &&
      Math.abs(prev.bottom - r.bottom) < 0.5
        ? prev
        : toAnchor(r),
    );
    // tick erzwingt Neuvermessung nach Scroll/Resize.
  }, [ac, value, tick]);

  // ---- Ereignisse ---------------------------------------------------------

  const handleChange = (event: React.ChangeEvent<HTMLTextAreaElement>) => {
    valueRef.current = event.target.value;
    onChange(event.target.value);
    detectAutocomplete();
  };

  const handleKeyDown = (event: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.nativeEvent.isComposing) return;
    if (ac && acRect && acHandleRef.current?.handleKey(event.key)) {
      event.preventDefault();
      return;
    }
    const mod = event.ctrlKey || event.metaKey;
    if (mod && !event.altKey && (onUndo || onRedo)) {
      const k = event.key.toLowerCase();
      if (k === "z" && event.shiftKey && onRedo) {
        event.preventDefault();
        onRedo();
      } else if (k === "z" && onUndo) {
        event.preventDefault();
        onUndo();
      } else if (k === "y" && onRedo) {
        event.preventDefault();
        onRedo();
      }
    }
  };

  const handleCompositionStart = () => {
    composingRef.current = true;
    setComposing(true);
    setAc(null);
  };

  const handleCompositionEnd = () => {
    composingRef.current = false;
    setComposing(false);
    detectAutocomplete();
  };

  const handleContextMenu = (event: React.MouseEvent<HTMLTextAreaElement>) => {
    event.preventDefault();
    const ta = taRef.current;
    if (!ta) return;
    let x = event.clientX;
    let y = event.clientY;
    if (x === 0 && y === 0) {
      // Menü-Taste der Tastatur: neben dem Feldanfang öffnen.
      const r = ta.getBoundingClientRect();
      x = r.left + 16;
      y = r.top + 16;
    }
    setMenu({
      x,
      y,
      selStart: ta.selectionStart,
      selEnd: ta.selectionEnd,
      doc: docKeyRef.current,
    });
  };

  // preventScroll: Ein Schließen durch Seiten-Scroll darf den Viewport
  // nicht zurück zur textarea reißen.
  const closePopover = useCallback(() => {
    setPopover(null);
    taRef.current?.focus({ preventScroll: true });
  }, []);

  const closeMenu = useCallback(() => {
    setMenu(null);
    taRef.current?.focus({ preventScroll: true });
  }, []);

  // Textänderungen machen gespeicherte Match-Offsets ungültig — Popover zu.
  useEffect(() => {
    setPopover(null);
  }, [value]);

  const openChipPopover = (r: RenderedMatch, el: HTMLElement) => {
    if (!r.hasPopover) return;
    setPopover({
      kind: "chip",
      rendered: r,
      anchor: toAnchor(el.getBoundingClientRect()),
    });
  };

  const openSuggestionPopover = (
    suggestion: ChipEditorSuggestion,
    el: HTMLElement,
  ) => {
    setPopover({
      kind: "suggestion",
      suggestion,
      anchor: toAnchor(el.getBoundingClientRect()),
    });
  };

  // ---- Kontextmenü-Grundfunktionen (Offset-Splice + navigator.clipboard) --

  /** Darf ein Menü oder Dialog, der auf `doc` begann, noch ändern (lva#1256)?
   *  Vor JEDER Änderung, auch vor `valueRef`. */
  const nochSchreibbar = (doc: string | null | undefined) => {
    if (docKeyRef.current !== doc) {
      toast(t("tts.editorMenu.pasteAbortedPage"));
      return false;
    }
    return !readOnlyRef.current;
  };

  const menuCut = () => {
    if (!menu) return;
    if (!nochSchreibbar(menu.doc)) {
      closeMenu();
      return;
    }
    const { selStart, selEnd } = menu;
    const selected = valueRef.current.slice(selStart, selEnd);
    closeMenu();
    if (!selected) return;
    void navigator.clipboard?.writeText(selected).catch(() => undefined);
    const ta = taRef.current;
    if (ta) execInsert(ta, selStart, selEnd, "");
  };

  const menuCopy = () => {
    if (!menu) return;
    const selected = valueRef.current.slice(menu.selStart, menu.selEnd);
    closeMenu();
    if (!selected) return;
    void navigator.clipboard?.writeText(selected).catch(() => undefined);
  };

  const menuPaste = () => {
    if (!menu) return;
    const { selStart, selEnd, doc } = menu;
    closeMenu();
    // Ziel VOR dem Warten festhalten: die Zwischenablage kann langsam sein, der
    // Nutzer in der Zeit die Seite wechseln. Die Offsets gelten nur für den
    // Text von jetzt.
    const target = taRef.current;
    const base = valueRef.current;
    const lesen = navigator.clipboard?.readText();
    if (!lesen) return;
    // Eine späte Zwischenablage darf beim Beenden nicht verloren gehen
    // (lva#1256): bis zum Einsetzen läuft eine Mutation. Antwortet sie beim
    // Sichern nicht, wird sie verworfen: die Zwischenablage behält den Text,
    // und eine spätere Antwort setzt nichts mehr ein.
    let verworfen = false;
    const ende = beginneMutation(undefined, () => {
      verworfen = true;
    });
    void lesen
      .then((clipText) => {
        if (!clipText) return;
        if (verworfen) {
          toast(t("tts.editorMenu.pasteDiscarded"));
          return;
        }
        if (taRef.current !== target || docKeyRef.current !== doc || !target) {
          toast(t("tts.editorMenu.pasteAbortedPage"));
          return;
        }
        if (valueRef.current !== base) {
          toast(t("tts.editorMenu.pasteAbortedChanged"));
          return;
        }
        if (takePaste(target, selStart, selEnd, clipText)) return;
        execInsert(target, selStart, selEnd, clipText);
      })
      .catch(() => undefined)
      .finally(ende);
  };

  const menuInsertTag = (tagText: string) => {
    if (!menu) return;
    const { selStart, selEnd } = menu;
    closeMenu();
    if (!nochSchreibbar(menu.doc)) return;
    const ta = taRef.current;
    if (ta) execInsert(ta, selStart, selEnd, tagText);
  };

  /** An die Provider gereicht: ihr eigener Abschnitt im Kontextmenü fügt
   *  über denselben Weg ein wie „Tag einfügen". */
  const menuApi: ChipMenuApi = {
    insertAtSelection: menuInsertTag,
    close: closeMenu,
    text: valueRef.current,
    caret: menu?.selStart,
    replaceRange: (start, end, insert) => {
      closeMenu();
      if (!menu || !nochSchreibbar(menu.doc)) return;
      replaceRange(start, end, insert);
    },
    replaceText: (next) => {
      closeMenu();
      if (!menu || !nochSchreibbar(menu.doc)) return;
      valueRef.current = next;
      onChangeRef.current(next);
    },
    replaceEverywhere: onReplaceSpeakerEverywhere
      ? (name) => {
          closeMenu();
          onReplaceSpeakerEverywhere(name);
        }
      : undefined,
  };

  // ---- Ueberall ersetzen (Kontextmenue) ----------------------------------

  /** Was das Menue zum Ersetzen anbietet: die Selektion, sonst der Marker
   *  `<…>`, das Tag `[…]` oder das Wort unter dem Caret. */
  const replaceTarget = useMemo((): string => {
    if (!menu) return "";
    const text = valueRef.current;
    if (menu.selEnd > menu.selStart) {
      return text.slice(menu.selStart, menu.selEnd).trim();
    }
    const pos = menu.selStart;
    const lineStart = text.lastIndexOf("\n", pos - 1) + 1;
    let lineEnd = text.indexOf("\n", pos);
    if (lineEnd === -1) lineEnd = text.length;
    const line = text.slice(lineStart, lineEnd);
    const rel = pos - lineStart;
    for (const re of [
      /<[^<>\n]{1,60}>/g,
      /\[[^\]\n]{1,60}\]/g,
      /[\p{L}\p{N}_'-]+/gu,
    ]) {
      for (const m of line.matchAll(re)) {
        const a = m.index ?? 0;
        const b = a + m[0].length;
        if (a <= rel && rel <= b) return m[0];
      }
    }
    return "";
  }, [menu]);
  const [replaceOpen, setReplaceOpen] = useState(false);
  const [replaceSearch, setReplaceSearch] = useState("");
  const replaceDoc = useRef<string | null | undefined>(undefined);
  const openReplaceAll = () => {
    replaceDoc.current = menu?.doc;
    setReplaceSearch(replaceTarget);
    setReplaceOpen(true);
    setMenu(null);
  };
  const applyReplaceAll = (nextText: string) => {
    if (!nochSchreibbar(replaceDoc.current)) return;
    // Ein Schritt in der Historie: der ganze Text wird ersetzt.
    valueRef.current = nextText;
    onChangeRef.current(nextText);
  };

  // ---- Render -------------------------------------------------------------

  const provider =
    popover?.kind === "chip"
      ? providers.find((p) => p.id === popover.rendered.providerId)
      : undefined;

  return (
    <div className={`relative ${className}`} lang={lang}>
      <textarea
        ref={taRef}
        value={value}
        onChange={handleChange}
        onScroll={handleScroll}
        onKeyDown={handleKeyDown}
        onCompositionStart={handleCompositionStart}
        onCompositionEnd={handleCompositionEnd}
        onContextMenu={handleContextMenu}
        onPaste={handlePaste}
        onBlur={() => setAc(null)}
        placeholder={placeholder}
        readOnly={readOnly}
        rows={rows}
        lang={lang}
        spellCheck={spellCheck}
        className={`${METRIC_CLASSES} ${TEXTAREA_CLASSES} ${
          // Text unsichtbar, Caret und Selektion sichtbar. Während einer
          // IME-Komposition (und im Leerzustand, damit der Placeholder
          // erscheint) bleibt der native Text sichtbar.
          composing || value.length === 0
            ? ""
            : "[-webkit-text-fill-color:transparent]"
        }`}
      />
      <div
        ref={mirrorRef}
        aria-hidden="true"
        className={`${METRIC_CLASSES} pointer-events-none absolute overflow-hidden ${
          composing ? "invisible" : ""
        }`}
      >
        {segments.map((seg, index) => {
          switch (seg.kind) {
            case "text": {
              const finding =
                seg.finding !== undefined ? findings?.[seg.finding] : undefined;
              return (
                <span
                  key={index}
                  data-off={seg.start}
                  data-finding={seg.finding}
                  title={finding?.message}
                  className={finding ? FINDING_CLASSES : undefined}
                  style={seg.color ? rangeStyle(seg.color) : undefined}
                >
                  {seg.text}
                </span>
              );
            }
            case "chip": {
              const { match, spec, hasPopover } = seg.rendered;
              const findingIdx = findingOnChip(match);
              const finding =
                findingIdx >= 0 ? findings?.[findingIdx] : undefined;
              return (
                <span
                  key={index}
                  data-off={match.start}
                  data-chip="1"
                  data-finding={finding ? findingIdx : undefined}
                  title={finding ? finding.message : spec.label}
                  onClick={(event) =>
                    openChipPopover(seg.rendered, event.currentTarget)
                  }
                  className={`pointer-events-auto rounded-sm ${
                    hasPopover ? "cursor-pointer" : ""
                  } ${chipStateClasses(spec.state)} ${
                    finding ? FINDING_CLASSES : ""
                  }`}
                  style={chipColorStyle(spec)}
                >
                  {match.raw}
                </span>
              );
            }
            case "suggestion":
              // Nullbreiter Anker: der gestrichelte Vorschlags-Chip schwebt
              // über der Zeile und nimmt keinen Platz im Textfluss ein —
              // sonst wären Mirror und textarea nicht mehr deckungsgleich.
              return (
                <span
                  key={`s:${seg.suggestion.id}`}
                  data-off={seg.offset}
                  data-anchor="1"
                  className="relative inline-block h-0 w-0 align-baseline"
                >
                  <button
                    type="button"
                    tabIndex={-1}
                    title={t("tts.editor.suggestionAria")}
                    onClick={(event) =>
                      openSuggestionPopover(seg.suggestion, event.currentTarget)
                    }
                    className="pointer-events-auto absolute bottom-full left-0 z-10 -translate-y-0.5 cursor-pointer whitespace-nowrap rounded border border-dashed border-logo-primary/60 bg-background px-1 text-[10px] leading-4 text-text/80"
                  >
                    [{seg.suggestion.tag}]
                  </button>
                </span>
              );
            case "caret":
              return (
                <span
                  key="caret"
                  data-caret="1"
                  data-off={seg.offset}
                  className="inline-block w-0"
                />
              );
          }
        })}
        {/* Sentinel: gibt einer leeren Schlusszeile (Text endet mit \n)
            dieselbe Höhe wie in der textarea — sonst liefe der Scroll-Sync
            am Textende auseinander. */}
        {"​"}
        {/* Randmarken: ein roter Strich am linken Rand jeder Zeile mit
            Befund -- absolut im Mirror, damit er mitscrollt. */}
        {marks.map((top, index) => (
          <span
            key={`m:${index}`}
            data-finding-mark={index}
            aria-hidden="true"
            className="absolute left-0 w-[3px] rounded-r bg-red-500"
            style={{ top, height: "1.25em" }}
          />
        ))}
      </div>

      {ac && acRect && !composing && (
        <TagAutocomplete
          ref={acHandleRef}
          anchor={acRect}
          query={value.slice(ac.bracket + 1, ac.caret)}
          onPick={(def: TagDef) => {
            const current = ac;
            dismissedRef.current = null;
            setAc(null);
            const ta = taRef.current;
            if (ta) {
              execInsert(
                ta,
                current.bracket + 1,
                current.caret,
                `${tagInsertFor(def, tagLang)}]`,
              );
            }
          }}
          onDismiss={() => {
            dismissedRef.current = ac.bracket;
            setAc(null);
          }}
        />
      )}

      {popover?.kind === "chip" && provider?.popover && (
        <AnchoredPopover
          anchor={popover.anchor}
          onClose={closePopover}
          ariaLabel={popover.rendered.spec.label}
        >
          {provider.popover(popover.rendered.match, {
            close: closePopover,
            replaceRange,
          })}
        </AnchoredPopover>
      )}

      {popover?.kind === "suggestion" && (
        <AnchoredPopover
          anchor={popover.anchor}
          onClose={closePopover}
          ariaLabel={t("tts.editor.suggestionAria")}
        >
          <div className="flex items-center gap-1 p-1">
            <span className="px-2 text-sm font-medium text-text">
              [{popover.suggestion.tag}]
            </span>
            <button
              type="button"
              onClick={() => {
                const id = popover.suggestion.id;
                closePopover();
                onResolveSuggestion?.(id, true);
              }}
              title={t("tts.editor.suggestionAccept")}
              aria-label={t("tts.editor.suggestionAccept")}
              className="flex min-h-[44px] min-w-[44px] cursor-pointer items-center justify-center rounded-md text-text/70 transition-colors hover:bg-logo-primary/15 hover:text-text focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary"
            >
              <Check width={16} height={16} aria-hidden="true" />
            </button>
            <button
              type="button"
              onClick={() => {
                const id = popover.suggestion.id;
                closePopover();
                onResolveSuggestion?.(id, false);
              }}
              title={t("tts.editor.suggestionReject")}
              aria-label={t("tts.editor.suggestionReject")}
              className="flex min-h-[44px] min-w-[44px] cursor-pointer items-center justify-center rounded-md text-text/70 transition-colors hover:bg-mid-gray/20 hover:text-text focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary"
            >
              <X width={16} height={16} aria-hidden="true" />
            </button>
          </div>
        </AnchoredPopover>
      )}

      {menu && (
        <TagContextMenu
          x={menu.x}
          y={menu.y}
          hasSelection={menu.selEnd > menu.selStart}
          onClose={closeMenu}
          onCut={menuCut}
          onCopy={menuCopy}
          onPaste={menuPaste}
          onInsertTag={menuInsertTag}
          pausesOnly={pausesOnly}
          engineLabel={engineLabel}
          extraSections={[
            onSpeakFrom && (
              <React.Fragment key="speak-from">
                <div
                  className="my-1 border-t border-mid-gray/15"
                  aria-hidden="true"
                />
                {[false, true].map((onlyOne) => (
                  <button
                    key={onlyOne ? "one" : "from"}
                    type="button"
                    role="menuitem"
                    data-testid={onlyOne ? "menu-speak-one" : "menu-speak-from"}
                    onClick={() => {
                      const utf16 = menu.selStart;
                      // UTF-16 -> Codepoints: Emoji und Co. zaehlen im
                      // Backend einfach, hier doppelt.
                      const chars = Array.from(
                        valueRef.current.slice(0, utf16),
                      ).length;
                      setMenu(null);
                      onSpeakFrom(chars, onlyOne);
                    }}
                    className="lv-menu-item"
                  >
                    {onlyOne ? (
                      <PlayCircle width={15} height={15} aria-hidden="true" />
                    ) : (
                      <Play width={15} height={15} aria-hidden="true" />
                    )}
                    {t(
                      onlyOne
                        ? "tts.speakFrom.onlyThis"
                        : "tts.speakFrom.fromHere",
                    )}
                  </button>
                ))}
              </React.Fragment>
            ),
            replaceTarget !== "" && (
              <React.Fragment key="replace-all">
                <div
                  className="my-1 border-t border-mid-gray/15"
                  aria-hidden="true"
                />
                <button
                  type="button"
                  role="menuitem"
                  onClick={openReplaceAll}
                  data-testid="menu-replace-all"
                  className="lv-menu-item"
                >
                  <Replace width={15} height={15} aria-hidden="true" />
                  <span className="min-w-0 truncate">
                    {t("tts.replaceAll.menu", {
                      what:
                        replaceTarget.length > 24
                          ? `${replaceTarget.slice(0, 24)}…`
                          : replaceTarget,
                    })}
                  </span>
                </button>
              </React.Fragment>
            ),
            ...providers.map((p) =>
              p.menuSection ? (
                <React.Fragment key={p.id}>
                  {p.menuSection(menuApi)}
                </React.Fragment>
              ) : null,
            ),
          ]}
        />
      )}
      <ReplaceAllDialog
        open={replaceOpen}
        onOpenChange={setReplaceOpen}
        text={value}
        initialSearch={replaceSearch}
        onReplace={(next) => applyReplaceAll(next)}
      />
    </div>
  );
};
