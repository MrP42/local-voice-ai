"""Issue #1197 wiring checks. Behavioral Swift tests and a phone run remain required.

Every counterprobe changes an in-memory source; the shared worktree stays intact.
"""
import pathlib
import plistlib
import unittest
from test_audio_session_contracts import body

ROOT = pathlib.Path(__file__).resolve().parents[1]
MODEL = "iPhone/LiveMeeting/LiveMeetingModel.swift"
VIEWS = "iPhone/LiveMeeting/LiveMeetingViews.swift"
LIBRARY = "iPhone/MeetingLibrary.swift"
GATE = "VoiceCore/Sources/VoiceCore/RecordingConsentGate.swift"
FLOW = "VoiceCore/Sources/VoiceCore/RecordingFlow.swift"
CORE = "VoiceCore/Sources/VoiceCore/LiveMeeting.swift"
CAPTURE = "iPhone/LiveMeeting/LiveCapture.swift"
CPU = "iPhone/CPULocalProviders.swift"
REFINER = "iPhone/LiveMeeting/LiveRefiner.swift"
SESSION = "VoiceCore/Sources/VoiceCore/LiveMeetingSession.swift"


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


def check_owner(t, sources):
    model, view, library = (sources[p] for p in (MODEL, VIEWS, LIBRARY))
    t.assertIn("final class LiveMeetingSessionStore: ObservableObject", model)
    t.assertIn("typealias Finish = @MainActor (URL, SessionFile) async -> Void", model)
    t.assertIn("private(set) var model: LiveMeetingModel?", model)
    t.assertIn("func minimize()", model)
    t.assertIn("func returnToMeeting()", model)
    t.assertIn("var duration: Double { model?.audioPosition ?? 0 }", model)
    t.assertIn("guard phase == .idle, Self.activeId == nil", model)
    t.assertIn("lazy var liveMeeting = LiveMeetingSessionStore", library)
    t.assertIn("isPresented: $liveMeeting.isPresented", library)
    t.assertIn("LiveMeetingScreen(model: model)", library)
    t.assertIn("@ObservedObject var model: LiveMeetingModel", view)
    t.assertNotIn("@StateObject private var model: LiveMeetingModel", view)
    t.assertIn("model.phase == .idle ? .start : nil", view)
    t.assertIn("UUID(uuidString: dir.lastPathComponent) != activeId", model)
    t.assertNotIn("actor SessionWriter", model)
    t.assertTrue(model.rstrip().endswith("model.scene(active: active)\n    }\n}"))
    t.assertIn("typealias SessionFile = LiveMeetingSession", model)
    t.assertIn("public actor SessionWriter", sources[SESSION])
    t.assertIn("write(_ s: LiveMeetingSession", sources[SESSION])
    store = model.split("final class LiveMeetingSessionStore: ObservableObject", 1)[1]
    present = store.split("func present()", 1)[1].split("func minimize()", 1)[0]
    t.assertIn("if model == nil || model?.phase == .finished {\n            let next = LiveMeetingModel(finish: finish)\n            model = next", present)
    t.assertIn("observation = next.$phase.removeDuplicates().sink { [weak self] phase in", present)


