use crate::audio_toolkit::{apply_custom_words, filter_transcription_output};
use crate::managers::audio::AudioRecordingManager;
use crate::managers::model::{EngineType, ModelManager};
use crate::paste_session::HeldOutcome;
use crate::refinement::injection::InjectionHandle;
use crate::refinement::ollama::{OllamaRefiner, RefinementStage};
use crate::refinement::sentences::complete_sentence_ranges;
use crate::refinement::validator::validate as validate_refinement;
use crate::settings::{
    get_settings, AppSettings, ModelUnloadTimeout, OrtAcceleratorSetting,
    TranscribeAcceleratorSetting,
};
use anyhow::Result;
use log::{debug, error, info, warn};
use serde::{Deserialize, Serialize};
use specta::Type;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime};
use tauri::{AppHandle, Emitter, Manager};
use tauri_specta::Event;
use transcribe_cpp::{
    Backend, Feature, Model, ModelOptions, ParakeetStreamOptions, RunExtension, RunOptions,
    Session, SessionOptions, StreamExtension, StreamOptions, Task, WhisperRunOptions,
};
use transcribe_rs::{
    onnx::{
        canary::CanaryModel,
        cohere::CohereModel,
        gigaam::GigaAMModel,
        moonshine::{MoonshineModel, MoonshineVariant, StreamingModel},
        parakeet::{ParakeetModel, ParakeetParams, TimestampGranularity},
        sense_voice::{SenseVoiceModel, SenseVoiceParams},
        Quantization,
    },
    SpeechModel, TranscribeOptions,
};

const STREAM_PERF_LOG_INTERVAL: Duration = Duration::from_secs(5);
const STREAM_FINALIZE_REPLY_TIMEOUT: Duration = Duration::from_secs(30);

/// Serialisiert das Laden nativer transcribe-cpp-Modelle prozessweit.
///
/// `Model::load_with` initialisiert dabei das ggml-Backend (`ggml_backend_vk_init`),
/// und das ist nicht threadsicher: Laden zwei Threads gleichzeitig (Startmodell und
/// Besprechungsimport aus der Warteschlange), bricht der Vulkan-Loader mit
/// `__fastfail` ab (0xc0000409 in vulkan-1.dll, Absturz beim Start seit 0.31.14).
/// Jeder Aufrufer haelt diese Sperre ueber Laden UND Sitzungsanlage.
pub(crate) fn transcribe_cpp_load_lock() -> MutexGuard<'static, ()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn panic_payload_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_string()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "unknown panic".to_string()
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ModelStateEvent {
    pub event_type: String,
    pub model_id: Option<String>,
    pub model_name: Option<String>,
    pub error: Option<String>,
}

/// Live transcription snapshot emitted to the overlay during a streaming run.
/// `committed` is the append-only, flicker-free prefix; `tentative` is the
/// volatile suffix the model may still rewrite.
#[derive(Clone, Debug, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct StreamTextEvent {
    pub committed: String,
    pub tentative: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StreamTextMode {
    Native,
    /// Parakeet's streaming decoder only appends token IDs, so its normalized
    /// full text is append-only. The native committed projection can stall at a
    /// sentence boundary because it compares normalized full text with
    /// individually decoded token text whose whitespace is not normalized.
    ParakeetAuthoritative,
}

struct StreamTextProjector {
    mode: StreamTextMode,
    committed: String,
}

impl StreamTextProjector {
    fn new(mode: StreamTextMode) -> Self {
        Self {
            mode,
            committed: String::new(),
        }
    }

    fn project(&mut self, text: &transcribe_cpp::StreamText) -> StreamTextEvent {
        if self.mode == StreamTextMode::Native {
            return StreamTextEvent {
                committed: text.committed.clone(),
                tentative: text.tentative.clone(),
            };
        }

        if text.full.starts_with(&self.committed) {
            self.committed.clone_from(&text.full);
        } else {
            // Parakeet's raw token stream is append-only. If that invariant ever
            // changes upstream, keep the already-injected prefix rather than
            // duplicating or dropping text in the target application.
            warn!(
                "Parakeet streaming full text rewrote its committed prefix \
                 (previous_bytes={}, current_bytes={}); preserving the injected prefix",
                self.committed.len(),
                text.full.len()
            );
        }

        StreamTextEvent {
            committed: self.committed.clone(),
            tentative: String::new(),
        }
    }
}

/// Phase of the streaming overlay card, emitted to drive its UI state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum StreamPhase {
    /// Receiving audio / live text (or waiting for the stream to begin). Rust
    /// does not emit this today; the frontend starts in this phase and Rust only
    /// emits transitions away from it.
    Listening,
    /// Finalizing or post-processing — show a spinner.
    Working,
}

/// Semantic kind of "working" phase, used to localize the spinner label.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum StreamWorkKind {
    Transcribing,
    Polishing,
}

/// Emitted to switch the streaming overlay to a working spinner.
#[derive(Clone, Debug, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct StreamPhaseEvent {
    pub phase: StreamPhase,
    /// Present only when `phase` is `Working`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<StreamWorkKind>,
}

/// Commands sent to the streaming worker thread. Audio frames and the finalize
/// request travel the same channel so FIFO ordering guarantees every fed frame
/// is processed before finalize runs.
enum StreamCmd {
    Feed(Vec<f32>),
    /// Flush the stream and reply with the final text, or `None` if no stream
    /// was ever active (caller should fall back to batch transcription).
    Finalize(mpsc::Sender<Option<String>>),
    Cancel,
}

/// Routes real-time audio frames to the active streaming worker. Shared between
/// the [`TranscriptionManager`] (opens/closes the route) and the audio recorder's
/// per-frame callback (feeds frames). The recorder holds an `Arc<StreamRouter>`
/// directly, so a frame with no stream pending costs a single relaxed atomic
/// load — no Tauri state lookup, no mutex lock.
pub struct StreamRouter {
    /// Command channel to the active streaming worker, present from
    /// `start_stream` until `finalize_stream`/`cancel_stream`.
    tx: Mutex<Option<mpsc::Sender<StreamCmd>>>,
    /// True while a stream is pending or active (channel is open). The audio
    /// callback checks this first to avoid the mutex lock when no stream runs.
    open: Arc<AtomicBool>,
}

impl StreamRouter {
    fn new() -> Self {
        Self {
            tx: Mutex::new(None),
            open: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Open a fresh command channel for a new streaming session, returning the
    /// receiver the worker should drain. Caller must ensure no prior channel is
    /// still open.
    fn open(&self) -> mpsc::Receiver<StreamCmd> {
        let (tx, rx) = mpsc::channel::<StreamCmd>();
        *self.tx.lock().unwrap() = Some(tx);
        self.open.store(true, Ordering::Relaxed);
        rx
    }

    /// Take the sender out (closing the channel to new feeds). Returns the
    /// sender so the caller can send the final `Finalize`/`Cancel` command.
    fn take(&self) -> Option<mpsc::Sender<StreamCmd>> {
        self.open.store(false, Ordering::Relaxed);
        self.tx.lock().unwrap().take()
    }

    /// Drop the channel and mark closed without sending a final command (used
    /// when the worker exits without a finalize/cancel handshake).
    fn clear(&self) {
        self.open.store(false, Ordering::Relaxed);
        *self.tx.lock().unwrap() = None;
    }

    /// Forward a 16 kHz frame to the active streaming worker. Cheap no-op (a
    /// single relaxed atomic load) when no stream is pending.
    pub fn feed(&self, frame: &[f32]) {
        if !self.open.load(Ordering::Relaxed) {
            return;
        }
        if let Some(tx) = self.tx.lock().unwrap().as_ref() {
            let _ = tx.send(StreamCmd::Feed(frame.to_vec()));
        }
    }

    /// Whether a stream is pending or active.
    pub fn is_open(&self) -> bool {
        self.open.load(Ordering::Relaxed)
    }
}

enum LoadedEngine {
    /// Whisper-family models (whisper, breeze-asr, custom .bin/.gguf) via
    /// transcribe-cpp. Holds the live `Session`, which keeps its `Model` alive
    /// internally, so repeated dictation reuses the session without reloading.
    TranscribeCpp(Session),
    Parakeet(ParakeetModel),
    Moonshine(MoonshineModel),
    MoonshineStreaming(StreamingModel),
    SenseVoice(SenseVoiceModel),
    GigaAM(GigaAMModel),
    Canary(CanaryModel),
    Cohere(CohereModel),
}

/// U7: eine EIGENE Engine fuer einen weiteren gleichzeitigen Import der
/// Warteschlange (`meetings::queue`). transcribe-cpp 0.2.4 erlaubt auf einem
/// `Model` hoechstens einen laufenden Aufruf ueber alle Sitzungen; echte
/// Gleichzeitigkeit braucht ein eigenes `Model` (und damit das Modell noch
/// einmal im Speicher). Darum steht das Speicher-Tor der Warteschlange davor.
pub struct ExtraEngine {
    /// `None`, solange ein Aufruf die Engine gerade benutzt (oder nach einer
    /// Panik in der Engine: dann ist sie verworfen).
    engine: Option<LoadedEngine>,
    model_id: String,
}

thread_local! {
    /// U7: die eigene Engine des Import-Threads, der sie gebunden hat. Wer sie
    /// hat, transkribiert mit ihr statt mit der gemeinsamen Engine
    /// (`transcribe_segments`); das Laden und Wiederherstellen von Modellen
    /// (`initiate_model_load_inner`) fasst die gemeinsame Engine dann nicht an.
    static BOUND_ENGINE: std::cell::RefCell<Option<ExtraEngine>> =
        const { std::cell::RefCell::new(None) };
}

/// Haelt die gebundene Engine; beim Loeschen wird sie freigegeben (und damit
/// ihr Speicher), auch nach einer Panik im Import. Gilt nur im Thread, der sie
/// erzeugt hat.
pub struct ExtraEngineBinding {
    _not_send: std::marker::PhantomData<*const ()>,
}

/// Bindet `engine` an den aktuellen Thread, bis die Rueckgabe faellt. Haelt der
/// Thread schon eine eigene Engine, wird NICHT ersetzt: `engine` kommt als Fehler
/// zurueck (und faellt beim Aufrufer). Sonst entfernte der Guard der zweiten Bindung
/// beim Fallen die Engine der ersten, deren Lauf dann ohne Engine dastuende.
pub fn bind_extra_engine(engine: ExtraEngine) -> Result<ExtraEngineBinding, ExtraEngine> {
    BOUND_ENGINE.with(|bound| {
        let mut bound = bound.borrow_mut();
        if bound.is_some() {
            return Err(engine);
        }
        *bound = Some(engine);
        Ok(ExtraEngineBinding {
            _not_send: std::marker::PhantomData,
        })
    })
}

impl Drop for ExtraEngineBinding {
    fn drop(&mut self) {
        // Try-Variante: waehrend des Thread-Endes kann der Schluessel schon weg sein.
        let _ = BOUND_ENGINE.try_with(|bound| {
            bound.borrow_mut().take();
        });
    }
}

/// Hat dieser Thread eine eigene Engine gebunden?
pub fn extra_engine_bound() -> bool {
    BOUND_ENGINE.with(|bound| bound.borrow().is_some())
}

/// Hoerbuchpause: die Bindung bleibt, damit kein Modellwechsel die primaere
/// Diktatengine anfasst. Nur den privaten Modellinhalt dieses Threads freigeben.
pub fn suspend_bound_engine() {
    BOUND_ENGINE.with(|bound| {
        if let Some(extra) = bound.borrow_mut().as_mut() {
            extra.engine.take();
        }
    });
}

fn take_bound_engine() -> Option<LoadedEngine> {
    BOUND_ENGINE.with(|bound| bound.borrow_mut().as_mut().and_then(|e| e.engine.take()))
}

fn put_back_bound_engine(engine: LoadedEngine) {
    BOUND_ENGINE.with(|bound| {
        if let Some(extra) = bound.borrow_mut().as_mut() {
            extra.engine = Some(engine);
        }
    });
}

fn bound_model_id() -> Option<String> {
    BOUND_ENGINE.with(|bound| bound.borrow().as_ref().map(|e| e.model_id.clone()))
}

/// RAII guard that clears the `is_loading` flag and notifies waiters on drop.
/// Ensures the loading flag is always reset, even on early returns or panics.
pub struct LoadingGuard {
    is_loading: Arc<Mutex<bool>>,
    loading_condvar: Arc<Condvar>,
}

impl Drop for LoadingGuard {
    fn drop(&mut self) {
        // Recover from a poisoned mutex instead of panicking —
        // a panic inside Drop calls abort().
        let mut is_loading = match self.is_loading.lock() {
            Ok(g) => g,
            Err(e) => {
                warn!("Recovered poisoned is_loading mutex during LoadingGuard drop — a panic occurred earlier this session");
                e.into_inner()
            }
        };
        *is_loading = false;
        self.loading_condvar.notify_all();
    }
}

/// RAII guard that clears the streaming worker/lease flags on any worker exit -
/// normal return, early return, or a panic in an engine call that unwinds the
/// detached worker thread. Tokens prevent an older worker from clearing a newer
/// worker's state if a start/finalize race ever slips through.
struct StreamWorkerGuard<'a> {
    manager: &'a TranscriptionManager,
    leased_model_id: Option<String>,
    worker_id: u64,
    active_stream_worker: Arc<AtomicU64>,
    active_engine_lease: Arc<AtomicU64>,
    stream_active: Arc<AtomicBool>,
}

impl Drop for StreamWorkerGuard<'_> {
    fn drop(&mut self) {
        // A panic drops the borrowed engine. Invalidate its loaded ID as well,
        // unless this worker already returned it or a different model replaced it.
        if thread::panicking()
            && self.leased_model_id.is_some()
            && self.manager.get_current_model() == self.leased_model_id
        {
            let _ = self.manager.unload_model();
        }
        if self.active_stream_worker.load(Ordering::Acquire) == self.worker_id {
            self.stream_active.store(false, Ordering::Release);
        }
        let _ = self.active_engine_lease.compare_exchange(
            self.worker_id,
            0,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        let _ = self.active_stream_worker.compare_exchange(
            self.worker_id,
            0,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }
}

#[derive(Clone)]
pub struct TranscriptionManager {
    /// Bytes of the streaming run's *committed* text already inserted into the
    /// target application. Committed text is final by definition, so injecting
    /// only its growth is safe: nothing already in the user's document is ever
    /// revised or has to be retracted.
    stream_injected_len: Arc<AtomicUsize>,
    /// Raw committed byte offset through which sentence boundaries have already
    /// been scheduled for refinement.
    stream_refinement_scanned_len: Arc<AtomicUsize>,
    /// Monotonic identity for commands/results belonging to one dictation.
    next_injection_run_id: Arc<AtomicU64>,
    active_injection_run_id: Arc<AtomicU64>,
    injection: InjectionHandle,
    active_refinement: Arc<Mutex<Option<ActiveRefinementRun>>>,

    engine: Arc<Mutex<Option<LoadedEngine>>>,
    model_manager: Arc<ModelManager>,
    app_handle: AppHandle,
    current_model_id: Arc<Mutex<Option<String>>>,
    last_activity: Arc<AtomicU64>,
    shutdown_signal: Arc<AtomicBool>,
    watcher_handle: Arc<Mutex<Option<thread::JoinHandle<()>>>>,
    is_loading: Arc<Mutex<bool>>,
    loading_condvar: Arc<Condvar>,
    reload_model_on_next_use: Arc<AtomicBool>,
    /// Routes real-time audio frames to the active streaming worker; see
    /// [`StreamRouter`]. Shared with the audio recorder so per-frame feeds skip
    /// Tauri state and the manager lock.
    router: Arc<StreamRouter>,
    /// True only while a transcribe-cpp `Stream` is actually in flight (set by
    /// the worker once `stream()` succeeds). Used for overlay/UI decisions.
    stream_active: Arc<AtomicBool>,
    /// Streaming uses four independent flags: router open = frames should route,
    /// worker active = no second worker may start, engine lease = engine is out
    /// of the mutex, stream active = UI should show a live session.
    ///
    /// Monotonic id source for stream workers; zero means "no worker".
    next_stream_worker_id: Arc<AtomicU64>,
    /// Nonzero while a stream worker exists, even if it has not leased the engine
    /// yet. This prevents a second worker from starting after finalize/cancel
    /// closes the router but before the first worker has fully exited.
    active_stream_worker: Arc<AtomicU64>,
    /// Nonzero while the streaming worker has taken the engine out of `engine`.
    /// Excludes concurrent workers while the engine is borrowed. Loaded status
    /// follows `current_model_id`, including during batch transcription.
    active_engine_lease: Arc<AtomicU64>,
}

#[derive(Clone)]
struct ActiveRefinementRun {
    id: u64,
    refiner: OllamaRefiner,
    debug_mode: bool,
}

fn log_refinement_rejection(
    stage: &str,
    failure: crate::refinement::validator::ValidationFailure,
    debug_mode: bool,
    original: &str,
    candidate: &str,
) {
    // Transcript content only ever reaches logs in debug builds; a production
    // build logs the gate name alone, regardless of debug_mode.
    #[cfg(debug_assertions)]
    if debug_mode {
        debug!(
            "Text refinement rejected: stage={stage} gate={failure:?} original={original:?} candidate={candidate:?}"
        );
        return;
    }
    #[cfg(not(debug_assertions))]
    let _ = (debug_mode, original, candidate);
    debug!("Text refinement rejected: stage={stage} gate={failure:?}");
}

/// lva#684: Grund eines abgelehnten Extra-Ladens: ein genauer Lauf haelt den Platz
/// (kein Speichermangel). Die Warteschlange erkennt ihn per `downcast_ref`.
#[derive(Debug)]
pub struct ExtraSlotHeld;

impl std::fmt::Display for ExtraSlotHeld {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("an accurate run holds the extra engine slot")
    }
}

impl std::error::Error for ExtraSlotHeld {}

impl TranscriptionManager {
    pub fn new(app_handle: &AppHandle, model_manager: Arc<ModelManager>) -> Result<Self> {
        let injection = InjectionHandle::new(app_handle);
        let manager = Self {
            engine: Arc::new(Mutex::new(None)),
            model_manager,
            app_handle: app_handle.clone(),
            current_model_id: Arc::new(Mutex::new(None)),
            last_activity: Arc::new(AtomicU64::new(Self::now_ms())),
            shutdown_signal: Arc::new(AtomicBool::new(false)),
            watcher_handle: Arc::new(Mutex::new(None)),
            is_loading: Arc::new(Mutex::new(false)),
            loading_condvar: Arc::new(Condvar::new()),
            reload_model_on_next_use: Arc::new(AtomicBool::new(false)),
            router: Arc::new(StreamRouter::new()),
            stream_active: Arc::new(AtomicBool::new(false)),
            next_stream_worker_id: Arc::new(AtomicU64::new(1)),
            active_stream_worker: Arc::new(AtomicU64::new(0)),
            active_engine_lease: Arc::new(AtomicU64::new(0)),
            stream_injected_len: Arc::new(AtomicUsize::new(0)),
            stream_refinement_scanned_len: Arc::new(AtomicUsize::new(0)),
            next_injection_run_id: Arc::new(AtomicU64::new(1)),
            active_injection_run_id: Arc::new(AtomicU64::new(0)),
            injection,
            active_refinement: Arc::new(Mutex::new(None)),
        };

        // Start the idle watcher
        {
            let app_handle_cloned = app_handle.clone();
            let manager_cloned = manager.clone();
            let shutdown_signal = manager.shutdown_signal.clone();
            let handle = thread::spawn(move || {
                debug!("Idle watcher thread started");
                while !shutdown_signal.load(Ordering::Relaxed) {
                    thread::sleep(Duration::from_secs(10)); // Check every 10 seconds

                    // Check shutdown signal again after sleep
                    if shutdown_signal.load(Ordering::Relaxed) {
                        break;
                    }

                    let settings = get_settings(&app_handle_cloned);
                    let timeout = settings.model_unload_timeout;

                    // Skip Immediately — that variant is handled by
                    // maybe_unload_immediately() after each transcription.
                    // Treating it as 0s here would unload the model mid-recording.
                    if timeout == ModelUnloadTimeout::Immediately {
                        continue;
                    }

                    // While recording, keep the idle timer fresh so the
                    // model is never unloaded mid-session.
                    // lva#665: auch eine laufende Besprechungsaufnahme (eigener Recorder): ohne
                    // Sprache gehen keine Bloecke durch die Erkennung, der Leerlaufzaehler
                    // lief ab und entlud das Live-Modell mitten in der Aufnahme.
                    let is_recording = recording_keeps_model(
                        app_handle_cloned
                            .try_state::<Arc<AudioRecordingManager>>()
                            .is_some_and(|a| a.is_recording()),
                        app_handle_cloned
                            .try_state::<Arc<crate::managers::meetings::recorder::MeetingRecorderManager>>()
                            .is_some_and(|m| m.is_recording()),
                    );
                    if is_recording {
                        manager_cloned.touch_activity();
                        continue;
                    }

                    if let Some(limit_seconds) = timeout.to_seconds() {
                        let last = manager_cloned.last_activity.load(Ordering::Relaxed);
                        let now_ms = TranscriptionManager::now_ms();
                        let idle_ms = now_ms.saturating_sub(last);
                        let limit_ms = limit_seconds * 1000;

                        if idle_ms > limit_ms {
                            // idle -> unload
                            // Eine Aufnahme kann nach der Pruefung oben begonnen haben (Start-Rennen,
                            // lva#665): unmittelbar vor dem Entladen noch einmal nachsehen.
                            let recording_now = recording_keeps_model(
                                app_handle_cloned
                                    .try_state::<Arc<AudioRecordingManager>>()
                                    .is_some_and(|a| a.is_recording()),
                                app_handle_cloned
                                    .try_state::<Arc<crate::managers::meetings::recorder::MeetingRecorderManager>>()
                                    .is_some_and(|m| m.is_recording()),
                            );
                            if recording_now {
                                manager_cloned.touch_activity();
                                continue;
                            }
                            if manager_cloned.is_model_loaded() {
                                let unload_start = std::time::Instant::now();
                                info!(
                                    "Model idle for {}s (limit: {}s), unloading",
                                    idle_ms / 1000,
                                    limit_seconds
                                );
                                match manager_cloned.unload_model() {
                                    Ok(()) => {
                                        let unload_duration = unload_start.elapsed();
                                        info!(
                                            "Model unloaded due to inactivity (took {}ms)",
                                            unload_duration.as_millis()
                                        );
                                    }
                                    Err(e) => {
                                        error!("Failed to unload idle model: {}", e);
                                    }
                                }
                            }
                        }
                    }
                }
                debug!("Idle watcher thread shutting down gracefully");
            });
            *manager.watcher_handle.lock().unwrap() = Some(handle);
        }

        Ok(manager)
    }

