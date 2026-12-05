import SwiftUI

// Besprechung verkleinern, zurückkehren und die KI-Auswertung nachträglich ändern (lva#1197, Rückmeldung vom Gerät 05.12.2026).
// Vorschau: docs/vorschau/erfassung-bis-wissen, Bildschirme 25 bis 27. Die Aufnahme gehört dem `LiveMeetingSessionStore`;
// diese Ansichten zeigen nur an und rufen dessen Funktionen.

extension LiveMeetingSessionStore {
    /// Läuft gerade eine Besprechung? In der DEBUG-Probe gilt die geöffnete Probe als laufend.
    var showsAsRunning: Bool {
        #if DEBUG
        if LiveStandProbe.active { return LiveStandProbe.running }
        #endif
        return isRunning
    }

    /// Ist diese Einstellung für die laufende Aufnahme festgelegt?
    func locks(_ setting: LiveRecordingSetting) -> Bool {
        guard showsAsRunning else { return false }
        #if DEBUG
        if LiveStandProbe.active { return setting.access(duringRecording: true) == .locked }
        #endif
        return model?.access(to: setting) == .locked
    }

    /// Zurück ins Vollbild der laufenden Besprechung.
    func reopen() {
        #if DEBUG
        if LiveStandProbe.active { present(); return }
        #endif
        // Auch eine beendete Aufnahme mit offenem Hinweis muss sich noch einmal zeigen lassen.
        if isRunning { returnToMeeting() } else if model?.error != nil { isPresented = true }
    }
}

/// Leiste über der Reiterleiste, solange die Besprechung verkleinert ist: roter Punkt, Titel, Zustand und Uhr.
/// Ein Tipp führt zurück. Sie steht in jedem Reiter an derselben Stelle.
struct LiveMeetingBar: View {
    @ObservedObject private var liveMeeting = MeetingLibrary.shared.liveMeeting
    /// Phase und Uhr kommen entprellt (höchstens einmal je Sekunde), nicht aus dem Modell mit Transkript und Pegel.
    @ObservedObject private var status = MeetingLibrary.shared.liveMeeting.status

    var body: some View {
        if visible { bar }
    }

    private var visible: Bool {
        guard !liveMeeting.isPresented else { return false }
        return liveMeeting.showsAsRunning || liveMeeting.model?.error != nil
    }

    private var phase: LiveMeetingModel.Phase {
        #if DEBUG
        if LiveStandProbe.active { return .recording }
        #endif
        return status.snapshot.phase
    }

    private var title: String {
        #if DEBUG
        if LiveStandProbe.active { return LiveStandProbe.title }
        #endif
        let title = liveMeeting.model?.title ?? ""
        return title.isEmpty ? "Besprechung" : title
    }

    private var seconds: Double {
        #if DEBUG
        if LiveStandProbe.active { return LiveStandProbe.seconds }
        #endif
        return Double(status.snapshot.durationSeconds)
    }

    private var needsAttention: Bool { liveMeeting.model?.error != nil }

    private var statusText: String {
        if needsAttention { return "Hinweis zur Aufnahme" }
        switch phase {
        case .recording: return "Aufnahme läuft"
        case .paused: return "Aufnahme pausiert"
        case .awaitingConsent, .savingConsent: return "Wartet auf Einwilligung"
        case .starting: return "Aufnahme startet"
        case .stopping: return "Aufnahme wird gesichert"
        case .idle, .finished: return "Aufnahme beendet"
        }
    }

    private var bar: some View {
        Button { liveMeeting.reopen() } label: {
            HStack(spacing: 10) {
                dot
                VStack(alignment: .leading, spacing: 1) {
                    Text(title).font(.subheadline.weight(.semibold)).foregroundStyle(VoicePalette.text).lineLimit(1)
                    Text(statusText).font(.caption).foregroundStyle(VoicePalette.secondaryText).lineLimit(1)
                }
                Spacer(minLength: 4)
                // Die Uhr bricht nie um und wird nie gekürzt.
                Text(LiveMeetingScreen.clock(seconds)).font(.subheadline.monospacedDigit())
                    .foregroundStyle(VoicePalette.text).lineLimit(1).fixedSize()
                Image(systemName: "chevron.up").font(.caption.weight(.semibold))
                    .foregroundStyle(VoicePalette.accent).accessibilityHidden(true)
            }
            .padding(.horizontal, 14).frame(minHeight: 52)
            .background(VoicePalette.background, in: RoundedRectangle(cornerRadius: 16))
            .overlay(RoundedRectangle(cornerRadius: 16).stroke(VoicePalette.border, lineWidth: 1))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        // Eine Leiste wie Kopf- und Reiterleiste: Sie wächst nur bis zur ersten Bedienungshilfen-Größe mit.
        .dynamicTypeSize(...DynamicTypeSize.accessibility1)
        .shadow(color: Color.black.opacity(0.12), radius: 12, y: 4)
        .padding(.horizontal, 16).padding(.bottom, 8)
        .accessibilityLabel(title + ", " + statusText + ", " + LiveMeetingScreen.clock(seconds))
        .accessibilityHint("Öffnet die Besprechung")
        .accessibilityIdentifier("liveMeetingBar")
    }

    @ViewBuilder private var dot: some View {
        if needsAttention {
            Image(systemName: "exclamationmark.triangle.fill").font(.footnote).foregroundStyle(Color.orange).accessibilityHidden(true)
        } else {
            Circle().fill(phase == .recording ? VoicePalette.danger : Color.gray).frame(width: 10, height: 10).accessibilityHidden(true)
        }
    }
}

/// Hängt die Leiste „Besprechung läuft“ unter einen Reiter; ohne laufende Besprechung nimmt sie keinen Platz.
struct LiveMeetingBarHost: ViewModifier {
    func body(content: Content) -> some View {
        content.safeAreaInset(edge: .bottom, spacing: 0) { LiveMeetingBar() }
    }
}

/// Aufnahme-Kapsel von „Gespräche“: Während einer Besprechung ist das Mikrofon belegt, dann steht an ihrer Stelle
/// nur die Leiste „Besprechung läuft“.
struct LiveMeetingCapsuleSlot: View {
    let capsule: AnyView
    @ObservedObject private var liveMeeting = MeetingLibrary.shared.liveMeeting

