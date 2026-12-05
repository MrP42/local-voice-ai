import EventKit
import Foundation

/// Neben dem Adapter die einzige Stelle mit EventKit: nur der Name der Änderungsmeldung. Kein Store, keine Anfrage,
/// kein Lesen. Das Blatt „Termine“ lädt darauf neu, wenn sich der Kalender oder die Freigabe ändert.
enum CalendarChange {
    static let notification = Notification.Name.EKEventStoreChanged
}
