//! Gemeinsames Tor fuer Installationsbeginn und Audio-Starts (lva#869 H3).
use serde::{Deserialize, Serialize};
use specta::Type;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager};
use crate::update_vermerk::{self, Vermerke};

const FRIST: Duration = Duration::from_secs(10 * 60);
const GRUENDE: [Grund; 4] = [Grund::Diktat, Grund::Besprechung, Grund::Vorlesen, Grund::Anruf];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum Grund {
    Diktat,
    Besprechung,
    Vorlesen,
    Anruf,
    /// Die App wird gerade beendet, kein Manager-Zustand (nicht in `GRUENDE`).
    Beenden,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "code", content = "grund", rename_all = "snake_case")]
pub enum UpdateGateFehler {
    Belegt(Grund),
    UpdateLaeuft,
    /// Die Reservierung gehoert einem anderen Versuch.
    AndererVersuch,
    NichtVerfuegbar,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UpdateGateStatus {
    pub belegt: bool,
    pub installation: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grund: Option<Grund>,
    /// Kennung einer Reservierung, die noch nicht installiert. Nur sie laesst sich aufgeben.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reserviert: Option<u32>,
}

struct Installation {
    versuch: u32,
    version: String,
    seit: Instant,
    /// Der Installer laeuft: ab hier gibt nur noch sein Ende frei.
    bestaetigt: bool,
}

#[derive(Default)]
pub(crate) struct Gate {
    installation: Option<Installation>,
    /// Zuletzt vergebene Kennung einer Installation, nie zweimal dieselbe.
    versuch: u32,
    starts: BTreeMap<u64, Grund>,
    next: u64,
    gemeldet: Option<UpdateGateStatus>,
    /// Das Beenden besitzt das Tor.
    beenden: bool,
}

impl Gate {
    fn belegt_durch(&self, zustand: Option<Grund>) -> Option<Grund> {
        self.starts.values().next().copied().or(zustand).or(self.beenden.then_some(Grund::Beenden))
    }
    /// `true`: das Tor gehoert dem Beenden. Eine Installation hat Vorrang; nur eine
    /// unbestaetigte verfaellt nach `FRIST`.
    pub(crate) fn beenden_beginnen(&mut self, jetzt: Instant) -> bool {
        self.expire(jetzt);
        self.beenden = self.beenden || self.installation.is_none();
        self.beenden
    }
    pub(crate) fn beenden_abbrechen(&mut self) {
        self.beenden = false;
    }
    fn status(&self, grund: Option<Grund>) -> UpdateGateStatus {
        let grund = self.belegt_durch(grund);
        UpdateGateStatus {
            belegt: self.installation.is_some() || grund.is_some(),
            installation: self.installation.is_some(),
            grund,
            reserviert: self.installation.as_ref().filter(|i| !i.bestaetigt).map(|i| i.versuch),
        }
    }
    /// Der Aufrufer haelt das Tor bis nach der Meldung, auch bei gleichem Status.
    fn aendern<T>(&mut self, aendern: impl FnOnce(&mut Self) -> T, melden: impl FnOnce(&Self)) -> T {
        let ergebnis = aendern(self);
        melden(self);
        ergebnis
    }
    fn expire(&mut self, jetzt: Instant) -> bool {
        if self.installation.as_ref().is_some_and(|i| {
            !i.bestaetigt && jetzt.saturating_duration_since(i.seit) >= FRIST
        }) {
            self.installation = None;
            return true;
        }
        false
    }
    /// Gibt genau die Reservierung `versuch` auf, nie eine laufende Installation.
    /// Ist gar nichts reserviert, gibt es nichts mehr zu tun.
    pub(crate) fn aufgeben(&mut self, versuch: u32) -> Result<(), UpdateGateFehler> {
        match &self.installation {
            Some(i) if i.versuch != versuch => Err(UpdateGateFehler::AndererVersuch),
            Some(i) if i.bestaetigt => Err(UpdateGateFehler::UpdateLaeuft),
            _ => {
                self.installation = None;
                Ok(())
            }
        }
    }
    /// Das Ende der Installation `versuch`.
    fn beendet(&mut self, versuch: u32) {
        self.installation.take_if(|i| i.versuch == versuch);
    }
    fn start(&mut self, grund: Grund, jetzt: Instant) -> Result<u64, &'static str> {
        self.expire(jetzt);
        if self.installation.is_some() {
            return Err("update_laeuft");
        }
        self.next = self.next.checked_add(1).ok_or("update_laeuft")?;
        self.starts.insert(self.next, grund);
        Ok(self.next)
    }
    pub(crate) fn begin(
        &mut self,
        version: String,
        grund: Option<Grund>,
        jetzt: Instant,
    ) -> Result<u32, UpdateGateFehler> {
        self.expire(jetzt);
        if self.installation.is_some() {
            return Err(UpdateGateFehler::UpdateLaeuft);
        }
        if let Some(grund) = self.belegt_durch(grund) {
            return Err(UpdateGateFehler::Belegt(grund));
        }
        self.versuch = self.versuch.checked_add(1).ok_or(UpdateGateFehler::NichtVerfuegbar)?;
        self.installation =
            Some(Installation { versuch: self.versuch, version, seit: jetzt, bestaetigt: false });
        Ok(self.versuch)
    }
    /// Hoechstens einmal je Versuch: ein zweiter Aufruf darf nicht mitinstallieren.
    fn install(&mut self, versuch: u32, version: &str, jetzt: Instant) -> Result<(), UpdateGateFehler> {
        self.expire(jetzt);
        match self.installation.as_mut() {
            Some(i) if i.versuch != versuch => Err(UpdateGateFehler::AndererVersuch),
            Some(i) if i.bestaetigt => Err(UpdateGateFehler::UpdateLaeuft),
            Some(i) if i.version == version => {
                i.bestaetigt = true;
                Ok(())
            }
            _ => Err(UpdateGateFehler::NichtVerfuegbar),
        }
    }
}

