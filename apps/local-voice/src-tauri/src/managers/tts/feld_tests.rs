//! Gegenläufe zu lva#1256, Teil A: Start/Abbruch, Wiederaufnahme, Fassungen.

use super::*;

const SEITE: &str = "page_1700000000000";
const TEXT: &str = "Guten Tag.";

struct Feld {
    tmp: tempfile::TempDir,
    kern: FeldKern,
}

impl Feld {
    fn neu() -> Self {
        Self {
            tmp: tempfile::tempdir().unwrap(),
            kern: FeldKern::neu(),
        }
    }

    fn dir(&self) -> &Path {
        self.tmp.path()
    }

    fn basis(&self, lang: &str) -> KorrekturBasis {
        self.kern
            .basis(self.dir(), &ziel(TEXT, lang), &platte(TEXT))
            .unwrap()
    }

    fn ablegen(&self, wert: &str, basis: &KorrekturBasis) -> Abgelegt {
        self.ablegen_als(wert, basis, &[])
    }

    fn ablegen_als(&self, wert: &str, basis: &KorrekturBasis, vorher: &[String]) -> Abgelegt {
        self.kern
            .ablegen(
                self.dir(),
                &ziel(TEXT, "English"),
                &platte(TEXT),
                wert,
                Some(basis),
                vorher,
            )
            .unwrap()
    }

    fn korrektur(&self, lang: &str) -> Option<String> {
        self.kern.korrektur(self.dir(), &ziel(TEXT, lang)).unwrap()
    }

    fn absicht(&self, ticket: &str, erwartet: u32, sitzung: u32) -> Result<u32, String> {
        self.kern.absicht(
            self.dir(),
            &ziel(TEXT, "English"),
            ticket,
            erwartet,
            sitzung,
        )
    }

    fn starte(&self, ticket: &str) -> Result<(), String> {
        self.kern
            .starte(self.dir(), &ziel(TEXT, "English"), ticket, ticket)
    }

    fn widerrufe(&self, ticket: &str) {
        self.kern
            .widerrufe(self.dir(), &ziel(TEXT, "English"), ticket)
            .unwrap();
    }

    fn auskunft(&self, ticket: &str, erwartet: Option<u32>) -> Auskunft {
        self.kern
            .auskunft(self.dir(), &ziel(TEXT, "English"), ticket, erwartet)
    }

    /// Ein vollständiger Start samt Ende.
    fn lauf(&self, ticket: &str, sitzung: u32) {
        let stand = self.basis("English").stand;
        self.absicht(ticket, stand, sitzung).unwrap();
        self.starte(ticket).unwrap();
        self.kern
            .beende(self.dir(), &ziel(TEXT, "English"), ticket, None)
            .unwrap();
    }
}

fn ziel<'a>(text: &'a str, lang: &'a str) -> Ziel<'a> {
    Ziel {
        seite: Some(SEITE),
        text,
        lang,
    }
}

fn platte(text: &str) -> Platte {
    Platte::Original(text.to_string())
}

fn grund(a: &Abgelegt) -> Option<KonfliktGrund> {
    a.konflikt.as_ref().map(|k| k.grund)
}

fn abgebrochen() -> Auskunft {
    Auskunft::Beendet {
        auftrag: None,
        fehler: Some(CANCELLED.to_string()),
    }
}

#[test]
fn verspaeteter_start_nach_abbruch_bleibt_gesperrt_auch_nach_1100_starts() {
    let f = Feld::neu();
    let ansicht = f.kern.ansicht_geladen();
    let stand = f.basis("English").stand;
    // Abbruch kommt vor Absicht und Start an.
    f.widerrufe("alt");
    assert_eq!(f.absicht("alt", stand, ansicht), Err(CANCELLED.to_string()));
    assert_eq!(f.starte("alt"), Err(CANCELLED.to_string()));
    for i in 0..1100 {
        f.lauf(&format!("k{i}"), ansicht);
    }
    // Der Eintrag ist längst verdrängt, der alte Stand bleibt trotzdem ungültig.
    assert_eq!(
        f.absicht("alt", stand, ansicht),
        Err(STAND_VERALTET.to_string())
    );
    assert_eq!(f.starte("alt"), Err(OHNE_ABSICHT.to_string()));
    assert_eq!(f.auskunft("alt", Some(stand)), abgebrochen());
    assert_eq!(f.auskunft("k0", Some(stand)), abgebrochen());
    // Ohne Grundlage bleibt Unbekanntes unbekannt.
    assert_eq!(f.auskunft("nie", None), Auskunft::Unbekannt);
    let jetzt = f.basis("English").stand;
    assert_eq!(f.auskunft("nie", Some(jetzt)), Auskunft::Unbekannt);
}

