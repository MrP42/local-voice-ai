import Foundation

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
    public func allowsOriginalSize(_ bytes: Int) -> Bool {
        bytes > 0 && (records.first?.reason == .ownVoice || bytes <= 2 * 1024 * 1024 * 1024)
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
}
