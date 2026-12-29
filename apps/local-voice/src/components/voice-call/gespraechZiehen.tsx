import React, { useCallback, useEffect, useRef, useState } from "react";

/**
 * Gespräch aus dem Verlauf auf ein Projekt ziehen (lva#826 R2, lva#1242 X6). Bewusst mit Zeigerereignissen
 * statt HTML5-Drag-and-drop: Unter Windows fängt Tauri das native Ziehen ab (Dateien in die App), HTML5
 * käme in der WebView nicht an. Maus und Stift; per Finger und Tastatur führt das Kontextmenü zum Ziel.
 * Ablageziele tragen `data-ablage-projekt`.
 */
export interface GezogenesGespraech {
  id: string;
  titel: string;
  x: number;
  y: number;
  ziel: string | null;
}

/** Erst ab dieser Strecke ist es ein Ziehen, davor ein Klick. */
const SCHWELLE = 6;
/** So nah am Rand der Liste rollt sie mit. */
const RAND = 40;

const zielUnter = (x: number, y: number): string | null =>
  document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-ablage-projekt]")
    ?.dataset.ablageProjekt ?? null;

/** Der Klick, der auf das Loslassen folgen kann, öffnet nichts. */
const klickSchlucken = () => {
  const stopp = (e: MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
  };
  window.addEventListener("click", stopp, true);
  window.setTimeout(() => window.removeEventListener("click", stopp, true), 0);
};

export function useGespraechZiehen(
  onAblegen: (id: string, projektId: string) => void,
) {
  const [gezogen, setGezogen] = useState<GezogenesGespraech | null>(null);
  const beenden = useRef<(() => void) | null>(null);
  const ablegen = useRef(onAblegen);
  ablegen.current = onAblegen;
  useEffect(() => () => beenden.current?.(), []);

  const beginnen = useCallback(
    (item: { id: string; title: string }, start: React.PointerEvent) => {
      if (start.button !== 0 || start.pointerType === "touch") return;
      beenden.current?.();
      const { pointerId, clientX, clientY } = start;
      // Eingefangen kommt das Loslassen auch außerhalb des Fensters an (Codex 1338).
      const griff = start.currentTarget as HTMLElement;
      let zeiger = { x: clientX, y: clientY };
      let zieht = false;
      let abgebrochen = false;
      let bild = 0;

      const zeigen = () =>
        setGezogen({
          id: item.id,
          titel: item.title,
          ...zeiger,
          ziel: zielUnter(zeiger.x, zeiger.y),
        });
      const rollen = () => {
        const liste = document.querySelector<HTMLElement>(
          "[data-verlauf-scroll]",
        );
        const r = liste?.getBoundingClientRect();
        if (liste && r && zeiger.x >= r.left && zeiger.x <= r.right) {
          const schritt =
            zeiger.y < r.top + RAND ? -8 : zeiger.y > r.bottom - RAND ? 8 : 0;
          const vorher = liste.scrollTop;
          liste.scrollTop += schritt;
          if (liste.scrollTop !== vorher) zeigen();
        }
        bild = window.requestAnimationFrame(rollen);
      };
      const bildAus = () => {
        window.cancelAnimationFrame(bild);
        document.body.style.userSelect = "";
        setGezogen(null);
      };
      const bewegen = (e: PointerEvent) => {
        if (e.pointerId !== pointerId || abgebrochen) return;
        zeiger = { x: e.clientX, y: e.clientY };
        if (!zieht) {
          if (Math.hypot(e.clientX - clientX, e.clientY - clientY) < SCHWELLE)
            return;
          zieht = true;
          try {
            griff.setPointerCapture(pointerId);
          } catch {
            // Zeiger schon weg: das folgende pointercancel/blur beendet.
          }
          griff.addEventListener("lostpointercapture", verloren);
          document.body.style.userSelect = "none";
          bild = window.requestAnimationFrame(rollen);
        }
        zeigen();
      };
      const loslassen = (e: PointerEvent) => {
        if (e.pointerId !== pointerId) return;
        const ziel =
          zieht && !abgebrochen ? zielUnter(e.clientX, e.clientY) : null;
        if (zieht) klickSchlucken();
        ende();
        if (ziel) ablegen.current(item.id, ziel);
      };
      // Fang verloren ohne Loslassen (Fenster verliert den Zeiger, Element verschwindet): abbrechen,
      // nichts ablegen. Nach einem echten Loslassen ist der Hörer schon entfernt.
      const verloren = (e: PointerEvent) => {
        if (e.pointerId !== pointerId) return;
        if (zieht && !abgebrochen) klickSchlucken();
        ende();
      };
      const taste = (e: KeyboardEvent) => {
        if (e.key !== "Escape" || !zieht || abgebrochen) return;
        e.preventDefault();
        e.stopImmediatePropagation();
        // Weiter auf das Loslassen warten, damit daraus kein Klick wird.
        abgebrochen = true;
        bildAus();
      };
      const ende = () => {
        window.removeEventListener("pointermove", bewegen);
        window.removeEventListener("pointerup", loslassen);
        window.removeEventListener("pointercancel", ende);
        window.removeEventListener("blur", ende);
        window.removeEventListener("keydown", taste, true);
        griff.removeEventListener("lostpointercapture", verloren);
        if (griff.hasPointerCapture?.(pointerId)) {
          try {
            griff.releasePointerCapture(pointerId);
          } catch {
            // schon freigegeben
          }
        }
        beenden.current = null;
        bildAus();
      };
      window.addEventListener("pointermove", bewegen);
      window.addEventListener("pointerup", loslassen);
      window.addEventListener("pointercancel", ende);
      window.addEventListener("blur", ende);
      window.addEventListener("keydown", taste, true);
      beenden.current = ende;
    },
    [],
  );

  return { gezogen, beginnen };
}

/** Der Titel am Zeiger, solange gezogen wird. */
export const ZiehBild: React.FC<{ gezogen: GezogenesGespraech | null }> = ({
  gezogen,
}) =>
  gezogen ? (
    <div
      aria-hidden="true"
      data-testid="gespraech-ziehen"
      className="fixed z-[60] max-w-[240px] truncate rounded-md border border-logo-primary bg-background px-3 py-2 text-sm text-text shadow-xl pointer-events-none"
      style={{ left: gezogen.x + 12, top: gezogen.y + 8 }}
    >
      {gezogen.titel}
    </div>
  ) : null;
