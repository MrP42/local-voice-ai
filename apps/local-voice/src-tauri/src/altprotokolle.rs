//! Altbestand der Protokolle sichern (lva#1412).
//!
//! Bis lva#1352 konnte `handy.log` getippte Diktate im Klartext enthalten. Dieses Modul findet die alten Dateien
//! und ersetzt jede durch eine verschlüsselte Sicherung, in dieser Reihenfolge:
//!
//! 1. Datei ausschließlich öffnen und prüfen: gewöhnliche Datei, ein Name, kein Verweis, Inhalt ist ein Protokoll.
//! 2. Verschlüsselt in eine neue Datei schreiben, auf den Datenträger bringen, umbenennen.
//! 3. Sicherung vom Datenträger lesen, entschlüsseln, mit dem Original vergleichen.
//! 4. Erst dann den Klartext entfernen, und zwar genau das geöffnete Objekt.
//!
//! Ein Abbruch an jeder Stelle lässt das Original stehen; der nächste Start macht weiter. Sicherungen löscht nur
//! `loeschen`, also nur der bestätigte Klick in der Oberfläche. Nichts hier schreibt Dateiinhalte ins Protokoll.
use crate::protokolldatei::{ist_verweis, ordner_pruefen};
use chrono::{NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};
use zeroize::Zeroizing;

/// Nach so vielen Tagen fragt die Oberfläche, was mit den Sicherungen geschehen soll.
const FRIST_TAGE: i64 = 7;
/// Das alte Protokoll drehte bei 500 KB; alles weit darüber ist nicht von uns.
const MAX_BYTES: u64 = 64 * 1024 * 1024;
const ENDUNG: &str = ".lvsicher";
const BEHALTEN: &str = ".behalten";
const TEMP: &str = ".tmp";
const SPERRE: &str = "sperre";
const KENNUNG: &[u8; 4] = b"LVA1";
const ZEITFORMAT: &str = "%Y%m%d%H%M%S";
const EREIGNIS: &str = "altprotokolle-stand";

/// Warum etwas im Klartext stehen blieb. Die Oberfläche übersetzt das Kürzel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
#[specta(rename = "AltprotokollGrund")]
pub enum Grund {
    /// Ordner umgeleitet oder nicht lesbar.
    Ordner,
    /// Ein anderes Programm hat die Datei geöffnet.
    Benutzt,
    /// Verweis, Hardlink oder Inhalt, der nicht von uns stammt.
    Unklar,
    /// Ver- oder Entschlüsselung nicht möglich, oder die Probe stimmt nicht.
    Schluessel,
    /// Lesen, Schreiben oder Entfernen gescheitert.
    Datei,
}

/// Ver- und Entschlüsselung, in Tests austauschbar.
struct Tresor<'a> {
    schuetzen: &'a (dyn Fn(&[u8], &str) -> Result<Vec<u8>, String> + Sync),
    oeffnen: &'a (dyn Fn(&[u8], &str) -> Result<Zeroizing<Vec<u8>>, String> + Sync),
}

const SYSTEM: Tresor<'static> = Tresor {
    schuetzen: &crate::managers::calendar::secret::altprotokoll_schuetzen,
    oeffnen: &crate::managers::calendar::secret::altprotokoll_oeffnen,
};

/// Stellen, an denen Tests einen harten Abbruch nachstellen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Schritt {
    Gelesen,
    TempGeschrieben,
    Umbenannt,
    Geprueft,
    Entfernt,
}

type Haken<'a> = &'a (dyn Fn(Schritt) -> Result<(), Grund> + Sync);

