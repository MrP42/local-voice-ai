// ... (Zeile 59)
        case .normal: "Normal"
        case .long: "Lang"
        }
    }
}

/// Graue Denk-Anzeige unter der letzten Antwort (statt fester Floskeln): `active` solange noch gedacht wird (animierte Anzeige),
/// `steps` die Schritte in Reihenfolge, `draft` der gestreamte Rohtext des Denkers (leer, solange keiner kommt). Gehört zur Anfrage, die
/// zuletzt festgeschrieben wurde; der letzte Stand bleibt (inaktiv) stehen, bis die nächste Anfrage festgeschrieben wird. Nichts davon
/// wird gespeichert oder protokolliert.
struct AssistantThinking: Equatable {
    /// `true`: Es wird noch gedacht (animierte Anzeige).
    var active: Bool
    /// Schritte in Reihenfolge.
    var steps: [String]
    /// Gestreamter Rohtext des Denkers (`""`, solange keiner da ist).
    var draft: String
// ... (Zeile 175)
///
/// Eine Anfrage, die bei bestehendem Auftrag beginnt, trägt `pending` und lässt `thinking` beim Auftrag (`ownsThinking`).
private final class AssistantRun {
    /// Ein empfangenes `sentence`-Ereignis; seine Stelle in `sentences` ist die Nummer für die Satzspur im Protokoll.
    struct Sentence {
        let text: String
        let speech: String
        let status: AssistantSentenceStatus
        let sources: [AssistantPassage]
        /// Wörtlicher Auszug (mit Anführungszeichen und Quellzeile anzeigen).
        let quote: Bool
        /// Freigabe-Generation des Ereignisses; vor Anzeige und Audiostart gegen die aktuelle geprüft.
        let generation: Int
    }

