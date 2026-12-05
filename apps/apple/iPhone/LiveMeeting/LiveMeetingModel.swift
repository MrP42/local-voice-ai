import SwiftUI
import UIKit

/// Laufende Besprechung: Aufnahme, Live-Transkript, Live-Stand, Einwilligung,
/// dauerhafte Sicherung für den Wiederanlauf (Epic #247, P3).
@MainActor
final class LiveMeetingModel: ObservableObject {
    /// `awaitingConsent`: Person kommt hinzu, Aufnahme steht bis zur neuen Bestätigung.
    /// `savingConsent`: Bestätigung wird dauerhaft gesichert; nichts ist bedienbar.
    enum Phase: Equatable { case idle, starting, recording, paused, awaitingConsent, savingConsent, stopping, finished }

    /// Gesichert nach jedem fertigen Segment und jedem Takt (`sitzung.json`).
    typealias SessionFile = LiveMeetingSession

    @Published private(set) var phase: Phase = .idle
    @Published private(set) var segments: [LiveSegment] = []
    var displayedSegments: [LiveSegment] { LiveRefinement.preferredSegments(segments) }
    @Published private(set) var volatile = ""
    @Published private(set) var live = LiveStandV2()
    /// Nur die bestehende Ansicht benötigt noch die flache V1-Projektion.
    var legacyLive: LiveState { live.legacyView }
    @Published private(set) var markers: [LiveMarker] = []
    @Published private(set) var seconds: Double = 0
    @Published private(set) var level: Double = 0
    @Published private(set) var kind: MeetingKind = .meeting
    @Published private(set) var aiStatus = ""
    @Published private(set) var lastTick: Date?
    @Published private(set) var consent = ConsentLog()
    @Published private(set) var hint: String?
    @Published private(set) var breaks: [Double] = []
    /// Zahl der zurückgestellten Feinfassungs-Abschnitte; nur für die Anzeige.
    @Published private(set) var deferredRefinementCount = 0
    @Published var notes = ""
    @Published var title = ""
    @Published var error: String?
    @Published var jumpTo: String?

    private var capture: LiveCapture?
    private var flow: RecordingFlow?
    private var storageLimited: Bool { flow?.storageLimited == true }
    private var transcription: TranscriptionFlow?
    private var deferredRefinement: [LiveRefinementRange] = []
    private var session: SessionFile?
    private var timer: Timer?
    private var beats = 0
    private var tickTask: Task<Void, Never>?
    /// Wachhalte-Anforderung während der Aufnahme (lva#799: über den gemeinsamen Wächter, nicht direkt).
    private var awakeToken: IdleTimerGuard.Token?
    private var notesSave: Task<Void, Never>?
    private let writer = SessionWriter()
    private var revision = 0
    private var lastTickAudio: Double?
    private let policy = LiveTickPolicy()
    private let finish: (URL, SessionFile) async -> Void

