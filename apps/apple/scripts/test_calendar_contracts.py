"""Offline I3/E7 guards with in-memory counterprobes; no calendar or network.

Behavior lives in VoiceCore's CalendarTests (Mac gate). These source contracts
are tripwires, not a proof of Swift behavior or SDK compatibility.
"""
import ast
import hashlib
import pathlib
import plistlib
import re
import runpy
import unittest
from unittest.mock import patch

ROOT = pathlib.Path(__file__).resolve().parents[1]
ADAPTER = "iPhone/Calendar/EventKitCalendarStore.swift"
READER = "VoiceCore/Sources/VoiceCore/CalendarReader.swift"
VALUES = "VoiceCore/Sources/VoiceCore/CalendarEvent.swift"
KEY = "NSCalendarsFullAccessUsageDescription"


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


def code(source):
    # Keep strings intact, so comment markers inside strings do not eat code.
    pattern = r'"(?:\\.|[^"\\])*"|//[^\n]*|/\*[\s\S]*?\*/'
    return re.sub(pattern, lambda m: " " if m[0].startswith(("//", "/*")) else m[0], source)


def action_body(source):
    source = code(source)
    match = re.search(r"func requestAccessFromUserAction\(\) async throws\s*\{", source)
    assert match, "Dedicated user-action method missing"
    start = match.end()
    depth = 1
    for token in re.finditer(r'"(?:\\.|[^"\\])*"|[{}]', source[start:]):
        if token[0] == "{":
            depth += 1
        elif token[0] == "}":
            depth -= 1
        if depth == 0:
            end = start + token.start()
            return source[start:end], source[:match.start()] + source[end + 1:]
    raise AssertionError("Unbalanced user-action body")


def read_only_guard(source):
    # Deliberately receiver-independent: aliases of the store must not bypass it.
    assert not re.search(r"\.\s*(?:save|remove|commit|saveCalendar|removeCalendar)\b", code(source))


def request_guard(adapter, reader):
    body, outside = action_body(adapter)
    calls = r"\brequest(?:Access|FullAccess\w*|WriteOnlyAccess\w*)\s*(?:\(|\{)"
    assert len(re.findall(r"\.requestFullAccessToEvents\s*(?:\(|\{)", body)) == 1
    assert not re.search(calls, outside), "Calendar permission requested outside user action"
    assert not re.search(r"\brequest(?:Access|WriteOnlyAccess\w*|FullAccessToReminders)\s*(?:\(|\{)", body)
    reader_body, reader_outside = action_body(reader)
    assert ".requestAccessFromUserAction()" in reader_body
    for source in (outside, reader_outside):
        assert not re.search(r"\.\s*requestAccessFromUserAction\s*\(", source)


def local_only_guard(source):
    source = code(source)
    assert set(re.findall(r"^import (\w+)", source, re.M)) <= {"Foundation", "EventKit"}
    forbidden = r"\b(?:URLSession|URLRequest|HTTPClient|NWConnection|WCSession|CKContainer|CloudKit|VoiceTransport|LibrarySync|AblageSync)\b"
    assert not re.search(forbidden, source)
    assert not re.search(r"\.\s*(?:send|upload|download|connect|sync|dataTask|uploadTask|downloadTask)\s*\(", source)
    # Minimize what is read: no free-form notes, URLs, email fallbacks or attendee addresses.
    assert not re.search(r"\.\s*(?:notes|url|emailAddress)\b", source)


def isolation_guard(adapter, reader, values):
    assert "@MainActor\nfinal class EventKitCalendarStore: CalendarEventStore" in adapter
    assert "private lazy var store = EKEventStore()" in adapter
    assert "withCheckedThrowingContinuation" in adapter
    callback = adapter.split("store.requestFullAccessToEvents", 1)[1].split("\n            }", 1)[0]
    assert "continuation.resume" in callback
    assert not re.search(r"\b(?:self|store|EKEvent)\b", code(callback))
    assert "@unchecked Sendable" not in adapter
    assert "Task.detached" not in adapter
    assert "@MainActor\npublic protocol CalendarEventStore" in reader
    assert "@MainActor\npublic final class CalendarReader" in reader
    assert "import EventKit" not in reader + values
    assert "EKEvent" not in reader + values
    for name in ("CalendarEvent", "CalendarEventFields", "CalendarSharingPermissions", "CalendarFieldPermissions"):
        assert re.search(r"struct " + name + r"[^\n]*\bSendable\b", values)


