// lva#1249, lva#1256: Schreibkette je Übersetzungskorrektur (Schlüssel Seite,
// Original, Sprache). Reine Logik ohne React, direkt testbar
// (scripts/korrektur-ablage.test.mjs).
//
// Regeln:
// 1. Jede Änderung wird unter dem Schlüssel ihres Dokuments vorgemerkt, auf dem
//    sie entstand, nie unter dem gerade gewählten Ziel.
// 2. Je Schlüssel läuft höchstens ein Schreibauftrag; der neueste Text gewinnt.
//    Ein älterer Auftrag, der später fertig wird, kann den neueren nicht
//    überschreiben, weil der neuere erst danach geschrieben wird.
//    Scheitert das Schreiben, bleibt der Text vorgemerkt und wird erneut
//    versucht; eine Wiederholung schreibt immer den neuesten Stand, nie einen
//    überholten. Ein anderes Dokument verdrängt ihn nicht.
// 3. Nachschlagen fragt zuerst hier (`offen`), dann den Kern. Niemand muss auf
//    ein laufendes Schreiben warten, auch nicht auf ein hängendes.
// 4. Wird das Ziel gelöscht, während noch nicht Bestätigtes offen ist, wird
//    nicht mehr geschrieben (`verwaisen`); der Text bleibt hier, bis er
//    ausdrücklich verworfen ist (`verwerfen`). Er steht dann neben dem
//    Schlüssel unter eigenem Namen (Rettungskarte): eine neue Seite mit
//    demselben Schlüssel bekommt ihn nicht. Solange über ein Ziel noch
//    entschieden wird (`anhalten`), vergisst auch ein gelungenes Schreiben den
//    Text nicht: die Datei kann gleich ohne Ziel sein.
// 5. Mit `vormerkung` steht jeder unbestätigte Text synchron außerhalb des
//    Arbeitsspeichers. Ein neuer Start schreibt ihn erst, nachdem sein Ziel
//    geprüft ist (`wiederaufnehmen`).
// 6. Jeder Text trägt den Stand, auf dem er entstand (`basis`). Lehnt der Kern
//    ihn als überholt ab, wird er zur Rettungskarte; beide Fassungen bleiben
//    erreichbar. Nichts wird ohne diesen Stand übernommen.

export type KorrekturSchluessel = {
  seite: string;
  text: string;
  lang: string;
};

/** Stand eines Felds, wie ihn der Kern vergibt (`KorrekturBasis`). */
export type Basis = { fassung: string; stand: number };

export type KonfliktGrund =
  "neuer" | "original_geaendert" | "seite_fehlt" | "ohne_stand" | "defekt";

export type VerwaistGrund = KonfliktGrund | "ersetzt";

/** Woher ein geretteter Text stammt (ersetztes Hörbuch). */
export type Herkunft = { buch: string; titel: string; seite: string };

export type Ergebnis =
  | { ok: true; basis?: Basis | null }
  | { ok: false; fehler: string }
  | {
      ok: false;
      konflikt: { grund: KonfliktGrund; gespeichert: string | null };
    };

export type Schreiben = (
  schluessel: KorrekturSchluessel,
  wert: string,
  basis: Basis | null,
  vorgaenger: string[],
) => Promise<Ergebnis>;

/** Was von einem unbestätigten Text außerhalb des Arbeitsspeichers steht. */
export type Gemerkt<K = KorrekturSchluessel> = {
  schluessel: K;
  wert: string;
  verwaist: boolean;
  /** Eigener Name, wenn der Text neben seinem Schlüssel steht. */
  id?: string;
  basis?: Basis | null;
  /** Abgeschickte, noch nicht bestätigte Werte: sie können abgelegt sein. */
  vorgaenger?: string[];
  grund?: VerwaistGrund;
  /** Beim Konflikt: was der Kern stattdessen führt. */
  gespeichert?: string | null;
  herkunft?: Herkunft;
};

export type Vormerkung<K = KorrekturSchluessel> = {
  lesen: () => Gemerkt<K>[];
  /** `false`: nicht abgelegt; dann liegt unter `id` auch nichts Älteres mehr. */
  setzen: (id: string, gemerkt: Gemerkt<K>) => boolean;
  loeschen: (id: string) => void;
};

