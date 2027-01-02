//! Symbol und Farbe je Projekt (lva#1418). Nur auf diesem Gerät.
//! Bibliothekssicherung und Geräteabgleich erfassen diese Datei nicht.
//! Unabhängig von der Dokumentenablage und ihren Projektbindungen.

use super::dienst::SuiteProjekt;
use super::herkunft::suite_id_gueltig;
use super::{Fehler, Res};
use crate::managers::meetings::search::index::Folder;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs::{File, TryLockError};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use wai_projekte::{ProjektFehler, Projektverzeichnis};
use wai_security::Principal;

const DATEI: &str = "projekt-aussehen.json";
const VERSION: u64 = 1;
/// Beide Grenzen halten den Speicher beim Öffnen der Projektliste klein. So viele Projekte mit
/// den längsten Schlüsseln bleiben unter der Dateigrenze.
const MAX_PROJEKTE: usize = 10_000;
const MAX_BYTES: u64 = 2 * 1024 * 1024;
/// Wiederholungen bei kurz verweigertem Zugriff, im Abstand von 20 ms.
const VERSUCHE: u32 = 25;
const FRIST: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub(crate) struct Speicher {
    pub(super) verzeichnis: Arc<Projektverzeichnis>,
    datei: PathBuf,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, specta::Type)]
pub struct Aussehen {
    symbol: Option<String>,
    farbe: Option<String>,
}

// Direkt typisiert lesen, ohne beliebigen Inhalt erst als Baum aufzubauen.
// Serde akzeptiert für Strukturen auch Folgen. Hier sind nur Objekte erlaubt.
impl<'de> Deserialize<'de> for Aussehen {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Roh {
            // Beide Felder sind Pflicht, auch wenn ihr Wert null ist.
            #[serde(deserialize_with = "Deserialize::deserialize")]
            symbol: Option<String>,
            #[serde(deserialize_with = "Deserialize::deserialize")]
            farbe: Option<String>,
        }
        struct Objekt;
        impl<'de> serde::de::Visitor<'de> for Objekt {
            type Value = Aussehen;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("ein Objekt mit Symbol und Farbe")
            }

            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                map: M,
            ) -> Result<Self::Value, M::Error> {
                let Roh { symbol, farbe } =
                    Roh::deserialize(serde::de::value::MapAccessDeserializer::new(map))?;
                Ok(Aussehen { symbol, farbe })
            }
        }
        de.deserialize_map(Objekt)
    }
}

#[derive(Clone, Serialize)]
pub(crate) struct Aenderung {
    id: String,
    #[serde(flatten)]
    aussehen: Aussehen,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Werte {
    version: u64,
    #[serde(deserialize_with = "eindeutige_projekte")]
    projekte: BTreeMap<String, Aussehen>,
}

// Ein doppelter Schlüssel würde beim Einlesen einen Eintrag still verwerfen.
fn eindeutige_projekte<'de, D>(de: D) -> Result<BTreeMap<String, Aussehen>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct Projekte;
    impl<'de> serde::de::Visitor<'de> for Projekte {
        type Value = BTreeMap<String, Aussehen>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("ein Objekt mit eindeutigen Projektkennungen")
        }

        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> Result<Self::Value, M::Error> {
            let mut projekte = BTreeMap::new();
            while let Some((id, aussehen)) = map.next_entry()? {
                if projekte.len() == MAX_PROJEKTE {
                    return Err(serde::de::Error::custom("Zu viele Projekte"));
                }
                if projekte.insert(id, aussehen).is_some() {
                    return Err(serde::de::Error::custom("Doppelte Projektkennung"));
                }
            }
            Ok(projekte)
        }
    }
    de.deserialize_map(Projekte)
}

impl Default for Werte {
    fn default() -> Self {
        Self {
            version: VERSION,
            projekte: BTreeMap::new(),
        }
    }
}

impl Werte {
    pub(crate) fn projekte(&self, liste: &mut [SuiteProjekt]) {
        for p in liste {
            if let Some(a) = self.projekte.get(&p.id) {
                p.symbol = a.symbol.clone();
                p.farbe = a.farbe.clone();
            }
        }
    }

    pub(crate) fn ordner(&self, liste: &mut [Folder]) {
        for f in liste {
            if let Some(a) = f.projekt_id.as_ref().and_then(|id| self.projekte.get(id)) {
                f.symbol = a.symbol.clone();
                f.farbe = a.farbe.clone();
            }
        }
    }
}

