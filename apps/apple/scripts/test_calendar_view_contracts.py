"""Offline: Oberfläche „Termine“ (I3, lva#1138) hält die Regeln der Kalender-Logik ein. Jede Prüfung hat Gegenproben
im Speicher. Verhalten prüfen die XCTest-Dateien CalendarAgendaTests und MeetingPlanDraftTests sowie die UI-Tests am Mac;
diese Quelltext-Verträge sind Stolperdrähte, kein Beweis.

Regeln (Zielbild §4.1, §11 I3, §12 E7; apps/apple/docs/1138-calendar-logic.md):
- Nach Kalenderzugriff fragt nur der Tipp auf „Kalender erlauben“; Öffnen, Erscheinen, Zurückkehren und Neuladen lesen nur.
- EventKit bleibt im Adapter; der Store entsteht erst mit dem Blatt, nie beim App-Start.
- Gerätetermine stehen nur im Speicher des Blatts: nicht sichern, nicht protokollieren, nicht abgleichen, nicht antippbar.
- Teil B: „Aufnehmen“ öffnet nur die Seite „Aus dem Termin aufnehmen“. Dort ist alles aus; weitergegeben werden Termin und
  Freigaben allein durch den Tipp auf „Weiter zur Einwilligung“, und zwar an genau eine Stelle (`presentCalendarMeeting`).
- Eigene Entwürfe liegen geschützt auf dem iPhone, ohne Backup und ohne Abgleich.
- Die Probe gibt es nur im DEBUG-Bau, mit erfundenen Daten.
- Die Texte versprechen nichts, was es noch nicht gibt (Einladungen, Abgleich mit dem PC).
"""
import hashlib
import pathlib
import re
import runpy
import unittest
from unittest.mock import patch

ROOT = pathlib.Path(__file__).resolve().parents[1]
ADAPTER = "iPhone/Calendar/EventKitCalendarStore.swift"
CHANGE = "iPhone/Calendar/CalendarChange.swift"
STORE = "iPhone/Calendar/CalendarDraftStore.swift"
MODEL = "iPhone/Calendar/CalendarSheetModel.swift"
SHEET = "iPhone/Calendar/CalendarSheet.swift"
FORM = "iPhone/Calendar/CalendarDraftForm.swift"
PROBE = "iPhone/Calendar/CalendarProbe.swift"
PAGE = "iPhone/Calendar/CalendarTakeoverPage.swift"
BAR = "iPhone/Calendar/CalendarSuggestionBar.swift"
GRANTS = "iPhone/Calendar/CalendarGrantsSheet.swift"
LIVE = "iPhone/LiveMeeting/LiveMeetingViews.swift"
LIVE_PROBE = "iPhone/LiveMeeting/LiveStandProbe.swift"
CHOICE = "VoiceCore/Sources/VoiceCore/CalendarTakeoverChoice.swift"
LIBRARY = "iPhone/MeetingLibrary.swift"
AGENDA = "VoiceCore/Sources/VoiceCore/CalendarAgenda.swift"
DRAFT = "VoiceCore/Sources/VoiceCore/MeetingPlanDraft.swift"
VALUES = "VoiceCore/Sources/VoiceCore/CalendarEvent.swift"
UITESTS = "UITests/VoiceUITests.swift"
NEW_SOURCES = (CHANGE, STORE, MODEL, SHEET, FORM, PROBE, AGENDA, DRAFT, PAGE, CHOICE, BAR, GRANTS)
# Nicht eingecheckte Ordner (am Mac vorhanden) gehören nicht zur Prüfung.
SKIPPED = {"Tests", "UITests", "Vendor", "DerivedData", ".build", "build"}


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


def code(source):
    """Quelltext ohne Kommentare; Zeichenketten bleiben stehen."""
    pattern = r'"(?:\\.|[^"\\])*"|//[^\n]*|/\*[\s\S]*?\*/'
    return re.sub(pattern, lambda m: " " if m[0].startswith(("//", "/*")) else m[0], source)


def block(source, opener):
    """Rumpf hinter `opener` (endet auf „{“) bis zur passenden schließenden Klammer."""
    assert source.count(opener) == 1, (opener, source.count(opener))
    start = source.index(opener) + len(opener)
    depth = 1
    for token in re.finditer(r'"(?:\\.|[^"\\])*"|[{}]', source[start:]):
        if token[0] == "{":
            depth += 1
        elif token[0] == "}":
            depth -= 1
        if depth == 0:
            return source[start:start + token.start()]
    raise AssertionError("Klammern nicht ausgeglichen: " + opener)


def ordered(text, *parts):
    """Alle Teile kommen vor, in dieser Reihenfolge."""
    at = -1
    for part in parts:
        found = text.find(part, at + 1)
        assert found >= 0, part
        at = found


def app_sources():
    sources = {}
    for folder in ("iPhone", "Shared", "Watch", "Share", "VoiceCore/Sources"):
        base = ROOT / folder
        if not base.exists():
            continue
        for path in base.rglob("*.swift"):
            relative = path.relative_to(ROOT)
            if SKIPPED & set(relative.parts):
                continue
            sources[relative.as_posix()] = path.read_text(encoding="utf-8")
    return sources


# Jede Nennung außer der Deklaration zählt: mit oder ohne Empfänger, als Aufruf oder als weitergereichte Funktion.
REQUEST = r"(?<!func )\brequestAccessFromUserAction\b"
ALLOW = r"(?<!func )\ballowFromUserAction\b"
DECLARED = {"requestAccessFromUserAction": r"\bfunc requestAccessFromUserAction\(\) async", "allowFromUserAction": r"\bfunc allowFromUserAction\(\) async"}


def request_guard(sources):
    """Die Systemabfrage hat genau eine Kette: Knopf → Modell → CalendarAgenda → CalendarReader → Adapter."""
    declared = {name: [] for name in DECLARED}
    for path, source in sources.items():
        text = code(source)
        requests = len(re.findall(REQUEST, text))
        allows = len(re.findall(ALLOW, text))
        for name, pattern in DECLARED.items():
            declared[name] += [path] * len(re.findall(pattern, text))
            assert len(re.findall(r"\bfunc " + name + r"\b", text)) == len(re.findall(pattern, text)), (path, name)
        if path == MODEL:
            body = block(text, "func allowFromUserAction() async {")
            assert len(re.findall(REQUEST, body)) == 1 and requests == 1, path
            assert "agenda.requestAccessFromUserAction()" in body, path
            assert allows == 0, path
        elif path == AGENDA:
            body = block(text, "public func requestAccessFromUserAction() async -> Bool {")
            assert len(re.findall(REQUEST, body)) == 1 and requests == 1, path
            assert allows == 0, path
        elif path == SHEET:
            body = block(text, "private func allowButton(_ title: String) -> some View {")
            action = block(body, "Button {")
            assert len(re.findall(ALLOW, action)) == 1 and allows == 1, path
            assert requests == 0, path
        elif path == "VoiceCore/Sources/VoiceCore/CalendarReader.swift":
            # Reader ruft den Store, sonst nichts; Einzelheiten prüft test_calendar_contracts.py.
            assert requests == 1 and ".requestAccessFromUserAction()" in text and allows == 0, path
        else:
            assert requests == 0 and allows == 0, path
    # Deklariert wird die Abfrage nur in der Kette selbst (Protokoll, Reader, Adapter, Blick) und im erfundenen Kalender der Probe.
    assert sorted(declared["requestAccessFromUserAction"]) == sorted([
        ADAPTER, PROBE, AGENDA, "VoiceCore/Sources/VoiceCore/CalendarReader.swift", "VoiceCore/Sources/VoiceCore/CalendarReader.swift"]), declared
    assert declared["allowFromUserAction"] == [MODEL], declared
    # Laden liest nur; das Blatt lädt beim Erscheinen, beim Zurückkehren und nach Kalenderänderungen.
    model = code(sources[MODEL])
    assert block(model, "func reload() {").strip() == "device = agenda.snapshot(range)"
    assert not re.search(r"request|allow", block(model, "init(store: any CalendarEventStore) {"))
    snapshot = block(code(sources[AGENDA]), "public func snapshot(_ range: CalendarListRange, now: Date = Date(), calendar: Calendar = .current) -> CalendarAgendaSnapshot {")
    assert not re.search(r"request", snapshot)
    sheet = code(sources[SHEET])
    view = sheet.split("struct CalendarSheet: View {", 1)[1]
    assert [line.strip() for line in block(view, ".task {").strip().split("\n")] == [
        "drafts.loadIfNeeded()", "model.reload()"]
    hooks = re.findall(r"\.onReceive\(NotificationCenter\.default\.publisher\(for: ([\w.]+)\)\) \{ _ in ([^}]*)\}", view)
    assert hooks == [("UIApplication.didBecomeActiveNotification", "refresh(calendarChanged: false) "),
                     ("CalendarChange.notification", "refresh(calendarChanged: true) ")], hooks
    # Neu lesen und eine veraltete Auswahl verwerfen; sonst nichts, vor allem keine Abfrage.
    refresh = block(view, "private func refresh(calendarChanged: Bool) {")
    assert [line.strip() for line in refresh.strip().split("\n")] == [
        "model.reload()", "if calendarChanged { recording?.suggestions.invalidate() }",
        "guard let selected = taking, selected.source == .device else { return }",
        "if calendarChanged || model.device.access != .fullAccess { taking = nil }"], refresh
    assert len(re.findall(r"\brefresh\(", view)) == 3
    assert not re.search(r"\.on(?:Appear|Change)\b", view)
    assert not re.search(r"\.(?:task|onAppear|onChange|onReceive)\b|requestAccess|allowFrom|\bTask\b|\bawait\b", code(sources[PAGE]))


