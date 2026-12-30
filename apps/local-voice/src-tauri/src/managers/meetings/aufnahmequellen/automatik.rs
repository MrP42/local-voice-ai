//! K2 (lva#1344): neue Aufnahmen eines Ordners von selbst importieren.
//!
//! Ein Takt listet nur auf (Name, Groesse, Zeit) und vergleicht mit dem gemerkten Stand;
//! gelesen wird allein, was neu ist und zwischen zwei Takten gleich blieb.
//! Genau einmal je Inhalt: Der Bestand (`scan::bestand`) erkennt vorhandene Gespraeche am
//! SHA-256. Dazu merkt sich `erledigt` jeden Inhalt, damit ein endgueltig geloeschtes
//! Gespraech nicht wiederkommt. Gemerkt wird nach dem Einreihen: stirbt die App dazwischen,
//! findet der naechste Takt das Gespraech im Bestand und holt den Vermerk nach.

use super::storage::{self, Stand};
use super::{scan, transfer, Auftrag, MeetingStore, Quelle, Result, Zustand};
use serde::Serialize;
use specta::Type;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;
use tauri::AppHandle;

/// Auftragskennung des Taktes. Befehle des Nutzers brechen ihn ab und gehen vor.
pub(super) const AUFTRAG: &str = "automatik";

/// Was die Oberflaeche ueber eine automatische Quelle wissen muss. Nur im Arbeitsspeicher.
#[derive(Clone, Default, Serialize, Type)]
pub struct AutoStand {
    pub quelle_id: String,
    pub geprueft_ms: Option<i64>,
    /// Seit dem Start der App von selbst importiert.
    pub geladen: u32,
    /// Neue Aufnahmen, die nur in der Cloud liegen; sie laden, sobald sie hier sind.
    pub nur_online: u32,
    /// Neue Aufnahmen, die sich nicht lesen lassen.
    pub nicht_lesbar: u32,
    pub fehler: Option<String>,
}

static ANZEIGE: Mutex<BTreeMap<String, AutoStand>> = Mutex::new(BTreeMap::new());

pub fn auto_stand() -> Vec<AutoStand> {
    ANZEIGE
        .lock()
        .map(|a| a.values().cloned().collect())
        .unwrap_or_default()
}

fn anzeigen(id: &str, f: impl FnOnce(&mut AutoStand)) {
    if let Ok(mut a) = ANZEIGE.lock() {
        let s = a.entry(id.to_string()).or_default();
        s.quelle_id = id.to_string();
        f(s);
    }
}

/// Kennzeichen einer Datei ohne Lesezugriff. Beim Umbenennen und beim Laden aus der Cloud
/// bleibt es gleich.
fn marke(r: &scan::Eintrag) -> String {
    format!("{}:{}", r.groesse, r.zeit)
}

/// Schaltet die Automatik einer Quelle. Beim Einschalten gilt der Bestand als bekannt, ausser
/// `bestand_laden`; `bestaetigt` ist die einmalige Bestaetigung fuer alle kuenftigen Aufnahmen.
pub fn automatik_setzen(
    dir: &Path,
    id: &str,
    an: bool,
    bestand_laden: bool,
    bestaetigt: bool,
) -> Result<Quelle> {
    super::abbrechen(AUFTRAG);
    let mut quelle = storage::quellen(dir, &[id.to_string()])?
        .pop()
        .ok_or("quelle_fehlt")?;
    if an {
        if !bestaetigt {
            return Err("einwilligung_fehlt".into());
        }
        let bekannt = if bestand_laden {
            BTreeMap::new()
        } else {
            scan::eintraege(&quelle)?
                .into_iter()
                .map(|e| (e.name.clone(), marke(&e)))
                .collect()
        };
        storage::stand_aendern(dir, |s| {
            s.quellen.insert(id.to_string(), bekannt);
        })?;
        let jetzt = chrono::Utc::now().timestamp_millis();
        quelle.ab_ms = Some(jetzt);
        quelle.dauerbestaetigt_ms = Some(jetzt);
    }
    quelle.automatisch = an;
    let quelle = storage::ersetzen(dir, quelle)?;
    if let Ok(mut a) = ANZEIGE.lock() {
        a.remove(id);
    }
    Ok(quelle)
}