def check_scope(t, sources):
    gate, flow, core, model = (sources[p] for p in (GATE, FLOW, CORE, MODEL))
    for reason in ("aiAnalysisGranted", "aiAnalysisRevoked"):
        t.assertIn(reason, core)
        t.assertIn(reason, gate)
    t.assertIn("record.audioOffset == offset", gate)
    t.assertIn("record.reason == pendingConsentReason", gate)
    t.assertIn("try candidate.confirmScopeChange(record)", gate)
    scope_gate = gate.split("public func confirmingScopeChange", 1)[1]
    t.assertIn("try await persist(candidate)", scope_gate)
    t.assertLess(scope_gate.index("try await persist(candidate)"), scope_gate.index("return candidate"))
    scope = flow.split("public func confirmScopeChange", 1)[1].split("public func stopForStorageLimit", 1)[0]
    t.assertLess(scope.index("confirmingScopeChange(record"), scope.index("gateValue = candidate"))
    t.assertLess(scope.index("await settled(gate, failure)"), scope.index("await stopForStorageLimit(stop)"))
    request = model.split("func requestScopeChange", 1)[1].split("func confirmScopeChange", 1)[0]
    t.assertLess(request.index("capture?.pause()"), request.index("requestScopeChange(aiAnalysis:"))
    confirm = model.split("func confirmScopeChange", 1)[1].split("func cancelScopeChange", 1)[0]
    t.assertIn("try await save()", confirm)
    t.assertIn("consentVersion == consent.version", model)
    heartbeat = model.split("private func heartbeat(", 1)[1].split("private func tick(", 1)[0]
    tick = model.split("private func tick(", 1)[1].split("private func snapshot()", 1)[0]
    t.assertRegex(heartbeat, r"let pending = segments\.filter \{[^}]*&& consent\.allows\(\.aiAnalysis, from: \$0\.start, to: \$0\.end\)")
    t.assertRegex(tick, r"let older = segments\.filter \{[^}]*&& consent\.allows\(\.aiAnalysis, from: \$0\.start, to: \$0\.end\)")
    t.assertIn("r.scopes.contains(.aiAnalysis) == (r.reason == .aiAnalysisGranted)", core)
    t.assertIn("r.reason == .aiAnalysisRevoked", core)
    t.assertIn("r.purpose == last.purpose", core)
    t.assertIn("guard [.start, .import, .ownVoice].contains(r.reason)", core)
    checkpoint = model.split("private func checkpoint()", 1)[1].split("private func saveFailed", 1)[0]
    t.assertIn("guard phase != .savingConsent else { return }", checkpoint)


def check_background(t, sources):
    model, library, cpu, capture, refiner = (sources[p] for p in (MODEL, LIBRARY, CPU, CAPTURE, REFINER))
    live = cpu.split("func openLiveWhisper", 1)[1].split("func livePrompt", 1)[0]
    t.assertIn("lv_whisper_load(model.path, 0, cancellation.pointer)", live)
    t.assertNotIn("applicationState", live)
    t.assertIn("liveMeeting.scene(active: active)", library)
    t.assertIn("func scene(active: Bool)", model)
    t.assertIn("heartbeat(catchUp: true)", model)
    t.assertIn("lastRun: catchUp ? nil : lastTickAudio", model)
    t.assertIn("catchUp && !pending.isEmpty ? policy.words", model)
    t.assertIn("publisher(for: UIApplication.didBecomeActiveNotification)", model)
    t.assertIn("withIntermediateDirectories: true, attributes:", model)
    t.assertIn(".protectionKey: FileProtectionType.completeUntilFirstUserAuthentication", model)
    t.assertIn(".completeFileProtectionUntilFirstUserAuthentication", sources[SESSION])
    heartbeat = model.split("private func heartbeat(", 1)[1].split("private func tick(", 1)[0]
    t.assertIn("if pending.isEmpty { return }", heartbeat)
    t.assertIn("let applied = await self.tick(pending: pending, consentVersion: version)", heartbeat)
    t.assertIn("self.catchUpRequested || (catchUp && applied)", heartbeat)
    t.assertIn("if catchUpRequested { heartbeat(catchUp: true) }", model)
    t.assertIn("try FileManager.default.setAttributes", capture)
    t.assertNotIn("try? FileManager.default.setAttributes", capture)
    t.assertIn("mode: .default", capture)
    t.assertIn("mediaServicesWereResetNotification", capture)
    t.assertIn("if needsEngineRebuild", capture)
    t.assertIn("engine = AVAudioEngine()", capture.split("func resume()", 1)[1])
    refinement = model.split("private func receiveRefinement", 1)[1].split("private func deferRefinement", 1)[0]
    t.assertIn("if catchUpInFlight { catchUpRequested = true }", refinement)
    t.assertNotIn("applicationState", refiner)
    t.assertNotIn("scenePhase", capture)


