import { useState } from "react";
import { useTranslation } from "react-i18next";
import { platform } from "@tauri-apps/plugin-os";
import type { UntertitelQuelle } from "../../../bindings";
import { pruefen } from "../../../tools/untertitelLatenz";
import { SettingContainer } from "../../ui/SettingContainer";
import { Button } from "../../ui/Button";

/** Bewusst gestartete Hardware-Messung, keine dauerhaft gespeicherte Einstellung. */
export function UntertitelPruefstand() {
  const { t } = useTranslation();
  const [quelle, setQuelle] = useState<UntertitelQuelle>("mikrofon");
  const [laeuft, setLaeuft] = useState(false);
  const [bericht, setBericht] = useState("");
  const systemton = platform() === "windows";

  async function messen() {
    setLaeuft(true);
    setBericht("");
    try {
      const ergebnis = await pruefen(quelle);
      setBericht(
        t("untertitelPruefstand.ergebnis", {
          anzahl: ergebnis.anzahl,
          p50: ergebnis.p50_ms,
          p95: ergebnis.p95_ms,
          max: ergebnis.maximum_ms,
        }),
      );
    } catch (e) {
      setBericht(t("untertitelPruefstand.fehler", { code: String(e) }));
    } finally {
      setLaeuft(false);
    }
  }

  return (
    <SettingContainer
      title={t("untertitelPruefstand.quelle")}
      description={t("untertitelPruefstand.hinweis")}
      descriptionMode="inline"
      grouped={true}
      layout="stacked"
    >
      <div className="flex flex-wrap items-center gap-3">
        <select
          aria-label={t("untertitelPruefstand.quelle")}
          className="rounded border border-mid-gray/30 bg-background px-2 py-1 text-sm disabled:opacity-50"
          value={quelle}
          disabled={laeuft}
          onChange={(e) => setQuelle(e.target.value as UntertitelQuelle)}
        >
          <option value="mikrofon">{t("untertitelPruefstand.mikrofon")}</option>
          <option value="systemton" disabled={!systemton}>
            {t(
              systemton
                ? "untertitelPruefstand.systemton"
                : "untertitelPruefstand.systemtonNichtVerfuegbar",
            )}
          </option>
        </select>
        <Button
          variant="secondary"
          size="md"
          disabled={laeuft}
          onClick={() => void messen()}
        >
          {t(
            laeuft
              ? "untertitelPruefstand.laeuft"
              : "untertitelPruefstand.starten",
          )}
        </Button>
      </div>
      <p role="status" className="text-sm">
        {bericht}
      </p>
    </SettingContainer>
  );
}
