import Combine
import Foundation

/// Schnittstelle für die Aufnahme-Kapsel; verwendet dieselbe Sitzung, Datei und
/// Wiederherstellung wie Besprechungen. Die sichtbare Verdrahtung erfolgt im UI-Strang.
@MainActor
final class DictationModel: ObservableObject {
    enum Phase: Equatable { case ready, recording, paused, saving }

    private var model: LiveMeetingModel
    private var observation: AnyCancellable?
    private let finish: LiveMeetingModel.Finish

    init(finish: @escaping LiveMeetingModel.Finish = { url, session in
        await MeetingLibrary.shared.importLive(url, session)
    }) {
        self.finish = finish
        model = LiveMeetingModel(finish: finish)
        observe()
    }

    var phase: Phase {
        switch model.phase {
        case .idle, .finished: return .ready
        case .recording: return .recording
        case .paused, .awaitingConsent: return .paused
        case .starting, .savingConsent, .stopping: return .saving
        }
    }
    var seconds: Double { model.seconds }
    var level: Double { model.level }
    var kind: MeetingKind { model.kind }
    var error: String? { model.error }
    var captureBlockReason: AudioSessionBlockReason? { model.captureBlockReason }
    var hint: String? { model.hint }
    var requiresMeetingConsent: Bool { model.phase == .awaitingConsent }
    var audioPosition: Double { model.audioPosition }

    func start() async {
        if model.phase == .finished {
            model = LiveMeetingModel(finish: finish)
            observe()
        }
        await model.startDictation()
    }
    func stop() async { await model.stop() }
    func pause() { model.pause() }
    func resume() { model.resume() }
    /// Sperrt den Ton synchron, bevor die Oberfläche das Einwilligungsblatt öffnet.
    func personJoined() { model.requestJoin() }
    func confirmJoin(_ record: ConsentRecord) async { await model.confirmJoin(record) }

    private func observe() {
        observation = model.objectWillChange.sink { [weak self] _ in self?.objectWillChange.send() }
    }
}
