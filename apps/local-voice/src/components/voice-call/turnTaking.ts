/**
 * Gesprächsführung als reiner Zustandsautomat (ohne Audio, ohne Zeitgeber):
 * er bekommt je Frame Zeit und Pegel und meldet, wann gesprochen wird, wann
 * ein Satzende wahrscheinlich ist (früh, zum spekulativen Vorarbeiten), wann
 * es sicher ist, und wann der Sprecher die KI unterbricht.
 *
 * Zwei Schwellen für das Satzende sind der Kern der gefühlten Latenz:
 * bei `earlyEndMs` Stille beginnen Erkennung und Antwort schon, bei `endMs`
 * wird die Antwort freigegeben. Spricht der Nutzer vorher weiter, wird die
 * Vorarbeit verworfen (`resume`).
 */

export interface TurnConfig {
  /** Stille bis zum spekulativen Start (ms). */
  earlyEndMs: number;
  /** Stille bis zum sicheren Satzende (ms). */
  endMs: number;
  /** Dauer der Sprache, ab der ein Sprechbeginn gilt (ms). */
  minSpeechMs: number;
  /** Äußerungen unter dieser Sprachdauer sind Geräusche (ms). */
  minUtteranceMs: number;
  /** Höchstdauer einer Äußerung ab Sprechbeginn (ms), standardmäßig 30000. */
  maxUtteranceMs?: number;
  /** Absoluter Mindestpegel (RMS, 0..1). */
  minLevel: number;
  /** Faktor über dem Rauschboden. */
  noiseRatio: number;
  /** Zusätzlicher Faktor auf den Schwellen, solange die KI spricht. */
  duringAiFactor: number;
  /** Dauer ununterbrochener Sprache, ab der die KI unterbrochen wird (ms). */
  bargeInMs: number;
  /** Unterbrechen überhaupt erlauben. */
  bargeIn: boolean;
  /** Inhaltsfreie Ereignisdiagnose auf der Debug-Konsole einschalten. */
  debug?: boolean;
}

export const DEFAULT_TURN_CONFIG: TurnConfig = {
  earlyEndMs: 600,
  endMs: 1200,
  minSpeechMs: 120,
  minUtteranceMs: 300,
  maxUtteranceMs: 30000,
  minLevel: 0.012,
  noiseRatio: 3.2,
  duringAiFactor: 1.8,
  bargeInMs: 260,
  bargeIn: true,
};

export type TurnEvent =
  | { kind: "speech_start"; at: number }
  | { kind: "early_end"; at: number; speechMs: number; lastSpeechAt: number }
  | { kind: "resume"; at: number }
  | { kind: "end"; at: number; speechMs: number; lastSpeechAt: number }
  | { kind: "barge_in"; at: number };

/** Nur die ersetzte Äußerung samt zugehöriger Antwort aus dem Verlauf nehmen. */
export function withoutTurnHistory<T extends { role: string; turnId?: string }>(
  history: T[],
  turnId: string,
): T[] {
  const i = history.findIndex((m) => m.role === "user" && m.turnId === turnId);
  if (i < 0) return history.slice();
  const count = history[i + 1]?.role === "assistant" ? 2 : 1;
  return [...history.slice(0, i), ...history.slice(i + count)];
}

export class TurnTaker {
  private speaking = false;
  private candidateSince: number | null = null;
  private lastSpeechAt = 0;
  private speechStart = 0;
  private speechMs = 0;
  private earlyFired = false;
  private noise = 0.004;
  private lastFrameAt: number | null = null;
  private bargeSince: number | null = null;
  private bargeFired = false;
  private speechLevel = 0;
  private earlyAt: number | null = null;
  private resuming = false;
  private resumeSince: number | null = null;
  private forcedEndAt: number | null = null;
  private quietSince: number | null = null;
  private vadAt: number | null = null;
  private vadValue = 0;
  private vadHolding = false;
  private vadStartSince: number | null = null;
  private vadStrongSince: number | null = null;
  private vadQuietSince: number | null = null;
  private vadSpeechMs = 0;
  private vadCountedMs = 0;
  private vadLastSpeechAt = 0;
  private vadStrongSpeechMs = 0;
  private vadStrongCountedMs = 0;
  private vadLastStrongSpeechAt = 0;
  private lautMs = 0;
  private lautZuletzt = 0;
  private ohneBeginn: number | null = null;

  config: TurnConfig;

  constructor(config: TurnConfig = DEFAULT_TURN_CONFIG) {
    this.config = config;
  }

  get isSpeaking(): boolean {
    return this.speaking;
  }

