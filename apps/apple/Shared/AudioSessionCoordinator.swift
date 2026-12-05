import AVFoundation

/// The only place allowed to mutate the application's audio session.
/// Playback joins the recording category unchanged, including while paused.
@MainActor
final class AudioSessionCoordinator {
    static let shared = AudioSessionCoordinator()
    private let ownership = AudioSessionOwnership()
    var blockReason: AudioSessionBlockReason? { ownership.blockReason }

    func acquire(_ owner: AudioCaptureOwner) throws -> AudioSessionOwnership.Lease {
        try ownership.acquire(owner)
    }

    func require(_ lease: AudioSessionOwnership.Lease?) throws { try ownership.require(lease) }
    func release(_ lease: AudioSessionOwnership.Lease?) { ownership.release(lease) }

    func prepareRecording(_ lease: AudioSessionOwnership.Lease?, mode: AVAudioSession.Mode = .default,
                          options: AVAudioSession.CategoryOptions = []) throws {
        try ownership.require(lease)
        let session = AVAudioSession.sharedInstance()
        try session.setCategory(.playAndRecord, mode: mode, options: options)
        #if os(iOS)
        try session.setActive(true)
        #endif
    }

    func preparePlayback() throws {
        guard !ownership.preservesRecordingSession else { return }
        let session = AVAudioSession.sharedInstance()
        try session.setCategory(.playback, mode: .spokenAudio)
        #if os(iOS)
        try session.setActive(true)
        #endif
    }

    func deactivate(_ lease: AudioSessionOwnership.Lease?) {
        guard (try? ownership.require(lease)) != nil else { return }
        #if os(iOS)
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        #endif
    }
}
