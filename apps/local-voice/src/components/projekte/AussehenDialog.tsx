import React, { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { listen } from "@tauri-apps/api/event";
import { Check, Folder } from "lucide-react";
import { toast } from "sonner";
import { fehlerText } from "@/lib/projekte";
import {
  AUSSEHEN_EREIGNIS,
  PROJEKT_FARBEN,
  autoFarbe,
  farbWert,
  projektFarbe,
  speichereAussehen,
  useAussehenStand,
  type Aussehen,
} from "@/lib/projektAussehen";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { PROJEKT_SYMBOLE, eigenesSymbol } from "./ProjektSymbol";

const KEIN_ZIEL = { id: "", title: "", symbol: null, farbe: null };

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
}> = ({ label, werte, wert, name, onWahl, bild, testId }) => {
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
        className="grid grid-cols-[repeat(auto-fill,minmax(44px,1fr))] gap-1"
      >
        {werte.map((w, i) => {
          const gewaehlt = i === aktiv;
          return (
            <button
              key={w ?? "standard"}
              type="button"
              role="radio"
              aria-checked={gewaehlt}
              aria-label={name(w)}
              title={name(w)}
              data-wert={w ?? "standard"}
              tabIndex={gewaehlt ? 0 : -1}
              onClick={() => onWahl(w)}
              className={`grid h-[44px] w-[44px] cursor-pointer place-items-center rounded-lg border-2 transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary ${
                gewaehlt
                  ? "border-text/80 bg-mid-gray/15"
                  : "border-transparent hover:bg-mid-gray/15"
              }`}
            >
              {bild(w, gewaehlt)}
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

  useEffect(() => {
    const ab = listen<Aussehen & { id: string }>(AUSSEHEN_EREIGNIS, (e) => {
      const { id, symbol, farbe } = e.payload;
      useAussehenStand.getState().setzen(id, { symbol, farbe });
    });
    return () => void ab.then((f) => f()).catch(() => undefined);
  }, []);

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
    useAussehenStand.getState().setzen(ziel.id, wahl);
    setLaeuft(false);
    schliessen();
  };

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
          werte={[null, ...Object.keys(PROJEKT_SYMBOLE)]}
          wert={eigenesSymbol(wahl.symbol) ? wahl.symbol : null}
          name={(w) => t(`projektAussehen.symbole.${w ?? "standard"}`)}
          onWahl={(symbol) => setWahl((a) => ({ ...a, symbol }))}
          bild={(w) => {
            const Icon = eigenesSymbol(w) ?? Folder;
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
          werte={[null, ...PROJEKT_FARBEN]}
          wert={wahl.farbe}
          name={(w) => t(`projektAussehen.farben.${w ?? "standard"}`)}
          onWahl={(f) => setWahl((a) => ({ ...a, farbe: f }))}
          bild={(w, gewaehlt) => (
            <span
              className="grid h-7 w-7 place-items-center rounded-full text-sm font-bold text-background"
              style={{ backgroundColor: farbWert(w ?? autoFarbe(ziel.id)) }}
            >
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
