import React, { useMemo } from "react";
import { useTranslation } from "react-i18next";
import {
  Popover,
  PopoverSurface,
  PopoverTrigger,
} from "@fluentui/react-components";
import { Info } from "lucide-react";
import { useVoiceCallStore } from "@/stores/voiceCallStore";
import {
  formatUsd,
  median,
  useActiveLlm,
  useCallCost,
  useSttModelName,
  type CallCost,
} from "./useVoiceInfo";
import { useVoiceChoice } from "../settings/tts/useVoiceChoice";
import { useServerPhase } from "../settings/meetings/ReadAloudBar";

const DOT: Record<string, string> = {
  idle: "bg-mid-gray/60",
  starting: "bg-yellow-400 animate-pulse",
  listening: "bg-green-500",
  // Ring statt nur Farbe: schmal steht kein Text daneben, „Hört zu“ und „Hört Sie“ müssen sich trotzdem unterscheiden.
  hearing:
    "bg-green-500 ring-2 ring-offset-2 ring-offset-background ring-green-500",
  thinking: "bg-logo-primary animate-pulse",
  speaking: "bg-logo-primary",
};

function useCostTexts(cost: CallCost) {
  const { t, i18n } = useTranslation();
  switch (cost.kind) {
    case "subscription":
      return {
        chip: t("voiceCall.cost.subscription"),
        detail: t("voiceCall.cost.subscriptionDetail"),
      };
    case "local":
      return {
        chip: t("voiceCall.cost.local"),
        detail: t("voiceCall.cost.localDetail"),
      };
    case "usd": {
      const v = formatUsd(cost.usd, i18n.language);
      return { chip: `≈ ${v}`, detail: v };
    }
    case "unknown":
      return {
        chip: t("voiceCall.cost.unknown"),
        detail: t("voiceCall.cost.unknownDetail"),
      };
    default:
      return { chip: null, detail: t("voiceCall.cost.none") };
  }
}

interface InfoLineProps {
  /** Ganz links, vor dem i-Symbol (Verlauf ausklappen, wenn die Spalte eingeklappt ist). */
  leading?: React.ReactNode;
  /** Ganz rechts (Kontextmenü „Gesprächsoptionen“). */
  trailing?: React.ReactNode;
}

/**
 * Eine Zeile: Status, Modell, erster Ton, Token, Kosten; Details hinter dem i.
 * Wird es eng, weichen zuerst die Messwerte in der Mitte, dann der Statustext (der Punkt bleibt, vorgelesen wird
 * er weiter), dann kürzt die Modellwahl. `trailing` wird nie abgeschnitten: dort steht die Datenschutzstufe. Reicht
 * der Platz auch dann nicht (sehr große Schrift im schmalen Fenster), bricht `trailing` als Ganzes in eine zweite
 * Zeile um: Die linke Gruppe fordert ihre kleinste Breite, erst darunter greift `flex-wrap`.
 * Die Schwellen stehen in rem (Grundschrift 15 px, 40rem = 600 px), damit sie mit der Schrift wachsen.
 * Gemessen wird die Kopfzeile selbst (`@container/kopf`), nicht das Fenster: der Verlauf nimmt ihr auch Platz.
 */
