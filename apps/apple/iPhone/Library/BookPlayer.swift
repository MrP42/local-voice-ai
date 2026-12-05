import SwiftUI

// Einheits-Player: ein Bildschirm für Hören, Mitlesen und Lesen. Wechsel mit einem Tipp oben
// (Vorbild Audible „Hören / Lesen & Hören“), Quelle Hörbuch oder Vorlesestimme im selben Player.
// Plan: `apps/apple/docs/einheits-player.md`.

struct BookPlayerScreen: View {
    @ObservedObject var playback = LibraryPlayback.shared
    @ObservedObject var look = ReaderAppearance.shared
    @State private var chaptersShown = false
    @State private var infoShown = false
    /// Inhalt und Suche im Textbuch (lva#476); `found` ist die zuletzt aufgeschlagene Fundstelle.
    @State private var findShown = false
    @State private var found: BookFindTarget?
    @State private var reveal: BookReveal?
    @AppStorage(KeepAwakeButton.storageKey) private var keepAwake = false
    @State private var awakeToken: IdleTimerGuard.Token?

    static let controlsCap = DynamicTypeSize.xxLarge
    private var hasText: Bool { !playback.paragraphs.isEmpty }
    private var surface: PlayerSurface { hasText ? playback.surface : .listen }

    var body: some View {
        VStack(spacing: 0) {
            // Bedienelemente wachsen nur bis xxLarge (wie Tab- und Werkzeugleisten von iOS); darüber zeigt
            // langes Drücken die Großansicht (Large Content Viewer). Der Lesetext skaliert voll.
            // Grund: Bei AX5 auf 375 pt liefen Kopf und Leiste sonst aus dem Bild (Gerätedurchgang 06.11.).
            VStack(spacing: 0) {
                PlayerHeader(title: playback.title, subtitle: subtitle, trailing: AnyView(trailing))
                if hasText {
                    SurfaceSwitch().padding(.horizontal, 16).padding(.top, 2).padding(.bottom, 6)
                }
            }
            .dynamicTypeSize(...Self.controlsCap)
            Divider()
            Group {
                switch surface {
                case .listen: PlayerCoverArea()
                case .readListen: ReadAlongText(follow: true, found: found, reveal: reveal)
                case .read: ReadAlongText(follow: false, found: found, reveal: reveal)
                }
            }
            // Lesefenster behält auch bei großer Schrift mehrere Zeilen.
            .frame(maxWidth: .infinity, minHeight: surface == .listen ? 0 : 230, maxHeight: .infinity)
            .layoutPriority(1)
            .background(surface == .listen ? VoicePalette.background : look.background)
            controls
                .dynamicTypeSize(...Self.controlsCap)
                .padding(.horizontal, 20).padding(.vertical, 10)
                .background(.bar)
        }
        .background(VoicePalette.background)
        .sheet(isPresented: $chaptersShown) { AudiobookChapterSheet() }
        .sheet(isPresented: $infoShown) { AudiobookInfoSheet() }
        .sheet(isPresented: $findShown) {
            BookFindSheet(paragraphs: playback.paragraphs, current: playback.paragraphIndex) { go(to: $0) }
        }
        .overlay(alignment: .bottom) { LanguageNoticeBar() }
        .animation(.easeInOut(duration: 0.2), value: playback.languageNotice?.id)
        // „Bildschirm anlassen“ (lva#799): gilt, solange der Player-Bildschirm offen ist, unabhängig
        // von Quelle und Ansicht; über den gemeinsamen Wächter, damit die Live-Aufnahme ihre Sperre behält.
        .onAppear { keepAwakeChanged(keepAwake) }
        .onChange(of: keepAwake) { _, on in keepAwakeChanged(on) }
        .onDisappear { IdleTimerGuard.app.release(awakeToken); awakeToken = nil }
    }

