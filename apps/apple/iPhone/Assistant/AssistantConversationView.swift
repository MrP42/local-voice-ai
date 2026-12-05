import SwiftUI

// Gesprächsmodus „Sprechen“ (Paket A): Vollbildansicht. Gestaltung wie das Buch-Gespräch (`BookTalkSheet`): ruhige
// Flächen, Ziele von mindestens 44 pt, Farben aus `VoicePalette`. Jeder Zustand steht als Text da; die Bewegung ist nur
// Beiwerk und entfällt bei „Bewegung reduzieren“.

/// Sprechen-Redesign P3 „Ruhiger Verlauf“: keine Kartenflächen um Antworten, Hinweise und Vorschläge, kein hartes Blau. Akzente kommen
/// aus `VoicePalette` (Tinte hell, Signalgelb dunkel); die Nutzerblase ist neutral mit normalem Textkontrast (≥ 4,5:1 hell und dunkel).
private enum AssistantColors {
    /// Grund der Seitenknöpfe der Sprechfläche (keine Fläche im Verlauf).
    static var card: Color { VoicePalette.text.opacity(0.06) }
    /// Nutzerblase: zarte neutrale Fläche, Text in `VoicePalette.text`.
    static var userBubble: Color { VoicePalette.text.opacity(0.08) }
    /// Balken eines wörtlichen Auszugs, Rand der Live-Zeile, Hauptknopf „Modell auswählen“.
    static var accent: Color { VoicePalette.accent }
}

struct AssistantConversationView: View {
    @ObservedObject private var talk = AssistantController.shared
    @ObservedObject private var relays = BookTalkRelayStore.shared
    @ObservedObject private var endpoints = AssistantEndpointStore.shared
    @ObservedObject private var hub = AssistantSources.shared
    @ObservedObject private var profiles = AssistantProfiles.shared
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var typeSize
    /// Ring der Sprechfläche 96 pt, Seitenknöpfe 52 pt; beide wachsen mit der Schrift, gedeckelt bei 120 bzw. 64 pt.
    @ScaledMetric(relativeTo: .title) private var ringMetric: CGFloat = 96
    @ScaledMetric(relativeTo: .title) private var sideMetric: CGFloat = 52
    private var ringSize: CGFloat { min(ringMetric, 120) }
    private var sideSize: CGFloat { min(sideMetric, 64) }
    @State private var typing = false
    @State private var draft = ""
    @State private var showEndpoint = false
    @State private var endpointBefore: AssistantEndpoint?
    @State private var gemmaReady = false
    @State private var showLocalModels = false
    @State private var showOptions = false
    /// Blatt „Assistenten“ (lva#556) und der Editor, der aus „Optionen“ heraus aufgeht (Assistent bearbeiten, Vorlage kopieren).
    @State private var showProfiles = false
    /// Anhänge-Blatt (lva#557): Inhalte an dieses Gespräch hängen.
    @State private var showAttach = false
    @State private var optionsEditor: AssistantEditorTarget?
    @State private var optionsFailure: String?
    /// Wechsel des Assistenten aus dem Titel-Menü, während schon ein Gespräch läuft: erst nach Rückfrage (wie im Blatt „Assistenten“).
    @State private var switchingProfile: AssistantProfile?
    #if DEBUG
    /// `--assistant-demo-profile-editor`: der Editor mit dem erfundenen Assistenten, direkt beim Öffnen.
    @State private var demoEditor: AssistantEditorTarget?
    #endif
    @State private var thinkingOpen = false
    /// Messwerte: nicht veröffentlicht, deshalb beim Anzeigen und nach dem Zurücksetzen neu gelesen.
    @State private var latency = ""
    @FocusState private var fieldFocused: Bool

    /// Kein Modell, und es startet auch keins gerade: statt Pause-Knopf der deaktivierte Mikrofon-Zustand und „Modell auswählen“.
    private var noModel: Bool { !talk.canSend && !talk.loading && !talk.running }

    /// Größte Schrifteinstellungen (Bedienungshilfen): Fest bleiben nur die Bedienknöpfe. Titel-Menü des Assistenten, Zustandszeile,
    /// verknüpfte Inhalte, KI-Hinweis und alle übrigen Hinweise stehen im Inhalt, der scrollt; der Verlauf behält so mehr als die
    /// Hälfte des Bildschirms. Nichts wird abgeschnitten. (Der KI-Hinweis allein braucht bei der größten Schrift fünf Zeilen, rund
    /// ein Drittel der Höhe: fest über dem Verlauf ließ er nur 238 von 874 pt übrig.)
    private var accessible: Bool { typeSize.isAccessibilitySize }

