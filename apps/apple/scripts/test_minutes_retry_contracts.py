"""Offline guards for lva#960/#1169, not Swift behavior tests.

Behavior: MinutesPipelineTests (Mac gate). Each guard has a counterprobe.
"""
import pathlib
import unittest

import pytest

ROOT = pathlib.Path(__file__).resolve().parents[1]


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


def section(source, start, end):
    return source.split(start, 1)[1].split(end, 1)[0]


def library_guard(source):
    failure = section(source, "if !Task.isCancelled {\n                    failed.insert(doc.id)", "status = \"gespeichert")
    assert "let delay = waits ? nil : scheduleRetry(doc.id, after: error)" in failure
    assert "Self.failureMessage(error, transcribed: doc.nextOffset >= doc.duration, retryIn: delay,\n" in failure
    # Gedrosselt im Hintergrund: kein Budget verbrauchen, beim Öffnen immer fortsetzen (Diagnose 28.11.).
    assert "let waits = !foreground && minutesLocal && Self.isThrottled(error)" in failure
    assert "untilForeground: waits" in failure and "waitingForForeground.insert(doc.id)" in failure
    schedule = section(source, "private func scheduleRetry(", "static func failureMessage(")
    assert "retryTasks.removeValue(forKey: id)?.cancel()" in schedule
    assert schedule.index("retryTasks.removeValue(forKey: id)?.cancel()") < schedule.index("guard Self.isTransient(error)")
    assert "guard Self.isTransient(error), attempt < Self.retryDelays.count else { return nil }" in schedule
    assert "guard self.failed.remove(id) != nil else { return }" in schedule
    assert "self.start()" in schedule
    resume = section(source, "private func resumeTransientFailures()", "/// Plant die nächste")
    assert "retryAttempts[id] = nil" not in resume
    assert "retryAttempts" not in resume
    assert "guard let pending = retryTasks.removeValue(forKey: id) else { continue }" in resume
    assert "for id in waitingForForeground { failed.remove(id); transientFailures.remove(id) }" in resume
    assert "minutesLocal = choice.route.isLocal" in source and "running = doc.id; minutesLocal = false" in source
    assert "retryAttempts[doc.id] = nil; transientFailures.remove(doc.id)" in source
    transient = section(source, "static func isTransient(", "private func scheduleRetry(")
    assert "case .unavailable, .timeout, .stateChanged: return true" in transient
    assert "default: return false" in transient


def pipeline_guard(source):
    call = section(source, "private func call(", "public func run(")
    assert "} catch ModelFailure.provider(.invalidResponse) {" in call
    assert call.count("session.complete(request)") == 2
    decode = section(source, "public static func decode(", "/// Bindung an Eingabe")
    assert "init(from decoder: Decoder) throws { item = try? Item(from: decoder) }" in decode
    assert "guard result.items.count < 12 else { result.rejected += 1; continue }" in decode
    assert "prefix(12)" not in decode
    assert "reply.items.count <= 12" not in decode


class MinutesRetryTests(unittest.TestCase):
    def test_library_retries_transient_failures(self):
        source = read("iPhone/MeetingLibrary.swift")
        library_guard(source)
        for old, new in [("let delay = waits ? nil : scheduleRetry(doc.id, after: error)", "let delay: UInt64? = nil"),
                         ("let waits = !foreground && minutesLocal && Self.isThrottled(error)", "let waits = false"),
                         ("for id in waitingForForeground { failed.remove(id); transientFailures.remove(id) }", ""),
                         ("running = doc.id; minutesLocal = false", "running = doc.id"),
                         ("guard self.failed.remove(id) != nil else { return }", ""),
                         ("        retryTasks.removeValue(forKey: id)?.cancel()\n        let attempt", "        let attempt"),
                         ("default: return false", "default: return true"),
                         ("guard let pending = retryTasks.removeValue(forKey: id) else { continue }",
                          "let pending = retryTasks.removeValue(forKey: id) ?? Task {}; retryAttempts[id] = nil")]:
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                library_guard(source.replace(old, new))

    def test_pipeline_tolerates_and_retries_unreadable_replies(self):
        source = read("VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift")
        pipeline_guard(source)
        for old, new in [("} catch ModelFailure.provider(.invalidResponse) {", "} catch ModelFailure.timeout {"),
                         ("init(from decoder: Decoder) throws { item = try? Item(from: decoder) }",
                          "init(from decoder: Decoder) throws { item = try Item(from: decoder) }"),
                         ("guard result.items.count < 12 else { result.rejected += 1; continue }", "")]:
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                pipeline_guard(source.replace(old, new))