    static let runningRoot = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0].appendingPathComponent("Laufend", isDirectory: true)
    /// Sitzung, die gerade aufnimmt oder übernommen wird; die Wiederherstellung lässt sie in Ruhe.
    static private(set) var activeId: UUID?

    init(finish: @escaping (URL, SessionFile) async -> Void) { self.finish = finish }

    var aiAllowed: Bool { consent.allows(.aiAnalysis, at: seconds) }

    // MARK: Start, Pause, Person kommt hinzu, Ende

    /// Ohne Blatt: ausschließlich eigene Stimme, Aufnahme und Transkription.
    func startDictation(controller: String = "Aufnehmende Person", retentionDays: Int = 90) async {
        await start(title: "Diktat", consent: .ownVoice(controller: controller, retentionDays: retentionDays))
    }

    func start(title: String, consent record: ConsentRecord, participantNames: [String] = [], participantEmails: [String] = [], voiceProcessing: Bool = false) async {
        guard phase == .idle, Self.activeId == nil else { return }
        let flow: RecordingFlow
        do { flow = try RecordingFlow(start: record) } catch { self.error = "Einwilligung unvollständig. Aufnahme und Transkription, Zweck und Verantwortlichen angeben."; return }
        let log = flow.gate.log
        guard log.canRecord else { self.error = "Einwilligung unvollständig."; return }
        let id = UUID()
        // Vor dem ersten `await`: die Wiederherstellung darf diese Sitzung nicht übernehmen.
        Self.activeId = id
        self.flow = flow
        phase = .starting
        let dir = Self.runningRoot.appendingPathComponent(id.uuidString, isDirectory: true)
        do {
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            let free = try LiveCapture.freeBytes(at: dir)
            let budget = try await MeetingLibrary.shared.reserveCapture(id, freeBytes: free)
            let capture = LiveCapture(fileURL: dir.appendingPathComponent(Self.fileName(title) + ".caf"), maximumDuration: log.captureDurationLimit,
                                      storageBudget: budget, flow: flow)
            capture.voiceProcessing = voiceProcessing
            capture.onUpdate = { [weak self] u in self?.receive(u) }
            capture.onError = { [weak self] e in self?.error = e.localizedDescription }
            capture.onInterrupted = { [weak self] why in self?.interrupted(why) }
            capture.onLimit = { [weak self] in self?.limitReached() }
            capture.onStorageLimit = { [weak self] in self?.storageLimitReached() }
            let refiner = LiveRefiner(language: try LocalProviders.sttLanguage(), names: participantNames, emails: participantEmails)
            let transcription = TranscriptionFlow(recognizer: refiner)
            capture.onChunk = { chunk in transcription.enqueue(chunk) }
            capture.onRefinementGap = { [weak self] range in self?.deferRefinement(range) }
            refiner.onDeferred = { [weak self] range in self?.deferRefinement(range) }
            transcription.onRefined = { [weak self] range, lines in self?.receiveRefinement(range, lines) }
            refiner.onLanguage = { [weak capture] language in
                Task { @MainActor in await capture?.followLanguage(language) }
            }
            self.transcription = transcription
            self.kind = flow.gate.kind
            self.consent = log; self.title = title
            session = SessionFile(id: id, title: title, startedAt: Date(), consent: log, live: live, segments: [], notes: "", seconds: 0)
            session?.kind = kind
            session?.participantNames = participantNames.isEmpty ? nil : participantNames
            // Erst wenn der Nachweis gesichert ist, darf aufgenommen werden.
            try await save()
            self.capture = capture
            try await capture.start()
            phase = .recording
            if storageLimited { await stop(); return }
            if awakeToken == nil { awakeToken = IdleTimerGuard.app.acquire("Live-Aufnahme") }
            startTimer()
        } catch {
            await transcription?.stop(); transcription = nil
            self.error = error.localizedDescription
            self.capture = nil
            session = nil
            self.flow = nil
            try? FileManager.default.removeItem(at: dir)
            try? await MeetingLibrary.shared.releaseCapture(id)
            Self.activeId = nil
            phase = .idle
        }
    }

    func pause() {
        guard phase == .recording else { return }
        capture?.pause(); phase = .paused; markBreak(); checkpoint()
    }

    func resume() {
        guard phase == .paused, flow?.gate.canRecord == true, !storageLimited else { return }
        do { flow?.resume(); try capture?.resume(); hint = nil; phase = .recording } catch { self.error = error.localizedDescription }
    }

    /// Person kommt hinzu: Aufnahme anhalten. Fortsetzen geht danach nur über eine neue
    /// Bestätigung (`confirmJoin`), nicht über „Weiter“. Ein laufender KI-Takt wird abgebrochen.
    func requestJoin() {
        guard phase == .recording || phase == .paused else { return }
        if phase == .recording { capture?.pause(); markBreak() }
        tickTask?.cancel()
        phase = .awaitingConsent
        level = 0
        do { try flow?.requestJoin(at: audioPosition) } catch {
            self.error = "Die Pausenstelle konnte nicht bestätigt werden. Aufnahme bleibt angehalten."
        }
        hint = "Person kommt hinzu: Aufnahme angehalten, bis die Einwilligung bestätigt ist."
        checkpoint()
    }

    /// Neue Bestätigung ab `audioPosition`; fortgesetzt wird erst nach dauerhaft gesichertem Nachweis.
    func confirmJoin(_ record: ConsentRecord) async {
        guard phase == .awaitingConsent else { return }
        guard let flow else { return }
        await flow.confirmJoin(record, persist: { candidate in
            consent = candidate.log; kind = candidate.kind
            phase = .savingConsent
            try await save()
        }, settled: { gate, failure in
            consent = gate.log; kind = gate.kind
            if let failure {
                phase = .awaitingConsent
                self.error = failure is ConsentLog.ConsentError
                    ? "Einwilligung unvollständig oder falsche Audiostelle. Aufnahme bleibt angehalten."
                    : "Der Einwilligungsnachweis konnte nicht gespeichert werden. Aufnahme bleibt angehalten."
            } else {
                phase = .paused
                if !storageLimited { resume() }
            }
        }, stop: { await self.stop() })
    }

    /// Audiostelle für eine neue Einwilligung („Person kommt hinzu“).
    var audioPosition: Double { capture?.seconds ?? seconds }

    func stop() async {
        guard let capture, let flow, [.recording, .paused, .awaitingConsent].contains(phase) else { return }
        phase = .stopping
        timer?.invalidate(); timer = nil
        // Laufenden Takt abbrechen und höchstens 5 s abwarten; ein später Rückläufer wird
        // in `tick` verworfen, weil die Phase nicht mehr aufnimmt.
        if let t = tickTask { t.cancel(); _ = await LiveCapture.bounded(5) { await t.value } }
        tickTask = nil
        await flow.complete(finalize: {
            await capture.stop()
        }, transcribe: {
            await transcription?.stop(); transcription = nil
        }, adopt: {
            notesSave?.cancel(); notesSave = nil
            seconds = capture.seconds
            level = 0
            do { try await save() } catch { self.error = "Der letzte Stand konnte nicht gesichert werden; die Aufnahme wird trotzdem übernommen." }
            IdleTimerGuard.app.release(awakeToken); awakeToken = nil
            if let session { await finish(capture.fileURL, session) }
        })
        self.capture = nil
        Self.activeId = nil
        phase = .finished
    }

    // MARK: Nutzeraktionen im Live-Stand

    func confirmDone(_ id: String) { if live.confirmDone(id) { checkpoint() } }
    func discard(_ id: String) { if live.discard(id) { checkpoint() } }
    func rejectAnswer(_ id: String) { if live.rejectAnswer(id) { checkpoint() } }

    /// Merker braucht keinen KI-Takt und bleibt auch ohne Transkriptstelle erhalten.
    func setMarker(_ text: String = "") {
        guard [.recording, .paused].contains(phase), var s = session else { return }
        s.live = live; s.segments = segments; s.seconds = audioPosition; s.markers = markers
        guard s.setMarker(at: s.seconds, text: text) != nil else { return }
        markers = s.markers
        checkpoint()
    }

    func evidence(for id: String) -> [StandEvidence] { live.evidence(for: id) }

    /// Notizen: gebündelt sichern, nicht bei jedem Tastendruck.
    func saveNotes() {
        notesSave?.cancel()
        notesSave = Task { [weak self] in
            try? await Task.sleep(for: .seconds(1.5))
            guard !Task.isCancelled else { return }
            self?.checkpoint()
        }
    }

    func time(of segmentId: String) -> Double? { segments.first { $0.id == LiveSegment.baseId(segmentId) }?.start }

    // MARK: Intern

    private func receive(_ u: LiveCapture.Update) {
        if !u.finals.isEmpty {
            if let transcription { transcription.collect(u.finals, into: &segments) }
            volatile = ""; checkpoint()
        } else { volatile = u.volatile }
    }

    private func receiveRefinement(_ range: LiveRefinementRange, _ lines: [LiveSegment]) {
        tickTask?.cancel()
        transcription?.refine(range, lines: lines, live: &live, segments: &segments)
        checkpoint()
    }

    private func deferRefinement(_ range: LiveRefinementRange) {
        // Benachbarte Lücken zusammenfassen; der Nachweis enthält keine Audioinhalte.
        var ranges = (deferredRefinement + [range]).sorted { $0.start < $1.start }
        deferredRefinement = []
        while !ranges.isEmpty {
            let next = ranges.removeFirst()
            if let last = deferredRefinement.last, next.start <= last.end {
                deferredRefinement[deferredRefinement.count - 1] = LiveRefinementRange(start: last.start, end: max(last.end, next.end))
            } else { deferredRefinement.append(next) }
        }
        deferredRefinementCount = deferredRefinement.count
        checkpoint()
    }

    /// Die Aufnahme ist im Aufnahmepfad schon gesperrt; hier nur Zustand und Anzeige.
    private func interrupted(_ why: String) {
        guard phase == .recording else { return }
        capture?.pause()
        phase = .paused
        hint = why
        markBreak()
        checkpoint()
    }

    private func limitReached() {
        guard [.recording, .paused, .awaitingConsent].contains(phase) else { return }
        hint = "Höchstdauer von zwei Stunden erreicht. Die Aufnahme wurde beendet."
        Task { await stop() }
    }

    private func storageLimitReached() {
        flow?.storageLimitReached()
        hint = "Speicherbudget erreicht. Die Aufnahme wurde beendet und wird gesichert."
        guard [.recording, .paused, .awaitingConsent].contains(phase) else { return }
        Task { await flow?.stopForStorageLimit { await self.stop() } }
    }

    private func markBreak() {
        let at = capture?.seconds ?? seconds
        session?.breaks = breaks
        session?.pause(at: at)
        breaks = session?.breaks ?? breaks
    }

    private func startTimer() {
        timer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.clock() }
        }
    }

    /// Jede Sekunde die Uhr, jede fünfte Sekunde der Takt-Entscheid.
    private func clock() {
        guard let capture else { return }
        seconds = capture.seconds
        level = phase == .recording ? capture.level : 0
        beats += 1
        if beats % 5 == 0 { heartbeat() }
    }

    private func heartbeat() {
        guard phase == .recording else { return }
        // Nur Abschnitte, für die zur jeweiligen Audiostelle eine KI-Einwilligung vorliegt.
        let pending = segments.filter { $0.end > Double(live.processed_through) / 1000 && consent.allows(.aiAnalysis, from: $0.start, to: $0.end) }
        let words = pending.reduce(0) { $0 + $1.text.split(separator: " ").count }
        let decision = policy.decide(now: seconds, lastRun: lastTickAudio, newWords: words, running: tickTask != nil,
                                     thermal: LiveThermal(ProcessInfo.processInfo.thermalState),
                                     lowPower: ProcessInfo.processInfo.isLowPowerModeEnabled,
                                     foreground: UIApplication.shared.applicationState == .active,
                                     aiAllowed: aiAllowed && LiveSummarizer.available)
        switch decision {
        case .paused(let why):
            aiStatus = LiveSummarizer.available ? (why == "KI pausiert (Wärme)" ? "KI pausiert – iPhone zu warm" : why) : "KI nicht verfügbar"
        case .wait: if aiStatus.hasPrefix("KI pausiert") { aiStatus = "" }
        case .run:
            guard !pending.isEmpty else { return }
            let version = consent.version
            tickTask = Task { [weak self] in
                await self?.tick(pending: pending, consentVersion: version)
                self?.tickTask = nil
            }
        }
    }

    private func tick(pending: [LiveSegment], consentVersion: Int) async {
        lastTickAudio = seconds
        let transcriptVersion = live.transcript_version
        // Gezielt ältere Belege: Segmente, auf die offene Einträge verweisen.
        let wanted = Set(live.blocks.flatMap(\.items).filter { ["open", "answer_proposed"].contains($0.status) }
            .flatMap { $0.evidence.map { LiveSegment.baseId($0.segment_id) } })
        let older = segments.filter { wanted.contains($0.id) && $0.end <= Double(live.processed_through) / 1000 && consent.allows(.aiAnalysis, from: $0.start, to: $0.end) }.suffix(12)
        do {
            let (delta, prompt) = try await LiveSummarizer.tick(state: live, pending: pending, older: Array(older))
            // Einwilligung inzwischen geändert oder Takt abgebrochen: Ergebnis verwerfen.
            guard !Task.isCancelled, phase == .recording || phase == .paused else { return }
            guard transcriptVersion == live.transcript_version else { return }
            guard consentVersion == consent.version, aiAllowed else { aiStatus = "KI-Takt verworfen (Einwilligung geändert)"; return }
            _ = try live.apply(delta, segments: prompt.segments)
            lastTick = Date(); aiStatus = ""
            checkpoint()
        } catch {
            aiStatus = "KI-Takt übersprungen"
        }
    }

    // MARK: Sicherung (seriell, außerhalb des MainActors)

    private func snapshot() -> (SessionFile, Int, URL)? {
        guard var s = session else { return nil }
        s.live = live; s.segments = segments; s.notes = notes; s.consent = consent; s.title = title
        s.kind = kind
        s.markers = markers
        s.isPaused = phase != .recording
        s.seconds = capture?.seconds ?? seconds
        s.breaks = breaks.isEmpty ? nil : breaks
        s.deferredRefinement = deferredRefinement.isEmpty ? nil : deferredRefinement
        session = s
        revision += 1
        return (s, revision, Self.runningRoot.appendingPathComponent(s.id.uuidString).appendingPathComponent("sitzung.json"))
    }

    /// Wartet, bis der aktuelle Stand auf dem Datenträger liegt; Fehler werden weitergegeben.
    private func save() async throws {
        guard let (s, r, url) = snapshot() else { return }
        let capture = capture
        try await writer.write(s, revision: r, to: url) { bytes in try capture?.reserveMetadata(bytes) }
    }

    /// Checkpoint ohne Warten. Scheitert er, wird die Aufnahme pausiert statt still weiterzulaufen.
    private func checkpoint() {
        guard let (s, r, url) = snapshot() else { return }
        let capture = capture
        Task { [weak self, writer] in
            do {
                try await writer.write(s, revision: r, to: url) { bytes in try capture?.reserveMetadata(bytes) }
            } catch { self?.saveFailed() }
        }
    }

    private func saveFailed() {
        error = "Der Stand konnte nicht gesichert werden (Speicher voll?). Die Aufnahme ist pausiert."
        if phase == .recording { capture?.pause(); phase = .paused; markBreak() }
    }

    static func fileName(_ title: String) -> String {
        let cleaned = title.components(separatedBy: CharacterSet(charactersIn: "/\\:?*\"<>|").union(.newlines)).joined(separator: " ")
            .trimmingCharacters(in: .whitespaces)
        return cleaned.isEmpty ? "Besprechung" : String(cleaned.prefix(80))
    }

    /// Abgebrochene Sitzungen (App beendet, Absturz): Audio und Stand liegen vor.
    static func abandoned() -> [(URL, SessionFile)] {
        let fm = FileManager.default
        return ((try? fm.contentsOfDirectory(at: runningRoot, includingPropertiesForKeys: nil)) ?? []).compactMap { dir in
            guard UUID(uuidString: dir.lastPathComponent) != activeId,
                  let data = try? Data(contentsOf: dir.appendingPathComponent("sitzung.json")),
                  let s = try? JSONDecoder().decode(SessionFile.self, from: data),
                  let audio = try? fm.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil).first(where: { $0.pathExtension == "caf" }) else { return nil }
            return (audio, s)
        }
    }
}

