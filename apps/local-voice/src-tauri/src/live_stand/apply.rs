use super::{migrate, model::*, text};
use std::collections::{BTreeMap, BTreeSet};

/// Keep the union, not the last materialized stand: late predecessors and epoch
/// fencing require replay. Rejected steps stay in the log and may become valid.
pub struct StandLog {
    steps: Vec<Step>,
    initial: Option<LegacyState>,
    segments: Vec<Segment>,
}
impl StandLog {
    pub fn new(initial: Option<LegacyState>, segments: Vec<Segment>) -> Self {
        Self {
            steps: vec![],
            initial,
            segments,
        }
    }
    pub fn merge(&mut self, steps: &[Step]) {
        self.steps.extend_from_slice(steps);
    }
    pub fn result(&self) -> ApplyResult {
        reduce(&self.steps, &self.segments, self.initial.as_ref())
    }
}

fn key(s: &Step) -> (i64, i64, &str, &str) {
    (s.writer_epoch, s.sequence, &s.writer, &s.step_id)
}

pub fn reduce(steps: &[Step], segments: &[Segment], initial: Option<&LegacyState>) -> ApplyResult {
    // Equal IDs are idempotent. Conflicting payloads are resolved by the smallest
    // canonical payload, so even malformed peers cannot make arrival order win.
    let mut unique: BTreeMap<String, Step> = BTreeMap::new();
    for step in steps {
        let encoded = canonical(&serde_json::to_value(step).expect("step"));
        match unique.get(&step.step_id) {
            Some(old) if canonical(&serde_json::to_value(old).expect("step")) <= encoded => {}
            _ => {
                unique.insert(step.step_id.clone(), step.clone());
            }
        }
    }
    let excluded = transfer_validity(&unique, segments, initial);
    let (base, transfers) = authority_plan(&unique, &excluded, segments);
    replay(
        &unique,
        segments,
        initial,
        base,
        &transfers,
        &excluded,
        Replay::Apply,
    )
}

#[derive(Clone, Copy, PartialEq)]
enum Replay {
    Causal,
    Validate,
    Apply,
}

// Validate every transfer, including election losers. Ordinary predecessors are
// evaluated topologically; transfer validity never depends on winning an election.
fn transfer_validity(
    unique: &BTreeMap<String, Step>,
    segments: &[Segment],
    initial: Option<&LegacyState>,
) -> BTreeMap<String, String> {
    let errors = |result: ApplyResult| -> BTreeMap<String, String> {
        result
            .rejections
            .into_iter()
            .filter_map(|r| {
                (unique[&r.schritt_id].op == "schreibrecht_uebernehmen")
                    .then_some((r.schritt_id, r.grund))
            })
            .collect()
    };
    let base = initial_authority(unique, segments);
    let causal = errors(replay(
        unique,
        segments,
        initial,
        base,
        &[],
        &BTreeMap::new(),
        Replay::Causal,
    ));
    let count = unique
        .values()
        .filter(|s| s.op == "schreibrecht_uebernehmen")
        .count();
    let mut cycles = BTreeMap::new();
    for _ in 0..=count {
        let mut excluded = causal.clone();
        excluded.extend(cycles.clone());
        let fixed = excluded.clone();
        let mut changed = BTreeSet::new();
        // Synchronous fixed point: recompute, never accumulate provisional errors.
        // After count+1 rounds, freeze changing transfers as causal_cycle and
        // restart. Every restart freezes at least one new ID: <= (count+1)^2 rounds.
        for _ in 0..=count {
            let (base, transfers) = authority_plan(unique, &excluded, segments);
            let next = errors(replay(
                unique,
                segments,
                initial,
                base,
                &transfers,
                &fixed,
                Replay::Validate,
            ));
            if next == excluded {
                return next;
            }
            for id in excluded.keys().chain(next.keys()) {
                if excluded.get(id) != next.get(id) {
                    changed.insert(id.clone());
                }
            }
            excluded = next;
        }
        for id in changed {
            cycles.insert(id, "causal_cycle".into());
        }
    }
    unreachable!("each restart freezes at least one previously changing transfer")
}

fn envelope(s: &Step) -> bool {
    !s.step_id.is_empty()
        && !s.writer.is_empty()
        && s.writer_epoch >= 0
        && s.sequence >= 1
        && matches!(s.author.as_str(), "modell" | "person")
}

