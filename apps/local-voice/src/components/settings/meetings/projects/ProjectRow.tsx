import React, { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  ChevronDown,
  ChevronRight,
  Folder as FolderIcon,
  FolderMinus,
  Folders,
} from "lucide-react";
import type { Aussehen } from "@/lib/projektAussehen";
import { ProjektSymbol } from "../../../projekte/ProjektSymbol";
import { DROP_ATTR } from "./useMeetingDrag";

export type ProjectKind = "all" | "project" | "none";

interface ProjectRowProps {
  /** Ziel-ID fuer das Ziehen: Projekt-ID, "all" oder "none". */
  id: string;
  kind: ProjectKind;
  name: string;
  count: number | null;
  /** Projekt hinter der Zeile; ohne Angabe die Zeilenkennung `id`. */
  projektId?: string | null;
  aussehen?: Aussehen;
  /** Alte Ordnerfarbe, gilt nur ohne gewählte Projektfarbe. */
  color?: string | null;
  selected: boolean;
  /** Aufgeklappt (nur sinnvoll, wenn gewaehlt): die Besprechungen stehen darunter. */
  open: boolean;
  /** Vorlesen (Touch-Ziel 44 px) und eigene Test-/Ordnerkennung (`data-folder`). */
  tall?: boolean;
  folderKey?: string;
  /** Eigenes Bild statt des Ordnersymbols (z. B. Buchumschlag). */
  icon?: React.ReactNode;
  /** Klappt eine Liste unter sich auf (Pfeil); "Alle" hat dafuer "Zuletzt". */
  expandable?: boolean;
  /** Eine Besprechung wird gerade ueber diese Zeile gezogen. */
  dropActive: boolean;
  /** Nimmt abgelegte Besprechungen an (nicht "Alle Aufnahmen"). */
  dropTarget: boolean;
  onActivate: () => void;
  /**
   * Pfeil: klappt die Liste unter der Zeile auf oder zu, ohne dass sich an der
   * Arbeitsfläche etwas ändert. Pflicht, sobald die Zeile `expandable` ist.
   */
  onToggle?: () => void;
  /** Grund, warum der Pfeil gerade nichts tut (z. B. laufende Auswahl). */
  toggleGesperrt?: string;
  /** Umbenennen erlaubt (nur echte Projekte). */
  onContextMenu?: (x: number, y: number) => void;
  onRenameStart?: () => void;
  onMove?: (direction: -1 | 1) => void;
  /** Eingabe statt Name; liefert `null` bei Erfolg, sonst den Fehlertext. */
  editing?: boolean;
  onCommit?: (name: string) => Promise<string | null>;
  onCancel?: () => void;
}

const OHNE_AUSSEHEN: Aussehen = { symbol: null, farbe: null };

const ICONS = {
  all: Folders,
  none: FolderMinus,
} as const;

/**
 * Eine Zeile der Projekte-Spalte. Klick waehlt, der Pfeil davor klappt
 * die Liste auf und zu (auch bei der gewaehlten Zeile; Tastatur: Pfeil rechts
 * und links auf der Zeile), Doppelklick und F2 benennen um, Alt+Pfeil hoch/runter sortiert, die
 * Kontexttaste oeffnet das Menue. Beim Umbenennen und Anlegen ersetzt eine
 * Eingabe den Namen: Enter speichert, Escape verwirft, ein Klick daneben
 * speichert (leer = verwerfen).
 */
