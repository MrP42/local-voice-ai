import Foundation

/// Reserviertes Originalkontingent und Platz für Kopie, atomare Metadaten und Abschluss.
/// Die Prüfung erfolgt vor jedem PCM-Schreiben; sie setzt keine zeitliche Diktatgrenze.
public struct RecordingStorageBudget: Codable, Equatable, Sendable {
    public let originalBytes: Int64
    public static let headerBytes: Int64 = 64 * 1024
    public static let safetyBytes: Int64 = 64 * 1024 * 1024

    public func allows(audioBytes: Int64, nextBytes: Int64, freeBytes: Int64, metadataBytes: Int64 = 0) -> Bool {
        guard audioBytes >= 0, nextBytes >= 0, metadataBytes >= 0,
              originalBytes >= Self.headerBytes,
              audioBytes <= originalBytes - Self.headerBytes,
              nextBytes <= originalBytes - Self.headerBytes - audioBytes else { return false }
        // Freier Platz enthält die laufende Datei bereits nicht mehr. Die Archivkopie
        // und drei Metadatenstände (Sitzung, atomarer Ersatz, Archiv) bleiben verfügbar.
        let (metadata, overflow) = metadataBytes.multipliedReportingOverflow(by: 3)
        guard !overflow, freeBytes >= Self.safetyBytes,
              metadata <= freeBytes - Self.safetyBytes else { return false }
        let remaining = freeBytes - Self.safetyBytes - metadata
        return nextBytes <= remaining && originalBytes <= remaining - nextBytes
    }
}

/// Art einer gesprochenen Erfassung. Fehlende Werte in Altarchiven werden beim Lesen abgeleitet.
public enum MeetingKind: String, Codable, Equatable, Sendable {
    case dictation, meeting, imported
}

extension ConsentRecord {
    /// Selbsterklärung für die eigene Stimme; kein Nachweis für andere Personen und keine KI-Freigabe.
    public static func ownVoice(confirmedAt: Date = Date(), controller: String = "Aufnehmende Person",
                                retentionDays: Int = 90) -> Self {
        Self(confirmedAt: confirmedAt, channel: .app, reason: .ownVoice,
             scopes: [.recording, .transcription], purpose: "Diktat der eigenen Stimme",
             controller: controller, retentionDays: retentionDays)
    }
}

extension ConsentLog {
    /// Auch nach dem Hinzukommen einer Person bleibt die ursprüngliche Diktatstrecke unbegrenzt.
    public var captureDurationLimit: Double? {
        records.first?.reason == .ownVoice ? nil : 2 * 60 * 60 - 0.5
    }

    public var recordingKind: MeetingKind {
        records.first?.reason == .ownVoice && records.count == 1 ? .dictation : .meeting
    }

    /// Dateiimporte behalten ihre Größenbeschränkung. Eigene Live-Aufnahmen sind
    /// nur durch das gemeinsame Speicherbudget und den freien Datenträger begrenzt.
    public func allowsOriginalSize(_ bytes: Int64) -> Bool {
        bytes > 0 && (records.first?.reason == .ownVoice || bytes <= Int64(2) << 30)
    }
}

/// Rein testbare Schranke. Der Recorder muss vor `requestJoin` synchron gesperrt sein;
/// `confirmJoin` wird erst nach dauerhaftem Speichern wirksam im Recorder.
public struct RecordingConsentGate: Sendable {
    public private(set) var log: ConsentLog
    public private(set) var pendingJoinOffset: Double?
    public var canRecord: Bool { log.canRecord && pendingJoinOffset == nil }
    public var kind: MeetingKind { log.recordingKind }

    public init(start: ConsentRecord) throws {
        guard start.audioOffset == 0 else { throw ConsentLog.ConsentError.notStart }
        var log = ConsentLog()
        try log.append(start)
        self.log = log
    }

    public mutating func requestJoin(at offset: Double) throws {
        guard offset.isFinite, offset >= (log.records.last?.audioOffset ?? 0),
              pendingJoinOffset == nil || pendingJoinOffset == offset else { throw ConsentLog.ConsentError.outOfOrder }
        pendingJoinOffset = offset
    }

    public mutating func confirmJoin(_ record: ConsentRecord) throws {
        guard let offset = pendingJoinOffset, record.reason == .personJoined,
              record.audioOffset == offset else { throw ConsentLog.ConsentError.outOfOrder }
        try log.append(record)
        pendingJoinOffset = nil
    }

    /// Liefert die geöffnete Schranke erst nach erfolgreicher dauerhafter Sicherung.
    /// Während `persist` wartet oder wirft, bleibt der aufrufende Recorder gesperrt.
    public func confirmingJoin(_ record: ConsentRecord, isolation: isolated (any Actor)? = #isolation,
                               persist: (Self) async throws -> Void) async throws -> Self {
        var candidate = self
        try candidate.confirmJoin(record)
        try await persist(candidate)
        return candidate
    }
}
