use super::storage::{self, Hash};
use super::{media, Aufnahme, Auftrag, MeetingStore, Quelle, Result, Zeitquelle, Zustand};
use crate::ablage::eintrag::{self, OeffnenArt, OeffnenFehler, Ordner, Roh, Urteil};
use crate::managers::workflows::trigger::folder::{self, EntryState, HashGrenzen, Seen};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::ops::ControlFlow;
use std::path::{Component, Path};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) type Kandidat = (String, Option<String>);
const STABIL_MS: i64 = 2_000;

pub(super) fn absolut(p: &Path) -> bool {
    p.is_absolute()
        && !p.components().any(|c| matches!(c, Component::ParentDir))
        && !p.as_os_str().to_string_lossy().contains('\0')
}

fn fehler(e: OeffnenFehler) -> String {
    match e {
        OeffnenFehler::Urteil(Urteil::NurOnline) => "nur_online",
        OeffnenFehler::Io(e) if eintrag::ist_abruf_gesperrt(&e) => "nur_online",
        _ => "nicht_lesbar",
    }
    .into()
}

pub(super) fn verzeichnis(p: &Path) -> Result<Arc<Ordner>> {
    if !absolut(p) {
        return Err("pfad_ungueltig".into());
    }
    let mut teile = p.components();
    let mut wurzel = std::path::PathBuf::new();
    if let Some(Component::Prefix(prefix)) = teile.clone().next() {
        if !matches!(
            prefix.kind(),
            std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)
        ) {
            return Err("pfad_ungueltig".into());
        }
        wurzel.push(prefix.as_os_str());
        teile.next();
    }
    if !matches!(teile.next(), Some(Component::RootDir)) {
        return Err("pfad_ungueltig".into());
    }
    wurzel.push(std::path::MAIN_SEPARATOR_STR);
    Ordner::kette(
        &wurzel,
        teile.map(|c| c.as_os_str()),
        eintrag::reparse_urteil,
    )
    .map_err(fehler)
}

fn format(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        crate::media::MEDIA_EXTENSIONS
            .iter()
            .any(|f| f.eq_ignore_ascii_case(e))
    })
}

pub(super) fn ordner(quellen: &[Quelle], job: &Auftrag) -> Result<Vec<Kandidat>> {
    let mut liste = Vec::new();
    for q in quellen {
        job.pruefen()?;
        let ab = liste.len();
        let dir = verzeichnis(Path::new(&q.pfad))?;
        let mut anzahl = 0;
        let fertig = dir
            .auflisten(|e| {
                anzahl += 1;
                if job.abgebrochen() || anzahl > folder::MAX_VERZEICHNIS {
                    return ControlFlow::Break(());
                }
                if let Some(name) = e.name.to_str() {
                    if !folder::is_ignored_name(name)
                        && format(Path::new(name))
                        && e.roh.is_none_or(|r| r.ist_datei())
                    {
                        liste.push((
                            dir.pfad().join(name).to_string_lossy().into_owned(),
                            Some(q.id.clone()),
                        ));
                    }
                }
                ControlFlow::Continue(())
            })
            .map_err(fehler)?;
        job.pruefen()?;
        if !fertig {
            return Err("ordner_zu_gross".into());
        }
        liste[ab..].sort_by(|a, b| a.0.cmp(&b.0));
    }
    Ok(liste)
}

/// Eine Aufnahme im Ordner, nur aus dem Verzeichniseintrag (kein Lesezugriff, kein Abruf).
pub(super) struct Eintrag {
    pub name: String,
    pub pfad: String,
    pub groesse: u64,
    pub zeit: i64,
    pub nur_online: bool,
}

