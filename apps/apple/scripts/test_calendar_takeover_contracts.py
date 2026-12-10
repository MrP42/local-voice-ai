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
EVENT = "VoiceCore/Sources/VoiceCore/CalendarEvent.swift"
MODEL = "iPhone/LiveMeeting/LiveMeetingModel.swift"
SUMMARIZER = "iPhone/LiveMeeting/LiveSummarizer.swift"
SESSION = "VoiceCore/Sources/VoiceCore/LiveMeetingSession.swift"
LIBRARY = "iPhone/MeetingLibrary.swift"
VIEWS = "iPhone/LiveMeeting/LiveMeetingViews.swift"
PAGE = "iPhone/Calendar/CalendarTakeoverPage.swift"
# The takeover page shows the hint matching the active boundary. It may read the
# constant exactly once, in this declaration, and decides no archive content.
PAGE_READER = "static let keepsTakeover = CalendarMeetingTakeover.archiveKeepsConfirmedTakeover"


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


def production_swift_sources():
    return {path.relative_to(ROOT).as_posix(): path.read_text(encoding="utf-8")
            for path in ROOT.rglob("*.swift")
            if not {part.lower() for part in path.relative_to(ROOT).parts}
            & {"tests", "uitests", ".build", "docs"}}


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


def availability_guard(core, event):
    source = code(core)
    assert "public private(set) var permissions: CalendarSharingPermissions" in source
    available = source.split("public var available: CalendarFieldPermissions", 1)[1].split("public var conversationFields", 1)[0]
    assert "permissions" not in available
    for required in ('title: hasText(event.title)', 'location: hasText(event.location)',
                     'agenda: hasText(event.agenda)', 'event.participantNames.contains(where:',
                     'event.start.timeIntervalSinceReferenceDate.isFinite',
                     'event.end.timeIntervalSinceReferenceDate.isFinite', 'event.end >= event.start'):
        assert required in available
    assert "time: event.hasSchedule && event.start.timeIntervalSinceReferenceDate.isFinite" in available
    assert "event.hasSchedule && !event.isAllDay" in body(core, "isCurrent")
    fields = body(event, "fields")
    for field in ("start", "end", "isAllDay"):
        assert f"{field}: allowed.time && hasSchedule ? {field} : nil" in fields


def masked_strings(source):
    return re.sub(r'"""[\s\S]*?"""|"(?:\\.|[^"\\])*"', lambda m: " " * len(m[0]), source)


def balanced_end(source, start, opening, closing):
    """Return the matching delimiter's offset; strings cannot supply delimiters."""
    depth = 1
    for token in re.finditer("[" + re.escape(opening + closing) + "]", masked_strings(source[start:])):
        depth += 1 if token[0] == opening else -1
        if depth == 0:
            return start + token.start()
    raise AssertionError("Unbalanced Swift region")


