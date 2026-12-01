import React, { useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import type { AskSize } from "./useAskFloat";

interface AskFloatProps {
  size: AskSize;
  onClose: () => void;
  /** Platz, an den der feste Chat-Knoten gehängt wird (`useStableSlot`). */
  host: (el: HTMLDivElement | null) => void;
  /** Schmal: das Feld liegt über der ganzen Seite statt nur über der Arbeitsfläche. */
  narrow: boolean;
}

/**
 * lva#1025 (Y3): das schwebende Fragen-Feld unten rechts über dem Inhalt. Es zeigt
 * den EINEN Chat der Seite: dessen Knoten wird nur hierher gehängt (und beim
 * Schließen zurück in den Reiter „Fragen“), der React-Baum bleibt stehen. So
 * überleben Verlauf und eine laufende Antwort das Öffnen und Schließen.
 *
 * Nicht modal (`role="dialog"` ohne `aria-modal`): Inhalt und Notizen bleiben
 * bedienbar. Esc schließt auch nach einem Reiterwechsel, wenn niemand sonst die
 * Taste schon verbraucht hat (z. B. das Recipe-Menü im Eingabefeld). Beim Öffnen
 * steht der Fokus im Eingabefeld.
 */
export const AskFloat: React.FC<AskFloatProps> = ({
  size,
  onClose,
  host,
  narrow,
}) => {
  const { t } = useTranslation();
  const frame = useRef<HTMLDivElement | null>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  // Der Chat-Knoten haengt schon (Ref vor Effekt): ins Eingabefeld.
  useEffect(() => {
    frame.current
      ?.querySelector<HTMLTextAreaElement>("textarea")
      ?.focus({ preventScroll: true });
  }, []);

  // Am Dokument, nicht am Element: der Chat ist ein Portal aus einem anderen
  // Teil des React-Baums, seine Handler laufen an der Wurzel. Erst danach
  // (Blasen bis zum Dokument) steht fest, ob jemand Esc schon verbraucht hat.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      if (event.isComposing) return;
      const target = event.target;
      if (target instanceof Element && target.closest('[aria-modal="true"]'))
        return;
      if (
        Array.from(document.querySelectorAll('[aria-modal="true"]')).some(
          (modal) => modal.getClientRects().length > 0,
        )
      ) return;
      event.preventDefault();
      onCloseRef.current();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, []);

  const large = size === "large";
  const place = narrow
    ? large
      ? "inset-2"
      : "inset-x-2 bottom-2 h-[min(32rem,calc(100%-1rem))]"
    : large
      ? "bottom-3 end-3 top-3 w-[min(52rem,calc(100%-1.5rem))]"
      : "bottom-3 end-3 h-[min(34rem,calc(100%-1.5rem))] w-[min(26rem,calc(100%-1.5rem))]";

  return (
    <div
      ref={frame}
      role="dialog"
      aria-label={t("meetings.ask.dialogLabel")}
      data-testid="ask-float"
      data-size={size}
      className={`absolute z-30 flex flex-col overflow-hidden rounded-lg border border-mid-gray/30 bg-background shadow-xl ${place}`}
    >
      <div ref={host} className="flex min-h-0 flex-1 flex-col" />
    </div>
  );
};
