import SwiftUI
import AVFoundation
import UniformTypeIdentifiers

// Bibliothek auf dem iPhone (Epic #210), nach der abgenommenen Vorschau
// `apps/local-voice/docs/vorschau/ios-bibliothek/`.

enum LibraryFormat {
    static func clock(_ ms: Double) -> String {
        let s = max(0, Int((ms / 1000).rounded(.down)))
        let h = s / 3600, m = (s % 3600) / 60, x = s % 60
        return h > 0 ? String(format: "%d:%02d:%02d", h, m, x) : String(format: "%d:%02d", m, x)
    }
    static func remaining(_ ms: Double) -> String {
        let minutes = max(0, Int((ms / 60_000).rounded()))
        return minutes >= 60 ? "\(minutes / 60) Std. \(minutes % 60) Min." : "\(minutes) Min."
    }
    /// Mit geschütztem Leerzeichen, damit „26 %“ nie umbricht.
    static func percent(_ f: Double) -> String { "\(Int((f * 100).rounded()))\u{00A0}%" }
    static func when(_ ms: Double) -> String {
        guard ms > 0 else { return "" }
        let f = RelativeDateTimeFormatter(); f.locale = Locale(identifier: "de_DE"); f.unitsStyle = .full
        return f.localizedString(for: Date(timeIntervalSince1970: ms / 1000), relativeTo: Date())
    }
}

/// Cover einer Regalkachel: Das kleine Bild wird abseits des Hauptthreads dekodiert (Scrollen ruckelte beim ersten
/// Erscheinen jeder Kachel). Bis es da ist, steht der erzeugte Titel-Umschlag.
struct ShelfCover: View {
    let book: LibraryBook
    /// `coverRevision` vom Elternteil, der die Bibliothek beobachtet: neues Cover → neu laden.
    let revision: Int
    var titleTopInset: CGFloat = 0
    @State private var loaded: (key: String, image: UIImage?)?

    var body: some View {
        let library = PhoneLibrary.shared
        let key = "\(book.id)#\(revision)"
        let cached = library.cachedCoverThumbnail(book)
        let image: UIImage? = cached ?? (loaded?.key == key ? loaded?.image : nil)
        LibraryCover(title: book.title, image: image, titleTopInset: titleTopInset)
            .task(id: key) {
                guard cached == nil else { return }
                let thumb = await library.loadCoverThumbnail(book)
                loaded = (key, thumb)
            }
    }
}

/// Erzeugtes Cover aus Titel (wie am Desktop ohne Netz).
struct LibraryCover: View {
    let title: String
    var compact = false
    /// Echtes Cover (aus der Hörbuchdatei, EPUB oder vom Desktop); sonst erzeugt.
    var image: UIImage? = nil
    /// Abstand des Titels oben, wenn dort etwas aufliegt (Stern im Regal).
    var titleTopInset: CGFloat = 0
    private static let colors: [(Color, Color)] = [
        (Color(red: 0.18, green: 0.29, blue: 0.24), Color(red: 0.95, green: 0.91, blue: 0.82)),
        (Color(red: 0.54, green: 0.23, blue: 0.18), Color(red: 0.98, green: 0.91, blue: 0.86)),
        (Color(red: 0.13, green: 0.23, blue: 0.36), Color(red: 0.87, green: 0.91, blue: 0.96)),
        (Color(red: 0.79, green: 0.64, blue: 0.15), Color(red: 0.16, green: 0.13, blue: 0.03)),
        (Color(red: 0.36, green: 0.27, blue: 0.47), Color(red: 0.94, green: 0.91, blue: 0.97)),
    ]
    var body: some View {
        if let image { photo(image) } else { generated }
    }

    /// Quadratische Hörbuch-Cover passen ohne Beschnitt in jede Form:
    /// unscharfer Hintergrund aus demselben Bild, darüber das ganze Cover.
    private func photo(_ image: UIImage) -> some View {
        Image(uiImage: image).resizable().scaledToFit()
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background { if !compact { Image(uiImage: image).resizable().scaledToFill().blur(radius: 14).opacity(0.85) } }
            .background(Color.black)
        .clipShape(RoundedRectangle(cornerRadius: compact ? 4 : 6))
        .accessibilityHidden(true)
    }

    @ViewBuilder private var generated: some View {
        let pick = Self.colors[abs(title.unicodeScalars.reduce(0) { ($0 &* 31) &+ Int($1.value) }) % Self.colors.count]
        RoundedRectangle(cornerRadius: compact ? 4 : 6).fill(pick.0)
            .overlay(alignment: .topLeading) {
                if !compact {
                    Text(title).font(.system(.footnote, design: .serif).weight(.bold)).foregroundStyle(pick.1)
                        .lineLimit(5).minimumScaleFactor(0.6).padding(8).padding(.top, titleTopInset)
                }
            }
            .clipped()
            .accessibilityHidden(true)
    }
}

enum ShelfFilter: String, CaseIterable, Identifiable {
    case all = "Alle", favorites = "Favoriten", inProgress = "In Arbeit", audio = "Hörbuch", finished = "Fertig"
    var id: String { rawValue }
}

struct LibraryTab: View {
    @ObservedObject var library = PhoneLibrary.shared
    @ObservedObject var playback = LibraryPlayback.shared
    @Environment(\.scenePhase) private var scenePhase

    var body: some View {
        NavigationStack { LibraryShelf() }
            .onAppear { playback.warmUp() }
            .onChange(of: scenePhase) { _, phase in
                if phase == .active { VoiceCatalog.shared.refresh() }
            }
            .overlay(alignment: .top) { VoiceNoticeBar() }
            .safeAreaInset(edge: .bottom, spacing: 0) {
                VStack(spacing: 0) {
                    if !playback.presented { LanguageNoticeBar() }
                    if playback.book != nil && !playback.presented { LibraryMiniPlayer().padding(.horizontal, 8).padding(.bottom, 6) }
                }
                .animation(.easeInOut(duration: 0.2), value: playback.languageNotice?.id)
            }
            // Der Vollbild-Player hängt an der Tab-Leiste (VoiceApp): Seiten im Reiter „Vorlesen“ nutzen ihn auch.
            #if DEBUG
            .task {
                // Diagnose-Startargumente für Simulator-Bilder, kein Produktpfad.
                let args = ProcessInfo.processInfo.arguments
                // Der Schlüsselbund des Simulators überlebt „Deinstallieren“: ein altes Test-Konto vorher abmelden.
                if args.contains("--logout-first"), LibrarySync.shared.account != nil { await LibrarySync.shared.logout() }
                if let i = args.firstIndex(of: "--pair-url"), i + 1 < args.count, let url = URL(string: args[i + 1]) { PairingFlow.shared.open(url) }
                if args.contains("--library-mini"), let book = library.books.first {
                    playback.open(book, autoplay: true); playback.presented = false
                }
                if args.contains("--phonon-probe") {
                    // Geräteprobe ohne Bedienung: Ergebnis landet in Documents/phonon-probe.txt.
                    let out = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0].appendingPathComponent("phonon-probe.txt")
                    await PhononEngine.shared.refresh()
                    var log = "Stimmen: \(PhononEngine.shared.voices.mapValues(\.count))\n"
                    for (language, sentence) in [("de", "Guten Tag. Das ist Phonon auf dem iPhone."), ("en", "Hello. This is Phonon on the iPhone.")] {
                        guard let voice = PhononEngine.shared.voices[language]?.first else { continue }
                        let start = Date()
                        do {
                            try await PhononEngine.shared.speak(sentence, voice: "\(language):\(voice)")
                            log += "\(language) \(voice): \(Date().timeIntervalSince(start)) s\n"
                        } catch { log += "\(language) FEHLER \(error)\n" }
                    }
                    try? log.write(to: out, atomically: true, encoding: .utf8)
                }
                if let i = args.firstIndex(of: "--sync-test"), i + 1 < args.count, LibrarySync.shared.account == nil {
                    await LibrarySync.shared.login(email: "test@example.com", password: "geheim", url: args[i + 1], deviceName: "Simulator")
                }
                if args.contains("--sync-test") { await LibrarySync.shared.run() }
                if args.contains("--ablage-test") { await AblageSync.shared.debugLauf(arguments: args) }
                guard var book = library.books.first else { return }
                if args.contains("--library-listen") {
                    if !library.hasAudio(book) {
                        guard await LibrarySync.shared.downloadAudio(book), let fresh = library.books.first(where: { $0.id == book.id }) else { return }
                        book = fresh
                    }
                    playback.open(book, autoplay: true)
                    if playback.source != .audiobook { playback.switchSource(to: .audiobook) }
                }
                if args.contains("--library-read") {
                    playback.open(book, autoplay: true)
                    if playback.source != .voice { playback.switchSource(to: .voice) }
                    playback.show(.readListen)
                }
                // Ansicht für Simulator-Bilder erzwingen: --player-surface listen|readListen|read (nach --library-read/-listen).
                if let i = args.firstIndex(of: "--player-surface"), i + 1 < args.count, let surface = PlayerSurface(rawValue: args[i + 1]) {
                    playback.show(surface)
                }
            }
            #endif
            .alert("Bibliothek", isPresented: Binding(get: { playback.error != nil }, set: { if !$0 { playback.error = nil } })) {
                Button("OK", role: .cancel) {}
            } message: { Text(playback.error ?? "") }
    }
}

struct LibraryShelf: View {
    @ObservedObject var library = PhoneLibrary.shared
    @ObservedObject var playback = LibraryPlayback.shared
    @State private var query = ""
    @State private var filter = ShelfFilter.all
    /// Sortierung, gerätelokal gemerkt; gleiche Werte wie am Desktop (dort `lva.ui.library.sort`, lva#474).
    @AppStorage("library.sort") private var sortRaw = LibrarySort.recent.rawValue
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var importing = false
    @State private var showSync = false
    /// Ablage als Seite über diesem Reiter (I11, lva#1171).
    @State private var showAblage = false
    /// Text einfügen, aus Fotos oder per Scan lesen (TextIntakeViews.swift).
    @State private var pickingPhotos = false
    @State private var scanning = false
    @ObservedObject var intake = TextIntakeModel.shared
    @ObservedObject var sync = LibrarySync.shared

    // Fortschritt des Buchs = Fortschritt der zuletzt aktiven Sprachfassung (lva#344).
    // Schlüssel aus `shelfEntry`: einmal je Stand der Bücherliste statt je Buch, Zeichnen und Sortiervergleich.
    private func textFraction(_ b: LibraryBook) -> Double { LibraryProgress.fraction(library.record(library.shelfEntry(b).textKey)) }
    private func audioFraction(_ b: LibraryBook) -> Double { LibraryProgress.fraction(library.record(library.shelfEntry(b).audioKey)) }

    /// Jüngster Fortschrittsstempel der aktiven Fassung (Text oder Hörbuch) für „Zuletzt gehört“.
    private func lastUsed(_ b: LibraryBook) -> Double {
        let e = library.shelfEntry(b)
        return max(library.record(e.textKey)?.updated ?? 0, library.record(e.audioKey)?.updated ?? 0)
    }

    private var visible: [LibraryBook] {
        let q = query.trimmingCharacters(in: .whitespaces)
        let sort = LibrarySort.stored(sortRaw)
        return LibraryText.sorted(library.books.filter { b in
            let matches = q.isEmpty || b.title.localizedCaseInsensitiveContains(q) || b.authors.contains { $0.localizedCaseInsensitiveContains(q) }
            let done = b.finished || max(textFraction(b), audioFraction(b)) >= 1
            switch filter {
            case .all: return matches
            case .favorites: return matches && b.favorite
            case .inProgress: return matches && !done && max(textFraction(b), audioFraction(b)) > 0
            case .audio: return matches && b.audio != nil
            case .finished: return matches && done
            }
        }, by: sort, lastUsed: lastUsed)
    }