/// Steht verschlüsselt vor dem Inhalt: woher die Datei kam.
#[derive(Serialize, Deserialize)]
struct Herkunft {
    name: String,
    ordner: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[specta(rename = "AltprotokollSicherung")]
pub struct Sicherung {
    pub id: String,
    /// Sekunden seit 1970.
    #[specta(type = f64)]
    pub zeit: i64,
    #[specta(type = f64)]
    pub bytes: u64,
    pub behalten: bool,
}

#[derive(Clone, Debug, Default, Serialize, specta::Type)]
#[specta(rename = "AltprotokollStand")]
pub struct Stand {
    /// Hat dieser Start die Suche schon beendet?
    pub fertig: bool,
    /// So viele Dateien hat dieser Start gesichert.
    pub gesichert: u32,
    /// Warum etwas im Klartext stehen blieb.
    pub fehler: Vec<Grund>,
    pub sicherungen: Vec<Sicherung>,
    /// Diese Sicherungen sind älter als sieben Tage und noch nicht entschieden.
    pub faellig: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Ergebnis {
    gesichert: u32,
    fehler: Vec<Grund>,
}

impl Ergebnis {
    fn fehler(&mut self, grund: Grund) {
        if !self.fehler.contains(&grund) {
            self.fehler.push(grund);
        }
    }
}

static LAUF: Mutex<Option<Ergebnis>> = Mutex::new(None);

// ---------------------------------------------------------------- Suche

/// Der eigene Protokollordner und der unter der früheren App-Kennung (bis 19.08.2026 „Sprechstift“), der liegen
/// bleibt, wenn es beim Umzug schon neue Daten gab. Portabel liegt alles im Ordner neben dem Programm.
fn quellordner(eigener: &Path, portabel: bool) -> Vec<PathBuf> {
    use crate::appdata_migration::{NEW_IDENTIFIER, OLD_IDENTIFIER};
    let mut alle = vec![eigener.to_path_buf()];
    if !portabel {
        // Windows: `<Local>\<Kennung>\logs`, Mac: `~/Library/Logs/<Kennung>`.
        let mut getauscht = false;
        let frueher: PathBuf = eigener
            .iter()
            .map(|teil| {
                if teil == NEW_IDENTIFIER {
                    getauscht = true;
                    OLD_IDENTIFIER.as_ref()
                } else {
                    teil
                }
            })
            .collect();
        if getauscht {
            alle.push(frueher);
        }
    }
    alle
}

/// `handy.log`, beim Drehen entstandene `handy_<Datum>.log[.bak]` und Kopien davon (`handy.log.vor-m3-2026-08-17`,
/// `handy - Kopie.log`). Der Name allein genügt nicht, siehe `ist_protokoll`.
fn ist_altname(name: &str) -> bool {
    let klein = name.to_lowercase();
    klein
        .strip_prefix("handy")
        .is_some_and(|rest| rest.starts_with(['.', '_', ' ', '-', '(']) && rest.contains(".log"))
}

/// Beginnt eine Zeile wie ein Eintrag des alten Protokolls, `[2026-08-17][12:03:04][`?
fn ist_protokoll(inhalt: &[u8]) -> bool {
    const MUSTER: &[u8] = b"[0000-00-00][00:00:00][";
    inhalt.split(|b| *b == b'\n').any(|zeile| {
        zeile.len() > MUSTER.len()
            && zeile.iter().zip(MUSTER).all(|(z, m)| match m {
                b'0' => z.is_ascii_digit(),
                _ => z == m,
            })
    })
}

// ---------------------------------------------------------------- Original

/// Ein geöffnetes Original. Geprüft, gelesen und entfernt wird immer dasselbe Objekt.
pub(crate) struct Original {
    pub(crate) datei: File,
    #[cfg(not(windows))]
    pfad: PathBuf,
}

fn grund_von(e: io::Error) -> Grund {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    if cfg!(windows) && e.raw_os_error() == Some(ERROR_SHARING_VIOLATION) {
        Grund::Benutzt
    } else {
        Grund::Datei
    }
}

#[cfg(windows)]
impl Original {
    /// Ohne jede Freigabe: Solange diese Öffnung besteht, kann niemand schreiben, umbenennen oder löschen. Hat ein
    /// anderes Programm die Datei offen (etwa eine ältere Version, die noch protokolliert), scheitert sie.
    pub(crate) fn oeffnen(pfad: &Path) -> Result<Self, Grund> {
        use std::os::windows::fs::OpenOptionsExt;
        const GENERIC_READ: u32 = 0x8000_0000;
        const DELETE: u32 = 0x0001_0000;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        let mut versuch = 0;
        let datei = loop {
            match OpenOptions::new()
                .access_mode(GENERIC_READ | DELETE)
                .share_mode(0)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(pfad)
                .map_err(grund_von)
            {
                Ok(datei) => break datei,
                // Virenscanner halten Dateien oft nur kurz offen.
                Err(Grund::Benutzt) if versuch < 5 => {
                    versuch += 1;
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                Err(grund) => return Err(grund),
            }
        };
        Ok(Self { datei })
    }

    /// Gewöhnliche Datei mit genau einem Namen?
    pub(crate) fn eindeutig(&self) -> io::Result<bool> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::Storage::FileSystem::{
            GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        };
        const VERZEICHNIS_ODER_VERWEIS: u32 = 0x10 | 0x400;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: gültiges Handle der offenen Datei, `info` lebt über den Aufruf hinaus.
        unsafe { GetFileInformationByHandle(HANDLE(self.datei.as_raw_handle()), &mut info) }
            .map_err(io::Error::other)?;
        Ok(info.dwFileAttributes & VERZEICHNIS_ODER_VERWEIS == 0 && info.nNumberOfLinks == 1)
    }

