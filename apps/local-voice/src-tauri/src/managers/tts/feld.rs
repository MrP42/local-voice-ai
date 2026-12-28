//! Stand je Übersetzungsfeld (lva#1256): Seite + Original + Sprache.
//!
//! Korrekturtext und Stand liegen in DERSELBEN Datei
//! (`translations/felder/<Schlüssel>.json`, atomar geschrieben). `stand` steigt
//! bei jeder Änderung am Feld: Startabsicht, Start, Abbruch, Ende, bestätigte
//! Korrektur. Dazu kommen zwei Fassungen, damit ein alter Stand nie wiederkehrt:
//! eine je Feld (neu, sobald die Datei neu entsteht) und eine je Seite und
//! Original (`translations/seiten/…`), die bei jeder Änderung des gespeicherten
//! Originals, beim Löschen, bei Sync und Rücksicherung entfällt.
//!
//! Sperrreihenfolge: Auftragssperre (`translate_job`) und Seitensperre
//! (`commands::pages::lock`) vor der Feldsperre, nie umgekehrt.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::translator::{CANCELLED, DOPPELTER_START};

/// Fehlercode: der Stand hat sich seit der Abfrage geändert; neu abfragen.
pub const STAND_VERALTET: &str = "translation_state_outdated";
/// Fehlercode: der Aufruf stammt aus einer Ansicht vor dem Neuladen.
pub const SITZUNG_VERALTET: &str = "translation_view_outdated";
/// Fehlercode: Start ohne vorher festgehaltene Absicht.
pub const OHNE_ABSICHT: &str = "translation_start_without_intent";
const DEFEKT: &str = "Übersetzungsdaten dieses Feldes sind beschädigt";
/// So viele beendete Starts je Feld bleiben für die Auskunft stehen.
const BEENDETE_MAX: usize = 16;

/// Ein Übersetzungsfeld. Ohne Seite gibt es weder Korrektur noch Seitenfassung.
#[derive(Clone, Copy, Debug)]
pub struct Ziel<'a> {
    pub seite: Option<&'a str>,
    pub text: &'a str,
    pub lang: &'a str,
}

/// Was von der Seite gespeichert ist, wenn gefragt wird.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Platte {
    OhneSeite,
    Fehlt,
    Original(String),
}

/// Der Stand, auf dem eine Ansicht aufbaut.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct KorrekturBasis {
    pub fassung: String,
    pub stand: u32,
}

/// Warum eine Korrektur nicht geschrieben wurde. Sie bleibt dann bei der
/// Oberfläche und wird dort zur Entscheidung angeboten.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum KonfliktGrund {
    Neuer,
    OriginalGeaendert,
    SeiteFehlt,
    OhneStand,
    Defekt,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, specta::Type)]
pub struct Konflikt {
    pub grund: KonfliktGrund,
    /// Die Fassung, die stattdessen auf der Platte steht.
    pub gespeichert: Option<String>,
}

