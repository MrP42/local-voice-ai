import XCTest
import AVFoundation
@testable import VoiceCore

final class DictationTests: XCTestCase {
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
        let size = try XCTUnwrap(source.resourceValues(forKeys: [.fileSizeKey]).fileSize)
        let folder = root.appendingPathComponent("Archiv"), id = UUID()
        let archive = try MeetingArchive(root: folder, quota: size)
        let budget = try await archive.reserveCapture(id, freeBytes: 512 * 1024 * 1024)
        XCTAssertEqual(budget.originalBytes, size)
        XCTAssertTrue(budget.allows(audioBytes: 0, nextBytes: 2, freeBytes: 512 * 1024 * 1024))
        XCTAssertFalse(budget.allows(audioBytes: size, nextBytes: 2, freeBytes: Int.max))
        XCTAssertFalse(budget.allows(audioBytes: 0, nextBytes: 2, freeBytes: size))
        XCTAssertFalse(budget.allows(audioBytes: 0, nextBytes: 2,
                                    freeBytes: size + RecordingStorageBudget.safetyBytes + 1))
        XCTAssertFalse(budget.allows(audioBytes: 0, nextBytes: 2,
                                    freeBytes: 512 * 1024 * 1024, metadataBytes: Int.max))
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

    func testBudgetStopsPCMBeforeReservedSizeAndResultCanBeArchived() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let archive = try MeetingArchive(root: root.appendingPathComponent("Archiv"), quota: 128 * 1024)
        let id = UUID(), free = 512 * 1024 * 1024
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
        var audioBytes = 0, stopped = false
        for _ in 0..<10 {
            guard budget.allows(audioBytes: audioBytes, nextBytes: 32_000, freeBytes: free) else {
                stopped = true; break
            }
            try file?.write(from: buffer)
            audioBytes += 32_000
        }
        file = nil
        XCTAssertTrue(stopped)
        XCTAssertEqual(audioBytes, 64_000)
        let size = try XCTUnwrap(source.resourceValues(forKeys: [.fileSizeKey]).fileSize)
        XCTAssertLessThanOrEqual(size, budget.originalBytes)
        let audio = try AVAudioFile(forReading: source)
        XCTAssertEqual(audio.length, 32_000)
        let live = MeetingArchive.LiveImport(consent: try RecordingConsentGate(start: own()).log,
            live: nil, segments: [], notes: nil, kind: .dictation)
        let doc = try await archive.importMedia(source, duration: 2, live: live, id: id)
        let verified = try await archive.verifyCommitted(id, digest: doc.digest)
        XCTAssertTrue(verified)
    }

    func testUnstartedReservationIsReleasedButActiveStartIsProtected() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let archive = try MeetingArchive(root: root.appendingPathComponent("Archiv"), quota: 128 * 1024)
        let id = UUID(), free = 512 * 1024 * 1024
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
        XCTAssertTrue(gate.log.allowsOriginalSize(2 * 1024 * 1024 * 1024 + 1))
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
        var gate = try RecordingConsentGate(start: own())
        var chunker = LiveChunker(), chunks: [LiveChunk] = []
        var frames: Int64 = 0
        func feed() throws {
            guard gate.canRecord else { return }
            try file?.write(from: buffer)
            chunks += chunker.push(track: "mic", startFrame: frames,
                                   samples: [Float](repeating: 0.1, count: 16_000))
            frames += 16_000
        }
        try feed()
        chunks += chunker.flush()
        try gate.requestJoin(at: 1)
        let before = chunks.count
        for _ in 0..<5 { try feed() }
        do {
            gate = try await gate.confirmingJoin(joined(at: 1)) { _ in
                await Task.yield() // Die Sicherung ist noch ausstehend.
                for _ in 0..<5 { try feed() }
                XCTAssertEqual(file?.length, 16_000)
                XCTAssertEqual(chunks.count, before)
                throw VoiceError.persistence
            }
            XCTFail("Fehlgeschlagene Sicherung darf die Schranke nicht öffnen")
        } catch { guard case VoiceError.persistence = error else { return XCTFail("\(error)") } }
        for _ in 0..<5 { try feed() }
        XCTAssertEqual(frames, 16_000)
        XCTAssertFalse(gate.canRecord)
        let proof = root.appendingPathComponent("nachweis.json")
        gate = try await gate.confirmingJoin(joined(at: 1)) { candidate in
            await Task.yield()
            try feed()
            XCTAssertEqual(frames, 16_000)
            try JSONEncoder().encode(candidate.log).write(to: proof, options: .atomic)
        }
        XCTAssertEqual(try JSONDecoder().decode(ConsentLog.self, from: Data(contentsOf: proof)), gate.log)
        try feed()
        chunks += chunker.flush()
        file = nil
        let reopened = try AVAudioFile(forReading: source)
        XCTAssertEqual(reopened.length, 32_000)
        XCTAssertEqual(chunks.reduce(0) { $0 + $1.samples.count }, 32_000)
        XCTAssertEqual(gate.kind, .meeting)
    }

    func testMeetingStillRequiresStartProofAndKeepsExistingLimit() throws {
        XCTAssertThrowsError(try RecordingConsentGate(start: joined(at: 0)))
        let start = ConsentRecord(confirmedAt: Date(timeIntervalSince1970: 0), channel: .app,
            reason: .start, scopes: [.recording, .transcription], purpose: "Besprechung",
            controller: "Ich", retentionDays: 30)
        var gate = try RecordingConsentGate(start: start)
        XCTAssertEqual(gate.kind, .meeting)
        XCTAssertEqual(gate.log.captureDurationLimit, 2 * 60 * 60 - 0.5)
        XCTAssertFalse(gate.log.allowsOriginalSize(2 * 1024 * 1024 * 1024 + 1))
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

    func testTenMinuteTranscriptFixturePersistsAllChunksAndReopensOnce() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let source = root.appendingPathComponent("Diktat.caf")
        try writeCAF(source, seconds: 600)
        let audio = try AVAudioFile(forReading: source)
        XCTAssertEqual(audio.length, 600 * 16_000)
        let folder = root.appendingPathComponent("Archiv")
        let archive = try MeetingArchive(root: folder)
        let id = UUID(), log = try RecordingConsentGate(start: own()).log
        let live = MeetingArchive.LiveImport(consent: log, live: nil, segments: [], notes: nil,
            startedAt: Date(), kind: .dictation)
        let doc = try await archive.importMedia(source, duration: 600, live: live, id: id)
        for index in 0..<20 {
            let start = Double(index * 30), end = start + 30
            try await archive.appendChunk(id, offset: start, nextOffset: end,
                segments: [.init(index: index, start: start, end: end, text: "Eigene Stimme Abschnitt \(index)")])
        }
        let reopened = try MeetingArchive(root: folder)
        let complete = try await reopened.load(id)
        XCTAssertEqual(complete.kind, .dictation)
        XCTAssertEqual(complete.nextOffset, 600)
        XCTAssertEqual(complete.segments.count, 20)
        XCTAssertEqual(complete.segments.last?.end, 600)
        XCTAssertEqual(complete.consent, log)
        XCTAssertFalse(complete.aiPermitted(complete.segments[0]))
        let replay = try await reopened.importMedia(source, duration: 600, live: live, id: id)
        XCTAssertEqual(replay.id, doc.id)
        let documents = try await reopened.list()
        XCTAssertEqual(documents.count, 1)
        var different = live
        different.kind = .meeting
        do {
            _ = try await reopened.importMedia(source, duration: 600, live: different, id: id)
            XCTFail("Andere Art darf den Wiederanlauf nicht quittieren")
        } catch { guard case VoiceError.conflict = error else { return XCTFail("\(error)") } }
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