/// Gedaechtnis zwischen zwei Takten: was zuletzt wie gesehen wurde.
#[derive(Default)]
pub struct Automatik {
    gesehen: HashMap<(String, String), String>,
}

impl Automatik {
    /// Ein Takt ueber alle automatischen Quellen. `belegt` nennt Ordner, um die sich schon ein
    /// Ablauf kuemmert. Liefert die neuen Gespraeche.
    pub fn takt(
        &mut self,
        dir: &Path,
        store: &MeetingStore,
        app: Option<&AppHandle>,
        belegt: &dyn Fn(&Path) -> bool,
    ) -> Result<Vec<String>> {
        let quellen: Vec<Quelle> = storage::liste(dir)?
            .into_iter()
            .filter(|q| q.automatisch)
            .collect();
        self.gesehen
            .retain(|(id, _), _| quellen.iter().any(|q| q.id == *id));
        if let Ok(mut a) = ANZEIGE.lock() {
            a.retain(|id, _| quellen.iter().any(|q| q.id == *id));
        }
        let mut neu = Vec::new();
        for q in &quellen {
            let ergebnis = if belegt(Path::new(&q.pfad)) {
                Err("ordner_im_ablauf".into())
            } else {
                self.quelle(dir, store, app, q, &mut neu)
            };
            match ergebnis {
                // Der Nutzer geht vor, oder die App endet: der naechste Takt macht weiter.
                Err(e) if e == "abgebrochen" || e == "beschaeftigt" => {}
                ergebnis => anzeigen(&q.id, |s| {
                    s.geprueft_ms = Some(chrono::Utc::now().timestamp_millis());
                    s.fehler = ergebnis.err();
                }),
            }
        }
        Ok(neu)
    }

    fn quelle(
        &mut self,
        dir: &Path,
        store: &MeetingStore,
        app: Option<&AppHandle>,
        q: &Quelle,
        neu: &mut Vec<String>,
    ) -> Result<()> {
        let eintraege = scan::eintraege(q)?;
        let bekannt = storage::stand(dir)?
            .quellen
            .remove(&q.id)
            .unwrap_or_default();
        let da: HashSet<&str> = eintraege.iter().map(|e| e.name.as_str()).collect();
        // Bekannt ist derselbe Name mit derselben Marke, sonst eine umbenannte Datei: gleiche
        // Marke, und der alte Name ist weg.
        let umbenannt: HashSet<&str> = bekannt
            .iter()
            .filter(|(name, _)| !da.contains(name.as_str()))
            .map(|(_, m)| m.as_str())
            .collect();
        self.gesehen
            .retain(|(id, name), _| *id != q.id || da.contains(name.as_str()));
        let mut kandidaten = Vec::new();
        let mut merken = BTreeMap::new();
        let mut nur_online = 0;
        for e in &eintraege {
            let m = marke(e);
            if bekannt.get(&e.name) == Some(&m) {
                continue;
            }
            if umbenannt.contains(m.as_str()) {
                merken.insert(e.name.clone(), m);
                continue;
            }
            if e.nur_online {
                nur_online += 1;
                continue;
            }
            // Erst wenn sie einen ganzen Takt lang gleich blieb, ist die Datei fertig.
            let vorher = self
                .gesehen
                .insert((q.id.clone(), e.name.clone()), m.clone());
            if vorher.as_ref() == Some(&m) {
                kandidaten.push((e.name.clone(), e.pfad.clone(), m));
            }
        }
        anzeigen(&q.id, |s| {
            s.nur_online = nur_online;
            s.nicht_lesbar = 0;
        });
        if !merken.is_empty() {
            Self::vermerken(dir, &q.id, merken, None)?;
        }
        if kandidaten.is_empty() {
            return Ok(());
        }
        let job = Auftrag::neu(AUFTRAG.into(), app.cloned())?;
        job.ausfuehren(|| Self::laden(dir, store, &job, q, kandidaten, neu))
    }

