import React, { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Radio, RadioGroup, Switch, useId } from "@fluentui/react-components";
import { Check, X } from "lucide-react";
import {
  useVoiceCallStore,
  type VoiceSettingsTab,
} from "@/stores/voiceCallStore";
import { Button } from "../ui/Button";
import { Select } from "../ui/Select";
import { TabList } from "../ui/TabList";
import { Textarea } from "../ui/Textarea";
import { VOICE_MANAGE, useVoiceChoice } from "../settings/tts/useVoiceChoice";
import { useServerPhase } from "../settings/meetings/ReadAloudBar";
import { TEMPO_PRESETS, TEMPOS, tempoOf } from "./tempo";
import { useActiveLlm, useSttModelName } from "./useVoiceInfo";
import { RecognitionLearning } from "./RecognitionLearning";
import {
  KNOWLEDGE_AREAS,
  GLOBAL_AREAS,
  NOTEBOOK_AREA,
  type GlobalArea,
  SOUVERAENITAET_STUFEN,
  blockedBy,
  describeModels,
  speakerModelId,
  type KnowledgeArea,
  type ModelDescription,
} from "./orchestration";
import { useKnowledgeEditor } from "./useKnowledge";
import { NotebookAccess } from "./NotebookAccess";
import {
  alleFrei,
  fokusNachFreigabe,
  schalteAllesEin,
  type Ergebnis,
  type Zugriff,
} from "./alleBereiche";
import { useSettings } from "@/hooks/useSettings";
import { SchnellmodusSchalter } from "../llm/SchnellmodusSchalter";
import { waehlbareModelle } from "@/lib/llm/modellReihenfolge";
import { useSettingsStore } from "@/stores/settingsStore";
import { useComplianceStore } from "@/stores/complianceStore";
import { commands, type LlmConnection, type LlmModelConfig } from "@/bindings";

/** Auswahlwert für „das erste lokale Modell“. */
const SOFORT_AUTO = "auto";

/** Auswahlwert für „kein Denker“ (die Auswahl kennt keinen leeren Wert). */
const DENKER_OFF = "off";

const TAB_IDS: VoiceSettingsTab[] = [
  "talk",
  "voice",
  "recognition",
  "knowledge",
  "models",
];

const Field: React.FC<{
  label: string;
  hint?: string;
  /** Kennung für den Hinweis (damit ein Feld ihn mit `aria-describedby` binden kann). */
  hintId?: string;
  children: React.ReactNode;
}> = ({ label, hint, hintId, children }) => (
  <div className="flex flex-col gap-1">
    <span className="text-[13px] font-semibold">{label}</span>
    {children}
    {hint && (
      <span id={hintId} className="text-xs text-text-muted">
        {hint}
      </span>
    )}
  </div>
);

export const VoiceTempoPicker: React.FC = () => {
  const { t } = useTranslation();
  const turn = useVoiceCallStore((s) => s.config.turn);
  const setConfig = useVoiceCallStore((s) => s.setConfig);
  const current = tempoOf(turn);
  return (
    <div
      role="radiogroup"
      aria-label={t("voiceCall.settings.tempo")}
      className="flex flex-wrap gap-1.5"
    >
      {TEMPOS.map((k) => (
        <Button
          key={k}
          size="sm"
          variant={current === k ? "primary" : "secondary"}
          role="radio"
          aria-checked={current === k}
          type="button"
          onClick={() =>
            setConfig((c) => ({
              ...c,
              turn: { ...c.turn, ...TEMPO_PRESETS[k] },
            }))
          }
        >
          {t(`voiceCall.tempo.${k}`)}
        </Button>
      ))}
      <Button
        size="sm"
        variant={current === "custom" ? "primary" : "secondary"}
        role="radio"
        aria-checked={current === "custom"}
        disabled={current !== "custom"}
        type="button"
      >
        {t("voiceCall.tempo.custom")}
      </Button>
    </div>
  );
};