    /// Lock the engine mutex, recovering from poison if a previous transcription panicked.
    fn lock_engine(&self) -> MutexGuard<'_, Option<LoadedEngine>> {
        self.engine.lock().unwrap_or_else(|poisoned| {
            warn!("Engine mutex was poisoned by a previous panic, recovering");
            poisoned.into_inner()
        })
    }

    /// Läuft gerade ein Ladevorgang? Nur lesend (Sprachdienst, lva#610): `initiate_model_load`
    /// setzt das Flag, bevor es zurückkehrt, ein Auftrag sieht den Vorgang also ohne Verzug.
    pub fn is_loading(&self) -> bool {
        *self
            .is_loading
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn is_model_loaded(&self) -> bool {
        // Batch and streaming both take the engine out of its mutex. The ID is
        // kept until unload/switch/panic, so a borrowed engine stays loaded and
        // an invalidated streaming lease no longer enables the tray action.
        crate::model_lifecycle::logic::asr_unload_enabled(self.get_current_model().as_deref())
    }

    /// Accelerator changes should not disturb the current transcription. Mark
    /// the cached engine stale; the next model-use path reloads it with the
    /// latest settings.
    pub fn reload_model_on_next_use(&self) {
        self.reload_model_on_next_use.store(true, Ordering::Release);
    }

    /// Atomically check whether a model load is in progress and, if not, mark
    /// one as starting. Returns a [`LoadingGuard`] whose [`Drop`] impl will
    /// clear the flag and wake waiters. Returns `None` if a load is already in
    /// progress.
    pub fn try_start_loading(&self) -> Option<LoadingGuard> {
        let mut is_loading = self.is_loading.lock().unwrap();
        if *is_loading {
            return None;
        }
        *is_loading = true;
        Some(LoadingGuard {
            is_loading: self.is_loading.clone(),
            loading_condvar: self.loading_condvar.clone(),
        })
    }

    /// Speicherschutz / "Speicher freigeben": entlaedt das Modell nur, wenn es
    /// gerade nichts tut -- keine Aufnahme, kein Strom, kein Laden, nicht an die
    /// Streaming-Arbeit verliehen -- und seit `min_idle` unbenutzt ist.
    /// Liefert, ob entladen wurde.
    pub fn unload_if_idle(&self, min_idle: Duration) -> bool {
        if !self.is_model_loaded()
            || self.active_engine_lease.load(Ordering::Acquire) != 0
            || self.stream_active.load(Ordering::Acquire)
        {
            return false;
        }
        if self
            .app_handle
            .try_state::<Arc<AudioRecordingManager>>()
            .is_some_and(|a| a.is_recording())
        {
            return false;
        }
        if self.is_loading.try_lock().map(|g| *g).unwrap_or(true) {
            return false;
        }
        let idle_ms = Self::now_ms().saturating_sub(self.last_activity.load(Ordering::Relaxed));
        if idle_ms < min_idle.as_millis() as u64 {
            return false;
        }
        self.unload_model().is_ok()
    }

    pub fn unload_model(&self) -> Result<()> {
        let unload_start = std::time::Instant::now();
        debug!("Starting to unload model");

        {
            let mut engine = self.lock_engine();
            // Dropping the engine frees all resources
            *engine = None;
        }
        {
            let mut current_model = self
                .current_model_id
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            *current_model = None;
        }

        // Emit unloaded event
        let _ = self.app_handle.emit(
            "model-state-changed",
            ModelStateEvent {
                event_type: "unloaded".to_string(),
                model_id: None,
                model_name: None,
                error: None,
            },
        );

        let unload_duration = unload_start.elapsed();
        debug!(
            "Model unloaded manually (took {}ms)",
            unload_duration.as_millis()
        );
        Ok(())
    }

    fn now_ms() -> u64 {
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64
    }

    /// Reset the idle timer to now.
    fn touch_activity(&self) {
        self.last_activity.store(Self::now_ms(), Ordering::Relaxed);
    }

    /// Unloads the model immediately if the setting is enabled and the model is loaded
    pub fn maybe_unload_immediately(&self, context: &str) {
        let settings = get_settings(&self.app_handle);
        if settings.model_unload_timeout == ModelUnloadTimeout::Immediately
            && self.is_model_loaded()
        {
            info!("Immediately unloading model after {}", context);
            if let Err(e) = self.unload_model() {
                warn!("Failed to immediately unload model: {}", e);
            }
        }
    }

    pub fn load_model(&self, model_id: &str) -> Result<()> {
        self.load_model_with_device(model_id, None)
    }

    /// Like [`load_model`](Self::load_model), but lets a caller hard-select the
    /// compute device for this one load by its `transcribe_cpp::devices()`
    /// registry index (the index shown by `--list-devices`). `None` keeps the
    /// persisted accelerator setting (which may be Auto). Only affects
    /// transcribe-cpp (whisper-family) models; the selection is not persisted.
    pub fn load_model_with_device(
        &self,
        model_id: &str,
        device_index: Option<usize>,
    ) -> Result<()> {
        apply_accelerator_settings(&self.app_handle);

        let load_start = std::time::Instant::now();
        debug!("Starting to load model: {}", model_id);

        // Emit loading started event
        let _ = self.app_handle.emit(
            "model-state-changed",
            ModelStateEvent {
                event_type: "loading_started".to_string(),
                model_id: Some(model_id.to_string()),
                model_name: None,
                error: None,
            },
        );

        let model_info = self
            .model_manager
            .get_model_info(model_id)
            .ok_or_else(|| anyhow::anyhow!("Model not found: {}", model_id))?;

        if !model_info.is_downloaded {
            let error_msg = "Model not downloaded";
            let _ = self.app_handle.emit(
                "model-state-changed",
                ModelStateEvent {
                    event_type: "loading_failed".to_string(),
                    model_id: Some(model_id.to_string()),
                    model_name: Some(model_info.name.clone()),
                    error: Some(error_msg.to_string()),
                },
            );
            return Err(anyhow::anyhow!(error_msg));
        }

        let model_path = self.model_manager.get_model_path(model_id)?;

        // Speicherschutz: VOR dem Verwerfen des alten Modells pruefen (dessen
        // Groesse zaehlt als frei); bei Verweigerung bleibt es geladen.
        let credit_mb = self
            .get_current_model()
            .and_then(|id| self.model_manager.get_model_info(&id))
            .map(|m| m.size_mb)
            .unwrap_or(0);
        // lva#579: dieser Ladevorgang steht im gemeinsamen Buch, bis er zu Ende ist;
        // andere Speicher-Tore ziehen ihn ab. Umgekehrt zaehlt hier mit, was
        // gerade sonst laedt (genauer Lauf, eigene Engine der Warteschlange) und
        // in der Messung noch nicht steckt. Erst eintragen, dann pruefen: so sieht
        // immer mindestens eine Seite die andere.
        // Eigene Dateien haben keine Kataloggroesse: dann zaehlt die Datei; bleibt die
        // Groesse unbekannt (0), haelt das Buch den freien Speicher fuer andere Tore
        // so lange fuer unbekannt.
        let ledger = crate::managers::engine_ledger::global();
        let (ledger_mb, gpu_model) = self.load_footprint(model_id);
        let _pending_load = ledger.announce(ledger_mb, gpu_model);
        let loading_elsewhere_mb = ledger.pending_mb().0.saturating_sub(ledger_mb);
        if let Err(message) = crate::memory_guard::check_before_load_blocking(
            &self.app_handle,
            // Eigene Dateien ohne Kataloggroesse zaehlen mit ihrer Dateigroesse.
            model_info
                .size_mb
                .max(ledger_mb)
                .saturating_add(loading_elsewhere_mb),
            credit_mb,
            &model_info.name,
        ) {
            let _ = self.app_handle.emit(
                "model-state-changed",
                ModelStateEvent {
                    event_type: "loading_failed".to_string(),
                    model_id: Some(model_id.to_string()),
                    model_name: Some(model_info.name.clone()),
                    error: Some(message.clone()),
                },
            );
            return Err(anyhow::anyhow!(message));
        }

        // Drop the current engine BEFORE building the new one so transcribe-cpp
        // frees the previous native context first — avoids holding two models at
        // once (peak memory on large GGUFs). Clear the id too: if the new load
        // fails, status should read "no loaded model", not the dropped engine.
        {
            let mut engine = self.lock_engine();
            *engine = None;
        }
        {
            let mut current_model = self.current_model_id.lock().unwrap();
            *current_model = None;
        }
        // loading_started was emitted while the old engine still existed. Once
        // it is dropped, disable unload during the potentially long replacement load.
        if self.app_handle.try_state::<tauri::tray::TrayIcon>().is_some() {
            crate::tray::update_tray_menu(&self.app_handle, None);
        }

        // Create appropriate engine based on model type
        let emit_loading_failed = |error_msg: &str| {
            let _ = self.app_handle.emit(
                "model-state-changed",
                ModelStateEvent {
                    event_type: "loading_failed".to_string(),
                    model_id: Some(model_id.to_string()),
                    model_name: Some(model_info.name.clone()),
                    error: Some(error_msg.to_string()),
                },
            );
        };

        let loaded_engine = self.build_engine(
            model_id,
            &model_info,
            &model_path,
            device_index,
            None,
            false,
            &emit_loading_failed,
        )?;

        // Update the current engine and model ID
        {
            let mut engine = self.lock_engine();
            *engine = Some(loaded_engine);
        }
        {
            let mut current_model = self.current_model_id.lock().unwrap();
            *current_model = Some(model_id.to_string());
        }

        // Reset idle timer so the watcher doesn't immediately unload a just-loaded model
        self.touch_activity();

        // Emit loading completed event
        let _ = self.app_handle.emit(
            "model-state-changed",
            ModelStateEvent {
                event_type: "loading_completed".to_string(),
                model_id: Some(model_id.to_string()),
                model_name: Some(model_info.name.clone()),
                error: None,
            },
        );

        let load_duration = load_start.elapsed();
        debug!(
            "Successfully loaded transcription model: {} (took {}ms)",
            model_id,
            load_duration.as_millis()
        );
        Ok(())
    }

    /// Builds the native engine for `model_id`: no registry events, no swap of
    /// the shared engine. Shared by the normal model load and by the extra
    /// engines of the meeting import queue (U7). `n_threads` (transcribe-cpp
    /// only) caps the CPU threads of the session; `None` keeps the library
    /// default. `emit_loading_failed` reports a failure before it is returned.
    fn build_engine(
        &self,
        model_id: &str,
        model_info: &crate::managers::model::ModelInfo,
        model_path: &std::path::Path,
        device_index: Option<usize>,
        n_threads: Option<i32>,
        force_cpu: bool,
        emit_loading_failed: &dyn Fn(&str),
    ) -> Result<LoadedEngine> {
        let loaded_engine = match model_info.engine_type {
            EngineType::TranscribeCpp => {
                // The whisper backend is chosen at load time (transcribe-cpp has
                // no runtime global). With an explicit `device_index` (the
                // --device-index flag) hard-select that registered device;
                // otherwise re-read the persisted accelerator preference (so an
                // accelerator change marked for reload takes effect here).
                let (backend, device) = match device_index {
                    Some(index) => resolve_device_index(index).inspect_err(|e| {
                        emit_loading_failed(&e.to_string());
                    })?,
                    None => {
                        let settings = get_settings(&self.app_handle);
                        let accelerator =
                            accelerator_for_load(settings.transcribe_accelerator, force_cpu);
                        let device =
                            resolve_gpu_device(accelerator, settings.transcribe_gpu_device);
                        // transcribe-cpp 0.2.4: an explicit device must match a
                        // non-Auto backend, so take the backend from the device.
                        let backend = device
                            .as_ref()
                            .and_then(|d| backend_for_device_kind(&d.kind))
                            .unwrap_or_else(|| select_transcribe_backend(accelerator));
                        (backend, device)
                    }
                };
                let gpu_device = device.as_ref().and_then(|d| d.index);
                let model_options = ModelOptions { backend, device };
                let init_lock = transcribe_cpp_load_lock();
                let model = Model::load_with(&model_path, &model_options).map_err(|e| {
                    let error_msg = format!("Failed to load whisper model {}: {}", model_id, e);
                    emit_loading_failed(&error_msg);
                    anyhow::anyhow!(error_msg)
                })?;
                // The bound backend may differ from the request (e.g. CPU
                // fallback under Auto); log what actually loaded.
                let bound_backend = model.backend();
                let session = match n_threads {
                    Some(n) => model.session_with(&SessionOptions {
                        n_threads: n,
                        ..Default::default()
                    }),
                    None => model.session(),
                }
                .map_err(|e| {
                    let error_msg = format!(
                        "Failed to create session for whisper model {}: {}",
                        model_id, e
                    );
                    emit_loading_failed(&error_msg);
                    anyhow::anyhow!(error_msg)
                })?;
                drop(init_lock);
                // Reconcile the registry's advertised capabilities with the
                // loaded model's real ones (GGUF metadata) so badges/gating
                // reflect runtime truth, not the pre-download probe. The
                // load-completed event below triggers the frontend refresh.
                let caps = session.model().capabilities();
                self.model_manager.set_runtime_capabilities(
                    model_id,
                    caps.supports_streaming,
                    caps.supports_translate,
                    caps.supports_language_detect,
                    caps.languages.clone(),
                );
                info!(
                    "Loaded whisper model '{}' (requested {:?}, gpu_device {:?}, bound backend '{}', \
                     supports_streaming={}, supports_translate={}, supports_language_detect={})",
                    model_id,
                    backend,
                    gpu_device,
                    bound_backend,
                    caps.supports_streaming,
                    caps.supports_translate,
                    caps.supports_language_detect
                );
                LoadedEngine::TranscribeCpp(session)
            }
            EngineType::Parakeet => {
                let engine =
                    ParakeetModel::load(&model_path, &Quantization::Int8).map_err(|e| {
                        let error_msg =
                            format!("Failed to load parakeet model {}: {}", model_id, e);
                        emit_loading_failed(&error_msg);
                        anyhow::anyhow!(error_msg)
                    })?;
                LoadedEngine::Parakeet(engine)
            }
            EngineType::Moonshine => {
                let engine = MoonshineModel::load(
                    &model_path,
                    MoonshineVariant::Base,
                    &Quantization::default(),
                )
                .map_err(|e| {
                    let error_msg = format!("Failed to load moonshine model {}: {}", model_id, e);
                    emit_loading_failed(&error_msg);
                    anyhow::anyhow!(error_msg)
                })?;
                LoadedEngine::Moonshine(engine)
            }
            EngineType::MoonshineStreaming => {
                let engine = StreamingModel::load(&model_path, 0, &Quantization::default())
                    .map_err(|e| {
                        let error_msg = format!(
                            "Failed to load moonshine streaming model {}: {}",
                            model_id, e
                        );
                        emit_loading_failed(&error_msg);
                        anyhow::anyhow!(error_msg)
                    })?;
                LoadedEngine::MoonshineStreaming(engine)
            }
            EngineType::SenseVoice => {
                let engine =
                    SenseVoiceModel::load(&model_path, &Quantization::Int8).map_err(|e| {
                        let error_msg =
                            format!("Failed to load SenseVoice model {}: {}", model_id, e);
                        emit_loading_failed(&error_msg);
                        anyhow::anyhow!(error_msg)
                    })?;
                LoadedEngine::SenseVoice(engine)
            }
            EngineType::GigaAM => {
                let engine = GigaAMModel::load(&model_path, &Quantization::Int8).map_err(|e| {
                    let error_msg = format!("Failed to load gigaam model {}: {}", model_id, e);
                    emit_loading_failed(&error_msg);
                    anyhow::anyhow!(error_msg)
                })?;
                LoadedEngine::GigaAM(engine)
            }
            EngineType::Canary => {
                let engine = CanaryModel::load(&model_path, &Quantization::Int8).map_err(|e| {
                    let error_msg = format!("Failed to load canary model {}: {}", model_id, e);
                    emit_loading_failed(&error_msg);
                    anyhow::anyhow!(error_msg)
                })?;
                LoadedEngine::Canary(engine)
            }
            EngineType::Cohere => {
                let engine = CohereModel::load(&model_path, &Quantization::Int8).map_err(|e| {
                    let error_msg = format!("Failed to load cohere model {}: {}", model_id, e);
                    emit_loading_failed(&error_msg);
                    anyhow::anyhow!(error_msg)
                })?;
                LoadedEngine::Cohere(engine)
            }
        };
        Ok(loaded_engine)
    }

    /// U7: laedt eine EIGENE Engine fuer `model_id` (weiterer gleichzeitiger
    /// Import). Beruehrt weder die gemeinsame Engine noch die Modell-Ereignisse
    /// der Oberflaeche; `n_threads` begrenzt die CPU-Threads der Sitzung
    /// (transcribe-cpp). Blockiert bis zum Ende des Ladens, der Aufrufer prueft
    /// vorher das Speicher-Tor.
    pub fn load_extra_engine(&self, model_id: &str, n_threads: i32) -> Result<ExtraEngine> {
        // lva#579: der Ladevorgang steht im gemeinsamen Buch; solange ein genauer
        // Lauf seinen Platz haelt, laedt die Warteschlange nichts dazu (der Auftrag
        // wartet wieder an seiner Stelle).
        let (size_mb, gpu_model) = self.load_footprint(model_id);
        let _pending_load = crate::managers::engine_ledger::global()
            .announce_unless(size_mb, gpu_model, crate::managers::accurate_run::active)
            .ok_or_else(|| anyhow::Error::new(ExtraSlotHeld))?;
        self.load_extra_engine_unreserved(model_id, n_threads, false)
    }

    pub fn resume_bound_engine(&self, threads: i32) -> Result<()> {
        let model = BOUND_ENGINE.with(|bound| {
            bound
                .borrow()
                .as_ref()
                .filter(|e| e.engine.is_none())
                .map(|e| e.model_id.clone())
        });
        if let Some(model) = model {
            let settings = get_settings(&self.app_handle);
            let (size, gpu) = self.meeting_model_footprint(&settings);
            crate::managers::meetings::queue::plan_extra_slot(
                size,
                gpu,
                &crate::managers::meetings::final_pass::probe_hardware(&self.app_handle),
            )
            .map_err(|_| anyhow::anyhow!("audiobook_memory"))?;
            let mut loaded = self.load_extra_engine(&model, threads)?;
            BOUND_ENGINE.with(|bound| {
                if let Some(extra) = bound.borrow_mut().as_mut() {
                    extra.engine = loaded.engine.take();
                }
            });
        }
        Ok(())
    }

    /// Groesse (MB) und GPU-Faehigkeit eines Modells fuer Speicher-Tor und Buch.
    /// Eigene Dateien haben keine Kataloggroesse: dann die Datei selbst. 0 =
    /// unbekannt.
    fn load_footprint(&self, model_id: &str) -> (u64, bool) {
        let Some(info) = self.model_manager.get_model_info(model_id) else {
            return (0, false);
        };
        let size_mb = if info.size_mb > 0 {
            info.size_mb
        } else {
            self.model_manager
                .get_model_path(model_id)
                .ok()
                .and_then(|p| std::fs::metadata(p).ok())
                .filter(|m| m.is_file())
                .map_or(0, |m| m.len().div_ceil(1024 * 1024))
        };
        (
            size_mb,
            matches!(info.engine_type, EngineType::TranscribeCpp),
        )
    }

    /// Der Ladeschritt von [`Self::load_extra_engine`]; der Aufrufer hat den
    /// Ladevorgang schon im gemeinsamen Buch eingetragen.
    /// `force_cpu`: transcribe-cpp-Modelle ausdruecklich auf der CPU laden, gleich
    /// was die Einstellung sagt (genauer Lauf ohne gemessenen Grafikspeicher).
    fn load_extra_engine_unreserved(
        &self,
        model_id: &str,
        n_threads: i32,
        force_cpu: bool,
    ) -> Result<ExtraEngine> {
        let model_info = self
            .model_manager
            .get_model_info(model_id)
            .ok_or_else(|| anyhow::anyhow!("Model not found: {}", model_id))?;
        if !model_info.is_downloaded {
            return Err(anyhow::anyhow!("Model not downloaded"));
        }
        let model_path = self.model_manager.get_model_path(model_id)?;
        let started = std::time::Instant::now();
        let engine = self.build_engine(
            model_id,
            &model_info,
            &model_path,
            None,
            Some(n_threads.max(1)),
            force_cpu,
            &|_| {},
        )?;
        info!(
            "meetings: extra engine '{}' loaded in {} ms ({} CPU threads)",
            model_id,
            started.elapsed().as_millis(),
            n_threads
        );
        Ok(ExtraEngine {
            engine: Some(engine),
            model_id: model_id.to_string(),
        })
    }

    /// Genauer Lauf (lva#579, Regeln in [`crate::managers::accurate_run`]): rechnet
    /// `audio` einmal mit `model_id` auf einer EIGENEN Engine. Die gemeinsame Engine
    /// (Diktat) wird weder benutzt noch entladen, ihre Leerlauf-Frist nicht
    /// verlaengert; auch dann nicht, wenn sie dasselbe Modell haelt. `live` ist der
    /// Stand ausserhalb dieses Managers (Aufnahmen, Besprechungsarbeit) und wird
    /// zweimal gefragt: am Anfang und unmittelbar vor dem Laden; Laden und
    /// Live-Transkription ergaenzt die Funktion selbst. Beides sind Zustandspruefungen,
    /// keine Sperre: beginnt Live-Arbeit danach, laeuft der Lauf trotzdem. Fehler als Codes
    /// (`accurate_run::ERR_*`): `accurate_model_live`, `accurate_model_busy`,
    /// `accurate_model_missing`, `accurate_model_memory`, `accurate_model_load_failed`.
    /// Blockiert; der Aufrufer ruft es in einem eigenen Arbeitsthread. Laden, Binden,
    /// Rechnen und Freigeben liegen in diesem einen Aufruf.
    pub fn transcribe_accurate(
        &self,
        model_id: &str,
        audio: Vec<f32>,
        live: &dyn Fn() -> crate::managers::accurate_run::LiveState,
    ) -> Result<String> {
        use crate::managers::accurate_run as run;
        let code = |c: &'static str| anyhow::anyhow!(c);
        let admit = || {
            let outside = live();
            run::admit(&run::LiveState {
                streaming: outside.streaming || self.is_streaming(),
                model_loading: outside.model_loading
                    || *self.is_loading.lock().unwrap_or_else(|e| e.into_inner()),
                ..outside
            })
        };
        admit().map_err(code)?;
        let _slot = run::Slot::try_take().ok_or_else(|| code(run::ERR_BUSY))?;

        self.model_manager
            .get_model_info(model_id)
            .filter(|m| m.is_downloaded)
            .ok_or_else(|| code(run::ERR_MISSING))?;
        self.model_manager
            .get_model_path(model_id)
            .ok()
            .filter(|p| p.exists())
            .ok_or_else(|| code(run::ERR_MISSING))?;
        let (size_mb, gpu_model) = self.load_footprint(model_id);
        // Messen, laufende Ladevorgaenge abziehen, Tor fragen, eintragen: unter
        // einer Sperre des gemeinsamen Buchs.
        let force_cpu = std::cell::Cell::new(true);
        let pending_load = crate::managers::engine_ledger::global()
            .reserve(
                size_mb,
                gpu_model,
                || run::measure(&self.app_handle),
                |hw| {
                    // Ohne gemessenen Grafikspeicher: nur der CPU-Ladeweg.
                    force_cpu.set(run::must_load_on_cpu(hw));
                    run::memory_gate(size_mb, gpu_model, hw).inspect_err(|_| {
                        warn!(
                            "accurate run '{model_id}': memory gate shut (model {size_mb} MB, free RAM {:?} MB, free VRAM {:?} MB, other loads deducted)",
                            hw.free_ram_mb, hw.free_vram_mb
                        )
                    })
                },
            )
            .map_err(code)?;
        // Zweite Zustandspruefung unmittelbar vor dem Laden. Auch sie ist eine
        // Momentaufnahme, keine Sperre gegen den Start von Live-Arbeit.
        admit().map_err(code)?;
        let threads = (crate::process_guard::logical_cpus() / 2).max(1) as i32;
        let engine = self
            .load_extra_engine_unreserved(model_id, threads, force_cpu.get())
            .map_err(|e| {
                warn!("accurate run '{model_id}': load failed: {e}");
                code(run::ERR_LOAD)
            })?;
        // Geladen: das Modell steckt jetzt im gemessenen Verbrauch.
        drop(pending_load);
        // Dieser Thread darf noch keine eigene Engine halten (keine Verschachtelung).
        let _binding = bind_extra_engine(engine).map_err(|_| code(run::ERR_BUSY))?;
        self.transcribe(audio)
    }

    /// U7: Groesse (MB, Katalog) des Besprechungsmodells und ob es auf der GPU
    /// laufen kann (transcribe-cpp): Eingabe fuer das Speicher-Tor der Warteschlange.
    pub fn meeting_model_footprint(&self, settings: &AppSettings) -> (u64, bool) {
        let id = self.meeting_model_target(settings);
        let info = self.model_manager.get_model_info(&id);
        let gpu_model = info
            .as_ref()
            .is_some_and(|i| matches!(i.engine_type, EngineType::TranscribeCpp));
        (info.map(|i| i.size_mb).unwrap_or(0), gpu_model)
    }

    /// The model meetings should transcribe with, see [`choose_meeting_model`].
    /// Asks the registry whether the default GGUF is on disk; logs which model
    /// was picked and why (a fallback is only a hint, never an error).
    pub fn meeting_model_choice(&self, settings: &AppSettings) -> MeetingModelChoice {
        // G5: der laufende Import hat sein Modell nach der Sprache gewaehlt; jede erneute
        // Anforderung in diesem Thread (Fehlversuch, nach einer Pause) bleibt dabei.
        if let Some(id) = LanguageOverride::current_model() {
            return MeetingModelChoice::Explicit(id);
        }
        let default_installed = self
            .model_manager
            .get_model_info(MEETING_DEFAULT_MODEL_ID)
            .is_some_and(|m| m.is_downloaded);
        let choice = choose_meeting_model(settings, default_installed);
        match &choice {
            MeetingModelChoice::Explicit(id) => {
                debug!("meetings: Modell '{id}' (Nutzerwahl)");
            }
            MeetingModelChoice::Default(id) => {
                debug!("meetings: Standardmodell '{id}'");
            }
            MeetingModelChoice::Fallback(id) => {
                info!(
                    "meetings: Standardmodell '{MEETING_DEFAULT_MODEL_ID}' nicht installiert,                      Rueckfall auf '{id}' (Hinweis: unter Modelle herunterladen, dann rechnet                      die Mitschrift mit geringerer Fehlerrate)"
                );
            }
        }
        choice
    }

    /// Convenience over [`Self::meeting_model_choice`] for the callers that only
    /// need the id.
    pub fn meeting_model_target(&self, settings: &AppSettings) -> String {
        self.meeting_model_choice(settings).id().to_string()
    }

    /// Kicks off loading the meeting model. When the automatic default fails to
    /// load (broken file, no RAM), the dictation model is loaded instead so a
    /// meeting is never left without a transcriber.
    pub fn initiate_meeting_model_load(&self, settings: &AppSettings) {
        let choice = self.meeting_model_choice(settings);
        let fallback = choice.load_fallback(settings);
        // P1i: nur das Live-Modell der Besprechung geht durch das RAM-Tor; das
        // Wiederherstellen des Diktatmodells und die Neu-Transkription nicht.
        self.initiate_model_load_inner(choice.id(), fallback.as_deref(), true);
    }

    /// Groesse eines Modells in MB laut Katalog (0, wenn unbekannt).
    fn model_size_mb(&self, model_id: &str) -> u64 {
        self.model_manager
            .get_model_info(model_id)
            .map(|info| info.size_mb)
            .unwrap_or(0)
    }

    /// RAM-Tor fuers Live-Modell (`plan_live_load`) mit den Zahlen dieses Rechners.
    fn live_load_plan(&self, target: &str, fallback: Option<&str>) -> LiveLoadPlan {
        let reclaimable = self
            .get_current_model()
            .filter(|current| current != target)
            .map(|current| self.model_size_mb(&current))
            .unwrap_or(0);
        plan_live_load(
            self.model_size_mb(target),
            fallback
                .filter(|f| *f != target)
                .map(|f| (f, self.model_size_mb(f))),
            crate::process_guard::available_ram_mb(),
            reclaimable,
        )
    }

    /// Like `initiate_model_load`, but for an explicit target: swaps the
    /// loaded engine when a DIFFERENT model is active. Used by the meetings
    /// paths (load the meeting model before transcription, restore the
    /// dictation model afterwards). `transcribe`/`transcribe_segments` wait on
    /// the loading condvar, so callers just kick this and proceed.
    /// Known edge (documented, accepted): a dictation running WHILE an import
    /// starts would be transcribed by the meeting model — live meetings
    /// themselves block dictation via the recorder guard.
    pub fn initiate_model_load_target(&self, model_id: &str) {
        self.initiate_model_load_target_with_fallback(model_id, None);
    }

    /// G5: wartet, bis ein angestossenes Laden beendet ist (hoechstens `timeout`), und
    /// sagt, ob `model_id` danach das geladene Modell ist. `false` heisst: das Laden ist
    /// gescheitert oder dauert zu lang; der Aufrufer bleibt dann beim bisherigen Modell.
    pub fn wait_until_loaded(&self, model_id: &str, timeout: Duration) -> bool {
        let guard = self.is_loading.lock().unwrap_or_else(|e| e.into_inner());
        let (guard, _) = self
            .loading_condvar
            .wait_timeout_while(guard, timeout, |loading| *loading)
            .unwrap_or_else(|e| e.into_inner());
        drop(guard);
        self.get_current_model().as_deref() == Some(model_id)
    }

    /// [`Self::initiate_model_load_target`] plus an optional second model that
    /// is loaded when the first fails to load.
    pub fn initiate_model_load_target_with_fallback(&self, model_id: &str, fallback: Option<&str>) {
        self.initiate_model_load_inner(model_id, fallback, false);
    }

    /// Kern von `initiate_model_load_target_with_fallback`; `ram_gate` schaltet
    /// das RAM-Tor vor dem Laden ein (Live-Modell der Besprechung, P1i).
    fn initiate_model_load_inner(&self, model_id: &str, fallback: Option<&str>, ram_gate: bool) {
        // lva#544 (Sperrordnung): keine Sperre des Modell-Managers unter der Tor-Sperre.
        crate::managers::planning::ohne_tor_sperre("Modell laden");
        // U7: ein Import mit eigener Engine laedt, tauscht und stellt nichts an
        // der gemeinsamen Engine um (sie gehoert Diktat, Aufnahme und dem ersten
        // Import der Warteschlange).
        if extra_engine_bound() {
            return;
        }
        let mut is_loading = self.is_loading.lock().unwrap();
        if *is_loading {
            return;
        }
        let reload_pending =
            self.reload_model_on_next_use.load(Ordering::Acquire) || self.cpu_bound_but_gpu_free();
        if !reload_pending
            && self.is_model_loaded()
            && self.get_current_model().as_deref() == Some(model_id)
        {
            return;
        }
        if reload_pending && self.is_model_loaded() {
            info!("reloading transcription model (backend re-evaluation pending)");
        }

        *is_loading = true;
        let self_clone = self.clone();
        let target = model_id.to_string();
        let fallback = fallback.map(str::to_string);
        thread::spawn(move || {
            if reload_pending {
                self_clone
                    .reload_model_on_next_use
                    .store(false, Ordering::Release);
            }
            let (target, fallback, skip_if_loaded) = if ram_gate {
                match self_clone.live_load_plan(&target, fallback.as_deref()) {
                    LiveLoadPlan::Target => (Some(target), fallback, false),
                    LiveLoadPlan::Fallback(id) => {
                        warn!(
                            "meetings: Live-Modell '{target}' passt nicht in den freien Arbeitsspeicher, Rueckfall auf '{id}'"
                        );
                        (Some(id), None, true)
                    }
                    LiveLoadPlan::Refuse { need_mb, free_mb } => {
                        // Nichts laden: ein geladenes Modell bleibt, die Aufnahme
                        // laeuft damit weiter (oder meldet, dass keins geladen ist).
                        let message = format!(
                            "Zu wenig freier Arbeitsspeicher für die Live-Transkription: {:.1} GB frei, gebraucht {:.1} GB. Andere Programme schließen; nach der Aufnahme lässt sich mit „Neu transkribieren“ alles nachholen.",
                            free_mb as f64 / 1024.0,
                            need_mb as f64 / 1024.0
                        );
                        warn!("meetings: Live-Modell '{target}' nicht geladen, RAM-Tor: {message}");
                        let _ = self_clone.app_handle.emit(
                            "model-state-changed",
                            ModelStateEvent {
                                event_type: "loading_failed".to_string(),
                                model_id: Some(target),
                                model_name: None,
                                error: Some(message),
                            },
                        );
                        (None, None, false)
                    }
                }
            } else {
                (Some(target), fallback, false)
            };
            if let Some(target) = target {
                // Der Rueckfall des Tors kann das schon geladene Modell sein.
                let already = skip_if_loaded
                    && self_clone.is_model_loaded()
                    && self_clone.get_current_model().as_deref() == Some(target.as_str());
                if !already {
                    if let Err(e) = self_clone.load_model(&target) {
                        error!("Failed to load model: {}", e);
                        if let Some(fallback) = fallback.filter(|f| *f != target) {
                            warn!("meetings: Rueckfall auf Modell '{fallback}'");
                            if let Err(e) = self_clone.load_model(&fallback) {
                                error!("Failed to load fallback model: {}", e);
                            }
                        }
                    }
                }
            }
            let mut is_loading = self_clone.is_loading.lock().unwrap();
            *is_loading = false;
            self_clone.loading_condvar.notify_all();
        });
    }

    /// Kicks off the model loading in a background thread if it's not already loaded
    pub fn initiate_model_load(&self) {
        let mut is_loading = self.is_loading.lock().unwrap();
        if *is_loading {
            return;
        }

        let reload_pending =
            self.reload_model_on_next_use.load(Ordering::Acquire) || self.cpu_bound_but_gpu_free();
        if !reload_pending && self.is_model_loaded() {
            return;
        }

        *is_loading = true;
        let self_clone = self.clone();
        thread::spawn(move || {
            if reload_pending {
                self_clone
                    .reload_model_on_next_use
                    .store(false, Ordering::Release);
            }
            let settings = get_settings(&self_clone.app_handle);
            if let Err(e) = self_clone.load_model(&settings.selected_model) {
                error!("Failed to load model: {}", e);
            }
            let mut is_loading = self_clone.is_loading.lock().unwrap();
            *is_loading = false;
            self_clone.loading_condvar.notify_all();
        });
    }

    /// Ist das geladene Modell auf die CPU gebunden, obwohl die GPU
    /// inzwischen frei und laut Einstellung erwuenscht ist? Dann lohnt sich
    /// ein Neuladen vor dem naechsten Auftrag.
    ///
    /// Hintergrund (21.08.2026): waehrend der Fish-Speech-Server lief, hielt
    /// er fast den ganzen Grafikspeicher. Ein Transkriptionsmodell, das in
    /// dieser Zeit geladen wurde, fiel unter `Auto` auf die CPU zurueck — und
    /// blieb dort dauerhaft, weil "gleiches Modell schon geladen" jedes
    /// Neuladen uebersprang. Der gebundene Backend wurde nur geloggt, nie
    /// geprueft. Ein Besprechungs-Import nach Serverende lief so unnoetig
    /// auf der CPU, ein Vielfaches langsamer.
    ///
    /// Bewusst nur die eine Richtung: laeuft der Fish-Server (Phase nicht
    /// Stopped), bleibt ein CPU-gebundenes Modell CPU-gebunden — die GPU ist
    /// dann besetzt, und ein Ladeversuch dorthin scheiterte ohnehin wieder.
    fn cpu_bound_but_gpu_free(&self) -> bool {
        let cpu_bound = self
            .current_backend()
            .is_some_and(|b| b.eq_ignore_ascii_case("cpu"));
        if !cpu_bound {
            return false;
        }
        let settings = get_settings(&self.app_handle);
        if settings.transcribe_accelerator == TranscribeAcceleratorSetting::Cpu
            || transcribe_gpu_disabled_for_host()
        {
            // CPU ist hier gewollt, kein Fehlerzustand.
            return false;
        }
        if !transcribe_compute_devices()
            .iter()
            .any(is_transcribe_gpu_device)
        {
            return false;
        }
        // Frei ist die GPU erst, wenn kein TTS-Server sie haelt. Ist der
        // Manager (noch) nicht registriert, gilt der Zustand als unbekannt —
        // und bei Unbekanntem wird nicht neu geladen.
        use tauri::Manager;
        match self
            .app_handle
            .try_state::<Arc<crate::managers::tts::TtsManager>>()
        {
            Some(tts) => tts.status().phase == crate::managers::tts::state::TtsPhase::Stopped,
            None => false,
        }
    }

    pub fn get_current_model(&self) -> Option<String> {
        let current_model = self
            .current_model_id
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        current_model.clone()
    }

    /// The compute backend the currently-loaded engine is bound to, for
    /// diagnostics (e.g. confirming `--device-index` actually bound a GPU rather
    /// than falling back to CPU/auto). transcribe-cpp (whisper-family) reports
    /// its real backend string; ONNX engines report "onnx"; `None` when no
    /// model is loaded.
    pub fn current_backend(&self) -> Option<String> {
        match self.lock_engine().as_ref() {
            Some(LoadedEngine::TranscribeCpp(session)) => {
                Some(session.model().backend().to_string())
            }
            Some(_) => Some("onnx".to_string()),
            None => None,
        }
    }

    /// Whether a live streaming run is currently in flight.
    pub fn is_streaming(&self) -> bool {
        self.stream_active.load(Ordering::Acquire)
    }

    /// Shared handle to the stream router, used by the audio recorder to feed
    /// real-time frames without going through Tauri state on every frame.
    pub fn stream_router(&self) -> Arc<StreamRouter> {
        Arc::clone(&self.router)
    }

    /// Begin a live streaming transcription on the held engine's session.
    /// Audio frames pushed via [`StreamRouter::feed`] (captured directly by the
    /// audio recorder) are decoded incrementally and emitted to the overlay as
    /// [`StreamTextEvent`].
    ///
    /// Non-blocking: spawns a worker that waits for any in-progress model load,
    /// verifies the model supports streaming, then begins the stream. If the
    /// model can't stream, the worker idles until finalize/cancel and reports
    /// `None` so the caller falls back to batch transcription. Frames sent
    /// before the stream begins queue on the channel and are not lost.
    pub fn start_stream(&self) {
        // Check for a live worker BEFORE resetting the injection cursor. A
        // restart that lands while the previous run is still finalizing used
        // to reset `stream_injected_len` to 0 first; the old worker's final
        // emit then saw its whole committed text as "new" and typed the entire
        // previous dictation a second time into the target.
        if self.router.is_open() || self.active_stream_worker.load(Ordering::Acquire) != 0 {
            warn!("start_stream called while a stream worker is already active");
            return;
        }
        self.reset_stream_injection();
        let worker_id = self.next_stream_worker_id.fetch_add(1, Ordering::Relaxed);
        if self
            .active_stream_worker
            .compare_exchange(0, worker_id, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            warn!("start_stream lost a race with another stream worker");
            return;
        }
        let rx = self.router.open();
        self.stream_active.store(false, Ordering::Release);

        let manager = self.clone();
        thread::spawn(move || manager.run_stream_worker(rx, worker_id));
    }

    fn run_stream_worker(&self, rx: mpsc::Receiver<StreamCmd>, worker_id: u64) {
        let mut worker = StreamWorkerGuard {
            manager: self,
            leased_model_id: None,
            worker_id,
            active_stream_worker: Arc::clone(&self.active_stream_worker),
            active_engine_lease: Arc::clone(&self.active_engine_lease),
            stream_active: Arc::clone(&self.stream_active),
        };

        // Wait for any in-progress model load to finish (start_stream races the
        // background load kicked off when recording starts).
        {
            let mut is_loading = self.is_loading.lock().unwrap();
            while *is_loading {
                is_loading = self.loading_condvar.wait(is_loading).unwrap();
            }
        }

        let model_id = self.get_current_model().unwrap_or_default();

        // Take the engine out of the mutex so we own it during streaming,
        // structurally excluding any concurrent batch transcription (which
        // transcribe-cpp's compute_lock would refuse anyway). Returned when the
        // worker exits, or dropped if the model was switched/unloaded mid-stream.
        if self
            .active_engine_lease
            .compare_exchange(0, worker_id, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            warn!("Live preview: another worker already holds the transcription engine");
            self.router.clear();
            drain_until_finalize(rx);
            return;
        }
        let mut engine = match self.lock_engine().take() {
            Some(e) => e,
            None => {
                info!(
                    "Live preview: model '{}' was unloaded before streaming could begin; \
                     falling back to batch transcription",
                    model_id
                );
                let _ = self.active_engine_lease.compare_exchange(
                    worker_id,
                    0,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                );
                self.router.clear();
                drain_until_finalize(rx);
                return;
            }
        };
        worker.leased_model_id = Some(model_id.clone());

        // Only transcribe-cpp models expose streaming; ONNX engines fall back to
        // batch. The loaded session (not the ModelManager copy) is the source of
        // truth for run-path capabilities.
        let (supports_streaming, supports_translate, languages, stream_text_mode) = match &engine {
            LoadedEngine::TranscribeCpp(session) => {
                let model = session.model();
                let caps = model.capabilities();
                info!(
                    "Live preview: model '{}' arch='{}' variant='{}' supports_streaming={} \
                     supports_translate={} languages={:?}",
                    model_id,
                    model.arch(),
                    model.variant(),
                    caps.supports_streaming,
                    caps.supports_translate,
                    caps.languages,
                );
                (
                    caps.supports_streaming,
                    caps.supports_translate,
                    caps.languages,
                    if model.arch() == "parakeet" {
                        StreamTextMode::ParakeetAuthoritative
                    } else {
                        StreamTextMode::Native
                    },
                )
            }
            _ => {
                info!(
                    "Live preview: model '{}' is not a transcribe-cpp model; \
                     streaming is unavailable, using batch transcription",
                    model_id
                );
                (false, false, Vec::new(), StreamTextMode::Native)
            }
        };

        if !supports_streaming {
            self.return_engine(engine, &model_id);
            worker.leased_model_id = None;
            self.router.clear();
            drain_until_finalize(rx);
            return;
        }

        // Build run options mirroring the offline transcribe-cpp path: task +
        // language gated against what the model actually advertises.
        let settings = get_settings(&self.app_handle);
        let effective_language =
            effective_language_for_model(&settings, self.model_manager.as_ref(), &model_id);
        let run_plan = transcribe_cpp_run_plan(
            settings.translate_to_english,
            &effective_language,
            &languages,
            supports_translate,
        );
        let run_options = RunOptions {
            task: run_plan.task,
            language: run_plan.language,
            target_language: run_plan.target_language,
            ..Default::default()
        };
        let stream_commit_agreement = settings.stream_commit_agreement;
        let stream_lookahead_frames = settings.stream_lookahead_frames;

        // Run the stream on the held session. The Stream borrows the session
        // (and thus the engine) for its lifetime, so the feed/finalize loop
        // lives in a labeled block — when it exits, the borrow is released and
        // the engine can be moved into return_engine().
        let mut finalize_reply: Option<mpsc::Sender<Option<String>>> = None;
        let mut finalize_result: Option<Option<String>> = None;
        let stream_started = 'stream: {
            let session = match &mut engine {
                LoadedEngine::TranscribeCpp(s) => s,
                _ => break 'stream false,
            };

            // Read the backend string before beginning the stream — the
            // `Stream` borrows `session` mutably for its lifetime, so we can't
            // call `session.model()` once it exists.
            let backend = session.model().backend();

            // How quickly committed text appears is governed by how many
            // agreeing hypotheses a prefix needs before it is frozen. The
            // library default is 3, which is why text arrived roughly once per
            // second. Lowering it shortens that wait proportionally.
            //
            // It is a genuine trade-off, not a free win: committed text has
            // already been typed into the user's document and cannot be taken
            // back, so a prefix that commits too eagerly turns into a wrong
            // word nobody can retract. Hence a setting rather than a constant.
            // The bigger lever is the model's own look-ahead: with the default
            // right context, committed text arrived roughly once per second no
            // matter what the agreement count was. Only applied when the user
            // set it, and only for the Parakeet family (which is what the
            // Nemotron streaming models are).
            // Validated up front rather than sent blind. A value the model was
            // not trained for is rejected by the engine and the stream never
            // begins at all — measured: `att_context_right=2 not in model's
            // training menu; available: 13 6 3 0` cost the whole dictation.
            // A dial nobody can see is not worth a silent failure, so an
            // unknown value is dropped and the model's own default used.
            let family_ext =
                crate::settings::validated_lookahead(stream_lookahead_frames).map(|frames| {
                    StreamExtension::ParakeetStream(ParakeetStreamOptions {
                        att_context_right: Some(frames),
                    })
                });
            let stream_options = StreamOptions {
                stable_prefix_agreement_n: stream_commit_agreement,
                family: family_ext,
                ..StreamOptions::default()
            };
            let mut stream = match session.stream(&run_options, &stream_options) {
                Ok(s) => s,
                Err(e) => {
                    error!("Failed to begin stream: {}", e);
                    break 'stream false;
                }
            };

            self.stream_active.store(true, Ordering::Release);
            self.touch_activity();
            info!(
                "Live streaming transcription started (model '{}', backend '{}')",
                model_id, backend
            );

            let mut perf = StreamPerf::new();
            let mut text_projector = StreamTextProjector::new(stream_text_mode);
            while let Ok(cmd) = rx.recv() {
                match cmd {
                    StreamCmd::Feed(pcm) => {
                        self.touch_activity();
                        perf.record_feed(pcm.len());
                        let feed_start = Instant::now();
                        match stream.feed(&pcm) {
                            Ok(update) => {
                                perf.record_compute(feed_start.elapsed());
                                perf.record_update(
                                    update.revision,
                                    update.input_received_ms,
                                    update.audio_committed_ms,
                                    update.buffered_ms,
                                );
                                if update.committed_changed || update.tentative_changed {
                                    let text = stream.text();
                                    let projected = text_projector.project(&text);
                                    perf.record_emit();
                                    self.emit_stream_text(
                                        &projected.committed,
                                        &projected.tentative,
                                    );
                                }
                                perf.maybe_log();
                            }
                            Err(e) => {
                                perf.record_compute(feed_start.elapsed());
                                warn!("stream feed failed: {}", e);
                            }
                        }
                    }
                    StreamCmd::Finalize(reply) => {
                        let finalize_start = Instant::now();
                        let result = match stream.finalize() {
                            Ok(update) => {
                                perf.record_compute(finalize_start.elapsed());
                                perf.record_update(
                                    update.revision,
                                    update.input_received_ms,
                                    update.audio_committed_ms,
                                    update.buffered_ms,
                                );
                                // Finalize can commit buffered audio without another
                                // feed update. Emit that last growth before replying so
                                // continuous injection never loses the tail.
                                let text = stream.text();
                                let projected = text_projector.project(&text);
                                let final_text =
                                    format!("{}{}", projected.committed, projected.tentative);
                                perf.record_emit();
                                self.emit_stream_text(&projected.committed, &projected.tentative);
                                Some(final_text)
                            }
                            Err(e) => {
                                perf.record_compute(finalize_start.elapsed());
                                error!(
                                    "stream finalize failed: {}; falling back to batch transcription",
                                    e
                                );
                                None
                            }
                        };
                        let chars = match &result {
                            Some(text) => text.len(),
                            _ => 0,
                        };
                        perf.log_finalized(chars);
                        finalize_reply = Some(reply);
                        finalize_result = Some(result);
                        break;
                    }
                    StreamCmd::Cancel => {
                        stream.reset();
                        break;
                    }
                }
            }

            true
        };
        // `stream` + the `&mut engine` borrow are released here.

        if !stream_started {
            // Stream never began (model doesn't support streaming or begin
            // failed); drain so the finalize handshake still completes and the
            // caller falls back to batch transcription. Return the engine first
            // so the fallback can immediately use it.
            self.return_engine(engine, &model_id);
            worker.leased_model_id = None;
            drain_until_finalize(rx);
            return;
        }

        self.return_engine(engine, &model_id);
        worker.leased_model_id = None;
        if let (Some(reply), Some(result)) = (finalize_reply, finalize_result) {
            let _ = reply.send(result);
        }
        // `worker` drops here, clearing this worker's active/lease flags after
        // the engine has been returned to the pool.
    }

