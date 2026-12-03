# Datenschutz-Muster für die Protokollierung mit Local Voice

Entwurf · Musterstand 03.12.2026 · keine Rechtsberatung.
Prüfpflicht: vor Einsatz durch Datenschutz und die zuständigen Stellen prüfen lassen.

## Zweck und Verwendung

Das Paket unterstützt Verantwortliche bei der Vorbereitung einer örtlich begrenzten
Protokollierung. Es ist weder eine abgeschlossene Datenschutzprüfung noch eine
Freigabe der App. Alle Angaben in eckigen Klammern sind auszufüllen; nicht passende
Optionen sind zu entfernen. Musterfassung, ausgefüllte Fassung und tatsächlich
eingesetzte App-Version sind gemeinsam zu dokumentieren.

| Muster | Einsatz |
|---|---|
| [DSFA](dsfa.md) | Vorprüfung, Beschreibung, Risiken, Maßnahmen und offene Entscheidung |
| [Information der Teilnehmenden](information-teilnehmende.md) | Nur bei konkret geprüfter gesetzlicher Grundlage; ersetzt keine Aufnahmebefugnis |
| [Einwilligung Protokollierung](einwilligung-protokollierung.md) | Freiwillige Zustimmung für eine bezeichnete Besprechung |
| [Einwilligung Sprecherwiedererkennung](einwilligung-sprecherwiedererkennung.md) | Getrennte, ausdrückliche Erklärung; heutiger Stimmvergleich und geplante Profile unterscheiden |
| [TOM-Übersicht](tom.md) | Technische und organisatorische Maßnahmen mit örtlichen Nachweisen |

## Geltungsbereich: lokale Verarbeitung

Das Basisszenario ist ein verwalteter Desktop mit installierten lokalen Modellen
für Transkription, Sprechertrennung und Texterzeugung. Besprechungsdaten werden
auf diesem Gerät verarbeitet. Für diesen Verarbeitungsschritt erhält der
Softwarehersteller keine Inhalte; ein AVV mit ihm und Unterauftragnehmer des
Herstellers für die Inhaltsverarbeitung sind in diesem Szenario nicht vorgesehen.
Das ist keine pauschale Aussage über jede Konfiguration der App oder die Organisation.

Voraussetzungen des Basisszenarios: keine externen Sprachmodell-Endpunkte oder
Cloud-CLIs, keine Kalender-/M365-Anbindung, kein MCP-/Agentenzugriff, kein Geräte-Sync,
keine automatisch synchronisierten Ablage- oder Exportordner. Die Organisation
muss dies in der eingesetzten Konfiguration und mit einem Netztest nachweisen.
Modelle und Updates separat bereitstellen; auch Downloads und Updateprüfungen
können Verbindungsmetadaten an Dritte übermitteln. „Lokal“ bedeutet hier lokale
Inhaltsverarbeitung, keine Zusicherung völliger Netzfreiheit der gesamten App.

Bei Kalendern, Videokonferenzdiensten, Cloud-KI, Sync, Fernwartung, externen Backups
oder Versand sind Empfänger, Rollen, mögliche Auftragsverarbeitung,
Unterauftragnehmer und Drittlandbezüge gesondert zu prüfen und die Muster
anzupassen. Ein bereits genutzter Konferenzdienst wird durch lokale Protokollierung
nicht lokal. Kein pauschales „ohne AVV“ für solche zusätzlichen Dienste verwenden.

## Datenflüsse und Codebelege

Geprüfter Quellstand: `ff5556e53` (lokaler Arbeitsbaum, 03.12.2026). Die folgende
Tabelle beschreibt Codepfade, keine Laufzeitabnahme und keine Sicherheitsgarantie.

