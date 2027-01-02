//! Nachweis, welche Protokolle diese App selbst angelegt hat (lva#1356).
//!
//! Das Register liegt im Protokollordner, der Schlüssel dazu nicht: Er steht verschlüsselt beim Benutzerkonto (DPAPI).
//! Jede Zeile ist mit ihm und der Zeile davor versiegelt. Wer eine ändert, einfügt, umstellt oder mittendrin entfernt,
//! bricht die Kette, und dann wird nichts gelöscht. Fehlen Zeilen am Ende, gelten deren Dateien als unbekannt.
//!
//! Auch Dateikopf und Schlusszeile sind versiegelt: Der Kopf bindet Lauf, Namen, Volume und Dateinummer, die
//! Schlusszeile den ganzen Inhalt davor. Nichts davon enthält Protokollinhalte.
use crate::altprotokolle::{kennung, umleitung};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub const REGISTER: &str = "laeufe.jsonl";
/// Hierhin kommt ein beschädigtes Register. Nur das letzte bleibt.
pub const DEFEKT: &str = "laeufe.defekt.jsonl";
const KOPF: &str = "[Protokoll ";
const SCHLUSS: &str = "[Ende des Protokolls ";
const GEHEIMNIS: &str = "protokoll-register";

#[derive(Clone, PartialEq, Eq)]
pub struct Schluessel([u8; 32]);

impl Schluessel {
    /// Der Schlüssel dieses Benutzerkontos, beim ersten Mal neu. Nur unter der Sperre des Protokollordners aufrufen.
    /// Ist er da, aber nicht lesbar, gibt es keinen Ersatz.
    pub fn holen(geheim: &Path) -> Option<Self> {
        use crate::managers::calendar::secret::{get_in, put_in};
        if let Some(da) = get_in(geheim, GEHEIMNIS).ok()? {
            return Some(Self(da.as_slice().try_into().ok()?));
        }
        let neu = Self(rand::random());
        put_in(geheim, GEHEIMNIS, &neu.0).ok()?;
        Some(neu)
    }

    #[cfg(test)]
    pub fn test(nr: u8) -> Self {
        Self([nr; 32])
    }

    fn siegel(&self, zweck: &str, teile: &[&[u8]]) -> String {
        let mut mac =
            <Hmac<Sha256> as Mac>::new_from_slice(&self.0).expect("HMAC nimmt jede Schlüssellänge");
        for teil in [zweck.as_bytes()].iter().chain(teile) {
            mac.update(&(teil.len() as u64).to_le_bytes());
            mac.update(teil);
        }
        hex(&mac.finalize().into_bytes())
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn summe(inhalt: &[u8]) -> String {
    hex(&Sha256::digest(inhalt))
}

/// Ein Programmlauf und das Dateiobjekt, das er angelegt hat.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Lauf {
    lauf: String,
    pub name: String,
    volume: String,
    datei: String,
}

impl Lauf {
    pub fn ist(&self, volume: &str, datei: &str) -> bool {
        self.volume == volume && self.datei == datei
    }

    pub fn kopf(&self, schluessel: &Schluessel) -> String {
        let teile = [&self.lauf, &self.name, &self.volume, &self.datei].map(|t| t.as_bytes());
        format!(
            "{KOPF}{} {}]\n",
            self.lauf,
            schluessel.siegel("kopf", &teile)
        )
    }

    fn schluss(&self, schluessel: &Schluessel, summe: &str) -> String {
        let siegel = schluessel.siegel("schluss", &[self.lauf.as_bytes(), summe.as_bytes()]);
        format!("{SCHLUSS}{siegel}]\n")
    }

