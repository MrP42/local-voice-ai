import SwiftUI
import UniformTypeIdentifiers

/// Einstellungen aus jedem Bereich öffnen (das Blatt hängt an der Tab-Ansicht).
@MainActor
final class AppSettings: ObservableObject {
    static let shared = AppSettings()
    @Published var shown = false
}

struct SettingsButton: View {
    var body: some View {
        Button("Einstellungen", systemImage: "slider.horizontal.3") { AppSettings.shared.shown = true }
            .accessibilityLabel("Einstellungen")
    }
}

/// Titelmodus der Reiter und der Ablage: großer Titel in einer Zeile mit den Knöpfen (`.inlineLarge`, Patrick 05.12.2026).
/// Bei Bedienungshilfen-Schriftgrößen steht der große Titel in eigener Zeile unter den Knöpfen (`.large`), weil er neben drei
/// Symbolen sonst gekürzt wird („Gespr…“, „Bibliot…“; Mac-Bilder zu #1206, lva#1194).
struct TabTitleMode: ViewModifier {
    @Environment(\.dynamicTypeSize) private var size
    func body(content: Content) -> some View {
        content.toolbarTitleDisplayMode(size.isAccessibilitySize ? .large : .inlineLarge)
    }
}

extension View {
    /// Titelmodus aller Reiter und der Ablage, siehe `TabTitleMode`.
    func tabTitleMode() -> some View { modifier(TabTitleMode()) }
}

/// „Mehr“ (…) ganz rechts in der Kopfzeile der drei Reiter (Patrick 10.12.2026, Gerät: „Die drei Punkte oben rechts haben immer
/// noch keine Funktion und die Einstellungen sind immer noch unter dem Plus aufgeführt“). Das Plus fügt nur hinzu; die Einstellungen
/// und was selten gebraucht wird, stehen hier. `extra` steht über den Einstellungen und bringt seine Trennlinie selbst mit.
/// Etikett wie beim Plus: Bild mit eigenem 44-pt-Rahmen (mit `Label` setzt iOS 26 den kleinen Titel mittig, lva#1198).
/// Seiten mit kleinem Titel (Ablage, Detailseiten) behalten `SettingsButton`.
struct MoreMenu<Extra: View>: View {
    let identifier: String
    @ViewBuilder var extra: () -> Extra
    var body: some View {
        Menu {
            extra()
            Button("Einstellungen", systemImage: "slider.horizontal.3") { AppSettings.shared.shown = true }
                .accessibilityIdentifier("settingsMenuItem")
        } label: {
            Image(systemName: "ellipsis").frame(minWidth: 30, minHeight: 44).contentShape(Rectangle())
        }
        .accessibilityLabel("Mehr")
        .accessibilityIdentifier(identifier)
    }
}

extension MoreMenu where Extra == EmptyView {
    init(identifier: String) {
        self.identifier = identifier
        self.extra = { EmptyView() }
    }
}

/// Ablage als Eintrag im Menü „Mehr“ von „Gespräche“ (I3, lva#1138): Dort steht der Kalender links vom Plus, für einen vierten
/// Knopf reicht der Platz neben dem großen Titel nicht. Die Seite öffnet wie beim Ordner-Knopf im selben Stapel.
struct AblageMenuItem: View {
    @Binding var shown: Bool
    var body: some View {
        Button("Ablage öffnen", systemImage: "folder") { shown = true }
            .accessibilityIdentifier("ablageMenuItem")
    }
}

/// Ablage aus der Kopfzeile öffnen (I11, lva#1171; Patrick 05.12.2026: kein eigener Menüpunkt unten). Der Knopf steht in „Vorlesen“
/// und „Bibliothek“ links vom Plus; „Gespräche“ hat dort den Kalender und führt die Ablage im Menü „Mehr“ (`AblageMenuItem`). Die Seite schiebt der jeweilige Reiter mit `.navigationDestination(isPresented:)` in seinen eigenen Stapel:
/// „Zurück“ führt an die Ausgangsstelle, Aufnahme und Wiedergabe laufen weiter.
struct AblageButton: View {
    @Binding var shown: Bool
    var body: some View {
        Button { shown = true } label: {
            Image(systemName: "folder").frame(minWidth: 30, minHeight: 44).contentShape(Rectangle())
        }
        .accessibilityLabel("Ablage").accessibilityHint("Öffnet die Ablage als eigene Seite")
        .accessibilityIdentifier("ablageButton")
    }

    /// Testbauten öffnen die Ablage mit `--ablage-tab` gleich beim Start über „Gespräche“ (früher der Reiter „Ablage“).
    static var opensAtLaunch: Bool {
        #if DEBUG
        return ProcessInfo.processInfo.arguments.contains("--ablage-tab")
        #else
        return false
        #endif
    }
}

