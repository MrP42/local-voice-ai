//! Der Sync-Zyklus: dirty Objekte versiegeln und pushen, dann seit dem Cursor
//! pullen und anwenden. Ein Lauf zur Zeit; Auslöser sind der Takt (60 s), ein
//! Anstoß aus der Oberfläche (entprellt) und der Start.

use super::account::{self, SyncConfig};
use super::client::{HubClient, HubError, PullResponse, PushObject, PushResult, RemoteObject};
use super::collect::{self, LocalObject};
use super::ledger::{self, Entry, Ledger};
use super::{blobs, book_files, books, crypto};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::Notify;

/// Objekte je Push. Klein gehalten, weil der Hub je `superseded` das volle
/// Serverobjekt (bis `collect::HUB_MAX_PAYLOAD`) zurückgibt; die Antwort ist
/// damit nach oben begrenzt (siehe `curl::MAX_OUT`).
pub const PUSH_BATCH: usize = 16;
/// Der Hub nimmt 512 KiB je Anfrage; darunter bleiben, sonst blockieren zwei
/// grosse Seiten den ganzen Abgleich.
const PUSH_BATCH_BYTES: usize = 400 * 1024;
/// Obergrenze fuer Pull-Seiten je Lauf: ein Server, der bei `more=true` den
/// Cursor nicht bewegt, darf keinen Endloslauf ausloesen.
const PULL_MAX_PAGES: usize = 500;
const PULL_LIMIT: u32 = 100;
const TICK: Duration = Duration::from_secs(60);
const DEBOUNCE: Duration = Duration::from_secs(2);
/// Bytes, die ein Lauf für Prüfsummen neuer Bibliotheksdateien lesen darf.
const HASH_BUDGET: u64 = 4 * 1024 * 1024 * 1024;
/// Klartext-Bytes, die ein Lauf hochlädt; der Rest folgt im nächsten Takt.
const UPLOAD_BUDGET: u64 = 256 * 1024 * 1024;
/// Bytes, die ein Lauf herunterlädt (mindestens eine Datei).
const DOWNLOAD_BUDGET: u64 = 256 * 1024 * 1024;
/// Ab so vielen gleichzeitig verschwundenen Objekten einer Sammlung, von der
/// lokal nichts übrig ist, greift die Löschbremse.
const MASS_DELETE_MIN: usize = 3;
/// Ereignis mit den Fortschritts-Schlüsseln, die ein anderes Gerät gelöscht hat.
pub const EVENT_PROGRESS_REMOVED: &str = "sync-progress-removed";

/// Ereignis an die Oberfläche nach jedem Lauf, der etwas geändert hat.
pub const EVENT_CHANGED: &str = "sync-changed";
/// Ereignis nach jedem Lauf mit dem neuen Status.
pub const EVENT_STATUS: &str = "sync-status";

#[derive(Serialize, Deserialize, Clone, Debug, Default, specta::Type)]
pub struct SyncStatus {
    pub connected: bool,
    pub user_email: Option<String>,
    pub device_name: Option<String>,
    pub hub_url: Option<String>,
    pub running: bool,
    pub last_success_ms: Option<f64>,
    pub last_error: Option<String>,
    /// Objekte, die lokal geändert und noch nicht bestätigt sind.
    pub pending: u32,
    pub dead_letters: u32,
    /// Der Hub trägt Objekte mit einem anderen Schlüssel (Passwort geändert?).
    pub key_mismatch: bool,
    /// Anzahl synchronisierter Seiten laut Ledger.
    pub pages: u32,
    /// Einträge, die nur auf diesem Gerät bleiben (lva#400 U5).
    #[serde(default)]
    pub nur_lokal: u32,
    /// Eine Anmeldung wartet auf die Entscheidung über lokale Daten (lva#400 U1).
    #[serde(default)]
    pub anmeldung_offen: bool,
    /// Ein Token-Widerruf am Hub steht noch aus (lva#400 U10).
    #[serde(default)]
    pub widerruf_offen: bool,
    /// Ein Übergang ist angehalten (z. B. Sicherung nicht lesbar, lva#400 U11).
    #[serde(default)]
    pub uebergang_fehler: Option<String>,
    /// Unklare Löschungen: Schlüssel Sammlung/Kennung, die gezeigte Kontorevision und,
    /// soweit lesbar, der Titel. Beide Entscheidungen binden an diese Revision.
    #[serde(default)]
    pub zur_entscheidung: Vec<LoeschEntscheidung>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, specta::Type, PartialEq)]
pub struct LoeschEntscheidung {
    pub schluessel: String,
    /// Kontorevision, über die entschieden wird.
    pub revision: i64,
    /// Titel aus dem entschlüsselten Abruf dieses Kontos; nur im Speicher.
    pub titel: Option<String>,
}

/// Titel je Eintrag, an Konto und Revision gebunden (lva#1312). Nur im Speicher.
#[derive(Default)]
struct Titelstand {
    konto: String,
    eintraege: BTreeMap<String, (i64, Option<String>)>,
}

/// Die Liste zur Entscheidung aus dem Ledger. Ein Titel gilt nur für dasselbe Konto
/// und dieselbe Revision.
fn entscheidungen(led: &Ledger, titel: &Titelstand) -> Vec<LoeschEntscheidung> {
    led.zur_entscheidung
        .iter()
        .filter_map(|k| {
            let revision = led.angezeigte_revision(k)?;
            let titel = (led.konto.as_deref() == Some(titel.konto.as_str()))
                .then(|| titel.eintraege.get(k))
                .flatten()
                .filter(|(r, _)| *r == revision)
                .and_then(|(_, t)| t.clone());
            Some(LoeschEntscheidung {
                schluessel: k.clone(),
                revision,
                titel,
            })
        })
        .collect()
}

pub struct SyncEngine {
    status: Mutex<SyncStatus>,
    titel: Mutex<Titelstand>,
    run_lock: tokio::sync::Mutex<()>,
    notify: Notify,
    /// Wartezeiten fehlgeschlagener Dateien beim nächsten Lauf verwerfen: beim
    /// App-Start und bei „Jetzt abgleichen“. Sonst wartet eine Datei nach einem
    /// behobenen Hub-Fehler bis zu 6 Stunden.
    retry_files: std::sync::atomic::AtomicBool,
}

impl Default for SyncEngine {
    fn default() -> Self {
        Self {
            status: Mutex::new(SyncStatus::default()),
            titel: Mutex::new(Titelstand::default()),
            run_lock: tokio::sync::Mutex::new(()),
            notify: Notify::new(),
            retry_files: std::sync::atomic::AtomicBool::new(true),
        }
    }
}

fn now_ms() -> f64 {
    chrono::Utc::now().timestamp_millis() as f64
}

impl SyncEngine {
    /// Beim nächsten Lauf alle Dateien sofort erneut versuchen.
    pub fn retry_files_now(&self) {
        self.retry_files
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    fn take_retry_files(&self) -> bool {
        self.retry_files
            .swap(false, std::sync::atomic::Ordering::SeqCst)
    }

    pub fn status(&self) -> SyncStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn set_status(&self, f: impl FnOnce(&mut SyncStatus)) {
        if let Ok(mut s) = self.status.lock() {
            f(&mut s);
        }
    }

    /// Konto-Datei und Ledger nur wechseln, wenn kein Lauf mehr schreibt:
    /// Login/Logout halten diese Sperre, solange sie Dateien ersetzen.
    pub async fn account_guard(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.run_lock.lock().await
    }

    /// Anstoß aus der Oberfläche oder nach einem lokalen Schreiben.
    pub fn touch(&self) {
        self.notify.notify_one();
    }

    /// Status aus der Konto-Datei ableiten (beim Start, nach Login/Logout).
    pub fn refresh_from_config(&self, app: &AppHandle) {
        let cfg = account::load(app);
        let led = ledger::load(app);
        self.set_status(|s| {
            s.connected = cfg.is_some();
            s.user_email = cfg.as_ref().map(|c| c.user_email.clone());
            s.device_name = cfg.as_ref().map(|c| c.device_name.clone());
            s.hub_url = cfg.as_ref().map(|c| c.url.clone());
            s.dead_letters = led.dead.len() as u32;
            s.zur_entscheidung = if cfg.is_some() {
                entscheidungen(&led, &self.titel.lock().unwrap_or_else(|e| e.into_inner()))
            } else {
                Vec::new()
            };
            s.nur_lokal = super::uebernahme::nur_lokal_anzahl(app);
            s.anmeldung_offen = super::uebernahme::anmeldung_offen(app);
            s.widerruf_offen = super::uebernahme::widerruf_offen(app);
            s.pages = led
                .objects
                .keys()
                .filter(|k| k.starts_with("page/"))
                .count() as u32;
            if cfg.is_none() {
                s.last_error = None;
                s.pending = 0;
                s.key_mismatch = false;
            }
        });
    }

    /// Ein vollständiger Lauf. Läuft nie doppelt; ein zweiter Aufruf wartet.
    pub async fn run_once(&self, app: &AppHandle) -> SyncStatus {
        let _guard = self.run_lock.lock().await;
        // Offener Übergang (lva#400 U11): erst fortsetzen, solange offen kein Zyklus.
        if super::uebernahme::uebergang_offen(app) {
            let app2 = app.clone();
            let fehler = match tauri::async_runtime::spawn_blocking(move || {
                super::uebernahme::wiederanlauf(&app2)
            })
            .await
            {
                Ok(Ok(_)) => None,
                Ok(Err(e)) => Some(e),
                Err(e) => Some(e.to_string()),
            };
            self.refresh_from_config(app);
            self.set_status(|s| s.uebergang_fehler = fehler);
            if super::uebernahme::uebergang_offen(app) {
                let status = self.status();
                let _ = app.emit(EVENT_STATUS, status.clone());
                return status;
            }
        }
        let Some(cfg) = account::load(app) else {
            self.refresh_from_config(app);
            return self.status();
        };
        self.set_status(|s| s.running = true);
        let _ = app.emit(EVENT_STATUS, self.status());
        let result = cycle(app, &cfg).await;
        let liste = {
            let kennung = super::uebernahme_kern::konto_kennung(cfg.user_id, &cfg.url);
            let mut titel = self.titel.lock().unwrap_or_else(|e| e.into_inner());
            if titel.konto != kennung {
                *titel = Titelstand {
                    konto: kennung,
                    ..Default::default()
                };
            }
            if let Ok(outcome) = &result {
                titel.eintraege.extend(outcome.titel.clone());
            }
            let led = ledger::load(app);
            titel.eintraege.retain(|k, _| led.zur_entscheidung.contains(k));
            entscheidungen(&led, &titel)
        };
        self.set_status(|s| {
            s.running = false;
            s.zur_entscheidung = liste;
            s.connected = true;
            s.user_email = Some(cfg.user_email.clone());
            s.device_name = Some(cfg.device_name.clone());
            s.hub_url = Some(cfg.url.clone());
        });
        // Dokumentenablage (D4): eigener Lauf; ihr Fehler hält den übrigen Abgleich nicht auf.
        let result = match result {
            Ok(outcome) => match super::ablage::lauf_app(app, &cfg).await {
                Ok(_) => Ok(outcome),
                Err(HubError::Unauthorized) => Err(HubError::Unauthorized),
                // Der Fehler steht im Zustand der Ablage (`ablage_sync_stand`), nicht im Takt.
                Err(_) => {
                    log::warn!("Sync: Ablage-Lauf nicht abgeschlossen");
                    Ok(outcome)
                }
            },
            Err(e) => Err(e),
        };
        match result {
            Ok(outcome) => {
                self.set_status(|s| {
                    s.last_success_ms = Some(now_ms());
                    s.last_error = outcome.warning.clone();
                    s.pending = outcome.pending;
                    s.dead_letters = outcome.dead_letters;
                    s.key_mismatch = outcome.key_mismatch;
                    s.pages = outcome.pages;
                });
                if !outcome.removed.is_empty() {
                    let _ = app.emit(EVENT_PROGRESS_REMOVED, outcome.removed.clone());
                }
                if !outcome.kollisionen.is_empty() {
                    // Markierte Kennung im Konto aufgetaucht (lva#400 U5): Übergang
                    // `kollision`, danach liest der nächste Lauf die Kontofassung ein.
                    let (app2, cfg2, k) = (app.clone(), cfg.clone(), outcome.kollisionen.clone());
                    let r = tauri::async_runtime::spawn_blocking(move || {
                        super::uebernahme::kollision_aufloesen(&app2, &cfg2, &k)
                    })
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r);
                    match r {
                        Ok(()) => self.touch(),
                        Err(e) => self.set_status(|s| s.uebergang_fehler = Some(e)),
                    }
                }
                if outcome.changed {
                    let _ = app.emit(EVENT_CHANGED, ());
                }
            }
            Err(HubError::Unauthorized) => {
                // Token widerrufen (Gerät im Portal abgemeldet): lokal abmelden,
                // die Daten bleiben. Vorher die Herkunft festhalten (lva#400 U6).
                if let Err(e) = super::uebernahme::herkunft_schreiben(app, &cfg) {
                    log::warn!("Sync: Herkunft nicht geschrieben: {e}");
                }
                account::remove(app);
                self.refresh_from_config(app);
                self.set_status(|s| s.last_error = Some(HubError::Unauthorized.to_string()));
            }
            Err(e) => {
                self.set_status(|s| s.last_error = Some(e.to_string()));
            }
        }
        let status = self.status();
        let _ = app.emit(EVENT_STATUS, status.clone());
        status
    }
}

/// Hintergrundschleife: Takt oder Anstoß, dann entprellt ein Lauf.
pub fn start(app: AppHandle) {
    // Abo-Relay fuer das Buch-Gespraech: eigener, schneller Takt (lva#320).
    super::booktalk_relay::start(app.clone());
    tauri::async_runtime::spawn(async move {
        let engine = app.state::<SyncEngine>();
        engine.refresh_from_config(&app);
        // Erster Lauf kurz nach dem Start, nicht blockierend. Ein ausstehender
        // Token-Widerruf wird vorher nachgeholt (lva#400 U10).
        tokio::time::sleep(Duration::from_secs(5)).await;
        super::uebernahme::widerruf_nachholen(&app).await;
        loop {
            engine.run_once(&app).await;
            tokio::select! {
                _ = tokio::time::sleep(TICK) => {}
                _ = engine.notify.notified() => {
                    tokio::time::sleep(DEBOUNCE).await;
                }
            }
        }
    });
}

