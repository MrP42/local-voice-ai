// ... (Zeile 1)
import Foundation

// Gesprächsmodus „Sprechen“ (Paket K, erweitert in Paket A um „Antworten ohne Quelle“, E4.2a, und um Quellblöcke, E4.2b):
// Ablauf einer Antwort.
// Protokollzeilen `state` (beim Anlegen der Sitzung) und `start` (vor dem Abruf) → Abruf (mit den Bereichen aus EINEM Lesen von
// Generation und Freigabezustand) → Rundenart (`AssistantContext`, Zeile `round`) → Zeile `areas`, Ereignis `sources` →
// Modellstrom → Satztrenner (nur ganze Sätze, Reste ohne Satzzeichen werden verworfen) → Prüfung (`AssistantGrounding.judge`) →
// `sentence`-Ereignisse → `done`. Muster: `BookTalkSession` (Strom, Abbruch, Wächter). Mehrere Anfragen dürfen gleichzeitig
// laufen (Vorarbeit und Abbruch); keine schreibt in den Verlauf, das macht allein `commit`.
//
// Zwei Kanäle je Runde:
// - DATENRUNDE (Standard, mit und ohne Opt-in): Das Modell wählt, das System gibt aus. Je vollständigem Modellsatz rastet der
// ... (Zeile 41)
// wenn ihre Startzeile mehrfach in der Datei steht (Doppel statt Verlust; der Leser faltet, das Öffnen schließt je Kennung einmal).

/// Ein ausgegebener Satz (ohne Ansagen) mit Einordnung und Quellen, für `commit`.
struct AssistantEmitted: Sendable, Equatable {
    let text: String
    let status: AssistantSentenceStatus
    let sources: [AssistantPassage]
    let quote: Bool
    /// Schrittnummer der Einheit im Protokoll (0: unbekannt, nur Tests).
    var step = 0

    /// Die Einheit trägt im Verlauf ihre vollständige Marke: ein Zitat mit seiner Quelle, sonst Kennzeichnung oder „ohne Quelle“.
    var isRepresentable: Bool {
        AssistantTurnPart(text: text, unsourced: status == .unsourced, quote: quote,
                          source: quote ? sources.first?.excerptLine : nil,
                          note: AssistantTurnPart.note(for: status, quote: quote)).isMarked
    }
}

/// Was eine Anfrage hervorgebracht hat; `commit` macht daraus den Beitrag und die Schlusszeilen des Protokolls. Die Satzspur
/// steht nicht hier, sondern Zeile für Zeile im Journal.
// ... (Zeile 76)
    /// Die Journalzeile `start` ist geschrieben (vom Erzeuger bestätigt; nach dem Schließen der Anfrage bleibt es `false`, auch wenn die
    /// Zeile noch landet: dann gilt `startQueued` und das Ergebnis des Schreibers).
    var journaled = false
    /// Runde 11, V1: Der Erzeuger hat seine Zeile `start` eingereiht (im Abschnitt der Ordnung, vor dem Schließen). Der Abschluss
    /// schreibt dann keine zweite, sondern wartet auf diese.
    var startQueued = false
    var used: [AssistantPassage] = []
    var sentences: [AssistantEmitted] = []
    /// Schrittnummern ALLER ausgegebenen Einheiten (auch Ansagen) in der Reihenfolge der Ausgabe: Grundlage der Ergebniszeile des
    /// Verlaufs je Einheit.
    var outputSteps: [Int] = []
    var counts = AssistantSentenceCounts()
    /// Bereiche der Bestandsangaben (gehen mit ins Protokoll).
