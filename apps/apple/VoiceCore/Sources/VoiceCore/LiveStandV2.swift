import Foundation

// lva.stand/2 (I4): wire field names deliberately match snake_case JSON.
// Times are integer milliseconds. Optional wire fields encode explicit null.

public struct StandEvidence: Codable, Equatable, Sendable {
    public var transcript_version: Int64
    public var segment_id: String
    public var start: Int64
    public var end: Int64
    public init(
        transcript_version: Int64 = 0,
        segment_id: String = "",
        start: Int64 = 0,
        end: Int64 = 0
    ) {
        self.transcript_version = transcript_version
        self.segment_id = segment_id
        self.start = start
        self.end = end
    }
    private enum CodingKeys: String, CodingKey { case transcript_version, segment_id, start, end }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        transcript_version = try c.decode(Int64.self, forKey: .transcript_version)
        segment_id = try c.decode(String.self, forKey: .segment_id)
        start = try c.decode(Int64.self, forKey: .start)
        end = try c.decode(Int64.self, forKey: .end)
    }
    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(transcript_version, forKey: .transcript_version)
        try c.encode(segment_id, forKey: .segment_id)
        try c.encode(start, forKey: .start)
        try c.encode(end, forKey: .end)
    }
}

public struct StandSegment: Codable, Equatable, Sendable {
    public var transcript_version: Int64
    public var id: String
    public var start: Int64
    public var end: Int64
    public var text: String
    public var speaker: String
    public init(
        transcript_version: Int64 = 0,
        id: String = "",
        start: Int64 = 0,
        end: Int64 = 0,
        text: String = "",
        speaker: String = ""
    ) {
        self.transcript_version = transcript_version
        self.id = id
        self.start = start
        self.end = end
        self.text = text
        self.speaker = speaker
    }
    private enum CodingKeys: String, CodingKey { case transcript_version, id, start, end, text, speaker }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        transcript_version = try c.decode(Int64.self, forKey: .transcript_version)
        id = try c.decode(String.self, forKey: .id)
        start = try c.decode(Int64.self, forKey: .start)
        end = try c.decode(Int64.self, forKey: .end)
        text = try c.decode(String.self, forKey: .text)
        speaker = try c.contains(.speaker) ? c.decode(String.self, forKey: .speaker) : ""
    }
    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(transcript_version, forKey: .transcript_version)
        try c.encode(id, forKey: .id)
        try c.encode(start, forKey: .start)
        try c.encode(end, forKey: .end)
        try c.encode(text, forKey: .text)
        try c.encode(speaker, forKey: .speaker)
    }
}

public struct StandItem: Codable, Equatable, Sendable {
    public var id: String
    public var kind: String
    public var text: String
    public var status: String
    public var owner: String?
    public var due: String?
    public var evidence: [StandEvidence]
    public var answer_evidence: [StandEvidence]
    public init(
        id: String = "",
        kind: String = "",
        text: String = "",
        status: String = "",
        owner: String? = nil,
        due: String? = nil,
        evidence: [StandEvidence] = [],
        answer_evidence: [StandEvidence] = []
    ) {
        self.id = id
        self.kind = kind
        self.text = text
        self.status = status
        self.owner = owner
        self.due = due
        self.evidence = evidence
        self.answer_evidence = answer_evidence
    }
    private enum CodingKeys: String, CodingKey { case id, kind, text, status, owner, due, evidence, answer_evidence }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        kind = try c.decode(String.self, forKey: .kind)
        text = try c.decode(String.self, forKey: .text)
        status = try c.decode(String.self, forKey: .status)
        owner = try c.decodeIfPresent(String.self, forKey: .owner)
        due = try c.decodeIfPresent(String.self, forKey: .due)
        evidence = try c.decode([StandEvidence].self, forKey: .evidence)
        answer_evidence = try c.contains(.answer_evidence) ? c.decode([StandEvidence].self, forKey: .answer_evidence) : []
    }
    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(kind, forKey: .kind)
        try c.encode(text, forKey: .text)
        try c.encode(status, forKey: .status)
        try c.encode(owner, forKey: .owner)
        try c.encode(due, forKey: .due)
        try c.encode(evidence, forKey: .evidence)
        try c.encode(answer_evidence, forKey: .answer_evidence)
    }
}