def eventkit_guard(sources):
    """EventKit nur im Adapter (und der Name der Änderungsmeldung); der Store entsteht erst mit dem Blatt."""
    for path, source in sources.items():
        text = code(source)
        if path == ADAPTER:
            continue
        if path == CHANGE:
            assert re.findall(r"\bEK\w+", text) == ["EKEventStoreChanged"], path
            assert text.count("import EventKit") == 1, path
            assert not re.search(r"request|\(\s*\)", text), path
            continue
        assert "import EventKit" not in text, path
        assert not re.search(r"\bEK[A-Z]\w+", text), path
        created = len(re.findall(r"\bEventKitCalendarStore\s*\(", text))
        models = len(re.findall(r"\bCalendarSheetModel\s*(?:\(|\.forSheet\s*\()", text))
        if path == MODEL:
            factory = block(text, "private static func store() -> any CalendarEventStore {")
            assert created == 1 and "return EventKitCalendarStore()" in factory, path
            # Der Store entsteht für das Blatt und für den einen Leseversuch im Tipp auf den Kalender-Knopf, sonst nie.
            assert "static func forSheet() -> CalendarSheetModel { CalendarSheetModel(store: store()) }" in text, path
            assert "static func suggestionReader() -> CalendarReader { CalendarReader(store: store()) }" in text, path
            assert len(re.findall(r"(?<!func )\bstore\(\)", text)) == 3, path  # Blatt, Leser, Probe (nur DEBUG)
            # Kein gemeinsames Exemplar: Mit dem Blatt verschwinden Store und angezeigte Termine.
            assert "static let" not in text and "static var" not in text, path
        elif path == SHEET:
            assert created == 0 and models == 1, path
            assert "@StateObject private var model = CalendarSheetModel.forSheet()" in text, path
        else:
            assert created == 0 and models == 0, path


FORBIDDEN_FOR_DEVICE_EVENTS = (r"\b(?:UserDefaults|JSONEncoder|PropertyListEncoder|NSKeyedArchiver|FileManager|URLSession|URLRequest|"
                               r"UIPasteboard|ShareLink|Logger|OSLog|NSLog|os_log|print|debugPrint|dump|MeetingLibrary|VoiceModel|"
                               r"LibrarySync|AblageSync|WCSession|CalendarDraftStore\.shared\.save|sharing|modelFields|conversationFields)\b")


def device_events_guard(sources):
    """Gerätetermine: nur anzeigen. Kein Sichern, kein Protokoll, kein Versand, keine Übernahme, kein Tipp-Ziel."""
    for path in (MODEL, AGENDA, PAGE, CHOICE, BAR, GRANTS):
        text = code(sources[path])
        assert not re.search(FORBIDDEN_FOR_DEVICE_EVENTS, text), path
        assert not re.search(r"\.\s*(?:write|send|upload|sync|save|append)\s*\(", text), path
        assert not re.search(r"@(?:AppStorage|SceneStorage)\b|\bCodable\b|\bEncodable\b", text), path
    sheet = code(sources[SHEET])
    stripped = sheet.replace("@ObservedObject private var drafts = CalendarDraftStore.shared", "")
    assert not re.search(FORBIDDEN_FOR_DEVICE_EVENTS, stripped), SHEET
    # Der einzige gesicherte Wert des Blatts ist, ob die Karte eingeklappt ist.
    assert re.findall(r"@AppStorage\(([^)]*)\)\s*private var (\w+)", sheet) == [('"calendar.cardCollapsed"', "collapsed")]
    assert "@SceneStorage" not in sheet
    row = block(sheet, "struct CalendarEventRow: View {")
    assert not re.search(r"\b(?:Button|NavigationLink|Menu|Link)\b|onTapGesture|contextMenu|swipeActions|draggable|textSelection", row)
    events = block(sheet, "@ViewBuilder private var deviceEvents: some View {")
    assert DEVICE_ROW in events
    assert len(re.findall(r"model\.device\.events", sheet)) == 2  # leer-Prüfung und Anzeige, sonst nirgends
    # Werte bleiben nicht codierbar; ein Entwurf entsteht nie aus einem Gerätetermin.
    values = code(sources[VALUES])
    declaration = re.search(r"public struct CalendarEvent\s*:\s*([^{]*)\{", values)[1]
    assert not re.search(r"\b(?:Codable|Encodable|Decodable)\b", declaration)
    draft = code(sources[DRAFT])
    assert not re.search(r"\w+\s*:\s*(?:\[\s*)?CalendarEvent\b(?!\?\s*\{)", draft), "Kein Entwurf aus einem Gerätetermin"
    assert len(re.findall(r"\bCalendarEvent\b", draft)) == 2  # Rückgabetyp und Aufbau in `calendarEvent`
    store = code(sources[STORE])
    assert not re.search(r"\b(?:CalendarEvent|CalendarAgenda|CalendarReader|EventKit\w*)\b", store), STORE
    form = code(sources[FORM])
    assert not re.search(r"\b(?:CalendarEvent|CalendarAgenda|CalendarReader|CalendarSheetModel)\b", form), FORM


DEVICE_ROW = "ForEach(model.device.events) { event in CalendarRecordRow(record: record(event)) { CalendarEventRow(event: event) } }"
CONTINUE = "Button { onContinue(choice.permissions) } label: {"
HANDOVER = "CalendarTakeoverPage(request: request) { permissions in recording?.start(request.event, permissions) }"
CORE = "VoiceCore/Sources/VoiceCore/CalendarTakeover.swift"
CALENDAR_ITEM = "ToolbarItem(placement: .topBarTrailing) { CalendarButton(suggestions: liveMeeting.calendarSuggestions) { calendarRoute = .list } }"
# Der Tipp auf den Kalender-Knopf, Zeile für Zeile: eine Aktion, ein Leseversuch im Fenster des Vorschlags, dann das Blatt.
BUTTON_TAP = ["let action = CalendarSuggestionLoadAction()", "let now = Date()", "do {",
              "try suggestions.loadFromUserAction(action: action, reader: CalendarSheetModel.suggestionReader(),",
              "in: CalendarAgenda.suggestionWindow(around: now),",
              "drafts: CalendarDraftStore.shared.upcoming().compactMap(\\.calendarEvent), now: now)",
              "} catch {", "}", "open()"]
BUTTON_LABEL = r'\} label: \{\s*Image\(systemName: "calendar"\)\.frame\(minWidth: 44, minHeight: 44\)\.contentShape\(Rectangle\(\)\)\s*\}\s*\.accessibilityLabel\("Termine"\)'


def takeover_guard(sources):
    """Aufnahme aus einem Termin: Auswahl nur im Speicher, alles zunächst aus, ein einziger Weg hinaus."""
    sheet = code(sources[SHEET])
    # Die Auswahl entsteht nur durch den Tipp auf „Aufnehmen“ und wird sonst nur verworfen.
    assert "@State private var taking: CalendarTakeoverRequest?" in sheet
    assert sorted(re.findall(r"\btaking\s*=\s*([^=\s][^\n;}]*)", sheet)) == ["next ", "nil "]
    button = block(sheet, "private func recordButton(id: String, name: String, request: @escaping () -> CalendarTakeoverRequest?) -> CalendarRecordButton? {")
    assert "guard let recording, model.range == .upcoming else { return nil }" in button
    ordered(button, "CalendarRecordButton(id: id, name: name, blocked: recording.blocked) {", "if let next = request() { taking = next }")
    assert len(re.findall(r"\bCalendarTakeoverRequest\(", sheet)) == 2
    assert "CalendarTakeoverRequest(event: event, source: .device)" in sheet
    assert "draft.takeoverEvent().map { CalendarTakeoverRequest(event: $0, source: .draft) }" in sheet
    # Hinaus geht der Termin nur über die Seite, mit genau den dort erteilten Freigaben.
    assert HANDOVER in sheet
    assert len(re.findall(r"\brecording\?\.start\b|\brecording\.start\b|\.start\s*\(", sheet)) == 1
    assert len(re.findall(r"\bCalendarTakeoverPage\(", sheet)) == 1
    page = code(sources[PAGE])
    assert CONTINUE in page and len(re.findall(r"\bonContinue\s*\(", page)) == 1
    assert "_choice = State(initialValue: CalendarTakeoverChoice(event: request.event))" in page
    assert len(re.findall(r"\bCalendarTakeoverChoice\(", page)) == 1
    assert len(re.findall(r"\.permissions\b", page)) == 1 and "CalendarSharingPermissions(" not in page
    # Schalter rufen nur die Auswahl; die Weitergabe ans Sprachmodell hängt an der Übernahme.
    assert "Binding(get: { choice.takesOver(field) }, set: { choice.setTakeover(field, $0) })" in page
    assert "Binding(get: { choice.sharesWithModel(field) }, set: { choice.setModel(field, $0) })" in page
    toggle = block(page, "private func modelToggle(_ field: Field) -> some View {")
    assert ".disabled(!choice.canShareWithModel(field))" in toggle
    assert re.findall(r"\bchoice\.(\w+)", page).count("takeOverAll") == 1
    button = block(page, "struct CalendarRecordButton: View {")
    assert ".disabled(blocked)" in button
    # Die Auswahl selbst: beide Mengen leer, ans Modell nie mehr als übernommen.
    choice = code(sources[CHOICE])
    assert "public private(set) var conversation: Set<Field> = []" in choice and "public private(set) var model: Set<Field> = []" in choice
    start = block(choice, "public init(event: CalendarEvent) {")
    # Ein Entwurf ohne Beginn hat keine Zeit: Seine Platzhalter-Zeit steht nicht zur Wahl und geht nirgends hinaus (Logik: hasSchedule).
    assert "case .time: return event.hasSchedule" in start
    draft_event = block(choice, "public func takeoverEvent(now: Date = Date()) -> CalendarEvent? {")
    ordered(draft_event, "if let event = calendarEvent { return event }", "start: now,", "hasSchedule: false)")
    assert len(re.findall(r"\bCalendarEvent\s*\(", choice)) == 1
    assert 'return event.hasSchedule ? CalendarText.time(start: event.start, end: event.end, allDay: event.isAllDay) : "ohne Zeit"' in code(sources[PAGE])
    values = code(sources[VALUES])
    assert "start: allowed.time && hasSchedule ? start : nil, end: allowed.time && hasSchedule ? end : nil," in values
    assert "time: event.hasSchedule && event.start.timeIntervalSinceReferenceDate.isFinite" in code(sources[CORE])
    assert not re.search(r"\b(?:conversation|model)\b", start)
    assert "if on { conversation.insert(field) } else { conversation.remove(field); model.remove(field) }" in choice
    assert "if on, conversation.contains(field) { model.insert(field) } else { model.remove(field) }" in choice
    assert "public mutating func takeOverAll() { conversation = Set(offered) }" in choice
    assert "model: Self.fields(model.intersection(conversation))" in choice
    # Während der Aufnahme beginnt die Auswahl mit dem, was gilt; ans Modell auch dann nie mehr als übernommen.
    running = block(choice, "public init(available: CalendarFieldPermissions, permissions: CalendarSharingPermissions) {")
    assert [line.strip() for line in running.strip().split("\n")] == [
        "offered = Field.allCases.filter { Self.has($0, in: available) }",
        "conversation = Set(offered.filter { Self.has($0, in: permissions.conversation) })",
        "model = conversation.intersection(offered.filter { Self.has($0, in: permissions.model) })"], running
    assert len(re.findall(r"\bmodel\.(?:insert|formUnion|update)\b|\bmodel\s*=[^=]", choice)) == 2  # der eine Schalter, der Aufbau oben
    # „Gespräche“ reicht beides erst nach dem Schließen des Blatts weiter und behält nichts.
    library = code(sources[LIBRARY])
    assert "@State private var calendarStart: CalendarStart?" in library
    assert ".sheet(item: $calendarRoute, onDismiss: startFromCalendar) { route in CalendarSheetHost(route: route, recording: calendarRecording) }" in library
    recording = block(library, "private var calendarRecording: CalendarRecording {")
    assert "CalendarRecording(blocked: calendarBlocked, suggestions: liveMeeting.calendarSuggestions) { event, permissions in" in recording
    assert "private var calendarBlocked: Bool { liveMeeting.showsAsRunning || LiveMeetingModel.activeId != nil }" in library
    ordered(recording, "calendarStart = CalendarStart(event: event, permissions: permissions)", "calendarRoute = nil")
    assert "presentCalendarMeeting" not in recording
    begin = block(library, "private func startFromCalendar() {")
    ordered(begin, "guard let start = calendarStart else { return }", "calendarStart = nil",
            "liveMeeting.presentCalendarMeeting(start.event, permissions: start.permissions)")
    assert len(re.findall(r"\bcalendarStart\s*=[^=]", library)) == 3  # aus dem Blatt, aus dem Vorschlag, geleert
    suggested = block(library, "private func suggestionSheet(_ request: CalendarTakeoverRequest) -> some View {")
    ordered(suggested, "CalendarSuggestionSheet(request: request) { permissions in",
            "calendarStart = CalendarStart(event: request.event, permissions: permissions)", "calendarSuggested = nil")
    assert ".sheet(item: $calendarSuggested, onDismiss: startFromCalendar) { request in suggestionSheet(request) }" in library
    declaration = re.search(r"struct CalendarStart\s*(:[^{]*)?\{", library)
    assert declaration and not declaration[1], "CalendarStart bleibt ein reiner Speicherwert"
    calls = [path for path, source in sources.items() for _ in re.findall(r"(?<!func )\bpresentCalendarMeeting\b", code(source))]
    assert calls == [LIBRARY], calls