def button_load_paths_guard(sources):
    """Closed wiring grammar, not a Swift call-graph approximation.

    No helper (even a button-only helper) may construct or load. Consequently a
    lifecycle -> helper -> helper -> load path fails at its leaf, in any file.
    The UI must use one of the two explicit calendar Button forms. Supporting
    another syntax requires extending the positive and negative fixtures here.

    Second form (Mac measurement 06.12.2026, PR #1205: the title form measured
    41 x 36 pt in the navigation bar, below the 44 pt target):
    `Button { handler } label: { Image(systemName: "calendar")... }`. The label
    must follow the handler immediately and must start with the calendar image.
    """
    sensitive = r"\b(?:CalendarSuggestionLoadAction|loadFromUserAction)\b"
    for path, source in sources.items():
        source = code(source)
        permitted = []
        if path == CORE:
            # Only these two declarations may mention the capability in core.
            for pattern in (r"public final class CalendarSuggestionLoadAction\b",
                            r"public func loadFromUserAction\(action: CalendarSuggestionLoadAction,"):
                matches = list(re.finditer(pattern, source))
                assert len(matches) == 1, (path, "Missing/ambiguous capability declaration")
                permitted.append(matches[0].span())
        masked = masked_strings(source)
        button = r'\bButton\s*\(\s*"Kalender"\s*,\s*systemImage\s*:\s*"calendar"\s*\)\s*\{'
        labelled = r'\bButton\s*\{'
        calendar_label = r'\s*label\s*:\s*\{\s*Image\s*\(\s*systemName\s*:\s*"calendar"\s*\)'
        handlers = []
        for match in re.finditer(button, source):
            if masked[match.start():].startswith("Button"):
                handlers.append((match.end(), balanced_end(source, match.end(), "{", "}")))
        for match in re.finditer(labelled, masked):
            try:
                end = balanced_end(source, match.end(), "{", "}")
            except AssertionError:
                continue  # an unrelated button this scan cannot delimit stays outside the allow-list
            # Any other label (or none) leaves the handler outside the allow-list.
            if re.match(calendar_label, source[end + 1:]):
                handlers.append((match.end(), end))
        for start, end in handlers:
            handler = source[start:end]
            if not re.search(sensitive, masked_strings(handler)):
                continue
            # Both operations are unconditional, directly in the tap handler;
            # nested Task/lifecycle callbacks cannot borrow this allow-list.
            inline = handler
            # Synchronous do/catch handles load errors without deferring work.
            # Keep all other nested blocks hidden, in particular Task/closures.
            for block in re.finditer(r"\bdo\s*\{", masked_strings(handler)):
                close = balanced_end(handler, block.end(), "{", "}")
                inline = inline[:block.end() - 1] + " " + inline[block.end():close] + " " + inline[close + 1:]
            direct = top_level(inline)
            creation = re.search(r"\blet\s+(\w+)\s*=\s*CalendarSuggestionLoadAction\s*\(\s*\)", direct)
            assert creation, (path, "Action must be created by the calendar button")
            action = creation[1]
            # Positions refer to the unchanged handler, not top_level's elision.
            creation = re.search(re.escape(creation[0]), handler)
            permitted.append((start + creation.start(), start + creation.end()))
            calls = list(re.finditer(r"\b(?:\w+\s*\.\s*)+loadFromUserAction\s*\(", handler))
            assert len(calls) == 1, (path, "Button must load exactly once with its own action")
            call = calls[0]
            assert call.start() > creation.end()
            assert call[0] in direct, (path, "Load must be directly in button handler")
            call_end = balanced_end(handler, call.end(), "(", ")")
            assert re.match(r"\s*action\s*:\s*" + re.escape(action) + r"\s*,", handler[call.end():call_end])
            assert len(re.findall(sensitive, masked_strings(handler[call.start():call_end]))) == 1
            permitted.append((start + call.start(), start + call_end + 1))
        # Receiver-independent: unqualified calls, aliases, .init references,
        # alternative constructors and helper functions all fail closed.
        for start, end in sorted(permitted, reverse=True):
            masked = masked[:start] + " " * (end - start) + masked[end:]
        assert not re.search(sensitive, masked), (path, "Calendar capability outside explicit button handler")


def load_action_guard(core, production_sources):
    source = code(core)
    action = source.split("public final class CalendarSuggestionLoadAction", 1)[1].split("public final class CalendarCurrentSuggestions", 1)[0]
    assert "private var consumed = false" in action
    consume = body(action, "consume")
    assert consume.index("guard !consumed else { return false }") < consume.index("consumed = true") < consume.index("return true")
    assert "fileprivate func consume()" in action
    load = body(core, "loadFromUserAction")
    assert re.search(r"func loadFromUserAction\(action: CalendarSuggestionLoadAction,", source)
    assert load.index("guard action.consume() else { return }") < load.index("invalidate()") < load.index("reader.events(")
    assert "consumed" not in body(core, "invalidate")
    button_load_paths_guard({**production_sources, CORE: core})


def sync_source_guard(sources):
    # Confirmed copies use ordinary meeting paths. Existing library/document
    # sync must gain no access to the calendar source or the live session store.
    for source in sources:
        assert not re.search(r"\b(?:CalendarEvent|CalendarLocalOrigin|CalendarMeetingTakeover|"
                             r"CalendarReader|EventKitCalendarStore|LiveMeetingSession|"
                             r"LiveSessionStore|MeetingArchive|MeetingLibrary)\b", code(source))


