//! Schutzklasse der Vorlesen-Seiten beim Versand (lva#1242 „Klasse an der Seite“).
//!
//! Text einer Vorlesen-Seite darf an ein Ziel außerhalb dieses Rechners (Cloud-Modell, Cloud-Stimme,
//! Modell über eine CLI) nur, wenn die Seite höchstens „intern“ eingestuft ist. Nicht eingestuft,
//! unbekannt oder gerade nicht lesbar zählt als gesperrt. Ziele auf diesem Rechner bleiben frei.
//!
//! Wer Seitentext verarbeitet, legt die Seiten für die Dauer des Auftrags in den Task ([`mit`]).
//! Die gemeinsamen Versandstellen fragen die Klasse **unmittelbar vor jedem Sendeversuch frisch**
//! ab ([`Seitenpruefung::cloud_erlaubt`]): `llm_versand` vor jedem Transportversuch und vor dem
//! CLI-Prozessstart, die Sprachausgabe vor jedem Versuch eines Netzanbieters und während des Satzes.
//! Eine Hochstufung während eines laufenden Auftrags stoppt damit den nächsten Versuch.
//!
//! Der Task-Wert reist nicht in neu gestartete Aufgaben; wer eine startet, gibt ihn ausdrücklich mit
//! ([`aktuell`] vor dem Start, [`mit`] in der Aufgabe).

use std::future::Future;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use wai_projekte::Klasse;

/// Woher ein Text kommt (lva#1242, Codex zum Entwurf Runde 4). Die Angabe des Aufrufers kann einen
/// Versand nur einschränken, nie erlauben: Seitentext gilt nur mit einem Beleg, den Rust selbst
/// ausgestellt hat und gegen den Rust den Text prüft ([`crate::seitenbeleg`]). Ohne Beleg, mit
/// unbekanntem Beleg oder bei nicht bestandener Prüfung geht der Text nur an Ziele auf diesem Rechner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "art", rename_all = "snake_case")]
pub enum TextHerkunft {
    /// Text einer Vorlesen-Seite mit dem Beleg aus `seite_beleg`.
    Beleg { beleg: String },
    /// Eigener Text außerhalb der Vorlesen-Seiten, je Bedienweg benannt. Er enthält keinen Seitentext
    /// und ist deshalb nicht durch die Seitenklasse begrenzt.
    Eigen { zweck: EigenerZweck },
    /// Herkunft nicht belegt (etwa eine Seite ohne Beleg): nur Ziele auf diesem Rechner.
    Unbelegt,
}

/// Die Bedienwege mit eigenem Text. Seitenansichten verwenden keinen davon
/// (Vertragstest `src/lib/reader/seitenText.test.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum EigenerZweck {
    /// Vorlesen einer Besprechung oder ihres Protokolls.
    Besprechung,
    /// Eine Zeile des Gesprächstranskripts.
    Gespraech,
    /// Hilfe- und Führungstexte der App.
    Hilfe,
    /// Hörprobe mit selbst eingegebenem Text (Codex zum Entwurf Runde 4: Netz erlaubt).
    Hoerprobe,
    /// Antwort im Sprachgespräch (Verlaufsschutz folgt mit PR B).
    Antwort,
}

/// Seitentext samt Herkunft: so nehmen die Vorlesebefehle Text an (lva#1242).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct SeitenText {
    pub text: String,
    pub herkunft: TextHerkunft,
}

impl SeitenText {
    /// Die Seite, zu der der Text nach Rusts Prüfung gehört.
    pub fn belegte_seite(&self) -> Option<String> {
        match &self.herkunft {
            TextHerkunft::Beleg { beleg } => crate::seitenbeleg::pruefen(beleg, &self.text),
            _ => None,
        }
    }

