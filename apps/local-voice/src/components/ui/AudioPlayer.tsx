import React, {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useImperativeHandle,
  useMemo,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";
/**
 * Transport glyphs, straight from the design system
 * (references/components.md → Media-Controls). Filled shapes are the stated
 * exception to the line-icon set, and Unicode play/pause characters are ruled
 * out because Windows renders them as emoji, uncolourable via `color`.
 */
const GLYPHS = {
  play: <path d="M8.5 5.2 19 12 8.5 18.8Z" />,
  pause: (
    <>
      <rect x="7.4" y="5.2" width="3.6" height="13.6" rx="1.1" />
      <rect x="13" y="5.2" width="3.6" height="13.6" rx="1.1" />
    </>
  ),
  stop: <rect x="6.2" y="6.2" width="11.6" height="11.6" rx="1.6" />,
  prev: (
    <>
      <rect x="5.4" y="5.4" width="2.6" height="13.2" rx="1.1" />
      <path d="M19 5.4 19 18.6 9.2 12Z" />
    </>
  ),
  next: (
    <>
      <path d="M5 5.4 5 18.6 14.8 12Z" />
      <rect x="16" y="5.4" width="2.6" height="13.2" rx="1.1" />
    </>
  ),
  /* Satz zurück/vor (lva#781, wie am iPhone): zwei Dreiecke. */
  rewind: (
    <>
      <path d="M11.4 6 11.4 18 2.6 12Z" />
      <path d="M21.4 6 21.4 18 12.6 12Z" />
    </>
  ),
  forward: (
    <>
      <path d="M2.6 6 2.6 18 11.4 12Z" />
      <path d="M12.6 6 12.6 18 21.4 12Z" />
    </>
  ),
  /* Ring stays hollow so the number inside it keeps its contrast. */
  back: (
    <>
      <path
        d="M8 6.1A8 8 0 1 0 16 6.1"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinecap="round"
      />
      <path d="M8.6 2.4 8.6 9.8 3.9 6.1Z" />
    </>
  ),
  volume: (
    <>
      <path d="M4.5 9.3h3.2L12 5.6v12.8L7.7 14.7H4.5Z" />
      <path
        d="M15.2 9.1a4 4 0 0 1 0 5.8M17.6 6.9a7.2 7.2 0 0 1 0 10.2"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.7"
        strokeLinecap="round"
      />
    </>
  ),
  mute: (
    <>
      <path d="M4.5 9.3h3.2L12 5.6v12.8L7.7 14.7H4.5Z" />
      <path
        d="M15.4 9.8 20 14.4M20 9.8 15.4 14.4"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.7"
        strokeLinecap="round"
      />
    </>
  ),
} as const;

export const Glyph: React.FC<{
  name: keyof typeof GLYPHS;
  mirrored?: boolean;
}> = ({ name, mirrored = false }) => (
  <svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
    {mirrored ? (
      <g transform="translate(24,0) scale(-1,1)">{GLYPHS[name]}</g>
    ) : (
      GLYPHS[name]
    )}
  </svg>
);

/** Circular skip arrow with the number of seconds inside (back, or mirrored: forward). */
export const SkipGlyph: React.FC<{ seconds: number; forward?: boolean }> = ({
  seconds,
  forward = false,
}) => (
  <svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
    {forward ? (
      <g transform="translate(24,0) scale(-1,1)">{GLYPHS.back}</g>
    ) : (
      GLYPHS.back
    )}
    <text
      x="12"
      y="15.6"
      textAnchor="middle"
      fontSize="8.4"
      fontWeight="700"
      fontFamily="inherit"
    >
      {seconds}
    </text>
  </svg>
);

/** How far the skip buttons jump (seconds), as on streaming players: a short step back, a long one forward. */
export const SKIP_BACK_SECONDS = 10;
export const SKIP_FORWARD_SECONDS = 30;

/** Selectable playback speeds; 1 is the default. */
export const PLAYBACK_RATES = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 2] as const;

/** Laufzeit als `m:ss` (Minuten ohne Stundenumbruch, wie die Zeitmarken im Transkript). */
export const formatPlayTime = (time: number): string => {
  if (!isFinite(time)) return "0:00";
  const minutes = Math.floor(time / 60);
  const seconds = Math.floor(time % 60);
  return `${minutes}:${seconds.toString().padStart(2, "0")}`;
};

