//! Gradium Voice Design: Stimmen aus einer Beschreibung statt aus einer Aufnahme.
//!
//! Ablauf laut docs.gradium.ai/guides/voices/voice-design:
//!
//! 1. `POST {API}/voice-generator/generate` (JSON `prompt`, `language`, `n_samples`,
//!    `json_config.cfg_scale`) → `embeddings[]` mit `embedding_id`, zunächst `ready: false`;
//! 2. `GET {API}/voice-generator/embeddings?embedding_id=…` bis `ready`;
//! 3. Probehören: `POST {API}/speech/tts` (`voice_id` = Kandidat, `output_format: wav`,
//!    `only_audio: true`) → WAV, 48 kHz mono. Kostet Credits, belegt keinen Platz;
//! 4. Übernehmen: `POST {API}/voices/from-embedding` (`voxium_embedding_id`, `name`,
//!    `description`) → `uid`. Belegt einen Platz für eigene Stimmen;
//! 5. danach wie beim Klonen: Einbettung für Phonon abwarten und laden
//!    ([`Client::fetch_phonon_voice`]); auf Wunsch `DELETE {API}/voices/{uid}`.
//!
//! Gleiche Regeln wie der Klon: Schlüssel nur an den eigenen Ursprung, Antworten begrenzt,
//! Kennungen vom Server werden vor dem Einsetzen in Adressen geprüft, Abbruch über
//! [`CancelFlag`], Meldungen ohne Schlüssel und Adresse.

use reqwest::Method;
use serde::Serialize;
use serde_json::{json, Value};
use specta::Type;

use super::{
    cancellable, valid_voice_id, CancelFlag, Client, GradiumError, GradiumErrorKind, Step,
    MAX_JSON_BYTES,
};

/// Sprachen, die Voice Design laut Doku annimmt.
pub const DESIGN_LANGUAGES: [&str; 15] = [
    "en", "fr", "de", "es", "pt", "ar", "nl", "fi", "hi", "it", "ja", "ko", "no", "pl", "sv",
];
/// Länge der Beschreibung laut Doku.
pub const MAX_PROMPT_CHARS: usize = 500;
/// Länge des Probetexts laut Doku.
pub const MAX_AUDITION_CHARS: usize = 300;
/// Obergrenze einer Hörprobe (300 Zeichen ≈ 25 s, 48 kHz, 16 Bit mono ≈ 2,4 MB).
pub const MAX_AUDITION_BYTES: usize = 8 * 1024 * 1024;
const MAX_SAMPLES: u8 = 5;

/// Was an Gradium geht, um Kandidaten zu erzeugen.
#[derive(Debug, Clone)]
pub struct DesignJob {
    pub prompt: String,
    pub language: String,
    pub samples: u8,
    /// Wie eng die Kandidaten der Beschreibung folgen (1–20, Standard 5).
    pub cfg_scale: Option<f32>,
}

/// Ein Kandidat bei Gradium (noch keine Stimme, kein Platz belegt).
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
pub struct Candidate {
    pub embedding_id: String,
    pub ready: bool,
    /// Ablaufzeitpunkt laut Gradium (ISO-Text, leer wenn unbekannt).
    pub expires_at: String,
}

fn parse_candidates(v: &Value) -> Vec<Candidate> {
    let list = v
        .get("embeddings")
        .and_then(Value::as_array)
        .or_else(|| v.as_array());
    list.map(|items| {
        items
            .iter()
            .filter_map(|it| {
                let id = it
                    .get("embedding_id")
                    .or_else(|| it.get("id"))
                    .and_then(Value::as_str)?;
                valid_voice_id(id).then(|| Candidate {
                    embedding_id: id.to_string(),
                    ready: it.get("ready").and_then(Value::as_bool).unwrap_or(false),
                    expires_at: it
                        .get("expires_at")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .chars()
                        .take(40)
                        .collect(),
                })
            })
            .collect()
    })
    .unwrap_or_default()
}

fn json_body(v: &Value) -> Option<(String, Vec<u8>)> {
    Some(("application/json".to_string(), serde_json::to_vec(v).ok()?))
}

impl Client {
    fn check_id(&self, id: &str) -> Result<(), GradiumError> {
        if valid_voice_id(id) {
            Ok(())
        } else {
            Err(self.fail(
                GradiumErrorKind::BadResponse,
                "Ungültige Kennung eines Kandidaten.",
            ))
        }
    }

