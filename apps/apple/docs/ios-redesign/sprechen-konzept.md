# Local Voice (iPhone) – Reiter „Sprechen“: Analyse und Neugestaltung

Stand: 01.12.2026, Code `apps/apple` (main), nur gelesen. Zeilenangaben beziehen sich auf diesen Stand.
Vorschau der Zielzustände: `sprechen-vorschau.html` (gleicher Ordner). Gesamtsicht der App: `app-analyse.md` (gleicher Ordner);
dieses Konzept ist damit abgestimmt (Einstellungen rechts oben, `VoicePalette.danger` statt `Color.red`, Überschriften mit Header-Trait).

Kürzel: **VA** = `Shared/VoiceApp.swift`, **VM** = `Shared/VoiceModel.swift`, **MP** = `iPhone/ModelPanel.swift`,
**CV** = `iPhone/Assistant/AssistantConversationView.swift`, **AC** = `iPhone/Assistant/AssistantController.swift`,
**AL** = `iPhone/Assistant/AssistantListener.swift`, **AE** = `iPhone/Assistant/AssistantEngine.swift`,
**SVP** = `Shared/SpeechVoicePicker.swift`, **ALL** = `VoiceCore/Sources/VoiceCore/Assistant/AssistantListenerLogic.swift`,
**AN** = `VoiceCore/Sources/VoiceCore/Assistant/AssistantNatural.swift`, **AS** = `VoiceCore/Sources/VoiceCore/Assistant/AssistantSession.swift`,
**UT** = `UITests/VoiceUITests.swift`.

---

## (a) Ist-Analyse

### a1. Was der Reiter wirklich kann

| Funktion | Was passiert | Weg dorthin | Beleg |
|---|---|---|---|
| **Gespräch mit dem Assistenten** (Hauptfunktion, Standard) | Vollbild, durchgehendes Zuhören, Antwort aus Büchern/Besprechungen/Notizen/Ablage, Unterbrechen per Stimme, Tastatur | Gelber Hauptknopf „Gespräch starten“ → `fullScreenCover` | VA:202-204, VA:423-430, VM:552-557 |
| **Sprachnotiz** („Diktat“: ≤ 30 s aufnehmen → Transkript → kurze lokale KI-Antwort, auch von der Watch) | Aufnahme im Reiter, Ergebnis im Verlauf | Nur wenn **„Freisprechen“ aus** ist: Hauptknopf heißt dann „Sprechen“ | VA:393-400, VA:410, VA:423-430 |
| **Aufnahme-Unterhaltung (alt)** | Sprachnotizen im Wechsel mit vorgelesener Antwort | Nur mit Testargument `--legacy-conversation` erreichbar; auf der Watch weiter aktiv | VM:552-557, VM:513-531 |
| **Verlauf der Sprachnotizen** | Suche, Liste, Detail mit Original, Transkript, Antwort, Löschen | Uhr-Symbol oben links **und** „Alle anzeigen“ **und** die 5 neuesten Einträge direkt im Reiter | VA:160-171, VA:178-184, VA:236-275 |
| **Gesprächs-Einstellungen** | Antwort vorlesen, Freisprechen, Stimme & Hörprobe, Mikrofonempfindlichkeit, Umgebungsgeräusche | Aufklapper „Gespräch“ im Reiter (zu Beginn zu) | VA:338-378, SVP:116-143 |
| **Modelle** | Apple-Systemmodell, Gemma, Cloud über PC, eigener Endpunkt; lokale Modelle laden | Im Gespräch: Modellchip, Auswahlblatt „Modell auswählen“, Hinweis-Knopf „Lokale Modelle öffnen“ (öffnet die ganzen Einstellungen über dem Gespräch) | CV:343-358, CV:461-510, CV:70 |
| **Assistenten (Profile)** | Vorlagen und eigene Assistenten mit Rolle, Begrüßung, Vorgaben | Chip in der Kopfzeile des Gesprächs → Blatt „Assistenten“ → Editor | CV:432-457, `AssistantProfilesView.swift` |
| **Kontext/Anhänge** | Inhalte, die im Gespräch Vorrang haben (Buch, Besprechung, Ordner …) | Büroklammer in der Kopfzeile; Chip-Zeile unter dem Kopf | CV:412-417, CV:363-396 |
| **Bereiche** | Welche Wissensquellen genutzt werden dürfen | Menü „Mehr“ (Schalter) **und** eigenes Blatt „Bereiche“ | CV:534-541, CV:160-181 |
| **Optionen** | Antwortstil, Sprechpause, Beim Antworten zuhören, Messwerte (Latenz) | Menü „Mehr“ → „Optionen …“ → Blatt | CV:184-259 |
| **Allgemeine Einstellungen** | Stimme, Konto, Mikrofon, Buch-Gespräch, Protokoll-Modell, lokale Modelle, Spracherkennung, Import | Regler-Symbol oben rechts → Blatt | VA:185-187, MP:18-86 |