    /// Return the leased engine to the mutex, unless the model was switched or
    /// unloaded during transcription (in which case the stale engine is dropped).
    fn return_engine(&self, engine: LoadedEngine, expected_model_id: &str) {
        let still_current =
            self.current_model_id.lock().unwrap().as_deref() == Some(expected_model_id);
        if still_current {
            *self.lock_engine() = Some(engine);
        } else {
            info!(
                "Model changed/unloaded during transcription; dropping stale engine (was '{}')",
                expected_model_id
            );
            // `engine` drops here, freeing its resources.
        }
    }

    /// Flush the active stream and return its final, post-filtered text.
    ///
    /// `Ok(None)` means no usable stream was active and the caller may fall back
    /// to batch transcription. `Err` means finalize itself failed or timed out.
    /// A timeout may still leave the worker holding the engine, so callers
    /// should surface it instead of immediately starting a batch fallback.
    pub fn finalize_stream(&self) -> Result<Option<String>> {
        let Some(tx) = self.router.take() else {
            return Ok(None);
        };
        let (reply_tx, reply_rx) = mpsc::channel();
        if tx.send(StreamCmd::Finalize(reply_tx)).is_err() {
            return Ok(None);
        }
        let raw = match reply_rx.recv_timeout(STREAM_FINALIZE_REPLY_TIMEOUT) {
            Ok(Some(text)) => text,
            Ok(None) => return Ok(None),
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(None),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.stream_active.store(false, Ordering::Release);
                return Err(anyhow::anyhow!(
                    "Timed out waiting {:?} for live transcription to finalize",
                    STREAM_FINALIZE_REPLY_TIMEOUT
                ));
            }
        };

