import Foundation
import SwiftUI

/// Eigene Planungsentwürfe am iPhone (lva#1138): eine JSON-Datei in der App, geschützt, nicht im Backup, ohne Abgleich.
/// Gerätetermine kommen hier nie an; gesichert wird nur, was im Formular „Termin planen“ eingegeben wurde.
@MainActor
final class CalendarDraftStore: ObservableObject {
    static let shared = make()

    private static func make() -> CalendarDraftStore {
        #if DEBUG
        if let probe = CalendarProbe.draftFile() { return CalendarDraftStore(file: probe) }
        #endif
        return CalendarDraftStore(file: defaultFile)
    }

    static var defaultFile: URL {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("Termine", isDirectory: true).appendingPathComponent("entwuerfe.json")
    }

    @Published private(set) var file = MeetingPlanDrafts()
    /// Meldung zum Lesen oder Sichern; `nil`, wenn alles in Ordnung ist.
    @Published private(set) var problem: String?
    private let url: URL
    private var loaded = false
    /// Die vorhandene Datei war nicht lesbar: Dann wird sie nicht überschrieben.
    private var locked = false

    init(file url: URL) { self.url = url }

    /// Liest die Datei beim ersten Öffnen des Blatts, nicht beim App-Start.
    func loadIfNeeded() {
        guard !loaded else { return }
        loaded = true
        guard FileManager.default.fileExists(atPath: url.path) else { return }
        do {
            file = try MeetingPlanDrafts.decode(Data(contentsOf: url))
        } catch MeetingPlanDrafts.Failure.newerVersion {
            locked = true
            problem = "Die Entwürfe stammen aus einer neueren Version von Local Voice. Sie bleiben unverändert, bis die App aktualisiert ist."
        } catch {
            locked = true
            problem = "Die Entwürfe ließen sich nicht lesen. Die Datei bleibt unverändert."
        }
    }

    /// Bevorstehende Entwürfe für den Vorschlag über der Aufnahme-Kapsel; liest die Datei, falls das Blatt noch nie offen war.
    func upcoming() -> [MeetingPlanDraft] {
        loadIfNeeded()
        return file.list(.upcoming)
    }

    /// Sichert den Entwurf. `false`, wenn nichts gesichert wurde; der Grund steht in `problem`.
    @discardableResult
    func save(_ draft: MeetingPlanDraft) -> Bool {
        change { try $0.save(draft) != nil }
    }

    @discardableResult
    func remove(_ id: UUID) -> Bool {
        change { $0.remove(id); return true }
    }

    private func change(_ apply: (inout MeetingPlanDrafts) throws -> Bool) -> Bool {
        loadIfNeeded()
        guard !locked else { return false }
        var next = file
        do {
            guard try apply(&next) else { return false }
            try write(next)
        } catch MeetingPlanDrafts.Failure.full {
            problem = "Mehr als \(MeetingPlanDrafts.maxDrafts) Entwürfe gehen nicht. Lösche zuerst einen alten Entwurf."
            return false
        } catch {
            problem = "Der Entwurf ließ sich nicht sichern."
            return false
        }
        file = next
        problem = nil
        return true
    }

    private func write(_ value: MeetingPlanDrafts) throws {
        var folder = url.deletingLastPathComponent()
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try folder.setResourceValues(values)
        try value.encoded().write(to: url, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }
}
