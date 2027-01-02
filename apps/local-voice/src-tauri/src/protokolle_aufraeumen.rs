//! Eigene Protokolle: das Format, an dem die App sie erkennt, und was davon bleibt (lva#1356).
//!
//! Die erste Zeile nennt Formatversion, Lauf, Dateinamen, Volume und Dateinummer, die letzte eines regulär beendeten
//! Laufs die Endgröße und die Prüfsumme über alles davor. Eine Kopie hat eine andere Dateinummer, eine umbenannte
//! Datei einen anderen Namen, eine bearbeitete eine andere Prüfsumme. Das schützt vor Verwechslung. Schutz vor
//! absichtlicher Fälschung im selben Benutzerkonto ist kein Ziel.
//!
//! Unter Windows bleiben die fünf jüngsten vollständigen Läufe, ältere löscht die App vor jedem neuen. Alles andere
//! bleibt: Über unvollständige Läufe entscheidet der Nutzer, Abweichungen zeigt `altprotokolle` an.
use crate::altprotokolle::{
    allein_oeffnen, entfernen, kennung, lauf_endete, lesend_oeffnen, umleitung, Grund,
    KANN_LOESCHEN,
};
use crate::protokolldatei::ist_eigene;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::time::SystemTime;

const BEHALTEN: usize = 5;
const KOPF: &str = "[Protokoll ";
/// Ändert sich das Format, gelten ältere Dateien als fremd und bleiben liegen.
const FORMAT: &str = "1";
const SCHLUSS: &str = "[Ende des Protokolls ";
/// Immer gleich lang: `SCHLUSS`, zehn Ziffern, Leerzeichen, 64 Zeichen Prüfsumme, `]` und Zeilenende.
pub const SCHLUSS_LAENGE: u64 = SCHLUSS.len() as u64 + 10 + 1 + 64 + 2;

