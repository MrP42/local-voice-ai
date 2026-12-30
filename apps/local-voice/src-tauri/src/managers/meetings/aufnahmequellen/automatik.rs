//! K2 (lva#1344): neue Aufnahmen eines Ordners von selbst importieren.
//!
//! Ein Takt listet nur auf (Name, Groesse, Zeit) und vergleicht mit dem gemerkten Stand;
//! gelesen wird allein, was neu ist, eine Weile ruhte und vollstaendig aussieht.
//! Genau einmal je Inhalt: Der Bestand (`scan::bestand`) erkennt vorhandene Gespraeche am
//! SHA-256. Dazu merkt sich `erledigt` jeden Inhalt, damit ein endgueltig geloeschtes
//! Gespraech nicht wiederkommt. Gemerkt wird nach dem Einreihen: stirbt die App dazwischen,
//! findet der naechste Takt das Gespraech im Bestand und holt den Vermerk nach.

use super::storage::{self, Marke, Stand};
use super::transfer::{self, Neu};
use super::{
    scan, Auftrag, MeetingStore, Ordnerbestaetigung, Quelle, Result, Zustand, EINWILLIGUNG,
};
use serde::Serialize;
use specta::Type;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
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
fn stand(groesse: u64, zeit: i64) -> String {
    format!("{groesse}:{zeit}")
}

fn marke(e: &scan::Eintrag) -> Marke {
    Marke {
        stand: stand(e.groesse, e.zeit),
        kennung: scan::kennung_datei(Path::new(&e.pfad)),
    }
}

