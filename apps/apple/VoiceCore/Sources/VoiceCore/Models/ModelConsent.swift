import Foundation

// Zustimmung und Prüfstelle der gemeinsamen Modellwahl (lva#801, lva#804).
// Aufbau (Codex-Review lva#810, Runde 4): EIN Actor `ModelAccessState` hält Kundenprofil, aufgelöste Routen und
// Zustimmungen mit monotoner Version. Ausstellen und Einlösen einer Berechtigung sind je ein Actor-Aufruf ohne
// Suspension, also atomar. Beim Einlösen (`confirm`, einmalig, unmittelbar vor dem Senden) wird der Stand neu
// bewertet und mit der Berechtigung verglichen (Route, Zweck, Gegenstand, Ziel, Anbieter, Geltungsbereich);
// jede Abweichung bricht ab. Aussteller sind `fileprivate`: außerhalb dieser Datei gibt es keinen Weg zu einer
// Berechtigung außer `ModelSession`.
// - Extern ist alles außer `.local`; Anzeige-Angaben der Auswahl werden nie vertraut.
// - Unbekannte Route (gelöschter Endpunkt, vom PC nicht gemeldet) = verboten.
// - Ohne geladenes Kundenprofil gilt `ModelPolicy.unknown` (nur lokal).

/// Synchroner Widerruf zwischen Einstellungsänderung und nachgelagerter Veröffentlichung im Actor.
public final class ModelEndpointGeneration: @unchecked Sendable {
    private let lock = NSLock()
    private var value: UInt64 = 0

    public init() {}
    public func invalidate() { lock.lock(); defer { lock.unlock() }; value &+= 1 }
    public func snapshot() -> Snapshot {
        lock.lock(); defer { lock.unlock() }
        return Snapshot(owner: self, value: value)
    }

    public struct Snapshot: Equatable, Sendable {
        fileprivate let owner: ModelEndpointGeneration
        fileprivate let value: UInt64
        public var isCurrent: Bool {
            owner.lock.lock(); defer { owner.lock.unlock() }
            return owner.value == value
        }
        public static func == (lhs: Self, rhs: Self) -> Bool { lhs.owner === rhs.owner && lhs.value == rhs.value }
    }
}

/// Aktuelle Konfiguration einer Route, wie die App sie gespeichert hat bzw. der PC sie meldet.
public struct ModelResolvedTarget: Equatable, Sendable {
    public let vendor: String
    /// Endpunkt: die Adresse, an die tatsächlich gesendet wird. PC-Relay: `nil`.
    public let url: URL?
    public let region: String?
    public let generation: ModelEndpointGeneration.Snapshot?
    public let configurationFingerprint: String?
    /// Vollständiges konfiguriertes Ziel, einschließlich Pfad; nie ein Wert aus dem Picker.
    public var protectionFingerprint: String {
        configurationFingerprint ?? "\(vendor.lowercased())|\(url?.absoluteString ?? "pc-relay")"
    }
    public init(vendor: String, url: URL?, region: String? = nil, generation: ModelEndpointGeneration.Snapshot? = nil,
                configurationFingerprint: String? = nil) {
        self.vendor = vendor; self.url = url; self.region = region; self.generation = generation
        self.configurationFingerprint = configurationFingerprint
    }
}

/// Geltungsbereich einer Zustimmung. Jede Abweichung macht sie ungültig.
public struct ModelConsentScope: Codable, Hashable, Sendable {
    public let subjectId: String
    public let purpose: ModelPurpose
    public let routeKey: String
    /// Kleingeschrieben.
    public let vendor: String
    /// `https://host:port` des Endpunkts bzw. `pc-relay`.
    public let destination: String
    public let configurationFingerprint: String?
    /// Sortiert, ohne Doppelte.
    public let dataCategories: [String]

    init(subjectId: String, purpose: ModelPurpose, route: ModelRoute, vendor: String, destination: String, dataCategories: [String],
         configurationFingerprint: String? = nil) {
        self.subjectId = subjectId; self.purpose = purpose; self.routeKey = route.key
        self.vendor = vendor.lowercased(); self.destination = destination
        self.dataCategories = Array(Set(dataCategories)).sorted()
        self.configurationFingerprint = configurationFingerprint
    }

