#if DEBUG
import SwiftUI

/// Probe für UI-Test und Simulatorbilder der Live-Ansicht (I6, lva#1141): `--live-stand-probe`.
/// Zeigt die echte Ansicht mit erfundenem Stand. Es wird nichts aufgenommen, nichts gespeichert und kein
/// Modell gerufen; Abhaken, Verwerfen, „Noch offen“ und das Übernehmen eines Vorschlags laufen über dieselben
/// Funktionen des Stands wie in der Aufnahme.
enum LiveStandProbe {
    static var active: Bool { ProcessInfo.processInfo.arguments.contains("--live-stand-probe") }

    /// Ist die Probe geöffnet (auch verkleinert)? Dann zeigt die App die Leiste „Besprechung läuft“ (lva#1197).
    @MainActor static var running = false

    static let seconds: Double = 1634

    /// `--live-calendar-probe`: Die Probe gilt als aus einem Termin entstanden (lva#1138). Das Blatt „Angaben aus dem Termin“
    /// ändert dann nur den Zustand der Probe; der Termin ist erfunden.
    static var calendar: Bool { ProcessInfo.processInfo.arguments.contains("--live-calendar-probe") }
    static let calendarEvent = CalendarEvent(id: "TEST-termin", title: title, start: Date(timeIntervalSince1970: 1_796_461_200),
                                             end: Date(timeIntervalSince1970: 1_796_464_800), location: "TEST-Raum 1",
                                             participantNames: ["Frau Keller", "Herr Aydin"])
    static let calendarAvailable = CalendarFieldPermissions(title: true, time: true, location: true, participants: true)
    static let title = "TEST Jour fixe Digitalisierung"

    /// Erfundene Zwischensätze machen das Transkript so lang wie in einer echten Besprechung: Der Sprung zu einer
    /// späten Stelle muss über viele noch nicht angelegte Absätze hinweg treffen.
    private static let filler: [LiveSegment] = (0..<54).map { index in
        let start = Double(15 + index * 30)
        return LiveSegment(id: "f" + String(index), start: start, end: start + 6,
                           text: "Erfundener Zwischensatz " + String(index + 1) + " ohne Bezug zum Stand.", refined: true)
    }

    static let segments: [LiveSegment] = (spoken + filler).sorted { $0.start < $1.start }

    private static let spoken: [LiveSegment] = [
        LiveSegment(id: "p1", start: 120, end: 128, text: "Zwei Ämter sind technisch bereit, eines wartet noch auf die Scanner.", refined: true),
        LiveSegment(id: "p2", start: 300, end: 309, text: "Dann starten die Pilotämter am ersten Februar.", refined: true),
        LiveSegment(id: "p3", start: 840, end: 850, text: "Wer scannt eigentlich die Altakten, wir selbst oder ein Dienstleister?", refined: true),
        LiveSegment(id: "p4", start: 1020, end: 1031, text: "Das übernehme ich. Bis zum Zwölften habe ich ein Angebot auf dem Tisch.", speaker: "Frau Keller", refined: true),
        LiveSegment(id: "p5", start: 1380, end: 1388, text: "Für die Schulung machen wir zwei Gruppen statt einer.", refined: true),
        LiveSegment(id: "p6", start: 1500, end: 1510, text: "Die Termine stimme ich mit dem Personalrat ab.", speaker: "Herr Aydin", refined: true),
        LiveSegment(id: "p7", start: 1560, end: 1569, text: "Die Scanner liefert der Dienstleister, das steht im Vertrag.", refined: true),
    ]

    private static func ref(_ id: String) -> [StandEvidence] {
        guard let line = segments.first(where: { $0.id == id }) else { return [] }
        return [StandEvidence(transcript_version: 1, segment_id: id, start: Int64(line.start * 1000), end: Int64(line.end * 1000))]
    }

