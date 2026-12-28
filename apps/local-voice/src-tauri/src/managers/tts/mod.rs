//! Vorlesen (TP1): Fish-Speech-TTS-Anbindung.
//!
//! `protocol` und `state` sind pure, I/O-freie Bausteine. `TtsCore` bündelt
//! die app-unabhängige Logik (HTTP, Phase, Abbruch, Besitz) und ist gegen
//! einen Mock-Server getestet; `TtsManager` ergänzt AppHandle-Belange:
//! Settings, Events, Prozess-Spawn, Idle-Watchdog und Exit-Teardown.

pub mod abbreviations;
pub mod aussprache;
pub mod availability;
pub mod builder;
pub mod compile_cache;
pub mod dsp;
pub mod encode;
pub mod engine;
pub mod enhance;
pub mod feld;
pub mod flow;
pub mod gradium;
pub mod hf_access;
pub mod lang;
pub mod live;
pub mod loudness;
pub mod models;
pub mod notes;
pub mod phonon_clip;
pub mod phonon_clone;
pub mod phonon_design;
pub mod phonon_models;
pub mod phonon_voices;
pub mod piper;
pub mod player;
pub mod portable;
pub mod pronunciation;
pub mod lexikon;
pub mod protocol;
pub mod providers;
pub mod registry;
pub mod start_gate;
pub mod state;
pub mod stretch;
pub mod timing;
pub mod voices;

use aussprache::Schutz;
use engine::{EngineCaps, TtsEngine, TtsEngineKind};
use player::{PlaybackControls, Player};
use state::TtsPhase;
use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const HEALTH_POLL_INTERVAL: Duration = Duration::from_secs(2);
pub const HEALTH_TIMEOUT: Duration = Duration::from_secs(180);
/// Gesamtfrist fuer Auftraege, die auf einen laufenden Serverstart warten (#987).
const START_WAIT_BUDGET: Duration = Duration::from_secs(180 + 60);
pub const TTS_TIMEOUT: Duration = Duration::from_secs(300);

/// Ein zu sprechender Satz und die Stimme dafür. `None` heißt „die
/// eingestellte Stimme"; damit ist einstimmiges Vorlesen der Sonderfall
/// „überall None" und braucht keinen eigenen Pfad.
pub type Utterance = (String, Option<String>);

/// Sätze, die alle die eingestellte Stimme sprechen.
pub fn single_voice(sentences: Vec<String>) -> Vec<Utterance> {
    sentences.into_iter().map(|text| (text, None)).collect()
}
const IDLE_WATCH_INTERVAL: Duration = Duration::from_secs(30);
/// RAM, den der Fish-Speech-Start braucht (MB): s2-pro laedt ~4 GB Gewichte
/// ueber den Hauptspeicher, dazu Torch und der Decoder.
const FISH_RAM_NEED_MB: u64 = 6 * 1024;

/// Wie weit ein einzelner Satz vom Pegel seiner Stimme abweichen darf.
/// Groß genug, damit jeder Satz den Zielpegel praktisch erreicht; klein
/// genug, dass die Betonung eines Satzes erhalten bleibt.
const SENTENCE_TRIM_DB: f32 = 3.0;

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct TtsStatus {
    pub phase: TtsPhase,
    pub owns_server: bool,
    pub message: Option<String>,
    /// Laeuft wirklich ein Fish-Server (Starten, Bereit, Sprechen)? Die Phase
    /// gilt auch fuer das Vorlesen mit Piper -- dort gibt es keinen Server, und
    /// die Fussleiste darf "Server laeuft" nicht aus "Bereit" ablesen.
    pub server_up: bool,
}

/// App-unabhängiger Kern: Port, Phase, HTTP, Besitz, Abbruch-Generation.
/// Der Tauri-Manager reicht Settings/Events/Prozess-Spawn von außen hinein.
pub struct TtsCore {
    port: Mutex<u16>,
    phase: Mutex<TtsPhase>,
    owns_server: AtomicBool,
    generation: AtomicU64,
    /// Abbruch-Flag des LAUFENDEN Auftrags; neue Aufträge tauschen es aus.
    cancelled: Mutex<Arc<AtomicBool>>,
    last_used: Mutex<Instant>,
    http: reqwest::Client,
    player: Arc<dyn Player>,
    seed: Mutex<i64>,
    max_chars: Mutex<u32>,
    /// Tempo und Lautstaerke, die die LAUFENDE Wiedergabe mitliest. Frueher
    /// zwei Mutex-Werte, die einmal je Satz gelesen wurden — eine Aenderung
    /// wirkte deshalb erst beim naechsten Satz.
    controls: Arc<PlaybackControls>,
    export_format: Mutex<String>,
    output_device: Mutex<Option<String>>,
    /// Aktive Referenzstimme (reference_id) oder None = Seed-Standardstimme.
    voice: Mutex<Option<String>>,
    /// Aktive Synthese-Engine (Dispatch siehe [`EngineImpl`]).
    engine: Mutex<EngineImpl>,
    /// Nach Vorrang geordnete Regeln. Ein Lesefehler sperrt die Synthese statt alte Regeln zu nutzen.
    lexikon: Mutex<Result<Vec<lexikon::LexikonEintrag>, String>>,
    /// Satz-Level-WAV-Cache: unveränderter Text (gleicher Satz, Seed und
    /// Stimme) wird beim erneuten Vorlesen nicht neu synthetisiert.
    wav_cache: Mutex<WavCache>,
    /// Persistenter Ableger des Caches auf Platte — bereits synthetisierte
    /// Bücher/Dokumente sind damit auch OHNE laufenden Fish-Server anhörbar.
    cache_dir: Mutex<Option<std::path::PathBuf>>,
    /// Genau EIN Startversuch zur Zeit. Bewusst atomar und nicht ueber die
    /// Phase geprueft: die Phasenpruefung lag VOR dem Spawn, das Setzen der
    /// Phase danach — dazwischen lagen eine Gesundheitsabfrage und ein
    /// Prozessstart. Zwei Ausloeser in diesem Fenster (etwa Vorlesen und ein
    /// Stimmwechsel) starteten beide einen Server; der zweite belegte weitere
    /// 17 GB VRAM und gehoerte niemandem. Beobachtet am 21.08.2026.
    start_gate: start_gate::StartGate,
    /// Der Nutzer hat waehrend eines laufenden Starts abgebrochen. Dann darf
    /// kein Wiederholungsversuch anlaufen — sonst startet die App genau das
    /// wieder, was gerade beendet wurde.
    stop_requested: AtomicBool,
    /// Ob die Wiedergabe alle Stimmen auf denselben Pegel zieht.
    normalize: AtomicBool,
    /// Klangbearbeitung und ihre Stufe (None = aus).
    enhance: Mutex<Option<enhance::Strength>>,
    /// Sprachfluss (#318): Pausenlängen an Komma, Satz- und Absatzende.
    flow: Mutex<flow::SpeechFlow>,
    /// Korrekturfaktor je Stimme, einmal je Sitzung aus dem ersten
    /// synthetisierten Satz dieser Stimme gemessen. Schlüssel ist die
    /// reference_id, leer für die Seed-Standardstimme.
    ///
    /// Warum nicht Satz für Satz: die Lautheit schwankt zwischen Sätzen
    /// derselben Stimme absichtlich — ein Fragesatz ist anders betont als
    /// eine Aufzählung. Wer jeden Satz einzeln auf denselben Wert zöge,
    /// bügelte diese Betonung glatt und erzeugte hörbares Pumpen. Was
    /// wirklich stört, ist der Sprung ZWISCHEN Stimmen; genau den nimmt ein
    /// konstanter Faktor je Stimme heraus.
    voice_gains: Mutex<std::collections::HashMap<String, f32>>,
    /// Dauerhafte Klangregler je Stimme, aus `meta.json` gespiegelt
    /// (Schluessel wie bei `voice_gains`). Bewusst ein Spiegel und KEIN Cache
    /// mit eigener Invalidierung: `TtsManager::refresh_from_settings` fuellt
    /// ihn vor jedem Auftrag neu — ein geaenderter Regler wirkt damit ab dem
    /// naechsten Vorlesen, und im laufenden Auftrag liest niemand die Platte.
    voice_sounds: Mutex<std::collections::HashMap<String, registry::VoiceSound>>,
    /// Stimm-Epoche: waechst bei jedem Wechsel von Stimme oder Engine
    /// ([`Self::mark_voice_changed`]). Die Satz-Pipeline haengt ihre laufende
    /// Berechnung des Folgesatzes daran (`watch` weckt sie sofort): so beginnt die
    /// Neuberechnung mit der neuen Stimme, waehrend der aktuelle Satz noch spielt,
    /// ohne dass die Sitzung neu gestartet oder pausiert wird.
    voice_epoch: tokio::sync::watch::Sender<u64>,
    /// Sperre fuer die Dauer eines Stimmwechsels (Einstellungen uebernehmen, neue
    /// Engine bereitmachen, Epoche erhoehen). Wer SYNTHETISIERT, laeuft an ihr
    /// vorbei ([`Self::pass_voice_switch`]) und sieht damit nie einen halb
    /// uebernommenen Stand -- etwa die neue Engine, deren Server noch nicht steht.
    voice_switch: tokio::sync::Mutex<()>,
    /// Saetze, die gerade berechnet werden (Cache-Schluessel -> Sperre). Vorpuffer
    /// und Wiedergabe fragen oft denselben Satz an; so rechnet ihn nur einer, der
    /// andere wartet und trifft danach den Cache (lva#150).
    inflight: Mutex<std::collections::HashMap<u64, Arc<tokio::sync::Mutex<()>>>>,
    /// Vorpuffer: so viele Saetze rechnet die Pipeline hinter dem naechsten
    /// voraus ([`LOOKAHEAD_SENTENCES`]; 0 = nur der Folgesatz wie bisher).
    lookahead: std::sync::atomic::AtomicUsize,
    /// Ist im Stimmenfeld eine FESTE Stimme gewaehlt (`tts_voice` gesetzt)? Dann liest
    /// sie alles, auch Saetze mit Sprecher aus dem Skript. Eigenes Flag, weil
    /// `voice` die Seed-Referenz der Standardstimme tragen kann (siehe
    /// `bind_seed_voice`) und daher nichts ueber die Wahl des Nutzers sagt.
    fixed_voice: AtomicBool,
    on_phase_change: Mutex<Option<Box<dyn Fn(TtsStatus) + Send + Sync>>>,
}

/// Aktive Synthese-Engine des Kerns — Enum-Dispatch statt `dyn TtsEngine`.
///
/// Bewusst kein Trait-Objekt: die Trait-Methoden geben `impl Future` zurück
/// (async ohne neue Dependency, Begründung in engine.rs), und so ein Trait
/// ist nicht dyn-kompatibel. Die Fish-Synthese braucht ohnehin `&TtsCore`
/// (HTTP-Client, Caches) — ein besitzendes Trait-Objekt im Kern ergäbe eine
/// Besitz-Schleife.
///
/// `Clone`, damit `fetch_wav` je Auftrag EINEN konsistenten Schnappschuss
/// ziehen kann: Cache-Tag und Synthese desselben Satzes stammen dann
/// garantiert aus derselben Engine, auch wenn die Settings mittendrin
/// umgeschaltet werden (TOCTOU-Befund aus dem A3/E1-Review).
#[derive(Clone)]
enum EngineImpl {
    /// Fish Speech über den bestehenden HTTP-Pfad (`fish_synthesize`).
    Fish,
    /// Piper als CPU-Subprozess; trägt seine aufgelösten Pfade selbst.
    Piper(piper::PiperEngine),
    /// Ein Anbieter aus der Registry (Paket P3a, `tts_engine = "provider:<id>"`):
    /// trägt Anbieter, Stimme und den Stand der Guardrails selbst
    /// (siehe `providers::pipeline`).
    Provider(providers::pipeline::ProviderEngine),
    /// Austauschbare Engine für Tests: beweist, dass die Naht trägt.
    #[cfg(test)]
    Mock(Arc<tests::MockEngine>),
}

impl EngineImpl {
    fn kind(&self) -> TtsEngineKind {
        match self {
            Self::Fish => TtsEngineKind::Fish,
            Self::Piper(p) => p.kind(),
            Self::Provider(_) => TtsEngineKind::Provider,
            #[cfg(test)]
            Self::Mock(mock) => mock.kind(),
        }
    }

    fn caps(&self) -> EngineCaps {
        match self {
            Self::Fish => engine::FISH_CAPS,
            Self::Piper(p) => p.caps(),
            Self::Provider(p) => p.caps(),
            #[cfg(test)]
            Self::Mock(mock) => mock.caps(),
        }
    }

    fn cache_tag(&self, voice: Option<&str>) -> String {
        match self {
            Self::Fish => engine::fish_cache_tag(voice),
            Self::Piper(p) => p.cache_tag(voice),
            // Der Tag kommt vom Anbieter. `voice` ist die Stimme des Sprechers (bereits
            // in die Kennung des Anbieters übersetzt, siehe `TtsCore::translate_voice`);
            // ohne sie gilt die eigene Stimme des Anbieters. Die Fish-Referenzstimme
            // zählt nie.
            Self::Provider(p) => p.cache_tag_for(voice),
            #[cfg(test)]
            Self::Mock(mock) => mock.cache_tag(voice),
        }
    }

    /// Verfügbarkeit als vergleichbares Paar (Art, Unverfügbarkeits-Grund) —
    /// die Warnzeile in [`TtsCore::set_engine`] feuert nur, wenn sich genau
    /// das ändert, nicht bei jedem Settings-Refresh.
    fn availability(&self) -> (TtsEngineKind, Option<&'static str>) {
        match self {
            Self::Piper(p) => (TtsEngineKind::Piper, p.unavailable_reason()),
            other => (other.kind(), None),
        }
    }
}

/// Prozess-lebenszeitiger Audio-Cache mit Byte-Limit und FIFO-Verdrängung —
/// bewusst simpel: Wiederholungen (gleicher Text, Resume, Zurückspringen im
/// Hörbuch) treffen ihn, Speicher bleibt begrenzt.
struct WavCache {
    map: std::collections::HashMap<u64, Vec<u8>>,
    order: std::collections::VecDeque<u64>,
    bytes: usize,
}

const WAV_CACHE_LIMIT_BYTES: usize = 200 * 1024 * 1024;

impl WavCache {
    fn new() -> Self {
        Self {
            map: std::collections::HashMap::new(),
            order: std::collections::VecDeque::new(),
            bytes: 0,
        }
    }

    /// Streuwert eines Satzes — zugleich der Dateiname im Platten-Cache
    /// (`{key:016x}.wav`).
    ///
    /// `engine_tag` hält die Engines auseinander: eine Piper-Stimme darf nie
    /// einen Fish-Treffer liefern. KRITISCH ist die Legacy-Regel: der leere
    /// Tag (Fish-Standard) geht NICHT in den Hash ein — jeder vor der
    /// Engine-Abstraktion erzeugte Schlüssel bleibt damit byte-identisch
    /// gültig, im RAM wie auf der Platte.
    fn key(engine_tag: &str, text: &str, seed: i64, voice: Option<&str>) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        if !engine_tag.is_empty() {
            engine_tag.hash(&mut h);
        }
        text.hash(&mut h);
        seed.hash(&mut h);
        voice.hash(&mut h);
        h.finish()
    }

    fn get(&self, key: u64) -> Option<Vec<u8>> {
        self.map.get(&key).cloned()
    }

    fn insert(&mut self, key: u64, wav: Vec<u8>) {
        if wav.len() > WAV_CACHE_LIMIT_BYTES || self.map.contains_key(&key) {
            return;
        }
        while self.bytes + wav.len() > WAV_CACHE_LIMIT_BYTES {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(evicted) = self.map.remove(&oldest) {
                self.bytes -= evicted.len();
            }
        }
        self.bytes += wav.len();
        self.order.push_back(key);
        self.map.insert(key, wav);
    }
}

/// Womit ein Satz synthetisiert wird, ausser dem Text: alles, was in den
/// Cache-Schluessel eingeht. Zwei gleiche Werte bedeuten dasselbe Audio; die
/// Satz-Pipeline vergleicht damit, ob ein vorab berechneter Satz nach einem
/// Stimmwechsel noch zur aktuellen Stimme gehoert.
#[derive(Clone, Debug, PartialEq, Eq)]
struct SynthIdentity {
    engine_tag: String,
    seed: i64,
    voice: Option<String>,
}

/// Wartet, bis das Abbruch-Flag gesetzt ist (Abfrage alle 25 ms, wie bei den
/// Anbietern -- ein Abbruch wirkt damit auch mitten in einer Berechnung).
/// Vorpuffer (lva#150): so viele Saetze rechnet die Pipeline im Hintergrund
/// voraus, damit ein langsamer Satz (lang, Stimmwechsel, kurz belegte GPU) beim
/// Vorlesen keine Luecke reisst. Drei Saetze sind bei Hoerbuchtext gut eine
/// halbe Minute Vorlauf, ohne bei einem Abbruch viel umsonst zu rechnen.
const LOOKAHEAD_SENTENCES: usize = 3;

/// Wie ein Abruf mit einem Satz umgeht, den gerade ein anderer berechnet.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Claim {
    /// Warten und danach den Cache treffen (Wiedergabe, Export).
    Wait,
    /// Ueberspringen (Vorpuffer): wer ihn rechnet, legt ihn ohnehin ab.
    Skip,
}

/// Cache-Verhalten eines Abrufs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Fetch {
    /// Mit Cache; rechnet ein anderer den Satz gerade, gilt [`Claim`].
    Cached(Claim),
    /// Übersprungene Sätze nur lokal messen, niemals an Netz-Anbieter senden.
    Timeline { cache_only: bool },
    /// Ohne Cache (Sprachdienst, ADR-0021).
    Uncached,
}

/// Haelt einen Satz fuer die Dauer seiner Berechnung; raeumt beim Verlassen
/// (auch bei Abbruch des Futures) den Eintrag wieder ab.
struct InflightClaim<'a> {
    map: &'a Mutex<std::collections::HashMap<u64, Arc<tokio::sync::Mutex<()>>>>,
    key: u64,
    slot: Arc<tokio::sync::Mutex<()>>,
    guard: Option<tokio::sync::OwnedMutexGuard<()>>,
}

impl Drop for InflightClaim<'_> {
    fn drop(&mut self) {
        // Erst die Sperre freigeben, dann aufraeumen: Wartende sind dann schon
        // geweckt und halten ihren eigenen Verweis.
        self.guard.take();
        let mut map = self.map.lock().unwrap();
        // Eintrag + dieser Verweis: niemand sonst wartet mehr darauf.
        if Arc::strong_count(&self.slot) <= 2 {
            if let Some(current) = map.get(&self.key) {
                if Arc::ptr_eq(current, &self.slot) {
                    map.remove(&self.key);
                }
            }
        }
    }
}

async fn wait_cancelled(flag: &AtomicBool) {
    while !flag.load(Ordering::Acquire) {
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

impl TtsCore {
    fn new(player: Arc<dyn Player>) -> Self {
        Self {
            port: Mutex::new(8080),
            phase: Mutex::new(TtsPhase::Stopped),
            owns_server: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            cancelled: Mutex::new(Arc::new(AtomicBool::new(false))),
            last_used: Mutex::new(Instant::now()),
            http: reqwest::Client::new(),
            player,
            seed: Mutex::new(42),
            max_chars: Mutex::new(5000),
            controls: Arc::new(PlaybackControls::default()),
            export_format: Mutex::new("wav".to_string()),
            output_device: Mutex::new(None),
            voice: Mutex::new(None),
            engine: Mutex::new(EngineImpl::Fish),
            lexikon: Mutex::new(Ok(Vec::new())),
            wav_cache: Mutex::new(WavCache::new()),
            cache_dir: Mutex::new(None),
            start_gate: start_gate::StartGate::new(),
            stop_requested: AtomicBool::new(false),
            normalize: AtomicBool::new(true),
            enhance: Mutex::new(None),
            flow: Mutex::new(flow::SpeechFlow::default()),
            voice_gains: Mutex::new(std::collections::HashMap::new()),
            voice_sounds: Mutex::new(std::collections::HashMap::new()),
            voice_epoch: tokio::sync::watch::Sender::new(0),
            voice_switch: tokio::sync::Mutex::new(()),
            inflight: Mutex::new(std::collections::HashMap::new()),
            lookahead: std::sync::atomic::AtomicUsize::new(LOOKAHEAD_SENTENCES),
            fixed_voice: AtomicBool::new(false),
            on_phase_change: Mutex::new(None),
        }
    }

    fn disk_cache_path(&self, key: u64) -> Option<std::path::PathBuf> {
        self.cache_dir
            .lock()
            .unwrap()
            .as_ref()
            .map(|dir| dir.join(format!("{key:016x}.wav")))
    }

    /// Ist dieser Satz (mit aktueller Stimme/Seed/Engine) bereits
    /// synthetisiert — im RAM oder auf Platte?
    pub fn has_cached(&self, text: &str) -> bool {
        let engine = self.engine_snapshot();
        let voice = self.effective_voice(&engine, None);
        self.has_cached_for(text, voice.as_deref())
    }

    /// Wie [`Self::has_cached`], aber fuer eine bestimmte Stimme.
    ///
    /// Ein Hoerspiel wechselt die Sprecher je Satz. Wer nur gegen die aktive
    /// Stimme prueft, bekommt fuer jeden fremden Sprecher die falsche
    /// Antwort — deshalb nimmt der Aufrufer hier genau die Stimme, mit der er
    /// gleich auch `fetch_wav` ruft. Nur dann bilden beide denselben
    /// Schluessel.
    pub fn has_cached_for(&self, text: &str, voice: Option<&str>) -> bool {
        let seed = *self.seed.lock().unwrap();
        let engine = self.engine_snapshot();
        // Dieselbe Stimme wie in `fetch_wav_cancellable` (ein Sprecher eines anderen
        // Anbieters bzw. der Fish-Welt zaehlt dort nicht).
        let voice = Self::translate_voice(&engine, voice);
        let voice = voice.as_deref();
        // Derselbe Text wie in `fetch_wav_cancellable`, sonst bildeten beide
        // verschiedene Schluessel (Tags, ausgeschriebene Abkuerzungen).
        let Ok(text) = self.spoken_text(&engine, text) else { return false; };
        let engine_tag = engine.cache_tag(voice);
        let key = WavCache::key(&engine_tag, &text, seed, voice);
        if self.wav_cache.lock().unwrap().get(key).is_some() {
            return true;
        }
        self.disk_cache_path(key).is_some_and(|p| p.exists())
    }

    /// Engine-Art für Dispatch-Entscheidungen des Managers.
    pub fn engine_kind(&self) -> TtsEngineKind {
        self.engine.lock().unwrap().kind()
    }

    /// Fähigkeiten der aktiven Engine (u. a. für das GPU-Flag der Übersetzung).
    pub fn engine_caps(&self) -> EngineCaps {
        self.engine.lock().unwrap().caps()
    }

    /// Engine wählen (aus den Settings gespiegelt).
    ///
    /// `Piper` verlangt eine aufgelöste [`piper::PiperEngine`] — und die
    /// Wahl BLEIBT Piper, auch wenn Binary oder Stimme (noch) fehlen:
    /// `ensure_ready`/`synthesize` liefern dann die konstante Fehler-ID,
    /// statt still auf den Fish-GPU-Server zurückzufallen. Ein
    /// unbrauchbarer Piper-Zustand wird EINMAL je Änderung gewarnt
    /// (Review-Befund: der frühere Fallback war still), nicht bei jedem
    /// Settings-Refresh.
    pub fn set_engine(&self, kind: TtsEngineKind, piper: Option<piper::PiperEngine>) {
        let chosen = match kind {
            TtsEngineKind::Fish => EngineImpl::Fish,
            TtsEngineKind::Piper => EngineImpl::Piper(
                // Ohne mitgelieferte Auflösung (kein Datenverzeichnis):
                // eine Engine, die ihren Fehlgrund kennt.
                piper.unwrap_or_else(|| piper::PiperEngine::resolve(None, None)),
            ),
            // Registry-Anbieter kommen über `set_provider_engine`; ohne Anbieter
            // gibt es nichts zu bauen — Fish bleibt der sichere Standard.
            TtsEngineKind::Provider => {
                log::warn!("set_engine(Provider) ohne Anbieter aufgerufen, Fish bleibt gewählt");
                EngineImpl::Fish
            }
        };
        let mut slot = self.engine.lock().unwrap();
        if slot.availability() != chosen.availability() {
            if let (TtsEngineKind::Piper, Some(reason)) = chosen.availability() {
                log::warn!("Piper-Engine gewählt, aber nicht einsatzbereit: {reason}");
            }
        }
        *slot = chosen;
    }

    /// Registry-Anbieter als aktive Engine setzen (Paket P3a). Der Manager baut
    /// die Engine vor jedem Auftrag aus den Einstellungen neu — damit gilt
    /// immer der aktuelle Stand der Guardrails.
    pub(crate) fn set_provider_engine(&self, engine: providers::pipeline::ProviderEngine) {
        *self.engine.lock().unwrap() = EngineImpl::Provider(engine);
    }

    /// Cache-Tag der aktiven Engine (siehe [`WavCache::key`]). Die Pipeline selbst
    /// rechnet ueber einen Schnappschuss (`synth_identity`, `fetch_wav_cancellable`).
    #[cfg(test)]
    fn engine_cache_tag(&self, voice: Option<&str>) -> String {
        self.engine.lock().unwrap().cache_tag(voice)
    }

    /// Konsistenter Schnappschuss der aktiven Engine — siehe [`EngineImpl`].
    fn engine_snapshot(&self) -> EngineImpl {
        self.engine.lock().unwrap().clone()
    }

    /// Die ausdruecklich genannte Stimme eines Satzes (Sprecher aus dem Skript) in
    /// der Sprache der Engine. Sprecher eines Registry-Anbieters tragen einen
    /// Schluessel `provider:<anbieter>:<stimme>` (siehe `providers::speakers`):
    ///
    /// * der Anbieter bekommt nur die Stimme aus SEINEM Schluessel -- ein Schluessel
    ///   eines anderen Anbieters (oder eine Fish-Kennung) zaehlt nicht, der Satz liest
    ///   dann in der eigenen Stimme des Anbieters;
    /// * Fish, Piper und alle anderen bekommen nie einen Anbieter-Schluessel als
    ///   Stimme: wer mitten im Vorlesen von Phonon auf Fish wechselt, schickt keine
    ///   fremde Kennung an den Server.
    ///
    /// Alles andere bleibt unveraendert.
    fn translate_voice(engine: &EngineImpl, explicit: Option<&str>) -> Option<String> {
        let explicit = explicit?;
        match engine {
            EngineImpl::Provider(p) => {
                providers::speakers::voice_of_key(p.id(), explicit).map(String::from)
            }
            _ if providers::speakers::is_provider_key(explicit) => None,
            _ => Some(explicit.to_string()),
        }
    }

    /// Die Stimme, mit der ein Satz JETZT gerechnet wird: die genannte
    /// ([`Self::translate_voice`]), sonst die eingestellte Fish-Stimme. Ein
    /// Registry-Anbieter kennt die Fish-Stimme nicht (sie kann von frueher in
    /// `tts_voice` stehen): ohne genannte Stimme spricht er in seiner eigenen.
    fn effective_voice(&self, engine: &EngineImpl, explicit: Option<&str>) -> Option<String> {
        Self::translate_voice(engine, explicit).or_else(|| match engine {
            EngineImpl::Provider(_) => None,
            _ => self.voice.lock().unwrap().clone(),
        })
    }

    /// Der Text, den die Engine bekommt UND aus dem der Cache-Schluessel entsteht.
    /// Nur fuer die Synthese: Anzeige, Satzgrenzen und Satzzaehlung bleiben beim
    /// Originaltext.
    ///
    /// * Engines ohne Stil-Tags (Piper): `[…]`-Tags raus.
    /// * Deutscher Text: gaengige Abkuerzungen ausgeschrieben (siehe
    ///   [`abbreviations`]). Das gilt fuer ALLE Engines -- Fish und Piper buchstabieren
    ///   „ca." ebenso wie Phonon es mit einer Pause liest. Stil-Tags und
    ///   Sprechermarker bleiben dabei unberuehrt.
    fn spoken_text(&self, engine: &EngineImpl, text: &str) -> Result<String, String> {
        self.spoken_text_geschuetzt(engine, text, &Schutz::leer())
    }

    /// Wie [`Self::spoken_text`], mit den eingesetzten Aussprachen eines Assistenten
    /// ([`Schutz`], lva#556): Sie durchlaufen die Tag-Behandlung und die Leerraumglaettung wie
    /// jeder Text (Marken haben Vorrang), bleiben aber aus dem GANZEN Ausschreiben heraus (Datum,
    /// Lexikon, Tabelle, Punktregeln). Der Schutz wird hier verbraucht: Was zurueckkommt, ist der
    /// fertige Engine-Text, und nur an ihm haengt der Cache-Schluessel.
    fn spoken_text_geschuetzt(&self, engine: &EngineImpl, text: &str, schutz: &Schutz) -> Result<String, String> {
        let caps = engine.caps();
        let (text, schutz) = if caps.style_tags {
            (text.to_string(), schutz.clone())
        } else if caps.pace_tags {
            // Phonon: Tempo-Tags bleiben stehen (Adapter macht daraus
            // `duration_delta`), alle anderen Tags fallen weg. Sie gehen damit
            // auch in den Cache-Schluessel ein: langsamer gesprochen ist anderes Audio.
            protocol::strip_tag_spans_keep_pace_mit_schutz(text, schutz)
        } else {
            protocol::strip_tag_spans_mit_schutz(text, schutz)
        };
        // Ein unlesbares Lexikon sperrt die Synthese nicht: es wird ausgelassen und geloggt
        // (ohne Inhalt). Der Fehler erreicht die Oberflaeche ueber `lexikon_auffrischen`.
        let liste = match &*self.lexikon.lock().unwrap() {
            Ok(liste) => liste.clone(),
            Err(_) => {
                log::warn!("Aussprache-Lexikon nicht lesbar: wird für diese Synthese ausgelassen");
                Vec::new()
            }
        };
        let (text, schutz) = lexikon::anwenden(&text, &schutz, &liste);
        Ok(abbreviations::expand_if_german_geschuetzt(&text, &schutz))
    }

    /// Dispatch-Punkt der Synthese: ein Cache-Miss in [`Self::fetch_wav`]
    /// geht durch die übergebene Engine (den Schnappschuss des Aufrufs).
    /// Für Fish ist das der unveränderte HTTP-Pfad
    /// ([`Self::fish_synthesize`]), für Piper der Subprozess.
    async fn engine_synthesize(
        &self,
        engine: &EngineImpl,
        port: u16,
        seed: i64,
        text: &str,
        voice: Option<&str>,
        cancel: Option<&Arc<AtomicBool>>,
    ) -> Result<Vec<u8>, String> {
        let req = engine::SynthesisRequest {
            text,
            voice,
            seed,
            // Tempo bleibt Sache der Wiedergabe — für BEIDE Engines: in die
            // Synthese eingebacken läge es dauerhaft im Satz-Cache und gälte
            // doppelt, weil der Player bereits live skaliert.
            speed: None,
            cancel,
        };
        let work = async {
            match engine {
                EngineImpl::Fish => self.fish_synthesize(port, req).await,
                EngineImpl::Piper(p) => p.synthesize(req).await,
                // Ein Anbieter hört auf das Abbruch-Flag auch mitten im Satz.
                EngineImpl::Provider(p) => p.synthesize_voiced(text, voice, cancel).await,
                #[cfg(test)]
                EngineImpl::Mock(mock) => mock.synthesize(req).await,
            }
        };
        // Fish und Piper kennen kein Flag: der Satz wird beim Abbruch fallen
        // gelassen (HTTP-Anfrage bzw. Subprozess-Future endet sofort).
        match cancel {
            Some(flag) => tokio::select! {
                r = work => r,
                _ = wait_cancelled(flag) => Err(providers::pipeline::CANCELLED_MESSAGE.to_string()),
            },
            None => work.await,
        }
    }

    /// Der BESTEHENDE Fish-Pfad: HTTP-POST an den lokalen Server, Antwort
    /// als WAV validiert. Unverändert aus `fetch_wav` herausgelöst;
    /// [`engine::FishEngine`] delegiert hierher.
    async fn fish_synthesize(
        &self,
        port: u16,
        req: engine::SynthesisRequest<'_>,
    ) -> Result<Vec<u8>, String> {
        let url = format!("{}/v1/tts", protocol::base_url(port));
        let body = protocol::tts_request_body(req.text, req.seed, req.voice);
        let resp = self
            .http
            .post(url)
            .json(&body)
            .timeout(TTS_TIMEOUT)
            .send()
            .await
            .map_err(|e| format!("TTS request failed: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("TTS server answered {}", resp.status()));
        }
        let bytes = resp.bytes().await.map_err(|e| e.to_string())?.to_vec();
        if !protocol::looks_like_wav(&bytes) {
            return Err("TTS response is not a WAV file".into());
        }
        Ok(bytes)
    }

    fn set_phase(&self, phase: TtsPhase, message: Option<String>) {
        {
            let mut slot = self.phase.lock().unwrap();
            if *slot != phase {
                log::info!("tts phase: {:?} -> {:?}", *slot, phase);
            }
            *slot = phase;
        }
        let status = TtsStatus {
            phase,
            owns_server: self.owns_server.load(Ordering::Acquire),
            message,
            server_up: self.server_up(phase),
        };
        if let Some(cb) = self.on_phase_change.lock().unwrap().as_ref() {
            cb(status);
        }
    }

    pub fn phase(&self) -> TtsPhase {
        *self.phase.lock().unwrap()
    }

    pub fn owns_server(&self) -> bool {
        self.owns_server.load(Ordering::Acquire)
    }

    pub fn status(&self) -> TtsStatus {
        let phase = self.phase();
        TtsStatus {
            phase,
            owns_server: self.owns_server(),
            message: None,
            server_up: self.server_up(phase),
        }
    }

    /// Ein Fish-Server laeuft, wenn die Phase aktiv ist UND entweder Fish die
    /// Engine ist oder die App ihn selbst gestartet hat. Bei Piper-Engine und
    /// ohne eigenen Server steht "Bereit" fuer das Vorlesen, nicht fuer Fish.
    fn server_up(&self, phase: TtsPhase) -> bool {
        !matches!(phase, TtsPhase::Stopped | TtsPhase::Error)
            && (self.engine_caps().needs_gpu || self.owns_server())
    }

    fn idle_for_secs(&self) -> u64 {
        self.last_used.lock().unwrap().elapsed().as_secs()
    }

    async fn health_ok(&self, port: u16) -> bool {
        let url = format!("{}/v1/health", protocol::base_url(port));
        matches!(
            self.http.get(url).timeout(Duration::from_secs(4)).send().await,
            Ok(resp) if resp.status().is_success()
        )
    }

    /// Health-basierter Kernpfad: läuft schon ein Server → adoptieren
    /// (owns=false, wird nie gekillt). Spawnen kann nur der Manager, weil der
    /// Pfad aus den Settings kommt.
    pub async fn ensure_server_core(&self) -> Result<(), String> {
        let port = *self.port.lock().unwrap();
        if self.phase() == TtsPhase::Ready && self.health_ok(port).await {
            return Ok(());
        }
        if self.health_ok(port).await {
            // `owns_server` wird hier NICHT mehr auf false gesetzt. Der Wert ist
            // nur an zwei Stellen wahr gemeint: true beim eigenen Spawn, false
            // beim eigenen Stopp. Diese Zeile hat ihn bei JEDER Gesundheits-
            // pruefung auf false gezwungen — also auch fuer einen Server, den
            // die App selbst gestartet hatte. Danach hielt sie ihn fuer fremd,
            // "Server stoppen" war ausgegraut und der Prozess blieb mit seinem
            // VRAM stehen, bis jemand ihn im Taskmanager erschoss. Wer nichts
            // gespawnt hat, hat hier ohnehin schon false stehen.
            //
            // NICHT waehrend eines laufenden Auftrags auf `Ready` stellen:
            // die Phase ist zugleich die Anzeige "spricht gerade", und die
            // Oberflaeche haengt ihren Stopp-Knopf daran. Ein Serverbefund
            // mitten im Vorlesen hat die Anzeige auf "Bereit" zurueckgesetzt —
            // damit war der Knopf ausgegraut und das Vorlesen nicht mehr zu
            // beenden.
            if !matches!(self.phase(), TtsPhase::Speaking | TtsPhase::Starting) {
                self.set_phase(TtsPhase::Ready, None);
            }
            return Ok(());
        }
        Err("no server reachable".into())
    }

    /// Ein Sprechauftrag: alten abbrechen, Text prüfen, WAV holen, abspielen.
    /// Rückgabe: WAV-Bytezahl (für Tests/Telemetrie; Text wird nie geloggt).
    pub async fn speak_core(&self, raw: &str) -> Result<usize, String> {
        let max_chars = *self.max_chars.lock().unwrap();
        let prepared =
            protocol::prepare_text(raw, max_chars).ok_or_else(|| "empty text".to_string())?;
        if prepared.truncated {
            log::warn!("TTS text truncated to {max_chars} chars");
        }
        let texts = protocol::split_sentences(&prepared.text);
        let paragraphs = paragraph_ends(&prepared.text, &texts);
        let sentences = single_voice(texts);
        self.speak_sentence_run_paragraphs(sentences, &paragraphs, 0, None, None, None)
            .await
    }

    /// Gemeinsamer Sprechpfad für Freitext und Hörbuch: Sätze pipelined
    /// sprechen, ab `start_index`, mit optionalem Callback nach jedem
    /// VOLLSTÄNDIG abgespielten Satz (absoluter Index) — die Basis für die
    /// persistente Fortschrittsanzeige.
    pub async fn speak_sentence_run(
        &self,
        sentences: Vec<Utterance>,
        start_index: usize,
        on_playing: Option<OnPlaying>,
        on_played: Option<Arc<dyn Fn(usize) + Send + Sync>>,
    ) -> Result<usize, String> {
        self.speak_sentence_run_paragraphs(sentences, &[], start_index, on_playing, on_played, None)
            .await
    }

    // Nur der tatsächlich abzuspielende Teil entscheidet über den Engine-Start.
    fn playback_cached(&self, sentences: &[Utterance], start: usize) -> bool {
        let max_chars = *self.max_chars.lock().unwrap();
        start < sentences.len() && sentences[start..].iter().all(|(line, speaker)| {
            let Some(part) = protocol::prepare_text(line, max_chars) else {
                return true;
            };
            protocol::split_pauses(&part.text).iter().all(|piece| match piece {
                protocol::SpeechPart::Silence(_) => true,
                protocol::SpeechPart::Speak(text) => match speaker {
                    Some(voice) => self.has_cached_for(text, Some(voice)),
                    None => self.has_cached(text),
                },
            })
        })
    }

    /// Wie [`Self::speak_sentence_run`], mit den Absatzenden der Sätze
    /// ([`paragraph_ends`], gleicher Index wie `sentences`; fehlende Einträge
    /// zählen als „kein Absatzende"): hinter einem Absatzende liegt die längere
    /// Absatzpause des Sprachflusses.
    async fn speak_sentence_run_paragraphs(
        &self,
        sentences: Vec<Utterance>,
        paragraph_ends: &[bool],
        start_index: usize,
        on_playing: Option<OnPlaying>,
        on_played: Option<Arc<dyn Fn(usize) + Send + Sync>>,
        gap: Option<TimelineGap>,
    ) -> Result<usize, String> {
        if sentences.is_empty() {
            return Err("empty text".into());
        }
        // Letzter gewinnt: laufenden Auftrag stornieren, eigenes Flag setzen.
        let my_generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let my_cancel = Arc::new(AtomicBool::new(false));
        {
            let mut slot = self.cancelled.lock().unwrap();
            slot.store(true, Ordering::Release);
            *slot = my_cancel.clone();
        }
        *self.last_used.lock().unwrap() = Instant::now();

        self.set_phase(TtsPhase::Speaking, None);
        // Erst nach dem tatsächlichen Wiedergabestart nachmessen. Ein Sprung,
        // Stopp oder das Ende der Wiedergabe beendet auch die Nebenarbeit.
        let started = Arc::new(tokio::sync::Notify::new());
        let playing: Option<OnPlaying> = match (&gap, &on_playing) {
            (Some(_), Some(cb)) => {
                let (cb, signal) = (cb.clone(), started.clone());
                Some(Arc::new(move |idx, timing, piece| {
                    cb(idx, timing, piece);
                    if idx == start_index && piece == 0 {
                        signal.notify_one();
                    }
                }))
            }
            _ => on_playing.clone(),
        };
        let measure = async {
            let (Some(TimelineGap { from, cache_only }), Some(measured)) = (gap, &on_playing) else {
                return;
            };
            started.notified().await;
            let max_chars = *self.max_chars.lock().unwrap();
            for (idx, (line, speaker)) in sentences.iter().enumerate().take(start_index).skip(from)
            {
                if my_cancel.load(Ordering::Acquire) {
                    break;
                }
                let Some(prepared) = protocol::prepare_text(line, max_chars) else {
                    break;
                };
                let voice = self.utterance_voice(speaker.as_ref());
                let Ok(blobs) = self
                    .prepare_sentence(
                        &protocol::split_pauses(&prepared.text),
                        voice.as_deref(),
                        &my_cancel,
                        paragraph_ends.get(idx).copied().unwrap_or(false),
                        Fetch::Timeline { cache_only },
                    )
                    .await
                else {
                    break;
                };
                let timing = timing::sentence_timing(blobs.iter().map(|(b, _)| b.as_slice()));
                if timing.duration_us == 0 || my_cancel.load(Ordering::Acquire) {
                    break;
                }
                measured(idx, &timing, 0);
                tokio::task::yield_now().await;
            }
        };
        let play = self.fetch_and_play_pipelined(
            &sentences,
            start_index,
            my_cancel.clone(),
            playing,
            on_played,
            paragraph_ends,
        );
        tokio::pin!(play);
        let result = tokio::select! {
            biased;
            result = &mut play => result,
            () = measure => play.await,
        };
        // Nur der jüngste, NICHT stornierte Auftrag darf den Endzustand
        // setzen — nach einem Abbruch gehört die Phase dem Abbrecher
        // (cancel_core → Ready, stop_server → Stopped).
        if self.generation.load(Ordering::Acquire) == my_generation
            && !my_cancel.load(Ordering::Acquire)
        {
            match &result {
                Ok(_) => self.set_phase(TtsPhase::Ready, None),
                Err(e) => self.set_phase(TtsPhase::Error, Some(e.clone())),
            }
            *self.last_used.lock().unwrap() = Instant::now();
        }
        result
    }

    /// WAV vom Server holen, validieren; `play` ist optional, damit der
    /// Selbsttest (Task 8) denselben Pfad ohne Soundkarte messen kann.
    /// `voice = None` heisst "die eingestellte Stimme" — so bleibt der
    /// einstimmige Pfad exakt wie vorher. Ein `Some(..)` uebersteuert sie fuer
    /// genau diesen Satz; das ist die Grundlage des Dialog-Vorlesens.
    async fn fetch_wav(
        &self,
        port: u16,
        seed: i64,
        text: &str,
        voice: Option<&str>,
    ) -> Result<Vec<u8>, String> {
        self.fetch_wav_cancellable(port, seed, text, voice, None)
            .await
    }

    /// Wie [`Self::fetch_wav`], mit dem Abbruch-Flag des laufenden Auftrags:
    /// ein Registry-Anbieter bricht damit auch mitten im Satz ab (Fish und
    /// Piper laufen den Satz wie bisher zu Ende).
    async fn fetch_wav_cancellable(
        &self,
        port: u16,
        seed: i64,
        text: &str,
        voice: Option<&str>,
        cancel: Option<&Arc<AtomicBool>>,
    ) -> Result<Vec<u8>, String> {
        self.fetch_wav_inner(
            port,
            seed,
            text,
            voice,
            cancel,
            Fetch::Cached(Claim::Wait),
            &Schutz::leer(),
        )
        .await
    }

    /// Wie [`Self::fetch_wav_cancellable`] fuer Text, in dem ein Assistent Woerter durch ihre
    /// Aussprache ersetzt hat (lva#556): `schutz` nennt die eingesetzten Stuecke, sie bleiben aus der
    /// Aufbereitung heraus ([`Self::spoken_text_geschuetzt`]). Cache, Engine-Schnappschuss und
    /// Abbruch sind dieselben; der Schluessel haengt allein am fertigen Engine-Text.
    async fn fetch_wav_geschuetzt(
        &self,
        port: u16,
        seed: i64,
        text: &str,
        voice: Option<&str>,
        cancel: Option<&Arc<AtomicBool>>,
        schutz: &Schutz,
    ) -> Result<Vec<u8>, String> {
        self.fetch_wav_inner(
            port,
            seed,
            text,
            voice,
            cancel,
            Fetch::Cached(Claim::Wait),
            schutz,
        )
        .await
    }

    /// Ein Häppchen des Sprachgesprächs ab dem Punkt, an dem die Engine bereit ist: trimmen und
    /// kappen (mit den Schutzbereichen, die dabei mitwandern) und über den Satz-Cache
    /// synthetisieren. Eigene Funktion, weil sie ohne App prüfbar ist (`synthesize_wav` braucht
    /// Einstellungen und Engine-Start).
    async fn wav_fuer_gespraech(
        &self,
        text: &str,
        schutz: &Schutz,
        cancel: Option<&Arc<AtomicBool>>,
    ) -> Result<Vec<u8>, String> {
        let (prepared, schutz) = {
            let max_chars = *self.max_chars.lock().unwrap();
            protocol::prepare_text_mit_schutz(text, max_chars, schutz)
                .ok_or_else(|| "empty text".to_string())?
        };
        let port = *self.port.lock().unwrap();
        let seed = *self.seed.lock().unwrap();
        self.fetch_wav_geschuetzt(port, seed, &prepared.text, None, cancel, &schutz)
            .await
    }

    /// Vorpuffer (lva#150): den Satz in den Cache legen, ohne auf einen
    /// anderen zu warten, der ihn gerade rechnet. `Ok(false)`: uebersprungen.
    async fn fetch_wav_ahead(
        &self,
        port: u16,
        seed: i64,
        text: &str,
        voice: Option<&str>,
        cancel: &Arc<AtomicBool>,
    ) -> Result<bool, String> {
        self.fetch_wav_inner(
            port,
            seed,
            text,
            voice,
            Some(cancel),
            Fetch::Cached(Claim::Skip),
            &Schutz::leer(),
        )
        .await
        .map(|bytes| !bytes.is_empty())
    }

    /// Wie [`Self::fetch_wav_cancellable`], aber OHNE Cache: weder aus dem Speicher- noch aus dem
    /// Plattencache gelesen, und nichts davon geschrieben. Für den Sprachdienst (ADR-0021): was
    /// eine fremde App sprechen lässt, darf weder Treffer für das eigene Vorlesen sein noch als
    /// Datei in `tts_cache` liegen bleiben.
    async fn fetch_wav_uncached(
        &self,
        port: u16,
        seed: i64,
        text: &str,
        voice: Option<&str>,
        cancel: Option<&Arc<AtomicBool>>,
    ) -> Result<Vec<u8>, String> {
        self.fetch_wav_inner(
            port,
            seed,
            text,
            voice,
            cancel,
            Fetch::Uncached,
            &Schutz::leer(),
        )
        .await
    }

    async fn fetch_wav_inner(
        &self,
        port: u16,
        seed: i64,
        text: &str,
        voice: Option<&str>,
        cancel: Option<&Arc<AtomicBool>>,
        fetch: Fetch,
        schutz: &Schutz,
    ) -> Result<Vec<u8>, String> {
        // Laeuft gerade ein Stimmwechsel, erst danach Stimme und Engine lesen:
        // sonst entstuende ein Satz mit der neuen Engine, die noch nicht bereit
        // ist, oder mit einer halb uebernommenen Stimme.
        if !self.pass_voice_switch(cancel).await {
            return Err(providers::pipeline::CANCELLED_MESSAGE.to_string());
        }
        // EIN Engine-Schnappschuss je Aufruf: Cache-Tag und Synthese dieses
        // Satzes stammen garantiert aus derselben Engine — ein
        // Settings-Wechsel währenddessen kann keine Bytes mehr unter
        // fremdem Tag ablegen (TOCTOU-Befund aus dem A3/E1-Review).
        let engine = self.engine_snapshot();
        let voice = self.effective_voice(&engine, voice);
        // Guardrails eines Registry-Anbieters VOR dem Cache: auch schon
        // synthetisiertes Audio eines inzwischen gesperrten Anbieters wird
        // nicht mehr ausgeliefert (Lizenz-Opt-in, Zustimmung, Fernzugriff).
        if let EngineImpl::Provider(p) = &engine {
            p.guard().map_err(String::from)?;
        }
        // Der gesprochene Text, BEVOR der Cache-Schluessel entsteht: ohne Stil-Tags
        // (Piper) fliegen die `[…]`-Tags raus — sonst laese die Engine „calm" vor —,
        // und in deutschem Text sind Abkuerzungen ausgeschrieben („ca." -> „circa").
        // Der Schluessel haengt am AUSGESCHRIEBENEN Text: das Audio haengt an ihm,
        // und schon berechnete Saetze mit „ca." (samt Sprechpause) duerfen den
        // neuen, pausenlosen nicht ueberdecken. Texte ohne Abkuerzung behalten
        // ihren bisherigen Schluessel. Eingesetzte Aussprachen (`schutz`) werden hier
        // verbraucht: der Schluessel entsteht allein aus dem fertigen Engine-Text, und es
        // folgt keine weitere Aufbereitung.
        let text = self.spoken_text_geschuetzt(&engine, text, schutz)?;
        let text = text.as_str();
        // Unveränderter Satz + gleiche Stimme/Seed/Engine → aus dem Cache,
        // ohne Server. Der Cache-Lookup bleibt VOR der Engine: was schon
        // synthetisiert ist, braucht keine Engine — egal welche.
        let engine_tag = engine.cache_tag(voice.as_deref());
        let cache_key = WavCache::key(&engine_tag, text, seed, voice.as_deref());
        let claim = match fetch {
            Fetch::Cached(claim) => claim,
            Fetch::Timeline { .. } => Claim::Wait,
            Fetch::Uncached => {
                return self
                    .engine_synthesize(&engine, port, seed, text, voice.as_deref(), cancel)
                    .await
            }
        };
        // Einmal rechnen (lva#150): rechnet den Satz schon jemand (Vorpuffer oder
        // Wiedergabe), wartet dieser Abruf und trifft danach den Cache.
        // `Skip` (Vorpuffer) liefert dann leere Bytes: nichts zu tun.
        let Some(_claim) = self.claim_sentence(cache_key, claim, cancel).await else {
            if claim == Claim::Wait {
                return Err(providers::pipeline::CANCELLED_MESSAGE.to_string());
            }
            return Ok(Vec::new());
        };
        if let Some(cached) = self.wav_cache.lock().unwrap().get(cache_key) {
            return Ok(cached);
        }
        // Platten-Cache: macht bereits Vorgelesenes offline abspielbar.
        if let Some(path) = self.disk_cache_path(cache_key) {
            if let Ok(bytes) = std::fs::read(&path) {
                if protocol::looks_like_wav(&bytes) {
                    self.wav_cache
                        .lock()
                        .unwrap()
                        .insert(cache_key, bytes.clone());
                    return Ok(bytes);
                }
            }
        }
        if let Fetch::Timeline { cache_only } = fetch {
            if cache_only || matches!(&engine, EngineImpl::Provider(p) if !p.is_local()) {
                return Err("timeline_missing".into());
            }
        }
        // Cache-Miss: durch den Engine-Schnappschuss (Fish: der bisherige
        // HTTP-POST; Piper: ein Subprozess).
        let bytes = self
            .engine_synthesize(&engine, port, seed, text, voice.as_deref(), cancel)
            .await?;
        self.wav_cache
            .lock()
            .unwrap()
            .insert(cache_key, bytes.clone());
        if let Some(path) = self.disk_cache_path(cache_key) {
            if let Err(e) = std::fs::write(&path, &bytes) {
                log::warn!("could not persist tts cache file: {e}");
            }
        }
        Ok(bytes)
    }

    /// Den Satz `key` fuer die eigene Berechnung belegen. `Claim::Wait` wartet,
    /// bis ein anderer fertig ist; `Claim::Skip` gibt dann `None` zurueck.
    async fn claim_sentence(
        &self,
        key: u64,
        mode: Claim,
        cancel: Option<&Arc<AtomicBool>>,
    ) -> Option<InflightClaim<'_>> {
        let slot = {
            let mut map = self.inflight.lock().unwrap();
            Arc::clone(
                map.entry(key)
                    .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
            )
        };
        let guard = match mode {
            // Abbrechbar: ein Export, der auf den Vorpuffer wartet, haengt
            // nach seinem Abbruch nicht bis zu dessen Ende.
            Claim::Wait => match cancel {
                Some(flag) => tokio::select! {
                    guard = Arc::clone(&slot).lock_owned() => guard,
                    _ = wait_cancelled(flag) => return None,
                },
                None => Arc::clone(&slot).lock_owned().await,
            },
            Claim::Skip => Arc::clone(&slot).try_lock_owned().ok()?,
        };
        Some(InflightClaim {
            map: &self.inflight,
            key,
            slot,
            guard: Some(guard),
        })
    }

    /// Wiedergabefaktor für einen synthetisierten Satz.
    ///
    /// Zwei Stufen. Der Pegel der *Stimme* ist der gleitende Mittelwert aller
    /// bisher gehörten Sätze dieser Stimme — nicht die Messung des ersten:
    /// ein kurzer Einstiegssatz misst leicht daneben, und dieser Fehler
    /// bliebe sonst für die ganze Sitzung stehen. Darauf kommt die Korrektur
    /// des *Satzes*, gedämpft auf ±3 dB um den Stimmenpegel — so wird jeder
    /// Satz auf den Zielpegel gezogen, ohne dass Betonung glattgebügelt wird
    /// oder die Lautheit zwischen zwei Sätzen hörbar pumpt.
    fn playback_gain(&self, voice: Option<&str>, wav: &[u8]) -> f32 {
        let normalize = self.normalize.load(Ordering::Acquire);
        let key = self.voice_key(voice);
        // Dritte Stufe, unabhaengig von den beiden anderen: der dauerhafte
        // Regler dieser Stimme (`meta.json` → `sound.gain_db`). Er gilt auch
        // OHNE Normalisierung — er ist eine Eigenschaft der Stimme, keine
        // Messung.
        let voice_gain = self
            .voice_sounds
            .lock()
            .unwrap()
            .get(&key)
            .map(registry::VoiceSound::gain_factor)
            .unwrap_or(1.0);
        if !normalize && (voice_gain - 1.0).abs() <= f32::EPSILON {
            return 1.0;
        }
        let Some((mono, rate, peak)) = decode_wav(wav) else {
            return 1.0;
        };
        let normalized = if normalize {
            let sentence = loudness::gain_to_target(&mono, rate, peak);

            // Gemittelt wird in dB, nicht im Faktor: Lautheit ist logarithmisch,
            // der arithmetische Mittelwert zweier Faktoren träfe die Mitte nicht.
            let base = {
                let mut gains = self.voice_gains.lock().unwrap();
                let mixed = match gains.get(&key) {
                    Some(&previous) => {
                        let db = |g: f32| 20.0 * g.max(1e-6).log10();
                        10f32.powf((db(previous) * 0.75 + db(sentence) * 0.25) / 20.0)
                    }
                    None => sentence,
                };
                gains.insert(key, mixed);
                mixed
            };

            let limit = 10f32.powf(SENTENCE_TRIM_DB / 20.0);
            sentence.clamp(base / limit, base * limit)
        } else {
            1.0
        };
        let corrected = normalized * voice_gain;
        if peak <= f32::EPSILON {
            // Stille: die Messung sagt nichts, der Dauerregler schon.
            return voice_gain;
        }
        // Die Spitze hat immer das letzte Wort: die Dämpfung oben und der
        // Dauerregler duerfen den Faktor über die Aussteuerungsgrenze gehoben
        // haben.
        corrected.min(loudness::PEAK_CEILING / peak)
    }

    /// Schluessel einer Stimme fuer die pro-Stimme-Tabellen (`voice_gains`,
    /// `voice_sounds`). „Die eingestellte Stimme" muss denselben Schluessel
    /// ergeben wie ihr expliziter Name — sonst bekaeme dieselbe Stimme zwei
    /// Eintraege.
    fn voice_key(&self, voice: Option<&str>) -> String {
        let engine = self.engine_snapshot();
        self.effective_voice(&engine, voice).unwrap_or_default()
    }

    /// Dauerhafter Tempofaktor dieser Stimme (1,0 = unveraendert). Er tritt
    /// NEBEN den Nutzerregler, nicht an seine Stelle: der Nutzerregler bleibt
    /// im Player live wirksam (`PlaybackControls`), dieser Faktor steckt in
    /// der Abtastrate des Satzes (siehe [`scale_wav_rate`]) — beides
    /// zusammen ergibt das gehoerte Tempo, multiplikativ.
    fn voice_speed(&self, voice: Option<&str>) -> f32 {
        self.voice_sounds
            .lock()
            .unwrap()
            .get(&self.voice_key(voice))
            .map(registry::VoiceSound::speed_factor)
            .unwrap_or(1.0)
    }

    /// Stimm-Epoche erhoehen: Stimme oder Engine haben gewechselt (die Einstellungen
    /// sind schon uebernommen). Die laufende Satz-Pipeline wird geweckt und
    /// berechnet bereits vorab synthetisierte Folgesaetze der alten Stimme mit der
    /// neuen neu -- der Satz, der gerade spielt, wird zu Ende gespielt.
    pub(crate) fn mark_voice_changed(&self) {
        self.voice_epoch.send_modify(|epoch| *epoch += 1);
    }

    /// Aktuelle Stimm-Epoche (siehe [`Self::mark_voice_changed`]).
    pub(crate) fn voice_epoch(&self) -> u64 {
        *self.voice_epoch.borrow()
    }

    /// Den Stimmwechsel gegen alle sperren, die gerade synthetisieren wollen:
    /// solange der Rueckgabewert lebt, warten [`Self::fetch_wav_cancellable`]-Aufrufe.
    /// Der Wechsel nimmt sie fuer die ganze Uebernahme (Einstellungen lesen, Engine
    /// bereitmachen, [`Self::mark_voice_changed`]).
    pub(crate) async fn lock_voice_switch(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.voice_switch.lock().await
    }

    /// An einem laufenden Stimmwechsel vorbeikommen: im Normalfall ohne Warten
    /// und ohne `await`, sonst bis er fertig ist. `false`: waehrenddessen
    /// abgebrochen (Stopp, Pause, neuer Auftrag) -- niemand wartet hier ueber den
    /// Abbruch hinaus.
    async fn pass_voice_switch(&self, cancel: Option<&Arc<AtomicBool>>) -> bool {
        if self.voice_switch.try_lock().is_ok() {
            return true;
        }
        match cancel {
            None => {
                drop(self.voice_switch.lock().await);
                true
            }
            Some(flag) => {
                tokio::select! {
                    biased;
                    guard = self.voice_switch.lock() => {
                        drop(guard);
                        true
                    }
                    _ = wait_cancelled(flag) => false,
                }
            }
        }
    }

    /// Die Stimme, mit der ein Satz mit dem Sprecher `speaker` JETZT gelesen
    /// wird. Eine Engine ohne Stimmwechsel oder eine feste Stimme im Stimmenfeld
    /// liest alles in der eingestellten Stimme (`None`); sonst gilt der Sprecher
    /// des Skripts. Wird je Satz neu entschieden, damit ein Wechsel mitten im
    /// Vorlesen auch die Saetze erfasst, die noch kommen.
    fn utterance_voice(&self, speaker: Option<&String>) -> Option<String> {
        let fixed = self.fixed_voice.load(Ordering::Acquire);
        if speaker_markers_apply(self.engine_caps().voice_switching, fixed) {
            speaker.cloned()
        } else {
            None
        }
    }

    /// Womit ein Satz mit der Stimme `voice` JETZT synthetisiert wuerde: alles, was
    /// ausser dem Text in den Cache-Schluessel eingeht (Engine-Tag, Seed, aufgeloeste
    /// Stimme). Zwei gleiche Werte heissen: dasselbe Audio.
    fn synth_identity(&self, voice: Option<&str>) -> SynthIdentity {
        let engine = self.engine_snapshot();
        let voice = self.effective_voice(&engine, voice);
        SynthIdentity {
            engine_tag: engine.cache_tag(voice.as_deref()),
            seed: *self.seed.lock().unwrap(),
            voice,
        }
    }

    /// Gehoert Audio, das mit `identity` berechnet wurde, noch zur aktuellen
    /// Stimme? Zwei Wechsel hintereinander mit demselben Ergebnis (der
    /// Einstellungsbefehl und `tts_voice_changed`) werfen damit nichts weg.
    fn voice_unchanged(&self, identity: &SynthIdentity, speaker: Option<&String>) -> bool {
        let voice = self.utterance_voice(speaker);
        self.synth_identity(voice.as_deref()) == *identity
    }

    /// Alle Stuecke eines Satzes synthetisieren und fuer die Wiedergabe
    /// aufbereiten: (Bytes, Pegelfaktor) je Stueck, Pausen als Stille dazwischen.
    /// Port und Seed werden je Stueck frisch gelesen -- ein neuer Seed gilt damit
    /// schon fuer den naechsten Satz.
    async fn prepare_sentence(
        &self,
        parts: &[protocol::SpeechPart],
        voice: Option<&str>,
        cancelled: &Arc<AtomicBool>,
        paragraph_end: bool,
        fetch: Fetch,
    ) -> Result<Vec<(Vec<u8>, f32)>, String> {
        let flow = *self.flow.lock().unwrap();
        let mut blobs: Vec<(Vec<u8>, f32)> = Vec::new();
        let mut pending_silence_ms = 0u32;
        let mut last_rate: Option<u32> = None;
        for part in parts {
            match part {
                protocol::SpeechPart::Silence(ms) => pending_silence_ms += ms,
                protocol::SpeechPart::Speak(text) => {
                    let port = *self.port.lock().unwrap();
                    let seed = *self.seed.lock().unwrap();
                    // Der naechste Satz wird geholt, WAEHREND der vorige noch
                    // spielt (siehe `previous_playback` in der Pipeline) —
                    // deshalb faellt ein Stimmwechsel nicht als Pause auf,
                    // solange der Server die Referenz im Speicher haelt
                    // (`use_memory_cache`).
                    let bytes = self
                        .fetch_wav_inner(
                            port,
                            seed,
                            text,
                            voice,
                            Some(cancelled),
                            fetch,
                            &Schutz::leer(),
                        )
                        .await?;
                    let rate = wav_sample_rate(&bytes).unwrap_or(44_100);
                    last_rate = Some(rate);
                    // Eine Pause VOR dem ersten gesprochenen Stueck wartet, bis
                    // die Abtastrate des Nachbarstuecks bekannt ist.
                    if pending_silence_ms > 0 {
                        blobs.push((silence_wav(pending_silence_ms, rate), 1.0));
                        pending_silence_ms = 0;
                    }
                    // Aufbereitung vor der Wiedergabe: Raender entschaerfen
                    // (immer) und Klangbearbeitung (wenn eingeschaltet). Sie
                    // laeuft, waehrend der vorige Satz noch spielt, faellt also
                    // nicht als Wartezeit auf.
                    let strength = *self.enhance.lock().unwrap();
                    let bytes = prepare_sentence_audio(bytes, strength, flow);
                    // Stimmen gleich laut: der Pegelausgleich dieses Satzes steht
                    // fest, der Nutzerregler skaliert ihn live.
                    let gain = self.playback_gain(voice, &bytes);
                    // Dauerhaftes Tempo dieser Stimme. NACH der Pegelmessung,
                    // damit die Lautheit bei der echten Abtastrate gemessen wird.
                    let bytes = scale_wav_rate(bytes, self.voice_speed(voice));
                    blobs.push((bytes, gain));
                }
            }
        }
        // Absatzende: zur Satzpause kommt Stille dazu, bis die Absatzpause
        // erreicht ist (Sprachfluss, #318).
        if paragraph_end {
            pending_silence_ms += paragraph_extra_ms(flow);
        }
        // Pause am Satzende: Rate des letzten Stuecks, sonst die uebliche.
        if pending_silence_ms > 0 {
            blobs.push((
                silence_wav(pending_silence_ms, last_rate.unwrap_or(44_100)),
                1.0,
            ));
        }
        Ok(blobs)
    }

    /// Satz-Pipeline: Satz N wird abgespielt, während Satz N+1 bereits beim
    /// Server liegt. Die gefühlte Latenz ist damit die Synthese des ersten
    /// Satzes; bei RTF < 1 (compile) bleibt die Wiedergabe lückenlos.
    /// `on_played` feuert nach jedem vollständig abgespielten Satz mit dessen
    /// absolutem Index — bei Abbruch mitten im Satz feuert es NICHT (der Satz
    /// wird beim Fortsetzen erneut gehört, wie bei einem Hörbuch üblich).
    ///
    /// ## Stimmwechsel mitten im Vorlesen
    ///
    /// Die Stimme wird je Satz entschieden, nicht je Lauf. Ein Wechsel
    /// ([`Self::mark_voice_changed`]) startet KEINE neue Sitzung: der Satz, der
    /// spielt, läuft zu Ende, und ab dem nächsten liest die neue Stimme. Dafür
    /// hält die Pipeline zu jedem vorab berechneten Satz fest, womit er berechnet
    /// wurde ([`SynthIdentity`]), und prüft das
    ///
    /// * wenn die Epoche sich ändert, während der Folgesatz noch berechnet wird
    ///   (die Berechnung wird fallengelassen und mit der neuen Stimme neu
    ///   gestartet, sofort);
    /// * wenn die Epoche sich ändert, während der fertige Folgesatz auf das Ende
    ///   des laufenden wartet (er wird verworfen und neu berechnet, der laufende
    ///   Satz spielt derweil weiter);
    /// * unmittelbar vor dem Abspielen noch einmal, auch ohne Benachrichtigung.
    ///
    /// In der Pipeline liegt nie mehr als ein Satz voraus; verworfenes Audio
    /// belegt keinen Speicher über den Satz hinaus. Der Player selbst (der
    /// Audio-Thread) wird nicht angefasst.
    ///
    /// ## Vorpuffer (lva#150)
    ///
    /// Daneben rechnet [`Self::warm_ahead`] die nächsten
    /// [`LOOKAHEAD_SENTENCES`] Sätze in den Cache. Die Pipeline trifft sie dann
    /// dort; rechnet der Vorpuffer einen Satz gerade, wartet sie auf ihn statt
    /// ihn ein zweites Mal anzufordern ([`Claim`]). Der Vorpuffer beginnt erst,
    /// wenn der erste Satz da ist — der Einstieg wird nicht langsamer.
    async fn fetch_and_play_pipelined(
        &self,
        sentences: &[Utterance],
        start_index: usize,
        cancelled: Arc<AtomicBool>,
        on_playing: Option<OnPlaying>,
        on_played: Option<Arc<dyn Fn(usize) + Send + Sync>>,
        paragraph_ends: &[bool],
    ) -> Result<usize, String> {
        let (ready, ready_rx) = tokio::sync::watch::channel(usize::MAX);
        let play = self.play_pipelined(
            sentences,
            start_index,
            cancelled.clone(),
            on_playing,
            on_played,
            ready,
            paragraph_ends,
        );
        let warm = self.warm_ahead(sentences, &cancelled, ready_rx);
        tokio::pin!(play);
        tokio::pin!(warm);
        // Endet die Wiedergabe (fertig, Abbruch, Fehler), faellt der Vorpuffer
        // mitsamt laufender Anfrage weg — sonst stuende das Ende um einen Satz
        // Rechenzeit spaeter fest.
        let mut warm_done = false;
        loop {
            tokio::select! {
                biased;
                result = &mut play => return result,
                () = &mut warm, if !warm_done => warm_done = true,
            }
        }
    }

    /// Vorpuffer: rechnet die Saetze hinter dem zuletzt bereitgestellten
    /// (`ready`) voraus, hoechstens `lookahead` weit, in Lesereihenfolge.
    /// Fehler bleiben hier stumm — die Pipeline trifft denselben Satz und meldet
    /// sie dort, wo sie hingehoeren.
    async fn warm_ahead(
        &self,
        sentences: &[Utterance],
        cancelled: &Arc<AtomicBool>,
        mut ready: tokio::sync::watch::Receiver<usize>,
    ) {
        let lookahead = self.lookahead.load(Ordering::Acquire);
        // Netz-Anbieter (oft je Anfrage abgerechnet, mit Ratenlimit) bekommen
        // keinen Vorpuffer: nach einem Stopp waeren sonst Saetze bezahlt, die
        // niemand hoert, und zwei parallele Anfragen koennen ein 429 ausloesen.
        // Lokale Anbieter wie Phonon (je Auftrag ein eigener Kindprozess) puffern
        // wie Fish und Piper drei Saetze voraus: sonst reisst ein langer Satz
        // beim Vorlesen eine Luecke.
        let remote_provider =
            matches!(self.engine_snapshot(), EngineImpl::Provider(ref p) if !p.is_local());
        if lookahead == 0 || remote_provider {
            return;
        }
        let max_chars = *self.max_chars.lock().unwrap();
        let mut epoch = self.voice_epoch.subscribe();
        let mut seen = *epoch.borrow_and_update();
        let mut next = 0usize;
        loop {
            if cancelled.load(Ordering::Acquire) {
                return;
            }
            // Neue Stimme: was voraus lag, gilt nicht mehr — ab dem naechsten
            // Satz neu puffern.
            let now = *epoch.borrow_and_update();
            if now != seen {
                seen = now;
                next = 0;
            }
            let current = *ready.borrow_and_update();
            let window = (current != usize::MAX).then(|| current + 1..=current + lookahead);
            match window {
                Some(window)
                    if next.max(*window.start()) <= *window.end()
                        && next.max(*window.start()) < sentences.len() =>
                {
                    next = next.max(*window.start());
                }
                _ => {
                    // Noch kein Satz da, Puffer voll oder Textende erreicht: auf
                    // den naechsten Satz oder eine neue Stimme warten (nach einem
                    // Wechsel puffert er neu).
                    tokio::select! {
                        changed = ready.changed() => if changed.is_err() {
                            return;
                        },
                        _ = epoch.changed() => {}
                    }
                    continue;
                }
            }
            let (sentence, speaker) = &sentences[next];
            if let Some(prepared) = protocol::prepare_text(sentence, max_chars) {
                for part in protocol::split_pauses(&prepared.text) {
                    let protocol::SpeechPart::Speak(text) = part else {
                        continue;
                    };
                    if cancelled.load(Ordering::Acquire) || ready.has_changed().is_err() {
                        return;
                    }
                    let voice = self.utterance_voice(speaker.as_ref());
                    let port = *self.port.lock().unwrap();
                    let seed = *self.seed.lock().unwrap();
                    // Ein Stimmwechsel verwirft die laufende Anfrage sofort: sie
                    // belegte sonst Server und GPU, waehrend die Wiedergabe den
                    // ersten Satz mit der neuen Stimme braucht. Ein Fehler kostet
                    // nur diesen Satz; die Wiedergabe meldet ihn selbst.
                    tokio::select! {
                        _ = self.fetch_wav_ahead(port, seed, &text, voice.as_deref(), cancelled) => {}
                        _ = epoch.changed() => break,
                    }
                }
            }
            next += 1;
        }
    }

    /// Die eigentliche Satz-Pipeline (siehe [`Self::fetch_and_play_pipelined`]).
    /// `ready` meldet dem Vorpuffer jeden Satz, der zum Abspielen bereitliegt.
    async fn play_pipelined(
        &self,
        sentences: &[Utterance],
        start_index: usize,
        cancelled: Arc<AtomicBool>,
        on_playing: Option<OnPlaying>,
        on_played: Option<Arc<dyn Fn(usize) + Send + Sync>>,
        ready: tokio::sync::watch::Sender<usize>,
        paragraph_ends: &[bool],
    ) -> Result<usize, String> {
        let max_chars = *self.max_chars.lock().unwrap();
        // Der Index wird erst nach dem LETZTEN Stück eines Satzes gemeldet —
        // ein Satz kann seit den mechanischen Pausen aus mehreren Stücken
        // bestehen (Sprache, Stille, Sprache), gehört wurde er aber erst,
        // wenn alle durch sind.
        let mut previous_playback: Option<(
            Option<usize>,
            tauri::async_runtime::JoinHandle<Result<(), String>>,
        )> = None;
        let mut total_bytes = 0usize;
        let mut failure: Option<String> = None;
        let mut epoch = self.voice_epoch.subscribe();

        let notify = |idx: usize, was_cancelled: bool| {
            if was_cancelled {
                return;
            }
            if let Some(cb) = on_played.as_ref() {
                cb(idx);
            }
        };
        let notify_opt = |idx: Option<usize>, was_cancelled: bool| {
            if let Some(idx) = idx {
                notify(idx, was_cancelled);
            }
        };

        'sentences: for (offset, (sentence, speaker)) in
            sentences.iter().enumerate().skip(start_index)
        {
            if cancelled.load(Ordering::Acquire) {
                break;
            }
            let paragraph_end = paragraph_ends.get(offset).copied().unwrap_or(false);
            // Einzelne Sätze absichern (leere überspringen, Monster kappen).
            let Some(prepared) = protocol::prepare_text(sentence, max_chars) else {
                notify(offset, cancelled.load(Ordering::Acquire));
                continue;
            };
            // Pausen-Tags werden HIER herausgeloest, vor `fetch_wav`: was der
            // Server nie zu sehen bekommt, kann er auch nicht vorlesen.
            // Stille erzeugen wir selbst — verlaesslich, in jeder Sprache.
            let parts = protocol::split_pauses(&prepared.text);

            // Abspielstuecke dieses Satzes: (Bytes, Pegelfaktor). Jede Runde
            // rechnet den Satz mit der Stimme, die JETZT gilt; ein Wechsel
            // schickt uns zurueck an den Anfang der Runde.
            let blobs = 'ready: loop {
                // ZUERST als gesehen markieren, DANN die Stimme lesen: ein Wechsel
                // dazwischen weckt uns (harmlos, wenn er schon in `identity` steckt),
                // statt unbemerkt zu bleiben.
                epoch.borrow_and_update();
                let voice = self.utterance_voice(speaker.as_ref());
                let identity = self.synth_identity(voice.as_deref());

                // 1. Satz berechnen, solange er noch zur Stimme passt.
                let computed = {
                    let work = self.prepare_sentence(
                        &parts,
                        voice.as_deref(),
                        &cancelled,
                        paragraph_end,
                        Fetch::Cached(Claim::Wait),
                    );
                    tokio::pin!(work);
                    loop {
                        tokio::select! {
                            biased;
                            result = &mut work => break result,
                            _ = epoch.changed() => {
                                if self.voice_unchanged(&identity, speaker.as_ref()) {
                                    continue;
                                }
                                // Neue Stimme: die Berechnung faellt weg, die neue
                                // beginnt sofort.
                                continue 'ready;
                            }
                            _ = wait_cancelled(&cancelled) => {
                                break Err(providers::pipeline::CANCELLED_MESSAGE.to_string());
                            }
                        }
                    }
                };
                let blobs = match computed {
                    Ok(blobs) => blobs,
                    // Ein Abbruch mitten in der Synthese (Anbieter) ist kein
                    // Fehler des Vorlesens.
                    Err(_) if cancelled.load(Ordering::Acquire) => break 'sentences,
                    Err(e) => {
                        failure = Some(e);
                        break 'sentences;
                    }
                };

                // 2. Auf den vorigen Satz warten. Wechselt die Stimme in dieser
                // Zeit, ist der fertige Satz veraltet: er wird verworfen und mit
                // der neuen Stimme neu berechnet, waehrend der vorige weiterspielt.
                if let Some((done_idx, mut handle)) = previous_playback.take() {
                    let joined = loop {
                        tokio::select! {
                            biased;
                            result = &mut handle => break Some(result),
                            _ = epoch.changed() => {
                                if self.voice_unchanged(&identity, speaker.as_ref()) {
                                    continue;
                                }
                                break None;
                            }
                        }
                    };
                    match joined {
                        None => {
                            previous_playback = Some((done_idx, handle));
                            continue 'ready;
                        }
                        Some(Ok(Ok(()))) => {
                            notify_opt(done_idx, cancelled.load(Ordering::Acquire));
                        }
                        Some(Ok(Err(e))) => {
                            failure = Some(e);
                            break 'sentences;
                        }
                        Some(Err(e)) => {
                            failure = Some(e.to_string());
                            break 'sentences;
                        }
                    }
                }

                // 3. Unmittelbar vor dem Abspielen: gehoert das Audio noch zur
                // aktuellen Stimme? (Faengt auch einen Wechsel ab, dessen
                // Benachrichtigung gerade erst eintrifft.)
                if !self.voice_unchanged(&identity, speaker.as_ref()) {
                    continue 'ready;
                }
                break blobs;
            };
            // Vorpuffer weiterschieben: dieser Satz liegt bereit.
            ready.send_replace(offset);

            if blobs.is_empty() {
                notify(offset, cancelled.load(Ordering::Acquire));
                continue;
            }
            let last_blob = blobs.len() - 1;
            // Dauer des ganzen Satzes (samt Pausen) und wann darin gesprochen
            // wird, bei normalem Tempo: die Oberfläche rechnet daraus die
            // Stelle, die gerade zu hören ist -- Wort, Zeit und Umblättern.
            // Nur aus `on_playing` gebraucht; ohne Zuhörer kein Dekodieren.
            let sentence_timing = on_playing.as_ref().map(|_| {
                Arc::new(timing::sentence_timing(
                    blobs.iter().map(|(b, _)| b.as_slice()),
                ))
            });
            for (blob_index, (bytes, gain)) in blobs.into_iter().enumerate() {
                total_bytes += bytes.len();
                // Vorheriges Stueck zu Ende spielen lassen (Reihenfolge!).
                if let Some((done_idx, handle)) = previous_playback.take() {
                    match handle.await {
                        Ok(Ok(())) => {
                            notify_opt(done_idx, cancelled.load(Ordering::Acquire));
                        }
                        Ok(Err(e)) => {
                            failure = Some(e);
                            break;
                        }
                        Err(e) => {
                            failure = Some(e.to_string());
                            break;
                        }
                    }
                }
                if cancelled.load(Ordering::Acquire) {
                    break;
                }
                // Live-Anzeige: dieses Stück beginnt jetzt zu spielen. Gemeldet
                // wird erst, wenn der Ausgabestrom offen ist und das Audio
                // anliegt -- das Öffnen dauert je Gerät unterschiedlich lang
                // (Bluetooth deutlich länger), und die Uhr der Oberfläche
                // läuft ab dieser Meldung.
                // Jedes Stück meldet seinen echten Start: zwischen zwei Stücken
                // liegen Warten, Öffnen und Strecken, die in der reinen
                // Audiodauer fehlen. Das Abbruch-Flag dieses Laufs ist seine
                // Generation: ein überholter Lauf (Stopp, Sprung, neue
                // Sitzung) meldet nichts mehr, auch wenn das Öffnen erst
                // danach fertig wird.
                let started: Option<Box<dyn FnOnce() + Send>> =
                    match (on_playing.as_ref(), sentence_timing.as_ref()) {
                        (Some(cb), Some(timing)) => {
                            let (cb, timing) = (Arc::clone(cb), Arc::clone(timing));
                            let run = cancelled.clone();
                            Some(Box::new(move || {
                                if !run.load(Ordering::Acquire) {
                                    cb(offset, &timing, blob_index);
                                }
                            }))
                        }
                        _ => None,
                    };
                let player = self.player.clone();
                let device = self.output_device.lock().unwrap().clone();
                let controls = Arc::clone(&self.controls);
                let cancel_flag = cancelled.clone();
                previous_playback = Some((
                    (blob_index == last_blob).then_some(offset),
                    tauri::async_runtime::spawn_blocking(move || match started {
                        Some(started) => {
                            player.play_notify(bytes, device, gain, controls, cancel_flag, started)
                        }
                        None => player.play(bytes, device, gain, controls, cancel_flag),
                    }),
                ));
            }
            if failure.is_some() {
                break;
            }
        }
        if let Some((done_idx, handle)) = previous_playback {
            match handle.await {
                Ok(Ok(())) => {
                    notify_opt(done_idx, cancelled.load(Ordering::Acquire));
                }
                Ok(Err(e)) => {
                    failure.get_or_insert(e);
                }
                Err(e) => {
                    failure.get_or_insert(e.to_string());
                }
            }
        }
        match failure {
            Some(e) => Err(e),
            None => Ok(total_bytes),
        }
    }

    pub fn cancel_core(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.cancelled
            .lock()
            .unwrap()
            .store(true, Ordering::Release);
        // Der stornierte Auftrag darf die Phase nicht mehr anfassen (Guard) —
        // also stellt der Abbrecher selbst den Ruhezustand wieder her. Ohne
        // das bleibt die UI auf „Spricht" hängen und der Idle-Stopp greift nie.
        if self.phase() == TtsPhase::Speaking {
            self.set_phase(TtsPhase::Ready, None);
        }
        *self.last_used.lock().unwrap() = Instant::now();
    }

    #[cfg(test)]
    pub fn for_test(port: u16) -> Self {
        let core = Self::new(Arc::new(player::CountingPlayer(std::sync::Mutex::new(0))));
        *core.port.lock().unwrap() = port;
        core
    }
}

/// Tauri-seitiger Manager: besitzt ggf. den Serverprozess und verdrahtet
/// Settings, Events und den Idle-Watchdog.
pub struct TtsManager {
    core: Arc<TtsCore>,
    lexikon_kontext: Mutex<lexikon::LexikonKontext>,
    lexikon_epoche: Mutex<lexikon::epoche::EpochenSchloss>,
    app: tauri::AppHandle,
    child: Mutex<Option<Child>>,
    /// Job-Objekt des Kindprozesses (RAM-/CPU-Deckel); lebt genau so lange
    /// wie `child` und nimmt beim Drop den ganzen Prozessbaum mit.
    child_guard: Mutex<Option<crate::process_guard::ProcessGuard>>,
    /// Letzte Referenzaufnahme (16 kHz mono), wartet zwischen Stopp und
    /// Speichern auf Namen + bestätigtes Transkript.
    pending_reference: Mutex<Option<Vec<f32>>>,
    /// Geöffnetes Hörbuch/Dokument (Sätze + Identität); die Position lebt im
    /// persistenten Fortschritts-Store.
    reading: Mutex<Option<ReadingSession>>,
    /// Letzter Freitext-Sprechauftrag (Sätze + Position) — Basis für
    /// Pause/Weiter im Vorlesen-Feld, bewusst nicht persistiert.
    speak_session: Mutex<Option<SpeakSession>>,
    live_speech: live::LiveSpeech,
    /// Abbruch-Flag des laufenden Datei-Exports. EIGENES Flag, nicht das der
    /// Wiedergabe: sonst würde ein Klick auf Stopp im Player den Export
    /// abwürgen (und umgekehrt) — zwei Vorgänge, zwei Schalter.
    export_cancel: Mutex<Arc<AtomicBool>>,
    /// Abbruch-Flag der Vorab-Erzeugung (eigenes Flag, wie beim Export).
    prewarm_cancel: Mutex<Arc<AtomicBool>>,
    /// Abbruch-Flag des Anlaufs fuer den naechsten Buchteil (lva#150).
    prefetch_cancel: Mutex<Arc<AtomicBool>>,
    /// Registry der Sprachausgabe-Anbieter (Goal tts-provider, P3a).
    provider_host: providers::setup::ProviderHost,
    /// Probestimme der Anbieter (streamt; siehe `providers::preview`).
    provider_preview: providers::preview::PreviewService,
    /// Die Sprecher des aktiven Anbieters, zuletzt gelesen. Das Zerlegen des Textes
    /// (`utterances`) ist synchron, die Stimmenliste des Anbieters nicht: sie wird
    /// vorher (`ensure_provider_roster`) gelesen und hier gehalten.
    provider_roster: Mutex<Option<providers::speakers::RosterCache>>,
    /// Der laufende (oder zuletzt beendete) Übersetzungsauftrag. Er läuft
    /// im Hintergrund und hängt nicht am Aufrufer.
    /// Start, gezielter Abbruch und Auskunft werden unter dieser Sperre
    /// entschieden (lva#1256); die Startabsichten liegen in [`feld`].
    translate_job: Mutex<Option<TranslateJobHandle>>,
}

/// Ein Übersetzungsauftrag: Stand für die Oberfläche und der Kanal, über den
/// jeder Wartende das Ende erfährt.
struct TranslateJobHandle {
    tracker: Arc<crate::translator::JobTracker>,
    done: tokio::sync::watch::Receiver<Option<Result<String, String>>>,
}

struct TimelineGap {
    from: usize,
    cache_only: bool,
}

struct SpeakSession {
    /// Buch und Seite beim Start, auch nach Pause oder Seitenwechsel.
    book_page: Option<(String, String)>,
    timing: timing::BookTiming,
    /// Satz samt Stimme — sonst spraeche ein "Fortsetzen" den Rest eines
    /// Dialogs mit der falschen Stimme weiter.
    sentences: Vec<Utterance>,
    /// Absatzende je Satz ([`paragraph_ends`]); gleicher Index wie `sentences`.
    paragraph_ends: Vec<bool>,
    position: usize,
}

struct ReadingSession {
    key: String,
    title: String,
    sentences: Vec<String>,
    /// Absatzende je Satz ([`paragraph_ends`]).
    paragraph_ends: Vec<bool>,
}

/// Fortschritt eines Dokuments — Persistenz-Eintrag und Event-Payload.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct ReadingInfo {
    /// Absoluter Dateipfad = stabile Identität des Dokuments.
    pub key: String,
    pub title: String,
    /// Nächster zu spielender Satz (0-basiert) = Anzahl fertig gehörter Sätze.
    pub position: u32,
    pub total: u32,
    pub finished: bool,
    pub playing: bool,
}

const READING_STORE: &str = "reading_progress.json";

/// Obergrenze des Platten-Caches; darüber fliegen die ältesten Dateien.
const DISK_CACHE_LIMIT_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Die aussagekraeftigsten Zeilen aus dem Startprotokoll des Servers.
///
/// Der Kindprozess schrieb seine Ausgabe bisher nach `Stdio::null()`. Faellt
/// er beim Start um, sah der Nutzer nur "exit code: 3" — die Erklaerung stand
/// derweil in einem Traceback, den niemand je zu Gesicht bekam. Beobachtet am
/// 21.08.2026: hinter Code 3 steckte eine durch einen Bluescheck zerstoerte
/// Datei im Compile-Cache von PyTorch, sichtbar nur im Traceback.
///
/// Gesucht wird die letzte Zeile, die wie eine Fehlerursache aussieht
/// (Exception-Zeilen tragen sie in Python am Ende), sonst die letzte nicht
/// leere Zeile. Bewusst wenige Zeichen: das gehoert in eine Fehlermeldung,
/// nicht in ein Protokollfenster — der vollstaendige Text steht in der Datei.
pub fn startup_error_summary(log: &str) -> Option<String> {
    const MARKERS: [&str; 6] = [
        "Error",
        "error:",
        "Exception",
        "raised",
        "failed",
        "Traceback",
    ];
    let lines: Vec<&str> = log
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    let picked = lines
        .iter()
        .rev()
        // Die Zeile mit dem Ursachenwort, aber nicht die Rahmenzeilen des
        // Tracebacks selbst ("Traceback (most recent call last):", "File ...").
        .find(|l| {
            MARKERS.iter().any(|m| l.contains(m))
                && !l.starts_with("File \"")
                && !l.starts_with("Traceback")
        })
        .or_else(|| lines.last())?;
    let mut summary: String = picked.chars().take(300).collect();
    if picked.chars().count() > 300 {
        summary.push('…');
    }
    Some(summary)
}

/// Ein `Write + Seek`-Ziel im Speicher, dessen Inhalt den WavWriter überlebt.
///
/// `hound::WavWriter::finalize()` verbraucht sich selbst und gibt seinen
/// Writer nicht zurück — für den MP3-Export brauchen wir die fertigen
/// WAV-Bytes aber danach noch. Daher die geteilte Hülle.
#[derive(Clone, Default)]
struct SharedWavBuffer(Arc<Mutex<std::io::Cursor<Vec<u8>>>>);

impl SharedWavBuffer {
    /// Die fertigen WAV-Bytes herausnehmen.
    fn take(&self) -> Vec<u8> {
        std::mem::take(self.0.lock().unwrap().get_mut())
    }
}

impl std::io::Write for SharedWavBuffer {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.lock().unwrap().flush()
    }
}

impl std::io::Seek for SharedWavBuffer {
    fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
        self.0.lock().unwrap().seek(pos)
    }
}

/// Wohin der zusammengesetzte Ton läuft: direkt in die Datei (WAV) oder in
/// den Speicher, um am Ende einmal kodiert zu werden (MP3).
enum ExportSink {
    File(hound::WavWriter<std::io::BufWriter<std::fs::File>>),
    Memory(hound::WavWriter<SharedWavBuffer>),
}

fn export_timing(
    marks: Vec<(String, Option<String>, usize, usize)>,
    rate: u64,
) -> (Vec<String>, Vec<[u64; 2]>) {
    marks
        .into_iter()
        .map(|(line, _, start, end)| {
            (line, [start, end].map(|n| n as u64 * 1_000_000 / rate))
        })
        .unzip()
}

impl ExportSink {
    /// Liefert den ersten Sample-Index nach der vorangestellten Pause.
    fn write_piece(
        &mut self,
        reader: &mut hound::WavReader<impl std::io::Read>,
        gain: f32,
        silence_ms: u32,
        written: &mut usize,
    ) -> Result<usize, String> {
        let spec = reader.spec();
        let count = silence_sample_count(silence_ms, spec.sample_rate, spec.channels);
        for _ in 0..count {
            self.write_sample(0).map_err(|e| e.to_string())?;
        }
        *written += count;
        let start = *written;
        for sample in reader.samples::<i16>() {
            let sample = sample.map_err(|e| format!("Teilstück beschädigt: {e}"))?;
            let sample = if gain == 1.0 {
                sample
            } else {
                (sample as f32 * gain).clamp(i16::MIN as f32, i16::MAX as f32) as i16
            };
            self.write_sample(sample).map_err(|e| e.to_string())?;
            *written += 1;
        }
        Ok(start)
    }

    fn write_sample(&mut self, sample: i16) -> Result<(), hound::Error> {
        match self {
            ExportSink::File(w) => w.write_sample(sample),
            ExportSink::Memory(w) => w.write_sample(sample),
        }
    }

    fn finalize(self) -> Result<(), hound::Error> {
        match self {
            ExportSink::File(w) => w.finalize(),
            ExportSink::Memory(w) => w.finalize(),
        }
    }
}

/// WAV-Blob zu Mono-Downmix, Abtastrate und Spitzenwert.
///
/// `None` bei allem, was `hound` nicht lesen kann — die Wiedergabe läuft dann
/// ungeregelt weiter, statt am Pegelmessen zu scheitern.
fn decode_wav(bytes: &[u8]) -> Option<(Vec<f32>, u32, f32)> {
    let mut reader = hound::WavReader::new(std::io::Cursor::new(bytes)).ok()?;
    let spec = reader.spec();
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>().ok()?,
        hound::SampleFormat::Int => {
            let scale = (1i64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| v as f32 / scale))
                .collect::<Result<_, _>>()
                .ok()?
        }
    };
    let peak = loudness::peak(&samples);
    let channels = spec.channels.max(1) as usize;
    let mono = if channels == 1 {
        samples
    } else {
        samples
            .chunks(channels)
            .map(|frame| frame.iter().sum::<f32>() / channels as f32)
            .collect()
    };
    Some((mono, spec.sample_rate, peak))
}

/// Einen synthetisierten Satz für die Ausgabe aufbereiten.
///
/// Zwei Dinge, und nur das zweite ist optional:
///
/// 1. **Ränder entschärfen — immer.** Jeder Satz ist ein eigenes Tonstück.
///    Beginnt es bei einem Wert ungleich null, ist das für den Lautsprecher
///    ein Sprung, und ein Sprung knackt. Das gehört nicht hinter einen
///    Schalter: niemand schaltet eine Verbesserung ab, um ein Knacken zu
///    bekommen.
/// 2. **Klangbearbeitung — wenn eingeschaltet.**
///
/// Lässt sich der Blob nicht lesen, kommt er unverändert zurück. Eine
/// Aufbereitung ist es nicht wert, an ihr zu scheitern.
fn prepare_sentence_audio(
    bytes: Vec<u8>,
    strength: Option<enhance::Strength>,
    flow: flow::SpeechFlow,
) -> Vec<u8> {
    let trim = enhance::EdgeTrim {
        lead_ms: flow::SpeechFlow::LEAD_MS,
        tail_ms: flow.tail_ms(),
        inner_ms: Some(flow.comma_ms()),
    };
    let Ok(reader) = hound::WavReader::new(std::io::Cursor::new(bytes.as_slice())) else {
        return bytes;
    };
    let spec = reader.spec();
    let channels = spec.channels.max(1) as usize;
    // Mehrkanaliges bleibt der Klangbearbeitung fern — die Kette ist für eine
    // Sprachspur gebaut und auch nur dafür geprüft —, bekommt aber die
    // Randbehandlung, denn Knacken hat mit der Kanalzahl nichts zu tun.
    if channels > 1 {
        let Some(mut interleaved) = decode_interleaved(&bytes) else {
            return bytes;
        };
        enhance::trim_edge_silence(&mut interleaved, channels, spec.sample_rate, trim);
        enhance::soften_edges(&mut interleaved, channels, spec.sample_rate);
        return write_wav_interleaved(&interleaved, spec).unwrap_or(bytes);
    }
    let Some((mut samples, rate, _)) = decode_wav(&bytes) else {
        return bytes;
    };
    if let Some(strength) = strength {
        enhance::process(&mut samples, rate, strength);
    }
    enhance::trim_edge_silence(&mut samples, 1, rate, trim);
    enhance::soften_edges(&mut samples, 1, rate);
    write_wav_pcm16(&samples, spec).unwrap_or(bytes)
}

/// Tempo eines WAV-Blobs aendern, indem die ANGEGEBENE Abtastrate skaliert
/// wird — dieselbe Mechanik, die auch der Nutzerregler benutzt (rodios
/// `set_speed` resampelt ebenfalls und zieht die Tonhoehe mit).
///
/// Warum am Kopf und nicht ueber [`dsp::resample_stretch`]: hier geht kein
/// einziges Sample durch eine Interpolation, das Ergebnis ist verlustfrei und
/// exakt multiplikativ zum Nutzerregler. Beruehrt werden nur `sample_rate` und
/// `byte_rate` des `fmt `-Chunks; alles andere bleibt Byte fuer Byte stehen.
///
/// Faktor 1,0, ein nicht endlicher Faktor oder ein Blob, der kein RIFF/WAVE
/// mit lesbarem `fmt `-Chunk ist, geben den Blob unveraendert zurueck: eine
/// nicht anwendbare Klangeinstellung darf nie Tonausfall bedeuten.
fn scale_wav_rate(bytes: Vec<u8>, factor: f32) -> Vec<u8> {
    if !factor.is_finite() || (factor - 1.0).abs() <= f32::EPSILON {
        return bytes;
    }
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return bytes;
    }
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let mut pos = 12;
    while pos + 8 <= bytes.len() {
        let size = word(pos + 4) as usize;
        let data = pos + 8;
        if &bytes[pos..pos + 4] == b"fmt " && size >= 16 && data + 16 <= bytes.len() {
            let scaled = |value: u32| {
                let v = (value as f64 * factor as f64).round();
                (v >= 1.0 && v <= u32::MAX as f64).then_some(v as u32)
            };
            let (Some(rate), Some(byte_rate)) = (scaled(word(data + 4)), scaled(word(data + 8)))
            else {
                return bytes;
            };
            let mut out = bytes;
            out[data + 4..data + 8].copy_from_slice(&rate.to_le_bytes());
            out[data + 8..data + 12].copy_from_slice(&byte_rate.to_le_bytes());
            return out;
        }
        // Chunks sind auf gerade Laengen aufgefuellt (RIFF-Regel).
        pos = data + size + (size & 1);
    }
    bytes
}

/// WAV-Blob als Interleave lesen, ohne Downmix.
fn decode_interleaved(bytes: &[u8]) -> Option<Vec<f32>> {
    let mut reader = hound::WavReader::new(std::io::Cursor::new(bytes)).ok()?;
    let spec = reader.spec();
    match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>().ok(),
        hound::SampleFormat::Int => {
            let scale = (1i64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| v as f32 / scale))
                .collect::<Result<_, _>>()
                .ok()
        }
    }
}

/// Interleave als 16-bit-PCM-WAV schreiben, Kanalzahl bleibt erhalten.
fn write_wav_interleaved(samples: &[f32], spec: hound::WavSpec) -> Option<Vec<u8>> {
    let out_spec = hound::WavSpec {
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
        ..spec
    };
    let mut out = std::io::Cursor::new(Vec::new());
    {
        let mut writer = hound::WavWriter::new(&mut out, out_spec).ok()?;
        for &s in samples {
            writer
                .write_sample((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)
                .ok()?;
        }
        writer.finalize().ok()?;
    }
    Some(out.into_inner())
}

/// WAV-Blob durch die Klangbearbeitung schicken und neu schreiben.
///
/// `None`, wenn der Blob nicht lesbar ist — der Aufrufer behaelt dann das
/// Original. Eine Klangverbesserung ist es nicht wert, an ihr zu scheitern.
fn enhance_wav_bytes(bytes: &[u8], strength: enhance::Strength) -> Option<Vec<u8>> {
    let reader = hound::WavReader::new(std::io::Cursor::new(bytes)).ok()?;
    let spec = reader.spec();
    let channels = spec.channels.max(1) as usize;
    let (mut mono, rate, _) = decode_wav(bytes)?;
    // Bearbeitet wird der Downmix; bei Mono ist das die Spur selbst. Fuer
    // mehrkanalige Referenzen waere eine getrennte Bearbeitung je Kanal
    // richtiger, aber Sprache ist praktisch immer mono aufgenommen, und ein
    // Downmix ist ehrlicher als eine Kanalbehandlung, die niemand geprueft hat.
    if channels > 1 {
        return None;
    }
    enhance::process(&mut mono, rate, strength);
    write_wav_pcm16(&mono, spec)
}

/// f32-Mono als 16-bit-PCM-WAV in den Speicher schreiben.
fn write_wav_pcm16(samples: &[f32], spec: hound::WavSpec) -> Option<Vec<u8>> {
    let out_spec = hound::WavSpec {
        channels: 1,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
        ..spec
    };
    let mut out = std::io::Cursor::new(Vec::new());
    {
        let mut writer = hound::WavWriter::new(&mut out, out_spec).ok()?;
        for &s in samples {
            writer
                .write_sample((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)
                .ok()?;
        }
        writer.finalize().ok()?;
    }
    Some(out.into_inner())
}

/// WAV-Blob auf `loudness::TARGET_LUFS` gezogen neu schreiben (16-bit PCM).
///
/// `None`, wenn der Blob nicht lesbar ist oder ohnehin schon passt — der
/// Aufrufer behält dann das Original, statt am Pegeln zu scheitern.
fn normalize_wav_bytes(bytes: &[u8]) -> Option<Vec<u8>> {
    let (mono, rate, peak) = decode_wav(bytes)?;
    let gain = loudness::gain_to_target(&mono, rate, peak);
    if (gain - 1.0).abs() < 0.01 {
        return None;
    }
    let reader = hound::WavReader::new(std::io::Cursor::new(bytes)).ok()?;
    let spec = reader.spec();
    let out_spec = hound::WavSpec {
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
        ..spec
    };
    // Kanäle bleiben, wie sie sind: gemessen wurde über den Downmix, der
    // Faktor gilt für alle Kanäle gleichermaßen.
    let mut out = std::io::Cursor::new(Vec::new());
    {
        let mut writer = hound::WavWriter::new(&mut out, out_spec).ok()?;
        let mut reader = hound::WavReader::new(std::io::Cursor::new(bytes)).ok()?;
        let scale = (1i64 << (spec.bits_per_sample - 1)) as f32;
        match spec.sample_format {
            hound::SampleFormat::Float => {
                for sample in reader.samples::<f32>() {
                    let v = (sample.ok()? * gain).clamp(-1.0, 1.0) * i16::MAX as f32;
                    writer.write_sample(v as i16).ok()?;
                }
            }
            hound::SampleFormat::Int => {
                for sample in reader.samples::<i32>() {
                    let v = (sample.ok()? as f32 / scale * gain).clamp(-1.0, 1.0) * i16::MAX as f32;
                    writer.write_sample(v as i16).ok()?;
                }
            }
        }
        writer.finalize().ok()?;
    }
    Some(out.into_inner())
}

/// Mono-f32 zurueck in ein 16-Bit-PCM-WAV. Gegenstueck zu `decode_wav`.
fn encode_wav_mono(samples: &[f32], rate: u32) -> Vec<u8> {
    let data_len = samples.len() * 2;
    let mut out = Vec::with_capacity(44 + data_len);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((36 + data_len) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_len as u32).to_le_bytes());
    for s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32_767.0) as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// Wie viele Samples `ms` Millisekunden Stille belegen — interleaved über
/// alle Kanäle, also genau so viele Werte, wie in den Writer geschrieben
/// werden müssen. Eigene Funktion, weil das die ganze Rechnung hinter einer
/// Pause ist und sie ohne Soundkarte prüfbar bleiben soll.
fn silence_sample_count(ms: u32, sample_rate: u32, channels: u16) -> usize {
    let per_channel = sample_rate as u64 * ms as u64 / 1000;
    per_channel as usize * channels.max(1) as usize
}

/// Für jeden Satz: endet mit ihm ein Absatz (rein)?
///
/// `sentences` sind Teilstücke von `text` (aus `split_sentences` bzw.
/// `split_speaker_segments`); der Rohtext zwischen dem Ende eines Satzes und
/// dem Anfang des nächsten entscheidet:
/// - Leerzeile: immer Absatzende.
/// - Einzelner Umbruch: Absatzende, denn Dokumente (docx, Markdown, EPUB,
///   einfache Textdateien) trennen Absätze oft so. Ausnahme Hardwrap-Text (fast
///   alle Zeilen ähnlich lang, wie in PDF-Auszügen): dort zählt der Umbruch nur
///   hinter einer deutlich kürzeren Zeile, sonst stockte jede Zeile.
///
/// Der letzte Satz endet nie einen Absatz (dahinter folgt nichts).
pub fn paragraph_ends(text: &str, sentences: &[String]) -> Vec<bool> {
    let spans = protocol::locate_sentences(text, sentences);
    let chars: Vec<char> = text.chars().collect();
    let wrap = hard_wrap_width(text);
    (0..sentences.len())
        .map(|i| {
            let Some(next) = spans.get(i + 1) else {
                return false;
            };
            let end = spans[i].1;
            let Some(gap) = chars.get(end..next.0.max(end)) else {
                return false;
            };
            let newlines = gap.iter().filter(|&&c| c == '\n').count();
            if newlines >= 2 {
                return true;
            }
            if newlines == 0 {
                return false;
            }
            match wrap {
                None => true,
                Some(width) => {
                    // Länge der Zeile, die mit diesem Satz endet.
                    let line_start = chars[..end]
                        .iter()
                        .rposition(|&c| c == '\n')
                        .map_or(0, |p| p + 1);
                    (end - line_start) * 4 < width * 3
                }
            }
        })
        .collect()
}

/// Zeilenbreite eines Hardwrap-Textes, sonst `None`: mindestens vier Zeilen,
/// die längsten (90. Perzentil) höchstens 120 Zeichen, und mindestens die Hälfte
/// der Zeilen reicht bis auf 80 % dieser Breite.
fn hard_wrap_width(text: &str) -> Option<usize> {
    let mut lengths: Vec<usize> = text
        .lines()
        .map(|l| l.trim_end().chars().count())
        .filter(|&n| n > 0)
        .collect();
    if lengths.len() < 4 {
        return None;
    }
    lengths.sort_unstable();
    let width = lengths[(lengths.len() * 9 / 10).min(lengths.len() - 1)];
    let full = lengths.iter().filter(|&&n| n * 5 >= width * 4).count();
    (width <= 120 && full * 2 >= lengths.len()).then_some(width)
}

/// [`paragraph_ends`] für Utterances (Satztext ohne Stimme).
fn utterance_paragraph_ends(text: &str, sentences: &[Utterance]) -> Vec<bool> {
    let texts: Vec<String> = sentences.iter().map(|(t, _)| t.clone()).collect();
    paragraph_ends(text, &texts)
}

/// Stille, die zur Satzpause kommt, damit am Absatzende die Absatzpause steht.
fn paragraph_extra_ms(flow: flow::SpeechFlow) -> u32 {
    (flow.paragraph_ms() - flow.sentence_ms()).max(0.0).round() as u32
}

/// Ein Mono-WAV aus Stille — die Pause fürs Abspielen, mit der Abtastrate des
/// Nachbarstücks, damit sie sich nahtlos einfügt.
fn silence_wav(ms: u32, sample_rate: u32) -> Vec<u8> {
    let samples = vec![0.0f32; silence_sample_count(ms, sample_rate, 1)];
    encode_wav_mono(&samples, sample_rate)
}

/// Callback, sobald ein Stück eines Satzes hörbar zu spielen beginnt
/// (Ausgabestrom offen, Audio übergeben): Satzindex, Zeitangaben des Satzes
/// und Nummer des Stücks. Stück 0 ist der Satzbeginn; jedes weitere Stück
/// (nach einem Pausen-Tag, der Absatzpause) öffnet den Strom neu, und seine
/// tatsächliche Startzeit setzt die Uhr der Oberfläche nach.
pub type OnPlaying = Arc<dyn Fn(usize, &timing::SentenceTiming, usize) + Send + Sync>;

/// Das Ereignis zu [`OnPlaying`]: Stück 0 → `tts-current-sentence` (Satz,
/// Dauer, Sprechzeit), jedes weitere → `tts-sentence-piece` mit der Stelle im
/// Satz (ms bei Tempo 1), an der es beginnt.
fn emit_sentence_piece(
    app: &tauri::AppHandle,
    context: &str,
    idx: usize,
    timing: &timing::SentenceTiming,
    piece: usize,
    text: impl FnOnce() -> String,
) {
    use tauri::Emitter;
    let _ = if piece == 0 {
        app.emit(
            "tts-current-sentence",
            serde_json::json!({
                "context": context,
                "index": idx as u32,
                "duration_ms": timing.duration_ms,
                "speech_ms": timing.speech_ms,
                "pieces_ms": timing.pieces_ms,
                "text": text(),
            }),
        )
    } else {
        app.emit(
            "tts-sentence-piece",
            serde_json::json!({
                "context": context,
                "index": idx as u32,
                "offset_ms": timing.pieces_ms.get(piece).copied().unwrap_or(0),
            }),
        )
    };
}

/// Spieldauer eines WAV-Blobs in ms, ohne ihn zu dekodieren (0, wenn unlesbar).
fn wav_duration_ms(bytes: &[u8]) -> u32 {
    hound::WavReader::new(std::io::Cursor::new(bytes))
        .ok()
        .map(|r| {
            let rate = r.spec().sample_rate.max(1) as u64;
            (u64::from(r.duration()) * 1000 / rate).min(u64::from(u32::MAX)) as u32
        })
        .unwrap_or(0)
}

/// Abtastrate eines WAV-Blobs, ohne ihn zu dekodieren.
fn wav_sample_rate(bytes: &[u8]) -> Option<u32> {
    hound::WavReader::new(std::io::Cursor::new(bytes))
        .ok()
        .map(|reader| reader.spec().sample_rate)
}

/// Den Tiefe-Regler auf WAV-Bytes anwenden: dekodieren, strecken, wieder als
/// WAV kodieren. `factor <= 1.0` gibt die Bytes unveraendert zurueck, damit
/// der Normalfall keine Rechenzeit und keine Requantisierung kostet.
fn apply_depth(wav: &[u8], factor: f32) -> Option<Vec<u8>> {
    if !(factor > 1.0) {
        return Some(wav.to_vec());
    }
    let (mono, rate, _peak) = decode_wav(wav)?;
    let stretched = dsp::resample_stretch(&mono, factor);
    Some(encode_wav_mono(&stretched, rate))
}

/// Obergrenze fuer eine Referenzaufnahme in Sekunden.
///
/// Zero-Shot-Klonen zieht seine Stimmidentitaet aus wenigen Sekunden; 10 bis
/// 30 Sekunden sind der brauchbare Bereich. Laenger hilft nicht, sondern
/// schadet: mehr Material heisst mehr Raumhall, mehr Atmer, mehr
/// Pegelschwankung — und jede Sekunde davon geht in die Referenz ein.
const MAX_REFERENCE_SEC: f32 = 30.0;

/// Eine WAV auf `start_sec..end_sec` zuschneiden (Mono, 16 Bit).
///
/// `0.0/0.0` — allgemeiner: jedes Ende, das nicht hinter dem Start liegt —
/// bedeutet "die ganze Datei". Der Zuschnitt wird in JEDEM Fall auf
/// `MAX_REFERENCE_SEC` ab `start_sec` begrenzt, auch bei der ganzen Datei:
/// eine Fuenf-Minuten-Aufnahme als Referenz waere sonst der stille Weg zu
/// einer schlechteren Stimme.
///
/// `None`, wenn sich der Blob nicht lesen laesst.
fn trim_wav_bytes(bytes: &[u8], start_sec: f32, end_sec: f32) -> Option<Vec<u8>> {
    let (mono, rate, _peak) = decode_wav(bytes)?;
    let rate_f = rate.max(1) as f32;
    let start = ((start_sec.max(0.0) * rate_f) as usize).min(mono.len());
    let end = if end_sec > start_sec {
        ((end_sec * rate_f) as usize).clamp(start, mono.len())
    } else {
        mono.len()
    };
    let max_len = (MAX_REFERENCE_SEC * rate_f) as usize;
    let end = end.min(start.saturating_add(max_len));
    Some(encode_wav_mono(&mono[start..end], rate))
}

/// Marker, dass die Hörproben im Verzeichnis mit Pegelausgleich entstanden.
const DEMOS_NORMALIZED_MARKER: &str = ".loudness-v2";

/// Einmalig alle Hörproben löschen, die noch ohne Pegelausgleich entstanden
/// sind. Sie werden beim nächsten Anhören neu erzeugt — das kostet einmal
/// wenige Sekunden GPU-Zeit und ist der einzige Weg, sie loszuwerden, ohne
/// ihnen anzusehen, wie sie entstanden sind.
fn discard_stale_demos(dir: &std::path::Path) {
    if dir.join(DEMOS_NORMALIZED_MARKER).exists() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut removed = 0usize;
    for path in entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "wav"))
    {
        if std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    if let Err(e) = std::fs::write(dir.join(DEMOS_NORMALIZED_MARKER), b"") {
        log::warn!("could not mark demo dir: {e}");
        return;
    }
    if removed > 0 {
        log::info!("{removed} Hörprobe(n) ohne Pegelausgleich verworfen");
    }
}

fn prune_disk_cache(dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::path::PathBuf, std::time::SystemTime, u64)> = entries
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            Some((e.path(), meta.modified().ok()?, meta.len()))
        })
        .collect();
    let total: u64 = files.iter().map(|(_, _, len)| len).sum();
    if total <= DISK_CACHE_LIMIT_BYTES {
        return;
    }
    files.sort_by_key(|(_, modified, _)| *modified);
    let mut remaining = total;
    for (path, _, len) in files {
        if remaining <= DISK_CACHE_LIMIT_BYTES {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            remaining -= len;
        }
    }
    log::info!("tts cache pruned to {} MB", remaining / (1024 * 1024));
}

/// Binding-Id des Referenzaufnahme-Flows im AudioRecordingManager.
const REFERENCE_BINDING: &str = "voice_reference";
/// Binding-Id des Übersetzungsaufnahme-Flows.
const TRANSLATE_BINDING: &str = "translate_input";
/// Binding-Id des Stimmwechsler-Flows.
const VOICECHANGE_BINDING: &str = "voicechange_input";

/// Binding-Id des Diktats fuer das Vorlesefeld.
const DICTATE_BINDING: &str = "dictate_input";

/// Sendet die Ereignisse der Übersetzung an die Oberfläche:
/// `tts-translate-start`, `tts-translate-chunk` (je fertigem Abschnitt, in
/// Index-Reihenfolge) und `tts-transform-progress` (sofort bei jedem fertigen
/// Abschnitt) — und hält nebenbei den Auftragszustand aktuell.
struct TranslateEmitter {
    app: tauri::AppHandle,
    tracker: Arc<crate::translator::JobTracker>,
}

impl crate::translator::TranslateObserver for TranslateEmitter {
    fn started(&self, info: &crate::translator::StartInfo) {
        use tauri::Emitter;
        self.tracker.started(info);
        let job = self.tracker.snapshot();
        let _ = self.app.emit(
            "tts-translate-start",
            serde_json::json!({
                "auftrag": job.job_id,
                "tickets": job.tickets,
                "total": info.total,
                "chapters": info.chapters,
                "totalChars": info.total_chars,
            }),
        );
    }

    fn chunk(&self, info: &crate::translator::ChunkInfo) {
        use tauri::Emitter;
        self.tracker.chunk(info);
        let job = self.tracker.snapshot();
        let _ = self.app.emit(
            "tts-translate-chunk",
            serde_json::json!({
                "auftrag": job.job_id,
                "tickets": job.tickets,
                "index": info.index,
                "total": info.total,
                "chapter": info.chapter,
                "chapters": info.chapters,
                "chapterTitle": info.chapter_title,
                "text": info.text,
                "cached": info.cached,
            }),
        );
    }

    fn progress(&self, info: &crate::translator::ProgressInfo) {
        use tauri::Emitter;
        self.tracker.progress(info);
        let workers: Vec<_> = info
            .workers
            .iter()
            .map(|&(done, total)| serde_json::json!({ "done": done, "total": total }))
            .collect();
        let job = self.tracker.snapshot();
        let _ = self.app.emit(
            "tts-transform-progress",
            serde_json::json!({
                "kind": "translation",
                "auftrag": job.job_id,
                "tickets": job.tickets,
                "done": info.done,
                "total": info.total,
                "chapter": info.chapter,
                "chapters": info.chapters,
                "chapterTitle": info.chapter_title,
                "doneChars": info.done_chars,
                "totalChars": info.total_chars,
                "workers": workers,
            }),
        );
    }
}

/// Basisordner der Übersetzungs-Ablage.
fn translation_base(app: &tauri::AppHandle) -> Option<std::path::PathBuf> {
    use tauri::Manager;
    crate::portable::data_dir()
        .cloned()
        .or_else(|| app.path().app_local_data_dir().ok())
}

/// Schlüssel einer Übersetzung: Streuwert aus Text und Sprache. Ändert sich
/// das Original, zeigt er woandershin, und die alte Übersetzung wird nie
/// fälschlich ausgeliefert.
fn translation_key(text: &str, target_lang: &str) -> String {
    key_mit_fassung(text, target_lang, "v3-nur-maschinell")
}

/// Schlüssel der Fassung v2 (bis lva#1249). In diese Dateien schrieb die App auch
/// Korrekturen des Nutzers, ohne Seite. Sie bleiben erhalten und werden nie gelöscht.
/// Führt eine Seite die Sprache schon als übersetzt, übernimmt sie
/// [`fruehere_uebernehmen`] als deren Korrektur; sonst bietet sie
/// [`TtsManager::earlier_translation`] nur auf Nachfrage an.
fn earlier_key(text: &str, target_lang: &str) -> String {
    key_mit_fassung(text, target_lang, "v2-geschuetzte-marken")
}

fn key_mit_fassung(text: &str, target_lang: &str, fassung: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    target_lang.hash(&mut hasher);
    // Fassung der Uebersetzung: seit v2 bleiben Sprechermarken und Tags stehen,
    // seit v3 liegen hier nur noch maschinelle Übersetzungen.
    fassung.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// Schlüssel einer vom Nutzer korrigierten Übersetzung: an die Seite gebunden (lva#1242).
/// Zwei Seiten mit gleichem Original teilen die maschinelle Übersetzung, nie eine Korrektur.
fn correction_key(page_id: &str, text: &str, target_lang: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    "korrektur-v1".hash(&mut hasher);
    page_id.hash(&mut hasher);
    format!(
        "k{:016x}-{}",
        hasher.finish(),
        translation_key(text, target_lang)
    )
}

/// Ganztext-Übersetzung ablegen (am Buch hinterlegt; `tts_cached_translation`
/// findet sie).
fn write_translation(app: &tauri::AppHandle, key: &str, translation: &str) -> Result<(), String> {
    let base = translation_base(app).ok_or("Ablage für Übersetzungen nicht verfügbar")?;
    translation_ablegen(&base.join("translations"), key, translation).map_err(|e| {
        log::warn!("could not cache translation: {e}");
        "Übersetzung konnte nicht gespeichert werden".to_string()
    })
}

/// Eine Übersetzung unter `dir/<key>.txt` ablegen. Liegt dort schon eine Datei, die sich
/// nicht lesen lässt, bleibt sie stehen (lva#1252): Sie kann eine Korrektur des Nutzers
/// sein, und die Oberfläche hat nach dem Lesefehler nur neu übersetzt, weil sie nichts sah.
/// Geprüft wird so streng wie beim Nachschlagen (`read_to_string`): kein gültiger Text
/// zählt als unlesbar. Geschrieben wird über eine Zwischendatei, nie gekürzt.
fn translation_ablegen(dir: &std::path::Path, key: &str, translation: &str) -> Result<(), String> {
    let pfad = dir.join(format!("{key}.txt"));
    match std::fs::read_to_string(&pfad) {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(format!(
                "vorhandene Übersetzung nicht lesbar, bleibt stehen: {e}"
            ))
        }
    }
    crate::library_layout::schreibe_atomar(&pfad, translation.as_bytes())
}

/// Eine abgelegte Übersetzung lesen (lva#1249): fehlt die Datei oder ist sie leer,
/// `Ok(None)`; jeder andere Lesefehler ist ein Fehler, nie „nicht vorhanden“.
fn lies_uebersetzung(pfad: &std::path::Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(pfad) {
        Ok(s) if s.is_empty() => Ok(None),
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => {
            log::warn!("translation unreadable: {e}");
            Err(format!("Übersetzung nicht lesbar: {e}"))
        }
    }
}

/// Was `tts_translate` ohne neue Rechnung liefert (lva#1256): die Korrektur dieser
/// Seite, sonst die maschinelle Fassung. Sonst würde neu gerechnet und das Ergebnis
/// gleich von der Korrektur verdeckt. Eine leere Korrektur ist kein Treffer; wer
/// ausdrücklich neu übersetzt, will das Ergebnis sehen, darum wird sie entfernt.
/// Nicht Lesbares ist kein Treffer (es bleibt stehen, siehe `translation_ablegen`).
fn uebersetzung_fuer_start(
    dir: &std::path::Path,
    page_id: Option<&str>,
    text: &str,
    target_lang: &str,
) -> Option<String> {
    let text = text.trim();
    if let Some(p) = page_id.filter(|p| !p.trim().is_empty()) {
        let ziel = feld::Ziel {
            seite: Some(p),
            text,
            lang: target_lang,
        };
        match feld::KERN.korrektur(dir, &ziel) {
            Ok(Some(korrektur)) if !korrektur.is_empty() => return Some(korrektur),
            Ok(Some(_)) => {
                if let Err(e) = feld::KERN.entferne_leere(dir, &ziel) {
                    log::warn!("empty correction not removed: {e}");
                }
            }
            _ => {}
        }
    }
    lies_uebersetzung(&dir.join(format!("{}.txt", translation_key(text, target_lang))))
        .ok()
        .flatten()
}

/// Übersetzung in `dir` für diese Seite: zuerst deren Korrektur, sonst die maschinelle.
/// Ist eine der Dateien da, aber nicht lesbar, ist das ein Fehler (lva#1249).
fn uebersetzung_nachschlagen(
    dir: &std::path::Path,
    page_id: Option<&str>,
    text: &str,
    target_lang: &str,
) -> Result<Option<String>, String> {
    let text = text.trim();
    if let Some(p) = page_id.filter(|p| !p.trim().is_empty()) {
        let ziel = feld::Ziel {
            seite: Some(p),
            text,
            lang: target_lang,
        };
        // Eine leere Korrektur ist eine Korrektur (lva#1256): der Nutzer hat das Feld
        // geleert. Sie darf beim Nachladen nicht zur maschinellen Fassung zurückfallen.
        match feld::KERN.korrektur(dir, &ziel) {
            Ok(Some(korrektur)) => return Ok(Some(korrektur)),
            Ok(None) => {}
            Err(e) => {
                log::warn!("translation unreadable: {e}");
                return Err(e);
            }
        }
    }
    lies_uebersetzung(&dir.join(format!("{}.txt", translation_key(text, target_lang))))
}

/// Frühere Übersetzung (Fassung v2) zum Anbieten (lva#1249). Hat die Seite schon eine
/// eigene Korrektur, gibt es kein Angebot; eine maschinelle Fassung (v3) verdeckt es nicht,
/// sonst bliebe die alte Korrektur einer Seite unauffindbar, sobald irgendeine Seite
/// dasselbe Original neu übersetzt.
fn fruehere_angebot(
    dir: &std::path::Path,
    page_id: Option<&str>,
    text: &str,
    target_lang: &str,
) -> Option<String> {
    let mut texte = vec![text, text.trim()];
    texte.dedup();
    let lies = |name: String| {
        std::fs::read_to_string(dir.join(format!("{name}.txt")))
            .ok()
            .filter(|s| !s.is_empty())
    };
    let eigene = page_id.filter(|p| !p.trim().is_empty()).is_some_and(|p| {
        texte
            .iter()
            // Auch eine leere eigene Korrektur schließt das Angebot aus (lva#1256).
            .any(|t| {
                let ziel = feld::Ziel {
                    seite: Some(p),
                    text: t,
                    lang: target_lang,
                };
                !matches!(feld::KERN.korrektur(dir, &ziel), Ok(None))
            })
    });
    if eigene {
        return None;
    }
    texte
        .into_iter()
        .find_map(|t| lies(earlier_key(t, target_lang)))
}

/// Anlagezeit aus der Seitenkennung `page_<Unix-ms>` (`commands::pages::fresh_id`).
fn seite_angelegt_ms(page_id: &str) -> Option<u128> {
    let ziffern: String = page_id
        .strip_prefix("page_")?
        .chars()
        .take_while(char::is_ascii_digit)
        .take(13)
        .collect();
    if ziffern.len() < 13 {
        return None;
    }
    ziffern.parse().ok()
}

/// Eine Seite, soweit sie die Zuordnung einer v2-Datei betrifft. `stand` = `None`:
/// nicht lesbar.
pub(crate) struct SeitenBeleg {
    pub id: String,
    pub stand: Option<SeitenStand>,
}

pub(crate) struct SeitenStand {
    original: String,
    sprachen: Vec<String>,
    geaendert_ms: u128,
}

fn geaendert_ms(pfad: &std::path::Path) -> Option<u128> {
    std::fs::metadata(pfad)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|z| z.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
}

/// Gespeicherter Stand der Seite in `dir`. Ohne `state.json` ist sie leer; ein alter
/// reiner Text führt keine Sprache.
pub(crate) fn seiten_stand(dir: &std::path::Path) -> Option<SeitenStand> {
    let pfad = dir.join("state.json");
    let roh = match std::fs::read_to_string(&pfad) {
        Ok(roh) => roh,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return None,
    };
    let wert: serde_json::Value = serde_json::from_str(&roh).unwrap_or_default();
    let sprachen = wert["translatedLangs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|l| l.as_str().map(str::to_string))
        .collect();
    Some(SeitenStand {
        original: wert["text"].as_str().unwrap_or_default().to_string(),
        sprachen,
        // Ohne Zeit gilt die Seite als eben geändert.
        geaendert_ms: geaendert_ms(&pfad).unwrap_or(u128::MAX),
    })
}

/// Gehört die v2-Datei belegbar dieser Seite? Nur dann wird sie selbst übernommen:
/// beide Zeiten sind bekannt, die Seite gab es schon, genau EINE Seite hat dieses
/// Original und diese Sprache, und ihr Stand ist seit der Datei unverändert. Eine
/// nicht lesbare Seite könnte die Besitzerin sein.
fn zuordnung_eindeutig(
    seiten: &[SeitenBeleg],
    page_id: &str,
    texte: &[&str],
    target_lang: &str,
    v2_ms: Option<u128>,
) -> bool {
    let (Some(v2), Some(angelegt)) = (v2_ms, seite_angelegt_ms(page_id)) else {
        return false;
    };
    let mut treffer = seiten.iter().filter(|s| {
        s.stand.as_ref().is_none_or(|st| {
            let ohne = crate::translator::ohne_seitenmarken(&st.original);
            (texte.contains(&st.original.trim()) || texte.contains(&ohne.trim()))
                && st.sprachen.iter().any(|l| l == target_lang)
        })
    });
    match (treffer.next(), treffer.next()) {
        (Some(s), None) => {
            angelegt <= v2
                && s.id == page_id
                && s.stand.as_ref().is_some_and(|st| st.geaendert_ms <= v2)
        }
        _ => false,
    }
}

/// Übernahme der Fassung v2 als Korrektur dieser Seite (lva#1256). Bis lva#1249 lagen
/// Korrekturen dort, ohne Seite; ohne Übernahme wären sie nach dem Umstieg auf v3 nicht
/// mehr zu sehen. `texte[0]` ist das Original, weitere sind ältere Schreibweisen.
///
/// Liefert v3 schon etwas, gilt das. Selbst übernommen wird nur bei eindeutiger
/// Zuordnung ([`zuordnung_eindeutig`]); sonst bleibt es beim Angebot. Vorhandene
/// Korrekturen werden nie ersetzt, v2-Dateien nie gelöscht. Unlesbar ist ein Fehler,
/// nie „nicht vorhanden“. Scheitert das Ablegen, wird der Text trotzdem geliefert;
/// das nächste Lesen übernimmt erneut.
fn fruehere_uebernehmen(
    dir: &std::path::Path,
    page_id: &str,
    texte: &[String],
    target_lang: &str,
    belege: impl Fn() -> Result<Vec<SeitenBeleg>, String>,
    schreibe: impl Fn(&std::path::Path, &feld::Ziel, &str) -> Result<(), String>,
) -> Result<Option<String>, String> {
    let texte: Vec<&str> = texte
        .iter()
        .map(|t| t.trim())
        .filter(|t| !t.is_empty())
        .collect();
    let Some(&original) = texte.first() else {
        return Ok(None);
    };
    if page_id.trim().is_empty() {
        return Ok(None);
    }
    for t in &texte {
        if let Some(v3) = uebersetzung_nachschlagen(dir, Some(page_id), t, target_lang)? {
            return Ok(Some(v3));
        }
    }
    for t in &texte {
        let pfad = dir.join(format!("{}.txt", earlier_key(t, target_lang)));
        let Some(alt) = lies_uebersetzung(&pfad)? else {
            continue;
        };
        let seiten = belege().unwrap_or_else(|e| {
            log::warn!("earlier translation not assigned: {e}");
            Vec::new()
        });
        if !zuordnung_eindeutig(&seiten, page_id, &texte, target_lang, geaendert_ms(&pfad)) {
            return Ok(None);
        }
        let ziel = feld::Ziel {
            seite: Some(page_id),
            text: original,
            lang: target_lang,
        };
        // Der Feldstand ersetzt nie eine inzwischen abgelegte Korrektur.
        if let Err(e) = schreibe(dir, &ziel, &alt) {
            log::warn!("earlier translation not adopted: {e}");
        }
        return Ok(Some(alt));
    }
    Ok(None)
}

/// Der Auftrag selbst — eigene Aufgabe, unabhängig vom aufrufenden Command.
#[allow(clippy::too_many_arguments)]
async fn run_translate_job(
    app: tauri::AppHandle,
    settings: crate::settings::AppSettings,
    text: String,
    target_lang: String,
    gpu_busy: bool,
    key: String,
    tracker: Arc<crate::translator::JobTracker>,
    done_tx: tokio::sync::watch::Sender<Option<Result<String, String>>>,
) {
    use tauri::Emitter;
    let _ = app.emit("llm-activity", serde_json::json!({ "busy": true }));
    let observer = TranslateEmitter {
        app: app.clone(),
        tracker: tracker.clone(),
    };
    // Fertige Abschnitte liegen auf Platte: nach einem Fehler oder Abbruch
    // setzt der nächste Aufruf dort fort.
    let dir = translation_base(&app).map(|b| b.join("translations").join("chunks"));
    let cache = crate::translator::DiskSectionCache::new(dir, &target_lang);
    let outcome = crate::translator::translate_blocks(
        &settings,
        &text,
        &target_lang,
        gpu_busy,
        &cache,
        &observer,
    )
    .await;
    if let Ok(done) = &outcome {
        let _ = write_translation(&app, &key, &done.text);
    }
    // Erst ablegen, dann die Feldstände, dann „fertig“: wer den Auftrag als
    // beendet sieht, muss die Übersetzung auch lesen können (lva#1256).
    let fehler = outcome.as_ref().err().cloned();
    let starts = tracker.schliessen();
    if let Some(base) = translation_base(&app) {
        let dir = feld::ordner(&base);
        for (ticket, seite) in &starts {
            let ziel = feld::Ziel {
                seite: seite.as_deref(),
                text: &text,
                lang: &target_lang,
            };
            if let Err(e) = feld::KERN.beende(&dir, &ziel, ticket, fehler.as_deref()) {
                log::warn!("translation state not written: {e}");
            }
        }
    }
    tracker.finish(&outcome);
    let _ = app.emit(
        "llm-activity",
        serde_json::json!({ "busy": false, "error": outcome.as_ref().err().cloned() }),
    );
    let job = tracker.snapshot();
    let warnings = job.warnings;
    let _ = app.emit(
        "tts-translate-done",
        serde_json::json!({
            "auftrag": job.job_id,
            "tickets": job.tickets,
            "textKey": key,
            "lang": target_lang,
            "ok": outcome.is_ok(),
            "error": outcome.as_ref().err().cloned(),
            "warnings": warnings,
        }),
    );
    let _ = done_tx.send(Some(outcome.map(|o| o.text)));
}

impl TtsManager {
    pub(crate) fn lexikon_sitzung(&self) -> Result<u32, String> {
        self.lexikon_epoche
            .lock()
            .unwrap()
            .neue_sitzung()
            .ok_or_else(|| "Lexikon-Sitzungszähler erschöpft".to_string())
    }

    pub(crate) fn lexikon_kontext_setzen(&self, kontext: lexikon::LexikonKontext) -> Result<(), String> {
        {
            let mut epoche = self.lexikon_epoche.lock().unwrap();
            // Ein verspätet eintreffender älterer Aufruf ändert nichts (lva#992).
            if !epoche.annehmen(kontext.sitzung, kontext.epoche) {
                return Ok(());
            }
            *self.lexikon_kontext.lock().unwrap() = kontext;
        }
        self.lexikon_auffrischen()
    }

    pub(crate) fn lexikon_auffrischen(&self) -> Result<(), String> {
        let kontext = self.lexikon_kontext.lock().unwrap();
        let neu = lexikon::fuer_kontext(&self.app, &kontext);
        let ergebnis = neu.as_ref().map(|_| ()).map_err(Clone::clone);
        let mut alt = self.core.lexikon.lock().unwrap();
        if *alt != neu {
            *alt = neu;
            // Bereits vorgerechnete Folgesaetze erhalten denselben Wechselhinweis wie Stimmen.
            self.core.mark_voice_changed();
        }
        ergebnis
    }

    pub(crate) fn update_belegt(&self) -> Result<bool, ()> {
        self.core.phase.lock().map(|phase| *phase == TtsPhase::Speaking).map_err(|_| ())
    }

    pub fn new(app: &tauri::AppHandle) -> Arc<Self> {
        use tauri::Emitter;

        let core = Arc::new(TtsCore::new(Arc::new(player::RodioPlayer)));
        let emitter = app.clone();
        *core.on_phase_change.lock().unwrap() = Some(Box::new(move |status: TtsStatus| {
            crate::update_gate::geaendert(&emitter);
            if let Err(e) = emitter.emit("tts-state-changed", status) {
                log::warn!("Could not emit tts-state-changed: {e}");
            }
        }));

        // `new_cyclic`: die Fish-Hülle der Anbieter-Registry braucht einen
        // schwachen Verweis auf den Manager (Server sicherstellen + HTTP-Pfad),
        // ohne dass die Registry den Manager am Leben hält.
        let manager = Arc::new_cyclic(|weak: &std::sync::Weak<Self>| {
            let provider_host = providers::setup::ProviderHost::new(Some(
                providers::host::fish_synth(weak.clone()),
            ));
            let provider_preview = providers::host::preview_service(
                app,
                &core,
                provider_host.registry(),
                provider_host.approvals(),
            );
            Self {
                core,
                lexikon_kontext: Mutex::new(lexikon::LexikonKontext::default()),
                lexikon_epoche: Mutex::new(lexikon::epoche::EpochenSchloss::default()),
                app: app.clone(),
                child: Mutex::new(None),
                child_guard: Mutex::new(None),
                pending_reference: Mutex::new(None),
                reading: Mutex::new(None),
                speak_session: Mutex::new(None),
                live_speech: live::LiveSpeech::default(),
                export_cancel: Mutex::new(Arc::new(AtomicBool::new(false))),
                prewarm_cancel: Mutex::new(Arc::new(AtomicBool::new(false))),
                prefetch_cancel: Mutex::new(Arc::new(AtomicBool::new(false))),
                provider_host,
                provider_preview,
                provider_roster: Mutex::new(None),
                translate_job: Mutex::new(None),
            }
        });
        manager.refresh_from_settings();

        // Persistenter Audio-Cache: macht bereits Vorgelesenes offline
        // (ohne Fish-Server) abspielbar. Begrenzung siehe prune_disk_cache.
        {
            use tauri::Manager;
            let base = crate::portable::data_dir()
                .cloned()
                .or_else(|| app.path().app_local_data_dir().ok());
            if let Some(dir) = base.map(|b| b.join("tts_cache")) {
                if let Err(e) = std::fs::create_dir_all(&dir) {
                    log::warn!("tts cache dir unavailable: {e}");
                } else {
                    *manager.core.cache_dir.lock().unwrap() = Some(dir.clone());
                    std::thread::spawn(move || prune_disk_cache(&dir));
                }
            }
        }

        // Compile-Cache aus %TEMP% holen, bevor der Server das erste Mal
        // startet — dort raeumt die Datentraegerbereinigung ihn irgendwann weg.
        manager.migrate_inductor_cache();

        // Bestandsstimmen einmalig auf das Lautheitsmaß nachziehen. Im
        // Hintergrund: der Lauf liest und schreibt Dateien und darf den
        // App-Start nicht aufhalten.
        {
            let fish_dir = manager.fish_dir();
            let demos = manager.demo_dir();
            std::thread::spawn(move || {
                let count = voices::renormalize_existing(&fish_dir);
                if count > 0 {
                    log::info!("{count} Referenzstimme(n) auf -20 LUFS nachgezogen");
                }
                // Hörproben aus der Zeit vor dem Ausgleich verwerfen. Sie
                // entstehen sonst nie neu: nachgezogen wird eine Hörprobe nur,
                // wenn die Referenz JÜNGER ist als sie — und das ist sie nach
                // diesem Lauf gerade nicht mehr.
                if let Some(dir) = demos {
                    discard_stale_demos(&dir);
                }
            });
        }

        // Vorwärmen: den Server im Hintergrund hochfahren, damit die gut
        // eine Minute Ladezeit ablaeuft, waehrend der Nutzer ohnehin einen
        // Text einfuegt oder eine Stimme waehlt. Standardmaessig aus — 17 GB
        // Grafikspeicher sind nichts, was man ungefragt belegt.
        if crate::settings::get_settings(app).tts_prewarm {
            let warming = Arc::clone(&manager);
            tauri::async_runtime::spawn(async move {
                log::info!("Vorwaermen: mache die TTS-Engine im Hintergrund bereit");
                // Durch die Engine-Naht, nicht Fish-hart: bei aktiver
                // Piper-Engine ist das nur ein Pfad-Check — der Fish-Server
                // (17 GB VRAM) darf dann nicht anlaufen.
                if let Err(e) = warming.ensure_engine_ready().await {
                    log::warn!("Vorwaermen fehlgeschlagen: {e}");
                }
            });
        }

        // Idle-Watchdog: beendet einen selbst gestarteten Server nach der
        // konfigurierten Leerlaufzeit, damit die 17 GB VRAM wieder frei werden.
        let watchdog = Arc::downgrade(&manager);
        std::thread::spawn(move || loop {
            std::thread::sleep(IDLE_WATCH_INTERVAL);
            let Some(manager) = watchdog.upgrade() else {
                break;
            };
            let idle_minutes = crate::settings::get_settings(&manager.app).tts_idle_minutes;
            if state::should_idle_stop(
                manager.core.idle_for_secs(),
                idle_minutes,
                manager.core.owns_server(),
                manager.core.phase(),
            ) {
                log::info!("TTS server idle for {idle_minutes} min — stopping to free VRAM");
                manager.stop_server();
            }
        });

        manager
    }

    /// Settings in den Kern spiegeln. Vor jedem Auftrag aufgerufen, damit
    /// Änderungen ohne App-Neustart wirken.
    pub fn refresh_from_settings(&self) {
        // Fehler bleibt im Kern als Sperre erhalten; keine Dokumentinhalte im Log.
        let _ = self.lexikon_auffrischen();
        // Zuerst den gemeinsamen Stand der Freigaben aus der Datei übernehmen
        // (unter der Sperre der Befehle): jede Prüfung während eines Auftrags
        // liest ihn, nicht eine beim Start eingefrorene Kopie.
        self.sync_live_approvals();
        let settings = crate::settings::get_settings(&self.app);
        *self.core.port.lock().unwrap() = settings.tts_port;
        *self.core.seed.lock().unwrap() = settings.tts_seed;
        *self.core.max_chars.lock().unwrap() = settings.tts_max_chars;
        *self.core.enhance.lock().unwrap() = settings
            .tts_enhance
            .then_some(settings.tts_enhance_strength);
        self.core.controls.set_volume(settings.tts_volume);
        self.core.controls.set_speed(settings.tts_speed);
        *self.core.flow.lock().unwrap() = flow::SpeechFlow::new(settings.tts_flow);
        *self.core.export_format.lock().unwrap() = settings.tts_export_format;
        *self.core.output_device.lock().unwrap() = settings.selected_output_device;
        // Ob eine FESTE Stimme gewaehlt ist, haengt an der Engine: bei Fish das
        // Stimmenfeld (`tts_voice`), bei einem Anbieter dessen gewaehlte Stimme
        // (`tts_providers.voices`) -- eine alte Fish-Stimme in `tts_voice` sagt dort
        // nichts. Gesetzt wird das Flag unten, wenn die Engine feststeht.
        let fish_voice_chosen = settings.tts_voice.is_some();
        *self.core.voice.lock().unwrap() = settings.tts_voice;
        // Dauerhafte Klangregler der Stimmen einmal je Auftrag von der Platte
        // holen — nicht je Satz. Stimmen ohne `sound` stehen gar nicht erst
        // in der Tabelle, der Normalfall kostet also nichts.
        {
            let fish_dir = std::path::PathBuf::from(&settings.tts_fish_dir);
            let sounds: std::collections::HashMap<String, registry::VoiceSound> =
                voices::list_voices(&fish_dir)
                    .into_iter()
                    .filter_map(|id| {
                        registry::read_meta(&fish_dir, &id)
                            .sound
                            .map(|sound| (id, sound))
                    })
                    .collect();
            *self.core.voice_sounds.lock().unwrap() = sounds;
        }
        // Engine-Wahl in den Kern spiegeln; unbekannte Werte fallen auf
        // Fish zurück (from_setting). Für Piper werden Binary und Stimme
        // hier — also vor jedem Auftrag — neu aufgelöst: eben erst geladene
        // Dateien (Paket E3) wirken damit ohne App-Neustart.
        let kind = TtsEngineKind::from_setting(&settings.tts_engine);
        let piper_engine = (kind == TtsEngineKind::Piper).then(|| {
            piper::PiperEngine::resolve_auto(
                self.data_base_dir().as_deref(),
                settings.tts_piper_voice.as_deref(),
                settings.tts_piper_auto_language,
            )
        });
        // Anbieter-Registry auf den Stand der Einstellungen bringen (billig,
        // wenn sich nichts geändert hat). Wählt `tts_engine` einen Registry-
        // Anbieter (`provider:<id>`), entsteht daraus die Engine; sie prüft die
        // Guardrails je Satz gegen den gemeinsamen, aktuellen Stand der Freigaben
        // (`fetch_wav`) und nicht gegen eine Kopie von jetzt.
        let resolved = self.sync_providers(
            &settings.tts_providers,
            &settings.tts_fish_dir,
            settings.tts_piper_voice.as_deref(),
            settings.tts_piper_auto_language,
        );
        let provider_pick = engine::provider_id_from_setting(&settings.tts_engine)
            .filter(|_| kind == TtsEngineKind::Provider);
        let voice_chosen = match &provider_pick {
            Some(id) => providers::speakers::voice_is_chosen(settings.tts_providers.voices.get(id)),
            None => fish_voice_chosen,
        };
        match provider_pick {
            Some(id) => {
                self.core
                    .set_provider_engine(providers::pipeline::ProviderEngine::new(
                        self.provider_host.registry().clone(),
                        &id,
                        resolved.voice_for(&id),
                        self.provider_host.approvals().clone(),
                    ));
            }
            None => self.core.set_engine(kind, piper_engine),
        }
        self.core.fixed_voice.store(voice_chosen, Ordering::Release);
        // Beim Umschalten die gemessenen Faktoren verwerfen: sonst hinge der
        // Pegel an einer Messung aus der Zeit vor dem Umschalten.
        let previous = self
            .core
            .normalize
            .swap(settings.tts_normalize, Ordering::Release);
        if previous != settings.tts_normalize {
            self.core.voice_gains.lock().unwrap().clear();
        }
    }

    pub fn status(&self) -> TtsStatus {
        self.core.status()
    }

    pub fn cancel(&self) {
        self.prefetch_cancel
            .lock()
            .unwrap()
            .store(true, Ordering::Release);
        self.core.cancel_core();
    }

    /// Freitext sprechen: legt eine Pause/Weiter-fähige Session an und meldet
    /// den Satzfortschritt als `tts-speak-progress`-Event.
    pub async fn speak_text(self: &Arc<Self>, raw: &str) -> Result<usize, String> {
        self.speak_text_at(raw, 0).await
    }

    /// Wie [`Self::speak_text`], beginnt aber beim Satz `sentence_index`
    /// (nullbasiert; hinter dem Ende: der letzte Satz). Die Session umfasst
    /// trotzdem den ganzen Text, damit Pause/Weiter und Satzsprung davor und
    /// danach funktionieren -- die Grundlage fuer "ab Satz n fortsetzen" in
    /// den Aufnahmen, wenn die globale Sitzung inzwischen ersetzt wurde.
    pub async fn speak_text_at(
        self: &Arc<Self>,
        raw: &str,
        sentence_index: usize,
    ) -> Result<usize, String> {
        let _update_start = crate::update_gate::pruefe_start(&self.app, crate::update_gate::Grund::Vorlesen)?;
        use tauri::Emitter;
        // Eine Sitzung liest Satz fuer Satz und laesst sich jederzeit
        // anhalten; die Grenze `tts_max_chars` gilt deshalb je Satz (zu lange
        // Saetze teilt `utterances`), nicht fuer den ganzen Text -- sonst
        // endete ein Buch nach 5000 Zeichen (lva#149). Die Meldung unten
        // bleibt fuer den Fall, dass hier wieder eine Grenze eingefuehrt wird.
        let max_chars = u32::MAX;
        let prepared =
            protocol::prepare_text(raw, max_chars).ok_or_else(|| "empty text".to_string())?;
        // Eine Kuerzung muss man sehen. Bisher fiel sie nur einer Funktion
        // auf, die gar nicht mehr aufgerufen wird — der Nutzer merkte sie
        // daran, dass das Vorlesen mitten im Text aufhoerte, ohne dass
        // irgendwo stand, warum.
        if prepared.truncated {
            let total = raw.trim().chars().count() as u32;
            log::warn!("Vorlesetext auf {max_chars} von {total} Zeichen gekuerzt");
            let _ = self.app.emit(
                "tts-text-truncated",
                serde_json::json!({ "limit": max_chars, "total": total }),
            );
        }
        let sentences = self.utterances(&prepared.text).await;
        let start = clamp_start_sentence(sentence_index, sentences.len());
        let paragraphs = utterance_paragraph_ends(&prepared.text, &sentences);
        *self.speak_session.lock().unwrap() = Some(SpeakSession {
            book_page: self.book_page(),
            timing: timing::BookTiming::default(),
            sentences: sentences.clone(),
            paragraph_ends: paragraphs.clone(),
            position: start,
        });
        self.run_speak_session(sentences, paragraphs, start).await
    }

    /// Ab einem Satz vorlesen -- oder nur diesen einen. `char_offset` ist
    /// der Zeichen-Offset im Rohtext (Caret bzw. Rechtsklick im Editor);
    /// der Sprecherkontext davor bleibt erhalten, weil die Saetze aus dem
    /// GANZEN Text entstehen und nur der Einstieg verschoben wird.
    pub async fn speak_text_from(
        self: &Arc<Self>,
        raw: &str,
        char_offset: usize,
        only_one: bool,
    ) -> Result<usize, String> {
        let _update_start = crate::update_gate::pruefe_start(&self.app, crate::update_gate::Grund::Vorlesen)?;
        // Ganzer Text wie in `speak_text_at`: die Grenze gilt je Satz, sonst
        // waere ein Klick hinter Zeichen 5000 nicht erreichbar (lva#149).
        let prepared =
            protocol::prepare_text(raw, u32::MAX).ok_or_else(|| "empty text".to_string())?;
        // prepare_text trimmt vorn: den Offset entsprechend verschieben.
        let leading = raw.len() - raw.trim_start().len();
        let leading_chars = raw[..leading].chars().count();
        let offset = char_offset.saturating_sub(leading_chars);
        let sentences = self.utterances(&prepared.text).await;
        if sentences.is_empty() {
            return Err("empty text".to_string());
        }
        let texts: Vec<String> = sentences.iter().map(|(t, _)| t.clone()).collect();
        let spans = protocol::locate_sentences(&prepared.text, &texts);
        let index = protocol::sentence_index_at(&spans, offset);
        let (session_sentences, session_paragraphs, start) = if only_one {
            // Ein einzelner Satz: keine Absatzpause dahinter.
            (vec![sentences[index].clone()], vec![false], 0)
        } else {
            let paragraphs = utterance_paragraph_ends(&prepared.text, &sentences);
            (sentences, paragraphs, index)
        };
        *self.speak_session.lock().unwrap() = Some(SpeakSession {
            book_page: if only_one { None } else { self.book_page() },
            timing: timing::BookTiming::default(),
            sentences: session_sentences.clone(),
            paragraph_ends: session_paragraphs.clone(),
            position: start,
        });
        self.run_speak_session(session_sentences, session_paragraphs, start)
            .await
    }

    /// Geaenderte Saetze vorab erzeugen: alles, was nicht im Cache liegt,
    /// wird synthetisiert und abgelegt -- ohne Wiedergabe. Danach spielt der
    /// Text aus dem Cache, auch wenn der Server laengst beendet ist. Laeuft
    /// auch waehrend des Vorlesens (ein Aufruf zur Zeit; ein neuer Lauf
    /// storniert den vorigen). Meldet Fortschritt ueber `tts-prewarm-progress`.
    pub async fn prewarm(self: &Arc<Self>, raw: &str) -> Result<u32, String> {
        use tauri::Emitter;
        let max_chars = *self.core.max_chars.lock().unwrap();
        let utterances = self.utterances(raw.trim()).await;
        // Nur die Stuecke, die wirklich fehlen.
        let mut jobs: Vec<(String, Option<String>)> = Vec::new();
        for (sentence, voice) in &utterances {
            let Some(part) = protocol::prepare_text(sentence, max_chars) else {
                continue;
            };
            for piece in protocol::split_pauses(&part.text) {
                if let protocol::SpeechPart::Speak(text) = piece {
                    if !self.core.has_cached_for(&text, voice.as_deref()) {
                        jobs.push((text, voice.clone()));
                    }
                }
            }
        }
        let total = jobs.len() as u32;
        let emit = |done: u32, cancelled: bool| {
            let _ = self.app.emit(
                "tts-prewarm-progress",
                serde_json::json!({ "done": done, "total": total, "cancelled": cancelled }),
            );
        };
        if jobs.is_empty() {
            emit(0, false);
            return Ok(0);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut slot = self.prewarm_cancel.lock().unwrap();
            slot.store(true, Ordering::Release);
            *slot = cancel.clone();
        }
        emit(0, false);
        self.refresh_from_settings();
        self.ensure_engine_ready().await?;
        self.bind_seed_voice().await;
        let port = *self.core.port.lock().unwrap();
        let seed = *self.core.seed.lock().unwrap();
        let mut done = 0u32;
        for (text, voice) in jobs {
            if cancel.load(Ordering::Acquire) {
                emit(done, true);
                return Err("abgebrochen".to_string());
            }
            self.core
                .fetch_wav(port, seed, &text, voice.as_deref())
                .await?;
            done += 1;
            emit(done, false);
        }
        Ok(done)
    }

    pub fn prewarm_cancel(&self) {
        self.prewarm_cancel
            .lock()
            .unwrap()
            .store(true, Ordering::Release);
    }

    /// Anlauf fuer den naechsten Buchteil (lva#150): die ersten
    /// [`LOOKAHEAD_SENTENCES`] Saetze still in den Cache legen, waehrend der
    /// laufende Teil zu Ende spielt. So beginnt der naechste Teil ohne Pause.
    /// Ohne Fortschrittsmeldung; ein neuer Aufruf oder ein Stopp bricht ab.
    /// Laeuft nur, wenn die Engine schon bereit ist (kein Serverstart dafuer)
    /// und nicht fuer Netz-Anbieter (wie der Vorpuffer; lokale wie Phonon schon). Gibt die Zahl der
    /// angefragten Stuecke zurueck.
    pub async fn prefetch_head(self: &Arc<Self>, raw: &str) -> Result<u32, String> {
        if matches!(self.core.engine_snapshot(), EngineImpl::Provider(ref p) if !p.is_local()) {
            return Ok(0);
        }
        if !matches!(self.core.phase(), TtsPhase::Ready | TtsPhase::Speaking) {
            return Ok(0);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut slot = self.prefetch_cancel.lock().unwrap();
            slot.store(true, Ordering::Release);
            *slot = cancel.clone();
        }
        let max_chars = *self.core.max_chars.lock().unwrap();
        // Dieselbe Aufbereitung wie die Sitzung (`run_speak_session`), sonst
        // passten die Cache-Schluessel nicht.
        let utterances = without_speakers_unless_switching(
            self.utterances(raw.trim()).await,
            self.core.engine_caps().voice_switching,
            self.core.fixed_voice.load(Ordering::Acquire),
        );
        let mut done = 0u32;
        let mut sentences = 0usize;
        for (sentence, speaker) in &utterances {
            if sentences >= LOOKAHEAD_SENTENCES {
                break;
            }
            let Some(prepared) = protocol::prepare_text(sentence, max_chars) else {
                continue;
            };
            sentences += 1;
            for part in protocol::split_pauses(&prepared.text) {
                let protocol::SpeechPart::Speak(text) = part else {
                    continue;
                };
                if cancel.load(Ordering::Acquire) {
                    return Ok(done);
                }
                let voice = self.core.utterance_voice(speaker.as_ref());
                let port = *self.core.port.lock().unwrap();
                let seed = *self.core.seed.lock().unwrap();
                // Fehler bleiben still: der Teil liest dann eben ohne Anlauf.
                if self
                    .core
                    .fetch_wav_ahead(port, seed, &text, voice.as_deref(), &cancel)
                    .await
                    .is_ok()
                {
                    done += 1;
                }
            }
        }
        Ok(done)
    }

    /// Vorlesetext in Saetze samt Stimme zerlegen.
    ///
    /// Erkannt wird `<Name>` bzw. `<Name:Stil>` (inline oder am Zeilenanfang)
    /// und das alte Zeilenformat `Name:` — jeweils gegen die Sprecher-Registry
    /// (`known_speakers`), also gegen voice_id UND Anzeigename aus der
    /// `meta.json`. Genau das war vorher der Bruch: der Parser bekam nur die
    /// nackten Ids, weshalb `Anna:` nichts schaltete, wenn die Stimme intern
    /// anders hiess — der Marker wurde dann sogar mit vorgelesen.
    ///
    /// Ein Marker gilt bis zum naechsten; ohne jede Markierung ist das
    /// Ergebnis Satz fuer Satz dasselbe wie vorher, nur mit `None` als Stimme.
    ///
    /// Satztrennung passiert INNERHALB eines Sprecherabschnitts: ein Satz darf
    /// nie zwei Sprecher enthalten, und die Pipeline holt den naechsten Satz
    /// bereits waehrend der vorige spielt — deshalb klingt der Wechsel fluessig.
    ///
    /// Der Stil aus `<Name:Stil>` wird geparst (und damit aus dem gesprochenen
    /// Text entfernt), aber noch nicht aufgeloest — das ist Paket S5.
    ///
    /// Die Sprecher sind die der AKTIVEN Engine: bei Fish die aufgenommenen Stimmen,
    /// bei einem Anbieter mit Stimmwechsel (Phonon u. a.) die sichtbaren Stimmen seiner
    /// Liste (`active_speakers`). Deshalb ist die Funktion async: die Liste des
    /// Anbieters wird vorher gelesen (`ensure_provider_roster`, gehalten und nur selten
    /// neu geholt).
    async fn utterances(&self, text: &str) -> Vec<Utterance> {
        // Engine und gewaehlte Stimme zuerst aus den Einstellungen lesen: sonst
        // entscheidet der Stand des LETZTEN Auftrags, ob Sprechermarken gelten --
        // wer gerade von "Skript mit Sprechern" auf eine Piper-Stimme gewechselt
        // hat, bekam beim ersten Vorlesen noch die Sprecher der Fish-Stimmen.
        self.refresh_from_settings();
        self.ensure_provider_roster().await;
        // Eine Engine ohne Stimmwechsel (Piper) darf keinen Marker sprechen,
        // auch keinen unbekannten: alle `<…>`-Kandidaten fallen weg, der
        // Text laeuft in der einen eingestellten Stimme.
        //
        // Dasselbe, wenn eine BESTIMMTE Stimme gewaehlt ist (Fish: `tts_voice`
        // gesetzt, Anbieter: dessen Stimme gewaehlt): dann liest diese Stimme
        // alles, die Sprecher im Skript gelten nur bei "Skript mit Sprechern".
        // Vorher schalteten die Marker trotzdem um, und ein fertig erzeugtes
        // Hoerspiel liess sich nicht mehr in einer anderen Stimme hoeren
        // (26.09.2026).
        let single_voice = self.core.fixed_voice.load(Ordering::Acquire);
        let markers_apply =
            speaker_markers_apply(self.core.engine_caps().voice_switching, single_voice);
        let max_chars = *self.core.max_chars.lock().unwrap();
        // Ueberlange "Saetze" (Dialog ohne Satzgrenze, Verse, Listen) in
        // Stuecke teilen: `fetch_and_play_pipelined` kuerzt je Satz auf
        // `tts_max_chars` und wuerde den Rest sonst still verwerfen (lva#149).
        split_utterances(text, &self.active_speakers(), markers_apply)
            .into_iter()
            .flat_map(|(sentence, voice)| {
                protocol::split_oversized(&sentence, max_chars)
                    .into_iter()
                    .map(move |part| (part, voice.clone()))
            })
            .collect()
    }

    /// Die gewaehlte Stimme oder Engine hat sich geaendert (die Einstellungen sind
    /// schon geschrieben): sofort gelten lassen, auch mitten im Vorlesen -- ohne die
    /// Wiedergabe zu stoeren. Der Satz, der gerade zu hoeren ist, wird zu Ende
    /// gespielt, und ab dem naechsten liest die neue Stimme; schon berechnete
    /// Folgesaetze der alten Stimme werden verworfen und neu berechnet, sofort und
    /// waehrend der aktuelle Satz noch spielt (siehe `TtsCore::fetch_and_play_pipelined`).
    /// Es startet KEINE neue Sitzung: kein Pausieren, kein Zurueckspringen, und der
    /// ursprüngliche Sprechbefehl der Oberflaeche laeuft einfach weiter.
    ///
    /// Die Uebernahme laeuft im Hintergrund und kehrt sofort zurueck: eine Engine,
    /// die erst bereit gemacht werden muss (Fish-Server starten), kann Minuten dauern.
    pub async fn voice_changed(self: &Arc<Self>) {
        let manager = Arc::clone(self);
        tauri::async_runtime::spawn(async move { manager.switch_voice().await });
    }

    /// Die Uebernahme eines Stimm- oder Engine-Wechsels, unter der Wechsel-Sperre:
    /// wer synthetisieren will, wartet, bis sie durch ist, und sieht nie einen halb
    /// uebernommenen Stand.
    ///
    /// * Einstellungen in den Kern spiegeln.
    /// * Laeuft gerade ein Vorlesen (Phase `Speaking`): die neue Engine bereitmachen
    ///   und die Seed-Referenz der Standardstimme binden, BEVOR der naechste Satz mit
    ///   ihr berechnet wird. Bei Pause, Stopp und waehrend des Serverstarts
    ///   (`Starting`) wird nichts gestartet -- ein Stimmwechsel darf keinen
    ///   17-GB-Server anwerfen; die startende bzw. fortsetzende Sitzung liest die
    ///   neue Stimme selbst ein (`run_speak_session` merkt die neue Epoche).
    /// * Epoche erhoehen: die laufende Pipeline stellt um.
    async fn switch_voice(self: &Arc<Self>) {
        let _switch = self.core.lock_voice_switch().await;
        self.refresh_from_settings();
        if self.core.phase() == TtsPhase::Speaking {
            // Scheitert das, meldet der naechste Satz den Grund der Engine selbst
            // (Fehlerphase und Meldung wie bei jedem anderen Syntheseausfall).
            if let Err(e) = self.ensure_engine_ready().await {
                log::warn!("Stimmwechsel beim Vorlesen: Engine nicht bereit: {e}");
            }
            self.bind_seed_voice().await;
        }
        self.core.mark_voice_changed();
    }

    /// Pausiertes Freitext-Vorlesen ab dem letzten vollständig gehörten Satz
    /// fortsetzen.
    pub async fn speak_resume(self: &Arc<Self>) -> Result<usize, String> {
        let (sentences, paragraphs, position) = {
            let guard = self.speak_session.lock().unwrap();
            let session = guard.as_ref().ok_or("nichts zum Fortsetzen")?;
            if session.position >= session.sentences.len() {
                return Err("bereits zu Ende gelesen".into());
            }
            (
                session.sentences.clone(),
                session.paragraph_ends.clone(),
                session.position,
            )
        };
        self.run_speak_session(sentences, paragraphs, position)
            .await
    }

    /// Alles im Cache → gar keinen Server anfassen (Offline-Wiedergabe);
    /// sonst die Engine bereitmachen. Vorher refresh, damit Stimme/Seed für
    /// die Cache-Schlüssel aktuell sind.
    pub async fn ensure_server_for(&self, sentences: &[String]) -> Result<(), String> {
        if !sentences.is_empty() && sentences.iter().all(|s| self.core.has_cached(s)) {
            log::info!("playback served entirely from cache — no server needed");
            return Ok(());
        }
        self.ensure_engine_ready().await
    }

    /// Die konfigurierte Engine bereitmachen — der zweite Dispatch-Punkt der
    /// Engine-Naht. Für Fish ist das die BESTEHENDE Startlogik
    /// ([`Self::ensure_server`]): Spawn, Health-Poll, Compile-Cache-Reparatur
    /// und Doppelstart-Schutz bleiben unangetastet. Für Piper nur ein
    /// Pfad-Check — es gibt keinen Server, und der Fish-GPU-Server darf bei
    /// aktiver Piper-Engine NIRGENDS anlaufen.
    pub async fn ensure_engine_ready(&self) -> Result<(), String> {
        let _activity = crate::background_activity::tts_starting();
        match self.core.engine_snapshot() {
            EngineImpl::Fish => self.ensure_server().await,
            EngineImpl::Piper(p) => p.ensure_ready().await,
            EngineImpl::Provider(p) => p.ensure_ready().await,
            #[cfg(test)]
            EngineImpl::Mock(mock) => mock.ensure_ready().await,
        }
    }

    fn book_page(&self) -> Option<(String, String)> {
        let context = self.lexikon_kontext.lock().ok()?;
        Some((context.buch_id.clone()?, context.seite_id.clone()?))
    }

    /// Nur lückenlos gemessene Zeiten. Nach einem Sprung über noch nicht
    /// erzeugte Sätze ist die absolute Audioposition unbekannt.
    pub(crate) fn book_timing(
        &self,
        book: &str,
        page: &str,
    ) -> Option<(Vec<String>, Vec<[u64; 2]>)> {
        let session = self.speak_session.lock().ok()?;
        let session = session.as_ref()?;
        let (id, p) = session.book_page.as_ref()?;
        if id != book || p != page || session.timing.times_us.is_empty() {
            return None;
        }
        let spoken = session
            .sentences
            .iter()
            .take(session.timing.times_us.len())
            .map(|(line, _)| line.clone())
            .collect();
        Some((spoken, session.timing.times_us.clone()))
    }

    async fn run_speak_session(
        self: &Arc<Self>,
        sentences: Vec<Utterance>,
        paragraphs: Vec<bool>,
        start: usize,
    ) -> Result<usize, String> {
        let _update_start = crate::update_gate::pruefe_start(&self.app, crate::update_gate::Grund::Vorlesen)?;
        use tauri::Emitter;
        // Der Zaehler steht SOFORT: noch vor dem (womoeglich minutenlangen)
        // Serverstart und vor der ersten Synthese. `position` = vollstaendig
        // gesprochene Saetze, hier also die Startposition; die Oberflaeche zeigt
        // daraus "n/m" mit dem Satz, der als naechster zu hoeren ist.
        let _ = self.app.emit(
            "tts-speak-progress",
            speak_progress_payload(start.min(sentences.len()), sentences.len()),
        );
        // Das Vorlesen gewinnt: eine laufende Probestimme eines Anbieters
        // verstummt, statt sich mit ihm zu überlagern.
        self.provider_preview.cancel_active();
        let book_page = self
            .speak_session
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|s| s.book_page.clone());
        // Wiederaufnahme auch nach einem Sitzungswechsel. Keine Bibliothekssperre
        // unter dem Sitzungs-Mutex halten (library_timeline sperrt umgekehrt).
        let mut measure_from = None;
        if let Some((book, page)) = &book_page {
            let saved = if start > 0 {
                let spoken: Vec<_> = sentences.iter().map(|s| s.0.clone()).collect();
                crate::library::timeline::tts_prefix(&self.app, book, page, &spoken)
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            if let Some(s) = self.speak_session.lock().unwrap().as_mut() {
                if s.book_page == book_page && s.sentences == sentences {
                    s.timing.resume(saved);
                    if s.timing.times_us.len() < start {
                        measure_from = Some(s.timing.times_us.len());
                    }
                }
            }
        }
        // Engine bereitmachen. Dauert das (Serverstart: bis zu Minuten) und
        // wechselt die Stimme in dieser Zeit, gilt die neue -- also noch einmal
        // einlesen und bereitmachen, bis die Epoche stillsteht. Auch eine schon
        // berechnete Sitzung (Fortsetzen nach Pause) liest mit der JETZT gewaehlten
        // Stimme: gilt keine Sprecherzuordnung, tragen die Saetze keine eigene Stimme.
        let (sentences, cache_only) = loop {
            let epoch = self.core.voice_epoch();
            self.refresh_from_settings();
            let single = self.core.fixed_voice.load(Ordering::Acquire);
            let current = without_speakers_unless_switching(
                sentences.clone(),
                self.core.engine_caps().voice_switching,
                single,
            );
            let cache_only = self.core.playback_cached(&current, start);
            if !cache_only {
                self.ensure_engine_ready().await?;
            }
            // Standardstimme an ihre Referenz binden, damit sie ueber Saetze
            // hinweg dieselbe bleibt (siehe ensure_seed_reference).
            if !cache_only {
                self.bind_seed_voice().await;
            }
            if self.core.voice_epoch() == epoch {
                break (current, cache_only);
            }
        };
        let total = sentences.len();
        let cb_manager = Arc::clone(self);
        let on_played: Arc<dyn Fn(usize) + Send + Sync> = Arc::new(move |idx| {
            if let Some(session) = cb_manager.speak_session.lock().unwrap().as_mut() {
                session.position = idx + 1;
            }
            let _ = cb_manager
                .app
                .emit("tts-speak-progress", speak_progress_payload(idx + 1, total));
        });
        // Live-Anzeige des Satzes, der gerade zu hören ist.
        let now_manager = Arc::clone(self);
        let now_sentences: Vec<String> = sentences.iter().map(|(text, _)| text.clone()).collect();
        let playing_page = book_page.clone();
        let on_playing: OnPlaying = Arc::new(move |idx, timing, piece| {
            if piece == 0 && playing_page.is_some() {
                if let Some(s) = now_manager.speak_session.lock().unwrap().as_mut() {
                    if s.book_page == playing_page
                        && s.sentences.get(idx).map(|p| &p.0) == now_sentences.get(idx)
                    {
                        s.timing.record(idx, timing);
                    }
                }
            }
            if idx < start {
                return;
            }
            emit_sentence_piece(&now_manager.app, "speak", idx, timing, piece, || {
                now_sentences.get(idx).cloned().unwrap_or_default()
            });
        });
        let result = self
            .core
            .speak_sentence_run_paragraphs(
                sentences,
                &paragraphs,
                start,
                Some(on_playing),
                Some(on_played),
                measure_from.map(|from| TimelineGap { from, cache_only }),
            )
            .await;
        if let Some((book, page)) = book_page {
            if let Some((spoken, times)) = self.book_timing(&book, &page) {
                let _ =
                    crate::library::timeline::record_tts(&self.app, &book, &page, &spoken, &times);
            }
        }
        result
    }

    /// Server sicherstellen — mit einem zweiten Anlauf, wenn der erste an
    /// einem zerstoerten Compile-Cache gescheitert ist.
    ///
    /// Ein Systemabsturz waehrend des Kompilierens hinterlaesst im Cache von
    /// TorchInductor Dateien, die nur noch aus Nullbytes bestehen. Der Server
    /// stirbt daran beim Aufwaermen, und zwar bei JEDEM weiteren Start —
    /// heilen tut sich das nie von selbst. Bis v0.8.8 half nur, die Dateien
    /// von Hand zu suchen und zu loeschen; das ist keine Zumutung, die man
    /// einem Nutzer stellen darf, und die Bedingung dafuer (Nullbytes bei
    /// korrekter Laenge) ist maschinell pruefbar.
    ///
    /// Deshalb: EIN Versuch, bei Verdacht Reparatur, dann EIN zweiter
    /// Versuch. Nicht mehr — schlaegt auch der fehl, liegt es an etwas
    /// anderem, und eine Schleife machte es nur langsamer, nicht besser.
    pub async fn ensure_server(&self) -> Result<(), String> {
        let _activity = crate::background_activity::tts_starting();
        let first = self.try_start_server().await;
        let Err(error) = first else {
            return Ok(());
        };
        let log = self
            .startup_log_path()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .unwrap_or_default();
        if self.core.stop_requested.load(Ordering::Acquire) {
            // Der Nutzer hat den Start abgebrochen. Kein zweiter Anlauf.
            return Err(error);
        }
        if !compile_cache::looks_like_broken_compile_cache(&log) {
            return Err(error);
        }
        let Some(dir) = self.inductor_cache_dir().or_else(compile_cache::cache_dir) else {
            return Err(error);
        };
        let removed = match compile_cache::repair(&dir) {
            Ok(removed) => removed,
            Err(e) => {
                log::warn!("compile cache repair refused: {e}");
                return Err(error);
            }
        };
        if removed.is_empty() {
            // Der Verdacht stimmte, aber es gibt nichts zu loeschen — ein
            // zweiter Anlauf brauchte nur Zeit und endete gleich.
            return Err(error);
        }
        log::warn!(
            "{} zerstoerte Datei(en) im Compile-Cache entfernt, zweiter Startversuch",
            removed.len()
        );
        self.core.set_phase(
            TtsPhase::Starting,
            Some(format!(
                "Beschaedigter Compile-Cache bereinigt ({} Datei(en)) — starte erneut",
                removed.len()
            )),
        );
        self.try_start_server().await
    }

    /// Ein Startversuch: adoptieren, sonst spawnen und Health pollen.
    async fn try_start_server(&self) -> Result<(), String> {
        // Die Sperre wird VOR allem anderen atomar beansprucht und beim
        // Verlassen der Funktion wieder freigegeben. Vorher wurde die Phase
        // geprueft und erst nach dem Spawn gesetzt — dazwischen lagen eine
        // Gesundheitsabfrage und ein Prozessstart. Zwei Ausloeser in diesem
        // Fenster starteten beide einen Server. Der zweite belegte weitere
        // 17 GB VRAM und gehoerte niemandem; die App konnte ihn nicht mehr
        // beenden, weil sie ihn nicht als ihren kannte.
        //
        // Wer die Sperre nicht bekommt, WARTET auf den laufenden Start (#987):
        // Positionswechsel waehrend des Kaltstarts liess den neuen Live-Auftrag
        // sonst mit "Server startet bereits" scheitern. Siehe `start_gate`.
        let claim = match self
            .core
            .start_gate
            .claim_or_join(START_WAIT_BUDGET, || async {
                self.core.ensure_server_core().await.is_ok()
            })
            .await
        {
            start_gate::Claim::Own(claim) => claim,
            start_gate::Claim::Joined(result) => return result,
        };
        // Das Ergebnis geht an alle, die auf diesen Start gewartet haben.
        let result = self.start_owned(&claim).await;
        claim.finish(&result);
        result
    }

    /// Der eigentliche Startversuch; die Startsperre haelt der Aufrufer.
    async fn start_owned(&self, claim: &start_gate::StartClaim<'_>) -> Result<(), String> {
        self.core.stop_requested.store(false, Ordering::Release);

        if self.core.ensure_server_core().await.is_ok() {
            return Ok(());
        }

        let settings = crate::settings::get_settings(&self.app);
        let fish_dir = std::path::PathBuf::from(&settings.tts_fish_dir);
        let port = settings.tts_port;
        let python = fish_dir.join(r".venv\Scripts\python.exe");
        let api_script = fish_dir.join("tools").join("api_server.py");
        if !python.exists() || !api_script.exists() {
            let msg = availability::fish_not_set_up_message(&fish_dir);
            self.core.set_phase(TtsPhase::Error, Some(msg.clone()));
            return Err(msg);
        }

        // Liegengebliebenen (abgestürzten) eigenen Prozess aufräumen.
        self.kill_owned_child();

        // Ausgabe des Kindprozesses in eine Datei statt ins Nichts. Ohne das
        // ist ein Startfehler nicht diagnostizierbar: der Nutzer sieht eine
        // Nummer, die Erklaerung steht in einem Traceback, den niemand liest.
        let startup_log = self.startup_log_path();
        let log_handles = startup_log.as_ref().and_then(|path| {
            let file = std::fs::File::create(path).ok()?;
            let clone = file.try_clone().ok()?;
            Some((file, clone))
        });

        // Start-Gate: ohne genug freien RAM kein Start. Fish Speech s2-pro
        // braucht zum Laden rund 6 GB, mit --compile kurzzeitig mehr.
        let free_mb = crate::process_guard::check_ram_for_start(FISH_RAM_NEED_MB)?;

        let cpus = crate::process_guard::logical_cpus();
        let compile_threads = crate::process_guard::compile_threads_for(cpus).to_string();
        let cpu_threads = crate::process_guard::cpu_threads_for(cpus).to_string();
        crate::process_guard::check_launchable(&python)?;
        let mut cmd = std::process::Command::new(&python);
        cmd.args([
            "tools/api_server.py",
            "--listen",
            &format!("127.0.0.1:{port}"),
        ])
        .current_dir(&fish_dir)
        .env("HF_HUB_DISABLE_TELEMETRY", "1")
        // Torch Inductor startet sonst einen Compile-Prozess je logischem
        // Kern (32 auf dem i9) — das war der Ausloeser des Systemausfalls
        // am 15.09.2026. Vier reichen; Rechen-Threads auf die Haelfte.
        .env("TORCHINDUCTOR_COMPILE_THREADS", &compile_threads)
        .env("OMP_NUM_THREADS", &cpu_threads)
        .env("MKL_NUM_THREADS", &cpu_threads);
        // Compile-Cache an einen Ort, den keine Datenträgerbereinigung leert.
        if let Some(cache) = self.inductor_cache_dir() {
            if std::fs::create_dir_all(&cache).is_ok() {
                cmd.env("TORCHINDUCTOR_CACHE_DIR", &cache);
            }
        }
        match log_handles {
            Some((out, err)) => {
                cmd.stdout(std::process::Stdio::from(out))
                    .stderr(std::process::Stdio::from(err));
            }
            None => {
                cmd.stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null());
            }
        }
        if settings.tts_compile {
            // 9x schnellere Synthese (RTF ~0,65 statt ~6), kostet ~60 s beim Start.
            cmd.arg("--compile");
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000 | crate::process_guard::CREATE_SUSPENDED);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("could not start fish-speech: {e}"))?;
        // CPU-Deckel und Prioritaet fuer den ganzen Prozessbaum (Server +
        // Compile-Kinder). KEIN Speicherdeckel: der Job-Deckel zaehlt Commit,
        // und CUDA reserviert beim Laden von s2-pro 48 GB davon — mit Deckel
        // starb der Server mit 0xc0000005 (20.09.2026). Gegen Speichernot
        // wirken Start-Gate (oben) und der Speicherwaechter.
        let _ = free_mb;
        let guard = crate::process_guard::ProcessGuard::attach_suspended(
            &mut child,
            None,
            crate::process_guard::CPU_CAP_PERCENT,
        )?;
        *self.child_guard.lock().unwrap() = guard;
        *self.child.lock().unwrap() = Some(child);
        self.core.owns_server.store(true, Ordering::Release);
        self.core.set_phase(TtsPhase::Starting, None);
        log::info!("Started fish-speech server on 127.0.0.1:{port}, waiting for health");

        let started = Instant::now();
        let mut hint_sent = false;
        loop {
            // Ein Abbruch waehrend des Startens muss sofort wirken: genau
            // dann will man ihn, weil der Start gerade den Speicher fuellt.
            if self.core.stop_requested.load(Ordering::Acquire) || claim.aborted() {
                self.kill_owned_child();
                self.core.owns_server.store(false, Ordering::Release);
                self.core.set_phase(TtsPhase::Stopped, None);
                return Err("Start abgebrochen".to_string());
            }
            if self.core.health_ok(port).await {
                self.core.set_phase(TtsPhase::Ready, None);
                *self.core.last_used.lock().unwrap() = Instant::now();
                log::info!("fish-speech ready after {} s", started.elapsed().as_secs());
                return Ok(());
            }
            // Früher Kindprozess-Tod (falscher Pfad, kaputtes venv) → klarer Fehler.
            if let Some(child) = self.child.lock().unwrap().as_mut() {
                if let Ok(Some(status)) = child.try_wait() {
                    // Die Ursache steht im Protokoll des Kindprozesses; ohne
                    // sie ist "exit code 3" fuer niemanden verwertbar.
                    let detail = startup_log
                        .as_ref()
                        .and_then(|path| std::fs::read_to_string(path).ok())
                        .as_deref()
                        .and_then(startup_error_summary)
                        .map(|line| format!(" — {line}"))
                        .unwrap_or_default();
                    let where_ = startup_log
                        .as_ref()
                        .map(|p| format!(" (Protokoll: {})", p.display()))
                        .unwrap_or_default();
                    let msg =
                        format!("fish-speech exited during startup ({status}){detail}{where_}");
                    self.core.owns_server.store(false, Ordering::Release);
                    self.core.set_phase(TtsPhase::Error, Some(msg.clone()));
                    return Err(msg);
                }
            }
            let elapsed = started.elapsed();
            if elapsed > HEALTH_TIMEOUT {
                self.kill_owned_child();
                let msg = format!(
                    "fish-speech not healthy after {} s — VRAM prüfen: andere GPU-Apps schließen",
                    elapsed.as_secs()
                );
                self.core.set_phase(TtsPhase::Error, Some(msg.clone()));
                return Err(msg);
            }
            if !hint_sent {
                if let Some(hint) = state::start_hint_after(elapsed.as_secs()) {
                    self.core
                        .set_phase(TtsPhase::Starting, Some(hint.to_string()));
                    hint_sent = true;
                }
            }
            tokio::time::sleep(HEALTH_POLL_INTERVAL).await;
        }
    }

    fn fish_dir(&self) -> std::path::PathBuf {
        std::path::PathBuf::from(crate::settings::get_settings(&self.app).tts_fish_dir)
    }

    /// Zustand der Laufzeiten (Piper, Fish) -- nur Dateisystem, startet nichts.
    /// Grundlage dafuer, nur wirklich verwendbare Stimmen anzubieten (#29).
    pub fn runtime_status(&self) -> availability::TtsRuntimeStatus {
        let data = self.data_base_dir().unwrap_or_default();
        availability::runtime_status(&data, &self.fish_dir(), availability::current_platform_id())
    }

    /// `fish_dir` fuer die Command-Schicht: die Commands brauchen den Pfad,
    /// der Manager haelt ihn aber bewusst privat, damit niemand am Manager
    /// vorbei am Stimmenordner arbeitet.
    pub fn fish_dir_public(&self) -> std::path::PathBuf {
        self.fish_dir()
    }

    pub fn list_voice_ids(&self) -> Vec<String> {
        voices::list_voices(&self.fish_dir())
    }

    /// Referenzaufnahme starten (VAD aus — auch leise Passagen gehören in die
    /// Referenz). Stößt parallel das STT-Modell-Laden an, damit das Transkript
    /// beim Stopp ohne Wartezeit entsteht.
    pub fn record_reference_start(&self) -> Result<(), String> {
        use tauri::Manager;
        let tm = self
            .app
            .state::<Arc<crate::managers::transcription::TranscriptionManager>>();
        tm.initiate_model_load();
        let rm = self
            .app
            .state::<Arc<crate::managers::audio::AudioRecordingManager>>();
        rm.try_start_recording(REFERENCE_BINDING, crate::audio_toolkit::VadPolicy::Disabled)
    }

    /// Aufnahme beenden, Samples einbehalten, Transkript per STT liefern.
    /// Ein STT-Fehler verwirft die Aufnahme nicht — das Transkript kommt dann
    /// leer zurück und wird im UI von Hand ergänzt.
    pub fn record_reference_stop(&self) -> Result<String, String> {
        use tauri::Manager;
        let rm = self
            .app
            .state::<Arc<crate::managers::audio::AudioRecordingManager>>();
        let generation = rm.cancel_generation();
        let samples = rm
            .stop_recording(REFERENCE_BINDING, generation)
            .ok_or_else(|| "no reference recording in progress".to_string())?;
        if !voices::reference_long_enough(samples.len()) {
            return Err(format!(
                "Aufnahme zu kurz ({:.1} s) — mindestens {} s einsprechen",
                samples.len() as f32 / 16_000.0,
                voices::MIN_REFERENCE_SECS
            ));
        }
        // Wer den Schalter ausmacht, will das Transkript selbst schreiben —
        // dann ist die Transkription nicht nur ueberfluessig, sondern haelt
        // den Ablauf mehrere Sekunden lang auf.
        let transcript = if crate::settings::get_settings(&self.app).tts_reference_auto_transcribe {
            let tm = self
                .app
                .state::<Arc<crate::managers::transcription::TranscriptionManager>>();
            match tm.transcribe(samples.clone()) {
                Ok(text) => text,
                Err(e) => {
                    log::warn!("reference transcription failed, keeping audio: {e}");
                    String::new()
                }
            }
        } else {
            String::new()
        };
        *self.pending_reference.lock().unwrap() = Some(samples);
        Ok(transcript)
    }

    /// Einbehaltene Aufnahme unter einem Namen als Stimme speichern.
    /// Rückgabe: die sanierte Stimm-Id.
    pub fn save_pending_voice(&self, name: &str, transcript: &str) -> Result<String, String> {
        let id = voices::sanitize_voice_id(name)
            .ok_or_else(|| "Name ergibt keine gültige Stimm-Id".to_string())?;
        let samples = self
            .pending_reference
            .lock()
            .unwrap()
            .take()
            .ok_or_else(|| "keine Referenzaufnahme vorhanden".to_string())?;
        if let Err(e) = voices::save_voice(
            &self.fish_dir(),
            &id,
            &samples,
            transcript,
            *self.core.enhance.lock().unwrap(),
        ) {
            // Aufnahme zurücklegen, damit ein Tippfehler sie nicht kostet.
            *self.pending_reference.lock().unwrap() = Some(samples);
            return Err(e);
        }
        voices::update_registry(&self.fish_dir());
        Ok(id)
    }

    /// WAV-Datei als Stimme übernehmen. Ohne mitgeliefertes Transkript wird
    /// die Datei für die STT auf 16 kHz mono gewandelt und transkribiert; die
    /// Referenz selbst bleibt das unveränderte Original.
    /// Eine Referenzdatei transkribieren, ohne sie als Stimme anzulegen.
    /// Die Oberflaeche ruft das direkt nach der Dateiwahl auf, damit der
    /// Text zum Nachbessern dasteht, BEVOR gespeichert wird — nicht erst
    /// danach, wenn niemand ihn mehr sieht.
    ///
    /// Nimmt jede Quelle, die `media::ensure_wav` versteht (mp3, m4a, mp4,
    /// …), nicht nur WAV.
    pub fn transcribe_reference_path(&self, path: &str) -> Result<String, String> {
        let (source, _tmp_guard) = crate::media::ensure_wav(std::path::Path::new(path), 44_100)?;
        self.transcribe_reference(&source)
    }

    fn transcribe_reference(&self, wav: &std::path::Path) -> Result<String, String> {
        use tauri::Manager;
        let samples = voices::load_wav_mono_16k(wav)?;
        let tm = self
            .app
            .state::<Arc<crate::managers::transcription::TranscriptionManager>>();
        tm.initiate_model_load();
        tm.transcribe(samples).map_err(|e| {
            format!("Transkription fehlgeschlagen ({e}) — Transkript bitte manuell angeben")
        })
    }

    pub fn import_voice_file(
        &self,
        name: &str,
        wav_path: &str,
        transcript: Option<String>,
    ) -> Result<(String, String), String> {
        use tauri::Manager;
        let id = voices::sanitize_voice_id(name)
            .ok_or_else(|| "Name ergibt keine gültige Stimm-Id".to_string())?;
        // Nicht-WAV-Quellen (mp3, m4a, mp4, …) über ffmpeg in hochwertiges
        // Mono-WAV wandeln; WAV geht unverändert durch.
        let (source, _tmp_guard) =
            crate::media::ensure_wav(std::path::Path::new(wav_path), 44_100)?;
        let transcript = match transcript.filter(|t| !t.trim().is_empty()) {
            Some(t) => t,
            // Normalerweise hat die Oberflaeche schon transkribiert, sobald
            // die Datei gewaehlt war. Dieser Zweig faengt den Rest ab: einen
            // direkten Aufruf, oder eine Oberflaeche, die es nicht tat.
            None if crate::settings::get_settings(&self.app).tts_reference_auto_transcribe => {
                self.transcribe_reference(&source)?
            }
            // Schalter aus heisst: der Text kommt vom Menschen. Eine leere
            // sample.lab waere schlimmer als ein Fehler — Fish Speech wuerde
            // die Stimme dann an gar keinem Text lernen.
            None => {
                return Err(
                    "Transkript fehlt — die automatische Transkription ist ausgeschaltet".into(),
                )
            }
        };
        voices::import_voice(
            &self.fish_dir(),
            &id,
            &source,
            &transcript,
            *self.core.enhance.lock().unwrap(),
        )?;
        voices::update_registry(&self.fish_dir());
        Ok((id, transcript))
    }

    /// Text übersetzen und die Übersetzung sprechen. Die Rückgabe (der
    /// übersetzte Text) kommt sofort; das Sprechen läuft im Hintergrund und
    /// meldet Fehler über die tts-state-changed-Events.
    pub async fn translate_and_speak(
        self: &Arc<Self>,
        text: &str,
        target_lang: &str,
    ) -> Result<String, String> {
        let settings =
            crate::settings::get_settings(&self.app).for_function(crate::settings::FN_READ_ALOUD);
        let translation = crate::translator::translate(&settings, text, target_lang).await?;
        self.speak_in_background(translation.clone());
        Ok(translation)
    }

    /// Text übersetzen — ohne ihn abzuspielen.
    ///
    /// Ob die Grafikkarte gerade dem TTS-Server gehört. Nicht "gehört der
    /// Server uns", sondern "läuft überhaupt einer": ein fremd gestarteter
    /// belegt dieselbe Grafikkarte. Und nur bei einer GPU-Engine (Fish:
    /// needs_gpu) — eine CPU-Engine wie Piper lässt die Grafikkarte frei,
    /// dann dürfen Übersetzung und Auto-Tagging sie nutzen.
    pub fn gpu_busy(&self) -> bool {
        self.core.engine_caps().needs_gpu && self.core.phase() != TtsPhase::Stopped
    }

    /// Bewusst getrennt vom Vorlesen: ein Knopf, der zwei Dinge tut, nimmt
    /// die Entscheidung ab, welches der beiden man wollte. Abspielen gibt es
    /// bereits; hier entsteht nur der Text.
    ///
    /// Zwischengespeichert je Originaltext UND Zielsprache, auf Platte.
    /// Zwischen zwei Sprachen hin und her zu wechseln kostet damit nach dem
    /// ersten Mal nichts mehr — und ein Neustart der App wirft es nicht weg.
    ///
    /// Läuft der Fish-Server, weicht die Übersetzung auf die CPU aus: er hält
    /// rund 17 GB Grafikspeicher, und ein zweites Modell daneben bringt beide
    /// zum Straucheln.
    pub async fn translate_text(
        &self,
        text: &str,
        target_lang: &str,
        page_id: Option<&str>,
        ticket: &str,
    ) -> Result<String, String> {
        let trimmed = text.trim();
        let key = translation_key(trimmed, target_lang);
        let dir = self.uebersetzungs_ordner()?;
        let page_id = page_id.filter(|p| !p.trim().is_empty());
        let ziel = feld::Ziel {
            seite: page_id,
            text: trimmed,
            lang: target_lang,
        };
        let (mut done_rx, nachzutragen) = {
            let mut auftrag = self.translate_job.lock().unwrap();
            let laufend = auftrag
                .as_ref()
                .map(|h| h.tracker.snapshot())
                .filter(|j| j.running);
            let nummer = laufend
                .as_ref()
                .filter(|j| j.text_key == key && j.lang == target_lang)
                .map_or_else(|| ticket.to_string(), |j| j.job_id.clone());
            // Ohne gültige Absicht (abgebrochen, veraltet, doppelt) beginnt nichts.
            feld::KERN.starte(&dir, &ziel, ticket, &nummer)?;
            let ablehnen = |fehler: &str| {
                if let Err(e) = feld::KERN.beende(&dir, &ziel, ticket, Some(fehler)) {
                    log::warn!("translation state not written: {e}");
                }
                Err(fehler.to_string())
            };
            if trimmed.is_empty() {
                return ablehnen("kein Text zum Übersetzen");
            }
            if let Some(hit) = uebersetzung_fuer_start(&dir, page_id, trimmed, target_lang) {
                if let Err(e) = feld::KERN.beende(&dir, &ziel, ticket, None) {
                    log::warn!("translation state not written: {e}");
                }
                drop(auftrag);
                // Der Cache trifft: die Oberfläche bekommt trotzdem den Ablauf
                // start + ein Abschnitt mit dem ganzen Text.
                use crate::translator::TranslateObserver;
                let tracker = Arc::new(
                    crate::translator::JobTracker::new(target_lang, &key).mit_kennung(Some(ticket)),
                );
                tracker.anhaengen(ticket, page_id);
                let observer = TranslateEmitter {
                    app: self.app.clone(),
                    tracker,
                };
                observer.started(&crate::translator::StartInfo {
                    total: 1,
                    chapters: 1,
                    total_chars: trimmed.chars().count(),
                });
                observer.chunk(&crate::translator::ChunkInfo {
                    index: 0,
                    total: 1,
                    chapter: 0,
                    chapters: 1,
                    chapter_title: None,
                    text: hit.clone(),
                    cached: true,
                });
                return Ok(hit);
            }
            match laufend {
                // Läuft schon ein Auftrag für denselben Text und dieselbe Sprache,
                // hängt sich dieser Aufruf daran an (kein Doppelstart).
                Some(job) => {
                    if job.text_key != key || job.lang != target_lang {
                        return ablehnen(
                            "Es läuft bereits eine Übersetzung für einen anderen Text oder eine andere Sprache.",
                        );
                    }
                    let handle = auftrag.as_ref().unwrap();
                    // Beendet er sich gerade, trägt dieser Aufruf sein Ende selbst ein.
                    let angehaengt = handle.tracker.anhaengen(ticket, page_id);
                    (handle.done.clone(), !angehaengt)
                }
                None => {
                    // Modell der Funktion „Vorlesen“ (Fusszeile), sonst das aktive.
                    let settings = crate::settings::get_settings(&self.app)
                        .for_function(crate::settings::FN_READ_ALOUD);
                    let gpu_busy = self.gpu_busy();
                    let tracker = Arc::new(
                        crate::translator::JobTracker::new(target_lang, &key)
                            .mit_kennung(Some(ticket))
                            .for_page(page_id),
                    );
                    tracker.anhaengen(ticket, page_id);
                    crate::translator::TRANSLATE_CANCEL.store(false, Ordering::SeqCst);
                    let (tx, rx) = tokio::sync::watch::channel(None);
                    *auftrag = Some(TranslateJobHandle {
                        tracker: tracker.clone(),
                        done: rx.clone(),
                    });
                    let job = tauri::async_runtime::spawn(run_translate_job(
                        self.app.clone(),
                        settings,
                        trimmed.to_string(),
                        target_lang.to_string(),
                        gpu_busy,
                        key,
                        tracker.clone(),
                        tx,
                    ));
                    // Stirbt der Auftrag durch eine Panik, bliebe er sonst für
                    // immer „laufend“ und blockierte jede weitere Übersetzung.
                    tauri::async_runtime::spawn(async move {
                        if job.await.is_err() {
                            tracker.finish(&Err("Übersetzung unerwartet beendet".to_string()));
                        }
                    });
                    (rx, false)
                }
            }
        };
        let finished = done_rx
            .wait_for(|v| v.is_some())
            .await
            .map_err(|_| "Übersetzung abgebrochen".to_string())?
            .clone();
        let ergebnis = finished.unwrap_or_else(|| Err("Übersetzung abgebrochen".to_string()));
        if nachzutragen {
            let fehler = ergebnis.as_ref().err().map(String::as_str);
            if let Err(e) = feld::KERN.beende(&dir, &ziel, ticket, fehler) {
                log::warn!("translation state not written: {e}");
            }
        }
        ergebnis
    }

    fn uebersetzungs_ordner(&self) -> Result<std::path::PathBuf, String> {
        translation_base(&self.app)
            .map(|b| feld::ordner(&b))
            .ok_or_else(|| "Datenordner für Übersetzungen nicht ermittelbar".to_string())
    }

    /// Eine Ansicht wurde (neu) geladen, siehe [`feld::FeldKern::ansicht_geladen`].
    pub fn ansicht_geladen(&self) -> u32 {
        feld::KERN.ansicht_geladen()
    }

    /// Stand eines Felds, auf dem die Oberfläche aufbaut (lva#1256).
    pub fn korrektur_basis(
        &self,
        page_id: Option<&str>,
        text: &str,
        target_lang: &str,
    ) -> Result<feld::KorrekturBasis, String> {
        let dir = self.uebersetzungs_ordner()?;
        let seite = page_id.filter(|p| !p.trim().is_empty());
        // Seite und Feldstand unter einer Sperre: dazwischen ändert sich nichts.
        let _seiten = crate::commands::pages::lock_lesend()?;
        let platte = match seite {
            Some(p) => crate::commands::pages::original_der_seite(&self.app, p)?,
            None => feld::Platte::OhneSeite,
        };
        let ziel = feld::Ziel {
            seite,
            text: text.trim(),
            lang: target_lang,
        };
        feld::KERN.basis(&dir, &ziel, &platte)
    }

    /// Startabsicht dauerhaft festhalten, bevor die Oberfläche den Start übergibt.
    pub fn translate_intent(
        &self,
        page_id: Option<&str>,
        text: &str,
        target_lang: &str,
        ticket: &str,
        erwartet: u32,
        sitzung: u32,
    ) -> Result<u32, String> {
        let ziel = feld::Ziel {
            seite: page_id.filter(|p| !p.trim().is_empty()),
            text: text.trim(),
            lang: target_lang,
        };
        feld::KERN.absicht(
            &self.uebersetzungs_ordner()?,
            &ziel,
            ticket,
            erwartet,
            sitzung,
        )
    }

    /// Einen eigenen Start zurücknehmen, auch wenn er noch nicht angekommen ist.
    /// Unter derselben Sperre, unter der `translate_text` startet.
    pub fn revoke_translation(
        &self,
        page_id: Option<&str>,
        text: &str,
        target_lang: &str,
        ticket: &str,
    ) -> Result<(), String> {
        let ziel = feld::Ziel {
            seite: page_id.filter(|p| !p.trim().is_empty()),
            text: text.trim(),
            lang: target_lang,
        };
        let dir = self.uebersetzungs_ordner()?;
        let auftrag = self.translate_job.lock().unwrap();
        feld::KERN.widerrufe(&dir, &ziel, ticket)?;
        let job = auftrag.as_ref().map(|h| h.tracker.snapshot());
        // Läuft er schon, endet er nach seinem Block; sonst gibt es nichts zu tun.
        let _ = crate::translator::cancel_job(
            job.as_ref(),
            ticket,
            &crate::translator::TRANSLATE_CANCEL,
        );
        Ok(())
    }

    /// Abbruch des benannten Auftrags (lva#1256). Unter derselben Sperre, unter
    /// der `translate_text` neue Aufträge anlegt: er trifft nie einen späteren.
    pub fn cancel_translation(&self, job_id: &str) -> Result<(), String> {
        let auftrag = self.translate_job.lock().unwrap();
        let job = auftrag.as_ref().map(|h| h.tracker.snapshot());
        crate::translator::cancel_job(job.as_ref(), job_id, &crate::translator::TRANSLATE_CANCEL)
    }

    /// Stand des laufenden oder zuletzt beendeten Übersetzungsauftrags.
    pub fn translate_job(&self) -> Option<crate::translator::TranslateJob> {
        self.translate_job
            .lock()
            .unwrap()
            .as_ref()
            .map(|h| h.tracker.snapshot())
    }

    /// Mit Startkennung: was der Kern über genau diesen Start weiß (`None`:
    /// noch nicht angekommen, nie „beendet“). Ohne: der Auftrag, aber nur wenn
    /// er zu GENAU diesem Text und dieser Sprache gehört (mit Seitenmarken).
    pub fn translate_job_for(
        &self,
        text: &str,
        target_lang: &str,
        kennung: Option<&str>,
        page_id: Option<&str>,
        erwartet: Option<u32>,
    ) -> Option<crate::translator::TranslateJob> {
        let key = translation_key(text.trim(), target_lang);
        let Some(ticket) = kennung else {
            return self
                .translate_job()
                .filter(|job| job.text_key == key && job.lang == target_lang);
        };
        let dir = self.uebersetzungs_ordner().ok()?;
        let ziel = feld::Ziel {
            seite: page_id.filter(|p| !p.trim().is_empty()),
            text: text.trim(),
            lang: target_lang,
        };
        let auftrag = self.translate_job.lock().unwrap();
        let job = auftrag.as_ref().map(|h| h.tracker.snapshot());
        if let Some(j) = job
            .as_ref()
            .filter(|j| j.tickets.iter().any(|t| t == ticket))
        {
            return Some(j.clone());
        }
        let ende = |nummer: Option<String>, fehler: Option<String>| {
            Some(crate::translator::TranslateJob {
                job_id: nummer.unwrap_or_else(|| ticket.to_string()),
                lang: target_lang.to_string(),
                text_key: key.clone(),
                error: fehler,
                tickets: vec![ticket.to_string()],
                ..Default::default()
            })
        };
        match feld::KERN.auskunft(&dir, &ziel, ticket, erwartet) {
            feld::Auskunft::Unbekannt | feld::Auskunft::Beantragt => None,
            // Nur ein Auftrag läuft zur Zeit: ist es ein anderer, endete dieser.
            feld::Auskunft::Laeuft { auftrag } => match job {
                Some(j) if j.job_id == auftrag => Some(j),
                _ => ende(Some(auftrag), None),
            },
            feld::Auskunft::Beendet { auftrag, fehler } => ende(auftrag, fehler),
        }
    }

    /// Übersetzung für diese Seite: zuerst die Korrektur dieser Seite, sonst die maschinelle.
    ///
    /// `Ok(None)` heißt bestätigt nicht vorhanden. Eine Datei, die da ist, sich aber
    /// nicht lesen lässt, ist ein Fehler (lva#1249): Die Oberfläche darf dann weder die
    /// maschinelle Fassung zeigen noch das Feld zum Überschreiben freigeben.
    pub fn cached_translation_for(
        &self,
        page_id: Option<&str>,
        text: &str,
        target_lang: &str,
    ) -> Result<Option<String>, String> {
        // Ohne Datenordner ist nichts bestätigt abwesend (Codex zu lva#1256): sonst
        // gäbe die Oberfläche das Feld frei und eine lesbare Korrektur würde beim
        // nächsten Schreiben ersetzt.
        match translation_base(&self.app) {
            Some(base) => {
                uebersetzung_nachschlagen(&base.join("translations"), page_id, text, target_lang)
            }
            None => Err("Datenordner für Übersetzungen nicht ermittelbar".to_string()),
        }
    }

    /// Eine vom Nutzer korrigierte Uebersetzung ablegen -- an derselben Stelle wie
    /// die maschinelle. Sonst holt die Oberflaeche beim naechsten Sprach- oder
    /// Seitenwechsel die urspruengliche Fassung zurueck und ueberschreibt die
    /// Korrektur (gemeldet 13.10.2026).
    ///
    /// Die Korrektur gehört der Seite (lva#1242): Eine andere Seite mit gleichem Original sieht
    /// sie nicht. Ohne Seite wird nichts abgelegt.
    ///
    /// Geschrieben wird nur, wenn `basis` noch gilt (lva#1256), sonst kommt der
    /// Konflikt zurück und die Oberfläche bietet beide Fassungen an.
    pub fn save_corrected_translation(
        &self,
        page_id: &str,
        text: &str,
        target_lang: &str,
        translation: &str,
        basis: Option<&feld::KorrekturBasis>,
        vorgaenger: &[String],
    ) -> Result<feld::Abgelegt, String> {
        let trimmed = text.trim();
        if page_id.trim().is_empty() {
            return Err("Korrektur ohne Seite wird nicht gespeichert".to_string());
        }
        if trimmed.is_empty() {
            return Err("Korrektur ohne Original wird nicht gespeichert".to_string());
        }
        let dir = self.uebersetzungs_ordner()?;
        // Seite und Feldstand unter einer Sperre: dazwischen ändert sich nichts.
        let _seiten = crate::commands::pages::lock();
        let platte = crate::commands::pages::original_der_seite(&self.app, page_id)?;
        let ziel = feld::Ziel {
            seite: Some(page_id),
            text: trimmed,
            lang: target_lang,
        };
        feld::KERN.ablegen(&dir, &ziel, &platte, translation, basis, vorgaenger)
    }

    /// Übersetzung aus der Zeit vor seitenbezogenen Korrekturen (Fassung v2), falls es
    /// eine gibt. Sie kann eine Korrektur oder eine maschinelle Übersetzung sein; die
    /// Oberfläche bietet sie nur an und ordnet sie erst nach Zustimmung der Seite zu.
    pub fn earlier_translation(
        &self,
        page_id: Option<&str>,
        text: &str,
        target_lang: &str,
    ) -> Option<String> {
        let dir = translation_base(&self.app)?.join("translations");
        fruehere_angebot(&dir, page_id, text, target_lang)
    }

    /// Fassung v2 als Korrektur dieser Seite übernehmen, siehe [`fruehere_uebernehmen`].
    pub fn adopt_earlier_translation(
        &self,
        page_id: &str,
        texts: &[String],
        target_lang: &str,
    ) -> Result<Option<String>, String> {
        let base =
            translation_base(&self.app).ok_or("Datenordner für Übersetzungen nicht ermittelbar")?;
        fruehere_uebernehmen(
            &base.join("translations"),
            page_id,
            texts,
            target_lang,
            || {
                Ok(crate::commands::pages::seiten_ordner(&self.app)?
                    .into_iter()
                    .map(|(id, ordner)| SeitenBeleg {
                        stand: ordner.and_then(|d| seiten_stand(&d)),
                        id,
                    })
                    .collect())
            },
            |dir, ziel, wert| feld::KERN.uebernimm(dir, ziel, wert),
        )
    }

    /// Diktat für das Vorlesefeld: Aufnahme starten.
    ///
    /// Eigener Weg neben `record_translate_*` und `record_voicechange_*`,
    /// weil er als Einziger NUR aufnimmt und transkribiert — kein Übersetzen,
    /// kein Sprechen. Was mit dem Text geschieht, entscheidet danach der
    /// Nutzer.
    pub fn record_dictate_start(&self) -> Result<(), String> {
        use tauri::Manager;
        let tm = self
            .app
            .state::<Arc<crate::managers::transcription::TranscriptionManager>>();
        tm.initiate_model_load();
        let rm = self
            .app
            .state::<Arc<crate::managers::audio::AudioRecordingManager>>();
        rm.try_start_recording(DICTATE_BINDING, crate::audio_toolkit::VadPolicy::Offline)
    }

    /// Diktat beenden: Aufnahme transkribieren und den Text zurückgeben.
    pub async fn record_dictate_stop(&self) -> Result<String, String> {
        use tauri::Manager;
        let rm = self
            .app
            .state::<Arc<crate::managers::audio::AudioRecordingManager>>();
        let generation = rm.cancel_generation();
        let samples = rm
            .stop_recording(DICTATE_BINDING, generation)
            .ok_or("Keine Aufnahme erhalten")?;
        if samples.is_empty() {
            return Err("Aufnahme enthielt keine Sprache".into());
        }
        let tm = self
            .app
            .state::<Arc<crate::managers::transcription::TranscriptionManager>>();
        let transcript = tm
            .transcribe(samples)
            .map_err(|e| format!("Transkription fehlgeschlagen: {e}"))?;
        if transcript.trim().is_empty() {
            return Err("Es wurde keine Sprache erkannt".into());
        }
        Ok(transcript)
    }

    /// Aufnahme für die Sprach-zu-Sprach-Übersetzung starten (VAD wie beim
    /// Diktat; STT-Modell wird parallel geladen).
    pub fn record_translate_start(&self) -> Result<(), String> {
        use tauri::Manager;
        let tm = self
            .app
            .state::<Arc<crate::managers::transcription::TranscriptionManager>>();
        tm.initiate_model_load();
        let rm = self
            .app
            .state::<Arc<crate::managers::audio::AudioRecordingManager>>();
        rm.try_start_recording(TRANSLATE_BINDING, crate::audio_toolkit::VadPolicy::Offline)
    }

    /// Aufnahme beenden: transkribieren, übersetzen, Übersetzung sprechen.
    /// Rückgabe: (Transkript, Übersetzung) — das Sprechen läuft im Hintergrund.
    pub async fn record_translate_stop(
        self: &Arc<Self>,
        target_lang: &str,
    ) -> Result<(String, String), String> {
        use tauri::Manager;
        let rm = self
            .app
            .state::<Arc<crate::managers::audio::AudioRecordingManager>>();
        let generation = rm.cancel_generation();
        let samples = rm
            .stop_recording(TRANSLATE_BINDING, generation)
            .ok_or_else(|| "no translate recording in progress".to_string())?;
        if samples.is_empty() {
            return Err("Aufnahme enthielt keine Sprache".into());
        }
        let tm = self
            .app
            .state::<Arc<crate::managers::transcription::TranscriptionManager>>();
        let transcript = tm
            .transcribe(samples)
            .map_err(|e| format!("Transkription fehlgeschlagen: {e}"))?;
        if transcript.trim().is_empty() {
            return Err("Es wurde keine Sprache erkannt".into());
        }
        let translation = self.translate_and_speak(&transcript, target_lang).await?;
        Ok((transcript, translation))
    }

    /// Stimmwechsler: Aufnahme starten (Kaskade Aufnahme → STT → TTS in der
    /// aktiven Stimme; offline, kein Echtzeit-Effekt).
    pub fn record_voicechange_start(&self) -> Result<(), String> {
        use tauri::Manager;
        let tm = self
            .app
            .state::<Arc<crate::managers::transcription::TranscriptionManager>>();
        tm.initiate_model_load();
        let rm = self
            .app
            .state::<Arc<crate::managers::audio::AudioRecordingManager>>();
        rm.try_start_recording(
            VOICECHANGE_BINDING,
            crate::audio_toolkit::VadPolicy::Offline,
        )
    }

    /// Stimmwechsler-Aufnahme beenden: transkribieren und in der aktiven
    /// Stimme nachsprechen. Rückgabe: das Transkript (Sprechen läuft im
    /// Hintergrund, Fehler kommen über tts-state-changed).
    pub async fn record_voicechange_stop(self: &Arc<Self>) -> Result<String, String> {
        use tauri::Manager;
        let rm = self
            .app
            .state::<Arc<crate::managers::audio::AudioRecordingManager>>();
        let generation = rm.cancel_generation();
        let samples = rm
            .stop_recording(VOICECHANGE_BINDING, generation)
            .ok_or_else(|| "no voice-change recording in progress".to_string())?;
        let tm = self
            .app
            .state::<Arc<crate::managers::transcription::TranscriptionManager>>();
        let transcript = tm
            .transcribe(samples)
            .map_err(|e| format!("Transkription fehlgeschlagen: {e}"))?;
        if transcript.trim().is_empty() {
            return Err("Es wurde keine Sprache erkannt".into());
        }
        self.speak_in_background(transcript.clone());
        Ok(transcript)
    }

    /// Stimmwechsler für eine Audio-/Videodatei (WAV direkt, alles andere
    /// über ffmpeg): transkribieren und in der aktiven Stimme nachsprechen.
    /// Rückgabe: das Transkript.
    pub async fn respeak_file(self: &Arc<Self>, wav_path: &str) -> Result<String, String> {
        use tauri::Manager;
        let (wav_source, _tmp_guard) =
            crate::media::ensure_wav(std::path::Path::new(wav_path), 16_000)?;
        let samples = voices::load_wav_mono_16k(&wav_source)?;
        let tm = self
            .app
            .state::<Arc<crate::managers::transcription::TranscriptionManager>>();
        tm.initiate_model_load();
        let transcript = tm
            .transcribe(samples)
            .map_err(|e| format!("Transkription fehlgeschlagen: {e}"))?;
        if transcript.trim().is_empty() {
            return Err("In der Datei wurde keine Sprache erkannt".into());
        }
        self.speak_in_background(transcript.clone());
        Ok(transcript)
    }

    fn speak_in_background(self: &Arc<Self>, text: String) {
        let manager = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            // speak_text sichert Server (bzw. Cache-Offline-Pfad) selbst.
            if let Err(e) = manager.speak_text(&text).await {
                log::warn!("respeak: speaking failed: {e}");
            }
        });
    }

    /// Text in der aktiven Stimme als Audiodatei synthetisieren (ein Request,
    /// ohne Playback) — der Datei-Export. Format aus `tts_export_format`
    /// (wav/mp3/opus, der Fish-Server encodiert direkt). Bei aktiver
    /// Piper-Engine geht der Export durch die Naht ([`TtsCore::fetch_wav`])
    /// statt durch den Fish-HTTP-Pfad — dieser Weg lief bis Paket E2
    /// komplett an der Engine vorbei und hätte den GPU-Server gestartet.
    pub async fn synthesize_to_file(&self, text: &str, out_path: &str) -> Result<usize, String> {
        self.refresh_from_settings();
        if matches!(
            self.core.engine_kind(),
            TtsEngineKind::Piper | TtsEngineKind::Provider
        ) {
            return self.piper_synthesize_to_file(text, out_path).await;
        }
        self.ensure_server().await?;
        let prepared = {
            let max_chars = *self.core.max_chars.lock().unwrap();
            protocol::prepare_text(text, max_chars).ok_or_else(|| "empty text".to_string())?
        };
        let port = *self.core.port.lock().unwrap();
        let seed = *self.core.seed.lock().unwrap();
        let voice = self.core.voice.lock().unwrap().clone();
        let format = self.core.export_format.lock().unwrap().clone();
        let url = format!("{}/v1/tts", protocol::base_url(port));
        // Derselbe gesprochene Text wie beim Vorlesen (Abkuerzungen ausgeschrieben).
        let spoken = self.core.spoken_text(&EngineImpl::Fish, &prepared.text)?;
        let body = protocol::tts_request_body_in_format(&spoken, seed, voice.as_deref(), &format);
        let resp = self
            .core
            .http
            .post(url)
            .json(&body)
            .timeout(TTS_TIMEOUT)
            .send()
            .await
            .map_err(|e| format!("TTS request failed: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("TTS server answered {}", resp.status()));
        }
        let audio = resp.bytes().await.map_err(|e| e.to_string())?.to_vec();
        if !protocol::looks_like_audio(&audio, &format) {
            return Err(format!("TTS response is not valid {format} audio"));
        }
        std::fs::write(out_path, &audio).map_err(|e| format!("could not write {out_path}: {e}"))?;
        *self.core.last_used.lock().unwrap() = Instant::now();
        Ok(audio.len())
    }

    /// Ein Stück Text mit der eingestellten Engine und Stimme zu WAV im
    /// Speicher (Sprachgespräch): derselbe Weg wie das Vorlesen — Satz-Cache,
    /// Abkürzungen, Anbieter-Guardrails —, nur ohne Wiedergabe und ohne Datei.
    ///
    /// `schutz` nennt die Stücke von `text`, die ein Assistent als Aussprache eingesetzt hat
    /// (lva#556); `Schutz::leer()` für jeden anderen Aufrufer.
    pub async fn synthesize_wav(
        &self,
        text: &str,
        schutz: &Schutz,
        cancel: Option<&Arc<AtomicBool>>,
    ) -> Result<Vec<u8>, String> {
        self.refresh_from_settings();
        self.ensure_engine_ready().await?;
        let wav = self.core.wav_fuer_gespraech(text, schutz, cancel).await?;
        *self.core.last_used.lock().unwrap() = Instant::now();
        Ok(wav)
    }

    /// Einen Text satzweise zu WAV-Stücken im Speicher (Sprachdienst, ADR-0021): dieselbe
    /// Zerlegung, Aufbereitung und derselbe Engine-Weg wie der Datei-Export, aber ohne Datei,
    /// ohne Wiedergabe und **ohne Cache** (kein Lesen, kein Schreiben von Speicher- und
    /// Plattencache). `voice` überschreibt die Stimme, sonst gilt die eingestellte. `cancel`
    /// wird vor und zwischen den Teilschritten geprüft (Abbruch, Widerruf, Verbindungsende).
    pub async fn synthesize_wavs(
        &self,
        raw: &str,
        voice: Option<&str>,
        cancel: &Arc<AtomicBool>,
    ) -> Result<Vec<Vec<u8>>, String> {
        let abgebrochen = || cancel.load(Ordering::Acquire);
        if abgebrochen() {
            return Err(providers::pipeline::CANCELLED_MESSAGE.to_string());
        }
        let max_chars = *self.core.max_chars.lock().unwrap();
        let utterances = self.utterances(raw.trim()).await;
        if utterances.is_empty() {
            return Err("empty text".to_string());
        }
        self.refresh_from_settings();
        self.ensure_engine_ready().await?;
        if abgebrochen() {
            return Err(providers::pipeline::CANCELLED_MESSAGE.to_string());
        }
        self.bind_seed_voice().await;
        let port = *self.core.port.lock().unwrap();
        let seed = *self.core.seed.lock().unwrap();
        let strength = *self.core.enhance.lock().unwrap();
        let flow = *self.core.flow.lock().unwrap();
        let paragraphs = utterance_paragraph_ends(raw.trim(), &utterances);
        let mut out = Vec::new();
        for (index, (sentence, own_voice)) in utterances.iter().enumerate() {
            let Some(part) = protocol::prepare_text(sentence, max_chars) else {
                continue;
            };
            for piece in protocol::split_pauses(&part.text) {
                let protocol::SpeechPart::Speak(text) = piece else {
                    continue;
                };
                if abgebrochen() {
                    return Err(providers::pipeline::CANCELLED_MESSAGE.to_string());
                }
                let chosen = voice.or(own_voice.as_deref());
                let bytes = self
                    .core
                    .fetch_wav_uncached(port, seed, &text, chosen, Some(cancel))
                    .await?;
                out.push(prepare_sentence_audio(bytes, strength, flow));
            }
            // Absatzende: zusätzliche Stille als eigenes Stück, in der
            // Abtastrate des vorigen.
            if paragraphs.get(index).copied().unwrap_or(false) {
                if let Some(rate) = out.last().and_then(|wav| wav_sample_rate(wav)) {
                    out.push(silence_wav(paragraph_extra_ms(flow), rate));
                }
            }
        }
        *self.core.last_used.lock().unwrap() = Instant::now();
        if out.is_empty() {
            return Err("empty text".to_string());
        }
        Ok(out)
    }

    /// Der Piper-Zweig des Datei-Exports: ein Lauf durch die Engine-Naht
    /// (samt Satz-Cache), das Ergebnis als WAV auf die Platte. Andere
    /// Formate encodiert der Fish-Server; Piper kann nur WAV
    /// (`PIPER_CAPS.export_formats`) — dann lieber eine klare Ansage als
    /// eine Datei mit falscher Endung.
    async fn piper_synthesize_to_file(&self, text: &str, out_path: &str) -> Result<usize, String> {
        self.ensure_engine_ready().await?;
        let format = self.core.export_format.lock().unwrap().clone();
        if format != "wav" {
            let engine = if self.core.engine_kind() == TtsEngineKind::Provider {
                "Die gewählte Anbieter-Engine"
            } else {
                "Die Piper-Engine"
            };
            return Err(format!(
                "{engine} exportiert nur WAV — eingestellt ist {format}"
            ));
        }
        let prepared = {
            let max_chars = *self.core.max_chars.lock().unwrap();
            protocol::prepare_text(text, max_chars).ok_or_else(|| "empty text".to_string())?
        };
        let port = *self.core.port.lock().unwrap();
        let seed = *self.core.seed.lock().unwrap();
        let wav = self
            .core
            .fetch_wav(port, seed, &prepared.text, None)
            .await?;
        std::fs::write(out_path, &wav).map_err(|e| format!("could not write {out_path}: {e}"))?;
        *self.core.last_used.lock().unwrap() = Instant::now();
        Ok(wav.len())
    }

    /// Derselbe Satz für jede Stimme — nur so vergleicht man Stimmen und nicht
    /// zwei verschiedene Aufnahmen. Bewusst kurz und vollständig: Klangfarbe,
    /// Tempo und Satzmelodie hört man an einem Satz, nicht an einem Wort.
    pub const DEMO_TEXT: &'static str = "Guten Tag. So klingt diese Stimme:         ein kurzer Satz, damit Sie Klangfarbe, Tempo und Betonung vergleichen können.";

    /// Wo der Compile-Cache von TorchInductor liegen soll.
    ///
    /// Nicht mehr in `%TEMP%`. Dort legt PyTorch ihn von sich aus ab — und
    /// genau dieses Verzeichnis leeren die Windows-Datenträgerbereinigung und
    /// die Speicheroptimierung. Ist der Cache weg, wird aus 25 Sekunden
    /// Aufwärmen ein Vielfaches, ohne dass irgendetwas kaputt wäre.
    ///
    /// Der Name behält das Präfix `torchinductor_`, weil die Reparatur in
    /// [`compile_cache`] nur in solchen Verzeichnissen etwas löscht.
    fn inductor_cache_dir(&self) -> Option<std::path::PathBuf> {
        Some(self.data_base_dir()?.join("torchinductor_cache"))
    }

    /// Basis des App-Datenverzeichnisses (portable-bewusst) — darunter
    /// liegen tts_cache, torchinductor_cache und die Piper-Ablage
    /// (`tts/piper/…`, Vertrag siehe [`piper`]).
    /// Welche Piper-Stimme liest diesen Text statt der gewaehlten? (siehe
    /// `PiperEngine::replacement_voice_id`) Nur bei aktiver Piper-Engine.
    pub fn piper_replacement_for(&self, text: &str) -> Option<String> {
        let settings = crate::settings::get_settings(&self.app);
        if TtsEngineKind::from_setting(&settings.tts_engine) != TtsEngineKind::Piper {
            return None;
        }
        piper::PiperEngine::resolve_auto(
            self.data_base_dir().as_deref(),
            settings.tts_piper_voice.as_deref(),
            settings.tts_piper_auto_language,
        )
        .replacement_voice_id(text)
    }

    fn data_base_dir(&self) -> Option<std::path::PathBuf> {
        use tauri::Manager;
        crate::portable::data_dir()
            .cloned()
            .or_else(|| self.app.path().app_local_data_dir().ok())
    }

    /// Einen vorhandenen Cache aus `%TEMP%` an den neuen Ort holen.
    ///
    /// Ein Umzug statt eines Neuanfangs: das dort liegende Kompilat ist
    /// gemessene 231 MB und mehrere Minuten Rechenzeit wert. Beide Orte
    /// liegen auf demselben Laufwerk, das Umbenennen kostet also nichts.
    ///
    /// Nur, wenn am Ziel noch nichts liegt — ein bestehender Cache wird
    /// niemals überschrieben.
    fn migrate_inductor_cache(&self) {
        let Some(target) = self.inductor_cache_dir() else {
            return;
        };
        if target.exists() {
            return;
        }
        let Some(old) = compile_cache::default_temp_cache_dir() else {
            return;
        };
        if !old.is_dir() {
            return;
        }
        if let Some(parent) = target.parent() {
            if std::fs::create_dir_all(parent).is_err() {
                return;
            }
        }
        match std::fs::rename(&old, &target) {
            Ok(()) => log::info!(
                "Compile-Cache aus {} nach {} verschoben",
                old.display(),
                target.display()
            ),
            // Kein Fehler, der jemanden interessieren muss: dann wird eben
            // neu kompiliert, einmalig.
            Err(e) => log::warn!("Compile-Cache liess sich nicht verschieben: {e}"),
        }
    }

    /// Wohin der Serverprozess seine Ausgabe schreibt. Eine Datei, bei jedem
    /// Start ueberschrieben: interessant ist immer der letzte Versuch.
    fn startup_log_path(&self) -> Option<std::path::PathBuf> {
        use tauri::Manager;
        let base = crate::portable::data_dir()
            .cloned()
            .or_else(|| self.app.path().app_local_data_dir().ok())?;
        std::fs::create_dir_all(&base).ok()?;
        Some(base.join("fish-speech-start.log"))
    }

    /// Wo die Hörproben liegen. Eigenes Verzeichnis neben `tts_cache`, damit
    /// `prune_disk_cache` sie nicht wegräumt — der Cache ist nach Größe
    /// begrenzt, die Hörproben sind wenige Dateien, die bleiben sollen.
    fn demo_dir(&self) -> Option<std::path::PathBuf> {
        use tauri::Manager;
        let base = crate::portable::data_dir()
            .cloned()
            .or_else(|| self.app.path().app_local_data_dir().ok())?;
        let dir = base.join("voice_demos");
        std::fs::create_dir_all(&dir).ok()?;
        Some(dir)
    }

    /// Der Standardstimme eine echte Referenz verschaffen — einmal je Seed.
    ///
    /// Ohne Referenz wuerfelt Fish Speech die Sprecheridentitaet gemeinsam mit
    /// dem Inhalt aus. Der Seed geht zwar bei jeder Anfrage mit, aber jeder
    /// Satz ist eine eigene Anfrage mit eigenem Text — und damit klingt jede
    /// Zeile nach einer anderen Person. Fuer eine Vorlesestimme ist das
    /// unbrauchbar; genau das war die Beobachtung am 20.08.2026.
    ///
    /// Der Ausweg: den Demosatz EINMAL mit diesem Seed erzeugen und das
    /// Ergebnis als Referenz ablegen. Ab da spricht die Standardstimme so
    /// stabil wie eine geklonte — und weil Text und Seed feststehen, ergibt
    /// derselbe Seed auch nach einer Neuinstallation dieselbe Stimme.
    ///
    /// Die Referenz liegt unter `__seed_<seed>` und ist damit aus der
    /// Stimmenliste ausgenommen (siehe `voices::INTERNAL_PREFIX`).
    ///
    /// Rueckgabe: die Referenz-Kennung, oder `None`, wenn sie sich nicht
    /// anlegen liess — dann laeuft alles wie bisher weiter, nur eben
    /// wechselhaft. Ein Vorlesen daran scheitern zu lassen waere schlimmer.
    async fn ensure_seed_reference(&self, port: u16, seed: i64) -> Option<String> {
        let id = voices::seed_voice_id(seed);
        let fish_dir = self.fish_dir();
        if voices::voice_is_complete(&fish_dir, &id) {
            return Some(id);
        }
        let body = protocol::tts_request_body_in_format(Self::DEMO_TEXT, seed, None, "wav");
        let resp = self
            .core
            .http
            .post(format!("{}/v1/tts", protocol::base_url(port)))
            .json(&body)
            .timeout(TTS_TIMEOUT)
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            log::warn!("seed reference: server answered {}", resp.status());
            return None;
        }
        let audio = resp.bytes().await.ok()?.to_vec();
        if !protocol::looks_like_wav(&audio) {
            log::warn!("seed reference: answer was not a WAV");
            return None;
        }
        // Auf denselben Pegel wie jede andere Referenz: die Standardstimme
        // soll sich in einen Dialog einreihen koennen, ohne herauszustechen.
        let audio = normalize_wav_bytes(&audio).unwrap_or(audio);
        let dir = voices::voice_dir(&fish_dir, &id);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            log::warn!("seed reference: could not create {}: {e}", dir.display());
            return None;
        }
        if let Err(e) = std::fs::write(dir.join("sample.wav"), &audio) {
            log::warn!("seed reference: could not write sample: {e}");
            return None;
        }
        if let Err(e) = std::fs::write(dir.join("sample.lab"), Self::DEMO_TEXT.as_bytes()) {
            log::warn!("seed reference: could not write transcript: {e}");
            return None;
        }
        log::info!("Standardstimme fuer Seed {seed} als Referenz {id} festgehalten");
        Some(id)
    }

    /// Die aktuelle Seed-Stimme unter einem Namen festhalten.
    ///
    /// Ein Seed ist fluechtig: wer weiterwuerfelt, verliert die Stimme, die
    /// ihm eben gefiel — und denselben Zahlenwert wiederzufinden ist
    /// aussichtslos. Speichern macht aus dem Wurf eine benannte Stimme, die
    /// in der Auswahl steht wie jede geklonte.
    ///
    /// Umgesetzt als Kopie der Seed-Referenz: `ensure_seed_reference` erzeugt
    /// (oder findet) die interne Referenz dieses Seeds, und die wird unter
    /// dem Namen abgelegt. Kein zweiter Synthese-Weg, der eigene Fehler
    /// haben koennte. Dazu der Seed als Herkunftsvermerk und ein frisches
    /// Stimmen-Register.
    pub async fn save_seed_voice(&self, name: &str) -> Result<String, String> {
        let id = voices::sanitize_voice_id(name)
            .ok_or_else(|| "Der Name ergibt keinen brauchbaren Stimmennamen".to_string())?;
        let fish_dir = self.fish_dir();
        if voices::voice_is_complete(&fish_dir, &id) {
            return Err(format!("Die Stimme '{id}' existiert bereits"));
        }
        self.refresh_from_settings();
        self.ensure_server().await?;
        let port = *self.core.port.lock().unwrap();
        let seed = *self.core.seed.lock().unwrap();
        let source_id = self
            .ensure_seed_reference(port, seed)
            .await
            .ok_or_else(|| "Die Seed-Referenz liess sich nicht erzeugen".to_string())?;
        let source = voices::voice_dir(&fish_dir, &source_id);
        let target = voices::voice_dir(&fish_dir, &id);
        std::fs::create_dir_all(&target)
            .map_err(|e| format!("could not create {}: {e}", target.display()))?;
        for file in ["sample.wav", "sample.lab"] {
            std::fs::copy(source.join(file), target.join(file))
                .map_err(|e| format!("could not copy {file}: {e}"))?;
        }
        voices::write_seed_marker(&fish_dir, &id, seed);
        voices::update_registry(&fish_dir);
        log::info!("Seed {seed} als Stimme '{id}' gespeichert");
        Ok(id)
    }

    /// `core.voice` auf die Seed-Referenz setzen, wenn keine Stimme gewaehlt
    /// ist. Vor jedem Sprechlauf aufgerufen, nachdem der Server steht.
    async fn bind_seed_voice(&self) {
        // Seed-Referenzen sind eine Fish-Faehigkeit (Cloning). Bei anderen
        // Engines laeuft kein Server — der HTTP-Versuch dahinter waere ein
        // sinnloser Fehlschlag je Sprechlauf.
        if self.core.engine_kind() != TtsEngineKind::Fish {
            return;
        }
        if self.core.voice.lock().unwrap().is_some() {
            return;
        }
        let port = *self.core.port.lock().unwrap();
        let seed = *self.core.seed.lock().unwrap();
        if let Some(id) = self.ensure_seed_reference(port, seed).await {
            *self.core.voice.lock().unwrap() = Some(id);
        }
    }

    /// Hörprobe einer Stimme: `DEMO_TEXT`, mit genau dieser Stimme erzeugt und
    /// als WAV zwischengespeichert.
    ///
    /// Erzeugt wird nur beim ersten Mal — und erneut, wenn die Referenzaufnahme
    /// der Stimme jünger ist als die Hörprobe: wer eine Stimme unter demselben
    /// Namen neu aufnimmt, soll nicht die alte hören.
    ///
    /// Anders als `synthesize_to_file` hängt das NICHT an der aktiven Stimme —
    /// man will ja gerade die anderen hören, ohne umzuschalten.
    /// Ablageort und Seed der Hoerprobe einer Stimme.
    ///
    /// Der Seed steckt im Dateinamen der Standardstimme: ein anderer Seed ist
    /// eine andere Stimme, und die alte Probe waere die falsche Person.
    fn demo_target(&self, voice_id: &str) -> Option<(std::path::PathBuf, i64)> {
        let dir = self.demo_dir()?;
        self.refresh_from_settings();
        let seed = *self.core.seed.lock().unwrap();
        let out = if voice_id.trim().is_empty() {
            dir.join(format!("seed-{seed}.wav"))
        } else {
            dir.join(format!("{voice_id}.wav"))
        };
        Some((out, seed))
    }

    fn reference_mtime(&self, voice_id: &str) -> Option<std::time::SystemTime> {
        voices::voice_sample(&self.fish_dir(), voice_id)
            .and_then(|(wav, _)| std::fs::metadata(wav).ok())
            .and_then(|meta| meta.modified().ok())
    }

    /// Ob die abgelegte Hoerprobe noch gilt: sie muss existieren und darf
    /// nicht aelter sein als die Referenzaufnahme — wer eine Stimme unter
    /// demselben Namen neu aufnimmt, soll nicht die alte hoeren.
    fn demo_is_fresh(
        out: &std::path::Path,
        reference_mtime: &Option<std::time::SystemTime>,
    ) -> bool {
        let Some(demo) = std::fs::metadata(out).ok().and_then(|m| m.modified().ok()) else {
            return false;
        };
        match reference_mtime {
            Some(reference) => demo >= *reference,
            None => true,
        }
    }

    /// Die Hoerprobe, wenn sie ohne laufende Engine abspielbar ist.
    ///
    /// Damit kann die Oberflaeche unterscheiden, was sofort klingt und was
    /// erst einen Serverstart kostet — statt beide Faelle hinter demselben
    /// Knopf zu verstecken. Startet nichts und erzeugt nichts.
    pub fn cached_voice_demo(&self, voice_id: &str) -> Option<std::path::PathBuf> {
        let (out, _) = self.demo_target(voice_id)?;
        Self::demo_is_fresh(&out, &self.reference_mtime(voice_id)).then_some(out)
    }

    pub async fn synthesize_voice_demo(
        &self,
        voice_id: &str,
    ) -> Result<std::path::PathBuf, String> {
        let (out, seed) = self
            .demo_target(voice_id)
            .ok_or_else(|| "Kein Ablageort für Hörproben".to_string())?;
        // Leere Kennung = Standardstimme (Seed), die Stimme ohne Referenz.
        // Sie ist so anhörbar wie jede andere — man wählt sie ja gegen die
        // anderen aus, und das geht nur, wenn man sie auch hören kann.
        let reference = (!voice_id.trim().is_empty()).then_some(voice_id);

        if Self::demo_is_fresh(&out, &self.reference_mtime(voice_id)) {
            return Ok(out);
        }

        self.ensure_server().await?;
        let port = *self.core.port.lock().unwrap();
        // Die Standardstimme wird ueber ihre Seed-Referenz angehoert, nicht
        // referenzlos: sonst waere die Hoerprobe eine andere Person als die,
        // die danach vorliest.
        let seed_reference = match reference {
            Some(_) => None,
            None => self.ensure_seed_reference(port, seed).await,
        };
        let reference = reference.or(seed_reference.as_deref());
        // Immer WAV, unabhängig vom Export-Format des Nutzers: die Hörprobe ist
        // ein interner Cache mit vorhersagbarem Namen, kein Liefergegenstand.
        let body = protocol::tts_request_body_in_format(Self::DEMO_TEXT, seed, reference, "wav");
        let resp = self
            .core
            .http
            .post(format!("{}/v1/tts", protocol::base_url(port)))
            .json(&body)
            .timeout(TTS_TIMEOUT)
            .send()
            .await
            .map_err(|e| format!("TTS request failed: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("TTS server answered {}", resp.status()));
        }
        let audio = resp.bytes().await.map_err(|e| e.to_string())?.to_vec();
        if !protocol::looks_like_audio(&audio, "wav") {
            return Err("TTS response is not valid wav audio".to_string());
        }
        // Die Hörprobe ist eine eigene Datei, die ein <audio>-Element abspielt
        // — sie geht den Wiedergabe-Pfad NICHT und bekäme dessen Ausgleich
        // sonst nie. Ausgerechnet die Vorschau, an der man Stimmen
        // vergleicht, wäre damit die einzige ungeregelte Stelle.
        let audio = normalize_wav_bytes(&audio).unwrap_or(audio);
        std::fs::write(&out, &audio)
            .map_err(|e| format!("could not write {}: {e}", out.display()))?;
        *self.core.last_used.lock().unwrap() = Instant::now();
        Ok(out)
    }

    /// Den ganzen Vorlesetext — Dialog eingeschlossen — in EINE Datei
    /// schreiben, statt ihn nur zu hören.
    ///
    /// Das Format bestimmt die Einstellung `tts_export_format`, NICHT die
    /// Endung des Zielpfads: wer MP3 eingestellt hat, bekommt MP3, auch wenn
    /// der Dialog eine `.wav` vorgeschlagen hat. Deshalb kommt der
    /// TATSÄCHLICH geschriebene Pfad zurück — die Oberfläche soll die Datei
    /// anzeigen, die es wirklich gibt.
    ///
    /// `opus` wird vorerst wie `wav` behandelt: einen Opus-Kodierer haben wir
    /// nicht, und der Server liefert Opus nur je SATZ — solche Stücke lassen
    /// sich nicht sauber zu einer Datei zusammensetzen (jedes brächte eigene
    /// Kopfdaten mit). Lieber eine brauchbare WAV als eine kaputte Opus.
    ///
    /// Geht bewusst durch dieselbe Zerlegung wie das Abspielen
    /// (`utterances`), damit die Datei Satz für Satz klingt wie das, was man
    /// vorher gehört hat. Zusammengefügt wird mit `hound`: die Teile kommen
    /// als eigenständige WAVs vom Server, und ein simples Aneinanderhängen der
    /// Bytes ergäbe eine Datei mit Kopfdaten mitten im Ton.
    /// Steht jeder Satz des Exports schon im Cache?
    ///
    /// Geprueft wird mit genau den Texten und Stimmen, mit denen gleich auch
    /// `fetch_wav` gerufen wird — Pausen herausgeloest, Text aufbereitet.
    /// Alles andere waere geraten: ein anderer Schluessel ist ein anderer
    /// Satz, und die Antwort waere wertlos.
    fn export_fully_cached(&self, utterances: &[Utterance], max_chars: u32) -> bool {
        utterances.iter().all(|(sentence, voice)| {
            let Some(part) = protocol::prepare_text(sentence, max_chars) else {
                return true;
            };
            protocol::split_pauses(&part.text)
                .iter()
                .all(|piece| match piece {
                    protocol::SpeechPart::Silence(_) => true,
                    protocol::SpeechPart::Speak(text) => {
                        self.core.has_cached_for(text, voice.as_deref())
                    }
                })
        })
    }

    pub async fn speak_to_file(
        self: &Arc<Self>,
        raw: &str,
        out_path: &str,
    ) -> Result<(usize, String), String> {
        let book_page = self.book_page();
        let max_chars = *self.core.max_chars.lock().unwrap();
        // Der GANZE Text, nicht die ersten `tts_max_chars` Zeichen. Die
        // Grenze schuetzt das Vorlesen davor, sich an einem Monsterdokument
        // festzufahren — bei einer Datei ist sie sinnlos: wer exportiert,
        // will den Text, den er sieht, und nicht dessen erste 5000 Zeichen.
        // Bis v0.9.0 wurde hier stillschweigend abgeschnitten; sichtbar war
        // das nur daran, dass die Datei frueher endete als der Text.
        //
        // Die Grenze gilt weiterhin je SATZ (siehe unten): ein einzelner
        // Satz, der laenger als das Limit ist, waere fuer den Server ein
        // Problem, nicht fuer uns.
        let utterances = self.utterances(raw.trim()).await;
        if utterances.is_empty() {
            return Err("empty text".to_string());
        }
        self.refresh_from_settings();
        // Das Format entscheidet die Einstellung, nicht die vorgeschlagene
        // Dateiendung (siehe `export_target_path`).
        let as_mp3 = self.export_writes_mp3();
        let out_path = self.export_target_path(out_path);
        let out_path = out_path.as_str();
        let bitrate = crate::settings::get_settings(&self.app).tts_export_bitrate;
        // Die Bereitschaft durch die Naht, nicht Fish-hart: die Synthese
        // unten läuft ohnehin über `fetch_wav` durch die aktive Engine —
        // nur der Startpfad war bis Paket E2 auf den Fish-Server verdrahtet
        // (und hätte bei Piper 180 s im Health-Timeout gehangen).
        // Ein Hoerspiel, das man gerade gehoert hat, liegt Satz fuer Satz im
        // Cache. Dann ist der Export reine Dateiarbeit, und die Engine bleibt
        // aus — genau dafuer gibt es den Cache. Dieselbe Entscheidung trifft
        // das Vorlesen seit jeher (`ensure_server_for`); nur der Export ging
        // bisher jedes Mal ueber die Engine.
        let mut engine_started = !self.export_fully_cached(&utterances, max_chars);
        if engine_started {
            self.ensure_engine_ready().await?;
        } else {
            log::info!("export served entirely from cache — no engine needed");
        }
        self.bind_seed_voice().await;
        let mut port = *self.core.port.lock().unwrap();
        let seed = *self.core.seed.lock().unwrap();

        // Eigenes Abbruch-Flag je Lauf; ein neuer Export storniert den alten.
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut slot = self.export_cancel.lock().unwrap();
            slot.store(true, Ordering::Release);
            *slot = cancel.clone();
        }
        let total = utterances.len() as u32;
        self.emit_export_progress(0, total, false);

        // Bei MP3 entsteht die WAV im Speicher und wird am Ende EINMAL
        // kodiert; bei WAV (und dem als WAV behandelten Opus) läuft der Ton
        // wie bisher direkt in die Datei.
        let buffer = as_mp3.then(SharedWavBuffer::default);
        let mut writer: Option<ExportSink> = None;
        let mut written = 0usize;
        // Noch nicht geschriebene Stille und die `spec`, mit der sie
        // geschrieben werden muss (steht erst mit dem ersten Teilstueck fest).
        let mut pending_silence_ms = 0u32;
        let mut last_spec: Option<hound::WavSpec> = None;
        // Lage jedes Satzes in der Datei, zunaechst in geschriebenen Werten:
        // die Abtastrate steht erst mit dem ersten Teilstueck fest.
        let mut marks: Vec<(String, Option<String>, usize, usize)> = Vec::new();
        let flow = *self.core.flow.lock().unwrap();
        let paragraphs = utterance_paragraph_ends(raw.trim(), &utterances);
        for (index, (sentence, voice)) in utterances.iter().enumerate() {
            if cancel.load(Ordering::Acquire) {
                // Halbe Datei ist schlimmer als keine: sie sieht fertig aus.
                drop(writer);
                let _ = std::fs::remove_file(out_path);
                self.emit_export_progress(index as u32, total, true);
                return Err("abgebrochen".to_string());
            }
            let Some(part) = protocol::prepare_text(sentence, max_chars) else {
                continue;
            };
            let mut segment_start = None;
            // Pausen werden vor `fetch_wav` herausgeloest: der Server sieht
            // sie nie und kann sie deshalb auch nicht vorlesen. Die Stille
            // schreiben wir selbst als Nullsamples in den Writer.
            for speech_part in protocol::split_pauses(&part.text) {
                let text = match speech_part {
                    protocol::SpeechPart::Silence(ms) => {
                        // Der Writer entsteht erst mit der `spec` des ersten
                        // gesprochenen Stuecks — eine Pause davor wird
                        // aufgehoben und gleich nach dem Anlegen geschrieben.
                        pending_silence_ms += ms;
                        continue;
                    }
                    protocol::SpeechPart::Speak(text) => text,
                };
                let bytes = match self
                    .core
                    .fetch_wav(port, seed, &text, voice.as_deref())
                    .await
                {
                    Ok(bytes) => bytes,
                    // Die Vorpruefung sagte "alles im Cache", der Abruf sagt
                    // etwas anderes — ein verdraengter Eintrag, ein geleerter
                    // Ordner. Dann eben doch starten, statt den Export mit
                    // einem Fehler abzubrechen.
                    Err(error) if !engine_started => {
                        log::warn!(
                            "export: Cache-Fehlschlag trotz Vorpruefung ({error}) — Engine wird nachtraeglich gestartet"
                        );
                        self.ensure_engine_ready().await?;
                        engine_started = true;
                        port = *self.core.port.lock().unwrap();
                        self.core
                            .fetch_wav(port, seed, &text, voice.as_deref())
                            .await?
                    }
                    Err(error) => return Err(error),
                };
                // Dieselbe Aufbereitung wie beim Hoeren — die Datei soll
                // klingen wie das, was man vorher gehoert hat.
                let strength = *self.core.enhance.lock().unwrap();
                let bytes = prepare_sentence_audio(bytes, strength, flow);
                // Derselbe Ausgleich wie beim Hören: eine exportierte Datei
                // mit wechselnden Stimmen soll nicht lauter und leiser werden.
                let gain = self.core.playback_gain(voice.as_deref(), &bytes);
                let mut reader = hound::WavReader::new(std::io::Cursor::new(bytes))
                    .map_err(|e| format!("Teilstueck nicht lesbar: {e}"))?;
                let spec = reader.spec();
                if writer.is_none() {
                    writer = Some(match &buffer {
                        Some(buffer) => ExportSink::Memory(
                            hound::WavWriter::new(buffer.clone(), spec)
                                .map_err(|e| format!("could not write {out_path}: {e}"))?,
                        ),
                        None => ExportSink::File(
                            hound::WavWriter::create(out_path, spec)
                                .map_err(|e| format!("could not write {out_path}: {e}"))?,
                        ),
                    });
                }
                let sink = writer.as_mut().expect("writer exists");
                let start =
                    sink.write_piece(&mut reader, gain, pending_silence_ms, &mut written)?;
                pending_silence_ms = 0;
                segment_start.get_or_insert(start);
                last_spec = Some(spec);
            }
            marks.push((
                sentence.clone(),
                self.note_voice(voice.as_deref()),
                segment_start.unwrap_or(written),
                written,
            ));
            // Absatzende: die Stille kommt vor das nächste Stück (oder ans
            // Textende) und gehört damit nicht mehr zu diesem Satz.
            if paragraphs.get(index).copied().unwrap_or(false) {
                pending_silence_ms += paragraph_extra_ms(flow);
            }
            self.emit_export_progress(index as u32 + 1, total, false);
        }
        // Pause am Textende: mit der `spec` des letzten Teilstuecks.
        if pending_silence_ms > 0 {
            if let (Some(sink), Some(spec)) = (writer.as_mut(), last_spec) {
                let count =
                    silence_sample_count(pending_silence_ms, spec.sample_rate, spec.channels);
                for _ in 0..count {
                    sink.write_sample(0i16)
                        .map_err(|e| format!("could not write {out_path}: {e}"))?;
                    written += 1;
                }
            }
        }
        writer
            .ok_or_else(|| "nichts zu schreiben".to_string())?
            .finalize()
            .map_err(|e| format!("could not finish {out_path}: {e}"))?;
        if let Some(buffer) = buffer {
            let mp3 = encode::wav_to_mp3(&buffer.take(), bitrate)?;
            std::fs::write(out_path, mp3)
                .map_err(|e| format!("could not write {out_path}: {e}"))?;
        }
        *self.core.last_used.lock().unwrap() = Instant::now();
        // Herkunft neben die Aufnahme legen: aus welchem Text sie entstand
        // und wer sie gesprochen hat. Ohne das ist eine spaetere Korrektur
        // eine Suche im Gedaechtnis.
        notes::write(
            std::path::Path::new(out_path),
            &notes::AudioNote {
                text: raw.trim().to_string(),
                // Die Stimme dieser Engine: bei einem Anbieter seine eigene, nicht eine
                // alte Fish-Stimme aus `tts_voice`.
                voice: match self.core.engine_snapshot() {
                    EngineImpl::Provider(p) => p.voice().map(String::from),
                    _ => self.core.voice.lock().unwrap().clone(),
                },
                seed,
                created_ms: notes::now_ms(),
                // Ohne Abtastrate gibt es keine Zeitmarken — dann bleibt die
                // Liste leer, statt falsche Zeiten zu behaupten.
                segments: last_spec
                    .map(|spec| {
                        marks
                            .iter()
                            .map(|(text, voice, start, end)| notes::AudioSegment {
                                text: text.clone(),
                                voice: voice.clone(),
                                start_ms: notes::samples_to_ms(
                                    *start,
                                    spec.sample_rate,
                                    spec.channels,
                                ),
                                end_ms: notes::samples_to_ms(*end, spec.sample_rate, spec.channels),
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            },
        );
        if let (Some((book, page)), Some(spec)) = (book_page, last_spec) {
            let rate = u64::from(spec.sample_rate) * u64::from(spec.channels);
            if rate > 0 {
                let (spoken, times) = export_timing(marks, rate);
                let _ =
                    crate::library::timeline::record_tts(&self.app, &book, &page, &spoken, &times);
            }
        }
        self.emit_export_progress(total, total, false);
        Ok((written, out_path.to_string()))
    }

    /// Zugriff auf den AppHandle fuer Ereignisse aus Hintergrundlaeufen.
    pub fn app_handle(&self) -> tauri::AppHandle {
        self.app.clone()
    }

    /// Um `delta` Saetze springen und von dort weiterlesen.
    ///
    /// Das Vorlesen ist satzweise aufgebaut, nicht als durchgehender Strom —
    /// ein Sprung um 15 Sekunden gaebe es hier gar nicht. Der Satz ist die
    /// Einheit, in der man sich in vorgelesenem Text bewegt.
    pub async fn speak_seek(self: &Arc<Self>, delta: i32) -> Result<usize, String> {
        let (sentences, paragraphs, target) = {
            let mut guard = self.speak_session.lock().unwrap();
            let session = guard.as_mut().ok_or("nichts zum Springen")?;
            let len = session.sentences.len() as i32;
            let next = (session.position as i32 + delta).clamp(0, (len - 1).max(0));
            session.position = next as usize;
            (
                session.sentences.clone(),
                session.paragraph_ends.clone(),
                next as usize,
            )
        };
        // Die neue Position meldet `run_speak_session` gleich zu Beginn (jeder Lauf
        // tut das). Ohne diese Meldung erfuhr die Oberfläche vom Sprung nichts:
        // ihr "Fortsetzen möglich" hängt am Fortschritt, und der kam sonst nur,
        // wenn ein Satz VOLLSTÄNDIG gespielt wurde. Wer sprang und dann pausierte,
        // bekam beim nächsten Druck auf Play einen Neustart von vorn statt der
        // Fortsetzung an der Sprungmarke.
        self.run_speak_session(sentences, paragraphs, target).await
    }

    /// Tempo und Lautstaerke der laufenden Wiedergabe. Oeffentlich, damit
    /// die Einstellungsbefehle sie SOFORT setzen koennen — sonst wirkt ein
    /// Dreh am Regler erst beim naechsten Satz, weil `refresh_from_settings`
    /// nur zu Beginn eines Sprechlaufs laeuft.
    pub fn controls(&self) -> &Arc<PlaybackControls> {
        &self.core.controls
    }

    /// Sprachfluss sofort setzen (Befehl `change_tts_flow_setting`): gilt ab dem
    /// nächsten aufbereiteten Satz, ohne den laufenden Auftrag anzufassen.
    pub fn set_flow(&self, value: f32) {
        *self.core.flow.lock().unwrap() = flow::SpeechFlow::new(value);
    }

    /// Die aktive Stimme (oder der Seed, der die Standardstimme IST) hat sich
    /// geändert — sofort übernehmen, auch mitten im Vorlesen. Gleicher Weg wie
    /// [`Self::voice_changed`]: der laufende Satz wird zu Ende gespielt, ab dem
    /// nächsten liest die neue Stimme, ohne Neustart der Sitzung. (Früher begann die
    /// Wiedergabe beim aktuellen Satz von vorn; das war ein hörbarer Sprung.)
    ///
    /// Sätze mit ausdrücklicher Stimme (Dialogzeilen wie `olga:`) bleiben
    /// unberührt, solange im Stimmenfeld keine feste Stimme gewählt ist: dort hat
    /// der Text die Stimme bestimmt, nicht die Einstellung.
    pub fn apply_voice_change(self: &Arc<Self>) {
        let manager = Arc::clone(self);
        tauri::async_runtime::spawn(async move { manager.switch_voice().await });
    }

    /// Laufenden Datei-Export abbrechen.
    pub fn cancel_export(&self) {
        self.export_cancel
            .lock()
            .unwrap()
            .store(true, Ordering::Release);
    }

    fn emit_export_progress(&self, position: u32, total: u32, cancelled: bool) {
        use tauri::Emitter;
        let _ = self.app.emit(
            "tts-export-progress",
            serde_json::json!({
                "position": position,
                "total": total,
                "cancelled": cancelled,
            }),
        );
    }

    /// Aktuell konfiguriertes Export-Format ("wav" | "mp3" | "opus") — für
    /// den Save-Dialog des Frontends.
    pub fn export_format(&self) -> String {
        crate::settings::get_settings(&self.app).tts_export_format
    }

    /// Schreibt der Export gerade MP3? Eine Stelle, an der das entschieden
    /// wird — der Rest fragt hier nach.
    pub fn export_writes_mp3(&self) -> bool {
        self.core
            .export_format
            .lock()
            .unwrap()
            .trim()
            .eq_ignore_ascii_case("mp3")
    }

    /// Der Pfad, unter dem der Export WIRKLICH landet.
    ///
    /// Das eingestellte Format bestimmt die Endung, nicht das, was im
    /// Speichern-Dialog stand: eine Datei, die `.wav` heisst und MP3 enthaelt,
    /// luegt ueber ihren Inhalt.
    ///
    /// Diese Regel stand kurzzeitig doppelt im Code — einmal hier und einmal
    /// im Command, der den Pfad sofort zurueckgeben muss, weil der Lauf erst
    /// im Hintergrund faellt. Zwei Kopien derselben Regel laufen irgendwann
    /// auseinander, und dann zeigt die Oberflaeche auf eine Datei, die es
    /// nicht gibt. Deshalb gibt es sie nur noch hier.
    pub fn export_target_path(&self, out_path: &str) -> String {
        if self.export_writes_mp3() {
            std::path::Path::new(out_path)
                .with_extension("mp3")
                .to_string_lossy()
                .into_owned()
        } else {
            out_path.to_string()
        }
    }

    // ------------------------------------------------------------------
    // Hörbuch / Dokument-Vorlesen mit persistentem Fortschritt
    // ------------------------------------------------------------------

    fn reading_store(&self) -> Option<std::sync::Arc<tauri_plugin_store::Store<tauri::Wry>>> {
        use tauri_plugin_store::StoreExt;
        self.app
            .store(crate::portable::store_path(READING_STORE))
            .map_err(|e| log::warn!("reading store unavailable: {e}"))
            .ok()
    }

    fn stored_reading(&self, key: &str) -> Option<ReadingInfo> {
        let value = self.reading_store()?.get(key)?;
        Some(ReadingInfo {
            key: key.to_string(),
            title: value["title"].as_str().unwrap_or(key).to_string(),
            position: value["position"].as_u64().unwrap_or(0) as u32,
            total: value["total"].as_u64().unwrap_or(0) as u32,
            finished: value["finished"].as_bool().unwrap_or(false),
            playing: false,
        })
    }

    fn persist_reading(&self, key: &str, title: &str, position: u32, total: u32) {
        if let Some(store) = self.reading_store() {
            store.set(
                key.to_string(),
                serde_json::json!({
                    "title": title,
                    "position": position,
                    "total": total,
                    "finished": position >= total && total > 0,
                    "updated": chrono::Utc::now().to_rfc3339(),
                }),
            );
        }
    }

    fn emit_reading(&self, info: &ReadingInfo) {
        use tauri::Emitter;
        if let Err(e) = self.app.emit("tts-reading-progress", info.clone()) {
            log::warn!("Could not emit tts-reading-progress: {e}");
        }
    }

    /// Dokument öffnen (txt/md/pdf/docx): Text extrahieren, in Sätze teilen,
    /// gespeicherten Fortschritt übernehmen. Der Eintrag erscheint sofort in
    /// der Bibliotheksliste.
    pub fn reading_open(&self, path: &str) -> Result<ReadingInfo, String> {
        let p = std::path::Path::new(path);
        let text = crate::media::extract_document_text(p)?;
        let sentences = protocol::split_sentences(&text);
        let paragraphs = paragraph_ends(&text, &sentences);
        let total = sentences.len() as u32;
        if total == 0 {
            return Err("Das Dokument enthält keine vorlesbaren Sätze".into());
        }
        let title = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(path)
            .to_string();
        let position = self
            .stored_reading(path)
            .map(|info| state::resume_position(info.position, total))
            .unwrap_or(0);
        *self.reading.lock().unwrap() = Some(ReadingSession {
            key: path.to_string(),
            title: title.clone(),
            sentences,
            paragraph_ends: paragraphs,
        });
        self.persist_reading(path, &title, position, total);
        let info = ReadingInfo {
            key: path.to_string(),
            title,
            position,
            total,
            finished: false,
            playing: false,
        };
        self.emit_reading(&info);
        Ok(info)
    }

    /// Wiedergabe des geöffneten Dokuments ab der gespeicherten Position.
    /// Kehrt sofort zurück; Fortschritt kommt als `tts-reading-progress`.
    pub fn reading_play(self: &Arc<Self>) -> Result<(), String> {
        let update_start = crate::update_gate::pruefe_start(&self.app, crate::update_gate::Grund::Vorlesen)?;
        let (key, title, sentences, paragraphs) = {
            let guard = self.reading.lock().unwrap();
            let session = guard.as_ref().ok_or("kein Dokument geöffnet")?;
            (
                session.key.clone(),
                session.title.clone(),
                session.sentences.clone(),
                session.paragraph_ends.clone(),
            )
        };
        let total = sentences.len() as u32;
        let start = self
            .stored_reading(&key)
            .map(|info| state::resume_position(info.position, total))
            .unwrap_or(0);

        let manager = Arc::clone(self);
        let task_key = key.clone();
        let task_title = title.clone();
        tauri::async_runtime::spawn(async move {
            let _update_start = update_start;
            let (key, title) = (task_key, task_title);
            manager.refresh_from_settings();
            // Bereits synthetisierte Passagen spielen offline — der Server
            // startet nur, wenn noch Sätze fehlen.
            if let Err(e) = manager
                .ensure_server_for(&sentences[(start as usize).min(sentences.len())..])
                .await
            {
                log::error!("reading: server start failed: {e}");
                return;
            }
            // Live-Anzeige des gelesenen Satzes.
            let now_manager = Arc::clone(&manager);
            let now_sentences = sentences.clone();
            let on_playing: OnPlaying = Arc::new(move |idx, timing, piece| {
                emit_sentence_piece(&now_manager.app, "reading", idx, timing, piece, || {
                    now_sentences.get(idx).cloned().unwrap_or_default()
                });
            });
            let cb_manager = Arc::clone(&manager);
            let cb_key = key.clone();
            let cb_title = title.clone();
            let on_played: Arc<dyn Fn(usize) + Send + Sync> = Arc::new(move |idx| {
                let position = idx as u32 + 1;
                cb_manager.persist_reading(&cb_key, &cb_title, position, total);
                cb_manager.emit_reading(&ReadingInfo {
                    key: cb_key.clone(),
                    title: cb_title.clone(),
                    position,
                    total,
                    finished: position >= total,
                    playing: position < total,
                });
            });
            let result = manager
                .core
                .speak_sentence_run_paragraphs(
                    single_voice(sentences),
                    &paragraphs,
                    start as usize,
                    Some(on_playing),
                    Some(on_played),
                    None,
                )
                .await;
            if let Err(e) = result {
                log::warn!("reading: playback ended with error: {e}");
            }
            // Endzustand melden (Pause oder fertig): playing=false.
            if let Some(info) = manager.stored_reading(&key) {
                manager.emit_reading(&info);
            }
        });
        // Startzustand sofort melden.
        self.emit_reading(&ReadingInfo {
            key,
            title,
            position: start,
            total,
            finished: false,
            playing: true,
        });
        Ok(())
    }

    /// Pause = Abbruch des laufenden Sprechens; die Position des letzten
    /// vollständig gehörten Satzes ist bereits persistiert.
    pub fn reading_pause(&self) {
        self.core.cancel_core();
    }

    /// Bibliothek: alle gespeicherten Dokumente mit Fortschritt.
    pub fn reading_list(&self) -> Vec<ReadingInfo> {
        let Some(store) = self.reading_store() else {
            return Vec::new();
        };
        let mut list: Vec<ReadingInfo> = store
            .keys()
            .into_iter()
            .filter_map(|key| self.stored_reading(&key))
            .collect();
        list.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
        list
    }

    /// Fortschritt eines Dokuments auf Anfang zurücksetzen.
    pub fn reading_reset(&self, key: &str) -> Result<(), String> {
        let info = self.stored_reading(key).ok_or("unbekanntes Dokument")?;
        self.persist_reading(key, &info.title, 0, info.total);
        self.emit_reading(&ReadingInfo {
            position: 0,
            finished: false,
            playing: false,
            ..info
        });
        Ok(())
    }

    /// Satzweises Springen im geöffneten Dokument (delta z. B. -1/+1).
    /// Läuft die Wiedergabe, setzt sie an der neuen Position fort.
    pub fn reading_seek(self: &Arc<Self>, delta: i32) -> Result<ReadingInfo, String> {
        let (key, title, total) = {
            let guard = self.reading.lock().unwrap();
            let session = guard.as_ref().ok_or("kein Dokument geöffnet")?;
            (
                session.key.clone(),
                session.title.clone(),
                session.sentences.len() as u32,
            )
        };
        let current = self.stored_reading(&key).map(|i| i.position).unwrap_or(0);
        let new_pos = (i64::from(current) + i64::from(delta)).clamp(0, i64::from(total) - 1) as u32;
        let was_playing = self.core.phase() == TtsPhase::Speaking;
        self.persist_reading(&key, &title, new_pos, total);
        let info = ReadingInfo {
            key,
            title,
            position: new_pos,
            total,
            finished: false,
            playing: was_playing,
        };
        self.emit_reading(&info);
        if was_playing {
            self.core.cancel_core();
            self.reading_play()?;
        }
        Ok(info)
    }

    /// Dokument aus der Bibliothek entfernen (Datei bleibt unberührt).
    pub fn reading_remove(&self, key: &str) -> Result<(), String> {
        if let Some(store) = self.reading_store() {
            store.delete(key.to_string());
        }
        let mut guard = self.reading.lock().unwrap();
        if guard.as_ref().is_some_and(|s| s.key == key) {
            *guard = None;
        }
        Ok(())
    }

    /// Stimme löschen; war sie aktiv, fällt die Auswahl auf die
    /// Seed-Standardstimme zurück.
    pub fn delete_voice_id(&self, id: &str) -> Result<(), String> {
        voices::delete_voice(&self.fish_dir(), id)
            .inspect(|_| voices::update_registry(&self.fish_dir()))?;
        let mut settings = crate::settings::get_settings(&self.app);
        if settings.tts_voice.as_deref() == Some(id) {
            settings.tts_voice = None;
            crate::settings::write_settings(&self.app, settings);
        }
        self.refresh_from_settings();
        Ok(())
    }

    /// Selbsttest-Messpfad: Server sicherstellen, WAV holen (ohne Playback),
    /// Zeiten melden. Rückgabe: (wav, server_start_ms, tts_ms) —
    /// server_start_ms ist 0, wenn ein Server bereits lief. `voice_override`
    /// übersteuert die persistierte Stimme nur für diesen Lauf.
    pub async fn bench_fetch(
        &self,
        text: &str,
        voice_override: Option<&str>,
    ) -> Result<(Vec<u8>, u64, u64), String> {
        self.refresh_from_settings();
        if let Some(voice) = voice_override {
            *self.core.voice.lock().unwrap() = Some(voice.to_string());
        }
        // Der Health-Poll und das "läuft schon"-Konzept gehören zum
        // Fish-Server; bei Piper gibt es keinen Prozess, der schon laufen
        // könnte — dort misst der Startanteil nur den Pfad-Check (~0 ms)
        // und der Fish-Server bleibt aus.
        let fish = self.core.engine_kind() == TtsEngineKind::Fish;
        let already_running = fish && self.core.ensure_server_core().await.is_ok();
        let start = Instant::now();
        if !already_running {
            self.ensure_engine_ready().await?;
        }
        let server_start_ms = if already_running {
            0
        } else {
            start.elapsed().as_millis() as u64
        };

        let prepared = {
            let max_chars = *self.core.max_chars.lock().unwrap();
            protocol::prepare_text(text, max_chars).ok_or_else(|| "empty text".to_string())?
        };
        let port = *self.core.port.lock().unwrap();
        let seed = *self.core.seed.lock().unwrap();
        let tts_start = Instant::now();
        let wav = self
            .core
            .fetch_wav(port, seed, &prepared.text, None)
            .await?;
        let tts_ms = tts_start.elapsed().as_millis() as u64;
        Ok((wav, server_start_ms, tts_ms))
    }

    /// Den Fish-Speech-Server beenden — auch einen, den die App nicht selbst
    /// gestartet hat.
    ///
    /// Frueher hat sie fremde Prozesse grundsaetzlich in Ruhe gelassen. Das ist
    /// als Regel vertretbar, in der Praxis aber unbrauchbar: der Server belegt
    /// rund 17 GB VRAM, und wer ihn einmal von Hand gestartet hat, musste zum
    /// Taskmanager greifen, um seine Grafikkarte zurueckzubekommen.
    ///
    /// Ausweis ist die Gesundheitsantwort auf `/v1/health`. Unter Windows muss
    /// zusaetzlich der Programmpfad zur App oder zur konfigurierten
    /// Fish-Laufzeit gehoeren; sonst bleibt der Portbesitzer unangetastet.
    pub async fn stop_server_any(&self) -> Result<(), String> {
        self.core.cancel_core();

        if self.core.owns_server() {
            self.kill_owned_child();
            self.core.owns_server.store(false, Ordering::Release);
            self.core.set_phase(TtsPhase::Stopped, None);
            return Ok(());
        }

        let port = *self.core.port.lock().unwrap();
        if !self.core.health_ok(port).await {
            // Nichts da, was zu beenden waere — Zustand nur aufraeumen.
            self.core.set_phase(TtsPhase::Stopped, None);
            return Ok(());
        }
        let pid = listening_pid(port)
            .ok_or_else(|| format!("Kein Prozess gefunden, der auf Port {port} lauscht"))?;
        kill_pid(self, pid, port)?;
        log::info!("fish-speech (fremd gestartet, PID {pid}) auf Port {port} beendet");
        self.core.set_phase(TtsPhase::Stopped, None);
        Ok(())
    }

    /// Hart beenden: einen bestaetigten Server auf dem TTS-Port beenden,
    /// auch wenn er nicht mehr gesund ist.
    ///
    /// Ein Server, der beim Starten
    /// hängt oder nicht mehr antwortet, hält trotzdem rund 17 GB VRAM fest,
    /// und der einzige Ausweg war bisher der Taskmanager.
    ///
    /// Rückgabe: was tatsächlich passiert ist, für die Rückmeldung an den
    /// Nutzer — „nichts gefunden" ist ein Ergebnis, kein Fehler.
    pub fn kill_server_hard(&self) -> Result<String, String> {
        // Zuerst: ein laufender Startversuch soll nicht weiterlaufen und
        // hinterher auch nicht wiederholt werden.
        // Erst das Tor (weckt Wartende, verhindert Uebernahme), dann das Flag.
        self.core.start_gate.request_abort();
        self.core.stop_requested.store(true, Ordering::Release);
        self.core.cancel_core();
        let owned = self.core.owns_server();
        if owned {
            self.kill_owned_child();
            self.core.owns_server.store(false, Ordering::Release);
        }
        let port = *self.core.port.lock().unwrap();
        // Auch nach dem eigenen Kind noch auf dem Port nachsehen: ein
        // Serverstart, der zweimal lief, hinterlässt einen Prozess, der uns
        // nicht mehr gehört (beobachtet am 20.08.2026, drei Startzeilen).
        let killed_foreign = match listening_pid(port) {
            Some(pid) => match kill_pid(self, pid, port) {
                Ok(()) => {
                    log::info!("fish-speech auf Port {port} (PID {pid}) hart beendet");
                    true
                }
                Err(e) => {
                    self.core.set_phase(TtsPhase::Stopped, None);
                    return Err(e);
                }
            },
            None => false,
        };
        self.core.set_phase(TtsPhase::Stopped, None);
        Ok(match (owned, killed_foreign) {
            (_, true) => format!("Prozess auf Port {port} beendet"),
            (true, false) => "Eigener Serverprozess beendet".to_string(),
            (false, false) => format!("Kein Prozess auf Port {port} gefunden"),
        })
    }

    /// Nur den selbst gestarteten Prozess beenden (Idle-Watchdog, Herunterfahren).
    pub fn stop_server(&self) {
        // Erst das Tor (weckt Wartende, verhindert Uebernahme), dann das Flag.
        self.core.start_gate.request_abort();
        self.core.stop_requested.store(true, Ordering::Release);
        self.core.cancel_core();
        self.kill_owned_child();
        // Auch das, was uns nicht gehoert: beim Beenden der Anwendung darf
        // kein Serverprozess ueberleben, egal wer ihn gestartet hat. Ein
        // verwaister Prozess haelt 17 GB VRAM, die niemand mehr freigibt —
        // die App kann ihn danach nicht einmal mehr finden.
        //
        // Ausnahme: Windows beendet gerade die Sitzung. Dann scheitert der
        // Start von `netstat` mit 0xc0000142, und Windows zeigt bei jedem
        // Herunterfahren "NETSTAT.EXE - Anwendungsfehler". Einen fremden
        // Server beendet Windows in dieser Lage selbst.
        if !crate::process_guard::session_ending() {
            let port = *self.core.port.lock().unwrap();
            if let Some(pid) = listening_pid(port) {
                if let Err(e) = kill_pid(self, pid, port) {
                    log::warn!("Could not stop server on port {port}: {e}");
                }
            }
        }
        self.core.owns_server.store(false, Ordering::Release);
        self.core.set_phase(TtsPhase::Stopped, None);
    }

    /// Den eigenen Serverprozess beenden — samt seiner Kinder.
    ///
    /// `Child::kill` beendet unter Windows NUR den direkten Prozess. Der
    /// Fish-API-Server startet aber einen Arbeitsprozess, und der haelt das
    /// Modell: gemessen am 21.08.2026 7,92 GB, die nach einem vermeintlich
    /// erfolgreichen Stopp weiterliefen. Deshalb schliesst der gemeinsame
    /// Helfer zuerst den Job und sammelt danach das Kind ein.
    fn kill_owned_child(&self) {
        // KILL_ON_JOB_CLOSE nimmt auch die Compile-Kinder mit.
        let guard = self.child_guard.lock().unwrap().take();
        if let Some(mut child) = self.child.lock().unwrap().take() {
            crate::process_guard::kill_tree(&mut child, guard);
        }
    }

    // ---- Sprecher-Registry (Paket B-S1) ------------------------------------

    /// Die Sprecher der AKTIVEN Engine fuer den Parser: bei einem Anbieter mit
    /// Stimmwechsel die zuletzt gelesene Liste seiner Stimmen
    /// (`ensure_provider_roster`), bei einem Anbieter ohne Stimmwechsel keine, sonst
    /// (Fish, Piper) die aufgenommenen Stimmen der Registry ([`Self::known_speakers`]).
    fn active_speakers(&self) -> Vec<protocol::KnownSpeaker> {
        match self.core.engine_snapshot() {
            EngineImpl::Provider(p) => {
                if !p.caps().voice_switching {
                    return Vec::new();
                }
                match self.provider_roster.lock().unwrap().as_ref() {
                    Some(cache) if cache.provider_id == p.id() => cache
                        .speakers
                        .iter()
                        .map(|speaker| speaker.known(p.id()))
                        .collect(),
                    _ => Vec::new(),
                }
            }
            _ => self.known_speakers(),
        }
    }

    /// Wie eine Stimme in der Herkunftsnotiz einer Aufnahme steht: Fish-Kennungen
    /// unveraendert, ein Sprecher eines Anbieters mit seinem Namen (der Schluessel
    /// `provider:<anbieter>:<stimme>` sagt dem Leser nichts).
    fn note_voice(&self, voice: Option<&str>) -> Option<String> {
        let voice = voice?;
        if !providers::speakers::is_provider_key(voice) {
            return Some(voice.to_string());
        }
        let held = self.provider_roster.lock().unwrap();
        let name = held.as_ref().and_then(|cache| {
            providers::speakers::name_of_key(&cache.provider_id, &cache.speakers, voice)
        });
        Some(name.map_or_else(|| voice.to_string(), String::from))
    }

    /// Die Sprecher des aktiven Anbieters lesen, falls er Stimmen wechseln kann und
    /// die gehaltene Liste fehlt oder veraltet ist (Konfiguration geaendert, nach
    /// [`ROSTER_TTL`]). Ein Anbieter, der nicht antwortet, haelt den Auftrag nicht
    /// auf: nach der Frist des Anbieters bleibt die letzte bekannte Liste (oder keine)
    /// und der naechste Versuch kommt erst nach [`ROSTER_RETRY`].
    ///
    /// Sichtbar sind dieselben Stimmen wie im Vorlesen-Dropdown (Auswahl "im Vorlesen
    /// anzeigen", die gewaehlte Stimme bleibt). Gibt die Liste zurueck, die der Parser
    /// jetzt benutzt (leer fuer Fish, Piper und Anbieter ohne Stimmwechsel).
    pub(crate) async fn ensure_provider_roster(&self) -> Vec<providers::speakers::ProviderSpeaker> {
        let EngineImpl::Provider(p) = self.core.engine_snapshot() else {
            return Vec::new();
        };
        if !p.caps().voice_switching {
            return Vec::new();
        }
        let config_key = p.cache_tag_for(None);
        {
            let held = self.provider_roster.lock().unwrap();
            if let Some(cache) = held.as_ref() {
                if cache.is_fresh(p.id(), &config_key, Instant::now()) {
                    return cache.speakers.clone();
                }
            }
        }
        let tts_providers = crate::settings::get_settings(&self.app).tts_providers;
        let visible = tts_providers.visible_voices.get(p.id()).cloned();
        let names = tts_providers.voice_names_of(p.id()).cloned();
        let read = match p.list_voices().await {
            Ok(voices) => Some(providers::speakers::build_roster_named(
                &voices,
                visible.as_ref(),
                p.voice(),
                names.as_ref(),
            )),
            Err(error) => {
                log::info!(
                    "Stimmenliste von '{}' nicht gelesen ({:?}): {}",
                    p.id(),
                    error.kind,
                    error.message
                );
                None
            }
        };
        let mut held = self.provider_roster.lock().unwrap();
        let next = providers::speakers::RosterCache::after_read(
            held.as_ref(),
            p.id(),
            &config_key,
            read,
            Instant::now(),
        );
        let speakers = next.speakers.clone();
        *held = Some(next);
        speakers
    }

    /// Die Sprecher des aktiven Anbieters fuer die Oberflaeche (Befehl
    /// `tts_provider_speakers`): genau die Liste, die auch der Parser benutzt. Leer
    /// bei Fish, Piper und Anbietern ohne Stimmwechsel.
    pub(crate) async fn provider_speakers(&self) -> Vec<providers::speakers::ProviderSpeaker> {
        self.refresh_from_settings();
        self.ensure_provider_roster().await
    }

    /// Die gehaltene Liste verwerfen: Auswahl "im Vorlesen anzeigen", gewaehlte
    /// Stimme oder Konfiguration eines Anbieters haben sich geaendert.
    pub(crate) fn invalidate_provider_roster(&self) {
        *self.provider_roster.lock().unwrap() = None;
    }

    /// Alle bekannten Sprecher fuer den Sprecher-Parser
    /// (`protocol::split_speaker_segments`): id und Anzeigename als Namen,
    /// gegen die ein `<Name>`/`Name:`-Marker im Vorlesetext abgeglichen wird.
    /// Nur nicht-interne Stimmen (siehe `voices::list_voices`).
    pub fn known_speakers(&self) -> Vec<protocol::KnownSpeaker> {
        let fish_dir = self.fish_dir();
        voices::list_voices(&fish_dir)
            .into_iter()
            .map(|id| {
                let meta = registry::read_meta(&fish_dir, &id);
                protocol::KnownSpeaker {
                    names: vec![id.clone(), meta.display_name],
                    id,
                }
            })
            .collect()
    }

    /// Alle Stimmen samt Metadaten, Herkunft und Avatar-Pfad — Grundlage der
    /// Stimmenuebersicht.
    pub fn list_voice_infos(&self) -> Vec<registry::VoiceInfo> {
        let fish_dir = self.fish_dir();
        voices::list_voices(&fish_dir)
            .into_iter()
            .map(|id| {
                let meta = registry::read_meta(&fish_dir, &id);
                let origin = match voices::read_seed_marker(&fish_dir, &id) {
                    Some(seed) => registry::VoiceOrigin::Seed(seed),
                    None => registry::VoiceOrigin::Recording,
                };
                let avatar_path =
                    voices::avatar_path(&fish_dir, &id).map(|p| p.to_string_lossy().into_owned());
                registry::VoiceInfo {
                    id,
                    meta,
                    origin,
                    avatar_path,
                }
            })
            .collect()
    }

    /// Metadaten einer Stimme lesen (Default, falls keine `meta.json`
    /// existiert). Lehnt Pfad-Traversal UND unbekannte Stimmen ab — siehe
    /// `registry::require_known_voice`.
    pub fn get_voice_meta(&self, id: &str) -> Result<registry::VoiceMeta, String> {
        registry::get_voice_meta_checked(&self.fish_dir(), id)
    }

    /// Metadaten einer Stimme validieren und speichern.
    pub fn set_voice_meta(&self, id: &str, meta: registry::VoiceMeta) -> Result<(), String> {
        registry::set_voice_meta_checked(&self.fish_dir(), id, meta)
    }

    /// Avatar-Datei einer Stimme setzen/ersetzen (und `meta.avatar`
    /// mitfuehren). `ext` ohne Punkt (`png`/`webp`/`jpg`). Bytes kommen roh
    /// (kein Base64 — siehe `voices::save_avatar`).
    pub fn set_voice_avatar(&self, id: &str, bytes: Vec<u8>, ext: &str) -> Result<(), String> {
        registry::set_voice_avatar_checked(&self.fish_dir(), id, &bytes, ext)
    }

    /// Avatar-Datei einer Stimme entfernen (und `meta.avatar` zuruecksetzen,
    /// falls er ein Bild war).
    pub fn clear_voice_avatar(&self, id: &str) -> Result<(), String> {
        registry::clear_voice_avatar_checked(&self.fish_dir(), id)
    }

    /// Die einbehaltene Referenzaufnahme (siehe `record_reference_stop`) als
    /// Stil-Referenz einer Stimme speichern und in ihrer `meta.json`
    /// eintragen (ersetzt einen vorhandenen Stil gleicher `style_id`).
    ///
    /// Anders als beim Speichern der Hauptreferenz gibt es hier keinen
    /// Zwischenschritt zum Nachbearbeiten des Transkripts durch den Nutzer:
    /// die STT laeuft genau hier, einmalig. Schlaegt sie fehl, bleibt das
    /// Transkript leer — und `save_voice` lehnt eine leere Transkription ab,
    /// genau wie bei jeder anderen Referenz.
    pub fn save_style_reference(
        &self,
        voice: &str,
        style_id: &str,
        name: &str,
    ) -> Result<(), String> {
        use tauri::Manager;
        let fish_dir = self.fish_dir();
        // Traversal-/Existenzschutz fuer BEIDE Kennungen, ALS ALLERERSTES —
        // per tempdir-Test in registry.rs belegt (`resolve_style_target`),
        // dass ein Fehler hier `pending_reference` unangetastet laesst:
        // diese Zeile kommt vor jedem Zugriff darauf.
        let (voice, style_id) = registry::resolve_style_target(&fish_dir, voice, style_id)?;
        let samples = self
            .pending_reference
            .lock()
            .unwrap()
            .take()
            .ok_or_else(|| "keine Referenzaufnahme vorhanden".to_string())?;
        let tm = self
            .app
            .state::<Arc<crate::managers::transcription::TranscriptionManager>>();
        let transcript = tm.transcribe(samples.clone()).unwrap_or_default();
        let reference = match voices::save_style_voice(
            &fish_dir,
            &voice,
            &style_id,
            &samples,
            &transcript,
            *self.core.enhance.lock().unwrap(),
        ) {
            Ok(reference) => reference,
            Err(e) => {
                *self.pending_reference.lock().unwrap() = Some(samples);
                return Err(e);
            }
        };
        let mut meta = registry::read_meta(&fish_dir, &voice);
        meta.styles.retain(|s| s.id != style_id);
        meta.styles.push(registry::VoiceStyle {
            id: style_id,
            name: name.to_string(),
            tags: Vec::new(),
            reference: Some(reference),
        });
        registry::write_meta(&fish_dir, &voice, &meta)
    }

    /// Einen Stil samt seiner Referenzaufnahme entfernen.
    pub fn delete_style(&self, voice: &str, style_id: &str) -> Result<(), String> {
        registry::delete_style_checked(&self.fish_dir(), voice, style_id)
    }

    /// Referenzaufnahme einer gespeicherten Stimme auf die Lautstaerke-
    /// Heuristik hin analysieren (siehe `registry::analyze_reference`).
    pub fn analyze_reference(&self, voice: &str) -> Result<registry::ReferenceAnalysis, String> {
        registry::analyze_stored_reference(&self.fish_dir(), voice)
    }

    /// Wie `analyze_reference`, aber fuer die noch nicht gespeicherte,
    /// einbehaltene Aufnahme (`pending_reference`) — fuer die Vorschau VOR
    /// dem Speichern einer neuen Stimme.
    pub fn analyze_pending_reference(&self) -> Result<registry::ReferenceAnalysis, String> {
        let samples = self
            .pending_reference
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| "keine Referenzaufnahme vorhanden".to_string())?;
        Ok(registry::analyze_reference(&samples, 16_000))
    }

    /// Hoerprobe eines beliebigen Seeds, ohne ihn als Stimme zu sichern —
    /// Verallgemeinerung von `ensure_seed_reference`/`synthesize_voice_demo`
    /// mit explizitem Seed statt dem eingestellten. Liefert die WAV-Bytes
    /// direkt, ohne sie im Hoerproben-Cache abzulegen: der Aufrufer
    /// entscheidet erst danach, ob dieser Seed ueberhaupt eine Stimme wird.
    pub async fn seed_preview(&self, seed: i64) -> Result<Vec<u8>, String> {
        self.refresh_from_settings();
        self.ensure_server().await?;
        let port = *self.core.port.lock().unwrap();
        let body = protocol::tts_request_body_in_format(Self::DEMO_TEXT, seed, None, "wav");
        let resp = self
            .core
            .http
            .post(format!("{}/v1/tts", protocol::base_url(port)))
            .json(&body)
            .timeout(TTS_TIMEOUT)
            .send()
            .await
            .map_err(|e| format!("TTS request failed: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("TTS server answered {}", resp.status()));
        }
        let audio = resp.bytes().await.map_err(|e| e.to_string())?.to_vec();
        if !protocol::looks_like_wav(&audio) {
            return Err("TTS response is not a WAV file".to_string());
        }
        Ok(normalize_wav_bytes(&audio).unwrap_or(audio))
    }

    /// Wie `save_seed_voice`, aber mit explizitem Seed (statt dem
    /// eingestellten) und mit `VoiceMeta` statt bloss einem Namen — die
    /// Metadaten werden vor dem Speichern validiert.
    pub async fn save_seed_voice_v2(
        &self,
        seed: i64,
        display_name: &str,
        meta: registry::VoiceMeta,
    ) -> Result<String, String> {
        let id = voices::sanitize_voice_id(display_name)
            .ok_or_else(|| "Der Name ergibt keinen brauchbaren Stimmennamen".to_string())?;
        let fish_dir = self.fish_dir();
        if voices::voice_is_complete(&fish_dir, &id) {
            return Err(format!("Die Stimme '{id}' existiert bereits"));
        }
        let others = registry::other_voice_names(&fish_dir, Some(&id));
        registry::validate_meta(&meta, &others)?;

        self.refresh_from_settings();
        self.ensure_server().await?;
        let port = *self.core.port.lock().unwrap();
        let source_id = self
            .ensure_seed_reference(port, seed)
            .await
            .ok_or_else(|| "Die Seed-Referenz liess sich nicht erzeugen".to_string())?;
        let source = voices::voice_dir(&fish_dir, &source_id);
        let target = voices::voice_dir(&fish_dir, &id);
        std::fs::create_dir_all(&target)
            .map_err(|e| format!("could not create {}: {e}", target.display()))?;
        for file in ["sample.wav", "sample.lab"] {
            if let Err(e) = std::fs::copy(source.join(file), target.join(file)) {
                // Unvollstaendiges Verzeichnis nicht stehen lassen — sonst
                // meldet `voice_is_complete` beim naechsten Versuch
                // faelschlich "existiert bereits" fuer eine Stimme, die nie
                // fertig wurde.
                let _ = std::fs::remove_dir_all(&target);
                return Err(format!("could not copy {file}: {e}"));
            }
        }
        voices::write_seed_marker(&fish_dir, &id, seed);
        registry::write_meta(&fish_dir, &id, &meta)?;
        voices::update_registry(&fish_dir);
        log::info!("Seed {seed} als Stimme '{id}' (mit Metadaten) gespeichert");
        Ok(id)
    }

    // ---- Stimmen-Baukasten (Etappe 1) --------------------------------------

    /// Kandidaten fuer einen Entwurf erzeugen: je Kandidat ein zufaelliger
    /// Seed, derselbe Probesatz. Nach JEDEM fertigen Kandidaten wird der
    /// Entwurf geschrieben — bricht der Lauf ab (Abbruch, Absturz,
    /// Serverfehler), bleibt alles bereits Gewuerfelte erhalten.
    ///
    /// Der Seed ist der einzige Regler fuer die Stimmidentitaet (Fish-Speech
    /// kennt keine Konditionierung auf eine Beschreibung) — deshalb ist das
    /// Wuerfeln hier der Kern und nicht ein Beiwerk.
    pub async fn builder_generate(
        &self,
        draft_id: &str,
        count: usize,
        mut cancel: tokio::sync::watch::Receiver<bool>,
        mut on_candidate: impl FnMut(usize, usize, &builder::Candidate),
    ) -> Result<builder::BuilderDraft, String> {
        let fish_dir = self.fish_dir();
        let mut draft = builder::load_draft(&fish_dir, draft_id)?;
        if draft.probe_text.trim().is_empty() {
            return Err("Ohne Probesatz gibt es nichts zu sprechen".to_string());
        }
        self.refresh_from_settings();
        self.ensure_server().await?;
        let port = *self.core.port.lock().unwrap();
        let dir = builder::draft_dir(&fish_dir, draft_id);
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("could not create {}: {e}", dir.display()))?;

        // Die Tags des Entwurfs gehoeren in den Probesatz: die Prosodie der
        // Referenz uebertraegt sich beim Klonen, ein "[slow]" hier wirkt also
        // auf die spaetere Stimme, nicht nur auf diese eine Aufnahme.
        let mut text = String::new();
        for tag in &draft.tags {
            text.push('[');
            text.push_str(tag);
            text.push_str("] ");
        }
        text.push_str(&draft.probe_text);

        for index in 0..count {
            if *cancel.borrow_and_update() {
                break;
            }
            // Zufall ohne `rand`: die unteren Bits einer ULID sind der
            // Zufallsanteil, und `ulid` ist im Projekt bereits Abhaengigkeit.
            let seed: i64 = (ulid::Ulid::new().0 as u32) as i64;
            let body = protocol::tts_request_body_in_format(&text, seed, None, "wav");
            let resp = self
                .core
                .http
                .post(format!("{}/v1/tts", protocol::base_url(port)))
                .json(&body)
                .timeout(TTS_TIMEOUT)
                .send()
                .await
                .map_err(|e| format!("Kandidat {} nicht erzeugt: {e}", index + 1))?;
            if !resp.status().is_success() {
                return Err(format!(
                    "Kandidat {} nicht erzeugt: Server antwortete {}",
                    index + 1,
                    resp.status()
                ));
            }
            let audio = resp
                .bytes()
                .await
                .map_err(|e| format!("Kandidat {} unvollstaendig: {e}", index + 1))?
                .to_vec();
            if !protocol::looks_like_wav(&audio) {
                return Err(format!("Kandidat {} war kein WAV", index + 1));
            }
            let audio = normalize_wav_bytes(&audio).unwrap_or(audio);
            let file = format!("cand_{seed}.wav");
            std::fs::write(dir.join(&file), &audio)
                .map_err(|e| format!("Kandidat {} nicht gespeichert: {e}", index + 1))?;
            let candidate = builder::Candidate {
                seed,
                file,
                created_at: chrono::Utc::now().timestamp(),
                source: builder::CandidateSource::Seed,
            };
            draft.candidates.push(candidate.clone());
            draft.updated_at = chrono::Utc::now().timestamp();
            // Erst die Datei, dann der Entwurf: ein Absturz dazwischen laesst
            // eine verwaiste WAV zurueck (harmlos), nie einen Entwurf, der auf
            // eine fehlende Datei zeigt.
            builder::save_draft(&fish_dir, &draft)?;
            on_candidate(index + 1, count, &candidate);
        }
        Ok(draft)
    }

    /// Einen Kandidaten zum Anhoeren liefern — mit dem aktuellen Tiefe-Regler
    /// des Entwurfs. Die Original-WAV bleibt unveraendert liegen, damit der
    /// Regler beliebig oft neu gestellt werden kann, ohne neu zu wuerfeln.
    pub fn builder_candidate_wav(&self, draft_id: &str, seed: i64) -> Result<Vec<u8>, String> {
        let fish_dir = self.fish_dir();
        let draft = builder::load_draft(&fish_dir, draft_id)?;
        let candidate = draft
            .candidates
            .iter()
            .find(|c| c.seed == seed)
            .ok_or_else(|| format!("Kandidat {seed} gehoert nicht zu diesem Entwurf"))?;
        let path = builder::draft_dir(&fish_dir, draft_id).join(&candidate.file);
        let raw =
            std::fs::read(&path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
        apply_depth(&raw, draft.depth).ok_or_else(|| "Kandidat liess sich nicht lesen".to_string())
    }

    /// Eine WAV-Datei als Kandidat in einen Entwurf holen (Etappe 2).
    ///
    /// Derselbe Weg wie `builder_generate`, nur ohne Server: zuschneiden,
    /// auf denselben Pegel bringen wie jede andere Referenz
    /// (`ensure_seed_reference` tut nichts anderes), als `cand_<kennzahl>.wav`
    /// in den Entwurfsordner schreiben, dann den Entwurf sichern — erst die
    /// Datei, dann der Entwurf, damit nie ein Entwurf auf eine fehlende Datei
    /// zeigt.
    ///
    /// `start_sec`/`end_sec` schneiden zu; `0.0/0.0` nimmt die ganze Datei.
    /// Ueber `MAX_REFERENCE_SEC` wird gekappt (siehe dort).
    pub fn builder_add_wav(
        &self,
        draft_id: &str,
        wav_path: &str,
        start_sec: f32,
        end_sec: f32,
    ) -> Result<builder::BuilderDraft, String> {
        let fish_dir = self.fish_dir();
        let mut draft = builder::load_draft(&fish_dir, draft_id)?;
        let path = std::path::Path::new(wav_path);
        let raw =
            std::fs::read(path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
        if !protocol::looks_like_wav(&raw) {
            return Err(format!("{} ist keine brauchbare WAV-Datei", path.display()));
        }
        let trimmed = trim_wav_bytes(&raw, start_sec, end_sec)
            .ok_or_else(|| format!("{} liess sich nicht lesen", path.display()))?;
        let audio = normalize_wav_bytes(&trimmed).unwrap_or(trimmed);

        // Kennzahl statt Seed: dieser Kandidat ist nicht gewuerfelt und
        // nicht reproduzierbar. Die Zahl adressiert ihn nur — gewonnen wie
        // in `builder_generate` aus dem Zufallsanteil einer ULID.
        let key: i64 = (ulid::Ulid::new().0 as u32) as i64;
        // Was im eigenen Datenverzeichnis liegt, hat die App selbst
        // aufgenommen; alles andere hat der Nutzer von aussen gewaehlt. Fuer
        // die Verarbeitung macht es keinen Unterschied — beide tragen keinen
        // Seed —, aber die Oberflaeche darf sagen, woher es kam.
        let source = if path.starts_with(&fish_dir) {
            builder::CandidateSource::Recording
        } else {
            builder::CandidateSource::Import
        };
        let dir = builder::draft_dir(&fish_dir, draft_id);
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("could not create {}: {e}", dir.display()))?;
        let file = format!("cand_{key}.wav");
        std::fs::write(dir.join(&file), &audio)
            .map_err(|e| format!("Kandidat nicht gespeichert: {e}"))?;
        draft.candidates.push(builder::Candidate {
            seed: key,
            file,
            created_at: chrono::Utc::now().timestamp(),
            source,
        });
        draft.updated_at = chrono::Utc::now().timestamp();
        builder::save_draft(&fish_dir, &draft)?;
        Ok(draft)
    }

    /// Den gewaehlten Kandidaten als Stimme speichern.
    ///
    /// Bewusst dieselbe Strecke wie `save_seed_voice_v2` — nur die Quelle der
    /// WAV ist eine andere: Kandidat statt Seed-Referenz. Zwei Speicherwege
    /// wuerden garantiert auseinanderlaufen.
    pub async fn builder_commit(
        &self,
        draft_id: &str,
        meta: registry::VoiceMeta,
    ) -> Result<String, String> {
        let fish_dir = self.fish_dir();
        let draft = builder::load_draft(&fish_dir, draft_id)?;
        let seed = draft
            .selected
            .ok_or_else(|| "Kein Kandidat gewaehlt".to_string())?;
        let id = voices::sanitize_voice_id(&meta.display_name)
            .ok_or_else(|| "Der Name ergibt keinen brauchbaren Stimmennamen".to_string())?;
        if voices::voice_is_complete(&fish_dir, &id) {
            return Err(format!("Die Stimme '{id}' existiert bereits"));
        }
        let others = registry::other_voice_names(&fish_dir, Some(&id));
        registry::validate_meta(&meta, &others)?;

        let audio = self.builder_candidate_wav(draft_id, seed)?;
        let target = voices::voice_dir(&fish_dir, &id);
        std::fs::create_dir_all(&target)
            .map_err(|e| format!("could not create {}: {e}", target.display()))?;
        // Vollstaendig oder gar nicht — die Regel aus `save_seed_voice_v2`:
        // ein halbes Verzeichnis meldet beim naechsten Versuch faelschlich
        // "existiert bereits".
        if let Err(e) = std::fs::write(target.join("sample.wav"), &audio) {
            let _ = std::fs::remove_dir_all(&target);
            return Err(format!("could not write sample.wav: {e}"));
        }
        if let Err(e) = std::fs::write(target.join("sample.lab"), draft.probe_text.as_bytes()) {
            let _ = std::fs::remove_dir_all(&target);
            return Err(format!("could not write sample.lab: {e}"));
        }
        // Der Seed-Vermerk nur fuer einen gewuerfelten Kandidaten: bei einem
        // eingespielten stuende in `seed.txt` eine Kennzahl, die nichts
        // reproduziert — eine Zusage, die die Datei nicht halten kann.
        if let Some(seed) = builder::seed_marker_for(&draft) {
            voices::write_seed_marker(&fish_dir, &id, seed);
        }
        registry::write_meta(&fish_dir, &id, &meta)?;
        voices::update_registry(&fish_dir);
        builder::delete_draft(&fish_dir, draft_id)?;
        log::info!("Baukasten: Entwurf {draft_id} als Stimme '{id}' gespeichert");
        Ok(id)
    }
}

/// Nutzlast von `tts-speak-progress`: `position` = vollständig gesprochene Sätze
/// (bei einem Start also die Startposition), `total` = Zahl aller Sätze der
/// Sitzung.
fn speak_progress_payload(position: usize, total: usize) -> serde_json::Value {
    serde_json::json!({ "position": position as u32, "total": total as u32 })
}

/// Ob die Sprechermarker im Skript die Stimme schalten: nur mit einer
/// Engine, die Stimmen wechseln kann, UND bei "Skript mit Sprechern"
/// (keine feste Stimme gewaehlt). Sonst liest die gewaehlte Stimme alles.
fn speaker_markers_apply(voice_switching: bool, single_voice: bool) -> bool {
    voice_switching && !single_voice
}

/// Den Vorlesetext in Saetze samt Stimme zerlegen (rein): je Sprecherabschnitt
/// getrennt, damit ein Satz nie zwei Sprecher enthaelt. `markers_apply` (siehe
/// [`speaker_markers_apply`]): ohne es fallen alle `<…>`-Kandidaten weg, und der Text
/// laeuft in der einen eingestellten Stimme. Ein Marker ohne passenden Sprecher wird
/// gestrichen und schaltet auf die eingestellte Stimme (`None`) zurueck.
fn split_utterances(
    text: &str,
    speakers: &[protocol::KnownSpeaker],
    markers_apply: bool,
) -> Vec<Utterance> {
    let stripped;
    let text = if markers_apply {
        text
    } else {
        stripped = protocol::strip_speaker_markers(text);
        stripped.as_str()
    };
    protocol::split_speaker_segments(text, speakers)
        .into_iter()
        .flat_map(|segment| {
            protocol::split_sentences(&segment.text)
                .into_iter()
                .map(move |sentence| (sentence, segment.voice.clone()))
        })
        .collect()
}

/// Startsatz einer Wiedergabe, die mitten im Text beginnt: nie hinter dem
/// letzten Satz (sonst spraeche sie nichts), bei leerem Text 0.
fn clamp_start_sentence(requested: usize, sentence_count: usize) -> usize {
    requested.min(sentence_count.saturating_sub(1))
}

/// Saetze ohne eigene Stimme, wenn keine Sprecherzuordnung gilt (Engine ohne
/// Stimmwechsel oder eine feste Stimme gewaehlt): dann liest die eine
/// gewaehlte Stimme alles -- auch einen schon berechneten Text, dessen Saetze
/// noch Sprecher tragen.
fn without_speakers_unless_switching(
    sentences: Vec<Utterance>,
    voice_switching: bool,
    single_voice: bool,
) -> Vec<Utterance> {
    if speaker_markers_apply(voice_switching, single_voice) {
        sentences
    } else {
        sentences
            .into_iter()
            .map(|(text, _)| (text, None))
            .collect()
    }
}

#[cfg(windows)]
fn listening_pid(port: u16) -> Option<u32> {
    match crate::process_guard::listening_pid(port) {
        Ok(pid) => pid,
        Err(e) => {
            log::warn!("TTS-Port nicht abfragbar: {e}");
            None
        }
    }
}

#[cfg(not(windows))]
fn listening_pid(port: u16) -> Option<u32> {
    let output = std::process::Command::new("netstat")
        .args(["-ano", "-p", "TCP"])
        .output()
        .ok()?;
    parse_listening_pid(&String::from_utf8_lossy(&output.stdout), port)
}

/// Die Zeile eines lauschenden Sockets aus einer netstat-Ausgabe heraussuchen.
///
/// Erkannt wird an der STRUKTUR, nicht am Statuswort: `netstat` uebersetzt es
/// (deutsch "ABHOEREN", englisch "LISTENING"). Der Vergleich mit "LISTENING"
/// lief auf einem deutschen Windows deshalb immer ins Leere — beide
/// Stopp-Wege der App taten schlicht nichts, und der Serverprozess hielt
/// seine 17 GB VRAM weiter fest (beobachtet 20.08.2026).
///
/// Ein lauschender Socket hat keine Gegenstelle; seine Remoteadresse ist
/// `0.0.0.0:0` bzw. `[::]:0`. Eine ausgehende Verbindung von demselben Port
/// hat dort eine echte Adresse und wird dadurch ausgeschlossen. Das gilt in
/// jeder Sprache, weil dort nur Zahlen stehen.
#[cfg(any(not(windows), test))]
fn parse_listening_pid(netstat_output: &str, port: u16) -> Option<u32> {
    let wanted = format!(":{port}");
    for line in netstat_output.lines() {
        let mut fields = line.split_whitespace();
        let (Some(proto), Some(local), Some(remote), Some(_state), Some(pid)) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            continue;
        };
        if !proto.eq_ignore_ascii_case("TCP") {
            continue;
        }
        // Nur die Loopback-Adresse: der Server der App laeuft auf 127.0.0.1,
        // und ein fremder Dienst auf 0.0.0.0 desselben Ports geht uns nichts an.
        let local_matches = local.ends_with(&wanted) && local.contains("127.0.0.1");
        let is_listening = remote.ends_with(":0");
        if local_matches && is_listening {
            return pid.parse().ok();
        }
    }
    None
}

#[cfg(windows)]
fn kill_pid(tts: &TtsManager, pid: u32, port: u16) -> Result<(), String> {
    let program_dir = std::env::current_exe().ok()
        .and_then(|exe| exe.parent().map(std::path::Path::to_path_buf));
    let paths = crate::process_guard::ListenerPaths::new(
        program_dir, tts.data_base_dir(), &tts.fish_dir());
    crate::process_guard::kill_listener(pid, port, &paths)
}

#[cfg(not(windows))]
fn kill_pid(_tts: &TtsManager, pid: u32, _port: u16) -> Result<(), String> {
    let output = std::process::Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .output()
        .map_err(|e| format!("taskkill nicht ausfuehrbar: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "Prozess {pid} liess sich nicht beenden: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    ))
}

/// Winzige WAV-Erzeugung fuer Tests — echte Audiodateien im Repo waeren fuer
/// diese Pruefungen unnoetiger Ballast.
#[cfg(test)]
mod test_support {
    /// Mono, 16 Bit, `rate` Hz, `samples` Werte einer Sinusschwingung.
    pub fn sine_wav(rate: u32, samples: usize) -> Vec<u8> {
        let data_len = samples * 2;
        let mut out = Vec::with_capacity(44 + data_len);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&((36 + data_len) as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&1u16.to_le_bytes()); // mono
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * 2).to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data_len as u32).to_le_bytes());
        for i in 0..samples {
            let v = ((i as f32 / 8.0).sin() * 12_000.0) as i16;
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }
}

/// Zugang für die Tests des Sprachgesprächs (`voice_call`): ein Kern mit Attrappe-Engine, an dem der
/// Weg eines Gesprächshäppchens ab der Aufbereitung (`wav_fuer_gespraech`) ohne App prüfbar ist
/// (`voice_call_synthesize` braucht einen `AppHandle`, den es im Test nicht gibt). In der Signatur
/// stehen nur Standardtypen und `Schutz`.
#[cfg(test)]
pub(crate) mod attrappe {
    use super::tests::MockEngine;
    use super::*;

    pub(crate) struct Gespraech {
        core: Arc<TtsCore>,
        engine: Arc<MockEngine>,
    }

    impl Gespraech {
        /// Ein Kern mit der Attrappe als Engine und der Stimme „A“ (ohne Vorpuffer).
        pub(crate) fn neu() -> Self {
            let core = Arc::new(TtsCore::for_test(1));
            let engine = Arc::new(MockEngine::new());
            *core.engine.lock().unwrap() = EngineImpl::Mock(Arc::clone(&engine));
            *core.voice.lock().unwrap() = Some("A".to_string());
            core.lookahead.store(0, Ordering::SeqCst);
            Self { core, engine }
        }

        /// Wie der Befehl nach der Anmeldung: aufbereiten und synthetisieren.
        pub(crate) async fn synthetisiere(
            &self,
            text: &str,
            schutz: &Schutz,
            cancel: Option<&Arc<AtomicBool>>,
        ) -> Result<Vec<u8>, String> {
            self.core.wav_fuer_gespraech(text, schutz, cancel).await
        }

        /// Jeder Auftrag der Engine wartet, bis der Test ein Permit gibt.
        pub(crate) fn sperren(&self) -> Arc<tokio::sync::Semaphore> {
            let tor = Arc::new(tokio::sync::Semaphore::new(0));
            *self.engine.gate.lock().unwrap() = Some(Arc::clone(&tor));
            tor
        }

        pub(crate) fn freigeben(&self) {
            *self.engine.gate.lock().unwrap() = None;
        }

        /// Die Texte, die an der Engine begonnen wurden (in der Reihenfolge des Beginns).
        pub(crate) fn auftraege(&self) -> Vec<String> {
            self.engine.started().into_iter().map(|(t, _)| t).collect()
        }

        /// Liegt zu diesem Engine-Text ein Eintrag im Satz-Cache?
        pub(crate) fn im_cache(&self, engine_text: &str) -> bool {
            let seed = *self.core.seed.lock().unwrap();
            let key = WavCache::key("mock/A", engine_text, seed, Some("A"));
            self.core.wav_cache.lock().unwrap().get(key).is_some()
        }

        /// Wie viele Sätze sind gerade belegt (Berechnung läuft oder wartet)?
        pub(crate) fn belegt(&self) -> usize {
            self.core.inflight.lock().unwrap().len()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn korrekturen_gehoeren_der_seite_nicht_dem_gleichen_original() {
        let a = correction_key("seite_a", "Gleicher Text.", "en");
        assert_eq!(a, correction_key("seite_a", "Gleicher Text.", "en"));
        assert_ne!(a, correction_key("seite_b", "Gleicher Text.", "en"));
        assert_ne!(a, correction_key("seite_a", "Gleicher Text.", "fr"));
        assert_ne!(a, translation_key("Gleicher Text.", "en"));
    }

    #[test]
    fn fruehere_uebersetzungen_liegen_nicht_unter_dem_maschinellen_schluessel() {
        // Fassung v2 enthielt auch Korrekturen ohne Seite: nie automatisch ausliefern.
        let alt = earlier_key("Gleicher Text.", "en");
        assert_ne!(alt, translation_key("Gleicher Text.", "en"));
        assert_eq!(alt, earlier_key("Gleicher Text.", "en"));
        assert_ne!(alt, earlier_key("Gleicher Text.", "fr"));
    }

    fn absatzenden(text: &str) -> Vec<bool> {
        let sentences = protocol::split_sentences(text);
        paragraph_ends(text, &sentences)
    }

    #[test]
    fn absatzende_leerzeile_und_einzelner_umbruch() {
        // Leerzeile: Absatzende; innerhalb des Absatzes nicht.
        let text = "Der erste Satz ist lang genug. Der zweite auch.\n\nNeuer Absatz beginnt hier.";
        assert_eq!(absatzenden(text), vec![false, true, false]);
        // Einzelner Umbruch (docx/Markdown): ebenfalls Absatzende.
        let text = "Der erste Satz ist lang genug.\nDer zweite Satz folgt in Zeile zwei.";
        assert_eq!(absatzenden(text), vec![true, false]);
        // Umbruch mit Leerzeichen davor/dahinter.
        let text = "Der erste Satz ist lang genug. \r\n  Der zweite Satz folgt hier.";
        assert_eq!(absatzenden(text), vec![true, false]);
    }

    #[test]
    fn absatzende_kein_umbruch_und_raender() {
        assert_eq!(absatzenden("Nur ein einziger Satz ohne Ende."), vec![false]);
        assert_eq!(
            absatzenden("Erster Satz steht hier. Zweiter Satz steht hier."),
            vec![false, false]
        );
        assert!(paragraph_ends("", &[]).is_empty());
        // Letzter Satz endet nie einen Absatz, auch nicht mit Umbruch dahinter.
        assert_eq!(absatzenden("Ein Satz mit Ende genug.\n"), vec![false]);
        // Überschrift ohne Satzzeichen vor Leerzeile steht für sich.
        let text = "Kapitel Eins\n\nEs war einmal ein langer Satz.";
        assert_eq!(absatzenden(text), vec![true, false]);
    }

    #[test]
    fn absatzende_hardwrap_nur_hinter_kurzer_zeile() {
        // PDF-Auszug mit festem Zeilenumbruch: Satzenden am Zeilenende sind
        // kein Absatz, nur die kurze Schlusszeile.
        let text = "Am Morgen ging Anna los, denn der Weg zum Bahnhof war sehr weit.\n\
Sie dachte an das Gespräch vom Vortag und an die Frage nach dem Zug.\n\
Noch immer wusste sie keine Antwort darauf, was sie sagen sollte, nein.\n\
Dann kam der Zug.\n\
Sie stieg ein und setzte sich ans Fenster, wo die Sonne hereinschien.";
        assert_eq!(absatzenden(text), vec![false, false, false, true, false]);
    }

    #[test]
    fn absatzpause_ergaenzt_satzpause_bis_zur_absatzpause() {
        for v in [0.0f32, 0.5, 1.0] {
            let f = flow::SpeechFlow::new(v);
            let total = f.sentence_ms() + paragraph_extra_ms(f) as f32;
            assert!((total - f.paragraph_ms()).abs() <= 1.0, "{v}: {total}");
        }
    }

    /// "Ab Satz n fortsetzen" (Aufnahmen: Wiedergabe nach Seitenwechsel neu
    /// aufnehmen): ein gemerkter Satz hinter dem Textende darf nie ins Leere
    /// laufen -- er landet auf dem letzten Satz, ein leerer Text auf 0.
    #[test]
    fn der_startsatz_bleibt_im_text() {
        assert_eq!(clamp_start_sentence(0, 5), 0);
        assert_eq!(clamp_start_sentence(3, 5), 3);
        assert_eq!(clamp_start_sentence(4, 5), 4);
        assert_eq!(clamp_start_sentence(5, 5), 4);
        assert_eq!(clamp_start_sentence(99, 5), 4);
        assert_eq!(clamp_start_sentence(7, 0), 0);
    }

    #[tokio::test]
    async fn timeline_cached_seek_starts_without_synthesizing_the_gap() {
        let core = TtsCore::for_test(1);
        let engine = Arc::new(MockEngine::tagged("timeline"));
        *core.engine.lock().unwrap() = EngineImpl::Mock(engine.clone());
        core.fetch_wav(1, 42, "Ziel.", None).await.unwrap();
        engine.fail.store(true, Ordering::SeqCst);
        let lines = single_voice(vec!["Lücke.".into(), "Ziel.".into()]);
        let cache_only = core.playback_cached(&lines, 1);
        assert!(cache_only);
        assert!(!core.playback_cached(&lines, 0));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let starts = seen.clone();
        let observed = engine.clone();
        let playing: OnPlaying = Arc::new(move |idx, _, _| {
            starts.lock().unwrap().push((idx, observed.calls.load(Ordering::SeqCst)));
        });
        core.speak_sentence_run_paragraphs(
            lines,
            &[],
            1,
            Some(playing),
            None,
            Some(TimelineGap { from: 0, cache_only }),
        ).await.unwrap();
        assert_eq!(*seen.lock().unwrap(), [(1, 1)]);
        assert_eq!(engine.calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn timeline_resume_uses_exported_paragraph_boundary() {
        use flow::SpeechFlow;
        for value in [SpeechFlow::AUDIOBOOK, SpeechFlow::CALM] {
            let core = TtsCore::for_test(1);
            let flow = SpeechFlow::new(value);
            *core.flow.lock().unwrap() = flow;
            *core.engine.lock().unwrap() = EngineImpl::Mock(Arc::new(MockEngine::tagged("timeline")));
            let lines = single_voice(vec!["Anfang.".into(), "Ziel.".into()]);
            let paragraphs = utterance_paragraph_ends("Anfang.\n\nZiel.", &lines);
            assert!(paragraphs[0]);
            let buffer = SharedWavBuffer::default();
            let mut sink = None;
            let mut written = 0;
            let mut marks = Vec::new();
            let mut pause = 0;
            for (i, (line, voice)) in lines.iter().enumerate() {
                let bytes = core.fetch_wav(1, 42, line, None).await.unwrap();
                let audio = prepare_sentence_audio(bytes, None, flow);
                let mut reader = hound::WavReader::new(std::io::Cursor::new(audio)).unwrap();
                let writer = sink.get_or_insert_with(|| ExportSink::Memory(
                    hound::WavWriter::new(buffer.clone(), reader.spec()).unwrap(),
                ));
                let start = writer.write_piece(&mut reader, 1.0, pause, &mut written).unwrap();
                marks.push((line.clone(), voice.clone(), start, written));
                if paragraphs[i] {
                    pause = paragraph_extra_ms(flow);
                }
            }
            sink.unwrap().finalize().unwrap();
            let rate = 24_000;
            let expected = marks[1].2 as u64 * 1_000_000 / rate;
            let (spoken, exported) = export_timing(marks, rate);
            let saved = crate::library::timeline::tests::round_trip_tts(
                "Anfang.\n\nZiel.", &spoken, exported,
            );
            let times = Arc::new(Mutex::new(timing::BookTiming::default()));
            times.lock().unwrap().resume(saved);
            let captured = times.clone();
            let playing: OnPlaying = Arc::new(move |idx, timing, piece| {
                if piece == 0 {
                    captured.lock().unwrap().record(idx, timing);
                }
            });
            core.speak_sentence_run_paragraphs(lines, &paragraphs, 1, Some(playing), None, None).await.unwrap();
            let actual = times.lock().unwrap().times_us[1][0];
            assert!(actual.abs_diff(expected) <= 300_000, "{actual} vs {expected}");
        }
    }

    #[tokio::test]
    async fn timeline_resume_measures_only_missing_sentences_and_leading_pause() {
        let player = Arc::new(ScriptedPlayer::new());
        player.gate_playback();
        let core = TtsCore::new(player.clone());
        let engine = Arc::new(MockEngine::tagged("timeline"));
        *core.engine.lock().unwrap() = EngineImpl::Mock(engine.clone());
        core.lookahead.store(0, Ordering::SeqCst);
        let times = Arc::new(Mutex::new(timing::BookTiming::default()));
        times.lock().unwrap().resume(vec![[0, 700_000]]);
        let captured = times.clone();
        let release = player.clone();
        let on_playing: OnPlaying = Arc::new(move |idx, timing, piece| {
            if piece == 0 {
                let mut times = captured.lock().unwrap();
                times.record(idx, timing);
                if idx == 2 {
                    assert_eq!(times.times_us.len(), 1);
                } else {
                    release.release(2);
                }
            }
        });
        let play = core.speak_sentence_run_paragraphs(
            single_voice(vec![
                "Alt.".into(),
                "Lücke.".into(),
                "[long pause] Neu.".into(),
            ]),
            &[false; 3],
            2,
            Some(on_playing),
            None,
            Some(TimelineGap { from: 1, cache_only: false }),
        );
        let result = tokio::time::timeout(Duration::from_secs(5), play).await;
        player.release(2);
        result.unwrap().unwrap();
        let times = &times.lock().unwrap().times_us;
        assert_eq!(times.len(), 3);
        assert_eq!(engine.calls.load(Ordering::SeqCst), 2);
        assert_eq!(times[1][0], 700_000);
        assert!((times[2][0] - times[1][1]).abs_diff(1_000_000) <= 300_000);
        assert!(times[2][1] > times[2][0]);
    }

    #[test]
    fn timeline_export_starts_after_written_silence() {
        let bytes = test_support::sine_wav(24_000, 12_000);
        let mut reader = hound::WavReader::new(std::io::Cursor::new(bytes)).unwrap();
        let buffer = SharedWavBuffer::default();
        let mut sink =
            ExportSink::Memory(hound::WavWriter::new(buffer.clone(), reader.spec()).unwrap());
        let mut written = 0;
        let start = sink
            .write_piece(&mut reader, 1.0, 1000, &mut written)
            .unwrap();
        sink.finalize().unwrap();
        let wav = buffer.take();
        assert_eq!(wav_duration_ms(&wav), 1500);
        assert_eq!((start, written), (24_000, 36_000));
    }

    #[test]
    fn eine_gewaehlte_stimme_liest_alles_das_skript_nur_ohne_wahl() {
        // Fish, "Skript mit Sprechern": Marker schalten.
        assert!(speaker_markers_apply(true, false));
        // Fish mit fester Stimme: alles in dieser Stimme.
        assert!(!speaker_markers_apply(true, true));
        // Piper kann nie schalten.
        assert!(!speaker_markers_apply(false, false));
        assert!(!speaker_markers_apply(false, true));
    }

    /// Fehler vom 13.10.2026: Eine schon berechnete Sitzung (Saetze mit
    /// Sprechern der Fish-Stimmen) las nach dem Wechsel auf eine Piper-Stimme
    /// weiter mit den Sprechern -- die Stimme sprang zwischen Thorsten und den
    /// Sprecherstimmen hin und her.
    #[test]
    fn berechnete_saetze_verlieren_ihre_sprecher_wenn_keine_zuordnung_gilt() {
        let sitzung: Vec<Utterance> = vec![
            ("Guten Tag.".into(), Some("erzaehlerin".into())),
            ("Hallo.".into(), Some("erzaehler".into())),
            ("Ohne Sprecher.".into(), None),
        ];
        // Piper (kann nicht schalten) und Fish mit fester Stimme: alles ohne Sprecher.
        for (switching, single) in [(false, false), (false, true), (true, true)] {
            let out = without_speakers_unless_switching(sitzung.clone(), switching, single);
            assert!(out.iter().all(|(_, v)| v.is_none()), "{switching} {single}");
            assert_eq!(out.len(), 3);
        }
        // "Skript mit Sprechern": unveraendert.
        let out = without_speakers_unless_switching(sitzung.clone(), true, false);
        assert_eq!(out, sitzung);
    }

    use std::sync::atomic::AtomicUsize;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn stille_rechnet_samples_aus_rate_und_kanalzahl() {
        assert_eq!(silence_sample_count(500, 44_100, 1), 22_050);
        assert_eq!(
            silence_sample_count(500, 44_100, 2),
            44_100,
            "zwei Kanaele brauchen doppelt so viele Werte"
        );
        assert_eq!(silence_sample_count(1000, 22_050, 1), 22_050);
        assert_eq!(silence_sample_count(250, 16_000, 1), 4_000);
        assert_eq!(silence_sample_count(0, 44_100, 1), 0);
        assert_eq!(
            silence_sample_count(500, 44_100, 0),
            22_050,
            "eine gemeldete Kanalzahl 0 darf die Pause nicht verschlucken"
        );
    }

    #[test]
    fn stille_wav_ist_lesbar_und_hat_die_erwartete_laenge() {
        let wav = silence_wav(700, 24_000);
        assert_eq!(wav_sample_rate(&wav), Some(24_000));
        let reader = hound::WavReader::new(std::io::Cursor::new(&wav)).expect("lesbar");
        assert_eq!(reader.spec().channels, 1);
        assert_eq!(reader.len() as usize, silence_sample_count(700, 24_000, 1));
    }

    /// Der Statustext ist uebersetzt — die Erkennung darf nicht daran haengen.
    /// Beide Ausgaben stammen von echten Systemen (de-DE und en-US).
    #[test]
    fn der_lauschende_prozess_wird_in_jeder_sprache_gefunden() {
        let deutsch = concat!(
            "Aktive Verbindungen\r\n\r\n",
            "  Proto  Lokale Adresse         Remoteadresse          Status           PID\r\n",
            "  TCP    0.0.0.0:135            0.0.0.0:0              ABHÖREN         2284\r\n",
            "  TCP    127.0.0.1:8080         0.0.0.0:0              ABHÖREN         87820\r\n"
        );
        let englisch = concat!(
            "Active Connections\r\n\r\n",
            "  Proto  Local Address          Foreign Address        State           PID\r\n",
            "  TCP    127.0.0.1:8080         0.0.0.0:0              LISTENING       4711\r\n"
        );
        assert_eq!(parse_listening_pid(deutsch, 8080), Some(87820));
        assert_eq!(parse_listening_pid(englisch, 8080), Some(4711));
    }

    /// Eine ausgehende Verbindung VON diesem Port ist kein Server.
    #[test]
    fn eine_bestehende_verbindung_wird_nicht_fuer_den_server_gehalten() {
        let text = "  TCP    127.0.0.1:8080         127.0.0.1:53318        HERGESTELLT     999\r\n";
        assert_eq!(parse_listening_pid(text, 8080), None);
    }

    /// Ein anderer Port und ein Dienst auf allen Adressen gehen uns nichts an.
    #[test]
    fn fremde_ports_und_fremde_adressen_werden_uebergangen() {
        let text = concat!(
            "  TCP    127.0.0.1:8081         0.0.0.0:0              ABHÖREN         111\r\n",
            "  TCP    0.0.0.0:8080           0.0.0.0:0              ABHÖREN         222\r\n"
        );
        assert_eq!(parse_listening_pid(text, 8080), None);
    }

    /// Der echte Fall vom 21.08.2026: Startprotokoll eines Servers, den ein
    /// zerstoerter Compile-Cache umgebracht hat. Die Meldung muss die
    /// Ursachenzeile tragen, nicht die Rahmenzeilen des Tracebacks.
    #[test]
    fn die_ursachenzeile_wird_aus_dem_startprotokoll_gezogen() {
        let log = concat!(
            "Traceback (most recent call last):\r\n",
            r#"  File "C:\AI\fish-speech\tools\api_server.py", line 89, in initialize_app"#,
            "\r\n",
            "    app.state.model_manager = ModelManager(\r\n",
            "torch._dynamo.exc.BackendCompilerFailed: backend='inductor' raised:\r\n",
            "JSONDecodeError: Expecting value: line 1 column 1 (char 0)\r\n",
            "\r\n",
            "ERROR:    Application startup failed. Exiting.\r\n"
        );
        let summary = startup_error_summary(log).expect("Zusammenfassung");
        assert!(summary.contains("Application startup failed"), "{summary}");
        assert!(
            !summary.starts_with("File \""),
            "Rahmenzeile gewaehlt: {summary}"
        );
    }

    /// Ohne Fehlerwort bleibt die letzte nicht leere Zeile — irgendetwas ist
    /// immer besser als eine nackte Nummer.
    #[test]
    fn ohne_fehlerwort_bleibt_die_letzte_zeile() {
        let log = "lade Modell\r\n\r\nfertig\r\n\r\n";
        assert_eq!(startup_error_summary(log).as_deref(), Some("fertig"));
    }

    #[test]
    fn ein_leeres_protokoll_ergibt_keine_zusammenfassung() {
        assert_eq!(startup_error_summary(""), None);
        assert_eq!(startup_error_summary("   \r\n\r\n  "), None);
    }

    /// Eine Fehlermeldung ist kein Protokollfenster: sehr lange Zeilen werden
    /// gekappt, damit sie im Fehlerband der Oberflaeche noch lesbar sind.
    #[test]
    fn sehr_lange_zeilen_werden_gekappt() {
        let log = format!("Error: {}", "x".repeat(500));
        let summary = startup_error_summary(&log).expect("Zusammenfassung");
        assert!(
            summary.chars().count() <= 301,
            "{} Zeichen",
            summary.chars().count()
        );
        assert!(summary.ends_with('…'));
    }

    /// Minimaler HTTP-Server: beantwortet GET /v1/health mit ok und
    /// POST /v1/tts mit einem RIFF-Blob. Zählt TTS-Aufrufe. Schließt jede
    /// Verbindung nach einer Antwort (Connection: close), damit reqwest
    /// nicht auf Keep-Alive besteht.
    async fn spawn_mock(
        tts_calls: Arc<AtomicUsize>,
        tts_bodies: Arc<std::sync::Mutex<Vec<String>>>,
    ) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let calls = tts_calls.clone();
                let bodies = tts_bodies.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 65536];
                    let mut read = 0usize;
                    loop {
                        let n = sock.read(&mut buf[read..]).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        read += n;
                        let text = String::from_utf8_lossy(&buf[..read]).to_lowercase();
                        if let Some(header_end) = text.find("\r\n\r\n") {
                            let is_tts = text.starts_with("post /v1/tts");
                            let content_length = text
                                .lines()
                                .find_map(|l| l.strip_prefix("content-length: "))
                                .and_then(|v| v.trim().parse::<usize>().ok())
                                .unwrap_or(0);
                            if read >= header_end + 4 + content_length {
                                let body: Vec<u8> = if is_tts {
                                    calls.fetch_add(1, Ordering::SeqCst);
                                    let received = String::from_utf8_lossy(
                                        &buf[header_end + 4..header_end + 4 + content_length],
                                    )
                                    .to_string();
                                    bodies.lock().unwrap().push(received);
                                    let mut wav = b"RIFF".to_vec();
                                    wav.extend_from_slice(&[0u8; 4096]);
                                    wav
                                } else {
                                    br#"{"status":"ok"}"#.to_vec()
                                };
                                let head = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: {}\r\nConnection: close\r\n\r\n",
                                    body.len(),
                                    if is_tts { "audio/wav" } else { "application/json" }
                                );
                                let _ = sock.write_all(head.as_bytes()).await;
                                let _ = sock.write_all(&body).await;
                                let _ = sock.shutdown().await;
                                break;
                            }
                        }
                    }
                });
            }
        });
        port
    }

    #[tokio::test]
    async fn an_external_healthy_server_is_adopted_not_owned() {
        let calls = Arc::new(AtomicUsize::new(0));
        let port = spawn_mock(calls, Arc::new(std::sync::Mutex::new(Vec::new()))).await;
        let core = TtsCore::for_test(port);
        core.ensure_server_core().await.unwrap();
        assert_eq!(core.phase(), TtsPhase::Ready);
        assert!(
            !core.owns_server(),
            "extern erkannt → kein Besitz, kein Kill"
        );
    }

    #[tokio::test]
    async fn ein_selbst_gestarteter_server_bleibt_nach_der_gesundheitspruefung_eigener() {
        let calls = Arc::new(AtomicUsize::new(0));
        let port = spawn_mock(calls, Arc::new(std::sync::Mutex::new(Vec::new()))).await;
        let core = TtsCore::for_test(port);
        // So sieht es aus, nachdem die App selbst gespawnt hat.
        core.owns_server.store(true, Ordering::Release);

        core.ensure_server_core().await.unwrap();

        assert!(
            core.owns_server(),
            "die Gesundheitspruefung hat den eigenen Server enteignet — danach              war 'Server stoppen' ausgegraut und der Prozess blieb mit seinem              VRAM stehen"
        );
    }

    #[tokio::test]
    async fn eine_laufende_wiedergabe_wird_von_der_gesundheitspruefung_nicht_beendet() {
        let calls = Arc::new(AtomicUsize::new(0));
        let port = spawn_mock(calls, Arc::new(std::sync::Mutex::new(Vec::new()))).await;
        let core = TtsCore::for_test(port);
        core.set_phase(TtsPhase::Speaking, None);

        core.ensure_server_core().await.unwrap();

        assert_eq!(
            core.phase(),
            TtsPhase::Speaking,
            "die Phase ist zugleich die Anzeige 'spricht gerade'; wird sie              mitten im Vorlesen auf 'Bereit' gesetzt, graut die Oberflaeche              ihren einzigen Stopp-Knopf aus"
        );
    }

    #[tokio::test]
    async fn speak_fetches_wav_and_hands_it_to_the_player() {
        let calls = Arc::new(AtomicUsize::new(0));
        let port = spawn_mock(calls.clone(), Arc::new(std::sync::Mutex::new(Vec::new()))).await;
        let core = TtsCore::for_test(port);
        core.ensure_server_core().await.unwrap();
        let played = core.speak_core("Hallo Welt").await.unwrap();
        assert!(played > 1024, "WAV-Bytes kamen beim Player an");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            core.phase(),
            TtsPhase::Ready,
            "nach dem Sprechen wieder Ready"
        );
    }

    #[tokio::test]
    async fn blank_text_never_reaches_the_server() {
        let calls = Arc::new(AtomicUsize::new(0));
        let port = spawn_mock(calls.clone(), Arc::new(std::sync::Mutex::new(Vec::new()))).await;
        let core = TtsCore::for_test(port);
        core.ensure_server_core().await.unwrap();
        assert!(core.speak_core("   ").await.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn unreachable_port_is_reported_not_adopted() {
        // Port 1 ist praktisch nie belegt; der Kern darf dann nichts adoptieren.
        let core = TtsCore::for_test(1);
        assert!(core.ensure_server_core().await.is_err());
        assert_eq!(core.phase(), TtsPhase::Stopped);
        assert!(!core.owns_server());
    }

    #[tokio::test]
    async fn multi_sentence_text_is_pipelined_as_separate_requests() {
        let calls = Arc::new(AtomicUsize::new(0));
        let bodies = Arc::new(std::sync::Mutex::new(Vec::new()));
        let port = spawn_mock(calls.clone(), bodies.clone()).await;
        let core = TtsCore::for_test(port);
        core.ensure_server_core().await.unwrap();
        let total = core
            .speak_core("Der erste Satz ist lang genug. Der zweite Satz ist es ebenfalls.")
            .await
            .unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 2, "ein Request pro Satz");
        assert!(total > 2 * 1024, "beide WAVs gezählt");
        let all = bodies.lock().unwrap().join("|");
        assert!(all.contains("Der erste Satz"));
        assert!(all.contains("Der zweite Satz"));
    }

    #[tokio::test]
    async fn unchanged_text_is_served_from_the_cache_on_replay() {
        let calls = Arc::new(AtomicUsize::new(0));
        let bodies = Arc::new(std::sync::Mutex::new(Vec::new()));
        let port = spawn_mock(calls.clone(), bodies).await;
        let core = TtsCore::for_test(port);
        core.ensure_server_core().await.unwrap();
        let text = "Dieser Satz ist lang genug für den Cache-Test.";
        core.speak_core(text).await.unwrap();
        core.speak_core(text).await.unwrap();
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "der zweite, unveränderte Lauf kommt aus dem Cache"
        );
        core.speak_core("Ein anderer Satz erzwingt eine neue Synthese.")
            .await
            .unwrap();
        assert_eq!(
            calls.load(Ordering::SeqCst),
            2,
            "neuer Text → neuer Request"
        );
    }

    /// Bereits Vorgelesenes muss OHNE Server abspielbar sein: Der zweite
    /// Kern (leerer RAM-Cache, unerreichbarer Port) bedient sich vom
    /// Platten-Cache des ersten.
    #[tokio::test]
    async fn cached_audio_plays_without_any_server() {
        let calls = Arc::new(AtomicUsize::new(0));
        let bodies = Arc::new(std::sync::Mutex::new(Vec::new()));
        let port = spawn_mock(calls.clone(), bodies).await;
        let cache_dir = tempfile::tempdir().unwrap();

        let text = "Dieser Satz landet im persistenten Plattencache.";
        let online = TtsCore::for_test(port);
        *online.cache_dir.lock().unwrap() = Some(cache_dir.path().to_path_buf());
        online.ensure_server_core().await.unwrap();
        online.speak_core(text).await.unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        let offline = TtsCore::for_test(1); // Port 1: kein Server erreichbar
        *offline.cache_dir.lock().unwrap() = Some(cache_dir.path().to_path_buf());
        assert!(
            offline.has_cached(text),
            "Platten-Cache muss erkannt werden"
        );
        let played = offline.speak_core(text).await.unwrap();
        assert!(played > 1024, "Wiedergabe kam vollständig von der Platte");
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "kein weiterer Server-Request"
        );
    }

    /// Ein Hoerspiel wechselt die Sprecher je Satz. Wer nur gegen die aktive
    /// Stimme prueft, haelt fremde Sprecher faelschlich fuer vorhanden — und
    /// ein Export, der daraufhin die Engine ausliesse, braeche mitten im
    /// Stueck ab.
    #[tokio::test]
    async fn jede_stimme_hat_ihren_eigenen_cache_eintrag() {
        let calls = Arc::new(AtomicUsize::new(0));
        let bodies = Arc::new(std::sync::Mutex::new(Vec::new()));
        let port = spawn_mock(calls.clone(), bodies).await;
        let cache_dir = tempfile::tempdir().unwrap();

        let text = "Derselbe Satz, gesprochen von verschiedenen Leuten.";
        let core = TtsCore::for_test(port);
        *core.cache_dir.lock().unwrap() = Some(cache_dir.path().to_path_buf());
        core.ensure_server_core().await.unwrap();
        let seed = *core.seed.lock().unwrap();
        core.fetch_wav(port, seed, text, Some("erzaehlerin"))
            .await
            .unwrap();

        assert!(
            core.has_cached_for(text, Some("erzaehlerin")),
            "die erzeugte Stimme muss als vorhanden gelten"
        );
        assert!(
            !core.has_cached_for(text, Some("leo-lausemaus")),
            "eine andere Stimme ist ein anderer Eintrag"
        );
        assert!(
            !core.has_cached_for(text, None),
            "die Standardstimme ist ebenfalls eine andere Stimme"
        );
    }

    #[tokio::test]
    async fn a_selected_voice_travels_as_reference_id() {
        let calls = Arc::new(AtomicUsize::new(0));
        let bodies = Arc::new(std::sync::Mutex::new(Vec::new()));
        let port = spawn_mock(calls, bodies.clone()).await;
        let core = TtsCore::for_test(port);
        *core.voice.lock().unwrap() = Some("patrick".into());
        core.ensure_server_core().await.unwrap();
        core.speak_core("Hallo").await.unwrap();
        let all = bodies.lock().unwrap().join("");
        assert!(
            all.contains(r#""reference_id":"patrick""#),
            "Request muss die Stimme tragen, war: {all}"
        );
        assert!(
            all.contains(r#""use_memory_cache":"on""#),
            "Referenz-Cache muss aktiv sein"
        );
    }

    #[tokio::test]
    async fn cancel_marks_the_running_jobs_flag() {
        let core = TtsCore::for_test(1);
        let flag = core.cancelled.lock().unwrap().clone();
        assert!(!flag.load(Ordering::Acquire));
        core.cancel_core();
        assert!(
            flag.load(Ordering::Acquire),
            "cancel muss den laufenden Auftrag treffen"
        );
    }

    /// Regression (19.08.2026): Nach Pause blieb die Phase auf „Spricht"
    /// hängen — Server-Stopp wirkte blockiert und der Idle-Stopp griff nie.
    #[tokio::test]
    async fn cancel_returns_a_speaking_phase_to_ready() {
        let core = TtsCore::for_test(1);
        core.set_phase(TtsPhase::Speaking, None);
        core.cancel_core();
        assert_eq!(core.phase(), TtsPhase::Ready);
        // In anderen Phasen (z. B. Starting) mischt sich cancel nicht ein.
        core.set_phase(TtsPhase::Starting, None);
        core.cancel_core();
        assert_eq!(core.phase(), TtsPhase::Starting);
    }

    // ------------------------------------------------------------------
    // Engine-Naht (Paket A3): Cache-Schlüssel-Stabilität und Mock-Engine
    // ------------------------------------------------------------------

    /// KRITISCH: ohne Engine-Tag muss der Schlüssel byte-identisch zu dem
    /// sein, den der Bestandscode (v0.13.x: text, seed, voice durch den
    /// DefaultHasher) erzeugte — sonst wären alle bereits synthetisierten
    /// Sätze in RAM- und Platten-Cache auf einen Schlag unauffindbar. Die
    /// Referenzwerte sind mit dem Bestandsalgorithmus fixiert; schlägt der
    /// Test fehl, ist der Platten-Cache jedes Bestandsnutzers entwertet.
    #[test]
    fn cache_schluessel_ohne_engine_tag_bleibt_byte_identisch() {
        assert_eq!(
            WavCache::key("", "Hallo Welt.", 42, Some("patrick")),
            0x1ed95698a67842f1
        );
        assert_eq!(
            WavCache::key("", "Hallo Welt.", 42, None),
            0x4ec295e94cdd5369
        );
    }

    /// Ein nicht-leerer Tag trennt die Engines: gleicher Satz, gleiche
    /// Stimme, gleicher Seed — anderer Schlüssel.
    #[test]
    fn ein_engine_tag_ergibt_einen_anderen_cache_schluessel() {
        let fish = WavCache::key("", "Hallo Welt.", 42, Some("patrick"));
        let piper = WavCache::key("piper/eva", "Hallo Welt.", 42, Some("patrick"));
        assert_ne!(fish, piper);
        assert_ne!(
            WavCache::key("piper/eva", "Hallo Welt.", 42, None),
            WavCache::key("piper/thorsten", "Hallo Welt.", 42, None),
            "auch zwei Stimmen derselben Engine trennen sich"
        );
    }

    /// Zweite Engine im Kleinen: liefert fertige WAV-Blobs ohne jeden
    /// Server und zählt ihre Aufrufe — die Trait-Implementierung, mit der
    /// die Naht bewiesen wird.
    ///
    /// Für die Pipeline-Tests schreibt sie außerdem mit, WAS sie wann berechnet
    /// (`started`/`finished`), kann je Auftrag auf ein Permit warten (`gate`) und
    /// legt Engine, Stimme und Text als Beschriftung ins WAV, damit ein Player
    /// erkennt, was er spielt. Standard: wie Piper (ohne Stil-Tags, ohne Stimmwechsel).
    pub(super) struct MockEngine {
        pub(super) calls: AtomicUsize,
        /// Vorsatz des Cache-Tags: unterscheidet zwei Engines mit derselben Stimme.
        pub(super) tag: &'static str,
        pub(super) voice_switching: AtomicBool,
        pub(super) style_tags: AtomicBool,
        /// Wie Phonon: Tempo-Tags bleiben stehen, alle anderen Tags fallen weg.
        pub(super) pace_tags: AtomicBool,
        /// Gesetzt: jeder Auftrag scheitert nach seinem Beginn (Engine-Fehler).
        pub(super) fail: AtomicBool,
        /// Beginn jedes Syntheseauftrags (Text, Stimme), in der Reihenfolge des Beginns.
        pub(super) started: Mutex<Vec<(String, Option<String>)>>,
        /// Ende jedes Auftrags — nicht, wenn er vorher fallengelassen wurde.
        pub(super) finished: Mutex<Vec<(String, Option<String>)>>,
        /// Gesetzt: jeder Auftrag wartet auf ein Permit, bis der Test es gibt.
        pub(super) gate: Mutex<Option<Arc<tokio::sync::Semaphore>>>,
    }

    impl MockEngine {
        pub(super) fn new() -> Self {
            Self::tagged("mock")
        }

        pub(super) fn tagged(tag: &'static str) -> Self {
            Self {
                calls: AtomicUsize::new(0),
                tag,
                voice_switching: AtomicBool::new(false),
                style_tags: AtomicBool::new(false),
                pace_tags: AtomicBool::new(false),
                fail: AtomicBool::new(false),
                started: Mutex::new(Vec::new()),
                finished: Mutex::new(Vec::new()),
                gate: Mutex::new(None),
            }
        }

        pub(super) fn started(&self) -> Vec<(String, Option<String>)> {
            self.started.lock().unwrap().clone()
        }

        pub(super) fn finished(&self) -> Vec<(String, Option<String>)> {
            self.finished.lock().unwrap().clone()
        }
    }

    impl engine::TtsEngine for MockEngine {
        fn kind(&self) -> TtsEngineKind {
            TtsEngineKind::Piper
        }

        fn caps(&self) -> EngineCaps {
            EngineCaps {
                style_tags: self.style_tags.load(Ordering::SeqCst),
                pace_tags: self.pace_tags.load(Ordering::SeqCst),
                cloning: false,
                voice_switching: self.voice_switching.load(Ordering::SeqCst),
                streaming: false,
                needs_gpu: false,
                export_formats: &["wav"],
            }
        }

        fn cache_tag(&self, voice: Option<&str>) -> String {
            format!("{}/{}", self.tag, voice.unwrap_or("standard"))
        }

        async fn ensure_ready(&self) -> Result<(), String> {
            Ok(())
        }

        async fn synthesize(&self, req: engine::SynthesisRequest<'_>) -> Result<Vec<u8>, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let job = (req.text.to_string(), req.voice.map(str::to_string));
            self.started.lock().unwrap().push(job.clone());
            if self.fail.load(Ordering::SeqCst) {
                return Err("Engine-Fehler (Test)".to_string());
            }
            let gate = self.gate.lock().unwrap().clone();
            if let Some(gate) = gate {
                gate.acquire().await.map_err(|e| e.to_string())?.forget();
            }
            self.finished.lock().unwrap().push(job);
            if self.tag == "timeline" {
                return Ok(test_support::sine_wav(24_000, 12_000));
            }
            // Beschriftung "<engine>|<stimme>|<text>" hinter dem RIFF-Kennwort.
            let label = format!("{}|{}|{}", self.tag, req.voice.unwrap_or("-"), req.text);
            let mut wav = b"RIFF".to_vec();
            wav.extend_from_slice(label.as_bytes());
            wav.resize(4100, 0);
            Ok(wav)
        }
    }

    /// Die Naht trägt: die Satz-Pipeline läuft komplett über eine fremde
    /// Engine — ohne dass irgendwo ein Server erreichbar wäre.
    #[tokio::test]
    async fn eine_mock_engine_traegt_die_synthese_ohne_jeden_server() {
        // Port 1: kein Server. Was hier spielt, kam durch die Engine-Naht.
        let core = TtsCore::for_test(1);
        let mock = Arc::new(MockEngine::new());
        *core.engine.lock().unwrap() = EngineImpl::Mock(Arc::clone(&mock));

        let played = core
            .speak_core("Der erste Satz ist lang genug. Der zweite Satz ist es ebenfalls.")
            .await
            .unwrap();

        assert!(played > 2 * 1024, "beide WAVs kamen beim Player an");
        assert_eq!(mock.calls.load(Ordering::SeqCst), 2, "ein Aufruf pro Satz");
        assert_eq!(core.phase(), TtsPhase::Ready);
    }

    /// Der Satz-Cache greift auch vor einer Mock-Engine — und sein Tag
    /// trennt die Engines: ein Mock-Treffer ist für Fish unsichtbar.
    #[tokio::test]
    async fn der_cache_trennt_die_engines_ueber_den_tag() {
        let core = TtsCore::for_test(1);
        let mock = Arc::new(MockEngine::new());
        *core.engine.lock().unwrap() = EngineImpl::Mock(Arc::clone(&mock));
        let text = "Dieser Satz wird nur ein einziges Mal synthetisiert.";

        core.speak_core(text).await.unwrap();
        core.speak_core(text).await.unwrap();
        assert_eq!(
            mock.calls.load(Ordering::SeqCst),
            1,
            "der zweite Lauf kommt aus dem Cache"
        );
        assert!(core.has_cached(text));

        *core.engine.lock().unwrap() = EngineImpl::Fish;
        assert!(
            !core.has_cached(text),
            "der Mock-Eintrag liegt unter seinem Engine-Tag — Fish darf ihn nicht sehen"
        );
    }

    /// Der Kern startet mit Fish (samt Legacy-Cache-Tag) — und eine
    /// Piper-Wahl BLEIBT Piper, auch wenn Binary/Stimme fehlen: kein
    /// stiller Rückfall auf die GPU-Engine mehr (Review-Befund zu A3/E1).
    #[test]
    fn die_fish_engine_ist_standard_und_eine_piper_wahl_bleibt_piper() {
        let core = TtsCore::for_test(1);
        assert_eq!(core.engine_kind(), TtsEngineKind::Fish);
        assert!(core.engine_caps().needs_gpu);
        assert_eq!(
            core.engine_cache_tag(Some("patrick")),
            "",
            "Fish trägt den leeren Legacy-Tag"
        );
        core.set_engine(
            TtsEngineKind::Piper,
            Some(piper::PiperEngine::resolve(None, Some("eva"))),
        );
        assert_eq!(core.engine_kind(), TtsEngineKind::Piper);
        assert!(!core.engine_caps().needs_gpu, "Piper ist die CPU-Engine");
        assert_eq!(
            core.engine_cache_tag(Some("patrick")),
            "piper/eva",
            "der Tag trägt die Piper-Stimme, nicht die Fish-Referenz"
        );
        core.set_engine(TtsEngineKind::Fish, None);
        assert_eq!(core.engine_kind(), TtsEngineKind::Fish, "und zurück");
    }

    /// Eine gewählte, aber nicht einsatzbereite Piper-Engine meldet ihre
    /// konstante Fehler-ID — statt heimlich über Fish zu synthetisieren
    /// (Port 1: ein Fish-Versuch ergäbe einen Verbindungsfehler, keinen
    /// Piper-Text).
    #[tokio::test]
    async fn eine_unaufgeloeste_piper_engine_faellt_beim_sprechen_nicht_auf_fish_zurueck() {
        let core = TtsCore::for_test(1);
        core.set_engine(
            TtsEngineKind::Piper,
            Some(piper::PiperEngine::resolve(None, None)),
        );
        let err = core
            .speak_core("Dieser Satz verlangt die Piper-Engine.")
            .await
            .unwrap_err();
        assert_eq!(err, piper::ERR_BINARY_MISSING);
    }

    #[test]
    fn tiefe_streckt_die_kandidaten_wav_und_laesst_sie_eine_wav_bleiben() {
        // Ein kleines, gueltiges WAV bauen und durch die Tiefe schicken.
        // Ueber 1 KiB Nutzlast, weil `protocol::looks_like_wav` genau das
        // als Untergrenze verlangt (RIFF-Magic allein reicht ihm nicht).
        let wav = super::test_support::sine_wav(16_000, 2_000);
        let tiefer = super::apply_depth(&wav, 1.15).expect("Tiefe muss rechnen");
        assert!(protocol::looks_like_wav(&tiefer), "bleibt ein WAV");
        assert!(
            tiefer.len() > wav.len(),
            "gestreckt heisst mehr Bytes: {} vs {}",
            tiefer.len(),
            wav.len()
        );
    }

    #[test]
    fn tiefe_eins_gibt_die_bytes_unveraendert_zurueck() {
        let wav = super::test_support::sine_wav(16_000, 2_000);
        assert_eq!(super::apply_depth(&wav, 1.0).unwrap(), wav);
    }

    // ---- Dauerhafte Klangregler je Stimme (`VoiceMeta::sound`) -----------

    fn test_core() -> TtsCore {
        TtsCore::new(Arc::new(player::CountingPlayer(std::sync::Mutex::new(0))))
    }

    fn sound_for(core: &TtsCore, voice: &str, speed: f32, gain_db: f32) {
        core.voice_sounds
            .lock()
            .unwrap()
            .insert(voice.to_string(), registry::VoiceSound { speed, gain_db });
    }

    /// Der Regler skaliert die angegebene Abtastrate — Daten bleiben Byte fuer
    /// Byte stehen, damit nichts durch eine Interpolation muss.
    #[test]
    fn scale_wav_rate_skaliert_kopf_und_laesst_die_daten_in_ruhe() {
        let wav = super::test_support::sine_wav(16_000, 500);
        let schneller = super::scale_wav_rate(wav.clone(), 1.25);
        assert_eq!(schneller.len(), wav.len());
        let reader = hound::WavReader::new(std::io::Cursor::new(schneller.as_slice())).unwrap();
        assert_eq!(reader.spec().sample_rate, 20_000);
        // byte_rate zieht mit (16 Bit mono: 2 Bytes je Sample).
        assert_eq!(
            u32::from_le_bytes(schneller[28..32].try_into().unwrap()),
            40_000
        );
        assert_eq!(&schneller[44..], &wav[44..], "Audiodaten veraendert");
    }

    #[test]
    fn scale_wav_rate_laesst_unveraendert_was_es_nicht_anfassen_darf() {
        let wav = super::test_support::sine_wav(24_000, 100);
        assert_eq!(super::scale_wav_rate(wav.clone(), 1.0), wav);
        assert_eq!(super::scale_wav_rate(wav.clone(), f32::NAN), wav);
        // Kein RIFF/WAVE: unveraendert statt kaputt.
        let kein_wav = b"nicht einmal ein header".to_vec();
        assert_eq!(super::scale_wav_rate(kein_wav.clone(), 1.5), kein_wav);
    }

    /// Das gehoerte Tempo ist das Produkt aus Nutzerregler und Stimmenregler:
    /// der Stimmenregler steckt in der Abtastrate, der Nutzerregler bleibt im
    /// Player. Hier wird die eine Haelfte geprueft — dass sie den
    /// Nutzerregler NICHT anfasst, ist die andere.
    #[test]
    fn stimmen_tempo_wirkt_neben_dem_nutzerregler_nicht_an_seiner_stelle() {
        let core = test_core();
        core.controls.set_speed(1.5);
        sound_for(&core, "pyrion", 1.2, 0.0);
        assert!((core.voice_speed(Some("pyrion")) - 1.2).abs() < 1e-6);
        assert_eq!(core.voice_speed(Some("olga")), 1.0);
        assert_eq!(
            core.controls.speed(),
            1.5,
            "der Stimmenregler darf den Nutzerregler nicht ueberschreiben"
        );
    }

    #[test]
    fn stimmen_tempo_gilt_auch_fuer_die_eingestellte_stimme_ohne_expliziten_namen() {
        let core = test_core();
        *core.voice.lock().unwrap() = Some("pyrion".to_string());
        sound_for(&core, "pyrion", 0.8, 0.0);
        assert!((core.voice_speed(None) - 0.8).abs() < 1e-6);
    }

    /// 4 s bei 16 kHz; geschnitten auf 1 s bleibt ein Viertel uebrig.
    #[test]
    fn zuschnitt_kuerzt_wirklich_und_bleibt_ein_wav() {
        let wav = super::test_support::sine_wav(16_000, 64_000);
        let kurz = trim_wav_bytes(&wav, 1.0, 2.0).unwrap();
        assert!(kurz.len() < wav.len(), "{} vs {}", kurz.len(), wav.len());
        assert!(protocol::looks_like_wav(&kurz), "bleibt ein WAV");
        let (mono, rate, _) = decode_wav(&kurz).unwrap();
        assert_eq!(rate, 16_000);
        assert_eq!(mono.len(), 16_000, "genau eine Sekunde");
    }

    #[test]
    fn zuschnitt_ohne_grenzen_nimmt_die_ganze_datei() {
        let wav = super::test_support::sine_wav(16_000, 32_000);
        let ganz = trim_wav_bytes(&wav, 0.0, 0.0).unwrap();
        assert_eq!(decode_wav(&ganz).unwrap().0.len(), 32_000);
    }

    /// 60 s Material, 40 s gewuenscht — beides ueber der Grenze fuer eine
    /// Zero-Shot-Referenz, beides landet bei 30 s ab Startpunkt.
    #[test]
    fn zuschnitt_ueber_dreissig_sekunden_wird_gekappt() {
        let wav = super::test_support::sine_wav(16_000, 60 * 16_000);
        let gekappt = trim_wav_bytes(&wav, 5.0, 45.0).unwrap();
        assert_eq!(decode_wav(&gekappt).unwrap().0.len(), 30 * 16_000);
        let ganz = trim_wav_bytes(&wav, 0.0, 0.0).unwrap();
        assert_eq!(
            decode_wav(&ganz).unwrap().0.len(),
            30 * 16_000,
            "auch die ganze Datei wird gekappt"
        );
    }

    /// Ein Ende hinter dem Dateiende darf nicht ueber den Rand greifen.
    #[test]
    fn zuschnitt_haelt_sich_an_die_dateilaenge() {
        let wav = super::test_support::sine_wav(16_000, 16_000);
        let kurz = trim_wav_bytes(&wav, 0.5, 99.0).unwrap();
        assert_eq!(decode_wav(&kurz).unwrap().0.len(), 8_000);
        let leer = trim_wav_bytes(&wav, 99.0, 100.0).unwrap();
        assert_eq!(decode_wav(&leer).unwrap().0.len(), 0);
    }

    /// Ohne Normalisierung ist der Dauerregler der einzige Faktor — er ist
    /// eine Eigenschaft der Stimme, keine Messung, und faellt deshalb nicht
    /// mit der Normalisierung weg.
    #[test]
    fn gain_db_wirkt_auch_bei_abgeschalteter_normalisierung() {
        let core = test_core();
        core.normalize.store(false, Ordering::Release);
        let wav = super::test_support::sine_wav(16_000, 4_000);
        assert_eq!(core.playback_gain(Some("pyrion"), &wav), 1.0);
        sound_for(&core, "pyrion", 1.0, 6.0);
        let gain = core.playback_gain(Some("pyrion"), &wav);
        assert!((gain - 1.995).abs() < 0.01, "Faktor {gain} statt ~2,0");
        // Andere Stimmen bleiben unberuehrt.
        assert_eq!(core.playback_gain(Some("olga"), &wav), 1.0);
    }

    /// Die Spitze hat das letzte Wort — auch gegen den Dauerregler.
    #[test]
    fn gain_db_wird_von_der_aussteuerungsgrenze_gedeckelt() {
        let core = test_core();
        core.normalize.store(false, Ordering::Release);
        sound_for(&core, "pyrion", 1.0, 12.0);
        let wav = super::test_support::sine_wav(16_000, 4_000);
        let peak = decode_wav(&wav).unwrap().2;
        let gain = core.playback_gain(Some("pyrion"), &wav);
        assert!(
            gain * peak <= loudness::PEAK_CEILING + 1e-6,
            "Spitze {} ueber der Grenze",
            gain * peak
        );
        assert!(gain < 3.981, "die Grenze haette greifen muessen: {gain}");
    }

    /// Mit Normalisierung liegt der Dauerregler OBEN DRAUF: derselbe Satz
    /// wird um genau den eingestellten Faktor lauter.
    #[test]
    fn gain_db_multipliziert_den_gemessenen_ausgleich() {
        let wav = super::test_support::sine_wav(16_000, 4_000);
        let ohne = test_core().playback_gain(Some("pyrion"), &wav);
        let core = test_core();
        sound_for(&core, "pyrion", 1.0, -6.0);
        let mit = core.playback_gain(Some("pyrion"), &wav);
        assert!((mit / ohne - 0.501).abs() < 0.01, "{mit} vs {ohne}");
    }

    // ------------------------------------------------------------------
    // Stimmwechsel mitten im Vorlesen: nahtlos, ohne neue Sitzung
    // ------------------------------------------------------------------

    /// Spielt nichts, sondern merkt sich, WAS (Beschriftung aus dem Mock-WAV) in
    /// welcher Reihenfolge gespielt wird, und wartet -- wenn gesperrt -- je Satz
    /// auf eine Freigabe: so bestimmt der Test, wann ein Satz "zu Ende
    /// gespielt" ist. Ein gesetztes Abbruch-Flag beendet das Warten sofort,
    /// wie beim echten Player.
    struct ScriptedPlayer {
        gated: AtomicBool,
        permits: std::sync::Mutex<usize>,
        wake: std::sync::Condvar,
        started: std::sync::Mutex<Vec<String>>,
        returned: std::sync::Mutex<Vec<(String, bool)>>,
        /// Simuliertes Öffnen des Ausgabestroms vor der Startmeldung (ms).
        open_delay_ms: AtomicU64,
        /// Gerade im simulierten Öffnen.
        opening: AtomicBool,
    }

    impl ScriptedPlayer {
        fn new() -> Self {
            Self {
                gated: AtomicBool::new(false),
                permits: std::sync::Mutex::new(0),
                wake: std::sync::Condvar::new(),
                started: std::sync::Mutex::new(Vec::new()),
                returned: std::sync::Mutex::new(Vec::new()),
                open_delay_ms: AtomicU64::new(0),
                opening: AtomicBool::new(false),
            }
        }

        /// Ab jetzt wartet jeder Satz auf `release`.
        fn gate_playback(&self) {
            self.gated.store(true, Ordering::SeqCst);
        }

        fn release(&self, n: usize) {
            *self.permits.lock().unwrap() += n;
            self.wake.notify_all();
        }

        /// Beschriftungen der Saetze, die zu spielen begonnen haben.
        fn started(&self) -> Vec<String> {
            self.started.lock().unwrap().clone()
        }

        /// (Beschriftung, Abbruch-Flag beim Ende) der Saetze, die zurueckgekehrt sind.
        fn returned(&self) -> Vec<(String, bool)> {
            self.returned.lock().unwrap().clone()
        }
    }

    impl Player for ScriptedPlayer {
        fn play(
            &self,
            wav: Vec<u8>,
            _device: Option<String>,
            _gain: f32,
            _controls: Arc<PlaybackControls>,
            cancelled: Arc<AtomicBool>,
        ) -> Result<(), String> {
            let body = &wav[4..];
            let end = body.iter().position(|b| *b == 0).unwrap_or(body.len());
            let label = String::from_utf8_lossy(&body[..end]).to_string();
            self.started.lock().unwrap().push(label.clone());
            if self.gated.load(Ordering::SeqCst) {
                let mut permits = self.permits.lock().unwrap();
                loop {
                    if *permits > 0 {
                        *permits -= 1;
                        break;
                    }
                    if cancelled.load(Ordering::Acquire) {
                        break;
                    }
                    permits = self
                        .wake
                        .wait_timeout(permits, Duration::from_millis(5))
                        .unwrap()
                        .0;
                }
            }
            self.returned
                .lock()
                .unwrap()
                .push((label, cancelled.load(Ordering::Acquire)));
            Ok(())
        }

        /// Wie ein langsames Gerät: erst öffnen (Verzögerung), dann melden --
        /// absichtlich OHNE eigene Abbruchprüfung, damit die Tests die Wache
        /// der Pipeline sehen.
        fn play_notify(
            &self,
            wav: Vec<u8>,
            device: Option<String>,
            gain: f32,
            controls: Arc<PlaybackControls>,
            cancelled: Arc<AtomicBool>,
            started: Box<dyn FnOnce() + Send>,
        ) -> Result<(), String> {
            let delay = self.open_delay_ms.load(Ordering::SeqCst);
            if delay > 0 {
                self.opening.store(true, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(delay));
                self.opening.store(false, Ordering::SeqCst);
            }
            started();
            self.play(wav, device, gain, controls, cancelled)
        }
    }

    /// Kern mit Mock-Engine und mitschreibendem Player; `voice` ist die
    /// eingestellte Stimme.
    struct Stage {
        core: Arc<TtsCore>,
        engine: Arc<MockEngine>,
        player: Arc<ScriptedPlayer>,
    }

    fn stage(voice: &str) -> Stage {
        let player = Arc::new(ScriptedPlayer::new());
        let core = Arc::new(TtsCore::new(player.clone()));
        let engine = Arc::new(MockEngine::new());
        *core.engine.lock().unwrap() = EngineImpl::Mock(Arc::clone(&engine));
        *core.voice.lock().unwrap() = Some(voice.to_string());
        // Die Stimmwechsel-Faelle zaehlen Syntheseauftraege Satz fuer Satz; der
        // Vorpuffer hat eigene Tests (`vorpuffer_*`).
        core.lookahead.store(0, Ordering::SeqCst);
        Stage {
            core,
            engine,
            player,
        }
    }

    impl Stage {
        /// Die Sitzung in einem eigenen Task starten (wie `run_speak_session`).
        fn run(&self, sentences: &[&str]) -> tokio::task::JoinHandle<Result<usize, String>> {
            let core = Arc::clone(&self.core);
            let list = single_voice(sentences.iter().map(|s| s.to_string()).collect());
            tokio::spawn(async move { core.speak_sentence_run(list, 0, None, None).await })
        }

        /// Was der Stimmwechsel des Managers tut, ohne App: Einstellung
        /// uebernehmen, dann die Epoche erhoehen.
        fn switch_voice(&self, voice: &str) {
            *self.core.voice.lock().unwrap() = Some(voice.to_string());
            self.core.mark_voice_changed();
        }
    }

    const SAETZE: [&str; 3] = ["Satz eins.", "Satz zwei.", "Satz drei."];

    /// Mitschrift der Startmeldungen: (Satz, Stück, wie viele Stücke der
    /// Player zu diesem Zeitpunkt schon begonnen hatte).
    type Meldungen = Arc<std::sync::Mutex<Vec<(usize, usize, usize)>>>;

    fn mitschreiben(stage: &Stage) -> (OnPlaying, Meldungen) {
        let log: Meldungen = Arc::default();
        let (sink, player) = (Arc::clone(&log), Arc::clone(&stage.player));
        let cb: OnPlaying = Arc::new(move |idx, _timing, piece| {
            let begun = player.started().len();
            sink.lock().unwrap().push((idx, piece, begun));
        });
        (cb, log)
    }

    /// lva#405: jedes Stück eines Satzes meldet seinen Start erst nach dem
    /// (langsamen) Öffnen -- die Uhr der Oberfläche setzt so an jedem
    /// Stück nach, statt die Öffnungszeit als gespielt zu zählen.
    #[tokio::test]
    async fn jedes_stueck_meldet_seinen_echten_start() {
        let stage = stage("olga");
        stage.player.open_delay_ms.store(40, Ordering::SeqCst);
        let (cb, log) = mitschreiben(&stage);
        let core = Arc::clone(&stage.core);
        let list = single_voice(vec!["Eins [pause] zwei.".into(), "Drei.".into()]);
        let run =
            tokio::spawn(async move { core.speak_sentence_run(list, 0, Some(cb), None).await });
        finish(run).await.unwrap();
        let log = log.lock().unwrap().clone();
        let pieces: Vec<(usize, usize)> = log.iter().map(|(i, p, _)| (*i, *p)).collect();
        assert_eq!(pieces, vec![(0, 0), (0, 1), (0, 2), (1, 0)], "{log:?}");
        // Gemeldet wird vor dem Abspielen des Stücks, nach dem Öffnen: genau
        // so viele Stücke liefen schon, wie davor lagen.
        let begun: Vec<usize> = log.iter().map(|(_, _, b)| *b).collect();
        assert_eq!(begun, vec![0, 1, 2, 3], "{log:?}");
    }

    /// lva#405: Stopp, während der Strom des nächsten Satzes noch öffnet --
    /// danach darf kein Satzbeginn des alten Laufs mehr kommen.
    #[tokio::test]
    async fn abbruch_waehrend_des_oeffnens_meldet_keinen_satz() {
        let stage = stage("olga");
        stage.player.open_delay_ms.store(150, Ordering::SeqCst);
        let (cb, log) = mitschreiben(&stage);
        let core = Arc::clone(&stage.core);
        let list = single_voice(spielt(&SAETZE));
        let run =
            tokio::spawn(async move { core.speak_sentence_run(list, 0, Some(cb), None).await });
        let player = Arc::clone(&stage.player);
        wait_until("Öffnen des ersten Satzes", || {
            player.opening.load(Ordering::SeqCst)
        })
        .await;
        stage.core.cancel_core();
        let _ = finish(run).await;
        // Das Öffnen läuft noch zu Ende; danach still.
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(log.lock().unwrap().is_empty(), "{:?}", log.lock().unwrap());
    }

    fn job(text: &str, voice: &str) -> (String, Option<String>) {
        (text.to_string(), Some(voice.to_string()))
    }

    fn spielt(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    async fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
        for _ in 0..600 {
            if ready() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("Zeitüberschreitung beim Warten auf: {what}");
    }

    /// Das Ende der Sitzung abwarten -- höchstens 5 s, sonst hängt etwas.
    async fn finish(run: tokio::task::JoinHandle<Result<usize, String>>) -> Result<usize, String> {
        tokio::time::timeout(Duration::from_secs(5), run)
            .await
            .expect("die Sitzung endet nicht")
            .expect("der Sitzungs-Task ist abgestürzt")
    }

    /// Vorpuffer (lva#150): waehrend Satz 1 spielt, liegen die naechsten
    /// `LOOKAHEAD_SENTENCES` Saetze schon bereit — und jeder Satz wird genau
    /// EINMAL berechnet, obwohl Vorpuffer und Pipeline ihn beide anfordern.
    #[tokio::test]
    async fn vorpuffer_rechnet_voraus_und_jeden_satz_nur_einmal() {
        let stage = stage("A");
        stage
            .core
            .lookahead
            .store(LOOKAHEAD_SENTENCES, Ordering::SeqCst);
        stage.player.gate_playback();
        // Keine Kuerzel: hier zaehlt der Vorpuffer, nicht die Aussprache (lva#942).
        let saetze = [
            "Satz eins.",
            "Satz zwei.",
            "Satz drei.",
            "Satz vier.",
            "Satz fuenf.",
            "Satz sechs.",
        ];

        let run = stage.run(&saetze);
        wait_until("Satz 1 spielt", || stage.player.started().len() == 1).await;
        wait_until("Vorpuffer voll", || {
            stage.engine.finished().len() == 1 + LOOKAHEAD_SENTENCES
        })
        .await;
        // Ein wenig Zeit fuer einen (falschen) Satz zu viel.
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(
            stage.engine.started(),
            vec![
                job("Satz eins.", "A"),
                job("Satz zwei.", "A"),
                job("Satz drei.", "A"),
                job("Satz vier.", "A")
            ],
            "drei Saetze voraus, in Lesereihenfolge, keiner doppelt"
        );

        stage.player.release(10);
        finish(run).await.unwrap();
        assert_eq!(
            stage.player.started(),
            spielt(&[
                "mock|A|Satz eins.",
                "mock|A|Satz zwei.",
                "mock|A|Satz drei.",
                "mock|A|Satz vier.",
                "mock|A|Satz fuenf.",
                "mock|A|Satz sechs."
            ])
        );
        assert_eq!(
            stage.engine.started().len(),
            saetze.len(),
            "jeder Satz genau einmal berechnet: {:?}",
            stage.engine.started()
        );
    }

    /// Ein Export (eigenes Abbruch-Flag) wartet auf einen Satz, den gerade der
    /// Vorpuffer rechnet. Bricht der Nutzer den Export ab, kehrt er sofort
    /// zurueck, statt bis zum Ende der fremden Berechnung zu haengen.
    #[tokio::test]
    async fn warten_auf_einen_belegten_satz_ist_abbrechbar() {
        let stage = stage("A");
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        *stage.engine.gate.lock().unwrap() = Some(gate.clone());
        let ahead_cancel = Arc::new(AtomicBool::new(false));
        let core = Arc::clone(&stage.core);
        let flag = Arc::clone(&ahead_cancel);
        // Der Vorpuffer belegt den Satz und haengt in der Synthese.
        let ahead = tokio::spawn(async move {
            core.fetch_wav_ahead(8080, 0, "Belegt.", Some("A"), &flag)
                .await
        });
        wait_until("Vorpuffer rechnet", || stage.engine.started().len() == 1).await;

        let export_cancel = Arc::new(AtomicBool::new(false));
        let core = Arc::clone(&stage.core);
        let flag = Arc::clone(&export_cancel);
        let export = tokio::spawn(async move {
            core.fetch_wav_cancellable(8080, 0, "Belegt.", Some("A"), Some(&flag))
                .await
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!export.is_finished(), "der Export wartet auf den Vorpuffer");
        export_cancel.store(true, Ordering::Release);
        let result = tokio::time::timeout(Duration::from_secs(1), export)
            .await
            .expect("der abgebrochene Export kehrt sofort zurueck")
            .unwrap();
        assert_eq!(
            result,
            Err(providers::pipeline::CANCELLED_MESSAGE.to_string())
        );
        assert_eq!(
            stage.engine.started().len(),
            1,
            "der Export hat den Satz nicht ein zweites Mal angefordert"
        );

        gate.add_permits(10);
        assert_eq!(ahead.await.unwrap(), Ok(true));
    }

    /// Der Einstieg wird durch den Vorpuffer nicht langsamer: solange Satz 1
    /// rechnet, laeuft kein zweiter Auftrag daneben.
    #[tokio::test]
    async fn vorpuffer_wartet_auf_den_ersten_satz() {
        let stage = stage("A");
        stage
            .core
            .lookahead
            .store(LOOKAHEAD_SENTENCES, Ordering::SeqCst);
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        *stage.engine.gate.lock().unwrap() = Some(gate.clone());

        let run = stage.run(&SAETZE);
        wait_until("Satz 1 beginnt", || stage.engine.started().len() == 1).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(stage.engine.started(), vec![job("Satz eins.", "A")]);

        gate.add_permits(10);
        finish(run).await.unwrap();
        assert_eq!(stage.engine.started().len(), SAETZE.len());
    }

    /// Abbruch: die Sitzung endet sofort, auch wenn der Vorpuffer gerade an
    /// einem Satz rechnet; der wird nicht mehr fertig.
    #[tokio::test]
    async fn vorpuffer_endet_mit_dem_abbruch() {
        let stage = stage("A");
        stage
            .core
            .lookahead
            .store(LOOKAHEAD_SENTENCES, Ordering::SeqCst);
        let gate = Arc::new(tokio::sync::Semaphore::new(1));
        *stage.engine.gate.lock().unwrap() = Some(gate.clone());
        stage.player.gate_playback();

        let run = stage.run(&SAETZE);
        wait_until("Satz 1 spielt", || stage.player.started().len() == 1).await;
        wait_until("Satz 2 rechnet", || stage.engine.started().len() >= 2).await;
        stage.core.cancel_core();
        finish(run).await.unwrap();
        assert_eq!(
            stage.engine.finished(),
            vec![job("Satz eins.", "A")],
            "nach dem Abbruch wird nichts mehr fertig"
        );
    }

    /// Nach einem Stimmwechsel liest die Pipeline mit der neuen Stimme, auch
    /// wenn der Vorpuffer die Saetze schon mit der alten bereitgelegt hatte.
    #[tokio::test]
    async fn vorpuffer_mit_alter_stimme_wird_nicht_abgespielt() {
        let stage = stage("A");
        stage
            .core
            .lookahead
            .store(LOOKAHEAD_SENTENCES, Ordering::SeqCst);
        stage.player.gate_playback();

        let run = stage.run(&SAETZE);
        wait_until("Satz 1 spielt", || stage.player.started().len() == 1).await;
        wait_until("Vorpuffer voll", || stage.engine.finished().len() == 3).await;
        stage.switch_voice("B");
        // Der Vorpuffer beginnt mit der neuen Stimme von vorn, waehrend Satz 1
        // noch spielt.
        wait_until("Satz 3 (B) im Vorpuffer", || {
            stage.engine.started().contains(&job("Satz drei.", "B"))
        })
        .await;
        assert_eq!(stage.player.started(), spielt(&["mock|A|Satz eins."]));
        stage.player.release(10);
        finish(run).await.unwrap();
        assert_eq!(
            stage.player.started(),
            spielt(&[
                "mock|A|Satz eins.",
                "mock|B|Satz zwei.",
                "mock|B|Satz drei."
            ])
        );
    }

    /// FEHLERFALL "Wechsel mitten in der Berechnung des Folgesatzes": Satz 1
    /// spielt, Satz 2 wird gerade mit der alten Stimme berechnet. Der Wechsel
    /// verwirft diese Berechnung und beginnt SOFORT mit der neuen -- während Satz 1
    /// noch spielt (er wird nicht angetastet), ohne zweite Sitzung.
    #[tokio::test]
    async fn wechsel_mitten_in_der_berechnung_des_folgesatzes_stellt_sofort_um() {
        let stage = stage("A");
        // Nur der erste Satz darf fertig werden; der zweite haengt in der Synthese.
        let gate = Arc::new(tokio::sync::Semaphore::new(1));
        *stage.engine.gate.lock().unwrap() = Some(gate.clone());
        stage.player.gate_playback();
        let generation = stage.core.generation.load(Ordering::SeqCst);

        let run = stage.run(&SAETZE);
        wait_until("Satz 1 spielt", || stage.player.started().len() == 1).await;
        wait_until("Satz 2 (A) beginnt", || stage.engine.started().len() == 2).await;
        stage.switch_voice("B");
        // Sofort -- der Player ist noch nicht freigegeben, Satz 1 spielt noch.
        wait_until("Satz 2 (B) beginnt", || stage.engine.started().len() == 3).await;
        assert_eq!(stage.player.started(), spielt(&["mock|A|Satz eins."]));
        assert!(
            stage.player.returned().is_empty(),
            "der laufende Satz darf nicht angetastet werden"
        );

        gate.add_permits(10);
        stage.player.release(10);
        finish(run).await.unwrap();

        assert_eq!(
            stage.player.started(),
            spielt(&[
                "mock|A|Satz eins.",
                "mock|B|Satz zwei.",
                "mock|B|Satz drei."
            ]),
            "ab dem naechsten Satz liest die neue Stimme, ein alter Satz kommt nicht mehr"
        );
        assert!(
            stage
                .player
                .returned()
                .iter()
                .all(|(_, cancelled)| !cancelled),
            "nichts wurde abgebrochen"
        );
        assert!(
            !stage.engine.finished().contains(&job("Satz zwei.", "A")),
            "die verworfene Berechnung wurde nie fertig"
        );
        assert_eq!(
            stage.core.generation.load(Ordering::SeqCst),
            generation + 1,
            "es gab genau EINE Sitzung -- kein Neustart"
        );
    }

    /// FEHLERFALL "Wechsel kurz vor Ende des Satzes": der Folgesatz ist mit der
    /// alten Stimme schon FERTIG und wartet auf das Ende des laufenden. Er wird
    /// verworfen und neu berechnet, waehrend der laufende noch spielt.
    #[tokio::test]
    async fn wechsel_kurz_vor_dem_ende_verwirft_den_fertigen_folgesatz() {
        let stage = stage("A");
        stage.player.gate_playback();

        let run = stage.run(&SAETZE);
        wait_until("Satz 1 spielt", || stage.player.started().len() == 1).await;
        wait_until("Satz 2 (A) ist fertig", || {
            stage.engine.finished().len() == 2
        })
        .await;
        stage.switch_voice("B");
        wait_until("Satz 2 (B) beginnt", || stage.engine.started().len() == 3).await;
        assert_eq!(
            stage.player.started(),
            spielt(&["mock|A|Satz eins."]),
            "Satz 1 spielt noch, die Neuberechnung lief schon"
        );

        stage.player.release(10);
        finish(run).await.unwrap();

        assert_eq!(
            stage.player.started(),
            spielt(&[
                "mock|A|Satz eins.",
                "mock|B|Satz zwei.",
                "mock|B|Satz drei."
            ])
        );
        // Cache-Schluessel je Stimme: das fertige Audio der alten Stimme bleibt unter
        // ihr liegen (Zurueckwechseln kostet nichts), das der neuen unter ihr.
        assert!(stage.core.has_cached_for("Satz zwei.", Some("A")));
        assert!(stage.core.has_cached_for("Satz zwei.", Some("B")));
        assert!(stage.core.has_cached_for("Satz drei.", Some("B")));
        assert!(!stage.core.has_cached_for("Satz drei.", Some("A")));
    }

    /// Sicherheitsnetz: selbst wenn die Benachrichtigung nie ankommt, prueft die
    /// Pipeline UNMITTELBAR vor dem Abspielen, ob das Audio noch zur aktuellen
    /// Stimme gehoert. Hier wird die Stimme ohne `mark_voice_changed` umgestellt.
    #[tokio::test]
    async fn ein_wechsel_ohne_benachrichtigung_wird_vor_dem_abspielen_bemerkt() {
        let stage = stage("A");
        stage.player.gate_playback();

        let run = stage.run(&SAETZE);
        wait_until("Satz 1 spielt", || stage.player.started().len() == 1).await;
        wait_until("Satz 2 (A) ist fertig", || {
            stage.engine.finished().len() == 2
        })
        .await;
        *stage.core.voice.lock().unwrap() = Some("B".to_string());
        stage.player.release(10);
        finish(run).await.unwrap();

        assert_eq!(
            stage.player.started(),
            spielt(&[
                "mock|A|Satz eins.",
                "mock|B|Satz zwei.",
                "mock|B|Satz drei."
            ]),
            "Satz 2 der alten Stimme durfte nicht mehr gespielt werden"
        );
        assert_eq!(
            stage.engine.started(),
            vec![
                job("Satz eins.", "A"),
                job("Satz zwei.", "A"),
                job("Satz zwei.", "B"),
                job("Satz drei.", "B"),
            ]
        );
    }

    /// FEHLERFALL "Wechsel direkt nach dem Start" (Phase Starting, noch vor dem
    /// ersten gesprochenen Satz): die Berechnung des ersten Satzes haengt, die
    /// Stimme wechselt -- gehoert wird nur die neue.
    #[tokio::test]
    async fn wechsel_vor_dem_ersten_satz_spielt_nur_die_neue_stimme() {
        let stage = stage("A");
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        *stage.engine.gate.lock().unwrap() = Some(gate.clone());

        let run = stage.run(&SAETZE);
        wait_until("Satz 1 (A) beginnt", || stage.engine.started().len() == 1).await;
        stage.switch_voice("B");
        wait_until("Satz 1 (B) beginnt", || stage.engine.started().len() == 2).await;
        assert!(
            stage.player.started().is_empty(),
            "noch ist nichts zu hoeren"
        );

        gate.add_permits(10);
        finish(run).await.unwrap();

        assert_eq!(
            stage.player.started(),
            spielt(&[
                "mock|B|Satz eins.",
                "mock|B|Satz zwei.",
                "mock|B|Satz drei."
            ])
        );
        assert!(
            stage
                .engine
                .finished()
                .iter()
                .all(|(_, voice)| voice.as_deref() == Some("B")),
            "keine Berechnung der alten Stimme wurde fertig"
        );
    }

    /// Einstellungsbefehl UND `tts_voice_changed` melden denselben Wechsel zweimal.
    /// Die schon laufende Berechnung mit der neuen Stimme darf davon nicht
    /// verworfen werden -- sonst begaenne die Wartezeit von vorn.
    #[tokio::test]
    async fn zwei_meldungen_desselben_wechsels_rechnen_nicht_doppelt() {
        let stage = stage("A");
        let gate = Arc::new(tokio::sync::Semaphore::new(1));
        *stage.engine.gate.lock().unwrap() = Some(gate.clone());
        stage.player.gate_playback();

        let run = stage.run(&SAETZE);
        wait_until("Satz 1 spielt", || stage.player.started().len() == 1).await;
        wait_until("Satz 2 (A) beginnt", || stage.engine.started().len() == 2).await;
        stage.switch_voice("B");
        wait_until("Satz 2 (B) beginnt", || stage.engine.started().len() == 3).await;
        stage.core.mark_voice_changed();
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(
            stage.engine.started().len(),
            3,
            "dieselbe Stimme ein zweites Mal gemeldet: keine neue Berechnung"
        );

        gate.add_permits(10);
        stage.player.release(10);
        finish(run).await.unwrap();

        let second_b = stage
            .engine
            .started()
            .iter()
            .filter(|started| **started == job("Satz zwei.", "B"))
            .count();
        assert_eq!(second_b, 1);
        assert_eq!(
            stage.player.started(),
            spielt(&[
                "mock|A|Satz eins.",
                "mock|B|Satz zwei.",
                "mock|B|Satz drei."
            ])
        );
    }

    /// FEHLERFALL "Abbruch waehrend ein Wechsel laeuft": solange die Sperre des
    /// Wechsels gehalten wird (z. B. waehrend ein Server startet), wartet die
    /// Synthese -- aber Stopp und Pause wirken trotzdem sofort.
    #[tokio::test]
    async fn ein_abbruch_an_der_wechsel_sperre_haelt_niemanden_auf() {
        let stage = stage("A");
        let switch = stage.core.lock_voice_switch().await;

        let run = stage.run(&SAETZE);
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(
            stage.engine.calls.load(Ordering::SeqCst),
            0,
            "waehrend des Wechsels wird nichts synthetisiert"
        );
        assert!(stage.player.started().is_empty());

        stage.core.cancel_core();
        let result = finish(run).await;
        assert!(result.is_ok(), "ein Abbruch ist kein Fehler: {result:?}");
        assert_eq!(stage.engine.calls.load(Ordering::SeqCst), 0);
        assert!(stage.player.started().is_empty());
        assert_eq!(stage.core.phase(), TtsPhase::Ready);
        drop(switch);
    }

    /// Dauert der Wechsel nur kurz, geht es danach genau da weiter, wo es stand --
    /// mit der Stimme, die jetzt gilt.
    #[tokio::test]
    async fn die_synthese_wartet_den_wechsel_ab_und_liest_dann_weiter() {
        let stage = stage("A");
        let switch = stage.core.lock_voice_switch().await;
        let run = stage.run(&SAETZE);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(stage.engine.calls.load(Ordering::SeqCst), 0);
        *stage.core.voice.lock().unwrap() = Some("B".to_string());
        stage.core.mark_voice_changed();
        drop(switch);
        finish(run).await.unwrap();
        assert_eq!(
            stage.player.started(),
            spielt(&[
                "mock|B|Satz eins.",
                "mock|B|Satz zwei.",
                "mock|B|Satz drei."
            ])
        );
    }

    /// FEHLERFALL "Abbruch waehrend der Neuberechnung": Stopp nach einem Wechsel
    /// beendet den laufenden Satz und die Sitzung sofort; nichts Neues beginnt.
    #[tokio::test]
    async fn ein_abbruch_waehrend_der_neuberechnung_beendet_alles_sofort() {
        let stage = stage("A");
        let gate = Arc::new(tokio::sync::Semaphore::new(1));
        *stage.engine.gate.lock().unwrap() = Some(gate.clone());
        stage.player.gate_playback();

        let run = stage.run(&SAETZE);
        wait_until("Satz 1 spielt", || stage.player.started().len() == 1).await;
        wait_until("Satz 2 (A) beginnt", || stage.engine.started().len() == 2).await;
        stage.switch_voice("B");
        wait_until("Satz 2 (B) beginnt", || stage.engine.started().len() == 3).await;

        stage.core.cancel_core();
        let result = finish(run).await;
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(stage.player.started(), spielt(&["mock|A|Satz eins."]));
        assert_eq!(
            stage.player.returned(),
            vec![("mock|A|Satz eins.".to_string(), true)],
            "der laufende Satz wurde abgebrochen"
        );
    }

    /// Eine ANDERE Engine mit derselben Stimme (etwa von Piper zu einem Anbieter)
    /// ist ebenfalls ein Wechsel: der Cache-Tag unterscheidet sie.
    #[tokio::test]
    async fn ein_engine_wechsel_mit_gleicher_stimme_zaehlt_als_wechsel() {
        let stage = stage("A");
        let gate = Arc::new(tokio::sync::Semaphore::new(1));
        *stage.engine.gate.lock().unwrap() = Some(gate.clone());
        stage.player.gate_playback();
        let other = Arc::new(MockEngine::tagged("alt"));

        let run = stage.run(&SAETZE);
        wait_until("Satz 1 spielt", || stage.player.started().len() == 1).await;
        wait_until("Satz 2 beginnt", || stage.engine.started().len() == 2).await;
        *stage.core.engine.lock().unwrap() = EngineImpl::Mock(Arc::clone(&other));
        stage.core.mark_voice_changed();
        wait_until("die neue Engine uebernimmt Satz 2", || {
            other.started().len() == 1
        })
        .await;

        gate.add_permits(10);
        stage.player.release(10);
        finish(run).await.unwrap();

        assert_eq!(
            stage.player.started(),
            spielt(&["mock|A|Satz eins.", "alt|A|Satz zwei.", "alt|A|Satz drei."])
        );
        assert_eq!(
            other.started(),
            vec![job("Satz zwei.", "A"), job("Satz drei.", "A")]
        );
        assert_ne!(
            stage.engine.cache_tag(Some("A")),
            other.cache_tag(Some("A")),
            "ohne verschiedene Tags saehe der Cache beide Engines als eine"
        );
    }

    /// Sprecher aus dem Skript gelten nur mit einer Engine, die Stimmen wechseln
    /// kann, UND ohne feste Stimme im Stimmenfeld -- und das wird je Satz
    /// entschieden, nicht nur beim Start.
    #[tokio::test]
    async fn sprecher_im_skript_gelten_nur_ohne_feste_stimme() {
        let stage = stage("fest");
        stage.engine.voice_switching.store(true, Ordering::SeqCst);
        let dialog = || {
            vec![
                ("Satz eins.".to_string(), Some("anna".to_string())),
                ("Satz zwei.".to_string(), Some("ben".to_string())),
                ("Satz drei.".to_string(), None),
            ]
        };

        // "Skript mit Sprechern": die Sprecher gelten, "None" nimmt die eingestellte.
        stage.core.fixed_voice.store(false, Ordering::SeqCst);
        stage
            .core
            .speak_sentence_run(dialog(), 0, None, None)
            .await
            .unwrap();
        assert_eq!(
            stage.engine.started(),
            vec![
                job("Satz eins.", "anna"),
                job("Satz zwei.", "ben"),
                job("Satz drei.", "fest"),
            ]
        );

        // Feste Stimme gewaehlt: sie liest alles.
        stage.core.fixed_voice.store(true, Ordering::SeqCst);
        let again: Vec<Utterance> = vec![
            ("Satz vier.".to_string(), Some("anna".to_string())),
            ("Satz fuenf.".to_string(), Some("ben".to_string())),
        ];
        stage
            .core
            .speak_sentence_run(again, 0, None, None)
            .await
            .unwrap();
        assert_eq!(
            stage.engine.started()[3..],
            [job("Satz vier.", "fest"), job("Satz fuenf.", "fest")]
        );

        // Eine Engine ohne Stimmwechsel liest in jedem Fall mit der einen Stimme.
        stage.engine.voice_switching.store(false, Ordering::SeqCst);
        stage.core.fixed_voice.store(false, Ordering::SeqCst);
        assert_eq!(stage.core.utterance_voice(Some(&"anna".to_string())), None);
        stage.engine.voice_switching.store(true, Ordering::SeqCst);
        assert_eq!(
            stage.core.utterance_voice(Some(&"anna".to_string())),
            Some("anna".to_string())
        );
        assert_eq!(stage.core.utterance_voice(None), None);
    }

    /// Der Zaehler: die Meldung zu Beginn eines Laufs hat dieselbe Form wie die
    /// nach einem gesprochenen Satz.
    #[test]
    fn die_fortschrittsmeldung_traegt_position_und_gesamtzahl() {
        assert_eq!(
            speak_progress_payload(0, 6),
            serde_json::json!({ "position": 0, "total": 6 })
        );
        assert_eq!(
            speak_progress_payload(3, 12),
            serde_json::json!({ "position": 3, "total": 12 })
        );
    }

    // ------------------------------------------------------------------
    // Abkuerzungen: zentral vor der Synthese, Cache-Schluessel am gesprochenen Text
    // ------------------------------------------------------------------

    /// Der gesprochene Text -- nicht der angezeigte -- geht an die Engine und in
    /// den Cache-Schluessel. Beide Schreibweisen treffen DENSELBEN Eintrag.
    #[tokio::test]
    async fn abkuerzungen_werden_vor_synthese_und_cache_schluessel_ausgeschrieben() {
        let stage = stage("A");
        let shown = "Das kostet ca. 20 Euro, d. h. nicht viel.";
        let spoken = "Das kostet circa 20 Euro, das heißt nicht viel.";

        stage.core.fetch_wav(1, 42, shown, None).await.unwrap();
        assert_eq!(stage.engine.started(), vec![job(spoken, "A")]);
        assert!(stage.core.has_cached_for(shown, Some("A")));
        assert!(stage.core.has_cached_for(spoken, Some("A")));

        // Zweiter Abruf: aus dem Cache, keine zweite Synthese.
        stage.core.fetch_wav(1, 42, shown, None).await.unwrap();
        assert_eq!(stage.engine.calls.load(Ordering::SeqCst), 1);
    }

    /// Sprachdienst (ADR-0021): `fetch_wav_uncached` liest keinen Cache und schreibt keinen
    /// (weder Speicher noch Platte); ein vorhandener Eintrag bleibt unberuehrt.
    #[tokio::test]
    async fn fetch_wav_uncached_beruehrt_den_cache_nicht() {
        let stage = stage("A");
        let dir = tempfile::tempdir().unwrap();
        *stage.core.cache_dir.lock().unwrap() = Some(dir.path().to_path_buf());
        let text = "Hallo Welt, das ist ein ganz gewöhnlicher Satz.";
        let key = WavCache::key("mock/A", text, 42, Some("A"));

        stage
            .core
            .fetch_wav_uncached(1, 42, text, None, None)
            .await
            .unwrap();
        assert!(stage.core.wav_cache.lock().unwrap().get(key).is_none());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);

        // Zweimal sprechen heisst zweimal synthetisieren: kein Treffer aus dem Cache.
        stage
            .core
            .fetch_wav_uncached(1, 42, text, None, None)
            .await
            .unwrap();
        assert_eq!(stage.engine.calls.load(Ordering::SeqCst), 2);

        // Ein Eintrag des normalen Vorlesens wird weder gelesen noch veraendert.
        stage.core.fetch_wav(1, 42, text, None).await.unwrap();
        let files = std::fs::read_dir(dir.path()).unwrap().count();
        let calls = stage.engine.calls.load(Ordering::SeqCst);
        stage
            .core
            .fetch_wav_uncached(1, 42, text, None, None)
            .await
            .unwrap();
        assert_eq!(stage.engine.calls.load(Ordering::SeqCst), calls + 1);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), files);
    }

    // ------------------------------------------------------------------
    // Aussprache-Regeln eines Assistenten (lva#556): Gesprächshäppchen mit Schutzbereichen
    // durch `wav_fuer_gespraech` (Trimmen, Kappen, Tags, Leerraum, Ausschreiben, Cache)
    // ------------------------------------------------------------------

    use super::aussprache::{aus_paaren, AusspracheTeil};

    #[tokio::test]
    async fn lexikonwechsel_bildet_neue_cache_schluessel_ohne_den_cache_zu_leeren() {
        let stage = stage("A");
        let wort = "QVZ USB Beurlaubung";
        let original = stage.core.wav_fuer_gespraech(wort, &Schutz::leer(), None).await.unwrap();
        assert_eq!(engine_text_im_wav(&original), "QVZ U-Es-Be Be-urlaubung");
        let regel = |aussprache: &str| lexikon::LexikonEintrag {
            wort: "QVZ".into(), aussprache: aussprache.into(), gross_klein: true,
        };
        *stage.core.lexikon.lock().unwrap() = Ok(vec![regel("Es-A-Pe")]);
        assert!(!stage.core.has_cached_for(wort, Some("A")));
        let neu = stage.core.wav_fuer_gespraech(wort, &Schutz::leer(), None).await.unwrap();
        assert_eq!(engine_text_im_wav(&neu), "Es-A-Pe U-Es-Be Be-urlaubung");
        assert!(stage.core.has_cached_for(wort, Some("A")));
        assert!(im_cache(&stage, "QVZ U-Es-Be Be-urlaubung"));
        assert!(im_cache(&stage, "Es-A-Pe U-Es-Be Be-urlaubung"));
        // Ein anderer Eintrag, aber derselbe fertige Text: keine weitere Synthese.
        *stage.core.lexikon.lock().unwrap() = Ok(vec![regel("Es-A-Pe"), lexikon::LexikonEintrag {
            wort: "USB".into(), aussprache: "U-Es-Be".into(), gross_klein: true,
        }]);
        assert_eq!(stage.core.wav_fuer_gespraech(wort, &Schutz::leer(), None).await.unwrap(), neu);
        assert_eq!(stage.engine.calls.load(Ordering::SeqCst), 2);
        *stage.core.lexikon.lock().unwrap() = Ok(Vec::new());
        assert_eq!(stage.core.wav_fuer_gespraech(wort, &Schutz::leer(), None).await.unwrap(), original);
        assert_eq!(stage.engine.calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn lexikon_assistentenschutz_geht_vor_und_lesefehler_laesst_nur_das_lexikon_aus() {
        let stage = stage("A");
        *stage.core.lexikon.lock().unwrap() = Ok(vec![lexikon::LexikonEintrag {
            wort: "USB".into(), aussprache: "SAP ca. 31.5.".into(), gross_klein: true,
        }]);
        let (text, schutz) = aus_paaren(&[("USB", true), (" USB", false)]);
        let wav = stage.core.wav_fuer_gespraech(&text, &schutz, None).await.unwrap();
        assert_eq!(engine_text_im_wav(&wav), "USB SAP ca. 31.5.");
        // Probetext bleibt selbst bei einer gleichnamigen Regel unveraendert.
        let probe = Schutz::aus_bereichen(vec![0..text.len()]);
        assert_eq!(stage.core.spoken_text_geschuetzt(&stage.core.engine_snapshot(), &text, &probe).unwrap(), text);
        *stage.core.lexikon.lock().unwrap() = Err("synthetischer Lesefehler".into());
        // Ein Lexikonfehler sperrt die Synthese nicht: das Lexikon wird ausgelassen (der
        // Cache-Schluessel entsteht aus dem Text ohne Lexikon, also kein Treffer des alten Textes).
        assert!(!stage.core.has_cached_for(&text, Some("A")));
        let wav = stage.core.wav_fuer_gespraech(&text, &schutz, None).await.unwrap();
        // Assistentenschutz bleibt aktiv, normale Kuerzelausschreibung ebenso.
        assert_eq!(engine_text_im_wav(&wav), "USB U-Es-Be");
        assert_eq!(stage.engine.calls.load(Ordering::SeqCst), 2);
    }

    type Paare<'a> = &'a [(&'a str, bool)];

    /// Ein Gesprächshäppchen aus Stücken (`true`: vom Assistenten eingesetzt) durch den Kern; der
    /// Text, der an der Engine ankam.
    async fn gesprochen(stage: &Stage, paare: Paare<'_>) -> String {
        let (text, schutz) = aus_paaren(paare);
        stage
            .core
            .wav_fuer_gespraech(&text, &schutz, None)
            .await
            .unwrap();
        stage
            .engine
            .started()
            .last()
            .expect("die Engine bekam einen Auftrag")
            .0
            .clone()
    }

    /// Dieselben Stücke ohne jede Ersetzung: der Text, wie ihn der alte Weg bekäme.
    fn ungeschuetzt(paare: Paare<'_>) -> Vec<(&str, bool)> {
        paare.iter().map(|(t, _)| (*t, false)).collect()
    }

    fn im_cache(stage: &Stage, engine_text: &str) -> bool {
        let seed = *stage.core.seed.lock().unwrap();
        let key = WavCache::key("mock/A", engine_text, seed, Some("A"));
        stage.core.wav_cache.lock().unwrap().get(key).is_some()
    }

    /// Der Text, den die Attrappe in ihr WAV schreibt (`<engine>|<stimme>|<text>` hinter `RIFF`).
    fn engine_text_im_wav(wav: &[u8]) -> String {
        let label = String::from_utf8_lossy(&wav[4..])
            .trim_end_matches('\0')
            .to_string();
        label
            .strip_prefix("mock|A|")
            .expect("Beschriftung der Attrappe")
            .to_string()
    }

    /// Eingesetzte Aussprachen bleiben, wie sie sind: das Ausschreiben (Datum, Lexikon, Tabelle,
    /// Punktregeln) greift nur in den Rest. Dieselben Wörter ohne Ersetzung werden ausgeschrieben.
    #[tokio::test]
    async fn gespraech_eingesetzte_stuecke_umgehen_das_ausschreiben() {
        let paare: Paare = &[
            ("Wir besprechen die ", false),
            ("Beurlaubung", true),
            (" ca. am 31.5. ", false),
            ("z. B.", true),
            (" morgen.", false),
        ];
        let mit = stage("A");
        assert_eq!(
            gesprochen(&mit, paare).await,
            "Wir besprechen die Beurlaubung circa am 31. Mai z. B. morgen."
        );
        let ohne = stage("A");
        assert_eq!(
            gesprochen(&ohne, &ungeschuetzt(paare)).await,
            "Wir besprechen die Be-urlaubung circa am 31. Mai zum Beispiel morgen."
        );
    }

    /// Schutz nur über den fertigen Engine-Text: zwei Wege, die zu verschiedenem Text führen,
    /// trennen sich im Cache (zwei Synthesen, zwei Einträge, jedes Audio zu seinem Text); die
    /// Wiederholung trifft jeweils ihren Eintrag.
    #[tokio::test]
    async fn gespraech_verschiedene_engine_texte_trennen_den_cache() {
        let stage = stage("A");
        let geschuetzt: Paare = &[
            ("Die ", false),
            ("Beurlaubung", true),
            (" beginnt bald.", false),
        ];
        let offen = ungeschuetzt(geschuetzt);
        let (t1, s1) = aus_paaren(geschuetzt);
        let (t2, s2) = aus_paaren(&offen);

        let wav1 = stage.core.wav_fuer_gespraech(&t1, &s1, None).await.unwrap();
        let wav2 = stage.core.wav_fuer_gespraech(&t2, &s2, None).await.unwrap();
        assert_eq!(stage.engine.calls.load(Ordering::SeqCst), 2);
        assert_eq!(engine_text_im_wav(&wav1), "Die Beurlaubung beginnt bald.");
        assert_eq!(engine_text_im_wav(&wav2), "Die Be-urlaubung beginnt bald.");
        assert!(im_cache(&stage, "Die Beurlaubung beginnt bald."));
        assert!(im_cache(&stage, "Die Be-urlaubung beginnt bald."));

        // Wiederholung: aus dem Cache, jede zu ihrem Eintrag.
        let wieder1 = stage.core.wav_fuer_gespraech(&t1, &s1, None).await.unwrap();
        let wieder2 = stage.core.wav_fuer_gespraech(&t2, &s2, None).await.unwrap();
        assert_eq!(stage.engine.calls.load(Ordering::SeqCst), 2);
        assert_eq!((wieder1, wieder2), (wav1, wav2));
    }

    /// Der Schlüssel entsteht allein aus dem Engine-Text: kommt er auf zwei Wegen zustande
    /// (eingesetzt oder vom Lexikon ausgeschrieben), ist es derselbe Eintrag, ohne zweite Synthese.
    #[tokio::test]
    async fn gespraech_gleicher_engine_text_teilt_den_cache_eintrag() {
        let stage = stage("A");
        let eingesetzt: Paare = &[
            ("Die ", false),
            ("Be-urlaubung", true),
            (" beginnt bald.", false),
        ];
        let gewoehnlich: Paare = &[("Die Beurlaubung beginnt bald.", false)];
        assert_eq!(
            gesprochen(&stage, eingesetzt).await,
            "Die Be-urlaubung beginnt bald."
        );
        let (text, schutz) = aus_paaren(gewoehnlich);
        let wav = stage
            .core
            .wav_fuer_gespraech(&text, &schutz, None)
            .await
            .unwrap();
        assert_eq!(
            stage.engine.calls.load(Ordering::SeqCst),
            1,
            "gleicher Engine-Text: aus dem Cache"
        );
        assert_eq!(engine_text_im_wav(&wav), "Die Be-urlaubung beginnt bald.");
    }

    /// Marken gehen vor, bei jeder Tag-Fähigkeit: `[la` + `c` + `hen]` ist erst zusammengesetzt ein
    /// Tag (das eingesetzte `c` liegt dann in ihm), und `[slower]`/`[Q1]` werden je nach Engine
    /// behalten oder entfernt; die eingesetzte `Beurlaubung` bleibt in allen drei Fällen.
    #[tokio::test]
    async fn gespraech_marken_gehen_vor_bei_jeder_tag_faehigkeit() {
        let paare: Paare = &[
            ("Das war wirklich sehr [la", false),
            ("c", true),
            (
                "hen] ca. lustig, sagte sie [slower] und ging in die ",
                false,
            ),
            ("Beurlaubung", true),
            (" dann [Q1] nach Hause.", false),
        ];
        // Stil-Tags (Fish): alles bleibt stehen, nur ausserhalb der Tags wird ausgeschrieben.
        let fish = stage("A");
        fish.engine.style_tags.store(true, Ordering::SeqCst);
        assert_eq!(
            gesprochen(&fish, paare).await,
            "Das war wirklich sehr [lachen] circa lustig, sagte sie [slower] und ging in die \
             Beurlaubung dann [Q1] nach Hause."
        );
        // Ohne Stil-Tags (Piper): alle Tags und der Leerraum daneben fallen weg.
        let piper = stage("A");
        assert_eq!(
            gesprochen(&piper, paare).await,
            "Das war wirklich sehr circa lustig, sagte sie und ging in die Beurlaubung dann nach Hause."
        );
        // Tempo-Tags (Phonon): nur `[slower]` bleibt.
        let phonon = stage("A");
        phonon.engine.pace_tags.store(true, Ordering::SeqCst);
        assert_eq!(
            gesprochen(&phonon, paare).await,
            "Das war wirklich sehr circa lustig, sagte sie [slower] und ging in die Beurlaubung \
             dann nach Hause."
        );
    }

    /// Sprechermarker `<…>` sind Marken: ein eingesetzter Punkt in `<Dr. Anna:ruhig>` bleibt, und
    /// nichts im Marker wird ausgeschrieben.
    #[tokio::test]
    async fn gespraech_sprechermarker_bleiben_unberuehrt() {
        let paare: Paare = &[
            ("<Dr", false),
            (".", true),
            (
                " Anna:ruhig> Hallo, wir sehen uns ca. zehn Minuten lang im Büro.",
                false,
            ),
        ];
        let stage = stage("A");
        assert_eq!(
            gesprochen(&stage, paare).await,
            "<Dr. Anna:ruhig> Hallo, wir sehen uns circa zehn Minuten lang im Büro."
        );
    }

    /// Trimmen und Kappen (in Zeichen, mit Umlauten davor) nehmen die Schutzbereiche mit: der
    /// Schutz sitzt nach dem Schnitt am selben Stück, ein abgeschnittenes Stück ist ganz weg oder
    /// nur noch ein Rest, kein Bereich zeigt ins Leere.
    #[tokio::test]
    async fn gespraech_trimmen_und_kappen_nehmen_die_schutzbereiche_mit() {
        let paare: Paare = &[
            ("   Das Büro der Familie Müller kostet im Monat ", false),
            ("ca.", true),
            (" 20 Euro Miete.   ", false),
        ];
        let bis = "Das Büro der Familie Müller kostet im Monat ca.";
        let zeichen = bis.chars().count() as u32;
        assert!(
            bis.len() > bis.chars().count(),
            "Mehrbyte-Zeichen vor dem Stück"
        );

        // Nur getrimmt (Kappung greift nicht): `ca.` bleibt, ungeschützt wird es ausgeschrieben.
        let getrimmt = stage("A");
        assert_eq!(
            gesprochen(&getrimmt, paare).await,
            "Das Büro der Familie Müller kostet im Monat ca. 20 Euro Miete."
        );
        let getrimmt_offen = stage("A");
        assert_eq!(
            gesprochen(&getrimmt_offen, &ungeschuetzt(paare)).await,
            "Das Büro der Familie Müller kostet im Monat circa 20 Euro Miete."
        );

        // Schnitt genau hinter dem Stück.
        let genau = stage("A");
        *genau.core.max_chars.lock().unwrap() = zeichen;
        assert_eq!(gesprochen(&genau, paare).await, bis);
        let genau_offen = stage("A");
        *genau_offen.core.max_chars.lock().unwrap() = zeichen;
        assert_eq!(
            gesprochen(&genau_offen, &ungeschuetzt(paare)).await,
            "Das Büro der Familie Müller kostet im Monat circa.",
            "am Textende bleibt der Satzpunkt hinter der ausgeschriebenen Abkürzung"
        );

        // Schnitt mitten im Stück: ein Rest `ca` bleibt, ohne Punkt gibt es nichts auszuschreiben.
        let mitten = stage("A");
        *mitten.core.max_chars.lock().unwrap() = zeichen - 1;
        assert_eq!(
            gesprochen(&mitten, paare).await,
            "Das Büro der Familie Müller kostet im Monat ca"
        );

        // Schnitt vor dem Stück: es ist ganz weg, der Rest läuft wie gewöhnlich.
        let davor = stage("A");
        *davor.core.max_chars.lock().unwrap() = zeichen - 4;
        assert_eq!(
            gesprochen(&davor, paare).await,
            "Das Büro der Familie Müller kostet im Monat"
        );
    }

    /// Die Leerraumglättung (Piper, Phonon) lässt eingesetzte Stücke stehen und glättet den Rest:
    /// mehrfache Leerzeichen werden eins.
    #[tokio::test]
    async fn gespraech_leerraum_wird_geglaettet_das_eingesetzte_bleibt() {
        let paare: Paare = &[
            ("Das  Büro der Familie   kündigt die ", false),
            ("Beurlaubung", true),
            ("   ca.   morgen   an.", false),
        ];
        let stage = stage("A");
        assert_eq!(
            gesprochen(&stage, paare).await,
            "Das Büro der Familie kündigt die Beurlaubung circa morgen an."
        );
    }

    /// Emoji, CJK und Umlaute vor und zwischen den Stücken verschieben keine Grenze (Bytes, nicht
    /// UTF-16): das eingesetzte Stück bleibt, das gewöhnliche Wort daneben wird ausgeschrieben.
    #[tokio::test]
    async fn gespraech_unicode_und_emoji_verschieben_die_grenzen_nicht() {
        let paare: Paare = &[
            ("Wir sehen 🎉 die Familie Müller im Büro, wo die ", false),
            ("Beurlaubung", true),
            (" 東京 ca. zehn Tage dauert.", false),
        ];
        let stage = stage("A");
        assert_eq!(
            gesprochen(&stage, paare).await,
            "Wir sehen 🎉 die Familie Müller im Büro, wo die Beurlaubung 東京 circa zehn Tage dauert."
        );
    }

    /// Ohne Schutzbereiche ist es der alte Weg: derselbe Text wie vor der Änderung (Trimmen,
    /// Tags ab, Ausschreiben).
    #[tokio::test]
    async fn gespraech_ohne_schutz_laeuft_wie_der_alte_weg() {
        for text in [
            "Das kostet ca. 20 Euro, d. h. nicht viel.",
            "  Bis zum 31.5. ist die Beurlaubung [pause] von Herrn Müller geklärt.  ",
            "Hallo Welt, das ist ein ganz gewöhnlicher Satz.",
        ] {
            let stage = stage("A");
            let wav = stage
                .core
                .wav_fuer_gespraech(text, &Schutz::leer(), None)
                .await
                .unwrap();
            let alt = abbreviations::expand_if_german(&protocol::strip_tag_spans(
                &protocol::prepare_text(text, 5000).unwrap().text,
            ));
            assert_eq!(engine_text_im_wav(&wav), alt, "{text}");
        }
    }

    /// Altdaten: ein Platten-Cache-Eintrag, den die Version VOR dieser Änderung für einen
    /// ausgeschriebenen Satz angelegt hat (Schlüssel aus dem fertigen Engine-Text), wird von einem
    /// Häppchen ohne Schutz weiter getroffen: gleiche Bytes, keine neue Synthese. Der Schlüssel
    /// hat sich nicht geändert (Bedingung 4).
    #[tokio::test]
    async fn gespraech_ohne_schutz_trifft_einen_alten_platten_cache_eintrag() {
        let stage = stage("A");
        let dir = tempfile::tempdir().unwrap();
        *stage.core.cache_dir.lock().unwrap() = Some(dir.path().to_path_buf());
        let seed = *stage.core.seed.lock().unwrap();
        let key = WavCache::key(
            "mock/A",
            "Das kostet circa 20 Euro, das heißt nicht viel.",
            seed,
            Some("A"),
        );
        let mut alt = b"RIFF-ALTER-EINTRAG".to_vec();
        alt.resize(4100, 7);
        std::fs::write(dir.path().join(format!("{key:016x}.wav")), &alt).unwrap();

        let wav = stage
            .core
            .wav_fuer_gespraech(
                "Das kostet ca. 20 Euro, d. h. nicht viel.",
                &Schutz::leer(),
                None,
            )
            .await
            .unwrap();
        assert_eq!(wav, alt, "der alte Eintrag wird getroffen");
        assert_eq!(
            stage.engine.calls.load(Ordering::SeqCst),
            0,
            "keine neue Synthese"
        );
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            1,
            "nichts dazugeschrieben"
        );
    }

    /// Zwei Häppchen mit gleichem Engine-Text, gleichzeitig: eine Synthese, das zweite wartet und
    /// trifft danach den Cache. Bricht das wartende ab, läuft die Synthese des ersten weiter.
    #[tokio::test]
    async fn gespraech_gleicher_engine_text_gleichzeitig_rechnet_nur_einmal() {
        let stage = stage("A");
        let tor = Arc::new(tokio::sync::Semaphore::new(0));
        *stage.engine.gate.lock().unwrap() = Some(Arc::clone(&tor));
        let (t1, s1) = aus_paaren(&[
            ("Die ", false),
            ("Be-urlaubung", true),
            (" beginnt bald.", false),
        ]);
        let (t2, s2) = aus_paaren(&[("Die Beurlaubung beginnt bald.", false)]);
        let abbruch = Arc::new(AtomicBool::new(false));

        let erster = {
            let core = Arc::clone(&stage.core);
            tokio::spawn(async move { core.wav_fuer_gespraech(&t1, &s1, None).await })
        };
        let engine = Arc::clone(&stage.engine);
        wait_until("Beginn der ersten Synthese", || {
            engine.calls.load(Ordering::SeqCst) == 1
        })
        .await;
        let zweiter = {
            let core = Arc::clone(&stage.core);
            tokio::spawn(async move { core.wav_fuer_gespraech(&t2, &s2, None).await })
        };
        // Ein drittes Häppchen mit demselben Text, aber eigenem Abbruch: wartet ebenfalls.
        let (t3, s3) = aus_paaren(&[("Die Beurlaubung beginnt bald.", false)]);
        let dritter = {
            let (core, abbruch) = (Arc::clone(&stage.core), Arc::clone(&abbruch));
            tokio::spawn(async move { core.wav_fuer_gespraech(&t3, &s3, Some(&abbruch)).await })
        };
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(
            stage.engine.calls.load(Ordering::SeqCst),
            1,
            "die beiden anderen warten auf die laufende Synthese"
        );

        abbruch.store(true, Ordering::SeqCst);
        let dritter = tokio::time::timeout(Duration::from_secs(5), dritter)
            .await
            .expect("das wartende Häppchen endet nach dem Abbruch")
            .unwrap();
        assert_eq!(dritter, Err("abgebrochen".to_string()));

        tor.add_permits(1);
        let erster = finish_wav(erster).await.unwrap();
        let zweiter = finish_wav(zweiter).await.unwrap();
        assert_eq!(erster, zweiter, "dasselbe Audio, einmal berechnet");
        assert_eq!(stage.engine.calls.load(Ordering::SeqCst), 1);
        assert!(im_cache(&stage, "Die Be-urlaubung beginnt bald."));
        assert!(stage.core.inflight.lock().unwrap().is_empty());
    }

    async fn finish_wav(
        lauf: tokio::task::JoinHandle<Result<Vec<u8>, String>>,
    ) -> Result<Vec<u8>, String> {
        tokio::time::timeout(Duration::from_secs(5), lauf)
            .await
            .expect("das Häppchen endet nicht")
            .expect("der Task ist abgestürzt")
    }

    /// Engine-Fehler: der Fehler kommt an, es bleibt weder ein Cache-Eintrag noch eine Belegung
    /// zurück, und das nächste Häppchen mit demselben Text rechnet neu.
    #[tokio::test]
    async fn gespraech_engine_fehler_hinterlaesst_weder_cache_eintrag_noch_belegung() {
        let stage = stage("A");
        let (text, schutz) = aus_paaren(&[
            ("Die ", false),
            ("Beurlaubung", true),
            (" beginnt bald.", false),
        ]);
        stage.engine.fail.store(true, Ordering::SeqCst);
        let fehler = stage
            .core
            .wav_fuer_gespraech(&text, &schutz, None)
            .await
            .unwrap_err();
        assert_eq!(fehler, "Engine-Fehler (Test)");
        assert!(!im_cache(&stage, "Die Beurlaubung beginnt bald."));
        assert!(stage.core.inflight.lock().unwrap().is_empty());

        stage.engine.fail.store(false, Ordering::SeqCst);
        stage
            .core
            .wav_fuer_gespraech(&text, &schutz, None)
            .await
            .unwrap();
        assert_eq!(stage.engine.calls.load(Ordering::SeqCst), 2);
        assert!(im_cache(&stage, "Die Beurlaubung beginnt bald."));
    }

    /// Abbruch mitten in der Synthese: `abgebrochen`, kein Cache-Eintrag, keine Belegung; die
    /// Folge-Synthese desselben Häppchens läuft und füllt den Cache.
    #[tokio::test]
    async fn gespraech_abbruch_waehrend_der_synthese_laesst_nichts_zurueck() {
        let stage = stage("A");
        let tor = Arc::new(tokio::sync::Semaphore::new(0));
        *stage.engine.gate.lock().unwrap() = Some(Arc::clone(&tor));
        let (text, schutz) = aus_paaren(&[
            ("Die ", false),
            ("Beurlaubung", true),
            (" beginnt bald.", false),
        ]);
        let abbruch = Arc::new(AtomicBool::new(false));
        let lauf = {
            let (core, abbruch) = (Arc::clone(&stage.core), Arc::clone(&abbruch));
            let (text, schutz) = (text.clone(), schutz.clone());
            tokio::spawn(async move {
                core.wav_fuer_gespraech(&text, &schutz, Some(&abbruch))
                    .await
            })
        };
        let engine = Arc::clone(&stage.engine);
        wait_until("Beginn der Synthese", || {
            engine.calls.load(Ordering::SeqCst) == 1
        })
        .await;
        abbruch.store(true, Ordering::SeqCst);
        assert_eq!(finish_wav(lauf).await, Err("abgebrochen".to_string()));
        assert!(
            stage.engine.finished().is_empty(),
            "die Synthese wurde fallengelassen"
        );
        assert!(!im_cache(&stage, "Die Beurlaubung beginnt bald."));
        assert!(stage.core.inflight.lock().unwrap().is_empty());

        *stage.engine.gate.lock().unwrap() = None;
        let wav = stage
            .core
            .wav_fuer_gespraech(&text, &schutz, None)
            .await
            .unwrap();
        assert_eq!(engine_text_im_wav(&wav), "Die Beurlaubung beginnt bald.");
        assert_eq!(stage.engine.calls.load(Ordering::SeqCst), 2);
        assert!(im_cache(&stage, "Die Beurlaubung beginnt bald."));
    }

    /// Die gemeinsamen Fälle (`aussprache-pruefstaende.json`, Abschnitt `ersetzung`) so, wie sie
    /// über die Schnittstelle kommen: `teile` als JSON zu `AusspracheTeil` (serde), daraus die
    /// Schutzbereiche, durch den Kern bis zur Engine, für jede Tag-Fähigkeit. Jedes eingesetzte Stück
    /// (außerhalb von Tags) kommt unverändert an der Engine an.
    #[tokio::test]
    async fn gespraech_teile_aus_der_gemeinsamen_json_kommen_unveraendert_an_der_engine_an() {
        const PRUEFSTAENDE: &str =
            include_str!("../../../../../shared/assistenten/aussprache-pruefstaende.json");
        let wurzel: serde_json::Value = serde_json::from_str(PRUEFSTAENDE).expect("JSON");
        let faelle = wurzel["ersetzung"].as_array().expect("Abschnitt ersetzung");
        assert_eq!(
            faelle.len(),
            44,
            "die Datei hat sich geändert: Fälle prüfen"
        );
        let ohne_leerraum = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();

        for (name, einstellen) in [
            ("Piper", (false, false)),
            ("Fish", (true, false)),
            ("Phonon", (false, true)),
        ] {
            for fall in faelle {
                let text = fall["erwartet"].as_str().unwrap();
                let teile: Vec<AusspracheTeil> =
                    serde_json::from_value(fall["teile"].clone()).expect("teile wie über IPC");
                let schutz = Schutz::aus_teilen(text, &teile).expect("Stücke ergeben den Text");
                let stage = stage("A");
                stage
                    .engine
                    .style_tags
                    .store(einstellen.0, Ordering::SeqCst);
                stage.engine.pace_tags.store(einstellen.1, Ordering::SeqCst);
                let fallname = fall["name"].as_str().unwrap();
                let ergebnis = stage.core.wav_fuer_gespraech(text, &schutz, None).await;
                if text.trim().is_empty() {
                    assert_eq!(
                        ergebnis,
                        Err("empty text".to_string()),
                        "{fallname} ({name})"
                    );
                    continue;
                }
                let an_engine = engine_text_im_wav(
                    &ergebnis.unwrap_or_else(|e| panic!("{fallname} ({name}): {e}")),
                );
                let tags = protocol::tag_spans(text);
                let mut ab = 0usize;
                for teil in &teile {
                    let (von, bis) = (ab, ab + teil.text.len());
                    ab = bis;
                    let im_tag = tags.iter().any(|t| t.start < bis && von < t.end);
                    if !teil.ersetzt || im_tag {
                        continue;
                    }
                    assert!(
                        ohne_leerraum(&an_engine).contains(&ohne_leerraum(&teil.text)),
                        "{fallname} ({name}): eingesetztes Stück {:?} fehlt in {an_engine:?}",
                        teil.text
                    );
                }

                // Probe mit derselben Gliederung (Unicode, Leerraum, Tags, Zeilenumbrüche der Fälle): jedes
                // eingesetzte Stück ist `ca.`, das das Ausschreiben sonst zu `circa` machte. Es muss an der
                // Engine unverändert ankommen, soweit es nicht in einem Tag liegt.
                let probe: Vec<AusspracheTeil> = teile
                    .iter()
                    .map(|t| AusspracheTeil {
                        text: if t.ersetzt {
                            "ca.".to_string()
                        } else {
                            t.text.clone()
                        },
                        ersetzt: t.ersetzt,
                    })
                    .collect();
                let text2: String = probe.iter().map(|t| t.text.as_str()).collect();
                let schutz2 = Schutz::aus_teilen(&text2, &probe).expect("Stücke ergeben den Text");
                let wav2 = stage
                    .core
                    .wav_fuer_gespraech(&text2, &schutz2, None)
                    .await
                    .unwrap_or_else(|e| panic!("{fallname} ({name}) Probe: {e}"));
                let an_engine2 = engine_text_im_wav(&wav2);
                let tags2 = protocol::tag_spans(&text2);
                let mut ab = 0usize;
                let mut erwartet = 0usize;
                for t in &probe {
                    let (von, bis) = (ab, ab + t.text.len());
                    ab = bis;
                    if t.ersetzt && !tags2.iter().any(|g| g.start < bis && von < g.end) {
                        erwartet += 1;
                    }
                }
                assert!(
                    an_engine2.matches("ca.").count() >= erwartet,
                    "{fallname} ({name}): {erwartet} eingesetzte `ca.` erwartet, an der Engine {an_engine2:?}"
                );
            }
        }
    }

    /// Texte ohne Abkuerzung behalten ihren Schluessel und ihren Wortlaut.
    #[tokio::test]
    async fn texte_ohne_abkuerzung_bleiben_unveraendert() {
        let stage = stage("A");
        let text = "Hallo Welt, das ist ein ganz gewöhnlicher Satz.";
        stage.core.fetch_wav(1, 42, text, None).await.unwrap();
        assert_eq!(stage.engine.started(), vec![job(text, "A")]);
        let key = WavCache::key("mock/A", text, 42, Some("A"));
        assert!(stage.core.wav_cache.lock().unwrap().get(key).is_some());
    }

    /// Nur deutscher Text: im englischen hiesse "Dr." "Doctor", nicht "Doktor".
    #[tokio::test]
    async fn englischer_text_wird_nicht_ausgeschrieben() {
        let stage = stage("A");
        let text = "Dr. Smith said that the report is due, and it was a quiet evening.";
        stage.core.fetch_wav(1, 42, text, None).await.unwrap();
        assert_eq!(stage.engine.started(), vec![job(text, "A")]);
    }

    /// Stil-Tags bleiben bei Engines, die sie verstehen (Fish), unberuehrt; bei
    /// Engines ohne Stil-Tags (Piper) fliegen sie raus -- ausgeschrieben wird in
    /// beiden Faellen.
    #[tokio::test]
    async fn tags_bleiben_je_nach_engine_und_die_abkuerzung_wird_trotzdem_ausgeschrieben() {
        let text = "[laughing] Das ist ca. 5 Euro, und das ist nicht gut.";

        let fish_like = stage("A");
        fish_like.engine.style_tags.store(true, Ordering::SeqCst);
        fish_like.core.fetch_wav(1, 42, text, None).await.unwrap();
        assert_eq!(
            fish_like.engine.started(),
            vec![job(
                "[laughing] Das ist circa 5 Euro, und das ist nicht gut.",
                "A"
            )]
        );

        let piper_like = stage("A");
        piper_like.core.fetch_wav(1, 42, text, None).await.unwrap();
        assert_eq!(
            piper_like.engine.started(),
            vec![job("Das ist circa 5 Euro, und das ist nicht gut.", "A")]
        );
    }

    /// lva#1252: Eine vorhandene, aber unlesbare Übersetzung (hier ein Ordner an ihrer
    /// Stelle) wird nicht ersetzt; eine fehlende oder lesbare wird geschrieben.
    #[test]
    fn unlesbare_uebersetzung_wird_nicht_ersetzt() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("translations");
        translation_ablegen(&dir, "neu", "Hello").unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("neu.txt")).unwrap(),
            "Hello"
        );
        translation_ablegen(&dir, "neu", "Hi").unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("neu.txt")).unwrap(), "Hi");
        std::fs::create_dir_all(dir.join("kaputt.txt").join("innen")).unwrap();
        assert!(translation_ablegen(&dir, "kaputt", "Hello").is_err());
        assert!(dir.join("kaputt.txt").join("innen").is_dir());
    }

    #[test]
    fn fruehere_korrektur_wird_trotz_maschineller_fassung_angeboten() {
        // lva#1249, Codex Runde 1: Seite B übersetzt dasselbe Original neu (v3). Das
        // Angebot der alten Korrektur (v2) für Seite A bleibt, bis A eine eigene hat.
        let t = tempfile::tempdir().unwrap();
        let dir = t.path();
        let text = "Guten Tag.";
        std::fs::write(
            dir.join(format!("{}.txt", earlier_key(text, "English"))),
            "Hi there.",
        )
        .unwrap();
        std::fs::write(
            dir.join(format!("{}.txt", translation_key(text, "English"))),
            "Good day.",
        )
        .unwrap();
        assert_eq!(
            fruehere_angebot(dir, Some("page_a"), text, "English").as_deref(),
            Some("Hi there.")
        );
        std::fs::write(
            dir.join(format!("{}.txt", correction_key("page_b", text, "English"))),
            "Hello.",
        )
        .unwrap();
        assert_eq!(
            fruehere_angebot(dir, Some("page_a"), text, "English").as_deref(),
            Some("Hi there."),
            "Korrektur einer anderen Seite verdeckt das Angebot nicht"
        );
        std::fs::write(
            dir.join(format!("{}.txt", correction_key("page_a", text, "English"))),
            "Hi there.",
        )
        .unwrap();
        assert_eq!(fruehere_angebot(dir, Some("page_a"), text, "English"), None);
    }

    #[test]
    fn unlesbare_korrektur_ist_ein_fehler_nicht_die_maschinelle_fassung() {
        // lva#1249, Codex Runde 6: Eine Korrekturdatei, die da ist, sich aber nicht
        // lesen lässt, darf nicht als „nicht vorhanden“ gelten.
        let t = tempfile::tempdir().unwrap();
        let dir = t.path();
        let text = "Guten Tag.";
        std::fs::write(
            dir.join(format!("{}.txt", translation_key(text, "English"))),
            "Good day.",
        )
        .unwrap();
        assert_eq!(
            uebersetzung_nachschlagen(dir, Some("page_a"), text, "English").unwrap(),
            Some("Good day.".to_string()),
            "ohne Korrektur: die maschinelle Fassung"
        );
        assert_eq!(
            uebersetzung_nachschlagen(dir, Some("page_a"), "Fehlt.", "English").unwrap(),
            None,
            "nichts da: bestätigt nicht vorhanden"
        );
        let korrektur = dir.join(format!("{}.txt", correction_key("page_a", text, "English")));
        std::fs::write(&korrektur, [0x4bu8, 0xff, 0xfe]).unwrap();
        assert!(uebersetzung_nachschlagen(dir, Some("page_a"), text, "English").is_err());
        // Rand des Originals wie beim Ablegen: dieselbe Datei.
        assert!(
            uebersetzung_nachschlagen(dir, Some("page_a"), " Guten Tag.\n", "English").is_err()
        );
        std::fs::write(&korrektur, "Hello.").unwrap();
        assert_eq!(
            uebersetzung_nachschlagen(dir, Some("page_a"), text, "English").unwrap(),
            Some("Hello.".to_string())
        );
    }

    #[test]
    fn uebersetzung_ohne_gueltigen_text_wird_nicht_ersetzt() {
        // Beim Nachschlagen ist ungültiges UTF-8 ein Fehltreffer; die Neuübersetzung
        // darf die Datei trotzdem nicht ersetzen (lva#1252, Codex Runde 1).
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("translations");
        std::fs::create_dir_all(&dir).unwrap();
        let alt = [0x4bu8, 0xff, 0xfe, 0x6f];
        std::fs::write(dir.join("k.txt"), alt).unwrap();
        assert!(translation_ablegen(&dir, "k", "Neu").is_err());
        assert_eq!(std::fs::read(dir.join("k.txt")).unwrap(), alt);
        let reste: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
        assert_eq!(reste.len(), 1);
    }

    /// Bestand aus main: Korrekturen lagen unter v2, ohne Seite (lva#1256).
    fn v2_bestand(text: &str, alt: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let v2 = t
            .path()
            .join(format!("{}.txt", earlier_key(text, "English")));
        std::fs::write(&v2, alt).unwrap();
        (t, v2)
    }

    /// Seite aus der Zeit vor, bzw. nach dem Schreiben der v2-Datei.
    const ALTE_SEITE: &str = "page_1000000000000";
    const NEUE_SEITE: &str = "page_9000000000000";

    /// Seite mit diesem Original, als „English“ geführt, zuletzt zu `geaendert_ms` gespeichert.
    fn beleg(page: &str, original: &str, geaendert_ms: u128) -> SeitenBeleg {
        SeitenBeleg {
            id: page.to_string(),
            stand: Some(SeitenStand {
                original: original.to_string(),
                sprachen: vec!["English".to_string()],
                geaendert_ms,
            }),
        }
    }

    fn uebernimm(
        dir: &std::path::Path,
        page: &str,
        texte: &[&str],
    ) -> Result<Option<String>, String> {
        uebernimm_mit(dir, page, texte, &|| vec![beleg(page, texte[0], 0)])
    }

    fn uebernimm_mit(
        dir: &std::path::Path,
        page: &str,
        texte: &[&str],
        seiten: &dyn Fn() -> Vec<SeitenBeleg>,
    ) -> Result<Option<String>, String> {
        let texte: Vec<String> = texte.iter().map(|t| t.to_string()).collect();
        fruehere_uebernehmen(
            dir,
            page,
            &texte,
            "English",
            || Ok(seiten()),
            |dir, ziel, wert| feld::KERN.uebernimm(dir, ziel, wert),
        )
    }

    fn korrektur_datei(dir: &std::path::Path, page: &str, text: &str) -> std::path::PathBuf {
        dir.join(format!("{}.txt", correction_key(page, text, "English")))
    }

    /// Korrektur des Felds, gleich ob im Feldstand oder noch im Bestand.
    fn korrektur_von(dir: &std::path::Path, page: &str, text: &str) -> Option<String> {
        let ziel = feld::Ziel {
            seite: Some(page),
            text,
            lang: "English",
        };
        feld::KERN.korrektur(dir, &ziel).unwrap()
    }

    #[test]
    fn fruehere_fassung_wird_einmal_als_korrektur_der_seite_uebernommen() {
        let (t, v2) = v2_bestand("Guten Tag.", "Hi there.");
        let dir = t.path();
        for _ in 0..2 {
            assert_eq!(
                uebernimm(dir, ALTE_SEITE, &["Guten Tag."])
                    .unwrap()
                    .as_deref(),
                Some("Hi there.")
            );
        }
        assert_eq!(
            uebersetzung_nachschlagen(dir, Some(ALTE_SEITE), "Guten Tag.", "English").unwrap(),
            Some("Hi there.".to_string())
        );
        assert_eq!(
            std::fs::read_to_string(&v2).unwrap(),
            "Hi there.",
            "v2 bleibt"
        );
        assert_eq!(
            fruehere_angebot(dir, Some(ALTE_SEITE), "Guten Tag.", "English"),
            None
        );
    }

    #[test]
    fn uebernahme_ersetzt_keine_korrektur_und_weicht_v3() {
        let (t, _) = v2_bestand("Guten Tag.", "Hi there.");
        let dir = t.path();
        std::fs::write(
            korrektur_datei(dir, ALTE_SEITE, "Guten Tag."),
            "Neu getippt.",
        )
        .unwrap();
        assert_eq!(
            uebernimm(dir, ALTE_SEITE, &["Guten Tag."])
                .unwrap()
                .as_deref(),
            Some("Neu getippt.")
        );
        std::fs::write(
            dir.join(format!("{}.txt", translation_key("Guten Tag.", "English"))),
            "Good day.",
        )
        .unwrap();
        let andere = "page_1000000000001";
        assert_eq!(
            uebernimm(dir, andere, &["Guten Tag."]).unwrap().as_deref(),
            Some("Good day.")
        );
        assert_eq!(korrektur_von(dir, andere, "Guten Tag."), None);
    }

    #[test]
    fn spaeter_angelegte_seite_uebernimmt_nichts() {
        let (t, _) = v2_bestand("Guten Tag.", "Hi there.");
        let dir = t.path();
        assert_eq!(uebernimm(dir, NEUE_SEITE, &["Guten Tag."]).unwrap(), None);
        assert_eq!(korrektur_von(dir, NEUE_SEITE, "Guten Tag."), None);
        assert_eq!(
            seite_angelegt_ms("page_17300000000001"),
            Some(1_730_000_000_000)
        );
        assert_eq!(seite_angelegt_ms("page_abc"), None);
    }

    /// Ohne eindeutige Zuordnung wird nichts übernommen; das Angebot bleibt (lva#1256).
    #[test]
    fn mehrdeutige_fruehere_fassung_wird_nur_angeboten() {
        let (t, _) = v2_bestand("Guten Tag.", "Hi there.");
        let dir = t.path();
        let zweite = "page_1000000000001";
        type Seiten = Box<dyn Fn() -> Vec<SeitenBeleg>>;
        let faelle: [(&str, Seiten); 5] = [
            (
                "zwei gleichlautende Seiten",
                Box::new(move || {
                    vec![
                        beleg(ALTE_SEITE, "Guten Tag.", 0),
                        beleg(zweite, "Guten {{S. 2}} Tag.", 0),
                    ]
                }),
            ),
            (
                "Original seit der v2-Datei gespeichert",
                Box::new(|| vec![beleg(ALTE_SEITE, "Guten Tag.", u128::MAX)]),
            ),
            (
                "andere Seite nicht lesbar",
                Box::new(move || {
                    vec![
                        beleg(ALTE_SEITE, "Guten Tag.", 0),
                        SeitenBeleg {
                            id: zweite.to_string(),
                            stand: None,
                        },
                    ]
                }),
            ),
            (
                "Seite führt ein anderes Original",
                Box::new(|| vec![beleg(ALTE_SEITE, "Guten Abend.", 0)]),
            ),
            ("Bestand nicht ermittelbar", Box::new(Vec::new)),
        ];
        for (fall, seiten) in &faelle {
            assert_eq!(
                uebernimm_mit(dir, ALTE_SEITE, &["Guten Tag."], seiten.as_ref()).unwrap(),
                None,
                "{fall}"
            );
            assert_eq!(korrektur_von(dir, ALTE_SEITE, "Guten Tag."), None, "{fall}");
        }
        // Unbekannte Anlagezeit: keine Kennung der Form `page_<ms>`.
        assert_eq!(uebernimm(dir, "page_alt", &["Guten Tag."]).unwrap(), None);
        assert_eq!(
            fruehere_angebot(dir, Some(ALTE_SEITE), "Guten Tag.", "English").as_deref(),
            Some("Hi there.")
        );
    }

    #[test]
    fn seitenstand_fuer_die_zuordnung() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path();
        let leer = seiten_stand(dir).unwrap();
        assert!(leer.original.is_empty() && leer.sprachen.is_empty());
        std::fs::write(
            dir.join("state.json"),
            r#"{"text":"Guten Tag.","translatedLangs":["English"]}"#,
        )
        .unwrap();
        let stand = seiten_stand(dir).unwrap();
        assert_eq!(stand.original, "Guten Tag.");
        assert_eq!(stand.sprachen, ["English"]);
        assert!(stand.geaendert_ms > 1_000_000_000_000);
        std::fs::remove_file(dir.join("state.json")).unwrap();
        std::fs::create_dir(dir.join("state.json")).unwrap();
        assert!(seiten_stand(dir).is_none(), "nicht lesbar ist nicht leer");
    }

    #[test]
    fn ausdruecklicher_start_liefert_die_korrektur_der_seite() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path();
        let text = "Guten Tag.";
        let start = |page: &str| uebersetzung_fuer_start(dir, Some(page), text, "English");
        assert_eq!(start(ALTE_SEITE), None);
        std::fs::write(korrektur_datei(dir, ALTE_SEITE, text), "Hello.").unwrap();
        assert_eq!(start(ALTE_SEITE).as_deref(), Some("Hello."));
        assert_eq!(start(NEUE_SEITE), None, "Korrektur einer anderen Seite");
        std::fs::write(
            dir.join(format!("{}.txt", translation_key(text, "English"))),
            "Good day.",
        )
        .unwrap();
        assert_eq!(start(ALTE_SEITE).as_deref(), Some("Hello."));
        // Geleertes Feld: ausdrücklich neu übersetzt, also weg damit.
        std::fs::write(korrektur_datei(dir, ALTE_SEITE, text), "").unwrap();
        // Das geleerte Feld ist jetzt ohne Korrektur.
        std::fs::remove_dir_all(dir.join("felder")).ok();
        assert_eq!(start(ALTE_SEITE).as_deref(), Some("Good day."));
        assert_eq!(korrektur_von(dir, ALTE_SEITE, text), None);
    }

    #[test]
    fn aeltere_schreibweise_wird_unter_dem_original_abgelegt() {
        let (t, _) = v2_bestand("Guten Tag.", "Hi there.");
        let dir = t.path();
        let original = "[[S.1]] Guten Tag.";
        assert_eq!(
            uebernimm(dir, ALTE_SEITE, &[original, "Guten Tag."])
                .unwrap()
                .as_deref(),
            Some("Hi there.")
        );
        assert_eq!(
            korrektur_von(dir, ALTE_SEITE, original).as_deref(),
            Some("Hi there.")
        );
        assert_eq!(uebernimm(dir, ALTE_SEITE, &["Fehlt."]).unwrap(), None);
    }

    #[test]
    fn unlesbare_fruehere_fassung_ist_ein_fehler_und_bleibt() {
        let (t, v2) = v2_bestand("Guten Tag.", "");
        let dir = t.path();
        std::fs::write(&v2, [0x4bu8, 0xff, 0xfe]).unwrap();
        assert!(uebernimm(dir, ALTE_SEITE, &["Guten Tag."]).is_err());
        assert_eq!(korrektur_von(dir, ALTE_SEITE, "Guten Tag."), None);
        assert_eq!(std::fs::read(&v2).unwrap(), [0x4bu8, 0xff, 0xfe]);
    }

    #[test]
    fn scheiterndes_ablegen_liefert_den_text_und_wird_wiederholt() {
        let (t, v2) = v2_bestand("Guten Tag.", "Hi there.");
        let dir = t.path();
        let voll = fruehere_uebernehmen(
            dir,
            ALTE_SEITE,
            &["Guten Tag.".to_string()],
            "English",
            || Ok(vec![beleg(ALTE_SEITE, "Guten Tag.", 0)]),
            |_, _, _| Err("Datenträger voll".to_string()),
        );
        assert_eq!(voll.unwrap().as_deref(), Some("Hi there."));
        assert!(v2.exists());
        assert_eq!(korrektur_von(dir, ALTE_SEITE, "Guten Tag."), None);
        uebernimm(dir, ALTE_SEITE, &["Guten Tag."]).unwrap();
        assert_eq!(
            korrektur_von(dir, ALTE_SEITE, "Guten Tag.").as_deref(),
            Some("Hi there.")
        );
    }

    /// Leere Korrektur der Seite verdeckt die maschinelle Fassung (lva#1256).
    #[test]
    fn leere_korrektur_faellt_nicht_auf_die_maschine_zurueck() {
        let dir = std::env::temp_dir().join(format!(
            "lva-1256-leer-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let text = "Ein Satz.";
        let maschine = dir.join(format!("{}.txt", super::translation_key(text, "English")));
        std::fs::write(&maschine, "One sentence.").unwrap();
        let korrektur = dir.join(format!(
            "{}.txt",
            super::correction_key("p1", text, "English")
        ));
        std::fs::write(&korrektur, "").unwrap();
        assert_eq!(
            super::uebersetzung_nachschlagen(&dir, Some("p1"), text, "English").unwrap(),
            Some(String::new())
        );
        assert_eq!(
            super::uebersetzung_nachschlagen(&dir, Some("p2"), text, "English").unwrap(),
            Some("One sentence.".to_string())
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
