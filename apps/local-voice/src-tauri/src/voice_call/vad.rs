use crate::audio_toolkit::vad::{SileroVad, VoiceActivityDetector};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use tauri::{AppHandle, Manager};

const FRAME: usize = 480;
const MAX_SAMPLES: usize = 16000;
/// Unter diesem Wert gilt ein Frame als Ruhe (wie die Haltegrenze in `turnTaking.ts`).
const RUHE_PROB: f32 = 0.35;
/// So viele Ruhe-Frames in Folge (rund 1 s), dann wird der Modellzustand aufgefrischt.
const RUHE_FRAMES: usize = 33;
/// So viele der letzten Frames schwingen den frischen Zustand ein (300 ms).
const VORLAUF_FRAMES: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, specta::Type)]
pub enum VadFehler {
    ZuGross,
    ZuViele,
    ModellFehlt,
    Unbekannt,
    Beschaeftigt,
    UngueltigesAudio,
    Verarbeitung,
}

pub trait ProbEngine {
    fn prob(&mut self, frame: &[f32]) -> anyhow::Result<f32>;
    fn reset(&mut self);
}

struct SileroEngine(SileroVad);
impl ProbEngine for SileroEngine {
    fn prob(&mut self, frame: &[f32]) -> anyhow::Result<f32> {
        self.0.probability(frame)
    }
    fn reset(&mut self) {
        VoiceActivityDetector::reset(&mut self.0);
    }
}

pub struct VadSession {
    engine: Box<dyn ProbEngine + Send>,
    rest: Vec<f32>,
    ruhe: usize,
    vorlauf: VecDeque<Vec<f32>>,
}
impl VadSession {
    pub fn new(engine: Box<dyn ProbEngine + Send>) -> Self {
        Self {
            engine,
            rest: Vec::new(),
            ruhe: 0,
            vorlauf: VecDeque::with_capacity(VORLAUF_FRAMES),
        }
    }
    pub fn push(&mut self, samples: &[f32]) -> Result<Vec<f32>, VadFehler> {
        if samples.len() > MAX_SAMPLES {
            return Err(VadFehler::ZuGross);
        }
        if self.rest.len() >= FRAME {
            self.reset();
            return Err(VadFehler::Verarbeitung);
        }
        if samples.iter().any(|sample| !sample.is_finite()) {
            return Err(VadFehler::UngueltigesAudio);
        }
        self.rest.extend_from_slice(samples);
        let voll = self.rest.len() / FRAME * FRAME;
        let frames: Vec<f32> = self.rest.drain(..voll).collect();
        let mut probs = Vec::with_capacity(voll / FRAME);
        for frame in frames.chunks_exact(FRAME) {
            match self.verarbeiten(frame) {
                Ok(prob) => probs.push(prob),
                Err(fehler) => {
                    // Nach Teilverarbeitung darf kein alter Frame erneut in das Modell gelangen.
                    self.reset();
                    return Err(fehler);
                }
            }
        }
        Ok(probs)
    }
    fn prob(&mut self, frame: &[f32]) -> Result<f32, VadFehler> {
        match self.engine.prob(frame) {
            Ok(prob) if (0.0..=1.0).contains(&prob) => Ok(prob),
            _ => Err(VadFehler::Verarbeitung),
        }
    }
    fn verarbeiten(&mut self, frame: &[f32]) -> Result<f32, VadFehler> {
        let prob = self.prob(frame)?;
        let mut platz = if self.vorlauf.len() == VORLAUF_FRAMES {
            self.vorlauf.pop_front().unwrap_or_default()
        } else {
            Vec::with_capacity(FRAME)
        };
        platz.clear();
        platz.extend_from_slice(frame);
        self.vorlauf.push_back(platz);
        self.ruhe = if prob < RUHE_PROB { self.ruhe + 1 } else { 0 };
        if self.ruhe >= RUHE_FRAMES {
            self.auffrischen()?;
        }
        Ok(prob)
    }
    /// Der LSTM-Zustand von Silero läuft über längere Ruhe weg; kurze Wörter danach
    /// bleiben dann unter der Schwelle. Deshalb beginnt er in Ruhe regelmäßig neu und
    /// schwingt mit den letzten Frames ein, damit er nie erst am Wortanfang frisch ist.
    /// Die Werte des Vorlaufs sind schon gemeldet und werden verworfen.
    fn auffrischen(&mut self) -> Result<(), VadFehler> {
        self.ruhe = 0;
        self.engine.reset();
        let vorlauf = std::mem::take(&mut self.vorlauf);
        for frame in &vorlauf {
            self.prob(frame)?;
        }
        self.vorlauf = vorlauf;
        Ok(())
    }
    pub fn reset(&mut self) {
        self.rest.clear();
        self.ruhe = 0;
        self.vorlauf.clear();
        self.engine.reset();
    }
}

