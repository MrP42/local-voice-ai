import React, { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { open as openFile } from "@tauri-apps/plugin-dialog";
import { Check, Globe, ImageIcon, RotateCcw } from "lucide-react";
import { commands, type CoverCandidate, type LibraryBook } from "@/bindings";
import { netzprofilJetzt, useNetzprofil } from "@/hooks/useNetzprofil";
import { assetUrl } from "@/lib/library/books";
import { sperreAus, type Sperre } from "@/lib/library/coverPreview";
import { Dialog } from "../ui/Dialog";
import { Button } from "../ui/Button";
import { BookCover } from "./BookCover";
import { CoverVorschau } from "./CoverVorschau";

/** Was gewählt ist: das aktuelle Cover, ein Vorschlag oder das generierte. */
type Choice =
  | { kind: "current" }
  | { kind: "generated" }
  | { kind: "candidate"; candidate: CoverCandidate };

/** Ablehnung der Netzsuche durch den Kern (gemeinsame Sperre aus lva#1334). */

/** ISBN, wie der Kern sie sendet (`isbn::normalize_isbn`), sonst `null`. */
export function sentIsbn(raw: string | null | undefined): string | null {
  let s = (raw ?? "").trim();
  if (/^isbn/i.test(s)) s = s.slice(4).replace(/^-1[03]/, "");
  s = s.replace(/^[: \u00a0-]+/, "");
  const d = s.replace(/[- \u2010\u2011]/g, "").toUpperCase();
  if (/^\d{9}[\dX]$/.test(d)) {
    let sum = 0;
    for (let i = 0; i < 10; i++)
      sum += (d[i] === "X" ? 10 : Number(d[i])) * (10 - i);
    return sum % 11 === 0 ? d : null;
  }
  if (/^97[89]\d{10}$/.test(d)) {
    let sum = 0;
    for (let i = 0; i < 13; i++) sum += Number(d[i]) * (i % 2 ? 3 : 1);
    return sum % 10 === 0 ? d : null;
  }
  return null;
}

/** Titel und Autoren, wie der Kern sie kürzt (200 bzw. 120 Zeichen). */
const cut = (s: string, n: number) => Array.from(s.trim()).slice(0, n).join("");

const keyOf = (c: CoverCandidate) =>
  c.source === "audio" ? "audio" : `ol-${c.cover_id}`;

/**
 * Cover ändern: zeigt das aktuelle Cover, das in die Hördatei eingebettete
 * Bild und die Cover passender Ausgaben aus Open Library zur Auswahl. Dazu
 * ein eigenes Bild von der Platte und das generierte Cover.
 *
 * Lokal wird sofort gesucht. Open Library fragt der Dialog nur auf
 * ausdrücklichen Klick an; vorher steht da, was hinausgeht und wohin.
 * Mit dem Profil „Nur lokal“ ist die Suche gesperrt, ebenso wenn der Kern sie
 * ablehnt (geschütztes Projekt, Codes in `lib/library/coverPreview.ts`).
 */
export const CoverDialog: React.FC<{
  book: LibraryBook | null;
  onClose(): void;
  /** Nach einer Änderung: Bibliothek neu laden. */
  onChanged(book: LibraryBook): Promise<void> | void;
}> = ({ book, onClose, onChanged }) => {
  const { t } = useTranslation();
  // Unbekannt (lädt, wechselt, Lesefehler) zählt wie gesperrt.
  const profil = useNetzprofil();
  const [candidates, setCandidates] = useState<CoverCandidate[]>([]);
  const [state, setState] = useState<"idle" | "loading" | "done" | "error">(
    "idle",
  );
  const [error, setError] = useState<string | null>(null);
  const [broken, setBroken] = useState<Set<string>>(new Set());
  const [choice, setChoice] = useState<Choice>({ kind: "current" });
  const [busy, setBusy] = useState(false);
  // Netzsuche: erst nach Klick; `gesperrt` meldet der Kern. `begonnen` merkt
  // sich, dass schon etwas hinausging (für den Hinweis), unabhängig von den
  // angezeigten Treffern; nur ein anderes Buch setzt es zurück.
  const [begonnen, setBegonnen] = useState(false);
  const [gesperrt, setGesperrt] = useState<Sperre | null>(null);
  const ticket = useRef(0);
  // Für welches Buch der Dialog gerade offen ist (Prüfung nach `await`).
  const offenFuer = useRef<string | null>(null);
  offenFuer.current = book?.id ?? null;
  const onlineKnopf = useRef<HTMLButtonElement>(null);
  const hinweis = useRef<HTMLParagraphElement>(null);

  const search = async (id: string, netz: boolean) => {
    // Regelwerk vor dem Versand merken; gesperrt oder unbekannt: nichts senden.
    const vorher = netz ? netzprofilJetzt() : undefined;
    if (netz && (vorher === undefined || vorher === "local_only")) return;
    const mine = ++ticket.current;
    setState("loading");
    setError(null);
    setBroken(new Set());
    if (netz) {
      setBegonnen(true);
      // Alte Netztreffer und ihre Wahl gelten für die neue Suche nicht mehr.
      setCandidates((c) => c.filter((x) => x.source === "audio"));
      setChoice((ch) =>
        ch.kind === "candidate" && ch.candidate.source !== "audio"
          ? { kind: "current" }
          : ch,
      );
    }
    const r = await commands.libraryCoverCandidates(id, netz);
    if (mine !== ticket.current) return;
    // Hat der Wechsel des Regelwerks inzwischen begonnen (auch vor dem nächsten
    // Zeichnen), gilt die Antwort nicht mehr; der Effekt auf `profil` räumt auf.
    if (netz && netzprofilJetzt() !== vorher) return;
    if (r.status === "ok") {
      setCandidates(r.data);
      setState("done");
      return;
    }
    const sperre = netz ? sperreAus(r.error) : null;
    if (sperre) {
      setGesperrt(sperre);
      setState("done");
      return;
    }
    setError(r.error);
    setState("error");
  };

  useEffect(() => {
    setCandidates([]);
    setBroken(new Set());
    setChoice({ kind: "current" });
    setBusy(false);
    setBegonnen(false);
    setGesperrt(null);
    if (!book) {
      ticket.current++;
      return;
    }
    const id = book.id;
    // Beim Öffnen nur lokal (Hördatei); nichts geht ins Netz.
    void search(id, false);
    // Beim Schließen die zwischengelegte Vorschau wegräumen.
    return () => {
      void commands.libraryCoverPreviewClear(id).catch(() => undefined);
    };
    // Nur beim Öffnen für ein anderes Buch neu suchen.
  }, [book?.id]);

  // Wechselt das Profil (auch während einer Suche), gilt nichts aus dem Netz
  // mehr: laufende Antworten verwerfen, Netztreffer und ihre Wahl entfernen.
  const erstesProfil = useRef(true);
  useEffect(() => {
    if (erstesProfil.current) {
      erstesProfil.current = false;
      return;
    }
    ticket.current++;
    setCandidates((c) => c.filter((x) => x.source === "audio"));
    setChoice((ch) =>
      ch.kind === "candidate" && ch.candidate.source !== "audio"
        ? { kind: "current" }
        : ch,
    );
    setState((st) => (st === "loading" ? "done" : st));
  }, [profil]);

  const sperre: Sperre | null =
    profil === undefined
      ? "unknown"
      : profil === "local_only"
        ? "localOnly"
        : gesperrt;

  // Wird der Knopf mit dem Fokus gesperrt, geht der Fokus auf den Hinweis
  // (ein gesperrter Knopf gibt den Fokus an den Body ab).
  const knopfFokus = useRef(false);
  useEffect(() => {
    const aktiv = document.activeElement;
    if (
      sperre &&
      knopfFokus.current &&
      (aktiv === onlineKnopf.current || aktiv === document.body || !aktiv)
    )
      hinweis.current?.focus();
  }, [sperre]);

  if (!book) return null;

  const visible = candidates.filter((c) => !broken.has(keyOf(c)));
  const isbn = sentIsbn(book.isbn);
  const titel = cut(book.title, 200);
  const autoren = cut(book.authors.join(" "), 120);
  const titelTeil = autoren
    ? t("library.cover.online.sendTitleAuthors", {
        title: titel,
        authors: autoren,
      })
    : t("library.cover.online.sendTitle", { title: titel });
  const hinaus = isbn
    ? t("library.cover.online.sendIsbnThen", { isbn, rest: titelTeil })
    : titelTeil;
  const hasCover = book.cover_source !== "generated";

  const finish = async (
    task: () => Promise<
      { status: "ok"; data: LibraryBook } | { status: "error"; error: string }
    >,
  ) => {
    setBusy(true);
    try {
      const r = await task();
      if (r.status === "error") {
        setError(r.error);
        return;
      }
      await onChanged(r.data);
      onClose();
    } finally {
      setBusy(false);
    }
  };

  const apply = () => {
    if (choice.kind === "current") return onClose();
    if (choice.kind === "generated")
      return void finish(() => commands.libraryCoverClear(book.id));
    const c = choice.candidate;
    if (c.source === "audio")
      return void finish(() => commands.libraryCoverFromAudio(book.id));
    // Netzbild nur bei geltendem, freiem Regelwerk (der Kern prüft zusätzlich).
    const jetzt = netzprofilJetzt();
    if (jetzt === undefined || jetzt === "local_only") return;
    return void finish(() =>
      commands.libraryCoverFetch(book.id, c.cover_id, c.isbn),
    );
  };

  const pickFile = async () => {
    const fuer = book.id;
    const picked = await openFile({
      multiple: false,
      filters: [
        {
          name: t("library.coverFiles"),
          extensions: ["jpg", "jpeg", "png", "webp", "epub"],
        },
      ],
    });
    if (typeof picked !== "string") return;
    // Während der Dateiauswahl geschlossen oder anderes Buch: nichts tun.
    if (offenFuer.current !== fuer) return;
    await finish(() => commands.libraryCoverFromFile(fuer, picked));
  };

  const tile = (
    key: string,
    selected: boolean,
    onSelect: () => void,
    image: React.ReactNode,
    label: string,
    sub?: string,
  ) => (
    <button
      type="button"
      key={key}
      className="library-cover-pick__tile"
      aria-pressed={selected}
      onClick={onSelect}
      data-testid="library-cover-tile"
      data-cover={key}
      title={sub ? `${label}: ${sub}` : label}
    >
      <span className="library-cover-pick__img">
        {image}
        {selected && (
          <span className="library-cover-pick__check" aria-hidden="true">
            <Check size={14} />
          </span>
        )}
      </span>
      <strong>{label}</strong>
      {sub && <span className="library-meta">{sub}</span>}
    </button>
  );

  return (
    <Dialog
      open
      onOpenChange={(o) => !o && !busy && onClose()}
      title={t("library.cover.title", { title: book.title })}
      closeLabel={t("library.cancel")}
      className="max-w-4xl library-dialog-touch"
      footer={
        <>
          <Button
            variant="primary"
            onClick={apply}
            disabled={busy || choice.kind === "current"}
            data-testid="library-cover-apply"
          >
            {t("library.cover.apply")}
          </Button>
          <Button onClick={onClose} disabled={busy}>
            {t("library.cancel")}
          </Button>
        </>
      }
    >
      <div className="library-cover-pick" data-testid="library-cover-dialog">
        <div className="library-bar">
          <Button
            icon={<ImageIcon size={16} aria-hidden="true" />}
            onClick={() => void pickFile()}
            disabled={busy}
            data-testid="library-cover-file"
          >
            {t("library.cover.fromFile")}
          </Button>
          <Button
            ref={onlineKnopf}
            variant="ghost"
            icon={<Globe size={16} aria-hidden="true" />}
            onClick={() => state !== "loading" && void search(book.id, true)}
            onFocus={() => (knopfFokus.current = true)}
            onBlur={(e) => {
              // Sperren löst kein Blur auf ein anderes Ziel aus.
              if (e.relatedTarget) knopfFokus.current = false;
            }}
            // Während der Suche bleibt der Knopf fokussierbar (aria-disabled),
            // damit der Fokus nicht verloren geht.
            aria-disabled={state === "loading" || undefined}
            disabled={busy || sperre != null}
            aria-describedby="library-cover-online-hint"
            data-testid="library-cover-online"
          >
            {state === "loading" && begonnen
              ? t("library.searching")
              : begonnen
                ? t("library.cover.online.again")
                : t("library.cover.online.search")}
          </Button>
          {hasCover && (
            <Button
              variant="ghost"
              icon={<RotateCcw size={16} aria-hidden="true" />}
              onClick={() =>
                void finish(() => commands.libraryCoverClear(book.id))
              }
              disabled={busy}
              data-testid="library-cover-restore"
            >
              {t("library.cover.restoreGenerated")}
            </Button>
          )}
        </div>
        <p
          ref={hinweis}
          tabIndex={-1}
          id="library-cover-online-hint"
          className="library-meta"
          data-testid="library-cover-online-hint"
          data-sperre={sperre ?? undefined}
        >
          {sperre
            ? t(`library.cover.online.blocked.${sperre}`)
            : begonnen
              ? t("library.cover.online.done", { what: hinaus })
              : t("library.cover.online.hint", { what: hinaus })}
        </p>
        <p
          className="library-cover-pick__consequence"
          data-testid="library-cover-consequence"
        >
          {choice.kind === "current"
            ? t("library.cover.consequenceNone")
            : t("library.cover.consequence")}
        </p>
        <div
          className="library-cover-pick__grid"
          role="group"
          aria-label={t("library.cover.choices")}
          aria-busy={state === "loading"}
        >
          {tile(
            "current",
            choice.kind === "current",
            () => setChoice({ kind: "current" }),
            <BookCover book={book} size="sm" />,
            t("library.cover.current"),
            hasCover
              ? t(`library.cover.source.${book.cover_source}`, {
                  defaultValue: "",
                })
              : t("library.cover.source.generated"),
          )}
          {hasCover &&
            tile(
              "generated",
              choice.kind === "generated",
              () => setChoice({ kind: "generated" }),
              <BookCover book={{ ...book, cover_path: null }} size="sm" />,
              t("library.cover.generated"),
            )}
          {visible.map((c) => {
            const key = keyOf(c);
            return tile(
              key,
              choice.kind === "candidate" && keyOf(choice.candidate) === key,
              () => setChoice({ kind: "candidate", candidate: c }),
              c.source !== "audio" ? (
                // Kein direkter Abruf aus dem Netz (lva#1384): Der Kern lädt
                // die Vorschau geprüft und liefert sie als Daten.
                <CoverVorschau
                  key={`${ticket.current}-${key}`}
                  coverId={c.cover_id}
                  bookId={book.id}
                  placeholderClassName="library-cover-pick__placeholder"
                  testId="library-cover"
                  onSperre={setGesperrt}
                />
              ) : (
                <img
                  src={assetUrl(c.preview) ?? undefined}
                  alt=""
                  draggable={false}
                  onError={() => {
                    setBroken((b) => new Set(b).add(key));
                    // Ein gewähltes Bild, das nicht lädt, ist keine Wahl mehr.
                    setChoice((ch) =>
                      ch.kind === "candidate" && keyOf(ch.candidate) === key
                        ? { kind: "current" }
                        : ch,
                    );
                  }}
                />
              ),
              c.source === "audio"
                ? t("library.cover.fromAudio")
                : t("library.cover.openLibrary"),
              c.label || undefined,
            );
          })}
        </div>
        <p
          className="library-cover-pick__status"
          role="status"
          aria-live="polite"
        >
          {state === "loading"
            ? t("library.cover.searching")
            : state === "error"
              ? error
              : state === "done" && visible.length === 0
                ? t("library.cover.none")
                : state === "done"
                  ? t("library.cover.found", { count: visible.length })
                  : ""}
        </p>
        {error && state !== "error" && (
          <p className="library-meta" role="alert">
            {error}
          </p>
        )}
      </div>
    </Dialog>
  );
};
