import XCTest
@testable import VoiceCore

@MainActor
final class CalendarAgendaTests: XCTestCase {
    private var calendar: Calendar {
        var value = Calendar(identifier: .gregorian)
        value.timeZone = TimeZone(identifier: "Europe/Berlin")!
        return value
    }
    /// 07.12.2026 14:00 MEZ.
    private var now: Date { calendar.date(from: DateComponents(year: 2026, month: 12, day: 7, hour: 14))! }

    private func event(_ id: String, start: TimeInterval, minutes: Double = 30) -> CalendarEvent {
        CalendarEvent(id: id, title: "TEST " + id, start: now.addingTimeInterval(start),
                      end: now.addingTimeInterval(start + minutes * 60))
    }

    func testRangesMeetAtNowAndSpanThirtyDays() throws {
        let upcoming = try XCTUnwrap(CalendarListRange.upcoming.interval(relativeTo: now, calendar: calendar))
        let past = try XCTUnwrap(CalendarListRange.past.interval(relativeTo: now, calendar: calendar))
        XCTAssertEqual(upcoming.start, now)
        XCTAssertEqual(past.end, now)
        XCTAssertEqual(upcoming.end, calendar.date(from: DateComponents(year: 2027, month: 1, day: 7)))
        XCTAssertEqual(past.start, calendar.date(from: DateComponents(year: 2026, month: 11, day: 7)))
        XCTAssertEqual(CalendarListRange.allCases.map(\.title), ["Anstehend", "Vergangen"])
    }

    func testRunningEventStaysUpcomingUntilItEnds() {
        let running = event("läuft", start: -600)
        let ended = event("vorbei", start: -1_800)
        XCTAssertTrue(CalendarListRange.upcoming.contains(running, now: now))
        XCTAssertFalse(CalendarListRange.past.contains(running, now: now))
        XCTAssertTrue(CalendarListRange.past.contains(ended, now: now), "Endet genau jetzt: vergangen")
        XCTAssertFalse(CalendarListRange.upcoming.contains(ended, now: now))
    }

    func testOrderPutsTheNearestFirstInBothDirections() {
        let values = [event("c", start: 7_200), event("a", start: -7_200), event("b", start: 600), event("z", start: -90_000),
                      event("b2", start: 600)]
        XCTAssertEqual(CalendarListRange.upcoming.ordered(values, now: now).map(\.id), ["b", "b2", "c"])
        XCTAssertEqual(CalendarListRange.past.ordered(values, now: now).map(\.id), ["a", "z"])
    }

    func testOpeningAndLoadingNeverAsksAndNeverReadsWithoutFullAccess() {
        for state in [CalendarAccessState.notDetermined, .denied, .restricted, .writeOnly, .unknown] {
            let store = AgendaStore(access: state)
            store.values = [event("geheim", start: 600)]
            let agenda = CalendarAgenda(store: store)
            for range in CalendarListRange.allCases {
                XCTAssertEqual(agenda.snapshot(range, now: now, calendar: calendar), CalendarAgendaSnapshot(access: state))
            }
            XCTAssertEqual(store.requestCount, 0, "\(state)")
            XCTAssertEqual(store.readCount, 0, "\(state)")
        }
    }

    func testFullAccessShowsOnlyTheChosenRange() {
        let store = AgendaStore(access: .fullAccess)
        store.values = [event("später", start: 3_600), event("läuft", start: -600), event("vorbei", start: -7_200)]
        let agenda = CalendarAgenda(store: store)
        XCTAssertEqual(agenda.snapshot(.upcoming, now: now, calendar: calendar).events.map(\.id), ["läuft", "später"])
        XCTAssertEqual(agenda.snapshot(.past, now: now, calendar: calendar).events.map(\.id), ["vorbei"])
        XCTAssertEqual(store.requestCount, 0)
    }

    func testRequestHappensOnlyThroughTheUserAction() async {
        let store = AgendaStore(access: .notDetermined)
        store.values = [event("termin", start: 600)]
        let agenda = CalendarAgenda(store: store)
        XCTAssertTrue(agenda.snapshot(.upcoming, now: now, calendar: calendar).events.isEmpty)
        let succeeded = await agenda.requestAccessFromUserAction()
        XCTAssertTrue(succeeded)
        XCTAssertEqual(store.requestCount, 1)
        XCTAssertEqual(store.readCount, 0, "Die Anfrage liest nichts")
        XCTAssertEqual(agenda.snapshot(.upcoming, now: now, calendar: calendar).events.map(\.id), ["termin"])
    }

    func testDeclineIsNoErrorAndDeniedIsNotAskedAgain() async {
        let store = AgendaStore(access: .notDetermined)
        store.requestResult = .denied
        let agenda = CalendarAgenda(store: store)
        let first = await agenda.requestAccessFromUserAction()
        XCTAssertTrue(first)
        XCTAssertEqual(agenda.access, .denied)
        let second = await agenda.requestAccessFromUserAction()
        XCTAssertTrue(second)
        XCTAssertEqual(store.requestCount, 1, "Abgelehnt führt in die Einstellungen, nicht in einen zweiten Dialog")
    }

    func testSystemFailureOnRequestIsReported() async {
        let store = AgendaStore(access: .notDetermined)
        store.requestFails = true
        let agenda = CalendarAgenda(store: store)
        let succeeded = await agenda.requestAccessFromUserAction()
        XCTAssertFalse(succeeded)
        XCTAssertFalse(agenda.isRequestingAccess)
        XCTAssertEqual(agenda.access, .notDetermined)
    }

