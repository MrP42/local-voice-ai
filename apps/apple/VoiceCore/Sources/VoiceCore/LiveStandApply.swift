import Foundation

public struct StandApplyResult: Equatable, Sendable {
    public var stand: LiveStandV2
    public var rejections: [StandRejection]
}

/// Retains the complete union. Late predecessors and newer epochs trigger replay.
public struct StandLog: Sendable {
    private var steps: [StandStep] = []
    private let initial: StandLegacyState?
    private let segments: [StandSegment]
    public init(initial: StandLegacyState? = nil, segments: [StandSegment] = []) {
        self.initial = initial; self.segments = segments
    }
    public mutating func merge(_ incoming: [StandStep]) { steps.append(contentsOf: incoming) }
    public func result() throws -> StandApplyResult {
        try StandReducer.reduce(steps, segments: segments, initial: initial)
    }
}

public enum StandReducer {
    private static func keyLess(_ a: StandStep, _ b: StandStep) -> Bool {
        if a.writer_epoch != b.writer_epoch { return a.writer_epoch < b.writer_epoch }
        if a.sequence != b.sequence { return a.sequence < b.sequence }
        if !standEqual(a.writer, b.writer) { return standLess(a.writer, b.writer) }
        return standLess(a.step_id, b.step_id)
    }
    public static func reduce(_ steps: [StandStep], segments: [StandSegment], initial: StandLegacyState? = nil) throws -> StandApplyResult {
        // Data keys preserve byte identity; Swift String equality normalizes Unicode.
        var unique: [Data: StandStep] = [:]
        for step in steps {
            let id = Data(step.step_id.utf8)
            if let old = unique[id], !standLess(try standCanonical(step), try standCanonical(old)) { continue }
            unique[id] = step
        }
        let excluded = transferValidity(unique, segments: segments, initial: initial)
        let (base, transfers) = authorityPlan(unique, excluded: excluded, segments: segments)
        return replay(unique, segments: segments, initial: initial,
                      base: base, transfers: transfers, excluded: excluded, mode: .apply)
    }
    private enum ReplayMode { case causal, validate, apply }

