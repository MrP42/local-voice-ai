"""Offline wiring contracts; Swift behavior and audio execution need the Mac gate."""
import hashlib
import pathlib
import re
import runpy
import unittest
from unittest.mock import patch

ROOT = pathlib.Path(__file__).resolve().parents[1]
CORE = "VoiceCore/Sources/VoiceCore/RecordingConsentGate.swift"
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
    def test_target_membership_with_counterexample(self):
        with patch.object(pathlib.Path, "write_bytes"), patch.object(pathlib.Path, "mkdir"):
            objects = runpy.run_path(str(ROOT / "scripts/generate_project.py"))["objects"]
        project = read("LocalVoice.xcodeproj/project.pbxproj")
        for target in ("VoicePhone", "VoiceWatch", "VoiceShare"):
            required = [CORE, MODEL] if target == "VoicePhone" else [CORE]
            assert_membership(self, objects, project, target, required)
            broken = dict(objects)
            phase_id = uid(target + "sources")
            broken[phase_id] = dict(objects[phase_id], files=[
                item for item in objects[phase_id]["files"] if item != uid(target + CORE)
            ])
            with self.assertRaises(AssertionError):
                assert_membership(self, broken, project, target, required)
            with self.assertRaises(AssertionError):
                assert_membership(self, objects, project.replace('"' + uid(target + CORE) + '"', '"MISSING"'), target, required)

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
        self.assertIn("while doc.nextOffset < doc.duration", library)
        self.assertIn("min(doc.nextOffset + 30, doc.duration)", library)
        self.assertIn("CPULocalProviders.shared.transcribeSlice", library)
        self.assertIn("doc = try await archive.load(doc.id)", library)
        archive = read("VoiceCore/Sources/VoiceCore/Meetings.swift")
        self.assertIn("live?.consent.allowsOriginalSize(bytes)", archive)

    def test_join_stops_audio_before_consent_and_saves_before_resume(self):
        model = read("iPhone/LiveMeeting/LiveMeetingModel.swift")
        join = model.split("func requestJoin()", 1)[1].split("func confirmJoin", 1)[0]
        self.assertLess(join.index("capture?.pause()"), join.index("requestJoin(at:"))
        confirm = model.split("func confirmJoin", 1)[1].split("var audioPosition:", 1)[0]
        self.assertLess(confirm.index("confirmingJoin(record)"), confirm.index("try await save()"))
        self.assertLess(confirm.index("try await save()"), confirm.index("resume()"))
        self.assertLess(confirm.index("try await save()"), confirm.index("consentGate = candidate"))
        self.assertIn("consentGate?.canRecord == true", model)
        self.assertIn("s.kind = kind", model)
        self.assertIn("consent = before.log; kind = before.kind", confirm)
        gate = read(CORE).split("public func confirmingJoin", 1)[1]
        self.assertLess(gate.index("try await persist(candidate)"), gate.index("return candidate"))
        library = read("iPhone/MeetingLibrary.swift")
        recovery = library.split("func recoverLive()", 1)[1].split("#if DEBUG", 1)[0]
        self.assertIn("LiveMeetingModel.abandoned()", recovery)
        self.assertIn("await importLive(url, session)", recovery)
        self.assertIn("JSONDecoder().decode(SessionFile.self", model)
        self.assertIn("var kind: MeetingKind? = nil", model)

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
        self.assertIn("await stop()", model.split("private func storageLimitReached", 1)[1])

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