    /// Entfernt das geöffnete Objekt über sein Handle, nicht über den Pfad.
    pub(crate) fn entfernen(self, _gelesen: u64) -> Result<(), Grund> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::Storage::FileSystem::{
            FileDispositionInfo, SetFileInformationByHandle, FILE_DISPOSITION_INFO,
        };
        let info = FILE_DISPOSITION_INFO {
            DeleteFile: true.into(),
        };
        // SAFETY: Handle mit DELETE-Recht, Zeiger und Größe gehören zu `info`.
        unsafe {
            SetFileInformationByHandle(
                HANDLE(self.datei.as_raw_handle()),
                FileDispositionInfo,
                &info as *const _ as *const core::ffi::c_void,
                std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        }
        .map_err(|_| Grund::Datei)
    }
}

#[cfg(not(windows))]
impl Original {
    pub(crate) fn oeffnen(pfad: &Path) -> Result<Self, Grund> {
        use std::os::unix::fs::OpenOptionsExt;
        let datei = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(pfad)
            .map_err(grund_von)?;
        Ok(Self {
            datei,
            pfad: pfad.to_path_buf(),
        })
    }

    pub(crate) fn eindeutig(&self) -> io::Result<bool> {
        use std::os::unix::fs::MetadataExt;
        let m = self.datei.metadata()?;
        Ok(m.is_file() && m.nlink() == 1)
    }

