// lva#1256: Eine Korrektur, deren Seite gelöscht wurde, bevor sie gespeichert
// war, bleibt hier sichtbar, bis sie ausdrücklich verworfen ist. Kopieren allein
// entfernt sie nicht.
import { useEffect, useSyncExternalStore } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";

import { Button } from "@/components/ui/Button";
import {
  appAblage,
  nimmVormerkungWiederAuf,
} from "@/lib/reader/korrekturAblageApp";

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

  return (
    <div className="fixed bottom-8 left-3 z-50 flex max-h-[50vh] w-[min(26rem,calc(100vw-1.5rem))] flex-col gap-3 overflow-y-auto rounded-lg border border-orange-500/50 bg-background p-3 text-sm text-text shadow-lg">
      {eintraege.map((e) => (
        <div
          key={e.id}
          role="alert"
          data-testid="correction-orphan"
          className="flex flex-col gap-1"
        >
          <p>{t("tts.correctionOrphan.text")}</p>
          <p
            className="max-h-32 overflow-y-auto whitespace-pre-wrap break-words text-text/70"
            data-testid="correction-orphan-text"
          >
            {e.wert}
          </p>
          <div className="flex flex-wrap justify-end gap-2">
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
              onClick={() => appAblage.verwerfen(e.schluessel)}
            >
              {t("tts.correctionOrphan.discard")}
            </Button>
          </div>
        </div>
      ))}
    </div>
  );
};