export const InfoLine: React.FC<InfoLineProps> = ({ leading, trailing }) => {
  const { t, i18n } = useTranslation();
  const state = useVoiceCallStore((s) => s.state);
  const ready = useVoiceCallStore((s) => s.ready);
  const metrics = useVoiceCallStore((s) => s.metrics);
  const usage = useVoiceCallStore((s) => s.usage);
  const llm = useActiveLlm();
  const stt = useSttModelName();
  const cost = useCallCost(usage, llm);
  const costText = useCostTexts(cost);
  const phase = useServerPhase();
  const { options, voiceValue } = useVoiceChoice(phase);
  const voiceLabel = options.find((o) => o.value === voiceValue)?.label ?? "–";
  const last = metrics[metrics.length - 1];
  const med = useMemo(
    () => median(metrics.map((m) => m.firstSoundMs)),
    [metrics],
  );
  const num = (n: number) => n.toLocaleString(i18n.language);
  const sec = (ms: number) =>
    `${(ms / 1000).toLocaleString(i18n.language, { maximumFractionDigits: 1 })} s`;
  const total = usage.promptTokens + usage.completionTokens;
  const model = ready?.llm || llm.label;

  return (
    <div className="@container/kopf shrink-0 border-b border-mid-gray/20">
      <div
        data-testid="chat-kopfzeile"
        className="flex flex-wrap items-center gap-x-2.5 @max-[40rem]/kopf:gap-x-1 px-4 @max-[40rem]/kopf:px-2 text-xs text-text/85 whitespace-nowrap"
      >
        <div className="relative flex items-center gap-2.5 @max-[40rem]/kopf:gap-1 min-h-9 max-sm:min-h-[44px] min-w-0 grow shrink [flex-basis:min-content] overflow-hidden">
          {leading}
          <Popover positioning="below-start" withArrow={false}>
            <PopoverTrigger disableButtonEnhancement>
              <button
                type="button"
                className="grid place-items-center w-7 h-7 max-sm:w-[44px] max-sm:h-[44px] rounded cursor-pointer hover:bg-mid-gray/15 text-text/85 hover:text-text shrink-0"
                aria-label={t("voiceCall.info.open")}
              >
                <Info className="w-4 h-4" aria-hidden="true" />
              </button>
            </PopoverTrigger>
            <PopoverSurface aria-label={t("voiceCall.info.title")}>
              <div className="w-[min(420px,calc(100vw-48px))] text-[13px] whitespace-normal">
                <h3 className="m-0 mb-1.5 text-sm font-semibold">
                  {t("voiceCall.info.title")}
                </h3>
                <p className="m-0">{t("voiceCall.description")}</p>
                <ul className="my-1.5 ps-4">
                  <li>{t("voiceCall.info.tipInterrupt")}</li>
                  <li>{t("voiceCall.info.tipHeadset")}</li>
                  <li>{t("voiceCall.info.tipText")}</li>
                  <li>{t("voiceCall.info.tipMute")}</li>
                </ul>
                <table
                  className="w-full text-xs border-collapse mt-2"
                  aria-label={t("voiceCall.info.usageTable")}
                >
                  <tbody>
                    {[
                      [
                        t("voiceCall.info.tokens"),
                        `${num(usage.promptTokens)} / ${num(usage.completionTokens)}`,
                      ],
                      [t("voiceCall.info.cost"), costText.detail],
                      // Aus der Antwort selbst, nicht vom Gesprächsbeginn: nach einem Wechsel stünde sonst das alte da.
                      ...(usage.model
                        ? [
                            [
                              t("voiceCall.info.modelUsed"),
                              `${usage.model}${usage.local ? ` · ${t("voiceCall.local")}` : ""}`,
                            ],
                          ]
                        : []),
                      [
                        t("voiceCall.info.firstSound"),
                        last
                          ? t("voiceCall.info.firstSoundValue", {
                              last: sec(last.firstSoundMs),
                              median: sec(med),
                            })
                          : "–",
                      ],
                      [
                        t("voiceCall.info.latency"),
                        last
                          ? t("voiceCall.latencyDetail", {
                              stt: last.sttMs,
                              llm: last.llmFirstMs,
                              tts: last.ttsFirstMs,
                            })
                          : "–",
                      ],
                      [
                        t("voiceCall.info.recognitionVoice"),
                        `${stt ?? "–"} · ${voiceLabel}`,
                      ],
                    ].map(([k, v]) => (
                      <tr key={k} className="border-t border-mid-gray/20">
                        <td className="py-1 pe-3">{k}</td>
                        <td className="py-1 text-end text-text/85">{v}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </PopoverSurface>
          </Popover>

          <span className="inline-flex items-center gap-1.5 shrink-0">
            <span
              data-testid="status-punkt"
              className={`w-2 h-2 rounded-full ${DOT[state]}`}
              aria-hidden="true"
            />
            <span
              role="status"
              aria-live="polite"
              className="@max-[32rem]/kopf:sr-only"
            >
              {t(`voiceCall.state.${state}`)}
            </span>
          </span>
          {/* Was nicht mehr passt, bricht in die abgeschnittene zweite Zeile um und verschwindet als Ganzes. */}
          <span className="flex flex-1 flex-wrap content-start gap-x-2.5 w-0 h-6 overflow-hidden @max-[40rem]/kopf:*:hidden">
            {model && (
              <span className="inline-flex items-center gap-2.5 h-6 max-w-full">
                <span className="w-px h-3.5 bg-mid-gray/30 shrink-0" />
                <span className="truncate" title={t("voiceCall.info.model")}>
                  {model}
                  {ready?.llm_local && !usage.anyCloud
                    ? ` · ${t("voiceCall.local")}`
                    : ""}
                </span>
              </span>
            )}
            {last && (
              <span className="inline-flex items-center gap-2.5 h-6 max-sm:hidden">
                <span className="w-px h-3.5 bg-mid-gray/30 shrink-0" />
                <span
                  className="shrink-0"
                  title={t("voiceCall.latencyDetail", {
                    stt: last.sttMs,
                    llm: last.llmFirstMs,
                    tts: last.ttsFirstMs,
                  })}
                >
                  {t("voiceCall.firstSound", {
                    last: sec(last.firstSoundMs),
                    median: sec(med),
                  })}
                </span>
              </span>
            )}
            {total > 0 && (
              <span className="inline-flex items-center gap-2.5 h-6 max-sm:hidden">
                <span className="w-px h-3.5 bg-mid-gray/30 shrink-0" />
                <span
                  className="shrink-0 tabular-nums"
                  title={t("voiceCall.info.tokensHint", {
                    input: num(usage.promptTokens),
                    output: num(usage.completionTokens),
                  })}
                >
                  {t("voiceCall.tokens", { count: num(total) })}
                </span>
              </span>
            )}
            {costText.chip && (
              <span className="inline-flex items-center h-6 max-sm:hidden">
                <span
                  className={`shrink-0 inline-flex items-center h-5 px-1.5 rounded-full border text-[11px] ${
                    cost.kind === "usd"
                      ? "bg-logo-primary/15 border-transparent text-logo-primary"
                      : "bg-mid-gray/10 border-mid-gray/25"
                  }`}
                >
                  {costText.chip}
                </span>
              </span>
            )}
          </span>
        </div>
        <div className="ms-auto flex items-center gap-2.5 @max-[40rem]/kopf:gap-1 min-h-9 max-sm:min-h-[44px] max-w-full">
          {trailing}
        </div>
      </div>
    </div>
  );
};