if __name__ == "__main__":
    unittest.main()


def h1_guard(pipeline, meetings, library, detail):
    assert "skippedSections" in pipeline and "catch ModelFailure.provider(.invalidResponse)" in pipeline
    assert "return concatenated()" in pipeline
    assert "enum MinutesFallback" in pipeline
    assert "generatedWithoutAI" in meetings
    assert 'localMinutesCheckpoints?[key] = checkpoint' in meetings
    assert "guard skippedSections.count < maps.count" in pipeline
    candidates = section(meetings, "public func minutesCandidates(", "/// Abschluss-Transkript")
    assert "return matches" not in candidates
    assert "if let key = minutesRouteKey" in candidates
    assert "automatic: key == nil" in library
    assert "let discarded = try await archive.selectAutomaticLocalMinutes(id)" in library
    assert 'if discarded { PhoneDiagnostics.note("teilstand verworfen grund=ausdrücklich-lokal") }' in library
    local = section(meetings, "public func selectAutomaticLocalMinutes(", "/// Vor dem ersten Modellaufruf")
    assert "doc.minutesRouteKey = nil" in local
    # Der bisherige Einzeiler wurde durch Erhalten + Leeren im selben Zweig ersetzt.
    retained_clear = '''if discarded, let checkpoint = doc.minutesCheckpoint {
            try doc.retainMinutesCheckpoint(checkpoint)
            doc.minutesCheckpoint = nil
        }'''
    assert retained_clear in local
    assert local.count("doc.minutesCheckpoint = nil") == 1
    assert "doc.localMinutesCheckpoints = nil" not in local
    assert "doc.previousMinutesCheckpoints = nil" not in local
    assert "try save(doc)" in local
    assert local.index(retained_clear) < local.index("try save(doc)") < local.index("return discarded")
    assert "MinutesFallback.build(segments:" in library
    # Der Knopf sitzt seit I2 (lva#1137) im Gesprächsblatt.
    assert "Mit KI neu erstellen" in detail


def test_h1_fallback_and_recovery_contracts():
    paths = ["VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift",
             "VoiceCore/Sources/VoiceCore/Meetings.swift", "iPhone/MeetingLibrary.swift",
             "iPhone/MeetingDetailView.swift"]
    sources = [read(path) for path in paths]
    h1_guard(*sources)
    for index, token in [(0, "return concatenated()"), (0, "enum MinutesFallback"),
                         (1, "generatedWithoutAI"), (1, 'localMinutesCheckpoints?[key] = checkpoint'),
                         (0, "guard skippedSections.count < maps.count"), (2, "automatic: key == nil"),
                         (2, "let discarded = try await archive.selectAutomaticLocalMinutes(id)"),
                         (1, "doc.minutesRouteKey = nil"),
                         (1, "if discarded, let checkpoint = doc.minutesCheckpoint {"),
                         (1, "try doc.retainMinutesCheckpoint(checkpoint)"),
                         (1, "doc.minutesCheckpoint = nil"),
                         (1, "try save(doc)"),
                         (2, "MinutesFallback.build(segments:"), (3, "Mit KI neu erstellen")]:
        changed = sources.copy()
        assert token in changed[index], "Counterprobe must actually change its input"
        changed[index] = changed[index].replace(token, "REMOVED")
        try:
            h1_guard(*changed)
        except AssertionError:
            pass
        else:
            raise AssertionError(f"counterprobe did not fail: {token}")


def apple_gate_guard(provider, live, book, local, assistant, library, pipeline):
    assert "if (live || liveWaiters == 0), lv_inference_try_acquire() != 0" in provider
    assert "throttles.nextDelay()" in provider
    assert "if throttles.isExhausted { return false }" in provider
    assert "defer { lv_inference_release() }" in provider
    assert "AppleInferenceGate.shared.acquire(live: true)" in live
    for source in [book, local]:
        assert "AppleInferenceGate.shared.acquire()" in source
        assert "defer { lv_inference_release() }" in source
    assert "AppleInferenceGate.shared.acquire()" in assistant
    assert "defer { lv_inference_release() }" in assistant
    assert "if !Self.isThrottled(error) { retryAttempts[id] = attempt + 1 }" in library
    recovery = section(pipeline, 'public enum MinutesRecovery', '/// Drei Drosseln')
    assert 'guard automatic, choice.route.isLocal, canAdvance(after: error)' in recovery
    assert 'if error as? ModelFailure == .provider(.rateLimited) { return false }' in recovery


