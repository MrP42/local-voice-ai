use super::storage::{self, Hash};
use super::{loeschen, scan, Aufnahme, Auftrag, Auswahl, MeetingStore, Result, Zustand};
use crate::ablage::eintrag;
use crate::managers::meetings::{parts, queue, queue_store::ImportVorlage};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::path::Path;
use std::sync::MutexGuard;
use ulid::Ulid;

pub fn alle(
    dir: &Path,
    store: &MeetingStore,
    job: &Auftrag,
    ids: &[String],
    consent: bool,
) -> Result<Vec<String>> {
    if !consent {
        return Err("einwilligung_fehlt".into());
    }
    let quellen = storage::quellen(dir, ids)?;
    let kandidaten = scan::ordner(&quellen, job)?;
    let projekte = quellen
        .into_iter()
        .map(|q| (q.id, q.projekt_id))
        .collect::<HashMap<_, _>>();
    let mut neu = Vec::new();
    for a in scan::bestand(store, job, kandidaten)? {
        if a.zustand == Zustand::Neu {
            let projekt = a
                .quelle_id
                .as_ref()
                .and_then(|id| projekte.get(id))
                .cloned()
                .flatten();
            neu.push(Neu {
                aufnahme: a,
                projekt,
                metadaten: None,
            });
        }
    }
    laden(
        store,
        job,
        neu,
        false,
        chrono::Utc::now().timestamp(),
        &|| Ok(None),
    )
}

pub fn auswahl(
    store: &MeetingStore,
    job: &Auftrag,
    auswahl: Vec<Auswahl>,
    projekt_id: Option<String>,
    zusammen: bool,
    consent: bool,
) -> Result<Vec<String>> {
    if !consent {
        return Err("einwilligung_fehlt".into());
    }
    if auswahl.is_empty() || (zusammen && !(2..=parts::MAX_PARTS).contains(&auswahl.len())) {
        return Err("auswahl_ungueltig".into());
    }
    let mut erwartet = HashMap::new();
    for a in auswahl {
        if erwartet.insert(a.pfad, a.sha256).is_some() {
            return Err("auswahl_ungueltig".into());
        }
    }
    let mut kandidaten: Vec<_> = erwartet.keys().cloned().map(|pfad| (pfad, None)).collect();
    kandidaten.sort_by(|a, b| a.0.cmp(&b.0));
    let liste = scan::bestand(store, job, kandidaten)?;
    // Gleicher Inhalt an zwei Orten kommt nur einmal zurueck und wird einmal geladen.
    if erwartet.iter().any(|(pfad, sha)| {
        !liste
            .iter()
            .any(|a| a.sha256.as_ref() == Some(sha) || a.pfad == *pfad)
    }) {
        return Err("bestand_geaendert".into());
    }
    for a in &liste {
        // Ein Verdacht sperrt nicht: wer die Aufnahme ausdruecklich waehlt, bekommt sie.
        if !matches!(a.zustand, Zustand::Neu | Zustand::VermutlichVorhanden)
            || a.sha256.as_ref() != erwartet.get(&a.pfad)
        {
            return Err("bestand_geaendert".into());
        }
    }
    let zusammen = zusammen && liste.len() > 1;
    laden(
        store,
        job,
        liste
            .into_iter()
            .map(|a| Neu {
                aufnahme: a,
                projekt: projekt_id.clone(),
                metadaten: None,
            })
            .collect(),
        zusammen,
        chrono::Utc::now().timestamp(),
        &|| Ok(None),
    )
}

/// Eine zu ladende Aufnahme und was ihr Gespraech bekommt.
pub(super) struct Neu {
    pub aufnahme: Aufnahme,
    pub projekt: Option<String>,
    pub metadaten: Option<serde_json::Value>,
}

/// Eingetragene Kopien dieses Imports. Sie verschwinden wieder, solange die Datenbank sie nicht
/// kennt; nach einem Absturz erledigt das `loeschen::aufraeumen` anhand der Eintraege.
struct Kopien<'a> {
    dir: &'a Path,
    pfade: Vec<String>,
}

impl Drop for Kopien<'_> {
    fn drop(&mut self) {
        if !self.pfade.is_empty() {
            let _ = loeschen::verwerfen(self.dir, &self.pfade);
        }
    }
}

