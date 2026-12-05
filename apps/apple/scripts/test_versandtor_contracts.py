"""Offline source tripwires for the R2a model boundary; no Swift build substitute."""

from pathlib import Path
import re
import unittest

ROOT = Path(__file__).resolve().parents[3]
APPLE = ROOT / "apps/apple"
CONSENT = "VoiceCore/Sources/VoiceCore/Models/ModelConsent.swift"
ENDPOINT = "VoiceCore/Sources/VoiceCore/Models/EndpointChat.swift"
RELAY = "VoiceCore/Sources/VoiceCore/Models/RelayChat.swift"
BOOK_RELAY = "VoiceCore/Sources/VoiceCore/BookTalkRelay.swift"
RUST = ROOT / "apps/local-voice/src-tauri/src"

# Only these implementations may build model requests or own a network client.
SWIFT_TRANSPORTS = {
    ENDPOINT,
    "iPhone/Models/EndpointModelProvider.swift",
    "iPhone/Models/RelayModelProvider.swift",
    "iPhone/BookTalk/BookTalkRelayHub.swift",  # prepares the gate-bound encrypted upload
}
RUST_TRANSPORTS = {
    "llm_versand/transport/http.rs",
    "llm_versand/transport/modelle.rs",
    "llm_versand/transport/netz_tests.rs",
    "llm_versand/transport/bild.rs",
    "llm_versand/transport/ollama.rs",
    "llm_versand/transport/json.rs",
    "llm_versand/transport/mod.rs",
}


def verify_network(files, allowed, language):
    # Match the operation, regardless of the name of the session/client variable.
    pattern = (r"\bURLSession\s*\(|\bURLRequest\s*\(|"
               r"\.\s*(?:data|bytes|upload|download|dataTask|uploadTask|downloadTask|webSocketTask)\s*\(\s*(?:for|from|with)\s*:"
               if language == "swift" else
               r"\breqwest\s*::\s*(?:Client|blocking|(?:get|post)\s*\()|"
               r"\bClient\b|\.\s*(?:post|patch)\s*\(")
    for path, source in files.items():
        # Ignore comments, but retain strings: endpoint construction is relevant too.
        source = re.sub(r"/\*.*?\*/|(?m:^[ \t]*//[^\n]*$)", "", source, flags=re.S)
        assert path in allowed or not re.search(pattern, source), path


def rust_sources():
    files = {}
    for p in RUST.rglob("*.rs"):
        path = p.relative_to(RUST).as_posix()
        if (path.split("/")[0] in {"projekte", "assistent", "llm_versand", "llm_client", "providers"}
                # Lifecycle/download managers also perform health checks; these are not model sends.
                # Model/provider files are checked anywhere, including newly added providers there.
                or any(name in p.stem.lower() for name in ("model", "provider", "llm"))):
            files[path] = p.read_text(encoding="utf-8")
    return files


def sources():
    return {
        p.relative_to(APPLE).as_posix(): p.read_text(encoding="utf-8")
        for directory in ("VoiceCore/Sources", "iPhone")
        for p in (APPLE / directory).rglob("*.swift")
    }


def verify(files):
    model_files = {p: s for p, s in files.items()
                   if p not in {"iPhone/ModelDownloads.swift", "iPhone/ModelLibrary.swift"} and
                   any(part in p.lower() for part in ("model", "provider", "assistant", "booktalk"))}
    verify_network(model_files, SWIFT_TRANSPORTS, "swift")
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
    assert re.search(r"try await ModelProviderCheck.confirm\(self, modelRequest, authorization\)\s+let sent = upload.start\(\)", files[BOOK_RELAY])
    delegates = {
        path for path, text in files.items()
        if re.search(r"\.stream\([^\n]*authorization:", text)
    }
    assert delegates == {
        CONSENT, "iPhone/Models/EndpointModelProvider.swift", "iPhone/Models/RelayModelProvider.swift"
    }, delegates
    # A new raw provider or model send is a review event, even if it copies a known name.
    assert {p for p, s in files.items() if "transport.start(wire," in s} == {ENDPOINT}
    assert {p for p, s in files.items() if "upload.start()" in s} == {RELAY, BOOK_RELAY}
    assert "relays.protectedModel(model, info: info" in files["iPhone/Assistant/AssistantEngine.swift"]
    assert "relays.protectedModel(model, info: info" in files["iPhone/BookTalk/BookTalkModels.swift"]
    assert 'guard !objectId.hasPrefix("req_"), !objectId.hasPrefix("model_req_")' in files["iPhone/BookTalk/BookTalkRelayHub.swift"]