**Wichtig:** Auf dem iPhone setzt die Migration „Freisprechen“ beim ersten Start auf **an** (ALL:318-328). Für fast alle Nutzer ist der
Reiter damit ein **Startbildschirm für ein Vollbild-Gespräch**; die Sprachnotiz ist nur über einen Schalter in einem zugeklappten Abschnitt
erreichbar, der die Bedeutung des Hauptknopfs umdreht.

### a2. Aufbau heute (Reiter, von oben nach unten)

1. Navigationsleiste „Local Voice“ (nicht „Sprechen“), links Verlauf, rechts Einstellungen (VA:175-188).
2. **Aufnahmekarte** mit Markenzeichen, „Dein Assistent“ + Untertitel, gelbem 44-pt-Knopf, Statuszeile („Bereit“), Watch-Zeile,
   Menü „Optionen“ (nur „Wiedergabe stoppen“/„Verarbeitung abbrechen“), ggf. „Erneut versuchen“ (VA:282-331).
3. **Karte „Gespräch“** (Aufklapper) mit Schaltern und langen Erklärtexten (VA:338-390).
4. Ggf. Karte „Wiederherstellung erforderlich“ (VA:444-461).
5. „ZULETZT GESPEICHERT“ + „Alle anzeigen“ + bis zu 5 Einträge, **jeder als eigene Karte** (VA:160-171, VA:168).

Gespräch (Vollbild, CV:61-114): Kopfzeile mit **fünf** Bedienelementen (Schließen, Büroklammer, Assistenten-Chip, Modellchip, Menü
„Mehr“, CV:403-426) → Chip-Zeile → dauerhaftes KI-Banner (CV:67, CV:294-303) → Verlauf mit Hinweis-Karten → Leiste unten mit
Zustandsblock (56-pt-Kreis + drei Textzeilen, CV:1106-1131) und vier 56-pt-Knöpfen „Stumm / Antwort anhalten / Tastatur / Beenden“
(CV:1182-1220).

### a3. UX-Probleme, priorisiert

#### Kritisch (Hauptaufgabe behindert)

**K1. Verstecktes Umschalten der Hauptfunktion.** Ein Schalter „Freisprechen“ (VA:365) in einem zugeklappten Abschnitt (VA:90, VA:358)
entscheidet, ob der Hauptknopf eine 30-s-Notiz aufnimmt oder ein Vollbild-Gespräch öffnet (VA:393-400, VA:423-430, VM:552-557).
Der Name beschreibt die Wirkung nicht; die Erklärung steht in Fließtext (VA:387-390). Folge: Diktat ist praktisch unauffindbar,
und wer Freisprechen ausschaltet, verliert ohne Hinweis den Assistenten.

**K2. Der Reiter ist ein Umweg, nicht die Funktion.** Die eigentliche Aufgabe (sprechen, zuhören) liegt eine Ebene tiefer im Vollbild
(VA:202-204). Der Reiter zeigt stattdessen Markenzeichen, Statusprosa, Watch-Zeile und Verlaufskarten. Jeder Weg ins Gespräch kostet
einen Tipp; jeder Tab-Wechsel im Gespräch ist unmöglich (Vollbild), und Teilen/„Öffnen in“ müssen das Gespräch zwangsweise schließen
(VA:208-230). Beim Schließen endet das Gespräch (CV:93), also bei jeder Rückkehr wieder Start inkl. Modellladen.

**K3. Mikrofon-Ring ist Nebensache.** Der Pegelkreis, der Hören sichtbar machen soll, ist 56 pt groß und steht links neben drei
Textzeilen in der Leiste (CV:23, CV:1106-1131); pegelabhängig nur in „hört zu/du sprichst“ und nur um 28 % (CV:1334-1337).
Die größte Fläche unten belegen vier gleich gewichtete Knöpfe (CV:1182-1220).