public struct StandBlock: Codable, Equatable, Sendable {
    public var id: String
    public var title: String
    public var start: Int64
    public var end: Int64?
    public var status: String
    public var evidence: [StandEvidence]
    public var items: [StandItem]
    public init(
        id: String = "",
        title: String = "",
        start: Int64 = 0,
        end: Int64? = nil,
        status: String = "",
        evidence: [StandEvidence] = [],
        items: [StandItem] = []
    ) {
        self.id = id
        self.title = title
        self.start = start
        self.end = end
        self.status = status
        self.evidence = evidence
        self.items = items
    }
    private enum CodingKeys: String, CodingKey { case id, title, start, end, status, evidence, items }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        title = try c.decode(String.self, forKey: .title)
        start = try c.decode(Int64.self, forKey: .start)
        end = try c.decodeIfPresent(Int64.self, forKey: .end)
        status = try c.decode(String.self, forKey: .status)
        evidence = try c.decode([StandEvidence].self, forKey: .evidence)
        items = try c.contains(.items) ? c.decode([StandItem].self, forKey: .items) : []
    }
    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(title, forKey: .title)
        try c.encode(start, forKey: .start)
        try c.encode(end, forKey: .end)
        try c.encode(status, forKey: .status)
        try c.encode(evidence, forKey: .evidence)
        try c.encode(items, forKey: .items)
    }
}

public struct StandRecommendation: Codable, Equatable, Sendable {
    public var id: String
    public var kind: String
    public var text: String
    public var status: String
    public var is_proposal: Bool
    public var evidence: [StandEvidence]
    public init(
        id: String = "",
        kind: String = "",
        text: String = "",
        status: String = "",
        is_proposal: Bool = false,
        evidence: [StandEvidence] = []
    ) {
        self.id = id
        self.kind = kind
        self.text = text
        self.status = status
        self.is_proposal = is_proposal
        self.evidence = evidence
    }
    private enum CodingKeys: String, CodingKey { case id, kind, text, status, is_proposal, evidence }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        kind = try c.decode(String.self, forKey: .kind)
        text = try c.decode(String.self, forKey: .text)
        status = try c.decode(String.self, forKey: .status)
        is_proposal = try c.decode(Bool.self, forKey: .is_proposal)
        evidence = try c.decode([StandEvidence].self, forKey: .evidence)
    }
    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(kind, forKey: .kind)
        try c.encode(text, forKey: .text)
        try c.encode(status, forKey: .status)
        try c.encode(is_proposal, forKey: .is_proposal)
        try c.encode(evidence, forKey: .evidence)
    }
}

public struct StandAgenda: Codable, Equatable, Sendable {
    public var id: String
    public var title: String
    public var appointment_id: String?
    public var status: String
    public var evidence: [StandEvidence]
    public init(
        id: String = "",
        title: String = "",
        appointment_id: String? = nil,
        status: String = "",
        evidence: [StandEvidence] = []
    ) {
        self.id = id
        self.title = title
        self.appointment_id = appointment_id
        self.status = status
        self.evidence = evidence
    }
    private enum CodingKeys: String, CodingKey { case id, title, appointment_id, status, evidence }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        title = try c.decode(String.self, forKey: .title)
        appointment_id = try c.decodeIfPresent(String.self, forKey: .appointment_id)
        status = try c.decode(String.self, forKey: .status)
        evidence = try c.decode([StandEvidence].self, forKey: .evidence)
    }
    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(title, forKey: .title)
        try c.encode(appointment_id, forKey: .appointment_id)
        try c.encode(status, forKey: .status)
        try c.encode(evidence, forKey: .evidence)
    }
}

