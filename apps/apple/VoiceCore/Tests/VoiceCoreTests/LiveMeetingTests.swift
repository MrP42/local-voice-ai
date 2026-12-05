import XCTest
@testable import VoiceCore

final class LiveScopeChangeTests: XCTestCase {
    private func record(_ reason: ConsentRecord.Reason = .start, at: Double = 0,
                        ai: Bool = false, purpose: String = "Protokoll") -> ConsentRecord {
        ConsentRecord(confirmedAt: Date(timeIntervalSince1970: 100 + at), channel: .app, reason: reason,
                      scopes: ai ? [.recording, .transcription, .aiAnalysis] : [.recording, .transcription],
                      purpose: purpose, controller: "Amt 12", retentionDays: 90, audioOffset: at)
    }

    func testGrantAndRevocationApplyOnlyAtTheirAudioBoundary() throws {
        var gate = try RecordingConsentGate(start: record())
        try gate.requestScopeChange(aiAnalysis: true, at: 10)
        XCTAssertFalse(gate.canRecord)
        XCTAssertEqual(gate.pendingConsentReason, .aiAnalysisGranted)
        XCTAssertThrowsError(try gate.confirmJoin(record(.personJoined, at: 10, ai: true)))
        for offset in [0.0, 9, 11, .infinity, .nan] {
            XCTAssertThrowsError(try gate.confirmScopeChange(record(.aiAnalysisGranted, at: offset, ai: true)))
        }
        XCTAssertThrowsError(try gate.confirmScopeChange(record(.aiAnalysisRevoked, at: 10)))
        XCTAssertThrowsError(try gate.confirmScopeChange(record(.aiAnalysisGranted, at: 10)))
        XCTAssertThrowsError(try gate.confirmScopeChange(record(.aiAnalysisGranted, at: 10, ai: true, purpose: "Anderer Zweck")))
        try gate.confirmScopeChange(record(.aiAnalysisGranted, at: 10, ai: true))
        XCTAssertTrue(gate.canRecord)
        XCTAssertFalse(gate.log.allows(.aiAnalysis, from: 0, to: 10))
        XCTAssertFalse(gate.log.allows(.aiAnalysis, from: 9, to: 11))
        XCTAssertTrue(gate.log.allows(.aiAnalysis, from: 10, to: 20))
        try gate.requestScopeChange(aiAnalysis: false, at: 20)
        try gate.confirmScopeChange(record(.aiAnalysisRevoked, at: 20))
        XCTAssertTrue(gate.canRecord)
        XCTAssertEqual(gate.kind, .meeting)
        XCTAssertTrue(gate.log.allows(.aiAnalysis, from: 10, to: 20))
        XCTAssertFalse(gate.log.allows(.aiAnalysis, from: 19, to: 21))
        XCTAssertFalse(gate.log.allows(.aiAnalysis, at: 20))
        XCTAssertTrue(gate.log.allows(.recording, from: 0, to: 40))
        XCTAssertTrue(gate.log.allows(.transcription, from: 0, to: 40))
        try gate.requestScopeChange(aiAnalysis: true, at: 30)
        try gate.confirmScopeChange(record(.aiAnalysisGranted, at: 30, ai: true))
        XCTAssertFalse(gate.log.allows(.aiAnalysis, from: 20, to: 31))
        XCTAssertTrue(gate.log.allows(.aiAnalysis, from: 30, to: 31))
        XCTAssertEqual(try JSONDecoder().decode(ConsentLog.self, from: JSONEncoder().encode(gate.log)), gate.log)
    }

    func testScopeChangeCannotStartARecordingOrRewriteTermsOrUnlockAJoin() throws {
        for reason in [ConsentRecord.Reason.aiAnalysisGranted, .aiAnalysisRevoked] {
            XCTAssertThrowsError(try RecordingConsentGate(start: record(reason, ai: reason == .aiAnalysisGranted)))
        }
        var gate = try RecordingConsentGate(start: record())
        XCTAssertThrowsError(try gate.requestScopeChange(aiAnalysis: false, at: 1))
        try gate.requestJoin(at: 5)
        XCTAssertThrowsError(try gate.requestScopeChange(aiAnalysis: true, at: 5))
        gate.cancelScopeChange()
        XCTAssertFalse(gate.canRecord)
        XCTAssertEqual(gate.pendingJoinOffset, 5)
        try gate.confirmJoin(record(.personJoined, at: 5))
        try gate.requestScopeChange(aiAnalysis: true, at: 6)
        gate.cancelScopeChange()
        XCTAssertTrue(gate.canRecord)
        XCTAssertEqual(gate.log.records.count, 2)
        var dictation = try RecordingConsentGate(start: .ownVoice())
        XCTAssertThrowsError(try dictation.requestScopeChange(aiAnalysis: true, at: 1))
    }