    private func keepAwakeChanged(_ on: Bool) {
        if on {
            if awakeToken == nil { awakeToken = IdleTimerGuard.app.acquire("Player") }
        } else {
            IdleTimerGuard.app.release(awakeToken); awakeToken = nil
        }
    }

    private var subtitle: String {
        let state: String? = playback.preparing ? "wird vorbereitet" : playback.playing ? nil : "pausiert"
        switch playback.source {
        case .audiobook:
            let chapters = playback.chapters
            let base = chapters.count > 1 ? "Kapitel \(playback.chapterIndex + 1) von \(chapters.count)" : "Hörbuch"
            return state.map { "\(base) · \($0)" } ?? base
        case .voice:
            let live = playback.liveTarget.map { " · live \(LiveLanguages.short(playback.liveSource ?? "")) → \(LiveLanguages.short($0))" } ?? ""
            return "Vorlesestimme \(playback.voiceName)" + live + (state.map { " · \($0)" } ?? "")
        case nil: return ""
        }
    }

    @ViewBuilder private var trailing: some View {
        HStack(spacing: 0) {
            KeepAwakeButton()
            if hasText {
                Button { findShown = true } label: { Image(systemName: "magnifyingglass").font(.title3).frame(width: 44, height: 44) }
                    .accessibilityLabel("Inhalt und Suche")
                    .accessibilityHint("Kapitel aufschlagen oder im ganzen Buch suchen")
                    .accessibilityIdentifier("bookFind")
                ReaderAppearanceButton()
                BookTalkButton(compact: true)
            }
            if playback.source == .audiobook {
                Button { infoShown = true } label: { Image(systemName: "info.circle").font(.title3).frame(width: 44, height: 44) }
                    .accessibilityLabel("Angaben zum Buch")
            }
        }
    }

    /// Fundstelle oder Kapitel aufschlagen: die Stelle springt dorthin (wie ein Beleg aus dem
    /// Buch-Gespräch, ohne als gelesen zu zählen), der Text scrollt hin, ein Treffer bleibt markiert.
    private func go(to target: BookFindTarget) {
        guard playback.paragraphs.indices.contains(target.paragraph) else { return }
        let p = playback.paragraphs[target.paragraph]
        playback.jump(toOffset: p.textStart + (target.range?.location ?? 0), autoplay: false)
        if surface == .listen { playback.show(.read) }
        found = target.range == nil ? nil : target
        reveal = BookReveal(token: (reveal?.token ?? 0) + 1, paragraph: target.paragraph)
    }

    @ViewBuilder private var controls: some View {
        if surface == .read { ReadingBar() }
        else if playback.source == .audiobook { AudiobookControls(chaptersShown: $chaptersShown, compact: surface == .readListen) }
        else { VoiceControls() }
    }
}