| Schritt | Daten, Verarbeitung und Ablage | Beleg |
|---|---|---|
| Erfassen oder importieren | Mikrofon und optional Systemton (auch Stimmen Dritter und fremde Anwendungen); WAV-Dateien je Aufnahme, ggf. abgeleitete Echokopie `mic_aec.wav`. Importdateien bleiben zusätzlich am Ursprungsort. | [Recorder](../../apps/local-voice/src-tauri/src/managers/meetings/recorder.rs), [Import](../../apps/local-voice/src-tauri/src/managers/meetings/import.rs) |
| Transkribieren und ordnen | Lokale Modelle erzeugen Text, Zeitmarken und Sprecherzuordnung. Namen und Redeanteile können Personenbezug herstellen. | [Enddurchlauf](../../apps/local-voice/src-tauri/src/managers/meetings/final_pass.rs), [Sprecher](../../apps/local-voice/src-tauri/src/managers/meetings/speakers.rs), [Redeanteile](../../apps/local-voice/src-tauri/src/managers/meetings/stats.rs) |
| Speichern | Standardmäßig App-Datenordner `meetings/meetings.db` (SQLite) und Aufnahmeordner mit Audio; abweichend über `LVA_MEETINGS_DIR`. Enthält u. a. Transkripte, Namen, Notizen, Dokumente, Metadaten, Fassungen und einen abgeleiteten Suchindex. Keine allgemeine Inhaltsverschlüsselung aus einem Zugangsdaten-Tresor ableiten. | [Speicher](../../apps/local-voice/src-tauri/src/managers/meetings/store.rs), [Verzeichnis](../../apps/local-voice/src-tauri/src/managers/meetings/mod.rs) |
| Stimmvergleich | CAM++ vergleicht Sprecher nur innerhalb derselben Besprechung und Spur; Vektoren bleiben im Prozessspeicher, verworfene Vorschläge werden als Sprechernummern gespeichert. Keine besprechungsübergreifenden Profile im geprüften Stand. | [voiceprint](../../apps/local-voice/src-tauri/src/managers/meetings/voiceprint/mod.rs), [Profilkonzept](../konzept-stimmprofile.md) |
| Protokoll und Fragen | Transkript, Notizen und Metadaten werden Modellkontext; Ergebnis wird gespeichert. Ein ausgewähltes externes Modell kann Inhalte erhalten. Die lokale Modellwahl ist deshalb Voraussetzung dieses Musters. | [LLM-Aufruf](../../apps/local-voice/src-tauri/src/managers/meetings/llm_call.rs), [Chat-Kontext](../../apps/local-voice/src-tauri/src/managers/meetings/chat/context.rs), [Versandgrenze und Übergangspfade](../../apps/local-voice/src-tauri/src/llm_versand/mod.rs) |
| Informieren und Zustimmung erfassen | `participant_notice` in `metadata_json` dokumentiert Hinweisbereitstellung, nicht Empfang oder Zustimmung. `consent_confirmed_at` ist eine Aufnahmebestätigung, kein vollständiger Nachweis je Person. Die Planung speichert Zustimmung, Ablehnung und Widerruf je Planung/Person samt Verlauf und sperrt Modellarbeit bei fehlender Freigabe. | [Hinweis](../../apps/local-voice/src-tauri/src/managers/meetings/notice.rs), [Hinweisregeln](../../apps/local-voice/src-tauri/src/managers/compliance/notice.rs), [Planungstor](../../apps/local-voice/src-tauri/src/managers/planning/mod.rs), [Einwilligungsregeln](../../apps/local-voice/crates/besprechungsplanung/src/consent.rs) |
| Ausgeben | Exportdateien, Zwischenablage und Mail-Entwürfe schaffen weitere Kopien; Versand und Empfängerauswahl bleiben gesonderte Freigaben. | [Export](../../apps/local-voice/src-tauri/src/managers/meetings/export.rs), [Mail](../../apps/local-voice/src-tauri/src/managers/meetings/mail.rs) |
| Aufbewahren und löschen | Audio: `Days`, `Forever` oder `AfterMinutes`; letzteres greift beim vorhandenen Protokoll, nicht erst nach menschlicher Freigabe, und ohne Protokoll fehlt eine feste Höchstfrist. Hörbuch-Verwendungen können Audio zurückhalten. Transkript/Notizen und Kopien brauchen eigene Löschregeln; Dateilöschung ist kein Nachweis sicherer Datenträgerbereinigung. | [Aufbewahrung](../../apps/local-voice/src-tauri/src/managers/meetings/retention.rs), [Hörbuch](../../apps/local-voice/src-tauri/src/managers/meetings/audiobook.rs), [Speicher](../../apps/local-voice/src-tauri/src/managers/meetings/store.rs) |
| Zusätzliche Verbindungen | Kalenderabruf mit Cache, Planung über ICS-Abgleich; MCP kann lokal gespeicherte Inhalte an einen KI-Client geben. Sync umfasst u. a. Seiten und Bibliotheksdateien; dorthin übernommene Inhalte können das Gerät verlassen. Im Basisszenario deaktiviert. | [Kalender](../../apps/local-voice/src-tauri/src/managers/calendar/service.rs), [Adapter C](../../apps/local-voice/src-tauri/src/managers/planning/adapter_c.rs), [MCP](../../apps/local-voice/src-tauri/src/mcp/mod.rs), [Sync-Seiten](../../apps/local-voice/src-tauri/src/sync/collect.rs), [Sync-Bibliothek](../../apps/local-voice/src-tauri/src/sync/books.rs) |