/**
 * Tastatur am Zeitstrahl (lva#293): Pfeiltasten 5 s, Bild-Tasten 30 s, Pos1/Ende an
 * Anfang und Ende. Liefert das Sprungziel in Sekunden oder `null` (Taste gehört nicht
 * dem Zeitstrahl, z. B. Alt+Pfeil oder Strg+Pos1, die dem System gehören).
 */
export const seekKeyTarget = (
  event: Pick<React.KeyboardEvent, "key" | "altKey" | "ctrlKey" | "metaKey">,
  current: number,
  duration: number,
): number | null => {
  const steps: Record<string, number> = {
    ArrowLeft: -5,
    ArrowDown: -5,
    ArrowRight: 5,
    ArrowUp: 5,
    PageDown: -30,
    PageUp: 30,
  };
  if (event.altKey || event.ctrlKey || event.metaKey) return null;
  if (!isFinite(duration)) return null;
  if (event.key in steps) {
    return Math.min(Math.max(0, current + steps[event.key]), duration);
  }
  if (event.key === "Home") return 0;
  if (event.key === "End") return duration;
  return null;
};

/** Last speed the user picked, shared across players within a session. */
let lastPlaybackRate = 1;
/** Same for volume — set it once, every player in the session follows. */
let lastVolume = 1;

/** Rough height of the full speed list; decides above or below the button. */
const RATE_MENU_HEIGHT = 190;

const formatRate = (rate: number): string => `${rate}×`;

/** Steuerung von aussen — z. B. ein Zeitstempel im Transkript, der an die
 * Stelle springen und dort abspielen soll. Als Prop statt forwardRef, damit
 * die Komponente nicht umgehuellt (und komplett neu eingerueckt) wird. */
export interface AudioPlayerHandle {
  /** Springt zu `seconds` und spielt ab; laedt die Quelle vorher, falls noetig. */
  playAt: (seconds: number) => void;
  /**
   * Spielt `startSeconds` bis `endSeconds` (eine Hoerprobe) und haelt dann an.
   * `onEnd` kommt genau einmal: am Ende der Probe, bei jeder Pause (auch von
   * aussen, auch wenn ein anderer Player der Gruppe startet), bei `stop()`,
   * wenn eine neue Probe oder ein Sprung die Probe abloest oder das Abspielen
   * scheitert. `completed` ist nur wahr, wenn die Probe bis zu ihrem Ende
   * (oder dem Ende der Datei) gelaufen ist.
   */
  playRange: (
    startSeconds: number,
    endSeconds: number,
    onEnd: (completed: boolean) => void,
  ) => void;
  /** Haelt an (ohne zurueckzuspulen); beendet eine laufende Probe. */
  stop: () => void;
  /**
   * lva#1026: das `<audio>` dieses Players, damit eine zweite Anzeige (die schwebende
   * Wiedergabe-Leiste) denselben Zustand zeigt und bedient, statt eine eigene Quelle
   * zu oeffnen. Spielen, Pause und Springen am Element sieht der Player selbst.
   */
  audio: () => HTMLAudioElement | null;
  /** Tempo setzen wie ueber das eigene Tempo-Menue (merkt es fuer die Sitzung). */
  setRate: (rate: number) => void;
}

interface AudioPlayerProps {
  /** Audio source URL. If not provided, onLoadRequest must be provided. */
  src?: string;
  /** Griff fuer Sprungmarken (siehe `AudioPlayerHandle`). */
  controlRef?: React.Ref<AudioPlayerHandle>;
  /** Called when play is clicked and no src is loaded yet. Should return the audio URL. */
  onLoadRequest?: () => Promise<string | null>;
  className?: string;
  autoPlay?: boolean;
  /** Schmale Spalte: Transport, Lautstärke und Tempo oben, der Zeitstrahl
   *  darunter über die volle Breite (statt alles in einer Zeile). */
  compact?: boolean;
  /** Eine Zeile: Beschriftung, Play, Zeitstrahl, Zeit, Tempo (Bedienfeld der
   *  Aufnahmen; Springen per Zeitstrahl und ±10/30 s, Stopp und Lautstärke). */
  dense?: boolean;
  /** Beschriftung vor dem Player (nur mit `dense`), z. B. „Ich“. */
  label?: string;
  /** Meldet die Abspielposition (Sekunden) bei jeder Aenderung: Wiedergabe, Sprung, Ziehen. */
  onTimeChange?: (seconds: number) => void;
}

