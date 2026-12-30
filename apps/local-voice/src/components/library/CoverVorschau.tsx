import React, { useEffect, useState } from "react";
import { Globe } from "lucide-react";
import { netzprofilJetzt, useNetzprofil } from "@/hooks/useNetzprofil";
import { commands } from "@/bindings";
import {
  istVorschau,
  sperreAus,
  type Sperre,
} from "@/lib/library/coverPreview";

/**
 * Vorschau eines Open-Library-Covers. Das Bild lädt der Kern geprüft und
 * liefert es als Daten; die Oberfläche lädt nie selbst aus dem Netz
 * (lva#1384). Solange nichts da ist, bei Sperre und bei jedem Fehler steht ein
 * Platzhalter. Ist das Profil unbekannt oder „Nur lokal“, wird nicht gefragt.
 */
export const CoverVorschau: React.FC<{
  coverId: number | null;
  /** Bibliothekseintrag; ohne Eintrag `null`. */
  bookId: string | null;
  className?: string;
  placeholderClassName?: string;
  placeholderStyle?: React.CSSProperties;
  testId: string;
  /** Der Kern hat den Abruf gesperrt. */
  onSperre?(sperre: Sperre): void;
}> = ({
  coverId,
  bookId,
  className,
  placeholderClassName,
  placeholderStyle,
  testId,
  onSperre,
}) => {
  const profil = useNetzprofil();
  const frei = profil !== undefined && profil !== "local_only";
  const [bild, setBild] = useState<string | null>(null);

  useEffect(() => {
    setBild(null);
    if (!frei || coverId == null) return;
    let gilt = true;
    const vorher = netzprofilJetzt();
    if (vorher === undefined || vorher === "local_only") return;
    void commands
      .libraryCoverPreview(coverId, bookId)
      .then((r) => {
        // Abgebaut, oder das Regelwerk hat sich seit dem Abruf geändert
        // (auch vor dem nächsten Zeichnen): verwerfen.
        if (!gilt || netzprofilJetzt() !== vorher) return;
        if (r.status === "ok") {
          if (istVorschau(r.data)) setBild(r.data);
          return;
        }
        const sperre = sperreAus(r.error);
        if (sperre) onSperre?.(sperre);
      })
      .catch(() => undefined);
    // Profilwechsel, anderes Cover oder Abbau: späte Antworten verwerfen.
    return () => {
      gilt = false;
    };
  }, [coverId, bookId, profil]);

  if (bild && frei)
    return (
      <img
        src={bild}
        alt=""
        draggable={false}
        className={className}
        data-testid={`${testId}-image`}
        onError={() => setBild(null)}
      />
    );
  return (
    <span
      className={placeholderClassName}
      style={placeholderStyle}
      data-testid={`${testId}-placeholder`}
      aria-hidden="true"
    >
      {!placeholderStyle && <Globe size={24} />}
    </span>
  );
};
