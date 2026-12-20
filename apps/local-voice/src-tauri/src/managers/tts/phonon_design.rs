//! Entwürfe eigener Phonon-Stimmen: Kandidaten, Versionen, lokales Feintuning (lva#1235).
//!
//! Ein Entwurf ist der Arbeitsstand einer Stimme, bevor sie (wieder) als eigene Stimme in der
//! Stimmenliste steht. Er liegt unter `<app_data>/tts/phonon/entwuerfe/<id>/` (`entwurf.json`,
//! Hörproben der Kandidaten als WAV, Versionen als `.safetensors`) und überlebt Neustarts.
//!
//! * **Kandidaten** kommen aus Gradium Voice Design. Sie sind noch keine Stimme und belegen
//!   keinen Platz im Gradium-Konto; ihre Hörproben werden hier abgelegt, damit das Vergleichen
//!   kein zweites Mal Credits kostet.
//! * **Versionen** sind Phonon-Stimmdateien. Sie entstehen durch Übernehmen eines Kandidaten
//!   (Netz, ein Platz), aus einer vorhandenen eigenen Stimme (Bearbeiten) oder LOKAL durch
//!   Feintuning: Mischen zweier Versionen und Verstärken bzw. Abschwächen des Charakters.
//!   Jede Version lässt sich sofort mit dem lokalen Phonon probehören (ihr Pfad geht als
//!   `--voice` an `ptts`).
//! * **Veröffentlichen** legt eine Version als eigene Stimme ab ([`super::phonon_voices`]);
//!   der Entwurf bleibt erhalten, „Bearbeiten“ führt zu ihm zurück.
//!
//! ## Feintuning ohne Netz
//!
//! Eine Phonon-Stimme ist der Tensor `speaker_wavs` [1, 512, T] (latente Rahmen der
//! Referenz). Mischen ist eine lineare Überblendung zweier solcher Tensoren (bei
//! unterschiedlichem T auf das kürzere gekürzt). „Charakter“ skaliert den Abstand zum
//! Mittel der mitgelieferten Modellstimmen: unter 1 wird die Stimme neutraler, über 1
//! ausgeprägter. Beides ist eine Näherung im latenten Raum; ob es gut klingt, entscheidet
//! das Probehören — darum entsteht jede Änderung als neue Version und nichts wird überschrieben.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use specta::Type;

use super::phonon_voices::{validate_voice_bytes, VoiceError, MAX_VOICE_BYTES};

/// Ordner der Entwürfe unter `<app_data>/tts/phonon/`.
pub const DRAFTS_DIR: &str = "entwuerfe";
const DRAFT_FILE: &str = "entwurf.json";
/// Obergrenzen, damit ein Entwurf nicht unbemerkt wächst.
pub const MAX_DRAFTS: usize = 50;
pub const MAX_CANDIDATES: usize = 40;
pub const MAX_VERSIONS: usize = 40;
/// Merkmale der Oberfläche (undurchsichtiges JSON), höchstens so groß.
const MAX_TRAITS_BYTES: usize = 8 * 1024;
const MAX_TEXT_CHARS: usize = 600;
const MAX_NAME_CHARS: usize = 40;
const MAX_AUDIO_BYTES: usize = 8 * 1024 * 1024;
/// Mischanteil und Charakterfaktor (einschließlich).
pub const MIX_RANGE: (f32, f32) = (0.0, 1.0);
pub const CHARACTER_RANGE: (f32, f32) = (0.5, 1.6);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct DraftCandidate {
    /// Kennung des Kandidaten bei Gradium (`vox_emb_…`).
    pub embedding_id: String,
    /// Beschreibung, aus der er entstand.
    pub prompt: String,
    /// Hörprobe im Entwurfsordner (leer, solange noch nicht angehört).
    #[serde(default)]
    pub audio_file: String,
    #[serde(default)]
    pub expires_at: String,
    pub created_at: String,
    /// Schon übernommen (Version mit dieser Herkunft vorhanden).
    #[serde(default)]
    pub adopted: bool,
    /// Gradium-Stimme, die beim Übernehmen schon angelegt wurde (belegt einen Platz). Wird
    /// sofort nach dem Anlegen gespeichert, damit ein späterer Fehler beim Laden keinen zweiten
    /// Platz kostet: der nächste Versuch nimmt diese Kennung wieder auf.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_uid: Option<String>,
}

