use super::storage;
use super::{
    loeschen, media, Aufnahme, Auftrag, MeetingStore, Quelle, Result, Zeitquelle, Zustand,
};
use crate::ablage::eintrag::{self, OeffnenArt, OeffnenFehler, Ordner, Roh, Urteil};
use crate::managers::workflows::trigger::folder::{self, EntryState, HashGrenzen, Seen};
use sha2::{Digest, Sha256};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::ops::ControlFlow;
use std::path::{Component, Path};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) type Kandidat = (String, Option<String>);
const STABIL_MS: i64 = 2_000;
const MAX_UNTERTITEL: u64 = 64 * 1024 * 1024;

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
    /// Weder Groesse noch Zeit sind lesbar.
    pub unbekannt: bool,
}

impl Eintrag {
    /// Kennzeichen ohne Lesezugriff. Beim Laden aus der Cloud bleibt es gleich.
    pub fn stand(&self) -> String {
        format!("{}:{}", self.groesse, self.zeit)
    }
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
            let r = e.roh.or_else(|| eintrag::roh(&pfad).ok());
            if r.is_none_or(|r| r.ist_datei()) {
                liste.push(Eintrag {
                    name: name.to_string(),
                    pfad: pfad.to_string_lossy().into_owned(),
                    groesse: r.map_or(0, |r| r.groesse),
                    zeit: r.map_or(0, |r| r.zeit),
                    nur_online: r.is_some_and(|r| folder::entry_state(&r) == EntryState::CloudOnly),
                    unbekannt: r.is_none(),
                });
            }
            ControlFlow::Continue(())
        })
        .map_err(fehler)?;
    if !fertig {
        return Err("ordner_zu_gross".into());
    }
    Ok(liste)
}

/// Kennung eines Ordners auf einem lokalen Laufwerk, ohne Netz, Verknuepfung oder Abruf.
fn kennung_ordner(p: &Path) -> Option<(u64, u64)> {
    let name = p.file_name()?;
    verzeichnis(p).ok()?;
    verzeichnis(p.parent()?).ok()?.kennung(name, art()).ok()
}

/// Derselbe Ordner? Ein Pfad ins Netz wird nur als Text verglichen, nie aufgerufen.
pub(crate) fn gleicher_ordner(a: &Path, b: &Path) -> bool {
    let text = |p: &Path| p.components().collect::<std::path::PathBuf>();
    let (x, y) = (text(a), text(b));
    x.as_os_str().eq_ignore_ascii_case(y.as_os_str())
        || kennung_ordner(a).is_some_and(|k| kennung_ordner(b) == Some(k))
}

/// Liest eine Untertiteldatei unter demselben Schutz wie eine Aufnahme: nur lokale Laufwerke,
/// keine Verknuepfung, kein Abruf aus der Cloud.
pub(crate) fn untertitel(p: &Path) -> Result<String> {
    let lesen = || -> Result<String> {
        let _sperre = eintrag::abruf_sperren();
        if _sperre.fehlt() || !absolut(p) {
            return Err("nicht_lesbar".into());
        }
        let dir = verzeichnis(p.parent().ok_or("pfad_ungueltig")?)?;
        let r = eintrag::roh(p).map_err(|e| fehler(OeffnenFehler::Io(e)))?;
        if folder::entry_state(&r) == EntryState::CloudOnly {
            return Err("nur_online".into());
        }
        if !r.ist_datei() || r.urteil() != Urteil::Lesbar || r.groesse > MAX_UNTERTITEL {
            return Err("nicht_lesbar".into());
        }
        let mut text = String::new();
        dir.datei_oeffnen(
            p.file_name().ok_or("nicht_lesbar")?,
            art(),
            eintrag::reparse_urteil,
        )
        .map_err(fehler)?
        .take(MAX_UNTERTITEL)
        .read_to_string(&mut text)
        .map_err(|_| "nicht_lesbar")?;
        Ok(text)
    };
    lesen().map_err(|code| format!("subtitle_unreadable: {code}"))
}

