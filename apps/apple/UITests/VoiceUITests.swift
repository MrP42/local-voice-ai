import XCTest
#if canImport(UIKit)
import UIKit
#endif

@MainActor
final class VoiceUITests: XCTestCase {
    private func keepScreenshot(_ app: XCUIApplication, name: String) {
        let attachment = XCTAttachment(screenshot: app.screenshot())
        attachment.name = name; attachment.lifetime = .keepAlways; add(attachment)
    }
    func testDeleteNoteRequiresConfirmationAndCancelKeepsOriginal() throws {
        let app = XCUIApplication(); app.launchArguments = ["--original-playback-probe"]; app.launch()
        let note = app.buttons["historyEntry"].firstMatch
        XCTAssertTrue(note.waitForExistence(timeout: 10)); note.tap()
        #if os(watchOS)
        keepScreenshot(app, name: "Watch-Notiz-Inhalt-zuerst")
        XCTAssertFalse(app.buttons["deleteNote"].isHittable)
        for _ in 0..<8 {
            if app.buttons["deleteNote"].isHittable { break }
            app.swipeUp()
        }
        keepScreenshot(app, name: "Watch-Loeschen-am-Ende")
        #endif
        app.buttons["deleteNote"].tap()
        keepScreenshot(app, name: "Sprachnotiz-Loeschbestaetigung")
        app.buttons["Abbrechen"].tap()
        XCTAssertTrue(app.buttons["originalPlayback"].exists)
        app.buttons["deleteNote"].tap()
        app.buttons["Endgültig löschen"].firstMatch.tap()
        XCTAssertTrue(note.waitForNonExistence(timeout: 5))
    }
    #if targetEnvironment(simulator)
    func testOriginalAudioCanPlayPauseResumeAndStop() throws {
        let app = XCUIApplication(); app.launchArguments = ["--original-playback-probe"]; app.launch()
        let entry = app.buttons["historyEntry"].firstMatch
        XCTAssertTrue(entry.waitForExistence(timeout: 10)); entry.tap()
        let play = app.buttons["originalPlayback"]
        XCTAssertTrue(play.waitForExistence(timeout: 5)); play.tap()
        XCTAssertEqual(play.label, "Aufnahme pausieren")
        play.tap()
        XCTAssertEqual(play.label, "Aufnahme fortsetzen")
        keepScreenshot(app, name: "Originalaufnahme-pausiert")
        play.tap()
        XCTAssertEqual(play.label, "Aufnahme pausieren")
        app.buttons["originalStop"].tap()
        XCTAssertEqual(play.label, "Aufnahme anhören")
        XCTAssertFalse(app.buttons["originalStop"].isEnabled)
        play.tap()
        XCUIDevice.shared.press(.home); app.activate()
        XCTAssertEqual(play.label, "Aufnahme anhören")
    }
    func testUnreadableOriginalShowsErrorWithoutLosingTranscript() throws {
        let app = XCUIApplication(); app.launchArguments = ["--transparency-ui-probe"]; app.launch()
        app.buttons["historyEntry"].firstMatch.tap()
        app.buttons["originalPlayback"].tap()
        XCTAssertTrue(app.staticTexts["originalPlaybackError"].waitForExistence(timeout: 5))
        XCTAssertEqual(app.buttons["originalPlayback"].label, "Aufnahme anhören")
        XCTAssertTrue(app.staticTexts["Darstellung prüfen"].exists)
    }
    #endif

    /// Wartet, ohne zu scrollen, bis das Element ganz im sichtbaren Bereich des Behälters liegt und dort bleibt:
    /// drei gleiche Messungen hintereinander, damit ein Durchlauf während des Scrollens nicht als Endlage zählt.
    private func inside(_ element: XCUIElement, of container: XCUIElement, timeout: TimeInterval = 10) -> Bool {
        let deadline = Date().addingTimeInterval(timeout)
        var last = CGRect.null, steady = 0
        while Date() < deadline {
            let frame = element.exists ? element.frame : .null
            let within = !frame.isNull && !frame.isEmpty && container.frame.contains(frame)
            steady = within && frame == last ? steady + 1 : 0
            if steady >= 2 { return true }
            last = within ? frame : .null
            Thread.sleep(forTimeInterval: 0.3)
        }
        return false
    }

