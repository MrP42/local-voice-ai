import React, { useState } from "react";
import { useTranslation } from "react-i18next";
import {
  Button,
  MessageBar,
  MessageBarActions,
  MessageBarBody,
  MessageBarTitle,
} from "@fluentui/react-components";
import type {
  LlmConnection,
  LlmModelConfig,
  RaumModellSicht,
} from "@/bindings";
import { useSettings } from "@/hooks/useSettings";
import { modelLabel } from "@/lib/modelNames";
import { openSettingsTab } from "@/lib/openSettingsTab";
import { fehlerText, klassenName } from "@/lib/projekte";
import { useRaumModell, useRaumModellStore } from "@/lib/raumModell";

/** So viele zulässige Modelle stehen direkt im Hinweis; alle weiteren in der Modellwahl oben. */
const MAX_VORSCHLAEGE = 3;

/**
 * Sichtbarer Hinweis zur Modellwahl eines Raums (lva#1242 X3): das Modell ist für die Schutzklasse des
 * Raums nicht zulässig, nicht mehr vorhanden oder die gespeicherte Wahl nicht lesbar. Nichts wird still
 * ersetzt: vorgeschlagen werden lokale Modelle, gewählt wird nur auf Knopfdruck. Ohne eigene Wahl
 * steht hier auch die Bestätigung, bevor der Raum an ein Cloud-Modell sendet.
 */
