# Local Voice – Dachziel und Weiterentwicklung (Desktop, Mac, iOS)

Stand: 01.12.2026 · Geltung: Desktop (Windows, Mac) und iPhone gleichrangig · Sprache: Deutsch

Diese Datei ist die knappe Dachsicht über alle Stränge. Einzelheiten stehen in den Issues, in
`apps/local-voice/AGENTS.md` (Bau, Release, Hotfix, EDR-Regeln) und in den Zielpapieren unter
`koordination/*/GOAL.md`; sie werden hier nur verwiesen, nicht wiederholt.

**Quellenlage.** Geprüft am 01.12.2026 gegen `origin/main` (`c299e1c`), `origin/hotfix/0.31` (`c74e48d`),
die Tags `app-v*`, die Release-Anhänge sowie offene und zuletzt geschlossene PRs und Issues über die
GitHub-REST-Schnittstelle. Der Arbeitsbaum war ein flacher Klon (122 Commits ab 24.11.); ältere Historie ist
nur über PR-Titel belegt. Nichts wurde gebaut oder getestet. Aussagen ohne Beleg sind als **Vermutung**
oder **Vorschlag** gekennzeichnet.

---

## 1. Zielbild

1. Local Voice ist eine eigenständige App für Diktat, Gespräch, Besprechung, Vorlesen und Bibliothek. Sie läuft
   ohne Claude- oder Codex-Installation; Abo- und API-Modelle sind Zusätze, nie Voraussetzung.
