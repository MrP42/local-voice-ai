import { emit, listen } from "@tauri-apps/api/event";
import { toast } from "sonner";
import { commands } from "@/bindings";
import i18n from "@/i18n";
import {
  hatOffeneEntwuerfe,
  saveBeforeLeave,
} from "@/components/settings/meetings/notes/leaveGuard";
import {
  beiNotizEingabe,
  hatUngesicherteNotizen,
  notizenVorEnde,
} from "@/components/settings/meetings/notes/useNotesAutosave";
import {
  ausstandGruende,
  ausstandVorEnde,
  beiAusstandEingabe,
} from "@/lib/ausstand";
import {
  oberflaecheFreigeben,
  oberflaecheSperren,
} from "@/lib/sicherungssperre";
import { useVoiceCallStore } from "@/stores/voiceCallStore";

/** Kennung der Meldung nach gescheitertem Sichern. */
const MELDUNG = "beenden-ungesichert";

/** So oft fragt eine gesperrte Oberfläche den Kern, ob der Versuch noch läuft. */
const NACHFRAGE_MS = 2000;

/** Der letzte Versuch, der nicht sichern konnte. */
let ungesichert: { nummer: number; grund: string; gezeigt: boolean } | null =
  null;

/** Zählt Sicherungen: eine überholte oder zurückgenommene ändert nichts mehr. */
let lauf = 0;

/**
 * Sperrt die Oberfläche und sichert eigene Notizen, „Vorlesen“ samt
 * Stimmen-Baukasten, KI-Notizen und Sprachgespräch zugleich, jedes mit eigener
 * Frist unter der des Kerns: was hängt oder scheitert, hält das andere nicht
 * auf (lva#1367, lva#1447, lva#1449).
 * `null` heißt gesichert und aufgelegt, sonst steht hier, was offen blieb, und
 * der Anruf läuft weiter. Die Sperre bleibt in jedem Fall bis
 * `sicherungZuruecknehmen`.
 */
async function sichern(): Promise<{ offen: string | null; gilt: boolean }> {
  const nr = ++lauf;
  oberflaecheSperren();
  const [, , kiNotizen, gespraech] = await Promise.all([
    notizenVorEnde(),
    ausstandVorEnde(),
    // Eingaben während des Sicherns zählen als ungesichert.
    saveBeforeLeave().then(
      (gut) => gut && !hatOffeneEntwuerfe(),
      () => false,
    ),
    useVoiceCallStore
      .getState()
      .sichern()
      .catch(() => false),
  ]);
  const offen = i18n.t("voiceCall.fehler.beenden_offen");
  if (nr !== lauf) return { offen, gilt: false };
  const gruende: string[] = [];
  // Erst nach allen prüfen: zählt, was jetzt noch nicht gespeichert ist.
  if (hatUngesicherteNotizen())
    gruende.push(i18n.t("meetings.notes.quitBlocked"));
  gruende.push(...ausstandGruende().map((g) => i18n.t(g)));
  if (!kiNotizen) gruende.push(i18n.t("meetings.enhanced.quitBlocked"));
  if (gruende.length) {
    if (!gespraech) gruende.push(offen);
    return { offen: gruende.join(" "), gilt: true };
  }
  // Erst jetzt auflegen: scheitern die Notizen, läuft der Anruf weiter.
  const aufgelegt =
    gespraech && useVoiceCallStore.getState().gesichertAuflegen();
  return { offen: aufgelegt ? null : offen, gilt: true };
}

/** Die App bleibt offen: Sperre aufheben, der Anruf geht weiter. */
export function sicherungZuruecknehmen(): void {
  lauf++;
  oberflaecheFreigeben();
  useVoiceCallStore.getState().entsperren();
}

/**
 * Vor der Installation eines Updates, sie beendet die App. `null` heißt
 * gesichert; endet die App dann doch nicht, `sicherungZuruecknehmen` aufrufen.
 * Sonst der Hinweis, was offen blieb, und die Sperre ist schon aufgehoben.
 */
export async function sichernVorEnde(): Promise<string | null> {
  const { offen, gilt } = await sichern();
  if (offen !== null && gilt) sicherungZuruecknehmen();
  return offen;
}

function meldungSchliessen(): void {
  if (ungesichert?.gezeigt) toast.dismiss(MELDUNG);
  ungesichert = null;
}

