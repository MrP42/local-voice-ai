import React from "react";
import { useTranslation } from "react-i18next";
import type { AskScopeKind } from "./askScopeModel";

interface AskScopeProps {
  value: AskScopeKind | null;
  /** Name des Projekts der Besprechung; ohne Projekt fehlt der Knopf „Projekt“. */
  projectName: string | null;
  onChange: (kind: AskScopeKind) => void;
}

/**
 * lva#1025: Umfang des Fragen-Felds als drei Knöpfe (Diese Aufnahme · Projekt ·
 * Alle). Gewählt ist, was gerade gilt; eine andere Eingrenzung (etwa eine Person)
 * zeigt keinen Knopf als gewählt, ihre Chips stehen darunter im Chat.
 */
export const AskScope: React.FC<AskScopeProps> = ({
  value,
  projectName,
  onChange,
}) => {
  const { t } = useTranslation();
  const items: { kind: AskScopeKind; label: string; title?: string }[] = [
    { kind: "meeting", label: t("meetings.ask.scope.meeting") },
    ...(projectName !== null
      ? [
          {
            kind: "project" as const,
            label: t("meetings.ask.scope.project"),
            title: projectName,
          },
        ]
      : []),
    { kind: "all", label: t("meetings.ask.scope.all") },
  ];
  return (
    <div
      role="group"
      aria-label={t("meetings.ask.scope.label")}
      data-testid="ask-scope"
      className="flex flex-wrap items-center gap-1.5"
    >
      {items.map((item) => {
        const on = item.kind === value;
        return (
          <button
            key={item.kind}
            type="button"
            aria-pressed={on}
            title={item.title}
            data-testid={`ask-scope-${item.kind}`}
            onClick={() => onChange(item.kind)}
            className={`inline-flex h-7 cursor-pointer items-center rounded-full border px-2.5 text-xs transition-colors focus:outline-none focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-solid focus-visible:outline-logo-primary ${
              on
                ? "border-logo-primary/60 bg-logo-primary/15 font-medium text-text"
                : "border-mid-gray/30 text-text/80 hover:bg-mid-gray/10"
            }`}
          >
            {item.label}
          </button>
        );
      })}
    </div>
  );
};