/// „Hören · Lesen & Hören · Lesen“: ein Tipp, die Stelle bleibt.
struct SurfaceSwitch: View {
    @ObservedObject var playback = LibraryPlayback.shared
    var body: some View {
        // Eigenes Segment statt `.segmented`: das System-Segment ist nur 32 pt hoch, gefordert sind 44 pt.
        HStack(spacing: 2) {
            ForEach(PlayerSurface.allCases, id: \.self) { item in
                let on = item == playback.surface
                Button { withAnimation(.easeInOut(duration: 0.2)) { playback.show(item) } } label: {
                    Text(item.title).font(.subheadline.weight(on ? .semibold : .regular))
                        .lineLimit(1).minimumScaleFactor(0.75)
                        .foregroundStyle(VoicePalette.text)
                        .frame(maxWidth: .infinity, minHeight: 44)
                        .background(on ? VoicePalette.background : Color.clear, in: RoundedRectangle(cornerRadius: 9))
                        .shadow(color: .black.opacity(on ? 0.15 : 0), radius: 2, y: 1)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(item.title)
                .accessibilityAddTraits(on ? [.isSelected] : [])
                .accessibilityShowsLargeContentViewer()
            }
        }
        .padding(2)
        .background(Color(.tertiarySystemFill), in: RoundedRectangle(cornerRadius: 11))
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Ansicht")
        .accessibilityIdentifier("playerSurface")
        .accessibilityHint("Wechselt zwischen Cover, Mitlesen beim Hören und reinem Lesen. Die Stelle im Buch bleibt.")
    }
}

/// Text mit Markierung. Mitlesen: Satz hell, Wort kräftig, scrollt mit. Lesen: ruhiger Text, Antippen setzt die Stelle.
struct ReadAlongText: View {
    let follow: Bool
    /// Fundstelle der Suche im Buch: bleibt hinterlegt, bis eine neue aufgeschlagen wird.
    var found: BookFindTarget? = nil
    /// Scrollauftrag aus Inhalt und Suche, auch in der Ansicht „Lesen“.
    var reveal: BookReveal? = nil
    @ObservedObject var playback = LibraryPlayback.shared
    @ObservedObject var look = ReaderAppearance.shared
    /// Für die Schrift „Serifenlos“, die `relativeTo` nicht kennt (ReaderAppearance.font).
    @Environment(\.dynamicTypeSize) private var dynamicType
    /// Live-Übersetzung: Original eines Absatzes auf langes Drücken (Spez §6).
    @State private var original: OriginalParagraph?

    /// Text eines Absatzes; die gelesene Stelle trägt `ReadingSpotAttribute`, damit `FollowText` ihre Zeile im
    /// Textlayout messen kann (lva#799). Ohne Stelle der unveränderte Text.
    private func spotted(_ s: AttributedString, spot: NSRange?, in string: String) -> Text {
        guard let spot, let range = Range(spot, in: string), let a = AttributedString.Index(range.lowerBound, within: s),
              let b = AttributedString.Index(range.upperBound, within: s), a < b else { return Text(s) }
        let before = Text(AttributedString(s[s.startIndex..<a]))
        let here = Text(AttributedString(s[a..<b])).customAttribute(ReadingSpotAttribute())
        let after = Text(AttributedString(s[b..<s.endIndex]))
        return Text("\(before)\(here)\(after)")
    }

    /// Gelesene Stelle im angezeigten Text: Wort, sonst Satz; bei Live-Übersetzung der übersetzte Satz.
    private func spotRange(_ p: TextParagraph, paragraph: Int, live: LiveParagraph?, mark: ReadingMark?) -> NSRange? {
        guard follow, let mark, mark.paragraph == paragraph else { return nil }
        if let live {
            guard let r = mark.sentence, let i = playback.sentences(inParagraph: paragraph).firstIndex(of: r) else { return nil }
            return live.range(forSentence: i)
        }
        return mark.word ?? mark.sentence
    }