def test_shared_apple_gate_live_priority_and_throttling():
    paths = ["iPhone/Models/LocalModelProvider.swift", "iPhone/LiveMeeting/LiveSummarizer.swift",
             "iPhone/BookTalk/BookTalkModels.swift", "iPhone/LocalProviders.swift",
             "iPhone/Assistant/AssistantEngine.swift", "iPhone/MeetingLibrary.swift",
             "VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift"]
    sources = [read(path) for path in paths]
    apple_gate_guard(*sources)
    cases = [(0, "live || liveWaiters == 0"), (0, "throttles.nextDelay()"), (0, "if throttles.isExhausted { return false }"),
             (1, "AppleInferenceGate.shared.acquire(live: true)"), (2, "AppleInferenceGate.shared.acquire()"),
             (3, "defer { lv_inference_release() }"), (4, "AppleInferenceGate.shared.acquire()"),
             (5, "if !Self.isThrottled(error) { retryAttempts[id] = attempt + 1 }"),
             (6, 'guard automatic, choice.route.isLocal, canAdvance(after: error)'),
             (6, 'if error as? ModelFailure == .provider(.rateLimited) { return false }')]
    for index, token in cases:
        changed = sources.copy()
        changed[index] = changed[index].replace(token, "REMOVED")
        try:
            apple_gate_guard(*changed)
        except AssertionError:
            pass
        else:
            raise AssertionError(f"counterprobe did not fail: {token}")


def completion_guard(pipeline, provider, assistant, library):
    reduce = section(pipeline, 'let key = "reduce:', 'reduced.append(part)')
    assert 'guard !part.items.isEmpty else { return concatenated() }' in reduce
    assert 'var throttles = MinutesThrottle()' in provider
    assert 'throttles.nextDelay()' in provider
    assert 'if throttles.isExhausted { return false }' in provider
    prewarm = section(assistant, 'static func prewarmApple()', '@MainActor private static var prewarmed')
    assert 'AppleInferenceGate.shared.acquire()' in prewarm
    assert 'lv_inference_try_acquire()' not in prewarm
    assert 'defer { lv_inference_release() }' in prewarm
    reason = section(provider, 'static var minutesUnavailableReason:', 'func countTokens(')
    for case in ['appleIntelligenceNotEnabled', 'deviceNotEligible', 'modelNotReady']:
        assert case in reason
    assert 'LocalModelProvider.minutesUnavailableReason' in library
    call = section(pipeline, 'private func call(', 'public func run(')
    assert 'guard result.rejected == 0 || !result.items.isEmpty' in call
    throttle = section(pipeline, 'public struct MinutesThrottle:', 'public struct MinutesSection:')
    assert '[2, 10, 30][count]' in throttle
    assert 'count == 3' in throttle
    assert 'guard !isExhausted else { return nil }' in throttle
    maps = section(pipeline, 'let key = "map:', 'guard skippedSections.count < maps.count')
    assert 'saved.parts = saved.parts.filter { !$0.key.hasPrefix("reduce:") }' in maps
    # Nur eine geänderte Map-Aussage invalidiert Reduce, zusammen mit dem neuen Teil.
    assert 'if saved.parts[key]?.items != part.items {' in maps
    assert maps.index('part = try await call(') < maps.index('if saved.parts[key]?.items != part.items {')
    assert maps.index('if saved.parts[key]?.items != part.items {') < maps.index('saved.parts = saved.parts.filter')
    assert maps.index('saved.parts = saved.parts.filter') < maps.index('saved.parts[key] = part') < maps.index('try await onCheckpoint(saved)')


