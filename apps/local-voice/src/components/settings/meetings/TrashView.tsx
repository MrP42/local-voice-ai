import React, { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type Meeting } from "@/bindings";
import { notifyMeetingsChanged, useMeetingsChanged } from "@/lib/meetingsBus";
import { Button } from "../../ui/Button";
import { Dialog } from "../../ui/Dialog";
import { Alert } from "../../ui/Alert";
import { discardNotesDraft } from "./notes/useNotesAutosave";

/** Y9: nur neue, nicht destruktiv geloeschte Aufnahmen kommen vom Backend. */
export const TrashView: React.FC<{ onClose: () => void }> = ({ onClose }) => {
  const { t } = useTranslation();
  const [items, setItems] = useState<Meeting[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [target, setTarget] = useState<Meeting | null>(null);
  const [busy, setBusy] = useState(false);
  const pending = useRef(false);
  const heading = useRef<HTMLHeadingElement>(null);
  const generation = useRef(0);
  const load = useCallback(async () => {
    const request = ++generation.current;
    setLoading(true);
    try {
      const result = await commands.meetingsListTrash();
      if (request !== generation.current) return;
      if (result.status === "error") throw new Error("trash_failed");
      setItems(result.data);
      setError(null);
    } catch {
      if (request === generation.current) setError(t("meetings.trash.loadFailed"));
    } finally {
      if (request === generation.current) setLoading(false);
    }
  }, [t]);
  useEffect(() => {
    void load();
    heading.current?.focus({ preventScroll: true });
    return () => { generation.current++; };
  }, [load]);
  useMeetingsChanged(() => { void load(); });

  const act = async (meeting: Meeting, purge: boolean) => {
    if (pending.current) return;
    pending.current = true;
    setBusy(true);
    setError(null);
    try {
      const result = purge
        ? await commands.meetingsPurge(meeting.id)
        : await commands.meetingsRestore(meeting.id);
      if (result.status === "error") throw new Error("trash_failed");
      if (purge) discardNotesDraft(meeting.id);
      setItems((rows) => rows.filter((row) => row.id !== meeting.id));
      setTarget(null);
      notifyMeetingsChanged();
      requestAnimationFrame(() => heading.current?.focus({ preventScroll: true }));
    } catch {
      setError(t(purge ? "meetings.trash.purgeFailed" : "meetings.trash.restoreFailed"));
    } finally {
      pending.current = false;
      setBusy(false);
    }
  };

  return (
    <section className="mx-auto w-full max-w-[820px] p-4 sm:p-8" data-testid="meeting-trash" aria-busy={loading || busy}>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h1 ref={heading} tabIndex={-1} className="text-[28px] font-semibold">{t("meetings.trash.title")}</h1>
        <Button onClick={onClose}>{t("meetings.trash.back")}</Button>
      </div>
      <p className="my-4 text-sm text-text/70">{t("meetings.trash.retention")}</p>
      {error && <div role="alert"><Alert variant="error">{error}</Alert></div>}
      {error && <Button onClick={() => void load()}>{t("meetings.trash.retry")}</Button>}
      {loading ? <p role="status">{t("meetings.trash.loading")}</p> : items.length === 0 && !error ? (
        <p role="status" className="py-8 text-text/70">{t("meetings.trash.empty")}</p>
      ) : (
        <ul className="divide-y divide-mid-gray/20">
          {items.map((meeting) => (
            <li key={meeting.id} className="flex flex-wrap items-center gap-3 py-4" data-testid="trash-row">
              <span className="min-w-0 flex-1 break-words font-medium">{meeting.title}</span>
              <div className="flex flex-wrap gap-2">
                <Button className="max-sm:min-h-[44px]" disabled={busy} onClick={() => void act(meeting, false)}>{t("meetings.trash.restore")}</Button>
                <Button className="max-sm:min-h-[44px]" disabled={busy} onClick={() => setTarget(meeting)}>{t("meetings.trash.purge")}</Button>
              </div>
            </li>
          ))}
        </ul>
      )}
      <Dialog open={target !== null} onOpenChange={(open) => { if (!open && !busy) setTarget(null); }}
        title={t("meetings.trash.confirmTitle")} closeLabel={t("meetings.list.cancel")} dismissible={!busy}
        footer={<>
          <Button disabled={busy} onClick={() => setTarget(null)}>{t("meetings.list.cancel")}</Button>
          <Button variant="danger" disabled={busy} data-testid="trash-purge-confirm" onClick={() => { if (target) void act(target, true); }}>{t("meetings.trash.purge")}</Button>
        </>}>
        <p>{t("meetings.trash.confirm", { title: target?.title ?? "" })}</p>
        {error && <div role="alert"><Alert variant="error">{error}</Alert></div>}
      </Dialog>
    </section>
  );
};