/** Auswahl der Stimme: dieselbe Liste wie unter „Vorlesen“. */
export const VoicePicker: React.FC<{ className?: string }> = ({
  className,
}) => {
  const { t } = useTranslation();
  const phase = useServerPhase();
  const { options, voiceValue, applyVoiceValue, openVoiceManagement } =
    useVoiceChoice(phase);
  return (
    <Select
      className={className}
      value={voiceValue}
      options={options}
      isClearable={false}
      menuPortal
      ariaLabel={t("voiceCall.settings.voice")}
      onChange={(value) => {
        if (!value) return;
        if (value === VOICE_MANAGE) openVoiceManagement();
        else applyVoiceValue(value);
      }}
    />
  );
};

/** Die freigegebenen Modelle mit Herkunft (lokal/EU/andere), für die Wahl des Denkers. */
function useVoiceModels(): ModelDescription[] {
  const { getSetting } = useSettings();
  const byModel = useComplianceStore((s) => s.byModel);
  const refresh = useComplianceStore((s) => s.refresh);
  useEffect(() => {
    void refresh();
  }, [refresh]);
  const connections = (getSetting("llm_connections") ?? []) as LlmConnection[];
  const models = (getSetting("llm_models") ?? []) as LlmModelConfig[];
  return useMemo(
    () =>
      describeModels(
        {
          llm_connections: connections,
          llm_models: waehlbareModelle(connections, models).map((w) => w.model),
        },
        byModel,
      ),
    [connections, models, byModel],
  );
}

/** Eine Zeile des Reiters „Wissen“: Schalter mit einer Zeile Beschreibung darunter. */
const KnowledgeRow: React.FC<{
  id: string;
  label: string;
  hint: string;
  checked: boolean;
  disabled?: boolean;
  nested?: boolean;
  onChange: (checked: boolean) => void;
}> = ({ id, label, hint, checked, disabled, nested, onChange }) => (
  <div className={`flex flex-col ${nested ? "ms-6" : ""}`}>
    <Switch
      checked={checked}
      disabled={disabled}
      onChange={(_e, d) => onChange(d.checked)}
      label={label}
      aria-describedby={id}
    />
    <span id={id} className="ps-[52px] -mt-1 text-xs text-text-muted">
      {hint}
    </span>
  </div>
);

/** Reiter „Wissen“: was das Modell im Gespräch nachschlagen darf. */
const KnowledgeTab: React.FC = () => {
  const { t } = useTranslation();
  const { knowledge, save, toggle } = useKnowledgeEditor();
  const useTools = useVoiceCallStore((s) => s.config.orchestration.useTools);
  const ids = useId("knowledge");
  return (
    <>
      <p className="m-0 text-[13px]">{t("voiceCall.knowledge.intro")}</p>
      {!useTools && (
        <p
          role="note"
          className="m-0 rounded-lg border border-mid-gray/30 bg-mid-gray/10 px-3 py-2 text-xs"
        >
          {t("voiceCall.knowledge.toolsOff")}
        </p>
      )}
      {KNOWLEDGE_AREAS.map((area) => (
        <React.Fragment key={area}>
          <KnowledgeRow
            id={`${ids}-${area}`}
            label={t(`voiceCall.knowledge.areas.${area}.label`)}
            hint={t(`voiceCall.knowledge.areas.${area}.hint`)}
            checked={knowledge.areas.includes(area)}
            onChange={(on) => toggle(area, on)}
          />
          {area === "meetings" && (
            <KnowledgeRow
              id={`${ids}-transcripts`}
              nested
              label={t("voiceCall.knowledge.areas.transcripts.label")}
              hint={t("voiceCall.knowledge.areas.transcripts.hint")}
              checked={
                knowledge.transcripts && knowledge.areas.includes("meetings")
              }
              disabled={!knowledge.areas.includes("meetings")}
              onChange={(on) => save("voice_call_read_transcripts", on)}
            />
          )}
        </React.Fragment>
      ))}
      <NotebookAccess
        on={!!knowledge.notebook}
        onToggle={(on) => toggle(NOTEBOOK_AREA, on)}
      />
      <GlobalKnowledge ids={ids} toggle={toggle} />
    </>
  );
};

/**
 * Globales Wissen (lva#325): Abrufindex über Bücher, Buchnotizen und
 * KI-Dokumente sowie die freigegebenen Bereiche oben. Hauptschalter Standard
 * aus; ohne ihn wird nichts indiziert. Nur mit lokalem Sprachmodell.
 */