    /// Ein empfangenes `progress`-Ereignis. `before`: Zahl der Sätze, die schon da waren, als es kam; es gilt vor dem Satz mit dieser
    /// Nummer (so bleibt die Reihenfolge von Sätzen und Fortschritt erhalten, auch wenn Vorarbeit gepuffert war).
// ... (Zeile 209)
    /// Begrüßung des Assistenten (lva#556): ein Lauf ohne Modell, ohne Frage und ohne Verlaufsbeitrag; `text` ist dann leer.
    let greeting: String?
    var isGreeting: Bool { greeting != nil }
    var task: Task<Void, Never>?
    var committed = false
    var abandoned = false
    var cancelled = false
    var completed = false
    var sources: [AssistantPassage]?
    var sentences: [Sentence] = []
    var answer: AssistantAnswer?
    var failure: AssistantFailure?
    /// Der Strom ist zu Ende (`done` oder `failed`).
    var finished = false
    var begun = false
    var delivered = 0
    var inputEnded = false
// ... (Zeile 314)
    @Published private(set) var liveParts: [AssistantTurnPart] = []
    @Published private(set) var notice: AssistantNotice?
    /// Zustand der Freigaben, der bestehen bleibt, bis er behoben ist: „Freigaben prüfen“ (Zustandsdatei fehlt oder ungültig, nichts aus
    /// eigenen Inhalten) oder „Freigaben nicht gesichert“ (eine Einschränkung ließ sich nicht dauerhaft sichern).
    @Published private(set) var releaseAlert: AssistantNotice?
    @Published private(set) var modelLabel = "Kein Modell"
    @Published private(set) var isCloud = false
    @Published private(set) var selectedChoice: AssistantModelChoice?
    @Published private(set) var preparing: AssistantSources.Progress?
    /// Messwert: erster Ton in ms ab Äußerungsende.
    @Published private(set) var firstSoundMs: Int?
    @Published private(set) var muted = false
    @Published private(set) var bargeIn = AssistantController.storedBargeIn
    /// Sprechpause (Äußerungsende nach Inhalt, gestreckt oder gekürzt); wirkt auf die Richtlinie.
    @Published private(set) var pause = AssistantController.storedPause
    /// Antwortstil: `natural` (frei formuliert, Suche im Hintergrund) oder `verbatim` (nur wörtliche Auszüge). Wirkt ab der nächsten
    /// Anfrage; die Sitzung wird dazu neu aufgebaut, sobald nichts läuft. Ist ein Assistent außer „Alles“ gewählt, ist es sein Stil
    /// (`syncBehavior`), sonst die Einstellung des Nutzers; ebenso `pause` und `bargeIn`.
    @Published private(set) var style = AssistantController.storedStyle
    /// Die Antwort wird zurückgehalten, weil der Nutzer spricht, und kommt nicht weiter: Hinweis mit „Antwort jetzt hören“
    /// (`releaseHold()`), bei `recognition` auch „Verwerfen“ (`discardHeldAnswer()`). `nil`, solange nichts hängt.
    @Published private(set) var holdNotice: AssistantHoldNotice?
    /// Graue Denk-Anzeige der zuletzt festgeschriebenen Anfrage (Schritte, Rohtext des Denkers). `nil`: nichts zu zeigen (keine Anfrage
    /// seit Beginn des Gesprächs, Abbruch ohne Schritt, Runde ohne Suche, Freigabe entzogen).
    @Published private(set) var thinking: AssistantThinking?
    /// Der Suchauftrag im Hintergrund (Frage und Zwischensatz), solange er nicht nachgereicht ist und der Vordergrund ihn nicht selbst
    /// zeigt; sonst `nil`. Die Denk-Anzeige (`thinking`) gehört dann ihm. Ans Ende der Anzeige, nach der laufenden Antwort.
    @Published private(set) var backgroundTurn: AssistantBackgroundTurn?
    @Published private(set) var running = false
    @Published private(set) var loading = false
    /// Bereiche, die der Assistent im aktuellen Modus (lokal oder Cloud) nutzen darf.
    @Published private(set) var areas: Set<AssistantArea> = []
    /// Der Assistent, mit dem die laufende Sitzung gebaut ist (lva#556); `nil` bei „Alles“ (das Gespräch läuft wie bisher).
    @Published private(set) var activeProfile: AssistantProfile?
    /// Kontexte dieses Gesprächs (lva#557): angehängte Inhalte und der Schalter „Nur aus diesen Inhalten antworten“. Nur für dieses
    /// Gespräch; liegen neben dem Verlauf (`kontexte.json`), nicht im Profil. Ein neues Gespräch und ein anderer Assistent leeren sie.
    @Published private(set) var conversationContexts = AssistantConversationContexts.empty
    /// Verfügbarkeit der Kontexte (Assistent und Gespräch) gegen den Index; Schlüssel `AssistantContextChip.key`. Ein fehlender Eintrag
    /// heißt „noch nicht bekannt“ (Index im Aufbau) und zählt als verfügbar.
    @Published private(set) var contextAvailability: [String: AssistantContextAvailability] = [:]
    /// Die Begrüßung des Assistenten am Beginn des Gesprächs, wie sie angezeigt wird (Kennzeichnung „Begrüßung“). Kein Beitrag im Verlauf:
    /// Sie wird nicht gespeichert und kommt nie in den Prompt; ein neues Gespräch löscht sie.
    @Published private(set) var greeting: String?
    /// „Anhören“ im Editor läuft (`previewSpeech`).
    @Published private(set) var previewing = false
// ... (Zeile 374)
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
    private var auditFailureShown = false
    /// Änderungen der Freigabe (Bereiche, Zustimmung) laufen nacheinander (Controller; der Kern reiht seine Sicherungsfolgen zusätzlich selbst).
    private var areaChain: Task<Void, Never>?
    private var grantingConsent = false
    private let hub = AssistantSources.shared
    private let profiles = AssistantProfiles.shared
    private var engine = AssistantEngine.unavailable("")
    private var session: AssistantSession?
    private var policy = DuplexTurnPolicy()
    /// Die laufende Antwort. Solange eine läuft, fordert der Hörer bei Stille den Abschluss der Erkennung an (`catchUpOnSilence`).
    private var current: AssistantRun? {
        didSet {
            listener.catchUpOnSilence = current != nil
// ... (Zeile 419)
    private var saveChain: Task<Void, Never>?
    private var teardownTask: Task<Void, Never>?
    private var generation = 0
    private var opened = false
    private var starting = false
    private var historyLoaded = false
    private var origin = ProcessInfo.processInfo.systemUptime
    private var lastSilenceMs = 0
    /// Zeitpunkt (ms seit Gesprächsbeginn) der zuletzt gemeldeten Stille `lastSilenceMs`.
    private var lastSilenceAtMs = 0
    /// Eine Unterbrechung steht aus: die nächste Frage trägt `afterInterruption`.
    private var interruptedPending = false
    private var userMuted = false
    private var autoMuted = false
    private var retryText: String?
    private var consentContinuation: CheckedContinuation<Bool, Never>?
    /// „Neues Gespräch“: angefordert und in der Kette erledigt. Solange beides nicht gleich ist, schreiben ältere Aufträge
// ... (Zeile 441)
    /// Sprecher vergisst das Halten bei `begin()`/`stop()`; die Steuerung setzt es nach `begin()` wieder (`deliver`).
    private var holdActive = false
    /// Stil und Assistent, mit denen die laufende Sitzung gebaut ist (ihre Konfiguration ist unveränderlich); weicht das von `wantedSetup`
    /// ab, wird sie neu gebaut. `profile == nil`: „Alles“.
    private struct SessionSetup: Equatable {
        var style: AssistantStyle
        var profile: AssistantProfile?
        /// Verknüpfte Kontexte des Assistenten und des Gesprächs (lva#557); `nil`: kein Filter. Eine Änderung baut die Sitzung neu.
        var scope: AssistantScope?
    }
    private var appliedSetup = SessionSetup(style: AssistantController.storedStyle, profile: nil, scope: nil)
    /// Die Sitzung passt nicht zum gewählten Assistenten oder Stil: Bis zum Tausch geht KEINE neue Anfrage an das Modell (sie liefe mit
    /// Rolle und Wissensbereichen des alten Assistenten). Ohne Sitzung gibt es nichts zu tauschen.
    private var setupIsStale: Bool { session != nil && appliedSetup != wantedSetup }
    /// Die Schranke vor der Sitzung (lva#565): hält Anfragen zurück, solange `setupIsStale` gilt oder ein Tausch läuft, betreibt den Tausch
    /// bis er gelungen ist und sendet das Zurückgehaltene danach (`startHeld`). Kern und Tests: `AssistantSetupGate`.
    private lazy var gate = AssistantSetupGate<AssistantHeldRequest>(
// ... (Zeile 584)
        areas = Set(AssistantArea.allCases)
        running = true
        guard Self.demoThinking else {
            phase = .listening
            return
        }
        var parts: [AssistantTurnPart] = []
        AssistantTurnPart.append(to: &parts, text: "Dazu sehe ich in deiner Notiz zur Gartenplanung nach.", status: .conversational,
                                 quote: false, sources: [])
        currentUser = "Was stand in meiner Notiz zur Gartenplanung?"
        liveParts = parts
        thinking = AssistantThinking(active: true,
                                     steps: ["Suche in deinen Inhalten: „gartenplanung notiz“",
                                             "2 Auszüge: Gartenplanung 2026, Einkaufsliste Beet"],
                                     draft: "Du wolltest im März die Hochbeete")
        phase = .thinking
    }
// ... (Zeile 603)
    /// `--assistant-demo-greeting` die aufgelöste Begrüßung als angezeigter Beitrag. Es gibt keine Sitzung, die umzubauen wäre.
    private func showDemoAssistant() {
        let behavior = behaviorValues()
        style = behavior.style
        pause = behavior.pause
        bargeIn = behavior.bargeIn
        activeProfile = profiles.isEverything || Self.demoContextPicker ? nil : profiles.active
        if Self.demoContexts || Self.demoContextPicker {
            conversationContexts = Self.demoConversationContexts
            refreshContextAvailability()
        }
        guard Self.demoGreeting, let profile = activeProfile else { return }
        let spoken = AssistantProfileText.spokenGreeting(profile, values: AssistantPlaceholderValues(date: Date(), name: nil))
        greeting = spoken.isEmpty ? nil : spoken.text
    }

    /// Kontexte des Gesprächs in den Beispielzuständen: ein Buch (im Index) und eine Notiz, die es nicht mehr gibt.
    private static var demoConversationContexts: AssistantConversationContexts {
        var contexts = AssistantConversationContexts()
        contexts.add(kind: .book, id: "demo-buch", title: "Beispielbuch")
        if !demoContextPicker { contexts.add(kind: .voiceNote, id: "demo-geloescht", title: "Sprachnotiz Gartenplanung (gelöscht)") }
        return contexts
    }

    /// Ein gespeicherter Block der Beispielrunde (`isBlock: true`: ganz, unverändert, zitierbar).
    private static func demoBlock(_ area: AssistantArea, _ id: String, _ title: String, _ locator: String, _ text: String) -> AssistantPassage {
        AssistantPassage(area: area, itemId: id, title: title, locator: locator, text: text, score: 1, isBlock: true, quotable: true, raw: text)
// ... (Zeile 636)
        let book = "Anna übernimmt die Planung und stimmt sich jede Woche mit dem Team ab."
        let book2 = "Die Abnahme der ersten Stufe ist für das Frühjahr vorgesehen.\nDie zweite Stufe folgt im Herbst, sobald das Budget freigegeben ist."
        let talk = "Das Budget für Projekt Nordlicht wurde auf zwei Etappen verteilt."
        let p1 = demoBlock(.books, "demo-buch", "Beispielbuch", "S. 12", book)
        let p2 = demoBlock(.books, "demo-buch", "Beispielbuch", "S. 14", book2)
        let p3 = demoBlock(.transcripts, "demo-besprechung", "Besprechung Nordlicht", "00:14:03", talk)
        let fixed = AssistantGrounding.fixedSentence(allowUnsourced: false, hint: AssistantUnsourcedConsent.isReleased)
        var parts: [AssistantTurnPart] = []
        AssistantTurnPart.append(to: &parts, text: book, status: .grounded, quote: true, sources: [p1])
        AssistantTurnPart.append(to: &parts, text: book2, status: .grounded, quote: true, sources: [p2])
        AssistantTurnPart.append(to: &parts, text: talk, status: .grounded, quote: true, sources: [p3])
        AssistantTurnPart.append(to: &parts, text: fixed, status: .neutral, quote: false, sources: [])
        return [
            AssistantTurn(user: "Wie steht es um die Planung und das Budget?", assistant: [book, book2, talk, fixed].joined(separator: " "),
                          sources: [p1, p2, p3], parts: parts, model: "Beispiel", round: .data),
        ]
    }

    /// Beispielrunde „unterbrochen“ (`--assistant-demo-interrupted`): Der erste Auszug wurde ganz gesprochen und steht mit seiner
    /// Quellzeile im Beitrag; der zweite wurde unterbrochen und steht GAR NICHT darin (ganz oder gar nicht, nie gekürzt). Die
    /// Unterbrechung zeigt die Ansicht als eigene Zeile unter dem Beitrag, nie im Text des Auszugs.
    private static var demoInterruptedTurns: [AssistantTurn] {
        let quote = "Anna übernimmt die Planung und stimmt sich jede Woche mit dem Team ab."
        let passage = demoBlock(.books, "demo-buch", "Beispielbuch", "S. 12", quote)
        return [
            AssistantTurn(user: "Wer übernimmt die Planung und wie geht es weiter?", assistant: quote, interrupted: true, sources: [passage],
                          parts: [AssistantTurnPart(text: quote, unsourced: false, quote: true, source: passage.excerptLine)],
                          model: "Beispiel", round: .data),
        ]
    }

    /// Beispielrunde „ältere Beiträge“ (`--assistant-demo-legacy`): ein Beitrag ohne gespeicherte Einheiten (Text ohne Marke), einer
    /// mit einem Zitat ohne Quellzeile und ein gültiger. Gezeigt wird nur der gültige; die beiden anderen fallen beim Laden heraus
    /// (`AssistantTurn.admitted`) und erscheinen nirgends, weder als Text noch als „Quelle nicht gespeichert“.
    private static var demoLegacyTurns: [AssistantTurn] {
        let quote = "Anna übernimmt die Planung und stimmt sich jede Woche mit dem Team ab."
        let passage = demoBlock(.books, "demo-buch", "Beispielbuch", "S. 12", quote)
        let old = "Dieser ältere Beitrag ohne gespeicherte Marke darf nie erscheinen."
        let unsourcedQuote = "Dieses ältere Zitat ohne Quellzeile darf nie erscheinen."
        return [
            AssistantTurn(user: "Ältere Frage ohne Marke", assistant: old, sources: [passage], model: "Beispiel", round: .data),
            AssistantTurn(user: "Ältere Frage mit Zitat ohne Quelle", assistant: unsourcedQuote,
                          parts: [AssistantTurnPart(text: unsourcedQuote, unsourced: false, quote: true)], model: "Beispiel", round: .data),
            AssistantTurn(user: "Was steht im Beispielbuch über die Planung?", assistant: quote, sources: [passage],
                          parts: [AssistantTurnPart(text: quote, unsourced: false, quote: true, source: passage.excerptLine)],
                          model: "Beispiel", round: .data),
        ]
    }

    /// So steht der Beitrag nach einer echten Antwort im Verlauf: ein wörtlicher Auszug (ganzer Block) mit Quellzeile (Datenrunde).
    /// Die hörbare Ansage („Wörtlicher Auszug aus ‚Beispielbuch‘:“) gehört nicht zum Text und erscheint in der Ansicht nie; sichtbar
    /// ist die Quellzeile „Wörtlicher Auszug aus Beispielbuch · S. 12“. Eine Runde ohne Quelle gibt es nicht (der freie Modus ist
    /// abgeschaltet), also auch keine Beispielrunde dazu.
    private static var demoTurns: [AssistantTurn] {
        let quote = "Anna übernimmt die Planung und stimmt sich jede Woche mit dem Team ab."
        let passage = demoBlock(.books, "demo-buch", "Beispielbuch", "S. 12", quote)
        return [
            AssistantTurn(user: "Was steht im Beispielbuch über die Planung?", assistant: quote, sources: [passage],
                          parts: [AssistantTurnPart(text: quote, unsourced: false, quote: true, source: passage.excerptLine)],
                          model: "Beispiel", round: .data),
        ]
    }
    #endif

    // MARK: Start und Ende

// ... (Zeile 722)
        hub.open()   // Klasse B: der Bestand gilt als nicht aktuell, bis ein Durchgang nach diesem Moment endet; die Meldung stößt ihn an
        if !historyLoaded {
            historyLoaded = true
            // Beiträge aus Runden ohne Quelle sind bei abgeschaltetem freien Modus nie sichtbar und nie im Prompt; die Datei bleibt
            // bis zum nächsten Speichern unberührt, dann fehlen sie (`persist` schreibt, was angezeigt wird).
            turns = AssistantTurn.admitted(store.load(), released: AssistantUnsourcedConsent.isReleased)
            // Die Kontexte des Gesprächs überleben den Neustart zusammen mit dem Verlauf.
            // Die Verfügbarkeit folgt, sobald die Bereiche feststehen (`adopt` setzt `areas`).
            conversationContexts = contextStore.load()
        }

        var built = await AssistantEngine.make(choice: explicit)
        guard mine == generation else { built.llama?.release(); return }
        var declined = false
        if let target = built.target, !AssistantConsent.isGranted(target, areas: AssistantAreaSettings.areas(cloud: true)) {
            let via = await consentSession(for: built)
            guard mine == generation else { built.llama?.release(); return }
// ... (Zeile 902)
        return gemma.hasModel ? gemma : apple
    }

    /// Eine Sitzung für das neue Cloud-Ziel, über die die Zustimmung läuft, BEVOR das Modell übernommen ist (Klasse A: die Erteilung
    /// geht durch den Kern: Zeile „beabsichtigt“, Zustandsdatei, erst dann wirksam, Zeile „wirksam“). Sie wird nicht übernommen; die
    /// übernommene Sitzung liest die Zustimmung danach aus der Zustandsdatei. `nil` ohne Modell.
    private func consentSession(for built: AssistantEngine) async -> AssistantSession? {
        guard let model = built.model, let target = built.target else { return nil }
        let kn = await hub.knowledge(cloud: true, areas: AssistantAreaSettings.areas(cloud: true))
        return AssistantSession(model: model, knowledge: kn, config: built.sessionConfig(style: style), audit: audit, cloudConsent: false,
                                releaseStore: releaseStore, cloudTarget: target.id)
    }

    /// Modell, Wissen und Sitzung übernehmen; der Verlauf bleibt. Bereiche und Zustimmung kommen aus der Zustandsdatei (über die
    /// Sitzung); ist sie gesperrt, sind beide leer.
    private func adopt(_ built: AssistantEngine) async {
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
                                        cloudConsent: false, releaseStore: releaseStore, cloudTarget: built.target?.id)
            observeRelease(of: next)
            speaker.gate = next.playbackGate
            session = next
            appliedSetup = setup
            activeProfile = setup.profile
            // Ein Lesen für Bereiche und Zustimmung (nicht mehrere Lesungen, zwischen denen sich der Stand ändern kann).
// ... (Zeile 1047)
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
                                    audit: audit, cloudConsent: false, releaseStore: releaseStore, cloudTarget: built.target?.id)
        observeRelease(of: next)
        speaker.gate = next.playbackGate
        session = next
        appliedSetup = setup
        activeProfile = setup.profile
        areas = next.effectiveAreas
// ... (Zeile 1165)
        let session = self.session
        areas = next
        let pending = session?.applyAreas(next, cloudConsent: target.map { AssistantConsent.isGranted($0, areas: next) })
        // Ein Bereich, aus dem die laufende Antwort Auszüge hat, wird entzogen: wartende Sätze werden nicht mehr gesprochen.
        let removed = previous.subtracting(next)
        // Titel und Rohtext aus einem entzogenen Bereich bleiben nicht stehen (die Denk-Anzeige kennt die Herkunft nicht: ganz weg).
        if !removed.isEmpty { thinking = nil }
        // Die Auszüge der Vordergrund-Antwort und die des Suchauftrags: beide enden, wenn ihr Bereich entzogen wird.
        let touched = [current, job].contains { run in run?.sources?.contains(where: { removed.contains($0.area) }) == true }
        if touched { stopForRevocation("Antwort angehalten: Ein Bereich wurde abgeschaltet.") }
        inAreaChain { [weak self] in
            guard let self else { return }
            let effective = await self.settleAreas(pending, session: session, cloud: cloud, wanted: next)
            if self.session === session { self.areas = effective }
            self.refreshReleaseAlert()
            guard let target, session != nil, !AssistantConsent.isGranted(target, areas: effective) else { return }
            // Mehr Bereiche als zugestimmt: fragen, sonst zurück. Die Frage wartet auf den Nutzer und gehört deshalb NICHT in die
// ... (Zeile 1268)
        case .normal: pause = .normal
        case .long: pause = .long
        }
        return (behavior.style == .natural ? .natural : .verbatim, pause, behavior.interruptible)
    }

