import React, { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  Menu,
  MenuDivider,
  MenuGroup,
  MenuGroupHeader,
  MenuItem,
  MenuItemRadio,
  MenuList,
  MenuPopover,
  MenuTrigger,
} from "@fluentui/react-components";
import { AlertTriangle, ChevronDown, Settings } from "lucide-react";
import {
  commands,
  type FunctionModel,
  type LlmConnection,
  type LlmModelConfig,
} from "@/bindings";
import { VOICE_SPEAKER, speakerModelId } from "./orchestration";
import { useSettings } from "@/hooks/useSettings";
import { modelLabel } from "@/lib/modelNames";
import { openSettingsTab } from "@/lib/openSettingsTab";
import {
  useKontextProjekt,
  useRaumModell,
  useRaumModellStore,
} from "@/lib/raumModell";

const isCli = (c: LlmConnection) =>
  c.kind === "claude_cli" || c.kind === "codex_cli";

/** Menüwert „Standard der App“ im Raum (keine Modellkennung). */
const STANDARD = "__standard__";

const NichtZulaessig: React.FC = () => {
  const { t } = useTranslation();
  return (
    <span className="whitespace-nowrap">
      {t("projektRaum.modell.nichtZulaessig")}
    </span>
  );
};

/**
 * Modellauswahl im Chatfeld („Claude Opus 5.5 Mittel ⌄“ wie bei ChatGPT). Sie liest und schreibt
 * die Funktionseinstellung `voice_speaker` („Modelle je Funktion“, `function_models`), also genau
 * das, was auch die Einstellungen zeigen. Ohne eigene Wahl gilt das Standardmodell der Fußleiste;
 * dieses bleibt unberührt. Modelle und Effort-Stufen stammen aus denselben Einstellungen und
 * Befehlen wie dort.
 *
 * Im Projekt (Raum oder Projektgespräch, lva#1242 X3) gilt und schreibt dieselbe Stelle die Wahl des
 * Raums; die App-weite Einstellung bleibt unberührt. Was nicht zulässig ist, steht gesperrt da.
 */
