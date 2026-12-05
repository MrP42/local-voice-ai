import Foundation

/// Hörbuch im Hintergrund laden (Epic #210, P8 Paket 3): Plan und Zustand,
/// plattformneutral (nur Foundation) und ohne Netz prüfbar.
///
/// Ein Hörbuch besteht aus Teilen (Dateien), jedes Teil aus Stücken zu je
/// `chunkPlainBytes` Klartext. Jedes Stück ist ein eigener Download-Auftrag;
/// angekommene Stücke werden in Hörreihenfolge an `<teil>.part` angehängt.
public enum AudioDownload {
    public struct Part: Codable, Equatable, Sendable {
        public var blob: String
        public var size: Int64
        public var chunks: Int
        /// Dateiname im Ordner `audio/` (nie ein Pfad).
        public var file: String
        public init(blob: String, size: Int64, chunks: Int, file: String) {
            self.blob = blob; self.size = size; self.chunks = chunks; self.file = file
        }
    }

    public enum Phase: String, Codable, Sendable { case running, paused, failed }

    public struct Job: Codable, Equatable, Sendable {
        public var bookId: String
        public var parts: [Part]
        public var phase: Phase
        /// „Jetzt mobil laden“: für dieses Buch auch über Mobilfunk.
        public var allowCellular: Bool
        public var message: String?
        public init(bookId: String, parts: [Part], phase: Phase = .running, allowCellular: Bool = false, message: String? = nil) {
            self.bookId = bookId; self.parts = parts; self.phase = phase; self.allowCellular = allowCellular; self.message = message
        }
        public var totalBytes: Int64 { parts.reduce(0) { $0 + $1.size } }
    }

    /// Ein Stück eines Teils.
    public struct ChunkKey: Hashable, Codable, Sendable, Comparable {
        public var part: Int
        public var index: Int
        public init(part: Int, index: Int) { self.part = part; self.index = index }
        public static func < (a: ChunkKey, b: ChunkKey) -> Bool { a.part != b.part ? a.part < b.part : a.index < b.index }
    }

    /// Stand eines Teils auf dem Gerät.
    public struct PartState: Equatable, Sendable {
        /// Fertige Datei liegt mit passender Größe vor.
        public var complete: Bool
        /// Bytes in `<teil>.part`.
        public var partialBytes: Int64
        public init(complete: Bool, partialBytes: Int64) { self.complete = complete; self.partialBytes = partialBytes }
    }

    /// Höchstens so viele Stücke gleichzeitig unterwegs; begrenzt auch den
    /// Platz für Stücke, die vor ihrem Vorgänger ankommen.
    public static let window = 8
    /// Freier Platz, der nach dem Laden mindestens bleiben soll.
    public static let reserveBytes: Int64 = 200 * 1024 * 1024

    /// Nächstes Stück, das an ein Teil angehängt werden muss (`nil`: Teil fertig).
    public static func nextChunk(_ part: Part, _ state: PartState, chunkPlainBytes: Int64) -> Int? {
        if state.complete { return nil }
        return LibrarySyncFormat.resumeChunk(size: part.size, chunks: part.chunks, partialBytes: state.partialBytes, chunkPlainBytes: chunkPlainBytes)
    }

    /// Stück 1 fehlt am Hub: Es war ein Alt-Blob aus einem Stück, die Teildatei ist abgerissen
    /// und muss neu von Stück 0 geladen werden.
    public static func restartsWhenMissing(_ part: Part, index: Int) -> Bool {
        index == 1 && LibrarySyncFormat.mayBeLegacySingleChunk(size: part.size)
    }

    /// Merkt sich je Auftrag, ob der Rückfall auf Stück 0 schon genutzt ist. Unabhängig von den
    /// allgemeinen Fehlversuchen: Ein Netzfehler vorher darf ihn nicht verbrauchen.
    public struct LegacyFallback: Sendable {
        private var used: Set<String> = []
        public init() {}

