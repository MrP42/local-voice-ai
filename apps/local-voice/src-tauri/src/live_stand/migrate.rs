use super::model::*;

fn evidence(refs: &[LegacyEvidence]) -> Vec<Evidence> {
    refs.iter()
        .map(|r| Evidence {
            transcript_version: r.transcript_version,
            segment_id: r.segment_id.clone(),
            start: r.start,
            end: r.end,
        })
        .collect()
}
pub fn migrate(v1: &LegacyState) -> Stand {
    let mut stand = Stand {
        summary: v1.summary.clone(),
        transcript_version: v1.transcript_version,
        processed_through: v1.processed_through,
        rejected: v1.rejected,
        legacy_v1: Some(v1.clone()),
        ..Stand::default()
    };
    // Legacy summary may exceed five sentences. Preserve the full original in
    // legacy_v1 and expose only the first five in the v2 summary.
    let mut sentences = 0;
    let mut content = false;
    let mut summary = String::new();
    for c in v1.summary.chars() {
        if sentences == 5 && !c.is_whitespace() {
            break;
        }
        summary.push(c);
        if matches!(c, '.' | '!' | '?') {
            if content {
                sentences += 1;
                content = false;
            }
        } else if !c.is_whitespace() {
            content = true;
        }
    }
    stand.summary = summary.trim().into();
    let mut block: Option<usize> = None;
    for old in &v1.items {
        let refs = evidence(&old.evidence);
        append_unique(&mut stand.summary_evidence, &refs);
        if old.kind == "topic" {
            let start = refs.iter().map(|r| r.start).min().unwrap_or(0);
            stand.blocks.push(Block {
                id: old.id.clone(),
                title: old.text.clone(),
                start,
                end: if old.status == "done" {
                    refs.iter().map(|r| r.end).max()
                } else {
                    None
                },
                status: if old.status == "done" {
                    "closed"
                } else {
                    "open"
                }
                .into(),
                evidence: refs,
                items: vec![],
            });
            block = Some(stand.blocks.len() - 1);
        } else if old.kind == "suggestion" {
            stand.recommendations.push(Recommendation {
                id: old.id.clone(),
                kind: "next_step".into(),
                text: old.text.clone(),
                status: if old.status == "done" {
                    "adopted"
                } else {
                    "proposed"
                }
                .into(),
                is_proposal: true,
                evidence: refs,
            });
        } else {
            let index = match block {
                Some(i) => i,
                None => {
                    // Reserved deterministic ID avoids collisions with existing v1 IDs.
                    let mut id = "migration/without-topic".to_string();
                    while v1.items.iter().any(|i| i.id == id) {
                        id.push('_');
                    }
                    stand.blocks.push(Block {
                        id,
                        title: "Ohne Thema".into(),
                        start: refs.iter().map(|r| r.start).min().unwrap_or(0),
                        status: "open".into(),
                        ..Block::default()
                    });
                    let i = stand.blocks.len() - 1;
                    block = Some(i);
                    i
                }
            };
            let kind = match old.kind.as_str() {
                "decision" => "decision",
                "todo" => "task",
                _ => "question",
            };
            let status = match old.status.as_str() {
                "done" if kind == "question" => "answered",
                "done" => "done",
                "answerProposed" => "answer_proposed",
                _ => "open",
            };
            stand.blocks[index].items.push(Item {
                id: old.id.clone(),
                kind: kind.into(),
                text: old.text.clone(),
                status: status.into(),
                owner: old.owner.clone(),
                due: old.due.clone(),
                evidence: refs,
                answer_evidence: evidence(&old.answer_evidence),
            });
        }
    }
    stand
        .blocks
        .sort_by(|a, b| (a.start, &a.id).cmp(&(b.start, &b.id)));
    stand
}
fn append_unique(target: &mut Vec<Evidence>, refs: &[Evidence]) {
    for r in refs {
        if !target.contains(r) {
            target.push(r.clone());
        }
    }
}
pub fn migration_steps(v1: &LegacyState) -> Vec<Step> {
    vec![Step {
        step_id: "migration/v1".into(),
        writer: "migration/v1".into(),
        writer_epoch: 0,
        sequence: 1,
        author: "person".into(),
        op: "import_v1".into(),
        legacy_v1: Some(v1.clone()),
        ..Step::default()
    }]
}

/// Native v1 JSON uses seconds. Archive both rounded milliseconds and exact
/// IEEE-754 bits so even sub-millisecond timestamps can be recovered losslessly.
pub fn decode_v1(value: &serde_json::Value) -> Result<LegacyState, String> {
    use serde_json::{json, Value};
    fn time(v: &Value) -> Result<(i64, String), String> {
        let n = v.as_f64().ok_or("invalid_v1_time")?;
        if !n.is_finite() || n < 0.0 || n * 1000.0 >= i64::MAX as f64 {
            return Err("invalid_v1_time".into());
        }
        Ok(((n * 1000.0).round() as i64, format!("{:016x}", n.to_bits())))
    }
    fn refs(value: &Value) -> Result<Vec<LegacyEvidence>, String> {
        value.as_array().ok_or("invalid_v1_evidence")?.iter().map(|r| {
            let (start, start_seconds_bits) = time(&r["start"])?;
            let (end, end_seconds_bits) = time(&r["end"])?;
            serde_json::from_value(json!({"transcript_version":r["transcriptVersion"], "segment_id":r["segmentId"],
                "start":start,"end":end,"start_seconds_bits":start_seconds_bits,"end_seconds_bits":end_seconds_bits})).map_err(|e| e.to_string())
        }).collect()
    }
    let (processed, bits) = time(&value["processedThrough"])?;
    let mut items = vec![];
    for i in value["items"].as_array().ok_or("invalid_v1_items")? {
        if !matches!(
            i["kind"].as_str(),
            Some("topic" | "decision" | "todo" | "open" | "suggestion")
        ) || !matches!(
            i["status"].as_str(),
            Some("active" | "answerProposed" | "done")
        ) || ["owner", "due"]
            .iter()
            .any(|key| !i[key].is_null() && !i[key].is_string())
        {
            return Err("invalid_v1_item".into());
        }
        items.push(LegacyItem {
            id: i["id"].as_str().ok_or("invalid_v1_id")?.into(),
            kind: i["kind"].as_str().ok_or("invalid_v1_kind")?.into(),
            text: i["text"].as_str().ok_or("invalid_v1_text")?.into(),
            status: i["status"].as_str().ok_or("invalid_v1_status")?.into(),
            owner: i["owner"].as_str().map(Into::into),
            due: i["due"].as_str().map(Into::into),
            evidence: refs(&i["evidence"])?,
            answer_evidence: refs(&i["answerEvidence"])?,
        });
    }
    serde_json::from_value(json!({"summary":value["summary"], "items":items, "transcript_version":value["transcriptVersion"],
        "processed_through":processed, "processed_through_seconds_bits":bits, "tick":value["tick"], "rejected":value["rejected"]})).map_err(|e| e.to_string())
}
pub fn open_stand(json: &str) -> Result<Stand, String> {
    let value: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    match value.get("schema").and_then(|v| v.as_str()) {
        Some("lva.stand/2") => serde_json::from_value(value).map_err(|e| e.to_string()),
        Some(_) => Err("unknown_schema".into()),
        None => decode_v1(&value).map(|v| migrate(&v)),
    }
}
