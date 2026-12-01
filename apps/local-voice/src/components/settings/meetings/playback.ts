import type { AudioPlayerHandle } from "../../ui/AudioPlayer";

/**
 * lva#1026 (Y4): EIN Wiedergabezustand fuer die Aufnahme einer Besprechung.
 *
 * Es gibt nur die beiden Spur-Player (Mikrofon bzw. Import, Gegenseite) mit ihrem
 * `<audio>`. Die schwebende Wiedergabe-Leiste, die Spur-Player in der Spalte
 * „Bedienung“ und die Hervorhebung der laufenden Transkriptzeile lesen und bedienen
 * dieselben Elemente: es laeuft nie eine zweite Quelle, und keine Anzeige kann einer
 * anderen widersprechen. Die Gruppe der Player (`AudioPlayerGroup`) haelt weiterhin
 * die eine Spur an, wenn die andere startet.
 */

export type PlayTrack = "mic" | "system";

export interface PlaybackState {
  /** Leiste sichtbar: seit dem ersten Abspielen bzw. Oeffnen, bis „Schließen“. */
  open: boolean;
  /** Die Spur, die die Leiste zeigt (zuletzt gespielt oder umgeschaltet). */
  track: PlayTrack | null;
  /** Vorhandene Spuren in fester Reihenfolge. */
  tracks: readonly PlayTrack[];
  playing: boolean;
  /** Sekunden. */
  time: number;
  duration: number;
  rate: number;
}

const ORDER: readonly PlayTrack[] = ["mic", "system"];
const ONLY_MIC: readonly PlayTrack[] = ["mic"];
const ONLY_SYSTEM: readonly PlayTrack[] = ["system"];
const NONE: readonly PlayTrack[] = [];

const EVENTS = [
  "play",
  "pause",
  "ended",
  "timeupdate",
  "seeked",
  "durationchange",
  "loadedmetadata",
  "ratechange",
  "emptied",
] as const;

const EMPTY: PlaybackState = {
  open: false,
  track: null,
  tracks: NONE,
  playing: false,
  time: 0,
  duration: 0,
  rate: 1,
};

export interface Playback {
  subscribe: (listener: () => void) => () => void;
  get: () => PlaybackState;
  /** Spur-Player an- bzw. abmelden (Callback-Ref des Players). */
  attach: (track: PlayTrack, handle: AudioPlayerHandle | null) => void;
  /** Leiste zeigen, ohne abzuspielen. */
  show: () => void;
  /** Anhalten und ausblenden. */
  close: () => void;
  toggle: () => void;
  /** Auf `seconds` springen (Wiedergabe laeuft weiter bzw. bleibt angehalten). */
  seek: (seconds: number) => void;
  skip: (seconds: number) => void;
  setRate: (rate: number) => void;
  /** Andere Spur an derselben Stelle; lief die Wiedergabe, laeuft sie dort weiter. */
  switchTrack: (track: PlayTrack) => void;
}

