// ... (Zeile 834)
    func testCloudPromptHistoryFiltersByAreasButKeepsHistoryComplete() async {
        let log = Log()
        let k = await knowledge(areas: [.books])
        let s = AssistantSession(model: ScriptModel(pieces: ["Gut."], log: log), knowledge: k, config: cloud, history: historyForAreas(), released: true)
        _ = await collect(s, AssistantRequest(requestId: "r1", text: "Hallo zusammen"))
        let p = log.all.last?.prompt ?? ""
        XCTAssertTrue(p.contains("AntwortBuch"), p)
        XCTAssertTrue(p.contains("AntwortAllgemein"), "Beitrag ohne Quellen ist erlaubt")
        XCTAssertFalse(p.contains("AntwortAblage"), "Ablage ist für die Cloud nicht freigegeben")
        XCTAssertFalse(p.contains("AntwortGemischt"), "ein gesperrter Bereich genügt, der ganze Beitrag bleibt draußen")
        var h = await s.history
        XCTAssertEqual(h.count, 4, "Anzeige und Datei behalten alles")

        // Die Bereiche ändern sich zwischen zwei Fragen: der Verlauf folgt sofort, ohne neue Sitzung.
        _ = await s.setAreas([.books, .files, .notes])
        _ = await collect(s, AssistantRequest(requestId: "r2", text: "Hallo zusammen"))
        let all = log.all.last?.prompt ?? ""
        for word in ["AntwortBuch", "AntwortAblage", "AntwortAllgemein", "AntwortGemischt"] { XCTAssertTrue(all.contains(word), "\(word)\n\(all)") }
        _ = await s.setAreas([])
        _ = await collect(s, AssistantRequest(requestId: "r3", text: "Hallo zusammen"))
        let none = log.all.last?.prompt ?? ""
        XCTAssertTrue(none.contains("AntwortAllgemein"))
        for word in ["AntwortBuch", "AntwortAblage", "AntwortGemischt"] { XCTAssertFalse(none.contains(word), word) }
        h = await s.history
        XCTAssertEqual(h.count, 4)
    }

    /// Lokale Modelle bekommen den ganzen Verlauf, unabhängig von den freigegebenen Bereichen.
    func testLocalPromptHistoryIsUnrestricted() async {
        let log = Log()
        let k = await knowledge(areas: [])
        let s = AssistantSession(model: ScriptModel(pieces: ["Gut."], log: log), knowledge: k, config: strict, history: historyForAreas(), released: true)
        _ = await collect(s, AssistantRequest(requestId: "r1", text: "Hallo zusammen"))
        let p = log.all.last?.prompt ?? ""
        for word in ["AntwortBuch", "AntwortAblage", "AntwortAllgemein", "AntwortGemischt"] { XCTAssertTrue(p.contains(word), word) }
    }

    /// Ein Verlauf aus der Datei (Quellen ohne Auszugstext) wird genauso nach Bereichen gefiltert.
    func testCloudHistoryFromStoredTurnsIsFilteredToo() async {
        let log = Log()
        let stored = historyForAreas().map(AssistantHistoryStore.minimized)
        let k = await knowledge(areas: [.books])
        let s = AssistantSession(model: ScriptModel(pieces: ["Gut."], log: log), knowledge: k, config: cloud, history: stored, released: true)
        _ = await collect(s, AssistantRequest(requestId: "r1", text: "Hallo zusammen"))
        let p = log.all.last?.prompt ?? ""
// ... (Zeile 862)
    func testLocalPromptHistoryIsUnrestricted() async {
        let log = Log()
        let k = await knowledge(areas: [])
        let s = AssistantSession(model: ScriptModel(pieces: ["Gut."], log: log), knowledge: k, config: strict, history: historyForAreas(), released: true)
        _ = await collect(s, AssistantRequest(requestId: "r1", text: "Hallo zusammen"))
        let p = log.all.last?.prompt ?? ""
        for word in ["AntwortBuch", "AntwortAblage", "AntwortAllgemein", "AntwortGemischt"] { XCTAssertTrue(p.contains(word), word) }
    }

    /// Ein Verlauf aus der Datei (Quellen ohne Auszugstext) wird genauso nach Bereichen gefiltert.
    func testCloudHistoryFromStoredTurnsIsFilteredToo() async {
        let log = Log()
        let stored = historyForAreas().map(AssistantHistoryStore.minimized)
        let k = await knowledge(areas: [.books])
        let s = AssistantSession(model: ScriptModel(pieces: ["Gut."], log: log), knowledge: k, config: cloud, history: stored, released: true)
        _ = await collect(s, AssistantRequest(requestId: "r1", text: "Hallo zusammen"))
        let p = log.all.last?.prompt ?? ""
        XCTAssertTrue(p.contains("AntwortBuch") && p.contains("AntwortAllgemein"), p)
        XCTAssertFalse(p.contains("AntwortAblage") || p.contains("AntwortGemischt"), p)
    }

    /// Eine Cloud-Allgemeinrunde sieht nur frühere Allgemeinrunden, auch wenn der Bereich freigegeben ist.
    func testCloudGeneralRoundSeesOnlyEarlierGeneralRounds() async {
        let log = Log()
        var c = cloud
        c.allowUnsourced = true
        let hist = historyForAreas() + [AssistantTurn(user: "FrageLaufend", assistant: "AntwortLaufend", round: .general).shown]
        let s = AssistantSession(model: ScriptModel(pieces: ["Der Mont Blanc ist 4806 Meter hoch."], log: log), knowledge: await knowledge(),
                                 config: c, history: hist, released: true)
        let seen = Seen(events: await collect(s, AssistantRequest(requestId: "r1", text: "Wie hoch ist der Mont Blanc?")))
        XCTAssertEqual(seen.answer?.round, .general)
        let p = log.all.last?.prompt ?? ""
        XCTAssertTrue(p.contains("AntwortLaufend"), p)
        for word in ["AntwortBuch", "AntwortAblage", "AntwortAllgemein", "AntwortGemischt", "AUSZÜGE"] { XCTAssertFalse(p.contains(word), word) }
    }

    // MARK: Abbruch

    func testCancelByRequestIdYieldsExactlyOneCancelled() async {
        let log = Log()
        let model = ScriptModel(pieces: ["Erster Satz kommt hier. ", "Zweiter Satz folgt später. ", "Dritter Satz auch noch."], log: log, holdAfter: 2)
        let s = await session(model, config: open)
        var events: [AssistantEvent] = []
        for await e in s.events(AssistantRequest(requestId: "r1", text: "Erzähl etwas")) {
            events.append(e)
// ... (Zeile 872)
    func testCloudHistoryFromStoredTurnsIsFilteredToo() async {
        let log = Log()
        let stored = historyForAreas().map(AssistantHistoryStore.minimized)
        let k = await knowledge(areas: [.books])
        let s = AssistantSession(model: ScriptModel(pieces: ["Gut."], log: log), knowledge: k, config: cloud, history: stored, released: true)
        _ = await collect(s, AssistantRequest(requestId: "r1", text: "Hallo zusammen"))
        let p = log.all.last?.prompt ?? ""
        XCTAssertTrue(p.contains("AntwortBuch") && p.contains("AntwortAllgemein"), p)
        XCTAssertFalse(p.contains("AntwortAblage") || p.contains("AntwortGemischt"), p)
    }

    /// Eine Cloud-Allgemeinrunde sieht nur frühere Allgemeinrunden, auch wenn der Bereich freigegeben ist.
    func testCloudGeneralRoundSeesOnlyEarlierGeneralRounds() async {
        let log = Log()
        var c = cloud
        c.allowUnsourced = true
        let hist = historyForAreas() + [AssistantTurn(user: "FrageLaufend", assistant: "AntwortLaufend", round: .general).shown]
        let s = AssistantSession(model: ScriptModel(pieces: ["Der Mont Blanc ist 4806 Meter hoch."], log: log), knowledge: await knowledge(),
                                 config: c, history: hist, released: true)
        let seen = Seen(events: await collect(s, AssistantRequest(requestId: "r1", text: "Wie hoch ist der Mont Blanc?")))
        XCTAssertEqual(seen.answer?.round, .general)
        let p = log.all.last?.prompt ?? ""
        XCTAssertTrue(p.contains("AntwortLaufend"), p)
        for word in ["AntwortBuch", "AntwortAblage", "AntwortAllgemein", "AntwortGemischt", "AUSZÜGE"] { XCTAssertFalse(p.contains(word), word) }
    }

    // MARK: Abbruch

    func testCancelByRequestIdYieldsExactlyOneCancelled() async {
        let log = Log()
        let model = ScriptModel(pieces: ["Erster Satz kommt hier. ", "Zweiter Satz folgt später. ", "Dritter Satz auch noch."], log: log, holdAfter: 2)
        let s = await session(model, config: open)
        var events: [AssistantEvent] = []
        for await e in s.events(AssistantRequest(requestId: "r1", text: "Erzähl etwas")) {
            events.append(e)
            if case .sentence = e { await s.cancel(requestId: "r1") }
        }
        XCTAssertEqual(events.filter { if case .failed(_, .cancelled) = $0 { true } else { false } }.count, 1)
        XCTAssertFalse(events.contains { if case .done = $0 { true } else { false } })
        XCTAssertEqual(events.last, .failed(requestId: "r1", .cancelled))
        let h = await s.history
        XCTAssertTrue(h.isEmpty)
        await eventually { log.terminations >= 1 }
        XCTAssertGreaterThanOrEqual(log.terminations, 1, "Modellstrom wurde beendet")
    }