    @MainActor
    func testScopePersistenceFailureBlocksPCMAndRetryRevocationKeepsRecording() async throws {
        let flow = try RecordingFlow(start: record(ai: true))
        var frames = 0
        func feed() -> RecordingFlow.PCMResult {
            flow.processPCM(allowed: { true }, write: { frames += 1 }, transcribe: {})
        }
        XCTAssertEqual(feed(), .written)
        try flow.requestScopeChange(aiAnalysis: false, at: 1)
        await flow.confirmScopeChange(record(.aiAnalysisRevoked, at: 1), persist: { _ in
            await Task.yield()
            XCTAssertEqual(feed(), .blocked)
            throw VoiceError.persistence
        }, settled: { gate, failure in
            XCTAssertNotNil(failure)
            XCTAssertFalse(gate.canRecord)
        }, stop: { XCTFail("Kein Speicherstopp") })
        flow.resume()
        XCTAssertEqual(feed(), .blocked)
        XCTAssertEqual(flow.gate.log.records.count, 1)
        await flow.confirmScopeChange(record(.aiAnalysisRevoked, at: 1), persist: { candidate in
            XCTAssertFalse(candidate.log.allows(.aiAnalysis, at: 1))
            XCTAssertEqual(feed(), .blocked)
        }, settled: { gate, failure in
            XCTAssertNil(failure)
            XCTAssertTrue(gate.canRecord)
            flow.resume()
        }, stop: { XCTFail("KI-Widerruf ist kein Aufnahmeende") })
        XCTAssertEqual(feed(), .written)
        XCTAssertEqual(frames, 2)
    }

    @MainActor
    func testStorageLimitDuringScopePersistenceStopsAfterSettlingOnce() async throws {
        let flow = try RecordingFlow(start: record())
        try flow.requestScopeChange(aiAnalysis: true, at: 4)
        var events: [String] = []
        await flow.confirmScopeChange(record(.aiAnalysisGranted, at: 4, ai: true), persist: { _ in
            flow.storageLimitReached()
            await flow.stopForStorageLimit { events.append("too early") }
        }, settled: { _, failure in
            XCTAssertNil(failure)
            events.append("settled")
        }, stop: {
            await flow.complete(finalize: { events.append("stop") }, transcribe: {}, adopt: {})
        })
        XCTAssertEqual(events, ["settled", "stop"])
    }

    @MainActor
    func testCancellingScopeChangeDoesNotResumePCMOrUnlockSavingConsent() async throws {
        let flow = try RecordingFlow(start: record())
        func feed() -> RecordingFlow.PCMResult {
            flow.processPCM(allowed: { true }, write: {}, transcribe: {})
        }
        try flow.requestScopeChange(aiAnalysis: true, at: 5)
        flow.cancelScopeChange()
        XCTAssertTrue(flow.gate.canRecord)
        XCTAssertEqual(flow.gate.log.records.count, 1)
        XCTAssertEqual(feed(), .blocked)
        flow.resume()
        XCTAssertEqual(feed(), .written)
        try flow.requestScopeChange(aiAnalysis: true, at: 6)
        await flow.confirmScopeChange(record(.aiAnalysisGranted, at: 6, ai: true), persist: { _ in
            flow.cancelScopeChange()
            XCTAssertEqual(flow.gate.pendingConsentReason, .aiAnalysisGranted)
            XCTAssertEqual(feed(), .blocked)
        }, settled: { gate, failure in
            XCTAssertNil(failure)
            XCTAssertTrue(gate.log.allows(.aiAnalysis, at: 6))
        }, stop: { XCTFail("Kein Speicherstopp") })
    }

