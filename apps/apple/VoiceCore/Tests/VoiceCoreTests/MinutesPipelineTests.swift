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
    var rateLimitAt: Int?
    var progress: [MinutesProgress] = []
    var unsupportedAt: Set<Int> = []
    var tokenCalls = 0
    var unavailableCounts: Set<Int> = []
    func count(_ text: String, divisor: Int?) -> Int? {
        tokenCalls += 1
        guard !unavailableCounts.contains(tokenCalls) else { return nil }
        return divisor.map { (text.utf8.count + $0 - 1) / $0 }
    }
    func failCounting(at values: Set<Int>) { unavailableCounts = values }
    func save(_ value: MinutesCheckpoint) {
        checkpoint = value
        if firstCheckpoint == nil { firstCheckpoint = value }
    }
    func resetFirstCheckpoint() { firstCheckpoint = nil }
    func record(_ request: ModelRequest) throws -> String {
        calls.append(request)
        if calls.count == rateLimitAt { throw ModelFailure.provider(.rateLimited) }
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
    func throttle(at value: Int) { rateLimitAt = value }
    func recordProgress(_ value: MinutesProgress) { progress.append(value) }
    func saveAndInterruptReduce(_ value: MinutesCheckpoint) throws {
        save(value)
        if value.parts["reduce:1:0"] != nil { throw CancellationError() }
    }
}