// Die bestehende Warteschlange oeffnet source_path erst bei Ausfuehrung.
// Ein lokaler, beim Schreiben gemessener Schnappschuss entkoppelt sie vom Sync-Ordner.
// Erst der Eintrag, dann die Datei: was wir anlegen, ist immer als unseres erkennbar.
fn kopie(
    kopien: &mut Kopien,
    job: &Auftrag,
    a: &Aufnahme,
    fertig: usize,
    gesamt: usize,
) -> Result<String> {
    let p = Path::new(&a.pfad);
    let ext = p
        .extension()
        .and_then(|x| x.to_str())
        .ok_or("nicht_lesbar")?;
    let ziel = kopien.dir.join(loeschen::ORDNER).join(format!(
        "{}.{}",
        Ulid::new(),
        ext.to_ascii_lowercase()
    ));
    let pfad = ziel.to_str().ok_or("kopie")?.to_owned();
    let eintrag = Hash {
        sha256: a.sha256.clone().ok_or("bestand_geaendert")?,
        original: a.pfad.clone(),
        groesse: a.groesse.ok_or("bestand_geaendert")?,
        zeit: a.beginn_ms.ok_or("zeit_ungueltig")?,
        dauer_ms: a.dauer_ms,
        eigen: true,
    };
    storage::cache_aendern(kopien.dir, |c| {
        c.eintraege.insert(pfad.clone(), eintrag);
    })?;
    let mut neu = match File::options().write(true).create_new(true).open(&ziel) {
        Ok(f) => f,
        Err(_) => {
            // Nicht von uns angelegt: den Eintrag zuruecknehmen, ohne eine Datei anzufassen.
            storage::cache_aendern(kopien.dir, |c| {
                c.eintraege.remove(&pfad);
            })?;
            return Err("kopie".into());
        }
    };
    kopien.pfade.push(pfad.clone());
    let _sperre = eintrag::abruf_sperren();
    if _sperre.fehlt() {
        return Err("nicht_lesbar".into());
    }
    let r = scan::roh(p)?;
    let mut f = scan::oeffnen(p)?;
    let mut sha = Sha256::new();
    let mut buf = vec![0; 1024 * 1024];
    let mut gelesen = 0u64;
    let mut block = 0;
    loop {
        job.pruefen()?;
        let n = f.read(&mut buf).map_err(|e| {
            if eintrag::ist_abruf_gesperrt(&e) {
                "nur_online"
            } else {
                "nicht_lesbar"
            }
        })?;
        if n == 0 {
            break;
        }
        gelesen += n as u64;
        if gelesen > r.groesse
            || gelesen > crate::managers::workflows::trigger::folder::MAX_HASH_BYTES
        {
            return Err("bestand_geaendert".into());
        }
        sha.update(&buf[..n]);
        neu.write_all(&buf[..n]).map_err(|_| "kopie")?;
        block += 1;
        if block % 16 == 0 {
            job.melden("kopie", fertig, gesamt, block);
        }
    }
    if gelesen != r.groesse
        || scan::roh(p)? != r
        || a.sha256.as_deref() != Some(format!("{:x}", sha.finalize()).as_str())
    {
        return Err("bestand_geaendert".into());
    }
    neu.sync_all().map_err(|_| "kopie")?;
    Ok(pfad)
}

/// `freigabe` laeuft unmittelbar vor der Uebergabe an die Datenbank; ihre Sperre haelt bis danach.
pub(super) fn laden(
    store: &MeetingStore,
    job: &Auftrag,
    mut neu: Vec<Neu>,
    zusammen: bool,
    consent_at: i64,
    freigabe: &dyn Fn() -> Result<Option<MutexGuard<'static, ()>>>,
) -> Result<Vec<String>> {
    if neu.is_empty() {
        return Ok(Vec::new());
    }
    neu.sort_by(|a, b| {
        let (a, b) = (&a.aufnahme, &b.aufnahme);
        a.beginn_ms
            .cmp(&b.beginn_ms)
            .then_with(|| a.pfad.cmp(&b.pfad))
    });
    let projekte = neu
        .iter()
        .filter_map(|n| n.projekt.as_ref())
        .collect::<HashSet<_>>();
    if !projekte.is_empty() {
        let ordner = store.folders_list().map_err(|_| "datenbank")?;
        if projekte
            .iter()
            .any(|id| !ordner.iter().any(|o| &o.id == *id))
        {
            return Err("projekt_fehlt".into());
        }
    }
    let dir = loeschen::ablage(store)?;
    let privat = dir.join(loeschen::ORDNER);
    if let Err(e) = std::fs::create_dir(&privat) {
        if e.kind() != ErrorKind::AlreadyExists {
            return Err("kopie".into());
        }
    }
    scan::verzeichnis(&privat)?;
    let gesamt = neu.len();
    let mut kopien = Kopien {
        dir,
        pfade: Vec::with_capacity(gesamt),
    };
    let mut vorlagen = Vec::with_capacity(gesamt);
    for (i, n) in neu.into_iter().enumerate() {
        job.pruefen()?;
        let a = n.aufnahme;
        let zeit = a.beginn_ms.ok_or("zeit_ungueltig")?;
        let started_at = zeit.div_euclid(1000);
        if !(0..=super::super::metadata::MAX_STARTED_AT).contains(&started_at) {
            return Err("zeit_ungueltig".into());
        }
        let source_path = kopie(&mut kopien, job, &a, i, gesamt)?;
        vorlagen.push(ImportVorlage {
            titel: queue::title_from_path(Path::new(&a.pfad))
                .chars()
                .take(super::super::metadata::TITLE_MAX_CHARS)
                .collect(),
            source_path,
            started_at,
            projekt_id: n.projekt,
            metadaten: n.metadaten,
        });
        job.melden("kopie", i + 1, gesamt, 0);
    }
    job.pruefen()?;
    let freigegeben = freigabe()?;
    job.pruefen()?;
    // Unter der Tor-Sperre wie `parts::enqueue_appended`. Das Tor selbst hat hier nichts zu
    // entscheiden: Das Ziel entsteht in derselben Transaktion und gehoert zu keiner Planung; vor
    // jedem Modellaufruf wird es ohnehin geprueft.
    let tor = zusammen.then(crate::managers::planning::tor_sperre);
    let ids = store
        .queue_enqueue_all(&vorlagen, consent_at, zusammen)
        .map_err(|e| match e.to_string().as_str() {
            "folder_not_found" => "projekt_fehlt",
            _ => "warteschlange",
        })?;
    drop(tor);
    drop(freigegeben);
    kopien.pfade.clear();
    Ok(ids)
}
