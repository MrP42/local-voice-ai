"""Offline source contracts; Swift behavior is covered by LiveStandSessionTests.

Counterprobes mutate source strings in memory, never the shared worktree.
These guards do not compile Swift or replace the Apple XCTest gate.
"""
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]
RUNTIME = "VoiceCore/Sources/VoiceCore/LiveStandRuntime.swift"
MODEL = "iPhone/LiveMeeting/LiveMeetingModel.swift"


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


def body(source, declaration):
    # Ignore comments and line endings, so comments cannot satisfy a guard.
    source = re.sub(r"/\*.*?\*/|//[^\n]*", "", source, flags=re.S)
    assert declaration in source, declaration
    start = source.index("{", source.index(declaration))
    depth = 1
    for end in range(start + 1, len(source)):
        depth += (source[end] == "{") - (source[end] == "}")
        if depth == 0:
            return re.sub(r"\s+", " ", source[start + 1:end]).strip()
    raise AssertionError("Unclosed declaration: " + declaration)


def discard_guard(runtime):
    discard = body(runtime, "public mutating func discardRecommendation(")
    assert 'standEqual($0.id, id)' in discard
    assert 'recommendations[r].status == "proposed" else { return false }' in discard
    assert "evidence" not in discard
    assert 'recommendations[r].status = "discarded" return true' in discard


def running_guard(runtime):
    running = body(runtime, "public var runningTopic: StandBlock?")
    assert 'blocks.filter { !Self.isUngrouped($0) }' in running
    assert 'a.start == b.start ? standLess(a.id, b.id) : a.start > b.start' in running
    assert '.first' in running
    # Filter status AFTER finding the latest topic: A open, newer B closed => nil.
    assert 'guard let latest, latest.status == "open", latest.end == nil else { return nil }' in running
    assert running.index('.first') < running.index('latest.status == "open"')
    assert running.endswith('return latest')


def target_guard(runtime):
    assert 'public func adoptTarget(_ id: String) -> (blockID: String, title: String)?' in runtime
    target = body(runtime, 'public func adoptTarget(')
    assert 'guard adoptBlockReason(id) == nil,' in target
    assert 'let r = recommendations.first(where: { standEqual($0.id, id) })' in target
    assert 'let block = adoptionBlock(for: r)' in target
    assert target.endswith('return (block.id, block.title)')
    selection = body(runtime, 'private func adoptionBlock(')
    assert 'if let b = topicBlock(for: recommendation.evidence, onlyOpen: false) { return blocks[b] }' in selection
    assert selection.endswith('return runningTopic')


def reason_guard(runtime):
    assert 'public enum StandAdoptBlockReason: Equatable, Sendable' in runtime
    reason_type = body(runtime, 'public enum StandAdoptBlockReason:')
    for case in ('keinThema', 'keinBeleg', 'nichtVorgeschlagen'):
        assert 'case ' + case in reason_type
    assert 'public func adoptBlockReason(_ id: String) -> StandAdoptBlockReason?' in runtime
    reason = body(runtime, 'public func adoptBlockReason(')
    assert 'let recommendation = recommendations.first(where: { standEqual($0.id, id) })' in reason
    assert 'recommendation.status == "proposed"' in reason
    assert '["open_question", "next_step"].contains(recommendation.kind)' in reason
    assert 'else { return .nichtVorgeschlagen }' in reason
    assert 'guard !recommendation.evidence.isEmpty else { return .keinBeleg }' in reason
    assert 'guard adoptionBlock(for: recommendation) != nil else { return .keinThema }' in reason
    assert reason.index('.nichtVorgeschlagen') < reason.index('.keinBeleg') < reason.index('.keinThema')
    assert reason.endswith('return nil')


def adoption_guard(runtime):
    adopt = body(runtime, 'public mutating func adoptRecommendation(')
    assert adopt.startswith('guard let target = adoptTarget(id),')
    assert adopt.endswith('return true') and adopt.count('return ') == 2
    assert 'let target = adoptTarget(id)' in adopt
    assert 'let b = blocks.firstIndex(where: { standEqual($0.id, target.blockID) })' in adopt
    assert 'let r = recommendations.firstIndex(where: { standEqual($0.id, id) })' in adopt
    assert 'else { return false }' in adopt
    assert 'kind: recommendation.kind == "open_question" ? "question" : "task"' in adopt
    assert 'unusedID(recommendation.id + "/adopted")' in adopt
    assert 'evidence: recommendation.evidence' in adopt
    assert 'blocks[b].items.append(item)' in adopt
    assert 'recommendations[r].status = "adopted" return true' in adopt
    assert 'status == "open"' not in adopt and '.sorted' not in adopt


