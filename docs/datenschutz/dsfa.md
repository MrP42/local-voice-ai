# Muster-DSFA: lokale Besprechungsprotokollierung

Entwurf · Musterstand 03.12.2026 · keine Rechtsberatung.
Prüfpflicht: vor Einsatz durch Datenschutz und die zuständigen Stellen prüfen lassen.

## Gegenstand und Vorprüfung

Verantwortlicher: [Organisation, Anschrift, Kontakt]. Fachverantwortung:
[Funktion]. Datenschutzkontakt: [Kontakt]. Verfahren/App-Version: [Version,
Konfiguration, Modelle]. Zweck: [konkrete Besprechungsarten und Protokollzweck].
Umfang: [Personengruppen, Anzahl, Häufigkeit, Dauer, Endgeräte, Einsatzorte].
Besondere Kategorien, Berufsgeheimnisse und schutzbedürftige Personen:
[erwartete Inhalte und Ausschlüsse]. Eine Stimme allein ist nicht automatisch
eine Identifizierungsbiometrie; Zweck und Verfahren des Stimmvergleichs sind
gesondert zu bewerten.

Prüfung der DSFA-Pflicht: [Kriterien, anwendbare Aufsichtslisten, Ergebnis,
Begründung, Datum]. Dieses Papier dokumentiert auch eine Vorprüfung; es behauptet
weder eine allgemeine DSFA-Pflicht noch deren Entfallen wegen lokaler Verarbeitung.
Bei erforderlicher DSFA ist es vollständig auszuarbeiten, bevor der Einsatz beginnt.

## Verarbeitung und Rechtsgrundlagen

Die [Datenflüsse mit Codebelegen](README.md) gehören zur Verfahrensbeschreibung:
Audio → lokale Transkription/Sprechertrennung → Transkript/Notizen → lokales
Sprachmodell → geprüftes Protokoll → freigegebene Empfänger.
Speicherorte: [Gerät, App-Datenordner, Exportablage, Backups, Zugriffsgruppen].
Die [TOM](tom.md) sind mit örtlichen Nachweisen zu ergänzen.

Rechtsgrundlage je Zweck: [konkrete Norm bzw. wirksame Einwilligung und Begründung].
Aufnahmebefugnis einschließlich § 201 StGB: [geprüfte Zulässigkeit].
Besondere Kategorien/biometrische Identifizierung: [zusätzliche Grundlage,
Erforderlichkeit oder Ausschluss]. Mitbestimmung und interne Werkzeugfreigabe:
[Prüfung]. Lokaler Softwarebetrieb ohne Inhaltszugriff des Herstellers folgt dem
abgegrenzten Basisszenario im Überblick; zusätzliche Dienste erfordern eine eigene
Rollen-/AVV- und Empfängerprüfung.

## Erforderlichkeit und Verhältnismäßigkeit

| Prüffrage | Auszufüllende Bewertung |
|---|---|
| Warum genügt ein handschriftliches Ergebnisprotokoll nicht? | [Alternativen und konkreter Mehrwert] |
| Muss Audio entstehen, müssen beide Tonspuren erfasst werden? | [Minimierung, Ausschluss fremder Programme und Unbeteiligter] |
| Sind Wortprotokoll, Namen, Redeanteile oder Stimmvergleich nötig? | [jeweils begründen oder deaktivieren; keine Leistungs-/Verhaltenskontrolle] |
| Wie bleiben Teilnahme und Ablehnung ohne Nachteile möglich? | [Alternative ohne Aufnahme, Ablauf bei später Hinzukommenden/Widerruf] |
| Wie wird Richtigkeit gesichert? | [menschliche Prüfung von Zitaten, Namen, Aufgaben vor Weitergabe; keine automatisierten Entscheidungen über Personen] |
| Wie werden Rechte und Transparenz umgesetzt? | [Information vor Start, Nachweise getrennt von bloßer Hinweisbereitstellung, Auskunft/Berichtigung/Löschung, Beschwerdeweg] |

## Risiken und Maßnahmen

Bewertungsmaßstab vorab festlegen: [Skala für Eintrittswahrscheinlichkeit und
Schadensschwere aus Sicht der betroffenen Personen, Akzeptanzkriterien]. Jede
Zeile braucht eine Bewertung vor und nach Maßnahmen, Zuständigkeit und Nachweis.

| Risiko für Betroffene | Möglicher Schaden | Maßnahme/Nachweis | Vorher → nachher; verantwortlich |
|---|---|---|---|
| Unbemerkter Systemton, fehlende oder widerrufene Zustimmung | Vertraulichkeitsverlust, unzulässige Aufnahme | [Hinweis, tatsächliche Zustimmungen aller Anwesenden, Stopp-/Nur-Notizen-Ablauf erproben] | [Bewertung; Funktion] |
| Geräteverlust oder unberechtigter lokaler Zugriff | Offenlegung auch sensibler Aussagen | [Geräteverschlüsselung, Kontentrennung, Bildschirmsperre, Berechtigungsprüfung] | [Bewertung; Funktion] |
| Externe KI, MCP, Sync oder falsch adressierter Export | Kontrollverlust über Kopien, Drittlandbezug | [Verbindungen deaktivieren, Netztest, Empfängerprüfung und freigegebene Ablagen] | [Bewertung; Funktion] |
| Falsches Transkript oder falscher Sprecher | Fehlzuordnung, Rufschaden, falsche Aufgaben | [Prüfung, Korrektur, Betroffenenrückmeldung, keine Personalbewertung] | [Bewertung; Funktion] |
| Stimmabgleich/Profilbildung | Wiedererkennung gegen den Willen, Verknüpfbarkeit | [getrennte Bewertung/Einwilligung, Verzicht als Standard für diesen Einsatz, keine Profilfunktion zusagen] | [Bewertung; Funktion] |
| Zu lange Speicherung und verbliebene Kopien | Dauerhafte Offenlegung | [Fristen je Datenart, Löschprobe inkl. Fassungen/Backups/Importoriginalen; AfterMinutes-Grenzen prüfen] | [Bewertung; Funktion] |
| Fehlender Zugang zu eigenen Daten oder unklare Verantwortung | Rechte können nicht ausgeübt werden | [zuständige Stelle, Such-/Auskunftsablauf, dokumentierte Reaktion] | [Bewertung; Funktion] |

## Restrisiko und Entscheidung

[Datenschutz-Votum]: [Datum, Bewertung, verbleibende Risiken und Auflagen].
Betroffenenperspektive: [wie eingeholt oder warum nicht; Ergebnis].
IT-Sicherheit/Personalvertretung: [Beteiligung, Stellungnahme].
Entscheidung des Verantwortlichen: [nicht freigegeben / mit Auflagen freigegeben,
Begründung, zuständige Person, Datum]. Bei verbleibendem hohen Risiko ist vor
Beginn die Notwendigkeit einer vorherigen Konsultation der Aufsicht zu klären.
Offene Punkte mit Frist: [Punkt, Funktion, Termin, Nachweis].
Wiedervorlage: [Termin] und bei neuen Modellen, Verbindungen, Sprecherprofilen,
Zwecken, Empfängern oder relevanten Vorfällen. Kein Einsatz mit ungeklärter
Rechtsgrundlage oder unerfüllten Freigabeauflagen.
