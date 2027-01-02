import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type Altbestand } from "@/bindings";
import { altbestandLesen } from "@/lib/altbestand";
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
  const [altbestand, setAltbestand] = useState<Altbestand | null>(null);

  useEffect(() => {
    void altbestandLesen().then(setAltbestand);
  }, []);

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
      {altbestand &&
        (altbestand.dateien.length > 0 || !altbestand.vollstaendig) && (
          <div
            data-testid="protokoll-altbestand"
            className="mt-2 rounded-lg bg-yellow-500/10 p-3 text-sm"
          >
            <p className="font-medium">
              {t("errors.protokoll.altbestand.title")}
            </p>
            <p>{t("errors.protokoll.altbestand.text")}</p>
            {!altbestand.vollstaendig && (
              <p className="mt-2">
                {t("errors.protokoll.altbestand.incomplete")}
              </p>
            )}
            {altbestand.dateien.length > 0 && (
              <>
                <p className="mt-2">{t("errors.protokoll.altbestand.files")}</p>
                <ul className="list-disc ps-5">
                  {altbestand.dateien.map((pfad) => (
                    <li key={pfad} className="break-all">
                      {pfad}
                    </li>
                  ))}
                </ul>
              </>
            )}
          </div>
        )}
    </SettingContainer>
  );
};
