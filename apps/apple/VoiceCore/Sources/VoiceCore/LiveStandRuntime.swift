import Foundation

/// Why a recommendation cannot currently be adopted; nil means it is adoptable.
public enum StandAdoptBlockReason: Equatable, Sendable {
    case keinThema
    case keinBeleg
    case nichtVorgeschlagen
}

extension LiveStandV2 {
    /// Temporary projection for the existing Apple prompt and unchanged V1 views.
    /// Never persisted as the authoritative stand. Terminal V2 entries stay closed.
    public var legacyView: LiveState {
        func refs(_ evidence: [StandEvidence]) -> [LiveEvidence] {
            evidence.map { LiveEvidence(transcriptVersion: Int(clamping: $0.transcript_version), segmentId: $0.segment_id,
                                        start: Double($0.start) / 1000, end: Double($0.end) / 1000) }
        }
        func status(_ value: String) -> LiveItem.Status {
            switch value {
            case "done", "answered", "discarded", "closed", "adopted": return .done
            case "answer_proposed": return .answerProposed
            default: return .active
            }
        }
        var old = LiveState()
        old.summary = summary
        old.transcriptVersion = Int(clamping: transcript_version)
        old.processedThrough = Double(processed_through) / 1000
        old.rejected = Int(clamping: rejected)
        for block in blocks {
            // This block groups pre-topic entries; it was never a visible V1 topic.
            if !block.id.hasPrefix("migration/without-topic") || block.title != "Ohne Thema" {
                old.items.append(LiveItem(id: block.id, kind: .topic, text: block.title, status: status(block.status),
                                          evidence: refs(block.evidence), answerEvidence: []))
            }
            for item in block.items {
                let kind: LiveItem.Kind
                switch item.kind {
                case "task": kind = .todo
                case "question": kind = .open
                default: kind = .decision
                }
                old.items.append(LiveItem(id: item.id, kind: kind, text: item.text, owner: item.owner, due: item.due,
                                          status: status(item.status), evidence: refs(item.evidence), answerEvidence: refs(item.answer_evidence)))
            }
        }
        old.items += recommendations.map {
            LiveItem(id: $0.id, kind: .suggestion, text: $0.text, status: status($0.status), evidence: refs($0.evidence), answerEvidence: [])
        }
        // V1 IDs encode the tick. Carry it across restart, including migrated IDs.
        old.tick = max(Int(clamping: legacy_v1?.tick ?? 0), old.items.compactMap { item in
            item.id.hasPrefix("l") ? Int(item.id.dropFirst().split(separator: "-").first ?? "") : nil
        }.max() ?? 0)
        return old
    }