    /// In sehr großer Schrift steht das Cover über dem Text.
    private var resumeLayout: AnyLayout {
        typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 10)) : AnyLayout(HStackLayout(alignment: .top, spacing: 14))
    }

    /// Angaben der Karte „Weiterhören/Weiterlesen“: Stand, Rest und Umfang.
    private func resumeFacts(_ book: LibraryBook, _ rec: ProgressRecord, isAudio: Bool) -> [String] {
        // Stelle und Rest aus demselben Wert: Gehörte Bereiche können weiter reichen als die aktuelle Stelle.
        let left = max(0, rec.length - rec.offset), percent = LibraryFormat.percent(rec.length > 0 ? min(1, rec.offset / rec.length) : 0)
        let load = library.shelfFiles(book).audio ? "geladen" : "im Konto"
        guard isAudio else {
            var facts = ["Text · \(percent)", "Vorlesen: noch ca. \(LibraryFormat.remaining(LibraryText.listenMilliseconds(chars: left))) bei Normaltempo"]
            if book.audio != nil {
                let heard = LibraryFormat.percent(LibraryProgress.fraction(library.record(library.audioKey(book))))
                facts.append("Hörbuch · \(heard) · \(load)")
            }
            return facts
        }
        var facts = ["Hörbuch · \(percent) · noch \(LibraryFormat.remaining(left))"]
        if let chapters = library.cachedAudiobookInfo(book)?.chapters, chapters.count > 1 {
            facts.append("Kapitel \(AudiobookChapters.index(at: rec.offset, in: chapters) + 1) von \(chapters.count) · Gesamt \(LibraryFormat.remaining(rec.length))")
        }
        facts.append(load.prefix(1).uppercased() + load.dropFirst())
        return facts
    }

    /// Zuletzt gehörtes oder gelesenes, noch nicht fertiges Buch.
    private var resume: (LibraryBook, ProgressRecord, Bool)? {
        var best: (LibraryBook, ProgressRecord, Bool)?
        for raw in library.books where !raw.finished {
            let e = library.shelfEntry(raw), b = e.view
            for (key, isAudio) in [(e.audioKey, true), (e.textKey, false)] {
                guard let r = library.record(key), r.offset > 0, r.finished != true else { continue }
                if best == nil || r.updated > best!.1.updated { best = (b, r, isAudio) }
            }
        }
        return best
    }

    private var syncIcon: String {
        sync.account == nil ? "icloud.slash" : (sync.error != nil ? "exclamationmark.icloud" : "checkmark.icloud")
    }

    var body: some View {
        let shown = visible  // einmal je Durchlauf, das Regal zeichnet beim Hören laufend neu
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(ShelfFilter.allCases) { f in
                            Button(f.rawValue) { filter = f }
                                .font(.subheadline.weight(filter == f ? .semibold : .regular))
                                .padding(.horizontal, 14).frame(minHeight: 44)
                                .foregroundStyle(filter == f ? Color.white : VoicePalette.text)
                                .background(filter == f ? VoicePalette.ink : VoicePalette.border.opacity(0.6), in: Capsule())
                                .accessibilityAddTraits(filter == f ? .isSelected : [])
                        }
                    }
                }

                // Ein Sync-Fehler bleibt sichtbar, auch ohne Wolke in der Leiste.
                if sync.account != nil, sync.error != nil {
                    Button { showSync = true } label: {
                        Label("Sync-Fehler · Details", systemImage: "exclamationmark.icloud")
                            .font(.subheadline).frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                    }
                    .buttonStyle(.plain).foregroundStyle(VoicePalette.danger)
                    .accessibilityIdentifier("librarySyncError")
                }
                if let (book, rec, isAudio) = resume, query.isEmpty, filter == .all {
                    let facts = resumeFacts(book, rec, isAudio: isAudio)
                    Text(isAudio ? "WEITERHÖREN" : "WEITERLESEN").font(.caption.weight(.semibold)).tracking(0.6).foregroundStyle(VoicePalette.secondaryText)
                    NavigationLink { LibraryBookDetail(bookId: book.id) } label: {
                        resumeLayout {
                            ShelfCover(book: book, revision: library.coverRevision).frame(width: 64, height: 96)
                            VStack(alignment: .leading, spacing: 3) {
                                Text(book.title).font(.headline).fixedSize(horizontal: false, vertical: true)
                                if !book.authors.isEmpty { Text(book.authors.joined(separator: ", ")).font(.subheadline).foregroundStyle(VoicePalette.secondaryText).fixedSize(horizontal: false, vertical: true) }
                                ForEach(facts, id: \.self) { fact in
                                    Text(fact).font(.footnote).foregroundStyle(VoicePalette.secondaryText).fixedSize(horizontal: false, vertical: true)
                                }
                                ProgressView(value: LibraryProgress.fraction(rec)).tint(VoicePalette.accent).accessibilityHidden(true)
                            }
                        }
                        .accessibilityElement(children: .ignore)
                        .accessibilityLabel(([book.title] + book.authors + facts).joined(separator: ", "))
                        .voiceCard()
                    }.buttonStyle(.plain)
                }

                HStack(alignment: .center, spacing: 8) {
                    Text("ALLE BÜCHER · \(shown.count)").font(.caption.weight(.semibold)).tracking(0.6).foregroundStyle(VoicePalette.secondaryText)
                    Spacer(minLength: 8)
                    Menu {
                        Picker("Sortieren", selection: $sortRaw) {
                            ForEach(LibrarySort.allCases) { Text($0.label).tag($0.rawValue) }
                        }
                    } label: {
                        Label(LibrarySort.stored(sortRaw).label, systemImage: "arrow.up.arrow.down")
                            .font(.subheadline).frame(minHeight: 44).contentShape(Rectangle())
                    }
                    .accessibilityLabel("Sortieren: \(LibrarySort.stored(sortRaw).label)")
                    .accessibilityIdentifier("librarySort")
                }
                if library.books.isEmpty {
                    ContentUnavailableView {
                        Label("Noch keine Bücher", systemImage: "books.vertical")
                    } description: {
                        Text("Füge EPUB, PDF, TXT oder ein Hörbuch (MP3, M4A, M4B) aus der Dateien-App hinzu. Mehrere Audiodateien zusammen werden ein Hörbuch mit Teilen. Text kannst du auch einfügen oder aus Fotos und Scans lesen lassen.")
                    } actions: {
                        // Eigene Farben wie bei „Vorlesen“: Unter Tint und Schriftfarbe der App war die Beschriftung
                        // unlesbar (hell: dunkel auf dunkel, dunkel: hell auf Gelb; Simulatorbilder zu lva#1201).
                        Button("Buch hinzufügen") { importing = true }
                            .buttonStyle(.borderedProminent).tint(VoicePalette.brand).foregroundStyle(VoicePalette.ink)
                        Button("Text einfügen") { intake.startEmpty() }.buttonStyle(.bordered)
                    }
                }
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 100), spacing: 12, alignment: .top)], alignment: .leading, spacing: 16) {
                    ForEach(shown) { book in
                        NavigationLink { LibraryBookDetail(bookId: book.id) } label: { ShelfItem(book: book) }.buttonStyle(.plain)
                            .overlay(alignment: .topLeading) { FavoriteStar(book: book) }
                            .overlay(alignment: .topTrailing) { ShelfPlayButton(book: book) }
                    }
                }
                if library.importing { ProgressView("Importiere …") }
                if let error = library.error { Text(error).font(.footnote).foregroundStyle(.red) }
                if intake.draft == nil, let error = intake.error { Text(error).font(.footnote).foregroundStyle(VoicePalette.danger) }
            }.padding(16)
        }
        .modifier(MiniPlayerClearance())
        .background(VoicePalette.background)
        .navigationTitle("Bibliothek")
        // Kopfzeile und Suche wie in allen Reitern (Patrick 05.12.2026): großer Titel oben in der Leiste,
        // Suche in Standardplatzierung (rund, erscheint beim Herunterziehen) statt eines eigenen Suchfelds im Inhalt.
        .toolbarTitleDisplayMode(.inlineLarge)
        .searchable(text: $query, prompt: "Titel oder Autor suchen")
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) { AblageButton(shown: $showAblage) }
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    TextIntakeMenuItems(importingFiles: $importing, pickingPhotos: $pickingPhotos, scanning: $scanning)
                } label: {
                    // Bild mit eigenem Rahmen (30 pt + 7 pt Rand der Leiste je Seite = 44 pt Trefferfläche), in allen drei Reitern gleich. Am Mac gemessen (lva#1198, 05.12.2026): Mit einem
                    // Label als Etikett setzt iOS 26 den kleinen Titel nach dem Scrollen mittig und der Knopf misst nur 37×36 pt;
                    // mit diesem Etikett bleibt der Titel links. Die Kopfleiste legt dafür eine namenlose Hülle um das Menü.
                    Image(systemName: "plus").frame(minWidth: 30, minHeight: 44).contentShape(Rectangle())
                }
                .accessibilityLabel("Buch, Hörbuch oder Text hinzufügen")
                .accessibilityIdentifier("libraryAdd")
            }
            // „Konto und Sync“ und Einstellungen im Menü „Mehr“ ganz rechts (Patrick 10.12.2026); das Plus fügt nur hinzu.
            // Nichts links in der Leiste: Ein Symbol dort (früher die Wolke) verdrängt iOS neben dem großen Titel in ein
            // „…“, das auf dem Gerät nichts öffnet (Patrick 05.12.2026).
            ToolbarItem(placement: .topBarTrailing) {
                MoreMenu(identifier: "libraryMore") {
                    Button { showSync = true } label: { Label("Konto und Sync", systemImage: syncIcon) }
                        .accessibilityLabel("Konto und Sync: \(sync.status)")
                        .accessibilityIdentifier("librarySync")
                    Divider()
                }
            }
        }
        .fileImporter(isPresented: $importing, allowedContentTypes: PhoneLibrary.importTypes + [.image], allowsMultipleSelection: true) { result in
            guard case .success(let all) = result else { return }
            // Bilder gehen in die Texterkennung und danach ins Prüfblatt; alles andere wie bisher in die Bibliothek.
            let images = all.filter(TextIntakeModel.isImage), urls = all.filter { !TextIntakeModel.isImage($0) }
            if !images.isEmpty {
                let ticket = intake.ticket()
                Task { await intake.recognize(images.map { .file($0, scoped: true) }, source: "Bilddatei (Texterkennung)", ticket: ticket) }
            }
            if !urls.isEmpty { Task { await library.importFiles(urls); await sync.run(); if await library.fillMissingCovers() { await sync.run() } } }
        }
        .modifier(TextIntakeSources(pickingPhotos: $pickingPhotos, scanning: $scanning))
        .refreshable { await sync.run(); library.reload(); if await library.fillMissingCovers() { await sync.run() } }
        .task { await sync.runIfStale(); if await library.fillMissingCovers() { await sync.run() } }
        .task { await library.prefetchCoverThumbnails(visible.prefix(24)) }
        .sheet(isPresented: $showSync) { LibrarySyncSheet() }
        .navigationDestination(isPresented: $showAblage) { AblageStart() }
    }
}

