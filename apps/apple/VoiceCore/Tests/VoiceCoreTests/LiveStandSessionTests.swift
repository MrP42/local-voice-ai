import Foundation
import XCTest
@testable import VoiceCore

final class LiveStandSessionTests: XCTestCase {
    private let segment = LiveSegment(id: "a1", start: 0.125, end: 4.875, text: "Anna prüft morgen den Plan.")

    private func oldState() -> LiveState {
        var old = LiveState()
        old.summary = "Der Plan wird geprüft."
        _ = old.apply(LiveDelta(add: [
            .init(kind: .topic, text: "Plan", evidence: ["a1"]),
            .init(kind: .todo, text: "Plan prüfen", owner: "Anna", due: "morgen", evidence: ["a1"]),
            .init(kind: .open, text: "Ist der Plan fertig?", evidence: ["a1"]),
            .init(kind: .suggestion, text: "Nächsten Termin klären", evidence: [])
        ]), segments: [segment])
        return old
    }

    func testNativeMigrationIsLosslessAndIdempotent() throws {
        let old = oldState()
        let stand = try StandMigration.open(JSONEncoder().encode(old))
        XCTAssertEqual(stand.legacy_v1, try StandMigration.archive(old))
        XCTAssertEqual(stand.blocks.first?.title, "Plan")
        XCTAssertEqual(stand.blocks.first?.items.map(\.kind), ["task", "question"])
        XCTAssertEqual(stand.blocks.first?.items.first?.evidence.first?.start, 125)
        XCTAssertEqual(stand.recommendations.first?.is_proposal, true)
        XCTAssertEqual(try StandMigration.open(JSONEncoder().encode(stand)), stand)
        XCTAssertEqual(try StandMigration.open(Data(stand.canonicalJSON().utf8)), stand)
    }

