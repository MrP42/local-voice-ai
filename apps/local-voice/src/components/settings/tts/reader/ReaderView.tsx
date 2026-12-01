import React, {
  useCallback,
  useEffect,
  useImperativeHandle,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useTranslation } from "react-i18next";
import {
  ChevronLeft,
  ChevronRight,
  Copy,
  LocateFixed,
  SpellCheck2,
} from "lucide-react";
import type { SpeakerRef } from "@/lib/voices/speakerMarkers";
import { providerSpeakerColor } from "../speakers/speakerProvider";
import {
  parseReaderDoc,
  type ReaderBlock,
  type ReaderRun,
} from "@/lib/reader/readerDoc";
import type { SourceRange } from "@/lib/reader/sentenceLocator";
import { useSentenceElapsed, type SentenceClock } from "./useSentenceClock";
import { spokenOffset } from "@/lib/speechTiming";
import { wortAusMarkierung } from "@/lib/reader/lexikon";
import { useContextMenu } from "../../../ui/ContextMenu";
import type { TermMark } from "../terms/useBookTerms";
import "./reader.css";

/** Eine markierte Stelle (Befund) im Seitentext. */
export interface ReaderMark extends SourceRange {
  selected?: boolean;
  /** Fundstelle der Suche im Buch (lva#476): hinterlegt statt rot unterstrichen. */
  find?: boolean;
}

export interface ReaderPageInfo {
  /** Erste sichtbare Seite, 0-basiert. */
  page: number;
  pages: number;
  /** 1 oder 2 (aufgeschlagenes Buch). */
  perView: number;
  /** Seite des gerade gelesenen Satzes, 0-basiert; null ohne Wiedergabe. */
  currentPage: number | null;
  /**
   * Erste Seite, wenn der Nutzer sie durch Weiterblättern erreicht hat (Taste,
   * Pfeil, Wischen, Knopf: eine Ansicht vor oder zurück); `null` nach jedem
   * Sprung (Verzeichnis, Lesezeichen, Suche, Seitenzahl, Belegsprung), nach
   * Umbruch und beim Mitfolgen der Wiedergabe. Grundlage der Lesegrenze.
   */
  turnedTo: number | null;
}

export interface ReaderViewApi {
  goToPage(page: number): void;
  /** Die Seite zeigen, auf der dieser Offset steht. */
  revealOffset(offset: number): void;
  /** Erste Quelle-Position, die auf dieser Seite sichtbar ist. */
  offsetOfPage(page: number): number | null;
  /** Seite (0-basiert), auf der dieser Offset steht. */
  pageOfOffset(offset: number): number | null;
}

interface ReaderViewProps {
  text: string;
  speakers: SpeakerRef[];
  lang?: string;
  current: SourceRange | null;
  /** Laufender Satz: daraus die Stelle, die gerade zu hören ist (Wort). */
  clock?: SentenceClock | null;
  marks?: ReaderMark[];
  /** Hervorgehobene Begriffe (lva#185); Klick oder Enter öffnet die Erklärung. */
  terms?: TermMark[];
  onTerm?(mark: TermMark): void;
  twoPages: boolean;
  fontSize: number;
  /** Leseschrift (book | sans | wide). */
  fontFamily?: string;
  showSpeakers: boolean;
  /** Seite folgt dem gelesenen Satz. Blättert der Nutzer selbst, endet das. */
  follow: boolean;
  onFollowChange(follow: boolean): void;
  /** Klick in den Text: ab dieser Stelle vorlesen. */
  onActivate(offset: number): void;
  onSpeakerMenu?(name: string, anchor: HTMLElement): void;
  /** Rechtsklick-Menü „Aussprache festlegen …" (lva#988); Wort leer, wenn keins zu erkennen ist. */
  onPronunciation?(word: string): void;
  onPageInfo?(info: ReaderPageInfo): void;
  apiRef?: React.Ref<ReaderViewApi>;
  title?: string;
}

/** Mindestbreite des Textes einer Seite, ab der zwei Seiten nebeneinander stehen. */
const MIN_TWO_PAGE_TEXT = 340;
// Rand außen: knapp breiter als die Blätterpfeile (34 px + 2 px Abstand).
const PAGE_PAD = 42;
// Namensspalte: so breit wie der längste Sprechername, nicht fest 96 px
// (Patrick 01.11.: zu viel Leerraum vor kurzen Namen wie „Patrick“).
const NAME_GAP = 16;
const GUTTER_MIN = 56;
const GUTTER_MAX = 96;
const nameGutter = (names: string[]): number => {
  if (!names.length || typeof document === "undefined") return GUTTER_MIN;
  const ctx = document.createElement("canvas").getContext("2d");
  if (!ctx) return GUTTER_MAX;
  ctx.font = '600 12px "Segoe UI", system-ui, sans-serif';
  const widest = Math.max(...names.map((n) => ctx.measureText(n).width));
  // + 4 px Innenabstand des Namensknopfs
  return Math.min(GUTTER_MAX, Math.max(GUTTER_MIN, Math.ceil(widest) + 4 + NAME_GAP));
};
const PAGE_PAD_NARROW = 16;
const NARROW = 560;

