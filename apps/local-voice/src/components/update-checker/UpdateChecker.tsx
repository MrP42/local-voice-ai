import React, { useState, useEffect, useRef, useSyncExternalStore } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { check } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import type { Resource } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { ProgressBar } from "../shared";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { MarkdownContent } from "../whats-new/MarkdownContent";
import { useSettings } from "../../hooks/useSettings";
import { commands, type LocalUpdate } from "../../bindings";
import { useFirmenrichtlinie } from "../../hooks/useFirmenrichtlinie";
import { RELEASE_SEITE } from "../../lib/firmenrichtlinie";
import { useUpdatePolling } from "./useUpdatePolling";
import { sicherungZuruecknehmen, sichernVorEnde } from "../../lib/quitGuard";
import {
  type Angebot,
  beginUpdateInstallation,
  downloadUpdate,
  gleichesAngebot,
  leseAngebot,
  offeneFreigabe,
  pruefeOffeneFreigabe,
  releaseUpdateInstallation,
  sucheVerwaisteReservierung,
} from "./updateInstallation";
import { compareVersions, promptDue } from "./updatePolicy";

/** Wunsch aus dem Profilmenü ▸ Hilfe: jetzt nach Updates suchen. */
export const UPDATE_CHECK_EVENT = "lv-update-check";

interface UpdateCheckerProps {
  className?: string;
  /** Laufende Version; ein Klick darauf sucht nach Updates. */
  version: string;
  /** Statusleiste (ADR-0027 E7): Version nur zeigen, wenn ein Update
      bereitsteht oder gerade geprüft/installiert wird; sonst steht sie in
      „Über“. Gesucht wird weiter beim Start und auf Wunsch. */
  nurBeiUpdate?: boolean;
}

/**
 * Version in der Fußleiste: ein Klick sucht nach Updates (online und im lokalen
 * Ordner). Findet die Suche beim Start eine neuere Version, fragt ein Fenster,
 * ob sie installiert werden soll — mit den Release-Notes (online aus dem
 * Release, lokal aus `<installer>.notes.md`). Ohne Update steht nur die Version da.
 */