2. Erkennung, Sprachausgabe, Protokoll und Abruf laufen zuerst lokal. Inhalte verlassen das Gerät nur nach
   ausdrücklicher Freigabe je Anbieter (Versandvertrag #604, Cloud-Sperre #601, #613).
3. AI first: Die naheliegende Handlung ist eine Frage oder ein Auftrag an die KI (Fragen-Feld, Strg+K,
   Sprechfläche), nicht ein Formular. Antworten nennen ihre Belege oder sagen „kein Beleg“.
4. Desktop und iPhone sind gleichwertig. Was auf einem Gerät beginnt (Buch, Lesestand, Stimme, Besprechung,
   Auftrag), geht auf dem anderen ohne Handgriff weiter.
5. Die Oberfläche ist ruhig: eine Hauptaktion je Fläche, Werkzeuge erscheinen bei Bedarf (#785, #1022,
   iOS-Redesign). Rahmen am Desktop Fluent 2 und Segoe UI, am iPhone die Apple-Richtlinien.
6. Die App ist firmentauglich: keine bekannten EDR-Auslöser, signierte Programmdateien, Firmenprofil mit
   strengen Voreinstellungen (#872).
7. Auslieferung in kleinen Schritten über den Hotfix-Kanal (Standardweg seit 26.11.2026); ein Minor-Release nur,
   wenn etwas nicht hotfix-fähig ist (Migration, neues Modell oder neue Abhängigkeit, größeres Feature) oder
   Mac/iOS es verlangen (`apps/local-voice/AGENTS.md`, Abschnitt „Hotfixes“).
8. Zusammenarbeit (gemeinsamer Besprechungsraum #1034) ist Ende-zu-Ende verschlüsselt, abschaltbar und
   selbst hostbar.

---

## 2. Stand am 01.12.2026

### 2.1 Auslieferung

| Punkt | Stand | Beleg |
|---|---|---|
| Windows | 0.31.14 veröffentlicht am 29.11.2026, als „latest“ gesetzt | Release `app-v0.31.14` |
| Mac | zuletzt 0.31.13; 0.31.14 hat keine Mac-Anhänge. Von den 14 Hotfixes tragen fünf Mac-Anhänge (0.31.3, .5, .9, .10, .13) | Anhänge der Releases |
| Hotfix-Takt | 0.31.0 am 26.11., danach 14 Hotfixes vom 27. bis 29.11. | Releases `app-v0.31.0` bis `app-v0.31.14` |
| `main` | Version 0.31.9; `hotfix/0.31` ist 15 Commits voraus (0.31.10 bis 0.31.14 nicht zurückgeführt) | `tauri.conf.json`, `git rev-list`, kein offener Rückführungs-PR |
| iPhone | eigene Version 0.2.0 (Build 2), Verteilung als Entwicklungsinstallation; laut Versionsregel soll sie dem großen Desktop-Release folgen | `apps/apple/VoicePhone-Info.plist`, `apps/apple/RELEASING.md` |
| Prüfläufe | einziger Workflow im Repo-Root ist das Windows-Release auf Tag `app-v*`; Windows-Tor und Mac-Tor laufen lokal | `.github/workflows/release-windows.yml` |
| Umfang | 344 offene Issues, 27 offene PRs (16 Entwürfe); 125 gemergte PRs seit 24.11., davon 43 mit iOS oder iPhone im Titel | REST-Abfrage 01.12. |

### 2.2 Stränge

| Strang | Erreicht | Offen | Beleg |
|---|---|---|---|
| Hotfix-Kanal | Hotfix ist Standardweg; Update-Fenster mit Änderungsliste und Sperre | Fehlermeldung bei gescheiterter Installation, Versionsvergleich | #869 (zu), #930, #931, #939, #1062; offen #1063, #941 |
| Bibliothek und Vorlesen | Vorlesen in der Bibliothek (B1) in 0.31.9 | Fortschritt-Sync B2a bis B2g; nur B2a als Entwurf | #1011, #1021; #1014 bis #1020, PR #1047 |
| Aufnahmen ruhig | Y1, Y3, Y4, Y7, Y8 in 0.31.10 bis 0.31.12 | Y2, Y5, Y6, Y9; Y10 zurückgestellt; Folgen #1058, #1061 | Epic #1022; #1048, #1051, #1053, #1056, #1057 |
| Besprechungsraum | Epic und Pakete K0 bis K9 angelegt, Plan nach Codex-Prüfung angepasst | alles; nicht hotfix-fähig | Epic #1034, #1035 bis #1044 |
| iOS-Redesign | Konzepte „Sprechen“, „Vorlesen“, App-Analyse auf Zweig `docs/ios-redesign-konzept` | vier Entwurfs-PRs vom 01.12., Mac-Tor und Simulatorbilder stehen aus; R4 bis R10, P3 bis P7 | PR #1065 bis #1068 |
| iPhone-Angleichung | Vorlese-Seiten, Buchseite, eigene Stimmen, mehrere Erzähler, Hintergrund-Transkription, Navi-Fortsetzen | Aufträge wie am Desktop, Zwei-Pass-Transkription, Release-Sperre „Sprechen“ | #786, #795, #898, #964, #937, #1013; offen #796, #801, #521, #760 |
| Vorlese-Aussprache | Zahlen, Kürzel, Lexikon mit Dialog in 0.31.3 bis 0.31.5 | Einstieg, Härtung, Versalien | #969, #979, #980, #984; offen #943, #988, #992, #983, #982 |
| Text aufbereiten | Buchmodus in 0.31.8 | Reste, Erreichbarkeit überall | #1006, #1007; offen #976, #783, #1008, #1009 |
| Live-Übersetzung | am Desktop in 0.31.6 (24 Sprachen) | Reste; Desktop-Fassungen am iPhone | #948, #950, #985; offen #782, #999, #987 |
| EDR-Härtung | E1, E2, E3, E7 Teil 1, Firmenprofil A und B gemergt (25.11.) | E3b, E4 bis E8, E10; die Issues zu E1 bis E3 sind noch offen | #892, #895, #894, #879, #890, #900; Epic #872 |
| Projekte als Räume | im Start-Chat, eigene Seite entfernt | Restpunkte, Wissen je Projekt | #826 (zu), #830, #832; offen #835, #827 |
| Planung, Terminfindung | P0 bis P5, U1, U2, TF1, TF2, TF3, TF5 gemergt | TF4 und TF6 ohne gemergten PR (Vermutung: offen), Adapter B und A, #840 bis #843 | Epic #534, #845; #851, #852, #858, #860, #861 |
| Hörbuch | Pause und Tempo (P1a) gemergt | drei Entwurfs-PRs seit 25.11. | #820; PR #824, #833, #834; #798, #809 |
| Modelle | – | Ternary Bonsai 2.5 27B, llama.cpp b12220 als Entwurf | #1054, PR #1055 |

### 2.3 Bekannt rot auf `main`

Diese Befunde verdecken neue Fehler und gehören nicht in fremde PRs (Root-`AGENTS.md`, Abschnitt
„Vorbestehendes Rot“).

| Bereich | Befund |
|---|---|
| Playwright | #1064 (`llm-model-updates.spec` 11/11), #1050, #1060 (Zeitzone), #897, #857, #932, #721, #409, #298 |
| Rust | #778 (4 bis 5 Tests rot oder instabil), #469, #343 |
| Apple | #822 (Swift-6-Gate), #519 (sechs UI-Tests), `test_phonon_sync_contracts.py` (rot laut PR #1065 bis #1068; kein eigenes Issue gefunden) |
| Werkzeuge | #605 (`vendor-wai-suite.py --check`) |

### 2.4 Zielpapiere unter `koordination/`

Alle acht Papiere stammen laut Kopfdaten aus September und Oktober 2026 und beschreiben den Stand um 0.21.0.

| Papier | Zustand laut Kopf | Einordnung heute |
|---|---|---|
| `koordination/aufnahmen-ui/GOAL.md` | READY | abgelöst durch Epic #1022 |
| `koordination/granola-besprechungen/GOAL.md` | BLOCKED | fortgeführt in #495, #534, #1034 |
| `koordination/integrationen/GOAL.md` | EXECUTING | fortgeführt in #534, #845 (M365) |
| `koordination/issues-abschluss/GOAL.md` | BLOCKED | Stand 0.21.0, überholt (#70) |
| `koordination/lokaler-agent/GOAL.md` | DISCOVERY | ruht |
| `koordination/workflow-automation/GOAL.md` | DISCOVERY | ruht |
| `koordination/tts-provider/GOAL.md` | COMPLETE | abgeschlossen |
| `koordination/ui-vorlesen-kompakt/GOAL.md` | COMPLETE | abgeschlossen; Nachfolger #785, #1011 |

Ebenfalls veraltet: `docs/STATUS.md` (Stand 17.08.), `docs/ROADMAP.md` (Stand 24.08., ab 0.13.0) und
`docs/apple-paritaet.md` (führt unter anderem die iPhone-Aufnahme mit Live-Transkript als offen, obwohl
`iPhone/LiveMeeting` laut #801 besteht).

---

## 3. Prioritäten

| Rang | Thema | Begründung |
|---|---|---|
| 1 | Auslieferung und Basislinie ordnen | Jeder weitere Hotfix baut auf `hotfix/0.31`; solange 0.31.10 bis 0.31.14 nicht auf `main` stehen und der Mac hinterherläuft, wächst die Abweichung. Rote Tests auf `main` machen jedes Tor unscharf. Kleiner Aufwand, senkt das Risiko aller folgenden Pakete. |
| 2 | Fortschritt-Sync Desktop ↔ iPhone ↔ Mac (B2) | Ausdrücklicher Auftrag vom 29.11. (#1011) und Kern von „gleichwertig“. B1 ist ausgeliefert, der Sync laut Codex-Diagnose nicht durchgängig; es droht Verlust von Lesezeichen am iPhone (#1019). |
| 3 | iPhone: Redesign „Sprechen“ und „Vorlesen“, Datenschutz- und Qualitätsbefunde | Vier Entwurfs-PRs warten seit heute auf das Mac-Tor. Zwei datenschutzrelevante Mikrofon-Befunde (#772, #774) sind seit 21.11. offen; „Sprechen“ ist gesperrt, bis die Nachweise aus #521 vorliegen. |
| 4 | Aufnahmen ruhig abschließen (Y5, Y2, Y6, Y9) | Fünf von zehn Paketen sind ausgeliefert; der Übergangszustand (Spalte „Bedienung“ noch da) soll kurz bleiben. Hotfix-fähig. |
| 5 | EDR-Härtung: Rest und Inhaltsrichtlinie | Firmentauglichkeit ist Voraussetzung für den Einsatz bei Kunden. #1045 (CSP, Asset-Bereich) ist zugleich Voraussetzung für K3 und K9. |
| 6 | Gemeinsamer Besprechungsraum: K0 bis K2 | Größter neuer Baustein, braucht ADR, Migration und Hub. Zuerst Vertrag und Kern, Auslieferung mit dem nächsten Minor. |
| 7 | Vorlese-Qualität und Text aufbereiten: Reste | Kleine, hotfix-fähige Folgepakete; laufen neben den Rängen 2 bis 4 mit. |
| 8 | Wissen mit RAG je Projekt und global | Folgt auf die fertigen Projekträume (#826); beginnt mit einem ADR-Nachtrag. |
| 9 | Planung und Terminfindung: Reste | Kern ist gemergt; offen sind Mails, Abschluss und Adapter. Wird für K5 gebraucht. |
| 10 | Hörbuch, neue Modelle | Entwürfe liegen vor; Bündelung im nächsten Minor. |

---

## 4. Nächste Arbeitspakete

Spalte **Hotfix**: ja = ohne Migration, neues Modell oder neue Abhängigkeit auslieferbar; „iOS-Bau“ = kommt
über einen iPhone-Bau, nicht über den Desktop-Kanal. Spalte **Zuschnitt**: Codex = Backend und Leitungen,
Claude = sichtbare Oberfläche (Entwurf Fable, Umsetzung Opus, Revisor Codex wie in #1022). Akzeptanz ohne
Issue-Bezug ist ein Vorschlag.

### A – Auslieferung und Basislinie

| Paket | Bezug | Plattform | Inhalt | Akzeptanz | Abhängig von | Hotfix | Zuschnitt |
|---|---|---|---|---|---|---|---|
| A1 | AGENTS Hotfixes | Desktop | `hotfix/0.31` per PR nach `main` zurückführen | `main` zeigt Version 0.31.14; `docs/releases/0.31.10.md` bis `0.31.14.md` auf `main`; `git rev-list --count origin/main..origin/hotfix/0.31` = 0 | – | entfällt | Codex |
| A2 | AGENTS Hotfixes | Mac | Mac-Lauf für den jeweils letzten Hotfix | `latest.json` des neuesten Release enthält `windows-x86_64`, `darwin-aarch64`, `darwin-x86_64` | – | entfällt | Patrick (MacBook) |
| A3 | #1064, #1050, #1060, #897, #857, #932, #778, #822, #519 | Desktop, iOS | rote Basislinie abbauen, je Befund ein kleiner PR | jede genannte Spec grün oder mit Begründung in einer geführten Ausnahmeliste; kein neuer PR nennt mehr „auf main schon rot“ ohne Issue | – | ja (nur Tests) | Codex |
| A4 | #1063, #941 | Desktop | Update: sichtbare Fehlermeldung, erneuter Versuch, SemVer-Vergleich, atomare Vermerke | Test: gescheiterte Installation zeigt Meldung und erlaubt zweiten Versuch; Vermerk übersteht Abbruch beim Schreiben | – | ja | Codex, Meldung Claude |
| A5 | PR #703, #608, #603, #439, #430, #415, #360, #356, #350, #212, #120, #32 | alle | Alt-PRs sichten: aktualisieren, mergen oder schließen | kein offener PR älter als 14 Tage ohne Vermerk zum weiteren Weg | Entscheidung Patrick | entfällt | Coordinator |
| A6 | `docs/apple-paritaet.md`, `apps/apple/RELEASING.md` | iOS, Mac | Paritätsmatrix und Apple-Version auf den Stand bringen | Matrix deckt alle Zeilen aus 2.2 ab; Marketingversion folgt der Versionsregel | nächstes Minor | entfällt | Codex |

### B – Bibliothek und Fortschritt-Sync (#1011)

| Paket | Bezug | Plattform | Inhalt | Akzeptanz | Abhängig von | Hotfix | Zuschnitt |
|---|---|---|---|---|---|---|---|
| B2a | #1014, PR #1047 | Desktop, iOS | Vertrag und gemeinsame Fixtures | Fixture in TypeScript, Rust und Swift grün; Swift am Mac-Tor belegt | Mac-Tor | ja (nur Tests) | Codex |
| B2b | #1015 | iOS | Fortschritt nach Pause und Stopp senden, im Vordergrund holen | Test: Pause löst genau einen Push aus; Rückkehr in den Vordergrund holt vor dem Abspielen | B2a | iOS-Bau | Codex |
| B2c | #1016 | Desktop | Fortschritt stößt Sync an, Player wartet auf ersten Pull | Test: Öffnen eines Buchs nach App-Start nutzt den geholten Stand, nicht den lokalen älteren | B2a | ja | Codex |
| B2d | #1017 | Desktop | Weiterlesen aus `progress.text` statt nur `tts.resume` | ausgesetzte Fixture-Fälle „B2d“ scharf und grün | B2a | ja | Codex |
| B2e | #1018 | Desktop, iOS | Kurzbuch-Schlüssel angleichen (`doc:…` und `text:…`) | ausgesetzte Fixture-Fälle „B2e“ grün; alte Schlüssel werden gelesen | B2a | ja, wenn ohne Migration | Codex |
| B2f | #1019 | Desktop, iOS | Herkunft und Konflikte, Lesezeichen-Verlust am iPhone beheben | iPhone verbucht `tts.resume.*` und `tts.bookmarks.*` nicht mehr ohne Anwendung; Konfliktfall „beide offline gelesen“ grün | B2a | ja | Codex; Hinweis „Weiter bei … (vom iPhone)“ Claude |
| B2g | #1020 | alle | Abnahme über Hub und Geräte | auf dem iPhone bis Kapitel 3 hören, Desktop öffnen: Desktop bietet Kapitel 3 an und umgekehrt, ohne Handgriff (#1011) | B2b bis B2f | entfällt | Patrick (Geräte) |
| B3 | #1033 | Desktop | Ende des Vorlesens in der Wiedergabeleiste ankündigen | Playwright-Test, Bilder hell und dunkel | – | ja | Claude |

### C – iPhone: Redesign, Datenschutz, Qualität

| Paket | Bezug | Plattform | Inhalt | Akzeptanz | Abhängig von | Hotfix | Zuschnitt |
|---|---|---|---|---|---|---|---|
| C0 | Zweig `docs/ios-redesign-konzept` | iOS | Konzepte per PR nach `main` | drei Dateien unter `apps/apple/docs/ios-redesign/` auf `main` | – | entfällt | Claude |
| C1 | PR #1065, #1067 | iOS | Vorlesen R1, R2, R3 | Verträge grün, Mac-Tor (Bau, UI-Tests) grün, Simulatorbilder hell, dunkel, AX5 | Mac-Tor | iOS-Bau | Claude |
| C2 | PR #1066, #1068 | iOS | Sprechen P1, P2 | wie C1; Kopfzeile mit genau drei Zielen je ≥ 44 pt | Mac-Tor | iOS-Bau | Claude |
| C3 | Konzept Vorlesen R4 bis R10 | iOS | Seite öffnet sofort, Lesen und Hören, Bearbeiten, Stimme und Tempo, Mini-Player | je Paket die Akzeptanz aus dem Konzept; Gerätedurchgang Standard, AX3, AX5 mit VoiceOver | C1, Entscheidungen 7.2 | iOS-Bau | Claude |
| C4 | Konzept Sprechen P3 bis P7 | iOS | ruhiger Verlauf, Hinweis „nicht gehört“, Einstellungen bündeln, Reiter = Gespräch | wie C3; P6 erst nach Entscheidung zur Notiz | C2, Entscheidungen 7.2 | iOS-Bau | Claude |
| C5 | #774, #772, #768 | iOS | Stummschaltung ohne Wettlauf, Erkenner-Kontext bei Bereichsentzug | Test mit Gegenprobe: nach „stumm“ erreicht kein Puffer den Erkenner; entzogener Bereich ist beim nächsten Abruf nicht mehr im Kontext | – | iOS-Bau | Codex |
| C6 | #760, #521 | iOS | „Sprechen“: durchgehender Strom, Nachweise für die Freischaltung | erster Ton p95 ≤ 1,2 s (Vorlage, warm, lokal), ≤ 4 s mit Abruf; Eval-Tor E9 bestanden; kein Zwischenergebnis wird als Endergebnis gesendet (#521, #760) | C5 | iOS-Bau | Codex; Gerätetest Patrick |
| C7 | #801, #829 | iOS | Besprechung: Zwei-Pass-Transkription, lokale Protokolle | Akzeptanz aus #801; Stand der zwölf Kommentare vor Beginn prüfen | – | iOS-Bau | Codex |
| C8 | #974, #958, #825, #821, #747, #933 | iOS | Barrierefreiheit: Lokalisierung, Dunkelmodus, größte Schrift | je Befund Bild bei AX5 hell und dunkel, VoiceOver-Beschriftung geprüft | – | iOS-Bau | Claude |
| C9 | #796 | iOS, Desktop | Aufträge vom iPhone (KI-Dokument, Übersetzung, Hörbuch) | Architekturentscheid zuerst; danach starten, verfolgen, abbrechen vom iPhone, Ergebnis in beiden Bibliotheken | B2, Entscheid Codex | offen | Codex, danach Claude |

### D – Aufnahmen ruhig (#1022)

Reihenfolge laut angepasstem Plan: Y5 → Y2 → Y6 → Y9. Abnahme je Paket laut Epic: Texte in Englisch und
Deutsch, Playwright-Test, Bilder hell und dunkel, bestehende Modultests grün, Codex-JA und grünes
Windows-Tor auf demselben Kopf.

| Paket | Bezug | Plattform | Inhalt | Akzeptanz | Abhängig von | Hotfix | Zuschnitt |
|---|---|---|---|---|---|---|---|
| D0 | #656 | Desktop | sichtbarer Modulname „Gespräche“ als eigener Text-PR | Navigation, Seitenkopf, Startseite und Hilfe einheitlich; interne Schlüssel unverändert | Bestätigung Patrick | ja | Claude |
| D1 | PR #504, #505 | Desktop | Teilnehmerhinweis und Terminvorbereitung aktualisieren und mergen | beide PRs auf aktuellem `main`, Konflikte gelöst, gemergt | – | prüfen | Codex |
| D2 | Y5 #1027 | Desktop | Aufnahme-Kapsel und Live-Ansicht; Warnungen, Mikrofonwahl, Teilnehmerhinweis | jede Funktion der heutigen Aufnahmekarte ist erreichbar (Liste im Codex-Kommentar zu #1022) | D1 | ja | Claude |
| D3 | Y2 #1024 | Desktop | ein Blatt, Spalte „Bedienung“ entfällt | keine Funktion entfällt; ungespeicherte Notizen und laufende Antworten überstehen den Reiterwechsel | Y3, Y4 (fertig), D2 | ja | Claude |
| D4 | Y6 #1028 | Desktop | Modulleiste und Übersicht nach Tagen | Papierkorb-Eintrag erst mit D5 sichtbar; 390 px ohne waagerechtes Rollen | D0, D3 | ja | Claude |
| D5 | Y9 #1031 | Desktop | Papierkorb mit Rückgängig über `deleted_at` | Wiederherstellen bringt Audio, Projekt, Chat und Kalenderbezug zurück; alt gelöschte Einträge werden nicht angeboten; keine Migration | Abstimmung mit PR #824, #833, #834 | ja | Codex (Pfad), Claude (Ansicht) |
| D6 | #1058, #1061 | Desktop | Folgen aus Wiedergabe-Leiste und Suche | Akzeptanz je Issue | – | ja | Claude |
| D7 | #536 | Desktop | Originalaudio nach dem Zuschneiden sicher löschen | Windows-Test: Austausch des Ziels durch einen Link löscht nichts Fremdes; unbekannter Ausgang wird nie als „0 Reste“ gemeldet | – | ja, wenn ohne Migration | Codex |
| D8 | Y10 #1032 | Desktop | automatisch beenden | zurückgestellt; neuer Ansatz nur als Vorschlag mit Rückfrage | Issue-Update | – | – |

### E – EDR-Härtung (#872)

| Paket | Bezug | Plattform | Inhalt | Akzeptanz | Abhängig von | Hotfix | Zuschnitt |
|---|---|---|---|---|---|---|---|
| E-Abschluss | #873, #874, #877, #882 | Windows | Restpunkte der gemergten Pakete prüfen, Issues schließen | je Issue: Rest benannt oder geschlossen | – | entfällt | Codex |
| E3b | #891 | Windows | Hub-Sync über WinHTTP statt `curl.exe` | Sperrklinke meldet `ENTFALLEN` für `curl`; Sync-Tests grün | – | ja (Vermutung) | Codex |
| E10 | #883, #1045 | Desktop | Inhaltsrichtlinie setzen, Asset-Bereich begrenzen | `app.security.csp` ist gesetzt und restriktiv: `default-src 'self'`; `script-src` ohne `'unsafe-inline'`, `'unsafe-eval'` und ohne Platzhalter `*`; `object-src 'none'`; `base-uri 'self'`; `frame-ancestors 'none'`; `connect-src`, `img-src` und `media-src` nennen nur Tauri-IPC, das Asset-Protokoll und ausdrücklich begründete Ziele (keine Schema-Platzhalter wie `https:` oder `data:` in `script-src`/`connect-src`); ein Test liest die Richtlinie aus `tauri.conf.json` und schlägt bei jeder dieser Lockerungen fehl; Negativtest: eingeschleustes Inline-Skript und Abruf einer fremden Adresse werden blockiert und als Verstoß gemeldet; Asset-Scope nennt nur benötigte Ordner, Zugriff auf eine Datei außerhalb schlägt im Test fehl; Playwright-Lauf der bestehenden Kernflüsse ohne CSP-Verstoß | – | ja (Vermutung) | Codex |
| E4 | #875, #916 | Windows | nur signierte Programme starten, Laufzeiten mitliefern | kein Start einer unsignierten Datei aus dem Datenordner; Schalter gegen Programm-Downloads wirkt | E5 | nein | Codex |
| E5 | #876 | Windows | Authenticode für alle Programmdateien, harte Prüfung im Release-Lauf | Release-Lauf bricht ab, wenn eine EXE oder DLL ohne gültige Signatur ist | Zertifikat (7.3) | nein | Codex |
| E6 | #881 | Windows | maschinenweite Installation, Maschinenrichtlinie | Installation unter `C:\Program Files`; Richtlinie für Benutzer nicht schreibbar | E5 | nein | Codex |
| E7, E8 | #878, #880 | Windows | Binärprüfung, Verhaltens-Basislinie, Sicherheitsdatenblatt je Release | Datenblatt als Release-Anhang; Importprofil gegen Basislinie geprüft | E5 | nein | Codex |
| E-Firma | #902, #904, #905 | Windows | Sperrtexte übersetzen, frei nutzbare Stimme im Firmenprofil, Autostart-Schutz | Firmenprofil-Paket liest vor (Piper mit CC0-Stimme); Sperrtexte in allen Sprachen | – | #904 nein (Vermutung: neues Modell), sonst ja | Codex, Texte Claude |

### F – Gemeinsamer Besprechungsraum (#1034)

| Paket | Bezug | Plattform | Inhalt | Akzeptanz | Abhängig von | Hotfix | Zuschnitt |
|---|---|---|---|---|---|---|---|
| K0 | #1035 | alle | ADR und Vertrag (Krypto, Rollen, Echtzeit, Aufbewahrung) | ADR enthält die Pflichtinhalte aus dem Plan-Kommentar zu #1034; Abweichung von ADR-0022 entschieden | – | entfällt | Codex |
| K1 | #1036 | Desktop | Kernlogik: Raum, Schlüssel, verschlüsselte Änderungen, Rechte | gleiche Testvektoren in Rust und Browser grün | K0 | nein | Codex |
| K2 | #1042 | Hub | Endpunkte: Chiffrat, Links, Ablauf, Widerruf, Echtzeit | Server sieht nur Chiffrat; Widerruf löscht am Hub | K0 | nein | Codex |
| K3, K4 | #1037, #1038 | Browser, Desktop | Besprechungsseite, Dialog „Teilen“ | Seite hell, dunkel, 390 px; „Geteilt mit n“ und „Freigabe beenden“ wirken | K1, K2, E10 | nein | Claude |
| K5 bis K7 | #1039, #1040, #1041 | alle | Einladung, live mitschreiben, Nacharbeit | je Issue; Transkript nur mit Einwilligung aller | K3, K4, Strang I | nein | Codex und Claude |
| K8 | #1043 | Desktop | Aufgaben als Kanban in `metadata_json.kanban` | ohne Migration; Karte verschieben übersteht Neustart | – | ja | Claude |
| K9 | #1044 | Desktop | Whiteboard (Excalidraw) | Lizenz der Schriften geklärt, alle Assets lokal, kein CDN-Rückfall, Startzeit gemessen | E10 | nein | Claude |

iPhone-Anteil am Besprechungsraum ist im Epic nicht ausgeplant (Vorschlag: lesender Zugang über die
Browser-Seite K3, eigener iOS-Baustein erst nach K6).

### G bis K – weitere Stränge

| Paket | Bezug | Plattform | Inhalt | Akzeptanz | Abhängig von | Hotfix | Zuschnitt |
|---|---|---|---|---|---|---|---|
| G1 | #988 | Desktop | Aussprache: Einstieg über Einstellungen und Rechtsklick im Leser | beide Wege öffnen den Dialog mit dem Wort vorbelegt | – | ja | Claude |
| G2 | #992, #983, #982 | Desktop | Lexikon härten, Versalien-Sätze | Zeitlimit und Dateigrenze mit Gegenprobe; „DIE IT IN DER SCHULE“ wird als Satz gesprochen | – | ja | Codex |
| G3 | #1008, #1009, #783 | Desktop, iOS | Text aufbereiten: Reste, überall erreichbar | Buchmodus gleicht Status beim Wiederöffnen ab; Einstieg aus Bibliothek und iPhone vorhanden | – | ja | Codex, Einstiege Claude |
| G4 | #999, #987, #782 | Desktop, iOS | Live-Übersetzung: Reste; Desktop-Fassungen am iPhone | Rücksprung bestellt nach; iPhone zeigt Umschalter nur bei vorhandener Fassung (R10) | C3 | ja und iOS-Bau | Codex, Claude |
| G5 | #913, #907 | Desktop, iOS | Stimmen-Entfernen geräteübergreifend; unbekannte Felder erhalten | entfernte Stimme verschwindet nach dem Abgleich auf dem zweiten Gerät | – | ja | Codex |
| H1 | #827 | Desktop | Wissen mit RAG: ADR-Nachtrag, dann Backend, dann Oberfläche | Projektwissen erscheint nie in fremden Projekten; Eval mit 10 bis 20 Fragen je Bereich belegt | #835 | nein (Vermutung: Index, Migration) | Codex, Karte „Wissen“ Claude |
| H2 | #835 | Desktop | Projekträume: Restpunkte | zwei fehlende Tests ergänzt, toter Aufrufer entfernt | – | ja | Codex |
| I1 | #845 (TF4, TF6), #854 | Desktop | Terminfindung: HTML-Mails, Abschluss, Deep-Link-Reste | Umfrage endet mit angelegtem Termin; Aufbewahrung 30 Tage wirkt | – | prüfen | Codex, Mails Claude |
| I2 | #534 (P6, P7), #840 bis #843 | Desktop | Outlook-Adapter, Vorlagen, Designprofile, Zusagen | je Issue | Klärung Exchange und Outlook (7.2) | nein (Vermutung) | Codex, Claude |
| J1 | PR #824, #833, #834; #862 | Desktop | Hörbuch: eigenes Modell, eigener Arbeitsprozess, Neustart gescheiterter Läufe | PRs auf aktuellem `main`, gestapelt gemergt | vor D5 abstimmen | nein (Vermutung) | Codex |
| J2 | #798, #809 | Desktop, iOS | wortgenaues Mitlesen, Transkription auf der GPU | Abweichung in ms je Kapitel gemessen; unter der Schwelle ehrlicher Hinweis | J1, B2 | nein | Codex |
| K-M | #1054, PR #1055 | Desktop | Ternary Bonsai 2.5 27B, llama.cpp b12220 | Modell im Katalog mit Hash; Messung gegen das heutige Vorgabemodell | Download-Freigabe | nein | Codex |

**Nächstes Minor (Vorschlag 0.32.0):** sammelt, was nicht hotfix-fähig ist – K1 bis K4, K9, H1, J1, E4 bis
E6, #904 und #1055. Mit dem Minor werden Paritätsmatrix und Apple-Version nachgezogen (A6).

---

## 5. Risiken und Gegenmaßnahmen

| Risiko | Beleg | Gegenmaßnahme |
|---|---|---|
| Hoher Hotfix-Takt führt zu Rückfällen und Versionsabstand zwischen Windows und Mac | 14 Hotfixes in drei Tagen; neun ohne Mac-Anhänge | Hotfixes bündeln (Vorschlag: höchstens zwei je Tag); Mac je Bündel nachziehen oder im Release-Text vermerken; Rückführung nach jedem Bündel (A1) |
| Abweichung zwischen `main` und `hotfix/0.31` | 15 Commits | A1 sofort; danach Rückführung als fester Schritt |
| Rote Basislinie verdeckt neue Fehler | Abschnitt 2.3 | A3; Ausnahmeliste statt stillem Hinnehmen |
| Datenverlust im Sync | #1019, #920 | B2a zuerst (Vertrag), Konfliktfälle als Fixture, Abnahme B2g vor Auslieferung |
| Schwache Schlüsselherkunft im Sync | #805, #291 | vor K1 entscheiden, da der Besprechungsraum dieselbe Kette nutzt (Vorschlag) |
| Datenschutz am iPhone-Mikrofon | #772, #774 | C5 vor jeder Freischaltung von „Sprechen“ |
| Parallele PRs berühren dieselben Dateien | Codex-Prüfung zu #1022: PR #504, #505, #430, #608, #824, #833, #834 | D1 und J1 vor D2 und D5; Alt-PRs sichten (A5) |
| iPhone ohne automatisches Tor | Mac-Tor und Simulatorbilder stehen bei allen vier Redesign-PRs aus | gestapelte PRs klein halten; Mac-Tor gebündelt je Stapel |
| EDR-Meldung wiederholt sich | #872: Auslöser nur dem SOC bekannt | E5 (Signatur) und E10; keine Zusage „nie wieder“, nur „kein bekannter Auslöser“ |
| Offene WebView | #1045: `csp` ist `null`, Asset-Scope `**` | E10 vor K3 und K9 |
| Krypto- und Freigabefehler im Besprechungsraum | #1034 | K0 als ADR mit Bedrohungsmodell; im Firmenprofil standardmäßig aus |
| Lizenzen | Phonon (deutsch) und Fish nicht kommerziell nutzbar; Schriften in Excalidraw | Firmenprofil ohne Phonon und Fish (#904 als Ersatz); K9 erst nach Lizenzklärung |
| Planungsstand veraltet | Abschnitt 2.4 | diese Datei bei jedem Minor und bei jedem neuen Epic fortschreiben |

---

## 6. Bewusst nicht im Umfang (bis zum nächsten Minor)

- Quellenraum N1 bis N12 (#621), Lernmodus (#728), Live-Dolmetscher (#742), Gesprächsassistenten (#554),
  Voice-Agent V2 bis V9 (#483) über die iPhone-Befunde hinaus.
- Familienfreigabe und geräteweite Ablage (#797), bis der Fortschritt-Sync (B2) abgenommen ist.
- Watch-Aufnahme (#252), Kurzbefehle und Aktionstaste (#253), Linux, Audio8 (PR #122), Nvidia-Speech (#539).
- Y10 „automatisch beenden“ (#1032) in der bisherigen Form.
- Die ruhenden Zielpapiere `koordination/lokaler-agent` und `koordination/workflow-automation`.
- Übernahme von Namen, Farben, Bildern oder Quelltext aus Yogurt, exxperts oder Open WebUI; nur Bedienmuster
  (#1022, #826).
- Produktiver Einsatz des Besprechungsraums bei Kunden vor deren Freigaben (ADR-0022).
- Aufräumläufe über fremde Dateien und das Umschreiben der alten Zielpapiere.

---

## 7. Offene Punkte, die nur Patrick erledigen kann

### 7.1 Gerätetests

| Punkt | Bezug | Erwartetes Ergebnis |
|---|---|---|
| Mac-Release am MacBook für den neuesten Hotfix | A2 | beide `darwin-*`-Einträge in `latest.json` |
| Mac-Tor und Simulatorbilder für die Redesign-PRs | #1065 bis #1068, #1047 | Bau und UI-Tests grün, Bilder hell, dunkel, AX5 |
| iPhone-Durchgang Redesign mit VoiceOver, AX3, AX5 | C1 bis C4 | Befundliste je PR |
| Fortschritt-Sync Desktop ↔ iPhone ↔ Mac | #1020 | Kapitelwechsel in beide Richtungen ohne Handgriff |
| „Sprechen“ am iPhone: Latenz, Echo, Bluetooth, Widerruf | #521, #760 | Messwerte p50 und p95 |
| Besprechung am iPhone, auch im Hintergrund und mehrsprachig | #801, #935 | Transkript und Protokoll einer echten Besprechung |
| Wiedergabe nach Navi-Ansage im Auto | #1012 | Fortsetzen ohne Handgriff (Gerätetest im Repo nicht belegt) |
| Firmen-PC mit EDR | #872, #654 | keine Meldung beim Firmenprofil-Paket; Alarmname vom SOC erfragen |

### 7.2 Entscheidungen

| Entscheidung | Bezug |
|---|---|
| Modulname „Gespräche“ jetzt umsetzen (Codex empfiehlt es) | #656, D0 |
| Neue Vorlese-Seite sofort vorlesen oder nur bereitstellen; Einträge im Bibliothek-„+“ | Konzept Vorlesen |
| KI-Dauerbanner durch Kennzeichnung je Antwort ersetzen; Notiz neben dem Ring oder eigener Bereich | Konzept Sprechen, P3, P6 |
| Alt-PRs: mergen, aktualisieren oder schließen | A5 |
| Umfang und Zeitpunkt des nächsten Minor | Abschnitt 4 |
| Exchange online oder on-prem, klassisches oder neues Outlook am Zielarbeitsplatz | #534 |
| Hotfix-Takt und Mac-Nachzug je Hotfix oder je Bündel | Abschnitt 5 |

### 7.3 Freigaben, Konten, Käufe

| Punkt | Bezug |
|---|---|
| Authenticode-Zertifikat oder Signaturdienst; ob `WINDOWS_SIGN_PROVIDER` gesetzt ist, ist aus dem Repo nicht prüfbar | #876 |
| Apple Developer Program für TestFlight und öffentliche Verteilung | `apps/apple/RELEASING.md` |
| Developer ID mit Team-ID für den Mac | #429 |
| Hub-Bereitstellung (wai-portal) für K2 und den Relay-Container | #1042 |
| Download-Freigabe für große Modelle | #1054 |
| DSFA und Personalvertretung vor Pilot mit Transkription oder Besprechungsraum | #534, #1034 |
| Alte Logdatei mit Klartext-Transkripten von Hand löschen | #6 |

---

## 8. Pflege

- Diese Datei wird fortgeschrieben, wenn ein Epic entsteht, ein Strang abgeschlossen ist oder ein Minor
  ansteht. Standangaben immer mit Datum und Beleg.
- Einzelpläne bleiben in den Issues und unter `koordination/<thema>/`; Bau-, Release- und EDR-Regeln in
  `AGENTS.md` und `apps/local-voice/AGENTS.md`.
