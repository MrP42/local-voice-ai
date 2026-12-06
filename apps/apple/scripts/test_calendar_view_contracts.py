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
CHOICE = "VoiceCore/Sources/VoiceCore/CalendarTakeoverChoice.swift"
LIBRARY = "iPhone/MeetingLibrary.swift"
AGENDA = "VoiceCore/Sources/VoiceCore/CalendarAgenda.swift"
DRAFT = "VoiceCore/Sources/VoiceCore/MeetingPlanDraft.swift"
VALUES = "VoiceCore/Sources/VoiceCore/CalendarEvent.swift"
UITESTS = "UITests/VoiceUITests.swift"
NEW_SOURCES = (CHANGE, STORE, MODEL, SHEET, FORM, PROBE, AGENDA, DRAFT, PAGE, CHOICE, BAR)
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
        "drafts.loadIfNeeded()", "model.reload()", "model.loadSuggestions(recording?.suggestions, drafts: timedDrafts)"]
    hooks = re.findall(r"\.onReceive\(NotificationCenter\.default\.publisher\(for: ([\w.]+)\)\) \{ _ in ([^}]*)\}", view)
    assert hooks == [("UIApplication.didBecomeActiveNotification", "refresh(calendarChanged: false) "),
                     ("CalendarChange.notification", "refresh(calendarChanged: true) ")], hooks
    # Neu lesen und eine veraltete Auswahl verwerfen; sonst nichts, vor allem keine Abfrage.
    refresh = block(view, "private func refresh(calendarChanged: Bool) {")
    assert [line.strip() for line in refresh.strip().split("\n")] == [
        "model.reload()", "if calendarChanged { recording?.suggestions?.cache.invalidate() }",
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
            factory = block(text, "static func forSheet() -> CalendarSheetModel {")
            assert created == 1 and "return CalendarSheetModel(store: EventKitCalendarStore())" in factory, path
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
    for path in (MODEL, AGENDA, PAGE, CHOICE, BAR):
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
    assert "CalendarTakeoverRequest(event: event, source: .device, timed: true)" in sheet
    assert "draft.takeoverEvent().map { CalendarTakeoverRequest(event: $0, source: .draft, timed: draft.start != nil) }" in sheet
    # Hinaus geht der Termin nur über die Seite, mit genau den dort erteilten Freigaben.
    assert HANDOVER in sheet
    assert len(re.findall(r"\brecording\?\.start\b|\brecording\.start\b|\.start\s*\(", sheet)) == 1
    assert len(re.findall(r"\bCalendarTakeoverPage\(", sheet)) == 1
    page = code(sources[PAGE])
    assert CONTINUE in page and len(re.findall(r"\bonContinue\s*\(", page)) == 1
    assert "_choice = State(initialValue: CalendarTakeoverChoice(event: request.event, timed: request.timed))" in page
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
    start = block(choice, "public init(event: CalendarEvent, timed: Bool = true) {")
    assert not re.search(r"\b(?:conversation|model)\b", start)
    assert "if on { conversation.insert(field) } else { conversation.remove(field); model.remove(field) }" in choice
    assert "if on, conversation.contains(field) { model.insert(field) } else { model.remove(field) }" in choice
    assert "public mutating func takeOverAll() { conversation = Set(offered) }" in choice
    assert "model: Self.fields(model.intersection(conversation))" in choice
    assert len(re.findall(r"\bmodel\.(?:insert|formUnion|update)\b|\bmodel\s*=[^=]", choice)) == 1  # nur der eine Schalter
    # „Gespräche“ reicht beides erst nach dem Schließen des Blatts weiter und behält nichts.
    library = code(sources[LIBRARY])
    assert "@State private var calendarStart: CalendarStart?" in library
    assert ".sheet(item: $calendarRoute, onDismiss: startFromCalendar) { route in CalendarSheetHost(route: route, recording: calendarRecording) }" in library
    recording = block(library, "private var calendarRecording: CalendarRecording {")
    assert "CalendarRecording(blocked: calendarBlocked, suggestions: load) { event, permissions in" in recording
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
    # Die Aktion entsteht an genau einer Stelle, im Tipp auf den Kalender-Knopf.
    created = [path for path, source in sources.items() for _ in re.findall(r"\bCalendarSuggestionLoadAction\s*\(", code(source))]
    assert created == [LIBRARY], created
    opener = block(library, "private func openCalendar() {")
    assert opener.split() == ["calendarLoad", "=", "CalendarSuggestionLoadAction()", "calendarRoute", "=", ".list"], opener
    assert re.findall(r"(?<!func )\bopenCalendar\(\)", library) == ["openCalendar()"]
    assert "ToolbarItem(placement: .topBarTrailing) { CalendarButton { openCalendar() } }" in library
    ordered(block(library, "private func startFromCalendar() {"), "calendarLoad = nil", "guard let start = calendarStart else { return }")
    assert len(re.findall(r"\bcalendarLoad\s*=[^=]", library)) == 2
    assert "let load = calendarLoad.map { CalendarSuggestionLoad(action: $0, cache: liveMeeting.calendarSuggestions) }" in library
    # Geladen wird nur im ersten Laden des Blatts; die Kette ist Blatt → Modell → Blick → Zwischenstand.
    loads = {path: len(re.findall(r"(?<!func )\bloadSuggestions\s*\(", code(source))) for path, source in sources.items()}
    assert {path: count for path, count in loads.items() if count} == {SHEET: 1, MODEL: 1}, loads
    direct = {path: len(re.findall(r"(?<!func )\bloadFromUserAction\s*\(", code(source))) for path, source in sources.items()}
    assert {path: count for path, count in direct.items() if count} == {AGENDA: 1}, direct
    model = block(code(sources[MODEL]), "func loadSuggestions(_ load: CalendarSuggestionLoad?, drafts: [CalendarEvent]) {")
    assert model.split("\n")[1].strip() == "guard let load else { return }"
    assert "agenda.loadSuggestions(into: load.cache, action: load.action, drafts: drafts)" in model
    agenda = block(code(sources[AGENDA]), "drafts: [CalendarEvent], now: Date = Date()) {")
    assert "try? cache.loadFromUserAction(action: action, reader: reader, in: window, drafts: drafts, now: now)" in agenda
    assert not re.search(r"request", agenda)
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
                        "calendarSuggestion", "calendarSuggestionDismiss", "calendarSuggestionCancel"}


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
KEPT_HINT = ("Die ausgewählten Angaben werden in diese Besprechung übernommen und bleiben mit dem freigegebenen Stand im lokalen Archiv.",
             "Danach gelten sie wie selbst eingegebene Inhalte – auch beim Export, bei freigegebener KI-Nutzung und beim Abgleich von Besprechungen, sofern dieser verfügbar und aktiviert ist.",
             "Der ursprüngliche Termin und seine Kalenderkennung werden nicht übernommen.",
             "Die Freigabe für die KI während der Aufnahme wählst du getrennt.")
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
    # Ob Übernommenes nach dem Ende bleibt, steht an einer Stelle; beide Sätze liegen bereit, gezeigt wird der passende.
    assert 'static let conversation = "Alles ist zunächst aus. " + (CalendarTakeoverChoice.archiveKeepsTakeover ? kept : removed)' in page
    assert '"Nur Angaben, die du oben übernimmst. ' + TAKEOVER_SENTENCES[3] + '" + (CalendarTakeoverChoice.archiveKeepsTakeover ? "" : " " + standRemoved)' in page
    mentions = [path for path, source in sources.items() for _ in re.findall(r"\barchiveKeepsTakeover\b", code(source))]
    assert sorted(mentions) == sorted([PAGE, PAGE, CHOICE]), mentions
    keeps = re.search(r"public static let archiveKeepsTakeover = (true|false)\n", sources[CHOICE])[1] == "true"
    # Die Seite sagt, was die Logik beim Abschluss tut: Entfernt sie den übernommenen Titel, steht dort „entfernt“.
    archive = block(code(sources["VoiceCore/Sources/VoiceCore/CalendarTakeover.swift"]), "public func withoutCalendarForArchive() -> Self {")
    removes = bool(re.search(r"ownsTitle\s*\{\s*result\.title\s*=\s*\"\"", archive))
    assert keeps != removes, "Text und Archivgrenze der Logik passen nicht zusammen"
    # Bleiben die Angaben, steht der verbindliche Hinweis der Logik-Doku wörtlich auf der Seite.
    binding = " ".join(read("docs/1138-termin-uebernahme.md").split())
    assert not keeps or all(part in binding for part in KEPT_HINT), "Hinweis weicht von der Logik-Doku ab"
    assert "Entwürfe bleiben auf diesem iPhone. " + HONEST in sources[SHEET]
    assert "Der Entwurf bleibt auf diesem iPhone. " + HONEST in sources[FORM]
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
            "Abfrage aus den Gesprächen": self.broken("iPhone/MeetingLibrary.swift", "CalendarButton { openCalendar() }",
                                                      "CalendarButton { openCalendar(); Task { try await EventKitCalendarStore().requestAccessFromUserAction() } }"),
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
            "Auswahl ohne Tipp": self.broken(SHEET, "drafts: timedDrafts)\n        }\n        // Zurück aus den Systemeinstellungen",
                                             "drafts: timedDrafts)\n            taking = model.device.events.first.map { CalendarTakeoverRequest(event: $0, source: .device, timed: true) }\n        }\n        // Zurück aus den Systemeinstellungen"),
            "Aufnehmen auch bei Vergangenem": self.broken(SHEET, "guard let recording, model.range == .upcoming else { return nil }", "guard let recording else { return nil }"),
            "Aufnehmen trotz laufender Aufnahme": self.broken(PAGE, "        .disabled(blocked)\n", ""),
            "Zweiter Weg hinaus": self.broken(SHEET, "            if let next = request() { taking = next }\n", "            if let next = request() { taking = next; recording.start(next.event, CalendarSharingPermissions()) }\n"),
            "Weitergabe ohne die Seite": self.broken(SHEET, HANDOVER, "CalendarTakeoverPage(request: request) { _ in }.onAppear { recording?.start(request.event, .init()) }"),
            "Freigaben nicht aus der Auswahl": self.broken(PAGE, CONTINUE, "Button { onContinue(CalendarSharingPermissions(conversation: .all, model: .all)) } label: {"),
            "Weitergabe beim Umschalten": self.broken(PAGE, "set: { choice.setTakeover(field, $0) })", "set: { choice.setTakeover(field, $0); onContinue(choice.permissions) })"),
            "Sprachmodell ohne Übernahme bedienbar": self.broken(PAGE, "            .disabled(!choice.canShareWithModel(field))\n", ""),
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
            "Aktion beim Erscheinen": self.broken(SHEET, "            model.loadSuggestions(recording?.suggestions, drafts: timedDrafts)\n",
                                                  "            model.loadSuggestions(CalendarSuggestionLoad(action: CalendarSuggestionLoadAction(), cache: CalendarCurrentSuggestions()), drafts: timedDrafts)\n"),
            "Aktion für „Termin planen“": self.broken(LIBRARY, "{ calendarRoute = .plan }", "{ calendarLoad = CalendarSuggestionLoadAction(); calendarRoute = .plan }"),
            "Aktion bleibt nach dem Schließen": self.broken(LIBRARY, "        calendarLoad = nil\n        guard let start = calendarStart", "        guard let start = calendarStart"),
            "Laden beim Zurückkehren": self.broken(SHEET, "        if calendarChanged { recording?.suggestions?.cache.invalidate() }\n",
                                                   "        if calendarChanged { recording?.suggestions?.cache.invalidate() }\n        model.loadSuggestions(recording?.suggestions, drafts: timedDrafts)\n"),
            "Laden aus der Zeile": self.broken(BAR, "        blocked() ? nil : cache.suggestions(at: now).first\n",
                                               "        blocked() ? nil : cache.suggestions(at: now).first ?? CalendarSheetModel.forSheet().device.events.first\n"),
            "Zeile lädt beim Erscheinen": self.broken(BAR, "        .id(dismissed)\n", "        .id(dismissed)\n        .onAppear { dismissed += 1 }\n"),
            "Laden am Blick vorbei": self.broken(MODEL, "        agenda.loadSuggestions(into: load.cache, action: load.action, drafts: drafts)\n",
                                                 "        agenda.loadSuggestions(into: load.cache, action: load.action, drafts: drafts)\n        try? load.cache.loadFromUserAction(action: load.action, reader: CalendarReader(store: EventKitCalendarStore()), in: DateInterval())\n"),
            "Abfrage beim Laden der Vorschläge": self.broken(AGENDA, "        try? cache.loadFromUserAction(action: action, reader: reader, in: window, drafts: drafts, now: now)\n",
                                                             "        Task { try await reader.requestAccessFromUserAction() }\n        try? cache.loadFromUserAction(action: action, reader: reader, in: window, drafts: drafts, now: now)\n"),
            "Vorschlag startet die Aufnahme": self.broken(LIBRARY, "            calendarSuggested = CalendarTakeoverRequest(event: event,",
                                                          "            liveMeeting.presentCalendarMeeting(event, permissions: .init()); calendarSuggested = CalendarTakeoverRequest(event: event,"),
            "Vorschlag auch während einer Besprechung": self.broken(LIBRARY, "{ LiveMeetingCapsuleSlot(capsule: suggestionBar) }", "{ suggestionBar }"),
            "Zweite Zeile": self.broken("iPhone/ModelPanel.swift", "struct AblageMenuItem: View {",
                                       "@MainActor func extraBar() -> some View { CalendarSuggestionBar(cache: MeetingLibrary.shared.liveMeeting.calendarSuggestions, blocked: { false }) { _ in } }\nstruct AblageMenuItem: View {"),
        }
        for what, changed in probes.items():
            with self.subTest(counterprobe=what), self.assertRaises(AssertionError):
                suggestion_guard(changed)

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
            "Probe ohne DEBUG im Modell": self.broken(MODEL, "        #if DEBUG\n        if let probe = CalendarProbe.store() { return CalendarSheetModel(store: probe) }\n        #endif\n",
                                                      "        if let probe = CalendarProbe.store() { return CalendarSheetModel(store: probe) }\n"),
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
            "Einladung versprochen": self.broken(FORM, "Der Entwurf bleibt auf diesem iPhone. " + HONEST, "Gespeichert als Entwurf. Einladungen versendet dein PC aus der Besprechungsplanung."),
            "Abgleich versprochen": self.broken(SHEET, "Entwürfe bleiben auf diesem iPhone. " + HONEST, "Termine erscheinen hier, sobald dieses iPhone mit dem PC verbunden ist."),
            "Zweite Abfrage nach Ablehnung": self.broken(SHEET, "        .frame(minHeight: 44).accessibilityIdentifier(\"calendarOpenSettings\")\n",
                                                         "        .frame(minHeight: 44).accessibilityIdentifier(\"calendarOpenSettings\")\n        allowButton(\"Noch einmal fragen\")\n"),
            "Zusage zur Weitergabe fehlt": self.broken(SHEET, " Ohne deine gesonderte Freigabe geht nichts davon an ein Sprachmodell oder ein anderes Gerät.\")\n                .font(.subheadline).accessibilityIdentifier(\"calendarAskText\")",
                                                       "\")\n                .font(.subheadline).accessibilityIdentifier(\"calendarAskText\")"),
            "Zustand fällt in einen Sammelfall": self.broken(SHEET, "        case .unknown:\n", "        default:\n"),
            "Hinweis zum Ende fehlt": self.broken(PAGE, " Nach dem Ende bleiben Ton, Transkript und deine Notizen; die Angaben aus dem Termin werden wieder entfernt.", ""),
            "Hinweis zum Stand hängt nicht an der einen Stelle": self.broken(PAGE, '(CalendarTakeoverChoice.archiveKeepsTakeover ? "" : " " + standRemoved)', '""'),
            "Einwilligung nicht genannt": self.broken(PAGE, "            Text(CalendarTakeoverText.consent)\n", "            Text(\"\")\n"),
            "Versprechen auf der Seite": self.broken(PAGE, "Alles ist zunächst aus. \" +", "Alles ist zunächst aus und wird später mit dem PC abgeglichen. \" +"),
            "Text sagt Entfernen, die Logik bewahrt auf": self.broken(CHOICE, "public static let archiveKeepsTakeover = true", "public static let archiveKeepsTakeover = false"),
            "Hinweis verkürzt": self.broken(PAGE, " Der ursprüngliche Termin und seine Kalenderkennung werden nicht übernommen.", ""),
            "Archivgrenze an zweiter Stelle": self.broken(SHEET, "    // MARK: Zeitraum\n", "    var keeps: Bool { CalendarTakeoverChoice.archiveKeepsTakeover }\n    // MARK: Zeitraum\n"),
            "Text hängt nicht an der einen Stelle": self.broken(PAGE, "(CalendarTakeoverChoice.archiveKeepsTakeover ? kept : removed)", "kept"),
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