const UpdateChecker: React.FC<UpdateCheckerProps> = ({
  className = "",
  version,
  nurBeiUpdate = false,
}) => {
  const { t } = useTranslation();
  // Update checking state
  const [isChecking, setIsChecking] = useState(false);
  const [isInstalling, setIsInstalling] = useState(false);
  const [downloadProgress, setDownloadProgress] = useState(0);
  /** Abschnitt der Online-Installation für die Fußleiste (lva#869 H3). */
  const [installPhase, setInstallPhase] = useState<
    "laden" | "warten" | "installieren"
  >("laden");
  const [showUpToDate, setShowUpToDate] = useState(false);
  const [showPortableUpdateDialog, setShowPortableUpdateDialog] =
    useState(false);
  // Firmenprofil (lva#882): kein Selbstupdate. Die neue Version wird nur
  // angezeigt; installiert wird ueber die Release-Seite bzw. durch die IT.
  const selbstupdateGesperrt =
    useFirmenrichtlinie().gesperrt("kein_selbstupdate");
  // A newer installer in the configured local folder (see
  // LocalUpdateDirectory). Independent of the GitHub check: no network, no
  // signature, works for acceptance builds that never get published.
  const [localUpdateFound, setLocalUpdateFound] = useState<LocalUpdate | null>(
    null,
  );
  // Das GitHub-Update; mit seiner Version, damit lokal und online verglichen werden
  // koennen: es wird immer das NEUERE angeboten. Vorher gewann der lokale
  // Ordner unbesehen — 0.18.17 lokal verdeckte 0.19.0 auf GitHub (17.09.2026).
  const [angebot, setAngebot] = useState<Angebot | null>(null);
  /** Fenster „neue Version installieren?“. */
  const [dialogOpen, setDialogOpen] = useState(false);
  /** Automatische Nachfrage einmal je Version und Programmlauf. */
  const promptedRef = useRef(new Set<string>());
  /** Sofort gesetzt beim Klick auf „Jetzt installieren“: sperrt Doppelklick und
   *  das automatische Wiederöffnen, bevor der Zustand neu gezeichnet ist. */
  const installingRef = useRef(false);
  const [gateBelegt, setGateBelegt] = useState(true);
  const [verlauf, setVerlauf] = useState<Awaited<ReturnType<typeof commands.updateVerlauf>> | null>(null);
  const [aktualisiertAuf, setAktualisiertAuf] = useState<string | null>(null);
  const [aufschubRevision, setAufschubRevision] = useState(0);
  const installAbort = useRef(new AbortController());
  const installUpdateRef = useRef<(bestaetigt: Angebot) => Promise<void>>(
    async () => {},
  );
  const installLocalUpdateRef = useRef<() => Promise<void>>(async () => {});
  const checkingRef = useRef(false);
  const lastCheckRef = useRef(0);
  const localUpdate =
    localUpdateFound &&
    (angebot === null ||
      compareVersions(localUpdateFound.version, angebot.version) >= 0)
      ? localUpdateFound
      : null;

  const { settings, isLoading } = useSettings();
  const settingsLoaded = !isLoading && settings !== null;
  const updateChecksEnabled = settings?.update_checks_enabled ?? false;

  // Bleibt stehen, bis die Reservierung gelöst ist: solange startet keine Aufnahme (lva#1377).
  // Die Meldung trägt deren Kennung, eine neuere hat eine andere.
  const freigabeOffen = useSyncExternalStore(offeneFreigabe.abonnieren, offeneFreigabe.lesen);
  useEffect(() => {
    if (freigabeOffen === null) return;
    toast.error(t("footer.releaseFailed.title"), {
      id: `lv-update-release-${freigabeOffen}`,
      duration: Infinity,
      description: t("footer.releaseFailed.description"),
      action: {
        label: t("footer.releaseFailed.retry"),
        onClick: (event) => {
          // Sonst schließt der Klick die Meldung auch dann, wenn es wieder scheitert.
          event.preventDefault();
          void releaseUpdateInstallation(freigabeOffen);
        },
      },
    });
  }, [freigabeOffen, t]);
  useEffect(() => {
    if (freigabeOffen === null) return;
    return () => void toast.dismiss(`lv-update-release-${freigabeOffen}`);
  }, [freigabeOffen]);

  const upToDateTimeoutRef = useRef<ReturnType<typeof setTimeout>>();
  const isManualCheckRef = useRef(false);
  const groesseBekanntRef = useRef(false);

  useEffect(() => {
    installAbort.current = new AbortController();
    let alive = true;
    let revision = 0;
    const unlisten = listen<{ belegt: boolean }>("lv-update-gate", ({ payload }) => {
      revision++;
      if (alive) setGateBelegt(payload.belegt);
      void pruefeOffeneFreigabe();
    });
    const suche = new AbortController();
    void unlisten.then(async () => {
      void sucheVerwaisteReservierung(suche.signal);
      const seen = revision;
      const status = await commands.updateGateStatus().catch(() => null);
      if (alive && seen === revision) setGateBelegt(status?.status !== "ok" || (status.data?.belegt ?? true));
    });
    void commands.updateVerlauf().then((result) => {
      if (!alive) return;
      setVerlauf(result);
      if (result.status === "ok" && result.data.aktualisiert_auf) {
        setAktualisiertAuf(result.data.aktualisiert_auf);
        window.dispatchEvent(new CustomEvent("lv-update-installed", { detail: { version: result.data.aktualisiert_auf } }));
      }
    }).catch(() => setVerlauf(null));
    return () => {
      alive = false;
      suche.abort();
      installAbort.current.abort();
      void unlisten.then((fn) => fn());
    };
  }, []);

  useEffect(() => {
    // Wait for settings to load before doing anything
    if (!settingsLoaded) return;

    if (!updateChecksEnabled) {
      if (upToDateTimeoutRef.current) {
        clearTimeout(upToDateTimeoutRef.current);
      }
      setIsChecking(false);
      setAngebot(null);
      setShowUpToDate(false);
      // The local folder needs no network and no GitHub, so it is still
      // consulted when online checks are off.
      void checkLocalUpdate();
      const localUnlisten = listen("check-for-updates", () => {
        void versionClickRef.current();
      });
      return () => {
        localUnlisten.then((fn) => fn());
      };
    }

    // Listen for update check events
    const updateUnlisten = listen("check-for-updates", () => {
      handleManualUpdateCheck();
    });

    return () => {
      if (upToDateTimeoutRef.current) {
        clearTimeout(upToDateTimeoutRef.current);
      }
      updateUnlisten.then((fn) => fn());
    };
  }, [settingsLoaded, updateChecksEnabled]);

  const checkLocalUpdate = async (): Promise<boolean> => {
    try {
      const result = await commands.localUpdateCheck();
      const found = result.status === "ok" ? result.data : null;
      setLocalUpdateFound(found);
      return found !== null;
    } catch {
      console.error("update_local_check_failed");
      setLocalUpdateFound(null);
      return false;
    }
  };

  // Update checking functions
  const checkForUpdates = async () => {
    if (!updateChecksEnabled || checkingRef.current || isInstalling) return;
    checkingRef.current = true;
    lastCheckRef.current = Date.now();

    try {
      setIsChecking(true);
      // GitHub and the local folder are checked side by side; a failing
      // GitHub check (offline, unsigned release) must not hide a local one.
      const [update, hasLocal] = await Promise.all([
        commands
          .updateProxy()
          .catch(() => null)
          .then((proxy) => check(proxy ? { proxy } : undefined))
          .catch(() => {
            console.error("Failed to check for updates");
            return null;
          }),
        checkLocalUpdate(),
      ]);

      if (update) {
        setAngebot(await leseAngebot(update));
        setShowUpToDate(false);
        if (isManualCheckRef.current) {
          setDialogOpen(true);
        }
        await update.close();
      } else {
        setAngebot(null);

        if (isManualCheckRef.current && hasLocal) setDialogOpen(true);

        if (isManualCheckRef.current && !hasLocal) {
          setShowUpToDate(true);
          if (upToDateTimeoutRef.current) {
            clearTimeout(upToDateTimeoutRef.current);
          }
          upToDateTimeoutRef.current = setTimeout(() => {
            setShowUpToDate(false);
          }, 3000);
        }
      }
    } catch {
      console.error("Failed to check for updates");
    } finally {
      checkingRef.current = false;
      setIsChecking(false);
      isManualCheckRef.current = false;
    }
  };

  useUpdatePolling(settingsLoaded && updateChecksEnabled, checkForUpdates, lastCheckRef);

  const handleManualUpdateCheck = () => {
    if (!updateChecksEnabled) return;
    isManualCheckRef.current = true;
    checkForUpdates();
  };

  // „Nach Updates suchen“ im Profilmenü wirkt wie ein Klick auf die Version.
  const versionClickRef = useRef<() => Promise<void>>(async () => {});
  useEffect(() => {
    const onWunsch = () => void versionClickRef.current();
    window.addEventListener(UPDATE_CHECK_EVENT, onWunsch);
    return () => window.removeEventListener(UPDATE_CHECK_EVENT, onWunsch);
  }, []);

  /** Klick auf die Version: vorhandenes Update zeigen, sonst suchen. */
  const onVersionClick = async () => {
    if (isChecking || isInstalling) return;
    if (localUpdate || angebot) {
      setDialogOpen(true);
      return;
    }
    if (updateChecksEnabled) {
      handleManualUpdateCheck();
      return;
    }
    // Online-Suche aus: nur der lokale Ordner.
    const found = await checkLocalUpdate();
    if (found) {
      setDialogOpen(true);
    } else {
      setShowUpToDate(true);
      if (upToDateTimeoutRef.current) clearTimeout(upToDateTimeoutRef.current);
      upToDateTimeoutRef.current = setTimeout(
        () => setShowUpToDate(false),
        3000,
      );
    }
  };

  /** Sichtbare Meldung statt nur Konsole; "Erneut versuchen" startet den Vorgang neu. */
  const meldeInstallationFehler = (erneut: () => void, grund?: string) => {
    toast.error(t("footer.installFailed.title"), {
      id: "lv-update-install-failed",
      description: grund ?? t("footer.installFailed.description"),
      action: { label: t("footer.installFailed.retry"), onClick: erneut },
    });
  };

  const installLocalUpdate = async () => {
    if (!localUpdate || selbstupdateGesperrt || installingRef.current) return;
    installingRef.current = true;
    let versuch: number | null = null;
    let gescheitert = false;
    try {
      setIsInstalling(true);
      versuch = await beginUpdateInstallation(localUpdate.version, installAbort.current.signal);
      if (installAbort.current.signal.aborted) throw new Error("update_abgebrochen");
      const result = await commands.localUpdateInstall(localUpdate.path);
      if (result.status === "error") {
        console.error("update_local_install_failed");
        gescheitert = true;
      }
      // Der lokale Weg zeigt nur den Ordner; er beendet die App nicht.
    } catch {
      console.error("update_local_install_failed");
      gescheitert = !installAbort.current.signal.aborted;
    } finally {
      if (versuch !== null) await releaseUpdateInstallation(versuch);
      installingRef.current = false;
      setIsInstalling(false);
    }
    // Erst jetzt: vorher verfiele ein sofortiger Klick auf „Erneut versuchen“ (lva#1383).
    if (gescheitert) meldeInstallationFehler(() => void installLocalUpdateRef.current());
  };

  const installUpdate = async (bestaetigt: Angebot) => {
    if (!updateChecksEnabled || installingRef.current) return;
    // Vor dem ersten await: sonst ist das Fenster zu, isInstalling noch false,
    // und die automatische Nachfrage öffnet es sofort wieder (erster Klick
    // „verpuffte“, 29.11.2026).
    installingRef.current = true;
    setIsInstalling(true);
    setInstallPhase("laden");
    setDownloadProgress(0);
    groesseBekanntRef.current = false;

    let offen: string | null = null;
    let gesichert = false;
    let versuch: number | null = null;
    let candidate: Awaited<ReturnType<typeof check>> = null;
    let paket: Resource | null = null;
    try {
      const portable = await commands.isPortable();
      if (portable || selbstupdateGesperrt) {
        setShowPortableUpdateDialog(true);
        return;
      }
      const proxy = await commands.updateProxy().catch(() => null);
      const update = await check(proxy ? { proxy } : undefined);
      candidate = update;

      if (!update) {
        console.log("No update available during install attempt");
        return;
      }
      // Nur installieren, was im Fenster bestätigt wurde. Ist inzwischen etwas anderes
      // erschienen, auch unter derselben Version, zuerst das zeigen (lva#869, lva#1382).
      const aktuell = await leseAngebot(update);
      if (!gleichesAngebot(aktuell, bestaetigt)) {
        setAngebot(aktuell);
        setDialogOpen(true);
        toast.info(t("footer.updateGeaendert"), { id: "lv-update-geaendert" });
        return;
      }

      paket = await downloadUpdate(update.rid, bestaetigt.signatur, (geladen, gesamt) => {
        groesseBekanntRef.current = !!gesamt;
        // Ohne bekannte Größe nur neu zeichnen, damit „Wird heruntergeladen …“ erscheint.
        setDownloadProgress(
          gesamt ? Math.min(Math.round((geladen / gesamt) * 100), 100) : 0.5,
        );
      });
      // Herunterladen darf während einer Aufnahme laufen, Installieren beendet
      // die App: erst nach dem Ende der Aufnahme (lva#869).
      setInstallPhase("warten");
      versuch = await beginUpdateInstallation(update.version, installAbort.current.signal);
      setInstallPhase("installieren");
      if (installAbort.current.signal.aborted) throw new Error("update_abgebrochen");
      // Unter Windows beendet das Installieren die App sofort (lva#1367).
      offen = await sichernVorEnde();
      if (offen) throw new Error("update_ungesichert");
      gesichert = true;
      if (installAbort.current.signal.aborted) throw new Error("update_abgebrochen");
      // Ab hier gehört die Sperre dem Kern: er löst sie, wenn die Installation endet.
      const installed = await commands.updateInstallRun(
        update.rid,
        paket.rid,
        versuch,
        update.version,
      );
      if (installed.status === "error") throw new Error(installed.error);
      await relaunch();
    } catch {
      // Gesichert, aber nicht installiert: die App bleibt offen und muss bedienbar sein.
      if (gesichert) sicherungZuruecknehmen();
      if (versuch !== null) await releaseUpdateInstallation(versuch);
      console.error("Failed to install update");
      if (!installAbort.current.signal.aborted)
        meldeInstallationFehler(
          () => void installUpdateRef.current(bestaetigt),
          offen ?? undefined,
        );
    } finally {
      // Ohne zu warten: „Erneut versuchen“ steht schon da und muss sofort greifen (lva#1383).
      // Nach dem Installieren kennt der Kern das Paket nicht mehr.
      void paket?.close().catch(() => {});
      void candidate?.close().catch(() => console.error("update_resource_failed"));
      installingRef.current = false;
      setIsInstalling(false);
      setDownloadProgress(0);
    }
  };

  // Status neben der Version nur, solange etwas passiert.
  const getUpdateStatusText = (): string | null => {
    if (isInstalling && localUpdate) return t("footer.localInstalling");
    if (isInstalling) {
      if (installPhase === "installieren") return t("footer.installing");
      if (installPhase === "warten")
        return gateBelegt
          ? t("footer.waitingForRecording")
          : t("footer.installing");
      // Ohne Content-Length gibt es keinen Prozentwert: dann ohne Zahl.
      if (downloadProgress > 0 && !groesseBekanntRef.current)
        return t("footer.downloadingNoProgress");
      return downloadProgress > 0 && downloadProgress < 100
        ? t("footer.downloading", {
            progress: downloadProgress.toString().padStart(3),
          })
        : t("footer.preparing");
    }
    if (isChecking) return t("footer.checkingUpdates");
    if (showUpToDate) return t("footer.upToDate");
    return null;
  };

  const offered = localUpdate
    ? { version: localUpdate.version, notes: localUpdate.notes }
    : angebot;
  const offeredVersion = offered?.version ?? null;
  /** Patch ≥ 1 ist per Definition ein Hotfix (lva#869). */
  const istHotfix =
    !!offeredVersion &&
    /^\d+\.\d+\.[1-9]\d*$/.test(offeredVersion.replace(/^v/, ""));

  // „Aktualisiert auf X“ einmal nach dem Neustart melden (lva#869 H3).
  useEffect(() => {
    if (!aktualisiertAuf) return;
    toast.success(t("footer.updatedTo.title", { version: aktualisiertAuf }), {
      id: "lv-update-installed",
      description: t("footer.updatedTo.description"),
    });
  }, [aktualisiertAuf, t]);
  useEffect(() => {
    if (!offeredVersion || gateBelegt || isChecking || isInstalling || installingRef.current || dialogOpen || verlauf?.status !== "ok") return;
    const spaeter = verlauf.data.spaeter;
    if (spaeter?.version === offeredVersion && spaeter.bis > Date.now()) {
      // Nach einem Neustart weckt kein Online-Polling den lokalen Aufschub.
      const timer = setTimeout(() => {
        setAufschubRevision((revision) => revision + 1);
      }, Math.min(spaeter.bis - Date.now(), 2_147_483_647));
      return () => clearTimeout(timer);
    }
    if (!promptDue(offeredVersion, gateBelegt, promptedRef.current, spaeter, Date.now())) return;
    promptedRef.current.add(offeredVersion);
    setDialogOpen(true);
  }, [offeredVersion, gateBelegt, isChecking, isInstalling, dialogOpen, verlauf, aufschubRevision]);

  const spaeter = () => {
    setDialogOpen(false);
    if (!offeredVersion) return;
    const aufschub = { version: offeredVersion, bis: Date.now() + 4 * 60 * 60_000 };
    setVerlauf((alt) => alt?.status === "ok" ? { status: "ok", data: { ...alt.data, spaeter: aufschub } } : alt);
    void commands.updateSpaeter(aufschub.version, aufschub.bis).then((result) => {
      if (result.status === "error") console.error("update_speichern_failed");
    }).catch(() => console.error("update_speichern_failed"));
  };
  versionClickRef.current = onVersionClick;
  installUpdateRef.current = installUpdate;
  installLocalUpdateRef.current = installLocalUpdate;
  const status = getUpdateStatusText();
  const versionSichtbar =
    !!version && (!nurBeiUpdate || !!offered || isChecking || isInstalling);
  const versionTitle = offered
    ? t("footer.updateAvailableTitle", { version: offered.version })
    : t("footer.checkForUpdates");

  return (
    <>
      {showPortableUpdateDialog && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/50">
          <div className="bg-background border border-mid-gray/20 rounded-lg p-6 max-w-md w-full mx-4 space-y-4">
            <h2 className="text-base font-semibold">
              {t("footer.portableUpdateTitle")}
            </h2>
            <p className="text-sm text-text/70">
              {selbstupdateGesperrt
                ? t("firmenrichtlinie.gesperrt.kein_selbstupdate")
                : t("footer.portableUpdateMessage")}
            </p>
            <div className="flex gap-2 justify-end">
              <button
                className="px-3 py-1.5 text-sm rounded border border-mid-gray/20 hover:bg-mid-gray/10 transition-colors"
                onClick={() => setShowPortableUpdateDialog(false)}
              >
                {t("common.close")}
              </button>
              <button
                className="px-3 py-1.5 text-sm rounded bg-logo-primary text-on-accent hover:bg-logo-primary/80 transition-colors"
                onClick={() => {
                  openUrl(
                    "https://github.com/MrP42/local-voice-ai/releases/latest",
                  );
                  setShowPortableUpdateDialog(false);
                }}
              >
                {t("footer.portableUpdateButton")}
              </button>
            </div>
          </div>
        </div>
      )}
      {offered && (
        <Dialog
          open={dialogOpen}
          onOpenChange={(open) => { if (open) setDialogOpen(true); else spaeter(); }}
          title={t(
            istHotfix
              ? "footer.updateDialog.titleHotfix"
              : "footer.updateDialog.title",
            { version: offered.version },
          )}
          description={t("footer.updateDialog.description", {
            current: version,
            version: offered.version,
          })}
          closeLabel={t("footer.updateDialog.later")}
          footer={
            <>
              <Button variant="secondary" onClick={spaeter}>
                {t("footer.updateDialog.later")}
              </Button>
              {selbstupdateGesperrt ? (
                <Button
                  onClick={() => {
                    setDialogOpen(false);
                    void openUrl(RELEASE_SEITE);
                  }}
                  data-testid="update-release-seite"
                >
                  {t("footer.portableUpdateButton")}
                </Button>
              ) : (
                <Button
                  disabled={isInstalling}
                  onClick={() => {
                    if (installingRef.current) return;
                    // Diese Version gilt als gefragt: das Fenster bleibt zu.
                    promptedRef.current.add(offered.version);
                    setDialogOpen(false);
                    if (localUpdate) void installLocalUpdate();
                    else if (angebot) void installUpdate(angebot);
                  }}
                  data-testid="update-install"
                >
                  {t("footer.updateDialog.install")}
                </Button>
              )}
            </>
          }
        >
          {selbstupdateGesperrt && (
            <p className="mb-3 text-sm" data-testid="update-richtlinie">
              {t("firmenrichtlinie.gesperrt.kein_selbstupdate")}
            </p>
          )}
          {gateBelegt && !selbstupdateGesperrt && (
            <p
              className="mb-3 rounded-md bg-mid-gray/10 px-3 py-2 text-sm text-text/80"
              data-testid="update-wartet"
            >
              {t("footer.updateDialog.recordingActive")}
            </p>
          )}
          <h3 className="mb-1.5 text-xs font-semibold uppercase tracking-wide text-text/60">
            {t("footer.updateDialog.changes")}
          </h3>
          <div
            className="max-h-[50vh] overflow-y-auto text-sm"
            data-testid="update-notes"
          >
            {offered.notes ? (
              <MarkdownContent markdown={offered.notes} />
            ) : (
              <p className="text-text/60">{t("footer.updateDialog.noNotes")}</p>
            )}
          </div>
        </Dialog>
      )}
      <div className={`flex items-center gap-2 ${className}`} data-aktualisiert-auf={aktualisiertAuf ?? undefined}>
        {status && (
          <span
            className="text-text/60 tabular-nums"
            role="status"
            aria-live="polite"
          >
            {status}
          </span>
        )}
        {isInstalling &&
          installPhase === "laden" &&
          groesseBekanntRef.current &&
          downloadProgress > 0 &&
          downloadProgress < 100 && (
          <ProgressBar
            progress={[
              {
                id: "update",
                percentage: downloadProgress,
              },
            ]}
            size="large"
          />
        )}
        {versionSichtbar && (
          <button
            type="button"
            onClick={() => void onVersionClick()}
            disabled={isChecking || isInstalling}
            title={versionTitle}
            aria-label={`v${version}, ${versionTitle}`}
            className={`lv-status-btn tabular-nums transition-colors disabled:opacity-50 ${
              offered
                ? "text-logo-primary font-medium hover:text-logo-primary/80"
                : "text-text/60 hover:text-text/80"
            }`}
            data-testid="footer-version"
            data-angebot={offered ? "" : undefined}
          >
            {`v${version}`}
            {offered && (
              <span className="ms-1" aria-hidden="true">
                ↑
              </span>
            )}
          </button>
        )}
      </div>
    </>
  );
};

export default UpdateChecker;
