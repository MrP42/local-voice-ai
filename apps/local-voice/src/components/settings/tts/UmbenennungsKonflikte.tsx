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
 */
export const UmbenennungsKonflikte: React.FC = () => {
  const { t } = useTranslation();
  const [liste, setListe] = useState<UmbenennungsKonflikt[]>([]);
  const [laeuft, setLaeuft] = useState<string | null>(null);
  const [fehler, setFehler] = useState<Record<string, string>>({});
  const nr = useRef(0);
  const sperre = useRef(false);

  const laden = useCallback(async () => {
    const n = ++nr.current;
    try {
      const l = auspacken(await commands.projektUmbenennungskonflikte());
      if (n === nr.current) setListe(Array.isArray(l) ? l : []);
    } catch {
      // Nicht lesbar: nichts anzeigen statt raten; der nächste Anlass lädt neu.
    }
  }, []);
  useEffect(() => {
    void laden();
  }, [laden]);
  useProjekteMeldung("projekte", () => void laden());

  if (liste.length === 0) return null;

  const klaeren = async (k: UmbenennungsKonflikt, name: string) => {
    if (sperre.current || !k.projektName || !k.ordnerName) return;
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
      {liste.map((k) => {
        const klaerbar =
          !k.beschaedigt &&
          !!k.alt &&
          !!k.neu &&
          !!k.projektName &&
          !!k.ordnerName;
        return (
          <div
            key={k.projektId}
            role="group"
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
            <p className="m-0 mt-1">
              {klaerbar
                ? t("projekte.umbenennung.text", { alt: k.alt, neu: k.neu })
                : t("projekte.umbenennung.beschaedigt", {
                    name: k.projektName ?? k.ordnerName ?? k.alt ?? "",
                  })}
            </p>
            {klaerbar && (
              <div className="mt-2 flex flex-wrap gap-1.5">
                {[k.alt!, k.neu!].map((name, i) => (
                  <button
                    key={i}
                    type="button"
                    disabled={laeuft !== null}
                    data-testid="umbenennung-wahl"
                    onClick={() => void klaeren(k, name)}
                    className="min-h-9 max-sm:min-h-[44px] max-w-full truncate rounded-md border border-mid-gray/40 bg-background px-2.5 text-sm hover:bg-mid-gray/15 disabled:cursor-not-allowed disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary/60"
                  >
                    {t(
                      i === 0
                        ? "projekte.umbenennung.alt"
                        : "projekte.umbenennung.neu",
                      { name },
                    )}
                  </button>
                ))}
              </div>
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