#[test]
fn abbruch_zwischen_absicht_und_start_entscheidet_unter_derselben_sperre() {
    let f = Feld::neu();
    let ansicht = f.kern.ansicht_geladen();
    let stand = f.basis("English").stand;
    f.absicht("t", stand, ansicht).unwrap();
    assert_eq!(f.auskunft("t", Some(stand)), Auskunft::Beantragt);
    f.widerrufe("t");
    assert_eq!(f.starte("t"), Err(CANCELLED.to_string()));
    assert_eq!(f.auskunft("t", Some(stand)), abgebrochen());
}

#[test]
fn neuladen_entwertet_offene_absichten_laufende_bleiben() {
    let f = Feld::neu();
    let ansicht = f.kern.ansicht_geladen();
    let stand = f.basis("English").stand;
    f.absicht("offen", stand, ansicht).unwrap();
    let stand = f.basis("English").stand;
    f.absicht("laeuft", stand, ansicht).unwrap();
    f.starte("laeuft").unwrap();
    // Neu geladen, bevor „offen“ ankam.
    let neu = f.kern.ansicht_geladen();
    assert_eq!(f.starte("offen"), Err(CANCELLED.to_string()));
    let stand = f.basis("English").stand;
    assert_eq!(
        f.absicht("spaet", stand, ansicht),
        Err(SITZUNG_VERALTET.to_string())
    );
    assert_eq!(
        f.auskunft("laeuft", None),
        Auskunft::Laeuft {
            auftrag: "laeuft".to_string()
        }
    );
    assert_eq!(f.absicht("neu", stand, neu), Ok(stand + 1));
}

#[test]
fn nach_prozessende_laeuft_nichts_mehr_und_nichts_beginnt() {
    let f = Feld::neu();
    let ansicht = f.kern.ansicht_geladen();
    let stand = f.basis("English").stand;
    f.absicht("a", stand, ansicht).unwrap();
    f.starte("a").unwrap();
    // Neuer Programmlauf auf derselben Ablage.
    let neu = Feld {
        tmp: f.tmp,
        kern: FeldKern::neu(),
    };
    assert_eq!(
        neu.auskunft("a", None),
        Auskunft::Beendet {
            auftrag: Some("a".to_string()),
            fehler: Some(CANCELLED.to_string())
        }
    );
    assert_eq!(neu.starte("a"), Err(CANCELLED.to_string()));
}

#[test]
fn ende_erhoeht_den_stand_und_nennt_den_fehler() {
    let f = Feld::neu();
    let ansicht = f.kern.ansicht_geladen();
    let stand = f.basis("English").stand;
    f.absicht("a", stand, ansicht).unwrap();
    f.starte("a").unwrap();
    let vorher = f.basis("English").stand;
    // Absturz des Übersetzungsmodells: Fehler, nicht „läuft“.
    f.kern
        .beende(f.dir(), &ziel(TEXT, "English"), "a", Some("Modell beendet"))
        .unwrap();
    assert_eq!(f.basis("English").stand, vorher + 1);
    assert_eq!(
        f.auskunft("a", None),
        Auskunft::Beendet {
            auftrag: Some("a".to_string()),
            fehler: Some("Modell beendet".to_string())
        }
    );
}

#[test]
fn absicht_ohne_dauerhafte_ablage_startet_nichts() {
    let f = Feld::neu();
    let ansicht = f.kern.ansicht_geladen();
    // Datenträger nicht schreibbar: an der Stelle des Ordners liegt eine Datei.
    std::fs::write(f.dir().join("felder"), b"voll").unwrap();
    assert!(f.absicht("a", 0, ansicht).is_err());
    assert!(f.starte("a").is_err());
}

