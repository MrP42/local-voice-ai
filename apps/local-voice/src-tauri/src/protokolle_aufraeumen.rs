//! Eigene Protokolle aufräumen (lva#1356): Vor jedem neuen Lauf bleiben höchstens fünf vollständige und fünf
//! unvollständige.
//!
//! Gelöscht wird nur, was diese App nachweislich selbst angelegt hat, seither unverändert ist und kein Prozess mehr offen
//! hält. Den Nachweis führt `register`: Name und Inhalt allein genügen nie, eine Kopie hat eine andere Dateinummer.
//! Geprüft und entfernt wird dasselbe allein geöffnete Objekt. Im Zweifel bleibt die Datei, und die App weist darauf hin.
//!
//! Wo sich nicht über die offene Datei löschen lässt (macOS, Linux), löscht die App nichts; dort gilt nur die Grenze
//! für den Platz. Alte Protokolle (`handy.log`) und die von Versionen ohne Register fasst dieses Modul nicht an.
mod register;

use crate::altprotokolle::{allein_oeffnen, entfernen, kennung, sperren, Grund, KANN_LOESCHEN};
use crate::protokolldatei::{ist_eigene, oeffnen, Stoerung, MAX_JE_LAUF};
pub use register::Siegel;
use register::{summe, Gelesen, Inhalt, Register, Schluessel, Zeile};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Je Gruppe, vollständig und unvollständig. Zusammen mit `MAX_JE_LAUF` bleibt Platz für neue Läufe.
pub const BEHALTEN: usize = 5;
/// So viele Plätze sind für die jüngsten Läufe mit Fehlern reserviert.
const MIT_FEHLER: usize = 3;
/// Ein Lauf darunter endete gleich nach dem Start, etwa weil die App schon lief.
const KURZ: usize = 4_000;

/// Was das Aufräumen von außen braucht.
#[derive(Clone)]
pub struct Umfeld {
    /// Hier liegt der Schlüssel, außerhalb des Protokollordners.
    pub geheim: PathBuf,
    /// Ein Lauf ohne Oberfläche räumt auf, kann aber auf nichts hinweisen.
    pub oberflaeche: bool,
}

pub struct Angelegt {
    pub datei: File,
    pub rest: u64,
    /// Fehlt, wenn die Datei nicht eingetragen ist. Dann löscht die App sie nie von selbst.
    pub siegel: Option<Box<Siegel>>,
    /// Etwas blieb liegen, worauf noch nicht hingewiesen ist.
    pub hinweisen: bool,
}

/// Räumt auf und legt danach die Datei dieses Laufs an, beides unter der Sperre des Ordners.
pub fn anlegen(
    ordner: &Path,
    umfeld: Option<&Umfeld>,
    zeit: &str,
    prozess: u32,
) -> Result<Angelegt, Stoerung> {
    let schluessel = || Schluessel::holen(&umfeld?.geheim);
    let oberflaeche = umfeld.is_some_and(|u| u.oberflaeche);
    anlegen_mit(ordner, &schluessel, oberflaeche, zeit, prozess)
}

fn anlegen_mit(
    ordner: &Path,
    schluessel: &dyn Fn() -> Option<Schluessel>,
    oberflaeche: bool,
    zeit: &str,
    prozess: u32,
) -> Result<Angelegt, Stoerung> {
    // Ohne Sperre weder löschen noch eintragen. Umgeleitete und unlesbare Ordner meldet `oeffnen`.
    let sperre = if KANN_LOESCHEN {
        sperren(ordner).ok()
    } else {
        None
    };
    let (mut register, hinweisen) = match &sperre {
        Some(_) => aufraeumen(ordner, schluessel(), oberflaeche),
        None => (None, false),
    };
    let (mut datei, name, rest) = oeffnen(ordner, zeit, prozess)?;
    let mut siegel = None;
    if let Some(register) = &mut register {
        if let Some(lauf) = register.eintragen(&name, &datei) {
            let (neu, kopf) = Siegel::neu(&register.schluessel, lauf);
            datei
                .write_all(kopf.as_bytes())
                .map_err(|_| Stoerung::Ordner)?;
            siegel = Some(Box::new(neu));
        }
    }
    Ok(Angelegt {
        datei,
        rest,
        siegel,
        hinweisen,
    })
}

/// Hält ein laufender Prozess die Datei offen? Sie kann dann noch wachsen.
pub fn laeuft(pfad: &Path) -> bool {
    match allein_oeffnen(pfad) {
        Ok(datei) => cfg!(not(windows)) && datei.try_lock().is_err(),
        Err(grund) => grund == Grund::Benutzt,
    }
}

struct Beendet {
    datei: File,
    name: String,
    kurz: bool,
    fehler: bool,
    /// Ein unvollständiger Lauf erst, wenn sein Inhalt schon beim vorigen Start so war.
    loeschbar: bool,
}

enum Fund {
    Vollstaendig(Beendet),
    Unvollstaendig(Beendet, Option<Zeile>),
    /// Läuft noch, ist gerade anderswo geöffnet oder schon weg.
    Nichts,
    Unklar,
}

