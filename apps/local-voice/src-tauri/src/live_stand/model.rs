use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub transcript_version: i64,
    pub segment_id: String,
    pub start: i64,
    pub end: i64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Segment {
    pub transcript_version: i64,
    pub id: String,
    pub start: i64,
    pub end: i64,
    pub text: String,
    #[serde(default)]
    pub speaker: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub kind: String,
    pub text: String,
    pub status: String,
    pub owner: Option<String>,
    pub due: Option<String>,
    pub evidence: Vec<Evidence>,
    #[serde(default)]
    pub answer_evidence: Vec<Evidence>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub id: String,
    pub title: String,
    pub start: i64,
    pub end: Option<i64>,
    pub status: String,
    pub evidence: Vec<Evidence>,
    #[serde(default)]
    pub items: Vec<Item>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recommendation {
    pub id: String,
    pub kind: String,
    pub text: String,
    pub status: String,
    pub is_proposal: bool,
    pub evidence: Vec<Evidence>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agenda {
    pub id: String,
    pub title: String,
    pub appointment_id: Option<String>,
    pub status: String,
    pub evidence: Vec<Evidence>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stand {
    pub schema: String,
    pub summary: String,
    pub summary_evidence: Vec<Evidence>,
    pub blocks: Vec<Block>,
    pub agenda: Vec<Agenda>,
    pub recommendations: Vec<Recommendation>,
    pub transcript_version: i64,
    pub processed_through: i64,
    pub rejected: i64,
    pub stale_epochs: i64,
    /// Exact v1 input, including original seconds and fields that v2 no longer uses.
    pub legacy_v1: Option<LegacyState>,
}
impl Default for Stand {
    fn default() -> Self {
        Self {
            schema: "lva.stand/2".into(),
            summary: String::new(),
            summary_evidence: vec![],
            blocks: vec![],
            agenda: vec![],
            recommendations: vec![],
            transcript_version: 1,
            processed_through: 0,
            rejected: 0,
            stale_epochs: 0,
            legacy_v1: None,
        }
    }
}
impl Stand {
    pub fn canonical_json(&self) -> String {
        // Legacy seconds are also encoded as integer milliseconds by LegacyState.
        canonical(&serde_json::to_value(self).expect("serializable stand"))
    }
}
/// Recursive byte-sorted keys, UTF-8 strings, no slash escaping, integer times.
pub fn canonical(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Object(o) => {
            let mut keys: Vec<_> = o.keys().collect();
            keys.sort();
            format!(
                "{{{}}}",
                keys.into_iter()
                    .map(|k| format!(
                        "{}:{}",
                        serde_json::to_string(k).expect("key"),
                        canonical(&o[k])
                    ))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        }
        serde_json::Value::Array(a) => format!(
            "[{}]",
            a.iter().map(canonical).collect::<Vec<_>>().join(",")
        ),
        _ => value.to_string(),
    }
}

/// Wire payload. Only fields belonging to `op` are consumed. Status on create
/// is deliberately ignored; closing requires an explicit answer/complete step.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub step_id: String,
    pub writer: String,
    pub writer_epoch: i64,
    pub sequence: i64,
    pub author: String,
    #[serde(default)]
    pub predecessors: Vec<String>,
    #[serde(default)]
    pub evidence: Vec<Evidence>,
    pub op: String,
    pub target_id: Option<String>,
    pub block_id: Option<String>,
    pub item: Option<Item>,
    pub block: Option<Block>,
    pub recommendation: Option<Recommendation>,
    pub agenda: Option<Agenda>,
    pub status: Option<String>,
    pub summary: Option<String>,
    pub legacy_v1: Option<LegacyState>,
    pub neuer_schreiber: Option<String>,
    pub epoche: Option<i64>,
    pub bestaetigt_bis: Option<std::collections::BTreeMap<String, i64>>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rejection {
    pub schritt_id: String,
    pub grund: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplyResult {
    pub stand: Stand,
    pub rejections: Vec<Rejection>,
}

/// v1 transport at the migration boundary: original field names, but all times
/// converted once from seconds to milliseconds. No binary floats enter v2 JSON.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacyEvidence {
    pub transcript_version: i64,
    pub segment_id: String,
    pub start: i64,
    pub end: i64,
    pub start_seconds_bits: String,
    pub end_seconds_bits: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacyItem {
    pub id: String,
    pub kind: String,
    pub text: String,
    pub owner: Option<String>,
    pub due: Option<String>,
    pub status: String,
    pub evidence: Vec<LegacyEvidence>,
    pub answer_evidence: Vec<LegacyEvidence>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacyState {
    pub summary: String,
    pub items: Vec<LegacyItem>,
    pub transcript_version: i64,
    pub processed_through: i64,
    pub tick: i64,
    pub rejected: i64,
    pub processed_through_seconds_bits: String,
}