    /// Der gewählte Assistent samt Stil; `profile == nil` bei „Alles“. Daran misst sich, ob die Sitzung neu gebaut werden muss.
    private var wantedSetup: SessionSetup {
        SessionSetup(style: style, profile: wantedProfile, scope: wantedScope)
    }

    /// Gleicht Stil, Sprechpause und „Beim Antworten zuhören“ mit dem gewählten Assistenten ab (wie ihre Setter, aber ohne etwas zu
    /// speichern: Die Einstellungen des Nutzers bleiben, wie sie sind, und gelten wieder bei „Alles“). Die Sitzung wird neu gebaut,
    /// sobald nichts läuft (`refreshSessionStyle`).
    private func syncBehavior() {
        let wanted = behaviorValues()
        if wanted.pause != pause {
// ... (Zeile 1339)
    }

    // MARK: Verknüpfte Inhalte (lva#557)

    /// Der Assistent, der gerade gewählt ist (`nil` bei „Alles“), wie ihn die nächste Sitzung bekommt.
    private var wantedProfile: AssistantProfile? { profiles.isEverything ? nil : profiles.active }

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
        var out: [AssistantContextChip] = []
        for entry in shownContexts {
            let chip = AssistantContextChip(context: entry.context, fromAssistant: entry.fromAssistant, availability: availability(of: entry.context))
            if seen.insert(chip.id).inserted { out.append(chip) }
        }
        return out
    }

