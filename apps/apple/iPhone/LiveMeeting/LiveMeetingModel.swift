import SwiftUI
import UIKit
import Combine

/// Vor dem ersten await eingefroren: spätere Änderungen an Defaults können weder
/// die Sprache beim automatischen Wechsel noch den verzögerten Whisper-Start ändern.
struct LiveRecordingSettings: Sendable {
    let language: String
    let whisperLanguage: String
    let modelName: String
    let glossary: String
    let voiceProcessing: Bool

    init(voiceProcessing: Bool) throws {
        language = UserDefaults.standard.string(forKey: "sttLanguage") ?? "auto"
        whisperLanguage = try LocalProviders.sttLanguage(selection: language)
        modelName = LocalModel.selectedSTTModel()
        glossary = UserDefaults.standard.string(forKey: "sttGlossary") ?? ""
        self.voiceProcessing = voiceProcessing
    }
}

/// Laufende Besprechung: Aufnahme, Live-Transkript, Live-Stand, Einwilligung,
/// dauerhafte Sicherung für den Wiederanlauf (Epic #247, P3).
@MainActor
final class LiveMeetingModel: ObservableObject {
    typealias Finish = @MainActor (URL, SessionFile) async -> Void
    /// `awaitingConsent`: Person kommt hinzu oder KI-Umfang wechselt; Aufnahme steht bis zur Bestätigung.
    /// `savingConsent`: Bestätigung wird dauerhaft gesichert; nichts ist bedienbar.
    enum Phase: Equatable, Sendable { case idle, starting, recording, paused, awaitingConsent, savingConsent, stopping, finished }

    /// Gesichert nach jedem fertigen Segment und jedem Takt (`sitzung.json`).
    typealias SessionFile = LiveMeetingSession

    @Published private(set) var phase: Phase = .idle
    @Published private(set) var pendingConsentReason: ConsentRecord.Reason?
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
    private var audioLease: AudioSessionOwnership.Lease?
    private(set) var captureBlockReason: AudioSessionBlockReason?
    private var flow: RecordingFlow?
    private var storageLimited: Bool { flow?.storageLimited == true }
    private var transcription: TranscriptionFlow?
    private var deferredRefinement: [LiveRefinementRange] = []
    private var session: SessionFile?
    private var timer: Timer?
    private var beats = 0
    private var tickTask: Task<Void, Never>?
    private var catchUpRequested = false
    private var catchUpInFlight = false
    /// Wachhalte-Anforderung während der Aufnahme (lva#799: über den gemeinsamen Wächter, nicht direkt).
    private var awakeToken: IdleTimerGuard.Token?
    private var notesSave: Task<Void, Never>?
    private let writer = SessionWriter()
    private var consentCheckpoint = LiveConsentCheckpoint()
    private var revision = 0
    private var lastTickAudio: Double?
    private var resumeAfterScopeChange = false
    private let policy = LiveTickPolicy()
    private let finish: Finish
    private var calendarPreparation = CalendarMeetingPreparation()
    var calendarTakeover: CalendarMeetingTakeover? { calendarPreparation.takeover }
    var calendarParticipantNames: [String] { calendarTakeover?.conversationFields.participantNames ?? [] }

    /// State only; selection and grant controls are owned by the UI thread.
    func prepareCalendarMeeting(_ event: CalendarEvent, permissions: CalendarSharingPermissions) {
        guard phase == .idle else { return }
        calendarPreparation.prepare(event, permissions: permissions, title: &title, live: &live)
    }

    func cancelPreparation() {
        guard phase == .idle else { return }
        calendarPreparation.discard(title: &title, live: &live)
    }

    /// Effective immediately, even while a model call is suspended. During a
    /// consent transaction, defer persistence until its authoritative log is restored.
    func updateCalendarPermissions(_ permissions: CalendarSharingPermissions) async throws {
        guard let calendarTakeover, ![.stopping, .finished].contains(phase) else { return }
        tickTask?.cancel()
        var current = session ?? SessionFile(id: UUID(), title: title, startedAt: Date(), consent: consent,
                                             live: live, segments: segments, notes: notes, seconds: seconds)
        current.live = live
        calendarTakeover.updatePermissions(permissions, in: &current)
        title = current.title; live = current.live
        if session != nil {
            session = current
            guard consentCheckpoint.requestCheckpoint() else { return }
            do { try await save() } catch { saveFailed(); throw error }
        }
    }