    /// Eindeutiger Speicherschlüssel (JSON mit sortierten Schlüsseln, keine Trennzeichen-Mehrdeutigkeit).
    public var storageKey: String {
        let encoder = JSONEncoder(); encoder.outputFormatting = [.sortedKeys]
        return (try? encoder.encode(self)).map { String(decoding: $0, as: UTF8.self) } ?? ""
    }
}

/// Nachweis, dass die Person der Verarbeitung im Geltungsbereich zugestimmt hat.
public struct ModelConsentRecord: Codable, Hashable, Sendable {
    public let scope: ModelConsentScope
    public let grantedAt: Date
    public init(scope: ModelConsentScope, grantedAt: Date) { self.scope = scope; self.grantedAt = grantedAt }

    /// Text für Dialog und Nachweis. Keine Inhalte, nur Kategorien.
    public static func summary(choice: ModelChoice, scope: ModelConsentScope, vendor: String, region: String?) -> String {
        let place = region.map { " (Verarbeitung: \($0))" } ?? ""
        let via: String
        if case .pcRelay = choice.route { via = " über deinen PC" } else { via = "" }
        return "\(scope.dataCategories.joined(separator: ", ")) gehen\(via) an \(vendor)\(place) und werden dort mit \(choice.label) verarbeitet."
    }
}