**K4. Kein Hinweis „nicht gehört“.** Erkennt der Listener Sprachaktivität, aber keinen Text, passiert sichtbar nichts (AL:246-254
liefert `onSpeechStarted`/`onSilence`, die Ansicht zeigt dafür keinen Zustand). Es gibt nur den Rückstand-Hinweis der Erkennung
(AC:26-31, AC:1912). Gleichzeitig spricht der Kern bei unverwertbarer Modellausgabe die feste Floskel „Das habe ich nicht verstanden.
Sag es bitte noch einmal.“ (AN:43, AS:2407) – gegen die Leitlinie „keine festen Floskeln“ (Überbrückung und Füllsätze sind auf dem
iPhone dagegen korrekt aus, AE:212-215).

#### Wichtig (Hierarchie, Doppelungen, Überladung)

**W1. Kopfzeile des Gesprächs überladen.** Fünf Ziele in einer Zeile (CV:403-426), dazu Sonderlogik für Schriftgrößen (CV:57-59,
CV:488-498). Assistent, Modell, Anhänge, Bereiche sind seltene Entscheidungen, stehen aber gleichrangig neben „Schließen“.

**W2. Doppelte Wege und Bedienelemente.**
- Modellwahl zweimal gebaut: Menü (CV:461-510) und Auswahlblatt (CV:343-358).
- Bereiche zweimal: Menü-Schalter (CV:536-541) und Blatt (CV:160-181).
- Gespräch beenden zweimal: „X“ (CV:405-411) und „Beenden“ (CV:1214-1218, CV:1171-1176).
- Verlauf dreimal: Symbol (VA:178-184), „Alle anzeigen“ (VA:164), Liste im Reiter (VA:167-170).
- Stimme & Hörprobe und Mikrofon doppelt: Reiter (VA:366-369) und Einstellungen (MP:28-33).
- „Lokale Modelle öffnen“ öffnet das gesamte Einstellungsblatt über dem Gespräch (CV:70).

**W3. Dreifacher Zustandstext.** Dauerbanner „Antworten sind KI-erzeugt …“ (CV:294-303), Zustandsblock mit „Lokal · Quellen: …“ und
immer „Antwortet aus deinen Inhalten“ (CV:1085-1095, CV:1113-1118), dazu Einleitung mit fast gleichem Satz (CV:724-725). Der Satz in
CV:1094 hat keinen Informationswert (er gilt immer, wenn ein Modell da ist).

**W4. Kärtchen in Kärtchen.** Reiter: Aufnahmekarte, Gesprächskarte, je Eintrag eine Karte (VA:282-313, VA:158, VA:168, VA:334,
`voiceCard` VA:610-614). Gespräch: Antwort als Karte (CV:804-817) mit Zitatbalken darin (CV:851-868), Hinweise als Karten
(CV:654-676, CV:643-652, CV:306-321), Vorschläge als umrandete Karten (CV:743-760), Steuerknöpfe als Karten (CV:1248).

**W5. Zwei Denk-Anzeigen.** Spinner in einer Blase (CV:967-974) und die graue Punktzeile (CV:982-1013). Die Leitlinie verlangt
nur die graue, animierte Anzeige.

**W6. Diagnose im Nutzermenü.** „Messwerte“ mit Latenzzeilen und „Zurücksetzen“ stehen in den Optionen (CV:226-243).

**W7. Farbsystem bricht.** Gespräch nutzt Blau `#0066CC` für Nutzerblasen und Ring (CV:9); Reiter nutzt Signalgelb (VA:663-670);
Aufnahmezustand `Color.red` statt `VoicePalette.danger` (VA:667). Drei Akzentfarben in einer Aufgabe.

**W8. Leerzustand ohne Modell missverständlich.** Text verweist auf „die Karte oben“ (CV:729); Vorschläge führen ohne Modell in die
Modellwahl (CV:745). Kein Weg zur Sprachnotiz, obwohl die ohne Assistentenmodell funktioniert.

#### Klein

**k1.** Navigationstitel „Local Voice“ statt Reitername (VA:175).
**k2.** Watch-Zeile auch ohne gekoppelte Watch („Watch-Übergabe bei nächster Verbindung“), nur `isReachable` geprüft (VA:303,
`Shared/VoiceTransport.swift`:51).
**k3.** Menü „Optionen“ im Reiter bietet „Wiedergabe stoppen“ immer an, auch wenn nichts läuft (VA:322-331).
**k4.** Erklärtexte als Dauerprosa (VA:380-381, VA:388-389, SVP:140).
**k5.** „ZULETZT GESPEICHERT“ als Großbuchstaben-Text ohne Header-Trait (VA:162).
**k6.** Sieben Blätter am Gespräch (CV:26-38): jede Nebenentscheidung ist ein Modal.

#### Barrierefreiheit (gut / Lücken)

