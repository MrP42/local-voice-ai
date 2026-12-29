import React from "react";
import { useTranslation } from "react-i18next";
import { Dialog } from "../ui/Dialog";
import { Button } from "../ui/Button";
import { ArrowDown, ArrowUp } from "lucide-react";
import { IconButton } from "../ui/IconButton";
import { BookCover } from "./BookCover";
import type { SplitGroup } from "@/lib/library/audioGroups";
import type { MergePlan } from "@/lib/library/merge";
import type { MergePreview } from "@/bindings";

/**
 * Rückfrage vor dem Zusammenführen (lva#1297): Es entsteht ein neues Buch aus
 * Kopien, die Einträge bleiben. Vor der Bestätigung zeigt der Dialog die
 * Reihenfolge, die Textwahl und alles, was nicht übernommen wird (Vorschau des
 * Kerns). Ohne Vorschau lässt er sich nicht bestätigen.
 */
export const MergeDialog: React.FC<{
  group: SplitGroup | null;
  plan: MergePlan | null;
  /** Vorschau des Kerns; `null` = wird geladen. */
  preview: MergePreview | null;
  /** Vorschau nicht möglich (Meldung); dann keine Bestätigung. */
  previewError?: string | null;
  busy: boolean;
  onConfirm(): void;
  onCancel(): void;
  /** Reihenfolge ändern (Teil `from` an Stelle `to`). */
  onMove?(from: number, to: number): void;
}> = ({
  group,
  plan,
  preview,
  previewError,
  busy,
  onConfirm,
  onCancel,
  onMove,
}) => {
  const { t } = useTranslation();
  const open = !!group && !!plan;
  const total = group?.books.length ?? 0;
  return (
    <Dialog
      open={open}
      onOpenChange={(o) => !o && !busy && onCancel()}
      title={t("library.merge.title", { title: plan?.title ?? "" })}
      closeLabel={t("library.cancel")}
      className="library-dialog-touch"
      contentClassName="library-detail"
      footer={
        <>
          <Button onClick={onCancel} disabled={busy}>
            {t("library.cancel")}
          </Button>
          <Button
            variant="primary"
            onClick={onConfirm}
            disabled={busy || !preview || !!previewError}
            data-testid="library-merge-confirm"
          >
            {busy ? t("library.merge.working") : t("library.merge.confirm")}
          </Button>
        </>
      }
    >
      {group && plan && (
        <div className="library-merge" data-testid="library-merge-dialog">
          <div className="library-add__merge">
            <BookCover book={plan.target} size="xs" />
            <div style={{ minWidth: 0 }}>
              <p data-testid="library-merge-summary">
                {t("library.merge.summary", {
                  count: total,
                  title: plan.title,
                })}
              </p>
              {preview?.text && plan.existing && (
                <p className="library-meta" data-testid="library-merge-target">
                  {t("library.merge.textCopy", { title: plan.target.title })}
                </p>
              )}
            </div>
          </div>
          <p className="library-meta">{t("library.merge.orderHint")}</p>
          <ol
            className="library-merge__order"
            data-testid="library-merge-order"
          >
            {group.books.map((b, i) => (
              <li key={b.id} data-testid="library-merge-item">
                <span className="library-parts__no">{i + 1}</span>
                <span className="library-parts__title">
                  {b.title}
                  {b.text?.origin === "transcript" && (
                    <small className="library-meta">
                      {" · "}
                      {t("library.merge.hasTranscript")}
                    </small>
                  )}
                </span>
                {onMove && (
                  <span className="library-touch library-merge__move">
                    <IconButton
                      icon={<ArrowUp size={14} aria-hidden="true" />}
                      label={t("library.merge.up", { title: b.title })}
                      disabled={busy || i === 0}
                      onClick={() => onMove(i, i - 1)}
                    />
                    <IconButton
                      icon={<ArrowDown size={14} aria-hidden="true" />}
                      label={t("library.merge.down", { title: b.title })}
                      disabled={busy || i === group.books.length - 1}
                      onClick={() => onMove(i, i + 1)}
                    />
                  </span>
                )}
              </li>
            ))}
          </ol>
          {plan.transcripts !== "none" && !plan.existing && (
            <p data-testid="library-merge-transcripts">
              {t("library.merge.joinTranscripts")}
            </p>
          )}
          {previewError && (
            <p role="alert" data-testid="library-merge-preview-error">
              {previewError}
            </p>
          )}
          {!preview && !previewError && (
            <p
              className="library-meta"
              data-testid="library-merge-preview-loading"
            >
              {t("library.merge.previewLoading")}
            </p>
          )}
          {preview && (
            <div data-testid="library-merge-left-out">
              <p>
                <strong>
                  {preview.left_out.length
                    ? t("library.merge.leftOut")
                    : t("library.merge.leftOutNone")}
                </strong>
              </p>
              {preview.left_out.length > 0 && (
                <ul className="library-merge__left-out">
                  {preview.left_out.map((x, i) => (
                    <li
                      key={`${x.book}:${x.art}:${x.name}:${i}`}
                      data-testid="library-merge-left-out-item"
                    >
                      {t(`library.merge.art.${x.art}`, { defaultValue: x.art })}
                      {": "}
                      {x.name}
                      <small className="library-meta">
                        {" · "}
                        {group.books.find((b) => b.id === x.book)?.title ??
                          plan.target.title}
                      </small>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          )}
          <p className="library-meta">{t("library.merge.keepHint")}</p>
        </div>
      )}
    </Dialog>
  );
};
