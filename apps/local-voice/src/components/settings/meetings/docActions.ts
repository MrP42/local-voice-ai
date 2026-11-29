/**
 * lva#1023: Handlungen des gerade angezeigten Dokuments (Protokoll oder ein Dokumenttyp wie
 * die Kurzfassung). `MinutesView` meldet sie, der Kopf der Besprechung bietet sie in den
 * Menüs „Kopieren“ und „Mehr“ an. Die Funktionen sind die der Ansicht selbst, keine Kopien.
 */
export interface DocActions {
  /** Titel des Dokumenttyps; `null` = das Protokoll. */
  docTitle: string | null;
  /** Gibt es schon eine Fassung? */
  hasDoc: boolean;
  /** Läuft eine Erzeugung? */
  running: boolean;
  /** Ist der Editor offen? */
  editing: boolean;
  /** Läuft ein Audio-Export (dann bricht `saveAudio` ihn ab)? */
  savingAudio: boolean;
  copy: () => void;
  save: () => void;
  generate: () => void;
  edit: () => void;
  readAloud: () => void;
  saveAudio: () => void;
}

/** Was ein Eintrag auslöst, wenn der Reiter mit dem Dokument erst geöffnet werden muss. */
export type PendingDocAction = "copy" | "save";
