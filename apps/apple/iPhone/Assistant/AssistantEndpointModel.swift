import Foundation

// Gesprächsmodus (Paket M): eigener OpenAI-kompatibler Endpunkt (Ollama, LM Studio, llama-server, API-Anbieter).
// Streaming über `POST {baseURL}/chat/completions`; Zeilenparser und Anfragekörper liegen im Kern (`AssistantSSE`).

/// Gespeicherte Angaben zum Endpunkt. Der Schlüssel gehört nicht hierher, er liegt nur im Schlüsselbund.
struct AssistantEndpoint: Codable, Equatable, Sendable {
    static let defaultContextTokens = 16_000

    /// Zum Beispiel `http://192.168.178.200:11434/v1` oder `https://api.openai.com/v1`.
    var baseURL: String
    var model: String
    /// Anzeigename, Standard = Modellname.
    var label: String
    var contextTokens: Int

    init(baseURL: String, model: String, label: String = "", contextTokens: Int = AssistantEndpoint.defaultContextTokens) {
        self.baseURL = baseURL
        self.model = model
        self.label = label.isEmpty ? model : label
        self.contextTokens = contextTokens
    }

    /// Adresse ohne Leerraum und ohne abschließende Schrägstriche. „/v1“ wird nie ergänzt.
    static func normalizedBase(_ text: String) -> String {
        var base = text.trimmingCharacters(in: .whitespacesAndNewlines)
        while base.hasSuffix("/") { base.removeLast() }
        return base
    }

    var chatURL: URL? { URL(string: Self.normalizedBase(baseURL) + "/chat/completions") }
}

/// Fehler des Endpunkts mit Text für die Anzeige. Enthält nie Inhalte der Antwort und nie den Schlüssel.
enum AssistantEndpointError: Error, Equatable, LocalizedError {
    case invalidAddress
    case insecureCloud(host: String)
    case missingModel
    case badContext
    case badKey
    case keychain
    case keyRejected
    case notFound
    case rateLimited
    case server(Int)
    case emptyAnswer
    case transportBlocked
    case tlsFailed

    var errorDescription: String? {
        switch self {
        case .invalidAddress: "Die Adresse ist ungültig. Sie beginnt mit http:// oder https:// und endet meist auf /v1."
        case .insecureCloud(let host): "Für \(host) ist https nötig. Unverschlüsselt (http) geht es nur im eigenen Netz."
        case .missingModel: "Trage den Namen des Modells ein."
        case .badContext: "Die Kontextgröße muss zwischen 2048 und 1000000 Token liegen."
        case .badKey: "Der Schlüssel enthält ungültige Zeichen."
        case .keychain: "Der Schlüssel konnte nicht im Schlüsselbund gespeichert werden."
        case .keyRejected: "Schlüssel abgelehnt. Prüfe, ob er zu diesem Anbieter gehört."
        case .notFound: "Modell oder Adresse nicht gefunden. Prüfe den Modellnamen und ob die Adresse auf /v1 endet."
        case .rateLimited: "Limit des Anbieters erreicht. Versuche es später noch einmal."
        case .server(let code): "Der Server meldet einen Fehler (\(code))."
        case .emptyAnswer: "Der Server liefert keinen Text. Prüfe den Modellnamen und ob der Server Streaming unterstützt."
        case .transportBlocked: "iOS blockiert unverschlüsselte Verbindungen zu dieser Adresse. Nutze eine IP-Adresse, einen .local-Namen oder https."
        case .tlsFailed: "Die sichere Verbindung ist fehlgeschlagen. Das Zertifikat des Servers wird nicht akzeptiert."
        }
    }

    /// Anzeigetext zu jedem Fehler, den `AssistantEndpointModel.stream` oder die Prüfung wirft.
    static func describe(_ error: Error) -> String {
        if let error = error as? ModelFailure { return error.localizedDescription }
        if let error = error as? AssistantEndpointError { return error.errorDescription ?? "Die Anfrage ist fehlgeschlagen." }
        if let error = error as? BookTalkModelError {
            switch error {
            case .offline:
                return "Der Server ist nicht erreichbar. Prüfe WLAN, Adresse und Port und ob Local Voice in den iOS-Einstellungen auf das lokale Netzwerk zugreifen darf."
            case .timeout: return "Der Server antwortet nicht (nach 30 Sekunden ohne Daten)."
            case .contextOverflow: return "Die Anfrage ist für das Modell zu lang. Verkleinere die Kontextgröße oder vergrößere sie am Server."
            case .notAllowed: return "Die Freigabe für diesen Endpunkt fehlt."
            case .unavailable: return "Der Endpunkt ist nicht verfügbar."
            }
        }
        return "Die Anfrage ist fehlgeschlagen."
    }
}

/// Adapter des alten Gesprächsinterfaces auf das gemeinsame Versandtor.
struct AssistantEndpointModel: BookTalkModel {
    private let openSession: @Sendable () async throws -> ModelSession
    private let purpose: ModelPurpose

    @MainActor
    init(endpoint: AssistantEndpoint, apiKey: String?, authorized: @escaping @Sendable () -> Bool = { false },
         purpose: ModelPurpose = .talk, subjectId: String? = nil,
         source: @escaping @Sendable () async -> ModelProtection? = { nil }, route: ModelRoute? = nil) {
        self.purpose = purpose
        let state = AppModelCatalog.shared.accessState
        let selectedRoute = route ?? .endpoint(id: UUID())
        let subjectId = subjectId ?? ModelSourceIdentity.assistant(targetKey: selectedRoute.key)
        let generation = ModelEndpointGeneration()
        openSession = {
            let clean = try AssistantEndpointStore.validated(endpoint)
            guard let url = clean.chatURL else { throw AssistantEndpointError.invalidAddress }
            _ = await AppModelCatalog.shared.refreshPolicy()
            if route == nil {
                // Verbindungstest: eigener Gegenstand, ausschließlich der feste Testtext.
                await state.setTarget(.init(vendor: url.host ?? "", url: url, generation: generation.snapshot()), for: selectedRoute)
            } else {
                await AssistantEndpointStore.shared.modelTargetReady()
            }
            let categories = ["Gespräch", "Freigegebene Quellen"]
            guard authorized() else { throw ModelFailure.consentMissing }
            await state.setSourceProtection(await source(), subjectId: subjectId)
            if let (scope, _) = try await state.consentScope(route: selectedRoute, purpose: purpose,
                subjectId: subjectId, dataCategories: categories) {
                if route == nil { try await state.grantSourceConsent(scope) } // Bewusst gestarteter Verbindungstest.
                await state.restoreSourceConsent(scope)
            }
            let provider = EndpointChatProvider(route: selectedRoute, url: url, model: clean.model,
                transport: EndpointURLTransport(), key: {
                    guard authorized() else { throw ModelFailure.consentMissing }
                    return apiKey
                })
            return try await ModelGate.open(provider, purpose: purpose, subjectId: subjectId,
                dataCategories: categories, state: state)
        }
    }

    func stream(instructions: String, prompt: String, maxTokens: Int) -> AsyncThrowingStream<String, Error> {
        AsyncThrowingStream { continuation in
            let task = Task {
                do {
                    let session = try await openSession()
                    let request = ModelRequest(purpose: purpose,
                        messages: [.init(role: .system, text: instructions), .init(role: .user, text: prompt)], maxTokens: maxTokens)
                    for try await event in session.stream(request) {
                        if case .delta(let text) = event { continuation.yield(text) }
                    }
                    continuation.finish()
                } catch { continuation.finish(throwing: SessionBookTalkModel.legacyError(error)) }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }
}
