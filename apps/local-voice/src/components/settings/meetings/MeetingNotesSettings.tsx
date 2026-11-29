import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  commands,
  type MeetingEchoCancellation,
  type TemplateInfo,
} from "@/bindings";
import { AUTO_TEMPLATE_ID, DEFAULT_TEMPLATE_ID } from "@/lib/meetingNotes";
import { Dropdown } from "../../ui/Dropdown";
import { SettingContainer } from "../../ui/SettingContainer";
import { ToggleSwitch } from "../../ui/ToggleSwitch";
import { useSettings } from "../../../hooks/useSettings";
import { useFirmenrichtlinie } from "../../../hooks/useFirmenrichtlinie";
import { MeetingDetectSettings } from "./MeetingDetectSettings";
import { MeetingNoticeSetting } from "./MeetingNoticeSetting";
import { MeetingSelfNameSetting } from "./MeetingSelfNameSetting";
import { MeetingSemanticSearchSetting } from "./MeetingSemanticSearchSetting";
import { MeetingSlideVisionSetting } from "./MeetingSlideVisionSetting";
import { MeetingVoiceSuggestionsSetting } from "./MeetingVoiceSuggestionsSetting";
import { DiarizationModelButton } from "./DiarizationModelButton";

/**
 * Die Vorgaben der Aufnahme (M1-P1f, M2-P2c2, M3-P3c), als Zeilen der
 * bestehenden Gruppe "Besprechungen": Systemton, Echo-Unterdrueckung,
 * automatische KI-Notizen, Sprechertrennung, Standardvorlage.
 */
export const MeetingNotesSettings: React.FC = () => {
  const { t } = useTranslation();
  const { getSetting, updateSetting, isUpdating } = useSettings();
  const systemtonGesperrt = useFirmenrichtlinie().gesperrt("kein_systemton");
  const [templates, setTemplates] = useState<TemplateInfo[]>([]);

  useEffect(() => {
    let cancelled = false;
    void commands.meetingTemplatesList().then((result) => {
      if (!cancelled && result.status === "ok") setTemplates(result.data ?? []);
    });
    return () => {
      cancelled = true;
    };
  }, []);

  // P1k: "Automatisch (nach Inhalt)" als Standardoption fuer neue Aufnahmen.
  const options = [
    { value: AUTO_TEMPLATE_ID, label: t("meetings.templates.auto") },
    ...templates.map((info) => ({
      value: info.id,
      label: info.title,
    })),
  ];
  const stored = getSetting("meeting_default_template_id") ?? null;
  // Eine geloeschte oder unbekannte Vorlage zeigt die Standardvorlage
  // (wie der Motor, der bei unbekannter ID darauf zurueckfaellt).
  const selected =
    stored === AUTO_TEMPLATE_ID ||
    (stored && templates.some((info) => info.id === stored))
      ? stored
      : DEFAULT_TEMPLATE_ID;

  const echoOptions: { value: MeetingEchoCancellation; label: string }[] = [
    { value: "auto", label: t("settings.meetings.echoCancellationAuto") },
    { value: "on", label: t("settings.meetings.echoCancellationOn") },
    { value: "off", label: t("settings.meetings.echoCancellationOff") },
  ];

  return (
    <>
      <ToggleSwitch
        checked={
          !systemtonGesperrt && (getSetting("meeting_capture_system") ?? true)
        }
        onChange={(v) => void updateSetting("meeting_capture_system", v)}
        isUpdating={isUpdating("meeting_capture_system")}
        label={t("settings.meetings.captureSystem")}
        description={
          systemtonGesperrt
            ? t("firmenrichtlinie.gesperrt.kein_systemton")
            : t("settings.meetings.captureSystemDescription")
        }
        descriptionMode={systemtonGesperrt ? "inline" : "tooltip"}
        disabled={systemtonGesperrt}
        grouped={true}
      />
      <SettingContainer
        title={t("settings.meetings.echoCancellation")}
        description={t("settings.meetings.echoCancellationDescription")}
        grouped={true}
      >
        <Dropdown
          options={echoOptions}
          selectedValue={getSetting("meeting_echo_cancellation") ?? "auto"}
          onSelect={(value) =>
            void updateSetting(
              "meeting_echo_cancellation",
              value as MeetingEchoCancellation,
            )
          }
          disabled={isUpdating("meeting_echo_cancellation")}
        />
      </SettingContainer>
      <ToggleSwitch
        checked={getSetting("meeting_auto_enhance") ?? true}
        onChange={(v) => void updateSetting("meeting_auto_enhance", v)}
        isUpdating={isUpdating("meeting_auto_enhance")}
        label={t("settings.meetings.autoEnhance")}
        description={t("settings.meetings.autoEnhanceDescription")}
        descriptionMode="tooltip"
        grouped={true}
      />
      <ToggleSwitch
        checked={(getSetting("meeting_diarization") ?? "auto") !== "off"}
        onChange={(v) =>
          void updateSetting("meeting_diarization", v ? "auto" : "off")
        }
        isUpdating={isUpdating("meeting_diarization")}
        label={t("settings.meetings.diarization")}
        description={t("settings.meetings.diarizationDescription")}
        descriptionMode="tooltip"
        grouped={true}
      />
      {(getSetting("meeting_diarization") ?? "auto") !== "off" && (
        <SettingContainer
          title={t("settings.meetings.diarizationModel")}
          description={t("settings.meetings.diarizationModelDescription")}
          grouped={true}
        >
          <div className="flex flex-col items-end gap-1">
            <DiarizationModelButton />
          </div>
        </SettingContainer>
      )}
      <MeetingVoiceSuggestionsSetting />
      <SettingContainer
        title={t("settings.meetings.defaultTemplate")}
        description={t("settings.meetings.defaultTemplateDescription")}
        grouped={true}
      >
        <Dropdown
          options={options}
          selectedValue={selected}
          onSelect={(id) =>
            void updateSetting(
              "meeting_default_template_id",
              id === DEFAULT_TEMPLATE_ID ? null : id,
            )
          }
          placeholder={t("meetings.templates.label")}
          disabled={isUpdating("meeting_default_template_id")}
        />
      </SettingContainer>
      <MeetingSelfNameSetting />
      <MeetingNoticeSetting />
      <MeetingSemanticSearchSetting />
      <MeetingSlideVisionSetting />
      <MeetingDetectSettings />
    </>
  );
};
