import Foundation

public enum AudioCaptureOwner: Sendable, Equatable {
    case liveMeeting, dictation, voiceNote, assistant, bookTalk
}

public enum AudioSessionBlockReason: Error, LocalizedError, Sendable, Equatable {
    case captureInUse(AudioCaptureOwner)
    case expiredLease

    public var errorDescription: String? {
        switch self {
        case .captureInUse(.liveMeeting): "Eine Besprechung läuft. Weitere Aufnahmen sind erst nach ihrem Ende möglich."
        case .captureInUse(.dictation): "Ein Diktat läuft. Bitte zuerst beenden."
        case .captureInUse(.voiceNote): "Eine Sprachnotiz wird aufgenommen. Bitte zuerst beenden."
        case .captureInUse(.assistant), .captureInUse(.bookTalk): "Ein Gespräch nutzt das Mikrofon. Bitte zuerst beenden."
        case .expiredLease: "Diese Aufnahme besitzt das Mikrofon nicht mehr."
        }
    }
}

/// Held from before the first suspension through the entire capture teardown.
/// A stale completion may neither release nor reconfigure a newer owner's session.
@MainActor
public final class AudioSessionOwnership {
    public struct Lease: Sendable, Equatable {
        fileprivate let id = UUID()
        public let owner: AudioCaptureOwner
    }

    private var lease: Lease?
    public init() {}
    public var blockReason: AudioSessionBlockReason? { lease.map { .captureInUse($0.owner) } }
    public var preservesRecordingSession: Bool { lease != nil }

    public func acquire(_ owner: AudioCaptureOwner) throws -> Lease {
        if let blockReason { throw blockReason }
        let next = Lease(owner: owner)
        lease = next
        return next
    }

    public func require(_ candidate: Lease?) throws {
        guard let candidate, lease == candidate else { throw AudioSessionBlockReason.expiredLease }
    }

    public func release(_ candidate: Lease?) {
        guard let candidate, lease == candidate else { return }
        lease = nil
    }
}

/// Duration-only updates use monotonic time: scene activation can call repeatedly.
/// Coalesce suppressed values; flush the latest valid duration when recording finishes.
public struct LiveDurationThrottle: Sendable {
    private var lastEmission: TimeInterval?
    private var latestSeconds = 0
    public private(set) var seconds = 0
    public init() {}

    public mutating func update(_ duration: Double, now: TimeInterval) -> Int? {
        guard duration.isFinite, duration >= 0, duration < Double(Int.max), now.isFinite else { return nil }
        let next = Int(duration.rounded(.down))
        latestSeconds = next
        guard next != seconds, lastEmission.map({ now - $0 >= 1 }) ?? true else { return nil }
        seconds = next
        lastEmission = now
        return next
    }

    public mutating func flush() -> Int {
        seconds = latestSeconds
        return seconds
    }
}