// ... (Zeile 451)
    }

    /// Gibt eine Einheit aus. Reihenfolge (Schreibfolge E4.2b): Einordnung (`step`) einreihen, dauerhaft schreiben lassen (das
    /// deckt auch die Ergebniszeilen der vorigen Einheiten und jeden früheren Fehler der Anfrage), erst dann den Ausgabe-Commit
    /// prüfen und senden. Misslingt das Schreiben, wird die Einheit NICHT ausgegeben. Ist die Anfrage geschlossen (ihr Abschluss hat
    /// begonnen), geht nichts hinaus und es entsteht keine Zeile mehr (Runde 10, L2): `.revoked`.
    func emit(_ text: String, speech: String, status: AssistantSentenceStatus, sources: [AssistantPassage] = [],
              quote: Bool = false) async -> Delivery {
        let announcement = status == .announcement
        guard let n = step(AssistantTraceVerdict(status: status)) else { return .revoked }
        if let journal, await journal.waitUntilWritten(request: rid) != nil {
            // Nichts wurde ausgegeben: das Ergebnis ist „verworfen“, nicht „unbekannt“.
            enqueueNotEmitted(n)
// ... (Zeile 477)
        }
        await index.reach(rid, .beforeSend)
        let gen = generation
        // Das Senden prüft IM Lock die Generation, den Lebenslauf (offen?) und den Schreibfehler; Zeile und Buchführung der gesendeten
        // Einheit entstehen im selben Lock: Eine gesendete Einheit steht damit immer vor der Schlusszeile und im Stand des Abschlusses.
        let sent = output.deliver(.sentence(requestId: rid, generation: gen, text: text, speech: speech, status: status,
                                            sources: sources, quote: quote), onResult: { delivered in
            self.journal?.enqueue(self.commitLine(n, AssistantCommitMark(stage: .emit, ok: delivered, generation: gen, failed: !delivered)))
            guard delivered else { return }
            self.state.update { r in
                switch status {
                case .grounded: r.counts.grounded += 1
                case .inventory: r.counts.inventory += 1
// ... (Zeile 491)
                case .neutral: r.counts.neutral += 1
                case .conversational: r.counts.conversational += 1
                case .summarized: r.counts.summarized += 1
                case .announcement: break
                }
                r.outputSteps.append(n)
                if !announcement { r.sentences.append(AssistantEmitted(text: text, status: status, sources: sources, quote: quote, step: n)) }
            }
        }, onStale: { found in
            self.journal?.enqueue(self.commitLine(n, AssistantCommitMark(stage: .emit, ok: false, generation: found)))
        }, onRefused: { why in
            // Ein Schreibfehler zwischen dem Warten und dem Senden (klebrig): nichts geht hinaus. Für eine geschlossene Anfrage keine Zeile.
            guard why == .auditFailed else { return }
// ... (Zeile 567)
    /// Einen ganzen Quellblock mit Vorspann „Wörtlicher Auszug aus ‚Titel‘:“ VOR JEDEM Block (nicht nur beim Quellenwechsel):
    /// Jeder Block ist für sich gekennzeichnet, hörbar und sichtbar. Der Block geht unverändert hinaus.
    func emitQuote(_ q: AssistantGrounding.SourceBlock) async -> Flow {
        // Zweite, unabhängige Prüfung unmittelbar vor der Ausgabe (die erste ist die Auswahl in `Basis`): nur ein ganzer Block einer
        // zitierbaren Quellart, zeichengleich mit dem gespeicherten Text. Erzeugter Text, Mails und Kalendereinträge gehen nie hinaus.
        guard AssistantGrounding.mayOutput(q) else { drop(.notSnapped); return .next }
        let preface = AssistantGrounding.quotePreface(for: q.passage)
        let first = await emit(preface, speech: preface, status: .announcement)
        guard first == .delivered else { return flow(first) }
        // Die Stimme spricht den Block, wie er gespeichert ist (Runde 8, R1): kein `AssistantSpeech.render` (Markdown, Adressen, Emojis,
        // Abkürzungen, Dezimalpunkt) für einen wörtlichen Auszug. Was gesprochen wird, ist der Text, der angezeigt und gespeichert wird.
        let second = await emit(q.text, speech: q.text, status: .grounded, sources: [q.passage], quote: true)
        guard second == .delivered else { return flow(second) }
        taken.insert(q.key)
        quotes += 1
        return quotes >= Self.maxQuotes ? .enough : .next
    }

// ... (Zeile 599)
    }

    /// Prüft einen vollständigen Modellsatz der Allgemeinrunde. Ein Satz ohne Quelle wird zusätzlich gegen die eigenen Inhalte
    /// geprüft: Abruf mit dem Satz als Anfrage (über die Bereiche dieser Anfrage); rastet er an einem Quellblock ein, wird er
    /// verworfen.
    func handleGeneral(_ text: String, speech: String, raw: String, titles: [String], clock: [String],
                       knowledge: AssistantKnowledge) async -> Flow {
        switch AssistantGrounding.judge(text, round: .general, basis: AssistantGrounding.Basis(passages: []), titles: titles,
                                        clock: clock, optIn: optIn, raw: raw) {
        case .template(let t): return flow(await emit(t, speech: t, status: .neutral))
        case .dropped(let reason): drop(reason); return .next
        case .quote: drop(.notSnapped); return .next
        case .unsourced:
            let probed = await knowledge.probe(sentence: text, areas: areas)
            if AssistantGrounding.resemblesOwnContent(text, passages: probed) { drop(.ownData); return .next }
            if !announcedUnsourced {
                let a = AssistantGrounding.unsourcedAnnouncement
                let d = await emit(a, speech: a, status: .announcement)
                guard d == .delivered else { return flow(d) }
                announcedUnsourced = true
            }
// ... (Zeile 700)
    }
}

public actor AssistantSession {
    public static let maxStoredTurns = 200
    /// Höchstens so viele Auszüge je Frage.
    static let passageLimit = 8
    /// Wie lange `commit` auf den geordneten Abschluss eines Laufs wartet (hängendes Modell). Je Sitzung einstellbar (Tests).
    static let defaultCommitWait: Duration = .seconds(2)
    /// Wie viele Endstände unabgeschlossener Läufe gemerkt werden (danach wird der älteste abgemeldet).
    static let maxRemembered = 16

    private enum Outcome: Sendable {
// ... (Zeile 717)
    private struct ActiveRun {
        let stop: @Sendable () -> Void
        let state: RunState
    }

    private let model: any BookTalkModel
    private let knowledge: AssistantKnowledge
    private let config: AssistantConfig
    private let release: AssistantRelease
    private let context: AssistantContext
    private let released: Bool
    private let stepIndex: AssistantStepIndex
    private let commitWait: Duration
// ... (Zeile 749)

    /// Öffentlicher Initializer: Die Freischaltung der Funktion „Antworten ohne Quelle“ ist die Konstante
    /// `AssistantUnsourcedConsent.isReleased` und nicht wählbar. Solange sie `false` ist, verhält sich die Sitzung wie mit
    /// ausgeschaltetem Opt-in: Keine öffentliche Einstellung (Konfiguration `allowUnsourced`, `setAllowUnsourced`, `resumeFree`,
    /// gespeicherte Einwilligung, Verlauf mit einer Runde ohne Quelle) erreicht den freien Zustand.
    /// `cloudConsent`: Zustimmung zum Cloud-Ziel. Ohne sie endet jede Anfrage an ein Cloud-Modell mit `.consentRequired`
    /// (Vorgabe: nein). Die Bereiche kommen aus `knowledge.currentAreas`.
    /// `releaseStore`: die Zustandsdatei der Freigaben (Schreibfolge 8, Klasse A). Mit ihr kommen Bereiche, Opt-in und Cloud-Zustimmung
    /// aus der gültigen Fassung der Datei (`cloudTarget`: Kennung des Cloud-Ziels, für das die Zustimmung gilt), und jede Änderung
    /// wird dort gesichert; ohne sie gelten `knowledge.currentAreas` und `cloudConsent`, und nichts wird gesichert.
    public init(model: any BookTalkModel, knowledge: AssistantKnowledge, config: AssistantConfig, history: [AssistantTurn] = [],
                audit: AssistantAuditLog? = nil, cloudConsent: Bool = false, releaseStore: AssistantReleaseStore? = nil,
                cloudTarget: String? = nil) {
        self.init(model: model, knowledge: knowledge, config: config, history: history, audit: audit,
                  released: AssistantUnsourcedConsent.isReleased, cloudConsent: cloudConsent, releaseStore: releaseStore,
                  cloudTarget: cloudTarget)
    }

    /// Nur für Tests (`@testable`): wählt die Freischaltung, um den freien Modus unabhängig von der Produktkonstante zu prüfen.
    /// Beiträge aus Runden ohne Quelle kommen bei `released == false` gar nicht erst in den Verlauf (`AssistantTurn.admitted`).
    init(model: any BookTalkModel, knowledge: AssistantKnowledge, config: AssistantConfig, history: [AssistantTurn] = [],
         audit: AssistantAuditLog? = nil, released: Bool, cloudConsent: Bool = true, releaseStore: AssistantReleaseStore? = nil,
         cloudTarget: String? = nil, stepIndex: AssistantStepIndex = AssistantStepIndex(),
         commitWait: Duration = AssistantSession.defaultCommitWait) {
        self.stepIndex = stepIndex
        self.commitWait = commitWait
        // Die eine Ordnung dieses Prozesslaufs: mit Speicher die seine (alle Sitzungen und Änderungen ohne Sitzung teilen Lock,
        // Generation, Stand der Klasse A, Epochen, Lauf-Token, Standzeile, Zähler und Reihe), ohne Speicher eine eigene, mit dem Stand
        // aus den Angaben. Die Sitzung hält davon nichts als Kopie: Sie liest ihre Sicht im selben Lesen wie die Generation.
        let clock = releaseStore?.clock ?? AssistantReleaseClock()
        let run = clock.run
        if releaseStore == nil {
            clock.seed(record: AssistantReleaseRecord.seeded(optIn: config.allowUnsourced && released, consentVersion: config.consentVersion,
                                                             areas: knowledge.currentAreas, cloudConsent: cloudConsent, target: cloudTarget),
                       locked: false)
        }
        if let audit { clock.attach(audit: audit) }
        let kind = AssistantModelKind.classify(label: config.modelLabel)
        let release = AssistantRelease(clock: clock, view: AssistantReleaseView(cloud: config.isCloud, target: cloudTarget, released: released),
                                       onIncrease: AssistantReleaseSettler.increaseWriter(audit: audit, clock: clock, cloud: config.isCloud, model: kind))
        let optIn = release.snapshot.optIn
        self.runToken = run
        self.settler = AssistantReleaseSettler(release: release, store: releaseStore, audit: audit, model: kind)
        self.model = model
        self.knowledge = knowledge
        self.config = config
        self.released = released
        self.release = release
        let admitted = AssistantTurn.admitted(history, released: released)
        let kept = admitted.count > Self.maxStoredTurns ? Array(admitted.suffix(Self.maxStoredTurns)) : admitted
        self.context = AssistantContext(optIn: optIn, history: kept)
// ... (Zeile 973)
    @discardableResult
    public nonisolated func contentInstalled(epoch: Int) -> Bool { release.contentInstalled(epoch: epoch) }

    /// Baut den Bestand neu und meldet ihn: ersetzt den Index durch genau diese Dokumente, dann `contentInstalled`.
    @discardableResult
    public func install(_ documents: [AssistantDocument], epoch: Int) async -> Bool {
        await knowledge.install(documents)
        return release.contentInstalled(epoch: epoch)
    }

    /// Der Bestand steht (nicht `stale`).
    public nonisolated var isContentReady: Bool { release.snapshot.corpusReady }

// ... (Zeile 1190)
    /// Cloud-Schutz: Die Beiträge, die als VERLAUF ins Modell dürfen. Lokal alle; bei einem Cloud-Modell nur Beiträge ohne
    /// Quellen oder mit Quellen ausschließlich aus den für die Cloud freigegebenen Bereichen (die Bereiche dieser Anfrage aus
    /// dem Freigabezustand, dieselben wie beim Abruf): Gesprochenes aus einem gesperrten Bereich verlässt das Gerät nicht.
    /// `history` selbst (Anzeige, Datei) bleibt vollständig; die Auswahl gilt je Anfrage und folgt damit jeder Änderung.
    static func promptHistory(_ turns: [AssistantTurn], areas: Set<AssistantArea>?) -> [AssistantTurn] {
        guard let areas else { return turns }
        return turns.filter { turn in turn.sources.allSatisfy { areas.contains($0.area) } }
    }

    /// Die Einheiten, die in den Beitrag kommen (Runde 8, R1): Aus dem Stand der Anfrage ausgewählt, nie aus Text abgeleitet. Ansagen
    /// zählen nicht. Reihenfolge der Ausgabe. Eine Einheit ohne vollständige Marke (ein Zitat ohne Quelle, ein Satz ohne Kennzeichnung)
    /// kommt nicht in den Verlauf: Sie bekäme dort nie eine Ansicht als Auszug oder als Aussage ohne Marke.
    static func units(of record: AssistantRunRecord, spoken: AssistantSpokenUnits, stepIndex: AssistantStepIndex, requestId: String)
// ... (Zeile 1210)
        case .events(let indices):
            let wanted = Set(indices.compactMap { stepIndex.step(requestId, index: $0) })
            return candidates.filter { wanted.contains($0.step) }
        }
    }

    private static func distinct(_ passages: [AssistantPassage]) -> [AssistantPassage] {
        var seen = Set<String>()
        return passages.filter { seen.insert("\($0.area.rawValue)/\($0.itemId)/\($0.locator ?? "")").inserted }
    }

    /// Wartet (begrenzt) auf den geordneten Abschluss des Laufs: erst Abbruch, dann Endstand.
    private func settle(_ requestId: String) async -> RunState? {
        guard let run = active[requestId] else { return forget(requestId) }
        run.state.markCancelled()
// ... (Zeile 1369)
            release.inSection { found in
                enqueueHistoryMarks(requestId: requestId, steps: outputSteps, included: [], generation: found)
            }
        }
        if !text.isEmpty, !units.isEmpty {
            let included = Set(units.compactMap { $0.step > 0 ? $0.step : nil })
            let sources = Self.distinct(units.filter { $0.status.coversSources }.flatMap(\.sources))
            let anyUnsourced = units.contains { $0.status == .unsourced }
            // Abschnitte: IMMER (Runde 8, R1): Jede Einheit trägt ihre Marke (Zitat mit Quellzeile, Kennzeichnung, „Ohne Quelle“), auch ein
            // Beitrag nur aus Sätzen ohne Quelle. Ein Beitrag ohne Abschnitte gibt es nicht; die Ansicht zeigt nie bloßen Text.
            var turnParts: [AssistantTurnPart] = []
            for u in units {
                AssistantTurnPart.append(to: &turnParts, text: u.text, status: u.status, quote: u.quote, sources: u.sources)
            }
            let turn = AssistantTurn(
                user: text, assistant: units.map(\.text).joined(separator: " "), interrupted: interrupted, sources: sources,
                general: sources.isEmpty, unsourced: anyUnsourced, parts: turnParts, model: config.modelLabel, at: Date(),
                round: record.decided ? record.round : nil, style: config.style == .natural ? .natural : nil)
            // Prüfung der Generation, Anhängen und Ergebniszeile im selben Lock wie die Erhöhung der Generation: Ein Widerruf
            // dazwischen ist ausgeschlossen, die Marke trägt genau die geprüfte Generation.
            if !revoked, !record.revoked {
                // Runde 9, S2: Ein Schreibfehler des Protokolls dieser Anfrage ist klebrig und geht vor allem anderen, auch vor dem
                // Beitrag (wie bei Anzeige und Audiostart): Die Prüfung steht IM Lock, vor dem Anhängen. Dann entsteht kein Beitrag; die
// ... (Zeile 1451)
    /// Die Schlusszeile einer Anfrage (ohne `lost`).
    private static func endLine(_ requestId: String, record: AssistantRunRecord, outcome: AssistantAuditEntry.Outcome) -> AssistantJournalLine {
        var end = AssistantJournalLine(.end, req: requestId)
        end.at = Date()
        end.outcome = outcome
        end.level = AssistantAuditLevel.of(record.counts)
        let covering = distinct(record.sentences.filter { $0.status.coversSources }.flatMap(\.sources)).map(\.area)
        end.areas = Set((covering + record.inventoryAreas).map(\.rawValue)).sorted()
        return end
    }

    // MARK: Abbruch

// ... (Zeile 1520)
            let stands = await finishRequest(rid, state: state, user: "", spoken: .nothing, interrupted: true, revoked: false)
            out.yield(.failed(requestId: rid, stands ? .cancelled : .auditUnavailable))
            return
        }
        var runConfig = self.config
        runConfig.allowUnsourced = snapshot.optIn
        let model = self.model, knowledge = self.knowledge, release = self.release, context = self.context
        let audit = self.audit, index = self.stepIndex, canOptIn = self.released, stateLine = self.stateLine, runToken = self.runToken
        let promptHistory = Self.promptHistory(history, areas: allowedAreas)
        let state = RunState(snapshot: snapshot)
        let output = AssistantRunOutput(release: release, generation: snapshot.generation, continuation: out,
                                        gate: AssistantRequestGate(request: rid, index: index, audit: audit))
        let bridges = self.bridges, commitNotes = self.commitNotes
// ... (Zeile 1537)
                                        context: context, state: state, output: output, audit: audit, index: index,
                                        session: self.sessionId, stateLine: stateLine, run: runToken, catchUp: { await self.catchUp() })
            }
            // Stil `natural`: eigener Pfad neben `generate` (Sprecher, Suche, Denker); `verbatim` bleibt der bisherige.
            if runConfig.style == .natural {
                return await Self.generateNatural(
                    request, model: model, knowledge: knowledge, config: runConfig, snapshot: snapshot, release: release,
                    context: context, history: promptHistory, state: state, output: output, audit: audit, index: index,
                    session: self.sessionId, stateLine: stateLine, run: runToken, catchUp: { await self.catchUp() },
                    bridges: bridges, commitNotes: commitNotes)
            }
            return await Self.generate(request, model: model, knowledge: knowledge, config: runConfig, snapshot: snapshot, release: release,
                                       context: context, history: promptHistory, state: state, output: output, audit: audit,
                                       index: index, session: self.sessionId, canOptIn: canOptIn, stateLine: stateLine, run: runToken,
                                       catchUp: { await self.catchUp() })
        }
        active[rid] = ActiveRun(stop: { work.cancel() }, state: state)
        let revoke: @Sendable () -> Void = { state.markRevoked(); work.cancel() }
// ... (Zeile 1585)
        active[rid] = nil

        if let failure {
            output.sendUnchecked(.failed(requestId: rid, failure))
        } else if case .finished(let text, let firstMs, let totalMs, _) = outcome {
            let record = state.snapshot
            let covering = Self.distinct(record.sentences.filter { $0.status.coversSources }.flatMap(\.sources))
            let done = AssistantAnswer(
                text: text, sources: covering, general: covering.isEmpty, firstSentenceMs: firstMs, totalMs: totalMs,
                unsourced: record.counts.unsourced > 0, counts: record.counts, round: record.round, generation: record.generation)
            // Das Senden prüft IM Lock auch den Lebenslauf: Ein später Lauf, dessen Anfrage schon abgeschlossen ist, sendet `done` nicht mehr.
            let sent = output.deliver(.done(requestId: rid, done))
            switch sent.refusal {
            case .auditFailed?:
                // Ein Schreibfehler zwischen dem Warten und dem Senden (klebrig): Auch `done` trägt den Text und geht nicht hinaus.
// ... (Zeile 1700)
        var lines = [round]
        // Der Sprecher (Stil `natural`) hat vor seiner Ausgabe eine Bereichszeile, hier leer: Die Begrüßung nutzt keine Quelle.
        if natural, let areasLine = emitter.areasLine([], force: true) { lines.append(areasLine) }
        if audit != nil { await index.reach(rid, .beforeRound) }
        if let end = ended(await emitter.land(all: lines)) { return end }
        if Task.isCancelled { return .cancelled }
        if let end = await ended(output.deliver(.sources(requestId: rid, generation: snapshot.generation, []))) { return end }
        state.touch()

        let text = greeting.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return await finished() }
        switch await emitter.emit(text, speech: emitter.speech(text), status: .neutral) {
        case .revoked: return .cancelled
        case .failed: return await finished(.auditUnavailable)
        case .limit, .delivered: return await finished()
        }
    }

    private static func generate(
        _ request: AssistantRequest, model: any BookTalkModel, knowledge: AssistantKnowledge, config: AssistantConfig,
        snapshot: AssistantRelease.Snapshot, release: AssistantRelease, context: AssistantContext, history: [AssistantTurn],
        state: RunState, output: AssistantRunOutput, audit: AssistantAuditLog?, index: AssistantStepIndex, session: String,
        canOptIn: Bool, stateLine: AssistantStateLine, run: AssistantRunToken, catchUp: @Sendable () async -> Void
    ) async -> Outcome {
        let rid = request.requestId
        let budget = AssistantPrompt.budget(config: config)
// ... (Zeile 1741)
            switch landing {
            case .stands: nil
            case .closed: .cancelled
            case .failed: fail(.auditUnavailable)
            }
        }
        /// Ergebnis des Sendens von `sources`: `nil`, wenn es hinausging; sonst das Ende des Laufs.
        func ended(_ sent: AssistantDelivery) async -> Outcome? {
            switch sent.refusal {
            case .auditFailed?: return await finished(.auditUnavailable)
            case .closed?: return .cancelled
            case nil: return sent.check.ok ? nil : .cancelled
            }
// ... (Zeile 1773)
            // Nachholen bei jeder Gelegenheit: nicht gesicherte Einschränkung erneut sichern, fehlende Zeilen schreiben.
            await catchUp()
        }
        // Cloud-Ziel ohne Zustimmung (aus dem Stand dieser Anfrage): kein Abruf, kein Modell.
        if config.isCloud, !snapshot.cloudConsent { return fail(.consentRequired) }

        let passages = await knowledge.retrieve(question: request.text, previous: history.last?.user, limit: passageLimit,
                                                maxChars: budget.passages, areas: areas)
        if Task.isCancelled { return .cancelled }
        let titles = await knowledge.inventoryTitles(areas: areas)
        if Task.isCancelled { return .cancelled }
        state.touch()

        // Rundenart über den Datenkontext, vor dem Modellaufruf. Bestandsfragen sind immer Datenrunden.
        let inventoryQuestion = AssistantKnowledge.isInventoryQuestion(request.text)
        let decision = context.decide(question: request.text, titles: titles, passages: passages, optIn: snapshot.optIn,
                                      inventory: inventoryQuestion)
        let kind = decision.kind
        state.update {
            $0.round = kind
            $0.decided = true
            $0.contextBefore = decision.before
// ... (Zeile 1805)
        }

        let now = Date()
        let clockSentences = AssistantGrounding.clockSentences(now: now, timeZone: .current)

        if inventoryQuestion {
            if let end = await ended(output.deliver(.sources(requestId: rid, generation: snapshot.generation, []))) { return end }
            let groups = await knowledge.inventoryGroups(question: request.text, areas: areas)
            if Task.isCancelled { return .cancelled }
            let statements = groups.flatMap(\.statements)
            if statements.isEmpty {
                switch await emitter.emitFixed(optIn: snapshot.optIn) {
                case .revoked: return .cancelled
                case .failed: return await finished(.auditUnavailable)
// ... (Zeile 1845)
            ? AssistantPrompt.dataInstructions(config: config, now: now, timeZone: .current)
            : AssistantPrompt.generalInstructions(config: config, now: now, timeZone: .current)
        // Der Prompt einer Runde ohne Quelle sieht nur Beiträge aus Runden ohne Quelle seit dem letzten `resumeFree`.
        let promptHistory = kind == .data ? history : context.freeHistory(history)
        var scale = 1.0
        var includeHistory = true
        var announcedSources = false
        var retried = false

        while true {
            var prompt: String
            var used: [AssistantPassage] = []
            if kind == .data {
                let built = AssistantPrompt.buildData(question: request.text, afterInterruption: request.afterInterruption, passages: passages,
                                                      history: promptHistory, config: config, passageScale: scale, includeHistory: includeHistory)
                prompt = built.prompt
                used = built.used
            } else {
                prompt = AssistantPrompt.buildGeneral(question: request.text, afterInterruption: request.afterInterruption,
                                                      history: promptHistory, config: config, includeHistory: includeHistory)
            }
            if !announcedSources || used != state.snapshot.used {
                state.update { $0.used = used }
                // Die Bereiche der Auszüge im Prompt stehen fest. Zu JEDEM Modell (lokal wie Cloud) geht der Prompt erst, wenn die
                // Zeile in der Datei steht.
                if let end = ended(await emitter.noteAreas(used.map(\.area))) { return end }
                if Task.isCancelled { return .cancelled }
                if let end = await ended(output.deliver(.sources(requestId: rid, generation: snapshot.generation, used))) { return end }
                announcedSources = true
            }
            let basis = AssistantGrounding.Basis(passages: used)

            var splitter = AssistantSpeech.Splitter(sentencesOnly: true)
            var seen = 0
            var failure: AssistantFailure?
            var flow = RunEmitter.Flow.next

// ... (Zeile 1884)
                    seen += 1
                    let f: RunEmitter.Flow
                    if kind == .data {
                        f = await emitter.handleData(s.text, basis: basis, titles: titles, clock: clockSentences)
                    } else {
                        f = await emitter.handleGeneral(s.text, speech: s.speech, raw: s.raw, titles: titles, clock: clockSentences,
                                                        knowledge: knowledge)
                    }
                    if f != .next { return f }
                    if emitter.reachedLimit { return .limit }
                }
                return .next
            }
// ... (Zeile 1967)
    ///   (nur hier, nur mit `bridge`), Abruf mit kleinem Budget, keine Auszüge → fester Satz; sonst Bereichszeile der verwendeten Auszüge
    ///   und DENKER (`.summarized`, Quellen = genau die Auszüge im Prompt).
    /// Jede Einheit geht über `RunEmitter.emit` (Einordnung dauerhaft, Generationsprüfung, Satzspur). Ein Ereignisstrom
    /// (`AssistantNaturalMailbox`) mit Modellstücken und Weckern, EIN Verbraucher, der nacheinander verarbeitet. Feste Ansagen für eine
    /// langsame Antwort (`AssistantConfig.fillers`) und der Überbrückungssatz (`bridge`) sind standardmäßig aus.
    /// Daneben gehen Fortschrittsereignisse (`AssistantProgress`) an die Denk-Anzeige: nur Anzeige, nie ins Protokoll und nie in den
    /// Verlauf; sie nehmen denselben Weg wie `sources` (Generation, offene Anfrage), nach Abbruch und Widerruf kommt keines mehr.
    /// Offener Suchauftrag (`AssistantRequest.pending`, die Steuerung lässt eine Anfrage in der Datenphase im Hintergrund weiterlaufen und
    /// startet für neue Äußerungen weitere, nebenläufige Anfragen): Er steht NUR im Prompt des Sprechers (`AssistantPrompt.pendingBlock`, nie
    /// bei einem Cloud-Modell) und in der Frage der Datenphase („<Frage des Auftrags> <neue Äußerung>“, `AssistantNatural.dataQuestion`);
    /// nie im Protokoll und nie im Verlauf. Die Steuerzeile `ABBRUCH` des Sprechers wird zu `AssistantProgress.abandon` (nur mit Auftrag).
    private static func generateNatural(
        _ request: AssistantRequest, model: any BookTalkModel, knowledge: AssistantKnowledge, config: AssistantConfig,
        snapshot: AssistantRelease.Snapshot, release: AssistantRelease, context: AssistantContext, history: [AssistantTurn],
        state: RunState, output: AssistantRunOutput, audit: AssistantAuditLog?, index: AssistantStepIndex, session: String,
        stateLine: AssistantStateLine, run: AssistantRunToken, catchUp: @Sendable () async -> Void,
        bridges: AssistantBridgeRotation, commitNotes: AssistantCommitNotes
    ) async -> Outcome {
        let rid = request.requestId
// ... (Zeile 2022)
            switch landing {
            case .stands: nil
            case .closed: .cancelled
            case .failed: fail(.auditUnavailable)
            }
        }
        /// Ergebnis des Sendens von `sources`: `nil`, wenn es hinausging; sonst das Ende des Laufs.
        func ended(_ sent: AssistantDelivery) async -> Outcome? {
            switch sent.refusal {
            case .auditFailed?: return await finished(.auditUnavailable)
            case .closed?: return .cancelled
            case nil: return sent.check.ok ? nil : .cancelled
            }
// ... (Zeile 2113)
            case search(words: String)
            case done(seen: Int, emitted: Int)
            case failed(any Error, seen: Int)
            case abort(Outcome)
        }

        /// Fortschritt für die Denk-Anzeige: nur Anzeige, nie im Protokoll und nie im Verlauf. Er geht durch dasselbe Senden wie `sources`
        /// (Generation, offene Anfrage, kein Schreibfehler): Nach Abbruch und Widerruf kommt keiner mehr.
        func progress(_ p: AssistantProgress) async -> Outcome? {
            await ended(output.deliver(.progress(requestId: rid, generation: snapshot.generation, p)))
        }

        /// Eine Stufe mit freien Sätzen: Satztrenner (nur ganze Sätze), Sätze des Systems und Protokollzeilen werden verworfen, jeder
        /// andere geht mit `status` und `sources` hinaus, höchstens `naturalMaxSentences`. `gated`: der Sprecher; sein Strom wird in
        /// Text und Steuerzeile `SUCHE:` getrennt (`AssistantNatural.SpeakerGate`): Der Text geht als Sätze hinaus, SOBALD sie vollständig
        /// sind (ein Zwischensatz also vor der Steuerzeile), die Steuerzeile nie. `draft`: der Denker; sein Rohtext geht als Fortschritt
        /// `draft` an die Anzeige (höchstens etwa alle 150 ms, am Ende einmal vollständig).
        func runFree(_ stage: Int, status: AssistantSentenceStatus, sources: [AssistantPassage], gated: Bool,
                     draft: Bool = false) async -> FreeStage {
            var gate = AssistantNatural.SpeakerGate()
            var splitter = AssistantSpeech.Splitter(sentencesOnly: true)
            var seen = 0
            var emitted = 0
            var limitHit = false
// ... (Zeile 2145)
                for s in list {
                    seen += 1
                    if AssistantNatural.isSystemOnly(s.text) || AssistantNatural.isProtocolLine(s.text) {
                        emitter.drop(.template)
                        continue
                    }
                    if let end = await ended(await emitter.emit(s.text, speech: s.speech, status: status, sources: sources)) {
                        return .abort(end)
                    }
                    emitted += 1
                    if emitted >= maxSentences, !ignoreLimit {
                        limitHit = true
                        return .stage
// ... (Zeile 2281)
            }
            var round = AssistantJournalLine(.round, req: rid)
            round.round = .general
            round.reason = .naturalTalk
            round.gen = snapshot.generation
            var lines = [round]
            if let areasLine = emitter.areasLine(built.history.flatMap { $0.sources.map(\.area) }, force: true) { lines.append(areasLine) }
            if audit != nil { await index.reach(rid, .beforeRound) }
            if let end = ended(await emitter.land(all: lines)) { return end }
            if Task.isCancelled { return .cancelled }
            if let end = await ended(output.deliver(.sources(requestId: rid, generation: snapshot.generation, []))) { return end }
            state.touch()
            return nil
        }

        func speakerPhase() async -> SpeakerEnd {
            var built = AssistantPrompt.buildSpeaker(question: request.text, afterInterruption: request.afterInterruption,
// ... (Zeile 2300)

            let instructions = AssistantPrompt.speakerInstructions(config: config, now: now, timeZone: .current)
            if let end = await progress(.speaker) { return .end(end) }
            var retried = false
            while true {
                let stage = mailbox.pump(model, instructions: instructions, prompt: built.prompt, maxTokens: config.maxAnswerTokens)
                switch await runFree(stage, status: .conversational, sources: [], gated: true) {
                case .abort(let o):
                    return .end(o)
                case .search(let words):
                    return .search(words)
                case .done(_, let emitted):
                    if Task.isCancelled { return .end(.cancelled) }
// ... (Zeile 2378)
                    decided = true
                    if AssistantNatural.isSystemOnly(sentence.text) || AssistantNatural.isProtocolLine(sentence.text)
                        || AssistantNatural.isFillerInterim(sentence.text) {
                        emitter.drop(.template)
                        continue
                    }
                    if let end = await ended(await emitter.emit(sentence.text, speech: sentence.speech, status: .conversational, sources: [])) {
                        return end
                    }
                    if emitter.reachedLimit { return await finished() }
                }
                return nil
            }
// ... (Zeile 2455)
            if let end = await progress(.found(titles: [])) { return end }
            return await nothingFound()
        }

        /// Der feste Satz der Suche ohne Auszüge (`.neutral`); kein Denker.
        func nothingFound() async -> Outcome {
            if let end = await ended(output.deliver(.sources(requestId: rid, generation: snapshot.generation, []))) { return end }
            let s = AssistantNatural.nothingFoundSentence
            if let end = await ended(await emitter.emit(s, speech: s, status: .neutral)) { return end }
            return await finished()
        }

        /// Phase Daten. Vor dem Abruf steht dauerhaft die Rundenzeile `.data`/`naturalSearch` mit den zulässigen Abrufbereichen (dem Stand
// ... (Zeile 2482)
            if Task.isCancelled { return .cancelled }
            if let end = await progress(.searching(query: words.isEmpty ? question : words)) { return end }
            if config.bridge {
                let text = bridges.take()
                if let end = await ended(await emitter.emit(text, speech: text, status: .announcement)) { return end }
            }
            let passages = await knowledge.retrieve(question: AssistantNatural.searchText(words: words, question: question),
                                                    previous: history.last?.user, limit: config.naturalPassageLimit,
                                                    maxChars: AssistantPrompt.naturalPassageBudget(config: config), areas: areas)
            if Task.isCancelled { return .cancelled }
            state.touch()
            if let end = await drainFillers() { return end }
            if passages.isEmpty { return await foundNothing() }

            let instructions = AssistantPrompt.thinkerInstructions(config: config, now: now, timeZone: .current)
            var scale = 1.0
            var includeHistory = true
            var announced = false
            var retried = false
            var composing = false
            while true {
                let built = AssistantPrompt.buildThinker(question: question, afterInterruption: request.afterInterruption,
                                                         passages: passages, history: history, config: config, passageScale: scale,
                                                         includeHistory: includeHistory)
                if built.used.isEmpty { return await foundNothing() }
                // `found` einmal je Anfrage (beim ersten Prompt); die Wiederholung nach einem Überlauf meldet nichts Neues.
                if !announced, let end = await progress(.found(titles: AssistantNatural.titles(of: built.used))) { return end }
                if !announced || built.used != state.snapshot.used {
                    state.update { $0.used = built.used }
  