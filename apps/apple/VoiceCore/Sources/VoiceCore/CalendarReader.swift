import Foundation

public enum CalendarAccessState: Equatable, Sendable {
    case notDetermined, denied, restricted, writeOnly, fullAccess, unknown

    /// Stable EventKit raw values. Legacy `authorized` is the same value (3)
    /// as `fullAccess`; unknown future values must never enable reading.
    public init(eventKitRawValue: Int) {
        switch eventKitRawValue {
        case 0: self = .notDetermined
        case 1: self = .restricted
        case 2: self = .denied
        case 3: self = .fullAccess
        case 4: self = .writeOnly
        default: self = .unknown
        }
    }

    public var canReadEvents: Bool { self == .fullAccess }
    public var canRequestAccess: Bool { self == .notDetermined || self == .writeOnly }
}

/// Civil days in the user's calendar/time zone, not fixed 24-hour durations.
/// Upcoming means the next 30 days after today; past means the 30 days before today.
public enum CalendarTimeWindow: Sendable {
    case today, upcoming, past

    public func interval(relativeTo now: Date = Date(), calendar: Calendar = .current) -> DateInterval? {
        guard let today = calendar.dateInterval(of: .day, for: now) else { return nil }
        switch self {
        case .today: return today
        case .upcoming:
            guard let end = calendar.date(byAdding: .day, value: 30, to: today.end) else { return nil }
            return DateInterval(start: today.end, end: end)
        case .past:
            guard let start = calendar.date(byAdding: .day, value: -30, to: today.start) else { return nil }
            return DateInterval(start: start, end: today.start)
        }
    }
}

/// Deliberately no write or transport operations. Store and reader share the
/// MainActor so that a non-Sendable platform store never crosses an actor boundary.
@MainActor
public protocol CalendarEventStore: AnyObject {
    var access: CalendarAccessState { get }
    func requestAccessFromUserAction() async throws
    func events(in window: DateInterval) throws -> [CalendarEvent]
}

@MainActor
public final class CalendarReader {
    private let store: any CalendarEventStore
    public private(set) var isRequestingAccess = false
    /// Read live: a revocation in Settings must not leave a cached access grant.
    public var access: CalendarAccessState { store.access }

    /// Creating the reader is inert: no permission request and no event fetch.
    public init(store: any CalendarEventStore) { self.store = store }

    /// Only call from an explicit user action, never init/onAppear/scene changes.
    /// Does not fetch events, import fields or enable model forwarding.
    public func requestAccessFromUserAction() async throws {
        guard !isRequestingAccess, access.canRequestAccess else { return }
        isRequestingAccess = true
        defer { isRequestingAccess = false }
        try await store.requestAccessFromUserAction()
    }

    /// Without read access, own drafts remain usable with no error. Genuine
    /// store failures still throw. Nothing is cached, persisted or transmitted.
    public func events(in window: DateInterval, drafts: [CalendarEvent] = []) throws -> [CalendarEvent] {
        guard window.duration > 0, window.duration.isFinite else { return [] }
        var values = drafts
        if access.canReadEvents {
            let deviceEvents = try store.events(in: window)
            // Discard a result if the system revoked permission during the read.
            if access.canReadEvents { values += deviceEvents }
        }
        return values.filter { $0.overlaps(window) }.sorted {
            if $0.start != $1.start { return $0.start < $1.start }
            return $0.id < $1.id
        }
    }
}
