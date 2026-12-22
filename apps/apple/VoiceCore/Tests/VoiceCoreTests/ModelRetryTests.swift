import Foundation
import XCTest
@testable import VoiceCore

private actor RetryProbe {
    var authorizations: [ModelAuthorization] = []
    let retryFailure: ModelFailure?
    init(retryFailure: ModelFailure? = nil) { self.retryFailure = retryFailure }
    func response(_ authorization: ModelAuthorization) throws -> String {
        authorizations.append(authorization)
        if authorizations.count == 1 { throw ModelFailure.provider(.rateLimited) }
        if let retryFailure { throw retryFailure }
        return "Ergebnis"
    }
}

private struct ThrottledModel: ModelProvider {
    let route: ModelRoute
    let probe: RetryProbe
    var beforeRetry: (@Sendable () async -> Void)? = nil
    var partial = false

    func retry(after error: Error, attempt: Int) async throws -> Bool {
        guard error as? ModelFailure == .provider(.rateLimited), attempt < 2 else { return false }
        await beforeRetry?()
        return true
    }

    func stream(_ request: ModelRequest, authorization: ModelAuthorization) -> AsyncThrowingStream<ModelEvent, Error> {
        AsyncThrowingStream { continuation in
            let task = Task {
                do {
                    try await ModelProviderCheck.confirm(self, request, authorization)
                    if partial { continuation.yield(.delta("Teilantwort")) }
                    let text = try await probe.response(authorization)
                    continuation.yield(.delta(text))
                    continuation.finish()
                } catch { continuation.finish(throwing: error) }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }
}

final class ModelRetryTests: XCTestCase {
    func testThrottledRetryGetsFreshSingleUseAuthorization() async throws {
        let probe = RetryProbe()
        let provider = ThrottledModel(route: .local(modelId: "apple.foundation"), probe: probe)
        let session = try await ModelGate.open(provider, purpose: .meetingMinutes, subjectId: "meeting",
            dataCategories: ["Transkript"], state: ModelAccessState())
        let result = try await session.complete(ModelRequest(purpose: .meetingMinutes, messages: []))
        XCTAssertEqual(result, "Ergebnis")
        let authorizations = await probe.authorizations
        XCTAssertEqual(authorizations.count, 2)
        for authorization in authorizations {
            do { try await authorization.confirm(); XCTFail("Berechtigung bleibt einmalig") }
            catch { XCTAssertEqual(error as? ModelFailure, .consentMissing) }
            XCTAssertEqual(authorization.subjectId, "meeting")
            XCTAssertEqual(authorization.route, provider.route)
        }
    }

    func testConsentRevokedDuringBackoffPreventsRetrySending() async throws {
        let route = ModelRoute.pcRelay(provider: "test", model: "test")
        let state = ModelAccessState(policy: .open,
            targets: [route: ModelResolvedTarget(vendor: "Test", url: nil)])
        let (scope, _) = try await state.consentScope(route: route, purpose: .meetingMinutes,
            subjectId: "meeting", dataCategories: ["Transkript"])!
        await state.record(ModelConsentRecord(scope: scope, grantedAt: Date()))
        let probe = RetryProbe()
        let provider = ThrottledModel(route: route, probe: probe,
            beforeRetry: { await state.revokeAll(subjectId: "meeting") })
        let session = try await ModelGate.open(provider, purpose: .meetingMinutes, subjectId: "meeting",
            dataCategories: ["Transkript"], state: state)
        do {
            _ = try await session.complete(ModelRequest(purpose: .meetingMinutes, messages: []))
            XCTFail("Widerruf muss vor dem zweiten Senden greifen")
        } catch { XCTAssertEqual(error as? ModelFailure, .consentMissing) }
        let calls = await probe.authorizations.count
        XCTAssertEqual(calls, 1)
    }

    func testPartialResponseIsNeverRetried() async throws {
        let probe = RetryProbe()
        let provider = ThrottledModel(route: .local(modelId: "apple.foundation"), probe: probe, partial: true)
        let session = try await ModelGate.open(provider, purpose: .meetingMinutes, subjectId: "meeting",
            dataCategories: ["Transkript"], state: ModelAccessState())
        do {
            _ = try await session.complete(ModelRequest(purpose: .meetingMinutes, messages: []))
            XCTFail("Teilantwort darf nicht doppelt geliefert werden")
        } catch { XCTAssertEqual(error as? ModelFailure, .provider(.rateLimited)) }
        let calls = await probe.authorizations.count
        XCTAssertEqual(calls, 1)
    }

    func testRetryFailuresAllowEmergencyMinutesExceptThrottling() async throws {
        for failure in [ModelFailure.consentMissing, .blockedByPolicy, .localOnly, .insecureDestination,
                        .stateChanged, .provider(.unauthorized), .provider(.rateLimited)] {
            let probe = RetryProbe(retryFailure: failure)
            let provider = ThrottledModel(route: .local(modelId: "apple.foundation"), probe: probe)
            let session = try await ModelGate.open(provider, purpose: .meetingMinutes, subjectId: "meeting",
                dataCategories: ["Transkript"], state: ModelAccessState())
            do {
                _ = try await session.complete(ModelRequest(purpose: .meetingMinutes, messages: []))
                XCTFail("Fehler erwartet")
            } catch {
                XCTAssertEqual(error as? ModelFailure, failure)
                XCTAssertEqual(MinutesRecovery.canAdvance(after: error), failure != .provider(.rateLimited))
                guard MinutesRecovery.canAdvance(after: error) else { continue }
                let result = MinutesFallback.build(segments: [LiveSegment(id: "a", start: 0, end: 1,
                    text: "Das Budget ist offen.")])
                XCTAssertEqual(result.generatedWithoutAI, true)
                XCTAssertEqual(result.items.first?.text, "Das Budget ist offen.")
            }
        }
    }
}
