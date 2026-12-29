import React, { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { AlertTriangle } from "lucide-react";
import { commands, type UmbenennungsKonflikt } from "@/bindings";
import { auspacken, fehlerText } from "@/lib/projekte";
import { meldeProjekte, useProjekteMeldung } from "@/lib/projekteBus";

/**
 * Offene Umbenennungen eines Projekts (lva#1242, Codex 1337): Projekt und verknüpfter Ordner tragen
 * nach einem Absturz oder einem Gegenlauf verschiedene Namen. Die App wählt nie selbst; die Person
 * entscheidet zwischen den beiden vermerkten Namen. Fehlt ein Wert, ist der Vermerk beschädigt und
 * lässt sich hier nicht klären.
 *
 * Sichtbar ist immer der tatsächliche Stand (Projekt- und Ordnername) und je Wahl, welcher Name sich
 * ändert; ein dritter Name, der keiner der vermerkten ist, wird ausdrücklich als Verlust genannt.
 * Tragen mehrere Konflikte denselben Namen, steht die Projektkennung dabei. Lässt sich die Liste
 * nicht lesen, sind die Knöpfe gesperrt, bis sie wieder geladen ist.
 */
export const UmbenennungsKonflikte: React.FC = () => {
  const { t } = useTranslation();
  const [liste, setListe] = useState<UmbenennungsKonflikt[]>([]);
  const [laeuft, setLaeuft] = useState<string | null>(null);
  const [fehler, setFehler] = useState<Record<string, string>>({});
  const [ladefehler, setLadefehler] = useState(false);
  const nr = useRef(0);
  const sperre = useRef(false);

  const laden = useCallback(async () => {
    const n = ++nr.current;
    try {
      const l = auspacken(await commands.projektUmbenennungskonflikte());
      if (n !== nr.current) return;
      setListe(Array.isArray(l) ? l : []);
      setLadefehler(false);
    } catch {
      // Nicht lesbar: alte Knöpfe sperren statt auf einem alten Stand wählen lassen.
      if (n === nr.current) setLadefehler(true);
    }
  }, []);
  useEffect(() => {
    void laden();
  }, [laden]);
  useProjekteMeldung("projekte", () => void laden());

  if (liste.length === 0 && !ladefehler) return null;

  const gleichnamig = (k: UmbenennungsKonflikt) =>
    liste.some(
      (x) =>
        x.projektId !== k.projektId &&
        (x.projektName ?? x.ordnerName) === (k.projektName ?? k.ordnerName),
    );

  const aenderungen = (k: UmbenennungsKonflikt, name: string) => {
    const teile: string[] = [];
    if (k.projektName !== name)
      teile.push(
        t("projekte.umbenennung.aendertProjekt", {
          von: k.projektName,
          zu: name,
        }),
      );
    if (k.ordnerName !== name)
      teile.push(
        t("projekte.umbenennung.aendertOrdner", {
          von: k.ordnerName,
          zu: name,
        }),
      );
    return teile.length === 0
      ? t("projekte.umbenennung.aendertNichts")
      : t("projekte.umbenennung.aendert", { was: teile.join(", ") });
  };

  const klaeren = async (k: UmbenennungsKonflikt, name: string) => {
    if (sperre.current || ladefehler || !k.projektName || !k.ordnerName) return;
    sperre.current = true;
    setLaeuft(k.projektId);
    setFehler(({ [k.projektId]: _, ...rest }) => rest);
    try {
      auspacken(
        await commands.projektUmbenennungKlaeren(
          k.projektId,
          k.projektName,
          k.ordnerName,
          name,
        ),
      );
      meldeProjekte("projekte");
    } catch (e) {
      // Meist hat sich der Stand inzwischen geändert: neu laden, damit die Wahl zum Angezeigten passt.
      setFehler((f) => ({ ...f, [k.projektId]: fehlerText(e, t) }));
      void laden();
    } finally {
      sperre.current = false;
      setLaeuft(null);
    }
  };

  return (
    <section
      data-testid="umbenennung-konflikte"
      aria-label={t("projekte.umbenennung.titel")}
      className="mb-2 space-y-2"
    >
      {ladefehler && (
        <div
          role="alert"
          data-testid="umbenennung-ladefehler"
          className="rounded-lg border border-red-500/60 bg-red-500/10 p-2 text-sm text-text"
        >
          <p className="m-0">{t("projekte.umbenennung.ladefehler")}</p>
          <button
            type="button"
            onClick={() => void laden()}
            className="mt-1.5 min-h-9 max-sm:min-h-[44px] rounded-md border border-mid-gray/40 bg-background px-2.5 text-sm hover:bg-mid-gray/15 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary/60"
          >
            {t("projekte.umbenennung.erneut")}
          </button>
        </div>
      )}
      {liste.map((k) => {
        const klaerbar =
          !k.beschaedigt &&
          !!k.alt &&
          !!k.neu &&
          !!k.projektName &&
          !!k.ordnerName;
        const wahl = klaerbar ? [...new Set([k.alt!, k.neu!])] : [];
        // Ein Name, der keiner der vermerkten ist, geht bei jeder Wahl verloren.
        const verloren = klaerbar
          ? [...new Set([k.projektName!, k.ordnerName!])].filter(
              (n) => !wahl.includes(n),
            )
          : [];
        return (
          <div
            key={k.projektId}
            role="group"
            aria-label={k.projektName ?? k.ordnerName ?? k.projektId}
            data-testid="umbenennung-konflikt"
            data-projekt={k.projektId}
            className="rounded-lg border border-amber-500/60 bg-amber-500/10 p-2 text-sm text-text"
          >
            <p className="m-0 flex gap-1.5 font-semibold">
              <AlertTriangle
                width={16}
                height={16}
                aria-hidden="true"
                className="mt-0.5 shrink-0 text-amber-700 dark:text-amber-400"
              />
              {t("projekte.umbenennung.titel")}
            </p>
            {klaerbar ? (
              <>
                <p className="m-0 mt-1" data-testid="umbenennung-stand">
                  {k.projektName === k.ordnerName
                    ? t("projekte.umbenennung.gleich", { name: k.projektName })
                    : t("projekte.umbenennung.verschieden", {
                        projekt: k.projektName,
                        ordner: k.ordnerName,
                      })}{" "}
                  {t("projekte.umbenennung.vermerk", {
                    alt: k.alt,
                    neu: k.neu,
                  })}
                </p>
                {verloren.map((n) => (
                  <p
                    key={n}
                    data-testid="umbenennung-verlust"
                    className="m-0 mt-1 font-semibold text-amber-800 dark:text-amber-300"
                  >
                    {t("projekte.umbenennung.verlust", { name: n })}
                  </p>
                ))}
              </>
            ) : (
              <p className="m-0 mt-1">
                {t("projekte.umbenennung.beschaedigt", {
                  name: k.projektName ?? k.ordnerName ?? k.alt ?? "",
                })}
              </p>
            )}
            {gleichnamig(k) && (
              <p
                data-testid="umbenennung-kennung"
                className="m-0 mt-1 text-xs text-text/70"
              >
                {t("projekte.umbenennung.kennung", { id: k.projektId })}
              </p>
            )}
            {wahl.length > 0 && (
              <ul className="m-0 mt-2 list-none space-y-1.5 p-0">
                {wahl.map((name) => {
                  const hinweis = `umbenennung-${k.projektId}-${name === k.alt ? "alt" : "neu"}`;
                  return (
                    <li key={name} className="flex flex-col gap-0.5">
                      <button
                        type="button"
                        disabled={laeuft !== null || ladefehler}
                        aria-describedby={hinweis}
                        data-testid="umbenennung-wahl"
                        onClick={() => void klaeren(k, name)}
                        className="min-h-9 max-sm:min-h-[44px] max-w-full self-start truncate rounded-md border border-mid-gray/40 bg-background px-2.5 text-sm hover:bg-mid-gray/15 disabled:cursor-not-allowed disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary/60"
                      >
                        {t(
                          name === k.alt
                            ? "projekte.umbenennung.alt"
                            : "projekte.umbenennung.neu",
                          { name },
                        )}
                      </button>
                      <span
                        id={hinweis}
                        data-testid="umbenennung-folge"
                        className="text-xs text-text/70"
                      >
                        {aenderungen(k, name)}
                      </span>
                    </li>
                  );
                })}
              </ul>
            )}
            {fehler[k.projektId] && (
              <p
                role="alert"
                className="m-0 mt-1 text-red-700 dark:text-red-400"
              >
                {fehler[k.projektId]}
              </p>
            )}
          </div>
        );
      })}
    </section>
  );
};
