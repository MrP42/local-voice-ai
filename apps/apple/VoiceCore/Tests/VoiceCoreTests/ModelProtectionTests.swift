import Foundation
import XCTest
@testable import VoiceCore

// Gemeinsame, synthetische Vektoren direkt aus dem Repo; keine Kopie im Bundle.
final class ModelProtectionTests: XCTestCase {
    struct Fixture: Decodable { let vectors: [Vector] }
    struct Vector: Decodable {
        let id: String; let catalog_case: Int; let state: ModelProtection
        let target: ModelProtection.Target; let expected: String
        let expected_result_class: String?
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
        for v in entries {
            XCTAssertEqual(v.state.decision(for: v.target), v.expected, v.id)
            if let expected = v.expected_result_class { XCTAssertEqual(v.state.highestClass?.rawValue, expected, v.id) }
        }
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
    func testLegacyConsentRequiresConfirmationExactlyOnceAndSurvivesRestart() async throws {
        let suite = "source-proof-\(UUID().uuidString)"
        defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
        let route = ModelRoute.pcRelay(provider: "test", model: "test")
        let target = ModelResolvedTarget(vendor: "test", url: nil)
        let subject = ModelSourceIdentity.book("stable-book")
        let state = ModelAccessState(policy: .open, targets: [route: target], consentSuiteName: suite)
        let (legacy, _) = try await state.consentScope(route: route, purpose: .talk, subjectId: subject, dataCategories: ["text"])!
        await state.record(.init(scope: legacy, grantedAt: Date()))
        await state.setSourceProtection(.ownText(purpose: .talk), subjectId: subject)
        let (fresh, _) = try await state.consentScope(route: route, purpose: .talk, subjectId: subject, dataCategories: ["text"])!
        XCTAssertNil(legacy.sourceScopeHash)
        XCTAssertEqual(fresh.sourceScopeHash?.count, 64)
        // Auch die Migrationsartefakte früherer Runden sind keine neue Freigabe.
        let defaults = UserDefaults(suiteName: suite)!
        defaults.set(try JSONEncoder().encode(ModelConsentRecord(scope: fresh, grantedAt: Date())),
            forKey: "modelConsent.adoptedLegacy." + fresh.storageKey)
        for _ in 0..<2 {
            await state.restoreSourceConsent(fresh)
            do {
                _ = try await ModelGate.open(ProtectionEcho(route: route), purpose: .talk,
                    subjectId: subject, dataCategories: ["text"], state: state)
                XCTFail("Altbestand muss bis zur Bestätigung gesperrt bleiben")
            } catch { XCTAssertEqual(error as? ModelFailure, .consentMissing) }
        }
        // Auch vor der Bestätigung erzeugt Neustart keine neue Gültigkeit.
        let legacyRestart = ModelAccessState(policy: .open, targets: [route: target],
            consents: await state.consentRecords(), consentSuiteName: suite)
        await legacyRestart.setSourceProtection(.ownText(purpose: .talk), subjectId: subject)
        let missing = await legacyRestart.hasSourceConsent(fresh)
        XCTAssertFalse(missing)
        try await state.grantSourceConsent(fresh)
        let records = await state.consentRecords()
        for _ in 0..<2 {
            await state.restoreSourceConsent(fresh)
            _ = try await ModelGate.open(ProtectionEcho(route: route), purpose: .talk,
                subjectId: subject, dataCategories: ["text"], state: state)
        }
        let unchanged = await state.consentRecords()
        XCTAssertEqual(records, unchanged)
        let restarted = ModelAccessState(policy: .open, targets: [route: target], consentSuiteName: suite)
        await restarted.setSourceProtection(.ownText(purpose: .talk), subjectId: subject)
        let restored = await restarted.hasSourceConsent(fresh)
        XCTAssertTrue(restored)
        _ = try await ModelGate.open(ProtectionEcho(route: route), purpose: .talk,
            subjectId: subject, dataCategories: ["text"], state: restarted)
        await restarted.revoke(fresh)
        await restarted.restoreSourceConsent(fresh)
        let revoked = await restarted.hasSourceConsent(fresh)
        XCTAssertFalse(revoked)
    }