fn transfer_error(s: &Step, segments: &[Segment]) -> Option<&'static str> {
    if !envelope(s) {
        return Some("invalid_step");
    }
    if s.author != "person" {
        return Some("person_required");
    }
    if s.neuer_schreiber.as_deref() != Some(s.writer.as_str())
        || s.epoche != Some(s.writer_epoch)
        || s.bestaetigt_bis
            .as_ref()
            .is_none_or(|m| m.iter().any(|(w, n)| w.is_empty() || *n < 0))
    {
        return Some("invalid_payload");
    }
    if !valid_refs(&s.evidence, segments) {
        return Some("invalid_evidence");
    }
    None
}

type Base<'a> = Option<&'a Step>;
fn initial_authority<'a>(unique: &'a BTreeMap<String, Step>, segments: &[Segment]) -> Base<'a> {
    // Structural candidates reserve their following phase even if causally invalid.
    let candidates: Vec<_> = unique
        .values()
        .filter(|s| {
            s.op == "schreibrecht_uebernehmen"
                && s.writer_epoch > 0
                && transfer_error(s, segments).is_none()
        })
        .collect();
    unique
        .values()
        .filter(|s| {
            envelope(s)
                && s.op != "import_v1"
                && s.op != "schreibrecht_uebernehmen"
                && !candidates.iter().any(|t| {
                    s.writer_epoch == t.writer_epoch
                        && s.writer == t.writer
                        && s.sequence > t.sequence
                })
        })
        .min_by_key(|s| key(s))
}

fn authority_plan<'a>(
    unique: &'a BTreeMap<String, Step>,
    excluded: &BTreeMap<String, String>,
    segments: &[Segment],
) -> (Base<'a>, Vec<&'a Step>) {
    let mut candidates: Vec<_> = unique
        .values()
        .filter(|s| {
            s.op == "schreibrecht_uebernehmen"
                && s.writer_epoch > 0
                && transfer_error(s, segments).is_none()
        })
        .collect();
    candidates.sort_by(|a, b| {
        (a.writer_epoch, &a.writer, &a.step_id).cmp(&(b.writer_epoch, &b.writer, &b.step_id))
    });
    // Before the first explicit transfer, the minimum ordinary step establishes
    // the initial authority. The reserved migration step is never a writer lease.
    let base = initial_authority(unique, segments);
    let mut epoch = base.map_or(0, |s| s.writer_epoch);
    let mut transfers = vec![];
    for s in candidates {
        if excluded.contains_key(&s.step_id) {
            continue;
        }
        if s.writer_epoch > epoch {
            epoch = s.writer_epoch;
            transfers.push(s);
        }
    }
    (base, transfers)
}

fn authorized(s: &Step, base: Base<'_>, transfers: &[&Step]) -> bool {
    if s.op == "import_v1" {
        return true;
    }
    if s.op == "schreibrecht_uebernehmen" {
        return transfers.iter().any(|t| t.step_id == s.step_id);
    }
    let phase = transfers
        .iter()
        .copied()
        .rev()
        .find(|t| t.writer_epoch <= s.writer_epoch)
        .or(base);
    let Some(phase) = phase else {
        return false;
    };
    if phase.writer_epoch != s.writer_epoch || phase.writer != s.writer {
        return false;
    }
    transfers
        .iter()
        .find(|t| t.writer_epoch > s.writer_epoch)
        .is_none_or(|next| {
            s.sequence
                <= next
                    .bestaetigt_bis
                    .as_ref()
                    .and_then(|m| m.get(&s.writer))
                    .copied()
                    .unwrap_or(0)
        })
}