struct ShelfItem: View {
    let book: LibraryBook
    @ObservedObject var library = PhoneLibrary.shared
    @ObservedObject var downloads = AudioDownloads.shared
    @Environment(\.dynamicTypeSize) private var typeSize
    /// Feste Höhe der Statuszeile (Zeilenhöhe von .caption), damit alle Kacheln gleich hoch sind (lva#421).
    @ScaledMetric(relativeTo: .caption) private var rowHeight: CGFloat = 16
    var body: some View {
        // Sprachfassungen (lva#344): Stand und Hörbuch der zuletzt aktiven Fassung, dazu die Sprachkürzel.
        // Alles aus Zwischenspeichern: Diese Kachel zeichnet beim Hören laufend neu (Time Profiler 27.11.).
        let entry = library.shelfEntry(book)
        let files = library.shelfFiles(entry.view)
        let audio = files.audio
        let isAudio = audio || files.audioInAccount
        let rec = library.record(isAudio ? entry.audioKey : entry.textKey)
        VStack(alignment: .leading, spacing: 5) {
            ShelfCover(book: book, revision: library.coverRevision, titleTopInset: 24).aspectRatio(2/3, contentMode: .fit)
            if downloads.jobs[book.id] != nil {
                ShelfDownloadStatus(book: book)
            } else {
            ProgressView(value: book.finished ? 1 : LibraryProgress.fraction(rec)).tint(VoicePalette.accent)
            // Statuszeile einzeilig (lva#421): Stand links, Sprachkürzel und Download-Symbol rechts.
            // Schrift überall gleich groß; reicht der Platz nicht, wird der Text kürzer, nicht kleiner.
            let stand = rec == nil && isAudio ? "neu" : LibraryFormat.percent(LibraryProgress.fraction(rec))
            if typeSize.isAccessibilitySize {
                VStack(alignment: .leading, spacing: 2) {
                    Text("\(isAudio ? "Hörbuch" : "Text") · \(stand)").font(.caption).foregroundStyle(VoicePalette.secondaryText)
                        .fixedSize(horizontal: false, vertical: true)
                    LanguageBadges(book: book, compact: true, editions: entry.editions)
                    if audio { DownloadedMark() }
                }
            } else {
                HStack(alignment: .center, spacing: 3) {
                    ViewThatFits(in: .horizontal) {
                        Text("\(isAudio ? "Hörbuch" : "Text") · \(stand)")
                        Text("\(Image(systemName: isAudio ? "headphones" : "text.alignleft")) \(stand)")
                        Text(stand)
                    }
                    .font(.caption).foregroundStyle(VoicePalette.secondaryText).lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    // Alle Sprachkürzel, klein und rechtsbündig vor dem Download-Symbol.
                    LanguageBadges(book: book, compact: true, editions: entry.editions).fixedSize()
                    if audio { DownloadedMark().fixedSize() }
                }
                // Feste Höhe: jede Kachel einer Reihe exakt gleich hoch, mit oder ohne Symbol und Kürzel.
                .frame(height: rowHeight)
            }
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(spokenLabel(audio: audio, editions: entry.editions))
        .accessibilityValue(downloads.jobs[book.id] != nil ? ShelfDownloadStatus.line(book, downloads) : "")
    }

    private func spokenLabel(audio: Bool, editions: BookEditions) -> String {
        var parts: [String] = [book.title]
        parts.append(contentsOf: book.authors)
        if let languages = LanguageBadges.spoken(editions) { parts.append(languages) }
        if audio { parts.append("Hörbuch heruntergeladen, offline verfügbar") }
        return parts.joined(separator: ", ")
    }
}

/// Grüner Kreis mit Pfeil nach unten: Das Hörbuch liegt auf dem iPhone. Der Platz bleibt auch ohne Symbol frei.
struct DownloadedMark: View {
    var visible = true
    @ScaledMetric(relativeTo: .caption) private var size: CGFloat = 15

    var body: some View {
        Image(systemName: "arrow.down.circle.fill")
            .resizable().scaledToFit().frame(width: size, height: size)
            .foregroundStyle(VoicePalette.success)
            .opacity(visible ? 1 : 0)
            .accessibilityHidden(true)
    }
}

/// Kurzbuch auf der Buchseite. Es fasst das ganze Buch zusammen, deshalb einmal je Buch ein Hinweis.
struct KurzbuchRow: View {
    let book: LibraryBook
    let ref: KurzbuchRef
    let showLanguage: Bool
    @ObservedObject var library = PhoneLibrary.shared
    @ObservedObject var sync = LibrarySync.shared
    @ObservedObject var playback = LibraryPlayback.shared
    @State private var warning = false

    private var seenKey: String { "kurzbuch.gesehen." + book.id }
    private var title: String { "Kurzbuch" + (showLanguage ? " · \(ref.language ?? "")" : "") }
    private var origin: String {
        var parts: [String] = []
        if let ms = ref.createdMs { parts.append(Date(timeIntervalSince1970: ms / 1000).formatted(date: .numeric, time: .omitted)) }
        if let source = ref.source, !source.isEmpty { parts.append(source) }
        if let model = ref.model, !model.isEmpty { parts.append(model) }
        return parts.joined(separator: " · ")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if library.kurzbuchReady(book, ref) {
                Button {
                    if UserDefaults.standard.bool(forKey: seenKey) { open() } else { warning = true }
                } label: {
                    Label(title, systemImage: "text.book.closed").frame(maxWidth: .infinity, minHeight: 44)
                }.buttonStyle(.bordered)
            } else {
                HStack {
                    Label(sync.running ? "\(title) wird geladen" : "\(title) noch nicht geladen", systemImage: "text.book.closed")
                        .font(.subheadline).foregroundStyle(VoicePalette.secondaryText)
                    Spacer()
                    if sync.running { ProgressView() }
                    else { Button("Erneut laden") { Task { await sync.run() } }.frame(minHeight: 44) }
                }
            }
            if !origin.isEmpty { Text(origin).font(.caption).foregroundStyle(VoicePalette.secondaryText).fixedSize(horizontal: false, vertical: true) }
        }
        .confirmationDialog("Das Kurzbuch fasst das ganze Buch zusammen und kann das Ende verraten.", isPresented: $warning, titleVisibility: .visible) {
            Button("Kurzbuch öffnen") { UserDefaults.standard.set(true, forKey: seenKey); open() }
            Button("Abbrechen", role: .cancel) {}
        }
    }

    private func open() {
        if let entry = library.kurzbuchBook(book, ref) { playback.open(entry) }
    }
}

/// Solange ein Hörbuch lädt, ersetzt das die Fortschrittszeile unter dem Cover.
struct ShelfDownloadStatus: View {
    let book: LibraryBook
    @ObservedObject var downloads = AudioDownloads.shared
    @ObservedObject var sync = LibrarySync.shared  // Netzwechsel ändert die Zeile auch ohne neue Bytes

    var body: some View {
        Text(Self.line(book, downloads))
            .font(.caption).foregroundStyle(VoicePalette.secondaryText)
            .fixedSize(horizontal: false, vertical: true)
    }

    static func line(_ book: LibraryBook, _ downloads: AudioDownloads) -> String {
        let job = downloads.jobs[book.id]
        let total = max(1, job?.totalBytes ?? 1), bytes = downloads.done[book.id] ?? 0
        let percent = LibraryFormat.percent(min(1, Double(bytes) / Double(total)))
        switch job?.phase {
        case .failed: return "Laden fehlgeschlagen"
        case .paused: return "Angehalten · \(percent)"
        default:
            if downloads.waitsForWifi(book.id) { return "Wartet auf WLAN · \(percent)" }
            let rest = downloads.remainingSeconds(book.id).map { " · " + AudioDownload.remainingText($0) } ?? ""
            return "Lädt · \(percent)\(rest)"
        }
    }
}

/// Startet direkt aus dem Regal: Hörbuch, wenn es geladen ist, sonst Vorlesen. Der Mini-Player übernimmt.
struct ShelfPlayButton: View {
    let book: LibraryBook
    @ObservedObject var library = PhoneLibrary.shared

    var body: some View {
        let files = library.shelfFiles(book)
        if files.audio || files.text { ShelfPlayControl(book: book) }
    }
}

/// Eigene Ansicht: Die Position ändert sich beim Hören laufend, das soll keine Dateien prüfen.
private struct ShelfPlayControl: View {
    let book: LibraryBook
    @ObservedObject var playback = LibraryPlayback.shared

    var body: some View {
        let current = playback.book?.id == book.id
        Button {
            if current { playback.toggle() } else { playback.open(book, autoplay: true); playback.presented = false }
        } label: {
            Group {
                if current && playback.preparing { ProgressView().controlSize(.small).tint(.white) }
                else { Image(systemName: current && playback.playing ? "pause.fill" : "play.fill").font(.system(size: 13, weight: .semibold)) }
            }
            .foregroundStyle(Color.white)
            .frame(width: 26, height: 26).background(.black.opacity(0.45), in: Circle())
            .padding(4).frame(width: 44, height: 44, alignment: .topTrailing).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("\(current && playback.busy ? "Pause" : "Abspielen"): \(book.title)")
    }
}

/// Stern am Cover; wie am PC stehen Favoriten oben im Regal. Der Abgleich nimmt die Wahl mit.
struct FavoriteStar: View {
    let book: LibraryBook
    @ObservedObject var library = PhoneLibrary.shared

    var body: some View {
        Button {
            LibrarySync.shared.setFavorite(book, !book.favorite)
            Task { await LibrarySync.shared.run() }
        } label: {
            Image(systemName: book.favorite ? "star.fill" : "star")
                .font(.system(size: 13, weight: .semibold)).foregroundStyle(book.favorite ? Color.yellow : Color.white)
                .frame(width: 26, height: 26).background(.black.opacity(0.45), in: Circle())
                .padding(4).frame(width: 44, height: 44, alignment: .topLeading).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(book.favorite ? "Aus Favoriten entfernen: \(book.title)" : "Zu Favoriten hinzufügen: \(book.title)")
    }
}

struct LibraryBookDetail: View {
    let bookId: String
    @ObservedObject var library = PhoneLibrary.shared
    @ObservedObject var playback = LibraryPlayback.shared
    @Environment(\.dismiss) private var dismiss
    @State private var confirmDelete = false
    @State private var confirmRemoveAudio = false
    /// Warum das Hörbuch (noch) nicht vom iPhone darf.
    @State private var offloadBlocked: AudioOffload.Verdict?
    @State private var removingAudio = false
    @State private var removeBytes: Int64 = 0
    @State private var confirmConvert = false
    @State private var convertFailed = false
    @ObservedObject var sync = LibrarySync.shared
    @ObservedObject var pages = ReadingPagesModel.shared
    @ObservedObject var downloads = AudioDownloads.shared
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        Group {
            if let book = library.books.first(where: { $0.id == bookId }) { content(book) }
            else { ContentUnavailableView("Buch nicht mehr vorhanden", systemImage: "book.closed") }
        }
        .onChange(of: library.books.contains(where: { $0.id == bookId })) { _, exists in
            if !exists { dismiss() }
        }
    }

    /// `raw` ist das Buch im Regal (für alles, was es ändert), `book` die Sicht auf die zuletzt aktive Sprachfassung
    /// (für alles, was angezeigt wird, lva#344).
    /// Aufgeteilt in Inhalt, Menü und Dialoge, damit der Typprüfer den Ausdruck in vertretbarer Zeit schafft (lva#919).
    @ViewBuilder private func content(_ raw: LibraryBook) -> some View {
        let book = library.activeView(raw)
        dialogs(detail(raw, book: book).toolbar { moreMenu(raw, book: book) }, raw: raw, book: book)
    }

