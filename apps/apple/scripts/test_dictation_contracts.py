"""Offline wiring contracts; Swift behavior and audio execution need the Mac gate."""
import hashlib
import pathlib
import re
import runpy
import unittest
from unittest.mock import patch

ROOT = pathlib.Path(__file__).resolve().parents[1]
FLOW = "VoiceCore/Sources/VoiceCore/RecordingFlow.swift"
CORE = "VoiceCore/Sources/VoiceCore/RecordingConsentGate.swift"
TRANSCRIPTION = "VoiceCore/Sources/VoiceCore/TranscriptionFlow.swift"
MODEL = "iPhone/LiveMeeting/DictationModel.swift"


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


def uid(name):
    return hashlib.sha1(name.encode()).hexdigest()[:24].upper()


def assert_membership(test, objects, project, target, required):
    phase = objects[uid(target + "sources")]
    paths = [objects[objects[item]["fileRef"]]["path"] for item in phase["files"]]
    checked_in = re.search(r'"' + uid(target + "sources") + r'" = \{ ([^{}]*)\}', project)
    test.assertIsNotNone(checked_in)
    for path in required:
        test.assertEqual(paths.count(path), 1, (target, path))
        test.assertEqual(checked_in.group(1).count('"' + uid(target + path) + '"'), 1)
        test.assertTrue((ROOT / path).is_file())
        test.assertIn(
            f'"{uid(target + path)}" = {{ "isa" = "PBXBuildFile"; "fileRef" = "{uid(path)}"; }}',
            project,
        )


def assert_unlimited_wiring(test, adapter, model, capture, core):
    test.assertNotIn("record(forDuration:", adapter)
    test.assertIn("maximumDuration: log.captureDurationLimit", model)
    test.assertIn("maximumDuration.map", capture)
    test.assertIn("?? AVAudioFramePosition.max", capture)
    test.assertIn("records.first?.reason == .ownVoice ? nil :", core)


