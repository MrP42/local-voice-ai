// ... (Zeile 1)
import SwiftUI
import UIKit
import Combine

// Gesprächsmodus „Sprechen“ (Paket A): Steuerung. Verbindet das durchgehende Zuhören (`AssistantListener`), die
// Entscheidungslogik für Vollduplex (`DuplexTurnPolicy`, Kern), die Antwort (`AssistantSession`, Kern) und die Stimme
// (`BookTalkSpeaker` im Gesprächsmodus). Muster wie `BookTalkController`: Vordergrundregel, Token/Generationen gegen
// verspätete Rückrufe, eine Kette für Abbruch und Verlauf, VoiceOver-Ansagen nur bei Zustandswechseln.
//
// Ablauf einer Äußerung: Pegel und Erkenner melden Sprache, Text und Stille. Die Policy entscheidet:
// - `speculate`: Antwort schon vorbereiten (lokale Modelle), gepuffert, nichts wird gesprochen;
// - `commit`: die Äußerung gilt; eine passende Vorarbeit wird übernommen, sonst beginnt eine neue Anfrage;
// - `cancelAnswer`: der Nutzer redet in die Antwort; vor dem ersten Ton wird ergänzt (`merge`),
// ... (Zeile 72)
    /// Schritte in Reihenfolge.
    var steps: [String]
    /// Gestreamter Rohtext des Denkers (`""`, solange keiner da ist).
    var draft: String
}

extension AssistantThinking {
    /// Höchstens so viele Titel nennt der Schritt „Auszüge gefunden“.
    private static let shownTitles = 4

    /// Der Schritt in Worten zu einem Fortschritt des Kerns; `nil`, wenn er keinen Schritt ergibt (`.speaker`, `.draft`, `.abandon`).
    static func step(for progress: AssistantProgress) -> String? {
        switch progress {
        case .speaker, .draft, .abandon:
            return nil
        case .searching(let query):
            return query.isEmpty ? "Suche in deinen Inhalten." : "Suche in deinen Inhalten: „\(query)“"
        case .found(let titles):
            guard !titles.isEmpty else { return "Nichts gefunden." }
            let noun = titles.count == 1 ? "1 Auszug" : "\(titles.count) Auszüge"
            let shown = titles.prefix(shownTitles).joined(separator: ", ")
            return "\(noun): \(shown)\(titles.count > shownTitles ? ", …" : "")"
        case .composing:
            return "Formuliere die Antwort."
        }
    }
}

/// Der Suchauftrag im Hintergrund, solange er noch nicht nachgereicht ist: seine Frage und die schon gesprochenen Sätze davor
/// (Zwischensatz des Sprechers). Er gehört ans ENDE der Anzeige (nach `turns` und der laufenden Antwort), die Denk-Anzeige
// ... (Zeile 370)
        #if DEBUG
        if Self.demoReady || Self.demoThinking || Self.demoAssistant { return true }
        #endif
        return session != nil
    }

    // MARK: Intern

    private let listener = AssistantListener()
    private let speaker = BookTalkSpeaker()
    private let store = AssistantHistoryStore(directory: AssistantHistoryStore.standardDirectory())
    /// Kontexte des Gesprächs: eigene Datei im selben Verzeichnis wie der Verlauf.
    private let contextStore = AssistantConversationContextStore(directory: AssistantHistoryStore.standardDirectory())
    private var contextRefresh: Task<Void, Never>?
    private let audit = AssistantReleaseFiles.audit
    /// Die Zustandsdatei der Freigaben (Kern): einzige Quelle des Stands beim Start.
    private var releaseStore: AssistantReleaseStore { AssistantReleaseFiles.store }
// ... (Zeile 770)
        clearHold()
        // Eine geänderte Sprechpause, die noch aussteht, gilt ab diesem Gespräch (`rebuildPolicy` setzt den Zustand ohnehin zurück).
        if policyStale { rebuildPolicy() } else { policy.reset() }
        prewarmModel()
        speaker.voiceID = VoiceModel.shared.selectedVoiceID
        speaker.conversationMode = true
        speaker.prepare()
        do {
            let knowledge = await hub.knowledge(cloud: false, areas: areas)
            let items = await knowledge.indexedItems(areas: areas)
            guard mine == generation else { throw CancellationError() }
            try await listener.start(
                languageCode: nil,
                contextualStrings: AssistantVocabulary.contextualStrings(items: items)
            )
        } catch is CancellationError {
            // Abbruch durch `end()`/`suspend()` (Generation weitergezählt, Zustand dort zurückgesetzt) oder durch die Aufgabe selbst.
            if mine == generation { speaker.conversationMode = false; finishStart(mine) }
            return
        } catch {
            guard mine == generation else { return }
            speaker.conversationMode = false
            notice = AssistantNotice(text: error.localizedDescription, action: .retryStart)
// ... (Zeile 907)
        return gemma.hasModel ? gemma : apple
    }

    /// Eine Sitzung für das neue Cloud-Ziel, über die die Zustimmung läuft, BEVOR das Modell übernommen ist (Klasse A: die Erteilung
    /// geht durch den Kern: Zeile „beabsichtigt“, Zustandsdatei, erst dann wirksam, Zeile „wirksam“). Sie wird nicht übernommen; die
    /// übernommene Sitzung liest die Zustimmung danach aus der Zustandsdatei. `nil` ohne Modell.
    private func consentSession(for built: AssistantEngine) async -> AssistantSession? {
        guard let model = built.model, let target = built.target else { return nil }
        let kn = await hub.knowledge(cloud: true, areas: AssistantAreaSettings.areas(cloud: true))
        return AssistantSession(model: model, knowledge: kn, config: built.sessionConfig(style: style), audit: audit, cloudConsent: false,
                                releaseStore: releaseStore, cloudTarget: target.id,
                                lastOpenedBookId: {
                                    await MainActor.run { LibraryPlayback.shared.book?.id }
                                })
    }

    /// Modell, Wissen und Sitzung übernehmen; der Verlauf bleibt. Bereiche und Zustimmung kommen aus der Zustandsdatei (über die
    /// Sitzung); ist sie gesperrt, sind beide leer.
