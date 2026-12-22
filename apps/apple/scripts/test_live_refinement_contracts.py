#!/usr/bin/env python3
"""Offline integration contracts. Swift behavior tests remain a separate Mac/Linux gate."""
from pathlib import Path
import ast
import math
import re
import sys
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]


def read(path):
    file = ROOT / path
    return file.read_text(encoding='utf-8') if file.exists() else ''


class LiveRefinementContracts(unittest.TestCase):
    def test_full_coverage_can_reuse_a_live_line_for_several_final_lines(self):
        core = read('VoiceCore/Sources/VoiceCore/LiveRefinement.swift')
        projection = core.split('private static func projection(', 1)[1].split('private static func compatibleSpeakers(', 1)[0]
        pair, coverage = projection.split('let covering = refined.filter {', 1)
        # Paarungen mit Zeitdrift bleiben eins zu eins; echte Vollabdeckung ist wiederverwendbar.
        self.assertIn('!paired.contains($0.id) && sameUtterance(s, $0)', pair)
        self.assertIn('paired.insert(match.id)', pair)
        self.assertNotIn('paired', coverage)
        self.assertIn('$0.start < s.end && $0.end > s.start', coverage)
        self.assertIn('compatibleSpeakers(s, $0)', coverage)
        self.assertIn('preservesMeaning(s.text, covering.map(\\.text).joined(separator: " "), allowingAdditional: extendsBeyond)', coverage)
        self.assertIn('fullyCovered(start: s.start, end: s.end, by: covering)', coverage)
        self.assertIn('replacements[s.id] = covering.max', coverage)
        tests = read('VoiceCore/Tests/VoiceCoreTests/LiveRefinementTests.swift')
        body = tests.split('func testOneLiveLineFullyCoversSeveralFinalLinesWithoutBeingConsumed()', 1)[1].split('\n    func ', 1)[0]
        for token in ('start: 4, end: 9', 'start: 9, end: 14', 'start: 4, end: 14',
                      '[[first, second, live], [live, second, first]]',
                      'preferredSegments(archived), [live]',
                      'displayTarget(for: second.id, in: archived), live.id',
                      'preferredSegments([paired, second, live]), [live]',
                      'preferredSegments([first, drifting, live]), [live]',
                      'preferredSegments([first, second, partial]), [partial, second]'):
            self.assertIn(token, body)

    def test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges(self):
        core = read('VoiceCore/Sources/VoiceCore/LiveRefinement.swift')
        self.assertIn('let extendsBeyond = covering.contains { $0.start < s.start - 0.75 || $0.end > s.end + 0.75 }', core)
        self.assertIn('allowingAdditional: Bool = false', core)
        self.assertIn('compatibleSpeakers(a, b), preservesMeaning(a.text, b.text)', core)
        meaning = core.split('private static func preservesMeaning(', 1)[-1].split('private static func similarWords(', 1)[0]
        for token in (
            'let wordTokens = try! NSRegularExpression(pattern: #"[^\\s.,;:!?]\\S*"#)',
            'for match in numbers.matches(in: text, range: extent)',
            'found.append((match.range.location, "number:" + String(text[range])))',
            'for match in wordTokens.matches(in: text, range: extent)',
            'word.contains(where: { $0.isNumber })',
            'numberWord.firstMatch(in: word, range: NSRange(word.startIndex..., in: word)) != nil',
            'found.append((match.range.location, "number-word:" + word))',
            'let negative = word.replacingOccurrences(of: "’", with: "\'")',
            'negations.contains(negative) || negative.hasSuffix("n\'t")',
            'found.append((match.range.location, "negation:" + negative))',
            'for (offset, unit) in text.utf16.enumerated() where unit == 63',
            'found.append((offset, "question"))',
            '$0.offset == $1.offset ? $0.key < $1.key : $0.offset < $1.offset',
            'let required = markers(a), actual = markers(b)',
            'if !allowingAdditional { return required == actual }',
            'var index = 0',
            'for marker in actual where index < required.count',
            'if marker == required[index] { index += 1 }',
            'return index == required.count',
        ):
            self.assertIn(token, meaning)
        tests = read('VoiceCore/Tests/VoiceCoreTests/LiveRefinementTests.swift')
        for token in (
            'func testExtendedCoverageAllowsMeaningMarkersInTheOtherPart()',
            '("Wir haben den Auftrag verstanden.", "Morgen beginnen wir nicht.")',
            '("Wir haben den Auftrag verstanden.", "Morgen zahlen wir 20 Euro.")',
            '("Wir haben den Auftrag verstanden.", "Beginnen wir morgen?")',
            '("Wir zahlen heute 10 Euro.", "Morgen zahlen wir 20 Euro.")',
            'preferredSegments([final, head, tail]), [head, tail]',
            'func testExtendedCoverageRetainsMissingRepeatedAndReorderedMeaningMarkers()',
            '("Wir beginnen nicht.", "Wir beginnen. Morgen geht es weiter.")',
            '("Wir zahlen zehn Euro.", "Wir zahlen elf Euro. Morgen geht es weiter.")',
            '("Wir zahlen nicht 10 Euro?", "Wir zahlen 10 Euro nicht? Morgen geht es weiter.")',
            '("Zahlen wir 10 Euro?", "Zahlen wir? 10 Euro zahlen wir morgen.")',
            '("Nicht?", "?Nicht. Morgen geht es weiter.")',
            '("Wir zahlen 10 und 10 Euro.", "Wir zahlen 10 Euro. Morgen geht es weiter.")',
            '("Beginnen wir? Wirklich?", "Beginnen wir? Morgen geht es weiter.")',
            'preferredSegments(archived), archived, original',
            'displayTarget(for: final.id, in: archived), final.id',
            'func testSimilarCoverageRangesKeepStrictMeaningEquality()',
            'for extensionSeconds in [0.0, 0.5, 0.75]',
            'for (start, end) in [(3.0, 9.0), (4.0, 10.0)]',
        ):
            self.assertIn(token, tests)
        positive = tests.split('func testExtendedCoverageAllowsMeaningMarkersInTheOtherPart()', 1)[-1].split('\n    func ', 1)[0]
        for token in ('preferredSegments(archived), [live], live.text',
                      'displayTarget(for: first.id, in: archived), live.id',
                      'displayTarget(for: second.id, in: archived), live.id',
                      'XCTAssertEqual(archived, original,',
                      'preferredSegments([final, head, tail]), [head, tail]'):
            self.assertIn(token, positive)
        negative = tests.split('func testExtendedCoverageRetainsMissingRepeatedAndReorderedMeaningMarkers()', 1)[-1].split('\n    func ', 1)[0]
        self.assertIn('preferredSegments(archived), archived, original', negative)
        self.assertIn('displayTarget(for: final.id, in: archived), final.id', negative)
        near = tests.split('func testSimilarCoverageRangesKeepStrictMeaningEquality()', 1)[-1].split('\n    func ', 1)[0]
        self.assertIn('preferredSegments([final, live]).count, 2, extra', near)
        self.assertIn('preferredSegments([final, live]), [live]', near)

    def test_terminal_duplicates_are_frozen_before_projection_merge(self):
        core = read('VoiceCore/Sources/VoiceCore/LiveMeeting.swift')
        duplicate = core.split('if let i = items.firstIndex(where:', 1)[1].split('guard items.count', 1)[0]
        self.assertRegex(duplicate, r'guard items\[i\].status != \.done else \{ continue \}')
        freeze = duplicate.index('guard items[i].status != .done')
        for mutation in ('items[i].evidence =', 'items[i].owner =', 'items[i].due =', 'report.updated.append'):
            self.assertLess(freeze, duplicate.index(mutation))

    def test_terminal_dedup_requires_original_audio_overlap(self):
        runtime = read('VoiceCore/Sources/VoiceCore/LiveStandRuntime.swift')
        duplicate = runtime.split('duplicate: {', 1)[1].split('let migrated', 1)[0]
        self.assertIn('item.kind == add.kind, LiveState.norm(item.text) == LiveState.norm(add.text)', duplicate)
        self.assertIn('if item.status != .done { return true }', duplicate)
        self.assertIn('return item.evidence.contains { previous in overlaps(previous.start, previous.end) }', duplicate)
        self.assertIn('start < current.end && current.start < end', duplicate)
        self.assertNotRegex(duplicate, r'if item.kind == \.suggestion \{ return true \}')

    def test_closed_topic_replay_uses_frozen_block_range(self):
        runtime = read('VoiceCore/Sources/VoiceCore/LiveStandRuntime.swift')
        self.assertIn('let closedTopics = blocks.filter { $0.status == "closed" }', runtime)
        duplicate = runtime.split('duplicate: {', 1)[1].split('let migrated', 1)[0]
        self.assertIn('item.kind == .topic, let block = closedTopics.first(where: { standEqual($0.id, item.id) })', duplicate)
        self.assertIn('return overlaps(Double(block.start) / 1000, Double(end) / 1000)', duplicate)
        self.assertIn(r'block.end ?? block.evidence.map(\.end).max() ?? block.start', duplicate)
        self.assertNotIn('guard item.kind != .topic else { return false }', duplicate)
        self.assertIn('topicBlock(for: item.evidence, onlyOpen: true) ?? ungroupedBlock', runtime)
        self.assertIn('guard !Self.isUngrouped(block), (!onlyOpen || block.status == "open") else { return false }', runtime)

    def test_v2_markers_cannot_fall_back_to_legacy_without_schema(self):
        migration = read('VoiceCore/Sources/VoiceCore/LiveStandMigration.swift')
        # Check executable code, not comments; derive markers from the same wire
        # keys the decoders use. A second, hand-maintained list is not a contract.
        migration = re.sub(r'/\*.*?\*/|//[^\n]*', '', migration, flags=re.S)
        for name, path in (('LiveStandV2', 'LiveStandV2'), ('LiveState', 'LiveMeeting')):
            model = read(f'VoiceCore/Sources/VoiceCore/{path}.swift').split(f'public struct {name}:', 1)[1].split('\n}', 1)[0]
            model = re.sub(r'/\*.*?\*/|//[^\n]*', '', model, flags=re.S)
            self.assertRegex(model, r'(?m)^    enum CodingKeys: String, CodingKey' + (r', CaseIterable' if name == 'LiveStandV2' else '') + r' \{')
            self.assertIn('decoder.container(keyedBy: CodingKeys.self)', model)
        self.assertRegex(migration, r'static var v2ExclusivePayloadKeys: \[LiveStandV2.CodingKeys\] \{\s*'
                         r'LiveStandV2.CodingKeys.allCases.filter \{\s*'
                         r'\$0 != \.schema && LiveState.CodingKeys\(rawValue: \$0.rawValue\) == nil\s*\}\s*\}')
        decode = migration.split('public static func decode(from decoder:', 1)[1].split('private struct Opened', 1)[0]
        self.assertIn('decoder.container(keyedBy: LiveStandV2.CodingKeys.self)', decode)
        self.assertRegex(decode, r'guard v2ExclusivePayloadKeys.allSatisfy\(\{ !fields.contains\(\$0\) \}\) else \{\s*throw StandMigrationError.unknownSchema')
        self.assertLess(decode.index('guard v2ExclusivePayloadKeys'), decode.index('return migrate('))
        self.assertIn('fields.contains(.schema), try !fields.decodeNil(forKey: .schema)', decode)
        self.assertIn('schema == "lva.stand/2" else { throw StandMigrationError.unknownSchema }', decode)
        self.assertIn('return migrate(try archive(LiveState(from: decoder)))', decode)
        for path in ('VoiceCore/Sources/VoiceCore/Meetings.swift', 'VoiceCore/Sources/VoiceCore/LiveMeetingSession.swift'):
            self.assertIn('StandMigration.decode(from:', read(path))

    def test_v2_runtime_updates_items_and_confirmation_status(self):
        runtime = read('VoiceCore/Sources/VoiceCore/LiveStandRuntime.swift')
        # Check the writes in their executable branches, not just API names.
        self.assertRegex(runtime, r'if let \(b, i\) = itemPosition\(item.id\) \{\s*'
                         r'let kind = blocks\[b\].items\[i\].kind\s*'
                         r'blocks\[b\].items\[i\] = item\s*'
                         r'blocks\[b\].items\[i\].kind = kind')
        confirm = runtime.split('public mutating func confirmDone(', 1)[-1].split('public mutating func discard(', 1)[0]
        self.assertRegex(confirm, r'else \{ return false \}\s*'
                         r'blocks\[b\].items\[i\].status = blocks\[b\].items\[i\].kind == "question" \? "answered" : "done"\s*'
                         r'return true')

    def test_v2_recommendation_actions_checkpoint_only_accepted_changes(self):
        model = read('iPhone/LiveMeeting/LiveMeetingModel.swift')
        for action in ('adoptRecommendation', 'discardRecommendation'):
            self.assertRegex(model, r'func ' + action + r'\(_ id: String\) \{ if live\.' + action
                             + r'\(id\) \{ checkpoint\(\) \} \}')

    def test_v2_session_and_actions_are_the_persisted_model_boundary(self):
        model = read('iPhone/LiveMeeting/LiveMeetingModel.swift')
        self.assertIn('@Published private(set) var live = LiveStandV2()', model)
        self.assertIn('typealias SessionFile = LiveMeetingSession', model)
        for action in ('func confirmDone(', 'func discard(', 'func setMarker(', 'func pause(', 'func evidence('):
            self.assertIn(action, model)
        session = read('VoiceCore/Sources/VoiceCore/LiveMeetingSession.swift')
        self.assertIn('StandMigration.decode(from:', session)
        self.assertIn('public var live: LiveStandV2', session)
        self.assertIn('public var markers:', session)
        archive = read('VoiceCore/Sources/VoiceCore/Meetings.swift')
        self.assertIn('public var liveStand: LiveStandV2?', archive)
        self.assertIn('doc.liveStand = live.liveStand', archive)
        self.assertIn('liveStand: session.live', read('iPhone/MeetingLibrary.swift'))
        self.assertIn('LiveRefinement.displayTarget(for: id, in: content.segments)', read('iPhone/LiveMeeting/LiveMeetingViews.swift'))

    def test_v2_refinement_keeps_historical_evidence_and_resolves_prompt_pieces(self):
        core = read('VoiceCore/Sources/VoiceCore/LiveRefinement.swift')
        v2 = core.split('extension LiveStandV2 {', 1)[1].split('extension LiveState {', 1)[0]
        self.assertIn('transcript_version += 1', v2)
        self.assertIn('processed_through = min(processed_through', v2)
        self.assertNotIn('.evidence =', v2)
        self.assertIn('LivePromptBuilder.pieces(base).first(where: { $0.id == segmentId })', core)

    def test_prompt_label_requires_line_acoustics(self):
        core = read('VoiceCore/Sources/VoiceCore/LiveHallucination.swift')
        self.assertNotIn('withoutPromptLabel', core)
        refiner = read('iPhone/LiveMeeting/LiveRefiner.swift')
        self.assertIn('clearMs: chunk.clearMilliseconds(from: line.start, to: line.end)', refiner)
        chunker = read('VoiceCore/Sources/VoiceCore/LiveChunker.swift')
        self.assertIn('if window.clear { clearFrames.append(offset..<offset + window.samples.count) }', chunker)
        self.assertIn('min(upper, $1.upperBound) - max(lower, $1.lowerBound)', chunker)

    def test_locale_equivalence_and_explicit_region(self):
        core = read('VoiceCore/Sources/VoiceCore/LiveLanguageLock.swift')
        self.assertIn('current.language.languageCode == requested.language.languageCode', core)
        self.assertIn('!explicitRegion || current.region == requested.region', core)
        capture = read('iPhone/LiveMeeting/LiveCapture.swift')
        self.assertIn('selected != "auto" && Locale(identifier: selected).region != nil', capture)
        self.assertIn('let requested = explicitRegion ? selected : language', capture)

    def test_locale_handover_prepares_then_drains_before_invalidating(self):
        capture = read('iPhone/LiveMeeting/LiveCapture.swift')
        method = capture.split('private func replaceRecognitionLanguage(', 1)[-1].split('private func generationMatches', 1)[0]
        self.assertIn('LiveLanguageLock.equivalentLocale', method)
        self.assertIn('let (previousInput, boundary)', method)
        boundary = method.index('let (previousInput, boundary)')
        for preparation in ('== .installed', 'next.start(inputSequence: stream)', 'AVAudioConverter(from: mic, to: format)'):
            self.assertIn(preparation, method)
            self.assertLess(method.index(preparation), boundary)
        for step in ('previousInput?.finish()', 'previous.finalizeAndFinishThroughEndOfInput()',
                     'await previousResults.value', 'recognitionGeneration += 1'):
            self.assertIn(step, method)
        finish = method.index('previousInput?.finish()')
        finalize = method.index('previous.finalizeAndFinishThroughEndOfInput()')
        drain = method.index('await previousResults.value')
        invalidate = method.index('recognitionGeneration += 1')
        self.assertLess(boundary, finish)
        self.assertLess(finish, finalize)
        self.assertLess(finalize, drain)
        self.assertLess(drain, invalidate)
        self.assertIn('Self.bounded(3)', method)
        self.assertIn('Self.boundedThrowing(3)', method)
        self.assertIn('onRefinementGap?(LiveRefinementRange(start: previousOffset, end: boundary))', method)
        self.assertIn('recognitionLanguage = locale.identifier', method)
        self.assertNotIn('onUpdate?(Update())', method[:boundary])
        for teardown in ('input = nil', 'analyzer = nil', 'results?.cancel()', 'recognitionGeneration += 1'):
            self.assertNotIn(teardown, method[:boundary])
        self.assertIn('let resumed = lock.withLock {', method)
        self.assertIn('onRefinementGap?(LiveRefinementRange(start: boundary, end: resumed))', method)
        self.assertIn('if let languageHandover { _ = await Self.bounded(15)', capture)
        self.assertIn('finalized = finalized && drained', method)
        self.assertIn('if (!finalized || failed)', method)
        self.assertIn('catch { once.resume(false) }', capture)

    def test_partial_overlay_retains_sources_and_unresolved_evidence(self):
        core = read('VoiceCore/Sources/VoiceCore/LiveRefinement.swift')
        self.assertIn('fullyCovered', core)
        self.assertIn('!fullyCovered(start: s.start, end: s.end, by: refined)', core)
        self.assertNotIn('segments.removeAll', core)
        self.assertNotIn('segments = LiveRefinement.preferredSegments(segments)', core)
        self.assertIn('fullyCovered(start: old.start, end: old.end', core)
        model = read('iPhone/LiveMeeting/LiveMeetingModel.swift')
        self.assertIn('transcription.collect(u.finals, into: &segments)', model)
        self.assertIn('segments += finals', read('VoiceCore/Sources/VoiceCore/TranscriptionFlow.swift'))

    def test_echo_requires_acoustics_and_rejected_ranges_keep_apple(self):
        core = read('VoiceCore/Sources/VoiceCore/LiveHallucination.swift')
        self.assertIn('clearMs < 300 || (wholeSectionIsEcho && nearSilence)', core)
        refiner = read('iPhone/LiveMeeting/LiveRefiner.swift')
        self.assertIn('wholeSectionIsEcho:', refiner)
        self.assertIn('nearSilence:', refiner)
        self.assertIn('discardedRanges', refiner)
        self.assertIn('onDeferred?(range)', refiner)
        self.assertIn('ranges: result.discardedRanges', refiner)
        self.assertIn('case lines, language, prob', refiner)

    def test_callback_never_waits_for_ring_consumer(self):
        core = read('VoiceCore/Sources/VoiceCore/LiveRefinement.swift')
        self.assertIn('os_unfair_lock_trylock', core)
        self.assertIn('guard tryLock() else { discard(', core)
        self.assertIn('producerMissed', core)
        self.assertIn('publishMissed()', core)
        capture = read('iPhone/LiveMeeting/LiveCapture.swift')
        drain = capture.split('private func drainRefinement()', 1)[1].split('private func flushRefinement()', 1)[0]
        self.assertNotIn('lock.lock()', drain)
        self.assertIn('ring.publishMissed()', capture)

    def test_stop_defers_active_range_without_awaiting_native_return(self):
        refiner = read('iPhone/LiveMeeting/LiveRefiner.swift')
        stop = refiner.split('func stop()', 1)[1]
        self.assertIn('if let activeRange', stop)
        self.assertIn('onDeferred?(activeRange)', stop)
        self.assertNotIn('await worker.value', stop)
        self.assertIn('guard !stopped', refiner)
        self.assertIn('defer { activeRange = nil }', refiner)
        self.assertIn('await self.drain()', refiner)
        self.assertIn('guard let self else { return }', refiner)
        self.assertIn('if worker == nil { session = nil }', stop)

    def test_async_capture_has_no_unavailable_lock_calls(self):
        capture = read('iPhone/LiveMeeting/LiveCapture.swift')
        # Inspect complete top-level method bodies, including nested closures.
        bodies = re.findall(r'(?ms)^    (?:private |static )?func [^\n]*async[^\n]*\{\n(.*?)^    \}', capture)
        self.assertGreaterEqual(len(bodies), 6)
        for body in bodies:
            self.assertNotRegex(body, r'\.lock\(\)|\.unlock\(\)')
        self.assertNotRegex(capture.split('private static func consume(', 1)[1], r'\.lock\(\)|\.unlock\(\)')
        self.assertIn('final class LiveCapture: @unchecked Sendable', capture)
        strict = read('scripts/validate_live_swift6.sh')
        self.assertIn('SWIFT_VERSION=6.0', strict)
        self.assertIn('SWIFT_STRICT_CONCURRENCY=complete', strict)

    def test_loading_marker_precedes_load_transcribing_precedes_inference(self):
        native = read('iPhone/Engines/WhisperBridge.mm')
        loads = list(re.finditer(r'(?:held->)?context.reset\(whisper_init_from_file_with_params', native))
        self.assertEqual(len(loads), 4)
        for load in loads:
            self.assertTrue(native[:load.start()].rstrip().endswith('phase_marker("loading");'))
        self.assertRegex(native, r'phase_marker\("transcribing"\);\s*const int status = whisper_full')
        phase = native.split('static void language_phase(', 1)[1].split('struct LVPhaseEnd', 1)[0]
        self.assertNotIn('"transcribing"', phase)
        cpu = read('iPhone/CPULocalProviders.swift')
        self.assertNotIn('inferenceMarker("transcribing")', cpu)

    def test_changed_sources_use_lf_and_generator_parses_without_running(self):
        paths = ['THIRD_PARTY_NOTICES.md', 'scripts/generate_project.py',
                 'scripts/test_live_refinement_contracts.py', 'scripts/test_whisper_contracts.py',
                 'scripts/validate_live_swift6.sh', 'iPhone/LiveMeeting/LiveMeetingViews.swift',
                 'VoiceCore/Tests/VoiceCoreTests/LiveRefinementTests.swift',
                 'VoiceCore/Sources/VoiceCore/Meetings.swift',
                 'VoiceCore/Sources/VoiceCore/LiveMeeting.swift',
                 'iPhone/CPULocalProviders.swift', 'iPhone/LocalProviders.swift',
                 'iPhone/MeetingLibrary.swift', 'iPhone/Engines/LVEngines.h',
                 'iPhone/Engines/WhisperBridge.mm']
        paths += ['VoiceCore/Sources/VoiceCore/' + name + '.swift' for name in
                  ('LiveChunker', 'LiveLanguageLock', 'LiveHallucination', 'LiveRefinement',
                   'LiveStandRuntime', 'LiveMeetingSession', 'LiveStandMigration')]
        paths += ['VoiceCore/Tests/VoiceCoreTests/LiveStandSessionTests.swift']
        paths += ['iPhone/LiveMeeting/' + name + '.swift' for name in
                  ('LiveCapture', 'LiveRefiner', 'LiveMeetingModel', 'LiveSummarizer')]
        for path in paths:
            with self.subTest(path=path):
                # Windows checkouts may use CRLF; only stray CR is a defect.
                self.assertFalse(b'\r' in (ROOT / path).read_bytes().replace(b'\r\n', b'\n'), path)
        ast.parse(read('scripts/generate_project.py'))

    def test_deferred_ranges_survive_archive_import(self):
        archive = read('VoiceCore/Sources/VoiceCore/Meetings.swift')
        self.assertIn('public var deferredRefinement: [LiveRefinementRange]?', archive)
        self.assertIn('doc.deferredRefinement = live.deferredRefinement', archive)
        self.assertIn('existing.deferredRefinement', archive)
        self.assertIn('deferredRefinement: session.deferredRefinement', read('iPhone/MeetingLibrary.swift'))

    def test_release_and_lifecycle_do_not_block_main_actor(self):
        refiner = read('iPhone/LiveMeeting/LiveRefiner.swift')
        release = refiner.split('deinit {', 1)[1].split('\n}', 1)[0]
        self.assertIn('DispatchQueue.global', release)
        capture = read('iPhone/LiveMeeting/LiveCapture.swift')
        for method in ('start()', 'stop()', 'teardown(finalize:', 'startPipeline('):
            self.assertRegex(capture, r'@MainActor\s+(?:private )?func ' + re.escape(method))

    def test_softmax_numeric_boundaries_from_native_expression(self):
        bridge = read('iPhone/Engines/WhisperBridge.mm')
        self.assertIn('std::exp(double(score - best))', bridge)
        self.assertIn('probability = sum > 0 ? 1.0 / sum : 0;', bridge)
        self.assertIn('if (guess || std::strcmp(options.language, "auto") == 0)', bridge)
        self.assertIn('if (language && std::strcmp(language, "auto") != 0) options.language = language;', bridge)
        # Numeric boundary checks supplement the source contract, not execution of C++.
        for scores, expected in [([0, math.log(4)], 0.8), ([0, math.log(9)], 0.9),
                                 ([1000, 1000], 0.5)]:
            best = max(scores)
            self.assertAlmostEqual(1 / sum(math.exp(score - best) for score in scores), expected)

    def test_all_native_mutations_take_gate(self):
        bridge = read('iPhone/Engines/WhisperBridge.mm')
        for signature in ('static int transcribe(', 'LVWhisperContext *lv_whisper_load('):
            body = bridge.split(signature, 1)[1].split('whisper_log_set', 1)[0]
            self.assertIn('if (!acquire_whisper(lock, &deadline))', body)
        for signature in ('void lv_whisper_free(', 'int32_t lv_whisper_count('):
            body = bridge.split(signature, 1)[1].split('\n}', 1)[0]
            self.assertIn('lock(whisper_mutex)', body)
        self.assertRegex(bridge, r'if \(!context\) \{\s*phase_marker\("loading"\);\s*context.reset\(whisper_init_from_file_with_params')

    def test_short_ring_gap_and_empty_result_preserve_fallback(self):
        core = read('VoiceCore/Sources/VoiceCore/LiveRefinement.swift')
        self.assertIn('boundaryBefore', core)
        self.assertIn('!lines.isEmpty', core)
        capture = read('iPhone/LiveMeeting/LiveCapture.swift')
        self.assertIn('if packet.boundaryBefore', capture)

    def test_context_and_global_serialization(self):
        bridge = read('iPhone/Engines/WhisperBridge.mm')
        for api in ('lv_whisper_load', 'lv_whisper_free', 'lv_whisper_run'):
            self.assertIn(api, read('iPhone/Engines/LVEngines.h'))
            self.assertIn(api, bridge)
        self.assertIn('std::timed_mutex whisper_mutex', bridge)
        self.assertIn('try_lock_for', bridge)
        self.assertIn('std::exp(double(score - best))', bridge)
        self.assertIn('@"prob"', bridge)
        self.assertNotIn('whisper_lang_auto_detect(', bridge)

    def test_capture_queue_boundaries_and_fallback(self):
        capture = read('iPhone/LiveMeeting/LiveCapture.swift')
        self.assertIn('LiveAudioRing', capture)
        self.assertIn('startFrame: writtenFrames', capture)
        self.assertIn('refinementQueue', capture)
        self.assertIn('flushRefinement', capture)
        self.assertIn('setVoiceProcessingEnabled', capture)
        self.assertIn('func followLanguage', capture)
        self.assertIn('== .installed', capture)
        self.assertNotIn('downloadAndInstall', capture)
        refiner = read('iPhone/LiveMeeting/LiveRefiner.swift')
        for marker in ('CPULocalProviders.shared', 'LiveLanguageLock', 'LiveHallucination',
                       'thermal >= .serious', 'pending.count > 3', 'deferChunk', 'cancel()'):
            self.assertIn(marker, refiner)

    def test_replacement_and_stale_summary_guard(self):
        model = read('iPhone/LiveMeeting/LiveMeetingModel.swift')
        for path in ('iPhone/LiveMeeting/LiveMeetingModel.swift', 'iPhone/LiveMeeting/LiveMeetingViews.swift'):
            self.assertNotRegex(read(path), r'(?m)^(?:<<<<<<<|=======|>>>>>>>)')
        self.assertIn('transcription?.refine(', model)
        self.assertIn('live.replaceRefined', read('VoiceCore/Sources/VoiceCore/TranscriptionFlow.swift'))
        self.assertIn('let transcriptVersion = live.transcript_version', model)
        self.assertIn('guard transcriptVersion == live.transcript_version else { return false }', model)
        self.assertNotIn('live.transcriptVersion', model)
        self.assertIn('preferredSegments', read('iPhone/LiveMeeting/LiveSummarizer.swift'))
        core = read('VoiceCore/Sources/VoiceCore/LiveMeeting.swift')
        self.assertIn('decodeIfPresent(Bool.self, forKey: .refined) ?? false', core)

    def test_apple_keeps_region(self):
        source = read('iPhone/LocalProviders.swift')
        method = source.split('static func speechLocale()', 1)[1].split('static func capabilities', 1)[0]
        self.assertIn('string(forKey: "sttLanguage")', method)

    def test_sources_and_attribution(self):
        generator = read('scripts/generate_project.py')
        for name in ('LiveChunker', 'LiveLanguageLock', 'LiveHallucination', 'LiveRefinement'):
            self.assertIn(name, generator)
            self.assertIn(name, read('VoiceCore/Tests/VoiceCoreTests/LiveRefinementTests.swift'))
        self.assertIn('LiveRefiner', generator)
        self.assertIn('Copyright (c) 2026 Frigade', read('THIRD_PARTY_NOTICES.md'))