class DictationContracts(unittest.TestCase):
    def test_recording_byte_contracts_are_independent_of_platform_int_width(self):
        core = read(CORE)
        self.assertIn("allowsOriginalSize(_ bytes: Int64)", core)
        self.assertIn("Int64(2) << 30", core)
        for field in ("originalBytes", "headerBytes", "safetyBytes"):
            self.assertRegex(core, rf"let {field}: Int64")
        for argument in ("audioBytes", "nextBytes", "freeBytes", "metadataBytes"):
            self.assertIn(f"{argument}: Int64", core)
        archive = read("VoiceCore/Sources/VoiceCore/Meetings.swift")
        self.assertIn("quota: Int64 = Int64(4) << 30", archive)
        self.assertIn("decode(Int64.self, forKey: .bytes)", archive)
        intake = read("VoiceCore/Sources/VoiceCore/MeetingIntake.swift")
        self.assertIn("byteCount(of url: URL) throws -> Int64?", intake)
        self.assertIn("(attributes[.size] as? NSNumber)?.int64Value", intake)
        self.assertNotIn(".fileSizeKey", archive)
        capture = read("iPhone/LiveMeeting/LiveCapture.swift")
        self.assertNotIn("free.intValue", capture)
        self.assertNotIn("Int(writtenFrames) * 2", capture)
        self.assertIn("Int64(forFile.frameLength) * 2", capture)

    def test_file_storage_and_transfer_sizes_use_64_bit_values(self):
        for path, declarations in {
            "VoiceCore/Sources/VoiceCore/MeetingIntake.swift": ("let bytes: Int64", "Int64(2) << 30"),
            "VoiceCore/Sources/VoiceCore/StorageInventory.swift": ("var totalBytes: Int64", "throws -> Int64"),
            "VoiceCore/Sources/VoiceCore/Store.swift": ("limit: Int64", "temporaryLimit: Int64"),
            "VoiceCore/Sources/VoiceCore/Chunks.swift": ("let byteCount: Int64", "() throws -> Int64"),
            "VoiceCore/Sources/VoiceCore/AudioDownload.swift": ("totalBytes: Int64", "partialBytes: Int64"),
            "VoiceCore/Sources/VoiceCore/AudioOffload.swift": ("bytes: Int64", "localSizes: [Int64?]"),
            "VoiceCore/Sources/VoiceCore/LibrarySyncModel.swift": ("size: Int64", "audioBytes: Int64"),
            "iPhone/Library/AudioDownloads.swift": ("done: [String: Int64]", "UInt64(Int64(index) * chunkPlainBytes)"),
            "iPhone/Library/LibraryViews.swift": ("fraction(_ done: Int64, _ total: Int64)",),
        }.items():
            with self.subTest(path=path):
                source = read(path)
                for declaration in declarations:
                    self.assertIn(declaration, source)

    def test_binary_words_and_position_cap_fit_watch_int_width(self):
        source = read("VoiceCore/Sources/VoiceCore/MeetingProcessing.swift")
        self.assertIn("func rawWord(_ offset: Int, little: Bool = false) -> UInt32?", source)
        self.assertIn("Int(exactly: $0)", source)
        source = read("VoiceCore/Sources/VoiceCore/LiveTranslation.swift")
        self.assertNotIn("let cap = 1 << 50", source)
        self.assertIn("Double(Self.cap)", source)

    def test_target_membership_with_counterexample(self):
        with patch.object(pathlib.Path, "write_bytes"), patch.object(pathlib.Path, "mkdir"):
            objects = runpy.run_path(str(ROOT / "scripts/generate_project.py"))["objects"]
        project = read("LocalVoice.xcodeproj/project.pbxproj")
        for target in ("VoicePhone", "VoiceWatch", "VoiceShare"):
            required = [CORE, FLOW, MODEL] if target == "VoicePhone" else [CORE, FLOW]
            assert_membership(self, objects, project, target, required + ([TRANSCRIPTION] if target == "VoicePhone" else []))
            for removed in (CORE, FLOW):
                broken = dict(objects)
                phase_id = uid(target + "sources")
                broken[phase_id] = dict(objects[phase_id], files=[
                    item for item in objects[phase_id]["files"] if item != uid(target + removed)
                ])
                with self.assertRaises(AssertionError):
                    assert_membership(self, broken, project, target, required)
                with self.assertRaises(AssertionError):
                    assert_membership(self, objects, project.replace('"' + uid(target + removed) + '"', '"MISSING"'), target, required)

    def test_dictation_reuses_capture_and_has_no_duration_argument(self):
        adapter = read(MODEL)
        self.assertIn("LiveMeetingModel", adapter)
        self.assertIn("startDictation(", adapter)
        self.assertNotIn("AVAudioRecorder", adapter)
        model = read("iPhone/LiveMeeting/LiveMeetingModel.swift")
        self.assertIn("kind: session.kind", read("iPhone/MeetingLibrary.swift"))
        capture = read("iPhone/LiveMeeting/LiveCapture.swift")
        core = read(CORE)
        assert_unlimited_wiring(self, adapter, model, capture, core)
        with self.assertRaises(AssertionError):
            assert_unlimited_wiring(self, adapter, model.replace(
                "maximumDuration: log.captureDurationLimit", "maximumDuration: 30"
            ), capture, core)
        with self.assertRaises(AssertionError):
            assert_unlimited_wiring(self, adapter, model, capture, core.replace(
                "records.first?.reason == .ownVoice ? nil :", "records.first?.reason == .ownVoice ? 30 :"
            ))
        self.assertIn("record(forDuration: 30)", read("Shared/CaptureController.swift"))
        library = read("iPhone/MeetingLibrary.swift")
        self.assertIn("while offset < duration", read(TRANSCRIPTION))
        self.assertIn("min(offset + 30, duration)", read(TRANSCRIPTION))
        self.assertIn("CPULocalProviders.shared.transcribeSlice", library)
        self.assertIn("doc = try await archive.load(doc.id)", library)
        archive = read("VoiceCore/Sources/VoiceCore/Meetings.swift")
        self.assertIn("live?.consent.allowsOriginalSize(bytes)", archive)

    def test_join_stops_audio_before_consent_and_saves_before_resume(self):
        model = read("iPhone/LiveMeeting/LiveMeetingModel.swift")
        join = model.split("func requestJoin()", 1)[1].split("func confirmJoin", 1)[0]
        self.assertLess(join.index("capture?.pause()"), join.index("requestJoin(at:"))
        confirm = model.split("func confirmJoin", 1)[1].split("var audioPosition:", 1)[0]
        flow = read(FLOW)
        self.assertIn("await flow.confirmJoin(record", confirm)
        self.assertIn("try await save()", confirm)
        self.assertIn("settled:", confirm)
        self.assertIn("stop: { await self.stop() }", confirm)
        self.assertIn("flow?.gate.canRecord == true", model)
        self.assertIn("s.kind = kind", model)
        self.assertLess(flow.index("try await gate.confirmingJoin(record, persist: persist)"), flow.index("gateValue = candidate"))
        gate = read(CORE).split("public func confirmingJoin", 1)[1]
        self.assertLess(gate.index("try await persist(candidate)"), gate.index("return candidate"))
        self.assertLess(flow.index("await settled(gate, failure)"), flow.index("await stopForStorageLimit(stop)"))
        capture = read("iPhone/LiveMeeting/LiveCapture.swift")
        self.assertIn("flow: flow", model)
        self.assertIn("flow.processPCM(", capture)
        self.assertIn("await flow.complete(", model)
        library = read("iPhone/MeetingLibrary.swift")
        recovery = library.split("func recoverLive()", 1)[1].split("#if DEBUG", 1)[0]
        self.assertIn("LiveMeetingModel.abandoned()", recovery)
        self.assertIn("await importLive(url, session)", recovery)
        self.assertIn("JSONDecoder().decode(SessionFile.self", model)
        self.assertIn("typealias SessionFile = LiveMeetingSession", model)
        session = read("VoiceCore/Sources/VoiceCore/LiveMeetingSession.swift")
        self.assertIn("public var kind: MeetingKind?", session)
        self.assertIn("decodeIfPresent(MeetingKind.self, forKey: .kind)", session)

    def test_long_dictation_archive_and_recording_budget_are_wired(self):
        archive = read("VoiceCore/Sources/VoiceCore/Meetings.swift")
        self.assertIn("unlimited || live.segments.count <= 20_000", archive)
        self.assertIn("document.consent?.captureDurationLimit == nil", archive)
        self.assertIn("unlimited: doc.consent?.captureDurationLimit == nil", archive)
        self.assertIn("func reserveCapture", archive)
        self.assertIn("reservedBytes(excluding: fixedId)", archive)
        model = read("iPhone/LiveMeeting/LiveMeetingModel.swift")
        self.assertLess(model.index("reserveCapture"), model.index("try await capture.start()"))
        self.assertIn("storageBudget: budget", model)
        self.assertIn("var hint: String? { model.hint }", read(MODEL))
        capture = read("iPhone/LiveMeeting/LiveCapture.swift")
        handle = capture.split("private func handle(", 1)[1].split("private func failLocked", 1)[0]
        self.assertLess(handle.index("storageBudget.allows"), handle.index("try file.write"))
        self.assertIn("storageLimitLocked()", handle)
        self.assertIn("self?.onStorageLimit?()", capture)
        self.assertIn("stopForStorageLimit { await self.stop() }", model.split("private func storageLimitReached", 1)[1])

    def test_import_probe_uses_consented_inbox_and_retries_legacy_fixture(self):
        def check(library):
            probe = library.split("func importProbe()", 1)[1].split("#endif", 1)[0]
            self.assertIn('name.hasPrefix("TEST-")', probe)
            self.assertIn("!$0.requiresMinutesConsent", probe)
            self.assertIn("ConsentRecord(confirmedAt:", probe)
            self.assertIn("channel: .import, reason: .import", probe)
            self.assertIn("scopes: ConsentRecord.Scope.allCases", probe)
            self.assertIn("await deposit(url, from: .files, consent: consent)", probe)
            self.assertNotIn("await importMedia(url)", probe)

        library = read("iPhone/MeetingLibrary.swift")
        check(library)
        for before, after in (
            ('name.hasPrefix("TEST-")', 'true'),
            ("!$0.requiresMinutesConsent", "true"),
            ("scopes: ConsentRecord.Scope.allCases", "scopes: [.recording, .transcription]"),
            ("await deposit(url, from: .files, consent: consent)", "await importMedia(url)"),
        ):
            with self.subTest(removed=before):
                self.assertIn(before, library)
                with self.assertRaises(AssertionError):
                    check(library.replace(before, after))

    def test_transcription_uses_shared_control_and_detects_bypasses(self):
        def check(sources):
            core = sources[TRANSCRIPTION]
            capture = sources["iPhone/LiveMeeting/LiveCapture.swift"]
            model = sources["iPhone/LiveMeeting/LiveMeetingModel.swift"]
            library = sources["iPhone/MeetingLibrary.swift"]
            self.assertIn("ring.append(startFrame: writtenFrames, samples: UnsafeBufferPointer(start: samples", capture)
            self.assertIn("input?.yield(AnalyzerInput(buffer: forAnalyzer))", capture)
            self.assertIn("transcription.enqueue(chunk)", model)
            self.assertIn("transcription.collect(u.finals, into: &segments)", model)
            self.assertIn("await transcription?.stop()", model)
            self.assertIn("recognizer.enqueue(chunk)", core)
            self.assertIn("transcription.onRefined =", model)
            self.assertIn("transcription?.refine(range", model)
            self.assertIn("live.replaceRefined(segments: &segments", core)
            self.assertNotIn("throw CancellationError()", core)
            self.assertIn("segments += finals", core)
            self.assertIn("segments.sort", core)
            self.assertIn("TranscriptionFlow.transcribeRemaining(", library)
            self.assertIn("CPULocalProviders.shared.transcribeSlice", library)
            self.assertIn("while offset < duration", core)
            self.assertIn("try await recognizer.recognize(offset: offset, end: end)", core)
            self.assertIn("offset = try await adopt(result, offset, end)", core)
            loop = core.split("while offset < duration", 1)[1]
            self.assertEqual(loop.count("try Task.checkCancellation()"), 2)
            self.assertNotIn("throw CancellationError()", loop)
            swift = sources["VoiceCore/Tests/VoiceCoreTests/DictationTests.swift"]
            self.assertIn("FixtureRecognizer: LivePCMRecognizer, TranscriptionSliceRecognizer", swift)
            self.assertIn("TranscriptionFlow.transcribeRemaining(", swift)
            self.assertIn("XCTAssertEqual(complete.liveSegments, transcript)", swift)
            self.assertIn("XCTAssertEqual(finalOffsets, stride(from: 0.0, to: 600.0, by: 30).map { $0 })", swift)

        paths = (TRANSCRIPTION, "iPhone/LiveMeeting/LiveCapture.swift",
                 "iPhone/LiveMeeting/LiveMeetingModel.swift", "iPhone/MeetingLibrary.swift",
                 "VoiceCore/Tests/VoiceCoreTests/DictationTests.swift")
        sources = {path: read(path) if (ROOT / path).exists() else "" for path in paths}
        check(sources)
        mutations = (
            (paths[1], "ring.append(startFrame: writtenFrames, samples: UnsafeBufferPointer(start: samples", "removedPCM(start: samples"),
            (paths[1], "input?.yield(AnalyzerInput(buffer: forAnalyzer))", ""),
            (paths[2], "transcription.enqueue(chunk)", ""),
            (TRANSCRIPTION, "recognizer.enqueue(chunk)", ""),
            (TRANSCRIPTION, "while offset < duration {", "while offset < duration { throw CancellationError()"),
        )
        # Die Review-Gegenprobe: beide PCM-Wege entfernt und Endlauf sofort abgebrochen.
        broken = dict(sources)
        for path, before, after in (mutations[0], mutations[1], mutations[-1]):
            broken[path] = broken[path].replace(before, after)
        with self.assertRaises(AssertionError):
            check(broken)
        for path, before, after in mutations:
            with self.subTest(path=path, removed=before):
                self.assertIn(before, sources[path])
                with self.assertRaises(AssertionError):
                    check(dict(sources, **{path: sources[path].replace(before, after)}))

    def test_restart_probe_checks_actual_download_state_before_termination(self):
        ui = read("UITests/VoiceUITests.swift")
        held = ui.split("func testModelDownloadIntentSurvivesProcessRestart()", 1)[1]
        before = held.split("app.terminate()", 1)[0]
        self.assertIn('"phase=downloading;taskID=nil"', before)
        self.assertIn("guard XCTWaiter.wait", before)
        panel = read("iPhone/ModelPanel.swift")
        self.assertIn(".accessibilityValue(record.debugDownloadState)", panel)
        download = read("iPhone/ModelDownloads.swift")
        self.assertIn("#if DEBUG", download.split("var debugDownloadState", 1)[1])


if __name__ == "__main__":
    unittest.main()
