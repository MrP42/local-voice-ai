"""Audio ownership wiring; mutations are local to the function under test."""
import pathlib
import hashlib
import runpy
import unittest
from unittest.mock import patch

from test_dictation_contracts import assert_membership

ROOT = pathlib.Path(__file__).resolve().parents[1]


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


def body(source, signature):
    opening = source.index("(", source.index(signature))
    end = opening + 1
    depth = 1
    while depth:
        depth += (source[end] == "(") - (source[end] == ")")
        end += 1
    start = source.index("{", end)
    depth = 1
    end = start + 1
    while depth:
        depth += (source[end] == "{") - (source[end] == "}")
        end += 1
    return source[start + 1:end - 1]


RECORDERS = [
    ("Shared/CaptureController.swift", "func start()", ".voiceNote", "AVAudioRecorder("),
    ("iPhone/Assistant/AssistantListener.swift", "func start(", ".assistant", "try await run("),
    ("iPhone/BookTalk/BookTalkListener.swift", "func start(", ".bookTalk", "try await run("),
    ("iPhone/LiveMeeting/LiveMeetingModel.swift", "func start(title:", "flow.gate.kind == .dictation ? .dictation : .liveMeeting", "reserveCapture"),
]
PLAYERS = [
    ("Shared/VoiceModel.swift", "private func startOriginalPlayback("),
    ("Shared/VoiceModel.swift", "func previewPhonon("),
    ("Shared/VoiceModel.swift", "func speak("),
    ("Shared/VoiceModel.swift", "func previewVoice("),
    ("iPhone/BookTalk/BookTalkSpeaker.swift", "private static func activatePlayback()"),
    ("iPhone/Library/LibraryPlayback.swift", "private func activateSession()"),
]


def check_recording(t, source, signature, owner, effect):
    target = body(source, signature)
    t.assertIn("AudioSessionCoordinator.shared.acquire(" + owner + ")", target)
    t.assertLess(target.index("AudioSessionCoordinator.shared.acquire("), target.index(effect))


def check_playback(t, source, signature):
    target = body(source, signature)
    t.assertIn("AudioSessionCoordinator.shared.preparePlayback()", target)
    t.assertNotIn("setCategory(", target)
    t.assertNotIn("setActive(", target)


