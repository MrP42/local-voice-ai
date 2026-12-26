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

/// Woher ein Text kommt, festgelegt dort, wo der Text entsteht (Oberfläche, Agent), und mit ihm
/// zusammen übergeben (Codex an #1247): nie aus einem globalen Kontext nachgelesen, der sich
/// zwischen Start und Versand ändern kann.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "art", rename_all = "snake_case")]
pub enum TextHerkunft {
    /// Text einer Vorlesen-Seite. Eine leere Kennung sperrt jedes Ziel außerhalb dieses Rechners.
    Seite { id: String },
    /// Kein Seitentext (Zwischenablage, Besprechung, Bibliothek, Hilfetexte).
    Frei,
}

/// Seitentext samt Herkunft: so nehmen die Vorlesebefehle Text an (lva#1242).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct SeitenText {
    pub text: String,
    pub herkunft: TextHerkunft,
}

impl TextHerkunft {
    /// Die Prüfung für diese Herkunft; `None` nur für freien Text.
    pub fn pruefung(&self, app: &tauri::AppHandle) -> Option<Seitenpruefung> {
        match self {
            TextHerkunft::Frei => None,
            TextHerkunft::Seite { id } if id.trim().is_empty() => Some(Seitenpruefung::gesperrt()),
            TextHerkunft::Seite { id } => Seitenpruefung::fuer_app(app, [id.clone()]),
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
            serde_json::from_str(r#"{"text":"x","herkunft":{"art":"seite","id":"p1"}}"#).unwrap();
        assert_eq!(seite.herkunft, TextHerkunft::Seite { id: "p1".into() });
        let frei: SeitenText =
            serde_json::from_str(r#"{"text":"x","herkunft":{"art":"frei"}}"#).unwrap();
        assert_eq!(frei.herkunft, TextHerkunft::Frei);
        assert!(
            serde_json::from_str::<SeitenText>(r#"{"text":"x"}"#).is_err(),
            "Herkunft ist Pflicht"
        );
    }
}