/// Gemeinsamer, versionierter Zustand aller Modellfreigaben. Die App hält eine Instanz, setzt das Profil, die
/// Routen (Endpunkt-Einstellungen, Modellliste des PCs) und die Zustimmungen und speichert `consentRecords()`.
public actor ModelAccessState {
    public private(set) var version: UInt64 = 0
    private var policy: ModelPolicy
    private var targets: [String: ModelResolvedTarget]
    private var consents: [String: ModelConsentRecord]
    private var revokedScopes: Set<String> = []
    private var migrationRevokedSubjects: Set<String> = []
    private var protection: [String: ModelProtection] = [:]
    private var sourceProtection: Set<String> = []
    private let migrationSuiteName: String?

    private struct SourceConsentMigration: Codable {
        let version: Int
        let sourceScope: String
    }

    private var migrationDefaults: UserDefaults? {
        if let migrationSuiteName { return UserDefaults(suiteName: migrationSuiteName) }
        return .standard
    }

    /// Je erteiltem Nachweis genau einmal binden. Auch nach einem Neustart darf ein
    /// Alt-Nachweis keinen inzwischen geänderten Quellumfang übernehmen.
    private func migratedSourceScope(for record: ModelConsentRecord, sourceScope: String) throws -> String {
        guard let defaults = migrationDefaults else {
            throw ModelFailure.consentMissing
        }
        let key = "modelConsent.sourceMigration." + record.scope.storageKey + "."
            + String(record.grantedAt.timeIntervalSinceReferenceDate.bitPattern)
        if let data = defaults.data(forKey: key) {
            let migration = try JSONDecoder().decode(SourceConsentMigration.self, from: data)
            guard migration.version == 1 else { throw ModelFailure.consentMissing }
            return migration.sourceScope
        }
        let migration = SourceConsentMigration(version: 1, sourceScope: sourceScope)
        defaults.set(try JSONEncoder().encode(migration), forKey: key)
        return migration.sourceScope
    }

    /// Nur aus dem aktuellen Quell-/Raumstand befüllen, nicht aus Anzeigeangaben.
    /// Jede Änderung entwertet ausgestellte Berechtigungen und laufende Ergebnisse.
    public func setProtection(_ value: ModelProtection?, subjectId: String) {
        sourceProtection.remove(subjectId)
        protection[subjectId] = value; version &+= 1
    }

    /// Produktive Quelladapter liefern ihren Stand. Nur die bereits gültige, exakt passende
    /// Gesprächszustimmung wird migriert; ein Widerruf wird dadurch niemals neu erteilt.
    public func setSourceProtection(_ value: ModelProtection?, subjectId: String) {
        guard protection[subjectId] != value || !sourceProtection.contains(subjectId) else { return }
        sourceProtection.insert(subjectId)
        protection[subjectId] = value; version &+= 1
    }

    fileprivate func resultClass(subjectId: String) -> ModelDataClass? { protection[subjectId]?.highestClass }

    private func checkProtection(route: ModelRoute, purpose: ModelPurpose, subjectId: String, dataCategories: [String]) throws {
        guard var value = protection[subjectId] else {
            if route.isLocal { return } // Bestehende lokale Wege ohne zeitgebundene Gesprächsquellen.
            throw ModelFailure.blockedByPolicy
        }
        guard value.purpose == purpose.rawValue else { throw ModelFailure.consentMissing }
        guard value.generation?.isCurrent != false else { throw ModelFailure.stateChanged }
        let resolved = targets[route.key]
        if sourceProtection.contains(subjectId), !route.isLocal {
            // Widerruf bei jeder Prüfung beachten; den einmal migrierten Umfang nie neu binden.
            guard let (scope, _) = try consentScope(route: route, purpose: purpose, subjectId: subjectId,
                dataCategories: dataCategories), consents[scope.storageKey]?.scope == scope,
                let record = consents[scope.storageKey] else {
                throw ModelFailure.consentMissing
            }
            let migratedScope = try migratedSourceScope(for: record, sourceScope: value.sourceScope)
            value.data_scope = scope.storageKey + value.sourceScope
            value.consent = .init(purpose: purpose.rawValue, target: route.key,
                fingerprint: resolved?.protectionFingerprint ?? "", dataScope: scope.storageKey + migratedScope)
        }
        let target = ModelProtection.Target(id: route.key,
            fingerprint: route.isLocal ? "local" : (resolved?.protectionFingerprint ?? ""),
            kind: route.isLocal ? "local" : "relay", available: route.isLocal || resolved != nil)
        guard policy.permits(route: route, vendor: resolved?.vendor, classes: value.classes),
              value.decision(for: target) == "allowed" else { throw ModelFailure.blockedByPolicy }
    }


    public init(policy: ModelPolicy = .unknown, targets: [ModelRoute: ModelResolvedTarget] = [:], consents: [ModelConsentRecord] = [],
                migrationSuiteName: String? = nil) {
        self.migrationSuiteName = migrationSuiteName
        self.policy = policy
        self.targets = Dictionary(uniqueKeysWithValues: targets.map { ($0.key.key, $0.value) })
        self.consents = Dictionary(consents.map { ($0.scope.storageKey, $0) }, uniquingKeysWith: { _, b in b })
    }

    public func setPolicy(_ p: ModelPolicy) { policy = p; version &+= 1 }
    public func currentPolicy() -> ModelPolicy { policy }
    /// Atomar: nur bei echter Änderung übernehmen (dann neue Version); gleiche Profile lassen laufende Sitzungen gültig.
    @discardableResult public func updatePolicy(_ p: ModelPolicy) -> Bool {
        guard p != policy else { return false }
        policy = p; version &+= 1; return true
    }
    /// `nil` entfernt die Route (danach verboten).
    public func setTarget(_ target: ModelResolvedTarget?, for route: ModelRoute) { targets[route.key] = target; version &+= 1 }
    public func record(_ consent: ModelConsentRecord) {
        // Bewusste neue Erteilungen schon an den beim Dialog bekannten Umfang binden.
        if sourceProtection.contains(consent.scope.subjectId), let value = protection[consent.scope.subjectId] {
            guard (try? migratedSourceScope(for: consent, sourceScope: value.sourceScope)) != nil else { return }
        }
        revokedScopes.remove(consent.scope.storageKey)
        consents[consent.scope.storageKey] = consent; version &+= 1
    }
    /// Nur Quelladapter nach Prüfung ihrer gespeicherten Altzustimmung aufrufen.
    /// Wiederholtes Öffnen ändert einen bestehenden Nachweis nicht.
    public func adoptExistingConsent(_ scope: ModelConsentScope) {
        guard consents[scope.storageKey] == nil, !revokedScopes.contains(scope.storageKey),
              !migrationRevokedSubjects.contains(scope.subjectId) else { return }
        // Der alte Gesprächsadapter besitzt keinen Zeitstempel. Diesen ebenfalls nur
        // einmal erzeugen, sonst bekäme jede neue App-Sitzung eine neue Migration.
        guard let defaults = migrationDefaults else { return }
        let key = "modelConsent.adoptedLegacy." + scope.storageKey
        if let data = defaults.data(forKey: key) {
            guard let existing = try? JSONDecoder().decode(ModelConsentRecord.self, from: data),
                  existing.scope == scope else { return }
            record(existing)
        } else {
            let existing = ModelConsentRecord(scope: scope, grantedAt: Date())
            guard let data = try? JSONEncoder().encode(existing) else { return }
            defaults.set(data, forKey: key)
            record(existing)
        }
    }
    public func revoke(_ scope: ModelConsentScope) {
        revokedScopes.insert(scope.storageKey)
        consents[scope.storageKey] = nil; version &+= 1
    }
    public func revokeAll(subjectId: String) {
        migrationRevokedSubjects.insert(subjectId)
        consents = consents.filter { $0.value.scope.subjectId != subjectId }; version &+= 1
    }
    public func consentRecords() -> [ModelConsentRecord] { consents.values.sorted { $0.grantedAt < $1.grantedAt } }

    /// Geltungsbereich für eine Zustimmung (Dialog). Lokal: `nil`. Wirft `localOnly`, `unavailable`,
    /// `blockedByPolicy`, `insecureDestination`, `consentMissing` (keine Datenkategorie).
    public func consentScope(route: ModelRoute, purpose: ModelPurpose, subjectId: String,
                             dataCategories: [String]) throws -> (ModelConsentScope, ModelResolvedTarget)? {
        if purpose.localOnly && !route.isLocal { throw ModelFailure.localOnly }
        if route.isLocal { return nil }
        guard let target = targets[route.key] else { throw ModelFailure.unavailable }
        guard target.generation?.isCurrent != false else { throw ModelFailure.unavailable }
        guard policy.permits(route: route, vendor: target.vendor) else { throw ModelFailure.blockedByPolicy }
        guard !dataCategories.isEmpty else { throw ModelFailure.consentMissing }
        let destination: String
        switch route {
        case .local: return nil
        case .endpoint:
            guard let url = target.url, let origin = ModelGate.validatedOrigin(url) else { throw ModelFailure.insecureDestination }
            destination = origin
        case .pcRelay:
            guard target.url == nil else { throw ModelFailure.insecureDestination }
            destination = "pc-relay"
        }
        let scope = ModelConsentScope(subjectId: subjectId, purpose: purpose, route: route, vendor: target.vendor,
                                      destination: destination, dataCategories: dataCategories,
                                      configurationFingerprint: target.configurationFingerprint)
        return (scope, target)
    }

    /// Bewertet den aktuellen Stand (ohne Suspension).
    fileprivate func evaluate(route: ModelRoute, purpose: ModelPurpose, subjectId: String, dataCategories: [String]) throws -> ModelGrant {
        guard let resolved = try consentScope(route: route, purpose: purpose, subjectId: subjectId, dataCategories: dataCategories) else {
            try checkProtection(route: route, purpose: purpose, subjectId: subjectId, dataCategories: dataCategories)
            return ModelGrant(route: route, purpose: purpose, subjectId: subjectId, destination: nil, vendor: nil, scope: nil,
                              dataClass: protection[subjectId]?.highestClass)
        }
        let (scope, target) = resolved
        guard let record = consents[scope.storageKey], record.scope == scope else { throw ModelFailure.consentMissing }
        try checkProtection(route: route, purpose: purpose, subjectId: subjectId, dataCategories: dataCategories)
        return ModelGrant(route: route, purpose: purpose, subjectId: subjectId, destination: target.url, vendor: target.vendor, scope: scope,
                          dataClass: protection[subjectId]?.highestClass)
    }

    /// Stellt eine Berechtigung aus (atomar). Nur `ModelSession` ruft das auf.
    fileprivate func issue(route: ModelRoute, purpose: ModelPurpose, subjectId: String, dataCategories: [String]) throws -> ModelAuthorization {
        let grant = try evaluate(route: route, purpose: purpose, subjectId: subjectId, dataCategories: dataCategories)
        return ModelAuthorization(grant: grant, dataCategories: dataCategories, version: version, state: self)
    }

    /// Löst eine Berechtigung ein (atomar): einmalig, und nur wenn der aktuelle Stand genau dasselbe erlaubt.
    fileprivate func redeem(_ authorization: ModelAuthorization) throws {
        guard !redeemed.contains(authorization.id) else { throw ModelFailure.consentMissing }
        redeemed.insert(authorization.id)
        // Jede Änderung seit dem Ausstellen (auch hin und zurück) macht die Berechtigung ungültig.
        guard authorization.version == version else { throw ModelFailure.stateChanged }
        let now = try evaluate(route: authorization.grant.route, purpose: authorization.grant.purpose,
                               subjectId: authorization.grant.subjectId, dataCategories: authorization.dataCategories)
        guard now == authorization.grant else { throw ModelFailure.consentMissing }
        confirmed.insert(authorization.id)
    }
    fileprivate func validateResult(_ authorization: ModelAuthorization) throws {
        guard authorization.version == version else { throw ModelFailure.stateChanged }
        let now = try evaluate(route: authorization.grant.route, purpose: authorization.grant.purpose,
            subjectId: authorization.grant.subjectId, dataCategories: authorization.dataCategories)
        guard now == authorization.grant else { throw ModelFailure.stateChanged }
    }
    fileprivate func wasConfirmed(_ authorization: ModelAuthorization) -> Bool { confirmed.contains(authorization.id) }
    /// Prüfung und Freigabe ohne Suspension im selben Actor-Schritt wie der Widerruf.
    fileprivate func releaseResult(_ authorization: ModelAuthorization, events: [ModelEvent],
                                   into continuation: AsyncThrowingStream<ModelEvent, Error>.Continuation) throws {
        try validateResult(authorization)
        for event in events { continuation.yield(event) }
    }
    private var confirmed: Set<UUID> = []
    private var redeemed: Set<UUID> = []
}