/** Textknoten und Zeichen unter dem Mauszeiger (WebView2 und WebKit kennen
 *  `caretRangeFromPoint`, Firefox nur `caretPositionFromPoint`). */
function caretAt(x: number, y: number): { node: Node; offset: number } | null {
  const doc = document as Document & {
    caretPositionFromPoint?: (x: number, y: number) => { offsetNode: Node; offset: number } | null;
  };
  if (typeof doc.caretRangeFromPoint === "function") {
    const r = doc.caretRangeFromPoint(x, y);
    return r ? { node: r.startContainer, offset: r.startOffset } : null;
  }
  const p = doc.caretPositionFromPoint?.(x, y);
  return p ? { node: p.offsetNode, offset: p.offset } : null;
}

/** Das Wort um Zeichen `offset` im Textknoten (Buchstaben, Kombinationszeichen, Ziffern, innere Bindestriche und Apostrophe). */
function wordInNode(node: Node, offset: number): string {
  if (node.nodeType !== Node.TEXT_NODE) return "";
  const s = node.textContent ?? "";
  const ok = (c: string | undefined) => !!c && /[\p{L}\p{M}\p{N}'’-]/u.test(c);
  let a = Math.min(offset, s.length);
  let b = a;
  while (a > 0 && ok(s[a - 1])) a--;
  while (b < s.length && ok(s[b])) b++;
  return s.slice(a, b);
}

type Piece = {
  text: string;
  start: number;
  cur: boolean;
  word: boolean;
  mark?: ReaderMark;
  term?: TermMark;
};

/** Das Wort, in dem `at` liegt (bis zum nächsten Leerraum). */
export function wordAt(text: string, at: number, within: SourceRange): SourceRange {
  let start = Math.max(within.start, Math.min(at, within.end - 1));
  // Auf Leerraum gelandet: zum nächsten Wort vor.
  while (start < within.end - 1 && /\s/.test(text[start])) start++;
  while (start > within.start && !/\s/.test(text[start - 1])) start--;
  let end = start;
  while (end < within.end && !/\s/.test(text[end])) end++;
  return { start, end: Math.max(end, start + 1) };
}

/**
 * Hervorhebung ohne eigene Spans (CSS Custom Highlight API): ein Span um Satz
 * oder Wort ändert in Chromium den Blocksatz — Zeilen brechen anders um, der
 * Text ruckelt bei jedem Wort, vor allem am Absatzanfang (Patrick 03.11.).
 * Die Highlight-API malt nur, das Layout bleibt. Ohne sie (älteres WebKit)
 * bleibt es bei den Spans; Tests können die Spans mit `__lvaReaderSpans` erzwingen.
 */
const HL_CUR = "reader-cur";
const HL_WORD = "reader-word";
function paintHighlights(): boolean {
  if (typeof window === "undefined" || typeof CSS === "undefined") return false;
  if ((window as unknown as { __lvaReaderSpans?: boolean }).__lvaReaderSpans) return false;
  return "highlights" in CSS && typeof Highlight !== "undefined";
}

type TextIndex = { start: number; node: Text }[];

/** Alle Textknoten der Stücke mit ihrem Quell-Offset, aufsteigend. */
function indexText(flow: HTMLElement): TextIndex {
  const out: TextIndex = [];
  for (const el of flow.querySelectorAll<HTMLElement>("[data-start]")) {
    const node = el.firstChild;
    if (node?.nodeType === Node.TEXT_NODE)
      out.push({ start: Number(el.dataset.start), node: node as Text });
  }
  return out;
}

/** Letzter Eintrag mit start <= offset (binäre Suche). */
function entryAt(index: TextIndex, offset: number): number {
  let lo = 0;
  let hi = index.length - 1;
  let hit = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (index[mid].start <= offset) {
      hit = mid;
      lo = mid + 1;
    } else hi = mid - 1;
  }
  return hit;
}

/** DOM-Ranges über einen Quellbereich, je Textstück eine: so bleiben
 *  Seitenzahlen, Sprechernamen und Aufzählungspunkte dazwischen ungemalt. */
function rangesOf(index: TextIndex, r: SourceRange): Range[] {
  if (!index.length || r.end <= r.start) return [];
  const out: Range[] = [];
  for (let i = Math.max(0, entryAt(index, r.start)); i < index.length; i++) {
    const e = index[i];
    if (e.start >= r.end) break;
    const from = Math.max(0, r.start - e.start);
    const to = Math.min(e.node.length, r.end - e.start);
    if (to <= from) continue;
    const range = document.createRange();
    range.setStart(e.node, from);
    range.setEnd(e.node, to);
    out.push(range);
  }
  return out;
}

/** Seitenstand je Text, damit die Ansicht beim Zurückkehren dort steht, wo
 *  sie war — ohne Umblättern von Seite 1 her. */
const lastPages = new Map<string, number>();
const LAST_PAGES_MAX = 50;

