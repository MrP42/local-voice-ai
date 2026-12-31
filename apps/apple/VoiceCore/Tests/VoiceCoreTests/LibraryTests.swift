import XCTest
@testable import VoiceCore

final class LibraryTests: XCTestCase {
    private func progressContractFixture() throws -> [String: Any] {
        let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent()
        let data = try Data(contentsOf: root.appendingPathComponent("local-voice/scripts/fixtures/progress-sync-contract.json"))
        return try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
    }

    private func contractRecord(_ value: Any) throws -> ProgressRecord {
        try JSONDecoder().decode(ProgressRecord.self, from: JSONSerialization.data(withJSONObject: value))
    }

    private func matchesProgressContract(_ record: ProgressRecord, _ c: [String: Any]) throws -> Bool {
        let out = try JSONSerialization.jsonObject(with: JSONEncoder().encode(record)) as! [String: Any]
        func matches(_ record: [String: Any], _ fields: [String: Any]) -> Bool {
            fields.allSatisfy { key, value in
                (record[key] as? NSObject ?? NSNull()) == (value as! NSObject)
            }
        }
        guard matches(out, c["expected"] as! [String: Any]) else { return false }
        if var history = c["history"] as? [String: Any] {
            let coordinate = history.removeValue(forKey: "coordinate") as! String
            let saved = (out["coordinate_history"] as? [String: [String: Any]])?[coordinate] ?? [:]
            return matches(saved, history)
        }
        return true
    }

    func testSharedProgressContract() throws {
        let fixture = try progressContractFixture()
        XCTAssertEqual(fixture["schema"] as? Int, 1)
        for c in fixture["keys"] as! [[String: Any]] {
            let expected = c["key"] as! String
            var key = expected
            switch c["kind"] as! String {
            case "text": key = LibraryProgress.textKey(pageId: c["page"] as! String, tab: c["tab"] as! String)
            case "audio": key = LibraryProgress.audioKey(bookId: c["book"] as! String)
            case "edition_audio":
                key = BookEdition(id: c["edition"] as! String, lang: "en", title: "Synthetic",
                                  audioKey: c["audio_key"] as! String).audioKey
            case "reading": key = "reading:\(c["book"] as! String)"
            default: break // Bookmark-Verbrauch am iPhone ist ein eigenes Paket.
            }
            XCTAssertEqual(key, expected, c["id"] as! String)
            let objectId = c["collection"] as! String == "bookmark"
                ? LibrarySyncFormat.bookmarkObjectId : LibrarySyncFormat.progressObjectId
            XCTAssertEqual(objectId(key), c["object_id"] as! String)
            XCTAssertNotEqual(objectId("progress." + key), c["object_id"] as! String, "Gegenprobe: lokaler Präfix")
        }
        for c in fixture["merges"] as! [[String: Any]] where c["pending"] == nil {
            let a = try contractRecord(c["a"]!), b = try contractRecord(c["b"]!)
            let merged = LibraryProgress.merge(a, b)
            XCTAssertTrue(try matchesProgressContract(merged, c), c["id"] as! String)
            XCTAssertTrue(try matchesProgressContract(LibraryProgress.merge(b, a), c), c["id"] as! String)
            XCTAssertTrue(try matchesProgressContract(LibraryProgress.merge(merged, a), c), c["id"] as! String)
            let replacementPasses = try matchesProgressContract(a, c) && matchesProgressContract(b, c)
            XCTAssertFalse(replacementPasses, "Gegenprobe: Ersatzschreiben")
        }
        let c = fixture["coordinates"] as! [String: Any]
        let raw = c["raw"] as! String, normalized = c["normalized"] as! String
        XCTAssertEqual(raw.utf16.count, c["raw_utf16"] as! Int)
        XCTAssertEqual(normalized.utf16.count, c["normalized_utf16"] as! Int)
        XCTAssertEqual(LiveTranslation.hashInput(raw), normalized)
        XCTAssertNotEqual(raw.utf8.count, raw.utf16.count, "Gegenprobe: UTF-8-Bytes")
        XCTAssertNotEqual(raw.utf16.count, normalized.utf16.count)
    }