def archive_policy_guard(core, production_sources):
    """Closed archive wiring: one policy constant, one call, one projection.

    This intentionally fixes the small boundary grammar; Swift tests exercise
    both branches, including missing legacy confirmation. A second flag, override or caller must not silently decide
    a different archive policy elsewhere in production.
    """
    source = code(core)
    declaration = "public static let archiveKeepsConfirmedTakeover: Bool = true"
    assert source.count(declaration) == 1
    owner = re.search(r"public final class CalendarMeetingTakeover\s*\{", source)
    assert owner
    owner_end = balanced_end(source, owner.end(), "{", "}")
    assert declaration in source[owner.end():owner_end]
    # The immutable policy must be readable from nonisolated session projection.
    assert "nonisolated " + declaration in source
    for path, text in {**production_sources, CORE: core}.items():
        masked = masked_strings(code(text))
        for symbol in ("archiveKeepsConfirmedTakeover", "calendarArchiveProjection"):
            expected = (3 if symbol == "archiveKeepsConfirmedTakeover" else 2) if path == CORE else (
                1 if (path, symbol) == (PAGE, "archiveKeepsConfirmedTakeover") else 0)
            assert len(re.findall(r"\b" + symbol + r"\b", masked)) == expected, (path, symbol)
        if path == PAGE:
            # Display only: one immutable reader choosing between two hint texts.
            assert masked.count(PAGE_READER) == 1, (path, "Hint must read the central constant")
            assert len(re.findall(r"\bkeepsTakeover\b", masked)) == 2, (path, "Hint reader used beyond the hint")
            assert "(keepsTakeover ? kept : removed)" in masked, (path, "Hint must follow the constant")

    def compact(text):
        return re.sub(r"\s+", "", text)

    # Optional Codable evidence is absent in old JSON. Only a new takeover ID
    # may acquire it; permission changes/reinstall preserve the session evidence.
    assert "public fileprivate(set) var archiveTakeoverConfirmed: Bool?" in source
    assert "archiveTakeoverConfirmed = previous?.archiveTakeoverConfirmed" in source
    assert compact(body(core, "install")) == compact("""
        if session.calendarOrigin?.appointmentID != appointmentID {
            origin.archiveTakeoverConfirmed = Self.archiveKeepsConfirmedTakeover ? true : nil
        } else {
            origin.archiveTakeoverConfirmed = session.calendarOrigin?.archiveTakeoverConfirmed
        }
        session.calendarOrigin = origin
        session = session.localCalendarSafeSnapshot()
    """)
    for path, text in {**production_sources, CORE: core}.items():
        expected = 7 if path == CORE else 0
        assert len(re.findall(r"\barchiveTakeoverConfirmed\b", masked_strings(code(text)))) == expected, path

    assert compact(body(core, "withoutCalendarForArchive")) == compact("""
        return calendarArchiveProjection(keepingConfirmedTakeover: CalendarMeetingTakeover.archiveKeepsConfirmedTakeover)
    """)
    assert re.search(r"(?m)^    func calendarArchiveProjection\(keepingConfirmedTakeover: Bool\) -> Self \{", source)
    # Exact, deliberately narrow grammar prevents a second decision/override
    # hiding in the projection, or calendar-owned values leaking in strict mode.
    assert compact(body(core, "calendarArchiveProjection")) == compact("""
        guard let origin = calendarOrigin else { return self }
        var result = calendarArchiveContent()
        if !keepingConfirmedTakeover || origin.archiveTakeoverConfirmed != true {
            if origin.ownsTitle { result.title = "" }
            if origin.ownsParticipants { result.participantNames = nil }
            result.live.agenda.removeAll {
                $0.appointment_id == origin.appointmentID || $0.id == origin.appointmentID + ":agenda"
            }
            result.calendarDerivedFieldsRemoved = true
        } else {
            for index in result.live.agenda.indices {
                if result.live.agenda[index].appointment_id == origin.appointmentID
                    || result.live.agenda[index].id == origin.appointmentID + ":agenda" {
                    result.live.agenda[index].id = result.id.uuidString + ":agenda"
                    result.live.agenda[index].appointment_id = nil
                }
            }
        }
        result.calendarOrigin = nil
        return result
    """)