    /// Wie [`Self::belegte_seite`] für das Zeilenformat der Editor-Hilfe (`N|Zeile`, siehe
    /// `lib/reader/textAssist.ts`): Jede Zeile muss die Form haben und für sich aus dem belegten
    /// Stand derselben Seite stammen. Die Zeilennummern sind die einzige zulässige Zutat.
    pub fn belegte_seite_zeilen(&self) -> Option<String> {
        let TextHerkunft::Beleg { beleg } = &self.herkunft else {
            return None;
        };
        let mut seite: Option<String> = None;
        for zeile in self.text.lines().filter(|z| !z.trim().is_empty()) {
            let (nummer, rest) = zeile.trim_start().split_once('|')?;
            if nummer.is_empty() || nummer.len() > 6 || !nummer.bytes().all(|b| b.is_ascii_digit())
            {
                return None;
            }
            let diese = crate::seitenbeleg::pruefen(beleg, rest)?;
            if seite.get_or_insert_with(|| diese.clone()) != &diese {
                return None;
            }
        }
        seite.or_else(|| self.belegte_seite())
    }

    fn pruefung_fuer(
        &self,
        app: &tauri::AppHandle,
        seite: Option<String>,
    ) -> Option<Seitenpruefung> {
        if let TextHerkunft::Eigen { .. } = self.herkunft {
            return None;
        }
        match seite {
            Some(seite) => Seitenpruefung::fuer_app(app, [seite]),
            None => Some(Seitenpruefung::gesperrt()),
        }
    }

    /// Die Prüfung für diesen Text; `None` nur für eigenen Text außerhalb der Seiten.
    pub fn pruefung(&self, app: &tauri::AppHandle) -> Option<Seitenpruefung> {
        self.pruefung_fuer(app, self.belegte_seite())
    }

    /// Die Prüfung für Text im Zeilenformat der Editor-Hilfe.
    pub fn pruefung_zeilen(&self, app: &tauri::AppHandle) -> Option<Seitenpruefung> {
        self.pruefung_fuer(app, self.belegte_seite_zeilen())
    }

    /// Merkt `ausgabe` als aus diesem Text erzeugt (nur, wenn der Text belegt ist).
    pub fn ableiten(&self, auftrag: &str, ausgabe: &str) {
        if let Some(seite) = self.belegte_seite() {
            crate::seitenbeleg::ableiten(&seite, auftrag, ausgabe);
        }
    }
}

/// Liest die aktuelle Klasse einer Seite; `None` = nicht eingestuft, unbekannt oder nicht lesbar.
pub type KlasseLesen = Arc<dyn Fn(&str) -> Option<Klasse> + Send + Sync>;

/// Die Seiten eines Auftrags samt Lesezugriff auf ihre aktuelle Klasse. Mehrere Quellen (etwa
/// eine Seite im Gespräch über ein Buch) bleiben je mit ihrem eigenen Lesezugriff nebeneinander.
#[derive(Clone)]
pub struct Seitenpruefung {
    teile: Arc<Vec<Teil>>,
}

#[derive(Clone)]
struct Teil {
    ids: Arc<[String]>,
    klasse: KlasseLesen,
}

tokio::task_local! {
    static SEITEN: Seitenpruefung;
}

impl Seitenpruefung {
    /// `None`, wenn keine Seite beteiligt ist.
    pub fn neu(ids: impl IntoIterator<Item = String>, klasse: KlasseLesen) -> Option<Self> {
        let mut ids: Vec<String> = ids.into_iter().filter(|i| !i.trim().is_empty()).collect();
        ids.sort();
        ids.dedup();
        (!ids.is_empty()).then(|| Self {
            teile: Arc::new(vec![Teil {
                ids: ids.into(),
                klasse,
            }]),
        })
    }

    /// Seitentext ohne bekannte Seite: sperrt jedes Ziel außerhalb dieses Rechners.
    pub fn gesperrt() -> Self {
        Self {
            teile: Arc::new(vec![Teil {
                ids: Arc::from(vec![String::new()]),
                klasse: Arc::new(|_| None),
            }]),
        }
    }

    /// Mit der Klasse aus dem Seitenbestand der App.
    pub fn fuer_app(app: &tauri::AppHandle, ids: impl IntoIterator<Item = String>) -> Option<Self> {
        let app = app.clone();
        Self::neu(
            ids,
            Arc::new(move |id| crate::commands::pages::seiten_klasse(&app, id)),
        )
    }

