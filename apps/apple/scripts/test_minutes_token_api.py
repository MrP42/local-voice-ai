"""Offline regression tests for SDK-gated Foundation Models token counting (#1238 B4)."""
import pathlib
import runpy
import subprocess
import sys
import unittest
from unittest.mock import patch


ROOT = pathlib.Path(__file__).resolve().parents[1]


class MinutesTokenAPITests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        # Inspect the actual generator without modifying project files or invoking Xcode.
        with patch.object(pathlib.Path, "write_bytes"), patch.object(pathlib.Path, "mkdir"), \
                patch.object(sys, "platform", "win32"):
            cls.generator = runpy.run_path(str(ROOT / "scripts/generate_project.py"))

    def setUp(self):
        self.probe = self.generator["foundation_models_token_api"]
        self.probe.cache_clear()

    def test_windows_never_invokes_tools_or_enables_unknown_symbols(self):
        with patch.object(sys, "platform", "win32"), patch.object(subprocess, "run") as run:
            self.assertFalse(self.probe("iphoneos"))
            run.assert_not_called()

    def test_installed_sdk_must_typecheck_real_prompt_api_with_swift6(self):
        responses = [subprocess.CompletedProcess([], 0, stdout="/SDK\n"),
                     subprocess.CompletedProcess([], 0)]
        with patch.object(sys, "platform", "darwin"), \
                patch.object(subprocess, "run", side_effect=responses) as run:
            self.assertTrue(self.probe("iphoneos"))
            self.assertTrue(self.probe("iphoneos"))
            self.assertEqual(run.call_count, 2, "Probe is cached across Debug/Release")
            args, kwargs = run.call_args
            command = args[0]
            self.assertIn("-typecheck", command)
            self.assertIn("-strict-concurrency=complete", command)
            self.assertEqual(command[command.index("-swift-version") + 1], "6")
            self.assertIn("SystemLanguageModel.default", kwargs["input"])
            self.assertIn("model.tokenCount(for: Prompt(text))", kwargs["input"])
            self.assertIn("model.contextSize", kwargs["input"])
            self.assertEqual(command[command.index("-sdk") + 1], "/SDK")

    def test_old_or_unavailable_sdk_keeps_fallback(self):
        for outcome in [subprocess.CompletedProcess([], 1), OSError("no Xcode"),
                        subprocess.TimeoutExpired("swiftc", 30)]:
            self.probe.cache_clear()
            responses = [subprocess.CompletedProcess([], 0, stdout="/SDK\n"), outcome]
            with self.subTest(outcome=type(outcome).__name__), patch.object(sys, "platform", "darwin"), \
                    patch.object(subprocess, "run", side_effect=responses):
                self.assertFalse(self.probe("iphoneos"))

    def test_flags_are_sdk_specific_and_preserve_existing_conditions(self):
        settings = {"SWIFT_ACTIVE_COMPILATION_CONDITIONS": "DEBUG LV_DIRECT_SETTINGS_LINK",
                    "SWIFT_ACTIVE_COMPILATION_CONDITIONS[sdk=iphoneos*]": "$(inherited) PHONON"}
        configure = self.generator["token_api_settings"]
        with patch.dict(configure.__globals__, foundation_models_token_api=lambda sdk: sdk == "iphoneos"):
            updated = configure("VoicePhone", settings)
            self.assertEqual(updated["SWIFT_ACTIVE_COMPILATION_CONDITIONS[sdk=iphoneos*]"],
                             "$(inherited) PHONON FOUNDATION_MODELS_TOKEN_API")
            self.assertNotIn("SWIFT_ACTIVE_COMPILATION_CONDITIONS[sdk=iphonesimulator*]", updated)
            self.assertEqual(updated["SWIFT_ACTIVE_COMPILATION_CONDITIONS"], "DEBUG LV_DIRECT_SETTINGS_LINK")
            self.assertEqual(configure("VoiceWatch", settings), settings)
        self.assertNotIn("FOUNDATION_MODELS_TOKEN_API", repr(settings), "No mutation of caller settings")

    def test_device_and_simulator_flags_reach_both_debug_and_release(self):
        configs = self.generator["configs"]
        with patch.dict(configs.__globals__, foundation_models_token_api=lambda sdk: True):
            configs("VoicePhone", {
                "SDKROOT": "iphoneos",
                "SWIFT_ACTIVE_COMPILATION_CONDITIONS[sdk=iphoneos*]": "$(inherited) PHONON",
            })
        objects = configs.__globals__["objects"]
        for mode in ("Debug", "Release"):
            settings = objects[self.generator["uid"]("VoicePhone" + mode)]["buildSettings"]
            for sdk in ("iphoneos", "iphonesimulator"):
                self.assertIn("FOUNDATION_MODELS_TOKEN_API",
                              settings[f"SWIFT_ACTIVE_COMPILATION_CONDITIONS[sdk={sdk}*]"])
            self.assertIn("PHONON", settings["SWIFT_ACTIVE_COMPILATION_CONDITIONS[sdk=iphoneos*]"])

    def test_minutes_adapter_uses_the_probed_api_and_keeps_old_sdk_guard(self):
        # Native behavior is covered by the Mac gate; this offline wiring check
        # catches restoring the old unconditional nil for apple.foundation.
        source = (ROOT / "iPhone/Models/LocalModelProvider.swift").read_text(encoding="utf-8")
        self.assertIn('if id == "apple.foundation" { return await Self.appleTokenCount(text) }', source)
        helper = source.split("private static func appleTokenCount", 1)[1].split("func stream", 1)[0]
        self.assertIn("#if FOUNDATION_MODELS_TOKEN_API", helper)
        self.assertIn("if #available(iOS 26.4, *)", helper)
        self.assertIn("return try? await SystemLanguageModel.default.tokenCount(for: Prompt(text))", helper)
        self.assertIn("return nil", helper)


if __name__ == "__main__":
    unittest.main()
