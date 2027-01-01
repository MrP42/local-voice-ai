import React, { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Check, CircleHelp, Folder } from "lucide-react";
import { toast } from "sonner";
import { fehlerText } from "@/lib/projekte";
import {
  PROJEKT_FARBEN,
  bekannteFarbe,
  gleicheAussehenAb,
  hoereAufAussehen,
  projektFarbe,
  speichereAussehen,
  useAussehenStand,
  type Aussehen,
} from "@/lib/projektAussehen";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { PROJEKT_SYMBOLE, eigenesSymbol } from "./ProjektSymbol";

const KEIN_ZIEL = { id: "", title: "", symbol: null, farbe: null };

/** Kennung für „keine Wahl“; gespeicherte Schlüssel enthalten nie `:`. */
const STANDARD = ":standard";

/** Gespeichert, nur die Sicherungskopie fehlt: Hinweis statt Fehler. */
const NUR_SICHERUNG = /^projekte\.aussehen\.sicherung\b/;

/** Eine Auswahlgruppe: ein Tabstopp, Pfeiltasten wandern und wählen. */
const Gruppe: React.FC<{
  label: string;
  werte: (string | null)[];
  wert: string | null;
  name: (wert: string | null) => string;
  onWahl: (wert: string | null) => void;
  bild: (wert: string | null, gewaehlt: boolean) => React.ReactNode;
  testId: string;
  /** Name sichtbar unter dem Bild (Farben allein sind nicht unterscheidbar). */
  namenZeigen?: boolean;
}> = ({
  label,
  werte,
  wert,
  name,
  onWahl,
  bild,
  testId,
  namenZeigen = false,
}) => {
  const ref = useRef<HTMLDivElement>(null);
  const aktiv = Math.max(0, werte.indexOf(wert));
  const onKeyDown = (e: React.KeyboardEvent) => {
    const schritt =
      e.key === "ArrowRight" || e.key === "ArrowDown"
        ? 1
        : e.key === "ArrowLeft" || e.key === "ArrowUp"
          ? -1
          : 0;
    if (!schritt) return;
    e.preventDefault();
    const neu = (aktiv + schritt + werte.length) % werte.length;
    onWahl(werte[neu]);
    ref.current?.querySelectorAll<HTMLElement>('[role="radio"]')[neu]?.focus();
  };
  return (
    <div className="space-y-1">
      <span className="block text-sm font-medium" aria-hidden="true">
        {label}
      </span>
      <div
        ref={ref}
        role="radiogroup"
        aria-label={label}
        data-testid={testId}
        onKeyDown={onKeyDown}
        className={`grid gap-1 ${
          namenZeigen
            ? "grid-cols-[repeat(auto-fill,minmax(88px,1fr))]"
            : "grid-cols-[repeat(auto-fill,minmax(44px,1fr))]"
        }`}
      >
        {werte.map((w, i) => {
          const gewaehlt = i === aktiv;
          return (
            <button
              key={w ?? STANDARD}
              type="button"
              role="radio"
              aria-checked={gewaehlt}
              aria-label={name(w)}
              title={name(w)}
              data-wert={w ?? STANDARD}
              tabIndex={gewaehlt ? 0 : -1}
              onClick={() => onWahl(w)}
              className={`${namenZeigen ? "flex w-full flex-col items-center gap-0.5 px-0.5 py-1" : "grid h-[44px] w-[44px] place-items-center"} cursor-pointer rounded-lg border-2 transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary ${
                gewaehlt
                  ? "border-text/80 bg-mid-gray/15"
                  : "border-transparent hover:bg-mid-gray/15"
              }`}
            >
              {bild(w, gewaehlt)}
              {namenZeigen && (
                <span className="max-w-full text-center text-xs break-words hyphens-auto">
                  {name(w)}
                </span>
              )}
            </button>
          );
        })}
      </div>
    </div>
  );
};

/**
 * Dialog „Symbol und Farbe“ (lva#1418), einmal in der App eingehängt und über
 * `bearbeiteAussehen` aus jedem Modul geöffnet. Hört auch auf das Ereignis des
 * Kerns, damit andere Fenster die Änderung sofort zeigen.
 */
