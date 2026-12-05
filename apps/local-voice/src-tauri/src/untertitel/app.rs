//! Desktop-Verdrahtung: vorhandener Meeting-Capture und VAD, Ü1, lokaler Versand.
use crate::audio_toolkit::audio::LoopbackCapture;
use crate::live_uebersetzung::{
    Auftrag, CacheProfil, Erkennung, Fehler, Route, Stand, Uebersetzer,
};
use crate::llm_versand::{Anfrage, AppFreigabeQuelle, ChatInhalt, Inhalt, Quellen, Ziel};
use crate::managers::llm::{server::LocalLlmPhase, LocalLlmServer};
use crate::managers::meetings::{mic_capture::MeetingMicCapture, recorder::meeting_vad_factory};
use crate::managers::transcription::TranscriptionManager;
use crate::settings::{get_settings, PostProcessProvider};
use crate::untertitel::{
    erkennung::{zeitursprung, AudioErkennung, Erkennungsfolge},
    Sitzung, Steuerung,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Condvar, Mutex, OnceLock,
};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, State};
use tauri_specta::Event;

#[derive(Clone, Copy, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UntertitelQuelle {
    Mikrofon,
    Systemton,
}

#[derive(Clone, Serialize, Deserialize, Type)]
pub struct UntertitelText {
    pub sprache: String,
    pub text: String,
}
#[derive(Clone, Copy, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UntertitelStand {
    Vorlaeufig,
    Endgueltig,
}

/// Nutzlast lva.untertitel/1, Ereignisname in der App: `untertitel`.
#[derive(Clone, Serialize, Deserialize, Type, Event)]
pub struct Untertitel {
    pub strom: String,
    pub epoche: u64,
    pub nr: u64,
    pub von_ms: u64,
    pub bis_ms: u64,
    pub quelle: UntertitelText,
    pub ziel: UntertitelText,
    pub stand: UntertitelStand,
}
impl From<crate::live_uebersetzung::Untertitel> for Untertitel {
    fn from(e: crate::live_uebersetzung::Untertitel) -> Self {
        Self {
            strom: e.strom,
            epoche: e.epoche,
            nr: e.nr,
            von_ms: e.von_ms,
            bis_ms: e.bis_ms,
            quelle: UntertitelText {
                sprache: e.quelle.sprache,
                text: e.quelle.text,
            },
            ziel: UntertitelText {
                sprache: e.ziel.sprache,
                text: e.ziel.text,
            },
            stand: match e.stand {
                Stand::Vorlaeufig => UntertitelStand::Vorlaeufig,
                Stand::Endgueltig => UntertitelStand::Endgueltig,
            },
        }
    }
}
#[derive(Clone, Serialize, Deserialize, Type, Event)]
pub struct UntertitelFehler {
    pub strom: String,
    pub code: String,
}
/// Opt-in-Messwerte ohne Inhalte: Satzende auf der Audiozeitachse bis zur Ausgabe.
#[derive(Clone, Serialize, Deserialize, Type, Event)]
pub struct UntertitelLatenz {
    pub strom: String,
    pub nr: u64,
    pub sprache: String,
    pub latenz_ms: u64,
    pub ziel_erreicht: bool,
}