    /// Die beteiligten Seiten (eine leere Kennung steht für Seitentext ohne bekannte Seite).
    pub fn ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .teile
            .iter()
            .flat_map(|t| t.ids.iter().cloned())
            .collect();
        ids.sort();
        ids.dedup();
        ids
    }

    /// Darf der Text jetzt an ein Ziel außerhalb dieses Rechners? Liest jede Klasse frisch.
    /// `Err` nennt die erste gesperrte Seite und ob sie nicht eingestuft ist.
    pub fn cloud_erlaubt(&self) -> Result<(), Gesperrt> {
        for teil in self.teile.iter() {
            for id in teil.ids.iter() {
                match (teil.klasse)(id) {
                    Some(k) if k <= Klasse::Internal => {}
                    Some(_) => return Err(Gesperrt { eingestuft: true }),
                    None => return Err(Gesperrt { eingestuft: false }),
                }
            }
        }
        Ok(())
    }

    fn vereinigt(self, andere: Option<Seitenpruefung>) -> Self {
        match andere {
            None => self,
            Some(a) => {
                let teile: Vec<Teil> = a.teile.iter().chain(self.teile.iter()).cloned().collect();
                Self {
                    teile: Arc::new(teile),
                }
            }
        }
    }
}

/// Warum eine Seite nicht hinaus darf.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gesperrt {
    /// `false`: nicht eingestuft (oder unbekannt), `true`: höher als „intern“.
    pub eingestuft: bool,
}

impl Gesperrt {
    /// Verständlicher Grund für die Oberfläche.
    pub fn text(&self) -> &'static str {
        if self.eingestuft {
            "Diese Seite ist höher als intern eingestuft und geht nur an Ziele auf diesem Rechner."
        } else {
            "Diese Seite ist nicht eingestuft. Zuerst ihre Schutzklasse festlegen oder ein lokales Ziel wählen."
        }
    }
}

/// Führt `f` mit den Seiten `p` aus; schon gesetzte Seiten des Tasks bleiben dabei (Vereinigung).
pub async fn mit<F: Future>(p: Option<Seitenpruefung>, f: F) -> F::Output {
    match p {
        Some(p) => SEITEN.scope(p.vereinigt(aktuell()), f).await,
        None => f.await,
    }
}

/// Die Seiten des Tasks, falls welche gesetzt sind (zum Weitergeben an eine neue Aufgabe).
pub fn aktuell() -> Option<Seitenpruefung> {
    SEITEN.try_with(Clone::clone).ok()
}

/// Merkt `text` als aus der Seite des Tasks erzeugt, wenn genau eine bekannte Seite gesetzt ist
/// (etwa die Teile einer Übersetzung im Strom). Sonst bleibt der Text unbelegt.
pub fn ableiten_im_task(auftrag: &str, text: &str) {
    let Some(p) = aktuell() else { return };
    if let [seite] = p.ids().as_slice() {
        if !seite.is_empty() {
            crate::seitenbeleg::ableiten(seite, auftrag, text);
        }
    }
}

/// Merkt das Ergebnis eines Auftrags als aus `seite` erzeugt (Codex zum Entwurf Runde 4:
/// abgeleitete Ergebnisse erhalten die Herkunft des Auftrags). `zeilen`: Antwort im Zeilenformat
/// `N|Wert`, jede Zeile wird für sich gemerkt.
pub fn ergebnis_ableiten(
    seite: Option<&str>,
    auftrag: &str,
    ergebnis: &Result<String, String>,
    zeilen: bool,
) {
    let (Some(seite), Ok(aus)) = (seite, ergebnis) else {
        return;
    };
    if !zeilen {
        crate::seitenbeleg::ableiten(seite, auftrag, aus);
        return;
    }
    for zeile in aus.lines() {
        let wert = zeile.split_once('|').map_or(zeile, |(_, w)| w);
        crate::seitenbeleg::ableiten(seite, "", wert);
    }
}