struct Outcome {
    changed: bool,
    pending: u32,
    dead_letters: u32,
    key_mismatch: bool,
    pages: u32,
    /// Lauf gelungen, aber eine Datei ließ sich nicht hoch- oder herunterladen.
    warning: Option<String>,
    /// Fortschritts-Schlüssel, die ein anderes Gerät gelöscht hat.
    removed: Vec<String>,
    /// Nur lokal markierte Seiten/Bücher, die im Konto aufgetaucht sind (lva#400 U5).
    kollisionen: std::collections::BTreeSet<String>,
    /// Titel der Einträge zur Entscheidung aus diesem Lauf (Revision, Titel).
    titel: BTreeMap<String, (i64, Option<String>)>,
}

/// Sammlungen, deren lokale Löschung als Grabstein zum Hub geht.
const TOMBSTONED: [&str; 5] = [
    collect::COLLECTION_PAGE,
    books::COLLECTION_BOOK,
    books::COLLECTION_PROGRESS,
    books::COLLECTION_BOOKMARK,
    book_files::COLLECTION_BOOK_FILE,
];

fn is_library(collection: &str) -> bool {
    matches!(
        collection,
        books::COLLECTION_BOOK | books::COLLECTION_PROGRESS | books::COLLECTION_BOOKMARK
    )
}

async fn cycle(app: &AppHandle, cfg: &SyncConfig) -> Result<Outcome, HubError> {
    let key = cfg.key().map_err(HubError::Other)?;
    let client = HubClient::new(&cfg.url, &cfg.token);
    let mut led = ledger::load_streng(app).map_err(HubError::Other)?;
    // Kontobindung (lva#400 U6): ein Ledger eines anderen Kontos gilt als leer.
    let kennung = super::uebernahme_kern::konto_kennung(cfg.user_id, &cfg.url);
    if led.konto.as_deref().is_some_and(|k| k != kennung) {
        log::warn!("Sync: Ledger gehört zu einem anderen Konto, wird neu begonnen");
        led = ledger::Ledger::default();
    }
    led.konto = Some(kennung);
    // Beschädigte Markierung: kein Zyklus (sonst würden gesperrte Daten hochladbar).
    let markiert = super::uebernahme::data(app)
        .and_then(|d| super::uebernahme_kern::nur_lokal_laden(&d))
        .map_err(HubError::Other)?;
    // Fassungsseiten gehören zu ihrem Buch: ist das Buch nur lokal, sind es auch sie.
    // Bücher mit unterbrochener endgültiger Löschung ruhen samt Seiten, Fortschritt,
    // Lesezeichen und Dateien, bis die Person das Löschen im Papierkorb erneut bestätigt
    // (lva#1312): nichts geht hinaus, nichts kommt herein, kein Grabstein. Sie wirken
    // dazu nur in diesem Lauf wie nur lokale Einheiten (nie gespeichert) und lösen nie
    // eine Kontokollision aus. Ist die Liste nicht lesbar, hält der Lauf an.
    let korb = crate::library::sync_root(app)
        .map_err(HubError::Other)?
        .join(books::TRASH);
    let (ruhend_seiten, abmeldungen) = {
        let _guard = crate::library::sync_lock();
        let ruhend = books::ruhende_loeschungen(app).map_err(HubError::Other)?;
        let abmeldungen =
            crate::library_layout::abmeldungen_streng(&korb).map_err(HubError::Other)?;
        (ruhend, abmeldungen)
    };
    let ruhend: std::collections::BTreeSet<String> = ruhend_seiten.keys().cloned().collect();
    let nur_lokal = lauf_sperre(&markiert, &ruhend_seiten);
    // Streng und in jedem Lauf (lva#1312 B8): ein zerstörter Index hält den Lauf an,
    // auch ohne Sperren; ein Neuaufbau aus den Ordnern könnte Seiten-Grabsteine auslösen.
    let seite_buch: std::collections::BTreeMap<String, String> =
        crate::commands::pages::load_index_streng(app)
            .map_err(HubError::Other)?
            .pages
            .into_iter()
            .filter_map(|p| p.buch.map(|b| (p.id, b)))
            .collect();
    if app.state::<SyncEngine>().take_retry_files()
        && (!led.failed.is_empty() || !led.dead.is_empty())
    {
        led.failed.clear();
        // Abgewiesene Objekte ebenfalls neu versuchen: Grenzen und zugelassene
        // Sammlungen des Hubs ändern sich mit Updates. Bleibt der Grund, wird
        // das Objekt im selben Lauf wieder als abgewiesen vermerkt.
        led.dead.clear();
        // Sofort sichern: bricht dieser Lauf früh ab, gilt der Neuversuch trotzdem.
        ledger::save(app, &led).map_err(HubError::Other)?;
    }
    let mut warning: Option<String> = None;

    // ---- Sammeln ---------------------------------------------------------
    let (mut locals, held_pages) = collect::collect(app).map_err(HubError::Other)?;
    // Bibliothek: Prüfsummen großer Dateien gehören nicht auf den Executor.
    let (lib, book_files_local) = {
        let app2 = app.clone();
        let mut files = std::mem::take(&mut led.files);
        let (device_id, device_name) = (cfg.device_id.clone(), cfg.device_name.clone());
        let (lib, extra, files) = tauri::async_runtime::spawn_blocking(move || {
            let mut budget = HASH_BUDGET;
            let lib = books::collect_library(&app2, &key, &mut files, &mut budget);
            // Notizen, Anhänge, Transkript (lva#365 P3) aus dem restlichen Budget.
            let extra = book_files::collect(&app2, &key, &device_id, &device_name, &mut budget);
            (lib, extra, files)
        })
        .await
        .map_err(|e| HubError::Other(e.to_string()))?;
        led.files = files;
        (
            lib.map_err(HubError::Other)?,
            extra.map_err(HubError::Other)?,
        )
    };
    if let Some(w) = lib.warnings.first().or(book_files_local.warnings.first()) {
        warning = Some(w.clone());
    }
    // Nur auf diesem Gerät (lva#400 U5): nicht senden, nicht hochladen, aber als vorhanden
    // zählen (nie Grabstein).
    let mut lib = lib;
    let mut book_files_local = book_files_local;
    let mut nur_lokal_vorhanden: Vec<String> = Vec::new();
    if !nur_lokal.ist_leer() {
        let mut raus = |objs: &mut Vec<LocalObject>| {
            objs.retain(|o| {
                // Auch Fortschritte/Lesezeichen von Fassungsseiten eines nur lokalen Buchs.
                let bleibt =
                    nur_lokal.betrifft_mit_buch(o.collection, &o.id, &o.value, &seite_buch);
                if bleibt {
                    nur_lokal_vorhanden.push(ledger::key(o.collection, &o.id));
                }
                !bleibt
            })
        };
        raus(&mut locals);
        raus(&mut lib.objects);
        raus(&mut book_files_local.objects);
    }

    // ---- Dateien hochladen ----------------------------------------------
    // Ein Buch geht erst zum Hub, wenn alle seine Dateien in der Ablage
    // abgeschlossen sind (Spec: „Reihenfolge beim Hochladen“).
    let mut blocked: HashSet<String> = lib.held.clone().into_iter().collect();
    let mut dirty_books: Vec<(&LocalObject, u64)> = lib
        .objects
        .iter()
        .filter(|o| o.collection == books::COLLECTION_BOOK)
        .filter(|o| {
            let h = collect::hash(&o.value);
            led.is_dirty(o.collection, &o.id, &h) && !led.is_dead(o.collection, &o.id, &h)
        })
        .map(|o| {
            let missing = lib
                .uploads
                .get(&o.id)
                .map(|ups| {
                    ups.iter()
                        .filter(|u| !led.uploaded.contains(&u.blob.blob))
                        .map(|u| u.blob.size)
                        .sum()
                })
                .unwrap_or(0);
            (o, missing)
        })
        .collect();
    // Kleine Bücher zuerst: sie erscheinen sofort auf dem anderen Gerät.
    dirty_books.sort_by_key(|(_, missing)| *missing);
    let mut upload_budget = UPLOAD_BUDGET;
    let mut upload_stopped = false;
    for (book, _) in dirty_books {
        let uploads = lib.uploads.get(&book.id).cloned().unwrap_or_default();
        for u in uploads {
            if led.uploaded.contains(&u.blob.blob) {
                continue;
            }
            if upload_stopped || led.backing_off(&u.blob.blob, now_ms()) {
                blocked.insert(book.id.clone());
                break;
            }
            match blobs::upload(
                &client,
                &key,
                cfg.user_id,
                &u.blob.blob,
                &u.source,
                u.blob.size,
                u.stamp.as_ref(),
                &mut upload_budget,
            )
            .await
            {
                Ok(blobs::Upload::Done) => {
                    led.uploaded.insert(u.blob.blob.clone());
                    led.failed.remove(&u.blob.blob);
                }
                Ok(blobs::Upload::Later) => {
                    blocked.insert(book.id.clone());
                    upload_stopped = upload_budget == 0;
                    break;
                }
                Err(HubError::Unauthorized) => return Err(HubError::Unauthorized),
                Err(e) => {
                    log::warn!("Sync: Datei von {} nicht hochgeladen: {e}", book.id);
                    warning = Some(format!("Datei nicht hochgeladen: {e}"));
                    blocked.insert(book.id.clone());
                    // Geänderte Datei: Prüfsumme im nächsten Lauf neu.
                    if let blobs::Source::File(p) = &u.source {
                        led.files.remove(&p.to_string_lossy().into_owned());
                    }
                    let text = e.to_string();
                    if text.contains("nicht erreichbar") || text.contains("quota_exceeded") {
                        // Netz weg oder Ablage voll: in diesem Lauf nichts mehr.
                        upload_stopped = true;
                    } else {
                        // Nur diese Datei ruht eine Weile, die anderen laufen.
                        led.note_failure(&u.blob.blob, now_ms());
                    }
                    break;
                }
            }
        }
        ledger::save(app, &led).map_err(HubError::Other)?;
    }
    // Dateien im Buch-Ordner (lva#365 P3): erst der Inhalt, dann der Datensatz.
    let mut blocked_files: HashSet<String> = HashSet::new();
    for o in &book_files_local.objects {
        let h = collect::hash(&o.value);
        if !led.is_dirty(o.collection, &o.id, &h) || led.is_dead(o.collection, &o.id, &h) {
            continue;
        }
        let Some(u) = book_files_local.uploads.get(&o.id) else {
            continue;
        };
        if led.uploaded.contains(&u.blob.blob) {
            continue;
        }
        if upload_stopped || led.backing_off(&u.blob.blob, now_ms()) {
            blocked_files.insert(o.id.clone());
            continue;
        }
        match blobs::upload(
            &client,
            &key,
            cfg.user_id,
            &u.blob.blob,
            &u.source,
            u.blob.size,
            u.stamp.as_ref(),
            &mut upload_budget,
        )
        .await
        {
            Ok(blobs::Upload::Done) => {
                led.uploaded.insert(u.blob.blob.clone());
                led.failed.remove(&u.blob.blob);
            }
            Ok(blobs::Upload::Later) => {
                blocked_files.insert(o.id.clone());
                upload_stopped = upload_budget == 0;
            }
            Err(HubError::Unauthorized) => return Err(HubError::Unauthorized),
            Err(e) => {
                // Der Fehlertext kann einen Pfad enthalten: nur in die Statusanzeige.
                log::warn!("Sync: Datei {} nicht hochgeladen", o.id);
                warning = Some(format!("Datei nicht hochgeladen: {e}"));
                blocked_files.insert(o.id.clone());
                let text = e.to_string();
                if text.contains("nicht erreichbar") || text.contains("quota_exceeded") {
                    upload_stopped = true;
                } else {
                    led.note_failure(&u.blob.blob, now_ms());
                }
            }
        }
        ledger::save(app, &led).map_err(HubError::Other)?;
    }
    let pending: u32 = blocked
        .iter()
        .filter(|id| {
            lib.objects.iter().any(|o| {
                o.collection == books::COLLECTION_BOOK
                    && &o.id == *id
                    && led.is_dirty(o.collection, &o.id, &collect::hash(&o.value))
            })
        })
        .count() as u32
        + blocked_files.len() as u32;
    // Lokal geschützte Objekte: eingehende Änderungen und Löschungen mit derselben
    // Kennung (z. B. Fortschritt desselben Buchs im Konto) bleiben draußen.
    let geschuetzt: HashSet<String> = nur_lokal_vorhanden.iter().cloned().collect();
    // Zurückgehaltene Bücher, Seiten und Dateien gelten nicht als gelöscht.
    let mut present: HashSet<String> = nur_lokal_vorhanden
        .into_iter()
        .chain(
            blocked
                .iter()
                .map(|id| ledger::key(books::COLLECTION_BOOK, id)),
        )
        .chain(
            held_pages
                .iter()
                .map(|id| ledger::key(collect::COLLECTION_PAGE, id)),
        )
        .collect();
    present.extend(
        book_files_local
            .present
            .iter()
            .chain(blocked_files.iter())
            .map(|id| ledger::key(book_files::COLLECTION_BOOK_FILE, id)),
    );
    // Ruhende Bücher (lva#1312): Buch und Seiten gelten als vorhanden, auch wenn ihre
    // Ordner schon halb gelöscht sind; erst die bestätigte Löschung meldet sie ab.
    present.extend(ruhend_vorhanden(&ruhend_seiten, &seite_buch));
    // Solange ein Buch ruht, entstehen keine Grabsteine für Buchdateien, Fortschritte
    // und Lesezeichen: ihr Fehlen kann vom halb gelöschten Ordner kommen (lva#1312 B8).
    present.extend(abhaengige_halten(led.objects.keys(), !ruhend.is_empty()));
    if book_files_local.hold_all {
        // Ein Buch-Ordner war unlesbar: in diesem Lauf keine Grabsteine für Dateien.
        let prefix = format!("{}/", book_files::COLLECTION_BOOK_FILE);
        present.extend(
            led.objects
                .keys()
                .filter(|k| k.starts_with(&prefix))
                .cloned(),
        );
    }
    locals.extend(
        book_files_local
            .objects
            .into_iter()
            .filter(|o| !blocked_files.contains(&o.id)),
    );
    locals.extend(
        lib.objects
            .into_iter()
            .filter(|o| !(o.collection == books::COLLECTION_BOOK && blocked.contains(&o.id))),
    );

    let hub = AppAbgleich {
        app,
        client: &client,
        cfg,
        key: &key,
    };
    let sperren = Sperren {
        abmeldungen: &abmeldungen,
        ruhend: &ruhend,
        ruhend_seiten: &ruhend_seiten,
        markiert: &markiert,
        nur_lokal: &nur_lokal,
        seite_buch: &seite_buch,
        geschuetzt: &geschuetzt,
        locals: &locals,
        present: &present,
    };
    let mut stand = Stand {
        pending,
        warning,
        ..Default::default()
    };
    abgleichen(&hub, cfg, &key, &mut led, sperren, &mut stand).await?;
    let Stand {
        mut changed,
        pending,
        key_mismatch,
        mut warning,
        removed,
        kollisionen,
        titel,
    } = stand;
    if key_mismatch {
        let mut outcome = finish(app, led, changed, pending, true, warning, removed);
        outcome.titel = titel;
        return Ok(outcome);
    }
    {
        let _guard = crate::library::sync_lock();
        for (buch, abmeldung) in &abmeldungen {
            if !ruhend.contains(buch)
                && led
                    .get(books::COLLECTION_BOOK, buch)
                    .is_some_and(|e| e.deleted)
                && led
                    .gehalten
                    .iter()
                    .all(|k| led.zur_entscheidung.contains(k))
                && led.rueckkehr.is_empty()
            {
                abmeldung.entfernen(&korb).map_err(HubError::Other)?;
            }
        }
    }

    // ---- Dateien herunterladen -------------------------------------------
    // Was andere Geräte gemeldet haben und hier fehlt: Text und Cover zuerst,
    // Hörbuchteile in Portionen über mehrere Läufe. Eine Datei, die nicht
    // ankommt, ruht eine Weile; die übrigen laufen weiter.
    let wanted = books::wanted(app).map_err(HubError::Other)?;
    let mut download_budget = DOWNLOAD_BUDGET;
    for w in wanted {
        if led.backing_off(&w.blob.blob, now_ms()) {
            continue;
        }
        if w.blob.size > download_budget && download_budget < DOWNLOAD_BUDGET {
            break; // mindestens eine Datei je Lauf, auch eine große
        }
        let target = books::download_target(&w);
        let sha = match blobs::download(
            &client,
            &key,
            cfg.user_id,
            &w.blob.blob,
            w.blob.size,
            &target,
        )
        .await
        {
            Ok(sha) => sha,
            Err(HubError::Unauthorized) => return Err(HubError::Unauthorized),
            Err(e) => {
                log::warn!("Sync: Datei für {} nicht geladen: {e}", w.book_id);
                warning = Some(format!("Datei nicht geladen: {e}"));
                led.note_failure(&w.blob.blob, now_ms());
                if e.to_string().contains("nicht erreichbar") {
                    break;
                }
                continue;
            }
        };
        download_budget = download_budget.saturating_sub(w.blob.size);
        let ledger_key = ledger::key(books::COLLECTION_BOOK, &w.book_id);
        let before = books::local_hash(
            app,
            &key,
            books::COLLECTION_BOOK,
            &w.book_id,
            &mut led.files,
        )
        .map_err(HubError::Other)?;
        match books::finish_download(app, &w, &cfg.device_name) {
            Ok(placed) => {
                // Die Prüfsumme ist bekannt: nicht noch einmal einlesen.
                if let Some(path) = placed {
                    if let Ok((size, mtime_ms)) = blobs::stat_of(&path) {
                        led.files.insert(
                            path.to_string_lossy().into_owned(),
                            blobs::FileStamp {
                                size,
                                mtime_ms,
                                sha256: sha,
                            },
                        );
                    }
                }
            }
            Err(e) => {
                log::warn!("Sync: Datei für {} nicht abgelegt: {e}", w.book_id);
                warning = Some(format!("Datei nicht abgelegt: {e}"));
                led.note_failure(&w.blob.blob, now_ms());
                continue;
            }
        }
        led.uploaded.insert(w.blob.blob.clone());
        led.failed.remove(&w.blob.blob);
        // Ein gesicherter Stand bleibt gesichert: die geladene Datei ist
        // keine lokale Änderung.
        let after = books::local_hash(
            app,
            &key,
            books::COLLECTION_BOOK,
            &w.book_id,
            &mut led.files,
        )
        .map_err(HubError::Other)?;
        if let Some(e) = led.objects.get_mut(&ledger_key) {
            if before.as_deref() == Some(e.hash.as_str()) {
                e.hash = after.unwrap_or_default();
            }
        }
        changed = true;
        ledger::save(app, &led).map_err(HubError::Other)?;
    }
    // Dateien im Buch-Ordner (lva#365 P3), im selben Budget.
    for w in book_files::wanted(app).map_err(HubError::Other)? {
        if led.backing_off(&w.blob.blob, now_ms()) {
            continue;
        }
        // Wie bei den Büchern: mindestens eine Datei je Lauf, auch über dem Budget, sonst
        // käme eine große Datei nie an.
        if w.blob.size > download_budget && download_budget < DOWNLOAD_BUDGET {
            break;
        }
        let target = book_files::download_target(&w);
        match blobs::download(
            &client,
            &key,
            cfg.user_id,
            &w.blob.blob,
            w.blob.size,
            &target,
        )
        .await
        {
            Ok(_) => {}
            Err(HubError::Unauthorized) => return Err(HubError::Unauthorized),
            Err(e) => {
                log::warn!("Sync: Datei für {} nicht geladen: {e}", w.book_id);
                warning = Some(format!("Datei nicht geladen: {e}"));
                led.note_failure(&w.blob.blob, now_ms());
                if e.to_string().contains("nicht erreichbar") {
                    break;
                }
                continue;
            }
        }
        download_budget = download_budget.saturating_sub(w.blob.size);
        match book_files::finish_download(&w, &cfg.device_name) {
            Ok(_) => {
                led.uploaded.insert(w.blob.blob.clone());
                led.failed.remove(&w.blob.blob);
                changed = true;
            }
            Err(e) => {
                log::warn!("Sync: Datei für {} nicht abgelegt: {e}", w.book_id);
                warning = Some(format!("Datei nicht abgelegt: {e}"));
                led.note_failure(&w.blob.blob, now_ms());
            }
        }
        ledger::save(app, &led).map_err(HubError::Other)?;
    }
    let mut outcome = finish(app, led, changed, pending, key_mismatch, warning, removed);
    outcome.kollisionen = kollisionen;
    outcome.titel = titel;
    Ok(outcome)
}

