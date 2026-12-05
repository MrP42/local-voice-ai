import XCTest
@testable import VoiceCore

final class BookTextTests: XCTestCase {
    func testZipUnsigned32BitSizesAreRejectedBeforeAllocating() throws {
        // One central entry and EOCD; no multi-GiB file or allocation needed.
        var bytes = [UInt8](repeating: 0, count: 69)
        func word(_ offset: Int, _ value: UInt32) {
            for i in 0..<4 { bytes[offset + i] = UInt8(truncatingIfNeeded: value >> (i * 8)) }
        }
        word(0, 0x02014b50)
        word(20, 0x80000000)
        word(24, 0x80000000)
        bytes[28] = 1 // name length
        bytes[46] = 120 // x
        word(47, 0x06054b50)
        bytes[57] = 1 // entry count
        var zip = try ZipArchive(data: Data(bytes))
        XCTAssertEqual(zip.entries["x"]?.size, Int64(1) << 31)
        XCTAssertEqual(zip.entries["x"]?.compressed, Int64(1) << 31)
        XCTAssertThrowsError(try zip.read("x"))
        word(63, 0x80000000) // directory offset outside this buffer
        XCTAssertThrowsError(try ZipArchive(data: Data(bytes)))
    }

    func testDescriptionDropsScriptsAndEntityGeneratedTags() {
        for raw in ["A<script>secret</script><STYLE>hidden</STYLE>B",
                    "A&lt;script&gt;secret&lt;/script&gt;&lt;style&gt;hidden&lt;/style&gt;B",
                    "A&amp;lt;script&amp;gt;secret&amp;lt;/script&amp;gt;B"] {
            XCTAssertEqual(BookText.descriptionText(raw), "A B")
        }
        XCTAssertEqual(BookText.descriptionText("A<b title='>'>B</b>C"), "A B C")
        XCTAssertEqual(BookText.descriptionText("A" + String(repeating: "<", count: 100000)), "A")
    }

    func testEpubDescriptionIsPlainText() throws {
        for raw in ["&lt;p&gt;A &amp;amp; B&lt;/p&gt;&lt;p&gt;&#xE4; &#169;&lt;/p&gt;",
                    "<![CDATA[<p>A &amp; B</p><p>ä &#169;</p>]]>",
                    "<p>A &amp; B</p><p>ä &#169;</p>"] {
            let book = try BookText.epub(try makeEpub(chapters: [chapterA], meta: "<dc:description>\(raw)</dc:description>"))
            XCTAssertEqual(book.description, "A & B ä ©")
        }
        XCTAssertNil(try BookText.epub(try makeEpub(chapters: [chapterA])).description)
    }