Gut: 44-pt-Ziele fast überall (VA:180, VA:353-355, CV:406, CV:1245), Magic Tap (CV:97, CV:124-126), Escape (CV:98), Zustände als Text
(CV:1069-1083), Bewegung reduzieren (CV:1328, CV:1262-1276), AX-Layouts (CV:51-55, CV:1107, CV:1183).
Lücken: (1) Angesagt werden nur Start, Stumm und Modellwechsel (AC:800, AC:1805, AC:1236); „hört zu → denkt → spricht“ erfährt
VoiceOver nur über den Wert des Zustandsblocks. (2) Bei AX5 rutschen Assistenten-/Modellchip, Banner und Zustandsblock in den
scrollenden Verlauf (CV:580-586) – der Zustand ist dann oft außer Sicht. (3) Vier gleichrangige Knöpfe im 2×2-Raster bei AX
(CV:1183) – keine erkennbare Hauptaktion. (4) Kein `isHeader` auf „ZULETZT GESPEICHERT“ (VA:162).

---

## (b) Zielbild

### b1. Leitidee

**Der Reiter „Sprechen“ ist das Gespräch.** Kein Startbildschirm, kein Vollbild-Umweg. Die Fläche gehört dem Verlauf (was gesagt
wurde) und **einem großen Mikrofon-Ring** unten (was gerade passiert). Alles Seltene wandert in ein Menü oder in die Einstellungen.
Die Sprachnotiz bleibt als eigene, sichtbare Handlung neben dem Ring, statt sich hinter einem Schalter zu verstecken.

### b2. Informationsarchitektur

```
Reiter „Sprechen“
├─ Navigationsleiste (Liquid Glass)
│  ├─ links:  Notizen (Liste der Sprachnotizen, früher „Verlauf“)          → Unterseite
│  ├─ Mitte:  Assistent als Titel-Menü „Alles ⌄“ (Wechsel, „Assistenten verwalten …“)
│  └─ rechts: Menü „Mehr“ (⋯)
│        Neues Gespräch
│        Inhalt anhängen …
│        Bereiche ▸ (Schalter)
│        Modell ▸ (Apple-Systemmodell · lokal ✓, Gemma, Cloud über PC, Eigener Endpunkt …)
│        ─────────
│        Gesprächseinstellungen …   (Antwortstil, Sprechpause, Beim Antworten zuhören)
│        Einstellungen …            (allgemeines Blatt, wie in allen Reitern)
├─ Chip-Zeile „Angehängt“ (nur wenn etwas angehängt ist; horizontal, entfernbar)
├─ Verlauf (scrollt; Nutzer rechts in ruhiger Blase, Antwort links als reiner Text)
└─ Sprechfläche (unten, über der Tab-Leiste)
   ├─ Zustandszeile: „Ich höre zu · Lokal“ / „Cloud · PC Büro“ (Cloud immer sichtbar)
   ├─ [Links 52 pt]   [Ring 96 pt]   [Rechts 52 pt]   mit Beschriftung darunter
   └─ vorübergehender Hinweis über der Zustandszeile (nicht gehört, Erkennung hinkt)

Einstellungen (Blatt, MP) – neuer Abschnitt „Sprechen“
   Stimme & Hörprobe · Mikrofonempfindlichkeit · Umgebungsgeräusche · Antwortstil · Sprechpause ·
   Beim Antworten zuhören · Notiz-Antworten vorlesen · Assistenten · Eigener Endpunkt · Lokale Modelle
   Diagnose (ganz unten): Messwerte des Gesprächs
```

**Was wohin wandert**

