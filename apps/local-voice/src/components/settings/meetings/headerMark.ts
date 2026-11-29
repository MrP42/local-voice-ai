/**
 * lva#1023: Marken im Kopf einer Besprechung (Datum, Teilnehmende, Projekt, Sprache …):
 * 30 px hoch, 1 px Rand, Radius 6, Symbol und Text. Gemeinsam für den Kopf und die Bausteine,
 * die ihre Marke selbst zeichnen (`LanguageChip`, `ParticipantsPopover`, `PartsTrigger`).
 */
export const MARK =
  "inline-flex h-[30px] shrink-0 items-center gap-1.5 whitespace-nowrap rounded-[6px] border border-mid-gray/30 px-2.5 text-sm text-text/90";

/** Eine Marke, die etwas öffnet (Feld, Dialog, Auswahl). */
export const MARK_BUTTON = `${MARK} cursor-pointer transition-colors hover:border-mid-gray/60 hover:bg-mid-gray/10 focus:outline-none focus-visible:outline-2 focus-visible:outline-solid focus-visible:outline-offset-1 focus-visible:outline-logo-primary`;

/** Größe der Symbole in einer Marke (px). */
export const MARK_ICON = 14;