    private func availability(of context: AssistantProfile.Context) -> AssistantContextAvailability {
        if AssistantScope.area(of: context.kind) == nil { return .unsupported }
        return contextAvailability[AssistantContextChip.key(context)] ?? .available
    }

    /// Ein Satz zur Wirkung der Kontexte über der Chip-Zeile; `nil` ohne Wirkung.
    var contextModeLine: String? {
        switch wantedScope?.mode {
        case .only: "Antworten kommen nur aus diesen Inhalten."
        case .first: "Diese Inhalte haben Vorrang."
        case nil: nil
        }
    }

    /// Die Inhalte, die das Anhänge-Blatt anbietet: alles im Index der Bereiche `areas` (nutzbar = freigegeben und vom Assistenten
    /// gewollt), je Bereich neueste zuerst. Nur Verweise: Kennung, Titel, Art.
// ... (Zeile 1389)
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
// ... (Zeile 1408)
            guard hub.version > 0, hub.progress == nil else { return [:] }
            items = await indexedItems(areas: areas)
        }
        #else
        guard hub.version > 0, hub.progress == nil else { return [:] }
        let items = await indexedItems(areas: areas)
        #endif
        var out: [String: AssistantContextAvailability] = [:]
        for context in contexts { out[AssistantContextChip.key(context)] = AssistantScope.availability(of: context, in: items) }
        return out
    }

    /// Stößt die Berechnung der Verfügbarkeit an (bei geänderten Kontexten, Bereichen, Assistent und fertigem Index); frühere Läufe enden.
    func refreshContextAvailability() {
        contextRefresh?.cancel()
        let contexts = shownContexts.map(\.context)
        guard !contexts.isEmpty else {
// ... (Zeile 1431)
            guard !Task.isCancelled else { return }
            self.contextAvailability = map
        }
    }

    /// Übernimmt die Auswahl des Anhänge-Blatts: Abgewählte, die das Blatt angeboten hat, fallen weg; Gewählte kommen dazu; was das
    /// Blatt nicht anbot (zum Beispiel ein verwaister Verweis), bleibt. Der Schalter setzt für dieses Gespräch den Modus `nur`.
    func applyAttachment(_ selection: AssistantContextSelection) {
        var next = conversationContexts
        let chosenKeys = Set(selection.chosen.map(\.key))
        for stored in conversationContexts.contexts {
            guard let context = stored.context else { continue }
            let key = AssistantContextChip.key(context)
            if selection.offered.contains(key), !chosenKeys.contains(key) { next.remove(kind: context.kind, id: context.id) }
        }
        for candidate in selection.chosen { next.add(kind: candidate.kind, id: candidate.itemId, title: candidate.title) }
        next.onlyFromThese = selection.onlyFromThese
        setConversationContexts(next)
    }

    func removeConversationContext(kind: AssistantProfile.Context.Kind, id: String) {
        var next = conversationContexts
        next.remove(kind: kind, id: id)
        setConversationContexts(next)
    }

    /// Kontexte des Gesprächs ändern: anzeigen, sichern (neben dem Verlauf), Verfügbarkeit neu rechnen, Sitzung neu bauen, sobald nichts läuft.
    private func setConversationContexts(_ next: AssistantConversationContexts) {
        guard next != conversationContexts else { return }
        conversationContexts = next
        persistContexts()
        refreshContextAvailability()
        refreshSessionStyle()
    }

    /// Neues Gespräch und anderer Assistent: die Kontexte des Gesprächs sind weg (Anzeige und Datei, in der Reihenfolge des Speicherns).
    private func resetConversationContexts() {
        let changed = conversationContexts != .empty
        conversationContexts = .empty
        deleteStoredContexts()
        guard changed else { return }
        refreshContextAvailability()
        refreshSessionStyle()
    }

    private func persistContexts() {
        #if DEBUG
        guard !Self.demoQuote else { return }
        #endif
        let store = contextStore
        let value = conversationContexts
        let previous = saveChain
        saveChain = Task { [weak self] in
            await previous?.value
            let ok = await Task.detached(priority: .utility) { (try? store.save(value)) != nil }.value
            if !ok { self?.notice = AssistantNotice(text: "Die angehängten Inhalte konnten nicht gespeichert werden.", action: nil) }
        }
    }

