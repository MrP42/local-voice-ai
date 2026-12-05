//! Begrenzter, koaleszierender ASR-Eingang. Endfassungen werden nie verdrängt.
use crate::audio_toolkit::VoiceActivityDetector;
use crate::managers::meetings::segmenter::{Segment, SegmenterConfig, VadSegmenter};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Hardwarezeit am ersten Audioblock auf die monotone Uhr abbilden. Ohne
/// gültige Stempel konservativ ab Capture-Start messen (einschließlich Aufbau).
pub fn zeitursprung(
    jetzt: Instant,
    qpc_jetzt: Option<u64>,
    qpc_block: Option<u64>,
    fallback: Instant,
) -> Instant {
    qpc_jetzt
        .zip(qpc_block)
        .and_then(|(jetzt, block)| jetzt.checked_sub(block))
        .and_then(|ticks| ticks.checked_mul(100))
        .and_then(|ns| jetzt.checked_sub(Duration::from_nanos(ns)))
        .unwrap_or(fallback)
}

pub struct Fenster {
    pub segment: Segment,
    pub endgueltig: bool,
}

/// Meeting-VAD mit Live-Takt. Die Uhr wird vom Besitzer geliefert (Tests ohne Schlafen).
pub struct AudioErkennung {
    segmenter: VadSegmenter,
    samples: u64,
    teilzeit: u64,
    letzter_block: u64,
    ausstehend: bool,
}
impl AudioErkennung {
    pub fn neu(vad: Box<dyn VoiceActivityDetector>) -> Self {
        Self {
            segmenter: VadSegmenter::new(
                vad,
                SegmenterConfig {
                    hangover_ms: 350,
                    min_speech_ms: 120,
                    max_segment_ms: 12_000,
                    ..Default::default()
                },
            ),
            samples: 0,
            teilzeit: 0,
            letzter_block: 0,
            ausstehend: false,
        }
    }
    pub fn push(&mut self, audio: &[i16], jetzt_ms: u64) -> Vec<Fenster> {
        self.samples += audio.len() as u64;
        self.letzter_block = jetzt_ms;
        self.ausstehend = true;
        let mut out: Vec<_> = self
            .segmenter
            .push(audio)
            .into_iter()
            .map(|segment| Fenster {
                segment,
                endgueltig: true,
            })
            .collect();
        if self.samples / 16 >= self.teilzeit + 400 {
            self.teilzeit = self.samples / 16;
            if let Some(segment) = self.segmenter.momentaufnahme() {
                out.push(Fenster {
                    segment,
                    endgueltig: false,
                });
            }
        }
        out
    }
    pub fn pause(&mut self, jetzt_ms: u64) -> Vec<Fenster> {
        // WASAPI liefert bei Stille nicht zwingend weitere Blöcke. Kein Audio
        // erfinden: boundary schließt nur ab; späteres Gap-Padding zählt normal.
        if !self.ausstehend || jetzt_ms.saturating_sub(self.letzter_block) < 350 {
            return Vec::new();
        }
        self.ausstehend = false;
        self.segmenter
            .boundary()
            .into_iter()
            .map(|segment| Fenster {
                segment,
                endgueltig: true,
            })
            .collect()
    }
}
#[derive(Default)]
pub struct Erkennungsfolge(VecDeque<Fenster>);
impl Erkennungsfolge {
    pub fn push(&mut self, f: Fenster) -> Result<(), ()> {
        // Nur noch nicht bearbeitete Fassungen ersetzen; Finalität bleibt erhalten.
        if let Some(old) = self
            .0
            .iter_mut()
            .find(|old| old.segment.offset_ms == f.segment.offset_ms)
        {
            if !old.endgueltig {
                *old = f;
            }
            return Ok(());
        }
        if self.0.len() >= 16 {
            return Err(());
        }
        self.0.push_back(f);
        Ok(())
    }
    pub fn pop(&mut self) -> Option<Fenster> {
        self.0.pop_front()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latenzuhr_beruecksichtigt_capture_verzoegerung_und_fehlerhafte_stempel() {
        let jetzt = Instant::now();
        let fallback = jetzt - Duration::from_secs(2);
        assert_eq!(
            zeitursprung(jetzt, Some(10_000_000), Some(6_000_000), fallback),
            jetzt - Duration::from_millis(400)
        );
        assert_eq!(
            zeitursprung(jetzt, None, Some(6_000_000), fallback),
            fallback
        );
        assert_eq!(zeitursprung(jetzt, Some(1), Some(2), fallback), fallback);
    }
    fn f(offset_ms: u64, endgueltig: bool) -> Fenster {
        Fenster {
            segment: Segment {
                samples: vec![],
                offset_ms,
                vad_end_ms: offset_ms + 900,
                decided_at_ms: offset_ms + 1260,
                speech_ms: 900,
                span_ms: 900,
            },
            endgueltig,
        }
    }
    #[test]
    fn koalesziert_nur_gleiche_quelle_und_bewahrt_finale_reihenfolge() {
        let mut q = Erkennungsfolge::default();
        q.push(f(0, false)).unwrap();
        q.push(f(0, false)).unwrap();
        q.push(f(0, true)).unwrap();
        q.push(f(1000, false)).unwrap();
        q.push(f(0, false)).unwrap();
        let a = q.pop().unwrap();
        assert!(a.endgueltig);
        assert_eq!(a.segment.offset_ms, 0);
        assert_eq!(q.pop().unwrap().segment.offset_ms, 1000);
        assert!(q.pop().is_none());
    }
    #[test]
    fn begrenzt_ohne_endfassungen_wegzuwerfen() {
        let mut q = Erkennungsfolge::default();
        for i in 0..16 {
            q.push(f(i, true)).unwrap();
        }
        assert!(q.push(f(16, true)).is_err());
        for i in 0..16 {
            assert_eq!(q.pop().unwrap().segment.offset_ms, i);
        }
    }

    #[test]
    fn callbackfreie_systemtonpause_beendet_genau_einmal() {
        use crate::managers::meetings::segmenter::test_support::*;
        let mut audio = AudioErkennung::neu(EnergyVad::boxed());
        let teil = audio.push(&loud(600), 600);
        assert_eq!(teil.len(), 1);
        assert!(!teil[0].endgueltig);
        assert!(audio.pause(949).is_empty());
        let ende = audio.pause(950);
        assert_eq!(ende.len(), 1);
        assert!(ende[0].endgueltig);
        assert_eq!(ende[0].segment.offset_ms, teil[0].segment.offset_ms);
        assert_eq!(ende[0].segment.vad_end_ms, 600);
        assert!(audio.pause(2000).is_empty());
        // Die verspäteten Stilleblöcke des vorhandenen Loopbacks bleiben auf
        // der ursprünglichen Zeitachse; es wurde keine Stille doppelt gezählt.
        assert!(audio.push(&zeros(600), 1200).is_empty());
        let neu = audio.push(&loud(600), 1800);
        assert_eq!(neu.len(), 1);
        assert_eq!(neu[0].segment.vad_end_ms, 1800);
        assert!(neu[0].segment.offset_ms >= 600);
    }
}
