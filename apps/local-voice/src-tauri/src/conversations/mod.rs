//! Dauerhafte Sprachgespräche (Paket U3).
//!
//! `store` hält die SQLite-Datei `conversations.db` im Format des
//! Unterhaltungs-Vertrags der Suite; dieses Modul stellt sie als Tauri-Befehle
//! bereit. Die Gesprächsführung selbst bleibt in `voice_call` und im Frontend.
//!
//! Alle Befehle laufen auf einem Blockier-Thread (SQLite). Fehlermeldungen
//! enthalten nie Titel oder Beitragstexte, und es wird nichts davon geloggt.

pub mod store;

#[cfg(test)]
mod tests;

use std::sync::Arc;

use tauri::{AppHandle, Manager};

use store::{
    Conversation, ConversationDetail, ConversationEntry, ConversationStore, ConversationSummary,
    NewEntry,
};

fn speicher(app: &AppHandle) -> Result<Arc<ConversationStore>, String> {
    app.try_state::<Arc<ConversationStore>>()
        .map(|s| s.inner().clone())
        .ok_or_else(|| "Der Gesprächsverlauf ist nicht verfügbar.".to_string())
}

/// Führt `f` auf einem Blockier-Thread gegen den Speicher aus.
async fn run<T, F>(app: &AppHandle, f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(&ConversationStore) -> anyhow::Result<T> + Send + 'static,
{
    let store = speicher(app)?;
    tauri::async_runtime::spawn_blocking(move || f(&store))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// Zusammenfassungen der Gespräche: Angeheftete zuerst, dann nach letzter
/// Änderung absteigend. Archivierte nur mit `include_archived`.
#[tauri::command]
#[specta::specta]
pub async fn conversations_list(
    app: AppHandle,
    include_archived: bool,
) -> Result<Vec<ConversationSummary>, String> {
    run(&app, move |s| s.list(include_archived)).await
}

/// Eine Unterhaltung mit allen Beiträgen, älteste zuerst.
#[tauri::command]
#[specta::specta]
pub async fn conversation_get(app: AppHandle, id: String) -> Result<ConversationDetail, String> {
    run(&app, move |s| s.get(&id)).await
}

/// Legt eine leere Unterhaltung an (`kind` = `voice`, Datenklasse INTERNAL). Mit `project_id` gehört
/// sie zu einem Suite-Projekt (`scope.project_id`, lva#365 P4c-2): Das Projekt muss es geben und darf
/// nicht archiviert sein, und das Gespräch trägt die Datenklasse des Projekts (Momentaufnahme, das
/// Versandtor liest sie bei jedem Versand frisch). Die Bindung wird nur hier gesetzt; kein Befehl
/// ändert sie danach.
#[tauri::command]
#[specta::specta]
pub async fn conversation_create(
    app: AppHandle,
    title: Option<String>,
    project_id: Option<String>,
) -> Result<Conversation, String> {
    let Some(projekt) = project_id else {
        return frei_anlegen(speicher(&app)?, title).await;
    };
    let _schutz = crate::projekte::versandschutz::schreiben().await;
    let (klasse, besonders) =
        crate::projekte::zustand::projekt_fuer_gespraech(&app, &projekt).await?;
    run(&app, move |s| {
        s.create_in_project_class(title, &projekt, &klasse, besonders)
    })
    .await
}

/// Gespräch ohne Projekt. Die Schreibsperre erneuert den geteilten Versandbestand, sonst fehlte ihm
/// das neue Gespräch (lva#1414).
pub(crate) async fn frei_anlegen(
    store: Arc<ConversationStore>,
    title: Option<String>,
) -> Result<Conversation, String> {
    let _schutz = crate::projekte::versandschutz::schreiben().await;
    tauri::async_runtime::spawn_blocking(move || store.create(title))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// Ändert Titel, Anheften und Archiv; nicht gesetzte Felder bleiben.
#[tauri::command]
#[specta::specta]
pub async fn conversation_update(
    app: AppHandle,
    id: String,
    title: Option<String>,
    pinned: Option<bool>,
    archived: Option<bool>,
) -> Result<Conversation, String> {
    run(&app, move |s| s.update(&id, title, pinned, archived)).await
}

/// Heftet ein Gespräch an oder löst es.
#[tauri::command]
#[specta::specta]
pub async fn conversation_set_pinned(
    app: AppHandle,
    id: String,
    pinned: bool,
) -> Result<Conversation, String> {
    run(&app, move |s| s.set_pinned(&id, pinned)).await
}

/// Löscht die Unterhaltung samt aller Beiträge. Gehörte sie zu einem Projekt, vergisst das Versandtor
/// ihre Antworten (`gespraech_vergessen`, lva#365 P4c-2) und merkt sich die Kennung als gelöscht.
#[tauri::command]
#[specta::specta]
pub async fn conversation_delete(app: AppHandle, id: String) -> Result<(), String> {
    let war_projekt = loeschen(speicher(&app)?, id.clone()).await?;
    if war_projekt {
        crate::voice_call::projekt::gespraech_vergessen(&app, &id).await;
    }
    Ok(())
}

/// Löscht unter der Schreibsperre: Eine laufende Übergabe endet zuerst, jede spätere sieht das Gespräch
/// nicht mehr. War es geschützt, werden vorher die nicht freien Gespräche dauerhaft gesperrt. Das gilt neben
/// geschütztem Bestand für jedes Projektgespräch, auch das eines gelöschten Projekts.
pub(crate) async fn loeschen(store: Arc<ConversationStore>, id: String) -> Result<bool, String> {
    use crate::projekte::versandschutz::{gespraech_geschuetzt, schreiben, Bestandslage};
    let lage = Bestandslage::holen().await;
    let _schutz = schreiben().await;
    let bestand = lage.geschuetzt().await;
    tauri::async_runtime::spawn_blocking(move || {
        let im_projekt = !matches!(store.project_binding(&id), Ok(store::ProjectBinding::None));
        if (gespraech_geschuetzt(&store, &id) || im_projekt && bestand)
            && !store.unfreie_sperren()?
        {
            anyhow::bail!("Die Gesprächssperren ließen sich nicht sichern.");
        }
        // Der Grabstein eines Projektgesprächs steht vor dem Löschen (`gespraech_loeschen`).
        crate::voice_call::projekt::gespraech_loeschen(&store, &id)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

/// Hängt einen Beitrag an. Entzieht er dem Gespräch die Freigabe (Anhang, fremder Text), wartet er auf
/// eine laufende Übergabe und sperrt das Gespräch neben geschütztem Bestand gleich dauerhaft; ein
/// gewöhnlicher Beitrag nicht.
pub(crate) async fn anhaengen(
    store: Arc<ConversationStore>,
    conversation_id: String,
    entry: NewEntry,
) -> Result<ConversationEntry, String> {
    let _schutz = if entry.entzieht_freigabe() {
        let entzogen = crate::projekte::versandschutz::freigabe_entziehen(&store, &conversation_id);
        Some(entzogen.await?)
    } else {
        None
    };
    tauri::async_runtime::spawn_blocking(move || store.append_entry(&conversation_id, entry))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// Hängt einen Beitrag an und setzt `updated_at` der Unterhaltung.
#[tauri::command]
#[specta::specta]
pub async fn conversation_append_entry(
    app: AppHandle,
    conversation_id: String,
    entry: NewEntry,
) -> Result<ConversationEntry, String> {
    anhaengen(speicher(&app)?, conversation_id, entry).await
}

/// Ändert Text und Status eines Beitrags (unterbrochene, schon gespeicherte Antwort).
#[tauri::command]
#[specta::specta]
pub async fn conversation_update_entry(
    app: AppHandle,
    id: String,
    text: String,
    status: String,
) -> Result<ConversationEntry, String> {
    run(&app, move |s| s.update_entry(&id, text, status)).await
}