struct GemeinsamerLauf {
    sitzung: Mutex<Sitzung>,
    abbruch: Arc<AtomicBool>,
    audio_fehler: AtomicBool,
    folge: Mutex<Erkennungsfolge>,
    wecken: Condvar,
    strom: String,
    start: OnceLock<Instant>,
    capture_start: Instant,
    messen: bool,
    app: AppHandle,
}
impl GemeinsamerLauf {
    fn emit(&self, e: crate::live_uebersetzung::Untertitel) {
        if self.messen && e.stand == Stand::Endgueltig {
            let ms = self
                .start
                .get()
                .map_or(0, |start| start.elapsed().as_millis() as u64)
                .saturating_sub(e.bis_ms);
            let _ = UntertitelLatenz {
                strom: e.strom.clone(),
                nr: e.nr,
                sprache: e.ziel.sprache.clone(),
                latenz_ms: ms,
                ziel_erreicht: ms <= 1500,
            }
            .emit(&self.app);
        }
        let _ = Untertitel::from(e).emit(&self.app);
    }
    fn stoppen(&self) {
        // Dieselbe Sperre wie Ausgabe/Annahme: nach Rückkehr kein spätes Ereignis.
        self.sitzung
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .stoppen();
        self.abbruch.store(true, Ordering::Release);
        self.wecken.notify_all();
    }
    fn fehler(&self, code: &str) {
        let mut s = self.sitzung.lock().unwrap_or_else(|e| e.into_inner());
        if !self.abbruch.swap(true, Ordering::AcqRel) {
            s.stoppen();
            let _ = UntertitelFehler {
                strom: self.strom.clone(),
                code: code.into(),
            }
            .emit(&self.app);
        }
        self.wecken.notify_all();
    }
    fn aktiv(&self) -> bool {
        !self.abbruch.load(Ordering::Acquire)
    }
}
enum Capture {
    Mikrofon(MeetingMicCapture),
    Systemton(LoopbackCapture),
}
impl Capture {
    fn had_error(&self) -> bool {
        match self {
            Self::Mikrofon(c) => c.had_error(),
            Self::Systemton(c) => c.had_error(),
        }
    }
    fn stoppen(self) {
        match self {
            Self::Mikrofon(c) => c.stop(),
            Self::Systemton(c) => {
                c.stop();
            }
        }
    }
}
struct Lauf {
    gemeinsam: Arc<GemeinsamerLauf>,
    aufnahme: Option<std::thread::JoinHandle<()>>,
}
impl Drop for Lauf {
    fn drop(&mut self) {
        self.gemeinsam.stoppen();
        if let Some(h) = self.aufnahme.take() {
            let _ = h.join();
        }
        // Native Inferenz kann nicht unterbrochen werden. Ihre Threads laufen
        // aus; der gestoppte Besitzer verwirft jedes Ergebnis unter seiner Sperre.
    }
}
#[derive(Default)]
pub struct UntertitelState(Mutex<Steuerung<Lauf>>);

struct Lokal {
    app: AppHandle,
    provider: PostProcessProvider,
    ziel: Ziel,
    key: String,
    abbruch: Arc<AtomicBool>,
}
impl Lokal {
    fn waehlen(app: &AppHandle) -> Result<Self, &'static str> {
        let settings = get_settings(app);
        let server = app
            .try_state::<Arc<LocalLlmServer>>()
            .ok_or("no_local_model")?;
        let status = server.status();
        let running = if status.phase == LocalLlmPhase::Ready {
            status.model_id.as_deref().zip(status.port)
        } else {
            None
        };
        let (provider, ziel, key) =
            crate::reader_live::route(&settings, running).map_err(|_| "no_local_model")?;
        Ok(Self {
            app: app.clone(),
            provider,
            ziel,
            key,
            abbruch: Arc::new(AtomicBool::new(false)),
        })
    }
}
impl Uebersetzer for Lokal {
    fn route(&self) -> Route {
        if self.ziel.ist_lokal() {
            Route::Lokal
        } else {
            Route::Extern
        }
    }
    fn uebersetzen(&mut self, a: &Auftrag) -> Result<String, Fehler> {
        if self.abbruch.load(Ordering::Acquire) {
            return Err(Fehler::Abgeschlossen);
        }
        // Festes Ziel für die gesamte Sitzung. Kein erneutes Auflösen des aktiven
        // Anbieters, kein ensure_local, keine CLI, kein Rückfall.
        if !self.ziel.ist_lokal() {
            return Err(Fehler::NichtLokal);
        }
        let quelle = AppFreigabeQuelle::aus_app(&self.app).map_err(|_| Fehler::Uebersetzung)?;
        tauri::async_runtime::block_on(uebersetzen_lokal(
            &quelle,
            &self.ziel,
            &self.provider,
            self.key.clone(),
            &self.abbruch,
            a,
        ))
    }
}

/// Gemeinsamer Versand für Desktop und synthetischen Prüfstand ohne Tauri/Mikrofon.
pub(crate) async fn uebersetzen_lokal(
    quelle: &impl crate::llm_versand::FreigabeQuelle,
    ziel: &Ziel,
    provider: &PostProcessProvider,
    key: String,
    abbruch: &AtomicBool,
    a: &Auftrag,
) -> Result<String, Fehler> {
    if !ziel.ist_lokal() {
        return Err(Fehler::NichtLokal);
    }
    let quellen = Quellen::keine();
    let versand = crate::llm_versand::versenden(
        quelle,
        ziel,
        &quellen,
        Anfrage {
            zweck: crate::managers::usage::Purpose::Translation,
            anbieter: provider,
            api_key: key,
            inhalt: Inhalt::ChatBegrenzt {
                max_bytes: 64 * 1024,
                chat: ChatInhalt {
                    nutzer: crate::translator::translation_prompt(a.zielsprache(), a.text()),
                    system: None,
                    schema: None,
                    reasoning_effort: Some("none".into()),
                    reasoning: None,
                },
            },
        },
    );
    let antwort = tokio::select! {
        biased;
        _ = async {
            while !abbruch.load(Ordering::Acquire) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        } => return Err(Fehler::Abgeschlossen),
        r = tokio::time::timeout(Duration::from_secs(30), versand) => r,
    }
    .map_err(|_| Fehler::Uebersetzung)?
    .map_err(|_| Fehler::Uebersetzung)?;
    let text = antwort.text.as_deref().map(str::trim).unwrap_or_default();
    if antwort.abgeschnitten || text.is_empty() {
        return Err(Fehler::Uebersetzung);
    }
    Ok(text.to_owned())
}