    var body: some View {
        VStack(spacing: 0) {
            header
            Divider()
            if !accessible {
                contextRow
                if talk.style == .natural { aiNoticeView(embedded: false) }
            }
            content
                .sheet(isPresented: $showLocalModels, onDismiss: localModelsClosed) { ModelPanel(model: VoiceModel.shared) }
                .sheet(isPresented: $showOptions) { optionsSheet }
                .sheet(isPresented: $showProfiles) { AssistantProfilesView(close: { showProfiles = false }) }
                .sheet(isPresented: $showAttach) { attachSheet }
                #if DEBUG
                .sheet(item: $demoEditor) { target in AssistantProfileEditorView(target: target, close: { demoEditor = nil }) }
                #endif
            Divider()
            bottom
        }
        .background(VoicePalette.background)
        .task {
            gemmaReady = AssistantEngine.gemmaInstalled()
            await talk.start()
            #if DEBUG
            if AssistantController.demoProfiles { showProfiles = true }
            if AssistantController.demoContextPicker { showAttach = true }
            if AssistantController.demoProfileEditor { demoEditor = AssistantEditorTarget(profile: AssistantProfiles.demoFront) }
            #endif
        }
        .task { await relays.refresh() }
        .onDisappear { talk.end() }
        .onChange(of: scenePhase) { _, phase in
            if phase != .active { talk.sceneInactive(background: phase == .background) } else if noModel { talk.resume() }
        }
        .accessibilityAction(.magicTap) { magicTap() }
        .accessibilityAction(.escape) { close() }
        .alert(talk.consentRequest?.title ?? "", isPresented: Binding(get: { talk.consentRequest != nil }, set: { if !$0 { talk.declineConsent() } }),
               presenting: talk.consentRequest) { _ in
            Button("Abbrechen", role: .cancel) { talk.declineConsent() }
            Button("Freigeben") { talk.grantConsent() }
        } message: { request in
            Text(request.message)
        }
        .sheet(isPresented: $showEndpoint, onDismiss: endpointClosed) {
            NavigationStack {
                AssistantEndpointSettingsView()
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) { Button("Fertig") { showEndpoint = false } }
                    }
            }
        }
    }

    // MARK: Aktionen

    private func close() {
        talk.end()
        dismiss()
    }

    /// Zwei-Finger-Doppeltipp (VoiceOver) = Ring: tut, was der Ring gerade tut (Sprechen, Stumm, Zuhören, Anhalten).
    private func magicTap() {
        guard !noModel else { return }
        performRing()
    }

    private func sendDraft() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        talk.send(text: text)
        draft = ""
    }

    /// Nach den Einstellungen des Endpunkts: Neuer oder geänderter Endpunkt wird gewählt; ein entfernter, der gerade
    /// gewählt war, fällt auf das Apple-Modell zurück (sonst liefe das Gespräch weiter an die alte Adresse).
    private func endpointClosed() {
        let now = endpoints.endpoint
        guard now != endpointBefore else { return }
        if now == nil {
            if talk.selectedChoice == .endpoint { talk.selectModel(.apple) }
        } else {
            talk.selectModel(.endpoint)
        }
    }

    private func perform(_ action: AssistantNotice.Action) {
        switch action {
        case .retrySend: talk.retry()
        case .resume, .retryStart: talk.resume()
        case .retryAudit: talk.retry()
        case .retryRelease: talk.retryRelease()
        case .openLocalModels: showLocalModels = true
        // Als Menü dargestellt (`noticeButton`): dieselben Einträge wie „Mehr“ › „Modell“ bzw. „Bereiche“, hier nie erreicht.
        case .chooseModel, .openAreas: break
        }
    }

    /// Optionen als Blatt: Listenzeilen brechen lange Beschriftungen um (ein Menü schnitt die Schalter ab) und tragen Erklärzeilen.
    private var optionsSheet: some View {
        NavigationStack {
            List {
                if !profiles.isEverything { assistantGivenSection }

                Section {
                    Picker("Antwortstil", selection: Binding(get: { talk.style }, set: { talk.setStyle($0) })) {
                        Text("Natürlich").tag(AssistantStyle.natural)
                        Text("Wörtlich").tag(AssistantStyle.verbatim)
                    }
                    .pickerStyle(.inline)
                    .labelsHidden()   // die Abschnittsüberschrift trägt die Beschriftung; sonst steht sie als eigene Zeile doppelt
                    .disabled(!profiles.isEverything)
                    .accessibilityIdentifier("assistantStylePicker")
                } header: {
                    Text("Antwortstil")
                } footer: {
                    Text(styleExplanation)
                }

                Section {
                    Picker("Sprechpause", selection: Binding(get: { talk.pause }, set: { talk.setPause($0) })) {
                        ForEach(AssistantPauseSetting.allCases) { setting in Text(setting.title).tag(setting) }
                    }
                    .pickerStyle(.inline)
                    .labelsHidden()   // die Abschnittsüberschrift trägt die Beschriftung; sonst steht sie als eigene Zeile doppelt
                    .disabled(!profiles.isEverything)
                    .accessibilityIdentifier("assistantPausePicker")
                } header: {
                    Text("Sprechpause")
                } footer: {
                    Text("Wie lange ich warte, bevor ich antworte.")
                }

                Section {
                    Toggle("Beim Antworten zuhören", isOn: Binding(get: { talk.bargeIn }, set: { talk.setBargeIn($0) }))
                        .disabled(!profiles.isEverything)
                        .accessibilityIdentifier("assistantBargeInToggle")
                } footer: {
                    Text("Du kannst die Antwort mit deiner Stimme unterbrechen.")
                }

                Section {
                    Text(verbatim: latency.isEmpty ? "Noch keine Messwerte." : latency)
                        .font(.system(.footnote, design: .monospaced))
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .accessibilityIdentifier("assistantLatencyText")
                    Button("Zurücksetzen", role: .destructive) {
                        talk.resetLatency()
                        latency = talk.latencyText
                    }
                    .frame(minHeight: 44)
                    .accessibilityIdentifier("assistantLatencyReset")
                } header: {
                    Text("Messwerte")
                } footer: {
                    Text("Nur Zeiten und Zähler, keine Inhalte.")
                }
            }
            .navigationTitle("Optionen")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Fertig") { showOptions = false }.accessibilityIdentifier("assistantOptionsDone") }
            }
            .onAppear { latency = talk.latencyText }
            .sheet(item: $optionsEditor) { target in AssistantProfileEditorView(target: target, close: { optionsEditor = nil }) }
            .alert("Nicht möglich", isPresented: Binding(get: { optionsFailure != nil }, set: { if !$0 { optionsFailure = nil } })) {
                Button("OK", role: .cancel) {}
            } message: {
                Text(optionsFailure ?? "")
            }
        }
        .accessibilityIdentifier("assistantOptionsSheet")
    }

    /// Bei einem Assistenten außer „Alles“ sind Antwortstil, Sprechpause und „Beim Antworten zuhören“ seine Vorgaben: Die Optionen zeigen sie
    /// nur an. Der Knopf führt zum Editor (eigener Assistent) oder legt von der Vorlage eine eigene Kopie an, die sich bearbeiten lässt.
    private var assistantGivenSection: some View {
        let profile = profiles.active
        let template = AssistantProfiles.isTemplate(profile)
        return Section {
            Label("Vom Assistenten ‚\(profile.name)‘ vorgegeben.", systemImage: "person.crop.circle")
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier("assistantProfileGivenNote")
            Button(template ? "Als eigenen Assistenten kopieren" : "Assistent bearbeiten") {
                if template {
                    switch profiles.copy(profile) {
                    case .success(let copy): optionsEditor = AssistantEditorTarget(profile: copy)
                    case .failure(let error): optionsFailure = AssistantProfileProblem.sentence(for: error)
                    }
                } else {
                    optionsEditor = AssistantEditorTarget(profile: profile)
                }
            }
            .frame(minHeight: 44)
            .accessibilityIdentifier("assistantProfileGivenEdit")
        }
    }

    private var styleExplanation: String {
        switch talk.style {
        case .natural: "Antwortet frei in eigenen Worten. Quellen werden angezeigt, nicht vorgelesen."
        case .verbatim: "Liest wörtliche Auszüge aus deinen Inhalten vor."
        }
    }

    /// Dauerhafter KI-Hinweis im Stil „Natürlich“, schon vor der ersten Antwort sichtbar; bricht um. Bei sehr großer Schrift steht er
    /// ohne eigenen Rand als erste Zeile im scrollenden Inhalt (`embedded`), sonst fest unter der Kopfzeile.
    private func aiNoticeView(embedded: Bool) -> some View {
        Label("Antworten sind KI-erzeugt und frei formuliert. Sie können Fehler enthalten.", systemImage: "sparkles")
            .font(.footnote)
            .foregroundStyle(VoicePalette.secondaryText)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, embedded ? 0 : 16).padding(.vertical, embedded ? 0 : 8)
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("assistantAINotice")
    }

    /// Haltehinweis über der Bedienleiste: Die Antwort wartet, weil du noch sprichst (oder die Erkennung nachhinkt). Zeile mit Symbol
    /// und randlosen Knöpfen, keine Karte.
    private func holdBand(_ hold: AssistantHoldNotice) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Label(hold.text, systemImage: "hourglass")
                .font(.footnote)
                .fixedSize(horizontal: false, vertical: true)
            AssistantFlowLayout(spacing: 8) {
                if hold.offersRelease { holdButton("Antwort jetzt hören", identifier: "assistantHoldRelease") { talk.releaseHold() } }
                if hold.offersDiscard { holdButton("Verwerfen", identifier: "assistantHoldDiscard") { talk.discardHeldAnswer() } }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("assistantHoldNotice")
    }

    private func holdButton(_ title: String, identifier: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(.footnote.weight(.semibold))
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
                .frame(minHeight: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.borderless)
        .accessibilityLabel(title)
        .accessibilityIdentifier(identifier)
    }

    /// Nach den lokalen Modellen in den Einstellungen: ohne Modell neu prüfen (Download fertig, Systemmodell geladen).
    private func localModelsClosed() {
        gemmaReady = AssistantEngine.gemmaInstalled()
        if noModel { talk.resume() }
    }

    // MARK: Verknüpfte Inhalte (lva#557)

    /// Chip-Zeile unter der Kopfzeile: die Inhalte des Assistenten und die des Gesprächs. Ohne Kontexte keine Zeile.
    @ViewBuilder private var contextRow: some View {
        if !talk.contextChips.isEmpty {
            contextChipsView(embedded: false)
            Divider()
        }
    }

    /// Die Chips selbst; bei sehr großer Schrift als Teil des scrollenden Inhalts (`embedded`).
    @ViewBuilder private func contextChipsView(embedded: Bool) -> some View {
        let chips = talk.contextChips
        if !chips.isEmpty {
            AssistantContextChipsView(chips: chips, modeLine: talk.contextModeLine, embedded: embedded) { chip in
                talk.removeConversationContext(kind: chip.kind, id: chip.contextId)
            }
        }
    }

    /// Anhänge-Blatt: Bereiche, die der Assistent nutzen darf (freigegeben ∩ Assistent); die Inhalte des Assistenten stehen mit Haken, nicht änderbar.
    private var attachSheet: some View {
        let profile = profiles.isEverything ? nil : profiles.active
        let assistantContexts = profile.map { $0.effectiveContextMode == .all ? [] : $0.knowledge.contexts } ?? []
        return AssistantContextPickerView(
            title: "Inhalt anhängen",
            areas: talk.usableAreas,
            linked: talk.conversationContexts.contexts.compactMap { $0.context },
            locked: assistantContexts,
            showsOnlySwitch: true,
            onlyFromThese: talk.conversationContexts.onlyFromThese,
            done: { selection in
                talk.applyAttachment(selection)
                showAttach = false
            },
            cancel: { showAttach = false })
    }

    // MARK: Kopf

    /// Kopfzeile mit höchstens drei Zielen: Schließen (links), der Assistent als Titel-Menü (Mitte) und „Mehr“ (rechts). Anhängen, Modell,
    /// Bereiche und Optionen stehen im Menü „Mehr“; jede Funktion hat genau einen Weg. Bei sehr großer Schrift (Bedienungshilfen) weicht
    /// das Titel-Menü in die erste Zeile des scrollenden Inhalts aus; Schließen und „Mehr“ bleiben fest. Keine zweite Zeile.
    private var header: some View {
        HStack(spacing: 4) {
            closeButton
            Spacer(minLength: 0)
            if !accessible { assistantTitleMenu.layoutPriority(1) }
            Spacer(minLength: 0)
            optionsMenu
        }
        .padding(.horizontal, 8).padding(.top, 4)
        .padding(.horizontal, accessible ? 4 : 0).padding(.bottom, accessible ? 4 : 0)
        .alert(switchingProfile.map { "Mit ‚\($0.name)‘ beginnt ein neues Gespräch." } ?? "",
               isPresented: Binding(get: { switchingProfile != nil }, set: { if !$0 { switchingProfile = nil } }),
               presenting: switchingProfile) { profile in
            Button("Abbrechen", role: .cancel) {}
            Button("Wechseln") { talk.selectAssistant(profile.id) }
        } message: { _ in
            Text("Der bisherige Verlauf wird gelöscht.")
        }
    }

    private var closeButton: some View {
        Button(action: close) {
            // Das Symbol wächst nicht über die 44-pt-Fläche hinaus (bei AX5 sonst ohne Randabstand); groß zeigt es der Large Content Viewer.
            Image(systemName: "xmark").font(.body.weight(.semibold)).dynamicTypeSize(...DynamicTypeSize.xxxLarge)
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .accessibilityLabel("Schließen")
        .accessibilityHint("Beendet das Gespräch")
        .accessibilityShowsLargeContentViewer { Label("Schließen", systemImage: "xmark") }
        .accessibilityIdentifier("assistantClose")
    }

    /// Titel-Menü (lva#556, Sprechen-Redesign P1): Name des Assistenten und Pfeil, mindestens 44 pt hoch; VoiceOver liest „Assistent: <Name>“.
    /// Das Menü wechselt den Assistenten (Häkchen am aktiven) und führt zu „Assistenten verwalten …“ (Blatt „Assistenten“ mit Editor).
    /// In der Kopfzeile eine Zeile, gekürzt erst, wenn die Breite nicht reicht; im scrollenden Inhalt bricht der Name um.
    private var assistantTitleMenu: some View {
        let name = profiles.active.name
        return Menu {
            assistantChoices
        } label: {
            assistantTitleLabel(name)
        }
        .accessibilityLabel("Assistent: \(name)")
        .accessibilityHint("Wechselt den Assistenten oder öffnet die Verwaltung")
        .accessibilityIdentifier("assistantProfileChip")
    }

    private func assistantTitleLabel(_ name: String) -> some View {
        HStack(spacing: 4) {
            if accessible { Image(systemName: "person.crop.circle").font(.body).accessibilityHidden(true) }
            Text(name)
                .font(.headline)
                .lineLimit(accessible ? nil : 1)
                .truncationMode(.tail)
                .fixedSize(horizontal: false, vertical: accessible)
                .multilineTextAlignment(.leading)
            Image(systemName: "chevron.down").font(.caption.weight(.semibold)).accessibilityHidden(true)
            if accessible { Spacer(minLength: 0) }
        }
        .foregroundStyle(VoicePalette.text)
        .padding(.horizontal, 8).padding(.vertical, accessible ? 8 : 0)
        .frame(minWidth: 44, maxWidth: accessible ? .infinity : nil, minHeight: 44, alignment: .leading)
        .contentShape(Rectangle())
    }

    /// Inhalt des Titel-Menüs: eigene Assistenten, Vorlagen, dann „Assistenten verwalten …“.
    @ViewBuilder private var assistantChoices: some View {
        if !profiles.own.isEmpty {
            Section("Eigene") {
                ForEach(profiles.own, id: \.id) { profile in assistantChoice(profile) }
            }
        }
        Section("Vorlagen") {
            ForEach(profiles.templates, id: \.id) { profile in assistantChoice(profile) }
        }
        Section {
            Button("Assistenten verwalten …", systemImage: "person.2") { showProfiles = true }
                .accessibilityIdentifier("assistantProfilesManage")
        }
    }

    private func assistantChoice(_ profile: AssistantProfile) -> some View {
        let active = profile.id == profiles.active.id
        return Button { pickAssistant(profile) } label: {
            Label(profile.name, systemImage: active ? "checkmark" : "person.crop.circle")
        }
        .accessibilityAddTraits(active ? .isSelected : [])
    }

    /// Wie im Blatt „Assistenten“: Der aktive bleibt; läuft schon ein Gespräch, fragt eine Rückfrage, weil der Verlauf gelöscht wird.
    private func pickAssistant(_ profile: AssistantProfile) {
        guard profile.id != profiles.active.id else { return }
        if talk.hasConversation { switchingProfile = profile } else { talk.selectAssistant(profile.id) }
    }

    /// Untermenü „Modell“ im Menü „Mehr“; die einzige Modellwahl. Der Titel nennt das aktuelle Modell, die Art (Lokal/Cloud) steht
    /// zusätzlich immer in der Zustandszeile.
    private var modelSubmenu: some View {
        Menu {
            modelChoices
        } label: {
            Label("Modell: \(talk.modelLabel)", systemImage: talk.isCloud ? "cloud" : "cpu")
        }
        .disabled(talk.loading)
        .accessibilityIdentifier("assistantModel")
    }

    /// Die Modellwahl, EINE Implementierung: im Untermenü „Modell“, im Knopf „Modell auswählen“ (ohne Modell), im Hinweis und in den
    /// Vorschlägen ohne Modell. Erste Zeile nennt die aktuelle Wahl (nicht anklickbar), das Häkchen markiert sie ebenfalls.
    @ViewBuilder private var modelChoices: some View {
        Section {
            Button("Aktuell: \(talk.modelLabel) · \(talk.isCloud ? "Cloud" : "lokal")") {}
                .disabled(true)
                .accessibilityIdentifier("assistantModelCurrent")
        }
        Section("Lokal") {
            choice("Apple-Systemmodell", .apple, icon: "cpu")
            if gemmaReady || talk.selectedChoice == .gemma { choice("Gemma 4 E2B", .gemma, icon: "cpu") }
            Button("Lokale Modelle …", systemImage: "arrow.down.circle") { showLocalModels = true }
                .accessibilityIdentifier("assistantModelLocal")
        }
        if !relays.models.isEmpty {
            Section("Cloud · über deinen PC ‚\(relays.desktopName)‘") {
                ForEach(relays.models) { info in choice(info.label, .relay(info.id), icon: "cloud") }
            }
        }
        Section("Eigener Endpunkt") {
            if let endpoint = endpoints.endpoint {
                choice(endpoint.label, .endpoint, icon: endpoints.isCloud ? "cloud" : "network")
            }
            Button("Eigener Endpunkt …", systemImage: "slider.horizontal.3") {
                endpointBefore = endpoints.endpoint
                showEndpoint = true
            }
        }
    }

    private func choice(_ title: String, _ value: AssistantModelChoice, icon: String) -> some View {
        Button { talk.selectModel(value) } label: {
            Label(title, systemImage: talk.selectedChoice == value ? "checkmark" : icon)
        }
    }

    private var areaTitle: String { talk.isCloud ? "Bereiche für Cloud-Modelle" : "Bereiche für lokale Modelle" }

    /// Untermenü „Bereiche“ im Menü „Mehr“; die Titel sind kurz („Bücher“, „Ablage“ …), ein Menü schneidet sie nicht ab.
    private var areasSubmenu: some View {
        Menu {
            areaToggles
        } label: {
            Label("Bereiche", systemImage: "square.stack.3d.up")
        }
        .accessibilityIdentifier("assistantAreas")
    }

    /// Die Schalter der Bereiche, EINE Implementierung: im Untermenü „Bereiche“ und im Hinweis „Bereiche öffnen“.
    @ViewBuilder private var areaToggles: some View {
        Section(areaTitle) {
            ForEach(AssistantArea.allCases, id: \.self) { area in
                Toggle(AssistantAreaSettings.title(area),
                       isOn: Binding(get: { talk.areas.contains(area) }, set: { _ in talk.toggleArea(area) }))
            }
        }
    }

    /// Menü „Mehr“: Gespräch, Inhalte, Modell, Bereiche, dann die Optionen (Schalter mit Erklärung stehen im Blatt „Optionen“, weil ein
    /// Menü lange Beschriftungen abschneidet).
    private var optionsMenu: some View {
        Menu {
            Section {
                Button("Neues Gespräch", systemImage: "arrow.counterclockwise", role: .destructive) { talk.newConversation() }
                Button("Inhalt anhängen …", systemImage: "paperclip") { showAttach = true }
                    .accessibilityIdentifier("assistantContextAttach")
            }
            Section {
                modelSubmenu
                areasSubmenu
            }
            Section {
                Button("Optionen …", systemImage: "slider.horizontal.3") {
                    latency = talk.latencyText
                    showOptions = true
                }
                .accessibilityIdentifier("assistantOptions")
            }
        } label: {
            Image(systemName: "ellipsis.circle").font(.title3).dynamicTypeSize(...DynamicTypeSize.xxxLarge)
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .accessibilityLabel("Mehr")
        .accessibilityHint("Neues Gespräch, Inhalt anhängen, Modell, Bereiche, Optionen")
        .accessibilityShowsLargeContentViewer { Label("Mehr", systemImage: "ellipsis.circle") }
        .accessibilityIdentifier("assistantMenu")
    }

    // MARK: Verlauf

    /// Mindestens ein wörtlicher Auszug ist sichtbar (ein Beitrag mit Zitat im Verlauf oder in der laufenden Antwort, auch in den
    /// Beispielrunden): Nur dann steht der feste Hinweissatz. Er hängt nicht an der Sendefähigkeit (`canSend`): Ohne Sitzung
    /// (`--assistant-no-model`) zeigt die Beispielrunde ihre Auszüge ebenfalls mit dem Satz.
    private var showsExcerpt: Bool {
        talk.turns.contains { $0.parts.contains { $0.quote && $0.isMarked } } || talk.liveParts.contains { $0.quote && $0.isMarked }
    }

    private static let currentID = "aktuell"
    private static let liveLineID = "live"
    private static let thinkingID = "denken"
    private static let backgroundID = "hintergrund"
    private static func turnID(_ index: Int) -> String { "beitrag-\(index)" }

    private var showsIntro: Bool {
        talk.turns.isEmpty && talk.currentUser == nil && talk.liveUser.isEmpty && !talk.loading
    }

    private var content: some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    if accessible {
                        assistantTitleMenu
                        contextChipsView(embedded: true)
                        if talk.style == .natural { aiNoticeView(embedded: true) }
                        stateBlock
                    }
                    if let progress = talk.preparing { preparing(progress) }
                    if let alert = talk.releaseAlert { noticeView(alert, identifier: "assistantReleaseNotice") }
                    if let notice = talk.notice { noticeView(notice) }
                    if showsExcerpt { excerptNotice }
                    if hub.skipped > 0 {
                        Label("Wegen der Speichergrenze fehlen \(hub.skipped) Bücher oder Besprechungen im Gespräch.", systemImage: "exclamationmark.circle")
                            .font(.footnote).foregroundStyle(VoicePalette.secondaryText)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if showsIntro { intro }
                    if let greeting = talk.greeting { greetingBubble(greeting) }
                    ForEach(Array(talk.turns.enumerated()), id: \.offset) { index, turn in turnView(turn).id(Self.turnID(index)) }
                    backgroundExchange.id(Self.backgroundID)
                    currentExchange.id(Self.currentID)
                    thinkingRow.id(Self.thinkingID)
                    liveUserLine.id(Self.liveLineID)
                }
                .padding(16)
            }
            .scrollDismissesKeyboard(.interactively)
            // Der ANFANG des letzten Austauschs liegt oben im sichtbaren Bereich (beim Öffnen, bei einer neuen Frage, wenn eine Antwort
            // in den Verlauf kommt), nie ihr Ende. Beim Wachsen der Antwort, beim Wechsel des Zustands und beim Einblenden der Tastatur
            // wird nicht gescrollt: Wer gerade liest, wird nicht zurückgeworfen.
            .onAppear { scrollToLastExchange(proxy, animated: false) }
            .onChange(of: talk.turns.count) { _, _ in scrollToLastExchange(proxy, animated: true) }
            .onChange(of: talk.currentUser) { _, user in
                if user != nil { thinkingOpen = false }
                scrollToLastExchange(proxy, animated: true)
            }
            .onChange(of: talk.backgroundTurn) { _, _ in scrollToLastExchange(proxy, animated: true) }
            .onChange(of: talk.thinking) { _, _ in
                if thinkingOpen { jump(proxy, to: Self.thinkingID, anchor: .bottom, animated: false) }
            }
            .onChange(of: talk.liveUser) { _, text in
                if !text.isEmpty { jump(proxy, to: Self.liveLineID, anchor: .bottom, animated: false) }
            }
        }
    }

    /// Die laufende Frage, sonst der letzte Beitrag des Verlaufs, mit seinem Anfang oben.
    private func scrollToLastExchange(_ proxy: ScrollViewProxy, animated: Bool) {
        if talk.currentUser != nil {
            jump(proxy, to: Self.currentID, anchor: .top, animated: animated)
        } else if let last = talk.turns.indices.last {
            jump(proxy, to: Self.turnID(last), anchor: .top, animated: animated)
        }
    }

    private func jump(_ proxy: ScrollViewProxy, to id: String, anchor: UnitPoint, animated: Bool) {
        if animated, !reduceMotion {
            withAnimation { proxy.scrollTo(id, anchor: anchor) }
        } else {
            proxy.scrollTo(id, anchor: anchor)
        }
    }

    private func preparing(_ progress: AssistantSources.Progress) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("Inhalte werden vorbereitet (\(progress.done) von \(progress.total))").font(.footnote)
                .foregroundStyle(VoicePalette.secondaryText)
            ProgressView(value: Double(min(progress.done, progress.total)), total: Double(max(progress.total, 1)))
                .tint(VoicePalette.secondaryText)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }

    /// Hinweis als Zeile: Symbol, Text, darunter randlose Knöpfe (mindestens 44 pt hoch). Keine Kartenfläche.
    private func noticeView(_ notice: AssistantNotice, identifier: String = "assistantNotice") -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Label(notice.text, systemImage: "info.circle")
                .font(.footnote)
                .fixedSize(horizontal: false, vertical: true)
            if let detail = notice.detail {
                Text(detail)
                    .font(.footnote).foregroundStyle(VoicePalette.secondaryText)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if notice.action != nil || notice.secondary != nil {
                AssistantFlowLayout(spacing: 8) {
                    if let action = notice.action { noticeButton(action) }
                    if let secondary = notice.secondary { noticeButton(secondary) }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(identifier)
    }

    /// Die Mindesthöhe von 44 pt steht IM Label: Die ganze Fläche des Knopfes trifft, nicht nur der Text; ein `frame` um den
    /// Knopf herum machte nur den Rand höher, nicht die Tippfläche.
    /// „Modell auswählen“ und „Bereiche öffnen“ öffnen dieselben Menüs wie „Mehr“ (eine Implementierung, kein eigenes Blatt).
    @ViewBuilder private func noticeButton(_ action: AssistantNotice.Action) -> some View {
        switch action {
        case .chooseModel:
            Menu { modelChoices } label: { noticeLabel(action) }
                .buttonStyle(.borderless)
                .accessibilityLabel(actionTitle(action))
                .accessibilityIdentifier(actionIdentifier(action))
        case .openAreas:
            Menu { areaToggles } label: { noticeLabel(action) }
                .buttonStyle(.borderless)
                .accessibilityLabel(actionTitle(action))
                .accessibilityIdentifier(actionIdentifier(action))
        default:
            Button { perform(action) } label: { noticeLabel(action) }
                .buttonStyle(.borderless)
                .accessibilityIdentifier(actionIdentifier(action))
        }
    }

    private func noticeLabel(_ action: AssistantNotice.Action) -> some View {
        Text(actionTitle(action))
            .font(.footnote.weight(.semibold))
            .foregroundStyle(VoicePalette.text)
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
            .frame(minHeight: 44)
            .contentShape(Rectangle())
    }

    private func actionTitle(_ action: AssistantNotice.Action) -> String {
        switch action {
        case .retrySend: "Erneut senden"
        case .resume: "Weiter"
        case .retryStart, .retryAudit: "Erneut versuchen"
        case .retryRelease: "Erneut sichern"
        case .chooseModel: "Modell auswählen"
        case .openLocalModels: "Lokale Modelle öffnen"
        case .openAreas: "Bereiche öffnen"
        }
    }

    private func actionIdentifier(_ action: AssistantNotice.Action) -> String {
        switch action {
        case .retrySend: "assistantNoticeRetrySend"
        case .resume: "assistantNoticeResume"
        case .retryStart: "assistantNoticeRetryStart"
        case .retryAudit: "assistantNoticeRetryAudit"
        case .retryRelease: "assistantNoticeRetryRelease"
        case .chooseModel: "assistantNoticeChooseModel"
        case .openLocalModels: "assistantNoticeLocalModels"
        case .openAreas: "assistantNoticeOpenAreas"
        }
    }

    /// „Sprich einfach los“ nur mit geladenem Modell. Ohne Modell steht dort der Weg zur Modellwahl (Karte und Knopf „Modell
    /// auswählen“), nicht eine Einladung, die ins Leere liefe.
    private var intro: some View {
        VStack(alignment: .leading, spacing: 10) {
            if talk.canSend {
                Text("Sprich einfach los").font(.title3.weight(.semibold))
                Text("Ich antworte aus deinen Büchern, Besprechungen, Notizen und der Ablage, je nachdem, was du im Menü zulässt. "
                     + (talk.bargeIn ? "Du kannst mich jederzeit unterbrechen." : "Während ich antworte, höre ich nicht zu."))
                    .font(.subheadline).foregroundStyle(VoicePalette.secondaryText)
            } else {
                Text("Zuerst ein Modell wählen").font(.title3.weight(.semibold))
                Text("Ohne Modell kann ich nicht antworten. Wähle eines über die Karte oben oder den Knopf „Modell auswählen“.")
                    .font(.subheadline).foregroundStyle(VoicePalette.secondaryText)
            }
            // Ohne Modell führt ein Vorschlag nicht zur Antwort, sondern zuerst zur Modellwahl: Das steht hier, nicht erst im Hinweis des Knopfes.
            Text(talk.canSend ? "Oder tippe auf einen Vorschlag" : "Ein Vorschlag öffnet zuerst die Modellauswahl")
                .font(.footnote).foregroundStyle(VoicePalette.secondaryText)
                .fixedSize(horizontal: false, vertical: true).padding(.top, 4)
            ForEach(["Was wurde in der letzten Besprechung entschieden?", "Worum geht es in meinem aktuellen Buch?",
                     "Was habe ich zuletzt in meinen Notizen festgehalten?"], id: \.self) { text in suggestion(text) }
        }
    }

    /// Vorschlag zum Antippen als Listenzeile (keine Karte): Text, Pfeil, Trennlinie darunter; normaler Textkontrast (nicht ausgegraut,
    /// auch ohne Modell). Ohne Modell
    /// öffnet das Antippen die Modellwahl (dasselbe Menü wie „Mehr“ › „Modell“).
    @ViewBuilder private func suggestion(_ text: String) -> some View {
        if talk.canSend {
            Button { talk.send(text: text) } label: { suggestionLabel(text) }
                .buttonStyle(.plain)
                .accessibilityHint("Stellt diese Frage")
        } else {
            Menu { modelChoices } label: { suggestionLabel(text) }
                .buttonStyle(.plain)
                .accessibilityLabel(text)
                .accessibilityHint("Kein Modell bereit. Öffnet die Modellauswahl")
        }
    }

    private func suggestionLabel(_ text: String) -> some View {
        HStack(spacing: 10) {
            Text(text).font(.subheadline).foregroundStyle(VoicePalette.text).multilineTextAlignment(.leading)
            Spacer(minLength: 4)
            Image(systemName: "arrow.up.right.circle").font(.body).foregroundStyle(VoicePalette.secondaryText).accessibilityHidden(true)
        }
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
        .overlay(alignment: .bottom) { Divider() }
        .contentShape(Rectangle())
    }

    // MARK: Blasen

    /// Ein beendeter Beitrag: nur, was der Kern zeigen lässt (`displayedParts`: jede Einheit mit vollständiger Marke, sonst nichts,
    /// kein Rückfall auf den bloßen Text). Eine Unterbrechung steht als eigene Zeile unter dem Beitrag, nie im Text der Einheiten.
    @ViewBuilder private func turnView(_ turn: AssistantTurn) -> some View {
        let parts = turn.displayedParts
        if !parts.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                userBubble(turn.user)
                assistantBubble(parts: parts, interrupted: turn.interrupted, sources: turn.sources)
            }
        }
    }

    /// Die Begrüßung des Assistenten am Anfang des Gesprächs: ein Beitrag der KI mit der Kennzeichnung „Begrüßung“ (nicht „Frei formuliert“),
    /// nie im Verlauf und nie im Prompt.
    private func greetingBubble(_ text: String) -> some View {
        let part = AssistantTurnPart(text: text, unsourced: false, note: AssistantTurnPart.greetingNote)
        return HStack(spacing: 0) {
            partView(part)
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("assistantProfileGreetingBubble")
            Spacer(minLength: 24)
        }
    }

    private func userBubble(_ text: String) -> some View {
        HStack(spacing: 0) {
            Spacer(minLength: 48)
            Text(text)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, 12).padding(.vertical, 8)
                .background(AssistantColors.userBubble, in: RoundedRectangle(cornerRadius: 16))
                .foregroundStyle(VoicePalette.text)
                .accessibilityLabel("Du: \(text)")
        }
    }

    /// Marke je Ausgabeeinheit: Jede Einheit trägt ihre Quellzeile (Zitat, ein ganzer Quellblock) oder ihre Kennzeichnung (feste Antwort,
    /// Bestandsangabe); eine gesammelte Quellenliste unter der Antwort gibt es nicht. Ist die Antwort unterbrochen, steht das
    /// als eigene Zeile unter den Einheiten (Text und VoiceOver), nicht als „ …“ im Text der letzten Einheit. Ruhiger Text ohne
    /// Kartenfläche (P3); die Kennzeichnung je Einheit bleibt.
    private func assistantBubble(parts: [AssistantTurnPart], interrupted: Bool, sources: [AssistantPassage] = []) -> some View {
        HStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(Array(parts.enumerated()), id: \.offset) { _, part in partView(part) }
                if parts.contains(where: { $0.note == AssistantTurnPart.summaryNote }), !sources.isEmpty { sourceList(sources) }
                if interrupted { interruptedMark }
            }
            .accessibilityElement(children: .contain)
            .accessibilityLabel(interrupted ? "Antwort, unterbrochen" : "Antwort")
            Spacer(minLength: 24)
        }
    }

    /// Die Unterbrechung als eigene Zeile unter dem Beitrag: Symbol und Text („unterbrochen“, nicht nur Farbe), umbrechend. Der
    /// Auszug darüber bleibt unverändert; was nicht ganz gesprochen wurde, steht nicht im Beitrag.
    private var interruptedMark: some View {
        Label("Antwort unterbrochen", systemImage: "pause.circle")
            .font(.caption.weight(.semibold))
            .foregroundStyle(VoicePalette.secondaryText)
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityLabel("Antwort unterbrochen")
            .accessibilityIdentifier("assistantInterruptedMark")
    }

    /// Eine Ausgabeeinheit mit ihrer Marke: ein Zitat (Quellzeile) oder ein Satz mit Kennzeichnung (feste Antwort, Bestandsangabe,
    /// „Ohne Quelle“). Eine Einheit ohne vollständige Marke (`isMarked`) zeigt die Ansicht nie, auch nicht als einfachen Text.
    @ViewBuilder private func partView(_ part: AssistantTurnPart) -> some View {
        if !part.isMarked {
            EmptyView()
        } else if part.quote, let source = part.source {
            quoteBlock(part, source: source)
        } else if part.isFreeform, let note = part.note {
            freeformBlock(part.text, note: note)
        } else if let note = part.note {
            markedBlock(part.text, note: note)
        } else if part.unsourced {
            unsourcedBlock(part.text)
        }
    }

    /// Wörtlicher Auszug (ein ganzer gespeicherter Block): in Anführungszeichen, mit Balken und der Quellzeile darunter („Wörtlicher
    /// Auszug aus Beispielbuch · S. 12“, Text, nicht nur Farbe). Der Block wird buchstabengleich gezeigt, Zeilenumbrüche
    /// inklusive: kein Markdown (Sternchen, Unterstriche oder Zeilenumbrüche des Auszugs blieben sonst nicht erhalten). Die
    /// Quellzeile ist nicht optional: Ein Zitat ohne gespeicherte Quellzeile (älterer Beitrag) wird nicht gezeigt, siehe
    /// `partView`, und nie mit einer erfundenen Quelle ergänzt.
    private func quoteBlock(_ part: AssistantTurnPart, source: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(verbatim: "„" + part.text + "“")
                .font(.body)
                .fixedSize(horizontal: false, vertical: true)
            Text(source)
                .font(.caption.weight(.semibold))
                .foregroundStyle(VoicePalette.secondaryText)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.leading, 12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay(alignment: .leading) {
            RoundedRectangle(cornerRadius: 1.5).fill(AssistantColors.accent).frame(width: 3)
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("\(source): \(part.text)")
    }

    /// Feste Erklärung: Antworten sind wörtliche Auszüge und können unvollständig sein. Steht im Hinweisbereich über dem Verlauf.
    private var excerptNotice: some View {
        Text(AssistantGrounding.excerptNotice)
            .font(.footnote)
            .foregroundStyle(VoicePalette.secondaryText)
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityIdentifier("assistantExcerptNotice")
    }

    /// Frei formulierte Antwort (Stil „Natürlich“): Text und der Hinweis des Kerns darunter, ohne Balken. Die Quellen einer
    /// Zusammenfassung stehen gesammelt unter der Blase (`sourceList`), nie im Text.
    private func freeformBlock(_ text: String, note: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            VoiceMarkdown(text: text)
            Label(note, systemImage: "sparkles")
                .font(.caption.weight(.semibold))
                .foregroundStyle(VoicePalette.secondaryText)
                .fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
        .accessibilityLabel("\(note): \(text)")
    }

    /// Quellen einer zusammengefassten Antwort: nur angezeigt, nie vorgelesen; Quellzeile wie bei einem Zitat, aber ohne Auszug.
    private func sourceList(_ sources: [AssistantPassage]) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text("Quellen").font(.caption.weight(.semibold)).foregroundStyle(VoicePalette.secondaryText)
            ForEach(Array(sources.enumerated()), id: \.offset) { _, passage in
                Text(passage.excerptSource)
                    .font(.caption).foregroundStyle(VoicePalette.secondaryText)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("assistantSources")
    }

    /// Satz, der keine Aussage über deine Inhalte macht und deshalb keine Quellzeile hat (feste Antwort des Systems,
    /// Bestandsangabe): eigene, sichtbar andere Marke statt einer Quelle. Kein Zitat (keine Anführungszeichen), gedämpfter
    /// Balken, die Kennzeichnung als Text (auch für VoiceOver).
    private func markedBlock(_ text: String, note: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            VoiceMarkdown(text: text)
            Label(note, systemImage: "info.circle")
                .font(.caption.weight(.semibold))
                .foregroundStyle(VoicePalette.secondaryText)
        }
        .padding(.leading, 12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay(alignment: .leading) {
            RoundedRectangle(cornerRadius: 1.5).fill(VoicePalette.secondaryText).frame(width: 3)
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("\(note): \(text)")
    }

    /// Abschnitt mit der Kennzeichnung „Ohne Quelle“ (nur bei freigeschalteter Funktion; der Kern filtert sonst schon beim Laden):
    /// Kennzeichnung als Text (auch für VoiceOver) und Balken, nicht nur Farbe.
    private func unsourcedBlock(_ text: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Label("Ohne Quelle", systemImage: "questionmark.circle")
                .font(.caption.weight(.semibold))
                .foregroundStyle(VoicePalette.secondaryText)
            VoiceMarkdown(text: text)
        }
        .padding(.leading, 12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay(alignment: .leading) {
            RoundedRectangle(cornerRadius: 1.5).fill(VoicePalette.secondaryText).frame(width: 3)
        }
        .accessibilityElement(children: .combine)
    }

    /// Die Frage, deren Suche im Hintergrund läuft: wie ein abgeschlossener Beitrag (Nutzerblase, KI-Blase nur mit gesprochenem
    /// Zwischensatz). Steht nach den fertigen Beiträgen und vor der laufenden Runde, weil sie zuerst gestellt wurde.
    @ViewBuilder private var backgroundExchange: some View {
        if let background = talk.backgroundTurn {
            let parts = AssistantTurnPart.displayed(background.parts)
            VStack(alignment: .leading, spacing: 10) {
                userBubble(background.user)
                if !parts.isEmpty { assistantBubble(parts: parts, interrupted: false) }
            }
        }
    }

    /// Die laufende Anfrage, deren Antwort noch nicht im Verlauf steht. Die laufende Antwort zeigt nur Einheiten mit vollständiger
    /// Marke (`AssistantTurnPart.displayed`); ohne eine solche steht noch keine Antwort da (kein Rückfall auf rohen Text).
    @ViewBuilder private var currentExchange: some View {
        if let user = talk.currentUser {
            let live = AssistantTurnPart.displayed(talk.liveParts)
            VStack(alignment: .leading, spacing: 10) {
                userBubble(user)
                if !live.isEmpty {
                    assistantBubble(parts: live, interrupted: false)
                        .accessibilityAddTraits(.updatesFrequently)
                } else if talk.phase == .thinking, talk.thinking == nil {
                    // Genau EINE Denk-Anzeige: hier nur, solange kein Denkprozess gestreamt wird (sonst `thinkingRow`). Kein Spinner.
                    thinkingLabel(active: true)
                        .frame(minHeight: 44, alignment: .leading)
                        .accessibilityElement(children: .ignore)
                        .accessibilityLabel("Antwort wird erstellt")
                        .accessibilityIdentifier("assistantThinkingPending")
                }
            }
        }
    }

    /// Denkanzeige unter der letzten KI-Nachricht (bzw. unter der laufenden Antwort): graue Zeile ohne Blase; Tippen klappt den
    /// gestreamten Denkprozess auf. Feste Sätze des Sprechers stehen hier nie.
    @ViewBuilder private var thinkingRow: some View {
        if let thinking = talk.thinking, thinking.active || !thinking.steps.isEmpty || !thinking.draft.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                Button {
                    thinkingOpen.toggle()
                } label: {
                    HStack(spacing: 6) {
                        thinkingLabel(active: thinking.active)
                        Image(systemName: thinkingOpen ? "chevron.up" : "chevron.down").font(.caption2)
                            .foregroundStyle(VoicePalette.secondaryText).accessibilityHidden(true)
                    }
                    .frame(minHeight: 44, alignment: .leading)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(thinkingOpen ? "Denkprozess ausblenden" : "Denkprozess anzeigen")
                .accessibilityValue(thinking.steps.last ?? "")
                .accessibilityIdentifier("assistantThinkingToggle")
                if thinkingOpen { thinkingDetail(thinking) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            // Behälter bleibt durchlässig: sonst überdeckt sein Bezeichner den des Knopfs, und UI-Tests finden den Umschalter nicht.
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("assistantThinking")
        }
    }

    /// Die graue, animierte Denk-Anzeige (drei Punkte und „Denkt nach“), EINE Implementierung für die laufende Anfrage und den
    /// gestreamten Denkprozess. Keine Floskel, kein Spinner; bei „Bewegung reduzieren“ stehen die Punkte still.
    private func thinkingLabel(active: Bool) -> some View {
        HStack(spacing: 6) {
            if active {
                AssistantThinkingDots(reduceMotion: reduceMotion)
                Text("Denkt nach")
            } else {
                Text("Denkprozess")
            }
        }
        .font(.footnote)
        .foregroundStyle(VoicePalette.secondaryText)
    }

    private func thinkingDetail(_ thinking: AssistantThinking) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(Array(thinking.steps.enumerated()), id: \.offset) { _, step in
                Text(verbatim: step).font(.caption)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if !thinking.draft.isEmpty {
                Text(verbatim: thinking.draft).font(.caption)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.top, thinking.steps.isEmpty ? 0 : 4)
            }
        }
        .foregroundStyle(VoicePalette.secondaryText)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.leading, 12)
        .accessibilityElement(children: .combine)
    }

    /// Erkannter Text der laufenden Äußerung (vorläufiger Teil gedämpft; bei „Ergänzen“ mit dem Anfang davor).
    @ViewBuilder private var liveUserLine: some View {
        if !talk.liveUser.isEmpty {
            let stable = [talk.mergePrefix, talk.liveStable].filter { !$0.isEmpty }.joined(separator: " ")
            HStack(spacing: 0) {
                Spacer(minLength: 48)
                Text(Self.live(stable: stable, volatile: talk.liveVolatile))
                    .padding(.horizontal, 12).padding(.vertical, 8)
                    .overlay(RoundedRectangle(cornerRadius: 16).stroke(AssistantColors.accent, lineWidth: 1.5))
                    .accessibilityLabel("Erkannter Text: \(talk.liveUser)")
                    .accessibilityAddTraits(.updatesFrequently)
            }
        }
    }

    private static func live(stable: String, volatile: String) -> AttributedString {
        var a = AttributedString(stable)
        var b = AttributedString((stable.isEmpty || volatile.isEmpty ? "" : " ") + volatile)
        b[AttributeScopes.SwiftUIAttributes.ForegroundColorAttribute.self] = VoicePalette.secondaryText
        a.append(b)
        return a
    }

    // MARK: Unten

    /// Sprechfläche: eine Zustandszeile über dem großen Ring mit zwei Seitenknöpfen (Tastatur links, Beenden rechts). Bei sehr großer
    /// Schrift steht die Zustandszeile im Inhalt, der scrollt; Ring und Seitenknöpfe bleiben in EINER Zeile, ihre Beschriftungen wachsen
    /// höchstens bis AX1 (`controlsTypeCap`), groß zeigt sie der Large Content Viewer. So behält der Verlauf auch bei AX5 mindestens die
    /// halbe Höhe (lva#1096: vorher ab rund 56 % Sprechfläche).
    private var bottom: some View {
        VStack(spacing: 12) {
            if let hold = talk.holdNotice { holdBand(hold) }
            if !accessible { stateBlock }
            if typing { composer }
            Group {
                if noModel { noModelControls } else { controls }
            }
            .dynamicTypeSize(...Self.controlsTypeCap)
        }
        .padding(.horizontal, 16).padding(.vertical, 10)
        .background(.bar)
        .onChange(of: ringTitle) { _, title in announceRing(title) }
    }

    private var stateText: String {
        #if DEBUG
        if AssistantController.demoQuote { return "Beispielansicht" }
        #endif
        if talk.loading { return "Wird gestartet …" }
        guard talk.running else { return talk.canSend ? "Tippe zum Sprechen" : "Kein Modell bereit" }
        if talk.muted, talk.phase == .listening || talk.phase == .hearing { return "Stumm – ich höre nicht zu" }
        switch talk.phase {
        case .idle: return "Angehalten"
        case .listening: return "Ich höre zu"
        case .hearing: return "Du sprichst"
        case .thinking: return "Denkt nach"
        case .speaking: return talk.bargeIn ? "Sprich, um zu unterbrechen" : "Antwortet"
        }
    }

    /// Woher die Antwort kommt: Cloud steht immer sichtbar in der Zustandszeile. Ohne Modell gibt es nichts zu sagen.
    private var kindText: String? {
        guard talk.canSend else { return nil }
        return talk.isCloud ? "Cloud" : "Lokal"
    }

    /// Die eine Zustandszeile über dem Ring, zugleich ihr VoiceOver-Text.
    private var statusLine: String {
        [stateText, kindText].compactMap { $0 }.joined(separator: " · ")
    }

    /// Zustandszeile: Text bricht um, nichts wird abgeschnitten (kein `lineLimit`). Bei sehr großer Schrift steht sie im
    /// scrollenden Inhalt.
    private var stateBlock: some View {
        VStack(spacing: 2) {
            Text(statusLine).font(.subheadline.weight(.semibold)).multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
            #if DEBUG
            if let ms = talk.firstSoundMs {
                Text("Erster Ton nach \(ms) ms").font(.caption2).foregroundStyle(VoicePalette.secondaryText)
            }
            #endif
        }
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(statusLine)
        .accessibilityIdentifier("assistantState")
    }

    /// Obergrenze der Schrift in der Bedienleiste (Ring, Seitenknöpfe, „Modell auswählen“); alle tragen den Large Content Viewer.
    private static let controlsTypeCap = DynamicTypeSize.accessibility1

    private var composer: some View {
        HStack(spacing: 8) {
            TextField("Nachricht eingeben", text: $draft, axis: .vertical)
                .lineLimit(1...(accessible ? 2 : 4))
                .textFieldStyle(.roundedBorder)
                .focused($fieldFocused)
                .submitLabel(.send)
                .onSubmit { sendDraft() }
                .frame(minHeight: 44)
                .accessibilityIdentifier("assistantField")
            Button { sendDraft() } label: {
                Image(systemName: "arrow.up.circle.fill").font(.title).frame(width: 44, height: 44)
            }
            .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !talk.canSend)
            .accessibilityLabel("Senden")
            .accessibilityIdentifier("assistantSend")
        }
    }

    /// Ohne Modell: Hauptknopf „Modell auswählen“ statt des Rings (Zuhören ginge ins Leere). Er öffnet dasselbe Menü wie
    /// „Mehr“ › „Modell“. Immer eine Zeile neben „Beenden“ (lva#1096: bei AX5 untereinander rund ein Drittel des Bildschirms).
    private var noModelControls: some View {
        HStack(alignment: .top, spacing: 12) {
            Menu { modelChoices } label: { chooseModelLabel }
                .buttonStyle(.plain)
                .disabled(talk.loading)
                .accessibilityLabel("Modell auswählen")
                .accessibilityHint("Öffnet die Liste der Modelle")
                .accessibilityIdentifier("assistantChooseModel")
                .accessibilityShowsLargeContentViewer { Label("Modell auswählen", systemImage: "cpu") }
                .layoutPriority(1)

            AssistantSideButton(title: "Beenden", symbol: "phone.down.fill", tint: VoicePalette.danger, active: false, size: sideSize) {
                close()
            }
            .accessibilityLabel("Gespräch beenden")
            .accessibilityIdentifier("assistantEnd")
        }
    }

    private var chooseModelLabel: some View {
        Label("Modell auswählen", systemImage: "cpu")
            .font(.headline)
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, minHeight: 56)
            .padding(.horizontal, 6)
            .foregroundStyle(VoicePalette.background)
            .background(AssistantColors.accent, in: RoundedRectangle(cornerRadius: 14))
            .contentShape(RoundedRectangle(cornerRadius: 14))
    }

    /// Ring in der Mitte, links Tastatur, rechts Beenden, immer in EINER Zeile. Die Beschriftungen wachsen höchstens bis AX1
    /// (`controlsTypeCap`), so quetscht sich auch bei AX5 nichts in drei schmale Spalten (Codex-Review #1068); darüber hinaus zeigt
    /// der Large Content Viewer das Ziel groß. Der frühere Stapel ab AX4 kostete den Verlauf die halbe Höhe (lva#1096).
    private var controls: some View {
        HStack(alignment: .top, spacing: 12) {
            keyboardButton
            ringButton
            endButton
        }
        .frame(maxWidth: .infinity)
    }


    private var keyboardButton: some View {
        AssistantSideButton(title: "Tastatur", symbol: typing ? "keyboard.chevron.compact.down" : "keyboard",
                            tint: VoicePalette.text, active: typing, size: sideSize) {
            typing.toggle()
            fieldFocused = typing
        }
        .accessibilityLabel(typing ? "Tastatur ausblenden" : "Tastatur einblenden")
        .accessibilityIdentifier("assistantKeyboard")
    }

    private var endButton: some View {
        AssistantSideButton(title: "Beenden", symbol: "phone.down.fill", tint: VoicePalette.danger, active: false, size: sideSize) {
            close()
        }
        .accessibilityLabel("Gespräch beenden")
        .accessibilityIdentifier("assistantEnd")
    }

    private var ringButton: some View {
        Button { performRing() } label: {
            VStack(spacing: 6) {
                AssistantRing(meter: talk.meter, phase: talk.phase, muted: talk.muted, waiting: ringAction == .wait,
                              symbol: ringSymbol, reduceMotion: reduceMotion, size: ringSize)
                Text(ringTitle).font(.callout.weight(.semibold)).multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(minWidth: 44, minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .foregroundStyle(VoicePalette.text)
        .disabled(ringAction == .wait)
        .layoutPriority(1)
        .accessibilityLabel(ringTitle)
        .accessibilityHint(ringHint)
        .accessibilityIdentifier(ringIdentifier)
        .accessibilityShowsLargeContentViewer { Label(ringTitle, systemImage: ringSymbol) }
    }

    // MARK: Ring

    /// Was der Ring je Zustand tut: immer das Naheliegende. Die Beschriftung steht sichtbar darunter und ist das VoiceOver-Label.
    private enum RingAction { case start, mute, listen, stop, wait }

    private var ringAction: RingAction {
        if talk.loading { return .wait }
        guard talk.running else { return .start }
        if talk.phase == .thinking || talk.phase == .speaking { return .stop }
        return talk.muted ? .listen : .mute
    }

    private var ringTitle: String {
        switch ringAction {
        case .start: return "Sprechen"
        case .mute: return "Stumm"
        case .listen: return "Zuhören"
        case .stop: return "Anhalten"
        case .wait: return "Startet …"
        }
    }

    private var ringSymbol: String {
        switch ringAction {
        case .start, .mute: return "mic.fill"
        case .listen: return "mic.slash.fill"
        case .stop: return "stop.fill"
        case .wait: return "ellipsis"
        }
    }

    private var ringHint: String {
        switch ringAction {
        case .start: return "Startet das Zuhören"
        case .mute: return "Schaltet das Zuhören aus"
        case .listen: return "Schaltet das Zuhören wieder an"
        case .stop: return "Hält die Antwort an"
        case .wait: return ""
        }
    }

    /// Bezeichner für die UI-Tests: `assistantMute` für Stumm und Zuhören, `assistantStop` für Anhalten.
    private var ringIdentifier: String {
        switch ringAction {
        case .stop: return "assistantStop"
        case .start: return "assistantStart"
        case .mute, .listen, .wait: return "assistantMute"
        }
    }

    private func performRing() {
        switch ringAction {
        case .start: Task { await talk.start() }
        case .mute, .listen: talk.toggleMute()
        case .stop: talk.stopAnswer()
        case .wait: break
        }
    }

    /// Wechselt die Belegung des Rings, sagt VoiceOver sie an (die Mehrfachbelegung soll nicht überraschen).
    private func announceRing(_ title: String) {
        guard ringAction != .wait, !noModel else { return }
        AccessibilityNotification.Announcement("\(stateText). Hauptknopf: \(title)").post()
    }
}

// MARK: - Bausteine

/// Seitenknopf der Sprechfläche: runde Fläche mit Symbol, Beschriftung darunter; mindestens 44 pt Tippfläche.
private struct AssistantSideButton: View {
    let title: String
    let symbol: String
    let tint: Color
    let active: Bool
    let size: CGFloat
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            VStack(spacing: 6) {
                Image(systemName: symbol)
                    .font(.system(size: size * 0.38, weight: .semibold))
                    .frame(width: size, height: size)
                    .background(active ? tint.opacity(0.18) : AssistantColors.card, in: Circle())
                Text(title).font(.caption.weight(.semibold)).multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .foregroundStyle(tint)
            .frame(maxWidth: .infinity, minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityShowsLargeContentViewer { Label(title, systemImage: symbol) }
    }
}

/// Drei graue Punkte, die nacheinander aufleuchten; ohne Bewegung (Bewegung reduzieren) stehen sie still.
private struct AssistantThinkingDots: View {
    let reduceMotion: Bool

    var body: some View {
        Group {
            if reduceMotion {
                dots(phase: 0, animated: false)
            } else {
                TimelineView(.animation) { context in
                    dots(phase: Int(context.date.timeIntervalSinceReferenceDate / 0.35) % 3, animated: true)
                }
            }
        }
        .accessibilityHidden(true)
    }

    private func dots(phase: Int, animated: Bool) -> some View {
        HStack(spacing: 3) {
            ForEach(0..<3, id: \.self) { index in
                Circle().fill(VoicePalette.secondaryText).frame(width: 5, height: 5)
                    .opacity(animated && index != phase ? 0.35 : 1)
            }
        }
    }
}

/// Großer Ring der Sprechfläche. Beim Zuhören wächst der Halo proportional zum Pegel (`listener.onLevel` → `AssistantLevelMeter`,
/// Skala 0,7–1,35); beim Antworten atmet er langsam, beim Denken ist der Ring grau und ruhig, stumm ist er rot umrandet.
/// Bewegung reduzieren: kein Skalieren und kein Atmen; der Pegel erscheint als Strichstärke des Rings in drei Stufen.
private struct AssistantRing: View {
    @ObservedObject var meter: AssistantLevelMeter
    let phase: AssistantPhase
    let muted: Bool
    let waiting: Bool
    let symbol: String
    let reduceMotion: Bool
    let size: CGFloat

    /// Skala des Halos zum Pegel (0 … 1): 0,7 bei Stille, 1,35 bei vollem Pegel.
    static func haloScale(level: Double) -> Double { 0.7 + 0.65 * min(max(level, 0), 1) }

    /// Strichstärke bei „Bewegung reduzieren“: drei Stufen statt Skalierung.
    static func strokeWidth(level: Double) -> CGFloat { level < 1.0 / 3 ? 2 : level < 2.0 / 3 ? 4 : 6 }

    private var answering: Bool { phase == .thinking || phase == .speaking }
    private var mutedLook: Bool { muted && !answering && !waiting }
    private var listening: Bool { !muted && !waiting && (phase == .listening || phase == .hearing) }
    private var level: Double { listening ? meter.level : 0 }
    private var core: CGFloat { size * 0.74 }

    private var fill: Color {
        if waiting || phase == .thinking { return VoicePalette.secondaryText }
        if mutedLook { return AssistantColors.card }
        return AssistantColors.accent
    }

    private var iconColor: Color { mutedLook ? VoicePalette.danger : VoicePalette.background }

    var body: some View {
        ZStack {
            halo
            Circle().fill(fill).frame(width: core, height: core)
            if mutedLook {
                Circle().stroke(VoicePalette.danger, lineWidth: 3).frame(width: core, height: core)
            }
            Image(systemName: symbol).font(.system(size: size * 0.3, weight: .semibold)).foregroundStyle(iconColor)
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }

    @ViewBuilder private var halo: some View {
        if listening, reduceMotion {
            Circle().stroke(AssistantColors.accent.opacity(0.5), lineWidth: Self.strokeWidth(level: level))
                .frame(width: size * 0.9, height: size * 0.9)
        } else if listening {
            Circle().fill(AssistantColors.accent.opacity(0.22)).frame(width: core, height: core)
                .scaleEffect(Self.haloScale(level: level))
                .animation(.easeOut(duration: 0.12), value: level)
        } else if phase == .speaking, !reduceMotion, !waiting {
            TimelineView(.animation) { context in
                Circle().fill(AssistantColors.accent.opacity(0.18)).frame(width: core, height: core)
                    .scaleEffect(breath(at: context.date))
            }
        }
    }

    /// Langsames Atmen beim Antworten (rund vier Sekunden je Atemzug).
    private func breath(at date: Date) -> Double {
        1.0 + 0.15 * (sin(date.timeIntervalSinceReferenceDate * 1.6) + 1) / 2
    }
}

/// Knöpfe in Zeilen, die umbrechen (auch bei großer Schrift); zu breite Knöpfe werden auf die Breite begrenzt.
struct AssistantFlowLayout: Layout {
    var spacing: CGFloat = 6

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let result = arrange(width: proposal.width, subviews: subviews)
        return CGSize(width: result.width, height: result.height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let result = arrange(width: bounds.width, subviews: subviews)
        for (i, frame) in result.frames.enumerated() {
            subviews[i].place(at: CGPoint(x: bounds.minX + frame.minX, y: bounds.minY + frame.minY),
                              proposal: ProposedViewSize(width: frame.width, height: frame.height))
        }
    }

    private func arrange(width: CGFloat?, subviews: Subviews) -> (frames: [CGRect], width: CGFloat, height: CGFloat) {
        let limit = width ?? .infinity
        var frames: [CGRect] = []
        var x: CGFloat = 0, y: CGFloat = 0, rowHeight: CGFloat = 0, maxX: CGFloat = 0
        for view in subviews {
            var size = view.sizeThatFits(ProposedViewSize(width: width, height: nil))
            if size.width > limit { size.width = limit }
            if x > 0, x + size.width > limit { x = 0; y += rowHeight + spacing; rowHeight = 0 }
            frames.append(CGRect(origin: CGPoint(x: x, y: y), size: size))
            x += size.width + spacing
            rowHeight = max(rowHeight, size.height)
            maxX = max(maxX, x - spacing)
        }
        return (frames, maxX, y + rowHeight)
    }
}