def suggestion_guard(sources):
    """Vorschlag in der Kapsel: ein Ladeversuch je Tipp auf den Kalender-Knopf, sonst nur Speicherabfragen."""
    library = code(sources[LIBRARY])
    sheet = code(sources[SHEET])
    # Aktion und Lesen stehen unmittelbar im Tipp auf den Kalender-Knopf (Vertrag der Logik: kein Helfer, kein Blatt).
    button = block(sheet, "struct CalendarButton: View {")
    tap = block(button, "Button {")
    assert [line.strip() for line in tap.strip().split("\n") if line.strip()] == BUTTON_TAP, tap
    # Das Etikett ist das Bild mit eigenem 44-pt-Rahmen; mit Titel und Symbol maß der Knopf am Mac nur 41 × 36 pt.
    assert re.match(BUTTON_LABEL, button.split(tap, 1)[1]), button.split(tap, 1)[1][:200]
    assert not re.search(r"\bLabel\(", button) and "labelStyle" not in button and "systemImage" not in button
    for name, pattern, where in (
        ("Aktion", r"\bCalendarSuggestionLoadAction\b", {SHEET: 1, CORE: 2}),
        ("Laden", r"\bloadFromUserAction\b", {SHEET: 1, CORE: 1}),
        ("Leser", r"\bsuggestionReader\b", {SHEET: 1, MODEL: 1}),
        ("Fenster", r"\bsuggestionWindow\b", {SHEET: 1, AGENDA: 1}),
        ("Entwürfe", r"\.upcoming\(\)|\bfunc upcoming\b", {SHEET: 1, STORE: 1}),
        ("Knopf", r"\bCalendarButton\b", {SHEET: 1, LIBRARY: 1}),
    ):
        found = {path: len(re.findall(pattern, code(source))) for path, source in sources.items()}
        assert {path: count for path, count in found.items() if count} == where, (name, found)
    # Der Leser entsteht nur für diesen einen Versuch; gefragt wird dabei nie, und nichts davon bleibt stehen.
    assert not re.search(r"request|allow|\bTask\b|\bawait\b|@State|@StateObject|static", button)
    readers = {path: len(re.findall(r"\bCalendarReader\s*\(", code(source))) for path, source in sources.items()}
    assert {path: count for path, count in readers.items() if count} == {MODEL: 1, AGENDA: 1}, readers
    assert "let suggestions: CalendarCurrentSuggestions" in button and "let open: () -> Void" in button
    assert CALENDAR_ITEM in library
    assert "calendarLoad" not in library and "openCalendar" not in library
    # Das Blatt lädt den Vorschlag nicht; ändert sich der Kalender, macht es ihn nur ungültig.
    view = sheet.split("struct CalendarSheet: View {", 1)[1]
    assert re.findall(r"\bsuggestions\b[^\n]*", view) == ["suggestions.invalidate() }"], re.findall(r"\bsuggestions\b[^\n]*", view)
    assert re.findall(r"\bsuggestions\b[^\n]*", code(sources[PAGE])) == ["suggestions: CalendarCurrentSuggestions"]
    assert len(re.findall(r"\bcalendarSuggestions\b", library)) == 3  # Knopf, Blatt (nur ungültig machen), Zeile über der Kapsel
    # Die Zeile über der Kapsel fragt nur den Speicher: kein Reader, kein Laden, keine Abfrage, kein Sichern.
    bar = code(sources[BAR])
    assert not re.search(r"\b(?:CalendarReader|CalendarAgenda|CalendarSheetModel|EventKit\w*|CalendarSuggestionLoad\w*|loadSuggestions|"
                         r"loadFromUserAction|requestAccess\w*|allowFromUserAction)\b", bar)
    assert not re.search(r"\.(?:task|onAppear|onChange)\b", bar)
    assert re.findall(r"\bcache\.(\w+)", bar) == ["suggestions", "invalidate"], re.findall(r"\bcache\.(\w+)", bar)
    assert "blocked() ? nil : cache.suggestions(at: now).first" in bar
    hooks = re.findall(r"\.onReceive\(NotificationCenter\.default\.publisher\(for: ([\w.]+)\)\) \{ _ in\s*([^}]*)\}", bar)
    assert hooks == [("UIApplication.didBecomeActiveNotification", "if request.source == .device { dismiss() ")], hooks
    # Ein Tipp auf den Vorschlag öffnet nur die Auswahl.
    bars = [path for path, source in sources.items() for _ in re.findall(r"\bCalendarSuggestionBar\s*\(", code(source))]
    assert bars == [LIBRARY], bars
    capsule = block(library, "private var suggestionBar: AnyView {")
    tap = block(capsule, "blocked: { LiveMeetingModel.activeId != nil }) { event in")
    assert tap.split("=")[0].strip() == "calendarSuggested" and "present" not in capsule and "calendarStart" not in capsule
    # Über der Kapsel und wie sie nur, solange keine Besprechung läuft.
    ordered(library, ".safeAreaInset(edge: .bottom, spacing: 0) { LiveMeetingCapsuleSlot(capsule: suggestionBar) }",
            ".safeAreaInset(edge: .bottom, spacing: 0) { LiveMeetingCapsuleSlot(capsule: capsule) }")
    assert len(re.findall(r"\bsuggestionBar\b", library)) == 2


GRANTS_APPLY = "CalendarGrantsSheet(request: request) { permissions in try? await model.updateCalendarPermissions(permissions) }"
GRANTS_OPEN = "calendarGrants = CalendarGrantsRequest(available: takeover.available, permissions: takeover.permissions, shown: takeover.conversationFields)"
GRANTS_SENTENCES = ("Was du ausschaltest, wird aus dieser Besprechung entfernt.",
                    "Änderst du, was an das Sprachmodell geht, beginnt der Stand neu: Was mit den bisherigen Angaben entstanden ist, wird entfernt.",
                    "Was schon an das Sprachmodell gegangen ist, lässt sich nicht zurückholen.")


