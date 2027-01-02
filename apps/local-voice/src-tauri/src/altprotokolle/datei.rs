//! Eine alte Protokolldatei erkennen, ihre Fassung festhalten und genau diese Fassung löschen (lva#1412).
//!
//! Gelesen wird nur, um Herkunft und Fingerabdruck zu bestimmen. Kein Inhalt verlässt dieses Modul.
use super::Grund;
use crate::protokolldatei::ist_eigene;
use crate::protokolle_aufraeumen::{laeuft, Inhalt, Pruefer};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, BufRead, BufReader, Seek};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Wer die Datei geschrieben hat; davon hängen erlaubte Namen und der Herkunftsnachweis ab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Art {
    /// `handy.log` samt Kopien, auch aus der Zeit als „Sprechstift“.
    App,
    /// Ausgabe von llama-server.
    Sprachmodell,
    /// Ausgabe von Fish-Speech.
    Stimmserver,
    /// Protokoll eines Programmstarts nach heutigem Muster (lva#1356).
    Lauf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quelle {
    pub ordner: PathBuf,
    pub art: Art,
}

/// Die Orte, an denen diese App und ihre Vorgängerin protokolliert haben. Portabel liegt alles neben dem Programm.
pub fn quellen(logs: &Path, daten: &Path, portabel: bool) -> Vec<Quelle> {
    use crate::appdata_migration::{NEW_IDENTIFIER, OLD_IDENTIFIER};
    let eigene = [
        (logs.to_path_buf(), Art::App),
        (daten.join("llm"), Art::Sprachmodell),
        (daten.to_path_buf(), Art::Stimmserver),
    ];
    let mut alle = Vec::new();
    for (ordner, art) in eigene {
        // Windows: `<Local>\<Kennung>\logs`, Mac: `~/Library/Logs/<Kennung>`.
        let frueher: PathBuf = ordner
            .iter()
            .map(|teil| {
                if teil == NEW_IDENTIFIER {
                    OLD_IDENTIFIER.as_ref()
                } else {
                    teil
                }
            })
            .collect();
        let gab_es = !portabel && frueher != ordner;
        alle.push(Quelle { ordner, art });
        if art == Art::App {
            // Diese Namen vergibt erst die heutige App.
            alle.push(Quelle {
                ordner: logs.to_path_buf(),
                art: Art::Lauf,
            });
        }
        if gab_es {
            alle.push(Quelle {
                ordner: frueher,
                art,
            });
        }
    }
    alle
}

// ---------------------------------------------------------------- Name und Herkunft

/// `0` steht für eine Ziffer.
const NAMEN_APP: [&str; 18] = [
    "handy.log",
    // So benennt das Protokoll-Plugin beim Drehen um.
    "handy_0000-00-00_00-00-00.log",
    "handy_0000-00-00_00-00-00.log.bak",
    // Von Hand oder vom Bereinigungsskript weggelegt.
    "handy.log.vor-m3-0000-00-00",
    "handy.log.bak",
    "handy.log.alt",
    "handy.log.old",
    "handy.log.0",
    // Kopien aus Explorer und Finder.
    "handy - kopie.log",
    "handy - kopie (0).log",
    "handy - copy.log",
    "handy - copy (0).log",
    "handy (0).log",
    "handy kopie.log",
    "handy kopie 0.log",
    "handy copy.log",
    "handy copy 0.log",
    "handy 0.log",
];

fn passt(name: &str, muster: &str) -> bool {
    name.len() == muster.len()
        && name.bytes().zip(muster.bytes()).all(|(n, m)| match m {
            b'0' => n.is_ascii_digit(),
            _ => n == m,
        })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Name {
    /// So haben wir, das Protokoll-Plugin oder der Dateimanager die Datei benannt.
    Genau,
    /// Sieht nur so aus. Zählt allein mit nachgewiesener Herkunft und ist nie löschbar.
    Aehnlich,
}

pub fn name_einordnen(name: &str, art: Art) -> Option<Name> {
    if art == Art::Lauf {
        return ist_eigene(name).then_some(Name::Genau);
    }
    let klein = name.to_lowercase();
    let genau: &[&str] = match art {
        Art::App => &NAMEN_APP,
        Art::Sprachmodell => &[
            "server.log",
            "server.crash.log",
            "embed-server.log",
            "embed-server.crash.log",
        ],
        Art::Stimmserver => &["fish-speech-start.log"],
        Art::Lauf => &[],
    };
    if genau.iter().any(|m| passt(&klein, m)) {
        return Some(Name::Genau);
    }
    let aehnlich = art == Art::App
        && klein
            .strip_prefix("handy")
            .is_some_and(|r| r.starts_with(['.', '_', ' ', '-', '(']) && r.contains(".log"));
    aehnlich.then_some(Name::Aehnlich)
}

/// Unter diesen Namen hat die App früher protokolliert.
const EIGENE_CRATES: [&[u8]; 4] = [
    b"local_voice_ai_lib",
    b"local_voice_ai",
    b"sprechstift_app_lib",
    b"sprechstift",
];

/// Weist die Zeile die Herkunft nach? Dafür braucht es einen vollständigen Kopf
/// `[2026-08-17][12:03:04][<unser Modul>][INFO] `. Die Server schreiben nichts, was nur von uns stammen kann: Ihre
/// Ausgaben zeigt die App an, löscht sie aber nie.
fn ist_herkunft(zeile: &[u8], art: Art) -> bool {
    match art {
        Art::Sprachmodell | Art::Stimmserver | Art::Lauf => false,
        Art::App => {
            const ZEIT: &[u8] = b"[0000-00-00][00:00:00][";
            if zeile.len() <= ZEIT.len()
                || !zeile.iter().zip(ZEIT).all(|(z, m)| match m {
                    b'0' => z.is_ascii_digit(),
                    _ => z == m,
                })
            {
                return false;
            }
            let rest = &zeile[ZEIT.len()..];
            let Some(ende) = rest.iter().position(|b| *b == b']') else {
                return false;
            };
            let (modul, rest) = rest.split_at(ende);
            let eigenes = EIGENE_CRATES.iter().any(|k| {
                modul
                    .strip_prefix(*k)
                    .is_some_and(|r| r.is_empty() || r.starts_with(b"::"))
            });
            eigenes
                && [
                    &b"][ERROR] "[..],
                    b"][WARN] ",
                    b"][INFO] ",
                    b"][DEBUG] ",
                    b"][TRACE] ",
                ]
                .iter()
                .any(|stufe| rest.starts_with(stufe))
        }
    }
}

// ---------------------------------------------------------------- Fassung

/// Welche Datei in welchem Zustand. Ändert sich irgendetwas davon, ist es eine andere Fassung.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fassung {
    pub volume: String,
    pub datei: String,
    pub groesse: u64,
    /// Nanosekunden seit 1970.
    pub geaendert: i64,
    /// SHA-256 über den Inhalt. Fehlt, wenn die Datei nicht gelesen wurde.
    pub sha256: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Fund {
    pub name: String,
    pub ordner: PathBuf,
    pub art: Art,
    pub fassung: Fassung,
    /// Warum die App diese Datei nicht löscht.
    pub hindernis: Option<Grund>,
    /// Nur bei `Art::Lauf` und gelesener Datei.
    pub inhalt: Option<Inhalt>,
    /// Darüber soll jemand entscheiden. Unauffällig ist nur, was ein Lauf von selbst hinterlässt.
    pub auffaellig: bool,
}

impl Fund {
    pub fn pfad(&self) -> PathBuf {
        self.ordner.join(&self.name)
    }
}

fn geaendert(meta: &Metadata) -> i64 {
    let zeit = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    let ns = match zeit.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_nanos()),
        Err(e) => i64::try_from(e.duration().as_nanos()).map(|n| -n),
    };
    ns.unwrap_or(i64::MAX)
}