static GATE: Mutex<Gate> = Mutex::new(Gate {
    installation: None,
    versuch: 0,
    starts: BTreeMap::new(),
    next: 0,
    gemeldet: None,
    beenden: false,
});

/// Gibt am Ende die Installation frei, die ihm gehoert, auch bei einem Absturz.
/// Steht vor dem Bestaetigen: dazwischen gibt es keinen ungeschuetzten Moment.
struct Freigabe<'a, M: Fn(&Gate), V: Fn(bool)> {
    gate: &'a Mutex<Gate>,
    versuch: u32,
    melden: M,
    vermerken: V,
    bestaetigt: bool,
    gelungen: bool,
}

impl<M: Fn(&Gate), V: Fn(bool)> Drop for Freigabe<'_, M, V> {
    fn drop(&mut self) {
        if !self.bestaetigt {
            return;
        }
        gesundet(self.gate).beendet(self.versuch);
        // Erst loesen, dann melden. Ein zweiter Absturz hier beendete die ganze App.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            (self.melden)(&gesundet(self.gate));
        }));
        if !self.gelungen {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                (self.vermerken)(false);
            }));
        }
    }
}

/// Bestaetigt die Reservierung `versuch`, installiert und gibt danach in jedem Fall
/// frei. `melden` laeuft unter der Sperre, `vermerken` nicht.
fn ausfuehren<E: From<UpdateGateFehler>>(
    gate: &Mutex<Gate>,
    versuch: u32,
    version: &str,
    melden: impl Fn(&Gate),
    vermerken: impl Fn(bool),
    installieren: impl FnOnce() -> Result<(), E>,
) -> Result<(), E> {
    let mut freigabe =
        Freigabe { gate, versuch, melden, vermerken, bestaetigt: false, gelungen: false };
    {
        let mut gate = gate.lock().map_err(|_| UpdateGateFehler::NichtVerfuegbar)?;
        gate.install(versuch, version, Instant::now())?;
        freigabe.bestaetigt = true;
        (freigabe.melden)(&gate);
    }
    (freigabe.vermerken)(true);
    let ergebnis = installieren();
    freigabe.gelungen = ergebnis.is_ok();
    ergebnis
}

