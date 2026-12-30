//! Tauri-Befehle für Phonon-Stimmen-Entwürfe: designen (Gradium), feintunen (lokal),
//! veröffentlichen (lva#1235).
//!
//! ## NUR für die Oberfläche
//!
//! `phonon_design_generate`, `phonon_design_audition`, `phonon_design_adopt` und
//! `phonon_design_cancel` greifen auf Gradium zu (Credits, beim Übernehmen ein Platz für eigene
//! Stimmen) und sind ausschließlich ein Klick des Nutzers: nie Agentenbrücke, CLI, MCP, Start
//! oder Gesundheitsprüfung (Test `gradium_ist_nur_ueber_die_befehle_der_oberflaeche_erreichbar`).
//! Beim Designen verlässt keine Aufnahme einer Person den Rechner, nur die Beschreibung und der
//! Probetext; deshalb gibt es hier keine Einwilligungsabfrage wie beim Klonen.
//!
//! Die `phonon_draft_*`-Befehle arbeiten nur lokal.

use tauri::{AppHandle, Manager};

use super::phonon_voices::{blocking, secrets_dir, Ctx};
use crate::managers::model::download::Secret;
use crate::managers::tts::gradium::{self, Client, DesignJob, Phase};
use crate::managers::tts::phonon_clone::{
    self, JobGuard, JobSlot, PhononVoiceError, PhononVoiceErrorKind as K,
};
use crate::managers::tts::phonon_design::{
    bundled_voices, mean_of, DraftPatch, DraftSource, DraftStore, PhononDraft, TuneRequest,
    MAX_VERSIONS,
};
use crate::managers::tts::phonon_voices::{
    NewVoice, OwnVoice, ORIGIN_GRADIUM, ORIGIN_IMPORT, STORE_DIR,
};
use crate::managers::tts::providers::samples;

/// Ein Gradium-Auftrag dieser Seite zur Zeit (Doppelklick, zwei Fenster).
static DESIGN_JOB: JobSlot = JobSlot::new();

fn drafts(ctx: &Ctx) -> DraftStore {
    DraftStore {
        root: ctx.root.clone(),
    }
}

fn claim() -> Result<JobGuard<'static>, PhononVoiceError> {
    DESIGN_JOB.claim().ok_or_else(|| {
        PhononVoiceError::new(
            K::Busy,
            "Gradium arbeitet noch am vorigen Auftrag. Bitte warten oder abbrechen.",
        )
    })
}

async fn client(app: &AppHandle) -> Result<Client, PhononVoiceError> {
    let secrets = secrets_dir(app)?;
    let key: Secret = phonon_clone::load_key(&secrets)
        .map_err(|e| PhononVoiceError::new(K::KeyStore, e))?
        .ok_or_else(|| {
            PhononVoiceError::new(
                K::NoKey,
                "Es ist noch kein Gradium-API-Schlüssel eingetragen (Einstellungen > Ausgabe > Phonon).",
            )
        })?;
    let cfg = gradium::Config::production();
    let weg = crate::netz::proxy::weg_fuer_async(cfg.base.as_str()).await;
    Ok(Client::new(cfg, key, &weg)?)
}

// ---- Lokal ------------------------------------------------------------------------------------------

#[tauri::command]
#[specta::specta]
pub async fn phonon_drafts_list(app: AppHandle) -> Result<Vec<PhononDraft>, PhononVoiceError> {
    blocking(move || Ok(drafts(&Ctx::new(&app)).list())).await
}