/// Was eine Berechtigung erlaubt. Gleichheit = gleiche Route, Zweck, Gegenstand, Ziel, Anbieter, Geltungsbereich.
fileprivate struct ModelGrant: Equatable, Sendable {
    let route: ModelRoute
    let purpose: ModelPurpose
    let subjectId: String
    let destination: URL?
    let vendor: String?
    let scope: ModelConsentScope?
    let dataClass: ModelDataClass?
}

/// Ausgestellt nur von `ModelSession` über `ModelAccessState`. Provider senden nur nach `confirm()` und nur an `destination`.
public struct ModelAuthorization: Sendable {
    fileprivate let id = UUID()
    fileprivate let grant: ModelGrant
    fileprivate let dataCategories: [String]
    fileprivate let version: UInt64
    private let state: ModelAccessState

    fileprivate init(grant: ModelGrant, dataCategories: [String], version: UInt64, state: ModelAccessState) {
        self.grant = grant; self.dataCategories = dataCategories; self.version = version; self.state = state
    }

    public var route: ModelRoute { grant.route }
    public var purpose: ModelPurpose { grant.purpose }
    public var subjectId: String { grant.subjectId }
    /// Endpunkt: geprüfte Zieladresse. Lokal und PC-Relay: `nil`.
    public var destination: URL? { grant.destination }
    public var vendor: String? { grant.vendor }
    public var resultDataClass: ModelDataClass? { grant.dataClass }
    public var configurationFingerprint: String? { grant.scope?.configurationFingerprint }