#[test]
fn veraltete_vormerkung_ueberschreibt_keine_neuere_korrektur() {
    let f = Feld::neu();
    let alt = f.basis("English");
    let neu = f.ablegen("Neuere Fassung", &alt).basis.unwrap();
    assert_eq!(neu.stand, alt.stand + 1);
    let ergebnis = f.ablegen("Alte Vormerkung", &alt);
    assert_eq!(grund(&ergebnis), Some(KonfliktGrund::Neuer));
    assert_eq!(
        ergebnis.konflikt.unwrap().gespeichert.as_deref(),
        Some("Neuere Fassung")
    );
    assert_eq!(f.korrektur("English").as_deref(), Some("Neuere Fassung"));
}

#[test]
fn verlorene_antwort_und_eigene_vorgaenger_sind_kein_konflikt() {
    let f = Feld::neu();
    let alt = f.basis("English");
    assert!(f.ablegen("eins", &alt).konflikt.is_none());
    // Antwort verloren: derselbe Text noch einmal auf dem alten Stand.
    assert!(f.ablegen("eins", &alt).konflikt.is_none());
    // Danach weitergetippt: der Vorgänger ist der eigene Text.
    assert!(f
        .ablegen_als("zwei", &alt, &["eins".to_string()])
        .konflikt
        .is_none());
    assert_eq!(f.korrektur("English").as_deref(), Some("zwei"));
}

#[test]
fn ein_auftragsende_macht_die_grundlage_nicht_ungueltig() {
    let f = Feld::neu();
    let ansicht = f.kern.ansicht_geladen();
    let alt = f.basis("English");
    f.lauf("a", ansicht);
    assert!(f.ablegen("eins", &alt).konflikt.is_none());
}

#[test]
fn sprachen_sind_unabhaengig() {
    let f = Feld::neu();
    let en = f.basis("English");
    let fr = f.basis("French");
    assert!(f.ablegen("Hello.", &en).konflikt.is_none());
    assert_eq!(f.basis("French"), fr);
    assert_eq!(f.korrektur("French"), None);
    // Der Stand eines anderen Felds gilt nicht.
    assert_eq!(
        grund(&f.ablegen("Salut.", &fr)),
        Some(KonfliktGrund::OriginalGeaendert)
    );
}

#[test]
fn originalwechsel_und_rueckwechsel_entwerten_den_alten_stand() {
    let f = Feld::neu();
    let z = ziel(TEXT, "English");
    let alt = f.basis("English");
    f.kern
        .seite_gespeichert(f.dir(), SEITE, TEXT, "Guten Abend.")
        .unwrap();
    let geaendert = f
        .kern
        .ablegen(
            f.dir(),
            &z,
            &platte("Guten Abend."),
            "Vormerkung",
            Some(&alt),
            &[],
        )
        .unwrap();
    assert_eq!(grund(&geaendert), Some(KonfliktGrund::OriginalGeaendert));
    f.kern
        .seite_gespeichert(f.dir(), SEITE, "Guten Abend.", TEXT)
        .unwrap();
    assert_eq!(
        grund(&f.ablegen("Vormerkung", &alt)),
        Some(KonfliktGrund::OriginalGeaendert),
        "A, B, A: der Stand von vorher kehrt nicht wieder"
    );
    assert_ne!(f.basis("English").fassung, alt.fassung);
}

#[test]
fn noch_nicht_gespeichertes_original_behaelt_seine_fassung() {
    let f = Feld::neu();
    let z = ziel("Neu getippt.", "English");
    let alt = platte(TEXT);
    let basis = f.kern.basis(f.dir(), &z, &alt).unwrap();
    // Nachfragen während der Eingabe liefern dieselbe Fassung.
    assert_eq!(f.kern.basis(f.dir(), &z, &alt).unwrap(), basis);
    f.kern
        .seite_gespeichert(f.dir(), SEITE, TEXT, "Neu getippt.")
        .unwrap();
    let ergebnis = f
        .kern
        .ablegen(
            f.dir(),
            &z,
            &platte("Neu getippt."),
            "typed",
            Some(&basis),
            &[],
        )
        .unwrap();
    assert!(ergebnis.konflikt.is_none(), "{ergebnis:?}");
}

