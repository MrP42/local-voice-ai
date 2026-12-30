import React, { useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { CloudDownload, Trash2 } from "lucide-react";
import { commands, type LoeschEntscheidung } from "@/bindings";
import { Dialog } from "../ui/Dialog";
import { Button } from "../ui/Button";

const SAMMLUNGEN = [
  "page",
  "book",
  "progress",
  "bookmark",
  "settings",
] as const;

interface Props {
  /** Einträge aus `syncStatus().zur_entscheidung`: Schlüssel, gezeigte Kontorevision, Titel. */
  eintraege: LoeschEntscheidung[];
  /** Läuft gerade ein Abgleich? Dann nichts entscheiden. */
  gesperrt: boolean;
  /** Nach einer Entscheidung den Stand neu laden. */
  onEntschieden: () => void;
}

/**
 * Unklare Löschungen (PR 1312, Runde 4): Auf diesem Gerät gelöscht, im Konto
 * steht aber eine andere Fassung. Der Kern sendet die Löschung erst, wenn die
 * Person es hier ausdrücklich will; „Behalten“ holt die Kontofassung zurück.
 * Ohne Entscheidung bleibt alles, wie es ist.
 */
export const LoeschEntscheidungen: React.FC<Props> = ({
  eintraege,
  gesperrt,
  onEntschieden,
}) => {
  const { t } = useTranslation();
  const [laeuft, setLaeuft] = useState<string | null>(null);
  const [loeschen, setLoeschen] = useState<LoeschEntscheidung | null>(null);

  if (eintraege.length === 0) return null;

  const teile = ({ schluessel: k, titel }: LoeschEntscheidung) => {
    const i = k.indexOf("/");
    const sammlung = i < 0 ? "" : k.slice(0, i);
    const kennung = i < 0 ? k : k.slice(i + 1);
    const art = (SAMMLUNGEN as readonly string[]).includes(sammlung)
      ? t(`sync.entscheidung.art.${sammlung}`)
      : t("sync.entscheidung.art.andere");
    // Der Titel stammt aus dem entschlüsselten Abruf genau dieser Kontorevision.
    return { art, kennung, name: titel ?? t("sync.entscheidung.ohneTitel") };
  };

  // Beide Entscheidungen gelten nur für die gezeigte Kontorevision; der Kern weist
  // eine inzwischen andere Fassung ab.
  const entscheiden = async (e: LoeschEntscheidung, senden: boolean) => {
    setLaeuft(e.schluessel);
    let r: Awaited<ReturnType<typeof commands.syncBehalten>>;
    try {
      r = senden
        ? await commands.syncLoeschenSenden(e.schluessel, e.revision)
        : await commands.syncBehalten(e.schluessel, e.revision);
    } catch (e) {
      // Eine geworfene Ausnahme darf die Liste nicht dauerhaft sperren.
      r = { status: "error", error: String(e) };
    } finally {
      setLaeuft(null);
      setLoeschen(null);
    }
    if (r.status === "error") {
      toast.error(t("sync.entscheidung.fehler"), { description: r.error });
    } else {
      toast.success(
        senden
          ? t("sync.entscheidung.gesendet")
          : t("sync.entscheidung.behalten"),
      );
    }
    onEntschieden();
  };

  const offen = loeschen ? teile(loeschen) : null;

  return (
    <div
      className="px-4 py-3 space-y-2 text-sm"
      data-testid="sync-entscheidungen"
    >
      <div>
        <p className="font-medium">
          {t("sync.entscheidung.titel", { count: eintraege.length })}
        </p>
        <p className="text-text-muted">{t("sync.entscheidung.hinweis")}</p>
      </div>
      <ul className="divide-y divide-mid-gray/15 rounded-md border border-mid-gray/20">
        {eintraege.map((e) => {
          const { art, kennung, name } = teile(e);
          return (
            <li
              key={e.schluessel}
              className="flex flex-wrap items-center gap-x-3 gap-y-2 px-3 py-2"
              data-testid="sync-entscheidung"
            >
              <div className="min-w-0 flex-1">
                <p className="truncate" data-testid="sync-entscheidung-titel">
                  {art} · {name}
                </p>
                <p className="truncate text-text-muted">
                  {t("sync.entscheidung.zustand")} ·{" "}
                  {t("sync.entscheidung.fassung", { revision: e.revision })} ·{" "}
                  <span className="font-mono">{kennung}</span>
                </p>
              </div>
              <div className="flex flex-wrap items-center gap-1">
                <Button
                  variant="secondary"
                  size="sm"
                  className="max-sm:min-h-[44px] pointer-coarse:min-h-[44px]"
                  onClick={() => void entscheiden(e, false)}
                  disabled={gesperrt || !!laeuft}
                  title={t("sync.entscheidung.behaltenHinweis")}
                  data-testid="sync-entscheidung-behalten"
                >
                  <CloudDownload width={14} height={14} aria-hidden="true" />
                  {t("sync.entscheidung.behaltenKnopf")}
                </Button>
                <Button
                  variant="ghost"
                  size="sm"
                  className="max-sm:min-h-[44px] pointer-coarse:min-h-[44px]"
                  onClick={() => setLoeschen(e)}
                  disabled={gesperrt || !!laeuft}
                  title={t("sync.entscheidung.loeschenHinweis")}
                  data-testid="sync-entscheidung-loeschen"
                >
                  <Trash2 width={14} height={14} aria-hidden="true" />
                  {t("sync.entscheidung.loeschenKnopf")}
                </Button>
              </div>
            </li>
          );
        })}
      </ul>
      <Dialog
        open={!!loeschen}
        onOpenChange={(o) => !o && setLoeschen(null)}
        title={t("sync.entscheidung.loeschenTitel")}
        description={
          offen
            ? t("sync.entscheidung.loeschenText", {
                art: offen.art,
                kennung: offen.name,
                revision: loeschen?.revision,
              })
            : undefined
        }
        closeLabel={t("sync.abmelden.abbrechen")}
        className="max-w-md"
        footer={
          <>
            <Button
              className="max-sm:min-h-[44px] pointer-coarse:min-h-[44px]"
              variant="danger"
              onClick={() => loeschen && void entscheiden(loeschen, true)}
              disabled={gesperrt || !!laeuft}
              data-testid="sync-entscheidung-loeschen-bestaetigen"
            >
              {t("sync.entscheidung.loeschenKnopf")}
            </Button>
            <Button
              className="max-sm:min-h-[44px] pointer-coarse:min-h-[44px]"
              variant="secondary"
              onClick={() => setLoeschen(null)}
            >
              {t("sync.abmelden.abbrechen")}
            </Button>
          </>
        }
      >
        {null}
      </Dialog>
    </div>
  );
};
