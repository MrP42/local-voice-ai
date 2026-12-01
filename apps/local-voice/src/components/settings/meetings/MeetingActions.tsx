import React from "react";
import { useTranslation } from "react-i18next";
import {
  Check,
  Copy,
  Download,
  FilePlus2,
  FileText,
  FolderInput,
  Info,
  LayoutTemplate,
  Languages,
  Library,
  Mail,
  MessageSquare,
  MoreHorizontal,
  Pencil,
  Presentation,
  RefreshCw,
  Scissors,
  Sparkles,
  Trash2,
  UserPen,
  Users,
  Volume2,
  Columns2,
  FileAudio,
  X,
  FileDown,
  PackageOpen,
} from "lucide-react";
import { ActionMenu, type ActionMenuItem } from "../../ui/ActionMenu";
import { IconAction } from "../../ui/IconAction";
import { ASK_KEY_ARIA } from "./ask/useAskFloat";
import type { DocActions, PendingDocAction } from "./docActions";

/** Tastenkürzel für "Umbenennen" (siehe MeetingDetail). */
const RENAME_KEY = "F2";

export interface MeetingActionHandlers {
  onExport: () => void;
  onFollowup: () => void;
  onCopy: () => void;
  onPeople: () => void;
  onChatToggle: () => void;
  onRetranscribe: () => void;
  /** lva#522: "Aufnahme zuschneiden ..." (Dialog; schneidet das Audio endgültig). */
  onTrim: () => void;
  /** G5: "Übersetzen nach ..." (neue Fassung, das Original bleibt). */
  onTranslate: () => void;
  onRegenNotes: () => void;
  onRegenMinutes: () => void;
  onTemplate: () => void;
  /** G4: "Vorlagen verwalten ..." (Verwaltung der Vorlagen direkt). */
  onManageTemplates: () => void;
  /** G4: "Neu erzeugen mit Vorlage ..." (Vorlage waehlen, Protokoll oder KI-Notizen erzeugen). */
  onRegenWithTemplate: () => void;
  /** U8: "Sprecher benennen ..." (Dialog mit allen Sprechern). */
  onSpeakers: () => void;
  /** D4: "Folien erkennen" (nur bei Besprechungen mit Videodatei, siehe `canDetectSlides`). */
  onDetectSlides?: () => void;
  /** Mehrere Dateien: "Audiodatei anhängen …" (nur Import/Aufnahme, siehe `canAppendAudio`). */
  onAppendAudio?: () => void;
  onRename: () => void;
  onMove: () => void;
  onCopyPlain: () => void;
  onExportTranscript: () => void;
  onDetails: () => void;
  onDelete: () => void;
  /** lva#1024: dieselbe Wiedergabe-Leiste wie beim Klick auf eine Zeitmarke. */
  onPlayback?: () => void;
}

interface MeetingActionsProps extends MeetingActionHandlers {
  hasSegments: boolean;
  /** Gibt es erkannte Sprecher, die man benennen kann? */
  hasSpeakers: boolean;
  chatOpen: boolean;
  /** Transkript wurde gerade kopiert (Haken statt Symbol, kurz). */
  copied: boolean;
  /** Läuft eine Verarbeitung? Dann sind Neu-Transkription und Neu-Erzeugen gesperrt. */
  busy: boolean;
  hasAudio: boolean;
  /** D4: Quelle ist ein Video; nur dann steht "Folien erkennen" im Menü. */
  canDetectSlides?: boolean;
  /** Kann Audio angehängt werden (Import oder Aufnahme, nicht während der Aufnahme)? */
  canAppendAudio?: boolean;
  /** Die Besprechung wird gerade aufgenommen: Löschen ist gesperrt. */
  live?: boolean;
  /**
   * `toolbar`: Symbolzeile der Bedienspalte; `menu`: die beiden Menüs im Kopf
   * (lva#1023: „Kopieren ▾“ und „Mehr“); `menu-all`: „Mehr“ trägt zusätzlich die
   * Aktionen der Symbolzeile, die in keinem der beiden Menüs stehen (schmales Fenster).
   */
  mode?: "toolbar" | "menu" | "menu-all";
  /**
   * lva#1023: Handlungen des Dokuments im Reiter Protokoll (Protokoll oder Dokumenttyp);
   * `null`, solange der Reiter zu ist.
   */
  doc?: DocActions | null;
  /** Ist der Reiter zu, öffnet ein Dokument-Eintrag ihn und führt die Handlung dann aus. */
  onDocPending?: (action: PendingDocAction) => void;
  /** Beschriftung bei geschlossenem Reiter: ist dort das Protokoll gewählt (sonst ein Dokument)? */
  docIsMinutes?: boolean;
  /** Es gibt mindestens zwei Fassungen: „Fassungen vergleichen“ öffnet den Reiter Vergleich. */
  onCompare?: () => void;
}

