// lva#1256: Laufende Mutationen. Was ein Ergebnis erst später in einen Text
// einsetzt (Diktat, Einfügen aus dem Menü, KI-Ersatz), meldet sich hier an, vom
// Start bis das Ergebnis angewandt ist. Das Sichern vor dem Beenden oder dem
// Neustart wartet darauf und sichert danach noch einmal.

type Mutation = {
  /** Zum Ende bringen, was sonst nie fertig würde (laufendes Diktat). */
  abschliessen?: () => void;
  gerufen: boolean;
  /** Hat noch keinen Text und darf beim Sichern fallen gelassen werden
   *  (Einfügen aus dem Menü): danach wird ein spätes Ergebnis nicht mehr
   *  angewandt. */
  verwerfen?: () => void;
  ende: () => void;
};

const laufend = new Set<Mutation>();
const warter = new Set<() => void>();
let beendet = 0;

/** Eine Mutation beginnt; die Rückgabe meldet ihr Ende (nur das eigene). */
export function beginneMutation(
  abschliessen?: () => void,
  verwerfen?: () => void,
): () => void {
  const m: Mutation = {
    abschliessen,
    gerufen: false,
    verwerfen,
    ende: () => {
      if (!laufend.delete(m)) return;
      beendet += 1;
      if (laufend.size === 0) for (const w of [...warter]) w();
    },
  };
  laufend.add(m);
  return m.ende;
}

/** Beim Sichern: was verwerfbar ist und noch immer nichts geliefert hat,
 *  beenden. Ohne das blockierte eine Quelle, die nie antwortet, jedes Sichern. */
export function verwirfMutationen(): void {
  for (const m of [...laufend]) {
    if (!m.verwerfen) continue;
    m.verwerfen();
    m.ende();
  }
}

export const mutationenOffen = () => laufend.size > 0;

/** Wie viele schon geendet haben: ändert sich der Stand während eines
 *  Sicherungsdurchgangs, kam ein Ergebnis dazu. */
export const mutationenStand = () => beendet;

/** Beim Sichern: was von sich aus nicht endet, jetzt abschließen (einmal). */
export function schliesseMutationenAb(): void {
  for (const m of [...laufend]) {
    if (!m.abschliessen || m.gerufen) continue;
    m.gerufen = true;
    m.abschliessen();
  }
}

/** Erfüllt, sobald keine Mutation mehr läuft. */
export function warteAufMutationen(): Promise<void> {
  if (laufend.size === 0) return Promise.resolve();
  return new Promise((resolve) => {
    const fertig = () => {
      warter.delete(fertig);
      resolve();
    };
    warter.add(fertig);
  });
}

/** Einen asynchronen Ablauf als Mutation führen; die Marke endet auch bei Fehlern. */
export async function alsMutation<T>(ablauf: () => Promise<T>): Promise<T> {
  const ende = beginneMutation();
  try {
    return await ablauf();
  } finally {
    ende();
  }
}
