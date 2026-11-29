import React, {
  useEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { useTranslation } from "react-i18next";
import { X } from "lucide-react";
import {
  Glyph,
  PLAYBACK_RATES,
  SKIP_BACK_SECONDS,
  SKIP_FORWARD_SECONDS,
  SkipGlyph,
  formatPlayTime,
  seekKeyTarget,
} from "../../ui/AudioPlayer";
import type { Playback, PlayTrack } from "./playback";

/** Zustand der Wiedergabe als React-Wert (eine Quelle fuer Leiste und Transkript). */
export const usePlayback = (playback: Playback) =>
  useSyncExternalStore(playback.subscribe, playback.get);

const FOCUS =
  "focus:outline-none focus-visible:outline-2 focus-visible:outline-solid focus-visible:outline-offset-1 focus-visible:outline-logo-primary";

/**
 * Tempo: Knopf mit dem aktuellen Wert und einer Liste darüber (Menü mit
 * `menuitemradio`). Pfeiltasten, Pos1/Ende, Esc und Tab wie in jedem Menü der App;
 * Klick daneben schließt. Die Liste öffnet nach oben: die Leiste steht unten.
 */
const RateMenu: React.FC<{
  rate: number;
  onRate: (rate: number) => void;
  className: string;
}> = ({ rate, onRate, className }) => {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const wrap = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const items = () =>
    Array.from(
      list.current?.querySelectorAll<HTMLButtonElement>(
        "[role=menuitemradio]",
      ) ?? [],
    );

  useEffect(() => {
    if (!open) return;
    items()
      .find((item) => item.getAttribute("aria-checked") === "true")
      ?.focus({ preventScroll: true });
    const onDown = (event: MouseEvent) => {
      if (!wrap.current?.contains(event.target as Node)) setOpen(false);
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, [open]);

  const close = () => {
    setOpen(false);
    button.current?.focus();
  };
  const onKeyDown = (event: React.KeyboardEvent) => {
    if (!open) return;
    const all = items();
    const at = all.indexOf(document.activeElement as HTMLButtonElement);
    const go = (index: number) => {
      event.preventDefault();
      all[(index + all.length) % all.length]?.focus();
    };
    if (event.key === "ArrowDown") go(at + 1);
    else if (event.key === "ArrowUp") go(at - 1);
    else if (event.key === "Home") go(0);
    else if (event.key === "End") go(all.length - 1);
    else if (event.key === "Escape" || event.key === "Tab") {
      event.preventDefault();
      close();
    }
  };

  return (
    <div ref={wrap} className={`relative ${className}`} onKeyDown={onKeyDown}>
      <button
        ref={button}
        type="button"
        data-testid="play-dock-rate"
        aria-label={t("meetings.playDock.rateValue", { rate: `${rate}×` })}
        title={t("meetings.playDock.rate")}
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen((o) => !o)}
        onKeyDown={(event) => {
          if (!open && (event.key === "ArrowUp" || event.key === "ArrowDown")) {
            event.preventDefault();
            setOpen(true);
          }
        }}
        className={`h-7 min-w-[2.25rem] cursor-pointer rounded-md border px-1.5 text-xs font-semibold tabular-nums transition-colors hover:bg-mid-gray/15 ${FOCUS} ${
          rate === 1
            ? "border-transparent text-text/80"
            : "border-logo-primary/40 bg-logo-primary/10 text-text"
        }`}
      >
        {`${rate}×`}
      </button>
      {open && (
        <div
          ref={list}
          role="menu"
          aria-label={t("meetings.playDock.rate")}
          className="absolute bottom-full end-0 z-40 mb-1.5 min-w-[5rem] rounded-lg border border-mid-gray/30 bg-background py-1 shadow-lg"
        >
          {PLAYBACK_RATES.map((value) => (
            <button
              key={value}
              type="button"
              role="menuitemradio"
              aria-checked={value === rate}
              tabIndex={-1}
              onClick={() => {
                onRate(value);
                close();
              }}
              className={`block w-full cursor-pointer px-3 py-1 text-start text-xs tabular-nums hover:bg-mid-gray/15 focus:bg-mid-gray/15 focus:outline-none ${
                value === rate ? "font-semibold text-text" : "text-text/80"
              }`}
            >
              {`${value}×`}
            </button>
          ))}
        </div>
      )}
    </div>
  );
};

interface PlayDockProps {
  playback: Playback;
  /** Beschriftung der Spuren im Umschalter (wie an den Spur-Playern). */
  labels: Record<PlayTrack, string>;
}

/**
 * lva#1026 (Y4): die schwebende Wiedergabe-Leiste unten mittig über der Arbeitsfläche.
 * Sie erscheint, sobald etwas abspielt, und zeigt dieselben `<audio>` wie die
 * Spur-Player der Spalte „Bedienung“ (`playback.ts`): Abspielen/Pause, ±10/30 s, Zeit,
 * Zeitstrahl (Tastatur wie am Spur-Player, lva#293), Tempo, Schließen; bei zwei Spuren
 * der Umschalter Ich/Gegenseite. Schließen hält an und blendet aus.
 *
 * Schmal (Container unter 30rem) und mit zwei Spuren in zwei Zeilen: oben Spur, Tempo,
 * Schließen; unten Transport und Zeitstrahl. So bleibt alles bedienbar, ohne Überlauf.
 */
export const PlayDock: React.FC<PlayDockProps> = ({ playback, labels }) => {
  const { t } = useTranslation();
  const state = usePlayback(playback);
  if (!state.open || !state.track) return null;
  const { playing, time, duration, rate, track, tracks } = state;
  const two = tracks.length > 1;
  const total = formatPlayTime(duration);
  const elapsed = formatPlayTime(time);

  const onSeekKey = (event: React.KeyboardEvent<HTMLInputElement>) => {
    const target = seekKeyTarget(event, time, duration || NaN);
    if (target === null) return;
    event.preventDefault();
    playback.seek(target);
  };

  return (
    <div
      className="@container pointer-events-auto w-[min(40rem,100%)]"
      data-testid="play-dock"
      data-track={track}
      data-playing={playing ? "true" : "false"}
    >
      <div
        role="region"
        aria-label={t("meetings.playDock.label")}
        className={`flex flex-wrap items-center gap-x-1.5 gap-y-1 border border-mid-gray/30 bg-background py-1.5 ps-2 pe-1.5 text-text shadow-lg ${
          two ? "rounded-[22px] @max-[30rem]:rounded-2xl" : "rounded-[22px]"
        }`}
      >
        {two && (
          <div
            role="group"
            aria-label={t("meetings.playDock.track")}
            data-testid="play-dock-tracks"
            className="order-1 inline-flex shrink-0 rounded-full border border-mid-gray/30 p-0.5"
          >
            {tracks.map((id) => (
              <button
                key={id}
                type="button"
                aria-pressed={id === track}
                data-track={id}
                onClick={() => playback.switchTrack(id)}
                className={`h-6 cursor-pointer rounded-full px-2.5 text-xs font-semibold transition-colors ${FOCUS} ${
                  id === track
                    ? "bg-logo-primary/15 text-text"
                    : "text-text/70 hover:bg-mid-gray/15 hover:text-text"
                }`}
              >
                {labels[id]}
              </button>
            ))}
          </div>
        )}
        {two && (
          <span
            aria-hidden="true"
            className="order-4 hidden h-0 basis-full @max-[30rem]:block"
          />
        )}
        <div
          className={`mplayer__transport ${two ? "order-2 @max-[30rem]:order-5" : "order-2"}`}
        >
          <button
            type="button"
            className="mbtn mbtn--sm"
            onClick={() => playback.skip(-SKIP_BACK_SECONDS)}
            aria-label={t("meetings.playDock.back", {
              seconds: SKIP_BACK_SECONDS,
            })}
            title={t("meetings.playDock.back", { seconds: SKIP_BACK_SECONDS })}
          >
            <SkipGlyph seconds={SKIP_BACK_SECONDS} />
          </button>
          <button
            type="button"
            className="mbtn mbtn--primary mplayer__play"
            data-testid="play-dock-toggle"
            onClick={() => playback.toggle()}
            aria-label={
              playing
                ? t("meetings.playDock.pause")
                : t("meetings.playDock.play")
            }
          >
            <Glyph name={playing ? "pause" : "play"} />
          </button>
          <button
            type="button"
            className="mbtn mbtn--sm"
            onClick={() => playback.skip(SKIP_FORWARD_SECONDS)}
            aria-label={t("meetings.playDock.forward", {
              seconds: SKIP_FORWARD_SECONDS,
            })}
            title={t("meetings.playDock.forward", {
              seconds: SKIP_FORWARD_SECONDS,
            })}
          >
            <SkipGlyph seconds={SKIP_FORWARD_SECONDS} forward />
          </button>
        </div>
        <span
          aria-hidden="true"
          data-testid="play-dock-time"
          className={`shrink-0 text-end text-xs tabular-nums ${two ? "order-3 @max-[30rem]:order-6" : "order-3"}`}
          style={{ minWidth: `${total.length}ch` }}
        >
          {elapsed}
        </span>
        <input
          type="range"
          min="0"
          max={duration || 0}
          step="0.01"
          value={Math.min(time, duration || 0)}
          aria-label={t("meetings.playDock.position")}
          aria-valuetext={t("meetings.playDock.positionText", {
            time: elapsed,
            total,
          })}
          onChange={(event) => playback.seek(Number(event.target.value))}
          onKeyDown={onSeekKey}
          className={`mplayer__seek min-w-[4rem] ${two ? "order-4 @max-[30rem]:order-7" : "order-4"}`}
          style={
            {
              "--_seek": duration > 0 ? Math.min(1, time / duration) : 0,
            } as React.CSSProperties
          }
        />
        <span
          aria-hidden="true"
          data-testid="play-dock-total"
          className={`shrink-0 text-xs tabular-nums text-text/70 ${two ? "order-5 @max-[30rem]:order-8" : "order-5"}`}
        >
          {total}
        </span>
        <RateMenu
          rate={rate}
          onRate={playback.setRate}
          className={`shrink-0 ${two ? "order-6 @max-[30rem]:order-2 @max-[30rem]:ms-auto" : "order-6"}`}
        />
        <button
          type="button"
          data-testid="play-dock-close"
          onClick={() => playback.close()}
          aria-label={t("meetings.playDock.close")}
          title={t("meetings.playDock.close")}
          className={`inline-flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-full text-text/70 transition-colors hover:bg-mid-gray/15 hover:text-text ${FOCUS} ${
            two ? "order-7 @max-[30rem]:order-3" : "order-7"
          }`}
        >
          <X width={16} height={16} aria-hidden="true" />
        </button>
      </div>
    </div>
  );
};
