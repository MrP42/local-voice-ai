"""Offline source guards for #1238, including in-memory rollback probes.

These do not compile or execute Swift. The behavior tests live in MeetingTests
and MinutesPipelineTests; VoiceCore and VoicePhone still need the Mac Swift 6 gate.
"""
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


def section(source, start, end):
    assert start in source and end in source
    return source.split(start, 1)[1].split(end, 1)[0]


def local_choice_guard(meetings, library):
    local = section(meetings, "public func selectAutomaticLocalMinutes(", "/// Vor dem ersten Modellaufruf")
    assert "doc.minutesRouteKey = nil" in local
    assert "let discarded = doc.minutesCheckpoint != nil && doc.minutesCheckpoint?.recoveredLocalRouteKey == nil" in local
    assert "if discarded { doc.minutesCheckpoint = nil }" in local
    assert "localMinutesCheckpoints = nil" not in local
    assert local.index("try save(doc)") < local.index("return discarded")
    create = section(library, "private func createLocalMinutes(", "private func minutesResumed(")
    assert "let discarded = try await archive.selectAutomaticLocalMinutes(id)" in create
    assert 'if discarded { PhoneDiagnostics.note("teilstand verworfen grund=ausdrücklich-lokal") }' in create


def legacy_migration_guard(meetings):
    migration = section(meetings, "minutesCheckpoint = try values.decodeIfPresent",
                        "minutesRouteKey = try values.decodeIfPresent")
    assert "if let checkpoint = minutesCheckpoint, let key = checkpoint.recoveredLocalRouteKey {" in migration
    assert "localMinutesCheckpoints?[key] = checkpoint" in migration


def exhausted_maps_guard(pipeline):
    guard = section(pipeline, "guard skippedSections.count < maps.count else {", "var rejected = parts.reduce")
    assert 'if maps.indices.allSatisfy({ (saved.skippedMapAttempts?["map:\\($0)"] ?? 1) >= 2 }) {' in guard
    tokens = ['for i in maps.indices { saved.parts["map:\\(i)"] = nil }',
              "saved.skippedMapAttempts = nil",
              'saved.parts = saved.parts.filter { !$0.key.hasPrefix("reduce:") }',
              "try await onCheckpoint(saved)",
              "throw ModelFailure.provider(.invalidResponse)"]
    positions = [guard.index(token) for token in tokens]
    assert positions == sorted(positions)


def actor_state_guard(library, tests):
    assert "@MainActor\nprivate final class MinutesRecoveryTrace {" in library
    create = section(library, "private func createLocalMinutes(", "private func minutesResumed(")
    assert "let recovery = MinutesRecoveryTrace(" in create
    assert "var previousRoute" not in create and "var previousFailure" not in create
    assert "recovery.previousRoute = choice.route.key" in create
    assert "recovery.previousFailure = Self.failureKind(error)" in create
    assert create.count("if let previousRoute = recovery.previousRoute") == 2
    assert "@MainActor\nprivate final class MinutesRecoveryProbe {" in tests
    for start, end in [
        ("func testThrottlingKeepsCheckpointWithoutSecondModelOrFallback(",
         "func testAlreadyExhaustedSkippedCheckpointIsSavedBeforeErrorAndCanRetry("),
        ("func testUnavailableCheckpointModelCanAdvanceWithoutLosingItsParts(",
         "func testRecoverySharesActorStateAcrossAttemptsAdvanceAndFallback("),
    ]:
        body = section(tests, start, end)
        assert "let recovery = MinutesRecoveryProbe()" in body
        assert "var attempted" not in body and "var fallback" not in body
        assert "recovery.attempted.append(choice)" in body
        assert "fallback: { recovery.fallback = true }" in body


PATHS = ["VoiceCore/Sources/VoiceCore/Meetings.swift", "iPhone/MeetingLibrary.swift",
         "VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift",
         "VoiceCore/Tests/VoiceCoreTests/MinutesPipelineTests.swift"]


def check(sources):
    meetings, library, pipeline, tests = sources
    local_choice_guard(meetings, library)
    legacy_migration_guard(meetings)
    exhausted_maps_guard(pipeline)
    actor_state_guard(library, tests)


def test_resume_contracts():
    check([read(path) for path in PATHS])


@pytest.mark.parametrize("index,old,new", [
    (0, "if discarded { doc.minutesCheckpoint = nil }", "doc.minutesCheckpoint = nil; doc.localMinutesCheckpoints = nil"),
    (0, "doc.minutesCheckpoint?.recoveredLocalRouteKey == nil", "true"),
    (0, "return discarded", "return true"),
    (0, "            localMinutesCheckpoints?[key] = checkpoint\n", ""),
    (1, 'if discarded { PhoneDiagnostics.note("teilstand verworfen grund=ausdrücklich-lokal") }',
     'PhoneDiagnostics.note("teilstand verworfen grund=ausdrücklich-lokal")'),
    (2, 'for i in maps.indices { saved.parts["map:\\(i)"] = nil }', ""),
    (2, "saved.skippedMapAttempts = nil", ""),
    (2, "try await onCheckpoint(saved)\n                }\n                throw", "}\n                throw"),
    (2, '(saved.skippedMapAttempts?["map:\\($0)"] ?? 1) >= 2', "true"),
    (1, "@MainActor\nprivate final class MinutesRecoveryTrace {", "private final class MinutesRecoveryTrace {"),
    (1, "let recovery = MinutesRecoveryTrace(", "var previousRoute = ("),
    (1, "recovery.previousRoute = choice.route.key", "previousRoute = choice.route.key"),
    (3, "@MainActor\nprivate final class MinutesRecoveryProbe {", "private final class MinutesRecoveryProbe {"),
    (3, "recovery.attempted.append(choice)", "attempted.append(choice)"),
    (3, "fallback: { recovery.fallback = true }", "fallback: { fallback = true }"),
])
def test_rollback_is_detected_without_touching_worktree(index, old, new):
    sources = [read(path) for path in PATHS]
    assert old in sources[index], "Rollback probe must actually change its input"
    sources[index] = sources[index].replace(old, new)
    with pytest.raises((AssertionError, ValueError)):
        check(sources)
