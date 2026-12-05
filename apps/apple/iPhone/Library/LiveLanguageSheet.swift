import SwiftUI
import Translation

// Live-Übersetzung im Blatt „Sprache“ (lva#358, Spez §3, §5, §6). Kein eigenes Menü: Die Live-Sprachen stehen im
// selben Blatt wie die Sprachfassungen (`LanguageSourceSheet`, Chip „DE ▾“ und Knopf „Sprache“), damit es nur
// einen Ort für die Sprache gibt.

/// Kennzeichnung (Spez §6) und Unterlauf-Hinweis mit „Original weiterlesen“ (Spez §4).
struct LiveStatusLine: View {
    @ObservedObject var playback = LibraryPlayback.shared

    var body: some View {
        if let target = playback.liveTarget {
            switch playback.liveState {
            case .stalled(let reason):
                HStack(spacing: 8) {
                    Image(systemName: "exclamationmark.triangle").foregroundStyle(.orange)
                    Text(reason).font(.caption).lineLimit(2).minimumScaleFactor(0.8)
                    Spacer(minLength: 0)
                    Button("Original weiterlesen") { playback.continueOriginal() }
                        .font(.caption.weight(.semibold)).frame(minHeight: 44)
                }
                .accessibilityElement(children: .combine)
            default:
                HStack(spacing: 6) {
                    Image(systemName: "translate")
                    Text(playback.liveState == .waiting ? "Übersetzung lädt …"
                         : "Live übersetzt in \(LiveLanguages.name(target)) · auf dem iPhone")
                        .lineLimit(1).minimumScaleFactor(0.7)
                    Spacer(minLength: 0)
                }
                .font(.caption).foregroundStyle(VoicePalette.secondaryText)
                .accessibilityElement(children: .combine)
                .accessibilityShowsLargeContentViewer()
            }
        }
    }
}

/// Kennzeichnung für maschinell übersetzten Text auf dunklem Grund (Mini-Player, Spez §6); im Player steht sie in
/// `LiveStatusLine`.
struct LiveBadge: View {
    var body: some View {
        Label("Live übersetzt · auf dem iPhone", systemImage: "translate")
            .font(.caption2.weight(.semibold)).lineLimit(1).minimumScaleFactor(0.7)
            .foregroundStyle(.white.opacity(0.85))
            .accessibilityShowsLargeContentViewer { Label("Live übersetzt · auf dem iPhone", systemImage: "translate") }
    }
}

/// Zustand der Live-Auswahl. Liegt beim Blatt, damit `.task` und `.translationTask` genau einmal an der `List`
/// hängen (an einer `Section` verteilten sie sich auf die Zeilen und rissen beim Scrollen ab).
@MainActor final class LiveLanguageModel: ObservableObject {
    @Published var states: [String: LiveLanguageState] = [:]
    @Published var loading: String?
    @Published var download: TranslationSession.Configuration?
    @Published var message: String?
    @Published private var supportedCodes: [String] = []
    private var languagesLoaded = false
    private var choice = LanguageDownloadChoice()
    private var downloadGeneration = 0
    private var refreshGeneration = 0
    private let playback = LibraryPlayback.shared

    /// Live geht nur mit Text des offenen Buchs (Quellsprache bekannt, Absätze geladen).
    static var offered: Bool { LibraryPlayback.shared.liveSource != nil }

    var offeredLanguages: [(code: String, name: String)] {
        LiveLanguageCatalog.offered(supportedCodes: supportedCodes, locale: .current)
    }

    /// Einmal je Blatt laden; bis zur Antwort gilt die feste Rückfallliste.
    func loadLanguages() async {
        guard !languagesLoaded else { return }
        languagesLoaded = true
        supportedCodes = await LiveTranslationSupport.supportedLanguageCodes()
        await refresh()
    }

    /// Alle Live-Sprachen außer der Buchsprache. Sprachen mit eigener Fassung bleiben wählbar (Spez §5); die Fassung
    /// steht oben und ist vorgewählt.
    func languages() -> [(code: String, name: String)] {
        let source = playback.liveSource.map(LiveLanguageCatalog.liveCode)
        return offeredLanguages.filter { $0.code != source }
    }