    /// Unmittelbar vor dem Senden aufrufen (nach dem letzten eigenen `await`). Einmalig; prüft atomar,
    /// dass der aktuelle Stand genau diese Berechtigung noch erlaubt.
    public func confirm() async throws {
        try Task.checkCancellation()
        try await state.redeem(self)
        try Task.checkCancellation()
    }

    /// Darf an genau diese Adresse gesendet werden (Schema, Host, Port, Pfad gleich, keine Zugangsdaten)?
    public func permitsSending(to url: URL) -> Bool {
        guard let destination, url.user == nil, url.password == nil else { return false }
        return url.scheme?.lowercased() == destination.scheme?.lowercased()
            && url.host?.lowercased() == destination.host?.lowercased()
            && ModelGate.port(url) == ModelGate.port(destination)
            && url.path == destination.path
    }
}

/// Einstieg für Aufrufer und Prüfhelfer.
public enum ModelGate {
    /// Öffnet eine Sitzung und prüft sofort (frühe Fehlermeldung). Jeder Aufruf prüft erneut.
    public static func open(_ provider: any ModelProvider, purpose: ModelPurpose, subjectId: String, dataCategories: [String],
                            state: ModelAccessState) async throws -> ModelSession {
        let dataClass = await state.resultClass(subjectId: subjectId)
        let session = ModelSession(provider: provider, purpose: purpose, subjectId: subjectId, dataCategories: dataCategories,
                                   resultDataClass: dataClass, state: state)
        try await session.check()
        return session
    }

    /// `scheme://host:port` für https, http nur für Loopback und private Netze; keine Zugangsdaten in der Adresse.
    static func validatedOrigin(_ url: URL) -> String? {
        guard url.user == nil, url.password == nil, let scheme = url.scheme?.lowercased(),
              let host = url.host?.lowercased(), !host.isEmpty else { return nil }
        switch scheme {
        case "https": break
        case "http": guard isPrivateHost(host) else { return nil }
        default: return nil
        }
        return "\(scheme)://\(host):\(port(url))"
    }