def test_h1_preserves_reduction_and_uses_shared_prewarm_gate():
    paths = ['VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift',
             'iPhone/Models/LocalModelProvider.swift', 'iPhone/Assistant/AssistantEngine.swift',
             'iPhone/MeetingLibrary.swift']
    sources = [read(path) for path in paths]
    completion_guard(*sources)
    for index, token in [(0, 'guard !part.items.isEmpty else { return concatenated() }'),
                         (1, 'var throttles = MinutesThrottle()'), (1, 'throttles.nextDelay()'),
                         (1, 'if throttles.isExhausted { return false }'),
                         (2, 'AppleInferenceGate.shared.acquire()'),
                         (2, 'defer { lv_inference_release() }'),
                         (1, 'appleIntelligenceNotEnabled'), (1, 'deviceNotEligible'),
                         (1, 'modelNotReady'), (3, 'LocalModelProvider.minutesUnavailableReason'),
                         (0, 'guard result.rejected == 0 || !result.items.isEmpty'),
                         (0, '[2, 10, 30][count]'), (0, 'count == 3'),
                         (0, 'guard !isExhausted else { return nil }'),
                         (0, 'if saved.parts[key]?.items != part.items {'),
                         (0, 'saved.parts = saved.parts.filter { !$0.key.hasPrefix("reduce:") }')]:
        changed = sources.copy()
        changed[index] = changed[index].replace(token, 'REMOVED')
        try:
            completion_guard(*changed)
        except (AssertionError, IndexError):
            pass
        else:
            raise AssertionError(f'counterprobe did not fail: {token}')


def authorization_retry_guard(provider, consent, pipeline, library):
    # Retry belongs to the session: every attempt issues through the original gate.
    stream = section(consent, 'public func stream(_ request:', '/// Sammelt den Strom')
    assert stream.index('while true {') < stream.index('session.state.issue(')
    assert 'session.provider.retry(after: error, attempt: retries)' in stream
    assert 'guard !yielded' in stream
    assert 'retries += 1' in stream
    redeem = section(consent, 'fileprivate func redeem(', 'private var redeemed:')
    assert 'guard !redeemed.contains(authorization.id)' in redeem
    assert 'guard authorization.version == version' in redeem
    assert 'let now = try evaluate(' in redeem
    assert 'guard now == authorization.grant' in redeem
    apple_stream = section(provider, 'func stream(_ request:', 'private func appleResponse(')
    assert apple_stream.count('appleResponse(request, authorization: authorization)') == 1
    assert 'while true' not in apple_stream
    assert 'func retry(after error: Error, attempt: Int)' in provider
    assert 'case .provider(.rateLimited) = failure' in provider
    assert 'ModelProviderCheck.confirm(self, request, authorization)' in provider
    recovery = section(pipeline, 'public enum MinutesRecovery', '/// Drei Drosseln')
    assert 'error is CancellationError' in recovery
    assert 'ModelFailure.cancelled' in recovery
    assert 'return true' in recovery
    assert 'guard automatic, choice.route.isLocal, canAdvance(after: error)' in recovery
    assert 'MinutesRecovery.run(candidates: candidates, automatic: key == nil' in library
    assert 'if !foreground && Self.isThrottled(error) { throw error }' not in library


def test_apple_retry_reissues_authorization_and_keeps_fallback_chain():
    sources = [read(path) for path in [
        'iPhone/Models/LocalModelProvider.swift',
        'VoiceCore/Sources/VoiceCore/Models/ModelConsent.swift',
        'VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift',
        'iPhone/MeetingLibrary.swift']]
    authorization_retry_guard(*sources)
    for index, old, new in [
        (1, 'session.provider.retry(after: error, attempt: retries)', 'false'),
        (1, 'guard !yielded', 'guard true'),
        (1, 'retries += 1', ''),
        (1, 'guard !redeemed.contains(authorization.id)', 'guard true'),
        (1, 'guard authorization.version == version', 'guard true'),
        (1, 'let now = try evaluate(', 'let now = cachedGrant('),
        (1, 'guard now == authorization.grant', 'guard true'),
        (1, 'session.state.issue(', 'cachedAuthorization('),
        (0, 'ModelProviderCheck.confirm(self, request, authorization)', 'Task.checkCancellation()'),
        (2, 'return true', 'return false'),
        (2, 'error is CancellationError', 'false'),
        (2, 'ModelFailure.cancelled', 'ModelFailure.timeout'),
        (2, 'guard automatic, choice.route.isLocal, canAdvance(after: error)',
         'guard automatic, choice.route.isLocal, false'),
        (3, 'MinutesRecovery.run(candidates: candidates, automatic: key == nil',
         'MinutesRecovery.run(candidates: candidates, automatic: true'),
    ]:
        changed = sources.copy()
        assert old in changed[index]
        changed[index] = changed[index].replace(old, new)
        with pytest.raises((AssertionError, ValueError)):
            authorization_retry_guard(*changed)