trait Abgleich {
    async fn push(&self, device: &str, objekte: &[PushObject])
        -> Result<Vec<PushResult>, HubError>;
    async fn pull(&self, seit: i64) -> Result<PullResponse, HubError>;
    fn speichern(&self, led: &Ledger) -> Result<(), HubError>;
    fn anwenden(
        &self,
        remote: &RemoteObject,
        led: &mut Ledger,
        entfernt: &mut Vec<String>,
    ) -> Result<bool, HubError>;
}

struct AppAbgleich<'a> {
    app: &'a AppHandle,
    client: &'a HubClient,
    cfg: &'a SyncConfig,
    key: &'a [u8; crypto::KEY_LEN],
}

impl Abgleich for AppAbgleich<'_> {
    async fn push(
        &self,
        device: &str,
        objekte: &[PushObject],
    ) -> Result<Vec<PushResult>, HubError> {
        self.client.push(device, objekte).await
    }

    async fn pull(&self, seit: i64) -> Result<PullResponse, HubError> {
        self.client.pull(seit, PULL_LIMIT).await
    }

    fn speichern(&self, led: &Ledger) -> Result<(), HubError> {
        ledger::save(self.app, led).map_err(HubError::Other)
    }

    fn anwenden(
        &self,
        remote: &RemoteObject,
        led: &mut Ledger,
        entfernt: &mut Vec<String>,
    ) -> Result<bool, HubError> {
        settle(self.app, self.cfg, self.key, remote, led, entfernt).map_err(HubError::Other)
    }
}

type Abmeldungen = BTreeMap<String, crate::library_layout::Abmeldung>;

struct Sperren<'a> {
    abmeldungen: &'a Abmeldungen,
    ruhend: &'a BTreeSet<String>,
    ruhend_seiten: &'a BTreeMap<String, Vec<String>>,
    markiert: &'a super::uebernahme_kern::NurLokal,
    nur_lokal: &'a super::uebernahme_kern::NurLokal,
    seite_buch: &'a BTreeMap<String, String>,
    geschuetzt: &'a HashSet<String>,
    locals: &'a [LocalObject],
    present: &'a HashSet<String>,
}

#[derive(Default)]
struct Stand {
    changed: bool,
    pending: u32,
    key_mismatch: bool,
    warning: Option<String>,
    removed: Vec<String>,
    kollisionen: BTreeSet<String>,
    /// Einträge zur Entscheidung: Kontorevision und, wenn lesbar, Titel (nur im
    /// Speicher, nie im Log; lva#1312).
    titel: BTreeMap<String, (i64, Option<String>)>,
}

/// Anzeigename eines Eintrags zur Entscheidung, soweit der Inhalt ihn trägt.
fn titel_von(collection: &str, wert: &serde_json::Value) -> Option<String> {
    let text = match collection {
        "book_file" => wert["path"].as_str(),
        _ => wert["title"].as_str(),
    }?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.chars().take(120).collect())
}

