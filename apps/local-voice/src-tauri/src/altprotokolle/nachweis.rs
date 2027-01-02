//! Der lokale Nachweis: was wann über welche Dateifassung entschieden wurde und was daraus wurde (lva#1412).
//!
//! Eine Zeile JSON je Datei und Vorgang, nur angehängt. Enthält Ordner, Name, Größe, Zeit und Fingerabdruck, nie
//! Inhalt. Die Länge der Datei dient zugleich als Stand: Jede neue Entscheidung macht ältere Listen ungültig.
use super::datei::{umleitung, Fassung, Fund};
use super::Grund;
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const DATEI: &str = "entscheidungen.jsonl";
const SPERRE: &str = "sperre";
/// So lange wartet ein zweites Fenster auf das erste.
const MAX_WARTEN: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Vorgang {
    Spaeter,
    Behalten,
    /// Zweite Bestätigung erteilt, steht vor dem Löschen auf dem Datenträger.
    Bestaetigt,
    Geloescht,
    Fehlgeschlagen,
    /// Nach der Bestätigung brach die App ab, die Datei ist noch da.
    Abgebrochen,
    /// Nach der Bestätigung brach die App ab, die Datei ist weg.
    Verschwunden,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Eintrag {
    /// Sekunden seit 1970.
    pub zeit: i64,
    pub app: String,
    pub vorgang: Vorgang,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grund: Option<Grund>,
    pub ordner: PathBuf,
    pub name: String,
    #[serde(flatten)]
    pub fassung: Fassung,
}

impl Eintrag {
    pub fn neu(fund: &Fund, vorgang: Vorgang, grund: Option<Grund>, zeit: i64) -> Self {
        Self {
            zeit,
            app: env!("CARGO_PKG_VERSION").to_string(),
            vorgang,
            grund,
            ordner: fund.ordner.clone(),
            name: fund.name.clone(),
            fassung: fund.fassung.clone(),
        }
    }

    pub fn meint(&self, fund: &Fund) -> bool {
        self.name == fund.name && self.ordner == fund.ordner && self.fassung == fund.fassung
    }

    pub fn pfad(&self) -> PathBuf {
        self.ordner.join(&self.name)
    }
}

#[derive(Default)]
pub struct Stand {
    pub eintraege: Vec<Eintrag>,
    pub laenge: u64,
}

impl Stand {
    /// Der jüngste Eintrag zu genau dieser Fassung.
    pub fn zuletzt(&self, fund: &Fund) -> Option<&Eintrag> {
        self.eintraege.iter().rev().find(|e| e.meint(fund))
    }

    /// Bestätigungen, zu denen kein Ergebnis steht.
    pub fn offene_bestaetigungen(&self) -> Vec<Eintrag> {
        let gleich = |a: &Eintrag, b: &Eintrag| a.pfad() == b.pfad() && a.fassung == b.fassung;
        self.eintraege
            .iter()
            .enumerate()
            .filter(|(i, e)| {
                e.vorgang == Vorgang::Bestaetigt
                    && !self.eintraege[i + 1..].iter().any(|f| gleich(e, f))
            })
            .map(|(_, e)| e.clone())
            .collect()
    }
}

pub struct Nachweis {
    ordner: PathBuf,
}

/// Solange sie lebt, entscheidet kein anderes Fenster und kein anderer Prozess. Endet auch mit einem Absturz.
pub struct Sperre {
    _datei: File,
}

impl Sperre {
    /// Sperrt den vorhandenen Ordner. Wer hinter Verweisen nichts tun will, prüft das vorher.
    pub fn nehmen(ordner: &Path, frist: Duration) -> Result<Self, Grund> {
        let pfad = ordner.join(SPERRE);
        let datei = match OpenOptions::new().write(true).create_new(true).open(&pfad) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Nachweis::gewoehnlich(&pfad)
                .and_then(|()| OpenOptions::new().write(true).open(&pfad)),
            ergebnis => ergebnis,
        }
        .map_err(|_| Grund::Nachweis)?;
        let seit = Instant::now();
        loop {
            match datei.try_lock() {
                Ok(()) => return Ok(Self { _datei: datei }),
                Err(TryLockError::WouldBlock) if seit.elapsed() < frist => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(TryLockError::WouldBlock) => return Err(Grund::Benutzt),
                Err(TryLockError::Error(_)) => return Err(Grund::Nachweis),
            }
        }
    }
}

impl Nachweis {
    pub fn neu(ordner: PathBuf) -> Self {
        Self { ordner }
    }

    pub fn pfad(&self) -> PathBuf {
        self.ordner.join(DATEI)
    }

    fn gewoehnlich(pfad: &Path) -> io::Result<()> {
        if std::fs::symlink_metadata(pfad)?.is_file() {
            Ok(())
        } else {
            Err(io::Error::other("keine gewöhnliche Datei"))
        }
    }

    pub fn lesen(&self) -> Result<Stand, Grund> {
        let gelesen = (|| {
            if umleitung(&self.ordner)?.is_some() {
                return Err(io::Error::other("Ordner ist umgeleitet"));
            }
            Self::gewoehnlich(&self.pfad())?;
            std::fs::read(self.pfad())
        })();
        let roh = match gelesen {
            Ok(roh) => roh,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Stand::default()),
            Err(_) => return Err(Grund::Nachweis),
        };
        Ok(Stand {
            // Eine nach einem Absturz halbe Zeile zählt nicht: Dann fragt die App eben noch einmal.
            eintraege: roh
                .split(|b| *b == b'\n')
                .filter_map(|zeile| serde_json::from_slice(zeile).ok())
                .collect(),
            laenge: roh.len() as u64,
        })
    }

    pub fn sperren(&self) -> Result<Sperre, Grund> {
        (|| {
            match umleitung(&self.ordner) {
                Ok(None) => {}
                Ok(Some(_)) => return Err(io::Error::other("Ordner ist umgeleitet")),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    std::fs::create_dir_all(&self.ordner)?;
                    if umleitung(&self.ordner)?.is_some() {
                        return Err(io::Error::other("Ordner ist umgeleitet"));
                    }
                }
                Err(e) => return Err(e),
            }
            Ok(())
        })()
        .map_err(|_: io::Error| Grund::Nachweis)?;
        Sperre::nehmen(&self.ordner, MAX_WARTEN)
    }

    /// Hängt an und bringt es auf den Datenträger, bevor etwas daraus folgt.
    pub fn anhaengen(&self, _sperre: &Sperre, eintraege: &[Eintrag]) -> Result<(), Grund> {
        (|| {
            let pfad = self.pfad();
            let mut datei = match OpenOptions::new()
                .read(true)
                .append(true)
                .create_new(true)
                .open(&pfad)
            {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    Self::gewoehnlich(&pfad)?;
                    OpenOptions::new().read(true).append(true).open(&pfad)?
                }
                ergebnis => ergebnis?,
            };
            let mut neu = Vec::new();
            // Nach einem Absturz kann die letzte Zeile halb sein.
            if datei.metadata()?.len() > 0 {
                let mut letztes = [0u8];
                datei.seek(SeekFrom::End(-1))?;
                datei.read_exact(&mut letztes)?;
                if letztes != *b"\n" {
                    neu.push(b'\n');
                }
            }
            for eintrag in eintraege {
                serde_json::to_writer(&mut neu, eintrag)?;
                neu.push(b'\n');
            }
            datei.write_all(&neu)?;
            datei.sync_all()
        })()
        .map_err(|_: io::Error| Grund::Nachweis)
    }
}
