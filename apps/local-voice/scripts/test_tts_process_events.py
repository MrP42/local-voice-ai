"""Offline-Vertrag fuer lva#1101; die Rust-Laufzeittests laufen im Build-Thread."""
from pathlib import Path
import subprocess
import unittest

ROOT = Path(__file__).resolve().parents[3]
BASE = "apps/local-voice/src-tauri/src/managers/tts/"
BASELINE = "ff5556e536fa402ab03c132653866ba83a6a2c8e"
CASES = {
    "piper.rs": [
        "abbruch_beendet_den_prozessbaum_auch_bei_blockiertem_stdin",
        "elternende_mit_kind_an_den_pipes_blockiert_nicht",
        "ohne_job_objekt_laeuft_piper_nie_an",
    ],
    "providers/builtin.rs": [
        "piper_provider_abbruch_beendet_den_prozess",
        "piper_provider_drop_beendet_den_prozess",
    ],
    "providers/phonon.rs": [
        "abbruch_beendet_den_kindprozess_und_raeumt_auf",
        "abgebrochenes_future_beendet_ebenfalls_den_prozess",
    ],
}


def body(source, name):
    return source.split("fn " + name + "()", 1)[1].split("\n    #[", 1)[0]


def check(test, source, name):
    text = body(source, name)
    test.assertNotRegex(text, r"sleep\(|heartbeat_stopped|let settle")
    if name == "ohne_job_objekt_laeuft_piper_nie_an":
        test.assertIn("!ready.exists()", text)
        test.assertIn("ERR_NO_PROCESS_GUARD", text)
        return
    test.assertIn("wait_stopped", text)
    if "elternende" not in name:
        test.assertIn("wait_started", text)
        action = "run.abort()" if "drop" in name else (
            "task.abort()" if "future" in name else (
                "cancel.store" if "stdin" in name else "cancel.cancel()"))
        test.assertLess(text.index("wait_started"), text.index(action))


class ProcessEvents(unittest.TestCase):
    def test_changed_files_use_lf(self):
        for path in [*(ROOT / (BASE + p) for p in CASES),
                     ROOT / (BASE + "providers/phonon_fake.rs"), Path(__file__)]:
            self.assertEqual(path.read_bytes().count(b"\r"), 0, str(path))

    def test_event_contract_and_baseline_counterexamples(self):
        for path, names in CASES.items():
            source = (ROOT / (BASE + path)).read_text(encoding="utf-8")
            old = subprocess.run(
                ["git", "show", BASELINE + ":" + BASE + path], cwd=ROOT,
                check=True, capture_output=True).stdout.decode("utf-8")
            for name in names:
                with self.subTest(test=name):
                    check(self, source, name)
                    with self.assertRaises(AssertionError):
                        check(self, old, name)
                    with self.assertRaises(AssertionError):
                        check(self, source.replace("wait_stopped", "removed")
                              .replace("!ready.exists()", "true"), name)


if __name__ == "__main__":
    unittest.main()