class Counterprobes(unittest.TestCase):
    def test_contracts_reject_removed_fixes_without_touching_worktree(self):
        native = 'iPhone/Engines/WhisperBridge.mm'
        model = 'iPhone/LiveMeeting/LiveMeetingModel.swift'
        core = 'VoiceCore/Sources/VoiceCore/LiveRefinement.swift'
        mutations = [
            (core, '$0.start < s.start - 0.75 || $0.end > s.end + 0.75', 'true', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            (core, '$0.start < s.start - 0.75 || $0.end > s.end + 0.75', 'false', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            (core, '$0.start < s.start - 0.75', '$0.start < s.start', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            (core, '$0.end > s.end + 0.75', '$0.end > s.end', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            (core, 'allowingAdditional: Bool = false', 'allowingAdditional: Bool = true', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            (core, 'compatibleSpeakers(a, b), preservesMeaning(a.text, b.text)', 'compatibleSpeakers(a, b)', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            (core, r'[^\s.,;:!?]\S*', r'\S+', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            (core, 'found.append((match.range.location, "number:" + String(text[range])))', '// lost digit values', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            (core, 'word.contains(where: { $0.isNumber })', 'false', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            (core, 'numberWord.firstMatch(in: word, range: NSRange(word.startIndex..., in: word)) != nil', 'false', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            (core, 'found.append((match.range.location, "number-word:" + word))', '// lost number words', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            (core, 'let negative = word.replacingOccurrences(of: "’", with: "\'")', 'let negative = word', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            (core, 'negations.contains(negative) || negative.hasSuffix("n\'t")', 'false', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            (core, 'found.append((match.range.location, "negation:" + negative))', '// lost negations', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            (core, 'for (offset, unit) in text.utf16.enumerated() where unit == 63', 'for (offset, unit) in text.utf16.enumerated() where unit == 0', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            (core, 'found.append((offset, "question"))', '// lost questions', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            (core, '$0.offset == $1.offset ? $0.key < $1.key : $0.offset < $1.offset', '$0.key < $1.key', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            (core, 'if !allowingAdditional { return required == actual }', 'if !allowingAdditional { return true }', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            (core, 'var index = 0', 'var index = 1', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            (core, 'for marker in actual where index < required.count', 'for marker in actual.reversed() where index < required.count', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            (core, 'if marker == required[index] { index += 1 }', 'if required.contains(marker) { index += 1 }', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            (core, 'return index == required.count', 'return true', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            ('VoiceCore/Tests/VoiceCoreTests/LiveRefinementTests.swift', '("Wir haben den Auftrag verstanden.", "Morgen beginnen wir nicht.")', '', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            ('VoiceCore/Tests/VoiceCoreTests/LiveRefinementTests.swift', '("Wir haben den Auftrag verstanden.", "Morgen zahlen wir 20 Euro.")', '', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            ('VoiceCore/Tests/VoiceCoreTests/LiveRefinementTests.swift', '("Wir haben den Auftrag verstanden.", "Beginnen wir morgen?")', '', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            ('VoiceCore/Tests/VoiceCoreTests/LiveRefinementTests.swift', '("Wir beginnen nicht.", "Wir beginnen. Morgen geht es weiter.")', '', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            ('VoiceCore/Tests/VoiceCoreTests/LiveRefinementTests.swift', 'preferredSegments(archived), [live], live.text', 'preferredSegments(archived), archived, live.text', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            ('VoiceCore/Tests/VoiceCoreTests/LiveRefinementTests.swift', 'preferredSegments(archived), archived, original', 'preferredSegments(archived), [live], original', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            ('VoiceCore/Tests/VoiceCoreTests/LiveRefinementTests.swift', 'preferredSegments([final, live]).count, 2, extra', 'preferredSegments([final, live]).count, 1, extra', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            ('VoiceCore/Tests/VoiceCoreTests/LiveRefinementTests.swift', 'preferredSegments([final, live]), [live]', 'preferredSegments([final, live]), [final, live]', 'test_extended_coverage_preserves_ordered_meaning_and_strict_near_ranges'),
            (core, 'let covering = refined.filter {', 'let covering = refined.filter { !paired.contains($0.id) &&', 'test_full_coverage_can_reuse_a_live_line_for_several_final_lines'),
            (core, 'replacements[s.id] = covering.max', 'paired.formUnion(covering.map(\\.id))\n                    replacements[s.id] = covering.max', 'test_full_coverage_can_reuse_a_live_line_for_several_final_lines'),
            (core, 'paired.insert(match.id)', '// removed pair consumption', 'test_full_coverage_can_reuse_a_live_line_for_several_final_lines'),
            (core, 'fullyCovered(start: s.start, end: s.end, by: covering)', 'true', 'test_full_coverage_can_reuse_a_live_line_for_several_final_lines'),
            (core, 'preservesMeaning(s.text, covering.map(\\.text).joined(separator: " "), allowingAdditional: extendsBeyond)', 'true', 'test_full_coverage_can_reuse_a_live_line_for_several_final_lines'),
            ('VoiceCore/Sources/VoiceCore/LiveMeeting.swift', 'guard items[i].status != .done else { continue }', '// terminal guard removed', 'test_terminal_duplicates_are_frozen_before_projection_merge'),
            ('VoiceCore/Sources/VoiceCore/LiveStandRuntime.swift', 'return item.evidence.contains { previous in overlaps(previous.start, previous.end) }', 'return true', 'test_terminal_dedup_requires_original_audio_overlap'),
            ('VoiceCore/Sources/VoiceCore/LiveStandRuntime.swift', 'start < current.end && current.start < end', 'true', 'test_terminal_dedup_requires_original_audio_overlap'),
            ('VoiceCore/Sources/VoiceCore/LiveStandRuntime.swift', 'return item.evidence.contains { previous in overlaps(previous.start, previous.end) }', 'if item.kind == .suggestion { return true }\n            return item.evidence.contains { previous in overlaps(previous.start, previous.end) }', 'test_terminal_dedup_requires_original_audio_overlap'),
            ('VoiceCore/Sources/VoiceCore/LiveStandRuntime.swift', 'return overlaps(Double(block.start) / 1000, Double(end) / 1000)', 'return false', 'test_closed_topic_replay_uses_frozen_block_range'),
            ('VoiceCore/Sources/VoiceCore/LiveStandRuntime.swift', r'block.end ?? block.evidence.map(\.end).max() ?? block.start', 'block.start', 'test_closed_topic_replay_uses_frozen_block_range'),
            ('VoiceCore/Sources/VoiceCore/LiveStandMigration.swift', 'LiveStandV2.CodingKeys.allCases.filter {\n            $0 != .schema && LiveState.CodingKeys(rawValue: $0.rawValue) == nil\n        }', '[.summary_evidence, .blocks, .agenda, .recommendations, .transcript_version, .processed_through, .stale_epochs, .legacy_v1]', 'test_v2_markers_cannot_fall_back_to_legacy_without_schema'),
            ('VoiceCore/Sources/VoiceCore/LiveStandMigration.swift', 'LiveState.CodingKeys(rawValue: $0.rawValue) == nil', 'true', 'test_v2_markers_cannot_fall_back_to_legacy_without_schema'),
            ('VoiceCore/Sources/VoiceCore/LiveStandMigration.swift', 'v2ExclusivePayloadKeys.allSatisfy({ !fields.contains($0) })', 'true', 'test_v2_markers_cannot_fall_back_to_legacy_without_schema'),
            ('VoiceCore/Sources/VoiceCore/LiveStandMigration.swift', 'try !fields.decodeNil(forKey: .schema)', 'true', 'test_v2_markers_cannot_fall_back_to_legacy_without_schema'),
            ('VoiceCore/Sources/VoiceCore/LiveStandRuntime.swift', 'blocks[b].items[i] = item', '// item update disabled', 'test_v2_runtime_updates_items_and_confirmation_status'),
            ('VoiceCore/Sources/VoiceCore/LiveStandRuntime.swift', 'if let (b, i) = itemPosition(item.id) {', 'if false, let (b, i) = itemPosition(item.id) {', 'test_v2_runtime_updates_items_and_confirmation_status'),
            ('VoiceCore/Sources/VoiceCore/LiveStandRuntime.swift', 'blocks[b].items[i].status = blocks[b].items[i].kind == "question" ? "answered" : "done"', '// confirmation status disabled', 'test_v2_runtime_updates_items_and_confirmation_status'),
            (model, 'if live.adoptRecommendation(id) { checkpoint() }', 'if live.adoptRecommendation(id) { }', 'test_v2_recommendation_actions_checkpoint_only_accepted_changes'),
            (model, 'if live.discardRecommendation(id) { checkpoint() }', 'if live.discardRecommendation(id) { }', 'test_v2_recommendation_actions_checkpoint_only_accepted_changes'),
            (model, '@Published private(set) var live = LiveStandV2()', '@Published private(set) var live = LiveState()', 'test_v2_session_and_actions_are_the_persisted_model_boundary'),
            ('VoiceCore/Sources/VoiceCore/LiveMeetingSession.swift', 'StandMigration.decode(from:', 'LiveStandV2(from:', 'test_v2_session_and_actions_are_the_persisted_model_boundary'),
            ('iPhone/MeetingLibrary.swift', 'liveStand: session.live', 'liveStand: nil', 'test_v2_session_and_actions_are_the_persisted_model_boundary'),
            (core, 'transcript_version += 1', '// missing version advance', 'test_v2_refinement_keeps_historical_evidence_and_resolves_prompt_pieces'),
            (core, 'LivePromptBuilder.pieces(base).first(where: { $0.id == segmentId })', 'nil', 'test_v2_refinement_keeps_historical_evidence_and_resolves_prompt_pieces'),
            (native, 'std::exp(double(score - best))', 'std::exp(double(score))', 'test_context_and_global_serialization'),
            (native, 'if (!acquire_whisper(lock, &deadline))', 'if (false)', 'test_all_native_mutations_take_gate'),
            (model, 'transcriptVersion == live.transcript_version', 'true', 'test_replacement_and_stale_summary_guard'),
            (model, 'let transcriptVersion = live.transcript_version', 'let transcriptVersion = live.transcriptVersion', 'test_replacement_and_stale_summary_guard'),
            (model, 'import SwiftUI', '<<<<<<< HEAD\nimport SwiftUI', 'test_replacement_and_stale_summary_guard'),
            ('iPhone/LiveMeeting/LiveMeetingViews.swift', 'import SwiftUI', '<<<<<<< HEAD\nimport SwiftUI', 'test_replacement_and_stale_summary_guard'),
            (core, '!lines.isEmpty', 'true', 'test_short_ring_gap_and_empty_result_preserve_fallback'),
            ('iPhone/MeetingLibrary.swift', 'deferredRefinement: session.deferredRefinement', 'deferredRefinement: nil', 'test_deferred_ranges_survive_archive_import'),
            ('iPhone/LocalProviders.swift', 'string(forKey: "sttLanguage")', 'string(forKey: "primaryCode")', 'test_apple_keeps_region'),
            (core, '!fullyCovered(start: s.start, end: s.end, by: refined)', '!refined.contains { $0.start < s.end && $0.end > s.start }', 'test_partial_overlay_retains_sources_and_unresolved_evidence'),
            (core, 'fullyCovered(start: old.start, end: old.end', 'fullyCovered(start: 0, end: 0', 'test_partial_overlay_retains_sources_and_unresolved_evidence'),
            ('VoiceCore/Sources/VoiceCore/LiveHallucination.swift', 'clearMs < 300 || (wholeSectionIsEcho && nearSilence)', 'true', 'test_echo_requires_acoustics_and_rejected_ranges_keep_apple'),
            ('iPhone/LiveMeeting/LiveRefiner.swift', 'ranges: result.discardedRanges', 'ranges: []', 'test_echo_requires_acoustics_and_rejected_ranges_keep_apple'),
            (core, 'guard tryLock() else { discard(', 'guard true else { discard(', 'test_callback_never_waits_for_ring_consumer'),
            ('iPhone/LiveMeeting/LiveCapture.swift', 'let packet = ring.pop()', 'lock.lock(); let packet = ring.pop(); lock.unlock()', 'test_callback_never_waits_for_ring_consumer'),
            ('iPhone/LiveMeeting/LiveRefiner.swift', 'if let activeRange { onDeferred?(activeRange) }', 'if let worker { await worker.value }', 'test_stop_defers_active_range_without_awaiting_native_return'),
            ('iPhone/LiveMeeting/LiveCapture.swift', 'let (previousInput, boundary) = lock.withLock {', 'lock.lock()\n        let (previousInput, boundary) = lock.withLock {', 'test_async_capture_has_no_unavailable_lock_calls'),
            (native, 'phase_marker("loading");', '// omitted loading phase', 'test_loading_marker_precedes_load_transcribing_precedes_inference'),
            (native, 'phase_marker("transcribing");', '// omitted inference phase', 'test_loading_marker_precedes_load_transcribing_precedes_inference'),
            ('VoiceCore/Sources/VoiceCore/LiveHallucination.swift', '// Ein Vokabularwort vor einem Doppelpunkt', 'line = withoutPromptLabel(line, prompt: prompt) //', 'test_prompt_label_requires_line_acoustics'),
            ('iPhone/LiveMeeting/LiveRefiner.swift', 'clearMs: chunk.clearMilliseconds(from: line.start, to: line.end)', 'clearMs: chunk.clearMs', 'test_prompt_label_requires_line_acoustics'),
            ('VoiceCore/Sources/VoiceCore/LiveChunker.swift', 'if window.clear { clearFrames.append(offset..<offset + window.samples.count) }', 'clearFrames.append(offset..<offset + window.samples.count)', 'test_prompt_label_requires_line_acoustics'),
            ('VoiceCore/Sources/VoiceCore/LiveLanguageLock.swift', 'current.language.languageCode == requested.language.languageCode', 'current.identifier == requested.identifier', 'test_locale_equivalence_and_explicit_region'),
            ('VoiceCore/Sources/VoiceCore/LiveLanguageLock.swift', '!explicitRegion || current.region == requested.region', 'true', 'test_locale_equivalence_and_explicit_region'),
            ('iPhone/LiveMeeting/LiveCapture.swift', 'let requested = explicitRegion ? selected : language', 'let requested = language', 'test_locale_equivalence_and_explicit_region'),
            ('iPhone/LiveMeeting/LiveCapture.swift', 'previous.finalizeAndFinishThroughEndOfInput()', 'previous.cancelAndFinishNow()', 'test_locale_handover_prepares_then_drains_before_invalidating'),
            ('iPhone/LiveMeeting/LiveCapture.swift', 'await previousResults.value', '// no drain', 'test_locale_handover_prepares_then_drains_before_invalidating'),
            ('iPhone/LiveMeeting/LiveCapture.swift', 'Self.boundedThrowing(3)', 'Self.boundedThrowing(300)', 'test_locale_handover_prepares_then_drains_before_invalidating'),
            ('iPhone/LiveMeeting/LiveCapture.swift', 'onRefinementGap?(LiveRefinementRange(start: previousOffset, end: boundary))', '// lost old results', 'test_locale_handover_prepares_then_drains_before_invalidating'),
            ('iPhone/LiveMeeting/LiveCapture.swift', 'onRefinementGap?(LiveRefinementRange(start: boundary, end: resumed))', '// lost handover audio', 'test_locale_handover_prepares_then_drains_before_invalidating'),
            ('iPhone/LiveMeeting/LiveCapture.swift', '== .installed', '!= .installed', 'test_locale_handover_prepares_then_drains_before_invalidating'),
            ('iPhone/LiveMeeting/LiveCapture.swift', 'let requested = explicitRegion ? selected : language', 'let requested = explicitRegion ? selected : language\n        input = nil; analyzer = nil; results?.cancel()', 'test_locale_handover_prepares_then_drains_before_invalidating'),
            ('iPhone/LiveMeeting/LiveCapture.swift', 'finalized = finalized && drained', 'finalized = true', 'test_locale_handover_prepares_then_drains_before_invalidating'),
            ('iPhone/LiveMeeting/LiveCapture.swift', 'catch { once.resume(false) }', 'catch { once.resume(true) }', 'test_locale_handover_prepares_then_drains_before_invalidating'),
        ]
        original = read
        for path, before, after, test in mutations:
            with self.subTest(test=test):
                source = original(path)
                self.assertIn(before, source)
                changed = source.replace(before, after)
                with patch.object(sys.modules[__name__], 'read', side_effect=lambda p: changed if p == path else original(p)):
                    result = unittest.TestResult()
                    LiveRefinementContracts(test).run(result)
                self.assertEqual(len(result.errors), 0, 'Counterprobe must fail an assertion, not crash')
                self.assertGreater(len(result.failures), 0, 'Removed fix escaped the contract')


if __name__ == '__main__':
    unittest.main()
