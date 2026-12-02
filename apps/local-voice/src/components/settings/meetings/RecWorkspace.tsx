import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import {
  PanelLeftClose,
  PanelLeftOpen,
  PanelRightClose,
  PanelRightOpen,
  ChevronDown,
  ChevronUp,
  X,
} from "lucide-react";
import { IconButton } from "../../ui/IconButton";
import { ResizeHandle } from "../../ui/ResizeHandle";
import { TabList } from "../../ui/TabList";
import type { LowerTab } from "@/lib/meetingTabs";
import type { RecLayout } from "./useRecLayout";
import { useStableSlot } from "./useStableSlot";
import { PrepSlotContext } from "./people/prepSlot";
import { AskFloat } from "./ask/AskFloat";
import type { AskSize } from "./ask/useAskFloat";
import { RecordingCapsuleSlot } from "./RecordingCapsule";

/** Die Stellen, an denen die Detailansicht ihre Teile einhaengt. */
export interface RecSlotRefs {
  /** Arbeitsflaeche (Mitte): Kopf, Reiter Transkript / Protokoll. */
  content: (el: HTMLDivElement | null) => void;
  /** Bedienung: Aktionen, Fortschritt, Wiedergabe. */
  controls: (el: HTMLDivElement | null) => void;
  /** Notizen und KI-Notizen (Reiter rechts unten). */
  notes: (el: HTMLDivElement | null) => void;
  /**
   * lva#1026: Platz der schwebenden Wiedergabe-Leiste. Breit unten mittig über der
   * Arbeitsfläche, schmal direkt über der Statuszeile.
   */
  dock?: (el: HTMLDivElement | null) => void;
}

const ICON_BUTTON =
  "p-1 rounded-md text-text/60 hover:text-text hover:bg-mid-gray/20 transition-colors cursor-pointer disabled:opacity-30 disabled:cursor-default";

/**
 * Horizontaler Griff zwischen Arbeitsflaeche und rechtem Bereich im
 * gestapelten Layout. Der Wert ist der Anteil der Arbeitsflaeche in Prozent;
 * gezogen wird absolut zur Hoehe des Containers. Pfeil hoch/runter = 5 %,
 * Pos1/Ende = Grenzen, Doppelklick = halbe-halbe.
 */
const SplitHandle: React.FC<{
  container: React.RefObject<HTMLDivElement | null>;
  value: number;
  min: number;
  max: number;
  defaultValue: number;
  label: string;
  onChange: (value: number) => void;
}> = ({ container, value, min, max, defaultValue, label, onChange }) => {
  const dragging = useRef(false);
  const clamp = (v: number) => Math.min(Math.max(v, min), max);

  const move = (event: React.PointerEvent<HTMLDivElement>) => {
    if (!dragging.current) return;
    const rect = container.current?.getBoundingClientRect();
    if (!rect || rect.height <= 0) return;
    onChange(clamp(((event.clientY - rect.top) / rect.height) * 100));
  };

  return (
    <div
      role="separator"
      aria-orientation="horizontal"
      aria-valuenow={Math.round(value)}
      aria-valuemin={min}
      aria-valuemax={max}
      aria-label={label}
      title={label}
      tabIndex={0}
      data-testid="resize-split"
      className="rec-hsplit"
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        dragging.current = true;
        event.preventDefault();
      }}
      onPointerMove={move}
      onPointerUp={() => {
        dragging.current = false;
      }}
      onPointerCancel={() => {
        dragging.current = false;
      }}
      onKeyDown={(event) => {
        let next: number | null = null;
        if (event.key === "ArrowUp") next = value - 5;
        else if (event.key === "ArrowDown") next = value + 5;
        else if (event.key === "Home") next = min;
        else if (event.key === "End") next = max;
        if (next === null) return;
        event.preventDefault();
        onChange(clamp(next));
      }}
      onDoubleClick={() => onChange(defaultValue)}
    />
  );
};

