use super::loeschen::{self, Kopie, Leser, Schritt};
use super::storage;
use super::{scan, Aufnahme, Auftrag, Auswahl, MeetingStore, Result, Zustand};
use crate::ablage::eintrag::{self, Ordner};
use crate::managers::meetings::{parts, queue, queue_store::ImportVorlage};
use crate::managers::workflows::trigger::folder::MAX_HASH_BYTES;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ulid::Ulid;

pub fn alle(
    store: &MeetingStore,
    job: &Auftrag,
    ids: &[String],
    consent: bool,
) -> Result<Vec<String>> {
    if !consent {
        return Err("einwilligung_fehlt".into());
    }
    let quellen = storage::quellen(store, ids)?;
    let kandidaten = scan::ordner(&quellen, job)?;
    let projekte = quellen
        .iter()
        .map(|q| (q.id.clone(), q.projekt_id.clone()))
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
        &|tx| storage::unveraendert(tx, &quellen),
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
        &|_| Ok(()),
    )
}

/// Eine zu ladende Aufnahme und was ihr Gespraech bekommt.
pub(super) struct Neu {
    pub aufnahme: Aufnahme,
    pub projekt: Option<String>,
    pub metadaten: Option<serde_json::Value>,
}

/// Kopien dieses Imports. Sie verschwinden wieder, solange kein Gespraech sie uebernommen hat; nach
/// einem Absturz erledigt das `loeschen::aufraeumen` anhand der Eintraege.
pub(crate) struct Kopien<'a> {
    store: &'a MeetingStore,
    dir: Arc<Ordner>,
    pfade: Vec<String>,
    leser: Vec<Leser>,
}

/// Eine leere, eingetragene Kopie.
struct Leer {
    pfad: PathBuf,
    datei: File,
    file_id: String,
}

impl<'a> Kopien<'a> {
    pub(super) fn neu(store: &'a MeetingStore) -> Result<Self> {
        let privat = loeschen::ordner(store)?;
        #[allow(unused_mut)]
        let mut neu = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut neu, 0o700);
        if let Err(e) = neu.create(&privat) {
            if e.kind() != ErrorKind::AlreadyExists {
                return Err("kopie".into());
            }
        }
        Ok(Self {
            store,
            dir: scan::verzeichnis(&privat)?,
            pfade: Vec::new(),
            leser: Vec::new(),
        })
    }

    /// Erst die Datei, dann ihr Eintrag mit ihrer Kennung, dann der Inhalt. Eingetragen ist so nur,
    /// was es gibt und von uns stammt. Endet die App vor dem Eintrag, bleibt eine leere Datei.
    fn anlegen(&mut self, sha: &str, quelle: &Path) -> Result<Leer> {
        let ext = quelle
            .extension()
            .and_then(|x| x.to_str())
            .ok_or("nicht_lesbar")?;
        self.anlegen_als(
            &format!("{}.{}", Ulid::new(), ext.to_ascii_lowercase()),
            sha,
        )
    }

    /// Kopiert `quelle`, sofern sie genau den Inhalt `sha` hat.
    pub(super) fn uebernehmen(
        &mut self,
        job: &Auftrag,
        quelle: &Path,
        sha: &str,
    ) -> Result<String> {
        scan::roh(quelle)?;
        let mut neu = self.anlegen(sha, quelle)?;
        let geschrieben = uebertragen(quelle, &mut neu.datei, u64::MAX, &mut |block| {
            job.melden("kopie", 0, 1, block);
            job.pruefen()
        })?;
        if geschrieben != sha {
            return Err("inhalt_anders".into());
        }
        Ok(neu.pfad.to_str().ok_or("kopie")?.to_owned())
    }

    fn anlegen_als(&mut self, name: &str, sha: &str) -> Result<Leer> {
        let pfad = self.dir.pfad().join(name);
        let text = pfad.to_str().ok_or("kopie")?;
        let datei = self.dir.anlegen(name.as_ref()).map_err(|_| "kopie")?;
        let file_id = loeschen::kennung(&datei)?;
        self.leser.push(Leser::neu(&pfad));
        let eingetragen = storage::verbindung(self.store).and_then(|conn| {
            storage::ausfuehren(
                &conn,
                "INSERT INTO import_copies (path, file_id, sha256, state)
                 VALUES (?1, ?2, ?3, 'writing')",
                [text, &file_id, sha],
            )
        });
        if let Err(e) = eingetragen {
            drop(datei);
            let _ = self.dir.loeschen(name.as_ref(), &file_id);
            return Err(e);
        }
        self.pfade.push(text.to_owned());
        Ok(Leer {
            pfad,
            datei,
            file_id,
        })
    }
}

impl Drop for Kopien<'_> {
    fn drop(&mut self) {
        self.leser.clear();
        let _ = loeschen::verwerfen(self.store, &self.pfade);
    }
}