    @ViewBuilder private func detail(_ raw: LibraryBook, book: LibraryBook) -> some View {
        let hasText = library.hasText(book), hasAudio = library.hasAudio(book), inAccount = library.audioInAccount(book)
        let audioRec = library.record(library.audioKey(book)), textRec = library.record(library.textKey(book))
        let tracks = book.audio?.allTracks ?? []
        let total = book.audio?.totalDurationMs ?? 0
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                // Bei Bedienungshilfen-Schrift Cover über dem Text, damit Titel und Angaben die volle Breite haben.
                let headLayout = typeSize.isAccessibilitySize
                    ? AnyLayout(VStackLayout(alignment: .leading, spacing: 12))
                    : AnyLayout(HStackLayout(alignment: .top, spacing: 16))
                headLayout {
                    LibraryCover(title: book.title, image: library.coverImage(book)).frame(width: 96, height: 144)
                        // Der Covertitel ist Bild, nicht Lesetext: begrenzt skalieren, sonst wird er gekürzt.
                        .dynamicTypeSize(...DynamicTypeSize.xLarge)
                    VStack(alignment: .leading, spacing: 3) {
                        Text(book.title).font(.title2.bold())
                        if !book.authors.isEmpty { Text(book.authors.joined(separator: ", ")).font(.body) }
                        if let meta = Self.metaLine(book) { Text(meta).font(.footnote).foregroundStyle(VoicePalette.secondaryText) }
                        if hasText { Text("Text: \(book.text?.sourceName ?? "vorhanden")").font(.footnote).foregroundStyle(VoicePalette.secondaryText) }
                        if hasAudio { Text("Hörbuch: \(LibraryFormat.clock(total)) · \(tracks.count) \(tracks.count == 1 ? "Teil" : "Teile")").font(.footnote).foregroundStyle(VoicePalette.secondaryText) }
                        if !inAccount, hasText || hasAudio {
                            Label("Auf dem iPhone", systemImage: "checkmark").font(.footnote.weight(.semibold)).foregroundStyle(VoicePalette.success)
                        }
                    }
                }
                // Ein Knopf für alles: Hören, Mitlesen und Lesen wählt man im Player.
                Button {
                    Task {
                        if !hasText, !library.hasAudio(book) { guard await sync.downloadAudio(book) else { return } }
                        guard let fresh = library.books.first(where: { $0.id == book.id }) else { return }
                        playback.open(fresh)
                    }
                } label: {
                    Label(audioRec != nil || textRec != nil ? "Weiter" : "Starten", systemImage: "play.fill")
                        .frame(maxWidth: .infinity, minHeight: 44)
                }
                .buttonStyle(.borderedProminent).tint(VoicePalette.ink).foregroundStyle(VoicePalette.brand).font(.headline)
                .disabled(!hasText && downloads.isActive(book.id)).accessibilityIdentifier("openBook")
                .accessibilityHint(hasText ? "Öffnet den Player. Hören, Lesen und Hören oder Lesen wählst du dort." : "Spielt das Hörbuch ab.")

                if inAccount || downloads.jobs[book.id] != nil || (hasAudio && !library.accountAudio(book).isEmpty) {
                    AudioDownloadCard(book: book, onRemove: { _ in askRemoveAudio(raw) })
                }

                let versions = BookVersions.rows(raw, active: book, library: library)
                BookVersionsSection(rows: versions, multiLanguage: Set(versions.map(\.language)).count > 1)

                ForEach(library.kurzbuecher(book), id: \.blob) { ref in
                    KurzbuchRow(book: book, ref: ref, showLanguage: library.kurzbuecher(book).count > 1)
                }

                if let blurb = book.description?.trimmingCharacters(in: .whitespacesAndNewlines), !blurb.isEmpty {
                    BookBlurbSection(text: blurb, language: book.language)
                }

                if hasText { BookContentsSection(view: book, record: textRec) }

                if tracks.count > 1 {
                    Text("HÖRBUCH-TEILE").font(.caption.weight(.semibold)).tracking(0.6).foregroundStyle(VoicePalette.secondaryText)
                    let current = audioRec.map { LibraryTracks.position(of: $0.offset, in: tracks).index }
                    ForEach(Array(tracks.enumerated()), id: \.offset) { i, t in
                        Button {
                            playback.open(book, prefer: .audiobook)
                            guard playback.book?.id == book.id, playback.source == .audiobook else { return }
                            playback.seek(toMs: LibraryTracks.total(TrackPosition(index: i, offsetMs: 0), in: tracks))
                        } label: {
                            HStack(spacing: 12) {
                                Text("Teil \(i + 1) · \(t.title)").lineLimit(2)
                                Spacer()
                                Text(i == current ? "läuft zuletzt" : LibraryFormat.clock(t.durationMs ?? 0)).foregroundStyle(VoicePalette.secondaryText)
                            }.frame(minHeight: 44).fontWeight(i == current ? .semibold : .regular)
                        }.buttonStyle(.plain)
                        Divider()
                    }
                }

                BookHistorySection(rows: versions)
            }.padding(16)
        }
        .modifier(MiniPlayerClearance())
        .background(VoicePalette.background)
        .navigationBarTitleDisplayMode(.inline)
    }

    @ToolbarContentBuilder private func moreMenu(_ raw: LibraryBook, book: LibraryBook) -> some ToolbarContent {
        ToolbarItem(placement: .topBarTrailing) {
            Menu("Mehr", systemImage: "ellipsis.circle") {
                Button(raw.finished ? "Als nicht fertig markieren" : "Als fertig markieren", systemImage: "checkmark.circle") { library.setFinished(raw, !raw.finished) }
                if pages.canConvert(raw) {
                    Button("In Vorlese-Seite umwandeln", systemImage: "doc.plaintext") { confirmConvert = true }
                        .accessibilityIdentifier("convertToReadingPage")
                }
                if library.hasLocalAudio(raw) {
                    Button("Hörbuch vom iPhone entfernen", systemImage: "icloud.and.arrow.down") { askRemoveAudio(raw) }
                        .disabled(removingAudio)
                }
                if sync.isSynced(book) {
                    Button("Auf allen Geräten löschen", systemImage: "trash", role: .destructive) { confirmDelete = true }
                } else {
                    Button("Vom iPhone entfernen", systemImage: "trash", role: .destructive) { confirmDelete = true }
                }
            }
        }
    }

    private func dialogs<Content: View>(_ view: Content, raw: LibraryBook, book: LibraryBook) -> some View {
        view
        .confirmationDialog("Hörbuch von diesem iPhone entfernen?", isPresented: $confirmRemoveAudio, titleVisibility: .visible) {
            Button("\(ByteCountFormatter.string(fromByteCount: Int64(removeBytes), countStyle: .file)) freigeben", role: .destructive) {
                removingAudio = true
                Task {
                    // Prüft vorher beim Konto, ob alle Teile vollständig dort liegen.
                    let result = await sync.removeDownloads(raw)
                    removingAudio = false
                    if !result.verdict.allowed { offloadBlocked = result.verdict }
                }
            }
        } message: { Text("Es bleibt im Konto und auf dem PC und wird beim nächsten Hören wieder geladen. Text und Fortschritt bleiben erhalten.") }
        .alert("Hörbuch bleibt auf dem iPhone", isPresented: Binding(get: { offloadBlocked != nil }, set: { if !$0 { offloadBlocked = nil } }),
               presenting: offloadBlocked) { verdict in
            if verdict.syncHelps && sync.account != nil {
                Button("Jetzt abgleichen") { Task { await sync.run() } }
            }
            Button("OK", role: .cancel) {}
        } message: { verdict in Text(verdict.message) }
        .confirmationDialog(sync.isSynced(book) ? "„\(book.title)“ auf allen Geräten löschen?" : "„\(book.title)“ vom iPhone entfernen?",
                            isPresented: $confirmDelete, titleVisibility: .visible) {
            Button("Löschen", role: .destructive) {
                if playback.book?.id == book.id { playback.stop() }
                if sync.isSynced(raw) { Task { if await sync.deleteEverywhere(raw) { dismiss() } } }
                else { library.delete(raw); dismiss() }
            }
        } message: {
            Text(sync.isSynced(book)
                 ? "Das Buch verschwindet aus dem Konto, vom PC und von allen Geräten."
                 : "Text, Hörbuch und Fortschritt auf diesem iPhone werden gelöscht.")
        }
        // Alert statt confirmationDialog: Auf iOS 26 fehlt dort sonst der Abbrechen-Knopf.
        .alert("In Vorlese-Seite umwandeln?", isPresented: $confirmConvert) {
            Button("Umwandeln") { convert(raw) }
            Button("Abbrechen", role: .cancel) {}
        } message: {
            Text(sync.isSynced(raw)
                 ? "Text, Titel und Lesestand werden zu einer Seite im Reiter „Vorlesen“, die du bearbeiten und aufbereiten kannst. Das Buch verschwindet danach aus der Bibliothek, auch auf dem PC und deinen anderen Geräten."
                 : "Text, Titel und Lesestand werden zu einer Seite im Reiter „Vorlesen“, die du bearbeiten und aufbereiten kannst. Das Buch verschwindet danach aus der Bibliothek.")
        }
        .alert("Umwandeln nicht möglich", isPresented: Binding(
            get: { pages.error != nil && convertFailed }, set: { if !$0 { pages.error = nil; convertFailed = false } })) {
            Button("OK", role: .cancel) {}
        } message: {
            if let message = pages.error { Text(message) }
        }
        .alert("Löschen im Konto ausstehend", isPresented: Binding(
            get: { sync.deletionError != nil }, set: { if !$0 { sync.deletionError = nil } })) {
            Button("OK", role: .cancel) {}
        } message: {
            if let message = sync.deletionError { Text(message) }
        }
    }

    /// Die Seite liegt zuerst sicher im Speicher; das Buch verschwindet erst danach (ohne Konto sofort, sonst nach dem Grabstein).
    private func convert(_ raw: LibraryBook) {
        if playback.book?.id == raw.id { playback.stop() }
        guard let page = pages.convert(book: raw) else { convertFailed = true; return }
        dismiss()
        TextIntakeModel.shared.openPageID = page.id
    }

    private func askRemoveAudio(_ book: LibraryBook) {
        let verdict = sync.offloadVerdict(book)
        switch verdict {
        case .allowed, .unconfirmed:  // wird beim Bestätigen frisch beim Konto geprüft
            removeBytes = library.localAudioBytes(book)
            confirmRemoveAudio = true
        default: offloadBlocked = verdict
        }
    }

    /// Sprache · Verlag · Jahr · Seiten, soweit bekannt.
    static func metaLine(_ book: LibraryBook) -> String? {
        var parts: [String] = []
        if let lang = book.language, !lang.isEmpty { parts.append(BookEditions.languageName(lang)) }
        if let p = book.publisher, !p.isEmpty { parts.append(p) }
        if let d = book.publishDate, d.count >= 4 { parts.append(String(d.prefix(4))) }
        if let n = book.pages, n > 0 { parts.append("\(n) Seiten") }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }
}

/// Ladezustand des Hörbuchs auf der Buchseite (Epic #210, P8 Paket 3), wie in
/// der Vorschau `ios-bibliothek/06-ladezustaende`.
struct AudioDownloadCard: View {
    let book: LibraryBook
    var onRemove: (LibraryBook) -> Void
    @ObservedObject var library = PhoneLibrary.shared
    @ObservedObject var sync = LibrarySync.shared
    @ObservedObject var downloads = AudioDownloads.shared
    @State private var confirmCancel = false