fn einordnen(ordner: &Path, name: String, register: &Register) -> Fund {
    let pfad = ordner.join(&name);
    let mut datei = match allein_oeffnen(&pfad) {
        Ok(datei) => datei,
        Err(Grund::Benutzt | Grund::Geaendert) => return Fund::Nichts,
        Err(_) => return Fund::Unklar,
    };
    if cfg!(not(windows)) && datei.try_lock().is_err() {
        return Fund::Nichts;
    }
    let Ok((volume, nummer)) = kennung(&datei, &pfad) else {
        return Fund::Unklar;
    };
    let Some(lauf) = register.angelegt(&name).filter(|l| l.ist(&volume, &nummer)) else {
        return Fund::Unklar;
    };
    // Kopf und Schlusszeile zählen nicht zur Grenze.
    let hoechstens = MAX_JE_LAUF + 1_000;
    let mut inhalt = Vec::new();
    let gelesen = (&mut datei).take(hoechstens + 1).read_to_end(&mut inhalt);
    if !gelesen.is_ok_and(|n| n as u64 <= hoechstens) {
        return Fund::Unklar;
    }
    const FEHLER: &[u8] = b"][ERROR]";
    let mut beendet = Beendet {
        datei,
        name,
        kurz: inhalt.len() < KURZ,
        fehler: inhalt.windows(FEHLER.len()).any(|w| w == FEHLER),
        loeschbar: true,
    };
    match lauf.pruefen(&register.schluessel, &inhalt) {
        Inhalt::Vollstaendig => Fund::Vollstaendig(beendet),
        Inhalt::Unklar => Fund::Unklar,
        Inhalt::Unvollstaendig => {
            let bekannt = register.zeilen.iter().find_map(|z| match z {
                Zeile::Unvollstaendig { lauf: l, summe } if l == lauf => Some(summe),
                _ => None,
            });
            let jetzt = summe(&inhalt);
            match bekannt {
                Some(vorher) if *vorher != jetzt => Fund::Unklar,
                Some(_) => Fund::Unvollstaendig(beendet, None),
                None => {
                    beendet.loeschbar = false;
                    let neu = Zeile::Unvollstaendig {
                        lauf: lauf.clone(),
                        summe: jetzt,
                    };
                    Fund::Unvollstaendig(beendet, Some(neu))
                }
            }
        }
    }
}

/// Welche Läufe einer Gruppe bleiben? `laeufe` (kurz, mit Fehler) vom jüngsten zum ältesten. Viele Kurzstarts verdrängen
/// so weder den letzten richtigen Lauf noch die jüngsten Fehler.
fn auswahl(laeufe: &[(bool, bool)]) -> BTreeSet<usize> {
    let alle = || 0..laeufe.len();
    let mut bleibt = BTreeSet::new();
    for nr in alle()
        .take(1)
        .chain(alle().filter(|n| !laeufe[*n].0).take(1))
        .chain(alle().filter(|n| laeufe[*n].1).take(MIT_FEHLER))
        .chain(alle().filter(|n| !laeufe[*n].0))
        .chain(alle())
    {
        if bleibt.len() == BEHALTEN {
            break;
        }
        bleibt.insert(nr);
    }
    bleibt
}

/// Gibt das Register für den neuen Lauf zurück und ob etwas liegen blieb, worauf noch nicht hingewiesen ist.
/// Nur unter der Sperre des Ordners aufrufen.
fn aufraeumen(
    ordner: &Path,
    schluessel: Option<Schluessel>,
    oberflaeche: bool,
) -> (Option<Register>, bool) {
    let Ok(eintraege) = std::fs::read_dir(ordner) else {
        return (None, false);
    };
    let mut namen: Vec<String> = eintraege
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| ist_eigene(name))
        .collect();
    // Bis dahin wäre ohnehin nichts zu löschen, also auch kein Hinweis nötig.
    let zu_viele = namen.len() > BEHALTEN;
    let gelesen = schluessel.and_then(|s| Register::lesen(ordner, s).ok());
    let (mut register, beschaedigt) = match gelesen {
        Some(Gelesen::Heil(register)) => (register, false),
        Some(Gelesen::Beschaedigt(register)) => (register, true),
        None => return (None, zu_viele && oberflaeche),
    };
    // Der Name beginnt mit der Zeit: jüngste zuerst.
    namen.sort_by(|a, b| b.cmp(a));
    let (mut vollstaendig, mut unvollstaendig) = (Vec::new(), Vec::new());
    let (mut unklar, mut neu) = (Vec::new(), Vec::new());
    for name in namen {
        match einordnen(ordner, name.clone(), &register) {
            Fund::Vollstaendig(lauf) => vollstaendig.push(lauf),
            Fund::Unvollstaendig(lauf, zeile) => {
                unvollstaendig.push(lauf);
                neu.extend(zeile);
            }
            Fund::Nichts => {}
            Fund::Unklar => unklar.push(name),
        }
    }
    // Ohne Schluss sagt die Länge nichts: Dort zählen nur der jüngste Lauf, Fehler und das Alter.
    unvollstaendig.iter_mut().for_each(|l| l.kurz = false);
    for gruppe in [vollstaendig, unvollstaendig] {
        let merkmale: Vec<_> = gruppe.iter().map(|l| (l.kurz, l.fehler)).collect();
        let bleibt = auswahl(&merkmale);
        for (nr, lauf) in gruppe.into_iter().enumerate() {
            if bleibt.contains(&nr) || !lauf.loeschbar {
                continue;
            }
            let pfad = ordner.join(&lauf.name);
            // Nach dem Lesen noch einmal: Ein weiterer Name kann inzwischen dazugekommen sein.
            if kennung(&lauf.datei, &pfad)
                .and_then(|_| entfernen(lauf.datei, &pfad))
                .is_err()
            {
                unklar.push(lauf.name);
            }
        }
    }
    let mut hinweisen = false;
    if oberflaeche {
        let mut melden: Vec<_> = unklar
            .into_iter()
            .map(|name| Zeile::Gemeldet { name })
            .collect();
        melden.retain(|zeile| !register.zeilen.contains(zeile));
        hinweisen = beschaedigt || (zu_viele && !melden.is_empty());
        if hinweisen {
            neu.extend(melden);
        }
    }
    let _ = register.anhaengen(neu);
    (Some(register), hinweisen)
}

#[cfg(test)]
mod tests;
