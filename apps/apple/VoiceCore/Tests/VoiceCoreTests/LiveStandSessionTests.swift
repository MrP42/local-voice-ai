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

    func testTerminalEntriesSuppressOnlyReplaysOfTheSameAudioAfterRefinement() throws {
        for kind in [LiveItem.Kind.todo, .open] {
            for discard in [false, true] {
                var stand = LiveStandV2()
                let delta = LiveDelta(add: [.init(kind: kind, text: "Plan prüfen", evidence: ["a1"])])
                _ = try stand.apply(delta, segments: [segment])
                let id = try XCTUnwrap(stand.blocks.first?.items.first?.id)
                XCTAssertTrue(discard ? stand.discard(id) : stand.confirmDone(id))
                let status = discard ? "discarded" : kind == .open ? "answered" : "done"
                // Different segment IDs/version, same audio, then restart.
                var segments = [segment]
                let refined = LiveSegment(id: "w1", start: 0, end: 5, text: "Feinfassung", refined: true)
                stand.replaceRefined(segments: &segments, from: 0, to: 5, lines: [refined])
                stand = try StandMigration.open(JSONEncoder().encode(stand))
                let replay = try stand.apply(LiveDelta(add: [.init(kind: kind, text: "Plan prüfen", evidence: ["w1"])]), segments: [refined])
                XCTAssertTrue(replay.added.isEmpty)
                XCTAssertEqual(stand.blocks.flatMap(\.items).count, 1)
                XCTAssertEqual(stand.blocks[0].items[0].status, status)
                // The same wording at a later audio position is a new occurrence.
                let later = LiveSegment(id: "a2", start: 10, end: 15, text: "Plan erneut prüfen")
                let fresh = try stand.apply(LiveDelta(add: [.init(kind: kind, text: "Plan prüfen", evidence: ["a2"])]), segments: [later])
                XCTAssertEqual(fresh.added.count, 1)
                XCTAssertEqual(stand.blocks.flatMap(\.items).map(\.status), [status, "open"])
            }
        }
    }

    func testNewItemsFollowEvidenceTimeAndOpenTopicBoundaries() throws {
        let a = LiveSegment(id: "a", start: 2, end: 4, text: "Früherer Punkt")
        let b = LiveSegment(id: "b", start: 12, end: 14, text: "Aktueller Punkt")
        for closed in [false, true] {
            var stand = LiveStandV2(blocks: [
                StandBlock(id: "A", title: "A", start: 0, end: closed ? 10000 : nil, status: closed ? "closed" : "open"),
                StandBlock(id: "B", title: "B", start: 10000, status: "open")
            ])
            _ = try stand.apply(LiveDelta(add: [
                .init(kind: .todo, text: "Frühe Aufgabe", evidence: ["a"]),
                .init(kind: .todo, text: "Späte Aufgabe", evidence: ["b"])
            ]), segments: [a, b])
            XCTAssertEqual(stand.blocks.first { $0.id == "B" }?.items.map(\.text), ["Späte Aufgabe"])
            XCTAssertEqual(stand.blocks.first { $0.id == "A" }?.items.map(\.text), closed ? [] : ["Frühe Aufgabe"])
            if closed {
                XCTAssertEqual(stand.blocks.first { $0.title == "Ohne Thema" }?.items.map(\.text), ["Frühe Aufgabe"])
                XCTAssertEqual(stand.blocks.first { $0.id == "A" }?.status, "closed")
            }
        }
        var ended = LiveStandV2(blocks: [StandBlock(id: "A", title: "A", start: 0, end: 1000, status: "open")])
        _ = try ended.apply(LiveDelta(add: [.init(kind: .todo, text: "Außerhalb", evidence: ["a"])]), segments: [a])
        XCTAssertTrue(ended.blocks.first { $0.id == "A" }?.items.isEmpty == true)
        XCTAssertEqual(ended.blocks.first { $0.title == "Ohne Thema" }?.items.count, 1)
    }

    func testTerminalReplayAndFreshOccurrenceAreIndependentOfAddOrder() throws {
        let original = StandEvidence(transcript_version: 1, segment_id: "old", start: 0, end: 5000)
        let replay = LiveSegment(id: "replay", start: 4, end: 11, text: "Anna morgen Plan prüfen")
        let fresh = LiveSegment(id: "fresh", start: 10, end: 15, text: "Plan prüfen")
        for kind in [LiveItem.Kind.todo, .open] {
            for status in [kind == .todo ? "done" : "answered", "discarded"] {
                var results: [LiveStandV2] = []
                for order in [["replay", "fresh"], ["fresh", "replay"]] {
                    let frozen = StandItem(id: "old", kind: kind == .todo ? "task" : "question",
                        text: "Plan prüfen", status: status, evidence: [original],
                        answer_evidence: kind == .open ? [original] : [])
                    var stand = LiveStandV2(blocks: [StandBlock(id: "migration/without-topic", title: "Ohne Thema",
                        status: "open", items: [frozen])])
                    let report = try stand.apply(LiveDelta(add: order.map {
                        .init(kind: kind, text: " PLAN PRÜFEN! ", owner: $0 == "replay" ? "Anna" : nil,
                              due: $0 == "replay" ? "morgen" : nil, evidence: [$0])
                    }), segments: [replay, fresh])
                    XCTAssertEqual(report.added.count, 1)
                    XCTAssertTrue(report.updated.isEmpty)
                    XCTAssertEqual(stand.blocks[0].items.count, 2)
                    XCTAssertEqual(stand.blocks[0].items[0], frozen)
                    XCTAssertEqual(stand.blocks[0].items[1].evidence.map(\.segment_id), ["fresh"])
                    for _ in 0..<3 {
                        _ = try stand.apply(LiveDelta(
                            add: [.init(kind: kind, text: "Plan prüfen", owner: "Anna", due: "morgen", evidence: ["replay"])],
                            update: [.init(id: "old", text: "Geändert", evidence: ["replay"])],
                            answered: [.init(id: "old", evidence: ["replay"])]), segments: [replay])
                        XCTAssertEqual(stand.blocks[0].items[0], frozen)
                    }
                    results.append(stand)
                }
                XCTAssertEqual(results[0], results[1])
            }
        }
    }

    func testOpenEntriesStillExtendTheirEvidence() throws {
        var stand = LiveStandV2()
        let first = LiveSegment(id: "first", start: 0, end: 5, text: "Plan prüfen")
        let later = LiveSegment(id: "later", start: 10, end: 15, text: "Plan prüfen")
        for segment in [first, later] {
            _ = try stand.apply(LiveDelta(add: [.init(kind: .todo, text: "Plan prüfen", evidence: [segment.id])]), segments: [segment])
        }
        XCTAssertEqual(stand.blocks.flatMap(\.items).count, 1)
        XCTAssertEqual(stand.blocks[0].items[0].evidence.map(\.segment_id), ["first", "later"])
    }

    func testClosedTopicReplayUsesFrozenTimeRangeAndLeavesNewItemsUngrouped() throws {
        let proof = StandEvidence(transcript_version: 1, segment_id: "old", start: 0, end: 5000)
        let closed = StandBlock(id: "closed", title: "Plan", start: 0, end: 10000, status: "closed", evidence: [proof])
        // The replay overlaps the topic range, beyond its narrower title evidence.
        let replay = LiveSegment(id: "replay", start: 8, end: 9, text: "Plan")
        let later = LiveSegment(id: "later", start: 20, end: 25, text: "Plan")
        for topicFirst in [false, true] {
            var stand = LiveStandV2(blocks: [closed])
            let topic = LiveDelta.Add(kind: .topic, text: " PLAN! ", evidence: ["replay"])
            let task = LiveDelta.Add(kind: .todo, text: "Neue Aufgabe", evidence: ["replay"])
            for _ in 0..<3 {
                let report = try stand.apply(LiveDelta(add: topicFirst ? [topic, task] : [task, topic],
                    update: [.init(id: "closed", text: "Anderes Thema", evidence: ["replay"])]), segments: [replay])
                XCTAssertFalse(report.updated.contains("closed"))
                XCTAssertEqual(stand.blocks.filter { $0.title != "Ohne Thema" }, [closed])
                XCTAssertEqual(stand.blocks.first { $0.title == "Ohne Thema" }?.items.map(\.text), ["Neue Aufgabe"])
            }
            let report = try stand.apply(LiveDelta(add: [.init(kind: .topic, text: "Plan", evidence: ["later"])]), segments: [later])
            XCTAssertEqual(report.added.count, 1)
            XCTAssertEqual(stand.blocks.first { $0.id == "closed" }, closed)
            XCTAssertEqual(stand.blocks.filter { $0.title == "Plan" }.map(\.status), ["closed", "open"])
        }
    }

    func testRuntimeIDsUseUTF8IdentityForActionsUpdatesAndEvidence() throws {
        let nfc = "caf\u{e9}", nfd = "cafe\u{301}"
        let proof = StandEvidence(transcript_version: 1, segment_id: "a1", start: 125, end: 4875)
        var stand = LiveStandV2(blocks: [StandBlock(id: "block", title: "Thema", status: "open", items: [
            StandItem(id: nfc, kind: "question", text: "Erste Frage", status: "answer_proposed", evidence: [proof], answer_evidence: [proof]),
            StandItem(id: nfd, kind: "question", text: "Zweite Frage", status: "answer_proposed", evidence: [], answer_evidence: [])
        ])])
        XCTAssertEqual(stand.evidence(for: nfd), [])
        XCTAssertTrue(stand.rejectAnswer(nfd))
        XCTAssertEqual(stand.blocks[0].items.map(\.status), ["answer_proposed", "open"])
        _ = try stand.apply(LiveDelta(update: [.init(id: nfd, text: "Präzisiert", evidence: ["a1"])]), segments: [segment])
        XCTAssertEqual(stand.blocks[0].items.map(\.text), ["Erste Frage", "Präzisiert"])
        XCTAssertTrue(stand.confirmDone(nfd))
        XCTAssertEqual(stand.blocks[0].items.map(\.status), ["answer_proposed", "answered"])
        XCTAssertTrue(stand.discard(nfc))
        XCTAssertEqual(stand.blocks[0].items.map(\.status), ["discarded", "answered"])
        for section in ["block", "recommendation", "agenda"] {
            var lookup = LiveStandV2()
            if section == "block" { lookup.blocks = [StandBlock(id: nfc, evidence: [proof]), StandBlock(id: nfd)] }
            if section == "recommendation" { lookup.recommendations = [StandRecommendation(id: nfc, evidence: [proof]), StandRecommendation(id: nfd)] }
            if section == "agenda" { lookup.agenda = [StandAgenda(id: nfc, evidence: [proof]), StandAgenda(id: nfd)] }
            XCTAssertEqual(lookup.evidence(for: nfd), [])
            XCTAssertEqual(lookup.evidence(for: nfc), [proof])
        }
    }

    func testRecommendationActionsKeepTerminalProposalsOutOfLaterTicks() throws {
        let proof = StandEvidence(transcript_version: 1, segment_id: "a1", start: 125, end: 4875)
        for kind in ["open_question", "next_step"] {
            for discard in [false, true] {
                var stand = LiveStandV2(blocks: [StandBlock(id: "b", title: "Thema", status: "open")],
                    recommendations: [StandRecommendation(id: "r", kind: kind, text: "Plan prüfen", status: "proposed", is_proposal: true, evidence: [proof])])
                XCTAssertTrue(discard ? stand.discardRecommendation("r") : stand.adoptRecommendation("r"))
                XCTAssertEqual(stand.recommendations[0].status, discard ? "discarded" : "adopted")
                if !discard {
                    let item = try XCTUnwrap(stand.blocks[0].items.first)
                    XCTAssertEqual(item.kind, kind == "open_question" ? "question" : "task")
                    XCTAssertEqual(item.text, "Plan prüfen")
                    XCTAssertEqual(item.status, "open")
                    XCTAssertEqual(item.evidence, [proof])
                    XCTAssertNil(item.owner); XCTAssertNil(item.due)
                    XCTAssertTrue(item.answer_evidence.isEmpty)
                }
                XCTAssertFalse(stand.adoptRecommendation("r"))
                XCTAssertFalse(stand.discardRecommendation("r"))
                let frozen = stand.recommendations[0]
                stand = try StandMigration.open(JSONEncoder().encode(stand))
                for _ in 0..<3 {
                    _ = try stand.apply(LiveDelta(add: [.init(kind: .suggestion, text: "Plan prüfen", evidence: ["a1"])],
                        update: [.init(id: "r", text: "Geändert", evidence: ["a1"])]), segments: [segment])
                    XCTAssertEqual(stand.recommendations[0].status, discard ? "discarded" : "adopted")
                    XCTAssertEqual(stand.recommendations[0], frozen)
                }
                XCTAssertEqual(stand.recommendations.count, 1)
                let later = LiveSegment(id: "a2", start: 10, end: 15, text: "Plan prüfen")
                _ = try stand.apply(LiveDelta(add: [.init(kind: .suggestion, text: "Plan prüfen", evidence: ["a2"])]), segments: [later])
                XCTAssertEqual(stand.recommendations.count, 2)
                XCTAssertEqual(stand.recommendations[0], frozen)
                XCTAssertEqual(stand.recommendations[0].status, discard ? "discarded" : "adopted")
                XCTAssertEqual(stand.recommendations[1].status, "proposed")
                XCTAssertEqual(stand.blocks[0].items.count, discard ? 0 : 1)
            }
        }
    }

    func testRecommendationActionsRequireProposedStatusButOnlyAdoptionRequiresEvidence() {
        let proof = StandEvidence(transcript_version: 1, segment_id: "a1", start: 125, end: 4875)
        for status in ["proposed", "adopted", "discarded"] {
            for evidence in [[proof], []] {
                var stand = LiveStandV2(recommendations: [StandRecommendation(id: "r", kind: "next_step", text: "Prüfen", status: status, evidence: evidence)])
                let before = stand
                XCTAssertFalse(stand.adoptRecommendation("r")) // No running topic.
                XCTAssertEqual(stand, before)
                stand.blocks = [StandBlock(id: "b", title: "Thema", status: "open")]
                if status != "proposed" || evidence.isEmpty {
                    let original = stand
                    XCTAssertFalse(stand.adoptRecommendation("r"))
                    XCTAssertEqual(stand, original)
                }
                XCTAssertEqual(stand.discardRecommendation("r"), status == "proposed")
                XCTAssertEqual(stand.recommendations[0].status, status == "proposed" ? "discarded" : status)
                XCTAssertEqual(stand.recommendations[0].evidence, evidence)
            }
        }
        var unicode = LiveStandV2(blocks: [StandBlock(id: "b", status: "open")], recommendations: [
            StandRecommendation(id: "\u{e9}", kind: "next_step", text: "Prüfen", status: "proposed", evidence: [proof])
        ])
        XCTAssertFalse(unicode.adoptRecommendation("e\u{301}"))
        XCTAssertFalse(unicode.discardRecommendation("e\u{301}"))
        XCTAssertTrue(unicode.discardRecommendation("\u{e9}"))
    }

    func testRecommendationAdoptionUsesOccasionTopicAndReservesAllIDs() throws {
        let proof = StandEvidence(transcript_version: 1, segment_id: "a", start: 1000, end: 2000)
        var stand = LiveStandV2(blocks: [StandBlock(id: "A", title: "A", start: 0, end: 10000, status: "closed"),
            StandBlock(id: "B", title: "B", start: 10000, status: "open")],
            agenda: [StandAgenda(id: "r/adopted")],
            recommendations: [StandRecommendation(id: "r", kind: "next_step", text: "Prüfen", status: "proposed", evidence: [proof])])
        let target = try XCTUnwrap(stand.adoptTarget("r"))
        XCTAssertEqual(target.blockID, "A")
        XCTAssertEqual(target.title, "A")
        XCTAssertNil(stand.adoptBlockReason("r"))
        let beforeQuery = stand
        XCTAssertEqual(stand.adoptTarget("r")?.blockID, "A")
        XCTAssertEqual(stand, beforeQuery)
        XCTAssertTrue(stand.adoptRecommendation("r"))
        XCTAssertEqual(stand.blocks.first { $0.id == target.blockID }?.items.first?.id, "r/adopted_")
        XCTAssertEqual(stand.blocks[0].items.first?.evidence, [proof])
        XCTAssertEqual(stand.blocks[0].items.first?.kind, "task")
        XCTAssertEqual(stand.blocks[0].status, "closed")
        XCTAssertEqual(stand.blocks[0].end, 10000)
        XCTAssertTrue(stand.blocks[1].items.isEmpty)
        XCTAssertEqual(stand.recommendations[0].status, "adopted")
        XCTAssertNil(stand.adoptTarget("r"))
        XCTAssertEqual(stand.adoptBlockReason("r"), .nichtVorgeschlagen)
    }

    func testEvidenceFreeAIRecommendationCanBeDiscarded() throws {
        var stand = LiveStandV2()
        _ = try stand.apply(LiveDelta(add: [.init(kind: .suggestion, text: "Plan prüfen", evidence: [])]), segments: [])
        let recommendation = try XCTUnwrap(stand.recommendations.first)
        XCTAssertEqual(recommendation.status, "proposed")
        XCTAssertTrue(recommendation.evidence.isEmpty)
        XCTAssertNil(stand.adoptTarget(recommendation.id))
        XCTAssertEqual(stand.adoptBlockReason(recommendation.id), .keinBeleg)
        XCTAssertFalse(stand.adoptRecommendation(recommendation.id))
        XCTAssertTrue(stand.discardRecommendation(recommendation.id))
        XCTAssertEqual(stand.recommendations[0].status, "discarded")
        XCTAssertFalse(stand.discardRecommendation(recommendation.id))
    }

    func testEveryProposedRecommendationCanBeDiscardedWithoutEvidenceOrTopic() {
        for kind in ["open_question", "next_step", "unknown"] {
            var stand = LiveStandV2(recommendations: [StandRecommendation(id: "r", kind: kind, status: "proposed")])
            XCTAssertTrue(stand.discardRecommendation("r"))
            XCTAssertEqual(stand.recommendations[0].status, "discarded")
            XCTAssertTrue(stand.blocks.isEmpty)
        }
    }

    func testClosedOccasionCanReceiveAdoptionWithoutAnyRunningTopic() throws {
        let proof = StandEvidence(start: 1000, end: 2000)
        for (kind, itemKind) in [("next_step", "task"), ("open_question", "question")] {
            var stand = LiveStandV2(blocks: [StandBlock(id: "A", title: "Abgeschlossen", start: 0, end: 5000, status: "closed")],
                recommendations: [StandRecommendation(id: "r", kind: kind, status: "proposed", evidence: [proof])])
            XCTAssertNil(stand.runningTopic)
            let target = try XCTUnwrap(stand.adoptTarget("r"))
            XCTAssertEqual(target.blockID, "A")
            XCTAssertNil(stand.adoptBlockReason("r"))
            XCTAssertTrue(stand.adoptRecommendation("r"))
            XCTAssertEqual(stand.blocks[0].items.first?.kind, itemKind)
            XCTAssertEqual(stand.blocks[0].items.first?.evidence, [proof])
            XCTAssertEqual(stand.blocks[0].status, "closed")
            XCTAssertEqual(stand.blocks[0].end, 5000)
        }
    }

    func testAdoptionFallsBackToRunningTopicOnlyWithoutOccasion() throws {
        // Before all topics, in a gap, across the next boundary, and in two topics.
        let evidenceSets = [
            [StandEvidence(start: 0, end: 500)],
            [StandEvidence(start: 5000, end: 6000)],
            [StandEvidence(start: 9000, end: 11000)],
            [StandEvidence(start: 2000, end: 3000), StandEvidence(start: 11000, end: 12000)]
        ]
        for evidence in evidenceSets {
            var stand = LiveStandV2(blocks: [
                StandBlock(id: "B", title: "Aktuell", start: 10000, status: "open"),
                StandBlock(id: "A", title: "Abgeschlossen", start: 1000, end: 4000, status: "closed")
            ], recommendations: [StandRecommendation(id: "r", kind: "open_question", text: "Nachfragen", status: "proposed", evidence: evidence)])
            let target = try XCTUnwrap(stand.adoptTarget("r"))
            XCTAssertEqual(target.blockID, "B")
            XCTAssertEqual(target.title, "Aktuell")
            XCTAssertNil(stand.adoptBlockReason("r"))
            XCTAssertTrue(stand.adoptRecommendation("r"))
            XCTAssertEqual(stand.blocks.first { $0.id == target.blockID }?.items.first?.kind, "question")
            XCTAssertEqual(stand.blocks[0].items.first?.evidence, evidence)
            XCTAssertTrue(stand.blocks[1].items.isEmpty)
        }
    }

    func testNoOccasionAndNoRunningTopicBlocksAdoptionWithoutMutation() {
        let proof = StandEvidence(start: 30000, end: 31000)
        var stand = LiveStandV2(blocks: [StandBlock(id: "A", title: "A", start: 0, end: 10000, status: "closed")],
            recommendations: [StandRecommendation(id: "r", kind: "next_step", status: "proposed", evidence: [proof])])
        let before = stand
        XCTAssertNil(stand.adoptTarget("r"))
        XCTAssertEqual(stand.adoptBlockReason("r"), .keinThema)
        XCTAssertFalse(stand.adoptRecommendation("r"))
        XCTAssertEqual(stand, before)
        XCTAssertTrue(stand.discardRecommendation("r"))
    }

    func testRunningTopicDoesNotReviveOlderOpenTopicAfterNewerClosedTopic() {
        let proof = StandEvidence(start: 30000, end: 31000)
        var stand = LiveStandV2(blocks: [
            StandBlock(id: "A", title: "Älter", start: 0, status: "open"),
            StandBlock(id: "B", title: "Neuer", start: 10000, end: 20000, status: "closed")
        ], recommendations: [StandRecommendation(id: "r", kind: "next_step", status: "proposed", evidence: [proof])])
        XCTAssertNil(stand.runningTopic)
        XCTAssertNil(stand.adoptTarget("r"))
        XCTAssertEqual(stand.adoptBlockReason("r"), .keinThema)
        let before = stand
        XCTAssertFalse(stand.adoptRecommendation("r"))
        XCTAssertEqual(stand, before)
        // A remains a valid occasion for its own time range, even though it is not running.
        stand.recommendations[0].evidence = [StandEvidence(start: 1000, end: 2000)]
        XCTAssertEqual(stand.adoptTarget("r")?.blockID, "A")
        XCTAssertTrue(stand.adoptRecommendation("r"))
        XCTAssertEqual(stand.blocks[0].items.count, 1)
        // A newer open topic is the one shared by display and fallback adoption.
        stand.blocks.append(StandBlock(id: "C", title: "Aktuell", start: 40000, status: "open"))
        stand.recommendations.append(StandRecommendation(id: "fallback", kind: "next_step", status: "proposed", evidence: [proof]))
        XCTAssertEqual(stand.runningTopic?.id, "C")
        XCTAssertEqual(stand.adoptTarget("fallback")?.blockID, "C")
        XCTAssertTrue(stand.adoptRecommendation("fallback"))
        XCTAssertEqual(stand.blocks[2].items.count, 1)
    }

    func testTopicSelectionExcludesSyntheticGroupingAndUsesTimeBoundaries() {
        var stand = LiveStandV2(blocks: [
            StandBlock(id: "migration/without-topic", title: "Ohne Thema", start: 30000, status: "open"),
            StandBlock(id: "B", title: "B", start: 10000, status: "open"),
            StandBlock(id: "A", title: "A", start: 0, status: "open")
        ], recommendations: [StandRecommendation(id: "r", kind: "next_step", status: "proposed")])
        XCTAssertEqual(stand.runningTopic?.id, "B")
        for (start, end, expected) in [(0, 0, "A"), (9000, 10000, "A"), (10000, 10000, "B"), (30000, 31000, "B")] {
            stand.recommendations[0].evidence = [StandEvidence(start: Int64(start), end: Int64(end))]
            XCTAssertEqual(stand.adoptTarget("r")?.blockID, expected)
        }
        stand.blocks[1].end = 20000
        XCTAssertNil(stand.runningTopic)
        XCTAssertNil(stand.adoptTarget("r"))
        XCTAssertEqual(stand.adoptBlockReason("r"), .keinThema)
    }

    func testAdoptionBlockReasonsAndByteExactIDs() {
        let proof = StandEvidence(start: 1000, end: 2000)
        var stand = LiveStandV2(blocks: [StandBlock(id: "b", status: "open")])
        XCTAssertNil(stand.adoptTarget("missing"))
        XCTAssertEqual(stand.adoptBlockReason("missing"), .nichtVorgeschlagen)
        for status in ["proposed", "adopted", "discarded", "unknown"] {
            for evidence in [[StandEvidence](), [proof]] {
                stand.recommendations = [StandRecommendation(id: "\u{e9}", kind: "next_step", status: status, evidence: evidence)]
                XCTAssertEqual(stand.adoptBlockReason("e\u{301}"), .nichtVorgeschlagen)
                XCTAssertNil(stand.adoptTarget("e\u{301}"))
                let expected: StandAdoptBlockReason? = status != "proposed" ? .nichtVorgeschlagen : evidence.isEmpty ? .keinBeleg : nil
                XCTAssertEqual(stand.adoptBlockReason("\u{e9}"), expected)
                XCTAssertEqual(stand.adoptTarget("\u{e9}")?.blockID, expected == nil ? "b" : nil)
            }
        }
    }

    func testArchiveAndSessionRejectUnknownStandSchemaInsteadOfUsingLegacyFallback() throws {
        let session = LiveMeetingSession(id: UUID(), title: "Test", startedAt: Date(timeIntervalSince1970: 0),
            consent: ConsentLog(), live: LiveStandV2(), segments: [], notes: "", seconds: 0)
        var sessionJSON = try XCTUnwrap(JSONSerialization.jsonObject(with: JSONEncoder().encode(session)) as? [String: Any])
        sessionJSON["live"] = ["schema": "lva.stand/99"]
        XCTAssertThrowsError(try JSONDecoder().decode(LiveMeetingSession.self, from: JSONSerialization.data(withJSONObject: sessionJSON))) { error in
            guard case StandMigrationError.unknownSchema = error else { return XCTFail("\(error)") }
        }
        var document: [String: Any] = ["id": UUID().uuidString, "createdAt": 0, "originalName": "test", "originalExtension": "caf",
            "digest": "test", "bytes": 1, "duration": 1, "nextOffset": 0, "segments": [], "live": ["summary": "Altstand"]]
        // A structurally complete v2 payload with a future schema must also fail.
        var future = try XCTUnwrap(JSONSerialization.jsonObject(with: JSONEncoder().encode(LiveStandV2())) as? [String: Any])
        future["schema"] = "lva.stand/99"
        for payload in [["schema": "lva.stand/99"] as [String: Any], future] {
            document["liveStand"] = payload
            XCTAssertThrowsError(try JSONDecoder().decode(MeetingDocument.self, from: JSONSerialization.data(withJSONObject: document))) { error in
                guard case StandMigrationError.unknownSchema = error else { return XCTFail("\(error)") }
            }
        }
        for current in [LiveStandV2(), try oldState().standV2()] {
            document["liveStand"] = try JSONSerialization.jsonObject(with: JSONEncoder().encode(current))
            let loaded = try JSONDecoder().decode(MeetingDocument.self, from: JSONSerialization.data(withJSONObject: document))
            XCTAssertEqual(loaded.liveStand, current)
        }
        document["liveStand"] = try JSONSerialization.jsonObject(with: JSONEncoder().encode(oldState()))
        let nestedLegacy = try JSONDecoder().decode(MeetingDocument.self, from: JSONSerialization.data(withJSONObject: document))
        XCTAssertEqual(nestedLegacy.liveStand?.legacy_v1, try StandMigration.archive(oldState()))
        document.removeValue(forKey: "liveStand")
        let migrated = try JSONDecoder().decode(MeetingDocument.self, from: JSONSerialization.data(withJSONObject: document))
        XCTAssertEqual(migrated.liveStand?.summary, "Altstand")
    }

    func testV2MarkersWithoutValidSchemaFailAtEveryPersistenceBoundary() throws {
        let session = LiveMeetingSession(id: UUID(), title: "Test", startedAt: Date(timeIntervalSince1970: 0),
            consent: ConsentLog(), live: LiveStandV2(), segments: [], notes: "", seconds: 0)
        var sessionJSON = try XCTUnwrap(JSONSerialization.jsonObject(with: JSONEncoder().encode(session)) as? [String: Any])
        var document: [String: Any] = ["id": UUID().uuidString, "createdAt": 0, "originalName": "test", "originalExtension": "caf",
            "digest": "test", "bytes": 1, "duration": 1, "nextOffset": 0, "segments": [], "live": ["summary": "Altstand"]]
        let schemas: [Any?] = [nil, NSNull(), "lva.stand/99", 2]
        let markerValues: [Any] = [[Any](), NSNull()]
        for key in StandMigration.v2ExclusivePayloadKeys {
            let marker = key.rawValue
            for schema in schemas {
                // Key presence counts even when the marker itself is null.
                for value in markerValues {
                    var payload: [String: Any] = [marker: value, "summary": "Nicht verlieren"]
                    if let schema { payload["schema"] = schema }
                    let data = try JSONSerialization.data(withJSONObject: payload)
                    XCTAssertThrowsError(try StandMigration.open(data), marker) { error in
                        guard case StandMigrationError.unknownSchema = error else { return XCTFail("\(error)") }
                    }
                    sessionJSON["live"] = payload
                    XCTAssertThrowsError(try JSONDecoder().decode(LiveMeetingSession.self,
                        from: JSONSerialization.data(withJSONObject: sessionJSON))) { error in
                        guard case StandMigrationError.unknownSchema = error else { return XCTFail("\(error)") }
                    }
                    document["liveStand"] = payload
                    XCTAssertThrowsError(try JSONDecoder().decode(MeetingDocument.self,
                        from: JSONSerialization.data(withJSONObject: document))) { error in
                        guard case StandMigrationError.unknownSchema = error else { return XCTFail("\(error)") }
                    }
                }
            }
        }
        let versionAndProgress = Data(#"{"schema":null,"transcript_version":7,"processed_through":12000}"#.utf8)
        XCTAssertThrowsError(try StandMigration.open(versionAndProgress)) { error in
            guard case StandMigrationError.unknownSchema = error else { return XCTFail("\(error)") }
        }
        let old = oldState()
        for schema in [nil, NSNull()] as [Any?] {
            var legacy = try XCTUnwrap(JSONSerialization.jsonObject(with: JSONEncoder().encode(old)) as? [String: Any])
            // Neither model knows this extension: retain permissive V1 decoding.
            legacy["vendor_extension"] = ["note": "V1", "version": 7]
            if let schema { legacy["schema"] = schema }
            let migrated = try StandMigration.open(JSONSerialization.data(withJSONObject: legacy))
            XCTAssertEqual(migrated.legacy_v1, try StandMigration.archive(old))
            XCTAssertEqual(migrated.blocks.first?.items.count, 2)
            sessionJSON["live"] = legacy
            let restoredSession = try JSONDecoder().decode(LiveMeetingSession.self,
                from: JSONSerialization.data(withJSONObject: sessionJSON))
            XCTAssertEqual(restoredSession.live, migrated)
            document["liveStand"] = legacy
            let restoredDocument = try JSONDecoder().decode(MeetingDocument.self,
                from: JSONSerialization.data(withJSONObject: document))
            XCTAssertEqual(restoredDocument.liveStand, migrated)
        }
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