def grants_guard(sources, tests):
    """Freigaben während der Aufnahme: dieselben getrennten Schalter, geändert wird nur mit „Sichern“ über das Modell."""
    grants = code(sources[GRANTS])
    # Das Blatt liest keinen Kalender, kennt keinen Rohtermin und tut von selbst nichts.
    assert not re.search(r"\b(?:CalendarEvent|CalendarReader|CalendarAgenda|CalendarSheetModel|EventKit\w*|CalendarCurrentSuggestions|"
                         r"CalendarMeetingTakeover|LiveMeetingModel|updateCalendarPermissions|requestAccess\w*|allowFromUserAction)\b", grants)
    assert not re.search(r"\.(?:task|onAppear|onChange|onReceive)\b", grants)
    # Es beginnt mit dem, was gilt, und gibt nur die Auswahl weiter: einmal, nach einer Änderung, auf „Sichern“.
    assert "_choice = State(initialValue: CalendarTakeoverChoice(available: request.available, permissions: request.permissions))" in grants
    assert len(re.findall(r"\bCalendarTakeoverChoice\(", grants)) == 1 and "CalendarSharingPermissions(" not in grants
    assert "private var changed: Bool { choice.permissions != request.permissions }" in grants
    save = block(grants, "private func save() {")
    ordered(save, "guard !saving, changed else { return }", "saving = true", "let permissions = choice.permissions",
            "await apply(permissions)", "saving = false", "dismiss()")
    assert len(re.findall(r"\bapply\s*\(", grants)) == 1 and len(re.findall(r"(?<!func )\bsave\(\)", grants)) == 1
    assert 'Button("Sichern") { save() }.disabled(saving || !changed).accessibilityIdentifier("calendarGrantsSave")' in grants
    assert 'Button("Abbrechen") { dismiss() }.disabled(saving).accessibilityIdentifier("calendarGrantsCancel")' in grants
    assert ".interactiveDismissDisabled(saving)" in grants
    # Dieselben Schalter wie vor dem Start; die Weitergabe ans Sprachmodell hängt an der Übernahme.
    assert "Binding(get: { choice.takesOver(field) }, set: { choice.setTakeover(field, $0) })" in grants
    assert "Binding(get: { choice.sharesWithModel(field) }, set: { choice.setModel(field, $0) })" in grants
    assert ".disabled(!choice.canShareWithModel(field))" in block(grants, "private func modelToggle(_ field: Field) -> some View {")
    assert ".accessibilityIdentifier(CalendarTakeoverPage.takeIds[field] ?? \"\")" in grants
    assert ".accessibilityIdentifier(CalendarTakeoverPage.modelIds[field] ?? \"\")" in grants
    assert re.findall(r"\bchoice\.(\w+)", grants).count("takeOverAll") == 0
    # Gezeigt werden nur Werte, die schon in der Besprechung stehen.
    assert re.findall(r"\brequest\.(\w+)", grants) == ["available", "permissions", "permissions", "shown"], re.findall(r"\brequest\.(\w+)", grants)
    # Die Texte sagen, was die Logik tut: Ändert sich die Weitergabe ans Modell, beginnt ein beeinflusster Stand neu.
    for sentence in GRANTS_SENTENCES:
        assert sources[GRANTS].count(sentence) == 1, sentence
    for name in ("conversation", "model"):
        assert grants.count("Text(CalendarGrantsText." + name + ")") == 1, name
    update = block(code(sources[CORE]), "public func updatePermissions(_ permissions: CalendarSharingPermissions, in session: inout LiveMeetingSession) {")
    ordered(update, "if previousModelFields != modelFields, origin.modelInfluencedStand {",
            "session.live = LiveStandV2(transcript_version: session.live.transcript_version)", "install(in: &session)")
    # Ein Eingang: Menü der Live-Ansicht, nur bei einer Besprechung aus einem Termin und nur, solange sie läuft.
    live = code(sources[LIVE])
    assert "calendarChangeable: model.calendarTakeover != nil" in live
    menu = block(live, "if content.calendarChangeable {")
    assert 'Button("Angaben aus dem Termin", systemImage: "calendar", action: actions.openCalendarGrants)' in menu
    assert '.disabled(!content.running).accessibilityIdentifier("liveCalendarGrants")' in menu
    show = block(live, "private func showCalendarGrants() {")
    ordered(show, "guard let takeover = model.calendarTakeover else { return }", GRANTS_OPEN)
    assert len(re.findall(r"\bcalendarGrants\s*=[^=]", live)) == 1 and len(re.findall(r"(?<!func )\bshowCalendarGrants\(\)", live)) == 1
    assert "openCalendarGrants: { showCalendarGrants() })" in live
    assert ".sheet(item: $calendarGrants) { request in" in live and GRANTS_APPLY in live
    # Geändert wird nur dort; die Probe ändert allein ihren eigenen Zustand.
    calls = {path: len(re.findall(r"(?<!func )\bupdateCalendarPermissions\b", code(source))) for path, source in sources.items()}
    assert {path: count for path, count in calls.items() if count} == {LIVE: 1}, calls
    sheets = {path: len(re.findall(r"\bCalendarGrantsSheet\s*\(", code(source))) for path, source in sources.items()}
    assert {path: count for path, count in sheets.items() if count} == {LIVE: 1, LIVE_PROBE: 1}, sheets
    probe = sources[LIVE_PROBE]
    assert probe.startswith("#if DEBUG\n") and probe.rstrip().endswith("#endif")
    assert "CalendarGrantsSheet(request: request) { permissions in calendarPermissions = permissions }" in probe
    assert 'CalendarEvent(id: "TEST-termin", title: title,' in probe and 'location: "TEST-Raum 1"' in probe
    assert "--live-calendar-probe" in probe and sum("--live-calendar-probe" in source for source in sources.values()) == 1
    assert '"liveCalendarGrants"' in tests and '"--live-calendar-probe"' in tests


def draft_store_guard(source):
    """Entwürfe: geschützt schreiben, kein Backup, kein Abgleich, eine unlesbare Datei nie überschreiben."""
    text = code(source)
    write = block(text, "private func write(_ value: MeetingPlanDrafts) throws {")
    assert "values.isExcludedFromBackup = true" in write and "try folder.setResourceValues(values)" in write
    assert ".write(to: url, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])" in write
    ordered(write, "setResourceValues", ".write(to: url")
    assert len(re.findall(r"\.write\s*\(", text)) == 1
    change = block(text, "private func change(_ apply: (inout MeetingPlanDrafts) throws -> Bool) -> Bool {")
    # Gesperrt wird vor dem Schreiben geprüft; erst nach dem Schreiben gilt der neue Stand.
    ordered(change, "loadIfNeeded()", "guard !locked else { return false }", "try write(next)", "file = next")
    assert change.count("file = next") == 1
    load = block(text, "func loadIfNeeded() {")
    assert load.count("locked = true") == 2 and "try MeetingPlanDrafts.decode(Data(contentsOf: url))" in load
    # Die Sperre wird nur gesetzt, nie aufgehoben: Deklaration und die zwei Lesefehler, sonst keine Zuweisung.
    assert re.findall(r"\blocked\s*=\s*(\w+)", text) == ["false", "true", "true"]
    # Vier Nennungen insgesamt: Deklaration, zwei Lesefehler und die Prüfung vor dem Schreiben (kein toggle, kein Umweg).
    assert "private var locked = false" in text and len(re.findall(r"\blocked\b", text)) == 4
    assert re.findall(r"\bloaded\s*=\s*(\w+)", text) == ["false", "true"]
    # Jeder Fehlweg meldet „nicht gesichert“: abgelehnte Änderung, volle Liste, Schreibfehler.
    flat = " ".join(change.split())
    assert "guard try apply(&next) else { return false } try write(next) }" in flat
    assert re.search(r'\} catch MeetingPlanDrafts\.Failure\.full \{ problem = "[^"]+" return false \}', flat)
    assert re.search(r'\} catch \{ problem = "Der Entwurf ließ sich nicht sichern\." return false \} file = next problem = nil return true$', flat)
    assert change.count("return true") == 1 and change.count("catch") == 2
    assert not re.search(r"\b(?:URLSession|URLRequest|LibrarySync|AblageSync|WCSession|CloudKit|NSUbiquitous\w*|UserDefaults)\b", text)
    assert 'appendingPathComponent("Termine", isDirectory: true).appendingPathComponent("entwuerfe.json")' in text


def probe_guard(sources):
    """Die Probe steht nur im DEBUG-Bau und kennt nur erfundene Daten."""
    probe = sources[PROBE]
    assert probe.startswith("#if DEBUG\n") and probe.rstrip().endswith("#endif")
    assert probe.count("#if ") == 1 and probe.count("#endif") == 1
    assert "import EventKit" not in probe and "EKEventStore" not in probe
    titles = re.findall(r'\btitle: "([^"]*)"', probe)
    assert len(titles) >= 8 and all(not title or title.startswith("TEST ") for title in titles), titles
    names = re.findall(r'\bname: "([^"]*)"', probe) + re.findall(r'participantNames: \[([^\]]*)\]', probe)
    assert names and all("Testperson" in name for name in names), names
    places = re.findall(r'\b(?:place|location): "([^"]*)"', probe)
    assert places and all(place.startswith("TEST-") for place in places), places
    used = 0
    for path, source in sources.items():
        if path == PROBE:
            continue
        debug = 0
        for line in source.splitlines():
            stripped = line.strip()
            if stripped.startswith("#if"):
                debug += 1 if (debug or stripped == "#if DEBUG") else 0
                assert debug or "CalendarProbe" not in line, path
            elif stripped.startswith("#endif"):
                debug = max(0, debug - 1)
            elif stripped.startswith("#else") and debug == 1:
                debug = 0
            elif "CalendarProbe" in code(line):
                assert debug, (path, line)
                used += 1
            assert "--calendar-probe" not in line, path
    assert used == 2, used  # Entwurfsdatei und Kalender, sonst nirgends


IDENTIFIER = r'"((?:calendar[A-Z]\w+)|conversationsCalendar|planMeeting|ablageMenuItem)"'
# Kennungen, über die die UI-Tests das Blatt bedienen; fehlt eine im Test, ist ein Weg ungeprüft.
REQUIRED_IN_UI_TESTS = {"conversationsCalendar", "planMeeting", "ablageMenuItem", "calendarAllow", "calendarNotNow", "calendarShowCard",
                        "calendarOpenSettings", "calendarEventRow", "calendarDraftRow", "calendarPlan", "calendarDone", "calendarRange",
                        "calendarDraftTitle", "calendarDraftSave", "calendarDraftCancel", "calendarDraftDelete",
                        "calendarDraftDeleteConfirm", "calendarDraftAddPerson", "calendarDraftAddPoint",
                        "calendarDraftPersonName", "calendarDraftPointTitle", "calendarRequestFailed",
                        "calendarRecordEvent", "calendarRecordDraft", "calendarRecordingBlocked", "calendarTakeoverEvent",
                        "calendarTakeTitle", "calendarTakeTime", "calendarTakeLocation", "calendarTakeParticipants", "calendarTakeAgenda",
                        "calendarModelTitle", "calendarModelTime", "calendarModelLocation", "calendarModelParticipants",
                        "calendarModelAgenda", "calendarTakeAll", "calendarTakeoverContinue",
                        "calendarSuggestion", "calendarSuggestionDismiss", "calendarSuggestionCancel",
                        "calendarGrants", "calendarGrantsSave", "calendarGrantsCancel"}