    var body: some View {
        let job = downloads.jobs[book.id]
        let total = job?.totalBytes ?? library.accountAudio(book).reduce(0) { $0 + $1.size }
        let done = downloads.done[book.id] ?? 0
        let amount = "\(LibraryBytes.text(done)) von \(LibraryBytes.text(total))"
        VStack(alignment: .leading, spacing: 8) {
            if let job, job.phase == .failed {
                Label("Laden fehlgeschlagen", systemImage: "exclamationmark.circle").font(.headline).foregroundStyle(VoicePalette.danger)
                Text(job.message ?? "Bereits geladene Teile bleiben erhalten, es geht an derselben Stelle weiter.")
                    .font(.subheadline).foregroundStyle(VoicePalette.text)
                actions(action("Erneut versuchen", "arrow.clockwise") { downloads.start(book) }, cancel)
            } else if let job, job.phase == .paused {
                header("Pausiert", amount)
                ProgressView(value: fraction(done, total)).tint(VoicePalette.secondaryText)
                Text("Bereits geladene Teile bleiben erhalten. „Fortsetzen“ lädt nur den Rest.")
                    .font(.caption).foregroundStyle(VoicePalette.secondaryText)
                actions(action("Fortsetzen", "play") { downloads.start(book) }, cancel)
            } else if job != nil, downloads.waitsForWifi(book.id) {
                header("Wartet auf WLAN", amount)
                Text("„Nur im WLAN laden“ ist an. Das Laden startet, sobald du im WLAN bist.")
                    .font(.subheadline).foregroundStyle(VoicePalette.secondaryText)
                actions(action("Jetzt mobil laden", "antenna.radiowaves.left.and.right") { downloads.useCellular(book) }, cancel)
            } else if job != nil {
                header("Hörbuch lädt … \(LibraryFormat.percent(fraction(done, total)))", amount)
                ProgressView(value: fraction(done, total)).tint(VoicePalette.accent)
                Text("Lädt auch weiter, wenn die App im Hintergrund ist.").font(.caption).foregroundStyle(VoicePalette.secondaryText)
                actions(action("Pausieren", "pause") { downloads.pause(book.id) }, cancel)
            } else if library.hasAudio(book) {
                Label("Auf dem iPhone · \(LibraryBytes.text(library.localAudioBytes(book)))", systemImage: "checkmark")
                    .font(.headline).foregroundStyle(VoicePalette.success)
                action("Vom iPhone entfernen", "icloud.and.arrow.down") { onRemove(book) }
                Text("Bleibt im Konto und auf dem PC, Fortschritt bleibt erhalten.").font(.caption).foregroundStyle(VoicePalette.secondaryText)
            } else {
                header("Hörbuch im Konto", LibraryBytes.text(total))
                Text(sync.wifiOnly && sync.expensiveNetwork ? "Wartet auf WLAN („Nur im WLAN laden“ ist an)." : "Wird beim ersten Hören geladen und ist danach offline verfügbar.")
                    .font(.caption).foregroundStyle(VoicePalette.secondaryText)
                action("Jetzt laden", "arrow.down.circle") { downloads.start(book) }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .voiceCard()
        .overlay {
            if job?.phase == .failed { RoundedRectangle(cornerRadius: 8).stroke(VoicePalette.danger, lineWidth: 1.5) }
        }
        .accessibilityElement(children: .contain)
        .confirmationDialog("Laden abbrechen?", isPresented: $confirmCancel, titleVisibility: .visible) {
            Button("Laden abbrechen", role: .destructive) { downloads.cancel(book) }
            Button("Weiter laden", role: .cancel) {}
        } message: {
            Text(done > 0
                 ? "Bereits geladene \(LibraryBytes.text(done)) werden vom iPhone gelöscht. Das Hörbuch bleibt im Konto und kann jederzeit neu geladen werden."
                 : "Das Hörbuch bleibt im Konto und kann jederzeit neu geladen werden.")
        }
    }

    private var cancel: some View {
        Button(role: .destructive) { confirmCancel = true } label: {
            Label("Abbrechen", systemImage: "xmark").frame(minHeight: 44).padding(.horizontal, 6)
        }
        .buttonStyle(.bordered).tint(VoicePalette.danger)
        .accessibilityHint("Bricht das Laden ab und löscht bereits geladene Teile vom iPhone.")
    }

    private func actions(_ primary: some View, _ secondary: some View) -> some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) { primary; secondary }
            VStack(alignment: .leading, spacing: 8) { primary; secondary }
        }
    }

    private func header(_ title: String, _ detail: String) -> some View {
        HStack(alignment: .firstTextBaseline) {
            Text(title).font(.headline)
            Spacer(minLength: 8)
            Text(detail).font(.subheadline.monospacedDigit()).foregroundStyle(VoicePalette.secondaryText)
        }
    }

    private func action(_ title: String, _ symbol: String, _ run: @escaping () -> Void) -> some View {
        Button(action: run) { Label(title, systemImage: symbol).frame(minHeight: 44).padding(.horizontal, 6) }
            .buttonStyle(.bordered).tint(VoicePalette.accent)
    }

    private func fraction(_ done: Int64, _ total: Int64) -> Double { total > 0 ? min(1, Double(done) / Double(total)) : 0 }
}

/// Scrollflächen reichen unter den Mini-Player. Der Rand sorgt dafür, dass das Letzte frei gescrollt werden kann.
struct MiniPlayerClearance: ViewModifier {
    @ObservedObject var playback = LibraryPlayback.shared
    @ScaledMetric(relativeTo: .subheadline) private var height: CGFloat = 76

    func body(content: Content) -> some View {
        content.contentMargins(.bottom, playback.book != nil && !playback.presented ? height : 0, for: .scrollContent)
    }
}

/// Der gelesene Satz im Mini-Player: Teile, die in zwei Zeilen passen, nacheinander im Takt des Vorlesens. Der Platz ist
/// immer zwei Zeilen hoch, damit der Titel still steht. Der Teil folgt der gesprochenen Zeit aus `LibraryPlayback`.
struct SentenceParts: View {
    let text: String
    @ObservedObject var playback = LibraryPlayback.shared
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var width: CGFloat = 0

    /// Passt der Text wirklich in zwei Zeilen? Gemessen mit derselben Schrift, nicht geschätzt.
    private func fits(_ candidate: String, font: UIFont) -> Bool {
        let box = (candidate as NSString).boundingRect(with: CGSize(width: width, height: .greatestFiniteMagnitude),
                                                       options: .usesLineFragmentOrigin, attributes: [.font: font], context: nil)
        return box.height <= font.lineHeight * 2 + 1
    }

    var body: some View {
        let font = UIFont.preferredFont(forTextStyle: .caption1, compatibleWith: UITraitCollection(preferredContentSizeCategory: ReaderAppearance.category(typeSize)))
        let parts = width > 0 ? LibraryText.sentenceParts(text) { fits($0, font: font) } : [text]
        let spoken = LibraryText.listenMilliseconds(chars: Double(text.utf16.count)) / 1000
        TimelineView(.periodic(from: .now, by: 0.25)) { _ in
            let index = LibraryText.sentencePartIndex(parts, elapsed: playback.sentenceSpokenSeconds, total: spoken)
            MiniPlayerLine(text: parts.indices.contains(index) ? parts[index] : text)
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
    }
}

/// Immer zwei Zeilen hoch, auch bei kurzem Text.
struct MiniPlayerLine: View {
    let text: String
    var body: some View {
        // Verkleinern statt kürzen, falls die Schätzung für die Teile einmal nicht reicht.
        Text(text).font(.caption).lineLimit(2, reservesSpace: true).minimumScaleFactor(0.7).foregroundStyle(.white.opacity(0.85))
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

struct LibraryMiniPlayer: View {
    @ObservedObject var playback = LibraryPlayback.shared
    var body: some View {
        HStack(spacing: 10) {
            Button { playback.presented = true } label: {
                HStack(spacing: 10) {
                    LibraryCover(title: playback.title, compact: true, image: playback.book.flatMap { PhoneLibrary.shared.coverThumbnail($0) })
                        .frame(width: 32, height: 44)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(playback.title).font(.subheadline.weight(.semibold)).lineLimit(1).foregroundStyle(.white)
                        // Übersetzter Text ist immer gekennzeichnet (Spez §6).
                        if playback.mode == .readAloud, playback.liveTarget != nil { LiveBadge() }
                        if !playback.preparing, let sentence = playback.currentSentence {
                            SentenceParts(text: sentence).accessibilityHidden(true)
                        } else {
                            MiniPlayerLine(text: subtitle)
                        }
                    }
                    Spacer(minLength: 0)
                }.frame(minHeight: 44).contentShape(Rectangle())
            }.buttonStyle(.plain)
            .accessibilityLabel(playback.liveTarget.map { "\(playback.title), live übersetzt in \(LiveLanguages.name($0)) auf dem iPhone, zum Player" }
                                ?? "\(playback.title), zum Player")
            Button { playback.toggle() } label: {
                Group {
                    if playback.preparing { ProgressView().tint(VoicePalette.ink) }
                    else { Image(systemName: playback.playing ? "pause.fill" : "play.fill").font(.headline) }
                }
                .foregroundStyle(VoicePalette.ink).frame(width: 44, height: 44).background(VoicePalette.brand, in: Circle())
            }.accessibilityLabel(playback.preparing ? "Wird vorbereitet, abbrechen" : playback.playing ? "Pause" : "Abspielen")
        }
        .padding(.horizontal, 8).frame(minHeight: 60)
        .background(VoicePalette.ink, in: RoundedRectangle(cornerRadius: 14))
    }
    private var subtitle: String {
        playback.mode == .audiobook ? "\(playback.currentChapter?.title ?? "Teil \(playback.trackIndex + 1)") · \(LibraryFormat.clock(playback.positionMs)) · zum Player"
                                    : "\(playback.preparing ? "Wird vorbereitet" : playback.playing ? "Text wird vorgelesen" : "Text pausiert") · zum Player"
    }
}

struct LibraryPlayerScreen: View {
    @ObservedObject var playback = LibraryPlayback.shared
    var body: some View {
        BookPlayerScreen()
            .overlay(alignment: .top) { VoiceNoticeBar() }
    }
}

/// Text mit markiertem Absatz. Scrollt der Nutzer selbst, folgt der Text nicht mehr, bis er
/// „Zur aktuellen Stelle“ tippt (wie Audible): kein Zurückspringen mitten im Lesen.
/// Scrollauftrag an `FollowText`: jeder neue `token` scrollt zum Absatz.
struct BookReveal: Equatable {
    var token: Int
    var paragraph: Int
}

/// Markiert im Text die gelesene Stelle (Wort, sonst Satz), damit ihre Lage im Textlayout gemessen werden kann (lva#799).
struct ReadingSpotAttribute: TextAttribute {}

/// Gemessene Lage der gelesenen Stelle: Mitte ihrer Zeile im Absatz (pt von oben) und Höhe des Absatzes.
struct ReadingSpotGeometry: Equatable {
    var paragraph: Int
    var lineY: CGFloat
    var height: CGFloat
}

/// Meldet die Lage der gelesenen Stelle aus der Zeile des aktuellen Absatzes an `FollowText`.
struct ReadingSpotKey: PreferenceKey {
    static let defaultValue: ReadingSpotGeometry? = nil
    static func reduce(value: inout ReadingSpotGeometry?, nextValue: () -> ReadingSpotGeometry?) {
        if value == nil { value = nextValue() }
    }

    /// Sucht im Textlayout den Lauf mit `ReadingSpotAttribute` und liefert die Mitte seiner Zeile im Koordinatenraum
    /// von `geo` (der Absatzzeile samt Innenabstand).
    static func measure(_ layouts: [Text.LayoutKey.AnchoredLayout], in geo: GeometryProxy, paragraph: Int) -> ReadingSpotGeometry? {
        for anchored in layouts {
            let origin = geo[anchored.origin]
            for line in anchored.layout {
                for run in line where run[ReadingSpotAttribute.self] != nil {
                    return ReadingSpotGeometry(paragraph: paragraph, lineY: origin.y + run.typographicBounds.rect.midY,
                                               height: geo.size.height)
                }
            }
        }
        return nil
    }
}

struct FollowText<Row: View>: View {
    let paragraphs: [TextParagraph]
    let current: Int
    /// Aus: kein Mitscrollen (Ansicht „Lesen“), die Stelle bleibt, wo der Nutzer liest.
    var follow = true
    let row: (Int, TextParagraph) -> Row
    /// Scrollauftrag von außen (Inhalt und Suche, lva#476): gilt auch ohne Mitscrollen.
    var reveal: BookReveal? = nil
    /// Nutzer hat selbst gescrollt: kein Mitscrollen, Knopf „Zur aktuellen Stelle“ sichtbar.
    @State private var detached = false
    /// Sichtbare Absätze: Pfeil des Rückkehrknopfs zeigt zur Stelle, nach oben oder unten (lva#816).
    @State private var visible: [Int] = []

    init(paragraphs: [TextParagraph], current: Int, follow: Bool = true, reveal: BookReveal? = nil,
         @ViewBuilder row: @escaping (Int, TextParagraph) -> Row) {
        self.paragraphs = paragraphs; self.current = current; self.follow = follow; self.reveal = reveal; self.row = row
    }

    /// Gemessene Lage der gelesenen Zeile im aktuellen Absatz (`ReadingSpotKey`, aus dem Textlayout) und Höhe der Fläche.
    @State private var spot: ReadingSpotGeometry?
    @State private var viewportHeight: CGFloat = 0

    /// Gestufte Ausrichtung im Absatz, der höher als die Fläche ist; `nil`, wenn er passt oder nichts gemessen ist (mittig).
    private var step: Double? {
        guard let spot, spot.paragraph == current else { return nil }
        return FollowScroll.anchor(lineY: Double(spot.lineY), paragraphHeight: Double(spot.height),
                                   viewportHeight: Double(viewportHeight))
    }

