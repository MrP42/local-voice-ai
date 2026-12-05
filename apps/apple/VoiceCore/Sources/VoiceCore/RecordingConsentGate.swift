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

/// Laufende Pipeline bleibt reproduzierbar. Globale Defaults dürfen für spätere
/// Aufnahmen geändert werden, die aktive Sitzung übernimmt diese Änderungen nicht.
public enum LiveRecordingSetting: CaseIterable, Sendable {
    case recognitionLanguage, recognitionModel, glossary, microphoneProcessing, consentTerms
    case aiAnalysis, appearance, playback, futureMeetings
    public enum Access: Equatable, Sendable { case editable, locked, requiresConsent }
    public func access(duringRecording: Bool) -> Access {
        guard duringRecording else { return .editable }
        switch self {
        case .recognitionLanguage, .recognitionModel, .glossary, .microphoneProcessing, .consentTerms:
            return .locked
        case .aiAnalysis: return .requiresConsent
        case .appearance, .playback, .futureMeetings: return .editable
        }
    }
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
    public private(set) var pendingConsentOffset: Double?
    public private(set) var pendingConsentReason: ConsentRecord.Reason?
    public var pendingJoinOffset: Double? { pendingConsentReason == .personJoined ? pendingConsentOffset : nil }
    public var canRecord: Bool { log.canRecord && pendingConsentOffset == nil }
    public var kind: MeetingKind { log.recordingKind }

    public init(start: ConsentRecord) throws {
        guard start.audioOffset == 0 else { throw ConsentLog.ConsentError.notStart }
        var log = ConsentLog()
        try log.append(start)
        self.log = log
    }

    public mutating func requestJoin(at offset: Double) throws {
        try request(.personJoined, at: offset)
    }

    private mutating func request(_ reason: ConsentRecord.Reason, at offset: Double) throws {
        guard offset.isFinite, offset >= (log.records.last?.audioOffset ?? 0),
              pendingConsentOffset == nil || (pendingConsentOffset == offset && pendingConsentReason == reason)
        else { throw ConsentLog.ConsentError.outOfOrder }
        pendingConsentOffset = offset
        pendingConsentReason = reason
    }

    public mutating func confirmJoin(_ record: ConsentRecord) throws {
        guard record.reason == .personJoined else { throw ConsentLog.ConsentError.outOfOrder }
        try confirm(record)
    }

    public mutating func requestScopeChange(aiAnalysis: Bool, at offset: Double) throws {
        guard kind == .meeting, log.allows(.aiAnalysis) != aiAnalysis else { throw ConsentLog.ConsentError.incomplete }
        try request(aiAnalysis ? .aiAnalysisGranted : .aiAnalysisRevoked, at: offset)
    }

    public mutating func confirmScopeChange(_ record: ConsentRecord) throws {
        guard record.reason == .aiAnalysisGranted || record.reason == .aiAnalysisRevoked
        else { throw ConsentLog.ConsentError.outOfOrder }
        try confirm(record)
    }

    private mutating func confirm(_ record: ConsentRecord) throws {
        guard let offset = pendingConsentOffset, record.reason == pendingConsentReason,
              record.audioOffset == offset else { throw ConsentLog.ConsentError.outOfOrder }
        try log.append(record)
        pendingConsentOffset = nil
        pendingConsentReason = nil
    }

    /// Nur Umfangsänderungen sind abbrechbar. „Person kommt“ bleibt gesperrt.
    public mutating func cancelScopeChange() {
        guard pendingConsentReason == .aiAnalysisGranted || pendingConsentReason == .aiAnalysisRevoked else { return }
        pendingConsentOffset = nil
        pendingConsentReason = nil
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

    public func confirmingScopeChange(_ record: ConsentRecord, isolation: isolated (any Actor)? = #isolation,
                                     persist: (Self) async throws -> Void) async throws -> Self {
        var candidate = self
        try candidate.confirmScopeChange(record)
        try await persist(candidate)
        return candidate
    }
}
