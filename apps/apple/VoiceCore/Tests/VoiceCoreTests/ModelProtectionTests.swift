import Foundation
import XCTest
@testable import VoiceCore

// Gemeinsame, synthetische Vektoren direkt aus dem Repo; keine Kopie im Bundle.
final class ModelProtectionTests: XCTestCase {
    struct Fixture: Decodable { let vectors: [Vector] }
    struct Vector: Decodable {
        let id: String; let catalog_case: Int; let state: ModelProtection
        let target: ModelProtection.Target; let expected: String
    }
    func vectors() throws -> [Vector] {
        var root = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
        for _ in 0..<12 {
            let url = root.appendingPathComponent("tooling/fixtures/versandtor/vectors.json")
            if FileManager.default.fileExists(atPath: url.path) {
                return try JSONDecoder().decode(Fixture.self, from: Data(contentsOf: url)).vectors
            }
            root.deleteLastPathComponent()
        }
        throw CocoaError(.fileNoSuchFile)
    }
    func testSharedVectorsAndCatalog() throws {
        let entries = try vectors()
        for v in entries { XCTAssertEqual(v.state.decision(for: v.target), v.expected, v.id) }
        XCTAssertEqual(Set(entries.map(\.catalog_case).filter { $0 > 0 }), Set(1...8))
    }
    func testClassFilterBeforeRankingAndSync() throws {
        var state = try vectors().first { $0.id == "personal-external" }!.state
        let targets = try vectors().filter { ["personal-external", "personal-local"].contains($0.id) }.map(\.target)
        XCTAssertEqual(state.select(from: targets)?.id, "local")
        for (name, expected) in [("public", "sync"), ("internal", "sync"), ("confidential", "local"),
                                 ("personal", "local"), ("?", "hold")] {
            state.classes = [name]; XCTAssertEqual(state.syncParticipation, expected)
        }
        state.classes = []; XCTAssertEqual(state.syncParticipation, "hold")
    }
    func testPolicyClassesAndLegacyProfileAreClosed() throws {
        let external = ModelRoute.pcRelay(provider: "test", model: "test")
        XCTAssertFalse(ModelPolicy.unknown.permits(route: external, vendor: "test", classes: ["internal"]))
        XCTAssertTrue(ModelPolicy.open.permits(route: external, vendor: "test", classes: ["public", "internal"]))
        for name in ["personal", "confidential", "?"] {
            XCTAssertFalse(ModelPolicy.open.permits(route: external, vendor: "test", classes: [name]))
        }
        let legacy = try JSONDecoder().decode(ModelPolicy.self,
            from: Data(#"{"externalAllowed":true,"locked":false}"#.utf8))
        XCTAssertFalse(legacy.permits(route: external, vendor: "test", classes: ["internal"]))
        let managed = ModelPolicyProfile.resolve(managed: ["modelPolicy": ["externalAllowed": true,
            "allowedDataClasses": ["public"]]], userAllowsExternal: true)
        XCTAssertFalse(managed.permits(route: external, vendor: "test", classes: ["internal"]))
        XCTAssertTrue(managed.permits(route: external, vendor: "test", classes: ["public"]))
        let malformed = ModelPolicyProfile.resolve(managed: ["modelPolicy": ["externalAllowed": true,
            "allowedDataClasses": ["unknown"]]], userAllowsExternal: true)
        XCTAssertEqual(malformed, .localOnly)
    }
    func testUnknownProtectionBlocksExternalEvenWithConsent() async throws {
        let route = ModelRoute.pcRelay(provider: "test", model: "test")
        let state = ModelAccessState(policy: .open, targets: [route: ModelResolvedTarget(vendor: "test", url: nil)])
        let (scope, _) = try await state.consentScope(route: route, purpose: .talk, subjectId: "s", dataCategories: ["text"])!
        await state.record(.init(scope: scope, grantedAt: Date()))
        do {
            _ = try await ModelGate.open(ProtectionEcho(route: route), purpose: .talk, subjectId: "s", dataCategories: ["text"], state: state)
            XCTFail("Unbekannter Schutzstand darf nichts freigeben")
        } catch { XCTAssertEqual(error as? ModelFailure, .blockedByPolicy) }
    }
    func testRevokedInFlightResultIsDiscardedWithoutRetry() async throws {
        let route = ModelRoute.pcRelay(provider: "test", model: "test")
        let target = ModelResolvedTarget(vendor: "test", url: nil)
        let state = ModelAccessState(policy: .open, targets: [route: target])
        let (scope, _) = try await state.consentScope(route: route, purpose: .talk, subjectId: "s", dataCategories: ["text"])!
        await state.recordWithProtectionForTest(.init(scope: scope, grantedAt: Date()), fingerprint: target.protectionFingerprint)
        let provider = ProtectionEcho(route: route, afterConfirm: { await state.revokeAll(subjectId: "s") })
        let session = try await ModelGate.open(provider, purpose: .talk, subjectId: "s", dataCategories: ["text"], state: state)
        XCTAssertEqual(session.resultDataClass, .intern)
        var received = 0
        do {
            for try await _ in session.stream(.init(purpose: .talk, messages: [])) { received += 1 }
            XCTFail("Widerruf während des Aufrufs")
        } catch { XCTAssertEqual(error as? ModelFailure, .stateChanged) }
        XCTAssertEqual(received, 0)
    }
    func testIntervalsAlsoBlockLocalModel() async throws {
        let state = ModelAccessState(policy: .open)
        let proof = try vectors().first { $0.id == "interval-gap-local" }!.state
        await state.setProtection(proof, subjectId: "s")
        do {
            _ = try await ModelGate.open(ProtectionEcho(route: .local(modelId: "test")), purpose: .meetingMinutes,
                subjectId: "s", dataCategories: ["text"], state: state)
            XCTFail("Lücke im Nachweis")
        } catch { XCTAssertEqual(error as? ModelFailure, .blockedByPolicy) }
    }
}

private struct ProtectionEcho: ModelProvider {
    let route: ModelRoute
    var afterConfirm: (@Sendable () async -> Void)? = nil
    func stream(_ request: ModelRequest, authorization: ModelAuthorization) -> AsyncThrowingStream<ModelEvent, Error> {
        AsyncThrowingStream { continuation in
            Task {
                do {
                    try await ModelProviderCheck.confirm(self, request, authorization)
                    await afterConfirm?()
                    continuation.yield(.done(nil)); continuation.finish()
                } catch { continuation.finish(throwing: error) }
            }
        }
    }
}

extension ModelAccessState {
    /// Expliziter synthetischer Nachweis für bestehende Provider-Tests. Produktiv wird aus einer
    /// Modellzustimmung niemals automatisch eine Aufnahme-Einwilligung oder Datenklasse abgeleitet.
    func recordWithProtectionForTest(_ record: ModelConsentRecord, fingerprint: String) async {
        let scope = record.scope
        let proof: [String: Any] = [
            "purpose": scope.purpose.rawValue, "classes": ["internal"], "requires_consent": false,
            "pieces": [], "intervals": [], "revoked": false, "deleted": false,
            "epoch": 1, "current_epoch": 1, "online": true, "external_allowed": true,
            "data_scope": "synthetic-test",
            "consent": ["purpose": scope.purpose.rawValue, "target": scope.routeKey,
                "fingerprint": fingerprint,
                "data_scope": "synthetic-test"]]
        let data = try! JSONSerialization.data(withJSONObject: proof)
        setProtection(try! JSONDecoder().decode(ModelProtection.self, from: data), subjectId: scope.subjectId)
        self.record(record)
    }
}
