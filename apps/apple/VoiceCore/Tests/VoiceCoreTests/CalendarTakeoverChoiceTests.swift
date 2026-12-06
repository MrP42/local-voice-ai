import XCTest
@testable import VoiceCore

final class CalendarTakeoverChoiceTests: XCTestCase {
    private let start = Date(timeIntervalSince1970: 1_800_000_000)

    private func event(location: String? = "TEST-Raum 1", names: [String] = ["Testperson A"], agenda: String? = "1. Punkt (10 min)", hasSchedule: Bool = true) -> CalendarEvent {
        CalendarEvent(id: "synthetic", title: "TEST Jour fixe", start: start, end: start.addingTimeInterval(3_600),
                      location: location, participantNames: names, agenda: agenda, hasSchedule: hasSchedule)
    }

    func testEverythingStartsOffAndNothingIsShared() {
        let choice = CalendarTakeoverChoice(event: event())
        XCTAssertEqual(choice.offered, CalendarTakeoverChoice.Field.allCases)
        XCTAssertEqual(choice.permissions, CalendarSharingPermissions())
        XCTAssertEqual(event().conversationFields(using: choice.permissions), CalendarEventFields())
        XCTAssertEqual(event().modelFields(using: choice.permissions), CalendarEventFields())
    }

    func testTakeOverAllCoversOfferedFieldsAndLeavesTheModelAlone() {
        var choice = CalendarTakeoverChoice(event: event(location: nil, hasSchedule: false))
        XCTAssertFalse(choice.takesOverAll)
        choice.takeOverAll()
        XCTAssertTrue(choice.takesOverAll)
        XCTAssertEqual(choice.conversation, [.title, .participants, .agenda])
        XCTAssertEqual(choice.model, [])
        XCTAssertEqual(choice.permissions.model, CalendarFieldPermissions())
        XCTAssertFalse(choice.permissions.conversation.time)
        XCTAssertFalse(choice.permissions.conversation.location)
    }

    func testRunningMeetingStartsFromWhatAppliesAndNeverSharesMoreThanTaken() {
        let available = CalendarFieldPermissions(title: true, time: true, participants: true)
        let permissions = CalendarSharingPermissions(conversation: .init(title: true, location: true),
                                                     model: .init(title: true, participants: true))
        var choice = CalendarTakeoverChoice(available: available, permissions: permissions)
        XCTAssertEqual(choice.offered, [.title, .time, .participants])
        XCTAssertEqual(choice.conversation, [.title], "Nicht vorhandene Angaben gelten nicht als übernommen")
        XCTAssertEqual(choice.model, [.title], "Ans Sprachmodell nie mehr als übernommen")
        XCTAssertEqual(choice.permissions, CalendarSharingPermissions(conversation: .init(title: true), model: .init(title: true)))
        choice.setTakeover(.title, false)
        XCTAssertEqual(choice.permissions, CalendarSharingPermissions(), "Zurücknehmen nimmt auch die Weitergabe zurück")
    }

    func testOnlyExistingFieldsAreOffered() {
        let bare = CalendarEvent(id: "x", title: "  ", start: start, end: start, location: " ", participantNames: [], agenda: "\n")
        XCTAssertEqual(CalendarTakeoverChoice(event: bare).offered, [.time])
        let untimed = CalendarEvent(id: "x", title: "  ", start: start, end: start, location: " ", participantNames: [], agenda: "\n", hasSchedule: false)
        XCTAssertEqual(CalendarTakeoverChoice(event: untimed).offered, [])
        XCTAssertEqual(CalendarTakeoverChoice(event: event(location: nil, names: [], agenda: nil)).offered, [.title, .time])
        var choice = CalendarTakeoverChoice(event: event(location: nil, hasSchedule: false))
        choice.setTakeover(.location, true)
        choice.setTakeover(.time, true)
        XCTAssertEqual(choice.permissions, CalendarSharingPermissions(), "Nicht angebotene Felder lassen sich nicht freigeben")
    }