Löschgrenze im Ist-Stand: `soft_delete_meeting` markiert u. a. Transkripte,
Sprecher, Notizen und Dokumente mit `deleted_at`; sie werden dadurch nicht aus
der Datenbank entfernt. Suchindex und besprechungsgebundene Chats werden gelöscht,
globale Chatverläufe, Personen und Kalendereinträge bleiben hingegen bestehen.
Der Löschknopf ist daher kein Nachweis einer vollständigen datenschutzrechtlichen
Löschung. Vor zugesagten Fristen ist ein wirksames Löschkonzept einschließlich
dieser Restdaten, Exportkopien und Backups nachzuweisen. Das Paket ergänzt keine
Löschfunktion und keine Datenbank-Migration.

## Abgleich mit den laufenden Vorhaben

- Aufnahmen-Modul, Epic #1022: [Konzept](../../apps/local-voice/docs/vorschau/aufnahmen-ruhig/konzept.md)
  und aktueller Recorder wurden geprüft. Der Hinweis an Teilnehmende ist bereits
  angebunden; das Paket liefert ergänzende Organisationsmuster, keine zweite
  Hinweisoberfläche und keine Aussage, dass alle Entwurfsschritte ausgeliefert sind.
- Besprechungsplanung, Epic #534: [Planungskonzept](../../apps/local-voice/docs/plans/2026-11-12_besprechungsplanung.md)
  nennt in P8 Datenschutztexte. Einwilligungsregeln, Verlauf, Adapter C und
  Durchführung sind im Code vorhanden. Diese Muster ergänzen P8; sie ersetzen
  weder dessen Abnahme noch die vorhandenen Einwilligungstore. Eine gesetzliche
  Grundlage darf nicht als technische Umgehung dieser Tore eingetragen werden.
- Sprecherprofile: [Konzept 2b/2c](../konzept-stimmprofile.md) ist Zukunftsplanung.
  Das separate Muster kennzeichnet diesen Teil als noch nicht einsetzbar.

Anlass laut Issue #1110: Bewertung SpeechMind vom 02.12.2026,
`bewertungen/2026-12-02_speechmind.md`. Diese Projektdatei liegt im geprüften
Arbeitsbaum nicht vor. Herstellerangaben sind ungeprüft; daraus werden keine
Eigenschaften von Local Voice abgeleitet und kein Code oder Mustertext übernommen.
GitHub-Issue-Zustände wurden ohne Netzwerkzugriff nicht aktuell abgefragt.

## Freigabe vor Verwendung

Verantwortlich: [Organisation, Fachverantwortung]. App-Version und Konfiguration:
[Version, lokale Modelle, deaktivierte Verbindungen]. Prüfvermerk: [Datenschutz,
Datum, Auflagen]; weitere Beteiligung: [IT-Sicherheit, Personalvertretung,
zuständige Freigabestelle]. Rechtsgrundlagen einschließlich Aufnahmebefugnis,
besondere Datenkategorien, freiwillige Alternativen, Löschfristen, Empfänger und
Restrisiken sind vor einem Pilot zu entscheiden. Bis dahin bleibt das Paket Entwurf.

Lokale Strukturprüfung (keine juristische Prüfung):
`node --test --test-isolation=none apps/local-voice/scripts/datenschutz-muster.test.mjs`.
Die Gegenproben entfernen Pflichtbestandteile ausschließlich in Speicherkopien;
es werden keine echten Besprechungsdaten gelesen oder ausgegeben.
