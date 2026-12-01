import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { BookOpen, Pause, Play } from "lucide-react";
import type { LibraryBook } from "@/bindings";
import {
  toggleReaderPlayback,
  useReaderNowPlaying,
} from "@/lib/library/readerOrigin";
import { BookCover } from "./BookCover";
import { Button } from "../ui/Button";

/**
 * Dauerhaft eingehängte Statusregion der Bibliothek (lva#1033, Folge aus dem
 * Codex-Review #1021): Endet das Vorlesen regulär, setzt der Leser den Stand
 * auf `null`, und die Wiedergabeleiste samt ihrer Live-Region verschwindet.
 * Diese Region bleibt stehen und sagt dann „Vorlesen beendet“ an. Angesagt
 * wird nur der Wechsel von Vorlesen/Pause auf nichts, nie der Satzzähler.
 */
export function ReaderEndedStatus() {
  const { t } = useTranslation();
  const playing = useReaderNowPlaying();
  const wasPlaying = useRef(false);
  const [ended, setEnded] = useState(false);
  const isPlaying = playing !== null;
  useEffect(() => {
    if (wasPlaying.current && !isPlaying) setEnded(true);
    if (isPlaying) setEnded(false);
    wasPlaying.current = isPlaying;
  }, [isPlaying]);
  return (
    <div
      className="sr-only"
      role="status"
      aria-live="polite"
      data-testid="library-reader-ended"
    >
      {ended ? t("library.nowPlaying.ended") : ""}
    </div>
  );
}

/**
 * Wiedergabeleiste der Bibliothek für vorgelesene Bücher (lva#1011), wie der
 * Mini-Player unter iOS: Titel, Stand, Play/Pause und „Zum Leser“. Liest der
 * Leser ein Bibliotheksbuch vor (oder hält es an), bleibt sie unten stehen,
 * auch wenn man in der Bibliothek weiterblättert.
 */
export function ReaderNowPlayingBar({
  books,
}: {
  books: readonly LibraryBook[];
}) {
  const { t } = useTranslation();
  const playing = useReaderNowPlaying();
  if (!playing) return null;
  const book = books.find((b) => b.id === playing.bookId);
  const label = playing.speaking
    ? t("library.nowPlaying.pause")
    : t("library.nowPlaying.resume");
  return (
    <div className="library-player" data-testid="library-reader-player">
      <div
        className="library-audiobar"
        role="region"
        aria-label={t("library.nowPlaying.region", { title: playing.title })}
      >
        {book && <BookCover book={book} size="xs" />}
        <div className="library-nowplaying__text">
          <div className="library-title" style={{ WebkitLineClamp: 1 }}>
            {playing.title}
          </div>
          <div className="library-meta" data-testid="library-reader-player-sub">
            {/* Angekündigt werden nur Wechsel zwischen Vorlesen und Pause,
                nicht jeder Satz (Codex-Review #1021). */}
            <span role="status" aria-live="polite">
              {playing.speaking
                ? t("library.nowPlaying.speaking")
                : t("library.nowPlaying.paused")}
            </span>
            {playing.detail ? ` · ${playing.detail}` : ""}
          </div>
        </div>
        <div className="library-audiobar__keys">
          <Button
            variant="ghost"
            icon={
              playing.speaking ? (
                <Pause size={18} aria-hidden="true" />
              ) : (
                <Play size={18} aria-hidden="true" />
              )
            }
            aria-label={label}
            title={label}
            onClick={toggleReaderPlayback}
            data-testid="library-reader-player-toggle"
          />
          <Button
            variant="ghost"
            icon={<BookOpen size={18} aria-hidden="true" />}
            onClick={() =>
              window.dispatchEvent(
                new CustomEvent("lv-navigate", { detail: { section: "tts" } }),
              )
            }
            data-testid="library-reader-player-open"
          >
            {t("library.nowPlaying.open")}
          </Button>
        </div>
      </div>
    </div>
  );
}