    /// Kandidaten erzeugen und warten, bis alle bereit sind.
    pub async fn design_candidates(
        &self,
        job: &DesignJob,
        cancel: &CancelFlag,
    ) -> Result<Vec<Candidate>, GradiumError> {
        let prompt = job.prompt.trim();
        if prompt.is_empty() || prompt.chars().count() > MAX_PROMPT_CHARS {
            return Err(self.fail(
                GradiumErrorKind::BadAudio,
                format!("Die Beschreibung muss 1 bis {MAX_PROMPT_CHARS} Zeichen lang sein."),
            ));
        }
        if !DESIGN_LANGUAGES.contains(&job.language.as_str()) {
            return Err(self.fail(
                GradiumErrorKind::BadAudio,
                "Diese Sprache unterstützt Gradium beim Designen nicht.",
            ));
        }
        let samples = job.samples.clamp(1, MAX_SAMPLES);
        let mut body = json!({
            "prompt": prompt,
            "language": job.language,
            "n_samples": samples,
        });
        if let Some(cfg) = job.cfg_scale.filter(|c| c.is_finite()) {
            body["json_config"] = json!({ "cfg_scale": cfg.clamp(1.0, 20.0) });
        }
        let (status, bytes) = self
            .send(
                Method::POST,
                self.url("voice-generator/generate")?,
                json_body(&body),
                MAX_JSON_BYTES,
                cancel,
            )
            .await?;
        if !status.is_success() {
            return Err(self.http_error(status, &bytes, Step::Design));
        }
        let mut cands = parse_candidates(&self.json(&bytes)?);
        if cands.is_empty() {
            return Err(self.fail(
                GradiumErrorKind::BadResponse,
                "Gradium hat keine Kandidaten geliefert.",
            ));
        }
        for attempt in 0..self.cfg.max_polls {
            if cands.iter().all(|c| c.ready) {
                return Ok(cands);
            }
            if attempt > 0 || !cands.iter().any(|c| c.ready) {
                cancellable(cancel, tokio::time::sleep(self.cfg.poll_interval)).await?;
            }
            for c in cands.iter_mut().filter(|c| !c.ready) {
                let mut url = self.url("voice-generator/embeddings")?;
                url.query_pairs_mut()
                    .append_pair("embedding_id", &c.embedding_id);
                let (status, bytes) = self
                    .send(Method::GET, url, None, MAX_JSON_BYTES, cancel)
                    .await?;
                if !status.is_success() {
                    return Err(self.http_error(status, &bytes, Step::Poll));
                }
                if let Some(found) = parse_candidates(&self.json(&bytes)?)
                    .into_iter()
                    .find(|x| x.embedding_id == c.embedding_id)
                {
                    c.ready = found.ready;
                    if !found.expires_at.is_empty() {
                        c.expires_at = found.expires_at;
                    }
                }
            }
        }
        if cands.iter().any(|c| c.ready) {
            // Was fertig ist, ist brauchbar; der Rest erscheint beim nächsten Versuch nicht mehr.
            return Ok(cands.into_iter().filter(|c| c.ready).collect());
        }
        Err(self.fail(
            GradiumErrorKind::Timeout,
            "Die Kandidaten sind bei Gradium nicht rechtzeitig fertig geworden. Bitte erneut versuchen.",
        ))
    }