const GlobalKnowledge: React.FC<{
  ids: string;
  toggle: (area: GlobalArea, on: boolean) => void;
}> = ({ ids, toggle }) => {
  const { t } = useTranslation();
  const { getSetting, updateSetting } = useSettings();
  const enabled = !!getSetting("voice_global_context_enabled" as never);
  const areas = (getSetting("voice_call_knowledge") ?? []) as string[];
  const transcripts = !!getSetting("voice_call_read_transcripts");
  const llm = useActiveLlm();
  const knowledgeChanged = useVoiceCallStore((s) => s.knowledgeChanged);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<Ergebnis | null>(null);
  const [fokus, setFokus] = useState<"status" | "taste" | null>(null);
  const tasteRef = useRef<HTMLButtonElement>(null);
  const statusRef = useRef<HTMLDivElement>(null);
  const allOn = alleFrei({ enabled, areas, transcripts });
  // Inhalte gehen nur an das eingebaute lokale Modell (kein Ollama, kein Relay, kein Cloud-Modell).
  const noContent = llm.label !== null && !llm.local;
  // Die Taste wird beim Arbeiten nicht `disabled` (das nähme einer Tastatur den Fokus), nur
  // `aria-disabled`; ein zweiter Druck wird abgefangen.
  // Der Fokusauftrag wird erst gelöscht, wenn wirklich ein Element den Fokus hat. Fehlt die Taste
  // (eine andere Ansicht hat inzwischen alles freigegeben, der Konflikt-Refresh setzt `allOn`), geht
  // der Fokus auf die Statuszeile derselben Gruppe (`role="status"`, `tabIndex=-1`): sie nennt den
  // jetzt geltenden Zustand und wird so vorgelesen; die Meldung zum Konflikt steht in `role="alert"`.
  useEffect(() => {
    if (!fokus) return;
    const ziel =
      fokus === "taste"
        ? (tasteRef.current ?? statusRef.current)
        : statusRef.current;
    if (!ziel) return;
    ziel.focus();
    if (document.activeElement === ziel) setFokus(null);
  }, [fokus, allOn]);
  const enableAll = async () => {
    if (busy) return;
    const tasteHatteFokus =
      !!tasteRef.current && document.activeElement === tasteRef.current;
    setBusy(true);
    setFailed(null);
    const io: Zugriff = {
      lies: () => commands.voiceCallInhaltszugriffLesen(),
      setze: async (erwartet, enabledNew, areasNew, readTranscripts) => {
        const r = await commands.voiceCallInhaltszugriffSetzen(
          erwartet,
          enabledNew,
          areasNew,
          readTranscripts,
        );
        if (r.status === "error") throw new Error(r.error);
        return r.data;
      },
      uebernehmen: async () => {
        await useSettingsStore.getState().refreshSettings();
      },
    };
    const result = await schalteAllesEin(io);
    setFailed(result === "ein" ? null : result);
    setBusy(false);
    knowledgeChanged();
    const ziel = fokusNachFreigabe(result, tasteHatteFokus);
    if (ziel !== "keiner") setFokus(ziel);
  };
  return (
    <section
      aria-labelledby={`${ids}-global`}
      className="flex flex-col gap-2 border-t border-mid-gray/20 pt-3"
    >
      <h3 id={`${ids}-global`} className="m-0 text-[13px] font-semibold">
        {t("voiceCall.knowledge.global.title")}
      </h3>
      {allOn ? (
        <div
          ref={statusRef}
          role="status"
          tabIndex={-1}
          className="flex items-start gap-2 text-[13px] outline-none focus-visible:ring-2 focus-visible:ring-logo-primary"
        >
          <Check className="mt-0.5 h-4 w-4 shrink-0" aria-hidden="true" />
          <div className="flex flex-col">
            <span className="font-semibold">
              {t("voiceCall.knowledge.global.allOn")}
            </span>
            <span className="text-xs text-text-muted">
              {t("voiceCall.knowledge.global.allOnHint")}
            </span>
          </div>
        </div>
      ) : (
        <div className="flex flex-col items-start gap-1.5">
          <Button
            ref={tasteRef}
            type="button"
            variant="primary"
            aria-disabled={busy}
            aria-describedby={`${ids}-enable-all-hint`}
            onClick={() => void enableAll()}
          >
            {t("voiceCall.knowledge.global.enableAll")}
          </Button>
          <span
            id={`${ids}-enable-all-hint`}
            className="text-xs text-text-muted"
          >
            {t("voiceCall.knowledge.global.enableAllHint")}
          </span>
        </div>
      )}
      {failed && (
        <p role="alert" className="m-0 text-xs text-red-600 dark:text-red-400">
          {t(
            failed === "konflikt"
              ? "voiceCall.knowledge.global.enableAllConflict"
              : "voiceCall.knowledge.global.enableAllError",
          )}
        </p>
      )}
      {noContent && (
        <p
          role="note"
          className="m-0 rounded-lg border border-mid-gray/30 bg-mid-gray/10 px-3 py-2 text-xs"
        >
          {t("voiceCall.knowledge.global.localOnly", { model: llm.label })}
        </p>
      )}
      <KnowledgeRow
        id={`${ids}-global-switch`}
        label={t("voiceCall.knowledge.global.switch")}
        hint={t("voiceCall.knowledge.global.hint")}
        checked={enabled}
        disabled={busy}
        onChange={(on) =>
          void updateSetting(
            "voice_global_context_enabled" as never,
            on as never,
          )
        }
      />
      {GLOBAL_AREAS.map((area) => (
        <KnowledgeRow
          key={area}
          id={`${ids}-${area}`}
          nested
          label={t(`voiceCall.knowledge.areas.${area}.label`)}
          hint={t(`voiceCall.knowledge.areas.${area}.hint`)}
          checked={areas.includes(area)}
          disabled={!enabled || busy}
          onChange={(on) => toggle(area, on)}
        />
      ))}
    </section>
  );
};