fn sperren<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

#[derive(Default)]
pub struct VadSessions {
    sitzungen: Mutex<HashMap<String, VadSession>>,
    // Reservierungen zählen auch während Modellladen und Berechnung zum Limit.
    belegt: Mutex<HashSet<String>>,
    kennung: AtomicU64,
}
impl VadSessions {
    fn open(
        &self,
        laden: impl FnOnce() -> Result<VadSession, VadFehler>,
    ) -> Result<String, VadFehler> {
        let id = {
            let mut belegt = sperren(&self.belegt);
            if belegt.len() >= 4 {
                return Err(VadFehler::ZuViele);
            }
            let nummer = self
                .kennung
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
                .map_err(|_| VadFehler::Verarbeitung)?;
            let id = nummer.to_string();
            belegt.insert(id.clone());
            id
        };
        let sitzung = laden();
        let mut belegt = sperren(&self.belegt);
        match sitzung {
            Ok(sitzung) if belegt.contains(&id) => {
                sperren(&self.sitzungen).insert(id.clone(), sitzung);
                Ok(id)
            }
            Ok(_) => Err(VadFehler::Unbekannt),
            Err(fehler) => {
                belegt.remove(&id);
                Err(fehler)
            }
        }
    }
    pub fn push(&self, id: &str, samples: &[f32]) -> Result<Vec<f32>, VadFehler> {
        let mut sitzung = {
            let belegt = sperren(&self.belegt);
            if !belegt.contains(id) {
                return Err(VadFehler::Unbekannt);
            }
            sperren(&self.sitzungen)
                .remove(id)
                .ok_or(VadFehler::Beschaeftigt)?
        };
        let ergebnis = sitzung.push(samples);
        let belegt = sperren(&self.belegt);
        // close während compute darf die Sitzung nicht wiederauferstehen lassen.
        if belegt.contains(id) {
            sperren(&self.sitzungen).insert(id.to_owned(), sitzung);
        }
        ergebnis
    }
    pub fn close(&self, id: &str) {
        let mut belegt = sperren(&self.belegt);
        belegt.remove(id);
        sperren(&self.sitzungen).remove(id);
    }
}

fn pcm16_b64_to_f32(text: &str) -> Result<Vec<f32>, VadFehler> {
    if text.len() > (MAX_SAMPLES * 2).div_ceil(3) * 4 {
        return Err(VadFehler::ZuGross);
    }
    if text.len() % 4 != 0 {
        return Err(VadFehler::UngueltigesAudio);
    }
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
    for (index, block) in text.as_bytes().chunks_exact(4).enumerate() {
        let mut werte = [0u32; 4];
        let mut padding = 0;
        for (i, &zeichen) in block.iter().enumerate() {
            werte[i] = match zeichen {
                b'A'..=b'Z' if padding == 0 => (zeichen - b'A') as u32,
                b'a'..=b'z' if padding == 0 => (zeichen - b'a' + 26) as u32,
                b'0'..=b'9' if padding == 0 => (zeichen - b'0' + 52) as u32,
                b'+' if padding == 0 => 62,
                b'/' if padding == 0 => 63,
                b'=' if i >= 2 && index + 1 == text.len() / 4 => {
                    padding += 1;
                    0
                }
                _ => return Err(VadFehler::UngueltigesAudio),
            };
        }
        if (padding == 2 && werte[1] & 15 != 0) || (padding == 1 && werte[2] & 3 != 0) {
            return Err(VadFehler::UngueltigesAudio);
        }
        let zahl = (werte[0] << 18) | (werte[1] << 12) | (werte[2] << 6) | werte[3];
        bytes.extend_from_slice(&zahl.to_be_bytes()[1..4 - padding]);
    }
    if bytes.len() > MAX_SAMPLES * 2 {
        return Err(VadFehler::ZuGross);
    }
    if bytes.len() % 2 != 0 {
        return Err(VadFehler::UngueltigesAudio);
    }
    Ok(bytes
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
        .collect())
}

