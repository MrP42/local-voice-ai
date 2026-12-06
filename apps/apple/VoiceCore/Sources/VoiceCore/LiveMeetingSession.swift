import Foundation
import Darwin

public struct LiveMarker: Codable, Equatable, Sendable, Identifiable {
    public var id: UUID
    public var at: Double
    public var text: String
    public var evidence: [StandEvidence]
}

/// MainActor-owned checkpoint protection shared by consent saves and revocations.
/// A provisional consent log may only be written by its explicit transaction.
/// Release only AFTER restoring the authoritative consent log on either outcome.
public struct LiveConsentCheckpoint: Sendable {
    private var savingConsent = false
    private var deferredCheckpoint = false
    public init() {}

    public mutating func beginConsent() { savingConsent = true }

    public mutating func requestCheckpoint() -> Bool {
        guard !savingConsent else { deferredCheckpoint = true; return false }
        return true
    }

    /// Returns whether a checkpoint was deferred and must now be taken afresh.
    public mutating func endConsent() -> Bool {
        savingConsent = false
        defer { deferredCheckpoint = false }
        return deferredCheckpoint
    }
}

/// Serial durable session writes, shared with the MainActor model and exercised
/// by VoiceCore tests. A writer belongs to one recording session.
public actor SessionWriter {
    private var written = 0
    public init() {}

    public func write(_ s: LiveMeetingSession, revision: Int, to url: URL,
                      prepare: @Sendable (Int64) throws -> Void = { _ in }) throws {
        try Task.checkCancellation()
        guard revision > written else { return }
        let data = try JSONEncoder().encode(s.localCalendarSafeSnapshot())
        try prepare(Int64(data.count))
        try Task.checkCancellation()
        let dir = url.deletingLastPathComponent()
        let tmp = dir.appendingPathComponent(".sitzung-\(revision).tmp")
        defer { try? FileManager.default.removeItem(at: tmp) }
        try data.write(to: tmp, options: [.completeFileProtectionUntilFirstUserAuthentication])
        try Self.fullSync(tmp)
        try Task.checkCancellation()
        guard rename(tmp.path, url.path) == 0 else { throw POSIXError(.init(rawValue: errno) ?? .EIO) }
        // After rename, finish the durable commit even if cancellation arrives.
        try Self.fullSync(dir)
        written = revision
    }

    private static func fullSync(_ url: URL) throws {
        let fd = open(url.path, O_RDONLY)
        guard fd >= 0 else { throw POSIXError(.init(rawValue: errno) ?? .EIO) }
        defer { close(fd) }
        guard fcntl(fd, F_FULLFSYNC) == 0 || fsync(fd) == 0 else { throw POSIXError(.init(rawValue: errno) ?? .EIO) }
    }
}

/// Disk boundary shared by the MainActor model, the writer actor and recovery.
/// Keeps the existing session keys; only the nested stand changes its schema.
public struct LiveMeetingSession: Codable, Sendable {
    public var id: UUID
    public var title: String
    public var startedAt: Date
    public var consent: ConsentLog
    public var live: LiveStandV2
    public var segments: [LiveSegment]
    public var notes: String
    public var seconds: Double
    public var breaks: [Double]?
    public var deferredRefinement: [LiveRefinementRange]?
    public var participantNames: [String]?
    public var kind: MeetingKind?
    public var markers: [LiveMarker] = []
    public var isPaused = false
    public var calendarOrigin: CalendarLocalOrigin?
    /// Records removal of calendar-influenced stand, including new takeovers.
    /// Confirmed conversation values can still be present; old markers survive.
    public var calendarDerivedFieldsRemoved: Bool?

    public init(id: UUID, title: String, startedAt: Date, consent: ConsentLog, live: LiveStandV2,
                segments: [LiveSegment], notes: String, seconds: Double) {
        self.id = id; self.title = title; self.startedAt = startedAt; self.consent = consent
        self.live = live; self.segments = segments; self.notes = notes; self.seconds = seconds
    }

    public var isEmpty: Bool {
        segments.isEmpty && notes.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && markers.isEmpty && live.summary.isEmpty && live.blocks.isEmpty
            && live.agenda.isEmpty && live.recommendations.isEmpty
            && (live.legacy_v1?.summary.isEmpty ?? true) && (live.legacy_v1?.items.isEmpty ?? true)
    }

    @discardableResult
    public mutating func setMarker(at: Double, text: String = "") -> LiveMarker? {
        guard at.isFinite, at >= 0, at <= seconds else { return nil }
        let evidence = segments.filter { $0.isFinal && $0.start <= at && $0.end >= at }.compactMap { segment -> StandEvidence? in
            guard let start = try? StandMigration.milliseconds(segment.start),
                  let end = try? StandMigration.milliseconds(segment.end), end >= start else { return nil }
            return StandEvidence(transcript_version: live.transcript_version, segment_id: segment.id, start: start, end: end)
        }
        let marker = LiveMarker(id: UUID(), at: at, text: text, evidence: evidence)
        markers.append(marker)
        return marker
    }

    public mutating func pause(at: Double) {
        guard at.isFinite, at >= 0 else { return }
        isPaused = true
        if breaks?.last != at { breaks = (breaks ?? []) + [at] }
    }

    private enum CodingKeys: String, CodingKey {
        case id, title, startedAt, consent, live, segments, notes, seconds, breaks
        case deferredRefinement, participantNames, kind, markers, isPaused, calendarOrigin, calendarDerivedFieldsRemoved
    }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(UUID.self, forKey: .id)
        title = try c.decode(String.self, forKey: .title)
        startedAt = try c.decode(Date.self, forKey: .startedAt)
        consent = try c.decode(ConsentLog.self, forKey: .consent)
        if c.contains(.live), try !c.decodeNil(forKey: .live) {
            live = try StandMigration.decode(from: c.superDecoder(forKey: .live))
        } else { live = LiveStandV2() }
        segments = try c.decode([LiveSegment].self, forKey: .segments)
        notes = try c.decode(String.self, forKey: .notes)
        seconds = try c.decode(Double.self, forKey: .seconds)
        breaks = try c.decodeIfPresent([Double].self, forKey: .breaks)
        deferredRefinement = try c.decodeIfPresent([LiveRefinementRange].self, forKey: .deferredRefinement)
        participantNames = try c.decodeIfPresent([String].self, forKey: .participantNames)
        kind = try c.decodeIfPresent(MeetingKind.self, forKey: .kind)
        markers = try c.decodeIfPresent([LiveMarker].self, forKey: .markers) ?? []
        isPaused = try c.decodeIfPresent(Bool.self, forKey: .isPaused) ?? true
        calendarOrigin = try c.decodeIfPresent(CalendarLocalOrigin.self, forKey: .calendarOrigin)
        calendarDerivedFieldsRemoved = try c.decodeIfPresent(Bool.self, forKey: .calendarDerivedFieldsRemoved)
    }
}
