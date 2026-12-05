import Foundation
import XCTest
@testable import VoiceCore

/// Anzeige-Projektion für Live-Ansicht und Tischmodus (I6, lva#1141). Alle Namen und Inhalte sind erfunden.
final class LiveStandDisplayTests: XCTestCase {
    private func ref(_ id: String, _ start: Int64, _ end: Int64) -> StandEvidence {
        StandEvidence(transcript_version: 1, segment_id: id, start: start, end: end)
    }

    private func stand() -> LiveStandV2 {
        LiveStandV2(
            summary: "  Die Pilotämter starten am 1. Februar.  ",
            blocks: [
                StandBlock(id: "migration/without-topic", title: "Ohne Thema", start: 0, status: "closed", items: [
                    StandItem(id: "v1", kind: "statement", text: "Begrüßung.", status: "open", evidence: [ref("s1", 0, 4000)])
                ]),
                StandBlock(id: "b1", title: "Stand Pilot", start: 120_000, end: 840_000, status: "closed", items: [
                    StandItem(id: "e1", kind: "decision", text: "Start am 1. Februar.", status: "open", evidence: [ref("s2", 130_000, 140_000)]),
                    StandItem(id: "x1", kind: "task", text: "Verworfen.", status: "discarded")
                ]),
                StandBlock(id: "b2", title: "Altakten", start: 840_000, status: "open", items: [
                    StandItem(id: "q1", kind: "question", text: "Wer scannt die Altakten?", status: "answer_proposed",
                              evidence: [ref("s3", 850_000, 860_000)], answer_evidence: [ref("s4", 900_000, 910_000)]),
                    StandItem(id: "a1", kind: "task", text: "Angebot einholen", status: "open", owner: " Frau Keller ", due: "",
                              evidence: [ref("s3", 850_000, 860_000)]),
                    StandItem(id: "a2", kind: "task", text: "Raum buchen", status: "done"),
                    StandItem(id: "u1", kind: "unbekannt", text: "Neue Art.", status: "open"),
                    StandItem(id: "leer", kind: "task", text: "   ", status: "open")
                ]),
                StandBlock(id: "b3", title: "Schulung", start: 1_380_000, status: "open")
            ],
            agenda: [
                StandAgenda(id: "g1", title: "Stand Pilot", appointment_id: "t1", status: "covered"),
                StandAgenda(id: "g2", title: "Altakten", appointment_id: "t1", status: "open"),
                StandAgenda(id: "g3", title: "Lieferung der Scanner", appointment_id: nil, status: "unplanned")
            ],
            recommendations: [
                StandRecommendation(id: "r1", kind: "open_question", text: "Wer entscheidet über den Scandienst?", status: "proposed", is_proposal: true),
                StandRecommendation(id: "r2", kind: "next_step", text: "Übernommen.", status: "adopted", is_proposal: true),
                StandRecommendation(id: "r3", kind: "next_step", text: "Verworfen.", status: "discarded", is_proposal: true)
            ])
    }

    func testTopicsKeepOrderNumbersAndHideDiscardedOrEmptyEntries() {
        let display = LiveStandDisplay(stand())
        XCTAssertEqual(display.summary, "Die Pilotämter starten am 1. Februar.")
        XCTAssertEqual(display.topics.map(\.title), ["Ohne Thema", "Stand Pilot", "Altakten", "Schulung"])
        XCTAssertEqual(display.topics.map(\.number), [nil, 1, 2, 3])
        XCTAssertEqual(display.topics.map(\.isUntitled), [true, false, false, false])
        XCTAssertEqual(display.topics[1].entries.map(\.id), ["e1"])
        XCTAssertEqual(display.topics[2].entries.map(\.id), ["q1", "a1", "a2", "u1"])
        XCTAssertEqual(display.topics[2].start, 840)
        XCTAssertFalse(display.isEmpty)
    }

    func testCurrentTopicIsLatestOpenNamedTopic() {
        XCTAssertEqual(LiveStandDisplay(stand()).current?.id, "b3")
        var closed = stand()
        for index in closed.blocks.indices { closed.blocks[index].status = "closed" }
        // Ohne offenes Thema bleibt das zuletzt begonnene stehen.
        XCTAssertEqual(LiveStandDisplay(closed).current?.id, "b3")
        var early = stand()
        early.blocks = [early.blocks[0]]
        XCTAssertEqual(LiveStandDisplay(early).current?.id, "migration/without-topic")
        XCTAssertNil(LiveStandDisplay(LiveStandV2()).current)
        XCTAssertTrue(LiveStandDisplay(LiveStandV2()).isEmpty)
    }

