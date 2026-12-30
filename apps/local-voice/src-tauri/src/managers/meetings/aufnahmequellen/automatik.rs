//! K2 (lva#1344): neue Aufnahmen eines Ordners von selbst importieren.
//!
//! Es zaehlt allein der Inhalt (SHA-256). Bekannt ist, was beim Einschalten im Ordner lag, was
//! schon ein Gespraech ist und was geloescht wurde. Name, Groesse und Zeit entscheiden nur, wann
//! gemessen wird; jeder Inhalt wird spaeter erneut gemessen.

use super::storage::{self, Ausgang};
use super::transfer::{self, Neu};
use super::{
    scan, Auftrag, MeetingStore, Ordnerbestaetigung, Quelle, Result, Zustand, EINWILLIGUNG,
};
use serde::Serialize;
use specta::Type;
use std::collections::{hash_map::Entry, BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;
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
    /// Aufnahmen, die der Nutzer selbst auswaehlen muss: vielleicht schon vorhanden, beim
    /// Einschalten nicht lesbar, oder ihr Format verraet nicht, ob sie vollstaendig sind.
    pub von_hand: u32,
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

/// Merkmal einer beim Einschalten nicht lesbaren Datei; `stand` leer: nicht einmal Groesse und Zeit
/// waren bekannt. Nie der Name selbst.
fn merkmal(name: &str, stand: &str) -> String {
    scan::fingerabdruck(&format!("{name}\0{stand}"))
}

/// Lag eine Datei dieses Namens beim Einschalten schon da, ohne dass ihr Inhalt lesbar war?
fn ungeklaert(ausgang: &Ausgang, name: &str, stand: &str) -> bool {
    ausgang.ungelesen.contains(&merkmal(name, stand))
        || ausgang.ungelesen.contains(&merkmal(name, ""))
}

/// Auftrag der Bestandserfassung beim Einschalten, je Quelle.
fn einrichten(id: &str) -> String {
    format!("automatik-einrichten-{id}")
}

/// Was beim Einschalten schon im Ordner liegt, gemessen am Inhalt.
fn ausgangsbestand(job: &Auftrag, q: &Quelle) -> Result<Ausgang> {
    let mut ausgang = Ausgang::default();
    let eintraege = scan::eintraege(q)?;
    let gesamt = eintraege.len();
    for (i, e) in eintraege.iter().enumerate() {
        if e.unbekannt {
            ausgang.ungelesen.insert(merkmal(&e.name, ""));
            continue;
        }
        let sha = scan::pruefsumme(job, Path::new(&e.pfad), i, gesamt);
        job.pruefen()?;
        match sha {
            Ok(sha) => drop(ausgang.inhalte.insert(sha)),
            Err(_) => drop(ausgang.ungelesen.insert(merkmal(&e.name, &e.stand()))),
        }
    }
    Ok(ausgang)
}

/// Schaltet die Automatik einer Quelle. Beim Einschalten gilt der Bestand als bekannt, ausser
/// `bestand_laden`; `bestaetigt` ist die einmalige Bestaetigung fuer alle kuenftigen Aufnahmen.
pub fn automatik_setzen(
    store: &MeetingStore,
    id: &str,
    an: bool,
    bestand_laden: bool,
    bestaetigt: bool,
    app: Option<AppHandle>,
) -> Result<Quelle> {
    super::abbrechen(AUFTRAG);
    if !an {
        super::abbrechen(&einrichten(id));
    }
    let vorher = storage::eine(&storage::verbindung(store)?, id)?;
    let quelle = if !an {
        storage::schalten(store, &vorher, None)?
    } else if !bestaetigt {
        return Err("einwilligung_fehlt".into());
    } else {
        let job = Auftrag::neu(einrichten(id), app)?;
        // Vor der Transaktion: das Messen vieler Aufnahmen kann dauern.
        let ausgang = if bestand_laden {
            Ausgang::default()
        } else {
            ausgangsbestand(&job, &vorher)?
        };
        let jetzt = chrono::Utc::now().timestamp_millis();
        job.uebergeben(|| storage::schalten(store, &vorher, Some((&ausgang, jetzt))))?
    };
    if let Ok(mut a) = ANZEIGE.lock() {
        a.remove(id);
    }
    Ok(quelle)
}

/// So lange muss eine fertig geschriebene Aufnahme unveraendert liegen.
const RUHE: Duration = Duration::from_secs(30);
/// Danach gilt eine unfertige oder unlesbare Aufnahme als Fehler.
const RUHE_UNGEWISS: Duration = Duration::from_secs(120);
/// So oft wird jeder bekannte Inhalt erneut gemessen: Name, Groesse und Zeit belegen nichts.
const NACHPRUEFEN: Duration = Duration::from_secs(6 * 60 * 60);
/// So viel misst ein Takt je Ordner; mindestens eine Aufnahme.
const BUDGET: u64 = 256 * 1024 * 1024;

/// Gedaechtnis zwischen zwei Takten. Nur im Arbeitsspeicher: nach einem Neustart misst die
/// Automatik jeden Inhalt neu.
pub struct Automatik {
    gesehen: HashMap<(String, String), Datei>,
    pub(super) ruhe: Duration,
    pub(super) ruhe_ungewiss: Duration,
    pub(super) nachpruefen: Duration,
    pub(super) budget: u64,
}

impl Default for Automatik {
    fn default() -> Self {
        Self {
            gesehen: HashMap::new(),
            ruhe: RUHE,
            ruhe_ungewiss: RUHE_UNGEWISS,
            nachpruefen: NACHPRUEFEN,
            budget: BUDGET,
        }
    }
}

struct Datei {
    stand: String,
    seit: Instant,
    /// Zuletzt gemessener Inhalt.
    sha: Option<(String, Instant)>,
    fehlschlag: Option<Instant>,
    urteil: Urteil,
}

#[derive(Clone, Copy, PartialEq)]
enum Urteil {
    Offen,
    /// Ausgangsbestand, importiert oder geloescht.
    Bekannt,
    /// Vielleicht schon vorhanden oder beim Einschalten nicht lesbar: der Nutzer entscheidet.
    Verdacht,
}

impl Datei {
    fn neu(stand: String) -> Self {
        Self {
            stand,
            seit: Instant::now(),
            sha: None,
            fehlschlag: None,
            urteil: Urteil::Offen,
        }
    }

    fn gemessen(&mut self, sha: String) {
        if self.sha.as_ref().is_some_and(|(alt, _)| *alt != sha) {
            self.urteil = Urteil::Offen;
        }
        self.sha = Some((sha, Instant::now()));
        self.fehlschlag = None;
    }
}

impl Automatik {
    /// Ein Takt ueber alle automatischen Quellen. `belegt` nennt Ordner, um die sich schon ein
    /// Ablauf kuemmert. Liefert die neuen Gespraeche.
    pub fn takt(
        &mut self,
        store: &MeetingStore,
        app: Option<&AppHandle>,
        belegt: &dyn Fn(&Path) -> bool,
    ) -> Result<Vec<String>> {
        // Ab hier abbrechbar, auch waehrend nur aufgelistet wird.
        let job = match Auftrag::neu(AUFTRAG.into(), app.cloned()) {
            Err(e) if e == "beschaeftigt" => return Ok(Vec::new()),
            job => job?,
        };
        let quellen: Vec<Quelle> = storage::liste(store)?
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
                self.quelle(store, &job, q, &mut neu)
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
        store: &MeetingStore,
        job: &Auftrag,
        q: &Quelle,
        neu: &mut Vec<String>,
    ) -> Result<()> {
        job.pruefen()?;
        let eintraege = scan::eintraege(q)?;
        let ausgang = storage::ausgang(store, &q.id)?;
        let da: HashSet<&str> = eintraege.iter().map(|e| e.name.as_str()).collect();
        self.gesehen
            .retain(|(id, name), _| *id != q.id || da.contains(name.as_str()));
        let (mut nur_online, mut nicht_lesbar, mut von_hand) = (0, 0, 0);
        let mut ruhend = Vec::new();
        for e in &eintraege {
            if e.unbekannt {
                nicht_lesbar += 1;
                continue;
            }
            let stand = e.stand();
            let datei = self.gesehen.entry((q.id.clone(), e.name.clone()));
            if e.nur_online {
                let bekannt = matches!(&datei, Entry::Occupied(d)
                    if d.get().stand == stand && d.get().urteil == Urteil::Bekannt)
                    || ungeklaert(&ausgang, &e.name, &stand);
                nur_online += u32::from(!bekannt);
                continue;
            }
            let datei = datei.or_insert_with(|| Datei::neu(String::new()));
            if datei.stand != stand {
                *datei = Datei::neu(stand);
            } else if datei.seit.elapsed() >= self.ruhe {
                ruhend.push(e);
            }
        }
        self.messen(job, q, &ruhend)?;

        let mut belegt = None;
        let mut kandidaten = Vec::new();
        for e in ruhend {
            let Some(datei) = self.gesehen.get_mut(&(q.id.clone(), e.name.clone())) else {
                continue;
            };
            let ungewiss = datei.seit.elapsed() >= self.ruhe_ungewiss;
            let Some((sha, _)) = &datei.sha else {
                nicht_lesbar += u32::from(datei.fehlschlag.is_some() && ungewiss);
                continue;
            };
            if datei.urteil != Urteil::Bekannt {
                if belegt.is_none() {
                    belegt = Some(scan::belegt(store)?);
                }
                if ausgang.inhalte.contains(sha) || belegt.as_ref().is_some_and(|b| b.contains(sha))
                {
                    datei.urteil = Urteil::Bekannt;
                } else if ungeklaert(&ausgang, &e.name, &datei.stand) {
                    // Ob das noch die Datei von damals ist, laesst sich nicht belegen.
                    datei.urteil = Urteil::Verdacht;
                }
            }
            match datei.urteil {
                Urteil::Bekannt => continue,
                Urteil::Verdacht => {
                    von_hand += 1;
                    continue;
                }
                Urteil::Offen => {}
            }
            match scan::vollstaendig(Path::new(&e.pfad)) {
                Ok(Some(true)) => kandidaten.push((e.pfad.clone(), sha.clone())),
                Ok(None) => von_hand += 1,
                Err(code) if code == "nur_online" => nur_online += 1,
                Ok(Some(false)) | Err(_) => nicht_lesbar += u32::from(ungewiss),
            }
        }
        anzeigen(&q.id, |s| {
            s.nur_online = nur_online;
            s.nicht_lesbar = nicht_lesbar;
            s.von_hand = von_hand;
        });
        if kandidaten.is_empty() {
            return Ok(());
        }
        let verdacht = job.ausfuehren(|| Self::laden(store, job, q, kandidaten, neu))?;
        for ((id, _), datei) in &mut self.gesehen {
            let sha = datei.sha.as_ref().map(|(sha, _)| sha);
            if *id == q.id && sha.is_some_and(|sha| verdacht.contains(sha)) {
                datei.urteil = Urteil::Verdacht;
            }
        }
        anzeigen(&q.id, |s| s.von_hand += verdacht.len() as u32);
        Ok(())
    }

    /// Misst Inhalte im Rahmen des Budgets: zuerst ungemessene (die neuesten voran), dann die,
    /// deren Messung am laengsten her ist.
    fn messen(&mut self, job: &Auftrag, q: &Quelle, ruhend: &[&scan::Eintrag]) -> Result<()> {
        let mut faellig: Vec<_> = ruhend
            .iter()
            .filter_map(|e| {
                let datei = self.gesehen.get(&(q.id.clone(), e.name.clone()))?;
                let gemessen = datei.sha.as_ref().map(|(_, wann)| *wann);
                let faellig = match (datei.fehlschlag, gemessen) {
                    (Some(wann), _) => wann.elapsed() >= self.ruhe_ungewiss,
                    (None, Some(wann)) => wann.elapsed() >= self.nachpruefen,
                    (None, None) => true,
                };
                faellig.then_some((gemessen, std::cmp::Reverse(e.zeit), *e))
            })
            .collect();
        faellig.sort_by_key(|(gemessen, zeit, _)| (*gemessen, *zeit));
        let gesamt = faellig.len();
        let mut verbraucht = 0;
        for (i, (_, _, e)) in faellig.into_iter().enumerate() {
            if verbraucht > 0 && verbraucht + e.groesse > self.budget {
                break;
            }
            let sha = scan::pruefsumme(job, Path::new(&e.pfad), i, gesamt);
            job.pruefen()?;
            let Some(datei) = self.gesehen.get_mut(&(q.id.clone(), e.name.clone())) else {
                continue;
            };
            let Ok(sha) = sha else {
                datei.fehlschlag = Some(Instant::now());
                continue;
            };
            verbraucht += e.groesse;
            datei.gemessen(sha);
        }
        Ok(())
    }

    /// Laedt die Kandidaten, die auch der volle Abgleich fuer neu haelt. Liefert die Inhalte, die
    /// vielleicht schon vorhanden sind.
    fn laden(
        store: &MeetingStore,
        job: &Auftrag,
        q: &Quelle,
        kandidaten: Vec<(String, String)>,
        neu: &mut Vec<String>,
    ) -> Result<HashSet<String>> {
        let bestaetigt_ms = q.dauerbestaetigt_ms.ok_or("einwilligung_fehlt")?;
        let pfade = kandidaten
            .iter()
            .map(|(pfad, _)| (pfad.clone(), Some(q.id.clone())))
            .collect();
        let gemessen: HashMap<_, _> = kandidaten.into_iter().collect();
        let mut verdacht = HashSet::new();
        let mut fehler = None;
        for a in scan::bestand(store, job, pfade)? {
            job.pruefen()?;
            // Seit der Pruefung auf Vollstaendigkeit veraendert: der naechste Takt.
            let Some(sha) = a
                .sha256
                .clone()
                .filter(|s| gemessen.get(&a.pfad) == Some(s))
            else {
                continue;
            };
            match a.zustand {
                Zustand::Neu => {}
                Zustand::VermutlichVorhanden => {
                    verdacht.insert(sha);
                    continue;
                }
                _ => continue,
            }
            let bestaetigung = Ordnerbestaetigung {
                quelle_id: q.id.clone(),
                quelle_name: q.name.clone(),
                bestaetigt_ms,
            };
            let eine = vec![Neu {
                aufnahme: a,
                projekt: q.projekt_id.clone(),
                metadaten: Some(serde_json::json!({ EINWILLIGUNG: bestaetigung })),
            }];
            match transfer::laden(store, job, eine, false, bestaetigt_ms / 1000, &|tx| {
                storage::freigegeben(tx, q)
            }) {
                Ok(ids) => {
                    anzeigen(&q.id, |s| s.geladen += ids.len() as u32);
                    neu.extend(ids);
                }
                Err(e) if e == "abgebrochen" || e == "ausgeschaltet" => return Err(e),
                // Ohne das vorgesehene Projekt wird nichts geladen, bis der Nutzer eines waehlt.
                Err(e) if e == "projekt_fehlt" => return Err(e),
                // Eine schlechte Datei haelt die anderen nicht auf.
                Err(e) => fehler = Some(e),
            }
        }
        fehler.map_or(Ok(verdacht), Err)
    }
}