export type AblageOptionen<K = KorrekturSchluessel> = {
  /** Übersteht Neuladen und Absturz; ohne sie bleibt alles im Arbeitsspeicher. */
  vormerkung?: Vormerkung<K>;
  /** Gemeldet, wenn ein Text nicht vorgemerkt werden konnte (einmal je Folge). */
  nichtVorgemerkt?: (schluessel: K) => void;
  /** Ruhezeit nach der letzten Eingabe, bevor geschrieben wird (ms). */
  ruhe?: number;
  /** Wartezeiten der Wiederholungen nach einem Fehler (ms), die letzte gilt weiter. */
  wiederholung?: number[];
  /** Gemeldet, wenn der Kern einen Text als überholt abgelehnt hat. */
  konflikt?: (schluessel: K, grund: KonfliktGrund) => void;
  /** Gemeldet nach jedem gelungenen Schreiben. */
  gespeichert?: (schluessel: K, wert: string) => void;
  /** Gemeldet bei jedem Fehler (einmal je Fehlversuch). */
  fehler?: (schluessel: K, meldung: string) => void;
  /** Für Tests austauschbar. */
  uhr?: {
    setTimeout: (f: () => void, ms: number) => unknown;
    clearTimeout: (h: unknown) => void;
  };
};

type Eintrag<K> = {
  /** Name im Speicher: der Schlüssel, bei Rettungskarten ein eigener. */
  id: string;
  schluessel: K;
  basis: Basis | null;
  vorgaenger: string[];
  grund?: VerwaistGrund;
  gespeichert: string | null;
  herkunft?: Herkunft;
  /** Noch zu schreibender Text (neuester gewinnt). */
  vorgemerkt: string | null;
  /** Text des laufenden Auftrags. */
  laeuft: string | null;
  zeitgeber: unknown;
  fehlversuche: number;
  /** Neuester Text bei Beginn einer Sperre; bleibt, bis über das Ziel
   *  entschieden ist, auch wenn er inzwischen bestätigt wurde. */
  gesichert: string | null;
  /** Aus der Vormerkung: erst schreiben, wenn das Ziel geprüft ist. */
  wartet: boolean;
  /** Das Vormerken ist gescheitert und gemeldet. */
  ungemerkt: boolean;
  /** Das Ziel gibt es nicht mehr: nie mehr schreiben, nur noch zeigen. */
  verwaist: boolean;
  /** Ausdrücklich verworfen: ein spätes Ende meldet nichts mehr. */
  verworfen: boolean;
};

/** Ein Text, der nicht mehr abgelegt wird (Ziel fort oder Konflikt). */
export type Verwaist<K = KorrekturSchluessel> = {
  id: string;
  schluessel: K;
  wert: string;
  grund?: VerwaistGrund;
  gespeichert: string | null;
  herkunft?: Herkunft;
};

/** So viele unbestätigte Werte zählen als eigene Vorgänger. */
const VORGAENGER_MAX = 8;

/** Die eine Stelle, die den Schlüssel bildet: der Rand des Originals zählt nicht,
 *  wie im Kern (`store_translation` schneidet ihn ab). */
export const korrekturSchluesselText = (k: KorrekturSchluessel) =>
  JSON.stringify([k.seite, k.text.trim(), k.lang]);

