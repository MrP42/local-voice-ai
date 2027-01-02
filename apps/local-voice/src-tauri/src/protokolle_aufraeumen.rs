//! Eigene Protokolle: das Format, an dem die App sie erkennt, und was davon bleibt (lva#1356).
//!
//! Die erste Zeile nennt Formatversion, Lauf, Dateinamen, Volume und Dateinummer, die letzte eines regulär beendeten
//! Laufs die Endgröße und die Prüfsumme über alles davor. Eine Kopie hat eine andere Dateinummer, eine umbenannte
//! Datei einen anderen Namen, eine bearbeitete eine andere Prüfsumme. Das schützt vor Verwechslung. Schutz vor
//! absichtlicher Fälschung im selben Benutzerkonto ist kein Ziel.
//!
//! Unter Windows bleiben die fünf jüngsten vollständigen Läufe, ältere löscht die App vor jedem neuen. Alles andere
//! bleibt: Über unvollständige Läufe entscheidet der Nutzer, Abweichungen zeigt `altprotokolle` an.
use crate::altprotokolle::{allein_oeffnen, entfernen, kennung, umleitung, Grund, KANN_LOESCHEN};
use crate::protokolldatei::ist_eigene;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

const BEHALTEN: usize = 5;
const KOPF: &str = "[Protokoll ";
/// Ändert sich das Format, gelten ältere Dateien als fremd und bleiben liegen.
const FORMAT: &str = "1";
const SCHLUSS: &str = "[Ende des Protokolls ";
/// Immer gleich lang: `SCHLUSS`, zehn Ziffern, Leerzeichen, 64 Zeichen Prüfsumme, `]` und Zeilenende.
pub const SCHLUSS_LAENGE: u64 = SCHLUSS.len() as u64 + 10 + 1 + 64 + 2;

/// Der Kopf für die leere, offene Datei, die dieser Lauf gerade angelegt hat.
pub fn kopf(datei: &File, pfad: &Path, name: &str) -> Option<String> {
    let (volume, nummer) = kennung(datei, pfad).ok()?;
    let lauf = rand::random::<u128>();
    Some(format!(
        "{KOPF}{FORMAT} {lauf:032x} {name} {volume} {nummer}]\n"
    ))
}

/// Zählt mit, was in der Datei steht.
#[derive(Debug, Default)]
pub struct Zaehler {
    summe: Sha256,
    bytes: u64,
}

impl Zaehler {
    pub fn dazu(&mut self, geschrieben: &[u8]) {
        self.summe.update(geschrieben);
        self.bytes += geschrieben.len() as u64;
    }

    /// Die letzte Zeile, wenn bis hierher alles angekommen ist.
    pub fn schluss(&self) -> String {
        let summe = self.summe.clone().finalize();
        let hex: String = summe.iter().map(|b| format!("{b:02x}")).collect();
        format!("{SCHLUSS}{:010} {hex}]\n", self.bytes + SCHLUSS_LAENGE)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Inhalt {
    /// Regulär beendet, ohne Verlust und seither unverändert.
    Vollstaendig,
    /// Echter Kopf, kein Abschluss: Absturz, hartes Ende, Grenze erreicht oder Einträge verloren.
    Unvollstaendig,
    /// Unser Format, aber Kopf oder Abschluss passen nicht: kopiert, umbenannt, ausgetauscht oder bearbeitet.
    Geaendert,
    /// Nicht dieses Format, etwa von einer früheren Version.
    Fremd,
}

/// Prüft eine Datei Zeile für Zeile.
pub struct Pruefer<'a> {
    name: &'a str,
    volume: &'a str,
    nummer: &'a str,
    zaehler: Zaehler,
    stand: Option<Inhalt>,
}

impl<'a> Pruefer<'a> {
    pub fn neu(name: &'a str, volume: &'a str, nummer: &'a str) -> Self {
        Self {
            name,
            volume,
            nummer,
            zaehler: Zaehler::default(),
            stand: None,
        }
    }

    fn kopf_passt(&self, zeile: &[u8]) -> bool {
        let Ok(zeile) = std::str::from_utf8(zeile) else {
            return false;
        };
        let teile: Vec<&str> = zeile
            .strip_prefix(KOPF)
            .and_then(|z| z.strip_suffix("]\n"))
            .map(|z| z.split(' ').collect())
            .unwrap_or_default();
        matches!(teile[..], [format, lauf, name, volume, nummer]
            if format == FORMAT && lauf.len() == 32
                && (name, volume, nummer) == (self.name, self.volume, self.nummer))
    }