/// Nach einem Absturz unter der Sperre wieder benutzbar: sonst scheitert jede
/// Freigabe bis zum Neustart (lva#1377).
fn gesundet(gate: &Mutex<Gate>) -> std::sync::MutexGuard<'_, Gate> {
    gate.clear_poison();
    gate.lock().unwrap_or_else(|e| e.into_inner())
}

fn erster_grund(zustaende: [Result<bool, ()>; 4]) -> Option<Grund> {
    GRUENDE.into_iter().zip(zustaende).find_map(|(grund, wert)| {
        if wert != Ok(false) { Some(grund) } else { None }
    })
}

fn zustaende_belegt(app: &AppHandle, gate: &Gate) -> Option<Grund> {
    use crate::managers::{
        audio::AudioRecordingManager, meetings::recorder::MeetingRecorderManager, tts::TtsManager,
    };
    erster_grund([
        app.try_state::<Arc<AudioRecordingManager>>()
            .ok_or(())
            .and_then(|m| m.update_belegt()),
        app.try_state::<Arc<MeetingRecorderManager>>()
            .ok_or(())
            .and_then(|m| m.update_belegt()),
        app.try_state::<Arc<TtsManager>>()
            .ok_or(())
            .and_then(|m| m.update_belegt()),
        // Die Gespraechs-Engine besitzt eine Reservierung bis nach Capture-/Player-Stopp.
        Ok(gate.starts.values().any(|grund| *grund == Grund::Anruf)),
    ])
}

fn status_unter_sperre(app: &AppHandle, gate: &Gate) -> UpdateGateStatus {
    let grund = gate.starts.values().next().copied().or_else(|| zustaende_belegt(app, gate));
    gate.status(grund)
}

fn melde(app: &AppHandle, gate: &Gate) {
    let _ = app.emit("lv-update-gate", status_unter_sperre(app, gate));
}

#[tauri::command]
#[specta::specta]
pub fn update_gate_status(app: AppHandle) -> Result<UpdateGateStatus, UpdateGateFehler> {
    let mut gate = GATE.lock().map_err(|_| UpdateGateFehler::NichtVerfuegbar)?;
    if gate.expire(Instant::now()) {
        melde(&app, &gate);
    }
    Ok(status_unter_sperre(&app, &gate))
}

/// Meldung nach Freigabe der Manager-Sperren; keine Sperrordnung Manager -> Tor.
pub fn geaendert(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Ok(mut gate) = GATE.lock() {
            let status = status_unter_sperre(&app, &gate);
            if gate.gemeldet.as_ref() != Some(&status) {
                gate.gemeldet = Some(status.clone());
                let _ = app.emit("lv-update-gate", status);
            }
        }
    });
}

/// Reserviert vor jeder Vorbereitung. Der Send-faehige Guard darf ueber await leben.
pub struct Start {
    id: u64,
    app: AppHandle,
}
pub struct Aenderung(pub AppHandle);
impl Drop for Aenderung {
    fn drop(&mut self) {
        geaendert(&self.0);
    }
}
impl Drop for Start {
    fn drop(&mut self) {
        if let Ok(mut gate) = GATE.lock() {
            gate.starts.remove(&self.id);
        }
        geaendert(&self.app);
    }
}
pub fn pruefe_start(app: &AppHandle, grund: Grund) -> Result<Start, String> {
    let id = GATE.lock().map_err(|_| "update_laeuft")?.start(grund, Instant::now())?;
    geaendert(app);
    Ok(Start { id, app: app.clone() })
}