def identifier_guard(sources, tests):
    declared = set()
    for path, source in sources.items():
        declared |= set(re.findall(r"\.accessibilityIdentifier\(" + IDENTIFIER + r"\)", source))
        declared |= set(re.findall(r"\bid: " + IDENTIFIER, source))
        declared |= set(re.findall(r"\.\w+: " + IDENTIFIER, source))
    used = set(re.findall(IDENTIFIER, tests))
    assert used <= declared, sorted(used - declared)
    assert REQUIRED_IN_UI_TESTS <= used, sorted(REQUIRED_IN_UI_TESTS - used)
    for name in declared:
        assert sum(source.count('"' + name + '"') for source in sources.values()) >= 1
    # Jeder Kalender-Test läuft mit der Probe, nie gegen den echten Kalender des Simulators.
    for name, body in re.findall(r"\n    func (testCalendar\w+)\(\) throws \{(.*?)\n    \}\n", tests, re.S):
        assert '"--calendar-probe"' in body, name
    assert len(re.findall(r"\n    func testCalendar\w+\(\)", tests)) >= 8


PROMISES = ("Einladungen versendet", "Einladung versendet", "Besprechungsplanung", "sobald dieses iPhone mit dem PC", "abgeglichen",
            "synchronisiert", "an den PC", "Kalender eingetragen wird", "wird in den Kalender")
HONEST = "Es wird keine Einladung verschickt und nichts in den Kalender eingetragen."
KEPT_HINT = ("Die ausgewählten Angaben werden in diese Besprechung übernommen und bleiben im lokalen Archiv.",
             "Ungeprüfter, durch Kalenderkontext beeinflusster KI-Stand wird beim Archivieren entfernt.",
             "Danach gelten die bestätigten Angaben wie selbst eingegebene Inhalte – auch beim Export und bei einer von dir ausgelösten Weitergabe über die dafür freigegebenen Wege.",
             "Der ursprüngliche Termin und seine Kalenderkennung werden nicht übernommen.",
             "Die Freigabe für die KI während der Aufnahme wählst du getrennt.")
ARCHIVE_FLAG = "CalendarMeetingTakeover.archiveKeepsConfirmedTakeover"
# Hinweis bei der heutigen Grenze (false); steht wortgleich in docs/1138-termin-uebernahme.md.
REMOVED_HINT = ("Was du einschaltest, steht während der Aufnahme auf diesem iPhone bereit. "
                "Nach dem Ende bleiben Ton, Transkript und deine Notizen; die Angaben aus dem Termin werden wieder entfernt.")
TAKEOVER_SENTENCES = ("Alles ist zunächst aus.", "die Angaben aus dem Termin werden wieder entfernt.",
                      " ".join(KEPT_HINT),
                      "Sie gehen an das Sprachmodell erst, wenn du im nächsten Schritt auch der KI-Auswertung zustimmst.",
                      "Ein Stand, der mit diesen Angaben entsteht, wird nach dem Ende nicht aufbewahrt.",
                      "Die Aufnahme startet erst, wenn alle Anwesenden zugestimmt haben.",
                      "Es läuft schon eine Aufnahme.")


def text_guard(sources):
    """Die Oberfläche verspricht nichts, was dieses Paket nicht kann, und sagt, wo die Daten bleiben."""
    for path in (SHEET, FORM, STORE, MODEL, PAGE):
        strings = " ".join(re.findall(r'"((?:\\.|[^"\\])*)"', sources[path]))
        for promise in PROMISES:
            assert promise not in strings, (path, promise)
    # Die Seite sagt, dass alles aus ist, was nach dem Ende bleibt und dass erst die Einwilligung die Aufnahme startet.
    page = sources[PAGE]
    for sentence in TAKEOVER_SENTENCES:
        assert page.count(sentence) == 1, sentence
    for name in ("conversation", "model", "consent"):
        assert page.count("Text(CalendarTakeoverText." + name + ")") == 1, name
    assert sources[SHEET].count("Text(CalendarTakeoverText.blocked)") == 1
    # Ob Übernommenes nach dem Ende bleibt, entscheidet allein die Konstante der Logik (Patricks Entscheidung offen). Die
    # Oberfläche liest sie an genau einer Stelle; beide Sätze liegen bereit, gezeigt wird der zur Logik passende.
    assert "static let keepsTakeover = " + ARCHIVE_FLAG + "\n" in page
    assert 'static let conversation = "Alles ist zunächst aus. " + (keepsTakeover ? kept : removed)' in page
    assert len(re.findall(r"\bkeepsTakeover\b", code(page))) == 2
    readers = {path: len(re.findall(r"\barchiveKeepsConfirmedTakeover\b", code(source))) for path, source in sources.items()}
    assert {path: count for path, count in readers.items() if count} == {CORE: 2, PAGE: 1}, readers
    assert not re.search(r"\bcalendarArchiveProjection\b|\bwithoutCalendarForArchive\b", code(page))
    # Ein Stand, den Kalenderangaben beeinflusst haben, kommt bei beiden Grenzen nicht ins Archiv: Der Satz steht immer da.
    assert '"Nur Angaben, die du oben übernimmst. ' + TAKEOVER_SENTENCES[3] + ' " + standRemoved' in page
    content = block(code(sources[CORE]), "private func calendarArchiveContent() -> Self {")
    ordered(content, "if origin.modelInfluencedStand {", "result.live = LiveStandV2(transcript_version: live.transcript_version)")
    # Der Hinweis für das Aufbewahren steht wörtlich so in der Logik-Doku.
    binding = " ".join(read("docs/1138-termin-uebernahme.md").split())
    assert all(part in binding for part in KEPT_HINT), "Hinweis weicht von der Logik-Doku ab"
    assert REMOVED_HINT in binding and page.count('static let removed = "' + REMOVED_HINT + '"') == 1, "Hinweis bei false weicht von der Logik-Doku ab"
    assert "Entwürfe bleiben auf diesem iPhone. " + HONEST in sources[SHEET]
    assert "Der Entwurf bleibt auf diesem iPhone. " + HONEST in sources[FORM]
    # Der Titel des Formulars passt zwischen „Abbrechen“ und „Sichern“: höchstens 13 Zeichen (wie „Termin planen“).
    titles = re.findall(r'\.navigationTitle\(isNew \? "([^"]*)" : "([^"]*)"\)', sources[FORM])
    assert len(titles) == 1 and all(0 < len(title) <= 13 for title in titles[0]), titles
    # Dasselbe gilt für das Blatt „Angaben aus dem Termin“ (am Mac zu „Angaben aus d…“ gekürzt, Bilder 06.12.2026).
    titles = re.findall(r'\.navigationTitle\("([^"]*)"\)', sources[GRANTS])
    assert len(titles) == 1 and 0 < len(titles[0]) <= 13, titles
    # „Aufnehmen“ bleibt ein Wort in einer Zeile, und bei großer Schrift steht es im Vorschlag in eigener Zeile.
    record = block(sources[PAGE], "struct CalendarRecordButton: View {")
    assert 'Text("Aufnehmen").lineLimit(1).minimumScaleFactor(typeSize.isAccessibilitySize ? 0.7 : 1)' in record
    assert ".fixedSize(horizontal: !typeSize.isAccessibilitySize, vertical: false)" in record and not re.search(r"\bLabel\(", record)
    bar = sources[BAR]
    ordered(bar, "if typeSize.isAccessibilitySize {", "Text(status).font(.caption)", 'Text("Aufnehmen").font(.caption.weight(.semibold))',
            "} else {", 'Text(status + " · Aufnehmen")')
    ask = block(sources[SHEET], "@ViewBuilder private var askCard: some View {")
    assert "Local Voice liest sie nur. Ohne deine gesonderte Freigabe geht nichts davon an ein Sprachmodell oder ein anderes Gerät." in ask
    assert 'allowButton("Kalender erlauben")' in ask and 'Button("Nicht jetzt") { collapsed = true }' in ask
    denied = block(sources[SHEET], "@ViewBuilder private var deniedCard: some View {")
    # Abgelehnt führt in die Einstellungen, nie in eine zweite Abfrage.
    assert "UIApplication.openSettingsURLString" in denied and "allowButton" not in denied
    content = block(sources[SHEET], "@ViewBuilder private var deviceContent: some View {")
    for state in ("fullAccess", "notDetermined", "writeOnly", "denied", "restricted", "unknown"):
        assert content.count("case ." + state + ":") == 1, state
    assert "default:" not in content


def uid(name):
    return hashlib.sha1(name.encode()).hexdigest()[:24].upper()


def membership_guard(objects):
    for target in ("VoicePhone", "VoiceWatch", "VoiceShare"):
        phase = objects[uid(target + "sources")]
        paths = [objects[objects[item]["fileRef"]]["path"] for item in phase["files"]]
        for path in NEW_SOURCES:
            assert paths.count(path) == (1 if target == "VoicePhone" else 0), (target, path)


