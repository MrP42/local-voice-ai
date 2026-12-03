# Muster: TOM-Übersicht zur lokalen Protokollierung

Entwurf · Musterstand 03.12.2026 · keine Rechtsberatung.
Prüfpflicht: vor Einsatz durch Datenschutz und die zuständigen Stellen prüfen lassen.

Geltungsbereich: [Organisation, Verfahren, Geräte, App-Version, lokale Modelle,
Datum]. Verantwortliche Funktion: [Kontakt]. Diese Übersicht ist keine Zusicherung
eines geprüften Sicherheitsniveaus. Jede Maßnahme braucht einen örtlichen Nachweis;
„vorhanden im Code“ ersetzt keine Abnahme am eingesetzten Gerät.
Die [Datenflüsse und Grenzen](README.md) und die [DSFA](dsfa.md) gehören dazu.

## Maßnahmen und Nachweise

| Schutzziel | Technischer Stand / Grenze | Organisatorisch festzulegen und nachzuweisen |
|---|---|---|
| Zugriff und Vertraulichkeit | Lokale SQLite-Datenbank und WAV-Dateien im App-Datenbereich; kein Nachweis einer allgemeinen Inhaltsverschlüsselung. Der Zugangsdaten-Tresor schützt nicht automatisch Audio/Transkripte. | [Geräteverschlüsselung, getrennte Konten, Rechte auf Daten-/Exportordner, Bildschirmsperre, Verlustsperre; Prüfung/Datum] |
| Beschränkung der Erfassung | Mikrofon und optional Systemton können auch Unbeteiligte/fremde Anwendungen erfassen. | [Kopfhörer, richtige Quellen, störende Anwendungen schließen, Aufnahme sichtbar machen, Pausen/Abbruch; Probe mit synthetischen Stimmen] |
| Zweckbindung und Einwilligung | Hinweisbereitstellung ist kein Zustimmungsnachweis. Planung hat personenbezogene Einwilligungsregeln; freie Aufnahmen brauchen eigenen Nachweis. | [Information vor Start, Zustimmung aller, später Hinzukommende prüfen, Widerruf sofort umsetzen, Alternative ohne Aufnahme, keine Personalbewertung] |
| Lokale Inhaltsverarbeitung | Modellwahl und aktivierte Verbindungen bestimmen mögliche Übermittlungen; nicht jede Modellroute hat schon denselben Versandvertrag. | [Lokale Modelle und Endpunkte verifizieren; externe KI/CLI, Kalender, MCP/Agenten, Sync und automatische Ordnerübertragung deaktivieren; Netztest und Konfigurationsnachweis] |
| Richtigkeit und Integrität | KI-Text und Sprecherzuordnung können falsch sein; Fassungen erhalten frühere Inhalte. | [Zitate, Namen, Beschlüsse und Aufgaben prüfen, Korrekturverfahren, Freigabe vor Export, Zugriff auf alte Fassungen begrenzen] |
| Aufbewahrung und Löschung | Audiofrist ist von Textdaten getrennt. „Bis Protokoll“ bedeutet vorhandenes Dokument, keine menschliche Freigabe; ohne Dokument keine Höchstfrist. Hörbuch-Nutzung kann Audio zurückhalten. Soft-Delete markiert Textdaten lediglich; globale Chatverläufe, Personen und Kalenderdaten bleiben bestehen. Löschung ist keine garantierte sichere Datenträgerbereinigung. | [Frist je Datenart, feste Höchstfrist, wirksames Verfahren auch für Restdaten nachweisen; Hörbuch-Nutzung ausschließen/prüfen; Löschprobe für Audio, Fassungen, Notizen, Suchindex, Kalendercache und Nachweise dokumentieren] |
| Weitergabe und Kopien | Export, Zwischenablage, Mail-Entwürfe und Importoriginale schaffen unabhängige Kopien. | [Empfänger prüfen, nur freigegebene Ablagen, keine Audio-Weitergabe in diesem Verfahren, Kopienverzeichnis und separate Löschfristen] |
| Verfügbarkeit und Backups | Geräte-/Datenträgerverlust, Stromausfall und voller Speicher sind möglich. Backups verlängern den Datenlebenszyklus. | [Verschlüsselte gesicherte Ablage, Zugriff, Speicherfrist, Wiederherstellungsprobe, Umgang mit zwischenzeitlichen Löschungen; Dienstleister/Rollen prüfen] |
| Nachvollziehbarkeit und Diagnostik | Hinweisnachweise und Planungs-Einwilligungsverlauf existieren; das ist kein vollständiges manipulationssicheres Audit. Diagnosen können Pfade/Metadaten enthalten. | [Nachweisverantwortung, Zugriff und Fristen, keine Inhalte/Geheimnisse in Logs oder Supportpaketen; Diagnose vor Weitergabe sichten, keine echten Inhalte in Prüfberichten] |
| Betroffenenrechte und Vorfälle | Technische Datenablage allein organisiert keine Auskunft und keine Meldung. | [Rechtekontakt, Identitätsprüfung, Auffinden aller Kopien, Berichtigung/Löschung, Vorfallkontakt und Bewertungs-/Meldeverfahren, regelmäßige Überprüfung] |

## Abnahme und Pflege

Prüfprotokoll je Maßnahme: [Maßnahme, Soll, Ist, Nachweisreferenz ohne Inhaltsdaten,
Prüfdatum, zuständige Funktion, offene Abweichung und Frist]. Technische Proben
verwenden ausschließlich synthetische Daten in einem isolierten Prüfverzeichnis.
Ein Test dieses Doku-Pakets prüft nur Struktur und Verweise, nicht die tatsächliche
Wirksamkeit der TOM.

Freigabe: [Verantwortlicher, Datenschutz, IT-Sicherheit, ggf. Personalvertretung,
Datum und Auflagen]. Nächste Prüfung: [Termin]; zusätzlich bei neuer App-Version,
neuen Modellen, Verbindungen, Empfängern, Sprecherprofilen oder Vorfällen.
AVV-/Unterauftragnehmerprüfung: [lokaler Betrieb ohne Inhaltszugriff des
Herstellers bestätigt; zusätzliche Dienste einschließlich Backup/Fernwartung
einzeln bewertet]. Offene Maßnahmen sind keine erfüllten Maßnahmen.