  reset(): void {
    this.speaking = false;
    this.candidateSince = null;
    this.earlyFired = false;
    this.speechMs = 0;
    this.bargeSince = null;
    this.bargeFired = false;
    this.speechLevel = 0;
    this.earlyAt = null;
    this.resuming = false;
    this.resumeSince = null;
    this.lastFrameAt = null;
    this.forcedEndAt = null;
    this.quietSince = null;
    this.clearVad();
  }

  /** Bei gestörter Zufuhr sofort wieder nach RMS entscheiden. */
  clearVad(): void {
    this.vadAt = null;
    this.vadHolding = false;
    this.vadStartSince = null;
    this.vadStrongSince = null;
    this.vadQuietSince = null;
    this.vadSpeechMs = 0;
    this.vadCountedMs = 0;
    this.vadStrongSpeechMs = 0;
    this.vadStrongCountedMs = 0;
    this.vadLastStrongSpeechAt = 0;
    this.candidateSince = null;
    this.bargeSince = null;
    this.resumeSince = null;
    this.lautMs = 0;
    this.ohneBeginn = null;
  }

  /**
   * Dauer (ms) einer eben beendeten lauten Stelle, die nach dem Pegel Sprache sein konnte, nach
   * Silero aber keine war; sonst `null`. Nur zur Diagnose, einmal je Stelle.
   */
  nimmOhneBeginn(): number | null {
    const ms = this.ohneBeginn;
    this.ohneBeginn = null;
    return ms;
  }

  private merkeLaut(at: number, dt: number, laut: boolean): void {
    if (laut) {
      this.lautMs += dt;
      this.lautZuletzt = at;
    } else if (this.lautMs > 0 && at - this.lautZuletzt >= this.config.minUtteranceMs) {
      if (this.lautMs >= this.config.minSpeechMs) this.ohneBeginn = this.lautMs;
      this.lautMs = 0;
    }
  }

  /** Silero-Evidenz in Streamzeit; verspätete ältere Frames nicht zurückspielen. */
  vadProb(at: number, prob: number): void {
    if (!Number.isFinite(at) || !Number.isFinite(prob) || prob < 0 || prob > 1) return;
    if (this.vadAt !== null && at <= this.vadAt) return;
    if (this.vadAt !== null && this.vadHolding) {
      // Nur belegte Intervalle zählen; ein Wert überbrückt höchstens ein Häppchen.
      const end = Math.min(at, this.vadAt + 100);
      this.vadSpeechMs += end - this.vadAt;
      this.vadLastSpeechAt = end;
    }
    if (this.vadAt !== null && this.vadValue >= 0.7) {
      // KI-Echo unter der strengeren Schwelle zählt auch gebündelt nicht als Sprache.
      const end = Math.min(at, this.vadAt + 100);
      this.vadStrongSpeechMs += end - this.vadAt;
      this.vadLastStrongSpeechAt = end;
    }
    if (this.vadAt === null || at - this.vadAt > 100) {
      this.vadHolding = false;
      this.vadStartSince = null;
      this.vadStrongSince = null;
      this.vadQuietSince = null;
    }
    this.vadAt = at;
    this.vadValue = prob;
    this.vadStartSince = prob >= 0.5 ? this.vadStartSince ?? at : null;
    this.vadStrongSince = prob >= 0.7 ? this.vadStrongSince ?? at : null;
    if (prob >= 0.5) this.vadHolding = true;
    if (prob < 0.35) this.vadHolding = false;
    if (this.vadHolding) this.vadLastSpeechAt = at;
    if (prob >= 0.7) this.vadLastStrongSpeechAt = at;
    this.vadQuietSince = !this.vadHolding ? this.vadQuietSince ?? at : null;
  }

  /** Aktuelle Sprechschwelle (RMS). */
  threshold(aiSpeaking: boolean): number {
    const base = Math.max(
      this.config.minLevel,
      this.noise * this.config.noiseRatio,
    );
    const floor = Math.max(
      this.config.minLevel,
      this.noise * this.config.noiseRatio * 0.9,
    );
    const active = this.speaking && this.speechLevel > 0
      ? Math.max(floor, Math.min(base, this.speechLevel * 0.3))
      : base;
    const limited = this.speaking && this.speechLevel > 0
      ? Math.min(active, this.speechLevel * 0.6)
      : active;
    return aiSpeaking ? limited * this.config.duringAiFactor : limited;
  }

  /** Nur Ereignisse protokollieren, niemals Audiodaten oder erkannten Text. */
  private diagnose(
    events: TurnEvent[],
    at: number,
    level: number,
    threshold: number,
  ): TurnEvent[] {
    if (this.config.debug) {
      for (const event of events) {
        console.debug("[voice-call:turn]", {
          kind: event.kind,
          at: event.at,
          frameAt: at,
          lastSpeechAt: this.lastSpeechAt,
          rms: level,
          threshold,
          noise: this.noise,
          speechLevel: this.speechLevel,
        });
      }
    }
    return events;
  }

