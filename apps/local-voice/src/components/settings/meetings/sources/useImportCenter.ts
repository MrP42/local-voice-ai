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
import { ladeplan, planzahlen, vereinen, waehlbar } from "./plan";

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
  const [phase, setPhase] = useState<"pruefen" | "laden" | null>(null);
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
  const gesehen = useRef(new Set<string>());
  const kette = useRef<Promise<unknown>>(Promise.resolve());
  const auftrag = useRef<{ id: string; art: "pruefen" | "laden" } | null>(null);
  const pruefNr = useRef(0);
  const tRef = useRef(t);
  tRef.current = t;

  const starten = useCallback(
    <T>(art: "pruefen" | "laden", f: (id: string) => Promise<T>) => {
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
    const erstmals = frei.filter((p) => !gesehen.current.has(p));
    erstmals.forEach((p) => gesehen.current.add(p));
    setGewaehlt(
      (alt) => new Set(frei.filter((p) => alt.has(p) || erstmals.includes(p))),
    );
    setEigene(
      (alt) =>
        alt
          ?.map((g) => g.filter((p) => frei.includes(p)))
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

  const oeffnen = useCallback(() => {
    setOffen(true);
    setZustimmung(false);
    setFehler(null);
    setProjekt(projectId);
    if (auftrag.current) return;
    void quellenLaden()
      .then(pruefen)
      .catch((e) => setFehler(fehlertext(e, tRef.current)));
  }, [projectId, pruefen, quellenLaden]);

  const schliessen = useCallback(() => {
    setOffen(false);
    setEinfuegen(null);
    setEigene(null);
    if (dateienRef.current.length > 0) {
      // Einzeln gewählte Dateien gelten nur für diesen Dialog.
      dateienRef.current = [];
      void pruefen();
    }
  }, [pruefen]);

  const hinzufuegen = useCallback(
    (pfade: string[]) => {
      if (pfade.length === 0) return;
      if (pfade.some(isTextPath)) {
        schliessen();
        onOther(pfade);
        return;
      }
      dateienRef.current = [...new Set([...dateienRef.current, ...pfade])];
      // Ausdrücklich gewählt: auch dann ankreuzen, wenn sie schon einmal dastand.
      pfade.forEach((p) => gesehen.current.delete(p));
      void pruefen();
    },
    [onOther, pruefen, schliessen],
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
      if (projekt) await commands.meetingsSetFolders(id, [projekt]);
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
        gespraeche += schritt.zusammen ? 1 : schritt.auswahl.length;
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
