import XCTest
@testable import VoiceCore

final class AudioSessionOwnershipTests: XCTestCase {
    func testMeetingRejectsEveryCompetingCaptureAndStaleRelease() async throws {
        try await MainActor.run {
            let gate = AudioSessionOwnership()
            let meeting = try gate.acquire(.liveMeeting)
            let owners: [AudioCaptureOwner] = [.voiceNote, .assistant, .dictation, .bookTalk, .liveMeeting]
            for owner in owners {
                XCTAssertThrowsError(try gate.acquire(owner)) {
                    XCTAssertEqual($0 as? AudioSessionBlockReason, .captureInUse(.liveMeeting))
                }
            }
            XCTAssertTrue(gate.preservesRecordingSession)
            try gate.require(meeting)
            gate.release(meeting)
            let next = try gate.acquire(.dictation)
            gate.release(meeting)
            XCTAssertThrowsError(try gate.require(meeting))
            XCTAssertEqual(gate.blockReason, .captureInUse(.dictation))
            try gate.require(next)
            gate.release(next)
            XCTAssertFalse(gate.preservesRecordingSession)
            XCTAssertNil(gate.blockReason)
        }
    }

    func testOtherCaptureAlreadyStartingRejectsMeeting() async throws {
        try await MainActor.run {
            let gate = AudioSessionOwnership()
            let note = try gate.acquire(.voiceNote)
            XCTAssertThrowsError(try gate.acquire(.liveMeeting))
            gate.release(nil)
            try gate.require(note)
            gate.release(note)
            XCTAssertNoThrow(try gate.acquire(.liveMeeting))
        }
    }

    func testDurationDeduplicatesAndLimitsSceneBurstsToOneSecond() {
        var clock = LiveDurationThrottle()
        XCTAssertNil(clock.update(0.9, now: 0))
        XCTAssertEqual(clock.update(1.1, now: 1), 1)
        XCTAssertNil(clock.update(1.9, now: 1.1))
        XCTAssertNil(clock.update(2.2, now: 1.2))
        XCTAssertEqual(clock.update(3.2, now: 2), 3)
        XCTAssertNil(clock.update(3.8, now: 8)) // paused
        XCTAssertNil(clock.update(.infinity, now: 9))
        XCTAssertNil(clock.update(-1, now: 9))
        XCTAssertEqual(clock.update(4, now: 9), 4)
    }

    func testFinishFlushesLatestDurationInsideThrottleWindow() {
        var clock = LiveDurationThrottle()
        XCTAssertEqual(clock.update(1.1, now: 1), 1)
        XCTAssertNil(clock.update(2.2, now: 1.2))
        XCTAssertNil(clock.update(3.9, now: 1.3))
        XCTAssertEqual(clock.seconds, 1)
        XCTAssertEqual(clock.flush(), 3)
        XCTAssertEqual(clock.seconds, 3)
    }

    func testInvalidDurationDoesNotReplacePendingEndDuration() {
        var clock = LiveDurationThrottle()
        XCTAssertEqual(clock.update(1, now: 1), 1)
        XCTAssertNil(clock.update(2.9, now: 1.2))
        XCTAssertNil(clock.update(.infinity, now: 1.3))
        XCTAssertNil(clock.update(-1, now: 1.3))
        XCTAssertNil(clock.update(10, now: .nan))
        XCTAssertEqual(clock.flush(), 2)
    }
}
