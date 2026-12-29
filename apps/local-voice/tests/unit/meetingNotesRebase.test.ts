// Läuft ohne Zusatzwerkzeuge: node --experimental-strip-types --test tests/unit/meetingNotesRebase.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import {
  rebaseNotes,
  withEntryText,
  withNewEntry,
} from "../../src/lib/meetingNotes.ts";
import type { EnhancedNotes } from "../../src/bindings.ts";

/** Notizen aus einem Abschnitt; `eintraege` als [ID, Text]. */
const notizen = (...eintraege: [string, string][]): EnhancedNotes =>
  eintraege.reduce((n, [id, text]) => withNewEntry(n, "s", id, text), {
    format: "enhanced@1",
    sections: [{ id: "s", title: "S", kind: "text", entries: [] }],
  } as unknown as EnhancedNotes);
const zeigen = (n: EnhancedNotes) =>
  n.sections[0].entries.map((e) => `${e.id}: ${e.text}`);
const zaehler = () => {
  let n = 90;
  return () => `new-${++n}`;
};

test("eigenes Speichern: neue IDs übernommen, seither Getipptes bleibt", () => {
  const base = notizen(["E1", "a"], ["new-1", "b"]);
  const local = withEntryText(base, "new-1", "b mehr");
  const remote = notizen(["E1", "a"], ["E2", "b"]);
  const r = rebaseNotes(base, local, remote, true, zaehler());
  assert.deepEqual(zeigen(r.notes), ["E1: a", "E2: b mehr"]);
  assert.equal(r.renamed.get("new-1"), "E2");
  assert.equal(r.dirty, true);
});

test("eigenes Speichern ohne weitere Eingabe: sauberer Stand", () => {
  const base = notizen(["E1", "a"], ["new-1", "b"]);
  const remote = notizen(["E1", "a"], ["E2", "b"]);
  const r = rebaseNotes(base, base, remote, true, zaehler());
  assert.deepEqual(r.notes, remote);
  assert.equal(r.dirty, false);
});

test("eigenes Speichern: weiterer neuer und gelöschter Eintrag seither", () => {
  const base = notizen(["E1", "a"], ["new-1", "b"]);
  const local = notizen(["new-1", "b"], ["new-2", "c"]);
  const remote = notizen(["E1", "a"], ["E2", "b"]);
  const r = rebaseNotes(base, local, remote, true, zaehler());
  assert.deepEqual(zeigen(r.notes), ["E2: b", "new-2: c"]);
  assert.equal(r.dirty, true);
});

test("Konflikt: derselbe Eintrag beidseitig geändert, beide Fassungen bleiben", () => {
  const base = notizen(["E1", "a"], ["E2", "b"]);
  const local = withEntryText(base, "E1", "meins");
  const remote = notizen(["E1", "fremd"], ["E2", "b fremd"], ["E3", "neu"]);
  const r = rebaseNotes(base, local, remote, false, zaehler());
  assert.deepEqual(zeigen(r.notes), [
    "E1: fremd",
    "new-91: meins",
    "E2: b fremd",
    "E3: neu",
  ]);
  assert.equal(r.renamed.get("E1"), "new-91");
});

test("Konflikt: verschiedene Einträge geändert, ohne Dublette", () => {
  const base = notizen(["E1", "a"], ["E2", "b"]);
  const local = withEntryText(base, "E1", "meins");
  const remote = notizen(["E1", "a"], ["E2", "fremd"]);
  const r = rebaseNotes(base, local, remote, false, zaehler());
  assert.deepEqual(zeigen(r.notes), ["E1: meins", "E2: fremd"]);
});

test("Konflikt: anderswo gelöscht, hier geändert, bleibt als eigener Eintrag", () => {
  const base = notizen(["E1", "a"], ["E2", "b"]);
  const local = withEntryText(base, "E2", "meins");
  const r = rebaseNotes(base, local, notizen(["E1", "a"]), false, zaehler());
  assert.deepEqual(zeigen(r.notes), ["E1: a", "new-91: meins"]);
});

test("Konflikt: hier gelöscht, dort geändert, bleibt die fremde Fassung", () => {
  const base = notizen(["E1", "a"], ["E2", "b"]);
  const local = notizen(["E1", "a"]);
  const geaendert = notizen(["E1", "a"], ["E2", "fremd"]);
  const r = rebaseNotes(base, local, geaendert, false, zaehler());
  assert.deepEqual(zeigen(r.notes), ["E1: a", "E2: fremd"]);
  assert.equal(r.dirty, false);
});
