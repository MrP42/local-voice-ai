// lva#1256: Ein Kern-Nachbau, der in Node lebt und deshalb das Neuladen der
// Oberfläche übersteht. Er spricht beide Protokolle: das neue (Startabsicht,
// Stand je Feld, Auftragsnummern) und das frühere (Kennungsliste mit 1024
// Einträgen, Schreiben ohne Prüfung), damit dieselben Gegenläufe auf älteren
// Ständen scheitern. Neu ist eine Ansicht, die sich angemeldet hat.
import type { Page } from "@playwright/test";

import { stromKennung } from "./kernEreignisse";

type Args = Record<string, unknown>;
type Antwort = { ok: unknown } | { err: string } | { nicht: true };

type Start = {
  ticket: string;
  zustand: "beantragt" | "laeuft" | "fertig" | "fehler" | "abgebrochen";
  sitzung: number;
  fehler: string | null;
};

type Satz = {
  wert: string | null;
  stand: number;
  korrekturStand: number;
  auftraege: Start[];
};

export type Auftrag = {
  ticket: string;
  tickets: string[];
  text: string;
  lang: string;
  seite: string;
  running: boolean;
  abbruch: boolean;
  error: string | null;
};

/** So viele Kennungen fasste die frühere Sperrliste. */
const LISTE_MAX = 1024;
const ABGEBROCHEN = "transform_cancelled";

export class KernFake {
  sitzung = 0;
  seiten = new Map<string, { titel: string; text: string; tab: string }>();
  /** Fassung je Seite: zählt jeden Wechsel des Originals. */
  private fassungen = new Map<string, number>();
  saetze = new Map<string, Satz>();
  maschinell = new Map<string, string>();
  auftrag: Auftrag | null = null;
  auftraege: Auftrag[] = [];
  private liste: string[] = [];
  private warten = new Map<string, { ok: (v: Antwort) => void }>();
  /** Startaufrufe kommen erst mit `liefere` an. */
  halteStarts = false;
  private geparkt: [string, Args, (v: Antwort) => void][] = [];
  /** Die Antwort eines Starts geht verloren. */
  verschluckeAntwort = false;
  /** So viele Ablagen scheitern (Datenträger voll). */
  ablageFehlt = false;
  /** Ablagen, die auf `gibAblageFrei` warten. */
  halteAblage = false;
  private ablagen: (() => void)[] = [];
  statusGestoert = false;
  aufrufe: [string, Args][] = [];

  constructor(seiten: Record<string, string> = {}) {
    for (const [id, text] of Object.entries(seiten))
      this.seiten.set(id, {
        titel: `Seite ${id}`,
        text,
        tab: "translation",
      });
  }

  async verbinde(page: Page) {
    await page.exposeFunction("__kern", (cmd: string, args: Args) =>
      this.rufe(cmd, args),
    );
  }

  private get neu() {
    return this.sitzung > 0;
  }

  private schluessel(a: Args) {
    return JSON.stringify([
      a.pageId ?? "",
      String(a.text).trim(),
      a.targetLang,
    ]);
  }

  satz(a: Args): Satz {
    const k = this.schluessel(a);
    let s = this.saetze.get(k);
    if (!s) {
      s = { wert: null, stand: 0, korrekturStand: 0, auftraege: [] };
      this.saetze.set(k, s);
    }
    return s;
  }

  /** Feld einer Seite zu ihrem jetzigen Original. */
  feld(seite: string, lang = "English") {
    return this.satz({
      pageId: seite,
      text: this.seiten.get(seite)?.text ?? "",
      targetLang: lang,
    });
  }

  private fassung(seite: unknown) {
    return `${this.fassungen.get(String(seite ?? "")) ?? 0}.1`;
  }

  aendereOriginal(seite: string, text: string) {
    const s = this.seiten.get(seite);
    if (!s || s.text === text) return;
    s.text = text;
    this.fassungen.set(seite, (this.fassungen.get(seite) ?? 0) + 1);
  }

  /** Eine andere Stelle legt eine Korrektur ab (bestätigt). */
  schreibeFremd(seite: string, wert: string, lang = "English") {
    const s = this.feld(seite, lang);
    s.wert = wert;
    s.stand += 1;
    s.korrekturStand = s.stand;
  }