    var body: some View {
        let mark = playback.readingMark
        // Im Hörbuch ist paragraphIndex der (alte) Cursor der Stimme: ohne Markierung nichts hervorheben.
        let current = mark?.paragraph ?? (playback.source == .voice ? playback.paragraphIndex : -1)
        VStack(spacing: 0) {
            FollowText(paragraphs: playback.paragraphs, current: current, follow: follow, reveal: reveal) { i, p in
                let here = i == current ? mark : nil
                let live = playback.liveParagraph(i)
                let raw = live?.text ?? p.text
                let rawStyled = live.map { styledLive($0, paragraph: i, mark: here) } ?? styled(p, mark: here, found: found?.paragraph == i ? found?.range : nil)
                let rawSpot = spotRange(p, paragraph: i, live: live, mark: here)
                // Sprecher-Skript (lva#954): Marker und Regie-Tags ausblenden, Positionen bleiben im Rohtext.
                let script = live != nil ? playback.scriptDisplay(live: raw, inParagraph: i) : playback.scriptDisplay(inParagraph: i)
                let shown = script.flatMap { displayed(rawStyled, raw: raw, $0) }
                VStack(alignment: .leading, spacing: 0) {
                    if let script, shown != nil, let name = headerName(script, paragraph: i) {
                        SpeakerHeader(name: name, known: script.leadKnown, color: speakerColor(name, known: script.leadKnown), look: look)
                    }
                    spotted(shown ?? rawStyled,
                            spot: shown == nil ? rawSpot : rawSpot.flatMap { script?.map($0) },
                            in: shown == nil ? raw : (script?.text ?? raw))
                        .font(look.font(heading: p.heading, dynamicType: dynamicType))
                        .foregroundStyle(follow && i != current ? look.muted : look.text)
                        .lineSpacing(look.lineSpacing).fixedSize(horizontal: false, vertical: true)
                        .padding(10).frame(maxWidth: .infinity, alignment: .leading)
                        // Lage der gelesenen Zeile aus dem echten Textlayout, nur im aktuellen Absatz.
                        .overlayPreferenceValue(Text.LayoutKey.self) { layouts in
                            if i == current {
                                GeometryReader { geo in
                                    Color.clear.preference(key: ReadingSpotKey.self,
                                                           value: ReadingSpotKey.measure(layouts, in: geo, paragraph: i))
                                }
                            }
                        }
                        .overlay(alignment: .leading) {
                            // Farbbalken je Sprecher wie am Desktop; nur in Sprecher-Skripten.
                            if shown != nil, let name = script?.leadName {
                                RoundedRectangle(cornerRadius: 1.5).fill(speakerColor(name, known: script?.leadKnown ?? false))
                                    .frame(width: 3).padding(.vertical, 10)
                                    .accessibilityHidden(true)
                            }
                        }
                        .background(paragraphTint(i: i, current: current, mark: mark), in: RoundedRectangle(cornerRadius: 10))
                        .contentShape(Rectangle())
                        .onTapGesture { playback.jump(toParagraph: i) }
                        .onLongPressGesture { if live != nil { original = OriginalParagraph(id: i, text: p.text) } }
                        .accessibilityAction(named: "Original anzeigen") { if live != nil { original = OriginalParagraph(id: i, text: p.text) } }
                        .modifier(ScriptAccessibility(text: shown == nil ? nil : script?.accessibilityText))
                        .accessibilityAddTraits(i == current ? [.isButton, .isSelected] : .isButton)
                        .accessibilityHint(follow ? "Springt zu diesem Absatz" : "Setzt die Stelle auf diesen Absatz")
                }
            }
            .frame(minHeight: 200)  // Textfläche selbst, ohne Hinweiszeile
            .sheet(item: $original) { item in
                NavigationStack {
                    ScrollView { Text(item.text).font(look.font(heading: false, dynamicType: dynamicType)).padding() }
                        .navigationTitle("Original").navigationBarTitleDisplayMode(.inline)
                }
                .presentationDetents([.medium, .large])
            }
            // Hinweis einzeilig und begrenzt: bei AX5 nahm er sonst drei Zeilen vom Lesefenster.
            Text(hint(mark)).font(.caption).foregroundStyle(look.muted)
                .lineLimit(1).minimumScaleFactor(0.7).dynamicTypeSize(...BookPlayerScreen.controlsCap)
                .padding(.horizontal, 12).padding(.vertical, 4)
        }
    }