def check_settings(t, sources):
    model, capture, refiner = (sources[p] for p in (MODEL, CAPTURE, REFINER))
    t.assertIn("func access(to setting: LiveRecordingSetting)", model)
    t.assertIn("setting.access(duringRecording: isRunning)", model)
    t.assertIn("settings = try LiveRecordingSettings", model)
    t.assertLess(model.index("settings = try LiveRecordingSettings"), model.index("reserveCapture"))
    t.assertIn("settings: settings", model)
    t.assertIn("speechLocale(selection: settings.language)", capture)
    t.assertIn("let selected = settings.language", capture)
    t.assertIn("selected: settings.modelName", refiner)
    t.assertIn("glossary: settings.glossary", refiner)
    t.assertIn("case .recognitionLanguage, .recognitionModel, .glossary, .microphoneProcessing, .consentTerms:", sources[GATE])
    t.assertIn("case .aiAnalysis: return .requiresConsent", sources[GATE])


class LiveSessionContracts(unittest.TestCase):
    def setUp(self):
        self.sources = {p: read(p) for p in (MODEL, VIEWS, LIBRARY, GATE, FLOW, CORE, CAPTURE, CPU, REFINER, SESSION)}

    def test_owner_outlives_cover_and_return_does_not_restart_consent(self):
        check_owner(self, self.sources)

    def test_lightweight_status_observes_only_phase_and_throttled_duration(self):
        def check(source):
            store = source.split("final class LiveMeetingSessionStore: ObservableObject", 1)[1]
            present = body(store, "func present()")
            self.assertIn("next.$phase.removeDuplicates()", present)
            self.assertIn("next.$seconds", present)
            self.assertNotIn("next.objectWillChange", present)
            self.assertIn("let status = LiveMeetingStatus()", store)
            self.assertIn("status.setMinimized(!isPresented)", store)
            status = source.split("final class LiveMeetingStatus: ObservableObject", 1)[1].split("final class LiveMeetingSessionStore", 1)[0]
            duration = body(status, "func updateDuration(")
            self.assertIn("throttle.update(duration, now: ProcessInfo.processInfo.systemUptime)", duration)
            self.assertIn("guard let seconds", duration)
            phase = body(status, "func setPhase(")
            self.assertIn("if phase == .finished { next.durationSeconds = throttle.flush() }", phase)
            self.assertIn("if snapshot != next { snapshot = next }", body(status, "private func publish("))
            self.assertNotIn("Task {", status)
        source = self.sources[MODEL]
        check(source)
        for signature, before, after in [
            ("func present()", "next.$phase.removeDuplicates()", "next.objectWillChange"),
            ("func updateDuration(", "throttle.update(duration, now: ProcessInfo.processInfo.systemUptime)", "Int(duration)"),
            ("func setPhase(", "if phase == .finished { next.durationSeconds = throttle.flush() }", ""),
            ("private func publish(", "if snapshot != next { snapshot = next }", "snapshot = next"),
        ]:
            target = body(source, signature)
            self.assertIn(before, target)
            broken = source.replace(target, target.replace(before, after), 1) + "\n" + target
            with self.assertRaises(AssertionError):
                check(broken)

    def test_scope_proof_uses_exact_boundary_and_is_durable_before_resume(self):
        check_scope(self, self.sources)

    def test_background_cpu_audio_protection_and_immediate_catch_up(self):
        check_background(self, self.sources)
        info = plistlib.loads((ROOT / "VoicePhone-Info.plist").read_bytes())
        self.assertIn("audio", info["UIBackgroundModes"])
        self.assertIn("processing", info["UIBackgroundModes"])
        self.assertIn("'UIBackgroundModes':['audio','processing']", read("scripts/generate_project.py"))

    def test_settings_are_queryable_and_frozen_before_first_await(self):
        check_settings(self, self.sources)

    def test_call_site_mutations_are_rejected(self):
        mutations = [
            ("new_segments_without_consent_filter",
             "let pending = segments.filter { $0.end > Double(live.processed_through) / 1000 && consent.allows(.aiAnalysis, from: $0.start, to: $0.end) }",
             "let pending = segments.filter { $0.end > Double(live.processed_through) / 1000 }", check_scope),
            ("older_evidence_without_consent_filter",
             "let older = segments.filter { wanted.contains($0.id) && $0.end <= Double(live.processed_through) / 1000 && consent.allows(.aiAnalysis, from: $0.start, to: $0.end) }.suffix(12)",
             "let older = segments.filter { wanted.contains($0.id) && $0.end <= Double(live.processed_through) / 1000 }.suffix(12)", check_scope),
            ("finished_model_is_reused",
             "if model == nil || model?.phase == .finished {",
             "if model == nil {", check_owner),
            ("observation_retains_owner",
             "observation = next.$phase.removeDuplicates().sink { [weak self] phase in",
             "observation = next.$phase.removeDuplicates().sink { phase in", check_owner),
        ]
        for name, before, after, check in mutations:
            with self.subTest(mutation=name):
                check(self, self.sources)
                self.assertEqual(self.sources[MODEL].count(before), 1)
                broken = dict(self.sources, **{MODEL: self.sources[MODEL].replace(before, after, 1)})
                with self.assertRaises(AssertionError):
                    check(self, broken)

    def test_mutations_are_rejected(self):
        mutations = [
            (MODEL, "private(set) var model: LiveMeetingModel?", "weak var model: LiveMeetingModel?", check_owner),
            (MODEL, "typealias Finish = @MainActor (URL, SessionFile) async -> Void", "typealias Finish = (URL, SessionFile) async -> Void", check_owner),
            (VIEWS, "model.phase == .idle ? .start : nil", ".start", check_owner),
            (SESSION, "public actor SessionWriter", "actor OtherWriter", check_owner),
            (MODEL, "final class LiveMeetingSessionStore", "actor SessionWriter {}\nfinal class LiveMeetingSessionStore", check_owner),
            (GATE, "record.audioOffset == offset", "record.audioOffset >= offset", check_scope),
            (GATE, "record.reason == pendingConsentReason", "true", check_scope),
            (GATE, "try candidate.confirmScopeChange(record)\n        try await persist(candidate)", "try candidate.confirmScopeChange(record)", check_scope),
            (CORE, "r.purpose == last.purpose", "true", check_scope),
            (CORE, "guard [.start, .import, .ownVoice].contains(r.reason)", "guard r.reason != .personJoined", check_scope),
            (MODEL, "guard phase != .savingConsent else { return }", "", check_scope),
            (CPU, "lv_whisper_load(model.path, 0, cancellation.pointer)", "lv_whisper_load(model.path, 1, cancellation.pointer)", check_background),
            (LIBRARY, "liveMeeting.scene(active: active)", "", check_background),
            (MODEL, "heartbeat(catchUp: true)", "heartbeat()", check_background),
            (CAPTURE, "try FileManager.default.setAttributes", "try? FileManager.default.setAttributes", check_background),
            (MODEL, "if catchUpInFlight { catchUpRequested = true }", "", check_background),
            (SESSION, ".completeFileProtectionUntilFirstUserAuthentication", ".atomic", check_background),
            (MODEL, "if pending.isEmpty { return }", "", check_background),
            (MODEL, "self.catchUpRequested || (catchUp && applied)", "self.catchUpRequested || catchUp", check_background),
            (REFINER, "selected: settings.modelName", "selected: LocalModel.selectedSTTModel()", check_settings),
            (CAPTURE, "let selected = settings.language", 'let selected = UserDefaults.standard.string(forKey: "sttLanguage") ?? "auto"', check_settings),
        ]
        for path, before, after, check in mutations:
            with self.subTest(path=path, mutation=before):
                self.assertIn(before, self.sources[path])
                broken = dict(self.sources, **{path: self.sources[path].replace(before, after)})
                with self.assertRaises(AssertionError):
                    check(self, broken)


if __name__ == "__main__":
    unittest.main()