    func refresh() async {
        guard let source = playback.liveSource else { return }
        refreshGeneration += 1
        let generation = refreshGeneration
        let codes = languages().map(\.code)
        let fresh = await withTaskGroup(of: (String, LiveLanguageState).self) { group in
            for code in codes {
                group.addTask {
                    (code, await LiveTranslationSupport.state(from: source, to: code))
                }
            }
            var result: [String: LiveLanguageState] = [:]
            for await (code, state) in group { result[code] = state }
            return result
        }
        guard !Task.isCancelled, playback.liveSource == source,
              generation == refreshGeneration else { return }
        if states != fresh { states = fresh }
    }

    /// `true`, wenn gleich umgestellt wurde (Blatt schließen); sonst läuft das Laden des Pakets.
    func choose(_ code: String) -> Bool {
        let state = states[code] ?? .unknown
        let action = choice.choose(
            code, installed: state == .installed,
            downloadable: state == .downloadable && playback.liveSource != nil
        )
        // Erneute Tipps verändern weder Konfiguration noch sichtbaren Ladestatus.
        if case .none = action { return false }
        message = nil
        switch action {
        case .apply(let code): apply(code); return true
        case .download(let code):
            guard let source = playback.liveSource else { return false }
            downloadGeneration += 1
            loading = code
            download = TranslationSession.Configuration(source: LiveTranslationSupport.language(source),
                                                        target: LiveTranslationSupport.language(code))
            return false
        case .none, .unavailable: return false
        }
    }

    /// Nur für fehlende Pakete: Systemblatt mit Zustimmung, dann laden (Spez §3). `true`, wenn danach live.
    func finishDownload(_ session: TranslationSession) async -> Bool {
        guard let code = loading else { return false }
        let generation = downloadGeneration
        let source = playback.liveSource
        var failureMessage: String?
        do {
            try await TranslationPreparation(session: session).prepare()
            failureMessage = "Das Sprachpaket fehlt noch. Bitte erneut versuchen."
        } catch {
            // Getrennte Fehlerpfade (Spez §3): abgelehnt, kein Netz, sonst Paketstatus neu lesen.
            switch LiveLoadFailure.classify(error) {
            case .declined:
                failureMessage = "Laden abgelehnt. Die Sprache bleibt ungeladen."
            case .offline:
                failureMessage = "Zum Laden ist eine Verbindung nötig. Bitte erneut versuchen."
            case .other: failureMessage = "Laden fehlgeschlagen. Bitte erneut versuchen."
            }
        }
        guard generation == downloadGeneration, !Task.isCancelled else { return false }
        guard playback.liveSource == source else { close(); return false }
        await refresh()
        guard generation == downloadGeneration, !Task.isCancelled else { return false }
        guard playback.liveSource == source else { close(); return false }
        let pending = choice.pendingChoice
        let installed = Set(states.compactMap { $0.value == .installed ? $0.key : nil })
        let action = choice.finished(installed: installed)
        loading = nil
        download = nil
        switch action {
        case .apply(let wanted):
            apply(wanted)
            return true
        case .unavailable(let wanted):
            if pending != nil {
                message = "\(LiveLanguages.name(wanted)) ist noch nicht installiert. "
                    + "Bitte erneut wählen."
            } else if states[code] == .unsupported {
                message = "Diese Sprache ist auf diesem iPhone nicht verfügbar."
            } else {
                message = failureMessage
            }
        case .none, .download: break
        }
        return false
    }

    func close() {
        downloadGeneration += 1
        refreshGeneration += 1
        choice.close()
        loading = nil
        download = nil
    }

    /// Aus dem Hörbuch: an derselben Stelle zur Vorlesestimme wechseln, dann live (Spez §5).
    private func apply(_ code: String) {
        if playback.source == .audiobook { playback.switchSource(to: .voice) }
        playback.setLive(code)
    }
}