// ... (Zeile 1710)
    /// Sitzung leeren, Anzeige leeren, Datei über `saveChain` löschen. Frühere Aufträge der Kette (Abbruch, Abschluss) sehen
    /// `clearRequested != clearDone` und bringen den alten Verlauf nicht zurück.
    func newConversation(greet: Bool = true) {
        clearRequested += 1
        greeting = nil
        greeted = false
        // Kontexte des Gesprächs gelten nur für dieses Gespräch: weg, in Anzeige und Datei (die Sitzung wird mit dem Ende der Antwort
        // ohne sie neu gebaut, `refreshSessionStyle`).
        resetConversationContexts()
        // Das alte Gespräch endet mit allem, was darin noch wartete (die Eingabe gehörte zu ihm).
        dropHeldInput()
        if current != nil { cancelAnswer(merge: true) }
        cancelJob()
        mergePrefix = ""
        discardSpeculation()
        listener.consumeUtterance()
        clearLive()
// ... (Zeile 1926)
            discardSpeculation()
            guard session != nil else {
                notice = noModelNotice()
                policy.reset()
                return
            }
            run = makeRun(text: text, afterInterruption: afterInterruption)
        }
        // Ende der Äußerung = Beginn der zuletzt gemeldeten Stille. Das `commit` kann der Meldung folgen (klingt bei der Unterbrechung noch
        // eine Einheit, kommt es erst mit `unitEnded`): `nowMs - lastSilenceMs` ginge dann zu spät an und verkürzte die Messung.
        run.endedAtMs = max(0, lastSilenceAtMs - lastSilenceMs)
        beginAnswer(run)
    }

    /// „Stopp“ (auch „Verwerfen“): Die Richtlinie liefert vorher `cancelAnswer(merge: false)`. Danach läuft nichts wieder an: Sprecher
    /// nicht mehr gehalten und leer (`stop()`), die Antwort abgeschlossen (verspätete Ergebnisse und Sätze werden nicht mehr
    /// ausgegeben), kein `releaseAnswer` mehr, keine neue Anfrage.