    func testRevocationEmptiesTheNextSnapshot() {
        let store = AgendaStore(access: .fullAccess)
        store.values = [event("termin", start: 600)]
        let agenda = CalendarAgenda(store: store)
        XCTAssertEqual(agenda.snapshot(.upcoming, now: now, calendar: calendar).events.count, 1)
        store.access = .denied
        XCTAssertEqual(agenda.snapshot(.upcoming, now: now, calendar: calendar), CalendarAgendaSnapshot(access: .denied))
        store.access = .fullAccess
        store.revokeDuringRead = true
        XCTAssertEqual(agenda.snapshot(.upcoming, now: now, calendar: calendar), CalendarAgendaSnapshot(access: .denied),
                       "Während des Lesens entzogen: nichts bleibt stehen")
    }

    /// Wie der Tipp auf den Kalender-Knopf: ein Leseversuch im Fenster des Vorschlags; ein Lesefehler bleibt ohne Folge.
    private func tap(_ cache: CalendarCurrentSuggestions, _ store: AgendaStore, drafts: [CalendarEvent],
                     action: CalendarSuggestionLoadAction = CalendarSuggestionLoadAction()) {
        try? cache.loadFromUserAction(action: action, reader: CalendarReader(store: store),
                                      in: CalendarAgenda.suggestionWindow(around: now), drafts: drafts, now: now)
    }

    func testSuggestionWindowCoversWhatRunsOrStartsSoonAndNeverAsks() {
        let store = AgendaStore(access: .fullAccess)
        store.values = [event("läuft", start: -600), event("gleich", start: 300), event("später", start: 7_200)]
        let cache = CalendarCurrentSuggestions()
        let action = CalendarSuggestionLoadAction()
        let draft = CalendarEvent(id: "draft:1", title: "TEST Entwurf", start: now.addingTimeInterval(120), end: now.addingTimeInterval(1_920))
        tap(cache, store, drafts: [draft], action: action)
        XCTAssertEqual(store.readCount, 1)
        XCTAssertEqual(store.requestCount, 0, "Laden fragt nie nach Zugriff")
        XCTAssertEqual(CalendarAgenda.suggestionWindow(around: now), DateInterval(start: now.addingTimeInterval(-900), end: now.addingTimeInterval(1_800)))
        XCTAssertEqual(cache.suggestions(at: now).map(\.id), ["draft:1", "gleich", "läuft"], "Nur was läuft oder gleich beginnt, das Nächste zuerst")
        // Dieselbe Aktion liest nicht noch einmal, auch nicht nach dem Verwerfen.
        cache.invalidate()
        tap(cache, store, drafts: [draft], action: action)
        XCTAssertEqual(store.readCount, 1)
        XCTAssertEqual(cache.suggestions(at: now), [])
        // Ein neuer Tipp ist eine neue Aktion.
        tap(cache, store, drafts: [])
        XCTAssertEqual(store.readCount, 2)
        XCTAssertEqual(cache.suggestions(at: now).map(\.id), ["gleich", "läuft"])
        XCTAssertEqual(cache.suggestions(at: now.addingTimeInterval(15 * 60)), [], "Nach 15 Minuten ist der Stand verfallen")
    }

    func testSuggestionsWithoutAccessKeepOnlyOwnDraftsAndAFailedReadLeavesNothing() {
        let draft = CalendarEvent(id: "draft:1", title: "TEST Entwurf", start: now.addingTimeInterval(-60), end: now.addingTimeInterval(1_740))
        let denied = AgendaStore(access: .denied)
        denied.values = [event("geheim", start: -600)]
        let cache = CalendarCurrentSuggestions()
        tap(cache, denied, drafts: [draft])
        XCTAssertEqual(denied.readCount, 0)
        XCTAssertEqual(denied.requestCount, 0)
        XCTAssertEqual(cache.suggestions(at: now).map(\.id), ["draft:1"])
        let failing = AgendaStore(access: .fullAccess)
        failing.readFails = true
        tap(cache, failing, drafts: [draft])
        XCTAssertEqual(cache.suggestions(at: now), [], "Ein fehlgeschlagenes Laden lässt keinen alten Stand stehen")
    }

    func testReadFailureIsFlaggedWithoutEvents() {
        let store = AgendaStore(access: .fullAccess)
        store.values = [event("termin", start: 600)]
        store.readFails = true
        let agenda = CalendarAgenda(store: store)
        XCTAssertEqual(agenda.snapshot(.upcoming, now: now, calendar: calendar),
                       CalendarAgendaSnapshot(access: .fullAccess, readFailed: true))
    }
}

private struct AgendaFailure: Error {}

@MainActor
private final class AgendaStore: CalendarEventStore {
    var access: CalendarAccessState
    var requestResult: CalendarAccessState = .fullAccess
    var requestCount = 0
    var readCount = 0
    var values: [CalendarEvent] = []
    var requestFails = false
    var readFails = false
    var revokeDuringRead = false

    init(access: CalendarAccessState) { self.access = access }

    func requestAccessFromUserAction() async throws {
        requestCount += 1
        if requestFails { throw AgendaFailure() }
        access = requestResult
    }

    func events(in window: DateInterval) throws -> [CalendarEvent] {
        readCount += 1
        if readFails { throw AgendaFailure() }
        if revokeDuringRead { access = .denied }
        return values
    }
}