export function schreibKetten<K extends object>(
  schluesselText: (k: K) => string,
  schreiben: (
    k: K,
    wert: string,
    basis: Basis | null,
    vorgaenger: string[],
  ) => Promise<Ergebnis>,
  optionen: AblageOptionen<K> = {},
) {
  const ruhe = optionen.ruhe ?? 600;
  const wiederholung = optionen.wiederholung ?? [1000, 3000, 10000];
  const uhr = optionen.uhr ?? {
    setTimeout: (f: () => void, ms: number) => globalThis.setTimeout(f, ms),
    clearTimeout: (h: unknown) =>
      globalThis.clearTimeout(h as ReturnType<typeof globalThis.setTimeout>),
  };
  const eintraege = new Map<string, Eintrag<K>>();
  /** Zuletzt bekannter Stand je Schlüssel, auch ohne offenen Text. */
  const basen = new Map<string, Basis>();
  /** Offene Sperren (`anhalten`), auch geschachtelt. */
  const sperren: ((k: K) => boolean)[] = [];
  const gesperrt = (k: K) => sperren.some((s) => s(k));
  const wertVon = (e: Eintrag<K>) => e.vorgemerkt ?? e.laeuft ?? e.gesichert;
  /** `false`: der Text steht nur im Arbeitsspeicher. */
  const merke = (e: Eintrag<K>): boolean => {
    const wert = wertVon(e);
    if (wert === null) return true;
    if (!optionen.vormerkung) return false;
    const { id, schluessel, verwaist, basis, vorgaenger } = e;
    const ok = optionen.vormerkung.setzen(id, {
      schluessel,
      wert,
      verwaist,
      ...(id === schluesselText(schluessel) ? {} : { id }),
      basis,
      ...(vorgaenger.length ? { vorgaenger } : {}),
      ...(e.grund
        ? { grund: e.grund, gespeichert: e.gespeichert, herkunft: e.herkunft }
        : {}),
    });
    if (!ok && !e.ungemerkt) optionen.nichtVorgemerkt?.(schluessel);
    e.ungemerkt = !ok;
    return ok;
  };
  const vergiss = (id: string) => {
    eintraege.delete(id);
    optionen.vormerkung?.loeschen(id);
  };
  /** Wartende von `schreibe`: erfahren jedes Ende eines Schreibauftrags, bei
   *  einem Fehlschlag auch, wessen. */
  const warter = new Set<(gescheitert?: K) => void>();
  const melden = (gescheitert?: K) => {
    for (const w of [...warter]) w(gescheitert);
  };
  /** Verwaiste Texte für die Anzeige (stabil bis zur nächsten Änderung). */
  let verwaiste: readonly Verwaist<K>[] = [];
  const hoerer = new Set<() => void>();
  const verwaisteNeu = () => {
    verwaiste = [...eintraege]
      .filter(([, e]) => e.verwaist)
      .map(([id, e]) => ({
        id,
        schluessel: e.schluessel,
        wert: e.vorgemerkt ?? e.laeuft ?? "",
        grund: e.grund,
        gespeichert: e.gespeichert,
        herkunft: e.herkunft,
      }));
    for (const h of hoerer) h();
  };

  let rettungen = 0;
  /** Den Eintrag unter einen eigenen Namen stellen und dort dauerhaft ablegen.
   *  Erst wenn das gelungen ist, verschwindet der alte Name (erst schreiben,
   *  dann löschen). */
  const stelleBeiseite = (e: Eintrag<K>) => {
    const alt = e.id;
    rettungen += 1;
    const neuerName = `${schluesselText(e.schluessel)}#${Date.now().toString(36)}-${rettungen}-${Math.random().toString(36).slice(2, 8)}`;
    eintraege.delete(alt);
    e.id = neuerName;
    eintraege.set(neuerName, e);
    basen.delete(alt);
    if (merke(e)) optionen.vormerkung?.loeschen(alt);
  };

  const stoppeZeitgeber = (e: Eintrag<K>) => {
    if (e.zeitgeber !== null) uhr.clearTimeout(e.zeitgeber);
    e.zeitgeber = null;
  };

  const planen = (e: Eintrag<K>, ms: number) => {
    stoppeZeitgeber(e);
    e.zeitgeber = uhr.setTimeout(() => {
      e.zeitgeber = null;
      starten(e);
    }, ms);
  };

  const aufraeumen = (e: Eintrag<K>) => {
    if (
      e.vorgemerkt === null &&
      e.laeuft === null &&
      e.zeitgeber === null &&
      !gesperrt(e.schluessel)
    )
      vergiss(e.id);
  };

  const starten = (e: Eintrag<K>) => {
    if (e.laeuft !== null || e.vorgemerkt === null) return;
    if (e.wartet || e.verwaist || gesperrt(e.schluessel)) return;
    const wert = e.vorgemerkt;
    e.vorgemerkt = null;
    e.laeuft = wert;
    const basis = e.basis;
    const vorgaenger = [...e.vorgaenger];
    // Vor dem Aufruf festhalten: geht die Antwort verloren, gilt der Wert
    // als eigener Vorgänger.
    if (!e.vorgaenger.includes(wert))
      e.vorgaenger = [...e.vorgaenger, wert].slice(-VORGAENGER_MAX);
    merke(e);
    const fertig = (r: Ergebnis) => {
      e.laeuft = null;
      if (e.verworfen) return melden();
      if (e.verwaist) {
        // Verwaist bleibt verwaist: nur ausdrücklich verwerfen entfernt ihn.
        if (e.vorgemerkt === null) e.vorgemerkt = wert;
        verwaisteNeu();
        melden();
        return;
      }
      if (r.ok) {
        e.fehlversuche = 0;
        e.vorgaenger = [];
        // Danach Getipptes baut auf diesem Schreiben auf.
        if (r.basis) {
          e.basis = r.basis;
          basen.set(e.id, r.basis);
        }
        optionen.gespeichert?.(e.schluessel, wert);
        // Kam inzwischen Neueres, wird es jetzt geschrieben.
        if (e.vorgemerkt !== null && e.zeitgeber === null) starten(e);
        else if (e.vorgemerkt !== null) merke(e);
        aufraeumen(e);
        melden();
        return;
      }
      if ("konflikt" in r) {
        stoppeZeitgeber(e);
        // Der neueste Text gewinnt auch auf der Rettungskarte.
        e.vorgemerkt ??= wert;
        e.gesichert = null;
        e.wartet = false;
        e.verwaist = true;
        e.grund = r.konflikt.grund;
        e.gespeichert = r.konflikt.gespeichert;
        stelleBeiseite(e);
        verwaisteNeu();
        optionen.konflikt?.(e.schluessel, r.konflikt.grund);
        melden(e.schluessel);
        return;
      }
      optionen.fehler?.(e.schluessel, r.fehler);
      // Der fehlgeschlagene Text bleibt vorgemerkt, außer es kam Neueres.
      if (e.vorgemerkt === null) e.vorgemerkt = wert;
      const i = Math.min(e.fehlversuche, wiederholung.length - 1);
      e.fehlversuche += 1;
      if (!gesperrt(e.schluessel)) planen(e, wiederholung[i]);
      melden(e.schluessel);
    };
    let ergebnis: Promise<Ergebnis>;
    try {
      ergebnis = schreiben(e.schluessel, wert, basis, vorgaenger);
    } catch (err) {
      fertig({ ok: false, fehler: String(err) });
      return;
    }
    ergebnis.then(fertig, (err) => fertig({ ok: false, fehler: String(err) }));
  };

  const neu = (schluessel: K): Eintrag<K> => ({
    id: schluesselText(schluessel),
    schluessel,
    basis: basen.get(schluesselText(schluessel)) ?? null,
    vorgaenger: [],
    gespeichert: null,
    vorgemerkt: null,
    laeuft: null,
    zeitgeber: null,
    fehlversuche: 0,
    gesichert: null,
    wartet: false,
    ungemerkt: false,
    verwaist: false,
    verworfen: false,
  });
  const eintrag = (k: K) => {
    const id = schluesselText(k);
    let e = eintraege.get(id);
    if (!e) {
      e = neu({ ...k });
      eintraege.set(id, e);
    }
    return e;
  };

  /** Eintrag samt Vorgemerktem fallen lassen; Wartende erfahren es. */
  const entferne = (id: string) => {
    const e = eintraege.get(id);
    if (!e) return;
    stoppeZeitgeber(e);
    e.vorgemerkt = null;
    e.verworfen = true;
    vergiss(id);
    if (e.verwaist) verwaisteNeu();
    melden();
  };

  const entferneAlle = (k: K) => {
    const text = schluesselText(k);
    for (const e of [...eintraege.values()])
      if (schluesselText(e.schluessel) === text) entferne(e.id);
  };

  const alle = () => true;
  const jetzt = (passt: (k: K) => boolean = alle) => {
    for (const e of eintraege.values()) {
      if (!passt(e.schluessel)) continue;
      stoppeZeitgeber(e);
      starten(e);
    }
  };
  /** Gibt es Unbestätigtes? Verwaistes zählt nicht: es wird nie geschrieben. */
  const ausstehend = (passt: (k: K) => boolean = alle) => {
    for (const e of eintraege.values())
      if (
        !e.verwaist &&
        (e.vorgemerkt !== null || e.laeuft !== null) &&
        passt(e.schluessel)
      )
        return true;
    return false;
  };

  /**
   * Die passenden Schlüssel sofort schreiben und die Bestätigung abwarten
   * (lva#1256): auch was erst nach einem laufenden Auftrag starten kann oder
   * während des Wartens dazukommt. `false`, sobald eines davon scheitert oder
   * nach `frist` ms noch etwas offen ist; die Texte bleiben dann vorgemerkt.
   */
  const schreibe = (
    passt: (k: K) => boolean,
    frist: number,
  ): Promise<boolean> =>
    new Promise<boolean>((resolve) => {
      let zeit: unknown = null;
      const ende = (ok: boolean) => {
        warter.delete(pruefe);
        if (zeit !== null) uhr.clearTimeout(zeit);
        resolve(ok);
      };
      const pruefe = (gescheitert?: K) => {
        if (gescheitert && passt(gescheitert)) return ende(false);
        jetzt(passt);
        if (!ausstehend(passt)) ende(true);
      };
      warter.add(pruefe);
      zeit = uhr.setTimeout(() => ende(false), frist);
      pruefe();
    });

  const jeden = (passt: (k: K) => boolean, f: (e: Eintrag<K>) => void) => {
    for (const e of eintraege.values()) if (passt(e.schluessel)) f(e);
  };
  const loese = (passt: (k: K) => boolean) => {
    const i = sperren.lastIndexOf(passt);
    if (i >= 0) sperren.splice(i, 1);
  };
  const verwaise = (
    e: Eintrag<K>,
    angaben?: { grund: VerwaistGrund; herkunft?: Herkunft },
  ) => {
    if (e.verwaist) return;
    stoppeZeitgeber(e);
    e.vorgemerkt = wertVon(e);
    e.gesichert = null;
    e.wartet = false;
    e.verwaist = e.vorgemerkt !== null;
    if (e.verwaist) {
      e.grund = angaben?.grund;
      e.herkunft = angaben?.herkunft;
      stelleBeiseite(e);
    } else aufraeumen(e);
  };

  // Texte einer früheren Sitzung: sofort nachschlagbar, noch nicht schreibbar.
  for (const g of optionen.vormerkung?.lesen() ?? []) {
    const id = g.id ?? schluesselText(g.schluessel);
    eintraege.set(id, {
      ...neu(g.schluessel),
      id,
      basis: g.basis ?? null,
      vorgaenger: g.vorgaenger ?? [],
      grund: g.grund,
      gespeichert: g.gespeichert ?? null,
      herkunft: g.herkunft,
      vorgemerkt: g.wert,
      verwaist: g.verwaist,
      wartet: !g.verwaist,
    });
  }
  // Frühere Rettungen standen unter ihrem Schlüssel: unter eigene Namen.
  for (const e of [...eintraege.values()])
    if (e.verwaist && e.id === schluesselText(e.schluessel)) stelleBeiseite(e);
  verwaisteNeu();

  return {
    /** Änderung unter dem Schlüssel ihres Dokuments vormerken; geschrieben wird nach der Ruhezeit. */
    vormerken(k: K, wert: string) {
      const e = eintrag(k);
      // Ohne offenen Text baut die Eingabe auf dem zuletzt Gelesenen auf;
      // mit offenem Text auf dessen Stand.
      if (e.vorgemerkt === null && e.laeuft === null) {
        e.basis = basen.get(e.id) ?? e.basis;
        e.vorgaenger = [];
      }
      e.vorgemerkt = wert;
      e.fehlversuche = 0;
      merke(e);
      if (!e.wartet && !gesperrt(k)) planen(e, ruhe);
    },
    /** Den Stand eines gelesenen Felds merken. Offene Texte behalten den, auf
     *  dem sie entstanden sind. */
    setzeBasis(k: K, basis: Basis) {
      const id = schluesselText(k);
      const alt = basen.get(id);
      // Eine überholte Lesung nimmt keinen neueren Stand zurück.
      if (alt && alt.fassung === basis.fassung && alt.stand > basis.stand)
        return;
      basen.set(id, basis);
      const e = eintraege.get(id);
      if (e && e.vorgemerkt === null && e.laeuft === null) e.basis = basis;
    },
    /** Neuester noch nicht bestätigter Text zu diesem Schlüssel (vorgemerkt oder laufend). */
    offen(k: K): string | null {
      const e = eintraege.get(schluesselText(k));
      if (!e) return null;
      return e.vorgemerkt ?? e.laeuft;
    },
    /** Ausdrücklich verwerfen: alles zu diesem Schlüssel. */
    verwerfen(k: K) {
      entferneAlle(k);
    },
    /** Eine einzelne Rettungskarte verwerfen. */
    verwerfenId(id: string) {
      entferne(id);
    },
    /** Den geretteten Text bewusst auf den jetzigen Stand setzen. `false`,
     *  wenn inzwischen Neueres offen ist oder er nicht abgelegt werden kann. */
    uebernehmen(id: string, basis: Basis): boolean {
      const rettung = eintraege.get(id);
      if (!rettung?.verwaist) return false;
      const wert = wertVon(rettung);
      const k = rettung.schluessel;
      const schon = eintraege.get(schluesselText(k));
      if (wert === null || (schon && wertVon(schon) !== null)) return false;
      basen.set(schluesselText(k), basis);
      const e = eintrag(k);
      e.basis = basis;
      e.vorgemerkt = wert;
      merke(e);
      entferne(id);
      if (!gesperrt(k)) planen(e, 0);
      return true;
    },
    /** Über das Ziel wird entschieden (Löschen, Zusammenführen): vorerst nicht
     *  schreiben, den neuesten Text festhalten. */
    anhalten(passt: (k: K) => boolean) {
      sperren.push(passt);
      jeden(passt, (e) => {
        e.gesichert = wertVon(e);
        stoppeZeitgeber(e);
      });
    },
    /** Das Ziel besteht fort: weiter wie zuvor. */
    fortsetzen(passt: (k: K) => boolean) {
      loese(passt);
      jeden(passt, (e) => {
        if (gesperrt(e.schluessel)) return;
        e.gesichert = null;
        if (e.verwaist) return;
        if (e.vorgemerkt === null) aufraeumen(e);
        else if (!e.wartet) planen(e, ruhe);
      });
      melden();
    },
    /** Das Ziel ist gelöscht: Unbestätigtes bleibt, wird aber nie geschrieben. */
    verwaisen(
      passt: (k: K) => boolean,
      angaben?: { grund: VerwaistGrund; herkunft?: Herkunft },
    ) {
      loese(passt);
      // Über eine Abschrift: `verwaise` benennt Einträge um.
      for (const e of [...eintraege.values()])
        if (passt(e.schluessel)) verwaise(e, angaben);
      verwaisteNeu();
      melden();
    },
    /** Festgehaltenes dauerhaft ablegen; `false`, wenn etwas davon nur im
     *  Arbeitsspeicher steht. */
    sichern(passt: (k: K) => boolean): boolean {
      let ok = true;
      for (const e of eintraege.values())
        if (passt(e.schluessel) && !merke(e)) ok = false;
      return ok;
    },
    /** Schlüssel mit festgehaltenem Text, über deren Ziel noch zu entscheiden ist. */
    gehalten(passt: (k: K) => boolean): K[] {
      return [...eintraege.values()]
        .filter(
          (e) => !e.verwaist && wertVon(e) !== null && passt(e.schluessel),
        )
        .map((e) => e.schluessel);
    },
    /** Texte aus der Vormerkung schreiben, deren Ziel es noch gibt; die
     *  übrigen als verwaist anbieten. Nicht prüfbar heißt verwaist. */
    async wiederaufnehmen(verloren: (k: K) => Promise<boolean>) {
      for (const e of [...eintraege.values()].filter((x) => x.wartet)) {
        let weg = true;
        try {
          weg = await verloren(e.schluessel);
        } catch {
          // Nicht prüfbar.
        }
        if (eintraege.get(e.id) !== e || !e.wartet) continue;
        e.wartet = false;
        if (weg) {
          verwaise(e);
          verwaisteNeu();
        } else if (!gesperrt(e.schluessel)) planen(e, ruhe);
        melden();
      }
    },
    /** Texte ohne Ziel, für die Anzeige (stabil bis zur nächsten Änderung). */
    verwaiste: () => verwaiste,
    /** Meldet jede Änderung an `verwaiste`; gibt die Abmeldung zurück. */
    beiVerwaisten(h: () => void) {
      hoerer.add(h);
      return () => {
        hoerer.delete(h);
      };
    },
    /** Alle Ruhezeiten abbrechen und sofort schreiben (Ansicht verlassen). */
    jetzt: () => jetzt(),
    /** Gibt es noch Ungeschriebenes (zu passenden Schlüsseln)? */
    ausstehend,
    /** Die passenden Schlüssel sofort schreiben und bestätigen lassen. */
    schreibe,
  };
}

