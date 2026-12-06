import XCTest
@testable import VoiceCore

@MainActor
final class CalendarTests: XCTestCase {
    private let start = Date(timeIntervalSince1970: 1_800_000_000)
    private var window: DateInterval { DateInterval(start: start, duration: 3_600) }

    private func event(_ id: String = "synthetic", offset: TimeInterval = 60) -> CalendarEvent {
        CalendarEvent(id: id, title: "Synthetische Planung", start: start.addingTimeInterval(offset),
                      end: start.addingTimeInterval(offset + 600), location: "Testraum",
                      participantNames: ["Testperson A", "Testperson B"], agenda: "Testagenda")
    }

    func testEventKitStatusMappingFailsClosedIncludingLegacyAuthorizedAlias() {
        let cases: [(Int, CalendarAccessState)] = [
            (0, .notDetermined), (1, .restricted), (2, .denied),
            (3, .fullAccess), (4, .writeOnly), (-1, .unknown), (99, .unknown)
        ]
        for (raw, expected) in cases {
            let state = CalendarAccessState(eventKitRawValue: raw)
            XCTAssertEqual(state, expected)
            XCTAssertEqual(state.canReadEvents, expected == .fullAccess)
        }
        // EventKit's deprecated authorized and fullAccess share raw value 3.
        XCTAssertTrue(CalendarAccessState(eventKitRawValue: 3).canReadEvents)
    }

    func testInitStatusAndListingNeverRequestAccess() throws {
        let store = FakeCalendarStore()
        let reader = CalendarReader(store: store)
        XCTAssertEqual(reader.access, .notDetermined)
        XCTAssertFalse(reader.isRequestingAccess)
        XCTAssertEqual(try reader.events(in: window), [])
        XCTAssertEqual(store.requestCount, 0)
        XCTAssertEqual(store.readCount, 0)
    }

    func testEveryUnreadableStateReturnsEmptyWithoutTouchingTheStore() throws {
        for state in [CalendarAccessState.notDetermined, .denied, .restricted, .writeOnly, .unknown] {
            let store = FakeCalendarStore(access: state)
            store.readError = SyntheticFailure.unavailable
            let reader = CalendarReader(store: store)
            XCTAssertEqual(try reader.events(in: window), [], "\(state)")
            XCTAssertEqual(store.readCount, 0)
            XCTAssertEqual(store.requestCount, 0)
        }
    }

    func testOwnDraftsRemainAvailableInEveryUnreadableState() throws {
        let draft = event("own-draft")
        for state in [CalendarAccessState.notDetermined, .denied, .restricted, .writeOnly, .unknown] {
            let store = FakeCalendarStore(access: state)
            XCTAssertEqual(try CalendarReader(store: store).events(in: window, drafts: [draft]), [draft])
            XCTAssertEqual(store.readCount, 0)
        }
    }

    func testOnlyUserActionRequestsFullAccessIncludingUpgradeFromWriteOnly() async throws {
        for state in [CalendarAccessState.notDetermined, .writeOnly] {
            let store = FakeCalendarStore(access: state)
            let reader = CalendarReader(store: store)
            try await reader.requestAccessFromUserAction()
            XCTAssertEqual(reader.access, .fullAccess)
            XCTAssertEqual(store.requestCount, 1)
            XCTAssertEqual(store.readCount, 0, "Der Dialog lädt keine Kalenderdaten")
            try await reader.requestAccessFromUserAction()
            XCTAssertEqual(store.requestCount, 1)
            XCTAssertFalse(reader.isRequestingAccess)
        }
    }

    func testDeniedRestrictedAndUnknownDoNotPromptAgain() async throws {
        for state in [CalendarAccessState.denied, .restricted, .unknown, .fullAccess] {
            let store = FakeCalendarStore(access: state)
            try await CalendarReader(store: store).requestAccessFromUserAction()
            XCTAssertEqual(store.requestCount, 0)
        }
    }

    func testDenialAndLaterSettingsRevocationAreNotAnErrorState() async throws {
        let store = FakeCalendarStore()
        store.requestResult = .denied
        let reader = CalendarReader(store: store)
        try await reader.requestAccessFromUserAction()
        XCTAssertEqual(reader.access, .denied)
        XCTAssertEqual(try reader.events(in: window), [])
        store.access = .fullAccess
        store.values = [event()]
        XCTAssertEqual(try reader.events(in: window), [event()])
        store.access = .denied
        XCTAssertEqual(reader.access, .denied)
        XCTAssertEqual(try reader.events(in: window), [])
        XCTAssertEqual(store.readCount, 1)
    }