    /// Was steht in der Datei dieses Laufs?
    pub fn pruefen(&self, schluessel: &Schluessel, inhalt: &[u8]) -> Inhalt {
        if !inhalt.starts_with(self.kopf(schluessel).as_bytes()) || !inhalt.ends_with(b"\n") {
            return Inhalt::Unklar;
        }
        let letzte = inhalt[..inhalt.len() - 1]
            .iter()
            .rposition(|b| *b == b'\n')
            .map_or(0, |n| n + 1);
        let schluss = self.schluss(schluessel, &summe(&inhalt[..letzte]));
        if inhalt[letzte..] == *schluss.as_bytes() {
            return Inhalt::Vollstaendig;
        }
        // Eine Schlusszeile, die nicht passt oder nicht am Ende steht: Nach dem Lauf hat jemand etwas geändert.
        let marke = format!("\n{SCHLUSS}");
        if inhalt.windows(marke.len()).any(|w| w == marke.as_bytes()) {
            return Inhalt::Unklar;
        }
        Inhalt::Unvollstaendig
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Inhalt {
    /// Regulär beendet, ohne Verlust und seither unverändert.
    Vollstaendig,
    /// Echter Kopf, kein Schluss: Absturz, hartes Ende, Grenze erreicht oder Einträge verloren.
    Unvollstaendig,
    /// Kopf oder letzte Zeile abgeschnitten, fremd oder geändert.
    Unklar,
}

/// Schreibt Kopf und Schlusszeile und merkt sich dafür alles dazwischen.
pub struct Siegel {
    schluessel: Schluessel,
    lauf: Lauf,
    summe: Sha256,
}

impl Siegel {
    pub fn neu(schluessel: &Schluessel, lauf: Lauf) -> (Self, String) {
        let kopf = lauf.kopf(schluessel);
        let mut siegel = Self {
            schluessel: schluessel.clone(),
            lauf,
            summe: Sha256::new(),
        };
        siegel.dazu(kopf.as_bytes());
        (siegel, kopf)
    }

    pub fn dazu(&mut self, geschrieben: &[u8]) {
        self.summe.update(geschrieben);
    }

    pub fn schluss(&self) -> String {
        let summe = hex(&self.summe.clone().finalize());
        self.lauf.schluss(&self.schluessel, &summe)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Zeile {
    /// Diese Datei hat die App angelegt.
    Angelegt(Lauf),
    /// So sah ein Lauf ohne Schluss aus, als ihn die App zum ersten Mal beendet vorfand.
    Unvollstaendig { lauf: Lauf, summe: String },
    /// Auf diese Datei, die liegen bleibt, ist hingewiesen.
    Gemeldet { name: String },
}

#[derive(Serialize, Deserialize)]
struct Versiegelt {
    zeile: Zeile,
    siegel: String,
}

pub struct Register {
    ordner: PathBuf,
    pub schluessel: Schluessel,
    pub zeilen: HashSet<Zeile>,
    letztes: String,
}

pub enum Gelesen {
    Heil(Register),
    /// Geändert, abgeschnitten oder mit anderem Schlüssel versiegelt. Es liegt jetzt beiseite, ein leeres beginnt.
    Beschaedigt(Register),
}

impl Register {
    /// Nur unter der Sperre des Ordners aufrufen. `Err`: nicht lesbar oder keine gewöhnliche Datei.
    pub fn lesen(ordner: &Path, schluessel: Schluessel) -> io::Result<Gelesen> {
        let mut register = Self {
            ordner: ordner.to_path_buf(),
            schluessel,
            zeilen: HashSet::new(),
            letztes: String::new(),
        };
        if umleitung(ordner)?.is_some() {
            return Err(io::Error::other("Ordner ist umgeleitet"));
        }
        let pfad = ordner.join(REGISTER);
        match std::fs::symlink_metadata(&pfad) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Gelesen::Heil(register)),
            Err(e) => return Err(e),
            Ok(m) if !m.is_file() => {
                return Err(io::Error::other("Register ist keine gewöhnliche Datei"))
            }
            Ok(_) => {}
        }
        let roh = std::fs::read(&pfad)?;
        if register.uebernehmen(&roh).is_some() {
            return Ok(Gelesen::Heil(register));
        }
        std::fs::rename(&pfad, ordner.join(DEFEKT))?;
        register.zeilen.clear();
        register.letztes.clear();
        Ok(Gelesen::Beschaedigt(register))
    }

    fn uebernehmen(&mut self, roh: &[u8]) -> Option<()> {
        for zeile in roh.split_inclusive(|b| *b == b'\n') {
            let zeile = zeile.strip_suffix(b"\n")?;
            let Versiegelt { zeile, siegel } = serde_json::from_slice(zeile).ok()?;
            if siegel != self.versiegeln(&zeile)? {
                return None;
            }
            self.letztes = siegel;
            self.zeilen.insert(zeile);
        }
        Some(())
    }

    fn versiegeln(&self, zeile: &Zeile) -> Option<String> {
        let text = serde_json::to_vec(zeile).ok()?;
        let teile = [self.letztes.as_bytes(), &text];
        Some(self.schluessel.siegel("register", &teile))
    }

    /// Hängt an und bringt es auf den Datenträger, bevor etwas daraus folgt.
    pub fn anhaengen(&mut self, zeilen: Vec<Zeile>) -> io::Result<()> {
        if zeilen.is_empty() {
            return Ok(());
        }
        let vorher = self.letztes.clone();
        let mut neu = Vec::new();
        for zeile in &zeilen {
            let siegel = self
                .versiegeln(zeile)
                .ok_or_else(|| io::Error::other("nicht darstellbar"))?;
            self.letztes.clone_from(&siegel);
            let versiegelt = Versiegelt {
                zeile: zeile.clone(),
                siegel,
            };
            serde_json::to_writer(&mut neu, &versiegelt)?;
            neu.push(b'\n');
        }
        let geschrieben = (|| {
            let mut datei = OpenOptions::new()
                .append(true)
                .create(true)
                .open(self.ordner.join(REGISTER))?;
            datei.write_all(&neu)?;
            datei.sync_all()
        })();
        match geschrieben {
            Ok(()) => self.zeilen.extend(zeilen),
            Err(_) => self.letztes = vorher,
        }
        geschrieben
    }

    /// Hält fest, dass dieser Lauf die leere, offene Datei gerade angelegt hat.
    pub fn eintragen(&mut self, name: &str, datei: &File) -> Option<Lauf> {
        let (volume, nummer) = kennung(datei, &self.ordner.join(name)).ok()?;
        let lauf = Lauf {
            lauf: hex(&rand::random::<[u8; 16]>()),
            name: name.to_string(),
            volume,
            datei: nummer,
        };
        self.anhaengen(vec![Zeile::Angelegt(lauf.clone())]).ok()?;
        Some(lauf)
    }

    pub fn angelegt(&self, name: &str) -> Option<&Lauf> {
        self.zeilen.iter().find_map(|z| match z {
            Zeile::Angelegt(lauf) if lauf.name == name => Some(lauf),
            _ => None,
        })
    }
}