/// Herkunft der eigenen Stimme, aus der ein Entwurf über „Bearbeiten“ entstand. Beim
/// Veröffentlichen einer daraus abgeleiteten Version bleiben Herkunft, Gradium-Kennung und
/// Einwilligungsnachweis erhalten.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct DraftSource {
    pub voice: String,
    pub origin: String,
    #[serde(default)]
    pub voice_id: String,
    #[serde(default)]
    pub consent_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct DraftVersion {
    /// `v1`, `v2`, …
    pub id: String,
    /// Frei wählbare Bezeichnung („wärmer“, „Mischung 70/30“).
    pub label: String,
    /// Dateiname im Entwurfsordner.
    pub file: String,
    /// `design`, `voice` (aus eigener Stimme), `mix`.
    pub origin: String,
    /// Woraus genau (Kandidat, Stimme, Mischformel).
    pub note: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct PhononDraft {
    pub id: String,
    pub name: String,
    pub language: String,
    /// Zustand des Beschreibungs-Baukastens (JSON der Oberfläche).
    pub traits: String,
    pub prompt: String,
    pub probe_text: String,
    pub candidates: Vec<DraftCandidate>,
    pub versions: Vec<DraftVersion>,
    /// Kennung der eigenen Stimme, als die zuletzt veröffentlicht wurde.
    #[serde(default)]
    pub published_voice: Option<String>,
    /// Version, die zuletzt veröffentlicht wurde.
    #[serde(default)]
    pub published_version: Option<String>,
    /// Eigene Stimme, aus der der Entwurf entstand („Bearbeiten“).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<DraftSource>,
    pub created_at: String,
    pub updated_at: String,
}

/// Änderbare Felder eines Entwurfs (`None` = unverändert).
#[derive(Debug, Clone, Default, Deserialize, Type)]
pub struct DraftPatch {
    pub name: Option<String>,
    pub language: Option<String>,
    pub traits: Option<String>,
    pub prompt: Option<String>,
    pub probe_text: Option<String>,
}

/// Lokales Feintuning: `b` (Version) mit Anteil `weight` zu `a` mischen, dann Charakter.
#[derive(Debug, Clone, Deserialize, Type)]
pub struct TuneRequest {
    pub a: String,
    pub b: Option<String>,
    pub weight: f32,
    pub character: f32,
    pub label: String,
}

fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn io(e: &std::io::Error) -> VoiceError {
    VoiceError::Io(format!(
        "Der Entwurfsordner lässt sich nicht beschreiben ({}).",
        e.kind()
    ))
}

fn invalid(m: &str) -> VoiceError {
    VoiceError::InvalidName(m.to_string())
}

fn clip(s: &str, max: usize) -> String {
    s.chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Eine Sperre für alle schreibenden Zugriffe auf Entwürfe: Lesen, Kennung vergeben, Datei
/// und `entwurf.json` schreiben geschehen so am Stück. Die Vorgänge sind lokal und kurz.
static DRAFT_LOCK: Mutex<()> = Mutex::new(());

fn lock() -> MutexGuard<'static, ()> {
    DRAFT_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Ist `p` ein Link oder (Windows) ein Reparse Point? Fehlt der Pfad, ist das kein Link.
fn is_link(p: &Path) -> bool {
    let Ok(m) = fs::symlink_metadata(p) else {
        return false;
    };
    if m.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    false
}

fn no_link(p: &Path) -> Result<(), VoiceError> {
    if is_link(p) {
        return Err(VoiceError::Io(
            "Im Entwurfsordner liegt eine Verknüpfung; sie wird nicht verwendet.".into(),
        ));
    }
    Ok(())
}

fn read_plain(p: &Path) -> Result<Vec<u8>, VoiceError> {
    no_link(p)?;
    fs::read(p).map_err(|e| io(&e))
}

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Schreibt über eine exklusiv neu angelegte Datei mit eindeutigem Namen und benennt sie
/// dann um. `create_new` folgt keinem vorhandenen Link; das Umbenennen ersetzt höchstens
/// einen Link selbst, nie dessen Ziel.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), VoiceError> {
    no_link(path)?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| invalid("Ungültiger Dateiname."))?;
    let tmp = path.with_file_name(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        TMP_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    {
        use std::io::Write;
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|e| io(&e))?;
        let res = f.write_all(bytes).and_then(|_| f.sync_all());
        if let Err(e) = res {
            drop(f);
            let _ = fs::remove_file(&tmp);
            return Err(io(&e));
        }
    }
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        io(&e)
    })
}

