// ... (Zeile 14)

    @Published private(set) var book: LibraryBook?
    @Published private(set) var mode: Mode?
    @Published private(set) var playing = false {
        didSet { if playing != oldValue { noteSpokenClock(rate: rate) } }
    }
    @Published private(set) var positionMs: Double = 0
    @Published private(set) var totalMs: Double = 0
    @Published private(set) var trackIndex = 0
    @Published var rate: Float = 1.0 {
        didSet { noteSpokenClock(rate: oldValue); applyRate() }
    }
    /// Sprachfluss beim Vorlesen mit Phonon: 0 zügig, 0,5 Hörbuch, 1 ruhig (`SpeechFlow`).
// ... (Zeile 30)
            guard mode == .readAloud, oldValue != flow else { return }
            // Während Phonon noch lädt nichts tun: read() liest Tempo und Fluss erst danach.
            if phononTask != nil, phononPaused { discardPausedSpeech() } else if playing, phononTask != nil { speakCurrent() }
        }
    }
    @Published private(set) var sleepEnds: Date?
    /// Schlaftimer „Ende des Kapitels“: Hörposition, an der angehalten wird.
    @Published private(set) var sleepAtMs: Double?
    /// Angaben und Kapitel aus den Hörbuchdateien (Cache `hoerbuch-info.json`).
    @Published private(set) var info: AudiobookInfo?
    // Vorlesen
    @Published private(set) var paragraphs: [TextParagraph] = []
    @Published private(set) var paragraphIndex = 0