    func testEmptyUntitledBlockIsNoTopic() {
        var stand = LiveStandV2(blocks: [StandBlock(id: "migration/without-topic", title: "Ohne Thema", start: 0, status: "open")])
        XCTAssertTrue(LiveStandDisplay(stand).topics.isEmpty)
        XCTAssertTrue(LiveStandDisplay(stand).isEmpty)
        // Ein echtes Thema mit demselben Titel bleibt ein Thema.
        stand.blocks = [StandBlock(id: "l4-1", title: "Ohne Thema", start: 0, status: "open")]
        XCTAssertEqual(LiveStandDisplay(stand).topics.map(\.number), [1])
    }

    func testEntryKindsStatesAndAttribution() throws {
        let display = LiveStandDisplay(stand())
        let question = try XCTUnwrap(display.entry("q1"))
        XCTAssertEqual(question.kind, .question)
        XCTAssertEqual(question.state, .answerProposed)
        XCTAssertTrue(question.canClose)
        XCTAssertEqual(question.topic, "Altakten")
        let task = try XCTUnwrap(display.entry("a1"))
        XCTAssertEqual(task.owner, "Frau Keller")
        // Leere Angaben sind keine Angaben: kein leerer Chip.
        XCTAssertNil(task.due)
        XCTAssertTrue(task.canClose)
        let done = try XCTUnwrap(display.entry("a2"))
        XCTAssertEqual(done.state, .closed)
        XCTAssertFalse(done.canClose)
        XCTAssertEqual(display.entry("u1")?.kind, .statement)
        XCTAssertFalse(try XCTUnwrap(display.entry("e1")).canClose)
        XCTAssertNil(display.entry("x1"))
        XCTAssertNil(display.entry("leer"))
        XCTAssertEqual(display.openQuestions.map(\.id), ["q1"])
    }

    func testAnswerQuotesAreNotCrowdedOutByQuestionQuotes() throws {
        // Drei Stellen zur Frage und eine spätere zur Antwort: Die Antwortstelle darf nicht an der Obergrenze scheitern.
        var stand = stand()
        stand.blocks[2].items[0].evidence = [ref("f1", 1000, 2000), ref("f2", 3000, 4000), ref("f3", 5000, 6000)]
        stand.blocks[2].items[0].answer_evidence = [ref("f4", 9000, 9500)]
        let segments = [
            LiveSegment(id: "f1", start: 1, end: 2, text: "Erste Stelle der Frage."),
            LiveSegment(id: "f2", start: 3, end: 4, text: "Zweite Stelle der Frage."),
            LiveSegment(id: "f3", start: 5, end: 6, text: "Dritte Stelle der Frage."),
            LiveSegment(id: "f4", start: 9, end: 9.5, text: "Die Antwort.")
        ]
        let question = try XCTUnwrap(LiveStandDisplay(stand).entry("q1"))
        XCTAssertEqual(LiveStandDisplay.quotes(for: question.evidence, in: segments).map(\.id), ["f1", "f2", "f3"])
        XCTAssertEqual(LiveStandDisplay.quotes(for: question.answerEvidence, in: segments).map(\.text), ["Die Antwort."])
        // Gemeinsam begrenzt fiele genau die Antwort weg; deshalb führt der Eintrag beide Listen getrennt.
        XCTAssertEqual(LiveStandDisplay.quotes(for: stand.evidence(for: "q1"), in: segments).map(\.id), ["f1", "f2", "f3"])
        // Antwortstellen gibt es nur an Fragen.
        XCTAssertEqual(LiveStandDisplay(stand).entry("a1")?.answerEvidence, [])
    }

    func testClosingThroughTheStandChangesTheDisplay() {
        var stand = stand()
        XCTAssertTrue(stand.confirmDone("q1"))
        XCTAssertTrue(stand.discard("a1"))
        let display = LiveStandDisplay(stand)
        XCTAssertEqual(display.entry("q1")?.state, .closed)
        XCTAssertNil(display.entry("a1"))
        XCTAssertTrue(display.openQuestions.isEmpty)
    }