  /** Frühere Sperrliste: die älteste Kennung fällt heraus. */
  sperreKennung(ticket: string) {
    this.liste.push(ticket);
    if (this.liste.length > LISTE_MAX) this.liste.shift();
  }

  /** Viele weitere Starts desselben Felds, jeder sofort abgebrochen. */
  weitereStarts(seite: string, anzahl: number, lang = "English") {
    const s = this.feld(seite, lang);
    for (let i = 0; i < anzahl; i += 1) {
      this.sperreKennung(`weiterer-${i}`);
      s.auftraege.push({
        ticket: `weiterer-${i}`,
        zustand: "abgebrochen",
        sitzung: this.sitzung,
        fehler: null,
      });
      s.stand += 2;
    }
    s.auftraege = s.auftraege.slice(-16);
  }

  /** Geparkte Aufrufe kommen an; wurde neu geladen, hört niemand die Antwort. */
  async liefere() {
    this.halteStarts = false;
    for (const [cmd, args, antworte] of this.geparkt.splice(0)) {
      const r = this.rufe(cmd, args);
      // Ein begonnener Auftrag antwortet erst mit seinem Ende.
      void r.then(antworte);
    }
    await new Promise((weiter) => setImmediate(weiter));
  }

  get angekommen() {
    return this.geparkt.length;
  }

  /** Die hängenden Ablagen erreichen den Kern nie (Prozessende). */
  verwerfeAblagen() {
    this.halteAblage = false;
    this.ablagen = [];
  }

  gibAblageFrei() {
    this.halteAblage = false;
    for (const weiter of this.ablagen.splice(0)) weiter();
  }

  /** Den laufenden Auftrag beenden; der wartende Aufruf bekommt die Antwort. */
  beende(text: string | null, fehler: string | null = null) {
    const j = this.auftrag;
    if (!j?.running) return;
    j.running = false;
    j.error = fehler;
    const s = this.satz({
      pageId: j.seite,
      text: j.text,
      targetLang: j.lang,
    });
    for (const t of j.tickets) {
      const a = s.auftraege.find((x) => x.ticket === t);
      if (a) {
        a.zustand = fehler ? "fehler" : "fertig";
        a.fehler = fehler;
      }
    }
    s.stand += 1;
    if (text !== null)
      this.maschinell.set(
        this.schluessel({ pageId: j.seite, text: j.text, targetLang: j.lang }),
        text,
      );
    for (const t of j.tickets) {
      // Frühere Liste: auch Beendetes steht darin und fällt wieder heraus.
      if (!this.neu) this.sperreKennung(t);
      if (!this.verschluckeAntwort)
        this.warten.get(t)?.ok(fehler ? { err: fehler } : { ok: text ?? "" });
      this.warten.delete(t);
    }
  }

  /** Eine andere Stelle (Bibliothek) hat denselben Text bereits bestellt. */
  fremderAuftrag(seite: string, ticket: string, lang = "English") {
    const s = this.feld(seite, lang);
    s.auftraege.push({
      ticket,
      zustand: "laeuft",
      sitzung: this.sitzung,
      fehler: null,
    });
    s.stand += 2;
    const j: Auftrag = {
      ticket,
      tickets: [ticket],
      text: this.seiten.get(seite)!.text,
      lang,
      seite,
      running: true,
      abbruch: false,
      error: null,
    };
    this.auftrag = j;
    this.auftraege.push(j);
    return j;
  }

  /** Ereignis mit den Kennzeichen eines Auftrags, in beiden Formen. */
  ereignis(
    page: Page,
    name: string,
    auftrag: Auftrag,
    payload: Record<string, unknown> = {},
  ) {
    const mit = {
      kennung: stromKennung(auftrag.text, auftrag.lang),
      auftrag: auftrag.ticket,
      tickets: auftrag.tickets,
      ...payload,
    };
    return page.evaluate(
      ([n, p]) =>
        (
          window as unknown as { __emit: (n: string, p: unknown) => void }
        ).__emit(n as string, p),
      [name, mit] as const,
    );
  }

  private stand(a: Start) {
    return a.zustand === "beantragt" && a.sitzung !== this.sitzung
      ? "abgebrochen"
      : a.zustand;
  }