    var body: some View {
        if !liveMeeting.showsAsRunning { capsule }
    }
}

/// Hinweis oben in den Einstellungen, solange eine Besprechung aufgenommen wird.
struct LiveMeetingSettingsNotice: View {
    var body: some View {
        Section {
            Label {
                Text("**Besprechung läuft.** Mikrofon, Sprachmodell und Sprache der Erkennung sind für diese Aufnahme festgelegt. Nach dem Ende lassen sie sich wieder ändern. Alles andere gilt sofort.")
            } icon: { Image(systemName: "record.circle").foregroundStyle(VoicePalette.danger) }
            .font(.subheadline)
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("settingsRecordingNotice")
        }
    }
}

/// Was das Blatt zur nachträglichen Änderung der KI-Auswertung zeigt.
struct LiveScopeRequest: Identifiable, Equatable {
    /// Freigeben (true) oder beenden (false).
    let grant: Bool
    /// Stelle der Aufnahme, ab der die Änderung gilt.
    let position: Double
    /// Lief die Aufnahme vor der Frage, geht sie nach der Antwort weiter; `nil`, wenn das Blatt erneut geöffnet wurde.
    let resumes: Bool?
    let purpose: String
    let retentionDays: Int

    var id: String { (grant ? "grant:" : "revoke:") + String(position) }
}

/// KI-Auswertung nachträglich freigeben oder beenden. Die Aufnahme ist dafür angehalten; die Änderung gilt nur
/// ab dieser Stelle, nie rückwirkend. Zweck und Löschfrist bleiben wie beim Start.
struct LiveScopeSheet: View {
    let request: LiveScopeRequest
    let onConfirm: () -> Void
    let onCancel: () -> Void

    private var paused: String {
        let at = "Aufnahme angehalten bei " + LiveMeetingScreen.clock(request.position) + "."
        guard let resumes = request.resumes else { return at }
        if !resumes { return at + " Sie bleibt danach pausiert." }
        return at + (request.grant ? " Sie läuft weiter, sobald alle zugestimmt haben." : " Sie läuft danach weiter.")
    }

    private var explanation: String {
        request.grant
            ? "Das iPhone schreibt ab jetzt einen Stand mit: Themen, Entscheidungen, Aufgaben und offene Fragen. Ausgewertet wird nur, was ab dieser Stelle gesagt wird."
            : "Ab dieser Stelle wertet das iPhone nichts mehr aus. Der bisherige Stand bleibt stehen. Transkript und Notizen laufen weiter."
    }

    private var footer: String {
        request.grant
            ? "Alle Anwesenden müssen zugestimmt haben. Deine Bestätigung wird mit Zeitpunkt und Stelle an der Aufnahme gespeichert."
            : "Das Ende der Auswertung wird mit Zeitpunkt und Stelle an der Aufnahme gespeichert."
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Label { Text(paused) } icon: { Image(systemName: "pause.circle") }
                        .accessibilityIdentifier("liveScopePaused")
                    Text(explanation)
                }
                Section {
                    Label {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("KI-Auswertung auf dem iPhone")
                            Text("Stand, Aufgaben, offene Fragen").font(.caption).foregroundStyle(VoicePalette.secondaryText)
                        }
                    } icon: { Image(systemName: "sparkles") }
                    LabeledContent("Zweck", value: request.purpose)
                    LabeledContent("Löschfrist", value: "\(request.retentionDays) Tage")
                } footer: { Text(footer) }
                Section {
                    Button(action: onConfirm) {
                        Text(request.grant ? "Alle haben zugestimmt – freigeben" : "KI-Auswertung beenden")
                            .frame(maxWidth: .infinity, minHeight: 44).foregroundStyle(VoicePalette.ink)
                    }
                    .buttonStyle(VoicePrimaryButtonStyle(recording: false))
                    .accessibilityIdentifier("liveScopeConfirm")
                    Button(request.grant ? "Ohne KI-Auswertung weiter" : "Weiter auswerten", role: .cancel, action: onCancel)
                        .frame(maxWidth: .infinity, minHeight: 44)
                        .accessibilityIdentifier("liveScopeCancel")
                }
            }
            .navigationTitle(request.grant ? "KI-Auswertung freigeben" : "KI-Auswertung beenden")
            .navigationBarTitleDisplayMode(.inline)
        }
    }
}