/**
 * Nach jeder neuen Eingabe aufrufen, die verloren gehen kann: „Ohne Sichern
 * beenden“ galt nur dem Stand, zu dem die Meldung erschien (lva#1375).
 */
export function verzichtEntwerten(): void {
  if (!ungesichert) return;
  const { nummer } = ungesichert;
  meldungSchliessen();
  void emit("app-quit-invalidated", { nummer });
}

type Gespraech = ReturnType<typeof useVoiceCallStore.getState>;
const beitraege = (s: Gespraech): string =>
  JSON.stringify(
    s.lines.filter((l) => l.role === "user").map((l) => [l.id, l.text]),
  );

/** Im Gespräch wird gesprochen, ein Text abgeschickt oder ein Beitrag kommt dazu: eine neue Eingabe. */
function neueEingabe(jetzt: Gespraech, vorher: Gespraech): boolean {
  return (
    (jetzt.state === "hearing" && vorher.state !== "hearing") ||
    jetzt.angenommen !== vorher.angenommen ||
    (jetzt.lines !== vorher.lines && beitraege(jetzt) !== beitraege(vorher))
  );
}

/**
 * Beenden über das Symbol im Infobereich (`beenden.rs`). Hier wird nur
 * gesichert, gemeldet und um den Verzicht gebeten; ob die App endet, entscheidet
 * allein der Kern. Alles trägt die Nummer des Versuchs.
 *
 * - `app-quit-requested` n: sichern, dann genau eine `app-quit-ready`
 * - `app-quit-held` n: Antwort „nicht gesichert“ angenommen, Meldung zeigen
 * - `app-quit-released` n: Versuch vorbei, die App bleibt offen
 *
 * Gesperrt ist die Oberfläche vom Fragen bis zu einem der beiden letzten. Gehen
 * sie verloren, sagt `commands.quitAttempt()`, dass der Versuch vorbei ist.
 */
export function installQuitGuard(): () => void {
  let versuch: number | null = null;
  let nachfrage: ReturnType<typeof setInterval> | undefined;
  const freigeben = (nummer: number) => {
    if (versuch !== nummer) return;
    versuch = null;
    clearInterval(nachfrage);
    sicherungZuruecknehmen();
  };
  const sperren = (nummer: number) => {
    versuch = nummer;
    clearInterval(nachfrage);
    nachfrage = setInterval(() => {
      void commands.quitAttempt().then(
        (laufend) => laufend !== nummer && freigeben(nummer),
        () => undefined,
      );
    }, NACHFRAGE_MS);
  };
  const hoerer = [
    listen<number>("app-quit-requested", async ({ payload: nummer }) => {
      meldungSchliessen();
      sperren(nummer);
      const { offen, gilt } = await sichern();
      // Inzwischen zurückgenommen oder überholt: das Ergebnis gilt niemandem mehr.
      if (!gilt) return;
      if (offen !== null)
        ungesichert = { nummer, grund: offen, gezeigt: false };
      await emit("app-quit-ready", { nummer, gesichert: offen === null });
    }),
    listen<number>("app-quit-held", ({ payload: nummer }) => {
      freigeben(nummer);
      if (ungesichert?.nummer !== nummer) return;
      ungesichert.gezeigt = true;
      toast.error(ungesichert.grund, {
        id: MELDUNG,
        duration: 30_000,
        action: {
          label: i18n.t("meetings.enhanced.quitAnyway"),
          onClick: () => {
            if (ungesichert?.nummer !== nummer) return;
            void emit("app-quit-discard", { nummer });
          },
        },
      });
    }),
    listen<number>("app-quit-released", ({ payload: nummer }) => {
      freigeben(nummer);
      if (ungesichert?.nummer === nummer) meldungSchliessen();
    }),
  ];
  const abbestellen = useVoiceCallStore.subscribe((jetzt, vorher) => {
    if (ungesichert && neueEingabe(jetzt, vorher)) verzichtEntwerten();
  });
  const notizenAbbestellen = beiNotizEingabe(verzichtEntwerten);
  const ausstandAbbestellen = beiAusstandEingabe(verzichtEntwerten);
  return () => {
    abbestellen();
    notizenAbbestellen();
    ausstandAbbestellen();
    clearInterval(nachfrage);
    hoerer.forEach((h) => void h.then((fn) => fn()));
  };
}
