import Foundation

public enum StandMigrationError: Error { case invalidTime, unknownSchema }

public enum StandMigration {
    public static func milliseconds(_ seconds: Double) throws -> Int64 {
        let value = (seconds * 1000).rounded(.toNearestOrAwayFromZero)
        guard seconds.isFinite, seconds >= 0, value.isFinite, value < Double(Int64.max) else {
            throw StandMigrationError.invalidTime
        }
        return Int64(value)
    }
    /// Round seconds once at the native v1 boundary; preserve exact original bits.
    public static func archive(_ old: LiveState) throws -> StandLegacyState {
        func bits(_ seconds: Double) -> String { String(format: "%016llx", seconds.bitPattern) }
        func refs(_ evidence: [LiveEvidence]) throws -> [StandLegacyEvidence] {
            try evidence.map { r in
                StandLegacyEvidence(transcript_version: Int64(r.transcriptVersion), segment_id: r.segmentId,
                    start: try milliseconds(r.start), end: try milliseconds(r.end),
                    start_seconds_bits: bits(r.start), end_seconds_bits: bits(r.end))
            }
        }
        return StandLegacyState(summary: old.summary, items: try old.items.map { i in
            StandLegacyItem(id: i.id, kind: i.kind.rawValue, text: i.text, owner: i.owner, due: i.due,
                status: i.status.rawValue, evidence: try refs(i.evidence), answer_evidence: try refs(i.answerEvidence))
        }, transcript_version: Int64(old.transcriptVersion), processed_through: try milliseconds(old.processedThrough),
           tick: Int64(old.tick), rejected: Int64(old.rejected), processed_through_seconds_bits: bits(old.processedThrough))
    }
    private static func refs(_ legacy: [StandLegacyEvidence]) -> [StandEvidence] {
        legacy.map { StandEvidence(transcript_version: $0.transcript_version, segment_id: $0.segment_id, start: $0.start, end: $0.end) }
    }
    public static func migrate(_ old: StandLegacyState) -> LiveStandV2 {
        var stand = LiveStandV2(summary: old.summary, transcript_version: old.transcript_version,
            processed_through: old.processed_through, rejected: old.rejected, legacy_v1: old)
        stand.summary = StandText.shortSummary(old.summary)
        var block: Int?
        for oldItem in old.items {
            let evidence = refs(oldItem.evidence)
            for r in evidence where !stand.summary_evidence.contains(r) { stand.summary_evidence.append(r) }
            if oldItem.kind == "topic" {
                stand.blocks.append(StandBlock(id: oldItem.id, title: oldItem.text,
                    start: evidence.map(\.start).min() ?? 0,
                    end: oldItem.status == "done" ? evidence.map(\.end).max() : nil,
                    status: oldItem.status == "done" ? "closed" : "open", evidence: evidence))
                block = stand.blocks.count - 1
            } else if oldItem.kind == "suggestion" {
                stand.recommendations.append(StandRecommendation(id: oldItem.id, kind: "next_step", text: oldItem.text,
                    status: oldItem.status == "done" ? "adopted" : "proposed", is_proposal: true, evidence: evidence))
            } else {
                if block == nil {
                    var id = "migration/without-topic"
                    while old.items.contains(where: { standEqual($0.id, id) }) { id += "_" }
                    stand.blocks.append(StandBlock(id: id, title: "Ohne Thema", start: evidence.map(\.start).min() ?? 0, status: "open"))
                    block = stand.blocks.count - 1
                }
                guard let index = block else { continue }
                let kind = oldItem.kind == "decision" ? "decision" : oldItem.kind == "todo" ? "task" : "question"
                let status = oldItem.status == "done" ? (kind == "question" ? "answered" : "done")
                    : oldItem.status == "answerProposed" ? "answer_proposed" : "open"
                stand.blocks[index].items.append(StandItem(id: oldItem.id, kind: kind, text: oldItem.text,
                    status: status, owner: oldItem.owner, due: oldItem.due, evidence: evidence,
                    answer_evidence: refs(oldItem.answer_evidence)))
            }
        }
        stand.blocks.sort { a, b in a.start == b.start ? standLess(a.id, b.id) : a.start < b.start }
        return stand
    }
    public static func steps(_ old: StandLegacyState) -> [StandStep] {
        [StandStep(step_id: "migration/v1", writer: "migration/v1", writer_epoch: 0, sequence: 1,
            author: "person", op: "import_v1", legacy_v1: old)]
    }
    /// Schema is checked separately, including the legacy absent/null form.
    /// All other V2-only wire keys prohibit the permissive V1 fallback.
    /// Computed to avoid shared state or actor-isolated caches in Swift 6.
    static var v2ExclusivePayloadKeys: [LiveStandV2.CodingKeys] {
        LiveStandV2.CodingKeys.allCases.filter {
            $0 != .schema && LiveState.CodingKeys(rawValue: $0.rawValue) == nil
        }
    }
    /// Also used by the nested `live` field in a persisted session. Unknown or
    /// malformed schemas fail closed; only absent legacy fields get defaults.
    public static func decode(from decoder: Decoder) throws -> LiveStandV2 {
        let fields = try decoder.container(keyedBy: LiveStandV2.CodingKeys.self)
        if fields.contains(.schema), try !fields.decodeNil(forKey: .schema) {
            guard let schema = try? fields.decode(String.self, forKey: .schema),
                  schema == "lva.stand/2" else { throw StandMigrationError.unknownSchema }
            return try LiveStandV2(from: decoder)
        }
        // Presence, including null, identifies V2. Keys unknown to both models
        // remain compatible with V1; they provide no evidence of a V2 payload.
        guard v2ExclusivePayloadKeys.allSatisfy({ !fields.contains($0) }) else {
            throw StandMigrationError.unknownSchema
        }
        return migrate(try archive(LiveState(from: decoder)))
    }
    private struct Opened: Decodable {
        let stand: LiveStandV2
        init(from decoder: Decoder) throws { stand = try StandMigration.decode(from: decoder) }
    }
    public static func open(_ data: Data) throws -> LiveStandV2 {
        try JSONDecoder().decode(Opened.self, from: data).stand
    }
}