#[test]
fn geloeschte_oder_neu_angelegte_seite_und_ruecksicherung_entwerten() {
    for alle in [false, true] {
        let f = Feld::neu();
        let alt = f.basis("English");
        if alle {
            f.kern.entwerte_alle(f.dir()).unwrap();
        } else {
            f.kern.entwerte_seite(f.dir(), SEITE).unwrap();
        }
        assert_eq!(
            grund(&f.ablegen("Vormerkung", &alt)),
            Some(KonfliktGrund::OriginalGeaendert),
            "alle={alle}"
        );
        assert_eq!(f.korrektur("English"), None);
    }
    let f = Feld::neu();
    let alt = f.basis("English");
    let weg = f
        .kern
        .ablegen(
            f.dir(),
            &ziel(TEXT, "English"),
            &Platte::Fehlt,
            "x",
            Some(&alt),
            &[],
        )
        .unwrap();
    assert_eq!(grund(&weg), Some(KonfliktGrund::SeiteFehlt));
}

#[test]
fn bestand_ohne_stand_bekommt_einmal_eine_frische_fassung() {
    let f = Feld::neu();
    let z = ziel(TEXT, "English");
    let alt = alt_pfad(f.dir(), &z);
    std::fs::write(&alt, "Aus dem Bestand").unwrap();
    assert_eq!(f.korrektur("English").as_deref(), Some("Aus dem Bestand"));
    let basis = f.basis("English");
    assert_eq!(f.basis("English"), basis, "die Fassung entsteht nur einmal");
    let ohne = f
        .kern
        .ablegen(f.dir(), &z, &platte(TEXT), "blind", None, &[])
        .unwrap();
    assert_eq!(grund(&ohne), Some(KonfliktGrund::OhneStand));
    assert!(f.ablegen("Geändert", &basis).konflikt.is_none());
    assert_eq!(
        std::fs::read_to_string(&alt).unwrap(),
        "Aus dem Bestand",
        "die alte Datei bleibt"
    );
    assert_eq!(f.korrektur("English").as_deref(), Some("Geändert"));
}

#[test]
fn beschaedigte_metadaten_werden_nie_ersetzt_oder_uebernommen() {
    let f = Feld::neu();
    let z = ziel(TEXT, "English");
    let basis = f.basis("English");
    for kaputt in [
        &b"{halb"[..],
        br#"{"schema":1,"fassung":"x","stand":0,"korrektur":"y","korrektur_stand":9}"#,
    ] {
        std::fs::write(satz_pfad(f.dir(), &z), kaputt).unwrap();
        assert!(f.kern.korrektur(f.dir(), &z).is_err());
        assert_eq!(
            grund(&f.ablegen("neu", &basis)),
            Some(KonfliktGrund::Defekt)
        );
        assert!(f.absicht("a", 0, 0).is_err());
        assert_eq!(f.auskunft("a", Some(0)), Auskunft::Unbekannt);
        assert_eq!(std::fs::read(satz_pfad(f.dir(), &z)).unwrap(), kaputt);
    }
}

#[test]
fn absturz_beim_speichern_laesst_die_alte_datei_stehen() {
    let f = Feld::neu();
    let z = ziel(TEXT, "English");
    let basis = f.ablegen("alt", &f.basis("English")).basis.unwrap();
    // Halb geschriebene Zwischendatei eines beendeten Prozesses daneben.
    let rest = satz_pfad(f.dir(), &z).with_extension("tmp-1-0");
    std::fs::write(&rest, b"{\"schema\":1,\"fass").unwrap();
    assert_eq!(f.korrektur("English").as_deref(), Some("alt"));
    assert!(f.ablegen("neu", &basis).konflikt.is_none());
    assert_eq!(f.korrektur("English").as_deref(), Some("neu"));
}
