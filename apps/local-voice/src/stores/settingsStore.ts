import { create } from "zustand";
import { subscribeWithSelector } from "zustand/middleware";
import { listen } from "@tauri-apps/api/event";
import type {
  AutoTagOptions,
  AutoTagPreset,
  AppSettings as Settings,
  AudioDevice,
  TranscribeAcceleratorSetting,
  OrtAcceleratorSetting,
  MeetingAudioRetention,
  DetectMode,
  MeetingEchoCancellation,
  DictationAudio,
  MeetingNoticeSettings,
} from "@/bindings";
import { commands } from "@/bindings";
import { toast } from "sonner";
import i18n from "@/i18n";
import { richtlinienText } from "@/lib/firmenrichtlinie";

interface SettingsStore {
  settings: Settings | null;
  defaultSettings: Settings | null;
  isLoading: boolean;
  isUpdating: Record<string, boolean>;
  audioDevices: AudioDevice[];
  outputDevices: AudioDevice[];
  customSounds: { start: boolean; stop: boolean };
  postProcessModelOptions: Record<string, string[]>;

  // Actions
  initialize: () => Promise<void>;
  loadDefaultSettings: () => Promise<void>;
  updateSetting: <K extends keyof Settings>(
    key: K,
    value: Settings[K],
  ) => Promise<void>;
  resetSetting: (key: keyof Settings) => Promise<void>;
  /** `true`, wenn der eigene Lesevorgang den Stand gesetzt hat. */
  refreshSettings: () => Promise<boolean>;
  refreshAudioDevices: () => Promise<void>;
  refreshOutputDevices: () => Promise<void>;
  updateBinding: (id: string, binding: string) => Promise<void>;
  resetBinding: (id: string) => Promise<void>;
  getSetting: <K extends keyof Settings>(key: K) => Settings[K] | undefined;
  isUpdatingKey: (key: string) => boolean;
  playTestSound: (soundType: "start" | "stop") => Promise<void>;
  checkCustomSounds: () => Promise<void>;
  setPostProcessProvider: (providerId: string) => Promise<void>;
  updatePostProcessSetting: (
    settingType: "base_url" | "api_key" | "model",
    providerId: string,
    value: string,
  ) => Promise<void>;
  updatePostProcessBaseUrl: (
    providerId: string,
    baseUrl: string,
  ) => Promise<void>;
  updatePostProcessApiKey: (
    providerId: string,
    apiKey: string,
  ) => Promise<void>;
  updatePostProcessModel: (providerId: string, model: string) => Promise<void>;
  fetchPostProcessModels: (providerId: string) => Promise<string[]>;
  setPostProcessModelOptions: (providerId: string, models: string[]) => void;

  // Internal state setters
  setSettings: (settings: Settings | null) => void;
  setDefaultSettings: (defaultSettings: Settings | null) => void;
  setLoading: (loading: boolean) => void;
  setUpdating: (key: string, updating: boolean) => void;
  setAudioDevices: (devices: AudioDevice[]) => void;
  setOutputDevices: (devices: AudioDevice[]) => void;
  setCustomSounds: (sounds: { start: boolean; stop: boolean }) => void;
}

// Note: Default settings are now fetched from Rust via commands.getDefaultSettings()
// This ensures platform-specific defaults (like overlay_position, shortcuts, paste_method) work correctly

const DEFAULT_AUDIO_DEVICE: AudioDevice = {
  index: "default",
  name: "Default",
  is_default: true,
};

