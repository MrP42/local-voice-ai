import React, { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  commands,
  type LlmModelConfig,
  type SuiteProjekt,
} from "@/bindings";
import { useSettings } from "@/hooks/useSettings";
import { modelLabel } from "@/lib/modelNames";
import {
  useRaumEinstellungen,
  type RaumAbschnitt,
} from "@/lib/raumEinstellungen";
import { useRaumModell, useRaumModellStore } from "@/lib/raumModell";
import { useProjekteStand } from "../projekte/useProjekte";
import { auspacken, fehlerText, klassenName } from "@/lib/projekte";
import { meldeProjekte } from "@/lib/projekteBus";
import { Dialog } from "../ui/Dialog";
import { Button } from "../ui/Button";
import { Input } from "../ui/Input";
import { Textarea } from "../ui/Textarea";
import { ToggleSwitch } from "../ui/ToggleSwitch";

/** Höchstlänge der Anweisungen; gleich `MAX_ANWEISUNGEN` im Rust-Kern (projekte/dienst.rs). */
export const MAX_ANWEISUNGEN = 4000;

/**
 * Einstellungen eines Projektraums (lva#1242 X2): Name, Anweisungen für die KI (X1) und die
 * Web-Freigabe; dazu das Modell des Raums (X3), das nur hier und nur mit eigenem Knopf dauerhaft
 * festgelegt wird. Die Schutzklasse wird nur gezeigt; sie ändert sich hier nicht. Gespeichert wird mit dem
 * Stand, den der Dialog beim Öffnen gesehen hat; hat sich das Projekt seither geändert, meldet der Kern
 * einen Konflikt und nichts wird überschrieben.
 */
