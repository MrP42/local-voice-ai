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
//    ausdrücklich verworfen ist (`verwerfen`). Solange über ein Ziel noch
//    entschieden wird (`anhalten`), vergisst auch ein gelungenes Schreiben den
//    Text nicht: die Datei kann gleich ohne Ziel sein.
// 5. Mit `vormerkung` steht jeder unbestätigte Text synchron außerhalb des
//    Arbeitsspeichers. Ein neuer Start schreibt ihn erst, nachdem sein Ziel
//    geprüft ist (`wiederaufnehmen`).

export type KorrekturSchluessel = {
  seite: string;
  text: string;
  lang: string;
};

type Ergebnis = { ok: true } | { ok: false; fehler: string };

export type Schreiben = (
  schluessel: KorrekturSchluessel,
  wert: string,
) => Promise<Ergebnis>;

/** Was von einem unbestätigten Text außerhalb des Arbeitsspeichers steht. */
export type Gemerkt<K = KorrekturSchluessel> = {
  schluessel: K;
  wert: string;
  verwaist: boolean;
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
  schluessel: K;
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

/** Ein Text, dessen Ziel gelöscht wurde. */
export type Verwaist<K = KorrekturSchluessel> = {
  id: string;
  schluessel: K;
  wert: string;
};

/** Die eine Stelle, die den Schlüssel bildet: der Rand des Originals zählt nicht,
 *  wie im Kern (`store_translation` schneidet ihn ab). */
export const korrekturSchluesselText = (k: KorrekturSchluessel) =>
  JSON.stringify([k.seite, k.text.trim(), k.lang]);

export function schreibKetten<K extends object>(
  schluesselText: (k: K) => string,
  schreiben: (k: K, wert: string) => Promise<Ergebnis>,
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
  /** Offene Sperren (`anhalten`), auch geschachtelt. */
  const sperren: ((k: K) => boolean)[] = [];
  const gesperrt = (k: K) => sperren.some((s) => s(k));
  const wertVon = (e: Eintrag<K>) => e.vorgemerkt ?? e.laeuft ?? e.gesichert;
  const merke = (e: Eintrag<K>) => {
    const wert = wertVon(e);
    if (!optionen.vormerkung || wert === null) return;
    const { schluessel, verwaist } = e;
    const ok = optionen.vormerkung.setzen(schluesselText(schluessel), {
      schluessel,
      wert,
      verwaist,
    });
    if (!ok && !e.ungemerkt) optionen.nichtVorgemerkt?.(schluessel);
    e.ungemerkt = !ok;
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
      }));
    for (const h of hoerer) h();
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
      vergiss(schluesselText(e.schluessel));
  };

  const starten = (e: Eintrag<K>) => {
    if (e.laeuft !== null || e.vorgemerkt === null) return;
    if (e.wartet || e.verwaist || gesperrt(e.schluessel)) return;
    const wert = e.vorgemerkt;
    e.vorgemerkt = null;
    e.laeuft = wert;
    const fertig = (ok: boolean, meldung?: string) => {
      e.laeuft = null;
      if (e.verworfen) return melden();
      if (e.verwaist) {
        // Verwaist bleibt verwaist: nur ausdrücklich verwerfen entfernt ihn.
        if (e.vorgemerkt === null) e.vorgemerkt = wert;
        verwaisteNeu();
        melden();
        return;
      }
      if (ok) {
        e.fehlversuche = 0;
        optionen.gespeichert?.(e.schluessel, wert);
        // Kam inzwischen Neueres, wird es jetzt geschrieben.
        if (e.vorgemerkt !== null && e.zeitgeber === null) starten(e);
        aufraeumen(e);
        melden();
        return;
      }
      optionen.fehler?.(e.schluessel, meldung ?? "");
      // Der fehlgeschlagene Text bleibt vorgemerkt, außer es kam Neueres.
      if (e.vorgemerkt === null) e.vorgemerkt = wert;
      const i = Math.min(e.fehlversuche, wiederholung.length - 1);
      e.fehlversuche += 1;
      if (!gesperrt(e.schluessel)) planen(e, wiederholung[i]);
      melden(e.schluessel);
    };
    let ergebnis: Promise<Ergebnis>;
    try {
      ergebnis = schreiben(e.schluessel, wert);
    } catch (err) {
      fertig(false, String(err));
      return;
    }
    ergebnis.then(
      (r) => (r.ok ? fertig(true) : fertig(false, r.fehler)),
      (err) => fertig(false, String(err)),
    );
  };

  const neu = (schluessel: K): Eintrag<K> => ({
    schluessel,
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
  const verwaise = (e: Eintrag<K>) => {
    stoppeZeitgeber(e);
    e.vorgemerkt = wertVon(e);
    e.gesichert = null;
    e.wartet = false;
    e.verwaist = e.vorgemerkt !== null;
    if (e.verwaist) merke(e);
    else aufraeumen(e);
  };

  // Texte einer früheren Sitzung: sofort nachschlagbar, noch nicht schreibbar.
  for (const g of optionen.vormerkung?.lesen() ?? []) {
    eintraege.set(schluesselText(g.schluessel), {
      ...neu(g.schluessel),
      vorgemerkt: g.wert,
      verwaist: g.verwaist,
      wartet: !g.verwaist,
    });
  }
  verwaisteNeu();

  return {
    /** Änderung unter dem Schlüssel ihres Dokuments vormerken; geschrieben wird nach der Ruhezeit. */
    vormerken(k: K, wert: string) {
      const e = eintrag(k);
      e.vorgemerkt = wert;
      e.fehlversuche = 0;
      merke(e);
      if (e.verwaist) return verwaisteNeu();
      if (!e.wartet && !gesperrt(k)) planen(e, ruhe);
    },
    /** Neuester noch nicht bestätigter Text zu diesem Schlüssel (vorgemerkt oder laufend). */
    offen(k: K): string | null {
      const e = eintraege.get(schluesselText(k));
      if (!e) return null;
      return e.vorgemerkt ?? e.laeuft;
    },
    /** Ausdrücklich verwerfen. */
    verwerfen(k: K) {
      entferne(schluesselText(k));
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
    verwaisen(passt: (k: K) => boolean) {
      loese(passt);
      jeden(passt, verwaise);
      verwaisteNeu();
      melden();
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
        const id = schluesselText(e.schluessel);
        if (eintraege.get(id) !== e || !e.wartet) continue;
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
              gefunden.push({ ...g, verwaist: g.verwaist === true });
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