pub(super) fn eintraege(q: &Quelle) -> Result<Vec<Eintrag>> {
    let dir = verzeichnis(Path::new(&q.pfad))?;
    let mut liste = Vec::new();
    let mut anzahl = 0;
    let fertig = dir
        .auflisten(|e| {
            anzahl += 1;
            if anzahl > folder::MAX_VERZEICHNIS {
                return ControlFlow::Break(());
            }
            let Some(name) = e.name.to_str() else {
                return ControlFlow::Continue(());
            };
            if folder::is_ignored_name(name) || !format(Path::new(name)) {
                return ControlFlow::Continue(());
            }
            let pfad = dir.pfad().join(name);
            if let Some(r) = e.roh.or_else(|| eintrag::roh(&pfad).ok()) {
                if r.ist_datei() {
                    liste.push(Eintrag {
                        name: name.to_string(),
                        pfad: pfad.to_string_lossy().into_owned(),
                        groesse: r.groesse,
                        zeit: r.zeit,
                        nur_online: folder::entry_state(&r) == EntryState::CloudOnly,
                    });
                }
            }
            ControlFlow::Continue(())
        })
        .map_err(fehler)?;
    if !fertig {
        return Err("ordner_zu_gross".into());
    }
    Ok(liste)
}

fn eltern(p: &Path) -> Result<Arc<Ordner>> {
    if !format(p) || p.file_name().is_none() || !absolut(p) {
        return Err("nicht_lesbar".into());
    }
    verzeichnis(p.parent().ok_or("pfad_ungueltig")?)
}

fn eintrag_roh(p: &Path) -> Result<Roh> {
    let _dir = eltern(p)?;
    eintrag::roh(p).map_err(|e| fehler(OeffnenFehler::Io(e)))
}

pub(super) fn roh(p: &Path) -> Result<Roh> {
    let r = eintrag_roh(p)?;
    match folder::entry_state(&r) {
        EntryState::CloudOnly => Err("nur_online".into()),
        EntryState::Local if r.nlink == 1 => Ok(r),
        _ => Err("nicht_lesbar".into()),
    }
}

fn art() -> OeffnenArt {
    OeffnenArt {
        folgen: false,
        teilen: 1 | 4,
    }
}

fn kennung(p: &Path) -> Result<(u64, u64)> {
    eltern(p)?
        .kennung(p.file_name().ok_or("nicht_lesbar")?, art())
        .map_err(fehler)
}

pub(super) fn oeffnen(p: &Path) -> Result<File> {
    roh(p)?;
    eltern(p)?
        .datei_oeffnen(
            p.file_name().ok_or("nicht_lesbar")?,
            art(),
            eintrag::reparse_urteil,
        )
        .map_err(fehler)
}

pub(super) fn hash(p: &Path, r: Roh, abbruch: &dyn Fn() -> bool) -> Result<String> {
    if roh(p)? != r {
        return Err("nicht_lesbar".into());
    }
    let id = kennung(p)?;
    let dir = eltern(p)?;
    let grenzen = HashGrenzen {
        max_bytes: folder::MAX_HASH_BYTES,
        frist: folder::HASH_FRIST,
        abbruch,
    };
    let h = folder::hash_in(&dir, p.file_name().ok_or("nicht_lesbar")?, &grenzen);
    // Auch nach einem Fehler die aktuelle Platzhalter-Eigenschaft auswerten.
    if roh(p)? != r {
        return Err("nicht_lesbar".into());
    }
    let h = h.map_err(|e| fehler(OeffnenFehler::Io(e)))?;
    if h.id != id || h.id != kennung(p)? || h.size != r.groesse || h.mtime_ms != r.zeit {
        return Err("nicht_lesbar".into());
    }
    Ok(h.hash)
}

struct Alt {
    id: String,
    titel: String,
    pfad: String,
    dauer: Option<u64>,
    zustand: Zustand,
}

fn alt(store: &MeetingStore) -> Result<Vec<Alt>> {
    let conn = store.get_connection().map_err(|_| "datenbank")?;
    let mut stmt = conn.prepare(
        "WITH quellen AS (
             SELECT id AS meeting_id, source_path, duration_ms, -1 AS teil FROM meetings
             WHERE source_path IS NOT NULL
             UNION ALL
             SELECT meeting_id, source_path, duration_ms, part_index FROM meeting_parts
             WHERE source_path IS NOT NULL
         )
         SELECT m.id, m.title, p.source_path, p.duration_ms,
                m.deleted_at IS NOT NULL, q.meeting_id IS NOT NULL
         FROM quellen p JOIN meetings m ON p.meeting_id = m.id
         LEFT JOIN import_queue q ON q.meeting_id = m.id
         ORDER BY m.deleted_at IS NOT NULL, q.meeting_id IS NOT NULL, m.created_at, m.id, p.teil DESC"
    ).map_err(|_| "datenbank")?;
    let rows = stmt
        .query_map([], |row| {
            Ok(Alt {
                id: row.get(0)?,
                titel: row.get(1)?,
                pfad: row.get(2)?,
                dauer: row
                    .get::<_, Option<i64>>(3)?
                    .and_then(|d| u64::try_from(d).ok()),
                zustand: if row.get::<_, bool>(4)? {
                    Zustand::Papierkorb
                } else if row.get::<_, bool>(5)? {
                    Zustand::InWarteschlange
                } else {
                    Zustand::Vorhanden
                },
            })
        })
        .map_err(|_| "datenbank")?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| "datenbank".into())
}