const settingUpdaters: {
  [K in keyof Settings]?: (value: Settings[K]) => Promise<unknown>;
} = {
  always_on_microphone: (value) =>
    commands.updateMicrophoneMode(value as boolean),
  audio_feedback: (value) =>
    commands.changeAudioFeedbackSetting(value as boolean),
  audio_feedback_volume: (value) =>
    commands.changeAudioFeedbackVolumeSetting(value as number),
  sound_theme: (value) => commands.changeSoundThemeSetting(value as string),
  start_hidden: (value) => commands.changeStartHiddenSetting(value as boolean),
  autostart_enabled: (value) =>
    commands.changeAutostartSetting(value as boolean),
  update_checks_enabled: (value) =>
    commands.changeUpdateChecksSetting(value as boolean),
  show_whats_new_on_update: (value) =>
    commands.changeShowWhatsNewOnUpdateSetting(value as boolean),
  whats_new_last_seen_version: (value) =>
    commands.changeWhatsNewLastSeenVersionSetting(value as string),
  push_to_talk: (value) => commands.changePttSetting(value as boolean),
  selected_microphone: (value) =>
    commands.setSelectedMicrophone(
      (value as string) === "Default" || value === null
        ? "default"
        : (value as string),
    ),
  clamshell_microphone: (value) =>
    commands.setClamshellMicrophone(
      (value as string) === "Default" ? "default" : (value as string),
    ),
  selected_output_device: (value) =>
    commands.setSelectedOutputDevice(
      (value as string) === "Default" || value === null
        ? "default"
        : (value as string),
    ),
  recording_retention_period: (value) =>
    commands.updateRecordingRetentionPeriod(value as string),
  translate_to_english: (value) =>
    commands.changeTranslateToEnglishSetting(value as boolean),
  tts_fish_dir: (value) => commands.changeTtsFishDirSetting(value as string),
  tts_port: (value) => commands.changeTtsPortSetting(value as number),
  tts_seed: (value) => commands.changeTtsSeedSetting(value as number),
  tts_idle_minutes: (value) =>
    commands.changeTtsIdleMinutesSetting(value as number),
  tts_max_chars: (value) => commands.changeTtsMaxCharsSetting(value as number),
  tts_voice: (value) => commands.changeTtsVoiceSetting(value as string | null),
  tts_compile: (value) => commands.changeTtsCompileSetting(value as boolean),
  tts_translate_lang: (value) =>
    commands.changeTtsTranslateLangSetting(value as string),
  tts_volume: (value) => commands.changeTtsVolumeSetting(value as number),
  tts_engine: (value) => commands.changeTtsEngineSetting(value as string),
  // `tts_providers` hat bewusst KEINEN allgemeinen Setter: Opt-in, Lizenz-
  // Zustimmung und Fernzugriff werden nur ueber die tts_provider_*-Befehle
  // gesetzt (ein Klick des Nutzers, nie Agentenbruecke/CLI). Ein Schreibversuch
  // ueber updateSetting wird abgewiesen, der Store stellt den alten Wert wieder her.
  tts_providers: () =>
    Promise.reject(
      new Error(
        "tts_providers is changed only via the tts_provider_* commands",
      ),
    ),
  tts_piper_voice: (value) =>
    commands.changeTtsPiperVoiceSetting(value as string | null),
  tts_piper_auto_language: (value) =>
    commands.changeTtsPiperAutoLanguageSetting(value as boolean),
  tts_script_check: (value) =>
    commands.changeTtsScriptCheckSetting(value as boolean),
  tts_speed: (value) => commands.changeTtsSpeedSetting(value as number),
  tts_flow: (value) => commands.changeTtsFlowSetting(value as number),
  tts_normalize: (value) =>
    commands.changeTtsNormalizeSetting(value as boolean),
  tts_prewarm: (value) => commands.changeTtsPrewarmSetting(value as boolean),
  tts_enhance: (value) => commands.changeTtsEnhanceSetting(value as boolean),
  tts_reference_auto_transcribe: (value) =>
    commands.changeTtsReferenceAutoTranscribeSetting(value as boolean),
  tts_enhance_strength: (value) =>
    commands.changeTtsEnhanceStrengthSetting(
      value as "gentle" | "medium" | "strong",
    ),
  tts_export_format: (value) =>
    commands.changeTtsExportFormatSetting(value as string),
  tts_export_bitrate: (value) =>
    commands.changeTtsExportBitrateSetting(value as number),
  tts_context_menu: (value) =>
    commands.changeTtsContextMenuSetting(value as boolean),
  tts_tag_favorites: (value) =>
    commands.changeTtsTagFavoritesSetting(value as string[]),
  tts_tag_language: (value) =>
    commands.changeTtsTagLanguageSetting(value as string),
  tts_autotag_presets: (value) =>
    commands.changeTtsAutotagPresetsSetting(value as AutoTagPreset[]),
  tts_autotag_last: (value) =>
    commands.changeTtsAutotagLastSetting(value as AutoTagOptions | null),
  tts_tag_provider: (value) =>
    commands.changeTtsTagProviderSetting(value as string),
  tts_tag_model: (value) => commands.changeTtsTagModelSetting(value as string),
  tts_tag_device: (value) =>
    commands.changeTtsTagDeviceSetting(value as string),
  selected_language: (value) =>
    commands.changeSelectedLanguageSetting(value as string),
  overlay_position: (value) =>
    commands.changeOverlayPositionSetting(value as string),
  debug_mode: (value) => commands.changeDebugModeSetting(value as boolean),
  custom_words: (value) => commands.updateCustomWords(value as string[]),
  word_correction_threshold: (value) =>
    commands.changeWordCorrectionThresholdSetting(value as number),
  memory_guard_enabled: (value) =>
    commands.changeMemoryGuardEnabledSetting(value as boolean),
  memory_guard_percent: (value) =>
    commands.changeMemoryGuardPercentSetting(value as number),
  paste_delay_ms: (value) =>
    commands.changePasteDelayMsSetting(value as number),
  paste_delay_after_ms: (value) =>
    commands.changePasteDelayAfterMsSetting(value as number),
  paste_method: (value) => commands.changePasteMethodSetting(value as string),
  typing_tool: (value) => commands.changeTypingToolSetting(value as string),
  external_script_path: (value) =>
    commands.changeExternalScriptPathSetting(value as string | null),
  clipboard_handling: (value) =>
    commands.changeClipboardHandlingSetting(value as string),
  auto_submit: (value) => commands.changeAutoSubmitSetting(value as boolean),
  auto_submit_key: (value) =>
    commands.changeAutoSubmitKeySetting(value as string),
  history_limit: (value) => commands.updateHistoryLimit(value as number),
  post_process_enabled: (value) =>
    commands.changePostProcessEnabledSetting(value as boolean),
  post_process_selected_prompt_id: (value) =>
    commands.setPostProcessSelectedPrompt(value as string),
  mute_while_recording: (value) =>
    commands.changeMuteWhileRecordingSetting(value as boolean),
  dictation_audio: (value) =>
    commands.changeDictationAudioSetting(value as DictationAudio),
  dictation_audio_duck_percent: (value) =>
    commands.changeDictationAudioDuckPercentSetting(value as number),
  append_trailing_space: (value) =>
    commands.changeAppendTrailingSpaceSetting(value as boolean),
  log_level: (value) => commands.setLogLevel(value as any),
  app_language: (value) => commands.changeAppLanguageSetting(value as string),
  theme: (value) => commands.changeThemeSetting(value as string),
  appearance: (value) => commands.changeAppearanceSetting(value as string),
  experimental_enabled: (value) =>
    commands.changeExperimentalEnabledSetting(value as boolean),
  refine_enabled: (value) =>
    commands.changeRefineEnabledSetting(value as boolean),
  lazy_stream_close: (value) =>
    commands.changeLazyStreamCloseSetting(value as boolean),
  local_update_dir: (value) =>
    commands.changeLocalUpdateDirSetting((value as string | null) ?? null),
  download_proxy: (value) =>
    commands.changeDownloadProxySetting((value as string | null) ?? null),
  overlay_style: (value) => commands.changeOverlayStyleSetting(value as string),
  vad_enabled: (value) => commands.changeVadEnabledSetting(value as boolean),
  show_tray_icon: (value) =>
    commands.changeShowTrayIconSetting(value as boolean),
  transcribe_accelerator: (value) =>
    commands.changeTranscribeAcceleratorSetting(
      value as TranscribeAcceleratorSetting,
    ),
  ort_accelerator: (value) =>
    commands.changeOrtAcceleratorSetting(value as OrtAcceleratorSetting),
  transcribe_gpu_device: (value) =>
    commands.changeTranscribeGpuDevice(value as number),
  extra_recording_buffer_ms: (value) =>
    commands.changeExtraRecordingBufferSetting(value as number),
  meeting_audio_retention: (value) =>
    commands.changeMeetingAudioRetentionSetting(value as MeetingAudioRetention),
  meeting_language: (value) =>
    commands.changeMeetingLanguageSetting(value as string),
  meeting_model: (value) =>
    commands.changeMeetingModelSetting((value as string | null) ?? null),
  accurate_model: (value) =>
    commands.changeAccurateModelSetting((value as string | null) ?? null),
  // M1-P1f
  meeting_capture_system: (value) =>
    commands.changeMeetingCaptureSystemSetting(value as boolean),
  meeting_auto_enhance: (value) =>
    commands.changeMeetingAutoEnhanceSetting(value as boolean),
  meeting_default_template_id: (value) =>
    commands.changeMeetingDefaultTemplateSetting(
      (value as string | null) ?? null,
    ),
  // Gespräch mit dem Buch (lva#309)
  book_talk_enabled: (value) =>
    commands.changeBookTalkEnabledSetting(value as boolean),
  book_talk_cloud_consent: (value) =>
    commands.changeBookTalkCloudConsentSetting(value as string[]),
  // lva#320
  book_talk_relay_enabled: (value) =>
    commands.changeBookTalkRelaySetting(value as boolean),
  // M4-P4b
  meeting_semantic_search: (value) =>
    commands.changeMeetingSemanticSearchSetting(value as boolean),
  // Stimmprofile 2a
  meeting_voice_suggestions: (value) =>
    commands.changeMeetingVoiceSuggestionsSetting(value as boolean),
  // D3
  meeting_slide_vision: (value) =>
    commands.changeMeetingSlideVisionSetting(value as boolean),
  // M2-P2c2
  meeting_echo_cancellation: (value) =>
    commands.changeMeetingEchoCancellationSetting(
      value as MeetingEchoCancellation,
    ),
  // M2-P2d
  meeting_final_model: (value) =>
    commands.changeMeetingFinalModelSetting((value as string) || "auto"),
  // M5-P5c
  meeting_detect_mode: (value) =>
    commands.changeMeetingDetectModeSetting(value as DetectMode),
  meeting_detect_ignored_apps: (value) =>
    commands.changeMeetingDetectIgnoredAppsSetting((value as string[]) ?? []),
  // U7
  meeting_import_parallel: (value) =>
    commands.changeMeetingImportParallelSetting(value as number),
  audiobook_tempo: (value) =>
    commands.changeAudiobookTempoSetting(value as "gentle" | "balanced" | "fast"),
  // M3-P3c
  meeting_diarization: (value) =>
    commands.changeMeetingDiarizationSetting((value as string) || "auto"),
  // M6-P6c
  meeting_self_emails: (value) =>
    commands.changeMeetingSelfEmailsSetting((value as string[]) ?? []),
  // U8
  meeting_self_name: (value) =>
    commands.changeMeetingSelfNameSetting((value as string | null) ?? null),
  // Dokument-Export: Briefkopf fuer Word und PDF
  document_letterhead_id: (value) =>
    commands.changeDocumentLetterheadSetting((value as string) || "neutral"),
  // M5-P5b
  meeting_reminder_lead_s: (value) =>
    commands.changeMeetingReminderLeadSetting(value as number),
  meeting_reminder_all_events: (value) =>
    commands.changeMeetingReminderAllEventsSetting(value as boolean),
  // G4 (#499)
  meeting_prep_enabled: (value) =>
    commands.changeMeetingPrepEnabledSetting(value as boolean),
  // lva#1476: Der Kern setzt dabei auch die Bestätigung, deshalb danach neu lesen.
  meeting_prep_prefetch: async (value) => {
    const ergebnis = await commands.changeMeetingPrepPrefetchSetting(
      value as boolean,
    );
    await useSettingsStore.getState().refreshSettings();
    return ergebnis;
  },
  // M5-P5f
  calendar_graph_client_id: (value) =>
    commands.changeCalendarGraphClientIdSetting(
      (value as string | null) ?? null,
    ),
  calendar_graph_tenant: (value) =>
    commands.changeCalendarGraphTenantSetting((value as string | null) ?? null),
  // G2 (#497): Hinweis an Teilnehmende. Ein Fehler des Kerns muss werfen, sonst
  // bliebe der nicht gespeicherte Wert sichtbar.
  meeting_notice: async (value) => {
    const r = await commands.changeMeetingNoticeSetting(
      value as MeetingNoticeSettings,
    );
    if (r.status === "error") throw new Error(r.error);
  },
  // M6-P6e
  meeting_mcp_enabled: (value) =>
    commands.changeMeetingMcpEnabledSetting(value as boolean),
  meeting_mcp_include_transcript: (value) =>
    commands.changeMeetingMcpIncludeTranscriptSetting(value as boolean),
  // G9a-2 (lva#578): „Eigene Domänen“ speichert MeetingAiReleaseSettings selbst (Rückgabe der
  // abgelehnten Einträge); hier nur der Schalter.
  meeting_cloud_with_externals: (value) =>
    commands.changeMeetingCloudWithExternalsSetting(value as boolean),
  // Sprachgespräch Stufe 2
  // lva#485: Ein Fehler des Kerns muss werfen, sonst bliebe der nicht gespeicherte Wert sichtbar
  // (und „Zugriff auf alle Inhalte“ meldete Erfolg).
  voice_call_read_transcripts: async (value) => {
    const r = await commands.changeVoiceCallReadTranscriptsSetting(
      value as boolean,
    );
    if (r.status === "error") throw new Error(r.error);
  },
  voice_call_knowledge: async (value) => {
    const r = await commands.changeVoiceCallKnowledgeSetting(value as string[]);
    if (r.status === "error") throw new Error(r.error);
  },
  // lva#396 N2: freigegebene Notizbuch-Abschnitte
  // Ein Fehler des Kerns muss werfen, sonst bliebe die nicht gespeicherte Auswahl sichtbar.
  voice_call_notebook_sections: async (value) => {
    const r = await commands.changeVoiceNotebookSectionsSetting(
      value as string[],
    );
    if (r.status === "error") throw new Error(r.error);
  },
  // ADR-0028 A2: Einstufung vor dem Modellaufruf
  assistent_einstufung_aktiv: (value) =>
    commands.changeAssistentEinstufungAktivSetting(value as boolean),
  // lva#325: globaler Sprachassistent
  voice_global_context_enabled: async (value) => {
    const r = await commands.changeVoiceGlobalContextEnabledSetting(
      value as boolean,
    );
    if (r.status === "error") throw new Error(r.error);
  },
  // Sprachgespräch Stufe 3
  speech_learning_enabled: (value) =>
    commands.changeSpeechLearningEnabledSetting(value as boolean),
  speech_learning_auto_apply: (value) =>
    commands.changeSpeechLearningAutoApplySetting(value as boolean),
  // A2 (YouTube)
  meeting_youtube_private: (value) =>
    commands.changeMeetingYoutubePrivateSetting(value as boolean),
  meeting_youtube_tool_path: (value) =>
    commands.changeMeetingYoutubeToolPathSetting(
      (value as string | null) ?? null,
    ),
};

