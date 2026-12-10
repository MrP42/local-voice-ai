import XCTest
@testable import VoiceCore

@MainActor
final class CalendarTakeoverTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)
    private func event(allDay: Bool = false, hasSchedule: Bool = true) -> CalendarEvent {
        CalendarEvent(id: "device:synthetic-private-id", title: "Nur Gesprächstitel", start: now,
                      end: now.addingTimeInterval(600), isAllDay: allDay, location: "Nur Gesprächsraum",
                      participantNames: ["Synthetische Person"], agenda: "Freigegebene Modellagenda",
                      hasSchedule: hasSchedule)
    }
    private func session() -> LiveMeetingSession {
        LiveMeetingSession(id: UUID(), title: "", startedAt: now, consent: ConsentLog(),
                           live: LiveStandV2(), segments: [], notes: "Eigene Notiz", seconds: 0)
    }
    private var permissions: CalendarSharingPermissions {
        .init(conversation: .init(title: true, time: true, location: true, participants: true, agenda: true),
              model: .init(agenda: true))
    }
    private var segments: [LiveSegment] { [.init(id: "a1", start: 0, end: 5, text: "Synthetisch gesprochen.")] }

    func testCancelledPreparationLeavesNoCalendarContextForOrdinaryStart() {
        var preparation = CalendarMeetingPreparation()
        var title = ""
        var live = LiveStandV2()
        preparation.prepare(event(), permissions: permissions, title: &title, live: &live)
        let appointmentID = preparation.takeover?.appointmentID
        XCTAssertEqual(title, "Nur Gesprächstitel")
        XCTAssertEqual(preparation.takeover?.conversationFields.participantNames, ["Synthetische Person"])
        XCTAssertNotNil(preparation.takeover?.modelContext)
        var prepared = session()
        preparation.takeover?.install(in: &prepared)
        live = prepared.live
        XCTAssertEqual(live.agenda.count, 1)

        preparation.discard(title: &title, live: &live)
        XCTAssertNil(preparation.takeover, "Auswahl und sämtliche Freigaben müssen verfallen")
        XCTAssertEqual(title, "")
        var ordinary = session()
        ordinary.title = title; ordinary.live = live
        ordinary.participantNames = preparation.takeover?.conversationFields.participantNames
        preparation.takeover?.install(in: &ordinary)
        XCTAssertNil(ordinary.calendarOrigin)
        XCTAssertNil(ordinary.participantNames)
        XCTAssertTrue(ordinary.live.agenda.isEmpty)
        XCTAssertNil(CalendarTakeoverPrompt.build(state: live, pending: segments,
            context: preparation.takeover?.modelContext).input.range(of: "Freigegebene Modellagenda"))

        // A subsequent selection also starts with default-deny grants and a new identity.
        preparation.prepare(event(), permissions: .init(), title: &title, live: &live)
        XCTAssertNotEqual(preparation.takeover?.appointmentID, appointmentID)
        XCTAssertEqual(title, "")
        XCTAssertNil(preparation.takeover?.conversationFields.participantNames)
        XCTAssertNil(preparation.takeover?.modelContext)
    }

    func testCalendarWithdrawalWaitsForConsentSettlementIncludingFailedCandidate() async throws {
        for fails in [true, false] {
            let start = ConsentRecord(confirmedAt: now, channel: .app, reason: .start,
                scopes: [.recording, .transcription], purpose: "Synthetische Besprechung",
                controller: "Testperson", retentionDays: 30)
            let flow = try RecordingFlow(start: start)
            let takeover = CalendarMeetingTakeover(event: event(), permissions: permissions)
            var protection = LiveConsentCheckpoint()
            var current = session()
            current.consent = flow.gate.log
            takeover.install(in: &current)
            let disk = FakePersistence()
            disk.save(current)
            let gate = FakeGate()
            try flow.requestScopeChange(aiAnalysis: true, at: 5)
            let record = ConsentRecord(confirmedAt: now.addingTimeInterval(5), channel: .app,
                reason: .aiAnalysisGranted, scopes: [.recording, .transcription, .aiAnalysis],
                purpose: start.purpose, controller: start.controller, retentionDays: 30, audioOffset: 5)
            let transaction = Task { @MainActor in
                await flow.confirmScopeChange(record, persist: { candidate in
                    protection.beginConsent()
                    current.consent = candidate.log
                    try await disk.saveAfterGate(current, gate: gate, fails: fails)
                }, settled: { settled, failure in
                    // Same ordering as the model: restore the authoritative log first.
                    current.consent = settled.log
                    XCTAssertEqual(failure != nil, fails)
                    if protection.endConsent() { disk.save(current) }
                }, stop: {})
            }
            await gate.waitUntilSuspended()
            takeover.updatePermissions(.init(), in: &current)
            if protection.requestCheckpoint() { disk.save(current) }
            XCTAssertNil(takeover.modelContext, "Widerruf wirkt vor Ende der Consent-Sicherung")
            XCTAssertEqual(current.title, "")
            XCTAssertNil(current.participantNames)
            XCTAssertTrue(current.live.agenda.isEmpty)
            XCTAssertEqual(disk.latest?.consent.records.count, 1, "Kein zweiter Snapshot des Kandidaten")
            gate.release()
            await transaction.value
            XCTAssertEqual(disk.latest?.consent.records.count, fails ? 1 : 2)
            if fails {
                XCTAssertTrue(disk.saved.allSatisfy { $0.consent.records.count == 1 },
                    "Der gescheiterte Kandidat darf in keinem Plattenstand vorkommen")
            }
            XCTAssertEqual(disk.latest?.consent.allows(.aiAnalysis, at: 5), !fails)
            XCTAssertEqual(flow.gate.log.records.count, fails ? 1 : 2)
            XCTAssertEqual(disk.latest?.title, "")
            XCTAssertNil(disk.latest?.participantNames)
            XCTAssertTrue(disk.latest?.live.agenda.isEmpty == true)
            XCTAssertTrue(protection.requestCheckpoint(), "Schranke nach beiden Ausgängen wieder offen")
            XCTAssertFalse(protection.endConsent(), "Nachgeholte Sicherung nur einmal anfordern")
        }
    }

    func testTakeoverPrefillsTitleNamesAndAgendaWithoutRawIdentifier() throws {
        let takeover = CalendarMeetingTakeover(event: event(), permissions: permissions)
        var s = session()
        takeover.install(in: &s)
        XCTAssertEqual(takeover.conversationFields.title, "Nur Gesprächstitel")
        XCTAssertEqual(s.title, takeover.conversationFields.title)
        XCTAssertEqual(s.participantNames, ["Synthetische Person"])
        XCTAssertEqual(s.live.agenda.first?.title, "Freigegebene Modellagenda")
        XCTAssertEqual(s.live.agenda.first?.appointment_id, takeover.appointmentID)
        s.live.agenda[0].status = "covered"
        XCTAssertEqual(s.localCalendarSafeSnapshot().live.agenda.first?.status, "covered")
        let data = try JSONEncoder().encode(s.localCalendarSafeSnapshot())
        XCTAssertFalse(String(decoding: data, as: UTF8.self).contains("device:synthetic-private-id"))
        XCTAssertNotNil(s.calendarOrigin)
    }

    func testFakeSummarizerCapturesOnlyModelProjectionAndNoConversationOnlyFields() {
        let takeover = CalendarMeetingTakeover(event: event(), permissions: permissions)
        let summarizer = FakeSummarizer()
        summarizer.capture(takeover, state: LiveStandV2(), segments: segments)
        XCTAssertTrue(summarizer.inputs[0].contains("Freigegebene Modellagenda"))
        for secret in ["Nur Gesprächstitel", "Nur Gesprächsraum", "Synthetische Person", "device:synthetic-private-id"] {
            XCTAssertFalse(summarizer.inputs[0].contains(secret), secret)
        }
    }

    func testRevocationDuringRecordingInvalidatesLeaseClearsDerivedStateAndSavedCopy() throws {
        let takeover = CalendarMeetingTakeover(event: event(), permissions: permissions)
        let persistence = FakePersistence()
        let summarizer = FakeSummarizer()
        var s = session()
        takeover.install(in: &s)
        let revision = takeover.revision
        takeover.noteModelUse()
        s.calendarOrigin = takeover.origin
        s.live.summary = "Aus Kalender erzeugter alter Kontext"
        persistence.save(s)
        var revoked = permissions
        revoked.model = .init()
        takeover.updatePermissions(revoked, in: &s)
        persistence.save(s)
        XCTAssertFalse(takeover.accepts(revision: revision))
        XCTAssertNil(takeover.modelContext)
        XCTAssertTrue(s.live.summary.isEmpty)
        XCTAssertEqual(s.live.agenda.count, 1, "Gesprächsfreigabe bleibt bestehen")
        summarizer.capture(takeover, state: s.live, segments: segments)
        XCTAssertFalse(summarizer.inputs[0].contains("Freigegebene Modellagenda"))
        XCTAssertFalse(summarizer.inputs[0].contains("alter Kontext"))
        XCTAssertEqual(persistence.latest?.live.summary, "")
        revoked.conversation = .init()
        takeover.updatePermissions(revoked, in: &s)
        persistence.save(s)
        let encoded = String(decoding: try JSONEncoder().encode(persistence.latest), as: UTF8.self)
        for value in ["Nur Gesprächstitel", "Nur Gesprächsraum", "Synthetische Person", "Freigegebene Modellagenda"] {
            XCTAssertFalse(encoded.contains(value))
        }
        XCTAssertTrue(s.live.agenda.isEmpty)
        XCTAssertEqual(s.notes, "Eigene Notiz")
        let archived = persistence.latest!.withoutCalendarForArchive()
        XCTAssertEqual(archived.title, "")
        XCTAssertNil(archived.participantNames)
        XCTAssertEqual(archived.live.summary, "")
        XCTAssertTrue(archived.live.agenda.isEmpty, "Archivierung darf Widerrufenes nicht wiederherstellen")
    }

    func testArchiveKeepsConfirmedValuesButRemovesUnconfirmedModelStandAfterRecovery() throws {
        var denied = session()
        CalendarMeetingTakeover(event: event()).install(in: &denied)
        XCTAssertEqual(denied.title, "")
        XCTAssertNil(denied.participantNames)
        XCTAssertTrue(denied.live.agenda.isEmpty)
        let deniedArchive = denied.withoutCalendarForArchive()
        XCTAssertEqual(deniedArchive.title, "")
        XCTAssertNil(deniedArchive.participantNames)
        XCTAssertTrue(deniedArchive.live.agenda.isEmpty)
        XCTAssertNil(deniedArchive.calendarOrigin)
        let takeover = CalendarMeetingTakeover(event: event(), permissions: permissions)
        var s = session()
        takeover.install(in: &s)
        takeover.noteModelUse()
        s.calendarOrigin = takeover.origin
        s.live.transcript_version = 7
        s.live.processed_through = 5000
        s.live.summary = "Kalenderableitung"
        s.live.blocks = [.init(id: "derived", title: "Abgeleiteter Stand", status: "open")]
        s.live.recommendations = [.init(id: "proposal", kind: "next_step", text: "Ungeprüfter Vorschlag",
                                        status: "open", is_proposal: true)]
        s.live.agenda[0].status = "covered"
        let evidence = StandEvidence(transcript_version: s.live.transcript_version, segment_id: "a1", start: 0, end: 5000)
        s.live.summary_evidence = [evidence]
        s.live.agenda[0].evidence = [evidence]
        s.segments = segments
        let disk = FakePersistence()
        disk.save(s)
        let recovered = try JSONDecoder().decode(LiveMeetingSession.self, from: JSONEncoder().encode(disk.latest!))
        XCTAssertEqual(recovered.calendarOrigin?.modelInfluencedStand, true)
        let clean = recovered.withoutCalendarForArchive()
        XCTAssertEqual(clean.title, "Nur Gesprächstitel")
        XCTAssertEqual(clean.participantNames, ["Synthetische Person"])
        XCTAssertEqual(clean.live.agenda.count, 1)
        XCTAssertEqual(clean.live.agenda.first?.title, "Freigegebene Modellagenda")
        XCTAssertEqual(clean.live.agenda.first?.status, "open", "Nur der bestätigte Agendatext wird rekonstruiert")
        XCTAssertEqual(clean.live.agenda.first?.evidence, [])
        XCTAssertNil(clean.live.agenda.first?.appointment_id)
        XCTAssertEqual(clean.live.summary, "")
        XCTAssertTrue(clean.live.summary_evidence.isEmpty)
        XCTAssertTrue(clean.live.blocks.isEmpty)
        XCTAssertTrue(clean.live.recommendations.isEmpty)
        XCTAssertEqual(clean.live.transcript_version, recovered.live.transcript_version)
        XCTAssertEqual(clean.live.processed_through, 0)
        XCTAssertEqual(clean.segments, segments)
        XCTAssertEqual(clean.notes, "Eigene Notiz")
        XCTAssertNil(clean.calendarOrigin)
        XCTAssertEqual(clean.calendarDerivedFieldsRemoved, true, "Unbestätigter Modellstand wurde entfernt")
        XCTAssertEqual(recovered.calendarOrigin?.modelInfluencedStand, true, "Archivprojektion verändert die Quelle nicht")
        let exported = String(decoding: try JSONEncoder().encode(clean), as: UTF8.self)
        for value in ["Nur Gesprächsraum", "device:synthetic-private-id", takeover.appointmentID,
                      "calendarOrigin", "modelInfluencedStand", "isAllDay", "Kalenderableitung",
                      "Abgeleiteter Stand", "Ungeprüfter Vorschlag"] {
            XCTAssertFalse(exported.contains(value))
        }
        let encoder = JSONEncoder(); encoder.outputFormatting = [.sortedKeys]
        XCTAssertEqual(try encoder.encode(clean.withoutCalendarForArchive()), try encoder.encode(clean),
                       "Archivprojektion bleibt beim Wiederanlauf stabil")
        XCTAssertEqual(try encoder.encode(recovered.calendarArchiveProjection(keepingConfirmedTakeover: true)), try encoder.encode(clean),
                       "Wiederholter Import derselben gesicherten Sitzung erhält dieselben Agenda-IDs")
    }

    func testLegacyJSONWithoutArchiveConfirmationIsStrippedEvenAfterPermissionChanges() throws {
        for modelUsed in [false, true] {
            let takeover = CalendarMeetingTakeover(event: event(), permissions: permissions)
            var s = session()
            takeover.install(in: &s)
            if modelUsed { takeover.noteModelUse() }
            s.calendarOrigin = takeover.origin
            s.live.summary = "Eigenständiger oder abgeleiteter Stand"
            s.live.agenda.append(.init(id: "manual", title: "Eigene Agenda", status: "open"))
            // Simulate an actual old disk format, not a new initializer default.
            var json = try XCTUnwrap(JSONSerialization.jsonObject(with: JSONEncoder().encode(s)) as? [String: Any])
            var origin = try XCTUnwrap(json["calendarOrigin"] as? [String: Any])
            origin.removeValue(forKey: "archiveTakeoverConfirmed")
            json["calendarOrigin"] = origin
            let oldJSON = try JSONSerialization.data(withJSONObject: json)
            var recovered = try JSONDecoder().decode(LiveMeetingSession.self, from: oldJSON)
            XCTAssertNil(recovered.calendarOrigin?.archiveTakeoverConfirmed)

            func assertRemoved(_ value: LiveMeetingSession, file: StaticString = #filePath, line: UInt = #line) {
                let archive = value.withoutCalendarForArchive()
                XCTAssertEqual(archive.title, "", file: file, line: line)
                XCTAssertNil(archive.participantNames, file: file, line: line)
                XCTAssertFalse(archive.live.agenda.contains { $0.title == "Freigegebene Modellagenda" }, file: file, line: line)
                XCTAssertNil(archive.calendarOrigin, file: file, line: line)
                XCTAssertEqual(archive.calendarDerivedFieldsRemoved, true, file: file, line: line)
            }
            assertRemoved(recovered)
            XCTAssertEqual(recovered.withoutCalendarForArchive().live.summary,
                           modelUsed ? "" : "Eigenständiger oder abgeleiteter Stand")
            XCTAssertEqual(recovered.withoutCalendarForArchive().live.agenda.map(\.id), modelUsed ? [] : ["manual"])
            // The still-running takeover object must not upgrade old disk evidence.
            var changed = permissions
            changed.model = .init()
            changed.conversation.location = false
            takeover.updatePermissions(changed, in: &recovered)
            assertRemoved(recovered)
            takeover.updatePermissions(permissions, in: &recovered)
            takeover.install(in: &recovered)
            recovered = try JSONDecoder().decode(LiveMeetingSession.self, from: JSONEncoder().encode(recovered))
            assertRemoved(recovered)
            // Only a new explicit takeover may acquire the new confirmation.
            let fresh = CalendarMeetingTakeover(event: event(), permissions: permissions)
            fresh.install(in: &recovered)
            XCTAssertEqual(recovered.withoutCalendarForArchive().title, "Nur Gesprächstitel")
        }
    }

    func testBothArchivePoliciesAfterFakePersistenceAndRecovery() throws {
        let encoder = JSONEncoder(); encoder.outputFormatting = [.sortedKeys]
        for modelUsed in [false, true] {
            let takeover = CalendarMeetingTakeover(event: event(), permissions: permissions)
            takeover.setTitleFromConsent("Bestätigter bearbeiteter Titel")
            var s = session()
            takeover.install(in: &s)
            if modelUsed { takeover.noteModelUse() }
            s.calendarOrigin = takeover.origin
            s.live.transcript_version = 7
            s.live.processed_through = 5000
            s.live.summary = "Stand vor Archivierung"
            s.live.blocks = [.init(id: "block", title: "Standblock", status: "open")]
            s.live.recommendations = [.init(id: "proposal", text: "Vorschlag", status: "open", is_proposal: true)]
            let evidence = StandEvidence(transcript_version: 7, segment_id: "a1", start: 0, end: 5000)
            s.live.summary_evidence = [evidence]
            s.live.agenda[0].status = "covered"
            s.live.agenda[0].evidence = [evidence]
            s.live.agenda.append(.init(id: "manual", title: "Eigene Agenda", status: "open"))
            s.segments = segments
            let disk = FakePersistence()
            disk.save(s)
            let recovered = try JSONDecoder().decode(LiveMeetingSession.self, from: encoder.encode(disk.latest!))
            let source = try encoder.encode(recovered)
            XCTAssertEqual(recovered.calendarOrigin?.archiveTakeoverConfirmed, true)

            for keepConfirmed in [false, true] {
                let clean = recovered.calendarArchiveProjection(keepingConfirmedTakeover: keepConfirmed)
                XCTAssertEqual(clean.title, keepConfirmed ? "Bestätigter bearbeiteter Titel" : "")
                XCTAssertEqual(clean.participantNames, keepConfirmed ? ["Synthetische Person"] : nil)
                let calendarAgenda = clean.live.agenda.first { $0.title == "Freigegebene Modellagenda" }
                if keepConfirmed {
                    XCTAssertEqual(calendarAgenda?.id, clean.id.uuidString + ":agenda")
                    XCTAssertNil(calendarAgenda?.appointment_id)
                    XCTAssertEqual(calendarAgenda?.status, modelUsed ? "open" : "covered")
                    XCTAssertEqual(calendarAgenda?.evidence, modelUsed ? [] : [evidence])
                } else {
                    XCTAssertNil(calendarAgenda)
                }
                XCTAssertEqual(clean.live.agenda.count, (keepConfirmed ? 1 : 0) + (modelUsed ? 0 : 1))
                XCTAssertEqual(clean.live.summary, modelUsed ? "" : "Stand vor Archivierung")
                XCTAssertEqual(clean.live.summary_evidence, modelUsed ? [] : [evidence])
                XCTAssertEqual(clean.live.blocks.count, modelUsed ? 0 : 1)
                XCTAssertEqual(clean.live.recommendations.count, modelUsed ? 0 : 1)
                XCTAssertEqual(clean.live.processed_through, modelUsed ? 0 : 5000)
                XCTAssertEqual(clean.live.transcript_version, 7)
                XCTAssertEqual(clean.calendarDerivedFieldsRemoved, modelUsed || !keepConfirmed ? true : nil)
                XCTAssertNil(clean.calendarOrigin)
                XCTAssertEqual(clean.segments, segments)
                XCTAssertEqual(clean.notes, "Eigene Notiz")
                let exported = String(decoding: try encoder.encode(clean), as: UTF8.self)
                for secret in ["Nur Gesprächsraum", "device:synthetic-private-id", takeover.appointmentID,
                               "calendarOrigin", "modelInfluencedStand", "archiveTakeoverConfirmed", "isAllDay"] {
                    XCTAssertFalse(exported.contains(secret))
                }
                XCTAssertEqual(try encoder.encode(clean.calendarArchiveProjection(keepingConfirmedTakeover: keepConfirmed)),
                               try encoder.encode(clean), "Bereinigte Sitzung bleibt stabil")
                XCTAssertEqual(try encoder.encode(recovered.calendarArchiveProjection(keepingConfirmedTakeover: keepConfirmed)),
                               try encoder.encode(clean), "Wiederholter Import bleibt stabil")
                XCTAssertEqual(try encoder.encode(recovered), source, "Projektion verändert die Quelle nicht")
            }
            XCTAssertEqual(try encoder.encode(recovered.withoutCalendarForArchive()),
                           try encoder.encode(recovered.calendarArchiveProjection(
                            keepingConfirmedTakeover: true)))
        }
    }

    func testBothArchivePoliciesRespectWithdrawalAndKeepUnownedContent() throws {
        let encoder = JSONEncoder(); encoder.outputFormatting = [.sortedKeys]
        let fields: [WritableKeyPath<CalendarFieldPermissions, Bool>] = [\.title, \.participants, \.agenda]
        for field in fields {
            var grants = permissions
            grants.model = .init()
            let takeover = CalendarMeetingTakeover(event: event(), permissions: grants)
            var s = session()
            takeover.install(in: &s)
            grants.conversation[keyPath: field] = false
            takeover.updatePermissions(grants, in: &s)
            // Stale columns must never revive withdrawn values, under either policy.
            s.title = "Veralteter Titel"; s.participantNames = ["Veralteter Name"]
            s.live.agenda.append(.init(id: takeover.appointmentID + ":agenda", title: "Veraltete Agenda",
                                      appointment_id: takeover.appointmentID, status: "open"))
            let disk = FakePersistence(); disk.save(s)
            let recovered = try JSONDecoder().decode(LiveMeetingSession.self, from: encoder.encode(disk.latest!))
            let archive = recovered.withoutCalendarForArchive()
            XCTAssertEqual(archive.title, grants.conversation.title ? "Nur Gesprächstitel" : "")
            XCTAssertEqual(archive.participantNames, grants.conversation.participants ? ["Synthetische Person"] : nil)
            XCTAssertEqual(archive.live.agenda.map(\.title), grants.conversation.agenda ? ["Freigegebene Modellagenda"] : [])
            for keepConfirmed in [false, true] {
                let clean = recovered.calendarArchiveProjection(keepingConfirmedTakeover: keepConfirmed)
                XCTAssertEqual(clean.title, keepConfirmed && grants.conversation.title ? "Nur Gesprächstitel" : "")
                XCTAssertEqual(clean.participantNames, keepConfirmed && grants.conversation.participants ? ["Synthetische Person"] : nil)
                XCTAssertEqual(clean.live.agenda.map(\.title), keepConfirmed && grants.conversation.agenda ? ["Freigegebene Modellagenda"] : [])
            }
        }
        var partial = session()
        partial.participantNames = ["Getippte Person"]
        partial.live.summary = "Eigener Stand"
        partial.live.agenda = [.init(id: "manual", title: "Getippte Agenda", status: "open")]
        CalendarMeetingTakeover(event: event(), permissions: .init(conversation: .init(title: true))).install(in: &partial)
        for keepConfirmed in [false, true] {
            let clean = partial.calendarArchiveProjection(keepingConfirmedTakeover: keepConfirmed)
            XCTAssertEqual(clean.title, keepConfirmed ? "Nur Gesprächstitel" : "")
            XCTAssertEqual(clean.participantNames, ["Getippte Person"])
            XCTAssertEqual(clean.live, partial.live)
            let exported = String(decoding: try encoder.encode(clean), as: UTF8.self)
            for secret in ["Nur Gesprächsraum", "Synthetische Person", "Freigegebene Modellagenda"] {
                XCTAssertFalse(exported.contains(secret))
            }
            var ordinary = session()
            ordinary.title = "Getippter Titel"; ordinary.participantNames = ["Getippte Person"]
            ordinary.live = partial.live; ordinary.calendarDerivedFieldsRemoved = true
            XCTAssertEqual(try encoder.encode(ordinary.calendarArchiveProjection(keepingConfirmedTakeover: keepConfirmed)),
                           try encoder.encode(ordinary), "Ohne Kalenderherkunft bleibt Nutzerinhalt samt Löschmerker erhalten")
        }
    }

    func testTimeOrLocationOnlyModelUseCannotBecomeOrdinaryArchiveContent() throws {
        for field in [\CalendarFieldPermissions.time, \.location] {
            var grants = CalendarSharingPermissions()
            grants.conversation[keyPath: field] = true
            grants.model[keyPath: field] = true
            let takeover = CalendarMeetingTakeover(event: event(), permissions: grants)
            var s = session()
            s.title = "Getippter Titel"; s.participantNames = ["Getippte Person"]
            takeover.install(in: &s)
            takeover.noteModelUse()
            s.calendarOrigin = takeover.origin
            s.live.summary = "Ableitung nur aus Zeit oder Ort"
            s.live.recommendations = [.init(id: "open", text: "Unbestätigte Ableitung", status: "open", is_proposal: true)]
            let recovered = try JSONDecoder().decode(LiveMeetingSession.self, from: JSONEncoder().encode(s))
            for keepConfirmed in [false, true] {
                let clean = recovered.calendarArchiveProjection(keepingConfirmedTakeover: keepConfirmed)
                XCTAssertEqual(clean.title, "Getippter Titel")
                XCTAssertEqual(clean.participantNames, ["Getippte Person"])
                XCTAssertEqual(clean.live.summary, "")
                XCTAssertTrue(clean.live.agenda.isEmpty)
                XCTAssertTrue(clean.live.recommendations.isEmpty)
                XCTAssertEqual(clean.calendarDerivedFieldsRemoved, true)
                XCTAssertNil(clean.calendarOrigin)
            }
        }
    }

    func testArchiveWithoutCalendarModelUseKeepsIndependentStandAndAgendaEvidence() {
        var grants = permissions
        grants.model = .init()
        let takeover = CalendarMeetingTakeover(event: event(), permissions: grants)
        var s = session()
        takeover.install(in: &s)
        s.live.summary = "Eigenständiger Stand"
        s.live.agenda[0].status = "covered"
        let evidence = StandEvidence(segment_id: "a1", start: 0, end: 5000)
        s.live.agenda[0].evidence = [evidence]
        let clean = s.calendarArchiveProjection(keepingConfirmedTakeover: true)
        XCTAssertEqual(clean.live.summary, "Eigenständiger Stand")
        XCTAssertEqual(clean.live.agenda.first?.title, "Freigegebene Modellagenda")
        XCTAssertEqual(clean.live.agenda.first?.status, "covered")
        XCTAssertEqual(clean.live.agenda.first?.evidence, [evidence])
        XCTAssertNil(clean.calendarDerivedFieldsRemoved)
    }

    func testArchiveUsesCurrentGrantsAndPreservesOrdinaryValues() throws {
        var partial = CalendarSharingPermissions(conversation: .init(title: true))
        let takeover = CalendarMeetingTakeover(event: event(), permissions: partial)
        var s = session()
        s.participantNames = ["Getippte Person"]
        s.live.summary = "Eigenständiger Stand"
        s.live.agenda = [.init(id: "manual", title: "Getippte Agenda", status: "open")]
        takeover.install(in: &s)
        let archive = s.withoutCalendarForArchive()
        XCTAssertEqual(archive.title, "Nur Gesprächstitel")
        XCTAssertEqual(archive.participantNames, ["Getippte Person"])
        XCTAssertEqual(archive.live, s.live)
        let encoded = String(decoding: try JSONEncoder().encode(archive), as: UTF8.self)
        for value in ["Nur Gesprächsraum", "Synthetische Person", "Freigegebene Modellagenda"] {
            XCTAssertFalse(encoded.contains(value), "Nicht übernommene Felder bleiben geschützt")
        }
        partial.conversation.title = false
        takeover.updatePermissions(partial, in: &s)
        // A stale local column must not restore withdrawn calendar values on finish.
        s.title = "Nur Gesprächstitel"
        XCTAssertEqual(s.withoutCalendarForArchive().title, "")
        XCTAssertEqual(s.withoutCalendarForArchive().participantNames, ["Getippte Person"])
        var ordinary = session()
        ordinary.title = "Getippter Titel"; ordinary.participantNames = ["Getippte Person"]
        ordinary.live = archive.live
        let encoder = JSONEncoder(); encoder.outputFormatting = [.sortedKeys]
        XCTAssertEqual(try encoder.encode(ordinary.withoutCalendarForArchive()), try encoder.encode(ordinary))
    }

    func testDraftWithoutScheduleNeverSharesPlaceholderTimesDespiteTimeGrants() {
        let grants = CalendarSharingPermissions(conversation: .init(time: true), model: .init(time: true))
        for allDay in [false, true] {
            let takeover = CalendarMeetingTakeover(event: event(allDay: allDay, hasSchedule: false), permissions: grants)
            XCTAssertEqual(takeover.conversationFields, CalendarEventFields())
            XCTAssertEqual(takeover.modelFields, CalendarEventFields())
            XCTAssertFalse(takeover.available.time)
            XCTAssertTrue(takeover.available.title, "Andere vorhandene Felder bleiben verfügbar")
            XCTAssertNil(takeover.modelContext)
            var s = session()
            takeover.install(in: &s)
            XCTAssertNil(s.calendarOrigin?.start)
            XCTAssertNil(s.calendarOrigin?.end)
            XCTAssertNil(s.calendarOrigin?.isAllDay)
            let prompt = CalendarTakeoverPrompt.build(state: s.live, pending: segments, context: takeover.modelContext)
            let withoutCalendar = CalendarTakeoverPrompt.build(state: s.live, pending: segments, context: nil)
            XCTAssertEqual(prompt.input, withoutCalendar.input)
        }
    }

    func testDraftWithoutScheduleIsNeverACurrentSuggestion() throws {
        let draft = event(hasSchedule: false)
        XCTAssertFalse(CalendarCurrentSuggestions.isCurrent(draft, at: now))
        XCTAssertTrue(CalendarCurrentSuggestions.isCurrent(event(), at: now))
        let store = FakeStore(values: [])
        let cache = CalendarCurrentSuggestions()
        try cache.loadFromUserAction(action: .init(), reader: CalendarReader(store: store),
            in: DateInterval(start: now, duration: 3600), drafts: [draft], now: now)
        XCTAssertTrue(cache.suggestions(at: now).isEmpty)
    }

    func testAvailabilityDoesNotGrantConversationOrModelAccess() {
        let takeover = CalendarMeetingTakeover(event: event())
        XCTAssertEqual(takeover.available, .init(title: true, time: true, location: true, participants: true, agenda: true))
        XCTAssertEqual(takeover.permissions, .init())
        XCTAssertNil(takeover.conversationFields.location)
        XCTAssertNil(takeover.conversationFields.agenda)
        XCTAssertNil(takeover.modelContext)
        var s = session()
        let grants = CalendarSharingPermissions(conversation: .init(location: true, agenda: true))
        takeover.updatePermissions(grants, in: &s)
        XCTAssertEqual(takeover.permissions, grants)
        XCTAssertEqual(takeover.conversationFields.location, "Nur Gesprächsraum")
        XCTAssertEqual(takeover.conversationFields.agenda, "Freigegebene Modellagenda")
        XCTAssertNil(takeover.modelContext)
        takeover.updatePermissions(.init(), in: &s)
        XCTAssertTrue(takeover.available.location)
        XCTAssertTrue(takeover.available.agenda)
        XCTAssertNil(takeover.conversationFields.agenda)
        let empty = CalendarMeetingTakeover(event: .init(id: "empty", title: " \n", start: now,
            end: now.addingTimeInterval(-1), location: "\t", participantNames: [" "], agenda: "\n"))
        XCTAssertEqual(empty.available, .init())
        let absent = CalendarMeetingTakeover(event: .init(id: "absent", title: "", start: now, end: now))
        XCTAssertEqual(absent.available, .init(time: true))
        let invalid = CalendarMeetingTakeover(event: .init(id: "invalid", title: "", start: .distantPast,
            end: Date(timeIntervalSinceReferenceDate: .infinity)))
        XCTAssertFalse(invalid.available.time)
    }

    func testDelayedFakeModelCannotSubmitStalePromptAfterRevocation() async {
        let takeover = CalendarMeetingTakeover(event: event(), permissions: permissions)
        let summarizer = FakeSummarizer()
        let gate = FakeGate()
        let pending = segments
        let task = Task { @MainActor in
            await summarizer.submitAfterGate(takeover, segments: pending, gate: gate)
        }
        await gate.waitUntilSuspended()
        var s = session()
        takeover.install(in: &s)
        var revoked = permissions
        revoked.model = .init()
        takeover.updatePermissions(revoked, in: &s)
        gate.release()
        let accepted = await task.value
        XCTAssertFalse(accepted)
        XCTAssertTrue(summarizer.inputs.isEmpty, "Widerruf vor Versand verwirft den vorbereiteten Prompt")
    }

    func testDelayedFakeModelResponseCannotReintroduceCalendarAfterRevocation() async {
        let takeover = CalendarMeetingTakeover(event: event(), permissions: permissions)
        let gate = FakeGate()
        var s = session()
        takeover.install(in: &s)
        let requestRevision = takeover.revision
        takeover.noteModelUse()
        let response = Task { @MainActor in
            await gate.suspend()
            return "Späte Kalenderableitung"
        }
        await gate.waitUntilSuspended()
        var revoked = permissions
        revoked.model = .init()
        takeover.updatePermissions(revoked, in: &s)
        gate.release()
        let lateSummary = await response.value
        if takeover.accepts(revision: requestRevision) { s.live.summary = lateSummary }
        XCTAssertEqual(s.live.summary, "")
        XCTAssertFalse(CalendarTakeoverPrompt.build(state: s.live, pending: segments, context: takeover.modelContext)
            .input.contains("Freigegebene Modellagenda"))
    }

    func testEveryFieldRequiresBothGatesAndPartialWithdrawalRebuildsPrompt() {
        let fields: [WritableKeyPath<CalendarFieldPermissions, Bool>] = [\.title, \.time, \.location, \.participants, \.agenda]
        for field in fields {
            var permissions = CalendarSharingPermissions()
            permissions.model[keyPath: field] = true
            let takeover = CalendarMeetingTakeover(event: event(), permissions: permissions)
            XCTAssertNil(takeover.modelContext, "Modellfreigabe allein erlaubt keine Übernahme")
            var s = session()
            permissions.conversation[keyPath: field] = true
            takeover.updatePermissions(permissions, in: &s)
            XCTAssertNotNil(takeover.modelContext)
            let revision = takeover.revision
            takeover.noteModelUse()
            s.live.summary = "Abgeleitet"
            permissions.conversation[keyPath: field] = false
            takeover.updatePermissions(permissions, in: &s)
            XCTAssertNil(takeover.modelContext)
            XCTAssertFalse(takeover.accepts(revision: revision))
            XCTAssertEqual(s.live.summary, "")
        }
    }

    func testEditedConsentTitleKeepsOriginAndBudgetIncludesCalendarContext() {
        let takeover = CalendarMeetingTakeover(event: event(), permissions: permissions)
        takeover.setTitleFromConsent("Bearbeiteter synthetischer Titel")
        var s = session()
        takeover.install(in: &s)
        XCTAssertEqual(s.title, "Bearbeiteter synthetischer Titel")
        XCTAssertEqual(s.calendarArchiveProjection(keepingConfirmedTakeover: true).title, "Bearbeiteter synthetischer Titel")
        let prompt = CalendarTakeoverPrompt.build(state: s.live, pending: segments, context: takeover.modelContext)
        XCTAssertTrue(prompt.fits)
        XCTAssertFalse(prompt.input.contains("Bearbeiteter synthetischer Titel"))
    }

    func testSuggestionWindowBoundariesExpiryAllDayAndNoStoreReadAtStartup() throws {
        let store = FakeStore(values: [event(), event(allDay: true)])
        let reader = CalendarReader(store: store)
        let cache = CalendarCurrentSuggestions()
        XCTAssertTrue(cache.suggestions(at: now).isEmpty)
        XCTAssertEqual(store.reads, 0)
        XCTAssertEqual(store.requests, 0)
        try cache.loadFromUserAction(action: .init(), reader: reader, in: DateInterval(start: now.addingTimeInterval(-3600), duration: 7200), now: now)
        XCTAssertEqual(store.reads, 1)
        XCTAssertEqual(cache.suggestions(at: now).count, 1)
        XCTAssertTrue(cache.suggestions(at: now.addingTimeInterval(900)).isEmpty, "TTL-Obergrenze exklusiv")
        XCTAssertTrue(cache.suggestions(at: now.addingTimeInterval(-1)).isEmpty)
        XCTAssertTrue(CalendarCurrentSuggestions.isCurrent(event(), at: now.addingTimeInterval(-600)))
        XCTAssertFalse(CalendarCurrentSuggestions.isCurrent(event(), at: now.addingTimeInterval(-601)))
        XCTAssertTrue(CalendarCurrentSuggestions.isCurrent(event(), at: now.addingTimeInterval(1499)))
        XCTAssertFalse(CalendarCurrentSuggestions.isCurrent(event(), at: now.addingTimeInterval(1500)))
        XCTAssertEqual(store.reads, 1, "Vorschlag/Start liest nur den Zwischenstand")
        cache.invalidate()
        XCTAssertTrue(cache.suggestions(at: now).isEmpty)
    }

    func testSuggestionReloadFailureOrAccessRevocationDiscardsPreviousCache() throws {
        let store = FakeStore(values: [event()])
        let reader = CalendarReader(store: store)
        let cache = CalendarCurrentSuggestions()
        let window = DateInterval(start: now, duration: 3600)
        try cache.loadFromUserAction(action: .init(), reader: reader, in: window, now: now)
        store.access = .denied
        try cache.loadFromUserAction(action: .init(), reader: reader, in: window, now: now)
        XCTAssertTrue(cache.suggestions(at: now).isEmpty)
        XCTAssertEqual(store.reads, 1)
        store.access = .fullAccess
        try cache.loadFromUserAction(action: .init(), reader: reader, in: window, now: now)
        store.fails = true
        XCTAssertThrowsError(try cache.loadFromUserAction(action: .init(), reader: reader, in: window, now: now))
        XCTAssertTrue(cache.suggestions(at: now).isEmpty)
    }

    func testCalendarButtonActionLoadsOnceAcrossSheetRepeatsAndInvalidation() throws {
        let store = FakeStore(values: [event()])
        let reader = CalendarReader(store: store)
        let cache = CalendarCurrentSuggestions()
        let action = CalendarSuggestionLoadAction() // One calendar-button tap opens one sheet.
        let window = DateInterval(start: now, duration: 3600)
        XCTAssertEqual(store.reads, 0)
        try cache.loadFromUserAction(action: action, reader: reader, in: window, now: now)
        XCTAssertEqual(cache.suggestions(at: now).count, 1)
        try cache.loadFromUserAction(action: action, reader: reader, in: window, now: now)
        XCTAssertEqual(cache.suggestions(at: now).count, 1, "Wiederholtes Erscheinen löscht den gültigen Cache nicht")
        XCTAssertEqual(store.reads, 1)
        // App return / EKEventStoreChanged discard values, never re-arm the sheet.
        cache.invalidate()
        try cache.loadFromUserAction(action: action, reader: reader, in: window, now: now)
        XCTAssertTrue(cache.suggestions(at: now).isEmpty)
        XCTAssertEqual(store.reads, 1)
        let otherCache = CalendarCurrentSuggestions()
        try otherCache.loadFromUserAction(action: action, reader: reader, in: window, now: now)
        XCTAssertTrue(otherCache.suggestions(at: now).isEmpty, "Auch ein neu aufgebautes Blatt verbraucht dieselbe Aktion nicht erneut")
        try cache.loadFromUserAction(action: .init(), reader: reader, in: window, now: now)
        XCTAssertEqual(cache.suggestions(at: now).count, 1)
        XCTAssertEqual(store.reads, 2, "Ein erneuter bewusster Tipp darf neu laden")
        XCTAssertEqual(store.requests, 0)
    }

    func testFailedOrDeniedSheetLoadConsumesActionWithoutAutomaticRetry() throws {
        for denied in [false, true] {
            let store = FakeStore(values: [event()])
            let reader = CalendarReader(store: store)
            let cache = CalendarCurrentSuggestions()
            let window = DateInterval(start: now, duration: 3600)
            let action = CalendarSuggestionLoadAction()
            store.fails = !denied
            store.access = denied ? .denied : .fullAccess
            if denied {
                try cache.loadFromUserAction(action: action, reader: reader, in: window, now: now)
            } else {
                XCTAssertThrowsError(try cache.loadFromUserAction(action: action, reader: reader, in: window, now: now))
            }
            store.fails = false; store.access = .fullAccess
            try cache.loadFromUserAction(action: action, reader: reader, in: window, now: now)
            XCTAssertTrue(cache.suggestions(at: now).isEmpty)
            XCTAssertEqual(store.reads, denied ? 0 : 1)
            XCTAssertEqual(store.requests, 0)
            try cache.loadFromUserAction(action: .init(), reader: reader, in: window, now: now)
            XCTAssertEqual(cache.suggestions(at: now).count, 1)
        }
    }

    @MainActor private final class FakeSummarizer {
        var inputs: [String] = []
        func capture(_ takeover: CalendarMeetingTakeover, state: LiveStandV2, segments: [LiveSegment]) {
            inputs.append(CalendarTakeoverPrompt.build(state: state, pending: segments, context: takeover.modelContext).input)
        }
        func submitAfterGate(_ takeover: CalendarMeetingTakeover, segments: [LiveSegment], gate: FakeGate) async -> Bool {
            let revision = takeover.revision
            let prompt = CalendarTakeoverPrompt.build(state: LiveStandV2(), pending: segments, context: takeover.modelContext)
            await gate.suspend()
            guard takeover.accepts(revision: revision) else { return false }
            takeover.noteModelUse()
            inputs.append(prompt.input)
            return true
        }
    }
    @MainActor private final class FakeGate {
        private var blocked: CheckedContinuation<Void, Never>?
        private var observer: CheckedContinuation<Void, Never>?
        func suspend() async {
            await withCheckedContinuation { continuation in
                blocked = continuation
                observer?.resume(); observer = nil
            }
        }
        func waitUntilSuspended() async {
            if blocked != nil { return }
            await withCheckedContinuation { observer = $0 }
        }
        func release() { blocked?.resume(); blocked = nil }
    }
    @MainActor private final class FakePersistence {
        var latest: LiveMeetingSession?
        var saved: [LiveMeetingSession] = []
        func save(_ session: LiveMeetingSession) {
            latest = session.localCalendarSafeSnapshot()
            saved.append(session.localCalendarSafeSnapshot())
        }
        func saveAfterGate(_ session: LiveMeetingSession, gate: FakeGate, fails: Bool) async throws {
            await gate.suspend()
            if fails { throw CocoaError(.fileWriteOutOfSpace) }
            save(session)
        }
    }
    @MainActor private final class FakeStore: CalendarEventStore {
        var access = CalendarAccessState.fullAccess
        var reads = 0
        var requests = 0
        var fails = false
        let values: [CalendarEvent]
        init(values: [CalendarEvent]) { self.values = values }
        func requestAccessFromUserAction() async throws { requests += 1 }
        func events(in window: DateInterval) throws -> [CalendarEvent] {
            reads += 1
            if fails { throw CancellationError() }
            return values
        }
    }
}