private struct MinutesFake: ModelProvider {
    let route: ModelRoute
    let probe: MinutesProbe
    var tokenDivisor: Int? = nil
    var tokenCountingVersion: String = "test-tokenizer-v1"
    func countTokens(_ text: String) async -> Int? {
        await probe.count(text, divisor: tokenDivisor)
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

@MainActor
private final class MinutesRecoveryProbe {
    var attempted: [ModelChoice] = []
    var advanced: [ModelChoice] = []
    var fallback = false
}

final class MinutesPipelineTests: XCTestCase, @unchecked Sendable {
    func testCountingModeAndTokenizerVersionKeepCompletedCheckpoint() async throws {
        let input = [segment()]
        let original = MinutesProbe()
        _ = try await pipeline(original, divisor: 4).run(segments: input, consent: consent,
            onCheckpoint: { await original.save($0) })
        let checkpoint = await original.checkpoint
        XCTAssertNotNil(checkpoint)
        for (divisor, version) in [(nil as Int?, "test-tokenizer-v1"), (4 as Int?, "test-tokenizer-v2")] {
            let changed = MinutesProbe()
            _ = try await pipeline(changed, divisor: divisor, version: version).run(segments: input, consent: consent,
                checkpoint: checkpoint, onCheckpoint: { await changed.save($0) })
            let calls = await changed.calls.count
            XCTAssertEqual(calls, 0, "A completed plan survives a missing or updated tokenizer")
        }
    }

    func testCountingFailureCannotSilentlySwitchToBytesMidRun() async throws {
        let probe = MinutesProbe()
        await probe.failCounting(at: [3])
        do {
            _ = try await pipeline(probe, divisor: 4).run(segments: [segment()], consent: consent,
                onCheckpoint: { await probe.save($0) })
            XCTFail("An exact counter disappearing must interrupt the run")
        } catch { XCTAssertEqual(error as? ModelFailure, .unavailable) }
        let calls = await probe.calls
        let checkpoint = await probe.checkpoint
        XCTAssertTrue(calls.isEmpty)
        XCTAssertNil(checkpoint)

        // Ist bereits die erste Zählung nicht verfügbar, bleibt der ganze Lauf bei Bytes.
        let fallback = MinutesProbe()
        await fallback.failCounting(at: [1])
        _ = try await pipeline(fallback, divisor: 4).run(segments: [segment()], consent: consent,
            onCheckpoint: { await fallback.save($0) })
        let tokenCalls = await fallback.tokenCalls
        let fallbackCheckpoint = await fallback.checkpoint
        XCTAssertEqual(tokenCalls, 1)
        XCTAssertTrue(fallbackCheckpoint?.binding.contains(":utf8-v1:") == true)
    }

    func testPersistedPlanResumesExactlyMissingMapsWithUnavailableOrChangedCounter() async throws {
        let input = [segment(String(repeating: "Test ", count: 20000))]
        let before = MinutesProbe()
        await before.stop(at: 3)
        do {
            _ = try await pipeline(before, divisor: 4).run(segments: input, consent: consent,
                onCheckpoint: { await before.save($0) })
            XCTFail("Interrupted after two maps")
        } catch { XCTAssertEqual(error as? ModelFailure, .unavailable) }
        let original = await before.checkpoint
        let checkpoint = try JSONDecoder().decode(MinutesCheckpoint.self,
            from: JSONEncoder().encode(try XCTUnwrap(original)))
        XCTAssertNotNil(checkpoint.parts["map:1"])
        for divisor in [nil, 8, 2] as [Int?] {
            let after = MinutesProbe()
            // Einmal nil beim Start muss ebenfalls ohne Neuplanung funktionieren.
            if divisor == 8 { await after.failCounting(at: [1]) }
            let result = try await pipeline(after, divisor: divisor, version: "updated-tokenizer").run(
                segments: input, consent: consent, checkpoint: checkpoint,
                onCheckpoint: { await after.save($0) })
            let calls = await after.calls
            let maps = calls.filter { $0.messages.last?.text.hasPrefix("[{\"evidence\":") != true }
            XCTAssertGreaterThan(try XCTUnwrap(result.totalSections), 2)
            XCTAssertEqual(maps.count, try XCTUnwrap(result.totalSections) - 2)
            let replacement = await after.checkpoint
            XCTAssertEqual(replacement?.binding, checkpoint.binding)
            XCTAssertEqual(replacement?.parts["map:0"], checkpoint.parts["map:0"])
        }
    }

    func testLegacyCountingBindingRestartsOnceAndRetainsOldPartsOnDisk() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let source = root.appendingPathComponent("source.wav")
        let audio = Data([1, 2, 3])
        try audio.write(to: source)
        let folder = root.appendingPathComponent("archive")
        let archive = try MeetingArchive(root: folder, quota: 100)
        var input = segment(); input.refined = true
        let doc = try await archive.importMedia(source, duration: 1,
            live: .init(consent: consent, live: nil, segments: [input], notes: nil))
        try await archive.appendChunk(doc.id, offset: 0, nextOffset: 1, segments: [])
        let initial = MinutesProbe()
        _ = try await pipeline(initial).run(segments: [input], consent: consent,
            onCheckpoint: { await initial.save($0) })
        let generated = await initial.checkpoint
        let current = try XCTUnwrap(generated)
        let oldBinding = try XCTUnwrap(current.binding.components(separatedBy: ":tokens:").first)
            .replacingOccurrences(of: ":v3:", with: ":v2:")
        let legacy = MinutesCheckpoint(binding: oldBinding, parts: current.parts)
        try await archive.saveMinutesCheckpoint(doc.id, checkpoint: legacy)
        let restarted = MinutesProbe()
        let result = try await pipeline(restarted).run(segments: [input], consent: consent, checkpoint: legacy,
            onCheckpoint: { try await archive.saveMinutesCheckpoint(doc.id, checkpoint: $0) })
        let calls = await restarted.calls.count
        XCTAssertEqual(calls, 1)
        let reopened = try MeetingArchive(root: folder, quota: 100)
        let migrated = try await reopened.load(doc.id)
        XCTAssertTrue(migrated.previousMinutesCheckpoints?.contains(legacy) == true)
        XCTAssertEqual(migrated.minutesCheckpoint?.parts, current.parts)
        XCTAssertEqual(migrated.minutesCheckpoint?.recoveredLocalRouteKey, legacy.recoveredLocalRouteKey)
        let resumed = MinutesProbe()
        _ = try await pipeline(resumed).run(segments: [input], consent: consent, checkpoint: migrated.minutesCheckpoint)
        let resumedCalls = await resumed.calls.count
        XCTAssertEqual(resumedCalls, 0, "The new binding must resume rather than restart again")
        let otherRoute = String(decoding: try JSONEncoder().encode(ModelRoute.local(modelId: "other")), as: UTF8.self)
        try await reopened.saveMinutesCheckpoint(doc.id, checkpoint:
            .init(binding: "[]{}" + otherRoute + "minutes", parts: current.parts))
        let withBothRoutes = try await reopened.load(doc.id)
        XCTAssertEqual(withBothRoutes.localMinutesCheckpoints?.count, 2)
        // Ein fehlgeschlagenes finales Speichern darf die Teilstände nicht vorab bereinigen.
        do {
            try await reopened.savePipelineMinutes(doc.id, result: result,
                event: .init(operation: "summary", model: "test", completedAt: Date(), durationMS: .nan, isAI: true))
            XCTFail("Non-finite event must fail JSON encoding")
        } catch { XCTAssertTrue(error is EncodingError) }
        let afterFailure = try await reopened.load(doc.id)
        XCTAssertEqual(afterFailure.minutesCheckpoint, withBothRoutes.minutesCheckpoint)
        XCTAssertEqual(afterFailure.localMinutesCheckpoints, withBothRoutes.localMinutesCheckpoints)
        XCTAssertEqual(afterFailure.previousMinutesCheckpoints, withBothRoutes.previousMinutesCheckpoints)
        try await reopened.savePipelineMinutes(doc.id, result: result,
            event: .init(operation: "summary", model: "test", completedAt: Date(), durationMS: 1, isAI: true))
        let completed = try await reopened.load(doc.id)
        XCTAssertNil(completed.minutesCheckpoint)
        XCTAssertNil(completed.localMinutesCheckpoints)
        XCTAssertNil(completed.previousMinutesCheckpoints)
        let original = try await reopened.originalURL(doc.id)
        XCTAssertEqual(try Data(contentsOf: original), audio)
        XCTAssertEqual(completed.liveSegments, [input])
    }

    func testReduceCheckpointIsNotReusedAfterActualRegrouping() async throws {
        let input = [segment(String(repeating: "Test ", count: 80000))]
        let before = MinutesProbe()
        _ = try await pipeline(before, divisor: 4).run(segments: input, consent: consent,
            onCheckpoint: { await before.save($0) })
        let original = await before.checkpoint
        let checkpoint = try XCTUnwrap(original)
        XCTAssertNotNil(checkpoint.parts["reduce:1:0"])
        let after = MinutesProbe()
        _ = try await pipeline(after, divisor: 1).run(segments: input, consent: consent, checkpoint: checkpoint)
        let calls = await after.calls
        XCTAssertGreaterThan(calls.count, 1, "The changed counter must create several reduce groups")
        XCTAssertTrue(calls.allSatisfy { $0.messages.last?.text.hasPrefix("[{\"evidence\":") == true })
        var withoutCachedReduce = checkpoint
        withoutCachedReduce.parts = checkpoint.parts.filter { !$0.key.hasPrefix("reduce:") }
        let control = MinutesProbe()
        _ = try await pipeline(control, divisor: 1).run(segments: input, consent: consent, checkpoint: withoutCachedReduce)
        let controlCalls = await control.calls
        XCTAssertEqual(calls.count, controlCalls.count, "A differently grouped reduce must perform the same work as no cache")
    }

    func testFinalLiveDuplicateIsAnalyzedOnceWithoutRewritingInput() async throws {
        let text = "Test wir haben den Auftrag heute gemeinsam richtig verstanden."
        let final = LiveSegment(id: "final:0", start: 0, end: 5, text: text)
        for liveText in [text, text.replacingOccurrences(of: "richtig", with: "rechtlich")] {
            let refined = LiveSegment(id: "a", start: 0.2, end: 5.2, text: liveText, refined: true)
            let input = [final, refined]
            let probe = MinutesProbe()
            _ = try await pipeline(probe).run(segments: input, consent: consent)
            let calls = await probe.calls
            let sent = try XCTUnwrap(calls.first?.messages.last?.text)
            let analyzed = try JSONDecoder().decode([LiveSegment].self, from: Data(sent.utf8))
            XCTAssertEqual(analyzed, [refined])
            XCTAssertEqual(MinutesFallback.build(segments: input).items.count, 1)
            XCTAssertEqual(input, [final, refined])
        }
    }

    func testLegacyCheckpointResumesAfterArchiveRestartWithAnotherModelFirst() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let source = root.appendingPathComponent("source.wav")
        try Data([1, 2, 3]).write(to: source)
        let folder = root.appendingPathComponent("archive")
        let archive = try MeetingArchive(root: folder, quota: 100)
        var input = segment(String(repeating: "Test ", count: 1400)); input.refined = true
        let doc = try await archive.importMedia(source, duration: 1,
            live: .init(consent: consent, live: nil, segments: [input], notes: nil))
        try await archive.appendChunk(doc.id, offset: 0, nextOffset: 1, segments: [])
        let loaded = try await archive.load(doc.id)
        let probe = MinutesProbe()
        await probe.stop(at: 3)
        do {
            _ = try await pipeline(probe).run(segments: loaded.minutesSegments(), consent: consent,
                onCheckpoint: { try await archive.saveMinutesCheckpoint(doc.id, checkpoint: $0) })
            XCTFail("Unterbrechung nach zwei Map-Teilen erwartet")
        } catch { XCTAssertEqual(error as? ModelFailure, .unavailable) }
        let partial = try await archive.load(doc.id)
        let saved = try XCTUnwrap(partial.minutesCheckpoint)
        XCTAssertEqual(saved.parts.count, 2)
        // Echtes Altformat auf der Platte: nur das bisherige Einzelfeld.
        let path = folder.appendingPathComponent(doc.id.uuidString).appendingPathComponent("meeting.json")
        var json = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: path)) as? [String: Any])
        json.removeValue(forKey: "localMinutesCheckpoints")
        try JSONSerialization.data(withJSONObject: json).write(to: path, options: .atomic)
        let reopened = try MeetingArchive(root: folder, quota: 100)
        let resumed = try await reopened.load(doc.id)
        let a = ModelChoice(route: .local(modelId: "another"), label: "A", contextTokens: 4096)
        let b = ModelChoice(route: .local(modelId: "fake"), label: "B", contextTokens: 4096)
        let beforeSelection = try Data(contentsOf: path)
        XCTAssertEqual(try resumed.minutesCandidates(choices: [a, b]), [b, a])
        XCTAssertEqual(try Data(contentsOf: path), beforeSelection)
        try await reopened.selectMinutesRoute(doc.id, route: a.route, automatic: true)
        // A schreibt das bisherige Einzelfeld um. B darf danach nur noch aus dem
        // migrierten Dictionary kommen, auch nach erneutem Archivstart.
        let encodedA = String(decoding: try JSONEncoder().encode(a.route), as: UTF8.self)
        let aCheckpoint = MinutesCheckpoint(binding: "[]{}" + encodedA + "minutes", parts: ["map:0": MinutesResult()])
        try await reopened.saveMinutesCheckpoint(doc.id, checkpoint: aCheckpoint)
        let restarted = try MeetingArchive(root: folder, quota: 100)
        let selected = try await restarted.load(doc.id)
        XCTAssertEqual(selected.minutesCheckpoint, aCheckpoint)
        XCTAssertEqual(selected.minutesCheckpoint(for: b.route), saved)
        XCTAssertEqual(selected.localMinutesCheckpoints?[b.id], saved)
        let rest = MinutesProbe()
        let result = try await pipeline(rest).run(segments: selected.minutesSegments(), consent: consent,
            checkpoint: selected.minutesCheckpoint(for: b.route),
            onProgress: { await rest.recordProgress($0) },
            onCheckpoint: { try await restarted.saveMinutesCheckpoint(doc.id, checkpoint: $0) })
        let calls = await rest.calls
        let maps = calls.filter { $0.messages.last?.text.hasPrefix("[{\"evidence\":") != true }
        XCTAssertEqual(maps.count, try XCTUnwrap(result.totalSections) - 2)
        let progress = await rest.progress
        XCTAssertEqual(progress.first?.section, 3)
        XCTAssertEqual(progress.first?.completed, 2)
        let original = try await reopened.originalURL(doc.id)
        XCTAssertEqual(try Data(contentsOf: original), Data([1, 2, 3]))
        XCTAssertEqual(selected.liveSegments, loaded.liveSegments)
    }

    func testAllSkippedMapsResetAfterSecondFailureAndNextArchiveRunCreatesMinutes() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let source = root.appendingPathComponent("source.wav")
        try Data([1, 2, 3]).write(to: source)
        let folder = root.appendingPathComponent("archive")
        let archive = try MeetingArchive(root: folder, quota: 100)
        var input = segment(String(repeating: "Test ", count: 1400)); input.refined = true
        let doc = try await archive.importMedia(source, duration: 1,
            live: .init(consent: consent, live: nil, segments: [input], notes: nil))
        try await archive.appendChunk(doc.id, offset: 0, nextOffset: 1, segments: [])
        for attempt in 1...2 {
            let reopened = try MeetingArchive(root: folder, quota: 100)
            let loaded = try await reopened.load(doc.id)
            let probe = MinutesProbe()
            await probe.garbage(at: Set(1...100))
            do {
                _ = try await pipeline(probe).run(segments: loaded.minutesSegments(), consent: consent,
                    checkpoint: loaded.minutesCheckpoint,
                    onCheckpoint: { try await reopened.saveMinutesCheckpoint(doc.id, checkpoint: $0) })
                XCTFail("Alle Abschnitte sind unlesbar")
            } catch { XCTAssertEqual(error as? ModelFailure, .provider(.invalidResponse)) }
            let failed = try await reopened.load(doc.id)
            let checkpoint = try XCTUnwrap(failed.minutesCheckpoint)
            let calls = await probe.calls
            XCTAssertFalse(calls.isEmpty, "Auch der zweite Durchlauf muss das Modell fragen")
            if attempt == 1 {
                XCTAssertGreaterThan(checkpoint.parts.count, 1)
                XCTAssertTrue(checkpoint.parts.values.allSatisfy { $0.skippedSections?.count == 1 })
                XCTAssertEqual(checkpoint.skippedMapAttempts?.count, checkpoint.parts.count)
                XCTAssertTrue(checkpoint.skippedMapAttempts?.values.allSatisfy { $0 == 1 } == true)
            } else {
                XCTAssertTrue(checkpoint.parts.isEmpty, "Ausgeschöpfte Übersprung-Teile dürfen den Folgelauf nicht sperren")
                XCTAssertTrue(checkpoint.skippedMapAttempts?.isEmpty != false)
            }
        }
        let restarted = try MeetingArchive(root: folder, quota: 100)
        let retry = try await restarted.load(doc.id)
        let good = MinutesProbe()
        let result = try await pipeline(good).run(segments: retry.minutesSegments(), consent: consent,
            checkpoint: retry.minutesCheckpoint,
            onCheckpoint: { try await restarted.saveMinutesCheckpoint(doc.id, checkpoint: $0) })
        let calls = await good.calls
        XCTAssertFalse(calls.isEmpty)
        XCTAssertFalse(result.items.isEmpty)
        XCTAssertTrue(result.skippedSections?.isEmpty != false)
        try await restarted.savePipelineMinutes(doc.id, result: result,
            event: .init(operation: "Test", model: "fake", completedAt: Date(), durationMS: 0, isAI: true))
        let finished = try await restarted.load(doc.id)
        XCTAssertFalse(try XCTUnwrap(finished.minutes).summary.isEmpty)
        XCTAssertEqual(finished.liveSegments, [input])
        let original = try await restarted.originalURL(doc.id)
        XCTAssertEqual(try Data(contentsOf: original), Data([1, 2, 3]))
    }

    @MainActor
    func testThrottlingKeepsCheckpointWithoutSecondModelOrFallback() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let source = root.appendingPathComponent("source.wav")
        try Data([1, 2, 3]).write(to: source)
        let folder = root.appendingPathComponent("archive")
        let archive = try MeetingArchive(root: folder, quota: 100)
        var input = segment(String(repeating: "Test ", count: 1400)); input.refined = true
        let doc = try await archive.importMedia(source, duration: 1,
            live: .init(consent: consent, live: nil, segments: [input], notes: nil))
        try await archive.appendChunk(doc.id, offset: 0, nextOffset: 1, segments: [])
        let probe = MinutesProbe()
        await probe.throttle(at: 2)
        let first = ModelChoice(route: .local(modelId: "fake"), label: "A", contextTokens: 4096)
        let second = ModelChoice(route: .local(modelId: "second"), label: "B", contextTokens: 4096)
        let recovery = MinutesRecoveryProbe()
        do {
            try await MinutesRecovery.run(candidates: [first, second], automatic: true, attempt: { choice in
                recovery.attempted.append(choice)
                try await archive.selectMinutesRoute(doc.id, route: choice.route, automatic: true)
                _ = try await self.pipeline(probe).run(segments: [input], consent: self.consent,
                    onCheckpoint: { try await archive.saveMinutesCheckpoint(doc.id, checkpoint: $0) })
            }, fallback: { recovery.fallback = true })
            XCTFail("Drossel muss den Lauf pausieren")
        } catch { XCTAssertEqual(error as? ModelFailure, .provider(.rateLimited)) }
        XCTAssertEqual(recovery.attempted, [first])
        XCTAssertFalse(recovery.fallback)
        let reopened = try MeetingArchive(root: folder, quota: 100)
        let kept = try await reopened.load(doc.id)
        XCTAssertEqual(kept.minutesCheckpoint(for: first.route)?.parts.count, 1)
        XCTAssertNil(kept.minutes)
        XCTAssertEqual(kept.liveSegments, [input])
    }

    func testAlreadyExhaustedSkippedCheckpointIsSavedBeforeErrorAndCanRetry() async throws {
        let input = [segment()]
        let first = MinutesProbe()
        await first.garbage(at: [1, 2])
        do {
            _ = try await pipeline(first).run(segments: input, consent: consent,
                onCheckpoint: { await first.save($0) })
            XCTFail("Unlesbarer Abschnitt erwartet")
        } catch { XCTAssertEqual(error as? ModelFailure, .provider(.invalidResponse)) }
        let firstSaved = await first.checkpoint
        var exhausted = try XCTUnwrap(firstSaved)
        // Altstand aus der fehlerhaften Version: der zweite Fehlversuch ist schon gespeichert.
        exhausted.skippedMapAttempts = ["map:0": 2]
        exhausted.parts["reduce:1:0"] = MinutesResult()
        let retry = MinutesProbe()
        do {
            _ = try await pipeline(retry).run(segments: input, consent: consent, checkpoint: exhausted,
                onCheckpoint: { await retry.save($0) })
            XCTFail("Auch ohne weitere Modellanfrage muss die Bereinigung gespeichert werden")
        } catch { XCTAssertEqual(error as? ModelFailure, .provider(.invalidResponse)) }
        let calls = await retry.calls
        XCTAssertTrue(calls.isEmpty)
        let retrySaved = await retry.checkpoint
        let reset = try XCTUnwrap(retrySaved)
        XCTAssertTrue(reset.parts.isEmpty)
        XCTAssertTrue(reset.skippedMapAttempts?.isEmpty != false)
        let good = MinutesProbe()
        let result = try await pipeline(good).run(segments: input, consent: consent, checkpoint: reset)
        XCTAssertEqual(result.items.first?.text, "Test")
        let goodCalls = await good.calls
        XCTAssertEqual(goodCalls.count, 1)
    }

    func testPersistedSkippedSectionRetriesOnceAndReusesReduceAfterInterruptions() async throws {
        let input = [segment(String(repeating: "Test ", count: 20000))]
        let first = MinutesProbe()
        await first.garbage(at: [1, 2])
        do {
            _ = try await pipeline(first).run(segments: input, consent: consent,
                onCheckpoint: { try await first.saveAndInterruptReduce($0) })
            XCTFail("Abbruch nach erstem Reduce erwartet")
        } catch { XCTAssertTrue(error is CancellationError) }
        let firstSaved = await first.checkpoint
        let saved = try XCTUnwrap(firstSaved)
        XCTAssertEqual(saved.parts["map:0"]?.skippedSections?.count, 1)
        XCTAssertEqual(saved.skippedMapAttempts?["map:0"], 1)
        XCTAssertNotNil(saved.parts["reduce:1:0"])
        let second = MinutesProbe()
        await second.garbage(at: [1, 2])
        do {
            _ = try await pipeline(second).run(segments: input, consent: consent, checkpoint: saved,
                onCheckpoint: { try await second.saveAndInterruptReduce($0) })
            XCTFail("Abbruch nach gespeichertem Wiederholungsversuch erwartet")
        } catch { XCTAssertTrue(error is CancellationError) }
        let secondSaved = await second.checkpoint
        let retried = try XCTUnwrap(secondSaved)
        XCTAssertEqual(retried.skippedMapAttempts?["map:0"], 2)
        XCTAssertEqual(retried.parts["reduce:1:0"], saved.parts["reduce:1:0"])
        // Der Zähler und die ausgelassenen Teile überleben auch Codable/Neustart.
        let persisted = try JSONDecoder().decode(MinutesCheckpoint.self, from: JSONEncoder().encode(retried))
        let third = MinutesProbe()
        let result = try await pipeline(third).run(segments: input, consent: consent, checkpoint: persisted)
        let calls = await third.calls
        XCTAssertTrue(calls.allSatisfy { $0.messages.last?.text.hasPrefix("[{\"evidence\":") == true })
        // Gegenprobe: ohne genau diesen Reduce-Teil ist genau ein Modellaufruf mehr nötig.
        // Die synthetischen Gruppen dürfen denselben Text haben, daher Aufrufe zählen.
        var missingReduce = persisted
        missingReduce.parts.removeValue(forKey: "reduce:1:0")
        let control = MinutesProbe()
        _ = try await pipeline(control).run(segments: input, consent: consent, checkpoint: missingReduce)
        let controlCalls = await control.calls
        XCTAssertEqual(controlCalls.count, calls.count + 1)
        XCTAssertEqual(result.skippedSections?.count, 1)
        XCTAssertFalse(result.items.isEmpty)
    }

    @MainActor
    func testUnavailableCheckpointModelCanAdvanceWithoutLosingItsParts() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let source = root.appendingPathComponent("source.wav")
        try Data([1, 2, 3]).write(to: source)
        let folder = root.appendingPathComponent("archive")
        let archive = try MeetingArchive(root: folder, quota: 100)
        let doc = try await archive.importMedia(source, duration: 1)
        try await archive.appendChunk(doc.id, offset: 0, nextOffset: 1,
            segments: [.init(index: 0, start: 0, end: 1, text: "Test")])
        let b = ModelChoice(route: .local(modelId: "saved"), label: "B", contextTokens: 4096)
        let a = ModelChoice(route: .local(modelId: "fake"), label: "A", contextTokens: 4096)
        let encodedRoute = String(decoding: try JSONEncoder().encode(b.route), as: UTF8.self)
        let checkpoint = MinutesCheckpoint(binding: "[]{}" + encodedRoute + "minutes", parts: ["map:0": MinutesResult()])
        try await archive.saveMinutesCheckpoint(doc.id, checkpoint: checkpoint)
        let probe = MinutesProbe()
        await probe.throttle(at: 2)
        let recovery = MinutesRecoveryProbe()
        do {
            try await MinutesRecovery.run(candidates: [b, a], automatic: true, attempt: { choice in
                recovery.attempted.append(choice)
                try await archive.selectMinutesRoute(doc.id, route: choice.route, automatic: true)
                if choice == b { throw ModelFailure.unavailable }
                _ = try await self.pipeline(probe).run(
                    segments: [self.segment(String(repeating: "Test ", count: 1400))], consent: self.consent,
                    onCheckpoint: { try await archive.saveMinutesCheckpoint(doc.id, checkpoint: $0) })
            }, fallback: { recovery.fallback = true })
            XCTFail("Zweites Modell soll nach einem Teil pausieren")
        } catch { XCTAssertEqual(error as? ModelFailure, .provider(.rateLimited)) }
        XCTAssertEqual(recovery.attempted, [b, a])
        XCTAssertFalse(recovery.fallback)
        let reopened = try MeetingArchive(root: folder, quota: 100)
        let kept = try await reopened.load(doc.id)
        XCTAssertEqual(kept.minutesCheckpoint(for: b.route), checkpoint)
        XCTAssertEqual(kept.minutesCheckpoint(for: a.route)?.parts.count, 1)
        XCTAssertEqual(kept.segments.first?.text, "Test")
        let original = try await reopened.originalURL(doc.id)
        XCTAssertEqual(try Data(contentsOf: original), Data([1, 2, 3]))
    }

    @MainActor
    func testRecoverySharesActorStateAcrossAttemptsAdvanceAndFallback() async throws {
        let a = ModelChoice(route: .local(modelId: "a"), label: "A", contextTokens: 4096)
        let b = ModelChoice(route: .local(modelId: "b"), label: "B", contextTokens: 4096)
        let recovery = MinutesRecoveryProbe()
        try await MinutesRecovery.run(candidates: [a, b], automatic: true, attempt: { choice in
            XCTAssertEqual(recovery.attempted, recovery.advanced)
            recovery.attempted.append(choice)
            throw ModelFailure.unavailable
        }, onAdvance: { choice, error in
            XCTAssertEqual(error as? ModelFailure, .unavailable)
            recovery.advanced.append(choice)
        }, fallback: {
            XCTAssertEqual(recovery.advanced, [a, b])
            recovery.fallback = true
        })
        XCTAssertEqual(recovery.attempted, [a, b])
        XCTAssertEqual(recovery.advanced, [a, b])
        XCTAssertTrue(recovery.fallback)
    }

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
    private func pipeline(_ probe: MinutesProbe, context: Int = 4096, divisor: Int? = nil,
                          version: String = "test-tokenizer-v1") async throws -> MinutesPipeline {
        let provider = MinutesFake(route: .local(modelId: "fake"), probe: probe, tokenDivisor: divisor, tokenCountingVersion: version)
        let session = try await ModelGate.open(provider, purpose: .meetingMinutes, subjectId: "test",
                                               dataCategories: ["Transkript", "Teilnehmernamen"], state: ModelAccessState())
        return MinutesPipeline(session: session, contextTokens: context, outputTokens: 256)
    }

    func testRecoveryAdvancesForRealFailuresButNeverForThrottlingOrCancellation() {
        for failure in [ModelFailure.unavailable, .provider(.invalidResponse), .contextExceeded] {
            XCTAssertTrue(MinutesRecovery.canAdvance(after: failure), "\(failure)")
        }
        for failure in [ModelFailure.consentMissing, .blockedByPolicy, .localOnly, .insecureDestination, .stateChanged,
                                      .provider(.unauthorized)] {
            XCTAssertTrue(MinutesRecovery.canAdvance(after: failure), "\(failure)")
        }
        XCTAssertTrue(MinutesRecovery.canAdvance(after: NSError(domain: "test", code: 1)))
        XCTAssertFalse(MinutesRecovery.canAdvance(after: ModelFailure.cancelled))
        XCTAssertFalse(MinutesRecovery.canAdvance(after: CancellationError()))
        XCTAssertFalse(MinutesRecovery.canAdvance(after: ModelFailure.provider(.rateLimited)))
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
