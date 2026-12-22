import Foundation
import FoundationModels
import os
import UIKit

/// Wartende Live-Takte haben Vorrang. Die native Sperre umfasst auch llama.cpp-Anfragen.
actor AppleInferenceGate {
    static let shared = AppleInferenceGate()
    private var liveWaiters = 0
    func acquire(live: Bool = false) async throws {
        if live { liveWaiters += 1 }
        defer { if live { liveWaiters -= 1 } }
        while true {
            try Task.checkCancellation()
            if (live || liveWaiters == 0), lv_inference_try_acquire() != 0 { return }
            try await Task.sleep(for: .milliseconds(20))
        }
    }
}

// Lokaler Adapter der gemeinsamen Modellwahl. Keine Downloads und kein externer Rückfall.
struct LocalModelProvider: ModelProvider {
    let choice: ModelChoice
    var route: ModelRoute { choice.route }
    private let runtime = LocalMinutesRuntime()

    static func available() async -> [LocalModelProvider] {
        let inventory = await ModelLibrary.shared.inventory()
        func installed(_ name: String) -> Bool { inventory.contains { $0.model.name == name && $0.installed } }
        var result: [LocalModelProvider] = []
        if ProcessInfo.processInfo.physicalMemory >= 8_000_000_000,
           installed(LocalModel.qwen3Name) {
            result.append(Self(choice: ModelChoice(route: .local(modelId: LocalModel.qwen3Name),
                label: "Qwen3-4B-Instruct-2507 · Q4_K_M", contextTokens: 4096)))
        }
        if SystemLanguageModel.default.availability == .available {
            result.append(Self(choice: ModelChoice(route: .local(modelId: "apple.foundation"),
                label: "Apple Foundation Models", contextTokens: 4096)))
        }
        let small = "qwen2.5-1.5b-instruct-q4_k_m.gguf"
        if installed(small) {
            result.append(Self(choice: ModelChoice(route: .local(modelId: small),
                label: "Qwen2.5-1.5B · Q4_K_M", contextTokens: 4096)))
        }
        return result
    }

    static var minutesUnavailableReason: String {
        let apple: String
        switch SystemLanguageModel.default.availability {
        case .available: apple = "Das Apple-Systemmodell ist verfügbar, konnte die Auswertung aber nicht abschließen."
        case .unavailable(let reason):
            switch reason {
            case .appleIntelligenceNotEnabled: apple = "Apple Intelligence ist ausgeschaltet. Aktiviere es in den iOS-Einstellungen."
            case .deviceNotEligible: apple = "Dieses iPhone unterstützt Apple Intelligence nicht."
            case .modelNotReady: apple = "Das Apple-Systemmodell ist noch nicht geladen. Warte, bis iOS es bereitgestellt hat."
            @unknown default: apple = "Das Apple-Systemmodell ist derzeit nicht verfügbar."
            }
        @unknown default: apple = "Das Apple-Systemmodell ist derzeit nicht verfügbar."
        }
        return apple + " Kein geeignetes lokales Modell geladen. Lade unter Modelle ein Modell."
    }

    var tokenCountingVersion: String {
        route == .local(modelId: "apple.foundation") ? "apple-prompt-v1" : "llama-chat-frame32-v1"
    }

    func countTokens(_ text: String) async -> Int? {
        guard case .local(let id) = route else { return nil }
        if id == "apple.foundation" { return await Self.appleTokenCount(text) }
        let cancellation = InferenceCancellation()
        return await withTaskCancellationHandler {
            await runtime.count(text, model: id, cancellation: cancellation)
        } onCancel: { cancellation.cancel() }
    }

