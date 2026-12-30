use super::{scan, Quelle, Result};
use crate::ablage::eintrag::{self, OeffnenArt};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{ErrorKind, Read};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use ulid::Ulid;

const QUELLEN: &str = "meeting-sources.json";
const HASHES: &str = "meeting-source-hashes.json";
const STAND: &str = "meeting-source-auto.json";
static DATEIEN: Mutex<()> = Mutex::new(());
/// Umschalten einer Quelle und Uebergabe der Automatik an die Warteschlange schliessen sich aus:
/// ist „aus“ gespeichert, wird aus dem Ordner nichts mehr eingereiht. Immer vor `DATEIEN`.
static SCHALTER: Mutex<()> = Mutex::new(());

pub(super) fn schalter() -> MutexGuard<'static, ()> {
    SCHALTER.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Einstellungen {
    quellen: Vec<Quelle>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Cache {
    pub eintraege: BTreeMap<String, Hash>,
    /// SHA-256 der Aufnahmen geloeschter Gespraeche, ohne Namen und Pfad. Einziger Zweck: sie
    /// nicht unbemerkt erneut zu importieren.
    #[serde(default)]
    pub geloescht: BTreeSet<String>,
    /// SHA-256 der Quellpfade geloeschter Gespraeche, deren Datei schon beurteilt ist.
    #[serde(default)]
    pub beurteilt: BTreeSet<String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Hash {
    pub sha256: String,
    pub original: String,
    pub groesse: u64,
    pub zeit: i64,
    pub dauer_ms: Option<u64>,
    /// Aus der Zeit vor dem Abgleich, und nicht belegt, dass die Datei seit dem Import dieselbe
    /// ist: nur ein Verdacht.
    #[serde(default)]
    pub vermutet: bool,
}

/// Eine bekannte Datei: Groesse und Zeit, dazu ihre Kennung im Dateisystem.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Marke {
    pub stand: String,
    pub kennung: Option<(u64, u64)>,
}

/// Stand der Automatik (K2): je Quelle die Marken der bekannten Dateien (unter dem SHA-256 des
/// Namens, nie dem Namen selbst), dazu die Inhalte, die nie wieder von selbst geladen werden.
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Stand {
    pub quellen: BTreeMap<String, BTreeMap<String, Marke>>,
    pub erledigt: BTreeSet<String>,
}

fn lesen<T: Default + for<'a> Deserialize<'a>>(datei: &Path) -> Result<T> {
    let _sperre = eintrag::abruf_sperren();
    if _sperre.fehlt() {
        return Err("json_lesen".into());
    }
    let ordner = scan::verzeichnis(datei.parent().ok_or("json_lesen")?)?;
    let roh = match eintrag::roh(datei) {
        Ok(roh) => roh,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(T::default()),
        Err(_) => return Err("json_lesen".into()),
    };
    if !roh.ist_datei() || roh.urteil() != eintrag::Urteil::Lesbar || roh.nlink != 1 {
        return Err("json_lesen".into());
    }
    let mut f = ordner
        .datei_oeffnen(
            datei.file_name().ok_or("json_lesen")?,
            OeffnenArt {
                folgen: false,
                teilen: 1 | 4,
            },
            eintrag::reparse_urteil,
        )
        .map_err(|_| "json_lesen")?;
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes).map_err(|_| "json_lesen")?;
    serde_json::from_slice(&bytes).map_err(|_| "json_ungueltig".into())
}

fn schreiben(dir: &Path, name: &str, daten: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(daten).map_err(|_| "json_schreiben")?;
    crate::ablage::schreibe_atomar(&dir.join(name), &bytes).map_err(|_| "json_schreiben".into())
}

fn gueltig(q: &Quelle) -> bool {
    scan::absolut(Path::new(&q.pfad))
        && !q.name.trim().is_empty()
        && q.projekt_id.as_ref().is_none_or(|id| !id.trim().is_empty())
        && q.ab_ms.is_none_or(|t| t >= 0)
        && q.dauerbestaetigt_ms.is_none_or(|t| t >= 0)
}

fn einstellungen(dir: &Path) -> Result<Einstellungen> {
    let e: Einstellungen = lesen(&dir.join(QUELLEN))?;
    let mut ids = HashSet::new();
    if e.quellen
        .iter()
        .any(|q| !gueltig(q) || q.id.is_empty() || !ids.insert(&q.id))
    {
        return Err("json_ungueltig".into());
    }
    Ok(e)
}

pub fn liste(dir: &Path) -> Result<Vec<Quelle>> {
    Ok(einstellungen(dir)?.quellen)
}

