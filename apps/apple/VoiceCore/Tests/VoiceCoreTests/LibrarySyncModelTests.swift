import XCTest
@testable import VoiceCore
import CryptoKit

final class LibrarySyncModelTests: XCTestCase {
    func testOversizedHistoryStaysDirtyAndNextObjectCanPush() throws {
        var ledger = SyncLedger()
        let collection = LibrarySyncFormat.collectionReadingHistory
        let record = try JSONDecoder().decode(ProgressRecord.self, from: Data(#"{"offset":1,"updated":1,"future":"PADDING"}"#.replacingOccurrences(of: "PADDING", with: String(repeating: "x", count: 140 * 1024)).utf8))
        let a = SyncedReadingHistory(book: "book_large", records: ["text:page_a": record])
        let b = SyncedReadingHistory(book: "book_large", records: ["text:page_b": record])
        XCTAssertLessThan(try JSONEncoder().encode(a).count, LibrarySyncFormat.maxPlaintext)
        XCTAssertLessThan(try JSONEncoder().encode(b).count, LibrarySyncFormat.maxPlaintext)
        let union = a.merging(b)
        let value = try JSONEncoder().encode(union)
        let hash = LibrarySyncFormat.canonicalHash(value)
        ledger[collection, "book_large"] = .init(revision: 3, hash: "old", deleted: false)
        let sizes = [("book_large", value.count), ("book_next", 100)]
        let ready = sizes.filter { !ledger.holdOversizedReadingHistory($0.0, hash: hash, bytes: $0.1) }
        XCTAssertEqual(ready.map { $0.0 }, ["book_next"])
        XCTAssertEqual(ledger.dead[SyncLedger.key(collection, "book_large")], hash)
        XCTAssertEqual(ledger[collection, "book_large"]?.hash, "old")
        XCTAssertEqual(ledger[collection, "book_large"]?.revision, 3)
        XCTAssertEqual(try JSONDecoder().decode(SyncedReadingHistory.self, from: value), union)
        // Gegenprobe: an der Grenze bleibt das Objekt sendbar.
        XCTAssertFalse(ledger.holdOversizedReadingHistory("book_boundary", hash: hash, bytes: LibrarySyncFormat.maxPlaintext))
    }

    func testUpgradeDiscardsUnreadHistoryRevisionBeforeOwnEchoAndMerges() throws {
        let old = Data(#"{"cursor":99,"entries":{"reading_history/book_test":{"revision":3,"hash":"old","deleted":false},"book/book_test":{"revision":2,"hash":"book","deleted":false}}}"#.utf8)
        var ledger = try JSONDecoder().decode(SyncLedger.self, from: old)
        let localRecord = try JSONDecoder().decode(ProgressRecord.self, from: Data(#"{"offset":1,"length":100,"updated":2,"reading_log":[{"device":"local","start_ms":2,"end_ms":31002,"edition":"ed_test","medium":"text","from":0,"to":1,"unit":"chars"}]}"#.utf8))
        let hubRecord = try JSONDecoder().decode(ProgressRecord.self, from: Data(#"{"offset":80,"length":100,"updated":1,"coordinate_history":{"raw":{"offset":20,"length":100,"updated":0},"hash:de":{"source_hash":"de","offset":30,"updated":0,"read":[[0,30]]}},"reading_log":[{"device":"hub","start_ms":1,"end_ms":31001,"edition":"ed_test","medium":"text","from":0,"to":80,"unit":"chars"}]}"#.utf8))
        let local = SyncedReadingHistory(book: "book_test", records: ["text:page_test": localRecord])
        let hub = SyncedReadingHistory(book: "book_test", records: ["text:page_test": hubRecord])
        // Gegenprobe: ein regulärer Ersatz mit alter Basis 3 verliert den Hub-Anteil.
        XCTAssertEqual(ledger[LibrarySyncFormat.collectionReadingHistory, "book_test"]?.revision, 3)
        XCTAssertNotEqual(local, local.merging(hub))
        XCTAssertTrue(ledger.prepareReadingHistoryPull())
        XCTAssertNil(ledger[LibrarySyncFormat.collectionReadingHistory, "book_test"])
        XCTAssertEqual(ledger.cursor, 0)
        XCTAssertNotNil(ledger[LibrarySyncFormat.collectionBook, "book_test"])
        let merged = local.merging(hub)
        XCTAssertEqual(merged.records["text:page_test"]?.readingLog.count, 2)
        XCTAssertNotNil(merged.records["text:page_test"]?.extra["coordinate_history"])
        // Abbruch vor dem Abschluss: auch nach Laden bleibt ein voller Pull nötig.
        ledger = try JSONDecoder().decode(SyncLedger.self, from: JSONEncoder().encode(ledger))
        XCTAssertTrue(ledger.prepareReadingHistoryPull())
        ledger[LibrarySyncFormat.collectionReadingHistory, "book_test"] = .init(revision: 3, hash: "hub", deleted: false)
        ledger.readingHistoryPulled = true
        ledger = try JSONDecoder().decode(SyncLedger.self, from: JSONEncoder().encode(ledger))
        XCTAssertFalse(ledger.prepareReadingHistoryPull())
        XCTAssertEqual(ledger[LibrarySyncFormat.collectionReadingHistory, "book_test"]?.revision, 3)
    }

    func testSeparateHistorySurvivesOldProgressReplacement() throws {
        let raw = Data(#"{"offset":80,"length":100,"updated":1,"source_hash":"de","frontier":90,"heard":[[0,50]],"read":[[50,80]],"coordinate_history":{"raw":{"offset":20,"length":100,"updated":0,"read":[[0,20]]}},"reading_log":[{"device":"synthetic","start_ms":1,"end_ms":31001,"edition":"ed_test","medium":"text","from":0,"to":80,"unit":"chars"}]}"#.utf8)
        let record = try JSONDecoder().decode(ProgressRecord.self, from: raw)
        let history = SyncedReadingHistory(book: "book_test", records: ["text:page_test:original": record])
        let saved = try JSONEncoder().encode(history)
        let wire = LibrarySyncFormat.progressWireRecord(record)
        let object = try JSONSerialization.jsonObject(with: JSONEncoder().encode(wire)) as! [String: Any]
        XCTAssertNil(object["reading_log"]); XCTAssertNil(object["coordinate_history"])
        // Gegenprobe: ohne Trennung fehlen dem neuen Leser nach dem alten
        // Ersatzschreiber beide historischen Felder.
        XCTAssertTrue(wire.readingLog.isEmpty); XCTAssertFalse(record.readingLog.isEmpty)
        var oldWrite = wire; oldWrite.offset = 2; oldWrite.updated = 9
        let restored = try JSONDecoder().decode(SyncedReadingHistory.self, from: saved)
        for historyFirst in [false, true] {
            let newer = SyncedReadingHistory(book: "book_test", records: ["text:page_test:original": oldWrite])
            let merged = historyFirst ? restored.merging(newer) : newer.merging(restored)
            let result = try XCTUnwrap(merged.records["text:page_test:original"])
            XCTAssertEqual(result.offset, 2); XCTAssertEqual(result.frontier, 90)
            XCTAssertEqual(result.readingLog, record.readingLog)
            XCTAssertNotNil(result.extra["coordinate_history"]?.objectValue?["raw"])
            XCTAssertEqual(merged.merging(restored), merged)
        }
    }

    func testDescriptionSurvivesBookSync() throws {
        var book = LibraryBook(id: "book_test", title: "Test", addedMs: 1)
        book.description = "A & B ä ©"
        let back = try SyncedBook.decode(SyncedBook(book: book, files: BookFiles(), updated: 2).json())
        XCTAssertEqual(back.book.description, book.description)
    }

    func testSyncedBookRoundTripKeepsDesktopKeysAndFiles() throws {
        var book = LibraryBook(id: "book_1", title: "Die Verwandlung", authors: ["Franz Kafka"], addedMs: 1)
        book.audio = LibraryAudioVersion(file: "teil_001.mp3", durationMs: 1000)
        let files = BookFiles(text: BlobRef(blob: String(repeating: "a", count: 64), size: 10, chunks: 1),
                              audio: [BlobRef(blob: String(repeating: "b", count: 64), size: 20, chunks: 1, file: "teil_001.mp3")])
        let data = try SyncedBook(book: book, files: files, updated: 42).json()
        let raw = try JSONSerialization.jsonObject(with: data) as! [String: Any]
        XCTAssertNotNil(raw["added_ms"]); XCTAssertNil(raw["cover_path"])
        let back = try SyncedBook.decode(data)
        XCTAssertEqual(back.book, book); XCTAssertEqual(back.files, files); XCTAssertEqual(back.updated, 42)
    }

    /// lva#344: Sprachfassungen kennt nur der Desktop; das iPhone muss sie unverändert weiterreichen.
    func testSyncedBookKeepsEditionFieldsFromDesktop() throws {
        let json = """
        {"id":"book_1","title":"Die Verwandlung","authors":["Franz Kafka"],"added_ms":1,"schema":2,
         "work_key":"w1","primary":{"edition":"ed_book_1","updated":5,"device":"pc"},
         "editions":[{"id":"ed_book_1","lang":"de","title":"Die Verwandlung","audio_key":"audio:book_1","origin":"import","added_ms":1,"updated":5,"device":"pc"},
                     {"id":"ed_x","lang":"en","title":"The Metamorphosis","audio_key":"audio:book_1:ed_x","origin":"join","added_ms":2,"updated":6,"device":"pc",
                      "audio":{"file":"ed_x__teil_001.mp3","duration_ms":1000}}],
         "edition_tombstones":[{"id":"ed_y","removed_ms":7}],
         "reading":{"edition":"ed_x","updated":8,"device":"pc","position":{"key":"audio:book_1:ed_x","unit":"ms","offset":1234.5}},
         "alignments":[{"a":"ed_book_1","b":"ed_x","updated":9,"device":"pc","groups":[{"a":[0],"b":[0,1],"confirmed":true}]}],
         "files":{"audio":[],"editions":{"ed_x":{"audio":[{"blob":"\(String(repeating: "c", count: 64))","size":5,"chunks":1,"file":"ed_x__teil_001.mp3"}]}}},
         "updated":42}
        """
        let synced = try SyncedBook.decode(Data(json.utf8))
        XCTAssertEqual(synced.book.schema, 2)
        XCTAssertNotNil(synced.book.editions); XCTAssertNotNil(synced.files.editions)
        let out = try JSONSerialization.jsonObject(with: synced.json()) as! [String: Any]
        let inn = try JSONSerialization.jsonObject(with: Data(json.utf8)) as! [String: Any]
        for key in ["schema", "work_key", "primary", "editions", "edition_tombstones", "reading", "alignments"] {
            XCTAssertEqual(out[key] as? NSObject, inn[key] as? NSObject, key)
        }
        XCTAssertEqual((out["files"] as? [String: Any])?["editions"] as? NSObject,
                       (inn["files"] as? [String: Any])?["editions"] as? NSObject)
        // Ein Buch ohne Fassungen schreibt keine neuen Schlüssel.
        let plain = try JSONSerialization.jsonObject(with: SyncedBook(book: LibraryBook(id: "b", title: "T", addedMs: 1),
                                                                     files: BookFiles(), updated: 1).json()) as! [String: Any]
        XCTAssertNil(plain["editions"]); XCTAssertNil(plain["schema"]); XCTAssertNil((plain["files"] as? [String: Any])?["editions"])
    }

    func testObjectIdsFitHubRules() {
        let id = LibrarySyncFormat.progressObjectId("text:page_1:original")
        XCTAssertEqual(id.count, 42)
        XCTAssertNotNil(id.range(of: "^[A-Za-z0-9_-]{1,64}$", options: .regularExpression))
        XCTAssertNotEqual(id, LibrarySyncFormat.progressObjectId("audio:book_1"))
    }

    func testChunkSealIsBoundToBlobAndIndex() throws {
        let key = [UInt8](repeating: 9, count: 32)
        let blob = LibrarySyncFormat.blobId(key: key, plaintextSha256: Data(repeating: 1, count: 32))
        XCTAssertEqual(blob.count, 64)
        let sealed = try LibrarySyncFormat.sealChunk(key: key, userId: 7, blobId: blob, index: 3, plain: Array("Teil".utf8))
        XCTAssertEqual(try LibrarySyncFormat.openChunk(key: key, userId: 7, blobId: blob, index: 3, sealed: sealed), Array("Teil".utf8))
        XCTAssertThrowsError(try LibrarySyncFormat.openChunk(key: key, userId: 7, blobId: blob, index: 4, sealed: sealed))
        XCTAssertThrowsError(try LibrarySyncFormat.openChunk(key: key, userId: 8, blobId: blob, index: 3, sealed: sealed))
    }

    func testCanonicalHashIgnoresKeyOrder() {
        XCTAssertEqual(LibrarySyncFormat.canonicalHash(Data(#"{"a":1,"b":[2,3]}"#.utf8)),
                       LibrarySyncFormat.canonicalHash(Data(#"{"b":[2,3],"a":1}"#.utf8)))
    }

    func testDecodesHubPullResponse() throws {
        let json = #"{"objects":[{"collection":"book","object_id":"book_1","revision":2,"payload":"x","key_id":"deadbeef","deleted":false,"device_id":"d","server_seq":5}],"cursor":5,"more":false,"server_time":"2026-11-02"}"#
        let r = try JSONDecoder().decode(HubPullResponse.self, from: Data(json.utf8))
        XCTAssertEqual(r.objects.first?.serverSeq, 5); XCTAssertEqual(r.cursor, 5)
    }
}

final class CanonicalHashTests: XCTestCase {
    func testNullFieldsDoNotChangeTheHash() {
        // Rust/serde schreibt None als null, Swift lässt das Feld weg.
        XCTAssertEqual(LibrarySyncFormat.canonicalHash(Data(#"{"a":1,"b":null,"c":{"d":null,"e":2}}"#.utf8)),
                       LibrarySyncFormat.canonicalHash(Data(#"{"c":{"e":2},"a":1}"#.utf8)))
    }
}

final class DesktopVectorTests: XCTestCase {
    /// Testvektor des Desktop-Strangs (P5), unabhängig mit libsodium bestätigt.
    func testBlobIdAndChunkMatchDesktop() throws {
        let key = (0..<32).map { UInt8($0) }
        let plain = Array("Hallo Buch".utf8)
        let digest = Data(SHA256.hash(data: Data(plain)))
        let blob = LibrarySyncFormat.blobId(key: key, plaintextSha256: digest)
        XCTAssertEqual(blob, "08d8fe6edc4415c512af3a369d59e5473fefa144043c3ca8d6ea8653210a7322")
        let sealed = try LibrarySyncFormat.sealChunk(key: key, userId: 7, blobId: blob, index: 0, plain: plain, nonce: (0x40...0x57).map { UInt8($0) })
        XCTAssertEqual(sealed.map { String(format: "%02x", $0) }.joined(),
                       "404142434445464748494a4b4c4d4e4f50515253545556579c58691cbfc03b63ec9ccb2edc16b2b3f35766f059626d3c4bbf")
    }

    func testFavoriteSurvivesRoundTrip() throws {
        var book = LibraryBook(id: "book_1", title: "T", addedMs: 1730000000000)
        book.favorite = true
        let data = try SyncedBook(book: book, files: BookFiles(), updated: 5).json()
        XCTAssertTrue(String(decoding: data, as: UTF8.self).contains(#""added_ms":1730000000000"#), "Ganzzahlen ohne .0")
        XCTAssertEqual(try SyncedBook.decode(data).book.favorite, true)
        XCTAssertEqual(try JSONDecoder().decode(LibraryBook.self, from: Data(#"{"id":"a","title":"b"}"#.utf8)).favorite, false)
    }

    func testPendingFavoriteKeepsNewerRemoteChanges() {
        var remote = LibraryBook(id: "b", title: "Neuer Titel", addedMs: 1)
        remote.favorite = false
        var local = LibraryBook(id: "b", title: "Alter Titel", addedMs: 1)
        local.favorite = true
        local.finished = true
        let merged = SyncLedger.mergingPendingFavorite(true, into: remote, local: local)
        XCTAssertEqual(merged.title, "Neuer Titel")
        XCTAssertTrue(merged.favorite)
        XCTAssertTrue(merged.finished)
    }

    func testOnlyFavoriteChangeIsDetected() throws {
        var book = LibraryBook(id: "b", title: "Titel", addedMs: 1)
        let before = try SyncLedger.fieldsHash(book, files: BookFiles())
        book.favorite = true
        XCTAssertTrue(SyncLedger.onlyFavoriteChanged(pendingFields: before, localFields: try SyncLedger.fieldsHash(book, files: BookFiles())))
        // Import nach dem Stern: lokale Angaben dürfen nicht durch das Konto ersetzt werden.
        var imported = BookFiles()
        imported.text = BlobRef(blob: String(repeating: "a", count: 64), size: 1, chunks: 1)
        XCTAssertFalse(SyncLedger.onlyFavoriteChanged(pendingFields: before, localFields: try SyncLedger.fieldsHash(book, files: imported)))
        book.title = "Neu"
        XCTAssertFalse(SyncLedger.onlyFavoriteChanged(pendingFields: before, localFields: try SyncLedger.fieldsHash(book, files: BookFiles())))
        // Stand war beim Stern nicht abgeglichen: Es gibt keinen Vergleichswert.
        XCTAssertFalse(SyncLedger.onlyFavoriteChanged(pendingFields: nil, localFields: before))
    }

    func testPendingFavoriteStaysWhenStarChangedDuringPush() {
        XCTAssertTrue(SyncLedger.clearsPendingFavorite(accepted: "h1", sent: "h1", local: "h1"))
        XCTAssertFalse(SyncLedger.clearsPendingFavorite(accepted: "h1", sent: "h1", local: "h2"), "während des Sendens erneut getippt")
        XCTAssertFalse(SyncLedger.clearsPendingFavorite(accepted: "h0", sent: "h1", local: "h1"), "Hub hat nicht angenommen")
    }

    func testKurzbuecherFollowDesktopFormat() throws {
        let empty = String(decoding: try JSONEncoder().encode(BookFiles()), as: UTF8.self)
        XCTAssertFalse(empty.contains("kurzbuecher"), "ohne Kurzbuch bleibt der Hash aller Bücher gleich")
        let blob = String(repeating: "a", count: 64)
        let json = #"{"audio":[],"kurzbuecher":[{"blob":"\#(blob)","size":3,"chunks":1,"type":"md","file":"kurzbuch-de.md","model":"m","created_ms":5,"source":"Ganzes Buch"}]}"#
        let files = try JSONDecoder().decode(BookFiles.self, from: Data(json.utf8))
        XCTAssertEqual(files.kurzbuecher.first?.language, "de")
        XCTAssertEqual(files.kurzbuecher.first?.model, "m")
        XCTAssertEqual(files.kurzbuecher.first?.createdMs, 5)
        XCTAssertEqual(try JSONDecoder().decode(BookFiles.self, from: JSONEncoder().encode(files)), files)
        XCTAssertEqual(LibraryText.kurzbuchText("## Fazit\n\n**Wichtig** bleibt."), "## Fazit\n\nWichtig bleibt.")
    }

    func testKurzbuchRefsFromTheNetworkAreChecked() {
        let blob = String(repeating: "a", count: 64)
        func ref(blob b: String? = nil, size: Int64 = 3, chunks: Int = 1, file: String = "kurzbuch-de.md") -> KurzbuchRef {
            KurzbuchRef(blob: b ?? blob, size: size, chunks: chunks, file: file)
        }
        XCTAssertTrue(ref().isUsable)
        XCTAssertTrue(ref(file: "kurzbuch-pt-br.md").isUsable)
        XCTAssertFalse(ref(blob: "../../sync").isUsable, "Pfad statt Kennung")
        XCTAssertFalse(ref(blob: String(repeating: "A", count: 64)).isUsable)
        XCTAssertFalse(ref(file: "kurzbuch-../x.md").isUsable, "Pfad im Sprachcode")
        XCTAssertFalse(ref(file: "kurzbuch-DE.md").isUsable)
        XCTAssertFalse(ref(file: "anderes.md").isUsable)
        XCTAssertFalse(ref(size: 0).isUsable, "leeres Dokument")
        XCTAssertFalse(ref(size: KurzbuchRef.maxBytes + 1, chunks: 1).isUsable, "zu groß")
        XCTAssertFalse(ref(chunks: 5).isUsable, "Stückzahl passt nicht zur Größe")
    }

    /// Modelltest: prüft nur `LibrarySyncMeta.updatingFiles`. Einen echten Upload-/Pull-Ablauf deckt er nicht ab,
    /// dafür fehlt ein Testziel für `LibrarySync`; der Ausbau ist eine eigene Aufgabe.
    func testFileUpdateKeepsStarSetDuringUpload() throws {
        // Upload beginnt, währenddessen setzt der Stern Zeitstempel und Merker; danach kommt der Verweis dazu.
        let duringUpload = LibrarySyncMeta(updated: 200, pendingFavorite: true, pendingFields: "f")
        let ref = BlobRef(blob: "a", size: 1, chunks: 1)
        let after = duringUpload.updatingFiles { $0.text = ref }
        XCTAssertEqual(after.files.text, ref)
        XCTAssertEqual(after.updated, 200)
        XCTAssertEqual(after.pendingFavorite, true)
        XCTAssertEqual(after.pendingFields, "f")
        // Alte Dateien bleiben lesbar.
        let old = try JSONDecoder().decode(LibrarySyncMeta.self, from: Data(#"{"files":{"audio":[]},"updated":5}"#.utf8))
        XCTAssertEqual(old.updated, 5)
        XCTAssertNil(old.pendingFavorite)
    }

    func testTombstoneKeepsUnsavedLocalChanges() {
        let synced = SyncLedger.Entry(revision: 3, hash: "h", deleted: false)
        XCTAssertFalse(SyncLedger.keepsAgainstTombstone(synced, localHash: "h"), "abgeglichener Stand darf weg")
        XCTAssertTrue(SyncLedger.keepsAgainstTombstone(synced, localHash: "favorit-geaendert"), "neuer als der Abgleich")
        XCTAssertTrue(SyncLedger.keepsAgainstTombstone(nil, localHash: "h"), "war nie im Konto")
        XCTAssertTrue(SyncLedger.keepsAgainstTombstone(.init(revision: 4, hash: "", deleted: true), localHash: "h"), "nach Grabstein neu entstanden")
    }

    func testChunkCountMatchesDesktopAndFitsHosting() {
        XCTAssertEqual(LibrarySyncFormat.chunkCount(size: 0), 1)
        XCTAssertEqual(LibrarySyncFormat.chunkCount(size: LibrarySyncFormat.oneChunkMaxBytes), 1)
        XCTAssertEqual(LibrarySyncFormat.chunkCount(size: LibrarySyncFormat.oneChunkMaxBytes + 1), 2)
        XCTAssertEqual(LibrarySyncFormat.chunkCount(size: 2 * LibrarySyncFormat.chunkPlainBytes), 2)
        XCTAssertEqual(LibrarySyncFormat.chunkCount(size: 2 * LibrarySyncFormat.chunkPlainBytes + 1), 3)
        // Größte Anfrage: Nonce, Tag, base64, etwas JSON; gemessen geht 4,9 MiB.
        let body = (LibrarySyncFormat.oneChunkMaxBytes + 40 + 2) / 3 * 4 + 200
        XCTAssertLessThan(Double(body), 4.9 * 1024 * 1024)
    }
}