    /// Kurzer Absatz mittig; langer so, dass die gelesene Stelle im Bild bleibt.
    private var anchor: UnitPoint { step.map { UnitPoint(x: 0.5, y: $0) } ?? .center }

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 4) {
                    ForEach(paragraphs.indices, id: \.self) { i in row(i, paragraphs[i]).id(i) }
                }.scrollTargetLayout()
                .padding(.horizontal, 12).padding(.top, 20).padding(.bottom, 56)
            }
            // Niedrige Schwelle: auch ein Absatz, der höher als der Bildschirm ist, zählt als sichtbar. Leere Meldungen
            // behalten den letzten Stand, sonst zeigte der Pfeil fälschlich nach unten (lva#816).
            .onScrollTargetVisibilityChange(idType: Int.self, threshold: 0.01) { ids in if !ids.isEmpty { visible = ids } }
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { viewportHeight = $0 }
            .onPreferenceChange(ReadingSpotKey.self) { spot = $0 }
            // Weiche Kanten oben und unten: keine halb abgeschnittene Zeile an der Kopfzeile oder am Hinweis.
            // Die Innenabstände machen jede Zeile vollständig erreichbar.
            .mask {
                VStack(spacing: 0) {
                    LinearGradient(colors: [.clear, .black], startPoint: .top, endPoint: .bottom).frame(height: 18)
                    Color.black
                    LinearGradient(colors: [.black, .clear], startPoint: .top, endPoint: .bottom).frame(height: 28)
                }
            }
            // Scrollphase statt DragGesture: eine zusätzliche Geste auf der ScrollView konkurriert bei
            // häufigem Neuzeichnen (Wortmarkierung der Stimme) mit dem Wischen und verliert Gesten.
            .onScrollPhaseChange { _, phase in
                if follow, phase == .interacting { detached = true }
            }
            // Eigene Leiste unter dem Text statt Überlagerung: der Knopf verdeckt keine Zeile (lva#816).
            .safeAreaInset(edge: .bottom, spacing: 0) {
                if follow && detached {
                    let symbol = FollowDirection.of(current: current, visible: visible) == .up
                        ? "arrow.up.to.line" : "arrow.down.to.line"
                    // Nur Symbol, feste Größe: wächst bei großer Schrift nicht über den Text.
                    Button {
                        detached = false
                        proxy.scrollTo(current, anchor: anchor)
                    } label: {
                        Image(systemName: symbol).font(.system(size: 18, weight: .semibold))
                            .foregroundStyle(VoicePalette.brand)
                            .frame(width: 48, height: 48).background(VoicePalette.ink, in: Circle())
                            .shadow(color: .black.opacity(0.25), radius: 4, y: 2)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Zur aktuellen Stelle")
                    .accessibilityHint("Der Text folgt wieder der Wiedergabe")
                    .accessibilityShowsLargeContentViewer { Label("Zur aktuellen Stelle", systemImage: symbol) }
                    .padding(.horizontal, 12).padding(.vertical, 6)
                    .frame(maxWidth: .infinity, alignment: .trailing)
                }
            }
            // Ohne Scrollauftrag an die Stelle im Absatz; sind die Höhen gemessen, zieht `step` nach.
            .onAppear { proxy.scrollTo(reveal?.paragraph ?? current, anchor: reveal == nil ? anchor : .center) }  // ohne Animation: sonst baut die Liste jede Zeile bis dorthin
            .onChange(of: reveal) { _, value in
                guard let value else { return }
                detached = false
                proxy.scrollTo(value.paragraph, anchor: .top)
            }
            .onChange(of: current) { old, value in
                guard follow, !detached else { return }
                if abs(value - old) > 3 { proxy.scrollTo(value, anchor: anchor) }
                else { withAnimation { proxy.scrollTo(value, anchor: anchor) } }
            }
            // Innerhalb eines langen Absatzes: bei jeder neuen Stufe nachziehen, sonst läuft die Stelle aus dem Bild.
            .onChange(of: step) { _, value in
                guard follow, !detached, value != nil else { return }
                withAnimation(.easeInOut(duration: 0.35)) { proxy.scrollTo(current, anchor: anchor) }
            }
        }
    }
}

struct ControlButton: View {
    /// `title` ist der VoiceOver-Name; `caption` die kurze sichtbare Beschriftung (Standard: `title`).
    let title: String; let systemImage: String; var caption: String? = nil; let action: () -> Void
    /// Feste Höhe des Symbols, damit Nachbarn (Tempo) auf derselben Grundlinie stehen.
    static let iconHeight: CGFloat = 28
    var body: some View {
        Button(action: action) {
            VStack(spacing: 2) {
                Image(systemName: systemImage).font(.title2).frame(height: Self.iconHeight)
                // Große Schrift: Beschriftung schrumpft statt mit dem Nachbarn zu kollidieren.
                Text(caption ?? title).font(.caption2).lineLimit(1).minimumScaleFactor(0.7)
            }.frame(minWidth: 56, minHeight: 44).contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityLabel(title).accessibilityShowsLargeContentViewer()
    }
}

struct PlayerHeader: View {
    let title: String; let subtitle: String; var trailing: AnyView? = nil
    @ObservedObject var playback = LibraryPlayback.shared
    var body: some View {
        HStack {
            Button { playback.presented = false } label: { Image(systemName: "chevron.down").font(.title3.weight(.semibold)).frame(width: 44, height: 44) }
                .accessibilityLabel("Player schließen")
            Spacer()
            // Langer Titel: zwei Zeilen statt früh gekürzt (lva#816).
            VStack(spacing: 1) {
                Text(title).font(.subheadline.weight(.semibold)).lineLimit(2).multilineTextAlignment(.center)
                    .minimumScaleFactor(0.9).fixedSize(horizontal: false, vertical: true)
                // Stimme und Zustand nicht abschneiden: notfalls zwei Zeilen (lva#966).
                Text(subtitle).font(.caption).foregroundStyle(VoicePalette.secondaryText).lineLimit(2)
                    .multilineTextAlignment(.center).minimumScaleFactor(0.85).fixedSize(horizontal: false, vertical: true)
            }.layoutPriority(1)
            Spacer()
            trailing ?? AnyView(Color.clear.frame(width: 44, height: 44))
        }.padding(.horizontal, 8)
    }
}

struct RateMenu: View {
    @ObservedObject var playback = LibraryPlayback.shared
    @State private var flowShown = false
    var body: some View {
        Menu {
            ForEach([0.8, 1.0, 1.2, 1.5, 2.0], id: \.self) { r in Button(String(format: "%.1f×", r).replacingOccurrences(of: ".", with: ",")) { playback.rate = Float(r) } }
            if playback.mode == .readAloud {
                Section("Sprachfluss") {
                    ForEach(SpeechFlowSheet.presets, id: \.value) { preset in
                        Button { playback.flow = preset.value } label: {
                            if abs(playback.flow - preset.value) < 0.01 { Label(preset.title, systemImage: "checkmark") } else { Text(preset.title) }
                        }
                    }
                    Button("Feineinstellung …") { flowShown = true }
                }
            }
        } label: {
            // Gleiche Höhe des oberen Teils wie `ControlButton`: Beschriftungen stehen auf einer Linie (lva#816).
            VStack(spacing: 2) {
                Text(String(format: "%.1f×", playback.rate).replacingOccurrences(of: ".", with: ",")).font(.headline)
                    .frame(height: ControlButton.iconHeight)
                Text("Tempo").font(.caption2)
            }
                .frame(minWidth: 56, minHeight: 44)
        }.buttonStyle(.plain).accessibilityLabel("Tempo und Sprachfluss")
        .sheet(isPresented: $flowShown) { SpeechFlowSheet().presentationDetents([.medium]) }
    }
}

/// Sprachfluss beim Vorlesen: Pausen an Komma, Satz- und Absatzende.
struct SpeechFlowSheet: View {
    struct Preset: Hashable { let title: String; let value: Double }
    static let presets = [Preset(title: "Zügig", value: SpeechFlow.brisk), Preset(title: "Hörbuch", value: SpeechFlow.audiobook),
                          Preset(title: "Ruhig", value: SpeechFlow.calm)]
    @ObservedObject var playback = LibraryPlayback.shared
    @Environment(\.dismiss) private var dismiss
    @State private var value = LibraryPlayback.shared.flow

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Picker("Vorgabe", selection: Binding(get: { Self.presets.first { abs($0.value - value) < 0.01 }?.value ?? -1 },
                                                          set: { if $0 >= 0 { value = $0; playback.flow = $0 } })) {
                        ForEach(Self.presets, id: \.value) { Text($0.title).tag($0.value) }
                        if !Self.presets.contains(where: { abs($0.value - value) < 0.01 }) { Text("Eigene").tag(-1.0) }
                    }.pickerStyle(.segmented).labelsHidden()
                } footer: { Text("Hörbuch entspricht dem üblichen Vortrag von Hörbüchern.") }
                Section("Feineinstellung") {
                    HStack {
                        Text("Zügig").font(.caption)
                        Slider(value: $value, in: 0...1) { editing in if !editing { playback.flow = value } }
                            .accessibilityLabel("Sprachfluss")
                            .accessibilityValue(SpeechFlow(value).title)
                        Text("Ruhig").font(.caption)
                    }.frame(minHeight: 44)
                    let f = SpeechFlow(value)
                    LabeledContent("Pause am Komma", value: "\(Int(f.commaMs)) ms")
                    LabeledContent("Pause zwischen Sätzen", value: "\(Int(f.sentenceMs)) ms")
                    LabeledContent("Pause am Absatzende", value: "\(Int(f.paragraphMs)) ms")
                }
            }
            .navigationTitle("Sprachfluss").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Fertig") { playback.flow = value; dismiss() } } }
        }
    }
}

struct PlayButton: View {
    @ObservedObject var playback = LibraryPlayback.shared
    var body: some View {
        Button { playback.toggle() } label: {
            Group {
                if playback.preparing { ProgressView().tint(VoicePalette.brand) }
                else { Image(systemName: playback.playing ? "pause.fill" : "play.fill").font(.title) }
            }
            .foregroundStyle(VoicePalette.brand).frame(width: 64, height: 64).background(VoicePalette.ink, in: Circle())
        }.accessibilityLabel(playback.preparing ? "Wird vorbereitet, abbrechen" : playback.playing ? "Pause" : "Abspielen")
    }
}

struct VoiceList: View {
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        NavigationStack {
            VoiceListContent()
                .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Fertig") { dismiss() } } }
        }
    }
}

/// Stimmenwahl, vorgefiltert nach der Lesesprache (Buchsprache bzw. Live-Zielsprache): oben die Stimmen dieser
/// Sprache, Stimmen anderer Sprachen eingeklappt darunter. Auch im Blatt „Sprache“ (Globus) eingebettet.
struct VoiceListContent: View {
    @ObservedObject var playback = LibraryPlayback.shared
    @ObservedObject var phonon = PhononEngine.shared
    /// Nach einer Wahl: als eigenes Blatt schließen, im Blatt „Sprache“ zurück (dieselbe Umgebung).
    @Environment(\.dismiss) private var dismiss
    @State private var othersShown = false
    @State private var downloadShown = false

    private var lang: String? { playback.voiceLanguage }
    private var ownPhonon: [String] { PhononEngine.languages.filter { lang == nil || $0 == lang } }
    private var otherPhonon: [String] { lang == nil ? [] : PhononEngine.languages.filter { $0 != lang } }
    private var otherSystem: [VoiceLanguageGrouping.Group<CatalogVoice>] {
        let own = Set(playback.systemVoices.map(\.identifier))
        return VoiceLanguageGrouping.group(
            voices: playback.allSystemVoices.filter { !own.contains($0.identifier) },
            readingLanguage: lang ?? "de", locale: .current, language: { $0.language }
        )
    }