def verify_source_protection(files):
    gate = files[CONSENT]
    for token in ("sourceProtection.contains(subjectId)", "consents[scope.storageKey]?.scope == scope",
                  "scope.storageKey + value.sourceScope", "value.generation?.isCurrent != false",
                  "!revokedScopes.contains(scope.storageKey)", "!revokedSubjects.contains(scope.subjectId)"):
        assert token in gate, token
    for path, token in (
        ("iPhone/MeetingLibrary.swift", "setSourceProtection(doc.minutesProtection()"),
        ("iPhone/Assistant/AssistantEndpointModel.swift", "setSourceProtection(await source()"),
        ("iPhone/BookTalk/BookTalkRelayHub.swift", "setSourceProtection(await source()"),
        ("iPhone/Assistant/AssistantSources.swift", "doc.minutesProtection()"),
        ("iPhone/LiveMeeting/LiveMeetingModel.swift", "ModelProtection.recording(purpose: .liveState"),
        ("iPhone/LiveMeeting/LiveSummarizer.swift", 'protection.decision(for:'),
    ):
        assert token in files[path], path


def verify_fresh_source_consent(files):
    gate = files[CONSENT]
    assert "migratedSourceScope" not in gate
    assert "SourceConsentMigration" not in gate
    assert "public let sourceScopeHash: String?" in gate
    assert "sourceScopeHash: sourceProtection.contains(subjectId)" in gate
    assert "boundScope == value.sourceScope" in gate
    restore = gate[gate.index("public func restoreSourceConsent("):gate.index("public func revoke(")]
    assert "JSONDecoder().decode(ModelConsentRecord.self" in restore
    assert "Date()" not in restore
    assert "existing.scope == scope" in restore
    for path in ("iPhone/Assistant/AssistantEndpointModel.swift", "iPhone/BookTalk/BookTalkRelayHub.swift"):
        assert "subjectId: String = UUID().uuidString" not in files[path]
        assert "adoptExistingConsent" not in files[path]
    assistant = files["iPhone/Assistant/AssistantController.swift"]
    send = assistant[assistant.index("private func makeRun("):assistant.index("private func abandon(")]
    assert send.index("AssistantConsent.sourceIsGranted(target)") < send.index("session.events(request")
    for path in ("iPhone/Assistant/AssistantController.swift", "iPhone/BookTalk/BookTalkController.swift"):
        assert "accessState.grantSourceConsent(scope)" in files[path]


class VersandtorContracts(unittest.TestCase):
    def test_source_consent_requires_fresh_proof(self):
        files = sources()
        verify_fresh_source_consent(files)
        for token in ("public let sourceScopeHash: String?", "boundScope == value.sourceScope",
                      "existing.scope == scope"):
            changed = dict(files)
            changed[CONSENT] = changed[CONSENT].replace(token, "REMOVED")
            with self.subTest(token=token), self.assertRaises(AssertionError):
                verify_fresh_source_consent(changed)

    def test_external_model_boundary(self):
        verify(sources())

    def test_rust_network_boundary(self):
        verify_network(rust_sources(), RUST_TRANSPORTS, "rust")

    def test_productive_source_protection(self):
        files = sources()
        verify_source_protection(files)
        for path, token in (
            ("iPhone/MeetingLibrary.swift", "setSourceProtection(doc.minutesProtection()"),
            ("iPhone/Assistant/AssistantEndpointModel.swift", "setSourceProtection(await source()"),
            (CONSENT, "consents[scope.storageKey]?.scope == scope"),
        ):
            changed = dict(files)
            changed[path] = changed[path].replace(token, "REMOVED")
            with self.subTest(path=path), self.assertRaises(AssertionError):
                verify_source_protection(changed)

    def test_network_counterprobes(self):
        for source in (
            "let x = try await renamed.bytes(for: request)",
            "URLSession.shared.data(for: request)",
            "renamed.upload(for: request, from: body)",
            "renamed.dataTask(with: request)",
            "let request = URLRequest(url: endpoint.chatURL)",
        ):
            with self.subTest(source=source), self.assertRaises(AssertionError):
                changed = sources()
                changed["iPhone/Assistant/AssistantEndpointModel.swift"] += "\n" + source
                verify(changed)
        for source in ("reqwest::Client::new()", "Client::builder()", "client.post(endpoint)"):
            with self.subTest(source=source), self.assertRaises(AssertionError):
                verify_network({"projekte/new_provider.rs": source}, RUST_TRANSPORTS, "rust")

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
