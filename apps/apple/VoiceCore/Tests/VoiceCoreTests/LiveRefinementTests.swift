import XCTest
@testable import VoiceCore

final class LiveRefinementTests: XCTestCase {
    func testExtendedCoverageAllowsMeaningMarkersInTheOtherPart() {
        for (firstText, secondText) in [
            ("Wir haben den Auftrag verstanden.", "Morgen beginnen wir nicht."),
            ("Wir haben den Auftrag verstanden.", "Morgen zahlen wir 20 Euro."),
            ("Wir haben den Auftrag verstanden.", "Beginnen wir morgen?"),
            ("Wir zahlen heute 10 Euro.", "Morgen zahlen wir 20 Euro."),
            ("Wir beginnen heute nicht.", "Morgen beginnen wir nie."),
            ("Beginnen wir heute?", "Und beginnen wir morgen?"),
            ("Wir zahlen nicht 10 Euro?", "Morgen zahlen wir 20 Euro.")
        ] {
            let first = LiveSegment(id: "final:0", start: 4, end: 9, text: firstText)
            let second = LiveSegment(id: "final:1", start: 9, end: 14, text: secondText)
            let live = LiveSegment(id: "w0", start: 4, end: 14,
                text: firstText + " " + secondText, refined: true)
            for archived in [[first, second, live], [live, second, first]] {
                let original = archived
                XCTAssertEqual(LiveRefinement.preferredSegments(archived), [live], live.text)
                XCTAssertEqual(LiveRefinement.displayTarget(for: first.id, in: archived), live.id)
                XCTAssertEqual(LiveRefinement.displayTarget(for: second.id, in: archived), live.id)
                XCTAssertEqual(archived, original, "Projection must preserve archived transcripts")
            }
        }
        // Vollabdeckung kann auch mehrere Live-Zeilen umfassen, ohne Merkmale zu verbrauchen.
        let final = LiveSegment(id: "final:0", start: 4, end: 9, text: "Wir zahlen nicht 10 Euro?")
        let head = LiveSegment(id: "w0", start: 4, end: 7, text: "Wir zahlen nicht", refined: true)
        let tail = LiveSegment(id: "w1", start: 7, end: 14,
            text: "10 Euro? Morgen zahlen wir 20 Euro.", refined: true)
        XCTAssertEqual(LiveRefinement.preferredSegments([final, head, tail]), [head, tail])
    }

    func testExtendedCoverageRetainsMissingRepeatedAndReorderedMeaningMarkers() {
        for (original, changed) in [
            ("Wir beginnen nicht.", "Wir beginnen. Morgen geht es weiter."),
            ("Wir zahlen 10 Euro.", "Wir zahlen 20 Euro. Morgen geht es weiter."),
            ("Wir zahlen zehn Euro.", "Wir zahlen elf Euro. Morgen geht es weiter."),
            ("Beginnen wir heute?", "Wir beginnen heute. Morgen geht es weiter."),
            ("Wir zahlen 10 und 20 Euro.", "Wir zahlen 20 und 10 Euro. Morgen geht es weiter."),
            ("Wir beginnen nicht ohne Auftrag.", "Wir beginnen ohne Auftrag nicht. Morgen geht es weiter."),
            ("Wir zahlen nicht 10 Euro?", "Wir zahlen 10 Euro nicht? Morgen geht es weiter."),
            ("Zahlen wir 10 Euro?", "Zahlen wir? 10 Euro zahlen wir morgen."),
            ("Nicht?", "?Nicht. Morgen geht es weiter."),
            ("Wir zahlen 10 und 10 Euro.", "Wir zahlen 10 Euro. Morgen geht es weiter."),
            ("Wir beginnen nicht, wirklich nicht.", "Wir beginnen nicht. Morgen geht es weiter."),
            ("Beginnen wir? Wirklich?", "Beginnen wir? Morgen geht es weiter.")
        ] {
            let final = LiveSegment(id: "final:0", start: 4, end: 9, text: original)
            let live = LiveSegment(id: "w0", start: 4, end: 14, text: changed, refined: true)
            let archived = [final, live]
            XCTAssertEqual(LiveRefinement.preferredSegments(archived), archived, original)
            XCTAssertEqual(LiveRefinement.displayTarget(for: final.id, in: archived), final.id)
        }
    }

