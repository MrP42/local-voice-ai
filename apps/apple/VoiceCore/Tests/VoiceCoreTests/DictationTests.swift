import XCTest
@testable import VoiceCore

final class DictationTests: XCTestCase {
    private func own() -> ConsentRecord {
        .ownVoice(confirmedAt: Date(timeIntervalSince1970: 100), controller: "Ich", retentionDays: 30)
    }

    private func joined(at offset: Double, ai: Bool = false) -> ConsentRecord {
        .init(confirmedAt: Date(timeIntervalSince1970: 200), channel: .app, reason: .personJoined,
              scopes: ai ? [.recording, .transcription, .aiAnalysis] : [.recording, .transcription],
              purpose: "Besprechung", controller: "Ich", retentionDays: 30, audioOffset: offset)
    }

    func testOwnVoiceProofHasNoAIGrantOrDurationLimit() throws {
        let gate = try RecordingConsentGate(start: own())
        XCTAssertTrue(gate.canRecord)
        XCTAssertEqual(gate.kind, .dictation)
        XCTAssertNil(gate.log.captureDurationLimit)
        XCTAssertTrue(gate.log.allowsOriginalSize(2 * 1024 * 1024 * 1024 + 1))
        XCTAssertFalse(gate.log.allowsOriginalSize(0))
        XCTAssertTrue(gate.log.allows(.transcription, from: 0, to: 600))
        XCTAssertFalse(gate.log.allows(.aiAnalysis, from: 0, to: 600))
        var invalid = own()
        invalid = .init(confirmedAt: invalid.confirmedAt, channel: .app, reason: .ownVoice,
                        scopes: [.recording, .transcription, .aiAnalysis], purpose: "Diktat",
                        controller: "Ich", retentionDays: 30)
        XCTAssertFalse(invalid.isComplete)
        XCTAssertThrowsError(try RecordingConsentGate(start: invalid))
    }

    func testPersonJoiningBlocksUntilProofAtExactPausePosition() throws {
        var gate = try RecordingConsentGate(start: own())
        try gate.requestJoin(at: 42)
        XCTAssertFalse(gate.canRecord)
        XCTAssertEqual(gate.kind, .dictation)
        for offset in [0.0, 41, 43, .infinity, .nan] {
            XCTAssertThrowsError(try gate.confirmJoin(joined(at: offset)))
            XCTAssertFalse(gate.canRecord)
            XCTAssertEqual(gate.log.records.count, 1)
        }
        XCTAssertThrowsError(try gate.confirmJoin(own()))
        try gate.confirmJoin(joined(at: 42, ai: true))
        XCTAssertTrue(gate.canRecord)
        XCTAssertEqual(gate.kind, .meeting)
        XCTAssertNil(gate.log.captureDurationLimit)
        XCTAssertFalse(gate.log.allows(.aiAnalysis, from: 0, to: 43))
        XCTAssertTrue(gate.log.allows(.aiAnalysis, from: 42, to: 43))
        XCTAssertThrowsError(try gate.confirmJoin(joined(at: 42)))
    }

    func testMeetingStillRequiresStartProofAndKeepsExistingLimit() throws {
        XCTAssertThrowsError(try RecordingConsentGate(start: joined(at: 0)))
        let start = ConsentRecord(confirmedAt: Date(timeIntervalSince1970: 0), channel: .app,
            reason: .start, scopes: [.recording, .transcription], purpose: "Besprechung",
            controller: "Ich", retentionDays: 30)
        var gate = try RecordingConsentGate(start: start)
        XCTAssertEqual(gate.kind, .meeting)
        XCTAssertEqual(gate.log.captureDurationLimit, 2 * 60 * 60 - 0.5)
        XCTAssertFalse(gate.log.allowsOriginalSize(2 * 1024 * 1024 * 1024 + 1))
        XCTAssertThrowsError(try gate.requestJoin(at: -1))
        try gate.requestJoin(at: 12)
        try gate.requestJoin(at: 12) // Wiederholtes Signal verschiebt die Schranke nicht.
        XCTAssertThrowsError(try gate.requestJoin(at: 13))
        XCTAssertFalse(gate.canRecord)
    }

    func testLegacyJSONWithoutKindAndExplicitKindRoundTrip() throws {
        var doc = MeetingDocument(id: UUID(), createdAt: Date(), originalName: "audio.wav",
            originalExtension: "wav", digest: "test", bytes: 1, duration: 600)
        let oldData = try JSONEncoder().encode(doc)
        XCTAssertFalse(String(decoding: oldData, as: UTF8.self).contains("\"kind\""))
        let old = try JSONDecoder().decode(MeetingDocument.self, from: oldData)
        XCTAssertNil(old.kind)
        XCTAssertEqual(MeetingListing.kind(old), .imported)
        doc.recordedAt = Date()
        XCTAssertEqual(MeetingListing.kind(doc), .meeting)
        for kind in [MeetingKind.dictation, .meeting, .imported] {
            doc.kind = kind
            let reopened = try JSONDecoder().decode(MeetingDocument.self, from: JSONEncoder().encode(doc))
            XCTAssertEqual(MeetingListing.kind(reopened), kind)
            XCTAssertEqual(MeetingListing.isRecording(reopened), kind != .imported)
        }
    }