export const SettingsPanel: React.FC = () => {
  const { t } = useTranslation();
  const config = useVoiceCallStore((s) => s.config);
  const tab = useVoiceCallStore((s) => s.settingsTab);
  const setTab = useVoiceCallStore((s) => s.setSettingsTab);
  const close = useVoiceCallStore((s) => s.closeSettings);
  const setConfig = useVoiceCallStore((s) => s.setConfig);
  const resetConfig = useVoiceCallStore((s) => s.resetConfig);
  const llm = useActiveLlm();
  const stt = useSttModelName();
  const ready = useVoiceCallStore((s) => s.ready);
  const models = useVoiceModels();
  const { getSetting } = useSettings();
  const activeId = speakerModelId({
    function_models: getSetting("function_models"),
    llm_active_model_id: getSetting("llm_active_model_id"),
    llm_models: getSetting("llm_models"),
    llm_connections: getSetting("llm_connections"),
  });
  const speaker = models.find((m) => m.id === activeId);
  const speakerBlocked =
    !!speaker && blockedBy(speaker, config.orchestration.souveraenitaet);
  const denkerHintId = useId("denker-hint");
  const orch = config.orchestration;
  const setOrch = (patch: Partial<typeof orch>) =>
    setConfig((c) => ({
      ...c,
      orchestration: { ...c.orchestration, ...patch },
    }));
  const configured = (getSetting("llm_models") ?? []) as LlmModelConfig[];
  const configOf = (id: string | null | undefined) =>
    configured.find((m) => m.id === id);
  const sofortHintId = useId("sofort-hint");
  const lokale = models.filter((m) => m.local);
  // „Automatisch“ nimmt wie das Gespräch das erste lokale Modell der Einstellungen, nicht der sortierten Liste.
  const sofortAuto = configured
    .map((c) => lokale.find((m) => m.id === c.id))
    .find((m) => !!m);
  const sofortWahl = lokale.some((m) => m.id === orch.sofortModellId)
    ? orch.sofortModellId!
    : SOFORT_AUTO;
  const denker = models.find((m) => m.id === orch.denkerModelId);
  const denkerBlocked = !!denker && blockedBy(denker, orch.souveraenitaet);
  const setTurn = (patch: Partial<typeof config.turn>) =>
    setConfig((c) => ({ ...c, turn: { ...c.turn, ...patch } }));

  return (
    <aside
      className="flex flex-col min-h-0 w-[380px] shrink-0 border-s border-mid-gray/20 bg-background max-[820px]:absolute max-[820px]:inset-0 max-[820px]:w-auto max-[820px]:border-s-0 z-20"
      aria-label={t("voiceCall.settings.title")}
    >
      <div className="flex items-center h-11 ps-4 pe-2 border-b border-mid-gray/20">
        <h2 className="m-0 text-sm font-semibold">
          {t("voiceCall.settings.title")}
        </h2>
        <button
          type="button"
          className="ms-auto grid place-items-center w-7 h-7 rounded cursor-pointer hover:bg-mid-gray/15"
          aria-label={t("voiceCall.settings.close")}
          onClick={close}
        >
          <X className="w-4 h-4" aria-hidden="true" />
        </button>
      </div>
      <TabList
        tabs={TAB_IDS.map((id) => ({
          id,
          label: t(`voiceCall.settings.tabs.${id}`),
        }))}
        value={tab}
        onChange={setTab}
        compact
        ariaLabel={t("voiceCall.settings.title")}
        className="px-2 border-b border-mid-gray/20"
      />
      <div className="flex-1 overflow-y-auto px-4 py-3 flex flex-col gap-3.5">
        {tab === "talk" && (
          <>
            <Field label={t("voiceCall.settings.prompt")}>
              <Textarea
                rows={6}
                value={config.systemPrompt}
                onChange={(e) =>
                  setConfig((c) => ({ ...c, systemPrompt: e.target.value }))
                }
              />
            </Field>
            <Field
              label={t("voiceCall.settings.tempo")}
              hint={t("voiceCall.settings.tempoHint", {
                end: config.turn.endMs,
                early: config.turn.earlyEndMs,
              })}
            >
              <VoiceTempoPicker />
            </Field>
            <details>
              <summary className="cursor-pointer font-semibold text-[13px]">
                {t("voiceCall.settings.fine")}
              </summary>
              <div className="mt-2 flex flex-col gap-3">
                <label className="flex flex-col gap-1 text-[13px]">
                  {t("voiceCall.settings.endMs", { ms: config.turn.endMs })}
                  <input
                    type="range"
                    min={400}
                    max={1500}
                    step={50}
                    value={config.turn.endMs}
                    onChange={(e) =>
                      setTurn({
                        endMs: Number(e.target.value),
                        earlyEndMs: Math.min(
                          config.turn.earlyEndMs,
                          Number(e.target.value) - 100,
                        ),
                      })
                    }
                  />
                </label>
                <label className="flex flex-col gap-1 text-[13px]">
                  {t("voiceCall.settings.earlyMs", {
                    ms: config.turn.earlyEndMs,
                  })}
                  <input
                    type="range"
                    min={200}
                    max={Math.max(300, config.turn.endMs - 100)}
                    step={20}
                    value={config.turn.earlyEndMs}
                    onChange={(e) =>
                      setTurn({ earlyEndMs: Number(e.target.value) })
                    }
                  />
                </label>
              </div>
            </details>
            <Switch
              checked={config.turn.bargeIn}
              onChange={(_e, d) => setTurn({ bargeIn: d.checked })}
              label={t("voiceCall.settings.bargeIn")}
            />
            <div>
              <Button size="sm" type="button" onClick={resetConfig}>
                {t("voiceCall.settings.reset")}
              </Button>
            </div>
          </>
        )}
        {tab === "voice" && (
          <>
            <Field
              label={t("voiceCall.settings.voice")}
              hint={t("voiceCall.settings.voiceHint")}
            >
              <VoicePicker />
            </Field>
            <p className="m-0 text-xs text-text-muted">
              {t("voiceCall.settings.note")}
            </p>
          </>
        )}
        {tab === "recognition" && (
          <>
            <Field label={t("voiceCall.settings.recognitionModel")}>
              <div className="text-sm">{stt ?? "–"}</div>
            </Field>
            <RecognitionLearning />
          </>
        )}
        {tab === "knowledge" && <KnowledgeTab />}
        {tab === "models" && (
          <>
            <Field
              label={t("voiceCall.settings.answerModel")}
              hint={t("voiceCall.settings.answerModelHint")}
            >
              <div className="text-sm">{ready?.llm || llm.label || "–"}</div>
            </Field>
            <SchnellmodusSchalter model={configOf(activeId)} />
            {speakerBlocked && (
              <div
                role="alert"
                className="rounded-lg border border-mid-gray/30 bg-mid-gray/10 px-3 py-2 text-xs"
              >
                {t("voiceCall.settings.speakerBlocked")}
              </div>
            )}
            <Field
              label={t("voiceCall.settings.denker")}
              hintId={denkerHintId}
              hint={
                denkerBlocked
                  ? t("voiceCall.settings.denkerBlocked")
                  : t("voiceCall.settings.denkerHint")
              }
            >
              <Select
                value={orch.denkerModelId || DENKER_OFF}
                options={[
                  {
                    value: DENKER_OFF,
                    label: t("voiceCall.settings.denkerOff"),
                  },
                  ...models.map((m) => ({
                    value: m.id,
                    label: blockedBy(m, orch.souveraenitaet)
                      ? `${m.label} — ${t("voiceCall.fehler.souveraenitaet", { stufe: t(`voiceCall.settings.sovereigntyLevels.${orch.souveraenitaet}`) })}`
                      : m.label,
                  })),
                ]}
                isClearable={false}
                menuPortal
                ariaLabel={t("voiceCall.settings.denker")}
                ariaDescribedBy={denkerHintId}
                onChange={(value) =>
                  setOrch({
                    denkerModelId: !value || value === DENKER_OFF ? "" : value,
                  })
                }
              />
            </Field>
            {!denkerBlocked && denker?.id !== activeId && (
              <SchnellmodusSchalter model={configOf(denker?.id)} />
            )}
            <Field
              label={t("voiceCall.settings.sofort")}
              hintId={sofortHintId}
              hint={t(
                lokale.length > 0
                  ? "voiceCall.settings.sofortHint"
                  : "voiceCall.settings.sofortNone",
              )}
            >
              <Switch
                checked={orch.sofort !== false && lokale.length > 0}
                disabled={lokale.length === 0}
                onChange={(_e, d) =>
                  setOrch({ sofort: d.checked ? undefined : false })
                }
                aria-label={t("voiceCall.settings.sofort")}
                aria-describedby={sofortHintId}
              />
              {orch.sofort !== false && sofortAuto && (
                <Select
                  value={sofortWahl}
                  options={[
                    {
                      value: SOFORT_AUTO,
                      label: t("voiceCall.settings.sofortAuto", {
                        model: sofortAuto.label,
                      }),
                    },
                    ...lokale.map((m) => ({ value: m.id, label: m.label })),
                  ]}
                  isClearable={false}
                  menuPortal
                  ariaLabel={t("voiceCall.settings.sofortModel")}
                  ariaDescribedBy={sofortHintId}
                  onChange={(value) =>
                    setOrch({
                      sofortModellId:
                        !value || value === SOFORT_AUTO ? undefined : value,
                    })
                  }
                />
              )}
            </Field>
            <Field
              label={t("voiceCall.settings.sovereignty")}
              hint={t(
                `voiceCall.settings.sovereigntyHint.${orch.souveraenitaet}`,
              )}
            >
              <RadioGroup
                layout="horizontal"
                aria-label={t("voiceCall.settings.sovereignty")}
                value={orch.souveraenitaet}
                onChange={(_e, d) => {
                  const next = SOUVERAENITAET_STUFEN.find((k) => k === d.value);
                  if (next) setOrch({ souveraenitaet: next });
                }}
              >
                {SOUVERAENITAET_STUFEN.map((k) => (
                  <Radio
                    key={k}
                    value={k}
                    label={t(`voiceCall.settings.sovereigntyLevels.${k}`)}
                  />
                ))}
              </RadioGroup>
            </Field>
            <Field
              label={t("voiceCall.settings.tools")}
              hint={t("voiceCall.settings.toolsHint")}
            >
              <Switch
                checked={orch.useTools}
                onChange={(_e, d) => setOrch({ useTools: d.checked })}
                aria-label={t("voiceCall.settings.tools")}
              />
            </Field>
          </>
        )}
      </div>
    </aside>
  );
};
