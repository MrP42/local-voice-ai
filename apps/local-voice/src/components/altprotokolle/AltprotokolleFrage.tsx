import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import {
  commands,
  type AltprotokollDatei,
  type AltprotokollGrund,
} from "@/bindings";
import {
  altprotokolleLesen,
  altprotokolleVerwalten,
  ausfuehren,
  useAltprotokolle,
} from "@/lib/altprotokolle";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";

/** Läuft die App tagelang, fällt die Frist auch ohne Neustart auf. */
const NACHSEHEN_MS = 6 * 60 * 60 * 1000;
const UNGEPRUEFT_GEMELDET = "lva-altprotokolle-ungeprueft-gemeldet";

interface Auswahl {
  liste: string;
  ids: number[];
}

/**
 * Fragt, was mit alten Protokollen geschehen soll (lva#1412): ausgewählte
 * löschen, bewusst behalten oder später entscheiden. Schließen zählt als
 * „Später“. Gelöscht wird erst nach der zweiten Bestätigung.
 */
export const AltprotokolleFrage: React.FC = () => {
  const { t, i18n } = useTranslation();
  const { stand, fehler, verwalten } = useAltprotokolle();
  const [geschlossen, setGeschlossen] = useState(false);
  const [auswahl, setAuswahl] = useState<Auswahl | null>(null);
  const [freigabe, setFreigabe] = useState<string | null>(null);
  const [laeuft, setLaeuft] = useState(false);

  const alle = stand?.dateien ?? [];
  const offene = alle.filter((d) => d.entscheidung === "offen");
  const gezeigt = verwalten ? alle : offene;
  const offen =
    gezeigt.length > 0 && (verwalten || (!!stand?.fragen && !geschlossen));

  useEffect(() => {
    void altprotokolleLesen();
  }, []);
  // Nichts mehr zu verwalten: Sonst ginge der Dialog bei der nächsten Datei ungefragt auf.
  const leer = stand?.dateien.length === 0;
  useEffect(() => {
    if (verwalten && leer) altprotokolleVerwalten(false);
  }, [verwalten, leer]);
  useEffect(() => {
    // Nicht, während jemand auswählt: Eine neue Liste verwirft die Auswahl.
    if (offen) return;
    const uhr = setInterval(() => {
      setGeschlossen(false);
      void altprotokolleLesen();
    }, NACHSEHEN_MS);
    return () => clearInterval(uhr);
  }, [offen]);

  // Ein Ordner, in den die App nicht sehen konnte: einmal melden, dauerhaft steht es beim Log-Verzeichnis.
  const ungeprueft = fehler ? "fehler" : JSON.stringify(stand?.ungeprueft);
  useEffect(() => {
    if (!fehler && !stand?.ungeprueft.length) return;
    if (localStorage.getItem(UNGEPRUEFT_GEMELDET) === ungeprueft) return;
    toast.warning(t("altprotokolle.ungeprueftTitel"), {
      id: "altprotokolle-ungeprueft",
      description: t("altprotokolle.ungeprueftText"),
      duration: Infinity,
      closeButton: true,
      onDismiss: () => localStorage.setItem(UNGEPRUEFT_GEMELDET, ungeprueft),
    });
    // `ungeprueft` steht für den Inhalt der Liste.
  }, [ungeprueft, t]);

  // Die Auswahl gehört zu einer Liste; nach jedem neuen Stand beginnt sie leer.
  const ids = auswahl && auswahl.liste === stand?.liste ? auswahl.ids : [];
  const gewaehlt = gezeigt.filter((d) => ids.includes(d.id));
  const umschalten = (id: number) =>
    stand &&
    setAuswahl({
      liste: stand.liste,
      ids: ids.includes(id) ? ids.filter((i) => i !== id) : [...ids, id],
    });

  /** Führt etwas mit der aktuellen Liste aus und zeigt danach den neuen Stand. */
  const entscheiden = async (
    tun: (liste: string) => Promise<AltprotokollGrund | null>,
  ) => {
    if (!stand) return;
    setLaeuft(true);
    const grund = await tun(stand.liste);
    await altprotokolleLesen();
    setLaeuft(false);
    if (grund)
      toast.error(t("altprotokolle.fehler"), {
        description: t(`altprotokolle.grund.${grund}`),
      });
  };

  const behalten = () =>
    entscheiden(async (liste) => {
      const r = await ausfuehren(commands.altprotokolleBehalten(liste, ids));
      return r.status === "error" ? r.error : null;
    });

  const spaeter = () => {
    setGeschlossen(true);
    altprotokolleVerwalten(false);
    // Was schon auf „Später“ steht, behält seine Frist.
    if (offene.length === 0) return;
    const betroffen = offene.map((d) => d.id);
    void entscheiden(async (liste) => {
      const r = await ausfuehren(
        commands.altprotokolleSpaeter(liste, betroffen),
      );
      return r.status === "error" ? r.error : null;
    });
  };

  const freigeben = async () => {
    if (!stand) return;
    setLaeuft(true);
    const r = await ausfuehren(
      commands.altprotokolleFreigeben(stand.liste, ids),
    );
    setLaeuft(false);
    if (r.status === "ok") setFreigabe(r.data);
    else void entscheiden(async () => r.error);
  };

  const loeschen = () =>
    entscheiden(async () => {
      const r = await ausfuehren(
        commands.altprotokolleLoeschen(freigabe ?? ""),
      );
      setFreigabe(null);
      if (r.status === "error") return r.error;
      const geblieben = r.data.filter((e) => e.grund);
      const geloescht = r.data.length - geblieben.length;
      if (geloescht > 0)
        toast.success(t("altprotokolle.geloescht", { count: geloescht }));
      if (geblieben.length > 0)
        toast.error(t("altprotokolle.geblieben", { count: geblieben.length }), {
          description: geblieben
            .map((e) => `${e.name}: ${t(`altprotokolle.grund.${e.grund}`)}`)
            .join("\n"),
          className: "whitespace-pre-line",
          duration: Infinity,
          closeButton: true,
        });
      return null;
    });

  const zahl = new Intl.NumberFormat(i18n.language, {
    maximumFractionDigits: 0,
  });
  const angaben = (d: AltprotokollDatei) =>
    t("altprotokolle.angaben", {
      kb: zahl.format(Math.max(1, d.groesse / 1000)),
      datum: new Date(d.geaendert).toLocaleString(i18n.language, {
        dateStyle: "medium",
        timeStyle: "short",
      }),
    });
  const loeschbar = gewaehlt.length > 0 && gewaehlt.every((d) => !d.hindernis);

  return (
    <>
      <Dialog
        open={offen && freigabe === null}
        className="max-w-2xl"
        title={t("altprotokolle.titel")}
        description={t("altprotokolle.text")}
        closeLabel={t("altprotokolle.spaeter")}
        contentFades={false}
        onOpenChange={spaeter}
        footer={
          <>
            {stand?.kann_loeschen && (
              <Button
                variant="danger-ghost"
                disabled={laeuft || !loeschbar}
                onClick={() => void freigeben()}
              >
                {t("altprotokolle.loeschen")}
              </Button>
            )}
            <Button
              variant="secondary"
              disabled={laeuft || gewaehlt.length === 0}
              onClick={() => void behalten()}
            >
              {t("altprotokolle.behalten")}
            </Button>
            <Button variant="secondary" disabled={laeuft} onClick={spaeter}>
              {t("altprotokolle.spaeter")}
            </Button>
          </>
        }
      >
        <ul className="divide-y divide-mid-gray/20 text-sm">
          {gezeigt.map((d) => (
            <li key={d.id} className="flex items-start gap-3 py-2">
              <label className="flex min-w-0 flex-1 cursor-pointer items-start gap-3">
                <input
                  type="checkbox"
                  className="mt-1 h-4 w-4 shrink-0"
                  checked={ids.includes(d.id)}
                  disabled={laeuft}
                  onChange={() => umschalten(d.id)}
                />
                <span className="min-w-0">
                  <span className="block font-medium break-all">{d.name}</span>
                  <span className="block break-all opacity-80">{d.ordner}</span>
                  <span className="block opacity-80">{angaben(d)}</span>
                  {d.entscheidung === "behalten" && (
                    <span className="block opacity-80">
                      {t("altprotokolle.wirdBehalten")}
                    </span>
                  )}
                  {d.abgebrochen && (
                    <span className="block">
                      {t("altprotokolle.abgebrochen")}
                    </span>
                  )}
                  {d.hindernis && stand?.kann_loeschen && (
                    <span className="block">
                      {t("altprotokolle.nichtLoeschbar", {
                        grund: t(`altprotokolle.grund.${d.hindernis}`),
                      })}
                    </span>
                  )}
                </span>
              </label>
              {(d.hindernis || !stand?.kann_loeschen) && (
                <Button
                  variant="ghost"
                  size="sm"
                  aria-label={t("altprotokolle.ordnerVon", { name: d.name })}
                  onClick={() =>
                    stand &&
                    void ausfuehren(
                      commands.altprotokolleOrdner(stand.liste, d.id),
                    )
                  }
                >
                  {t("altprotokolle.ordner")}
                </Button>
              )}
            </li>
          ))}
        </ul>
        {!stand?.kann_loeschen && (
          <p className="mt-2 text-sm">{t("altprotokolle.nurAnzeigen")}</p>
        )}
      </Dialog>
      <Dialog
        open={offen && freigabe !== null}
        alert
        className="max-w-md"
        title={t("altprotokolle.bestaetigenTitel")}
        description={t("altprotokolle.bestaetigenText", {
          count: gewaehlt.length,
        })}
        closeLabel={t("altprotokolle.zurueck")}
        showCloseButton={false}
        contentFades={false}
        onOpenChange={() => setFreigabe(null)}
        footer={
          <>
            <Button
              variant="danger"
              disabled={laeuft}
              onClick={() => void loeschen()}
            >
              {t("altprotokolle.endgueltig")}
            </Button>
            <Button
              variant="secondary"
              disabled={laeuft}
              onClick={() => setFreigabe(null)}
            >
              {t("altprotokolle.zurueck")}
            </Button>
          </>
        }
      >
        <ul className="list-disc ps-5 text-sm">
          {gewaehlt.map((d) => (
            <li key={d.id} className="break-all">
              {d.name}
              <span className="block opacity-80">{d.ordner}</span>
            </li>
          ))}
        </ul>
      </Dialog>
    </>
  );
};