    func testModelNeedsTakeoverFirstAndFollowsItsWithdrawal() {
        var choice = CalendarTakeoverChoice(event: event())
        choice.setModel(.title, true)
        XCTAssertFalse(choice.sharesWithModel(.title), "Ohne Übernahme keine Weitergabe")
        XCTAssertFalse(choice.canShareWithModel(.title))
        choice.setTakeover(.title, true)
        choice.setTakeover(.agenda, true)
        XCTAssertTrue(choice.canShareWithModel(.title))
        choice.setModel(.title, true)
        var expected = CalendarSharingPermissions()
        expected.conversation.title = true
        expected.conversation.agenda = true
        expected.model.title = true
        XCTAssertEqual(choice.permissions, expected)
        let fields = event().modelFields(using: choice.permissions)
        XCTAssertEqual(fields, CalendarEventFields(title: "TEST Jour fixe"))
        choice.setTakeover(.title, false)
        XCTAssertFalse(choice.sharesWithModel(.title), "Übernahme aus nimmt die Weitergabe zurück")
        choice.setTakeover(.title, true)
        XCTAssertFalse(choice.sharesWithModel(.title), "Wieder übernehmen gibt nichts von selbst weiter")
        expected.model.title = false
        XCTAssertEqual(choice.permissions, expected)
    }

    func testEachFieldMapsToItsOwnPermission() {
        for field in CalendarTakeoverChoice.Field.allCases {
            var choice = CalendarTakeoverChoice(event: event())
            choice.setTakeover(field, true)
            choice.setModel(field, true)
            let granted = choice.permissions
            XCTAssertEqual(granted.conversation, granted.model)
            let flags = [granted.conversation.title, granted.conversation.time, granted.conversation.location,
                         granted.conversation.participants, granted.conversation.agenda]
            XCTAssertEqual(flags.filter { $0 }.count, 1, field.rawValue)
            XCTAssertEqual(flags.firstIndex(of: true), CalendarTakeoverChoice.Field.allCases.firstIndex(of: field))
            XCTAssertFalse(field.label.isEmpty)
        }
    }

    func testDraftWithoutStartCountsFromNowAndKeepsItsContent() {
        var draft = MeetingPlanDraft(title: " TEST Rückblick ", durationMinutes: 30)
        draft.agenda = [.init(title: "Punkt", minutes: 15)]
        let event = draft.takeoverEvent(now: start)
        XCTAssertEqual(event?.title, "TEST Rückblick")
        XCTAssertEqual(event?.start, start)
        XCTAssertEqual(event?.end, start.addingTimeInterval(1_800))
        XCTAssertEqual(event?.agenda, "1. Punkt (15 min)")
        XCTAssertEqual(event?.id, "draft:" + draft.id.uuidString)
        // Die Platzhalter-Zeit steht nirgends zur Wahl und geht auch mit erteilter Freigabe nicht hinaus.
        XCTAssertEqual(event?.hasSchedule, false)
        XCTAssertEqual(event.map { CalendarTakeoverChoice(event: $0).offered }, [.title, .agenda])
        let all = CalendarFieldPermissions(title: true, time: true, location: true, participants: true, agenda: true)
        let everything = CalendarSharingPermissions(conversation: all, model: all)
        XCTAssertNil(event?.conversationFields(using: everything).start)
        XCTAssertNil(event?.modelFields(using: everything).end)
        XCTAssertEqual(draft.calendarEvent, nil, "Ohne Beginn kein Termin für Listen und Vorschläge")
        draft.start = start.addingTimeInterval(86_400)
        XCTAssertEqual(draft.takeoverEvent(now: start), draft.calendarEvent, "Mit Beginn gilt der Termin des Entwurfs")
        XCTAssertEqual(draft.takeoverEvent(now: start)?.hasSchedule, true)
        XCTAssertNil(MeetingPlanDraft(title: "  ").takeoverEvent(now: start))
    }
}