    func testFreshGrantAfterSourceChangeBindsCurrentScope() async throws {
        let suite = "source-change-\(UUID().uuidString)"
        defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
        let route = ModelRoute.pcRelay(provider: "test", model: "test")
        let target = ModelResolvedTarget(vendor: "test", url: nil)
        let original = ModelProtection.ownText(purpose: .talk)
        var classes = original; classes.classes = ["public"]
        var sources = original; sources.source_revision = "different-book-content"
        var intervals = original
        intervals.requires_consent = true
        intervals.pieces = [.init(start: 0, end: 10)]
        intervals.intervals = [.init(start: 0, end: 10, purpose: ModelPurpose.talk.rawValue)]
        for (index, changed) in [classes, sources, intervals].enumerated() {
            let subject = ModelSourceIdentity.book("book-\(index)")
            let state = ModelAccessState(policy: .open, targets: [route: target], consentSuiteName: suite)
            await state.setSourceProtection(original, subjectId: subject)
            let (oldScope, _) = try await state.consentScope(route: route, purpose: .talk, subjectId: subject, dataCategories: ["text"])!
            try await state.grantSourceConsent(oldScope)
            await state.setSourceProtection(changed, subjectId: subject)
            let (newScope, _) = try await state.consentScope(route: route, purpose: .talk, subjectId: subject, dataCategories: ["text"])!
            XCTAssertNotEqual(oldScope, newScope)
            do {
                try await state.grantSourceConsent(oldScope)
                XCTFail("Ein veralteter Dialog darf keinen Nachweis für neue Quellen erzeugen")
            } catch { XCTAssertEqual(error as? ModelFailure, .consentMissing) }
            for current in [state, ModelAccessState(policy: .open, targets: [route: target], consentSuiteName: suite)] {
                await current.setSourceProtection(changed, subjectId: subject)
                await current.restoreSourceConsent(newScope)
                do {
                    _ = try await ModelGate.open(ProtectionEcho(route: route), purpose: .talk,
                        subjectId: subject, dataCategories: ["text"], state: current)
                    XCTFail("Alter Nachweis darf geänderte Quellen auch nach Neustart nicht freigeben")
                } catch { XCTAssertEqual(error as? ModelFailure, .consentMissing) }
            }
            // Auch mit identischem Zeitstempel darf record keine alte Quellbindung umdeuten.
            await state.record(.init(scope: oldScope, grantedAt: Date(timeIntervalSince1970: 42)))
            let stale = await state.hasSourceConsent(newScope)
            XCTAssertFalse(stale)
            try await state.grantSourceConsent(newScope)
            _ = try await ModelGate.open(ProtectionEcho(route: route), purpose: .talk,
                subjectId: subject, dataCategories: ["text"], state: state)
        }
    }

    func testStableSourceIdentitiesAndScopeHash() {
        XCTAssertEqual(ModelSourceIdentity.book("123"), "book:123")
        XCTAssertEqual(ModelSourceIdentity.assistant(targetKey: "endpoint-key"), "assistant:endpoint-key")
        XCTAssertNotEqual(ModelSourceIdentity.book("123"), ModelSourceIdentity.book("124"))
        XCTAssertNotEqual(ModelSourceIdentity.assistant(targetKey: "one"), ModelSourceIdentity.assistant(targetKey: "two"))
        let proof = ModelProtection.ownText(purpose: .talk)
        XCTAssertEqual(proof.sourceScope, ModelProtection.ownText(purpose: .talk).sourceScope)
        var changed = proof; changed.source_revision = "new-source"
        XCTAssertNotEqual(proof.sourceScope, changed.sourceScope)
    }

