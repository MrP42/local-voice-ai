import Foundation

/// Kundenprofil für die Modellwahl. `locked`: Nutzer kann es nicht ändern.
/// Standard ist geschlossen: solange kein Profil geladen ist, gilt `.unknown` und alles Externe ist verboten.
public struct ModelPolicy: Codable, Equatable, Sendable {
    public var externalAllowed: Bool
    /// `nil` = alle Anbieter; sonst nur diese (Vergleich ohne Groß-/Kleinschreibung).
    public var allowedVendors: Set<String>?
    public var locked: Bool
    /// Fehlende Klassenfreigabe sperrt externe Routen; `personal`/`confidential` bleiben lokal.
    public var allowedDataClasses: Set<ModelDataClass>? = nil

    public init(externalAllowed: Bool = false, allowedVendors: Set<String>? = nil, locked: Bool = false,
                allowedDataClasses: Set<ModelDataClass>? = [.public, .intern]) {
        self.externalAllowed = externalAllowed; self.allowedVendors = allowedVendors; self.locked = locked
        self.allowedDataClasses = allowedDataClasses
    }

    /// Profil noch nicht geladen oder unlesbar: nur lokal.
    public static let unknown = ModelPolicy(externalAllowed: false, locked: true)
    /// Vom Kundenprofil gesperrt: nur lokal.
    public static let localOnly = ModelPolicy(externalAllowed: false, locked: true)
    /// Private Nutzung ohne Einschränkung; nur ausdrücklich setzen.
    public static let open = ModelPolicy(externalAllowed: true)

    /// Darf diese Route mit diesem Anbieter genutzt werden? `vendor` kommt aus der Auflösung, nicht aus der Anzeige.
    public func permits(route: ModelRoute, vendor: String?) -> Bool {
        if route.isLocal { return true }
        guard externalAllowed else { return false }
        guard let allowed = allowedVendors else { return true }
        guard let vendor = vendor?.lowercased(), !vendor.isEmpty else { return false }
        return allowed.contains { $0.lowercased() == vendor }
    }

    /// Nur für die Anzeige in der Auswahl. Die verbindliche Prüfung macht `ModelGate`.
    public func permits(_ choice: ModelChoice) -> Bool { permits(route: choice.route, vendor: choice.vendor) }

    public func permits(route: ModelRoute, vendor: String?, classes: [String]) -> Bool {
        guard permits(route: route, vendor: vendor), !classes.isEmpty else { return false }
        let known = classes.compactMap(ModelDataClass.init(rawValue:))
        guard known.count == classes.count else { return false }
        if route.isLocal { return true }
        guard let allowedDataClasses else { return false }
        return known.allSatisfy { $0.rank <= ModelDataClass.intern.rank && allowedDataClasses.contains($0) }
    }
}


/// R2a: Drahtnamen entsprechen der Ablage. `internal` ist Swift-Schlüsselwort.
public enum ModelDataClass: String, Codable, CaseIterable, Hashable, Sendable {
    case `public`, intern = "internal", confidential, personal
    public var rank: Int {
        switch self { case .public: return 0; case .intern: return 1; case .confidential: return 2; case .personal: return 3 }
    }
}