// ... (Zeile 2216)
        if !bargeIn { autoMuted = true; updateMute() }
        deliver(run)
    }

    // MARK: Strom

    private func receive(_ event: AssistantEvent, for run: AssistantRun) {
        switch event {
        case .sources(_, let generation, let list):
            run.generation = run.generation ?? generation
            run.sources = list
        case .sentence(_, let generation, let text, let speech, let status, let covering, let quote):
            run.generation = run.generation ?? generation
            run.sentences.append(.init(text: text, speech: speech, status: status, sources: covering, quote: quote, generation: generation))
        case .progress(_, let generation, let progress):
            // Wie ein Satz gepuffert: Angezeigt wird erst in `deliver`, nur für den festgeschriebenen Lauf und nur bei gültiger Generation.
            run.generation = run.generation ?? generation
            run.bufferProgress(progress, generation: generation)
        case .done(_, let answer):
            run.answer = answer
            run.finished = true
        case .failed(_, let failure):
// ... (Zeile 2444)
    /// Zuordnung steht im Kern (`AssistantTurnPart.append`), dieselbe wie beim Beitrag im Verlauf. Verworfene Sätze und Ansagen
    /// kommen nie hierher.
    private func showLive(_ sentence: AssistantRun.Sentence, of run: AssistantRun) {
        // Die Begrüßung steht nicht unter den Abschnitten der Antwort, sondern für sich am Anfang des Gesprächs (`greeting`).
        if run.isGreeting {
            greeting = sentence.text
            return
        }
        AssistantTurnPart.append(to: &liveParts, text: sentence.text, status: sentence.status, quote: sentence.quote, sources: sentence.sources)
    }

    // MARK: Denk-Anzeige

    /// Wendet den gepufferten Fortschritt an, der vor dem Satz mit der Nummer `sentenceIndex` kam (`Int.max`: allen Rest). Nur für den
    /// festgeschriebenen, laufenden Lauf (`deliver`). Ein Ereignis einer verworfenen Generation zeigt nichts: Vorprüfung an der
    /// Wiedergabesperre der Sitzung (wie vor dem Start eines Satzes; der Widerruf selbst läuft über `releaseBumped` und den nächsten
    /// Satz). Ohne Sitzung zeigt nichts.
// ... (Zeile 2686)
        // Ein Ergebnis unter dem alten Stand wird nicht mehr nachgereicht (der Tausch beendet den Auftrag).
        guard !setupIsStale else { return }
        guard run.finished || run.sentences.count > run.tailCount else { return }
        guard foregroundIsQuiet else { return }
        promote(run)
    }

    /// Vordergrund frei: keine Vorarbeit, keine offene Äußerung (kein Text, nichts zum Ergänzen, Erkennung eingeholt) und seit
    /// mindestens `promoteQuietMs` still. Die Stille ist die zuletzt gemeldete, fortgeschrieben bis jetzt.
    private var foregroundIsQuiet: Bool {
        guard speculation == nil, mergePrefix.isEmpty, liveStable.isEmpty, liveVolatile.isEmpty, recognitionCaughtUp, !autoMuted,
              consentRequest == nil else { return false }
        return lastSilenceMs + max(0, nowMs - lastSilenceAtMs) >= Self.promoteQuietMs
    }

    /// Nachreichen: Der Auftrag wird die laufende Antwort. Sie erscheint als KI-Antwort am Ende der Anzeige (mit dem Zwischensatz davor),
    /// die Richtlinie kennt sie als nachgereicht (`detached`: Nutzersprache wird nie mit der letzten Äußerung zusammengeführt). Die
// ... (Zeile 2808)
    private func sentenceStarted(_ text: String) {
        guard let run = current, run.startMs.count < run.enqueued.count else { return }
        let at = nowMs
        run.startMs.append(at)
        perform(policy.feed(.sentenceSpoken(text: text, startedAtMs: at, endedAtMs: nil)))
    }

    /// Die Stimme meldet nur, was wirklich erklang; ein Satz bei hängendem Audio oder Abbruch fehlt. Das Ende gehört
    /// deshalb immer zum zuletzt begonnenen Satz (die Stimme spricht nacheinander), nicht zum nächsten in der Zählung.
    private func sentenceFinished(_ text: String) {
        guard let run = current, let last = run.startMs.indices.last else { return }
        let index = run.enqueued[last]
        guard run.finishedSpeaking.last != index else { return }
        run.finishedSpeaking.append(index)
        // Eine Ansage („Wörtlicher Auszug aus …“) ist kein fertiger Antwortsatz: sonst gälte ein Dazwischenreden schon als Unterbrechung.
        guard run.sentences[index].status != .announcement else { return }
        perform(policy.feed(.sentenceSpoken(text: text, startedAtMs: run.startMs[last], endedAtMs: nowMs)))