import React, { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  Menu,
  MenuDivider,
  MenuGroup,
  MenuGroupHeader,
  MenuItem,
  MenuItemRadio,
  MenuItemSwitch,
  MenuList,
  MenuPopover,
  MenuTrigger,
  makeStyles,
} from "@fluentui/react-components";
import { ChevronDown, Settings, Zap } from "lucide-react";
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
import { modellgruppen, waehlbareModelle } from "@/lib/llm/modellReihenfolge";
import { useVoiceCallStore } from "@/stores/voiceCallStore";
import { AboNutzungAnzeige } from "../llm/AboNutzungAnzeige";
import { useSchnellmodus } from "../llm/useSchnellmodus";

const useStyles = makeStyles({
  // Die Höhe endet am Fensterrand (`maxHeight` am Element); gerollt wird die Liste, die Nutzung
  // darunter bleibt stehen. In sehr niedrigen Fenstern rollt das ganze Menü. Nicht `autoSize`: Das
  // misst bei jeder Änderung neu und setzt dabei die Rollposition zurück.
  popover: {
    display: "flex",
    flexDirection: "column",
    boxSizing: "border-box",
    width: "300px",
    maxWidth: "calc(100vw - 16px)",
    overflowY: "auto",
  },
  // Die Trennlinien von Fluent ragen seitlich 5 px hinaus, ohne `hidden` steht unten ein Rollbalken.
  liste: {
    minHeight: "160px",
    flexShrink: 1,
    overflowX: "hidden",
    overflowY: "auto",
  },
});

const isCli = (c: LlmConnection) =>
  c.kind === "claude_cli" || c.kind === "codex_cli";

/**
 * Modellauswahl im Chatfeld („Claude Opus 5.5 Mittel ⌄“ wie bei ChatGPT). Sie liest und schreibt
 * die Funktionseinstellung `voice_speaker` („Modelle je Funktion“, `function_models`), also genau
 * das, was auch die Einstellungen zeigen. Ohne eigene Wahl gilt das Standardmodell der Fußleiste;
 * dieses bleibt unberührt. Modelle und Effort-Stufen stammen aus denselben Einstellungen und
 * Befehlen wie dort. Die Liste ist nach Anbieter gruppiert, passt sich der Fensterhöhe an und zeigt
 * darunter die Nutzung der Abos.
 */
export const ModelPicker: React.FC = () => {
  const { t } = useTranslation();
  const styles = useStyles();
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
  const [open, setOpen] = useState(false);
  const knopf = useRef<HTMLButtonElement>(null);
  /** Unterkante des Knopfs beim Öffnen: Darunter liegt der Platz für das Menü. */
  const [unten, setUnten] = useState(0);
  const nurLokal = useVoiceCallStore(
    (s) => s.config.orchestration.souveraenitaet === "nur_lokal",
  );

  const selectable = useMemo(
    () => waehlbareModelle(connections, models),
    [connections, models],
  );
  const gruppen = useMemo(() => modellgruppen(selectable), [selectable]);
  const speakerId = speakerModelId({
    function_models: functionModels,
    llm_active_model_id: activeId,
    llm_models: models,
    llm_connections: connections,
  });
  const active = selectable.find((s) => s.model.id === speakerId) ?? null;
  const schnell = useSchnellmodus(active?.model);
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
  const activeEffort = !active
    ? null
    : !isCli(active.connection)
      ? null
      : entry?.model_id === active.model.id && entry.effort
        ? entry.effort
        : active.model.effort || defaultEffort;
  const setSpeaker = (modelId: string, effort: string | null) =>
    void commands
      .llmSetFunctionModel(VOICE_SPEAKER, modelId, effort)
      .then(() => refreshSettings())
      .catch(() => undefined);
  const choose = (id: string) => setSpeaker(id, null);
  const chooseEffort = (effort: string) => {
    if (active) setSpeaker(active.model.id, effort);
  };

  const name = active
    ? modelLabel(active.model.remote_id, active.model.label)
    : t("voiceCall.model.none");

  return (
    <Menu
      open={open}
      onOpenChange={(_e, data) => {
        if (data.open)
          setUnten(knopf.current?.getBoundingClientRect().bottom ?? 0);
        setOpen(data.open);
      }}
      checkedValues={{
        model: activeModelId ? [activeModelId] : [],
        effort: activeEffort ? [activeEffort] : [],
        fast: schnell.an ? ["on"] : [],
      }}
      onCheckedValueChange={(_e, data) => {
        if (data.name === "fast") {
          schnell.setzen(data.checkedItems.length > 0);
          return;
        }
        const [value] = data.checkedItems;
        if (!value) return;
        if (data.name === "model") choose(value);
        else chooseEffort(value);
      }}
    >
      <MenuTrigger disableButtonEnhancement>
        <button
          ref={knopf}
          type="button"
          data-testid="model-picker"
          aria-label={t("voiceCall.model.aria", {
            model: name,
            effort: activeEffort ? effortText(activeEffort) : "",
          })}
          title={t("voiceCall.model.title")}
          className="inline-flex items-center gap-1 h-8 min-w-8 max-sm:h-[44px] max-sm:min-w-[44px] w-14 grow-[999] max-w-max rounded-full px-2 text-xs cursor-pointer hover:bg-mid-gray/15 border border-transparent focus-visible:border-logo-primary"
        >
          <span className="truncate font-semibold text-text/90">{name}</span>
          {schnell.an && (
            <Zap
              className="w-3 h-3 shrink-0"
              fill="currentColor"
              aria-label={t("settings.llm.model.fast")}
            />
          )}
          {activeEffort && (
            <span className="shrink-0 capitalize text-text-muted max-sm:hidden">
              {effortText(activeEffort)}
            </span>
          )}
          <ChevronDown
            className="w-3 h-3 shrink-0 text-text-muted"
            aria-hidden="true"
          />
        </button>
      </MenuTrigger>
      <MenuPopover
        className={styles.popover}
        style={{ maxHeight: `calc(100vh - ${Math.ceil(unten) + 8}px)` }}
        data-testid="model-menu"
      >
        <MenuList className={styles.liste}>
          {gruppen.length === 0 && (
            <MenuItem disabled>{t("voiceCall.model.none")}</MenuItem>
          )}
          {gruppen.map(({ connection, models: eintraege }) => (
            <MenuGroup key={connection.id}>
              <MenuGroupHeader>{connection.label}</MenuGroupHeader>
              {eintraege.map((model) => (
                <MenuItemRadio key={model.id} name="model" value={model.id}>
                  {modelLabel(model.remote_id, model.label)}
                </MenuItemRadio>
              ))}
            </MenuGroup>
          ))}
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
          {schnell.angeboten && (
            <>
              <MenuDivider />
              <MenuItemSwitch
                name="fast"
                value="on"
                persistOnClick
                icon={<Zap size={16} aria-hidden="true" />}
                subText={t("settings.llm.model.fastHint")}
              >
                {t("settings.llm.model.fast")}
              </MenuItemSwitch>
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
        <AboNutzungAnzeige
          connections={connections}
          aktiv={open && !nurLokal}
          className="shrink-0 border-t border-mid-gray/30 px-2.5 pb-1.5 pt-2.5"
        />
      </MenuPopover>
    </Menu>
  );
};