def sharing_defaults_guard(values):
    values = code(values)

    def parameters(name):
        match = re.search(r"\bstruct\s+" + name + r"\b[^{}]*\{[^{}]*?\binit\s*\((.*?)\)\s*\{",
                          values, re.S)
        assert match, (name, "Initializer missing")
        return match[1].split(",")

    fields = parameters("CalendarFieldPermissions")
    expected = {"title", "time", "location", "participants", "agenda"}
    assert len(fields) == len(expected)
    for parameter in fields:
        match = re.fullmatch(r"\s*(\w+)\s*:\s*Bool\s*=\s*false\s*", parameter)
        assert match, ("Field must default to false", parameter)
        assert match[1] in expected
        expected.remove(match[1])

    purposes = parameters("CalendarSharingPermissions")
    expected = {"conversation", "model"}
    assert len(purposes) == len(expected)
    for parameter in purposes:
        match = re.fullmatch(r"\s*(\w+)\s*:\s*CalendarFieldPermissions\s*=\s*\.\s*init\s*\(\s*\)\s*",
                             parameter)
        assert match, ("Purpose must use disabled field defaults", parameter)
        assert match[1] in expected
        expected.remove(match[1])


def usage_guard(generator, plist):
    info = plistlib.loads(plist.encode("utf-8"))
    text = info.get(KEY)
    assert isinstance(text, str) and text.strip()
    assert all(term in text for term in ("Termine", "nur lesend", "verlassen das Gerät nicht"))
    literals = []
    for node in ast.walk(ast.parse(generator)):
        if isinstance(node, ast.Dict):
            for key, value in zip(node.keys, node.values):
                if isinstance(key, ast.Constant) and key.value == KEY:
                    literals.append(ast.literal_eval(value))
    assert literals == [text], "Generator and checked-in usage text must agree"


def uid(name):
    return hashlib.sha1(name.encode()).hexdigest()[:24].upper()


def membership_guard(objects, project):
    required = (ADAPTER, READER, VALUES)
    for target in ("VoicePhone", "VoiceWatch", "VoiceShare"):
        phase = objects[uid(target + "sources")]
        paths = [objects[objects[item]["fileRef"]]["path"] for item in phase["files"]]
        checked_in = re.search(r'"' + uid(target + "sources") + r'" = \{ ([^{}]*)\}', project)
        assert checked_in
        for path in required:
            count = 1 if target == "VoicePhone" else 0
            assert paths.count(path) == count, (target, path)
            assert checked_in[1].count('"' + uid(target + path) + '"') == count


