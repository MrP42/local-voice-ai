// ... (Zeile 1560)
        for pair in zip(drafts, drafts.dropFirst()) { XCTAssertTrue(pair.1.hasPrefix(pair.0), "kumulativ") }
        XCTAssertEqual(Set(drafts).count, drafts.count, "kein Entwurf doppelt")
        // Alle Fortschrittsereignisse tragen Kennung und Generation der Sätze.
        let ids = Set(seen.events.compactMap { e -> String? in if case .progress(let id, _, _) = e { id } else { nil } })
        XCTAssertEqual(ids, ["r1"])
        let gens = Set(seen.events.compactMap { e -> Int? in
            switch e {
            case .progress(_, let g, _): g
            case .sentence(_, let g, _, _, _, _, _): g
            default: nil
            }
        })
        XCTAssertEqual(gens.count, 1)
    }

    /// Reihenfolge der Ereignisse insgesamt: Der Zwischensatz kommt zwischen `speaker` und `searching`.
    func testProgressAndSentencesInOrderForInterimSentenceAndSearch() async {
        let model = RoleModel(speaker: Script(pieces: ["Ich sehe in deinem Buch nach.\nSUCHE: Davos\n"]), thinker: answer)
        let seen = await ask(await newSession(model))
        let order = seen.orderShape
        // speaker, Satz des Zwischensatzes, searching, found, composing, dann Entwürfe und Sätze durchmischt.
        XCTAssertEqual(Array(order.prefix(5)), ["speaker", "sentence", "searching", "found:Der Zauberberg", "composing"], "\(order)")
    }

    /// Nur Suche (ohne Zwischensatz): speaker, searching, found, composing, draft…
    func testProgressOfASearchWithoutAnInterimSentence() async {
        let seen = await ask(await newSession(RoleModel(speaker: search, thinker: answer)))
        XCTAssertEqual(Array(seen.progressShape.prefix(4)), ["speaker", "searching", "found:Der Zauberberg", "composing"])
        XCTAssertEqual(seen.statuses, [.summarized, .summarized])
    }

    /// Direkter Inhaltsbezug (erzwungene Suche): speaker, searching (ohne Suchwörter: der Fragetext), found, composing.
    func testProgressOfADirectContentReferenceStartsWithTheSpeakerThenSearching() async {
        let seen = await ask(await newSession(RoleModel(thinker: answer)), ownQuestion)
        XCTAssertEqual(seen.progress.first, .speaker)
        XCTAssertEqual(seen.progress.dropFirst().first, .searching(query: ownQuestion))
        XCTAssertEqual(Array(seen.progressShape.prefix(4)), ["speaker", "searching", "found:Der Zauberberg", "composing"])
    }

    /// Suche ohne Treffer: speaker, searching, found (leer); weder composing noch draft, kein Denker.
    func testProgressOfASearchWithoutHits() async {
        let model = RoleModel(speaker: Script(pieces: ["Ich sehe in deinem Buch nach.\nSUCHE: Davos\n"]), thinker: answer)
        let seen = await ask(await newSession(model, knowledge: AssistantKnowledge(corpus: AssistantCorpus())))
        XCTAssertEqual(seen.progress, [.speaker, .searching(query: "Davos"), .found(titles: [])])
        XCTAssertEqual(seen.statuses, [.conversational, .neutral])
        XCTAssertEqual(model.calls.roles, [.speaker], "kein Denker")
    }

    /// Eine Bestandsfrage hat keinen Fortschritt (kein Modell); im Stil verbatim gibt es nie Fortschritt.
    func testNoProgressForInventoryAndInVerbatim() async {
        let inv = await ask(await newSession(RoleModel(thinker: answer)), inventoryQuestion)
        XCTAssertTrue(inv.progress.isEmpty)
        var verbatim = config()
        verbatim.style = .verbatim
        let seen = await ask(await newSession(RoleModel(thinker: Script(pieces: ["Das Wetter ist schön."])), config: verbatim), weather)
        XCTAssertTrue(seen.progress.isEmpty)
    }

    /// Die Entwürfe sind gedrosselt (höchstens etwa alle 150 ms; der erste sofort) und am Ende einmal vollständig.
    func testDraftsAreThrottledAndComplete() async {
        // Viele Stücke ohne Pause: Es reicht, dass irgendwelche zwei innerhalb der 150 ms verarbeitet werden (bei vielen Stücken auch
// ... (Zeile 2500)
        let seen = Seen(events: out)
        XCTAssertEqual(seen.failure, .cancelled)
        XCTAssertFalse(seen.progress.contains(.abandon))
        XCTAssertFalse(seen.texts.joined().contains("ABBRU"))
    }

    /// Verlangt der Sprecher mit `pending` eine Suche, fragt der Denker „<Frage des Auftrags> <neue Äußerung>“ (beide, in dieser Reihenfolge);
    /// der Abruf nutzt die neuen Suchwörter, ohne Suchwörter beide Fragetexte. Der Sprecher sieht nur die neue Äußerung als Äußerung.
    func testSearchWithAPendingSearchAsksTheThinkerWithBothQuestionsInOrder() async {
        let pending = AssistantPendingSearch(question: "Wohin fährt Hans Castorp?", query: "Castorp Reise")
        let both = "Wohin fährt Hans Castorp? Und wie lange bleibt er dort?"

        let model = RoleModel(speaker: Script(pieces: ["SUCHE: Davos Sanatorium\n"]), thinker: answer)
        let seen = await askPending(await newSession(model), "Und wie lange bleibt er dort?", pending: pending)
        XCTAssertEqual(seen.statuses, [.summarized, .summarized])
        XCTAssertTrue((model.calls.prompts(.thinker).first ?? "").hasSuffix("Aktuelle Äußerung des Nutzers:\n" + both), "Denker-Frage: beide, alte zuerst")
        XCTAssertTrue((model.calls.prompts(.speaker).first ?? "").hasSuffix("Aktuelle Äußerung des Nutzers:\nUnd wie lange bleibt er dort?"), "Sprecher: nur die neue Äußerung")
        XCTAssertEqual(seen.progress.dropFirst().first, .searching(query: "Davos Sanatorium"))
        XCTAssertEqual(seen.progress.first, .speaker)

        // Ohne Suchwörter: Abruf und Anzeige mit beiden Fragetexten. Die neue Äußerung allein findet nichts, mit der alten Frage gibt es Auszüge.
        let noWords = RoleModel(speaker: Script(pieces: ["SUCHE:\n"]), thinker: answer)
        let seenNoWords = await askPending(await newSession(noWords), "Und danach?", pending: pending, id: "r2")
        XCTAssertEqual(seenNoWords.statuses, [.summarized, .summarized], "die alte Frage trägt den Abruf")
        XCTAssertEqual(seenNoWords.progress.dropFirst().first, .searching(query: "Wohin fährt Hans Castorp? Und danach?"))
        XCTAssertTrue((noWords.calls.prompts(.thinker).first ?? "").contains("Sanatorium"))
        let control = RoleModel(speaker: Script(pieces: ["SUCHE:\n"]), thinker: answer)
        let seenControl = await ask(await newSession(control), "Und danach?", id: "r3")
        XCTAssertEqual(seenControl.statuses, [.neutral], "ohne den Auftrag findet die Äußerung allein nichts")
        XCTAssertEqual(control.calls.roles, [.speaker], "kein Denker")

        // Direkter Inhaltsbezug (erzwungene Suche): der Sprecher sieht nur die neue Äußerung, die Frage des Denkers hat beide Texte.
        let direct = RoleModel(thinker: answer)
        let seenDirect = await askPending(await newSession(direct), ownQuestion, pending: pending, id: "r4")
        XCTAssertEqual(direct.calls.roles, [.speaker, .thinker])
        XCTAssertTrue((direct.calls.prompts(.speaker).first ?? "").hasSuffix("Aktuelle Äußerung des Nutzers:\n" + ownQuestion))
        XCTAssertEqual(seenDirect.progress.first, .speaker)
        XCTAssertEqual(seenDirect.progress.dropFirst().first, .searching(query: "Wohin fährt Hans Castorp? " + ownQuestion))
        XCTAssertTrue((direct.calls.prompts(.thinker).first ?? "").hasSuffix("Aktuelle Äußerung des Nutzers:\nWohin fährt Hans Castorp? " + ownQuestion))
        XCTAssertEqual(seenDirect.statuses, [.summarized, .summarized])

        // Die Frage des Auftrags ist gekürzt, die neue Äußerung bleibt ganz.
        let longQuestion = AssistantPendingSearch(question: String(repeating: "lange Frage ", count: 100), query: "Davos")
        XCTAssertEqual(AssistantNatural.dataQuestion(text: "Neue Äußerung?", pending: nil), "Neue Äußerung?")
        let combined = AssistantNatural.dataQuestion(text: "Neue Äußerung?", pending: longQuestion)
        XCTAssertTrue(combined.hasSuffix(" Neue Äußerung?"))
        XCTAssertLessThanOrEqual(combined.count, AssistantPrompt.maxPendingQuestionChars + 1 + "Neue Äußerung?".count)
        XCTAssertEqual(AssistantNatural.dataQuestion(text: "Neue Äußerung?", pending: AssistantPendingSearch(question: "  \n ", query: "x")), "Neue Äußerung?")
    }

    /// Der Stil `verbatim` ignoriert `pending`: dieselben Sätze und derselbe Prompt wie ohne, kein Fortschritt, nichts vom Auftrag im Prompt.
    func testVerbatimIgnoresThePendingSearch() async {
        var verbatim = config()
        verbatim.style = .verbatim
        for text in [weather, castorpQuestion] {
            let withPending = RoleModel(thinker: Script(pieces: ["Das Wetter ist schön."]))
            let seenWith = await askPending(await newSession(withPending, config: verbatim), text)
            let without = RoleModel(thinker: Script(pieces: ["Das Wetter ist schön."]))
            let seenWithout = await ask(await newSession(without, config: verbatim), text)
            XCTAssertEqual(seenWith.statuses, seenWithout.statuses, text)
            XCTAssertEqual(seenWith.texts, seenWithout.texts, text)
// ... (Zeile 2700)
        XCTAssertEqual(abandonFirst.feed("ABBRUCH\nSUCHE: Davos\n"), Step(abandon: true))
        var searchFirst = Gate()
        let step = searchFirst.feed("SUCHE: Davos\nABBRUCH\n")
        XCTAssertFalse(step.abandon)
        XCTAssertEqual(step.search, Gate.Search(words: " Davos\nABBRUCH\n", complete: true))
        XCTAssertEqual(AssistantNatural.searchWords(step.search?.words ?? ""), "Davos")
    }

    // MARK: Erzwungene Suche (direkter Inhaltsbezug: der Sprecher sagt höchstens einen Satz, danach laufen die Daten)

    /// Ein Satz, der den Filter passiert (konkret, keine Floskel). Das Folgewort dahinter gibt ihn frei: Ohne ein folgendes Zeichen
    /// behält der Satztrenner einen Satz noch zurück.
    private let lookSentence = "Ich sehe in deinem Buch nach."
    private let lookAndMore = "Ich sehe in deinem Buch nach. Dazu"

    private func forcedModel(_ pieces: [String], pauses: [UInt64] = [], hang: Bool = false, fail: (any Error)? = nil,
                              overflows: Int = 0, thinker: Script? = nil) -> RoleModel {
        RoleModel(speaker: Script(pieces: pieces, pausesMs: pauses, fail: fail, hang: hang, overflows: overflows), thinker: thinker ?? answer)
    }

    /// Reihenfolge: speaker, Zwischensatz, searching, found, composing; der Zwischensatz ist `.conversational` ohne Quellen, der Sprecher
    /// bekommt den Zusatz der erzwungenen Suche (nur er), danach läuft der Denker.
    func testForcedSearchRunsSpeakerSentenceSearchingFoundComposingInThatOrder() async {
        let model = forcedModel([lookAndMore])
        let seen = await ask(await newSession(model), ownQuestion)
        XCTAssertEqual(Array(seen.orderShape.prefix(5)), ["speaker", "sentence", "searching", "found:Der Zauberberg", "composing"], "\(seen.orderShape)")
        XCTAssertEqual(seen.statuses, [.conversational, .summarized, .summarized])
        XCTAssertEqual(seen.texts.first, lookSentence)
        XCTAssertEqual(seen.sentences.first?.sources.count, 0, "der Zwischensatz hat keine Quellen")
        XCTAssertEqual(seen.progress.dropFirst().first, .searching(query: ownQuestion), "ohne Zeile SUCHE gilt der Fragetext")
        XCTAssertEqual(model.calls.roles, [.speaker, .thinker])
        XCTAssertEqual(seen.answer?.round, .data)
        XCTAssertEqual(seen.answer?.counts.conversational, 1)
        XCTAssertEqual(seen.answer?.counts.summarized, 2)
        XCTAssertEqual(seen.sourceEvents.first?.isEmpty, true, "die leere Vorab-Anzeige steht vor dem Sprecher")
        XCTAssertFalse(seen.sourceEvents.last?.isEmpty ?? true)

        let speakerPrompt = model.calls.prompts(.speaker).first ?? ""
        for needle in ["SUCHE LÄUFT BEREITS", "Sage NUR einen kurzen, konkreten Satz", "Beantworte die Frage nicht", "Keine Floskel"] {
            XCTAssertTrue(speakerPrompt.contains(needle), needle)
        }
        XCTAssertTrue(speakerPrompt.hasSuffix("Aktuelle Äußerung des Nutzers:\n" + ownQuestion))
        XCTAssertFalse((model.calls.prompts(.thinker).first ?? "").contains("SUCHE LÄUFT BEREITS"))

        // Ohne direkten Inhaltsbezug gibt es den Zusatz nicht.
        let plain = RoleModel(speaker: Script(pieces: ["Das Wetter kenne ich leider nicht."]))
        _ = await ask(await newSession(plain), weather)
        XCTAssertFalse((plain.calls.prompts(.speaker).first ?? "").contains("SUCHE LÄUFT BEREITS"))
    }

    /// Der Strom des Sprechers endet mit dem ersten Satz (nicht erst an der Frist) und wird abgebrochen.