        let settings = get_settings(&self.app_handle);
        // Streaming models do not receive a decode prompt, so custom words
        // always go through the shared fuzzy post-correction path.
        let filtered = post_process_transcription_text(raw, &settings, false);

        self.maybe_unload_immediately("streaming transcription");
        Ok(Some(filtered))
    }

    /// Abandon any active stream without producing text (e.g. on cancel).
    pub fn cancel_stream(&self) {
        if let Some(tx) = self.router.take() {
            let _ = tx.send(StreamCmd::Cancel);
        }
        let run_id = self.active_injection_run_id.load(Ordering::Acquire);
        if run_id != 0 {
            self.injection.cancel(run_id);
        }
        *self
            .active_refinement
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        self.stream_active.store(false, Ordering::Release);
    }

    /// Emit a working-phase event to the streaming overlay (spinner + label).
    pub fn emit_stream_working(&self, kind: StreamWorkKind) {
        let _ = StreamPhaseEvent {
            phase: StreamPhase::Working,
            kind: Some(kind),
        }
        .emit(&self.app_handle);
    }

    fn emit_stream_text(&self, committed: &str, tentative: &str) {
        let _ = StreamTextEvent {
            committed: committed.to_string(),
            tentative: tentative.to_string(),
        }
        .emit(&self.app_handle);

        self.inject_committed_growth(committed);
    }

    /// Insert whatever is new in the committed prefix into the focused application,
    /// so text lands at the caret while the user is still speaking rather than
    /// arriving as one block at the end.
    ///
    /// Only *committed* text is used. The tentative tail still changes from chunk to
    /// chunk, and there is no way to un-type something already delivered to another
    /// process, so injecting it would corrupt the user's document.
    fn inject_committed_growth(&self, committed: &str) {
        // A headless measurement run must never reach into a window. It
        // inherits the user's real settings, which may well say "paste while
        // I speak" — for a test that would mean typing into whatever they
        // happen to have open.
        if crate::selftest::is_headless_run() {
            return;
        }
        let settings = get_settings(&self.app_handle);
        if !settings.stream_injection_active() {
            return;
        }
        let already = self.stream_injected_len.load(Ordering::Acquire);

        // Boundary evidence for diagnosing the injection path. Lengths and
        // offsets are always safe to record; the transcript itself is the
        // user's spoken content and must never reach a log file in a
        // production build — not even with debug_mode switched on. Content
        // logging therefore exists only in debug builds.
        #[cfg(debug_assertions)]
        if settings.debug_mode {
            log::info!(
                "STREAMDIAG committed(len={})={:?} | already={} | append_only={}",
                committed.len(),
                committed,
                already,
                already <= committed.len(),
            );
        }
        log::debug!(
            "STREAMDIAG committed_len={} already={} append_only={}",
            committed.len(),
            already,
            already <= committed.len(),
        );
        if committed.len() <= already {
            // Nothing new. A shrink would mean the worker restarted its commit
            // buffer; ignore it rather than re-inserting text.
            return;
        }
        // Guard the slice against a non-char boundary: committed text is UTF-8 and
        // German output is full of multi-byte characters.
        if !committed.is_char_boundary(already) {
            return;
        }
        let delta = committed[already..].to_string();
        #[cfg(debug_assertions)]
        if settings.debug_mode {
            log::info!("STREAMDIAG delta(len={})={:?}", delta.len(), delta);
        }
        log::debug!("STREAMDIAG delta_len={}", delta.len());
        if delta.trim().is_empty() {
            self.stream_injected_len
                .store(committed.len(), Ordering::Release);
            return;
        }
        self.stream_injected_len
            .store(committed.len(), Ordering::Release);

        // Append and replacement commands share one FIFO worker. This preserves
        // the existing fragment order and makes a Shift+Left replacement atomic
        // with respect to later Ctrl+V appends.
        let run_id = self.active_injection_run_id.load(Ordering::Acquire);
        self.injection.append(run_id, delta);
        self.schedule_sentence_refinements(run_id, committed);
    }

    /// Whether this run already inserted streamed text into the target app.
    pub fn stream_injected_any(&self) -> bool {
        self.stream_injected_len.load(Ordering::Acquire) > 0
    }

    /// Id of the live-injection run that is active now. The stop path reads
    /// it synchronously, because a new dictation may start (and replace the
    /// id) while the previous one is still being finalised.
    pub fn injection_run_id(&self) -> u64 {
        self.active_injection_run_id.load(Ordering::Acquire)
    }

    /// The text the live injection kept out of the target window because the
    /// focus moved, the target is elevated or a paste failed (issue #9).
    /// Waits for the injection worker to drain its queue first, so call it
    /// after the stream was finalised.
    pub(crate) async fn take_held_stream_text(&self, run_id: u64) -> HeldOutcome {
        if run_id == 0 {
            return HeldOutcome::Nothing;
        }
        let injection = self.injection.clone();
        tauri::async_runtime::spawn_blocking(move || injection.take_held(run_id))
            .await
            .unwrap_or(HeldOutcome::Lost)
    }

    /// Reset the injection cursor at the start of a run.
    pub fn reset_stream_injection(&self) {
        self.stream_injected_len.store(0, Ordering::Release);
        self.stream_refinement_scanned_len
            .store(0, Ordering::Release);

        let run_id = self.next_injection_run_id.fetch_add(1, Ordering::AcqRel);
        self.active_injection_run_id
            .store(run_id, Ordering::Release);
        let settings = get_settings(&self.app_handle);
        // Also fenced off for measurement runs: refinement would otherwise
        // start an Ollama client and a replacement worker from the user's
        // persisted settings, putting a network dependency inside a run whose
        // whole purpose is to be deterministic.
        let refinement_enabled = !crate::selftest::is_headless_run()
            && settings.stream_injection_active()
            && settings.refine_enabled;
        self.injection.begin(run_id, refinement_enabled);

        let active = if refinement_enabled {
            let refiner = OllamaRefiner::new(&settings);
            refiner.start_model_resolution();
            Some(ActiveRefinementRun {
                id: run_id,
                refiner,
                debug_mode: settings.debug_mode,
            })
        } else {
            None
        };
        *self
            .active_refinement
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = active;
    }

    fn schedule_sentence_refinements(&self, run_id: u64, committed: &str) {
        let scanned = self.stream_refinement_scanned_len.load(Ordering::Acquire);
        let ranges = complete_sentence_ranges(committed, scanned);
        let Some(last_end) = ranges.last().map(|range| range.end) else {
            return;
        };
        self.stream_refinement_scanned_len
            .store(last_end, Ordering::Release);

        let active = self
            .active_refinement
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        let Some(active) = active.filter(|active| active.id == run_id) else {
            return;
        };

        for range in ranges {
            let sentence_id = range.end as u64;
            let original = committed[range].to_string();
            self.injection
                .register_sentence(run_id, sentence_id, original.clone());
            let active = active.clone();
            let injection = self.injection.clone();
            tauri::async_runtime::spawn(async move {
                let Some(candidate) = active
                    .refiner
                    .refine(&original, RefinementStage::Sentence)
                    .await
                else {
                    return;
                };
                match validate_refinement(&original, &candidate) {
                    Ok(()) => {
                        injection.replace_sentence(active.id, sentence_id, original, candidate)
                    }
                    Err(failure) => log_refinement_rejection(
                        "sentence",
                        failure,
                        active.debug_mode,
                        &original,
                        &candidate,
                    ),
                }
            });
        }
    }

    pub async fn refine_final_injected_text(&self) {
        let active = self
            .active_refinement
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        let Some(active) = active else {
            return;
        };

        let injection = self.injection.clone();
        let run_id = active.id;
        let _ = async {
            let snapshot = tauri::async_runtime::spawn_blocking({
                let injection = injection.clone();
                move || injection.prepare_final(run_id)
            })
            .await
            .ok()
            .flatten()?;
            let original = snapshot.text.clone();
            let candidate = active
                .refiner
                .refine(&original, RefinementStage::Final)
                .await?;
            if let Err(failure) = validate_refinement(&original, &candidate) {
                log_refinement_rejection(
                    "final",
                    failure,
                    active.debug_mode,
                    &original,
                    &candidate,
                );
                return None;
            }
            let _ = tauri::async_runtime::spawn_blocking(move || {
                injection.replace_final(run_id, snapshot, candidate)
            })
            .await;
            Some(())
        }
        .await;

        let mut current = self
            .active_refinement
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if current.as_ref().is_some_and(|run| run.id == run_id) {
            *current = None;
        }
    }

    pub fn transcribe(&self, audio: Vec<f32>) -> Result<String> {
        #[cfg(debug_assertions)]
        if std::env::var("HANDY_FORCE_TRANSCRIPTION_FAILURE").is_ok() {
            return Err(anyhow::anyhow!(
                "Simulated transcription failure (HANDY_FORCE_TRANSCRIPTION_FAILURE)"
            ));
        }

        // Ein Lauf mit eigener Engine (genaues Modell fuer eine einzelne Aufnahme,
        // lva#579) rechnet mit ihr. Die gemeinsame Engine bleibt geladen und frei, und
        // nichts an ihr aendert sich: keine verlaengerte Leerlauf-Frist, kein
        // Entladen, keine Modell-Ereignisse.
        let bound = extra_engine_bound();

        // Update last activity timestamp
        if !bound {
            self.touch_activity();
        }

        let st = std::time::Instant::now();
        let audio_len = audio.len();

        debug!("Audio vector length: {}", audio_len);

        if audio.is_empty() {
            debug!("Empty audio vector");
            if !bound {
                self.maybe_unload_immediately("empty audio");
            }
            return Ok(String::new());
        }

        // Check if model is loaded, if not try to load it
        if !bound {
            // If the model is loading, wait for it to complete.
            let mut is_loading = self.is_loading.lock().unwrap();
            while *is_loading {
                is_loading = self.loading_condvar.wait(is_loading).unwrap();
            }

            let engine_guard = self.lock_engine();
            if engine_guard.is_none() {
                return Err(anyhow::anyhow!("Model is not loaded for transcription."));
            }
        }

        // Get current settings for configuration
        let settings = get_settings(&self.app_handle);

        // Validate selected language against the model's supported languages.
        // If the language isn't supported, fall back to "auto" to prevent errors.
        // Validate against the model that's actually loaded (which can differ
        // from settings.selected_model when a caller loaded a specific model —
        // e.g. the --transcribe-file path's --model), not the persisted
        // selection.
        let active_model = if bound {
            bound_model_id().unwrap_or_else(|| settings.selected_model.clone())
        } else {
            self.get_current_model()
                .unwrap_or_else(|| settings.selected_model.clone())
        };
        // Resolve the persisted language *intent* into the language this model
        // will actually use. The coercion is capability-aware (a must-pick model
        // never receives "auto") and computed fresh here — it is never written
        // back to settings, so the intent survives switching models and back.
        let validated_language =
            effective_language_for_model(&settings, self.model_manager.as_ref(), &active_model);
        if validated_language != settings.selected_language {
            debug!(
                "Language intent '{}' resolved to '{}' for model '{}'",
                settings.selected_language, validated_language, active_model
            );
        }

        // Whether the loaded transcribe-cpp model advertises
        // Feature::InitialPrompt. Informational (logged below); the whisper
        // run extension and the fuzzy-correction skip are gated on
        // `model_is_whisper` instead, since non-whisper archs can advertise
        // the feature while rejecting the whisper-kind extension.
        let mut model_takes_initial_prompt = false;
        // Whether the loaded model is actually whisper-family (arch string).
        // Non-whisper archs (e.g. Voxtral Small) can advertise
        // Feature::InitialPrompt yet reject the whisper-kind run extension
        // with INVALID_ARG, so the whisper extension must be gated on the
        // arch, not on the feature (see #1601).
        let mut model_is_whisper = false;

        // Perform transcription with the appropriate engine.
        // We use catch_unwind to prevent engine panics from poisoning the mutex,
        // which would make the app hang indefinitely on subsequent operations.
        let result = {
            // Take the engine out so we own it during transcription.
            // If the engine panics, we simply don't put it back (effectively unloading it)
            // instead of poisoning the mutex.
            let mut engine = if bound {
                // Die eigene Engine dieses Threads (kein Mutex, nur ein Nutzer).
                match take_bound_engine() {
                    Some(e) => e,
                    None => {
                        return Err(anyhow::anyhow!(
                            "The extra transcription engine is gone (an earlier run crashed it)."
                        ));
                    }
                }
            } else {
                let mut engine_guard = self.lock_engine();
                let engine = match engine_guard.take() {
                    Some(e) => e,
                    None => {
                        return Err(anyhow::anyhow!(
                            "Model failed to load after auto-load attempt. Please check your model settings."
                        ));
                    }
                };
                // Release the lock before transcribing — no mutex held during the engine call
                drop(engine_guard);
                engine
            };

            // Probe live transcribe-cpp capabilities once (cheap GGUF-metadata
            // reads); the loaded session is the source of truth, not the
            // ModelManager copy. The whisper run extension is kind-tagged, so
            // non-whisper archs (parakeet, voxtral, …) reject it with
            // INVALID_ARG; attach it — and translate — only where supported.
            let mut model_supports_translate = false;
            let mut model_languages: Vec<String> = Vec::new();
            if let LoadedEngine::TranscribeCpp(session) = &engine {
                let model = session.model();
                let caps = model.capabilities();
                model_takes_initial_prompt = model.supports(Feature::InitialPrompt);
                model_is_whisper = model.arch() == "whisper";
                model_supports_translate = caps.supports_translate;
                model_languages = caps.languages;
                debug!(
                    "transcribe-cpp model '{}' on '{}': initial_prompt={}, translate={}, languages={:?}",
                    active_model,
                    model.backend(),
                    model_takes_initial_prompt,
                    model_supports_translate,
                    model_languages
                );
            }

            let transcribe_result = catch_unwind(AssertUnwindSafe(|| -> Result<String> {
                match &mut engine {
                    LoadedEngine::TranscribeCpp(session) => {
                        // Custom words become the initial prompt ONLY for models
                        // that accept one (whisper family). Attaching the
                        // whisper run extension to a non-whisper arch is rejected
                        // with INVALID_ARG, so skip it there and let the fuzzy
                        // post-correction handle custom words instead.
                        let family = if settings.custom_words.is_empty() || !model_is_whisper {
                            None
                        } else {
                            Some(RunExtension::Whisper(WhisperRunOptions {
                                initial_prompt: Some(settings.custom_words.join(", ")),
                                ..Default::default()
                            }))
                        };

                        let run_plan = transcribe_cpp_run_plan(
                            settings.translate_to_english,
                            &validated_language,
                            &model_languages,
                            model_supports_translate,
                        );

                        let run_options = RunOptions {
                            task: run_plan.task,
                            language: run_plan.language,
                            target_language: run_plan.target_language,
                            family,
                            ..Default::default()
                        };

                        debug!(
                            "transcribe-cpp run: task={:?}, language={:?}, initial_prompt={}",
                            run_options.task,
                            run_options.language,
                            run_options.family.is_some()
                        );

                        session
                            .run(&audio, &run_options)
                            .map(|t| t.text)
                            .map_err(|e| {
                                anyhow::anyhow!("transcribe-cpp transcription failed: {}", e)
                            })
                    }
                    LoadedEngine::Parakeet(parakeet_engine) => {
                        let params = ParakeetParams {
                            timestamp_granularity: Some(TimestampGranularity::Segment),
                            ..Default::default()
                        };
                        parakeet_engine
                            .transcribe_with(&audio, &params)
                            .map(|r| r.text)
                            .map_err(|e| anyhow::anyhow!("Parakeet transcription failed: {}", e))
                    }
                    LoadedEngine::Moonshine(moonshine_engine) => moonshine_engine
                        .transcribe(&audio, &TranscribeOptions::default())
                        .map(|r| r.text)
                        .map_err(|e| anyhow::anyhow!("Moonshine transcription failed: {}", e)),
                    LoadedEngine::MoonshineStreaming(streaming_engine) => streaming_engine
                        .transcribe(&audio, &TranscribeOptions::default())
                        .map(|r| r.text)
                        .map_err(|e| {
                            anyhow::anyhow!("Moonshine streaming transcription failed: {}", e)
                        }),
                    LoadedEngine::SenseVoice(sense_voice_engine) => {
                        let language = match normalize_cjk_language(&validated_language) {
                            "zh" => Some("zh".to_string()),
                            "en" => Some("en".to_string()),
                            "ja" => Some("ja".to_string()),
                            "ko" => Some("ko".to_string()),
                            "yue" => Some("yue".to_string()),
                            _ => None,
                        };
                        let params = SenseVoiceParams {
                            language,
                            use_itn: Some(true),
                        };
                        sense_voice_engine
                            .transcribe_with(&audio, &params)
                            .map(|r| r.text)
                            .map_err(|e| anyhow::anyhow!("SenseVoice transcription failed: {}", e))
                    }
                    LoadedEngine::GigaAM(gigaam_engine) => gigaam_engine
                        .transcribe(&audio, &TranscribeOptions::default())
                        .map(|r| r.text)
                        .map_err(|e| anyhow::anyhow!("GigaAM transcription failed: {}", e)),
                    LoadedEngine::Canary(canary_engine) => {
                        let lang = if validated_language == "auto" {
                            None
                        } else {
                            Some(validated_language.clone())
                        };
                        let options = TranscribeOptions {
                            language: lang,
                            translate: settings.translate_to_english,
                            ..Default::default()
                        };
                        canary_engine
                            .transcribe(&audio, &options)
                            .map(|r| r.text)
                            .map_err(|e| anyhow::anyhow!("Canary transcription failed: {}", e))
                    }
                    LoadedEngine::Cohere(cohere_engine) => {
                        let lang = if validated_language == "auto" {
                            None
                        } else {
                            Some(normalize_cjk_language(&validated_language).to_string())
                        };
                        let options = TranscribeOptions {
                            language: lang,
                            ..Default::default()
                        };
                        cohere_engine
                            .transcribe(&audio, &options)
                            .map(|r| r.text)
                            .map_err(|e| anyhow::anyhow!("Cohere transcription failed: {}", e))
                    }
                }
            }));

            match transcribe_result {
                Ok(inner_result) => {
                    // Success or normal error: return the engine unless a model
                    // switch/unload invalidated it while it was in use.
                    if bound {
                        put_back_bound_engine(engine);
                    } else {
                        self.return_engine(engine, &active_model);
                    }
                    inner_result?
                }
                Err(panic_payload) => {
                    // Engine panicked — do NOT put it back (it's in an unknown state).
                    // The engine is dropped here, effectively unloading it.
                    let panic_msg = panic_payload_message(panic_payload.as_ref());
                    if bound {
                        // Die eigene Engine ist verworfen; die gemeinsame Engine und
                        // ihre Anzeige sind nicht betroffen.
                        error!("Extra transcription engine panicked: {}", panic_msg);
                        return Err(anyhow::anyhow!(
                            "Transcription engine panicked: {}.",
                            panic_msg
                        ));
                    }
                    error!(
                        "Transcription engine panicked: {}. Model has been unloaded.",
                        panic_msg
                    );

                    // Clear the model ID so it will be reloaded on next attempt
                    {
                        let mut current_model = self
                            .current_model_id
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        *current_model = None;
                    }

                    let _ = self.app_handle.emit(
                        "model-state-changed",
                        ModelStateEvent {
                            event_type: "unloaded".to_string(),
                            model_id: None,
                            model_name: None,
                            error: Some(format!("Engine panicked: {}", panic_msg)),
                        },
                    );

                    return Err(anyhow::anyhow!(
                        "Transcription engine panicked: {}. The model has been unloaded and will reload on next attempt.",
                        panic_msg
                    ));
                }
            }
        };

        // Apply fuzzy word correction if custom words are configured — UNLESS the
        // words were already handed to the model as an initial prompt (whisper
        // family). We don't pass a prompt to non-whisper models (it requires the
        // whisper-kind run extension), so they still get fuzzy correction here,
        // same as the ONNX engines.
        let filtered_result = post_process_transcription_text(result, &settings, model_is_whisper);

        let et = std::time::Instant::now();
        let translation_note = if settings.translate_to_english {
            " (translated)"
        } else {
            ""
        };
        // Real-time factor. Input PCM is 16 kHz mono, so audio length in seconds
        // is samples / 16000. `speedup` is audio_secs / elapsed_secs — e.g. 4.00x
        // means transcribed 4x faster than real time
        let elapsed_secs = (et - st).as_secs_f64();
        let audio_secs = audio_len as f64 / 16_000.0;
        let speedup = real_time_factor(audio_secs, elapsed_secs);
        info!(
            "Transcription completed in {:.2}s for {:.2}s of audio ({:.2}x real-time){}",
            elapsed_secs, audio_secs, speedup, translation_note
        );

        let final_result = filtered_result;

        if final_result.is_empty() {
            info!("Transcription result is empty");
        } else {
            // The result IS the user's spoken content. Release builds record
            // its size only; the text itself appears in debug builds alone.
            #[cfg(debug_assertions)]
            info!("Transcription result: {}", final_result);
            #[cfg(not(debug_assertions))]
            info!(
                "Transcription result: {} chars",
                final_result.chars().count()
            );
        }

        if !bound {
            self.maybe_unload_immediately("transcription");
        }

        Ok(final_result)
    }

    // M8 meetings fundament (docs/superpowers/plans/2026-08-19-m8-meetings-fundament.md):
    // deliberately NOT a refactor of transcribe() above. This mirrors its
    // structure (activity touch, load-wait, catch_unwind engine-take, engine
    // match) so the dictation path stays byte-identical and M3-stable; the
    // duplication is the price of that stability.
    ///
    /// lva#544: `frei` ist die Erlaubnis fuer genau DIESE Inferenz. Ton einer Besprechung bekommt
    /// sie nur aus `planning::modell_lauf` (Einwilligungs-Tor davor und danach); ohne sie ist die
    /// Funktion nicht aufrufbar.
    pub fn transcribe_segments(
        &self,
        frei: &crate::managers::planning::Freigabe,
        audio: Vec<f32>,
    ) -> Result<Vec<TimedSegment>> {
        self.transcribe_segments_detecting(frei, audio)
            .map(|(segments, _)| segments)
    }

    /// G5: wie [`Self::transcribe_segments`], dazu die Sprache, die das Modell selbst
    /// erkannt hat (nur transcribe-cpp-Modelle mit `lang_detect`, sonst `None`).
    /// Die Sprachabsicht ist `meeting_language`, ersetzt durch eine Vorgabe dieses
    /// Threads ([`LanguageOverride`]); die Einstellung wird nie geschrieben.
    pub fn transcribe_segments_detecting(
        &self,
        frei: &crate::managers::planning::Freigabe,
        audio: Vec<f32>,
    ) -> Result<(Vec<TimedSegment>, Option<String>)> {
        // lva#544: eine Freigabe gilt fuer genau eine Inferenz (Wiederholung und weiteres Fenster
        // brauchen eine neue, also ein neues Tor). Nie unter der Tor-Sperre: hier wird auf das
        // Laden gewartet und gerechnet.
        crate::managers::planning::ohne_tor_sperre("Spracherkennung");
        frei.einloesen().map_err(|code| anyhow::anyhow!(code))?;
        // Update last activity timestamp
        self.touch_activity();

        let audio_len = audio.len();
        debug!("Audio vector length: {}", audio_len);

        if audio.is_empty() {
            debug!("Empty audio vector");
            self.maybe_unload_immediately("empty audio");
            return Ok((Vec::new(), None));
        }

        let audio_ms = (audio_len as u64 * 1000) / 16_000;

        // U7: ein Import mit eigener Engine (Warteschlange) rechnet mit ihr.
        let bound = extra_engine_bound();

        // Check if model is loaded, if not try to load it
        if !bound {
            // If the model is loading, wait for it to complete.
            let mut is_loading = self.is_loading.lock().unwrap();
            while *is_loading {
                is_loading = self.loading_condvar.wait(is_loading).unwrap();
            }

            let engine_guard = self.lock_engine();
            if engine_guard.is_none() {
                return Err(anyhow::anyhow!("Model is not loaded for transcription."));
            }
        }

        let settings = get_settings(&self.app_handle);
        let active_model = if bound {
            bound_model_id().unwrap_or_else(|| settings.selected_model.clone())
        } else {
            self.get_current_model()
                .unwrap_or_else(|| settings.selected_model.clone())
        };
        if LanguageOverride::current_model().is_some_and(|id| id != active_model) {
            return Err(anyhow::anyhow!(
                "Transcription model differs from the run context."
            ));
        }
        // Meetings use their own language intent and never translate — see
        // meeting_transcription_prefs() for the ruling behind this.
        let (meeting_language, meeting_translate) = meeting_transcription_prefs(&settings);
        let meeting_language = LanguageOverride::current().unwrap_or(meeting_language);
        let validated_language = effective_language_for_intent(
            &meeting_language,
            self.model_manager.as_ref(),
            &active_model,
        );
        // Mirrors transcribe()'s identically-named locals below (see the
        // capability probe further down): the initial `false` is only ever
        // read as a debug!-log input immediately after being overwritten in
        // the TranscribeCpp probe, same pre-existing pattern as transcribe();
        // suppressed here so the fix doesn't add a second copy of that
        // warning.
        #[allow(unused_assignments)]
        let mut model_takes_initial_prompt = false;
        let mut model_is_whisper = false;

        // Perform transcription with the appropriate engine.
        // We use catch_unwind to prevent engine panics from poisoning the mutex,
        // which would make the app hang indefinitely on subsequent operations.
        let result = {
            // Take the engine out so we own it during transcription.
            // If the engine panics, we simply don't put it back (effectively unloading it)
            // instead of poisoning the mutex.
            let mut engine = if bound {
                // U7: die eigene Engine dieses Threads (kein Mutex, nur ein Nutzer).
                match take_bound_engine() {
                    Some(e) => e,
                    None => {
                        return Err(anyhow::anyhow!(
                            "The extra transcription engine is gone (an earlier run crashed it)."
                        ));
                    }
                }
            } else {
                let mut engine_guard = self.lock_engine();
                let engine = match engine_guard.take() {
                    Some(e) => e,
                    None => {
                        return Err(anyhow::anyhow!(
                            "Model failed to load after auto-load attempt. Please check your model settings."
                        ));
                    }
                };
                // Release the lock before transcribing — no mutex held during the engine call
                drop(engine_guard);
                engine
            };

            // Probe live transcribe-cpp capabilities once, same as transcribe() above —
            // language/translate/custom-word wiring below depends on them.
            let mut model_supports_translate = false;
            let mut model_languages: Vec<String> = Vec::new();
            if let LoadedEngine::TranscribeCpp(session) = &engine {
                let model = session.model();
                let caps = model.capabilities();
                model_takes_initial_prompt = model.supports(Feature::InitialPrompt);
                model_is_whisper = model.arch() == "whisper";
                model_supports_translate = caps.supports_translate;
                model_languages = caps.languages;
                debug!(
                    "transcribe-cpp model '{}' on '{}': initial_prompt={}, translate={}, languages={:?}",
                    settings.selected_model,
                    model.backend(),
                    model_takes_initial_prompt,
                    model_supports_translate,
                    model_languages
                );
            }

            let transcribe_result = catch_unwind(AssertUnwindSafe(
                || -> Result<(Vec<TimedSegment>, Option<String>)> {
                    match &mut engine {
                        LoadedEngine::TranscribeCpp(session) => {
                            // Custom words become the initial prompt ONLY for models
                            // that accept one (whisper family), exactly like transcribe().
                            let family = if settings.custom_words.is_empty() || !model_is_whisper {
                                None
                            } else {
                                Some(RunExtension::Whisper(WhisperRunOptions {
                                    initial_prompt: Some(settings.custom_words.join(", ")),
                                    ..Default::default()
                                }))
                            };

                            let run_plan = transcribe_cpp_run_plan(
                                meeting_translate,
                                &validated_language,
                                &model_languages,
                                model_supports_translate,
                            );

                            let run_options = RunOptions {
                                task: run_plan.task,
                                language: run_plan.language,
                                target_language: run_plan.target_language,
                                family,
                                ..Default::default()
                            };

                            // P1a: eigene Sitzung desselben Modells nur fuer diesen
                            // Hoerbuchblock; die Diktatsitzung behaelt ihre Optionen.
                            let mut budget_session =
                                crate::managers::meetings::audiobook::thread_budget()
                                    .map(|n_threads| {
                                        session.model().session_with(&SessionOptions {
                                            n_threads,
                                            ..Default::default()
                                        })
                                    })
                                    .transpose()?;
                            let session = budget_session.as_mut().unwrap_or(session);
                            session
                                .run(&audio, &run_options)
                                .map(|t| {
                                    let detected = t.language.clone();
                                    (segments_from_transcript(&t, audio_ms), detected)
                                })
                                .map_err(|e| {
                                    anyhow::anyhow!("transcribe-cpp transcription failed: {}", e)
                                })
                        }
                        LoadedEngine::Parakeet(parakeet_engine) => {
                            let params = ParakeetParams {
                                timestamp_granularity: Some(TimestampGranularity::Segment),
                                ..Default::default()
                            };
                            parakeet_engine
                                .transcribe_with(&audio, &params)
                                .map(|r| {
                                    (segments_from_result(&r.text, r.segments, audio_ms), None)
                                })
                                .map_err(|e| {
                                    anyhow::anyhow!("Parakeet transcription failed: {}", e)
                                })
                        }
                        LoadedEngine::Moonshine(moonshine_engine) => moonshine_engine
                            .transcribe(&audio, &TranscribeOptions::default())
                            .map(|r| (segments_from_result(&r.text, r.segments, audio_ms), None))
                            .map_err(|e| anyhow::anyhow!("Moonshine transcription failed: {}", e)),
                        LoadedEngine::MoonshineStreaming(streaming_engine) => streaming_engine
                            .transcribe(&audio, &TranscribeOptions::default())
                            .map(|r| (segments_from_result(&r.text, r.segments, audio_ms), None))
                            .map_err(|e| {
                                anyhow::anyhow!("Moonshine streaming transcription failed: {}", e)
                            }),
                        LoadedEngine::SenseVoice(sense_voice_engine) => {
                            let language = match normalize_cjk_language(&validated_language) {
                                "zh" => Some("zh".to_string()),
                                "en" => Some("en".to_string()),
                                "ja" => Some("ja".to_string()),
                                "ko" => Some("ko".to_string()),
                                "yue" => Some("yue".to_string()),
                                _ => None,
                            };
                            let params = SenseVoiceParams {
                                language,
                                use_itn: Some(true),
                            };
                            sense_voice_engine
                                .transcribe_with(&audio, &params)
                                .map(|r| {
                                    (segments_from_result(&r.text, r.segments, audio_ms), None)
                                })
                                .map_err(|e| {
                                    anyhow::anyhow!("SenseVoice transcription failed: {}", e)
                                })
                        }
                        LoadedEngine::GigaAM(gigaam_engine) => gigaam_engine
                            .transcribe(&audio, &TranscribeOptions::default())
                            .map(|r| (segments_from_result(&r.text, r.segments, audio_ms), None))
                            .map_err(|e| anyhow::anyhow!("GigaAM transcription failed: {}", e)),
                        LoadedEngine::Canary(canary_engine) => {
                            let lang = if validated_language == "auto" {
                                None
                            } else {
                                Some(validated_language.clone())
                            };
                            let options = TranscribeOptions {
                                language: lang,
                                translate: meeting_translate,
                                ..Default::default()
                            };
                            canary_engine
                                .transcribe(&audio, &options)
                                .map(|r| {
                                    (segments_from_result(&r.text, r.segments, audio_ms), None)
                                })
                                .map_err(|e| anyhow::anyhow!("Canary transcription failed: {}", e))
                        }
                        LoadedEngine::Cohere(cohere_engine) => {
                            let lang = if validated_language == "auto" {
                                None
                            } else {
                                Some(normalize_cjk_language(&validated_language).to_string())
                            };
                            let options = TranscribeOptions {
                                language: lang,
                                ..Default::default()
                            };
                            cohere_engine
                                .transcribe(&audio, &options)
                                .map(|r| {
                                    (segments_from_result(&r.text, r.segments, audio_ms), None)
                                })
                                .map_err(|e| anyhow::anyhow!("Cohere transcription failed: {}", e))
                        }
                    }
                },
            ));

            match transcribe_result {
                Ok(inner_result) => {
                    // Success or normal error: return the engine unless a model
                    // switch/unload invalidated it while it was in use.
                    if bound {
                        put_back_bound_engine(engine);
                    } else {
                        self.return_engine(engine, &active_model);
                    }
                    inner_result?
                }
                Err(panic_payload) => {
                    // Engine panicked — do NOT put it back (it's in an unknown state).
                    // The engine is dropped here, effectively unloading it.
                    let panic_msg = panic_payload_message(panic_payload.as_ref());
                    if bound {
                        // U7: nur die eigene Engine ist weg; die gemeinsame (und die
                        // Anzeige "Modell entladen") bleibt unberuehrt.
                        error!(
                            "Extra transcription engine panicked: {}. It has been dropped.",
                            panic_msg
                        );
                        return Err(anyhow::anyhow!(
                            "Extra transcription engine panicked: {}.",
                            panic_msg
                        ));
                    }
                    error!(
                        "Transcription engine panicked: {}. Model has been unloaded.",
                        panic_msg
                    );

                    // Clear the model ID so it will be reloaded on next attempt
                    {
                        let mut current_model = self
                            .current_model_id
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        *current_model = None;
                    }

                    let _ = self.app_handle.emit(
                        "model-state-changed",
                        ModelStateEvent {
                            event_type: "unloaded".to_string(),
                            model_id: None,
                            model_name: None,
                            error: Some(format!("Engine panicked: {}", panic_msg)),
                        },
                    );

                    return Err(anyhow::anyhow!(
                        "Transcription engine panicked: {}. The model has been unloaded and will reload on next attempt.",
                        panic_msg
                    ));
                }
            }
        };

        // U7: die eigene Engine bleibt bis zum Ende des Imports; "sofort
        // entladen" gilt der gemeinsamen Engine.
        if !bound {
            self.maybe_unload_immediately("transcription");
        }

        // G7 (Issue #70): Der Greedy-RNN-T-Decoder (Nemotron, Parakeet) bleibt an
        // unsicheren Stellen auf einem Frame haengen und gibt dasselbe Wort bis
        // zur festen Obergrenze von 10 Symbolen wiederholt aus. Hier, an der
        // einen Stelle, ueber die jede Besprechungs-Transkription laeuft (neue
        // Aufnahme, Neu-Transkription, Import, YouTube), werden solche Laeufe
        // zusammengefasst. Nur Zahlen ins Log, nie Text.
        // G5: `result` traegt auch die vom Modell erkannte Sprache; bereinigt werden nur die Segmente.
        let (segments, detected_language) = result;
        let (segments, loops) =
            crate::managers::meetings::hallucination::collapse_loops_fail_open(segments);
        if loops.runs > 0 {
            info!(
                "meetings: {} Wiederholungsschleife(n) im Block zusammengefasst, {} Wort/Woerter entfernt",
                loops.runs, loops.removed
            );
        }

        Ok((segments, detected_language))
    }
}