async fn abgleichen(
    hub: &impl Abgleich,
    cfg: &SyncConfig,
    key: &[u8; crypto::KEY_LEN],
    led: &mut Ledger,
    sperren: Sperren<'_>,
    stand: &mut Stand,
) -> Result<(), HubError> {
    let Sperren {
        abmeldungen,
        ruhend,
        ruhend_seiten,
        markiert,
        nur_lokal,
        seite_buch,
        geschuetzt,
        locals,
        present,
    } = sperren;
    let my_key_id = crypto::key_id(key);
    let buch_gesperrt = |collection: &str, id: &str| {
        (collection == "page"
            && (nur_lokal.einheit_gesperrt(id, seite_buch)
                || seite_buch.get(id).is_some_and(|b| ruhend.contains(b))))
            || (collection == books::COLLECTION_BOOK && ruhend.contains(id))
            || (collection == "page" && ruhend_seiten.values().any(|s| s.iter().any(|p| p == id)))
    };
    // ---- Push -----------------------------------------------------------
    let by_key: HashMap<String, &LocalObject> = locals
        .iter()
        .map(|o| (ledger::key(o.collection, &o.id), o))
        .collect();

    // Eine zwischenzeitlich wieder vorhandene lokale Fassung schützen.
    // Eine offene Entscheidung bleibt bis zur ausdrücklichen Wahl gesperrt.
    let mut to_push: Vec<(PushObject, String)> = Vec::new(); // (Objekt, Hash)
    for o in locals {
        let k = ledger::key(o.collection, &o.id);
        if led.zur_entscheidung.contains(&k)
            || led.senden.contains(&k)
            || (o.collection == "book" && led.rueckkehr.contains(&o.id))
        {
            continue;
        }
        let h = collect::hash(&o.value);
        if !led.is_dirty(o.collection, &o.id, &h) || led.is_dead(o.collection, &o.id, &h) {
            continue;
        }
        let plain = collect::canonical(&o.value);
        if plain.len() > collect::MAX_PLAINTEXT {
            led.mark_dead(o.collection, &o.id, &h, "too_large");
            continue;
        }
        let base = led
            .get(o.collection, &o.id)
            .map(|e| e.revision)
            .unwrap_or(0);
        let sealed = crypto::seal(
            key,
            &crypto::aad(cfg.user_id, o.collection, &o.id),
            plain.as_bytes(),
        )
        .map_err(HubError::Other)?;
        to_push.push((
            PushObject {
                collection: o.collection.to_string(),
                object_id: o.id.clone(),
                base_revision: base,
                payload: sealed,
                key_id: my_key_id.clone(),
                deleted: false,
                blob_refs: None,
            },
            h,
        ));
    }
    // Lokal verschwundene Objekte → Grabstein.
    let gone: Vec<(String, String, Entry)> = led
        .objects
        .iter()
        .filter(|(k, e)| !e.deleted && !by_key.contains_key(*k) && !present.contains(*k))
        .filter_map(|(k, e)| {
            let (c, id) = k.split_once('/')?;
            TOMBSTONED
                .contains(&c)
                .then(|| (c.to_string(), id.to_string(), e.clone()))
        })
        .collect();
    // Löschbremse: verschwindet eine ganze Bibliotheks-Sammlung auf einmal
    // (neues Datenverzeichnis, zurückgesetzter Fortschritt), ist das ein
    // Unfall und keine Absicht. Dann keine Grabsteine.
    let mut braked: HashSet<String> = HashSet::new();
    for c in [
        books::COLLECTION_BOOK,
        books::COLLECTION_PROGRESS,
        books::COLLECTION_BOOKMARK,
    ] {
        let gone_n = gone.iter().filter(|(gc, _, _)| gc == c).count();
        let left = locals.iter().filter(|o| o.collection == c).count()
            + present
                .iter()
                .filter(|k| k.starts_with(&format!("{c}/")))
                .count();
        if gone_n >= MASS_DELETE_MIN && left == 0 {
            log::warn!("Sync: {gone_n} Objekte in {c} lokal verschwunden, keine Grabsteine");
            stand.warning = Some(format!(
                "{gone_n} Einträge ({c}) fehlen lokal; nichts wurde auf anderen Geräten gelöscht"
            ));
            braked.insert(c.to_string());
        }
    }
    // Dateien im Buch-Ordner (lva#365 P3) verschwinden absichtlich mit ihrem Buch oder
    // wenn ihr Grabstein verfällt. Fehlen dagegen alle Bücher (Unfall), bleiben auch ihre
    // Dateien auf den anderen Geräten.
    if braked.contains(books::COLLECTION_BOOK) {
        braked.insert(book_files::COLLECTION_BOOK_FILE.to_string());
    }
    for (c, id, e) in gone {
        let k = ledger::key(&c, &id);
        if led.zur_entscheidung.contains(&k)
            || braked.contains(&c)
            || nur_lokal.sperrt_eingang(&c, &id)
        {
            continue;
        }
        // Nach einer Konfliktantwort geht „Löschen senden“ gegen die Revision, die
        // die Person gesehen hat, nicht erneut gegen die alte Löschbasis.
        let base_revision = led.kontostand.get(&k).copied().unwrap_or(e.revision);
        to_push.push((
            PushObject {
                collection: c,
                object_id: id,
                base_revision,
                payload: String::new(),
                key_id: my_key_id.clone(),
                deleted: true,
                blob_refs: None,
            },
            String::new(),
        ));
    }

    // Die Löschbasis bleibt bis zur Bestätigung erhalten. Auch ein Abruf
    // nach einem Absturz darf einen wartenden Eintrag nicht wiederherstellen.
    let (abhaengig, erst): (Vec<_>, Vec<_>) = to_push
        .into_iter()
        .partition(|(o, _)| abhaengiger_grabstein(o));
    let buchgraeber: Vec<String> = erst
        .iter()
        .filter(|(o, _)| o.deleted && o.collection == books::COLLECTION_BOOK)
        .map(|(o, _)| o.object_id.clone())
        .collect();
    // Fehlt einem abgemeldeten Buch die bestätigte Löschung und geht in diesem Lauf
    // auch kein Grabstein für es hinaus (keine Buchbasis, Löschbremse, offene
    // Entscheidung), steht noch nicht fest, ob das Konto es lebendig hält. Seine
    // Kinder warten dann auf eine eigene Entscheidung statt vor dem Abruf zu gehen.
    let (abhaengig, warten): (Vec<_>, Vec<_>) = abhaengig.into_iter().partition(|(o, _)| {
        let k = ledger::key(&o.collection, &o.object_id);
        led.senden.contains(&k)
            || !ohne_buchbasis(abmeldungen, ruhend, led, &buchgraeber, &o.collection, &o.object_id)
    });
    for (o, _) in warten {
        led.zur_entscheidung
            .insert(ledger::key(&o.collection, &o.object_id));
    }
    if !buchgraeber.is_empty() || !led.rueckkehr.is_empty() {
        for (o, _) in &abhaengig {
            led.gehalten
                .insert(ledger::key(&o.collection, &o.object_id));
        }
    }
    for (phase, to_push) in [erst, abhaengig].into_iter().enumerate() {
        if phase == 1 {
            // Der Zustand nach Phase 0 ist bereits auf der Platte. Auch ohne
            // neuen Buch-Grabstein kann hier eine Gegenrevision ausstehen.
            match nach_buchgrab(
                to_push.is_empty(),
                &buchgraeber,
                led,
                !led.rueckkehr.is_empty(),
            ) {
                NachBuchgrab::Senden => {}
                NachBuchgrab::Halten => {
                    stand.pending += to_push.len() as u32;
                    break;
                }
                NachBuchgrab::Vergessen => {
                    gegenrevision(hub, cfg, key, led, abmeldungen, &mut stand.titel).await?;
                    stand.pending += led.gehalten.len() as u32;
                    break;
                }
            }
        }
        let mut chunks: Vec<&[(PushObject, String)]> = Vec::new();
        let mut start = 0;
        let mut bytes = 0;
        for (i, (o, _)) in to_push.iter().enumerate() {
            let size = o.payload.len() + 200;
            if i > start && (i - start >= PUSH_BATCH || bytes + size > PUSH_BATCH_BYTES) {
                chunks.push(&to_push[start..i]);
                start = i;
                bytes = 0;
            }
            bytes += size;
        }
        if start < to_push.len() {
            chunks.push(&to_push[start..]);
        }
        for chunk in chunks {
            let objs: Vec<PushObject> = chunk.iter().map(|(o, _)| o.clone()).collect();
            let results = hub.push(&cfg.device_id, &objs).await?;
            for r in results {
                let Some((sent, h)) = chunk
                    .iter()
                    .find(|(o, _)| o.collection == r.collection && o.object_id == r.object_id)
                else {
                    continue;
                };
                match r.outcome.as_str() {
                    "accepted" => {
                        led.set(
                            &sent.collection,
                            &sent.object_id,
                            Entry {
                                revision: r.revision,
                                hash: h.clone(),
                                deleted: sent.deleted,
                            },
                        );
                    }
                    "superseded" => match r.current {
                        Some(remote) => {
                            if remote.collection != sent.collection
                                || remote.object_id != sent.object_id
                            {
                                return Err(HubError::Other(
                                    "Konfliktantwort für anderes Objekt".into(),
                                ));
                            }
                            if remote.key_id != my_key_id {
                                stand.pending += 1;
                                stand.key_mismatch = true;
                                return hub.speichern(led);
                            }
                            // Auch Konfliktantworten erreichen ein ruhendes Buch nicht, weder
                            // das Buch selbst noch Fortschritt, Lesezeichen oder Buchdateien
                            // daran (lva#1312 B6).
                            if konflikt_gesperrt(
                                buch_gesperrt(&remote.collection, &remote.object_id),
                                nur_lokal,
                                geschuetzt,
                                seite_buch,
                                &remote,
                                &|r| decrypt(key, cfg, r).ok(),
                            ) {
                                stand.pending += 1;
                                continue;
                            }
                            let k = ledger::key(&sent.collection, &sent.object_id);
                            if buch_kehrt_zurueck(sent, &remote) {
                                // Vor dem ersten lokalen Schreiben sichern: selbst wenn
                                // das Buch schon wieder da ist, bleibt die Zuordnung fällig.
                                led.rueckkehr.insert(sent.object_id.clone());
                                hub.speichern(led)?;
                            }
                            if abhaengiger_grabstein(sent)
                                && !remote.deleted
                                && (led.gehalten.contains(&k) || led.senden.contains(&k))
                            {
                                // Eine neue Bearbeitung seit der Löschbasis braucht eine
                                // eigene Entscheidung. Keine Löschung auf neuer Basis; die
                                // Entscheidung bindet an die neue Kontorevision.
                                led.senden.remove(&k);
                                led.kontostand.insert(k.clone(), remote.revision);
                                let titel = decrypt(key, cfg, &remote)
                                    .ok()
                                    .and_then(|v| titel_von(&remote.collection, &v));
                                stand.titel.insert(k.clone(), (remote.revision, titel));
                                led.zur_entscheidung.insert(k);
                                continue;
                            }
                            if hub.anwenden(&remote, led, &mut stand.removed)? {
                                stand.changed = true;
                            }
                        }
                        None => {
                            // Die Löschbasis einer wartenden Löschung nie auf 0 setzen.
                            if sent.deleted
                                && (sent.collection == "book"
                                    || led
                                        .gehalten
                                        .contains(&ledger::key(&sent.collection, &sent.object_id)))
                            {
                                stand.pending += 1;
                                continue;
                            }
                            // Server kennt das Objekt nicht (mehr): nächster Lauf mit Basis 0.
                            led.set(
                                &sent.collection,
                                &sent.object_id,
                                Entry {
                                    revision: 0,
                                    hash: String::new(),
                                    deleted: false,
                                },
                            );
                            stand.pending += 1;
                        }
                    },
                    "rejected" => {
                        led.mark_dead(
                            &sent.collection,
                            &sent.object_id,
                            h,
                            r.reason.as_deref().unwrap_or("rejected"),
                        );
                    }
                    _ => {
                        // retry / unbekannt: beim nächsten Lauf erneut.
                        stand.pending += 1;
                    }
                }
            }
            hub.speichern(led)?;
        }
    }

    // ---- Pull -----------------------------------------------------------
    // Was ein Lauf für ein ruhendes Buch zurückhielt, kommt nach, sobald es nicht
    // mehr ruht (lva#1312 B7).
    let (bleibt, nachholen) = nachholen_planen(&led.nachholen, ruhend);
    led.nachholen = bleibt;
    // Einmal alles neu einlesen: früher übersprungene Objekte kommen so an.
    // Bekannte Stände werden dabei nicht erneut angewendet (keine Konfliktkopien).
    let rescanning = neu_einlesen(led, nachholen);
    let mut since = led.cursor;
    let mut reset_done = false;
    let mut pages_seen = 0usize;
    'pull: loop {
        pages_seen += 1;
        if pages_seen > PULL_MAX_PAGES {
            return Err(HubError::Other(
                "Pull ohne Ende: zu viele Seiten in einem Lauf".into(),
            ));
        }
        let page = match hub.pull(since).await {
            Ok(p) => p,
            Err(HubError::CursorExpired) if since > 0 && !reset_done => {
                reset_done = true;
                since = 0;
                continue;
            }
            Err(e) => return Err(e),
        };
        if page.more && page.cursor <= since {
            return Err(HubError::Other(
                "Pull ohne Fortschritt: Cursor bewegt sich nicht".into(),
            ));
        }
        for remote in &page.objects {
            // Das Relay hat seinen eigenen Takt und Cursor (booktalk_relay.rs).
            if remote.collection == super::booktalk_relay::COLLECTION {
                continue;
            }
            // Die Ablage hat ihren eigenen Lauf mit eigenen Cursorn (sync::ablage).
            if super::ablage::ist_ablage(&remote.collection) {
                continue;
            }
            let k = ledger::key(&remote.collection, &remote.object_id);
            if !remote.deleted && remote.key_id != my_key_id {
                stand.key_mismatch = true;
                break 'pull; // Cursor bleibt stehen, bis der Schlüssel passt
            }
            if led
                .objects
                .get(&k)
                .is_some_and(|e| (rescanning || e.deleted) && e.revision >= remote.revision)
            {
                continue; // beim Neueinlesen bekannt oder bereits gelöscht
            }
            if remote.device_id == cfg.device_id
                && led
                    .get(&remote.collection, &remote.object_id)
                    .is_some_and(|e| e.revision == remote.revision)
            {
                continue; // eigene, schon bestätigte Änderung
            }
            // Markierter Schlüssel (lva#400 U5): weder anwenden noch verbuchen. Eine
            // markierte Seite oder ein markiertes Buch im Konto ist eine Kollision.
            // Abhängige Objekte (Fortschritt, Lesezeichen, Buchdateien) einer nur lokalen
            // Einheit ebenfalls: sie würden lokale Stände überschreiben und nach einer
            // Kollision als Grabsteine zurückkehren (Review lva#412). Freigegebene
            // Einheiten lesen sie beim Neueinlesen (rescan) nach.
            if abhaengig_gesperrt(nur_lokal, geschuetzt, seite_buch, remote, &|r| {
                decrypt(key, cfg, r).ok()
            }) {
                continue;
            }
            if nur_lokal.sperrt_eingang(&remote.collection, &remote.object_id)
                || buch_gesperrt(&remote.collection, &remote.object_id)
            {
                if !remote.deleted
                    && matches!(remote.collection.as_str(), "page" | "book")
                    && markiert.einheiten.contains(&remote.object_id)
                {
                    stand.kollisionen.insert(remote.object_id.clone());
                }
                continue;
            }
            if led.zur_entscheidung.contains(&k) {
                continue;
            }
            // „Behalten“ galt einer bestimmten Kontorevision. Eine andere (neuere
            // Fassung oder ein inzwischen eingetroffener Grabstein) wird nicht von
            // selbst angewendet: kein Austragen einer lokal wieder angelegten Fassung.
            if let Some(&gesehen) = led.behalten_rev.get(&k) {
                if remote.revision != gesehen {
                    let deleted = remote.deleted;
                    led.set(
                        &remote.collection,
                        &remote.object_id,
                        Entry {
                            revision: remote.revision,
                            hash: if deleted {
                                String::new()
                            } else {
                                remote_hash(key, cfg, remote)
                            },
                            deleted,
                        },
                    );
                    if !deleted {
                        let titel = decrypt(key, cfg, remote)
                            .ok()
                            .and_then(|v| titel_von(&remote.collection, &v));
                        stand.titel.insert(k.clone(), (remote.revision, titel));
                        led.zur_entscheidung.insert(k);
                    }
                    continue;
                }
            }
            if led.gehalten.contains(&k) || led.senden.contains(&k) {
                // Ein zweites Gerät kann die Löschung schon bestätigt haben.
                // Nur die Bestätigung verbuchen, niemals lokale Inhalte löschen.
                if remote.deleted
                    && led
                        .objects
                        .get(&k)
                        .is_some_and(|e| e.revision < remote.revision)
                    && !by_key.contains_key(&k)
                    && !present.contains(&k)
                {
                    led.set(
                        &remote.collection,
                        &remote.object_id,
                        Entry {
                            revision: remote.revision,
                            hash: String::new(),
                            deleted: true,
                        },
                    );
                }
                continue;
            }
            if remote.collection == "book"
                && buchgraeber.contains(&remote.object_id)
                && led
                    .get("book", &remote.object_id)
                    .is_none_or(|e| !e.deleted)
            {
                // Offene Buchlöschung oder bereits verarbeitete Gegenrevision.
                if remote.deleted
                    && led
                        .get("book", &remote.object_id)
                        .is_some_and(|e| e.revision < remote.revision)
                {
                    led.set(
                        "book",
                        &remote.object_id,
                        Entry {
                            revision: remote.revision,
                            hash: String::new(),
                            deleted: true,
                        },
                    );
                }
                continue;
            }
            // Das zweite Gerät kann eine Fassung melden, die dieses Gerät
            // vor dem Löschen nie im Ledger hatte. Es gibt dann keine Basis
            // für einen automatischen Grabstein und keinen Grund zum Zurückholen.
            if !remote.deleted
                && !led.objects.contains_key(&k)
                && !led.behalten.contains(&k)
                && !by_key.contains_key(&k)
                && !present.contains(&k)
                && abmeldungen.values().any(|a| {
                    !ruhend.contains(&a.buch)
                        && led.get("book", &a.buch).is_none_or(|e| e.deleted)
                        && (remote.collection == "book" && remote.object_id == a.buch
                            || nennt(a, &remote.collection, &remote.object_id))
                })
            {
                led.set(
                    &remote.collection,
                    &remote.object_id,
                    Entry {
                        revision: remote.revision,
                        hash: remote_hash(key, cfg, remote),
                        deleted: false,
                    },
                );
                let titel = decrypt(key, cfg, remote)
                    .ok()
                    .and_then(|v| titel_von(&remote.collection, &v));
                stand.titel.insert(k.clone(), (remote.revision, titel));
                led.zur_entscheidung.insert(k);
                continue;
            }
            // Lokal ungesichert geaendert? Das entscheidet apply_page am
            // frischen Stand unter der Seiten-Sperre und sichert vorher die
            // Konfliktkopie -- ein Schnappschuss vom Zyklusanfang reicht
            // dafuer nicht (Review-Befund 14.09.).
            if hub.anwenden(remote, led, &mut stand.removed)? {
                stand.changed = true;
            }
        }
        led.cursor = page.cursor.max(since);
        since = led.cursor;
        hub.speichern(led)?;
        if !page.more {
            break;
        }
    }

    Ok(())
}

