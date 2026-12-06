import XCTest
@testable import VoiceCore

final class MeetingPlanDraftTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    private func draft(_ title: String = "TEST Abstimmung", start: TimeInterval? = 3_600, minutes: Int = 30) -> MeetingPlanDraft {
        MeetingPlanDraft(title: title, start: start.map { now.addingTimeInterval($0) }, durationMinutes: minutes,
                         updatedAt: now)
    }

    func testCleaningTrimsDropsEmptyRowsAndClampsNumbers() {
        var value = draft("  TEST Planung \n", minutes: 9_999)
        value.place = "  TEST-Raum 1 "
        value.people = [.init(name: " Testperson A ", role: " Leitung "), .init(name: "   "), .init(name: "Testperson B")]
        value.agenda = [.init(title: " Punkt eins ", minutes: 0), .init(title: ""), .init(title: "Punkt zwei", minutes: 900)]
        let cleaned = value.cleaned
        XCTAssertEqual(cleaned.title, "TEST Planung")
        XCTAssertEqual(cleaned.place, "TEST-Raum 1")
        XCTAssertEqual(cleaned.durationMinutes, MeetingPlanDraft.durationRange.upperBound)
        XCTAssertEqual(cleaned.people.map(\.name), ["Testperson A", "Testperson B"])
        XCTAssertEqual(cleaned.people.first?.role, "Leitung")
        XCTAssertEqual(cleaned.agenda.map(\.title), ["Punkt eins", "Punkt zwei"])
        XCTAssertEqual(cleaned.agenda.map(\.minutes), [MeetingPlanDraft.pointRange.lowerBound, MeetingPlanDraft.pointRange.upperBound])
        XCTAssertEqual(cleaned.people.map(\.id), [value.people[0].id, value.people[2].id], "Kennungen bleiben beim Bereinigen stehen")
        XCTAssertEqual(cleaned.cleaned, cleaned, "Bereinigen ist idempotent")
        XCTAssertEqual(draft(minutes: -5).cleaned.durationMinutes, MeetingPlanDraft.durationRange.lowerBound)
    }

    func testLimitsOnLengthAndCounts() {
        var value = draft(String(repeating: "T", count: 500))
        value.people = (0..<80).map { .init(name: "Testperson \($0)") }
        value.agenda = (0..<80).map { .init(title: "Punkt \($0)") }
        let cleaned = value.cleaned
        XCTAssertEqual(cleaned.title.count, MeetingPlanDraft.maxTitle)
        XCTAssertEqual(cleaned.people.count, MeetingPlanDraft.maxPeople)
        XCTAssertEqual(cleaned.agenda.count, MeetingPlanDraft.maxPoints)
    }

    func testOnlyATitleIsRequired() throws {
        XCTAssertFalse(draft("  \n ").canSave)
        XCTAssertTrue(draft("TEST", start: nil).canSave)
        var file = MeetingPlanDrafts()
        XCTAssertNil(try file.save(draft("   ")))
        XCTAssertTrue(file.drafts.isEmpty)
    }

    func testEndAndCalendarEventFollowTheCleanedDraft() {
        var value = draft(" TEST Termin ", minutes: 45)
        value.place = " "
        value.people = [.init(name: "Testperson A"), .init(name: "")]
        value.agenda = [.init(title: "Eins", minutes: 15), .init(title: "Zwei", minutes: 20)]
        XCTAssertEqual(value.end, now.addingTimeInterval(3_600 + 45 * 60))
        XCTAssertEqual(value.agendaMinutes, 35)
        let event = value.calendarEvent
        XCTAssertEqual(event?.id, "draft:" + value.id.uuidString)
        XCTAssertEqual(event?.title, "TEST Termin")
        XCTAssertEqual(event?.end, value.end)
        XCTAssertEqual(event?.isAllDay, false)
        XCTAssertNil(event?.location)
        XCTAssertEqual(event?.participantNames, ["Testperson A"])
        XCTAssertEqual(event?.agenda, "1. Eins (15 min)\n2. Zwei (20 min)")
        XCTAssertNil(draft(start: nil).calendarEvent, "Ohne Beginn gibt es keinen Termin")
        XCTAssertNil(draft().calendarEvent?.agenda, "Ohne Punkte keine Agenda")
        // Auch ein Entwurf gibt ohne Freigabe nichts weiter.
        XCTAssertEqual(event?.conversationFields(), CalendarEventFields())
        XCTAssertEqual(event?.modelFields(), CalendarEventFields())
    }

    func testSaveReplacesByIdentifierAndStampsTheTime() throws {
        var file = MeetingPlanDrafts()
        let first = draft("TEST A")
        let later = now.addingTimeInterval(60)
        XCTAssertEqual(try file.save(first, now: now)?.updatedAt, now)
        var changed = first
        changed.title = " TEST A neu "
        let saved = try file.save(changed, now: later)
        XCTAssertEqual(file.drafts.count, 1)
        XCTAssertEqual(saved?.title, "TEST A neu")
        XCTAssertEqual(file.drafts.first?.updatedAt, later)
        try file.save(draft("TEST B"), now: later)
        file.remove(first.id)
        XCTAssertEqual(file.drafts.map(\.title), ["TEST B"])
        file.remove(first.id)
        XCTAssertEqual(file.drafts.count, 1)
    }

    func testFullFileRefusesNewDraftsButStillAcceptsChanges() throws {
        var file = MeetingPlanDrafts(drafts: (0..<MeetingPlanDrafts.maxDrafts).map { draft("TEST \($0)") })
        XCTAssertThrowsError(try file.save(draft("TEST zu viel"))) { XCTAssertEqual($0 as? MeetingPlanDrafts.Failure, .full) }
        var existing = file.drafts[3]
        existing.title = "TEST geändert"
        XCTAssertNoThrow(try file.save(existing))
        XCTAssertEqual(file.drafts.count, MeetingPlanDrafts.maxDrafts)
        XCTAssertEqual(file.drafts[3].title, "TEST geändert")
    }

    func testListsSplitAtNowAndKeepUntimedDraftsUpcoming() throws {
        let open = draft("TEST ohne Zeit", start: nil)
        let openEarlier = draft("test Anfang", start: nil)
        let soon = draft("TEST bald", start: 600)
        let later = draft("TEST später", start: 86_400)
        let running = draft("TEST läuft", start: -600, minutes: 30)
        let justEnded = draft("TEST eben vorbei", start: -1_800, minutes: 30)
        let old = draft("TEST alt", start: -86_400)
        let file = MeetingPlanDrafts(drafts: [later, old, open, justEnded, soon, running, openEarlier])
        XCTAssertEqual(file.list(.upcoming, now: now).map(\.title),
                       ["test Anfang", "TEST ohne Zeit", "TEST läuft", "TEST bald", "TEST später"])
        XCTAssertEqual(file.list(.past, now: now).map(\.title), ["TEST eben vorbei", "TEST alt"])
    }

    func testFileRoundTripIsStableAndRejectsNewerVersions() throws {
        var file = MeetingPlanDrafts()
        var value = draft("TEST Rundlauf")
        value.people = [.init(name: "Testperson A", role: "Leitung")]
        value.agenda = [.init(title: "Punkt", minutes: 15)]
        try file.save(value, now: now)
        try file.save(draft("TEST ohne Zeit", start: nil), now: now)
        let data = try file.encoded()
        XCTAssertEqual(try MeetingPlanDrafts.decode(data), file)
        XCTAssertEqual(try MeetingPlanDrafts.decode(data).encoded(), data, "Gleicher Inhalt, gleiche Bytes")
        let text = try XCTUnwrap(String(data: data, encoding: .utf8))
        XCTAssertTrue(text.contains("\"version\":1"))

        let newer = Data(text.replacingOccurrences(of: "\"version\":1", with: "\"version\":2").utf8)
        XCTAssertThrowsError(try MeetingPlanDrafts.decode(newer)) {
            XCTAssertEqual($0 as? MeetingPlanDrafts.Failure, .newerVersion(2))
        }
        XCTAssertThrowsError(try MeetingPlanDrafts.decode(Data("kein JSON".utf8)))
        XCTAssertThrowsError(try MeetingPlanDrafts.decode(Data("{\"version\":1}".utf8)), "Unvollständige Datei gilt nicht als leere Liste")
    }
}
