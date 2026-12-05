"""I3/E7 PR B source tripwires, with mutations confined to memory.

No EventKit, network, generator or Swift tests are invoked by this file.
Behavioral coverage belongs to CalendarTakeoverTests.swift. Source assertions
deliberately guard the production wiring too, which VoiceCore cannot execute.
"""
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]
CORE = "VoiceCore/Sources/VoiceCore/CalendarTakeover.swift"
MODEL = "iPhone/LiveMeeting/LiveMeetingModel.swift"
SUMMARIZER = "iPhone/LiveMeeting/LiveSummarizer.swift"
SESSION = "VoiceCore/Sources/VoiceCore/LiveMeetingSession.swift"
LIBRARY = "iPhone/MeetingLibrary.swift"
VIEWS = "iPhone/LiveMeeting/LiveMeetingViews.swift"


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


def code(source):
    pattern = r'"""[\s\S]*?"""|"(?:\\.|[^"\\])*"|//[^\n]*|/\*[\s\S]*?\*/'
    return re.sub(pattern, lambda m: " " if m[0].startswith(("//", "/*")) else m[0], source)


def body(source, name):
    source = code(source)
    match = re.search(r"\bfunc\s+" + name + r"\b[^{}]*\{", source)
    assert match, f"Missing production method: {name}"
    start, depth = match.end(), 1
    for token in re.finditer(r'"""[\s\S]*?"""|"(?:\\.|[^"\\])*"|[{}]', source[start:]):
        if token[0] == "{":
            depth += 1
        elif token[0] == "}":
            depth -= 1
        if depth == 0:
            return source[start:start + token.start()]
    raise AssertionError(f"Unbalanced method: {name}")


def top_level(source):
    """Hide nested blocks, so a required operation cannot hide in an idle-only branch."""
    result, start, depth = [], 0, 0
    for token in re.finditer(r'"""[\s\S]*?"""|"(?:\\.|[^"\\])*"|[{}]', source):
        if token[0] == "{":
            if depth == 0:
                result.append(source[start:token.start()] + "{}")
            depth += 1
        elif token[0] == "}":
            depth -= 1
            if depth == 0:
                start = token.end()
    return "".join(result) + source[start:]


def prompt_guard(core, summarizer):
    core, summarizer = code(core), code(summarizer)
    assert "event.modelFields(using: permissions)" in core
    assert "CalendarModelContext(modelFields: modelFields)" in core
    assert "fileprivate init(modelFields fields: CalendarEventFields)" in core
    assert "context: calendar?.modelContext" in summarizer
    assert "CalendarTakeoverPrompt.build" in summarizer
    assert not re.search(r"\bconversationFields\b", summarizer)
    assert "state: state.legacyView" in body(core, "build")


def revocation_guard(core, model, summarizer):
    update = body(core, "updatePermissions")
    assert "revision += 1" in update
    assert "previousModelFields != modelFields" in update
    assert "session.live = LiveStandV2(" in update
    assert "install(in: &session)" in update
    live_update = body(model, "updateCalendarPermissions")
    assert "tickTask?.cancel()" in live_update
    assert "calendarTakeover.updatePermissions(permissions, in: &current)" in live_update
    assert "try await save()" in live_update
    tick = body(summarizer, "tick")
    gate = tick.index("AppleInferenceGate.shared.acquire")
    submit = tick.index("session.respond")
    assert "guard calendarRevision == calendar?.revision" in tick[gate:submit]
    assert "try Task.checkCancellation()" in tick[gate:submit]
    assert "calendar?.noteModelUse()" in tick[gate:submit]
    apply = body(model, "tick")
    assert apply.index("guard calendarRevision == calendarTakeover?.revision") < apply.index("live.apply")


def consent_checkpoint_guard(model, session):
    request = body(session, "requestCheckpoint")
    assert "guard !savingConsent else { deferredCheckpoint = true; return false }" in request
    assert "savingConsent = true" in body(session, "beginConsent")
    end = body(session, "endConsent")
    assert "savingConsent = false" in end and "return deferredCheckpoint" in end
    assert "defer { deferredCheckpoint = false }" in end
    assert "private var consentCheckpoint = LiveConsentCheckpoint()" in code(model)
    for name in ("updateCalendarPermissions", "checkpoint"):
        method = body(model, name)
        fence = method.index("guard consentCheckpoint.requestCheckpoint() else { return }")
        write = method.index("try await save()" if name == "updateCalendarPermissions" else "snapshot()")
        assert fence < write
    for name in ("confirmJoin", "confirmScopeChange"):
        method = body(model, name)
        begin = method.index("consentCheckpoint.beginConsent()")
        candidate = method.index("consent = candidate.log")
        save = method.index("try await save()")
        restore = method.index("consent = gate.log")
        end = method.index("if consentCheckpoint.endConsent() { checkpoint() }")
        assert begin < candidate < save < restore < end
        # Settlement is unconditional, after the complete failure/success branch.
        settled = method.split("settled: { gate, failure in", 1)[1].split("}, stop:", 1)[0]
        assert "if consentCheckpoint.endConsent() {}" in top_level(settled)


