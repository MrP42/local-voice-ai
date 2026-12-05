"""Offline-Wächter für Live-Ansicht und Tischmodus (I6, lva#1141).

Das Verhalten der Anzeige-Projektion prüfen die LiveStandDisplayTests am Mac; hier stehen die
Verdrahtung, die Schriftgrade des Tischmodus, Kontraste und die Grenzen der DEBUG-Probe.
"""
import hashlib
import pathlib
import re
import runpy
import unittest
from unittest.mock import patch

ROOT = pathlib.Path(__file__).resolve().parents[1]
VIEWS = ("iPhone/LiveMeeting/LiveStandViews.swift", "iPhone/LiveMeeting/LiveTableView.swift")
PHONE = VIEWS + ("iPhone/LiveMeeting/LiveStandProbe.swift", "iPhone/LiveMeeting/LiveMeetingViews.swift",
                 "VoiceCore/Sources/VoiceCore/LiveStandDisplay.swift")


def read(path):
    return (ROOT / path).read_text("utf-8")


def uid(name):
    return hashlib.sha1(name.encode()).hexdigest()[:24].upper()


def rgb(value):
    return ((value >> 16) & 255, (value >> 8) & 255, value & 255)


def blend(foreground, background, alpha):
    return tuple(b * (1 - alpha) + f * alpha for f, b in zip(foreground, background))


def contrast(first, second):
    def luminance(color):
        channels = [c / 255 for c in color]
        linear = [c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4 for c in channels]
        return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
    high, low = sorted((luminance(first), luminance(second)), reverse=True)
    return (high + 0.05) / (low + 0.05)


def literals(source):
    """Sichtbare Texte: Zeichenketten ohne Kommentare."""
    code = "\n".join(line.split("//", 1)[0] for line in source.splitlines())
    return re.findall(r'"((?:[^"\\]|\\.)*)"', code)