fn valid_version_id(v: &str) -> bool {
    v.len() <= 8
        && v.strip_prefix('v')
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Dateinamen leiten sich nur aus geprüften Kennungen ab.
fn version_file(vid: &str) -> String {
    format!("{vid}.safetensors")
}

fn probe_file(eid: &str) -> String {
    format!("probe-{eid}.wav")
}

/// Ein gelesener Entwurf muss zu seinem Ordner passen und darf nur auf eigene Dateien zeigen
/// (keine absoluten Pfade, kein `..`): sonst gilt er als beschädigt.
fn check_loaded(id: &str, d: &PhononDraft) -> Result<(), VoiceError> {
    let bad = || invalid("Der Entwurf ist beschädigt.");
    if d.id != id {
        return Err(bad());
    }
    for v in &d.versions {
        if !valid_version_id(&v.id) || v.file != version_file(&v.id) {
            return Err(bad());
        }
    }
    for c in &d.candidates {
        if !valid_id(&c.embedding_id)
            || !(c.audio_file.is_empty() || c.audio_file == probe_file(&c.embedding_id))
            || c.remote_uid.as_deref().is_some_and(|u| !valid_id(u))
        {
            return Err(bad());
        }
    }
    if d.published_version
        .as_deref()
        .is_some_and(|v| !valid_version_id(v))
    {
        return Err(bad());
    }
    Ok(())
}

// ---- Tensor-Rechnung --------------------------------------------------------------------------------

/// `speaker_wavs` als F32-Werte (Reihenfolge [1, 512, T]) und T.
pub fn read_speaker(bytes: &[u8]) -> Result<(Vec<f32>, usize), VoiceError> {
    validate_voice_bytes(bytes)?;
    let bad = |m: &str| VoiceError::InvalidFile(m.to_string());
    let hlen = u64::from_le_bytes(bytes[..8].try_into().expect("8 Byte")) as usize;
    let header: Value =
        serde_json::from_slice(&bytes[8..8 + hlen]).map_err(|_| bad("Kopf unlesbar."))?;
    let t = &header["speaker_wavs"];
    let shape: Vec<usize> = t["shape"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_u64)
                .map(|v| v as usize)
                .collect()
        })
        .unwrap_or_default();
    let offs: Vec<usize> = t["data_offsets"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_u64)
                .map(|v| v as usize)
                .collect()
        })
        .unwrap_or_default();
    if shape.len() != 3 || offs.len() != 2 {
        return Err(bad("Form unlesbar."));
    }
    let data = &bytes[8 + hlen + offs[0]..8 + hlen + offs[1]];
    let values: Vec<f32> = match t["dtype"].as_str() {
        Some("F32") => data
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes(c.try_into().expect("4 Byte")))
            .collect(),
        Some("F64") => data
            .chunks_exact(8)
            .map(|c| f64::from_le_bytes(c.try_into().expect("8 Byte")) as f32)
            .collect(),
        Some("BF16") => data
            .chunks_exact(2)
            .map(|c| f32::from_bits((u16::from_le_bytes([c[0], c[1]]) as u32) << 16))
            .collect(),
        Some("F16") => data
            .chunks_exact(2)
            .map(|c| f16_to_f32(u16::from_le_bytes([c[0], c[1]])))
            .collect(),
        _ => return Err(bad("Unbekannter Datentyp.")),
    };
    if values.iter().any(|v| !v.is_finite()) {
        return Err(bad("Die Stimme enthält ungültige Zahlen."));
    }
    Ok((values, shape[2]))
}