fn starten(
    app: AppHandle,
    quelle: UntertitelQuelle,
    ziele: Vec<String>,
    sprache: String,
    lokal: Lokal,
) -> Result<Lauf, &'static str> {
    if sprache.trim().is_empty()
        || ziele.is_empty()
        || ziele.len() > 8
        || ziele.iter().any(|s| s.trim().is_empty() || s.len() > 32)
        || sprache.len() > 32
    {
        return Err("invalid_input");
    }
    let tm = app
        .try_state::<Arc<TranscriptionManager>>()
        .ok_or("recognition_unavailable")?
        .inner()
        .clone();
    if get_settings(&app).selected_model.trim().is_empty() {
        return Err("recognition_unavailable");
    }
    if !tm.is_model_loaded() {
        tm.initiate_model_load();
    }
    let factory = meeting_vad_factory(&app).ok_or("vad_unavailable")?;
    let vad = factory().map_err(|_| "vad_unavailable")?;
    let profil = CacheProfil {
        modellrevision: format!(
            "{}|{}",
            lokal.ziel.basis_url().unwrap_or_default(),
            lokal.ziel.modell()
        ),
        kontext: String::new(),
        prompt_version: "translator/1".into(),
    };
    let strom = ulid::Ulid::new().to_string();
    let sitzung =
        Sitzung::neu(strom.clone(), sprache.clone(), ziele, profil).map_err(|_| "invalid_input")?;
    let g = Arc::new(GemeinsamerLauf {
        sitzung: Mutex::new(sitzung),
        abbruch: lokal.abbruch.clone(),
        audio_fehler: AtomicBool::new(false),
        folge: Mutex::new(Erkennungsfolge::default()),
        wecken: Condvar::new(),
        strom,
        start: OnceLock::new(),
        capture_start: Instant::now(),
        messen: std::env::var_os("LVA_UNTERTITEL_LATENZ").is_some(),
        app: app.clone(),
    });
    let mut lauf = Lauf {
        gemeinsam: g.clone(),
        aufnahme: None,
    };
    let (tx, rx) = mpsc::sync_channel::<Vec<i16>>(256);
    let f = g.clone();
    let feed = move |samples: &[i16], qpc: Option<u64>| {
        f.start.get_or_init(|| {
            zeitursprung(
                Instant::now(),
                crate::audio_toolkit::audio::loopback::qpc_now_100ns(),
                qpc,
                f.capture_start,
            )
        });
        if f.aktiv() && tx.try_send(samples.to_vec()).is_err() {
            f.audio_fehler.store(true, Ordering::Release);
        }
    };
    let capture = match quelle {
        UntertitelQuelle::Mikrofon => {
            let f = g.clone();
            Capture::Mikrofon(
                MeetingMicCapture::start(
                    get_settings(&app).selected_microphone,
                    Arc::new(move |_| f.audio_fehler.store(true, Ordering::Release)),
                    feed,
                )
                .map_err(|_| "capture_failed")?,
            )
        }
        UntertitelQuelle::Systemton => {
            Capture::Systemton(LoopbackCapture::start(feed).map_err(|_| "capture_failed")?)
        }
    };
    let c = g.clone();
    lauf.aufnahme = Some(
        std::thread::Builder::new()
            .name("untertitel-aufnahme".into())
            .spawn(move || {
                while c.aktiv() {
                    if c.audio_fehler.load(Ordering::Acquire) {
                        c.fehler("audio_overflow");
                        break;
                    }
                    if capture.had_error() {
                        c.fehler("capture_failed");
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                capture.stoppen();
            })
            .map_err(|_| "worker_failed")?,
    );
    let d = g.clone();
    std::thread::Builder::new()
        .name("untertitel-vad".into())
        .spawn(move || {
            let mut erkennung = AudioErkennung::neu(vad);
            let uhr = Instant::now();
            while d.aktiv() {
                let jetzt = || uhr.elapsed().as_millis() as u64;
                let fenster = match rx.recv_timeout(Duration::from_millis(30)) {
                    Ok(audio) => erkennung.push(&audio, jetzt()),
                    Err(mpsc::RecvTimeoutError::Timeout) => erkennung.pause(jetzt()),
                    Err(_) => break,
                };
                let mut folge = d.folge.lock().unwrap_or_else(|e| e.into_inner());
                for f in fenster {
                    if folge.push(f).is_err() {
                        drop(folge);
                        d.fehler("recognition_overflow");
                        return;
                    }
                }
                d.wecken.notify_all();
            }
        })
        .map_err(|_| "worker_failed")?;
    let r = g.clone();
    std::thread::Builder::new()
        .name("untertitel-asr".into())
        .spawn(move || {
            while r.aktiv() {
                let fenster = {
                    let mut q = r.folge.lock().unwrap_or_else(|e| e.into_inner());
                    loop {
                        if !r.aktiv() {
                            return;
                        }
                        if let Some(f) = q.pop() {
                            break f;
                        }
                        q = r
                            .wecken
                            .wait_timeout(q, Duration::from_millis(100))
                            .unwrap_or_else(|e| e.into_inner())
                            .0;
                    }
                };
                if !tm.is_model_loaded() {
                    tm.initiate_model_load();
                }
                let warten = Instant::now();
                while r.aktiv() && tm.is_loading() && warten.elapsed() < Duration::from_secs(90) {
                    std::thread::sleep(Duration::from_millis(100));
                }
                if !r.aktiv() {
                    return;
                }
                if !tm.is_model_loaded() {
                    r.fehler("recognition_unavailable");
                    return;
                }
                let text = match tm.transcribe_untertitel(
                    fenster
                        .segment
                        .samples
                        .iter()
                        .map(|&s| s as f32 / 32768.0)
                        .collect(),
                    &sprache,
                ) {
                    Ok(t) => t,
                    Err(_) => {
                        r.fehler("recognition_failed");
                        return;
                    }
                };
                let e = Erkennung {
                    epoche: 0,
                    kennung: fenster.segment.offset_ms + 1,
                    von_ms: fenster.segment.offset_ms,
                    bis_ms: fenster.segment.vad_end_ms,
                    text,
                    stand: if fenster.endgueltig {
                        Stand::Endgueltig
                    } else {
                        Stand::Vorlaeufig
                    },
                };
                let result = r
                    .sitzung
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .eingang(e, |e| r.emit(e));
                if let Err(code) = result {
                    if r.aktiv() {
                        r.fehler(code);
                    }
                    return;
                }
            }
        })
        .map_err(|_| "worker_failed")?;
    let u = g;
    std::thread::Builder::new()
        .name("untertitel-uebersetzung".into())
        .spawn(move || {
            let mut lokal = lokal;
            while u.aktiv() {
                let jobs = {
                    let mut s = u.sitzung.lock().unwrap_or_else(|e| e.into_inner());
                    let jobs = s.auftraege(&lokal);
                    s.ausgeben(|e| u.emit(e));
                    jobs
                };
                let jobs = match jobs {
                    Ok(j) => j,
                    Err(_) => {
                        u.fehler("translation_failed");
                        return;
                    }
                };
                if jobs.is_empty() {
                    std::thread::sleep(Duration::from_millis(20));
                }
                for a in jobs {
                    if !u.aktiv() {
                        return;
                    }
                    let ergebnis = a.ausfuehren(&mut lokal);
                    let failed = ergebnis.is_err();
                    let angenommen = u
                        .sitzung
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .annehmen(&a, ergebnis, |e| u.emit(e));
                    if failed && angenommen {
                        u.fehler("translation_failed");
                        return;
                    }
                }
            }
        })
        .map_err(|_| "worker_failed")?;
    Ok(lauf)
}

#[tauri::command]
#[specta::specta]
pub fn untertitel_starten(
    app: AppHandle,
    state: State<'_, UntertitelState>,
    quelle: UntertitelQuelle,
    ziele: Vec<String>,
    quellsprache: Option<String>,
) -> Result<(), String> {
    crate::untertitel::pruefe_quelle(
        matches!(quelle, UntertitelQuelle::Systemton),
        std::env::consts::OS,
    )
    .map_err(str::to_owned)?;
    let mut slot = state.0.lock().unwrap_or_else(|e| e.into_inner());
    let lokal = Lokal::waehlen(&app);
    slot.starten(lokal.is_ok(), || {
        starten(
            app,
            quelle,
            ziele,
            quellsprache.unwrap_or_else(|| "auto".into()),
            lokal?,
        )
    })
    .map_err(str::to_owned)
}

#[tauri::command]
#[specta::specta]
pub fn untertitel_stoppen(state: State<'_, UntertitelState>) {
    // Drop noch unter der Befehlssperre: ein paralleler Start wartet auf Capture-Stopp.
    drop(state.0.lock().unwrap_or_else(|e| e.into_inner()).stoppen());
}