        /// `true`: Teildatei verwerfen und neu beginnen. Fehlt das Stück danach wieder, ist es ein Fehler.
        public mutating func shouldRestart(_ part: Part, index: Int, task: String) -> Bool {
            restartsWhenMissing(part, index: index) && used.insert(task).inserted
        }
    }

    /// Selbe Herkunft: Schema, Host und Port stimmen überein.
    public static func sameOrigin(_ a: URL, _ b: URL) -> Bool {
        func port(_ url: URL) -> Int? { url.port ?? (url.scheme?.lowercased() == "https" ? 443 : url.scheme?.lowercased() == "http" ? 80 : nil) }
        return a.scheme?.lowercased() == b.scheme?.lowercased() && a.host?.lowercased() == b.host?.lowercased() && port(a) == port(b)
    }

    /// Liegt jede Datei in der Fassung auf dem iPhone, die das Konto nennt? `blobs` merkt sich je Dateiname die
    /// geladene Fassung; ältere Dateien ohne Eintrag gelten bei passender Größe als aktuell.
    public static func isCurrent(_ parts: [Part], sizes: [Int64?], blobs: [String: String]) -> Bool {
        parts.count == sizes.count && zip(parts, sizes).allSatisfy { part, size in
            size == part.size && (blobs[part.file] ?? part.blob) == part.blob
        }
    }

    /// Merkt, seit wann und ab welchem Stand ein Auftrag läuft. Pause, Fehler und Abbruch beenden die Messung,
    /// sonst zählte die Wartezeit als langsames Laden.
    public struct SpeedTracker: Sendable {
        private var marks: [String: (at: Date, bytes: Int64)] = [:]
        private var expensiveNetwork: Bool?
        public init() {}

        public mutating func note(_ id: String, phase: Phase, bytes: Int64, now: Date) {
            if phase != .running { marks[id] = nil } else if marks[id] == nil { marks[id] = (now, bytes) }
        }

        public mutating func reset(_ id: String) { marks[id] = nil }

        /// Netz gewechselt: Das Tempo von vorher sagt nichts mehr, und Warten auf WLAN zählt nicht.
        public mutating func noteNetwork(expensive: Bool) {
            if let known = expensiveNetwork, known != expensive { marks = [:] }
            expensiveNetwork = expensive
        }

        public func remaining(_ id: String, doneBytes: Int64, totalBytes: Int64, now: Date) -> TimeInterval? {
            guard let mark = marks[id] else { return nil }
            return AudioDownload.remainingSeconds(doneBytes: doneBytes, totalBytes: totalBytes, startBytes: mark.bytes, elapsed: now.timeIntervalSince(mark.at))
        }
    }

    /// Beginn eines Auftrags: Die Messung startet neu, zu wenig Speicher beendet ihn sofort.
    public static func prepareStart(_ job: Job, remainingBytes: Int64, freeBytes: Int64?, format: (Int64) -> String,
                                    speed: inout SpeedTracker) -> Job {
        speed.reset(job.bookId)
        guard let problem = spaceProblem(remainingBytes: remainingBytes, freeBytes: freeBytes, format: format) else { return job }
        return failedStart(job, message: problem, speed: &speed)
    }

    /// Auftrag scheitert beim Start; eine Messung darf davon nicht übrig bleiben.
    public static func failedStart(_ job: Job, message: String, speed: inout SpeedTracker) -> Job {
        speed.reset(job.bookId)
        var failed = job
        failed.phase = .failed
        failed.message = message
        return failed
    }

    /// Geschätzte Restzeit aus dem bisherigen Tempo; `nil`, solange die Messung zu kurz ist.
    public static func remainingSeconds(doneBytes: Int64, totalBytes: Int64, startBytes: Int64, elapsed: TimeInterval) -> TimeInterval? {
        let loaded = doneBytes - startBytes
        guard elapsed >= 3, loaded > 0, totalBytes > doneBytes else { return nil }
        return Double(totalBytes - doneBytes) / (Double(loaded) / elapsed)
    }