    /// Angezeigter Absatz eines Sprecher-Skripts: Abschnitte aus dem fertig markierten Rohtext, Marker und Tags
    /// entfallen, ein Sprecherwechsel im Absatz erscheint als farbiger Name. `nil` → Rohtext zeigen.
    private func displayed(_ s: AttributedString, raw: String, _ d: SpeakerScriptDisplay) -> AttributedString? {
        guard !d.isIdentity else { return s }
        var out = AttributedString()
        var cursor = s.startIndex
        for edit in d.edits {
            guard let r = Range(edit.raw, in: raw), let a = AttributedString.Index(r.lowerBound, within: s),
                  let b = AttributedString.Index(r.upperBound, within: s), cursor <= a, a <= b else { return nil }
            out += AttributedString(s[cursor..<a])
            if let label = edit.label {
                var name = AttributedString(edit.replacement)
                name[AttributeScopes.SwiftUIAttributes.FontAttribute.self] = .footnote.weight(.semibold)
                name[AttributeScopes.SwiftUIAttributes.ForegroundColorAttribute.self] = speakerColor(label, known: edit.known)
                out += name
            }
            cursor = b
        }
        out += AttributedString(s[cursor..<s.endIndex])
        return out
    }

    /// Kopfzeile nur, wenn der Sprecher am Absatzanfang ein anderer ist als am Ende des vorigen Absatzes.
    private func headerName(_ d: SpeakerScriptDisplay, paragraph i: Int) -> String? {
        guard let name = d.leadName else { return nil }
        let previous = i > 0 ? playback.scriptDisplay(inParagraph: i - 1)?.lastName : nil
        return previous.map { SpeakerScript.foldSpeakerName($0) } == SpeakerScript.foldSpeakerName(name) ? nil : name
    }

    /// Feste Farbe je Sprechername (gleicher Name, gleiche Farbe); unbekannte Sprecher gedämpft.
    private func speakerColor(_ name: String, known: Bool) -> Color {
        guard known else { return look.muted }
        let palette: [Color] = [.teal, .orange, .purple, .pink, .indigo, .green, .blue, .mint]
        var hash: UInt32 = 0
        for scalar in SpeakerScript.foldSpeakerName(name).unicodeScalars { hash = hash &* 31 &+ scalar.value }
        return palette[Int(hash % UInt32(palette.count))]
    }

    /// Satz und Wort nur als Hintergrund: Schriftschnitt bleibt, der Umbruch springt nicht.
    private func styled(_ p: TextParagraph, mark: ReadingMark?, found: NSRange? = nil) -> AttributedString {
        var s = AttributedString(p.text)
        if let found, let range = Range(found, in: p.text), let a = AttributedString.Index(range.lowerBound, within: s),
           let b = AttributedString.Index(range.upperBound, within: s) {
            s[a..<b][AttributeScopes.SwiftUIAttributes.BackgroundColorAttribute.self] = VoicePalette.brand.opacity(0.35)
            s[a..<b][AttributeScopes.SwiftUIAttributes.UnderlineStyleAttribute.self] = .single
        }
        guard follow, let mark, mark.precise else { return s }
        if let r = mark.sentence, let range = Range(r, in: p.text), let a = AttributedString.Index(range.lowerBound, within: s),
           let b = AttributedString.Index(range.upperBound, within: s) {
            s[a..<b][AttributeScopes.SwiftUIAttributes.BackgroundColorAttribute.self] = look.sentenceBackground
        }
        if let r = mark.word, let range = Range(r, in: p.text), let a = AttributedString.Index(range.lowerBound, within: s),
           let b = AttributedString.Index(range.upperBound, within: s) {
            s[a..<b][AttributeScopes.SwiftUIAttributes.BackgroundColorAttribute.self] = look.wordBackground
            s[a..<b][AttributeScopes.SwiftUIAttributes.ForegroundColorAttribute.self] = look.wordText
            // Nicht nur Farbe: In hellen Themen liegen Wort- und Satzfläche in der Helligkeit nah beieinander.
            s[a..<b][AttributeScopes.SwiftUIAttributes.UnderlineStyleAttribute.self] = .single
        }
        return s
    }

