use crate::managers::meetings::{
    aufnahmequellen::{
        self as quellen, Auftrag, Auswahl, AutoStand, Automatik, Bestand, Ordnerbestaetigung,
        Quelle, Rest,
    },
    queue::ImportQueue,
    recorder::MeetingRecorderManager,
    store::MeetingStore,
};
use crate::managers::workflows::{hub::WorkflowHub, trigger::folder};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

fn speicher(app: &AppHandle) -> Result<Arc<MeetingStore>, String> {
    app.try_state::<Arc<MeetingStore>>()
        .map(|s| Arc::clone(&s))
        .ok_or_else(|| "meetings_unavailable".into())
}

async fn mit_speicher<T: Send + 'static>(
    app: AppHandle,
    f: impl FnOnce(&Arc<MeetingStore>) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let store = speicher(&app)?;
    tauri::async_runtime::spawn_blocking(move || f(&store))
        .await
        .map_err(|_| "intern")?
}

async fn arbeiten<T: Send + 'static>(
    app: AppHandle,
    auftrag: String,
    f: impl FnOnce(&Arc<MeetingStore>, &Auftrag) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let job = Auftrag::neu(auftrag, Some(app.clone()))?;
    mit_speicher(app, move |store| job.ausfuehren(|| f(store, &job))).await
}

#[tauri::command]
#[specta::specta]
pub async fn meeting_sources_list(app: AppHandle) -> Result<Vec<Quelle>, String> {
    mit_speicher(app, |store| quellen::liste(store)).await
}

#[tauri::command]
#[specta::specta]
pub async fn meeting_sources_save(app: AppHandle, quelle: Quelle) -> Result<Quelle, String> {
    mit_speicher(app, move |store| quellen::speichern(store, quelle)).await
}

#[tauri::command]
#[specta::specta]
pub async fn meeting_sources_remove(app: AppHandle, id: String) -> Result<(), String> {
    mit_speicher(app, move |store| quellen::entfernen(store, &id)).await
}

/// K2: schaltet „Neue automatisch laden“ eines Ordners. `bestaetigt` ist die einmalige
/// Bestaetigung der Einwilligung fuer alle kuenftigen Aufnahmen aus diesem Ordner.
#[tauri::command]
#[specta::specta]
pub async fn meeting_sources_auto_set(
    app: AppHandle,
    id: String,
    an: bool,
    bestand_laden: bool,
    bestaetigt: bool,
) -> Result<Quelle, String> {
    let melder = Some(app.clone());
    let quelle = mit_speicher(app, move |store| {
        quellen::automatik_setzen(store, &id, an, bestand_laden, bestaetigt, melder)
    })
    .await?;
    wecken();
    Ok(quelle)
}

/// Dateien im privaten Ordner, ueber die der Nutzer entscheiden muss.
#[tauri::command]
#[specta::specta]
pub async fn meeting_sources_leftovers(
    app: AppHandle,
    auftrag: String,
) -> Result<Vec<Rest>, String> {
    let job = Auftrag::neu(auftrag, Some(app.clone()))?;
    mit_speicher(app, move |store| quellen::reste(store, &job)).await
}

/// Antwort des Nutzers: diese Restdatei loeschen oder behalten.
#[tauri::command]
#[specta::specta]
pub async fn meeting_sources_leftover_resolve(
    app: AppHandle,
    auftrag: String,
    pfad: String,
    loeschen: bool,
) -> Result<(), String> {
    let job = Auftrag::neu(auftrag, Some(app.clone()))?;
    mit_speicher(app, move |store| {
        quellen::rest_klaeren(store, &job, &pfad, loeschen)
    })
    .await
}

/// Neue Kopie fuer ein Gespraech, dessen Kopie fehlt, aus einer Datei mit demselben Inhalt.
#[tauri::command]
#[specta::specta]
pub async fn meeting_sources_copy_renew(
    app: AppHandle,
    auftrag: String,
    pfad: String,
    quelle: String,
) -> Result<(), String> {
    let job = Auftrag::neu(auftrag, Some(app.clone()))?;
    mit_speicher(app, move |store| {
        quellen::kopie_erneuern(store, &job, &pfad, &quelle)
    })
    .await
}

