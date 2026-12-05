"""Offline target-membership contracts for the Stand v2 dependency closure."""
import hashlib
import pathlib
import re
import runpy
import unittest
from unittest.mock import patch


ROOT = pathlib.Path(__file__).resolve().parents[1]
REQUIRED = {
    f"VoiceCore/Sources/VoiceCore/{name}.swift"
    for name in (
        "LiveMeeting", "LiveStandV2", "LiveStandApply", "LiveStandCanonical",
        "LiveStandText", "LiveStandMigration",
    )
}
TARGETS = ("VoicePhone", "VoiceWatch", "VoiceShare")
PHONE_REQUIRED = {f"VoiceCore/Sources/VoiceCore/{name}.swift" for name in
                  ("LiveStandRuntime", "LiveMeetingSession", "LiveStandDisplay")}


def uid(name):
    return hashlib.sha1(name.encode()).hexdigest()[:24].upper()


class LiveStandProjectTests(unittest.TestCase):
    def test_generator_includes_dependencies_in_each_live_meeting_target(self):
        # Inspect the real generator graph without changing any project files.
        with patch.object(pathlib.Path, "write_bytes"), patch.object(pathlib.Path, "mkdir"):
            objects = runpy.run_path(str(ROOT / "scripts/generate_project.py"))["objects"]
        for target in TARGETS:
            with self.subTest(target=target):
                phase = objects[uid(target + "sources")]
                paths = [objects[objects[entry]["fileRef"]]["path"] for entry in phase["files"]]
                required = REQUIRED | (PHONE_REQUIRED if target == "VoicePhone" else set())
                self.assertTrue(required.issubset(paths), required.difference(paths))
                self.assertTrue(REQUIRED.issubset(paths), REQUIRED.difference(paths))
                for path in required:
                    self.assertEqual(paths.count(path), 1)
                    self.assertTrue((ROOT / path).is_file())

    def test_checked_in_project_has_dependency_build_files_in_each_target(self):
        project = (ROOT / "LocalVoice.xcodeproj/project.pbxproj").read_text(encoding="utf-8")
        for target in TARGETS:
            with self.subTest(target=target):
                phase = re.search(r'"' + uid(target + "sources") + r'" = \{ ([^{}]*)\}', project)
                self.assertIsNotNone(phase)
                for path in REQUIRED | (PHONE_REQUIRED if target == "VoicePhone" else set()):
                    build_id = uid(target + path)
                    self.assertEqual(phase.group(1).count('"' + build_id + '"'), 1, path)
                    self.assertIn(
                        f'"{build_id}" = {{ "isa" = "PBXBuildFile"; "fileRef" = "{uid(path)}"; }}',
                        project,
                    )
                    self.assertIn(f'"path" = "{path}";', project)


if __name__ == "__main__":
    unittest.main()