    /// Live-Absatz: übersetzte Sätze normal, noch ausstehende im Original gedämpft; Markierung je Satz (ohne Wort).
    private func styledLive(_ live: LiveParagraph, paragraph: Int, mark: ReadingMark?) -> AttributedString {
        var s = AttributedString(live.text)
        func span(_ r: NSRange) -> Range<AttributedString.Index>? {
            guard let range = Range(r, in: live.text), let a = AttributedString.Index(range.lowerBound, within: s),
                  let b = AttributedString.Index(range.upperBound, within: s) else { return nil }
            return a..<b
        }
        for i in live.pending { if let r = live.range(forSentence: i), let x = span(r) { s[x][AttributeScopes.SwiftUIAttributes.ForegroundColorAttribute.self] = look.muted } }
        if follow, let r = mark?.sentence, let i = playback.sentences(inParagraph: paragraph).firstIndex(of: r),
           let d = live.range(forSentence: i), let x = span(d) {
            s[x][AttributeScopes.SwiftUIAttributes.BackgroundColorAttribute.self] = look.sentenceBackground
        }
        return s
    }

    private func paragraphTint(i: Int, current: Int, mark: ReadingMark?) -> Color {
        guard i == current else { return .clear }
        if !follow { return look.sentenceBackground.opacity(0.35) }  // Leseposition, dezent
        return mark?.precise == false ? look.sentenceBackground : .clear
    }

    private func hint(_ mark: ReadingMark?) -> String {
        if !follow { return "Absatz antippen setzt die Stelle, ▶ hört ab dort weiter" }
        if mark?.precise == false { return "Ohne Zeitachse vom PC: Absatz nur geschätzt" }
        return playback.source == .audiobook ? "Absatz antippen springt im Hörbuch dorthin" : "Absatz antippen liest ab dort vor"
    }
}

/// VoiceOver liest in Sprecher-Skripten „Sprecher Anna:“ statt des sichtbaren Namens mit Trenner (lva#966).
private struct ScriptAccessibility: ViewModifier {
    let text: String?
    func body(content: Content) -> some View {
        if let text { content.accessibilityLabel(Text(text)) } else { content }
    }
}

/// Sprecher über einem Absatz eines Sprecher-Skripts (lva#954), wie die Sprecherzeile der Leseansicht am Desktop.
struct SpeakerHeader: View {
    let name: String
    let known: Bool
    let color: Color
    @ObservedObject var look: ReaderAppearance

    var body: some View {
        HStack(spacing: 6) {
            Circle().fill(color).frame(width: 7, height: 7)
            Text(name).font(.footnote.weight(.semibold)).foregroundStyle(color).lineLimit(1)
            if !known {
                Text("liest mit der Buchstimme").font(.caption2).foregroundStyle(look.muted).lineLimit(1)
            }
        }
        .dynamicTypeSize(...DynamicTypeSize.accessibility2)
        .padding(.horizontal, 10).padding(.top, 8)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(known ? "Sprecher: \(name)" : "Sprecher: \(name), ohne eigene Stimme, liest mit der Buchstimme")
    }
}

/// Leiste der Ansicht „Lesen“: Fortschritt und ein Knopf, der an der Lesestelle weiterhört.
struct ReadingBar: View {
    @ObservedObject var playback = LibraryPlayback.shared
    var body: some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text(progressLine).font(.subheadline.weight(.semibold)).lineLimit(1).minimumScaleFactor(0.7)
                Text(playback.source == .audiobook ? "Hörbuch pausiert" : "Vorlesen pausiert")
                    .font(.caption).foregroundStyle(VoicePalette.text).lineLimit(1).minimumScaleFactor(0.7)
            }
            Spacer(minLength: 0)
            // Auch beim reinen Lesen erreichbar: Sprachfassung wechseln oder live übersetzen (lva#787).
            if SourceMenu.languagesOffered { LanguageButton() }
            Button {
                withAnimation(.easeInOut(duration: 0.2)) { playback.show(.readListen) }
                if !playback.busy { playback.play() }
            } label: {
                Label("Ab hier hören", systemImage: "play.fill").font(.headline).lineLimit(1).fixedSize()
                    .padding(.horizontal, 16).frame(minHeight: 44)
                    .foregroundStyle(VoicePalette.brand).background(VoicePalette.ink, in: Capsule())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("listenFromHere")
        }
    }

    private var progressLine: String {
        if playback.source == .audiobook {
            let total = playback.totalMs
            let fraction = total > 0 ? min(1, playback.positionMs / total) : 0
            return AudiobookFormat.pageLine(playback.book, playback: playback) ?? "Buch \(LibraryFormat.percent(fraction))"
        }
        let rec = playback.book.map { PhoneLibrary.shared.record(PhoneLibrary.shared.textKey($0)) } ?? nil
        return "\(LibraryFormat.percent(LibraryProgress.fraction(rec))) gelesen"
    }
}