    func testEmptyAndPartialLegacyStatesUseMissingFieldDefaults() throws {
        for json in ["{}", #"{"summary":"Notiz"}"#, #"{"items":[],"tick":17}"#] {
            let stand = try StandMigration.open(Data(json.utf8))
            XCTAssertTrue(stand.blocks.isEmpty)
            XCTAssertTrue(stand.agenda.isEmpty)
            XCTAssertTrue(stand.recommendations.isEmpty)
            XCTAssertEqual(stand.transcript_version, 1)
            XCTAssertEqual(try StandMigration.open(JSONEncoder().encode(stand)), stand)
        }
        XCTAssertThrowsError(try StandMigration.open(Data(#"{"schema":"lva.stand/99"}"#.utf8)))
        XCTAssertThrowsError(try StandMigration.open(Data(#"{"tick":"kaputt"}"#.utf8)))
        let partial = try StandMigration.open(Data(#"{"items":[{"id":"q","kind":"open","text":"Warum?"}]}"#.utf8))
        XCTAssertEqual(partial.blocks.first?.items.first?.status, "open")
        XCTAssertEqual(partial.blocks.first?.items.first?.evidence, [])
    }

    func testActionsKeepEvidenceAndTerminalStatusAcrossNextTick() throws {
        var stand = try oldState().standV2()
        let task = try XCTUnwrap(stand.blocks.first?.items.first)
        let question = try XCTUnwrap(stand.blocks.first?.items.last)
        XCTAssertTrue(stand.confirmDone(task.id))
        XCTAssertTrue(stand.discard(question.id))
        XCTAssertFalse(stand.confirmDone(question.id))
        XCTAssertFalse(stand.discard("unknown"))
        XCTAssertFalse(stand.discard(stand.blocks[0].id))
        XCTAssertEqual(stand.evidence(for: task.id), task.evidence)
        XCTAssertEqual(stand.evidence(for: "unknown"), [])
        _ = try stand.apply(LiveDelta(update: [.init(id: task.id, text: "überschreiben", evidence: ["a1"])],
                                     answered: [.init(id: question.id, evidence: ["a1"])]), segments: [segment])
        XCTAssertEqual(stand.blocks[0].items[0].status, "done")
        XCTAssertEqual(stand.blocks[0].items[1].status, "discarded")
        XCTAssertEqual(stand.blocks[0].items[0].text, task.text)
        XCTAssertEqual(stand.legacy_v1, try StandMigration.archive(oldState()))
    }

    func testAnswerProposalCanBeRejectedOrConfirmedWithoutLosingSource() throws {
        var stand = try oldState().standV2()
        let id = try XCTUnwrap(stand.blocks.first?.items.last?.id)
        _ = try stand.apply(LiveDelta(answered: [.init(id: id, evidence: ["a1"])]), segments: [segment])
        XCTAssertEqual(stand.blocks[0].items.last?.status, "answer_proposed")
        XCTAssertTrue(stand.rejectAnswer(id))
        XCTAssertEqual(stand.blocks[0].items.last?.status, "open")
        XCTAssertTrue(stand.blocks[0].items.last?.answer_evidence.isEmpty == true)
        XCTAssertTrue(stand.confirmDone(id))
        XCTAssertEqual(stand.blocks[0].items.last?.status, "answered")
        XCTAssertFalse(stand.evidence(for: id).isEmpty)
    }

    func testPersistedSessionMigratesAndContinuesWithoutResetOrDuplicateIDs() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: folder) }
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let file = folder.appendingPathComponent("sitzung.json")
        let old = oldState()
        var session = LiveMeetingSession(id: UUID(), title: "Test", startedAt: Date(timeIntervalSince1970: 0),
                                         consent: ConsentLog(), live: LiveStandV2(), segments: [segment], notes: "Notiz", seconds: 5)
        let encoded = try JSONEncoder().encode(session)
        var object = try XCTUnwrap(JSONSerialization.jsonObject(with: encoded) as? [String: Any])
        object["live"] = try JSONSerialization.jsonObject(with: JSONEncoder().encode(old))
        try JSONSerialization.data(withJSONObject: object).write(to: file)
        session = try JSONDecoder().decode(LiveMeetingSession.self, from: Data(contentsOf: file))
        XCTAssertEqual(session.live.legacy_v1, try StandMigration.archive(old))
        let taskID = try XCTUnwrap(session.live.blocks.first?.items.first?.id)
        XCTAssertTrue(session.live.confirmDone(taskID))
        XCTAssertNotNil(session.setMarker(at: 4, text: "Wichtig"))
        session.pause(at: 5)
        session.pause(at: 5)
        try JSONEncoder().encode(session).write(to: file, options: .atomic)
        session = try JSONDecoder().decode(LiveMeetingSession.self, from: Data(contentsOf: file))
        XCTAssertEqual(session.markers.count, 1)
        XCTAssertEqual(session.breaks, [5])
        XCTAssertTrue(session.isPaused)
        let before = session.live.blocks.flatMap(\.items).map(\.id)
        _ = try session.live.apply(LiveDelta(add: [.init(kind: .todo, text: "Termin vereinbaren", evidence: ["a1"])]), segments: [segment])
        let after = session.live.blocks.flatMap(\.items).map(\.id)
        XCTAssertEqual(Set(after).count, after.count)
        XCTAssertTrue(Set(before).isSubset(of: Set(after)))
        XCTAssertEqual(session.live.blocks[0].items[0].status, "done")
        XCTAssertEqual(session.live.processed_through, 4875)
        XCTAssertEqual(session.notes, "Notiz")
        XCTAssertNil(session.setMarker(at: .nan))
        XCTAssertFalse(session.isEmpty)
    }

    func testSessionWithoutLiveOrOptionalMetadataRemainsRecoverable() throws {
        let session = LiveMeetingSession(id: UUID(), title: "Leer", startedAt: Date(timeIntervalSince1970: 0),
                                         consent: ConsentLog(), live: LiveStandV2(), segments: [], notes: "", seconds: 0)
        var object = try XCTUnwrap(JSONSerialization.jsonObject(with: JSONEncoder().encode(session)) as? [String: Any])
        for key in ["live", "markers", "isPaused", "kind", "breaks", "deferredRefinement", "participantNames"] {
            object.removeValue(forKey: key)
        }
        let loaded = try JSONDecoder().decode(LiveMeetingSession.self, from: JSONSerialization.data(withJSONObject: object))
        XCTAssertEqual(loaded.live, LiveStandV2())
        XCTAssertEqual(loaded.markers, [])
        XCTAssertTrue(loaded.isPaused)
        XCTAssertTrue(loaded.isEmpty)
    }

    func testRefinementKeepsVersionedEvidenceAndNativeSections() throws {
        var stand = try oldState().standV2()
        stand.agenda = [StandAgenda(id: "agenda", title: "Plan", appointment_id: "termin", status: "open", evidence: stand.summary_evidence)]
        let original = stand.blocks[0].items[0].evidence
        var segments = [segment]
        stand.replaceRefined(segments: &segments, from: 0, to: 5,
                             lines: [LiveSegment(id: "w1", start: 0, end: 5, text: "Korrigiert", refined: true)])
        XCTAssertEqual(stand.transcript_version, 2)
        XCTAssertEqual(stand.blocks[0].items[0].evidence, original)
        XCTAssertEqual(stand.agenda[0].evidence, original)
        XCTAssertEqual(stand.processed_through, 0)
        XCTAssertEqual(segments.count, 2)
        XCTAssertEqual(LiveRefinement.displayTarget(for: "a1", in: segments), "w1")
        XCTAssertEqual(LiveRefinement.displayTarget(for: "a1.2", in: segments), "w1")
        XCTAssertNil(LiveRefinement.displayTarget(for: "unknown", in: segments))
    }

    func testNativeMetadataAndSummaryEvidenceSurviveAnUnrelatedTick() throws {
        let proof = StandEvidence(transcript_version: 1, segment_id: "a1", start: 125, end: 4875)
        var stand = LiveStandV2(blocks: [StandBlock(id: "b", title: "Plan", status: "open", evidence: [proof], items: [
            StandItem(id: "statement", kind: "statement", text: "Feststellung", status: "open", evidence: [proof])
        ])], agenda: [StandAgenda(id: "l99-1", title: "Termin", appointment_id: "calendar", status: "covered", evidence: [proof])],
        recommendations: [StandRecommendation(id: "r", kind: "open_question", text: "Nachfragen", status: "discarded", is_proposal: true, evidence: [proof])])
        let agenda = stand.agenda, recommendations = stand.recommendations
        _ = try stand.apply(LiveDelta(summary: "Aktueller Stand.", add: [.init(kind: .todo, text: "Prüfen", evidence: ["a1"])],
                                     update: [.init(id: "statement", text: "Präzisiert", evidence: ["a1"])]), segments: [segment])
        XCTAssertEqual(stand.agenda, agenda)
        XCTAssertEqual(stand.recommendations, recommendations)
        XCTAssertEqual(stand.blocks[0].items[0].kind, "statement")
        XCTAssertEqual(stand.blocks[0].items[0].text, "Präzisiert")
        XCTAssertEqual(stand.summary_evidence, [proof])
        XCTAssertEqual(stand.evidence(for: "l99-1"), [proof])
        XCTAssertEqual(stand.evidence(for: "r"), [proof])
        XCTAssertEqual(stand.evidence(for: "b"), [proof])
        XCTAssertEqual(stand.blocks[0].items.last?.id, "l100-1")
    }

    func testSyntheticGroupingReservesAgendaIDsAndIsReusedAfterRestart() throws {
        var stand = LiveStandV2(agenda: [StandAgenda(id: "migration/without-topic", title: "Termin", status: "unplanned")])
        _ = try stand.apply(LiveDelta(add: [.init(kind: .todo, text: "Erste Aufgabe", evidence: ["a1"])]), segments: [segment])
        XCTAssertEqual(stand.blocks.first?.id, "migration/without-topic_")
        stand = try StandMigration.open(JSONEncoder().encode(stand))
        _ = try stand.apply(LiveDelta(add: [.init(kind: .todo, text: "Zweite Aufgabe", evidence: ["a1"])]), segments: [segment])
        XCTAssertEqual(stand.blocks.count, 1)
        XCTAssertEqual(stand.blocks[0].items.count, 2)
        let ids = stand.blocks.map(\.id) + stand.blocks.flatMap { $0.items.map(\.id) } + stand.agenda.map(\.id)
        XCTAssertEqual(Set(ids).count, ids.count)
    }

    func testSplitProofNavigatesToItsOwnRefinedTimeRange() {
        let source = LiveSegment(id: "a1", start: 0, end: 8, text: String(repeating: "x", count: 800))
        let pieces = LivePromptBuilder.pieces(source)
        XCTAssertEqual(pieces.count, 2)
        let boundary = pieces[1].start
        let segments = [source,
                        LiveSegment(id: "w1", start: 0, end: boundary, text: "Erster Teil", refined: true),
                        LiveSegment(id: "w2", start: boundary, end: 8, text: "Zweiter Teil", refined: true)]
        XCTAssertEqual(LiveRefinement.displayTarget(for: "a1.2", in: segments), "w2")
    }

    func testArchiveRecoveryRetainsV2AndMarkersAndRejectsChangedReplay() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let source = root.appendingPathComponent("synthetic.caf")
        try Data([1, 2, 3]).write(to: source)
        let directory = root.appendingPathComponent("archive")
        let archive = try MeetingArchive(root: directory, quota: 100)
        let consent = ConsentLog(records: [ConsentRecord(confirmedAt: Date(), channel: .app, reason: .start,
            scopes: [.recording, .transcription], purpose: "Test", controller: "Test", retentionDays: 1)])
        var stand = try oldState().standV2()
        XCTAssertTrue(stand.discard(try XCTUnwrap(stand.blocks.first?.items.first?.id)))
        let marker = LiveMarker(id: UUID(), at: 4, text: "Wichtig", evidence: stand.summary_evidence)
        var incoming = MeetingArchive.LiveImport(consent: consent, live: stand.legacyView, segments: [segment], notes: "Notiz",
                                                liveStand: stand, markers: [marker])
        let id = UUID()
        _ = try await archive.importMedia(source, duration: 5, live: incoming, id: id)
        let reopened = try MeetingArchive(root: directory, quota: 100)
        let repeated = try await reopened.importMedia(source, duration: 5, live: incoming, id: id)
        XCTAssertEqual(repeated.liveStand, stand)
        XCTAssertEqual(repeated.liveMarkers, [marker])
        incoming.markers = []
        do {
            _ = try await reopened.importMedia(source, duration: 5, live: incoming, id: id)
            XCTFail("Changed marker replay must conflict")
        } catch VoiceError.conflict { }
    }

    func testMigrationOfAlreadyImportedV1ArchiveCanBeReplayedAsV2() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let source = root.appendingPathComponent("synthetic.caf")
        try Data([1, 2, 3]).write(to: source)
        let directory = root.appendingPathComponent("archive")
        let archive = try MeetingArchive(root: directory, quota: 100)
        let consent = ConsentLog(records: [ConsentRecord(confirmedAt: Date(), channel: .app, reason: .start,
            scopes: [.recording, .transcription], purpose: "Test", controller: "Test", retentionDays: 1)])
        let old = oldState()
        let id = UUID()
        _ = try await archive.importMedia(source, duration: 5,
            live: .init(consent: consent, live: old, segments: [segment], notes: nil), id: id)
        // Simulate a pre-I6 archive whose first import committed before the app quit.
        let file = directory.appendingPathComponent(id.uuidString).appendingPathComponent("meeting.json")
        var object = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: file)) as? [String: Any])
        object.removeValue(forKey: "liveStand")
        try JSONSerialization.data(withJSONObject: object).write(to: file)
        let stand = try old.standV2()
        let replayed = try await archive.importMedia(source, duration: 5,
            live: .init(consent: consent, live: stand.legacyView, segments: [segment], notes: nil, liveStand: stand), id: id)
        XCTAssertEqual(replayed.liveStand, stand)
    }
}