    func testSimilarCoverageRangesKeepStrictMeaningEquality() {
        for extra in [" Morgen beginnen wir nicht.", " Morgen zahlen wir 20 Euro.", " Beginnen wir morgen?"] {
            let final = LiveSegment(id: "final:0", start: 4, end: 9,
                text: "Wir haben den Auftrag verstanden.")
            for extensionSeconds in [0.0, 0.5, 0.75] {
                let live = LiveSegment(id: "w0", start: 4 - extensionSeconds, end: 9 + extensionSeconds,
                    text: final.text + extra, refined: true)
                XCTAssertEqual(LiveRefinement.preferredSegments([final, live]).count, 2, extra)
            }
            for (start, end) in [(3.0, 9.0), (4.0, 10.0)] {
                let live = LiveSegment(id: "w0", start: start, end: end,
                    text: final.text + extra, refined: true)
                XCTAssertEqual(LiveRefinement.preferredSegments([final, live]), [live])
            }
        }
    }

    func testOneLiveLineFullyCoversSeveralFinalLinesWithoutBeingConsumed() {
        let first = LiveSegment(id: "final:0", start: 4, end: 9,
            text: "Wir haben den Auftrag verstanden.")
        let second = LiveSegment(id: "final:1", start: 9, end: 14,
            text: "Morgen beginnen wir mit der Arbeit.")
        let live = LiveSegment(id: "w0", start: 4, end: 14,
            text: first.text + " " + second.text, refined: true)
        for archived in [[first, second, live], [live, second, first]] {
            XCTAssertEqual(LiveRefinement.preferredSegments(archived), [live])
            XCTAssertEqual(LiveRefinement.displayTarget(for: first.id, in: archived), live.id)
            XCTAssertEqual(LiveRefinement.displayTarget(for: second.id, in: archived), live.id)
            XCTAssertEqual(Set(archived.map(\.id)), Set([first.id, second.id, live.id]),
                "Projection must preserve all archived transcript lines")
        }
        // Auch eine vorherige Paarzuordnung darf die echte Vollabdeckung nicht sperren.
        let paired = LiveSegment(id: "final:paired", start: 4, end: 14, text: live.text)
        XCTAssertEqual(LiveRefinement.preferredSegments([paired, second, live]), [live])
        // Umgekehrt darf Vollabdeckung keine nachfolgende Paarzuordnung verbrauchen.
        let drifting = LiveSegment(id: "final:drifting", start: 4.2, end: 14.2, text: live.text)
        XCTAssertEqual(LiveRefinement.preferredSegments([first, drifting, live]), [live])
        let partial = LiveSegment(id: "w:partial", start: 4, end: 13.9, text: live.text, refined: true)
        XCTAssertEqual(LiveRefinement.preferredSegments([first, second, partial]), [partial, second])
    }

    func testFinalAndRefinedDuplicateWithTimestampDriftIsShownOnce() {
        let final = LiveSegment(id: "final:0", start: 4, end: 9, text: "Wir haben den Auftrag verstanden.")
        let refined = LiveSegment(id: "w0", start: 4.2, end: 9.2,
            text: "WIR haben, den Auftrag verstanden", refined: true)
        let archived = [final, refined]
        XCTAssertFalse(LiveRefinement.fullyCovered(start: final.start, end: final.end, by: [refined]))
        XCTAssertEqual(LiveRefinement.preferredSegments(archived), [refined])
        XCTAssertEqual(LiveRefinement.displayTarget(for: final.id, in: archived), refined.id)
        XCTAssertEqual(archived, [final, refined], "Projection must not change stored evidence")
    }

    func testLongNearDuplicateAndFullCoveragePreferLiveLines() {
        let final = LiveSegment(id: "final:0", start: 4, end: 9,
            text: "Wir haben den Auftrag heute gemeinsam richtig verstanden und beginnen morgen.")
        let live = LiveSegment(id: "w1", start: 4.2, end: 9.2,
            text: "Wir haben den Auftrag heute gemeinsam rechtlich verstanden und beginnen morgen.", refined: true)
        XCTAssertEqual(LiveRefinement.preferredSegments([final, live]), [live])
        let first = LiveSegment(id: "w0", start: 4, end: 7,
            text: "Wir haben heute den Auftrag verstanden.", refined: true)
        let second = LiveSegment(id: "w1", start: 7, end: 9,
            text: "Morgen geht es dann los.", refined: true)
        XCTAssertEqual(LiveRefinement.preferredSegments([final, first, second]), [first, second])
    }