fn name(p: &str) -> String {
    Path::new(p)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .into()
}

fn neu(pfad: String, quelle_id: Option<String>) -> Aufnahme {
    Aufnahme {
        name: name(&pfad),
        pfad,
        quelle_id,
        groesse: None,
        beginn_ms: None,
        zeitquelle: None,
        dauer_ms: None,
        sha256: None,
        zustand: Zustand::NichtLesbar,
        meeting_id: None,
        titel: None,
    }
}

fn identifizieren(a: &mut Aufnahme, alt: &Alt, zustand: Zustand) {
    a.zustand = zustand;
    a.meeting_id = Some(alt.id.clone());
    a.titel = Some(alt.titel.clone());
}

fn beurteilen(a: &mut Aufnahme, index: &HashMap<&str, &Alt>, ohne: &[&Alt]) {
    if let Some(alt) = a.sha256.as_deref().and_then(|h| index.get(h)) {
        identifizieren(a, alt, alt.zustand);
    } else if a.dauer_ms.is_some() && !a.name.is_empty() {
        if let Some(alt) = ohne
            .iter()
            .find(|alt| alt.dauer == a.dauer_ms && name(&alt.pfad) == a.name)
        {
            identifizieren(a, alt, Zustand::VermutlichVorhanden);
        }
    }
}

pub(super) fn messen(
    job: &Auftrag,
    pfad: &Path,
    r: Roh,
    fertig: usize,
    gesamt: usize,
) -> Result<String> {
    let n = Cell::new(0);
    hash(pfad, r, &|| {
        let block = n.get();
        if block % 16 == 0 {
            job.melden("hash", fertig, gesamt, block);
        }
        n.set(block + 1);
        job.abgebrochen()
    })
}

fn lesen(
    a: &mut Aufnahme,
    job: &Auftrag,
    vor: &Result<Roh>,
    vergangen: Duration,
    fertig: usize,
    gesamt: usize,
) -> Result<()> {
    let p = Path::new(&a.pfad);
    let r = eintrag_roh(p)?;
    a.groesse = Some(r.groesse);
    a.beginn_ms = Some(r.zeit);
    a.zeitquelle = Some(Zeitquelle::Aenderungszeit);
    if folder::entry_state(&r) == EntryState::CloudOnly {
        return Err("nur_online".into());
    }
    if !stabil(vor, r, vergangen) {
        return Err("nicht_lesbar".into());
    }
    let _sperre = eintrag::abruf_sperren();
    if _sperre.fehlt() {
        return Err("nicht_lesbar".into());
    }
    let sha = messen(job, p, r, fertig, gesamt)?;
    let mut f = oeffnen(p)?;
    let (zeit, dauer) = media::lesen(&mut f);
    if roh(p)? != r || eintrag::datei_id(&f, p).map_err(|_| "nicht_lesbar")? != kennung(p)? {
        return Err("nicht_lesbar".into());
    }
    if let Some(ms) = zeit {
        a.beginn_ms = Some(ms);
        a.zeitquelle = Some(Zeitquelle::Metadaten);
    }
    a.dauer_ms = dauer;
    a.zustand = Zustand::Neu;
    a.sha256 = Some(sha);
    Ok(())
}

