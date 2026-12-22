import XCTest
@testable import VoiceCore

private actor QuestionProbe {
    var requests: [ModelRequest] = []
    func record(_ request: ModelRequest) { requests.append(request) }
}

private actor QuestionPause {
    private var arrived = false
    private var released = false
    private var arrival: CheckedContinuation<Void, Never>?
    private var release: CheckedContinuation<Void, Never>?
    func wait() async {
        arrived = true; arrival?.resume(); arrival = nil
        if !released { await withCheckedContinuation { release = $0 } }
    }
    func waitUntilPaused() async {
        if !arrived { await withCheckedContinuation { arrival = $0 } }
    }
    func resume() { released = true; release?.resume(); release = nil }
}

private struct QuestionModel: ModelProvider {
    var route: ModelRoute = .local(modelId: "question-test")
    let probe: QuestionProbe
    let reply: String
    var failure: ModelFailure? = nil
    var pause: QuestionPause? = nil
    func stream(_ request: ModelRequest, authorization: ModelAuthorization) -> AsyncThrowingStream<ModelEvent, Error> {
        AsyncThrowingStream { continuation in
            let task = Task {
                do {
                    if let failure { throw failure }
                    await pause?.wait()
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
    func testDuplicateProjectionKeepsLegacyTranscriptAndProofResolvable() throws {
        var doc = document()
        let oldSegments = doc.segments
        let rawReply = try reply(doc, texts: ["Anna übernimmt die Aufgabe."], quotes: ["Anna übernimmt die Aufgabe."])
        let answer = try MeetingQuestions.validate(rawReply, document: doc)
        let refined = LiveSegment(id: "w7", start: 10.2, end: 20.2,
            text: "Anna übernimmt die Aufgabe.", speaker: "s1", refined: true)
        doc.liveSegments = [refined]
        let restored = try JSONDecoder().decode(MeetingDocument.self, from: JSONEncoder().encode(doc))
        XCTAssertEqual(restored.segments, oldSegments)
        XCTAssertEqual(restored.liveSegments, [refined])
        XCTAssertEqual(restored.minutesSegments().map(\.id), ["final:7", "w7"])
        XCTAssertEqual(restored.questionSegments(), [refined])
        XCTAssertEqual(LiveRefinement.displayTarget(for: "final:7", in: restored.minutesSegments()), "w7")
        let jump = try answer.resolveEvidence(0, in: restored)
        XCTAssertEqual(jump.second, 10)
        XCTAssertEqual(jump.segmentIds, ["w7"])
        XCTAssertTrue(jump.transcriptChanged)
        // Alte Protokoll-Belege bleiben gegen die unveränderten Originalsegmente prüfbar.
        let raw = #"{"items":[{"kind":"summary","text":"Anna übernimmt die Aufgabe.","quote":"Anna übernimmt die Aufgabe.","evidence":["final:7"]}]}"#
        XCTAssertEqual(try MinutesResult.decode(raw, segments: restored.minutesSegments()).items.count, 1)
    }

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

    private func reply(_ doc: MeetingDocument, texts: [String], quotes: [String],
                       version: String? = nil, start: Double = 10, speaker: String = "s1") throws -> Data {
        let boundVersion = try version ?? doc.transcriptVersion()
        let claims: [[String: Any]] = zip(texts, quotes).map { text, quote in
            let evidence: [[String: Any]] = quote.isEmpty ? [] : [[
                "segmentId": "final:7", "start": start, "end": 20, "speaker": speaker,
                "quote": quote, "transcriptVersion": boundVersion
            ]]
            return ["text": text, "evidence": evidence]
        }
        return try JSONSerialization.data(withJSONObject: ["claims": claims, "calculation": ""])
    }

    func testSelfIntroductionIsOnlySuggestionAndUserAssignmentIsExported() throws {
        var doc = document()
        doc.segments[0].text = "Ich bin Anna. Anna übernimmt die Aufgabe."
        try doc.setSpeakerName("Anna", for: "s1")
        XCTAssertEqual(doc.suggestedSpeakerNames?["s1"], "Anna")
        XCTAssertNil(doc.speakerNames?["s1"])
        XCTAssertNil(doc.verifiedSpeakerName(for: "s1"))
        XCTAssertFalse(MeetingExport.text(doc).contains("[Anna]"))
        try doc.setSpeakerName("Berta", for: "s1", userAssigned: true)
        let restored = try JSONDecoder().decode(MeetingDocument.self, from: JSONEncoder().encode(doc))
        XCTAssertEqual(restored.verifiedSpeakerName(for: "s1"), "Berta")
        XCTAssertTrue(MeetingExport.text(restored).contains("[Berta]"))
        // Ein späterer automatischer Vorschlag darf die Nutzerzuordnung nicht überschreiben.
        try doc.setSpeakerName("Anna", for: "s1")
        XCTAssertEqual(doc.verifiedSpeakerName(for: "s1"), "Berta")
        try doc.setSpeakerName(nil, for: "s1")
        XCTAssertNil(doc.verifiedSpeakerName(for: "s1"))
        XCTAssertNil(doc.suggestedSpeakerNames?["s1"])
        XCTAssertThrowsError(try doc.setSpeakerName("Anna", for: "unknown", userAssigned: true))
    }

    func testLegacyUnassignedNameDecodesAsSuggestionEvenWithSelfIntroduction() throws {
        var doc = document()
        doc.segments[0].text = "Ich bin Anna, unserer Projektleiterin, gestern begegnet."
        doc.speakerNames = ["s1": "Anna"]
        let restored = try JSONDecoder().decode(MeetingDocument.self, from: JSONEncoder().encode(doc))
        XCTAssertEqual(restored.suggestedSpeakerNames?["s1"], "Anna")
        XCTAssertNil(restored.speakerNames?["s1"])
        XCTAssertNil(restored.verifiedSpeakerName(for: "s1"))
        XCTAssertFalse(MeetingExport.text(restored).contains("[Anna]"))
    }

    func testSelfIntroductionMustBelongToNamedSpeaker() throws {
        var doc = document()
        doc.segments.append(.init(index: 8, start: 20, end: 30, text: "Hier spricht Anna.", speaker: "s2"))
        XCTAssertThrowsError(try doc.setSpeakerName("Anna", for: "s1"))
        try doc.setSpeakerName("Anna", for: "s2")
        XCTAssertEqual(doc.suggestedSpeakerNames?["s2"], "Anna")
        XCTAssertNil(doc.verifiedSpeakerName(for: "s2"))
    }

    func testPassiveParaphraseIsCitedWithoutSemanticVerification() throws {
        let doc = document()
        let data = try reply(doc, texts: ["Die Aufgabe wird von Anna übernommen."],
                             quotes: ["ANNA übernimmt   die Aufgabe!"])
        let answer = try MeetingQuestions.validate(data, document: doc)
        XCTAssertFalse(answer.unsupported)
        XCTAssertTrue(answer.claims[0].cited)
        XCTAssertEqual(answer.evidence.count, 1)
    }

    func testQuoteNormalizationPreservesSymbols() throws {
        var doc = document()
        doc.segments[0].text = "Kosten: 10 €."
        let answer = try MeetingQuestions.validate(reply(doc, texts: ["Kosten"], quotes: ["Kosten: 10 $"]),
                                                   document: doc)
        XCTAssertTrue(answer.unsupported)
        XCTAssertFalse(answer.claims[0].cited)
    }

    func testQuoteNormalizationPreservesInternalPunctuationAndNumbers() throws {
        for (text, quote) in [
            ("Saldo: -10 EUR.", "Saldo: 10 EUR."),
            ("Saldo: 10 EUR.", "Saldo: -10 EUR."),
            ("Anteil: 1,5.", "Anteil: 15."),
            ("Anteil: 1.5.", "Anteil: 15."),
            ("Saldo: 1.000 EUR.", "Saldo: 1000 EUR."),
            ("Rabatt: 20 %.", "Rabatt: 20."),
            ("Rabatt: 20%.", "Rabatt: 20."),
            ("Anna übernimmt die Aufgabe.", "Anna, übernimmt die Aufgabe."),
            ("Anna übernimmt nicht die Aufgabe.", "Anna übernimmt die Aufgabe."),
            ("Saldo: -10 EUR.", "10 EUR"),
            ("Saldo: - 10 EUR.", "10 EUR"),
            ("- .5 EUR", ".5 EUR"),
            ("- ,5 EUR", ",5 EUR"),
            ("-10", "10"),
            ("20 %", "20"),
            ("Anteil: 1,5.", "5"),
            ("Anteil: .5.", "Anteil: 5."),
            ("Wort", "!Wort"),
            ("Wort", "(Wort)"),
            ("Wort", "Wort,"),
            ("Wort", "Wort;"),
            ("!Wort", "Wort"),
            ("x/Wort", "Wort"),
            ("x-Wort", "Wort"),
            ("Wortlaut", "Wort"),
            ("Wort5", "Wort"),
            ("Wort%", "Wort"),
            ("Wort,5", "Wort"),
            ("Wort.5", "Wort"),
            ("Wort", "\"Wort"),
            ("Wort", "…")
        ] {
            var doc = document()
            doc.segments[0].text = text
            let answer = try MeetingQuestions.validate(reply(doc, texts: ["Behauptung"], quotes: [quote]),
                                                       document: doc)
            XCTAssertTrue(answer.unsupported, "\(quote) aus \(text)")
            XCTAssertFalse(answer.claims[0].cited, "\(quote) aus \(text)")
        }
    }

    func testQuoteNormalizationAcceptsOnlyMinimalNormalizationAndBoundaries() throws {
        for (text, quote) in [
            ("Anna übernimmt die Aufgabe.", "Anna übernimmt die Aufgabe."),
            ("Anna übernimmt die Aufgabe", "„ANNA übernimmt   die Aufgabe!“"),
            ("Anna sagt: „Das klappt.“", "Anna sagt: \"Das klappt.\""),
            ("Anna sagt: «Das klappt.»", "Anna sagt: \"Das klappt.\""),
            ("So geht’s – heute.", "So geht's - heute."),
            ("So geht‘s — heute.", "So geht's - heute."),
            ("So geht's ‒ heute.", "So geht's - heute."),
            ("So geht's ― heute.", "So geht's - heute."),
            ("Saldo: −10 EUR.", "Saldo: -10 EUR."),
            ("Café", "Cafe\u{0301}"),
            ("Cafe\u{0301}", "Café"),
            ("Wort", "Wort…"),
            ("Wort", "'Wort?'"),
            ("Wort", "„Wort“."),
            ("(Wort)", "Wort"),
            ("[Wort]", "Wort"),
            ("{Wort}", "Wort"),
            ("«Wort»", "Wort"),
            ("‹Wort›", "Wort"),
            ("Wort. Danach", "Wort"),
            ("Wort, danach", "Wort"),
            ("Kosten: 10 €.", "Kosten: 10."),
            ("Anna übernimmt\n\tdie Aufgabe.", "Anna übernimmt die Aufgabe."),
            ("Saldo: -10 EUR.", "Saldo: -10 EUR."),
            ("Anteil: 1,5 und 20 %.", "Anteil: 1,5 und 20 %.")
        ] {
            var doc = document()
            doc.segments[0].text = text
            let answer = try MeetingQuestions.validate(reply(doc, texts: ["Behauptung"], quotes: [quote]),
                                                       document: doc)
            XCTAssertFalse(answer.unsupported, "\(quote) aus \(text)")
            XCTAssertTrue(answer.claims[0].cited, "\(quote) aus \(text)")
        }
    }

    func testNegationBeforeQuoteIsDeliberatelyAllowedForUserInspection() throws {
        var doc = document()
        doc.segments[0].text = "nicht zustimmen"
        // Fundstelle, keine semantische Prüfung: Der Nutzer prüft den Kontext per Sprung.
        let answer = try MeetingQuestions.validate(reply(doc, texts: ["Behauptung"], quotes: ["zustimmen"]),
                                                   document: doc)
        XCTAssertTrue(answer.claims[0].cited)
    }

    func testForgedMissingAndStaleQuotesAreUncited() throws {
        let doc = document()
        for (quote, version) in [("Berta übernimmt", try doc.transcriptVersion()),
                                 ("", try doc.transcriptVersion()),
                                 ("Anna übernimmt", "old-version")] {
            let answer = try MeetingQuestions.validate(reply(doc, texts: ["Behauptung"], quotes: [quote],
                                                             version: version), document: doc)
            XCTAssertTrue(answer.unsupported)
            XCTAssertFalse(answer.claims[0].cited)
            XCTAssertTrue(answer.evidence.isEmpty)
        }
        let missingVersion = Data(#"{"claims":[{"text":"Anna","evidence":[{"segmentId":"final:7","start":10,"end":20,"speaker":"s1","quote":"Anna"}]}],"calculation":""}"#.utf8)
        XCTAssertTrue(try MeetingQuestions.validate(missingVersion, document: doc).unsupported)
    }

    func testQuoteFromPriorTranscriptVersionIsUncitedEvenIfQuoteStillExists() throws {
        var doc = document()
        let data = try reply(doc, texts: ["Aufgabe übernommen"], quotes: ["Anna übernimmt"])
        doc.segments[0].text += " Weitere Information."
        let answer = try MeetingQuestions.validate(data, document: doc)
        XCTAssertTrue(answer.unsupported)
        XCTAssertFalse(answer.claims[0].cited)
        XCTAssertEqual(answer.transcriptVersion, try doc.transcriptVersion())
    }

    func testMixedAnswerPreservesCitationStatusPerClaim() throws {
        let doc = document()
        let answer = try MeetingQuestions.validate(reply(doc, texts: ["Aufgabe übernommen", "Erfunden"],
                                                         quotes: ["Anna übernimmt", "Berta"]), document: doc)
        XCTAssertFalse(answer.unsupported)
        XCTAssertEqual(answer.claims.map(\.cited), [true, false])
        XCTAssertEqual(answer.claims[1].text, "Erfunden")
        XCTAssertEqual(answer.evidence.count, 1)
        XCTAssertTrue(answer.claims[1].evidence.isEmpty)
        let restored = try JSONDecoder().decode(MeetingAnswer.self, from: JSONEncoder().encode(answer))
        XCTAssertEqual(restored, answer)
    }

    func testValidCitationSurvivesInvalidCitationInSameClaim() throws {
        let doc = document()
        let data = try reply(doc, texts: ["Aufgabe"], quotes: ["Anna übernimmt"])
        var object = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        var claims = try XCTUnwrap(object["claims"] as? [[String: Any]])
        var evidence = try XCTUnwrap(claims[0]["evidence"] as? [[String: Any]])
        var forged = evidence[0]; forged["quote"] = "Berta"
        evidence.append(forged); claims[0]["evidence"] = evidence; object["claims"] = claims
        let answer = try MeetingQuestions.validate(JSONSerialization.data(withJSONObject: object), document: doc)
        XCTAssertTrue(answer.claims[0].cited)
        XCTAssertEqual(answer.claims[0].evidence.count, 1)
    }

    func testEmptyAndBlankClaimsAreRejected() throws {
        let doc = document()
        for json in [#"{"claims":[],"calculation":""}"#,
                     #"{"claims":[{"text":"  ","evidence":[]}],"calculation":""}"#] {
            XCTAssertThrowsError(try MeetingQuestions.validate(Data(json.utf8), document: doc))
        }
    }

    func testEvidenceVersionAndJumpSurviveRefinementByTimeNotIndex() throws {
        var doc = document()
        let data = try reply(doc, texts: ["Anna übernimmt"], quotes: ["Anna übernimmt"])
        let answer = try MeetingQuestions.validate(data, document: doc)
        doc.segments = [.init(index: 99, start: 9, end: 15, text: "Anna übernimmt", speaker: "s1"),
                        .init(index: 100, start: 15, end: 22, text: "die Aufgabe.", speaker: "s1")]
        let jump = try answer.resolveEvidence(0, in: doc)
        XCTAssertEqual(jump.second, 10)
        XCTAssertEqual(jump.segmentIds, ["final:99", "final:100"])
        XCTAssertTrue(jump.transcriptChanged)
        XCTAssertTrue(try MeetingQuestions.validate(data, document: doc).unsupported)
        doc.segments = []
        XCTAssertThrowsError(try answer.resolveEvidence(0, in: doc))
        XCTAssertThrowsError(try answer.resolveEvidence(0, in: document()))
    }

    func testRefinedLiveSegmentsReplaceCoveredFinalSegmentsAndRebindJump() throws {
        var doc = document()
        let data = try reply(doc, texts: ["Anna"], quotes: ["Anna"])
        let answer = try MeetingQuestions.validate(data, document: doc)
        doc.liveSegments = [.init(id: "refined-a", start: 10, end: 14, text: "Anna", speaker: "s1", refined: true),
                            .init(id: "refined-b", start: 14, end: 20, text: "übernimmt die Aufgabe.", speaker: "s1", refined: true)]
        let jump = try answer.resolveEvidence(0, in: doc)
        XCTAssertEqual(jump.segmentIds, ["refined-a", "refined-b"])
        XCTAssertTrue(jump.transcriptChanged)
        XCTAssertTrue(try MeetingQuestions.validate(data, document: doc).unsupported)
    }

    func testEvidenceWithWrongTimesSpeakerOrMissingConsentIsUncited() throws {
        var doc = document()
        let wrongTime = try reply(doc, texts: ["Anna"], quotes: ["Anna"], start: 11)
        let wrongSpeaker = try reply(doc, texts: ["Anna"], quotes: ["Anna"], speaker: "s2")
        let valid = try reply(doc, texts: ["Anna"], quotes: ["Anna"])
        for invalid in [wrongTime, wrongSpeaker] {
            XCTAssertTrue(try MeetingQuestions.validate(invalid, document: doc).unsupported)
        }
        doc.consent = nil
        XCTAssertTrue(try MeetingQuestions.validate(valid, document: doc).unsupported)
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
            reply: #"{"claims":[{"text":"Unbekannt","evidence":[]}],"calculation":"Keine Quelle"}"#)
        let session = try await ModelGate.open(model, purpose: .meetingMinutes, subjectId: doc.id.uuidString,
            dataCategories: ["Transkript", "Teilnehmernamen"], state: ModelAccessState())
        let result = try await MeetingQuestions.answer("Wer?", document: doc, session: session)
        XCTAssertTrue(result.unsupported)
        var requests = await probe.requests
        XCTAssertEqual(requests.count, 1)
        XCTAssertTrue(requests[0].messages.first?.text.contains("claims") == true)
        XCTAssertTrue(requests[0].messages.first?.text.contains(try doc.transcriptVersion()) == true)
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
            segments: [.init(index: 0, start: 0, end: 60, text: "Hier spricht Anna.", speaker: "s1")])
        try await archive.updateNote(doc.id, noteId: note.id, text: "Geändert")
        try await archive.setSpeakerName(doc.id, speaker: "s1", name: "Anna")
        let reopened = try MeetingArchive(root: folder, quota: 100)
        let restored = try await reopened.load(doc.id)
        XCTAssertEqual(restored.notes.first?.text, "Geändert")
        XCTAssertEqual(restored.segments.count, 1)
        XCTAssertEqual(restored.suggestedSpeakerNames?["s1"], "Anna")
        try await reopened.deleteNote(doc.id, noteId: note.id)
        let deleted = try await reopened.load(doc.id)
        XCTAssertTrue(deleted.notes.isEmpty)
    }

    func testExternalQuestionRouteRequiresExistingModelConsent() async throws {
        let doc = document(), probe = QuestionProbe()
        let route = ModelRoute.endpoint(id: UUID())
        let model = QuestionModel(route: route, probe: probe, reply: "unused")
        let state = ModelAccessState(policy: .open, targets: [route: ModelResolvedTarget(vendor: "Test",
            url: URL(string: "https://example.invalid/v1/chat/completions")!)])
        do {
            _ = try await ModelGate.open(model, purpose: .meetingMinutes, subjectId: doc.id.uuidString,
                dataCategories: ["Transkript", "Teilnehmernamen"], state: state)
            XCTFail("Externe Route ohne Modellfreigabe geöffnet")
        } catch { XCTAssertEqual(error as? ModelFailure, .consentMissing) }
        let requests = await probe.requests
        XCTAssertTrue(requests.isEmpty)
    }
    func testCitationDoesNotClaimSemanticTruth() throws {
        let doc = document()
        let data = try reply(doc, texts: ["Berta übernimmt"], quotes: ["Anna übernimmt"])
        XCTAssertTrue(try MeetingQuestions.validate(data, document: doc).claims[0].cited)
    }

    func testExportRejectsLegacyMentionAndAcceptsExplicitUserAssignment() throws {
        var doc = document()
        doc.speakerNames = ["s1": "Anna"]
        XCTAssertFalse(MeetingExport.text(doc).contains("[Anna]"))
        try doc.setSpeakerName("Berta", for: "s1", userAssigned: true)
        let restored = try JSONDecoder().decode(MeetingDocument.self, from: JSONEncoder().encode(doc))
        XCTAssertTrue(MeetingExport.text(restored).contains("[Berta]"))
        try doc.setSpeakerName(nil, for: "s1")
        XCTAssertFalse(MeetingExport.text(doc).contains("[Berta]"))
    }

    func testQuestionFitsSmallContextAndSelectsRelevantLateSegment() async throws {
        var doc = document()
        doc.segments = (0..<50).map { .init(index: $0, start: 0, end: 1,
            text: String(repeating: "Unwichtiger Inhalt. ", count: 100)) }
        doc.segments.append(.init(index: 99, start: 10, end: 20, text: "Anna übernimmt die Aufgabe."))
        let probe = QuestionProbe()
        let model = QuestionModel(probe: probe,
            reply: #"{"claims":[{"text":"Unbekannt","evidence":[]}],"calculation":""}"#)
        let session = try await ModelGate.open(model, purpose: .meetingMinutes, subjectId: doc.id.uuidString,
            dataCategories: ["Transkript", "Teilnehmernamen"], state: ModelAccessState())
        _ = try await MeetingQuestions.answer("Welche Aufgabe übernimmt Anna?", document: doc,
            session: session, contextTokens: 4096)
        let requests = await probe.requests
        let request = try XCTUnwrap(requests.first)
        XCTAssertLessThanOrEqual(request.messages.reduce(0) { $0 + $1.text.utf8.count } + request.maxTokens + 256, 4096)
        XCTAssertLessThanOrEqual(request.maxTokens, 1024)
        XCTAssertTrue(request.messages.last?.text.contains("Anna übernimmt") == true)
    }

    func testQuestionRechecksDocumentImmediatelyBeforeSending() async throws {
        let doc = document(), probe = QuestionProbe()
        let model = QuestionModel(probe: probe, reply: "unused")
        let session = try await ModelGate.open(model, purpose: .meetingMinutes, subjectId: doc.id.uuidString,
            dataCategories: ["Transkript", "Teilnehmernamen"], state: ModelAccessState())
        do {
            _ = try await MeetingQuestions.answer("Wer?", document: doc, session: session,
                beforeSend: { throw ModelFailure.stateChanged })
            XCTFail("Gelöschtes Dokument gesendet")
        } catch { XCTAssertEqual(error as? ModelFailure, .stateChanged) }
        let requests = await probe.requests
        XCTAssertTrue(requests.isEmpty)
    }

    @MainActor
    func testQuestionTriesNextCandidateAfterMemoryFailureAndChecksItsGate() async throws {
        let doc = document(), probe = QuestionProbe()
        let first = ModelChoice(route: .local(modelId: "qwen"), label: "Qwen", contextTokens: 4096)
        let second = ModelChoice(route: .local(modelId: "apple"), label: "Apple", contextTokens: 4096)
        let external = ModelChoice(route: .endpoint(id: UUID()), label: "Extern", contextTokens: 4096)
        let state = ModelAccessState(policy: .open, targets: [external.route: ModelResolvedTarget(vendor: "Test",
            url: URL(string: "https://example.invalid/v1/chat/completions")!)])
        var attempted: [ModelRoute] = []
        let reply = #"{"claims":[{"text":"Unbekannt","evidence":[]}],"calculation":""}"#
        let answer = try await MeetingQuestions.answer("Wer?", document: doc, candidates: [first, external, second]) { choice in
            attempted.append(choice.route)
            return try await ModelGate.open(QuestionModel(route: choice.route, probe: probe, reply: reply,
                failure: choice == first ? .unavailable : nil),
                purpose: .meetingMinutes, subjectId: doc.id.uuidString,
                dataCategories: ["Transkript", "Teilnehmernamen"], state: state)
        }
        XCTAssertTrue(answer.unsupported)
        XCTAssertEqual(attempted, [first.route, external.route, second.route])
        let requests = await probe.requests
        XCTAssertEqual(requests.count, 1)
    }

    func testCancelledLocalQuestionDoesNotSend() async throws {
        let doc = document(), probe = QuestionProbe(), pause = QuestionPause()
        let model = QuestionModel(probe: probe, reply: "unused", pause: pause)
        let session = try await ModelGate.open(model, purpose: .meetingMinutes, subjectId: doc.id.uuidString,
            dataCategories: ["Transkript", "Teilnehmernamen"], state: ModelAccessState())
        let task = Task { try await MeetingQuestions.answer("Wer?", document: doc, session: session) }
        await pause.waitUntilPaused()
        task.cancel()
        await pause.resume()
        do {
            _ = try await task.value
            XCTFail("Abgebrochene lokale Frage gesendet")
        } catch { XCTAssertTrue(error is CancellationError) }
        let requests = await probe.requests
        XCTAssertTrue(requests.isEmpty)
    }

    func testRevokedQuestionCannotSendAfterDeletion() async throws {
        let doc = document(), probe = QuestionProbe(), pause = QuestionPause()
        let route = ModelRoute.endpoint(id: UUID())
        let state = ModelAccessState(policy: .open, targets: [route: ModelResolvedTarget(vendor: "Test",
            url: URL(string: "https://example.invalid/v1/chat/completions")!)])
        let categories = ["Transkript", "Teilnehmernamen"]
        let resolved = try await state.consentScope(route: route, purpose: .meetingMinutes,
            subjectId: doc.id.uuidString, dataCategories: categories)
        let scope = try XCTUnwrap(resolved?.0)
        await state.record(ModelConsentRecord(scope: scope, grantedAt: Date()))
        let session = try await ModelGate.open(QuestionModel(route: route, probe: probe, reply: "unused", pause: pause),
            purpose: .meetingMinutes, subjectId: doc.id.uuidString, dataCategories: categories, state: state)
        let task = Task { try await MeetingQuestions.answer("Wer?", document: doc, session: session) }
        await pause.waitUntilPaused()
        await state.revokeAll(subjectId: doc.id.uuidString)
        await pause.resume()
        do {
            _ = try await task.value
            XCTFail("Widerrufene Frage gesendet")
        } catch { XCTAssertEqual(error as? ModelFailure, .consentMissing) }
        let requests = await probe.requests
        XCTAssertTrue(requests.isEmpty)
    }

    func testUnknownPolicyBlocksExternalQuestionRoute() async throws {
        let doc = document(), probe = QuestionProbe()
        let route = ModelRoute.endpoint(id: UUID())
        let state = ModelAccessState(policy: .unknown, targets: [route: ModelResolvedTarget(vendor: "Test",
            url: URL(string: "https://example.invalid/v1/chat/completions")!)])
        do {
            _ = try await ModelGate.open(QuestionModel(route: route, probe: probe, reply: "unused"),
                purpose: .meetingMinutes, subjectId: doc.id.uuidString,
                dataCategories: ["Transkript", "Teilnehmernamen"], state: state)
            XCTFail("Unbekannte Richtlinie hat externe Route erlaubt")
        } catch { XCTAssertEqual(error as? ModelFailure, .blockedByPolicy) }
    }

}
