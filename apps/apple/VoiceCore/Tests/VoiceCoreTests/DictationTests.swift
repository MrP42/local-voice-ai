import XCTest
import AVFoundation
@testable import VoiceCore

final class DictationTests: XCTestCase {
    func testMultiGiBReservationsAreCountedAfterReopening() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let previous = UUID()
        try Data(#"{"originalBytes":4294967296}"#.utf8)
            .write(to: root.appendingPathComponent(".capture-\(previous.uuidString).json"))
        let archive = try MeetingArchive(root: root, quota: Int64(8) << 30)
        let next = try await archive.reserveCapture(UUID(), freeBytes: Int64(24) << 30)
        XCTAssertEqual(next.originalBytes, Int64(4) << 30)
        let reopened = try MeetingArchive(root: root, quota: Int64(8) << 30)
        do {
            _ = try await reopened.reserveCapture(UUID(), freeBytes: Int64(24) << 30)
            XCTFail("Beide 4-GiB-Reservierungen müssen zählen")
        } catch { guard case VoiceError.full = error else { return XCTFail("\(error)") } }
    }

    func testByteBudgetsAndLegacyJSONCrossSigned32BitBoundary() throws {
        let boundary = Int64(2) << 30
        let bounded = ConsentLog()
        XCTAssertTrue(bounded.allowsOriginalSize(boundary))
        XCTAssertFalse(bounded.allowsOriginalSize(boundary + 1))
        XCTAssertFalse(bounded.allowsOriginalSize(-1))
        let ownVoice = try RecordingConsentGate(start: own()).log
        XCTAssertTrue(ownVoice.allowsOriginalSize(boundary + 1))

        let budget = try JSONDecoder().decode(RecordingStorageBudget.self,
            from: Data(#"{"originalBytes":4294967296}"#.utf8))
        XCTAssertEqual(budget.originalBytes, Int64(4) << 30)
        let audio = boundary + 32_000
        XCTAssertTrue(budget.allows(audioBytes: audio, nextBytes: 32_000, freeBytes: Int64(8) << 30))
        XCTAssertFalse(budget.allows(audioBytes: budget.originalBytes, nextBytes: 2, freeBytes: Int64.max))
        XCTAssertFalse(budget.allows(audioBytes: 0, nextBytes: 2, freeBytes: Int64.max, metadataBytes: Int64.max))
        XCTAssertEqual(try JSONDecoder().decode(RecordingStorageBudget.self,
            from: Data(#"{"originalBytes":65537}"#.utf8)).originalBytes, 65_537)

        let doc = MeetingDocument(id: UUID(), createdAt: Date(), originalName: "large.caf",
            originalExtension: "caf", digest: "test", bytes: budget.originalBytes, duration: 1)
        let json = try JSONEncoder().encode(doc)
        let object = try XCTUnwrap(JSONSerialization.jsonObject(with: json) as? [String: Any])
        XCTAssertEqual((object["bytes"] as? NSNumber)?.int64Value, budget.originalBytes)
        XCTAssertEqual(try JSONDecoder().decode(MeetingDocument.self, from: json).bytes, budget.originalBytes)
    }

    private func writeCAF(_ url: URL, seconds: Int = 1) throws {
        let format = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 16_000,
                                  channels: 1, interleaved: false)!
        let file = try AVAudioFile(forWriting: url, settings: [
            AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: 16_000,
            AVNumberOfChannelsKey: 1, AVLinearPCMBitDepthKey: 16,
            AVLinearPCMIsFloatKey: false, AVLinearPCMIsBigEndianKey: false
        ], commonFormat: .pcmFormatFloat32, interleaved: false)
        let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 16_000)!
        buffer.frameLength = 16_000
        buffer.floatChannelData![0].update(repeating: 0.1, count: 16_000)
        for _ in 0..<seconds { try file.write(from: buffer) }
    }

    func testLargeLiveDictationReopensAndReplaysAfterCommit() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let source = root.appendingPathComponent("Diktat.caf")
        try writeCAF(source)
        // Mehr als 20.000 Segmente und 32 MiB JSON, ohne stundenlange Audiodatei.
        let lines = (0..<20_001).map { LiveSegment(id: "a\($0)", start: Double($0),
            end: Double($0 + 1), text: String(repeating: "ä", count: 900)) }
        let live = MeetingArchive.LiveImport(consent: try RecordingConsentGate(start: own()).log,
            live: nil, segments: lines, notes: nil, kind: .dictation)
        let folder = root.appendingPathComponent("Archiv"), id = UUID()
        let archive = try MeetingArchive(root: folder)
        _ = try await archive.importMedia(source, duration: 20_001, live: live, id: id)
        let json = folder.appendingPathComponent(id.uuidString).appendingPathComponent("meeting.json")
        XCTAssertGreaterThan(try Data(contentsOf: json).count, 32 * 1024 * 1024)
        let reopened = try MeetingArchive(root: folder)
        let doc = try await reopened.load(id)
        XCTAssertEqual(doc.liveSegments, lines)
        // Auch spätere Schreibvorgänge und ein Wiederanlauf dürfen nicht an derselben Grenze hängen.
        _ = try await reopened.rename(id, title: "Langdiktat")
        _ = try await reopened.importMedia(source, duration: 20_001, live: live, id: id)
        let verified = try await reopened.verifyCommitted(id, digest: doc.digest)
        XCTAssertTrue(verified)
        let documents = try await reopened.list()
        XCTAssertEqual(documents.count, 1)
    }

    func testCaptureReservationSurvivesRestartAndProtectsArchiveSpace() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let source = root.appendingPathComponent("Diktat.caf")
        try writeCAF(source, seconds: 3)
        let size = Int64(try XCTUnwrap(source.resourceValues(forKeys: [.fileSizeKey]).fileSize))
        let folder = root.appendingPathComponent("Archiv"), id = UUID()
        let archive = try MeetingArchive(root: folder, quota: size)
        let budget = try await archive.reserveCapture(id, freeBytes: 512 * 1024 * 1024)
        XCTAssertEqual(budget.originalBytes, size)
        XCTAssertTrue(budget.allows(audioBytes: 0, nextBytes: 2, freeBytes: 512 * 1024 * 1024))
        XCTAssertFalse(budget.allows(audioBytes: size, nextBytes: 2, freeBytes: Int64.max))
        XCTAssertFalse(budget.allows(audioBytes: 0, nextBytes: 2, freeBytes: size))
        XCTAssertFalse(budget.allows(audioBytes: 0, nextBytes: 2,
                                    freeBytes: size + RecordingStorageBudget.safetyBytes + 1))
        XCTAssertFalse(budget.allows(audioBytes: 0, nextBytes: 2,
                                    freeBytes: 512 * 1024 * 1024, metadataBytes: Int64.max))
        let reopened = try MeetingArchive(root: folder, quota: size)
        do {
            _ = try await reopened.importMedia(source, duration: 3)
            XCTFail("Fremder Import darf reservierten Platz nicht verbrauchen")
        } catch { guard case VoiceError.full = error else { return XCTFail("\(error)") } }
        // Synthetischer Absturz während des Kopierens: die eigene Staging-Datei
        // darf den anschließenden Wiederanlauf nicht durch doppelte Belegung blockieren.
        let staging = folder.appendingPathComponent(".import-" + id.uuidString)
        try FileManager.default.createDirectory(at: staging, withIntermediateDirectories: true)
        try FileManager.default.copyItem(at: source, to: staging.appendingPathComponent("original.caf"))
        let live = MeetingArchive.LiveImport(consent: try RecordingConsentGate(start: own()).log,
            live: nil, segments: [], notes: nil, kind: .dictation)
        _ = try await reopened.importMedia(source, duration: 3, live: live, id: id)
        let doc = try await reopened.load(id)
        XCTAssertEqual(doc.bytes, size)
    }

    func testCaptureImportConsumesOnlyOwnReservationAfterCommit() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let source = root.appendingPathComponent("Diktat.caf")
        try writeCAF(source, seconds: 3)
        let size = Int64(try XCTUnwrap(source.resourceValues(forKeys: [.fileSizeKey]).fileSize))
        let folder = root.appendingPathComponent("Archiv"), first = UUID(), second = UUID()
        let archive = try MeetingArchive(root: folder, quota: 3 * size)
        let free = RecordingStorageBudget.safetyBytes + 3 * size
        let firstBudget = try await archive.reserveCapture(first, freeBytes: free)
        let secondBudget = try await archive.reserveCapture(second, freeBytes: free)
        XCTAssertEqual(firstBudget.originalBytes, size)
        XCTAssertEqual(secondBudget.originalBytes, size)
        let live = MeetingArchive.LiveImport(consent: try RecordingConsentGate(start: own()).log,
            live: nil, segments: [], notes: nil, kind: .dictation)
        let firstReservation = folder.appendingPathComponent(".capture-\(first.uuidString).json")
        let secondReservation = folder.appendingPathComponent(".capture-\(second.uuidString).json")
        let larger = root.appendingPathComponent("ZuGross.caf")
        try writeCAF(larger, seconds: 4)
        do {
            _ = try await archive.importMedia(larger, duration: 4, live: live, id: first)
            XCTFail("Eigener Import muss innerhalb seiner Reservierung bleiben")
        } catch { guard case VoiceError.full = error else { return XCTFail("\(error)") } }
        XCTAssertTrue(FileManager.default.fileExists(atPath: firstReservation.path))
        // Ein fremder Import darf nur das freie Drittel verwenden.
        _ = try await archive.importMedia(source, duration: 3)
        let reopened = try MeetingArchive(root: folder, quota: 3 * size)
        do {
            _ = try await reopened.importMedia(source, duration: 3)
            XCTFail("Beide Reservierungen müssen nach Neustart geschützt sein")
        } catch { guard case VoiceError.full = error else { return XCTFail("\(error)") } }
        let committed = try await reopened.importMedia(source, duration: 3, live: live, id: first)
        let verified = try await reopened.verifyCommitted(first, digest: committed.digest)
        XCTAssertTrue(verified)
        XCTAssertFalse(FileManager.default.fileExists(atPath: firstReservation.path))
        XCTAssertTrue(FileManager.default.fileExists(atPath: secondReservation.path))
        // Absturz nach Rename, vor Freigabe: Original und eigene Reservierung
        // liegen gleichzeitig vor. Der Wiederanlauf muss den Commit erneut sichern.
        try JSONEncoder().encode(firstBudget).write(to: firstReservation, options: .atomic)
        let recovered = try MeetingArchive(root: folder, quota: 3 * size)
        let repeated = try await recovered.importMedia(source, duration: 3, live: live, id: first)
        XCTAssertEqual(repeated.id, first)
        XCTAssertFalse(FileManager.default.fileExists(atPath: firstReservation.path))
        XCTAssertTrue(FileManager.default.fileExists(atPath: secondReservation.path))
        // Das Original zählt jetzt als used; Wiederholen verbraucht keinen zusätzlichen Platz.
        do {
            _ = try await recovered.importMedia(source, duration: 3)
            XCTFail("Das archivierte Original und die fremde Reservierung belegen den Rest")
        } catch { guard case VoiceError.full = error else { return XCTFail("\(error)") } }
        _ = try await recovered.importMedia(source, duration: 3, live: live, id: second)
        XCTAssertFalse(FileManager.default.fileExists(atPath: secondReservation.path))
        let documents = try await recovered.list()
        XCTAssertEqual(documents.count, 3)
    }