#[tauri::command]
#[specta::specta]
pub async fn voice_call_vad_open(app: AppHandle) -> Result<String, VadFehler> {
    let zustand = Arc::clone(app.state::<Arc<VadSessions>>().inner());
    tauri::async_runtime::spawn_blocking(move || {
        zustand.open(|| {
            let pfad = app
                .path()
                .resolve(
                    "resources/models/silero_vad_v4.onnx",
                    tauri::path::BaseDirectory::Resource,
                )
                .map_err(|_| VadFehler::ModellFehlt)?;
            let engine = SileroVad::new(pfad, 0.5).map_err(|_| VadFehler::ModellFehlt)?;
            Ok(VadSession::new(Box::new(SileroEngine(engine))))
        })
    })
    .await
    .map_err(|_| VadFehler::Verarbeitung)?
}

#[tauri::command]
#[specta::specta]
pub async fn voice_call_vad_push(
    app: AppHandle,
    session_id: String,
    pcm16_b64: String,
) -> Result<Vec<f32>, VadFehler> {
    let zustand = Arc::clone(app.state::<Arc<VadSessions>>().inner());
    tauri::async_runtime::spawn_blocking(move || {
        let samples = pcm16_b64_to_f32(&pcm16_b64)?;
        zustand.push(&session_id, &samples)
    })
    .await
    .map_err(|_| VadFehler::Verarbeitung)?
}

