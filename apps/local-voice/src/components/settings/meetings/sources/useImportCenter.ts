import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { open as dateidialog } from "@tauri-apps/plugin-dialog";
import { toast } from "sonner";
import { commands, type Meeting } from "@/bindings";
import { notifyMeetingsChanged } from "@/lib/meetingsBus";
import { findMeeting } from "../findMeeting";
import { translateMeetingError } from "../meetingErrors";
import { useSelectedProject } from "../projects/selectedProject";
import { IMPORT_EXTENSIONS, isTextPath } from "../useMeetingImport";
import {
  fehlercode,
  fehlertext,
  quellenApi,
  type AutoStand,
  type Bestand,
  type Fortschritt,
  type Quelle,
} from "./api";
import { ankreuzbar, ladeplan, planzahlen, vereinen, waehlbar } from "./plan";

type Auftragsart = "pruefen" | "vorab" | "laden";
const LEER: Bestand = { aufnahmen: [], gruppen: [] };
const letzterTeil = (pfad: string) =>
  pfad.split(/[\\/]/).filter(Boolean).pop() ?? pfad;

/**
 * lva#1344: Zustand hinter „Aufnahmen importieren“. Prüfen und Laden laufen im
 * Backend immer nur einmal gleichzeitig; hier stehen sie deshalb in einer Kette.
 */