/// Bedienleiste für die Vorlesestimme: Fortschritt, Satzschritte, Tempo, Stimme, Quelle, Schlaftimer.
struct VoiceControls: View {
    @ObservedObject var playback = LibraryPlayback.shared
    @State private var voices = false

    var body: some View {
        VStack(spacing: 8) {
            LiveStatusLine()
            HStack {
                let rec = playback.book.map { PhoneLibrary.shared.record(PhoneLibrary.shared.textKey($0)) } ?? nil
                Text("Text: \(LibraryFormat.percent(LibraryProgress.fraction(rec))) gelesen")
                Spacer()
                Text("Stimme: \(playback.voiceName)").lineLimit(1)
            }.font(.caption).foregroundStyle(VoicePalette.secondaryText)
            HStack {
                ControlButton(title: "Absatz zurück", systemImage: "backward.end.fill", caption: "Absatz") { playback.step(paragraphs: -1) }
                Spacer(); ControlButton(title: "Satz zurück", systemImage: "backward.fill", caption: "Satz") { playback.step(sentences: -1) }
                Spacer(); PlayButton()
                Spacer(); ControlButton(title: "Satz vor", systemImage: "forward.fill", caption: "Satz") { playback.step(sentences: 1) }
                Spacer(); ControlButton(title: "Absatz vor", systemImage: "forward.end.fill", caption: "Absatz") { playback.step(paragraphs: 1) }
            }
            HStack {
                RateMenu()
                Spacer(); ControlButton(title: "Stimme", systemImage: "person.wave.2") { voices = true }
                // Ein Zugang (lva#787, Codex-Review): das Blatt „Sprache“ enthält auch die Quelle.
                if SourceMenu.languagesOffered { Spacer(); LanguageButton() }
                else if SourceMenu.offered { Spacer(); SourceMenu() }
                Spacer(); SleepMenu()
            }
        }
        .sheet(isPresented: $voices) { VoiceList() }
    }
}

/// Quelle wählen: Hörbuch (Sprecher) oder Vorlesestimme, jeweils an derselben Stelle.
struct SourceMenu: View {
    @ObservedObject var playback = LibraryPlayback.shared
    @State private var shown = false
    @State private var loading = false

    /// Hörbuch und Vorlesestimme zur Wahl: nur wenn das Buch Text hat und ein Hörbuch existiert (iPhone oder Konto).
    @MainActor static var sourcesOffered: Bool {
        let playback = LibraryPlayback.shared, library = PhoneLibrary.shared
        guard let book = playback.book else { return false }
        return library.hasText(book) && (library.hasAudio(book) || library.audioInAccount(book))
    }

    /// Hat das offene Buch mehrere Sprachfassungen oder ist live übersetzbar (lva#358)?
    @MainActor static var languagesOffered: Bool {
        let playback = LibraryPlayback.shared
        guard let book = playback.book, let raw = PhoneLibrary.shared.rawBook(book.id) else { return false }
        return BookEditions(book: raw).hasLanguages || LiveLanguageModel.offered
    }

    @MainActor static var offered: Bool { sourcesOffered }