struct StreamPerf {
    feed_count: u64,
    emit_count: u64,
    streamed_samples: u64,
    stream_compute_elapsed: Duration,
    last_log: Instant,
    latest_revision: i32,
    latest_input_received_ms: i64,
    latest_audio_committed_ms: i64,
    latest_buffered_ms: i64,
}

impl StreamPerf {
    fn new() -> Self {
        Self {
            feed_count: 0,
            emit_count: 0,
            streamed_samples: 0,
            stream_compute_elapsed: Duration::ZERO,
            last_log: Instant::now(),
            latest_revision: 0,
            latest_input_received_ms: 0,
            latest_audio_committed_ms: 0,
            latest_buffered_ms: 0,
        }
    }

    fn record_feed(&mut self, samples: usize) {
        self.feed_count += 1;
        self.streamed_samples += samples as u64;
    }

    fn record_compute(&mut self, elapsed: Duration) {
        self.stream_compute_elapsed += elapsed;
    }

    fn record_update(
        &mut self,
        revision: i32,
        input_received_ms: i64,
        audio_committed_ms: i64,
        buffered_ms: i64,
    ) {
        self.latest_revision = revision;
        self.latest_input_received_ms = input_received_ms;
        self.latest_audio_committed_ms = audio_committed_ms;
        self.latest_buffered_ms = buffered_ms;
    }

