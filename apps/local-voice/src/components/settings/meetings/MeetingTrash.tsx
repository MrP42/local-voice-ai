import React, { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type Meeting } from "@/bindings";
import { notifyMeetingsChanged, useMeetingsChanged } from "@/lib/meetingsBus";
import { Button } from "../../ui/Button";
import { Dialog } from "../../ui/Dialog";
import { discardNotesDraft } from "./notes/useNotesAutosave";

export function MeetingTrash() {
  const { t, i18n } = useTranslation();
  const [items, setItems] = useState<Meeting[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState(false);
  const [busy, setBusy] = useState(false);
  const [target, setTarget] = useState<Meeting | null>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const request = useRef(0);
  const load = useCallback(async () => {
    const token = ++request.current;
    setLoading(true);
    try {
      const result = await commands.meetingsTrashList();
      if (token !== request.current) return;
      if (result.status === "error") throw new Error();
      setItems(result.data);
      setError(false);
    } catch {
      if (token === request.current) setError(true);
    } finally {
      if (token === request.current) setLoading(false);
    }
  }, []);
  useEffect(() => {
    void load();
    heading.current?.focus({ preventScroll: true });
    return () => { ++request.current; };
  }, [load]);
  useMeetingsChanged(() => { void load(); });

  const act = async (id: string, permanently: boolean) => {
    if (busy) return;
    setBusy(true);
    try {
      const result = permanently
        ? await commands.meetingsTrashDelete(id)
        : await commands.meetingsRestore(id);
      if (result.status === "error") throw new Error();
      if (permanently) discardNotesDraft(id);
      setTarget(null);
      notifyMeetingsChanged();
      heading.current?.focus({ preventScroll: true });
    } catch {
      setError(true);
    } finally {
      setBusy(false);
    }
  };

  return (
    <section data-testid="meeting-trash" className="mx-auto w-full max-w-[820px] p-4 sm:p-8">
      <h2 ref={heading} tabIndex={-1} className="text-2xl font-semibold">{t("meetings.trash.title")}</h2>
      <p className="mt-2 text-sm text-text/70">{t("meetings.trash.hint")}</p>
      {error && !target && <p role="alert" className="mt-4 text-sm">{t("meetings.trash.failed")} <Button variant="secondary" onClick={() => void load()}>{t("meetings.trash.retry")}</Button></p>}
      {loading ? <p role="status" className="mt-6 text-sm">{t("meetings.list.loading")}</p> : items.length === 0 && !error ? <p className="mt-6 text-sm text-text/70">{t("meetings.trash.empty")}</p> : null}
      <ul className="mt-6 divide-y divide-mid-gray/20" aria-busy={loading}>
        {items.map((meeting) => (
          <li key={meeting.id} data-testid="trash-row" className="flex flex-wrap items-center justify-between gap-3 py-4">
            <div className="min-w-0 flex-1 basis-40">
              <h3 className="break-words font-semibold">{meeting.title}</h3>
              <p className="text-xs text-text/70">{t("meetings.trash.deletedAt", { date: new Date((meeting.deleted_at ?? 0) * 1000).toLocaleDateString(i18n.language) })}</p>
            </div>
            <div className="flex flex-wrap gap-2">
              <Button variant="secondary" disabled={busy} onClick={() => void act(meeting.id, false)}>{t("meetings.trash.restore")}</Button>
              <Button variant="ghost" disabled={busy} onClick={() => setTarget(meeting)}>{t("meetings.trash.delete")}</Button>
            </div>
          </li>
        ))}
      </ul>
      <Dialog open={target !== null} alert title={t("meetings.trash.confirmTitle")} closeLabel={t("meetings.list.cancel")} dismissible={!busy} onOpenChange={(open) => { if (!open && !busy) setTarget(null); }} footer={
        <>
          <Button variant="secondary" disabled={busy} onClick={() => setTarget(null)}>{t("meetings.list.cancel")}</Button>
          <Button variant="danger" data-testid="trash-delete-confirm" disabled={busy} onClick={() => { if (target) void act(target.id, true); }}>{t("meetings.trash.delete")}</Button>
        </>
      }>
        <p className="text-sm">{t("meetings.trash.confirm", { title: target?.title ?? "" })}</p>
        {error && <p role="alert" className="mt-3 text-sm">{t("meetings.trash.failed")}</p>}
      </Dialog>
    </section>
  );
}