    var body: some View {
        List {
            // Wofür die Wahl gilt (lva#352): alle Bücher der Sprache oder nur dieses Buch.
            if let lang {
                let name = Locale.current.localizedString(forLanguageCode: lang) ?? lang
                // Vorlese-Seiten laufen als Buch mit der ID „page:…“ (ReadingPagePlaybackSource); dort heißt es „Seite“.
                let isPage = playback.book?.id.hasPrefix("page:") == true
                Section {
                    Toggle(isPage ? "Nur für diese Seite" : "Nur für dieses Buch", isOn: Binding(
                        get: { playback.voiceScope == .book },
                        set: { playback.setBookOnlyVoice($0) }))
                    .frame(minHeight: 44)
                } header: {
                    Text("Stimmen für \(name)")
                } footer: {
                    Text(scopeFooter(name: name, isPage: isPage))
                }
            }
            ForEach(ownPhonon, id: \.self) { language in phononSection(language) }
            personalSection
            Section {
                ForEach(playback.systemVoices, id: \.identifier) { v in systemRow(v) }
                Button { downloadShown = true } label: {
                    Label("Bessere Stimme laden", systemImage: "arrow.down.circle")
                        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                }
            } header: {
                Text("Systemstimmen")
            } footer: {
                if playback.betterVoiceDownloadable, let lang {
                    let name = Locale.current.localizedString(forLanguageCode: lang) ?? lang
                    // Warnfarbe nur am Symbol: oranger Fließtext ist auf hellem Grund zu schwach (lva#816).
                    Label {
                        Text("Für \(name) ist nur die einfache Systemstimme geladen. Eine deutlich bessere Stimme (Erweitert oder Premium) gibt es kostenlos, siehe „Bessere Stimme laden“. Ohne eigene Wahl nimmt die App sie danach automatisch.")
                            .foregroundStyle(.primary)
                    } icon: {
                        Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                            .accessibilityHidden(true)
                    }
                } else {
                    Text("Bessere Stimmen (Premium) lädst du kostenlos unter Einstellungen › Bedienungshilfen › Gesprochene Inhalte › Stimmen.")
                }
            }
            if !otherPhonon.isEmpty || !otherSystem.isEmpty {
                Section {
                    DisclosureGroup("Stimmen anderer Sprachen", isExpanded: $othersShown) {
                        ForEach(otherPhonon, id: \.self) { language in
                            ForEach(phonon.voices[language] ?? [], id: \.self) { name in
                                phononRow(language, name, caption: phonon.ownVoices[language]?.contains(name) == true
                                          ? PhononEngine.ownSectionTitle(language) : PhononEngine.sectionTitle(language))
                            }
                        }
                        ForEach(otherSystem, id: \.code) { group in
                            Text(group.name).font(.subheadline.weight(.semibold))
                            ForEach(group.voices, id: \.identifier) { voice in
                                systemRow(voice, caption: group.name)
                            }
                        }
                    }
                    .frame(minHeight: 44)
                } footer: {
                    Text("Eine Stimme einer anderen Sprache liest den Text mit fremder Aussprache.")
                }
            }
        }
        .navigationTitle("Stimme").navigationBarTitleDisplayMode(.inline)
        .overlay(alignment: .top) { VoiceNoticeBar() }
        .sheet(isPresented: $downloadShown) {
            VoiceDownloadSheet(language: lang ?? "de")
        }
        .task { await phonon.refresh() }
        .onDisappear { playback.stopVoicePreview() }
        .onAppear {
            // Liest gerade eine Phonon-Stimme einer anderen Sprache, den Block mit dem Haken aufklappen.
            if let current = PhononEngine.voiceName(playback.voiceIdentifier),
               otherPhonon.contains(where: { current.hasPrefix($0 + ":") }) { othersShown = true }
            if otherSystem.contains(where: { group in
                group.voices.contains { $0.identifier == playback.voiceIdentifier }
            }) { othersShown = true }
        }
    }

    /// Fußtext zur Wahl „Nur für dieses Buch / diese Seite“.
    private func scopeFooter(name: String, isPage: Bool) -> String {
        if playback.voiceLanguageMissing {
            return "Für \(name) ist auf dem iPhone keine Stimme installiert. Es liest eine Stimme einer anderen Sprache."
        }
        if playback.voiceScope != .book {
            let standard = isPage ? "Standardstimme für \(name)." : "Standardstimme für Bücher auf \(name)."
            return standard + " Ohne eigene Wahl nimmt das iPhone automatisch eine Stimme dieser Sprache."
        }
        if playback.bookVoiceMissing {
            let owner = isPage ? "dieser Seite" : "dieses Buchs"
            return "Die eigene Stimme \(owner) fehlt auf dem iPhone. Es liest die Standardstimme für \(name)."
        }
        let target = isPage ? "diese Seite" : "dieses Buch"
        return "Eigene Stimme für \(target) (\(name))."
    }

    /// „Eigene Stimme“ (Apple Personal Voice): nur auf Tipp freigeben, dann die Stimmen der Lesesprache.
    @ViewBuilder private var personalSection: some View {
        let own = playback.personalVoices.filter { lang == nil || $0.language.hasPrefix(lang!) }
        let others = playback.personalVoices.filter { v in own.allSatisfy { $0.identifier != v.identifier } }
        Section {
            switch playback.personalVoiceStatus {
            case .notDetermined:
                Button("Eigene Stimme verwenden") { playback.requestPersonalVoice() }
                    .frame(minHeight: 44)
                    .accessibilityHint("Fragt einmal, ob die App deine eigene Stimme nutzen darf")
            case .authorized:
                // Alle eigenen Stimmen, auch in anderer Sprache (Patrick 10.11.): die Wahl bleibt, die Aussprache ist fremd.
                ForEach(own + others, id: \.identifier) { v in
                    systemRow(v, caption: own.contains(v) ? "Eigene Stimme"
                              : "Eigene Stimme · \(Locale.current.localizedString(forIdentifier: v.language) ?? v.language)")
                }
            default:
                EmptyView()
            }
        } header: {
            Text("Eigene Stimme")
        } footer: {
            switch playback.personalVoiceStatus {
            case .notDetermined:
                Text("Liest mit der Stimme, die du unter Einstellungen › Bedienungshilfen › Eigene Stimme aufgenommen hast. Sie bleibt auf dem iPhone.")
            case .denied:
                Text("Nicht freigegeben. Einschalten unter Einstellungen › Bedienungshilfen › Eigene Stimme › Apps erlauben, Verwendung anzufordern.")
            case .unsupported:
                Text("Auf diesem iPhone nicht verfügbar.")
            default:
                if own.isEmpty, let first = others.first {
                    let name = Locale.current.localizedString(forIdentifier: first.language) ?? first.language
                    Text("Deine eigene Stimme ist auf \(name) aufgenommen. Andere Sprachen liest sie mit dieser Aussprache. Die App wählt sie nie von selbst.")
                } else if own.isEmpty, others.isEmpty {
                    Text("Keine eigene Stimme gefunden. Aufnehmen unter Einstellungen › Bedienungshilfen › Eigene Stimme.")
                } else {
                    Text("Siri-Stimmen gibt Apple für Apps nicht frei.")
                }
            }
        }
    }

    @ViewBuilder private func phononSection(_ language: String) -> some View {
        if let names = phonon.voices[language] {
            let mine = phonon.ownVoices[language] ?? []
            let model = names.filter { !mine.contains($0) }
            let own = names.filter { mine.contains($0) }
            if !model.isEmpty {
                Section {
                    ForEach(model, id: \.self) { name in phononRow(language, name, caption: nil) }
                } header: { Text(PhononEngine.sectionTitle(language)) } footer: {
                    Text("Läuft auf dem iPhone. Markiert wird der Satz statt des Worts. Die erste Nutzung einer Sprache dauert einige Sekunden.")
                }
            }
            if !own.isEmpty {
                Section {
                    ForEach(own, id: \.self) { name in phononRow(language, name, caption: nil) }
                } header: { Text(PhononEngine.ownSectionTitle(language)) } footer: {
                    Text("Deine Stimmen aus Local Voice am PC, abgeglichen über die Ablage. Neue Stimmen legst du am PC an und benennst sie dort auch um.")
                }
            }
        }
    }

    private func phononRow(_ language: String, _ name: String, caption: String?) -> some View {
        let id = PhononEngine.identifier(language: language, voice: name)
        return HStack {
            Button { playback.chooseVoice(id); dismiss() } label: {
                HStack {
                    VStack(alignment: .leading) {
                        Text(name)
                        if let caption { Text(caption).font(.caption).foregroundStyle(.secondary) }
                    }
                    Spacer()
                    if id == playback.voiceIdentifier {
                        Image(systemName: "checkmark").accessibilityHidden(true)
                    }
                }.frame(minHeight: 44).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityAddTraits(
                id == playback.voiceIdentifier ? [.isButton, .isSelected] : .isButton
            )
            previewButton(id, name: name, language: language)
        }
    }

    private func systemRow(_ v: CatalogVoice, caption: String? = nil) -> some View {
        HStack {
            Button { playback.chooseVoice(v.identifier); dismiss() } label: {
                HStack {
                    VStack(alignment: .leading) {
                        Text(v.name)
                        Text(caption ?? (v.quality == .premium ? "Premium"
                             : v.quality == .enhanced ? "Erweitert" : "Standard"))
                            .font(.caption).foregroundStyle(.secondary)
                    }
                    Spacer()
                    if v.identifier == playback.voiceIdentifier {
                        Image(systemName: "checkmark").accessibilityHidden(true)
                    }
                }.frame(minHeight: 44).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityAddTraits(
                v.identifier == playback.voiceIdentifier ? [.isButton, .isSelected] : .isButton
            )
            previewButton(v.identifier, name: v.name, language: v.language)
        }
    }

    private func previewButton(_ id: String, name: String, language: String) -> some View {
        let active = playback.previewState.active?.identifier == id
        return Button { playback.previewVoice(id, language: language) } label: {
            Image(systemName: active ? "stop.fill" : "play.fill")
                .frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("\(active ? "Probehören stoppen" : "Probehören"): \(name)")
    }
}

/// Der öffentliche Einstellungslink führt zur App; den Weg zu den Stimmen erklärt das Blatt.
private struct VoiceDownloadSheet: View {
    let language: String
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL

    var body: some View {
        let name = Locale.current.localizedString(forLanguageCode: language) ?? language
        NavigationStack {
            List {
                Section {
                    Text("Öffne die Einstellungen und gehe zu:")
                    Text("Bedienungshilfen › Gesprochene Inhalte › Stimmen › \(name)")
                    Text("Wähle eine Stimme mit „Erweitert“ oder „Premium“ "
                         + "und lade sie vollständig.")
                    Text("Kehre danach zur App zurück. Ohne eigene Stimmenwahl wird "
                         + "automatisch die beste verfügbare Stimme verwendet.")
                }
                Section {
                    Button {
                        if let url = URL(string: UIApplication.openSettingsURLString) {
                            openURL(url)
                        }
                    } label: {
                        Text("Einstellungen öffnen")
                            .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                    }
                    #if LV_DIRECT_SETTINGS_LINK
                    Button { VoiceSettingsLink.open() } label: {
                        Text("Direkt zu den Stimmen-Einstellungen")
                            .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                    }
                    #endif
                } footer: {
                    #if LV_DIRECT_SETTINGS_LINK
                    Text("„Einstellungen öffnen“ zeigt die Seite dieser App. „Direkt zu den Stimmen-Einstellungen“ "
                         + "springt zu „Gesprochene Inhalte“. Landet das iPhone woanders, folge dem Weg oben.")
                    #else
                    Text("Der Knopf öffnet die Seite dieser App in den Einstellungen. Tippe dort oben links auf "
                         + "„Einstellungen“ und folge dem Weg oben.")
                    #endif
                }
            }
            .navigationTitle("Bessere Stimme laden")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button { dismiss() } label: {
                        Text("Fertig").frame(minWidth: 44, minHeight: 44)
                    }
                }
            }
        }
    }
}

private struct VoiceNoticeBar: View {
    @ObservedObject var playback = LibraryPlayback.shared