def boundaries_guard(runtime):
    selection = body(runtime, 'private func topicBlock(')
    assert 'guard !evidence.isEmpty else { return nil }' in selection
    assert 'guard !Self.isUngrouped(block), (!onlyOpen || block.status == "open") else { return false }' in selection
    assert r'let next = blocks.filter { !Self.isUngrouped($0) && $0.start > block.start }.map(\.start).min()' in selection
    assert 'let end = min(block.end ?? Int64.max, next ?? Int64.max)' in selection
    assert 'return evidence.allSatisfy { $0.start >= block.start && $0.start < end && $0.end <= end }' in selection
    assert 'blocks[a].start == blocks[b].start ? standLess(blocks[a].id, blocks[b].id) : blocks[a].start > blocks[b].start' in selection
    # AI additions retain the open-only rule while human adoption may use closed topics.
    assert 'let b = topicBlock(for: item.evidence, onlyOpen: true) ?? ungroupedBlock' in runtime


def model_guard(model):
    assert '@MainActor' in model
    for name, result in (('adoptTarget', '(blockID: String, title: String)?'),
                         ('adoptBlockReason', 'StandAdoptBlockReason?')):
        assert f'public func {name}(_ id: String) -> {result}' in model
        assert body(model, f'public func {name}(') == f'live.{name}(id)'
    for name in ('adoptRecommendation', 'discardRecommendation'):
        assert body(model, f'func {name}(') == f'if live.{name}(id) {{ checkpoint() }}'


def tick_guard(model):
    assert 'private func tick(pending: [LiveSegment], consentVersion: Int) async -> Bool' in model
    heartbeat = body(model, 'private func heartbeat(')
    tick = body(model, 'private func tick(')
    for method in (heartbeat, tick):
        assert 'Double(live.processed_through) / 1000' in method
        assert 'live.processedThrough' not in method
    assert 'live.blocks.flatMap(\\.items)' in tick
    assert 'LiveSegment.baseId($0.segment_id)' in tick
    assert 'guard !Task.isCancelled, phase == .recording || phase == .paused else { return false }' in tick
    assert 'guard transcriptVersion == live.transcript_version else { return false }' in tick
    assert 'guard consentVersion == consent.version, aiAllowed else' in tick
    assert 'let before = live.processed_through' in tick
    assert '_ = try live.apply(delta, segments: prompt.segments)' in tick
    assert 'return live.processed_through > before' in tick
    assert 'catch { aiStatus = "KI-Takt übersprungen" return false }' in tick
    assert not re.search(r'\breturn\s*}', tick), 'Every early tick exit must return Bool'
    assert tick.index('let before =') < tick.index('try live.apply(') < tick.index('checkpoint()') < tick.index('return live.processed_through > before')


class LiveStandRuntimeContracts(unittest.TestCase):
    def test_discard_accepts_proposed_without_evidence(self):
        discard_guard(read(RUNTIME))

    def test_running_topic_checks_status_after_latest_selection(self):
        running_guard(read(RUNTIME))

    def test_occasion_precedes_running_fallback(self):
        target_guard(read(RUNTIME))

    def test_block_reason_preserves_status_and_evidence_requirements(self):
        reason_guard(read(RUNTIME))

    def test_adoption_uses_exact_queried_target(self):
        adoption_guard(read(RUNTIME))

    def test_occasion_requires_all_evidence_inside_topic_boundaries(self):
        boundaries_guard(read(RUNTIME))

    def test_model_forwards_queries_and_checkpoints_actions(self):
        model_guard(read(MODEL))

    def test_v2_tick_returns_progress_for_session_catch_up(self):
        tick_guard(read(MODEL))