  private jobAntwort(j: Auftrag) {
    return {
      jobId: j.ticket,
      tickets: j.tickets,
      pageId: j.seite,
      lang: j.lang,
      textKey: "k",
      done: j.running ? 1 : 4,
      total: 4,
      chapters: 1,
      workers: [],
      partial: "",
      error: j.error,
      running: j.running,
      warnings: [],
    };
  }

  private ende(ticket: string, lang: string, seite: string, fehler: string) {
    return this.jobAntwort({
      ticket,
      tickets: [ticket],
      text: "",
      lang,
      seite,
      running: false,
      abbruch: false,
      error: fehler,
    });
  }

  private starte(a: Args): Antwort | Promise<Antwort> {
    const ticket = String(a.jobId ?? "");
    const s = this.satz(a);
    if (this.neu) {
      const start = s.auftraege.find((x) => x.ticket === ticket);
      if (!start) return { err: "translation_start_without_intent" };
      if (this.stand(start) !== "beantragt") return { err: ABGEBROCHEN };
      start.zustand = "laeuft";
      s.stand += 1;
    } else if (this.liste.includes(ticket)) return { err: ABGEBROCHEN };
    const laeuft = this.auftrag?.running ? this.auftrag : null;
    if (laeuft) {
      // Wie der Kern: derselbe Text und dieselbe Sprache schließen sich an.
      if (
        laeuft.text.trim() !== String(a.text).trim() ||
        laeuft.lang !== a.targetLang
      )
        return { err: "Es läuft bereits eine Übersetzung." };
      laeuft.tickets.push(ticket);
      return new Promise<Antwort>((ok) => this.warten.set(ticket, { ok }));
    }
    const j: Auftrag = {
      ticket,
      tickets: [ticket],
      text: String(a.text),
      lang: String(a.targetLang),
      seite: String(a.pageId ?? ""),
      running: true,
      abbruch: false,
      error: null,
    };
    this.auftrag = j;
    this.auftraege.push(j);
    return new Promise<Antwort>((ok) => this.warten.set(ticket, { ok }));
  }

  private lege(a: Args): Antwort {
    if (this.ablageFehlt) return { err: "Datenträger voll" };
    const s = this.satz(a);
    const wert = String(a.translation);
    if (!this.neu) {
      s.wert = wert;
      s.stand += 1;
      s.korrekturStand = s.stand;
      return { ok: null };
    }
    const seite = this.seiten.get(String(a.pageId));
    const basis = a.basis as { fassung: string; stand: number } | null;
    const vorgaenger = (a.vorgaenger as string[] | undefined) ?? [];
    const konflikt = (grund: string) => ({
      ok: { basis: null, konflikt: { grund, gespeichert: s.wert } },
    });
    if (!seite) return konflikt("seite_fehlt");
    if (!basis) return konflikt("ohne_stand");
    if (
      seite.text.trim() !== String(a.text).trim() ||
      basis.fassung !== this.fassung(a.pageId)
    )
      return konflikt("original_geaendert");
    if (
      s.korrekturStand > basis.stand &&
      s.wert !== null &&
      s.wert !== wert &&
      !vorgaenger.includes(s.wert)
    )
      return konflikt("neuer");
    s.wert = wert;
    s.stand += 1;
    s.korrekturStand = s.stand;
    return {
      ok: {
        basis: { fassung: this.fassung(a.pageId), stand: s.stand },
        konflikt: null,
      },
    };
  }