    /// Die Projektgenerierung setzt das Flag nur nach erfolgreicher Typprüfung gegen das lokale SDK.
    /// Alte SDKs kennen das Symbol auch hinter `#available` nicht.
    @MainActor
    private static func appleTokenCount(_ text: String) async -> Int? {
        #if FOUNDATION_MODELS_TOKEN_API
        if #available(iOS 26.4, *) {
            return try? await SystemLanguageModel.default.tokenCount(for: Prompt(text))
        }
        #endif
        return nil
    }

    func stream(_ request: ModelRequest, authorization: ModelAuthorization) -> AsyncThrowingStream<ModelEvent, Error> {
        AsyncThrowingStream { continuation in
            let cancellation = InferenceCancellation()
            let task = Task {
                do {
                    guard case .local(let id) = route else { throw ModelFailure.localOnly }
                    if id == "apple.foundation" {
                        guard SystemLanguageModel.default.availability == .available else { throw ModelFailure.unavailable }
                        let sent = try await appleResponse(request, authorization: authorization)
                        continuation.yield(.delta(sent))
                    } else {
                        try await runtime.generate(provider: self, request: request, authorization: authorization,
                                                   model: id, cancellation: cancellation, continuation: continuation)
                    }
                    try Task.checkCancellation()
                    continuation.yield(.done(nil)); continuation.finish()
                } catch let error as LanguageModelSession.GenerationError {
                    continuation.finish(throwing: Self.failure(error))
                } catch { continuation.finish(throwing: ModelFailure.sanitized(error)) }
            }
            continuation.onTermination = { _ in cancellation.cancel(); task.cancel() }
        }
    }

    /// Die ModelSession wiederholt den Aufruf mit frisch ausgestellter Berechtigung.
    func retry(after error: Error, attempt: Int) async throws -> Bool {
        guard case .local("apple.foundation") = route,
              let failure = error as? ModelFailure, case .provider(.rateLimited) = failure,
              await MainActor.run(body: { UIApplication.shared.applicationState == .active }) else { return false }
        var throttles = MinutesThrottle()
        for _ in 0..<attempt { _ = throttles.nextDelay() }
        guard let delay = throttles.nextDelay() else { return false }
        // Beim Rückoff ist die Sperre frei; kein Verbrauch des Archiv-Wiederholungsbudgets.
        try await Task.sleep(for: .seconds(delay))
        if throttles.isExhausted { return false }
        return true
    }

    private func appleResponse(_ request: ModelRequest, authorization: ModelAuthorization) async throws -> String {
        try await AppleInferenceGate.shared.acquire()
        defer { lv_inference_release() }
        try Task.checkCancellation()
        guard SystemLanguageModel.default.availability == .available else { throw ModelFailure.unavailable }
        let parts = try Self.messages(request)
        let session = LanguageModelSession(instructions: parts.0)
        try await ModelProviderCheck.confirm(self, request, authorization)
        let response = session.streamResponse(to: parts.1,
            options: GenerationOptions(temperature: request.temperature, maximumResponseTokens: request.maxTokens))
        var sent = ""
        for try await snapshot in response {
            try Task.checkCancellation()
            sent = snapshot.content
        }
        return sent
    }

    /// Apple Foundation Models nach Art abbilden statt pauschal „unbrauchbar“ (lva#960). Im Hintergrund drosselt
    /// iOS das Modell (`rateLimited`); das ist vorübergehend und läuft im Vordergrund weiter.
    static func failure(_ error: LanguageModelSession.GenerationError) -> ModelFailure {
        // Diagnose 28.11.: im Protokoll stand nur „provider(rateLimited)“; ob Drossel oder parallele Anfrage, war offen.
        PhoneDiagnostics.note("apple-modell fehler \(kind(error))")
        switch error {
        case .rateLimited, .concurrentRequests: return .provider(.rateLimited)
        case .exceededContextWindowSize: return .contextExceeded
        case .assetsUnavailable, .unsupportedLanguageOrLocale: return .unavailable
        default: return .provider(.invalidResponse)
        }
    }

    /// Name der Fehlerart ohne Kontext (`debugDescription` kann Eingaben enthalten).
    static func kind(_ error: LanguageModelSession.GenerationError) -> String {
        switch error {
        case .rateLimited: return "rateLimited"
        case .concurrentRequests: return "concurrentRequests"
        case .exceededContextWindowSize: return "exceededContextWindowSize"
        case .assetsUnavailable: return "assetsUnavailable"
        case .unsupportedLanguageOrLocale: return "unsupportedLanguageOrLocale"
        case .guardrailViolation: return "guardrailViolation"
        case .decodingFailure: return "decodingFailure"
        case .unsupportedGuide: return "unsupportedGuide"
        case .refusal: return "refusal"
        @unknown default: return "unbekannt"
        }
    }

    fileprivate static func messages(_ request: ModelRequest) throws -> (String, String) {
        guard request.messages.count == 2, request.messages[0].role == .system,
              request.messages[1].role == .user, request.maxTokens > 0,
              request.messages.allSatisfy({ !$0.text.contains("\0") }) else { throw ModelFailure.provider(.invalidResponse) }
        return (request.messages[0].text, request.messages[1].text)
    }
}