    func testLegacyReasonsStillDecodeAndRoundTripWithoutNewRequiredFields() throws {
        let json = Data(#"{"confirmedAt":0,"channel":"app","reason":"personJoined","noticeVersion":"2026-11-04","scopes":["recording","transcription"],"purpose":"Protokoll","controller":"Amt 12","retentionDays":90,"audioOffset":12}"#.utf8)
        let legacy = try JSONDecoder().decode(ConsentRecord.self, from: json)
        XCTAssertEqual(legacy.reason, .personJoined)
        XCTAssertEqual(try JSONDecoder().decode(ConsentRecord.self, from: JSONEncoder().encode(legacy)), legacy)
        for reason in [ConsentRecord.Reason.start, .personJoined, .import, .ownVoice] {
            let old = record(reason)
            XCTAssertEqual(try JSONDecoder().decode(ConsentRecord.self, from: JSONEncoder().encode(old)), old)
        }
    }

    func testRecordingSettingsPolicyLocksPipelineButAllowsIndependentPreferences() {
        for setting in [LiveRecordingSetting.recognitionLanguage, .recognitionModel, .glossary, .microphoneProcessing, .consentTerms] {
            XCTAssertEqual(setting.access(duringRecording: true), .locked)
            XCTAssertEqual(setting.access(duringRecording: false), .editable)
        }
        XCTAssertEqual(LiveRecordingSetting.aiAnalysis.access(duringRecording: true), .requiresConsent)
        for setting in [LiveRecordingSetting.appearance, .playback, .futureMeetings] {
            XCTAssertEqual(setting.access(duringRecording: true), .editable)
        }
    }
}

final class LiveMeetingTests: XCTestCase {
    func testLanguageDecodesOldAndNewLiveSegments() throws {
        let old = Data(#"{"id":"a0","start":0,"end":1,"text":"Test","isFinal":true}"#.utf8)
        XCTAssertNil(try JSONDecoder().decode(LiveSegment.self, from: old).language)
        for language in ["de", "en"] {
            let json = """
            {"id":"a0","start":0,"end":1,"text":"Test",
             "isFinal":true,"language":"\(language)"}
            """
            let segment = try JSONDecoder().decode(LiveSegment.self, from: Data(json.utf8))
            XCTAssertEqual(segment.language, language)
            let round = try JSONDecoder().decode(
                LiveSegment.self, from: JSONEncoder().encode(segment)
            )
            XCTAssertEqual(round, segment)
        }
        let null = Data("""
        {"id":"a0","start":0,"end":1,"text":"Test","isFinal":true,"language":null}
        """.utf8)
        XCTAssertNil(try JSONDecoder().decode(LiveSegment.self, from: null).language)
        XCTAssertNil(LiveSegment(id: "a0", start: 0, end: 1, text: "Test").language)
    }

    func testPiecesPreserveLanguage() {
        let segment = LiveSegment(
            id: "a0", start: 0, end: 10, text: String(repeating: "Test ", count: 200),
            language: "en"
        )
        let pieces = LivePromptBuilder.pieces(segment)
        XCTAssertGreaterThan(pieces.count, 1)
        XCTAssertTrue(pieces.allSatisfy { $0.language == "en" })
    }

    private let segs = [
        LiveSegment(id: "s1", start: 0, end: 8, text: "Wir müssen den Haushaltsantrag bis Freitag einreichen.", speaker: "Anna"),
        LiveSegment(id: "s2", start: 8, end: 15, text: "Herr Berger übernimmt die Abstimmung mit der Kämmerei.", speaker: "Anna"),
        LiveSegment(id: "s3", start: 15, end: 22, text: "Offen ist noch, ob der Personalrat beteiligt werden muss?", speaker: "Bernd"),
        LiveSegment(id: "s4", start: 22, end: 30, text: "Das klär", speaker: "Bernd", isFinal: false),
    ]

    func testAddsEvidencedItemsAndRejectsUnevidenced() {
        var state = LiveState()
        let report = state.apply(LiveDelta(summary: "Haushaltsantrag wird vorbereitet.", add: [
            .init(kind: .todo, text: "Abstimmung mit der Kämmerei", owner: "Herr Berger", evidence: ["s2"]),
            .init(kind: .todo, text: "Antrag einreichen", due: "Freitag", evidence: ["s1"]),
            .init(kind: .open, text: "Personalrat beteiligen?", evidence: ["s3"]),
            .init(kind: .decision, text: "Ohne Beleg", evidence: []),
            .init(kind: .todo, text: "Erfundene Person", owner: "Frau Meier", evidence: ["s1"]),
            .init(kind: .topic, text: "Vorläufiges Segment", evidence: ["s4"]),
            .init(kind: .suggestion, text: "Termin für die Rückmeldung festlegen?", evidence: []),
        ]), segments: segs)
        XCTAssertEqual(report.added.count, 4)
        XCTAssertEqual(report.rejections, [.missingEvidence("Ohne Beleg"), .unattributed("Erfundene Person"), .unknownEvidence("Vorläufiges Segment")])
        XCTAssertEqual(state.rejected, 3)
        XCTAssertEqual(state.items(.todo).map(\.owner), ["Herr Berger", nil])
        XCTAssertEqual(state.items(.todo)[1].due, "Freitag")
        XCTAssertEqual(state.items(.todo)[0].evidence, [LiveEvidence(transcriptVersion: 1, segmentId: "s2", start: 8, end: 15)])
        XCTAssertTrue(state.items(.suggestion)[0].isAISuggestion)
        XCTAssertEqual(state.summary, "Haushaltsantrag wird vorbereitet.")
        // Nur finalisierte Segmente zählen für den Fortschritt.
        XCTAssertEqual(state.processedThrough, 22)
    }

    func testDuplicatesMergeAndUpdatesNeedEvidence() {
        var state = LiveState()
        _ = state.apply(LiveDelta(add: [.init(kind: .topic, text: "Haushalt", evidence: ["s1"])]), segments: segs)
        let id = state.items[0].id
        let r = state.apply(LiveDelta(add: [.init(kind: .topic, text: "haushalt", evidence: ["s2"])],
                                      update: [.init(id: id, text: "Haushalt 2027", evidence: ["s1"]), .init(id: "x", evidence: ["s1"]),
                                               .init(id: id, owner: "Niemand", evidence: ["s2"])]), segments: segs)
        XCTAssertEqual(state.items.count, 1)
        XCTAssertEqual(state.items[0].text, "Haushalt 2027")
        XCTAssertEqual(state.items[0].evidence.map(\.segmentId), ["s1", "s2"])
        XCTAssertEqual(r.rejections, [.unknownItem("x"), .unattributed(id)])
        XCTAssertNotEqual(state.items[0].id, "l2-1")
    }

    func testAnsweredIsOnlyProposedUntilConfirmed() {
        var state = LiveState()
        _ = state.apply(LiveDelta(add: [.init(kind: .open, text: "Personalrat beteiligen?", evidence: ["s3"])]), segments: segs)
        let id = state.items[0].id
        let later = [LiveSegment(id: "s5", start: 30, end: 36, text: "Ja, der Personalrat muss beteiligt werden.")]
        _ = state.apply(LiveDelta(answered: [.init(id: id, evidence: ["s5"])]), segments: later)
        XCTAssertEqual(state.items[0].status, .answerProposed)
        state.rejectAnswer(id)
        XCTAssertEqual(state.items[0].status, .active)
        XCTAssertTrue(state.items[0].answerEvidence.isEmpty)
        _ = state.apply(LiveDelta(answered: [.init(id: id, evidence: ["s5"])]), segments: later)
        state.confirmDone(id)
        XCTAssertEqual(state.items[0].status, .done)
        let r = state.apply(LiveDelta(update: [.init(id: id, text: "neu", evidence: ["s5"])]), segments: later)
        XCTAssertEqual(r.rejections, [.closedItem(id)])
    }

    func testTickPolicy() {
        let p = LiveTickPolicy()
        func d(_ now: Double, _ last: Double?, _ words: Int, running: Bool = false, thermal: LiveThermal = .nominal, low: Bool = false, fg: Bool = true, ai: Bool = true) -> LiveTickPolicy.Decision {
            p.decide(now: now, lastRun: last, newWords: words, running: running, thermal: thermal, lowPower: low, foreground: fg, aiAllowed: ai)
        }
        XCTAssertEqual(d(10, nil, 50), .wait)
        XCTAssertEqual(d(10, nil, 130), .run)
        XCTAssertEqual(d(100, 0, 10), .run)
        XCTAssertEqual(d(60, 0, 260), .run)
        XCTAssertEqual(d(60, 0, 100), .wait)
        XCTAssertEqual(d(100, 0, 10, running: true), .wait)
        XCTAssertEqual(d(100, 0, 0), .wait)
        XCTAssertEqual(d(100, 0, 400, thermal: .serious), .wait)
        XCTAssertEqual(d(310, 0, 10, low: true), .run)
        XCTAssertEqual(d(100, 0, 10, thermal: .critical), .paused("KI pausiert (Wärme)"))
        XCTAssertEqual(d(100, 0, 10, fg: false), .paused("KI pausiert, holt nach dem Entsperren auf"))
        XCTAssertEqual(d(100, 0, 10, ai: false), .paused("KI-Auswertung nicht freigegeben"))
    }

    func testBudgetAddsUpAndPromptStaysInside() {
        let budget = LiveTokenBudget()
        XCTAssertGreaterThanOrEqual(budget.reserve, 0)
        XCTAssertEqual(budget.reserve + budget.instructions + budget.schema + budget.state + budget.newSegments + budget.olderEvidence + budget.output, 4096)
        XCTAssertLessThanOrEqual(LivePromptBuilder.estimate(LivePromptBuilder.instructions), budget.instructions)

        var state = LiveState()
        state.processedThrough = 8
        let many = (0..<400).map { LiveSegment(id: "n\($0)", start: Double(10 + $0 * 5), end: Double(14 + $0 * 5), text: "Wir sprechen über Punkt \($0) und seine Folgen für den Haushalt.") }
        let prompt = LivePromptBuilder.build(state: state, pending: segs + many, older: [segs[0]])
        XCTAssertLessThanOrEqual(prompt.estimatedTokens, budget.context - budget.reserve)
        XCTAssertTrue(prompt.fits)
        // Ein einzelnes überlanges Segment und eine riesige Zusammenfassung sprengen das Budget nicht.
        var big = LiveState(); big.summary = String(repeating: "Zusammenfassung ", count: 2000)
        let long = LiveSegment(id: "a99", start: 0, end: 5, text: String(repeating: "Wort ", count: 5000))
        let capped = LivePromptBuilder.build(state: big, pending: [long])
        XCTAssertTrue(capped.fits)
        XCTAssertLessThanOrEqual(capped.estimatedTokens, budget.context - budget.reserve)
        // Nicht gekürzt, sondern geteilt: nur gesendete Teilstücke zählen als Beleg und Fortschritt.
        XCTAssertFalse(capped.segments.isEmpty)
        XCTAssertTrue(capped.segments.allSatisfy { $0.id.hasPrefix("a99.") && capped.input.contains($0.text) })
        XCTAssertLessThan(capped.through, 5)
        big.processedThrough = capped.through
        let next = LivePromptBuilder.build(state: big, pending: [long])
        XCTAssertTrue(next.fits)
        XCTAssertNotEqual(next.segments.first?.id, capped.segments.first?.id)
        XCTAssertGreaterThan(next.through, capped.through)
        let all = LivePromptBuilder.pieces(long)
        XCTAssertTrue(all.allSatisfy { $0.text.count <= LivePromptBuilder.pieceChars })
        // Stabil: anderes Budget, gleiche Stücke unter gleicher ID.
        var small = LiveTokenBudget(); small.newSegments = 300
        let other = LivePromptBuilder.build(state: big, pending: [long], budget: small)
        for p in other.segments { XCTAssertEqual(all.first { $0.id == p.id }, p) }
        XCTAssertEqual(all.map(\.text).joined(separator: " "), long.text.trimmingCharacters(in: .whitespaces))
        XCTAssertEqual(all.last?.end, 5)
        XCTAssertEqual(LiveSegment.baseId("a99.3"), "a99")
        XCTAssertFalse(prompt.segments.contains { $0.id == "s4" }, "vorläufige Segmente nie auswerten")
        XCTAssertTrue(prompt.segments.contains { $0.id == "s1" }, "ältere Belege gezielt nachgeladen")
        XCTAssertTrue(prompt.input.contains("[s2] Anna: Herr Berger"))
        XCTAssertLessThan(prompt.through, many.last!.end, "Rest kommt im nächsten Takt")
        XCTAssertEqual(prompt.through, prompt.segments.last!.end)
    }

    func testStateCompactionDropsDoneThenOldTopics() {
        var state = LiveState()
        state.summary = "Kurz."
        let seg = (0..<120).map { LiveSegment(id: "t\($0)", start: Double($0), end: Double($0) + 1, text: "Thema Nummer \($0) mit etwas längerem Text zur Beschreibung des Punktes") }
        _ = state.apply(LiveDelta(add: seg.map { .init(kind: .topic, text: $0.text, evidence: [$0.id]) }
                                  + [.init(kind: .todo, text: "Wichtige Aufgabe", evidence: ["t0"])]), segments: seg)
        let text = LivePromptBuilder.compact(state, budget: 900, count: LivePromptBuilder.estimate)
        XCTAssertLessThanOrEqual(LivePromptBuilder.estimate(text), 900)
        XCTAssertTrue(text.contains("Wichtige Aufgabe"))
        XCTAssertFalse(text.contains("Nummer 0 "))
    }

    func testConsentLog() throws {
        let t0 = Date(timeIntervalSince1970: 1_000)
        func rec(_ reason: ConsentRecord.Reason, _ at: Double, scopes: [ConsentRecord.Scope] = ConsentRecord.Scope.allCases, controller: String = "Landratsamt, Amt 12") -> ConsentRecord {
            ConsentRecord(confirmedAt: t0.addingTimeInterval(at), channel: .app, reason: reason, scopes: scopes,
                          purpose: "Protokoll der Teamrunde", controller: controller, retentionDays: 90, audioOffset: at)
        }
        var log = ConsentLog()
        XCTAssertFalse(log.canRecord)
        XCTAssertThrowsError(try log.append(rec(.personJoined, 0))) { XCTAssertEqual($0 as? ConsentLog.ConsentError, .notStart) }
        XCTAssertThrowsError(try log.append(rec(.start, 0, controller: " "))) { XCTAssertEqual($0 as? ConsentLog.ConsentError, .incomplete) }
        try log.append(rec(.start, 0))
        XCTAssertTrue(log.canRecord)
        XCTAssertTrue(log.allows(.aiAnalysis))
        // Person kommt hinzu und stimmt der KI-Auswertung nicht zu.
        try log.append(rec(.personJoined, 600, scopes: [.recording, .transcription]))
        XCTAssertTrue(log.allows(.aiAnalysis, at: 300))
        XCTAssertFalse(log.allows(.aiAnalysis, at: 700))
        XCTAssertFalse(log.allows(.aiAnalysis))
        XCTAssertThrowsError(try log.append(rec(.personJoined, 100))) { XCTAssertEqual($0 as? ConsentLog.ConsentError, .outOfOrder) }
        // Ganzes Intervall: ein Segment über die Beitrittsstelle hinweg ist nicht freigegeben.
        XCTAssertTrue(log.allows(.aiAnalysis, from: 550, to: 600))
        XCTAssertFalse(log.allows(.aiAnalysis, from: 590, to: 610))
        XCTAssertFalse(log.allows(.aiAnalysis, from: 650, to: 660))
        XCTAssertTrue(log.allows(.transcription, from: 0, to: 900))
        XCTAssertEqual(log.version, 2)
        // Kein reiner Aufnahmemodus: ohne Transkription unvollständig.
        var bare = ConsentLog()
        XCTAssertThrowsError(try bare.append(rec(.start, 0, scopes: [.recording]))) { XCTAssertEqual($0 as? ConsentLog.ConsentError, .incomplete) }
        let round = try JSONDecoder().decode(ConsentLog.self, from: JSONEncoder().encode(log))
        XCTAssertEqual(round, log)
        XCTAssertEqual(round.records[0].noticeVersion, ConsentNotice.version)
        let notice = ConsentNotice.text(purpose: "Protokoll", controller: "Amt 12", retentionDays: 90, ai: true)
        for word in ["aufgenommen", "transkribiert", "KI", "Zweck", "Verantwortlich", "90 Tagen", "Widerruf", "zugestimmt"] {
            XCTAssertTrue(notice.contains(word), word)
        }
    }
}