interface RecWorkspaceProps {
  layout: RecLayout;
  /** Projekte und ihre Besprechungen (MeetingList); scrollt selbst. */
  projectsBody: React.ReactNode;
  /** Platz im Kopf der Projekte-Spalte fuer Symbolknoepfe (Portal-Ziel). */
  projectsActionsRef: (el: HTMLDivElement | null) => void;
  /** Eingeklappte Leiste: Projekte als Kuerzel; `open` oeffnet Spalte bzw. Schublade. */
  projectsRail: (open: () => void) => React.ReactNode;
  /** Gewaehlte Besprechung: die Detailansicht haengt ihre Teile in die Slots. */
  detailActive: boolean;
  /** Y6: Übersicht nutzt die ganze Arbeitsfläche, Start/Import bleiben darüber. */
  overview?: boolean;
  slotRefs: RecSlotRefs;
  /** Arbeitsflaeche ohne gewaehlte Besprechung (Hinweis). */
  idleContent: React.ReactNode;
  /** Y9: Papierkorbliste nutzt die ganze Arbeitsflaeche ohne Notizen-Spalte. */
  contentOnly?: boolean;
  /** Bedienung oben rechts (Aufnahmekarte). */
  controls: React.ReactNode;
  rightTab: LowerTab;
  onRightTab: (tab: LowerTab) => void;
  /** Notizen ohne gewaehlte Besprechung (Hinweis). */
  idleNotes: React.ReactNode;
  /** Fragen-Reiter (Chat). */
  chatBody: React.ReactNode;
  /** Ablagefeld ueber der Arbeitsflaeche, solange eine Datei darueber schwebt. */
  dropOverlay?: React.ReactNode;
  /**
   * Nur schmal: der Inhalt (z. B. die Projektseite) laeuft im normalen Seitenfluss mit einer
   * einzigen Scrollleiste; der Reiterblock (Notizen, KI-Notizen, Fragen) steht darunter und ist
   * einklappbar. Ohne Wirkung in den anderen Breiten.
   */
  flow?: boolean;
  /** lva#1025: Statuszeile am Fuss der Arbeitsflaeche (nur bei geoeffneter Aufnahme). */
  statusLine?: React.ReactNode;
  /**
   * lva#1025: das schwebende Fragen-Feld. Offen zieht der Chat (derselbe Knoten,
   * derselbe Zustand) aus dem Reiter "Fragen" in das Feld; der Reiter zeigt solange
   * einen Hinweis.
   */
  ask?: {
    open: boolean;
    size: AskSize;
    onClose: () => void;
  };
}

/**
 * Geruest der Aufnahmen-Seite, Variante B: Projekte | Arbeitsflaeche (Transkript,
 * Protokoll) | Bedienung und darunter Notizen, KI-Notizen, Fragen. Jeder Bereich
 * scrollt fuer sich, die Seite nie.
 *
 * - breit (>= 1000 px): drei Bereiche, Ziehgriffe, einklappbar.
 * - mittel (620 bis 999 px): Projekte als Leiste mit Schublade.
 * - schmal (< 620 px): oben die Aufnahmezeile, darunter geteilt die
 *   Arbeitsflaeche (Transkript, Protokoll) und Notizen bzw. KI-Notizen bzw.
 *   Fragen, dazwischen ein waagerechter Griff; Projekte in der Schublade.
 *
 * Die drei Hauptteile (Arbeitsflaeche, Aufnahmezeile samt Bedienung,
 * Notizen/Fragen) sitzen in festen Elementen, die je nach Breite nur an
 * einen anderen Platz gehaengt werden (`useStableSlot`): Ein Fensterwechsel
 * waehrend einer Aufnahme baut weder den Notizblock noch das Live-Transkript
 * oder die Aufnahmekarte neu.
 */