pub(super) fn quellen(dir: &Path, ids: &[String]) -> Result<Vec<Quelle>> {
    let mut liste = liste(dir)?;
    if !ids.is_empty() {
        if ids.iter().any(|id| !liste.iter().any(|q| q.id == *id)) {
            return Err("quelle_fehlt".into());
        }
        liste.retain(|q| ids.contains(&q.id));
    }
    Ok(liste)
}

pub fn speichern(dir: &Path, mut quelle: Quelle) -> Result<Quelle> {
    if !gueltig(&quelle) {
        return Err("quelle_ungueltig".into());
    }
    scan::verzeichnis(Path::new(&quelle.pfad))?;
    let _schalter = schalter();
    let _sperre = DATEIEN.lock().map_err(|_| "intern")?;
    let mut e = einstellungen(dir)?;
    // Die Automatik schaltet nur `automatik_setzen`; hier gilt der gespeicherte Stand, und in
    // einem anderen Ordner beginnt sie ausgeschaltet.
    let vorher = e
        .quellen
        .iter()
        .find(|q| q.id == quelle.id && q.pfad == quelle.pfad);
    quelle.automatisch = vorher.is_some_and(|q| q.automatisch);
    quelle.ab_ms = vorher.and_then(|q| q.ab_ms);
    quelle.dauerbestaetigt_ms = vorher.and_then(|q| q.dauerbestaetigt_ms);
    if quelle.id.is_empty() {
        quelle.id = Ulid::new().to_string();
        e.quellen.push(quelle.clone());
    } else {
        let alt = e
            .quellen
            .iter_mut()
            .find(|q| q.id == quelle.id)
            .ok_or("quelle_fehlt")?;
        *alt = quelle.clone();
    }
    schreiben(dir, QUELLEN, &e)?;
    Ok(quelle)
}

/// Schreibt eine gespeicherte Quelle samt Automatik-Feldern.
pub(super) fn ersetzen(dir: &Path, quelle: Quelle) -> Result<Quelle> {
    let _sperre = DATEIEN.lock().map_err(|_| "intern")?;
    let mut e = einstellungen(dir)?;
    *e.quellen
        .iter_mut()
        .find(|q| q.id == quelle.id && q.pfad == quelle.pfad)
        .ok_or("quelle_fehlt")? = quelle.clone();
    schreiben(dir, QUELLEN, &e)?;
    Ok(quelle)
}

pub(super) fn stand(dir: &Path) -> Result<Stand> {
    lesen(&dir.join(STAND))
}

pub(super) fn stand_aendern(dir: &Path, f: impl FnOnce(&mut Stand)) -> Result<()> {
    let _sperre = DATEIEN.lock().map_err(|_| "intern")?;
    let mut s = stand(dir)?;
    f(&mut s);
    // Entfernte Quellen brauchen keinen Stand mehr; `erledigt` gilt fuer alle.
    let da = einstellungen(dir)?;
    s.quellen
        .retain(|id, _| da.quellen.iter().any(|q| q.id == *id));
    schreiben(dir, STAND, &s)
}

pub fn entfernen(dir: &Path, id: &str) -> Result<()> {
    let _schalter = schalter();
    let _sperre = DATEIEN.lock().map_err(|_| "intern")?;
    let mut e = einstellungen(dir)?;
    let vorher = e.quellen.len();
    e.quellen.retain(|q| q.id != id);
    if vorher == e.quellen.len() {
        return Err("quelle_fehlt".into());
    }
    schreiben(dir, QUELLEN, &e)
}

pub(super) fn cache(dir: &Path) -> Result<Cache> {
    let cache: Cache = lesen(&dir.join(HASHES))?;
    let sha = |s: &String| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit());
    if !cache.geloescht.iter().chain(&cache.beurteilt).all(sha) {
        return Err("json_ungueltig".into());
    }
    if cache
        .eintraege
        .iter()
        .any(|(pfad, hash)| pfad.is_empty() || hash.original.is_empty() || !sha(&hash.sha256))
    {
        return Err("json_ungueltig".into());
    }
    Ok(cache)
}

/// Lesen, Aendern und Schreiben in einem Zug: Loeschen und Import laufen nebeneinander.
pub(super) fn cache_aendern(dir: &Path, f: impl FnOnce(&mut Cache)) -> Result<()> {
    let _sperre = DATEIEN.lock().map_err(|_| "intern")?;
    let mut c = cache(dir)?;
    f(&mut c);
    schreiben(dir, HASHES, &c)
}