    fn laden(
        dir: &Path,
        store: &MeetingStore,
        job: &Auftrag,
        q: &Quelle,
        kandidaten: Vec<(String, String, String)>,
        neu: &mut Vec<String>,
    ) -> Result<()> {
        let pfade = kandidaten
            .iter()
            .map(|(_, pfad, _)| (pfad.clone(), Some(q.id.clone())))
            .collect();
        let liste = scan::bestand(dir, store, job, pfade)?;
        // Was der Bestand weglaesst, hat denselben Inhalt wie eine andere Datei der Liste.
        let doppelt: BTreeMap<_, _> = kandidaten
            .iter()
            .filter(|(_, pfad, _)| !liste.iter().any(|a| a.pfad == *pfad))
            .map(|(name, _, m)| (name.clone(), m.clone()))
            .collect();
        let mut fehler = None;
        let mut offen = false;
        for a in liste {
            job.pruefen()?;
            let marke = kandidaten
                .iter()
                .filter(|(_, pfad, _)| *pfad == a.pfad)
                .map(|(name, _, m)| (name.clone(), m.clone()))
                .collect();
            let sha = a.sha256.clone();
            match a.zustand {
                Zustand::NurOnline | Zustand::NichtLesbar => {
                    offen = true;
                    if a.zustand == Zustand::NichtLesbar {
                        anzeigen(&q.id, |s| s.nicht_lesbar += 1);
                    }
                    continue;
                }
                Zustand::Neu => {
                    let stand = storage::stand(dir)?;
                    if !sha.as_ref().is_some_and(|h| stand.erledigt.contains(h)) {
                        // Ausgeschaltet oder entfernt, waehrend geprueft wurde?
                        let Some(q) = storage::liste(dir)?
                            .into_iter()
                            .find(|x| x.id == q.id && x.automatisch)
                        else {
                            return Ok(());
                        };
                        let zeit = q.dauerbestaetigt_ms.ok_or("einwilligung_fehlt")?;
                        // Ein geloeschtes Projekt haelt die Aufnahme nicht auf.
                        let projekt = match q.projekt_id {
                            Some(id) => store
                                .folders_list()
                                .map_err(|_| "datenbank")?
                                .iter()
                                .any(|o| o.id == id)
                                .then_some(id),
                            None => None,
                        };
                        let paar = vec![(a, projekt)];
                        match transfer::laden(dir, store, job, paar, false, zeit / 1000) {
                            Ok(ids) => {
                                anzeigen(&q.id, |s| s.geladen += ids.len() as u32);
                                neu.extend(ids);
                            }
                            // Eine schlechte Datei haelt die anderen nicht auf.
                            Err(e) if e != "abgebrochen" => {
                                fehler = Some(e);
                                continue;
                            }
                            Err(e) => return Err(e),
                        }
                    }
                }
                // Der Verdacht bleibt dem Nutzer: er sieht die Aufnahme beim Importieren.
                Zustand::VermutlichVorhanden => {
                    Self::vermerken(dir, &q.id, marke, None)?;
                    continue;
                }
                Zustand::Vorhanden | Zustand::Papierkorb | Zustand::InWarteschlange => {}
            }
            Self::vermerken(dir, &q.id, marke, sha)?;
        }
        // Eine Doppelte ist erst erledigt, wenn ihre Vorlage es ist.
        if !doppelt.is_empty() && !offen && fehler.is_none() {
            Self::vermerken(dir, &q.id, doppelt, None)?;
        }
        fehler.map_or(Ok(()), Err)
    }

    fn vermerken(
        dir: &Path,
        id: &str,
        marken: BTreeMap<String, String>,
        sha: Option<String>,
    ) -> Result<()> {
        storage::stand_aendern(dir, |s: &mut Stand| {
            s.quellen.entry(id.to_string()).or_default().extend(marken);
            s.erledigt.extend(sha);
        })
    }
}