#[tauri::command]
#[specta::specta]
pub fn voice_call_vad_close(app: AppHandle, session_id: String) -> Result<(), VadFehler> {
    app.state::<Arc<VadSessions>>().close(&session_id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Mittelwert;
    impl ProbEngine for Mittelwert {
        fn prob(&mut self, frame: &[f32]) -> anyhow::Result<f32> {
            assert_eq!(frame.len(), FRAME);
            Ok(frame.iter().sum::<f32>() / FRAME as f32)
        }
        fn reset(&mut self) {}
    }
    fn sitzung() -> VadSession {
        VadSession::new(Box::new(Mittelwert))
    }
    struct FesterWert(f32);
    impl ProbEngine for FesterWert {
        fn prob(&mut self, _: &[f32]) -> anyhow::Result<f32> {
            Ok(self.0)
        }
        fn reset(&mut self) {
            self.0 = 0.0;
        }
    }
    #[test]
    fn modellbereich_und_fehlerreset() {
        for wert in [-0.1, 1.1, f32::NAN, f32::INFINITY] {
            let mut vad = VadSession::new(Box::new(FesterWert(wert)));
            assert_eq!(vad.push(&[0.0; 481]), Err(VadFehler::Verarbeitung));
            assert!(vad.rest.is_empty());
            assert_eq!(vad.push(&[0.0; 480]).unwrap(), vec![0.0]);
        }
    }
    #[test]
    fn frames_rest_reihenfolge_und_reset() {
        let mut vad = sitzung();
        assert!(vad.push(&[0.25; 479]).unwrap().is_empty());
        assert_eq!(vad.push(&[0.25]).unwrap(), vec![0.25]);
        let mut samples = vec![0.5; 480];
        samples.extend_from_slice(&[0.75; 480]);
        samples.extend_from_slice(&[1.0; 7]);
        assert_eq!(vad.push(&samples).unwrap(), vec![0.5, 0.75]);
        assert_eq!(vad.rest, vec![1.0; 7]);
        assert_eq!(vad.push(&[1.0; 473]).unwrap(), vec![1.0]);
        vad.push(&[1.0; 479]).unwrap();
        vad.reset();
        assert!(vad.rest.is_empty());
        assert!(vad.push(&[0.0]).unwrap().is_empty());
    }
    #[test]
    fn grenzen_und_probabilitaeten() {
        let mut vad = sitzung();
        vad.push(&[0.5; 479]).unwrap();
        assert_eq!(vad.push(&[0.0; 16001]), Err(VadFehler::ZuGross));
        assert_eq!(vad.rest.len(), 479);
        assert_eq!(vad.push(&[0.5]).unwrap(), vec![0.5]);
        for wert in [-1.0, 2.0, f32::NAN] {
            assert!(vad.push(&[wert; 480]).is_err());
        }
        assert_eq!(vad.push(&[0.0; 480]).unwrap(), vec![0.0]);
        assert_eq!(vad.push(&[1.0; 480]).unwrap(), vec![1.0]);
        assert_eq!(vad.push(&[0.0; 16000]).unwrap().len(), 33);
        assert_eq!(vad.rest.len(), 160);
    }
    #[test]
    fn sitzungslimit_close_und_ladefehler() {
        let zustand = VadSessions::default();
        assert_eq!(
            zustand.open(|| Err(VadFehler::ModellFehlt)),
            Err(VadFehler::ModellFehlt)
        );
        let ids: Vec<_> = (0..4)
            .map(|_| zustand.open(|| Ok(sitzung())).unwrap())
            .collect();
        assert_eq!(zustand.open(|| Ok(sitzung())), Err(VadFehler::ZuViele));
        zustand.close(&ids[0]);
        zustand.close(&ids[0]);
        assert_eq!(zustand.push(&ids[0], &[]), Err(VadFehler::Unbekannt));
        assert!(zustand.open(|| Ok(sitzung())).is_ok());
    }
    #[test]
    fn dekodierung_und_fehler() {
        assert_eq!(
            pcm16_b64_to_f32("AIAAAP9/AAA=").unwrap(),
            vec![-1.0, 0.0, 32767.0 / 32768.0, 0.0]
        );
        for text in ["AA==", "A", "!!!!", "AA=A", "AB==", "AAB="] {
            assert_eq!(pcm16_b64_to_f32(text), Err(VadFehler::UngueltigesAudio));
        }
        assert!(pcm16_b64_to_f32("").unwrap().is_empty());
        assert_eq!(
            pcm16_b64_to_f32(&"A".repeat(42672)),
            Err(VadFehler::ZuGross)
        );
    }
    /// Wie das echte Modell: Der Zustand läuft über Ruhe weg und beginnt erst nach
    /// einem Zurücksetzen frisch. Direkt danach braucht er einige Frames zum Einschwingen.
    #[derive(Default)]
    struct Driftend {
        frames: usize,
        protokoll: Arc<Mutex<Vec<f32>>>,
    }
    impl ProbEngine for Driftend {
        fn prob(&mut self, frame: &[f32]) -> anyhow::Result<f32> {
            self.frames += 1;
            sperren(&self.protokoll).push(frame[0]);
            let hoert = (5..=60).contains(&self.frames);
            Ok(if frame[0] >= 0.5 && hoert { 0.9 } else { 0.1 })
        }
        fn reset(&mut self) {
            self.frames = 0;
            sperren(&self.protokoll).push(-1.0);
        }
    }
    #[test]
    fn kurzes_wort_nach_langer_ruhe_wird_erkannt() {
        // Das Wort beginnt an jeder Stelle des Ruhezyklus, auch direkt nach dem Auffrischen.
        for ruhe in 300..340 {
            let mut vad = VadSession::new(Box::new(Driftend::default()));
            for _ in 0..ruhe {
                assert_eq!(vad.push(&[0.0; FRAME]).unwrap(), vec![0.1]);
            }
            for _ in 0..10 {
                assert_eq!(vad.push(&[0.6; FRAME]).unwrap(), vec![0.9], "Ruhe {ruhe}");
            }
        }
    }
    #[test]
    fn auffrischen_nur_in_ruhe_und_mit_genau_einem_wert_je_frame() {
        let protokoll = Arc::default();
        let mut vad = VadSession::new(Box::new(Driftend {
            frames: 0,
            protokoll: Arc::clone(&protokoll),
        }));
        // 50 ruhige Frames in Blöcken zu 1000 Samples: Zeitachse und Rest bleiben unberührt.
        let ruhe: Vec<f32> = (0..50 * FRAME)
            .map(|i| (i / FRAME) as f32 / 1000.0)
            .collect();
        let werte: usize = ruhe
            .chunks(1000)
            .map(|block| vad.push(block).unwrap().len())
            .sum();
        assert_eq!(werte, 50);
        assert!(vad.rest.is_empty());
        let mut erwartet: Vec<f32> = (0..33).map(|i| i as f32 / 1000.0).collect();
        erwartet.push(-1.0);
        erwartet.extend((23..50).map(|i| i as f32 / 1000.0));
        assert_eq!(*sperren(&protokoll), erwartet);
        // Während der Sprache wird nie zurückgesetzt.
        for _ in 0..30 {
            vad.push(&[0.6; FRAME]).unwrap();
        }
        assert_eq!(sperren(&protokoll).iter().filter(|w| **w < 0.0).count(), 1);
    }
    /// Längster Sprachabschnitt nach den Regeln des Gesprächs (`turnTaking.ts`):
    /// Beginn ab 120 ms mit mindestens 0,5, Halten bis unter 0,35.
    fn laengste_sprache_ms(werte: &[f32]) -> usize {
        let mut laengste = 0;
        let mut i = 0;
        while i + 4 <= werte.len() {
            if werte[i..i + 4].iter().all(|w| *w >= 0.5) {
                let ende = werte[i..]
                    .iter()
                    .position(|w| *w < 0.35)
                    .map_or(werte.len(), |n| i + n);
                laengste = laengste.max(ende - i);
                i = ende;
            } else {
                i += 1;
            }
        }
        laengste * 30
    }
    /// Echtes Silero-Modell: viermal dasselbe kurze „Hallo“ (synthetisch, espeak-ng)
    /// mit je 12 s Ruhe dazwischen, wie im Gespräch, solange die KI antwortet.
    #[test]
    fn echtes_modell_hoert_auch_das_spaetere_hallo() {
        let wurzel = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let wort: Vec<f32> =
            std::fs::read(wurzel.join("tests/fixtures/voice_call/hallo_kurz_16k.i16"))
                .unwrap()
                .chunks_exact(2)
                .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
                .collect();
        let mut zufall = 1u32;
        let mut rauschen = |anzahl: usize| -> Vec<f32> {
            (0..anzahl)
                .map(|_| {
                    zufall = zufall.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    ((zufall >> 16) as f32 / 32768.0 - 1.0) * 0.001
                })
                .collect()
        };
        let mut audio = rauschen(16000);
        let mut beginne = Vec::new();
        for _ in 0..4 {
            beginne.push(audio.len());
            let grund = rauschen(wort.len());
            audio.extend(wort.iter().zip(grund).map(|(a, b)| a + b));
            audio.extend(rauschen(12 * 16000));
        }
        let modell =
            SileroVad::new(wurzel.join("resources/models/silero_vad_v4.onnx"), 0.5).unwrap();
        let mut vad = VadSession::new(Box::new(SileroEngine(modell)));
        let werte: Vec<f32> = audio
            .chunks(1600)
            .flat_map(|block| vad.push(block).unwrap())
            .collect();
        assert_eq!(werte.len(), audio.len() / FRAME);
        let gehoert: Vec<usize> = beginne
            .iter()
            .map(|b| laengste_sprache_ms(&werte[b / FRAME..(b + wort.len()) / FRAME + 14]))
            .collect();
        // Unter 300 ms verwirft das Gespräch die Äußerung ohne Meldung.
        assert!(
            gehoert.iter().all(|ms| *ms >= 300),
            "Sprache in ms: {gehoert:?}"
        );
        // Und in der Ruhe dazwischen beginnt nichts von selbst.
        for b in &beginne {
            let ab = (b + wort.len()) / FRAME + 34;
            assert_eq!(laengste_sprache_ms(&werte[ab..ab + 360]), 0);
        }
    }
}
