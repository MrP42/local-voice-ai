import { useTranslation } from "react-i18next";
import { Mic, MoreHorizontal, RefreshCw, Sparkles } from "lucide-react";
import { useSettings } from "../../../hooks/useSettings";
import { ActionMenu } from "../../ui/ActionMenu";

/** Dieselben Aufnahmeoptionen vor dem Start und an der laufenden Kapsel. */
export const RecordingOptions: React.FC<{ active: boolean }> = ({ active }) => {
  const { t } = useTranslation();
  const {
    audioDevices,
    getSetting,
    updateSetting,
    refreshAudioDevices,
    isUpdating,
  } = useSettings();
  const selected = getSetting("selected_microphone") ?? "Default";
  return (
    <ActionMenu
      trigger={{
        icon: MoreHorizontal,
        label: t("meetings.capsule.options"),
        description: t("meetings.capsule.optionsHint"),
        testId: "recording-options",
      }}
      menuLabel={t("meetings.capsule.options")}
      align="end"
      items={[
        ...audioDevices.map((device) => ({
          id: `mic:${device.name}`,
          icon: Mic,
          label: device.name,
          description: active
            ? t("meetings.capsule.nextMicrophone")
            : t("settings.sound.microphone.title"),
          checked: device.name.toLowerCase() === String(selected).toLowerCase(),
          disabled: isUpdating("selected_microphone"),
          onSelect: () =>
            void updateSetting("selected_microphone", device.name),
        })),
        {
          id: "refresh",
          icon: RefreshCw,
          label: t("meetings.capsule.refreshMicrophones"),
          onSelect: () => void refreshAudioDevices(),
        },
        {
          id: "auto-notes",
          icon: Sparkles,
          label: t("meetings.capsule.autoNotes"),
          description: t("settings.meetings.autoEnhanceDescription"),
          checked: getSetting("meeting_auto_enhance") ?? true,
          disabled: isUpdating("meeting_auto_enhance"),
          dividerBefore: true,
          onSelect: () =>
            void updateSetting(
              "meeting_auto_enhance",
              !(getSetting("meeting_auto_enhance") ?? true),
            ),
        },
      ]}
    />
  );
};