    /// Use the proven V1 validator at the old model-output boundary, then copy only
    /// accepted changes into V2. Never remigrate the whole stand: agenda, native
    /// item kinds, discarded status and the immutable V1 archive must survive.
    @discardableResult
    public mutating func apply(_ delta: LiveDelta, segments: [LiveSegment]) throws -> LiveApplyReport {
        var old = legacyView
        // A V2 agenda can also use an lN-M ID. Reserve every existing ID.
        let ids = blocks.map(\.id) + blocks.flatMap { $0.items.map(\.id) } + agenda.map(\.id) + recommendations.map(\.id)
        for id in ids where id.hasPrefix("l") {
            if let tick = Int(id.dropFirst().split(separator: "-").first ?? "") { old.tick = max(old.tick, tick) }
        }
        guard old.tick < Int.max else { throw StandMigrationError.invalidTime }
        let closedTopics = blocks.filter { $0.status == "closed" }
        let report = old.apply(delta, segments: segments, duplicate: { item, add, evidence in
            guard item.kind == add.kind, LiveState.norm(item.text) == LiveState.norm(add.text) else { return false }
            if item.status != .done { return true }
            // Terminal entries never grow, even in this tick's V1 projection.
            // Compare original audio, since refinement replaces segment IDs.
            func overlaps(_ start: Double, _ end: Double) -> Bool {
                evidence.contains { current in
                    (start < current.end && current.start < end)
                        || (start == current.start && (start == end || current.start == current.end))
                }
            }
            if item.kind == .topic, let block = closedTopics.first(where: { standEqual($0.id, item.id) }) {
                let end = block.end ?? block.evidence.map(\.end).max() ?? block.start
                return overlaps(Double(block.start) / 1000, Double(end) / 1000)
            }
            return item.evidence.contains { previous in overlaps(previous.start, previous.end) }
        })
        let migrated = try old.standV2()
        var summaryEvidence: [StandEvidence] = []
        if delta.summary?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty == false {
            summaryEvidence = try segments.filter(\.isFinal).map {
                StandEvidence(transcript_version: transcript_version, segment_id: $0.id,
                              start: try StandMigration.milliseconds($0.start), end: try StandMigration.milliseconds($0.end))
            }
        }
        let changed = Set((report.added + report.updated + report.proposedAnswers).map { Data($0.utf8) })
        // Create/update topics first, so additions in the same delta can use
        // their time boundaries regardless of the V1 flat-list order.
        for block in migrated.blocks {
            guard !Self.isUngrouped(block) else { continue }
            if let b = blocks.firstIndex(where: { standEqual($0.id, block.id) }) {
                if changed.contains(Data(block.id.utf8)) {
                    blocks[b].title = block.title; blocks[b].evidence = block.evidence
                }
            } else {
                var added = block; added.items = []; blocks.append(added)
            }
        }
        // Reserve even not-yet-inserted additions when creating a grouping ID.
        let reserved = ids + report.added
        for block in migrated.blocks {
            for item in block.items where changed.contains(Data(item.id.utf8)) {
                if let (b, i) = itemPosition(item.id) {
                    let kind = blocks[b].items[i].kind
                    blocks[b].items[i] = item
                    blocks[b].items[i].kind = kind
                } else {
                    let b = topicBlock(for: item.evidence, onlyOpen: true) ?? ungroupedBlock(at: item.evidence.map(\.start).min() ?? 0, reserved: reserved)
                    blocks[b].items.append(item)
                }
            }
        }
        for recommendation in migrated.recommendations where changed.contains(Data(recommendation.id.utf8)) {
            if let i = recommendations.firstIndex(where: { standEqual($0.id, recommendation.id) }) {
                recommendations[i].text = recommendation.text
                recommendations[i].evidence = recommendation.evidence
            } else { recommendations.append(recommendation) }
        }
        summary = StandText.shortSummary(old.summary)
        if delta.summary?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty == false {
            summary_evidence = summaryEvidence
        }
        processed_through = max(processed_through, migrated.processed_through); rejected = migrated.rejected
        blocks.sort { $0.start == $1.start ? standLess($0.id, $1.id) : $0.start < $1.start }
        return report
    }

    private static func isUngrouped(_ block: StandBlock) -> Bool {
        block.id.hasPrefix("migration/without-topic") && block.title == "Ohne Thema"
    }

    /// All evidence must fit one topic. A following topic bounds an earlier
    /// one even if its explicit end is absent. AI additions require an open topic;
    /// human adoption may add an item to a closed topic without reopening it.
    private func topicBlock(for evidence: [StandEvidence], onlyOpen: Bool) -> Int? {
        guard !evidence.isEmpty else { return nil }
        return blocks.indices.filter { b in
            let block = blocks[b]
            guard !Self.isUngrouped(block), (!onlyOpen || block.status == "open") else { return false }
            let next = blocks.filter { !Self.isUngrouped($0) && $0.start > block.start }.map(\.start).min()
            let end = min(block.end ?? Int64.max, next ?? Int64.max)
            return evidence.allSatisfy { $0.start >= block.start && $0.start < end && $0.end <= end }
        }.sorted { a, b in
            blocks[a].start == blocks[b].start ? standLess(blocks[a].id, blocks[b].id) : blocks[a].start > blocks[b].start
        }.first
    }

    private mutating func ungroupedBlock(at start: Int64, reserved: [String]) -> Int {
        if let b = blocks.firstIndex(where: { Self.isUngrouped($0) && $0.status == "open" }) {
            blocks[b].start = min(blocks[b].start, start)
            return b
        }
        let id = unusedID("migration/without-topic", reserved: reserved)
        blocks.append(StandBlock(id: id, title: "Ohne Thema", start: start, status: "open"))
        return blocks.count - 1
    }

    private func unusedID(_ base: String, reserved: [String] = []) -> String {
        let ids = reserved + blocks.map(\.id) + blocks.flatMap { $0.items.map(\.id) } + agenda.map(\.id) + recommendations.map(\.id)
        var id = base
        while ids.contains(where: { standEqual($0, id) }) { id += "_" }
        return id
    }

    private func itemPosition(_ id: String) -> (Int, Int)? {
        for b in blocks.indices {
            if let i = blocks[b].items.firstIndex(where: { standEqual($0.id, id) }) { return (b, i) }
        }
        return nil
    }