struct ModelPanel: View {
    @ObservedObject var model: VoiceModel
    @ObservedObject private var downloads = ModelDownloads.shared
    /// Während einer Besprechung sind die Einstellungen der Erkennung für diese Aufnahme festgelegt (lva#1197).
    @ObservedObject private var liveMeeting = MeetingLibrary.shared.liveMeeting
    @State private var importing = false
    @State private var accountShown = false
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        NavigationStack {
            List {
                if liveMeeting.showsAsRunning { LiveMeetingSettingsNotice() }
                Section {
                    NavigationLink { SpeechVoicePicker(model: model) } label: {
                        Label("Stimme & Hörprobe", systemImage: "speaker.wave.2")
                    }.accessibilityIdentifier("voiceSettings")
                }
                Section { Button { accountShown = true } label: { Label("Konto & Sync", systemImage: "icloud") } }
                Section("Mikrofon & Gespräch") { MicrophoneSettings(model: model) }
                    .disabled(liveMeeting.locks(.microphoneProcessing))
                BookTalkSettings()
                MinutesModelSettings()
                Section {
                    Text(model.providerDescription).font(.caption).foregroundStyle(VoicePalette.secondaryText)
                    ForEach(model.installedModels) { item in modelRow(item) }
                } header: { Text("Lokale Sprachmodelle") } footer: {
                    Text("Downloads laufen beim Verlassen der App weiter. Nach dem Wegwischen der App wird der Auftrag beim nächsten Öffnen wieder aufgenommen. Erst nach erfolgreicher Prüfung wird das Modell freigegeben.")
                }
                if !downloads.notificationHint.isEmpty {
                    Section {
                        Text(downloads.notificationHint).font(.caption)
                        Link("Mitteilungen einstellen", destination: URL(string: UIApplication.openSettingsURLString)!)
                    }
                }
                Section("Spracherkennung") {
                    Picker("Sprachmodell", selection: $model.sttModel) {
                        Text("Whisper Base").tag("ggml-base.bin")
                        Text("Whisper Small").tag("ggml-small.bin")
                        Text("Whisper Large v3 Turbo").tag(LocalModel.turboName)
                    }
                    .disabled(liveMeeting.locks(.recognitionModel))
                    HStack {
                        Text("Apple-Sprachdateien").font(.subheadline)
                        Spacer()
                        if model.preparingSpeech { ProgressView() }
                        else {
                            Button("Apple-Sprachdateien laden", systemImage: "arrow.down.circle") { model.prepareLocalSpeech() }
                                .labelStyle(.iconOnly).buttonStyle(.borderless).frame(minWidth: 44, minHeight: 44)
                        }
                    }
                    if !model.speechModelMessage.isEmpty { Text(model.speechModelMessage).font(.caption).accessibilityIdentifier("appleSpeechStatus") }
                }
                Section("Modelldatei importieren") {
                    Button(model.installingModel ? "Modell wird geprüft …" : "Datei auswählen") { importing = true }
                        .disabled(model.installingModel)
                    if model.installingModel { ProgressView() }
                    if !model.modelMessage.isEmpty { Text(model.modelMessage).font(.caption).accessibilityIdentifier("modelMessage") }
                }
                #if DEBUG
                Section("Prototyp-Test") { Toggle("Feste Antwort ohne Spracherkennung", isOn: $model.fixedAnswer) }
                #endif
            }
            .scrollContentBackground(.hidden)
            .background(VoicePalette.background)
            .navigationTitle("Einstellungen")
            .sheet(isPresented: $accountShown) { LibrarySyncSheet() }
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Fertig") { dismiss() } } }
            .task { await model.refreshModels() }
            .fileImporter(isPresented: $importing, allowedContentTypes: [.data]) { result in
                if case .success(let url) = result { model.installModel(url) }
            }
        }
    }
    private func modelRow(_ item: InstalledModel) -> some View {
        let record = downloads.records[item.id]
        let busy = record?.busy == true
        return VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 8) {
                VStack(alignment: .leading, spacing: 3) {
                    Text(item.model.label).font(.subheadline.weight(.medium))
                    Text(ByteCountFormatter.string(fromByteCount: item.model.bytes, countStyle: .file) + (item.installed ? " · Installiert" : ""))
                        .font(.caption2).foregroundStyle(VoicePalette.secondaryText)
                }
                Spacer(minLength: 4)
                if busy {
                    Button("Download abbrechen", systemImage: "xmark.circle") { downloads.cancel(item.model) }
                        .labelStyle(.iconOnly).buttonStyle(.borderless).frame(minWidth: 44, minHeight: 44)
                        .accessibilityIdentifier("cancel-download-" + item.id)
                } else if item.installed {
                    Image(systemName: "checkmark.circle.fill").foregroundStyle(VoicePalette.accent).frame(width: 44)
                        .accessibilityIdentifier("installed-" + item.id).accessibilityLabel("Installiert")
                } else {
                    Button(item.model.label + " herunterladen", systemImage: "arrow.down.circle") { model.downloadModel(item.model) }
                        .labelStyle(.iconOnly).buttonStyle(.borderless).frame(minWidth: 44, minHeight: 44)
                        .disabled(model.installingModel).accessibilityIdentifier("download-" + item.id)
                }
            }
            if let record {
                if record.phase == .downloading {
                    ProgressView(value: min(1, max(0, Double(record.bytes) / Double(item.model.bytes))))
                    Text(record.message + " · " + ByteCountFormatter.string(fromByteCount: record.bytes, countStyle: .file) + " / " + ByteCountFormatter.string(fromByteCount: item.model.bytes, countStyle: .file))
                        .font(.caption2).foregroundStyle(VoicePalette.secondaryText).accessibilityIdentifier("download-status-" + item.id)
                        .accessibilityValue(record.debugDownloadState)
                } else {
                    HStack(spacing: 6) {
                        if record.phase == .verifying { ProgressView().controlSize(.small) }
                        Text(record.message).font(.caption2).foregroundStyle(VoicePalette.secondaryText)
                            .accessibilityIdentifier("download-status-" + item.id)
                    }
                }
            }
        }
    }
}
