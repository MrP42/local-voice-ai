import Foundation

public enum StandMigrationError: Error { case invalidTime, unknownSchema }

public enum StandMigration {
    /// Round seconds once at the native v1 boundary; preserve exact original bits.
    public static func archive(_ old: LiveState) throws -> StandLegacyState {
        func milliseconds(_ seconds: Double) throws -> Int64 {
            guard seconds.isFinite, seconds >= 0, seconds * 1000 < Double(Int64.max) else {
                throw StandMigrationError.invalidTime
            }
            return Int64((seconds * 1000).rounded(.toNearestOrAwayFromZero))
        }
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
        var sentences = 0, content = false, summary = ""
        for scalar in old.summary.unicodeScalars {
            let whitespace = CharacterSet.whitespacesAndNewlines.contains(scalar)
            if sentences == 5 && !whitespace { break }
            summary.unicodeScalars.append(scalar)
            if [46, 33, 63].contains(scalar.value) {
                if content { sentences += 1; content = false }
            } else if !whitespace { content = true }
        }
        stand.summary = summary.trimmingCharacters(in: .whitespacesAndNewlines)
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
    private struct Schema: Decodable { let schema: String? }
    public static func open(_ data: Data) throws -> LiveStandV2 {
        let decoder = JSONDecoder()
        if let schema = try decoder.decode(Schema.self, from: data).schema {
            guard schema == "lva.stand/2" else { throw StandMigrationError.unknownSchema }
            return try decoder.decode(LiveStandV2.self, from: data)
        }
        return migrate(try archive(decoder.decode(LiveState.self, from: data)))
    }
}