  /** Ein Frame. `at` in ms (monoton), `level` = RMS 0..1. */
  frame(at: number, level: number, aiSpeaking: boolean): TurnEvent[] {
    const dt =
      this.lastFrameAt === null ? 0 : Math.max(0, at - this.lastFrameAt);
    this.lastFrameAt = at;
    // Zeitbezogener Referenzpegel: Halbwertszeit vier Sekunden, auch in Pausen.
    this.speechLevel *= Math.pow(0.5, dt / 4000);
    const events: TurnEvent[] = [];
    // Auch nach dem sicheren Ende gehört eine schnelle Ergänzung noch zur Äußerung.
    const continuation = this.earlyAt !== null && at - this.earlyAt <= 1500;
    const pendingResumeSince = !continuation ? this.resumeSince : null;
    if (!continuation) this.resumeSince = null;
    if (!aiSpeaking) this.resuming = false;
    const threshold = this.threshold(aiSpeaking);
    const silero = this.vadAt !== null && at >= this.vadAt && at - this.vadAt < 300;
    const evidenceAt = silero ? this.vadAt! : at;
    const speechDt = silero
      ? aiSpeaking
        ? this.vadStrongSpeechMs - this.vadStrongCountedMs
        : this.vadSpeechMs - this.vadCountedMs
      : dt;
    const lastEvidenceSpeechAt = aiSpeaking
      ? this.vadLastStrongSpeechAt
      : this.vadLastSpeechAt;
    this.vadCountedMs = this.vadSpeechMs;
    this.vadStrongCountedMs = this.vadStrongSpeechMs;
    if (silero && this.speaking) {
      this.speechMs += speechDt;
      // Bereits akzeptierte RMS-Sprache bleibt beim Wechsel zu Silero erhalten.
      this.lastSpeechAt = Math.max(this.lastSpeechAt, lastEvidenceSpeechAt);
    }
    const evidenceSince = aiSpeaking ? this.vadStrongSince : this.vadStartSince;
    const vadVoiced = aiSpeaking
      ? this.vadValue >= 0.7
      : this.speaking && !this.earlyFired ? this.vadHolding : this.vadValue >= 0.5;
    const voiced = (silero ? vadVoiced : level > threshold) &&
      !(aiSpeaking && !this.config.bargeIn && (continuation || this.earlyFired));

    if (silero && !aiSpeaking && !this.speaking) this.merkeLaut(at, dt, level > threshold);
    else this.lautMs = 0;

    const quiet = !voiced && !this.speaking && this.candidateSince === null;
    if (!aiSpeaking && quiet && level < this.config.minLevel) {
      // Nur Ruhe unter dem Mindestpegel lernen, niemals Sprache oder KI-Ausgabe.
      const k = level > this.noise ? 0.02 : 0.2;
      this.noise += (Math.min(level, 0.02) - this.noise) * k;
    }

    const maxUtteranceMs = this.config.maxUtteranceMs ?? 30000;
    if (this.forcedEndAt !== null) {
      // Nach Zwangsende erst nach bestätigter Ruhe oder weiteren 30 s neu starten.
      // Dauerlärm erzeugt damit keinen Endstrom; die Wartezeit folgt der Höchstdauer.
      if (!voiced) this.quietSince ??= at;
      else this.quietSince = null;
      const rested = this.quietSince !== null &&
        at - this.quietSince >= this.config.minUtteranceMs;
      const vadBarge = silero && aiSpeaking && this.config.bargeIn && voiced;
      if (!rested && !vadBarge && at - this.forcedEndAt < maxUtteranceMs) {
        return this.diagnose(events, at, level, threshold);
      }
      this.forcedEndAt = null;
      this.quietSince = null;
    }
    if (this.speaking && at - this.speechStart >= maxUtteranceMs) {
      if (voiced) {
        if (!silero) this.speechMs += speechDt;
        this.lastSpeechAt = Math.max(this.lastSpeechAt, silero ? lastEvidenceSpeechAt : at);
      }
      events.push({
        kind: "end",
        at,
        speechMs: this.speechMs,
        lastSpeechAt: this.lastSpeechAt,
      });
      this.speaking = false;
      this.candidateSince = null;
      this.earlyFired = false;
      this.earlyAt = null;
      this.resuming = false;
      this.resumeSince = null;
      this.bargeSince = null;
      this.bargeFired = false;
      this.speechLevel = 0;
      this.forcedEndAt = at;
      this.quietSince = null;
      // Eine neue Äußerung darf keine Sprachdauer vor dem Zwangsende übernehmen.
      this.vadStartSince = null;
      this.vadStrongSince = null;
      return this.diagnose(events, at, level, threshold);
    }

    // Unterbrechen: nur solange die KI spricht, nur bei ununterbrochener Sprache.
    if (aiSpeaking && this.config.bargeIn && !continuation && !this.resuming) {
      if (voiced) {
        // Die Bestätigung an der Fenstergrenze ohne Zeitverlust übernehmen.
        this.bargeSince ??= pendingResumeSince ?? (silero ? evidenceSince : null) ?? at;
        if (silero && evidenceSince !== null) {
          this.bargeSince = Math.max(this.bargeSince, evidenceSince);
        }
        if (!this.bargeFired && evidenceAt - this.bargeSince >= this.config.bargeInMs) {
          this.bargeFired = true;
          events.push({ kind: "barge_in", at });
        }
      } else {
        this.bargeSince = null;
        this.bargeFired = false;
      }
    } else {
      this.bargeSince = null;
      this.bargeFired = false;
    }

    if (voiced) {
      if (!continuation && this.earlyFired) {
        // Nach der festen Pufferfrist beginnt auch eine späte Ergänzung einen neuen Turn.
        this.speaking = false;
        this.earlyFired = false;
        this.speechMs = 0;
        this.candidateSince = null;
      }
      if (continuation && !this.resuming) {
        // Während der KI-Ausgabe gilt auch für Ergänzungen die Unterbrechungsdauer.
        this.resumeSince ??= (silero ? evidenceSince : null) ?? at;
        if (silero && evidenceSince !== null) {
          this.resumeSince = Math.max(this.resumeSince, evidenceSince);
        }
        const resumeMs = aiSpeaking ? this.config.bargeInMs : this.config.minSpeechMs;
        if (evidenceAt - this.resumeSince < resumeMs) {
          return this.diagnose(events, at, level, threshold);
        }
        this.resumeSince = null;
        this.resuming = true;
      }
      this.lastSpeechAt = Math.max(this.lastSpeechAt, silero ? lastEvidenceSpeechAt : at);
      if (continuation && !this.speaking) {
        this.speaking = true;
        this.earlyFired = true;
      }
      if (this.speaking) {
        // Leise Silero-Sprache darf die spätere RMS-Schwelle nicht absenken.
        if (!silero || level >= this.config.minLevel) {
          this.speechLevel = Math.max(level, this.speechLevel);
        }
        if (!silero) this.speechMs += speechDt;
        if (this.earlyFired) {
          this.earlyFired = false;
          this.earlyAt = null;
          events.push({ kind: "resume", at });
        }
      } else {
        this.candidateSince ??= (silero ? evidenceSince : null) ?? at;
        if (silero && evidenceSince !== null) {
          this.candidateSince = Math.max(this.candidateSince, evidenceSince);
        }
        if (evidenceAt - this.candidateSince >= this.config.minSpeechMs) {
          this.speaking = true;
          this.speechStart = this.candidateSince;
          this.speechMs = evidenceAt - this.candidateSince;
          this.speechLevel = silero && level < this.config.minLevel ? 0 : level;
          this.earlyAt = null;
          events.push({ kind: "speech_start", at: this.speechStart });
        }
      }
      return this.diagnose(events, at, level, threshold);
    }

    // Stille
    this.candidateSince = null;
    this.resumeSince = null;
    if (!this.speaking) {
      this.candidateSince = null;
      return this.diagnose(events, at, level, threshold);
    }
    // Silero-Nachlauf beginnt am ersten stillen 30-ms-Frame, nicht an der IPC-Antwort.
    const silence = at - (silero ? this.vadQuietSince ?? this.lastSpeechAt : this.lastSpeechAt);
    if (!this.earlyFired && silence >= Math.max(500, this.config.earlyEndMs)) {
      this.earlyFired = true;
      this.earlyAt = at;
      events.push({
        kind: "early_end",
        at,
        speechMs: this.speechMs,
        lastSpeechAt: this.lastSpeechAt,
      });
    }
    if (silence >= Math.max(1000, this.config.earlyEndMs, this.config.endMs)) {
      events.push({
        kind: "end",
        at,
        speechMs: this.speechMs,
        lastSpeechAt: this.lastSpeechAt,
      });
      this.speaking = false;
      this.candidateSince = null;
      this.earlyFired = false;
      this.resuming = false;
    }
    return this.diagnose(events, at, level, threshold);
  }
}