/// Was ein Dekoder oeffnen darf: eine Kopie der App oder, bei jeder anderen Datei, eine private
/// Kopie fuer die Dauer des Laufs. Nie den Pfad des Nutzers, der seit der Pruefung ausgetauscht
/// sein kann.
pub(crate) struct Zugang<'a> {
    pfad: PathBuf,
    // Zuerst: solange das Handle offen ist, laesst sich die Kopie nicht loeschen.
    _kopie: Kopie,
    _leihweise: Option<Kopien<'a>>,
}

impl Zugang<'_> {
    pub fn pfad(&self) -> &Path {
        &self.pfad
    }
}

pub(crate) fn zugang<'a>(
    store: &'a MeetingStore,
    quelle: &Path,
    schritt: Schritt,
) -> Result<Zugang<'a>> {
    if let Some(kopie) = loeschen::lesen(store, quelle, schritt)? {
        return Ok(Zugang {
            pfad: quelle.to_path_buf(),
            _kopie: kopie,
            _leihweise: None,
        });
    }
    // Vor dem Anlegen: was nicht lesbar ist, hinterlaesst nichts.
    let gesamt = scan::roh(quelle)?.groesse;
    let mut kopien = Kopien::neu(store)?;
    let Leer {
        pfad,
        mut datei,
        file_id,
    } = kopien.anlegen("", quelle)?;
    uebertragen(quelle, &mut datei, u64::MAX, &mut |block| {
        if schritt(gesamt.min(block << 20), gesamt) {
            Err("abgebrochen".into())
        } else {
            Ok(())
        }
    })?;
    drop(datei);
    let name = pfad.file_name().ok_or("kopie")?;
    let kopie = loeschen::halten(&kopien.dir, name, &file_id, Leser::neu(&pfad))?;
    Ok(Zugang {
        pfad,
        _kopie: kopie,
        _leihweise: Some(kopien),
    })
}

/// Kopiert ueber das gepruefte Handle und liefert den SHA-256 der geschriebenen Bytes.
fn uebertragen(
    p: &Path,
    neu: &mut File,
    max: u64,
    block: &mut dyn FnMut(u64) -> Result<()>,
) -> Result<String> {
    let _sperre = eintrag::abruf_sperren();
    if _sperre.fehlt() {
        return Err("nicht_lesbar".into());
    }
    let r = scan::roh(p)?;
    let (mut f, id) = scan::offen(p, r)?;
    let mut sha = Sha256::new();
    let mut buf = vec![0; 1024 * 1024];
    let mut gelesen = 0u64;
    for n in 0.. {
        block(n)?;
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
        if gelesen > r.groesse || gelesen > max {
            return Err("bestand_geaendert".into());
        }
        sha.update(&buf[..n]);
        neu.write_all(&buf[..n]).map_err(|_| "kopie")?;
    }
    if gelesen != r.groesse {
        return Err("bestand_geaendert".into());
    }
    scan::unveraendert(p, r, id)?;
    neu.sync_all().map_err(|_| "kopie")?;
    Ok(format!("{:x}", sha.finalize()))
}

// Die bestehende Warteschlange oeffnet source_path erst bei Ausfuehrung.
// Ein lokaler, beim Schreiben gemessener Schnappschuss entkoppelt sie vom Sync-Ordner.
fn kopie(
    kopien: &mut Kopien,
    job: &Auftrag,
    a: &Aufnahme,
    fertig: usize,
    gesamt: usize,
) -> Result<String> {
    let p = Path::new(&a.pfad);
    let sha = a.sha256.as_deref().ok_or("bestand_geaendert")?;
    let mut neu = kopien.anlegen(sha, p)?;
    let geschrieben = uebertragen(p, &mut neu.datei, MAX_HASH_BYTES, &mut |block| {
        if block % 16 == 15 {
            job.melden("kopie", fertig, gesamt, block + 1);
        }
        job.pruefen()
    })?;
    if geschrieben != sha {
        return Err("bestand_geaendert".into());
    }
    Ok(neu.pfad.to_str().ok_or("kopie")?.to_owned())
}

/// `freigabe` prueft in der Schreibtransaktion, in der auch Gespraeche und Auftraege entstehen.
pub(super) fn laden(
    store: &MeetingStore,
    job: &Auftrag,
    mut neu: Vec<Neu>,
    zusammen: bool,
    consent_at: i64,
    freigabe: &dyn Fn(&rusqlite::Connection) -> Result<()>,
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
    let gesamt = neu.len();
    let mut kopien = Kopien::neu(store)?;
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
    // Unter der Tor-Sperre wie `parts::enqueue_appended`. Das Tor selbst hat hier nichts zu
    // entscheiden: Das Ziel entsteht in derselben Transaktion und gehoert zu keiner Planung; vor
    // jedem Modellaufruf wird es ohnehin geprueft.
    let tor = zusammen.then(crate::managers::planning::tor_sperre);
    let ids = job.uebergeben(|| {
        store
            .queue_enqueue_all(&vorlagen, consent_at, zusammen, freigabe)
            .map_err(|e| match e.to_string() {
                e if e == "folder_not_found" => "projekt_fehlt".into(),
                e if e == "ausgeschaltet" || e == "bestand_geaendert" => e,
                _ => "warteschlange".into(),
            })
    })?;
    drop(tor);
    Ok(ids)
}