    /// Hier gibt es kein Löschen über die offene Datei. Deshalb unmittelbar davor: Steht unter dem Pfad noch
    /// dasselbe Objekt, und ist seit dem Lesen nichts dazugekommen?
    pub(crate) fn entfernen(self, gelesen: u64) -> Result<(), Grund> {
        use std::os::unix::fs::MetadataExt;
        let offen = self.datei.metadata().map_err(|_| Grund::Datei)?;
        let pfad = std::fs::symlink_metadata(&self.pfad).map_err(|_| Grund::Datei)?;
        if (offen.dev(), offen.ino()) != (pfad.dev(), pfad.ino()) || pfad.nlink() != 1 {
            return Err(Grund::Unklar);
        }
        if offen.len() != gelesen {
            return Err(Grund::Benutzt);
        }
        std::fs::remove_file(&self.pfad).map_err(|_| Grund::Datei)
    }
}

// ---------------------------------------------------------------- Ablage

/// Nur ein Programm arbeitet am Altbestand. Die Sperre endet mit dem Prozess, auch nach einem Absturz.
pub(crate) fn sperren(tresorordner: &Path) -> Result<Option<File>, Grund> {
    ordner_pruefen(tresorordner).map_err(|_| Grund::Ordner)?;
    let datei = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(tresorordner.join(SPERRE))
        .map_err(|_| Grund::Datei)?;
    match datei.try_lock() {
        Ok(()) => Ok(Some(datei)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(_)) => Err(Grund::Datei),
    }
}

/// `<14 Ziffern>-<16 Hexziffern>`, nichts anderes.
fn zeit_aus_id(id: &str) -> Option<i64> {
    let (zeit, rest) = id.split_once('-')?;
    let gueltig = zeit.len() == 14
        && zeit.bytes().all(|b| b.is_ascii_digit())
        && rest.len() == 16
        && rest.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if !gueltig {
        return None;
    }
    let zeit = NaiveDateTime::parse_from_str(zeit, ZEITFORMAT).ok()?;
    Some(zeit.and_utc().timestamp())
}

fn auflisten(tresorordner: &Path) -> Result<Vec<Sicherung>, Grund> {
    let eintraege = match std::fs::read_dir(tresorordner) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(_) => return Err(Grund::Ordner),
    };
    let mut alle = Vec::new();
    for eintrag in eintraege {
        let eintrag = eintrag.map_err(|_| Grund::Ordner)?;
        let name = eintrag.file_name().to_string_lossy().into_owned();
        let Some(stamm) = name.strip_suffix(ENDUNG) else {
            continue;
        };
        let (id, behalten) = match stamm.strip_suffix(BEHALTEN) {
            Some(id) => (id, true),
            None => (stamm, false),
        };
        let meta = eintrag.metadata().map_err(|_| Grund::Ordner)?;
        if let (Some(zeit), true) = (zeit_aus_id(id), meta.is_file()) {
            alle.push(Sicherung {
                id: id.to_string(),
                zeit,
                bytes: meta.len(),
                behalten,
            });
        }
    }
    alle.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(alle)
}

fn sicherungspfad(tresorordner: &Path, s: &Sicherung) -> PathBuf {
    let behalten = if s.behalten { BEHALTEN } else { "" };
    tresorordner.join(format!("{}{behalten}{ENDUNG}", s.id))
}

/// Liest eine Sicherung vom Datenträger und entschlüsselt sie.
fn lesen(pfad: &Path, id: &str, tresor: &Tresor) -> Result<Zeroizing<Vec<u8>>, Grund> {
    let roh = std::fs::read(pfad).map_err(|_| Grund::Datei)?;
    let blob = roh.strip_prefix(KENNUNG).ok_or(Grund::Schluessel)?;
    (tresor.oeffnen)(blob, id).map_err(|_| Grund::Schluessel)
}

fn ordner_festschreiben(ordner: &Path) -> Result<(), Grund> {
    // Unter Windows lassen sich Ordner nicht so öffnen; dort ordnet das Dateisystem Umbenennen vor Löschen ein.
    if cfg!(unix) {
        File::open(ordner)
            .and_then(|d| d.sync_all())
            .map_err(|_| Grund::Datei)?;
    }
    Ok(())
}

// ---------------------------------------------------------------- Sichern

fn eine_sichern(
    pfad: &Path,
    name: &str,
    tresorordner: &Path,
    tresor: &Tresor,
    haken: Haken,
) -> Result<bool, Grund> {
    let ordner = pfad.parent().ok_or(Grund::Ordner)?;
    let mut original = Original::oeffnen(pfad)?;
    if !original.eindeutig().map_err(|_| Grund::Datei)? || ordner_umgeleitet(ordner) {
        return Err(Grund::Unklar);
    }
    let laenge = original.datei.metadata().map_err(|_| Grund::Datei)?.len();
    if laenge == 0 {
        return Ok(false);
    }
    if laenge > MAX_BYTES {
        return Err(Grund::Unklar);
    }
    let herkunft = serde_json::to_vec(&Herkunft {
        name: name.to_string(),
        ordner: ordner.to_string_lossy().into_owned(),
    })
    .map_err(|_| Grund::Datei)?;
    // Vorab groß genug, damit beim Wachsen keine Klartextreste im Speicher bleiben.
    let mut klar = Zeroizing::new(Vec::with_capacity(herkunft.len() + 1 + laenge as usize + 1));
    klar.extend_from_slice(&herkunft);
    klar.push(b'\n');
    let anfang = klar.len();
    (&mut original.datei)
        .take(laenge)
        .read_to_end(&mut klar)
        .map_err(|_| Grund::Datei)?;
    let gelesen = (klar.len() - anfang) as u64;
    if !ist_protokoll(&klar[anfang..]) {
        return Err(Grund::Unklar);
    }
    haken(Schritt::Gelesen)?;

    let marke: String = Sha256::digest(klar.as_slice())
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect();
    // Ein früherer Start kann nach dem Sichern abgebrochen sein: Dann gilt dessen Sicherung, wenn sie stimmt.
    let vorhanden = auflisten(tresorordner)?.into_iter().any(|s| {
        s.id.ends_with(&marke)
            && lesen(&sicherungspfad(tresorordner, &s), &s.id, tresor)
                .is_ok_and(|inhalt| *inhalt == *klar)
    });
    if !vorhanden {
        let id = format!("{}-{marke}", Utc::now().format(ZEITFORMAT));
        let ziel = tresorordner.join(format!("{id}{ENDUNG}"));
        let blob = (tresor.schuetzen)(&klar, &id).map_err(|_| Grund::Schluessel)?;
        schreiben(tresorordner, &ziel, &blob, haken)?;
        if *lesen(&ziel, &id, tresor)? != *klar {
            return Err(Grund::Schluessel);
        }
    }
    haken(Schritt::Geprueft)?;
    original.entfernen(gelesen)?;
    haken(Schritt::Entfernt)?;
    Ok(true)
}

fn schreiben(ordner: &Path, ziel: &Path, blob: &[u8], haken: Haken) -> Result<(), Grund> {
    if ziel.exists() {
        return Err(Grund::Datei);
    }
    let mut temp = ziel.as_os_str().to_owned();
    temp.push(TEMP);
    let temp = PathBuf::from(temp);
    let geschrieben = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .and_then(|mut datei| {
            datei.write_all(KENNUNG)?;
            datei.write_all(blob)?;
            datei.sync_all()
        });
    if geschrieben.is_err() {
        // Nur Geheimtext und von uns eben angelegt; gelingt das nicht, räumt der nächste Start auf.
        let _ = std::fs::remove_file(&temp);
        return Err(Grund::Datei);
    }
    haken(Schritt::TempGeschrieben)?;
    std::fs::rename(&temp, ziel).map_err(|_| Grund::Datei)?;
    ordner_festschreiben(ordner)?;
    haken(Schritt::Umbenannt)
}

/// Halbe Sicherungen eines abgebrochenen Starts: nur Geheimtext, das Original steht noch.
fn reste_entfernen(tresorordner: &Path) {
    let Ok(eintraege) = std::fs::read_dir(tresorordner) else {
        return;
    };
    for eintrag in eintraege.flatten() {
        let name = eintrag.file_name().to_string_lossy().into_owned();
        let eigener = name
            .strip_suffix(TEMP)
            .and_then(|n| n.strip_suffix(ENDUNG))
            .is_some_and(|id| zeit_aus_id(id).is_some());
        if eigener && eintrag.file_type().is_ok_and(|t| t.is_file()) {
            let _ = std::fs::remove_file(eintrag.path());
        }
    }
}

/// Ist der Protokollordner selbst oder der App-Ordner darüber ein Verweis? Im Zweifel ja.
pub(crate) fn ordner_umgeleitet(ordner: &Path) -> bool {
    ist_verweis(ordner).unwrap_or(true)
        || ordner
            .parent()
            .is_none_or(|e| ist_verweis(e).unwrap_or(true))
}

fn finden(ordner: &Path) -> Result<Vec<(PathBuf, String)>, Grund> {
    let eintraege = match std::fs::read_dir(ordner) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(_) => return Err(Grund::Ordner),
    };
    let mut gefunden = Vec::new();
    for eintrag in eintraege {
        let eintrag = eintrag.map_err(|_| Grund::Ordner)?;
        let name = eintrag.file_name().to_string_lossy().into_owned();
        let ordner = eintrag.file_type().is_ok_and(|t| t.is_dir());
        if ist_altname(&name) && !ordner {
            gefunden.push((eintrag.path(), name));
        }
    }
    if !gefunden.is_empty() && ordner_umgeleitet(ordner) {
        return Err(Grund::Ordner);
    }
    gefunden.sort();
    Ok(gefunden)
}

