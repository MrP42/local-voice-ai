import React from "react";
import { MeetingRetentionSetting } from "../meetings/MeetingRetentionSetting";
import { useTranslation } from "react-i18next";
import { SettingsGroup } from "../../ui/SettingsGroup";
import { AppLanguageSelector } from "../AppLanguageSelector";
import { AppearanceSettings } from "../AppearanceSettings";
import { StartHidden } from "../StartHidden";
import { AutostartToggle } from "../AutostartToggle";
import { ShowTrayIcon } from "../ShowTrayIcon";
import { ShowOverlay } from "../ShowOverlay";
import { ModelUnloadTimeoutSetting } from "../ModelUnloadTimeout";
import { HistoryLimit } from "../HistoryLimit";
import { RecordingRetentionPeriodSelector } from "../RecordingRetentionPeriod";
import { UpdateChecksToggle } from "../UpdateChecksToggle";
import { ShowWhatsNewOnUpdate } from "../ShowWhatsNewOnUpdate";
import { LocalUpdateDirectory } from "../LocalUpdateDirectory";
import { DownloadProxy } from "../DownloadProxy";
import { AppDataDirectory } from "../AppDataDirectory";
import { LibraryLayoutSettings } from "../LibraryLayoutSettings";
import { openSettingsTab } from "@/lib/openSettingsTab";
import { LogDirectory } from "../debug";
import { AltprotokolleSetting } from "../../altprotokolle/AltprotokolleSetting";
import { ExperimentalToggle } from "../ExperimentalToggle";
import { KeyboardImplementationSelector } from "../debug/KeyboardImplementationSelector";
import { AccelerationSelector } from "../AccelerationSelector";
import { LazyStreamClose } from "../LazyStreamClose";
import { MemoryGuardSettings } from "../MemoryGuardSettings";
import { SPEICHERSCHUTZ_ANKER } from "@/lib/meldungenEinrichten";
import { useSettings } from "../../../hooks/useSettings";

/**
 * The application itself: how it looks, how it starts, what it keeps, how it
 * updates. Grouped by the question a user arrives with, not by how deep the
 * setting sits in the code — "Advanced" told nobody where to look.
 */
export const AppTab: React.FC = () => {
  const { t } = useTranslation();
  const { getSetting } = useSettings();
  const experimentalEnabled = getSetting("experimental_enabled") || false;

  return (
    <div className="w-full space-y-6">
      {/* Konto & Geräte (Geräteabgleich, Profile) liegt seit ADR-0024 im eigenen Reiter. */}
      {/* SDK-Standard „Erscheinungsbild“: Farbschema, Kontrast, Animationen,
          Design-Karten, Akzent. Sprache und Overlay direkt darunter. */}
      <AppearanceSettings />
      <SettingsGroup>
        <AppLanguageSelector descriptionMode="tooltip" grouped={true} />
        <ShowOverlay descriptionMode="tooltip" grouped={true} />
      </SettingsGroup>

      <SettingsGroup title={t("settings.app.groups.startup")}>
        <AutostartToggle descriptionMode="tooltip" grouped={true} />
        <StartHidden descriptionMode="tooltip" grouped={true} />
        <ShowTrayIcon descriptionMode="tooltip" grouped={true} />
      </SettingsGroup>

      <SettingsGroup title={t("settings.app.groups.storage")}>
        <ModelUnloadTimeoutSetting descriptionMode="tooltip" grouped={true} />
        <HistoryLimit descriptionMode="tooltip" grouped={true} />
        <RecordingRetentionPeriodSelector
          descriptionMode="tooltip"
          grouped={true}
        />
        <MeetingRetentionSetting />
        <AppDataDirectory descriptionMode="tooltip" grouped={true} />
        <LogDirectory grouped={true} />
        <AltprotokolleSetting />
      </SettingsGroup>

      {/* Speicherschutz (lva#654): auch hier, nicht nur im Speicher-Popover
          der Fußleiste; Ziel von „Grenze ändern“ in den Meldungen. */}
      <SettingsGroup
        title={t("memoryGuard.title")}
        description={t("memoryGuard.groupDescription")}
        anchor={SPEICHERSCHUTZ_ANKER}
      >
        <MemoryGuardSettings descriptionMode="tooltip" grouped={true} />
      </SettingsGroup>

      {/* Buch-Ordner (lva#365): Neu ordnen, alte Ordnung, Sicherungen. */}
      <SettingsGroup
        title={t("settings.app.groups.library")}
        anchor="bibliothek-sicherungen"
      >
        <LibraryLayoutSettings grouped={true} />
        <div className="px-4 py-2 text-xs text-mid-gray">
          <button
            type="button"
            className="underline hover:text-text cursor-pointer max-sm:min-h-[44px] pointer-coarse:min-h-[44px]"
            onClick={() => openSettingsTab("account", "konto-sicherungen")}
            data-testid="link-konto-sicherungen"
          >
            {t("sync.sicherungen.zuKonto")}
          </button>
        </div>
      </SettingsGroup>

      {/* Update checking used to sit in the hidden debug page, where nobody
          looking for it would ever find it. */}
      <SettingsGroup title={t("settings.app.groups.updates")}>
        <UpdateChecksToggle descriptionMode="tooltip" grouped={true} />
        <LocalUpdateDirectory descriptionMode="tooltip" grouped={true} />
        <DownloadProxy descriptionMode="tooltip" grouped={true} />
        <ShowWhatsNewOnUpdate descriptionMode="tooltip" grouped={true} />
      </SettingsGroup>

      <SettingsGroup title={t("settings.advanced.groups.experimental")}>
        <ExperimentalToggle descriptionMode="tooltip" grouped={true} />
        {experimentalEnabled && (
          <>
            <KeyboardImplementationSelector
              descriptionMode="tooltip"
              grouped={true}
            />
            <AccelerationSelector descriptionMode="tooltip" grouped={true} />
            <LazyStreamClose descriptionMode="tooltip" grouped={true} />
          </>
        )}
      </SettingsGroup>
    </div>
  );
};