/** Reihenfolge der Lesevorgänge: jüngster begonnener und jüngster gesetzter. */
let lesung = 0;
let gelesen = 0;

export const useSettingsStore = create<SettingsStore>()(
  subscribeWithSelector((set, get) => ({
    settings: null,
    defaultSettings: null,
    isLoading: true,
    isUpdating: {},
    audioDevices: [],
    outputDevices: [],
    customSounds: { start: false, stop: false },
    postProcessModelOptions: {},

    // Internal setters
    setSettings: (settings) => set({ settings }),
    setDefaultSettings: (defaultSettings) => set({ defaultSettings }),
    setLoading: (isLoading) => set({ isLoading }),
    setUpdating: (key, updating) =>
      set((state) => ({
        isUpdating: { ...state.isUpdating, [key]: updating },
      })),
    setAudioDevices: (audioDevices) => set({ audioDevices }),
    setOutputDevices: (outputDevices) => set({ outputDevices }),
    setCustomSounds: (customSounds) => set({ customSounds }),

    // Getters
    getSetting: (key) => get().settings?.[key],
    isUpdatingKey: (key) => get().isUpdating[key] || false,

    // Load settings from store
    refreshSettings: async () => {
      const mein = ++lesung;
      try {
        const result = await commands.getAppSettings();
        // Eine ältere Antwort darf einen neueren Stand nicht überschreiben.
        if (mein < gelesen) return false;
        if (result.status === "ok") {
          gelesen = mein;
          const settings = result.data;
          const normalizedSettings: Settings = {
            ...settings,
            always_on_microphone: settings.always_on_microphone ?? false,
            selected_microphone: settings.selected_microphone ?? "Default",
            clamshell_microphone: settings.clamshell_microphone ?? "Default",
            selected_output_device:
              settings.selected_output_device ?? "Default",
          };
          set({ settings: normalizedSettings, isLoading: false });
          return true;
        } else {
          console.error("Failed to load settings:", result.error);
          set({ isLoading: false });
        }
      } catch (error) {
        console.error("Failed to load settings:", error);
        set({ isLoading: false });
      }
      return false;
    },

    // Load audio devices
    refreshAudioDevices: async () => {
      try {
        const result = await commands.getAvailableMicrophones();
        if (result.status === "ok") {
          const devicesWithDefault = [
            DEFAULT_AUDIO_DEVICE,
            ...result.data.filter(
              (d) => d.name !== "Default" && d.name !== "default",
            ),
          ];
          set({ audioDevices: devicesWithDefault });
        } else {
          set({ audioDevices: [DEFAULT_AUDIO_DEVICE] });
        }
      } catch (error) {
        console.error("Failed to load audio devices:", error);
        set({ audioDevices: [DEFAULT_AUDIO_DEVICE] });
      }
    },

    // Load output devices
    refreshOutputDevices: async () => {
      try {
        const result = await commands.getAvailableOutputDevices();
        if (result.status === "ok") {
          const devicesWithDefault = [
            DEFAULT_AUDIO_DEVICE,
            ...result.data.filter(
              (d) => d.name !== "Default" && d.name !== "default",
            ),
          ];
          set({ outputDevices: devicesWithDefault });
        } else {
          set({ outputDevices: [DEFAULT_AUDIO_DEVICE] });
        }
      } catch (error) {
        console.error("Failed to load output devices:", error);
        set({ outputDevices: [DEFAULT_AUDIO_DEVICE] });
      }
    },

    // Play a test sound
    playTestSound: async (soundType: "start" | "stop") => {
      try {
        await commands.playTestSound(soundType);
      } catch (error) {
        console.error(`Failed to play test sound (${soundType}):`, error);
      }
    },

    checkCustomSounds: async () => {
      try {
        const sounds = await commands.checkCustomSounds();
        get().setCustomSounds(sounds);
      } catch (error) {
        console.error("Failed to check custom sounds:", error);
      }
    },

    // Update a specific setting
    updateSetting: async <K extends keyof Settings>(
      key: K,
      value: Settings[K],
    ) => {
      const { settings, setUpdating } = get();
      const updateKey = String(key);
      const originalValue = settings?.[key];

      setUpdating(updateKey, true);

      try {
        set((state) => ({
          settings: state.settings ? { ...state.settings, [key]: value } : null,
        }));

        const updater = settingUpdaters[key];
        if (updater) {
          const ergebnis = await updater(value);
          // Firmenrichtlinie (lva#882): eine gesperrte Einstellung lehnt das
          // Backend mit `richtlinie:<schalter>: …` ab. Dann den alten Wert
          // zeigen und sagen, warum; andere Fehler bleiben wie bisher.
          const fehler =
            ergebnis &&
            typeof ergebnis === "object" &&
            "status" in ergebnis &&
            ergebnis.status === "error" &&
            "error" in ergebnis
              ? ergebnis.error
              : null;
          const meldung = richtlinienText((k) => i18n.t(k), fehler);
          if (meldung) {
            toast.warning(meldung);
            throw new Error(meldung);
          }
        } else if (key !== "bindings" && key !== "selected_model") {
          console.warn(`No handler for setting: ${String(key)}`);
        }
      } catch (error) {
        console.error(`Failed to update setting ${String(key)}:`, error);
        // Nur diesen Schlüssel zurücksetzen und nur, wenn noch dieser Wert gilt: ein spätes
        // Scheitern darf weder eine neuere Änderung desselben Schlüssels noch andere Schlüssel
        // überschreiben (Codex lva#418).
        set((state) =>
          state.settings && state.settings[key] === value
            ? { settings: { ...state.settings, [key]: originalValue } }
            : {},
        );
      } finally {
        setUpdating(updateKey, false);
      }
    },

    // Reset a setting to its default value
    resetSetting: async (key) => {
      const { defaultSettings } = get();
      if (defaultSettings) {
        const defaultValue = defaultSettings[key];
        if (defaultValue !== undefined) {
          await get().updateSetting(key, defaultValue as any);
        }
      }
    },

    // Update a specific binding
    updateBinding: async (id, binding) => {
      const { settings, setUpdating } = get();
      const updateKey = `binding_${id}`;
      const originalBinding = settings?.bindings?.[id]?.current_binding;

      setUpdating(updateKey, true);

      try {
        // Optimistic update
        set((state) => ({
          settings: state.settings
            ? {
                ...state.settings,
                bindings: {
                  ...state.settings.bindings,
                  [id]: {
                    ...state.settings.bindings?.[id]!,
                    current_binding: binding,
                  },
                },
              }
            : null,
        }));

        const result = await commands.changeBinding(id, binding);

        // Check if the command executed successfully
        if (result.status === "error") {
          throw new Error(result.error);
        }

        // Check if the binding change was successful
        if (!result.data.success) {
          throw new Error(result.data.error || "Failed to update binding");
        }
      } catch (error) {
        console.error(`Failed to update binding ${id}:`, error);

        // Rollback on error
        if (originalBinding && get().settings) {
          set((state) => ({
            settings: state.settings
              ? {
                  ...state.settings,
                  bindings: {
                    ...state.settings.bindings,
                    [id]: {
                      ...state.settings.bindings?.[id]!,
                      current_binding: originalBinding,
                    },
                  },
                }
              : null,
          }));
        }

        // Re-throw to let the caller know it failed
        throw error;
      } finally {
        setUpdating(updateKey, false);
      }
    },

    // Reset a specific binding
    resetBinding: async (id) => {
      const { setUpdating, refreshSettings } = get();
      const updateKey = `binding_${id}`;

      setUpdating(updateKey, true);

      try {
        await commands.resetBinding(id);
        await refreshSettings();
      } catch (error) {
        console.error(`Failed to reset binding ${id}:`, error);
      } finally {
        setUpdating(updateKey, false);
      }
    },

    setPostProcessProvider: async (providerId) => {
      const {
        settings,
        setUpdating,
        refreshSettings,
        setPostProcessModelOptions,
      } = get();
      const updateKey = "post_process_provider_id";
      const previousId = settings?.post_process_provider_id ?? null;

      setUpdating(updateKey, true);

      if (settings) {
        set((state) => ({
          settings: state.settings
            ? { ...state.settings, post_process_provider_id: providerId }
            : null,
        }));
      }

      // Clear cached model options for the new provider so the dropdown
      // doesn't show stale models from a previous fetch or base_url.
      setPostProcessModelOptions(providerId, []);

      try {
        await commands.setPostProcessProvider(providerId);
        await refreshSettings();
      } catch (error) {
        console.error("Failed to set post-process provider:", error);
        if (previousId !== null) {
          set((state) => ({
            settings: state.settings
              ? { ...state.settings, post_process_provider_id: previousId }
              : null,
          }));
        }
      } finally {
        setUpdating(updateKey, false);
      }
    },

    // Generic updater for post-processing provider settings
    updatePostProcessSetting: async (
      settingType: "base_url" | "api_key" | "model",
      providerId: string,
      value: string,
    ) => {
      const { setUpdating, refreshSettings } = get();
      const updateKey = `post_process_${settingType}:${providerId}`;

      setUpdating(updateKey, true);

      try {
        if (settingType === "base_url") {
          await commands.changePostProcessBaseUrlSetting(providerId, value);
        } else if (settingType === "api_key") {
          await commands.changePostProcessApiKeySetting(providerId, value);
        } else if (settingType === "model") {
          await commands.changePostProcessModelSetting(providerId, value);
        }
        await refreshSettings();
      } catch (error) {
        console.error(
          `Failed to update post-process ${settingType.replace("_", " ")}:`,
          error,
        );
      } finally {
        setUpdating(updateKey, false);
      }
    },

    updatePostProcessBaseUrl: async (providerId, baseUrl) => {
      const { setUpdating, refreshSettings } = get();
      const updateKey = `post_process_base_url:${providerId}`;

      setUpdating(updateKey, true);

      try {
        // Persist the new base URL first.
        const urlResult = await commands.changePostProcessBaseUrlSetting(
          providerId,
          baseUrl,
        );
        if (urlResult.status === "error") {
          console.error("Failed to persist base URL:", urlResult.error);
          return;
        }

        // Reset the stored model since the previous value is almost certainly
        // invalid for the new endpoint (e.g. switching Custom from Groq to
        // Cerebras). Only proceed if the reset succeeds.
        const modelResult = await commands.changePostProcessModelSetting(
          providerId,
          "",
        );
        if (modelResult.status === "error") {
          console.error("Failed to reset model setting:", modelResult.error);
          return;
        }

        // Clear cached model options only after both backend writes succeed.
        set((state) => ({
          postProcessModelOptions: {
            ...state.postProcessModelOptions,
            [providerId]: [],
          },
        }));

        // Single refresh after both backend writes.
        await refreshSettings();
      } catch (error) {
        console.error("Failed to update post-process base URL:", error);
      } finally {
        setUpdating(updateKey, false);
      }
    },

    updatePostProcessApiKey: async (providerId, apiKey) => {
      // Clear cached models when API key changes - user should click refresh after
      set((state) => ({
        postProcessModelOptions: {
          ...state.postProcessModelOptions,
          [providerId]: [],
        },
      }));
      return get().updatePostProcessSetting("api_key", providerId, apiKey);
    },

    updatePostProcessModel: async (providerId, model) => {
      return get().updatePostProcessSetting("model", providerId, model);
    },

    fetchPostProcessModels: async (providerId) => {
      const updateKey = `post_process_models_fetch:${providerId}`;
      const { setUpdating, setPostProcessModelOptions } = get();

      setUpdating(updateKey, true);

      try {
        // Call Tauri backend command instead of fetch
        const result = await commands.fetchPostProcessModels(providerId);
        if (result.status === "ok") {
          setPostProcessModelOptions(providerId, result.data);
          return result.data;
        } else {
          console.error("Failed to fetch models:", result.error);
          return [];
        }
      } catch (error) {
        console.error("Failed to fetch models:", error);
        // Don't cache empty array on error - let user retry
        return [];
      } finally {
        setUpdating(updateKey, false);
      }
    },

    setPostProcessModelOptions: (providerId, models) =>
      set((state) => ({
        postProcessModelOptions: {
          ...state.postProcessModelOptions,
          [providerId]: models,
        },
      })),

    // Load default settings from Rust
    loadDefaultSettings: async () => {
      try {
        const result = await commands.getDefaultSettings();
        if (result.status === "ok") {
          set({ defaultSettings: result.data });
        } else {
          console.error("Failed to load default settings:", result.error);
        }
      } catch (error) {
        console.error("Failed to load default settings:", error);
      }
    },

    // Initialize everything
    initialize: async () => {
      const { refreshSettings, checkCustomSounds, loadDefaultSettings } = get();

      // Note: Audio devices are NOT refreshed here. The frontend (App.tsx)
      // is responsible for calling refreshAudioDevices/refreshOutputDevices
      // after onboarding completes. This avoids triggering permission dialogs
      // on macOS before the user is ready.
      await Promise.all([
        loadDefaultSettings(),
        refreshSettings(),
        checkCustomSounds(),
      ]);

      // Re-fetch settings when the backend changes them (e.g. language
      // reset during model switch). The backend is the source of truth.
      listen("model-state-changed", () => {
        get().refreshSettings();
      });
      // Die App hat einmalig die Vorgabestimme gewählt (Phonon mit Anton, sobald freigegeben
      // und eingerichtet): Stimmenwahl und Vorlesen zeigen sie sofort.
      // Kam das Ereignis schon vor dem Abonnieren (schneller Start), danach einmal nachlesen.
      void listen("tts-default-voice-applied", () => {
        get().refreshSettings();
      }).then(() => get().refreshSettings());
    },
  })),
);