fn sichern(quellen: &[PathBuf], tresorordner: &Path, tresor: &Tresor, haken: Haken) -> Ergebnis {
    let mut ergebnis = Ergebnis::default();
    let mut gefunden = Vec::new();
    for ordner in quellen {
        match finden(ordner) {
            Ok(dateien) => gefunden.extend(dateien),
            Err(grund) => ergebnis.fehler(grund),
        }
    }
    if gefunden.is_empty() {
        return ergebnis;
    }
    let _sperre = match sperren(tresorordner) {
        Ok(Some(sperre)) => sperre,
        // Ein zweiter Start arbeitet schon daran und meldet selbst.
        Ok(None) => return ergebnis,
        Err(grund) => {
            ergebnis.fehler(grund);
            return ergebnis;
        }
    };
    reste_entfernen(tresorordner);
    for (pfad, name) in gefunden {
        // Der andere Start kann sie inzwischen gesichert haben.
        if matches!(std::fs::symlink_metadata(&pfad), Err(e) if e.kind() == io::ErrorKind::NotFound)
        {
            continue;
        }
        match eine_sichern(&pfad, &name, tresorordner, tresor, haken) {
            Ok(true) => ergebnis.gesichert += 1,
            Ok(false) => {}
            Err(grund) => ergebnis.fehler(grund),
        }
    }
    ergebnis
}

