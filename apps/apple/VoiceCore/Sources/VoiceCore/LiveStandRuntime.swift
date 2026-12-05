import Foundation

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
        let report = old.apply(delta, segments: segments)
        let migrated = try old.standV2()
        var summaryEvidence: [StandEvidence] = []
        if delta.summary?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty == false {
            summaryEvidence = try segments.filter(\.isFinal).map {
                StandEvidence(transcript_version: transcript_version, segment_id: $0.id,
                              start: try StandMigration.milliseconds($0.start), end: try StandMigration.milliseconds($0.end))
            }
        }
        let changed = Set(report.added + report.updated + report.proposedAnswers)
        for block in migrated.blocks {
            var targetID = block.id
            if block.id.hasPrefix("migration/without-topic"), block.title == "Ohne Thema" {
                if let existing = blocks.first(where: { $0.id.hasPrefix("migration/without-topic") && $0.title == "Ohne Thema" }) {
                    targetID = existing.id
                } else {
                    let reserved = Set(ids + blocks.map(\.id))
                    while reserved.contains(targetID) { targetID += "_" }
                }
            }
            if let b = blocks.firstIndex(where: { $0.id == targetID }) {
                if changed.contains(block.id) {
                    blocks[b].title = block.title; blocks[b].evidence = block.evidence
                }
            } else {
                var added = block; added.id = targetID; added.items = []; blocks.append(added)
            }
            for item in block.items where changed.contains(item.id) {
                if let (b, i) = itemPosition(item.id) {
                    let kind = blocks[b].items[i].kind
                    blocks[b].items[i] = item
                    blocks[b].items[i].kind = kind
                } else if let b = blocks.firstIndex(where: { $0.id == targetID }) {
                    blocks[b].items.append(item)
                }
            }
        }
        for recommendation in migrated.recommendations where changed.contains(recommendation.id) {
            if let i = recommendations.firstIndex(where: { $0.id == recommendation.id }) {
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

    private func itemPosition(_ id: String) -> (Int, Int)? {
        for b in blocks.indices {
            if let i = blocks[b].items.firstIndex(where: { $0.id == id }) { return (b, i) }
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

    public func evidence(for id: String) -> [StandEvidence] {
        if let (b, i) = itemPosition(id) {
            return blocks[b].items[i].evidence + blocks[b].items[i].answer_evidence.filter { !blocks[b].items[i].evidence.contains($0) }
        }
        if let block = blocks.first(where: { $0.id == id }) { return block.evidence }
        if let recommendation = recommendations.first(where: { $0.id == id }) { return recommendation.evidence }
        return agenda.first(where: { $0.id == id })?.evidence ?? []
    }
}