export const ProjectRow: React.FC<ProjectRowProps> = ({
  id,
  kind,
  name,
  count,
  projektId,
  aussehen = OHNE_AUSSEHEN,
  color,
  selected,
  open,
  tall = false,
  folderKey,
  icon,
  expandable = true,
  dropActive,
  dropTarget,
  onActivate,
  onToggle,
  toggleGesperrt,
  onContextMenu,
  onRenameStart,
  onMove,
  editing = false,
  onCommit,
  onCancel,
}) => {
  const { t } = useTranslation();
  const [draft, setDraft] = useState(name);
  const [error, setError] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  // Enter/Escape beenden die Eingabe selbst; das folgende blur darf nicht
  // ein zweites Mal speichern.
  const settled = useRef(false);

  useEffect(() => {
    if (!editing) return;
    settled.current = false;
    setDraft(name);
    setError(null);
    const input = inputRef.current;
    input?.focus();
    input?.select();
    // Nur beim Beginn der Eingabe: spaetere Namensaenderungen stoeren nicht.
  }, [editing]);

  const commit = async () => {
    if (settled.current) return;
    const value = draft.trim();
    if (value === "" || value === name) {
      settled.current = true;
      onCancel?.();
      return;
    }
    const failed = await onCommit?.(value);
    if (failed) {
      // Die Eingabe bleibt offen: Namen korrigieren, statt alles zu verlieren.
      setError(failed);
      inputRef.current?.focus();
      return;
    }
    settled.current = true;
  };

  const cancel = () => {
    settled.current = true;
    onCancel?.();
  };

  const Icon = kind === "project" ? null : ICONS[kind];
  const aufgeklappt = open && selected;
  const Chevron = aufgeklappt ? ChevronDown : ChevronRight;
  const klappbar = expandable && onToggle !== undefined;
  const pfeilName = t(
    aufgeklappt
      ? "meetings.projects.closeFolder"
      : "meetings.projects.openFolder",
    { name },
  );

  if (editing) {
    return (
      <div className="px-1" data-testid="project-edit-row">
        <div className="flex min-h-[32px] items-center gap-1.5 rounded-lg border border-logo-primary bg-background px-2">
          <FolderIcon
            width={16}
            height={16}
            aria-hidden="true"
            className="shrink-0 text-text/50"
          />
          <input
            ref={inputRef}
            value={draft}
            maxLength={60}
            aria-label={t("meetings.projects.nameLabel")}
            aria-invalid={error !== null}
            placeholder={t("meetings.projects.namePlaceholder")}
            className="h-7 min-w-0 flex-1 bg-transparent text-sm outline-none"
            onChange={(e) => {
              setDraft(e.target.value);
              setError(null);
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                void commit();
              } else if (e.key === "Escape") {
                e.preventDefault();
                e.stopPropagation();
                cancel();
              }
            }}
            onBlur={() => void commit()}
          />
        </div>
        {error && (
          <p role="alert" className="px-2 pt-0.5 text-xs text-red-400">
            {error}
          </p>
        )}
      </div>
    );
  }

  return (
    // Der Pfeil liegt als eigener Knopf ueber dem Anfang der Zeile (kein Knopf
    // im Knopf); Ablegeziel und Kontextmenue gelten fuer beide.
    <div
      className="group/ordner relative"
      {...(dropTarget ? { [DROP_ATTR]: id } : {})}
      onContextMenu={
        onContextMenu
          ? (e) => {
              e.preventDefault();
              onContextMenu(e.clientX, e.clientY);
            }
          : undefined
      }
    >
      <button
        type="button"
        data-testid="project-row"
        data-project-id={id}
        data-folder={folderKey}
        aria-current={selected ? "true" : undefined}
        aria-expanded={selected && expandable ? open : undefined}
        className={`flex ${tall ? "min-h-[44px]" : "min-h-[32px]"} w-full cursor-pointer items-center gap-1.5 rounded-lg border px-2 text-start text-sm transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary/60 ${
          dropActive
            ? "border-logo-primary bg-logo-primary/15"
            : selected
              ? "border-transparent bg-logo-primary/15 font-semibold"
              : "border-transparent group-hover/ordner:bg-mid-gray/10"
        }`}
        // Der zweite Klick eines Doppelklicks waehlt nicht noch einmal (sonst
        // klappte die Zeile genau beim Umbenennen wieder zu).
        onClick={(e) => {
          if (e.detail < 2) onActivate();
        }}
        onDoubleClick={onRenameStart}
        onKeyDown={(e) => {
          if (e.key === "F2" && onRenameStart) {
            e.preventDefault();
            onRenameStart();
          } else if (
            klappbar &&
            !toggleGesperrt &&
            !e.altKey &&
            e.key === (aufgeklappt ? "ArrowLeft" : "ArrowRight")
          ) {
            e.preventDefault();
            onToggle();
          } else if (e.altKey && onMove && /^Arrow(Up|Down)$/.test(e.key)) {
            e.preventDefault();
            onMove(e.key === "ArrowUp" ? -1 : 1);
            // Der Fokus bleibt an der Zeile, auch wenn React sie umhaengt.
            window.setTimeout(() => {
              document
                .querySelector<HTMLElement>(`[data-project-id="${id}"]`)
                ?.focus();
            }, 0);
          }
        }}
      >
        {/* Platz des Pfeils (eigener Knopf, siehe unten). */}
        <span className="w-4 shrink-0" aria-hidden="true" />
        {icon ??
          (Icon ? (
            <Icon
              width={16}
              height={16}
              aria-hidden="true"
              className="shrink-0 text-text/60"
            />
          ) : (
            <ProjektSymbol
              id={projektId || id}
              aussehen={aussehen}
              farbeRueckfall={color}
              offen={aufgeklappt}
            />
          ))}
        <span className="min-w-0 flex-1 truncate">{name}</span>
        {count !== null && (
          <span
            className="shrink-0 text-xs font-medium tabular-nums text-text/50"
            data-testid="project-count"
          >
            {count}
          </span>
        )}
      </button>
      {klappbar && (
        <button
          type="button"
          data-testid="project-toggle"
          aria-label={pfeilName}
          title={toggleGesperrt ?? pfeilName}
          aria-disabled={toggleGesperrt ? true : undefined}
          aria-expanded={aufgeklappt}
          onClick={toggleGesperrt ? undefined : onToggle}
          className={`group/pfeil absolute inset-y-0 start-0 flex cursor-pointer items-center rounded-lg ps-[7px] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-logo-primary/60 ${tall ? "w-[44px]" : "w-[30px]"}`}
        >
          <span className="grid h-5 w-5 -ms-0.5 place-items-center rounded text-text/60 transition-colors group-aria-disabled/pfeil:opacity-40 group-hover/pfeil:bg-mid-gray/25 group-hover/pfeil:text-text">
            <Chevron width={16} height={16} aria-hidden="true" />
          </span>
        </button>
      )}
    </div>
  );
};