    // Validate all transfers, including election losers, before choosing authority.
    private static func transferValidity(_ unique: [Data: StandStep], segments: [StandSegment],
                                         initial: StandLegacyState?) -> [Data: String] {
        func errors(_ result: StandApplyResult) -> [Data: String] {
            var errors: [Data: String] = [:]
            for r in result.rejections {
                let id = Data(r.schritt_id.utf8)
                if unique[id]?.op == "schreibrecht_uebernehmen" { errors[id] = r.grund }
            }
            return errors
        }
        let base = initialAuthority(unique, segments: segments)
        let causal = errors(replay(unique, segments: segments, initial: initial,
                                   base: base, transfers: [], excluded: [:], mode: .causal))
        let count = unique.values.filter { $0.op == "schreibrecht_uebernehmen" }.count
        var cycles: [Data: String] = [:]
        for _ in 0...count {
            var excluded = causal.merging(cycles) { _, cycle in cycle }
            let fixed = excluded
            var changed = Set<Data>()
            // Synchronous recomputation, including previously failed candidates.
            // Each restart freezes new IDs: at most (count+1)^2 validation rounds.
            for _ in 0...count {
                let (base, transfers) = authorityPlan(unique, excluded: excluded, segments: segments)
                let next = errors(replay(unique, segments: segments, initial: initial,
                                         base: base, transfers: transfers, excluded: fixed, mode: .validate))
                if next == excluded { return next }
                for id in Set(excluded.keys).union(next.keys) where excluded[id] != next[id] {
                    changed.insert(id)
                }
                excluded = next
            }
            for id in changed { cycles[id] = "causal_cycle" }
        }
        preconditionFailure("Each restart freezes at least one previously changing transfer")
    }
    private static func envelope(_ s: StandStep) -> Bool {
        !s.step_id.isEmpty && !s.writer.isEmpty && s.writer_epoch >= 0
            && s.sequence >= 1 && ["modell", "person"].contains(s.author)
    }
    private static func transferError(_ s: StandStep, segments: [StandSegment]) -> String? {
        guard envelope(s) else { return "invalid_step" }
        guard s.author == "person" else { return "person_required" }
        guard let writer = s.neuer_schreiber, standEqual(writer, s.writer), s.epoche == s.writer_epoch,
              let limits = s.bestaetigt_bis,
              !limits.values.contains(where: { $0.key.isEmpty || $0.value < 0 }) else { return "invalid_payload" }
        guard valid(s.evidence, segments) else { return "invalid_evidence" }
        return nil
    }
    private static func initialAuthority(_ unique: [Data: StandStep], segments: [StandSegment]) -> StandStep? {
        // Structural candidates reserve their following phase even if causally invalid.
        let candidates = unique.values.filter {
            $0.op == "schreibrecht_uebernehmen" && $0.writer_epoch > 0
                && transferError($0, segments: segments) == nil
        }
        return unique.values.filter { s in
            envelope(s) && s.op != "import_v1" && s.op != "schreibrecht_uebernehmen"
                && !candidates.contains {
                    s.writer_epoch == $0.writer_epoch && standEqual(s.writer, $0.writer) && s.sequence > $0.sequence
                }
        }.min(by: keyLess)
    }
    private static func authorityPlan(_ unique: [Data: StandStep], excluded: [Data: String],
                                      segments: [StandSegment]) -> (StandStep?, [StandStep]) {
        let candidates = unique.values.filter {
            $0.op == "schreibrecht_uebernehmen" && $0.writer_epoch > 0
                && transferError($0, segments: segments) == nil
        }.sorted { a, b in
            if a.writer_epoch != b.writer_epoch { return a.writer_epoch < b.writer_epoch }
            if !standEqual(a.writer, b.writer) { return standLess(a.writer, b.writer) }
            return standLess(a.step_id, b.step_id)
        }
        let base = initialAuthority(unique, segments: segments)
        var epoch = base?.writer_epoch ?? 0
        var transfers: [StandStep] = []
        for s in candidates where s.writer_epoch > epoch && excluded[Data(s.step_id.utf8)] == nil {
            epoch = s.writer_epoch; transfers.append(s)
        }
        return (base, transfers)
    }
    private static func authorized(_ s: StandStep, base: StandStep?, transfers: [StandStep]) -> Bool {
        if s.op == "import_v1" { return true }
        if s.op == "schreibrecht_uebernehmen" {
            return transfers.contains { standEqual($0.step_id, s.step_id) }
        }
        guard let phase = transfers.last(where: { $0.writer_epoch <= s.writer_epoch }) ?? base,
              phase.writer_epoch == s.writer_epoch, standEqual(phase.writer, s.writer) else { return false }
        guard let next = transfers.first(where: { $0.writer_epoch > s.writer_epoch }) else { return true }
        return s.sequence <= (next.bestaetigt_bis?.limit(s.writer) ?? 0)
    }
    private static func replay(_ unique: [Data: StandStep], segments: [StandSegment], initial: StandLegacyState?,
                               base: StandStep?, transfers: [StandStep], excluded: [Data: String],
                               mode: ReplayMode) -> StandApplyResult {
        var stand = initial.map(StandMigration.migrate) ?? LiveStandV2()
        var rejected: [Data: String] = [:], pending = Set<Data>(), accepted = Set<Data>()
        var staleEpochs: Int64 = 0
        // Final transfers carry the validity certificate; ordinary steps still
        // require applied predecessors. Valid transfer ancestors need not win.
        for (id, s) in unique {
            let stale: Bool
            if s.op == "schreibrecht_uebernehmen", mode != .apply {
                stale = s.writer_epoch <= (base?.writer_epoch ?? 0)
            } else {
                stale = mode != .causal && !authorized(s, base: base, transfers: transfers)
            }
            let reason: String?
            if let error = excluded[id] { reason = error }
            else if !envelope(s) { reason = "invalid_step" }
            else if s.op == "schreibrecht_uebernehmen", let error = transferError(s, segments: segments) { reason = error }
            else if stale { reason = "veraltete_epoche" }
            else if !(mode == .apply && s.op == "schreibrecht_uebernehmen"),
                    s.predecessors.contains(where: { unique[Data($0.utf8)] == nil }) { reason = "unknown_predecessor" }
            else if mode == .validate, s.op != "schreibrecht_uebernehmen",
                    s.predecessors.contains(where: { id in
                        guard let p = unique[Data(id.utf8)] else { return false }
                        return p.op == "schreibrecht_uebernehmen" && !authorized(p, base: base, transfers: transfers)
                    }) { reason = "rejected_predecessor" }
            else { reason = nil }
            if let reason {
                rejected[id] = reason
                if reason == "veraltete_epoche" { staleEpochs += 1 }
            } else { pending.insert(id) }
        }
        var ancestorEpochs: [Data: Int64] = [:]
        while !pending.isEmpty {
            let failed = pending.filter { id in
                guard let s = unique[id] else { return false }
                return !(mode == .apply && s.op == "schreibrecht_uebernehmen")
                    && s.predecessors.contains(where: { rejected[Data($0.utf8)] != nil })
            }
            for id in failed { pending.remove(id); rejected[id] = "rejected_predecessor" }
            let available = pending.filter { id in
                guard let s = unique[id] else { return false }
                return (mode == .apply && s.op == "schreibrecht_uebernehmen")
                    || s.predecessors.allSatisfy { accepted.contains(Data($0.utf8)) }
            }
            let next = available.sorted { a, b in
                guard let sa = unique[a], let sb = unique[b] else { return a.lexicographicallyPrecedes(b) }
                return keyLess(sa, sb)
            }.first
            guard let id = next, let step = unique[id] else {
                if !failed.isEmpty { continue }
                for id in pending { rejected[id] = "causal_cycle" }
                break
            }
            pending.remove(id)
            let ancestorEpoch = step.predecessors.compactMap { ancestorEpochs[Data($0.utf8)] }.max() ?? 0
            if mode != .apply, step.op == "schreibrecht_uebernehmen", step.writer_epoch <= ancestorEpoch {
                rejected[id] = "veraltete_epoche"; staleEpochs += 1
                continue
            }
            var candidate = stand
            if let reason = apply(&candidate, step, segments: segments) { rejected[id] = reason }
            else {
                stand = candidate; accepted.insert(id)
                ancestorEpochs[id] = max(ancestorEpoch, step.writer_epoch)
            }
        }
        stand.blocks.sort { a, b in a.start == b.start ? standLess(a.id, b.id) : a.start < b.start }
        stand.rejected += Int64(rejected.count)
        stand.stale_epochs += staleEpochs
        let rejections = rejected.keys.sorted { $0.lexicographicallyPrecedes($1) }.map {
            StandRejection(schritt_id: String(decoding: $0, as: UTF8.self), grund: rejected[$0] ?? "")
        }
        return StandApplyResult(stand: stand, rejections: rejections)
    }
    private static func valid(_ refs: [StandEvidence], _ segments: [StandSegment]) -> Bool {
        refs.allSatisfy { r in
            r.start >= 0 && r.end >= r.start && segments.contains { s in
                r.transcript_version == s.transcript_version && standEqual(r.segment_id, s.id) && r.start >= s.start && r.end <= s.end
            }
        }
    }
    private static func append(_ refs: [StandEvidence], to target: inout [StandEvidence]) {
        for r in refs where !target.contains(r) { target.append(r) }
    }
    private static func position(_ stand: LiveStandV2, _ id: String) -> (Int, Int)? {
        for (b, block) in stand.blocks.enumerated() {
            if let i = block.items.firstIndex(where: { standEqual($0.id, id) }) { return (b, i) }
        }
        return nil
    }
    private static func exists(_ stand: LiveStandV2, _ id: String) -> Bool {
        stand.blocks.contains { standEqual($0.id, id) } || position(stand, id) != nil
            || stand.agenda.contains { standEqual($0.id, id) } || stand.recommendations.contains { standEqual($0.id, id) }
    }
    private static func nonempty(_ s: String) -> Bool { !StandText.trim(s).isEmpty }