fn f16_to_f32(h: u16) -> f32 {
    let sign = ((h >> 15) & 1) as u32;
    let exp = ((h >> 10) & 0x1f) as i32;
    let frac = (h & 0x3ff) as f32;
    let v = match exp {
        0 => frac * 2f32.powi(-24),
        31 => f32::INFINITY,
        _ => (1.0 + frac / 1024.0) * 2f32.powi(exp - 15),
    };
    if sign == 1 {
        -v
    } else {
        v
    }
}

/// Eine Phonon-Stimmdatei aus F32-Werten [1, 512, T] schreiben.
pub fn write_speaker(values: &[f32], frames: usize) -> Vec<u8> {
    assert_eq!(values.len(), 512 * frames, "Form [1, 512, T]");
    let n = values.len() * 4;
    let mut header = json!({
        "speaker_wavs": {"dtype": "F32", "shape": [1, 512, frames], "data_offsets": [0, n]}
    })
    .to_string()
    .into_bytes();
    while (8 + header.len()) % 8 != 0 {
        header.push(b' ');
    }
    let mut out = Vec::with_capacity(8 + header.len() + n);
    out.extend_from_slice(&(header.len() as u64).to_le_bytes());
    out.extend_from_slice(&header);
    for v in values {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// Werte [1, 512, T] auf `frames` Rahmen kürzen (Kanal für Kanal).
fn truncate_frames(v: &[f32], from: usize, to: usize) -> Vec<f32> {
    if from == to {
        return v.to_vec();
    }
    (0..512)
        .flat_map(|ch| v[ch * from..ch * from + to].iter().copied())
        .collect()
}

/// Mischen und Charakter. `mean` = Mittel der Modellstimmen (gleiche Rahmenzahl wie das
/// Ergebnis nach dem Kürzen), ohne `mean` bleibt der Charakter unverändert.
pub fn tune(
    a: (&[f32], usize),
    b: Option<(&[f32], usize)>,
    weight: f32,
    character: f32,
    mean: Option<(&[f32], usize)>,
) -> (Vec<f32>, usize) {
    let w = if weight.is_finite() {
        weight.clamp(MIX_RANGE.0, MIX_RANGE.1)
    } else {
        0.0
    };
    let k = if character.is_finite() {
        character.clamp(CHARACTER_RANGE.0, CHARACTER_RANGE.1)
    } else {
        1.0
    };
    let mut frames = a.1;
    if let Some((_, tb)) = b {
        frames = frames.min(tb);
    }
    if let Some((_, tm)) = mean {
        frames = frames.min(tm);
    }
    let av = truncate_frames(a.0, a.1, frames);
    let mut out = match b {
        Some((bv, tb)) if w > 0.0 => {
            let bv = truncate_frames(bv, tb, frames);
            av.iter()
                .zip(&bv)
                .map(|(x, y)| x * (1.0 - w) + y * w)
                .collect()
        }
        _ => av,
    };
    if let Some((mv, tm)) = mean {
        if (k - 1.0).abs() > 1e-4 {
            let mv = truncate_frames(mv, tm, frames);
            for (o, m) in out.iter_mut().zip(&mv) {
                *o = m + k * (*o - m);
            }
        }
    }
    (out, frames)
}

/// Mittel mehrerer Stimmen (gekürzt auf die kürzeste). `None` ohne Stimmen.
pub fn mean_of(voices: &[(Vec<f32>, usize)]) -> Option<(Vec<f32>, usize)> {
    let frames = voices.iter().map(|v| v.1).min()?;
    let mut acc = vec![0f32; 512 * frames];
    for (v, t) in voices {
        for (a, x) in acc.iter_mut().zip(truncate_frames(v, *t, frames)) {
            *a += x;
        }
    }
    let n = voices.len() as f32;
    acc.iter_mut().for_each(|a| *a /= n);
    Some((acc, frames))
}

/// Mitgelieferte Stimmen eines Modellordners (`voices/*.safetensors` ohne eigene Stimmen).
pub fn bundled_voices(model_dir: &Path, own_ids: &[String]) -> Vec<(Vec<f32>, usize)> {
    let Ok(rd) = fs::read_dir(model_dir.join("voices")) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in rd.flatten().take(200) {
        let p = e.path();
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        if p.extension().and_then(|s| s.to_str()) != Some("safetensors")
            || own_ids.iter().any(|o| o.eq_ignore_ascii_case(stem))
        {
            continue;
        }
        let Ok(meta) = fs::metadata(&p) else { continue };
        if meta.len() > MAX_VOICE_BYTES {
            continue;
        }
        if let Some(v) = fs::read(&p).ok().and_then(|b| read_speaker(&b).ok()) {
            out.push(v);
        }
    }
    out
}

// ---- Speicher ------------------------------------------------------------------------------------

pub struct DraftStore {
    /// `<app_data>/tts/phonon`
    pub root: PathBuf,
}

impl DraftStore {
    fn base(&self) -> PathBuf {
        self.root.join(DRAFTS_DIR)
    }

    pub fn dir(&self, id: &str) -> Result<PathBuf, VoiceError> {
        if !valid_id(id) {
            return Err(invalid("Unbekannter Entwurf."));
        }
        let base = self.base();
        no_link(&base)?;
        let dir = base.join(id);
        no_link(&dir)?;
        Ok(dir)
    }

    fn save(&self, d: &mut PhononDraft) -> Result<(), VoiceError> {
        d.updated_at = now_iso();
        let dir = self.dir(&d.id)?;
        fs::create_dir_all(&dir).map_err(|e| io(&e))?;
        let bytes =
            serde_json::to_vec_pretty(d).map_err(|_| invalid("Entwurf nicht speicherbar."))?;
        write_atomic(&dir.join(DRAFT_FILE), &bytes)
    }

    pub fn get(&self, id: &str) -> Result<PhononDraft, VoiceError> {
        let path = self.dir(id)?.join(DRAFT_FILE);
        no_link(&path)?;
        let raw = fs::read(&path).map_err(|_| invalid("Diesen Entwurf gibt es nicht (mehr)."))?;
        let d: PhononDraft =
            serde_json::from_slice(&raw).map_err(|_| invalid("Der Entwurf ist beschädigt."))?;
        check_loaded(id, &d)?;
        Ok(d)
    }

    /// Alle Entwürfe, zuletzt geänderte zuerst. Beschädigte werden übergangen.
    pub fn list(&self) -> Vec<PhononDraft> {
        let Ok(rd) = fs::read_dir(self.base()) else {
            return Vec::new();
        };
        let mut v: Vec<PhononDraft> = rd
            .flatten()
            .filter_map(|e| e.file_name().to_str().map(str::to_string))
            .filter_map(|id| self.get(&id).ok())
            .collect();
        v.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        v
    }

    pub fn create(
        &self,
        name: &str,
        language: &str,
        traits: &str,
        prompt: &str,
        probe_text: &str,
    ) -> Result<PhononDraft, VoiceError> {
        let _g = lock();
        if self.list().len() >= MAX_DRAFTS {
            return Err(VoiceError::TooMany);
        }
        let now = now_iso();
        let mut d = PhononDraft {
            id: format!("e{}", chrono::Utc::now().format("%Y%m%d%H%M%S%3f")),
            name: String::new(),
            language: "de".into(),
            traits: String::new(),
            prompt: String::new(),
            probe_text: String::new(),
            candidates: Vec::new(),
            versions: Vec::new(),
            published_voice: None,
            published_version: None,
            source: None,
            created_at: now.clone(),
            updated_at: now,
        };
        apply_patch(
            &mut d,
            DraftPatch {
                name: Some(name.into()),
                language: Some(language.into()),
                traits: Some(traits.into()),
                prompt: Some(prompt.into()),
                probe_text: Some(probe_text.into()),
            },
        )?;
        while self.dir(&d.id)?.exists() {
            d.id.push('x');
        }
        self.save(&mut d)?;
        Ok(d)
    }

    pub fn update(&self, id: &str, patch: DraftPatch) -> Result<PhononDraft, VoiceError> {
        let _g = lock();
        let mut d = self.get(id)?;
        apply_patch(&mut d, patch)?;
        self.save(&mut d)?;
        Ok(d)
    }

    pub fn delete(&self, id: &str) -> Result<(), VoiceError> {
        let _g = lock();
        let dir = self.dir(id)?;
        if !dir.join(DRAFT_FILE).is_file() {
            return Ok(());
        }
        fs::remove_dir_all(&dir).map_err(|e| io(&e))
    }

    pub fn add_candidates(
        &self,
        id: &str,
        prompt: &str,
        cands: &[(String, String)],
    ) -> Result<PhononDraft, VoiceError> {
        let _g = lock();
        let mut d = self.get(id)?;
        let now = now_iso();
        for (eid, expires) in cands {
            if !valid_id(eid) || d.candidates.iter().any(|c| &c.embedding_id == eid) {
                continue;
            }
            d.candidates.push(DraftCandidate {
                embedding_id: eid.clone(),
                prompt: clip(prompt, MAX_TEXT_CHARS),
                audio_file: String::new(),
                expires_at: clip(expires, 40),
                created_at: now.clone(),
                adopted: false,
                remote_uid: None,
            });
        }
        // Älteste zuerst verwerfen (samt Hörprobe), wenn es zu viele werden.
        while d.candidates.len() > MAX_CANDIDATES {
            let old = d.candidates.remove(0);
            if !old.audio_file.is_empty() {
                let _ = fs::remove_file(self.dir(id)?.join(probe_file(&old.embedding_id)));
            }
        }
        self.save(&mut d)?;
        Ok(d)
    }

    pub fn remove_candidate(
        &self,
        id: &str,
        embedding_id: &str,
    ) -> Result<PhononDraft, VoiceError> {
        let _g = lock();
        let mut d = self.get(id)?;
        if let Some(pos) = d
            .candidates
            .iter()
            .position(|c| c.embedding_id == embedding_id)
        {
            let old = d.candidates.remove(pos);
            if !old.audio_file.is_empty() {
                let _ = fs::remove_file(self.dir(id)?.join(probe_file(&old.embedding_id)));
            }
        }
        self.save(&mut d)?;
        Ok(d)
    }

    /// Hörprobe eines Kandidaten ablegen; liefert den absoluten Pfad.
    pub fn set_candidate_audio(
        &self,
        id: &str,
        embedding_id: &str,
        wav: &[u8],
    ) -> Result<PathBuf, VoiceError> {
        if wav.len() > MAX_AUDIO_BYTES {
            return Err(VoiceError::InvalidFile("Die Hörprobe ist zu groß.".into()));
        }
        let _g = lock();
        let mut d = self.get(id)?;
        let dir = self.dir(id)?;
        let c = d
            .candidates
            .iter_mut()
            .find(|c| c.embedding_id == embedding_id)
            .ok_or_else(|| invalid("Unbekannter Kandidat."))?;
        let file = probe_file(&c.embedding_id);
        write_atomic(&dir.join(&file), wav)?;
        c.audio_file = file.clone();
        self.save(&mut d)?;
        Ok(dir.join(file))
    }

    /// Eine Stimmdatei als neue Version ablegen.
    pub fn add_version(
        &self,
        id: &str,
        bytes: &[u8],
        origin: &str,
        label: &str,
        note: &str,
    ) -> Result<PhononDraft, VoiceError> {
        let _g = lock();
        self.add_version_locked(id, bytes, origin, label, note)
    }

    fn add_version_locked(
        &self,
        id: &str,
        bytes: &[u8],
        origin: &str,
        label: &str,
        note: &str,
    ) -> Result<PhononDraft, VoiceError> {
        validate_voice_bytes(bytes)?;
        let mut d = self.get(id)?;
        if d.versions.len() >= MAX_VERSIONS {
            return Err(VoiceError::TooMany);
        }
        let n = d
            .versions
            .iter()
            .filter_map(|v| v.id.strip_prefix('v')?.parse::<u32>().ok())
            .max()
            .unwrap_or(0)
            + 1;
        let vid = format!("v{n}");
        let file = version_file(&vid);
        write_atomic(&self.dir(id)?.join(&file), bytes)?;
        let label = clip(label, MAX_NAME_CHARS);
        d.versions.push(DraftVersion {
            id: vid.clone(),
            label: if label.is_empty() { vid } else { label },
            file,
            origin: clip(origin, 20),
            note: clip(note, MAX_TEXT_CHARS),
            created_at: now_iso(),
        });
        self.save(&mut d)?;
        Ok(d)
    }

    pub fn mark_adopted(&self, id: &str, embedding_id: &str) -> Result<(), VoiceError> {
        let _g = lock();
        let mut d = self.get(id)?;
        if let Some(c) = d
            .candidates
            .iter_mut()
            .find(|c| c.embedding_id == embedding_id)
        {
            c.adopted = true;
            c.remote_uid = None;
        }
        self.save(&mut d)
    }

    /// Gradium-Kennung eines Kandidaten festhalten, sobald die Stimme dort angelegt ist.
    pub fn set_candidate_uid(
        &self,
        id: &str,
        embedding_id: &str,
        uid: &str,
    ) -> Result<(), VoiceError> {
        if !valid_id(uid) {
            return Err(invalid("Ungültige Gradium-Kennung."));
        }
        let _g = lock();
        let mut d = self.get(id)?;
        let c = d
            .candidates
            .iter_mut()
            .find(|c| c.embedding_id == embedding_id)
            .ok_or_else(|| invalid("Unbekannter Kandidat."))?;
        c.remote_uid = Some(uid.to_string());
        self.save(&mut d)
    }

    /// Herkunft der Ausgangsstimme festhalten („Bearbeiten“).
    pub fn set_source(&self, id: &str, source: DraftSource) -> Result<PhononDraft, VoiceError> {
        let _g = lock();
        let mut d = self.get(id)?;
        d.source = Some(source);
        self.save(&mut d)?;
        Ok(d)
    }

    pub fn remove_version(&self, id: &str, version: &str) -> Result<PhononDraft, VoiceError> {
        let _g = lock();
        let mut d = self.get(id)?;
        if let Some(pos) = d.versions.iter().position(|v| v.id == version) {
            let v = d.versions.remove(pos);
            let _ = fs::remove_file(self.dir(id)?.join(version_file(&v.id)));
        }
        self.save(&mut d)?;
        Ok(d)
    }

    pub fn rename_version(
        &self,
        id: &str,
        version: &str,
        label: &str,
    ) -> Result<PhononDraft, VoiceError> {
        let _g = lock();
        let mut d = self.get(id)?;
        let label = clip(label, MAX_NAME_CHARS);
        if let Some(v) = d.versions.iter_mut().find(|v| v.id == version) {
            if !label.is_empty() {
                v.label = label;
            }
        }
        self.save(&mut d)?;
        Ok(d)
    }

    /// Gespeicherte Hörprobe eines Kandidaten (`None`, solange keine angehört wurde).
    pub fn candidate_audio(
        &self,
        id: &str,
        embedding_id: &str,
    ) -> Result<Option<Vec<u8>>, VoiceError> {
        let d = self.get(id)?;
        let Some(c) = d
            .candidates
            .iter()
            .find(|c| c.embedding_id == embedding_id && !c.audio_file.is_empty())
        else {
            return Ok(None);
        };
        read_plain(&self.dir(id)?.join(probe_file(&c.embedding_id))).map(Some)
    }

    /// Absoluter Pfad einer Version (für das Probehören und das Veröffentlichen).
    pub fn version_path(&self, id: &str, version: &str) -> Result<PathBuf, VoiceError> {
        let d = self.get(id)?;
        let v = d
            .versions
            .iter()
            .find(|v| v.id == version)
            .ok_or_else(|| invalid("Unbekannte Version."))?;
        Ok(self.dir(id)?.join(version_file(&v.id)))
    }

    pub fn version_bytes(&self, id: &str, version: &str) -> Result<Vec<u8>, VoiceError> {
        let p = self.version_path(id, version)?;
        let b = read_plain(&p)?;
        validate_voice_bytes(&b)?;
        Ok(b)
    }

    /// Feintuning als neue Version. `mean` = Mittel der Modellstimmen (für „Charakter“).
    pub fn tune(
        &self,
        id: &str,
        req: &TuneRequest,
        mean: Option<(&[f32], usize)>,
    ) -> Result<PhononDraft, VoiceError> {
        let _g = lock();
        let a = read_speaker(&self.version_bytes(id, &req.a)?)?;
        let b = match &req.b {
            Some(b) if b != &req.a => Some(read_speaker(&self.version_bytes(id, b)?)?),
            _ => None,
        };
        let d = self.get(id)?;
        let label_of = |vid: &str| {
            d.versions
                .iter()
                .find(|v| v.id == vid)
                .map(|v| v.label.clone())
                .unwrap_or_else(|| vid.to_string())
        };
        let weight = if b.is_some() { req.weight } else { 0.0 };
        let (vals, frames) = tune(
            (&a.0, a.1),
            b.as_ref().map(|x| (x.0.as_slice(), x.1)),
            weight,
            req.character,
            mean,
        );
        let mut note = label_of(&req.a);
        if let Some(bid) = req.b.as_deref().filter(|_| b.is_some()) {
            note = format!(
                "{:.0} % {} + {:.0} % {}",
                (1.0 - weight.clamp(0.0, 1.0)) * 100.0,
                note,
                weight.clamp(0.0, 1.0) * 100.0,
                label_of(bid)
            );
        }
        if mean.is_some() && (req.character - 1.0).abs() > 1e-4 {
            note = format!("{note}, Charakter {:.2}", req.character);
        }
        self.add_version_locked(id, &write_speaker(&vals, frames), "mix", &req.label, &note)
    }

    pub fn set_published(
        &self,
        id: &str,
        voice: &str,
        version: &str,
    ) -> Result<PhononDraft, VoiceError> {
        let _g = lock();
        let mut d = self.get(id)?;
        d.published_voice = Some(voice.to_string());
        d.published_version = Some(version.to_string());
        self.save(&mut d)?;
        Ok(d)
    }

    /// Der Entwurf, aus dem eine eigene Stimme veröffentlicht wurde.
    pub fn for_voice(&self, voice: &str) -> Option<PhononDraft> {
        self.list().into_iter().find(|d| {
            d.published_voice
                .as_deref()
                .is_some_and(|v| v.eq_ignore_ascii_case(voice))
        })
    }
}

fn apply_patch(d: &mut PhononDraft, p: DraftPatch) -> Result<(), VoiceError> {
    if let Some(n) = p.name {
        d.name = clip(&n, MAX_NAME_CHARS);
    }
    if let Some(l) = p.language {
        let l = l.trim().to_ascii_lowercase();
        if l.len() != 2 || !l.bytes().all(|b| b.is_ascii_lowercase()) {
            return Err(invalid("Ungültige Sprache."));
        }
        d.language = l;
    }
    if let Some(t) = p.traits {
        if t.len() > MAX_TRAITS_BYTES {
            return Err(invalid("Die Merkmale sind zu umfangreich."));
        }
        d.traits = t;
    }
    if let Some(pr) = p.prompt {
        d.prompt = clip(&pr, MAX_TEXT_CHARS);
    }
    if let Some(t) = p.probe_text {
        d.probe_text = clip(&t, MAX_TEXT_CHARS);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