class Counterprobes(unittest.TestCase):
    def test_guards_reject_regressions_in_memory(self):
        mutations = [
            (RUNTIME, discard_guard, 'recommendations[r].status == "proposed" else', 'recommendations[r].status == "proposed", !recommendations[r].evidence.isEmpty else'),
            (RUNTIME, discard_guard, 'recommendations[r].status = "discarded"', 'recommendations[r].status = "proposed"'),
            (RUNTIME, running_guard, 'latest.status == "open"', 'latest.status == "closed"'),
            (RUNTIME, running_guard, 'latest.end == nil', 'true'),
            (RUNTIME, running_guard, 'blocks.filter { !Self.isUngrouped($0) }', 'blocks.filter { !Self.isUngrouped($0) && $0.status == "open" }'),
            (RUNTIME, running_guard, 'a.start > b.start', 'a.start < b.start'),
            (RUNTIME, target_guard, 'topicBlock(for: recommendation.evidence, onlyOpen: false)', 'topicBlock(for: recommendation.evidence, onlyOpen: true)'),
            (RUNTIME, target_guard, 'return runningTopic', 'return nil'),
            (RUNTIME, target_guard, 'return (block.id, block.title)', 'return ("other", block.title)'),
            (RUNTIME, target_guard, 'guard adoptBlockReason(id) == nil,', 'guard true,'),
            (RUNTIME, reason_guard, 'recommendation.status == "proposed"', 'true'),
            (RUNTIME, reason_guard, 'guard !recommendation.evidence.isEmpty', 'guard true'),
            (RUNTIME, reason_guard, 'else { return .keinThema }', 'else { return nil }'),
            (RUNTIME, reason_guard, 'else { return .keinBeleg }', 'else { return .keinThema }'),
            (RUNTIME, adoption_guard, 'let target = adoptTarget(id)', 'let target = runningTopic.map { ($0.id, $0.title) }'),
            (RUNTIME, adoption_guard, 'public mutating func adoptRecommendation(_ id: String) -> Bool {', 'public mutating func adoptRecommendation(_ id: String) -> Bool { return false'),
            (RUNTIME, adoption_guard, 'standEqual($0.id, target.blockID)', 'standEqual($0.id, "other")'),
            (RUNTIME, adoption_guard, 'blocks[b].items.append(item)', 'blocks[0].items.append(item)'),
            (RUNTIME, adoption_guard, 'recommendations[r].status = "adopted"', 'recommendations[r].status = "proposed"'),
            (RUNTIME, boundaries_guard, 'evidence.allSatisfy', 'evidence.contains'),
            (RUNTIME, boundaries_guard, '$0.start < end', '$0.start <= end'),
            (RUNTIME, boundaries_guard, '$0.end <= end', 'true'),
            (RUNTIME, boundaries_guard, 'min(block.end ?? Int64.max, next ?? Int64.max)', 'block.end ?? Int64.max'),
            (MODEL, model_guard, 'live.adoptTarget(id)', 'nil'),
            (MODEL, model_guard, 'live.adoptBlockReason(id)', 'nil'),
            (MODEL, model_guard, 'if live.adoptRecommendation(id) { checkpoint() }', 'if live.adoptRecommendation(id) { }'),
            (MODEL, model_guard, 'if live.discardRecommendation(id) { checkpoint() }', 'if live.discardRecommendation(id) { }'),
            (MODEL, tick_guard, 'async -> Bool {', 'async {'),
            (MODEL, tick_guard, 'Double(live.processed_through) / 1000', 'Double(live.processed_through)'),
            (MODEL, tick_guard, 'let before = live.processed_through', 'let before = live.processedThrough'),
            (MODEL, tick_guard, '_ = try live.apply(delta, segments: prompt.segments)', '_ = live.apply(delta, segments: prompt.segments)'),
            (MODEL, tick_guard, 'return live.processed_through > before', 'return true'),
            (MODEL, tick_guard, 'guard transcriptVersion == live.transcript_version else { return false }', 'guard transcriptVersion == live.transcript_version else { return }'),
        ]
        for path, guard, old, new in mutations:
            with self.subTest(path=path, mutation=old):
                original = read(path)
                self.assertTrue(old in original, 'Counterprobe must modify real source: ' + old)
                mutated = original.replace(old, new)
                self.assertNotEqual(mutated, original)
                with self.assertRaises(AssertionError):
                    guard(mutated)


if __name__ == '__main__':
    unittest.main()