fn replay(
    unique: &BTreeMap<String, Step>,
    segments: &[Segment],
    initial: Option<&LegacyState>,
    base: Base<'_>,
    transfers: &[&Step],
    excluded: &BTreeMap<String, String>,
    mode: Replay,
) -> ApplyResult {
    let mut stand = initial.map(migrate).unwrap_or_default();
    let mut rejected: BTreeMap<String, String> = BTreeMap::new();
    let mut stale_epochs = 0;
    let mut pending = BTreeSet::new();
    // Final transfers carry the causal certificate from stage 1 / its fixed point.
    // Election losers can be valid transfer predecessors without being applied.
    for s in unique.values() {
        let stale = if s.op == "schreibrecht_uebernehmen" && mode != Replay::Apply {
            s.writer_epoch <= base.map_or(0, |b| b.writer_epoch)
        } else {
            mode != Replay::Causal && !authorized(s, base, transfers)
        };
        let reason = if let Some(reason) = excluded.get(&s.step_id) {
            Some(reason.as_str())
        } else if !envelope(s) {
            Some("invalid_step")
        } else if s.op == "schreibrecht_uebernehmen" && transfer_error(s, segments).is_some() {
            transfer_error(s, segments)
        } else if stale {
            Some("veraltete_epoche")
        } else if !(mode == Replay::Apply && s.op == "schreibrecht_uebernehmen")
            && s.predecessors.iter().any(|id| !unique.contains_key(id))
        {
            Some("unknown_predecessor")
        } else if mode == Replay::Validate
            && s.op != "schreibrecht_uebernehmen"
            && s.predecessors.iter().any(|id| {
                unique.get(id).is_some_and(|p| {
                    p.op == "schreibrecht_uebernehmen" && !authorized(p, base, transfers)
                })
            })
        {
            Some("rejected_predecessor")
        } else {
            None
        };
        if let Some(reason) = reason {
            rejected.insert(s.step_id.clone(), reason.into());
            if reason == "veraltete_epoche" {
                stale_epochs += 1;
            }
        } else {
            pending.insert(s.step_id.clone());
        }
    }
    let mut accepted = BTreeSet::new();
    let mut ancestor_epochs = BTreeMap::new();
    while !pending.is_empty() {
        let failed: Vec<_> = pending
            .iter()
            .filter(|id| {
                !(mode == Replay::Apply && unique[*id].op == "schreibrecht_uebernehmen")
                    && unique[*id]
                        .predecessors
                        .iter()
                        .any(|p| rejected.contains_key(p))
            })
            .cloned()
            .collect();
        for id in &failed {
            pending.remove(id);
            rejected.insert(id.clone(), "rejected_predecessor".into());
        }
        let next = pending
            .iter()
            .filter(|id| {
                (mode == Replay::Apply && unique[*id].op == "schreibrecht_uebernehmen")
                    || unique[*id]
                        .predecessors
                        .iter()
                        .all(|p| accepted.contains(p))
            })
            .min_by(|a, b| key(&unique[*a]).cmp(&key(&unique[*b])))
            .cloned();
        let Some(id) = next else {
            if !failed.is_empty() {
                continue;
            }
            for id in &pending {
                rejected.insert(id.clone(), "causal_cycle".into());
            }
            break;
        };
        pending.remove(&id);
        let step = &unique[&id];
        let ancestor_epoch = step
            .predecessors
            .iter()
            .filter_map(|p| ancestor_epochs.get(p))
            .copied()
            .max()
            .unwrap_or(0);
        if mode != Replay::Apply
            && step.op == "schreibrecht_uebernehmen"
            && step.writer_epoch <= ancestor_epoch
        {
            rejected.insert(id, "veraltete_epoche".into());
            stale_epochs += 1;
            continue;
        }
        // A failed operation is atomic, including metadata.
        let mut candidate = stand.clone();
        match apply(&mut candidate, &unique[&id], segments) {
            Ok(()) => {
                stand = candidate;
                ancestor_epochs.insert(id.clone(), ancestor_epoch.max(step.writer_epoch));
                accepted.insert(id);
            }
            Err(reason) => {
                rejected.insert(id, reason.into());
            }
        }
    }
    stand
        .blocks
        .sort_by(|a, b| (a.start, &a.id).cmp(&(b.start, &b.id)));
    stand.rejected += rejected.len() as i64;
    stand.stale_epochs += stale_epochs;
    ApplyResult {
        stand,
        rejections: rejected
            .into_iter()
            .map(|(schritt_id, grund)| Rejection { schritt_id, grund })
            .collect(),
    }
}

fn valid_refs(refs: &[Evidence], segments: &[Segment]) -> bool {
    refs.iter().all(|r| {
        r.start >= 0
            && r.end >= r.start
            && segments.iter().any(|s| {
                r.transcript_version == s.transcript_version
                    && r.segment_id == s.id
                    && r.start >= s.start
                    && r.end <= s.end
            })
    })
}
fn append_refs(target: &mut Vec<Evidence>, refs: &[Evidence]) {
    for r in refs {
        if !target.contains(r) {
            target.push(r.clone());
        }
    }
}
fn item_position(stand: &Stand, id: &str) -> Option<(usize, usize)> {
    stand
        .blocks
        .iter()
        .enumerate()
        .find_map(|(b, block)| block.items.iter().position(|i| i.id == id).map(|i| (b, i)))
}
fn id_exists(stand: &Stand, id: &str) -> bool {
    stand.blocks.iter().any(|b| b.id == id)
        || item_position(stand, id).is_some()
        || stand.agenda.iter().any(|a| a.id == id)
        || stand.recommendations.iter().any(|r| r.id == id)
}
fn item_kind(kind: &str) -> bool {
    matches!(kind, "statement" | "question" | "decision" | "task")
}