    @discardableResult
    public mutating func confirmDone(_ id: String) -> Bool {
        guard let (b, i) = itemPosition(id), ["task", "question"].contains(blocks[b].items[i].kind),
              ["open", "answer_proposed"].contains(blocks[b].items[i].status) else { return false }
        blocks[b].items[i].status = blocks[b].items[i].kind == "question" ? "answered" : "done"
        return true
    }

    @discardableResult
    public mutating func discard(_ id: String) -> Bool {
        guard let (b, i) = itemPosition(id), ["task", "question"].contains(blocks[b].items[i].kind),
              ["open", "answer_proposed"].contains(blocks[b].items[i].status) else { return false }
        blocks[b].items[i].status = "discarded"
        return true
    }

    @discardableResult
    public mutating func rejectAnswer(_ id: String) -> Bool {
        guard let (b, i) = itemPosition(id), blocks[b].items[i].kind == "question",
              blocks[b].items[i].status == "answer_proposed" else { return false }
        blocks[b].items[i].status = "open"; blocks[b].items[i].answer_evidence = []
        return true
    }

    /// The latest real topic is running only while open and without an end.
    /// A newer closed topic never revives an older open topic. Shared by display
    /// and recommendation fallback; synthetic Ohne Thema groups do not count.
    public var runningTopic: StandBlock? {
        let latest = blocks.filter { !Self.isUngrouped($0) }
            .sorted { a, b in a.start == b.start ? standLess(a.id, b.id) : a.start > b.start }.first
        guard let latest, latest.status == "open", latest.end == nil else { return nil }
        return latest
    }

    private func adoptionBlock(for recommendation: StandRecommendation) -> StandBlock? {
        if let b = topicBlock(for: recommendation.evidence, onlyOpen: false) { return blocks[b] }
        return runningTopic
    }

    /// Missing, terminal or unsupported recommendations are not adoptable proposals.
    /// Status takes precedence over missing evidence, which takes precedence over topic.
    public func adoptBlockReason(_ id: String) -> StandAdoptBlockReason? {
        guard let recommendation = recommendations.first(where: { standEqual($0.id, id) }),
              recommendation.status == "proposed",
              ["open_question", "next_step"].contains(recommendation.kind) else { return .nichtVorgeschlagen }
        guard !recommendation.evidence.isEmpty else { return .keinBeleg }
        guard adoptionBlock(for: recommendation) != nil else { return .keinThema }
        return nil
    }

    /// The evidence's occasion topic (including closed topics), otherwise the
    /// running topic. No caller-selected target and no implicit topic creation.
    public func adoptTarget(_ id: String) -> (blockID: String, title: String)? {
        guard adoptBlockReason(id) == nil,
              let r = recommendations.first(where: { standEqual($0.id, id) }),
              let block = adoptionBlock(for: r) else { return nil }
        return (block.id, block.title)
    }

    @discardableResult
    public mutating func adoptRecommendation(_ id: String) -> Bool {
        guard let target = adoptTarget(id),
              let b = blocks.firstIndex(where: { standEqual($0.id, target.blockID) }),
              let r = recommendations.firstIndex(where: { standEqual($0.id, id) })
        else { return false }
        let recommendation = recommendations[r]
        let item = StandItem(id: unusedID(recommendation.id + "/adopted"),
            kind: recommendation.kind == "open_question" ? "question" : "task",
            text: recommendation.text, status: "open", evidence: recommendation.evidence)
        blocks[b].items.append(item)
        recommendations[r].status = "adopted"
        return true
    }

    @discardableResult
    public mutating func discardRecommendation(_ id: String) -> Bool {
        guard let r = recommendations.firstIndex(where: { standEqual($0.id, id) }),
              recommendations[r].status == "proposed" else { return false }
        recommendations[r].status = "discarded"
        return true
    }

    public func evidence(for id: String) -> [StandEvidence] {
        if let (b, i) = itemPosition(id) {
            return blocks[b].items[i].evidence + blocks[b].items[i].answer_evidence.filter { !blocks[b].items[i].evidence.contains($0) }
        }
        if let block = blocks.first(where: { standEqual($0.id, id) }) { return block.evidence }
        if let recommendation = recommendations.first(where: { standEqual($0.id, id) }) { return recommendation.evidence }
        return agenda.first(where: { standEqual($0.id, id) })?.evidence ?? []
    }
}