export const RaumEinstellungen: React.FC<{
  projekt: SuiteProjekt;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** Beim Öffnen direkt zu diesem Abschnitt (Fokus dort). */
  abschnitt?: RaumAbschnitt | null;
}> = ({ projekt, open, onOpenChange, abschnitt = null }) => {
  const { t } = useTranslation();
  const feld = useRef<HTMLInputElement>(null);
  const modellFeld = useRef<HTMLDivElement>(null);
  const [name, setName] = useState(projekt.title);
  const [anweisungen, setAnweisungen] = useState(projekt.instructions ?? "");
  const [web, setWeb] = useState(projekt.webResearchEnabled);
  const [laeuft, setLaeuft] = useState(false);
  const [fehler, setFehler] = useState("");
  const [stand, setStand] = useState(projekt.revision);

  // Beim Öffnen den aktuellen Stand übernehmen, nicht den vom letzten Mal.
  useEffect(() => {
    if (!open) return;
    setName(projekt.title);
    setAnweisungen(projekt.instructions ?? "");
    setWeb(projekt.webResearchEnabled);
    setStand(projekt.revision);
    setFehler("");
    // Nur beim Öffnen: Ein Neuladen der Liste darf laufende Eingaben nicht überschreiben.
  }, [open]);

  const zeichen = [...anweisungen.trim()].length;
  const zuLang = zeichen > MAX_ANWEISUNGEN;
  const leer = name.trim() === "";

  const speichern = async () => {
    if (leer || zuLang || laeuft) return;
    setLaeuft(true);
    setFehler("");
    try {
      const neu = auspacken(
        await commands.projektEinstellungen(
          projekt.id,
          name,
          anweisungen,
          web,
          stand,
        ),
      );
      meldeProjekte("projekte");
      // Teilerfolg: gespeichert, aber auf diesem Gerät nicht bestätigt. Der Dialog bleibt offen und
      // ein erneutes Speichern (mit dem neuen Stand) holt die Bestätigung nach.
      if (neu.instructions && !neu.instructionsConfirmed) {
        setStand(neu.revision);
        setFehler(t("projektRaum.einstellungen.teilweise"));
        return;
      }
      onOpenChange(false);
    } catch (e) {
      setFehler(fehlerText(e, t));
    } finally {
      setLaeuft(false);
    }
  };

  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title={t("projektRaum.einstellungen.titel")}
      closeLabel={t("projektRaum.einstellungen.schliessen")}
      className="max-w-xl"
      initialFocusRef={abschnitt === "modell" ? modellFeld : feld}
      footer={
        <>
          <Button
            variant="primary"
            onClick={() => void speichern()}
            disabled={leer || zuLang || laeuft}
            data-testid="raum-einstellungen-speichern"
          >
            {t("projektRaum.einstellungen.speichern")}
          </Button>
          <Button variant="secondary" onClick={() => onOpenChange(false)}>
            {t("projektRaum.einstellungen.abbrechen")}
          </Button>
        </>
      }
    >
      <div className="space-y-4" data-testid="raum-einstellungen">
        <label className="block space-y-1">
          <span className="text-sm font-semibold">
            {t("projektRaum.einstellungen.name")}
          </span>
          <Input
            ref={feld}
            value={name}
            maxLength={200}
            onChange={(e) => setName(e.target.value)}
            data-testid="raum-einstellungen-name"
          />
        </label>
        <label className="block space-y-1">
          <span className="text-sm font-semibold">
            {t("projektRaum.einstellungen.anweisungen")}
          </span>
          <span className="block text-sm text-text-muted">
            {t("projektRaum.einstellungen.anweisungenHinweis")}
          </span>
          <Textarea
            value={anweisungen}
            rows={6}
            placeholder={t("projektRaum.einstellungen.platzhalter")}
            onChange={(e) => setAnweisungen(e.target.value)}
            aria-invalid={zuLang || undefined}
            data-testid="raum-einstellungen-anweisungen"
          />
          {projekt.instructions && !projekt.instructionsConfirmed && (
            <span
              className="block text-sm text-text-muted"
              data-testid="raum-einstellungen-unbestaetigt"
            >
              {t("projektRaum.einstellungen.unbestaetigt")}
            </span>
          )}
          <span
            className={`block text-right text-xs ${zuLang ? "text-red-600 dark:text-red-400" : "text-text-muted"}`}
            aria-live="polite"
            data-testid="raum-einstellungen-zeichen"
          >
            {t("projektRaum.einstellungen.zeichen", {
              anzahl: zeichen,
              max: MAX_ANWEISUNGEN,
            })}
          </span>
        </label>
        <ToggleSwitch
          checked={web}
          onChange={setWeb}
          label={t("projekte.seite.webLabel")}
          description={t("projekte.seite.webHinweis")}
          descriptionMode="inline"
          testId="raum-einstellungen-web"
        />
        <RaumModellWahl projektId={projekt.id} fokus={modellFeld} />
        <p className="text-sm" data-testid="raum-einstellungen-klasse">
          {t("projektRaum.einstellungen.klasse", {
            klasse: klassenName(projekt.dataClass, t),
          })}
        </p>
        {fehler && (
          <p className="text-sm text-red-600 dark:text-red-400" role="alert">
            {fehler}
          </p>
        )}
      </div>
    </Dialog>
  );
};

/**
 * Modell des Raums (lva#1242 X3, Codex 1336): die einzige Stelle, die eine Wahl dauerhaft am Raum
 * speichert, und zwar nur mit dem eigenen Knopf. Nicht zulässige Modelle stehen gesperrt mit Grund da.
 */