    func testSharedProgressContractB2f() throws {
        let cases = try progressContractFixture()["merges"] as! [[String: Any]]
        try XCTSkipIf(cases.contains { $0["pending"] != nil }, "B2f: Gleichstand und Herkunft noch nicht implementiert")
        for c in cases where c["pending"] != nil {
            let a = try contractRecord(c["a"]!), b = try contractRecord(c["b"]!)
            XCTAssertTrue(try matchesProgressContract(LibraryProgress.merge(a, b), c))
            XCTAssertTrue(try matchesProgressContract(LibraryProgress.merge(b, a), c))
        }
    }

    func testSharedProgressContractHistory() throws {
        let fixture = try progressContractFixture()
        let h = fixture["history"] as! [String: String]
        let c = try XCTUnwrap((fixture["merges"] as! [[String: Any]]).first { $0["id"] as? String == h["merge_case"] })
        let book = h["book"]!, key = h["key"]!
        let a = SyncedReadingHistory(book: book, records: [key: try contractRecord(c["a"]!)])
        let b = SyncedReadingHistory(book: book, records: [key: try contractRecord(c["b"]!)])
        XCTAssertEqual(h["collection"], LibrarySyncFormat.collectionReadingHistory)
        XCTAssertEqual(h["object_id"], book)
        for merged in [a.merging(b), b.merging(a)] {
            XCTAssertEqual(merged.book, book)
            XCTAssertTrue(try matchesProgressContract(try XCTUnwrap(merged.records[key]), c))
        }
        XCTAssertFalse(try matchesProgressContract(try XCTUnwrap(b.records[key]), c), "Gegenprobe: Ersatzhistorie")
    }

    func testSharedProgressContractPendingKeys() throws {
        let cases = try progressContractFixture()["pending_keys"] as! [[String: Any]]
        try XCTSkipIf(!cases.isEmpty, "B2d/B2e: dokumentarische Schlüsselproben beim Scharfschalten an produktive Aufrufe anbinden")
        for c in cases { XCTAssertEqual(c["current"] as! String, c["expected"] as! String) }
    }

    func testMergeRetainsLegacyFrontierAcrossRewind() {
        // Edition, Kurzbuch und Live benutzen getrennte Schlüssel, aber dieselbe Merge-Regel.
        for edition in ["de", "en", "kurzbuch", "live"] {
            let old = ProgressRecord(offset: 800, length: 1000, updated: 1, sourceEdition: edition)
            let rewind = ProgressRecord(offset: 20, length: 1000, updated: 2, sourceEdition: edition)
            XCTAssertEqual(LibraryProgress.reach(LibraryProgress.merge(old, rewind)), 800)
        }
    }

    func testEditionAndLiveCoordinateRoundTripKeepsEvidence() throws {
        let original = ProgressRecord(offset: 800, length: 1000, heard: [[0, 600]], read: [[600, 800]],
                                      updated: 1, frontier: 800, sourceEdition: "de", sourceHash: "de-hash")
        let english = ProgressRecord(offset: 30, length: 900, heard: [[0, 30]], updated: 2,
                                     frontier: 30, sourceEdition: "en", sourceHash: "en-hash")
        let switched = LibraryProgress.merge(original, english)
        XCTAssertEqual(switched.heard, english.heard, "Koordinaten nicht vermischen")
        let restored = try XCTUnwrap(LibraryProgress.historical(switched, hash: "de-hash"))
        XCTAssertEqual(restored.read, original.read)
        XCTAssertEqual(restored.frontier, 800)
        let resumed = PositionMigration.saving(switched, to: 40, hash: "de-hash", edition: "de", map: nil, length: 1000, now: 3)
        XCTAssertEqual(resumed.read, original.read)
        XCTAssertEqual(resumed.frontier, 800)
        XCTAssertEqual(LibraryProgress.historical(resumed, hash: "en-hash")?.heard, english.heard)
    }