interface AudioPlayerGroupContextValue {
  requestPlayback: (audio: HTMLAudioElement) => void;
  releasePlayback: (audio: HTMLAudioElement) => void;
}

const AudioPlayerGroupContext =
  createContext<AudioPlayerGroupContextValue | null>(null);

export const AudioPlayerGroup: React.FC<React.PropsWithChildren> = ({
  children,
}) => {
  const activeAudioRef = useRef<HTMLAudioElement | null>(null);
  const value = useMemo<AudioPlayerGroupContextValue>(
    () => ({
      requestPlayback: (audio) => {
        if (activeAudioRef.current !== audio) activeAudioRef.current?.pause();
        activeAudioRef.current = audio;
      },
      releasePlayback: (audio) => {
        if (activeAudioRef.current === audio) activeAudioRef.current = null;
      },
    }),
    [],
  );

  return (
    <AudioPlayerGroupContext.Provider value={value}>
      {children}
    </AudioPlayerGroupContext.Provider>
  );
};

export const AudioPlayer: React.FC<AudioPlayerProps> = ({
  src: initialSrc,
  controlRef,
  onLoadRequest,
  className = "",
  autoPlay = false,
  compact = false,
  dense = false,
  label,
  onTimeChange,
}) => {
  const group = useContext(AudioPlayerGroupContext);
  const [isPlaying, setIsPlaying] = useState(false);
  const [duration, setDuration] = useState(0);
  const [currentTime, setCurrentTime] = useState(0);
  const onTimeChangeRef = useRef(onTimeChange);
  onTimeChangeRef.current = onTimeChange;
  useEffect(() => {
    onTimeChangeRef.current?.(currentTime);
  }, [currentTime]);
  const [isDragging, setIsDragging] = useState(false);
  const [loadedSrc, setLoadedSrc] = useState<string | null>(initialSrc ?? null);
  const [isLoading, setIsLoading] = useState(false);
  const [playbackRate, setPlaybackRate] = useState(lastPlaybackRate);
  const [isRateMenuOpen, setIsRateMenuOpen] = useState(false);
  const rateMenuRef = useRef<HTMLDivElement>(null);
  const rateListRef = useRef<HTMLDivElement>(null);
  const [rateMenuStyle, setRateMenuStyle] =
    useState<React.CSSProperties | null>(null);
  const [volume, setVolume] = useState(lastVolume);
  const [isVolumeOpen, setIsVolumeOpen] = useState(false);
  const volumeRef = useRef<HTMLDivElement>(null);

  const audioRef = useRef<HTMLAudioElement>(null);
  const src = loadedSrc;
  const animationRef = useRef<number>();
  const dragTimeRef = useRef<number>(0);
  // Eine laufende Hoerprobe: Ende in Sekunden und der Rueckruf. Jede Pause,
  // das Ende der Datei und das Ende der Probe loesen ihn genau einmal aus.
  const rangeRef = useRef<{
    end: number;
    reached: boolean;
    onEnd: (completed: boolean) => void;
  } | null>(null);
  const finishRange = useCallback((completed = false) => {
    const range = rangeRef.current;
    rangeRef.current = null;
    range?.onEnd(completed || (range?.reached ?? false));
  }, []);
  const checkRange = useCallback(() => {
    const audio = audioRef.current;
    const range = rangeRef.current;
    if (audio && range && audio.currentTime >= range.end) {
      range.reached = true;
      audio.pause();
    }
  }, []);

  // Use refs to avoid stale closures in animation loop
  const isPlayingRef = useRef(false);
  const isDraggingRef = useRef(false);

  // Keep refs in sync with state
  useEffect(() => {
    isPlayingRef.current = isPlaying;
  }, [isPlaying]);

  useEffect(() => {
    isDraggingRef.current = isDragging;
  }, [isDragging]);

  // Stable animation loop with no dependencies
  const tick = useCallback(() => {
    if (audioRef.current && !isDraggingRef.current) {
      const time = audioRef.current.currentTime;
      setCurrentTime(time);
    }
    checkRange();

    if (isPlayingRef.current) {
      animationRef.current = requestAnimationFrame(tick);
    }
  }, [checkRange]);

  // Manage animation loop lifecycle
  useEffect(() => {
    if (isPlaying && !isDragging) {
      // Only start if not already running
      if (!animationRef.current) {
        animationRef.current = requestAnimationFrame(tick);
      }
    } else {
      // Stop animation loop
      if (animationRef.current) {
        cancelAnimationFrame(animationRef.current);
        animationRef.current = undefined;
      }
    }

    return () => {
      if (animationRef.current) {
        cancelAnimationFrame(animationRef.current);
        animationRef.current = undefined;
      }
    };
  }, [isPlaying, isDragging, tick]);

  // Keep the audio element in sync with the selected speed and volume
  useEffect(() => {
    if (audioRef.current) audioRef.current.playbackRate = playbackRate;
  }, [playbackRate, loadedSrc]);

  useEffect(() => {
    if (audioRef.current) audioRef.current.volume = volume;
  }, [volume, loadedSrc]);

  // Close the speed menu when clicking outside of it. The list is portalled to
  // the body (an overflow container around the player would clip it), so a
  // click inside either the button wrapper or the list counts as inside.
  useEffect(() => {
    if (!isRateMenuOpen) return;

    const handleClickOutside = (event: MouseEvent) => {
      const target = event.target as Node;
      if (
        rateMenuRef.current?.contains(target) ||
        rateListRef.current?.contains(target)
      ) {
        return;
      }
      setIsRateMenuOpen(false);
    };
    const close = () => setIsRateMenuOpen(false);
    document.addEventListener("mousedown", handleClickOutside);
    window.addEventListener("resize", close);
    window.addEventListener("scroll", close, true);
    return () => {
      document.removeEventListener("mousedown", handleClickOutside);
      window.removeEventListener("resize", close);
      window.removeEventListener("scroll", close, true);
    };
  }, [isRateMenuOpen]);

  useEffect(() => {
    if (!isVolumeOpen) return;
    const handleClickOutside = (event: MouseEvent) => {
      if (
        volumeRef.current &&
        !volumeRef.current.contains(event.target as Node)
      ) {
        setIsVolumeOpen(false);
      }
    };
    document.addEventListener("mousedown", handleClickOutside);
    return () => document.removeEventListener("mousedown", handleClickOutside);
  }, [isVolumeOpen]);

  // Audio event handlers
  useEffect(() => {
    const audio = audioRef.current;
    if (!audio) return;

    const handleLoadedMetadata = () => {
      setDuration(audio.duration || 0);
      setCurrentTime(0);
    };

    const handleEnded = () => {
      group?.releasePlayback(audio);
      setIsPlaying(false);
      setCurrentTime(audio.duration || 0);
      finishRange(true);
    };

    const handlePlay = () => {
      group?.requestPlayback(audio);
      setIsPlaying(true);
    };
    const handlePause = () => {
      group?.releasePlayback(audio);
      setIsPlaying(false);
      finishRange();
    };
    // lva#1026: springt jemand anderes (die Wiedergabe-Leiste) im angehaltenen
    // Zustand, laeuft keine Schleife: die Anzeige folgt dem Element.
    const handleSeeked = () => {
      if (!isDraggingRef.current) setCurrentTime(audio.currentTime);
    };

    audio.addEventListener("loadedmetadata", handleLoadedMetadata);
    audio.addEventListener("timeupdate", checkRange);
    audio.addEventListener("ended", handleEnded);
    audio.addEventListener("play", handlePlay);
    audio.addEventListener("pause", handlePause);
    audio.addEventListener("seeked", handleSeeked);

    return () => {
      group?.releasePlayback(audio);
      audio.removeEventListener("loadedmetadata", handleLoadedMetadata);
      audio.removeEventListener("timeupdate", checkRange);
      audio.removeEventListener("ended", handleEnded);
      audio.removeEventListener("play", handlePlay);
      audio.removeEventListener("pause", handlePause);
      audio.removeEventListener("seeked", handleSeeked);
    };
  }, [group, checkRange, finishRange]);

  // Auto-play when src becomes available (via onLoadRequest or autoPlay prop)
  const prevLoadedSrc = useRef<string | null>(null);
  useEffect(() => {
    const audio = audioRef.current;
    if (!audio) return;

    // Play when loadedSrc changes from null to a value (lazy load case)
    if (loadedSrc && !prevLoadedSrc.current && onLoadRequest) {
      audio.play().catch((error) => {
        console.error("Auto-play failed:", error);
      });
    }
    // Or when autoPlay is set with initial src
    else if (autoPlay && initialSrc && !prevLoadedSrc.current) {
      audio.play().catch((error) => {
        console.error("Auto-play failed:", error);
      });
    }

    prevLoadedSrc.current = loadedSrc;
  }, [loadedSrc, autoPlay, initialSrc, onLoadRequest]);

  // Global drag handlers
  const handleMouseUp = useCallback(() => {
    if (isDragging) {
      setIsDragging(false);
      if (audioRef.current) {
        audioRef.current.currentTime = dragTimeRef.current;
        setCurrentTime(dragTimeRef.current);
      }
    }
  }, [isDragging]);

  useEffect(() => {
    if (isDragging) {
      document.addEventListener("mouseup", handleMouseUp);
      document.addEventListener("touchend", handleMouseUp);

      return () => {
        document.removeEventListener("mouseup", handleMouseUp);
        document.removeEventListener("touchend", handleMouseUp);
      };
    }
  }, [isDragging, handleMouseUp]);

  // Beim Abbau die Datei loslassen: ein ausgehaengtes <audio> haelt sie sonst bis zur
  // Muellsammlung offen, und unter Windows laesst sich eine gesperrte WAV nicht
  // loeschen (lva#522: Zuschneiden ersetzt die Dateien).
  const srcRef = useRef(src);
  srcRef.current = src;
  useEffect(() => {
    const audio = audioRef.current;
    // Der Strict-Mode-Probelauf baut den Effekt ab und wieder auf: die Quelle zurueckgeben.
    if (audio && srcRef.current && !audio.getAttribute("src")) {
      audio.setAttribute("src", srcRef.current);
    }
    return () => {
      if (!audio) return;
      audio.pause();
      audio.removeAttribute("src");
      audio.load();
    };
  }, []);

  // Cleanup blob URLs on unmount
  useEffect(() => {
    return () => {
      if (loadedSrc?.startsWith("blob:")) {
        URL.revokeObjectURL(loadedSrc);
      }
    };
  }, [loadedSrc]);

  /** Springt zu `seconds` und spielt ab (laedt die Quelle vorher, falls noetig). */
  const playFrom = useCallback(
    async (seconds: number) => {
      const audio = audioRef.current;
      if (!audio) {
        finishRange();
        return;
      }
      try {
        if (!src && onLoadRequest) {
          setIsLoading(true);
          const newSrc = await onLoadRequest();
          setIsLoading(false);
          if (!newSrc) {
            finishRange();
            return;
          }
          setLoadedSrc(newSrc);
          // Erst nach dem Laden der Metadaten laesst sich sicher springen.
          audio.addEventListener(
            "loadedmetadata",
            () => {
              audio.currentTime = Math.max(0, seconds);
              void audio.play();
            },
            { once: true },
          );
          return;
        }
        audio.currentTime = Math.max(0, seconds);
        setCurrentTime(audio.currentTime);
        // Auch ein Sprung auf dieselbe Zeit (etwa 0:00) ist eine Meldung wert.
        onTimeChangeRef.current?.(audio.currentTime);
        await audio.play();
      } catch (error) {
        console.error("Playback failed:", error);
        finishRange();
      }
    },
    [src, onLoadRequest, finishRange],
  );

  useImperativeHandle(
    controlRef,
    () => ({
      playAt: (seconds) => {
        // Ein Sprung loest eine laufende Hoerprobe ab.
        finishRange();
        void playFrom(seconds);
      },
      playRange: (startSeconds, endSeconds, onEnd) => {
        finishRange();
        rangeRef.current = {
          end: Math.max(startSeconds, endSeconds),
          reached: false,
          onEnd,
        };
        void playFrom(startSeconds);
      },
      stop: () => {
        audioRef.current?.pause();
        finishRange();
      },
      audio: () => audioRef.current,
      setRate: (rate) => {
        lastPlaybackRate = rate;
        setPlaybackRate(rate);
      },
    }),
    [playFrom, finishRange],
  );

  const togglePlay = async () => {
    const audio = audioRef.current;
    if (!audio) return;
    if (isLoading) return;

    try {
      if (isPlaying) {
        audio.pause();
      } else {
        // If no src loaded yet, request it
        if (!src && onLoadRequest) {
          setIsLoading(true);
          const newSrc = await onLoadRequest();
          setIsLoading(false);
          if (newSrc) {
            setLoadedSrc(newSrc);
            // Playback will be triggered by the useEffect watching loadedSrc
          }
        } else if (src) {
          await audio.play();
        }
      }
    } catch (error) {
      console.error("Playback failed:", error);
    }
  };

  const handleSeek = (e: React.ChangeEvent<HTMLInputElement>) => {
    const newTime = parseFloat(e.target.value);
    dragTimeRef.current = newTime;
    setCurrentTime(newTime);

    if (!isDragging && audioRef.current) {
      audioRef.current.currentTime = newTime;
    }
  };

  const handleSliderMouseDown = () => {
    setIsDragging(true);
  };

  const handleSliderTouchStart = () => {
    setIsDragging(true);
  };

  const skip = (seconds: number) => {
    const audio = audioRef.current;
    if (!audio || !isFinite(audio.duration)) return;
    const target = Math.min(
      Math.max(0, audio.currentTime + seconds),
      audio.duration,
    );
    audio.currentTime = target;
    setCurrentTime(target);
  };

  /** Stop is "halt and rewind", which is what makes it distinct from pause. */
  const stop = () => {
    const audio = audioRef.current;
    if (!audio) return;
    audio.pause();
    audio.currentTime = 0;
    setCurrentTime(0);
  };

  const handleSelectVolume = (value: number) => {
    lastVolume = value;
    setVolume(value);
  };

  /** Open above the button when there is room, else below; never taller than the space. */
  const toggleRateMenu = () => {
    if (isRateMenuOpen) {
      setIsRateMenuOpen(false);
      return;
    }
    const rect = rateMenuRef.current?.getBoundingClientRect();
    if (rect) {
      const margin = 8;
      const above = rect.top - margin;
      const below = window.innerHeight - rect.bottom - margin;
      const openAbove = above >= RATE_MENU_HEIGHT || above > below;
      setRateMenuStyle({
        right: Math.max(margin, window.innerWidth - rect.right),
        maxHeight: Math.max(96, openAbove ? above : below),
        ...(openAbove
          ? { bottom: window.innerHeight - rect.top + 4 }
          : { top: rect.bottom + 4 }),
      });
    }
    setIsRateMenuOpen(true);
  };

  const handleSelectRate = (rate: number) => {
    lastPlaybackRate = rate;
    setPlaybackRate(rate);
    setIsRateMenuOpen(false);
  };

  const formatTime = formatPlayTime;

  // Fix playhead positioning with better edge case handling
  const getProgressPercent = (): number => {
    if (duration <= 0) return 0;

    // Handle the end case - if we're within 0.1 seconds of the end, show 100%
    if (duration - currentTime < 0.1) return 100;

    const percent = (currentTime / duration) * 100;
    return Math.min(100, Math.max(0, percent));
  };

  const progressPercent = getProgressPercent();

  const rateMenu = (
    <div className="relative" ref={rateMenuRef}>
      <button
        type="button"
        onClick={toggleRateMenu}
        data-changed={dense && playbackRate !== 1 ? "" : undefined}
        className={
          dense
            ? "mplayer__rate"
            : `px-1.5 py-0.5 text-xs font-semibold tabular-nums rounded-md border transition-colors cursor-pointer ${
                playbackRate === 1
                  ? "border-mid-gray/80 bg-mid-gray/10 text-text/70 hover:border-logo-primary hover:bg-logo-primary/10"
                  : "border-logo-primary bg-logo-primary/10 text-text"
              }`
        }
        title={dense ? "Wiedergabetempo" : undefined}
        aria-label="Playback speed"
        aria-haspopup="listbox"
        aria-expanded={isRateMenuOpen}
      >
        {formatRate(playbackRate)}
      </button>

      {isRateMenuOpen &&
        rateMenuStyle &&
        createPortal(
          <div
            ref={rateListRef}
            role="listbox"
            style={rateMenuStyle}
            className="fixed z-[100] overflow-y-auto rounded-md border border-mid-gray/80 bg-background shadow-lg py-1"
          >
            {PLAYBACK_RATES.map((rate) => (
              <button
                key={rate}
                type="button"
                role="option"
                aria-selected={rate === playbackRate}
                onClick={() => handleSelectRate(rate)}
                className={`block w-full px-3 py-1 text-xs text-start tabular-nums whitespace-nowrap transition-colors cursor-pointer hover:bg-logo-primary/10 ${
                  rate === playbackRate
                    ? "text-logo-primary font-semibold"
                    : "text-text"
                }`}
              >
                {formatRate(rate)}
              </button>
            ))}
          </div>,
          document.body,
        )}
    </div>
  );

  const skipButton = (seconds: number, forward: boolean) => (
    <button
      type="button"
      className="mbtn mbtn--sm"
      onClick={() => skip(forward ? seconds : -seconds)}
      aria-label={`${seconds} Sekunden ${forward ? "vor" : "zurück"}`}
      title={`${seconds} s ${forward ? "vor" : "zurück"}`}
    >
      <SkipGlyph seconds={seconds} forward={forward} />
    </button>
  );

  /** Pfeiltasten springen 5 s, Bild-Tasten 30 s, Pos1/Ende an Anfang und Ende
   *  (der native Schritt von 0,01 s waere per Tastatur unbrauchbar). */
  const handleSeekKey = (e: React.KeyboardEvent<HTMLInputElement>) => {
    // Alt+Pfeil, Strg+Pos1 usw. gehoeren dem System, nicht dem Zeitstrahl.
    const audio = audioRef.current;
    if (!audio) return;
    const target = seekKeyTarget(e, audio.currentTime, audio.duration);
    if (target === null) return;
    e.preventDefault();
    audio.currentTime = target;
    setCurrentTime(target);
  };

  const seekBar = (extraClass: string) => (
    <input
      type="range"
      min="0"
      max={duration || 0}
      step="0.01"
      value={currentTime}
      aria-label="Wiedergabeposition"
      aria-valuetext={`${formatTime(currentTime)} von ${formatTime(duration)}`}
      onChange={handleSeek}
      onKeyDown={handleSeekKey}
      onMouseDown={handleSliderMouseDown}
      onTouchStart={handleSliderTouchStart}
      className={extraClass}
      style={{ "--_seek": progressPercent / 100 } as React.CSSProperties}
    />
  );

  if (dense) {
    // Ein Einzeiler je Spur nach dem Fluent-2-Medienmuster: Beschriftung,
    // Transportgruppe (±10/30 s um Play), Zeitstrahl, Zeit, Tempo. Ist die
    // Spalte schmal, entfallen die Sprungknoepfe (Container-Abfrage in
    // App.css); springen geht dann per Pfeil-/Bildtasten auf dem Zeitstrahl.
    return (
      <div className={`mplayer ${className}`} data-player-dense>
        <div
          className="mplayer__row"
          role="group"
          aria-label={label ? `Wiedergabe ${label}` : "Wiedergabe"}
        >
          <audio ref={audioRef} src={src ?? undefined} preload="metadata" />
          {label && (
            <span className="mplayer__label" title={label}>
              {label}
            </span>
          )}
          <div className="mplayer__transport">
            <span className="mplayer__skip">
              {skipButton(SKIP_BACK_SECONDS, false)}
            </span>
            <button
              type="button"
              className="mbtn mbtn--primary mplayer__play"
              onClick={togglePlay}
              disabled={isLoading}
              aria-label={isPlaying ? "Pause" : "Wiedergabe"}
            >
              <Glyph name={isPlaying ? "pause" : "play"} />
            </button>
            <span className="mplayer__skip">
              {skipButton(SKIP_FORWARD_SECONDS, true)}
            </span>
          </div>
          {seekBar("mplayer__seek")}
          <span className="mplayer__time" aria-hidden="true">
            {/* Platz fuer die laengste Laufzeit reservieren, damit der
                Zeitstrahl beim Abspielen nicht springt und beide Spuren
                gleich lang sind. */}
            <span
              className="mplayer__elapsed"
              style={{ minWidth: `${formatTime(duration).length}ch` }}
            >
              {formatTime(currentTime)}
            </span>
            <span className="mplayer__total"> / {formatTime(duration)}</span>
          </span>
          {rateMenu}
        </div>
      </div>
    );
  }

  return (
    <div
      className={`flex items-center ${
        compact ? "flex-wrap gap-x-2 gap-y-1" : "gap-3"
      } ${className}`}
    >
      <audio ref={audioRef} src={src ?? undefined} preload="metadata" />

      {/* Transport per design system: round glyph buttons, exactly one
          primary (play/pause) per player, never text inside the button. */}
      <div className="mediabar mediabar--start">
        {skipButton(SKIP_BACK_SECONDS, false)}
        <button
          type="button"
          className="mbtn mbtn--primary"
          onClick={togglePlay}
          disabled={isLoading}
          aria-label={isPlaying ? "Pause" : "Wiedergabe"}
        >
          <Glyph name={isPlaying ? "pause" : "play"} />
        </button>
        {skipButton(SKIP_FORWARD_SECONDS, true)}
        <button
          type="button"
          className="mbtn mbtn--sm"
          onClick={stop}
          aria-label="Stopp"
        >
          <Glyph name="stop" />
        </button>
      </div>

      <div
        className={`flex items-center gap-2 ${
          compact ? "order-last basis-full" : "flex-1"
        }`}
      >
        <span className="text-xs text-text/60 min-w-[30px] tabular-nums">
          {formatTime(currentTime)}
        </span>

        <input
          type="range"
          min="0"
          max={duration || 0}
          step="0.01"
          value={currentTime}
          aria-label="Wiedergabeposition"
          onChange={handleSeek}
          onKeyDown={handleSeekKey}
          onMouseDown={handleSliderMouseDown}
          onTouchStart={handleSliderTouchStart}
          className={`flex-1 h-1 rounded-lg appearance-none cursor-pointer focus:outline-none focus:ring-1 focus:ring-logo-primary ${progressPercent >= 99.5 ? "[&::-webkit-slider-thumb]:translate-x-0.5 [&::-moz-range-thumb]:translate-x-0.5" : ""}`}
          style={{
            // Signalgelb aus dem Token-Satz statt Handys Rosa, das hier aus
            // dem Fork uebriggeblieben war.
            background: `linear-gradient(to right, var(--color-logo-primary) 0%, var(--color-logo-primary) ${progressPercent}%, rgba(128, 128, 128, 0.2) ${progressPercent}%, rgba(128, 128, 128, 0.2) 100%)`,
          }}
        />

        <span className="text-xs text-text/60 min-w-[30px] tabular-nums">
          {formatTime(duration)}
        </span>
      </div>

      {compact && <span className="flex-1" aria-hidden="true" />}
      <div className="relative" ref={volumeRef}>
        <button
          type="button"
          className="mbtn mbtn--sm"
          onClick={() => setIsVolumeOpen((open) => !open)}
          aria-label="Lautstärke"
          aria-expanded={isVolumeOpen}
        >
          <Glyph name={volume === 0 ? "mute" : "volume"} />
        </button>
        {isVolumeOpen && (
          <div className="absolute end-0 bottom-full z-50 mb-1 w-40 rounded-md border border-mid-gray/80 bg-background shadow-lg px-3 py-2">
            <input
              type="range"
              min="0"
              max="1"
              step="0.05"
              value={volume}
              onChange={(e) => handleSelectVolume(parseFloat(e.target.value))}
              aria-label="Lautstärke"
              className="w-full h-1 rounded-lg appearance-none cursor-pointer focus:outline-none focus:ring-1 focus:ring-logo-primary"
              style={{
                background: `linear-gradient(to right, var(--color-logo-primary) 0%, var(--color-logo-primary) ${volume * 100}%, rgba(128, 128, 128, 0.2) ${volume * 100}%, rgba(128, 128, 128, 0.2) 100%)`,
              }}
            />
            <p className="mt-1 text-xs text-text/60 tabular-nums text-center">
              {Math.round(volume * 100)}%
            </p>
          </div>
        )}
      </div>

      {rateMenu}
    </div>
  );
};