fn finish(
    app: &AppHandle,
    led: Ledger,
    changed: bool,
    pending: u32,
    key_mismatch: bool,
    warning: Option<String>,
    removed: Vec<String>,
) -> Outcome {
    let _ = ledger::save(app, &led);
    Outcome {
        changed,
        pending,
        dead_letters: led.dead.len() as u32,
        key_mismatch,
        pages: led
            .objects
            .keys()
            .filter(|k| k.starts_with("page/"))
            .count() as u32,
        warning,
        removed,
        kollisionen: Default::default(),
        titel: Default::default(),
    }
}

fn remote_hash(key: &[u8; crypto::KEY_LEN], cfg: &SyncConfig, remote: &RemoteObject) -> String {
    if remote.deleted {
        return String::new();
    }
    decrypt(key, cfg, remote)
        .map(|v| collect::hash(&v))
        .unwrap_or_default()
}

pub(super) fn decrypt(
    key: &[u8; crypto::KEY_LEN],
    cfg: &SyncConfig,
    remote: &RemoteObject,
) -> Result<serde_json::Value, String> {
    let plain = crypto::open(
        key,
        &crypto::aad(cfg.user_id, &remote.collection, &remote.object_id),
        &remote.payload,
    )?;
    serde_json::from_slice(&plain).map_err(|e| format!("Objekt unlesbar: {e}"))
}

/// Ein Server-Objekt anwenden und das Ledger fortschreiben. Für die
/// Bibliothek gilt: war der lokale Stand gesichert, ist der Stand NACH dem
/// Anwenden der bestätigte (sonst schickte das Gerät das Zusammengeführte
/// gleich wieder zurück); war er ungesichert, bleibt er dirty und geht beim
/// nächsten Push hinaus.
fn settle(
    app: &AppHandle,
    cfg: &SyncConfig,
    key: &[u8; crypto::KEY_LEN],
    remote: &RemoteObject,
    led: &mut Ledger,
    removed: &mut Vec<String>,
) -> Result<bool, String> {
    if remote.collection == books::COLLECTION_BOOK && books::loeschung_ruht(app, &remote.object_id)
    {
        log::warn!("Sync: Buch übersprungen, eine unterbrochene Löschung wartet auf Bestätigung");
        return Ok(false);
    }
    let synced = led
        .get(&remote.collection, &remote.object_id)
        .map(|e| e.hash.clone());
    let library = is_library(&remote.collection);
    let before = if library {
        books::local_hash(
            app,
            key,
            &remote.collection,
            &remote.object_id,
            &mut led.files,
        )?
    } else {
        None
    };
    let applied = match apply_remote(app, cfg, key, remote, synced.as_deref(), &mut led.files) {
        Ok(a) => a,
        // Ein unbrauchbares Objekt (fremde Kennung, kaputter Verweis) darf
        // den Abgleich nicht anhalten: als gesehen verbuchen, überspringen.
        Err(books::ApplyError::Invalid(e)) => {
            log::warn!(
                "Sync: {}/{} übersprungen: {e}",
                remote.collection,
                remote.object_id
            );
            books::Applied::default()
        }
        // Ablage gerade nicht beschreibbar: Revision NICHT verbuchen, der
        // Lauf bricht ab und versucht es beim nächsten Takt erneut.
        Err(books::ApplyError::Retry(e)) => return Err(e),
    };
    led.uploaded.extend(applied.remote_blobs);
    removed.extend(applied.removed_keys);
    let rh = remote_hash(key, cfg, remote);
    let hash = if library && (before.is_none() || before == synced) {
        books::local_hash(
            app,
            key,
            &remote.collection,
            &remote.object_id,
            &mut led.files,
        )?
        .unwrap_or(rh)
    } else {
        rh
    };
    led.set(
        &remote.collection,
        &remote.object_id,
        Entry {
            revision: remote.revision,
            hash,
            deleted: remote.deleted,
        },
    );
    Ok(applied.changed)
}

/// Ein Server-Objekt lokal anwenden. `synced_hash` ist der zuletzt
/// bestätigte Hash des Objekts; `apply_page` vergleicht damit den FRISCHEN
/// lokalen Stand und sichert ihn bei Abweichung als Konfliktkopie.
fn apply_remote(
    app: &AppHandle,
    cfg: &SyncConfig,
    key: &[u8; crypto::KEY_LEN],
    remote: &RemoteObject,
    synced_hash: Option<&str>,
    files: &mut std::collections::BTreeMap<String, blobs::FileStamp>,
) -> Result<books::Applied, books::ApplyError> {
    let changed = |c: bool| books::Applied {
        changed: c,
        ..Default::default()
    };
    match remote.collection.as_str() {
        collect::COLLECTION_PAGE => {
            if remote.deleted {
                collect::tombstone_page(app, &remote.object_id)?;
                return Ok(changed(true));
            }
            let value = decrypt(key, cfg, remote)?;
            collect::apply_page(
                app,
                &remote.object_id,
                &value,
                synced_hash,
                &cfg.device_name,
            )?;
            Ok(changed(true))
        }
        collect::COLLECTION_SETTINGS => {
            if remote.deleted {
                return Ok(changed(false));
            }
            let value = decrypt(key, cfg, remote)?;
            collect::apply_settings(app, &value)?;
            Ok(changed(true))
        }
        books::COLLECTION_BOOK => {
            let value = (!remote.deleted)
                .then(|| decrypt(key, cfg, remote))
                .transpose()?;
            books::apply_book(
                app,
                key,
                &remote.object_id,
                value.as_ref(),
                synced_hash,
                files,
            )
        }
        books::COLLECTION_PROGRESS | books::COLLECTION_BOOKMARK => {
            let value = (!remote.deleted)
                .then(|| decrypt(key, cfg, remote))
                .transpose()?;
            books::apply_progress(
                app,
                &remote.collection,
                &remote.object_id,
                value.as_ref(),
                synced_hash,
            )
        }
        book_files::COLLECTION_BOOK_FILE => {
            let value = (!remote.deleted)
                .then(|| decrypt(key, cfg, remote))
                .transpose()?;
            book_files::apply(
                app,
                key,
                &remote.object_id,
                value.as_ref(),
                synced_hash,
                &cfg.device_name,
            )
        }
        other => {
            log::warn!("Sync: unbekannte Sammlung {other} übersprungen");
            Ok(changed(false))
        }
    }
}

/// Neueinlesen vorbereiten; liefert, ob dieser Lauf vom Anfang liest und bekannte
/// Stände überspringt. Die einmalige Neueinlese-Regel (`rescan`) vergisst dazu die
/// gesehenen iPhone-Bücher; das Nachholen nach ruhenden Löschungen (lva#1312 B7) setzt
/// nur den Cursor zurück und vergisst nichts, sonst würden schon verarbeitete
/// Fassungen erneut angewendet.
fn neu_einlesen(led: &mut Ledger, nachholen: bool) -> bool {
    let regel = led.rescan < ledger::RESCAN_LEVEL;
    if regel {
        led.rescan = ledger::RESCAN_LEVEL;
        // iPhone-Bücher (`book_<ms>_<hex>`) wurden bisher übersprungen, aber als
        // gesehen verbucht: diese Einträge vergessen, damit sie jetzt ankommen.
        led.objects.retain(|k, e| {
            e.deleted
                || !k
                    .strip_prefix("book/book_")
                    .is_some_and(|rest| rest.contains('_'))
        });
    }
    if regel || nachholen {
        led.cursor = 0;
    }
    regel || nachholen
}

/// Vormerkung, die ein Neueinlesen im selben Lauf auslöst, ohne ein Buch zu nennen.
const NACHHOLEN_GEGENREVISION: &str = "*gegenrevision";

/// Grabstein eines Objekts, das an einem Buch hängen kann (lva#1312 Gegenrevision).
fn abhaengiger_grabstein(o: &PushObject) -> bool {
    o.deleted
        && matches!(
            o.collection.as_str(),
            collect::COLLECTION_PAGE
                | book_files::COLLECTION_BOOK_FILE
                | books::COLLECTION_PROGRESS
                | books::COLLECTION_BOOKMARK
        )
}

/// Ist ein Buch-Grabstein dieses Laufs nicht als gelöscht bestätigt (abgewiesen,
/// später erneut, oder eine neuere Kontofassung kam zurück)?
fn buchgrab_offen(buchgraeber: &[String], led: &Ledger) -> bool {
    buchgraeber.iter().any(|id| {
        !led.get(books::COLLECTION_BOOK, id)
            .is_some_and(|e| e.deleted)
    })
}

/// Was mit den zurückgehaltenen Grabsteinen abhängiger Objekte geschieht, nachdem die
/// Buch-Grabsteine dieses Laufs beantwortet sind (lva#1312 Gegenrevision).
#[derive(Debug, PartialEq, Eq)]
enum NachBuchgrab {
    /// Alle Buch-Grabsteine bestätigt (oder keine): senden.
    Senden,
    /// Ein Buch-Grabstein ist offen (später erneut, abgewiesen): nicht senden, nichts
    /// vergessen; der nächste Lauf entscheidet neu.
    Halten,
    /// Eine neuere Kontofassung kam zurück: gezielt zuordnen und neu einlesen.
    Vergessen,
}

fn nach_buchgrab(
    gehalten_leer: bool,
    buchgraeber: &[String],
    led: &Ledger,
    buch_zurueck: bool,
) -> NachBuchgrab {
    // Die Vormerkung kann aus einem abgebrochenen Lauf stammen, in dem
    // der Buch-Grabstein bereits beantwortet wurde.
    if buch_zurueck {
        NachBuchgrab::Vergessen
    } else if gehalten_leer || !buchgrab_offen(buchgraeber, led) {
        NachBuchgrab::Senden
    } else {
        NachBuchgrab::Halten
    }
}

/// Konfliktantwort auf einen Buch-Grabstein mit einer lebendigen Kontofassung.
fn buch_kehrt_zurueck(gesendet: &PushObject, konto: &RemoteObject) -> bool {
    gesendet.deleted && gesendet.collection == books::COLLECTION_BOOK && !konto.deleted
}

/// Zugehörigkeit eines Grabsteins. Nur bei eindeutigem Bezug zur Gegenrevision
/// darf die bisherige Revision aus dem Ledger verschwinden.
#[derive(PartialEq, Eq)]
enum Zuordnung {
    Zurueck,
    Andere,
    Unklar,
}

fn nennt(a: &crate::library_layout::Abmeldung, c: &str, id: &str) -> bool {
    match c {
        "page" => a.seiten.iter().any(|s| s == id),
        "book_file" => a.dateien.contains(id),
        "progress" => a
            .schluessel
            .iter()
            .any(|s| !s.starts_with("tts.") && books::progress_object_id(s) == id),
        "bookmark" => a
            .schluessel
            .iter()
            .any(|s| s.starts_with("tts.") && books::bookmark_object_id(s) == id),
        _ => false,
    }
}

/// Kind eines abgemeldeten Buchs, dessen Löschung weder bestätigt ist noch in diesem
/// Lauf als Grabstein hinausgeht (lva#1312 Codex 3). Bücher mit Gegenrevision ordnet
/// [`gegenrevision`] zu.
fn ohne_buchbasis(
    abmeldungen: &Abmeldungen,
    ruhend: &BTreeSet<String>,
    led: &Ledger,
    buchgraeber: &[String],
    c: &str,
    id: &str,
) -> bool {
    abmeldungen.values().any(|a| {
        nennt(a, c, id)
            && !ruhend.contains(&a.buch)
            && !led.rueckkehr.contains(&a.buch)
            && !buchgraeber.contains(&a.buch)
            && led
                .get(books::COLLECTION_BOOK, &a.buch)
                .is_none_or(|e| !e.deleted)
    })
}

/// `unlesbar`: Im Konto liegt mindestens ein lebendiges Buch, dessen Inhalt dieses
/// Gerät nicht lesen kann. Seine Seitenliste ist unbekannt, eine Seite gilt dann nie
/// als belegt lose (lva#1312 Codex 2).
fn zuordnen(
    led: &Ledger,
    abmeldungen: &Abmeldungen,
    seiten: &BTreeMap<String, BTreeSet<String>>,
    unlesbar: bool,
    k: &str,
    wert: Option<&serde_json::Value>,
) -> Zuordnung {
    use super::uebernahme_kern::{einheit_von, gueltige_seite, gueltiges_buch};
    let Some((c, id)) = k.split_once('/') else {
        return Zuordnung::Unklar;
    };
    let mut buecher: BTreeSet<&str> = abmeldungen
        .values()
        .filter(|a| nennt(a, c, id))
        .map(|a| a.buch.as_str())
        .collect();
    let einheit = wert.and_then(|v| {
        let passend = match c {
            "progress" => v["key"]
                .as_str()
                .is_some_and(|s| books::progress_object_id(s) == id),
            "bookmark" => v["key"]
                .as_str()
                .is_some_and(|s| books::bookmark_object_id(s) == id),
            "book_file" => crate::buch_dateien::pruefen(id, v).is_ok(),
            "page" => v.get("state").is_some(),
            _ => false,
        };
        passend.then(|| einheit_von(c, id, v)).flatten()
    });
    let bezug = if c == "page" {
        Some(id)
    } else {
        einheit.as_deref()
    };
    if let Some(u) = bezug {
        if gueltiges_buch(u) {
            buecher.insert(u);
        } else if gueltige_seite(u) {
            for a in abmeldungen
                .values()
                .filter(|a| a.seiten.iter().any(|s| s == u))
            {
                buecher.insert(&a.buch);
            }
            if let Some(zuordnung) = seiten.get(u) {
                buecher.extend(zuordnung.iter().map(String::as_str));
            }
        }
    }
    let zurueck = buecher.iter().any(|b| led.rueckkehr.contains(*b));
    let andere = buecher.iter().any(|b| !led.rueckkehr.contains(*b));
    if unlesbar && !zurueck && bezug.is_some_and(gueltige_seite) {
        return Zuordnung::Unklar;
    }
    match (zurueck, andere) {
        (true, false) => Zuordnung::Zurueck,
        (false, true) => Zuordnung::Andere,
        // Bei alten Löschungen fehlen die Fassungslisten. Eine Seite ohne
        // Buchverweis ist dann kein Beleg für einen losen Text.
        (false, false)
            if einheit.as_deref().is_some_and(gueltige_seite)
                && led.rueckkehr.iter().all(|b| abmeldungen.contains_key(b)) =>
        {
            Zuordnung::Andere
        }
        _ => Zuordnung::Unklar,
    }
}