/** Die Schreibketten der Übersetzungskorrekturen. */
export const korrekturAblage = (
  schreiben: Schreiben,
  optionen: AblageOptionen = {},
) => schreibKetten(korrekturSchluesselText, schreiben, optionen);

export type KorrekturAblage = ReturnType<typeof korrekturAblage>;

const VORMERK_PRAEFIX = "lv.korrektur.";

/** Kurzer Name je Schlüssel; der volle Schlüssel steht im Eintrag selbst. */
const kurzName = (id: string) => {
  let a = 0x811c9dc5;
  let b = 5381;
  for (let i = 0; i < id.length; i += 1) {
    const z = id.charCodeAt(i);
    a = Math.imul(a ^ z, 0x01000193);
    b = Math.imul(b, 33) ^ z;
  }
  return `${VORMERK_PRAEFIX}${(a >>> 0).toString(16)}-${(b >>> 0).toString(16)}-${id.length}`;
};

/** Vormerkung im `localStorage` des Fensters: synchron, je Schlüssel ein
 *  Eintrag. Nichts davon geht ins Log. */
export function speicherVormerkung(
  speicher: () => Storage | null | undefined,
): Vormerkung {
  const loeschen = (id: string) => {
    try {
      speicher()?.removeItem(kurzName(id));
    } catch {
      // Speicher nicht erreichbar: dann steht dort auch nichts.
    }
  };
  return {
    loeschen,
    setzen(id, gemerkt) {
      try {
        const s = speicher();
        if (!s) return false;
        s.setItem(kurzName(id), JSON.stringify(gemerkt));
        return true;
      } catch {
        // Voll: ein älterer Stand darf nicht wiederkommen.
        loeschen(id);
        return false;
      }
    },
    lesen() {
      const gefunden: Gemerkt[] = [];
      try {
        const s = speicher();
        for (let i = 0; s && i < s.length; i += 1) {
          const name = s.key(i);
          if (!name?.startsWith(VORMERK_PRAEFIX)) continue;
          try {
            const g = JSON.parse(s.getItem(name) ?? "") as Gemerkt;
            const k = g.schluessel;
            if (
              typeof g.wert === "string" &&
              typeof k?.seite === "string" &&
              typeof k.text === "string" &&
              typeof k.lang === "string"
            )
              gefunden.push({
                ...g,
                verwaist: g.verwaist === true,
                // Unvollständiger Stand ist kein Stand.
                basis:
                  typeof g.basis?.fassung === "string" &&
                  typeof g.basis.stand === "number"
                    ? g.basis
                    : null,
                vorgaenger: Array.isArray(g.vorgaenger)
                  ? g.vorgaenger.filter((v) => typeof v === "string")
                  : [],
              });
          } catch {
            // Unlesbarer Eintrag: bleibt liegen.
          }
        }
      } catch {
        return gefunden;
      }
      return gefunden;
    },
  };
}

