import EventKit
import Foundation

/// iPhone-only, read-only EventKit boundary (lva#1138, E7). Never instantiate
/// from app startup; the future Termine sheet owns its reader/store on MainActor.
@MainActor
final class EventKitCalendarStore: CalendarEventStore {
    private lazy var store = EKEventStore()
    private var isRequestingAccess = false

    var access: CalendarAccessState {
        CalendarAccessState(eventKitRawValue: EKEventStore.authorizationStatus(for: .event).rawValue)
    }

    /// The sole permission entry point, called only after an explicit user tap.
    /// Use the completion API to keep EKEventStore on MainActor in Swift 6:
    /// the arbitrary-queue callback captures only a Sendable continuation.
    func requestAccessFromUserAction() async throws {
        guard !isRequestingAccess, access.canRequestAccess else { return }
        isRequestingAccess = true
        defer { isRequestingAccess = false }
        _ = try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Bool, any Error>) in
            store.requestFullAccessToEvents { granted, error in
                if let error { continuation.resume(throwing: error) }
                else { continuation.resume(returning: granted) }
            }
        }
    }

    func events(in window: DateInterval) -> [CalendarEvent] {
        // Never fetch before full access (not even with write-only access).
        guard access.canReadEvents, window.duration > 0, window.duration.isFinite else { return [] }
        let predicate = store.predicateForEvents(withStart: window.start, end: window.end, calendars: nil)
        let values = store.events(matching: predicate).compactMap { event -> CalendarEvent? in
            guard let start = event.startDate, let end = event.endDate, end >= start else { return nil }
            // The occurrence date distinguishes instances of a recurring event.
            return CalendarEvent(id: "device:\(event.calendarItemIdentifier):\(start.timeIntervalSinceReferenceDate)",
                                 title: event.title ?? "", start: start, end: end,
                                 isAllDay: event.isAllDay,
                                 location: event.location,
                                 participantNames: event.attendees?.compactMap(\.name) ?? [])
        }
        guard access.canReadEvents else { return [] }
        return values.filter { $0.overlaps(window) }
    }
}
