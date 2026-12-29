use crate::managers::meetings::{
    aufnahmequellen::{self as quellen, Auftrag, Auswahl, Bestand, Quelle},
    queue::ImportQueue,
    store::MeetingStore,
};
use std::path::Path;
use std::sync::Arc;
use tauri::{AppHandle, Manager};

async fn dateien<T: Send + 'static>(
    app: AppHandle,
    f: impl FnOnce(&Path) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = crate::portable::app_data_dir(&app).map_err(|_| "app_daten")?;
        f(&dir)
    })
    .await
    .map_err(|_| "intern")?
}

async fn arbeiten<T: Send + 'static>(
    app: AppHandle,
    auftrag: String,
    f: impl FnOnce(&Path, &Arc<MeetingStore>, &Auftrag) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let store = app
        .try_state::<Arc<MeetingStore>>()
        .map(|s| Arc::clone(&s))
        .ok_or("meetings_unavailable")?;
    let job = Auftrag::neu(auftrag, Some(app.clone()))?;
    dateien(app, move |dir| job.ausfuehren(|| f(dir, &store, &job))).await
}

#[tauri::command]
#[specta::specta]
pub async fn meeting_sources_list(app: AppHandle) -> Result<Vec<Quelle>, String> {
    dateien(app, quellen::liste).await
}

#[tauri::command]
#[specta::specta]
pub async fn meeting_sources_save(app: AppHandle, quelle: Quelle) -> Result<Quelle, String> {
    dateien(app, move |dir| quellen::speichern(dir, quelle)).await
}

#[tauri::command]
#[specta::specta]
pub async fn meeting_sources_remove(app: AppHandle, id: String) -> Result<(), String> {
    dateien(app, move |dir| quellen::entfernen(dir, &id)).await
}

#[tauri::command]
#[specta::specta]
pub async fn meeting_sources_scan(
    app: AppHandle,
    auftrag: String,
    ids: Vec<String>,
) -> Result<Bestand, String> {
    arbeiten(app, auftrag, move |dir, store, job| {
        quellen::bestand(dir, store, job, &ids)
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
    arbeiten(app, auftrag, move |dir, store, job| {
        quellen::pfade(dir, store, job, pfade)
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
    arbeiten(app, auftrag, move |dir, store, job| {
        let result = quellen::alle(dir, store, job, &ids, consent_confirmed);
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
    arbeiten(app.clone(), auftrag, move |dir, store, job| {
        let result = quellen::auswahl(
            dir,
            store,
            job,
            auswahl,
            projekt_id,
            zusammen,
            consent_confirmed,
        );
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