/// Das oberste Glied des Pfads, das ein Verweis oder eine Junction ist. Dahinter wird nichts geöffnet.
/// `Err(NotFound)`: Ein Glied fehlt, bis dahin ist keines umgeleitet.
pub fn umleitung(pfad: &Path) -> io::Result<Option<PathBuf>> {
    let mut glieder: Vec<&Path> = pfad
        .ancestors()
        .filter(|g| !g.as_os_str().is_empty())
        .collect();
    glieder.reverse();
    for glied in glieder {
        // Unter Windows gelten auch Junctions als Verweis, Cloud-Platzhalter (OneDrive) nicht.
        if std::fs::symlink_metadata(glied)?.file_type().is_symlink() {
            return Ok(Some(glied.to_path_buf()));
        }
    }
    Ok(None)
}

// ---------------------------------------------------------------- Offene Datei

/// Was das System über die offene Datei sagt.
struct Merkmale {
    volume: String,
    datei: String,
    hindernis: Option<Grund>,
}

fn grund_von(e: &io::Error) -> Grund {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    if cfg!(windows) && e.raw_os_error() == Some(ERROR_SHARING_VIOLATION) {
        Grund::Benutzt
    } else {
        Grund::Unlesbar
    }
}

#[cfg(windows)]
mod system {
    use super::*;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::os::windows::io::AsRawHandle;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        FileDispositionInfo, FileIdInfo, FileStreamInfo, GetFileInformationByHandle,
        GetFileInformationByHandleEx, GetFinalPathNameByHandleW, GetLongPathNameW, LockFileEx,
        SetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_DISPOSITION_INFO,
        FILE_ID_INFO, GETFINALPATHNAMEBYHANDLE_FLAGS, LOCKFILE_EXCLUSIVE_LOCK,
        LOCKFILE_FAIL_IMMEDIATELY, LOCK_FILE_FLAGS,
    };
    use windows::Win32::System::IO::OVERLAPPED;

    pub const KANN_LOESCHEN: bool = true;

    const GENERIC_READ: u32 = 0x8000_0000;
    const DELETE: u32 = 0x0001_0000;
    const ALLES_TEILEN: u32 = 0x1 | 0x2 | 0x4;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const VERZEICHNIS: u32 = 0x10;
    const REPARSE: u32 = 0x400;
    /// OFFLINE, RECALL_ON_OPEN, RECALL_ON_DATA_ACCESS: Lesen würde die Datei herunterladen.
    const NUR_IN_DER_CLOUD: u32 = 0x1000 | 0x4_0000 | 0x40_0000;

    pub fn nur_in_der_cloud(meta: &Metadata) -> bool {
        meta.file_attributes() & NUR_IN_DER_CLOUD != 0
    }

    /// `allein`: ohne jede Freigabe und mit Löschrecht. Solange diese Öffnung besteht, kann niemand schreiben,
    /// umbenennen oder löschen; hat ein anderes Programm die Datei offen, scheitert sie.
    pub fn oeffnen(pfad: &Path, allein: bool) -> Result<File, Grund> {
        let (rechte, teilen) = if allein {
            (GENERIC_READ | DELETE, 0)
        } else {
            (GENERIC_READ, ALLES_TEILEN)
        };
        let mut versuch = 0;
        loop {
            match OpenOptions::new()
                .access_mode(rechte)
                .share_mode(teilen)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(pfad)
                .map_err(|e| grund_von(&e))
            {
                // Virenscanner halten Dateien oft nur kurz offen.
                Err(Grund::Benutzt) if versuch < 5 => {
                    versuch += 1;
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                ergebnis => return ergebnis,
            }
        }
    }

    fn handle(datei: &File) -> HANDLE {
        HANDLE(datei.as_raw_handle())
    }

    /// Sperrt ein Byte weit hinter jedem möglichen Ende. Anders als eine Sperre der ganzen Datei hält das keinen
    /// Leser ab.
    fn marke_sperren(datei: &File, art: LOCK_FILE_FLAGS) -> io::Result<()> {
        let mut ab = OVERLAPPED::default();
        ab.Anonymous.Anonymous.OffsetHigh = 0x4000_0000;
        // SAFETY: gültiges, synchrones Handle, `ab` lebt über den Aufruf hinaus.
        unsafe { LockFileEx(handle(datei), art, None, 1, 0, &mut ab) }.map_err(io::Error::other)
    }

    pub fn lauf_sperren(datei: &File) -> io::Result<()> {
        marke_sperren(datei, LOCKFILE_EXCLUSIVE_LOCK)
    }

    pub fn lauf_endete(datei: &File) -> bool {
        marke_sperren(datei, LOCKFILE_FAIL_IMMEDIATELY).is_ok()
    }

    fn breit(pfad: &Path) -> Vec<u16> {
        pfad.as_os_str().encode_wide().chain([0]).collect()
    }

    /// Ruft eine Win32-Funktion, die in einen Puffer schreibt und die nötige Länge liefert.
    fn text(mut lies: impl FnMut(&mut [u16]) -> u32) -> Option<String> {
        let mut puffer = vec![0u16; 1024];
        for _ in 0..3 {
            let n = lies(&mut puffer) as usize;
            if n == 0 {
                return None;
            }
            if n < puffer.len() {
                return std::ffi::OsString::from_wide(&puffer[..n])
                    .into_string()
                    .ok();
            }
            puffer.resize(n + 1, 0);
        }
        None
    }

    fn ohne_vorsatz(pfad: &str) -> String {
        match pfad.strip_prefix(r"\\?\UNC\") {
            Some(rest) => format!(r"\\{rest}"),
            None => pfad.strip_prefix(r"\\?\").unwrap_or(pfad).to_string(),
        }
        .to_lowercase()
    }

    /// Liegt die offene Datei wirklich unter diesem Pfad, ohne Umleitung in einem Ordner darüber? Kurznamen (8.3)
    /// sind erlaubt. Netzpfade und zugeordnete Laufwerke fallen durch, dort wird nur angezeigt.
    fn liegt_hier(datei: &File, pfad: &Path) -> bool {
        let erwartet = breit(pfad);
        // SAFETY: nullterminierter Pfad und Puffer leben über den Aufruf hinaus.
        let lang = text(|p| unsafe { GetLongPathNameW(PCWSTR(erwartet.as_ptr()), Some(p)) });
        // SAFETY: gültiges Handle der offenen Datei.
        let echt = text(|p| unsafe {
            GetFinalPathNameByHandleW(handle(datei), p, GETFINALPATHNAMEBYHANDLE_FLAGS(0))
        });
        matches!((lang, echt), (Some(l), Some(e)) if ohne_vorsatz(&l) == ohne_vorsatz(&e))
    }

    /// Hat die Datei außer ihrem Inhalt weitere Datenströme? Im Zweifel ja.
    fn hat_zusatz(datei: &File) -> bool {
        // FILE_STREAM_INFO: u32 Abstand zum nächsten, u32 Namenslänge in Bytes, i64 Größe, i64 belegt, Name.
        const NAME_AB: usize = 24;
        // u64, damit der Puffer passend ausgerichtet ist.
        let mut puffer = vec![0u64; 1024];
        // SAFETY: gültiges Handle, Zeiger und Länge gehören zu `puffer`.
        let gelesen = unsafe {
            GetFileInformationByHandleEx(
                handle(datei),
                FileStreamInfo,
                puffer.as_mut_ptr().cast(),
                (puffer.len() * 8) as u32,
            )
        };
        if gelesen.is_err() {
            return true;
        }
        let bytes: Vec<u8> = puffer.iter().flat_map(|w| w.to_ne_bytes()).collect();
        let zahl = |ab: usize| u32::from_ne_bytes(bytes[ab..ab + 4].try_into().unwrap()) as usize;
        let erwartet: Vec<u8> = "::$DATA"
            .encode_utf16()
            .flat_map(|c| c.to_ne_bytes())
            .collect();
        let laenge = zahl(4);
        zahl(0) != 0 || laenge != erwartet.len() || bytes[NAME_AB..NAME_AB + laenge] != erwartet[..]
    }

    pub fn merkmale(datei: &File, pfad: &Path) -> io::Result<Merkmale> {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: gültiges Handle der offenen Datei, `info` lebt über den Aufruf hinaus.
        unsafe { GetFileInformationByHandle(handle(datei), &mut info) }
            .map_err(io::Error::other)?;
        let mut id = FILE_ID_INFO::default();
        // SAFETY: wie oben, die Größe gehört zu `id`.
        unsafe {
            GetFileInformationByHandleEx(
                handle(datei),
                FileIdInfo,
                (&mut id as *mut FILE_ID_INFO).cast(),
                std::mem::size_of::<FILE_ID_INFO>() as u32,
            )
        }
        .map_err(io::Error::other)?;
        let hindernis =
            if info.dwFileAttributes & (VERZEICHNIS | REPARSE) != 0 || !liegt_hier(datei, pfad) {
                Some(Grund::Verweis)
            } else if info.nNumberOfLinks != 1 {
                Some(Grund::MehrereNamen)
            } else if hat_zusatz(datei) {
                Some(Grund::Zusatz)
            } else {
                None
            };
        Ok(Merkmale {
            volume: format!("{:016x}", id.VolumeSerialNumber),
            datei: format!("{:032x}", u128::from_le_bytes(id.FileId.Identifier)),
            hindernis,
        })
    }

    /// Löscht das geöffnete Objekt über sein Handle, nicht über den Pfad.
    pub fn entfernen(datei: File, _pfad: &Path) -> Result<(), Grund> {
        let info = FILE_DISPOSITION_INFO { DeleteFile: true };
        // SAFETY: Handle mit DELETE-Recht, Zeiger und Größe gehören zu `info`.
        unsafe {
            SetFileInformationByHandle(
                handle(&datei),
                FileDispositionInfo,
                (&info as *const FILE_DISPOSITION_INFO).cast(),
                std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        }
        .map_err(|_| Grund::Datei)
        // Mit dem Schließen des Handles verschwindet die Datei.
    }
}

#[cfg(not(windows))]
mod system {
    use super::*;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

    /// Hier lässt sich nicht über die offene Datei löschen, nur über den Pfad, und der kann dazwischen ausgetauscht
    /// werden. Deshalb zeigt die App nur an. Die Tests löschen trotzdem, damit der Ablauf auch hier geprüft ist.
    pub const KANN_LOESCHEN: bool = cfg!(test);

    pub fn nur_in_der_cloud(_: &Metadata) -> bool {
        false
    }

    pub fn oeffnen(pfad: &Path, _allein: bool) -> Result<File, Grund> {
        OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(pfad)
            .map_err(|e| grund_von(&e))
    }

    pub fn lauf_sperren(datei: &File) -> io::Result<()> {
        datei.lock()
    }

    pub fn lauf_endete(datei: &File) -> bool {
        datei.try_lock_shared().is_ok()
    }

    pub fn merkmale(datei: &File, _pfad: &Path) -> io::Result<Merkmale> {
        let m = datei.metadata()?;
        Ok(Merkmale {
            volume: format!("{:016x}", m.dev()),
            datei: format!("{:032x}", m.ino()),
            hindernis: if !m.is_file() {
                Some(Grund::Verweis)
            } else if m.nlink() != 1 {
                Some(Grund::MehrereNamen)
            } else {
                None
            },
        })
    }

    #[cfg(test)]
    pub fn entfernen(_datei: File, pfad: &Path) -> Result<(), Grund> {
        std::fs::remove_file(pfad).map_err(|_| Grund::Datei)
    }

    #[cfg(not(test))]
    pub fn entfernen(_datei: File, _pfad: &Path) -> Result<(), Grund> {
        Err(Grund::Datei)
    }
}

pub use system::KANN_LOESCHEN;

/// Was der Inhalt über die Datei sagt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Befund {
    Nachgewiesen,
    Nicht,
    /// `true`: Protokollzeilen der App stehen darin, etwa in einem früheren Format.
    Lauf(Inhalt, bool),
}

impl Befund {
    /// Warum die App sie dem Inhalt nach nicht löscht, auch nicht auf Wunsch.
    fn hindernis(self) -> Option<Grund> {
        match self {
            Self::Nachgewiesen | Self::Lauf(Inhalt::Vollstaendig | Inhalt::Unvollstaendig, _) => {
                None
            }
            Self::Lauf(Inhalt::Geaendert, _) => Some(Grund::Geaendert),
            Self::Nicht | Self::Lauf(Inhalt::Fremd, _) => Some(Grund::Herkunft),
        }
    }
}

/// Liest die offene Datei einmal ganz: Fassung und was sie ist.
fn lesen(
    datei: &mut File,
    merkmale: &Merkmale,
    name: &str,
    art: Art,
) -> Result<(Fassung, Befund), Grund> {
    let vorher = datei.metadata().map_err(|_| Grund::Unlesbar)?;
    datei.rewind().map_err(|_| Grund::Unlesbar)?;
    let mut leser = BufReader::with_capacity(1 << 16, &mut *datei);
    let (mut summe, mut nachgewiesen, mut zeile) = (Sha256::new(), false, Vec::new());
    let mut pruefer = Pruefer::neu(name, &merkmale.volume, &merkmale.datei);
    loop {
        zeile.clear();
        let n = leser
            .read_until(b'\n', &mut zeile)
            .map_err(|_| Grund::Unlesbar)?;
        if n == 0 {
            break;
        }
        summe.update(&zeile);
        nachgewiesen = nachgewiesen || ist_herkunft(&zeile, art);
        if art == Art::Lauf {
            pruefer.zeile(&zeile);
            nachgewiesen = nachgewiesen || ist_herkunft(&zeile, Art::App);
        }
    }
    drop(leser);
    let nachher = datei.metadata().map_err(|_| Grund::Unlesbar)?;
    if vorher.len() != nachher.len() || geaendert(&vorher) != geaendert(&nachher) {
        // Jemand schreibt gerade hinein, etwa eine ältere Version.
        return Err(Grund::Benutzt);
    }
    let fassung = Fassung {
        volume: merkmale.volume.clone(),
        datei: merkmale.datei.clone(),
        groesse: nachher.len(),
        geaendert: geaendert(&nachher),
        sha256: Some(
            summe
                .finalize()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
        ),
    };
    let befund = match (art, nachgewiesen) {
        (Art::Lauf, _) => Befund::Lauf(pruefer.ergebnis(), nachgewiesen),
        (_, true) => Befund::Nachgewiesen,
        (_, false) => Befund::Nicht,
    };
    Ok((fassung, befund))
}

/// Betrachtet einen Verzeichniseintrag. `None`: keine alte Protokolldatei oder leer.
pub fn untersuchen(ordner: &Path, name: &str, art: Art) -> Option<Fund> {
    let einordnung = name_einordnen(name, art)?;
    let pfad = ordner.join(name);
    // Vor der Größe: Endet der Lauf danach, steht sie fest.
    if art == Art::Lauf && laeuft(&pfad) {
        return None;
    }
    let meta = match std::fs::symlink_metadata(&pfad) {
        Ok(meta) if meta.is_dir() || (meta.is_file() && meta.len() == 0) => return None,
        Ok(meta) => meta,
        Err(_) => return None,
    };
    let fund = |fassung, hindernis, inhalt, auffaellig| {
        Some(Fund {
            name: name.to_string(),
            ordner: ordner.to_path_buf(),
            art,
            fassung,
            hindernis,
            inhalt,
            auffaellig,
        })
    };
    // Nicht geöffnet: Die Fassung steht nur aus dem Verzeichnis fest und reicht nie zum Löschen.
    let ungelesen = Fassung {
        volume: String::new(),
        datei: String::new(),
        groesse: meta.len(),
        geaendert: geaendert(&meta),
        sha256: None,
    };
    let gelesen = if !meta.is_file() {
        Err(Grund::Verweis)
    } else if system::nur_in_der_cloud(&meta) {
        Err(Grund::Cloud)
    } else {
        system::oeffnen(&pfad, false).and_then(|mut datei| {
            let merkmale = system::merkmale(&datei, &pfad).map_err(|_| Grund::Unlesbar)?;
            if merkmale.hindernis == Some(Grund::Verweis) {
                return Err(Grund::Verweis);
            }
            let (fassung, befund) = lesen(&mut datei, &merkmale, name, art)?;
            Ok((fassung, befund, merkmale.hindernis))
        })
    };
    match (gelesen, einordnung) {
        (Ok((_, Befund::Nicht, _)), Name::Aehnlich) => None,
        (Ok((fassung, _, _)), Name::Aehnlich) => fund(fassung, Some(Grund::Name), None, true),
        (Ok((fassung, befund, hindernis)), Name::Genau) => {
            let (inhalt, auffaellig) = match befund {
                Befund::Lauf(inhalt, von_uns) => {
                    let gewohnt = von_uns || inhalt != Inhalt::Fremd;
                    let veraendert = inhalt == Inhalt::Geaendert || hindernis.is_some();
                    (Some(inhalt), veraendert || !gewohnt)
                }
                Befund::Nachgewiesen | Befund::Nicht => (None, true),
            };
            fund(
                fassung,
                befund.hindernis().or(hindernis),
                inhalt,
                auffaellig,
            )
        }
        (Err(grund), _) => fund(ungelesen, Some(grund), None, true),
    }
}

/// Merkt an der offenen Datei, dass dieser Prozess sie schreibt. Endet mit dem Prozess, auch nach einem Absturz.
pub fn lauf_sperren(datei: &File) -> io::Result<()> {
    system::lauf_sperren(datei)
}

/// Schreibt kein Prozess dieser App mehr in die Datei? Wer sie nur liest, zählt nicht.
pub fn lauf_endete(datei: &File) -> bool {
    system::lauf_endete(datei)
}

/// Öffnet die Datei allein für diese App. Scheitert, solange irgendjemand sie offen hat, und folgt keinem Verweis.
pub fn allein_oeffnen(pfad: &Path) -> Result<File, Grund> {
    oeffnen(pfad, true)
}

/// Öffnet die Datei neben anderen Programmen und folgt keinem Verweis.
pub fn lesend_oeffnen(pfad: &Path) -> Result<File, Grund> {
    oeffnen(pfad, false)
}

fn oeffnen(pfad: &Path, allein: bool) -> Result<File, Grund> {
    match std::fs::symlink_metadata(pfad) {
        Ok(m) if m.file_type().is_symlink() => return Err(Grund::Verweis),
        Ok(m) if system::nur_in_der_cloud(&m) => return Err(Grund::Cloud),
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(Grund::Geaendert),
        Err(_) => return Err(Grund::Unlesbar),
    }
    system::oeffnen(pfad, allein)
}

/// Volume und Dateinummer der offenen Datei. `Err`: Sie ist nicht eindeutig diese eine gewöhnliche Datei.
pub fn kennung(datei: &File, pfad: &Path) -> Result<(String, String), Grund> {
    let m = system::merkmale(datei, pfad).map_err(|_| Grund::Unlesbar)?;
    m.hindernis.map_or(Ok((m.volume, m.datei)), Err)
}

/// Entfernt die offene Datei.
pub fn entfernen(datei: File, pfad: &Path) -> Result<(), Grund> {
    system::entfernen(datei, pfad)?;
    match std::fs::symlink_metadata(pfad) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        _ => Err(Grund::Datei),
    }
}