/// Nur lesen: erst nach der letzten Hub-Seite steht fest, welche Buchfassungen
/// eine Seite nennen. Eine neuere Revision ersetzt nie die Löschbasis.
async fn gegenrevision(
    hub: &impl Abgleich,
    cfg: &SyncConfig,
    key: &[u8; crypto::KEY_LEN],
    led: &mut Ledger,
    abmeldungen: &Abmeldungen,
    titel: &mut BTreeMap<String, (i64, Option<String>)>,
) -> Result<(), HubError> {
    let mut werte = BTreeMap::new();
    let key_id = crypto::key_id(key);
    let mut seiten: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut unlesbar = false;
    let mut seit = 0;
    for n in 1..=PULL_MAX_PAGES {
        let page = hub.pull(seit).await?;
        for remote in page.objects {
            let k = ledger::key(&remote.collection, &remote.object_id);
            if remote.deleted || (remote.collection != "book" && !led.gehalten.contains(&k)) {
                continue;
            }
            let wert = (remote.key_id == key_id)
                .then(|| decrypt(key, cfg, &remote).ok())
                .flatten();
            let Some(wert) = wert else {
                // Ein lebendiges Buch ohne lesbare Seitenliste: keine Seite ist belegt lose.
                unlesbar |= remote.collection == "book";
                continue;
            };
            if remote.collection == "book" {
                for s in crate::library_layout::seiten_aus_buch(&wert) {
                    seiten
                        .entry(s)
                        .or_default()
                        .insert(remote.object_id.clone());
                }
            } else if led
                .objects
                .get(&k)
                .is_some_and(|e| e.revision == remote.revision)
            {
                werte.insert(k, wert);
            }
        }
        if !page.more {
            gegenrevision_vorbereiten(led, abmeldungen, &seiten, unlesbar, &werte, titel);
            return hub.speichern(led);
        }
        if page.cursor <= seit || n == PULL_MAX_PAGES {
            return Err(HubError::Other(
                "Gegenrevision: unvollständiger Abruf".into(),
            ));
        }
        seit = page.cursor;
    }
    Err(HubError::Other(
        "Gegenrevision: unvollständiger Abruf".into(),
    ))
}

fn gegenrevision_vorbereiten(
    led: &mut Ledger,
    abmeldungen: &Abmeldungen,
    seiten: &BTreeMap<String, BTreeSet<String>>,
    unlesbar: bool,
    werte: &BTreeMap<String, serde_json::Value>,
    titel: &mut BTreeMap<String, (i64, Option<String>)>,
) {
    for k in led.gehalten.clone() {
        if led.senden.contains(&k) || led.zur_entscheidung.contains(&k) {
            continue;
        }
        match zuordnen(led, abmeldungen, seiten, unlesbar, &k, werte.get(&k)) {
            Zuordnung::Zurueck => {
                led.objects.remove(&k);
                led.gehalten.remove(&k);
                led.dead.remove(&k);
            }
            Zuordnung::Andere => {}
            Zuordnung::Unklar => {
                if let Some(e) = led.objects.get(&k) {
                    let c = k.split_once('/').map_or("", |(c, _)| c);
                    let t = werte.get(&k).and_then(|v| titel_von(c, v));
                    titel.insert(k.clone(), (e.revision, t));
                }
                led.zur_entscheidung.insert(k);
            }
        }
    }
    led.rueckkehr.clear();
    led.nachholen.insert(NACHHOLEN_GEGENREVISION.to_string());
}

/// Ledger-Schlüssel abhängiger Objekte, die in diesem Lauf als vorhanden gelten,
/// weil ein Buch ruht (lva#1312 B8).
fn abhaengige_halten<'a>(
    schluessel: impl Iterator<Item = &'a String>,
    ruht_etwas: bool,
) -> Vec<String> {
    if !ruht_etwas {
        return Vec::new();
    }
    let prefixe = [
        format!("{}/", book_files::COLLECTION_BOOK_FILE),
        "progress/".to_string(),
        "bookmark/".to_string(),
    ];
    schluessel
        .filter(|k| prefixe.iter().any(|p| k.starts_with(p.as_str())))
        .cloned()
        .collect()
}

/// Nachholen nach ruhenden Löschungen (lva#1312 B7): Jedes Buch, das in diesem Lauf
/// ruht, wird vorgemerkt, denn der Cursor läuft über seine zurückgehaltenen
/// Änderungen hinweg. Ruht ein vorgemerktes Buch nicht mehr, ist ein einmaliges
/// Neueinlesen fällig. Liefert die neue Vormerkung und ob neu eingelesen wird.
fn nachholen_planen(
    vorgemerkt: &std::collections::BTreeSet<String>,
    ruhend: &std::collections::BTreeSet<String>,
) -> (std::collections::BTreeSet<String>, bool) {
    let faellig = vorgemerkt.iter().any(|b| !ruhend.contains(b));
    (ruhend.clone(), faellig)
}

/// Ein abhängiges Objekt (Fortschritt, Lesezeichen, Buchdatei), dessen Einheit in
/// diesem Lauf gesperrt ist (nur lokal oder ruhende Löschung) oder dessen Kennung
/// lokal geschützt ist: weder anwenden noch verbuchen.
fn abhaengig_gesperrt(
    nur_lokal: &super::uebernahme_kern::NurLokal,
    geschuetzt: &HashSet<String>,
    seite_buch: &std::collections::BTreeMap<String, String>,
    remote: &RemoteObject,
    wert: &dyn Fn(&RemoteObject) -> Option<serde_json::Value>,
) -> bool {
    !nur_lokal.ist_leer()
        && matches!(
            remote.collection.as_str(),
            "progress" | "bookmark" | "book_file"
        )
        && (geschuetzt.contains(&ledger::key(&remote.collection, &remote.object_id))
            || (!remote.deleted
                && wert(remote).is_some_and(|v| {
                    super::uebernahme_kern::einheit_von(&remote.collection, &remote.object_id, &v)
                        .is_some_and(|u| nur_lokal.einheit_gesperrt(&u, seite_buch))
                })))
}

/// Eine Konfliktantwort (`superseded`) wird nicht übernommen, wenn ihr Objekt oder
/// die Einheit, zu der es gehört, in diesem Lauf gesperrt ist (lva#1312 B6).
fn konflikt_gesperrt(
    buch_gesperrt: bool,
    nur_lokal: &super::uebernahme_kern::NurLokal,
    geschuetzt: &HashSet<String>,
    seite_buch: &std::collections::BTreeMap<String, String>,
    remote: &RemoteObject,
    wert: &dyn Fn(&RemoteObject) -> Option<serde_json::Value>,
) -> bool {
    buch_gesperrt || abhaengig_gesperrt(nur_lokal, geschuetzt, seite_buch, remote, wert)
}

/// Sperren dieses Laufs (lva#1312): die markierten Einheiten und dazu die Bücher mit
/// unterbrochener endgültiger Löschung. Nur im Speicher, nie gespeichert; eine
/// Kontokollision prüft weiter nur die markierten Einheiten.
fn lauf_sperre(
    markiert: &super::uebernahme_kern::NurLokal,
    ruhend: &std::collections::BTreeMap<String, Vec<String>>,
) -> super::uebernahme_kern::NurLokal {
    let mut sperre = markiert.clone();
    sperre.einheiten.extend(ruhend.keys().cloned());
    // Auch die Seiten, die nur die Absicht nennt: ohne Buchzuordnung im Index wären
    // ihre Fortschritte und Lesezeichen sonst frei (lva#1312 B6).
    sperre.einheiten.extend(ruhend.values().flatten().cloned());
    sperre
}

/// Ledger-Schlüssel ruhender Bücher und ihrer Seiten (aus der Absicht und dem
/// Seitenindex), die in diesem Lauf als vorhanden gelten: kein Grabstein.
fn ruhend_vorhanden(
    ruhend: &std::collections::BTreeMap<String, Vec<String>>,
    seite_buch: &std::collections::BTreeMap<String, String>,
) -> Vec<String> {
    let mut aus = Vec::new();
    for (buch, seiten) in ruhend {
        aus.push(ledger::key(books::COLLECTION_BOOK, buch));
        aus.extend(
            seiten
                .iter()
                .map(|p| ledger::key(collect::COLLECTION_PAGE, p)),
        );
    }
    aus.extend(
        seite_buch
            .iter()
            .filter(|(_, b)| ruhend.contains_key(*b))
            .map(|(p, _)| ledger::key(collect::COLLECTION_PAGE, p)),
    );
    aus
}

#[cfg(test)]
mod gegenrevision_tests {
    use super::*;
    use serde_json::{json, Value};
    use std::cell::{Cell, RefCell};

    struct FakeHub {
        cfg: SyncConfig,
        key: [u8; crypto::KEY_LEN],
        objekte: RefCell<BTreeMap<String, RemoteObject>>,
        gesendet: RefCell<Vec<(String, i64)>>,
        lokal: RefCell<BTreeMap<String, Value>>,
        platte: RefCell<Vec<u8>>,
        abbruch: Cell<bool>,
    }

    impl Abgleich for FakeHub {
        async fn push(
            &self,
            device: &str,
            objekte: &[PushObject],
        ) -> Result<Vec<PushResult>, HubError> {
            let mut antwort = Vec::new();
            for o in objekte {
                assert!(o.deleted);
                let k = ledger::key(&o.collection, &o.object_id);
                self.gesendet
                    .borrow_mut()
                    .push((k.clone(), o.base_revision));
                let mut hub = self.objekte.borrow_mut();
                let aktuell = hub.get_mut(&k).unwrap();
                let (outcome, current) = if aktuell.revision != o.base_revision {
                    ("superseded", Some(aktuell.clone()))
                } else {
                    aktuell.deleted = true;
                    aktuell.payload.clear();
                    aktuell.device_id = device.into();
                    aktuell.revision += 1;
                    aktuell.server_seq += 100;
                    ("accepted", None)
                };
                antwort.push(PushResult {
                    collection: o.collection.clone(),
                    object_id: o.object_id.clone(),
                    outcome: outcome.into(),
                    revision: aktuell.revision,
                    current,
                    reason: None,
                    missing: Vec::new(),
                });
            }
            Ok(antwort)
        }

        async fn pull(&self, seit: i64) -> Result<PullResponse, HubError> {
            if self.abbruch.replace(false) {
                return Err(HubError::Other("Abbruch nach Phase 0".into()));
            }
            let mut objekte: Vec<_> = self
                .objekte
                .borrow()
                .values()
                .filter(|o| o.server_seq > seit)
                .cloned()
                .collect();
            objekte.sort_by_key(|o| o.server_seq);
            let more = objekte.len() > 2;
            objekte.truncate(2);
            let cursor = objekte.last().map_or(seit, |o| o.server_seq);
            Ok(PullResponse {
                objects: objekte,
                cursor,
                more,
            })
        }

        fn speichern(&self, led: &Ledger) -> Result<(), HubError> {
            *self.platte.borrow_mut() = serde_json::to_vec(led).unwrap();
            Ok(())
        }

        fn anwenden(
            &self,
            remote: &RemoteObject,
            led: &mut Ledger,
            _: &mut Vec<String>,
        ) -> Result<bool, HubError> {
            let k = ledger::key(&remote.collection, &remote.object_id);
            let mut lokal = self.lokal.borrow_mut();
            if remote.deleted {
                lokal.remove(&k);
            } else {
                lokal.insert(k, decrypt(&self.key, &self.cfg, remote).unwrap());
            }
            led.set(
                &remote.collection,
                &remote.object_id,
                Entry {
                    revision: remote.revision,
                    hash: remote_hash(&self.key, &self.cfg, remote),
                    deleted: remote.deleted,
                },
            );
            Ok(true)
        }
    }

    impl FakeHub {
        fn neu() -> Self {
            Self {
                cfg: SyncConfig {
                    url: "https://hub.invalid".into(),
                    token: String::new(),
                    user_id: 1,
                    user_email: String::new(),
                    enc_key_b64: String::new(),
                    device_id: "eins".into(),
                    device_name: "Eins".into(),
                },
                key: [7; crypto::KEY_LEN],
                objekte: Default::default(),
                gesendet: Default::default(),
                lokal: Default::default(),
                platte: Default::default(),
                abbruch: Cell::new(false),
            }
        }

        fn eintragen(&self, led: &mut Ledger, c: &str, id: &str, wert: Value) {
            let payload = crypto::seal(
                &self.key,
                &crypto::aad(self.cfg.user_id, c, id),
                collect::canonical(&wert).as_bytes(),
            )
            .unwrap();
            let mut objekte = self.objekte.borrow_mut();
            let server_seq = objekte.len() as i64 + 1;
            objekte.insert(
                ledger::key(c, id),
                RemoteObject {
                    collection: c.into(),
                    object_id: id.into(),
                    revision: 4,
                    payload,
                    key_id: crypto::key_id(&self.key),
                    deleted: false,
                    device_id: "zwei".into(),
                    server_seq,
                    blob_refs: None,
                },
            );
            led.set(
                c,
                id,
                Entry {
                    revision: 4,
                    hash: collect::hash(&wert),
                    deleted: false,
                },
            );
        }

        fn lauf(&self, led: &mut Ledger, abmeldungen: &Abmeldungen) -> Result<(), HubError> {
            let lokal: HashSet<_> = self.lokal.borrow().keys().cloned().collect();
            let sperren = Sperren {
                abmeldungen,
                ruhend: &Default::default(),
                ruhend_seiten: &Default::default(),
                markiert: &Default::default(),
                nur_lokal: &Default::default(),
                seite_buch: &Default::default(),
                geschuetzt: &Default::default(),
                locals: &[],
                present: &lokal,
            };
            tauri::async_runtime::block_on(abgleichen(
                self,
                &self.cfg,
                &self.key,
                led,
                sperren,
                &mut Stand::default(),
            ))
        }

        fn gesendet(&self, k: &str) -> bool {
            self.gesendet.borrow().iter().any(|(s, _)| s == k)
        }
    }

    fn datei(buch: &str) -> String {
        crate::buch_dateien::datei_id(buch, crate::buch_dateien::Rolle::Notiz, "notizen/a.md")
    }