/** Kurzer Fingerabdruck des Texts (FNV-1a), damit gleich lange Texte mit
 *  gleichem Titel (Original/Übersetzung) nicht dieselbe Seite teilen. */
function textKey(text: string): string {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return `${text.length}:${(h >>> 0).toString(36)}`;
}

/** Einen Lauf an den Grenzen von Hervorhebung und Befunden zerteilen. */
function piecesOf(
  run: ReaderRun,
  current: SourceRange | null,
  marks: ReaderMark[],
  word: SourceRange | null,
  terms: TermMark[] = [],
): Piece[] {
  const cuts = new Set<number>([run.start, run.end]);
  const inside = (o: number) => o > run.start && o < run.end;
  for (const r of [current, word]) {
    if (!r) continue;
    if (inside(r.start)) cuts.add(r.start);
    if (inside(r.end)) cuts.add(r.end);
  }
  const ts = terms.filter((m) => m.end > run.start && m.start < run.end);
  for (const m of [...marks, ...ts]) {
    if (m.end <= run.start || m.start >= run.end) continue;
    if (inside(m.start)) cuts.add(m.start);
    if (inside(m.end)) cuts.add(m.end);
  }
  const sorted = [...cuts].sort((a, b) => a - b);
  const out: Piece[] = [];
  for (let i = 0; i < sorted.length - 1; i++) {
    const a = sorted[i];
    const b = sorted[i + 1];
    out.push({
      text: run.text.slice(a - run.start, b - run.start),
      start: a,
      cur: !!current && a >= current.start && b <= current.end,
      word: !!word && a >= word.start && b <= word.end,
      mark: marks.find((m) => a >= m.start && b <= m.end),
      term: ts.find((m) => a >= m.start && b <= m.end),
    });
  }
  return out;
}

const Runs: React.FC<{
  block: ReaderBlock;
  current: SourceRange | null;
  marks: ReaderMark[];
  word: SourceRange | null;
  terms: TermMark[];
}> = ({ block, current, marks, word, terms }) => {
  const { t } = useTranslation();
  return (
    <>
      {block.runs.map((run) => {
        if (run.page !== undefined)
          return (
            <span
              key={run.start}
              className="reader-pagemark"
              role="note"
              aria-label={t("tts.reader.originalPage", { page: run.page })}
              title={t("tts.reader.originalPage", { page: run.page })}
            >
              {run.page}
            </span>
          );
        if (run.tag) return null;
        const pieces = piecesOf(run, current, marks, word, terms);
        const inner = pieces.map((p) => {
          const cls = [
            p.cur ? "reader-cur" : "",
            p.word ? "reader-word" : "",
            p.mark ? (p.mark.find ? "reader-find" : "reader-mark") : "",
            p.mark?.selected && !p.mark.find ? "reader-mark--sel" : "",
            p.term ? "reader-term" : "",
          ]
            .filter(Boolean)
            .join(" ");
          return (
            <span
              key={p.start}
              data-start={p.start}
              className={cls || undefined}
              data-cur={p.cur ? "" : undefined}
              data-word={p.word ? "" : undefined}
              data-mark={p.mark?.selected ? "" : undefined}
              data-term={p.term ? p.term.start : undefined}
              // Ein Begriff, der über mehrere Stücke geht (Satzgrenze), ist
              // nur einmal ein Tab-Ziel.
              {...(p.term && p.start === Math.max(p.term.start, run.start)
                ? {
                    role: "button",
                    tabIndex: 0,
                    "aria-haspopup": "dialog" as const,
                    "aria-label": t("tts.terms.markLabel", { term: p.term.label }),
                  }
                : {})}
            >
              {p.text}
            </span>
          );
        });
        if (run.bold && run.italic)
          return (
            <strong key={run.start}>
              <em>{inner}</em>
            </strong>
          );
        if (run.bold) return <strong key={run.start}>{inner}</strong>;
        if (run.italic) return <em key={run.start}>{inner}</em>;
        return <React.Fragment key={run.start}>{inner}</React.Fragment>;
      })}
    </>
  );
};

/**
 * Buchansicht des Vorlesetexts (lva#148): Seiten statt Endlos-Scroll, ein- oder
 * zweiseitig, Sprecher am Rand, der gelesene Satz hervorgehoben.
 *
 * Seiten entstehen per CSS-Spaltenumbruch: der Text fließt in Spalten von
 * Seitenbreite, Blättern verschiebt den Fluss um eine Spalte. Das ist reine
 * Darstellung — die Wiedergabe merkt davon nichts, Blättern unterbricht nie
 * das Audio.
 */
