#if DEBUG
import Foundation

/// Probe für UI-Test und Simulatorbilder des Blatts „Termine“ (I3, lva#1138): `--calendar-probe`.
/// Ersetzt den Gerätekalender durch erfundene Termine (kein EventKit, kein Systemdialog) und legt die Entwürfe in eine
/// frische Datei im temporären Ordner. `--calendar-probe-access <ask|denied|restricted|writeOnly|full|unknown>` wählt den
/// Zugriff (Vorgabe `ask`). Ein Tipp auf „Kalender erlauben“ führt zu vollem Zugriff, mit `--calendar-probe-decline`
/// zur Ablehnung. `--calendar-probe-empty` startet ohne Entwürfe. `--calendar-probe-long-agenda` gibt dem Entwurf
/// „TEST Rückblick Pilotstart“ eine lange Agenda (Bild der Einwilligung bei größter Schrift, #1206).
enum CalendarProbe {
    private static var arguments: [String] { ProcessInfo.processInfo.arguments }
    static var active: Bool { arguments.contains("--calendar-probe") }

    private static var access: CalendarAccessState {
        guard let index = arguments.firstIndex(of: "--calendar-probe-access"), arguments.indices.contains(index + 1) else { return .notDetermined }
        switch arguments[index + 1] {
        case "denied": return .denied
        case "restricted": return .restricted
        case "writeOnly": return .writeOnly
        case "full": return .fullAccess
        case "unknown": return .unknown
        default: return .notDetermined
        }
    }

    /// Ein Exemplar je App-Start: Die erfundene Freigabe gilt wie die echte über das Schließen des Blatts hinaus.
    /// Termine hält der Store nicht; sie stehen weiter nur im Blatt.
    @MainActor private static let permission = ProbeCalendarStore(access: access, answer: arguments.contains("--calendar-probe-decline") ? .denied : .fullAccess)

    @MainActor static func store() -> (any CalendarEventStore)? {
        active ? permission : nil
    }

    /// Frische Entwurfsdatei für diesen Start; die echte Datei der App bleibt unberührt.
    static func draftFile() -> URL? {
        guard active else { return nil }
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("calendar-probe-" + UUID().uuidString, isDirectory: true)
        let file = folder.appendingPathComponent("entwuerfe.json")
        guard !arguments.contains("--calendar-probe-empty") else { return file }
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try? MeetingPlanDrafts(drafts: drafts(now: Date())).encoded().write(to: file)
        return file
    }

    /// Vierzehn erfundene Punkte mit langen Titeln, der erste wie in der kurzen Agenda.
    private static var longAgenda: [MeetingPlanDraft.Point] {
        [.init(title: "TEST Punkt Rückblick", minutes: 10)] + (2...14).map {
            .init(title: "TEST Punkt \($0): Rückmeldungen der Pilotämter zur Einführung sammeln und offene Fragen klären", minutes: 5)
        }
    }

    static func drafts(now: Date) -> [MeetingPlanDraft] {
        let day = Calendar.current.startOfDay(for: now)
        return [
            MeetingPlanDraft(title: "TEST Abstimmung Schulungstermine", start: day.addingTimeInterval(5 * 86_400 + 9 * 3_600), durationMinutes: 30,
                             place: "TEST-Raum 2", people: [.init(name: "Testperson A", role: "Organisation"), .init(name: "Testperson B", role: "Personalrat")],
                             updatedAt: now),
            MeetingPlanDraft(title: "TEST Rückblick Pilotstart",
                             agenda: arguments.contains("--calendar-probe-long-agenda") ? longAgenda
                                 : [.init(title: "TEST Punkt Rückblick", minutes: 10), .init(title: "TEST Punkt Lücken", minutes: 15), .init(title: "TEST Punkt Schritte", minutes: 10)],
                             updatedAt: now),
        ]
    }

    static func events(now: Date) -> [CalendarEvent] {
        let day = Calendar.current.startOfDay(for: now)
        func at(_ days: Double, _ hours: Double) -> Date { day.addingTimeInterval(days * 86_400 + hours * 3_600) }
        return [
            CalendarEvent(id: "probe:1", title: "TEST Jour fixe Digitalisierung", start: now.addingTimeInterval(-600), end: now.addingTimeInterval(3_000),
                          location: "TEST-Raum 1", participantNames: ["Testperson A", "Testperson B"]),
            CalendarEvent(id: "probe:2", title: "TEST Anbietergespräch Scandienst", start: at(1, 14), end: at(1, 14.75)),
            CalendarEvent(id: "probe:3", title: "TEST Klausurtag", start: at(3, 0), end: at(4, 0), isAllDay: true, location: "TEST-Haus"),
            CalendarEvent(id: "probe:4", title: "", start: at(6, 10), end: at(6, 11)),
            CalendarEvent(id: "probe:5", title: "TEST Rückblick Pilotstart", start: at(-1, 9), end: at(-1, 10)),
            CalendarEvent(id: "probe:6", title: "TEST Schulung Gruppe A", start: at(-6, 13), end: at(-6, 16), location: "TEST-Raum 2"),
        ]
    }
}

/// Erfundener Kalender der Probe. Er hält dieselben Regeln wie der Adapter: lesen nur mit vollem Zugriff. Sein einziger
/// Zustand ist die Freigabe.
@MainActor
private final class ProbeCalendarStore: CalendarEventStore {
    private(set) var access: CalendarAccessState
    private let answer: CalendarAccessState

    init(access: CalendarAccessState, answer: CalendarAccessState) {
        self.access = access
        self.answer = answer
    }

    func requestAccessFromUserAction() async throws {
        guard access.canRequestAccess else { return }
        access = answer
    }

    func events(in window: DateInterval) -> [CalendarEvent] {
        guard access.canReadEvents else { return [] }
        return CalendarProbe.events(now: Date()).filter { $0.overlaps(window) }
    }
}
#endif