// ... (Zeile 211)

    /// Kapitel des Hörbuchs: aus der Datei, sonst die Teile.
    var chapters: [AudiobookChapter] {
        if let c = info?.chapters, !c.isEmpty { return c }
        return AudiobookChapters.merge(files: [], tracks: tracks)
    }
    var chapterIndex: Int { AudiobookChapters.index(at: positionMs, in: chapters) }
    var currentChapter: AudiobookChapter? { let c = chapters; return c.isEmpty ? nil : c[min(chapterIndex, c.count - 1)] }

    func seek(toChapter index: Int) {
        let c = chapters
        guard c.indices.contains(index) else { return }
        seek(toMs: c[index].startMs)
    }

    func previousChapter() { seek(toMs: AudiobookChapters.previousTarget(at: positionMs, in: chapters)) }
    func nextChapter() { if let t = AudiobookChapters.nextTarget(at: positionMs, in: chapters) { seek(toMs: t) } }

    private func loadInfo(_ book: LibraryBook) {
        info = library.cachedAudiobookInfo(book)
        guard info == nil else { return }
        let id = book.id
        Task { [weak self] in
// ... (Zeile 269)

    /// Was beim Mitlesen markiert ist: Absatz, Satz und Wort.
    var readingMark: ReadingMark? {
        switch mode {
        case .audiobook:
            guard let map = followMap else { return nil }
            return ReadAlong.mark(atMs: positionMs, map: map, paragraphs: paragraphs) { self.sentences(inParagraph: $0) }
        case .readAloud:
            guard paragraphs.indices.contains(paragraphIndex) else { return nil }
            return ReadingMark(paragraph: paragraphIndex, sentence: sentenceRange, word: wordRange, precise: true)
        case nil: return nil
        }
    }
// ... (Zeile 340)
        guard let book, let current = source, target != current else { return }
        let wasPlaying = busy
        let offset: Int
        switch current {
        case .audiobook:
            guard let map = followMap else { return }
            offset = ReadAlong.handoverChars(atMs: positionMs, map: map, paragraphs: paragraphs) { self.sentences(inParagraph: $0) }
        case .voice:
            offset = paragraphs.indices.contains(paragraphIndex) ? chars(of: Cursor(paragraph: paragraphIndex, sentence: sentenceIndex)) : 0
        }
        let keep = surface
        // Schlaftimer über den Wechsel retten (stop() setzt ihn zurück); „Kapitelende“ gilt nur fürs Hörbuch.
        let sleepUntil = sleepEnds
// ... (Zeile 378)
    private var noticeTask: Task<Void, Never>?

    /// Kennung der Sprachfassung, die gerade läuft (nur bei Büchern mit mehreren Sprachen).
    var editionId: String? { book?.editionId }

    /// Das Buch als Sicht auf die Fassung, die gespielt wird: laufendes Buch bleibt in seiner Fassung, sonst gilt die
    /// zuletzt aktive, die auf diesem iPhone liegt. Kurzbücher und Bücher ohne Fassungen bleiben unverändert.
    private func resolvedView(_ book: LibraryBook) -> LibraryBook {
        guard let raw = library.rawBook(book.id) else { return book }
        if self.book?.id == book.id { return library.view(raw, editionId: self.book?.editionId) }
        let wanted = book.editionId.map { library.view(raw, editionId: $0) } ?? library.activeView(raw)
        return library.isPlayable(wanted) ? wanted : library.playableView(raw)
    }
// ... (Zeile 414)
        }
        let fromMedium: SwitchMedium = mode == .audiobook ? .audio : .text
        let wasPlaying = busy
        let offset: Double, length: Double
        if fromMedium == .audio {
            saveAudio()
            offset = positionMs; length = totalMs
        } else {
            offset = paragraphs.indices.contains(paragraphIndex) ? Double(chars(of: Cursor(paragraph: paragraphIndex, sentence: sentenceIndex))) : 0
            length = Double(text.utf16.count)
        }
        let fromChapters = fromMedium == .audio ? library.audioChapterList(current) : EditionSwitch.textChapters(text)
        // Zieltext in Koordinaten des normalisierten Texts: Kapitel, Stelle und gespeicherter Stand der Zielfassung.
// ... (Zeile 429)
        let toChapters = toMedium == .audio ? library.audioChapterList(view) : EditionSwitch.textChapters(targetText)
        let toKey = toMedium == .audio ? library.audioKey(view) : library.textKey(view)
        let plan = EditionSwitch.plan(editions: editions, from: fromId, to: editionId, fromMedium: fromMedium, toMedium: toMedium,
                                      fromChapters: fromChapters, toChapters: toChapters, toKey: toKey, offset: offset, length: length)
        let sourceKey = fromMedium == .audio ? library.audioKey(current) : library.textKey(current)
        let undo = PhoneLibrary.SwitchUndo(bookId: raw.id, fromEdition: fromId,
                                           fromPosition: ReadingPositionRef(key: sourceKey, unit: fromMedium.unit, offset: offset,
                                                                            sourceHash: fromMedium == .text ? textHash : nil),
                                           targetKey: plan.position.key, targetRecord: library.record(plan.position.key), wasPlaying: wasPlaying)
        let stamp: (hash: String, edition: String?)? = toMedium == .text ? (hash: LiveTranslationSupport.sourceHash(targetText), edition: view.editionId) : nil
        guard let changed = library.writeSwitch(bookId: raw.id, plan: plan, length: toChapters.length, stamp: stamp) else {
            error = "Der Sprachwechsel konnte nicht gespeichert werden."
            return
        }
        reopen(library.view(changed, editionId: editionId), medium: toMedium, autoplay: wasPlaying)
// ... (Zeile 480)
        guard let notice = languageNotice else { return }
        hideNotice()
        // Erst anhalten: `stop()` sichert die laufende Stelle (Zielfassung) und würde sonst die Wiederherstellung überschreiben.
        let sleepUntil = sleepEnds
        stop()
        guard let changed = library.undoSwitch(notice.undo) else { error = "Das Rückgängigmachen ist nicht möglich."; return }
        let medium: SwitchMedium = notice.undo.fromPosition?.unit == "ms" ? .audio : .text
        reopen(library.view(changed, editionId: notice.undo.fromEdition), medium: medium, autoplay: notice.undo.wasPlaying, sleepUntil: sleepUntil)
        Task { await LibrarySync.shared.run() }
    }

    func hideNotice() {
        noticeTask?.cancel(); noticeTask = nil
// ... (Zeile 558)
        sentenceCache = [:]
        followCache = text.isEmpty ? nil : FollowMap(sync: syncPoints(audio), textLength: Double(text.utf16.count), totalMs: totalMs)
        loadInfo(book)
        let start = library.record(library.audioKey(book))?.offset ?? 0
        lastSavedMs = start
        lastSaveAt = Date()
        load(position: LibraryTracks.position(of: start, in: tracks))
        if autoplay { play() }
        setupRemote()
    }

    private func load(position: TrackPosition) {
        removeObservers()
        let index = min(max(0, position.index), urls.count - 1)
        trackIndex = index
        let item = AVPlayerItem(url: urls[index])
        // Höchste Qualität beim Tempo (iOS-Standard ist .timeDomain, #314).
        item.audioTimePitchAlgorithm = .spectral
        if player == nil { player = AVPlayer() }
        player?.replaceCurrentItem(with: item)
        seekSettled = position.offsetMs <= 0
        player?.seek(to: CMTime(seconds: position.offsetMs / 1000, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero) { [weak self] _ in
            Task { @MainActor in self?.seekSettled = true }
        }
        positionMs = LibraryTracks.total(TrackPosition(index: index, offsetMs: position.offsetMs), in: tracks)
        timeObserver = player?.addPeriodicTimeObserver(forInterval: CMTime(seconds: 0.5, preferredTimescale: 600), queue: .main) { [weak self] t in
            MainActor.assumeIsolated { self?.tick(t.seconds) }
        }
        endObserver = NotificationCenter.default.addObserver(forName: .AVPlayerItemDidPlayToEndTime, object: item, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.trackEnded() }
        }
    }

    private func tick(_ seconds: Double) {
        guard mode == .audiobook, seconds.isFinite, seekSettled else { return }
        positionMs = LibraryTracks.total(TrackPosition(index: trackIndex, offsetMs: seconds * 1000), in: tracks)
        if let stopAt = sleepAtMs, positionMs >= stopAt - 250 { cancelSleep(); pause(); seek(toMs: stopAt) }
        if Date().timeIntervalSince(lastSaveAt) >= 10 { saveAudio() }
        updateNowPlaying()
    }

    private func trackEnded() {
        if trackIndex + 1 < urls.count {
            load(position: TrackPosition(index: trackIndex + 1, offsetMs: 0))
            if playing { player?.playImmediately(atRate: rate) }
        } else {
            playing = false
            cancelSleep()
            saveAudio()
        }
// ... (Zeile 609)

    func seek(toMs ms: Double) {
        guard mode == .audiobook else { return }
        let target = max(0, totalMs > 0 ? min(ms, totalMs) : ms)
        // Sprung hinter das Schlaftimer-Ziel (z. B. „Kapitel vor“): Timer verfällt.
        if let stopAt = sleepAtMs, target >= stopAt - 250 { cancelSleep() }
        let pos = LibraryTracks.position(of: target, in: tracks)
        if pos.index != trackIndex { load(position: pos) }
        else {
            seekSettled = false
            player?.seek(to: CMTime(seconds: pos.offsetMs / 1000, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero) { [weak self] _ in
                Task { @MainActor in self?.seekSettled = true }
            }
        }
        positionMs = target
        if playing { player?.playImmediately(atRate: rate) }
        saveAudio()
    }

    func skip(seconds: Double) { seek(toMs: positionMs + seconds * 1000) }

    private func saveAudio() {
        guard let book, mode == .audiobook else { return }
        let rec = LibraryProgress.recordPosition(library.record(library.audioKey(book)), to: positionMs, length: totalMs,
                                                 unit: .ms, mode: .heard, now: PhoneLibrary.nowMs())
        library.put(library.audioKey(book), rec)
        lastSavedMs = positionMs; lastSaveAt = Date()
    }

    // MARK: Vorlesen

    func openReadAloud(_ book: LibraryBook, autoplay: Bool = false, fromParagraph: Int? = nil) {
        if self.book?.id != book.id || mode != .readAloud {
// ... (Zeile 684)
        }
        if autoplay { play() }
    }

    /// Gespeicherter Stand des offenen Texts in den Koordinaten des normalisierten Texts (`current`: Hash, Abbildung
    /// und Absätze des offenen Texts wiederverwenden).
    private func alignedTextRecord(_ book: LibraryBook, raw: String) -> ProgressRecord? {
        alignTextRecord(book, raw: raw, text: text, edition: textSourceEdition, current: true)
    }

    /// Stand des Texts `book` in die Koordinaten des normalisierten Texts bringen (Spez §4.1/§7.3). Ohne Stempel zählt
    /// er im Rohtext und wird umgerechnet, bei anderem Hash wird auf den Absatzbeginn geklemmt (VoiceCore
    /// `PositionMigration`). Gestempelt und zurückgeschrieben wird erst nach der Umrechnung.
    @discardableResult
    private func alignTextRecord(_ book: LibraryBook, raw: String, text: String, edition: String?,
                                 current: Bool = false) -> ProgressRecord? {
        let key = library.textKey(book)
        guard let stored = library.record(key), !text.isEmpty else { return library.record(key) }
        let result = PositionMigration.align(stored, hash: current ? (textHash ?? LiveTranslationSupport.sourceHash(text)) : LiveTranslationSupport.sourceHash(text),
                                             edition: edition, map: current ? textMap : TextOffsetMap(raw: raw),
                                             length: text.utf16.count, paragraphs: current ? paragraphs : LibraryText.paragraphs(text))
        if result.outcome != .current { library.put(key, result.record) }
        return result.record
    }

// ... (Zeile 1139)
        }
        move(to: next)
        _ = switchAtSentenceEnd()
        speakCurrent()
    }

    /// Satz zu Ende gehört: Stand nach dem Positionsvertrag (VoiceCore `LiveProgress`, Spez §4.1).
    private func finishSentence(_ here: Cursor, next: Cursor?) {
        let p = paragraphs[here.paragraph]
        let from = here.sentence == 0 ? p.start : chars(of: here)
        var progress = LiveProgress(at: from)
        progress.finished(sentenceStart: from, paragraphEnd: p.end, next: next.map { n in
            n.paragraph == here.paragraph ? (start: chars(of: n), sameParagraph: true)
                                          : (start: paragraphs[n.paragraph].start, sameParagraph: false)
        })
        saveText(at: progress.saved, heard: progress.heard)
    }

    /// Absatz für die Anzeige: Übersetzung, wo vorhanden, sonst Original (gedämpft).
    func liveParagraph(_ index: Int) -> LiveParagraph? {
        guard liveTarget != nil, paragraphs.indices.contains(index) else { return nil }
        return LiveParagraph.compose(original: paragraphs[index].text, sentences: sentences(inParagraph: index),
// ... (Zeile 1396)
        switch LiveJumpPlan.decide(busy: busy, autoplay: autoplay) {
        case .speakHere: speakCurrent()
        case .discardAndPrepare: discardPausedSpeech(); prepareVoice()
        }
    }

    /// Satz vor oder zurück. Zuletzt gelesene Sätze liegen noch im Speicher und klingen sofort.
    func step(sentences delta: Int) {
        guard mode == .readAloud else { return }
        var here = Cursor(paragraph: paragraphIndex, sentence: sentenceIndex)
        if delta > 0 {
            guard let next = cursor(after: here) else { return }
            here = next
// ... (Zeile 1422)

    func step(paragraphs delta: Int) { jump(toParagraph: min(max(0, paragraphIndex + delta), paragraphs.count - 1)) }

    /// `jumped`: Die Stelle wurde angesprungen, das Dazwischen zählt nicht als gehört.
    private func saveText(at chars: Int, heard: Range<Int>? = nil, jumped: Bool = false) {
        guard let book, let textHash else { return }
        let rec = PositionMigration.saving(library.record(library.textKey(book)), to: chars,
                                           hash: textHash, edition: textSourceEdition, map: textMap,
                                           length: text.utf16.count, heard: heard, jumped: jumped,
                                           now: PhoneLibrary.nowMs())
        library.put(library.textKey(book), rec)
        lastTextSave = Date()
    }
// ... (Zeile 1581)
            MainActor.assumeIsolated { if self?.mode == .readAloud { self?.step(sentences: 1) } else { self?.skip(seconds: 15) } }; return .success }
        // Kopfhörer/Sperrbildschirm „nächster/voriger Titel“ = Kapitel.
        c.nextTrackCommand.addTarget { [weak self] _ in
            MainActor.assumeIsolated { if self?.mode == .audiobook { self?.nextChapter() } else { self?.step(paragraphs: 1) } }; return .success }
        c.previousTrackCommand.addTarget { [weak self] _ in
            MainActor.assumeIsolated { if self?.mode == .audiobook { self?.previousChapter() } else { self?.step(paragraphs: -1) } }; return .success }
        c.changePlaybackPositionCommand.addTarget { [weak self] event in
            guard let e = event as? MPChangePlaybackPositionCommandEvent else { return .commandFailed }
            MainActor.assumeIsolated { self?.seek(toMs: e.positionTime * 1000) }; return .success
        }
    }

    private func updateNowPlaying() {
        guard let book else { return }
        var info: [String: Any] = [MPMediaItemPropertyTitle: book.title,
                                   MPMediaItemPropertyArtist: book.authors.joined(separator: ", "),
                                   MPNowPlayingInfoPropertyPlaybackRate: playing ? Double(rate) : 0]
        if mode == .audiobook {
            info[MPMediaItemPropertyPlaybackDuration] = totalMs / 1000
            info[MPNowPlayingInfoPropertyElapsedPlaybackTime] = positionMs / 1000
            info[MPMediaItemPropertyAlbumTitle] = book.title
            let c = chapters
            if c.count > 1, let current = currentChapter {
                info[MPMediaItemPropertyTitle] = current.title
                info[MPNowPlayingInfoPropertyChapterNumber] = chapterIndex
                info[MPNowPlayingInfoPropertyChapterCount] = c.count