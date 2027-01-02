import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands } from "@/bindings";
import {
  altprotokolleVerwalten,
  nurLaeufe,
  useAltprotokolle,
} from "@/lib/altprotokolle";
import { Button } from "../../ui/Button";
import { SettingContainer } from "../../ui/SettingContainer";
import { PathDisplay } from "../../ui/PathDisplay";

interface LogDirectoryProps {
  descriptionMode?: "tooltip" | "inline";
  grouped?: boolean;
}

export const LogDirectory: React.FC<LogDirectoryProps> = ({
  descriptionMode = "tooltip",
  grouped = false,
}) => {
  const { t } = useTranslation();
  const [logDir, setLogDir] = useState<string>("");
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const { stand, fehler } = useAltprotokolle();
  const ungeprueft = stand?.ungeprueft ?? [];
  const laeufe = nurLaeufe(stand?.dateien ?? []);

  useEffect(() => {
    const loadLogDirectory = async () => {
      try {
        const result = await commands.getLogDirPath();
        if (result.status === "ok") {
          setLogDir(result.data);
        } else {
          setError(result.error);
        }
      } catch (err) {
        const errorMessage =
          err && typeof err === "object" && "message" in err
            ? String(err.message)
            : "Failed to load log directory";
        setError(errorMessage);
      } finally {
        setLoading(false);
      }
    };

    loadLogDirectory();
  }, []);

  const handleOpen = async () => {
    if (!logDir) return;
    try {
      await commands.openLogDir();
    } catch (openError) {
      console.error("Failed to open log directory:", openError);
    }
  };

  return (
    <SettingContainer
      title={t("settings.debug.logDirectory.title")}
      description={t("settings.debug.logDirectory.description")}
      descriptionMode={descriptionMode}
      grouped={grouped}
      layout="stacked"
    >
      {loading ? (
        <div className="animate-pulse">
          <div className="h-8 bg-gray-100 rounded" />
        </div>
      ) : error ? (
        <div className="p-3 bg-red-50 border border-red-200 rounded text-xs text-red-600">
          {t("errors.loadDirectory", { error })}
        </div>
      ) : (
        <PathDisplay path={logDir} onOpen={handleOpen} disabled={!logDir} />
      )}
      {(fehler ||
        ungeprueft.length > 0 ||
        !!stand?.dateien.length ||
        stand?.nachweis) && (
        <div
          data-testid="altprotokolle"
          className="mt-2 rounded-lg bg-yellow-500/10 p-3 text-sm"
        >
          <p className="font-medium">
            {t(laeufe ? "altprotokolle.laeufe.titel" : "altprotokolle.titel")}
          </p>
          <p>
            {t("altprotokolle.anzahl", { count: stand?.dateien.length ?? 0 })}
          </p>
          {(fehler || ungeprueft.length > 0) && (
            <p className="mt-2">{t("altprotokolle.ungeprueftText")}</p>
          )}
          {ungeprueft.length > 0 && (
            <ul className="list-disc ps-5">
              {ungeprueft.map((o) => (
                <li key={o.pfad + o.grund} className="break-all">
                  {o.pfad}
                </li>
              ))}
            </ul>
          )}
          {stand?.nachweis && (
            <p className="mt-2 break-all">
              {t("altprotokolle.nachweis", { pfad: stand.nachweis })}
            </p>
          )}
          {!!stand?.dateien.length && (
            <Button
              className="mt-2"
              variant="secondary"
              size="sm"
              onClick={() => altprotokolleVerwalten(true)}
            >
              {t(
                laeufe
                  ? "altprotokolle.laeufe.verwalten"
                  : "altprotokolle.verwalten",
              )}
            </Button>
          )}
        </div>
      )}
    </SettingContainer>
  );
};
