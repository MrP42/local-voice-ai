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

use wai_projekte::Klasse;

/// Liest die aktuelle Klasse einer Seite; `None` = nicht eingestuft, unbekannt oder nicht lesbar.
pub type KlasseLesen = Arc<dyn Fn(&str) -> Option<Klasse> + Send + Sync>;

/// Die Seiten eines Auftrags samt Lesezugriff auf ihre aktuelle Klasse.
#[derive(Clone)]
pub struct Seitenpruefung {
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
            ids: ids.into(),
            klasse,
        })
    }

    /// Mit der Klasse aus dem Seitenbestand der App.
    pub fn fuer_app(app: &tauri::AppHandle, ids: impl IntoIterator<Item = String>) -> Option<Self> {
        let app = app.clone();
        Self::neu(
            ids,
            Arc::new(move |id| crate::commands::pages::seiten_klasse(&app, id)),
        )
    }

    /// Die beteiligten Seiten.
    pub fn ids(&self) -> &[String] {
        &self.ids
    }

    /// Darf der Text jetzt an ein Ziel außerhalb dieses Rechners? Liest jede Klasse frisch.
    /// `Err` nennt die erste gesperrte Seite und ob sie nicht eingestuft ist.
    pub fn cloud_erlaubt(&self) -> Result<(), Gesperrt> {
        for id in self.ids.iter() {
            match (self.klasse)(id) {
                Some(k) if k <= Klasse::Internal => {}
                Some(_) => return Err(Gesperrt { eingestuft: true }),
                None => return Err(Gesperrt { eingestuft: false }),
            }
        }
        Ok(())
    }

    fn vereinigt(self, andere: Option<Seitenpruefung>) -> Self {
        match andere {
            None => self,
            Some(a) => {
                let ids: Vec<String> = a.ids.iter().chain(self.ids.iter()).cloned().collect();
                Self::neu(ids, self.klasse).expect("nicht leer")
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
}