export const ReaderView: React.FC<ReaderViewProps> = ({
  text,
  speakers,
  lang,
  current,
  clock = null,
  marks = [],
  terms = [],
  onTerm,
  twoPages,
  fontSize,
  fontFamily = "book",
  showSpeakers,
  follow,
  onFollowChange,
  onActivate,
  onSpeakerMenu,
  onPronunciation,
  onPageInfo,
  apiRef,
  title,
}) => {
  const { t } = useTranslation();
  const contextMenu = useContextMenu(t("tts.reader.label"));
  const blocks = useMemo(() => parseReaderDoc(text, speakers), [text, speakers]);
  const gutterW = useMemo(
    () =>
      nameGutter([
        ...new Set(blocks.flatMap((b) => (b.speaker ? [b.speaker.name] : []))),
      ]),
    [blocks],
  );
  const bookRef = useRef<HTMLDivElement>(null);
  const flowRef = useRef<HTMLDivElement>(null);
  const [geo, setGeo] = useState({
    colW: 0,
    gap: 0,
    pad: PAGE_PAD,
    perView: 1,
    pages: 1,
    narrow: false,
  });
  const textId = useMemo(() => textKey(text), [text]);
  const pageKey = `${title ?? ""}:${textId}`;
  const [page, setPageRaw] = useState(() => lastPages.get(pageKey) ?? 0);
  // Animiert wird nur echtes Blättern (Knopf, Taste, Wischen, Mitblättern) —
  // nicht das Wiederherstellen nach einem App-Wechsel oder ein neuer Umbruch
  // nach einer Einstellung.
  const [animate, setAnimate] = useState(false);
  // Nicht animierte Wechsel (Umbruch, Sprung, Wiederherstellen) beenden eine
  // noch laufende Blätter-Animation, statt in ihr mitzugleiten.
  const turnedToRef = useRef<number | null>(null);
  const setPage = useCallback((next: React.SetStateAction<number>) => {
    turnedToRef.current = null;
    setAnimate(false);
    setPageRaw(next);
  }, []);
  const turnTo = useCallback((next: React.SetStateAction<number>) => {
    turnedToRef.current = null;
    setPageRaw((prev) => {
      const value = typeof next === "function" ? next(prev) : next;
      if (value !== prev) setAnimate(true);
      return value;
    });
  }, []);
  useEffect(() => {
    if (!animate) return;
    const id = window.setTimeout(() => setAnimate(false), 400);
    return () => window.clearTimeout(id);
  }, [animate, page]);
  // Text oder Titel kommen oft erst nach dem ersten Rendern: dann den
  // gemerkten Stand dieses Texts holen (ohne Animation).
  const pageKeyRef = useRef(pageKey);
  const titleRef = useRef(title);
  useLayoutEffect(() => {
    if (pageKeyRef.current === pageKey) return;
    pageKeyRef.current = pageKey;
    const saved = lastPages.get(pageKey);
    const otherDoc = titleRef.current !== title;
    titleRef.current = title;
    // Gemerkter Stand gewinnt; ein anderes Dokument beginnt vorn, eine
    // Änderung am selben Text behält die Seite (die Klammer greift danach).
    if (saved !== undefined) setPage(saved);
    else if (otherDoc) setPage(0);
  }, [pageKey, title, setPage]);
  useEffect(() => {
    lastPages.delete(pageKeyRef.current);
    lastPages.set(pageKeyRef.current, page);
    if (lastPages.size > LAST_PAGES_MAX) {
      const oldest = lastPages.keys().next().value;
      if (oldest !== undefined) lastPages.delete(oldest);
    }
  }, [page]);
  const step = geo.colW + geo.gap;

  // Die gerade hörbare Stelle, auf das Wort gerundet. Meldet der Kern, wann
  // im Satz gesprochen wird, zählt nur diese Zeit (ohne Nachklang und
  // Absatzpause, die sonst die Markierung nachhinken ließen); sonst der Anteil
  // an der Satzdauer. Ohne Satzdauer (ältere Engine) bleibt es beim Satz.
  // 16 Hz: im Mittel 30 ms statt 60 ms Ablesefehler.
  const elapsed = useSentenceElapsed(current ? clock : null, 16);
  const word = useMemo(() => {
    if (!current || !clock || clock.ms <= 0 || current.end <= current.start) return null;
    const at = clock.speech?.length
      ? spokenOffset(text, current, clock.speech, elapsed)
      : current.start + Math.floor((elapsed / clock.ms) * (current.end - current.start));
    return wordAt(text, at, current);
  }, [current, clock, elapsed, text]);

  const pageOfElement = useCallback(
    (el: Pick<Element, "getClientRects" | "getBoundingClientRect"> | null): number | null => {
      const flow = flowRef.current;
      if (!el || !flow || step <= 0) return null;
      // Beide Rechtecke tragen die Verschiebung; die Differenz ist die Lage im Fluss.
      // Erstes Rechteck: ein über die Seiten umbrochenes Wort beginnt dort.
      const rect = el.getClientRects()[0] ?? el.getBoundingClientRect();
      const x = rect.left - flow.getBoundingClientRect().left;
      return Math.max(0, Math.min(geo.pages - 1, Math.floor((x + 2) / step)));
    },
    [step, geo.pages],
  );

  const elementAt = useCallback((offset: number): Element | null => {
    const flow = flowRef.current;
    if (!flow) return null;
    let best: Element | null = null;
    for (const el of flow.querySelectorAll("[data-start]")) {
      const start = Number((el as HTMLElement).dataset.start);
      if (start > offset) break;
      best = el;
    }
    return best;
  }, []);

  const clampPage = useCallback(
    (p: number) => {
      const max = Math.max(0, geo.pages - 1);
      const c = Math.max(0, Math.min(max, p));
      return c - (c % geo.perView);
    },
    [geo.pages, geo.perView],
  );

  // Seitengeometrie: aus der Breite der Buchfläche, nicht aus dem Inhalt —
  // sonst schaukeln sich Umbruch und Messung gegenseitig auf.
  const measure = useCallback(() => {
    const book = bookRef.current;
    const flow = flowRef.current;
    if (!book || !flow) return;
    const width = book.clientWidth;
    if (width <= 0) return;
    const narrow = width < NARROW;
    const pad = narrow ? PAGE_PAD_NARROW : PAGE_PAD;
    const gutter = showSpeakers && !narrow ? gutterW : 0;
    const gap = pad * 2;
    const twoFit = (width - pad * 2 - gap) / 2 - gutter >= MIN_TWO_PAGE_TEXT;
    const perView = twoPages && !narrow && twoFit ? 2 : 1;
    const colW = perView === 2 ? (width - pad * 2 - gap) / 2 : width - pad * 2;
    flow.style.columnWidth = `${colW}px`;
    flow.style.columnGap = `${gap}px`;
    flow.style.width = `${perView === 2 ? colW * 2 + gap : colW}px`;
    const pages = Math.max(1, Math.round((flow.scrollWidth + gap) / (colW + gap)));
    setGeo({ colW, gap, pad, perView, pages, narrow });
  }, [twoPages, showSpeakers, gutterW]);

  useLayoutEffect(() => {
    measure();
  }, [measure, blocks, fontSize, fontFamily]);
  // Die Klasse `reader-book--narrow` ändert die Höhe des Flusses erst nach der
  // ersten Messung: ohne neue Messung bleibt die Seitenzahl zu klein (390 px:
  // 111 statt 161 Seiten) und Sprünge ans Ende des Buchs landen auf der falschen Seite.
  useLayoutEffect(() => {
    measure();
  }, [geo.narrow, measure]);

  useEffect(() => {
    const book = bookRef.current;
    if (!book || typeof ResizeObserver === "undefined") return;
    let last = book.clientWidth;
    let lastH = book.clientHeight;
    const ro = new ResizeObserver(() => {
      if (book.clientWidth === last && book.clientHeight === lastH) return;
      last = book.clientWidth;
      lastH = book.clientHeight;
      measure();
    });
    ro.observe(book);
    return () => ro.disconnect();
  }, [measure]);

  // Nach neuem Umbruch die gelesene Stelle wieder zeigen.
  useLayoutEffect(() => {
    // Vor der ersten Messung kennt die Ansicht nur eine Seite — ein
    // gemerkter Stand fiele sonst auf Seite 1 zurück.
    if (geo.colW <= 0) return;
    setPage((p) => clampPage(p));
  }, [geo, clampPage]);

  // Hervorhebung über die Highlight-API (siehe paintHighlights): Satz und
  // Wort zerteilen den Text dann nicht, der Umbruch bleibt stehen.
  const [paint] = useState(paintHighlights);
  // Die Textknoten ändern sich nur mit Text, Befunden und Begriffen; die
  // kommen oft als neue, aber gleiche Arrays — daher ein Inhaltsschlüssel.
  const cutKey = useMemo(
    () =>
      [...marks, ...terms]
        .map((m) => `${m.start}-${m.end}${"selected" in m && m.selected ? "s" : ""}`)
        .join(","),
    [marks, terms],
  );
  const indexRef = useRef<{ blocks: unknown; cutKey: string; index: TextIndex } | null>(null);
  const textIndex = (): TextIndex => {
    const flow = flowRef.current;
    if (!flow) return [];
    const old = indexRef.current;
    if (
      old &&
      old.blocks === blocks &&
      old.cutKey === cutKey &&
      old.index.length > 0 &&
      old.index[0].node.isConnected
    )
      return old.index;
    const index = indexText(flow);
    indexRef.current = { blocks, cutKey, index };
    return index;
  };
  // Je Instanz eigene Highlight-Objekte: das Aufräumen löscht nur, was diese
  // Ansicht gesetzt hat. Neu gemalt wird nur, wenn sich Satz, Wort oder Text ändern.
  const own = useRef<{
    cur: Highlight | null;
    word: Highlight | null;
    key: string;
    index: TextIndex | null;
  }>({ cur: null, word: null, key: "", index: null });
  const paintKey = `${current?.start ?? ""}-${current?.end ?? ""}|${word?.start ?? ""}-${word?.end ?? ""}`;
  useLayoutEffect(() => {
    if (!paint) return;
    const hl = CSS.highlights;
    const index = textIndex();
    if (own.current.key === paintKey && own.current.index === index) return;
    own.current.key = paintKey;
    own.current.index = index;
    const put = (name: string, ranges: Range[], priority: number): Highlight | null => {
      if (!ranges.length) {
        if (hl.get(name) === own.current[name === HL_CUR ? "cur" : "word"]) hl.delete(name);
        return null;
      }
      const h = new Highlight(...ranges);
      h.priority = priority;
      hl.set(name, h);
      return h;
    };
    own.current.cur = put(HL_CUR, current ? rangesOf(index, current) : [], 0);
    own.current.word = put(HL_WORD, word ? rangesOf(index, word) : [], 1);
  });
  useLayoutEffect(
    () => () => {
      if (!paint) return;
      const hl = CSS.highlights;
      if (own.current.cur && hl.get(HL_CUR) === own.current.cur) hl.delete(HL_CUR);
      if (own.current.word && hl.get(HL_WORD) === own.current.word) hl.delete(HL_WORD);
    },
    [paint],
  );

  // Die hörbare Stelle: das Wort, sonst der Satzanfang.
  const curEl = (): Pick<Element, "getClientRects" | "getBoundingClientRect"> | null => {
    if (paint) {
      const index = textIndex();
      return (word ? rangesOf(index, word)[0] : undefined) ?? (current ? rangesOf(index, current)[0] : undefined) ?? null;
    }
    return (
      flowRef.current?.querySelector("[data-word]") ??
      flowRef.current?.querySelector("[data-cur]") ??
      null
    );
  };

  // Mitblättern wortgenau: umgeblättert wird, wenn das Wort, das gerade zu
  // hören ist, auf der nächsten Seite steht — auch mitten im Satz.
  // Ein neuer Umbruch (ein/zwei Seiten, Schrift, Fenstergröße) ist kein
  // Umblättern: dann springt die Seite ohne Animation (Patrick 01.11.).
  const geoKeyRef = useRef("");
  useLayoutEffect(() => {
    const geoKey = `${geo.perView}:${geo.colW}:${geo.pages}`;
    const relayout = geoKeyRef.current !== geoKey;
    geoKeyRef.current = geoKey;
    if (!follow || !current) return;
    const p = pageOfElement(curEl());
    if (p === null) return;
    if (p < page || p >= page + geo.perView)
      (relayout ? setPage : turnTo)(clampPage(p));
  }, [current, word, follow, geo, pageOfElement, clampPage]);

  // Nach dem Commit messen: im Render stünde noch das DOM der Vorgängerfassung.
  const [currentPage, setCurrentPage] = useState<number | null>(null);
  useLayoutEffect(() => {
    setCurrentPage(current ? pageOfElement(curEl()) : null);
  }, [current, word, geo, pageOfElement]);
  useEffect(() => {
    onPageInfo?.({
      page,
      pages: geo.pages,
      perView: geo.perView,
      currentPage,
      turnedTo: turnedToRef.current === page ? page : null,
    });
  }, [page, geo.pages, geo.perView, currentPage, onPageInfo]);

  useImperativeHandle(
    apiRef,
    () => ({
      goToPage: (p: number) => turnTo(clampPage(p)),
      revealOffset: (offset: number) => {
        const p = pageOfElement(elementAt(offset));
        if (p !== null) setPage(clampPage(p));
      },
      pageOfOffset: (offset: number) => {
        const p = pageOfElement(elementAt(offset));
        return p === null ? null : clampPage(p);
      },
      offsetOfPage: (p: number) => {
        const flow = flowRef.current;
        if (!flow) return null;
        for (const el of flow.querySelectorAll("[data-start]")) {
          if (pageOfElement(el) === p) return Number((el as HTMLElement).dataset.start);
        }
        return null;
      },
    }),
    [clampPage, pageOfElement, elementAt, turnTo],
  );

  const turn = (dir: number) => {
    const target = clampPage(page + dir * geo.perView);
    turnTo((p) => clampPage(p + dir * geo.perView));
    turnedToRef.current = target;
    if (current) onFollowChange(false);
  };

  const termOf = (el: Element | null): TermMark | null => {
    const host = el?.closest<HTMLElement>("[data-term]");
    if (!host || !flowRef.current?.contains(host)) return null;
    const start = Number(host.dataset.term);
    return terms.find((m) => m.start === start) ?? null;
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === "Enter" || e.key === " ") {
      const hit = termOf(e.target as Element);
      if (hit && onTerm) {
        onTerm(hit);
        e.preventDefault();
        return;
      }
    }
    if (e.key === "ArrowRight" || e.key === "PageDown") {
      turn(1);
      e.preventDefault();
    } else if (e.key === "ArrowLeft" || e.key === "PageUp") {
      turn(-1);
      e.preventDefault();
    } else if (e.key === "Home") {
      setPage(0);
      e.preventDefault();
    } else if (e.key === "End") {
      setPage(clampPage(geo.pages - 1));
      e.preventDefault();
    }
  };

  const onClick = (e: React.MouseEvent) => {
    const who = (e.target as HTMLElement).closest<HTMLElement>("[data-speaker]");
    if (who) {
      onSpeakerMenu?.(who.dataset.speaker ?? "", who);
      return;
    }
    const sel = window.getSelection();
    if (sel && !sel.isCollapsed) return; // Markieren zum Kopieren ist kein Sprung.
    const hit = termOf(e.target as Element);
    if (hit && onTerm) {
      onTerm(hit);
      return;
    }
    // Klick auf eine Überschrift: ab ihrem Anfang lesen, die Überschrift
    // selbst zuerst. Die Caret-Abfrage traf hier (Spaltensatz, große Schrift,
    // Klick neben den kurzen Text) oft eine Stelle davor, und das Vorlesen
    // begann mit dem Satz auf der Seite davor (Patrick 02.11.2026).
    const target = e.target as HTMLElement;
    const heading = target.closest<HTMLElement>(".reader-h1, .reader-h2, .reader-h3");
    if (heading && flowRef.current?.contains(heading)) {
      const first = heading.querySelector<HTMLElement>("[data-start]");
      if (first) onActivate(Number(first.dataset.start));
      return;
    }
    const caret = caretAt(e.clientX, e.clientY);
    const node = caret?.node ?? null;
    const host = (
      node?.nodeType === Node.TEXT_NODE ? node.parentElement : (node as Element | null)
    )?.closest<HTMLElement>("[data-start]") ??
      (e.target as HTMLElement).closest<HTMLElement>("[data-start]");
    if (!host || !flowRef.current?.contains(host)) return;
    const within = node?.nodeType === Node.TEXT_NODE && host.contains(node) ? (caret?.offset ?? 0) : 0;
    const offset = Number(host.dataset.start) + within;
    onActivate(offset);
  };

  // Rechtsklick (lva#988): „Aussprache festlegen …" mit dem Wort unter dem Zeiger, eine Markierung
  // geht vor. Das Menü ersetzt das des Browsers; damit „Kopieren" bei einer Markierung nicht
  // wegfällt, steht es dann mit im Menü.
  const onContextMenu = (e: React.MouseEvent) => {
    if (!onPronunciation) return;
    const sel = window.getSelection();
    const markiert =
      sel && !sel.isCollapsed && flowRef.current?.contains(sel.anchorNode)
        ? sel.toString()
        : "";
    const caret = caretAt(e.clientX, e.clientY);
    // Eine Markierung ersetzt das Zeigerwort: ist sie kein einzelnes Wort, gibt es keinen
    // Aussprache-Eintrag (kein Rückfall aufs Wort unter dem Zeiger), nur „Kopieren".
    const word = markiert
      ? wortAusMarkierung(markiert)
      : wortAusMarkierung(caret ? wordInNode(caret.node, caret.offset) : "");
    const ohneWort = markiert !== "" && word === "";
    contextMenu.open(e, [
      ...(ohneWort
        ? []
        : [
            {
              id: "aussprache",
              label: t("tts.lexikon.leseMenu"),
              icon: SpellCheck2,
              testId: "reader-menu-aussprache",
              onSelect: () => onPronunciation(word),
            },
          ]),
      ...(markiert
        ? [
            {
              id: "kopieren",
              label: t("common.copy"),
              icon: Copy,
              testId: "reader-menu-kopieren",
              onSelect: () => void navigator.clipboard?.writeText(markiert),
            },
          ]
        : []),
    ]);
  };

  const touchX = useRef<number | null>(null);
  const lastPage = page + geo.perView >= geo.pages;
  const showFollow = !!current && currentPage !== null && (currentPage < page || currentPage >= page + geo.perView);
  const pageLabel =
    geo.perView === 2
      ? t("tts.reader.pagesShown", {
          first: page + 1,
          second: Math.min(geo.pages, page + 2),
          count: geo.pages,
        })
      : t("tts.reader.pageShown", { page: page + 1, count: geo.pages });

  return (
    <div className="reader-stage" data-testid="reader-stage">
      <div
        ref={bookRef}
        className={`reader-book${geo.perView === 2 ? " reader-book--two" : ""}${twoPages ? "" : " reader-book--single"}${showSpeakers ? "" : " reader-book--nospeakers"}${geo.narrow ? " reader-book--narrow" : ""}`}
        style={
          {
            "--reader-fs": `${fontSize}px`,
            "--gutter": `${gutterW}px`,
          } as React.CSSProperties
        }
        data-testid="reader-book"
        data-font={fontFamily}
        data-pages={geo.pages}
        data-per-view={geo.perView}
        data-page={page}
      >
        {title && (
          <div className="reader-run" aria-hidden="true">
            <span>{title}</span>
          </div>
        )}
        <div
          ref={flowRef}
          className={`reader-flow${animate ? " reader-flow--turning" : ""}`}
          lang={lang}
          role="document"
          aria-label={t("tts.reader.label")}
          aria-roledescription={t("tts.reader.roleBook")}
          tabIndex={0}
          style={{
            left: `${geo.pad}px`,
            transform: `translateX(${-page * step}px)`,
          }}
          onKeyDown={onKeyDown}
          onClick={onClick}
          onContextMenu={onContextMenu}
          onFocus={(e) => {
            // Fokus auf einer verdeckten Seite (Tab auf einen Sprecher):
            // der Browser scrollt sonst den Rahmen zusätzlich zur Verschiebung.
            if (bookRef.current) bookRef.current.scrollLeft = 0;
            if (e.target === e.currentTarget) return;
            const p = pageOfElement(e.target);
            if (p !== null && (p < page || p >= page + geo.perView)) {
              setPage(clampPage(p));
              if (current) onFollowChange(false);
            }
          }}
          onTouchStart={(e) => (touchX.current = e.touches[0].clientX)}
          onTouchEnd={(e) => {
            if (touchX.current === null) return;
            const d = e.changedTouches[0].clientX - touchX.current;
            if (Math.abs(d) > 50) turn(d < 0 ? 1 : -1);
            touchX.current = null;
          }}
          data-testid="reader-flow"
        >
          {blocks.map((block, i) => {
            const key = `${block.start}:${block.kind}`;
            if (block.kind === "rule") return <hr key={key} />;
            if (block.kind === "heading") {
              const Tag = (block.level === 1 ? "h2" : block.level === 2 ? "h3" : "h4") as "h2";
              return (
                <Tag key={key} className={`reader-h${block.level ?? 1}`}>
                  <Runs block={block} current={paint ? null : current} marks={marks} word={paint ? null : word} terms={terms} />
                </Tag>
              );
            }
            // Nur Tags (z. B. `[long pause]`): kein Lesetext, also weder Name
            // noch Strich, nur ein kleiner Abstand (Patrick 01.11.).
            if (block.runs.every((r) => (r.tag && r.page === undefined) || !r.text.trim()))
              return <div key={key} className="reader-pause" aria-hidden="true" />;
            const speaker = block.speaker;
            // Folgt der Block auf eine Pause, die den Sprecher erst setzt
            // (`<Anna>` allein auf der Zeile), zeigt er den Namen selbst.
            const prev = blocks[i - 1];
            const cont =
              block.continues &&
              !(prev?.marked && prev.runs.every((r) => (r.tag && r.page === undefined) || !r.text.trim()));
            // Ohne Stimme trotzdem farbig (stabil je Name), damit man die
            // Sprecher im Buch auseinanderhält; der Strich ist dann gestrichelt.
            const color =
              speaker?.ref?.color ??
              (speaker ? providerSpeakerColor(speaker.name.toLowerCase()) : "var(--color-mid-gray)");
            const Tag = (block.kind === "quote" ? "blockquote" : block.kind === "item" ? "div" : "p") as "p";
            return (
              <Tag
                key={key}
                className={`reader-block reader-${block.kind}${cont ? " reader-cont" : ""}${speaker && showSpeakers ? " reader-block--bar" : ""}${speaker && !speaker.ref ? " reader-block--novoice" : ""}`}
                style={{ "--speaker-c": color } as React.CSSProperties}
              >
                {speaker && showSpeakers && (
                  <button
                    type="button"
                    className="reader-who"
                    data-speaker={speaker.name}
                    tabIndex={cont ? -1 : 0}
                    aria-label={t("tts.reader.speakerButton", { name: speaker.name })}
                    title={speaker.ref ? speaker.name : t("tts.reader.speakerUnknown", { name: speaker.name })}
                  >
                    {speaker.name}
                  </button>
                )}
                {/* Der Sprecherstrich hängt an den Zeilen selbst: so steht er
                  nur neben Text, nie als Stummel am Spaltenende. */}
                <span className="reader-text">
                  {block.kind === "item" && <span className="reader-dot" aria-hidden="true">•</span>}
                  <Runs block={block} current={paint ? null : current} marks={marks} word={paint ? null : word} terms={terms} />
                </span>
              </Tag>
            );
          })}
        </div>
        <div className="reader-foot" aria-hidden="true">
          {geo.perView === 2 ? (
            <>
              <span>{page + 1}</span>
              <span>{Math.min(geo.pages, page + 2)}</span>
            </>
          ) : (
            <span>{t("tts.reader.pageOf", { page: page + 1, count: geo.pages })}</span>
          )}
        </div>
        <button
          type="button"
          className="reader-turn reader-turn--prev"
          onClick={() => turn(-1)}
          disabled={page === 0}
          aria-label={t("tts.reader.prevPage")}
          data-testid="reader-prev-page"
        >
          <ChevronLeft width={22} height={22} />
        </button>
        <button
          type="button"
          className="reader-turn reader-turn--next"
          onClick={() => turn(1)}
          disabled={lastPage}
          aria-label={t("tts.reader.nextPage")}
          data-testid="reader-next-page"
        >
          <ChevronRight width={22} height={22} />
        </button>
        {showFollow && (
          <button
            type="button"
            className="reader-follow"
            data-testid="reader-follow"
            onClick={() => {
              onFollowChange(true);
              if (currentPage !== null) setPage(clampPage(currentPage));
            }}
          >
            <LocateFixed width={14} height={14} aria-hidden="true" />
            {t("tts.reader.backToReading")}
          </button>
        )}
      </div>
      <p className="sr-only" aria-live="polite" data-testid="reader-page-label">
        {pageLabel}
      </p>
      {contextMenu.menu}
    </div>
  );
};