class AudioSessionContracts(unittest.TestCase):
    def test_coordinator_guards_are_bound_to_actual_session_mutations(self):
        source = read("Shared/AudioSessionCoordinator.swift")
        probes = [
            ("func preparePlayback()", "guard !ownership.preservesRecordingSession else { return }", "try session.setCategory"),
            ("func prepareRecording(", "try ownership.require(lease)", "try session.setCategory"),
            ("func deactivate(", "guard (try? ownership.require(lease)) != nil else { return }", "try? AVAudioSession.sharedInstance().setActive(false"),
        ]
        for signature, guard, effect in probes:
            def check(text):
                target = body(text, signature)
                self.assertIn(guard, target)
                self.assertLess(target.index(guard), target.index(effect))
            with self.subTest(function=signature):
                check(source)
                target = body(source, signature)
                broken = source.replace(target, target.replace(guard, ""), 1) + "\n" + target
                with self.assertRaises(AssertionError):
                    check(broken)

    def test_target_membership_for_phone_and_watch(self):
        with patch.object(pathlib.Path, "write_bytes"), patch.object(pathlib.Path, "mkdir"):
            objects = runpy.run_path(str(ROOT / "scripts/generate_project.py"))["objects"]
        project = read("LocalVoice.xcodeproj/project.pbxproj")
        required = ["Shared/AudioSessionCoordinator.swift", "VoiceCore/Sources/VoiceCore/AudioSessionOwnership.swift"]
        for target in ("VoicePhone", "VoiceWatch"):
            assert_membership(self, objects, project, target, required)
            for path in required:
                build_id = hashlib.sha1((target + path).encode()).hexdigest()[:24].upper()
                with self.assertRaises(AssertionError):
                    assert_membership(self, objects, project.replace('"' + build_id + '"', '"MISSING"'), target, required)

    def test_recording_ownership_before_effects_and_counterprobes(self):
        for path, signature, owner, effect in RECORDERS:
            with self.subTest(path=path):
                source = read(path)
                check_recording(self, source, signature, owner, effect)
                target = body(source, signature)
                broken = source.replace(target, target.replace("AudioSessionCoordinator.shared.acquire(", "bypass("), 1)
                # The original call elsewhere must not rescue the broken target.
                broken += "\n" + target
                with self.assertRaises(AssertionError):
                    check_recording(self, broken, signature, owner, effect)

    def test_playback_routes_through_non_disruptive_coordinator(self):
        for path, signature in PLAYERS:
            with self.subTest(path=path, function=signature):
                source = read(path)
                check_playback(self, source, signature)
                target = body(source, signature)
                broken = source.replace(target, target.replace("AudioSessionCoordinator.shared.preparePlayback()", "bypass()"), 1) + "\n" + target
                with self.assertRaises(AssertionError):
                    check_playback(self, broken, signature)

    def test_voice_note_releases_lease_on_each_completion_path(self):
        source = read("Shared/CaptureController.swift")
        probes = [
            ("func start()", "self.audioLease", "self.blockReason = error", "} catch {"),
            ("func stop()", "audioLease", "saveRecording(finishedAt:", "recorder?.stop()"),
            ("func audioRecorderDidFinishRecording(", "self.audioLease", "self.saveRecording()", "guard self.recorder === callback.recorder else { return }"),
        ]
        for signature, lease, following, preceding in probes:
            with self.subTest(function=signature):
                required = "AudioSessionCoordinator.shared.release(" + lease + ")"

                def check(text):
                    target = body(text, signature)
                    self.assertIn(required, target)
                    self.assertLess(target.index(preceding), target.index(required))
                    self.assertLess(target.index(required), target.index(following))

                check(source)
                target = body(source, signature)
                # Remove only this release; other methods and the original body
                # outside the target method must not satisfy the check.
                self.assertEqual(target.count(required), 1)
                broken = source.replace(target, target.replace(required, "", 1), 1) + "\n" + target
                with self.assertRaises(AssertionError):
                    check(broken)

    def test_audio_session_mutations_are_centralized(self):
        # Nur Quellen des Repos: Vendor/ (nachgeladene Fremdquellen) und Bauordner stehen in .gitignore und liegen
        # nur auf eingerichteten Rechnern; dort darf fremder Code die Prüfung des App-Codes nicht rot färben.
        outside = {"Tests", "Vendor", "DerivedData", ".build", "build"}
        checked = 0
        for path in ROOT.rglob("*.swift"):
            if outside.intersection(path.relative_to(ROOT).parts) or path.name == "AudioSessionCoordinator.swift":
                continue
            checked += 1
            self.assertNotRegex(path.read_text(encoding="utf-8"), r"\.setCategory\(|(?:session|audio|AVAudioSession\.sharedInstance\(\))\.setActive\(", str(path))
        self.assertGreater(checked, 50, "Die Prüfung muss die App-Quellen erreichen")

    def test_live_capture_requires_lease_on_start_resume_and_tap(self):
        source = read("iPhone/LiveMeeting/LiveCapture.swift")
        for signature in ("private func startPipeline(", "func resume()", "private func installTapAndStart()"):
            target = body(source, signature)
            self.assertIn("AudioSessionCoordinator.shared", target)
            broken = source.replace(target, target.replace("AudioSessionCoordinator.shared", "Bypass"), 1) + target
            with self.assertRaises(AssertionError):
                self.assertIn("AudioSessionCoordinator.shared", body(broken, signature))

    def test_ownership_spans_complete_live_model_lifecycle(self):
        source = read("iPhone/LiveMeeting/LiveMeetingModel.swift")
        def check(text):
            start = body(text, "func start(title:")
            self.assertIn("AudioSessionCoordinator.shared.deactivate(audioLease)", start)
            self.assertIn("AudioSessionCoordinator.shared.release(audioLease)", start)
            self.assertLess(start.index("AudioSessionCoordinator.shared.acquire("), start.index("Self.activeId = id"))
            self.assertLess(start.index("AudioSessionCoordinator.shared.acquire("), start.index("await "))
            self.assertGreater(start.index("AudioSessionCoordinator.shared.release(audioLease)"), start.index("await MeetingLibrary.shared.releaseCapture(id)"))
            self.assertLess(start.index("AudioSessionCoordinator.shared.deactivate(audioLease)"), start.index("AudioSessionCoordinator.shared.release(audioLease)"))
            self.assertGreater(start.index("AudioSessionCoordinator.shared.deactivate(audioLease)"), start.index("await MeetingLibrary.shared.releaseCapture(id)"))
            stop = body(text, "func stop()")
            self.assertIn("AudioSessionCoordinator.shared.deactivate(audioLease)", stop)
            self.assertIn("AudioSessionCoordinator.shared.release(audioLease)", stop)
            self.assertGreater(stop.index("AudioSessionCoordinator.shared.deactivate(audioLease)"), stop.index("await flow.complete("))
            self.assertGreater(stop.index("AudioSessionCoordinator.shared.deactivate(audioLease)"), stop.index("self.capture = nil"))
            self.assertLess(stop.index("AudioSessionCoordinator.shared.deactivate(audioLease)"), stop.index("AudioSessionCoordinator.shared.release(audioLease)"))
            self.assertGreater(stop.index("AudioSessionCoordinator.shared.release(audioLease)"), stop.index("await flow.complete("))
            self.assertLess(stop.index("AudioSessionCoordinator.shared.release(audioLease)"), stop.index("phase = .finished"))
            for signature in ("func pause()", "func minimize()", "func requestJoin()", "func requestScopeChange("):
                self.assertNotIn(".release(", body(text, signature))
        check(source)
        # Capture teardown must leave the session active until the model has
        # finished transcription/adoption, otherwise playback joins an inactive session.
        capture = read("iPhone/LiveMeeting/LiveCapture.swift")
        capture_teardown = body(capture, "private func teardown(")
        def check_teardown(text):
            self.assertNotIn(".deactivate(", body(text, "private func teardown("))
        check_teardown(capture)
        broken_capture = capture.replace(capture_teardown, capture_teardown + "AudioSessionCoordinator.shared.deactivate(audioLease)", 1) + "\n" + capture_teardown
        with self.assertRaises(AssertionError):
            check_teardown(broken_capture)
        for signature in ("func start(title:", "func stop()"):
            target = body(source, signature)
            for operation in ("release", "deactivate"):
                broken = source.replace(target, target.replace("AudioSessionCoordinator.shared." + operation + "(audioLease)", "bypass()"), 1) + "\n" + target
                with self.assertRaises(AssertionError):
                    check(broken)

    def test_listener_taps_and_teardown_use_ownership(self):
        for path in ("iPhone/Assistant/AssistantListener.swift", "iPhone/BookTalk/BookTalkListener.swift"):
            source = read(path)
            for signature, required in (("private func installTapAndStart()", "try AudioSessionCoordinator.shared.require(audioLease)"),
                                        ("private func teardown(", "AudioSessionCoordinator.shared.release(audioLease)")):
                def check(text):
                    target = body(text, signature)
                    self.assertIn(required, target)
                    if "installTapAndStart" in signature:
                        self.assertLess(target.index(required), target.index("tap.install(on: engine)"))
                    else:
                        self.assertGreater(target.index(required), target.index("engine.stop()"))
                        self.assertGreater(target.index(required), target.index("await "))
                        self.assertLess(target.index(required), target.index("preparePlayback()"))
                check(source)
                target = body(source, signature)
                broken = source.replace(target, target.replace(required, "bypass()"), 1) + "\n" + target
                with self.assertRaises(AssertionError):
                    check(broken)


if __name__ == "__main__":
    unittest.main()