fn schluessel(wert: &str) -> bool {
    let mut bytes = wert.bytes();
    wert.len() <= 32
        && bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

impl Aussehen {
    fn gueltig(&self) -> bool {
        self.symbol.as_deref().is_none_or(schluessel)
            && self.farbe.as_deref().is_none_or(schluessel)
    }
}

fn unlesbar() -> Fehler {
    Fehler::neu(
        "projekte.aussehen.unlesbar",
        "Symbole und Farben sind nicht lesbar.",
    )
}

fn schreiben() -> Fehler {
    Fehler::neu(
        "projekte.aussehen.schreiben",
        "Symbol und Farbe konnten nicht gespeichert werden.",
    )
}

fn belegt() -> Fehler {
    Fehler::neu(
        "projekte.aussehen.belegt",
        "Ein anderes Fenster speichert gerade. Bitte erneut versuchen.",
    )
}

/// Windows verweigert beim Ersetzen kurz den Zugriff, ebenso ein Virenscanner. Das ist kein
/// kaputter Inhalt, darum bis zu `versuche` Mal erneut lesen.
fn bytes_lesen(pfad: &Path, versuche: u32) -> std::io::Result<Vec<u8>> {
    let lesen = || {
        let mut bytes = Vec::new();
        File::open(pfad)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    for _ in 0..versuche {
        match lesen() {
            Err(e) if zugriff_verweigert(&e) => std::thread::sleep(Duration::from_millis(20)),
            ergebnis => return ergebnis,
        }
    }
    lesen()
}

fn zugriff_verweigert(e: &std::io::Error) -> bool {
    // 32 und 33: von einem anderen Programm gesperrt (nur Windows).
    e.kind() == ErrorKind::PermissionDenied
        || (cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33)))
}

fn lesen_eine(pfad: &Path, versuche: u32) -> Res<Option<Werte>> {
    /// Die Fassung zuerst und ohne Blick auf den Rest: eine neuere darf anders aufgebaut sein.
    #[derive(Deserialize)]
    struct Kopf {
        version: u64,
    }
    let bytes = match bytes_lesen(pfad, versuche) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(unlesbar()),
    };
    if bytes.len() as u64 > MAX_BYTES {
        return Err(unlesbar());
    }
    if bytes.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
        return Err(unlesbar());
    }
    let kopf: Kopf = serde_json::from_slice(&bytes).map_err(|_| unlesbar())?;
    if kopf.version != VERSION {
        return Err(Fehler::neu(
            "projekte.aussehen.version",
            "Diese Version der Datei mit Symbolen und Farben wird nicht unterstützt.",
        ));
    }
    let werte: Werte = serde_json::from_slice(&bytes).map_err(|_| unlesbar())?;
    if werte
        .projekte
        .iter()
        .any(|(id, a)| !suite_id_gueltig(id) || !a.gueltig())
    {
        return Err(unlesbar());
    }
    Ok(Some(werte))
}

fn laden(pfad: &Path, versuche: u32) -> Res<Werte> {
    if let Some(werte) = lesen_eine(pfad, versuche)? {
        return Ok(werte);
    }
    Ok(lesen_eine(&pfad.with_extension("json.bak"), versuche)?.unwrap_or_default())
}

fn vorbereiten(ziel: &Path, bytes: &[u8]) -> std::io::Result<tempfile::NamedTempFile> {
    let ordner = ziel.parent().unwrap_or_else(|| Path::new("."));
    let mut tmp = tempfile::Builder::new()
        .prefix(".projekt-aussehen-")
        .suffix(".tmp")
        .tempfile_in(ordner)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    Ok(tmp)
}

fn ersetzen(ziel: &Path, bytes: &[u8]) -> std::io::Result<()> {
    vorbereiten(ziel, bytes)?
        .persist(ziel)
        .map_err(|e| e.error)?;
    Ok(())
}

/// Die Sperrdatei bleibt liegen. Jeder Schreibvorgang öffnet sie neu.
/// Der Dateigriff hält die Sperre auch über die asynchrone Datenbankabfrage.
struct Gesperrt {
    _sperre: File,
    datei: PathBuf,
    werte: Werte,
    kopie: Option<Werte>,
    hauptdatei: bool,
}

impl Gesperrt {
    fn oeffnen(datei: PathBuf, frist: Duration) -> Res<Self> {
        let sperre = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(datei.with_extension("json.lock"))
            .map_err(|_| schreiben())?;
        let beginn = Instant::now();
        loop {
            match sperre.try_lock() {
                Ok(()) => break,
                Err(TryLockError::WouldBlock) => {
                    let rest = frist.saturating_sub(beginn.elapsed());
                    if rest.is_zero() {
                        return Err(belegt());
                    }
                    std::thread::sleep(rest.min(Duration::from_millis(10)));
                }
                Err(_) => return Err(schreiben()),
            }
        }
        let haupt = lesen_eine(&datei, VERSUCHE)?;
        // Auch eine beschädigte oder neuere Sicherung vor Überschreiben schützen.
        let kopie = lesen_eine(&datei.with_extension("json.bak"), VERSUCHE)?;
        let hauptdatei = haupt.is_some();
        let werte = haupt.or_else(|| kopie.clone()).unwrap_or_default();
        Ok(Self {
            _sperre: sperre,
            datei,
            werte,
            kopie,
            hauptdatei,
        })
    }

