import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands } from "@/bindings";
import { Button } from "../../ui/Button";

export function DeleteAudioButton({
  meetingId,
  pending,
  releasePlayers,
  reload,
}: {
  meetingId: string;
  pending?: boolean;
  releasePlayers?: () => Promise<void>;
  reload?: () => Promise<boolean>;
}) {
  const { t } = useTranslation();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const [done, setDone] = useState(false);

  // The withdrawal notice has only the ID. The details already supply the marker.
  useEffect(() => {
    if (pending !== undefined) return;
    let active = true;
    void commands
      .meetingsGet(meetingId)
      .then((result) => {
        if (
          active &&
          result.status === "ok" &&
          result.data?.audio_retention_until === 0
        ) {
          setFailed(true);
        }
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [meetingId, pending]);

  const remove = async () => {
    setBusy(true);
    try {
      await releasePlayers?.();
      const result = await commands.meetingsDeleteAudio(meetingId);
      const refreshed = await reload?.();
      const ok = result.status === "ok" && refreshed !== false;
      setDone(ok);
      setFailed(!ok);
    } catch {
      setFailed(true);
    } finally {
      setBusy(false);
    }
  };

  if (done) return <span role="status">{t("meetings.audioDeleted")}</span>;
  return (
    <div>
      {(pending || failed) && (
        <p role="alert">{t("meetings.audioDeleteFailed")}</p>
      )}
      <Button
        type="button"
        size="sm"
        disabled={busy}
        onClick={() => void remove()}
      >
        {t("meetings.deleteAudio")}
      </Button>
    </div>
  );
}