public struct LiveStandV2: Codable, Equatable, Sendable {
    public var schema: String
    public var summary: String
    public var summary_evidence: [StandEvidence]
    public var blocks: [StandBlock]
    public var agenda: [StandAgenda]
    public var recommendations: [StandRecommendation]
    public var transcript_version: Int64
    public var processed_through: Int64
    public var rejected: Int64
    public var stale_epochs: Int64
    public var legacy_v1: StandLegacyState?
    public init(
        schema: String = "lva.stand/2",
        summary: String = "",
        summary_evidence: [StandEvidence] = [],
        blocks: [StandBlock] = [],
        agenda: [StandAgenda] = [],
        recommendations: [StandRecommendation] = [],
        transcript_version: Int64 = 1,
        processed_through: Int64 = 0,
        rejected: Int64 = 0,
        stale_epochs: Int64 = 0,
        legacy_v1: StandLegacyState? = nil
    ) {
        self.schema = schema
        self.summary = summary
        self.summary_evidence = summary_evidence
        self.blocks = blocks
        self.agenda = agenda
        self.recommendations = recommendations
        self.transcript_version = transcript_version
        self.processed_through = processed_through
        self.rejected = rejected
        self.stale_epochs = stale_epochs
        self.legacy_v1 = legacy_v1
    }
    enum CodingKeys: String, CodingKey, CaseIterable { case schema, summary, summary_evidence, blocks, agenda, recommendations, transcript_version, processed_through, rejected, stale_epochs, legacy_v1 }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        schema = try c.decode(String.self, forKey: .schema)
        summary = try c.decode(String.self, forKey: .summary)
        summary_evidence = try c.decode([StandEvidence].self, forKey: .summary_evidence)
        blocks = try c.decode([StandBlock].self, forKey: .blocks)
        agenda = try c.decode([StandAgenda].self, forKey: .agenda)
        recommendations = try c.decode([StandRecommendation].self, forKey: .recommendations)
        transcript_version = try c.decode(Int64.self, forKey: .transcript_version)
        processed_through = try c.decode(Int64.self, forKey: .processed_through)
        rejected = try c.decode(Int64.self, forKey: .rejected)
        stale_epochs = try c.decode(Int64.self, forKey: .stale_epochs)
        legacy_v1 = try c.decodeIfPresent(StandLegacyState.self, forKey: .legacy_v1)
    }
    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(schema, forKey: .schema)
        try c.encode(summary, forKey: .summary)
        try c.encode(summary_evidence, forKey: .summary_evidence)
        try c.encode(blocks, forKey: .blocks)
        try c.encode(agenda, forKey: .agenda)
        try c.encode(recommendations, forKey: .recommendations)
        try c.encode(transcript_version, forKey: .transcript_version)
        try c.encode(processed_through, forKey: .processed_through)
        try c.encode(rejected, forKey: .rejected)
        try c.encode(stale_epochs, forKey: .stale_epochs)
        try c.encode(legacy_v1, forKey: .legacy_v1)
    }
}

public struct StandStep: Codable, Equatable, Sendable {
    public var step_id: String
    public var writer: String
    public var writer_epoch: Int64
    public var sequence: Int64
    public var author: String
    public var predecessors: [String]
    public var evidence: [StandEvidence]
    public var op: String
    public var target_id: String?
    public var block_id: String?
    public var item: StandItem?
    public var block: StandBlock?
    public var recommendation: StandRecommendation?
    public var agenda: StandAgenda?
    public var status: String?
    public var summary: String?
    public var neuer_schreiber: String?
    public var epoche: Int64?
    public var bestaetigt_bis: StandWriterLimits?
    public var legacy_v1: StandLegacyState?
    public init(
        step_id: String = "",
        writer: String = "",
        writer_epoch: Int64 = 0,
        sequence: Int64 = 0,
        author: String = "",
        predecessors: [String] = [],
        evidence: [StandEvidence] = [],
        op: String = "",
        target_id: String? = nil,
        block_id: String? = nil,
        item: StandItem? = nil,
        block: StandBlock? = nil,
        recommendation: StandRecommendation? = nil,
        agenda: StandAgenda? = nil,
        status: String? = nil,
        summary: String? = nil,
        neuer_schreiber: String? = nil,
        epoche: Int64? = nil,
        bestaetigt_bis: StandWriterLimits? = nil,
        legacy_v1: StandLegacyState? = nil
    ) {
        self.step_id = step_id
        self.writer = writer
        self.writer_epoch = writer_epoch
        self.sequence = sequence
        self.author = author
        self.predecessors = predecessors
        self.evidence = evidence
        self.op = op
        self.target_id = target_id
        self.block_id = block_id
        self.item = item
        self.block = block
        self.recommendation = recommendation
        self.agenda = agenda
        self.status = status
        self.summary = summary
        self.neuer_schreiber = neuer_schreiber
        self.epoche = epoche
        self.bestaetigt_bis = bestaetigt_bis
        self.legacy_v1 = legacy_v1
    }
    private enum CodingKeys: String, CodingKey { case step_id, writer, writer_epoch, sequence, author, predecessors, evidence, op, target_id, block_id, item, block, recommendation, agenda, status, summary, legacy_v1, neuer_schreiber, epoche, bestaetigt_bis }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        step_id = try c.decode(String.self, forKey: .step_id)
        writer = try c.decode(String.self, forKey: .writer)
        writer_epoch = try c.decode(Int64.self, forKey: .writer_epoch)
        sequence = try c.decode(Int64.self, forKey: .sequence)
        author = try c.decode(String.self, forKey: .author)
        predecessors = try c.contains(.predecessors) ? c.decode([String].self, forKey: .predecessors) : []
        evidence = try c.contains(.evidence) ? c.decode([StandEvidence].self, forKey: .evidence) : []
        op = try c.decode(String.self, forKey: .op)
        target_id = try c.decodeIfPresent(String.self, forKey: .target_id)
        block_id = try c.decodeIfPresent(String.self, forKey: .block_id)
        item = try c.decodeIfPresent(StandItem.self, forKey: .item)
        block = try c.decodeIfPresent(StandBlock.self, forKey: .block)
        recommendation = try c.decodeIfPresent(StandRecommendation.self, forKey: .recommendation)
        agenda = try c.decodeIfPresent(StandAgenda.self, forKey: .agenda)
        status = try c.decodeIfPresent(String.self, forKey: .status)
        summary = try c.decodeIfPresent(String.self, forKey: .summary)
        neuer_schreiber = try c.decodeIfPresent(String.self, forKey: .neuer_schreiber)
        epoche = try c.decodeIfPresent(Int64.self, forKey: .epoche)
        bestaetigt_bis = try c.decodeIfPresent(StandWriterLimits.self, forKey: .bestaetigt_bis)
        legacy_v1 = try c.decodeIfPresent(StandLegacyState.self, forKey: .legacy_v1)
    }
    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(step_id, forKey: .step_id)
        try c.encode(writer, forKey: .writer)
        try c.encode(writer_epoch, forKey: .writer_epoch)
        try c.encode(sequence, forKey: .sequence)
        try c.encode(author, forKey: .author)
        try c.encode(predecessors, forKey: .predecessors)
        try c.encode(evidence, forKey: .evidence)
        try c.encode(op, forKey: .op)
        try c.encode(target_id, forKey: .target_id)
        try c.encode(block_id, forKey: .block_id)
        try c.encode(item, forKey: .item)
        try c.encode(block, forKey: .block)
        try c.encode(recommendation, forKey: .recommendation)
        try c.encode(agenda, forKey: .agenda)
        try c.encode(status, forKey: .status)
        try c.encode(summary, forKey: .summary)
        try c.encode(neuer_schreiber, forKey: .neuer_schreiber)
        try c.encode(epoche, forKey: .epoche)
        try c.encode(bestaetigt_bis, forKey: .bestaetigt_bis)
        try c.encode(legacy_v1, forKey: .legacy_v1)
    }
}