    func testReadingLogUnionAndUnknownFieldsSurviveRoundTrip() throws {
        let a = Data(#"{"offset":0,"reading_log":[{"device":"a","start_ms":1,"end_ms":30001,"edition":"de","medium":"text","from":0,"to":10,"unit":"chars","future":true}],"future_record":{"x":1}}"#.utf8)
        let b = Data(#"{"offset":0,"updated":2,"reading_log":[{"device":"a","start_ms":1,"end_ms":40001,"edition":"de","medium":"text","from":0,"to":8,"unit":"chars"},{"device":"b","start_ms":1,"end_ms":30001,"edition":"en","medium":"live","from":0,"to":5,"unit":"chars"}]}"#.utf8)
        let merged = LibraryProgress.merge(try JSONDecoder().decode(ProgressRecord.self, from: a),
                                           try JSONDecoder().decode(ProgressRecord.self, from: b))
        let back = try JSONSerialization.jsonObject(with: JSONEncoder().encode(merged)) as! [String: Any]
        let log = back["reading_log"] as! [[String: Any]]
        XCTAssertEqual(log.count, 2)
        XCTAssertEqual(log[0]["end_ms"] as? Double, 40001)
        XCTAssertEqual(log[0]["to"] as? Double, 10)
        XCTAssertEqual(log[0]["future"] as? Bool, true)
        XCTAssertNotNil(back["future_record"])
        XCTAssertEqual(LibraryProgress.merge(merged, merged), merged)
    }

    func testReadingSessionThresholdAndCheckpointIdentity() {
        var session = ReadingSession(startMs: 1000, edition: "de", medium: .text, from: 5, unit: .chars, device: "test", uptime: 100)
        XCTAssertNil(session.checkpoint(endMs: 999999, to: 9, uptime: 129.999))
        let first = session.checkpoint(endMs: 500, to: 10, uptime: 130)
        let second = session.checkpoint(endMs: 41000, to: 8, uptime: 140)
        XCTAssertNotNil(first, "Zurückgestellte Wanduhr unterdrückt keine Sitzung")
        XCTAssertEqual(first?.startMs, second?.startMs)
        XCTAssertEqual(second?.to, 10)
        XCTAssertEqual(second?.endMs, 41000)
    }

    func testSharedReadingLogBudgetFixture() throws {
        let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent()
        let data = try Data(contentsOf: root.appendingPathComponent("local-voice/scripts/fixtures/reading-log-budget.json"))
        let fixture = try JSONSerialization.jsonObject(with: data) as! [String: Any]
        for c in fixture["cases"] as! [[String: Any]] {
            let entries: [ReadingLogEntry] = try (1...4).map { start in
                var entry = fixture["entry"] as! [String: Any]
                entry["start_ms"] = start
                entry["future"] = String(repeating: c["padding"] as! String, count: c["repeat"] as! Int)
                return try JSONDecoder().decode(ReadingLogEntry.self, from: JSONSerialization.data(withJSONObject: entry))
            }
            let out = ReadingLogEntry.union(entries + entries)
            XCTAssertEqual(out.map { Int($0.startMs) }, c["retained"] as! [Int])
            XCTAssertEqual(ReadingLogEntry.union(out + entries), out)
        }
    }

    func testReadingLogBoundedUnion() throws {
        let entries = (0..<1000).map { i in
            ReadingLogEntry(startMs: Double(i), endMs: Double(i + 30000), edition: "de", medium: .text,
                            from: 0, to: Double(i), unit: .chars, device: "synthetic")
        }
        let bounded = ReadingLogEntry.union(entries)
        XCTAssertEqual(bounded.count, 256)
        XCTAssertEqual(bounded.first?.startMs, 744)
        XCTAssertEqual(ReadingLogEntry.union(bounded + entries), bounded)
        var large = entries
        for i in large.indices { large[i].extra["future"] = .string(String(repeating: "ä", count: 1000)) }
        XCTAssertLessThanOrEqual(try JSONEncoder().encode(ReadingLogEntry.union(large)).count, 120 * 1024)
    }

    func testLegacyClientDropsHistoryWithoutLoweringKnownProgress() {
        let old = ProgressRecord(offset: 500, length: 1000, heard: [[0, 300]], read: [[300, 500]],
                                 updated: 1, frontier: 500, sourceHash: "h")
        let legacy = ProgressRecord(offset: 10, length: 1000, updated: 2, frontier: 10, sourceHash: "h")
        let merged = LibraryProgress.merge(old, legacy)
        XCTAssertEqual(merged.frontier, 500)
        XCTAssertEqual(merged.heard, old.heard)
        XCTAssertEqual(merged.read, old.read)
    }

    func testHistoricalHashDoesNotHideNewerRawProgress() throws {
        let map = try XCTUnwrap(TextOffsetMap(raw: String(repeating: "a", count: 1000)))
        let historical = ProgressRecord(offset: 100, length: 1000, heard: [[0, 100]], updated: 1,
                                        frontier: 100, sourceHash: "h")
        let raw = ProgressRecord(offset: 500, length: 1000, heard: [[0, 400]], read: [[400, 500]],
                                 updated: 2, frontier: 500)
        let stored = LibraryProgress.merge(raw, historical)
        let current = try XCTUnwrap(PositionMigration.coordinates(of: stored, hash: "h", map: map, length: 1000))
        XCTAssertEqual(current.frontier, 500)
        XCTAssertEqual(current.offset, 500)
        XCTAssertEqual(current.read, [[400, 500]])
        let saved = PositionMigration.saving(stored, to: 20, hash: "h", edition: "de", map: map, length: 1000, jumped: true, now: 3)
        XCTAssertEqual(saved.frontier, 500)
        XCTAssertEqual(saved.heard, [[0, 400]])
        XCTAssertEqual(saved.read, [[400, 500]])
    }

    func testDecodesDesktopBookJson() throws {
        let json = """
        {"id":"book_1730","title":"Die Verwandlung","subtitle":null,"authors":["Franz Kafka"],"language":"de",
         "isbn":null,"publisher":null,"publish_date":"1915","pages":null,"description":null,"metadata_source":"manual",
         "cover_source":"epub","text":{"page_id":"p_1","origin":"document","source_name":"kafka.epub"},
         "audio":{"file":"teil_001.mp3","duration_ms":1000,"narrator":null,"transcript_job":null,
           "tracks":[{"file":"teil_001.mp3","title":"Teil 1","duration_ms":1000,"transcript_job":null},
                     {"file":"teil_002.mp3","title":"Teil 2","duration_ms":2000,"transcript_job":null}],
           "sync":[{"chars":10,"ms":500}]},
         "added_ms":1730000000000,"finished":false,"cover_path":"/abs/cover.jpg","audio_path":null,"audio_paths":[]}
        """
        let book = try JSONDecoder().decode(LibraryBook.self, from: Data(json.utf8))
        XCTAssertEqual(book.authors, ["Franz Kafka"])
        XCTAssertEqual(book.text?.pageId, "p_1")
        XCTAssertEqual(book.audio?.allTracks.count, 2)
        XCTAssertEqual(book.audio?.totalDurationMs, 3000)
        XCTAssertEqual(book.audio?.sync, [LibrarySyncPoint(chars: 10, ms: 500)])
        // Rundreise behält die Schlüssel des Desktops.
        let back = try JSONSerialization.jsonObject(with: JSONEncoder().encode(book)) as! [String: Any]
        XCTAssertNotNil(back["added_ms"]); XCTAssertNotNil(back["cover_source"])
    }

    func testLegacyAudioWithoutTracksHasOnePart() throws {
        let audio = try JSONDecoder().decode(LibraryAudioVersion.self, from: Data(#"{"file":"buch.m4b","duration_ms":42}"#.utf8))
        XCTAssertEqual(audio.allTracks, [LibraryAudioTrack(file: "buch.m4b", title: "buch", durationMs: 42)])
    }

    func testMergeRanges() {
        XCTAssertEqual(LibraryProgress.mergeRanges([[5, 8], [0, 3], [3, 4], [7, 10], [2, 2], [.nan, 4]]), [[0, 4], [5, 10]])
    }

    func testMergeKeepsNewerPositionAndUnionsRanges() {
        let pc = ProgressRecord(offset: 900, anchor: "PC", length: 1000, heard: [[0, 500]], updated: 200, unit: .ms)
        let phone = ProgressRecord(offset: 300, length: 0, heard: [[600, 700]], read: [[0, 50]], updated: 100, finished: true)
        let merged = LibraryProgress.merge(phone, pc)
        XCTAssertEqual(merged.offset, 900)
        XCTAssertEqual(merged.anchor, "PC")
        XCTAssertEqual(merged.heard, [[0, 500], [600, 700]])
        XCTAssertEqual(merged.read, [[0, 50]])
        XCTAssertEqual(merged.length, 1000)
        XCTAssertEqual(merged.finished, true)
        XCTAssertEqual(LibraryProgress.merge(pc, phone), merged, "Reihenfolge darf das Ergebnis nicht ändern")
    }

    func testMergeTakesAnchorFromOlderWhenNewerHasNone() {
        let older = ProgressRecord(offset: 1, anchor: "alt", length: 10, updated: 1, unit: .chars)
        let newer = ProgressRecord(offset: 2, length: 10, updated: 2)
        let merged = LibraryProgress.merge(older, newer)
        XCTAssertEqual(merged.anchor, "alt"); XCTAssertEqual(merged.unit, .chars); XCTAssertEqual(merged.offset, 2)
    }

    func testRecordPositionCountsSmallStepsOnly() {
        var rec = LibraryProgress.recordPosition(nil, to: 60_000, length: 1_000_000, unit: .ms, now: 1)
        XCTAssertEqual(rec.heard, [[0, 60_000]])
        rec = LibraryProgress.recordPosition(rec, to: 500_000, length: 0, unit: .ms, now: 2)
        XCTAssertEqual(rec.heard, [[0, 60_000]], "großer Sprung zählt nicht als gehört")
        XCTAssertEqual(rec.offset, 500_000); XCTAssertEqual(rec.length, 1_000_000)
    }

    func testAlmostEverythingHeardIsFinished() {
        let rec = LibraryProgress.recordPosition(ProgressRecord(offset: 0, length: 1000, heard: [[0, 0]], updated: 0),
                                                 to: 990, length: 1000, now: 1)
        XCTAssertEqual(rec.finished, true)
        XCTAssertEqual(LibraryProgress.fraction(rec), 1)
    }

    func testDecodesDesktopProgressText() throws {
        let raw = #"{"offset":12,"length":100,"heard":[[0,12]],"read":[],"updated":5,"unit":"chars"}"#
        let rec = try JSONDecoder().decode(ProgressRecord.self, from: Data(raw.utf8))
        XCTAssertEqual(LibraryProgress.fraction(rec), 0.12, accuracy: 1e-9)
    }

    func testParagraphsUseUtf16OffsetsLikeJavaScript() {
        // "ü" und das Emoji: 1 bzw. 2 UTF-16-Einheiten.
        let text = "# Kapitel\n\nÜber 😀 alles\n\n\nEnde"
        let ps = LibraryText.paragraphs(text)
        XCTAssertEqual(ps.map(\.text), ["Kapitel", "Über 😀 alles", "Ende"])
        XCTAssertEqual(ps.map(\.heading), [true, false, false])
        XCTAssertEqual(ps.map(\.start), [0, 11, 27])
        XCTAssertEqual(LibraryText.paragraphIndex(ps, at: 12), 1)
        XCTAssertEqual(LibraryText.paragraphIndex(ps, at: 26), 1)
    }

    func testFollowMapInterpolatesBothWays() {
        let map = FollowMap(sync: [LibrarySyncPoint(chars: 100, ms: 10_000), LibrarySyncPoint(chars: 50, ms: 20_000)],
                            textLength: 200, totalMs: 30_000)
        XCTAssertFalse(map.approximate)
        XCTAssertEqual(map.ms(atChars: 50), 20_000, "nicht monotone Zeit wird angehoben, nicht gesprungen")
        XCTAssertEqual(map.ms(atChars: 150), 25_000)
        XCTAssertEqual(map.chars(atMs: 25_000), 150)
        XCTAssertEqual(map.chars(atMs: 99_000), 200)
        XCTAssertTrue(FollowMap(sync: [], textLength: 10, totalMs: 10).approximate)
    }

    func testTrackPositionAcrossParts() {
        let tracks = [LibraryAudioTrack(file: "a", title: "a", durationMs: 1000), LibraryAudioTrack(file: "b", title: "b", durationMs: 2000)]
        XCTAssertEqual(LibraryTracks.position(of: 1500, in: tracks), TrackPosition(index: 1, offsetMs: 500))
        XCTAssertEqual(LibraryTracks.position(of: 9999, in: tracks), TrackPosition(index: 1, offsetMs: 2000))
        XCTAssertEqual(LibraryTracks.total(TrackPosition(index: 1, offsetMs: 500), in: tracks), 1500)
    }

    func testSentencesCoverParagraphWithoutEdges() {
        let text = "Es war spät. Dr. Meier ging z. B. nach Hause!  War das klug? Niemand wusste es."
        let parts = LibraryText.sentences(text).map { (text as NSString).substring(with: $0) }
        XCTAssertEqual(parts, ["Es war spät.", "Dr. Meier ging z. B. nach Hause!", "War das klug?", "Niemand wusste es."])
        let long = "Er traf gestern Abend Prof. Dr. Müller im Café. Dann ging er."
        XCTAssertEqual(LibraryText.sentences(long).count, 2)
        XCTAssertEqual(LibraryText.sentences(""), [])
        XCTAssertEqual(LibraryText.sentences("Überschrift ohne Punkt").count, 1)
    }

    func testSentenceIndexFindsSavedPosition() {
        let ranges = LibraryText.sentences("Erster Satz hier. Zweiter Satz hier. Dritter Satz hier.")
        XCTAssertEqual(LibraryText.sentenceIndex(ranges, at: 0), 0)
        XCTAssertEqual(LibraryText.sentenceIndex(ranges, at: ranges[1].location), 1)
        XCTAssertEqual(LibraryText.sentenceIndex(ranges, at: ranges[2].location + 3), 2)
        XCTAssertEqual(LibraryText.sentenceIndex([], at: 5), 0)
    }

    func testHeadingTextStartSkipsMarker() {
        let p = LibraryText.paragraphs("# Titel\n\nText")
        XCTAssertEqual(p[0].textStart, 2)
        XCTAssertEqual(p[1].textStart, p[1].start)
    }

    func testFavoritesComeFirstAndKeepOrder() {
        var books = ["a", "b", "c", "d"].map { LibraryBook(id: $0, title: $0, addedMs: 1) }
        books[1].favorite = true
        books[3].favorite = true
        XCTAssertEqual(LibraryText.favoritesFirst(books).map(\.id), ["b", "d", "a", "c"])
    }

    func testSortRecentlyAddedNewestFirstFavoritesBeforeAndLegacyLast() {
        var books = [
            LibraryBook(id: "a", title: "Effi Briest", authors: ["Theodor Fontane"], addedMs: 2),
            LibraryBook(id: "b", title: "Der Schimmelreiter", authors: ["Theodor Storm"], addedMs: 1),
            LibraryBook(id: "c", title: "Die Verwandlung", authors: ["Franz Kafka"], addedMs: 3),
            LibraryBook(id: "z", title: "Zauberberg", addedMs: 0),
            LibraryBook(id: "y", title: "Ärger", addedMs: 0),
        ]
        XCTAssertEqual(LibraryText.sorted(books, by: .added).map(\.id), ["c", "a", "b", "y", "z"],
                       "neueste zuerst, Altbestand ohne Datum am Ende nach Titel (Ä wie A)")
        books[1].favorite = true
        XCTAssertEqual(LibraryText.sorted(books, by: .added).map(\.id), ["b", "c", "a", "y", "z"])
    }

    func testSortRecentTitleAuthorMatchDesktop() {
        let books = [
            LibraryBook(id: "a", title: "Effi Briest", authors: ["Theodor Fontane"], addedMs: 2),
            LibraryBook(id: "b", title: "Der Schimmelreiter", authors: ["Storm, Theodor"], addedMs: 1),
            LibraryBook(id: "c", title: "Die Verwandlung", authors: ["Franz Kafka"], addedMs: 3),
        ]
        let used: [String: Double] = ["b": 50]
        XCTAssertEqual(LibraryText.sorted(books, by: .recent) { used[$0.id] ?? 0 }.map(\.id), ["b", "c", "a"],
                       "zuletzt benutzt, sonst Importdatum")
        XCTAssertEqual(LibraryText.sorted(books, by: .title).map(\.id), ["b", "c", "a"])
        XCTAssertEqual(LibraryText.sorted(books, by: .author).map(\.id), ["a", "c", "b"], "Fontane, Kafka, Storm")
    }

    func testStoredSortFallsBackToRecent() {
        XCTAssertEqual(LibrarySort.stored("added"), .added)
        XCTAssertEqual(LibrarySort.stored("unbekannt"), .recent)
        XCTAssertEqual(LibrarySort.allCases.map(\.rawValue), ["recent", "added", "title", "author"], "wie Desktop")
    }

    func testResumeEstimates() {
        XCTAssertEqual(LibraryText.listenMilliseconds(chars: 900), 60_000)
        XCTAssertEqual(LibraryText.listenMilliseconds(chars: -5), 0)
    }

    func testSentencePartsKeepEveryWord() {
        let sentence = "Dr. Meier ging wie immer zuerst zum Hafen, dann in die Stadt, wo ihn niemand erwartete und auch sonst keiner nach ihm fragte."
        let parts = LibraryText.sentenceParts(sentence, maxChars: 50)
        XCTAssertGreaterThan(parts.count, 1)
        XCTAssertEqual(parts.joined(separator: " "), sentence)
        XCTAssertTrue(parts.allSatisfy { $0.count <= 50 })
        XCTAssertEqual(LibraryText.sentenceParts("Kurz  und\ngut.", maxChars: 50), ["Kurz und gut."])
        XCTAssertEqual(LibraryText.sentenceParts("", maxChars: 50), [])
        let long = LibraryText.sentenceParts("Donaudampfschifffahrtsgesellschaft ja", maxChars: 10)
        XCTAssertTrue(long.allSatisfy { $0.count <= 10 }, "überlange Wörter werden geteilt")
        XCTAssertEqual(long.joined().replacingOccurrences(of: " ", with: ""), "Donaudampfschifffahrtsgesellschaftja")
        XCTAssertTrue(LibraryText.sentenceParts(String(repeating: "字", count: 30), maxChars: 8).allSatisfy { $0.count <= 8 }, "Schrift ohne Leerzeichen")
    }

    func testDashesInsideWordsAreBreakPoints() {
        for dash in ["—", "–"] {
            let word = "eins\(dash)zwei\(dash)drei"
            let parts = LibraryText.sentenceParts("Heute \(word) morgen", maxChars: 10)
            XCTAssertEqual(parts.joined().replacingOccurrences(of: " ", with: ""), "Heute" + word + "morgen", "kein Zeichen geht verloren")
            XCTAssertTrue(parts.contains { $0.hasSuffix(dash) }, "getrennt wird nach dem Strich, nicht mitten im Wort: \(parts)")
            XCTAssertTrue(parts.allSatisfy { !$0.contains("ein ") && $0.count <= 10 })
        }
        // Passt alles, bleibt das Wort samt Strich zusammen, ohne Leerzeichen.
        XCTAssertEqual(LibraryText.sentenceParts("eins—zwei", maxChars: 50), ["eins—zwei"])
    }

    func testPartsFollowMeasuredFit() {
        // Breite Zeichen zählen doppelt: Die Grenze kommt aus der Messung, nicht aus der Zeichenzahl.
        let fits: (String) -> Bool = { text in text.reduce(0) { $0 + ($1 == "W" || $1 == "字" ? 2 : 1) } <= 10 }
        for sentence in ["WWWWWWWWWWWW", String(repeating: "字", count: 12), "Wald Wiese WWW Weg"] {
            XCTAssertTrue(LibraryText.sentenceParts(sentence, fits: fits).allSatisfy(fits), sentence)
        }
    }

    func testSentencePartFollowsSpokenTime() {
        let parts = ["aaaa", "bbbb", "cc"]
        XCTAssertEqual(LibraryText.sentencePartIndex(parts, elapsed: 0, total: 10), 0)
        XCTAssertEqual(LibraryText.sentencePartIndex(parts, elapsed: 5, total: 10), 1)
        XCTAssertEqual(LibraryText.sentencePartIndex(parts, elapsed: 9, total: 10), 2)
        XCTAssertEqual(LibraryText.sentencePartIndex(parts, elapsed: 99, total: 10), 2, "Ton langsamer als geschätzt: bleibt am letzten Teil")
        XCTAssertEqual(LibraryText.sentencePartIndex(parts, elapsed: 5, total: 0), 0)
    }
}