    var body: some View {
        if let notice = playback.voiceNotice {
            Button { playback.hideVoiceNotice() } label: {
                Text(notice)
                    .font(.subheadline)
                    .foregroundStyle(Color.white)
                    .padding(.horizontal, 16)
                    .frame(maxWidth: .infinity, minHeight: 44)
                    .background(VoicePalette.ink, in: RoundedRectangle(cornerRadius: 14))
            }
            .buttonStyle(.plain)
            .accessibilityLabel(notice)
            .accessibilityHint("Tippen blendet den Hinweis aus")
            .padding(12)
        }
    }
}


struct LibrarySyncSheet: View {
    @ObservedObject var sync = LibrarySync.shared
    @Environment(\.dismiss) private var dismiss
    @State private var email = ""
    @State private var password = ""
    @State private var url = LibrarySync.defaultHub
    @State private var device = "iPhone"

    var body: some View {
        NavigationStack {
            Form {
                if let acc = sync.account {
                    Section {
                        LabeledContent("Konto", value: acc.email)
                        LabeledContent("Stand", value: sync.status)
                        if let last = sync.lastSync { LabeledContent("Zuletzt", value: last.formatted(date: .omitted, time: .shortened)) }
                        if let e = sync.error { Text(e).foregroundStyle(.red).font(.footnote) }
                        Button("Jetzt abgleichen") { Task { await sync.run() } }.disabled(sync.running)
                    } footer: { Text("Bibliothek und Fortschritt werden mit der Desktop-App abgeglichen, Ende-zu-Ende verschlüsselt. Der Server sieht nur Chiffrat.") }
                    Section {
                        Toggle("Hörbücher nur im WLAN laden", isOn: $sync.wifiOnly)
                    }
                    LibraryStorageSummary()
                    Section { Button("Abmelden", role: .destructive) { Task { await sync.logout() } } }
                } else {
                    Section {
                        Button { PairingFlow.shared.startScan() } label: { Label("Mit Desktop-App verbinden", systemImage: "qrcode.viewfinder") }
                    } footer: { Text("Am PC unter Einstellungen › Konto & Geräte auf „Handy verbinden“ gehen und den Code scannen. Ein Passwort ist dann nicht nötig.") }
                    Section {
                        TextField("E-Mail", text: $email).textContentType(.username).keyboardType(.emailAddress).textInputAutocapitalization(.never)
                        SecureField("Passwort", text: $password).textContentType(.password)
                        TextField("Gerätename", text: $device)
                    } footer: { Text("Dasselbe Konto wie in der Desktop-App unter Einstellungen › Konto & Geräte. Das Passwort verlässt das iPhone nicht; daraus wird nur hier der Schlüssel berechnet.") }
                    LibraryStorageSummary()
                    Section("Server") { TextField("Server", text: $url).keyboardType(.URL).textInputAutocapitalization(.never) }
                    Section {
                        Link("Passwort vergessen?", destination: URL(string: "\(url.trimmingCharacters(in: .whitespaces))/admin/password/forgot") ?? URL(string: LibrarySync.defaultHub + "/admin/password/forgot")!)
                            .frame(minHeight: 44)
                    } footer: {
                        Text("Nach einer Änderung des Passworts musst du dich auch am PC neu anmelden. Aus dem Passwort entsteht der Schlüssel; beide Geräte brauchen denselben.")
                    }
                    Section {
                        Button {
                            Task { await sync.login(email: email, password: password, url: url, deviceName: device); if sync.account != nil { password = "" } }
                        } label: { HStack { Text("Anmelden"); if sync.running { Spacer(); ProgressView() } } }
                        .disabled(sync.running || email.isEmpty || password.isEmpty)
                        if sync.running { Text(sync.status).font(.footnote).foregroundStyle(.secondary) }
                        if let e = sync.error { Text(e).foregroundStyle(.red).font(.footnote) }
                    }
                }
            }
            .navigationTitle("Konto & Sync").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Fertig") { dismiss() } } }
        }
    }
}

// MARK: Speicher (Epic #210, P8 Paket 2)

enum LibraryBytes {
    static func text(_ bytes: Int) -> String { text(Int64(bytes)) }
    static func text(_ bytes: Int64) -> String {
        let f = ByteCountFormatter(); f.countStyle = .file; f.allowsNonnumericFormatting = false  // „0 Byte“ statt „Null KB“
        return f.string(fromByteCount: bytes)
    }
}

/// Abschnitt in „Konto & Sync“: belegter und freier Platz, Weg zur Übersicht.
struct LibraryStorageSummary: View {
    @ObservedObject var library = PhoneLibrary.shared
    @ObservedObject var sync = LibrarySync.shared
    @State private var items: [AudioStorage.Item] = []
    @State private var free: Int64?

    var body: some View {
        Section {
            // Nur an EINER Zeile: Modifier an einer Section gelten sonst je Zeile.
            LabeledContent("Hörbücher auf diesem iPhone", value: LibraryBytes.text(AudioStorage.total(items)))
                .onAppear(perform: refresh)
                .onChange(of: library.books) { _, _ in refresh() }
            if let free { LabeledContent("Frei auf dem iPhone", value: LibraryBytes.text(free)) }
            NavigationLink {
                LibraryStorageView()
            } label: {
                LabeledContent("Speicher verwalten", value: items.isEmpty ? "" : "\(items.count) geladen")
            }.accessibilityIdentifier("storage")
        } header: { Text("Speicher") } footer: {
            Text("Hörbücher liegen nur bei Bedarf auf dem iPhone und zählen nicht zum iCloud-Backup.")
        }
    }

    private func refresh() { items = sync.storageItems(); free = library.freeBytes() }
}

/// Geladene Hörbücher nach Größe; Entfernen per Wischen oder gesammelt.
struct LibraryStorageView: View {
    @ObservedObject var library = PhoneLibrary.shared
    @ObservedObject var sync = LibrarySync.shared
    @ObservedObject var playback = LibraryPlayback.shared
    @State private var items: [AudioStorage.Item] = []
    @State private var free: Int64?
    @State private var working: Set<String> = []
    @State private var confirmFinished = false
    @State private var blocked: AudioOffload.Verdict?
    @State private var notice: String?
    /// Zum Entfernen gewählt (per Wischen); Rückfrage nennt das Buch.
    @State private var pending: AudioStorage.Item?

    var body: some View {
        // Das gerade laufende Buch nicht nebenbei stoppen.
        let finished = AudioStorage.finishedRemovable(items).filter { $0.id != playback.book?.id }
        List {
            Section {
                LabeledContent("Belegt durch Hörbücher", value: LibraryBytes.text(AudioStorage.total(items)))
                if let free { LabeledContent("Frei auf dem iPhone", value: LibraryBytes.text(free)) }
                if !finished.isEmpty {
                    Button(role: .destructive) { confirmFinished = true } label: {
                        Label("Fertig gehörte entfernen (\(finished.count))", systemImage: "checkmark.circle")
                            .frame(minHeight: 44)
                    }.disabled(!working.isEmpty).accessibilityIdentifier("removeFinished")
                }
                if let notice { Text(notice).font(.footnote).foregroundStyle(VoicePalette.secondaryText) }
            } footer: {
                Text("Entfernte Hörbücher bleiben im Konto und in der Bibliothek. Sie werden beim nächsten Hören wieder geladen, der Fortschritt bleibt.")
            }
            if items.isEmpty {
                ContentUnavailableView("Keine Hörbücher geladen", systemImage: "headphones",
                                       description: Text("Hörbücher aus dem Konto werden beim ersten Hören auf dieses iPhone geladen."))
            } else {
                Section("Geladene Hörbücher") {
                    ForEach(items) { item in
                        row(item)
                            .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                                if item.removable && !working.contains(item.id) {
                                    // Rückfrage mit Titel: beim Wischen rutscht die Zeile aus dem Bild.
                                    Button(role: .destructive) { pending = item } label: { Label("Entfernen", systemImage: "icloud.and.arrow.down") }
                                }
                            }
                    }
                }
            }
        }
        .navigationTitle("Speicher").navigationBarTitleDisplayMode(.inline)
        .onAppear(perform: refresh)
        // Während einer Sammelentfernung nicht je Buch neu messen; am Ende einmal.
        .onChange(of: library.books) { _, _ in if working.isEmpty { refresh() } }
        .refreshable { refresh() }
        .confirmationDialog("Fertig gehörte Hörbücher entfernen?", isPresented: $confirmFinished, titleVisibility: .visible) {
            Button("\(finished.count) entfernen · \(LibraryBytes.text(AudioStorage.total(finished))) frei", role: .destructive) {
                let ids = finished.map(\.id)
                working.formUnion(ids)
                Task {
                    let result = await sync.removeDownloads(ids: ids)
                    working.subtract(ids)
                    announce(AudioStorage.summary(removed: result.removed, freedText: LibraryBytes.text(result.freed), kept: result.kept))
                    refresh()
                }
            }
        } message: { Text("Sie bleiben im Konto und lassen sich jederzeit wieder laden.") }
        .confirmationDialog(pending.map { "„\($0.title)“ vom iPhone entfernen?" } ?? "",
                            isPresented: Binding(get: { pending != nil }, set: { if !$0 { pending = nil } }),
                            titleVisibility: .visible, presenting: pending) { item in
            Button("\(LibraryBytes.text(item.bytes)) freigeben", role: .destructive) { remove(item) }
        } message: { item in Text("\(item.stand). Es bleibt im Konto und wird beim nächsten Hören wieder geladen.") }
        .alert("Hörbuch bleibt auf dem iPhone", isPresented: Binding(get: { blocked != nil }, set: { if !$0 { blocked = nil } }),
               presenting: blocked) { verdict in
            if verdict.syncHelps && sync.account != nil { Button("Jetzt abgleichen") { Task { await sync.run(); refresh() } } }
            Button("OK", role: .cancel) {}
        } message: { verdict in Text(verdict.message) }
    }

    @ViewBuilder private func row(_ item: AudioStorage.Item) -> some View {
        let book = library.books.first { $0.id == item.id }
        let busy = working.contains(item.id)
        let content = HStack(spacing: 12) {
            LibraryCover(title: item.title, compact: true, image: book.flatMap { library.coverImage($0) }).frame(width: 40, height: 60)
            VStack(alignment: .leading, spacing: 3) {
                Text(item.title).font(.body.weight(.semibold)).lineLimit(2)
                Text(detail(item)).font(.footnote).foregroundStyle(VoicePalette.secondaryText).lineLimit(2)
                if item.localOnly {
                    Label("Nur auf diesem iPhone", systemImage: "iphone").font(.caption.weight(.semibold)).foregroundStyle(VoicePalette.text)
                }
            }
            Spacer(minLength: 8)
            if busy { ProgressView().accessibilityLabel("Wird entfernt") }
            else { Text(LibraryBytes.text(item.bytes)).font(.subheadline.monospacedDigit()).foregroundStyle(VoicePalette.secondaryText) }
        }
        .frame(minHeight: 60)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        if item.removable {
            content  // Entfernen steht als Wischaktion auch im VoiceOver-Rotor.
        } else {
            // Nicht entfernbar: Antippen erklärt warum (sonst sähe man es nur mit VoiceOver).
            content
                .onTapGesture { if let book { blocked = sync.offloadVerdict(book) } }
                .accessibilityAddTraits(.isButton)
                .accessibilityHint("Zeigt, warum sich das Hörbuch noch nicht entfernen lässt.")
        }
    }

    private func detail(_ item: AudioStorage.Item) -> String {
        guard let used = item.lastUsedMs else { return item.stand }
        let recent = Date().timeIntervalSince1970 * 1000 - used < 60_000
        return "\(item.stand) · \(recent ? "gerade eben" : "zuletzt " + LibraryFormat.when(used))"
    }

    private func remove(_ item: AudioStorage.Item) {
        guard !working.contains(item.id), let book = library.books.first(where: { $0.id == item.id }) else { return }
        working.insert(item.id)
        Task {
            let result = await sync.removeDownloads(book)
            working.remove(item.id)
            if result.verdict.allowed { announce("„\(item.title)“ entfernt, \(LibraryBytes.text(result.freed)) frei.") }
            else { blocked = result.verdict }
            refresh()
        }
    }

    private func announce(_ text: String) {
        notice = text
        UIAccessibility.post(notification: .announcement, argument: text)
    }

    private func refresh() { items = sync.storageItems(); free = library.freeBytes() }
}
