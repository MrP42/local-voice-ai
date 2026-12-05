"""Offline wiring guards; Swift behavior is covered by MeetingDetailTests on Mac."""
import hashlib
import pathlib
import re
import runpy
import unittest
from unittest.mock import patch

ROOT = pathlib.Path(__file__).resolve().parents[1]


def uid(name):
    return hashlib.sha1(name.encode()).hexdigest()[:24].upper()


def membership(test, objects, project, target, path):
    phase = objects[uid(target + "sources")]
    paths = [objects[objects[item]["fileRef"]]["path"] for item in phase["files"]]
    test.assertEqual(paths.count(path), 1)
    checked_in = re.search(r'"' + uid(target + "sources") + r'" = \{ ([^{}]*)\}', project)
    test.assertIsNotNone(checked_in)
    test.assertEqual(checked_in.group(1).count('"' + uid(target + path) + '"'), 1)
    test.assertIn(
        f'"{uid(target + path)}" = {{ "isa" = "PBXBuildFile"; "fileRef" = "{uid(path)}"; }}',
        project,
    )


class MeetingDetailContracts(unittest.TestCase):
    def test_core_is_linked_in_every_target_that_builds_meetings(self):
        project = (ROOT / "LocalVoice.xcodeproj/project.pbxproj").read_text("utf-8")
        with patch.object(pathlib.Path, "write_bytes"), patch.object(pathlib.Path, "mkdir"):
            objects = runpy.run_path(str(ROOT / "scripts/generate_project.py"))["objects"]
        path = "VoiceCore/Sources/VoiceCore/MeetingDetail.swift"
        self.assertIn('"path" = "' + path + '"', project)
        targets = []
        for obj in objects.values():
            if obj.get("isa") != "PBXNativeTarget":
                continue
            target = obj["name"]
            phase = objects.get(uid(target + "sources"), {})
            paths = [objects[objects[item]["fileRef"]]["path"] for item in phase.get("files", [])]
            if "VoiceCore/Sources/VoiceCore/Meetings.swift" in paths:
                targets.append(target)
                membership(self, objects, project, target, path)
                with self.assertRaises(AssertionError):
                    membership(self, objects, project.replace('"' + uid(target + path) + '"', '"MISSING"'), target, path)
        self.assertEqual(targets, ["VoicePhone"])

    def test_questions_use_existing_gate_and_recheck_document(self):
        source = (ROOT / "iPhone/MeetingLibrary.swift").read_text("utf-8")
        self.assertIn("func askQuestion(", source)
        question = source.split("func askQuestion(", 1)[1].split("\n    func ", 1)[0]
        for required in ("ModelGate.open", "loadModelConsents", "MeetingQuestions.answer",
                         "archive.load", "transcriptVersion", "consent"):
            self.assertIn(required, question)

    def test_delete_cancels_questions_and_revokes_before_archive_delete(self):
        source = (ROOT / "iPhone/MeetingLibrary.swift").read_text("utf-8")
        delete = source.split("func delete(_ id:", 1)[1].split("\n    func ", 1)[0]
        for required in ("questionTasks[id]", "task.cancel()", "await task.result",
                         "revokeAll(subjectId: id.uuidString)"):
            self.assertIn(required, delete)
            self.assertLess(delete.index(required), delete.index("archive.delete(id)"))
        question = source.split("func askQuestion(", 1)[1].split("\n    func ", 1)[0]
        for required in ("questionTasks[id]", "withTaskCancellationHandler", "deleting.contains(id)",
                         "beforeSend:", "current.consent", "Task.checkCancellation()"):
            self.assertIn(required, question)

    def test_answers_require_claims_and_version_bound_citations(self):
        source = (ROOT / "VoiceCore/Sources/VoiceCore/MeetingDetail.swift").read_text("utf-8")
        validation = source.split("public static func validate(", 1)[1].split("private static func containsQuote", 1)[0]
        for required in ("reply.claims", "e.transcriptVersion == version", "cited", "containsQuote"):
            self.assertIn(required, validation)
        self.assertNotIn("keywords(", validation)
        self.assertNotIn("isSubset", validation)

    def test_quote_normalization_never_discards_all_punctuation(self):
        source = (ROOT / "VoiceCore/Sources/VoiceCore/MeetingDetail.swift").read_text("utf-8")
        matching = source.split("private static func containsQuote", 1)[1].split("private static func keywords", 1)[0]
        self.assertNotIn("CharacterSet.punctuationCharacters", matching)

    def test_only_user_assigned_names_reach_verified_name_and_export(self):
        source = (ROOT / "VoiceCore/Sources/VoiceCore/MeetingDetail.swift").read_text("utf-8")
        verified = source.split("func verifiedSpeakerName(", 1)[1].split("private func", 1)[0]
        self.assertIn("speakerNameAssignments", verified)
        self.assertNotIn("hasSelfIntroduction", verified)
        document = (ROOT / "VoiceCore/Sources/VoiceCore/Meetings.swift").read_text("utf-8")
        self.assertIn("suggestedSpeakerNames", document)
        self.assertIn("doc.verifiedSpeakerName(for:", document)

    def test_player_reuses_original_player(self):
        source = (ROOT / "Shared/VoiceModel.swift").read_text("utf-8")
        for required in ("func playMeetingOriginal(", "func seekOriginalPlayback(",
                         "func setOriginalPlaybackRate(", "player.enableRate = true"):
            self.assertIn(required, source)


if __name__ == "__main__":
    unittest.main()
