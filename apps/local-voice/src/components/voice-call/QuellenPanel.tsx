import React, { useEffect, useId, useRef } from "react";
import { useTranslation } from "react-i18next";
import { X } from "lucide-react";
import { useVoiceCallStore } from "@/stores/voiceCallStore";
import { ProjektePage } from "../projekte/ProjektePage";
import { useProjekteStand } from "../projekte/useProjekte";
import "../projekte/projektbereich.css";

/**
 * Seitenpanel „Quellen“ im laufenden Projektgespräch (lva#826 R2, lva#1242 X6): dieselbe Quellenliste
 * wie in der Startansicht des Projekts (Schalter „Als Kontext“, Hinzufügen, Entfernen), ohne das
 * Gespräch zu verlassen. Schmal liegt es als Schublade über dem Gespräch.
 */
export const QuellenPanel: React.FC<{
  id: string;
  projektId: string;
  /** Das offene Gespräch: je Gespräch lädt das Panel den Stand neu (Codex 1338). */
  gespraechId: string | null;
  schublade: boolean;
  onClose: () => void;
}> = ({ id, projektId, gespraechId, schublade, onClose }) => {
  const { t } = useTranslation();
  const titelId = useId();
  const stand = useProjekteStand();
  const gesehen = useVoiceCallStore((s) => s.projektStandGesehen);
  const zu = useRef<HTMLButtonElement>(null);
  const projekt = stand.projekte.find((p) => p.id === projektId);

  const ausstehend = useVoiceCallStore((s) => s.setQuellenAusstehend);

  useEffect(() => {
    zu.current?.focus();
  }, []);

  // Wechselt das Gespräch (auch im selben Raum), gilt der angezeigte Stand nicht mehr: bis die Liste
  // neu geladen ist, wartet der Versand. Schließen hebt die Sperre auf (dann zeigt nichts einen Stand).
  useEffect(() => {
    ausstehend(true);
    return () => ausstehend(false);
  }, [ausstehend, projektId, gespraechId]);

  return (
    <>
      {schublade && (
        <button
          type="button"
          tabIndex={-1}
          aria-hidden="true"
          className="absolute inset-0 z-20 bg-black/40 cursor-default"
          onClick={onClose}
        />
      )}
      <aside
        id={id}
        data-testid="projekt-quellen-panel"
        role={schublade ? "dialog" : undefined}
        aria-modal={schublade ? true : undefined}
        aria-labelledby={titelId}
        className={`pr-panel ${schublade ? "pr-panel--schublade" : ""}`}
        onKeyDown={(e) => {
          // Dialoge und Menüs hängen per Portal außerhalb: ihr Esc gehört ihnen.
          if (e.key !== "Escape" || e.defaultPrevented) return;
          if (!e.currentTarget.contains(e.target as Node)) return;
          e.preventDefault();
          onClose();
        }}
      >
        <header className="pr-panel__kopf">
          <div className="pr-panel__titel">
            <h2 id={titelId}>{t("projektRaum.quellen")}</h2>
            <span>{projekt?.title ?? ""}</span>
          </div>
          <button
            ref={zu}
            type="button"
            className="pb-ib"
            data-testid="projekt-quellen-zu"
            aria-label={t("projektRaum.panel.schliessen")}
            title={t("projektRaum.panel.schliessen")}
            onClick={onClose}
          >
            <X width={18} height={18} aria-hidden="true" />
          </button>
        </header>
        <div className="pr-panel__inhalt">
          <ProjektePage
            key={`${projektId}:${gespraechId ?? ""}`}
            raum={projektId}
            onStand={gesehen}
          />
        </div>
      </aside>
    </>
  );
};