/// Unter diesem Schluessel steht eine Datei im gemerkten Stand: nie mit ihrem Namen.
fn schluessel(quelle_id: &str, name: &str) -> String {
    scan::fingerabdruck(&format!("{quelle_id}\0{name}"))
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
    let _schalter = storage::schalter();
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
                .map(|e| (schluessel(id, &e.name), marke(&e)))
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

/// So lange muss eine fertig geschriebene Aufnahme unveraendert liegen.
const RUHE: Duration = Duration::from_secs(30);
/// Und so lange, wenn ihr Format nicht verraet, ob sie fertig ist.
const RUHE_UNGEWISS: Duration = Duration::from_secs(120);

/// Gedaechtnis zwischen zwei Takten: was zuletzt wie gesehen wurde, und seit wann.
pub struct Automatik {
    gesehen: HashMap<(String, String), (String, Instant)>,
    pub(super) ruhe: Duration,
    pub(super) ruhe_ungewiss: Duration,
}

impl Default for Automatik {
    fn default() -> Self {
        Self {
            gesehen: HashMap::new(),
            ruhe: RUHE,
            ruhe_ungewiss: RUHE_UNGEWISS,
        }
    }
}

struct Kandidat {
    schluessel: String,
    pfad: String,
    marke: Marke,
}

/// Letzte Pruefung vor dem Einreihen: noch eingeschaltet, mit derselben Bestaetigung? Die Sperre
/// haelt das Umschalten auf, bis die Aufnahmen eingereiht sind.
pub(super) fn freigeben(
    dir: &Path,
    job: &Auftrag,
    q: &Quelle,
) -> Result<Option<MutexGuard<'static, ()>>> {
    let sperre = storage::schalter();
    job.pruefen()?;
    if crate::model_lifecycle::is_exiting() {
        return Err("abgebrochen".into());
    }
    let gilt = storage::liste(dir)?.iter().any(|x| {
        x.id == q.id
            && x.automatisch
            && x.pfad == q.pfad
            && x.dauerbestaetigt_ms == q.dauerbestaetigt_ms
    });
    if gilt {
        Ok(Some(sperre))
    } else {
        Err("ausgeschaltet".into())
    }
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
        // Ab hier abbrechbar, auch waehrend nur aufgelistet wird.
        let job = match Auftrag::neu(AUFTRAG.into(), app.cloned()) {
            Err(e) if e == "beschaeftigt" => return Ok(Vec::new()),
            job => job?,
        };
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
                self.quelle(dir, store, &job, q, &mut neu)
            };
            match ergebnis {
                // Der Nutzer geht vor, oder die App endet: der naechste Takt macht weiter.
                Err(e)
                    if matches!(e.as_str(), "abgebrochen" | "beschaeftigt" | "ausgeschaltet") => {}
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
        job: &Auftrag,
        q: &Quelle,
        neu: &mut Vec<String>,
    ) -> Result<()> {
        job.pruefen()?;
        let eintraege = scan::eintraege(q)?;
        let bekannt = storage::stand(dir)?
            .quellen
            .remove(&q.id)
            .unwrap_or_default();
        let da: HashSet<String> = eintraege
            .iter()
            .map(|e| schluessel(&q.id, &e.name))
            .collect();
        // Umbenannt ist eine Datei nur, wenn der alte Name weg ist und es im Dateisystem
        // nachweislich dieselbe ist. Gleiche Groesse und Zeit allein beweisen das nicht.
        let verschwunden: Vec<&Marke> = bekannt
            .iter()
            .filter(|(name, m)| m.kennung.is_some() && !da.contains(*name))
            .map(|(_, m)| m)
            .collect();
        self.gesehen
            .retain(|(id, name), _| *id != q.id || da.contains(name));
        let mut kandidaten = Vec::new();
        let mut merken = BTreeMap::new();
        let (mut nur_online, mut nicht_lesbar) = (0, 0);
        for e in &eintraege {
            let name = schluessel(&q.id, &e.name);
            let jetzt = stand(e.groesse, e.zeit);
            if bekannt.get(&name).is_some_and(|m| m.stand == jetzt) {
                continue;
            }
            let m = marke(e);
            if verschwunden.contains(&&m) {
                merken.insert(name, m);
                continue;
            }
            if e.nur_online {
                nur_online += 1;
                continue;
            }
            let gesehen = self
                .gesehen
                .entry((q.id.clone(), name.clone()))
                .or_insert_with(|| (String::new(), Instant::now()));
            if gesehen.0 != jetzt {
                *gesehen = (jetzt, Instant::now());
                continue;
            }
            let ruht = gesehen.1.elapsed();
            if ruht < self.ruhe {
                continue;
            }
            match scan::vollstaendig(Path::new(&e.pfad)) {
                Ok(Some(true)) => {}
                Err(e) if e == "nur_online" => {
                    nur_online += 1;
                    continue;
                }
                // Noch nicht fertig, oder das Format verraet es nicht.
                _ if ruht < self.ruhe_ungewiss => continue,
                Ok(None) => {}
                Ok(Some(false)) | Err(_) => {
                    nicht_lesbar += 1;
                    continue;
                }
            }
            kandidaten.push(Kandidat {
                schluessel: name,
                pfad: e.pfad.clone(),
                marke: m,
            });
        }
        anzeigen(&q.id, |s| {
            s.nur_online = nur_online;
            s.nicht_lesbar = nicht_lesbar;
        });
        if !merken.is_empty() {
            Self::vermerken(dir, &q.id, merken, None)?;
        }
        if kandidaten.is_empty() {
            return Ok(());
        }
        job.ausfuehren(|| Self::laden(dir, store, job, q, kandidaten, neu))
    }

    fn laden(
        dir: &Path,
        store: &MeetingStore,
        job: &Auftrag,
        q: &Quelle,
        kandidaten: Vec<Kandidat>,
        neu: &mut Vec<String>,
    ) -> Result<()> {
        let pfade = kandidaten
            .iter()
            .map(|k| (k.pfad.clone(), Some(q.id.clone())))
            .collect();
        let liste = scan::bestand(store, job, pfade)?;
        // Was der Bestand weglaesst, hat denselben Inhalt wie eine andere Datei der Liste.
        let doppelt: BTreeMap<_, _> = kandidaten
            .iter()
            .filter(|k| !liste.iter().any(|a| a.pfad == k.pfad))
            .map(|k| (k.schluessel.clone(), k.marke.clone()))
            .collect();
        let mut fehler = None;
        let mut offen = false;
        for a in liste {
            job.pruefen()?;
            let Some(k) = kandidaten.iter().find(|k| k.pfad == a.pfad) else {
                continue;
            };
            // Seit der Pruefung auf Vollstaendigkeit weitergeschrieben: der naechste Takt.
            if scan::roh(Path::new(&a.pfad))
                .is_ok_and(|r| stand(r.groesse, r.zeit) != k.marke.stand)
            {
                offen = true;
                continue;
            }
            let marke = BTreeMap::from([(k.schluessel.clone(), k.marke.clone())]);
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
                    let erledigt = storage::stand(dir)?.erledigt;
                    if !sha.as_ref().is_some_and(|h| erledigt.contains(h)) {
                        let bestaetigt_ms = q.dauerbestaetigt_ms.ok_or("einwilligung_fehlt")?;
                        // Ein geloeschtes Projekt haelt die Aufnahme nicht auf.
                        let projekt = match &q.projekt_id {
                            Some(id) => store
                                .folders_list()
                                .map_err(|_| "datenbank")?
                                .iter()
                                .any(|o| o.id == *id)
                                .then(|| id.clone()),
                            None => None,
                        };
                        let bestaetigung = Ordnerbestaetigung {
                            quelle_id: q.id.clone(),
                            quelle_name: q.name.clone(),
                            bestaetigt_ms,
                        };
                        let eine = vec![Neu {
                            aufnahme: a,
                            projekt,
                            metadaten: Some(serde_json::json!({ EINWILLIGUNG: bestaetigung })),
                        }];
                        let zeit = bestaetigt_ms / 1000;
                        match transfer::laden(store, job, eine, false, zeit, &|| {
                            freigeben(dir, job, q)
                        }) {
                            Ok(ids) => {
                                anzeigen(&q.id, |s| s.geladen += ids.len() as u32);
                                neu.extend(ids);
                            }
                            Err(e) if e == "abgebrochen" || e == "ausgeschaltet" => return Err(e),
                            // Eine schlechte Datei haelt die anderen nicht auf.
                            Err(e) => {
                                fehler = Some(e);
                                continue;
                            }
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
        marken: BTreeMap<String, Marke>,
        sha: Option<String>,
    ) -> Result<()> {
        storage::stand_aendern(dir, |s: &mut Stand| {
            s.quellen.entry(id.to_string()).or_default().extend(marken);
            s.erledigt.extend(sha);
        })
    }
}
