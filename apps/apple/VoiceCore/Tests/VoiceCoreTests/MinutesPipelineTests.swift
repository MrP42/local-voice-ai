import Foundation
import XCTest
@testable import VoiceCore

private actor MinutesProbe {
    var calls: [ModelRequest] = []
    var checkpoint: MinutesCheckpoint?
    var firstCheckpoint: MinutesCheckpoint?
    var failAt: Int?
    var cancelAt: Int?
    var garbageAt: Set<Int> = []
    var reduceFailure: ModelFailure?
    var reduceEmpty = false
    var unsupportedAt: Set<Int> = []
    func save(_ value: MinutesCheckpoint) {
        checkpoint = value
        if firstCheckpoint == nil { firstCheckpoint = value }
    }
    func resetFirstCheckpoint() { firstCheckpoint = nil }
    func record(_ request: ModelRequest) throws -> String {
        calls.append(request)
        if calls.count == failAt { throw ModelFailure.unavailable }
        if calls.count == cancelAt { throw CancellationError() }
        if garbageAt.contains(calls.count) { return "Leider kann ich das nicht als JSON liefern." }
        if unsupportedAt.contains(calls.count) {
            return #"{"items":[{"kind":"summary","text":"Erfunden","quote":"Erfunden","evidence":["a"]}]}"#
        }
        if reduceEmpty && request.messages.last?.text.hasPrefix("[{\"evidence\":") == true {
            return #"{"items":[]}"#
        }
        if let reduceFailure, request.messages.last?.text.hasPrefix("[{\"evidence\":") == true {
            throw reduceFailure
        }
        // Synthetischer Beleg, der in allen Testabschnitten vorhanden ist.
        return "{\"items\":[{\"kind\":\"summary\",\"text\":\"Test\",\"quote\":\"Test\",\"evidence\":[\"a\"]}]}"
    }
    func overflowReduce(_ failure: ModelFailure = .contextExceeded) { reduceFailure = failure }
    func emptyReduce() { reduceEmpty = true }
    func unsupported(at values: Set<Int>) { unsupportedAt = values }
    func stop(at value: Int?) { failAt = value }
    func cancel(at value: Int) { cancelAt = value }
    func garbage(at values: Set<Int>) { garbageAt = values }
}

private struct MinutesFake: ModelProvider {
    let route: ModelRoute
    let probe: MinutesProbe
    var tokenDivisor: Int? = nil
    func countTokens(_ text: String) async -> Int? {
        tokenDivisor.map { (text.utf8.count + $0 - 1) / $0 }
    }
    func stream(_ request: ModelRequest, authorization: ModelAuthorization) -> AsyncThrowingStream<ModelEvent, Error> {
        AsyncThrowingStream { c in
            let task = Task {
                do {
                    try await ModelProviderCheck.confirm(self, request, authorization)
                    let answer = try await probe.record(request)
                    c.yield(.delta(answer)); c.yield(.done(nil)); c.finish()
                } catch { c.finish(throwing: error) }
            }
            c.onTermination = { _ in task.cancel() }
        }
    }
}

final class MinutesPipelineTests: XCTestCase, @unchecked Sendable {
    func testThrottleWaitsTwoTenThirtySecondsThenExhausts() {
        var throttle = MinutesThrottle()
        XCTAssertFalse(throttle.isExhausted)
        XCTAssertEqual(throttle.nextDelay(), 2)
        XCTAssertEqual(throttle.nextDelay(), 10)
        XCTAssertFalse(throttle.isExhausted)
        XCTAssertEqual(throttle.nextDelay(), 30)
        XCTAssertTrue(throttle.isExhausted)
        XCTAssertNil(throttle.nextDelay())
        XCTAssertNil(throttle.nextDelay())
        var nextRequest = MinutesThrottle()
        XCTAssertEqual(nextRequest.nextDelay(), 2)
    }

    func testEmptyReduceKeepsAllMapResults() async throws {
        let probe = MinutesProbe()
        await probe.emptyReduce()
        let result = try await pipeline(probe).run(
            segments: [segment(String(repeating: "Test ", count: 1400))], consent: consent)
        XCTAssertGreaterThan(result.items.count, 1)
        XCTAssertEqual(result.items.count, result.totalSections)
        XCTAssertTrue(result.items.allSatisfy { $0.text == "Test" && $0.quote == "Test" })
    }

