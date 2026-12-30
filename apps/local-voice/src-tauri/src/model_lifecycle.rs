//! Tray presence and bounded best-effort cleanup of models used by this app.
pub mod logic;
mod ollama;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Manager};

use crate::managers::llm::LocalLlmServer;
use logic::{cached_llm_loaded, loaded_model, ollama_endpoint, LlmTarget as Target};
pub use ollama::{remember_ollama, unload_ollama_on_exit};
use ollama::{running_models, unload_ollama};

static PRESENCE: Mutex<Option<(Target, bool)>> = Mutex::new(None);
static EXITING: AtomicBool = AtomicBool::new(false);

pub fn begin_exit() {
    EXITING.store(true, Ordering::Release);
}

pub fn is_exiting() -> bool {
    EXITING.load(Ordering::Acquire)
}

fn active_target(app: &AppHandle) -> Option<Target> {
    let settings = crate::settings::get_settings(app);
    let provider = settings.active_post_process_provider()?;
    let model = settings.post_process_models.get(&provider.id)?.clone();
    if model.trim().is_empty() {
        return None;
    }
    if crate::managers::llm::is_local(provider) {
        Some(Target::Owned(model))
    } else if crate::llm_client::is_ollama(provider)
        && ollama_endpoint(&provider.base_url, "ps").is_some()
    {
        Some(Target::Ollama {
            base: provider.base_url.clone(),
            model,
        })
    } else {
        None
    }
}

fn owned_loaded(app: &AppHandle, model: &str) -> bool {
    app.try_state::<Arc<LocalLlmServer>>()
        .is_some_and(|server| server.is_serving(model))
}

/// Menu creation never waits for HTTP; stale results from a different target do not enable it.
pub fn llm_unload_enabled(app: &AppHandle) -> bool {
    let Some(target) = active_target(app) else {
        return false;
    };
    if let Target::Owned(model) = &target {
        return owned_loaded(app, model);
    }
    cached_llm_loaded(
        &target,
        PRESENCE.lock().unwrap_or_else(|e| e.into_inner()).as_ref(),
    )
}

async fn refresh_presence(app: &AppHandle) {
    let target = active_target(app);
    let loaded = match &target {
        Some(Target::Owned(model)) => owned_loaded(app, model),
        Some(Target::Ollama { base, model }) => {
            loaded_model(model, &running_models(base).await).is_some()
        }
        None => false,
    };
    let next = target.map(|t| (t, loaded));
    let changed = {
        let mut presence = PRESENCE.lock().unwrap_or_else(|e| e.into_inner());
        let changed = *presence != next;
        *presence = next;
        changed
    };
    if changed && !EXITING.load(Ordering::Acquire) {
        crate::tray::update_tray_menu(app, None);
    }
}

pub fn start_monitor(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        while !EXITING.load(Ordering::Acquire) {
            refresh_presence(&app).await;
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    });
}

pub async fn unload_active_llm(app: &AppHandle) {
    if EXITING.load(Ordering::Acquire) {
        return;
    }
    match active_target(app) {
        Some(Target::Owned(model)) if owned_loaded(app, &model) => {
            if let Some(server) = app.try_state::<Arc<LocalLlmServer>>() {
                server.stop();
            }
        }
        Some(Target::Ollama { base, model }) => {
            // Recheck at click time; unload this model only, never every model in /api/ps.
            if let Some(name) = loaded_model(&model, &running_models(&base).await) {
                unload_ollama(&base, name).await;
            }
        }
        _ => {}
    }
    refresh_presence(app).await;
    if !EXITING.load(Ordering::Acquire) {
        crate::tray::update_tray_menu(app, None);
    }
}
