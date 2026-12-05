import Foundation

/// Inhaltsfreier Schutzstand aus dem Speicher, je Gegenstand und Aufruf.
/// Zeiten sind ganzzahlige Millisekunden, Intervalle halboffen [start, end).
public struct ModelProtection: Codable, Equatable, Sendable {
    public struct Interval: Codable, Equatable, Sendable {
        public var start: UInt64; public var end: UInt64
        public init(start: UInt64, end: UInt64) { self.start = start; self.end = end }
    }
    public struct ConsentInterval: Codable, Equatable, Sendable {
        public var start: UInt64; public var end: UInt64; public var purpose: String
        public init(start: UInt64, end: UInt64, purpose: String) { self.start = start; self.end = end; self.purpose = purpose }
    }
    public struct Consent: Codable, Equatable, Sendable {
        public var purpose: String; public var target: String; public var fingerprint: String; public var data_scope: String
        public init(purpose: String, target: String, fingerprint: String, dataScope: String) {
            self.purpose = purpose; self.target = target; self.fingerprint = fingerprint; self.data_scope = dataScope
        }
    }
    public struct Target: Codable, Equatable, Sendable {
        public var id: String; public var fingerprint: String; public var kind: String
        public var rank: Int64; public var available: Bool
        public init(id: String, fingerprint: String, kind: String, rank: Int64 = 0, available: Bool = true) {
            self.id = id; self.fingerprint = fingerprint; self.kind = kind; self.rank = rank; self.available = available
        }
    }
    public var purpose: String?
    public var classes: [String]
    public var requires_consent: Bool
    public var pieces: [Interval]
    public var intervals: [ConsentInterval]
    public var revoked: Bool?
    public var deleted: Bool?
    public var epoch: UInt64?
    public var current_epoch: UInt64?
    public var online: Bool?
    public var external_allowed: Bool?
    public var consent: Consent?
    public var data_scope: String?

    public init(purpose: String?, classes: [String], requiresConsent: Bool, pieces: [Interval], intervals: [ConsentInterval],
                revoked: Bool? = nil, deleted: Bool? = nil, epoch: UInt64? = nil, currentEpoch: UInt64? = nil,
                online: Bool? = nil, externalAllowed: Bool? = nil, consent: Consent? = nil, dataScope: String? = nil) {
        self.purpose = purpose; self.classes = classes; self.requires_consent = requiresConsent
        self.pieces = pieces; self.intervals = intervals; self.revoked = revoked; self.deleted = deleted
        self.epoch = epoch; self.current_epoch = currentEpoch; self.online = online; self.external_allowed = externalAllowed
        self.consent = consent; self.data_scope = dataScope
    }

    public var highestClass: ModelDataClass? {
        guard !classes.isEmpty else { return nil }
        let known = classes.compactMap(ModelDataClass.init(rawValue:))
        guard known.count == classes.count else { return nil }
        return known.max { $0.rank < $1.rank }
    }
    public var syncParticipation: String {
        guard let highestClass else { return "hold" }
        return highestClass.rank <= ModelDataClass.intern.rank ? "sync" : "local"
    }
    private func intervalsPermit(_ purpose: String) -> Bool {
        guard requires_consent else { return true }
        guard !pieces.isEmpty else { return false }
        let ordered = intervals.filter { $0.purpose == purpose && $0.start < $0.end }.sorted { $0.start < $1.start }
        return pieces.allSatisfy { piece in
            guard piece.start < piece.end else { return false }
            var end = piece.start
            for interval in ordered {
                if interval.start > end { break }
                end = max(end, interval.end)
                if end >= piece.end { return true }
            }
            return false
        }
    }
    public func decision(for target: Target) -> String {
        guard let purpose, !purpose.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return "purpose" }
        guard deleted == false else { return deleted == true ? "deleted" : "unknown_state" }
        guard let epoch, let current_epoch else { return "unknown_state" }
        guard epoch == current_epoch else { return "stale_epoch" }
        guard let highestClass else { return "unknown_class" }
        guard intervalsPermit(purpose) else { return "consent_interval" }
        guard target.available, !target.id.isEmpty, !target.fingerprint.isEmpty else { return "unavailable" }
        if target.kind == "local" { return "allowed" }
        guard ["cloud", "relay"].contains(target.kind) else { return "unknown_target" }
        guard revoked == false else { return revoked == true ? "revoked" : "unknown_state" }
        guard highestClass.rank <= ModelDataClass.intern.rank else { return "data_class" }
        guard external_allowed == true else { return "policy" }
        guard online == true else { return "offline" }
        guard let consent, consent.purpose == purpose, consent.target == target.id,
              consent.fingerprint == target.fingerprint, let data_scope, !data_scope.isEmpty,
              consent.data_scope == data_scope else { return "consent_scope" }
        return "allowed"
    }
    /// Vor dem Ranking filtern, auch ein Relay verlässt das Gerät.
    public func select(from configuredTargets: [Target]) -> Target? {
        configuredTargets.filter { decision(for: $0) == "allowed" }.sorted {
            $0.rank == $1.rank ? $0.id < $1.id : $0.rank > $1.rank
        }.first
    }
}