def persistence_guard(core, session, model, library):
    archive_policy_guard(core, {})
    assert "JSONEncoder().encode(s.localCalendarSafeSnapshot())" in code(session)
    local = body(core, "localCalendarSafeSnapshot")
    assert "guard let origin = calendarOrigin" in local
    assert "origin.ownsTitle" in local and "origin.ownsParticipants" in local
    assert "result.live.agenda.removeAll" in local
    content = body(core, "calendarArchiveContent")
    assert "guard let origin = calendarOrigin else { return self }" in content
    assert "var result = self" in top_level(content)
    assert "if origin.modelInfluencedStand {" in content
    cleanup = content.split("if origin.modelInfluencedStand {", 1)[1].split("}", 1)[0]
    assert "result.live = LiveStandV2(transcript_version: live.transcript_version)" in top_level(cleanup)
    assert "result.calendarDerivedFieldsRemoved = true" in top_level(cleanup)
    assert content.index("result.live = LiveStandV2(") < content.index("return result.localCalendarSafeSnapshot()")
    assert "return result.localCalendarSafeSnapshot()" in top_level(content)
    assert "modelInfluencedStand = false" not in content
    archive = body(core, "calendarArchiveProjection")
    for required in ("var result = calendarArchiveContent()", "result.calendarOrigin = nil",
                     'result.live.agenda[index].id = result.id.uuidString + ":agenda"',
                     "result.live.agenda[index].appointment_id = nil"):
        assert required in archive
    assert "origin.appointmentID" in archive
    assert not re.search(r"result\.live\s*=", archive)
    assert "modelInfluencedStand" not in archive
    assert not re.search(r"result\.(?:title|participantNames)\s*=", content)
    assert not re.search(r"result\.live\.\w+\s*=", content)
    assert "calendarDerivedFieldsRemoved = nil" not in archive + content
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

    def test_archive_boundary_has_one_variant_a_constant_and_no_other_production_decision(self):
        sources = production_swift_sources()
        archive_policy_guard(self.core, sources)
        mutations = [
            self.core.replace("archiveKeepsConfirmedTakeover: Bool = true", "archiveKeepsConfirmedTakeover: Bool = false"),
            self.core.replace("public static let archiveKeepsConfirmedTakeover", "private static let archiveKeepsConfirmedTakeover"),
            self.core + "\nlet archiveKeepsConfirmedTakeover = false",
            self.core.replace("nonisolated public static let", "public static let"),
            self.core.replace("CalendarMeetingTakeover.archiveKeepsConfirmedTakeover)", "false)"),
            self.core.replace("CalendarMeetingTakeover.archiveKeepsConfirmedTakeover)", "true)"),
            self.core.replace("return calendarArchiveProjection(", "return self // calendarArchiveProjection("),
            self.core.replace("if !keepingConfirmedTakeover || origin.archiveTakeoverConfirmed != true {", "if keepingConfirmedTakeover {"),
            self.core.replace("if !keepingConfirmedTakeover || origin.archiveTakeoverConfirmed != true {", "if false {"),
            self.core.replace(" || origin.archiveTakeoverConfirmed != true", ""),
            self.core.replace("origin.archiveTakeoverConfirmed != true", "origin.archiveTakeoverConfirmed == false"),
            self.core.replace("archiveTakeoverConfirmed: Bool?", "archiveTakeoverConfirmed: Bool = true"),
            self.core.replace("archiveTakeoverConfirmed = previous?.archiveTakeoverConfirmed", "archiveTakeoverConfirmed = true"),
            self.core.replace("session.calendarOrigin?.appointmentID != appointmentID", "true"),
            self.core.replace("origin.archiveTakeoverConfirmed = session.calendarOrigin?.archiveTakeoverConfirmed",
                              "origin.archiveTakeoverConfirmed = true"),
            self.core.replace("keepingConfirmedTakeover: Bool)", "keepingConfirmedTakeover: Bool = false)"),
            self.core.replace("    func calendarArchiveProjection(", "    public func calendarArchiveProjection("),
            self.core.replace('if origin.ownsTitle { result.title = "" }', ""),
            self.core.replace("if origin.ownsParticipants { result.participantNames = nil }", ""),
            self.core.replace("result.live.agenda.removeAll {", "result.live.agenda.forEach {"),
            self.core.replace("var result = calendarArchiveContent()", "var result = localCalendarSafeSnapshot()"),
            self.core.replace("return result\n    }\n}", 'result.title = ""; return result\n    }\n}'),
            self.core.replace("if !keepingConfirmedTakeover || origin.archiveTakeoverConfirmed != true {", "let otherArchivePolicy = false; if otherArchivePolicy {"),
        ]
        for index, mutant in enumerate(mutations):
            self.assertNotEqual(mutant, self.core, f"Inactive archive mutation {index}")
            with self.subTest(mutation=index), self.assertRaises((AssertionError, ValueError)):
                archive_policy_guard(mutant, sources)
        page = sources[PAGE]
        for old, new in ((PAGE_READER, "static let keepsTakeover = true"),
                         (PAGE_READER, "static let keepsTakeover = false"),
                         (PAGE_READER, PAGE_READER.replace("static let", "static var")),
                         ("(keepsTakeover ? kept : removed)", "kept"),
                         ("(keepsTakeover ? kept : removed)", "(keepsTakeover ? removed : kept)")):
            self.assertEqual(page.count(old), 1, old)
            with self.subTest(page=new), self.assertRaises(AssertionError):
                archive_policy_guard(self.core, {**sources, PAGE: page.replace(old, new)})
        for path in (MODEL, LIBRARY, PAGE, "Other/Archive.swift"):
            for injection in (
                "let archiveKeepsConfirmedTakeover: Bool = false",
                "let policy = CalendarMeetingTakeover.archiveKeepsConfirmedTakeover",
                "let output = session.calendarArchiveProjection(keepingConfirmedTakeover: true)",
                "let output = session.calendarArchiveProjection(keepingConfirmedTakeover: false)",
            ):
                with self.subTest(path=path, injection=injection), self.assertRaises(AssertionError):
                    archive_policy_guard(self.core, {**sources, path: sources.get(path, "") + "\n" + injection})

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
                          "let rows = try reader.events(in: window)", "try suggestions.loadFromUserAction(action: action, reader: reader, in: window)"):
            with self.subTest(injection=injection), self.assertRaises((AssertionError, ValueError)):
                startup_guard(self.core, [self.model + "\n" + injection])

    def test_ui_can_inspect_grants_and_availability_without_granting_access(self):
        event = read(EVENT)
        availability_guard(self.core, event)
        for old, new in (
            ("public private(set) var permissions:", "private var permissions:"),
            ("public private(set) var permissions:", "public var permissions:"),
            ("public var available: CalendarFieldPermissions", "private var available: CalendarFieldPermissions"),
            ("title: hasText(event.title)", "title: permissions.conversation.title"),
            ("location: hasText(event.location)", "location: true"),
            ("agenda: hasText(event.agenda)", "agenda: true"),
            ("event.participantNames.contains(where:", "[].contains(where:"),
            ("event.end >= event.start", "true"),
            ("event.end.timeIntervalSinceReferenceDate.isFinite", "true"),
            ("time: event.hasSchedule && ", "time: "),
            ("event.hasSchedule && !event.isAllDay", "!event.isAllDay"),
        ):
            with self.subTest(mutation=old), self.assertRaises((AssertionError, IndexError)):
                availability_guard(self.core.replace(old, new), event)
        for field in ("start", "end", "isAllDay"):
            old = f"{field}: allowed.time && hasSchedule ? {field} : nil"
            new = f"{field}: allowed.time ? {field} : nil"
            with self.subTest(mutation=field), self.assertRaises(AssertionError):
                availability_guard(self.core, event.replace(old, new))

    def test_only_calendar_button_can_construct_and_consume_one_action(self):
        sources = production_swift_sources()
        load_action_guard(self.core, sources)
        for old, new in (
            ("guard !consumed else { return false }", ""),
            ("consumed = true", "consumed = false"),
            ("guard action.consume() else { return }", ""),
            ("action: CalendarSuggestionLoadAction,", ""),
            ("fileprivate func consume()", "public func consume()"),
        ):
            with self.subTest(mutation=old), self.assertRaises((AssertionError, ValueError)):
                load_action_guard(self.core.replace(old, new), sources)
        invalidate = body(self.core, "invalidate")
        with self.assertRaises((AssertionError, ValueError)):
            load_action_guard(self.core.replace(invalidate, invalidate + "\naction.consumed = false"), sources)
        hooks = ("task(id: scenePhase)", "task", "onAppear", "onChange(of: scenePhase)",
                 "onReceive(NotificationCenter.default.publisher(for: .EKEventStoreChanged))")
        creation = "let action = CalendarSuggestionLoadAction()"
        load = "try cache.loadFromUserAction(action: action, reader: reader, in: window)"
        for hook in hooks:
            for operation in (load, load.replace("cache.", ""), creation, creation + "; " + load):
                with self.subTest(hook=hook, operation=operation), self.assertRaises((AssertionError, ValueError)):
                    load_action_guard(self.core, {"fixture.swift": "view." + hook + " { " + operation + " }"})
        # Surviving review mutants: fresh action in .task(id: scenePhase), and
        # EKEventStoreChanged -> helper -> load. Also cover cross-file, two-hop
        # calls, scene activation, and unqualified calls at the sensitive leaf.
        for hook in hooks:
            for leaf in (load, load.replace("cache.", "")):
                for renews in (False, True):
                    fixtures = {
                        "view.swift": "view." + hook + " { reloadCalendar() }",
                        "helper.swift": "func reloadCalendar() { renewCalendar() }",
                        "leaf.swift": "func renewCalendar() { " + (creation + "; " if renews else "") + leaf + " }",
                    }
                    with self.subTest(hook=hook, leaf=leaf, renews=renews), self.assertRaises(AssertionError):
                        load_action_guard(self.core, fixtures)
        # Positive wiring: create AND consume directly in the explicit calendar
        # button. There is deliberately no first-load callback in the sheet.
        button = 'Button("Kalender", systemImage: "calendar") { ' + creation + "; " + load + "; showCalendar = true }"
        load_action_guard(self.core, {"button.swift": button})
        load_action_guard(self.core, {"button.swift": button.replace(load, "do { " + load + " } catch { error = error.localizedDescription }")})
        # Second explicit form: the handler first, then a label that starts with the calendar image.
        labelled = ("Button { " + creation + "; " + load + "; showCalendar = true } label: { "
                    'Image(systemName: "calendar").frame(minWidth: 44, minHeight: 44) }')
        load_action_guard(self.core, {"button.swift": labelled})
        load_action_guard(self.core, {"button.swift": labelled.replace(load, "do { " + load + " } catch { error = error.localizedDescription }")})
        for mutant in (
            labelled.replace('"calendar"', '"clock"'),
            labelled.replace('Image(systemName: "calendar")', 'Text("calendar")'),
            labelled.replace("label: { Image", "label: { EmptyView(); Image"),
            labelled.split(" label:")[0],
            labelled.replace(" label: {", "\nButton {} label: {"),
            labelled.replace("action: action", "action: .init()"),
            labelled.replace("cache.loadFromUserAction", "loadFromUserAction"),
            labelled.replace(load, "Task { " + load + " }"),
            labelled.replace(creation, "Task { " + creation + " }"),
            labelled.replace(creation, creation + "; " + creation.replace("action =", "other =")),
            labelled.replace("Button {", "view.task {"),
            labelled.replace("Button {", "Button { Task {").replace("} label:", "} } label:"),
        ):
            with self.subTest(mutant=mutant), self.assertRaises(AssertionError):
                load_action_guard(self.core, {"fixture.swift": mutant})
        load_action_guard(self.core, {"view.swift": "view.task { cache.suggestions() }.onAppear { cache.suggestions() }"
                                    ".onChange(of: scenePhase) { cache.invalidate() }"
                                    ".onReceive(EKEventStoreChanged) { cache.invalidate() }"})
        load_action_guard(self.core, {"view.swift": "view.onReceive(EKEventStoreChanged) { clear() }",
                                    "helper.swift": "func clear() { cache.invalidate() }"})
        for mutant in (
            button.replace('"calendar"', '"clock"'),
            button.replace('"Kalender"', '"Aufnahme"'),
            button.replace("action: action", "action: .init()"),
            button.replace("action: action", "action: olderAction"),
            button.replace("cache.loadFromUserAction", "loadFromUserAction"),
            button.replace(load, "Task { " + load + " }"),
            button.replace(creation, "Task { " + creation + " }"),
            button.replace(creation, creation + "; " + creation.replace("action =", "other =")),
            "let factory = CalendarSuggestionLoadAction.init",
            "let load = cache.loadFromUserAction",
            "func helper(action: CalendarSuggestionLoadAction) { " + load + " }",
        ):
            with self.subTest(mutant=mutant), self.assertRaises(AssertionError):
                load_action_guard(self.core, {"fixture.swift": mutant})

    def test_existing_sync_has_no_calendar_or_meeting_source(self):
        sources = [read("iPhone/Library/LibrarySync.swift"), read("iPhone/Library/AblageSync.swift")]
        sync_source_guard(sources)
        for symbol in ("CalendarEvent", "CalendarLocalOrigin", "CalendarMeetingTakeover", "CalendarReader",
                       "EventKitCalendarStore", "LiveMeetingSession", "LiveSessionStore", "MeetingArchive", "MeetingLibrary"):
            for index in range(len(sources)):
                mutated = list(sources)
                mutated[index] += "\nlet leakedSource: " + symbol
                with self.subTest(symbol=symbol, source=index), self.assertRaises(AssertionError):
                    sync_source_guard(mutated)

    def test_persistence_and_archive_require_origin_protection(self):
        persistence_guard(self.core, self.session, self.model, self.library)
        mutations = [
            (self.core, self.session.replace("s.localCalendarSafeSnapshot()", "s"), self.model, self.library),
            (self.core, self.session, self.model, self.library.replace("session.withoutCalendarForArchive()", "session")),
            (self.core.replace("var result = calendarArchiveContent()", "var result = self"), self.session, self.model, self.library),
            (self.core.replace("result.calendarOrigin = nil", "result.calendarOrigin = calendarOrigin"), self.session, self.model, self.library),
            (self.core.replace("result.live.agenda[index].appointment_id = nil", ""), self.session, self.model, self.library),
            (self.core.replace('result.live.agenda[index].id = result.id.uuidString + ":agenda"', ""), self.session, self.model, self.library),
            (self.core.replace("if origin.modelInfluencedStand {", "if false {"), self.session, self.model, self.library),
            (self.core.replace("result.live = LiveStandV2(transcript_version: live.transcript_version)", ""), self.session, self.model, self.library),
            (self.core.replace("return result.localCalendarSafeSnapshot()", "return result"), self.session, self.model, self.library),
            (self.core.replace("return result.localCalendarSafeSnapshot()",
                               "result.live.summary = live.summary; return result.localCalendarSafeSnapshot()"), self.session, self.model, self.library),
            (self.core.replace("result.calendarDerivedFieldsRemoved = true", "result.calendarDerivedFieldsRemoved = nil"), self.session, self.model, self.library),
            (self.core.replace("result.calendarDerivedFieldsRemoved = true", "result.calendarDerivedFieldsRemoved = true; result.calendarOrigin?.modelInfluencedStand = false"), self.session, self.model, self.library),
            (self.core.replace("result.calendarOrigin = nil", 'result.title = ""; result.calendarOrigin = nil'), self.session, self.model, self.library),
            (self.core.replace("result.calendarOrigin = nil", 'result.participantNames = nil; result.calendarOrigin = nil'), self.session, self.model, self.library),
            (self.core.replace("result.calendarOrigin = nil", 'result.live = LiveStandV2(); result.calendarOrigin = nil'), self.session, self.model, self.library),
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
