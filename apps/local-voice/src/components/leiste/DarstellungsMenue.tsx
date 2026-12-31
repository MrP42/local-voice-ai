import React from "react";
import type { TFunction } from "i18next";
import { useTranslation } from "react-i18next";
import { LayoutList, List, Rows3, StretchHorizontal } from "lucide-react";
import { ActionMenu, type ActionMenuItem } from "../ui/ActionMenu";
import {
  DARSTELLUNGEN,
  type Darstellung,
} from "../../hooks/useLeistenDarstellung";

const SYMBOLE = {
  kompakt: List,
  standard: Rows3,
  detailliert: StretchHorizontal,
} as const;

/** Die drei Stufen als Menüeinträge, auch zum Einhängen in ein vorhandenes Menü. */
export const darstellungsEintraege = (
  t: TFunction,
  wert: Darstellung,
  onChange: (wert: Darstellung) => void,
): ActionMenuItem[] =>
  DARSTELLUNGEN.map((stufe) => ({
    id: `darstellung-${stufe}`,
    label: t(`leiste.darstellung.${stufe}`),
    description: t(`leiste.darstellung.${stufe}Hinweis`),
    icon: SYMBOLE[stufe],
    checked: wert === stufe,
    testId: `darstellung-${stufe}`,
    onSelect: () => onChange(stufe),
  }));

/** Symbolknopf „Darstellung“ im Kopf einer Leiste. */
export const DarstellungsMenue: React.FC<{
  wert: Darstellung;
  onChange: (wert: Darstellung) => void;
}> = ({ wert, onChange }) => {
  const { t } = useTranslation();
  return (
    <ActionMenu
      trigger={{
        icon: LayoutList,
        label: t("leiste.darstellung.titel"),
        description: t("leiste.darstellung.hinweis"),
        testId: "darstellung-menue",
        size: "sm",
        // Leistenköpfe zeigen Symbole mit 16 px.
        iconClassName: "h-[16px] w-[16px]",
        ghost: true,
      }}
      menuLabel={t("leiste.darstellung.titel")}
      align="end"
      items={darstellungsEintraege(t, wert, onChange)}
    />
  );
};