/// Löscht die Datei nur, wenn sie noch genau die bestätigte Fassung ist. Im Zweifel bleibt sie.
pub fn loeschen(fund: &Fund) -> Result<(), Grund> {
    if !KANN_LOESCHEN || fund.hindernis.is_some() {
        return Err(fund.hindernis.unwrap_or(Grund::Datei));
    }
    if name_einordnen(&fund.name, fund.art) != Some(Name::Genau) {
        return Err(Grund::Name);
    }
    match umleitung(&fund.ordner) {
        Ok(None) => {}
        Ok(Some(_)) => return Err(Grund::Verweis),
        Err(_) => return Err(Grund::Geaendert),
    }
    let pfad = fund.pfad();
    let mut datei = allein_oeffnen(&pfad)?;
    let pruefen = |datei: &File| {
        let m = system::merkmale(datei, &pfad).map_err(|_| Grund::Unlesbar)?;
        m.hindernis.map_or(Ok(m), Err)
    };
    let merkmale = pruefen(&datei)?;
    let (fassung, befund) = lesen(&mut datei, &merkmale, &fund.name, fund.art)?;
    if fassung != fund.fassung {
        return Err(Grund::Geaendert);
    }
    if let Some(grund) = befund.hindernis() {
        return Err(grund);
    }
    // Nach dem Lesen noch einmal: Zusatzströme und weitere Namen können inzwischen dazugekommen sein.
    pruefen(&datei)?;
    entfernen(datei, &pfad)
}
