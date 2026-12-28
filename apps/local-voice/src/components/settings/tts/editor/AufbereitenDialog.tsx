import React, { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { commands } from "@/bindings";
import type { Aufbereitung, Dokument } from "@/bindings";
import { Button } from "../../../ui/Button";
import { Dialog } from "../../../ui/Dialog";
import { BuchKiBereich } from "./BuchKiBereich";
import { alsMutation } from "@/lib/mutationen";
import {
  anzeigeText,
  ergebnisText,
  fenster,
  gruppenUebersicht,
  kompensieren,
  sicherSchneiden,
  strukturVergleich,
  uebernahmeVerwerfen,
  vergleichSegmente,
} from "@/lib/reader/aufbereiten";

interface AufbereitenDialogProps {
  open: boolean;
  onOpenChange(open: boolean): void;
  dokument: Dokument;
  text: string;
  onApply(neuerText: string): void;
  readOnly?: boolean;
}

const REGELN = [
  "nfc",
  "ligaturen",
  "weiche_trennstriche",
  "anfuehrungszeichen",
  "gedankenstrich",
  "auslassung",
  "leerzeichen",
  "listen",
] as const;
const FEHLER = [
  "text_too_large",
  "unknown_rule",
  "unsupported_document",
  "wrong_status",
  "invalid_changes",
  "storage",
] as const;
/** Buchregeln (lva#976): laufen nur für Bücher, zusätzlich zu den Formatregeln. */
const BUCH_REGELN = [
  "buch_seitenzahl",
  "buch_kopfzeile",
  "buch_wasserzeichen",
  "buch_silbentrennung",
  "buch_umbruch",
] as const;
const PRO_SEITE = 20;
const TEXT_SEITE = 8000;

interface AktuellerEditor {
  aktiv: boolean;
  text: string;
  readOnly: boolean;
  dokument: Dokument;
  onApply(neuerText: string): void;
}

const AnzeigeText: React.FC<{ text: string }> = ({ text }) => {
  const { t } = useTranslation();
  const anzeige = anzeigeText(text);
  const hinweis = t("tts.aufbereiten.truncated", { length: anzeige.laenge });
  return (
    <span title={anzeige.gekuerzt ? hinweis : undefined}>
      {anzeige.text}
      {anzeige.gekuerzt && <span className="text-text-muted"> ({hinweis})</span>}
    </span>
  );
};

type KiAenderung = Aufbereitung["aenderungen"][number];

/** KI-Vorschläge je Gruppe (Reihenfolge des ersten Treffers), Status gemeinsam. */
function kiGruppieren(liste: readonly KiAenderung[]) {
  const gruppen = new Map<string, KiAenderung[]>();
  for (const a of liste) {
    const k = a.gruppe ?? a.id;
    gruppen.set(k, [...(gruppen.get(k) ?? []), a]);
  }
  return [...gruppen].map(([gruppe, aenderungen]) => {
    const status = aenderungen.every((a) => a.status === aenderungen[0].status)
      ? aenderungen[0].status
      : "gemischt";
    return { gruppe, aenderungen, status };
  });
}

/** Jede Öffnung beginnt mit allen Regeln und einem eigenen Entwurf. */
export const AufbereitenDialog: React.FC<AufbereitenDialogProps> = (props) => {
  // Die Toast-Aktion lebt länger als die geöffnete Sitzung.
  const aktuell = useRef<AktuellerEditor>({
    ...props,
    aktiv: true,
    readOnly: props.readOnly ?? false,
  });
  aktuell.current = {
    ...props,
    aktiv: true,
    readOnly: props.readOnly ?? false,
  };
  useEffect(() => {
    aktuell.current.aktiv = true;
    return () => {
      aktuell.current.aktiv = false;
    };
  }, []);
  return props.open ? (
    <AufbereitenSitzung
      key={JSON.stringify(props.dokument)}
      {...props}
      aktuell={aktuell}
    />
  ) : null;
};

const AufbereitenSitzung: React.FC<
  AufbereitenDialogProps & {
    aktuell: React.MutableRefObject<AktuellerEditor>;
  }
> = ({
  open,
  onOpenChange,
  dokument,
  text,
  onApply,
  readOnly = false,
  aktuell,
}) => {
  const { t } = useTranslation();
  // Bücher: Buchregeln statt Regelauswahl, dazu die kapitelweise KI-Korrektur.
  const buch = dokument.art === "buch";
  // true: Entwurf aus den Vorschlägen des KI-Jobs statt nur aus den Regeln.
  const [ausJob, setAusJob] = useState(false);
  const [kiSeite, setKiSeite] = useState(0);
  const [regeln, setRegeln] = useState<string[]>([...REGELN]);
  const [entwurf, setEntwurf] = useState<Aufbereitung | null>(null);
  const [basis, setBasis] = useState("");
  const [bereiche, setBereiche] = useState<[number, number][]>([]);
  const [original, setOriginal] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [fehler, setFehler] = useState<string | null>(null);
  const [veraltet, setVeraltet] = useState(false);
  const [revision, setRevision] = useState(0);
  const [ansicht, setAnsicht] = useState<
    "vergleich" | "vorher" | "nachher"
  >("vergleich");
  const [seite, setSeite] = useState(0);
  const sperre = useRef(false);
  const lebt = useRef(true);
  const dokumentRef = useRef(dokument);

  useEffect(() => {
    lebt.current = true;
    return () => {
      lebt.current = false;
    };
  }, []);

  useEffect(() => {
    let aktiv = true;
    setOriginal(null);
    void commands.aufbereitungOriginal(dokumentRef.current)
      .then((result) => {
        if (!aktiv) return;
        if (result.status === "ok") setOriginal(result.data);
        else setFehler(result.error);
      })
      .catch(() => {
        if (aktiv) setFehler("general");
      });
    return () => {
      aktiv = false;
    };
  }, [revision]);

  // Der Basistext bleibt bis zur Neuberechnung unverändert. Spätere Eingaben
  // werden erst beim Übernehmen an das Backend zur Prüfung gegeben.
  useEffect(() => {
    let aktiv = true;
    const berechnen = async () => {
      sperre.current = true;
      setBusy(true);
      setFehler(null);
      setEntwurf(null);
      setBereiche([]);
      setVeraltet(false);
      setSeite(0);
      setKiSeite(0);
      const vorher = aktuell.current.text;
      try {
        const result = ausJob
          ? await commands.aufbereitungBuchEntwurfAusJob(
              dokumentRef.current,
              vorher,
            )
          : await commands.aufbereitungEntwurfAnlegen(
              dokumentRef.current,
              vorher,
              // null: der Kern wählt für Bücher Buch- und Formatregeln.
              buch ? null : regeln,
            );
        if (!aktiv) return;
        if (result.status === "error") {
          setFehler(result.error);
          return;
        }
        const grenzen = await commands.aufbereitungUtf16Bereiche(
          result.data.id,
          dokumentRef.current,
        );
        if (!aktiv) return;
        if (grenzen.status === "error") {
          setFehler(grenzen.error);
          return;
        }
        setBasis(vorher);
        setBereiche(grenzen.data);
        setEntwurf(result.data);
        setVeraltet(result.data.status === "veraltet");
      } catch {
        if (aktiv) setFehler("general");
      } finally {
        if (aktiv) {
          sperre.current = false;
          setBusy(false);
        }
      }
    };
    void berechnen();
    return () => {
      aktiv = false;
    };
  }, [aktuell, regeln, revision, ausJob, buch]);

  const aenderungen = entwurf?.aenderungen;
  const gruppen = useMemo(
    () => gruppenUebersicht(aenderungen ?? [], basis, bereiche),
    [aenderungen, basis, bereiche],
  );
  const segmente = useMemo(
    () => vergleichSegmente(basis, aenderungen ?? [], bereiche),
    [basis, aenderungen, bereiche],
  );
  const nachher = useMemo(
    () => ergebnisText(basis, aenderungen ?? [], bereiche, "angenommen"),
    [basis, aenderungen, bereiche],
  );
  const struktur = useMemo(
    () => strukturVergleich(basis, nachher),
    [basis, nachher],
  );
  const vorschau = ansicht === "vorher" ? basis : nachher;
  const seiten = Math.max(
    1,
    Math.ceil(
      ansicht === "vergleich"
        ? segmente.filter((s) => s.art === "aenderung").length / PRO_SEITE
        : vorschau.length / TEXT_SEITE,
    ),
  );
  const aktuelleSeite = Math.min(seite, seiten - 1);
  const kiVorschlaege = useMemo(
    () => (aenderungen ?? []).filter((a) => a.art === "sprache"),
    [aenderungen],
  );
  // Der Kern fasst die Änderungen einer Zeile zu einer Gruppe zusammen und
  // entscheidet je Gruppe: Sie werden gemeinsam gezeigt und entschieden.
  const kiGruppen = useMemo(() => kiGruppieren(kiVorschlaege), [kiVorschlaege]);
  const kiSeiten = Math.max(1, Math.ceil(kiGruppen.length / PRO_SEITE));
  const aktuelleKiSeite = Math.min(kiSeite, kiSeiten - 1);
  const gesperrt = busy || readOnly;

  const fehlermeldung = (code: string) => {
    const bekannt = FEHLER.find((wert) => wert === code);
    return t(`tts.aufbereiten.errors.${bekannt ?? "general"}`);
  };

  const entscheiden = async (
    entscheidung: "angenommen" | "abgelehnt",
    regel?: string,
  ) => {
    if (sperre.current || readOnly || !entwurf || veraltet) return;
    sperre.current = true;
    setBusy(true);
    setFehler(null);
    try {
      const result = await commands.aufbereitungEntscheidenRegel(
        dokument,
        entwurf.id,
        regel ?? null,
        entscheidung,
      );
      if (!lebt.current) return;
      if (result.status === "error") {
        setFehler(result.error);
        return;
      }
      setEntwurf(result.data);
    } catch {
      if (lebt.current) setFehler("general");
    } finally {
      sperre.current = false;
      if (lebt.current) setBusy(false);
    }
  };

  /** Einen KI-Vorschlag (eine Gruppe) einzeln annehmen oder ablehnen. */
  const entscheidenGruppe = async (
    gruppe: string,
    entscheidung: "angenommen" | "abgelehnt",
  ) => {
    if (sperre.current || readOnly || !entwurf || veraltet) return;
    sperre.current = true;
    setBusy(true);
    setFehler(null);
    try {
      const result = await commands.aufbereitungEntscheiden(
        dokument,
        entwurf.id,
        gruppe,
        entscheidung,
      );
      if (!lebt.current) return;
      if (result.status === "error") setFehler(result.error);
      else setEntwurf(result.data);
    } catch {
      if (lebt.current) setFehler("general");
    } finally {
      sperre.current = false;
      if (lebt.current) setBusy(false);
    }
  };

  // Bis das Ergebnis im Text steht, laufende Mutationen (lva#1256).
  const uebernehmen = () => alsMutation(uebernimm);
  const uebernimm = async () => {
    if (sperre.current || readOnly || !entwurf || veraltet) return;
    sperre.current = true;
    setBusy(true);
    setFehler(null);
    const vorher = aktuell.current.text;
    try {
      const result = await commands.aufbereitungUebernehmen(
        dokument,
        entwurf.id,
        vorher,
      );
      if (result.status === "error") {
        if (lebt.current) setFehler(result.error);
        return;
      }
      const neuerText = result.data.text;
      if (
        !lebt.current ||
        !aktuell.current.aktiv ||
        aktuell.current.text !== vorher ||
        aktuell.current.readOnly ||
        JSON.stringify(aktuell.current.dokument) !== JSON.stringify(dokument)
      ) {
        await uebernahmeVerwerfen(result.data, true, async () => {
          const erneutVersuchen = async (): Promise<void> => {
            const ruecknahme = await kompensieren(
              async () => {
                try {
                  // Nur die Aktivierung zurücknehmen, den Antworttext niemals anwenden.
                  const rueck = await commands.aufbereitungRueckgaengig(
                    dokument,
                    entwurf.id,
                  );
                  if (rueck.status === "error") {
                    return { ok: false, code: rueck.error };
                  }
                  return { ok: !rueck.data.warnung };
                } catch {
                  return { ok: false, code: "general" };
                }
              },
              3,
              (dauer) => new Promise<void>((resolve) => setTimeout(resolve, dauer)),
            );
            if (!ruecknahme.ok) {
              toast(t("tts.aufbereiten.compensationFailed"), {
                duration: Infinity,
                closeButton: true,
                action: {
                  label: t("tts.aufbereiten.retry"),
                  onClick: () => {
                    void erneutVersuchen();
                  },
                },
              });
            }
          };
          await erneutVersuchen();
        });
        if (lebt.current) setVeraltet(true);
        else toast(t("tts.aufbereiten.stale"));
        return;
      }
      if (neuerText === null || result.data.aufbereitung.status === "veraltet") {
        setVeraltet(true);
        return;
      }
      onApply(neuerText);
      onOpenChange(false);
      if (result.data.warnung) toast(t("tts.aufbereiten.partialWarning"));
      toast(t("tts.aufbereiten.applied"), {
        action: {
          label: t("tts.aufbereiten.undo"),
          onClick: () => {
            void alsMutation(async () => {
              if (!aktuell.current.aktiv || aktuell.current.readOnly ||
                aktuell.current.text !== neuerText ||
                JSON.stringify(aktuell.current.dokument) !==
                  JSON.stringify(dokument)) {
                toast(t("tts.aufbereiten.stale"));
                return;
              }
              try {
                const rueck = await commands.aufbereitungRueckgaengig(
                  dokument,
                  entwurf.id,
                );
                if (rueck.status === "error") {
                  toast.error(fehlermeldung(rueck.error));
                } else if (aktuell.current.aktiv &&
                  !aktuell.current.readOnly &&
                  aktuell.current.text === neuerText &&
                  JSON.stringify(aktuell.current.dokument) ===
                    JSON.stringify(dokument)) {
                  aktuell.current.onApply(rueck.data.text);
                  if (rueck.data.warnung) {
                    toast(t("tts.aufbereiten.partialWarning"));
                  }
                } else {
                  // Das Backend hat bereits zurückgenommen. Erneutes Übernehmen wäre
                  // bei Handänderungen riskant; die abgelöste Fassung bleibt im Verlauf.
                  toast(t("tts.aufbereiten.stale"));
                  toast(t("tts.aufbereiten.savedInHistory"));
                }
              } catch {
                toast.error(fehlermeldung("general"));
              }
            });
          },
        },
      });
    } catch {
      if (lebt.current) setFehler("general");
    } finally {
      sperre.current = false;
      if (lebt.current) setBusy(false);
    }
  };

  const wiederherstellen = () => alsMutation(stelleWiederHer);
  const stelleWiederHer = async () => {
    if (sperre.current || readOnly || original === null) return;
    sperre.current = true;
    setBusy(true);
    const vorher = aktuell.current.text;
    try {
      const result = await commands.aufbereitungOriginal(dokument);
      if (!lebt.current) return;
      if (result.status === "error") setFehler(result.error);
      else if (aktuell.current.text !== vorher || aktuell.current.readOnly) {
        setVeraltet(true);
      } else if (result.data !== null) {
        onApply(result.data);
        onOpenChange(false);
      } else setOriginal(null);
    } catch {
      if (lebt.current) setFehler("general");
    } finally {
      sperre.current = false;
      if (lebt.current) setBusy(false);
    }
  };

  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title={t(buch ? "tts.aufbereiten.buch.titel" : "tts.editorMenu.aufbereiten")}
      description={t(
        buch ? "tts.aufbereiten.buch.beschreibung" : "tts.editorMenu.aufbereitenHint",
      )}
      closeLabel={t("tts.aufbereiten.close")}
      className="w-full h-full max-w-4xl sm:h-auto"
      contentClassName="overflow-y-auto sm:max-h-[65vh]"
      footer={
        <div className="flex w-full flex-wrap gap-2">
          <Button
            className="min-h-[44px]"
            variant="primary"
            disabled={gesperrt || !entwurf || veraltet ||
              entwurf.status !== "entwurf"}
            data-testid="aufbereiten-uebernehmen"
            onClick={() => void uebernehmen()}
          >
            {t("tts.aufbereiten.apply")}
          </Button>
          {original !== null && (
            <Button
              className="min-h-[44px]"
              variant="secondary"
              disabled={gesperrt}
              data-testid="aufbereiten-original"
              onClick={() => void wiederherstellen()}
            >
              {t("tts.aufbereiten.original")}
            </Button>
          )}
          <Button
            className="min-h-[44px]"
            variant="secondary"
            data-testid="aufbereiten-schliessen"
            onClick={() => onOpenChange(false)}
          >
            {t("tts.aufbereiten.close")}
          </Button>
        </div>
      }
    >
      <div className="flex flex-col gap-3" data-testid="aufbereiten-dialog">
        {buch && !readOnly && (
          <BuchKiBereich
            dokument={dokument}
            text={text}
            gesperrt={busy}
            onPruefen={() => {
              if (ausJob) setRevision((n) => n + 1);
              else setAusJob(true);
            }}
          />
        )}
        {buch ? (
          <div data-testid="aufbereiten-buchregeln">
            <p className="text-sm font-medium">
              {t("tts.aufbereiten.buch.regelnTitel")}
            </p>
            <p className="text-sm text-text-muted">
              {BUCH_REGELN.map((r) => t(`tts.aufbereiten.rules.${r}`)).join(" · ")}
              {" · "}
              {t("tts.aufbereiten.buch.plusFormat")}
            </p>
            {ausJob && (
              <p className="text-sm" role="status" data-testid="aufbereiten-mit-ki">
                {t("tts.aufbereiten.buch.mitKi")}
              </p>
            )}
          </div>
        ) : (
        <fieldset disabled={gesperrt}>
          <legend className="text-sm font-medium">
            {t("tts.aufbereiten.rulesLabel")}
          </legend>
          <div className="flex flex-wrap gap-x-4">
            {REGELN.map((regel) => (
              <label key={regel} className="flex min-h-[44px] items-center gap-2">
                <input
                  type="checkbox"
                  checked={regeln.includes(regel)}
                  data-testid={`aufbereiten-regel-${regel}`}
                  onChange={(e) => {
                    const an = e.target.checked;
                    setRegeln((alt) => an
                      ? [...alt, regel]
                      : alt.filter((r) => r !== regel));
                  }}
                />
                {t(`tts.aufbereiten.rules.${regel}`)}
              </label>
            ))}
          </div>
        </fieldset>
        )}
        {busy && <p role="status">{t("tts.aufbereiten.busy")}</p>}
        {fehler && (
          <p role="alert" className="text-sm">
            {fehlermeldung(fehler)}
          </p>
        )}
        {(veraltet || fehler !== null) && (
          <div data-testid={veraltet ? "aufbereiten-veraltet" : undefined}>
            {veraltet && <p role="status">{t("tts.aufbereiten.stale")}</p>}
            <Button
              className="min-h-[44px]"
              variant="secondary"
              disabled={gesperrt}
              data-testid="aufbereiten-neu-berechnen"
              onClick={() => setRevision((n) => n + 1)}
            >
              {t("tts.aufbereiten.recalculate")}
            </Button>
          </div>
        )}
        {entwurf && (
          <>
            <p className="text-sm text-text-muted">
              {t("tts.aufbereiten.structure", {
                paragraphsBefore: struktur.absaetze.vorher,
                paragraphsAfter: struktur.absaetze.nachher,
                headingsBefore: struktur.ueberschriften.vorher,
                headingsAfter: struktur.ueberschriften.nachher,
                pagesBefore: struktur.seitenmarken.vorher,
                pagesAfter: struktur.seitenmarken.nachher,
              })}
            </p>
            {aenderungen?.length === 0 && (
              <p data-testid="aufbereiten-leer">
                {t("tts.aufbereiten.empty")}
              </p>
            )}
            <div className="flex flex-wrap gap-2">
              {(["angenommen", "abgelehnt"] as const).map((status) => (
                <Button
                  key={status}
                  className="min-h-[44px]"
                  variant="secondary"
                  disabled={gesperrt || veraltet}
                  data-testid={status === "angenommen"
                    ? "aufbereiten-alle-annehmen"
                    : "aufbereiten-alle-ablehnen"}
                  onClick={() => void entscheiden(status)}
                >
                  {t(status === "angenommen"
                    ? "tts.aufbereiten.acceptAll"
                    : "tts.aufbereiten.rejectAll")}
                </Button>
              ))}
            </div>
            <ul className="flex flex-col gap-3">
              {gruppen.map((gruppe) => (
                <li
                  key={gruppe.regel}
                  className="rounded-md border border-mid-gray/20 p-2"
                  data-testid={`aufbereiten-gruppe-${gruppe.regel}`}
                >
                  <p className="text-sm font-medium">
                    {t(`tts.aufbereiten.rules.${gruppe.regel}`)}{" · "}
                    {t("tts.aufbereiten.counts", {
                      changes: gruppe.anzahl,
                      groups: gruppe.gruppen,
                    })}{" · "}
                    {t(`tts.aufbereiten.status.${gruppe.status}`)}
                  </p>
                  <p
                    className="break-words text-sm"
                    title={
                      gruppe.beispielGekuerzt
                        ? t("tts.aufbereiten.truncated", {
                            length: gruppe.beispielLaenge,
                          })
                        : undefined
                    }
                  >
                    {gruppe.beispiel}
                    {gruppe.beispielGekuerzt && (
                      <span className="text-text-muted">
                        {" "}(
                        {t("tts.aufbereiten.truncated", {
                          length: gruppe.beispielLaenge,
                        })}
                        )
                      </span>
                    )}
                  </p>
                  <div className="flex flex-wrap gap-2">
                    {(["angenommen", "abgelehnt"] as const).map((status) => (
                      <Button
                        key={status}
                        className="min-h-[44px]"
                        variant="secondary"
                        disabled={gesperrt || veraltet}
                        data-testid={`aufbereiten-${status === "angenommen"
                          ? "annehmen" : "ablehnen"}-${gruppe.regel}`}
                        onClick={() => void entscheiden(status, gruppe.regel)}
                      >
                        {t(status === "angenommen"
                          ? "tts.aufbereiten.accept"
                          : "tts.aufbereiten.reject")}
                      </Button>
                    ))}
                  </div>
                </li>
              ))}
            </ul>
            {kiVorschlaege.length > 0 && (
              <section
                className="flex flex-col gap-2 rounded-md border border-mid-gray/20 p-2"
                data-testid="aufbereiten-ki-liste"
                aria-label={t("tts.aufbereiten.buch.kiListe")}
              >
                <p className="text-sm font-medium">
                  {t("tts.aufbereiten.buch.kiListe")}{" · "}
                  {t("tts.aufbereiten.buch.vorschlaege", {
                    count: kiGruppen.length,
                  })}
                </p>
                <ul className="flex flex-col gap-2">
                  {kiGruppen
                    .slice(
                      aktuelleKiSeite * PRO_SEITE,
                      (aktuelleKiSeite + 1) * PRO_SEITE,
                    )
                    .map((g) => (
                      <li
                        key={g.gruppe}
                        className="flex flex-wrap items-center gap-2"
                        data-testid="aufbereiten-ki-vorschlag"
                      >
                        <span className="min-w-0 flex-1 break-words text-sm">
                          {g.aenderungen.length > 1 && (
                            <span className="block text-text-muted">
                              {t("tts.aufbereiten.buch.gruppe", {
                                count: g.aenderungen.length,
                              })}
                            </span>
                          )}
                          {g.aenderungen.map((a) => (
                            <span key={a.id} className="mr-3 inline-block">
                              <del className="text-red-700 dark:text-red-300">
                                <span className="sr-only">
                                  {t("tts.aufbereiten.removed")}{" "}
                                </span>
                                <AnzeigeText text={a.alt} />
                              </del>{" "}
                              <ins className="text-green-700 dark:text-green-300">
                                <span className="sr-only">
                                  {t("tts.aufbereiten.inserted")}{" "}
                                </span>
                                <AnzeigeText text={a.neu} />
                              </ins>
                            </span>
                          ))}
                          <span className="text-text-muted">
                            {t(`tts.aufbereiten.status.${g.status}`)}
                          </span>
                        </span>
                        {(["angenommen", "abgelehnt"] as const).map((st) => (
                          <Button
                            key={st}
                            className="min-h-[44px]"
                            variant="secondary"
                            disabled={gesperrt || veraltet || g.status === st}
                            onClick={() => void entscheidenGruppe(g.gruppe, st)}
                          >
                            {t(st === "angenommen"
                              ? "tts.aufbereiten.accept"
                              : "tts.aufbereiten.reject")}
                          </Button>
                        ))}
                      </li>
                    ))}
                </ul>
                {kiSeiten > 1 && (
                  <div className="flex items-center gap-2">
                    <Button
                      className="min-h-[44px]"
                      variant="secondary"
                      disabled={aktuelleKiSeite === 0}
                      onClick={() => setKiSeite(aktuelleKiSeite - 1)}
                    >
                      {t("tts.aufbereiten.previous")}
                    </Button>
                    <span>
                      {t("tts.aufbereiten.page", {
                        page: aktuelleKiSeite + 1,
                        total: kiSeiten,
                      })}
                    </span>
                    <Button
                      className="min-h-[44px]"
                      variant="secondary"
                      disabled={aktuelleKiSeite + 1 >= kiSeiten}
                      onClick={() => setKiSeite(aktuelleKiSeite + 1)}
                    >
                      {t("tts.aufbereiten.next")}
                    </Button>
                  </div>
                )}
              </section>
            )}
            <div className="flex flex-wrap gap-2">
              {(["vergleich", "vorher", "nachher"] as const).map((wert) => (
                <Button
                  key={wert}
                  className="min-h-[44px]"
                  variant="secondary"
                  aria-pressed={ansicht === wert}
                  data-testid={`aufbereiten-ansicht-${wert}`}
                  onClick={() => {
                    setAnsicht(wert);
                    setSeite(0);
                  }}
                >
                  {t(`tts.aufbereiten.views.${wert}`)}
                </Button>
              ))}
            </div>
            <div className="whitespace-pre-wrap break-words text-sm">
              {ansicht !== "vergleich"
                ? sicherSchneiden(
                    vorschau,
                    aktuelleSeite * TEXT_SEITE,
                    (aktuelleSeite + 1) * TEXT_SEITE,
                  )
                : fenster(segmente, aktuelleSeite, PRO_SEITE).map((s, i) => (
                    <span key={i}>
                      {s.art === "gleich" ? (
                        // Auch ein einzelner Kontextblock kann 1 MB groß sein.
                        s.text.length > 500
                          ? [
                              sicherSchneiden(s.text, 0, 250),
                              sicherSchneiden(s.text, -250, s.text.length),
                            ].join(" … ")
                          : s.text
                      ) : (
                        <>
                          <span className="sr-only">
                            {t(`tts.aufbereiten.status.${s.status ?? "offen"}`)}
                          </span>
                          <del className="text-red-700 dark:text-red-300">
                            <span className="sr-only">
                              {t("tts.aufbereiten.removed")}{" "}
                            </span>
                            <AnzeigeText text={s.alt ?? ""} />
                          </del>
                          <ins className="text-green-700 dark:text-green-300">
                            <span className="sr-only">
                              {t("tts.aufbereiten.inserted")}{" "}
                            </span>
                            <AnzeigeText text={s.neu ?? ""} />
                          </ins>
                        </>
                      )}
                    </span>
                  ))}
            </div>
            <div className="flex items-center gap-2">
              <Button
                className="min-h-[44px]"
                variant="secondary"
                disabled={aktuelleSeite === 0}
                onClick={() => setSeite(aktuelleSeite - 1)}
              >
                {t("tts.aufbereiten.previous")}
              </Button>
              <span role="status">
                {t("tts.aufbereiten.page", {
                  page: aktuelleSeite + 1,
                  total: seiten,
                })}
              </span>
              <Button
                className="min-h-[44px]"
                variant="secondary"
                disabled={aktuelleSeite + 1 >= seiten}
                onClick={() => setSeite(aktuelleSeite + 1)}
              >
                {t("tts.aufbereiten.next")}
              </Button>
            </div>
          </>
        )}
      </div>
    </Dialog>
  );
};
