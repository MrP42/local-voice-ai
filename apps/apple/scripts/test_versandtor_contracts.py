"""Offline source tripwires for the R2a model boundary; no Swift build substitute."""

from pathlib import Path
import re
import unittest

ROOT = Path(__file__).resolve().parents[3]
APPLE = ROOT / "apps/apple"
CONSENT = "VoiceCore/Sources/VoiceCore/Models/ModelConsent.swift"
ENDPOINT = "VoiceCore/Sources/VoiceCore/Models/EndpointChat.swift"
RELAY = "VoiceCore/Sources/VoiceCore/Models/RelayChat.swift"


def sources():
    return {
        p.relative_to(APPLE).as_posix(): p.read_text(encoding="utf-8")
        for directory in ("VoiceCore/Sources", "iPhone")
        for p in (APPLE / directory).rglob("*.swift")
    }


def verify(files):
    gate = files[CONSENT]
    assert gate.count("try checkProtection(route:") == 2
    assert "try await session.state.validateResult(authorization)" in gate
    assert "guard !(await session.state.wasConfirmed(issued))" in gate
    assert "buffered.append(event)" in gate
    assert "value.decision(for: target)" in gate
    assert "policy.permits(route: route, vendor: resolved?.vendor, classes: value.classes)" in gate
    for path, send in ((ENDPOINT, "let events = transport.start("), (RELAY, "let sent = upload.start()")):
        text = files[path]
        check = text.index("try await ModelProviderCheck.confirm(self, request, authorization)")
        start = text.index(send)
        assert check < start
        assert "await" not in text[check + len("try await ModelProviderCheck.confirm(self, request, authorization)"):start]
    delegates = {
        path for path, text in files.items()
        if re.search(r"\.stream\([^\n]*authorization:", text)
    }
    assert delegates == {
        CONSENT, "iPhone/Models/EndpointModelProvider.swift", "iPhone/Models/RelayModelProvider.swift"
    }, delegates
    # A new raw provider or model send is a review event, even if it copies a known name.
    assert {p for p, s in files.items() if "transport.start(wire," in s} == {ENDPOINT}
    assert {p for p, s in files.items() if "upload.start()" in s} == {RELAY}


class VersandtorContracts(unittest.TestCase):
    def test_external_model_boundary(self):
        verify(sources())

    def test_counterprobes(self):
        baseline = sources()
        for path, old in (
            (CONSENT, "try checkProtection(route:"),
            (CONSENT, "try await session.state.validateResult(authorization)"),
            (CONSENT, "buffered.append(event)"),
            (ENDPOINT, "try await ModelProviderCheck.confirm(self, request, authorization)"),
            (RELAY, "try await ModelProviderCheck.confirm(self, request, authorization)"),
        ):
            changed = dict(baseline)
            self.assertIn(old, changed[path])
            changed[path] = changed[path].replace(old, "REMOVED")
            with self.assertRaises((AssertionError, ValueError), msg=old):
                verify(changed)
        changed = dict(baseline)
        changed["iPhone/NewBypass.swift"] = "provider.stream(request, authorization: stolen)"
        with self.assertRaises(AssertionError):
            verify(changed)


if __name__ == "__main__":
    unittest.main()
