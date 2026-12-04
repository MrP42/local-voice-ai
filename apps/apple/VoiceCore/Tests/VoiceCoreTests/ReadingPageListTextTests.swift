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
}