    func testNearDuplicateWordToleranceHasAnEightWordBoundary() {
        for (original, corrected, expected) in [
            ("Wir haben den Auftrag heute gemeinsam richtig verstanden", "Wir haben den Auftrag heute gemeinsam rechtlich verstanden", 1),
            ("Wir haben den Auftrag heute richtig verstanden", "Wir haben den Auftrag heute rechtlich verstanden", 2),
            ("Wir haben den Auftrag heute gemeinsam richtig verstanden", "Wir haben den Antrag heute gemeinsam rechtlich verstanden", 2),
            ("Wir haben den Auftrag heute gemeinsam richtig verstanden", "Wir haben den Auftrag heute nun gemeinsam richtig verstanden", 1)
        ] {
            let final = LiveSegment(id: "final:0", start: 4, end: 9, text: original)
            let live = LiveSegment(id: "w1", start: 4.2, end: 9.2, text: corrected, refined: true)
            XCTAssertEqual(LiveRefinement.preferredSegments([final, live]).count, expected, corrected)
        }
    }

    func testHistoricalProofTargetsActualPairDespiteEarlierOverlap() {
        let final = LiveSegment(id: "final:0", start: 4, end: 9, text: "Wir haben den Auftrag verstanden.")
        let unrelated = LiveSegment(id: "w0", start: 3, end: 4.1, text: "Anderes Thema", refined: true)
        let pair = LiveSegment(id: "w1", start: 4.2, end: 9.2, text: final.text, refined: true)
        for segments in [[final, unrelated, pair], [pair, final, unrelated]] {
            XCTAssertEqual(LiveRefinement.displayTarget(for: final.id, in: segments), pair.id)
            XCTAssertEqual(LiveRefinement.preferredSegments(segments), [unrelated, pair])
        }
    }

    func testFinalRefinementKeepsNumbersNegationsQuestionsShortInterjectionsAndSpeakers() {
        let texts = [
            ("Wir werden den Auftrag übernehmen.", "Wir werden den Auftrag nicht übernehmen."),
            ("Wir zahlen dafür 10.5 Euro.", "Wir zahlen dafür 10,5 Euro."),
            ("Wir zahlen dafür 10 Euro.", "Wir zahlen dafür 100 Euro."),
            ("Ja", "Nein"),
            ("Wir haben noch eine Frage?", "Wir haben noch eine Frage.")
        ]
        for (a, b) in texts {
            let final = LiveSegment(id: "final:0", start: 4, end: 9, text: a)
            let refined = LiveSegment(id: "w0", start: 4, end: 9, text: b, refined: true)
            XCTAssertEqual(LiveRefinement.preferredSegments([final, refined]).count, 2, "\(a) / \(b)")
        }
        let final = LiveSegment(id: "final:0", start: 4, end: 9, text: "Wir haben den Auftrag verstanden.", speaker: "s1")
        let otherSpeaker = LiveSegment(id: "w0", start: 4, end: 9, text: final.text, speaker: "s2", refined: true)
        XCTAssertEqual(LiveRefinement.preferredSegments([final, otherSpeaker]).count, 2)
        let short = LiveSegment(id: "final:short", start: 4, end: 9, text: "Ja")
        let coveredShort = LiveSegment(id: "w:short", start: 4, end: 9, text: "Ja", refined: true)
        let driftingShort = LiveSegment(id: "w:drift", start: 4.2, end: 9.2, text: "Ja", refined: true)
        XCTAssertEqual(LiveRefinement.preferredSegments([short, coveredShort]), [coveredShort])
        XCTAssertEqual(LiveRefinement.preferredSegments([short, driftingShort]).count, 2)
        // Auch die unscharfe Paarprüfung ab acht Wörtern darf diese Unterschiede nie verschlucken.
        for (a, b) in [
            ("Wir werden den Auftrag heute ganz sicher gemeinsam übernehmen.", "Wir werden den Auftrag heute nicht sicher gemeinsam übernehmen."),
            ("Wir zahlen für den Auftrag heute genau 10 Euro.", "Wir zahlen für den Auftrag heute genau 100 Euro."),
            ("Wir zahlen für den Auftrag heute genau zehn Euro.", "Wir zahlen für den Auftrag heute genau elf Euro."),
            ("Wir haben den Auftrag heute alle gemeinsam richtig verstanden?", "Wir haben den Auftrag heute alle gemeinsam richtig verstanden.")
        ] {
            let a = LiveSegment(id: "final:0", start: 4, end: 9, text: a)
            let b = LiveSegment(id: "w0", start: 4.2, end: 9.2, text: b, refined: true)
            XCTAssertEqual(LiveRefinement.preferredSegments([a, b]).count, 2)
        }
    }