    /// Jede Zeile samt Zeilenende, von der ersten an.
    pub fn zeile(&mut self, zeile: &[u8]) {
        self.stand = Some(match self.stand {
            None if !zeile.starts_with(KOPF.as_bytes()) => Inhalt::Fremd,
            None if self.kopf_passt(zeile) => Inhalt::Unvollstaendig,
            None => Inhalt::Geaendert,
            // Nach dem Abschluss kommt nichts mehr.
            Some(Inhalt::Vollstaendig) => Inhalt::Geaendert,
            // Ein halber Abschluss ist keine Bearbeitung, da endete der Prozess mitten im Schreiben.
            Some(Inhalt::Unvollstaendig)
                if zeile.starts_with(SCHLUSS.as_bytes()) && zeile.ends_with(b"\n") =>
            {
                if zeile == self.zaehler.schluss().as_bytes() {
                    Inhalt::Vollstaendig
                } else {
                    Inhalt::Geaendert
                }
            }
            Some(stand) => stand,
        });
        self.zaehler.dazu(zeile);
    }

    pub fn ergebnis(&self) -> Inhalt {
        self.stand.unwrap_or(Inhalt::Fremd)
    }
}

/// Hält ein laufender Prozess die Datei offen? Sie kann dann noch wachsen.
pub fn laeuft(pfad: &Path) -> bool {
    match allein_oeffnen(pfad) {
        Ok(datei) => cfg!(not(windows)) && datei.try_lock().is_err(),
        Err(grund) => grund == Grund::Benutzt,
    }
}

/// Die allein geöffnete Datei, wenn sie ein vollständiges eigenes Protokoll ist.
fn vollstaendig(pfad: &Path, name: &str) -> Option<File> {
    let mut datei = allein_oeffnen(pfad).ok()?;
    if cfg!(not(windows)) && datei.try_lock().is_err() {
        return None;
    }
    let (volume, nummer) = kennung(&datei, pfad).ok()?;
    let mut pruefer = Pruefer::neu(name, &volume, &nummer);
    let mut leser = BufReader::with_capacity(1 << 16, &mut datei);
    let mut zeile = Vec::new();
    while leser.read_until(b'\n', &mut zeile).ok()? > 0 {
        pruefer.zeile(&zeile);
        // Fremdes und Bearbeitetes nicht zu Ende lesen.
        if !matches!(
            pruefer.ergebnis(),
            Inhalt::Vollstaendig | Inhalt::Unvollstaendig
        ) {
            return None;
        }
        zeile.clear();
    }
    drop(leser);
    (pruefer.ergebnis() == Inhalt::Vollstaendig).then_some(datei)
}

#[cfg(test)]
pub fn ist_vollstaendig(pfad: &Path) -> bool {
    let name = pfad.file_name().and_then(|n| n.to_str()).unwrap();
    vollstaendig(pfad, name).is_some()
}

/// Löscht vollständige Läufe bis auf die fünf jüngsten und zählt die, bei denen das misslang. Nur unter der Sperre des
/// Ordners aufrufen.
pub fn aufraeumen(ordner: &Path) -> usize {
    // Wo sich nicht über die offene Datei löschen lässt (macOS, Linux), bleibt es bei der Grenze für den Platz.
    if !KANN_LOESCHEN || !matches!(umleitung(ordner), Ok(None)) {
        return 0;
    }
    let Ok(eintraege) = std::fs::read_dir(ordner) else {
        return 0;
    };
    let mut namen: Vec<String> = eintraege
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| ist_eigene(name))
        .collect();
    // Der Name beginnt mit der Zeit: jüngste zuerst.
    namen.sort_by(|a, b| b.cmp(a));
    namen
        .iter()
        .filter_map(|name| {
            let pfad = ordner.join(name);
            Some((vollstaendig(&pfad, name)?, pfad))
        })
        .skip(BEHALTEN)
        .filter_map(|(datei, pfad)| {
            // Nach dem Lesen noch einmal: Ein weiterer Name kann inzwischen dazugekommen sein.
            kennung(&datei, &pfad)
                .and_then(|_| entfernen(datei, &pfad))
                .err()
        })
        .count()
}

#[cfg(test)]
mod tests;