    fn haupt_speichern(&self) -> Res<Vec<u8>> {
        if self.werte.projekte.len() > MAX_PROJEKTE {
            return Err(schreiben());
        }
        let bytes = serde_json::to_vec(&self.werte).map_err(|_| schreiben())?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(schreiben());
        }
        ersetzen(&self.datei, &bytes).map_err(|_| schreiben())?;
        Ok(bytes)
    }

    fn sichern(&self, bytes: &[u8]) -> Res<()> {
        ersetzen(&self.datei.with_extension("json.bak"), bytes).map_err(|_| {
            Fehler::neu(
                "projekte.aussehen.sicherung",
                "Symbol und Farbe sind gespeichert. Die Sicherungskopie fehlt.",
            )
        })
    }

    fn bereinigen(mut self, behalten: impl Fn(&str) -> bool) -> Res<()> {
        if !self.hauptdatei && self.kopie.is_none() {
            return Ok(());
        }
        let vorher = self.werte.projekte.len();
        self.werte.projekte.retain(|id, _| behalten(id));
        if self.hauptdatei
            && vorher == self.werte.projekte.len()
            && self.kopie.as_ref() == Some(&self.werte)
        {
            return Ok(());
        }
        self.sichern(&self.haupt_speichern()?)
    }

    fn sichern_und_melden(&self, bytes: &[u8], melden: impl FnOnce()) -> Res<()> {
        let ergebnis = self.sichern(bytes);
        // In Schreibreihenfolge melden, auch wenn nur die Kopie scheiterte.
        melden();
        ergebnis
    }
}

impl Speicher {
    pub(super) async fn oeffnen(db: &Path) -> Res<Self> {
        Ok(Self {
            verzeichnis: Arc::new(Projektverzeichnis::oeffnen(db).await?),
            datei: db.with_file_name(DATEI),
        })
    }

    /// Für Listen: wartet nie auf eine gesperrte Datei. Der Abgleich über `lesen_alle` holt die
    /// Werte nach.
    pub(crate) async fn lesen(&self) -> Werte {
        let datei = self.datei.clone();
        let ergebnis = tokio::task::spawn_blocking(move || laden(&datei, 0))
            .await
            .map_err(|_| unlesbar())
            .and_then(|wert| wert);
        ergebnis.unwrap_or_else(|e| {
            log::warn!("Projektaussehen nicht lesbar ({})", e.code);
            Werte::default()
        })
    }

    /// Alle gespeicherten Werte in einem Zug; Projekte ohne Wahl fehlen darin. Anders als `lesen`
    /// meldet das einen Fehler, statt eine unlesbare Datei wie „keine Wahl“ aussehen zu lassen.
    pub(crate) async fn lesen_alle(&self) -> Res<BTreeMap<String, Aussehen>> {
        let datei = self.datei.clone();
        let werte = tokio::task::spawn_blocking(move || laden(&datei, VERSUCHE))
            .await
            .map_err(|_| unlesbar())??;
        Ok(werte.projekte)
    }

    /// Erst die eigene Dateisperre, dann die reine Abfrage im Projektverzeichnis.
    /// Aufrufer halten weder Ablagesperre noch Versandschutz.
    async fn sperren(&self) -> Res<Gesperrt> {
        if self.verzeichnis.nur_lesend() {
            return Err(super::dienst::schema_neuer());
        }
        let datei = self.datei.clone();
        tokio::task::spawn_blocking(move || Gesperrt::oeffnen(datei, FRIST))
            .await
            .map_err(|_| schreiben())?
    }

    pub(crate) async fn setzen(
        &self,
        principal: &Principal,
        id: String,
        symbol: Option<String>,
        farbe: Option<String>,
        melden: impl FnOnce(Aenderung) + Send + 'static,
    ) -> Res<()> {
        let aussehen = Aussehen { symbol, farbe };
        if !suite_id_gueltig(&id) || !aussehen.gueltig() {
            return Err(Fehler::ungueltig(
                "Ungültige Projektkennung, Symbol oder Farbe.",
            ));
        }
        let mut stand = self.sperren().await?;
        let projekt = self.verzeichnis.projekt_lesen(principal, &id).await?;
        if projekt.archived {
            return Err(ProjektFehler::Archiviert.into());
        }
        tokio::task::spawn_blocking(move || {
            if aussehen == Aussehen::default() {
                stand.werte.projekte.remove(&id);
            } else {
                stand.werte.projekte.insert(id.clone(), aussehen.clone());
            }
            let bytes = stand.haupt_speichern()?;
            stand.sichern_und_melden(&bytes, || melden(Aenderung { id, aussehen }))
        })
        .await
        .map_err(|_| schreiben())?
    }

    pub(super) async fn entfernen(&self, id: &str) -> Res<()> {
        let stand = self.sperren().await?;
        let id = id.to_owned();
        tokio::task::spawn_blocking(move || stand.bereinigen(|p| p != id))
            .await
            .map_err(|_| schreiben())?
    }

    pub(super) async fn pflegen(&self, principal: &Principal) -> Res<()> {
        let stand = self.sperren().await?;
        let alle = self.verzeichnis.projekte_auflisten(principal, true).await?;
        let ids: HashSet<_> = alle.into_iter().map(|p| p.id).collect();
        tokio::task::spawn_blocking(move || stand.bereinigen(|id| ids.contains(id)))
            .await
            .map_err(|_| schreiben())?
    }
}

#[cfg(test)]
mod tests;