pub(super) fn bestand(
    dir: &Path,
    store: &MeetingStore,
    job: &Auftrag,
    kandidaten: Vec<Kandidat>,
) -> Result<Vec<Aufnahme>> {
    let mut cache = storage::cache(dir)?;
    let alt = alt(store)?;
    let mut pfade = HashSet::new();
    let kandidaten: Vec<_> = kandidaten
        .into_iter()
        .filter(|(p, _)| pfade.insert(p.clone()))
        .collect();
    let mut beobachtet = HashMap::new();
    let gesamt = kandidaten.len() + alt.len();
    job.melden("bestand", 0, gesamt, 0);
    let mut offen = alt
        .iter()
        .filter(|a| !cache.eintraege.contains_key(&a.pfad))
        .map(|a| a.pfad.clone())
        .collect::<HashSet<_>>();
    for p in kandidaten.iter().map(|k| &k.0).chain(offen.iter()) {
        job.pruefen()?;
        if !beobachtet.contains_key(p) {
            beobachtet.insert(p.clone(), roh(Path::new(p)));
        }
    }
    let seit = Instant::now();
    if beobachtet.values().any(|r| r.is_ok()) {
        while seit.elapsed() < Duration::from_millis(STABIL_MS as u64) {
            job.pruefen()?;
            std::thread::sleep(Duration::from_millis(40));
        }
    }
    let mut geaendert = false;
    let mut ausgabe = Vec::new();
    let mut gesehen = HashSet::new();
    for (i, (pfad, quelle)) in kandidaten.into_iter().enumerate() {
        job.pruefen()?;
        let mut a = neu(pfad, quelle);
        let vor = &beobachtet[&a.pfad];
        if let Err(code) = lesen(&mut a, job, vor, seit.elapsed(), i, gesamt) {
            if code == "nur_online" {
                a.zustand = Zustand::NurOnline;
            }
        }
        if offen.remove(&a.pfad) {
            if let (Ok(r), Some(sha256)) = (vor, &a.sha256) {
                cache.eintraege.insert(
                    a.pfad.clone(),
                    Hash {
                        sha256: sha256.clone(),
                        original: a.pfad.clone(),
                        groesse: r.groesse,
                        zeit: r.zeit,
                        dauer_ms: a.dauer_ms,
                    },
                );
                geaendert = true;
            }
        }
        if a.sha256.as_ref().is_none_or(|s| gesehen.insert(s.clone())) {
            ausgabe.push(a);
        }
        job.melden("bestand", i + 1, gesamt, 0);
    }
    for (i, a) in alt.iter().enumerate() {
        job.pruefen()?;
        let p = Path::new(&a.pfad);
        if offen.remove(&a.pfad) {
            if let Ok(r) = roh(p) {
                if stabil(&beobachtet[&a.pfad], r, seit.elapsed()) {
                    if let Ok(sha256) = messen(job, p, r, gesamt - alt.len() + i, gesamt) {
                        cache.eintraege.insert(
                            a.pfad.clone(),
                            Hash {
                                sha256,
                                original: a.pfad.clone(),
                                groesse: r.groesse,
                                zeit: r.zeit,
                                dauer_ms: a.dauer,
                            },
                        );
                        geaendert = true;
                    }
                }
            }
        }
        job.melden("bestand", gesamt - alt.len() + i + 1, gesamt, 0);
    }
    job.pruefen()?;
    let mut index = HashMap::new();
    let mut ohne = Vec::new();
    for a in &alt {
        if let Some(h) = cache.eintraege.get(&a.pfad) {
            index.entry(h.sha256.as_str()).or_insert(a);
        } else {
            ohne.push(a);
        }
    }
    for a in &mut ausgabe {
        if a.zustand == Zustand::Neu {
            beurteilen(a, &index, &ohne);
        }
    }
    if geaendert {
        storage::cache_schreiben(dir, &cache)?;
    }
    Ok(ausgabe)
}

fn stabil(vor: &Result<Roh>, jetzt: Roh, vergangen: Duration) -> bool {
    let Ok(vor) = vor else { return false };
    let seen = Seen {
        size: vor.groesse,
        mtime_ms: vor.zeit,
        since_ms: 0,
        observations: 2,
    };
    *vor == jetzt && seen.is_stable(vergangen.as_millis() as i64, STABIL_MS)
}