    static let runningRoot = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0].appendingPathComponent("Laufend", isDirectory: true)
    /// Sitzung, die gerade aufnimmt oder übernommen wird; die Wiederherstellung lässt sie in Ruhe.
    static private(set) var activeId: UUID?

    init(finish: @escaping Finish) { self.finish = finish }

    var aiAllowed: Bool { consent.allows(.aiAnalysis, at: audioPosition) }
    var isRunning: Bool { phase != .idle && phase != .finished }

    /// Für die Einstellungsoberfläche: Pipeline/Einwilligungsbedingungen sind während
    /// der gesamten Sitzung (auch pausiert/verkleinert) gesperrt. KI nur mit Nachweis.
    /// Anzeige/Wiedergabe und Defaults für künftige Aufnahmen bleiben unabhängig.
    func access(to setting: LiveRecordingSetting) -> LiveRecordingSetting.Access {
        setting.access(duringRecording: isRunning)
    }

    // MARK: Start, Pause, Person kommt hinzu, Ende

    /// Ohne Blatt: ausschließlich eigene Stimme, Aufnahme und Transkription.
    func startDictation(controller: String = "Aufnehmende Person", retentionDays: Int = 90) async {
        await start(title: "Diktat", consent: .ownVoice(controller: controller, retentionDays: retentionDays))
    }

    func start(title: String, consent record: ConsentRecord, participantNames: [String] = [], participantEmails: [String] = [], voiceProcessing: Bool = false) async {
        guard phase == .idle, Self.activeId == nil else {
            captureBlockReason = AudioSessionCoordinator.shared.blockReason
            if let captureBlockReason { error = captureBlockReason.localizedDescription }
            return
        }
        let flow: RecordingFlow
        let settings: LiveRecordingSettings
        do { flow = try RecordingFlow(start: record) }
        catch { self.error = "Einwilligung unvollständig. Aufnahme und Transkription, Zweck und Verantwortlichen angeben."; return }
        do { settings = try LiveRecordingSettings(voiceProcessing: voiceProcessing) }
        catch { self.error = error.localizedDescription; return }
        let log = flow.gate.log
        guard log.canRecord else { self.error = "Einwilligung unvollständig."; return }
        do {
            audioLease = try AudioSessionCoordinator.shared.acquire(flow.gate.kind == .dictation ? .dictation : .liveMeeting)
            captureBlockReason = nil
        } catch {
            captureBlockReason = error as? AudioSessionBlockReason
            self.error = error.localizedDescription
            return
        }
        let id = UUID()
        // Vor dem ersten `await`: die Wiederherstellung darf diese Sitzung nicht übernehmen.
        Self.activeId = id
        self.flow = flow
        phase = .starting
        let dir = Self.runningRoot.appendingPathComponent(id.uuidString, isDirectory: true)
        do {
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true, attributes:
                [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication])
            let free = try LiveCapture.freeBytes(at: dir)
            let budget = try await MeetingLibrary.shared.reserveCapture(id, freeBytes: free)
            // Calendar titles must not leak through originalName, filenames or diagnostics.
            let captureTitle = calendarTakeover == nil ? title : "Besprechung"
            let capture = LiveCapture(fileURL: dir.appendingPathComponent(Self.fileName(captureTitle) + ".caf"), maximumDuration: log.captureDurationLimit,
                                      storageBudget: budget, flow: flow, settings: settings, audioLease: audioLease)
            capture.onUpdate = { [weak self] u in self?.receive(u) }
            capture.onError = { [weak self] e in self?.error = e.localizedDescription }
            capture.onInterrupted = { [weak self] why in self?.interrupted(why) }
            capture.onLimit = { [weak self] in self?.limitReached() }
            capture.onStorageLimit = { [weak self] in self?.storageLimitReached() }
            // STT retains its hint for the whole recording. Never seed it with
            // revocable calendar values (even model-approved ones).
            let refiner = LiveRefiner(settings: settings, names: calendarTakeover == nil ? participantNames : [], emails: participantEmails)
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
            if let calendarTakeover, var initial = session {
                calendarTakeover.setTitleFromConsent(title)
                calendarTakeover.install(in: &initial)
                session = initial; self.title = initial.title; live = initial.live
            }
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
            AudioSessionCoordinator.shared.deactivate(audioLease)
            AudioSessionCoordinator.shared.release(audioLease); audioLease = nil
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
        pendingConsentReason = .personJoined
        level = 0
        do { try flow?.requestJoin(at: audioPosition) } catch {
            self.error = "Die Pausenstelle konnte nicht bestätigt werden. Aufnahme bleibt angehalten."
        }
        hint = "Person kommt hinzu: Aufnahme angehalten, bis die Einwilligung bestätigt ist."
        checkpoint()
    }

    /// Neue Bestätigung ab `audioPosition`; fortgesetzt wird erst nach dauerhaft gesichertem Nachweis.
    func confirmJoin(_ record: ConsentRecord) async {
        guard phase == .awaitingConsent, pendingConsentReason == .personJoined else { return }
        guard let flow else { return }
        await flow.confirmJoin(record, persist: { candidate in
            consentCheckpoint.beginConsent()
            phase = .savingConsent
            consent = candidate.log; kind = candidate.kind
            try await save()
        }, settled: { gate, failure in
            consent = gate.log; kind = gate.kind
            if let failure {
                phase = .awaitingConsent
                self.error = failure is ConsentLog.ConsentError
                    ? "Einwilligung unvollständig oder falsche Audiostelle. Aufnahme bleibt angehalten."
                    : "Der Einwilligungsnachweis konnte nicht gespeichert werden. Aufnahme bleibt angehalten."
            } else {
                pendingConsentReason = nil
                phase = .paused
                if !storageLimited { resume() }
            }
            if consentCheckpoint.endConsent() { checkpoint() }
        }, stop: { await self.stop() })
    }

    /// Kurze Aufnahmepause für die Bestätigung: die Dateiposition bleibt bis zur
    /// Freigabe exakt. Abbruch stellt den vorherigen Aufnahme-/Pausenzustand her.
    /// Die Oberfläche verwendet `pendingConsentReason`, `audioPosition` und die
    /// bisherigen Bedingungen; die KI-Änderung ist kein „Person kommt“-Nachweis.
    @discardableResult
    func requestScopeChange(aiAnalysis: Bool) -> Bool {
        guard kind == .meeting, phase == .recording || phase == .paused,
              let flow, self.aiAllowed != aiAnalysis else { return false }
        resumeAfterScopeChange = phase == .recording
        if phase == .recording { capture?.pause(); markBreak() }
        tickTask?.cancel()
        phase = .paused
        do {
            try flow.requestScopeChange(aiAnalysis: aiAnalysis, at: audioPosition)
            pendingConsentReason = flow.gate.pendingConsentReason
            phase = .awaitingConsent
            level = 0
            checkpoint()
            return true
        } catch {
            self.error = "Die Umfangsänderung konnte nicht vorbereitet werden. Aufnahme bleibt pausiert."
            return false
        }
    }

    /// Erst dauerhafter Nachweis, dann ggf. Weiteraufnahme. Widerruf nur der KI
    /// ändert weder Original, Transkript, bisherigen Stand noch bereits gespeicherte Belege.
    func confirmScopeChange(_ record: ConsentRecord) async {
        guard phase == .awaitingConsent,
              pendingConsentReason == .aiAnalysisGranted || pendingConsentReason == .aiAnalysisRevoked,
              let flow else { return }
        await flow.confirmScopeChange(record, persist: { candidate in
            consentCheckpoint.beginConsent()
            phase = .savingConsent
            consent = candidate.log
            try await save()
        }, settled: { gate, failure in
            consent = gate.log
            if let failure {
                phase = .awaitingConsent
                self.error = failure is ConsentLog.ConsentError
                    ? "Unvollständige Umfangsänderung oder falsche Audiostelle. Aufnahme bleibt pausiert."
                    : "Der Einwilligungsnachweis konnte nicht gespeichert werden. Aufnahme bleibt pausiert."
            } else {
                pendingConsentReason = nil
                phase = .paused
                if resumeAfterScopeChange && !storageLimited { resume() }
                resumeAfterScopeChange = false
            }
            if consentCheckpoint.endConsent() { checkpoint() }
        }, stop: { await self.stop() })
    }

    func cancelScopeChange() {
        guard phase == .awaitingConsent,
              pendingConsentReason == .aiAnalysisGranted || pendingConsentReason == .aiAnalysisRevoked else { return }
        flow?.cancelScopeChange()
        pendingConsentReason = nil
        phase = .paused
        if resumeAfterScopeChange && !storageLimited { resume() }
        resumeAfterScopeChange = false
        checkpoint()
    }

    /// Vorlage für das andere UI-Team. Erst nach requestScopeChange verwenden;
    /// Bestätigungszeit ist die tatsächliche Nutzerentscheidung, Offset die Pausenstelle.
    func scopeChangeRecord(confirmedAt: Date = Date()) -> ConsentRecord? {
        guard phase == .awaitingConsent, let reason = pendingConsentReason,
              reason == .aiAnalysisGranted || reason == .aiAnalysisRevoked,
              let previous = consent.records.last else { return nil }
        return ConsentRecord(confirmedAt: confirmedAt, channel: previous.channel, reason: reason,
            noticeVersion: previous.noticeVersion,
            scopes: reason == .aiAnalysisGranted ? [.recording, .transcription, .aiAnalysis] : [.recording, .transcription],
            purpose: previous.purpose, controller: previous.controller, retentionDays: previous.retentionDays,
            audioOffset: audioPosition)
    }

    /// Audiostelle für eine neue Einwilligung (Person kommt oder Umfangsänderung).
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
        pendingConsentReason = nil
        // Keep playback on the active recording session throughout stopping/adoption.
        // No suspension between deactivation, release and the terminal phase.
        AudioSessionCoordinator.shared.deactivate(audioLease)
        AudioSessionCoordinator.shared.release(audioLease); audioLease = nil
        phase = .finished
    }

    // MARK: Nutzeraktionen im Live-Stand

    func confirmDone(_ id: String) { if live.confirmDone(id) { checkpoint() } }
    func discard(_ id: String) { if live.discard(id) { checkpoint() } }
    func rejectAnswer(_ id: String) { if live.rejectAnswer(id) { checkpoint() } }
    public func adoptTarget(_ id: String) -> (blockID: String, title: String)? { live.adoptTarget(id) }
    public func adoptBlockReason(_ id: String) -> StandAdoptBlockReason? { live.adoptBlockReason(id) }
    func adoptRecommendation(_ id: String) { if live.adoptRecommendation(id) { checkpoint() } }
    func discardRecommendation(_ id: String) { if live.discardRecommendation(id) { checkpoint() } }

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

    func time(of segmentId: String) -> Double? { segments.first { standEqual($0.id, LiveSegment.baseId(segmentId)) }?.start }

    // MARK: Intern

    private func receive(_ u: LiveCapture.Update) {
        if !u.finals.isEmpty {
            if let transcription { transcription.collect(u.finals, into: &segments) }
            volatile = ""; checkpoint()
        } else { volatile = u.volatile }
        if catchUpRequested { heartbeat(catchUp: true) }
    }

    private func receiveRefinement(_ range: LiveRefinementRange, _ lines: [LiveSegment]) {
        if catchUpInFlight { catchUpRequested = true }
        tickTask?.cancel()
        transcription?.refine(range, lines: lines, live: &live, segments: &segments)
        checkpoint()
        if catchUpRequested { heartbeat(catchUp: true) }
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

    /// Lebenszyklus gehört der Sitzung, nicht dem Vollbild. Aufnahme/Transkription
    /// laufen weiter; das Apple-Systemmodell holt beim Aktivwerden sofort nach.
    func scene(active: Bool) {
        clock()
        if active { catchUpRequested = true; heartbeat(catchUp: true) }
        else { tickTask?.cancel(); checkpoint() }
    }

    private func heartbeat(catchUp: Bool = false) {
        guard phase == .recording else { return }
        let catchUp = catchUp || catchUpRequested
        // Nur Abschnitte, für die zur jeweiligen Audiostelle eine KI-Einwilligung vorliegt.
        let pending = segments.filter { $0.end > Double(live.processed_through) / 1000 && consent.allows(.aiAnalysis, from: $0.start, to: $0.end) }
        // Ist die Erkennung noch im Rückstand, bleibt die Anforderung bis zum
        // nächsten finalen/refinierten Segment bestehen.
        if pending.isEmpty { return }
        let words = pending.reduce(0) { $0 + $1.text.split(separator: " ").count }
        let decision = policy.decide(now: seconds, lastRun: catchUp ? nil : lastTickAudio,
                                     newWords: catchUp && !pending.isEmpty ? policy.words : words, running: tickTask != nil,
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
            catchUpRequested = false
            catchUpInFlight = catchUp
            let version = consent.version
            tickTask = Task { [weak self] in
                guard let self else { return }
                let applied = await self.tick(pending: pending, consentVersion: version)
                self.tickTask = nil
                self.catchUpInFlight = false
                // Ein großer Rückstand braucht ggf. mehrere Tokenbudgets. Fehler
                // werden nicht in einer schnellen Wiederholungsschleife versucht.
                if self.catchUpRequested || (catchUp && applied) { self.heartbeat(catchUp: true) }
            }
        }
    }

    private func tick(pending: [LiveSegment], consentVersion: Int) async -> Bool {
        lastTickAudio = seconds
        let transcriptVersion = live.transcript_version
        let calendarRevision = calendarTakeover?.revision
        // Gezielt ältere Belege: Segmente, auf die offene Einträge verweisen.
        let wanted = Set(live.blocks.flatMap(\.items).filter { ["open", "answer_proposed"].contains($0.status) }
            .flatMap { $0.evidence.map { LiveSegment.baseId($0.segment_id) } })
        let older = segments.filter { wanted.contains($0.id) && $0.end <= Double(live.processed_through) / 1000 && consent.allows(.aiAnalysis, from: $0.start, to: $0.end) }.suffix(12)
        do {
            let (delta, prompt) = try await LiveSummarizer.tick(state: live, pending: pending, older: Array(older), calendar: calendarTakeover)
            // Einwilligung inzwischen geändert oder Takt abgebrochen: Ergebnis verwerfen.
            guard !Task.isCancelled, phase == .recording || phase == .paused else { return false }
            guard transcriptVersion == live.transcript_version else { return false }
            guard calendarRevision == calendarTakeover?.revision else { return false }
            guard consentVersion == consent.version, aiAllowed else { aiStatus = "KI-Takt verworfen (Einwilligung geändert)"; return false }
            let before = live.processed_through
            _ = try live.apply(delta, segments: prompt.segments)
            lastTick = Date(); aiStatus = ""
            checkpoint()
            return live.processed_through > before
        } catch {
            aiStatus = "KI-Takt übersprungen"
            return false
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
        if let calendarTakeover { s.calendarOrigin = calendarTakeover.origin }
        s = s.localCalendarSafeSnapshot()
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
        // Nur das explizite save() darf den noch vorläufigen Einwilligungsnachweis
        // schreiben. Späte Transkriptergebnisse dürfen dessen Fehler nicht überholen.
        guard consentCheckpoint.requestCheckpoint() else { return }
        guard phase != .savingConsent else { return }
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

/// Small views observe this object, never the transcript or level publisher.
/// Phase/presentation changes publish immediately so pause/end are visible at once.
/// Only duration-only updates are limited to one per second; finished flushes the
/// latest duration in the same snapshot, bypassing that limit.
@MainActor
final class LiveMeetingStatus: ObservableObject {
    struct Snapshot: Equatable, Sendable {
        var phase: LiveMeetingModel.Phase = .idle
        var isMinimized = false
        var durationSeconds = 0
        var isRunning: Bool { phase != .idle && phase != .finished }
    }

    @Published private(set) var snapshot = Snapshot()
    private var throttle = LiveDurationThrottle()

    func reset(isMinimized: Bool) {
        throttle = LiveDurationThrottle()
        publish(Snapshot(isMinimized: isMinimized))
    }

    func setPhase(_ phase: LiveMeetingModel.Phase) {
        var next = snapshot
        next.phase = phase
        if phase == .finished { next.durationSeconds = throttle.flush() }
        publish(next)
    }

    func setMinimized(_ minimized: Bool) {
        var next = snapshot
        next.isMinimized = minimized
        publish(next)
    }

    func updateDuration(_ duration: Double) {
        guard let seconds = throttle.update(duration, now: ProcessInfo.processInfo.systemUptime) else { return }
        var next = snapshot
        next.durationSeconds = seconds
        publish(next)
    }

    private func publish(_ next: Snapshot) {
        if snapshot != next { snapshot = next }
    }
}

/// Appweiter Besitzer außerhalb des fullScreenCover. Schließen/Verkleinern beendet
/// keine Aufnahme. Der vorhandene activeId-Wächter schützt auch gegen ein paralleles
/// Diktat; Wiederanlauf übernimmt ausschließlich verwaiste Dateien wie bisher.
@MainActor
final class LiveMeetingSessionStore: ObservableObject {
    @Published private(set) var model: LiveMeetingModel?
    @Published var isPresented = false { didSet { status.setMinimized(!isPresented) } }
    let status = LiveMeetingStatus()
    /// Inert memory cache. No CalendarReader/EventKit store is owned here.
    let calendarSuggestions = CalendarCurrentSuggestions()
    private let finish: LiveMeetingModel.Finish
    private var observation: AnyCancellable?
    private var durationObservation: AnyCancellable?
    private var activation: AnyCancellable?

    init(finish: @escaping LiveMeetingModel.Finish) {
        self.finish = finish
        // Auch wenn ein anderer Reiter sichtbar ist, gehört das Nachholen der Sitzung.
        activation = NotificationCenter.default.publisher(for: UIApplication.didBecomeActiveNotification)
            .sink { [weak self] _ in
                Task { @MainActor [weak self] in self?.scene(active: true) }
            }
    }

    var isRunning: Bool { model?.isRunning == true }
    var duration: Double { model?.audioPosition ?? 0 }

    func present() {
        guard LiveMeetingModel.activeId == nil || isRunning else { return }
        if model == nil || model?.phase == .finished {
            let next = LiveMeetingModel(finish: finish)
            model = next
            status.reset(isMinimized: !isPresented)
            observation = next.$phase.removeDuplicates().sink { [weak self] phase in
                self?.status.setPhase(phase)
                self?.objectWillChange.send()
            }
            durationObservation = next.$seconds.sink { [weak self] seconds in
                self?.status.updateDuration(seconds)
            }
        }
        if model?.phase == .idle { model?.cancelPreparation() }
        isPresented = true
    }

    func minimize() { isPresented = false }

    /// Called only after a deliberate appointment selection and field grants.
    func presentCalendarMeeting(_ event: CalendarEvent, permissions: CalendarSharingPermissions) {
        guard !isRunning, LiveMeetingModel.activeId == nil else { return }
        present()
        model?.prepareCalendarMeeting(event, permissions: permissions)
    }

    func returnToMeeting() {
        guard isRunning else { return }
        isPresented = true
        scene(active: true)
    }

    func scene(active: Bool) {
        if active { calendarSuggestions.invalidate() }
        guard let model, model.isRunning else { return }
        model.scene(active: active)
    }
}