fn apply(stand: &mut Stand, s: &Step, segments: &[Segment]) -> Result<(), &'static str> {
    if !envelope(s) {
        return Err("invalid_step");
    }
    if s.op == "schreibrecht_uebernehmen" {
        return transfer_error(s, segments).map_or(Ok(()), Err);
    }
    if s.op == "import_v1" {
        if s.writer != "migration/v1" || s.author != "person" || stand != &Stand::default() {
            return Err("invalid_import");
        }
        *stand = migrate(s.legacy_v1.as_ref().ok_or("invalid_payload")?);
        return Ok(());
    }
    if !valid_refs(&s.evidence, segments) {
        return Err("invalid_evidence");
    }
    let target = s.target_id.as_deref().unwrap_or("");
    // Person-only actions may inherit existing, validated (or migrated) evidence.
    let personal = s.author == "person"
        && matches!(
            s.op.as_str(),
            "answer" | "complete" | "adopt_recommendation" | "discard_recommendation"
        );
    let proposed = s.op == "answer" && s.author == "modell" && s.evidence.is_empty();
    if s.evidence.is_empty() && !personal && !proposed {
        return Err("missing_evidence");
    }
    let source = s
        .evidence
        .iter()
        .filter_map(|r| {
            segments.iter().find(|seg| {
                seg.id == r.segment_id && seg.transcript_version == r.transcript_version
            })
        })
        .map(|seg| format!("{} {}", seg.speaker, seg.text))
        .collect::<Vec<_>>()
        .join(" ");
    // Literal, case-sensitive occurrence; no inferred people or dates.
    let attributed = |value: &Option<String>| {
        value
            .as_ref()
            .filter(|v| !text::trim(v).is_empty() && source.contains(v.as_str()))
            .cloned()
    };
    match s.op.as_str() {
        "open_block" => {
            if let Some(target) = &s.target_id {
                let b = stand
                    .blocks
                    .iter_mut()
                    .find(|b| &b.id == target)
                    .ok_or("unknown_target")?;
                b.status = "open".into();
                b.end = None;
                append_refs(&mut b.evidence, &s.evidence);
                for r in &s.evidence {
                    stand.transcript_version = stand.transcript_version.max(r.transcript_version);
                    stand.processed_through = stand.processed_through.max(r.end);
                }
                return Ok(());
            }
            let mut b = s.block.clone().ok_or("invalid_payload")?;
            if b.id.is_empty() || id_exists(stand, &b.id) {
                return Err("duplicate_target");
            }
            if text::trim(&b.title).is_empty() || b.start < 0 {
                return Err("invalid_payload");
            }
            b.items.clear();
            b.status = "open".into();
            b.end = None;
            b.evidence = s.evidence.clone();
            stand.blocks.push(b);
        }
        "close_block" => {
            let b = stand
                .blocks
                .iter_mut()
                .find(|b| b.id == target)
                .ok_or("unknown_target")?;
            let end = s
                .evidence
                .iter()
                .map(|r| r.end)
                .max()
                .ok_or("missing_evidence")?;
            if end < b.start {
                return Err("invalid_payload");
            }
            b.status = "closed".into();
            b.end = Some(end);
            append_refs(&mut b.evidence, &s.evidence);
        }
        "add" | "change" => {
            let mut item = s.item.clone().ok_or("invalid_payload")?;
            if !item_kind(&item.kind) || text::trim(&item.text).is_empty() {
                return Err("invalid_payload");
            }
            if s.op == "add" {
                if item.id.is_empty() || id_exists(stand, &item.id) {
                    return Err("duplicate_target");
                }
                let block_id = s.block_id.as_deref().unwrap_or("");
                let b = stand
                    .blocks
                    .iter_mut()
                    .find(|b| b.id == block_id)
                    .ok_or("unknown_target")?;
                item.status = "open".into();
                item.owner = attributed(&item.owner);
                item.due = attributed(&item.due);
                item.evidence = s.evidence.clone();
                item.answer_evidence.clear();
                b.items.push(item);
            } else {
                let (b, i) = item_position(stand, target).ok_or("unknown_target")?;
                let old = &mut stand.blocks[b].items[i];
                if old.kind != item.kind {
                    return Err("invalid_payload");
                }
                old.text = item.text;
                if item.owner.is_some() {
                    old.owner = attributed(&item.owner);
                }
                if item.due.is_some() {
                    old.due = attributed(&item.due);
                }
                append_refs(&mut old.evidence, &s.evidence);
            }
        }
        "answer" | "complete" => {
            let (b, i) = item_position(stand, target).ok_or("unknown_target")?;
            let item = &mut stand.blocks[b].items[i];
            if (s.op == "answer" && item.kind != "question")
                || (s.op == "complete" && item.kind != "task")
            {
                return Err("invalid_target_kind");
            }
            if item.evidence.is_empty() && s.evidence.is_empty() {
                return Err("missing_evidence");
            }
            if proposed {
                if item.status == "open" {
                    item.status = "answer_proposed".into();
                }
            } else {
                item.status = if s.op == "answer" { "answered" } else { "done" }.into();
                append_refs(&mut item.answer_evidence, &s.evidence);
            }
        }
        "set_agenda_status" => {
            let a = s.agenda.as_ref();
            if let Some(index) = stand.agenda.iter().position(|x| x.id == target) {
                let old = &mut stand.agenda[index];
                let status = s.status.as_deref().ok_or("invalid_payload")?;
                if !matches!(status, "covered" | "open" | "unplanned") {
                    return Err("invalid_payload");
                }
                old.status = if old.appointment_id.is_none() {
                    "unplanned"
                } else {
                    status
                }
                .into();
                append_refs(&mut old.evidence, &s.evidence);
            } else {
                let mut a = a.cloned().ok_or("unknown_target")?;
                if a.id.is_empty()
                    || a.id != target
                    || id_exists(stand, &a.id)
                    || text::trim(&a.title).is_empty()
                {
                    return Err("invalid_payload");
                }
                let status = s.status.as_deref().ok_or("invalid_payload")?;
                if !matches!(status, "covered" | "open" | "unplanned") {
                    return Err("invalid_payload");
                }
                a.status = if a.appointment_id.as_ref().is_none_or(|id| id.is_empty()) {
                    a.appointment_id = None;
                    "unplanned"
                } else {
                    status
                }
                .into();
                a.evidence = s.evidence.clone();
                stand.agenda.push(a);
            }
        }
        "add_recommendation" => {
            let mut r = s.recommendation.clone().ok_or("invalid_payload")?;
            if r.id.is_empty() || id_exists(stand, &r.id) {
                return Err("duplicate_target");
            }
            if !matches!(r.kind.as_str(), "open_question" | "next_step")
                || text::trim(&r.text).is_empty()
            {
                return Err("invalid_payload");
            }
            r.is_proposal = true;
            r.status = "proposed".into();
            r.evidence = s.evidence.clone();
            stand.recommendations.push(r);
        }
        "discard_recommendation" | "adopt_recommendation" => {
            if s.author != "person" {
                return Err("person_required");
            }
            let index = stand
                .recommendations
                .iter()
                .position(|r| r.id == target)
                .ok_or("unknown_target")?;
            let r = stand.recommendations[index].clone();
            if r.status != "proposed" {
                return Err("closed_recommendation");
            }
            if r.evidence.is_empty() && s.evidence.is_empty() {
                return Err("missing_evidence");
            }
            if s.op == "adopt_recommendation" {
                let mut item = s.item.clone().ok_or("invalid_payload")?;
                if item.id.is_empty() || id_exists(stand, &item.id) {
                    return Err("duplicate_target");
                }
                let b = stand
                    .blocks
                    .iter_mut()
                    .find(|b| Some(&b.id) == s.block_id.as_ref())
                    .ok_or("unknown_target")?;
                // Adoption cannot smuggle rewritten content or attribution into the history.
                item.kind = if r.kind == "open_question" {
                    "question"
                } else {
                    "task"
                }
                .into();
                item.text = r.text;
                item.status = "open".into();
                item.owner = None;
                item.due = None;
                item.evidence = r.evidence;
                append_refs(&mut item.evidence, &s.evidence);
                item.answer_evidence.clear();
                b.items.push(item);
            }
            stand.recommendations[index].status = if s.op == "adopt_recommendation" {
                "adopted"
            } else {
                "discarded"
            }
            .into();
        }
        "set_summary" => {
            let summary = s.summary.as_ref().ok_or("invalid_payload")?;
            if text::sentence_count(summary) > 5 || summary.chars().count() > 1000 {
                return Err("summary_too_long");
            }
            stand.summary = summary.clone();
            stand.summary_evidence = s.evidence.clone();
        }
        _ => return Err("unknown_operation"),
    }
    for r in &s.evidence {
        stand.transcript_version = stand.transcript_version.max(r.transcript_version);
        stand.processed_through = stand.processed_through.max(r.end);
    }
    Ok(())
}