class CalendarContracts(unittest.TestCase):
    def test_sharing_defaults_are_off_for_every_field_and_both_purposes(self):
        source = read(VALUES)
        sharing_defaults_guard(source)
        # Formatting must not affect the guard, including newlines in defaults.
        spaced = re.sub(r"\s+", " ", code(source))
        spaced = re.sub(r"([():,=])", r"\n \1\t", spaced)
        sharing_defaults_guard(spaced)
        for field in ("title", "time", "location", "participants", "agenda"):
            pattern = r"(\b" + field + r"\s*:\s*Bool\s*=\s*)false\b"
            for candidate in (source, spaced):
                with self.subTest(field=field, reformatted=candidate == spaced):
                    mutant, count = re.subn(pattern, r"\g<1>true", candidate)
                    self.assertEqual(count, 1, "Counterprobe must change exactly one default")
                    with self.assertRaises(AssertionError):
                        sharing_defaults_guard(mutant)
            for purpose in ("conversation", "model"):
                with self.subTest(field=field, purpose=purpose):
                    pattern = r"(\b" + purpose + r"\s*:\s*CalendarFieldPermissions\s*=\s*)\.init\(\)"
                    mutant, count = re.subn(pattern, r"\g<1>CalendarFieldPermissions(" + field + ": true)", source)
                    self.assertEqual(count, 1)
                    with self.assertRaises(AssertionError):
                        sharing_defaults_guard(mutant)

    def test_adapter_cannot_write_even_through_store_aliases(self):
        source = read(ADAPTER)
        read_only_guard(source)
        for call in ("try store.save(event, span: .thisEvent)", "try alias.remove(event, span: .futureEvents)",
                     "try store.commit()", "let write = store.save", "try alias.saveCalendar(calendar, commit: true)"):
            with self.subTest(counterprobe=call), self.assertRaises(AssertionError):
                read_only_guard(source + "\n" + call)

    def test_only_explicit_action_can_request_calendar_access(self):
        adapter, reader = read(ADAPTER), read(READER)
        request_guard(adapter, reader)
        for call in ("store.requestFullAccessToEvents { _, _ in }", "store.requestAccess(to: .event) { _, _ in }",
                     "store.requestWriteOnlyAccessToEvents { _, _ in }"):
            with self.subTest(counterprobe=call), self.assertRaises(AssertionError):
                request_guard(adapter + "\ninit() { " + call + " }", reader)
        with self.assertRaises(AssertionError):
            request_guard(adapter, reader + "\nfunc appeared() async throws { try await store.requestAccessFromUserAction() }")
        with self.assertRaises(AssertionError):
            request_guard(adapter.replace("requestFullAccessToEvents", "requestAccess"), reader)

    def test_adapter_is_local_and_minimizes_fields(self):
        source = read(ADAPTER)
        local_only_guard(source)
        for call in ("URLSession.shared", "relay.send(payload)", "LibrarySync.shared", "client.sync()",
                     "import CloudKit", "event.notes", "event.url", "person.emailAddress"):
            with self.subTest(counterprobe=call), self.assertRaises(AssertionError):
                local_only_guard(source + "\n" + call)

    def test_main_actor_owns_eventkit_and_only_values_leave_it(self):
        adapter, reader, values = read(ADAPTER), read(READER), read(VALUES)
        isolation_guard(adapter, reader, values)
        for old, new in (("@MainActor", ""), ("private lazy var store", "let store"),
                         ("continuation.resume", "self.resume")):
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                isolation_guard(adapter.replace(old, new), reader, values)
        with self.assertRaises(AssertionError):
            isolation_guard(adapter, reader, values.replace("Sendable", "Codable"))

    def test_usage_description_in_generator_and_plist_matches(self):
        generator, plist = read("scripts/generate_project.py"), read("VoicePhone-Info.plist")
        usage_guard(generator, plist)
        for changed_generator, changed_plist in ((generator.replace(KEY, "MissingKey"), plist),
                                                 (generator, plist.replace(KEY, "MissingKey")),
                                                 (generator, plist.replace("nur lesend", "schreibend"))):
            with self.assertRaises(AssertionError):
                usage_guard(changed_generator, changed_plist)

    def test_only_phone_compiles_calendar_and_project_matches_generator(self):
        # Generate entirely in memory, following the other Apple contract tests.
        writes = {}
        def capture(path, data):
            writes[path.relative_to(ROOT).as_posix()] = data
            return len(data)
        with patch.object(pathlib.Path, "write_bytes", capture), patch.object(pathlib.Path, "mkdir"), \
                patch.object(pathlib.Path, "read_bytes", return_value=b""):
            objects = runpy.run_path(str(ROOT / "scripts/generate_project.py"))["objects"]
        project = read("LocalVoice.xcodeproj/project.pbxproj")
        membership_guard(objects, project)
        self.assertEqual(writes["LocalVoice.xcodeproj/project.pbxproj"].decode("utf-8"), project)
        self.assertEqual(writes["VoicePhone-Info.plist"].decode("utf-8"), read("VoicePhone-Info.plist"))
        for path in (ADAPTER, READER, VALUES):
            broken = dict(objects)
            phase = uid("VoicePhone" + "sources")
            broken[phase] = dict(objects[phase], files=[item for item in objects[phase]["files"]
                                                      if item != uid("VoicePhone" + path)])
            with self.subTest(counterprobe=path), self.assertRaises(AssertionError):
                membership_guard(broken, project)
            with self.assertRaises(AssertionError):
                membership_guard(objects, project.replace('"' + uid("VoicePhone" + path) + '"', '"MISSING"'))


if __name__ == "__main__":
    unittest.main()
