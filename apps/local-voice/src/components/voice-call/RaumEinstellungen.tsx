import React, { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type SuiteProjekt } from "@/bindings";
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
 * Web-Freigabe. Die Schutzklasse wird nur gezeigt; sie ändert sich hier nicht. Gespeichert wird mit dem
 * Stand, den der Dialog beim Öffnen gesehen hat; hat sich das Projekt seither geändert, meldet der Kern
 * einen Konflikt und nichts wird überschrieben.
 */
export const RaumEinstellungen: React.FC<{
  projekt: SuiteProjekt;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}> = ({ projekt, open, onOpenChange }) => {
  const { t } = useTranslation();
  const feld = useRef<HTMLInputElement>(null);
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
      initialFocusRef={feld}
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