    func testUnsupportedSectionIsRetriedThenVisiblySkipped() async throws {
        let probe = MinutesProbe()
        await probe.unsupported(at: [1, 2])
        let result = try await pipeline(probe).run(
            segments: [segment(String(repeating: "Test ", count: 1400))], consent: consent)
        XCTAssertFalse(result.items.isEmpty)
        XCTAssertEqual(result.skippedSections?.count, 1)
        XCTAssertEqual(result.skippedSections?.first?.section, 1)
        XCTAssertEqual(result.skippedSections?.first?.start, 0)
        XCTAssertEqual(result.skippedSections?.first?.end, 1)
    }

    func testRecomputingMissingMapInvalidatesDependentReduceCheckpoints() async throws {
        let probe = MinutesProbe()
        let pipeline = try await pipeline(probe)
        let input = [segment(String(repeating: "Test ", count: 1400))]
        _ = try await pipeline.run(segments: input, consent: consent, onCheckpoint: { await probe.save($0) })
        let saved = await probe.checkpoint
        var checkpoint = try XCTUnwrap(saved)
        XCTAssertTrue(checkpoint.parts.keys.contains { $0.hasPrefix("reduce:") })
        // Nach einem übersprungenen Abschnitt existiert dieser Map-Teil beim Wiederanlauf noch nicht.
        checkpoint.parts.removeValue(forKey: "map:0")
        await probe.resetFirstCheckpoint()
        _ = try await pipeline.run(segments: input, consent: consent, checkpoint: checkpoint,
            onCheckpoint: { await probe.save($0) })
        let first = await probe.firstCheckpoint
        let recomputed = try XCTUnwrap(first)
        XCTAssertNotNil(recomputed.parts["map:0"])
        XCTAssertNotNil(recomputed.parts["map:1"])
        XCTAssertFalse(recomputed.parts.keys.contains { $0.hasPrefix("reduce:") })
    }

    func testQuotesRejectFabricationAndValidateTaskFields() throws {
        let source = [LiveSegment(id: "a", start: 0, end: 1,
            text: "Das Budget ist offen. Mats schickt bis Dienstag die Unterlagen.")]
        let raw = #"{"items":[{"kind":"decision","text":"Anna genehmigt 50000 Euro bis Freitag.","quote":"Das Budget ist offen.","evidence":["a"]},{"kind":"task","text":"Mats schickt bis Dienstag die Unterlagen.","quote":"MATS schickt, bis Dienstag die Unterlagen!","evidence":["a"],"assignee":"Mats","due":"Dienstag"},{"kind":"summary","text":"Das Budget ist offen.","evidence":["a"]},{"kind":"task","text":"Mats schickt bis Dienstag die Unterlagen.","quote":"Mats schickt bis Dienstag die Unterlagen.","evidence":["a"],"assignee":"Anna","due":"Freitag"}]}"#
        let result = try MinutesResult.decode(raw, segments: source)
        XCTAssertEqual(result.items.count, 1)
        XCTAssertEqual(result.rejected, 3)
        XCTAssertEqual(result.items.first?.assignee, "Mats")
        XCTAssertEqual(result.items.first?.due, "Dienstag")
        let encoded = try JSONEncoder().encode(result)
        XCTAssertEqual(try JSONDecoder().decode(MinutesResult.self, from: encoded), result)
    }