  async rufe(cmd: string, a: Args): Promise<Antwort> {
    const start =
      cmd === "tts_translate_intent" || (cmd === "tts_translate" && !this.neu);
    if (cmd.startsWith("tts_") || cmd.startsWith("page"))
      this.aufrufe.push([cmd, a]);
    if (start && this.halteStarts)
      return new Promise<Antwort>((ok) => this.geparkt.push([cmd, a, ok]));
    switch (cmd) {
      case "tts_ui_loaded":
        this.sitzung += 1;
        return { ok: this.sitzung };
      case "tts_correction_base": {
        const s = this.satz(a);
        return { ok: { fassung: this.fassung(a.pageId), stand: s.stand } };
      }
      case "tts_translate_intent": {
        const s = this.satz(a);
        const ticket = String(a.jobId);
        const schon = s.auftraege.find((x) => x.ticket === ticket);
        if (schon)
          return {
            err:
              this.stand(schon) === "abgebrochen"
                ? ABGEBROCHEN
                : "Diese Übersetzung wurde bereits gestartet.",
          };
        if (a.sitzung !== this.sitzung)
          return { err: "translation_view_outdated" };
        if (a.erwartet !== s.stand)
          return { err: "translation_state_outdated" };
        s.auftraege.push({
          ticket,
          zustand: "beantragt",
          sitzung: this.sitzung,
          fehler: null,
        });
        s.stand += 1;
        return { ok: s.stand };
      }
      case "tts_translate_revoke": {
        const s = this.satz(a);
        const ticket = String(a.jobId);
        const x = s.auftraege.find((y) => y.ticket === ticket);
        if (!x)
          s.auftraege.push({
            ticket,
            zustand: "abgebrochen",
            sitzung: this.sitzung,
            fehler: null,
          });
        else if (x.zustand === "beantragt") x.zustand = "abgebrochen";
        s.stand += 1;
        if (this.auftrag?.running && this.auftrag.tickets.includes(ticket))
          this.auftrag.abbruch = true;
        return { ok: null };
      }
      case "tts_translate":
        return this.starte(a);
      case "tts_translate_job": {
        if (this.statusGestoert) return { err: "Abfrage gestört" };
        const ticket = a.jobId as string | null | undefined;
        const j = this.auftrag;
        const passt =
          !!j &&
          j.text.trim() === String(a.text).trim() &&
          j.lang === a.targetLang;
        if (!ticket) return { ok: passt ? this.jobAntwort(j) : null };
        const fuer = this.auftraege.find((x) => x.tickets.includes(ticket));
        const lang = String(a.targetLang);
        const seite = String(a.pageId ?? "");
        if (!this.neu) {
          if (fuer?.running) return { ok: this.jobAntwort(fuer) };
          if (!this.liste.includes(ticket)) return { ok: null };
          return {
            ok: fuer
              ? this.jobAntwort(fuer)
              : this.ende(ticket, lang, seite, ABGEBROCHEN),
          };
        }
        if (fuer) return { ok: this.jobAntwort(fuer) };
        const s = this.satz(a);
        const x = s.auftraege.find((y) => y.ticket === ticket);
        if (x && this.stand(x) !== "beantragt" && this.stand(x) !== "laeuft")
          return {
            ok: this.ende(ticket, lang, seite, x.fehler ?? ABGEBROCHEN),
          };
        if (!x && typeof a.erwartet === "number" && s.stand > a.erwartet)
          return { ok: this.ende(ticket, lang, seite, ABGEBROCHEN) };
        return { ok: null };
      }
      case "tts_transform_cancel": {
        if (a.kind !== "translation") return { ok: null };
        const id = String(a.jobId ?? "");
        const j = this.auftrag;
        if (j?.running && (j.ticket === id || j.tickets.includes(id))) {
          j.abbruch = true;
          return { ok: null };
        }
        if (this.neu) return { err: "job_mismatch" };
        this.sperreKennung(id);
        return { ok: null };
      }
      case "tts_store_translation": {
        if (this.halteAblage)
          await new Promise<void>((weiter) => this.ablagen.push(weiter));
        return this.lege(a);
      }
      case "tts_cached_translation":
        return {
          ok:
            this.satz(a).wert ??
            this.maschinell.get(this.schluessel(a)) ??
            null,
        };
      case "tts_earlier_translation":
      case "tts_adopt_earlier_translation":
        return { ok: null };
      case "pages_list":
        return {
          ok: [...this.seiten].map(([id, s]) => ({ id, title: s.titel })),
        };
      case "page_state_load": {
        const s = this.seiten.get(String(a.id));
        return {
          ok: s
            ? JSON.stringify({
                text: s.text,
                tab: s.tab,
                translatedLangs: ["English"],
              })
            : null,
        };
      }
      case "page_state_save": {
        const s = this.seiten.get(String(a.id));
        if (s) {
          const neu = JSON.parse(String(a.state)) as {
            text?: string;
            tab?: string;
          };
          if (typeof neu.tab === "string") s.tab = neu.tab;
          if (typeof neu.text === "string")
            this.aendereOriginal(String(a.id), neu.text);
        }
        return { ok: null };
      }
      case "pages_delete": {
        const id = String(a.id);
        this.seiten.delete(id);
        this.fassungen.set(id, (this.fassungen.get(id) ?? 0) + 1);
        return { ok: null };
      }
      default:
        return { nicht: true };
    }
  }
}