    func testFinalRefinementNeverCollapsesRepeatedOrOnlyPartiallyOverlappingSpeech() {
        let text = "Wir haben den Auftrag verstanden."
        let first = LiveSegment(id: "final:0", start: 4, end: 9, text: text)
        let repeated = LiveSegment(id: "final:1", start: 9, end: 14, text: text)
        let refined = LiveSegment(id: "w0", start: 4.2, end: 9.2, text: text, refined: true)
        XCTAssertEqual(LiveRefinement.preferredSegments([first, repeated, refined]), [refined, repeated])
        let overlappingRepeat = LiveSegment(id: "final:2", start: 4.4, end: 9.4, text: text)
        XCTAssertEqual(LiveRefinement.preferredSegments([first, overlappingRepeat, refined]).count, 2,
            "One live recognition may hide only one final recognition")
        let partial = LiveSegment(id: "w1", start: 8, end: 13, text: text, refined: true)
        XCTAssertEqual(LiveRefinement.preferredSegments([first, partial]).count, 2)
        XCTAssertEqual(LiveRefinement.preferredSegments([first, repeated]).count, 2)
    }

    func testPromptLabelPreservesSpeech() {
        let text = "Projekt Atlas: Der Start ist Montag"
        for clearMs in [0, 299, 300, 1000] {
            XCTAssertEqual(LiveHallucination.clean(text, prompt: "Projekt Atlas", clearMs: clearMs), text)
        }
    }

    func testClearMillisecondsBelongToTheAffectedLine() {
        var chunker = LiveChunker()
        _ = chunker.push(track: "mic", startFrame: 0, samples: [Float](repeating: 0.1, count: 8000)
            + [Float](repeating: 0.005, count: 8000))
        let chunk = chunker.flush().first!
        XCTAssertEqual(chunk.clearMilliseconds(from: 0, to: 0.5), 500)
        XCTAssertEqual(chunk.clearMilliseconds(from: 0.5, to: 1), 0)
        XCTAssertEqual(chunk.clearMilliseconds(from: 0.2, to: 0.5), 300)
        XCTAssertEqual(chunk.clearMilliseconds(from: .nan, to: 1), 300)
        let text = "Projekt Atlas: Der Start ist Montag"
        XCTAssertEqual(LiveHallucination.clean(text, prompt: "Projekt Atlas",
            clearMs: chunk.clearMilliseconds(from: 0, to: 0.5)), text)
        XCTAssertEqual(LiveHallucination.clean(text, prompt: "Projekt Atlas",
            clearMs: chunk.clearMilliseconds(from: 0.5, to: 1)), text)
    }

    func testEquivalentRecognitionLocalesRespectOnlyExplicitRegion() {
        XCTAssertTrue(LiveLanguageLock.equivalentLocale("de-DE", "de"))
        XCTAssertTrue(LiveLanguageLock.equivalentLocale("en-US", "en-GB"))
        XCTAssertTrue(LiveLanguageLock.equivalentLocale("de_DE", "de-DE", explicitRegion: true))
        XCTAssertFalse(LiveLanguageLock.equivalentLocale("en-US", "en-GB", explicitRegion: true))
        XCTAssertFalse(LiveLanguageLock.equivalentLocale("de-DE", "en"))
    }