    var body: some View {
        Button { shown = true } label: {
            // Gleiches Symbol und gleiche Beschriftung in beiden Quellen; die laufende nennt das Blatt (Haken) und VoiceOver.
            VStack(spacing: 2) {
                Image(systemName: "arrow.left.arrow.right").font(.title2)
                Text("Quelle").font(.caption2).lineLimit(1).minimumScaleFactor(0.7)
            }
            .foregroundStyle(VoicePalette.text)  // nicht die App-Tönung: Gelb auf hellem Grund ist zu schwach
            .frame(minWidth: 56, minHeight: 44).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Quelle")
        .accessibilityValue(playback.source?.title ?? "")
        .accessibilityHint("Hörbuch oder Vorlesestimme, die Stelle im Buch bleibt")
        .sheet(isPresented: $shown) {
            NavigationStack {
                List {
                    sourceRow(.audiobook)
                    sourceRow(.voice)
                    if loading { ProgressView("Hörbuch wird geladen …") }
                }
                .navigationTitle("Quelle").navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Fertig") { shown = false }
                    }
                }
            }
        }
    }

    private func sourceRow(_ source: PlayerSource) -> some View {
        Button { chooseSource(source) } label: {
            HStack {
                Text(source.title)
                Spacer()
                if playback.source == source {
                    Image(systemName: "checkmark").accessibilityHidden(true)
                }
            }.frame(minHeight: 44)
        }
        .disabled(loading)
        .accessibilityAddTraits(playback.source == source ? .isSelected : [])
    }

    private func chooseSource(_ source: PlayerSource) {
        guard let book = playback.book else { return }
        if source == .audiobook, !PhoneLibrary.shared.hasAudio(book) {
            loading = true
            Task {
                let loaded = await LibrarySync.shared.downloadAudio(book)
                loading = false
                guard loaded, shown, playback.book?.id == book.id,
                      playback.book?.editionId == book.editionId,
                      let fresh = PhoneLibrary.shared.rawBook(book.id) else { return }
                // Den geladenen Stand übernehmen; die offene Sprachfassung bleibt dabei erhalten.
                playback.open(fresh, prefer: source)
                if playback.source == source { shown = false }
            }
        } else {
            playback.switchSource(to: source)
            if playback.source == source { shown = false }
        }
    }
}

/// Original eines live übersetzten Absatzes für das Blatt „Original“.
struct OriginalParagraph: Identifiable { let id: Int; let text: String }

/// Bildschirm bleibt an (lva#799, Patrick 24.11.2026): Knopf neben der Lupe verhindert das Abdunkeln
/// und Sperren, solange der Player offen ist. Der Knopf schaltet nur die gespeicherte Wahl; die Sperre
/// selbst hält `BookPlayerScreen` über `IdleTimerGuard.app`.
struct KeepAwakeButton: View {
    static let storageKey = "lva.player.keepAwake"
    @AppStorage(KeepAwakeButton.storageKey) private var keepAwake = false

    var body: some View {
        Button { keepAwake.toggle() } label: {
            Image(systemName: keepAwake ? "sun.max.fill" : "sun.max")
                .font(.title3)
                .foregroundStyle(keepAwake ? VoicePalette.accent : Color.primary)
                .frame(width: 44, height: 44)
        }
        .accessibilityLabel("Bildschirm anlassen")
        .accessibilityValue(keepAwake ? "Ein" : "Aus")
        .accessibilityHint("Verhindert, dass das Display beim Lesen und Hören abdunkelt")
        .accessibilityAddTraits(keepAwake ? .isSelected : [])
        .accessibilityIdentifier("keepAwake")
        .accessibilityShowsLargeContentViewer { Label("Bildschirm anlassen", systemImage: "sun.max") }
    }
}

extension IdleTimerGuard {
    /// Einziger Zugang der App zum System-Schalter (Player, Live-Aufnahme).
    static let app = IdleTimerGuard { UIApplication.shared.isIdleTimerDisabled = $0 }
}
