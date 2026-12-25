import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type PageInfo } from "@/bindings";
import { Button } from "@/components/ui/Button";
import { Dialog } from "@/components/ui/Dialog";

/**
 * Schutzklasse einer Vorlesen-Seite (lva#1242 „Klasse an der Seite“).
 *
 * Regeln (Codex-Urteil an #1242): keine Vorauswahl, weil schon „intern“
 * Cloud-Modelle erlaubt; ein Dialog je ungeklärter Aktion, die Entscheidung
 * gilt danach für die Seite weiter; mehrere Seiten nur als selbst geprüfte
 * Auswahl, nie „alle auf einmal“.
 */
export const SEITEN_KLASSEN = [
  "PUBLIC",
  "INTERNAL",
  "PERSONAL",
  "SPECIAL",
  "RESTRICTED",
] as const;

/** Fehlercode des Kerns, wenn eine Seite vor der Weitergabe eingestuft werden muss. */
export const NICHT_EINGESTUFT = "seite.nicht_eingestuft";

/** Auswahl der Klasse als Optionsgruppe, ohne Vorauswahl. */
export const KlasseWahl: React.FC<{
  value: string | null;
  onChange: (klasse: string) => void;
  name: string;
}> = ({ value, onChange, name }) => {
  const { t } = useTranslation();
  return (
    <fieldset className="space-y-1" data-testid="seiten-klasse-wahl">
      <legend className="sr-only">{t("tts.pages.klasse.titel")}</legend>
      <p className="pb-1 text-xs text-text/70">
        {t("tts.pages.klasse.hinweis")}
      </p>
      {SEITEN_KLASSEN.map((k) => (
        <label
          key={k}
          className="flex min-h-9 cursor-pointer items-center gap-2 rounded-md px-2 hover:bg-mid-gray/10"
        >
          <input
            type="radio"
            name={name}
            value={k}
            checked={value === k}
            onChange={() => onChange(k)}
            data-testid={`seiten-klasse-${k}`}
          />
          <span>{t(`projekte.klassen.${k}`)}</span>
        </label>
      ))}
    </fieldset>
  );
};

/**
 * Klasse für eine oder mehrere Seiten festlegen. Bei mehreren Seiten wählt
 * der Nutzer selbst, welche er geprüft hat (nichts ist vorab angehakt).
 * `onDone` bekommt die Kennungen der eingestuften Seiten.
 */
export const SeitenKlasseDialog: React.FC<{
  pages: PageInfo[] | null;
  /** Text der Schaltfläche: „Festlegen“ oder „Festlegen und fortfahren“. */
  weiter?: boolean;
  onClose: () => void;
  onDone: (ids: string[]) => void;
}> = ({ pages, weiter, onClose, onDone }) => {
  const { t } = useTranslation();
  const [klasse, setKlasse] = useState<string | null>(null);
  const [auswahl, setAuswahl] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const mehrere = (pages?.length ?? 0) > 1;

  useEffect(() => {
    setKlasse(null);
    setError(null);
    setAuswahl(new Set(pages && pages.length === 1 ? [pages[0].id] : []));
  }, [pages]);

  const toggle = (id: string) =>
    setAuswahl((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  const run = async () => {
    if (!klasse) {
      setError(t("tts.pages.klasse.pflicht"));
      return;
    }
    if (auswahl.size === 0) {
      setError(t("tts.pages.klasse.auswahlLeer"));
      return;
    }
    setBusy(true);
    setError(null);
    const fertig: string[] = [];
    for (const id of auswahl) {
      const r = await commands.pageSetKlasse(id, klasse);
      if (r.status === "error") {
        setError(r.error);
        break;
      }
      fertig.push(id);
    }
    setBusy(false);
    if (fertig.length === auswahl.size) onDone(fertig);
  };

  return (
    <Dialog
      open={pages !== null && pages.length > 0}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title={t("tts.pages.klasse.titel")}
      description={
        mehrere
          ? t("tts.pages.klasse.auswahlFrage")
          : t("tts.pages.klasse.frage")
      }
      closeLabel={t("common.close")}
      footer={
        <>
          <Button variant="secondary" onClick={onClose}>
            {t("tts.pages.klasse.abbrechen")}
          </Button>
          <Button
            onClick={() => void run()}
            disabled={busy || !klasse || auswahl.size === 0}
            data-testid="seiten-klasse-run"
          >
            {weiter
              ? t("tts.pages.klasse.weiter")
              : t("tts.pages.klasse.speichern")}
          </Button>
        </>
      }
    >
      <div className="space-y-3 text-sm">
        {mehrere ? (
          <div
            className="max-h-48 divide-y divide-mid-gray/10 overflow-y-auto rounded-md border border-mid-gray/20"
            data-testid="seiten-klasse-auswahl"
          >
            {pages?.map((p) => (
              <label
                key={p.id}
                className="flex min-h-9 cursor-pointer items-center gap-2 px-2 hover:bg-mid-gray/10"
              >
                <input
                  type="checkbox"
                  checked={auswahl.has(p.id)}
                  onChange={() => toggle(p.id)}
                  data-testid="seiten-klasse-seite"
                />
                <span className="truncate">{p.title}</span>
              </label>
            ))}
          </div>
        ) : (
          pages?.[0] && <p className="font-medium">{pages[0].title}</p>
        )}
        <KlasseWahl value={klasse} onChange={setKlasse} name="seiten-klasse" />
        {error && (
          <p role="alert" className="break-words text-red-400">
            {error}
          </p>
        )}
      </div>
    </Dialog>
  );
};