def preparation_guard(core, model, views):
    preparation = code(core).split("public struct CalendarMeetingPreparation", 1)[1]
    prepare = body(preparation, "prepare")
    assert 'title = takeover?.conversationFields.title ?? ""' in top_level(prepare)
    discard = body(preparation, "discard")
    for required in ("takeover = nil", 'title = ""', "live = LiveStandV2()"):
        assert required in top_level(discard)
    prepare_model = body(model, "prepareCalendarMeeting")
    assert "calendarPreparation.prepare(event, permissions: permissions, title: &title, live: &live)" in prepare_model
    cancel = body(model, "cancelPreparation")
    assert "guard phase == .idle else { return }" in cancel
    assert "calendarPreparation.discard(title: &title, live: &live)" in cancel
    assert "calendarPreparation.takeover" in code(model)
    present = body(model, "present")
    assert "if model?.phase == .idle { model?.cancelPreparation() }" in present
    calendar_present = body(model, "presentCalendarMeeting")
    assert calendar_present.index("present()") < calendar_present.index("prepareCalendarMeeting(")
    sheet = body(views, "consentSheet")
    assert "initialTitle: model.title" in sheet
    assert "participantNames: model.calendarParticipantNames" in sheet
    assert "if case .start = mode { model.cancelPreparation(); dismiss() }" in sheet.split("onCancel:", 1)[1]
    assert "_title = State(initialValue: initialTitle)" in code(views)


def startup_guard(core, startup_sources):
    load = body(core, "loadFromUserAction")
    assert "reader.events(in: window, drafts: drafts)" in load
    assert "invalidate()" in load
    assert "reader" not in body(core, "suggestions")
    assert not re.search(r"(?:CalendarReader|EKEventStore|EventKitCalendarStore)\s*\(", code(core))
    for source in startup_sources:
        source = code(source)
        assert not re.search(r"(?:CalendarReader|EKEventStore|EventKitCalendarStore)\s*\(", source)
        assert not re.search(r"\.\s*(?:events|requestAccessFromUserAction|loadFromUserAction)\s*\(", source)


def persistence_guard(core, session, model, library):
    assert "JSONEncoder().encode(s.localCalendarSafeSnapshot())" in code(session)
    local = body(core, "localCalendarSafeSnapshot")
    assert "guard let origin = calendarOrigin" in local
    assert "origin.ownsTitle" in local and "origin.ownsParticipants" in local
    assert "result.live.agenda.removeAll" in local
    archive = body(core, "withoutCalendarForArchive")
    for required in ('result.title = ""', "result.participantNames = nil", "origin.modelInfluencedStand",
                     "result.live = LiveStandV2(", "result.calendarOrigin = nil"):
        assert required in archive
    imp = body(library, "importLive")
    assert imp.index("session.withoutCalendarForArchive()") < imp.index("MeetingArchive.LiveImport(")
    assert "calendarDerivedFieldsRemoved: session.calendarDerivedFieldsRemoved" in imp
    snapshot = body(model, "snapshot")
    assert "if let calendarTakeover { s.calendarOrigin = calendarTakeover.origin }" in snapshot
    assert "if let calendarTakeover {}" in top_level(snapshot)
    assert "guard phase" not in snapshot
    start = body(model, "start")
    install = start.index("calendarTakeover.install(in: &initial)")
    assert start.index("calendarTakeover.setTitleFromConsent(title)") < install
    assert install < start.index("session = initial; self.title = initial.title; live = initial.live") < start.index("try await save()")
    assert 'calendarTakeover == nil ? title : "Besprechung"' in start
    assert "names: calendarTakeover == nil ? participantNames : []" in start