    func testConcurrentUserActionsOnlyOpenOneRequestAndResetAfterFailure() async throws {
        let store = FakeCalendarStore()
        let reader = CalendarReader(store: store)
        store.duringRequest = {
            XCTAssertTrue(reader.isRequestingAccess)
            try await reader.requestAccessFromUserAction()
        }
        store.requestError = SyntheticFailure.unavailable
        do {
            try await reader.requestAccessFromUserAction()
            XCTFail("Synthetischer Systemfehler muss sichtbar bleiben")
        } catch { XCTAssertTrue(error is SyntheticFailure) }
        XCTAssertEqual(store.requestCount, 1)
        XCTAssertFalse(reader.isRequestingAccess)
        store.requestError = nil
        try await reader.requestAccessFromUserAction()
        XCTAssertEqual(store.requestCount, 2)
        XCTAssertEqual(reader.access, .fullAccess)
    }

    func testWindowIsForwardedAndResultsMergeSortAndRespectHalfOpenBounds() throws {
        let store = FakeCalendarStore(access: .fullAccess)
        let earlier = event("earlier", offset: 10)
        let later = event("later", offset: 120)
        let boundary = CalendarEvent(id: "boundary", title: "Test", start: window.end, end: window.end)
        let instant = CalendarEvent(id: "instant", title: "Test", start: start, end: start)
        store.values = [later, boundary, event("past", offset: -3_600), instant]
        let reader = CalendarReader(store: store)
        XCTAssertEqual(try reader.events(in: window, drafts: [earlier]), [instant, earlier, later])
        XCTAssertEqual(store.lastWindow, window)
        XCTAssertEqual(store.requestCount, 0)
        XCTAssertEqual(try reader.events(in: DateInterval(start: start, duration: 0)), [])
        XCTAssertEqual(store.readCount, 1)
    }

    func testReadErrorsAreNotConfusedWithMissingAuthorization() {
        let store = FakeCalendarStore(access: .fullAccess)
        store.readError = SyntheticFailure.unavailable
        XCTAssertThrowsError(try CalendarReader(store: store).events(in: window))
    }

    func testAllDayAndTimedMidnightEventsRemainDistinctThroughTheStore() throws {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = try XCTUnwrap(TimeZone(identifier: "Europe/Berlin"))
        let midnight = try XCTUnwrap(calendar.date(from: DateComponents(year: 2026, month: 3, day: 29)))
        let day = try XCTUnwrap(CalendarTimeWindow.today.interval(relativeTo: midnight, calendar: calendar))
        // Identical bounds (a 23-hour civil day) cannot determine all-day status.
        let allDay = CalendarEvent(id: "all-day", title: "Test", start: day.start, end: day.end, isAllDay: true)
        let timed = CalendarEvent(id: "timed-midnight", title: "Test", start: day.start, end: day.end)
        let store = FakeCalendarStore(access: .fullAccess)
        store.values = [timed, allDay]
        let rows = try CalendarReader(store: store).events(in: day)
        XCTAssertEqual(rows, [allDay, timed])
        XCTAssertEqual(rows.map(\.isAllDay), [true, false])
        XCTAssertEqual(store.lastWindow, day)
        XCTAssertEqual(store.requestCount, 0)
    }

    func testRevocationDuringReadDiscardsValuesAndKeepsDrafts() throws {
        let store = FakeCalendarStore(access: .fullAccess)
        store.values = [event()]
        store.revokeDuringRead = true
        let draft = event("own-draft")
        XCTAssertEqual(try CalendarReader(store: store).events(in: window, drafts: [draft]), [draft])
    }

    func testTodayUpcomingAndPastUseLocalDaysAcrossDaylightSaving() throws {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = try XCTUnwrap(TimeZone(identifier: "Europe/Berlin"))
        let now = try XCTUnwrap(calendar.date(from: DateComponents(year: 2026, month: 3, day: 29, hour: 12)))
        let today = try XCTUnwrap(CalendarTimeWindow.today.interval(relativeTo: now, calendar: calendar))
        let upcoming = try XCTUnwrap(CalendarTimeWindow.upcoming.interval(relativeTo: now, calendar: calendar))
        let past = try XCTUnwrap(CalendarTimeWindow.past.interval(relativeTo: now, calendar: calendar))
        XCTAssertEqual(today.duration, 23 * 3_600)
        XCTAssertEqual(upcoming.start, today.end)
        XCTAssertEqual(past.end, today.start)
        XCTAssertEqual(calendar.dateComponents([.day], from: upcoming.start, to: upcoming.end).day, 30)
        XCTAssertEqual(calendar.dateComponents([.day], from: past.start, to: past.end).day, 30)
    }

