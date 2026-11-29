import React, { useSyncExternalStore } from "react";
import type { FindStore } from "./transcriptFind";

/** Treffer: getönt und fein gerahmt, damit er auch auf der laufenden Zeile erkennbar bleibt. */
const HIT =
  "rounded-[3px] bg-logo-primary/30 text-text ring-1 ring-text/30 [box-decoration-break:clone]";
/** Aktueller Treffer: volle Akzentfläche, dunkle Schrift, Umriss in Textfarbe. */
const CURRENT =
  "rounded-[3px] bg-logo-primary text-on-accent outline-2 outline-offset-1 outline-solid outline-text [box-decoration-break:clone] scroll-my-16";

interface FindMarksProps {
  store: FindStore;
  /** `segment_index` der Zeile. */
  segment: number;
  text: string;
}

/**
 * lva#1030 (Y8): Text einer Transkriptzeile mit markierten Treffern. Liest nur die eigenen
 * Treffer aus dem Store und zeichnet nur neu, wenn sich die Treffer der Zeile oder der
 * aktuelle Treffer in ihr ändern.
 */
export const FindMarks = React.memo(function FindMarks({
  store,
  segment,
  text,
}: FindMarksProps) {
  const hits = useSyncExternalStore(store.subscribe, () =>
    store.hitsOf(segment),
  );
  const current = useSyncExternalStore(store.subscribe, () =>
    store.currentIn(segment),
  );
  if (!hits || hits.length === 0) return <>{text}</>;
  const parts: React.ReactNode[] = [];
  let pos = 0;
  for (const hit of hits) {
    if (hit.start > pos) parts.push(text.slice(pos, hit.start));
    const isCurrent = hit.ordinal === current;
    parts.push(
      <mark
        key={hit.ordinal}
        data-find-hit=""
        data-find-current={isCurrent ? "true" : undefined}
        className={isCurrent ? CURRENT : HIT}
      >
        {text.slice(hit.start, hit.end)}
      </mark>,
    );
    pos = hit.end;
  }
  if (pos < text.length) parts.push(text.slice(pos));
  return <>{parts}</>;
});