    func testRingWrapAndShortOverflowBoundary() {
        let ring = LiveAudioRing(capacity: 4)
        [Float](arrayLiteral: 1, 2, 3).withUnsafeBufferPointer { ring.append(startFrame: 0, samples: $0) }
        [Float](arrayLiteral: 4, 5).withUnsafeBufferPointer { ring.append(startFrame: 3, samples: $0) }
        XCTAssertEqual(ring.pop()?.samples, [1, 2, 3])
        [Float](arrayLiteral: 6, 7, 8).withUnsafeBufferPointer { ring.append(startFrame: 5, samples: $0) }
        let next = ring.pop()
        XCTAssertEqual(next?.startFrame, 5)
        XCTAssertEqual(next?.samples, [6, 7, 8])
        XCTAssertEqual(next?.boundaryBefore, true, "A dropped buffer below 200 ms must still close the chunk")
        XCTAssertEqual(ring.takeMissed(), LiveRefinementRange(start: 3.0 / 16000, end: 5.0 / 16000))
        XCTAssertNil(ring.takeMissed())
        XCTAssertNil(ring.pop())
    }

    func testRingContentionDropsWithoutWaitingAndPublishesLastGap() {
        let ring = LiveAudioRing(capacity: 4)
        let done = DispatchSemaphore(value: 0)
        ring.withConsumerAccess {
            DispatchQueue.global().async {
                [Float](arrayLiteral: 1, 2).withUnsafeBufferPointer { ring.append(startFrame: 0, samples: $0) }
                done.signal()
            }
            XCTAssertEqual(done.wait(timeout: .now() + 1), .success, "Tap must return while the consumer still holds the gate")
        }
        // Auch ohne weiteren Tap muss der Rückbau den letzten Verlust veröffentlichen.
        ring.publishMissed()
        XCTAssertNil(ring.pop())
        XCTAssertEqual(ring.takeMissed(), LiveRefinementRange(start: 0, end: 2.0 / 16000))
        [Float](arrayLiteral: 3).withUnsafeBufferPointer { ring.append(startFrame: 2, samples: $0) }
        XCTAssertEqual(ring.pop()?.boundaryBefore, true)
    }

    func testPartialOverlayAndLateAppleKeepOriginalAndEvidence() {
        let apple = LiveSegment(id: "a0", start: 0, end: 20, text: "Synthetischer Anfang und Rest")
        let refined = LiveSegment(id: "w0", start: 0, end: 14, text: "Synthetische Korrektur", refined: true)
        var segments = [apple]
        var state = LiveState()
        _ = state.apply(LiveDelta(add: [.init(kind: .open, text: "Frage", evidence: ["a0"])]), segments: segments)
        _ = state.apply(LiveDelta(answered: [.init(id: state.items[0].id, evidence: ["a0"])]), segments: segments)
        let evidence = state.items[0].evidence
        let answerEvidence = state.items[0].answerEvidence
        XCTAssertFalse(answerEvidence.isEmpty)
        state.replaceRefined(segments: &segments, from: 0, to: 14, lines: [refined])
        XCTAssertTrue(segments.contains(apple))
        XCTAssertEqual(state.items[0].evidence, evidence)
        XCTAssertEqual(state.items[0].answerEvidence, answerEvidence)
        XCTAssertTrue(LiveRefinement.preferredSegments(segments).contains(apple))
        let late = LiveSegment(id: "a1", start: 12, end: 20, text: "Später Apple-Rest")
        XCTAssertTrue(LiveRefinement.preferredSegments(segments + [late]).contains(late))
        let tail = LiveSegment(id: "w1", start: 14, end: 20, text: "Rest", refined: true)
        state.replaceRefined(segments: &segments, from: 14, to: 20, lines: [tail])
        XCTAssertTrue(segments.contains(apple), "Original remains archived even when covered")
        XCTAssertEqual(LiveRefinement.preferredSegments(segments), [refined, tail])
        XCTAssertEqual(state.items[0].evidence.map(\.segmentId), ["w0", "w1"])
        XCTAssertEqual(state.items[0].answerEvidence.map(\.segmentId), ["w0", "w1"])
    }

