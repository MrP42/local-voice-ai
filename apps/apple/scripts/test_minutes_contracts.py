"""Offline source contracts and in-memory counterprobes for #801 T4a."""
import ast
import json
import plistlib
from pathlib import Path
import sys
import re
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]


def read(path):
    file = ROOT / path
    return file.read_text(encoding='utf-8') if file.exists() else ''


class MinutesContracts(unittest.TestCase):
    maxDiff = 500

    def test_review_quote_attribution_and_consent_guards(self):
        core = read('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift')
        archive = read('VoiceCore/Sources/VoiceCore/Meetings.swift')
        app = read('iPhone/MeetingLibrary.swift')
        schema = json.loads(re.search(r'schema = #"(.*?)"#', core)[1])
        item = schema['properties']['items']['items']
        self.assertIn('quote', item['required'])
        self.assertIn('assignee', item['properties'])
        self.assertIn('due', item['properties'])
        for token in ('MeetingMinutes.containsQuote(quote, in: segment.text)',
                      'MeetingMinutes.containsQuote(text, in: quote)',
                      'MeetingMinutes.containsAttribution($0, in: quote)',
                      'originalQuotes.contains(where:', 'item.isSupported(by: byID)',
                      'originalQuotes: group',
                      'saved.parts[key]?.validated(segments: group)',
                      'cached.validated(segments: source, originalQuotes: group)'):
            self.assertIn(token, core)
        # v3 ersetzt v2: alle alten Identitätsfelder bleiben gebunden; der persistierte
        # Plan ergänzt die Tokenzählweise, statt Fortsetzungen neu zu zerlegen.
        binding = core.split('let inputBinding = ', 1)[-1].split('var cachedMaps:', 1)[0]
        for token in ('encode(source) + encode(consent) + encode(session.provider.route)',
                      '+ template.rawValue + MinutesTemplate.schema',
                      r'":v3:\(contextTokens):\(outputTokens):\(session.subjectId):\(session.purpose.rawValue)"',
                      '+ ":projection-v2"', 'let inputIdentity = digest(inputBinding)',
                      'plan.inputBinding == inputIdentity',
                      '!plan.maps.isEmpty, plan.maps.allSatisfy({ !$0.isEmpty })',
                      'saved = checkpoint', 'let binding = inputBinding + ":tokens:',
                      r'\(session.provider.tokenCountingVersion):\(counted ? "counted" : "utf8-v1")',
                      r'":chunks:\(digest(try encode(maps)))"',
                      'saved = MinutesCheckpoint(binding: binding, parts: [:])',
                      'saved.plan = .init(inputBinding: inputIdentity, counted: counted,',
                      'tokenCountingVersion: session.provider.tokenCountingVersion, maps: maps)',
                      'let counted = plan.counted, maps = plan.maps',
                      'checkpoint.binding != binding', 'await onCheckpointIgnored("bindung-geändert")'):
            self.assertIn(token, binding)
        for token in ('item.isSupported(by: byID)', 'assignee: item.assignee, due: item.due',
                      'guard doc.consent != nil', 'public var requiresMinutesConsent: Bool',
                      'quotes[key] = item.quote', 'minutes.quotes = quotes',
                      'numbers(value).isSubset(of: numbers(text))'):
            self.assertIn(token, archive)
        for token in ('!$0.requiresMinutesConsent', 'guard !doc.requiresMinutesConsent else'):
            self.assertIn(token, app)
        # Der Hinweis steht seit I2 (lva#1137) auf der Detailseite.
        detail = read('iPhone/MeetingDetailView.swift')
        for token in ('doc.requiresMinutesConsent', 'Einwilligungsnachweis fehlt'):
            self.assertIn(token, detail)

    def test_changed_files_use_lf(self):
        paths = [
            'VoiceCore/Sources/VoiceCore/Models/ModelProvider.swift',
            'VoiceCore/Tests/VoiceCoreTests/LocalMinutesResourcesTests.swift',
            'VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift',
            'VoiceCore/Sources/VoiceCore/Meetings.swift', 'VoiceCore/Sources/VoiceCore/Store.swift',
            'VoiceCore/Tests/VoiceCoreTests/MinutesPipelineTests.swift', 'VoiceCore/Tests/VoiceCoreTests/MeetingTests.swift',
            'iPhone/Models/LocalModelProvider.swift', 'iPhone/MeetingLibrary.swift', 'iPhone/ModelLibrary.swift',
            'iPhone/CPULocalProviders.swift', 'iPhone/Engines/LVEngines.h', 'iPhone/Engines/Cancellation.hpp',
            'iPhone/Engines/Cancellation.mm', 'iPhone/Engines/WhisperBridge.mm', 'iPhone/Engines/LlamaBridge.mm',
            'scripts/generate_project.py', 'scripts/test_minutes_contracts.py',
            'VoicePhone.entitlements', 'THIRD_PARTY_NOTICES.md',
        ]
        for path in paths:
            with self.subTest(path=path):
                self.assertFalse(b'\r' in (ROOT / path).read_bytes(), path)

    def test_schema_and_json_repair(self):
        source = read('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift')
        schema = re.search(r'schema = #"(.*?)"#', source)
        self.assertIsNotNone(schema)
        self.assertEqual(json.loads(schema[1])['required'], ['items'])
        for token in ('if quoted {', 'else if c ==', 'if next == "}" || next == "]"',
                      'ids.allSatisfy({ byID[$0] != nil })', 'result.rejected += 1'):
            self.assertIn(token, source)

    def test_resume_and_hierarchical_reduce(self):
        source = read('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift')
        for token in ('checkpoint?.binding == binding', 'encode(consent)', 'encode(session.provider.route)',
                      'saved.parts[key] = part', 'while parts.count > 1', 'guard after < before',
                      'evidence: source.filter { ids.contains($0.id) }'):
            self.assertIn(token, source)

    def test_budget_and_gate(self):
        core = read('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift')
        for token in ('session.complete', 'Task.checkCancellation()',
                      'contextTokens - outputTokens - 128', 'consent.allows(.aiAnalysis',
                      'onCheckpoint', 'LiveRefinement.preferredSegments', 'Antworte immer auf Deutsch'):
            self.assertIn(token, core)
        # boundedTokens konnte bei jeder Anfrage still auf Bytes wechseln. Die neue
        # Zählweise ist pro Plan fest und scheitert bei einem späteren Zählerausfall.
        counter = core.split('private func tokens(', 1)[-1].split('private func fits(', 1)[0]
        for token in ('try Task.checkCancellation()', 'guard counted else { return text.utf8.count }',
                      'guard let value = await session.provider.countTokens(text), value >= 0 else { throw ModelFailure.unavailable }',
                      'return value'):
            self.assertIn(token, counter)
        fits = core.split('private func fits(', 1)[-1].split('private func chunks(', 1)[0]
        for token in ('try await tokens(template.instructions, counted: counted)',
                      'try await tokens(input, counted: counted)',
                      'return instructions + body <= contextTokens - outputTokens - 128'):
            self.assertIn(token, fits)
        plan = core.split('let inputBinding = ', 1)[-1].split('var cachedMaps:', 1)[0]
        for token in ('let measured = await session.provider.countTokens(template.instructions)',
                      'let counted = measured.map { $0 >= 0 } ?? false',
                      'try await chunks(source, template: template, counted: counted)',
                      'let counted = plan.counted, maps = plan.maps'):
            self.assertIn(token, plan)
        self.assertNotIn('boundedTokens(', core)

    def test_local_adapter(self):
        source = read('iPhone/Models/LocalModelProvider.swift')
        for token in ('ModelProviderCheck.confirm', 'lv_llama_chat', 'lv_llama_free',
                      'lv_inference_try_acquire', 'lv_inference_release', '8_000_000_000',
                      'onTermination', '4096', 'ModelFailure.sanitized'):
            self.assertIn(token, source)
        self.assertNotIn('URLSession', source)
        for token in ('CPULocalProviders.shared.minutesModelURL(model)',):
            self.assertIn(token, source)
        native_call = source.split('ModelProviderCheck.confirm(provider, request, authorization)', 1)[1].split('lv_llama_chat', 1)[0]
        self.assertNotIn('await ', native_call)
        self.assertLess(source.index('installed(LocalModel.qwen3Name)'), source.index('if SystemLanguageModel.default.availability'))

    def test_process_budget_and_resource_fallback(self):
        source = read('iPhone/Models/LocalModelProvider.swift')
        full = source.split('let parts = try LocalModelProvider.messages(request)', 1)[1]
        guard = full.split('guard let handle = lv_llama_load_cpu', 1)[0]
        for token in ('os_proc_available_memory()', '#if targetEnvironment(simulator)',
                      'let availableBytes: UInt64 = 0', '.fileSizeKey',
                      'LocalMinutesResources.canLoadQwen3', 'throw ModelFailure.unavailable'):
            self.assertIn(token, guard)
        self.assertIn('LocalMinutesResources.chatFailure(code: code)', full)
        # Seit #1238 liegt die Entscheidung in MinutesRecovery.run. App-Anbindung
        # und Ablauf gemeinsam sichern: kein Modellwechsel/Fallback bei Sperre.
        app = read('iPhone/MeetingLibrary.swift').split('private func createLocalMinutes(', 1)[1].split('private func minutesResumed(', 1)[0]
        entry = 'try await MinutesRecovery.run(candidates: candidates, automatic: key == nil, attempt: { choice in'
        self.assertIn(entry, app)
        run = app.split(entry, 1)[1]
        attempt, callbacks = run.split('}, onAdvance: { choice, error in', 1)
        self.assertIn('}, fallback: {', callbacks)
        fallback = callbacks.split('}, fallback: {', 1)[1]
        self.assertIn('try await pipeline.run(', attempt)
        self.assertIn('MinutesFallback.build(segments: source)', fallback)
        recovery = read('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift').split('public enum MinutesRecovery {', 1)[1].split('/// Drei Drosseln', 1)[0]
        self.assertIn('if error is CancellationError || error as? ModelFailure == ModelFailure.cancelled { return false }', recovery)
        self.assertIn('if error as? ModelFailure == .provider(.rateLimited) { return false }', recovery)
        self.assertIn('return true', recovery.split('public static func canAdvance(after error: Error) -> Bool {', 1)[1].split('public static func run(', 1)[0])
        self.assertIn('''        for choice in candidates {
            try Task.checkCancellation()
            do { try await attempt(choice); return }
            catch {
                try Task.checkCancellation()
                guard automatic, choice.route.isLocal, canAdvance(after: error) else { throw error }
                onAdvance(choice, error)
            }
        }
        try Task.checkCancellation()
        try await fallback()''', recovery.split('public static func run(', 1)[1])
        load = full.split('guard let handle = lv_llama_load_cpu', 1)[1].split('defer', 1)[0]
        self.assertIn('throw ModelFailure.unavailable', load)
        core = read('VoiceCore/Sources/VoiceCore/Models/ModelProvider.swift')
        for token in ('1_073_741_824 + 536_870_912', 'availableBytes > 0, modelBytes > 0',
                      'modelBytes <= UInt64.max - reserve', 'return availableBytes >= modelBytes + reserve',
                      'case 3: return .unavailable', 'case 4: return .contextExceeded',
                      'default: return .provider(.invalidResponse)'):
            self.assertIn(token, core)

    def test_generator_entitlements_output(self):
        # Generator ausfuehren; nur seine Dateiausgabe und mkdir im Speicher abfangen.
        tree = ast.parse(read('scripts/generate_project.py'))
        tree.body = [n for n in tree.body if not (isinstance(n, ast.FunctionDef) and n.name == 'put')]
        output = {}
        namespace = {'__file__': str(ROOT / 'scripts/generate_project.py'),
                     'put': lambda path, data: output.__setitem__(path.relative_to(ROOT).as_posix(), data)}
        with patch.object(Path, 'mkdir'):
            exec(compile(tree, 'generate_project.py', 'exec'), namespace)
        for path in ('VoicePhone.entitlements', 'VoiceShare.entitlements'):
            entitlements = plistlib.loads(output[path])
            self.assertEqual(entitlements, {'com.apple.security.application-groups': ['group.de.localvoice.prototype']})

    def test_native_gate(self):
        for path, count in (('iPhone/Engines/LlamaBridge.mm', 5), ('iPhone/Engines/WhisperBridge.mm', 4)):
            self.assertEqual(read(path).count('LVInferenceLease inference'), count)
        self.assertIn('lv_inference_try_acquire', read('iPhone/Engines/Cancellation.mm'))
        self.assertIn('if (acquired) lv_inference_release()', read('iPhone/Engines/Cancellation.hpp'))
        source = read('iPhone/Models/LocalModelProvider.swift')
        self.assertIn('withTaskCancellationHandler', source)
        self.assertIn('lv_llama_load_cancellable(url.path, 1, cancellation.pointer)', source)
        self.assertIn('lv_llama_load_cpu(url.path, cancellation.pointer)', source)
        self.assertNotIn('lv_llama_load_cancellable(url.path, 0, cancellation.pointer)', source)

    def test_archive_and_catalog(self):
        archive = read('VoiceCore/Sources/VoiceCore/Meetings.swift')
        app = read('iPhone/MeetingLibrary.swift')
        self.assertIn('minutesCheckpoint', archive)
        self.assertIn('savePipelineMinutes', archive)
        self.assertIn('MinutesPipeline', app)
        self.assertIn('guard let consent = doc.consent', app)
        self.assertIn('route: provider.route', app)
        self.assertNotIn('CPULocalProviders.shared.minutes(for:', app)
        # Ohne Capability im Profil scheitert die Gerätesignierung (lva#829).
        self.assertNotIn('increased-memory-limit', read('VoicePhone.entitlements'))
        self.assertNotIn('Classify the CURRENT numbered German transcript', read('iPhone/CPULocalProviders.swift'))
        self.assertIn('doc.consent?.allows(.aiAnalysis', archive)
        self.assertIn('e.start == segment.start && e.end == segment.end', archive)
        self.assertIn('subtracting(["evidence", "quotes", "generatedWithoutAI", "skippedSections", "sectionOutline", "fallbackReason"])', archive)
        catalog = read('iPhone/ModelLibrary.swift')
        for token in ('a06e946bb6b655725eafa393f4a9745d460374c9', '2497281120',
                      '3605803b982cb64aead44f6c1b2ae36e3acdb41d8e46c8a94c6533bc4c67e597'):
            self.assertIn(token, catalog)
        self.assertIn('Qwen3-4B-Instruct-2507', read('THIRD_PARTY_NOTICES.md'))
        ast.parse(read('scripts/generate_project.py'))


