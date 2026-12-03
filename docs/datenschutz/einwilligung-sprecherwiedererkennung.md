# Muster: gesonderte Einwilligung in Sprecherwiedererkennung

Entwurf · Musterstand 03.12.2026 · keine Rechtsberatung.
Prüfpflicht: vor Einsatz durch Datenschutz und die zuständigen Stellen prüfen lassen.

## Verfügbarkeit und Grenze

Der [geprüfte Code](../../apps/local-voice/src-tauri/src/managers/meetings/voiceprint/mod.rs)
berechnet Stimmvektoren nur innerhalb derselben Besprechung, vergleicht Sprecher
derselben Spur und schlägt Zusammenführungen vor. Vektoren bleiben im
Prozessspeicher; gespeicherte Ablehnungen enthalten Sprechernummern.
Besprechungsübergreifende Stimmprofile sind noch nicht umgesetzt; sie stehen im
[Konzept, Schritt 2b/2c](../konzept-stimmprofile.md). Dieses Muster schaltet keine
Funktion frei und verspricht weder Profillöschung noch Exportfunktionen, die im
Ist-Stand fehlen. Keine Einwilligungen für einen noch unbestimmten späteren
Profilbetrieb auf Vorrat einholen.

Für eine technische Verarbeitung zur eindeutigen Identifizierung ist die
Einordnung als biometrische Daten und Art. 9 DSGVO zusätzlich zu Art. 6 zu prüfen.
Die Einordnung des heutigen Vergleichs innerhalb einer Besprechung ist ebenfalls
vor Einsatz zu klären. Die nachstehende ausdrückliche Erklärung ist ein Muster,
keine Feststellung der Rechtmäßigkeit oder der passenden Rechtsgrundlage.
Nicht mit allgemeiner Aufnahmezustimmung, Sprechertrennung oder Stimmenklonen
gleichsetzen.

## Information zum konkret ausgewählten Verfahren

Verantwortlicher: [Organisation, Anschrift, Kontakt]. Datenschutzkontakt:
[Kontakt]. Verfahren und Version: [App, Modell, Hinweisfassung]. Betroffene
Besprechung: [Titel/Termin]. Zweck: [konkret erforderlicher Stimmvergleich].

Für den heutigen Vergleich werden aus Sprachabschnitten Zahlenvektoren gebildet,
um ähnlich klingende Sprecher derselben Spur zusammenzuführen. Es entsteht kein
dauerhaftes Personenprofil und kein Abgleich mit anderen Besprechungen. Die
Vektoren werden nicht auf Datenträger geschrieben; verworfene Vorschläge und
bestätigte Sprecherzuordnungen können als Besprechungsdaten fortbestehen.
Fehlzuordnungen sind möglich; [zuständige Funktion] prüft Vorschläge, bevor daraus
Namen oder Aussagen im Protokoll übernommen werden. Keine Leistungs- oder
Verhaltenskontrolle, keine automatisierten Entscheidungen über Personen.

Verarbeitung: lokal auf [Gerät/Standort]. Zugriff: [berechtigte Funktionen].
Keine Übermittlung der Vektoren an den Softwarehersteller, keine Unterauftragnehmer
für diesen lokalen Verarbeitungsschritt und kein hierfür vorgesehener AVV mit dem
Hersteller. Zusätzliche Empfänger von Audio, Transkript und Zuordnungen:
[Empfänger/Dienste oder Ausschluss, Drittlandbezüge]. Deren Bedingungen sind
gesondert in der [Protokollierungsinformation](einwilligung-protokollierung.md)
auszufüllen; lokale Vektoren machen andere Kopien nicht automatisch lokal.

Aufbewahrung der gespeicherten Zuordnungen/Ablehnungen: [Frist, Löschweg und
Kopien]. Nachweis dieser Einwilligung: [Frist/Zweck]. Rechtekontakt für Auskunft,
Berichtigung, Löschung, Einschränkung und ggf. Datenübertragbarkeit:
[Kontakt und Ablauf]. Beschwerde: [Aufsichtsbehörde/Kontakt].

## Erklärung zum heutigen Vergleich

[ ] Ich willige ausdrücklich und freiwillig in den beschriebenen lokalen
Stimmvergleich innerhalb der bezeichneten Besprechung ein, einschließlich der
Bildung und des Vergleichs der dafür benötigten Stimmvektoren. Soweit diese
Verarbeitung unter Art. 9 DSGVO fällt, umfasst meine ausdrückliche Einwilligung
diese biometrische Verarbeitung für den genannten Zweck.

[ ] Ich willige nicht ein. Meine Teilnahme erfolgt ohne Sprecherwiedererkennung
und ohne Nachteile; die Organisation nutzt [konkrete Alternative ohne diesen
Stimmvergleich, z. B. manuelle Sprecherzuordnung].

Keine Auswahl bedeutet keine Zustimmung. Vor Verarbeitung ist die Zustimmung
aller vom Vergleich erfassten Personen zu prüfen. Das Muster verlangt eine
organisatorische Umsetzung; es behauptet kein vorhandenes personenbezogenes
Stimmvergleichs-Einwilligungstor.

Widerruf jederzeit für die Zukunft unter [Widerrufskontakt] oder bei
[Aufnahmeleitung]. Ab dann erfolgt kein weiterer einwilligungsbasierter Vergleich
meiner Stimme; [verantwortliche Funktion] stoppt den Vergleich und klärt die
Löschung vorhandener Zuordnungen/Kopien sowie etwaige konkret begründete
Aufbewahrungspflichten. Die Rechtmäßigkeit vor dem Widerruf bleibt unberührt.

Person/Identität: [Angabe]. Datum/Uhrzeit, Erklärungskanal, Unterschrift bzw.
Nachweisreferenz: [Nachweis]. Kopie ausgehändigt: [Datum/Kanal].

## Erst bei später implementierten Profilen neu ausarbeiten

Vor einem besprechungsübergreifenden Profilbetrieb sind Zweck, Rechtsgrundlage,
Profilbeiträge, Verschlüsselung, Zugriff, Modellversion, Speicherfrist,
Widerrufs-/Lösch-/Auskunftsablauf, mögliche Geräteübertragung und Fehlzuordnungen
an der realen Implementierung neu zu prüfen. Erst dann eine eigene, ungekoppelte
ausdrückliche Einwilligung mit diesen konkreten Angaben vorlegen. Die obige
Erklärung deckt diesen zukünftigen Betrieb nicht ab.