    func testRejectedEchoRangeCannotHideAppleEvenWithOverlappingKeptLine() {
        let apple = LiveSegment(id: "a0", start: 0, end: 4, text: "Anna Muster übernimmt die Planung")
        let discarded = LiveRefinementRange(start: 0, end: 1)
        let overlap = LiveSegment(id: "w0", start: 0, end: 4, text: "Planung", refined: true)
        let kept = LiveSegment(id: "w1", start: 1, end: 4, text: "übernimmt die Planung", refined: true)
        let lines = LiveRefinement.excluding([overlap, kept], ranges: [discarded])
        XCTAssertEqual(lines, [kept])
        var segments = [apple]
        var state = LiveState()
        state.replaceRefined(segments: &segments, from: 0, to: 4, lines: lines)
        XCTAssertTrue(LiveRefinement.preferredSegments(segments).contains(apple))
        XCTAssertFalse(LiveRefinement.fullyCovered(start: 0, end: 4, by: [
            .init(id: "w2", start: 0, end: 1, text: "Eins", refined: true),
            .init(id: "w3", start: 2, end: 4, text: "Zwei", refined: true)]))
    }

    func testPromptNameNeedsAcousticEvidenceBeforeDeletion() {
        for clearMs in [300, 1000] {
            XCTAssertEqual(LiveHallucination.clean("Anna Muster", prompt: "Anna Muster", clearMs: clearMs), "Anna Muster")
            XCTAssertNotNil(LiveHallucination.clean("Anna Muster", prompt: "Anna Muster", clearMs: clearMs,
                wholeSectionIsEcho: true, nearSilence: false))
            XCTAssertNotNil(LiveHallucination.clean("Anna Muster", prompt: "Anna Muster", clearMs: clearMs,
                wholeSectionIsEcho: false, nearSilence: true))
            XCTAssertNil(LiveHallucination.clean("Anna Muster", prompt: "Anna Muster", clearMs: clearMs,
                wholeSectionIsEcho: true, nearSilence: true))
        }
        XCTAssertNil(LiveHallucination.clean("Anna Muster", prompt: "Anna Muster", clearMs: 299))
        XCTAssertTrue(LiveHallucination.nearSilence([Float](repeating: 0.0001, count: 1600)))
        XCTAssertFalse(LiveHallucination.nearSilence([Float](repeating: 0.1, count: 1600)))
        XCTAssertFalse(LiveHallucination.nearSilence([.nan]))
    }

    func testLiveChunkerSilenceAndTimeline() {
        var chunker = LiveChunker()
        XCTAssertTrue(chunker.push(track: "mic", startFrame: 0, samples: [Float](repeating: 0, count: 16000)).isEmpty)
        let speech = [Float](repeating: 0.1, count: 8000)
        XCTAssertTrue(chunker.push(track: "mic", startFrame: 16000, samples: speech).isEmpty)
        let chunks = chunker.push(track: "mic", startFrame: 24000, samples: [Float](repeating: 0, count: 16000))
        XCTAssertEqual(chunks.count, 1)
        XCTAssertEqual(chunks.first?.startFrame, 16000)
        XCTAssertEqual(chunks.first?.samples.count, 11200)
        XCTAssertEqual(chunks.first?.clearMs, 500)
    }

    func testLiveChunkerMaximumCutsAtQuietestWindow() {
        var chunker = LiveChunker()
        var samples = [Float](repeating: 0.1, count: 240000)
        samples.replaceSubrange(224000..<225600, with: repeatElement(Float(0.025), count: 1600))
        let chunks = chunker.push(track: "mic", startFrame: 0, samples: samples)
        XCTAssertEqual(chunks.first?.samples.count, 225600)
        XCTAssertEqual(chunker.flush().first?.startFrame, 225600)
    }

    func testLiveChunkerNoiseFloorAndPauseTail() {
        for noise: Float in [0.0001, 0.01] {
            var chunker = LiveChunker()
            _ = chunker.push(track: "mic", startFrame: 0, samples: [Float](repeating: noise, count: 48000))
            _ = chunker.flush()
            _ = chunker.push(track: "mic", startFrame: 48000, samples: [Float](repeating: 0.1, count: 8100))
            let chunks = chunker.flush()
            XCTAssertEqual(chunks.first?.samples.count, 8100, "Flush preserves the incomplete last window")
        }
    }