    fn record_emit(&mut self) {
        self.emit_count += 1;
    }

    fn maybe_log(&mut self) {
        if self.last_log.elapsed() < STREAM_PERF_LOG_INTERVAL {
            return;
        }

        let audio_secs = self.audio_secs();
        let compute_secs = self.compute_secs();
        debug!(
            "Live preview perf: {:.2}s streamed audio, {:.2}s model compute ({:.2}x real-time), \
             input_received={:.2}s, committed_audio={:.2}s, buffered={}ms, revision={}, \
             {} frames fed, {} updates emitted",
            audio_secs,
            compute_secs,
            real_time_factor(audio_secs, compute_secs),
            self.latest_input_received_ms as f64 / 1000.0,
            self.latest_audio_committed_ms as f64 / 1000.0,
            self.latest_buffered_ms,
            self.latest_revision,
            self.feed_count,
            self.emit_count,
        );
        self.last_log = Instant::now();
    }

    fn log_finalized(&self, chars: usize) {
        let audio_secs = self.audio_secs();
        let compute_secs = self.compute_secs();
        info!(
            "Live preview finalized in {:.2}s model compute for {:.2}s streamed audio ({:.2}x real-time): \
             input_received={:.2}s, committed_audio={:.2}s, buffered={}ms, revision={}, \
             {} frames fed, {} updates emitted, {} chars",
            compute_secs,
            audio_secs,
            real_time_factor(audio_secs, compute_secs),
            self.latest_input_received_ms as f64 / 1000.0,
            self.latest_audio_committed_ms as f64 / 1000.0,
            self.latest_buffered_ms,
            self.latest_revision,
            self.feed_count,
            self.emit_count,
            chars
        );
    }

    fn audio_secs(&self) -> f64 {
        self.streamed_samples as f64 / 16_000.0
    }

    fn compute_secs(&self) -> f64 {
        self.stream_compute_elapsed.as_secs_f64()
    }
}

thread_local! {
    /// G5: Sprachvorgabe und Modellwahl fuer die Besprechungs-Transkription DIESES Threads.
    /// Ein Import (oder eine Neu-Transkription) setzt sie fuer die Dauer seines Laufs;
    /// mehrere gleichzeitige Importe (Warteschlange) haben je ihren Thread und damit je
    /// ihre Vorgabe.
    static MEETING_RUN_OVERRIDE: std::cell::RefCell<(Option<String>, Option<String>)> =
        const { std::cell::RefCell::new((None, None)) };
}

/// G5: Sprachabsicht und Modell der Besprechungs-Transkription fuer den aktuellen Thread.
/// `language`: `Some("en")` = Englisch, `Some("auto")` = erkennen, `None` = die Einstellung
/// `meeting_language` gilt. `model`: `Some(id)` = dieses Modell gilt als Nutzerwahl, auch
/// wenn der Lauf es nach einem Fehler oder einer Pause neu anfordert (sonst kaeme das
/// Standardmodell zurueck); `None` = die Einstellungen gelten. Beim Verlassen kommen die
/// vorherigen Werte zurueck.
pub struct LanguageOverride {
    previous: (Option<String>, Option<String>),
}

impl LanguageOverride {
    pub fn set(language: Option<String>, model: Option<String>) -> Self {
        let previous = MEETING_RUN_OVERRIDE.with(|cell| cell.replace((language, model)));
        Self { previous }
    }

    /// Die Sprachvorgabe des aktuellen Threads, falls es eine gibt.
    pub fn current() -> Option<String> {
        MEETING_RUN_OVERRIDE.with(|cell| cell.borrow().0.clone())
    }

    /// Die Modellvorgabe des aktuellen Threads, falls es eine gibt.
    pub fn current_model() -> Option<String> {
        MEETING_RUN_OVERRIDE.with(|cell| cell.borrow().1.clone())
    }
}

impl Drop for LanguageOverride {
    fn drop(&mut self) {
        let previous = std::mem::take(&mut self.previous);
        MEETING_RUN_OVERRIDE.with(|cell| cell.replace(previous));
    }
}

/// M2-P2g (Befund B1): Standard-Live-Modell fuer Besprechungen. Parakeet TDT
/// 0.6B v3 als GGUF Q8 ueber transcribe-cpp: gleiches Modell wie die ONNX-Fassung,
/// aber 5,55 % statt 7,86 % WER auf FLEURS-de (docs/m2-evidence/bench.md) und mit
/// Wortzeiten. Katalog-ID = `"{repo_id}/{datei}"`.
pub const MEETING_DEFAULT_MODEL_ID: &str =
    "handy-computer/parakeet-tdt-0.6b-v3-gguf/parakeet-tdt-0.6b-v3-Q8_0.gguf";

/// Welches Modell eine Besprechung nimmt und warum.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MeetingModelChoice {
    /// Der Nutzer hat in den Einstellungen ein Modell gewaehlt.
    Explicit(String),
    /// Keine Wahl, und das Standard-GGUF ist installiert.
    Default(String),
    /// Keine Wahl, Standard-GGUF fehlt: das Diktatmodell wie bisher.
    Fallback(String),
}

impl MeetingModelChoice {
    pub fn id(&self) -> &str {
        match self {
            Self::Explicit(id) | Self::Default(id) | Self::Fallback(id) => id,
        }
    }

    /// Das Modell, das zu laden ist, wenn `id()` sich nicht laden laesst. Nur der
    /// selbst gewaehlte Standard faellt zurueck; eine ausdrueckliche Wahl wird
    /// nie heimlich ersetzt.
    pub fn load_fallback(&self, settings: &AppSettings) -> Option<String> {
        match self {
            Self::Default(_) => Some(settings.selected_model.clone()),
            _ => None,
        }
    }
}

/// Was vor dem Laden des Live-Modells einer Besprechung passiert (P1i).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveLoadPlan {
    /// Das gewaehlte Modell laden.
    Target,
    /// Das gewaehlte Modell passt nicht in den freien RAM, der Rueckfall schon.
    Fallback(String),
    /// Weder das Modell noch ein Rueckfall passen: nichts laden. Ein schon
    /// geladenes Modell bleibt, wie es ist (die Aufnahme laeuft damit weiter).
    Refuse { need_mb: u64, free_mb: u64 },
}

/// Reserve, die das Live-Modell einer Besprechung dem System laesst (MB).
///
/// Bewusst die Notgrenze des Waechters, nicht die Server-Reserve
/// (`ram_reserve_mb`, 3 bis 6 GB): die gilt fuer Sprachmodell-Server, die sich
/// beliebig Speicher nehmen. Ohne Live-Modell entsteht dagegen gar kein
/// Transkript, jeder Block wird zur Luecke "[Nicht transkribiert …]". So am
/// 05.11.2026 auf einem 16-GB-Rechner: 0.23.0 verlangte fuer Nemotron (750 MB)
/// 1,6 GB + 6 GB Reserve frei, lud nichts und fuellte 35 Minuten mit Luecken,
/// waehrend "Neu transkribieren" (ohne Tor) danach problemlos lief.
pub const LIVE_MODEL_RESERVE_MB: u64 = crate::process_guard::RAM_EMERGENCY_MB;

/// RAM-Tor fuers Live-Modell: Bedarf = `final_pass::ram_need_mb`, dazu
/// [`LIVE_MODEL_RESERVE_MB`] (die Notgrenze, nicht die Server-Reserve).
/// `free_ram_mb == 0` heisst nicht messbar und blockiert nie.
/// `reclaimable_mb`: Speicher des Modells, das `load_model` vor dem neuen
/// freigibt. `fallback`: (Modell-ID, Groesse in MB) des Ersatzes.
pub fn plan_live_load(
    target_size_mb: u64,
    fallback: Option<(&str, u64)>,
    free_ram_mb: u64,
    reclaimable_mb: u64,
) -> LiveLoadPlan {
    if free_ram_mb == 0 {
        return LiveLoadPlan::Target;
    }
    let available = free_ram_mb.saturating_add(reclaimable_mb);
    let need = |size_mb: u64| {
        crate::managers::meetings::final_pass::ram_need_mb(size_mb) + LIVE_MODEL_RESERVE_MB
    };
    if available >= need(target_size_mb) {
        return LiveLoadPlan::Target;
    }
    if let Some((id, size_mb)) = fallback {
        if available >= need(size_mb) {
            return LiveLoadPlan::Fallback(id.to_string());
        }
    }
    LiveLoadPlan::Refuse {
        need_mb: need(target_size_mb),
        free_mb: free_ram_mb,
    }
}

/// Reine Regel fuer das Besprechungsmodell: die Nutzerwahl (`meeting_model`,
/// leer/Leerraum = nicht gesetzt) gewinnt immer; ohne Wahl gilt das Standard-GGUF,
/// wenn installiert, sonst das Diktatmodell (Verhalten vor P2g). Diktat selbst
/// bleibt unberuehrt.
pub fn choose_meeting_model(settings: &AppSettings, default_installed: bool) -> MeetingModelChoice {
    match settings.meeting_model.as_deref().map(str::trim) {
        Some(id) if !id.is_empty() => MeetingModelChoice::Explicit(id.to_string()),
        _ if default_installed => MeetingModelChoice::Default(MEETING_DEFAULT_MODEL_ID.to_string()),
        _ => MeetingModelChoice::Fallback(settings.selected_model.clone()),
    }
}

/// [`choose_meeting_model`] nur als ID.
#[cfg(test)]
fn meeting_model_for(settings: &AppSettings, default_installed: bool) -> String {
    choose_meeting_model(settings, default_installed)
        .id()
        .to_string()
}

/// A transcript span with millisecond timestamps. Produced by
/// `transcribe_segments()` (see docs/superpowers/plans/2026-08-19-m8-meetings-fundament.md).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct TimedSegment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    /// M2-P2d: word timings (relative to the clip like `start_ms`), when the
    /// engine produced them (transcribe-cpp word rows). `None` otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<Vec<WordTime>>,
}

/// M2-P2d: one word with its time span in milliseconds. In a
/// `TimedSegment` relative to the clip, in a stored meeting segment on the
/// channel timeline (basis for M3's word-to-speaker assignment).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct WordTime {
    pub text: String,
    pub start_ms: u64,
    pub end_ms: u64,
}

/// Haelt eine laufende Aufnahme das Modell im Speicher (lva#665)? Das Diktat UND die
/// Besprechungsaufnahme (eigener Recorder) zaehlen: ohne Sprache laufen keine Bloecke durch die
/// Erkennung, und der Leerlaufzaehler wuerde das Live-Modell mitten in der Besprechung entladen.
pub(crate) fn recording_keeps_model(dictation: bool, meeting: bool) -> bool {
    dictation || meeting
}

/// M2-P2d: the word rows of a transcribe-cpp result as clip-relative
/// `WordTime`s. Blank words are dropped, times are clamped into the clip
/// (engines occasionally overshoot the end by a frame), and `None` means
/// "no word timing" (the engine produced none), never an empty list.
pub fn words_from_rows(rows: &[(String, i64, i64)], audio_ms: u64) -> Option<Vec<WordTime>> {
    let clamp = |t: i64| (t.max(0) as u64).min(audio_ms);
    let words: Vec<WordTime> = rows
        .iter()
        .filter_map(|(text, t0, t1)| {
            let text = text.trim();
            if text.is_empty() {
                return None;
            }
            let start_ms = clamp(*t0);
            Some(WordTime {
                text: text.to_string(),
                start_ms,
                end_ms: clamp(*t1).max(start_ms),
            })
        })
        .collect();
    (!words.is_empty()).then_some(words)
}

/// transcribe-cpp result -> segments: the text as one clip-spanning segment
/// (unchanged meeting behaviour), plus the engine's word rows when present.
fn segments_from_transcript(t: &transcribe_cpp::Transcript, audio_ms: u64) -> Vec<TimedSegment> {
    let mut out = segments_from_result(&t.text, None, audio_ms);
    if let Some(first) = out.first_mut() {
        let rows: Vec<(String, i64, i64)> = t
            .words
            .iter()
            .map(|w| (w.text.clone(), w.t0_ms, w.t1_ms))
            .collect();
        first.words = words_from_rows(&rows, audio_ms);
    }
    out
}

/// Pure conversion from an engine's raw transcription output to
/// millisecond-timestamped segments. Engines without segment support (`None`,
/// or an entirely blank segment list) yield a single segment spanning the
/// whole clip; a blank/empty `full_text` yields no segments at all.
pub fn segments_from_result(
    full_text: &str,
    segments: Option<Vec<transcribe_rs::TranscriptionSegment>>,
    audio_ms: u64,
) -> Vec<TimedSegment> {
    if let Some(segs) = segments {
        let mapped: Vec<TimedSegment> = segs
            .into_iter()
            .filter_map(|s| {
                let text = s.text.trim().to_string();
                if text.is_empty() {
                    return None;
                }
                Some(TimedSegment {
                    start_ms: (s.start * 1000.0).round() as u64,
                    end_ms: (s.end * 1000.0).round() as u64,
                    text,
                    words: None,
                })
            })
            .collect();
        if !mapped.is_empty() {
            return mapped;
        }
    }

    let text = full_text.trim();
    if text.is_empty() {
        return Vec::new();
    }
    vec![TimedSegment {
        start_ms: 0,
        end_ms: audio_ms,
        text: text.to_string(),
        words: None,
    }]
}

fn real_time_factor(audio_secs: f64, compute_secs: f64) -> f64 {
    if compute_secs > 0.0 {
        audio_secs / compute_secs
    } else {
        0.0
    }
}

fn normalize_cjk_language(language: &str) -> &str {
    match language {
        "zh-Hans" | "zh-Hant" => "zh",
        other => other,
    }
}

/// Resolve the persisted dictation language intent into the language a specific
/// model can use without writing the coerced value back to settings.
fn effective_language_for_model(
    settings: &AppSettings,
    model_manager: &ModelManager,
    model_id: &str,
) -> String {
    effective_language_for_intent(&settings.selected_language, model_manager, model_id)
}