export const RaumModellHinweis: React.FC<{
  projektId: string;
  /** Randlos über die ganze Breite (Gespräch) statt als Karte (Raum). */
  randlos?: boolean;
}> = ({ projektId, randlos = false }) => {
  const shape = randlos ? "square" : "rounded";
  const { t } = useTranslation();
  const { getSetting } = useSettings();
  const stand = useRaumModell(projektId);
  const setzen = useRaumModellStore((s) => s.setzen);
  const [busy, setBusy] = useState(false);
  const modelle = (getSetting("llm_models") ?? []) as LlmModelConfig[];
  const verbindungen = (getSetting("llm_connections") ?? []) as LlmConnection[];
  const anbieter = (id: string | null) => {
    const m = modelle.find((x) => x.id === id);
    return verbindungen.find((c) => c.id === m?.connection_id)?.label ?? "";
  };
  const name = (id: string | null) => {
    const m = modelle.find((x) => x.id === id);
    return m ? modelLabel(m.remote_id, m.label) : null;
  };
  if (!stand) return null;
  const { sicht, fehler } = stand;

  const waehlen = async (modell: string | null) => {
    setBusy(true);
    try {
      await setzen(projektId, modell, null);
    } finally {
      setBusy(false);
    }
  };

  const meldung = fehler && (
    <MessageBar
      intent="error"
      layout="multiline"
      shape={shape}
      data-testid="raum-modell-fehler"
    >
      <MessageBarBody>
        <MessageBarTitle>{t("projektRaum.modell.fehlerTitel")}</MessageBarTitle>
        {fehlerText(fehler, t)}
      </MessageBarBody>
    </MessageBar>
  );
  if (!sicht)
    return meldung ? (
      <div className="flex flex-col gap-2 min-w-0">{meldung}</div>
    ) : null;

  const lage = lageVon(sicht);
  if (!lage && !meldung) return null;

  const eigenName = sicht.gewaehlt
    ? sicht.name
      ? modelLabel(sicht.name, sicht.label ?? "")
      : sicht.gewaehlt
    : "";
  const wirksamName = name(sicht.wirksam) ?? t("voiceCall.model.none");
  const vorschlaege = sicht.modelle
    .filter((m) => m.lokal && !m.grund && m.id !== sicht.wirksam && name(m.id))
    .slice(0, MAX_VORSCHLAEGE);
  const standardZulaessig =
    sicht.standard !== null &&
    sicht.modelle.some((m) => m.id === sicht.standard && !m.grund);
  // „Standard übernehmen“ hebt die gespeicherte Wahl auf. Sinnvoll, wenn es eine gibt und der
  // Standard danach gelten darf (oder die Wahl ohnehin schon ins Leere zeigt).
  const standardAnbieten =
    lage === "unlesbar" || (sicht.zustand !== "standard" && standardZulaessig);
  // Ist die eigene Wahl des Raums verschwunden oder nicht zulässig, gilt der Wortlaut aus lva#1242.
  const wahlGesperrt = lage !== null && sicht.zustand !== "standard";

  const text =
    lage === "unlesbar"
      ? t("projektRaum.modell.unlesbar")
      : lage === "bestaetigen"
        ? t("projektRaum.modell.cloudText", {
            name: wirksamName,
            anbieter: anbieter(sicht.wirksam),
          })
        : [
            wahlGesperrt
              ? `${t("projektRaum.modell.gesperrt")} ${t("projektRaum.modell.gewaehltWar", { name: eigenName })}`
              : t(`projektRaum.modell.grund.${grundSchluessel(sicht.grund)}`, {
                  modell: wirksamName,
                  klasse: klassenName(sicht.klasse, t),
                }),
            vorschlaege.length === 0 && !standardAnbieten
              ? t("projektRaum.modell.keinZulaessiges")
              : null,
          ]
            .filter(Boolean)
            .join(" ");

  return (
    <div className="flex flex-col gap-2 min-w-0">
      {lage && (
        <MessageBar
          intent="warning"
          layout="multiline"
          shape={shape}
          data-testid="raum-modell-hinweis"
          data-lage={lage}
        >
          <MessageBarBody>
            <MessageBarTitle>
              {t(`projektRaum.modell.titel.${lage}`)}
            </MessageBarTitle>
            {text}
          </MessageBarBody>
          <MessageBarActions>
            {lage === "bestaetigen" && (
              <Button
                size="small"
                disabled={busy}
                data-testid="raum-modell-bestaetigen"
                onClick={() => void waehlen(sicht.wirksam)}
              >
                {t("projektRaum.modell.cloudBestaetigen", {
                  name: wirksamName,
                })}
              </Button>
            )}
            {vorschlaege.map((m) => (
              <Button
                key={m.id}
                size="small"
                disabled={busy}
                data-testid="raum-modell-waehlen"
                data-modell={m.id}
                onClick={() => void waehlen(m.id)}
              >
                {t("projektRaum.modell.verwenden", { name: name(m.id) })}
              </Button>
            ))}
            {standardAnbieten && (
              <Button
                size="small"
                disabled={busy}
                data-testid="raum-modell-standard"
                onClick={() => void waehlen(null)}
              >
                {t("projektRaum.modell.standardUebernehmen")}
              </Button>
            )}
            {(lage === "unzulaessig" || lage === "fehlt") &&
              vorschlaege.length === 0 && (
                <Button
                  size="small"
                  data-testid="raum-modell-einrichten"
                  onClick={() => openSettingsTab("models", "connections")}
                >
                  {t("projektRaum.modell.einrichten")}
                </Button>
              )}
          </MessageBarActions>
        </MessageBar>
      )}
      {meldung}
    </div>
  );
};

type Lage = "unlesbar" | "unzulaessig" | "fehlt" | "bestaetigen";

const lageVon = (s: RaumModellSicht): Lage | null => {
  if (s.zustand === "unlesbar" || s.zustand === "fehlt") return s.zustand;
  if (!s.zulaessig) return "unzulaessig";
  return s.bestaetigen ? "bestaetigen" : null;
};

const grundSchluessel = (grund: string | null): string => {
  switch (grund) {
    case "projekt.klasse_ziel":
      return "klasse";
    case "projekt.ziel_compliance":
      return "regel";
    case "projekt.ziel_fenster":
      return "fenster";
    default:
      return "sonst";
  }
};