export const AussehenDialog: React.FC = () => {
  const { t } = useTranslation();
  const offenesZiel = useAussehenStand((s) => s.ziel);
  // Der Dialog bleibt immer eingehängt: nur so merkt er sich den Auslöser und
  // gibt ihm beim Schließen den Fokus zurück.
  const letztes = useRef(offenesZiel ?? KEIN_ZIEL);
  if (offenesZiel) letztes.current = offenesZiel;
  const ziel = letztes.current;
  const schliessen = useAussehenStand((s) => s.schliessen);
  const [wahl, setWahl] = useState<Aussehen>({ symbol: null, farbe: null });
  const [fehler, setFehler] = useState<string | null>(null);
  const [laeuft, setLaeuft] = useState(false);

  useEffect(() => hoereAufAussehen(), []);

  const lesefehler = useAussehenStand((s) => s.lesefehler);
  useEffect(() => {
    if (!lesefehler) return;
    toast.error(fehlerText(lesefehler, t), { id: "aussehen-lesefehler" });
    useAussehenStand.setState({ lesefehler: null });
  }, [lesefehler, t]);

  useEffect(() => {
    if (!offenesZiel) return;
    setWahl({ symbol: offenesZiel.symbol, farbe: offenesZiel.farbe });
    setFehler(null);
  }, [offenesZiel]);

  const speichern = async () => {
    setLaeuft(true);
    setFehler(null);
    try {
      await speichereAussehen(ziel.id, wahl);
    } catch (x) {
      const roh = x instanceof Error ? x.message : String(x);
      if (!NUR_SICHERUNG.test(roh)) {
        setFehler(fehlerText(x, t));
        setLaeuft(false);
        return;
      }
      toast.warning(fehlerText(x, t));
    }
    // Den neuen Stand bringt das Ereignis des Kerns, nicht diese Antwort: ein
    // anderes Fenster kann inzwischen schon wieder gespeichert haben. Falls das
    // Ereignis verloren ging, holt ihn der Abgleich.
    void gleicheAussehenAb();
    setLaeuft(false);
    schliessen();
  };

  // Schlüssel aus einer neueren Version bleiben wählbar, sonst ginge beim
  // Ändern der Farbe das Symbol verloren (und umgekehrt).
  const fremdesSymbol = eigenesSymbol(ziel.symbol) ? null : ziel.symbol;
  const fremdeFarbe =
    ziel.farbe && !bekannteFarbe(ziel.farbe) ? ziel.farbe : null;
  const farbe = projektFarbe(ziel.id, wahl.farbe);
  const Vorschau = eigenesSymbol(wahl.symbol) ?? Folder;
  return (
    <Dialog
      open={offenesZiel !== null}
      onOpenChange={(offen) => {
        if (!offen) schliessen();
      }}
      title={t("projektAussehen.titel")}
      description={t("projektAussehen.text")}
      closeLabel={t("projektAussehen.abbrechen")}
      dismissible={!laeuft}
      contentFades={false}
      className="max-w-lg"
      footer={
        <>
          <Button
            variant="primary"
            disabled={laeuft}
            onClick={() => void speichern()}
            data-testid="aussehen-speichern"
          >
            {t("projektAussehen.speichern")}
          </Button>
          <Button variant="secondary" disabled={laeuft} onClick={schliessen}>
            {t("projektAussehen.abbrechen")}
          </Button>
        </>
      }
    >
      <div className="space-y-4" data-testid="aussehen-dialog">
        <div className="flex min-w-0 items-center gap-2 rounded-lg bg-mid-gray/10 px-3 py-2">
          <Vorschau
            width={20}
            height={20}
            aria-hidden="true"
            className="shrink-0"
            style={{ color: farbe }}
          />
          <span className="min-w-0 truncate text-sm font-semibold">
            {ziel.title}
          </span>
        </div>
        <Gruppe
          label={t("projektAussehen.symbol")}
          testId="aussehen-symbole"
          werte={[
            null,
            ...(fremdesSymbol ? [fremdesSymbol] : []),
            ...Object.keys(PROJEKT_SYMBOLE),
          ]}
          wert={wahl.symbol}
          name={(w) =>
            w && w === fremdesSymbol
              ? t("projektAussehen.unbekannt")
              : t(`projektAussehen.symbole.${w ?? "standard"}`)
          }
          onWahl={(symbol) => setWahl((a) => ({ ...a, symbol }))}
          bild={(w) => {
            const Icon = eigenesSymbol(w) ?? (w ? CircleHelp : Folder);
            return (
              <Icon
                width={20}
                height={20}
                aria-hidden="true"
                style={{ color: farbe }}
              />
            );
          }}
        />
        <Gruppe
          label={t("projektAussehen.farbe")}
          testId="aussehen-farben"
          namenZeigen
          werte={[
            null,
            ...(fremdeFarbe ? [fremdeFarbe] : []),
            ...PROJEKT_FARBEN,
          ]}
          wert={wahl.farbe}
          name={(w) =>
            w && w === fremdeFarbe
              ? t("projektAussehen.unbekannt")
              : t(`projektAussehen.farben.${w ?? "standard"}`)
          }
          onWahl={(f) => setWahl((a) => ({ ...a, farbe: f }))}
          bild={(w, gewaehlt) => (
            <span
              className="grid h-7 w-7 place-items-center rounded-full text-sm font-bold text-background"
              style={{ backgroundColor: projektFarbe(ziel.id, w) }}
            >
              {w !== null && w === fremdeFarbe && !gewaehlt && "?"}
              {w === null
                ? t("projektAussehen.automatischKurz")
                : gewaehlt && (
                    <Check width={16} height={16} aria-hidden="true" />
                  )}
            </span>
          )}
        />
        {fehler && (
          <p
            role="alert"
            className="text-sm text-[var(--colorPaletteRedForeground1)]"
          >
            {fehler}
          </p>
        )}
      </div>
    </Dialog>
  );
};