// ---------------------------------------------------------------- Entscheidung

fn faellig(sicherungen: &[Sicherung], jetzt: i64) -> Vec<String> {
    sicherungen
        .iter()
        // `abs`: Lag die Uhr beim Sichern in der Zukunft, wird trotzdem gefragt.
        .filter(|s| !s.behalten && (jetzt - s.zeit).abs() >= FRIST_TAGE * 86_400)
        .map(|s| s.id.clone())
        .collect()
}

/// Führt `tun` unter der Sperre für genau die genannten Sicherungen aus.
fn fuer_ids(
    tresorordner: &Path,
    ids: &[String],
    tun: impl Fn(&Sicherung, &Path) -> io::Result<()>,
) -> Result<(), Grund> {
    let _sperre = sperren(tresorordner)?.ok_or(Grund::Benutzt)?;
    let mut fehler = None;
    for s in auflisten(tresorordner)? {
        if ids.contains(&s.id) && tun(&s, &sicherungspfad(tresorordner, &s)).is_err() {
            fehler = Some(Grund::Datei);
        }
    }
    fehler.map_or(Ok(()), Err)
}

fn loeschen(tresorordner: &Path, ids: &[String]) -> Result<(), Grund> {
    fuer_ids(tresorordner, ids, |_, pfad| std::fs::remove_file(pfad))
}

fn behalten(tresorordner: &Path, ids: &[String]) -> Result<(), Grund> {
    fuer_ids(tresorordner, ids, |s, pfad| {
        if s.behalten {
            return Ok(());
        }
        std::fs::rename(
            pfad,
            tresorordner.join(format!("{}{BEHALTEN}{ENDUNG}", s.id)),
        )
    })
}

/// Schreibt alle Sicherungen entschlüsselt in den gewählten Ordner, ohne dort etwas zu ersetzen.
fn wiederherstellen(
    tresorordner: &Path,
    ziel: &Path,
    quellen: &[PathBuf],
    tresor: &Tresor,
) -> Result<u32, Grund> {
    // Im Protokollordner würde der nächste Start sie gleich wieder einsammeln.
    let echt = std::fs::canonicalize(ziel).map_err(|_| Grund::Ordner)?;
    if quellen
        .iter()
        .any(|q| std::fs::canonicalize(q).is_ok_and(|q| q == echt))
    {
        return Err(Grund::Ordner);
    }
    let _sperre = sperren(tresorordner)?.ok_or(Grund::Benutzt)?;
    let (mut anzahl, mut fehler) = (0, None);
    for s in auflisten(tresorordner)? {
        let ergebnis = lesen(&sicherungspfad(tresorordner, &s), &s.id, tresor)
            .and_then(|klar| ausschreiben(&klar, ziel));
        match ergebnis {
            Ok(()) => anzahl += 1,
            Err(grund) => fehler = Some(grund),
        }
    }
    fehler.map_or(Ok(anzahl), Err)
}