/// Ist die Aufnahme zu Ende geschrieben? `None`: das Format verraet es nicht.
pub(super) fn vollstaendig(p: &Path) -> Result<Option<bool>> {
    let _sperre = eintrag::abruf_sperren();
    if _sperre.fehlt() {
        return Err("nicht_lesbar".into());
    }
    media::vollstaendig(&mut oeffnen(p)?).map_err(|_| "nicht_lesbar".into())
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

/// Darf der Import diese Datei anfassen? Sieht nur ihre Eigenschaften an.
pub(crate) fn zugaenglich(p: &Path) -> Result<()> {
    roh(p).map(|_| ())
}

pub(super) fn art() -> OeffnenArt {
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
    let r = roh(p)?;
    offen(p, r).map(|(f, _)| f)
}

/// Oeffnet die Datei, die unter `p` mit den Eigenschaften `r` gesehen wurde, ohne einer Verknuepfung
/// zu folgen. Kennung, Groesse und Zeit sind am Handle verglichen, bevor jemand daraus liest.
pub(super) fn offen(p: &Path, r: Roh) -> Result<(File, (u64, u64))> {
    if roh(p)? != r {
        return Err("bestand_geaendert".into());
    }
    let id = kennung(p)?;
    let f = eltern(p)?
        .datei_oeffnen(
            p.file_name().ok_or("nicht_lesbar")?,
            art(),
            eintrag::reparse_urteil,
        )
        .map_err(fehler)?;
    let gleich = || -> std::io::Result<bool> {
        let m = f.metadata()?;
        Ok(eintrag::datei_id(&f, p)? == id
            && m.is_file()
            && m.len() == r.groesse
            && folder::mtime_ms(&m) == r.zeit)
    };
    if gleich().map_err(|_| "nicht_lesbar")? {
        Ok((f, id))
    } else {
        Err("bestand_geaendert".into())
    }
}

/// Liegt unter `p` nach dem Lesen noch dieselbe, unveraenderte Datei?
pub(super) fn unveraendert(p: &Path, r: Roh, id: (u64, u64)) -> Result<()> {
    if roh(p)? == r && kennung(p)? == id {
        Ok(())
    } else {
        Err("bestand_geaendert".into())
    }
}

/// Misst den Inhalt und liefert das Handle, aus dem er stammt.
fn messen_offen(p: &Path, r: Roh, abbruch: &dyn Fn() -> bool) -> Result<(String, File)> {
    let (f, id) = offen(p, r)?;
    let grenzen = HashGrenzen {
        max_bytes: folder::MAX_HASH_BYTES,
        frist: folder::HASH_FRIST,
        abbruch,
    };
    let leser = f.try_clone().map_err(|_| "nicht_lesbar")?;
    let h = folder::hash_aus(leser, &grenzen, p);
    // Auch nach einem Fehler zuerst: ist die Datei inzwischen nur noch online?
    unveraendert(p, r, id)?;
    let h = h.map_err(|e| fehler(OeffnenFehler::Io(e)))?;
    if h.id != id || h.size != r.groesse || h.mtime_ms != r.zeit {
        return Err("bestand_geaendert".into());
    }
    Ok((h.hash, f))
}

#[cfg(test)]
pub(super) fn hash(p: &Path, r: Roh, abbruch: &dyn Fn() -> bool) -> Result<String> {
    messen_offen(p, r, abbruch).map(|(sha, _)| sha)
}

struct Alt {
    id: String,
    titel: String,
    /// Belegter Inhalt; ohne ihn stammt die Zeile aus einem aelteren Import.
    sha: Option<String>,
    pfad: String,
    dauer: Option<u64>,
    zustand: Zustand,
}

fn alt(store: &MeetingStore) -> Result<Vec<Alt>> {
    let conn = storage::verbindung(store)?;
    let lesen = || -> rusqlite::Result<Vec<Alt>> {
        conn.prepare(
            "WITH quellen AS (
                 SELECT meeting_id, sha256, path, NULL AS duration_ms, -1 AS teil
                 FROM import_copies WHERE meeting_id IS NOT NULL
                 UNION ALL
                 SELECT id, NULL, source_path, duration_ms, -1 FROM meetings
                 WHERE source_path IS NOT NULL
                   AND source_path NOT IN (SELECT path FROM import_copies)
                 UNION ALL
                 SELECT meeting_id, NULL, source_path, duration_ms, part_index FROM meeting_parts
                 WHERE source_path IS NOT NULL
                   AND source_path NOT IN (SELECT path FROM import_copies)
             )
             SELECT m.id, m.title, p.sha256, p.path, p.duration_ms, q.meeting_id IS NOT NULL
             FROM quellen p JOIN meetings m ON p.meeting_id = m.id
             LEFT JOIN import_queue q ON q.meeting_id = m.id
             WHERE m.deleted_at IS NULL AND m.audio_state <> 'revoked'
             ORDER BY q.meeting_id IS NOT NULL, m.created_at, m.id, p.teil DESC",
        )?
        .query_map([], |row| {
            Ok(Alt {
                id: row.get(0)?,
                titel: row.get(1)?,
                sha: row.get(2)?,
                pfad: row.get(3)?,
                dauer: row
                    .get::<_, Option<i64>>(4)?
                    .and_then(|d| u64::try_from(d).ok()),
                zustand: if row.get(5)? {
                    Zustand::InWarteschlange
                } else {
                    Zustand::Vorhanden
                },
            })
        })?
        .collect()
    };
    lesen().map_err(|_| "datenbank".into())
}

/// Inhalte geloeschter Gespraeche. Mehr ist von ihnen nicht geblieben.
fn geloescht(store: &MeetingStore) -> Result<HashSet<String>> {
    let conn = storage::verbindung(store)?;
    Ok(
        storage::spalte(&conn, "SELECT sha256 FROM import_deleted", [])?
            .into_iter()
            .collect(),
    )
}