/// Der Kopf für die leere, offene Datei, die dieser Lauf gerade angelegt hat.
///
/// Die Laufkennung beginnt mit dem Startzeitpunkt in Nanosekunden und ordnet damit die Läufe. Nach `juengster` liegt sie
/// immer, auch wenn die Uhr zurückgestellt wurde.
pub fn kopf(datei: &File, pfad: &Path, name: &str, juengster: u64) -> Option<String> {
    let (volume, nummer) = kennung(datei, pfad).ok()?;
    let jetzt = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let beginn = jetzt.max(juengster.saturating_add(1));
    let zufall = rand::random::<u64>();
    Some(format!(
        "{KOPF}{FORMAT} {beginn:016x}{zufall:016x} {name} {volume} {nummer}]\n"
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
    /// Aus einem passenden Kopf, größer heißt jünger.
    lauf: u128,
}

impl<'a> Pruefer<'a> {
    pub fn neu(name: &'a str, volume: &'a str, nummer: &'a str) -> Self {
        Self {
            name,
            volume,
            nummer,
            zaehler: Zaehler::default(),
            stand: None,
            lauf: 0,
        }
    }

    /// Die Laufkennung, wenn der Kopf zu dieser Datei gehört.
    fn kopf_lesen(&self, zeile: &[u8]) -> Option<u128> {
        let zeile = std::str::from_utf8(zeile).ok()?;
        let teile: Vec<&str> = zeile
            .strip_prefix(KOPF)
            .and_then(|z| z.strip_suffix("]\n"))
            .map(|z| z.split(' ').collect())
            .unwrap_or_default();
        let [FORMAT, lauf, name, volume, nummer] = teile[..] else {
            return None;
        };
        let unsere = (name, volume, nummer) == (self.name, self.volume, self.nummer);
        (unsere && lauf.len() == 32)
            .then(|| u128::from_str_radix(lauf, 16).ok())
            .flatten()
    }

    /// Jede Zeile samt Zeilenende, von der ersten an.
    pub fn zeile(&mut self, zeile: &[u8]) {
        self.stand = Some(match self.stand {
            None if !zeile.starts_with(KOPF.as_bytes()) => Inhalt::Fremd,
            None => match self.kopf_lesen(zeile) {
                Some(lauf) => {
                    self.lauf = lauf;
                    Inhalt::Unvollstaendig
                }
                None => Inhalt::Geaendert,
            },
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

/// Schreibt noch ein Prozess dieser App in die Datei? Ein anderes Programm, das sie offen hält, zählt nicht.
pub fn laeuft(pfad: &Path) -> bool {
    lesend_oeffnen(pfad).is_ok_and(|datei| !lauf_endete(&datei))
}

/// Die Laufkennung, wenn die offene Datei ein vollständiges eigenes Protokoll ist.
fn vollstaendig(datei: &mut File, pfad: &Path, name: &str) -> Result<Option<u128>, Grund> {
    if !lauf_endete(datei) {
        return Ok(None);
    }
    let (volume, nummer) = kennung(datei, pfad)?;
    let mut pruefer = Pruefer::neu(name, &volume, &nummer);
    let mut leser = BufReader::with_capacity(1 << 16, datei);
    let mut zeile = Vec::new();
    while leser
        .read_until(b'\n', &mut zeile)
        .map_err(|_| Grund::Unlesbar)?
        > 0
    {
        pruefer.zeile(&zeile);
        // Fremdes und Bearbeitetes nicht zu Ende lesen.
        if !matches!(
            pruefer.ergebnis(),
            Inhalt::Vollstaendig | Inhalt::Unvollstaendig
        ) {
            return Ok(None);
        }
        zeile.clear();
    }
    Ok((pruefer.ergebnis() == Inhalt::Vollstaendig).then_some(pruefer.lauf))
}

#[cfg(test)]
pub fn ist_vollstaendig(pfad: &Path) -> bool {
    let name = pfad.file_name().and_then(|n| n.to_str()).unwrap();
    let mut datei = lesend_oeffnen(pfad).unwrap();
    vollstaendig(&mut datei, pfad, name).unwrap().is_some()
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Geraeumt {
    /// So viele Dateien ließen sich nicht prüfen oder nicht löschen.
    pub gescheitert: usize,
    /// Beginn des jüngsten vollständigen Laufs.
    pub juengster: u64,
}

/// Löscht vollständige Läufe bis auf die fünf jüngsten. Nur unter der Sperre des Ordners aufrufen.
pub fn aufraeumen(ordner: &Path) -> Geraeumt {
    let mut ergebnis = Geraeumt::default();
    // Wo sich nicht über die offene Datei löschen lässt (macOS, Linux), bleibt es bei der Grenze für den Platz.
    if !KANN_LOESCHEN || !matches!(umleitung(ordner), Ok(None)) {
        return ergebnis;
    }
    // Abweichungen zeigt die Auswahl an. Hier zählt nur, was die App gerade nicht kann.
    let scheitert =
        |grund: &Grund| matches!(grund, Grund::Benutzt | Grund::Unlesbar | Grund::Datei);
    let Ok(eintraege) = std::fs::read_dir(ordner) else {
        ergebnis.gescheitert = 1;
        return ergebnis;
    };
    let mut laeufe = Vec::new();
    for eintrag in eintraege {
        let Ok(eintrag) = eintrag else {
            ergebnis.gescheitert += 1;
            continue;
        };
        let Some(name) = eintrag.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if !ist_eigene(&name) {
            continue;
        }
        let pfad = ordner.join(&name);
        match lesend_oeffnen(&pfad).and_then(|mut datei| vollstaendig(&mut datei, &pfad, &name)) {
            Ok(Some(lauf)) => laeufe.push((lauf, name)),
            Ok(None) => {}
            Err(grund) => ergebnis.gescheitert += usize::from(scheitert(&grund)),
        }
    }
    laeufe.sort_unstable_by(|a, b| b.cmp(a));
    ergebnis.juengster = laeufe.first().map_or(0, |(lauf, _)| (lauf >> 64) as u64);
    for (lauf, name) in laeufe.iter().skip(BEHALTEN) {
        let pfad = ordner.join(name);
        // Erst jetzt allein geöffnet: An diesem Handle noch einmal alles prüfen und dann genau dieses Objekt löschen.
        let geloescht = allein_oeffnen(&pfad).and_then(|mut datei| {
            if vollstaendig(&mut datei, &pfad, name)? != Some(*lauf) {
                return Ok(());
            }
            // Nach dem Lesen kann ein weiterer Name dazugekommen sein.
            kennung(&datei, &pfad)?;
            entfernen(datei, &pfad)
        });
        ergebnis.gescheitert += usize::from(geloescht.is_err_and(|grund| scheitert(&grund)));
    }
    ergebnis
}

#[cfg(test)]
mod tests;