class CalendarViewContracts(unittest.TestCase):
    def setUp(self):
        self.sources = app_sources()
        self.assertGreater(len(self.sources), 150, "Zu wenige Quelldateien geprüft")
        for path in NEW_SOURCES + (ADAPTER, VALUES):
            self.assertIn(path, self.sources)

    def broken(self, path, old, new, count=1):
        source = self.sources[path]
        self.assertEqual(source.count(old), count, (path, old))
        return {**self.sources, path: source.replace(old, new)}

    def test_only_the_allow_button_asks_for_calendar_access(self):
        request_guard(self.sources)
        probes = {
            "Abfrage beim Erscheinen": self.broken(SHEET, "            drafts.loadIfNeeded()\n            model.reload()\n",
                                                   "            drafts.loadIfNeeded()\n            model.reload()\n            await model.allowFromUserAction()\n"),
            "Abfrage beim Zurückkehren": self.broken(SHEET, "for: UIApplication.didBecomeActiveNotification)) { _ in refresh(calendarChanged: false) }",
                                                     "for: UIApplication.didBecomeActiveNotification)) { _ in Task { await model.allowFromUserAction() } }"),
            "Abfrage beim Verwerfen der Auswahl": self.broken(SHEET, "        if calendarChanged || model.device.access != .fullAccess { taking = nil }\n",
                                                              "        if calendarChanged || model.device.access != .fullAccess { taking = nil }\n        Task { await model.allowFromUserAction() }\n"),
            "Neuladen ohne Lesen": self.broken(SHEET, "        model.reload()\n        if calendarChanged {", "        if calendarChanged {"),
            "Auswahl bleibt nach Kalenderänderung": self.broken(SHEET, "if calendarChanged || model.device.access != .fullAccess { taking = nil }",
                                                                 "if model.device.access != .fullAccess { taking = nil }"),
            "Seite lädt beim Erscheinen": self.broken(PAGE, "        .accessibilityIdentifier(\"calendarTakeover\")\n",
                                                      "        .accessibilityIdentifier(\"calendarTakeover\")\n        .onAppear { choice.takeOverAll() }\n"),
            "Abfrage beim Neuladen": self.broken(MODEL, "        device = agenda.snapshot(range)\n",
                                                 "        device = agenda.snapshot(range)\n        Task { _ = await agenda.requestAccessFromUserAction() }\n"),
            "Abfrage beim Anlegen": self.broken(MODEL, "        device = CalendarAgendaSnapshot(access: agenda.access)\n",
                                                "        device = CalendarAgendaSnapshot(access: agenda.access)\n        Task { await allowFromUserAction() }\n"),
            "Abfrage im Blick": self.broken(AGENDA, "            let events = try reader.events(in: window)\n",
                                            "            Task { try await reader.requestAccessFromUserAction() }\n            let events = try reader.events(in: window)\n"),
            "Abfrage aus den Gesprächen": self.broken("iPhone/MeetingLibrary.swift", "{ calendarRoute = .list } }",
                                                      "{ calendarRoute = .list; Task { try await EventKitCalendarStore().requestAccessFromUserAction() } } }"),
            "Abfrage beim Wechsel des Zeitraums": self.broken(SHEET, "    // MARK: Zeitraum\n",
                                                              "    func changed() { Task { await model.allowFromUserAction() } }\n    // MARK: Zeitraum\n"),
            "Abfrage ohne Empfänger aus einer Hilfsfunktion": self.broken(MODEL, "    /// Liest nur. Ohne vollen Zugriff",
                                                                          "    func loadAutomatically() async { await allowFromUserAction() }\n    /// Liest nur. Ohne vollen Zugriff"),
            "Abfrage als weitergereichte Funktion": self.broken(SHEET, "    // MARK: Zeitraum\n", "    var later: () async -> Void { model.allowFromUserAction }\n    // MARK: Zeitraum\n"),
            "Zweiter Eingang im Blick": self.broken(AGENDA, "    public var access: CalendarAccessState { reader.access }\n",
                                                    "    public var access: CalendarAccessState { reader.access }\n    public func ask() async { _ = await requestAccessFromUserAction() }\n"),
            "Abfrage unter anderem Namen deklariert": self.broken(STORE, "    private var loaded = false\n",
                                                                  "    private var loaded = false\n    func allowFromUserAction() async {}\n"),
            "onAppear im Blatt": self.broken(SHEET, "        .task {\n            drafts.loadIfNeeded()", "        .onAppear { model.reload() }\n        .task {\n            drafts.loadIfNeeded()"),
        }
        for what, changed in probes.items():
            with self.subTest(counterprobe=what), self.assertRaises(AssertionError):
                request_guard(changed)

    def test_eventkit_stays_in_the_adapter_and_the_store_lives_with_the_sheet(self):
        eventkit_guard(self.sources)
        probes = {
            "EventKit im Blatt": self.broken(SHEET, "import SwiftUI\n", "import SwiftUI\nimport EventKit\n"),
            "Store im Modell": self.broken(MODEL, "    private let agenda: CalendarAgenda\n", "    private let agenda: CalendarAgenda\n    private let raw = EKEventStore()\n"),
            "Store beim App-Start": self.broken("Shared/VoiceApp.swift", "enum VoicePalette {", "let calendarAtStart = EventKitCalendarStore()\nenum VoicePalette {"),
            "Modell beim App-Start": self.broken("Shared/VoiceApp.swift", "enum VoicePalette {", "@MainActor let calendarModel = CalendarSheetModel.forSheet()\nenum VoicePalette {"),
            "Modell als gemeinsames Exemplar": self.broken(MODEL, "    static func forSheet() -> CalendarSheetModel {", "    static let shared = forSheet()\n    static func forSheet() -> CalendarSheetModel {"),
            "Leser als gemeinsames Exemplar": self.broken(MODEL, "    static func suggestionReader() -> CalendarReader { CalendarReader(store: store()) }",
                                                          "    static let reader = CalendarReader(store: store())\n    static func suggestionReader() -> CalendarReader { reader }"),
            "Zweiter Store im Modell": self.broken(MODEL, "    static func suggestionReader() -> CalendarReader { CalendarReader(store: store()) }",
                                                   "    static func suggestionReader() -> CalendarReader { CalendarReader(store: EventKitCalendarStore()) }"),
            "Modell nicht am Blatt": self.broken(SHEET, "@StateObject private var model = CalendarSheetModel.forSheet()", "@ObservedObject private var model = CalendarSheetModel.forSheet()"),
            "Store in der Änderungsmeldung": self.broken(CHANGE, "    static let notification = Notification.Name.EKEventStoreChanged\n",
                                                         "    static let notification = Notification.Name.EKEventStoreChanged\n    static let store = EKEventStore()\n"),
        }
        for what, changed in probes.items():
            with self.subTest(counterprobe=what), self.assertRaises(AssertionError):
                eventkit_guard(changed)

    def test_device_events_are_only_shown(self):
        device_events_guard(self.sources)
        row = DEVICE_ROW
        probes = {
            "Termine sichern": self.broken(MODEL, "        device = agenda.snapshot(range)\n",
                                           "        device = agenda.snapshot(range)\n        UserDefaults.standard.set(device.events.map(\\.title), forKey: \"termine\")\n"),
            "Termine protokollieren": self.broken(MODEL, "        device = agenda.snapshot(range)\n", "        device = agenda.snapshot(range)\n        print(device)\n"),
            "Termine im Blick protokollieren": self.broken(AGENDA, "            let access = reader.access\n", "            let access = reader.access\n            NSLog(\"%@\", events.description)\n"),
            "Termin antippbar": self.broken(SHEET, row, "ForEach(model.device.events) { event in Button { editing = nil } label: { CalendarEventRow(event: event) } }"),
            "Termin teilen": self.broken(SHEET, "        .padding(.vertical, 2)\n        .accessibilityElement(children: .combine)\n",
                                         "        .padding(.vertical, 2)\n        .contextMenu { ShareLink(item: event.title) }\n        .accessibilityElement(children: .combine)\n"),
            "Termin als Entwurf übernehmen": self.broken(DRAFT, "    public var end: Date? {", "    public init(event: CalendarEvent) { self.init(title: event.title, start: event.start) }\n    public var end: Date? {"),
            "Termine codierbar": self.broken(VALUES, "public struct CalendarEvent: Equatable, Sendable, Identifiable {", "public struct CalendarEvent: Equatable, Sendable, Identifiable, Codable {"),
            "Zweiter gesicherter Wert": self.broken(SHEET, "    @State private var editing: CalendarDraftEdit?\n",
                                                    "    @State private var editing: CalendarDraftEdit?\n    @AppStorage(\"calendar.lastTitles\") private var titles = \"\"\n"),
            "Termine in der Entwurfsablage": self.broken(STORE, "    private var loaded = false\n", "    private var loaded = false\n    var remembered: [CalendarEvent] = []\n"),
            "Freigabe aus dem Blatt": self.broken(SHEET, row, "ForEach(model.device.events) { CalendarEventRow(event: $0).help($0.modelFields().title ?? \"\") }"),
            "Auswahl gesichert": self.broken(PAGE, "    @State private var choice: CalendarTakeoverChoice\n",
                                             "    @State private var choice: CalendarTakeoverChoice\n    @AppStorage(\"calendar.lastChoice\") private var last = \"\"\n"),
            "Auswahl protokolliert": self.broken(PAGE, "        let event = request.event\n        switch field {", "        let event = request.event\n        print(event)\n        switch field {"),
            "Auswahl codierbar": self.broken(CHOICE, "public struct CalendarTakeoverChoice: Equatable, Sendable {", "public struct CalendarTakeoverChoice: Equatable, Sendable, Codable {"),
        }
        for what, changed in probes.items():
            with self.subTest(counterprobe=what), self.assertRaises(AssertionError):
                device_events_guard(changed)

    def test_recording_from_an_appointment_starts_with_everything_off_and_has_one_way_out(self):
        takeover_guard(self.sources)
        probes = {
            "Auswahl ohne Tipp": self.broken(SHEET, "            model.reload()\n        }\n        // Zurück aus den Systemeinstellungen",
                                             "            model.reload()\n            taking = model.device.events.first.map { CalendarTakeoverRequest(event: $0, source: .device) }\n        }\n        // Zurück aus den Systemeinstellungen"),
            "Laufende Besprechung mit mehr ans Sprachmodell als übernommen": self.broken(CHOICE, "model = conversation.intersection(offered.filter { Self.has($0, in: permissions.model) })",
                                                                                              "model = Set(offered.filter { Self.has($0, in: permissions.model) })"),
            "Aufnehmen auch bei Vergangenem": self.broken(SHEET, "guard let recording, model.range == .upcoming else { return nil }", "guard let recording else { return nil }"),
            "Aufnehmen trotz laufender Aufnahme": self.broken(PAGE, "        .disabled(blocked)\n", ""),
            "Zweiter Weg hinaus": self.broken(SHEET, "            if let next = request() { taking = next }\n", "            if let next = request() { taking = next; recording.start(next.event, CalendarSharingPermissions()) }\n"),
            "Weitergabe ohne die Seite": self.broken(SHEET, HANDOVER, "CalendarTakeoverPage(request: request) { _ in }.onAppear { recording?.start(request.event, .init()) }"),
            "Freigaben nicht aus der Auswahl": self.broken(PAGE, CONTINUE, "Button { onContinue(CalendarSharingPermissions(conversation: .all, model: .all)) } label: {"),
            "Weitergabe beim Umschalten": self.broken(PAGE, "set: { choice.setTakeover(field, $0) })", "set: { choice.setTakeover(field, $0); onContinue(choice.permissions) })"),
            "Sprachmodell ohne Übernahme bedienbar": self.broken(PAGE, "            .disabled(!choice.canShareWithModel(field))\n", ""),
            "Entwurf ohne Beginn bietet Zeit an": self.broken(CHOICE, "            case .time: return event.hasSchedule\n", "            case .time: return true\n"),
            "Platzhalter-Zeit gilt als Termin": self.broken(CHOICE, "agenda: value.agendaText, hasSchedule: false)", "agenda: value.agendaText)"),
            "Logik bietet Platzhalter-Zeit an": self.broken(CORE, "time: event.hasSchedule && event.start", "time: event.start"),
            "Übernahme vorbelegt": self.broken(CHOICE, "    public private(set) var conversation: Set<Field> = []", "    public private(set) var conversation: Set<Field> = Set(Field.allCases)"),
            "Sprachmodell vorbelegt": self.broken(CHOICE, "    public func takesOver(_ field: Field) -> Bool {", "    public mutating func preset() { model = Set(offered) }\n    public func takesOver(_ field: Field) -> Bool {"),
            "Sprachmodell im Aufbau vorbelegt": self.broken(CHOICE, "        func filled(_ text: String?) -> Bool {", "        model = [.title]\n        func filled(_ text: String?) -> Bool {"),
            "Alle übernehmen gibt auch ans Sprachmodell": self.broken(CHOICE, "public mutating func takeOverAll() { conversation = Set(offered) }",
                                                                       "public mutating func takeOverAll() { conversation = Set(offered); model = Set(offered) }"),
            "Sprachmodell ohne Übernahme": self.broken(CHOICE, "if on, conversation.contains(field) { model.insert(field) }", "if on { model.insert(field) }"),
            "Weitergabe überlebt den Widerruf": self.broken(CHOICE, "conversation.remove(field); model.remove(field) }", "conversation.remove(field) }"),
            "Aufnahme vor dem Schließen des Blatts": self.broken(LIBRARY, "            calendarStart = CalendarStart(event: event, permissions: permissions)\n",
                                                                "            liveMeeting.presentCalendarMeeting(event, permissions: permissions)\n"),
            "Termin bleibt in „Gespräche“ stehen": self.broken(LIBRARY, "        calendarStart = nil\n        liveMeeting.presentCalendarMeeting", "        liveMeeting.presentCalendarMeeting"),
            "Termin gesichert": self.broken(LIBRARY, "struct CalendarStart {", "struct CalendarStart: Codable {"),
            "Aufnahme trotz laufender Besprechung": self.broken(LIBRARY, "CalendarRecording(blocked: calendarBlocked,", "CalendarRecording(blocked: false,"),
            "Vorschlag startet ohne Auswahl": self.broken(LIBRARY, "            calendarSuggested = nil\n        }\n    }\n",
                                                          "            calendarSuggested = nil\n        }.onAppear { liveMeeting.presentCalendarMeeting(request.event, permissions: .init()) }\n    }\n"),
            "Zweiter Aufrufer": self.broken("iPhone/ModelPanel.swift", "struct AblageMenuItem: View {",
                                           "@MainActor func calendarShortcut(_ event: CalendarEvent) { MeetingLibrary.shared.liveMeeting.presentCalendarMeeting(event, permissions: .init()) }\nstruct AblageMenuItem: View {"),
        }
        for what, changed in probes.items():
            with self.subTest(counterprobe=what), self.assertRaises(AssertionError):
                takeover_guard(changed)

    def test_capsule_suggestion_loads_once_per_calendar_tap_and_only_queries_memory(self):
        suggestion_guard(self.sources)
        probes = {
            "Laden im Blatt statt im Tipp": self.broken(SHEET, "            model.reload()\n        }\n        // Zurück aus den Systemeinstellungen",
                                                        "            model.reload()\n            try? recording?.suggestions.loadFromUserAction(action: CalendarSuggestionLoadAction(), reader: CalendarSheetModel.suggestionReader(), in: CalendarAgenda.suggestionWindow(around: Date()))\n        }\n        // Zurück aus den Systemeinstellungen"),
            "Aktion für „Termin planen“": self.broken(LIBRARY, "{ calendarRoute = .plan }", "{ _ = CalendarSuggestionLoadAction(); calendarRoute = .plan }"),
            "Laden im Helfer": self.broken(SHEET, "            do {\n                try suggestions.loadFromUserAction(", "            Task { @MainActor in\n                try suggestions.loadFromUserAction("),
            "Laden beim Zurückkehren": self.broken(SHEET, "        if calendarChanged { recording?.suggestions.invalidate() }\n",
                                                   "        if calendarChanged { recording?.suggestions.invalidate() }\n        _ = CalendarSheetModel.suggestionReader()\n"),
            "Blatt liest den Vorschlag": self.broken(SHEET, "        if calendarChanged { recording?.suggestions.invalidate() }\n",
                                                     "        if calendarChanged { recording?.suggestions.invalidate() }\n        taking = recording?.suggestions.suggestions().first.map { CalendarTakeoverRequest(event: $0, source: .device) }\n"),
            "Laden aus der Zeile": self.broken(BAR, "        blocked() ? nil : cache.suggestions(at: now).first\n",
                                               "        blocked() ? nil : cache.suggestions(at: now).first ?? CalendarSheetModel.forSheet().device.events.first\n"),
            "Zeile lädt beim Erscheinen": self.broken(BAR, "        .id(dismissed)\n", "        .id(dismissed)\n        .onAppear { dismissed += 1 }\n"),
            "Abfrage im Tipp": self.broken(SHEET, "            let now = Date()\n            do {", "            let now = Date()\n            Task { try await CalendarSheetModel.suggestionReader().requestAccessFromUserAction() }\n            do {"),
            "Größeres Fenster": self.broken(SHEET, "in: CalendarAgenda.suggestionWindow(around: now),", "in: DateInterval(start: .distantPast, end: .distantFuture),"),
            "Leser bleibt am Knopf stehen": self.broken(SHEET, "    let open: () -> Void\n\n    var body: some View {\n        // Der Tipp ist",
                                                        "    let open: () -> Void\n    @State private var reader = CalendarSheetModel.suggestionReader()\n\n    var body: some View {\n        // Der Tipp ist"),
            "Zweiter Kalender-Knopf": self.broken("iPhone/ModelPanel.swift", "struct AblageMenuItem: View {",
                                                  "@MainActor func extraButton() -> some View { CalendarButton(suggestions: CalendarCurrentSuggestions()) {} }\nstruct AblageMenuItem: View {"),
            "Vorschlag startet die Aufnahme": self.broken(LIBRARY, "            calendarSuggested = CalendarTakeoverRequest(event: event,",
                                                          "            liveMeeting.presentCalendarMeeting(event, permissions: .init()); calendarSuggested = CalendarTakeoverRequest(event: event,"),
            "Vorschlag auch während einer Besprechung": self.broken(LIBRARY, "{ LiveMeetingCapsuleSlot(capsule: suggestionBar) }", "{ suggestionBar }"),
            "Zweite Zeile": self.broken("iPhone/ModelPanel.swift", "struct AblageMenuItem: View {",
                                       "@MainActor func extraBar() -> some View { CalendarSuggestionBar(cache: MeetingLibrary.shared.liveMeeting.calendarSuggestions, blocked: { false }) { _ in } }\nstruct AblageMenuItem: View {"),
        }
        for what, changed in probes.items():
            with self.subTest(counterprobe=what), self.assertRaises(AssertionError):
                suggestion_guard(changed)

    def test_grants_change_during_the_meeting_only_on_save_and_only_through_the_model(self):
        tests = read(UITESTS)
        grants_guard(self.sources, tests)
        probes = {
            "Änderung schon beim Umschalten": self.broken(GRANTS, "set: { choice.setTakeover(field, $0) })", "set: { choice.setTakeover(field, $0); save() })"),
            "Sichern ohne Änderung": self.broken(GRANTS, "        guard !saving, changed else { return }\n", "        guard !saving else { return }\n"),
            "Sichern beim Erscheinen": self.broken(GRANTS, "        .interactiveDismissDisabled(saving)\n", "        .interactiveDismissDisabled(saving)\n        .onAppear { save() }\n"),
            "Blatt beginnt leer statt mit dem Geltenden": self.broken(GRANTS, "CalendarTakeoverChoice(available: request.available, permissions: request.permissions)",
                                                                   "CalendarTakeoverChoice(available: request.available, permissions: CalendarSharingPermissions())"),
            "Eigene Freigaben statt der Auswahl": self.broken(GRANTS, "        let permissions = choice.permissions\n",
                                                             "        let permissions = CalendarSharingPermissions(conversation: request.available, model: request.available)\n"),
            "Sprachmodell ohne Übernahme bedienbar": self.broken(GRANTS, "            .disabled(!choice.canShareWithModel(field))\n", ""),
            "Schließen während des Sicherns": self.broken(GRANTS, "        .interactiveDismissDisabled(saving)\n", ""),
            "Hinweis zum Stand fehlt": self.broken(GRANTS, " Was mit den bisherigen Angaben entstanden ist, wird entfernt.", "", 1),
            "Hinweis zum Zurückholen fehlt": self.broken(GRANTS, " Was schon an das Sprachmodell gegangen ist, lässt sich nicht zurückholen.", ""),
            "Logik lässt den Stand stehen": self.broken(CORE, "        if previousModelFields != modelFields, origin.modelInfluencedStand {", "        if false {"),
            "Menü auch ohne Termin": self.broken(LIVE, "calendarChangeable: model.calendarTakeover != nil", "calendarChangeable: true"),
            "Menü auch nach dem Ende": self.broken(LIVE, '                    .disabled(!content.running).accessibilityIdentifier("liveCalendarGrants")', '                    .accessibilityIdentifier("liveCalendarGrants")'),
            "Rohtermin im Blatt": self.broken(LIVE, GRANTS_OPEN, GRANTS_OPEN.replace("takeover.conversationFields", "takeover.modelFields")),
            "Änderung am Blatt vorbei": self.broken(LIVE, "        guard let takeover = model.calendarTakeover else { return }\n",
                                                    "        guard let takeover = model.calendarTakeover else { return }\n        Task { try? await model.updateCalendarPermissions(CalendarSharingPermissions()) }\n"),
            "Zweiter Eingang": self.broken("iPhone/ModelPanel.swift", "struct AblageMenuItem: View {",
                                          "@MainActor func widen(_ model: LiveMeetingModel) async { try? await model.updateCalendarPermissions(CalendarSharingPermissions()) }\nstruct AblageMenuItem: View {"),
            "Probe ändert die echte Besprechung": self.broken(LIVE_PROBE, "{ permissions in calendarPermissions = permissions }",
                                                             "{ permissions in try? await model.updateCalendarPermissions(permissions) }"),
        }
        for what, changed in probes.items():
            with self.subTest(counterprobe=what), self.assertRaises(AssertionError):
                grants_guard(changed, tests)
        with self.assertRaises(AssertionError):
            grants_guard(self.sources, tests.replace('"liveCalendarGrants"', '"liveSettings"'))

    def test_drafts_are_protected_local_and_never_overwrite_an_unreadable_file(self):
        source = self.sources[STORE]
        draft_store_guard(source)
        probes = [
            ("        values.isExcludedFromBackup = true\n", ""),
            ("[.atomic, .completeFileProtectionUntilFirstUserAuthentication]", "[.atomic]"),
            ("        guard !locked else { return false }\n", ""),
            ("            locked = true\n            problem = \"Die Entwürfe ließen sich nicht lesen. Die Datei bleibt unverändert.\"", "            problem = \"Die Entwürfe ließen sich nicht lesen. Die Datei bleibt unverändert.\""),
            ("            try write(next)\n", "            file = next\n            try write(next)\n"),
            ("        loadIfNeeded()\n        guard !locked else { return false }\n", "        loadIfNeeded()\n        locked = false\n        guard !locked else { return false }\n"),
            ("            problem = \"Der Entwurf ließ sich nicht sichern.\"\n            return false\n", "            problem = \"Der Entwurf ließ sich nicht sichern.\"\n"),
            ("Lösche zuerst einen alten Entwurf.\"\n            return false\n", "Lösche zuerst einen alten Entwurf.\"\n"),
            ("            guard try apply(&next) else { return false }\n", "            _ = try apply(&next)\n"),
            ("        loaded = true\n", "        loaded = true\n        defer { locked.toggle() }\n"),
            ("        file = next\n        problem = nil\n", "        file = next\n        problem = nil\n        LibrarySync.shared.push(next)\n"),
            ("        file = next\n        problem = nil\n", "        file = next\n        problem = nil\n        try? next.encoded().write(to: url.appendingPathExtension(\"kopie\"))\n"),
        ]
        for old, new in probes:
            self.assertEqual(source.count(old), 1, old)
            with self.subTest(counterprobe=old), self.assertRaises(AssertionError):
                draft_store_guard(source.replace(old, new))

    def test_probe_exists_only_in_debug_builds_with_synthetic_data(self):
        probe_guard(self.sources)
        probes = {
            "Probe im Auslieferungsbau": self.broken(PROBE, "#if DEBUG\nimport Foundation", "import Foundation"),
            "Probe ohne DEBUG im Modell": self.broken(MODEL, "        #if DEBUG\n        if let probe = CalendarProbe.store() { return probe }\n        #endif\n",
                                                      "        if let probe = CalendarProbe.store() { return probe }\n"),
            "Probe ohne DEBUG in der Ablage": self.broken(STORE, "        #if DEBUG\n        if let probe = CalendarProbe.draftFile() { return CalendarDraftStore(file: probe) }\n        #endif\n",
                                                          "        if let probe = CalendarProbe.draftFile() { return CalendarDraftStore(file: probe) }\n"),
            "Probe an dritter Stelle": self.broken(SHEET, "    // MARK: Zeitraum\n", "    #if DEBUG\n    var probing: Bool { CalendarProbe.active }\n    #endif\n    // MARK: Zeitraum\n"),
            "Echter Titel in der Probe": self.broken(PROBE, 'title: "TEST Klausurtag"', 'title: "Klausurtag"'),
            "Echter Name in der Probe": self.broken(PROBE, '.init(name: "Testperson A", role: "Organisation")', '.init(name: "Frau Keller", role: "Organisation")'),
            "Schalter außerhalb der Probe": self.broken(MODEL, "    static func forSheet() -> CalendarSheetModel {",
                                                        "    static var probing: Bool { ProcessInfo.processInfo.arguments.contains(\"--calendar-probe\") }\n    static func forSheet() -> CalendarSheetModel {"),
        }
        for what, changed in probes.items():
            with self.subTest(counterprobe=what), self.assertRaises(AssertionError):
                probe_guard(changed)

    def test_ui_tests_reach_every_control_through_the_probe(self):
        tests = read(UITESTS)
        identifier_guard(self.sources, tests)
        with self.assertRaises(AssertionError):
            identifier_guard(self.broken(SHEET, '.accessibilityIdentifier("calendarAllow")', '.accessibilityIdentifier("calendarGrant")'), tests)
        with self.assertRaises(AssertionError):
            identifier_guard(self.broken(FORM, '.accessibilityIdentifier("calendarDraftSave")', ""), tests)
        with self.assertRaises(AssertionError):
            identifier_guard(self.sources, tests.replace('app.buttons["calendarOpenSettings"]', 'app.buttons["Einstellungen öffnen"]'))
        with self.assertRaises(AssertionError):
            identifier_guard(self.sources, tests.replace('app.launchArguments = ["--calendar-probe", "--calendar-probe-decline",', 'app.launchArguments = ['))

    def test_texts_promise_nothing_this_package_cannot_do(self):
        text_guard(self.sources)
        probes = {
            "Titel zu lang für die Kopfleiste": self.broken(FORM, 'isNew ? "Termin planen" : "Entwurf"', 'isNew ? "Termin planen" : "Entwurf bearbeiten"'),
            "Titel der Angaben zu lang": self.broken(GRANTS, '.navigationTitle("Angaben")', '.navigationTitle("Angaben aus dem Termin")'),
            "Aufnehmen bricht um": self.broken(PAGE, 'Text("Aufnehmen").lineLimit(1).minimumScaleFactor(typeSize.isAccessibilitySize ? 0.7 : 1)', 'Text("Aufnehmen")'),
            "Aufnehmen fehlt bei großer Schrift": self.broken(BAR, 'Text("Aufnehmen").font(.caption.weight(.semibold)).foregroundStyle(VoicePalette.text).lineLimit(1)', ""),
            "Einladung versprochen": self.broken(FORM, "Der Entwurf bleibt auf diesem iPhone. " + HONEST, "Gespeichert als Entwurf. Einladungen versendet dein PC aus der Besprechungsplanung."),
            "Abgleich versprochen": self.broken(SHEET, "Entwürfe bleiben auf diesem iPhone. " + HONEST, "Termine erscheinen hier, sobald dieses iPhone mit dem PC verbunden ist."),
            "Zweite Abfrage nach Ablehnung": self.broken(SHEET, "        .frame(minHeight: 44).accessibilityIdentifier(\"calendarOpenSettings\")\n",
                                                         "        .frame(minHeight: 44).accessibilityIdentifier(\"calendarOpenSettings\")\n        allowButton(\"Noch einmal fragen\")\n"),
            "Zusage zur Weitergabe fehlt": self.broken(SHEET, " Ohne deine gesonderte Freigabe geht nichts davon an ein Sprachmodell oder ein anderes Gerät.\")\n                .font(.subheadline).accessibilityIdentifier(\"calendarAskText\")",
                                                       "\")\n                .font(.subheadline).accessibilityIdentifier(\"calendarAskText\")"),
            "Zustand fällt in einen Sammelfall": self.broken(SHEET, "        case .unknown:\n", "        default:\n"),
            "Hinweis zum Ende fehlt": self.broken(PAGE, " Nach dem Ende bleiben Ton, Transkript und deine Notizen; die Angaben aus dem Termin werden wieder entfernt.", ""),
            "Hinweis zum Stand fehlt": self.broken(PAGE, 'zustimmst. " + standRemoved', 'zustimmst."'),
            "Einwilligung nicht genannt": self.broken(PAGE, "            Text(CalendarTakeoverText.consent)\n", "            Text(\"\")\n"),
            "Versprechen auf der Seite": self.broken(PAGE, "Alles ist zunächst aus. \" +", "Alles ist zunächst aus und wird später mit dem PC abgeglichen. \" +"),
            "Eigener Schalter statt der Logik": self.broken(PAGE, "static let keepsTakeover = " + ARCHIVE_FLAG, "static let keepsTakeover = false"),
            "Logik lässt beeinflussten Stand stehen": self.broken(CORE, "        if origin.modelInfluencedStand {\n            result.live = LiveStandV2(", "        if false {\n            result.live = LiveStandV2("),
            "Hinweis verkürzt": self.broken(PAGE, " Der ursprüngliche Termin und seine Kalenderkennung werden nicht übernommen.", ""),
            "Archivgrenze an zweiter Stelle": self.broken(SHEET, "    // MARK: Zeitraum\n", "    var keeps: Bool { " + ARCHIVE_FLAG + " }\n    // MARK: Zeitraum\n"),
            "Text hängt nicht an der einen Stelle": self.broken(PAGE, "(keepsTakeover ? kept : removed)", "kept"),
            "Text sagt immer Entfernen": self.broken(PAGE, "(keepsTakeover ? kept : removed)", "removed"),
        }
        for what, changed in probes.items():
            with self.subTest(counterprobe=what), self.assertRaises(AssertionError):
                text_guard(changed)

    def test_new_sources_compile_only_into_the_phone_app(self):
        writes = {}

        def capture(path, data):
            writes[path.relative_to(ROOT).as_posix()] = data
            return len(data)
        with patch.object(pathlib.Path, "write_bytes", capture), patch.object(pathlib.Path, "mkdir"), \
                patch.object(pathlib.Path, "read_bytes", return_value=b""):
            objects = runpy.run_path(str(ROOT / "scripts/generate_project.py"))["objects"]
        membership_guard(objects)
        for path in NEW_SOURCES:
            broken = dict(objects)
            phase = uid("VoicePhone" + "sources")
            broken[phase] = dict(objects[phase], files=[item for item in objects[phase]["files"] if item != uid("VoicePhone" + path)])
            with self.subTest(counterprobe=path), self.assertRaises(AssertionError):
                membership_guard(broken)
        watch = uid("VoiceWatch" + "sources")
        leaked = dict(objects)
        leaked[watch] = dict(objects[watch], files=objects[watch]["files"] + [uid("VoicePhone" + SHEET)])
        with self.assertRaises(AssertionError):
            membership_guard(leaked)


if __name__ == "__main__":
    unittest.main()