export function createPlayback(): Playback {
  const handles: Record<PlayTrack, AudioPlayerHandle | null> = {
    mic: null,
    system: null,
  };
  const detach: Record<PlayTrack, (() => void) | null> = {
    mic: null,
    system: null,
  };
  const listeners = new Set<() => void>();
  let open = false;
  let chosen: PlayTrack | null = null;
  let state = EMPTY;

  const element = (track: PlayTrack | null) =>
    track ? (handles[track]?.audio() ?? null) : null;
  const tracks = (): readonly PlayTrack[] => {
    const mic = element("mic") !== null;
    const system = element("system") !== null;
    return mic && system ? ORDER : mic ? ONLY_MIC : system ? ONLY_SYSTEM : NONE;
  };
  const current = (list: readonly PlayTrack[]): PlayTrack | null =>
    chosen && list.includes(chosen) ? chosen : (list[0] ?? null);

  const emit = () => {
    const list = tracks();
    const track = current(list);
    const audio = element(track);
    const next: PlaybackState = {
      open: open && list.length > 0,
      track,
      tracks: list,
      playing: !!audio && !audio.paused && !audio.ended,
      time: audio?.currentTime ?? 0,
      duration: audio && isFinite(audio.duration) ? audio.duration : 0,
      rate: audio?.playbackRate ?? 1,
    };
    const same = (Object.keys(next) as (keyof PlaybackState)[]).every(
      (key) => next[key] === state[key],
    );
    if (same) return;
    state = next;
    listeners.forEach((listener) => listener());
  };

  const active = () => element(current(tracks()));
  const seek = (seconds: number) => {
    const audio = active();
    if (!audio) return;
    const end = isFinite(audio.duration) ? audio.duration : seconds;
    audio.currentTime = Math.min(Math.max(0, seconds), end);
    emit();
  };

  return {
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    get: () => state,
    attach(track, handle) {
      detach[track]?.();
      detach[track] = null;
      handles[track] = handle;
      const audio = handle?.audio() ?? null;
      if (audio) {
        const onEvent = (event: Event) => {
          // Wer abspielt (Leiste, Spalte, Zeitmarke, Hoerprobe), zeigt die Leiste.
          if (event.type === "play") {
            chosen = track;
            open = true;
          }
          // lva#1058: Tempo gilt fuer beide Spuren, auch wenn es im Spur-Player der
          // Spalte gewaehlt wurde. Bei gleichem Tempo endet die Weitergabe.
          if (event.type === "ratechange") {
            ORDER.forEach((other) => {
              if (other === track) return;
              if (element(other)?.playbackRate === audio.playbackRate) return;
              handles[other]?.setRate(audio.playbackRate);
            });
          }
          emit();
        };
        EVENTS.forEach((name) => audio.addEventListener(name, onEvent));
        detach[track] = () =>
          EVENTS.forEach((name) => audio.removeEventListener(name, onEvent));
      }
      emit();
    },
    show() {
      open = true;
      emit();
    },
    close() {
      ORDER.forEach((track) => element(track)?.pause());
      open = false;
      emit();
    },
    toggle() {
      const audio = active();
      if (!audio) return;
      if (!audio.paused && !audio.ended) audio.pause();
      else void audio.play().catch(() => {});
    },
    seek,
    skip(seconds) {
      const audio = active();
      if (!audio || !isFinite(audio.duration)) return;
      seek(audio.currentTime + seconds);
    },
    setRate(rate) {
      ORDER.forEach((track) => handles[track]?.setRate(rate));
    },
    switchTrack(track) {
      const list = tracks();
      const from = current(list);
      if (!list.includes(track) || from === track) return;
      const source = element(from);
      const target = element(track);
      chosen = track;
      if (source && target) {
        const wasPlaying = !source.paused && !source.ended;
        const at = source.currentTime;
        if (wasPlaying) source.pause();
        target.currentTime = isFinite(target.duration)
          ? Math.min(at, target.duration)
          : at;
        if (wasPlaying) void target.play().catch(() => {});
      }
      emit();
    },
  };
}

/** Kanal der Spur im Transkript: 1 ist die Gegenseite, alles andere das Mikrofon bzw. der Import. */
const onTrack = (channel: number, track: PlayTrack | null) =>
  track === null || (track === "system") === (channel === 1);

/**
 * Die Transkriptzeile zur Abspielzeit `ms` (wie `slideAt`): bevorzugt eine Zeile der
 * gespielten Spur, in deren Zeitraum `ms` faellt, sonst irgendeine laufende Zeile, sonst
 * die zuletzt begonnene. `null` vor der ersten Zeile.
 */
export const segmentAt = (
  segments: readonly {
    segment_index: number;
    start_ms: number;
    end_ms: number;
    channel: number;
  }[],
  ms: number,
  track: PlayTrack | null,
): number | null => {
  let own: { index: number; start: number } | null = null;
  let inside: { index: number; start: number } | null = null;
  let latest: { index: number; start: number } | null = null;
  for (const s of segments) {
    if (s.start_ms > ms) continue;
    const hit = { index: s.segment_index, start: s.start_ms };
    if (!latest || s.start_ms >= latest.start) latest = hit;
    if (ms >= s.end_ms) continue;
    if (!inside || s.start_ms >= inside.start) inside = hit;
    if (onTrack(s.channel, track) && (!own || s.start_ms >= own.start)) {
      own = hit;
    }
  }
  return (own ?? inside ?? latest)?.index ?? null;
};