    static func port(_ url: URL) -> Int { url.port ?? (url.scheme?.lowercased() == "http" ? 80 : 443) }

    /// Loopback, RFC 1918, Link-Local, IPv6 Loopback/ULA/Link-Local und `localhost`. Hostnamen sonst nie
    /// (für http im eigenen Netz die IP-Adresse eintragen).
    /// IPv4 nur als vollständige Punktschreibweise: genau vier Dezimalteile 0–255 ohne führende Nullen.
    public static func isPrivateHost(_ host: String) -> Bool {
        var h = host.lowercased()
        if h.hasPrefix("[") && h.hasSuffix("]") { h = String(h.dropFirst().dropLast()) }
        if h == "localhost" { return true }
        if h.contains(":") { return isPrivateIPv6(h) }
        if let ip = ipv4(h) {
            switch (ip[0], ip[1]) {
            case (127, _), (10, _), (192, 168), (169, 254): return true
            case (172, let b): return (16...31).contains(b)
            default: return false
            }
        }
        // Namen (auch `*.local`) sind nie privat: ihre Auflösung ist nicht an eine private Adresse gebunden.
        return false
    }

    /// Genau vier Dezimalteile 0–255, keine führenden Nullen, kein Hex/Oktal, nichts sonst.
    static func ipv4(_ h: String) -> [Int]? {
        let parts = h.split(separator: ".", omittingEmptySubsequences: false)
        guard parts.count == 4 else { return nil }
        var out: [Int] = []
        for p in parts {
            guard !p.isEmpty, p.count <= 3, p.allSatisfy({ $0 >= "0" && $0 <= "9" }), p == "0" || p.first != "0",
                  let v = Int(p), v <= 255 else { return nil }
            out.append(v)
        }
        return out
    }

    /// `::1`, ULA `fc00::/7`, Link-Local `fe80::/10`. Nur Hexziffern und Doppelpunkte, keine Zone, keine IPv4-Einbettung.
    static func isPrivateIPv6(_ h: String) -> Bool {
        let hex = Set("0123456789abcdef:")
        guard h.allSatisfy(hex.contains), h.filter({ $0 == ":" }).count >= 2, h.count <= 39 else { return false }
        if h == "::1" { return true }
        let groups = h.split(separator: ":", omittingEmptySubsequences: false)
        guard groups.allSatisfy({ $0.count <= 4 }), let first = groups.first, !first.isEmpty, let v = Int(first, radix: 16) else { return false }
        return (v & 0xfe00) == 0xfc00 || (v & 0xffc0) == 0xfe80
    }
}

/// Gebundene Sitzung aus `ModelGate.open`. Der einzige Weg zu einer Berechtigung.
public struct ModelSession: Sendable {
    public let provider: any ModelProvider
    public let purpose: ModelPurpose
    public let subjectId: String
    public let dataCategories: [String]
    /// Höchste Klasse sämtlicher Quellen einschließlich Raum und übernommener Ergebnisse.
    public let resultDataClass: ModelDataClass?
    private let state: ModelAccessState

    fileprivate init(provider: any ModelProvider, purpose: ModelPurpose, subjectId: String, dataCategories: [String],
                     resultDataClass: ModelDataClass?, state: ModelAccessState) {
        self.provider = provider; self.purpose = purpose; self.subjectId = subjectId; self.dataCategories = dataCategories; self.state = state
        self.resultDataClass = resultDataClass
    }

    /// Prüft jetzt, ohne zu senden.
    public func check() async throws {
        _ = try await state.issue(route: provider.route, purpose: purpose, subjectId: subjectId, dataCategories: dataCategories)
    }