    func testLiveLanguageLockAndConsecutiveSameCandidate() {
        var lock = LiveLanguageLock()
        XCTAssertEqual(lock.language(track: "mic"), "auto")
        lock.accept(track: "mic", language: "de", prob: 0.8, text: "Guten Morgen")
        XCTAssertEqual(lock.language(track: "mic"), "de")
        XCTAssertEqual(lock.retry(track: "mic", language: "en", prob: 0.9, text: "Good morning"), "en")
        lock.accept(track: "mic", language: "en", prob: 0.9, text: "Good morning")
        XCTAssertEqual(lock.language(track: "mic"), "de")
        lock.accept(track: "mic", language: "fr", prob: 0.95, text: "Bonjour ensemble")
        XCTAssertEqual(lock.language(track: "mic"), "de")
        lock.accept(track: "mic", language: "en", prob: 0.95, text: "Good evening")
        XCTAssertEqual(lock.language(track: "mic"), "de")
        lock.accept(track: "mic", language: "en", prob: 0.95, text: "Next topic")
        XCTAssertEqual(lock.language(track: "mic"), "en")
        XCTAssertEqual(lock.language(track: "other"), "auto")
        XCTAssertEqual(lock.retry(track: "mic", language: "en", prob: 1, text: ""), "auto")
        lock.accept(track: "mic", language: "auto", prob: 0, text: "")
        XCTAssertEqual(lock.language(track: "mic"), "en")
        var fixed = LiveLanguageLock(fixed: "it")
        fixed.accept(track: "mic", language: "de", prob: 1, text: "Guten Morgen")
        XCTAssertEqual(fixed.language(track: "mic"), "it")
        XCTAssertNil(fixed.retry(track: "mic", language: "de", prob: 1, text: ""))
    }

    func testLiveHallucinationEchoStockAndRealSpeech() {
        XCTAssertTrue(LiveHallucination.isPromptEcho("Anna Must", prompt: "Anna Muster Jonas Beispiel"))
        XCTAssertFalse(LiveHallucination.isPromptEcho("Anna", prompt: "Anna Muster"))
        XCTAssertEqual(LiveHallucination.clean("Anna Muster: Wir beginnen jetzt", prompt: "Anna Muster", clearMs: 0), "Anna Muster: Wir beginnen jetzt")
        for text in ["Thank you", "Vielen Dank", "Merci", "Gracias", "Grazie", "Bedankt", "Dziękuję", "Teşekkürler"] {
            XCTAssertNil(LiveHallucination.clean(text, prompt: "", clearMs: 299))
            XCTAssertNotNil(LiveHallucination.clean(text, prompt: "", clearMs: 300))
        }
        XCTAssertTrue(LiveHallucination.isGarbled("ja ja ja ja ja ja ja ja"))
        XCTAssertFalse(LiveHallucination.isGarbled("Wir sprechen heute über den nächsten Termin"))
        XCTAssertNil(LiveHallucination.clean("Subtitles by Example", prompt: "", clearMs: 1000))
        XCTAssertNotNil(LiveHallucination.clean("We discuss subtitles today", prompt: "", clearMs: 1000))
    }

    func testLiveRefinementReplacesAndRebindsEvidence() {
        let old = LiveSegment(id: "a0", start: 0, end: 4, text: "Beispiel")
        let untouched = LiveSegment(id: "a1", start: 4, end: 6, text: "Weiter")
        let refined = LiveSegment(id: "w0", start: 0, end: 4, text: "Korrektur", language: "de", refined: true)
        var state = LiveState()
        _ = state.apply(LiveDelta(add: [.init(kind: .topic, text: "Thema", evidence: ["a0"])]), segments: [old])
        var segments = [old, untouched]
        state.replaceRefined(segments: &segments, from: 0, to: 4, lines: [refined])
        XCTAssertEqual(segments, [old, refined, untouched])
        XCTAssertEqual(state.transcriptVersion, 2)
        XCTAssertEqual(state.items.first?.evidence.first?.segmentId, "w0")
        XCTAssertEqual(state.items.first?.evidence.first?.transcriptVersion, 2)
        XCTAssertEqual(state.items.first?.evidence.first?.start, 0)
        XCTAssertEqual(state.items.first?.evidence.first?.end, 4)
        XCTAssertEqual(state.processedThrough, 0)
        XCTAssertEqual(LiveRefinement.preferredSegments([old, refined, untouched]), [refined, untouched])
    }