| Heute | Ziel |
|---|---|
| Aufnahmekarte mit Markenzeichen, Titel, Status, Watch-Zeile (VA:282-313) | entfällt; Status in der Zustandszeile, Watch nur in den Notizen (wenn gekoppelt) |
| Schalter „Freisprechen“ (VA:365) | **entfällt als Moduswechsel**; Gespräch = Ring, Notiz = eigener Knopf |
| „Antwort vorlesen“ (VA:364) | Einstellungen › Sprechen („Notiz-Antworten vorlesen“) |
| Stimme, Mikrofon (VA:366-369) | nur noch Einstellungen › Sprechen (Doppelung weg) |
| „ZULETZT GESPEICHERT“ + 5 Karten + „Alle anzeigen“ (VA:160-171) | Unterseite „Notizen“ (Symbol links oben); im Reiter nur Bestätigung nach neuer Notiz |
| Kopfzeile Gespräch: X, Büroklammer, Assistenten-Chip, Modellchip, ⋯ (CV:403-426) | Titel-Menü (Assistent) + ⋯ (Rest); Schließen entfällt (kein Vollbild) |
| Auswahlblatt „Modell auswählen“ (CV:343-358) | nur noch Menü „Modell ▸“ und Knopf im Zustand „Kein Modell“ (eine Implementierung) |
| Blatt „Bereiche“ (CV:160-181) | nur Menü „Bereiche ▸“; Hinweis „Bereiche öffnen“ öffnet das Menü bzw. Einstellungen |
| Optionen-Blatt (CV:184-259) | „Gesprächseinstellungen …“ (ohne Messwerte) |
| Messwerte (CV:226-243) | Einstellungen › Diagnose |
| KI-Dauerbanner (CV:294-303) | einmal im Leerzustand + Kennzeichnung je Antwort („Frei formuliert“, existiert schon CV:881-892) |
| Zustandsblock mit 3 Zeilen (CV:1106-1131) | eine Zustandszeile über dem Ring |
| Vier Steuerknöpfe (CV:1182-1220) | Ring + zwei Seitenknöpfe, Belegung je Zustand |
| Blaue Akzentfarbe (CV:9) | Palette wie Desktop: Tinte/Signalgelb, Nutzerblase neutral |

### b3. Sprechfläche: Belegung je Zustand

| Zustand | Links | Ring (Hauptaktion) | Rechts | Zustandszeile |
|---|---|---|---|---|
| Bereit (kein Gespräch) | **Notiz** (Sprachnotiz ≤ 30 s) | **Sprechen** (startet Zuhören) | Tastatur | „Tippe zum Sprechen · Lokal“ |
| Hört zu | Tastatur | **Stumm** (Ring pulsiert mit Pegel) | Beenden | „Ich höre zu · Lokal“ |
| Du sprichst | Tastatur | Stumm (Pegel groß) | Beenden | „Du sprichst“ |
| Denkt nach | Tastatur | **Anhalten** (Ring grau, ruhig) | Beenden | „Denkt nach“ |
| Antwortet | Tastatur | **Anhalten** (langsames Atmen) | Beenden | „Sprich, um zu unterbrechen“ (nur mit Barge-in) |
| Stumm | Tastatur | **Zuhören** (Ring rot umrandet, Symbol durchgestrichen) | Beenden | „Stumm – ich höre nicht zu“ |
| Notiz-Aufnahme | – | **Sichern** (Ring rot `danger`, Zeit 0:12 / 0:30) | Verwerfen | „Notiz wird aufgenommen“ |
| Kein Modell | Notiz | ersetzt durch breiten Knopf **Modell auswählen** | – | „Kein Modell bereit“ |

Regeln: Der Ring tut **immer das Naheliegende** des Zustands; seine Beschriftung steht sichtbar darunter und ist zugleich das
VoiceOver-Label. Magic Tap = Ring. Der Ring ist 96 pt (`@ScaledMetric`, gedeckelt bei 120 pt), der Halo skaliert **0,7–1,35**
mit dem Pegel (`AssistantLevelMeter`, AC:139-147, unverändert). Bei „Bewegung reduzieren“: kein Skalieren, Pegel als Strichstärke
des Rings in drei Stufen.

### b4. Bildschirme je Zustand (siehe HTML-Vorschau)

1. **Leer / bereit.** Mitte: „Sprich einfach los“ (Title 3), ein Satz woraus geantwortet wird, drei Vorschläge als **Listenzeilen
   mit Trennlinie, ohne Karten**, darunter Fußnote „Antworten sind KI-erzeugt und können Fehler enthalten.“ Unten Sprechfläche
   (Notiz · Sprechen · Tastatur). Mikrofon ist **aus**, bis getippt wird (Datenschutz: Reiterwechsel öffnet kein Mikrofon).
2. **Hört zu.** Verlauf bleibt sichtbar; erkannter Text erscheint als umrandete Blase rechts, vorläufiger Teil grau (vorhanden,
   CV:1034-1054). Ring pulsiert proportional zur Lautstärke.
3. **Denkt nach.** Unter der Frage nur die graue Zeile „Denkt nach •••“ (animierte Punkte, CV:1262-1286), antippbar für den
   Denkprozess. Kein Spinner, keine Floskel.
4. **Antwortet.** Antwort als ruhiger Text ohne Blase, darunter eine Zeile Kennzeichnung + Quellen („Frei formuliert · Quellen:
   Projektrunde 28.11. · Notiz ‚Rollout‘“) – **nur angezeigt, nie angesagt** (vorhanden: CV:895-907). Zitate behalten Balken + Quellzeile.
