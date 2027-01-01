import React, { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type LoeschErgebnis, type SuiteProjekt } from "@/bindings";
import { auspacken } from "@/lib/projekte";
import {
  kenntProjektordner,
  projektLoeschenMitOrdner,
  projektOrdnerVorschau,
  type OrdnerVerbleib,
  type OrdnerVorschau,
} from "../ablage/projektordner";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";

interface Props {
  suite: SuiteProjekt | null;
  open: boolean;
  onClose: () => void;
  /** `aktuell` ist falsch, wenn inzwischen ein anderes Projekt offen ist: dann nur noch Rückmeldung geben. */
  onGeloescht: (
    r: LoeschErgebnis,
    titel: string,
    aktuell: boolean,
  ) => Promise<void>;
  onFehler: (e: unknown, titel: string, aktuell: boolean) => void;
}

/**
 * Suite-Projekt löschen. Kennt der Kern Projektordner (Paket A1), fragt der Dialog nach dem Verbleib des
 * Ordners und gibt den gezeigten Stand mit. Ohne geprüften Stand lässt sich dann nichts löschen.
 */
export const ProjektLoeschenDialog: React.FC<Props> = ({
  suite,
  open,
  onClose,
  onGeloescht,
  onFehler,
}) => {
  const { t } = useTranslation();
  const [vorschau, setVorschau] = useState<OrdnerVorschau | "fehler" | null>(
    null,
  );
  const [verbleib, setVerbleib] = useState<OrdnerVerbleib>("behalten");
  const [geaendert, setGeaendert] = useState(false);
  const [laeuft, setLaeuft] = useState(false);
  const gesperrt = useRef(false);
  // Antworten einer früheren Anfrage (geschlossen, anderes Projekt, neu geladen) zählen nicht.
  const anfrage = useRef(0);
  // Eine Sitzung ist ein geöffneter Dialog zu genau einem Projekt. Löschantworten wirken nur in ihrer eigenen.
  const sitzung = useRef(0);

  const projektId = suite?.id ?? null;
  const mitOrdner = !!suite && kenntProjektordner(suite);

  const laden = useCallback(async (id: string) => {
    const nr = ++anfrage.current;
    setVorschau(null);
    setVerbleib("behalten");
    let neu: OrdnerVorschau | "fehler";
    try {
      neu = await projektOrdnerVorschau(id);
    } catch {
      neu = "fehler";
    }
    if (nr === anfrage.current) setVorschau(neu);
  }, []);

  useEffect(() => {
    setGeaendert(false);
    gesperrt.current = false;
    setLaeuft(false);
    if (open && projektId && mitOrdner) void laden(projektId);
    return () => {
      anfrage.current += 1;
      sitzung.current += 1;
    };
  }, [open, projektId, mitOrdner, laden]);

  const bereit =
    vorschau && vorschau !== "fehler" && vorschau.zustand === "bereit"
      ? vorschau
      : null;
  const frage = !!bereit && bereit.dateien + bereit.unterordner > 0;
  const unklar = mitOrdner && !!vorschau && !bereit;

  const loeschen = async () => {
    if (!suite || gesperrt.current || (mitOrdner && !bereit)) return;
    const { id, title } = suite;
    const nr = sitzung.current;
    const aktuell = () => nr === sitzung.current;
    gesperrt.current = true;
    setLaeuft(true);
    try {
      const r = bereit
        ? await projektLoeschenMitOrdner(
            id,
            // Ein nachweislich leerer Ordner geht ohne Frage in den Papierkorb.
            frage ? verbleib : "papierkorb",
            bereit.stand,
          )
        : auspacken(await commands.projektLoeschen(id, null, null));
      const hier = aktuell();
      if (hier) onClose();
      await onGeloescht(r, title, hier);
    } catch (e) {
      if (!aktuell()) {
        onFehler(e, title, false);
      } else if (
        bereit &&
        String(e).includes("ablage.projektordner_geaendert")
      ) {
        setGeaendert(true);
        await laden(id);
      } else {
        if (mitOrdner) onClose();
        onFehler(e, title, true);
      }
    } finally {
      if (aktuell()) {
        gesperrt.current = false;
        setLaeuft(false);
      }
    }
  };

  return (
    <Dialog
      open={open}
      onOpenChange={(o) => !o && !gesperrt.current && onClose()}
      title={t("projekte.seite.loeschenTitel")}
      closeLabel={t("projekte.seite.abbrechen")}
      footer={
        <>
          <Button variant="secondary" onClick={onClose} disabled={laeuft}>
            {t("projekte.seite.abbrechen")}
          </Button>
          <Button
            variant="danger"
            onClick={() => void loeschen()}
            disabled={laeuft || (mitOrdner && !bereit)}
          >
            {t("projekte.seite.loeschen")}
          </Button>
        </>
      }
    >
      <p className="text-sm text-text/80">
        {t("projekte.seite.loeschenText", { name: suite?.title ?? "" })}
      </p>
      {mitOrdner && (
        <div className="mt-4 text-sm" aria-live="polite">
          {geaendert && (
            <p className="mb-3 font-semibold">
              {t("ablage.fehler.projektordner_geaendert")}
            </p>
          )}
          {!vorschau && <p>{t("projekte.seite.ordnerPruefung")}</p>}
          {unklar && (
            <p data-testid="projekt-loeschen-unklar">
              {t("projekte.seite.ordnerUnklar")}
            </p>
          )}
          {frage && (
            <fieldset
              className="flex flex-col"
              disabled={laeuft}
              data-testid="projekt-loeschen-ordner"
            >
              <legend className="mb-1 font-semibold">
                {t("projekte.seite.ordnerFrage")}
              </legend>
              <p>
                {t("projekte.seite.ordnerInhalt", {
                  dateien: t("projekte.seite.ordnerDateien", {
                    count: bereit.dateien,
                  }),
                  unterordner: t("projekte.seite.ordnerUnterordner", {
                    count: bereit.unterordner,
                  }),
                })}
              </p>
              {(["behalten", "papierkorb"] as const).map((wahl) => (
                <label key={wahl} className="flex min-h-11 items-center gap-3">
                  <input
                    type="radio"
                    name="projekt-ordner-verbleib"
                    className="h-[18px] w-[18px] shrink-0"
                    checked={verbleib === wahl}
                    onChange={() => setVerbleib(wahl)}
                    data-testid={`projekt-ordner-${wahl}`}
                  />
                  <span>{t(`projekte.seite.ordner_${wahl}`)}</span>
                </label>
              ))}
            </fieldset>
          )}
        </div>
      )}
    </Dialog>
  );
};