class LiveStandViewContracts(unittest.TestCase):
    def test_new_sources_are_in_the_phone_target_once(self):
        with patch.object(pathlib.Path, "write_bytes"), patch.object(pathlib.Path, "mkdir"):
            objects = runpy.run_path(str(ROOT / "scripts/generate_project.py"))["objects"]
        project = read("LocalVoice.xcodeproj/project.pbxproj")
        phase = objects[uid("VoicePhone" + "sources")]
        paths = [objects[objects[item]["fileRef"]]["path"] for item in phase["files"]]
        checked_in = re.search(r'"' + uid("VoicePhone" + "sources") + r'" = \{ ([^{}]*)\}', project)
        self.assertIsNotNone(checked_in)
        for path in PHONE:
            with self.subTest(path=path):
                self.assertTrue((ROOT / path).is_file())
                self.assertEqual(paths.count(path), 1)
                self.assertEqual(checked_in.group(1).count('"' + uid("VoicePhone" + path) + '"'), 1)
        # Dateinamen sind im Target eindeutig, auch über Ordner hinweg.
        names = [pathlib.PurePosixPath(path).name for path in paths]
        self.assertEqual(len(names), len(set(names)))
        # Die Uhr hat keine Live-Ansicht; die neuen Dateien gehören nur ins iPhone-Target.
        watch = objects[uid("VoiceWatch" + "sources")]
        watch_paths = [objects[objects[item]["fileRef"]]["path"] for item in watch["files"]]
        for path in PHONE:
            self.assertNotIn(path, watch_paths)

    def test_views_take_values_and_actions_not_the_model(self):
        """Dieselbe Ansicht zeigt Aufnahme und Probe; nur der Rahmen kennt das Modell."""
        for path in VIEWS:
            with self.subTest(path=path):
                source = read(path)
                self.assertNotIn("LiveMeetingModel", source)
                self.assertNotIn("ObservedObject", source)
        screen = read("iPhone/LiveMeeting/LiveMeetingViews.swift")
        board = screen.split("struct LiveMeetingBoard: View", 1)[1]
        self.assertNotIn("model.", board)
        self.assertNotIn("legacyLive", screen)
        frame = screen.split("struct LiveMeetingScreen: View", 1)[1].split("struct LiveMeetingBoard: View", 1)[0]
        self.assertIn("LiveMeetingBoard(content: content, actions: actions, notes: $model.notes)", frame)
        for action in ("confirmDone: { id in model.confirmDone(id) }", "discard: { id in model.discard(id) }",
                       "rejectAnswer: { id in model.rejectAnswer(id) }", "setMarker: { model.setMarker() }",
                       "adoptProposal: { id in model.adoptRecommendation(id); return !LiveStandDisplay.isOpenProposal(id, in: model.live) }",
                       "discardProposal: { id in model.discardRecommendation(id); return !LiveStandDisplay.isOpenProposal(id, in: model.live) }",
                       "pause: { model.pause() }", "resume: { model.resume() }"):
            self.assertIn(action, frame)
        self.assertIn("stand: model.live", frame)

    def test_consent_stays_one_tap_away(self):
        """„Person kommt“ hält die Aufnahme an; ohne neue Bestätigung gibt es kein „Weiter“."""
        screen = read("iPhone/LiveMeeting/LiveMeetingViews.swift")
        self.assertIn("personJoined: { model.requestJoin(); consentFor = .personJoined(model.audioPosition) }", screen)
        bar = screen.split("private var actionBar: some View", 1)[1].split("private var stopButton: some View", 1)[0]
        self.assertIn('barButton("Person kommt", "person.badge.plus", id: "livePersonJoined", action: actions.personJoined)', bar)
        waiting = bar.split("if waitingForConsent {", 1)[1].split("} else if", 1)[0]
        self.assertIn('barButton("Einwilligung"', waiting)
        self.assertNotIn("actions.resume", waiting)
        self.assertIn("content.phase == .awaitingConsent || content.phase == .savingConsent", screen)
        # Verlangt die Aufnahme eine Einwilligung, endet der Tischmodus: Dort gäbe es den Knopf nicht.
        self.assertIn(".onChange(of: content.running) { _, running in if !running { tableMode = false } }", screen)
        self.assertIn("if tableMode, content.running { table(display) } else { overview(display) }", screen)

    def test_stand_shows_topics_agenda_and_marked_proposals(self):
        views = read(VIEWS[0])
        body = views.split("struct LiveStandView: View", 1)[1].split("extension LiveStandView", 1)[0]
        for required in ("if !display.planned.isEmpty { agendaBar }", "if !display.summary.isEmpty { summaryCard }",
                         "ForEach(display.topics) { topic in topicBlock(topic) }",
                         "if !display.proposals.isEmpty { proposalArea }", 'select(.entry(entry.id))',
                         'Label("Vorschläge der KI", systemImage: "sparkles")', "dash: [5, 4]",
                         '"Vorschläge stehen erst im Stand, wenn du sie übernimmst."'):
            self.assertIn(required, body)
        # Abhaken und Verwerfen nur für offene Aufgaben und Fragen; „Noch offen“ nur bei vorgeschlagener Antwort.
        sheet = views.split("struct LiveStandItemSheet: View", 1)[1].split("struct LiveAgendaSheet: View", 1)[0]
        self.assertIn("if let entry = detail.entry, entry.canClose { actions(entry, answerShown: !detail.answerQuotes.isEmpty) }", sheet)
        self.assertEqual(sheet.count(".accessibilityIdentifier(id)"), 2)  # Zitat und Knopf tragen die übergebene Kennung
        proposed = sheet.split("if entry.state == .answerProposed {", 1)[1].split("} else {", 1)[0]
        self.assertIn("rejectAnswer(entry.id)", proposed)
        self.assertEqual(sheet.count("rejectAnswer(entry.id)"), 1)
        core = read("VoiceCore/Sources/VoiceCore/LiveStandDisplay.swift")
        self.assertIn("public var canClose: Bool { (kind == .task || kind == .question) && state != .closed }", core)
        self.assertIn('case "discarded": return nil', core)

    def test_wording_never_claims_verification(self):
        """Ein Zitat zeigt eine Stelle; es prüft nichts."""
        for path in VIEWS + ("iPhone/LiveMeeting/LiveStandProbe.swift",):
            with self.subTest(path=path):
                for text in literals(read(path)):
                    self.assertIsNone(re.search(r"verifizier|geprüft|belegt|bewiesen", text, re.I), text)
        sheet = read(VIEWS[0])
        self.assertIn('var quoteTitle = "Stelle im Transkript"', sheet)
        self.assertIn('quoteTitle: "Anlass"', sheet)
        self.assertIn('"Die KI meint, diese Frage wurde beantwortet. Du entscheidest."', sheet)
        # Gegenprobe: Der Wächter schlägt auf die verbotenen Wörter an, auch klein geschrieben.
        for bad in ('Text("Belegt")', 'Text("von der KI geprüft")', 'Label("Verifiziert", systemImage: "x")'):
            self.assertTrue(any(re.search(r"verifizier|geprüft|belegt|bewiesen", t, re.I) for t in literals(bad)))

    def test_every_control_is_wired_to_its_own_action(self):
        """Gegenproben aus der Prüfung: vertauschte Aktionen, ein Zitat ohne Sprung, eine wirkungslose Pause
        oder eine verworfene Auswahl fallen hier auf. Jede Zeile nennt Knopf und Aktion zusammen."""
        views, table = read(VIEWS[0]), read(VIEWS[1])
        screen = read("iPhone/LiveMeeting/LiveMeetingViews.swift")
        sheet = views.split("struct LiveStandItemSheet: View", 1)[1].split("struct LiveAgendaSheet: View", 1)[0]
        for line in (
            'actionButton(answerShown ? "Ja, abschließen" : "Beantwortet", "checkmark", primary: true, id: "liveItemDone") { confirmDone(entry.id); return true }',
            'actionButton("Noch offen", "arrow.uturn.backward", primary: false, id: "liveItemReopen") { rejectAnswer(entry.id); return true }',
            'actionButton(entry.kind == .question ? "Beantwortet" : "Erledigt", "checkmark", primary: true, id: "liveItemDone") { confirmDone(entry.id); return true }',
            'actionButton("Verwerfen", "xmark", primary: false, id: "liveItemDiscard") { discard(entry.id); return true }',
            'actionButton("Übernehmen", "plus", primary: true, id: "liveProposalAdopt") { adoptProposal(proposal.id) }',
            'actionButton("Verwerfen", "xmark", primary: false, id: "liveProposalDiscard") { discardProposal(proposal.id) }',
            # Das Blatt schließt nur, wenn die Aktion gewirkt hat.
            "Button { if action() { dismiss() } } label: {",
            "private func actionButton(_ title: String, _ icon: String, primary: Bool, id: String, action: @escaping () -> Bool) -> some View {",
            "let adoptProposal: (String) -> Bool",
            "let discardProposal: (String) -> Bool",
            "Button { jump(quote.id); dismiss() } label: {",
            'ForEach(detail.quotes) { quote in quoteRow(quote, id: "liveItemQuote") }',
            'ForEach(quotes) { quote in quoteRow(quote, id: "liveItemAnswerQuote") }',
        ):
            with self.subTest(line=line):
                self.assertEqual(sheet.count(line), 1)
        # Jede Aktion hat genau ihre Knöpfe; keine steht zusätzlich an einem fremden.
        self.assertNotIn("action(); dismiss()", sheet)
        # Übernehmen gibt es nur, wenn der Stand den Vorschlag annimmt; das Blatt nennt das Ziel-Thema oder den Grund.
        offer = sheet.split("@ViewBuilder private func proposalActions(", 1)[1].split("static func adoptNote(", 1)[0]
        self.assertIn('Text(Self.adoptNote(proposal)).font(.subheadline).accessibilityIdentifier("liveProposalNote")', offer)
        gate = offer.split("if proposal.canAdopt {", 1)[1].split("}", 1)[0]
        self.assertIn('id: "liveProposalAdopt")', gate)
        self.assertNotIn("liveProposalDiscard", gate)  # Verwerfen geht immer
        note = sheet.split("static func adoptNote(", 1)[1].split("private func actionButton(", 1)[0]
        for part in ("switch proposal.adoptBlock {", "case .none:", "case .keinThema:", "case .keinBeleg:", "case .nichtVorgeschlagen:",
                     'proposal.target.map { " ins Thema „" + $0 + "“" } ?? " in den Stand"',
                     '"Übernehmen geht, sobald wieder ein Thema läuft."',
                     '"Zu diesem Vorschlag gibt es keine Stelle im Transkript. Deshalb lässt er sich nicht übernehmen."'):
            with self.subTest(part=part):
                self.assertEqual(note.count(part), 1)
        # Jeder Grund hat seinen eigenen Satz: Vertauschte Texte fallen auf.
        branches = {}
        for chunk in note.split("case .")[1:]:
            name, body = chunk.split(":", 1)
            branches[name] = body
        self.assertEqual(sorted(branches), ["keinBeleg", "keinThema", "nichtVorgeschlagen", "none"])
        for name, text in (("none", '"Übernehmen setzt den Vorschlag als " + kind + topic + "."'),
                           ("keinThema", '"Übernehmen geht, sobald wieder ein Thema läuft."'),
                           ("keinBeleg", '"Zu diesem Vorschlag gibt es keine Stelle im Transkript. Deshalb lässt er sich nicht übernehmen."'),
                           ("nichtVorgeschlagen", '"Dieser Vorschlag lässt sich nicht übernehmen."')):
            with self.subTest(branch=name):
                self.assertIn("return " + text, branches[name])
                for other, body in branches.items():
                    if other != name:
                        self.assertNotIn(text, body)
        core = read("VoiceCore/Sources/VoiceCore/LiveStandDisplay.swift")
        self.assertIn("adoptBlock: stand.adoptBlockReason(recommendation.id), target: stand.adoptTarget(recommendation.id)?.title)", core)
        self.assertIn("public var canAdopt: Bool { adoptBlock == nil }", core)
        # Eine Definition für „laufendes Thema“: die des Stands.
        self.assertIn("let currentId = stand.runningTopic?.id", core)
        self.assertNotIn("currentBlock", core)
        self.assertEqual(core.count('status == "open"'), 0)
        for call, count in (("confirmDone(entry.id)", 2), ("discard(entry.id)", 1), ("rejectAnswer(entry.id)", 1),
                            ("adoptProposal(proposal.id)", 1), ("discardProposal(proposal.id)", 1), ("jump(", 1)):
            with self.subTest(call=call):
                self.assertEqual(sheet.count(call), count)
        stand = views.split("struct LiveStandView: View", 1)[1].split("/// Inhalt des Blatts", 1)[0]
        for line in ("Button(action: openAgenda) {", "Button { select(.topic(topic.id)) } label: {",
                     "Button { confirmDone(entry.id) } label: {", "Button { select(.entry(entry.id)) } label: { entryLabel(entry) }",
                     "Button { select(.proposal(proposal.id)) } label: {"):
            with self.subTest(line=line):
                self.assertEqual(stand.count(line), 1)
        # In der Liste selbst wird nichts verworfen und kein Vorschlag übernommen: Das geht nur im Blatt.
        for absent in ("discard", "adopt", "rejectAnswer"):
            self.assertNotIn(absent, stand)
        self.assertIn("Button { dismiss(); select(.agenda(point.id)) } label: {", views)
        board = screen.split("struct LiveMeetingBoard: View", 1)[1].split("private struct LiveTranscriptView", 1)[0]
        for line in (
            ".sheet(item: $selection) { selection in",
            "LiveStandItemSheet(detail: LiveStandDetail.resolve(selection, display: display, stand: content.stand, segments: content.segments),",
            "confirmDone: actions.confirmDone, discard: actions.discard, rejectAnswer: actions.rejectAnswer,",
            "adoptProposal: actions.adoptProposal, discardProposal: actions.discardProposal, jump: jump)",
            "LiveStandView(display: display, aiAllowed: content.aiAllowed, select: { selection = $0 },",
            "confirmDone: actions.confirmDone, openAgenda: { showAgenda = true }, lead: lead,",
            ".sheet(isPresented: $showAgenda, onDismiss: showPending) {",
            "LiveAgendaSheet(display: display) { pendingSelection = $0 }",
            "pendingSelection = nil; selection = next",
            "guard let target = LiveRefinement.displayTarget(for: id, in: content.segments) else { return }",
            "jumpTo = target; tab = .transcript",
            "LiveTranscriptView(content: content, jumpTo: jumpTo, lead: lead, clearJump: { jumpTo = nil })",
            "onMarker: actions.setMarker,",
            "onPause: { content.recording ? actions.pause() : actions.resume() },",
            "onClose: { tableMode = false })",
            'Button("Tischmodus", systemImage: "arrow.up.left.and.arrow.down.right") { tableMode = true }',
            'barButton("Merker", "flag", id: "liveMarker", action: actions.setMarker)',
            'barButton("Weiter", "play.fill", id: "livePause", action: actions.resume)',
            'barButton("Pause", "pause.fill", id: "livePause", action: actions.pause)',
            'barButton("Notiz", "square.and.pencil", id: "liveNote") { tab = .notes }',
            "Button(action: actions.stop) {",
            "Button(action: action) {",
        ):
            with self.subTest(line=line):
                self.assertEqual(board.count(line), 1)
        transcript = screen.split("private struct LiveTranscriptView", 1)[1]
        self.assertIn(".onChange(of: jumpTo, initial: true) { _, id in if let id { following = false; jump(to: id, with: proxy) } }", transcript)
        # Der Sprung setzt nach: In einer Lazy-Liste landet ein einzelner Sprung zu einer fernen Stelle zu kurz.
        jump = transcript.split("private func jump(to id: String, anchor: UnitPoint = .center, with proxy: ScrollViewProxy) {", 1)[1].split("private static let jumpPasses", 1)[0]
        self.assertIn("for _ in 0..<Self.jumpPasses {", jump)
        # Höchstens ein Sprung: Der neue ersetzt den alten; Abbruch wirkt vor jedem Schritt und wird nicht verschluckt.
        self.assertLess(jump.index("jumpTask?.cancel()"), jump.index("jumpTask = Task { @MainActor in"))
        self.assertEqual(jump.count("guard !Task.isCancelled else { return }"), 2)
        self.assertIn("do { try await Task.sleep(for: .milliseconds(120)) } catch { return }", jump)
        self.assertNotIn("try?", jump)
        self.assertLess(jump.rindex("guard !Task.isCancelled else { return }"), jump.index("withAnimation {"))
        self.assertIn(".onDisappear { jumpTask?.cancel(); jumpTask = nil }", transcript)
        self.assertIn("if phase == .interacting { byHand = true; following = false; jumpTask?.cancel() }", transcript)
        self.assertEqual(jump.count("proxy.scrollTo(id, anchor: anchor)"), 2)
        self.assertIn("withAnimation { proxy.scrollTo(id, anchor: anchor) }", jump)
        self.assertIn("private static let jumpPasses = 3", transcript)
        # Das Transkript folgt dem Gespräch (Patrick 05.12.2026: „kein Autoscrollen im Transkript“): Es öffnet am Ende,
        # folgt neuen Sätzen und der Zeile, die noch erkannt wird, und ruht, sobald die Person selbst scrollt.
        for line in (".defaultScrollAnchor(.bottom, for: .initialOffset)",
                     ".onAppear { if jumpTo == nil { jump(to: Self.endID, anchor: .bottom, with: proxy) } }",
                     ".onChange(of: shown.count) { _, _ in follow(proxy) }",
                     ".onChange(of: content.volatile) { _, _ in follow(proxy) }",
                     "guard following, jumpTo == nil else { return }",
                     "proxy.scrollTo(Self.endID, anchor: .bottom)",
                     "if byHand, nearEnd, jumpTo != nil { clearJump() }",
                     "if nearEnd, byHand || jumpTo == nil { following = true }",
                     # „Zum Ende“ nur abseits des Endes: nicht bei kurzem Transkript und nicht, wenn die Person schon dort ist.
                     ".overlay(alignment: .bottom) { if !following, !nearEnd { endButton(proxy) } }",
                     "clearJump(); following = true",
                     'Label("Zum Ende", systemImage: "arrow.down")',
                     '.accessibilityIdentifier("liveTranscriptEnd")',
                     "Color.clear.frame(height: 1).id(Self.endID).accessibilityHidden(true)"):
            with self.subTest(line=line):
                self.assertEqual(transcript.count(line), 1)
        # Der Endanker steht nach allem anderen, auch nach der Zeile, die noch erkannt wird.
        self.assertLess(transcript.index('.id("volatile")'), transcript.index(".id(Self.endID)"))
        self.assertLess(transcript.index("legend(shown)"), transcript.index(".id(Self.endID)"))
        ui = read("UITests/VoiceUITests.swift")
        for check in ('app.buttons["liveTranscriptEnd"]', "inside(newest, of: transcript)",
                      "toEnd.waitForNonExistence(timeout: 5)", 'XCTAssertFalse(toEnd.exists'):
            with self.subTest(check=check):
                self.assertIn(check, ui)
        # Die Probe ist lang genug, dass der UI-Test einen fernen Sprung prüft.
        probe = read("iPhone/LiveMeeting/LiveStandProbe.swift")
        self.assertIn("private static let filler: [LiveSegment] = (0..<54).map { index in", probe)
        self.assertIn("static let segments: [LiveSegment] = (spoken + filler).sorted { $0.start < $1.start }", probe)
        tests = read("UITests/VoiceUITests.swift")
        self.assertIn("inside(spoken, of: transcript)", tests)
        self.assertIn("if steady >= 2 { return true }", tests)
        self.assertIn('.accessibilityIdentifier(jumpTo == s.id ? "liveSegmentShown" : "liveSegment")', transcript)
        for line in ('Button(action: onMarker) { bigLabel("Merker", "flag", primary: false) }',
                     'Button(action: onPause) { bigLabel(recording ? "Pause" : "Weiter", recording ? "pause.fill" : "play.fill", primary: true) }',
                     "Button(action: onClose) {"):
            with self.subTest(line=line):
                self.assertEqual(table.count(line), 1)

    def test_answer_places_have_their_own_section_before_the_decision(self):
        """Die Stellen der Frage verdrängen die Stelle der Antwort nie; wer abschließt, sieht sie vorher."""
        views = read(VIEWS[0])
        core = read("VoiceCore/Sources/VoiceCore/LiveStandDisplay.swift")
        self.assertIn("evidence: item.evidence, answerEvidence: kind == .question ? item.answer_evidence : [])", core)
        resolve = views.split("static func resolve(", 1)[1].split("/// Blatt zu einem Eintrag", 1)[0]
        entry = resolve.split("case .entry(let id):", 1)[1].split("case .topic(let id):", 1)[0]
        self.assertIn("quotes: LiveStandDisplay.quotes(for: entry.evidence, in: segments), entry: entry)", entry)
        self.assertIn("detail.answerQuotes = LiveStandDisplay.quotes(for: entry.answerEvidence, in: segments)", entry)
        self.assertIn('detail.answerTitle = entry.state == .answerProposed ? "Mögliche Antwort" : "Antwort"', entry)
        # Die gemischte Liste des Stands (Frage und Antwort zusammen) speist kein Blatt eines Eintrags.
        self.assertNotIn("stand.evidence(for:", entry)
        content = views.split("@ViewBuilder private func content(_ detail: LiveStandDetail) -> some View {", 1)[1].split("private func heading", 1)[0]
        order = [content.index(part) for part in (
            "if let title = detail.answerTitle { answer(title, detail.answerQuotes) }",
            "if let entry = detail.entry, entry.canClose { actions(entry, answerShown: !detail.answerQuotes.isEmpty) }",
            "if let proposal = detail.proposal { proposalActions(proposal) }",
            "heading(detail.quoteTitle)")]
        self.assertEqual(order, sorted(order))
        self.assertIn('"Die Stelle der möglichen Antwort steht nicht mehr im Transkript."', views)
        # VoiceOver nennt, wer es gesagt hat.
        self.assertIn('let who: String = quote.speaker.map { "Zitat von " + $0 } ?? "Zitat"', views)
        self.assertIn('return who + ": " + quote.text + ", bei " + time', views)
        self.assertIn(".accessibilityLabel(Self.spoken(quote))", views)

    def test_largest_text_size_keeps_controls_fixed_and_text_whole(self):
        """Bilder zu 6ce33771: Bei größter Schrift brach die Uhr um, der Titel war gekürzt, Kopf und Hinweis nahmen
        den halben Bildschirm, und ein langer Knopfname lief aus dem Knopf."""
        screen = read("iPhone/LiveMeeting/LiveMeetingViews.swift")
        board = screen.split("struct LiveMeetingBoard: View", 1)[1].split("private struct LiveTranscriptView", 1)[0]
        self.assertIn("if large { compactHeader } else { header; hintBanner }", board)
        self.assertIn("Text(LiveMeetingScreen.clock(content.seconds)).font(.headline.monospacedDigit()).lineLimit(1).fixedSize()", board)
        compact = board.split("private var compactHeader: some View", 1)[1].split("@ViewBuilder private var hintBanner", 1)[0]
        self.assertIn("clock", compact)
        # Verkleinern und das Menü (Tischmodus, KI-Auswertung, Einstellungen) bleiben auch bei größter Schrift fest oben (lva#1197).
        self.assertIn("minimizeButton", compact)
        self.assertIn("moreMenu", compact)
        self.assertNotIn("titleText", compact)
        lead = board.split("private var lead: AnyView? {", 1)[1].split("/// Statuszeile", 1)[0]
        self.assertIn("guard large else { return nil }", lead)
        self.assertIn("Text(titleText).font(.headline).accessibilityAddTraits(.isHeader)", lead)
        self.assertIn("marks", lead)
        self.assertIn("Text(hint)", lead)
        self.assertNotIn(".lineLimit(", lead)
        # Der Kopf scrollt in allen drei Reitern mit.
        self.assertIn("if let lead { lead }", read(VIEWS[0]).split("struct LiveStandView: View", 1)[1].split("@ViewBuilder private var notices", 1)[0])
        self.assertIn("if let lead { lead }", screen.split("private struct LiveTranscriptView", 1)[1])
        self.assertIn("VStack(alignment: .leading, spacing: 12) { lead; notesEditor.frame(minHeight: 320) }", board)
        # Bedienknöpfe mit festem Symbol nennen ihren Namen beim Gedrückthalten.
        self.assertIn('.accessibilityShowsLargeContentViewer { Label("Verkleinern", systemImage: "chevron.down") }', board)
        self.assertIn('.accessibilityShowsLargeContentViewer { Label("Mehr", systemImage: "ellipsis") }', board)
        views = read(VIEWS[0])
        button = views.split("private func actionButton(", 1)[1].split("\n}\n", 1)[0]
        self.assertIn("if typeSize.isAccessibilitySize { Text(title).multilineTextAlignment(.center) } else { Label(title, systemImage: icon) }", button)
        self.assertIn(".padding(.horizontal, 16).padding(.vertical, 8)", button)
        self.assertNotIn("Capsule()", button)
        # Blätter decken in halber Höhe.
        self.assertEqual(views.count(".presentationBackground(VoicePalette.background)"), 2)
        self.assertIn(".scrollContentBackground(.hidden).background(VoicePalette.background)", views)

    def test_container_identifiers_do_not_replace_those_of_their_buttons(self):
        """Am Mac trugen alle Knöpfe des Tischmodus die Kennung „liveTable“: Eine Kennung an einem Behälter ohne
        eigenes Element geht auf seine Kinder über. Behälter bekommen deshalb ein eigenes Element; für Listen und
        Blätter sichern die UI-Tests ab, welches Element die Kennung trägt."""
        table, views = read(VIEWS[1]), read(VIEWS[0])
        screen = read("iPhone/LiveMeeting/LiveMeetingViews.swift")
        for source, identifier in ((table, "liveTable"), (screen, "liveLead"), (views, "liveProposals"),
                                   (views, 'topic.isCurrent ? "liveTopicCurrent" : "liveTopic"')):
            with self.subTest(identifier=identifier):
                name = identifier if "?" in identifier else '"' + identifier + '"'
                before = source.split(".accessibilityIdentifier(" + name + ")", 1)[0].rstrip().splitlines()[-1].strip()
                self.assertEqual(before, ".accessibilityElement(children: .contain)")
        # Listen und Blätter: Die Kennung gibt es genau einmal. Welches Element sie trägt und dass die Kinder ihre
        # eigenen Kennungen behalten, prüfen die UI-Tests am laufenden Programm.
        for source, identifier in ((views, "liveStand"), (views, "liveItemSheet"), (views, "liveAgendaSheet"),
                                   (screen, "liveTranscript"), (table, "liveTable")):
            with self.subTest(identifier=identifier):
                self.assertEqual(source.count('.accessibilityIdentifier("' + identifier + '")'), 1)
        tests = read("UITests/VoiceUITests.swift")
        case = tests.split("func testLiveStandShowsTopicsQuoteAndTableMode()", 1)[1].split("\n    func ", 1)[0]
        for check in ('app.scrollViews["liveStand"]', 'app.scrollViews["liveItemSheet"]', 'app.scrollViews["liveTranscript"]',
                      'any.matching(identifier: "liveStand").count, 1',
                      'any.matching(identifier: "liveItemSheet").count, 1', 'any.matching(identifier: "liveTranscript").count, 1',
                      'any.matching(identifier: "liveAgendaSheet").count, 1', 'any.matching(identifier: "liveTable").count, 1',
                      'app.buttons.matching(identifier: id).count, 1'):
            with self.subTest(check=check):
                self.assertIn(check, case)
        # Blatt bei größter Schrift ganz offen; die Zeile unter dem Zitat bricht geordnet um.
        self.assertIn(".presentationDetents(typeSize.isAccessibilitySize ? [.large] : [.medium, .large])", views)
        self.assertIn("HStack(spacing: 6) { quoteMeta(quote) }", views)
        self.assertIn("VStack(alignment: .leading, spacing: 2) { quoteMeta(quote) }", views)

    def test_table_mode_reading_text_grows_without_a_cap(self):
        """Abnahme lva#1141: Schriftgrad für 60 cm, Vorschau Bildschirme 4 und 24. Lesetext wächst bis zur
        größten Schrifteinstellung und bricht um; begrenzt ist nur die Beschriftung der zwei Knöpfe."""
        table = read(VIEWS[1])
        for line in ("static let topicSize: CGFloat = 27", "static let entrySize: CGFloat = 19", "static let labelSize: CGFloat = 13",
                     "static let clockSize: CGFloat = 54", "static let buttonSize: CGFloat = 19, buttonCap: CGFloat = 27",
                     "@ScaledMetric(relativeTo: .title) private var topicScaled = LiveTableView.topicSize",
                     "@ScaledMetric(relativeTo: .title3) private var entryScaled = LiveTableView.entrySize",
                     "@ScaledMetric(relativeTo: .footnote) private var labelScaled = LiveTableView.labelSize",
                     "private var topicFont: Font { .system(size: topicScaled, weight: .bold) }",
                     "private var entryFont: Font { .system(size: entryScaled) }",
                     "private var labelFont: Font { .system(size: labelScaled, weight: .bold) }",
                     "private var buttonFont: Font { .system(size: min(buttonScaled, Self.buttonCap), weight: .bold) }"):
            with self.subTest(line=line):
                self.assertIn(line, table)
        code = "\n".join(line.split("//", 1)[0] for line in table.splitlines())
        # Genau ein Deckel, und er gehört den Knöpfen.
        self.assertEqual(code.count("min("), 1)
        self.assertEqual(set(re.findall(r"\b\w+Cap\b", code)), {"buttonCap"})
        self.assertEqual(code.count("buttonFont"), 2)
        self.assertIn(".font(buttonFont)", table.split("private func bigLabel", 1)[1])
        self.assertEqual(table.count(".accessibilityShowsLargeContentViewer {"), 3)  # Merker, Pause, Tischmodus beenden
        self.assertIn('Image(systemName: "arrow.down.right.and.arrow.up.left").font(.system(size: 20, weight: .semibold))', table)
        # Die Uhr steht fest und ist größer als Fließtext in der größten Schrifteinstellung (53 pt).
        self.assertGreater(54, 53)
        # Nichts wird abgeschnitten oder bei großer Schrift weggelassen: Inhalt scrollt, nur die Uhr ist einzeilig.
        self.assertIn("ScrollView {", table)
        self.assertEqual(table.count(".lineLimit("), 1)
        self.assertIn(".minimumScaleFactor(0.6).lineLimit(1)", table)
        self.assertNotIn(".dynamicTypeSize(", table)
        self.assertNotIn(".truncationMode(", table)
        self.assertNotIn("if !large", code)
        current = table.split("@ViewBuilder private func current(", 1)[1].split("@ViewBuilder private func asides(", 1)[0]
        self.assertIn("\n        asides(topic)\n", current)
        self.assertIn("private var side: CGFloat { large ? 16 : 24 }", table)
        # Zwischen zwei Themen: zuletzt Gesagtes, ein ehrlicher Hinweis, offene Fragen und Vorschlag bleiben.
        self.assertIn("if let topic = display.current { current(topic) } else { waiting }", table)
        waiting = table.split("@ViewBuilder private var waiting: some View", 1)[1].split("private func label(", 1)[0]
        self.assertIn("asides(nil)", waiting)
        self.assertIn('display.topics.isEmpty ? "Das laufende Thema erscheint nach den ersten Minuten." : "Gerade läuft kein Thema."', waiting)

    def test_table_mode_keeps_its_controls_fixed_on_opaque_bars(self):
        table = read(VIEWS[1])
        controls = table.split("private var controls: some View", 1)[1].split("static func markerLine", 1)[0]
        self.assertIn("VStack(spacing: 10) { markerButton; pauseButton }", controls)
        self.assertIn("HStack(spacing: 14) { markerButton; pauseButton }", controls)
        self.assertIn(".background { VoicePalette.background.ignoresSafeArea(edges: .bottom) }", controls)
        # In der Knopfleiste steht kein Lesetext; die Merker-Zeile gehört in den scrollenden Inhalt.
        self.assertNotIn("Text(", controls)
        self.assertNotIn("liveTableMarkers", controls)
        scroll = table.split("ScrollView {", 1)[1].split(".background(VoicePalette.background)", 1)[0]
        self.assertIn("markerNote", scroll)
        self.assertNotIn("clockRow", scroll)
        self.assertIn(".safeAreaInset(edge: .top, spacing: 0) { clockBar }", table)
        self.assertIn(".safeAreaInset(edge: .bottom, spacing: 0) { controls }", table)
        bar = table.split("private var clockBar: some View", 1)[1].split("private var clockRow: some View", 1)[0]
        self.assertIn(".background { VoicePalette.background.ignoresSafeArea(edges: .top) }", bar)
        self.assertEqual(table.count("Button("), 3)  # Merker, Pause, Tischmodus beenden
        self.assertIn(".frame(maxWidth: .infinity, minHeight: 68)", table)
        self.assertIn(".frame(width: 48, height: 48)", table)
        # Wach bleibt der Bildschirm über den Wächter des Modells, solange die Aufnahme läuft.
        model = read("iPhone/LiveMeeting/LiveMeetingModel.swift")
        self.assertIn('awakeToken = IdleTimerGuard.app.acquire("Live-Aufnahme")', model)

    def test_colours_reach_their_contrast(self):
        app = read("Shared/VoiceApp.swift")

        def colour(name):
            return rgb(int(re.search(r"static let " + name + r" = 0x([0-9A-Fa-f]{6})", app).group(1), 16))

        brand = colour("signalYellow")
        views = read(VIEWS[0])
        self.assertIn(".background(VoicePalette.brand.opacity(0.14), in: RoundedRectangle(cornerRadius: 14))", views)
        self.assertIn("strokeBorder(VoicePalette.text.opacity(0.6)", views)
        self.assertIn(".opacity(entry.state == .closed ? 0.72 : 1)", views)
        self.assertIn("static var secondaryText: Color { text.opacity(0.72) }", app)
        for text, background in (("lightText", "lightBackground"), ("darkText", "darkBackground")):
            with self.subTest(scheme=background):
                area = blend(brand, colour(background), 0.14)
                self.assertGreaterEqual(contrast(colour(text), area), 4.5)
                self.assertGreaterEqual(contrast(blend(colour(text), area, 0.72), area), 4.5)
                self.assertGreaterEqual(contrast(blend(colour(text), colour(background), 0.6), colour(background)), 3)
                # Erledigte Einträge stehen mit 72 % Deckkraft auf dem Seitenhintergrund.
                self.assertGreaterEqual(contrast(blend(colour(text), colour(background), 0.72), colour(background)), 4.5)
                # Marken: Text auf 8 % Textfarbe.
                mark = blend(colour(text), colour(background), 0.08)
                self.assertGreaterEqual(contrast(colour(text), mark), 4.5)
        # Die Art eines Eintrags trägt das Symbol, nicht die Farbe: kein Orange, kein Violett.
        for path in VIEWS:
            source = read(path)
            self.assertNotIn(".orange", source)
            self.assertNotIn(".purple", source)

    def test_probe_is_debug_only_and_records_nothing(self):
        probe = read("iPhone/LiveMeeting/LiveStandProbe.swift")
        self.assertTrue(probe.startswith("#if DEBUG\n"))
        self.assertTrue(probe.rstrip().endswith("#endif"))
        self.assertEqual(probe.count("#if "), 1)
        for forbidden in ("LiveMeetingModel(", "LiveCapture", "MeetingLibrary", "LiveSummarizer", "FileManager", "UserDefaults", "AVAudio"):
            self.assertNotIn(forbidden, probe)
        self.assertIn('static let title = "TEST Jour fixe Digitalisierung"', probe)
        self.assertIn('hint: "Probe mit erfundenen Daten. Es wird nichts aufgenommen."', probe)
        # Die Probe ändert den Stand nur über dessen eigene Funktionen.
        for action in ("stand.confirmDone(id)", "stand.discard(id)", "stand.rejectAnswer(id)",
                       "stand.adoptRecommendation(id)", "stand.discardRecommendation(id)"):
            self.assertIn(action, probe)
        screen = read("iPhone/LiveMeeting/LiveMeetingViews.swift")
        self.assertEqual(screen.count("LiveStandProbe"), 2)
        body = screen.split("var body: some View {\n        #if DEBUG", 1)[1].split("#endif", 1)[0]
        self.assertIn("if LiveStandProbe.active { LiveStandProbeScreen() } else { recordingScreen }", body.split("#else", 1)[0])
        self.assertEqual(body.split("#else", 1)[1].strip(), "recordingScreen")
        tests = read("UITests/VoiceUITests.swift")
        case = tests.split("func testLiveStandShowsTopicsQuoteAndTableMode()", 1)[1].split("\n    func ", 1)[0]
        self.assertIn('"--live-stand-probe", "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryL"', case)
        self.assertIn('XCTAssertFalse(app.buttons["consentConfirm"].exists', case)
        for identifier in ("liveSummary", "liveAgendaBar", "liveEntry", "liveItemQuote", "liveItemAnswerQuote", "liveItemDone",
                           "liveItemDiscard", "liveItemReopen", "liveSegmentShown", "liveAgendaPoint", "liveProposal",
                           "liveProposalAdopt", "liveProposalDiscard", "liveProposals", "liveMarker", "liveMarkerCount",
                           "liveTableOpen", "liveTableTopic", "liveTableMarkers", "liveTablePause", "liveTableClose", "liveStop"):
            with self.subTest(identifier=identifier):
                self.assertIn(identifier, case)
                self.assertTrue(any('"' + identifier + '"' in read(path) for path in PHONE), identifier)
        # Dieselbe Probe in der größten Schrift der Bedienungshilfen.
        large = tests.split("func testLiveStandStaysUsableAtLargestTextSize()", 1)[1].split("\n    func ", 1)[0]
        self.assertIn('"--live-stand-probe", "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"', large)
        for identifier in ("liveMarker", "livePersonJoined", "liveStop", "livePause", "liveNote", "liveTableOpen", "liveItemAnswerQuote",
                           "liveItemDone", "liveTableTopic", "liveTableEntry", "liveTableMarker", "liveTablePause", "liveTableClose"):
            with self.subTest(identifier=identifier):
                self.assertIn(identifier, large)
                self.assertTrue(any('"' + identifier + '"' in read(path) for path in PHONE), identifier)
        self.assertIn("XCTAssertGreaterThan(topic.frame.height, 50", large)


if __name__ == "__main__":
    unittest.main()