    const UNKLAR: &str = "tts.bookmarks.unbekannt";

    fn unklar() -> String {
        ledger::key("bookmark", &books::bookmark_object_id(UNKLAR))
    }

    fn zwei_buecher() -> (FakeHub, Ledger, Abmeldungen) {
        let data = tempfile::tempdir().unwrap();
        let korb = data.path().join("library/.papierkorb");
        let hub = FakeHub::neu();
        let mut led = Ledger {
            cursor: 99,
            rescan: ledger::RESCAN_LEVEL,
            ..Default::default()
        };
        for (buch, seite) in [("book_A", "page_A"), ("book_B", "page_B")] {
            let dir = korb.join(buch);
            std::fs::create_dir_all(dir.join("fassungen").join(seite)).unwrap();
            std::fs::create_dir_all(dir.join("notizen")).unwrap();
            std::fs::write(dir.join("notizen/a.md"), "Text").unwrap();
            std::fs::write(dir.join("buch.json"), b"{}").unwrap();
            crate::library_layout::buch_endgueltig_loeschen(data.path(), &dir).unwrap();
            hub.eintragen(&mut led, "book", buch, json!({"title":buch}));
            hub.eintragen(
                &mut led,
                "page",
                seite,
                json!({"title":seite,"state":{"text":seite}}),
            );
            hub.eintragen(
                &mut led,
                "book_file",
                &datei(buch),
                json!({
                    "v":1, "id":datei(buch), "book":buch, "path":"notizen/a.md", "role":"notiz",
                    "device":"zwei", "updated":1, "blob":{"blob":"test","size":4}
                }),
            );
            let key = format!("audio:{buch}");
            hub.eintragen(
                &mut led,
                "progress",
                &books::progress_object_id(&key),
                json!({"key":key,"record":{"offset":3}}),
            );
        }
        let mut objekte = hub.objekte.borrow_mut();
        let a = objekte.get_mut("book/book_A").unwrap();
        a.revision = 9;
        a.payload = crypto::seal(
            &hub.key,
            &crypto::aad(hub.cfg.user_id, "book", "book_A"),
            br#"{"title":"Bearbeitet"}"#,
        )
        .unwrap();
        drop(objekte);
        hub.eintragen(
            &mut led,
            "page",
            "page_L",
            json!({"title":"Lose","state":{"text":"Lose"}}),
        );
        let key = "tts.bookmarks.book_C";
        hub.eintragen(
            &mut led,
            "bookmark",
            &books::bookmark_object_id(key),
            json!({"key":key,"value":"[]"}),
        );
        hub.eintragen(
            &mut led,
            "bookmark",
            &books::bookmark_object_id(UNKLAR),
            json!({"key":UNKLAR,"value":"[]"}),
        );
        let abmeldungen = crate::library_layout::abmeldungen_streng(&korb).unwrap();
        (hub, led, abmeldungen)
    }

    fn pruefe_laeufe(abbruch: bool) {
        let (hub, mut led, abmeldungen) = zwei_buecher();
        if abbruch {
            hub.abbruch.set(true);
            assert!(hub.lauf(&mut led, &abmeldungen).is_err());
            led = serde_json::from_slice(&hub.platte.borrow()).unwrap();
            assert!(led.rueckkehr.contains("book_A"));
            assert!(led.objects["book/book_B"].deleted);
            assert!(!hub.gesendet("page/page_A"));
        }
        hub.lauf(&mut led, &abmeldungen).unwrap();
        assert_eq!(hub.gesendet.borrow().len(), 2);
        assert_eq!(hub.lokal.borrow()["book/book_A"]["title"], "Bearbeitet");
        let a = [
            "page/page_A".into(),
            format!("book_file/{}", datei("book_A")),
            format!("progress/{}", books::progress_object_id("audio:book_A")),
        ];
        let b = [
            "page/page_B".into(),
            format!("book_file/{}", datei("book_B")),
            format!("progress/{}", books::progress_object_id("audio:book_B")),
            "page/page_L".into(),
            format!(
                "bookmark/{}",
                books::bookmark_object_id("tts.bookmarks.book_C")
            ),
        ];
        for k in &a {
            assert!(hub.lokal.borrow().contains_key(k), "{k}");
            assert!(!hub.gesendet(k));
        }
        for k in &b {
            assert_eq!(led.objects[k].revision, 4);
            assert!(!hub.lokal.borrow().contains_key(k), "{k}");
            assert!(!hub.gesendet(k));
        }
        assert!(led.zur_entscheidung.contains(&unklar()));
        assert_eq!(led.objects[&unklar()].revision, 4);
        assert!(!hub.lokal.borrow().contains_key(&unklar()));
        led = serde_json::from_slice(&hub.platte.borrow()).unwrap();
        hub.lauf(&mut led, &abmeldungen).unwrap();
        assert!(hub.objekte.borrow()["book/book_B"].deleted);
        for k in &b {
            assert!(hub.objekte.borrow()[k].deleted, "{k}");
            assert!(hub.gesendet.borrow().contains(&(k.clone(), 4)));
            assert!(!hub.lokal.borrow().contains_key(k));
        }
        for k in &a {
            assert!(!hub.gesendet(k));
            assert!(!hub.objekte.borrow()[k].deleted);
        }
        assert!(!hub.gesendet(&unklar()));
        assert!(!hub.lokal.borrow().contains_key(&unklar()));
        assert!(!hub.lokal.borrow().contains_key("book/book_B"));
    }

    #[test]
    fn zwei_buecher_lose_seite_und_lesezeichen() {
        pruefe_laeufe(false);
    }

    #[test]
    fn neustart_nach_phase_null() {
        pruefe_laeufe(true);
    }

    /// lva#1312 Codex 2: Ist die neue Fassung von A unlesbar, ist ihre Seitenliste
    /// unbekannt. Die lose Seite könnte A gehören und geht nicht als Löschung hinaus.
    #[test]
    fn unlesbares_buch_haelt_lose_seite() {
        let (hub, mut led, abmeldungen) = zwei_buecher();
        hub.objekte
            .borrow_mut()
            .get_mut("book/book_A")
            .unwrap()
            .payload = "unlesbar".into();
        for _ in 0..3 {
            let _ = hub.lauf(&mut led, &abmeldungen);
        }
        let k = "page/page_L";
        assert!(!hub.gesendet(k));
        assert!(!hub.objekte.borrow()[k].deleted);
        assert!(led.zur_entscheidung.contains(k));
    }

    /// lva#1312 Codex 3: Fehlt die Buchbasis von B, gehen bekannte Kinder nicht vor
    /// dem Abruf hinaus, sondern warten auf eine Entscheidung.
    #[test]
    fn fehlende_buchbasis_haelt_bekannte_kinder() {
        let (hub, mut led, abmeldungen) = zwei_buecher();
        led.objects.remove("book/book_B");
        hub.lauf(&mut led, &abmeldungen).unwrap();
        let datei_b = format!("book_file/{}", datei("book_B"));
        for k in ["page/page_B", datei_b.as_str()] {
            assert!(!hub.gesendet(k), "{k}");
            assert!(!hub.objekte.borrow()[k].deleted, "{k}");
            assert!(led.zur_entscheidung.contains(k), "{k}");
            assert_eq!(led.angezeigte_revision(k), Some(4));
        }
    }

    /// „Behalten“ gilt der gezeigten Revision. Ein danach eintreffender Grabstein
    /// trägt eine lokal wieder angelegte Fassung nicht aus.
    #[test]
    fn behalten_dann_grabstein_traegt_nicht_aus() {
        let (hub, mut led, abmeldungen) = zwei_buecher();
        hub.lauf(&mut led, &abmeldungen).unwrap();
        let k = unklar();
        let rev = led.angezeigte_revision(&k).unwrap();
        led.entscheiden(&k, rev, false).unwrap();
        {
            let mut objekte = hub.objekte.borrow_mut();
            let seq = objekte.values().map(|o| o.server_seq).max().unwrap() + 1;
            let o = objekte.get_mut(&k).unwrap();
            o.deleted = true;
            o.revision = rev + 1;
            o.server_seq = seq;
        }
        hub.lokal
            .borrow_mut()
            .insert(k.clone(), json!({"key":UNKLAR,"value":"[]"}));
        hub.lauf(&mut led, &abmeldungen).unwrap();
        assert!(hub.lokal.borrow().contains_key(&k));
        assert!(!hub.gesendet(&k));
    }

    /// Nach einer Konfliktantwort bindet die Entscheidung an die neue Kontorevision;
    /// die alte gilt nicht mehr, „Löschen senden“ geht gegen die gezeigte.
    #[test]
    fn veraltete_entscheidung_wird_abgewiesen() {
        let (hub, mut led, abmeldungen) = zwei_buecher();
        hub.lauf(&mut led, &abmeldungen).unwrap();
        let k = unklar();
        let alt = led.angezeigte_revision(&k).unwrap();
        led.kontostand.insert(k.clone(), alt + 3);
        assert!(led.entscheiden(&k, alt, true).is_err());
        assert!(led.zur_entscheidung.contains(&k));
        led.entscheiden(&k, alt + 3, true).unwrap();
        assert!(led.senden.contains(&k));
    }

    #[test]
    fn neuerer_abruf_ueberschreibt_keine_wartende_loeschung() {
        let (hub, mut led, abmeldungen) = zwei_buecher();
        let k = "page/page_B";
        hub.objekte.borrow_mut().get_mut(k).unwrap().revision = 5;
        hub.lauf(&mut led, &abmeldungen).unwrap();
        assert_eq!(led.objects[k].revision, 4);
        assert!(!hub.lokal.borrow().contains_key(k));
        hub.lauf(&mut led, &abmeldungen).unwrap();
        assert!(led.zur_entscheidung.contains(k));
        assert_eq!(led.objects[k].revision, 4);
        assert!(!hub.lokal.borrow().contains_key(k));
        assert!(!hub.objekte.borrow()[k].deleted);
    }

    #[test]
    fn alte_loeschung_ohne_abmeldung() {
        let (hub, mut led, _) = zwei_buecher();
        hub.lauf(&mut led, &Default::default()).unwrap();
        assert!(hub
            .lokal
            .borrow()
            .contains_key(&format!("book_file/{}", datei("book_A"))));
        assert!(led.zur_entscheidung.contains("page/page_A"));
        assert!(led.zur_entscheidung.contains("page/page_B"));
        assert!(!hub.lokal.borrow().contains_key("page/page_B"));
        hub.lauf(&mut led, &Default::default()).unwrap();
        assert!(!hub.gesendet("page/page_A"));
        assert!(!hub.gesendet("page/page_B"));
        assert!(hub.objekte.borrow()[&format!("book_file/{}", datei("book_B"))].deleted);
    }

    #[test]
    fn entscheidung_je_eintrag_ueberlebt_neustart() {
        for senden in [false, true] {
            let (hub, mut led, abmeldungen) = zwei_buecher();
            hub.lauf(&mut led, &abmeldungen).unwrap();
            let k = unklar();
            let k = k.as_str();
            assert!(led.entscheiden("page/page_B", 0, senden).is_err());
            let rev = led.angezeigte_revision(k).unwrap();
            // Eine andere als die gezeigte Revision gilt nicht.
            assert!(led.entscheiden(k, rev + 1, senden).is_err());
            assert!(led.zur_entscheidung.contains(k));
            led.entscheiden(k, rev, senden).unwrap();
            assert!(led.entscheiden(k, rev, senden).is_err());
            let bytes = serde_json::to_vec(&led).unwrap();
            let mut led = serde_json::from_slice(&bytes).unwrap();
            hub.lauf(&mut led, &abmeldungen).unwrap();
            assert_eq!(hub.gesendet(k), senden);
            assert_eq!(hub.objekte.borrow()[k].deleted, senden);
            assert_eq!(hub.lokal.borrow().contains_key(k), !senden);
            assert!(!led.zur_entscheidung.contains(k));
        }
    }

    #[test]
    fn zweite_fassung_ohne_loeschbasis_wartet_auf_entscheidung() {
        let (hub, mut led, abmeldungen) = zwei_buecher();
        let k = "page/page_B";
        led.objects.remove(k);
        hub.lauf(&mut led, &abmeldungen).unwrap();
        assert!(led.zur_entscheidung.contains(k));
        assert!(!hub.lokal.borrow().contains_key(k));
        assert!(!hub.gesendet(k));
        let rev = led.angezeigte_revision(k).unwrap();
        led.entscheiden(k, rev, false).unwrap();
        hub.lauf(&mut led, &abmeldungen).unwrap();
        assert!(hub.lokal.borrow().contains_key(k));
        assert!(!hub.gesendet(k));
    }

    #[test]
    fn zweites_geraet_bestaetigt_b_vor_dem_erneuten_abruf() {
        let (hub, mut led, abmeldungen) = zwei_buecher();
        let mut objekte = hub.objekte.borrow_mut();
        let b = objekte.get_mut("book/book_B").unwrap();
        b.deleted = true;
        b.revision = 5;
        drop(objekte);
        led.rescan = 0;
        hub.lauf(&mut led, &abmeldungen).unwrap();
        assert!(led.objects["book/book_B"].deleted);
        assert!(!hub.lokal.borrow().contains_key("page/page_B"));
        hub.lauf(&mut led, &abmeldungen).unwrap();
        assert!(hub.objekte.borrow()["page/page_B"].deleted);
        assert!(!hub.lokal.borrow().contains_key("book/book_B"));
    }
}

#[cfg(test)]
mod ruhend_tests {
    use super::*;
    use std::collections::BTreeMap;