    func testRefinedCodableAndPieces() throws {
        let old = Data(#"{"id":"a0","start":0,"end":1,"text":"Test","isFinal":true}"#.utf8)
        XCTAssertFalse(try JSONDecoder().decode(LiveSegment.self, from: old).refined)
        let new = LiveSegment(id: "w1", start: 0, end: 3, text: String(repeating: "synthetisch ", count: 80), refined: true)
        XCTAssertEqual(try JSONDecoder().decode(LiveSegment.self, from: JSONEncoder().encode(new)), new)
        XCTAssertTrue(LivePromptBuilder.pieces(new).allSatisfy(\.refined))
    }

    func testPromptVocabularyBudgetAndFreemail() {
        let prompt = LiveRefinement.prompt(names: ["Anna Muster"], emails: ["a@beispiel.test", "b@gmail.com"], glossary: "Quantenfrosch", count: { $0.utf8.count })
        XCTAssertTrue(prompt.contains("Anna Muster"))
        XCTAssertTrue(prompt.contains("beispiel"))
        XCTAssertFalse(prompt.contains("gmail"))
        XCTAssertLessThanOrEqual(prompt.utf8.count, 200)
    }

    func testNoReplacementOnEmptyRefinementAndEvidenceSplit() {
        let a = LiveSegment(id: "a0", start: 0, end: 6, text: "Test")
        var segments = [a]
        var state = LiveState()
        state.replaceRefined(segments: &segments, from: 0, to: 6, lines: [])
        XCTAssertEqual(segments, [a])
        XCTAssertEqual(state.transcriptVersion, 1)
        _ = state.apply(LiveDelta(add: [.init(kind: .open, text: "Frage", evidence: ["a0"])]), segments: segments)
        _ = state.apply(LiveDelta(answered: [.init(id: state.items[0].id, evidence: ["a0"])]), segments: segments)
        let lines = [LiveSegment(id: "w0", start: 0, end: 3, text: "Eins", refined: true),
                     LiveSegment(id: "w1", start: 3, end: 6, text: "Zwei", refined: true)]
        state.replaceRefined(segments: &segments, from: 0, to: 6, lines: lines)
        XCTAssertEqual(state.items[0].evidence.map(\.segmentId), ["w0", "w1"])
        XCTAssertEqual(state.items[0].answerEvidence.map(\.segmentId), ["w0", "w1"])
        XCTAssertTrue(state.items[0].evidence.allSatisfy { $0.transcriptVersion == 2 })
    }

    func testDeferredRangesSurviveArchiveAndRepeatedImport() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let source = root.appendingPathComponent("synthetic.caf")
        try Data([1, 2, 3]).write(to: source)
        let archive = try MeetingArchive(root: root.appendingPathComponent("archive"), quota: 100)
        let consent = ConsentLog(records: [ConsentRecord(confirmedAt: Date(), channel: .app, reason: .start,
            scopes: [.recording, .transcription], purpose: "Test", controller: "Test", retentionDays: 1)])
        let ranges = [LiveRefinementRange(start: 1, end: 2)]
        let live = MeetingArchive.LiveImport(consent: consent, live: LiveState(), segments: [], notes: nil, deferredRefinement: ranges)
        let id = UUID()
        _ = try await archive.importMedia(source, duration: 3, live: live, id: id)
        let repeated = try await archive.importMedia(source, duration: 3, live: live, id: id)
        XCTAssertEqual(repeated.deferredRefinement, ranges)
        let reopened = try MeetingArchive(root: root.appendingPathComponent("archive"), quota: 100)
        let saved = try await reopened.load(id)
        XCTAssertEqual(saved.deferredRefinement, ranges)
        var changed = live
        changed.deferredRefinement = []
        do {
            _ = try await archive.importMedia(source, duration: 3, live: changed, id: id)
            XCTFail("A repeated import must not silently lose deferred ranges")
        } catch VoiceError.conflict { }
    }
}
