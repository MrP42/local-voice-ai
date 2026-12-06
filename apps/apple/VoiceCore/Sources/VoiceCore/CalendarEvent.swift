import Foundation

/// Local display values only. Do not pass an event to a conversation, prompt,
/// persistence or sync; obtain the permitted fields for that purpose instead.
/// No EventKit objects, attendee addresses, URLs or calendar notes are retained.
public struct CalendarEvent: Equatable, Sendable, Identifiable {
    public let id: String
    public let title: String
    public let start: Date
    public let end: Date
    /// Calendar-provided time semantics, never inferred from midnight bounds.
    public let isAllDay: Bool
    public let location: String?
    public let participantNames: [String]
    /// Only an explicitly authored agenda (e.g. an own draft), never calendar notes.
    public let agenda: String?
    /// False for drafts without a start; their placeholder dates are not a schedule.
    public let hasSchedule: Bool

    public init(id: String, title: String, start: Date, end: Date, isAllDay: Bool = false, location: String? = nil,
                participantNames: [String] = [], agenda: String? = nil, hasSchedule: Bool = true) {
        self.id = id
        self.title = title
        self.start = start
        self.end = end
        self.isAllDay = isAllDay
        self.location = location
        self.participantNames = participantNames
        self.agenda = agenda
        self.hasSchedule = hasSchedule
    }

    /// Half-open windows: an event ending at the start belongs to the past;
    /// a zero-duration appointment at the start still belongs to this window.
    public func overlaps(_ window: DateInterval) -> Bool {
        guard end >= start else { return false }
        if start == end { return start >= window.start && start < window.end }
        return start < window.end && end > window.start
    }

    public func conversationFields(using permissions: CalendarSharingPermissions = .init()) -> CalendarEventFields {
        fields(allowing: permissions.conversation)
    }

    /// Both gates must allow each field. This only projects values locally;
    /// it is no permission to contact a model/provider or to sync anything.
    public func modelFields(using permissions: CalendarSharingPermissions = .init()) -> CalendarEventFields {
        fields(allowing: permissions.conversation.intersection(permissions.model))
    }

    private func fields(allowing allowed: CalendarFieldPermissions) -> CalendarEventFields {
        CalendarEventFields(title: allowed.title ? title : nil,
                            start: allowed.time && hasSchedule ? start : nil, end: allowed.time && hasSchedule ? end : nil,
                            isAllDay: allowed.time && hasSchedule ? isAllDay : nil,
                            location: allowed.location ? location : nil,
                            participantNames: allowed.participants ? participantNames : nil,
                            agenda: allowed.agenda ? agenda : nil)
    }
}

/// The UI keeps these values per selected event and conversation, in memory.
/// Never derive them from OS access or reuse them as a global consent setting.
public struct CalendarSharingPermissions: Equatable, Sendable {
    public var conversation: CalendarFieldPermissions
    public var model: CalendarFieldPermissions

    public init(conversation: CalendarFieldPermissions = .init(), model: CalendarFieldPermissions = .init()) {
        self.conversation = conversation
        self.model = model
    }
}

public struct CalendarFieldPermissions: Equatable, Sendable {
    public var title: Bool
    public var time: Bool
    public var location: Bool
    public var participants: Bool
    public var agenda: Bool

    public init(title: Bool = false, time: Bool = false, location: Bool = false,
                participants: Bool = false, agenda: Bool = false) {
        self.title = title
        self.time = time
        self.location = location
        self.participants = participants
        self.agenda = agenda
    }

    fileprivate func intersection(_ other: Self) -> Self {
        Self(title: title && other.title, time: time && other.time,
             location: location && other.location, participants: participants && other.participants,
             agenda: agenda && other.agenda)
    }
}

/// A projection contains no event identifier or implicit metadata. Nil means
/// not released; even an empty participant list is absent without permission.
public struct CalendarEventFields: Equatable, Sendable {
    public let title: String?
    public let start: Date?
    public let end: Date?
    public let isAllDay: Bool?
    public let location: String?
    public let participantNames: [String]?
    public let agenda: String?

    public init(title: String? = nil, start: Date? = nil, end: Date? = nil, isAllDay: Bool? = nil, location: String? = nil,
                participantNames: [String]? = nil, agenda: String? = nil) {
        self.title = title
        self.start = start
        self.end = end
        self.isAllDay = isAllDay
        self.location = location
        self.participantNames = participantNames
        self.agenda = agenda
    }
}
