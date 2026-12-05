import Foundation

/// Gemeinsame Entscheidungen vor PCM-Schreiben und beim Aufnahmeabschluss.
/// Der Lock umfasst Schreiber und Weitergabe an die Erkennung; `requestJoin` wartet
/// deshalb einen laufenden Puffer ab und sperrt jeden folgenden vor der Rückkehr.
public final class RecordingFlow: @unchecked Sendable {
    public enum PCMResult: Equatable { case written, blocked, storageLimit }
    private let lock = NSLock()
    private var gateValue: RecordingConsentGate
    private var paused = false
    private var limited = false
    private var completed = false
    @MainActor private var savingConsent = false

    public init(start: ConsentRecord) throws { gateValue = try RecordingConsentGate(start: start) }
    public var gate: RecordingConsentGate { lock.withLock { gateValue } }
    public var storageLimited: Bool { lock.withLock { limited } }

    public func requestJoin(at offset: Double) throws {
        try lock.withLock {
            paused = true
            try gateValue.requestJoin(at: offset)
        }
    }

    public func requestScopeChange(aiAnalysis: Bool, at offset: Double) throws {
        try lock.withLock {
            try gateValue.requestScopeChange(aiAnalysis: aiAnalysis, at: offset)
            paused = true
        }
    }

    @MainActor
    public func cancelScopeChange() {
        guard !savingConsent else { return }
        lock.withLock { gateValue.cancelScopeChange() }
        // Fortsetzen bleibt eine Entscheidung des Modells (vorher ggf. manuell pausiert).
    }

    public func resume() {
        lock.withLock { if gateValue.canRecord && !limited && !completed { paused = false } }
    }

    /// Abhängigkeiten laufen synchron unter derselben Schranke wie `requestJoin`.
    /// Erkennung und Chunker erhalten ausschließlich erfolgreich geschriebenes PCM.
    public func processPCM(allowed: () -> Bool, write: () throws -> Void,
                           transcribe: () -> Void) rethrows -> PCMResult {
        try lock.withLock {
            guard !paused, !limited, !completed, gateValue.canRecord else { return .blocked }
            guard allowed() else { limited = true; return .storageLimit }
            try write()
            transcribe()
            return .written
        }
    }

    public func storageLimitReached() { lock.withLock { limited = true } }

    /// Nachweis bleibt während der Sicherung gesperrt. Beide Ausgänge bedienen einen
    /// inzwischen vorgemerkten Speicherstopp, erst nach Wiederherstellung des Modells.
    @MainActor
    public func confirmJoin(_ record: ConsentRecord,
                            persist: (RecordingConsentGate) async throws -> Void,
                            settled: (RecordingConsentGate, Error?) async -> Void,
                            stop: () async -> Void) async {
        guard !savingConsent else { return }
        savingConsent = true
        var failure: Error?
        do {
            let candidate = try await gate.confirmingJoin(record, persist: persist)
            lock.withLock { gateValue = candidate }
        } catch { failure = error }
        savingConsent = false
        await settled(gate, failure)
        await stopForStorageLimit(stop)
    }

    /// Gleiche dauerhafte Schranke wie beim Hinzukommen, mit eigenem Anlass.
    /// Auch ein KI-Widerruf lässt PCM erst nach gesichertem Nachweis wieder zu.
    @MainActor
    public func confirmScopeChange(_ record: ConsentRecord,
                                   persist: (RecordingConsentGate) async throws -> Void,
                                   settled: (RecordingConsentGate, Error?) async -> Void,
                                   stop: () async -> Void) async {
        guard !savingConsent else { return }
        savingConsent = true
        var failure: Error?
        do {
            let candidate = try await gate.confirmingScopeChange(record, persist: persist)
            lock.withLock { gateValue = candidate }
        } catch { failure = error }
        savingConsent = false
        await settled(gate, failure)
        await stopForStorageLimit(stop)
    }

    @MainActor
    public func stopForStorageLimit(_ stop: () async -> Void) async {
        guard storageLimited, !savingConsent else { return }
        await stop()
    }

    /// Einmaliger Abschluss: Audio/Erkennung finalisieren, ausstehende Transkription
    /// beenden, dann übernehmen. Die Übernahme verantwortet die dauerhafte Reservierung.
    @MainActor
    public func complete(finalize: () async -> Void, transcribe: () async -> Void,
                         adopt: () async -> Void) async {
        let shouldComplete = lock.withLock {
            guard !completed else { return false }
            completed = true; paused = true
            return true
        }
        guard shouldComplete else { return }
        await finalize()
        await transcribe()
        await adopt()
    }
}