public struct StandRejection: Codable, Equatable, Sendable {
    public var schritt_id: String
    public var grund: String
    public init(
        schritt_id: String = "",
        grund: String = ""
    ) {
        self.schritt_id = schritt_id
        self.grund = grund
    }
    private enum CodingKeys: String, CodingKey { case schritt_id, grund }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        schritt_id = try c.decode(String.self, forKey: .schritt_id)
        grund = try c.decode(String.self, forKey: .grund)
    }
    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(schritt_id, forKey: .schritt_id)
        try c.encode(grund, forKey: .grund)
    }
}

public struct StandLegacyEvidence: Codable, Equatable, Sendable {
    public var transcript_version: Int64
    public var segment_id: String
    public var start: Int64
    public var end: Int64
    public var start_seconds_bits: String
    public var end_seconds_bits: String
    public init(
        transcript_version: Int64 = 0,
        segment_id: String = "",
        start: Int64 = 0,
        end: Int64 = 0,
        start_seconds_bits: String = "",
        end_seconds_bits: String = ""
    ) {
        self.transcript_version = transcript_version
        self.segment_id = segment_id
        self.start = start
        self.end = end
        self.start_seconds_bits = start_seconds_bits
        self.end_seconds_bits = end_seconds_bits
    }
    private enum CodingKeys: String, CodingKey { case transcript_version, segment_id, start, end, start_seconds_bits, end_seconds_bits }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        transcript_version = try c.decode(Int64.self, forKey: .transcript_version)
        segment_id = try c.decode(String.self, forKey: .segment_id)
        start = try c.decode(Int64.self, forKey: .start)
        end = try c.decode(Int64.self, forKey: .end)
        start_seconds_bits = try c.decode(String.self, forKey: .start_seconds_bits)
        end_seconds_bits = try c.decode(String.self, forKey: .end_seconds_bits)
    }
    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(transcript_version, forKey: .transcript_version)
        try c.encode(segment_id, forKey: .segment_id)
        try c.encode(start, forKey: .start)
        try c.encode(end, forKey: .end)
        try c.encode(start_seconds_bits, forKey: .start_seconds_bits)
        try c.encode(end_seconds_bits, forKey: .end_seconds_bits)
    }
}