private actor LocalMinutesRuntime {
    private static let head = "<|im_start|>system\n"
    private static let middle = "<|im_end|>\n<|im_start|>user\n"
    private static let tail = "<|im_end|>\n<|im_start|>assistant\n"

    func count(_ text: String, model: String, cancellation: InferenceCancellation) async -> Int? {
        guard [LocalModel.qwen3Name, "qwen2.5-1.5b-instruct-q4_k_m.gguf"].contains(model),
              !text.contains("\0"), !Task.isCancelled,
              let url = try? await CPULocalProviders.shared.minutesModelURL(model),
              let handle = lv_llama_load_cancellable(url.path, 1, cancellation.pointer) else { return nil }
        defer { lv_llama_free(handle) }
        let n = lv_llama_count(handle, text, 0)
        return n < 0 ? nil : Int(n) + 32 // Chat-Rahmen und Token-Grenzen je Nachricht.
    }

    func generate(provider: LocalModelProvider, request: ModelRequest, authorization: ModelAuthorization,
                  model: String, cancellation: InferenceCancellation,
                  continuation: AsyncThrowingStream<ModelEvent, Error>.Continuation) async throws {
        try Task.checkCancellation()
        let allowed = [LocalModel.qwen3Name, "qwen2.5-1.5b-instruct-q4_k_m.gguf"]
        guard allowed.contains(model) else { throw ModelFailure.unavailable }
        if model == LocalModel.qwen3Name {
            guard ProcessInfo.processInfo.physicalMemory >= 8_000_000_000 else { throw ModelFailure.unavailable }
        }
        let parts = try LocalModelProvider.messages(request)
        let url: URL
        do { url = try await CPULocalProviders.shared.minutesModelURL(model) }
        catch {
            try Task.checkCancellation()
            throw ModelFailure.unavailable
        }
        try Task.checkCancellation()
        if model == LocalModel.qwen3Name {
            // Unbekanntes Prozessbudget (auch Simulator) erlaubt kein vollstaendiges Laden.
            #if targetEnvironment(simulator)
            let availableBytes: UInt64 = 0
            #else
            let availableBytes = UInt64(os_proc_available_memory())
            #endif
            let modelBytes = Int64((try? url.resourceValues(forKeys: [.fileSizeKey]))?.fileSize ?? 0)
            guard LocalMinutesResources.canLoadQwen3(availableBytes: availableBytes,
                modelBytes: UInt64(max(0, modelBytes))) else { throw ModelFailure.unavailable }
        }
        guard let handle = lv_llama_load_cpu(url.path, cancellation.pointer) else {
            try Task.checkCancellation()
            throw ModelFailure.unavailable
        }
        defer { lv_llama_free(handle) }
        try Task.checkCancellation()
        // Nach der letzten Suspension folgen nur synchrone Bridge-Aufrufe.
        try await ModelProviderCheck.confirm(provider, request, authorization)
        let sink = MinutesSink(continuation)
        let code = lv_llama_chat(handle, Self.head, parts.0, Self.middle, parts.1, Self.tail,
            Int32(request.maxTokens), 4096,
            { bytes, length, context in
                guard let bytes, let context, length > 0 else { return 0 }
                let sink = Unmanaged<MinutesSink>.fromOpaque(context).takeUnretainedValue()
                let piece = String(decoding: UnsafeBufferPointer(start: UnsafeRawPointer(bytes).assumingMemoryBound(to: UInt8.self),
                                                               count: Int(length)), as: UTF8.self)
                sink.continuation.yield(.delta(piece))
                return 0
            }, Unmanaged.passUnretained(sink).toOpaque(), cancellation.pointer)
        try Task.checkCancellation()
        if let failure = LocalMinutesResources.chatFailure(code: code) { throw failure }
    }
}

private final class MinutesSink {
    let continuation: AsyncThrowingStream<ModelEvent, Error>.Continuation
    init(_ continuation: AsyncThrowingStream<ModelEvent, Error>.Continuation) { self.continuation = continuation }
}
