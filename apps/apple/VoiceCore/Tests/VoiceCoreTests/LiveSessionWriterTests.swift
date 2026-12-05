import Foundation
import XCTest
@testable import VoiceCore

final class LiveSessionWriterTests: XCTestCase {
    private func session(_ notes: String = "gesichert") -> LiveMeetingSession {
        LiveMeetingSession(id: UUID(), title: "Test", startedAt: Date(timeIntervalSince1970: 0),
            consent: ConsentLog(), live: LiveStandV2(), segments: [], notes: notes, seconds: 5)
    }

    private func folder() throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    func testWriterKeepsNewestRevisionAndSessionCanBeReenteredAfterRestart() async throws {
        let dir = try folder()
        defer { try? FileManager.default.removeItem(at: dir) }
        let url = dir.appendingPathComponent("sitzung.json"), writer = SessionWriter()
        var current = session()
        current.live.blocks = [StandBlock(id: "b", status: "open", items: [
            StandItem(id: "q", kind: "question", text: "Frage?", status: "open")
        ])]
        XCTAssertTrue(current.live.confirmDone("q"))
        current.pause(at: 5)
        XCTAssertNotNil(current.setMarker(at: 5, text: "Merker"))
        try await writer.write(current, revision: 2, to: url)
        try await writer.write(session("veraltet"), revision: 1, to: url) { _ in
            XCTFail("Veraltete Revision darf nicht vorbereitet werden")
        }
        var recovered = try JSONDecoder().decode(LiveMeetingSession.self, from: Data(contentsOf: url))
        XCTAssertEqual(recovered.live.blocks[0].items[0].status, "answered")
        XCTAssertEqual(recovered.markers.map(\.text), ["Merker"])
        XCTAssertEqual(recovered.breaks, [5])
        XCTAssertTrue(recovered.isPaused)
        // A new process starts its own revision sequence and continues the saved state.
        recovered.notes = "nach Wiederanlauf"
        try await SessionWriter().write(recovered, revision: 1, to: url)
        let reopened = try JSONDecoder().decode(LiveMeetingSession.self, from: Data(contentsOf: url))
        XCTAssertEqual(reopened.notes, "nach Wiederanlauf")
        XCTAssertEqual(reopened.live, current.live)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: dir.path), ["sitzung.json"])
    }

    func testPreparationAndDiskFailuresPreserveCommitAndAllowSameRevisionRetry() async throws {
        let dir = try folder()
        defer { try? FileManager.default.removeItem(at: dir) }
        let url = dir.appendingPathComponent("sitzung.json"), writer = SessionWriter()
        try await writer.write(session(), revision: 1, to: url)
        let committed = try Data(contentsOf: url)
        do {
            try await writer.write(session("abgewiesen"), revision: 2, to: url) { _ in throw VoiceError.full }
            XCTFail("Vorbereitung muss scheitern")
        } catch { guard case VoiceError.full = error else { return XCTFail("\(error)") } }
        XCTAssertEqual(try Data(contentsOf: url), committed)
        let missing = dir.appendingPathComponent("fehlt/sitzung.json")
        do {
            try await writer.write(session("Schreibfehler"), revision: 2, to: missing)
            XCTFail("Fehlender Ordner muss einen Schreibfehler liefern")
        } catch { XCTAssertFalse(error is CancellationError) }
        XCTAssertEqual(try Data(contentsOf: url), committed)
        try await writer.write(session("erneut gesichert"), revision: 2, to: url)
        let reopened = try JSONDecoder().decode(LiveMeetingSession.self, from: Data(contentsOf: url))
        XCTAssertEqual(reopened.notes, "erneut gesichert")
        // Rename failure after the temporary file was written must clean up too.
        let directoryTarget = dir.appendingPathComponent("verzeichnis")
        try FileManager.default.createDirectory(at: directoryTarget, withIntermediateDirectories: true)
        do {
            try await writer.write(session(), revision: 3, to: directoryTarget)
            XCTFail("Eine Datei darf kein Verzeichnis ersetzen")
        } catch { XCTAssertFalse(error is CancellationError) }
        XCTAssertFalse(try FileManager.default.contentsOfDirectory(atPath: dir.path).contains { $0.hasSuffix(".tmp") })
        try await writer.write(session("Revision 3"), revision: 3, to: url)
        XCTAssertEqual(try JSONDecoder().decode(LiveMeetingSession.self, from: Data(contentsOf: url)).notes, "Revision 3")
    }

    func testCancellationBeforeCommitLeavesSavedSessionAndRevisionIntact() async throws {
        let dir = try folder()
        defer { try? FileManager.default.removeItem(at: dir) }
        let url = dir.appendingPathComponent("sitzung.json"), writer = SessionWriter()
        let original = session(), changed = session("abgebrochen")
        try await writer.write(original, revision: 1, to: url)
        let committed = try Data(contentsOf: url)
        let task = Task {
            try await writer.write(changed, revision: 2, to: url) { _ in
                withUnsafeCurrentTask { $0?.cancel() }
            }
        }
        do { try await task.value; XCTFail("Abgebrochener Checkpoint darf nicht committen") }
        catch { XCTAssertTrue(error is CancellationError) }
        XCTAssertEqual(try Data(contentsOf: url), committed)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: dir.path), ["sitzung.json"])
        try await writer.write(changed, revision: 2, to: url)
        XCTAssertEqual(try JSONDecoder().decode(LiveMeetingSession.self, from: Data(contentsOf: url)).notes, "abgebrochen")
    }

    @MainActor
    func testRecordingCompletionRejectsReentryAndCancellationStillFinalizesInOrder() async throws {
        let flow = try RecordingFlow(start: .ownVoice(controller: "Test", retentionDays: 1))
        let task = Task { @MainActor in
            var events: [String] = []
            await flow.complete(finalize: {
                events.append("audio")
                withUnsafeCurrentTask { $0?.cancel() }
                await flow.complete(finalize: { XCTFail("Wiedereintritt") },
                    transcribe: { XCTFail("Doppelte Transkription") }, adopt: { XCTFail("Doppelte Übernahme") })
                XCTAssertEqual(flow.processPCM(allowed: { true }, write: { XCTFail("PCM nach Abschluss") },
                    transcribe: { XCTFail("Erkennung nach Abschluss") }), .blocked)
            }, transcribe: { events.append("transcript") }, adopt: { events.append("archive") })
            await flow.complete(finalize: { XCTFail("Erneuter Abschluss") }, transcribe: {}, adopt: {})
            return events
        }
        let events = await task.value
        XCTAssertEqual(events, ["audio", "transcript", "archive"])
    }
}