/// Abschnitte „Buchsprache“ (nur ohne Angabe am Buch) und „Live übersetzen“ für das Blatt „Sprache“.
/// `editionLanguages`: Sprachen, die das Buch als eigene Fassung hat; die Fassung steht oben und ist vorgewählt,
/// live bleibt wählbar (Spez §5). Pakete laden nur auf ausdrücklichen Tipp (Systemzustimmung).
struct LiveLanguageSections: View {
    @ObservedObject var model: LiveLanguageModel
    var editionLanguages: Set<String> = []
    @ObservedObject var playback = LibraryPlayback.shared
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        content.onDisappear { model.close() }
    }

    @ViewBuilder private var content: some View {
        if LiveLanguageModel.offered {
            sourceSection
            Section {
                ForEach(model.languages(), id: \.code) { lang in
                    let state = model.states[lang.code] ?? .unknown
                    Button { if model.choose(lang.code) { dismiss() } } label: {
                        row(title: lang.name, detail: detail(lang.code, state, edition: editionLanguages.contains(lang.code)),
                            selected: playback.liveTarget == lang.code)
                    }
                    .buttonStyle(.plain)
                    .disabled(state == .unsupported || !playback.liveSourceConfirmed)
                    .accessibilityHint("Liest das Buch live in dieser Sprache vor, die Stelle im Buch bleibt")
                }
            } header: {
                Text("Live übersetzen")
                    .task { await model.loadLanguages() }
            } footer: {
                VStack(alignment: .leading, spacing: 6) {
                    if let message = model.message { Text(message).foregroundStyle(.orange) }
                    Text("Liest die gewählte Fassung in einer anderen Sprache vor. Übersetzt wird auf dem iPhone, nur die gerade gelesene Stelle mit kurzem Vorlauf, ohne Kosten. Apple kann Nutzungs- und Leistungsdaten ohne Textinhalt erheben. Maschinelle Übersetzung, Fehler sind möglich. Zurück zum Original: oben die aktuelle Sprache antippen.")
                }
            }
        }
    }

    /// Buchsprache: erkannte Sprache erst bestätigen, dann ist Live wählbar (Spez §3). Angabe am Buch gilt ohne Frage.
    @ViewBuilder private var sourceSection: some View {
        if !playback.liveSourceDeclared, let source = playback.liveSource {
            Section {
                HStack {
                    Text(playback.liveSourceConfirmed ? "Buchsprache: \(LiveLanguages.name(source))"
                                                      : "Buchsprache erkannt: \(LiveLanguages.name(source)). Stimmt das?")
                        .foregroundStyle(VoicePalette.text)
                    Spacer(minLength: 8)
                    Menu("Ändern") {
                        ForEach(model.offeredLanguages, id: \.code) { lang in
                            Button(lang.name) { model.message = nil; playback.confirmLiveSource(lang.code) }
                        }
                    }
                    .frame(minHeight: 44)
                    .accessibilityHint("Andere Sprache als Buchsprache festlegen")
                }
                if !playback.liveSourceConfirmed {
                    Button("Ja, stimmt") { playback.confirmLiveSource(source) }
                        .frame(minHeight: 44)
                }
            } header: {
                Text("Buchsprache")
            } footer: {
                if !playback.liveSourceConfirmed {
                    Text("Aus dem Text erkannt. Bitte bestätigen, bevor live übersetzt wird.")
                }
            }
        }
    }

    private func row(title: String, detail: String?, selected: Bool) -> some View {
        HStack(spacing: 12) {
            Image(systemName: "checkmark").font(.body.weight(.semibold)).frame(width: 22)
                .opacity(selected ? 1 : 0).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.body)
                Text(detail ?? "Live übersetzt").font(.footnote).foregroundStyle(VoicePalette.secondaryText)
            }
            Spacer(minLength: 0)
        }
        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
    }

    private func detail(_ code: String, _ state: LiveLanguageState, edition: Bool) -> String? {
        if model.loading == code { return "Live · Sprachpaket wird geladen …" }
        switch state {
        case .installed: return edition ? "Live übersetzt · eigene Fassung steht oben" : nil
        case .downloadable: return "Live · Antippen lädt das Sprachpaket"
        case .unsupported: return "Live · auf diesem iPhone nicht verfügbar"
        case .unknown: return "Live · wird geprüft …"
        }
    }
}

/// Only this call uses the session: one handoff to the nonisolated async API, never shared or reused.
private struct TranslationPreparation: @unchecked Sendable {
    let session: TranslationSession

    func prepare() async throws {
        try await session.prepareTranslation()
    }
}