export const ModelPicker: React.FC = () => {
  const { t } = useTranslation();
  const { getSetting, refreshSettings } = useSettings();
  const connections = (getSetting("llm_connections") ?? []) as LlmConnection[];
  const models = (getSetting("llm_models") ?? []) as LlmModelConfig[];
  const activeId = (getSetting("llm_active_model_id") ?? null) as string | null;
  const functionModels = (getSetting("function_models") ?? {}) as Partial<
    Record<string, FunctionModel>
  >;
  const entry = functionModels[VOICE_SPEAKER];
  const defaultEffort = (getSetting("llm_default_effort") ??
    "medium") as string;
  const [efforts, setEfforts] = useState<string[]>([]);

  const selectable = useMemo(() => {
    const on = new Map(
      connections.filter((c) => c.enabled !== false).map((c) => [c.id, c]),
    );
    return models
      .filter((m) => m.enabled !== false && on.has(m.connection_id))
      .map((model) => ({ model, connection: on.get(model.connection_id)! }));
  }, [connections, models]);
  const raumId = useKontextProjekt();
  const sicht = useRaumModell(raumId)?.sicht ?? null;
  const setzeRaum = useRaumModellStore((s) => s.setzen);
  const imRaum = raumId !== null;
  const global = speakerModelId({
    function_models: functionModels,
    llm_active_model_id: activeId,
    llm_models: models,
    llm_connections: connections,
  });
  const speakerId = imRaum ? (sicht?.wirksam ?? null) : global;
  const gesperrt = new Set(
    (imRaum && sicht ? sicht.modelle : [])
      .filter((m) => m.grund)
      .map((m) => m.id),
  );
  const unzulaessig = imRaum && sicht !== null && !sicht.zulaessig;
  // Haken im Raum: seine eigene Wahl, sonst „Standard der App“.
  const gewaehlt = !imRaum
    ? null
    : sicht?.zustand === "raum"
      ? (sicht.gewaehlt ?? STANDARD)
      : sicht?.zustand === "standard"
        ? STANDARD
        : null;
  const active = selectable.find((s) => s.model.id === speakerId) ?? null;
  const activeModelId = active?.model.id;
  const activeConnectionId = active?.model.connection_id;
  const activeRemoteId = active?.model.remote_id;

  useEffect(() => {
    if (!activeConnectionId || !activeRemoteId) {
      setEfforts([]);
      return;
    }
    let cancelled = false;
    commands
      .llmModelEfforts(activeConnectionId, activeRemoteId)
      .then((list) => {
        if (!cancelled) setEfforts(Array.isArray(list) ? list : []);
      })
      .catch(() => {
        if (!cancelled) setEfforts([]);
      });
    return () => {
      cancelled = true;
    };
  }, [activeModelId, activeConnectionId, activeRemoteId]);

  const effortText = (e: string) =>
    t(`settings.llm.effortLevels.${e}`, { defaultValue: e });
  const raumEffort = imRaum && sicht?.zustand === "raum" ? sicht.effort : null;
  const activeEffort = !active
    ? null
    : !isCli(active.connection)
      ? null
      : raumEffort
        ? raumEffort
        : entry?.model_id === active.model.id && entry.effort
          ? entry.effort
          : active.model.effort || defaultEffort;
  const setSpeaker = (modelId: string, effort: string | null) => {
    if (raumId) {
      void setzeRaum(raumId, modelId, effort);
      return;
    }
    void commands
      .llmSetFunctionModel(VOICE_SPEAKER, modelId, effort)
      .then(() => refreshSettings())
      .catch(() => undefined);
  };
  const choose = (id: string) => {
    if (raumId && id === STANDARD) void setzeRaum(raumId, null, null);
    else setSpeaker(id, null);
  };
  const chooseEffort = (effort: string) => {
    if (active) setSpeaker(active.model.id, effort);
  };

  const name = active
    ? modelLabel(active.model.remote_id, active.model.label)
    : imRaum && (sicht?.zustand === "unlesbar" || sicht?.zustand === "fehlt")
      ? t("projektRaum.modell.waehlen")
      : t("voiceCall.model.none");
  const standardModell = selectable.find((s) => s.model.id === sicht?.standard);

  return (
    <Menu
      checkedValues={{
        model: imRaum
          ? gewaehlt
            ? [gewaehlt]
            : []
          : activeModelId
            ? [activeModelId]
            : [],
        effort: activeEffort ? [activeEffort] : [],
      }}
      onCheckedValueChange={(_e, data) => {
        const [value] = data.checkedItems;
        if (!value) return;
        if (data.name === "model") choose(value);
        else chooseEffort(value);
      }}
    >
      <MenuTrigger disableButtonEnhancement>
        <button
          type="button"
          data-testid="model-picker"
          data-raum={raumId ?? undefined}
          disabled={imRaum && sicht === null}
          aria-label={[
            t(imRaum ? "projektRaum.modell.aria" : "voiceCall.model.aria", {
              model: name,
              effort: activeEffort ? effortText(activeEffort) : "",
            }),
            unzulaessig ? t("projektRaum.modell.titel.unzulaessig") : "",
          ]
            .filter(Boolean)
            .join(". ")}
          title={
            unzulaessig
              ? t("projektRaum.modell.titel.unzulaessig")
              : t(
                  imRaum
                    ? "projektRaum.modell.titel.wahl"
                    : "voiceCall.model.title",
                )
          }
          className="inline-flex items-center gap-1 h-8 min-w-8 max-sm:h-[44px] max-sm:min-w-[44px] max-w-full rounded-full px-2 text-xs cursor-pointer hover:bg-mid-gray/15 border border-transparent focus-visible:border-logo-primary"
        >
          {unzulaessig && (
            <AlertTriangle
              className="w-3.5 h-3.5 shrink-0 text-yellow-600"
              aria-hidden="true"
              data-testid="model-picker-warnung"
            />
          )}
          <span className="truncate font-semibold text-text/90">{name}</span>
          {activeEffort && (
            <span className="shrink-0 capitalize text-text-muted max-sm:hidden">
              {effortText(activeEffort)}
            </span>
          )}
          {/* Schmal ersetzt die Warnung den Pfeil, damit der Name Platz behält. */}
          <ChevronDown
            className={`w-3 h-3 shrink-0 text-text-muted ${
              unzulaessig ? "max-sm:hidden" : ""
            }`}
            aria-hidden="true"
          />
        </button>
      </MenuTrigger>
      <MenuPopover>
        <MenuList>
          <MenuGroup>
            <MenuGroupHeader>
              {t(
                imRaum ? "projektRaum.modell.gruppe" : "voiceCall.model.models",
              )}
            </MenuGroupHeader>
            {selectable.length === 0 && (
              <MenuItem disabled>{t("voiceCall.model.none")}</MenuItem>
            )}
            {imRaum && (
              <MenuItemRadio
                name="model"
                value={STANDARD}
                data-testid="model-standard"
                secondaryContent={
                  sicht?.standard && gesperrt.has(sicht.standard) ? (
                    <NichtZulaessig />
                  ) : undefined
                }
              >
                {standardModell
                  ? t("projektRaum.modell.standard", {
                      name: modelLabel(
                        standardModell.model.remote_id,
                        standardModell.model.label,
                      ),
                    })
                  : t("projektRaum.modell.standardOhne")}
              </MenuItemRadio>
            )}
            {selectable.map(({ model }) => (
              <MenuItemRadio
                key={model.id}
                name="model"
                value={model.id}
                data-testid="model-option"
                data-model={model.id}
                disabled={gesperrt.has(model.id)}
                secondaryContent={
                  gesperrt.has(model.id) ? <NichtZulaessig /> : undefined
                }
              >
                {modelLabel(model.remote_id, model.label)}
              </MenuItemRadio>
            ))}
          </MenuGroup>
          {efforts.length > 0 && (
            <>
              <MenuDivider />
              <MenuGroup>
                <MenuGroupHeader>{t("voiceCall.model.effort")}</MenuGroupHeader>
                {efforts.map((e) => (
                  <MenuItemRadio key={e} name="effort" value={e}>
                    {effortText(e)}
                  </MenuItemRadio>
                ))}
              </MenuGroup>
            </>
          )}
          <MenuDivider />
          <MenuItem
            icon={<Settings size={16} aria-hidden="true" />}
            onClick={() => openSettingsTab("models", "connections")}
          >
            {t("voiceCall.model.allSettings")}
          </MenuItem>
        </MenuList>
      </MenuPopover>
    </Menu>
  );
};