fn ausschreiben(klar: &[u8], ziel: &Path) -> Result<(), Grund> {
    let ende = klar
        .iter()
        .position(|b| *b == b'\n')
        .ok_or(Grund::Schluessel)?;
    let herkunft: Herkunft =
        serde_json::from_slice(&klar[..ende]).map_err(|_| Grund::Schluessel)?;
    // Der Name stammt aus der Sicherung: nur ein reiner Dateiname darf in den Ordner.
    if Path::new(&herkunft.name).file_name() != Some(herkunft.name.as_ref())
        || !ist_altname(&herkunft.name)
    {
        return Err(Grund::Unklar);
    }
    for nr in 1..1000 {
        let name = if nr == 1 {
            herkunft.name.clone()
        } else {
            format!("{} ({nr})", herkunft.name)
        };
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(ziel.join(name))
        {
            Ok(mut datei) => {
                return datei
                    .write_all(&klar[ende + 1..])
                    .and_then(|()| datei.sync_all())
                    .map_err(|_| Grund::Datei)
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(_) => break,
        }
    }
    Err(Grund::Datei)
}

// ---------------------------------------------------------------- App

struct Orte {
    quellen: Vec<PathBuf>,
    tresor: PathBuf,
}

fn orte(app: &AppHandle) -> Result<Orte, Grund> {
    let eigener = crate::portable::app_log_dir(app).map_err(|_| Grund::Ordner)?;
    let daten = match crate::portable::data_dir() {
        Some(ordner) => ordner.clone(),
        // Lokal statt servergespeichert: Der Altbestand verlässt den Rechner nicht.
        None => app.path().app_local_data_dir().map_err(|_| Grund::Ordner)?,
    };
    Ok(Orte {
        quellen: quellordner(&eigener, crate::portable::is_portable()),
        tresor: daten.join("altprotokolle"),
    })
}

/// Einmal je Start, im Hintergrund. Das Ergebnis holt die Oberfläche über `altprotokolle_stand`.
pub fn starten(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let ergebnis = match orte(&app) {
            Ok(o) => sichern(&o.quellen, &o.tresor, &SYSTEM, &|_| Ok(())),
            Err(grund) => Ergebnis {
                fehler: vec![grund],
                ..Default::default()
            },
        };
        if ergebnis != Ergebnis::default() {
            log::info!(
                "Alte Protokolle: {} gesichert, offen wegen {:?}",
                ergebnis.gesichert,
                ergebnis.fehler
            );
        }
        *LAUF.lock().unwrap_or_else(|e| e.into_inner()) = Some(ergebnis);
        let _ = app.emit(EREIGNIS, ());
        // Danach, weil beide dieselbe Sperre brauchen.
        if let Ok(o) = orte(&app) {
            if !crate::protokolle_aufraeumen::aufraeumen(&o.quellen[0], &o.tresor) {
                crate::protokolldatei::melden(crate::protokolldatei::Stoerung::Aufraeumen);
            }
        }
    });
}

async fn im_hintergrund<T: Send + 'static>(
    tun: impl FnOnce() -> Result<T, Grund> + Send + 'static,
) -> Result<T, Grund> {
    tauri::async_runtime::spawn_blocking(tun)
        .await
        .unwrap_or(Err(Grund::Datei))
}

#[specta::specta]
#[tauri::command]
pub async fn altprotokolle_stand(app: AppHandle) -> Result<Stand, Grund> {
    im_hintergrund(move || {
        let lauf = LAUF.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let sicherungen = auflisten(&orte(&app)?.tresor)?;
        Ok(Stand {
            fertig: lauf.is_some(),
            faellig: faellig(&sicherungen, Utc::now().timestamp()),
            sicherungen,
            gesichert: lauf.as_ref().map_or(0, |l| l.gesichert),
            fehler: lauf.map_or_else(Vec::new, |l| l.fehler),
        })
    })
    .await
}

/// Endgültig. Nur nach ausdrücklicher Bestätigung in der Oberfläche, und nur die dort gezeigten.
#[specta::specta]
#[tauri::command]
pub async fn altprotokolle_loeschen(app: AppHandle, ids: Vec<String>) -> Result<(), Grund> {
    im_hintergrund(move || loeschen(&orte(&app)?.tresor, &ids)).await
}

#[specta::specta]
#[tauri::command]
pub async fn altprotokolle_behalten(app: AppHandle, ids: Vec<String>) -> Result<(), Grund> {
    im_hintergrund(move || behalten(&orte(&app)?.tresor, &ids)).await
}

/// Entschlüsselt alle Sicherungen in den gewählten Ordner; die Sicherungen bleiben.
#[specta::specta]
#[tauri::command]
pub async fn altprotokolle_wiederherstellen(app: AppHandle, ziel: String) -> Result<u32, Grund> {
    im_hintergrund(move || {
        let o = orte(&app)?;
        wiederherstellen(&o.tresor, Path::new(&ziel), &o.quellen, &SYSTEM)
    })
    .await
}

#[cfg(test)]
mod tests;