    /// Ein ruhendes Buch sperrt Senden und Empfangen samt Seiten und abhängigen
    /// Objekten, gilt aber nie als markiert (keine Kontokollision) und wird nicht
    /// gespeichert.
    /// lva#1312 B7: Ein ruhendes Buch wird vorgemerkt; ruht es nicht mehr, liest der
    /// nächste Lauf einmal neu ein, danach nicht wieder.
    #[test]
    fn ruhendes_buch_wird_nachgeholt() {
        use std::collections::BTreeSet;
        let set = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>();
        let (v, f) = nachholen_planen(&set(&[]), &set(&["book_1"]));
        assert_eq!((v.clone(), f), (set(&["book_1"]), false));
        let (v, f) = nachholen_planen(&v, &set(&["book_1"]));
        assert_eq!((v.clone(), f), (set(&["book_1"]), false));
        let (v, f) = nachholen_planen(&v, &set(&["book_2"]));
        assert_eq!((v.clone(), f), (set(&["book_2"]), true));
        let (v, f) = nachholen_planen(&v, &set(&[]));
        assert_eq!((v.clone(), f), (set(&[]), true));
        let (v, f) = nachholen_planen(&v, &set(&[]));
        assert_eq!((v, f), (set(&[]), false));
        // Die Vormerkung übersteht das Speichern; ein altes Ledger hat keine.
        let mut led = Ledger::default();
        led.nachholen = set(&["book_1"]);
        let roh = serde_json::to_string(&led).unwrap();
        let zurueck: Ledger = serde_json::from_str(&roh).unwrap();
        assert_eq!(zurueck.nachholen, set(&["book_1"]));
        let alt: Ledger = serde_json::from_str(r#"{"cursor":5}"#).unwrap();
        assert!(alt.nachholen.is_empty());
    }

    /// lva#1312 B8: Ruht ein Buch, gelten alle bekannten Buchdateien, Fortschritte
    /// und Lesezeichen als vorhanden (kein Grabstein); Bücher und Seiten regelt
    /// `ruhend_vorhanden`. Ohne ruhendes Buch hält nichts.
    #[test]
    fn ruhendes_buch_haelt_grabsteine_abhaengiger_objekte() {
        let keys: Vec<String> = [
            ledger::key(book_files::COLLECTION_BOOK_FILE, "f1"),
            ledger::key("progress", "p1"),
            ledger::key("bookmark", "m1"),
            ledger::key(books::COLLECTION_BOOK, "book_2"),
            ledger::key(collect::COLLECTION_PAGE, "page_2"),
        ]
        .into();
        let mut gehalten = abhaengige_halten(keys.iter(), true);
        gehalten.sort();
        let mut erwartet = keys[..3].to_vec();
        erwartet.sort();
        assert_eq!(gehalten, erwartet);
        assert!(abhaengige_halten(keys.iter(), false).is_empty());
    }

    fn entfernt(collection: &str, id: &str) -> RemoteObject {
        RemoteObject {
            collection: collection.into(),
            object_id: id.into(),
            revision: 7,
            payload: String::new(),
            key_id: "k1".into(),
            deleted: false,
            device_id: "d-2".into(),
            server_seq: 7,
            blob_refs: None,
        }
    }

    /// lva#1312 B6: Eine Konfliktantwort für Fortschritt, Lesezeichen oder eine
    /// Buchdatei eines ruhenden Buchs wird nicht übernommen, auch wenn das Objekt
    /// selbst kein Buch ist. Früher prüfte die Antwort nur `buch_gesperrt` (hier
    /// `false`) und überschrieb den lokalen Stand.
    #[test]
    fn konfliktantwort_erreicht_abhaengiges_eines_ruhenden_buchs_nicht() {
        let markiert = super::super::uebernahme_kern::NurLokal::default();
        let ruhend: BTreeMap<String, Vec<String>> =
            [("book_1".to_string(), vec!["page_1".to_string()])].into();
        let seite_buch: BTreeMap<String, String> =
            [("page_2".to_string(), "book_1".to_string())].into();
        let sperre = lauf_sperre(&markiert, &ruhend);
        let leer = HashSet::new();
        let werte: [(&str, &str, serde_json::Value); 5] = [
            ("progress", "p1", serde_json::json!({"key": "audio:book_1"})),
            ("progress", "p2", serde_json::json!({"key": "text:page_2"})),
            // page_1 nennt nur die Absicht, der Index ordnet sie keinem Buch zu.
            ("progress", "p4", serde_json::json!({"key": "text:page_1"})),
            (
                "bookmark",
                "m1",
                serde_json::json!({"key": "tts.bookmarks.book_1"}),
            ),
            ("book_file", "f1", serde_json::json!({"book": "book_1"})),
        ];
        for (c, id, wert) in werte {
            let r = entfernt(c, id);
            let w = wert.clone();
            assert!(
                konflikt_gesperrt(false, &sperre, &leer, &seite_buch, &r, &|_| Some(w.clone())),
                "{c}/{id}"
            );
        }
        // Ein anderes Buch bleibt frei; ohne lesbaren Wert entscheidet nur der Schutz.
        let r = entfernt("progress", "p3");
        let anderes = serde_json::json!({"key": "audio:book_3"});
        assert!(!konflikt_gesperrt(
            false,
            &sperre,
            &leer,
            &seite_buch,
            &r,
            &|_| Some(anderes.clone())
        ));
        assert!(!konflikt_gesperrt(
            false,
            &sperre,
            &leer,
            &seite_buch,
            &r,
            &|_| None
        ));
        let geschuetzt: HashSet<String> = [ledger::key("progress", "p3")].into();
        assert!(konflikt_gesperrt(
            false,
            &sperre,
            &geschuetzt,
            &seite_buch,
            &r,
            &|_| None
        ));
        assert!(konflikt_gesperrt(
            true,
            &sperre,
            &leer,
            &seite_buch,
            &r,
            &|_| None
        ));
    }

    /// lva#1312 B7: Nachholen liest vom Anfang und überspringt Bekanntes, vergisst aber
    /// keine Revision, auch keine eines iPhone-Buchs. Nur die einmalige Regel vergisst.
    #[test]
    fn nachholen_vergisst_keine_revision() {
        let eintrag = |revision| Entry {
            revision,
            hash: "h".into(),
            deleted: false,
        };
        let mut led = Ledger::default();
        led.rescan = ledger::RESCAN_LEVEL;
        led.cursor = 42;
        led.set(books::COLLECTION_BOOK, "book_1_abc", eintrag(5));
        led.set(collect::COLLECTION_PAGE, "page_1", eintrag(3));
        assert!(!neu_einlesen(&mut led, false));
        assert_eq!(led.cursor, 42);
        assert!(neu_einlesen(&mut led, true));
        assert_eq!(led.cursor, 0);
        assert_eq!(led.rescan, ledger::RESCAN_LEVEL);
        assert_eq!(
            led.get(books::COLLECTION_BOOK, "book_1_abc")
                .map(|e| e.revision),
            Some(5)
        );
        assert_eq!(
            led.get(collect::COLLECTION_PAGE, "page_1")
                .map(|e| e.revision),
            Some(3)
        );
        // Die einmalige Regel vergisst die gesehenen iPhone-Bücher weiterhin.
        led.rescan = 0;
        assert!(neu_einlesen(&mut led, false));
        assert!(led.get(books::COLLECTION_BOOK, "book_1_abc").is_none());
        assert!(led.get(collect::COLLECTION_PAGE, "page_1").is_some());
    }

    fn grab(collection: &str, id: &str) -> (PushObject, String) {
        (
            PushObject {
                collection: collection.into(),
                object_id: id.into(),
                base_revision: 4,
                payload: String::new(),
                key_id: "k1".into(),
                deleted: true,
                blob_refs: None,
            },
            String::new(),
        )
    }

    /// lva#1312 Gegenrevision: Grabsteine von Seiten, Dateien, Fortschritten und
    /// Lesezeichen warten auf den Buch-Grabstein. Kommt eine neuere Fassung des Buchs
    /// zurück, gehen sie nicht hinaus (keine Teillöschung), ihre Einträge werden
    /// vergessen und im selben Lauf neu eingelesen; danach entsteht kein Grabstein mehr.
    #[test]
    fn gegenrevision_loescht_nichts_von_der_neueren_fassung() {
        let eintrag = |revision, deleted| Entry {
            revision,
            hash: "h".into(),
            deleted,
        };
        let datei = crate::buch_dateien::datei_id(
            "book_1",
            crate::buch_dateien::Rolle::Notiz,
            "notizen/a.md",
        );
        let fortschritt = books::progress_object_id("audio:book_1");
        let lesezeichen = books::bookmark_object_id("tts.bookmarks.page_1");
        let alle = vec![
            grab(books::COLLECTION_BOOK, "book_1"),
            grab(collect::COLLECTION_PAGE, "page_1"),
            grab(book_files::COLLECTION_BOOK_FILE, &datei),
            grab(books::COLLECTION_PROGRESS, &fortschritt),
            grab(books::COLLECTION_BOOKMARK, &lesezeichen),
        ];
        let (abhaengig, erst): (Vec<_>, Vec<_>) = alle
            .into_iter()
            .partition(|(o, _)| abhaengiger_grabstein(o));
        assert_eq!(erst.len(), 1);
        assert_eq!(abhaengig.len(), 4);
        let buchgraeber = vec!["book_1".to_string()];

        // Neuere Kontofassung kam zurück (settle hat sie verbucht, nicht gelöscht).
        let mut led = Ledger::default();
        led.rescan = ledger::RESCAN_LEVEL;
        led.cursor = 99;
        led.set(books::COLLECTION_BOOK, "book_1", eintrag(9, false));
        for (o, _) in &abhaengig {
            led.set(&o.collection, &o.object_id, eintrag(4, false));
        }
        assert!(buchgrab_offen(&buchgraeber, &led));
        led.rueckkehr.insert("book_1".into());
        led.gehalten.extend(
            abhaengig
                .iter()
                .map(|(o, _)| ledger::key(&o.collection, &o.object_id)),
        );
        let seiten = BTreeMap::from([("page_1".into(), BTreeSet::from(["book_1".into()]))]);
        let werte = BTreeMap::from([
            (
                format!("book_file/{datei}"),
                serde_json::json!({
                    "book":"book_1", "id":datei, "v":1, "path":"notizen/a.md", "role":"notiz",
                    "updated":1, "device":"d", "deleted":true
                }),
            ),
            (
                format!("progress/{fortschritt}"),
                serde_json::json!({"key":"audio:book_1"}),
            ),
            (
                format!("bookmark/{lesezeichen}"),
                serde_json::json!({"key":"tts.bookmarks.page_1"}),
            ),
        ]);
        gegenrevision_vorbereiten(
            &mut led,
            &Default::default(),
            &seiten,
            false,
            &werte,
            &mut Default::default(),
        );
        for (o, _) in &abhaengig {
            assert!(
                led.get(&o.collection, &o.object_id).is_none(),
                "{}",
                o.object_id
            );
        }
        // Noch im selben Lauf: Nachholen fällig, vom Anfang, ohne iPhone-Regel.
        let (bleibt, faellig) = nachholen_planen(&led.nachholen, &Default::default());
        assert!(faellig);
        led.nachholen = bleibt;
        assert!(neu_einlesen(&mut led, faellig));
        assert_eq!(led.cursor, 0);
        assert!(led.nachholen.is_empty());

        // Angenommen: der Buch-Grabstein ist bestätigt, die übrigen dürfen hinaus.
        let mut led = Ledger::default();
        led.set(books::COLLECTION_BOOK, "book_1", eintrag(10, true));
        assert!(!buchgrab_offen(&buchgraeber, &led));
        // Später erneut / nicht beantwortet: offen, aber nichts vergessen.
        let led = Ledger::default();
        assert!(buchgrab_offen(&buchgraeber, &led));
        // Ohne Buch-Grabstein hält nichts.
        assert!(!buchgrab_offen(&[], &led));
    }

    /// lva#1312 Gegenrevision, Verdrahtung: welche Konfliktantwort zählt als
    /// zurückkehrendes Buch, und was folgt daraus für die zurückgehaltenen Grabsteine.
    #[test]
    fn gegenrevision_entscheidet_je_antwort() {
        let (buchgrab, _) = grab(books::COLLECTION_BOOK, "book_1");
        let (seitengrab, _) = grab(collect::COLLECTION_PAGE, "page_1");
        let mut lebendig = entfernt(books::COLLECTION_BOOK, "book_1");
        assert!(buch_kehrt_zurueck(&buchgrab, &lebendig));
        assert!(!buch_kehrt_zurueck(&seitengrab, &lebendig));
        lebendig.deleted = true;
        assert!(!buch_kehrt_zurueck(&buchgrab, &lebendig));
        let mut neu = buchgrab.clone();
        neu.deleted = false;
        assert!(!buch_kehrt_zurueck(
            &neu,
            &entfernt(books::COLLECTION_BOOK, "book_1")
        ));

        let graeber = vec!["book_1".to_string()];
        let offen = Ledger::default();
        let mut bestaetigt = Ledger::default();
        bestaetigt.set(
            books::COLLECTION_BOOK,
            "book_1",
            Entry {
                revision: 10,
                hash: String::new(),
                deleted: true,
            },
        );
        assert_eq!(
            nach_buchgrab(false, &graeber, &offen, true),
            NachBuchgrab::Vergessen
        );
        assert_eq!(
            nach_buchgrab(false, &graeber, &offen, false),
            NachBuchgrab::Halten
        );
        assert_eq!(
            nach_buchgrab(false, &graeber, &bestaetigt, false),
            NachBuchgrab::Senden
        );
        assert_eq!(
            nach_buchgrab(false, &graeber, &bestaetigt, true),
            NachBuchgrab::Vergessen
        );
        assert_eq!(
            nach_buchgrab(true, &graeber, &offen, true),
            NachBuchgrab::Vergessen
        );
        assert_eq!(
            nach_buchgrab(false, &[], &offen, false),
            NachBuchgrab::Senden
        );
    }

    #[test]
    fn ruhendes_buch_sperrt_ohne_kollision() {
        let mut markiert = super::super::uebernahme_kern::NurLokal::default();
        markiert.einheiten.insert("book_9".into());
        let ruhend: BTreeMap<String, Vec<String>> =
            [("book_1".to_string(), vec!["page_1".to_string()])].into();
        let seite_buch: BTreeMap<String, String> = [
            ("page_2".to_string(), "book_1".to_string()),
            ("page_3".to_string(), "book_3".to_string()),
        ]
        .into();
        let sperre = lauf_sperre(&markiert, &ruhend);
        assert!(sperre.sperrt_eingang("book", "book_1"));
        assert!(sperre.einheit_gesperrt("page_2", &seite_buch));
        assert!(!sperre.einheit_gesperrt("page_3", &seite_buch));
        let fortschritt = serde_json::json!({"book": "book_1"});
        assert!(sperre.betrifft_mit_buch("book_file", "bf_x", &fortschritt, &seite_buch));
        assert!(
            !markiert.einheiten.contains("book_1"),
            "nie gespeichert, keine Kollision"
        );
        let mut da = ruhend_vorhanden(&ruhend, &seite_buch);
        da.sort();
        assert_eq!(da, vec!["book/book_1", "page/page_1", "page/page_2"]);
    }
}