const RaumModellWahl: React.FC<{
  projektId: string;
  fokus: React.RefObject<HTMLDivElement>;
}> = ({ projektId, fokus }) => {
  const { t } = useTranslation();
  const { getSetting } = useSettings();
  const stand = useRaumModell(projektId);
  const setzen = useRaumModellStore((s) => s.setzen);
  const sicht = stand?.sicht ?? null;
  const modelle = (getSetting("llm_models") ?? []) as LlmModelConfig[];
  const name = (id: string | null) => {
    const m = modelle.find((x) => x.id === id);
    return m ? modelLabel(m.remote_id, m.label) : (id ?? "");
  };
  const jetzt = sicht?.zustand === "raum" ? sicht.gewaehlt : null;
  const [wahl, setWahl] = useState<string | null>(jetzt);
  const [laeuft, setLaeuft] = useState(false);
  const [erledigt, setErledigt] = useState(false);
  useEffect(() => setWahl(jetzt), [jetzt]);
  if (!sicht) return null;
  const gruppe = `raum-modell-${projektId}`;
  const festlegen = async () => {
    if (laeuft || wahl === jetzt) return;
    setLaeuft(true);
    setErledigt(false);
    const ok = await setzen(
      projektId,
      wahl,
      wahl !== null && wahl === sicht.gewaehlt ? sicht.effort : null,
    );
    setLaeuft(false);
    setErledigt(ok);
  };
  const zeile = (
    id: string | null,
    text: string,
    grund: string | null,
  ) => (
    <label
      key={id ?? "standard"}
      data-testid="raum-einstellungen-modell-option"
      data-modell={id ?? ""}
      className={`flex items-center gap-2 min-h-[44px] px-2 rounded-md text-sm ${grund ? "opacity-60 cursor-not-allowed" : "cursor-pointer hover:bg-mid-gray/10"} ${wahl === id ? "bg-logo-primary/15" : ""}`}
    >
      <input
        type="radio"
        name={gruppe}
        checked={wahl === id}
        disabled={!!grund}
        onChange={() => {
          setWahl(id);
          setErledigt(false);
        }}
      />
      <span className="flex-1 min-w-0 truncate">{text}</span>
      {grund && (
        <span className="text-xs text-text-muted">
          {t("projektRaum.modell.nichtZulaessig")}
        </span>
      )}
    </label>
  );
  return (
    <fieldset
      className="m-0 p-0 border-0 min-w-0 space-y-1"
      data-testid="raum-einstellungen-modell"
    >
      <legend className="text-sm font-semibold">
        {t("projektRaum.einstellungen.modell")}
      </legend>
      <span className="block text-sm text-text-muted">
        {t("projektRaum.einstellungen.modellHinweis")}
      </span>
      <div ref={fokus} tabIndex={-1} className="outline-none">
        {zeile(
          null,
          sicht.standard
            ? t("projektRaum.modell.standard", { name: name(sicht.standard) })
            : t("projektRaum.modell.standardOhne"),
          null,
        )}
        {sicht.modelle.map((m) => zeile(m.id, name(m.id), m.grund))}
      </div>
      <div className="flex items-center gap-2 flex-wrap">
        <Button
          variant="secondary"
          disabled={laeuft || wahl === jetzt}
          onClick={() => void festlegen()}
          data-testid="raum-einstellungen-modell-festlegen"
        >
          {t("projektRaum.einstellungen.modellFestlegen")}
        </Button>
        {erledigt && (
          <span
            role="status"
            className="text-sm text-text-muted"
            data-testid="raum-einstellungen-modell-erledigt"
          >
            {t("projektRaum.einstellungen.modellErledigt")}
          </span>
        )}
      </div>
    </fieldset>
  );
};

/** Ein Dialog für alle Stellen, die die Projekt-Einstellungen öffnen (Raumkopf, Modellhinweis). */
export const RaumEinstellungenHost: React.FC = () => {
  const offen = useRaumEinstellungen((s) => s.offen);
  const schliessen = useRaumEinstellungen((s) => s.schliessen);
  const { projekte } = useProjekteStand();
  const projekt = offen ? projekte.find((p) => p.id === offen.projektId) : null;
  if (!offen || !projekt) return null;
  return (
    <RaumEinstellungen
      key={`${projekt.id}:${offen.abschnitt ?? ""}`}
      projekt={projekt}
      open
      abschnitt={offen.abschnitt}
      onOpenChange={(o) => !o && schliessen()}
    />
  );
};