    func testExistingMinutesConsentUsesRecordingIntervals() async throws {
        let route = ModelRoute.pcRelay(provider: "test", model: "test")
        let state = ModelAccessState(policy: .open, targets: [route: ModelResolvedTarget(vendor: "test", url: nil)])
        let (scope, _) = try await state.consentScope(route: route, purpose: .meetingMinutes, subjectId: "s", dataCategories: ["text"])!
        await state.record(.init(scope: scope, grantedAt: Date()))
        let record = ConsentRecord(confirmedAt: Date(), channel: .app, reason: .start,
            scopes: [.recording, .transcription, .aiAnalysis], purpose: "Besprechung", controller: "Test", retentionDays: 1)
        let log = ConsentLog(records: [record])
        let proof = ModelProtection.recording(purpose: .meetingMinutes, consent: log,
            segments: [.init(id: "a", start: 0, end: 10, text: "Synthetisch")])
        XCTAssertEqual(proof.intervals, [.init(start: 0, end: 10_000, purpose: ModelPurpose.meetingMinutes.rawValue)])
        await state.setSourceProtection(proof, subjectId: "s")
        let (currentScope, _) = try await state.consentScope(route: route, purpose: .meetingMinutes, subjectId: "s", dataCategories: ["text"])!
        await state.record(.init(scope: currentScope, grantedAt: Date()))
        let session = try await ModelGate.open(ProtectionEcho(route: route), purpose: .meetingMinutes,
            subjectId: "s", dataCategories: ["text"], state: state)
        _ = try await session.complete(.init(purpose: .meetingMinutes, messages: []))
        var revoked = proof; revoked.revoked = true
        await state.setSourceProtection(revoked, subjectId: "s")
        do {
            _ = try await ModelGate.open(ProtectionEcho(route: route), purpose: .meetingMinutes,
                subjectId: "s", dataCategories: ["text"], state: state)
            XCTFail("Widerruf im Quellspeicher sperrt trotz alter Modellzustimmung")
        } catch { XCTAssertEqual(error as? ModelFailure, .blockedByPolicy) }
    }

    func testSourceProtectionPreservesHigherClassAndConsentIntervals() async throws {
        let state = ModelAccessState(policy: .open)
        var source = try vectors().first { $0.id == "interval-gap-local" }!.state
        await state.setSourceProtection(source, subjectId: "s")
        do {
            _ = try await ModelGate.open(ProtectionEcho(route: .local(modelId: "test")), purpose: .meetingMinutes,
                subjectId: "s", dataCategories: ["text"], state: state)
            XCTFail("Quellschutz darf keine Intervalllücke schließen")
        } catch { XCTAssertEqual(error as? ModelFailure, .blockedByPolicy) }
        source = .ownText(purpose: .talk, classes: ["internal", "personal"])
        await state.setSourceProtection(source, subjectId: "s")
        let session = try await ModelGate.open(ProtectionEcho(route: .local(modelId: "test")), purpose: .talk,
            subjectId: "s", dataCategories: ["text"], state: state)
        XCTAssertEqual(session.resultDataClass, .personal)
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

    func testSourceChangeDiscardsResultWithoutActorUpdate() async throws {
        let route = ModelRoute.pcRelay(provider: "test", model: "test")
        let state = ModelAccessState(policy: .open, targets: [route: ModelResolvedTarget(vendor: "test", url: nil)])
        let (scope, _) = try await state.consentScope(route: route, purpose: .talk, subjectId: "s", dataCategories: ["text"])!
        await state.record(.init(scope: scope, grantedAt: Date()))
        let watch = AssistantContentWatch()
        var source = ModelProtection.ownText(purpose: .talk)
        source.generation = watch.modelGeneration.snapshot()
        await state.setSourceProtection(source, subjectId: "s")
        let (currentScope, _) = try await state.consentScope(route: route, purpose: .talk, subjectId: "s", dataCategories: ["text"])!
        await state.record(.init(scope: currentScope, grantedAt: Date()))
        let provider = ProtectionEcho(route: route, afterConfirm: { _ = watch.willChange() })
        let session = try await ModelGate.open(provider, purpose: .talk, subjectId: "s", dataCategories: ["text"], state: state)
        var received = 0
        do {
            for try await _ in session.stream(.init(purpose: .talk, messages: [])) { received += 1 }
            XCTFail("Quelländerung muss ohne nachgelagertes Actor-Update sperren")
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
    /// Expliziter synthetischer Nachweis für bestehende Provider-Tests. Die produktive
    /// Quellprüfung liest Aufnahme-Einwilligung und Klassifizierung aus den Quellspeichern.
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