/// Prüft die Seiten des Tasks für ein Ziel außerhalb dieses Rechners; ohne Seiten frei.
pub fn cloud_pruefen() -> Result<(), Gesperrt> {
    aktuell().map_or(Ok(()), |p| p.cloud_erlaubt())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    fn bestand(
        werte: &[(&str, Option<Klasse>)],
    ) -> (Arc<Mutex<HashMap<String, Option<Klasse>>>>, KlasseLesen) {
        let m = Arc::new(Mutex::new(
            werte
                .iter()
                .map(|(k, v)| (k.to_string(), *v))
                .collect::<HashMap<_, _>>(),
        ));
        let lesen = m.clone();
        (
            m,
            Arc::new(move |id| lesen.lock().unwrap().get(id).copied().flatten()),
        )
    }

    #[tokio::test]
    async fn nur_hoechstens_interne_seiten_gehen_hinaus_und_jede_pruefung_liest_frisch() {
        let (m, lesen) = bestand(&[("a", Some(Klasse::Internal)), ("b", Some(Klasse::Public))]);
        let p = Seitenpruefung::neu(["a".into(), "b".into()], lesen).unwrap();
        assert!(p.cloud_erlaubt().is_ok());
        m.lock().unwrap().insert("a".into(), Some(Klasse::Personal));
        assert_eq!(p.cloud_erlaubt(), Err(Gesperrt { eingestuft: true }));
        m.lock().unwrap().insert("a".into(), None);
        assert_eq!(p.cloud_erlaubt(), Err(Gesperrt { eingestuft: false }));
        m.lock().unwrap().remove("a");
        assert_eq!(
            p.cloud_erlaubt(),
            Err(Gesperrt { eingestuft: false }),
            "unbekannte Seite sperrt"
        );
    }

    #[tokio::test]
    async fn seiten_gelten_im_task_und_vereinigen_sich() {
        let (_m, lesen) = bestand(&[("a", Some(Klasse::Internal)), ("b", None)]);
        assert!(cloud_pruefen().is_ok(), "ohne Seiten frei");
        assert!(Seitenpruefung::neu(Vec::<String>::new(), lesen.clone()).is_none());
        let a = Seitenpruefung::neu(["a".into()], lesen.clone());
        let b = Seitenpruefung::neu(["b".into()], lesen.clone());
        mit(a, async {
            assert!(cloud_pruefen().is_ok());
            mit(b, async {
                assert_eq!(aktuell().unwrap().ids(), ["a", "b"]);
                assert!(cloud_pruefen().is_err());
            })
            .await;
            assert!(cloud_pruefen().is_ok());
            // Eine neue Aufgabe erbt nichts, außer man gibt es ihr mit.
            assert!(tokio::spawn(async { aktuell().is_none() }).await.unwrap());
            let mitgeben = aktuell();
            assert!(tokio::spawn(mit(mitgeben, async { aktuell().is_some() }))
                .await
                .unwrap());
        })
        .await;
        assert!(aktuell().is_none());
    }

    #[test]
    fn seitentext_ohne_kennung_sperrt() {
        let p = Seitenpruefung::gesperrt();
        assert_eq!(p.cloud_erlaubt(), Err(Gesperrt { eingestuft: false }));
        assert_eq!(p.ids(), vec![String::new()]);
        let (_, lesen) = bestand(&[("a", Some(Klasse::Public))]);
        let mit_seite = Seitenpruefung::neu(["a".into()], lesen).unwrap();
        assert_eq!(
            mit_seite
                .vereinigt(Some(Seitenpruefung::gesperrt()))
                .cloud_erlaubt(),
            Err(Gesperrt { eingestuft: false }),
            "die Sperre bleibt in der Vereinigung"
        );
    }

    #[tokio::test]
    async fn vereinigung_behaelt_jeden_lesezugriff() {
        // Eine Seite im Gespräch über ein Buch: beide Quellen mit eigenem Bestand.
        let (_, buecher) = bestand(&[("buch", Some(Klasse::Internal))]);
        let (seiten_m, seiten) = bestand(&[("seite", Some(Klasse::Internal))]);
        let buch = Seitenpruefung::neu(["buch".into()], buecher);
        let seite = Seitenpruefung::neu(["seite".into()], seiten);
        mit(buch, async {
            mit(seite, async {
                let p = aktuell().unwrap();
                assert_eq!(p.ids(), vec!["buch".to_string(), "seite".to_string()]);
                assert!(cloud_pruefen().is_ok());
                seiten_m
                    .lock()
                    .unwrap()
                    .insert("seite".into(), Some(Klasse::Special));
                assert_eq!(cloud_pruefen(), Err(Gesperrt { eingestuft: true }));
            })
            .await
        })
        .await;
    }

    #[test]
    fn herkunft_hat_die_form_der_oberflaeche() {
        let seite: SeitenText =
            serde_json::from_str(r#"{"text":"x","herkunft":{"art":"beleg","beleg":"b1"}}"#)
                .unwrap();
        assert_eq!(seite.herkunft, TextHerkunft::Beleg { beleg: "b1".into() });
        let eigen: SeitenText = serde_json::from_str(
            r#"{"text":"x","herkunft":{"art":"eigen","zweck":"besprechung"}}"#,
        )
        .unwrap();
        assert_eq!(
            eigen.herkunft,
            TextHerkunft::Eigen {
                zweck: EigenerZweck::Besprechung
            }
        );
        assert!(
            serde_json::from_str::<SeitenText>(r#"{"text":"x","herkunft":{"art":"frei"}}"#)
                .is_err(),
            "frei gibt es nicht mehr"
        );
        assert!(
            serde_json::from_str::<SeitenText>(r#"{"text":"x"}"#).is_err(),
            "Herkunft ist Pflicht"
        );
    }

    #[test]
    fn zeilenformat_prueft_jede_zeile_gegen_dieselbe_seite() {
        let beleg = crate::seitenbeleg::ausstellen(
            "seite-zeilen",
            ["<Anna> Erste Zeile.\n\nZweite Zeile.".into()],
        );
        crate::seitenbeleg::ausstellen("seite-fremd", ["Fremde Zeile.".into()]);
        let zeilen = |t: &str| SeitenText {
            text: t.into(),
            herkunft: TextHerkunft::Beleg {
                beleg: beleg.clone(),
            },
        };
        assert_eq!(
            zeilen("1|Erste Zeile.\n3|Zweite Zeile.")
                .belegte_seite_zeilen()
                .as_deref(),
            Some("seite-zeilen")
        );
        assert_eq!(
            zeilen("1|Erste Zeile.\n2|Fremde Zeile.").belegte_seite_zeilen(),
            None
        );
        assert_eq!(
            zeilen("Erste Zeile.\nohne Nummer").belegte_seite_zeilen(),
            None
        );
        assert_eq!(zeilen("x1|Erste Zeile.").belegte_seite_zeilen(), None);
    }

    #[test]
    fn nur_belegter_seitentext_traegt_seine_seite() {
        let beleg = crate::seitenbeleg::ausstellen("seite-belegt", ["Ein Satz der Seite.".into()]);
        let text = |t: &str, herkunft: TextHerkunft| SeitenText {
            text: t.into(),
            herkunft,
        };
        let belegt = text(
            "ein satz",
            TextHerkunft::Beleg {
                beleg: beleg.clone(),
            },
        );
        assert_eq!(belegt.belegte_seite().as_deref(), Some("seite-belegt"));
        assert_eq!(
            text("Fremder Satz", TextHerkunft::Beleg { beleg }).belegte_seite(),
            None
        );
        assert_eq!(
            text("Ein Satz", TextHerkunft::Unbelegt).belegte_seite(),
            None
        );
        // Abgeleitet wird nur aus belegtem Text.
        text("Ein Satz", TextHerkunft::Unbelegt).ableiten("a", "Geheim");
        belegt.ableiten("a", "A sentence");
        let neu = crate::seitenbeleg::ausstellen("seite-belegt", Vec::<String>::new());
        assert!(crate::seitenbeleg::pruefen(&neu, "a sentence").is_some());
        assert!(crate::seitenbeleg::pruefen(&neu, "Geheim").is_none());
    }
}
