import XCTest
@testable import VoiceCore

/// Vorschauzeile und Vorlesedauer der Seitenliste im Reiter Vorlesen; nur synthetische Texte.
final class ReadingPageListTextTests: XCTestCase {
    func testPreviewDropsMarkdownSpeakerAndDirectionTags() {
        let text = "# Probetitel\n\n<German Father> Guten Morgen [break] **zusammen**."
        XCTAssertEqual(ReadingPageListText.preview(text: text, title: "Probetitel"), "Guten Morgen zusammen.")
    }

    func testPreviewSkipsATruncatedTitleRepeatedAtTheStart() {
        let text = "Ein langer erster Satz, der als Titel dient und dann weitergeht"
        XCTAssertEqual(ReadingPageListText.preview(text: text, title: "Ein langer erster Satz…"),
                       "der als Titel dient und dann weitergeht")
    }

    func testPreviewKeepsWordsThatOnlyStartLikeTheTitle() {
        XCTAssertEqual(ReadingPageListText.preview(text: "Probeseite und mehr", title: "Probe"), "Probeseite und mehr")
    }

    func testPreviewKeepsLinkTextAndSnakeCaseButDropsListAndQuoteMarkers() {
        let text = "> - _Hinweis_ zu snake_case und [Beispiel](https://example.org)"
        XCTAssertEqual(ReadingPageListText.preview(text: text, title: "Anders"), "Hinweis zu snake_case und Beispiel")
        XCTAssertEqual(ReadingPageListText.preview(text: "---\n* * *\n1. Erster Punkt", title: "Anders"), "Erster Punkt")
    }

    func testPreviewIsNilWhenOnlyTitleOrMarkupRemains() {
        XCTAssertNil(ReadingPageListText.preview(text: "# Probetitel\n\n[break]\n<Sprecher>", title: "Probetitel"))
        XCTAssertNil(ReadingPageListText.preview(text: "", title: "Probetitel"))
    }

    func testPreviewCleansBeforeTruncating() {
        let indented = String(repeating: " ", count: 600) + "Text nach viel Leerraum"
        XCTAssertEqual(ReadingPageListText.preview(text: indented, title: "Anders"), "Text nach viel Leerraum")
        let longLink = "[Beispiel](https://example.org/" + String(repeating: "a", count: 700) + ") und weiter"
        XCTAssertEqual(ReadingPageListText.preview(text: longLink, title: "Anders"), "Beispiel und weiter")
        let cut = "[Beispiel](https://example.org/" + String(repeating: "a", count: 5000) + ")"
        XCTAssertEqual(ReadingPageListText.preview(text: cut, title: "Anders"), "Beispiel")
        let long = String(repeating: "Wort ", count: 200)
        XCTAssertEqual(ReadingPageListText.preview(text: long, title: "Anders")?.count, ReadingPageListText.previewLimit)
    }

    func testPreviewScansAtMostTwoHundredLines() {
        let markup = Array(repeating: "[break]", count: 199).joined(separator: "\n")
        XCTAssertEqual(ReadingPageListText.preview(text: markup + "\nTreffer", title: "Anders"), "Treffer")
        XCTAssertNil(ReadingPageListText.preview(text: markup + "\n[break]\nZu spät", title: "Anders"))
    }

    func testPreviewKeepsGraphemeClustersWhole() {
        let family = "👨‍👩‍👧‍👦"
        let text = String(repeating: family, count: 400)
        let preview = ReadingPageListText.preview(text: text, title: "Anders")
        XCTAssertEqual(preview?.count, ReadingPageListText.previewLimit)
        XCTAssertEqual(preview, String(repeating: family, count: ReadingPageListText.previewLimit))
        XCTAssertEqual(ReadingPageListText.preview(text: "Cafe\u{301} am Morgen", title: "Anders"), "Café am Morgen")
    }

    func testReadingTimeUsesHoursForLongPages() {
        XCTAssertNil(ReadingPageListText.readingTime(characters: 0))
        XCTAssertEqual(ReadingPageListText.readingTime(characters: 500), "ca. 1\u{00A0}Min.")
        XCTAssertEqual(ReadingPageListText.readingTime(characters: 53_000), "ca. 59\u{00A0}Min.")
        XCTAssertEqual(ReadingPageListText.readingTime(characters: 54_000), "ca. 1\u{00A0}Std.")
        XCTAssertEqual(ReadingPageListText.readingTime(characters: 404_100), "ca. 7\u{00A0}Std. 29\u{00A0}Min.")
    }

