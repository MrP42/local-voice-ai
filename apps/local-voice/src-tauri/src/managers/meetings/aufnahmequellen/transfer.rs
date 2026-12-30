use super::storage::{self, Hash};
use super::{scan, Aufnahme, Auftrag, Auswahl, MeetingStore, Result, Zustand};
use crate::ablage::eintrag;
use crate::managers::meetings::{metadata::MetadataEdit, parts, queue};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::Path;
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
    for a in scan::bestand(dir, store, job, kandidaten)? {
        if a.zustand == Zustand::Neu {
            let projekt = a
                .quelle_id
                .as_ref()
                .and_then(|id| projekte.get(id))
                .cloned()
                .flatten();
            neu.push((a, projekt));
        }
    }
    laden(dir, store, job, neu, false, chrono::Utc::now().timestamp())
}

pub fn auswahl(
    dir: &Path,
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
    let liste = scan::bestand(dir, store, job, kandidaten)?;
    if liste.len() != erwartet.len() {
        return Err("auswahl_ungueltig".into());
    }
    for a in &liste {
        if a.zustand != Zustand::Neu || a.sha256.as_ref() != erwartet.get(&a.pfad) {
            return Err("bestand_geaendert".into());
        }
    }
    laden(
        dir,
        store,
        job,
        liste.into_iter().map(|a| (a, projekt_id.clone())).collect(),
        zusammen,
        chrono::Utc::now().timestamp(),
    )
}

struct Vorlage {
    datei: TempPath,
    pfad: String,
    titel: String,
    edit: MetadataEdit,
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
        .prefix("meeting-import-")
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

pub(super) fn laden(
    dir: &Path,
    store: &MeetingStore,
    job: &Auftrag,
    mut neu: Vec<(Aufnahme, Option<String>)>,
    zusammen: bool,
    consent_at: i64,
) -> Result<Vec<String>> {
    if neu.is_empty() {
        return Ok(Vec::new());
    }
    neu.sort_by(|(a, _), (b, _)| {
        a.beginn_ms
            .cmp(&b.beginn_ms)
            .then_with(|| a.pfad.cmp(&b.pfad))
    });
    let projekte = neu
        .iter()
        .filter_map(|(_, id)| id.as_ref())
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
    scan::verzeichnis(dir)?;
    let mut cache = storage::cache(dir)?;
    let gesamt = neu.len();
    let mut vorlagen = Vec::with_capacity(gesamt);
    for (i, (a, projekt)) in neu.into_iter().enumerate() {
        job.pruefen()?;
        let zeit = a.beginn_ms.ok_or("zeit_ungueltig")?;
        let started_at = zeit.div_euclid(1000);
        if !(0..=super::super::metadata::MAX_STARTED_AT).contains(&started_at) {
            return Err("zeit_ungueltig".into());
        }
        let datei = kopie(dir, job, &a, i, gesamt)?;
        let pfad = datei.to_str().ok_or("kopie")?.to_owned();
        let titel = queue::title_from_path(Path::new(&a.pfad))
            .chars()
            .take(super::super::metadata::TITLE_MAX_CHARS)
            .collect();
        cache.eintraege.insert(
            pfad.clone(),
            Hash {
                sha256: a.sha256.ok_or("bestand_geaendert")?,
                original: a.pfad,
                groesse: a.groesse.ok_or("bestand_geaendert")?,
                zeit,
                dauer_ms: a.dauer_ms,
            },
        );
        vorlagen.push(Vorlage {
            datei,
            pfad,
            titel,
            edit: MetadataEdit {
                started_at: Some(started_at),
                folder_ids: projekt.map(|id| vec![id]),
                ..Default::default()
            },
        });
        job.melden("kopie", i + 1, gesamt, 0);
    }
    job.pruefen()?;
    storage::cache_schreiben(dir, &cache)?;
    job.pruefen()?;
    // Ab dem ersten Einreihen die Gruppe zu Ende vormerken. Ein Abbruch
    // waehrend der Hash- und Kopierphase erzeugt keine Besprechungen.
    let consent_at = Some(consent_at);
    let einreihen = |v: Vorlage| {
        let m = store
            .queue_enqueue(&v.titel, &v.pfad, consent_at)
            .map_err(|_| "warteschlange")?;
        v.datei.keep().map_err(|_| "kopie")?;
        store
            .update_metadata(&m.id, &v.edit)
            .map_err(|_| "metadaten")?;
        Ok::<_, String>(m)
    };
    if !zusammen {
        return vorlagen
            .into_iter()
            .map(|v| einreihen(v).map(|m| m.id))
            .collect();
    }
    let mut folge = vorlagen.into_iter();
    let ziel = einreihen(folge.next().ok_or("auswahl_ungueltig")?)?.id;
    let teile =
        parts::enqueue_appended(store, &ziel, folge.collect(), einreihen).map_err(|_| "gruppe")?;
    let mut ids = vec![ziel];
    ids.extend(teile);
    Ok(ids)
}