/// Schreibt `sitzung.json` seriell und dauerhaft: temporäre Datei schreiben und per
/// fsync sichern, umbenennen, dann das Verzeichnis per fsync sichern. Ältere Stände
/// (niedrigere Revision) überschreiben nie neuere.
actor SessionWriter {
    private var written = 0
    func write(_ s: LiveMeetingModel.SessionFile, revision: Int, to url: URL,
               prepare: @Sendable (Int64) throws -> Void = { _ in }) throws {
        guard revision > written else { return }
        let data = try JSONEncoder().encode(s)
        try prepare(Int64(data.count))
        let dir = url.deletingLastPathComponent()
        let tmp = dir.appendingPathComponent(".sitzung-\(revision).tmp")
        defer { try? FileManager.default.removeItem(at: tmp) }
        try data.write(to: tmp, options: [.completeFileProtectionUntilFirstUserAuthentication])
        try Self.fullSync(tmp)
        guard rename(tmp.path, url.path) == 0 else { throw POSIXError(.init(rawValue: errno) ?? .EIO) }
        try Self.fullSync(dir)
        written = revision
    }

    /// F_FULLFSYNC: bis auf den Datenträger, nicht nur in den Laufwerkscache.
    private static func fullSync(_ url: URL) throws {
        let fd = open(url.path, O_RDONLY)
        guard fd >= 0 else { throw POSIXError(.init(rawValue: errno) ?? .EIO) }
        defer { close(fd) }
        guard fcntl(fd, F_FULLFSYNC) == 0 || fsync(fd) == 0 else { throw POSIXError(.init(rawValue: errno) ?? .EIO) }
    }
}