    func testAgendaSplitsPlannedAndUnplanned() {
        let display = LiveStandDisplay(stand())
        XCTAssertEqual(display.planned.map(\.title), ["Stand Pilot", "Altakten"])
        XCTAssertEqual(display.planned.map(\.covered), [true, false])
        XCTAssertEqual(display.coveredCount, 1)
        XCTAssertEqual(display.unplanned.map(\.title), ["Lieferung der Scanner"])
    }

    func testOnlyOpenProposalsAreShown() {
        let display = LiveStandDisplay(stand())
        XCTAssertEqual(display.proposals.map(\.id), ["r1"])
        XCTAssertEqual(display.proposals.first?.isQuestion, true)
    }

    func testAdoptedProposalBecomesAnOpenEntryOfTheRunningTopic() throws {
        var stand = stand()
        stand.recommendations[0].evidence = [ref("s3", 850_000, 860_000)]
        XCTAssertEqual(LiveStandDisplay(stand).proposals.first?.canAdopt, true)
        XCTAssertTrue(stand.adoptRecommendation("r1"))
        let display = LiveStandDisplay(stand)
        XCTAssertTrue(display.proposals.isEmpty)
        let adopted = try XCTUnwrap(display.current?.entries.last)
        XCTAssertEqual(display.current?.title, "Schulung")
        XCTAssertEqual(adopted.kind, .question)
        XCTAssertEqual(adopted.state, .open)
        XCTAssertEqual(adopted.text, "Wer entscheidet über den Scandienst?")
        XCTAssertEqual(adopted.evidence, [ref("s3", 850_000, 860_000)])
        XCTAssertTrue(adopted.canClose)
    }

    func testProposalCannotBeAdoptedWithoutARunningTopicButCanBeDiscarded() {
        var stand = stand()
        stand.recommendations[0].evidence = [ref("s3", 850_000, 860_000)]
        stand.blocks[3].status = "closed"; stand.blocks[3].end = 1_500_000
        let before = LiveStandDisplay(stand)
        XCTAssertEqual(before.proposals.first?.canAdopt, false)
        XCTAssertFalse(stand.adoptRecommendation("r1"))
        XCTAssertEqual(LiveStandDisplay(stand), before, "Ein abgelehntes Übernehmen ändert nichts")
        XCTAssertTrue(stand.discardRecommendation("r1"))
        let after = LiveStandDisplay(stand)
        XCTAssertTrue(after.proposals.isEmpty)
        XCTAssertEqual(after.topics, before.topics, "Ein verworfener Vorschlag kommt nicht in den Stand")
    }

    func testQuotesFollowDisplayedSegmentsInTimeOrderWithoutDuplicates() {
        let segments = [
            LiveSegment(id: "s3", start: 850, end: 860, text: " Wer scannt die Altakten? ", speaker: "Sprecher 1"),
            LiveSegment(id: "s4", start: 900, end: 910, text: "Das macht der Dienstleister."),
            LiveSegment(id: "s5", start: 920, end: 930, text: "   ")
        ]
        let evidence = [ref("s4", 900_000, 910_000), ref("s3", 850_000, 860_000), ref("s3", 850_000, 860_000),
                        ref("fehlt", 1, 2), ref("s5", 920_000, 930_000)]
        let quotes = LiveStandDisplay.quotes(for: evidence, in: segments)
        XCTAssertEqual(quotes.map(\.id), ["s3", "s4"])
        XCTAssertEqual(quotes.first?.text, "Wer scannt die Altakten?")
        XCTAssertEqual(quotes.first?.speaker, "Sprecher 1")
        XCTAssertEqual(quotes.first?.start, 850)
        XCTAssertEqual(LiveStandDisplay.quotes(for: evidence, in: segments, limit: 1).map(\.id), ["s3"])
        XCTAssertTrue(LiveStandDisplay.quotes(for: [ref("fehlt", 1, 2)], in: segments).isEmpty)
    }

    func testQuoteUsesRefinedLineThatReplacedTheCitedOne() {
        // Die Feinfassung ersetzt die vorläufige Zeile; der Beleg zeigt weiter auf die alte Kennung.
        let segments = [
            LiveSegment(id: "s1", start: 10, end: 20, text: "vorläufig erkannt"),
            LiveSegment(id: "r1", start: 10, end: 20, text: "Fein erkannt.", refined: true)
        ]
        let quotes = LiveStandDisplay.quotes(for: [ref("s1", 10_000, 20_000)], in: segments)
        XCTAssertEqual(quotes.map(\.id), ["r1"])
        XCTAssertEqual(quotes.first?.text, "Fein erkannt.")
    }
}