/// Reserviert die Installation. Das Ergebnis ist die Kennung dieses Versuchs:
/// Installieren und Aufgeben muessen sie nennen.
#[tauri::command]
#[specta::specta]
pub fn update_install_begin(app: AppHandle, version: String) -> Result<u32, UpdateGateFehler> {
    let mut gate = GATE.lock().map_err(|_| UpdateGateFehler::NichtVerfuegbar)?;
    let jetzt = Instant::now();
    let grund = zustaende_belegt(&app, &gate);
    let versuch = gate.aendern(|gate| gate.begin(version, grund, jetzt), |gate| melde(&app, gate))?;
    drop(gate);
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FRIST).await;
        if let Ok(mut gate) = GATE.lock() {
            gate.aendern(|gate| gate.expire(Instant::now()), |gate| melde(&app, gate));
        }
    });
    Ok(versuch)
}

/// Das Beenden beansprucht das Tor (lva#1375). `false`: eine Installation hat Vorrang.
pub fn beenden_beginnen(app: &AppHandle) -> bool {
    let frei = gesundet(&GATE).beenden_beginnen(Instant::now());
    geaendert(app);
    frei
}

/// Die App bleibt offen. Die Meldung geht immer hinaus: ein Update kann darauf warten.
pub fn beenden_abbrechen(app: &AppHandle) {
    let mut gate = gesundet(&GATE);
    gate.aendern(Gate::beenden_abbrechen, |gate| melde(app, gate));
}

/// Einziger Weg zu einer laufenden Installation: ihr Ende haengt nie an der
/// Oberflaeche (lva#1375, lva#1377).
pub(crate) fn installation<E: From<UpdateGateFehler>>(
    app: &AppHandle,
    versuch: u32,
    version: &str,
    installieren: impl FnOnce() -> Result<(), E>,
) -> Result<(), E> {
    // Nach dem Neustart sichtbar starten. Der Vermerk ist Komfort: scheitert das
    // Speichern, laeuft die Installation trotzdem, der Fehler steht aber im Log.
    let vermerken = |setzen: bool| {
        if let Err(e) = vermerk_setzen(app, setzen.then_some(version)) {
            log::error!("update_nach_start_zeigen: speichern fehlgeschlagen: {e}");
        }
    };
    ausfuehren(&GATE, versuch, version, |gate| melde(app, gate), vermerken, installieren)
}

/// Gibt die eigene Reservierung auf, die nicht zur Installation fuehrte. Eine
/// laufende Installation gibt nur ihr eigenes Ende frei.
#[tauri::command]
#[specta::specta]
pub fn update_install_abort(app: AppHandle, versuch: u32) -> Result<(), UpdateGateFehler> {
    gesundet(&GATE).aendern(|gate| gate.aufgeben(versuch), |gate| melde(&app, gate))
}

static NACH_UPDATE: OnceLock<bool> = OnceLock::new();

/// Einstellungsspeicher der App als `Vermerke`; die Logik liegt in `update_vermerk`.
struct AppSpeicher<'a, R: tauri::Runtime>(&'a tauri_plugin_store::Store<R>);

impl<R: tauri::Runtime> Vermerke for AppSpeicher<'_, R> {
    fn lesen(&self, schluessel: &str) -> Option<serde_json::Value> {
        self.0.get(schluessel)
    }
    fn setzen(&self, schluessel: &str, wert: serde_json::Value) {
        self.0.set(schluessel, wert);
    }
    fn loeschen(&self, schluessel: &str) -> bool {
        self.0.delete(schluessel)
    }
    fn speichern(&self) -> Result<(), String> {
        self.0.save().map_err(|e| e.to_string())
    }
}