type Buch = Record<string, unknown> & {
  id: string;
  text?: { page_id: string; origin: string } | null;
  audio?: {
    file: string;
    tracks?: { file: string; title: string }[];
    transcript_job?: string | null;
  } | null;
};

/** Zusätzlich die Bibliothek: Sie übersteht das Neuladen, und einzelne
 *  Befehle lassen sich vor oder nach ihrer Ausführung anhalten (Abbruch und
 *  Absturz mitten im Ersetzen eines Hörbuchs). */
export class BuchKern extends KernFake {
  /** Befehl kommt nicht an, bis `gibFrei` ihn durchlässt. */
  halte = new Set<string>();
  /** Befehl wird ausgeführt, seine Antwort bleibt aus. */
  halteAntwort = new Set<string>();
  private gehalten: [string, () => void][] = [];
  /** Befehle, die je angehalten wurden. */
  angehalten: string[] = [];

  constructor(
    public buecher: Buch[],
    seiten: Record<string, string>,
  ) {
    super(seiten);
  }

  anzahl(cmd: string) {
    return this.aufrufe.filter(([c]) => c === cmd).length;
  }

  gibFrei(cmd: string) {
    this.halte.delete(cmd);
    for (const [c, weiter] of this.gehalten) if (c === cmd) weiter();
    this.gehalten = this.gehalten.filter(([c]) => c !== cmd);
  }

  /** Prozessende: Was noch nicht angekommen ist, kommt nie an. */
  stuerzeAb() {
    this.halte.clear();
    this.halteAntwort.clear();
    this.gehalten = [];
    this.verwerfeAblagen();
  }

  private ersetze(
    id: unknown,
    audio: NonNullable<Buch["audio"]>,
    neu: boolean,
  ) {
    const b = this.buecher.find((x) => x.id === id)!;
    // Wie der Kern: Ein Text aus dem alten Hörbuch fällt beim Ersetzen weg.
    if (neu && b.text?.origin === "transcript") b.text = null;
    b.audio = audio;
    b.audio_path = `C:/lib/${b.id}/audio/${audio.file}`;
    b.audio_paths = (audio.tracks ?? []).map(
      (t) => `C:/lib/${b.id}/audio/${t.file}`,
    );
    return { ok: structuredClone(b) };
  }

  private bibliothek(cmd: string, a: Args): Antwort {
    switch (cmd) {
      case "library_list":
        return { ok: structuredClone(this.buecher) };
      case "library_save": {
        const b = structuredClone(a.book as Buch);
        this.buecher = [...this.buecher.filter((x) => x.id !== b.id), b];
        return { ok: b };
      }
      case "library_cover_from_audio":
        return { ok: this.buecher.find((x) => x.id === a.id) };
      case "library_audio_import":
        return this.ersetze(a.id, { file: "hoerbuch.mp3" }, true);
      case "library_audio_import_tracks": {
        const alt = this.buecher.find((x) => x.id === a.id)!.audio;
        const vorher = a.append ? (alt?.tracks ?? []) : [];
        const tracks = [
          ...vorher,
          ...(a.paths as string[]).map((_, i) => ({
            file: `teil_${String(vorher.length + i + 1).padStart(3, "0")}.mp3`,
            title: `Teil ${vorher.length + i + 1}`,
          })),
        ];
        return this.ersetze(a.id, { file: tracks[0].file, tracks }, !a.append);
      }
      case "meetings_delete":
        return { ok: null };
      default:
        return { nicht: true };
    }
  }

  async rufe(cmd: string, a: Args): Promise<Antwort> {
    const eigen = cmd.startsWith("library_") || cmd === "meetings_delete";
    if (eigen) this.aufrufe.push([cmd, a]);
    if (this.halte.has(cmd)) {
      this.angehalten.push(cmd);
      await new Promise<void>((weiter) => this.gehalten.push([cmd, weiter]));
    }
    const r = eigen ? this.bibliothek(cmd, a) : await super.rufe(cmd, a);
    if (this.halteAntwort.has(cmd)) await new Promise(() => {});
    return r;
  }
}