#[tauri::command]
#[specta::specta]
pub async fn phonon_draft_create(
    app: AppHandle,
    name: String,
    language: String,
    traits: String,
    prompt: String,
    probe_text: String,
) -> Result<PhononDraft, PhononVoiceError> {
    blocking(move || {
        Ok(drafts(&Ctx::new(&app)).create(&name, &language, &traits, &prompt, &probe_text)?)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn phonon_draft_update(
    app: AppHandle,
    id: String,
    patch: DraftPatch,
) -> Result<PhononDraft, PhononVoiceError> {
    blocking(move || Ok(drafts(&Ctx::new(&app)).update(&id, patch)?)).await
}

#[tauri::command]
#[specta::specta]
pub async fn phonon_draft_delete(app: AppHandle, id: String) -> Result<(), PhononVoiceError> {
    blocking(move || Ok(drafts(&Ctx::new(&app)).delete(&id)?)).await
}

#[tauri::command]
#[specta::specta]
pub async fn phonon_draft_remove_candidate(
    app: AppHandle,
    id: String,
    embedding_id: String,
) -> Result<PhononDraft, PhononVoiceError> {
    blocking(move || Ok(drafts(&Ctx::new(&app)).remove_candidate(&id, &embedding_id)?)).await
}

#[tauri::command]
#[specta::specta]
pub async fn phonon_draft_remove_version(
    app: AppHandle,
    id: String,
    version: String,
) -> Result<PhononDraft, PhononVoiceError> {
    blocking(move || Ok(drafts(&Ctx::new(&app)).remove_version(&id, &version)?)).await
}

#[tauri::command]
#[specta::specta]
pub async fn phonon_draft_rename_version(
    app: AppHandle,
    id: String,
    version: String,
    label: String,
) -> Result<PhononDraft, PhononVoiceError> {
    blocking(move || Ok(drafts(&Ctx::new(&app)).rename_version(&id, &version, &label)?)).await
}

/// Gespeicherte Hörprobe eines Kandidaten (WAV); kein Netz.
#[tauri::command]
#[specta::specta]
pub async fn phonon_draft_candidate_audio(
    app: AppHandle,
    id: String,
    embedding_id: String,
) -> Result<Vec<u8>, PhononVoiceError> {
    blocking(move || {
        let store = drafts(&Ctx::new(&app));
        store.candidate_audio(&id, &embedding_id)?.ok_or_else(|| {
            PhononVoiceError::new(
                K::BadSource,
                "Für diesen Kandidaten gibt es noch keine Hörprobe.",
            )
        })
    })
    .await
}

/// Pfad einer Version, damit die Oberfläche sie über `tts_provider_preview("phonon", …)` mit dem
/// lokalen Phonon probehören kann.
#[tauri::command]
#[specta::specta]
pub async fn phonon_draft_version_path(
    app: AppHandle,
    id: String,
    version: String,
) -> Result<String, PhononVoiceError> {
    blocking(move || {
        Ok(drafts(&Ctx::new(&app))
            .version_path(&id, &version)?
            .to_string_lossy()
            .into_owned())
    })
    .await
}

/// Lokales Feintuning: Mischen und Charakter, Ergebnis als neue Version. Kein Netz.
#[tauri::command]
#[specta::specta]
pub async fn phonon_draft_tune(
    app: AppHandle,
    id: String,
    request: TuneRequest,
) -> Result<PhononDraft, PhononVoiceError> {
    blocking(move || {
        let ctx = Ctx::new(&app);
        let own: Vec<String> = ctx.store().list().into_iter().map(|v| v.id).collect();
        let mean = ctx
            .targets
            .iter()
            .map(|t| bundled_voices(&t.dir, &own))
            .find(|v| !v.is_empty())
            .and_then(|v| mean_of(&v));
        Ok(drafts(&ctx).tune(&id, &request, mean.as_ref().map(|m| (m.0.as_slice(), m.1)))?)
    })
    .await
}

/// Eine Version als eigene Stimme ablegen (oder die bisherige ersetzen).
#[tauri::command]
#[specta::specta]
pub async fn phonon_draft_publish(
    app: AppHandle,
    id: String,
    version: String,
    name: String,
    overwrite: bool,
) -> Result<OwnVoice, PhononVoiceError> {
    let handle = app.clone();
    let voice = blocking(move || {
        let ctx = Ctx::new(&app);
        let store = drafts(&ctx);
        let d = store.get(&id)?;
        let v = d
            .versions
            .iter()
            .find(|v| v.id == version)
            .cloned()
            .ok_or_else(|| PhononVoiceError::new(K::BadSource, "Unbekannte Version."))?;
        let bytes = store.version_bytes(&id, &version)?;
        let note: String = format!("Entwurf „{}“, {}: {}", d.name, v.label, v.note)
            .chars()
            .take(200)
            .collect();
        let (origin, voice_id, consent_at) = published_provenance(&d, &v.origin);
        let voice = ctx.store().add(
            NewVoice {
                name,
                bytes,
                origin,
                voice_id,
                language: d.language.clone(),
                consent_at,
                source_note: Some(note),
            },
            overwrite,
        )?;
        store.set_published(&id, &voice.id, &version)?;
        Ok(voice)
    })
    .await?;
    handle.state::<crate::sync::SyncEngine>().touch();
    samples::refresh_in_background(&handle, "phonon");
    Ok(voice)
}

/// Herkunft einer veröffentlichten Version. Stammt sie (auch gemischt) von der eigenen Stimme,
/// aus der der Entwurf entstand, bleiben deren Herkunft, Gradium-Kennung und
/// Einwilligungsnachweis erhalten. Ein reiner Design-Kandidat ist eine Gradium-Stimme ohne
/// Aufnahme einer Person und braucht keinen Einwilligungsnachweis.
pub(crate) fn published_provenance(
    d: &PhononDraft,
    version_origin: &str,
) -> (&'static str, String, Option<String>) {
    match &d.source {
        Some(src) if version_origin != "design" => (
            if src.origin == ORIGIN_IMPORT {
                ORIGIN_IMPORT
            } else {
                ORIGIN_GRADIUM
            },
            src.voice_id.clone(),
            src.consent_at.clone(),
        ),
        _ => (ORIGIN_GRADIUM, String::new(), None),
    }
}

/// „Bearbeiten“ einer eigenen Stimme: ihr Entwurf, oder ein neuer mit der Stimme als Version 1.
#[tauri::command]
#[specta::specta]
pub async fn phonon_draft_for_voice(
    app: AppHandle,
    voice_id: String,
) -> Result<PhononDraft, PhononVoiceError> {
    blocking(move || {
        let ctx = Ctx::new(&app);
        let store = drafts(&ctx);
        let voice = ctx
            .store()
            .list()
            .into_iter()
            .find(|v| v.id.eq_ignore_ascii_case(&voice_id))
            .ok_or_else(|| {
                PhononVoiceError::new(K::NotOwn, "Nur eigene Stimmen lassen sich bearbeiten.")
            })?;
        let source = DraftSource {
            voice: voice.id.clone(),
            origin: voice.origin.clone(),
            voice_id: voice.voice_id.clone(),
            consent_at: voice.consent_at.clone(),
        };
        if let Some(d) = store.for_voice(&voice_id) {
            // Ältere Entwürfe kennen ihre Ausgangsstimme noch nicht; nur aus „Bearbeiten“
            // entstandene (mit Version „voice“) bekommen sie nachgetragen.
            if d.source.is_none() && d.versions.iter().any(|v| v.origin == "voice") {
                return Ok(store.set_source(&d.id, source)?);
            }
            return Ok(d);
        }
        // `voice.id` stammt aus dem eigenen Index und ist schon auf [A-Za-z0-9_-] gefaltet.
        let master = ctx
            .root
            .join(STORE_DIR)
            .join(format!("{}.safetensors", voice.id));
        let bytes = std::fs::read(&master)
            .map_err(|_| PhononVoiceError::new(K::Io, "Die Stimmdatei ist nicht lesbar."))?;
        let lang = if voice.language.len() == 2 {
            voice.language.clone()
        } else {
            "de".into()
        };
        let d = store.create(&voice.name, &lang, "", "", "")?;
        store.set_source(&d.id, source)?;
        store.add_version(&d.id, &bytes, "voice", "Ausgangsstimme", &voice.name)?;
        Ok(store.set_published(&d.id, &voice.id, "v1")?)
    })
    .await
}

// ---- Gradium (Netz, nur Klick) --------------------------------------------------------------------

/// Kandidaten aus der Beschreibung des Entwurfs erzeugen und jeden einmal mit dem Probetext
/// anhören (Credits, kein Platz). Die Hörproben werden im Entwurf abgelegt.
#[tauri::command]
#[specta::specta]
pub async fn phonon_design_generate(
    app: AppHandle,
    id: String,
    samples: u8,
    cfg_scale: Option<f32>,
) -> Result<PhononDraft, PhononVoiceError> {
    let ctx = Ctx::new(&app);
    let store = drafts(&ctx);
    let d = store.get(&id)?;
    if d.probe_text.trim().is_empty() {
        return Err(PhononVoiceError::new(
            K::BadSource,
            "Bitte einen Probetext eingeben.",
        ));
    }
    let job = claim()?;
    let client = client(&app).await?;
    let cands = client
        .design_candidates(
            &DesignJob {
                prompt: d.prompt.clone(),
                language: d.language.clone(),
                samples,
                cfg_scale,
            },
            &job.cancel,
        )
        .await?;
    let pairs: Vec<(String, String)> = cands
        .iter()
        .map(|c| (c.embedding_id.clone(), c.expires_at.clone()))
        .collect();
    store.add_candidates(&id, &d.prompt, &pairs)?;
    let probe: String = d
        .probe_text
        .chars()
        .take(gradium::MAX_AUDITION_CHARS)
        .collect();
    for c in &cands {
        match client.audition(&c.embedding_id, &probe, &job.cancel).await {
            Ok(wav) => {
                store.set_candidate_audio(&id, &c.embedding_id, &wav)?;
            }
            Err(e) if e.kind == gradium::GradiumErrorKind::Cancelled => return Err(e.into()),
            Err(_) => log::warn!("Phonon-Design: Hörprobe eines Kandidaten fehlgeschlagen"),
        }
    }
    drop(job);
    Ok(store.get(&id)?)
}

/// Einen Kandidaten mit dem aktuellen Probetext neu anhören (Credits). Liefert die WAV.
#[tauri::command]
#[specta::specta]
pub async fn phonon_design_audition(
    app: AppHandle,
    id: String,
    embedding_id: String,
) -> Result<Vec<u8>, PhononVoiceError> {
    let ctx = Ctx::new(&app);
    let store = drafts(&ctx);
    let d = store.get(&id)?;
    if !d.candidates.iter().any(|c| c.embedding_id == embedding_id) {
        return Err(PhononVoiceError::new(K::BadSource, "Unbekannter Kandidat."));
    }
    let probe: String = d
        .probe_text
        .chars()
        .take(gradium::MAX_AUDITION_CHARS)
        .collect();
    let job = claim()?;
    let wav = client(&app)
        .await?
        .audition(&embedding_id, &probe, &job.cancel)
        .await?;
    store.set_candidate_audio(&id, &embedding_id, &wav)?;
    Ok(wav)
}

/// Kandidaten übernehmen: bei Gradium zur Stimme machen (ein Platz), die Phonon-Datei laden
/// und als Version ablegen. Mit `delete_remote` wird die Stimme danach im Gradium-Konto
/// gelöscht (der Platz wird laut Gradium zur nächsten Monatsgutschrift frei).
#[tauri::command]
#[specta::specta]
pub async fn phonon_design_adopt(
    app: AppHandle,
    id: String,
    embedding_id: String,
    delete_remote: bool,
) -> Result<PhononDraft, PhononVoiceError> {
    let ctx = Ctx::new(&app);
    let store = drafts(&ctx);
    let d = store.get(&id)?;
    let cand = d
        .candidates
        .iter()
        .find(|c| c.embedding_id == embedding_id)
        .cloned()
        .ok_or_else(|| PhononVoiceError::new(K::BadSource, "Unbekannter Kandidat."))?;
    // Die lokale Grenze vor dem Anlegen bei Gradium prüfen: sonst wäre ein Platz belegt und die
    // Stimme ließe sich hier nicht ablegen.
    if d.versions.len() >= MAX_VERSIONS {
        return Err(PhononVoiceError::new(
            K::TooMany,
            "Dieser Entwurf hat die Höchstzahl an Versionen. Bitte zuerst eine Version entfernen.",
        ));
    }
    let job = claim()?;
    let client = client(&app).await?;
    let name = if d.name.trim().is_empty() {
        "Entwurf".to_string()
    } else {
        d.name.clone()
    };
    // Eine schon angelegte Gradium-Stimme (früherer Versuch, Laden scheiterte) wird
    // wiederverwendet, statt einen weiteren Platz zu belegen. Gradium lehnt das Anlegen bei
    // vollem Kontingent selbst ab (409, ohne Platz zu verbrauchen).
    let uid = match cand.remote_uid.clone() {
        Some(uid) => uid,
        None => {
            let uid = client
                .convert_candidate(&embedding_id, &name, &cand.prompt, &job.cancel)
                .await?;
            store.set_candidate_uid(&id, &embedding_id, &uid)?;
            uid
        }
    };
    let noop = |_: Phase| {};
    let bytes = client.fetch_phonon_voice(&uid, &job.cancel, &noop).await?;
    let n = d.versions.len() + 1;
    store.add_version(
        &id,
        &bytes,
        "design",
        &format!("Kandidat {n}"),
        &format!("Aus Beschreibung: {}", cand.prompt),
    )?;
    store.mark_adopted(&id, &embedding_id)?;
    if delete_remote {
        if let Err(e) = client.delete_voice(&uid, &job.cancel).await {
            if e.kind == gradium::GradiumErrorKind::Cancelled {
                return Err(e.into());
            }
            log::warn!("Phonon-Design: Stimme im Gradium-Konto nicht gelöscht");
        }
    }
    drop(job);
    Ok(store.get(&id)?)
}

/// Laufenden Gradium-Auftrag dieser Seite abbrechen.
#[tauri::command]
#[specta::specta]
pub fn phonon_design_cancel() {
    DESIGN_JOB.cancel();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(source: Option<DraftSource>) -> PhononDraft {
        PhononDraft {
            id: "e1".into(),
            name: "x".into(),
            language: "de".into(),
            traits: String::new(),
            prompt: String::new(),
            probe_text: String::new(),
            candidates: Vec::new(),
            versions: Vec::new(),
            published_voice: None,
            published_version: None,
            source,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    #[test]
    fn bearbeitete_stimmen_behalten_herkunft_und_einwilligung() {
        let cloned = draft(Some(DraftSource {
            voice: "nele".into(),
            origin: ORIGIN_GRADIUM.into(),
            voice_id: "abc123".into(),
            consent_at: Some("2026-12-01T10:00:00Z".into()),
        }));
        for o in ["voice", "mix"] {
            let (origin, uid, consent) = published_provenance(&cloned, o);
            assert_eq!(origin, ORIGIN_GRADIUM);
            assert_eq!(uid, "abc123");
            assert_eq!(consent.as_deref(), Some("2026-12-01T10:00:00Z"));
        }
        // Ein neuer Design-Kandidat ist keine Aufnahme dieser Person.
        let (_, uid, consent) = published_provenance(&cloned, "design");
        assert!(uid.is_empty() && consent.is_none());

        let imported = draft(Some(DraftSource {
            voice: "imp".into(),
            origin: ORIGIN_IMPORT.into(),
            voice_id: String::new(),
            consent_at: None,
        }));
        assert_eq!(published_provenance(&imported, "mix").0, ORIGIN_IMPORT);
        assert_eq!(published_provenance(&draft(None), "mix").0, ORIGIN_GRADIUM);
    }
}
