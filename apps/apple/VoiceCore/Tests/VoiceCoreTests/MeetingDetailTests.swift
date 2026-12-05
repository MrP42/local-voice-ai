import XCTest
@testable import VoiceCore

private actor QuestionProbe {
    var requests: [ModelRequest] = []
    func record(_ request: ModelRequest) { requests.append(request) }
}

private struct QuestionModel: ModelProvider {
    var route: ModelRoute = .local(modelId: "question-test")
    let probe: QuestionProbe
    let reply: String
    func stream(_ request: ModelRequest, authorization: ModelAuthorization) -> AsyncThrowingStream<ModelEvent, Error> {
        AsyncThrowingStream { continuation in
            let task = Task {
                do {
                    try await ModelProviderCheck.confirm(self, request, authorization)
                    await probe.record(request)
                    continuation.yield(.delta(reply)); continuation.finish()
                } catch { continuation.finish(throwing: error) }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }
}

final class MeetingDetailTests: XCTestCase, @unchecked Sendable {
    private func document() -> MeetingDocument {
        var doc = MeetingDocument(id: UUID(), createdAt: Date(), originalName: "Test",
            originalExtension: "wav", digest: "test", bytes: 1, duration: 60)
        doc.segments = [.init(index: 7, start: 10, end: 20, text: "Anna übernimmt die Aufgabe.", speaker: "s1")]
        doc.consent = ConsentLog(records: [.init(confirmedAt: Date(timeIntervalSince1970: 0), channel: .import,
            reason: .start, scopes: [.recording, .transcription, .aiAnalysis],
            purpose: "Test", controller: "Test", retentionDays: 1)])
        return doc
    }

    func testNotesCRUDAndLegacyRoundTripAndExport() throws {
        var doc = document()
        let legacy = try JSONEncoder().encode(doc)
        let legacyObject = try XCTUnwrap(JSONSerialization.jsonObject(with: legacy) as? [String: Any])
        XCTAssertNil(legacyObject["personalNotes"])
        XCTAssertNil(legacyObject["speakerNames"])
        let old = try JSONDecoder().decode(MeetingDocument.self, from: legacy)
        XCTAssertTrue(old.notes.isEmpty)
        XCTAssertNil(old.speakerNames)
        let note = try doc.addNote(text: "Prüfen", at: 12, createdAt: Date(timeIntervalSince1970: 123))
        try doc.updateNote(note.id, text: "Später prüfen")
        XCTAssertEqual(doc.notes.first?.createdAt, note.createdAt)
        XCTAssertTrue(MeetingExport.text(doc).contains("Später prüfen"))
        let restored = try JSONDecoder().decode(MeetingDocument.self, from: JSONEncoder().encode(doc))
        XCTAssertEqual(restored.notes, doc.notes)
        try doc.deleteNote(note.id)
        XCTAssertTrue(doc.notes.isEmpty)
        XCTAssertThrowsError(try doc.addNote(text: "x", at: .nan))
        XCTAssertThrowsError(try doc.updateNote(note.id, text: "x"))
    }

    func testNamesRequireSpeakerAndLiteralEvidence() throws {
        var doc = document()
        try doc.setSpeakerName("Anna", for: "s1")
        XCTAssertEqual(doc.speakerNames?["s1"], "Anna")
        XCTAssertThrowsError(try doc.setSpeakerName("Berta", for: "s1"))
        XCTAssertThrowsError(try doc.setSpeakerName("Anna", for: "unknown"))
        let restored = try JSONDecoder().decode(MeetingDocument.self, from: JSONEncoder().encode(doc))
        XCTAssertEqual(restored.speakerNames, doc.speakerNames)
    }

    func testUnsubstantiatedAnswerAndForgedEvidence() throws {
        let doc = document()
        let unsupported = Data(#"{"text":"Unbekannt","evidence":[],"unsupported":true,"calculation":"Keine Quelle"}"#.utf8)
        XCTAssertTrue(try MeetingQuestions.validate(unsupported, document: doc).unsupported)
        let forged = Data(#"{"text":"Berta","evidence":[{"segmentId":"final:7","start":10,"end":20,"speaker":"s1","quote":"Berta"}],"unsupported":false,"calculation":""}"#.utf8)
        XCTAssertThrowsError(try MeetingQuestions.validate(forged, document: doc))
        let silent = Data(#"{"text":"Behauptung","evidence":[],"unsupported":false,"calculation":""}"#.utf8)
        XCTAssertThrowsError(try MeetingQuestions.validate(silent, document: doc))
    }

    func testEvidenceVersionAndJumpSurviveRefinementByTimeNotIndex() throws {
        var doc = document()
        let data = Data(#"{"text":"Anna übernimmt","evidence":[{"segmentId":"final:7","start":10,"end":20,"speaker":"s1","quote":"Anna übernimmt"}],"unsupported":false,"calculation":"Wörtliche Fundstelle"}"#.utf8)
        let answer = try MeetingQuestions.validate(data, document: doc)
        XCTAssertEqual(answer.transcriptVersion, try doc.transcriptVersion())
        doc.segments = [.init(index: 99, start: 9, end: 15, text: "Anna übernimmt", speaker: "s1"),
                        .init(index: 100, start: 15, end: 22, text: "die Aufgabe.", speaker: "s1")]
        XCTAssertNotEqual(answer.transcriptVersion, try doc.transcriptVersion())
        let jump = try answer.resolveEvidence(0, in: doc)
        XCTAssertEqual(jump.second, 10)
        XCTAssertEqual(jump.segmentIds, ["final:99", "final:100"])
        XCTAssertTrue(jump.transcriptChanged)
        doc.segments = []
        XCTAssertThrowsError(try answer.resolveEvidence(0, in: doc))
        XCTAssertThrowsError(try answer.resolveEvidence(0, in: document()))
    }

    func testRefinedLiveSegmentsReplaceCoveredFinalSegmentsAndRebindJump() throws {
        var doc = document()
        let data = Data(#"{"text":"Anna","evidence":[{"segmentId":"final:7","start":10,"end":20,"speaker":"s1","quote":"Anna"}],"unsupported":false,"calculation":"Zitat"}"#.utf8)
        let answer = try MeetingQuestions.validate(data, document: doc)
        doc.liveSegments = [.init(id: "refined-a", start: 10, end: 14, text: "Anna", speaker: "s1", refined: true),
                            .init(id: "refined-b", start: 14, end: 20, text: "übernimmt die Aufgabe.", speaker: "s1", refined: true)]
        let jump = try answer.resolveEvidence(0, in: doc)
        XCTAssertEqual(jump.segmentIds, ["refined-a", "refined-b"])
        XCTAssertTrue(jump.transcriptChanged)
        XCTAssertThrowsError(try MeetingQuestions.validate(data, document: doc))
    }

    func testEvidenceRejectsWrongTimesSpeakerAndMissingConsent() throws {
        var doc = document()
        let valid = #"{"text":"Anna","evidence":[{"segmentId":"final:7","start":10,"end":20,"speaker":"s1","quote":"Anna"}],"unsupported":false,"calculation":"Zitat"}"#
        for invalid in [valid.replacingOccurrences(of: "\"start\":10", with: "\"start\":11"),
                        valid.replacingOccurrences(of: "\"speaker\":\"s1\"", with: "\"speaker\":\"s2\"") ] {
            XCTAssertThrowsError(try MeetingQuestions.validate(Data(invalid.utf8), document: doc))
        }
        doc.consent = nil
        XCTAssertThrowsError(try MeetingQuestions.validate(Data(valid.utf8), document: doc))
    }

    func testPlaybackBounds() {
        XCTAssertEqual(MeetingPlayback.position(90, duration: 60), 60)
        XCTAssertEqual(MeetingPlayback.position(-1, duration: 60), 0)
        XCTAssertNil(MeetingPlayback.position(.nan, duration: 60))
        XCTAssertEqual(MeetingPlayback.rate(9), 2)
        XCTAssertNil(MeetingPlayback.rate(.infinity))
    }

    func testQuestionUsesModelSessionFiltersConsentAndRejectsMissingConsent() async throws {
        var doc = document()
        // Ab 20 Sekunden keine KI-Freigabe; diese Stelle darf den Prompt nie erreichen.
        try doc.consent?.append(.init(confirmedAt: Date(timeIntervalSince1970: 1), channel: .import,
            reason: .personJoined, scopes: [.recording, .transcription], purpose: "Test",
            controller: "Test", retentionDays: 1, audioOffset: 20))
        doc.segments.append(.init(index: 8, start: 20, end: 30, text: "Gesperrter Inhalt"))
        let probe = QuestionProbe()
        let model = QuestionModel(probe: probe,
            reply: #"{"text":"Unbekannt","evidence":[],"unsupported":true,"calculation":"Keine Quelle"}"#)
        let session = try await ModelGate.open(model, purpose: .meetingMinutes, subjectId: doc.id.uuidString,
            dataCategories: ["Transkript", "Teilnehmernamen"], state: ModelAccessState())
        let result = try await MeetingQuestions.answer("Wer?", document: doc, session: session)
        XCTAssertTrue(result.unsupported)
        var requests = await probe.requests
        XCTAssertEqual(requests.count, 1)
        XCTAssertTrue(requests[0].messages.last?.text.contains("Anna übernimmt") == true)
        XCTAssertFalse(requests[0].messages.last?.text.contains("Gesperrter Inhalt") == true)
        let incomplete = try await ModelGate.open(model, purpose: .meetingMinutes, subjectId: doc.id.uuidString,
            dataCategories: [], state: ModelAccessState())
        do {
            _ = try await MeetingQuestions.answer("Wer?", document: doc, session: incomplete)
            XCTFail("Sitzung ohne gebundenen Datenumfang verwendet")
        } catch { XCTAssertEqual(error as? ModelFailure, .consentMissing) }
        doc.consent = nil
        do {
            _ = try await MeetingQuestions.answer("Wer?", document: doc, session: session)
            XCTFail("Ohne Einwilligung gesendet")
        } catch { XCTAssertEqual(error as? ModelFailure, .consentMissing) }
        requests = await probe.requests
        XCTAssertEqual(requests.count, 1)
    }

    func testArchivePersistsNotesAndSpeakerNamesAcrossInterleavedTranscriptWrites() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let source = root.appendingPathComponent("source.wav")
        try Data([1]).write(to: source)
        let folder = root.appendingPathComponent("archive")
        let archive = try MeetingArchive(root: folder, quota: 100)
        let doc = try await archive.importMedia(source, duration: 60)
        let note = try await archive.addNote(doc.id, text: "Notiz", at: 10)
        try await archive.appendChunk(doc.id, offset: 0, nextOffset: 60,
            segments: [.init(index: 0, start: 0, end: 60, text: "Anna spricht.", speaker: "s1")])
        try await archive.updateNote(doc.id, noteId: note.id, text: "Geändert")
        try await archive.setSpeakerName(doc.id, speaker: "s1", name: "Anna")
        let reopened = try MeetingArchive(root: folder, quota: 100)
        let restored = try await reopened.load(doc.id)
        XCTAssertEqual(restored.notes.first?.text, "Geändert")
        XCTAssertEqual(restored.segments.count, 1)
        XCTAssertEqual(restored.speakerNames?["s1"], "Anna")
        try await reopened.deleteNote(doc.id, noteId: note.id)
        let deleted = try await reopened.load(doc.id)
        XCTAssertTrue(deleted.notes.isEmpty)
    }

    func testExternalQuestionRouteRequiresExistingModelConsent() async throws {
        let doc = document(), probe = QuestionProbe()
        let route = ModelRoute.endpoint(id: UUID())
        let model = QuestionModel(route: route, probe: probe, reply: "unused")
        let state = ModelAccessState(targets: [route: ModelResolvedTarget(vendor: "Test",
            url: URL(string: "https://example.invalid/v1/chat/completions")!)])
        do {
            _ = try await ModelGate.open(model, purpose: .meetingMinutes, subjectId: doc.id.uuidString,
                dataCategories: ["Transkript", "Teilnehmernamen"], state: state)
            XCTFail("Externe Route ohne Modellfreigabe geöffnet")
        } catch { XCTAssertEqual(error as? ModelFailure, .consentMissing) }
        let requests = await probe.requests
        XCTAssertTrue(requests.isEmpty)
    }
}