    func testSharingDefaultsExposeNoFieldsAndNoCalendarIdentifiers() {
        let value = event()
        XCTAssertEqual(value.conversationFields(), CalendarEventFields())
        XCTAssertEqual(value.modelFields(), CalendarEventFields())
    }

    func testEachFieldRequiresItsOwnPermissionAndPurpose() {
        let value = event()
        let fields: [WritableKeyPath<CalendarFieldPermissions, Bool>] = [
            \.title, \.time, \.location, \.participants, \.agenda
        ]
        let expected = [
            CalendarEventFields(title: value.title),
            CalendarEventFields(start: value.start, end: value.end, isAllDay: value.isAllDay),
            CalendarEventFields(location: value.location),
            CalendarEventFields(participantNames: value.participantNames),
            CalendarEventFields(agenda: value.agenda)
        ]
        for (index, field) in fields.enumerated() {
            var permissions = CalendarSharingPermissions()
            permissions.conversation[keyPath: field] = true
            XCTAssertEqual(value.conversationFields(using: permissions), expected[index])
            XCTAssertEqual(value.modelFields(using: permissions), CalendarEventFields())
            permissions.model[keyPath: field] = true
            XCTAssertEqual(value.modelFields(using: permissions), expected[index])
            permissions.conversation[keyPath: field] = false
            XCTAssertEqual(value.conversationFields(using: permissions), CalendarEventFields())
            XCTAssertEqual(value.modelFields(using: permissions), CalendarEventFields())
        }
    }

    func testModelCannotUsePermissionForADifferentFieldAndNewOperationsDefaultToOff() {
        var permissions = CalendarSharingPermissions()
        permissions.conversation.title = true
        permissions.model.participants = true
        XCTAssertEqual(event().modelFields(using: permissions), CalendarEventFields())
        permissions.model.title = true
        XCTAssertEqual(event().modelFields(using: permissions), CalendarEventFields(title: event().title))
        // Freigaben werden nicht am Reader/global gespeichert; ein neuer Vorgang startet leer.
        XCTAssertEqual(event("another").modelFields(), CalendarEventFields())
    }

    func testAllDayStatusRequiresTimePermissionForEachPurpose() {
        for isAllDay in [false, true] {
            let value = CalendarEvent(id: "synthetic", title: "Test", start: start, end: window.end, isAllDay: isAllDay)
            var permissions = CalendarSharingPermissions()
            XCTAssertEqual(value.conversationFields(), CalendarEventFields())
            XCTAssertEqual(value.modelFields(), CalendarEventFields())
            let times = CalendarEventFields(start: value.start, end: value.end, isAllDay: isAllDay)
            permissions.conversation.time = true
            XCTAssertEqual(value.conversationFields(using: permissions), times)
            XCTAssertEqual(value.modelFields(using: permissions), CalendarEventFields())
            permissions.model.time = true
            XCTAssertEqual(value.modelFields(using: permissions), times)
            permissions.conversation.time = false
            XCTAssertEqual(value.conversationFields(using: permissions), CalendarEventFields())
            XCTAssertEqual(value.modelFields(using: permissions), CalendarEventFields())
        }
    }
}

private enum SyntheticFailure: Error { case unavailable }

@MainActor
private final class FakeCalendarStore: CalendarEventStore {
    var access: CalendarAccessState
    var requestResult: CalendarAccessState = .fullAccess
    var requestCount = 0
    var readCount = 0
    var values: [CalendarEvent] = []
    var lastWindow: DateInterval?
    var readError: SyntheticFailure?
    var requestError: SyntheticFailure?
    var revokeDuringRead = false
    var duringRequest: (@MainActor () async throws -> Void)?

    init(access: CalendarAccessState = .notDetermined) { self.access = access }

    func requestAccessFromUserAction() async throws {
        requestCount += 1
        try await duringRequest?()
        if let requestError { throw requestError }
        access = requestResult
    }

    func events(in window: DateInterval) throws -> [CalendarEvent] {
        readCount += 1
        lastWindow = window
        if let readError { throw readError }
        if revokeDuringRead { access = .denied }
        return values
    }
}