    private func makeEpub(chapters: [String], compress: Bool = true, manifest extra: String = "", meta extraMeta: String = "", files: [String: Data] = [:]) throws -> Data {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: dir) }
        func write(_ path: String, _ text: String) throws {
            let url = dir.appendingPathComponent(path)
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try text.write(to: url, atomically: true, encoding: .utf8)
        }
        try write("mimetype", "application/epub+zip")
        try write("META-INF/container.xml", """
        <?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
        <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>
        """)
        let items = chapters.indices.map { "<item id=\"c\($0)\" href=\"text/kap%20\($0).xhtml\" media-type=\"application/xhtml+xml\"/>" }.joined()
        let refs = chapters.indices.reversed().map { "<itemref idref=\"c\($0)\"/>" }.joined()
        try write("OEBPS/content.opf", """
        <?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" xmlns:dc="http://purl.org/dc/elements/1.1/">
        <metadata><dc:title>Die Verwandlung</dc:title><dc:creator>Franz Kafka</dc:creator><dc:language>de</dc:language>\(extraMeta)</metadata>
        <manifest>\(items)\(extra)</manifest><spine>\(refs)</spine></package>
        """)
        for (i, body) in chapters.enumerated() { try write("OEBPS/text/kap \(i).xhtml", body) }
        for (path, data) in files {
            let url = dir.appendingPathComponent(path)
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try data.write(to: url)
        }
        let out = dir.appendingPathComponent("book.epub")
        let p = Process()
        p.executableURL = URL(fileURLWithPath: "/usr/bin/zip")
        p.currentDirectoryURL = dir
        p.arguments = ["-q", "-X", compress ? "-9" : "-0", "-r", out.path, "mimetype", "META-INF", "OEBPS"]
        try p.run(); p.waitUntilExit()
        XCTAssertEqual(p.terminationStatus, 0)
        return try Data(contentsOf: out)
    }

    private let chapterA = """
    <?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml"><head><title>x</title><style>p{}</style></head>
    <body><h1>Erstes Kapitel</h1><p>Als Gregor Samsa eines Morgens&nbsp;aus unruhigen Träumen erwachte,</p>
    <p>fand er sich <em>verwandelt</em>.<br/>Neue Zeile</p></body></html>
    """
    private let chapterB = """
    <?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml"><body><div><p>Zweites &mdash; Ende</p></div></body></html>
    """

    func testEpubReadsSpineInOrderWithMetadata() throws {
        for compress in [true, false] {
            let book = try BookText.epub(try makeEpub(chapters: [chapterA, chapterB], compress: compress))
            XCTAssertEqual(book.title, "Die Verwandlung")
            XCTAssertEqual(book.authors, ["Franz Kafka"])
            XCTAssertEqual(book.language, "de")
            // Die Spine im Test ist umgekehrt: Kapitel B zuerst.
            XCTAssertEqual(book.text, "Zweites — Ende\n\n# Erstes Kapitel\n\nAls Gregor Samsa eines Morgens aus unruhigen Träumen erwachte,\n\nfand er sich verwandelt. Neue Zeile")
            let paragraphs = LibraryText.paragraphs(book.text)
            XCTAssertEqual(paragraphs.filter(\.heading).map(\.text), ["Erstes Kapitel"])
        }
    }

    func testEpubCoverIsFoundLikeOnTheDesktop() throws {
        let png = Data([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3])
        // EPUB 3: properties="cover-image"
        var book = try BookText.epub(try makeEpub(chapters: [chapterA], compress: false,
            manifest: #"<item id="bild" href="images/titel%20bild.png" media-type="image/png" properties="cover-image"/>"#,
            files: ["OEBPS/images/titel bild.png": png]))
        XCTAssertEqual(book.cover, png)
        // EPUB 2: <meta name="cover" content="id">
        book = try BookText.epub(try makeEpub(chapters: [chapterA], compress: false,
            manifest: #"<item id="x1" href="./bilder/../bilder/front.jpg" media-type="image/jpeg"/>"#, meta: #"<meta name="cover" content="x1"/>"#,
            files: ["OEBPS/bilder/front.jpg": png]))
        XCTAssertEqual(book.cover, png)
        // Nur ein Bild mit „cover“ im Namen
        book = try BookText.epub(try makeEpub(chapters: [chapterA], compress: false,
            manifest: #"<item id="i9" href="Cover.jpeg" media-type="image/jpeg"/>"#, files: ["OEBPS/Cover.jpeg": png]))
        XCTAssertEqual(book.cover, png)
        // Fehlende Datei: Buch bleibt lesbar, ohne Cover
        book = try BookText.epub(try makeEpub(chapters: [chapterA], compress: false,
            manifest: #"<item id="c" href="weg.png" media-type="image/png" properties="cover-image"/>"#))
        XCTAssertNil(book.cover)
        XCTAssertFalse(book.text.isEmpty)
        // Kein Bild: kein Cover
        XCTAssertNil(try BookText.epub(try makeEpub(chapters: [chapterA], compress: false)).cover)
    }

    func testBrokenChapterFallsBackToTagStripping() {
        let text = XHTMLText.paragraphs(Data("<html><body><p>Eins<p>Zwei &amp; drei</p><script>x()</script></body>".utf8))
        XCTAssertTrue(text.contains("Eins"))
        XCTAssertFalse(text.contains("x()"))
    }

    func testRejectsNonZipAndEmptyText() {
        XCTAssertThrowsError(try ZipArchive(data: Data("kein zip".utf8)))
        XCTAssertThrowsError(try BookText.plain(Data("  \n ".utf8)))
        XCTAssertEqual(try BookText.plain(Data("a\r\nb".utf8)), "a\nb")
    }

    func testPathNormalization() {
        XCTAssertEqual(BookText.normalize("OEBPS/text/../img/./a.png"), "OEBPS/img/a.png")
    }
}

final class BookTextEntityTests: XCTestCase {
    func testHtmlEntitiesAndUnclosedVoidTagsKeepTheChapter() {
        let html = "<html><body><h2>K&auml;fer</h2><p>Gro&szlig;e &bdquo;Rede&ldquo;<br>neu &amp; alt &#8211; &copy; &unbekannt;</p></body></html>"
        XCTAssertEqual(XHTMLText.paragraphs(Data(html.utf8)), "# Käfer\n\nGroße „Rede“ neu & alt – ©")
    }

    func testFallbackDecodesEntitiesAndKeepsHeadings() {
        let broken = "<html><body><h1>Titel</h1><p>A &amp; B &#x2014; C<p>Zwei</body>"
        XCTAssertEqual(XHTMLText.paragraphs(Data(broken.utf8)), "# Titel\n\nA & B — C\n\nZwei")
    }
}

final class LibraryHeardTests: XCTestCase {
    func testMarkHeardCountsLongParagraphAndFinishes() {
        let rec = ProgressRecord(offset: 0, length: 10_000, updated: 1)
        let out = LibraryProgress.markHeard(rec, from: 0, to: 9_900)
        XCTAssertEqual(out.heard, [[0, 9_900]])
        XCTAssertEqual(out.finished, true)
    }
}
