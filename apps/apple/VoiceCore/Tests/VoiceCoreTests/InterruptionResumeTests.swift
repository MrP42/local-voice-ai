import XCTest
@testable import VoiceCore

final class InterruptionResumeTests: XCTestCase {
    private let t0 = Date(timeIntervalSince1970: 1_000_000)

    func testNaviAnsageMitShouldResumeSetztFort() {
        var r = InterruptionResume()
        r.began(at: t0, wasPlaying: true, appWasSuspended: false)
        XCTAssertTrue(r.pending)
        XCTAssertTrue(r.ended(shouldResume: true))
        XCTAssertFalse(r.pending)
    }

    func testLangerAnrufMitShouldResumeSetztFort() {
        var r = InterruptionResume()
        r.began(at: t0, wasPlaying: true, appWasSuspended: false)
        XCTAssertTrue(r.ended(shouldResume: true))
    }

    func testOhneShouldResumeBleibtStehen() {
        var r = InterruptionResume()
        r.began(at: t0, wasPlaying: true, appWasSuspended: false)
        XCTAssertFalse(r.ended(shouldResume: false))
        XCTAssertFalse(r.pending)
    }

    func testKopfhoererWegWaehrendUnterbrechungKeinLautsprecher() {
        var r = InterruptionResume()
        r.began(at: t0, wasPlaying: true, appWasSuspended: false)
        r.routeLost()
        XCTAssertFalse(r.ended(shouldResume: true))
    }

    func testNichtsLiefNichtsFortsetzen() {
        var r = InterruptionResume()
        r.began(at: t0, wasPlaying: false, appWasSuspended: false)
        XCTAssertFalse(r.pending)
        XCTAssertFalse(r.ended(shouldResume: true))
    }

    func testAngehalteneAppZaehltNicht() {
        var r = InterruptionResume()
        r.began(at: t0, wasPlaying: true, appWasSuspended: true)
        XCTAssertFalse(r.ended(shouldResume: true))
    }

    func testEigenePauseWaehrendAnsageVerhindertFortsetzen() {
        var r = InterruptionResume()
        r.began(at: t0, wasPlaying: true, appWasSuspended: false)
        r.userActed()
        XCTAssertFalse(r.ended(shouldResume: true))
    }

    func testEndeOhneBeginnUndDoppeltesEnde() {
        var r = InterruptionResume()
        XCTAssertFalse(r.ended(shouldResume: true))
        r.began(at: t0, wasPlaying: true, appWasSuspended: false)
        XCTAssertTrue(r.ended(shouldResume: true))
        XCTAssertFalse(r.ended(shouldResume: true))
    }

    func testZweiteAnsageNachFortsetzen() {
        var r = InterruptionResume()
        r.began(at: t0, wasPlaying: true, appWasSuspended: false)
        XCTAssertTrue(r.ended(shouldResume: true))
        r.began(at: t0.addingTimeInterval(60), wasPlaying: true, appWasSuspended: false)
        XCTAssertTrue(r.ended(shouldResume: true))
    }
}