5. **Nicht gehört.** Sprachaktivität ohne erkannten Text → über der Zustandszeile für ca. 4 s ein grauer Hinweis mit Ohr-Symbol
   „Nicht verstanden – sprich bitte noch einmal“, dazu VoiceOver-Ansage. Nichts wird gesprochen. Ring hört weiter zu.
6. **Fehler / kein Modell.** Mitte: „Zuerst ein Modell wählen“ + Ursache in einer Zeile (aus `noModelNotice`, AC:804-814);
   unten breiter Knopf „Modell auswählen“ (Menü mit allen Wegen, inkl. „Lokale Modelle laden …“), links „Notiz“ bleibt nutzbar.
   Andere Fehler (Senden fehlgeschlagen, Zustimmung abgelehnt): **eine Zeile im Verlauf** mit Symbol und randlosem Knopf
   („Erneut senden“), keine Karte. Mikrofon verweigert: Zeile mit „In Einstellungen erlauben“.
7. **Menü „Mehr“ geöffnet.** Zeigt, wohin Modelle, Bereiche, Anhänge, Optionen gewandert sind.
8. **Notiz-Aufnahme.** Ring rot mit Zeit; nach „Sichern“ kurze Bestätigung „Notiz gespeichert · Transkript folgt“ mit Link
   „Notizen“. Die Notiz landet wie heute im Verlauf/Watch-Abgleich (Datenpfad unverändert).
9. **AX5 (größte Schrift).** Navigationsleiste: Titel-Menü weicht in die erste Verlaufszeile; Sprechfläche: Seitenknöpfe nur Symbol
   mit Large Content Viewer (`.accessibilityShowsLargeContentViewer`), Zustandszeile darf zweizeilig umbrechen, bleibt aber **fest
   über dem Ring** (nicht im Scrollbereich). Verlauf behält mindestens die halbe Höhe.

### b5. Lebenszyklus (neu, weil kein Vollbild mehr)

- Reiter öffnen: Sitzung/Modell **vorbereiten**, Mikrofon **nicht** öffnen.
- Ring „Sprechen“: Zuhören beginnt; Ansage „Ich höre zu“.
- Reiterwechsel, App im Hintergrund: Zuhören und Sprechen enden (wie heute `talk.end()` CV:93 / `sceneInactive` AC:960);
  Verlauf bleibt stehen. Zurück im Reiter: Zustand „Bereit“, ein Tipp setzt fort.
- Wiedergabe im Hintergrund (Hörbuch): pausiert beim Zuhören wie heute für Notizen (VM:516-518).
- Teilen/„Öffnen in“ müssen kein Vollbild mehr schließen (VA:208-230 vereinfacht sich).
- iOS 26: Tab-Leiste darf beim Scrollen im Verlauf einklappen (`tabBarMinimizeBehavior(.onScrollDown)`), damit der Verlauf Platz hat;
  die Sprechfläche liegt per `safeAreaInset(edge: .bottom)` darüber.

### b6. Gestaltung

- Farben ausschließlich aus `VoicePalette`: Ring hell = Tinte mit gelbem Symbol, dunkel = Gelb mit Tinte (wie `VoiceMediaButtonStyle`
  VA:672-681); Halo im Akzent 18 %. Nutzerblase: neutrale Fläche (`text` 8 %), keine Signalfarbe. Fehler/Aufnahme: `danger`.
- Keine Karten im Verlauf. Trennung durch Abstand und Ausrichtung. Radius-Token: Blase 18, Ring rund, Knöpfe rund.
- Glas (Liquid Glass) nur für Navigationsleiste, Menü, Tab-Leiste und Sprechfläche, nie für Inhalte.
- Texte: kurz, Du-Form, echte Umlaute, keine „WAI“. Erklärungen in Fußnoten der Einstellungen, nicht im Reiter.

---

## (c) Umsetzungspakete (je ein PR)

Reihenfolge so gewählt, dass jeder Schritt allein auslieferbar ist und das Vollbild erst am Ende verschwindet.
Alle Pakete: nur `apps/apple` (iPhone/Shared), keine Migration, keine neue Abhängigkeit → **hotfix-fähig** nach AGENTS.md Regel 7.
Akzeptanz jeweils zusätzlich: `xcodebuild test -scheme VoicePhoneUITests` grün (angepasste Tests), Hell/Dunkel und AX5 per Screenshot belegt.

