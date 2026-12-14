import { useEffect, useState } from "react";
import { commands, events } from "@/bindings";

/**
 * Laeuft gerade eine Aufnahme (auch pausiert), und welche Besprechung ist es?
 * Die Aufnahmen-Seite braucht das, um die rechte Spalte nicht zuklappen zu
 * lassen (dort sitzt der Stopp-Knopf) und den Notizblock zu zeigen. Beim
 * Einhaengen fragt der Hook das Backend, danach halten ihn die Ereignisse
 * aktuell.
 */
export function useRecordingActive(expectedMeetingId?: string): {
  active: boolean;
  meetingId: string | null;
  status: "pending" | "known" | "error";
} {
  const [status, setStatus] = useState<"pending" | "known" | "error">(
    "pending",
  );
  const [active, setActive] = useState(false);
  const [meetingId, setMeetingId] = useState<string | null>(null);
  // Die Besprechung, die gerade aufgenommen wird: nur ihr Ende beendet die
  // Aufnahme. Ereignisse anderer Besprechungen (ein Import, der waehrend der
  // Aufnahme fertig wird, eine Neu-Transkription) duerfen sie nicht beenden.
  useEffect(() => {
    let recordingId = expectedMeetingId ?? null;
    let cancelled = false;
    let updated = false;
    setStatus("pending");
    const un = events.meetingEvent.listen((e) => {
      const payload = e.payload;
      if (cancelled || payload.kind !== "state") return;
      if (expectedMeetingId && payload.meeting_id !== expectedMeetingId) return;
      if (payload.status === "recording" || payload.status === "paused") {
        updated = true;
        setStatus("known");
        recordingId = payload.meeting_id;
        setActive(true);
        setMeetingId(payload.meeting_id);
        return;
      }
      if (payload.meeting_id !== recordingId) return;
      updated = true;
      setStatus("known");
      recordingId = null;
      setActive(false);
    });
    // Erst zuhören, dann abfragen. Ein jüngeres Ereignis gewinnt auch gegen
    // eine verspätete Antwort, die noch eine laufende Aufnahme meldet.
    void un
      .then(() => commands.meetingsRecordingPosition())
      .then((result) => {
        if (cancelled || updated) return;
        if (result.status === "error") {
          setStatus("error");
          return;
        }
        recordingId = result.data?.meeting_id ?? null;
        setActive(recordingId !== null);
        setMeetingId(recordingId);
        setStatus("known");
      })
      .catch(() => {
        if (!cancelled && !updated) setStatus("error");
      });
    return () => {
      cancelled = true;
      void un.then((f) => f()).catch(() => {});
    };
  }, [expectedMeetingId]);

  return { active, meetingId, status };
}