/**
 * Eine Aktion, die Ziele löschen oder ändern kann (Buch löschen,
 * Zusammenführen): vorher alles festhalten, nachher jedes Ziel prüfen. Was
 * verloren oder nicht prüfbar ist, wird verwaist; der Rest wird geschrieben.
 * Gilt auch, wenn die Aktion scheitert: sie kann halb durchgelaufen sein.
 */
export async function unterSicherung<K extends object, T>(
  ablage: Pick<
    ReturnType<typeof schreibKetten<K>>,
    "anhalten" | "fortsetzen" | "verwaisen" | "gehalten"
  >,
  passt: (k: K) => boolean,
  aktion: () => Promise<T>,
  verloren: (k: K) => Promise<boolean>,
): Promise<T> {
  ablage.anhalten(passt);
  try {
    return await aktion();
  } finally {
    const geprueft = new Set<K>();
    const weg = new Set<K>();
    for (;;) {
      // Während des Prüfens Getipptes kommt in die nächste Runde.
      const offen = ablage.gehalten(passt).filter((k) => !geprueft.has(k));
      if (offen.length === 0) break;
      for (const k of offen) {
        geprueft.add(k);
        if (await verloren(k).catch(() => true)) weg.add(k);
      }
    }
    if (weg.size > 0) ablage.verwaisen((k) => weg.has(k));
    ablage.fortsetzen(passt);
  }
}