/**
 * Symbolzeile der Bedienspalte (Exportieren, Follow-up-Mail, Kopieren, Personen, Fragen;
 * `IconAction`: gleich groß, Name und Kurzerklärung im Tooltip und im aria-label) und die
 * beiden Menüs im Kopf (lva#1023): „Kopieren ▾“ (Kopieren, Speichern, Exportieren, Per
 * E-Mail) und „Mehr“ mit allen übrigen Aktionen, jede beschriftet.
 */
export const MeetingActions: React.FC<MeetingActionsProps> = ({
  hasSegments,
  hasSpeakers,
  chatOpen,
  copied,
  busy,
  hasAudio,
  canDetectSlides = false,
  canAppendAudio = false,
  live = false,
  mode = "toolbar",
  doc = null,
  onDocPending,
  docIsMinutes = true,
  onCompare,
  onExport,
  onFollowup,
  onCopy,
  onPeople,
  onChatToggle,
  onRetranscribe,
  onTrim,
  onTranslate,
  onRegenNotes,
  onRegenMinutes,
  onTemplate,
  onManageTemplates,
  onRegenWithTemplate,
  onSpeakers,
  onDetectSlides,
  onAppendAudio,
  onRename,
  onMove,
  onCopyPlain,
  onExportTranscript,
  onDetails,
  onDelete,
  onPlayback,
}) => {
  const { t } = useTranslation();

  const retranscribeTitle = !hasAudio
    ? t("meetings.actions.retranscribeNoAudio")
    : busy
      ? t("meetings.actions.retranscribeBusy")
      : undefined;

  const items: ActionMenuItem[] = [
    ...(onPlayback
      ? [
          {
            id: "playback",
            label: t("meetings.sheet.openPlayback"),
            icon: Volume2,
            onSelect: onPlayback,
            disabled: !hasAudio || live,
            testId: "menu-playback",
          } satisfies ActionMenuItem,
        ]
      : []),
    {
      id: "retranscribe",
      label: t("meetings.actions.retranscribe"),
      icon: RefreshCw,
      onSelect: onRetranscribe,
      disabled: !hasAudio || busy,
      title: retranscribeTitle,
      testId: "menu-retranscribe",
    },
    {
      id: "trim",
      label: t("meetings.actions.trim"),
      icon: Scissors,
      onSelect: onTrim,
      disabled: !hasAudio || busy,
      title: !hasAudio
        ? t("meetings.actions.trimNoAudio")
        : busy
          ? t("meetings.actions.trimBusy")
          : t("meetings.actions.trimHint"),
      testId: "menu-trim",
    },
    ...(canAppendAudio && onAppendAudio
      ? [
          {
            id: "append-audio",
            label: t("meetings.parts.append.menu"),
            icon: FilePlus2,
            onSelect: onAppendAudio,
            disabled: live,
            title: t("meetings.parts.append.menuHint"),
            testId: "menu-append-audio",
          } satisfies ActionMenuItem,
        ]
      : []),
    ...(onCompare
      ? [
          {
            id: "compare",
            label: t("meetings.header.compareVariants"),
            icon: Columns2,
            onSelect: onCompare,
            testId: "menu-compare",
          } satisfies ActionMenuItem,
        ]
      : []),
    {
      id: "translate",
      label: t("meetings.actions.translate"),
      icon: Languages,
      onSelect: onTranslate,
      disabled: busy || !hasSegments,
      title: t("meetings.actions.translateHint"),
      testId: "menu-translate",
    },
    {
      id: "regen-notes",
      label: t("meetings.actions.regenNotes"),
      icon: Sparkles,
      onSelect: onRegenNotes,
      disabled: busy || !hasSegments,
      testId: "menu-regen-notes",
    },
    {
      id: "regen-minutes",
      label: t("meetings.actions.regenMinutes"),
      icon: FileText,
      // Ist das Protokoll offen, erzeugt es die Ansicht selbst neu (Rückfrage bei
      // Handbearbeitung, Sperre während des Laufs) -- wie früher ihr Knopf.
      onSelect: doc && doc.docTitle === null ? doc.generate : onRegenMinutes,
      // Mit offenem Protokoll gilt die Sperre des früheren Knopfs (Lauf, Bearbeiten);
      // ohne Transkript meldet die Ansicht selbst den Hinweis (#537).
      disabled:
        doc !== null && doc.docTitle === null
          ? doc.running || doc.editing
          : busy || !hasSegments,
      testId: "menu-regen-minutes",
    },
    {
      id: "regen-template",
      label: t("meetings.actions.regenWithTemplate"),
      icon: Sparkles,
      onSelect: onRegenWithTemplate,
      disabled: busy || !hasSegments,
      testId: "menu-regen-template",
    },
    {
      id: "template",
      label: t("meetings.actions.template"),
      icon: LayoutTemplate,
      onSelect: onTemplate,
      testId: "menu-template",
    },
    {
      id: "template-manage",
      label: t("meetings.templates.manage"),
      icon: Library,
      onSelect: onManageTemplates,
      testId: "menu-template-manage",
    },
    {
      id: "speakers",
      label: t("meetings.actions.speakers"),
      icon: UserPen,
      onSelect: onSpeakers,
      disabled: !hasSpeakers,
      title: hasSpeakers ? undefined : t("meetings.actions.speakersNone"),
      testId: "menu-speakers",
    },
    ...(canDetectSlides && onDetectSlides
      ? [
          {
            id: "detect-slides",
            label: t("meetings.slides.detect"),
            icon: Presentation,
            onSelect: onDetectSlides,
            disabled: busy || live,
            title: busy
              ? t("meetings.slides.detectBusy")
              : t("meetings.slides.detectHint"),
            testId: "menu-detect-slides",
          } satisfies ActionMenuItem,
        ]
      : []),
    {
      id: "rename",
      dividerBefore: true,
      label: t("meetings.actions.rename"),
      icon: Pencil,
      onSelect: onRename,
      trailing: <kbd className="text-xs text-text/50">{RENAME_KEY}</kbd>,
      testId: "menu-rename",
    },
    {
      id: "move",
      label: t("meetings.actions.move"),
      icon: FolderInput,
      onSelect: onMove,
      testId: "menu-move",
    },
    {
      id: "details",
      label: t("meetings.actions.details"),
      icon: Info,
      onSelect: onDetails,
      testId: "menu-details",
    },
    {
      id: "delete",
      label: t("meetings.actions.delete"),
      icon: Trash2,
      iconClassName: "text-red-500",
      onSelect: onDelete,
      disabled: live,
      title: live ? t("meetings.actions.deleteLive") : undefined,
      testId: "menu-delete",
    },
  ];

  // lva#1023: „Kopieren ▾“ im Kopf. Jeder Eintrag ruft die Handlung, die es schon gibt.
  const minutesShown = doc ? doc.docTitle === null : docIsMinutes;
  const docOpen = (action: PendingDocAction, run: (() => void) | undefined) =>
    doc ? run?.() : onDocPending?.(action);
  const copyItems: ActionMenuItem[] = [
    {
      id: "copy-doc",
      label: minutesShown
        ? t("meetings.minutes.copy")
        : t("meetings.documents.copy"),
      icon: Copy,
      onSelect: () => docOpen("copy", doc?.copy),
      disabled: doc ? !doc.hasDoc || doc.editing : !onDocPending,
      title: doc?.docTitle ?? undefined,
      testId: "copy-menu-minutes",
    },
    {
      id: "copy-transcript",
      label: t("meetings.header.copyMenu.transcript"),
      description: t("meetings.header.copyMenu.transcriptHint"),
      icon: copied ? Check : Copy,
      onSelect: onCopy,
      disabled: !hasSegments,
      testId: "copy-menu-transcript",
    },
    {
      id: "copy-plain",
      label: t("meetings.actions.copyPlain"),
      icon: Copy,
      onSelect: onCopyPlain,
      disabled: !hasSegments,
      title: t("meetings.detail.copyPlainHint"),
      testId: "menu-copy-plain",
    },
    {
      id: "save-doc",
      label: minutesShown
        ? t("meetings.header.copyMenu.minutesSave")
        : t("meetings.header.copyMenu.documentSave"),
      description: t("meetings.header.copyMenu.minutesSaveHint"),
      icon: FileDown,
      onSelect: () => docOpen("save", doc?.save),
      disabled: doc ? !doc.hasDoc || doc.editing : !onDocPending,
      dividerBefore: true,
      testId: "copy-menu-minutes-save",
    },
    {
      id: "export-transcript",
      label: t("meetings.header.copyMenu.transcriptSave"),
      description: t("meetings.header.copyMenu.transcriptSaveHint"),
      icon: Download,
      onSelect: onExportTranscript,
      disabled: !hasSegments,
      title: t("meetings.detail.exportTranscript"),
      testId: "menu-export-transcript",
    },
    {
      id: "export",
      label: t("meetings.header.copyMenu.export"),
      title: t("meetings.export.buttonTitle"),
      icon: PackageOpen,
      onSelect: onExport,
      dividerBefore: true,
      testId: "copy-menu-export",
    },
    {
      id: "email",
      label: t("meetings.header.copyMenu.email"),
      title: t("meetings.followup.buttonTitle"),
      icon: Mail,
      onSelect: onFollowup,
      disabled: !hasSegments,
      testId: "copy-menu-email",
    },
  ];

  // Schmales Fenster: die Symbolzeile der Bedienspalte fällt weg; was nicht schon unter
  // „Kopieren“ steht (Personen, Fragen), steht vorn in „Mehr“.
  const primaryItems: ActionMenuItem[] = [
    {
      id: "people",
      label: t("meetings.actions.peopleName"),
      icon: Users,
      onSelect: onPeople,
      testId: "menu-people",
    },
    {
      id: "chat",
      label: t("meetings.chat.ask"),
      icon: MessageSquare,
      onSelect: onChatToggle,
      testId: "menu-chat",
    },
  ];

  // lva#1023: was bisher als Symbolzeile über dem Protokoll stand (Vorlesen, Audio
  // speichern, Bearbeiten, Neu erzeugen eines Dokumenttyps) -- solange der Reiter offen ist.
  const docName = doc?.docTitle ?? t("meetings.header.doc.minutes");
  const docItems: ActionMenuItem[] = doc
    ? [
        {
          id: "doc-readaloud",
          label: t("meetings.header.doc.readAloud", { title: docName }),
          icon: Volume2,
          onSelect: doc.readAloud,
          disabled: !doc.hasDoc || doc.editing,
          testId: "menu-doc-readaloud",
        },
        {
          id: "doc-readaloud-save",
          label: doc.savingAudio
            ? t("meetings.readAloud.saveCancel")
            : t("meetings.header.doc.saveAudio", { title: docName }),
          title: doc.savingAudio
            ? t("meetings.readAloud.saveCancelHint")
            : t("meetings.readAloud.saveHint"),
          icon: doc.savingAudio ? X : FileAudio,
          onSelect: doc.saveAudio,
          disabled: !doc.savingAudio && (!doc.hasDoc || doc.editing),
          testId: "menu-doc-readaloud-save",
        },
        {
          id: "doc-edit",
          label: t("meetings.header.doc.edit", { title: docName }),
          title: t("meetings.minutes.edit.startHint"),
          icon: Pencil,
          onSelect: doc.edit,
          disabled: !doc.hasDoc || doc.running || doc.editing,
          testId: "menu-doc-edit",
        },
        // Das Protokoll hat „Protokoll neu erzeugen“ schon unten; ein Dokumenttyp hier.
        ...(doc.docTitle !== null
          ? [
              {
                id: "doc-generate",
                label: doc.hasDoc
                  ? t("meetings.header.doc.regenerate", { title: docName })
                  : t("meetings.header.doc.generate", { title: docName }),
                title: t("meetings.minutes.regenerateHint"),
                icon: doc.hasDoc ? RefreshCw : Sparkles,
                onSelect: doc.generate,
                disabled: doc.running || doc.editing,
                testId: "menu-doc-generate",
              } satisfies ActionMenuItem,
            ]
          : []),
      ]
    : [];

  if (mode !== "toolbar") {
    const moreItems = [
      ...(mode === "menu-all" ? primaryItems : []),
      ...docItems,
      ...items,
    ].map((item, i, list) =>
      // Gruppen: Bedienspalte (schmal), Dokument, Aufnahme.
      i > 0 &&
      (item.id === docItems[0]?.id ||
        (item.id === items[0]?.id && list.length > items.length))
        ? { ...item, dividerBefore: true }
        : item,
    );
    return (
      <>
        <ActionMenu
          labeled={{ labelClassName: "hidden min-[480px]:inline" }}
          trigger={{
            icon: Copy,
            label: t("meetings.header.copyMenu.button"),
            description: t("meetings.header.copyMenu.hint"),
            testId: "meeting-copy-menu",
          }}
          menuLabel={t("meetings.header.copyMenu.label")}
          align="end"
          widthClass="w-72"
          items={copyItems}
        />
        <ActionMenu
          trigger={{
            icon: MoreHorizontal,
            ghost: true,
            label: t("meetings.header.more.button"),
            description: t("meetings.header.more.hint"),
            testId: "meeting-menu",
          }}
          menuLabel={t("meetings.actions.menuLabel")}
          align="end"
          widthClass="w-72"
          items={moreItems}
        />
      </>
    );
  }

  return (
    <div
      className="flex items-center gap-2"
      role="toolbar"
      aria-label={t("meetings.actions.group")}
      data-testid="rec-actions"
    >
      <IconAction
        icon={Download}
        label={t("meetings.export.button")}
        description={t("meetings.export.buttonTitle")}
        testId="export-open"
        onClick={onExport}
      />
      <IconAction
        icon={Mail}
        label={t("meetings.followup.button")}
        description={t("meetings.followup.buttonTitle")}
        testId="followup-open"
        disabled={!hasSegments}
        onClick={onFollowup}
      />
      <IconAction
        icon={copied ? Check : Copy}
        label={
          copied ? t("meetings.actions.copied") : t("meetings.actions.copyName")
        }
        description={t("meetings.actions.copyHint")}
        testId="copy-transcript"
        disabled={!hasSegments}
        onClick={onCopy}
      />
      <IconAction
        icon={Users}
        label={t("meetings.actions.peopleName")}
        description={t("meetings.actions.peopleHint")}
        testId="people-open"
        onClick={onPeople}
      />
      <IconAction
        icon={MessageSquare}
        label={t("meetings.chat.ask")}
        description={t("meetings.chat.askTitle")}
        testId="chat-toggle"
        aria-pressed={chatOpen}
        aria-keyshortcuts={ASK_KEY_ARIA}
        className={chatOpen ? "border-logo-primary bg-logo-primary/20" : ""}
        onClick={onChatToggle}
      />
    </div>
  );
};