fn mit_speicher<T>(
    app: &AppHandle,
    f: impl FnOnce(&AppSpeicher<'_, tauri::Wry>) -> T,
) -> Result<T, String> {
    use tauri_plugin_store::StoreExt;
    let store = app
        .store(crate::portable::store_path(crate::settings::SETTINGS_STORE_PATH))
        .map_err(|e| e.to_string())?;
    Ok(f(&AppSpeicher(&*store)))
}

fn vermerk_setzen(app: &AppHandle, version: Option<&str>) -> Result<(), String> {
    mit_speicher(app, |s| update_vermerk::vermerk_setzen(s, version))?
}

/// Einmal je Prozess: liest und loescht den Vermerk aus `installation`.
/// Autostart ohne vorheriges Update bleibt bei `start_hidden`.
pub fn nach_update_zeigen(app: &AppHandle) -> bool {
    *NACH_UPDATE.get_or_init(|| {
        let laufend = app.package_info().version.to_string();
        match mit_speicher(app, |s| update_vermerk::start_pruefen(s, &laufend)) {
            Ok(r) => {
                if let Some(e) = r.fehler {
                    log::error!("update_nach_start_zeigen: loeschen fehlgeschlagen: {e}");
                }
                r.zeigen
            }
            Err(e) => {
                log::error!("update_nach_start_zeigen: Speicher nicht lesbar: {e}");
                false
            }
        }
    })
}

#[tauri::command]
#[specta::specta]
pub fn update_call_begin(app: AppHandle) -> Result<String, String> {
    let id = GATE.lock().map_err(|_| "update_laeuft")?.start(Grund::Anruf, Instant::now())?;
    geaendert(&app);
    Ok(id.to_string())
}

#[tauri::command]
#[specta::specta]
pub fn update_call_end(app: AppHandle, id: String) -> Result<(), String> {
    let id = id.parse::<u64>().map_err(|_| "update_sitzung")?;
    let mut gate = GATE.lock().map_err(|_| "update_laeuft")?;
    if gate.starts.get(&id) == Some(&Grund::Anruf) {
        gate.starts.remove(&id);
    }
    drop(gate);
    geaendert(&app);
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct UpdateSpaeter {
    pub version: String,
    pub bis: f64,
}

#[derive(Debug, Clone, Serialize, Type)]
pub struct UpdateVerlauf {
    pub spaeter: Option<UpdateSpaeter>,
    pub aktualisiert_auf: Option<String>,
}

/// Ursache ins Log, der Oberflaeche bleibt der stabile Code `update_speicher`.
fn speicherfehler(schritt: &str, fehler: impl std::fmt::Display) -> &'static str {
    log::error!("update-vermerke: {schritt} fehlgeschlagen: {fehler}");
    "update_speicher"
}

static STARTVERSION: Mutex<Option<Option<String>>> = Mutex::new(None);

/// Eigene Schluessel im Einstellungsspeicher; kein Rueckschreiben alter AppSettings.
#[tauri::command]
#[specta::specta]
pub fn update_verlauf(app: AppHandle) -> Result<UpdateVerlauf, String> {
    use tauri_plugin_store::StoreExt;
    let store = app.store(crate::portable::store_path(crate::settings::SETTINGS_STORE_PATH))
        .map_err(|e| speicherfehler("oeffnen", e))?;
    let mut start = STARTVERSION.lock().map_err(|_| "update_speicher")?;
    if start.is_none() {
        let version = app.package_info().version.to_string();
        let neuer = update_vermerk::start_version_merken(&AppSpeicher(&*store), &version)
            .map_err(|e| speicherfehler("speichern", e))?;
        *start = Some(neuer);
    }
    Ok(UpdateVerlauf {
        spaeter: store.get("update_spaeter").and_then(|v| serde_json::from_value(v).ok()),
        aktualisiert_auf: start.as_ref().cloned().flatten(),
    })
}

#[tauri::command]
#[specta::specta]
pub fn update_spaeter(app: AppHandle, version: String, bis: f64) -> Result<(), String> {
    use tauri_plugin_store::StoreExt;
    if !bis.is_finite() || bis < 0.0 {
        return Err("update_frist".into());
    }
    let store = app.store(crate::portable::store_path(crate::settings::SETTINGS_STORE_PATH))
        .map_err(|e| speicherfehler("oeffnen", e))?;
    store.set("update_spaeter", serde_json::json!(UpdateSpaeter { version, bis }));
    store.save().map_err(|e| speicherfehler("speichern", e).into())
}

#[cfg(test)]
#[path = "update_gate_tests.rs"]
mod tests;
