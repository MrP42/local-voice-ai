import XCTest
@testable import VoiceCore

final class InterruptionResumeTests: XCTestCase {
    private let t0 = Date(timeIntervalSince1970: 1_000_000)

    func testNaviAnsageMitShouldResumeSetztFort() {
        var r = InterruptionResume()
        r.began(at: t0, wasPlaying: true, appWasSuspended: false)
        XCTAssertTrue(r.pending)
        XCTAssertTrue(r.ended(at: t0.addingTimeInterval(4), shouldResume: true))
        XCTAssertFalse(r.pending)
    }

    func testLangerAnrufMitShouldResumeSetztFort() {
        var r = InterruptionResume()
        r.began(at: t0, wasPlaying: true, appWasSuspended: false)
        XCTAssertTrue(r.ended(at: t0.addingTimeInterval(1800), shouldResume: true))
    }

    func testKurzOhneShouldResumeSetztFort() {
        var r = InterruptionResume()
        r.began(at: t0, wasPlaying: true, appWasSuspended: false)
        XCTAssertTrue(r.ended(at: t0.addingTimeInterval(InterruptionResume.shortLimit), shouldResume: false))
    }

    func testLangOhneShouldResumeBleibtStehen() {
        var r = InterruptionResume()
        r.began(at: t0, wasPlaying: true, appWasSuspended: false)
        XCTAssertFalse(r.ended(at: t0.addingTimeInterval(InterruptionResume.shortLimit + 1), shouldResume: false))
    }

    func testUhrRueckwaertsOhneShouldResumeBleibtStehen() {
        var r = InterruptionResume()
        r.began(at: t0, wasPlaying: true, appWasSuspended: false)
        XCTAssertFalse(r.ended(at: t0.addingTimeInterval(-5), shouldResume: false))
    }

    func testNichtsLiefNichtsFortsetzen() {
        var r = InterruptionResume()
        r.began(at: t0, wasPlaying: false, appWasSuspended: false)
        XCTAssertFalse(r.pending)
        XCTAssertFalse(r.ended(at: t0.addingTimeInterval(3), shouldResume: true))
    }

    func testAngehalteneAppZaehltNicht() {
        var r = InterruptionResume()
        r.began(at: t0, wasPlaying: true, appWasSuspended: true)
        XCTAssertFalse(r.ended(at: t0.addingTimeInterval(3), shouldResume: true))
    }

    func testEigenePauseWaehrendAnsageVerhindertFortsetzen() {
        var r = InterruptionResume()
        r.began(at: t0, wasPlaying: true, appWasSuspended: false)
        r.userActed()
        XCTAssertFalse(r.ended(at: t0.addingTimeInterval(3), shouldResume: true))
    }

    func testEndeOhneBeginnUndDoppeltesEnde() {
        var r = InterruptionResume()
        XCTAssertFalse(r.ended(at: t0, shouldResume: true))
        r.began(at: t0, wasPlaying: true, appWasSuspended: false)
        XCTAssertTrue(r.ended(at: t0.addingTimeInterval(2), shouldResume: true))
        XCTAssertFalse(r.ended(at: t0.addingTimeInterval(3), shouldResume: true))
    }

    func testZweiteAnsageNachFortsetzen() {
        var r = InterruptionResume()
        r.began(at: t0, wasPlaying: true, appWasSuspended: false)
        XCTAssertTrue(r.ended(at: t0.addingTimeInterval(3), shouldResume: true))
        r.began(at: t0.addingTimeInterval(60), wasPlaying: true, appWasSuspended: false)
        XCTAssertTrue(r.ended(at: t0.addingTimeInterval(64), shouldResume: false))
    }
}