    @MainActor
    func testBudgetStopsPCMBeforeReservedSizeAndResultCanBeArchived() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let archive = try MeetingArchive(root: root.appendingPathComponent("Archiv"), quota: 128 * 1024)
        let id = UUID()
        let free: Int64 = 512 * 1024 * 1024
        let budget = try await archive.reserveCapture(id, freeBytes: free)
        let source = root.appendingPathComponent("Budget.caf")
        let format = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 16_000,
                                  channels: 1, interleaved: false)!
        var file: AVAudioFile? = try AVAudioFile(forWriting: source, settings: [
            AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: 16_000,
            AVNumberOfChannelsKey: 1, AVLinearPCMBitDepthKey: 16,
            AVLinearPCMIsFloatKey: false, AVLinearPCMIsBigEndianKey: false
        ], commonFormat: .pcmFormatFloat32, interleaved: false)
        let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 16_000)!
        buffer.frameLength = 16_000
        buffer.floatChannelData![0].update(repeating: 0.1, count: 16_000)
        let flow = try RecordingFlow(start: own())
        var audioBytes: Int64 = 0
        for _ in 0..<10 {
            _ = try flow.processPCM(allowed: {
                budget.allows(audioBytes: audioBytes, nextBytes: 32_000, freeBytes: free)
            }, write: { try file?.write(from: buffer) }, transcribe: { audioBytes += 32_000 })
        }
        XCTAssertTrue(flow.storageLimited)
        XCTAssertEqual(audioBytes, 64_000)
        await flow.stopForStorageLimit {
            await flow.complete(finalize: { file = nil }, transcribe: {}, adopt: {
                let live = MeetingArchive.LiveImport(consent: flow.gate.log,
                    live: nil, segments: [], notes: nil, kind: flow.gate.kind)
                do { _ = try await archive.importMedia(source, duration: 2, live: live, id: id) }
                catch { XCTFail("\(error)") }
            })
        }
        let size = Int64(try XCTUnwrap(source.resourceValues(forKeys: [.fileSizeKey]).fileSize))
        XCTAssertLessThanOrEqual(size, budget.originalBytes)
        let audio = try AVAudioFile(forReading: source)
        XCTAssertEqual(audio.length, 32_000)
        let doc = try await archive.load(id)
        let verified = try await archive.verifyCommitted(id, digest: doc.digest)
        XCTAssertTrue(verified)
    }

    func testUnstartedReservationIsReleasedButActiveStartIsProtected() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let archive = try MeetingArchive(root: root.appendingPathComponent("Archiv"), quota: 128 * 1024)
        let id = UUID()
        let free: Int64 = 512 * 1024 * 1024
        _ = try await archive.reserveCapture(id, freeBytes: free)
        try await archive.releaseUnstartedCaptures(runningRoot: root.appendingPathComponent("Laufend"), activeId: id)
        do {
            _ = try await archive.reserveCapture(UUID(), freeBytes: free)
            XCTFail("Aktiver Start behält seine Reservierung")
        } catch { guard case VoiceError.full = error else { return XCTFail("\(error)") } }
        try await archive.releaseUnstartedCaptures(runningRoot: root.appendingPathComponent("Laufend"), activeId: nil)
        _ = try await archive.reserveCapture(UUID(), freeBytes: free)
    }

    func testJoinedDictationRetainsLargeArchiveAllowance() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let source = root.appendingPathComponent("Besprechung.caf")
        try writeCAF(source)
        var gate = try RecordingConsentGate(start: own())
        try gate.requestJoin(at: 1)
        try gate.confirmJoin(joined(at: 1))
        let lines = (0..<20_001).map { LiveSegment(id: "a\($0)", start: Double($0),
            end: Double($0 + 1), text: "Abschnitt") }
        let archive = try MeetingArchive(root: root.appendingPathComponent("Archiv"))
        let doc = try await archive.importMedia(source, duration: 20_001,
            live: .init(consent: gate.log, live: nil, segments: lines, notes: nil, kind: .meeting))
        let saved = try await archive.load(doc.id)
        XCTAssertEqual(saved.liveSegments, lines)
        XCTAssertEqual(saved.kind, .meeting)
        // Derselbe Umfang bleibt für gewöhnliche Besprechungen ungültig.
        var ordinary = ConsentLog()
        try ordinary.append(.init(confirmedAt: Date(), channel: .app, reason: .start,
            scopes: [.recording, .transcription], purpose: "Besprechung", controller: "Ich", retentionDays: 30))
        do {
            _ = try await archive.importMedia(source, duration: 600,
                live: .init(consent: ordinary, live: nil, segments: lines, notes: nil, kind: .meeting))
            XCTFail("Gewöhnliche Besprechungen behalten ihr Segmentlimit")
        } catch { guard case VoiceError.invalid = error else { return XCTFail("\(error)") } }
    }

    private func own() -> ConsentRecord {
        .ownVoice(confirmedAt: Date(timeIntervalSince1970: 100), controller: "Ich", retentionDays: 30)
    }

    private func joined(at offset: Double, ai: Bool = false) -> ConsentRecord {
        .init(confirmedAt: Date(timeIntervalSince1970: 200), channel: .app, reason: .personJoined,
              scopes: ai ? [.recording, .transcription, .aiAnalysis] : [.recording, .transcription],
              purpose: "Besprechung", controller: "Ich", retentionDays: 30, audioOffset: offset)
    }

    func testOwnVoiceProofHasNoAIGrantOrDurationLimit() throws {
        let gate = try RecordingConsentGate(start: own())
        XCTAssertTrue(gate.canRecord)
        XCTAssertEqual(gate.kind, .dictation)
        XCTAssertNil(gate.log.captureDurationLimit)
        XCTAssertTrue(gate.log.allowsOriginalSize((Int64(2) << 30) + 1))
        XCTAssertFalse(gate.log.allowsOriginalSize(0))
        XCTAssertTrue(gate.log.allows(.transcription, from: 0, to: 600))
        XCTAssertFalse(gate.log.allows(.aiAnalysis, from: 0, to: 600))
        var invalid = own()
        invalid = .init(confirmedAt: invalid.confirmedAt, channel: .app, reason: .ownVoice,
                        scopes: [.recording, .transcription, .aiAnalysis], purpose: "Diktat",
                        controller: "Ich", retentionDays: 30)
        XCTAssertFalse(invalid.isComplete)
        XCTAssertThrowsError(try RecordingConsentGate(start: invalid))
    }

    func testPersonJoiningBlocksUntilProofAtExactPausePosition() throws {
        var gate = try RecordingConsentGate(start: own())
        try gate.requestJoin(at: 42)
        XCTAssertFalse(gate.canRecord)
        XCTAssertEqual(gate.kind, .dictation)
        for offset in [0.0, 41, 43, .infinity, .nan] {
            XCTAssertThrowsError(try gate.confirmJoin(joined(at: offset)))
            XCTAssertFalse(gate.canRecord)
            XCTAssertEqual(gate.log.records.count, 1)
        }
        XCTAssertThrowsError(try gate.confirmJoin(own()))
        try gate.confirmJoin(joined(at: 42, ai: true))
        XCTAssertTrue(gate.canRecord)
        XCTAssertEqual(gate.kind, .meeting)
        XCTAssertNil(gate.log.captureDurationLimit)
        XCTAssertFalse(gate.log.allows(.aiAnalysis, from: 0, to: 43))
        XCTAssertTrue(gate.log.allows(.aiAnalysis, from: 42, to: 43))
        XCTAssertThrowsError(try gate.confirmJoin(joined(at: 42)))
    }

    @MainActor
    func testPendingAndFailedJoinPersistenceWritesNoCAFOrChunkerAudio() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let source = root.appendingPathComponent("Person-kommt.caf")
        let format = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 16_000,
                                  channels: 1, interleaved: false)!
        var file: AVAudioFile? = try AVAudioFile(forWriting: source, settings: [
            AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: 16_000,
            AVNumberOfChannelsKey: 1, AVLinearPCMBitDepthKey: 16,
            AVLinearPCMIsFloatKey: false, AVLinearPCMIsBigEndianKey: false
        ], commonFormat: .pcmFormatFloat32, interleaved: false)
        let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 16_000)!
        buffer.frameLength = 16_000
        buffer.floatChannelData![0].update(repeating: 0.1, count: 16_000)
        let flow = try RecordingFlow(start: own())
        var chunker = LiveChunker(), chunks: [LiveChunk] = []
        var frames: Int64 = 0
        func feed() throws {
            _ = try flow.processPCM(allowed: { true }, write: { try file?.write(from: buffer) }, transcribe: {
                chunks += chunker.push(track: "mic", startFrame: frames,
                                       samples: [Float](repeating: 0.1, count: 16_000))
                frames += 16_000
            })
        }
        try feed()
        chunks += chunker.flush()
        try flow.requestJoin(at: 1)
        let before = chunks.count
        for _ in 0..<5 { try feed() }
        await flow.confirmJoin(joined(at: 1), persist: { _ in
            await Task.yield()
            for _ in 0..<5 { try feed() }
            XCTAssertEqual(file?.length, 16_000)
            XCTAssertEqual(chunks.count, before)
            throw VoiceError.persistence
        }, settled: { gate, failure in
            XCTAssertNotNil(failure)
            XCTAssertFalse(gate.canRecord)
        }, stop: { XCTFail("Kein Speicherlimit") })
        flow.resume()
        for _ in 0..<5 { try feed() }
        XCTAssertEqual(frames, 16_000)
        XCTAssertFalse(flow.gate.canRecord)
        let proof = root.appendingPathComponent("nachweis.json")
        await flow.confirmJoin(joined(at: 1), persist: { candidate in
            await Task.yield()
            try feed()
            XCTAssertEqual(frames, 16_000)
            try JSONEncoder().encode(candidate.log).write(to: proof, options: .atomic)
        }, settled: { _, failure in
            XCTAssertNil(failure)
            flow.resume()
        }, stop: { XCTFail("Kein Speicherlimit") })
        XCTAssertEqual(try JSONDecoder().decode(ConsentLog.self, from: Data(contentsOf: proof)), flow.gate.log)
        try feed()
        chunks += chunker.flush()
        file = nil
        let reopened = try AVAudioFile(forReading: source)
        XCTAssertEqual(reopened.length, 32_000)
        XCTAssertEqual(chunks.reduce(0) { $0 + $1.samples.count }, 32_000)
        XCTAssertEqual(flow.gate.kind, .meeting)
    }

    func testMeetingStillRequiresStartProofAndKeepsExistingLimit() throws {
        XCTAssertThrowsError(try RecordingConsentGate(start: joined(at: 0)))
        let start = ConsentRecord(confirmedAt: Date(timeIntervalSince1970: 0), channel: .app,
            reason: .start, scopes: [.recording, .transcription], purpose: "Besprechung",
            controller: "Ich", retentionDays: 30)
        var gate = try RecordingConsentGate(start: start)
        XCTAssertEqual(gate.kind, .meeting)
        XCTAssertEqual(gate.log.captureDurationLimit, 2 * 60 * 60 - 0.5)
        XCTAssertFalse(gate.log.allowsOriginalSize((Int64(2) << 30) + 1))
        XCTAssertThrowsError(try gate.requestJoin(at: -1))
        try gate.requestJoin(at: 12)
        try gate.requestJoin(at: 12) // Wiederholtes Signal verschiebt die Schranke nicht.
        XCTAssertThrowsError(try gate.requestJoin(at: 13))
        XCTAssertFalse(gate.canRecord)
    }

    func testLegacyJSONWithoutKindAndExplicitKindRoundTrip() throws {
        var doc = MeetingDocument(id: UUID(), createdAt: Date(), originalName: "audio.wav",
            originalExtension: "wav", digest: "test", bytes: 1, duration: 600)
        let oldData = try JSONEncoder().encode(doc)
        XCTAssertFalse(String(decoding: oldData, as: UTF8.self).contains("\"kind\""))
        let old = try JSONDecoder().decode(MeetingDocument.self, from: oldData)
        XCTAssertNil(old.kind)
        XCTAssertEqual(MeetingListing.kind(old), .imported)
        doc.recordedAt = Date()
        XCTAssertEqual(MeetingListing.kind(doc), .meeting)
        for kind in [MeetingKind.dictation, .meeting, .imported] {
            doc.kind = kind
            let reopened = try JSONDecoder().decode(MeetingDocument.self, from: JSONEncoder().encode(doc))
            XCTAssertEqual(MeetingListing.kind(reopened), kind)
            XCTAssertEqual(MeetingListing.isRecording(reopened), kind != .imported)
        }
    }

    @MainActor
    func testTenMinuteTranscriptFixturePersistsAllChunksAndReopensOnce() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let source = root.appendingPathComponent("Diktat.caf")
        let format = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 16_000,
                                  channels: 1, interleaved: false)!
        var file: AVAudioFile? = try AVAudioFile(forWriting: source, settings: [
            AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: 16_000,
            AVNumberOfChannelsKey: 1, AVLinearPCMBitDepthKey: 16,
            AVLinearPCMIsFloatKey: false, AVLinearPCMIsBigEndianKey: false
        ], commonFormat: .pcmFormatFloat32, interleaved: false)
        let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 16_000)!
        buffer.frameLength = 16_000
        buffer.floatChannelData![0].update(repeating: 0.1, count: 16_000)
        let flow = try RecordingFlow(start: own())
        var chunker = LiveChunker(), chunks: [LiveChunk] = []
        let recognizer = FixtureRecognizer(source: source)
        let transcription = TranscriptionFlow(recognizer: recognizer)
        var transcript: [LiveSegment] = []
        var liveState = LiveState()
        transcription.onRefined = { [weak transcription] range, lines in
            transcription?.refine(range, lines: lines, live: &liveState, segments: &transcript)
        }
        for at in 0..<600 {
            XCTAssertEqual(try flow.processPCM(allowed: { true }, write: {
                try file?.write(from: buffer)
            }, transcribe: {
                let emitted = chunker.push(track: "mic", startFrame: Int64(at * 16_000),
                                           samples: [Float](repeating: 0.1, count: 16_000))
                chunks += emitted
                for chunk in emitted { transcription.enqueue(chunk) }
            }), .written)
        }
        let folder = root.appendingPathComponent("Archiv")
        let archive = try MeetingArchive(root: folder)
        let id = UUID(), log = flow.gate.log
        var adopted = 0
        await flow.complete(finalize: {
            file = nil
            let tail = chunker.flush()
            chunks += tail
            for chunk in tail { transcription.enqueue(chunk) }
        }, transcribe: {
            await transcription.stop()
            XCTAssertEqual(try? AVAudioFile(forReading: source).length, 600 * 16_000)
            XCTAssertEqual(recognizer.liveFrames, 600 * 16_000)
            XCTAssertEqual(recognizer.liveStarts, chunks.map(\.startFrame))
            XCTAssertEqual(transcript.count, 46)
            XCTAssertEqual(transcript.count, chunks.count)
            XCTAssertEqual(transcript.map(\.text), chunks.map { "Eigene Stimme ab Frame \($0.startFrame)" })
            XCTAssertEqual(transcript.first?.start, 0)
            for pair in zip(transcript, transcript.dropFirst()) {
                XCTAssertEqual(pair.0.end, pair.1.start, accuracy: 0.0001)
            }
        }, adopt: {
            XCTAssertEqual(transcript.last?.end, 600)
            let live = MeetingArchive.LiveImport(consent: log, live: nil, segments: transcript,
                notes: nil, startedAt: Date(), kind: flow.gate.kind)
            do { _ = try await archive.importMedia(source, duration: 600, live: live, id: id) }
            catch { XCTFail("\(error)") }
            adopted += 1
        })
        await flow.complete(finalize: { XCTFail("Doppelter Abschluss") },
                            transcribe: { XCTFail("Doppelte Transkription") }, adopt: { adopted += 1 })
        var finalOffsets: [Double] = []
        try await TranscriptionFlow.transcribeRemaining(offset: 0, duration: 600, recognizer: recognizer) {
            lines, offset, end in
            try await archive.appendChunk(id, offset: offset, nextOffset: end, segments: lines.map {
                MeetingSegment(index: $0.index, start: offset + $0.start, end: offset + $0.end, text: $0.text)
            })
            finalOffsets.append(offset)
            return try await archive.load(id).nextOffset
        }
        XCTAssertEqual(finalOffsets, stride(from: 0.0, to: 600.0, by: 30).map { $0 })
        XCTAssertEqual(recognizer.finalOffsets, finalOffsets)
        XCTAssertEqual(recognizer.finalFrames, 600 * 16_000)
        XCTAssertTrue(recognizer.stopped)
        let reopened = try MeetingArchive(root: folder)
        let complete = try await reopened.load(id)
        XCTAssertEqual(complete.nextOffset, 600)
        XCTAssertEqual(complete.segments.count, 20)
        XCTAssertEqual(complete.segments.map(\.text), (0..<20).map { "Nachtranskription Abschnitt \($0)" })
        XCTAssertEqual(complete.segments.first?.start, 0)
        XCTAssertEqual(complete.segments.last?.end, 600)
        XCTAssertEqual(complete.liveSegments, transcript)
        XCTAssertEqual(complete.kind, .dictation)
        XCTAssertEqual(complete.liveSegments?.last?.end, 600)
        XCTAssertEqual(complete.consent, log)
        XCTAssertEqual(adopted, 1)
        let documents = try await reopened.list()
        XCTAssertEqual(documents.count, 1)
    }

    @MainActor
    func testLiveFinalsAreCollectedInAudioOrder() {
        let transcription = TranscriptionFlow(recognizer: FixtureRecognizer(source: nil))
        var segments: [LiveSegment] = []
        transcription.collect([LiveSegment(id: "a2", start: 2, end: 3, text: "dritter")], into: &segments)
        transcription.collect([LiveSegment(id: "a1", start: 1, end: 2, text: "zweiter"),
                               LiveSegment(id: "a0", start: 0, end: 1, text: "erster")], into: &segments)
        XCTAssertEqual(segments.map(\.text), ["erster", "zweiter", "dritter"])
    }

    @MainActor
    func testEndTranscriptionCancellationDoesNotAdoptOrContinue() async throws {
        for cancelDuringRecognition in [false, true] {
            let recognizer = FixtureRecognizer(source: nil)
            recognizer.cancelDuringRecognition = cancelDuringRecognition
            var adopted = 0
            let task = Task { @MainActor in
                if !cancelDuringRecognition { withUnsafeCurrentTask { $0?.cancel() } }
                do {
                    try await TranscriptionFlow.transcribeRemaining(offset: 0, duration: 600, recognizer: recognizer) {
                        _, _, end in
                        adopted += 1
                        return end
                    }
                    XCTFail("Abgebrochener Endlauf darf nicht erfolgreich sein")
                } catch is CancellationError {
                    // Erwartet: weder Übernahme noch ein weiterer Erkennungsaufruf.
                } catch { XCTFail("\(error)") }
            }
            await task.value
            XCTAssertEqual(adopted, 0)
            XCTAssertEqual(recognizer.finalOffsets, cancelDuringRecognition ? [0] : [])
        }
    }

    @MainActor
    func testEndTranscriptionResumesFromCheckpointAndKeepsShortTail() async throws {
        var adopted: [Double] = []
        let recognizer = ClosureSliceRecognizer { (offset: Double, end: Double) in [offset, end] }
        try await TranscriptionFlow.transcribeRemaining(offset: 30, duration: 65, recognizer: recognizer) {
            result, offset, end in
            XCTAssertEqual(result, [offset, end])
            adopted += result
            return end
        }
        XCTAssertEqual(adopted, [30, 60, 60, 65])
    }

    @MainActor
    func testStorageStopDuringConsentPersistenceCompletesAfterSuccessAndFailure() async throws {
        for fails in [false, true] {
            let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            defer { try? FileManager.default.removeItem(at: root) }
            try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
            let folder = root.appendingPathComponent("Archiv")
            let archive = try MeetingArchive(root: folder, quota: 128 * 1024)
            let id = UUID()
            _ = try await archive.reserveCapture(id, freeBytes: 512 * 1024 * 1024)
            let reservation = folder.appendingPathComponent(".capture-\(id.uuidString).json")
            let source = root.appendingPathComponent("Speicherstopp.caf")
            let format = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 16_000,
                                      channels: 1, interleaved: false)!
            var file: AVAudioFile? = try AVAudioFile(forWriting: source, settings: [
                AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: 16_000,
                AVNumberOfChannelsKey: 1, AVLinearPCMBitDepthKey: 16,
                AVLinearPCMIsFloatKey: false, AVLinearPCMIsBigEndianKey: false
            ], commonFormat: .pcmFormatFloat32, interleaved: false)
            let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 16_000)!
            buffer.frameLength = 16_000
            buffer.floatChannelData![0].update(repeating: 0.1, count: 16_000)
            let flow = try RecordingFlow(start: own())
            _ = try flow.processPCM(allowed: { true }, write: { try file?.write(from: buffer) }, transcribe: {})
            try flow.requestJoin(at: 1)
            var events: [String] = []
            var transcript: [LiveSegment] = []
            let stop: () async -> Void = {
                await flow.complete(finalize: {
                    file = nil
                    events.append("CAF geschlossen")
                }, transcribe: {
                    XCTAssertEqual(try? AVAudioFile(forReading: source).length, 16_000)
                    transcript = [.init(id: "w0", start: 0, end: 1, text: "Eigene Stimme", refined: true)]
                    events.append("Transkription abgeschlossen")
                }, adopt: {
                    XCTAssertEqual(transcript.count, 1)
                    let live = MeetingArchive.LiveImport(consent: flow.gate.log, live: nil,
                        segments: transcript, notes: nil, kind: flow.gate.kind)
                    do { _ = try await archive.importMedia(source, duration: 1, live: live, id: id) }
                    catch { XCTFail("\(error)") }
                    events.append("übernommen, Reservierung freigegeben")
                })
            }
            await flow.confirmJoin(joined(at: 1), persist: { candidate in
                flow.storageLimitReached()
                await flow.stopForStorageLimit(stop)
                XCTAssertTrue(events.isEmpty, "Abschluss muss die laufende Sicherung abwarten")
                XCTAssertTrue(FileManager.default.fileExists(atPath: reservation.path))
                await Task.yield()
                if fails { throw VoiceError.persistence }
                try JSONEncoder().encode(candidate.log).write(to: root.appendingPathComponent("nachweis.json"), options: .atomic)
            }, settled: { gate, failure in
                XCTAssertEqual(failure != nil, fails)
                XCTAssertEqual(gate.kind, fails ? .dictation : .meeting)
                XCTAssertEqual(gate.canRecord, !fails)
                events.append("Sicherung beendet")
            }, stop: stop)
            XCTAssertEqual(events, ["Sicherung beendet", "CAF geschlossen", "Transkription abgeschlossen",
                                    "übernommen, Reservierung freigegeben"])
            XCTAssertFalse(FileManager.default.fileExists(atPath: reservation.path))
            let reopened = try MeetingArchive(root: folder, quota: 128 * 1024)
            let doc = try await reopened.load(id)
            XCTAssertEqual(doc.kind, fails ? .dictation : .meeting)
            XCTAssertEqual(doc.liveSegments, transcript)
            XCTAssertEqual(doc.consent?.records.count, fails ? 1 : 2)
            var wrote = false
            XCTAssertEqual(try flow.processPCM(allowed: { true }, write: { wrote = true }, transcribe: {
                XCTFail("Kein Transkript nach Speicherstopp")
            }), .blocked)
            XCTAssertFalse(wrote)
        }
    }

    @MainActor
    func testStorageBudgetRejectsPCMBeforeWriterAndTranscriberAndStopsOnce() async throws {
        let flow = try RecordingFlow(start: own())
        XCTAssertEqual(try flow.processPCM(allowed: { false }, write: {
            XCTFail("Kein PCM bei vollem Speicher")
        }, transcribe: { XCTFail("Kein Transkript bei vollem Speicher") }), .storageLimit)
        var stops = 0
        for _ in 0..<2 {
            await flow.stopForStorageLimit {
                await flow.complete(finalize: {}, transcribe: {}, adopt: { stops += 1 })
            }
        }
        XCTAssertEqual(stops, 1)
    }

    func testTenMinutesOfSingleTrackPCMReachChunkerWithoutTruncation() {
        var chunker = LiveChunker()
        let second = [Float](repeating: 0.1, count: 16_000)
        var chunks: [LiveChunk] = []
        for at in 0..<600 {
            chunks += chunker.push(track: "mic", startFrame: Int64(at * 16_000), samples: second)
        }
        chunks += chunker.flush()
        XCTAssertEqual(chunks.first?.start, 0)
        XCTAssertEqual(chunks.last?.end, 600)
        XCTAssertEqual(chunks.reduce(0) { $0 + $1.samples.count }, 600 * 16_000)
        for pair in zip(chunks, chunks.dropFirst()) {
            XCTAssertEqual(pair.0.end, pair.1.start, accuracy: 0.0001)
        }
    }

    func testDictationLongerThanTwoHoursImportsButOrdinaryMediaDoesNot() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let source = root.appendingPathComponent("Diktat.caf")
        try writeCAF(source)
        let archive = try MeetingArchive(root: root.appendingPathComponent("Archiv"))
        let log = try RecordingConsentGate(start: own()).log
        let live = MeetingArchive.LiveImport(consent: log, live: nil, segments: [], notes: nil, kind: .dictation)
        let doc = try await archive.importMedia(source, duration: 10_000, live: live)
        XCTAssertEqual(doc.duration, 10_000)
        do {
            _ = try await archive.importMedia(source, duration: 10_000)
            XCTFail("Dateiimport behält seine Grenze")
        } catch { guard case VoiceError.invalid = error else { return XCTFail("\(error)") } }
        var gate = try RecordingConsentGate(start: own())
        try gate.requestJoin(at: 100)
        try gate.confirmJoin(joined(at: 100))
        let converted = MeetingArchive.LiveImport(consent: gate.log, live: nil, segments: [], notes: nil, kind: .meeting)
        let meeting = try await archive.importMedia(source, duration: 10_000, live: converted)
        XCTAssertEqual(meeting.kind, .meeting)
        XCTAssertEqual(meeting.consent?.records.count, 2)
    }

    func testArchiveRejectsMeetingWithoutProofAndDictationWithWrongKind() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let source = root.appendingPathComponent("Diktat.caf")
        try writeCAF(source)
        let archive = try MeetingArchive(root: root.appendingPathComponent("Archiv"))
        for log in [ConsentLog(), try RecordingConsentGate(start: own()).log] {
            do {
                _ = try await archive.importMedia(source, duration: 600,
                    live: .init(consent: log, live: nil, segments: [], notes: nil, kind: .meeting))
                XCTFail("Ohne Besprechungsnachweis darf kein Besprechungsdokument entstehen")
            } catch { guard case VoiceError.invalid = error else { return XCTFail("\(error)") } }
        }
        let documents = try await archive.list()
        XCTAssertTrue(documents.isEmpty)
    }
}