    public func stream(_ request: ModelRequest) -> AsyncThrowingStream<ModelEvent, Error> {
        if Task.isCancelled { return AsyncThrowingStream { $0.finish(throwing: CancellationError()) } }
        let session = self
        return AsyncThrowingStream { continuation in
            let task = Task {
                do {
                    guard request.purpose == session.purpose else { throw ModelFailure.consentMissing }
                    // Ändert sich der Freigabestand zwischen Ausstellen und Einlösen, wird genau einmal neu
                    // ausgestellt (und neu geprüft), solange noch nichts geliefert wurde.
                    var attempt = 0
                    while true {
                        attempt += 1
                        var yielded = false
                        var issued: ModelAuthorization?
                        do {
                            let authorization = try await session.state.issue(route: session.provider.route, purpose: session.purpose,
                                                                              subjectId: session.subjectId, dataCategories: session.dataCategories)
                            issued = authorization
                            guard authorization.resultDataClass == session.resultDataClass else { throw ModelFailure.stateChanged }
                            try Task.checkCancellation()
                            var buffered: [ModelEvent] = []
                            var bufferedBytes = 0
                            for try await event in session.provider.stream(request, authorization: authorization) {
                                try Task.checkCancellation()
                                try await session.state.validateResult(authorization)
                                if session.provider.route.isLocal {
                                    yielded = true
                                    continuation.yield(event)
                                } else {
                                    if case .delta(let text) = event { bufferedBytes += text.utf8.count }
                                    guard bufferedBytes <= 4 * 1024 * 1024, buffered.count < 16_384 else {
                                        throw ModelFailure.contextExceeded
                                    }
                                    buffered.append(event)
                                }
                            }
                            try await session.state.releaseResult(authorization, events: buffered, into: continuation)
                            break
                        } catch ModelFailure.stateChanged {
                            guard !yielded, attempt < 2, let issued else { throw ModelFailure.stateChanged }
                            guard !(await session.state.wasConfirmed(issued)) else { throw ModelFailure.stateChanged }
                            continue
                        }
                    }
                    continuation.finish()
                } catch {
                    continuation.finish(throwing: ModelFailure.sanitized(error))
                }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    /// Sammelt den Strom zu einem Text; prüft den Abbruch vor dem ersten Ereignis.
    public func complete(_ request: ModelRequest) async throws -> String {
        try Task.checkCancellation()
        var text = ""
        for try await event in stream(request) {
            try Task.checkCancellation()
            if case .delta(let piece) = event { text += piece }
        }
        try Task.checkCancellation()
        return text
    }
}

/// Gewählte Route je Zweck. Fehlt sie oder ist sie nicht mehr erlaubt/vorhanden, gilt die erste lokale Wahl.
public enum ModelSelection {
    public static func settingsKey(_ purpose: ModelPurpose) -> String { "modelChoice.\(purpose.rawValue)" }

    public static func resolve(storedKey: String?, choices: [ModelChoice], purpose: ModelPurpose, policy: ModelPolicy) -> ModelChoice? {
        let usable = choices.filter { policy.permits($0) && (!purpose.localOnly || $0.route.isLocal) }
        if let key = storedKey, let hit = usable.first(where: { $0.id == key }) { return hit }
        return usable.first(where: { $0.route.isLocal })
    }
}

/// Brücke für bestehende Buch-/Assistenten-Sitzungen. Auch diese nutzen nur Tor-Sitzungen.
public struct SessionBookTalkModel: BookTalkModel {
    public let purpose: ModelPurpose
    private let openSession: @Sendable () async throws -> ModelSession
    public init(purpose: ModelPurpose, openSession: @escaping @Sendable () async throws -> ModelSession) {
        self.purpose = purpose; self.openSession = openSession
    }
    /// Die vorhandenen Gesprächssitzungen kennen diese Fehler für Kürzung und Wiederaufnahme.
    public static func legacyError(_ error: Error) -> Error {
        guard let failure = error as? ModelFailure else { return ModelFailure.sanitized(error) }
        switch failure {
        case .contextExceeded, .provider(.contextTooLong): return BookTalkModelError.contextOverflow
        case .timeout: return BookTalkModelError.timeout
        case .provider(.network): return BookTalkModelError.offline
        case .unavailable: return BookTalkModelError.unavailable
        case .consentMissing: return BookTalkModelError.notAllowed
        default: return ModelFailure.sanitized(error)
        }
    }
    public func stream(instructions: String, prompt: String, maxTokens: Int) -> AsyncThrowingStream<String, Error> {
        AsyncThrowingStream { continuation in
            let task = Task {
                do {
                    let session = try await openSession()
                    let request = ModelRequest(purpose: purpose,
                        messages: [.init(role: .system, text: instructions), .init(role: .user, text: prompt)], maxTokens: maxTokens)
                    for try await event in session.stream(request) {
                        if case .delta(let piece) = event { continuation.yield(piece) }
                    }
                    continuation.finish()
                } catch { continuation.finish(throwing: Self.legacyError(error)) }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }
}