/// Ergebnis eines Ablegens: der neue Stand oder der Konflikt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, specta::Type)]
pub struct Abgelegt {
    pub basis: Option<KorrekturBasis>,
    pub konflikt: Option<Konflikt>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Zustand {
    Beantragt,
    Laeuft,
    Fertig,
    Fehler,
    Abgebrochen,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Start {
    ticket: String,
    zustand: Zustand,
    /// Kennung des Auftrags im Kern (bei Anschluss: die des laufenden).
    auftrag: Option<String>,
    fehler: Option<String>,
    sitzung: u32,
    /// Programmlauf: nach einem Neustart läuft davon nichts mehr.
    lauf: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Satz {
    schema: u32,
    fassung: String,
    stand: u32,
    korrektur: Option<String>,
    korrektur_stand: u32,
    #[serde(default)]
    auftraege: Vec<Start>,
}

impl Satz {
    fn neu(korrektur: Option<String>) -> Self {
        Self {
            schema: 1,
            fassung: ulid::Ulid::new().to_string(),
            stand: 0,
            korrektur,
            korrektur_stand: 0,
            auftraege: Vec::new(),
        }
    }

    fn aendere(&mut self) -> u32 {
        self.stand = self.stand.saturating_add(1);
        self.stand
    }

    fn setze_korrektur(&mut self, wert: Option<String>) {
        self.korrektur = wert;
        self.korrektur_stand = self.aendere();
    }
}

#[derive(Serialize, Deserialize)]
struct SeitenFassung {
    fassung: String,
    original: String,
}

/// Auskunft zu einem Start.
#[derive(Debug, PartialEq, Eq)]
pub enum Auskunft {
    /// Nie ein Beleg für Stillstand: der Start kann noch ankommen.
    Unbekannt,
    Beantragt,
    Laeuft {
        auftrag: String,
    },
    Beendet {
        auftrag: Option<String>,
        fehler: Option<String>,
    },
}

/// Ablageordner der Übersetzungen unter dem Datenordner.
pub fn ordner(data: &Path) -> PathBuf {
    data.join("translations")
}

/// Originaltext aus dem Seitenstand (alter Stand: reiner Text).
pub fn original_aus(roh: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(roh) {
        Ok(v) if v.is_object() => v["text"].as_str().unwrap_or_default().to_string(),
        _ => roh.to_string(),
    }
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn pruefsumme(text: &str) -> String {
    hex(text.replace("\r\n", "\n").trim().as_bytes())
}

fn schluessel(ziel: &Ziel) -> String {
    super::correction_key(ziel.seite.unwrap_or_default(), ziel.text.trim(), ziel.lang)
}

fn satz_pfad(dir: &Path, ziel: &Ziel) -> PathBuf {
    dir.join("felder")
        .join(format!("{}.json", schluessel(ziel)))
}

/// Korrekturdatei ohne Stand (Bestand); sie bleibt unverändert liegen.
fn alt_pfad(dir: &Path, ziel: &Ziel) -> PathBuf {
    dir.join(format!("{}.txt", schluessel(ziel)))
}

fn seiten_pfad(dir: &Path, seite: &str) -> PathBuf {
    dir.join("seiten")
        .join(format!("{}.json", hex(seite.as_bytes())))
}

/// Gespeicherter Satz und ob er eben erst entsteht. Unlesbares ist ein Fehler
/// und wird nie ersetzt.
fn lade(dir: &Path, ziel: &Ziel) -> Result<(Satz, bool), String> {
    match std::fs::read(satz_pfad(dir, ziel)) {
        Ok(roh) => {
            let satz: Satz = serde_json::from_slice(&roh).map_err(|_| DEFEKT.to_string())?;
            if satz.schema != 1 || satz.fassung.is_empty() || satz.korrektur_stand > satz.stand {
                return Err(DEFEKT.to_string());
            }
            Ok((satz, false))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let alt = match std::fs::read_to_string(alt_pfad(dir, ziel)) {
                Ok(s) => Some(s),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(format!("Übersetzung nicht lesbar: {e}")),
            };
            Ok((Satz::neu(alt), true))
        }
        Err(e) => Err(format!("Übersetzung nicht lesbar: {e}")),
    }
}

fn beendet(z: Zustand) -> bool {
    !matches!(z, Zustand::Beantragt | Zustand::Laeuft)
}

fn schreibe(dir: &Path, ziel: &Ziel, satz: &mut Satz) -> Result<(), String> {
    let mut weg = satz
        .auftraege
        .iter()
        .filter(|a| beendet(a.zustand))
        .count()
        .saturating_sub(BEENDETE_MAX);
    satz.auftraege.retain(|a| {
        let alt = weg > 0 && beendet(a.zustand);
        weg -= usize::from(alt);
        !alt
    });
    let bytes = serde_json::to_vec(satz).map_err(|e| e.to_string())?;
    crate::library_layout::schreibe_atomar(&satz_pfad(dir, ziel), &bytes)
}

/// Datei entfernen; „gab es nicht“ (auch: Ordner ist keiner) ist gelungen.
fn entferne(pfad: &Path) -> Result<(), String> {
    match std::fs::remove_file(pfad) {
        Ok(()) => Ok(()),
        Err(_) if !pfad.exists() => Ok(()),
        Err(e) => Err(format!("Übersetzungsstand nicht entwertbar: {e}")),
    }
}

/// Die Feldstände eines Programmlaufs.
pub struct FeldKern {
    /// Unter der Feldsperre: angekündigte Fassungen noch nicht gespeicherter
    /// Originale je (Ablage, Seite) als (Prüfsumme, Fassung).
    schloss: Mutex<HashMap<(PathBuf, String), (String, String)>>,
    /// Nummer der geladenen Ansicht; jedes Neuladen erhöht sie.
    sitzung: AtomicU32,
    lauf: String,
}

pub static KERN: LazyLock<FeldKern> = LazyLock::new(FeldKern::neu);

impl FeldKern {
    pub fn neu() -> Self {
        Self {
            schloss: Mutex::default(),
            sitzung: AtomicU32::new(0),
            lauf: ulid::Ulid::new().to_string(),
        }
    }

    fn sperre(&self) -> MutexGuard<'_, HashMap<(PathBuf, String), (String, String)>> {
        self.schloss.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Eine Ansicht wurde (neu) geladen: alle früheren Startberechtigungen
    /// sind damit entwertet.
    pub fn ansicht_geladen(&self) -> u32 {
        let _schloss = self.sperre();
        self.sitzung.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn wirksam(&self, start: &Start) -> Zustand {
        let verfallen = start.lauf != self.lauf
            || (start.zustand == Zustand::Beantragt
                && start.sitzung != self.sitzung.load(Ordering::SeqCst));
        if !beendet(start.zustand) && verfallen {
            Zustand::Abgebrochen
        } else {
            start.zustand
        }
    }

    /// Fassung der Seite für das Original `text`. `None`: dieses Original ist
    /// weder gespeichert noch angekündigt.
    fn seitenfassung(
        &self,
        angekuendigt: &mut HashMap<(PathBuf, String), (String, String)>,
        dir: &Path,
        seite: &str,
        text: &str,
        platte: &str,
        ankuendigen: bool,
    ) -> Result<Option<String>, String> {
        let summe = pruefsumme(text);
        let name = (dir.to_path_buf(), seite.to_string());
        let neu = || ulid::Ulid::new().to_string();
        if pruefsumme(platte) != summe {
            let bekannt = angekuendigt
                .get(&name)
                .filter(|(s, _)| *s == summe)
                .map(|(_, f)| f.clone());
            return Ok(bekannt.or_else(|| {
                ankuendigen.then(|| {
                    let fassung = neu();
                    angekuendigt.insert(name, (summe, fassung.clone()));
                    fassung
                })
            }));
        }
        let pfad = seiten_pfad(dir, seite);
        if let Some(stand) = std::fs::read(&pfad)
            .ok()
            .and_then(|roh| serde_json::from_slice::<SeitenFassung>(&roh).ok())
            .filter(|s| s.original == summe)
        {
            return Ok(Some(stand.fassung));
        }
        let stand = SeitenFassung {
            fassung: neu(),
            original: summe,
        };
        let bytes = serde_json::to_vec(&stand).map_err(|e| e.to_string())?;
        crate::library_layout::schreibe_atomar(&pfad, &bytes)?;
        Ok(Some(stand.fassung))
    }

    /// Stand, auf dem die Ansicht aufbaut: VOR dem Lesen des Inhalts abfragen.
    pub fn basis(
        &self,
        dir: &Path,
        ziel: &Ziel,
        platte: &Platte,
    ) -> Result<KorrekturBasis, String> {
        let mut angekuendigt = self.sperre();
        let seite = match (ziel.seite, platte) {
            (Some(seite), Platte::Original(original)) => self
                .seitenfassung(&mut angekuendigt, dir, seite, ziel.text, original, true)?
                .unwrap_or_default(),
            (_, Platte::Fehlt) => return Err("Seite nicht gefunden".to_string()),
            _ => String::new(),
        };
        let (mut satz, neu) = lade(dir, ziel)?;
        if neu {
            schreibe(dir, ziel, &mut satz)?;
        }
        Ok(KorrekturBasis {
            fassung: format!("{seite}.{}", satz.fassung),
            stand: satz.stand,
        })
    }

    /// Eine Korrektur ablegen, wenn ihre Grundlage noch gilt. `vorgaenger` sind
    /// eigene, vorher gesendete Texte, deren Antwort noch aussteht oder
    /// verloren ging.
    pub fn ablegen(
        &self,
        dir: &Path,
        ziel: &Ziel,
        platte: &Platte,
        wert: &str,
        basis: Option<&KorrekturBasis>,
        vorgaenger: &[String],
    ) -> Result<Abgelegt, String> {
        let mut angekuendigt = self.sperre();
        let konflikt = |grund, gespeichert| {
            Ok(Abgelegt {
                basis: None,
                konflikt: Some(Konflikt { grund, gespeichert }),
            })
        };
        let (Some(seite), Platte::Original(original)) = (ziel.seite, platte) else {
            return konflikt(KonfliktGrund::SeiteFehlt, None);
        };
        let (mut satz, _) = match lade(dir, ziel) {
            Ok(s) => s,
            Err(e) if e == DEFEKT => return konflikt(KonfliktGrund::Defekt, None),
            Err(e) => return Err(e),
        };
        let Some(basis) = basis else {
            return konflikt(KonfliktGrund::OhneStand, satz.korrektur);
        };
        let gilt = self
            .seitenfassung(&mut angekuendigt, dir, seite, ziel.text, original, false)?
            .map(|s| format!("{s}.{}", satz.fassung));
        if gilt.as_deref() != Some(basis.fassung.as_str()) {
            return konflikt(KonfliktGrund::OriginalGeaendert, satz.korrektur);
        }
        let neuer = satz.korrektur_stand > basis.stand
            && satz
                .korrektur
                .as_deref()
                .is_none_or(|k| k != wert && !vorgaenger.iter().any(|v| v == k));
        if neuer {
            return konflikt(KonfliktGrund::Neuer, satz.korrektur);
        }
        satz.setze_korrektur(Some(wert.to_string()));
        schreibe(dir, ziel, &mut satz)?;
        Ok(Abgelegt {
            basis: Some(KorrekturBasis {
                fassung: basis.fassung.clone(),
                stand: satz.stand,
            }),
            konflikt: None,
        })
    }

    /// Die Korrektur dieses Feldes; eine leere ist eine Korrektur.
    pub fn korrektur(&self, dir: &Path, ziel: &Ziel) -> Result<Option<String>, String> {
        let _schloss = self.sperre();
        Ok(lade(dir, ziel)?.0.korrektur)
    }

    /// Ausdrücklich neu übersetzen: eine leere Korrektur entfällt.
    pub fn entferne_leere(&self, dir: &Path, ziel: &Ziel) -> Result<(), String> {
        let _schloss = self.sperre();
        let (mut satz, _) = lade(dir, ziel)?;
        if satz.korrektur.as_deref() != Some("") {
            return Ok(());
        }
        satz.setze_korrektur(None);
        schreibe(dir, ziel, &mut satz)
    }

    /// Übernahme einer früheren Fassung: nur, wenn das Feld keine Korrektur hat.
    pub fn uebernimm(&self, dir: &Path, ziel: &Ziel, wert: &str) -> Result<(), String> {
        let _schloss = self.sperre();
        let (mut satz, _) = lade(dir, ziel)?;
        if satz.korrektur.is_some() {
            return Ok(());
        }
        satz.setze_korrektur(Some(wert.to_string()));
        schreibe(dir, ziel, &mut satz)
    }

    /// Startabsicht dauerhaft festhalten, BEVOR der Start übergeben wird.
    pub fn absicht(
        &self,
        dir: &Path,
        ziel: &Ziel,
        ticket: &str,
        erwartet: u32,
        sitzung: u32,
    ) -> Result<u32, String> {
        let _schloss = self.sperre();
        let (mut satz, _) = lade(dir, ziel)?;
        if let Some(start) = satz.auftraege.iter().find(|a| a.ticket == ticket) {
            return Err(match self.wirksam(start) {
                Zustand::Abgebrochen => CANCELLED.to_string(),
                _ => DOPPELTER_START.to_string(),
            });
        }
        if sitzung != self.sitzung.load(Ordering::SeqCst) {
            return Err(SITZUNG_VERALTET.to_string());
        }
        if satz.stand != erwartet {
            return Err(STAND_VERALTET.to_string());
        }
        satz.auftraege.push(Start {
            ticket: ticket.to_string(),
            zustand: Zustand::Beantragt,
            auftrag: None,
            fehler: None,
            sitzung,
            lauf: self.lauf.clone(),
        });
        satz.aendere();
        schreibe(dir, ziel, &mut satz)?;
        Ok(satz.stand)
    }

    /// Der Start kommt an: nur mit gültiger Absicht, sonst beginnt nichts.
    pub fn starte(
        &self,
        dir: &Path,
        ziel: &Ziel,
        ticket: &str,
        auftrag: &str,
    ) -> Result<(), String> {
        let _schloss = self.sperre();
        let (mut satz, _) = lade(dir, ziel)?;
        let Some(start) = satz.auftraege.iter_mut().find(|a| a.ticket == ticket) else {
            return Err(OHNE_ABSICHT.to_string());
        };
        match self.wirksam(start) {
            Zustand::Beantragt => {}
            Zustand::Abgebrochen => return Err(CANCELLED.to_string()),
            _ => return Err(DOPPELTER_START.to_string()),
        }
        start.zustand = Zustand::Laeuft;
        start.auftrag = Some(auftrag.to_string());
        satz.aendere();
        schreibe(dir, ziel, &mut satz)
    }

    pub fn beende(
        &self,
        dir: &Path,
        ziel: &Ziel,
        ticket: &str,
        fehler: Option<&str>,
    ) -> Result<(), String> {
        let _schloss = self.sperre();
        let (mut satz, _) = lade(dir, ziel)?;
        let Some(start) = satz.auftraege.iter_mut().find(|a| a.ticket == ticket) else {
            return Ok(());
        };
        start.zustand = match fehler {
            None => Zustand::Fertig,
            Some(CANCELLED) => Zustand::Abgebrochen,
            Some(_) => Zustand::Fehler,
        };
        start.fehler = fehler.map(str::to_string);
        satz.aendere();
        schreibe(dir, ziel, &mut satz)
    }

    /// Abbruch eines Starts, auch bevor er angekommen ist: er darf dann nie
    /// mehr beginnen. Ein schon laufender wird über seinen Auftrag abgebrochen.
    pub fn widerrufe(&self, dir: &Path, ziel: &Ziel, ticket: &str) -> Result<(), String> {
        let _schloss = self.sperre();
        let (mut satz, _) = lade(dir, ziel)?;
        match satz.auftraege.iter_mut().find(|a| a.ticket == ticket) {
            Some(start) if self.wirksam(start) == Zustand::Beantragt => {
                start.zustand = Zustand::Abgebrochen;
            }
            Some(_) => return Ok(()),
            None => satz.auftraege.push(Start {
                ticket: ticket.to_string(),
                zustand: Zustand::Abgebrochen,
                auftrag: None,
                fehler: None,
                sitzung: self.sitzung.load(Ordering::SeqCst),
                lauf: self.lauf.clone(),
            }),
        }
        satz.aendere();
        schreibe(dir, ziel, &mut satz)
    }

    /// Stand zu einem Start. `erwartet` ist der Stand, auf dem seine Absicht
    /// aufbaut: ist er überholt und der Start nicht verzeichnet, kommt er nie.
    pub fn auskunft(
        &self,
        dir: &Path,
        ziel: &Ziel,
        ticket: &str,
        erwartet: Option<u32>,
    ) -> Auskunft {
        let _schloss = self.sperre();
        let Ok((satz, _)) = lade(dir, ziel) else {
            return Auskunft::Unbekannt;
        };
        let abgebrochen = || Some(CANCELLED.to_string());
        let Some(start) = satz.auftraege.iter().find(|a| a.ticket == ticket) else {
            return match erwartet {
                Some(e) if satz.stand > e => Auskunft::Beendet {
                    auftrag: None,
                    fehler: abgebrochen(),
                },
                _ => Auskunft::Unbekannt,
            };
        };
        match self.wirksam(start) {
            Zustand::Beantragt => Auskunft::Beantragt,
            Zustand::Laeuft => Auskunft::Laeuft {
                auftrag: start.auftrag.clone().unwrap_or_default(),
            },
            Zustand::Abgebrochen => Auskunft::Beendet {
                auftrag: start.auftrag.clone(),
                fehler: abgebrochen(),
            },
            Zustand::Fertig | Zustand::Fehler => Auskunft::Beendet {
                auftrag: start.auftrag.clone(),
                fehler: start.fehler.clone(),
            },
        }
    }

    /// Vor dem Speichern eines Seitenstands (unter der Seitensperre): ändert
    /// sich das Original, gilt kein früherer Stand mehr.
    pub fn seite_gespeichert(
        &self,
        dir: &Path,
        seite: &str,
        alt: &str,
        neu: &str,
    ) -> Result<(), String> {
        let summe = pruefsumme(neu);
        if pruefsumme(alt) == summe {
            return Ok(());
        }
        let mut angekuendigt = self.sperre();
        let fassung = angekuendigt
            .remove(&(dir.to_path_buf(), seite.to_string()))
            .filter(|(s, _)| *s == summe)
            .map(|(_, f)| f);
        let pfad = seiten_pfad(dir, seite);
        entferne(&pfad)?;
        // Die angekündigte Fassung übernehmen: die Ansicht baut schon auf ihr auf.
        if let Some(fassung) = fassung {
            let stand = SeitenFassung {
                fassung,
                original: summe,
            };
            let bytes = serde_json::to_vec(&stand).map_err(|e| e.to_string())?;
            if let Err(e) = crate::library_layout::schreibe_atomar(&pfad, &bytes) {
                log::warn!("page revision not written: {e}");
            }
        }
        Ok(())
    }

    /// Seite gelöscht, neu angelegt oder von außen ersetzt.
    pub fn entwerte_seite(&self, dir: &Path, seite: &str) -> Result<(), String> {
        let mut angekuendigt = self.sperre();
        angekuendigt.remove(&(dir.to_path_buf(), seite.to_string()));
        entferne(&seiten_pfad(dir, seite))
    }

    /// Rücksicherung oder Umbau der Ablage: keine Seite behält ihre Fassung.
    pub fn entwerte_alle(&self, dir: &Path) -> Result<(), String> {
        let mut angekuendigt = self.sperre();
        angekuendigt.retain(|(d, _), _| d != dir);
        let seiten = dir.join("seiten");
        match std::fs::remove_dir_all(&seiten) {
            Ok(()) => Ok(()),
            Err(_) if !seiten.exists() => Ok(()),
            Err(e) => Err(format!("Übersetzungsstand nicht entwertbar: {e}")),
        }
    }
}

#[cfg(test)]
#[path = "feld_tests.rs"]
mod tests;