    /// Returns a rejection reason. Caller applies changes only on success.
    private static func apply(_ stand: inout LiveStandV2, _ s: StandStep, segments: [StandSegment]) -> String? {
        guard envelope(s) else { return "invalid_step" }
        if s.op == "schreibrecht_uebernehmen" { return transferError(s, segments: segments) }
        if s.op == "import_v1" {
            guard s.writer == "migration/v1", s.author == "person", stand == LiveStandV2() else { return "invalid_import" }
            guard let legacy = s.legacy_v1 else { return "invalid_payload" }
            stand = StandMigration.migrate(legacy); return nil
        }
        guard valid(s.evidence, segments) else { return "invalid_evidence" }
        let target = s.target_id ?? ""
        let personal = s.author == "person" && ["answer", "complete", "adopt_recommendation", "discard_recommendation"].contains(s.op)
        let proposed = s.op == "answer" && s.author == "modell" && s.evidence.isEmpty
        guard !s.evidence.isEmpty || personal || proposed else { return "missing_evidence" }
        let source = s.evidence.compactMap { r in segments.first { standEqual($0.id, r.segment_id) && $0.transcript_version == r.transcript_version } }
            .map { $0.speaker + " " + $0.text }.joined(separator: " ")
        func attributed(_ value: String?) -> String? {
            guard let value, nonempty(value), Data(source.utf8).range(of: Data(value.utf8)) != nil else { return nil }
            return value
        }
        switch s.op {
        case "open_block":
            if let target = s.target_id {
                guard let b = stand.blocks.firstIndex(where: { standEqual($0.id, target) }) else { return "unknown_target" }
                stand.blocks[b].status = "open"; stand.blocks[b].end = nil
                append(s.evidence, to: &stand.blocks[b].evidence)
                for r in s.evidence {
                    stand.transcript_version = max(stand.transcript_version, r.transcript_version)
                    stand.processed_through = max(stand.processed_through, r.end)
                }
                return nil
            }
            guard var b = s.block else { return "invalid_payload" }
            guard !b.id.isEmpty, !exists(stand, b.id) else { return "duplicate_target" }
            guard nonempty(b.title), b.start >= 0 else { return "invalid_payload" }
            b.items = []; b.status = "open"; b.end = nil; b.evidence = s.evidence
            stand.blocks.append(b)
        case "close_block":
            guard let b = stand.blocks.firstIndex(where: { standEqual($0.id, target) }) else { return "unknown_target" }
            guard let end = s.evidence.map(\.end).max() else { return "missing_evidence" }
            guard end >= stand.blocks[b].start else { return "invalid_payload" }
            stand.blocks[b].status = "closed"; stand.blocks[b].end = end
            append(s.evidence, to: &stand.blocks[b].evidence)
        case "add", "change":
            guard var item = s.item, ["statement", "question", "decision", "task"].contains(item.kind), nonempty(item.text) else { return "invalid_payload" }
            if s.op == "add" {
                guard !item.id.isEmpty, !exists(stand, item.id) else { return "duplicate_target" }
                guard let b = stand.blocks.firstIndex(where: { standEqual($0.id, s.block_id ?? "") }) else { return "unknown_target" }
                item.status = "open"; item.owner = attributed(item.owner); item.due = attributed(item.due)
                item.evidence = s.evidence; item.answer_evidence = []
                stand.blocks[b].items.append(item)
            } else {
                guard let (b, i) = position(stand, target) else { return "unknown_target" }
                guard stand.blocks[b].items[i].kind == item.kind else { return "invalid_payload" }
                stand.blocks[b].items[i].text = item.text
                if item.owner != nil { stand.blocks[b].items[i].owner = attributed(item.owner) }
                if item.due != nil { stand.blocks[b].items[i].due = attributed(item.due) }
                append(s.evidence, to: &stand.blocks[b].items[i].evidence)
            }
        case "answer", "complete":
            guard let (b, i) = position(stand, target) else { return "unknown_target" }
            let item = stand.blocks[b].items[i]
            guard (s.op != "answer" || item.kind == "question"), (s.op != "complete" || item.kind == "task") else { return "invalid_target_kind" }
            guard !item.evidence.isEmpty || !s.evidence.isEmpty else { return "missing_evidence" }
            if proposed {
                if item.status == "open" { stand.blocks[b].items[i].status = "answer_proposed" }
            } else {
                stand.blocks[b].items[i].status = s.op == "answer" ? "answered" : "done"
                append(s.evidence, to: &stand.blocks[b].items[i].answer_evidence)
            }
        case "set_agenda_status":
            if let index = stand.agenda.firstIndex(where: { standEqual($0.id, target) }) {
                guard let status = s.status, ["covered", "open", "unplanned"].contains(status) else { return "invalid_payload" }
                stand.agenda[index].status = stand.agenda[index].appointment_id == nil ? "unplanned" : status
                append(s.evidence, to: &stand.agenda[index].evidence)
            } else {
                guard var a = s.agenda else { return "unknown_target" }
                guard !a.id.isEmpty, standEqual(a.id, target), !exists(stand, a.id), nonempty(a.title),
                      let status = s.status, ["covered", "open", "unplanned"].contains(status) else { return "invalid_payload" }
                if a.appointment_id?.isEmpty ?? true { a.appointment_id = nil; a.status = "unplanned" }
                else { a.status = status }
                a.evidence = s.evidence; stand.agenda.append(a)
            }
        case "add_recommendation":
            guard var r = s.recommendation else { return "invalid_payload" }
            guard !r.id.isEmpty, !exists(stand, r.id) else { return "duplicate_target" }
            guard ["open_question", "next_step"].contains(r.kind), nonempty(r.text) else { return "invalid_payload" }
            r.is_proposal = true; r.status = "proposed"; r.evidence = s.evidence
            stand.recommendations.append(r)
        case "discard_recommendation", "adopt_recommendation":
            guard s.author == "person" else { return "person_required" }
            guard let index = stand.recommendations.firstIndex(where: { standEqual($0.id, target) }) else { return "unknown_target" }
            let r = stand.recommendations[index]
            guard r.status == "proposed" else { return "closed_recommendation" }
            guard !r.evidence.isEmpty || !s.evidence.isEmpty else { return "missing_evidence" }
            if s.op == "adopt_recommendation" {
                guard var item = s.item else { return "invalid_payload" }
                guard !item.id.isEmpty, !exists(stand, item.id) else { return "duplicate_target" }
                guard let b = stand.blocks.firstIndex(where: { standEqual($0.id, s.block_id ?? "") }) else { return "unknown_target" }
                item.kind = r.kind == "open_question" ? "question" : "task"
                item.text = r.text; item.status = "open"; item.owner = nil; item.due = nil
                item.evidence = r.evidence; append(s.evidence, to: &item.evidence); item.answer_evidence = []
                stand.blocks[b].items.append(item)
            }
            stand.recommendations[index].status = s.op == "adopt_recommendation" ? "adopted" : "discarded"
        case "set_summary":
            guard let summary = s.summary else { return "invalid_payload" }
            guard StandText.sentenceCount(summary) <= 5, summary.unicodeScalars.count <= 1000 else { return "summary_too_long" }
            stand.summary = summary; stand.summary_evidence = s.evidence
        default: return "unknown_operation"
        }
        for r in s.evidence {
            stand.transcript_version = max(stand.transcript_version, r.transcript_version)
            stand.processed_through = max(stand.processed_through, r.end)
        }
        return nil
    }
}
