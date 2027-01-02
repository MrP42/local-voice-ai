import React from "react";
import { useTranslation } from "react-i18next";
import { ProgressBar } from "@fluentui/react-components";
import type { LlmConnection } from "@/bindings";
import {
  gueltigeFenster,
  istErschoepft,
  prozentGanz,
  zeitText,
  type AboFenster,
} from "@/lib/llm/aboNutzung";
import { useAboNutzung, type AboStand } from "./useAboNutzung";

const FensterZeile: React.FC<{ fenster: AboFenster; jetzt: number }> = ({
  fenster,
  jetzt,
}) => {
  const { t, i18n } = useTranslation();
  const voll = istErschoepft(fenster);
  const prozent = prozentGanz(fenster);
  // Der Kern meldet das Modell nicht immer mit Namen.
  const ohneName = fenster.art === "woche_modell" && !fenster.fuer;
  const name = t(
    `aboNutzung.fenster.${fenster.art}${ohneName ? "_ohne_name" : ""}`,
    { modell: fenster.fuer ?? "" },
  );
  return (
    <div className="flex flex-col gap-1" data-abo-fenster={fenster.art}>
      <div className="flex items-baseline justify-between gap-3 text-xs">
        <span className="min-w-0 truncate">{name}</span>
        <span
          className={`shrink-0 font-semibold ${voll ? "text-red-700 dark:text-red-300" : ""}`}
        >
          {voll
            ? t("aboNutzung.erreicht")
            : t("aboNutzung.prozent", { prozent })}
        </span>
      </div>
      <ProgressBar
        value={Math.min(prozent, 100) / 100}
        color={voll ? "error" : prozent >= 80 ? "warning" : "brand"}
        aria-label={name}
      />
      {fenster.zurueck_um !== null && (
        <span className="text-xs text-text-muted">
          {t("aboNutzung.zurueck", {
            zeit: zeitText(fenster.zurueck_um, jetzt, i18n.language),
          })}
        </span>
      )}
    </div>
  );
};

const Abo: React.FC<{ stand: AboStand; jetzt: number; laedt: boolean }> = ({
  stand: { connection, nutzung },
  jetzt,
  laedt,
}) => {
  const { t, i18n } = useTranslation();
  const fenster = gueltigeFenster(nutzung, jetzt);
  const leer = fenster.length === 0;
  const status =
    leer && nutzung.status === "ok" ? "nicht_verfuegbar" : nutzung.status;
  // Ohne Zeitpunkt des Zurücksetzens sagt nur der Messzeitpunkt, wie alt der Wert ist.
  const ohneEnde = fenster.some((f) => f.zurueck_um === null);
  const text =
    leer && laedt
      ? "laedt"
      : status !== "ok"
        ? `status.${status}`
        : ohneEnde
          ? "stand"
          : null;
  return (
    <div className="flex flex-col gap-1.5" data-abo={connection.id}>
      <span className="text-xs font-semibold">{connection.label}</span>
      {fenster.map((f) => (
        <FensterZeile
          key={`${f.art}:${f.fuer ?? ""}:${f.dauer_min ?? ""}`}
          fenster={f}
          jetzt={jetzt}
        />
      ))}
      {text && (
        <span className="text-xs text-text-muted">
          {t(`aboNutzung.${text}`, {
            zeit: zeitText(nutzung.stand, jetzt, i18n.language),
          })}
        </span>
      )}
    </div>
  );
};

/** Genutzter Anteil je Abo mit Zeitpunkt des Zurücksetzens; ohne Meldung des Kerns nichts. */
export const AboNutzungAnzeige: React.FC<{
  connections: LlmConnection[];
  aktiv?: boolean;
  frisch?: boolean;
  className?: string;
}> = ({ connections, aktiv = true, frisch = false, className = "" }) => {
  const { t } = useTranslation();
  const { staende, laedt, jetzt } = useAboNutzung(connections, aktiv, frisch);
  if (staende.length === 0 && !laedt) return null;
  return (
    <section
      aria-label={t("aboNutzung.titel")}
      aria-busy={laedt}
      data-testid="abo-nutzung"
      className={`flex flex-col gap-2.5 ${className}`}
    >
      {staende.length === 0 ? (
        <span className="text-xs text-text-muted">{t("aboNutzung.laedt")}</span>
      ) : (
        staende.map((s) => (
          <Abo key={s.connection.id} stand={s} jetzt={jetzt} laedt={laedt} />
        ))
      )}
    </section>
  );
};