    // Patrick 05.12.2026: Textfassungen von Bibliotheksbüchern gehören nicht in die Liste „Vorlesen“.
    func testBookPagesAreHiddenFromTheReadingList() throws {
        var single = LibraryBook(id: "book_a", title: "Probebuch", addedMs: 1)
        single.text = LibraryTextVersion(pageId: "page_a", origin: "document")
        var edited = LibraryBook(id: "book_b", title: "Zweites Probebuch", addedMs: 1)
        edited.editions = .array([.object(["id": .string("ed_1"), "text": .object(["page_id": .string("page_b")])]),
                                  .object(["id": .string("ed_2")])])
        let ids = ReadingPageBookFilter.bookPageIDs([single, edited])
        XCTAssertEqual(ids, ["page_a", "page_b"])
        let pages = try ["page_x", "page_a", "page_y", "page_b"].map { try ReadingPage(id: $0, title: "Seite") }
        XCTAssertEqual(ReadingPageBookFilter.listed(pages, hiding: ids).map(\.id), ["page_x", "page_y"])
        XCTAssertEqual(ReadingPageBookFilter.listed(pages, hiding: []).count, 4)
    }

    func testReadingBlocksSplitAtBlankLinesAndKeepLineBreaks() {
        XCTAssertEqual(ReadingPageReadingText.blocks("Erster Absatz\nzweite Zeile\n\n\n  Zweiter Absatz  \n \nDritter"),
                       ["Erster Absatz\nzweite Zeile", "Zweiter Absatz", "Dritter"])
        XCTAssertEqual(ReadingPageReadingText.blocks("a\r\n\r\nb"), ["a", "b"])
        XCTAssertTrue(ReadingPageReadingText.blocks(" \n\n ").isEmpty)
    }

    func testLongBlocksAreCutAtSentencesLinesOrHard() {
        let sentence = "Das ist ein Satz über Größe. "
        let long = String(repeating: sentence, count: 400)
        let blocks = ReadingPageReadingText.blocks(long, maxCharacters: 1_500)
        XCTAssertTrue(blocks.allSatisfy { $0.count <= 1_500 && $0.hasSuffix(".") })
        XCTAssertEqual(blocks.joined(separator: " "), long.trimmingCharacters(in: .whitespaces))
        XCTAssertEqual(ReadingPageReadingText.blocks(String(repeating: "x", count: 4_000), maxCharacters: 1_500).map(\.count),
                       [1_500, 1_500, 1_000])
        let lines = (1...500).map { "Zeile \($0) mit Text" }.joined(separator: "\n")
        let cut = ReadingPageReadingText.blocks(lines, maxCharacters: 1_500)
        XCTAssertTrue(cut.allSatisfy { $0.count <= 1_500 })
        XCTAssertEqual(cut.joined(separator: "\n"), lines)
    }

    /// Codex-Review #1134: gleich lange UTF-8-Änderung hinter dem Textkopf muss die Zusammenfassung erneuern.
    func testSummaryKeyChangesForSameByteLengthEditBehindTheHead() throws {
        let head = String(repeating: "a", count: 9_000)
        var page = try ReadingPage(id: "page_probe", title: "Probe")
        page.text = head + String(repeating: "b", count: 4_000)
        let before = ReadingPageSummary.Key(page)
        XCTAssertEqual(ReadingPageSummary(page: page).characters, 13_000)
        page.text = head + String(repeating: "😀", count: 1_000)
        XCTAssertEqual(page.text.utf8.count, 13_000, "gleicher UTF-8-Umfang")
        XCTAssertNotEqual(ReadingPageSummary.Key(page), before)
        XCTAssertEqual(ReadingPageSummary(page: page).characters, 10_000)
    }

    func testSummaryKeyIsStableForTheSameStoredBytes() throws {
        let json = Data(#"{"title":"Probe","state":{"text":"Guten Morgen"}}"#.utf8)
        let a = try ReadingPage(id: "page_probe", json: json), b = try ReadingPage(id: "page_probe", json: json)
        XCTAssertEqual(ReadingPageSummary.Key(a), ReadingPageSummary.Key(b))
    }
}