// ... (Zeile 926)
        let previous = engine
        engine = built
        if previous.llama !== built.llama { previous.llama?.release() }
        modelLabel = built.label
        isCloud = built.isCloud
        selectedChoice = built.choice
        let active = AssistantAreaSettings.areas(cloud: built.isCloud)
        areas = active
        let kn = await hub.knowledge(cloud: built.isCloud, areas: active)
        let stored = AssistantTurn.admitted(await session?.history ?? turns, released: AssistantUnsourcedConsent.isReleased)
        // Nach dem letzten Wartepunkt: steht „Neues Gespräch“ noch aus, kommt der alte Verlauf nicht in die neue Sitzung.
        let history = clearRequested == clearDone ? stored : []
        session?.setReleaseObserver(nil)
        if let model = built.model {
            // Die Zustimmung zum Cloud-Ziel kommt aus der Zustandsdatei (für lokale Modelle ohne Belang). Der Kern lässt ein
            // Cloud-Modell ohne Zustimmung gar nicht erst laufen (`consentRequired`).
            // Nach dem letzten Wartepunkt: Stil und Assistent stehen jetzt fest und gehören zusammen in die Sitzung.
            let setup = wantedSetup
            let next = AssistantSession(model: model, knowledge: kn.withCeiling(setup.profile?.areaCeiling).withScope(setup.scope),
                                        config: built.sessionConfig(style: setup.style, profile: setup.profile), history: history, audit: audit,
                                        cloudConsent: false, releaseStore: releaseStore,
                                        cloudTarget: built.target?.id,
                                        lastOpenedBookId: {
                                            await MainActor.run { LibraryPlayback.shared.book?.id }
                                        })
            observeRelease(of: next)
            speaker.gate = next.playbackGate
// ... (Zeile 1059)
        guard appliedSetup != wantedSetup else { return .installed }
        discardSpeculation()
        // Andere verknüpfte Inhalte (lva#557) zählen wie andere Vorgaben: nichts mehr mit dem alten Filter.
        if appliedSetup.profile != wantedSetup.profile || appliedSetup.scope != wantedSetup.scope { endAnswerAndJob() } else { cancelJob() }
        if gate.heldCount > 0 { showHeld() }   // das Beenden setzt die Phase zurück; die wartende Frage bleibt sichtbar
        let built = engine
        let waiting = chain
        await waiting?.value
        let knowledge = await hub.knowledge(cloud: built.isCloud, areas: AssistantAreaSettings.areas(cloud: built.isCloud))
        let stored = AssistantTurn.admitted(await old.history, released: AssistantUnsourcedConsent.isReleased)
        // Vorarbeit, die sich beim Warten ergeben hat (kommt nicht vor, solange `gate` hält), gehört zur alten Sitzung.
        discardSpeculation()
        let decision = AssistantSwapPlan.decide(.init(
            sessionUnchanged: session === old, chainUnchanged: chain == waiting, clearSettled: clearRequested == clearDone,
            answerRunning: current != nil, jobRunning: job != nil, consentOpen: consentRequest != nil))
        switch decision {
        case .retryNow: return .retryNow
        case .busy: return .busy
        case .install: break
        }
        old.setReleaseObserver(nil)
        let setup = wantedSetup
        let next = AssistantSession(model: model, knowledge: knowledge.withCeiling(setup.profile?.areaCeiling).withScope(setup.scope),
                                    config: built.sessionConfig(style: setup.style, profile: setup.profile), history: stored,
                                    audit: audit, cloudConsent: false, releaseStore: releaseStore,
                                    cloudTarget: built.target?.id,
                                    lastOpenedBookId: {
                                        await MainActor.run { LibraryPlayback.shared.book?.id }
                                    })
        observeRelease(of: next)
        speaker.gate = next.playbackGate
// ... (Zeile 1362)
    /// Der wirksame Scope des Gesprächs (Assistent und Gespräch zusammen); `nil`: kein Filter.
    private var wantedScope: AssistantScope? { AssistantScope.effective(profile: wantedProfile, conversation: conversationContexts) }

    /// Kontexte, die gerade wirken oder angezeigt werden: die des Assistenten (nur, wenn sein Modus sie wirken lässt; bei „Alles“
    /// haben sie keine Wirkung) und die des Gesprächs.
    private var shownContexts: [(context: AssistantProfile.Context, fromAssistant: Bool)] {
        var out: [(context: AssistantProfile.Context, fromAssistant: Bool)] = []
        if let profile = wantedProfile, profile.effectiveContextMode != .all {
            out += profile.knowledge.contexts.map { (context: $0, fromAssistant: true) }
        }
        out += conversationContexts.contexts.compactMap { stored in stored.context.map { (context: $0, fromAssistant: false) } }
        return out
    }

    /// Die Chips der Chip-Zeile: zuerst die des Assistenten (nicht entfernbar), dann die des Gesprächs. Ohne Kontexte keine.
    var contextChips: [AssistantContextChip] {
        var seen = Set<String>()
// ... (Zeile 1403)
    func contextCandidates(areas: Set<AssistantArea>) async -> [AssistantContextCandidate] {
        #if DEBUG
        if Self.demoQuote { return AssistantContextCandidate.demo.filter { areas.contains($0.area) } }
        #endif
        let items = await indexedItems(areas: areas)
        return items.compactMap { AssistantContextCandidate(item: $0) }
    }

    private func indexedItems(areas: Set<AssistantArea>) async -> [AssistantItem] {
        guard !areas.isEmpty else { return [] }
        let knowledge = await hub.knowledge(cloud: isCloud, areas: areas)
        return await knowledge.indexedItems(areas: areas)
    }

    /// Verfügbarkeit je Kontext gegen den Index der Bereiche `areas`; leer, solange der Index noch aufgebaut wird (dann zählt alles als
    /// verfügbar, statt fälschlich „nicht mehr verfügbar“ zu zeigen).
    func availabilityMap(of contexts: [AssistantProfile.Context], areas: Set<AssistantArea>) async -> [String: AssistantContextAvailability] {
        guard !contexts.isEmpty else { return [:] }
        #if DEBUG
        let items: [AssistantItem]
        if Self.demoQuote { items = AssistantContextCandidate.demoItems } else {
            guard hub.version > 0, hub.progress == nil else { return [:] }
            items = await indexedItems(areas: areas)
        }
        #else
        guard hub.version > 0, hub.progress == nil else { return [:] }
        let items = await indexedItems(areas: areas)
        #endif
// ... (Zeile 1810)

    private func overflow(_ count: Int) {
        overflowCount = count
        guard !overflowShown else { return }
        overflowShown = true
        notice = AssistantNotice(text: "Die Spracherkennung kommt nicht hinterher; es können Wörter fehlen.", action: nil)
    }

    private func listenerInterrupted(_ why: AssistantListener.Interruption) {
        guard running else { return }
        suspend(why.message, action: .resume)
    }

    private func clearLive() {
        liveStable = ""
        liveVolatile = ""
    }
// ... (Zeile 2508)
            return
        case .abandon:
            // Der Nutzer will den offenen Suchauftrag nicht mehr (Sprecher der Zwischenanfrage): abbrechen und verwerfen.
            if let open = job, open !== run { cancelJob() }
            return
        case .searching(let query):
            run.thinkingWaitsForFinal = true
            beginSearchJob(run, query: query)
        case .found(let titles):
            if titles.isEmpty { run.thinkingWaitsForFinal = false }
        case .composing:
            run.thinkingWaitsForFinal = false
        case .draft(let text):
            guard ownsThinking(run), var state = thinking, state.draft != text else { return }
            state.draft = text
            thinking = state
            return
        }
// ... (Zeile 2979)
        }
    }

    /// Klasse der ersten Einheit: Vorlage (fester Satz, Gruß, Uhrzeit) und freier Satz ohne Inhalte des Nutzers gelten als `template`;
    /// Auszug, Bestandsangabe, Satz ohne Quelle, Zusammenfassung und jede Ansage (davor folgt ein Abruf) als `content`.
    private static func latencyClass(of status: AssistantSentenceStatus) -> AssistantLatencyUnitClass {
        switch status {
        case .neutral, .conversational: .template
        case .grounded, .inventory, .unsourced, .summarized, .announcement: .content
        }
    }

    // MARK: Verlauf

    /// Nach dem Eintrag in den Verlauf: Anzeige auf den Stand der Sitzung setzen. Die Live-Anzeige der Anfrage bleibt
    /// stehen, wenn sie noch gebraucht wird (Fehler ohne gesprochene Sätze: „Erneut senden“).
    private func refreshTurns(after run: AssistantRun, keepLive: Bool) async {