public struct StandLegacyItem: Codable, Equatable, Sendable {
    public var id: String
    public var kind: String
    public var text: String
    public var owner: String?
    public var due: String?
    public var status: String
    public var evidence: [StandLegacyEvidence]
    public var answer_evidence: [StandLegacyEvidence]
    public init(
        id: String = "",
        kind: String = "",
        text: String = "",
        owner: String? = nil,
        due: String? = nil,
        status: String = "",
        evidence: [StandLegacyEvidence] = [],
        answer_evidence: [StandLegacyEvidence] = []
    ) {
        self.id = id
        self.kind = kind
        self.text = text
        self.owner = owner
        self.due = due
        self.status = status
        self.evidence = evidence
        self.answer_evidence = answer_evidence
    }
    private enum CodingKeys: String, CodingKey { case id, kind, text, owner, due, status, evidence, answer_evidence }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        kind = try c.decode(String.self, forKey: .kind)
        text = try c.decode(String.self, forKey: .text)
        owner = try c.decodeIfPresent(String.self, forKey: .owner)
        due = try c.decodeIfPresent(String.self, forKey: .due)
        status = try c.decode(String.self, forKey: .status)
        evidence = try c.decode([StandLegacyEvidence].self, forKey: .evidence)
        answer_evidence = try c.decode([StandLegacyEvidence].self, forKey: .answer_evidence)
    }
    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(kind, forKey: .kind)
        try c.encode(text, forKey: .text)
        try c.encode(owner, forKey: .owner)
        try c.encode(due, forKey: .due)
        try c.encode(status, forKey: .status)
        try c.encode(evidence, forKey: .evidence)
        try c.encode(answer_evidence, forKey: .answer_evidence)
    }
}

public struct StandLegacyState: Codable, Equatable, Sendable {
    public var summary: String
    public var items: [StandLegacyItem]
    public var transcript_version: Int64
    public var processed_through: Int64
    public var tick: Int64
    public var rejected: Int64
    public var processed_through_seconds_bits: String
    public init(
        summary: String = "",
        items: [StandLegacyItem] = [],
        transcript_version: Int64 = 0,
        processed_through: Int64 = 0,
        tick: Int64 = 0,
        rejected: Int64 = 0,
        processed_through_seconds_bits: String = ""
    ) {
        self.summary = summary
        self.items = items
        self.transcript_version = transcript_version
        self.processed_through = processed_through
        self.tick = tick
        self.rejected = rejected
        self.processed_through_seconds_bits = processed_through_seconds_bits
    }
    private enum CodingKeys: String, CodingKey { case summary, items, transcript_version, processed_through, tick, rejected, processed_through_seconds_bits }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        summary = try c.decode(String.self, forKey: .summary)
        items = try c.decode([StandLegacyItem].self, forKey: .items)
        transcript_version = try c.decode(Int64.self, forKey: .transcript_version)
        processed_through = try c.decode(Int64.self, forKey: .processed_through)
        tick = try c.decode(Int64.self, forKey: .tick)
        rejected = try c.decode(Int64.self, forKey: .rejected)
        processed_through_seconds_bits = try c.decode(String.self, forKey: .processed_through_seconds_bits)
    }
    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(summary, forKey: .summary)
        try c.encode(items, forKey: .items)
        try c.encode(transcript_version, forKey: .transcript_version)
        try c.encode(processed_through, forKey: .processed_through)
        try c.encode(tick, forKey: .tick)
        try c.encode(rejected, forKey: .rejected)
        try c.encode(processed_through_seconds_bits, forKey: .processed_through_seconds_bits)
    }
}


// String-keyed dictionaries normalize Unicode equality. Writer IDs must retain
// byte identity, including distinct NFC/NFD keys in an acknowledgement map.
struct StandMapKey: CodingKey {
    var stringValue: String
    var intValue: Int? { nil }
    init(stringValue: String) { self.stringValue = stringValue }
    init?(intValue: Int) { return nil }
}

public struct StandWriterLimits: Codable, Equatable, Sendable {
    var values: [Data: Int64]
    public init(_ values: [String: Int64] = [:]) {
        self.values = Dictionary(uniqueKeysWithValues: values.map { (Data($0.key.utf8), $0.value) })
    }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: StandMapKey.self)
        values = [:]
        for key in c.allKeys { values[Data(key.stringValue.utf8)] = try c.decode(Int64.self, forKey: key) }
    }
    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: StandMapKey.self)
        for (writer, number) in values {
            try c.encode(number, forKey: StandMapKey(stringValue: String(decoding: writer, as: UTF8.self)))
        }
    }
    func limit(_ writer: String) -> Int64 { values[Data(writer.utf8)] ?? 0 }
}
