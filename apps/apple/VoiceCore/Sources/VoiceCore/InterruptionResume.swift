import Foundation

/// Fortsetzen nach einer Audio-Unterbrechung (Navi-Ansage, Siri, Anruf), lva#1012.
///
/// Navi-Apps wie Google Maps aktivieren ihre Sitzung mit `.interruptSpokenAudioAndMixWithOthers`: Gesprochenes Audio
/// (Modus `.spokenAudio`) wird dann angehalten statt geduckt. Nach der Ansage soll die Wiedergabe sofort von selbst
/// weiterlaufen. Die Entscheidung steht hier ohne AVFoundation, damit sie unter Linux und macOS testbar ist.
public struct InterruptionResume: Equatable, Sendable {
    /// Ohne `.shouldResume` nur so kurze Unterbrechungen fortsetzen: Manche Navi-Apps deaktivieren ihre Sitzung ohne
    /// `notifyOthersOnDeactivation`, eine Ansage dauert aber nur wenige Sekunden. Länger heißt: etwas anderes hat
    /// übernommen, dann nicht ungefragt losspielen.
    public static let shortLimit: TimeInterval = 20

    /// Beginn einer Unterbrechung, während die eigene Wiedergabe lief.
    public private(set) var since: Date?

    public init() {}

    public var pending: Bool { since != nil }

    /// Beginn: nur merken, wenn wirklich etwas lief und das System nicht bloß die angehaltene App meldet.
    public mutating func began(at now: Date, wasPlaying: Bool, appWasSuspended: Bool) {
        guard wasPlaying, !appWasSuspended else { return }
        since = now
    }

    /// Eigene Bedienung (Weiter, Pause, Stopp, Buchwechsel) hebt das Fortsetzen auf.
    public mutating func userActed() { since = nil }

    /// Ende: `true`, wenn jetzt fortgesetzt werden soll. Verbraucht die Merkmarke in jedem Fall.
    public mutating func ended(at now: Date, shouldResume: Bool) -> Bool {
        guard let start = since else { return false }
        since = nil
        if shouldResume { return true }
        let took = now.timeIntervalSince(start)
        return took >= 0 && took <= Self.shortLimit
    }
}