    static func stand() -> LiveStandV2 {
        let pilot = StandBlock(id: "pb1", title: "Stand Pilot", start: 120_000, end: 840_000, status: "closed", evidence: ref("p1"), items: [
            StandItem(id: "pi1", kind: "statement", text: "Zwei Ämter sind technisch bereit, eines wartet auf Scanner.", status: "open", evidence: ref("p1")),
            StandItem(id: "pi2", kind: "decision", text: "Start der Pilotämter am 1. Februar.", status: "open", evidence: ref("p2")),
            StandItem(id: "pi3", kind: "question", text: "Wer liefert die Scanner?", status: "answer_proposed", evidence: ref("p1"), answer_evidence: ref("p7")),
        ])
        let files = StandBlock(id: "pb2", title: "Altakten", start: 840_000, end: 1_380_000, status: "closed", evidence: ref("p3"), items: [
            StandItem(id: "pi4", kind: "question", text: "Wer scannt die Altakten, intern oder Dienstleister?", status: "open", evidence: ref("p3")),
            StandItem(id: "pi5", kind: "task", text: "Angebot für Scandienst einholen", status: "open", owner: "Frau Keller", due: "12.12.", evidence: ref("p4")),
        ])
        let training = StandBlock(id: "pb3", title: "Schulung", start: 1_380_000, status: "open", evidence: ref("p5"), items: [
            StandItem(id: "pi6", kind: "decision", text: "Zwei Gruppen statt einer.", status: "open", evidence: ref("p5")),
            StandItem(id: "pi7", kind: "task", text: "Termine mit dem Personalrat abstimmen", status: "open", owner: "Herr Aydin", evidence: ref("p6")),
        ])
        let agenda = [
            StandAgenda(id: "pg1", title: "Stand Pilot", appointment_id: "TEST-termin", status: "covered", evidence: ref("p1")),
            StandAgenda(id: "pg2", title: "Altakten", appointment_id: "TEST-termin", status: "covered", evidence: ref("p3")),
            StandAgenda(id: "pg3", title: "Schulung", appointment_id: "TEST-termin", status: "open", evidence: ref("p5")),
            StandAgenda(id: "pg4", title: "Rollenkonzept", appointment_id: "TEST-termin", status: "open"),
            StandAgenda(id: "pg5", title: "Verschiedenes", appointment_id: "TEST-termin", status: "open"),
            StandAgenda(id: "pg6", title: "Lieferung der Scanner", appointment_id: nil, status: "unplanned", evidence: ref("p7")),
        ]
        let proposals = [
            StandRecommendation(id: "pr1", kind: "open_question", text: "Wer entscheidet über den Scandienst, und bis wann?", status: "proposed", is_proposal: true, evidence: ref("p3")),
            StandRecommendation(id: "pr2", kind: "next_step", text: "Einladung für beide Schulungsgruppen verschicken.", status: "proposed", is_proposal: true, evidence: ref("p5")),
        ]
        return LiveStandV2(summary: "Die Pilotämter starten am 1. Februar. Offen ist, wer die Altakten scannt. Die Schulung wird in zwei Gruppen geteilt.",
                           blocks: [pilot, files, training], agenda: agenda, recommendations: proposals)
    }
}

struct LiveStandProbeScreen: View {
    @Environment(\.dismiss) private var dismiss
    @State private var stand = LiveStandProbe.stand()
    @State private var markers: [LiveMarker] = []
    @State private var paused = false
    @State private var notes = ""
    @State private var aiAllowed = true
    @State private var scopeFor: LiveScopeRequest?
    @State private var showSettings = false
    @State private var calendarPermissions = CalendarSharingPermissions(conversation: .init(title: true, participants: true), model: .init(title: true))
    @State private var calendarGrants: CalendarGrantsRequest?

    private var content: LiveBoardContent {
        LiveBoardContent(title: LiveStandProbe.title, seconds: LiveStandProbe.seconds, phase: paused ? .paused : .recording,
                         hint: "Probe mit erfundenen Daten. Es wird nichts aufgenommen.", aiStatus: "", lastTick: nil, aiAllowed: aiAllowed,
                         stand: stand, segments: LiveStandProbe.segments, volatile: "", markers: markers, breaks: [],
                         deferredRefinementCount: 0, aiChangeable: true, calendarChangeable: LiveStandProbe.calendar)
    }

    private var actions: LiveBoardActions {
        LiveBoardActions(
            pause: { paused = true },
            resume: { paused = false },
            personJoined: {},
            askConsent: {},
            stop: { LiveStandProbe.running = false; dismiss() },
            setMarker: { markers.append(LiveMarker(id: UUID(), at: LiveStandProbe.seconds, text: "", evidence: [])) },
            confirmDone: { id in _ = stand.confirmDone(id) },
            discard: { id in _ = stand.discard(id) },
            rejectAnswer: { id in _ = stand.rejectAnswer(id) },
            adoptProposal: { id in stand.adoptRecommendation(id) },
            discardProposal: { id in stand.discardRecommendation(id) },
            notesChanged: {},
            // Verkleinern schließt nur das Vollbild; die Probe gilt weiter als laufend (Leiste „Besprechung läuft“).
            minimize: { dismiss() },
            changeAI: { grant in
                // Wie in der Aufnahme: anhalten, die Stelle merken, erst das Blatt entscheidet.
                scopeFor = LiveScopeRequest(grant: grant, position: LiveStandProbe.seconds, resumes: !paused,
                                            purpose: "Protokoll der Besprechung", retentionDays: 90)
            },
            openSettings: { showSettings = true },
            openCalendarGrants: {
                calendarGrants = CalendarGrantsRequest(available: LiveStandProbe.calendarAvailable, permissions: calendarPermissions,
                                                       shown: LiveStandProbe.calendarEvent.conversationFields(using: calendarPermissions))
            })
    }

    var body: some View {
        LiveMeetingBoard(content: content, actions: actions, notes: $notes)
            .onAppear { LiveStandProbe.running = true }
            .sheet(item: $scopeFor) { request in
                LiveScopeSheet(request: request, onConfirm: { aiAllowed = request.grant; scopeFor = nil }, onCancel: { scopeFor = nil })
                    .interactiveDismissDisabled()
            }
            .sheet(isPresented: $showSettings) { ModelPanel(model: VoiceModel.shared) }
            .sheet(item: $calendarGrants) { request in
                CalendarGrantsSheet(request: request) { permissions in calendarPermissions = permissions }
            }
    }
}
#endif
