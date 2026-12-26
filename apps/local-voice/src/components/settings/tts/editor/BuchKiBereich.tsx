import React, { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { listen } from "@tauri-apps/api/event";
import { Pause, Play, Square } from "lucide-react";
import { commands } from "@/bindings";
import type { BuchJobStatus, BuchUmfang, Dokument } from "@/bindings";
import { Button } from "../../../ui/Button";
import { buchFehler, buchRestzeit, buchSchritte } from "@/lib/reader/buchAufbereiten";
import { textDerSeite } from "@/lib/reader/seitenText";

interface BuchKiBereichProps {
  dokument: Dokument;
  /** Text, auf dem der Job läuft; derselbe Text, den der Entwurf als Basis hat. */
  text: string;
  /** Vorlesen-Seite mit diesem Text (lva#1242); `null` sperrt Ziele außerhalb dieses Rechners. */
  seiteId: string | null;
  /** Prüfung, Speichern oder Übernehmen läuft gerade im Dialog. */
  gesperrt: boolean;
  /** Vorschläge des Jobs als Entwurf zur Prüfung laden. */
  onPruefen(): void;
}

/**
 * KI-Korrektur eines Buchs (lva#976): kapitelweise als Hintergrund-Job im Kern.
 * Zeigt Umfang und Ziel, verlangt die Zustimmung, wo der Kern sie verlangt, und
 * steuert den Lauf (Starten, Pausieren, Fortsetzen, Stoppen). Der Job übersteht
 * das Schließen des Dialogs und einen Neustart; beim Öffnen wird sein Stand geholt.
 */
export const BuchKiBereich: React.FC<BuchKiBereichProps> = ({
  dokument,
  text,
  seiteId,
  gesperrt,
  onPruefen,
}) => {
  const { t } = useTranslation();
  const [umfang, setUmfang] = useState<BuchUmfang | null>(null);
  const [status, setStatus] = useState<BuchJobStatus | null>(null);
  const [fehler, setFehler] = useState<string | null>(null);
  const [zustimmung, setZustimmung] = useState(false);
  const [aktion, setAktion] = useState(false);
  // Pause/Stopp greifen nach der laufenden Anfrage; bis dahin bleibt die Phase „läuft“.
  const [angefordert, setAngefordert] = useState<"pause" | "stopp" | null>(null);
  const jobId = useRef<string | null>(null);
  // Letzter Stand je Job aus den Events, auch bevor die Job-ID bekannt ist: Ein
  // schneller Lauf (Abschnitts-Cache) kann fertig melden, bevor der Start antwortet.
  const letzte = useRef(new Map<string, BuchJobStatus>());
  // Start und Fortsetzen erst, wenn der Listener steht; sonst gehen Events verloren.
  const [hoertZu, setHoertZu] = useState(false);
  const dokumentRef = useRef(dokument);
  dokumentRef.current = dokument;

  useEffect(() => {
    let aktiv = true;
    setFehler(null);
    void commands
      .aufbereitungBuchUmfang(text)
      .then((r) => {
        if (!aktiv) return;
        if (r.status === "ok") setUmfang(r.data);
        else setFehler(r.error);
      })
      .catch(() => aktiv && setFehler("general"));
    void commands
      .aufbereitungBuchStatus(dokumentRef.current)
      .then((r) => {
        if (!aktiv) return;
        if (r.status === "ok") {
          jobId.current = r.data.id;
          setStatus(r.data);
        }
        // job_not_found: noch kein Lauf für dieses Buch.
      })
      .catch(() => {});
    return () => {
      aktiv = false;
    };
  }, [text]);

  useEffect(() => {
    let aus: (() => void) | null = null;
    let lebt = true;
    void listen<BuchJobStatus>("aufbereitung-buch-fortschritt", (e) => {
      letzte.current.set(e.payload.id, e.payload);
      if (jobId.current === null || e.payload.id !== jobId.current) return;
      setStatus(e.payload);
      if (e.payload.phase !== "laeuft") setAngefordert(null);
    }).then((f) => {
      if (lebt) {
        aus = f;
        setHoertZu(true);
      } else f();
    });
    return () => {
      lebt = false;
      aus?.();
    };
  }, []);

  const zustimmungNoetig = !!umfang && (umfang.cloud || umfang.ki_explizit_noetig);
  const freigegeben = !zustimmungNoetig || zustimmung;
  const schritte = buchSchritte(status);

  const ausfuehren = async (
    befehl: () => Promise<{ status: "ok"; data: BuchJobStatus } | { status: "error"; error: string }>,
    start = false,
  ) => {
    if (aktion) return;
    setAktion(true);
    setFehler(null);
    // Ältere Events eines früheren Laufs zählen nicht für diesen Start.
    if (start) letzte.current.clear();
    try {
      const r = await befehl();
      if (r.status === "ok") {
        jobId.current = r.data.id;
        // Beim Start ist das letzte Event der neueste Stand: Der Kern meldet den
        // Start selbst als erstes Event, alles danach ist jünger als die Antwort.
        const stand = (start && letzte.current.get(r.data.id)) || r.data;
        setStatus(stand);
        if (stand.phase !== "laeuft") setAngefordert(null);
        return;
      }
      setAngefordert(null);
      setFehler(r.error);
    } catch {
      setAngefordert(null);
      setFehler("general");
    } finally {
      setAktion(false);
    }
  };

  const starten = (fortsetzen: boolean) => {
    if (!umfang) return;
    void ausfuehren(
      () =>
        fortsetzen
          ? commands.aufbereitungBuchFortsetzen(
              dokument,
              textDerSeite(text, seiteId),
              umfang.ziel,
              freigegeben,
            )
          : commands.aufbereitungBuchStart(
              dokument,
              textDerSeite(text, seiteId),
              umfang.ziel,
              freigegeben,
            ),
      true,
    );
  };

  const prozent = Math.round(status?.prozent ?? 0);
  const rest = buchRestzeit(status?.rest_sekunden ?? null);
  // Vorschläge zählen wie in der Prüfung: je Gruppe (eine Zeile) einer.
  const anzahl = new Set((status?.aenderungen ?? []).map((a) => a.gruppe ?? a.id)).size;
  const aus = gesperrt || aktion;

  return (
    <section
      className="flex flex-col gap-2 rounded-md border border-mid-gray/20 p-3"
      aria-labelledby="buch-ki-titel"
      data-testid="buch-ki"
    >
      <h3 id="buch-ki-titel" className="text-sm font-medium">
        {t("tts.aufbereiten.buch.kiTitel")}
      </h3>
      <p className="text-sm text-text-muted">{t("tts.aufbereiten.buch.kiHinweis")}</p>
      {umfang && (
        <p className="text-sm" data-testid="buch-ki-umfang">
          {t("tts.aufbereiten.buch.umfang", {
            kapitel: umfang.kapitel,
            anfragen: umfang.anfragen,
            zeichen: umfang.zeichen.toLocaleString(),
          })}{" "}
          {t(umfang.cloud ? "tts.aufbereiten.buch.zielCloud" : "tts.aufbereiten.buch.zielLokal")}
        </p>
      )}
      {umfang?.ki_explizit_noetig && (
        <p className="text-sm" role="note" data-testid="buch-ki-gross">
          {t("tts.aufbereiten.buch.gross")}
        </p>
      )}
      {/* Auch beim Fortsetzen: nach dem Wiederöffnen ist die Zustimmung neu einzuholen. */}
      {zustimmungNoetig && (schritte.starten || schritte.fortsetzen) && (
        <label className="flex min-h-[44px] items-center gap-2 text-sm">
          <input
            type="checkbox"
            checked={zustimmung}
            disabled={aus}
            data-testid="buch-ki-zustimmung"
            onChange={(e) => setZustimmung(e.target.checked)}
          />
          {t(umfang?.cloud ? "tts.aufbereiten.buch.zustimmungCloud" : "tts.aufbereiten.buch.zustimmung")}
        </label>
      )}
      {status && (
        <div className="flex flex-col gap-1" data-testid="buch-ki-fortschritt">
          <div
            className="h-2 w-full overflow-hidden rounded-full bg-mid-gray/20"
            role="progressbar"
            aria-label={t("tts.aufbereiten.buch.fortschritt")}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={prozent}
          >
            <div
              className="h-full rounded-full bg-logo-primary transition-[width]"
              style={{ width: `${prozent}%` }}
            />
          </div>
          <p className="text-sm" role="status" data-testid="buch-ki-stand">
            {t(`tts.aufbereiten.buch.phase.${status.phase}`)}
            {" · "}
            {t("tts.aufbereiten.buch.kapitel", {
              fertig: status.kapitel_fertig,
              gesamt: status.kapitel_gesamt,
              prozent,
            })}
            {angefordert && status.phase === "laeuft" && (
              <>
                {" · "}
                {t(`tts.aufbereiten.buch.angefordert.${angefordert}`)}
              </>
            )}
            {status.phase === "laeuft" && rest && (
              <>
                {" · "}
                {t(`tts.aufbereiten.buch.rest.${rest.einheit}`, { count: rest.wert })}
              </>
            )}
            {" · "}
            {t("tts.aufbereiten.buch.vorschlaege", { count: anzahl })}
          </p>
          {status.fehler && (
            <p className="text-sm" role="alert">
              {t(`tts.aufbereiten.buch.fehler.${buchFehler(status.fehler)}`)}
            </p>
          )}
        </div>
      )}
      {fehler && (
        <p className="text-sm" role="alert" data-testid="buch-ki-fehler">
          {t(`tts.aufbereiten.buch.fehler.${buchFehler(fehler)}`)}
        </p>
      )}
      <div className="flex flex-wrap gap-2">
        {schritte.starten && (
          <Button
            className="min-h-[44px]"
            variant="primary"
            disabled={aus || !umfang || !freigegeben || !hoertZu}
            data-testid="buch-ki-start"
            onClick={() => starten(false)}
          >
            <Play className="h-4 w-4" aria-hidden />
            {t("tts.aufbereiten.buch.start")}
          </Button>
        )}
        {schritte.pausieren && (
          <Button
            className="min-h-[44px]"
            variant="secondary"
            disabled={aus || angefordert !== null}
            data-testid="buch-ki-pause"
            onClick={() => {
              setAngefordert("pause");
              void ausfuehren(() => commands.aufbereitungBuchPausieren(dokument));
            }}
          >
            <Pause className="h-4 w-4" aria-hidden />
            {t("tts.aufbereiten.buch.pause")}
          </Button>
        )}
        {schritte.fortsetzen && (
          <Button
            className="min-h-[44px]"
            variant="primary"
            disabled={aus || !umfang || !freigegeben || !hoertZu}
            data-testid="buch-ki-fortsetzen"
            onClick={() => starten(true)}
          >
            <Play className="h-4 w-4" aria-hidden />
            {t("tts.aufbereiten.buch.fortsetzen")}
          </Button>
        )}
        {schritte.stoppen && (
          <Button
            className="min-h-[44px]"
            variant="secondary"
            disabled={aus || angefordert === "stopp"}
            data-testid="buch-ki-stopp"
            onClick={() => {
              setAngefordert("stopp");
              void ausfuehren(() => commands.aufbereitungBuchStoppen(dokument));
            }}
          >
            <Square className="h-4 w-4" aria-hidden />
            {t("tts.aufbereiten.buch.stopp")}
          </Button>
        )}
        {schritte.pruefen && anzahl > 0 && (
          <Button
            className="min-h-[44px]"
            variant="secondary"
            disabled={aus}
            data-testid="buch-ki-pruefen"
            onClick={onPruefen}
          >
            {t("tts.aufbereiten.buch.pruefen", { count: anzahl })}
          </Button>
        )}
      </div>
    </section>
  );
};