export function useImportCenter({
  onOpenMeeting,
  onOther,
}: {
  onOpenMeeting: (meeting: Meeting) => void;
  /** Untertitel und Textdateien gehen den bisherigen Importweg. */
  onOther: (pfade: string[]) => void;
}) {
  const { t } = useTranslation();
  const { projectId } = useSelectedProject();
  const [offen, setOffen] = useState(false);
  const [quellen, setQuellen] = useState<Quelle[]>([]);
  const [quellenFehler, setQuellenFehler] = useState<Record<string, string>>(
    {},
  );
  const [bestand, setBestand] = useState<Bestand>(LEER);
  const [gewaehlt, setGewaehlt] = useState<ReadonlySet<string>>(new Set());
  /** Vom Nutzer geänderte Gruppen; `null` = Vorschläge des Backends. */
  const [eigene, setEigene] = useState<string[][] | null>(null);
  const [phase, setPhase] = useState<Auftragsart | null>(null);
  const [fortschritt, setFortschritt] = useState<Fortschritt | null>(null);
  const [fehler, setFehler] = useState<string | null>(null);
  const [geprueft, setGeprueft] = useState<Date | null>(null);
  const [zustimmung, setZustimmung] = useState(false);
  const [projekt, setProjekt] = useState<string | null>(null);

  const [autoStand, setAutoStand] = useState<Record<string, AutoStand>>({});
  /** Text aus der Zwischenablage, der ein Gespräch werden soll. */
  const [einfuegen, setEinfuegen] = useState<{
    titel: string;
    text: string;
  } | null>(null);
  const [legtAn, setLegtAn] = useState(false);

  const quellenRef = useRef<Quelle[]>([]);
  const dateienRef = useRef<string[]>([]);
  /** Text, der nach dem Schließen den bisherigen Weg geht. */
  const texteRef = useRef<string[]>([]);
  const [texte, setTexte] = useState(0);
  const gesehen = useRef(new Set<string>());
  /** Gerade ausdrücklich gewählte Dateien: ankreuzen, sobald sie geprüft sind. */
  const wunsch = useRef(new Set<string>());
  /** Zeilen, die der Nutzer schon als „Vermutlich vorhanden“ gesehen hat. */
  const verdacht = useRef(new Set<string>());
  const kette = useRef<Promise<unknown>>(Promise.resolve());
  const auftrag = useRef<{ id: string; art: Auftragsart } | null>(null);
  const pruefNr = useRef(0);
  const tRef = useRef(t);
  tRef.current = t;

  const starten = useCallback(
    <T>(art: Auftragsart, f: (id: string) => Promise<T>) => {
      const lauf = kette.current.then(async () => {
        const id = crypto.randomUUID();
        auftrag.current = { id, art };
        setPhase(art);
        setFortschritt(null);
        try {
          return await f(id);
        } finally {
          auftrag.current = null;
          setPhase(null);
          setFortschritt(null);
        }
      });
      kette.current = lauf.catch(() => undefined);
      return lauf;
    },
    [],
  );

  /** Ordner und gewählte Dateien neu abgleichen; ersetzt eine laufende Prüfung. */
  const pruefen = useCallback(async () => {
    const nr = ++pruefNr.current;
    if (auftrag.current?.art === "pruefen")
      void quellenApi.abbrechen(auftrag.current.id).catch(() => undefined);
    const teile: Bestand[] = [];
    const fehlerJe: Record<string, string> = {};
    let abgebrochen = false;
    let dateiFehler: string | null = null;
    // Je Quelle einzeln: ein nicht erreichbarer Ordner sperrt die anderen nicht.
    for (const quelle of quellenRef.current) {
      if (nr !== pruefNr.current || abgebrochen) break;
      try {
        teile.push(
          await starten("pruefen", (id) => quellenApi.bestand(id, [quelle.id])),
        );
      } catch (e) {
        if (fehlercode(e) === "abgebrochen") abgebrochen = true;
        else fehlerJe[quelle.id] = fehlertext(e, tRef.current);
      }
    }
    if (
      dateienRef.current.length > 0 &&
      nr === pruefNr.current &&
      !abgebrochen
    ) {
      try {
        teile.push(
          await starten("pruefen", (id) =>
            quellenApi.pruefen(id, dateienRef.current),
          ),
        );
      } catch (e) {
        if (fehlercode(e) === "abgebrochen") abgebrochen = true;
        else dateiFehler = fehlertext(e, tRef.current);
      }
    }
    if (nr !== pruefNr.current) return;
    if (abgebrochen) {
      setFehler(tRef.current("meetings.importCenter.cancelled"));
      return;
    }
    const neu = vereinen(teile);
    const frei = neu.aufnahmen.filter(waehlbar).map((a) => a.pfad);
    // Liegt der gleiche Inhalt schon in einem Ordner, gilt der Wunsch dieser Zeile.
    const gewuenscht = new Set(
      [...wunsch.current].map((p) => neu.vertreter.get(p) ?? p),
    );
    wunsch.current.clear();
    const erstmals = new Set(
      frei.filter((p) => !gesehen.current.has(p) || gewuenscht.has(p)),
    );
    erstmals.forEach((p) => gesehen.current.add(p));
    const moeglich = neu.aufnahmen.filter(ankreuzbar).map((a) => a.pfad);
    // Wird aus „Neu“ ein Verdacht, gilt das Häkchen nicht weiter: es war ein Vorschlag.
    const behalten = new Set([...frei, ...verdacht.current]);
    verdacht.current = new Set(moeglich.filter((p) => !frei.includes(p)));
    setGewaehlt(
      (alt) =>
        new Set(
          moeglich.filter(
            (p) => erstmals.has(p) || (alt.has(p) && behalten.has(p)),
          ),
        ),
    );
    setEigene(
      (alt) =>
        alt
          ?.map((g) => g.filter((p) => moeglich.includes(p)))
          .filter((g) => g.length > 1) ?? null,
    );
    setBestand(neu);
    setQuellenFehler(fehlerJe);
    setFehler(dateiFehler);
    setGeprueft(new Date());
  }, [starten]);

  const quellenLaden = useCallback(async () => {
    const liste = await quellenApi.liste();
    quellenRef.current = liste;
    setQuellen(liste);
    const stand = liste.some((q) => q.automatisch)
      ? await quellenApi.autoStand()
      : [];
    setAutoStand(Object.fromEntries(stand.map((s) => [s.quelle_id, s])));
  }, []);

  // Beim Betreten der Seite still prüfen: die Zahl am Knopf nennt neue Aufnahmen.
  useEffect(() => {
    void quellenLaden()
      .then(() => (quellenRef.current.length > 0 ? pruefen() : undefined))
      .catch((e) => setFehler(fehlertext(e, tRef.current)));
    let weg = false;
    const ab: (() => void)[] = [];
    const lauschen = (anmeldung: Promise<() => void>) =>
      void anmeldung
        .then((un) => (weg ? un() : ab.push(un)))
        .catch(() => undefined);
    lauschen(
      quellenApi.beiFortschritt((f) => {
        if (f.auftrag === auftrag.current?.id) setFortschritt(f);
      }),
    );
    lauschen(
      quellenApi.beiAutomatik(() => {
        notifyMeetingsChanged();
        void quellenLaden()
          .then(pruefen)
          .catch(() => undefined);
      }),
    );
    return () => {
      weg = true;
      ab.forEach((un) => un());
      pruefNr.current += 1;
      if (auftrag.current?.art === "pruefen")
        void quellenApi.abbrechen(auftrag.current.id).catch(() => undefined);
    };
  }, [pruefen, quellenLaden]);

  const zeigen = useCallback(
    (dateien: string[]) => {
      setOffen(true);
      setZustimmung(false);
      setFehler(null);
      setProjekt(projectId);
      dateienRef.current = dateien;
      dateien.forEach((p) => wunsch.current.add(p));
      if (dateien.length === 0 && auftrag.current) return;
      void quellenLaden()
        .then(pruefen)
        .catch((e) => setFehler(fehlertext(e, tRef.current)));
    },
    [projectId, pruefen, quellenLaden],
  );
  const oeffnen = useCallback(() => zeigen([]), [zeigen]);

  const zurueckstellen = (pfade: string[]) => {
    texteRef.current = [...new Set([...texteRef.current, ...pfade])];
    setTexte(texteRef.current.length);
  };

  const schliessen = useCallback(() => {
    setOffen(false);
    setEinfuegen(null);
    setEigene(null);
    if (dateienRef.current.length > 0) {
      // Einzeln gewählte Dateien gelten nur für diesen Dialog.
      dateienRef.current = [];
      void pruefen();
    }
    const offeneTexte = texteRef.current;
    texteRef.current = [];
    setTexte(0);
    if (offeneTexte.length > 0) onOther(offeneTexte);
  }, [onOther, pruefen]);

  const hinzufuegen = useCallback(
    (pfade: string[]) => {
      if (pfade.length === 0) return;
      const medien = pfade.filter((p) => !isTextPath(p));
      zurueckstellen(pfade.filter(isTextPath));
      if (medien.length === 0) {
        schliessen();
        return;
      }
      dateienRef.current = [...new Set([...dateienRef.current, ...medien])];
      medien.forEach((p) => wunsch.current.add(p));
      void pruefen();
    },
    [pruefen, schliessen],
  );

  /**
   * Abgleich für Dateien, die an diesem Fenster vorbei kommen (Ziehen, Dateiauswahl).
   * Ist etwas davon schon vorhanden, doppelt oder nur online, übernimmt dieses Fenster
   * (`true`); sonst geht der bisherige Dialog weiter.
   */
  const uebernehmen = useCallback(
    async (pfade: string[]): Promise<boolean> => {
      const medien = pfade.filter((p) => !isTextPath(p));
      if (medien.length === 0) return false;
      // Die Dateien des Nutzers gehen einer Ordnerprüfung vor; sie läuft danach neu.
      const unterbrochen = auftrag.current?.art === "pruefen";
      if (unterbrochen) {
        pruefNr.current += 1;
        void quellenApi.abbrechen(auftrag.current!.id).catch(() => undefined);
      }
      let meldung: string | number | undefined;
      const spaeter = setTimeout(() => {
        meldung = toast.loading(tRef.current("meetings.importCenter.matching"));
      }, 400);
      let uebernimmt = false;
      try {
        const da = await starten("vorab", (id) =>
          quellenApi.pruefen(id, medien),
        );
        const ungeprueft = da?.aufnahmen.some(
          (a) => a.zustand === "nicht_lesbar",
        );
        uebernimmt =
          !!da &&
          (da.aufnahmen.length < new Set(medien).size ||
            da.aufnahmen.some(
              (a) => a.zustand !== "neu" && a.zustand !== "nicht_lesbar",
            ));
        if (ungeprueft && !uebernimmt)
          toast.warning(tRef.current("meetings.importCenter.notMatched"));
      } catch {
        toast.warning(tRef.current("meetings.importCenter.notMatched"));
      } finally {
        clearTimeout(spaeter);
        if (meldung !== undefined) toast.dismiss(meldung);
      }
      if (uebernimmt) {
        zurueckstellen(pfade.filter(isTextPath));
        zeigen(medien);
      } else if (unterbrochen) void pruefen();
      return uebernimmt;
    },
    [pruefen, starten, zeigen],
  );

  const dateienWaehlen = useCallback(async () => {
    const wahl = await dateidialog({
      multiple: true,
      filters: [{ name: "Media", extensions: IMPORT_EXTENSIONS }],
    });
    hinzufuegen(Array.isArray(wahl) ? wahl : wahl ? [wahl] : []);
  }, [hinzufuegen]);

  const ausZwischenablage = async () => {
    setFehler(null);
    try {
      const inhalt = await quellenApi.zwischenablage();
      const pfade = inhalt.paths.filter((p) =>
        IMPORT_EXTENSIONS.includes(p.split(".").pop()?.toLowerCase() ?? ""),
      );
      if (pfade.length > 0) hinzufuegen(pfade);
      else if (inhalt.paths.length > 0)
        setFehler(t("meetings.errors.unsupportedFile"));
      else if (inhalt.text)
        setEinfuegen({ titel: "", text: inhalt.text.trim() });
      else setFehler(t("meetings.importCenter.paste.nothing"));
    } catch (e) {
      setFehler(translateMeetingError(fehlercode(e), t));
    }
  };

  const textAnlegen = async () => {
    if (!einfuegen || !zustimmung || legtAn) return;
    setLegtAn(true);
    setFehler(null);
    try {
      const id = await quellenApi.textAnlegen(
        einfuegen.titel.trim() || t("meetings.importCenter.paste.defaultTitle"),
        einfuegen.text,
        true,
      );
      if (projekt) {
        const zugeordnet = await commands.meetingsSetFolders(id, [projekt]);
        if (zugeordnet.status === "error")
          toast.error(t("meetings.importCenter.paste.projectFailed"));
      }
      notifyMeetingsChanged();
      await gespraechOeffnen(id);
    } catch (e) {
      setFehler(translateMeetingError(fehlercode(e), t));
    } finally {
      setLegtAn(false);
    }
  };

  /** Schaltet „Neue automatisch laden“; meldet, ob es geklappt hat. */
  const automatik = async (
    id: string,
    an: boolean,
    bestandLaden = false,
    bestaetigt = false,
  ) => {
    setFehler(null);
    try {
      await quellenApi.automatik(id, an, bestandLaden, bestaetigt);
      await quellenLaden();
      return true;
    } catch (e) {
      setFehler(fehlertext(e, t));
      return false;
    }
  };

  const ordnerHinzufuegen = useCallback(async () => {
    const pfad = await dateidialog({ directory: true, multiple: false });
    if (typeof pfad !== "string") return;
    if (quellenRef.current.some((q) => q.pfad === pfad)) {
      setFehler(tRef.current("meetings.importCenter.folders.exists"));
      return;
    }
    try {
      await quellenApi.speichern({
        id: "",
        pfad,
        name: letzterTeil(pfad),
        projekt_id: null,
        automatisch: false,
        ab_ms: null,
        dauerbestaetigt_ms: null,
      });
      await quellenLaden();
      await pruefen();
    } catch (e) {
      setFehler(fehlertext(e, tRef.current));
    }
  }, [pruefen, quellenLaden]);

  const ordnerEntfernen = useCallback(
    async (id: string) => {
      try {
        await quellenApi.entfernen(id);
        await quellenLaden();
        await pruefen();
      } catch (e) {
        setFehler(fehlertext(e, tRef.current));
      }
    },
    [pruefen, quellenLaden],
  );

  const gruppen = eigene ?? bestand.gruppen;
  const plan = useMemo(
    () => ladeplan(bestand.aufnahmen, gewaehlt, gruppen),
    [bestand.aufnahmen, gewaehlt, gruppen],
  );

  const umschalten = (pfad: string, an: boolean) =>
    setGewaehlt((alt) => {
      const neu = new Set(alt);
      if (an) neu.add(pfad);
      else neu.delete(pfad);
      return neu;
    });

  const alleWaehlen = (an: boolean) =>
    setGewaehlt(
      new Set(an ? bestand.aufnahmen.filter(waehlbar).map((a) => a.pfad) : []),
    );

  /** Die gewählten Aufnahmen zu EINER Besprechung verbinden. */
  const zusammenlegen = () =>
    setEigene([
      ...gruppen
        .map((g) => g.filter((p) => !gewaehlt.has(p)))
        .filter((g) => g.length > 1),
      [...gewaehlt],
    ]);

  const trennen = (pfad: string) =>
    setEigene(gruppen.filter((g) => !g.includes(pfad)));

  /** Stammt die Gruppe unverändert vom Backend (Termin oder kurze Pause)? */
  const vorschlag = (pfad: string) =>
    bestand.gruppen.includes(gruppen.find((g) => g.includes(pfad)) ?? []);

  const gespraechOeffnen = async (id: string) => {
    const meeting = await findMeeting(id);
    if (!meeting) {
      setFehler(t("meetings.errors.notFound"));
      return;
    }
    schliessen();
    onOpenMeeting(meeting);
  };

  const laden = async () => {
    if (!zustimmung || plan.length === 0 || phase === "laden") return;
    // Eine laufende Prüfung ist hinfällig: das Backend prüft beim Laden erneut.
    pruefNr.current += 1;
    if (auftrag.current?.art === "pruefen")
      void quellenApi.abbrechen(auftrag.current.id).catch(() => undefined);
    setFehler(null);
    const ids: string[] = [];
    let geladen = 0;
    let gespraeche = 0;
    let gescheitert: unknown = null;
    for (const schritt of plan) {
      try {
        const neu = await starten("laden", (id) =>
          quellenApi.laden(
            id,
            schritt.auswahl,
            projekt,
            schritt.zusammen,
            true,
          ),
        );
        ids.push(...neu);
        geladen += schritt.auswahl.length;
        gespraeche += schritt.zusammen ? 1 : neu.length;
      } catch (e) {
        gescheitert = e;
        break;
      }
    }
    notifyMeetingsChanged();
    if (geladen > 0)
      toast.success(
        t("meetings.importCenter.queued", {
          recordings: t("meetings.importCenter.recordings", { count: geladen }),
          meetings: t("meetings.importCenter.meetings", { count: gespraeche }),
        }),
      );
    if (gescheitert !== null) {
      // Stehen lassen, was offen ist, und den Bestand frisch zeigen.
      const text =
        fehlercode(gescheitert) === "abgebrochen"
          ? t("meetings.importCenter.cancelled")
          : fehlertext(gescheitert, t);
      await pruefen();
      setFehler(text);
      return;
    }
    dateienRef.current = [];
    schliessen();
    void pruefen();
    if (gespraeche === 1 && ids[0]) {
      const meeting = await findMeeting(ids[0]);
      if (meeting) onOpenMeeting(meeting);
    }
  };

  const abbrechen = () => {
    if (auftrag.current)
      void quellenApi.abbrechen(auftrag.current.id).catch(() => undefined);
  };

  return {
    offen,
    oeffnen,
    schliessen,
    neue: bestand.aufnahmen.filter(waehlbar).length,
    quellen,
    quellenFehler,
    aufnahmen: bestand.aufnahmen,
    gruppen,
    gewaehlt,
    phase,
    fortschritt,
    fehler,
    geprueft,
    zustimmung,
    setZustimmung,
    projekt,
    setProjekt,
    zahlen: planzahlen(plan),
    pruefen,
    abbrechen,
    hinzufuegen,
    uebernehmen,
    texte,
    dateienWaehlen,
    ausZwischenablage,
    einfuegen,
    setEinfuegen,
    textAnlegen,
    legtAn,
    autoStand,
    automatik,
    ordnerHinzufuegen,
    ordnerEntfernen,
    umschalten,
    alleWaehlen,
    zusammenlegen,
    trennen,
    vorschlag,
    gespraechOeffnen,
    laden,
  };
}

export type ImportCenter = ReturnType<typeof useImportCenter>;