/// Same coercion for an explicit language intent (used by the meetings path,
/// which carries its own `meeting_language` instead of the dictation setting).
fn effective_language_for_intent(
    language_intent: &str,
    model_manager: &ModelManager,
    model_id: &str,
) -> String {
    match model_manager.get_model_info(model_id) {
        Some(info) => crate::managers::model::effective_language(
            language_intent,
            &info.supported_languages,
            info.supports_language_detection,
        ),
        None => language_intent.to_string(),
    }
}

/// Meeting transcription preferences: meetings carry their OWN language intent
/// (`meeting_language`) and NEVER translate. The dictation-side
/// `translate_to_english` must not leak into meeting transcripts — a German
/// meeting protocol silently coming out in English because of a dictation
/// setting is a defect, not a feature (M8 acceptance ruling, 2026-08-19).
/// An explicit per-meeting translation option, if ever wanted, is UI scope.
fn meeting_transcription_prefs(settings: &AppSettings) -> (String, bool) {
    (settings.meeting_language.clone(), false)
}

struct TranscribeCppRunPlan {
    task: Task,
    language: Option<String>,
    target_language: Option<String>,
}

/// Build the transcribe-cpp language/task options shared by batch and live
/// streaming paths.
fn transcribe_cpp_run_plan(
    translate_to_english: bool,
    effective_language: &str,
    model_languages: &[String],
    model_supports_translate: bool,
) -> TranscribeCppRunPlan {
    let requested_language = match effective_language {
        "auto" => None,
        other => Some(normalize_cjk_language(other).to_string()),
    };
    // Only pass a language the loaded model actually advertises (per
    // capabilities().languages); otherwise auto-detect rather than failing with
    // UNSUPPORTED_LANGUAGE. Language-agnostic models report an empty list, so
    // they always stay on auto.
    let language = requested_language.filter(|lang| model_languages.iter().any(|l| l == lang));
    let (task, target_language) = cpp_translation_task(
        translate_to_english,
        model_supports_translate,
        language.as_deref(),
    );

    TranscribeCppRunPlan {
        task,
        language,
        target_language,
    }
}

fn post_process_transcription_text(
    raw: String,
    settings: &AppSettings,
    custom_words_already_prompted: bool,
) -> String {
    fail_open_text_transform(raw, |raw| {
        // G7 (Issue #70): Decoder-Schleifen ("if if if if if", "s s s sort") vor
        // allem anderen zusammenfassen; die eigentliche Regel samt Gegenbeispielen
        // steht in `meetings::hallucination`. Das Live-Tippen waehrend des
        // Sprechens bleibt unberuehrt: bereits getippter Text laesst sich nicht
        // zurueckholen, erst der Endtext wird bereinigt.
        let raw = crate::managers::meetings::hallucination::collapse_loops(&raw).0;
        let corrected = if !settings.custom_words.is_empty() && !custom_words_already_prompted {
            apply_custom_words(
                &raw,
                &settings.custom_words,
                settings.word_correction_threshold,
            )
        } else {
            raw
        };

        filter_transcription_output(
            &corrected,
            &settings.app_language,
            &settings.custom_filler_words,
        )
    })
}

/// Optional text cleanup must never discard a successful model result. The
/// transform is pure and owns its input, so recovering the untouched text is
/// safe even if a bug in custom-word or filler filtering unwinds.
fn fail_open_text_transform<F>(raw: String, transform: F) -> String
where
    F: FnOnce(String) -> String,
{
    let fallback = raw.clone();
    match catch_unwind(AssertUnwindSafe(|| transform(raw))) {
        Ok(processed) => processed,
        Err(payload) => {
            error!(
                "Optional transcription text post-processing panicked: {}; using the raw transcription",
                panic_payload_message(payload.as_ref())
            );
            fallback
        }
    }
}

/// Decide a transcribe-cpp run's task + translation target from settings.
///
/// "Translate to English" only fires where the model advertises translation.
/// Unlike transcribe-rs (which forces the target to English itself when its
/// `translate` flag is set), transcribe-cpp requires an explicit
/// `target_language`: a null target defaults to the *source*, so a non-English
/// source silently becomes e.g. es→es and Canary rejects the unadvertised pair.
/// An English source is skipped entirely — en→en is not a real translation, and
/// it's reachable by default since auto-detect-less models coerce intent to "en".
///
/// Returns `(task, target_language)` ready to drop into `RunOptions`.
fn cpp_translation_task(
    translate_to_english: bool,
    model_supports_translate: bool,
    source_language: Option<&str>,
) -> (Task, Option<String>) {
    let translate_to_en =
        translate_to_english && model_supports_translate && source_language != Some("en");
    if translate_to_en {
        (Task::Translate, Some("en".to_string()))
    } else {
        (Task::Transcribe, None)
    }
}

/// Drain a stream command channel, ignoring fed audio, until the caller
/// finalizes or cancels. Used when streaming can't actually run (model not
/// loaded / not streaming-capable) so the finalize handshake still completes
/// and the caller falls back to batch transcription.
fn drain_until_finalize(rx: mpsc::Receiver<StreamCmd>) {
    while let Ok(cmd) = rx.recv() {
        match cmd {
            StreamCmd::Feed(_) => {}
            StreamCmd::Finalize(reply) => {
                let _ = reply.send(None);
                break;
            }
            StreamCmd::Cancel => break,
        }
    }
}