class Counterprobes(unittest.TestCase):
    def test_removed_guards_fail_without_changing_files(self):
        mutations = [
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'guard counted else { return text.utf8.count }', 'guard counted else { return text.count }', 'test_budget_and_gate'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'value >= 0 else { throw ModelFailure.unavailable }', 'value >= 0 else { return text.utf8.count }', 'test_budget_and_gate'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'try await tokens(template.instructions, counted: counted)', '0', 'test_budget_and_gate'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'try await tokens(input, counted: counted)', '0', 'test_budget_and_gate'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'let counted = measured.map { $0 >= 0 } ?? false', 'let counted = false', 'test_budget_and_gate'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'let counted = plan.counted, maps = plan.maps', 'let counted = false, maps = plan.maps', 'test_budget_and_gate'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', '":v3:', '":v2:', 'test_review_quote_attribution_and_consent_guards'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'encode(source) + encode(consent) + encode(session.provider.route)', 'encode(source)', 'test_review_quote_attribution_and_consent_guards'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', '+ template.rawValue + MinutesTemplate.schema', '+ template.rawValue', 'test_review_quote_attribution_and_consent_guards'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', r':\(contextTokens):\(outputTokens):\(session.subjectId):\(session.purpose.rawValue)', r':\(contextTokens)', 'test_review_quote_attribution_and_consent_guards'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'plan.inputBinding == inputIdentity', 'true', 'test_review_quote_attribution_and_consent_guards'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', r'":chunks:\(digest(try encode(maps)))"', '":chunks:unchecked"', 'test_review_quote_attribution_and_consent_guards'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', r'\(session.provider.tokenCountingVersion):\(counted ? "counted" : "utf8-v1")', 'unchecked', 'test_review_quote_attribution_and_consent_guards'),
            ('VoiceCore/Sources/VoiceCore/Models/ModelProvider.swift', 'return availableBytes >= modelBytes + reserve', 'return true', 'test_process_budget_and_resource_fallback'),
            ('VoiceCore/Sources/VoiceCore/Models/ModelProvider.swift', 'case 3: return .unavailable', 'case 3: return .provider(.invalidResponse)', 'test_process_budget_and_resource_fallback'),
            ('iPhone/Models/LocalModelProvider.swift', 'LocalMinutesResources.canLoadQwen3', 'removed', 'test_process_budget_and_resource_fallback'),
            ('iPhone/Models/LocalModelProvider.swift', 'LocalMinutesResources.chatFailure(code: code)', 'nil', 'test_process_budget_and_resource_fallback'),
            ('iPhone/Models/LocalModelProvider.swift', 'throw ModelFailure.unavailable', 'throw ModelFailure.provider(.invalidResponse)', 'test_process_budget_and_resource_fallback'),
            ('iPhone/MeetingLibrary.swift', 'MinutesRecovery.run(candidates: candidates, automatic: key == nil', 'MinutesRecovery.run(candidates: candidates, automatic: true', 'test_process_budget_and_resource_fallback'),
            ('iPhone/MeetingLibrary.swift', 'try await MinutesRecovery.run(', 'try await UncheckedRecovery.run(', 'test_process_budget_and_resource_fallback'),
            ('iPhone/MeetingLibrary.swift', 'try await pipeline.run(', 'try await uncheckedPipeline.run(', 'test_process_budget_and_resource_fallback'),
            ('iPhone/MeetingLibrary.swift', '}, fallback: {', '}); do {', 'test_process_budget_and_resource_fallback'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'guard automatic, choice.route.isLocal, canAdvance(after: error)', 'guard choice.route.isLocal, canAdvance(after: error)', 'test_process_budget_and_resource_fallback'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'guard automatic, choice.route.isLocal, canAdvance(after: error)', 'guard automatic, canAdvance(after: error)', 'test_process_budget_and_resource_fallback'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'canAdvance(after: error) else { throw error }', 'true else { throw error }', 'test_process_budget_and_resource_fallback'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'canAdvance(after: error) else { throw error }', 'canAdvance(after: error) else { break }', 'test_process_budget_and_resource_fallback'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'do { try await attempt(choice); return }', 'do { try await attempt(choice) }', 'test_process_budget_and_resource_fallback'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'onAdvance(choice, error)', 'try await fallback()', 'test_process_budget_and_resource_fallback'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'try Task.checkCancellation()\n        try await fallback()', 'try await fallback()', 'test_process_budget_and_resource_fallback'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'if error is CancellationError || error as? ModelFailure == ModelFailure.cancelled { return false }', 'if false { return false }', 'test_process_budget_and_resource_fallback'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'if error as? ModelFailure == .provider(.rateLimited) { return false }', 'if false { return false }', 'test_process_budget_and_resource_fallback'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'return true', 'return false', 'test_process_budget_and_resource_fallback'),
            ('scripts/generate_project.py', "entitlements = {'com.apple.security.application-groups':['group.de.localvoice.prototype']}", "entitlements = {'com.apple.security.application-groups':['group.de.localvoice.prototype'], 'com.apple.developer.kernel.increased-memory-limit': True}", 'test_generator_entitlements_output'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'MeetingMinutes.containsQuote(quote, in: segment.text)', 'true', 'test_review_quote_attribution_and_consent_guards'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'MeetingMinutes.containsAttribution($0, in: quote)', 'true', 'test_review_quote_attribution_and_consent_guards'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'MeetingMinutes.containsQuote(text, in: quote)', 'true', 'test_review_quote_attribution_and_consent_guards'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'originalQuotes: group', 'originalQuotes: nil', 'test_review_quote_attribution_and_consent_guards'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'saved.parts[key]?.validated(segments: group)', 'saved.parts[key]', 'test_review_quote_attribution_and_consent_guards'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'cached.validated(segments: source, originalQuotes: group)', 'cached', 'test_review_quote_attribution_and_consent_guards'),
            ('VoiceCore/Sources/VoiceCore/Meetings.swift', 'item.isSupported(by: byID)', 'true', 'test_review_quote_attribution_and_consent_guards'),
            ('VoiceCore/Sources/VoiceCore/Meetings.swift', 'numbers(value).isSubset(of: numbers(text))', 'true', 'test_review_quote_attribution_and_consent_guards'),
            ('VoiceCore/Sources/VoiceCore/Meetings.swift', 'quotes[key] = item.quote', 'quotes[key] = nil', 'test_review_quote_attribution_and_consent_guards'),
            ('VoiceCore/Sources/VoiceCore/Meetings.swift', 'assignee: item.assignee, due: item.due', 'assignee: nil, due: nil', 'test_review_quote_attribution_and_consent_guards'),
            ('VoiceCore/Sources/VoiceCore/Meetings.swift', 'guard doc.consent != nil', 'guard true', 'test_review_quote_attribution_and_consent_guards'),
            ('iPhone/MeetingLibrary.swift', '!$0.requiresMinutesConsent', 'true', 'test_review_quote_attribution_and_consent_guards'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'consent.allows(.aiAnalysis', 'true //', 'test_budget_and_gate'),
            ('iPhone/Models/LocalModelProvider.swift', 'ModelProviderCheck.confirm', 'removed', 'test_local_adapter'),
            ('iPhone/Engines/WhisperBridge.mm', 'LVInferenceLease', 'removed', 'test_native_gate'),
            ('iPhone/MeetingLibrary.swift', 'guard let consent = doc.consent', 'guard false', 'test_archive_and_catalog'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'contextTokens - outputTokens - 128', 'contextTokens', 'test_budget_and_gate'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'ids.allSatisfy({ byID[$0] != nil })', 'true', 'test_schema_and_json_repair'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'if next == "}" || next == "]"', 'if false', 'test_schema_and_json_repair'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'checkpoint?.binding == binding', 'true', 'test_resume_and_hierarchical_reduce'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'while parts.count > 1', 'while false', 'test_resume_and_hierarchical_reduce'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'Task.checkCancellation()', 'removed()', 'test_budget_and_gate'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'evidence: source.filter { ids.contains($0.id) }', 'evidence: source', 'test_resume_and_hierarchical_reduce'),
            ('iPhone/Models/LocalModelProvider.swift', 'lv_llama_free', 'removed', 'test_local_adapter'),
            ('iPhone/Models/LocalModelProvider.swift', '8_000_000_000', '0', 'test_local_adapter'),
            ('VoiceCore/Sources/VoiceCore/Meetings.swift', 'doc.consent?.allows(.aiAnalysis', 'true //', 'test_archive_and_catalog'),
            ('VoiceCore/Sources/VoiceCore/Meetings.swift', 'e.start == segment.start && e.end == segment.end', 'true', 'test_archive_and_catalog'),
            ('iPhone/Models/LocalModelProvider.swift', 'CPULocalProviders.shared.minutesModelURL(model)', 'URL(fileURLWithPath: model)', 'test_local_adapter'),
            ('VoiceCore/Sources/VoiceCore/Models/MinutesPipeline.swift', 'Antworte immer auf Deutsch', 'Antworte', 'test_budget_and_gate'),
            ('iPhone/Models/LocalModelProvider.swift', 'lv_llama_load_cancellable(url.path, 1, cancellation.pointer)', 'lv_llama_load(url.path, 1)', 'test_native_gate'),
            ('iPhone/Models/LocalModelProvider.swift', 'lv_llama_load_cpu(url.path, cancellation.pointer)', 'lv_llama_load(url.path, 0)', 'test_native_gate'),
        ]
        original = read
        for path, before, after, test in mutations:
            with self.subTest(test=test):
                source = original(path)
                self.assertIn(before, source)
                with patch.object(sys.modules[__name__], 'read', side_effect=lambda p: source.replace(before, after) if p == path else original(p)):
                    result = unittest.TestResult()
                    MinutesContracts(test).run(result)
                self.assertEqual(len(result.errors), 0)
                self.assertGreater(len(result.failures), 0)


if __name__ == '__main__':
    unittest.main()
