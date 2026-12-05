import XCTest
@testable import VoiceCore

@MainActor
final class CalendarTakeoverTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)
    private func event(allDay: Bool = false) -> CalendarEvent {
        CalendarEvent(id: "device:synthetic-private-id", title: "Nur Gesprächstitel", start: now,
                      end: now.addingTimeInterval(600), isAllDay: allDay, location: "Nur Gesprächsraum",
                      participantNames: ["Synthetische Person"], agenda: "Freigegebene Modellagenda")
    }
    private func session() -> LiveMeetingSession {
        LiveMeetingSession(id: UUID(), title: "", startedAt: now, consent: ConsentLog(),
                           live: LiveStandV2(), segments: [], notes: "Eigene Notiz", seconds: 0)
    }
    private var permissions: CalendarSharingPermissions {
        .init(conversation: .init(title: true, time: true, location: true, participants: true, agenda: true),
              model: .init(agenda: true))
    }
    private var segments: [LiveSegment] { [.init(id: "a1", start: 0, end: 5, text: "Synthetisch gesprochen.")] }

    func testCancelledPreparationLeavesNoCalendarContextForOrdinaryStart() {
        var preparation = CalendarMeetingPreparation()
        var title = ""
        var live = LiveStandV2()
        preparation.prepare(event(), permissions: permissions, title: &title, live: &live)
        let appointmentID = preparation.takeover?.appointmentID
        XCTAssertEqual(title, "Nur Gesprächstitel")
        XCTAssertEqual(preparation.takeover?.conversationFields.participantNames, ["Synthetische Person"])
        XCTAssertNotNil(preparation.takeover?.modelContext)
        var prepared = session()
        preparation.takeover?.install(in: &prepared)
        live = prepared.live
        XCTAssertEqual(live.agenda.count, 1)

        preparation.discard(title: &title, live: &live)
        XCTAssertNil(preparation.takeover, "Auswahl und sämtliche Freigaben müssen verfallen")
        XCTAssertEqual(title, "")
        var ordinary = session()
        ordinary.title = title; ordinary.live = live
        ordinary.participantNames = preparation.takeover?.conversationFields.participantNames
        preparation.takeover?.install(in: &ordinary)
        XCTAssertNil(ordinary.calendarOrigin)
        XCTAssertNil(ordinary.participantNames)
        XCTAssertTrue(ordinary.live.agenda.isEmpty)
        XCTAssertNil(CalendarTakeoverPrompt.build(state: live, pending: segments,
            context: preparation.takeover?.modelContext).input.range(of: "Freigegebene Modellagenda"))

        // A subsequent selection also starts with default-deny grants and a new identity.
        preparation.prepare(event(), permissions: .init(), title: &title, live: &live)
        XCTAssertNotEqual(preparation.takeover?.appointmentID, appointmentID)
        XCTAssertEqual(title, "")
        XCTAssertNil(preparation.takeover?.conversationFields.participantNames)
        XCTAssertNil(preparation.takeover?.modelContext)
    }

    func testCalendarWithdrawalWaitsForConsentSettlementIncludingFailedCandidate() async throws {
        for fails in [true, false] {
            let start = ConsentRecord(confirmedAt: now, channel: .app, reason: .start,
                scopes: [.recording, .transcription], purpose: "Synthetische Besprechung",
                controller: "Testperson", retentionDays: 30)
            let flow = try RecordingFlow(start: start)
            let takeover = CalendarMeetingTakeover(event: event(), permissions: permissions)
            var protection = LiveConsentCheckpoint()
            var current = session()
            current.consent = flow.gate.log
            takeover.install(in: &current)
            let disk = FakePersistence()
            disk.save(current)
            let gate = FakeGate()
            try flow.requestScopeChange(aiAnalysis: true, at: 5)
            let record = ConsentRecord(confirmedAt: now.addingTimeInterval(5), channel: .app,
                reason: .aiAnalysisGranted, scopes: [.recording, .transcription, .aiAnalysis],
                purpose: start.purpose, controller: start.controller, retentionDays: 30, audioOffset: 5)
            let transaction = Task { @MainActor in
                await flow.confirmScopeChange(record, persist: { candidate in
                    protection.beginConsent()
                    current.consent = candidate.log
                    try await disk.saveAfterGate(current, gate: gate, fails: fails)
                }, settled: { settled, failure in
                    // Same ordering as the model: restore the authoritative log first.
                    current.consent = settled.log
                    XCTAssertEqual(failure != nil, fails)
                    if protection.endConsent() { disk.save(current) }
                }, stop: {})
            }
            await gate.waitUntilSuspended()
            takeover.updatePermissions(.init(), in: &current)
            if protection.requestCheckpoint() { disk.save(current) }
            XCTAssertNil(takeover.modelContext, "Widerruf wirkt vor Ende der Consent-Sicherung")
            XCTAssertEqual(current.title, "")
            XCTAssertNil(current.participantNames)
            XCTAssertTrue(current.live.agenda.isEmpty)
            XCTAssertEqual(disk.latest?.consent.records.count, 1, "Kein zweiter Snapshot des Kandidaten")
            gate.release()
            await transaction.value
            XCTAssertEqual(disk.latest?.consent.records.count, fails ? 1 : 2)
            if fails {
                XCTAssertTrue(disk.saved.allSatisfy { $0.consent.records.count == 1 },
                    "Der gescheiterte Kandidat darf in keinem Plattenstand vorkommen")
            }
            XCTAssertEqual(disk.latest?.consent.allows(.aiAnalysis, at: 5), !fails)
            XCTAssertEqual(flow.gate.log.records.count, fails ? 1 : 2)
            XCTAssertEqual(disk.latest?.title, "")
            XCTAssertNil(disk.latest?.participantNames)
            XCTAssertTrue(disk.latest?.live.agenda.isEmpty == true)
            XCTAssertTrue(protection.requestCheckpoint(), "Schranke nach beiden Ausgängen wieder offen")
            XCTAssertFalse(protection.endConsent(), "Nachgeholte Sicherung nur einmal anfordern")
        }
    }

    func testTakeoverPrefillsTitleNamesAndAgendaWithoutRawIdentifier() throws {
        let takeover = CalendarMeetingTakeover(event: event(), permissions: permissions)
        var s = session()
        takeover.install(in: &s)
        XCTAssertEqual(takeover.conversationFields.title, "Nur Gesprächstitel")
        XCTAssertEqual(s.title, takeover.conversationFields.title)
        XCTAssertEqual(s.participantNames, ["Synthetische Person"])
        XCTAssertEqual(s.live.agenda.first?.title, "Freigegebene Modellagenda")
        XCTAssertEqual(s.live.agenda.first?.appointment_id, takeover.appointmentID)
        s.live.agenda[0].status = "covered"
        XCTAssertEqual(s.localCalendarSafeSnapshot().live.agenda.first?.status, "covered")
        let data = try JSONEncoder().encode(s.localCalendarSafeSnapshot())
        XCTAssertFalse(String(decoding: data, as: UTF8.self).contains("device:synthetic-private-id"))
        XCTAssertNotNil(s.calendarOrigin)
    }

    func testFakeSummarizerCapturesOnlyModelProjectionAndNoConversationOnlyFields() {
        let takeover = CalendarMeetingTakeover(event: event(), permissions: permissions)
        let summarizer = FakeSummarizer()
        summarizer.capture(takeover, state: LiveStandV2(), segments: segments)
        XCTAssertTrue(summarizer.inputs[0].contains("Freigegebene Modellagenda"))
        for secret in ["Nur Gesprächstitel", "Nur Gesprächsraum", "Synthetische Person", "device:synthetic-private-id"] {
            XCTAssertFalse(summarizer.inputs[0].contains(secret), secret)
        }
    }

    func testRevocationDuringRecordingInvalidatesLeaseClearsDerivedStateAndSavedCopy() throws {
        let takeover = CalendarMeetingTakeover(event: event(), permissions: permissions)
        let persistence = FakePersistence()
        let summarizer = FakeSummarizer()
        var s = session()
        takeover.install(in: &s)
        let revision = takeover.revision
        takeover.noteModelUse()
        s.calendarOrigin = takeover.origin
        s.live.summary = "Aus Kalender erzeugter alter Kontext"
        persistence.save(s)
        var revoked = permissions
        revoked.model = .init()
        takeover.updatePermissions(revoked, in: &s)
        persistence.save(s)
        XCTAssertFalse(takeover.accepts(revision: revision))
        XCTAssertNil(takeover.modelContext)
        XCTAssertTrue(s.live.summary.isEmpty)
        XCTAssertEqual(s.live.agenda.count, 1, "Gesprächsfreigabe bleibt bestehen")
        summarizer.capture(takeover, state: s.live, segments: segments)
        XCTAssertFalse(summarizer.inputs[0].contains("Freigegebene Modellagenda"))
        XCTAssertFalse(summarizer.inputs[0].contains("alter Kontext"))
        XCTAssertEqual(persistence.latest?.live.summary, "")
        revoked.conversation = .init()
        takeover.updatePermissions(revoked, in: &s)
        persistence.save(s)
        let encoded = String(decoding: try JSONEncoder().encode(persistence.latest), as: UTF8.self)
        for value in ["Nur Gesprächstitel", "Nur Gesprächsraum", "Synthetische Person", "Freigegebene Modellagenda"] {
            XCTAssertFalse(encoded.contains(value))
        }
        XCTAssertTrue(s.live.agenda.isEmpty)
        XCTAssertEqual(s.notes, "Eigene Notiz")
    }

    func testDefaultDenyLocalPersistenceArchiveAndTransferRemoveAllCalendarContents() throws {
        var denied = session()
        CalendarMeetingTakeover(event: event()).install(in: &denied)
        XCTAssertEqual(denied.title, "")
        XCTAssertNil(denied.participantNames)
        XCTAssertTrue(denied.live.agenda.isEmpty)
        let takeover = CalendarMeetingTakeover(event: event(), permissions: permissions)
        var s = session()
        takeover.install(in: &s)
        takeover.noteModelUse()
        s.calendarOrigin = takeover.origin
        s.live.summary = "Kalenderableitung"
        s.segments = segments
        let disk = FakePersistence()
        disk.save(s)
        let recovered = try JSONDecoder().decode(LiveMeetingSession.self, from: JSONEncoder().encode(disk.latest!))
        let clean = recovered.withoutCalendarForArchive()
        XCTAssertEqual(clean.title, "")
        XCTAssertNil(clean.participantNames)
        XCTAssertTrue(clean.live.agenda.isEmpty)
        XCTAssertEqual(clean.live.summary, "")
        XCTAssertEqual(clean.segments, segments)
        XCTAssertEqual(clean.notes, "Eigene Notiz")
        XCTAssertNil(clean.calendarOrigin)
        XCTAssertTrue(clean.calendarDerivedFieldsRemoved == true)
        let exported = String(decoding: try JSONEncoder().encode(clean), as: UTF8.self)
        for value in ["Nur Gesprächstitel", "Nur Gesprächsraum", "Synthetische Person", "Freigegebene Modellagenda", "Kalenderableitung"] {
            XCTAssertFalse(exported.contains(value))
        }
    }

    func testDelayedFakeModelCannotSubmitStalePromptAfterRevocation() async {
        let takeover = CalendarMeetingTakeover(event: event(), permissions: permissions)
        let summarizer = FakeSummarizer()
        let gate = FakeGate()
        let pending = segments
        let task = Task { @MainActor in
            await summarizer.submitAfterGate(takeover, segments: pending, gate: gate)
        }
        await gate.waitUntilSuspended()
        var s = session()
        takeover.install(in: &s)
        var revoked = permissions
        revoked.model = .init()
        takeover.updatePermissions(revoked, in: &s)
        gate.release()
        let accepted = await task.value
        XCTAssertFalse(accepted)
        XCTAssertTrue(summarizer.inputs.isEmpty, "Widerruf vor Versand verwirft den vorbereiteten Prompt")
    }

    func testDelayedFakeModelResponseCannotReintroduceCalendarAfterRevocation() async {
        let takeover = CalendarMeetingTakeover(event: event(), permissions: permissions)
        let gate = FakeGate()
        var s = session()
        takeover.install(in: &s)
        let requestRevision = takeover.revision
        takeover.noteModelUse()
        let response = Task { @MainActor in
            await gate.suspend()
            return "Späte Kalenderableitung"
        }
        await gate.waitUntilSuspended()
        var revoked = permissions
        revoked.model = .init()
        takeover.updatePermissions(revoked, in: &s)
        gate.release()
        let lateSummary = await response.value
        if takeover.accepts(revision: requestRevision) { s.live.summary = lateSummary }
        XCTAssertEqual(s.live.summary, "")
        XCTAssertFalse(CalendarTakeoverPrompt.build(state: s.live, pending: segments, context: takeover.modelContext)
            .input.contains("Freigegebene Modellagenda"))
    }

    func testEveryFieldRequiresBothGatesAndPartialWithdrawalRebuildsPrompt() {
        let fields: [WritableKeyPath<CalendarFieldPermissions, Bool>] = [\.title, \.time, \.location, \.participants, \.agenda]
        for field in fields {
            var permissions = CalendarSharingPermissions()
            permissions.model[keyPath: field] = true
            let takeover = CalendarMeetingTakeover(event: event(), permissions: permissions)
            XCTAssertNil(takeover.modelContext, "Modellfreigabe allein erlaubt keine Übernahme")
            var s = session()
            permissions.conversation[keyPath: field] = true
            takeover.updatePermissions(permissions, in: &s)
            XCTAssertNotNil(takeover.modelContext)
            let revision = takeover.revision
            takeover.noteModelUse()
            s.live.summary = "Abgeleitet"
            permissions.conversation[keyPath: field] = false
            takeover.updatePermissions(permissions, in: &s)
            XCTAssertNil(takeover.modelContext)
            XCTAssertFalse(takeover.accepts(revision: revision))
            XCTAssertEqual(s.live.summary, "")
        }
    }

    func testEditedConsentTitleKeepsOriginAndBudgetIncludesCalendarContext() {
        let takeover = CalendarMeetingTakeover(event: event(), permissions: permissions)
        takeover.setTitleFromConsent("Bearbeiteter synthetischer Titel")
        var s = session()
        takeover.install(in: &s)
        XCTAssertEqual(s.title, "Bearbeiteter synthetischer Titel")
        XCTAssertEqual(s.withoutCalendarForArchive().title, "")
        let prompt = CalendarTakeoverPrompt.build(state: s.live, pending: segments, context: takeover.modelContext)
        XCTAssertTrue(prompt.fits)
        XCTAssertFalse(prompt.input.contains("Bearbeiteter synthetischer Titel"))
    }

    func testSuggestionWindowBoundariesExpiryAllDayAndNoStoreReadAtStartup() throws {
        let store = FakeStore(values: [event(), event(allDay: true)])
        let reader = CalendarReader(store: store)
        let cache = CalendarCurrentSuggestions()
        XCTAssertTrue(cache.suggestions(at: now).isEmpty)
        XCTAssertEqual(store.reads, 0)
        XCTAssertEqual(store.requests, 0)
        try cache.loadFromUserAction(reader: reader, in: DateInterval(start: now.addingTimeInterval(-3600), duration: 7200), now: now)
        XCTAssertEqual(store.reads, 1)
        XCTAssertEqual(cache.suggestions(at: now).count, 1)
        XCTAssertTrue(cache.suggestions(at: now.addingTimeInterval(900)).isEmpty, "TTL-Obergrenze exklusiv")
        XCTAssertTrue(cache.suggestions(at: now.addingTimeInterval(-1)).isEmpty)
        XCTAssertTrue(CalendarCurrentSuggestions.isCurrent(event(), at: now.addingTimeInterval(-600)))
        XCTAssertFalse(CalendarCurrentSuggestions.isCurrent(event(), at: now.addingTimeInterval(-601)))
        XCTAssertTrue(CalendarCurrentSuggestions.isCurrent(event(), at: now.addingTimeInterval(1499)))
        XCTAssertFalse(CalendarCurrentSuggestions.isCurrent(event(), at: now.addingTimeInterval(1500)))
        XCTAssertEqual(store.reads, 1, "Vorschlag/Start liest nur den Zwischenstand")
        cache.invalidate()
        XCTAssertTrue(cache.suggestions(at: now).isEmpty)
    }

    func testSuggestionReloadFailureOrAccessRevocationDiscardsPreviousCache() throws {
        let store = FakeStore(values: [event()])
        let reader = CalendarReader(store: store)
        let cache = CalendarCurrentSuggestions()
        let window = DateInterval(start: now, duration: 3600)
        try cache.loadFromUserAction(reader: reader, in: window, now: now)
        store.access = .denied
        try cache.loadFromUserAction(reader: reader, in: window, now: now)
        XCTAssertTrue(cache.suggestions(at: now).isEmpty)
        XCTAssertEqual(store.reads, 1)
        store.access = .fullAccess
        try cache.loadFromUserAction(reader: reader, in: window, now: now)
        store.fails = true
        XCTAssertThrowsError(try cache.loadFromUserAction(reader: reader, in: window, now: now))
        XCTAssertTrue(cache.suggestions(at: now).isEmpty)
    }

    @MainActor private final class FakeSummarizer {
        var inputs: [String] = []
        func capture(_ takeover: CalendarMeetingTakeover, state: LiveStandV2, segments: [LiveSegment]) {
            inputs.append(CalendarTakeoverPrompt.build(state: state, pending: segments, context: takeover.modelContext).input)
        }
        func submitAfterGate(_ takeover: CalendarMeetingTakeover, segments: [LiveSegment], gate: FakeGate) async -> Bool {
            let revision = takeover.revision
            let prompt = CalendarTakeoverPrompt.build(state: LiveStandV2(), pending: segments, context: takeover.modelContext)
            await gate.suspend()
            guard takeover.accepts(revision: revision) else { return false }
            takeover.noteModelUse()
            inputs.append(prompt.input)
            return true
        }
    }
    @MainActor private final class FakeGate {
        private var blocked: CheckedContinuation<Void, Never>?
        private var observer: CheckedContinuation<Void, Never>?
        func suspend() async {
            await withCheckedContinuation { continuation in
                blocked = continuation
                observer?.resume(); observer = nil
            }
        }
        func waitUntilSuspended() async {
            if blocked != nil { return }
            await withCheckedContinuation { observer = $0 }
        }
        func release() { blocked?.resume(); blocked = nil }
    }
    @MainActor private final class FakePersistence {
        var latest: LiveMeetingSession?
        var saved: [LiveMeetingSession] = []
        func save(_ session: LiveMeetingSession) {
            latest = session.localCalendarSafeSnapshot()
            saved.append(session.localCalendarSafeSnapshot())
        }
        func saveAfterGate(_ session: LiveMeetingSession, gate: FakeGate, fails: Bool) async throws {
            await gate.suspend()
            if fails { throw CocoaError(.fileWriteOutOfSpace) }
            save(session)
        }
    }
    @MainActor private final class FakeStore: CalendarEventStore {
        var access = CalendarAccessState.fullAccess
        var reads = 0
        var requests = 0
        var fails = false
        let values: [CalendarEvent]
        init(values: [CalendarEvent]) { self.values = values }
        func requestAccessFromUserAction() async throws { requests += 1 }
        func events(in window: DateInterval) throws -> [CalendarEvent] {
            reads += 1
            if fails { throw CancellationError() }
            return values
        }
    }
}