@MainActor
private final class FixtureRecognizer: LivePCMRecognizer, TranscriptionSliceRecognizer {
    var onRefined: ((LiveRefinementRange, [LiveSegment]) -> Void)?
    var liveStarts: [Int64] = []
    var liveFrames = 0
    var finalOffsets: [Double] = []
    var finalFrames: Int64 = 0
    var stopped = false
    var cancelDuringRecognition = false
    let source: URL?
    init(source: URL?) { self.source = source }

    func enqueue(_ chunk: LiveChunk) {
        XCTAssertFalse(stopped)
        XCTAssertFalse(chunk.samples.isEmpty)
        XCTAssertTrue(chunk.samples.allSatisfy { $0 == 0.1 })
        liveStarts.append(chunk.startFrame)
        liveFrames += chunk.samples.count
        onRefined?(LiveRefinementRange(start: chunk.start, end: chunk.end), [LiveSegment(id: "fixture-\(chunk.startFrame)", start: chunk.start, end: chunk.end,
            text: "Eigene Stimme ab Frame \(chunk.startFrame)", refined: true)])
    }

    func stop() async { stopped = true }

    func recognize(offset: Double, end: Double) async throws -> [MeetingSegment] {
        finalOffsets.append(offset)
        if cancelDuringRecognition {
            withUnsafeCurrentTask { $0?.cancel() }
            return []
        }
        let file = try AVAudioFile(forReading: XCTUnwrap(source))
        file.framePosition = Int64(offset * 16_000)
        let count = AVAudioFrameCount((end - offset) * 16_000)
        let buffer = try XCTUnwrap(AVAudioPCMBuffer(pcmFormat: file.processingFormat, frameCapacity: count))
        try file.read(into: buffer, frameCount: count)
        XCTAssertEqual(buffer.frameLength, count)
        XCTAssertGreaterThan(abs(buffer.floatChannelData![0][0]), 0.09)
        finalFrames += Int64(buffer.frameLength)
        return [MeetingSegment(index: 0, start: 0, end: end - offset,
                               text: "Nachtranskription Abschnitt \(Int(offset / 30))")]
    }
}