    func testVoiceCanBePreviewedSelectedAndRestoredAfterRelaunch() throws {
        let app = XCUIApplication(); app.launch()
        func openVoices() {
            #if os(iOS)
            openSettings(app)
            #else
            app.buttons["conversationControls"].tap()
            #endif
            app.buttons["voiceSettings"].tap()
        }
        openVoices()
        let voice = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "voice-com.")).firstMatch
        XCTAssertTrue(voice.waitForExistence(timeout: 10))
        let voiceID = voice.identifier
        voice.tap()
        XCTAssertEqual(voice.value as? String, "Ausgewählt")
        let preview = app.buttons["preview-" + voiceID]
        preview.tap()
        XCTAssertEqual(preview.label, "Hörprobe stoppen")
        preview.tap()
        XCTAssertEqual(preview.label, "Hörprobe anhören")
        keepScreenshot(app, name: "Stimmenauswahl")
        app.terminate(); app.launch(); openVoices()
        XCTAssertEqual(app.buttons[voiceID].value as? String, "Ausgewählt")
        app.buttons["voice-system"].tap()
    }
    func testStartStopAndReturnFromHome() throws {
        // Einzelaufnahme: ohne Freisprechen (mit Freisprechen öffnet der Hauptknopf das Gespräch).
        let app = XCUIApplication()
        app.launchArguments = ["--no-handsfree"]
        app.launch()
        let record = app.buttons["record"]
        XCTAssertTrue(record.waitForExistence(timeout: 15))
        record.tap()
        let permission = app.alerts.firstMatch
        if permission.waitForExistence(timeout: 2) {
            let allow = permission.buttons.matching(NSPredicate(format: "label IN %@", ["Erlauben", "Allow"])).firstMatch
            XCTAssertTrue(allow.exists)
            allow.tap()
        }
        let recording = NSPredicate(format: "label == %@", "Aufnahme sichern")
        expectation(for: recording, evaluatedWith: record)
        waitForExpectations(timeout: 15)
        record.tap()
        expectation(for: NSPredicate(format: "label == %@", "Sprechen"), evaluatedWith: record)
        waitForExpectations(timeout: 10)
        XCUIDevice.shared.press(.home)
        app.activate()
        XCTAssertTrue(record.waitForExistence(timeout: 10))
        XCTAssertEqual(record.label, "Sprechen")
        let screenshot = XCTAttachment(screenshot: app.screenshot())
        screenshot.lifetime = .keepAlways
        add(screenshot)
    }
    #if os(watchOS)
    func testWatchHasLocalMediaVolumeControl() throws {
        let app = XCUIApplication(); app.launchArguments = ["--original-playback-probe"]; app.launch()
        app.buttons["historyEntry"].firstMatch.tap()
        app.buttons["originalPlayback"].tap()
        app.buttons["watchVolume"].tap()
        XCTAssertTrue(app.navigationBars["Lautstärke"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.descendants(matching: .any)["watchVolumeControl"].firstMatch.exists)
        keepScreenshot(app, name: "Watch-Lautstaerke")
    }
    func testWatchConversationOptionsAreAvailableWithoutStartingRecording() throws {
        let app = XCUIApplication(); app.launch()
        XCTAssertEqual(app.buttons["record"].label, "Sprechen")
        app.buttons["conversationControls"].tap()
        XCTAssertTrue(app.switches["autoPlayReplies"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.switches["handsFreeEnabled"].exists)
        keepScreenshot(app, name: "Watch-Gespraech-Optionen")
    }
    func testConfiguredHistoryComplicationOpensHistory() throws {
        let app = XCUIApplication()
        let spring = XCUIApplication(bundleIdentifier: "com.apple.Carousel")
        if spring.staticTexts["Switcher Face Title"].exists { XCUIDevice.shared.press(.home) }
        let face = spring.otherElements["Watch Face"]
        guard face.waitForExistence(timeout: 5) else { throw XCTSkip("Requires the configured Modular simulator face") }
        keepScreenshot(spring, name: "Watch-Komplikation")
        // The setup places the history widget in the Modular center slot.
        face.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        XCTAssertTrue(app.navigationBars["Verlauf"].waitForExistence(timeout: 15))
        keepScreenshot(app, name: "Watch-Komplikation-Verlauf")
    }
    #endif
    #if os(iOS)
    #if !targetEnvironment(simulator)
    /// A coordinated device-test window; send the Watch fixture separately during this interval.
    func testDeviceBackgroundWindowForWatchTransfer() throws {
        let app = XCUIApplication(); app.launch()
        XCTAssertTrue(app.buttons["record"].waitForExistence(timeout: 15))
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: 5))
        print("PHONE_BACKGROUND_WINDOW_STARTED")
        let window = expectation(description: "Paired Watch transfer window")
        DispatchQueue.main.asyncAfter(deadline: .now() + 90) { window.fulfill() }
        wait(for: [window], timeout: 95)
        XCTAssertEqual(app.state, .runningBackground)
        print("PHONE_BACKGROUND_WINDOW_FINISHED")
    }
    #endif
    #if targetEnvironment(simulator)
    func testReplyCompletesWhilePhoneStaysInBackground() throws {
        let app = XCUIApplication(); app.launchArguments = ["--background-processing-probe"]; app.launch()
        XCTAssertTrue(app.buttons["record"].waitForExistence(timeout: 15))
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: 5))
        let time = expectation(description: "Allow the actual background lease to process the fixture")
        DispatchQueue.main.asyncAfter(deadline: .now() + 8) { time.fulfill() }
        wait(for: [time], timeout: 10)
        XCTAssertEqual(app.state, .runningBackground)
        app.activate()
        let entry = app.buttons["historyEntry"].firstMatch
        XCTAssertTrue(entry.waitForExistence(timeout: 10)); entry.tap()
        XCTAssertTrue(app.staticTexts["Im Hintergrund fertiggestellt"].waitForExistence(timeout: 5))
        XCTAssertFalse(app.staticTexts["Erst im Vordergrund fertiggestellt"].exists)
        keepScreenshot(app, name: "Hintergrund-Antwort")
    }
    #endif
    func testConversationOptionsDoNotRecordUntilStartedAndCanStop() throws {
        let app = XCUIApplication(); app.launchArguments = ["--no-handsfree"]; app.launch()
        app.buttons["conversationControls"].firstMatch.tap()
        let handsFree = app.switches["handsFreeEnabled"]
        XCTAssertTrue(handsFree.waitForExistence(timeout: 5))
        XCTAssertEqual(handsFree.value as? String, "0")
        let record = app.buttons["record"]
        XCTAssertEqual(record.label, "Sprechen")
        handsFree.tap()
        // Mit Freisprechen öffnet der Hauptknopf das Gespräch; es beginnt erst nach dem Tippen.
        XCTAssertEqual(record.label, "Gespräch starten")
        XCTAssertTrue(app.switches["autoPlayReplies"].exists)
        XCTAssertFalse(app.staticTexts["Mikrofon aktiv"].exists)
        keepScreenshot(app, name: "Gespraech-Optionen")
        record.tap()
        let permission = app.alerts.firstMatch
        if permission.waitForExistence(timeout: 3) {
            let allow = permission.buttons.matching(NSPredicate(format: "label IN %@", ["Erlauben", "Allow", "OK"])).firstMatch
            if allow.exists { allow.tap() }
        }
        let close = app.buttons["assistantClose"]
        XCTAssertTrue(close.waitForExistence(timeout: 10))
        XCTAssertTrue(app.descendants(matching: .any)["assistantState"].waitForExistence(timeout: 5))
        keepScreenshot(app, name: "Gespraech-Vollbild")
        close.tap()
        XCTAssertTrue(record.waitForExistence(timeout: 10))
        XCTAssertEqual(record.label, "Gespräch starten")
        // Nach dem Schließen darf kein Mikrofon laufen: der Hauptknopf zeigt weder Aufnahme noch laufendes Gespräch.
        let settled = expectation(description: "Closed conversation must not restart the microphone")
        DispatchQueue.main.asyncAfter(deadline: .now() + 2) { settled.fulfill() }
        wait(for: [settled], timeout: 4)
        XCTAssertEqual(record.label, "Gespräch starten")
        XCTAssertFalse(app.buttons["assistantClose"].exists)
        handsFree.tap()
        XCTAssertEqual(record.label, "Sprechen")
    }
    /// Öffnet das Gespräch über die Sprech-Optionen der Aufnahme-Kapsel › Freisprechen › Hauptknopf (Freisprechen wird danach mit `closeAssistant` zurückgesetzt).
    /// Die Einstellungen stehen im Menü „Mehr“ ganz rechts in der Kopfzeile (Patrick 10.12.2026: nicht unter dem Plus).
    private func openSettings(_ app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
        let more = app.buttons["conversationsMore"]
        XCTAssertTrue(more.waitForExistence(timeout: 15), file: file, line: line); more.tap()
        let item = app.buttons["settingsMenuItem"]
        XCTAssertTrue(item.waitForExistence(timeout: 10), file: file, line: line); item.tap()
    }
    /// Die Modellkarten liegen im Blatt „Einstellungen“ unter dem sichtbaren Bereich; die Liste legt sie erst beim Scrollen an.
    /// Scrollt, bis das Element im Baum steht (höchstens `swipes` Mal), und wartet dann noch kurz darauf.
    private func reveal(_ element: XCUIElement, in app: XCUIApplication, swipes: Int = 12) -> Bool {
        for _ in 0..<swipes {
            if element.exists { return true }
            app.swipeUp()
        }
        return element.waitForExistence(timeout: 10)
    }
    /// Öffnet das Menü im Kopf der Live-Ansicht und tippt einen Eintrag (Tischmodus, KI-Auswertung, Einstellungen).
    private func liveMenu(_ app: XCUIApplication, item: String, file: StaticString = #filePath, line: UInt = #line) {
        let more = app.buttons["liveMore"]
        XCTAssertTrue(settle(more), "Das Menü im Kopf der Live-Ansicht fehlt", file: file, line: line); more.tap()
        let entry = app.buttons[item]
        XCTAssertTrue(entry.waitForExistence(timeout: 5), "Im Menü fehlt \(item)", file: file, line: line); entry.tap()
    }
    /// Öffnet die Live-Ansicht der Probe über das Plus-Menü von „Gespräche“.
    private func openLiveProbe(_ app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
        app.launchArguments = ["--live-stand-probe", "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryL"]
        app.launch()
        let add = app.buttons["conversationsAdd"]
        XCTAssertTrue(add.waitForExistence(timeout: 15), file: file, line: line); add.tap()
        let record = app.buttons["recordMeeting"]
        XCTAssertTrue(record.waitForExistence(timeout: 10), file: file, line: line); record.tap()
        XCTAssertTrue(app.descendants(matching: .any)["liveStand"].firstMatch.waitForExistence(timeout: 10), file: file, line: line)
    }
    /// Besprechung verkleinern und zurückkehren (lva#1197, Rückmeldung vom Gerät 05.12.2026: „während Besprechung kann man
    /// auch nicht raus aus dem Fenster“, keine Einstellungen). Die Probe zeichnet nichts auf; geprüft wird die Oberfläche:
    /// Einstellungen als Blatt über der Besprechung, Verkleinern, die Leiste in jedem Reiter, der Rückweg und das Ende.
    func testLiveMeetingMinimizesAndReturnsFromEveryTab() {
        let app = XCUIApplication()
        openLiveProbe(app)
        let any = app.descendants(matching: .any)
        // Einstellungen öffnen über der Besprechung und sagen, was für diese Aufnahme festgelegt ist.
        liveMenu(app, item: "liveSettings")
        XCTAssertTrue(any["settingsRecordingNotice"].firstMatch.waitForExistence(timeout: 10),
                      "Die Einstellungen nennen, was während der Aufnahme festgelegt ist")
        keepScreenshot(app, name: "Live-Einstellungen")
        app.buttons["Fertig"].tap()
        // Verkleinern: Die App ist wieder frei, die Leiste steht in jedem Reiter.
        let minimize = app.buttons["liveMinimize"]
        XCTAssertTrue(settle(minimize)); minimize.tap()
        let bar = app.buttons["liveMeetingBar"]
        XCTAssertTrue(settle(bar), "Verkleinert zeigt „Gespräche“ die Leiste zur laufenden Besprechung")
        XCTAssertTrue(bar.label.contains("TEST Jour fixe Digitalisierung"), bar.label)
        XCTAssertTrue(bar.label.contains("27:14"), "Die Leiste nennt die Uhr: \(bar.label)")
        XCTAssertFalse(app.buttons["record"].exists, "Während der Besprechung ist das Mikrofon belegt: keine Aufnahme-Kapsel")
        keepScreenshot(app, name: "Live-verkleinert-Gespräche")
        for tab in ["Vorlesen", "Bibliothek"] {
            app.tabBars.buttons[tab].tap()
            XCTAssertTrue(settle(bar), "\(tab): Die Leiste steht in jedem Reiter")
            keepScreenshot(app, name: "Live-verkleinert-\(tab)")
        }
        // Zurück aus der Bibliothek; erneut verkleinert bleibt der Reiter stehen, in dem man war.
        bar.tap()
        XCTAssertTrue(any["liveStand"].firstMatch.waitForExistence(timeout: 10), "Die Leiste führt zurück in die Besprechung")
        liveMenu(app, item: "liveMinimizeItem")
        XCTAssertTrue(settle(bar))
        XCTAssertTrue(app.navigationBars["Bibliothek"].exists, "Nach dem Verkleinern steht der Reiter, in dem man war")
        // Ende der Aufnahme: Leiste weg, Kapsel wieder da.
        bar.tap()
        let stop = app.buttons["liveStop"]
        XCTAssertTrue(settle(stop)); stop.tap()
        XCTAssertTrue(bar.waitForNonExistence(timeout: 10), "Nach dem Ende gibt es keine Leiste mehr")
        app.tabBars.buttons["Gespräche"].tap()
        XCTAssertTrue(app.buttons["record"].waitForExistence(timeout: 10), "Nach dem Ende ist die Aufnahme-Kapsel wieder da")
    }
    /// KI-Auswertung nachträglich beenden und wieder freigeben (lva#1197): über das Menü und über die Karte im Stand.
    /// Das Blatt nennt die Stelle, an der die Aufnahme angehalten ist; „Abbrechen“ ändert nichts.
    func testLiveAIScopeChangesFromMenuAndStand() {
        let app = XCUIApplication()
        openLiveProbe(app)
        let any = app.descendants(matching: .any)
        let confirm = app.buttons["liveScopeConfirm"], cancel = app.buttons["liveScopeCancel"]
        let card = any["liveWithoutAI"].firstMatch
        // Beenden über das Menü; der Abbruch lässt alles, wie es war.
        liveMenu(app, item: "liveAIRevoke")
        XCTAssertTrue(any["liveScopePaused"].firstMatch.waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts.matching(NSPredicate(format: "label CONTAINS 'Aufnahme angehalten bei 27:14'")).firstMatch.exists,
                      "Das Blatt nennt die Stelle der Aufnahme")
        keepScreenshot(app, name: "Live-KI-beenden")
        XCTAssertTrue(settle(cancel)); cancel.tap()
        XCTAssertTrue(confirm.waitForNonExistence(timeout: 5))
        XCTAssertFalse(card.exists, "Nach „Weiter auswerten“ bleibt die KI-Auswertung an")
        liveMenu(app, item: "liveAIRevoke")
        XCTAssertTrue(settle(confirm)); confirm.tap()
        XCTAssertTrue(card.waitForExistence(timeout: 5), "Ohne KI-Auswertung zeigt der Stand die Karte mit dem Knopf")
        XCTAssertTrue(any["liveSummary"].firstMatch.exists, "Der bisherige Stand bleibt stehen")
        keepScreenshot(app, name: "Live-ohne-KI")
        // Freigeben über die Karte im Stand.
        let grant = app.buttons["liveGrantAI"]
        XCTAssertTrue(settle(grant)); grant.tap()
        XCTAssertTrue(settle(confirm))
        XCTAssertEqual(confirm.label, "Alle haben zugestimmt – freigeben")
        keepScreenshot(app, name: "Live-KI-freigeben")
        confirm.tap()
        XCTAssertTrue(card.waitForNonExistence(timeout: 5), "Nach der Freigabe verschwindet die Karte")
        // Das Menü bietet danach wieder das Beenden an.
        liveMenu(app, item: "liveAIRevoke")
        XCTAssertTrue(settle(cancel)); cancel.tap()
    }
    /// I3 (lva#1138): Blatt „Termine“ über den Kalender-Knopf. Ohne Freigabe stehen nur die eigenen Entwürfe da; erst der Tipp
    /// auf „Kalender erlauben“ zeigt Gerätetermine (hier erfunden, `--calendar-probe`). Ein neuer Entwurf bleibt nach dem
    /// Schließen des Blatts erhalten und lässt sich wieder löschen.
    func testCalendarSheetAsksOnlyOnTapAndKeepsDrafts() throws {
        #if os(iOS)
        let app = XCUIApplication()
        app.launchArguments = ["--calendar-probe", "-AppleLanguages", "(de)", "-AppleLocale", "de_DE",
                               "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryL"]
        app.launch()
        let calendar = app.buttons["conversationsCalendar"]
        XCTAssertTrue(calendar.waitForExistence(timeout: 15)); calendar.tap()
        XCTAssertTrue(app.navigationBars["Termine"].waitForExistence(timeout: 10))
        let events = app.descendants(matching: .any).matching(identifier: "calendarEventRow")
        let drafts = app.buttons.matching(identifier: "calendarDraftRow")
        let allow = app.buttons["calendarAllow"]
        // Ein früherer Lauf kann die Karte eingeklappt hinterlassen haben.
        if !allow.waitForExistence(timeout: 5), app.buttons["calendarShowCard"].exists { app.buttons["calendarShowCard"].tap() }
        XCTAssertTrue(settle(allow), "Ohne Freigabe fragt die Karte, das Blatt selbst fragt nicht")
        XCTAssertFalse(events.firstMatch.exists, "Vor dem Tipp steht kein Gerätetermin da")
        XCTAssertTrue(drafts.firstMatch.waitForExistence(timeout: 10))
        XCTAssertEqual(drafts.count, 2, "Eigene Entwürfe sind ohne Freigabe benutzbar")
        keepScreenshot(app, name: "Termine-ohne-Freigabe")
        // „Nicht jetzt“ klappt die Karte ein; sie lässt sich wieder aufklappen.
        app.buttons["calendarNotNow"].tap()
        let show = app.buttons["calendarShowCard"]
        XCTAssertTrue(show.waitForExistence(timeout: 5))
        XCTAssertFalse(allow.exists)
        XCTAssertFalse(events.firstMatch.exists)
        show.tap()
        XCTAssertTrue(settle(allow)); allow.tap()
        let running = events.matching(NSPredicate(format: "label CONTAINS %@", "TEST Jour fixe Digitalisierung")).firstMatch
        XCTAssertTrue(running.waitForExistence(timeout: 10), "Nach dem Tipp stehen die Termine da")
        XCTAssertFalse(allow.exists)
        keepScreenshot(app, name: "Termine-mit-Kalender")
        // Vergangen zeigt nur Vergangenes; der laufende Termin bleibt unter „Anstehend“.
        app.segmentedControls.buttons["Vergangen"].tap()
        let past = events.matching(NSPredicate(format: "label CONTAINS %@", "TEST Schulung Gruppe A")).firstMatch
        XCTAssertTrue(past.waitForExistence(timeout: 10))
        XCTAssertFalse(running.exists)
        keepScreenshot(app, name: "Termine-vergangen")
        app.segmentedControls.buttons["Anstehend"].tap()
        XCTAssertTrue(running.waitForExistence(timeout: 10))
        // Termin planen: ohne Titel kein Sichern; der Entwurf steht danach in der Liste.
        let plan = app.buttons["calendarPlan"]
        XCTAssertTrue(bring(plan, in: app)); plan.tap()
        let title = app.textFields["calendarDraftTitle"]
        XCTAssertTrue(title.waitForExistence(timeout: 10))
        let save = app.buttons["calendarDraftSave"]
        XCTAssertFalse(save.isEnabled, "Ohne Titel lässt sich nichts sichern")
        title.tap(); title.typeText("TEST Planung aus dem UI-Test")
        XCTAssertTrue(save.isEnabled)
        keepScreenshot(app, name: "Termin-planen")
        save.tap()
        let saved = drafts.matching(NSPredicate(format: "label CONTAINS %@", "TEST Planung aus dem UI-Test")).firstMatch
        XCTAssertTrue(saved.waitForExistence(timeout: 10))
        XCTAssertEqual(drafts.count, 3)
        // Blatt schließen und wieder öffnen: Der Entwurf ist noch da, die Freigabe gilt weiter.
        app.buttons["calendarDone"].tap()
        XCTAssertTrue(settle(calendar)); calendar.tap()
        XCTAssertTrue(running.waitForExistence(timeout: 10))
        XCTAssertTrue(bring(saved, in: app)); saved.tap()
        XCTAssertTrue(app.navigationBars["Entwurf"].waitForExistence(timeout: 10))
        let delete = app.buttons["calendarDraftDelete"]
        XCTAssertTrue(bring(delete, in: app)); delete.tap()
        // iOS 26 führt den Knopf des Bestätigungsdialogs doppelt im Baum (am Mac gemessen): den ersten nehmen.
        let confirm = app.buttons.matching(identifier: "calendarDraftDeleteConfirm").firstMatch
        XCTAssertTrue(confirm.waitForExistence(timeout: 5)); confirm.tap()
        XCTAssertTrue(saved.waitForNonExistence(timeout: 10))
        // Die Liste hält nur Zeilen im Baum, die im Bild stehen: erst bis ans Ende ziehen, dann zählen.
        XCTAssertTrue(bring(plan, in: app))
        XCTAssertEqual(drafts.count, 2)
        #endif
    }
    /// I3 (lva#1138): Ist der Kalender abgelehnt, bleibt das Blatt benutzbar und zeigt den Weg in die Einstellungen statt
    /// einer zweiten Frage. „Termin planen“ im Plus-Menü öffnet gleich das Formular; nach dem Sichern steht die Liste da.
    func testCalendarDeniedStaysUsableAndPlusMenuPlans() throws {
        #if os(iOS)
        let app = XCUIApplication()
        app.launchArguments = ["--calendar-probe", "--calendar-probe-access", "denied", "--calendar-probe-empty",
                               "-AppleLanguages", "(de)", "-AppleLocale", "de_DE", "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryL"]
        app.launch()
        let add = app.buttons["conversationsAdd"]
        XCTAssertTrue(add.waitForExistence(timeout: 15)); add.tap()
        let item = app.buttons["planMeeting"]
        XCTAssertTrue(item.waitForExistence(timeout: 10)); item.tap()
        let form = app.navigationBars["Termin planen"]
        XCTAssertTrue(form.waitForExistence(timeout: 10))
        // „Abbrechen“ schließt das ganze Blatt, nicht nur das Formular.
        app.buttons["calendarDraftCancel"].tap()
        XCTAssertTrue(form.waitForNonExistence(timeout: 10))
        XCTAssertFalse(app.navigationBars["Termine"].exists)
        XCTAssertTrue(settle(add)); add.tap()
        XCTAssertTrue(item.waitForExistence(timeout: 10)); item.tap()
        let title = app.textFields["calendarDraftTitle"]
        XCTAssertTrue(title.waitForExistence(timeout: 10))
        title.tap(); title.typeText("TEST Entwurf ohne Kalender")
        app.buttons["calendarDraftSave"].tap()
        XCTAssertTrue(app.navigationBars["Termine"].waitForExistence(timeout: 10), "Nach dem Sichern steht die Liste da")
        let saved = app.buttons.matching(identifier: "calendarDraftRow").matching(NSPredicate(format: "label CONTAINS %@", "TEST Entwurf ohne Kalender")).firstMatch
        XCTAssertTrue(saved.waitForExistence(timeout: 10))
        XCTAssertTrue(saved.label.contains("ohne Zeit"))
        // Abgelehnt: keine zweite Frage, kein Gerätetermin, dafür der Weg in die Einstellungen.
        XCTAssertTrue(app.buttons["calendarOpenSettings"].exists)
        XCTAssertFalse(app.buttons["calendarAllow"].exists)
        XCTAssertFalse(app.descendants(matching: .any).matching(identifier: "calendarEventRow").firstMatch.exists)
        keepScreenshot(app, name: "Termine-abgelehnt")
        app.buttons["calendarDone"].tap()
        XCTAssertTrue(settle(add))
        #endif
    }
    /// I3 (lva#1138): Lehnt die Person die Systemfrage ab, ist das kein Fehler: Die Karte nennt die Einstellungen.
    func testCalendarDeclineShowsSettingsHintWithoutEvents() throws {
        #if os(iOS)
        let app = XCUIApplication()
        app.launchArguments = ["--calendar-probe", "--calendar-probe-decline", "-AppleLanguages", "(de)", "-AppleLocale", "de_DE"]
        app.launch()
        let calendar = app.buttons["conversationsCalendar"]
        XCTAssertTrue(calendar.waitForExistence(timeout: 15)); calendar.tap()
        let allow = app.buttons["calendarAllow"]
        if !allow.waitForExistence(timeout: 5), app.buttons["calendarShowCard"].exists { app.buttons["calendarShowCard"].tap() }
        XCTAssertTrue(settle(allow)); allow.tap()
        XCTAssertTrue(app.buttons["calendarOpenSettings"].waitForExistence(timeout: 10))
        XCTAssertFalse(allow.exists)
        XCTAssertFalse(app.staticTexts["calendarRequestFailed"].exists, "Eine Ablehnung ist kein Fehler")
        XCTAssertFalse(app.descendants(matching: .any).matching(identifier: "calendarEventRow").firstMatch.exists)
        XCTAssertEqual(app.buttons.matching(identifier: "calendarDraftRow").count, 2)
        #endif
    }
    /// I3 (lva#1138): Blatt und Formular in der größten Schrift der Bedienungshilfen. Statt des Segmentbands steht eine
    /// Auswahlzeile; alle Knöpfe bleiben erreichbar.
    func testCalendarSheetStaysUsableAtLargestTextSize() throws {
        #if os(iOS)
        let app = XCUIApplication()
        app.launchArguments = ["--calendar-probe", "--calendar-probe-access", "full", "-AppleLanguages", "(de)", "-AppleLocale", "de_DE",
                               "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"]
        app.launch()
        let calendar = app.buttons["conversationsCalendar"]
        XCTAssertTrue(calendar.waitForExistence(timeout: 15)); calendar.tap()
        let events = app.descendants(matching: .any).matching(identifier: "calendarEventRow")
        XCTAssertTrue(events.firstMatch.waitForExistence(timeout: 10))
        XCTAssertFalse(app.segmentedControls.firstMatch.exists, "Bei größter Schrift steht kein Segmentband")
        XCTAssertTrue(app.descendants(matching: .any)["calendarRange"].exists)
        XCTAssertTrue(app.buttons["calendarDone"].isHittable)
        keepScreenshot(app, name: "Termine-AX5")
        let draft = app.buttons.matching(identifier: "calendarDraftRow").firstMatch
        XCTAssertTrue(bring(draft, in: app))
        keepScreenshot(app, name: "Termine-AX5-Entwuerfe")
        let plan = app.buttons["calendarPlan"]
        XCTAssertTrue(bring(plan, in: app)); plan.tap()
        XCTAssertTrue(app.textFields["calendarDraftTitle"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons["calendarDraftCancel"].isHittable)
        keepScreenshot(app, name: "Termin-planen-AX5")
        for id in ["calendarDraftAddPerson", "calendarDraftAddPoint"] {
            let button = app.buttons[id]
            XCTAssertTrue(bring(button, in: app), "\(id) bleibt bei größter Schrift erreichbar"); button.tap()
        }
        XCTAssertTrue(app.textFields["calendarDraftPersonName"].exists)
        XCTAssertTrue(app.textFields["calendarDraftPointTitle"].exists)
        keepScreenshot(app, name: "Termin-planen-AX5-Agenda")
        #endif
    }
    /// I3 Teil B (lva#1138, E7): „Aufnehmen“ an einem anstehenden Termin öffnet die Auswahl. Alles ist aus; das Sprachmodell
    /// lässt sich je Angabe erst einschalten, wenn sie übernommen wird, und fällt mit der Übernahme wieder weg. Nur was
    /// eingeschaltet ist, steht danach in der Einwilligung. Abbrechen dort verwirft alles: Eine gewöhnliche Aufnahme danach
    /// beginnt ohne den Titel aus dem Termin.
    func testCalendarRecordingTakesOverOnlyWhatIsSwitchedOn() throws {
        #if os(iOS)
        let app = XCUIApplication()
        app.launchArguments = ["--calendar-probe", "--calendar-probe-access", "full", "-AppleLanguages", "(de)", "-AppleLocale", "de_DE",
                               "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryL"]
        app.launch()
        let calendar = app.buttons["conversationsCalendar"]
        XCTAssertTrue(calendar.waitForExistence(timeout: 15)); calendar.tap()
        let records = app.buttons.matching(identifier: "calendarRecordEvent")
        let record = records.matching(NSPredicate(format: "label CONTAINS %@", "TEST Jour fixe Digitalisierung")).firstMatch
        XCTAssertTrue(record.waitForExistence(timeout: 10), "Anstehende Termine tragen „Aufnehmen“")
        XCTAssertTrue(record.isEnabled)
        XCTAssertFalse(app.descendants(matching: .any)["calendarRecordingBlocked"].exists)
        keepScreenshot(app, name: "Termine-Aufnehmen")
        // Vergangenes lässt sich nicht aufnehmen.
        app.segmentedControls.buttons["Vergangen"].tap()
        XCTAssertTrue(app.descendants(matching: .any).matching(identifier: "calendarEventRow").firstMatch.waitForExistence(timeout: 10))
        XCTAssertFalse(records.firstMatch.exists, "Vergangene Termine tragen kein „Aufnehmen“")
        app.segmentedControls.buttons["Anstehend"].tap()
        XCTAssertTrue(settle(record)); record.tap()
        XCTAssertTrue(app.navigationBars["Aus dem Termin aufnehmen"].waitForExistence(timeout: 10))
        let takeTitle = app.switches["calendarTakeTitle"], modelTitle = app.switches["calendarModelTitle"]
        XCTAssertTrue(takeTitle.waitForExistence(timeout: 10))
        for id in ["calendarTakeTitle", "calendarTakeTime", "calendarTakeLocation", "calendarTakeParticipants"] {
            XCTAssertEqual(app.switches[id].value as? String, "0", "\(id) ist zunächst aus")
        }
        XCTAssertFalse(app.switches["calendarTakeAgenda"].exists, "Ein Gerätetermin hat keine Agenda zu übernehmen")
        // Auf kleinen Geräten stehen die unteren Schalter nicht im Bild und damit nicht im Baum: jeden einzeln holen.
        for id in ["calendarModelTitle", "calendarModelTime", "calendarModelLocation", "calendarModelParticipants"] {
            XCTAssertTrue(bring(app.switches[id], in: app), "\(id) ist nicht erreichbar")
            XCTAssertEqual(app.switches[id].value as? String, "0", "\(id) ist zunächst aus")
            XCTAssertFalse(app.switches[id].isEnabled, "\(id) ist ohne Übernahme nicht bedienbar")
        }
        keepScreenshot(app, name: "Termin-Uebernahme-aus")
        // Titel übernehmen, dann auch ans Sprachmodell; ohne Übernahme fällt das Sprachmodell wieder weg.
        flip(takeTitle, on: true, in: app, back: true)
        XCTAssertTrue(bring(modelTitle, in: app)); XCTAssertTrue(modelTitle.isEnabled)
        flip(modelTitle, on: true, in: app)
        flip(takeTitle, on: false, in: app, back: true)
        XCTAssertTrue(bring(modelTitle, in: app))
        XCTAssertEqual(modelTitle.value as? String, "0", "Ohne Übernahme geht nichts ans Sprachmodell")
        XCTAssertFalse(modelTitle.isEnabled)
        flip(takeTitle, on: true, in: app, back: true)
        XCTAssertTrue(bring(modelTitle, in: app))
        XCTAssertEqual(modelTitle.value as? String, "0", "Erneut übernommen bleibt das Sprachmodell aus")
        let people = app.switches["calendarTakeParticipants"]
        XCTAssertTrue(bring(people, in: app, back: true))
        XCTAssertEqual(people.value as? String, "0")
        keepScreenshot(app, name: "Termin-Uebernahme-Titel")
        let next = app.buttons["calendarTakeoverContinue"]
        XCTAssertTrue(bring(next, in: app)); next.tap()
        // Das Blatt „Termine“ schließt; erst die Einwilligung startet die Aufnahme.
        let confirm = app.buttons["consentConfirm"]
        XCTAssertTrue(confirm.waitForExistence(timeout: 15), "Vor der Aufnahme steht die Einwilligung")
        let title = app.textFields.firstMatch
        XCTAssertEqual(title.value as? String, "TEST Jour fixe Digitalisierung", "Der übernommene Titel steht in der Einwilligung")
        // Ohne übernommene Namen und Agenda zeigt die Einwilligung keinen Abschnitt „Aus dem Termin übernommen“.
        XCTAssertFalse(app.descendants(matching: .any)["consentTakeover"].exists, "Nur Übernommenes steht zur Prüfung da")
        keepScreenshot(app, name: "Einwilligung-aus-Termin")
        cancelConsent(app)
        XCTAssertTrue(settle(calendar), "Abbrechen führt zurück nach „Gespräche“")
        XCTAssertFalse(app.buttons["liveMeetingBar"].exists, "Ohne Einwilligung läuft keine Aufnahme")
        // Eine gewöhnliche Aufnahme danach beginnt ohne Angaben aus dem Termin.
        app.buttons["conversationsAdd"].tap()
        let plain = app.buttons["recordMeeting"]
        XCTAssertTrue(plain.waitForExistence(timeout: 10)); plain.tap()
        XCTAssertTrue(confirm.waitForExistence(timeout: 15))
        XCTAssertNotEqual(app.textFields.firstMatch.value as? String, "TEST Jour fixe Digitalisierung", "Abbrechen hat die Übernahme verworfen")
        cancelConsent(app)
        XCTAssertTrue(settle(calendar))
        #endif
    }
    /// I3 Teil B (lva#1138): Auch ein eigener Entwurf lässt sich aufnehmen. Ohne Beginn steht keine Zeit zur Wahl, dafür die
    /// Agenda. „Alle übernehmen“ schaltet nur die Übernahme, nie das Sprachmodell. Alles bleibt bei größter Schrift erreichbar.
    func testCalendarDraftRecordingStaysUsableAtLargestTextSize() throws {
        #if os(iOS)
        let app = XCUIApplication()
        app.launchArguments = ["--calendar-probe", "--calendar-probe-access", "full", "-AppleLanguages", "(de)", "-AppleLocale", "de_DE",
                               "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"]
        app.launch()
        let calendar = app.buttons["conversationsCalendar"]
        XCTAssertTrue(calendar.waitForExistence(timeout: 15)); calendar.tap()
        let record = app.buttons.matching(identifier: "calendarRecordDraft")
            .matching(NSPredicate(format: "label CONTAINS %@", "TEST Rückblick Pilotstart")).firstMatch
        XCTAssertTrue(bring(record, in: app), "„Aufnehmen“ am Entwurf bleibt bei größter Schrift erreichbar")
        keepScreenshot(app, name: "Termine-Aufnehmen-AX5")
        record.tap()
        XCTAssertTrue(app.descendants(matching: .any)["calendarTakeoverEvent"].firstMatch.waitForExistence(timeout: 10))
        let agenda = app.switches["calendarTakeAgenda"]
        XCTAssertTrue(bring(agenda, in: app), "Die Agenda des Entwurfs steht zur Wahl")
        XCTAssertFalse(app.switches["calendarTakeTime"].exists, "Ein Entwurf ohne Beginn hat keine Zeit zu übernehmen")
        keepScreenshot(app, name: "Termin-Uebernahme-AX5")
        let all = app.buttons["calendarTakeAll"]
        XCTAssertTrue(bring(all, in: app)); all.tap()
        XCTAssertTrue(all.waitForNonExistence(timeout: 5))
        let modelAgenda = app.switches["calendarModelAgenda"]
        XCTAssertTrue(bring(modelAgenda, in: app))
        XCTAssertEqual(modelAgenda.value as? String, "0", "„Alle übernehmen“ gibt nichts ans Sprachmodell")
        XCTAssertTrue(modelAgenda.isEnabled)
        keepScreenshot(app, name: "Termin-Uebernahme-AX5-Modell")
        let next = app.buttons["calendarTakeoverContinue"]
        XCTAssertTrue(bring(next, in: app)); next.tap()
        // Variante A (Patrick 10.12.2026): Übernommene Agenda steht vor dem Start zur Prüfung in der Einwilligung.
        let preview = app.descendants(matching: .any)["consentTakeover"].firstMatch
        XCTAssertTrue(preview.waitForExistence(timeout: 15), "Die übernommene Agenda steht in der Einwilligung")
        let point = app.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", "TEST Punkt Rückblick")).firstMatch
        XCTAssertTrue(bring(point, in: app), "Die Agenda ist lesbar")
        keepScreenshot(app, name: "Einwilligung-Uebernahme-AX5")
        let confirm = app.buttons["consentConfirm"]
        // Bei größter Schrift steht die Einwilligung mit Agenda viele Bildschirme lang im Formular (Mac #1206, 16e):
        // `bring` kommt mit kurzen Zügen nicht bis zum Startknopf, `scrollIntoView` wischt ganze Bildschirme.
        XCTAssertTrue(scrollIntoView(confirm, in: app), "Vor der Aufnahme steht die Einwilligung")
        let cancel = app.buttons["Abbrechen"].firstMatch
        XCTAssertTrue(scrollIntoView(cancel, in: app)); cancel.tap()
        XCTAssertTrue(settle(calendar))
        #endif
    }
    /// Variante A (lva#1138, #1206): Eine lange übernommene Agenda steht bei größter Schrift vollständig in der Einwilligung,
    /// und der Startknopf am Ende des Formulars bleibt erreichbar.
    func testCalendarLongAgendaKeepsConsentUsableAtLargestTextSize() throws {
        #if os(iOS)
        let app = XCUIApplication()
        app.launchArguments = ["--calendar-probe", "--calendar-probe-access", "full", "--calendar-probe-long-agenda",
                               "-AppleLanguages", "(de)", "-AppleLocale", "de_DE",
                               "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"]
        app.launch()
        let calendar = app.buttons["conversationsCalendar"]
        XCTAssertTrue(calendar.waitForExistence(timeout: 15)); calendar.tap()
        let record = app.buttons.matching(identifier: "calendarRecordDraft")
            .matching(NSPredicate(format: "label CONTAINS %@", "TEST Rückblick Pilotstart")).firstMatch
        XCTAssertTrue(bring(record, in: app)); record.tap()
        XCTAssertTrue(app.descendants(matching: .any)["calendarTakeoverEvent"].firstMatch.waitForExistence(timeout: 10))
        let all = app.buttons["calendarTakeAll"]
        XCTAssertTrue(bring(all, in: app)); all.tap()
        let next = app.buttons["calendarTakeoverContinue"]
        XCTAssertTrue(bring(next, in: app)); next.tap()
        let preview = app.descendants(matching: .any)["consentTakeover"].firstMatch
        XCTAssertTrue(preview.waitForExistence(timeout: 15), "Die übernommene Agenda steht in der Einwilligung")
        keepScreenshot(app, name: "Einwilligung-lange-Agenda-AX5-oben")
        // Das Formular ist bei größter Schrift viele Bildschirme lang (am 17 Pro über 4000 pt): `bring` mit seinen kurzen,
        // langsamen Zügen reicht dafür nicht, `scrollIntoView` wischt ganze Bildschirme und prüft den Rahmen.
        let last = app.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", "TEST Punkt 14:")).firstMatch
        XCTAssertTrue(scrollIntoView(last, in: app), "Auch der letzte Punkt der Agenda steht da")
        // Jeder Punkt ist ein eigenes Element; der letzte steht wirklich im Bild, nicht nur im Baum.
        let window = app.windows.firstMatch.frame
        XCTAssertLessThanOrEqual(last.frame.maxY, window.maxY, "Punkt 14 endet im sichtbaren Bereich (\(last.frame))")
        XCTAssertGreaterThanOrEqual(last.frame.minY, window.minY, "Punkt 14 beginnt im sichtbaren Bereich (\(last.frame))")
        keepScreenshot(app, name: "Einwilligung-lange-Agenda-AX5-Ende")
        let confirm = app.buttons["consentConfirm"]
        XCTAssertTrue(scrollIntoView(confirm, in: app), "Der Startknopf bleibt am Ende des Formulars erreichbar")
        keepScreenshot(app, name: "Einwilligung-lange-Agenda-AX5-Start")
        let cancel = app.buttons["Abbrechen"].firstMatch
        XCTAssertTrue(scrollIntoView(cancel, in: app)); cancel.tap()
        XCTAssertTrue(settle(calendar))
        #endif
    }
    /// I3 Teil B (lva#1138): Der Vorschlag über der Aufnahme-Kapsel erscheint erst, nachdem das Blatt „Termine“ über den
    /// Kalender-Knopf geöffnet war; „Termin planen“ im Plus-Menü lädt nichts. Ein Tipp öffnet nur die Auswahl, alles ist aus.
    /// „Schließen“ nimmt den Vorschlag weg, bis der Kalender wieder geöffnet wird.
    func testCalendarSuggestionOffersTheRunningAppointmentOnlyAfterACalendarTap() throws {
        #if os(iOS)
        let app = XCUIApplication()
        app.launchArguments = ["--calendar-probe", "--calendar-probe-access", "full", "-AppleLanguages", "(de)", "-AppleLocale", "de_DE",
                               "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryL"]
        app.launch()
        let calendar = app.buttons["conversationsCalendar"]
        XCTAssertTrue(calendar.waitForExistence(timeout: 15))
        let suggestion = app.buttons["calendarSuggestion"]
        XCTAssertFalse(suggestion.exists, "Ohne Tipp auf den Kalender gibt es keinen Vorschlag")
        // „Termin planen“ aus dem Plus-Menü öffnet das Formular und lädt nichts.
        app.buttons["conversationsAdd"].tap()
        let plan = app.buttons["planMeeting"]
        XCTAssertTrue(plan.waitForExistence(timeout: 10)); plan.tap()
        let cancelDraft = app.buttons["calendarDraftCancel"]
        XCTAssertTrue(cancelDraft.waitForExistence(timeout: 10)); cancelDraft.tap()
        XCTAssertTrue(settle(calendar))
        XCTAssertFalse(suggestion.exists, "„Termin planen“ lädt keine Vorschläge")
        // Kalender öffnen und schließen: Der laufende Termin wird vorgeschlagen.
        calendar.tap()
        XCTAssertTrue(app.descendants(matching: .any).matching(identifier: "calendarEventRow").firstMatch.waitForExistence(timeout: 10))
        app.buttons["calendarDone"].tap()
        XCTAssertTrue(suggestion.waitForExistence(timeout: 30), "Nach dem Blick in die Termine steht der laufende Termin über der Kapsel")
        XCTAssertTrue(suggestion.label.contains("TEST Jour fixe Digitalisierung"), suggestion.label)
        XCTAssertTrue(app.buttons["record"].exists, "Die Aufnahme-Kapsel bleibt darunter stehen")
        keepScreenshot(app, name: "Gespraeche-Terminvorschlag")
        XCTAssertTrue(settle(suggestion)); suggestion.tap()
        XCTAssertTrue(app.descendants(matching: .any)["calendarTakeoverEvent"].firstMatch.waitForExistence(timeout: 10))
        XCTAssertEqual(app.switches["calendarTakeTitle"].value as? String, "0", "Auch aus dem Vorschlag ist alles zunächst aus")
        XCTAssertFalse(app.buttons["consentConfirm"].exists, "Der Tipp auf den Vorschlag startet nichts")
        app.buttons["calendarSuggestionCancel"].tap()
        XCTAssertTrue(settle(suggestion), "Abbrechen lässt den Vorschlag stehen")
        // Schließen nimmt ihn weg; ein neuer Tipp auf den Kalender bringt ihn zurück.
        app.buttons["calendarSuggestionDismiss"].tap()
        XCTAssertTrue(suggestion.waitForNonExistence(timeout: 5))
        calendar.tap()
        XCTAssertTrue(app.buttons["calendarDone"].waitForExistence(timeout: 10)); app.buttons["calendarDone"].tap()
        XCTAssertTrue(suggestion.waitForExistence(timeout: 30))
        XCTAssertTrue(settle(suggestion)); suggestion.tap()
        flip(app.switches["calendarTakeTitle"], on: true, in: app)
        let next = app.buttons["calendarTakeoverContinue"]
        XCTAssertTrue(bring(next, in: app)); next.tap()
        XCTAssertTrue(app.buttons["consentConfirm"].waitForExistence(timeout: 15), "Vor der Aufnahme steht die Einwilligung")
        XCTAssertEqual(app.textFields.firstMatch.value as? String, "TEST Jour fixe Digitalisierung")
        cancelConsent(app)
        XCTAssertTrue(settle(calendar))
        #endif
    }
    /// I3 Teil B (lva#1138): Läuft schon eine Besprechung, sagt das Blatt das und lässt „Aufnehmen“ aus; es öffnet keine zweite.
    func testCalendarRecordingIsOffWhileAMeetingRuns() throws {
        #if os(iOS)
        let app = XCUIApplication()
        app.launchArguments = ["--calendar-probe", "--calendar-probe-access", "full", "--live-stand-probe", "-AppleLanguages", "(de)",
                               "-AppleLocale", "de_DE", "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryL"]
        app.launch()
        let add = app.buttons["conversationsAdd"]
        XCTAssertTrue(add.waitForExistence(timeout: 15)); add.tap()
        let meeting = app.buttons["recordMeeting"]
        XCTAssertTrue(meeting.waitForExistence(timeout: 10)); meeting.tap()
        let minimize = app.buttons["liveMinimize"]
        XCTAssertTrue(minimize.waitForExistence(timeout: 10)); XCTAssertTrue(settle(minimize)); minimize.tap()
        XCTAssertTrue(settle(app.buttons["liveMeetingBar"]))
        let calendar = app.buttons["conversationsCalendar"]
        XCTAssertTrue(settle(calendar)); calendar.tap()
        XCTAssertTrue(app.descendants(matching: .any)["calendarRecordingBlocked"].firstMatch.waitForExistence(timeout: 10),
                      "Das Blatt sagt, warum sich gerade nichts aufnehmen lässt")
        let record = app.buttons.matching(identifier: "calendarRecordEvent").firstMatch
        XCTAssertTrue(record.waitForExistence(timeout: 10))
        XCTAssertFalse(record.isEnabled, "Während einer Besprechung öffnet „Aufnehmen“ keine zweite")
        keepScreenshot(app, name: "Termine-Aufnahme-laeuft")
        #endif
    }
    /// Angaben aus dem Termin während der Besprechung ändern oder zurücknehmen (I3 Teil B, lva#1138): Das Menü der
    /// Live-Ansicht öffnet dieselben getrennten Schalter mit dem, was gerade gilt. Gesichert wird erst nach einer Änderung;
    /// was nicht mehr übernommen wird, geht auch nicht mehr an das Sprachmodell. Der Termin der Probe ist erfunden.
    func testCalendarGrantsChangeDuringTheMeetingAndWithdrawalTakesTheModelAlong() throws {
        #if os(iOS)
        let app = XCUIApplication()
        app.launchArguments = ["--calendar-probe", "--live-stand-probe", "--live-calendar-probe", "-AppleLanguages", "(de)",
                               "-AppleLocale", "de_DE", "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryL"]
        app.launch()
        let add = app.buttons["conversationsAdd"]
        XCTAssertTrue(add.waitForExistence(timeout: 15)); add.tap()
        let meeting = app.buttons["recordMeeting"]
        XCTAssertTrue(meeting.waitForExistence(timeout: 10)); meeting.tap()
        liveMenu(app, item: "liveCalendarGrants")
        let sheet = app.descendants(matching: .any)["calendarGrants"].firstMatch
        XCTAssertTrue(sheet.waitForExistence(timeout: 10))
        let save = app.buttons["calendarGrantsSave"], cancel = app.buttons["calendarGrantsCancel"]
        XCTAssertTrue(save.waitForExistence(timeout: 5))
        XCTAssertFalse(save.isEnabled, "Ohne Änderung gibt es nichts zu sichern")
        let takeTitle = app.switches["calendarTakeTitle"], modelTitle = app.switches["calendarModelTitle"]
        XCTAssertTrue(takeTitle.waitForExistence(timeout: 10))
        XCTAssertEqual(takeTitle.value as? String, "1", "Das Blatt beginnt mit dem, was gerade gilt")
        XCTAssertEqual(app.switches["calendarTakeParticipants"].value as? String, "1")
        XCTAssertEqual(app.switches["calendarTakeLocation"].value as? String, "0")
        XCTAssertTrue(bring(modelTitle, in: app))
        XCTAssertEqual(modelTitle.value as? String, "1")
        XCTAssertFalse(app.switches["calendarModelLocation"].isEnabled, "Nicht Übernommenes lässt sich nicht an das Sprachmodell geben")
        keepScreenshot(app, name: "Termin-Angaben-waehrend-der-Aufnahme")
        // Titel zurücknehmen: Die Weitergabe an das Sprachmodell fällt mit.
        flip(takeTitle, on: false, in: app)
        XCTAssertTrue(bring(modelTitle, in: app))
        XCTAssertEqual(modelTitle.value as? String, "0", "Ohne Übernahme geht nichts ans Sprachmodell")
        XCTAssertFalse(modelTitle.isEnabled)
        XCTAssertTrue(save.isEnabled); save.tap()
        let closed = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == false"), object: sheet)
        XCTAssertEqual(XCTWaiter.wait(for: [closed], timeout: 10), .completed, "Nach dem Sichern schließt das Blatt")
        // Beim nächsten Öffnen gilt die Änderung; Abbrechen ändert nichts.
        liveMenu(app, item: "liveCalendarGrants")
        XCTAssertTrue(takeTitle.waitForExistence(timeout: 10))
        XCTAssertEqual(takeTitle.value as? String, "0")
        flip(takeTitle, on: true, in: app)
        XCTAssertTrue(cancel.isEnabled); cancel.tap()
        XCTAssertEqual(XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == false"), object: sheet)], timeout: 10), .completed)
        liveMenu(app, item: "liveCalendarGrants")
        XCTAssertTrue(takeTitle.waitForExistence(timeout: 10))
        XCTAssertEqual(takeTitle.value as? String, "0", "Abbrechen lässt die Freigaben, wie sie waren")
        #endif
    }
    /// Einwilligung vor der Aufnahme (lva#1194): Fehlt eine Angabe, sagt das Blatt, welche, statt nur einen blassen Knopf zu
    /// zeigen. Der Startknopf steht ohne Scrollen im Bild; ein Tipp auf den Hinweis springt in das fehlende Feld.
    func testConsentSaysWhatIsMissingAndKeepsStartInReach() throws {
        #if os(iOS)
        let app = XCUIApplication()
        app.launchArguments = ["-AppleLanguages", "(de)", "-AppleLocale", "de_DE", "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryL"]
        app.launch()
        let add = app.buttons["conversationsAdd"]
        XCTAssertTrue(add.waitForExistence(timeout: 15)); add.tap()
        let meeting = app.buttons["recordMeeting"]
        XCTAssertTrue(meeting.waitForExistence(timeout: 10)); meeting.tap()
        let confirm = app.buttons["consentConfirm"]
        XCTAssertTrue(confirm.waitForExistence(timeout: 15))
        XCTAssertTrue(confirm.isHittable, "Der Startknopf steht ohne Scrollen im Bild")
        // „Verantwortlich“ bleibt über Läufe gespeichert: ein früherer Eintrag wird erst geleert.
        let controller = app.textFields["consentController"]
        XCTAssertTrue(bring(controller, in: app))
        if let old = controller.value as? String, !old.isEmpty, old != controller.placeholderValue {
            controller.coordinate(withNormalizedOffset: CGVector(dx: 0.95, dy: 0.5)).tap()
            controller.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: old.count))
        }
        let missing = app.buttons["consentMissing"]
        XCTAssertTrue(missing.waitForExistence(timeout: 5), "Ohne Verantwortlichen sagt das Blatt, was fehlt")
        XCTAssertTrue(missing.label.contains("wer verantwortlich ist"), missing.label)
        XCTAssertFalse(confirm.isEnabled, "Ohne Verantwortlichen startet nichts")
        XCTAssertTrue(confirm.isHittable)
        keepScreenshot(app, name: "Einwilligung-fehlt")
        // Der Hinweis springt in das fehlende Feld; ausgefüllt verschwindet er, und der Start ist frei.
        missing.tap()
        app.typeText("TEST Amt 12")
        XCTAssertTrue(missing.waitForNonExistence(timeout: 5))
        XCTAssertEqual(controller.value as? String, "TEST Amt 12", "Der Tipp auf den Hinweis hat das fehlende Feld geöffnet")
        XCTAssertTrue(confirm.isEnabled)
        keepScreenshot(app, name: "Einwilligung-vollstaendig")
        cancelConsent(app)
        XCTAssertTrue(settle(add), "Abbrechen startet nichts")
        XCTAssertFalse(app.buttons["liveMeetingBar"].exists)
        #endif
    }
    /// Kopfzeilen der drei Reiter zur Laufzeit (lva#1198, Rückmeldung vom Gerät 05.12.2026): In der Kopfleiste stehen genau
    /// zwei Symbole, Ablage und Plus (in „Gespräche“ seit I3 Kalender und Plus), also auch kein Überlauf-„…“ ohne Funktion. Der Titel steht links am Inhaltsrand,
    /// frisch geöffnet und nach dem Scrollen. Gezählt und gemessen wird, was die App wirklich anzeigt, nicht der Quelltext.
    /// Der kleine Titel nach dem Scrollen ist nur erreichbar, wenn die Liste lang genug ist; der Test hält fest,
    /// welcher Zustand gemessen wurde (lange Testlisten: Folgepunkt in lva#1194).
    func testTabHeadersCarryThreeSymbolsAndTitlesSitLeft() {
        let app = XCUIApplication()
        // Feste Sprache: Die Reiter und Titel werden über ihre deutschen Namen gesucht.
        app.launchArguments = ["--original-playback-probe", "-AppleLanguages", "(de)", "-AppleLocale", "de_DE"]
        app.launch()
        for (tab, first, plus, more) in [("Gespräche", "conversationsCalendar", "conversationsAdd", "conversationsMore"),
                                         ("Vorlesen", "ablageButton", "pagesAdd", "pagesMore"),
                                         ("Bibliothek", "ablageButton", "libraryAdd", "libraryMore")] {
            let button = app.tabBars.buttons[tab]
            XCTAssertTrue(button.waitForExistence(timeout: 15), "Reiter \(tab) fehlt"); button.tap()
            let freshTitle = checkHeader(app, tab: tab, first: first, plus: plus, more: more, state: "frisch")
            keepScreenshot(app, name: "Kopfzeile-\(tab)-frisch")
            // Der große Titel steht vollständig neben den drei Symbolen, nicht „Gesprä…“ (Mac-Bilder zu #1206, 17 Pro): Sein
            // Rahmen ist so breit wie der ganze Text im Großtitel-Schnitt (34 pt, fett). Gekürzt maß er 144 statt 172 pt.
            #if canImport(UIKit)
            let needed = (tab as NSString).size(withAttributes: [.font: UIFont.systemFont(ofSize: 34, weight: .bold)]).width
            XCTAssertGreaterThanOrEqual(freshTitle.width, needed - 2,
                                        "\(tab) (frisch): Der Titel ist gekürzt (\(freshTitle.width) statt \(needed) pt)")
            #endif
            let fresh = freshTitle.height
            app.swipeUp()
            let scrolled = checkHeader(app, tab: tab, first: first, plus: plus, more: more, state: "gescrollt").height
            // Der Wechsel vom großen zum kleinen Titel zeigt sich an der Höhe der Titelzeile.
            let small = scrolled < fresh - 4
            XCTContext.runActivity(named: "\(tab): nach dem Scrollen \(small ? "kleiner Titel" : "großer Titel, Liste zu kurz zum Scrollen") gemessen (\(fresh) → \(scrolled) pt)") { _ in }
            keepScreenshot(app, name: "Kopfzeile-\(tab)-" + (small ? "klein" : "gescrollt"))
            app.swipeDown()
        }
    }
    /// lva#1194 (Mac-Bilder zu #1206): Bei größter Schrift stand der Titel neben den drei Symbolen gekürzt („Gespr…“).
    /// `.tabTitleMode()` setzt ihn bei Bedienungshilfen-Größen in eigene Zeile; gemessen wird, dass er ganz dasteht.
    func testTabTitlesStayWholeAtLargestTextSize() {
        let app = XCUIApplication()
        app.launchArguments = ["--original-playback-probe", "-AppleLanguages", "(de)", "-AppleLocale", "de_DE",
                               "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"]
        app.launch()
        for (tab, first, plus, more) in [("Gespräche", "conversationsCalendar", "conversationsAdd", "conversationsMore"),
                                         ("Vorlesen", "ablageButton", "pagesAdd", "pagesMore"),
                                         ("Bibliothek", "ablageButton", "libraryAdd", "libraryMore")] {
            let button = app.tabBars.buttons[tab]
            XCTAssertTrue(button.waitForExistence(timeout: 15), "Reiter \(tab) fehlt"); button.tap()
            let title = checkHeader(app, tab: tab, first: first, plus: plus, more: more, state: "AX5")
            keepScreenshot(app, name: "Kopfzeile-\(tab)-AX5")
            #if canImport(UIKit)
            // Großtitel-Schrift bei AX5 (34 pt fett, mit der Schriftgrößen-Kurve von `.largeTitle` skaliert) und die Breite
            // des ganzen Texts darin; gekürzt fehlte fast die Hälfte. Toleranz nur für Rundung (2 pt).
            let ax5 = UITraitCollection(preferredContentSizeCategory: .accessibilityExtraExtraExtraLarge)
            let font = UIFontMetrics(forTextStyle: .largeTitle)
                .scaledFont(for: UIFont.systemFont(ofSize: 34, weight: .bold), compatibleWith: ax5)
            let needed = (tab as NSString).size(withAttributes: [.font: font]).width
            XCTContext.runActivity(named: "\(tab) (AX5): Titel \(title.width)×\(title.height) pt, Großtitel \(font.pointSize) pt, ganzer Text \(needed) pt") { _ in }
            XCTAssertGreaterThanOrEqual(title.width, needed - 2,
                                        "\(tab) (AX5): Der Titel ist gekürzt (\(title.width) statt \(needed) pt)")
            #endif
        }
    }
    /// Zählt die antippbaren Knöpfe der Kopfleiste und misst, wo der Titel steht. Gibt den Rahmen des Titels zurück.
    @discardableResult
    private func checkHeader(_ app: XCUIApplication, tab: String, first: String, plus: String, more: String, state: String,
                             file: StaticString = #filePath, line: UInt = #line) -> CGRect {
        let bar = app.navigationBars.firstMatch
        XCTAssertTrue(bar.waitForExistence(timeout: 10), "\(tab) (\(state)): Die Kopfleiste fehlt", file: file, line: line)
        // Nur der Titel in der Kopfleiste zählt, und nur, wenn er sichtbar ist und still steht. Mit großem Titel in eigener
        // Zeile (`.large`, Bedienungshilfen-Größen) kann ein ausgeblendeter kleiner Titel daneben im Baum stehen: Es zählt
        // der sichtbare, höchste.
        let matches = bar.staticTexts.matching(NSPredicate(format: "label == %@", tab))
        var title = matches.firstMatch
        let end = Date().addingTimeInterval(10)
        repeat {
            if let shown = matches.allElementsBoundByIndex.filter({ $0.exists && $0.isHittable })
                .max(by: { $0.frame.height < $1.frame.height }) { title = shown; break }
            Thread.sleep(forTimeInterval: 0.25)
        } while Date() < end
        XCTAssertTrue(settle(title), "\(tab) (\(state)): Der Titel steht nicht sichtbar in der Kopfleiste", file: file, line: line)
        XCTAssertTrue(settle(app.buttons[plus]), "\(tab) (\(state)): Das Plus-Menü fehlt in der Kopfleiste", file: file, line: line)
        XCTAssertTrue(settle(app.buttons[more]), "\(tab) (\(state)): Das Menü „Mehr“ fehlt in der Kopfleiste", file: file, line: line)
        let symbols = bar.buttons.allElementsBoundByIndex.filter { $0.exists && $0.isHittable }
        // Um ein Menü mit eigenem Etikett legt die Kopfleiste eine Hülle ohne Namen und Kennung, deckungsgleich mit dem
        // Menü (am Mac gemessen, lva#1198). Sie ist kein eigenes Symbol; ein namenloser Knopf, der ein Menü nur berührt
        // oder an anderer Stelle steht (etwa das „…“ für verdrängte Symbole), schon.
        let menu = app.buttons[plus].frame, moreFrame = app.buttons[more].frame
        let shown = symbols.filter { !($0.identifier.isEmpty && $0.label.isEmpty && (Self.covers($0.frame, menu) || Self.covers($0.frame, moreFrame))) }
        let names = shown.map { $0.identifier.isEmpty ? "„" + $0.label + "“ bei \($0.frame)" : $0.identifier }.sorted()
        XCTAssertEqual(names, [first, plus, more].sorted(),
                       "\(tab) (\(state)): In der Kopfleiste stehen genau \(first), Plus und Mehr", file: file, line: line)
        // Reihenfolge: erstes Symbol, Plus, „Mehr“ ganz rechts.
        XCTAssertLessThan(app.buttons[first].frame.midX, menu.midX, "\(tab) (\(state)): \(first) steht links vom Plus", file: file, line: line)
        XCTAssertLessThan(menu.midX, moreFrame.midX, "\(tab) (\(state)): „Mehr“ steht rechts vom Plus", file: file, line: line)
        // Alle Symbole sind mindestens 44 pt breit. Die Höhe gibt die Kopfleiste vor: iOS 26 meldet für ihre Knöpfe
        // 36 pt, auch beim Ablage-Knopf mit 44-pt-Rahmen (am Mac gemessen, lva#1198); weniger wäre ein Fehler.
        for symbol in shown {
            let size = symbol.frame.size
            XCTContext.runActivity(named: "\(tab) (\(state)): \(symbol.identifier) misst \(size.width)×\(size.height) pt") { _ in }
            XCTAssertGreaterThanOrEqual(size.width, 44 - 0.5,
                                        "\(tab) (\(state)): \(symbol.identifier) ist schmaler als 44 pt (\(symbol.frame))", file: file, line: line)
            XCTAssertGreaterThanOrEqual(size.height, 36 - 0.5,
                                        "\(tab) (\(state)): \(symbol.identifier) ist niedriger als 36 pt (\(symbol.frame))", file: file, line: line)
        }
        // Links gesetzt beginnt der Titel am Inhaltsrand (16 bis 20 pt); mittig gesetzt begänne er weit rechts davon.
        // Die führende Kante hängt nicht von der Länge des Titels ab.
        let frame = title.frame
        XCTAssertLessThanOrEqual(frame.minX, bar.frame.minX + 32,
                                 "\(tab) (\(state)): Der Titel beginnt links am Inhaltsrand, nicht mittig (Rahmen \(frame))", file: file, line: line)
        return frame
    }
    /// Zwei Rahmen decken sich, wenn ihre Schnittfläche mindestens 80 % des kleineren ausmacht (Rundung, Hülle mit Rand).
    private static func covers(_ one: CGRect, _ other: CGRect) -> Bool {
        let shared = one.intersection(other)
        let smaller = min(one.width * one.height, other.width * other.height)
        guard !shared.isNull, smaller > 0 else { return false }
        return shared.width * shared.height >= 0.8 * smaller
    }
    /// Wartet, bis ein Element antippbar ist und sich nicht mehr bewegt (Blatt schließt, Liste scrollt nach).
    private func settle(_ element: XCUIElement, timeout: TimeInterval = 8) -> Bool {
        guard element.waitForExistence(timeout: timeout) else { return false }
        let end = Date().addingTimeInterval(timeout)
        var last = CGRect.null
        while Date() < end {
            let frame = element.frame
            if element.isHittable, frame == last { return true }
            last = frame
            Thread.sleep(forTimeInterval: 0.5)
        }
        return false
    }
    /// Zieht den Inhalt in kleinen Schritten nach oben, bis das Element antippbar ist und still steht. Mit `above`
    /// zählt stattdessen, dass es ganz über diesem Element steht (für Text, der kein Knopf ist).
    /// Stellt einen Schalter in einer Listenzeile. Ein Tipp in die Zeilenmitte trifft den Schalter dort nicht immer; getippt
    /// wird deshalb zuerst der Schalter selbst. Wartet, bis der Wert angekommen ist.
    private func flip(_ toggle: XCUIElement, on: Bool, in app: XCUIApplication, back: Bool = false,
                      file: StaticString = #filePath, line: UInt = #line) {
        let wanted = on ? "1" : "0"
        XCTAssertTrue(bring(toggle, in: app, back: back), "Der Schalter ist nicht erreichbar", file: file, line: line)
        guard toggle.value as? String != wanted else { return }
        func reached() -> Bool {
            let done = XCTNSPredicateExpectation(predicate: NSPredicate(format: "value == %@", wanted), object: toggle)
            return XCTWaiter.wait(for: [done], timeout: 3) == .completed
        }
        let inner = toggle.switches.firstMatch
        if inner.exists { inner.tap() } else { toggle.coordinate(withNormalizedOffset: CGVector(dx: 0.92, dy: 0.5)).tap() }
        if reached() { return }
        toggle.tap()
        XCTAssertTrue(reached(), "Schalter steht nicht auf \(wanted)", file: file, line: line)
    }
    /// Bricht die Einwilligung ab. „Abbrechen“ steht unter dem Startknopf am Ende des Formulars; auf kleinen Geräten liegt
    /// es unter dem Bild und fehlt dann im Baum (am Mac gemessen, 06.12.2026).
    private func cancelConsent(_ app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
        let cancel = app.buttons["Abbrechen"].firstMatch
        XCTAssertTrue(bring(cancel, in: app), "„Abbrechen“ der Einwilligung ist nicht erreichbar", file: file, line: line)
        cancel.tap()
    }
    /// `back` zieht den Inhalt in die andere Richtung, für ein Element, das weiter oben steht als das zuletzt geholte.
    private func bring(_ element: XCUIElement, in app: XCUIApplication, at y: CGFloat = 0.7, above bar: XCUIElement? = nil, drags: Int = 30,
                       back: Bool = false) -> Bool {
        for _ in 0..<drags {
            if element.exists {
                if let bar {
                    if element.frame.minY > 0, element.frame.maxY <= bar.frame.minY { return true }
                } else if element.isHittable {
                    return settle(element)
                }
            }
            let start = back ? y - 0.2 : y
            let from = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: start))
            let to = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: back ? start + 0.15 : start - 0.15))
            from.press(forDuration: 0.05, thenDragTo: to, withVelocity: .slow, thenHoldForDuration: 0.2)
        }
        return false
    }
    /// Wischt in langen Formularen ganze Bildschirme, bis das Element vollständig im Fenster steht; liegt es darüber, zurück.
    /// Für sehr lange Inhalte (größte Schrift), bei denen `bring` mit kurzen Zügen nicht ankommt.
    private func scrollIntoView(_ element: XCUIElement, in app: XCUIApplication, swipes: Int = 40) -> Bool {
        let window = app.windows.firstMatch.frame
        for _ in 0..<swipes {
            if element.exists {
                let frame = element.frame
                if frame.minY >= window.minY, frame.maxY <= window.maxY, element.isHittable { return settle(element) }
                // Halb oben angeschnitten: nur ein kurzer Zug zurück, damit es nicht um das Ziel pendelt.
                if frame.minY < window.minY {
                    let start = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.4))
                    start.press(forDuration: 0.05, thenDragTo: start.withOffset(CGVector(dx: 0, dy: min(window.minY - frame.minY + 40, window.height * 0.4))))
                    continue
                }
            }
            app.swipeUp(velocity: .slow)
        }
        // Nach dem letzten Wisch noch einmal prüfen.
        guard element.exists else { return false }
        let frame = element.frame
        return frame.minY >= window.minY && frame.maxY <= window.maxY && element.isHittable && settle(element)
    }
    /// Nur beobachten: kein Swipe/Tipp darf einen fehlenden Zitat-Scroll im Produkt verdecken.
    /// Synchrones Polling auf MainActor vermeidet nichtisolierte NSPredicate-Callbacks unter Swift 6.
    private func waitForCitationInViewport(_ cited: XCUIElement, quote: XCUIElement, in app: XCUIApplication,
                                           timeout: TimeInterval = 8) -> Bool {
        let scroll = app.scrollViews.containing(.any, identifier: "meetingSegmentCited").firstMatch
        let band = app.buttons["Meine Notizen"]
        let end = Date().addingTimeInterval(timeout)
        while Date() < end {
            if cited.exists, quote.exists, scroll.exists, band.exists, quote.isHittable {
                var viewport = scroll.frame.intersection(app.frame)
                // Der angeheftete Reiter überdeckt den oberen Teil des ScrollViews.
                let top = max(viewport.minY, band.frame.maxY)
                viewport = CGRect(x: viewport.minX, y: top, width: viewport.width, height: max(0, viewport.maxY - top))
                if !viewport.isEmpty, !cited.frame.isEmpty, !quote.frame.isEmpty,
                   viewport.contains(cited.frame), viewport.contains(quote.frame) { return true }
            }
            Thread.sleep(forTimeInterval: 0.2)
        }
        return false
    }
    private func openAssistant(_ app: XCUIApplication) {
        app.buttons["conversationControls"].firstMatch.tap()
        let handsFree = app.switches["handsFreeEnabled"]
        XCTAssertTrue(handsFree.waitForExistence(timeout: 5))
        if handsFree.value as? String != "1" { handsFree.tap() }
        app.buttons["record"].tap()
        XCTAssertTrue(app.buttons["assistantClose"].waitForExistence(timeout: 10))
    }
    private func closeAssistant(_ app: XCUIApplication) {
        app.buttons["assistantClose"].tap()
        let handsFree = app.switches["handsFreeEnabled"]
        XCTAssertTrue(handsFree.waitForExistence(timeout: 10))
        if handsFree.value as? String == "1" { handsFree.tap() }
    }
    /// Schließt die Modellwahl (seit dem Sprechen-Redesign P1 ein Menü, vorher ein `confirmationDialog`): „Abbrechen“, wenn es das
    /// gibt; sonst die Zeile „Apple-Systemmodell“ selbst (ein Tipp auf einen Menüeintrag schließt das Menü).
    /// Mit `--assistant-no-model` bleibt der Zustand „Kein Modell“: der Controller baut dann nie ein Modell und merkt sich die
    /// Wahl nicht (`AssistantEngine.make`, `AssistantController.selectModel`). Wartet, bis die Option verschwunden ist.
    private func dismissModelChoice(_ app: XCUIApplication) {
        let option = app.buttons["Apple-Systemmodell"]
        let cancel = app.buttons["Abbrechen"].firstMatch
        if cancel.waitForExistence(timeout: 2) {
            cancel.tap()
        } else {
            XCTAssertTrue(option.exists, "weder „Abbrechen“ noch die Option sind da")
            option.tap()
        }
        expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: option)
        waitForExpectations(timeout: 5)
    }
    /// Ohne Modell: kurzer Hinweis mit zwei Wegen heraus, Hauptknopf „Modell auswählen“, kein Stumm-Knopf. Der Einstieg lädt nicht
    /// zum Sprechen ein („Sprich einfach los“ nur mit geladenem Modell), und die Knöpfe im Hinweis sind mindestens 44 pt hoch.
    func testAssistantWithoutModelOffersModelChoice() throws {
        let app = XCUIApplication()
        app.launchArguments = ["--no-handsfree", "--assistant-no-model"]
        app.launch()
        openAssistant(app)
        XCTAssertTrue(app.staticTexts["Kein Modell verfügbar."].waitForExistence(timeout: 10))
        let choose = app.buttons["assistantChooseModel"]
        XCTAssertTrue(choose.waitForExistence(timeout: 5))
        XCTAssertEqual(choose.label, "Modell auswählen")
        XCTAssertEqual(app.buttons["assistantNoticeChooseModel"].label, "Modell auswählen")
        XCTAssertEqual(app.buttons["assistantNoticeLocalModels"].label, "Lokale Modelle öffnen")
        XCTAssertTrue(app.staticTexts["Zuerst ein Modell wählen"].exists, "ohne Modell steht der Weg zur Modellwahl im Einstieg")
        XCTAssertFalse(app.staticTexts["Sprich einfach los"].exists, "keine Einladung zum Sprechen ohne geladenes Modell")
        XCTAssertTrue(app.staticTexts["Ein Vorschlag öffnet zuerst die Modellauswahl"].exists, "der Hinweis unter den Vorschlägen sagt, wohin ein Tipp führt")
        XCTAssertFalse(app.staticTexts["Oder tippe auf einen Vorschlag"].exists, "ohne Modell führt der Vorschlag nicht zur Antwort")
        for id in ["assistantNoticeChooseModel", "assistantNoticeLocalModels"] {
            XCTAssertGreaterThanOrEqual(app.buttons[id].frame.height, 44, "Tippfläche von \(id) mindestens 44 pt hoch")
        }
        XCTAssertFalse(app.buttons["assistantMute"].exists, "ohne Modell gibt es weder Stumm noch Pause")
        XCTAssertFalse(app.buttons["assistantKeyboard"].exists)
        keepScreenshot(app, name: "Gespraech-ohne-Modell")
        choose.tap()
        XCTAssertTrue(app.buttons["Apple-Systemmodell"].waitForExistence(timeout: 5))
        dismissModelChoice(app)
        // Die Vorschläge im Einstieg führen ohne Modell ebenfalls zur Modellwahl.
        let suggestion = app.buttons["Worum geht es in meinem aktuellen Buch?"]
        XCTAssertTrue(suggestion.waitForExistence(timeout: 5))
        suggestion.tap()
        XCTAssertTrue(app.buttons["Apple-Systemmodell"].waitForExistence(timeout: 5))
        dismissModelChoice(app)
        app.buttons["assistantNoticeLocalModels"].tap()
        XCTAssertTrue(app.buttons["Fertig"].waitForExistence(timeout: 10))
        app.buttons["Fertig"].tap()
        XCTAssertTrue(app.buttons["assistantChooseModel"].waitForExistence(timeout: 10))
        closeAssistant(app)
    }
    /// Der freie Modus ist hart abgeschaltet (`AssistantUnsourcedConsent.isReleased == false`, Entscheidung zu lva#494): Das Menü hat
    /// keinen Schalter „Antworten ohne Quelle“, es gibt keine Rückfrage, keinen Knopf „Ohne Quelle fortsetzen“ und keine Zustandszeile
    /// „Antwortet ohne Quelle“; auch der Weg dorthin („Weiter ohne Quelle“, Fortsetzen-Knopf) ist aus der Ansicht entfernt. Ein früher
    /// gespeicherter Schalter ändert nichts: Die Ansicht liest ihn nicht mehr, der Kern bleibt auf `isReleased == false`.
    func testAssistantHasNoSwitchForUnsourcedAnswers() throws {
        let app = XCUIApplication()
        app.launchArguments = ["--no-handsfree", "--assistant-no-model"]
        app.launch()
        openAssistant(app)
        let state = app.descendants(matching: .any)["assistantState"]
        XCTAssertTrue(state.waitForExistence(timeout: 10))
        XCTAssertFalse(state.label.contains("Antwortet ohne Quelle"), "es gibt keinen freien Zustand: \(state.label)")
        app.buttons["assistantMenu"].tap()
        let newConversation = app.descendants(matching: .any).matching(NSPredicate(format: "label == %@", "Neues Gespräch")).firstMatch
        XCTAssertTrue(newConversation.waitForExistence(timeout: 5), "das Menü ist offen")
        let toggle = app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ OR label == %@", "assistantUnsourced", "Antworten ohne Quelle")).firstMatch
        XCTAssertFalse(toggle.exists, "der Schalter „Antworten ohne Quelle“ existiert nicht")
        XCTAssertFalse(app.alerts["Antworten ohne Quelle einschalten?"].exists)
        XCTAssertFalse(app.buttons["Ohne Quelle fortsetzen"].exists)
        XCTAssertFalse(app.buttons["assistantResumeFree"].exists, "der Fortsetzen-Knopf des freien Modus existiert nicht mehr")
        keepScreenshot(app, name: "Gespraech-Menue-ohne-Schalter")
        // Menü schließen: Tipp an den linken Rand, außerhalb des rechtsbündigen Menüs (dessen erste Zeile ist seit P1 „Neues Gespräch“).
        app.windows.firstMatch.coordinate(withNormalizedOffset: CGVector(dx: 0.01, dy: 0.5)).tap()
        XCTAssertTrue(newConversation.waitForNonExistence(timeout: 5))
        XCTAssertFalse(app.buttons["Ohne Quelle fortsetzen"].exists)
        XCTAssertFalse(app.buttons["assistantResumeFree"].exists)
        XCTAssertFalse(app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS[c] %@", "ohne Quelle")).firstMatch.exists,
                       "nirgends in der Ansicht steht „ohne Quelle“ (leerer Verlauf, kein alter Beitrag)")
        closeAssistant(app)
    }
    /// Beispielrunde (`--assistant-demo-quote`, nur Debug-Bau): ein wörtlicher Auszug (ganzer Block) mit Quellzeile „Wörtlicher
    /// Auszug aus … · S. 12“, ohne Modell, Abruf, Speicher und Protokoll, dazu der feste Satz im Hinweisbereich.
    /// Die hörbare Ansage („Wörtlicher Auszug aus ‚Beispielbuch‘:“) erscheint in der Ansicht nie; sichtbar sind der Auszug samt Quelle.
    /// Es gibt keine Runde ohne Quelle (der freie Modus ist abgeschaltet): weder einen Satz ohne Quelle noch die Kennzeichnung.
    func testAssistantDemoQuoteShowsOnlyTheQuoteWithItsSourceLine() throws {
        let app = XCUIApplication()
        app.launchArguments = ["--no-handsfree", "--assistant-no-model", "--assistant-demo-quote"]
        app.launch()
        openAssistant(app)
        func element(_ predicate: NSPredicate) -> XCUIElement { app.descendants(matching: .any).matching(predicate).firstMatch }
        func label(_ text: String) -> XCUIElement { element(NSPredicate(format: "label == %@", text)) }
        XCTAssertTrue(label("Du: Was steht im Beispielbuch über die Planung?").waitForExistence(timeout: 10))
        let quote = element(NSPredicate(format: "label BEGINSWITH %@", "Wörtlicher Auszug aus Beispielbuch · S. 12: Anna übernimmt die Planung"))
        XCTAssertTrue(quote.waitForExistence(timeout: 5), "Auszug mit Quellzeile")
        XCTAssertTrue(label("Antworten sind wörtliche Auszüge aus deinen Inhalten. Ein Auszug kann unvollständig sein oder Zusammenhang auslassen.").exists,
                      "der feste Satz zur Kennzeichnung steht im Hinweisbereich")
        XCTAssertFalse(label("Du: Wie hoch ist der Mont Blanc?").exists, "keine Runde ohne Quelle")
        XCTAssertFalse(element(NSPredicate(format: "label CONTAINS %@", "Mont Blanc")).exists)
        XCTAssertFalse(element(NSPredicate(format: "label CONTAINS %@", "Ohne Quelle")).exists, "keine Kennzeichnung „Ohne Quelle“")
        XCTAssertFalse(label("Hinweis: Allgemeinwissen · ohne Quelle").exists)
        XCTAssertFalse(app.staticTexts["Kein Modell verfügbar."].exists, "die Beispielrunde startet kein Modell")
        keepScreenshot(app, name: "Gespraech-Zitat")
        closeAssistant(app)
    }
    /// Marke je Block (`--assistant-demo-multi`, nur Debug-Bau): eine Antwort mit drei wörtlichen Auszügen aus zwei Quellen (einer
    /// davon mehrzeilig) und einer festen Antwort. Jeder Block hat seine eigene Quellzeile (Auszug) oder seine Kennzeichnung
    /// (fester Satz); eine gesammelte Quellenliste gibt es nicht, und nirgends steht „ohne Quelle“.
    func testAssistantDemoMultiMarksEveryBlock() throws {
        let app = XCUIApplication()
        app.launchArguments = ["--no-handsfree", "--assistant-no-model", "--assistant-demo-multi"]
        app.launch()
        openAssistant(app)
        func element(_ predicate: NSPredicate) -> XCUIElement { app.descendants(matching: .any).matching(predicate).firstMatch }
        func label(_ text: String) -> XCUIElement { element(NSPredicate(format: "label == %@", text)) }
        XCTAssertTrue(label("Du: Wie steht es um die Planung und das Budget?").waitForExistence(timeout: 10))
        let blocks = [
            "Wörtlicher Auszug aus Beispielbuch · S. 12: Anna übernimmt die Planung und stimmt sich jede Woche mit dem Team ab.",
            "Wörtlicher Auszug aus Besprechung Nordlicht · 00:14:03: Das Budget für Projekt Nordlicht wurde auf zwei Etappen verteilt.",
        ]
        for block in blocks {
            XCTAssertTrue(label(block).waitForExistence(timeout: 5), "jeder Block trägt seine Quellzeile: \(block)")
        }
        // Der mehrzeilige Block: beide Zeilen stehen im selben Auszug, unter einer Quellzeile.
        let multiline = element(NSPredicate(format: "label BEGINSWITH %@ AND label CONTAINS %@",
                                            "Wörtlicher Auszug aus Beispielbuch · S. 14: Die Abnahme der ersten Stufe ist für das Frühjahr vorgesehen.",
                                            "Die zweite Stufe folgt im Herbst, sobald das Budget freigegeben ist."))
        XCTAssertTrue(multiline.waitForExistence(timeout: 5), "der mehrzeilige Block steht ganz in einem Auszug")
        XCTAssertTrue(label("Feste Antwort: Dazu finde ich in deinen Inhalten nichts.").exists,
                      "der feste Satz hat eine eigene, sichtbare Kennzeichnung statt einer Quelle")
        XCTAssertTrue(label("Antworten sind wörtliche Auszüge aus deinen Inhalten. Ein Auszug kann unvollständig sein oder Zusammenhang auslassen.").exists,
                      "der feste Hinweissatz steht, sobald ein Auszug sichtbar ist (auch ohne Modell)")
        XCTAssertFalse(element(NSPredicate(format: "label CONTAINS[c] %@", "ohne Quelle")).exists, "keine Kennzeichnung „ohne Quelle“")
        XCTAssertFalse(element(NSPredicate(format: "label BEGINSWITH %@", "Quelle: ")).exists, "keine gesammelte Quellenliste unter der Antwort")
        keepScreenshot(app, name: "Gespraech-Marken-je-Satz")
        closeAssistant(app)
    }
    /// Zustand „Freigaben prüfen“ (`--assistant-demo-locked`, nur Debug-Bau): Die Zustandsdatei der Freigaben fehlt oder ist ungültig,
    /// der Assistent gibt nichts aus eigenen Inhalten aus. Geprüft wird nur, dass der Zustand sichtbar ist (und der andere nicht);
    /// ohne Modell, Abruf, Speicher, Protokoll und Zustandsdatei.
    func testAssistantDemoLockedShowsTheReleaseCheckState() throws {
        let app = XCUIApplication()
        app.launchArguments = ["--no-handsfree", "--assistant-no-model", "--assistant-demo-locked"]
        app.launch()
        openAssistant(app)
        XCTAssertTrue(app.staticTexts["Freigaben prüfen"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.descendants(matching: .any)["assistantReleaseNotice"].exists)
        XCTAssertFalse(app.staticTexts["Protokoll nicht schreibbar"].exists)
        keepScreenshot(app, name: "Gespraech-Freigaben-pruefen")
        // Der Hinweis hat einen Knopf, der die Bereiche direkt öffnet (dasselbe Menü wie „Mehr“ › „Bereiche“), mindestens 44 pt hoch.
        let openAreas = app.buttons["assistantNoticeOpenAreas"]
        XCTAssertTrue(openAreas.waitForExistence(timeout: 5), "„Freigaben prüfen“ führt zu den Bereichen")
        XCTAssertGreaterThanOrEqual(openAreas.frame.height, 44)
        openAreas.tap()
        let books = app.descendants(matching: .any).matching(NSPredicate(format: "label == %@", "Bücher")).firstMatch
        XCTAssertTrue(books.waitForExistence(timeout: 5), "das Menü der Bereiche ist offen, die Bereiche sind als Schalter da")
        XCTAssertFalse(app.navigationBars["Bereiche"].exists, "kein eigenes Blatt „Bereiche“ mehr")
        keepScreenshot(app, name: "Gespraech-Freigaben-Bereiche")
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.01, dy: 0.5)).tap()   // Menü schließen (am linken Rand, außerhalb)
        XCTAssertTrue(books.waitForNonExistence(timeout: 5))
        XCTAssertTrue(app.buttons["assistantClose"].waitForExistence(timeout: 5), "zurück im Gespräch")
        closeAssistant(app)
    }
    /// Unterbrochene Antwort (`--assistant-demo-interrupted`, nur Debug-Bau): Der ganz gesprochene Auszug steht unverändert mit seiner
    /// Quellzeile da, ohne „ …“ am Ende; die Unterbrechung ist eine eigene Zeile UNTER dem Auszug (`assistantInterruptedMark`) mit
    /// dem Text „unterbrochen“ für Auge und VoiceOver, nie Teil des Auszugstextes.
    func testAssistantDemoInterruptedShowsTheMarkOutsideTheExcerpt() throws {
        let app = XCUIApplication()
        app.launchArguments = ["--no-handsfree", "--assistant-no-model", "--assistant-demo-interrupted"]
        app.launch()
        openAssistant(app)
        func element(_ predicate: NSPredicate) -> XCUIElement { app.descendants(matching: .any).matching(predicate).firstMatch }
        func label(_ text: String) -> XCUIElement { element(NSPredicate(format: "label == %@", text)) }
        XCTAssertTrue(label("Du: Wer übernimmt die Planung und wie geht es weiter?").waitForExistence(timeout: 10))
        let excerpt = label("Wörtlicher Auszug aus Beispielbuch · S. 12: Anna übernimmt die Planung und stimmt sich jede Woche mit dem Team ab.")
        XCTAssertTrue(excerpt.waitForExistence(timeout: 5), "der Auszug steht genau so da: ohne „ …“, ohne „unterbrochen“ im Text")
        XCTAssertFalse(element(NSPredicate(format: "label BEGINSWITH %@ AND label CONTAINS %@", "Wörtlicher Auszug", "…")).exists)
        // Die Kennung sitzt auf Bild und Text der Zeile: gefragt ist der Text (ein Treffer, nicht „mehrere passende Elemente“).
        let mark = app.staticTexts.matching(identifier: "assistantInterruptedMark").firstMatch
        XCTAssertTrue(mark.waitForExistence(timeout: 5), "die Unterbrechung hat eine eigene Zeile")
        XCTAssertTrue(mark.label.contains("unterbrochen"), "Text für Auge und VoiceOver: \(mark.label)")
        XCTAssertGreaterThanOrEqual(mark.frame.minY, excerpt.frame.maxY - 1, "die Zeile steht unter dem Auszug, nicht darin")
        XCTAssertTrue(app.descendants(matching: .any)["assistantExcerptNotice"].exists, "der feste Hinweissatz steht auch hier")
        keepScreenshot(app, name: "Gespraech-unterbrochen")
        closeAssistant(app)
    }
    /// Ältere Beiträge (`--assistant-demo-legacy`, nur Debug-Bau): Ein Beitrag ohne gespeicherte Einheiten (nur Text) und ein Zitat
    /// ohne gespeicherte Quellzeile fallen beim Laden heraus und erscheinen nirgends: weder als Text noch als „Quelle nicht
    /// gespeichert“, auch nicht ihre Fragen. Gezeigt wird nur der Beitrag mit vollständiger Marke.
    func testAssistantDemoLegacyShowsNoTurnWithoutStoredMarks() throws {
        let app = XCUIApplication()
        app.launchArguments = ["--no-handsfree", "--assistant-no-model", "--assistant-demo-legacy"]
        app.launch()
        openAssistant(app)
        func element(_ predicate: NSPredicate) -> XCUIElement { app.descendants(matching: .any).matching(predicate).firstMatch }
        func label(_ text: String) -> XCUIElement { element(NSPredicate(format: "label == %@", text)) }
        XCTAssertTrue(label("Du: Was steht im Beispielbuch über die Planung?").waitForExistence(timeout: 10), "der gültige Beitrag steht da")
        XCTAssertTrue(label("Wörtlicher Auszug aus Beispielbuch · S. 12: Anna übernimmt die Planung und stimmt sich jede Woche mit dem Team ab.").exists)
        for text in ["Ältere Frage", "darf nie erscheinen", "Quelle nicht gespeichert", "Zitat, Quelle"] {
            XCTAssertFalse(element(NSPredicate(format: "label CONTAINS %@", text)).exists, "„\(text)“ darf nirgends stehen")
        }
        keepScreenshot(app, name: "Gespraech-aeltere-Beitraege")
        closeAssistant(app)
    }
    /// Größte Schrift der Bedienungshilfen (`AccessibilityXXXL`): Fest bleiben nur die Bedienknöpfe (Schließen, Menü, Mikrofon/Stumm
    /// oder „Modell auswählen“, Beenden); Zustandszeile und Titel-Menü des Assistenten stehen im scrollenden Inhalt, der Verlauf behält mindestens
    /// die Hälfte des Bildschirms. Alle Knöpfe sind mindestens 44 pt hoch und breit. Beim Öffnen steht der ANFANG der letzten
    /// Frage oben im Verlauf, nicht das Ende der Antwort. Ob Text abgeschnitten wird, zeigen nur die Bilder (die Barrierefreiheit
    /// meldet den vollen Text immer): die Aufnahmen `Gespraech-XXXL-*` ansehen.
    func testAssistantAtLargestTextSizeKeepsOnlyTheControlsFixed() throws {
        let demos: [(arg: String, question: String)] = [
            ("--assistant-demo-quote", "Du: Was steht im Beispielbuch über die Planung?"),
            ("--assistant-demo-multi", "Du: Wie steht es um die Planung und das Budget?"),
            ("--assistant-demo-locked", "Du: Was steht im Beispielbuch über die Planung?"),
            ("--assistant-demo-audit", "Du: Was steht im Beispielbuch über die Planung?"),
            ("--assistant-demo-interrupted", "Du: Wer übernimmt die Planung und wie geht es weiter?"),
        ]
        for demo in demos {
            let app = XCUIApplication()
            app.launchArguments = ["--no-handsfree", "--assistant-no-model", demo.arg,
                                   "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"]
            app.launch()
            openAssistant(app)
            let name = String(demo.arg.dropFirst(2))
            let window = app.windows.firstMatch.frame
            let scroll = app.scrollViews.containing(.any, identifier: "assistantState").firstMatch
            XCTAssertTrue(scroll.waitForExistence(timeout: 10), "\(name): die Zustandszeile steht im scrollenden Inhalt, nicht in der festen Leiste")
            XCTAssertTrue(scroll.descendants(matching: .any)["assistantProfileChip"].exists, "\(name): das Titel-Menü des Assistenten steht im Inhalt")
            XCTAssertGreaterThanOrEqual(scroll.frame.height, window.height * 0.5, "\(name): der Verlauf hat mindestens den halben Bildschirm")
            // Immer da (ohne Modell: „Modell auswählen“ statt Stumm); die Hinweisknöpfe nur im jeweiligen Zustand.
            let always = ["assistantClose", "assistantMenu", "assistantProfileChip", "assistantChooseModel", "assistantEnd"]
            let sometimes = ["assistantNoticeOpenAreas", "assistantNoticeRetryAudit"]
            for id in always {
                XCTAssertTrue(app.buttons[id].waitForExistence(timeout: 5), "\(name): \(id) fehlt")
            }
            for id in always + sometimes where app.buttons[id].exists {
                let button = app.buttons[id]
                XCTAssertGreaterThanOrEqual(button.frame.height, 44, "\(name): \(id) mindestens 44 pt hoch")
                XCTAssertGreaterThanOrEqual(button.frame.width, 44, "\(name): \(id) mindestens 44 pt breit")
            }
            let question = app.descendants(matching: .any).matching(NSPredicate(format: "label == %@", demo.question)).firstMatch
            XCTAssertTrue(question.waitForExistence(timeout: 5), "\(name): die Frage ist da")
            XCTAssertTrue(question.isHittable, "\(name): die Frage ist sichtbar")
            XCTAssertLessThan(question.frame.minY, scroll.frame.minY + scroll.frame.height * 0.5,
                              "\(name): der Anfang der letzten Frage steht in der oberen Hälfte des Verlaufs")
            keepScreenshot(app, name: "Gespraech-XXXL-\(name)")
            // Oben im Inhalt: Titel-Menü des Assistenten, KI-Hinweis, Zustandszeile (Aufnahme zur Ansicht, keine Prüfung).
            for _ in 0..<3 { scroll.swipeDown() }
            keepScreenshot(app, name: "Gespraech-XXXL-\(name)-oben")
            closeAssistant(app)
            app.terminate()
        }
    }
    /// Kopfzeile (Sprechen-Redesign P1, vorher lva#566): höchstens drei Ziele in EINER Zeile, Schließen, der Assistent als Titel-Menü
    /// („Assistent: Alles“ für VoiceOver) und „Mehr“, alle mindestens 44 pt. Anhängen und Modellwahl stehen nicht mehr in der Kopfzeile,
    /// sondern im Menü „Mehr“; dort nennt das Untermenü „Modell“ die aktuelle Wahl („Beispiel“ in der Beispielansicht) als nicht
    /// anklickbare erste Zeile. Bei der größten Schrift unterhalb der Bedienungshilfen (`XXXL`) bleibt die Kopfzeile einzeilig.
    func testAssistantHeaderHasThreeTargetsAndModelInMoreMenu() throws {
        for category in [nil, "UICTContentSizeCategoryXXXL"] {
            let tag = category == nil ? "Standard" : "XXXL"
            let app = XCUIApplication()
            app.launchArguments = ["--no-handsfree", "--assistant-no-model", "--assistant-demo-quote"]
                + (category.map { ["-UIPreferredContentSizeCategoryName", $0] } ?? [])
            app.launch()
            openAssistant(app)
            let close = app.buttons["assistantClose"], profile = app.buttons["assistantProfileChip"], menu = app.buttons["assistantMenu"]
            XCTAssertTrue(profile.waitForExistence(timeout: 10), tag)
            XCTAssertEqual(profile.label, "Assistent: Alles", tag)
            XCTAssertFalse(app.buttons["assistantContextAttach"].exists, "\(tag): Anhängen steht nicht in der Kopfzeile")
            XCTAssertFalse(app.buttons["assistantModel"].exists, "\(tag): kein Modellchip in der Kopfzeile")
            for element in [close, profile, menu] {
                XCTAssertGreaterThanOrEqual(element.frame.height, 44, tag)
                XCTAssertGreaterThanOrEqual(element.frame.width, 44, tag)
                XCTAssertLessThan(abs(element.frame.midY - close.frame.midY), 6, "\(tag): alle Ziele stehen in einer Zeile")
            }
            XCTAssertLessThan(profile.frame.height, 60, "\(tag): das Titel-Menü ist einzeilig")
            XCTAssertLessThanOrEqual(close.frame.maxX, profile.frame.minX + 1, "\(tag): Schließen steht links vom Titel-Menü")
            XCTAssertLessThanOrEqual(profile.frame.maxX, menu.frame.minX + 1, "\(tag): „Mehr“ steht rechts davon")
            keepScreenshot(app, name: "Gespraech-Kopf-\(tag)")
            menu.tap()
            XCTAssertTrue(app.buttons["assistantContextAttach"].waitForExistence(timeout: 5), "\(tag): Anhängen steht im Menü „Mehr“")
            let areas = app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ OR label == %@", "assistantAreas", "Bereiche")).firstMatch
            XCTAssertTrue(areas.exists, "\(tag): das Untermenü „Bereiche“ steht im Menü „Mehr“")
            let model = app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ OR label BEGINSWITH %@", "assistantModel", "Modell:")).firstMatch
            XCTAssertTrue(model.exists, "\(tag): das Untermenü „Modell“ steht im Menü „Mehr“")
            keepScreenshot(app, name: "Gespraech-Menue-Mehr-\(tag)")
            model.tap()
            let current = app.buttons["assistantModelCurrent"]
            XCTAssertTrue(current.waitForExistence(timeout: 5), "\(tag): das Untermenü nennt die aktuelle Wahl")
            XCTAssertTrue(current.label.contains("Aktuell: Beispiel"), "\(tag): \(current.label)")
            XCTAssertFalse(current.isEnabled, "\(tag): die Zeile ist nicht anklickbar")
            keepScreenshot(app, name: "Gespraech-Modellmenue-\(tag)")
            // Menü schließen (Tipp an den linken Rand, außerhalb des rechtsbündigen Menüs), dann das Gespräch.
            app.coordinate(withNormalizedOffset: CGVector(dx: 0.01, dy: 0.65)).tap()
            XCTAssertTrue(current.waitForNonExistence(timeout: 5), tag)
            XCTAssertTrue(app.buttons["assistantClose"].waitForExistence(timeout: 5), tag)
            closeAssistant(app)
            app.terminate()
        }
    }
    /// Langer Assistentenname und verknüpfte Inhalte (`--assistant-demo-contexts`: „Empfang Beispielbüro“, drei Chips): Die Kopfzeile bleibt
    /// einzeilig, Schließen und „Mehr“ behalten ihre Breite (das Titel-Menü kürzt, nicht die anderen). Bei der größten Schrift der
    /// Bedienungshilfen (`AccessibilityXXXL`) stehen Titel-Menü und verknüpfte Inhalte im scrollenden Inhalt, und der
    /// Verlauf behält mindestens die Hälfte des Bildschirms.
    func testAssistantLongNameAndContextsKeepTheHeaderOneLineAndScrollAtLargestSize() throws {
        for category in [nil, "UICTContentSizeCategoryAccessibilityXXXL"] {
            let tag = category == nil ? "Standard" : "AXXXL"
            let app = XCUIApplication()
            app.launchArguments = ["--no-handsfree", "--assistant-no-model", "--assistant-demo-contexts"]
                + (category.map { ["-UIPreferredContentSizeCategoryName", $0] } ?? [])
            app.launch()
            openAssistant(app)
            let profile = app.buttons["assistantProfileChip"], close = app.buttons["assistantClose"], menu = app.buttons["assistantMenu"]
            XCTAssertTrue(profile.waitForExistence(timeout: 10), tag)
            XCTAssertEqual(profile.label, "Assistent: Empfang Beispielbüro", tag)
            XCTAssertGreaterThanOrEqual(profile.frame.height, 44, tag)
            XCTAssertFalse(app.buttons["assistantModel"].exists, "\(tag): kein Modellchip in der Kopfzeile")
            if category == nil {
                XCTAssertLessThan(profile.frame.height, 60, "\(tag): einzeilig")
                XCTAssertLessThan(abs(profile.frame.midY - menu.frame.midY), 6, "\(tag): eine Zeile")
                XCTAssertLessThanOrEqual(close.frame.maxX, profile.frame.minX + 1, "\(tag): Schließen links vom Titel-Menü")
                XCTAssertLessThanOrEqual(profile.frame.maxX, menu.frame.minX + 1, "\(tag): das Menü bleibt sichtbar rechts")
                XCTAssertGreaterThanOrEqual(menu.frame.width, 44, tag)
                XCTAssertGreaterThanOrEqual(close.frame.width, 44, tag)
            } else {
                let window = app.windows.firstMatch.frame
                let scroll = app.scrollViews.containing(.any, identifier: "assistantState").firstMatch
                XCTAssertTrue(scroll.waitForExistence(timeout: 10), tag)
                XCTAssertTrue(scroll.descendants(matching: .any)["assistantContextChips"].exists, "\(tag): verknüpfte Inhalte stehen im scrollenden Inhalt")
                XCTAssertTrue(scroll.descendants(matching: .any)["assistantProfileChip"].exists, "\(tag): das Titel-Menü des Assistenten steht im Inhalt")
                XCTAssertGreaterThanOrEqual(scroll.frame.height, window.height * 0.5, "\(tag): der Verlauf hat mindestens den halben Bildschirm")
            }
            keepScreenshot(app, name: "Gespraech-Kopf-langer-Name-\(tag)")
            if category != nil {
                let scroll = app.scrollViews.containing(.any, identifier: "assistantState").firstMatch
                for _ in 0..<3 { scroll.swipeDown() }
                keepScreenshot(app, name: "Gespraech-Kopf-langer-Name-\(tag)-oben")
                scroll.swipeUp()
                keepScreenshot(app, name: "Gespraech-Kopf-langer-Name-\(tag)-mitte")
            }
            closeAssistant(app)
            app.terminate()
        }
    }
    /// Zustand „Protokoll nicht schreibbar“ (`--assistant-demo-audit`, nur Debug-Bau): Ohne Protokoll gibt der Assistent nichts aus
    /// eigenen Inhalten aus. Geprüft wird nur, dass der Zustand mit seinem Knopf sichtbar ist (und der andere nicht).
    func testAssistantDemoAuditShowsTheAuditUnavailableState() throws {
        let app = XCUIApplication()
        app.launchArguments = ["--no-handsfree", "--assistant-no-model", "--assistant-demo-audit"]
        app.launch()
        openAssistant(app)
        XCTAssertTrue(app.staticTexts["Protokoll nicht schreibbar"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons["assistantNoticeRetryAudit"].exists)
        XCTAssertFalse(app.staticTexts["Freigaben prüfen"].exists)
        keepScreenshot(app, name: "Gespraech-Protokoll-nicht-schreibbar")
        closeAssistant(app)
    }
    #if targetEnvironment(simulator)
    func testConversationRearmsAfterEmptyTranscription() throws {
        // Aufnahme-Unterhaltung: `--legacy-conversation` lässt den Hauptknopf auch mit Freisprechen aufnehmen.
        let app = XCUIApplication(); app.launchArguments = ["--conversation-no-speech-probe", "--legacy-conversation"]; app.launch()
        app.buttons["conversationControls"].firstMatch.tap()
        let handsFree = app.switches["handsFreeEnabled"]
        let originalHandsFree = handsFree.value as? String
        if originalHandsFree != "1" { handsFree.tap() }
        app.buttons["record"].tap()
        XCTAssertTrue(app.staticTexts["Keine Sprache erkannt · Du kannst weitersprechen"].firstMatch.waitForExistence(timeout: 15))
        XCTAssertTrue(app.staticTexts["Mikrofon aktiv"].waitForExistence(timeout: 10))
        XCTAssertFalse(app.staticTexts["Unexpected generation"].exists)
        keepScreenshot(app, name: "Gespraech-nach-leerer-Transkription")
        app.buttons["record"].tap()
        XCTAssertEqual(app.buttons["record"].label, "Sprechen")
        if originalHandsFree != "1" { handsFree.tap() }
    }
    func testConversationRearmsAfterReplyAndPausesWhenLeavingApp() throws {
        let app = XCUIApplication(); app.launchArguments = ["--conversation-cycle-probe", "--legacy-conversation"]; app.launch()
        app.buttons["conversationControls"].firstMatch.tap()
        let handsFree = app.switches["handsFreeEnabled"], playback = app.switches["autoPlayReplies"]
        let originalHandsFree = handsFree.value as? String, originalPlayback = playback.value as? String
        if originalHandsFree != "1" { handsFree.tap() }
        if originalPlayback != "1" { playback.tap() }
        app.buttons["record"].tap()
        XCTAssertTrue(app.staticTexts["Testantwort."].waitForExistence(timeout: 15))
        XCTAssertTrue(app.staticTexts["Mikrofon aktiv"].waitForExistence(timeout: 10))
        keepScreenshot(app, name: "Gespraech-naechster-Beitrag")
        XCUIDevice.shared.press(.home)
        app.activate()
        XCTAssertEqual(app.buttons["record"].label, "Sprechen")
        XCTAssertFalse(app.staticTexts["Mikrofon aktiv"].exists)
        if originalHandsFree != "1" { handsFree.tap() }
        if originalPlayback != "1" { playback.tap() }
    }
    #endif
    #if os(iOS)
    func testSwipeDeleteWaitsForConfirmation() throws {
        // Sprachnotizen stehen in der Liste „Gespräche“ (I1); eine eigene Verlauf-Seite gibt es nicht mehr.
        let app = XCUIApplication(); app.launchArguments = ["--original-playback-probe"]; app.launch()
        let note = app.buttons["historyEntry"].firstMatch
        XCTAssertTrue(note.waitForExistence(timeout: 10)); note.swipeLeft()
        app.buttons["swipeDeleteNote"].tap()
        app.buttons["Abbrechen"].tap()
        XCTAssertTrue(note.exists)
        note.swipeLeft(); app.buttons["swipeDeleteNote"].tap()
        app.buttons["Endgültig löschen"].firstMatch.tap()
        XCTAssertTrue(note.waitForNonExistence(timeout: 5))
    }
    #endif
    func testTransparencyAndMarkdown() throws {
        let app = XCUIApplication(); app.launchArguments = ["--transparency-ui-probe"]; app.launch()
        let entry = app.buttons["historyEntry"].firstMatch
        XCTAssertTrue(entry.waitForExistence(timeout: 15)); entry.tap()
        XCTAssertTrue(app.staticTexts["Wichtig: Formatierter Text."].waitForExistence(timeout: 10))
        XCTAssertTrue(app.staticTexts["Ergebnis"].exists)
        XCTAssertFalse(app.staticTexts["**Wichtig:** Formatierter Text."].exists)
        let info = app.buttons["processingDisclosure"].firstMatch
        XCTAssertTrue(info.exists)
        keepScreenshot(app, name: "Antwort-Transparenz")
        info.tap()
        XCTAssertTrue(app.staticTexts["UI-Testmodell"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Dauer: 0.12 s"].exists)
        keepScreenshot(app, name: "Verarbeitungsdetails")
    }
    private func allowDownloadNotificationsIfPrompted() {
        let springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")
        let alert = springboard.alerts.firstMatch
        if alert.waitForExistence(timeout: 3) {
            let allow = alert.buttons.matching(NSPredicate(format: "label IN %@", ["Erlauben", "Allow"])).firstMatch
            if allow.exists { allow.tap() }
        }
    }
    func testModelDownloadStartsFromModelCard() throws {
        let app = XCUIApplication(); app.launch()
        openSettings(app)
        let download = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "download-")).firstMatch
        guard download.waitForExistence(timeout: 10) else { throw XCTSkip("All models already installed") }
        let modelID = String(download.identifier.dropFirst("download-".count))
        XCTAssertTrue(download.isEnabled); download.tap()
        allowDownloadNotificationsIfPrompted()
        let status = app.staticTexts["download-status-" + modelID]
        XCTAssertTrue(status.waitForExistence(timeout: 10))
        XCTAssertTrue(status.isHittable)
        XCTAssertFalse(app.staticTexts["Herunterladen"].exists)
        keepScreenshot(app, name: "Modell-Status-direkt-am-Download")
        app.buttons["cancel-download-" + modelID].tap()
        XCTAssertTrue(app.buttons["download-" + modelID].waitForExistence(timeout: 5))
    }
    func testModelDownloadCompletesAfterLeavingApp() throws {
        let app = XCUIApplication()
        let modelID = "qwen2.5-0.5b-instruct-q4_k_m.gguf"
        app.launchArguments = ["--download-model-probe", modelID]; app.launch()
        allowDownloadNotificationsIfPrompted()
        openSettings(app)
        let status = app.staticTexts["download-status-" + modelID]
        XCTAssertTrue(reveal(status, in: app))
        keepScreenshot(app, name: "Modell-Hintergrundauftrag")
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: 5))
        print("MODEL_DOWNLOAD_BACKGROUND_WINDOW_STARTED")
        let window = expectation(description: "Allow actual OS download and model verification in background")
        DispatchQueue.main.asyncAfter(deadline: .now() + 100) { window.fulfill() }
        wait(for: [window], timeout: 110)
        print("MODEL_DOWNLOAD_BACKGROUND_WINDOW_FINISHED")
        app.activate()
        XCTAssertTrue(status.waitForExistence(timeout: 10))
        XCTAssertTrue(status.label.contains("bereit zur Verwendung"), status.label)
        XCTAssertTrue(app.images["installed-" + modelID].exists)
        keepScreenshot(app, name: "Modell-geprueft-und-bereit")
    }
    #if targetEnvironment(simulator)
    func testModelDownloadIntentSurvivesProcessRestart() throws {
        let app = XCUIApplication(), modelID = "qwen2.5-0.5b-instruct-q4_k_m.gguf"
        // „-held“: Der Auftrag steht 60 s als laufend da, bevor die Übertragung beginnt. An schnellen Leitungen war das Modell sonst
        // geladen und geprüft, bevor der Test die Karte erreichte (kein Abbrechen-Knopf mehr). Der Neustart fällt so sicher in den Auftrag.
        app.launchArguments = ["--download-model-probe-held", modelID]; app.launch()
        allowDownloadNotificationsIfPrompted()
        openSettings(app)
        XCTAssertTrue(reveal(app.buttons["cancel-download-" + modelID], in: app))
        // Vorbedingung: noch kein URLSession-Task. Ein gewöhnlicher laufender Download
        // würde den Wiederanlauf eines bloß gespeicherten Auftrags nicht nachweisen.
        let held = app.staticTexts["download-status-" + modelID]
        let heldState = XCTNSPredicateExpectation(
            predicate: NSPredicate(format: "value == %@", "phase=downloading;taskID=nil"), object: held)
        guard XCTWaiter.wait(for: [heldState], timeout: 5) == .completed else {
            XCTFail("Neustart-Vorbedingung fehlt: \(String(describing: held.value))")
            return
        }
        app.terminate()
        app.launchArguments = []; app.launch()
        openSettings(app)
        let status = app.staticTexts["download-status-" + modelID]
        XCTAssertTrue(reveal(status, in: app))
        XCTAssertFalse(status.label.contains("Abgebrochen"))
        XCUIDevice.shared.press(.home)
        let window = expectation(description: "Restored background transfer finishes")
        DispatchQueue.main.asyncAfter(deadline: .now() + 100) { window.fulfill() }
        wait(for: [window], timeout: 110)
        app.activate()
        XCTAssertTrue(status.label.contains("bereit zur Verwendung"), status.label)
    }
    #endif
    func testMeetingResultsCopyAndExport() throws {
        let app = XCUIApplication()
        // Feste Schriftgröße: Bei den Bedienungshilfen-Größen ist das Reiterband ein Menü (meetingPane).
        app.launchArguments = ["--meeting-import-probe", "TEST-detail-1194.caf", "--meeting-detail-probe", "--meeting-answer-probe",
                               "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryL"]
        app.launch()
        XCTAssertTrue(app.navigationBars["Gespräche"].waitForExistence(timeout: 15))
        // Eine feste DEBUG-Kennung trifft genau die frische Probe, auch auf einem benutzten Simulator.
        let ready = app.buttons["meetingEntry-detail-probe"]
        XCTAssertTrue(ready.waitForExistence(timeout: 15), "Die synthetische Detailprobe steht in der Liste")
        XCTAssertTrue(ready.label.contains("Protokoll fertig"))
        keepScreenshot(app, name: "Besprechungsliste")
        ready.tap()
        XCTAssertTrue(app.buttons["meetingManage"].waitForExistence(timeout: 10), "Detailansicht zeigt das Menü „Mehr“")
        XCTAssertTrue(app.staticTexts["meetingTitle"].exists, "Der Titel steht auf dem Blatt")
        // Mit fertigem Protokoll öffnet das Blatt auf dem Reiter „Protokoll“.
        XCTAssertTrue(app.staticTexts["Zusammenfassung"].exists)
        XCTAssertTrue(app.buttons["meetingAsk"].exists, "Feld „Fragen“ schwebt über der Reiterleiste")
        keepScreenshot(app, name: "Aufzeichnung-Ergebnis")
        // I2 (lva#1137): Reiterband Transkript · Meine Notizen · Protokoll.
        app.buttons["Transkript"].tap()
        XCTAssertTrue(app.descendants(matching: .any)["meetingSegment"].firstMatch.waitForExistence(timeout: 5))
        XCTAssertFalse(app.staticTexts["Zusammenfassung"].exists)
        let lateQuote = app.staticTexts["Spätes Zitat 1194: Der Abschlusstermin bleibt Freitag."]
        XCTAssertFalse(lateQuote.isHittable, "Vor dem Sprung liegt Absatz 48 außerhalb des ersten Viewports")
        if lateQuote.exists {
            XCTAssertFalse(app.frame.intersects(lateQuote.frame), "Die spätere Fundstelle darf anfangs nicht sichtbar sein")
        }
        keepScreenshot(app, name: "Aufzeichnung-Transkript")
        // Fragen: Die Probe zeigt eine zitierte und eine unzitierte Aussage, ohne Modellaufruf.
        app.buttons["Protokoll"].tap()
        app.buttons["meetingAsk"].tap()
        let evidence = app.buttons["meetingEvidence"].firstMatch
        if !evidence.waitForExistence(timeout: 10) {
            // Die Probe nennt ihren Grund im Blatt; ohne ihn ist sie gar nicht gelaufen.
            let failure = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'Probe-Fehler'")).firstMatch
            XCTFail(failure.exists ? failure.label : "Das Blatt „Fragen“ zeigt weder ein Zitat noch einen Probe-Fehler")
            return
        }
        XCTAssertTrue(app.descendants(matching: .any)["meetingClaimCited"].firstMatch.exists)
        XCTAssertTrue(app.descendants(matching: .any)["meetingClaimUncited"].firstMatch.exists)
        keepScreenshot(app, name: "Aufzeichnung-Fragen")
        // Ein Tipp auf das Zitat schließt das Blatt und zeigt die Stelle im Transkript.
        evidence.tap()
        XCTAssertTrue(evidence.waitForNonExistence(timeout: 5), "Das Blatt „Fragen“ schließt sich")
        // SwiftUI kann die Zeilenkennung auch an Kinder weitergeben; den Zieltext prüfen wir zusätzlich eindeutig.
        let cited = app.descendants(matching: .any)["meetingSegmentCited"].firstMatch
        XCTAssertTrue(waitForCitationInViewport(cited, quote: lateQuote, in: app),
                      "Absatz 48 muss nach dem Zitat-Sprung markiert und vollständig im sichtbaren Transkript liegen")
        keepScreenshot(app, name: "Aufzeichnung-Zitat-Sprung-Absatz-48")
        XCTAssertFalse(app.staticTexts["Zusammenfassung"].exists)
        // Der Sprung scrollt kurz nach dem Schließen zur Stelle; erst danach steht das Reiterband still.
        let notesTab = app.buttons["Meine Notizen"]
        XCTAssertTrue(settle(notesTab), "Das Reiterband bleibt nach dem Sprung erreichbar")
        notesTab.tap()
        let noteField = app.descendants(matching: .any)["meetingNoteField"].firstMatch
        XCTAssertTrue(noteField.waitForExistence(timeout: 5), "Der Reiter „Meine Notizen“ zeigt das Notizfeld")
        noteField.tap(); noteField.typeText("Testnotiz zum Gespräch")
        app.buttons["meetingNoteAdd"].tap()
        XCTAssertTrue(app.staticTexts["Testnotiz zum Gespräch"].waitForExistence(timeout: 5), "Die Notiz steht in der Liste")
        keepScreenshot(app, name: "Aufzeichnung-Notizen")
        app.buttons["Protokoll"].tap()
        XCTAssertTrue(app.staticTexts["Zusammenfassung"].waitForExistence(timeout: 5))
        app.buttons["meetingCopy"].tap()
        let copyAll = app.buttons["Alles"]
        XCTAssertTrue(copyAll.waitForExistence(timeout: 5)); copyAll.tap()
        XCTAssertTrue(app.buttons["Kopiert"].waitForExistence(timeout: 5))
        app.buttons["meetingManage"].tap()
        let share = app.buttons["Teilen"]
        XCTAssertTrue(share.waitForExistence(timeout: 5)); share.tap()
        XCTAssertTrue(app.buttons["JSON"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["Originaldatei"].exists)
        keepScreenshot(app, name: "Aufzeichnung-Export")
    }
    /// I6 (lva#1141): Live-Ansicht mit erfundenem Stand. Die Probe nimmt nichts auf und ruft kein Modell.
    func testLiveStandShowsTopicsQuoteAndTableMode() throws {
        #if os(iOS)
        let app = XCUIApplication()
        app.launchArguments = ["--live-stand-probe", "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryL"]
        app.launch()
        let add = app.buttons["conversationsAdd"]
        XCTAssertTrue(add.waitForExistence(timeout: 15)); add.tap()
        let record = app.buttons["recordMeeting"]
        XCTAssertTrue(record.waitForExistence(timeout: 10)); record.tap()
        let any = app.descendants(matching: .any)
        XCTAssertTrue(any["liveSummary"].firstMatch.waitForExistence(timeout: 10), "Der Reiter „Stand“ zeigt die Kurzfassung")
        XCTAssertTrue(app.buttons["liveAgendaBar"].exists, "Mit Agenda aus dem Termin steht die Agenda-Leiste da")
        XCTAssertTrue(app.scrollViews["liveStand"].exists, "Die Kennung des Stands trägt die Liste selbst")
        XCTAssertEqual(any.matching(identifier: "liveStand").count, 1)
        XCTAssertFalse(app.buttons["consentConfirm"].exists, "Die Probe fragt keine Einwilligung ab, weil sie nichts aufnimmt")
        keepScreenshot(app, name: "Live-Stand")
        // Eine Frage, die die KI für beantwortet hält: Das Blatt zeigt die Stelle, die Person entscheidet.
        let question = app.buttons.matching(NSPredicate(format: "identifier == 'liveEntry' AND label CONTAINS 'Wer liefert die Scanner'")).firstMatch
        XCTAssertTrue(question.waitForExistence(timeout: 5))
        XCTAssertTrue(question.label.contains("vielleicht beantwortet"))
        question.tap()
        // Die Kennung des Blatts trägt genau ein Element, die scrollende Liste; ihre Kinder behalten die eigenen Kennungen.
        let sheet = app.scrollViews["liveItemSheet"]
        XCTAssertTrue(sheet.waitForExistence(timeout: 5))
        XCTAssertEqual(any.matching(identifier: "liveItemSheet").count, 1)
        let answerQuote = sheet.buttons["liveItemAnswerQuote"].firstMatch
        XCTAssertTrue(answerQuote.waitForExistence(timeout: 5), "Die mögliche Antwort steht mit ihrer eigenen Stelle da")
        XCTAssertTrue(answerQuote.label.contains("Die Scanner liefert der Dienstleister"), "Es ist die Stelle der Antwort, nicht die der Frage")
        XCTAssertTrue(sheet.staticTexts["liveItemText"].exists)
        XCTAssertTrue(sheet.buttons["liveItemDone"].exists)
        keepScreenshot(app, name: "Live-Eintrag")
        let done = app.buttons["liveItemDone"]
        XCTAssertTrue(bring(done, in: app), "Die Entscheidung steht unter der möglichen Antwort")
        XCTAssertEqual(done.label, "Ja, abschließen")
        XCTAssertTrue(app.buttons["liveItemReopen"].exists)
        XCTAssertTrue(app.buttons["liveItemDiscard"].exists)
        let questionQuote = app.buttons["liveItemQuote"].firstMatch
        XCTAssertTrue(questionQuote.exists, "Darunter steht die Stelle der Frage")
        XCTAssertTrue(questionQuote.label.contains("eines wartet noch auf die Scanner"))
        done.tap()
        let answered = app.buttons.matching(NSPredicate(format: "identifier == 'liveEntry' AND label CONTAINS 'Wer liefert die Scanner' AND label ENDSWITH ', beantwortet' AND NOT (label CONTAINS 'vielleicht')")).firstMatch
        XCTAssertTrue(answered.waitForExistence(timeout: 5), "Nach „Ja, abschließen“ gilt die Frage als beantwortet")
        // Eine Entscheidung hat keine Knöpfe; ihr Zitat führt ins Transkript. Die Stelle liegt spät (23:00, hinter
        // rund fünfzig Absätzen): Der Sprung muss sie wirklich in den sichtbaren Bereich bringen.
        let decision = app.buttons.matching(NSPredicate(format: "identifier == 'liveEntry' AND label CONTAINS 'Zwei Gruppen statt einer'")).firstMatch
        XCTAssertTrue(bring(decision, in: app)); decision.tap()
        let quote = app.buttons["liveItemQuote"].firstMatch
        XCTAssertTrue(quote.waitForExistence(timeout: 5))
        XCTAssertFalse(app.buttons["liveItemDone"].exists, "Abhaken gibt es nur für Aufgaben und Fragen")
        quote.tap()
        XCTAssertTrue(any["liveSegmentShown"].firstMatch.waitForExistence(timeout: 5), "Das Zitat führt zur markierten Stelle im Transkript")
        let transcript = app.scrollViews["liveTranscript"]
        XCTAssertTrue(transcript.exists, "Die Kennung des Transkripts trägt die scrollende Liste")
        XCTAssertEqual(any.matching(identifier: "liveTranscript").count, 1)
        // Nur beobachten, nicht scrollen: Der zitierte Absatz steht nach dem Sprung ganz im sichtbaren Transkript.
        // Die Zeile ist ein zusammengefasstes Element (Zeit und Satz), deshalb über die Kennung der Marke.
        let spoken = transcript.descendants(matching: .any).matching(NSPredicate(format: "identifier == 'liveSegmentShown' AND label CONTAINS 'zwei Gruppen statt einer'")).firstMatch
        XCTAssertTrue(spoken.waitForExistence(timeout: 8), "Der Sprung legt den zitierten Absatz an und markiert ihn")
        XCTAssertTrue(inside(spoken, of: transcript), "Die zitierte Stelle liegt nach dem Sprung stabil im sichtbaren Bereich des Transkripts")
        keepScreenshot(app, name: "Live-Transkript-Stelle")
        // An einer zitierten Stelle folgt die Liste nicht; „Zum Ende“ zeigt wieder das Neueste und nimmt die Marke weg.
        let toEnd = app.buttons["liveTranscriptEnd"]
        XCTAssertTrue(toEnd.waitForExistence(timeout: 5), "Abseits des Endes gibt es den Weg zurück zum Neuesten")
        toEnd.tap()
        let newest = transcript.staticTexts.matching(NSPredicate(format: "label CONTAINS 'Kursiv = wird noch erkannt'")).firstMatch
        XCTAssertTrue(inside(newest, of: transcript), "„Zum Ende“ bringt das Ende des Transkripts in den sichtbaren Bereich")
        XCTAssertTrue(toEnd.waitForNonExistence(timeout: 5), "Am Ende folgt die Liste wieder; der Knopf verschwindet")
        XCTAssertFalse(any["liveSegmentShown"].firstMatch.exists, "Die Marke der zitierten Stelle ist weg")
        let standTab = app.buttons["Stand"]
        XCTAssertTrue(settle(standTab)); standTab.tap()
        XCTAssertTrue(any["liveSummary"].firstMatch.waitForExistence(timeout: 5))
        // Ohne Zitat geöffnet steht das Transkript beim Neuesten, nicht am Anfang der Besprechung.
        let transcriptTab = app.buttons["Transkript"]
        XCTAssertTrue(settle(transcriptTab)); transcriptTab.tap()
        XCTAssertTrue(inside(newest, of: transcript), "Das Transkript öffnet am Ende")
        XCTAssertFalse(toEnd.exists, "Am Ende braucht es keinen Knopf „Zum Ende“")
        keepScreenshot(app, name: "Live-Transkript-Ende")
        XCTAssertTrue(settle(standTab)); standTab.tap()
        XCTAssertTrue(any["liveSummary"].firstMatch.waitForExistence(timeout: 5))
        // Agenda aus dem Termin.
        app.buttons["liveAgendaBar"].tap()
        XCTAssertTrue(app.buttons["liveAgendaPoint"].firstMatch.waitForExistence(timeout: 5))
        XCTAssertEqual(any.matching(identifier: "liveAgendaSheet").count, 1)
        XCTAssertTrue(any["liveAgendaSheet"].firstMatch.buttons["liveAgendaPoint"].firstMatch.exists)
        keepScreenshot(app, name: "Live-Agenda")
        app.buttons["Fertig"].firstMatch.tap()
        // Eine Aufgabe verwerfen: Sie steht danach nicht mehr im Stand.
        let task = app.buttons.matching(NSPredicate(format: "identifier == 'liveEntry' AND label CONTAINS 'Termine mit dem Personalrat'")).firstMatch
        let bar = app.buttons["liveNote"]   // erst antippbar, wenn kein Blatt mehr darüber liegt
        XCTAssertTrue(settle(bar)); XCTAssertTrue(bring(task, in: app)); task.tap()
        let discard = app.buttons["liveItemDiscard"]
        XCTAssertTrue(bring(discard, in: app))
        XCTAssertEqual(app.buttons["liveItemDone"].label, "Erledigt")
        XCTAssertFalse(app.buttons["liveItemReopen"].exists, "„Noch offen“ gibt es nur bei einer vorgeschlagenen Antwort")
        discard.tap()
        XCTAssertTrue(task.waitForNonExistence(timeout: 5), "Verworfenes steht nicht mehr im Stand")
        // Vorschläge der KI stehen getrennt; in den Stand kommt nur, was die Person übernimmt.
        let proposal = app.buttons.matching(NSPredicate(format: "identifier == 'liveProposal' AND label CONTAINS 'Einladung für beide Schulungsgruppen'")).firstMatch
        XCTAssertTrue(settle(bar)); XCTAssertTrue(bring(proposal, in: app))
        keepScreenshot(app, name: "Live-Vorschlaege")
        proposal.tap()
        let adopt = app.buttons["liveProposalAdopt"]
        XCTAssertTrue(bring(adopt, in: app))
        XCTAssertTrue(app.buttons["liveProposalDiscard"].exists)
        XCTAssertTrue(any["liveProposalNote"].firstMatch.label.contains("ins Thema „Schulung“"), "Das Blatt nennt das Thema, in das der Vorschlag kommt")
        XCTAssertFalse(app.buttons["liveItemDone"].exists, "Ein Vorschlag lässt sich nicht abhaken")
        keepScreenshot(app, name: "Live-Vorschlag")
        adopt.tap()
        XCTAssertTrue(proposal.waitForNonExistence(timeout: 5), "Übernommenes steht nicht mehr bei den Vorschlägen")
        let adopted = app.buttons.matching(NSPredicate(format: "identifier == 'liveEntry' AND label BEGINSWITH 'Aufgabe, Einladung für beide Schulungsgruppen'")).firstMatch
        XCTAssertTrue(adopted.waitForExistence(timeout: 5), "Der übernommene Vorschlag steht als offene Aufgabe im Stand")
        let other = app.buttons.matching(NSPredicate(format: "identifier == 'liveProposal' AND label CONTAINS 'Wer entscheidet über den Scandienst'")).firstMatch
        XCTAssertTrue(settle(bar)); XCTAssertTrue(bring(other, in: app)); other.tap()
        let drop = app.buttons["liveProposalDiscard"]
        XCTAssertTrue(bring(drop, in: app)); drop.tap()
        XCTAssertTrue(any["liveProposals"].firstMatch.waitForNonExistence(timeout: 5), "Ohne offene Vorschläge gibt es den Bereich nicht")
        XCTAssertFalse(app.buttons.matching(NSPredicate(format: "identifier == 'liveEntry' AND label CONTAINS 'Wer entscheidet über den Scandienst'")).firstMatch.exists,
                       "Ein verworfener Vorschlag kommt nicht in den Stand")
        // Merker und Tischmodus.
        let marker = app.buttons["liveMarker"]
        XCTAssertTrue(settle(marker)); marker.tap()
        XCTAssertTrue(any["liveMarkerCount"].firstMatch.waitForExistence(timeout: 5), "Der Merker wird gezählt")
        liveMenu(app, item: "liveTableOpen")
        let topic = any["liveTableTopic"].firstMatch
        XCTAssertTrue(topic.waitForExistence(timeout: 5))
        XCTAssertEqual(topic.label, "Schulung", "Der Tischmodus zeigt das laufende Thema")
        XCTAssertTrue(any["liveTableMarkers"].firstMatch.exists, "Der Merker aus der Übersicht steht auch hier")
        // Der Behälter trägt seine Kennung allein; jeder Knopf darin ist einzeln auffindbar.
        XCTAssertEqual(any.matching(identifier: "liveTable").count, 1)
        for (id, name) in [("liveTableMarker", "Merker"), ("liveTablePause", "Pause"), ("liveTableClose", "Tischmodus beenden")] {
            XCTAssertEqual(app.buttons.matching(identifier: id).count, 1, id)
            XCTAssertEqual(app.buttons[id].label, name)
            XCTAssertTrue(any["liveTable"].firstMatch.buttons[id].exists, "\(id) liegt im Tischmodus")
        }
        XCTAssertFalse(app.buttons["liveStop"].exists, "Im Tischmodus gibt es nur Merker und Pause")
        keepScreenshot(app, name: "Live-Tischmodus")
        let pause = app.buttons["liveTablePause"]
        XCTAssertEqual(pause.label, "Pause"); pause.tap()
        XCTAssertEqual(app.buttons["liveTablePause"].label, "Weiter")
        app.buttons["liveTableClose"].tap()
        XCTAssertTrue(app.buttons["liveStop"].waitForExistence(timeout: 5))
        app.buttons["liveStop"].tap()
        XCTAssertTrue(app.buttons["conversationsAdd"].waitForExistence(timeout: 10), "Beenden schließt die Probe")
        #endif
    }
    /// I6 (lva#1141): dieselbe Ansicht in der größten Schrift der Bedienungshilfen (`AccessibilityXXXL`).
    /// Lesetext wächst mit und scrollt; alle Knöpfe bleiben erreichbar.
    func testLiveStandStaysUsableAtLargestTextSize() throws {
        #if os(iOS)
        let app = XCUIApplication()
        app.launchArguments = ["--live-stand-probe", "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"]
        app.launch()
        let add = app.buttons["conversationsAdd"]
        XCTAssertTrue(add.waitForExistence(timeout: 15)); add.tap()
        let record = app.buttons["recordMeeting"]
        XCTAssertTrue(record.waitForExistence(timeout: 10)); record.tap()
        let any = app.descendants(matching: .any)
        // Titel, Status und Hinweis stehen bei größter Schrift ungekürzt als Kopf im scrollenden Inhalt.
        XCTAssertTrue(app.staticTexts["TEST Jour fixe Digitalisierung"].waitForExistence(timeout: 10))
        for id in ["liveMarker", "livePersonJoined", "liveStop", "livePause", "liveNote", "liveMinimize", "liveMore"] {
            XCTAssertTrue(app.buttons[id].isHittable, "\(id) bleibt bei größter Schrift erreichbar")
        }
        keepScreenshot(app, name: "Live-Stand-AX5")
        // Frage mit möglicher Antwort: Stelle der Antwort und Entscheidung sind erreichbar.
        let question = app.buttons.matching(NSPredicate(format: "identifier == 'liveEntry' AND label CONTAINS 'Wer liefert die Scanner'")).firstMatch
        XCTAssertTrue(bring(question, in: app)); question.tap()
        XCTAssertTrue(app.buttons["liveItemAnswerQuote"].firstMatch.waitForExistence(timeout: 5))
        keepScreenshot(app, name: "Live-Eintrag-AX5")
        let done = app.buttons["liveItemDone"]
        XCTAssertTrue(bring(done, in: app), "„Ja, abschließen“ ist bei größter Schrift erreichbar"); done.tap()
        let answered = app.buttons.matching(NSPredicate(format: "identifier == 'liveEntry' AND label CONTAINS 'Wer liefert die Scanner' AND label ENDSWITH ', beantwortet'")).firstMatch
        XCTAssertTrue(answered.waitForExistence(timeout: 5))
        // Tischmodus: Das Thema wächst mit der Schrift (Standard 27 pt), die Knöpfe stehen untereinander.
        liveMenu(app, item: "liveTableOpen")
        let topic = any["liveTableTopic"].firstMatch
        XCTAssertTrue(topic.waitForExistence(timeout: 5))
        XCTAssertEqual(topic.label, "Schulung")
        XCTAssertGreaterThan(topic.frame.height, 50, "Lesetext im Tischmodus ist nicht gedeckelt")
        let pause = app.buttons["liveTablePause"], marker = app.buttons["liveTableMarker"], close = app.buttons["liveTableClose"]
        XCTAssertTrue(pause.isHittable); XCTAssertTrue(marker.isHittable); XCTAssertTrue(close.isHittable)
        XCTAssertLessThanOrEqual(marker.frame.maxY, pause.frame.minY, "Bei größter Schrift stehen die Knöpfe untereinander")
        keepScreenshot(app, name: "Live-Tischmodus-AX5")
        // Der letzte Eintrag des Themas lässt sich ganz über die Knöpfe ziehen; nichts bleibt darunter verdeckt.
        let last = any.matching(NSPredicate(format: "identifier == 'liveTableEntry' AND label CONTAINS 'Personalrat'")).firstMatch
        XCTAssertTrue(bring(last, in: app, at: 0.5, above: marker), "Der Inhalt scrollt über den Knöpfen")
        XCTAssertTrue(close.isHittable, "„Tischmodus beenden“ scrollt nicht weg")
        marker.tap()
        XCTAssertEqual(pause.label, "Pause"); pause.tap()
        XCTAssertEqual(app.buttons["liveTablePause"].label, "Weiter")
        close.tap()
        XCTAssertTrue(any["liveMarkerCount"].firstMatch.waitForExistence(timeout: 5), "Der Merker aus dem Tischmodus ist gezählt")
        let stop = app.buttons["liveStop"]
        XCTAssertTrue(settle(stop)); stop.tap()
        XCTAssertTrue(app.buttons["conversationsAdd"].waitForExistence(timeout: 10))
        #endif
    }
    func testRetryReconstructsComponentsAfterSetupFailure() throws {
        let app = XCUIApplication(); app.launchArguments = ["--setup-failure-probe", "--no-handsfree"]; app.launch()
        let status = app.staticTexts["status"]
        XCTAssertTrue(status.waitForExistence(timeout: 15))
        XCTAssertTrue(status.label.contains("Speicherprüfung"))
        app.buttons["Erneut versuchen"].tap()
        let record = app.buttons["record"]; record.tap()
        expectation(for: NSPredicate(format: "label == %@", "Aufnahme sichern"), evaluatedWith: record)
        waitForExpectations(timeout: 15)
        record.tap()
        XCTAssertEqual(record.label, "Sprechen")
    }
    func testNotesInConversationsSearchAndModelDismissal() throws {
        // Die Probe legt eine beantwortete Sprachnotiz an; ein frischer Simulator hat sonst keine.
        let app = XCUIApplication(); app.launchArguments = ["--original-playback-probe"]; app.launch()
        openSettings(app)
        XCTAssertTrue(app.buttons["Fertig"].waitForExistence(timeout: 10))
        app.buttons["Fertig"].tap()
        XCTAssertTrue(app.buttons["record"].waitForExistence(timeout: 10))
        // Ein Reiter „Gespräche“ (I1): Sprachnotizen stehen in der Liste, der Verlauf ist weder Reiter noch Unterseite.
        XCTAssertTrue(app.navigationBars["Gespräche"].exists)
        XCTAssertFalse(app.tabBars.buttons["Verlauf"].exists)
        XCTAssertFalse(app.buttons["historyButton"].exists)
        // Die Ablage ist kein Reiter (I11). In „Gespräche“ steht oben der Kalender (I3), die Ablage ist ein Eintrag im Menü
        // „Mehr“; sie öffnet als Seite, „Zurück“ führt zur Liste. Im Plus-Menü steht sie nicht (es fügt nur hinzu).
        XCTAssertFalse(app.tabBars.buttons["Ablage"].exists)
        XCTAssertFalse(app.tabBars.buttons["Transkripte"].exists)
        XCTAssertFalse(app.buttons["ablageButton"].exists)
        let more = app.buttons["conversationsMore"]
        XCTAssertTrue(more.waitForExistence(timeout: 10)); more.tap()
        let ablage = app.buttons["ablageMenuItem"]
        XCTAssertTrue(ablage.waitForExistence(timeout: 10)); ablage.tap()
        XCTAssertTrue(app.navigationBars["Ablage"].waitForExistence(timeout: 10))
        keepScreenshot(app, name: "Ablage-als-Seite")
        app.navigationBars["Ablage"].buttons.firstMatch.tap()
        XCTAssertTrue(app.buttons["record"].waitForExistence(timeout: 10))
        let entry = app.buttons.matching(identifier: "historyEntry").firstMatch
        XCTAssertTrue(entry.waitForExistence(timeout: 10))
        // Die Zeile zeigt die Antwort der Notiz, nicht nur ihren Stand.
        XCTAssertTrue(app.staticTexts["Testantwort."].exists)
        // Drei Symbole in der Kopfzeile: Die Einstellungen sind dort kein eigener Knopf (sie stehen im Menü „Mehr“).
        // Geprüft über die Beschriftung, und zwar in der ganzen App: Bei geschlossenem Menü und Blatt gibt es keinen solchen Knopf.
        XCTAssertTrue(app.buttons["conversationsCalendar"].exists)
        XCTAssertTrue(app.buttons["conversationsAdd"].exists)
        XCTAssertTrue(app.buttons["conversationsMore"].exists)
        XCTAssertFalse(app.buttons["Einstellungen"].exists)
        entry.tap()
        XCTAssertTrue(app.staticTexts["Deine Aufnahme"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.staticTexts["Antwort"].exists)
        keepScreenshot(app, name: "Sprachnotiz")
        app.navigationBars.buttons.firstMatch.tap()
        XCTAssertTrue(app.buttons["record"].waitForExistence(timeout: 10))
        keepScreenshot(app, name: "Gespraeche-Liste")
        app.swipeDown()
        let search = app.searchFields.firstMatch
        XCTAssertTrue(search.waitForExistence(timeout: 10))
        search.tap(); search.typeText("zz_nonexistent_voice_note_zz")
        XCTAssertTrue(app.staticTexts["Keine Treffer für „zz_nonexistent_voice_note_zz“."].waitForExistence(timeout: 10))
        keepScreenshot(app, name: "Gespraeche-Suche")
    }
    func testModelPanelShowsLocalModelChoices() throws {
        let app = XCUIApplication(); app.launch()
        openSettings(app)
        XCTAssertTrue(app.navigationBars["Einstellungen"].waitForExistence(timeout: 10))
        // Der Abschnitt liegt unterhalb des sichtbaren Bereichs und kommt erst beim Scrollen in den Baum.
        let header = app.staticTexts["Lokale Sprachmodelle"]
        for _ in 0..<8 {
            if header.exists { break }
            app.swipeUp()
        }
        XCTAssertTrue(header.waitForExistence(timeout: 10))
        let qwen = app.staticTexts["Qwen – kurze Antworten"]
        for _ in 0..<4 {
            if qwen.exists { break }
            app.swipeUp()
        }
        XCTAssertTrue(app.staticTexts["Whisper Base"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.staticTexts["Whisper Small"].waitForExistence(timeout: 10))
        XCTAssertTrue(qwen.waitForExistence(timeout: 10))
        keepScreenshot(app, name: "Sprachmodelle")
    }
    func testDamagedHistoryIsVisibleAndCanBeRecovered() throws {
        let app = XCUIApplication()
        app.launchArguments = ["--corrupt-history-probe"]
        app.launch()
        defer { app.launchArguments = ["--restore-history-probe"]; app.launch() }
        XCTAssertTrue(app.staticTexts["Verlauf beschädigt – Originaldateien erhalten"].waitForExistence(timeout: 15))
        app.swipeUp()
        XCTAssertTrue(app.buttons["Audiodatei sichern"].exists)
        XCTAssertTrue(app.buttons["Wiederherstellung versuchen"].exists)
        let screenshot = XCTAttachment(screenshot: app.screenshot()); screenshot.lifetime = .keepAlways; add(screenshot)
        app.launchArguments = ["--restore-history-probe"]; app.launch()
        XCTAssertTrue(app.buttons["record"].waitForExistence(timeout: 15))
        XCTAssertFalse(app.staticTexts["Verlauf beschädigt – Originaldateien erhalten"].exists)
    }
    #endif

}