### P1 – Kopfzeile des Gesprächs entschlacken
- **Dateien:** CV (header, assistantChip, modelMenu, optionsMenu, modelChoiceButtons, areasSheet), UT.
- **Inhalt:** Assistent als Titel-Menü; Büroklammer, Modell, Bereiche, Optionen ins Menü „Mehr“; Auswahlblatt `modelChoiceButtons`
  und Blatt `areasSheet` durch die Menüs ersetzen (eine Implementierung); X bleibt vorerst (Vollbild).
- **Akzeptanz:** Kopfzeile hat ≤ 3 Ziele; Modell und Bereiche je **ein** Weg; `assistantModel`, `assistantMenu`, `assistantProfileChip`
  als Bezeichner erhalten (UT nutzt sie 4/4/3×); Cloud-Modell bleibt in der Zustandszeile sichtbar.
- **Risiken:** Menüs schneiden lange Schalterbeschriftungen ab (Grund für das Blatt, CV:542) → Bereiche als `Picker`/`Toggle` im
  Untermenü mit kurzen Titeln testen; sonst Bereiche in „Gesprächseinstellungen“.

### P2 – Sprechfläche mit großem Ring
- **Dateien:** CV (bottom, stateBlock, controls, noModelControls, AssistantPulse, AssistantControl), UT.
- **Inhalt:** Ring 96 pt als Hauptaktion je Zustand (Tabelle b3), zwei Seitenknöpfe, eine Zustandszeile; Halo-Skala 0,7–1,35 mit
  Pegel; `contextLine` und `sourcesLine` entfallen (Cloud-Hinweis bleibt); „Beenden“ ersetzt im Vollbild vorerst das X nicht.
  Zustandswechsel per `AccessibilityNotification.Announcement` ansagen.
- **Akzeptanz:** Im Zustand „hört zu“ ändert sich die Ringgröße messbar mit dem Pegel (Snapshot-Test mit Pegel 0 und 1);
  „Bewegung reduzieren“ → keine Skalierung; Magic Tap löst die Ringaktion aus; AX5: Ring + Seitenknöpfe in einer Zeile, nichts
  abgeschnitten; Ziele ≥ 44 pt.
- **Risiken:** Mehrfachbelegung des Rings kann überraschen → sichtbare Beschriftung + Ansage; UT `assistantMute`/`assistantStop`
  bleiben als Bezeichner des Rings je Zustand.

### P3 – Ruhiger Verlauf
- **Dateien:** CV (assistantBubble, userBubble, suggestion, intro, noticeView, holdBand, preparing, currentExchange, aiNoticeView), UT.
- **Inhalt:** Antwort ohne Kartenfläche; Nutzerblase neutral; Vorschläge als Listenzeilen; Hinweise als Zeile mit Symbol und
  randlosem Knopf; Spinner (CV:967-974) entfernen, nur graue Denk-Anzeige; KI-Banner nur im Leerzustand; Blau `#0066CC` raus.
- **Akzeptanz:** keine `RoundedRectangle`-Fläche um Antworttext; genau **eine** Denk-Anzeige; Quellen sichtbar, `assistantSources`
  vorhanden; Kontrast Nutzerblase ≥ 4,5:1 hell und dunkel.
- **Risiken:** EU-KI-VO-Transparenz: Wegfall des Dauerbanners braucht Patricks Zustimmung (Kennzeichnung je Antwort bleibt).

### P4 – Hinweis „nicht gehört“
- **Dateien:** AC (neuer `@Published` Hinweis, Auswertung von `onSpeechStarted`/`onSilence` des Listeners), AL (nur lesen/Signal
  weiterreichen), CV (Anzeige über der Zustandszeile), Tests in `tests/` bzw. UT mit Debug-Argument.
- **Inhalt:** Sprachaktivität erkannt, Stille erreicht, kein stabiler Text → Hinweis 4 s + Ansage; kein gesprochener Satz.
- **Akzeptanz:** Debug-Argument `--assistant-demo-not-heard` zeigt den Hinweis; nach 4 s weg; bei erkanntem Text nie sichtbar;
  Rückstand-Hinweis (AC:1912) und „nicht gehört“ nie gleichzeitig.
- **Risiken:** Fehlalarme bei Husten/Geräusch → Mindestdauer der Aktivität (z. B. ≥ 400 ms) und Empfindlichkeit aus
  `MicrophoneSensitivity` berücksichtigen; Schwellwert per Messung auf Gerät festlegen, nicht schätzen.

### P5 – Einstellungen „Sprechen“ bündeln
- **Dateien:** MP, SVP (unverändert wiederverwendet), CV (optionsSheet → „Gesprächseinstellungen“ ohne Messwerte), VA
  (conversationOptions entfernen erst in P6), UT.