    func testReduceCannotChangeQuoteOrBorrowAnotherSegment() throws {
        let source = [segment("Das Budget ist offen. Der Start ist Dienstag.")]
        let raw = #"{"items":[{"kind":"summary","text":"Das Budget ist offen.","quote":"Das Budget ist offen.","evidence":["a"]}]}"#
        let original = try MinutesResult.decode(raw, segments: source)
        XCTAssertEqual(try MinutesResult.decode(raw, segments: source, originalQuotes: original.items).items.count, 1)
        let changed = raw.replacingOccurrences(of: "Das Budget ist offen.", with: "Der Start ist Dienstag.")
        XCTAssertTrue(try MinutesResult.decode(changed, segments: source, originalQuotes: original.items).items.isEmpty)
        let invented = raw.replacingOccurrences(of: "Das Budget ist offen.", with: "Anna zahlt 50000 Euro am 12. Mai.")
        XCTAssertTrue(try MinutesResult.decode(invented, segments: source).items.isEmpty)
        let other = LiveSegment(id: "b", start: 1, end: 2, text: "Andere Stelle.")
        XCTAssertTrue(try MinutesResult.decode(raw.replacingOccurrences(of: #"["a"]"#, with: #"["b"]"#),
            segments: source + [other]).items.isEmpty)
        var cached = original
        cached.items[0].quote = "Erfunden"
        XCTAssertTrue(cached.validated(segments: source).items.isEmpty)
        XCTAssertEqual(cached.validated(segments: source).rejected, 1)
        XCTAssertEqual(original.validated(segments: source).items, original.items)
        XCTAssertTrue(try MinutesResult.decode(changed, segments: source)
            .validated(segments: source, originalQuotes: original.items).items.isEmpty)
    }

    func testQuoteNormalizationKeepsNameAndNumberBoundaries() {
        XCTAssertTrue(MeetingMinutes.containsQuote("MATS, schickt!", in: "Mats\n schickt Unterlagen."))
        XCTAssertFalse(MeetingMinutes.containsQuote("Anna", in: "Annabel"))
        XCTAssertFalse(MeetingMinutes.containsQuote("10", in: "2010"))
        XCTAssertFalse(MeetingMinutes.containsQuote("10", in: "10.5"))
        XCTAssertFalse(MeetingMinutes.containsQuote("12. Mai", in: "13. Mai"))
        XCTAssertFalse(MeetingMinutes.containsQuote("50000 Euro", in: "5000 Euro"))
        XCTAssertFalse(MeetingMinutes.containsQuote("...", in: "Budget offen"))
    }
    private var consent: ConsentLog {
        ConsentLog(records: [.init(confirmedAt: Date(timeIntervalSince1970: 0), channel: .import,
            reason: .start, scopes: [.recording, .transcription, .aiAnalysis],
            purpose: "Test", controller: "Test", retentionDays: 1)])
    }
    private func segment(_ text: String = "Test") -> LiveSegment {
        .init(id: "a", start: 0, end: 1, text: text, speaker: "Test", language: "en")
    }
    private func pipeline(_ probe: MinutesProbe, context: Int = 4096, divisor: Int? = nil) async throws -> MinutesPipeline {
        let provider = MinutesFake(route: .local(modelId: "fake"), probe: probe, tokenDivisor: divisor)
        let session = try await ModelGate.open(provider, purpose: .meetingMinutes, subjectId: "test",
                                               dataCategories: ["Transkript", "Teilnehmernamen"], state: ModelAccessState())
        return MinutesPipeline(session: session, contextTokens: context, outputTokens: 256)
    }

    func testRecoveryAdvancesForEveryFailureExceptCancellation() {
        for failure in [ModelFailure.unavailable, .provider(.rateLimited), .provider(.invalidResponse), .contextExceeded] {
            XCTAssertTrue(MinutesRecovery.canAdvance(after: failure), "\(failure)")
        }
        for failure in [ModelFailure.consentMissing, .blockedByPolicy, .localOnly, .insecureDestination, .stateChanged,
                                      .provider(.unauthorized)] {
            XCTAssertTrue(MinutesRecovery.canAdvance(after: failure), "\(failure)")
        }
        XCTAssertTrue(MinutesRecovery.canAdvance(after: NSError(domain: "test", code: 1)))
        XCTAssertFalse(MinutesRecovery.canAdvance(after: ModelFailure.cancelled))
        XCTAssertFalse(MinutesRecovery.canAdvance(after: CancellationError()))
    }

    func testUnreadableSectionIsSkippedWithTimeAndSurvivesReduction() async throws {
        let probe = MinutesProbe()
        await probe.garbage(at: [1, 2])
        let result = try await pipeline(probe).run(
            segments: [segment(String(repeating: "Test ", count: 1400))], consent: consent)
        XCTAssertFalse(result.items.isEmpty)
        XCTAssertEqual(result.skippedSections?.count, 1)
        XCTAssertEqual(result.skippedSections?.first?.section, 1)
        XCTAssertEqual(result.skippedSections?.first?.start, 0)
        XCTAssertEqual(result.skippedSections?.first?.end, 1)
        XCTAssertEqual(result.skippedSections?.first?.total, result.totalSections)
        XCTAssertTrue(result.skippedSections?.first?.message.contains("konnte nicht ausgewertet werden") == true)
    }

    func testReduceContextOverflowKeepsMapResults() async throws {
        for failure in [ModelFailure.contextExceeded, .provider(.contextTooLong)] {
            let probe = MinutesProbe()
            await probe.overflowReduce(failure)
            let result = try await pipeline(probe).run(
                segments: [segment(String(repeating: "Test ", count: 1400))], consent: consent)
            XCTAssertGreaterThan(result.items.count, 1)
            XCTAssertEqual(result.items.count, result.totalSections)
            XCTAssertTrue(result.items.allSatisfy { $0.text == "Test" && $0.quote == "Test" })
        }
    }

    func testCheckpointFromAnotherLocalModelIsDiscarded() async throws {
        let probe = MinutesProbe()
        let input = [segment()]
        let pipeline = try await pipeline(probe)
        _ = try await pipeline.run(segments: input, consent: consent, onCheckpoint: { await probe.save($0) })
        let checkpoint = await probe.checkpoint
        let otherProvider = MinutesFake(route: .local(modelId: "another"), probe: probe)
        let other = try await ModelGate.open(otherProvider, purpose: .meetingMinutes, subjectId: "test",
            dataCategories: ["Transkript", "Teilnehmernamen"], state: ModelAccessState())
        _ = try await MinutesPipeline(session: other, contextTokens: 4096, outputTokens: 256)
            .run(segments: input, consent: consent, checkpoint: checkpoint)
        let calls = await probe.calls.count
        XCTAssertEqual(calls, 2)
    }

    func testFallbackIsDeterministicExtractiveAndClassifiesSentences() throws {
        let input = [segment("Wir besprechen den Plan. Das wurde beschlossen. Mats übernimmt die Aufgabe. Was ist offen?")]
        let result = MinutesFallback.build(segments: input)
        XCTAssertEqual(result, MinutesFallback.build(segments: input))
        XCTAssertEqual(result.generatedWithoutAI, true)
        XCTAssertEqual(result.items.map(\.kind), [.summary, .decision, .task, .open])
        XCTAssertEqual(result.validated(segments: input), result)
        XCTAssertTrue(result.items.allSatisfy { $0.assignee == nil && $0.due == nil })
        XCTAssertEqual(MinutesFallback.build(segments: []).generatedWithoutAI, true)
        let long = [segment(String(repeating: "Ein längerer Satz mit Wörtern ", count: 100))]
        let split = MinutesFallback.build(segments: long)
        XCTAssertGreaterThan(split.items.count, 1)
        XCTAssertEqual(split.rejected, 0)
    }

    func testOldMinutesDecodeWithoutFallbackFlag() throws {
        let old = Data(#"{"summary":"Test","scope":"","decisions":[],"tasks":[],"next_steps":[],"follow_ups":[],"open_questions":[]}"#.utf8)
        var minutes = try MeetingMinutes.decode(old)
        XCTAssertFalse(minutes.generatedWithoutAI)
        minutes.generatedWithoutAI = true
        XCTAssertTrue(try MeetingMinutes.decode(JSONEncoder().encode(minutes)).generatedWithoutAI)
    }

    func testJSONRepairAndUnknownEvidenceAreNotAccepted() throws {
        let raw = "```json\n{\"items\":[{\"kind\":\"summary\",\"text\":\"Test,}\",\"quote\":\"Test,}\",\"evidence\":[\"a\"],}, {\"kind\":\"task\",\"text\":\"Erfunden\",\"evidence\":[\"missing\"]}]}\n```"
        let result = try MinutesResult.decode(raw, segments: [segment()])
        XCTAssertEqual(result.items.count, 1)
        XCTAssertEqual(result.items.first?.text, "Test,}")
        XCTAssertEqual(result.items.first?.evidence.first?.segmentId, "a")
        XCTAssertEqual(result.rejected, 1)
        XCTAssertThrowsError(try MinutesResult.decode("{broken", segments: [segment()]))
    }

    /// lva#960: Mehr als 12 Einträge oder ein Eintrag mit unbekannter Art halten das Protokoll nicht mehr an.
    func testOverlongOrPartlyUnknownReplyKeepsValidItems() throws {
        let item = #"{"kind":"summary","text":"Test","quote":"Test","evidence":["a"]}"#
        let many = "{\"items\":[" + Array(repeating: item, count: 14).joined(separator: ",") + "]}"
        let capped = try MinutesResult.decode(many, segments: [segment()])
        XCTAssertEqual(capped.items.count, 12)
        XCTAssertEqual(capped.rejected, 2)
        let unknown = "{\"items\":[" + item + #",{"kind":"action","text":"Test","quote":"Test","evidence":["a"]}]}"#
        let mixed = try MinutesResult.decode(unknown, segments: [segment()])
        XCTAssertEqual(mixed.items.count, 1)
        XCTAssertEqual(mixed.rejected, 1)
        // Erst prüfen, dann begrenzen: zwölf unbelegte Einträge verdrängen keinen gültigen dreizehnten.
        let unbelegt = #"{"kind":"summary","text":"Test","quote":"Test","evidence":["missing"]}"#
        let late = "{\"items\":[" + (Array(repeating: unbelegt, count: 12) + [item]).joined(separator: ",") + "]}"
        let kept = try MinutesResult.decode(late, segments: [segment()])
        XCTAssertEqual(kept.items.count, 1)
        XCTAssertEqual(kept.rejected, 12)
    }

    /// lva#960: Eine unlesbare Antwort wird einmal neu angefordert; erst die zweite hält an.
    func testUnreadableReplyIsRequestedOnceMore() async throws {
        let probe = MinutesProbe()
        await probe.garbage(at: [1])
        let result = try await pipeline(probe).run(segments: [segment()], consent: consent)
        XCTAssertEqual(result.items.count, 1)
        let calls = await probe.calls.count
        XCTAssertEqual(calls, 2)
        let failing = MinutesProbe()
        await failing.garbage(at: [1, 2])
        do {
            _ = try await pipeline(failing).run(segments: [segment()], consent: consent)
            XCTFail("Zwei unlesbare Antworten müssen anhalten")
        } catch {
            XCTAssertEqual(error as? ModelFailure, .provider(.invalidResponse))
        }
    }

    func testMapReduceSplitsOversizedSegmentAndHonorsWholeRequestBudget() async throws {
        let probe = MinutesProbe()
        let pipeline = try await pipeline(probe)
        let result = try await pipeline.run(segments: [segment(String(repeating: "Test ", count: 1400))], consent: consent)
        XCTAssertFalse(result.items.isEmpty)
        let calls = await probe.calls
        XCTAssertGreaterThan(calls.count, 2)
        for call in calls {
            XCTAssertLessThanOrEqual(call.messages.reduce(0) { $0 + $1.text.utf8.count } + call.maxTokens + 128, 4096)
            XCTAssertTrue(call.messages[0].text.contains("Deutsch"))
            XCTAssertNotNil(call.jsonSchema)
        }
    }

    func testHierarchicalReduceNeedsMoreThanOneLevel() async throws {
        let probe = MinutesProbe()
        let pipeline = try await pipeline(probe)
        _ = try await pipeline.run(segments: [segment(String(repeating: "Test ", count: 20000))], consent: consent)
        let calls = await probe.calls
        let reduces = calls.filter { $0.messages.last?.text.hasPrefix("[{\"evidence\":") == true }
        XCTAssertGreaterThan(reduces.count, 2)
        // Mindestens zwei Reduce-Gruppen und ein abschließender Reduce-Aufruf.
        XCTAssertTrue(reduces.last!.messages.last!.text.contains("Test"))
    }

    func testExternalConsentIsCheckedBeforeEveryRequest() async throws {
        let probe = MinutesProbe()
        let provider = MinutesFake(route: .endpoint(id: UUID()), probe: probe)
        do {
            _ = try await ModelGate.open(provider, purpose: .meetingMinutes, subjectId: "test",
                dataCategories: ["Transkript"], state: ModelAccessState())
            XCTFail("unknown external route")
        } catch { XCTAssertEqual(error as? ModelFailure, .unavailable) }
        let calls = await probe.calls
        XCTAssertTrue(calls.isEmpty)
    }

    func testTokenizerUsedAndTooSmallBudgetFailsBeforeSending() async throws {
        let probe = MinutesProbe()
        let measured = try await pipeline(probe, context: 4096, divisor: 4)
        _ = try await measured.run(segments: [segment(String(repeating: "Test ", count: 800))], consent: consent)
        let calls = await probe.calls
        XCTAssertEqual(calls.count, 1)
        let tinyProbe = MinutesProbe()
        let tiny = try await pipeline(tinyProbe, context: 100)
        do { _ = try await tiny.run(segments: [segment()], consent: consent); XCTFail("budget") }
        catch { XCTAssertEqual(error as? ModelFailure, .contextExceeded) }
        let tinyCalls = await tinyProbe.calls
        XCTAssertTrue(tinyCalls.isEmpty)
    }

    func testExactByteBudgetBoundary() async throws {
        let input = [segment(String(repeating: "Test ", count: 80))]
        let encoder = JSONEncoder(); encoder.outputFormatting = [.sortedKeys]
        let size = try encoder.encode(input).count + MinutesTemplate.minutes.instructions.utf8.count + 256 + 128
        let exactProbe = MinutesProbe()
        let exact = try await pipeline(exactProbe, context: size)
        _ = try await exact.run(segments: input, consent: consent)
        let exactCalls = await exactProbe.calls
        XCTAssertEqual(exactCalls.count, 1)
        let smallerProbe = MinutesProbe()
        let smaller = try await pipeline(smallerProbe, context: size - 1)
        _ = try await smaller.run(segments: input, consent: consent)
        let splitCalls = await smallerProbe.calls
        XCTAssertGreaterThan(splitCalls.count, 1)
    }

    func testCancellationDuringMapPreservesFirstCompletedPart() async throws {
        let probe = MinutesProbe()
        await probe.cancel(at: 2)
        let pipeline = try await pipeline(probe)
        do {
            _ = try await pipeline.run(segments: [segment(String(repeating: "Test ", count: 1000))], consent: consent,
                onCheckpoint: { await probe.save($0) })
            XCTFail("cancelled map")
        } catch { XCTAssertTrue(error is CancellationError) }
        let checkpoint = await probe.checkpoint
        XCTAssertEqual(checkpoint?.parts.count, 1)
    }

    func testResumeKeepsCompletedMapsAndInvalidatesChangedInput() async throws {
        let probe = MinutesProbe()
        await probe.stop(at: 2)
        let pipeline = try await pipeline(probe)
        let input = [segment((0..<900).map { "Test \($0) " }.joined())]
        do {
            _ = try await pipeline.run(segments: input, consent: consent, onCheckpoint: { await probe.save($0) })
            XCTFail("provider should stop")
        } catch { XCTAssertEqual(error as? ModelFailure, .unavailable) }
        let checkpoint = await probe.checkpoint
        XCTAssertEqual(checkpoint?.parts.count, 1)
        await probe.stop(at: nil)
        _ = try await pipeline.run(segments: input, consent: consent, checkpoint: checkpoint)
        let calls = await probe.calls
        XCTAssertEqual(calls.filter { $0.messages == calls[0].messages }.count, 1)
        _ = try await pipeline.run(segments: [segment("Geändert Test")], consent: consent, checkpoint: checkpoint)
        let changed = await probe.calls
        XCTAssertTrue(changed.last?.messages.last?.text.contains("Geändert") == true)
    }

    func testCancellationAndConsentGapsSendNothing() async throws {
        let probe = MinutesProbe()
        let pipeline = try await pipeline(probe)
        let empty = try await pipeline.run(segments: [segment()], consent: ConsentLog())
        XCTAssertTrue(empty.items.isEmpty)
        let task = Task { try await pipeline.run(segments: [segment()], consent: consent) }
        task.cancel()
        do { _ = try await task.value; XCTFail("cancelled") } catch { XCTAssertTrue(error is CancellationError) }
        let calls = await probe.calls
        XCTAssertTrue(calls.isEmpty)
    }

    func testFinalRefinementPreferredAndConsentCoversEntireRange() async throws {
        let probe = MinutesProbe()
        let pipeline = try await pipeline(probe)
        var refined = segment("Verfeinert Test"); refined.refined = true
        let draft = LiveSegment(id: "draft", start: 0, end: 1, text: "Nicht final", isFinal: false)
        _ = try await pipeline.run(segments: [segment("Ursprung"), refined, draft], consent: consent)
        let calls = await probe.calls
        XCTAssertFalse(calls[0].messages.last!.text.contains("Ursprung"))
        XCTAssertFalse(calls[0].messages.last!.text.contains("Nicht final"))
        var gap = consent
        try gap.append(.init(confirmedAt: Date(timeIntervalSince1970: 1), channel: .import,
            reason: .personJoined, scopes: [.recording, .transcription], purpose: "Test", controller: "Test",
            retentionDays: 1, audioOffset: 0.5))
        let result = try await pipeline.run(segments: [segment()], consent: gap)
        XCTAssertTrue(result.items.isEmpty)
        let after = await probe.calls
        XCTAssertEqual(after.count, 1)
    }
}
