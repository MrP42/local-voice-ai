import Foundation

/// Fortsetzen nach einer Audio-Unterbrechung (Navi-Ansage, Siri, Anruf), lva#1012.
///
/// Navi-Apps wie Google Maps aktivieren ihre Sitzung mit `.interruptSpokenAudioAndMixWithOthers`: Gesprochenes Audio
/// (Modus `.spokenAudio`) wird dann angehalten statt geduckt. Nach der Ansage soll die Wiedergabe sofort von selbst
/// weiterlaufen, aber nur mit `.shouldResume` (Apple-Vorgabe für Medien-Apps; Codex-Entscheid r1013): Die Dauer
/// unterscheidet eine Ansage nicht von einem bewussten Wechsel zu einer anderen Audio-App.
/// Die Entscheidung steht hier ohne AVFoundation, damit sie unter Linux und macOS testbar ist.
public struct InterruptionResume: Equatable, Sendable {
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

    /// Kopfhörer oder anderes Ausgabegerät weg: nie danach über den Lautsprecher weiterspielen.
    public mutating func routeLost() { since = nil }

    /// Ende: `true`, wenn jetzt fortgesetzt werden soll. Verbraucht die Merkmarke in jedem Fall.
    public mutating func ended(shouldResume: Bool) -> Bool {
        guard since != nil else { return false }
        since = nil
        return shouldResume
    }
}