export const RecWorkspace: React.FC<RecWorkspaceProps> = ({
  layout,
  projectsBody,
  projectsActionsRef,
  projectsRail,
  detailActive,
  overview = false,
  slotRefs,
  idleContent,
  contentOnly = false,
  controls,
  rightTab,
  onRightTab,
  idleNotes,
  chatBody,
  dropOverlay,
  flow = false,
  statusLine,
  ask,
}) => {
  const { t } = useTranslation();
  const { mode, sessions, right, split, sessionsColumn } = layout;
  const { open: drawerWanted, setOpen: setDrawerOpen } = layout.drawer;
  const narrow = mode === "narrow";
  const fluss = narrow && flow;
  const [unterOffen, setUnterOffen] = useState(true);
  // G4 (#499): Platz fuer die schwebende Vorbereitungskarte (unten in der Notizflaeche).
  const [prepSlot, setPrepSlot] = useState<HTMLDivElement | null>(null);
  // Y2 (#1024): Im Blatt gilt der aeussere Anschluss in "Meine Notizen".
  const sheetPrepSlot = React.useContext(PrepSlotContext);
  const drawerOpen = drawerWanted && !sessionsColumn;
  const showColumn = sessionsColumn || drawerOpen;
  const containerRef = layout.ref;
  const splitRef = useRef<HTMLDivElement | null>(null);
  const contentSlot = useStableSlot("flex min-h-0 min-w-0 flex-1 flex-col");
  const controlsSlot = useStableSlot(
    "max-h-full min-h-0 space-y-3 overflow-y-auto",
    "rec-controls-area",
  );
  const lowerSlot = useStableSlot("flex min-h-0 min-w-0 flex-1 flex-col");
  // lva#1025: der Chat in einem festen Knoten; er haengt im Reiter "Fragen" oder im
  // schwebenden Feld, ohne neu gebaut zu werden.
  const chatSlot = useStableSlot("flex min-h-0 min-w-0 flex-1 flex-col");
  const capsuleSlot = useStableSlot("pointer-events-auto flex max-w-full justify-center empty:hidden");
  const askOpen = detailActive && ask?.open === true;

  // lva#1026: die Wiedergabe-Leiste und das Fragen-Feld liegen nie übereinander. Das
  // Feld rückt um den Abstand der Leiste vom unteren Rand seiner Fläche nach oben
  // (`askLift`); breit bekommt der Inhalt unten so viel Luft, dass die letzte Zeile
  // nicht unter der Leiste verschwindet (`dockPad`). Leer hat der Platz keine Höhe.
  const [dockHost, setDockHost] = useState<HTMLDivElement | null>(null);
  const askAreaRef = useRef<HTMLDivElement | null>(null);
  const [workspaceEl, setWorkspaceEl] = useState<HTMLDivElement | null>(null);
  const hostWorkspace = React.useCallback(
    (el: HTMLDivElement | null) => {
      containerRef(el);
      setWorkspaceEl(el);
    },
    [containerRef],
  );
  const [askLift, setAskLift] = useState(0);
  const [dockPad, setDockPad] = useState(0);
  const dockRef = slotRefs.dock;
  const hostDock = React.useCallback(
    (el: HTMLDivElement | null) => {
      setDockHost(el);
      dockRef?.(el);
      capsuleSlot.host(el);
    },
    [dockRef, capsuleSlot.host],
  );
  useLayoutEffect(() => {
    const frame = narrow ? workspaceEl : askAreaRef.current;
    if (!dockHost || !frame) {
      setAskLift(0);
      setDockPad(0);
      return;
    }
    const measure = () => {
      const height = dockHost.offsetHeight;
      if (height === 0) {
        setAskLift(0);
        setDockPad(0);
        return;
      }
      const lift = Math.max(
        0,
        Math.round(
          frame.getBoundingClientRect().bottom -
            dockHost.getBoundingClientRect().top,
        ),
      );
      setAskLift(lift);
      setDockPad(narrow ? 0 : lift + 8);
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(dockHost);
    observer.observe(frame);
    return () => observer.disconnect();
  }, [dockHost, narrow, workspaceEl]);

  // Nach einer Groessenaenderung kann die Schublade ueberfluessig werden.
  useEffect(() => {
    if (sessionsColumn) setDrawerOpen(false);
  }, [sessionsColumn, setDrawerOpen]);

  useEffect(() => {
    if (!drawerOpen) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setDrawerOpen(false);
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [drawerOpen, setDrawerOpen]);

  const projectsTitle = t("meetings.projects.title");

  // Notizen und Chat der unteren Flaeche bleiben eingehaengt und werden nur
  // verborgen: ein Chat haelt eine laufende Antwort, der Notizblock ungespeicherte
  // Zeichen -- beides ginge beim Reiterwechsel verloren.
  // Den Chat gibt es erst nach dem ersten Oeffnen (er laedt beim Einhaengen).
  // Schon im ersten offenen Render merken: ein schnelles Esc darf nicht
  // vor dem passiven Effekt den Chat samt Entwurf wieder aushaengen.
  const chatSeen = useRef(rightTab === "chat");
  if (rightTab === "chat" || askOpen) chatSeen.current = true;
  const chatMounted = chatSeen.current;

  // Das Feld selbst bleibt unverändert; es steht in einer Fläche, die über der
  // Wiedergabe-Leiste endet (nur das Feld nimmt Zeigereingaben an).
  const askFloat =
    askOpen && ask ? (
      <div
        data-testid="ask-float-area"
        className="pointer-events-none absolute inset-x-0 top-0 [&>*]:pointer-events-auto"
        style={{ bottom: askLift }}
      >
        <AskFloat
          size={ask.size}
          onClose={ask.onClose}
          host={chatSlot.host}
          narrow={narrow}
        />
      </div>
    ) : null;

  const sessionsColumnEl = (
    <div
      data-testid={showColumn ? "rec-sessions" : undefined}
      role="region"
      aria-label={projectsTitle}
      className={
        drawerOpen
          ? "rec-drawer absolute inset-y-0 start-0 z-30 flex w-[min(22rem,100%)] flex-col gap-1 rounded-lg border border-mid-gray/30 bg-background p-2 shadow-xl"
          : showColumn
            ? "rec-sessions flex min-h-0 shrink-0 flex-col gap-1"
            : "hidden"
      }
      style={sessionsColumn ? { width: `${sessions.width}px` } : undefined}
    >
      <div className="flex items-center justify-between px-1">
        <h2 className="text-xs font-semibold text-text/60">
          {t("workspace.recordings")}
        </h2>
        <div className="flex items-center gap-1">
          <div
            ref={projectsActionsRef}
            className="flex items-center gap-1"
            data-testid="projects-actions"
          />
          {drawerOpen ? (
            <IconButton
 label={t("meetings.projects.close")}
              onClick={() => setDrawerOpen(false)}
            
 icon={<X width={16} height={16} aria-hidden="true" />}
 />
          ) : (
            <IconButton
 label={t("meetings.projects.collapse")}
              data-testid="sessions-collapse"
              onClick={() => sessions.setCollapsed(true)}
            
 icon={<PanelLeftClose width={16} height={16} aria-hidden="true" />}
 />
          )}
        </div>
      </div>
      {/* Die Liste scrollt in sich (Suche oben, "Als Naechstes" unten stehen
          fest): hier darf nichts scrollen. */}
      <div
        data-testid="rec-sessions-scroll"
        className="min-h-0 flex-1 overflow-hidden"
      >
        {projectsBody}
      </div>
    </div>
  );

  // Eingeklappt (oder zu schmal fuer die Spalte): eine Leiste mit dem Knopf,
  // der die Spalte bzw. die Schublade oeffnet.
  const openProjects = () =>
    mode === "wide" ? sessions.setCollapsed(false) : setDrawerOpen(true);
  const sessionsRail =
    !narrow && !showColumn ? (
      <div
        data-testid="rec-sessions"
        role="region"
        aria-label={projectsTitle}
        className="flex min-h-0 shrink-0 flex-col items-center pt-1"
        style={{ width: `${sessions.width}px` }}
      >
        <IconButton
 label={t("meetings.projects.expand")}
          data-testid="sessions-expand"
          onClick={openProjects}
        
 icon={<PanelLeftOpen width={16} height={16} aria-hidden="true" />}
 />
        {projectsRail(openProjects)}
      </div>
    ) : null;

  // --- Die drei Hauptteile (leben in festen Elementen, siehe oben) ---------

  const contentCard = (
    <div
      data-testid="rec-content"
      data-rec-dropzone=""
      role="region"
      aria-label={t("meetings.layout.content")}
      className="relative flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden rounded-lg border border-mid-gray/20 bg-background"
    >
      {/* Der Platz haelt genau die Hoehe der Flaeche: das Transkript fuellt den
          Rest und scrollt in sich. Reicht die Hoehe auch fuer die Mindesthoehen
          nicht (Video gross, Fenster klein), scrollt die Flaeche als Ganzes.
          Das schwebende Fragen-Feld liegt ueber diesem Platz, nicht ueber der
          Statuszeile darunter. */}
      <div ref={askAreaRef} className="relative flex min-h-0 flex-1 flex-col">
        <div
          data-testid="rec-content-scroll"
          className="min-h-0 flex-1 overflow-y-auto"
        >
          {detailActive ? (
            <div
              key="meeting-detail"
              ref={slotRefs.content}
              className="mx-auto flex h-full min-h-0 w-full max-w-[820px] flex-col gap-2 px-4 py-5"
              style={dockPad ? { paddingBottom: dockPad } : undefined}
            />
          ) : (
            idleContent
          )}
        </div>
        {!narrow && (
          <div
            ref={hostDock}
            data-testid="play-dock-area"
            className="pointer-events-none absolute inset-x-3 bottom-3 z-20 flex flex-col items-center gap-2"
          />
        )}
        {!narrow && askFloat}
      </div>
      {/* Schmal steht die Statuszeile am Fuß des unteren Bereichs (s. u.), damit
          die geteilte Inhaltskarte ihre Höhe behält. */}
      {detailActive && !narrow && statusLine}
      {dropOverlay}
    </div>
  );

  const controlsPiece = (
    <RecordingCapsuleSlot.Provider value={capsuleSlot.el}>
      {controls}
      {detailActive && <div ref={slotRefs.controls} className="space-y-3" />}
    </RecordingCapsuleSlot.Provider>
  );

  const lowerTabs = [
    { id: "notes" as const, label: t("meetings.notes.tab") },
    { id: "ai" as const, label: t("meetings.notes.view.ai") },
    { id: "chat" as const, label: t("meetings.chat.ask") },
  ];

  const lowerCard = (
    <div
      data-testid="rec-lower"
      className="relative flex min-h-[8rem] min-w-0 flex-1 flex-col overflow-hidden rounded-lg border border-mid-gray/20 bg-background"
    >
      <TabList
        compact
        tabs={lowerTabs}
        value={rightTab}
        onChange={onRightTab}
        ariaLabel={t("meetings.layout.lowerTabs")}
        className="shrink-0 border-b border-mid-gray/20 px-3"
      />
      <div
        role="tabpanel"
        hidden={rightTab === "chat"}
        className={
          rightTab === "chat"
            ? "hidden"
            : "flex min-h-0 flex-1 flex-col overflow-y-auto"
        }
        data-testid="rec-notes"
      >
        {detailActive ? (
          <div ref={slotRefs.notes} className="space-y-2 px-3 py-1.5" />
        ) : (
          idleNotes
        )}
      </div>
      {chatMounted && (
        <div
          role="tabpanel"
          hidden={rightTab !== "chat"}
          className={
            rightTab === "chat" ? "flex min-h-0 flex-1 flex-col" : "hidden"
          }
          data-testid="rec-chat"
        >
          {askOpen ? (
            <div
              data-testid="rec-chat-floating"
              className="space-y-2 p-3 text-sm text-text/70"
            >
              <p>{t("meetings.ask.floating")}</p>
              <button
                type="button"
                onClick={ask?.onClose}
                className="rounded-md border border-mid-gray/30 px-2 py-1 text-xs font-medium text-text hover:bg-mid-gray/10 cursor-pointer"
              >
                {t("meetings.ask.dock")}
              </button>
            </div>
          ) : (
            <div ref={chatSlot.host} className="flex min-h-0 flex-1 flex-col" />
          )}
        </div>
      )}
      <div
        ref={setPrepSlot}
        aria-live="polite"
        data-testid="prep-slot"
        className="pointer-events-none absolute inset-x-2 bottom-2 z-10"
      />
    </div>
  );

  // --- Plaetze der drei Hauptteile je nach Breite ---------------------------

  const contentHost = (
    <div
      ref={contentSlot.host}
      className="flex min-h-0 min-w-0 flex-col"
      style={
        fluss
          ? { flex: "none" }
          : narrow
            ? { flex: `${split.value} 1 0` }
            : { flex: "1 1 0" }
      }
    />
  );

  const rightColumn = (
    <div
      data-testid="rec-controls"
      role="region"
      aria-label={t("meetings.layout.controls")}
      className="flex min-h-0 min-w-0 flex-col gap-2"
      style={{ width: `${right.width}px`, flexShrink: 0 }}
    >
      <div className="flex items-center justify-between px-1">
        <h2 className="text-xs font-semibold text-text/60">
          {t("meetings.layout.controls")}
        </h2>
        <IconButton
 label={t("meetings.layout.rightCollapse")}
          data-testid="right-collapse"
          // Waehrend einer Aufnahme sitzt dort der Stopp-Knopf.
          disabled={layout.recording}
          onClick={() => right.setCollapsed(true)}
        
 icon={<PanelRightClose width={16} height={16} aria-hidden="true" />}
 />
      </div>
      <div
        className="flex min-h-0 flex-col"
        style={{ flex: "0 1 auto", maxHeight: "55%" }}
      >
        <div ref={controlsSlot.host} className="flex min-h-0 flex-col" />
      </div>
      <div
        ref={lowerSlot.host}
        className="flex min-h-[8rem] min-w-0 flex-1 flex-col"
      />
    </div>
  );

  const rightRail = (
    <div
      data-testid="rec-controls"
      role="region"
      aria-label={t("meetings.layout.controls")}
      className="flex shrink-0 flex-col items-center pt-1"
      style={{ width: `${right.width}px` }}
    >
      <IconButton
 label={t("meetings.layout.rightExpand")}
        data-testid="right-expand"
        onClick={() => right.setCollapsed(false)}
      
 icon={<PanelRightOpen width={16} height={16} aria-hidden="true" />}
 />
    </div>
  );

  return (
    <PrepSlotContext.Provider value={detailActive || overview ? sheetPrepSlot : prepSlot}>
      <div
        ref={hostWorkspace}
        data-mode={mode}
        className={`rec-workspace relative flex h-full min-h-0 w-full items-stretch ${
          narrow ? "flex-col gap-2" : "gap-4"
        }`}
      >
        {sessionsRail}
        {sessionsColumnEl}
        {drawerOpen && (
          <div
            className="absolute inset-0 z-20 rounded-lg bg-black/30"
            onClick={() => setDrawerOpen(false)}
            aria-hidden="true"
          />
        )}
        {sessionsColumn && (
          <ResizeHandle
            testId="resize-sessions"
            label={t("meetings.projects.resize")}
            direction={1}
            value={sessions.width}
            min={sessions.min}
            max={sessions.max}
            defaultValue={sessions.def}
            onChange={sessions.set}
          />
        )}
        {detailActive || overview || contentOnly ? (
          <div data-testid={contentOnly ? "trash-workspace" : detailActive ? "meeting-one-sheet" : undefined} className="relative flex min-h-0 min-w-0 flex-1 flex-col gap-2">
            {/* lva#1024: Aufnahme und Warnungen bleiben in ihrem festen Knoten;
                die alte Bedienspalte und die untere Teilung entfallen. */}
            <div
              ref={controlsSlot.host}
              data-testid={narrow && !detailActive ? "rec-strip" : undefined}
              role={narrow && !detailActive ? "region" : undefined}
              aria-label={narrow && !detailActive ? t("meetings.layout.controls") : undefined}
              className="shrink-0"
            />
            <div ref={contentSlot.host} className="flex min-h-0 min-w-0 flex-1 flex-col" />
            {detailActive && narrow && (
              <>
                <div ref={hostDock} data-testid="play-dock-area" className="z-20 flex shrink-0 flex-col items-center gap-2 empty:hidden" />
                {statusLine}
              </>
            )}
            {/* Der Chat bleibt nach dem Schliessen eingehaengt (laufende Antwort). */}
            {!askOpen && <div hidden ref={chatSlot.host} />}
          </div>
        ) : narrow ? (
          <div
            className={
              fluss
                ? "flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto overflow-x-hidden"
                : "contents"
            }
            data-testid={fluss ? "rec-flow" : undefined}
          >
            {/* Aufnahmezeile (Start/Import oder laufende Aufnahme) samt
                Wiedergabe und Fortschritt: steht fest ueber der Teilung. */}
            <div
              data-testid="rec-strip"
              role="region"
              aria-label={t("meetings.layout.controls")}
              className="flex min-h-0 shrink-0 flex-col"
              style={fluss ? undefined : { maxHeight: "40%" }}
            >
              <div ref={controlsSlot.host} className="flex min-h-0 flex-col" />
            </div>
            <div
              ref={splitRef}
              className={
                fluss
                  ? "flex shrink-0 flex-col gap-2"
                  : "flex min-h-0 flex-1 flex-col gap-2"
              }
              data-testid="rec-split"
            >
              {contentHost}
              {!fluss && (
                <SplitHandle
                  container={splitRef}
                  value={split.value}
                  min={split.min}
                  max={split.max}
                  defaultValue={split.def}
                  label={t("meetings.layout.split")}
                  onChange={split.set}
                />
              )}
              <div
                data-testid="rec-controls"
                role="region"
                aria-label={t("meetings.layout.lowerTabs")}
                className="flex min-h-0 min-w-0 flex-col"
                style={
                  fluss ? { flex: "none" } : { flex: `${100 - split.value} 1 0` }
                }
              >
                {fluss && (
                  <button
                    type="button"
                    data-testid="rec-lower-toggle"
                    aria-expanded={unterOffen}
                    onClick={() => setUnterOffen((v) => !v)}
                    className="mb-1 flex min-h-[44px] w-full items-center justify-between gap-2 rounded-md px-2 text-start text-xs font-semibold text-text/70 hover:bg-mid-gray/20"
                  >
                    <span>{t("meetings.layout.lowerTabs")}</span>
                    {unterOffen ? (
                      <ChevronUp width={16} height={16} aria-hidden="true" />
                    ) : (
                      <ChevronDown width={16} height={16} aria-hidden="true" />
                    )}
                  </button>
                )}
                <div
                  ref={lowerSlot.host}
                  className={
                    fluss && !unterOffen
                      ? "hidden"
                      : fluss
                        ? "flex flex-col"
                        : "flex min-h-0 flex-1 flex-col"
                  }
                />
                <div
                  ref={hostDock}
                  data-testid="play-dock-area"
                  className="flex shrink-0 flex-col items-center gap-2 empty:hidden"
                />
                {detailActive && statusLine}
              </div>
            </div>
          </div>
        ) : (
          <>
            {contentHost}
            {!right.collapsed && (
              <ResizeHandle
                testId="resize-right"
                label={t("meetings.layout.resizeRight")}
                direction={-1}
                value={right.width}
                min={right.min}
                max={right.max}
                defaultValue={right.def}
                onChange={right.set}
              />
            )}
            {right.collapsed ? rightRail : rightColumn}
          </>
        )}
        {narrow && askFloat}
      </div>
      {createPortal(contentCard, contentSlot.el)}
      {createPortal(controlsPiece, controlsSlot.el)}
      {!detailActive && !overview && createPortal(lowerCard, lowerSlot.el)}
      {chatMounted && createPortal(chatBody, chatSlot.el)}
    </PrepSlotContext.Provider>
  );
};