- **Inhalt:** Abschnitt „Sprechen“ im Einstellungsblatt mit allen Gesprächs-/Notiz-Optionen; Messwerte unter „Diagnose“;
  „Lokale Modelle“ als Unterseite verlinkbar (für den Zustand „Kein Modell“).
- **Akzeptanz:** jede Option genau **ein** Ort; `autoPlayReplies`, `voiceSettings`, `microphoneSensitivity` weiter auffindbar.
- **Risiken:** Abstimmung mit dem Paket „Einstellungen gruppieren“ aus `app-analyse.md` (H4), damit MP nicht zweimal umgebaut wird.

### P6 – Reiter „Sprechen“ = Gespräch (der große Schritt)
- **Dateien:** VA (Tab 0, captureCard, conversationControls, recordButton, recordTapped, fullScreenCover, onOpenURL-Zweig),
  VM (`assistantMode` iPhone immer an; Notiz unabhängig von `handsFreeEnabled`), CV (ohne `dismiss`/X, Start ohne Mikrofon),
  AC (Trennung „vorbereiten“ / „zuhören“ in `start()`), UT.
- **Inhalt:** `AssistantConversationView` direkt als Inhalt des Reiters; Notiz-Knopf in der Sprechfläche (Bezeichner `record`
  bleibt, UT nutzt ihn 15×); Notizen-Unterseite statt Verlaufsliste im Reiter (`historyButton` bleibt); Lebenszyklus nach b5.
- **Akzeptanz:** Reiter öffnen startet **kein** Mikrofon (Mikrofon-Indikator aus); ein Tipp auf den Ring startet Zuhören;
  Reiterwechsel beendet Zuhören; Notiz aufnehmen ohne Umweg möglich und erscheint in „Notizen“; Teilen/„Öffnen in“ funktioniert
  ohne Vollbild-Schließen; Watch-Notizen unverändert sichtbar.
- **Risiken:** Größter UI-Test-Umbau (`handsFreeEnabled` 6×, „Gespräch“-Aufklapper UT:181/217); `AssistantController.start()`
  verbindet heute Sitzung und Listener – Aufteilung sauber testen (`start` AC:715ff, Generationen AC:824ff); Tab-Leiste + Sprechfläche + Tastatur
  teilen sich die Höhe (iPhone SE prüfen); Watch-Code im selben `VoiceHome` (VA:105-150) darf nicht mitwandern.

### P7 – Barrierefreiheits-Abnahme
- **Dateien:** UT (AX5-Läufe), ggf. kleine Korrekturen in CV/VA.
- **Inhalt:** VoiceOver-Durchgang aller Zustände (Rotor „Überschriften“, Reihenfolge Verlauf → Zustand → Ring), AX5-Screenshots,
  „Bewegung reduzieren“, „Kontrast erhöhen“, Sprachsteuerung (sichtbare Namen = Labels).
- **Akzeptanz:** Belege unter `apps/apple/docs/belege/` für alle Zustände aus b4 in Hell/Dunkel/AX5.

### Was unverändert bleibt (VoiceCore und Daten)
- `VoiceCore` komplett: `AssistantSession`, `AssistantNatural` (inkl. Floskel AN:43 – siehe offene Punkte), `AssistantGrounding`,
  Profile/Kontexte (`AssistantProfile*`, `AssistantConversationContexts`), `AssistantHistoryStore`, `AssistantHandsFreeMigration`
  (ALL:313-328; der Merker bleibt, er steuert nur noch die Watch/Altmodus), Stores, `JobProcessor`.
- Datenpfade, Speicherformate, Sync, Watch-App, Share-Extension.
- `AssistantListener`-Erkennung und Pegel (nur ein zusätzliches Signal in P4, keine Logikänderung).

### Offene Punkte für Patrick
1. **Feste Floskel im Kern** „Das habe ich nicht verstanden …“ (AN:43, AS:2407): als Hinweis statt Sprache wäre eine VoiceCore-Änderung
   → eigenes Paket, nicht Teil dieses Umbaus.
2. **KI-Dauerbanner** durch Kennzeichnung je Antwort + Leerzustand ersetzen (P3) – Freigabe nötig.
3. **Notiz neben dem Ring** (Empfehlung) oder Notizen als eigener Bereich „Notizen | Besprechungen“ im künftigen Reiter (Variante aus
   `app-analyse.md` §3). Das Konzept funktioniert mit beiden; P6 hängt davon ab.