    public static func remainingText(_ seconds: TimeInterval) -> String {
        let minutes = Int((seconds / 60).rounded(.up))
        if minutes <= 1 { return "noch unter 1 Min" }
        if minutes < 60 { return "noch \(minutes) Min" }
        let rest = minutes % 60
        return rest == 0 ? "noch \(minutes / 60) Std" : "noch \(minutes / 60) Std \(rest) Min"
    }

    /// Fehlende Stücke in Hörreihenfolge, ohne angekommene und laufende; höchstens `limit`.
    public static func missingChunks(_ job: Job, states: [PartState], staged: Set<ChunkKey>, inFlight: Set<ChunkKey>,
                                     chunkPlainBytes: Int64, limit: Int = window) -> [ChunkKey] {
        let budget = limit - inFlight.count - staged.count
        guard budget > 0 else { return [] }
        var out: [ChunkKey] = []
        for (p, part) in job.parts.enumerated() {
            let state = p < states.count ? states[p] : PartState(complete: false, partialBytes: 0)
            guard let first = nextChunk(part, state, chunkPlainBytes: chunkPlainBytes) else { continue }
            // Ob es ein zweites Stück gibt, zeigt erst das erste.
            let last = LibrarySyncFormat.mayBeLegacySingleChunk(size: part.size) ? first + 1 : part.chunks
            for i in first..<min(last, part.chunks) {
                let key = ChunkKey(part: p, index: i)
                if staged.contains(key) || inFlight.contains(key) { continue }
                out.append(key)
                if out.count == budget { return out }
            }
        }
        return out
    }

    /// Geladene Bytes (fertige Teile plus begonnene).
    public static func doneBytes(_ job: Job, states: [PartState]) -> Int64 {
        zip(job.parts, states).reduce(0) { sum, pair in
            sum + (pair.1.complete ? pair.0.size : min(pair.1.partialBytes, pair.0.size))
        }
    }

    public static func isComplete(_ job: Job, states: [PartState]) -> Bool {
        states.count == job.parts.count && states.allSatisfy(\.complete)
    }

    /// Speicherprüfung vor dem Start: `nil` wenn genug frei ist, sonst die Meldung.
    public static func spaceProblem(remainingBytes: Int64, freeBytes: Int64?, format: (Int64) -> String) -> String? {
        guard let freeBytes else { return nil }  // unbekannt: nicht blockieren
        let needed = remainingBytes + reserveBytes
        guard freeBytes < needed else { return nil }
        return "Zu wenig Speicher: Das Hörbuch braucht noch \(format(remainingBytes)), frei sind \(format(freeBytes)). "
            + "Unter „Konto & Sync › Speicher“ lassen sich fertig gehörte Hörbücher entfernen."
    }

    // MARK: Namen

    /// Kennung eines Download-Auftrags: `<buch>|<teil>|<stück>`.
    public static func taskDescription(bookId: String, _ key: ChunkKey) -> String { "\(bookId)|\(key.part)|\(key.index)" }

    public static func parseTask(_ description: String?) -> (bookId: String, key: ChunkKey)? {
        guard let parts = description?.split(separator: "|", omittingEmptySubsequences: false), parts.count == 3,
              !parts[0].isEmpty, let p = Int(parts[1]), let i = Int(parts[2]), p >= 0, i >= 0 else { return nil }
        return (String(parts[0]), ChunkKey(part: p, index: i))
    }

    /// Ordner für angekommene, noch nicht angehängte Stücke (in `audio/`).
    public static let stagingFolder = ".stuecke"

    public static func stagedName(_ key: ChunkKey) -> String { String(format: "%03d-%06d.json", key.part, key.index) }

    public static func parseStaged(_ name: String) -> ChunkKey? {
        guard name.hasSuffix(".json") else { return nil }
        let bits = name.dropLast(5).split(separator: "-")
        guard bits.count == 2, let p = Int(bits[0]), let i = Int(bits[1]) else { return nil }
        return ChunkKey(part: p, index: i)
    }
}
