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
        let emitter = RunEmitter(rid: rid, snapshot: snapshot, release: release, output: output, state: state,
                                 journal: audit, index: index, started: ContinuousClock().now, canOptIn: canOptIn)
        // Die Bereiche dieser Anfrage: genau der Stand, mit dem die Generation gelesen wurde.
        let areas = snapshot.areas
        func fail(_ failure: AssistantFailure) -> Outcome {
            .finished(text: "", firstMs: nil, totalMs: emitter.elapsedMs, failure: failure)
        }
        func finished(_ failure: AssistantFailure? = nil) async -> Outcome {
            var f = failure
            // Alle Zeilen der Anfrage stehen in der Datei, bevor `done` hinausgeht; ein Fehler ersetzt jedes andere Ergebnis.
            if let audit, await audit.waitUntilWritten(request: rid) != nil { f = .auditUnavailable }
            return .finished(text: emitter.texts.joined(separator: " "), firstMs: emitter.firstMs, totalMs: emitter.elapsedMs, failure: f)
        }
        /// Ergebnis einer Pflichtzeile: `nil`, wenn sie steht; sonst das Ende des Laufs (geschlossen: abgebrochen, Schreibfehler: Fehler).
        func ended(_ landing: RunEmitter.Landing) -> Outcome? {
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
        }

        // Pflichtzeilen, fail-closed: Die Standzeile des Öffnens, `start` (vor Abruf und Bestandstiteln) und später `round` und
        // `areas` stehen DAUERHAFT in der Datei, bevor das Modell läuft oder etwas ausgegeben wird (`await` auf das Schreiben,
        // nicht nur Einreihen), bei JEDEM Modell. Ein Fehler: kein Modell, keine Ausgabe, Ausgang „Fehler“. Ein Prozessende
        // nach `start` hinterlässt die Anfrage; das nächste Öffnen schließt sie als unvollständig.
        state.update { $0.contextBefore = context.mode }
        if let audit {
            await index.reach(rid, .beforeState)
            guard await stateLine.ensure(audit, request: rid) else {
                await index.reach(rid, .stateRefused)
                return fail(.auditUnavailable)
            }
            if Task.isCancelled { return .cancelled }
            // `start`: eingereiht nur, solange die Anfrage offen ist (L2), und abgewartet.
            let landing = await emitter.land(startLine(rid, session: session, config: config, record: state.snapshot), run: run)
            state.update { $0.journaled = landing == .stands }
            if let end = ended(landing) { return end }
            if Task.isCancelled { return .cancelled }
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
            $0.contextReason = decision.reason
        }
        if audit != nil {
            var l = AssistantJournalLine(.round, req: rid)
            l.round = kind
            l.reason = decision.reason
            l.gen = snapshot.generation
            await index.reach(rid, .beforeRound)
            if let end = ended(await emitter.land(l)) { return end }
            if Task.isCancelled { return .cancelled }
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
                default: return await finished()
                }
            }
            state.update { $0.inventoryAreas = groups.map(\.area) }
            // Die Bereiche der Bestandsangaben stehen in der Datei, bevor die erste Angabe hinausgeht.
            if let end = ended(await emitter.noteAreas(groups.map(\.area))) { return end }
            if Task.isCancelled { return .cancelled }
            let preface = AssistantGrounding.inventoryAnnouncement
            switch await emitter.emit(preface, speech: preface, status: .announcement) {
            case .revoked: return .cancelled
            case .failed: return await finished(.auditUnavailable)
            case .limit: return await finished()
            case .delivered: break
            }
            for s in statements {
                switch await emitter.emit(s, speech: emitter.speech(s), status: .inventory) {
                case .revoked: return .cancelled
                case .failed: return await finished(.auditUnavailable)
                case .limit: return await finished()
                case .delivered: break
                }
            }
            return await finished()
        }

        let instructions = kind == .data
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
// ... (Zeile 2440)
                }
                if searchComplete {
                    if let end = await flushBeforeControlLine() { return .abort(end) }
                } else if !decided, let end = await adopt(splitter.finish()) {
                    return .abort(end)
                }
            }
            for _ in 0..<splitter.overlong { emitter.drop(.template) }
            for _ in 0..<splitter.fragments { emitter.drop(.fragment) }
            if Task.isCancelled { return .abort(.cancelled) }
            return .search(searchComplete ? AssistantNatural.searchWords(searchRaw ?? "") : "")
        }

        /// Keine Auszüge: Fortschritt `found` mit leerer Liste, dann der feste Satz; kein Denker.
        func foundNothing() async -> Outcome {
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
        /// dieser Anfrage); der Überbrückungssatz kommt nach ihr und vor dem Abruf, nur hier.
        func dataPhase(words: String) async -> Outcome {
            state.update {
                $0.round = .data
                $0.decided = true
                $0.contextReason = .naturalSearch
            }
            var round = AssistantJournalLine(.round, req: rid)
            round.round = .data
            round.reason = .naturalSearch
            round.areas = AssistantRelease.names(areas)
            round.gen = snapshot.generation
            if audit != nil { await index.reach(rid, .beforeRound) }
            if let end = ended(await emitter.land(all: [round])) { return end }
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
                    // Die Bereiche der Auszüge im Prompt stehen fest. Zu JEDEM Modell (lokal wie Cloud) geht der Prompt erst, wenn die
                    // Zeile in der Datei steht; die Zeile der Phase steht immer (auch wenn der Sprecher dieselben Bereiche schon nannte).
                    if let end = ended(await emitter.land(emitter.areasLine(built.used.map(\.area), force: !announced))) { return end }
                    if Task.isCancelled { return .cancelled }
                    if let end = await ended(output.deliver(.sources(requestId: rid, generation: snapshot.generation, built.used))) {
                        return end
                    }
                    announced = true
                }
                if !composing {
                    composing = true
                    if let end = await progress(.composing) { return end }
                }
                let droppedBefore = emitter.dropped
                let stage = mailbox.pump(model, instructions: instructions, prompt: built.prompt, maxTokens: config.maxAnswerTokens)
                switch await runFree(stage, status: .summarized, sources: built.used, gated: false, draft: true) {
                case .abort(let o):
                    return o
                case .search:
                    return await finished(.modelFailed)
                case .done(_, let emitted):
                    if Task.isCancelled { return .cancelled }
                    if emitted == 0 {
                        if emitter.dropped == droppedBefore { return await finished(.modelFailed) }
                        let s = AssistantNatural.nothingFoundSentence
                        if let end = await ended(await emitter.emit(s, speech: s, status: .neutral)) { return end }
                    }
                    return await finished()
                case .failed(let e, let seen):
                    if Task.isCancelled || e is CancellationError { return .cancelled }
                    if isOverflow(e), !retried, seen == 0 {
                        retried = true
                        scale = 0.5
                        includeHistory = false
                        continue
                    }
                    return await finished(failure(of: e))
                }
            }
        }

        /// Bestandsfrage: Datenphase ohne Modell, das System antwortet aus den Bestandsdaten (wie im Stil `verbatim`).
        func inventoryPhase() async -> Outcome {
            state.update {
                $0.round = .data
                $0.decided = true
                $0.contextReason = .inventory
            }
            var round = AssistantJournalLine(.round, req: rid)
            round.round = .data
// ... (Zeile 42)

/// Ein ausgegebener Satz (ohne Ansagen) mit Einordnung und Quellen, für `commit`.
struct AssistantEmitted: Sendable, Equatable {
    let text: String
    let status: AssistantSentenceStatus
    let sources: [AssistantPassage]
    let quote: Bool
    /// Schrittnummer der Einheit im Protokoll (0: unbekannt, nur Tests).
    var step = 0

    /// Die Einheit trägt im Verlauf ihre vollständige Marke: ein Zitat mit seiner Quelle, sonst Kennzeichnung oder „ohne Quelle“.
// ... (Zeile 452)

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
// ... (Zeile 478)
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
// ... (Zeile 492)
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
// ... (Zeile 573)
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
// ... (Zeile 718)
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
// ... (Zeile 1376)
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
// ... (Zeile 1588)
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
// ... (Zeile 2125)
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
// ... (Zeile 2146)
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
// ... (Zeile 2301)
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
// ... (Zeile 2379)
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