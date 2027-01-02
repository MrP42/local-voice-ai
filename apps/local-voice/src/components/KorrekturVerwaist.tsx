// lva#1256: Eine Korrektur, die nicht mehr gespeichert wird (Seite gelöscht,
// Hörbuch ersetzt, inzwischen anderswo geändert), bleibt hier sichtbar, bis sie
// ausdrücklich verworfen ist. Kopieren allein entfernt sie nicht.
import { useEffect, useSyncExternalStore } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";

import { Button } from "@/components/ui/Button";
import type {
  KorrekturSchluessel,
  Verwaist,
} from "@/lib/reader/korrekturAblage";
import {
  appAblage,
  nimmVormerkungWiederAuf,
  uebernimmRettung,
} from "@/lib/reader/korrekturAblageApp";

type Eintrag = Verwaist<KorrekturSchluessel>;

/** Der Satz zum Grund; ohne eigenen Grund ist die Seite gelöscht. */
const grundText = (e: Eintrag) => {
  switch (e.grund) {
    case "neuer":
      return "tts.correctionOrphan.textNewer";
    case "original_geaendert":
      return "tts.correctionOrphan.textOriginal";
    case "ohne_stand":
      return "tts.correctionOrphan.textNoBase";
    case "defekt":
      return "tts.correctionOrphan.textDamaged";
    case "ersetzt":
      return "tts.correctionOrphan.textReplaced";
    default:
      return "tts.correctionOrphan.text";
  }
};

/** Nur hier lässt sich der eigene Text bewusst über den gespeicherten setzen. */
const uebernehmbar = (e: Eintrag) =>
  e.grund === "neuer" || e.grund === "ohne_stand";

const fassung = "max-h-32 overflow-y-auto whitespace-pre-wrap break-words";

export const KorrekturVerwaist = () => {
  const { t } = useTranslation();
  const eintraege = useSyncExternalStore(
    appAblage.beiVerwaisten,
    appAblage.verwaiste,
  );
  // Nur im Hauptfenster eingehängt: Vorgemerktes schreibt genau eine Stelle.
  useEffect(() => {
    void nimmVormerkungWiederAuf();
  }, []);
  if (!eintraege.length) return null;

  const kopiere = (text: string) =>
    navigator.clipboard.writeText(text).then(
      () => toast.success(t("tts.correctionOrphan.copied")),
      () => toast.error(t("tts.correctionOrphan.copyFailed")),
    );
  const uebernimm = (e: Eintrag) =>
    uebernimmRettung(e).then((ok) => {
      if (!ok) toast.error(t("tts.correctionOrphan.takeOverFailed"));
    });

  return (
    <div className="fixed bottom-8 left-3 z-50 flex max-h-[50vh] w-[min(26rem,calc(100vw-1.5rem))] flex-col gap-3 overflow-y-auto rounded-lg border border-orange-500/50 bg-background p-3 text-sm text-text shadow-lg">
      {eintraege.map((e) => (
        <div
          key={e.id}
          role="alert"
          data-testid="correction-orphan"
          className="flex flex-col gap-1"
        >
          <p>{t(grundText(e), { title: e.herkunft?.titel ?? "" })}</p>
          {e.gespeichert != null && (
            <>
              <p className="font-medium">{t("tts.correctionOrphan.stored")}</p>
              <p
                className={`${fassung} text-text/70`}
                data-testid="correction-orphan-stored"
              >
                {e.gespeichert}
              </p>
              <p className="font-medium">{t("tts.correctionOrphan.mine")}</p>
            </>
          )}
          <p
            className={`${fassung} text-text/70`}
            data-testid="correction-orphan-text"
          >
            {e.wert}
          </p>
          <div className="flex flex-wrap justify-end gap-2">
            {uebernehmbar(e) && (
              <Button
                size="sm"
                variant="secondary"
                data-testid="correction-orphan-takeover"
                onClick={() => void uebernimm(e)}
              >
                {t("tts.correctionOrphan.takeOver")}
              </Button>
            )}
            <Button
              size="sm"
              data-testid="correction-orphan-copy"
              onClick={() => void kopiere(e.wert)}
            >
              {t("tts.correctionOrphan.copy")}
            </Button>
            <Button
              size="sm"
              variant="danger-ghost"
              data-testid="correction-orphan-discard"
              onClick={() => appAblage.verwerfenId(e.id)}
            >
              {t("tts.correctionOrphan.discard")}
            </Button>
          </div>
        </div>
      ))}
    </div>
  );
};