class CalendarTakeoverContracts(unittest.TestCase):
    def setUp(self):
        self.core, self.model, self.summarizer, self.session, self.library = map(
            read, (CORE, MODEL, SUMMARIZER, SESSION, LIBRARY))

    def test_calendar_saves_share_consent_checkpoint_protection(self):
        consent_checkpoint_guard(self.model, self.session)
        mutations = [
            (self.model.replace("guard consentCheckpoint.requestCheckpoint() else { return }", ""), self.session),
            (self.model.replace("consentCheckpoint.beginConsent()", ""), self.session),
            (self.model.replace("if consentCheckpoint.endConsent() { checkpoint() }", ""), self.session),
            (self.model.replace("consent = gate.log", "consent = consent"), self.session),
            (self.model, self.session.replace("deferredCheckpoint = true; return false", "return true")),
            (self.model, self.session.replace("return deferredCheckpoint", "return false")),
        ]
        # Isolate each caller too: removing only the calendar guard must fail.
        update = body(self.model, "updateCalendarPermissions")
        mutations.append((self.model.replace(update, update.replace(
            "guard consentCheckpoint.requestCheckpoint() else { return }", "")), self.session))
        for index, mutation in enumerate(mutations):
            with self.subTest(mutation=index), self.assertRaises((AssertionError, ValueError)):
                consent_checkpoint_guard(*mutation)

    def test_cancel_and_idle_reuse_discard_all_calendar_preparation(self):
        views = read(VIEWS)
        preparation_guard(self.core, self.model, views)
        mutations = [
            (self.core.replace("takeover = nil", ""), self.model, views),
            (self.core.replace('title = ""', 'title = title'), self.model, views),
            (self.core.replace("live = LiveStandV2()", ""), self.model, views),
            (self.core.replace('title = takeover?.conversationFields.title ?? ""', 'title = ""'), self.model, views),
            (self.core, self.model.replace("calendarPreparation.discard(title: &title, live: &live)", ""), views),
            (self.core, self.model.replace("if model?.phase == .idle { model?.cancelPreparation() }", ""), views),
            (self.core, self.model, views.replace("model.cancelPreparation(); dismiss()", "dismiss()")),
            (self.core, self.model, views.replace("initialTitle: model.title", 'initialTitle: ""')),
            (self.core, self.model, views.replace("_title = State(initialValue: initialTitle)", '_title = State(initialValue: "")')),
        ]
        for index, mutation in enumerate(mutations):
            with self.subTest(mutation=index), self.assertRaises((AssertionError, ValueError)):
                preparation_guard(*mutation)

    def test_only_model_projection_enters_prompt(self):
        prompt_guard(self.core, self.summarizer)
        with self.assertRaises((AssertionError, ValueError)):
            prompt_guard(self.core, self.summarizer.replace("context: calendar?.modelContext", "context: calendar?.conversationFields"))
        with self.assertRaises((AssertionError, ValueError)):
            prompt_guard(self.core.replace("CalendarModelContext(modelFields: modelFields)",
                                           "CalendarModelContext(modelFields: conversationFields)"), self.summarizer)

    def test_revocation_removes_context_and_rejects_late_answers(self):
        revocation_guard(self.core, self.model, self.summarizer)
        mutations = [
            (self.core.replace("revision += 1", "revision += 0"), self.model, self.summarizer),
            (self.core.replace("session.live = LiveStandV2(", "session.live = retainedStand("), self.model, self.summarizer),
            (self.core, self.model.replace("tickTask?.cancel()", "tickTask = nil"), self.summarizer),
            (self.core, self.model.replace("guard calendarRevision == calendarTakeover?.revision", "guard true"), self.summarizer),
            (self.core, self.model, self.summarizer.replace("guard calendarRevision == calendar?.revision", "guard true")),
        ]
        for mutation in mutations:
            with self.subTest(mutation=mutations.index(mutation)), self.assertRaises((AssertionError, ValueError)):
                revocation_guard(*mutation)

    def test_no_calendar_read_or_access_request_in_startup_paths(self):
        startup = [self.model, self.library, read("Shared/VoiceApp.swift")]
        startup_guard(self.core, startup)
        for injection in ("let c = EventKitCalendarStore()", "let c = CalendarReader(store: store)",
                          "let rows = try reader.events(in: window)", "try suggestions.loadFromUserAction(reader: reader, in: window)"):
            with self.subTest(injection=injection), self.assertRaises((AssertionError, ValueError)):
                startup_guard(self.core, [self.model + "\n" + injection])

    def test_persistence_and_archive_require_origin_protection(self):
        persistence_guard(self.core, self.session, self.model, self.library)
        mutations = [
            (self.core, self.session.replace("s.localCalendarSafeSnapshot()", "s"), self.model, self.library),
            (self.core, self.session, self.model, self.library.replace("session.withoutCalendarForArchive()", "session")),
            (self.core.replace('result.title = ""', 'result.title = title'), self.session, self.model, self.library),
            (self.core.replace("result.live = LiveStandV2(", "result.live = unchanged("), self.session, self.model, self.library),
            (self.core, self.session, self.model.replace("names: calendarTakeover == nil ? participantNames : []", "names: participantNames"), self.library),
            (self.core, self.session, self.model.replace("calendarTakeover.install(in: &initial)", ""), self.library),
            (self.core, self.session, self.model.replace("if let calendarTakeover { s.calendarOrigin = calendarTakeover.origin }",
                "if phase == .idle, let calendarTakeover { s.calendarOrigin = calendarTakeover.origin }"), self.library),
            (self.core, self.session, self.model.replace("if let calendarTakeover { s.calendarOrigin = calendarTakeover.origin }",
                "if phase == .idle { if let calendarTakeover { s.calendarOrigin = calendarTakeover.origin } }"), self.library),
        ]
        for mutation in mutations:
            with self.subTest(mutation=mutations.index(mutation)), self.assertRaises((AssertionError, ValueError)):
                persistence_guard(*mutation)


if __name__ == "__main__":
    unittest.main()
