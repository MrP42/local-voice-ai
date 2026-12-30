use super::storage::{self, Hash};
use super::{loeschen, scan, Aufnahme, Auftrag, Auswahl, MeetingStore, Result, Zustand};
use crate::ablage::eintrag;
use crate::managers::meetings::{parts, queue, queue_store::ImportVorlage};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::MutexGuard;
use tempfile::TempPath;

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

/// Dauerhaft abgelegte Kopien. Sie verschwinden wieder, solange die Datenbank sie nicht kennt.
#[derive(Default)]
struct Kopien(Vec<PathBuf>);

impl Drop for Kopien {
    fn drop(&mut self) {
        for p in &self.0 {
            let _ = std::fs::remove_file(p);
        }
    }
}

// Die bestehende Warteschlange oeffnet source_path erst bei Ausfuehrung.
// Ein lokaler, verifizierter Schnappschuss entkoppelt sie vom Sync-Ordner.
// Bis zur Uebergabe entfernt TempPath die Kopie bei jedem Fehler.
fn kopie(
    dir: &Path,
    job: &Auftrag,
    a: &Aufnahme,
    fertig: usize,
    gesamt: usize,
) -> Result<TempPath> {
    let p = Path::new(&a.pfad);
    let ext = p
        .extension()
        .and_then(|x| x.to_str())
        .ok_or("nicht_lesbar")?;
    let suffix = format!(".{}", ext.to_ascii_lowercase());
    let mut tmp = tempfile::Builder::new()
        .prefix(loeschen::PRAEFIX)
        .suffix(&suffix)
        .tempfile_in(dir)
        .map_err(|_| "kopie")?;
    let _sperre = eintrag::abruf_sperren();
    if _sperre.fehlt() {
        return Err("nicht_lesbar".into());
    }
    let r = scan::roh(p)?;
    let mut f = scan::oeffnen(p)?;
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
        tmp.write_all(&buf[..n]).map_err(|_| "kopie")?;
        block += 1;
        if block % 16 == 0 {
            job.melden("kopie", fertig, gesamt, block);
        }
    }
    if gelesen != r.groesse || scan::roh(p)? != r {
        return Err("bestand_geaendert".into());
    }
    tmp.as_file().sync_all().map_err(|_| "kopie")?;
    let datei = tmp.into_temp_path();
    let sha = scan::messen(job, &datei, scan::roh(&datei)?, fertig, gesamt);
    job.pruefen()?;
    let sha = sha?;
    if a.sha256.as_ref() != Some(&sha) {
        return Err("bestand_geaendert".into());
    }
    Ok(datei)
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
    scan::verzeichnis(dir)?;
    let gesamt = neu.len();
    let mut dateien = Vec::with_capacity(gesamt);
    let mut vorlagen = Vec::with_capacity(gesamt);
    let mut hashes = Vec::with_capacity(gesamt);
    for (i, n) in neu.into_iter().enumerate() {
        job.pruefen()?;
        let a = n.aufnahme;
        let zeit = a.beginn_ms.ok_or("zeit_ungueltig")?;
        let started_at = zeit.div_euclid(1000);
        if !(0..=super::super::metadata::MAX_STARTED_AT).contains(&started_at) {
            return Err("zeit_ungueltig".into());
        }
        let datei = kopie(dir, job, &a, i, gesamt)?;
        let pfad = datei.to_str().ok_or("kopie")?.to_owned();
        dateien.push(datei);
        vorlagen.push(ImportVorlage {
            titel: queue::title_from_path(Path::new(&a.pfad))
                .chars()
                .take(super::super::metadata::TITLE_MAX_CHARS)
                .collect(),
            source_path: pfad.clone(),
            started_at,
            projekt_id: n.projekt,
            metadaten: n.metadaten,
        });
        hashes.push((
            pfad,
            Hash {
                sha256: a.sha256.ok_or("bestand_geaendert")?,
                original: a.pfad,
                groesse: a.groesse.ok_or("bestand_geaendert")?,
                zeit,
                dauer_ms: a.dauer_ms,
                vermutet: false,
            },
        ));
        job.melden("kopie", i + 1, gesamt, 0);
    }
    job.pruefen()?;
    // Erst die Dateien, dann der Fingerabdruck, zuletzt die Datenbank: nennt sie ein Gespraech,
    // ist alles andere da. Was ein Abbruch davor liegen laesst, holt `loeschen::aufraeumen`.
    let mut kopien = Kopien::default();
    for datei in dateien {
        kopien.0.push(datei.keep().map_err(|_| "kopie")?);
    }
    storage::cache_aendern(dir, |c| c.eintraege.extend(hashes))?;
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
    kopien.0.clear();
    Ok(ids)
}
