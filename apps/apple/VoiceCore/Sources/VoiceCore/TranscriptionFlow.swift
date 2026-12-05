import Foundation

/// Die Erkennung bleibt austauschbar; FIFO, Sprachwahl und native Abbrüche gehören dem Adapter.
@MainActor
public protocol LivePCMRecognizer: AnyObject {
    var onRefined: ((LiveRefinementRange, [LiveSegment]) -> Void)? { get set }
    func enqueue(_ chunk: LiveChunk)
    func stop() async
}

@MainActor
public protocol TranscriptionSliceRecognizer {
    associatedtype Result
    func recognize(offset: Double, end: Double) async throws -> Result
}

/// Adapter für den vorhandenen Dateierkenner samt dessen Laufzeit-Metadaten.
@MainActor
public struct ClosureSliceRecognizer<Result>: TranscriptionSliceRecognizer {
    private let operation: (Double, Double) async throws -> Result
    public init(_ operation: @escaping (Double, Double) async throws -> Result) {
        self.operation = operation
    }
    public func recognize(offset: Double, end: Double) async throws -> Result {
        try await operation(offset, end)
    }
}

/// Gemeinsame Steuerung für Diktat und Besprechung. Segmente bleiben im Sitzungsmodell,
/// der dauerhafte Endlauf bestätigt seinen Fortschritt erst nach dem Archiv-Checkpoint.
@MainActor
public final class TranscriptionFlow {
    private let recognizer: any LivePCMRecognizer
    public init(recognizer: any LivePCMRecognizer) { self.recognizer = recognizer }

    public var onRefined: ((LiveRefinementRange, [LiveSegment]) -> Void)? {
        get { recognizer.onRefined }
        set { recognizer.onRefined = newValue }
    }

    public func enqueue(_ chunk: LiveChunk) { recognizer.enqueue(chunk) }

    public func collect(_ finals: [LiveSegment], into segments: inout [LiveSegment]) {
        segments += finals
        segments.sort { $0.start == $1.start ? $0.id < $1.id : $0.start < $1.start }
    }

    public func refine(_ range: LiveRefinementRange, lines: [LiveSegment],
                       live: inout LiveState, segments: inout [LiveSegment]) {
        live.replaceRefined(segments: &segments, from: range.start, to: range.end, lines: lines)
    }

    public func refine(_ range: LiveRefinementRange, lines: [LiveSegment],
                       live: inout LiveStandV2, segments: inout [LiveSegment]) {
        live.replaceRefined(segments: &segments, from: range.start, to: range.end, lines: lines)
    }

    public func stop() async { await recognizer.stop() }

    public static func transcribeRemaining<R: TranscriptionSliceRecognizer>(
        offset initialOffset: Double, duration: Double, recognizer: R,
        adopt: @MainActor (R.Result, Double, Double) async throws -> Double
    ) async throws {
        var offset = initialOffset
        while offset < duration {
            try Task.checkCancellation()
            let end = min(offset + 30, duration)
            let result = try await recognizer.recognize(offset: offset, end: end)
            try Task.checkCancellation()
            offset = try await adopt(result, offset, end)
        }
    }
}
