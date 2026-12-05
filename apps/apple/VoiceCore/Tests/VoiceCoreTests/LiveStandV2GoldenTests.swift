import Foundation
import XCTest
@testable import VoiceCore

final class LiveStandV2GoldenTests: XCTestCase {
    private struct Expected: Decodable {
        var stand: String
        var verworfen: [StandRejection]
    }
    private struct Fixture: Decodable {
        var name: String
        var ausgang: LiveState?
        var segmente: [StandSegment]
        var schritte: [StandStep]
        var erwartet: Expected
        var merge: Bool?
    }
    private func directory() -> URL {
        if let override = ProcessInfo.processInfo.environment["STAND_FIXTURES"] { return URL(fileURLWithPath: override) }
        var root = URL(fileURLWithPath: #filePath).resolvingSymlinksInPath()
        for _ in 0..<6 { root.deleteLastPathComponent() }
        return root.appendingPathComponent("tooling/fixtures/stand")
    }
    private func check(_ fixture: Fixture, _ steps: [StandStep]) throws {
        let initial = try fixture.ausgang.map(StandMigration.archive)
        var log = StandLog(initial: initial, segments: fixture.segmente)
        for step in steps {
            log.merge([step])
            // Materialize each prefix to exercise out-of-order late arrival.
            _ = try log.result()
        }
        let result = try log.result()
        XCTAssertEqual(Data(try result.stand.canonicalJSON().utf8), Data(fixture.erwartet.stand.utf8), fixture.name)
        XCTAssertEqual(result.rejections, fixture.erwartet.verworfen, fixture.name)
        log.merge(steps)
        XCTAssertEqual(Data(try log.result().stand.canonicalJSON().utf8), Data(fixture.erwartet.stand.utf8), "duplicate log: \(fixture.name)")
        if let v1 = fixture.ausgang, let archived = initial {
            let migrated = try v1.standV2()
            let opened = try StandMigration.open(JSONEncoder().encode(v1))
            XCTAssertEqual(Data(try opened.canonicalJSON().utf8), Data(try migrated.canonicalJSON().utf8), "open native v1")
            let reopened = try StandMigration.open(Data(migrated.canonicalJSON().utf8))
            XCTAssertEqual(Data(try reopened.canonicalJSON().utf8), Data(try migrated.canonicalJSON().utf8), "v1 twice")
            let replayed = try StandReducer.reduce(v1.standV2Steps(), segments: [])
            XCTAssertEqual(Data(try replayed.stand.canonicalJSON().utf8), Data(try migrated.canonicalJSON().utf8), "migration steps")
            XCTAssertEqual(migrated.legacy_v1, archived)
        }
    }
    private func permutations(_ fixture: Fixture, _ steps: [StandStep], _ index: Int) throws {
        if index == steps.count { try check(fixture, steps); return }
        var next = steps
        for i in index..<next.count {
            next.swapAt(index, i)
            try permutations(fixture, next, index + 1)
            next.swapAt(index, i)
        }
    }
    func testSharedStandVectorsAndEveryMergePermutation() throws {
        let files = try FileManager.default.contentsOfDirectory(at: directory(), includingPropertiesForKeys: nil)
            .filter { $0.pathExtension == "json" }.sorted { $0.lastPathComponent < $1.lastPathComponent }
        XCTAssertGreaterThanOrEqual(files.count, 13)
        for file in files {
            let fixture = try JSONDecoder().decode(Fixture.self, from: Data(contentsOf: file))
            try check(fixture, fixture.schritte)
            if fixture.merge == true { try permutations(fixture, fixture.schritte, 0) }
        }
    }
}