    /// Einen Kandidaten (oder eine Gradium-Stimme) einen Text sprechen lassen → WAV-Bytes.
    pub async fn audition(
        &self,
        voice_id: &str,
        text: &str,
        cancel: &CancelFlag,
    ) -> Result<Vec<u8>, GradiumError> {
        self.check_id(voice_id)?;
        let text = text.trim();
        if text.is_empty() || text.chars().count() > MAX_AUDITION_CHARS {
            return Err(self.fail(
                GradiumErrorKind::BadAudio,
                format!("Der Probetext muss 1 bis {MAX_AUDITION_CHARS} Zeichen lang sein."),
            ));
        }
        let body = json!({
            "text": text,
            "voice_id": voice_id,
            "model_name": super::MODEL,
            "output_format": "wav",
            "only_audio": true,
        });
        let (status, bytes) = self
            .send(
                Method::POST,
                self.url("speech/tts")?,
                json_body(&body),
                MAX_AUDITION_BYTES,
                cancel,
            )
            .await?;
        if !status.is_success() {
            return Err(self.http_error(status, &bytes, Step::Audition));
        }
        if bytes.len() < 44 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
            return Err(self.fail(
                GradiumErrorKind::BadResponse,
                "Gradium hat keine WAV-Hörprobe geliefert.",
            ));
        }
        Ok(bytes)
    }

    /// Kandidaten zur Stimme machen (belegt einen Platz) → `uid`.
    pub async fn convert_candidate(
        &self,
        embedding_id: &str,
        name: &str,
        description: &str,
        cancel: &CancelFlag,
    ) -> Result<String, GradiumError> {
        self.check_id(embedding_id)?;
        let name: String = name
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(60)
            .collect();
        if name.is_empty() {
            return Err(self.fail(
                GradiumErrorKind::BadAudio,
                "Der Name der Stimme ist ungültig.",
            ));
        }
        let description: String = description
            .chars()
            .filter(|c| !c.is_control())
            .take(super::design::MAX_PROMPT_CHARS)
            .collect();
        let body = json!({
            "voxium_embedding_id": embedding_id,
            "name": name,
            "description": description,
        });
        let (status, bytes) = self
            .send(
                Method::POST,
                self.url("voices/from-embedding")?,
                json_body(&body),
                MAX_JSON_BYTES,
                cancel,
            )
            .await?;
        if !status.is_success() {
            return Err(self.http_error(status, &bytes, Step::Convert));
        }
        match self.json(&bytes)?.get("uid").and_then(Value::as_str) {
            Some(uid) if valid_voice_id(uid) => Ok(uid.to_string()),
            _ => Err(self.fail(
                GradiumErrorKind::BadResponse,
                "Gradium hat keine brauchbare Stimmenkennung geliefert.",
            )),
        }
    }

    /// Eine Stimme im Gradium-Konto löschen (die lokale Datei bleibt). `404` gilt als erledigt.
    pub async fn delete_voice(&self, uid: &str, cancel: &CancelFlag) -> Result<(), GradiumError> {
        self.check_id(uid)?;
        let (status, bytes) = self
            .send(
                Method::DELETE,
                self.url(&format!("voices/{uid}"))?,
                None,
                MAX_JSON_BYTES,
                cancel,
            )
            .await?;
        if status.is_success() || status.as_u16() == 404 {
            Ok(())
        } else {
            Err(self.http_error(status, &bytes, Step::Poll))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::managers::model::download::Secret;
    use crate::managers::tts::gradium::{Config, Phase};
    use crate::managers::tts::providers::test_http::{FakeServer, Reply, Req};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    const KEY: &str = "sk-geheim-design";

    fn client(cfg: Config) -> Client {
        Client::new(
            cfg,
            Secret::new(KEY).unwrap(),
            &crate::netz::proxy::Weg::Direkt,
        )
        .unwrap()
    }

    fn flag() -> CancelFlag {
        Arc::new(AtomicBool::new(false))
    }

    fn job() -> DesignJob {
        DesignJob {
            prompt: "Wer: ein alter Mann. Rolle: Weihnachtsmann.".into(),
            language: "de".into(),
            samples: 3,
            cfg_scale: Some(5.0),
        }
    }

    fn wav() -> Vec<u8> {
        let mut w = b"RIFF\x24\x00\x00\x00WAVEfmt ".to_vec();
        w.resize(64, 0);
        w
    }

    fn server_handler() -> impl Fn(&Req) -> Reply + Send + Sync + 'static {
        let polls = Arc::new(AtomicUsize::new(0));
        move |req| match (req.method.as_str(), req.path.as_str()) {
            ("POST", "/api/voice-generator/generate") => {
                let body = req.json();
                assert_eq!(body["language"], "de");
                assert_eq!(body["n_samples"], 3);
                assert_eq!(body["json_config"]["cfg_scale"], 5.0);
                Reply::json(
                    201,
                    serde_json::json!({"embeddings": [
                        {"embedding_id": "vox_emb_a", "ready": false, "expires_at": "2027-01-19"},
                        {"embedding_id": "vox_emb_b", "ready": false},
                        {"embedding_id": "../böse", "ready": true}
                    ]}),
                )
            }
            ("GET", p) if p.starts_with("/api/voice-generator/embeddings?embedding_id=") => {
                let n = polls.fetch_add(1, Ordering::SeqCst);
                let id = p.rsplit('=').next().unwrap().to_string();
                Reply::json(
                    200,
                    serde_json::json!({"embeddings": [{"embedding_id": id, "ready": n >= 1}]}),
                )
            }
            ("POST", "/api/speech/tts") => {
                assert_eq!(req.json()["output_format"], "wav");
                Reply::audio(wav())
            }
            ("POST", "/api/voices/from-embedding") => {
                assert_eq!(req.json()["voxium_embedding_id"], "vox_emb_a");
                Reply::json(201, serde_json::json!({"uid": "vox_uid_1"}))
            }
            ("DELETE", "/api/voices/vox_uid_1") => Reply::json(200, serde_json::json!({})),
            _ => Reply::text(404, "unbekannt"),
        }
    }

    #[tokio::test]
    async fn kandidaten_werden_erzeugt_bis_bereit_gewartet_und_unsichere_kennungen_verworfen() {
        let fake = FakeServer::start(server_handler()).await;
        let c = client(Config::for_fake(&fake));
        let cands = c.design_candidates(&job(), &flag()).await.unwrap();
        let ids: Vec<_> = cands.iter().map(|c| c.embedding_id.as_str()).collect();
        assert_eq!(ids, ["vox_emb_a", "vox_emb_b"]);
        assert!(cands.iter().all(|c| c.ready));
        assert_eq!(cands[0].expires_at, "2027-01-19");
    }

    #[tokio::test]
    async fn probehoeren_uebernehmen_und_loeschen() {
        let fake = FakeServer::start(server_handler()).await;
        let c = client(Config::for_fake(&fake));
        let audio = c.audition("vox_emb_a", "Ho ho ho!", &flag()).await.unwrap();
        assert_eq!(&audio[..4], b"RIFF");
        let uid = c
            .convert_candidate("vox_emb_a", "Weihnachtsmann", "Beschreibung", &flag())
            .await
            .unwrap();
        assert_eq!(uid, "vox_uid_1");
        c.delete_voice(&uid, &flag()).await.unwrap();
        // Unbekannte Stimme beim Löschen: gilt als erledigt.
        c.delete_voice("vox_weg", &flag()).await.unwrap();
    }

    #[tokio::test]
    async fn gradium_entwurf_hoerprobe_und_uebernahme_ohne_anfrage() {
        use crate::projekte::versandschutz::Nachweis;
        let fake = FakeServer::start(server_handler()).await;
        let c = client(Config::for_fake(&fake));
        let cancel = flag();
        Nachweis::geschuetzt()
            .mit(async {
                assert!(c.design_candidates(&job(), &cancel).await.is_err());
                assert!(c.audition("vox_emb_a", "Text", &cancel).await.is_err());
                assert!(c
                    .convert_candidate("vox_emb_a", "Name", "Text", &cancel)
                    .await
                    .is_err());
                assert!(c.delete_voice("vox_uid_1", &cancel).await.is_err());
                assert!(fake.requests().is_empty());
            })
            .await;
    }

    #[tokio::test]
    async fn eingaben_werden_vor_dem_netz_geprueft() {
        let fake = FakeServer::start(server_handler()).await;
        let c = client(Config::for_fake(&fake));
        let mut j = job();
        j.prompt = "x".repeat(MAX_PROMPT_CHARS + 1);
        assert!(c.design_candidates(&j, &flag()).await.is_err());
        j = job();
        j.language = "xx".into();
        assert!(c.design_candidates(&j, &flag()).await.is_err());
        assert!(c.audition("a/b", "Hallo", &flag()).await.is_err());
        assert!(c.audition("vox", "", &flag()).await.is_err());
        assert!(
            fake.requests().is_empty(),
            "kein Netzzugriff bei ungültigen Eingaben"
        );
    }

    #[tokio::test]
    async fn voller_platz_ergibt_eine_verstaendliche_meldung() {
        let fake = FakeServer::start(|req: &Req| match req.path.as_str() {
            "/api/voices/from-embedding" => {
                Reply::json(409, serde_json::json!({"detail": "allowance reached"}))
            }
            _ => Reply::text(404, "x"),
        })
        .await;
        let c = client(Config::for_fake(&fake));
        let e = c
            .convert_candidate("vox_emb_a", "N", "", &flag())
            .await
            .unwrap_err();
        assert_eq!(e.kind, GradiumErrorKind::QuotaOrRate);
        assert!(e.message.contains("Plätze"));
        assert!(!e.message.contains(KEY));
        let _ = Phase::Waiting;
    }
}