/// Initialize the transcribe-cpp native backend once at startup: route native +
/// ggml diagnostics into the `log` facade and register compute backend modules.
/// In a static build (macOS Metal) `init_backends_default` is a harmless no-op;
/// in a `dynamic-backends` build it loads the per-ISA CPU / GPU modules. Must run
/// before the first model load.
pub fn init_transcribe_backend() {
    transcribe_cpp::init_logging();
    match transcribe_cpp::init_backends_default() {
        Ok(()) => {
            if transcribe_gpu_disabled_for_host() {
                warn!(
                    "Windows x64 build is running under emulation on an ARM64 host; \
                     disabling transcribe.cpp GPU acceleration and using CPU"
                );
            }
            let devices = transcribe_compute_devices();
            info!(
                "transcribe-cpp initialized with {} compute device(s): [{}]",
                devices.len(),
                devices
                    .iter()
                    .map(|d| format!("{} ({})", d.name, d.kind))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        Err(e) => warn!("Failed to initialize transcribe-cpp backends: {}", e),
    }
}

/// Human-readable list of the transcribe-cpp compute devices registered at
/// startup, for the `--list-devices` flag. The reported `index` is the
/// value to pass to `--device-index`. Backends must be initialized first
/// (see [`init_transcribe_backend`]).
pub fn describe_compute_devices() -> Vec<String> {
    transcribe_compute_devices()
        .into_iter()
        .map(|d| {
            let idx = d
                .index
                .map(|i| i.to_string())
                .unwrap_or_else(|| "-".to_string());
            let name = if d.description.is_empty() {
                d.name
            } else {
                d.description
            };
            let vram_mb = d.memory_total / (1024 * 1024);
            format!(
                "index={} kind={} name={} vram={}MB",
                idx, d.kind, name, vram_mb
            )
        })
        .collect()
}

/// The transcribe-cpp backend that hosts a device of this `kind`, or `None`
/// for kinds that cannot host a model.
fn backend_for_device_kind(kind: &str) -> Option<Backend> {
    match kind {
        "cpu" => Some(Backend::Cpu),
        "metal" => Some(Backend::Metal),
        "cuda" => Some(Backend::Cuda),
        "vulkan" => Some(Backend::Vulkan),
        _ => None,
    }
}

/// Resolve a `--list-devices` registry index to the (backend, device) pair
/// for a transcribe-cpp model load (the `--device-index` flag). The
/// backend is set explicitly from the device's kind, so there's no "index 0 =
/// auto" ambiguity. Errors if the index isn't a registered, loadable device.
fn resolve_device_index(index: usize) -> Result<(Backend, Option<transcribe_cpp::Device>)> {
    let device = transcribe_compute_devices()
        .into_iter()
        .find(|d| d.index == Some(index))
        .ok_or_else(|| {
            anyhow::anyhow!("No compute device with index {index} (see --list-devices)")
        })?;
    let backend = backend_for_device_kind(&device.kind).ok_or_else(|| {
        anyhow::anyhow!(
            "Device index {index} has kind '{}', which cannot host a model",
            device.kind
        )
    })?;
    // transcribe-cpp 0.2.4 selects the exact device by handle; for CPU the
    // backend's automatic policy is enough (as the old index 0 was).
    let device = if matches!(backend, Backend::Cpu) {
        None
    } else {
        Some(device)
    };
    Ok((backend, device))
}

/// Map Handy's whisper accelerator setting to a transcribe-cpp [`Backend`].
///
/// `Auto` lets the library pick the best device (with CPU fallback). `Cpu` forces
/// strict CPU. `Gpu` requests the platform GPU backend, but only if a device for
/// it is actually registered — otherwise it falls back to `Auto` so the load
/// never fails outright on a machine without that GPU backend. An emulated x64
/// process on Windows ARM64 forces strict CPU for every setting.
/// Die Beschleuniger-Wahl fuer EINEN Ladevorgang: `force_cpu` uebersteuert die
/// Einstellung (lva#579, genauer Lauf ohne gemessenen Grafikspeicher). Mit `Cpu`
/// waehlt [`resolve_gpu_device`] kein Geraet und [`select_transcribe_backend`] das
/// CPU-Backend.
fn accelerator_for_load(
    setting: TranscribeAcceleratorSetting,
    force_cpu: bool,
) -> TranscribeAcceleratorSetting {
    if force_cpu {
        TranscribeAcceleratorSetting::Cpu
    } else {
        setting
    }
}

fn select_transcribe_backend(setting: TranscribeAcceleratorSetting) -> Backend {
    match effective_transcribe_accelerator(setting, transcribe_gpu_disabled_for_host()) {
        TranscribeAcceleratorSetting::Cpu => Backend::Cpu,
        TranscribeAcceleratorSetting::Auto => Backend::Auto,
        TranscribeAcceleratorSetting::Gpu => {
            #[cfg(target_os = "macos")]
            let candidates = [Backend::Metal];
            #[cfg(not(target_os = "macos"))]
            let candidates = [Backend::Cuda, Backend::Vulkan];

            match candidates
                .into_iter()
                .find(|&b| transcribe_cpp::backend_available(b))
            {
                Some(b) => b,
                None => {
                    warn!("No GPU backend available for transcribe.cpp; falling back to Auto");
                    Backend::Auto
                }
            }
        }
    }
}

/// Resolve the user's stored GPU device choice into a [`ModelOptions::device`]
/// for the next model load.
///
/// Settings store a registry index into [`transcribe_cpp::devices`] (`-1` is the
/// UI's auto/CPU sentinel, `0` the old "auto / first match"). An explicit
/// selection is honored only when the user chose the GPU accelerator and the
/// stored index still resolves to a registered GPU device — otherwise `None`
/// (the backend's automatic policy) so a stale selection can never fail the load.
fn resolve_gpu_device(
    setting: TranscribeAcceleratorSetting,
    gpu_device: i32,
) -> Option<transcribe_cpp::Device> {
    if transcribe_gpu_disabled_for_host()
        || setting != TranscribeAcceleratorSetting::Gpu
        || gpu_device <= 0
    {
        return None;
    }
    let found = transcribe_compute_devices()
        .into_iter()
        .find(|d| d.index == Some(gpu_device as usize) && is_transcribe_gpu_device(d));
    if found.is_none() {
        warn!(
            "Stored transcribe GPU device index {} is no longer available; using auto",
            gpu_device
        );
    }
    found
}

/// Apply the user's ORT accelerator preference to the transcribe-rs global.
/// Called on startup and before loading a model.
///
/// The transcribe.cpp (whisper-family) backend is no longer set here: it is
/// chosen at model-load time from [`select_transcribe_backend`], so changing the
/// accelerator only needs a model reload (see `reload_model_on_next_use`).
pub fn apply_accelerator_settings(app: &tauri::AppHandle) {
    use transcribe_rs::accel;

    let settings = get_settings(app);

    info!(
        "transcribe.cpp accelerator preference: {:?} (applied on next model load)",
        settings.transcribe_accelerator
    );

    let ort_pref = match settings.ort_accelerator {
        OrtAcceleratorSetting::Auto => accel::OrtAccelerator::Auto,
        OrtAcceleratorSetting::Cpu => accel::OrtAccelerator::CpuOnly,
        OrtAcceleratorSetting::Cuda => accel::OrtAccelerator::Cuda,
        OrtAcceleratorSetting::DirectMl => accel::OrtAccelerator::DirectMl,
        OrtAcceleratorSetting::Rocm => accel::OrtAccelerator::Rocm,
    };
    accel::set_ort_accelerator(ort_pref);
    info!("ORT accelerator set to: {}", ort_pref);
}

#[derive(Serialize, Clone, Debug, Type)]
pub struct GpuDeviceOption {
    pub id: i32,
    pub name: String,
    pub total_vram_mb: usize,
}

static GPU_DEVICES: OnceLock<Vec<GpuDeviceOption>> = OnceLock::new();

fn transcribe_gpu_disabled_for_host() -> bool {
    crate::utils::is_windows_x64_emulated_on_arm64()
}

fn effective_transcribe_accelerator(
    setting: TranscribeAcceleratorSetting,
    gpu_disabled: bool,
) -> TranscribeAcceleratorSetting {
    if gpu_disabled {
        TranscribeAcceleratorSetting::Cpu
    } else {
        setting
    }
}

fn is_transcribe_gpu_device(device: &transcribe_cpp::Device) -> bool {
    device.kind != "cpu" && device.kind != "accel"
}

fn transcribe_device_allowed(kind: &str, gpu_disabled: bool) -> bool {
    !gpu_disabled || matches!(kind, "cpu" | "accel")
}

fn transcribe_compute_devices() -> Vec<transcribe_cpp::Device> {
    let devices = transcribe_cpp::devices();
    let gpu_disabled = transcribe_gpu_disabled_for_host();
    if !gpu_disabled {
        return devices;
    }

    devices
        .into_iter()
        .filter(|device| transcribe_device_allowed(&device.kind, gpu_disabled))
        .collect()
}

/// M2-P2d: the GPU devices transcribe-cpp may use, with a FRESH memory
/// snapshot: (description, free MB; 0 = not reported by the backend). Empty
/// on a CPU-only build or host. Unlike `cached_gpu_devices` this re-queries,
/// because the final pass decides on free VRAM right before loading.
pub fn transcribe_gpu_memory() -> Vec<(String, u64)> {
    transcribe_compute_devices()
        .into_iter()
        .filter(is_transcribe_gpu_device)
        .map(|d| {
            let name = if d.description.is_empty() {
                d.name
            } else {
                d.description
            };
            (name, d.memory_free / (1024 * 1024))
        })
        .collect()
}

/// Der groesste Grafikspeicher (MB) unter den GPU-Geraeten, die transcribe-cpp
/// nutzen darf (Kapazitaet, nicht frei; aus dem Start-Zwischenspeicher).
/// `None` ohne GPU oder wenn kein Treiber die Groesse meldet.
pub fn transcribe_gpu_total_mb() -> Option<u64> {
    cached_gpu_devices()
        .iter()
        .map(|d| d.total_vram_mb as u64)
        .filter(|mb| *mb > 0)
        .max()
}

fn available_transcribe_accelerators(gpu_disabled: bool) -> Vec<String> {
    if gpu_disabled {
        vec!["cpu".to_string()]
    } else {
        vec!["auto".to_string(), "cpu".to_string(), "gpu".to_string()]
    }
}

fn cached_gpu_devices() -> &'static [GpuDeviceOption] {
    // GPU compute devices transcribe-cpp registered at startup. `id` is the
    // device's registry index (`Device::index`, not a re-counted position) so it
    // feeds straight back as `ModelOptions::gpu_device` (see `resolve_gpu_device`).
    // `total_vram_mb` is the backend-reported capacity, 0 when unreported (some
    // Metal/Vulkan drivers).
    GPU_DEVICES.get_or_init(|| {
        transcribe_compute_devices()
            .into_iter()
            .filter(is_transcribe_gpu_device)
            .map(|d| GpuDeviceOption {
                id: d.index.unwrap_or(0) as i32,
                name: if d.description.is_empty() {
                    d.name
                } else {
                    d.description
                },
                total_vram_mb: (d.memory_total / (1024 * 1024)) as usize,
            })
            .collect()
    })
}

#[derive(Serialize, Clone, Debug, Type)]
pub struct AvailableAccelerators {
    pub transcribe: Vec<String>,
    pub ort: Vec<String>,
    pub gpu_devices: Vec<GpuDeviceOption>,
}

/// Return the accelerators available to this process on its current host.
pub fn get_available_accelerators() -> AvailableAccelerators {
    use transcribe_rs::accel::OrtAccelerator;

    let ort_options: Vec<String> = OrtAccelerator::available()
        .into_iter()
        .map(|a| a.to_string())
        .collect();

    let transcribe_options = available_transcribe_accelerators(transcribe_gpu_disabled_for_host());

    AvailableAccelerators {
        transcribe: transcribe_options,
        ort: ort_options,
        gpu_devices: cached_gpu_devices().to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn languages(codes: &[&str]) -> Vec<String> {
        codes.iter().map(|code| (*code).to_string()).collect()
    }

    #[test]
    fn engine_segments_become_ms_and_keep_their_text() {
        let segs = vec![
            transcribe_rs::TranscriptionSegment {
                start: 0.0,
                end: 1.5,
                text: " Hallo.".into(),
            },
            transcribe_rs::TranscriptionSegment {
                start: 1.62,
                end: 3.0,
                text: " Wie geht's?".into(),
            },
        ];
        let out = segments_from_result("Hallo. Wie geht's?", Some(segs), 3_000);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].start_ms, 0);
        assert_eq!(out[0].end_ms, 1_500);
        assert_eq!(out[1].start_ms, 1_620);
        assert_eq!(out[1].text, "Wie geht's?"); // getrimmt
    }

    #[test]
    fn engines_without_segments_yield_one_full_span_segment() {
        let out = segments_from_result("Ganzer Text.", None, 9_150);
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].start_ms, out[0].end_ms), (0, 9_150));
        assert_eq!(out[0].text, "Ganzer Text.");
    }

    // M2-P2d
    #[test]
    fn word_rows_become_clamped_word_times_and_blank_rows_vanish() {
        let rows = vec![
            (" Guten".to_string(), 120, 480),
            ("  ".to_string(), 480, 500),
            ("Morgen".to_string(), 520, 3_100), // ueber das Clipende hinaus
            ("x".to_string(), -40, -10),        // vor dem Anfang
        ];
        let words = words_from_rows(&rows, 3_000).unwrap();
        assert_eq!(
            words,
            vec![
                WordTime {
                    text: "Guten".into(),
                    start_ms: 120,
                    end_ms: 480
                },
                WordTime {
                    text: "Morgen".into(),
                    start_ms: 520,
                    end_ms: 3_000
                },
                WordTime {
                    text: "x".into(),
                    start_ms: 0,
                    end_ms: 0
                },
            ]
        );
        assert_eq!(
            words_from_rows(&[], 1_000),
            None,
            "keine Wortzeiten, nie leere Liste"
        );
        assert_eq!(words_from_rows(&[(" ".into(), 0, 5)], 1_000), None);
    }

    #[test]
    fn a_transcript_without_word_rows_stays_one_segment_without_words() {
        let t = transcribe_cpp::Transcript {
            text: " Hallo Welt ".into(),
            ..Default::default()
        };
        let out = segments_from_transcript(&t, 2_000);
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].start_ms, out[0].end_ms), (0, 2_000));
        assert!(out[0].words.is_none());
        let with_words = transcribe_cpp::Transcript {
            text: "Hallo".into(),
            words: vec![transcribe_cpp::Word {
                t0_ms: 100,
                t1_ms: 600,
                text: "Hallo".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let out = segments_from_transcript(&with_words, 2_000);
        assert_eq!(out[0].words.as_ref().unwrap()[0].end_ms, 600);
    }

    #[test]
    fn empty_text_yields_no_segments_at_all() {
        assert!(segments_from_result("   ", None, 5_000).is_empty());
        let ws = vec![transcribe_rs::TranscriptionSegment {
            start: 0.0,
            end: 1.0,
            text: "  ".into(),
        }];
        assert!(segments_from_result("", Some(ws), 1_000).is_empty());
    }

    #[test]
    fn meetings_never_translate_even_when_dictation_translation_is_on() {
        let mut settings = crate::settings::get_default_settings();
        settings.translate_to_english = true;
        settings.selected_language = "en".into();
        settings.meeting_language = "de".into();
        let (language, translate) = meeting_transcription_prefs(&settings);
        assert_eq!(language, "de", "Meetings nutzen ihre eigene Sprachabsicht");
        assert!(
            !translate,
            "Diktat-Uebersetzung darf nie in Meeting-Transkripte durchgreifen"
        );
    }

    #[test]
    fn meeting_default_model_is_the_parakeet_v3_gguf_q8_from_the_catalog() {
        // B1 (M2-P2g): 5,55 % statt 7,86 % WER auf FLEURS-de. Der Eintrag muss
        // im Katalog stehen und ueber HuggingFace herunterladbar sein.
        assert_eq!(
            MEETING_DEFAULT_MODEL_ID,
            "handy-computer/parakeet-tdt-0.6b-v3-gguf/parakeet-tdt-0.6b-v3-Q8_0.gguf"
        );
        let entry = crate::catalog::CATALOG
            .iter()
            .find(|d| d.id == MEETING_DEFAULT_MODEL_ID)
            .expect("Standardmodell fuer Besprechungen fehlt im Katalog");
        assert!(matches!(
            entry.source,
            crate::managers::model::ModelSource::HuggingFace { .. }
        ));
        assert_eq!(entry.default_quant.as_deref(), Some("Q8_0"));
        assert!(
            crate::catalog::file_in_catalog(
                "parakeet-tdt-0.6b-v3-Q8_0.gguf",
                Some("handy-computer/parakeet-tdt-0.6b-v3-gguf")
            )
            .is_some(),
            "Datei muss mit Groesse und Hash im Katalog stehen"
        );
    }

    #[test]
    fn meetings_default_to_the_gguf_when_installed() {
        let mut settings = crate::settings::get_default_settings();
        settings.selected_model = "diktat-modell".into();
        settings.meeting_model = None;
        let choice = choose_meeting_model(&settings, true);
        assert_eq!(
            choice,
            MeetingModelChoice::Default(MEETING_DEFAULT_MODEL_ID.into())
        );
        assert_eq!(choice.id(), MEETING_DEFAULT_MODEL_ID);
        assert_eq!(meeting_model_for(&settings, true), MEETING_DEFAULT_MODEL_ID);
    }

    #[test]
    fn meetings_fall_back_to_the_dictation_model_without_the_gguf() {
        let mut settings = crate::settings::get_default_settings();
        settings.selected_model = "parakeet-tdt-0.6b-v3".into();
        settings.meeting_model = None;
        assert_eq!(
            choose_meeting_model(&settings, false),
            MeetingModelChoice::Fallback("parakeet-tdt-0.6b-v3".into()),
            "ohne GGUF: Rueckfall wie bisher (Diktatmodell), kein Abbruch"
        );
        settings.meeting_model = Some("  ".into());
        assert_eq!(
            meeting_model_for(&settings, false),
            "parakeet-tdt-0.6b-v3",
            "leere Eintraege zaehlen als nicht gesetzt"
        );
        assert_eq!(
            meeting_model_for(&settings, true),
            MEETING_DEFAULT_MODEL_ID,
            "leer + installiert = Standard"
        );
    }

    // ---- P1i: RAM-Tor fuers Live-Modell der Besprechung -----------------------

    fn need(size_mb: u64) -> u64 {
        crate::managers::meetings::final_pass::ram_need_mb(size_mb) + LIVE_MODEL_RESERVE_MB
    }

    /// Fall 05.11.2026: Nemotron (750 MB) auf einem 16-GB-Rechner mit 5 GB frei.
    /// Mit der Server-Reserve (6 GB in 0.23.0) wurde nichts geladen und die
    /// ganze Besprechung bestand aus Luecken; das Live-Modell laedt jetzt.
    #[test]
    fn nemotron_loads_live_on_a_busy_16_gb_machine() {
        assert_eq!(plan_live_load(750, None, 5_000, 0), LiveLoadPlan::Target);
        // Die Notgrenze bleibt: bei 3 GB frei laedt es nicht.
        assert!(matches!(
            plan_live_load(750, None, 3_000, 0),
            LiveLoadPlan::Refuse { .. }
        ));
        assert!(LIVE_MODEL_RESERVE_MB < crate::process_guard::RAM_RESERVE_MIN_MB);
    }

    // ---- U7: eigene Engine fuer weitere gleichzeitige Importe -------------------

    #[test]
    fn an_extra_engine_belongs_to_the_thread_that_bound_it() {
        assert!(
            !extra_engine_bound(),
            "ohne Bindung rechnet jeder mit der gemeinsamen Engine"
        );
        let binding = bind_extra_engine(ExtraEngine {
            engine: None,
            model_id: "eigenes-modell".into(),
        })
        .ok()
        .expect("frei");
        assert!(extra_engine_bound());
        assert_eq!(bound_model_id().as_deref(), Some("eigenes-modell"));
        // Ein anderer Thread (Diktat, Aufnahme, der erste Import) sieht nichts davon.
        std::thread::spawn(|| assert!(!extra_engine_bound()))
            .join()
            .unwrap();
        // Eine Engine, die es nicht mehr gibt (Panik im Lauf), wird nicht erfunden.
        assert!(take_bound_engine().is_none());
        drop(binding);
        assert!(
            !extra_engine_bound(),
            "mit der Bindung ist auch die Engine frei"
        );
        assert_eq!(bound_model_id(), None);
    }

    #[test]
    fn a_forced_cpu_load_never_picks_a_gpu_backend_or_device() {
        use TranscribeAcceleratorSetting::{Auto, Cpu, Gpu};
        for setting in [Auto, Cpu, Gpu] {
            let forced = accelerator_for_load(setting, true);
            assert_eq!(forced, Cpu, "{setting:?}");
            assert!(matches!(select_transcribe_backend(forced), Backend::Cpu));
            // Auch ein gespeichertes GPU-Geraet wird nicht genommen.
            assert!(resolve_gpu_device(forced, 1).is_none());
            // Ohne Zwang gilt die Einstellung unveraendert.
            assert_eq!(accelerator_for_load(setting, false), setting);
        }
    }

    #[test]
    fn a_second_binding_on_the_same_thread_is_refused_and_the_first_stays() {
        let extra = |id: &str| ExtraEngine {
            engine: None,
            model_id: id.into(),
        };
        let first = bind_extra_engine(extra("a")).ok().expect("frei");
        let refused = bind_extra_engine(extra("b"));
        assert_eq!(
            refused.err().map(|e| e.model_id).as_deref(),
            Some("b"),
            "die zweite Engine kommt zurueck, statt die erste zu ersetzen"
        );
        // Die erste Bindung ist unberuehrt, auch nachdem die abgelehnte gefallen ist.
        assert_eq!(bound_model_id().as_deref(), Some("a"));
        drop(first);
        assert!(!extra_engine_bound());
        // Danach ist der Thread wieder frei.
        let again = bind_extra_engine(extra("c")).ok().expect("frei");
        assert_eq!(bound_model_id().as_deref(), Some("c"));
        drop(again);
        assert!(!extra_engine_bound());
    }

    /// Nach einer Panik im Lauf ist die eigene Engine verworfen. Ein weiterer Aufruf
    /// in derselben Bindung bekommt keine Engine: der Lauf scheitert, statt auf die
    /// gemeinsame Engine auszuweichen (`transcribe` prueft `extra_engine_bound` und
    /// nimmt dann nur `take_bound_engine`).
    #[test]
    fn a_binding_whose_engine_is_gone_never_hands_out_another_one() {
        let binding = bind_extra_engine(ExtraEngine {
            engine: None,
            model_id: "verworfen".into(),
        })
        .ok()
        .expect("frei");
        assert!(
            extra_engine_bound(),
            "der Lauf bleibt an seine Bindung gebunden"
        );
        assert!(take_bound_engine().is_none());
        assert!(take_bound_engine().is_none());
        assert!(extra_engine_bound());
        drop(binding);
    }

    #[test]
    fn the_live_model_loads_when_the_ram_gate_is_open() {
        // Genau auf der Grenze (Bedarf + Systemreserve): laden.
        assert_eq!(
            plan_live_load(1_500, None, need(1_500), 0),
            LiveLoadPlan::Target
        );
        assert_eq!(
            plan_live_load(1_500, Some(("diktat", 600)), 64_000, 0),
            LiveLoadPlan::Target
        );
    }

    #[test]
    fn an_unmeasurable_ram_never_blocks_the_live_model() {
        // Wie `check_ram_for_start`: 0 heisst "nicht messbar".
        assert_eq!(plan_live_load(50_000, None, 0, 0), LiveLoadPlan::Target);
    }

    #[test]
    fn a_live_model_that_does_not_fit_falls_back_to_the_smaller_dictation_model() {
        // Ein Byte unter der Grenze: das Standardmodell nicht, das kleine Diktatmodell schon.
        let free = need(1_500) - 1;
        assert_eq!(
            plan_live_load(1_500, Some(("diktat", 400)), free, 0),
            LiveLoadPlan::Fallback("diktat".to_string())
        );
        // Ohne Rueckfall (ausdrueckliche Wahl) oder mit zu grossem Rueckfall: nichts laden.
        assert_eq!(
            plan_live_load(1_500, None, free, 0),
            LiveLoadPlan::Refuse {
                need_mb: need(1_500),
                free_mb: free
            }
        );
        assert!(matches!(
            plan_live_load(1_500, Some(("gross", 3_000)), free, 0),
            LiveLoadPlan::Refuse { .. }
        ));
    }

    /// `load_model` gibt das alte Modell vor dem neuen frei: sein Speicher
    /// zaehlt zum Verfuegbaren (sonst wuerde ein Wechsel bei knappem RAM ohne
    /// Grund abgelehnt).
    #[test]
    fn the_memory_of_the_model_being_replaced_counts_as_available() {
        let free = need(1_500) - 500;
        assert!(matches!(
            plan_live_load(1_500, None, free, 0),
            LiveLoadPlan::Refuse { .. }
        ));
        assert_eq!(plan_live_load(1_500, None, free, 500), LiveLoadPlan::Target);
        assert!(matches!(
            plan_live_load(1_500, None, free, 499),
            LiveLoadPlan::Refuse { .. }
        ));
    }

    /// Ist nur die Grenze der Modellgroesse unbekannt (Modell nicht im Katalog, 0 MB),
    /// gilt der Mindestbedarf des Gates, nicht "kostenlos".
    #[test]
    fn a_model_of_unknown_size_still_needs_the_minimum() {
        assert!(matches!(
            plan_live_load(0, None, LIVE_MODEL_RESERVE_MB + 100, 0),
            LiveLoadPlan::Refuse { .. }
        ));
        assert_eq!(plan_live_load(0, None, need(0), 0), LiveLoadPlan::Target);
    }

    #[test]
    fn an_explicit_meeting_model_always_wins() {
        let mut settings = crate::settings::get_default_settings();
        settings.selected_model = "diktat-modell".into();
        settings.meeting_model = Some("parakeet-v3".into());
        for installed in [true, false] {
            assert_eq!(
                choose_meeting_model(&settings, installed),
                MeetingModelChoice::Explicit("parakeet-v3".into())
            );
            assert_eq!(meeting_model_for(&settings, installed), "parakeet-v3");
        }
        // Auch die ONNX-Variante bleibt waehlbar, obwohl das GGUF installiert ist.
        settings.meeting_model = Some("parakeet-tdt-0.6b-v3".into());
        assert_eq!(meeting_model_for(&settings, true), "parakeet-tdt-0.6b-v3");
    }

    #[test]
    fn only_the_fallback_needs_a_second_model_to_try() {
        let mut settings = crate::settings::get_default_settings();
        settings.selected_model = "diktat-modell".into();
        settings.meeting_model = None;
        assert_eq!(
            choose_meeting_model(&settings, true).load_fallback(&settings),
            Some("diktat-modell".to_string()),
            "Standard-GGUF laesst sich nicht laden -> Diktatmodell"
        );
        assert_eq!(
            choose_meeting_model(&settings, false).load_fallback(&settings),
            None
        );
        settings.meeting_model = Some("x".into());
        assert_eq!(
            choose_meeting_model(&settings, true).load_fallback(&settings),
            None,
            "eine ausdrueckliche Wahl wird nie heimlich ersetzt"
        );
    }

    #[test]
    fn meeting_language_defaults_to_auto_independent_of_dictation() {
        let mut settings = crate::settings::get_default_settings();
        settings.selected_language = "fr".into();
        let (language, translate) = meeting_transcription_prefs(&settings);
        assert_eq!(language, "auto");
        assert!(!translate);
    }

    #[test]
    fn normal_hosts_preserve_every_transcribe_accelerator_setting() {
        for setting in [
            TranscribeAcceleratorSetting::Auto,
            TranscribeAcceleratorSetting::Cpu,
            TranscribeAcceleratorSetting::Gpu,
        ] {
            assert_eq!(effective_transcribe_accelerator(setting, false), setting);
        }
        assert_eq!(
            available_transcribe_accelerators(false),
            ["auto", "cpu", "gpu"]
        );
        for kind in ["cpu", "accel", "metal", "cuda", "vulkan", "gpu"] {
            assert!(transcribe_device_allowed(kind, false));
        }
    }

    #[test]
    fn emulated_x64_on_arm64_forces_every_transcribe_setting_to_cpu() {
        for setting in [
            TranscribeAcceleratorSetting::Auto,
            TranscribeAcceleratorSetting::Cpu,
            TranscribeAcceleratorSetting::Gpu,
        ] {
            assert_eq!(
                effective_transcribe_accelerator(setting, true),
                TranscribeAcceleratorSetting::Cpu
            );
        }
        assert_eq!(available_transcribe_accelerators(true), ["cpu"]);
        assert!(transcribe_device_allowed("cpu", true));
        assert!(transcribe_device_allowed("accel", true));
        for kind in ["metal", "cuda", "vulkan", "gpu", "unknown"] {
            assert!(!transcribe_device_allowed(kind, true));
        }
    }

    #[test]
    fn dictation_text_loses_decoder_loops_but_keeps_real_repeats() {
        // G7 (Issue #70): dieselben Schleifen wie in Besprechungen, derselbe Filter.
        // "no no" (zwei) bleibt; der aeltere Handy-Filter `collapse_stutters` im
        // Diktat fasst ab DREI gleichen Woertern zusammen und bleibt unveraendert.
        let settings = crate::settings::get_default_settings();
        let looped = "So no if if if if if if if if if if if the heat death,                       there's y y you can't, no no that is wrong"
            .to_string();
        assert_eq!(
            post_process_transcription_text(looped, &settings, false),
            "So no if the heat death, there's you can't, no no that is wrong"
        );
    }

    #[test]
    fn optional_text_transform_falls_back_to_raw_text_after_panic() {
        let raw = "原始轉錄。".to_string();
        let result = fail_open_text_transform(raw.clone(), |_| {
            panic!("simulated optional cleanup failure")
        });

        assert_eq!(result, raw);
    }

    #[test]
    fn transcribe_cpp_run_plan_maps_chinese_variants() {
        let plan = transcribe_cpp_run_plan(false, "zh-Hant", &languages(&["zh"]), true);

        assert!(matches!(plan.task, Task::Transcribe));
        assert_eq!(plan.language.as_deref(), Some("zh"));
        assert_eq!(plan.target_language, None);
    }

    #[test]
    fn transcribe_cpp_run_plan_skips_english_translation() {
        let plan = transcribe_cpp_run_plan(true, "en", &languages(&["en", "es"]), true);

        assert!(matches!(plan.task, Task::Transcribe));
        assert_eq!(plan.language.as_deref(), Some("en"));
        assert_eq!(plan.target_language, None);
    }

    #[test]
    fn transcribe_cpp_run_plan_translates_supported_non_english() {
        let plan = transcribe_cpp_run_plan(true, "es", &languages(&["en", "es"]), true);

        assert!(matches!(plan.task, Task::Translate));
        assert_eq!(plan.language.as_deref(), Some("es"));
        assert_eq!(plan.target_language.as_deref(), Some("en"));
    }

    #[test]
    fn transcribe_cpp_run_plan_requires_model_translation_support() {
        let plan = transcribe_cpp_run_plan(true, "es", &languages(&["en", "es"]), false);

        assert!(matches!(plan.task, Task::Transcribe));
        assert_eq!(plan.language.as_deref(), Some("es"));
        assert_eq!(plan.target_language, None);
    }

    #[test]
    fn parakeet_stream_text_projection_advances_past_native_sentence_boundary_stall() {
        let mut projector = StreamTextProjector::new(StreamTextMode::ParakeetAuthoritative);
        let first = projector.project(&transcribe_cpp::StreamText {
            full: "First sentence.".to_string(),
            committed: "First sentence.".to_string(),
            tentative: String::new(),
        });
        let projected = projector.project(&transcribe_cpp::StreamText {
            full: "First sentence. Second sentence".to_string(),
            committed: "First sentence.".to_string(),
            tentative: "Second sentence".to_string(),
        });

        assert_eq!(first.committed, "First sentence.");
        assert_eq!(projected.committed, "First sentence. Second sentence");
        assert!(projected.tentative.is_empty());
    }

    #[test]
    fn parakeet_stream_text_projection_preserves_prefix_on_unexpected_rewrite() {
        let mut projector = StreamTextProjector::new(StreamTextMode::ParakeetAuthoritative);
        let first = projector.project(&transcribe_cpp::StreamText {
            full: "First sentence.".to_string(),
            committed: "First sentence.".to_string(),
            tentative: String::new(),
        });
        let rewritten = projector.project(&transcribe_cpp::StreamText {
            full: "Different sentence.".to_string(),
            committed: String::new(),
            tentative: "Different sentence.".to_string(),
        });

        assert_eq!(first.committed, "First sentence.");
        assert_eq!(rewritten.committed, "First sentence.");
        assert!(rewritten.tentative.is_empty());
    }
}

impl Drop for TranscriptionManager {
    fn drop(&mut self) {
        // Skip shutdown unless this is the very last clone. TranscriptionManager
        // is cloned by initiate_model_load() and the watcher thread — those
        // clones dropping must not kill the watcher. The watcher thread holds
        // its own clone, so engine's strong_count is always >= 2 while the
        // watcher is alive. When it reaches 1, only this instance remains
        // and we can safely shut down.
        if Arc::strong_count(&self.engine) > 1 {
            return;
        }

        // Signal the watcher thread to shutdown
        self.shutdown_signal.store(true, Ordering::Relaxed);

        // Wait for the thread to finish gracefully.
        // Use match instead of unwrap to avoid panicking if the mutex is
        // poisoned — a panic inside Drop calls abort().
        let mut guard = match self.watcher_handle.lock() {
            Ok(g) => g,
            Err(e) => {
                warn!("Recovered poisoned watcher_handle mutex during TranscriptionManager drop — a panic occurred earlier this session");
                e.into_inner()
            }
        };
        if let Some(handle) = guard.take() {
            if let Err(e) = handle.join() {
                warn!("Failed to join idle watcher thread: {:?}", e);
            } else {
                debug!("Idle watcher thread joined successfully");
            }
        }
    }
}

#[cfg(test)]
mod idle_tests {
    use super::recording_keeps_model;

    #[test]
    fn eine_besprechungsaufnahme_haelt_das_modell_wie_das_diktat() {
        assert!(recording_keeps_model(true, false));
        assert!(recording_keeps_model(false, true));
        assert!(recording_keeps_model(true, true));
        // Gegenprobe: ohne laufende Aufnahme darf der Leerlauf entladen.
        assert!(!recording_keeps_model(false, false));
    }
}

#[cfg(test)]
mod transcribe_cpp_load_lock_tests {
    use super::transcribe_cpp_load_lock;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Barrier};

    /// Zwei Threads starten gleichzeitig ein "Laden": nie sind beide drin.
    #[test]
    fn nie_zwei_ladevorgaenge_gleichzeitig() {
        let drin = Arc::new(AtomicUsize::new(0));
        let max = Arc::new(AtomicUsize::new(0));
        let start = Arc::new(Barrier::new(4));
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let (drin, max, start) = (drin.clone(), max.clone(), start.clone());
                std::thread::spawn(move || {
                    start.wait();
                    for _ in 0..50 {
                        let _guard = transcribe_cpp_load_lock();
                        let jetzt = drin.fetch_add(1, Ordering::SeqCst) + 1;
                        max.fetch_max(jetzt, Ordering::SeqCst);
                        std::thread::yield_now();
                        drin.fetch_sub(1, Ordering::SeqCst);
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        assert_eq!(max.load(Ordering::SeqCst), 1);
    }

    /// Ein Panik beim Laden vergiftet die Sperre nicht dauerhaft.
    #[test]
    fn sperre_bleibt_nach_panik_nutzbar() {
        let _ = std::thread::spawn(|| {
            let _guard = transcribe_cpp_load_lock();
            panic!("Laden schlug fehl");
        })
        .join();
        drop(transcribe_cpp_load_lock());
    }
}