    func testTenMinuteTranscriptFixturePersistsAllChunksAndReopensOnce() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let source = root.appendingPathComponent("Diktat.caf")
        // Archiv-Fixture: synthetisches PCM und bereits erkannte Texte, ohne Modell oder Echtzeit.
        try Data(repeating: 0, count: 600 * 16_000 * 2).write(to: source)
        let folder = root.appendingPathComponent("Archiv")
        let archive = try MeetingArchive(root: folder)
        let id = UUID(), log = try RecordingConsentGate(start: own()).log
        let live = MeetingArchive.LiveImport(consent: log, live: nil, segments: [], notes: nil,
            startedAt: Date(), kind: .dictation)
        let doc = try await archive.importMedia(source, duration: 600, live: live, id: id)
        for index in 0..<20 {
            let start = Double(index * 30), end = start + 30
            try await archive.appendChunk(id, offset: start, nextOffset: end,
                segments: [.init(index: index, start: start, end: end, text: "Eigene Stimme Abschnitt \(index)")])
        }
        let reopened = try MeetingArchive(root: folder)
        let complete = try await reopened.load(id)
        XCTAssertEqual(complete.kind, .dictation)
        XCTAssertEqual(complete.nextOffset, 600)
        XCTAssertEqual(complete.segments.count, 20)
        XCTAssertEqual(complete.segments.last?.end, 600)
        XCTAssertEqual(complete.consent, log)
        XCTAssertFalse(complete.aiPermitted(complete.segments[0]))
        let replay = try await reopened.importMedia(source, duration: 600, live: live, id: id)
        XCTAssertEqual(replay.id, doc.id)
        let documents = try await reopened.list()
        XCTAssertEqual(documents.count, 1)
        var different = live
        different.kind = .meeting
        do {
            _ = try await reopened.importMedia(source, duration: 600, live: different, id: id)
            XCTFail("Andere Art darf den Wiederanlauf nicht quittieren")
        } catch { guard case VoiceError.conflict = error else { return XCTFail("\(error)") } }
    }

    func testTenMinutesOfSingleTrackPCMReachChunkerWithoutTruncation() {
        var chunker = LiveChunker()
        let second = [Float](repeating: 0.1, count: 16_000)
        var chunks: [LiveChunk] = []
        for at in 0..<600 {
            chunks += chunker.push(track: "mic", startFrame: Int64(at * 16_000), samples: second)
        }
        chunks += chunker.flush()
        XCTAssertEqual(chunks.first?.start, 0)
        XCTAssertEqual(chunks.last?.end, 600)
        XCTAssertEqual(chunks.reduce(0) { $0 + $1.samples.count }, 600 * 16_000)
        for pair in zip(chunks, chunks.dropFirst()) {
            XCTAssertEqual(pair.0.end, pair.1.start, accuracy: 0.0001)
        }
    }

    func testDictationLongerThanTwoHoursImportsButOrdinaryMediaDoesNot() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let source = root.appendingPathComponent("Diktat.caf")
        try Data([1, 2, 3]).write(to: source)
        let archive = try MeetingArchive(root: root.appendingPathComponent("Archiv"))
        let log = try RecordingConsentGate(start: own()).log
        let live = MeetingArchive.LiveImport(consent: log, live: nil, segments: [], notes: nil, kind: .dictation)
        let doc = try await archive.importMedia(source, duration: 10_000, live: live)
        XCTAssertEqual(doc.duration, 10_000)
        do {
            _ = try await archive.importMedia(source, duration: 10_000)
            XCTFail("Dateiimport behält seine Grenze")
        } catch { guard case VoiceError.invalid = error else { return XCTFail("\(error)") } }
        var gate = try RecordingConsentGate(start: own())
        try gate.requestJoin(at: 100)
        try gate.confirmJoin(joined(at: 100))
        let converted = MeetingArchive.LiveImport(consent: gate.log, live: nil, segments: [], notes: nil, kind: .meeting)
        let meeting = try await archive.importMedia(source, duration: 10_000, live: converted)
        XCTAssertEqual(meeting.kind, .meeting)
        XCTAssertEqual(meeting.consent?.records.count, 2)
    }

    func testArchiveRejectsMeetingWithoutProofAndDictationWithWrongKind() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let source = root.appendingPathComponent("Diktat.caf")
        try Data([1, 2, 3]).write(to: source)
        let archive = try MeetingArchive(root: root.appendingPathComponent("Archiv"))
        for log in [ConsentLog(), try RecordingConsentGate(start: own()).log] {
            do {
                _ = try await archive.importMedia(source, duration: 600,
                    live: .init(consent: log, live: nil, segments: [], notes: nil, kind: .meeting))
                XCTFail("Ohne Besprechungsnachweis darf kein Besprechungsdokument entstehen")
            } catch { guard case VoiceError.invalid = error else { return XCTFail("\(error)") } }
        }
        let documents = try await archive.list()
        XCTAssertTrue(documents.isEmpty)
    }
}