/// Inhalte aller Gespraeche und der geloeschten.
pub(super) fn belegt(store: &MeetingStore) -> Result<HashSet<String>> {
    let mut inhalte = geloescht(store)?;
    inhalte.extend(alt(store)?.into_iter().filter_map(|a| a.sha));
    Ok(inhalte)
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

struct Bekannt<'a> {
    /// Je Inhalt, der beim Import gemessen wurde, sein Gespraech.
    index: HashMap<&'a str, &'a Alt>,
    geloescht: HashSet<String>,
    /// Gespraeche ohne gemessenen Inhalt (aeltere Importe).
    ohne: Vec<&'a Alt>,
}

fn beurteilen(a: &mut Aufnahme, bekannt: &Bekannt) {
    let Some(sha) = a.sha256.as_deref() else {
        return;
    };
    if let Some(alt) = bekannt.index.get(sha) {
        identifizieren(a, alt, alt.zustand);
    } else if bekannt.geloescht.contains(sha) {
        // Mehr als der Fingerabdruck ist von dem Gespraech nicht geblieben.
        a.zustand = Zustand::Papierkorb;
    } else if let Some(alt) = bekannt.ohne.iter().find(|alt| {
        // Pfad, Name und Dauer belegen nichts. Der Nutzer sieht den Verdacht und entscheidet.
        alt.pfad == a.pfad
            || (a.dauer_ms.is_some() && alt.dauer == a.dauer_ms && name(&alt.pfad) == a.name)
    }) {
        identifizieren(a, alt, Zustand::VermutlichVorhanden);
    }
}

fn messen(
    job: &Auftrag,
    pfad: &Path,
    r: Roh,
    fertig: usize,
    gesamt: usize,
) -> Result<(String, File)> {
    let n = Cell::new(0);
    messen_offen(pfad, r, &|| {
        let block = n.get();
        if block % 16 == 0 {
            job.melden("hash", fertig, gesamt, block);
        }
        n.set(block + 1);
        job.abgebrochen()
    })
}

/// Misst den Inhalt einer Aufnahme, ohne einen Abruf auszuloesen.
pub(super) fn pruefsumme(job: &Auftrag, p: &Path, fertig: usize, gesamt: usize) -> Result<String> {
    let r = roh(p)?;
    let _sperre = eintrag::abruf_sperren();
    if _sperre.fehlt() {
        return Err("nicht_lesbar".into());
    }
    messen(job, p, r, fertig, gesamt).map(|(sha, _)| sha)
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
    let (sha, mut f) = messen(job, p, r, fertig, gesamt)?;
    let (zeit, dauer) = media::lesen(&mut f);
    if roh(p)? != r {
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

/// SHA-256 eines Textes: wiedererkennbar, ohne ihn zu speichern.
pub(super) fn fingerabdruck(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

pub(super) fn bestand(
    store: &MeetingStore,
    job: &Auftrag,
    kandidaten: Vec<Kandidat>,
) -> Result<Vec<Aufnahme>> {
    loeschen::aufraeumen(store)?;
    let mut pfade = HashSet::new();
    let kandidaten: Vec<_> = kandidaten
        .into_iter()
        .filter(|(p, _)| pfade.insert(p.clone()))
        .collect();
    let gesamt = kandidaten.len();
    job.melden("bestand", 0, gesamt, 0);
    let mut beobachtet = HashMap::new();
    for (p, _) in &kandidaten {
        job.pruefen()?;
        beobachtet.insert(p.clone(), roh(Path::new(p)));
    }
    let seit = Instant::now();
    if beobachtet.values().any(|r| r.is_ok()) {
        while seit.elapsed() < Duration::from_millis(STABIL_MS as u64) {
            job.pruefen()?;
            std::thread::sleep(Duration::from_millis(40));
        }
    }
    let mut ausgabe = Vec::new();
    let mut gesehen = HashSet::new();
    for (i, (pfad, quelle)) in kandidaten.into_iter().enumerate() {
        job.pruefen()?;
        let mut a = neu(pfad, quelle);
        // Was im privaten Ordner liegt, ist keine Aufnahme des Nutzers.
        if loeschen::im_privaten(store, Path::new(&a.pfad))?.is_some() {
            ausgabe.push(a);
            continue;
        }
        let vor = &beobachtet[&a.pfad];
        if let Err(code) = lesen(&mut a, job, vor, seit.elapsed(), i, gesamt) {
            if code == "nur_online" {
                a.zustand = Zustand::NurOnline;
            }
        }
        if a.sha256.as_ref().is_none_or(|s| gesehen.insert(s.clone())) {
            ausgabe.push(a);
        }
        job.melden("bestand", i + 1, gesamt, 0);
    }
    job.pruefen()?;
    // Erst nach dem Messen: solange es dauerte, kann ein Gespraech dazugekommen sein.
    let alt = alt(store)?;
    let mut bekannt = Bekannt {
        index: HashMap::new(),
        geloescht: geloescht(store)?,
        ohne: Vec::new(),
    };
    for a in &alt {
        match &a.sha {
            Some(sha) => {
                bekannt.index.entry(sha).or_insert(a);
            }
            None => bekannt.ohne.push(a),
        }
    }
    for a in &mut ausgabe {
        if a.zustand == Zustand::Neu {
            beurteilen(a, &bekannt);
        }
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