/// Beruht die Einwilligung dieses Gespraechs auf der dauerhaften Bestaetigung fuer einen Ordner?
#[tauri::command]
#[specta::specta]
pub async fn meeting_consent_basis(
    app: AppHandle,
    meeting_id: String,
) -> Result<Option<Ordnerbestaetigung>, String> {
    mit_speicher(app, move |store| {
        quellen::ordnerbestaetigung(store, &meeting_id)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub fn meeting_sources_auto_status() -> Vec<AutoStand> {
    quellen::auto_stand()
}

/// Takt der Automatik. Eine fertige Datei laedt, sobald sie 30 Sekunden unveraendert liegt.
const TAKT: Duration = Duration::from_secs(15);
static WECKER: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

fn wecken() {
    if let Ok(mut w) = WECKER.0.lock() {
        *w = true;
        WECKER.1.notify_all();
    }
}

/// Ende der App: keinen neuen Import mehr beginnen, laufende Auftraege abbrechen.
pub fn automatik_beenden() {
    quellen::alle_abbrechen();
    wecken();
}

/// Startet den Automatik-Takt der Gespraeche. Waehrend einer Aufnahme ruht er: sie hat Vorrang,
/// und die Import-Warteschlange stuende ohnehin.
pub fn automatik_starten(app: AppHandle) {
    let start = std::thread::Builder::new().name("meeting-sources".into());
    let lauf = start.spawn(move || {
        let mut automatik = Automatik::default();
        let mut letzter = None;
        if let Some(store) = app.try_state::<Arc<MeetingStore>>() {
            let _ = quellen::aufraeumen(&store);
        }
        loop {
            if let Ok(w) = WECKER.0.lock() {
                if let Ok((mut w, _)) = WECKER.1.wait_timeout_while(w, TAKT, |w| !*w) {
                    *w = false;
                }
            }
            if crate::model_lifecycle::is_exiting() {
                return;
            }
            if app
                .try_state::<Arc<MeetingRecorderManager>>()
                .is_some_and(|r| r.is_recording())
            {
                continue;
            }
            let fehler = takt(&app, &mut automatik).err();
            if fehler != letzter {
                if let Some(code) = &fehler {
                    log::warn!("meetings: Automatik der Aufnahmeordner steht: {code}");
                }
                letzter = fehler;
            }
        }
    });
    if let Err(e) = lauf {
        log::error!("meetings: Automatik der Aufnahmeordner nicht gestartet: {e}");
    }
}

fn takt(app: &AppHandle, automatik: &mut Automatik) -> Result<(), String> {
    let store = speicher(app)?;
    if !quellen::liste(&store)?.iter().any(|q| q.automatisch) {
        return Ok(());
    }
    let queue = warteschlange(app)?;
    let hub = app
        .try_state::<Arc<WorkflowHub>>()
        .ok_or("meetings_unavailable")?;
    let ablaeufe = folder::import_folders(hub.engine(), store.db_path())?;
    let neu = automatik.takt(&store, Some(app), &|pfad| {
        ablaeufe
            .iter()
            .any(|p| quellen::gleicher_ordner(Path::new(p), pfad))
    })?;
    if !neu.is_empty() {
        queue.notify();
        let _ = app.emit("meeting-sources-auto", neu);
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn meeting_sources_scan(
    app: AppHandle,
    auftrag: String,
    ids: Vec<String>,
) -> Result<Bestand, String> {
    arbeiten(app, auftrag, move |store, job| {
        quellen::bestand(store, job, &ids)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn meeting_sources_check(
    app: AppHandle,
    auftrag: String,
    pfade: Vec<String>,
) -> Result<Bestand, String> {
    arbeiten(app, auftrag, move |store, job| {
        quellen::pfade(store, job, pfade)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub fn meeting_sources_cancel(auftrag: String) -> bool {
    quellen::abbrechen(&auftrag)
}

fn warteschlange(app: &AppHandle) -> Result<Arc<ImportQueue>, String> {
    app.try_state::<Arc<ImportQueue>>()
        .map(|s| Arc::clone(&s))
        .ok_or_else(|| "meetings_unavailable".into())
}

#[tauri::command]
#[specta::specta]
pub async fn meeting_sources_import_all(
    app: AppHandle,
    auftrag: String,
    ids: Vec<String>,
    consent_confirmed: bool,
) -> Result<Vec<String>, String> {
    let queue = warteschlange(&app)?;
    arbeiten(app, auftrag, move |store, job| {
        let result = quellen::alle(store, job, &ids, consent_confirmed);
        queue.notify();
        result
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn meeting_sources_import(
    app: AppHandle,
    auftrag: String,
    auswahl: Vec<Auswahl>,
    projekt_id: Option<String>,
    zusammen: bool,
    consent_confirmed: bool,
) -> Result<Vec<String>, String> {
    let queue = warteschlange(&app)?;
    arbeiten(app.clone(), auftrag, move |store, job| {
        let result = quellen::auswahl(store, job, auswahl, projekt_id, zusammen, consent_confirmed);
        queue.notify();
        if zusammen {
            if let Ok(ids) = &result {
                if let Some(ziel) = ids.first() {
                    crate::managers::meetings::parts::after_import(&app, store, ziel);
                }
            }
        }
        result
    })
    .await
}
