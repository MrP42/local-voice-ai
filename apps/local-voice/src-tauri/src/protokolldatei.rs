//! Was im Protokoll steht und wohin es geschrieben wird.
//!
//! Fremdbibliotheken protokollieren auf den Stufen Debug und Trace auch Inhalte: `enigo`
//! schreibt dort jeden getippten Text aus, also das Diktat. Ihre Stufe ist deshalb fest
//! gedeckelt, unabhängig von der Einstellung des Nutzers.
//!
//! Jeder Programmlauf legt eine eigene, neue Datei `local-voice-<Zeit>-<Prozess>.log` an. Zwei Läufe
//! teilen sich nie eine Datei, also braucht es weder Sperre noch Rotation, und ein vorhandener
//! Verweis oder Hardlink wird nie beschrieben. Dieses Modul löscht, leert und benennt nichts um:
//! Frühere Läufe räumt `protokolle_aufraeumen` auf, über alte Protokolle (`handy.log`) entscheidet `altprotokolle`.
//!
//! Die Datei bleibt bis zum Ende des Prozesses offen, auch wenn nichts mehr hineingeschrieben wird. Daran erkennt das
//! Aufräumen einen laufenden Prozess.
use crate::altprotokolle::KANN_LOESCHEN;
use crate::protokolle_aufraeumen::{anlegen, laeuft, Angelegt, Siegel, Umfeld};
use log::{LevelFilter, Metadata};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

const PRAEFIX: &str = "local-voice-";
const ENDUNG: &str = ".log";
/// So viel schreibt ein Lauf höchstens. Zehn aufbewahrte Läufe lassen damit Platz für zwei neue.
pub const MAX_JE_LAUF: u64 = 4_000_000;
/// So viel dürfen alle eigenen Protokolle zusammen belegen, danach schreibt kein neuer Lauf mehr.
pub const MAX_GESAMT: u64 = 50_000_000;
/// Mit weniger Platz lohnt kein neuer Lauf.
const MINDESTENS: u64 = 100_000;
/// So lange wartet ein Eintrag höchstens auf den Datenträger. Danach wartet keiner mehr, bis der aufgeholt hat.
const MAX_WARTEN: Duration = Duration::from_millis(250);
/// So lange wartet das Ende eines Kommandozeilenlaufs höchstens auf gestaute Einträge.
const MAX_ABSCHLUSS: Duration = Duration::from_secs(3);
/// So viele Einträge dürfen sich bei einem stockenden Datenträger stauen, weitere entfallen.
const MAX_STAU: usize = 2_000;

/// Letzte Zeile eines regulär beendeten Laufs, der nicht im Register steht.
const SCHLUSS: &str = "[Ende des Protokolls]\n";

/// Eigene Crates; alles andere gilt als fremd, auch künftige Abhängigkeiten.
const EIGENE: [&str; 5] = [
    "local_voice_ai",
    "local_voice_ai_lib",
    "lva_extrakt",
    "hoersync",
    "besprechungsplanung",
];
const EIGENES_PRAEFIX: &str = "wai_";

fn grenze(target: &str) -> LevelFilter {
    let krate = target.split("::").next().unwrap_or_default();
    if EIGENE.contains(&krate) || krate.starts_with(EIGENES_PRAEFIX) {
        LevelFilter::Trace
    } else if krate == "enigo" {
        // Auch Warnungen nennen dort einzelne getippte Zeichen.
        LevelFilter::Error
    } else {
        LevelFilter::Info
    }
}

/// Kommt der Eintrag aus der Tipp-Bibliothek und kann Getipptes nennen? Gilt auch für die Konsole, dort ist sonst alles
/// erlaubt, was `RUST_LOG` verlangt.
pub fn tippt(metadata: &Metadata) -> bool {
    metadata.target().split("::").next() == Some("enigo") && metadata.level() > LevelFilter::Error
}

/// Darf der Eintrag in Datei und Protokollansicht? `eingestellt` ist die Stufe des Nutzers.
pub fn erlaubt(metadata: &Metadata, eingestellt: LevelFilter) -> bool {
    metadata.level() <= eingestellt.min(grenze(metadata.target()))
}

/// Warum nicht (weiter) protokolliert wird. Die Oberfläche übersetzt das Kürzel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stoerung {
    /// Der Ordner fehlt, ist umgeleitet oder nicht beschreibbar.
    Ordner,
    /// Die eigenen Protokolle belegen zusammen `MAX_GESAMT`.
    Gesamt,
    /// Dieser Lauf hat `MAX_JE_LAUF` erreicht.
    Lauf,
    /// Frühere Protokolle blieben liegen, weil sie sich nicht sicher zuordnen oder nicht entfernen ließen.
    Aufraeumen,
}

impl Stoerung {
    pub fn kuerzel(self) -> &'static str {
        match self {
            Self::Ordner => "ordner",
            Self::Gesamt => "gesamt",
            Self::Lauf => "lauf",
            Self::Aufraeumen => "aufraeumen",
        }
    }
}

type Melder = Box<dyn Fn(Stoerung) + Send + Sync>;

static ORDNER: OnceLock<PathBuf> = OnceLock::new();
static UMFELD: OnceLock<Umfeld> = OnceLock::new();
static MELDER: OnceLock<Melder> = OnceLock::new();
static STOERUNG: Mutex<Option<Stoerung>> = Mutex::new(None);

/// Muss vor dem ersten Eintrag laufen. `melder` darf nicht selbst protokollieren.
pub fn einrichten(
    ordner: Option<PathBuf>,
    umfeld: Option<Umfeld>,
    melder: impl Fn(Stoerung) + Send + Sync + 'static,
) {
    if let Some(umfeld) = umfeld {
        let _ = UMFELD.set(umfeld);
    }
    let _ = MELDER.set(Box::new(melder));
    match ordner {
        Some(ordner) => {
            let _ = ORDNER.set(ordner);
        }
        None => melden(Stoerung::Ordner),
    }
}

/// Die Störung dieses Laufs; die Oberfläche fragt sie beim Start ab, falls sie das Ereignis verpasst hat.
pub fn stoerung() -> Option<Stoerung> {
    *STOERUNG.lock().unwrap_or_else(|e| e.into_inner())
}

fn melden(stoerung: Stoerung) {
    {
        let mut bisher = STOERUNG.lock().unwrap_or_else(|e| e.into_inner());
        // Dass nicht mehr protokolliert wird, wiegt schwerer als liegen gebliebene Dateien.
        if stoerung == Stoerung::Aufraeumen && bisher.is_some() {
            return;
        }
        *bisher = Some(stoerung);
    }
    if let Some(melder) = MELDER.get() {
        melder(stoerung);
    }
}

fn ist_verweis(pfad: &Path) -> io::Result<bool> {
    // Unter Windows gelten auch Junctions als Verweis, Cloud-Platzhalter (OneDrive) nicht.
    Ok(std::fs::symlink_metadata(pfad)?.file_type().is_symlink())
}

/// Legt den Protokollordner an und lehnt ihn ab, wenn er oder der App-Ordner darüber umgeleitet ist. Weiter oben sind
/// Verweise üblich (`/var` auf dem Mac, umgeleitete Profile) und Sache des Systems.
fn ordner_pruefen(ordner: &Path) -> io::Result<()> {
    let eltern = ordner.parent().filter(|e| !e.as_os_str().is_empty());
    if eltern.is_some_and(|e| ist_verweis(e).unwrap_or(false)) {
        return Err(io::Error::other("App-Ordner ist umgeleitet"));
    }
    std::fs::create_dir_all(ordner)?;
    if ist_verweis(ordner)? {
        return Err(io::Error::other("Protokollordner ist umgeleitet"));
    }
    Ok(())
}

/// `local-voice-<14 Ziffern>-<Prozess>[-<Nr>].log`, nichts anderes.
pub fn ist_eigene(name: &str) -> bool {
    let Some(rest) = name
        .strip_prefix(PRAEFIX)
        .and_then(|r| r.strip_suffix(ENDUNG))
    else {
        return false;
    };
    let teile: Vec<&str> = rest.split('-').collect();
    matches!(teile.len(), 2 | 3)
        && teile[0].len() == 14
        && teile
            .iter()
            .all(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()))
}

fn belegt(ordner: &Path) -> io::Result<u64> {
    let mut summe = 0;
    for eintrag in std::fs::read_dir(ordner)? {
        let eintrag = eintrag?;
        if ist_eigene(&eintrag.file_name().to_string_lossy()) {
            let laenge = eintrag.metadata()?.len();
            // Ein laufender Prozess darf seine Datei noch füllen: Dieser Platz ist vergeben.
            let waechst = KANN_LOESCHEN && laenge < MAX_JE_LAUF && laeuft(&eintrag.path());
            summe += if waechst { MAX_JE_LAUF } else { laenge };
        }
    }
    Ok(summe)
}

/// Neue Datei, ihr Name und wie viel dieser Lauf hineinschreiben darf.
pub fn oeffnen(ordner: &Path, zeit: &str, prozess: u32) -> Result<(File, String, u64), Stoerung> {
    ordner_pruefen(ordner).map_err(|_| Stoerung::Ordner)?;
    let frei = MAX_GESAMT.saturating_sub(belegt(ordner).map_err(|_| Stoerung::Ordner)?);
    if frei < MINDESTENS {
        return Err(Stoerung::Gesamt);
    }
    for nr in 0..100 {
        let zusatz = if nr == 0 {
            String::new()
        } else {
            format!("-{nr}")
        };
        let name = format!("{PRAEFIX}{zeit}-{prozess}{zusatz}{ENDUNG}");
        // `create_new` nimmt nur einen freien Namen: nichts Vorhandenes wird geöffnet, kein Verweis verfolgt.
        match OpenOptions::new()
            .read(true)
            .append(true)
            .create_new(true)
            .open(ordner.join(&name))
        {
            // Wurde der Ordner zwischen Prüfung und Anlegen ausgetauscht, bleibt nur eine leere Datei zurück.
            Ok(datei) => {
                ordner_pruefen(ordner).map_err(|_| Stoerung::Ordner)?;
                // Unter Windows genügt die offene Datei, eine Sperre hielte dort auch Leser ab.
                if cfg!(not(windows)) {
                    let _ = datei.try_lock();
                }
                return Ok((datei, name, frei.min(MAX_JE_LAUF)));
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(_) => break,
        }
    }
    Err(Stoerung::Ordner)
}

enum Stand {
    Wartet,
    Offen {
        datei: Box<dyn Write + Send>,
        rest: u64,
        siegel: Option<Box<Siegel>>,
    },
    /// Hält die Datei weiter offen: Der Prozess läuft noch.
    Aus {
        _datei: Option<Box<dyn Write + Send>>,
    },
}

enum Auftrag {
    Eintrag(Vec<u8>),
    Ende,
}

/// Schreibt auf den Datenträger. Läuft nur im eigenen Faden, siehe `Schreiber`.
struct Ablage {
    stand: Stand,
    ordner: fn() -> Option<PathBuf>,
    melden: fn(Stoerung),
}

impl Ablage {
    fn aus(&mut self, grund: Stoerung) {
        self.anhalten();
        (self.melden)(grund);
    }

    fn anhalten(&mut self) {
        let datei = match std::mem::replace(&mut self.stand, Stand::Wartet) {
            Stand::Offen { datei, .. } => Some(datei),
            Stand::Aus { _datei } => _datei,
            Stand::Wartet => None,
        };
        self.stand = Stand::Aus { _datei: datei };
    }

    /// Der Prozess endet regulär. Danach kommt kein Eintrag mehr dazu.
    fn abschliessen(&mut self, vollstaendig: bool) {
        if let (Stand::Offen { datei, siegel, .. }, true) = (&mut self.stand, vollstaendig) {
            let schluss = siegel
                .as_ref()
                .map_or_else(|| SCHLUSS.to_string(), |s| s.schluss());
            let _ = datei
                .write_all(schluss.as_bytes())
                .and_then(|()| datei.flush());
        }
        self.anhalten();
    }

    /// `eintrag` ist ein ganzer Eintrag. An der Grenze entfällt er ganz; scheitert das Schreiben (Platte voll), kann
    /// ein Teil stehen bleiben, danach kommt nichts mehr.
    fn schreiben(&mut self, eintrag: &[u8]) {
        if matches!(self.stand, Stand::Wartet) {
            let Some(ordner) = (self.ordner)() else {
                return;
            };
            let zeit = chrono::Local::now().format("%Y%m%d%H%M%S").to_string();
            match anlegen(&ordner, UMFELD.get(), &zeit, std::process::id()) {
                Ok(Angelegt {
                    datei,
                    rest,
                    siegel,
                    hinweisen,
                }) => {
                    self.stand = Stand::Offen {
                        datei: Box::new(datei),
                        rest,
                        siegel,
                    };
                    if hinweisen {
                        (self.melden)(Stoerung::Aufraeumen);
                    }
                }
                Err(grund) => self.aus(grund),
            }
        }
        if let Stand::Offen {
            datei,
            rest,
            siegel,
        } = &mut self.stand
        {
            let laenge = eintrag.len() as u64;
            if laenge > *rest {
                self.aus(Stoerung::Lauf);
            } else if datei
                .write_all(eintrag)
                .and_then(|()| datei.flush())
                .is_err()
            {
                self.aus(Stoerung::Ordner);
            } else {
                *rest -= laenge;
                if let Some(siegel) = siegel {
                    siegel.dazu(eintrag);
                }
            }
        }
    }
}

/// So viele Einträge hat der Faden erledigt, von so vielen abgegebenen.
#[derive(Default)]
struct Erledigt {
    zahl: Mutex<u64>,
    neu: Condvar,
    abgegeben: AtomicU64,
    /// Mindestens ein Eintrag kam wegen des Staus nicht an.
    verloren: AtomicBool,
    faden: OnceLock<SyncSender<Auftrag>>,
}

impl Erledigt {
    /// `true`, wenn nach höchstens `frist` alles bis hierher Abgegebene erledigt ist.
    fn abwarten(&self, frist: Duration) -> bool {
        let ziel = self.abgegeben.load(Ordering::SeqCst);
        let zahl = self.zahl.lock().unwrap_or_else(|e| e.into_inner());
        let (zahl, _) = self
            .neu
            .wait_timeout_while(zahl, frist, |zahl| *zahl < ziel)
            .unwrap_or_else(|e| e.into_inner());
        *zahl >= ziel
    }
}

impl Erledigt {
    /// Schließt die Datei dieses Laufs inhaltlich ab. `true`, wenn binnen `frist` alles angekommen ist.
    fn abschliessen(&self, frist: Duration) -> bool {
        if let Some(faden) = self.faden.get() {
            if faden.try_send(Auftrag::Ende).is_ok() {
                self.abgegeben.fetch_add(1, Ordering::SeqCst);
            }
        }
        self.abwarten(frist) && !self.verloren.load(Ordering::SeqCst)
    }
}

static LAUF: OnceLock<Arc<Erledigt>> = OnceLock::new();

/// Als Letztes vor dem Ende der Oberfläche oder der Windows-Sitzung aufrufen. Spätere Einträge entfallen.
pub fn abschliessen() {
    if let Some(lauf) = LAUF.get() {
        lauf.abschliessen(MAX_WARTEN);
    }
}

/// Beendet einen Kommandozeilenlauf und lässt dem Protokoll vorher höchstens `MAX_ABSCHLUSS` Zeit.
pub fn beenden(code: i32) -> ! {
    let fehlt = |l: &Arc<Erledigt>| !l.abschliessen(MAX_ABSCHLUSS);
    if LAUF.get().is_some_and(fehlt) || stoerung().is_some() {
        eprintln!("Das Protokoll dieses Laufs ist unvollständig.");
    }
    std::process::exit(code)
}

/// Ziel des Log-Plugins. Meldet nie einen Fehler zurück: Ohne Protokoll läuft die App weiter und warnt.
///
/// Ordnersuche und Schreiben laufen in einem eigenen Faden. Ein stockendes Netzlaufwerk hält die App damit einmal
/// `MAX_WARTEN` auf, nicht jeden Eintrag und nicht das Beenden. Sonst steht ein Eintrag wie bisher auf dem
/// Datenträger, sobald der Aufruf zurückkehrt, auch vor einem Absturz.
pub struct Schreiber {
    /// Bis zum ersten Eintrag mit bekanntem Ordner.
    ablage: Option<Ablage>,
    faden: Option<SyncSender<Auftrag>>,
    erledigt: Arc<Erledigt>,
    /// Seit dem letzten angenommenen Eintrag entfallen.
    entfallen: u64,
    stockt: bool,
}

impl Schreiber {
    pub fn neu() -> Self {
        let schreiber = Self::mit(Ablage {
            stand: Stand::Wartet,
            ordner: || ORDNER.get().cloned(),
            melden,
        });
        let _ = LAUF.set(schreiber.erledigt.clone());
        schreiber
    }

    fn mit(ablage: Ablage) -> Self {
        Self {
            ablage: Some(ablage),
            faden: None,
            erledigt: Arc::default(),
            entfallen: 0,
            stockt: false,
        }
    }

    fn starten(&mut self) {
        let bereit = |a: &Ablage| !matches!(a.stand, Stand::Wartet) || (a.ordner)().is_some();
        if !self.ablage.as_ref().is_some_and(bereit) {
            return;
        }
        let Some(mut ablage) = self.ablage.take() else {
            return;
        };
        let melden = ablage.melden;
        let erledigt = self.erledigt.clone();
        let (faden, eingang): (_, Receiver<Auftrag>) = sync_channel(MAX_STAU);
        let gestartet = std::thread::Builder::new()
            .name("protokoll".into())
            .spawn(move || {
                for auftrag in eingang {
                    match auftrag {
                        Auftrag::Eintrag(eintrag) => ablage.schreiben(&eintrag),
                        Auftrag::Ende => {
                            ablage.abschliessen(!erledigt.verloren.load(Ordering::SeqCst))
                        }
                    }
                    *erledigt.zahl.lock().unwrap_or_else(|e| e.into_inner()) += 1;
                    erledigt.neu.notify_all();
                }
            });
        match gestartet {
            Ok(_) => {
                let _ = self.erledigt.faden.set(faden.clone());
                self.faden = Some(faden);
            }
            Err(_) => melden(Stoerung::Ordner),
        }
    }

    fn abgeben(&mut self, eintrag: Vec<u8>) -> bool {
        let angenommen = self
            .faden
            .as_ref()
            .is_some_and(|f| f.try_send(Auftrag::Eintrag(eintrag)).is_ok());
        self.erledigt
            .abgegeben
            .fetch_add(u64::from(angenommen), Ordering::SeqCst);
        angenommen
    }

    /// Wartet, bis alles Abgegebene geschrieben ist, höchstens `MAX_WARTEN` je Stockung.
    fn warten(&mut self) {
        let frist = if self.stockt {
            Duration::ZERO
        } else {
            MAX_WARTEN
        };
        self.stockt = !self.erledigt.abwarten(frist);
    }
}

impl Write for Schreiber {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.write_all(buf)?;
        Ok(buf.len())
    }

    /// Ein Aufruf ist ein ganzer Eintrag.
    fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        if self.faden.is_none() {
            self.starten();
        }
        if self.entfallen > 0 {
            let hinweis = format!("[{} Einträge entfallen]\n", self.entfallen);
            if self.abgeben(hinweis.into_bytes()) {
                self.entfallen = 0;
            }
        }
        if !self.abgeben(buf.to_vec()) && self.faden.is_some() {
            self.entfallen += 1;
            self.erledigt.verloren.store(true, Ordering::SeqCst);
        }
        Ok(())
    }

    fn write_fmt(&mut self, args: std::fmt::Arguments<'_>) -> io::Result<()> {
        self.write_all(args.to_string().as_bytes())
    }

    /// Das Log-Plugin ruft das nach jedem Eintrag auf.
    fn flush(&mut self) -> io::Result<()> {
        self.warten();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use log::Level;

    fn darf(target: &str, level: Level, eingestellt: LevelFilter) -> bool {
        let metadata = Metadata::builder().target(target).level(level).build();
        erlaubt(&metadata, eingestellt)
    }

    #[test]
    fn getipptes_diktat_kommt_auf_keiner_stufe_ins_protokoll() {
        for ziel in [
            "enigo",
            "enigo::platform::win_impl",
            "enigo::platform::macos_impl",
        ] {
            for level in [Level::Warn, Level::Info, Level::Debug, Level::Trace] {
                assert!(!darf(ziel, level, LevelFilter::Trace), "{ziel} {level}");
            }
            assert!(darf(ziel, Level::Error, LevelFilter::Debug));
        }
    }

    #[test]
    fn fremde_nur_ab_info_eigene_nach_einstellung() {
        for ziel in [
            "reqwest::connect",
            "sqlx::query",
            "hyper_util::client",
            "local_voice_ai_fremd",
            "",
        ] {
            assert!(!darf(ziel, Level::Debug, LevelFilter::Trace), "{ziel}");
            assert!(darf(ziel, Level::Info, LevelFilter::Debug), "{ziel}");
            assert!(!darf(ziel, Level::Info, LevelFilter::Warn), "{ziel}");
        }
        for ziel in [
            "local_voice_ai_lib::managers::transcription",
            "local_voice_ai",
            "wai_projekte",
        ] {
            assert!(darf(ziel, Level::Debug, LevelFilter::Debug), "{ziel}");
            assert!(!darf(ziel, Level::Debug, LevelFilter::Info), "{ziel}");
            assert!(darf(ziel, Level::Trace, LevelFilter::Trace), "{ziel}");
        }
    }

    #[test]
    fn konsole_zeigt_getipptes_auch_mit_rust_log_nicht() {
        let tippt_ =
            |ziel: &str, level| tippt(&Metadata::builder().target(ziel).level(level).build());
        assert!(tippt_("enigo::platform::win_impl", Level::Debug));
        assert!(tippt_("enigo", Level::Warn));
        assert!(!tippt_("enigo", Level::Error));
        assert!(!tippt_("hyper", Level::Trace));
    }

    /// lva#1356: Auch ein Debug-Bau schreibt Diktiertes nicht aus.
    #[test]
    fn debug_bau_hat_keine_eigenen_protokollzeilen_mit_diktat() {
        for (datei, quelle) in [
            ("actions.rs", include_str!("actions.rs")),
            ("segmenter.rs", include_str!("segmenter.rs")),
            (
                "transcription.rs",
                include_str!("managers/transcription.rs"),
            ),
        ] {
            let zeilen: Vec<&str> = quelle.lines().map(str::trim).collect();
            for (n, _) in zeilen
                .iter()
                .enumerate()
                .filter(|(_, z)| z.contains("(debug_assertions)"))
            {
                let danach = zeilen[n + 1..zeilen.len().min(n + 5)].join(" ");
                for makro in ["trace!", "debug!", "info!", "warn!", "error!"] {
                    assert!(!danach.contains(makro), "{datei}:{}", n + 1);
                }
            }
        }
    }

    const ZEIT: &str = "20261230120000";

    fn namen(ordner: &Path) -> Vec<String> {
        let mut n: Vec<String> = std::fs::read_dir(ordner)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        n.sort();
        n
    }

    #[test]
    fn jeder_lauf_bekommt_eine_eigene_datei_und_nichts_vorhandenes_aendert_sich() {
        let temp = tempfile::tempdir().unwrap();
        let ordner = temp.path().join("logs");
        std::fs::create_dir(&ordner).unwrap();
        let alt = [
            "handy.log",
            "handy_2026.log",
            "local-voice.log",
            "notiz.txt",
        ];
        for name in alt {
            std::fs::write(ordner.join(name), "Merkwort-Zimtstern").unwrap();
        }
        // Zwei Läufe zur selben Sekunde mit gleicher Prozessnummer, dazu ein zweiter Prozess.
        for (prozess, text) in [(7, "eins"), (7, "zwei"), (8, "drei")] {
            let (mut datei, ..) = oeffnen(&ordner, ZEIT, prozess).unwrap();
            datei.write_all(text.as_bytes()).unwrap();
        }
        for name in alt {
            assert_eq!(
                std::fs::read_to_string(ordner.join(name)).unwrap(),
                "Merkwort-Zimtstern"
            );
        }
        for (name, text) in [("7", "eins"), ("7-1", "zwei"), ("8", "drei")] {
            let datei = ordner.join(format!("local-voice-{ZEIT}-{name}.log"));
            assert_eq!(std::fs::read_to_string(datei).unwrap(), text);
        }
        assert_eq!(namen(&ordner).len(), alt.len() + 3);
    }

    #[test]
    fn nur_eigene_namen_zaehlen_zur_grenze() {
        for name in [
            "local-voice-20261230120000-7.log",
            "local-voice-20261230120000-7-1.log",
        ] {
            assert!(ist_eigene(name), "{name}");
        }
        for name in [
            "handy.log",
            "local-voice.log",
            "local-voice-notizen.log",
            "local-voice-2026-7.log",
            "local-voice-20261230120000-.log",
            "local-voice-20261230120000-7.log.bak",
            "local-voice-20261230120000-7-1-2.log",
        ] {
            assert!(!ist_eigene(name), "{name}");
        }
    }

    #[test]
    fn volle_protokolle_stoppen_neue_laeufe_ohne_etwas_zu_loeschen() {
        let temp = tempfile::tempdir().unwrap();
        let gross = temp.path().join(format!("local-voice-{ZEIT}-1.log"));
        File::create(&gross)
            .unwrap()
            .set_len(MAX_GESAMT - MINDESTENS)
            .unwrap();
        let (.., frei) = oeffnen(temp.path(), ZEIT, 2).unwrap();
        assert_eq!(frei, MINDESTENS);
        File::options()
            .write(true)
            .open(&gross)
            .unwrap()
            .set_len(MAX_GESAMT)
            .unwrap();
        assert_eq!(oeffnen(temp.path(), ZEIT, 3).unwrap_err(), Stoerung::Gesamt);
        assert_eq!(namen(temp.path()).len(), 2);
    }

    #[test]
    fn am_limit_endet_der_lauf_mit_ganzem_eintrag_und_einer_meldung() {
        static GEMELDET: Mutex<Vec<Stoerung>> = Mutex::new(Vec::new());
        let temp = tempfile::tempdir().unwrap();
        let (datei, ..) = oeffnen(temp.path(), ZEIT, 1).unwrap();
        let mut schreiber = Schreiber::mit(Ablage {
            stand: Stand::Offen {
                datei: Box::new(datei),
                rest: 10,
                siegel: None,
            },
            ordner: || None,
            melden: |s| GEMELDET.lock().unwrap().push(s),
        });
        for text in ["sechs.", "sieben.", "vier"] {
            write!(schreiber, "{text}").unwrap();
            schreiber.flush().unwrap();
        }
        let datei = temp.path().join(format!("local-voice-{ZEIT}-1.log"));
        assert_eq!(std::fs::read_to_string(datei).unwrap(), "sechs.");
        assert_eq!(*GEMELDET.lock().unwrap(), [Stoerung::Lauf]);
    }

    #[test]
    fn nur_ein_regulaeres_ende_ohne_verlust_bekommt_die_schlusszeile() {
        let faelle = [(100, false, true), (3, false, false), (100, true, false)];
        for (rest, verloren, vollstaendig) in faelle {
            let temp = tempfile::tempdir().unwrap();
            let (datei, name, _) = oeffnen(temp.path(), ZEIT, 1).unwrap();
            let pfad = temp.path().join(name);
            let mut schreiber = Schreiber::mit(Ablage {
                stand: Stand::Offen {
                    datei: Box::new(datei),
                    rest,
                    siegel: None,
                },
                ordner: || None,
                melden: |_| {},
            });
            write!(schreiber, "sechs.").unwrap();
            schreiber
                .erledigt
                .verloren
                .store(verloren, Ordering::SeqCst);
            let angekommen = schreiber.erledigt.abschliessen(Duration::from_secs(20));
            assert_eq!(angekommen, !verloren);
            // Danach kommt nichts mehr dazu, und der laufende Prozess hält seine Datei weiter fest.
            write!(schreiber, "spät").unwrap();
            assert!(schreiber.erledigt.abwarten(Duration::from_secs(20)));
            let text = std::fs::read_to_string(&pfad).unwrap();
            assert_eq!(text.ends_with(SCHLUSS), vollstaendig, "{text}");
            assert!(!text.contains("spät"));
            #[cfg(not(windows))]
            assert!(File::open(&pfad).unwrap().try_lock().is_err());
            #[cfg(windows)]
            assert!(crate::altprotokolle::allein_oeffnen(&pfad).is_err());
        }
    }

    /// Ein Datenträger, der erst weitermacht, wenn der Test es erlaubt.
    struct Stockend {
        frei: Receiver<()>,
        geschrieben: Arc<Mutex<Vec<u8>>>,
    }

    impl Write for Stockend {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let _ = self.frei.recv();
            self.geschrieben.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn stockender_datentraeger_haelt_die_app_nur_einmal_kurz_auf() {
        let (freigeben, frei) = std::sync::mpsc::channel();
        let geschrieben = Arc::new(Mutex::new(Vec::new()));
        let mut schreiber = Schreiber::mit(Ablage {
            stand: Stand::Offen {
                datei: Box::new(Stockend {
                    frei,
                    geschrieben: geschrieben.clone(),
                }),
                rest: MAX_JE_LAUF,
                siegel: None,
            },
            ordner: || None,
            melden: |_| {},
        });
        let beginn = std::time::Instant::now();
        // Mehr Einträge, als sich stauen dürfen; jeder einzeln abgewartet wäre das über acht Minuten.
        for nr in 0..MAX_STAU + 10 {
            write!(schreiber, "{nr}\n").unwrap();
            schreiber.flush().unwrap();
        }
        assert!(beginn.elapsed() < MAX_WARTEN * 20, "{:?}", beginn.elapsed());
        assert!(schreiber.stockt && schreiber.entfallen > 0);
        // Das Ende eines Laufs wartet begrenzt und weiß, dass etwas fehlt.
        assert!(!schreiber.erledigt.abwarten(Duration::from_millis(20)));
        assert!(schreiber.erledigt.verloren.load(Ordering::SeqCst));

        // Der Datenträger antwortet wieder: Alles Angenommene kommt an, die Lücke ist benannt.
        drop(freigeben);
        let bis = Duration::from_secs(20);
        assert!(schreiber.erledigt.abwarten(bis));
        write!(schreiber, "danach\n").unwrap();
        assert!(schreiber.erledigt.abwarten(bis));
        let text = String::from_utf8(geschrieben.lock().unwrap().clone()).unwrap();
        assert!(text.starts_with("0\n1\n2\n"));
        assert!(text.ends_with(" Einträge entfallen]\ndanach\n"), "{text}");
    }

    #[test]
    fn unbrauchbarer_ordner_ist_eine_stoerung_kein_abbruch() {
        let temp = tempfile::tempdir().unwrap();
        let datei = temp.path().join("logs");
        std::fs::write(&datei, "keine Mappe").unwrap();
        assert_eq!(oeffnen(&datei, ZEIT, 1).unwrap_err(), Stoerung::Ordner);
        assert_eq!(std::fs::read_to_string(&datei).unwrap(), "keine Mappe");
    }

    #[cfg(unix)]
    #[test]
    fn verweise_und_umgeleitete_ordner_werden_nie_beschrieben() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let fremd = temp.path().join("fremd");
        std::fs::create_dir(&fremd).unwrap();
        // Protokollordner selbst umgeleitet.
        let app = temp.path().join("app");
        std::fs::create_dir(&app).unwrap();
        symlink(&fremd, app.join("logs")).unwrap();
        assert_eq!(
            oeffnen(&app.join("logs"), ZEIT, 1).unwrap_err(),
            Stoerung::Ordner
        );
        // App-Ordner darüber umgeleitet.
        let app2 = temp.path().join("app2");
        symlink(&fremd, &app2).unwrap();
        assert_eq!(
            oeffnen(&app2.join("logs"), ZEIT, 1).unwrap_err(),
            Stoerung::Ordner
        );
        assert!(namen(&fremd).is_empty());
        // Vorbereiteter Verweis unter dem künftigen Dateinamen: Ziel bleibt, der Lauf nimmt den nächsten Namen.
        let logs = temp.path().join("logs");
        std::fs::create_dir(&logs).unwrap();
        let ziel = temp.path().join("ziel.txt");
        std::fs::write(&ziel, "fremd").unwrap();
        let name = |zusatz: &str| logs.join(format!("local-voice-{ZEIT}-1{zusatz}.log"));
        symlink(&ziel, name("")).unwrap();
        std::fs::hard_link(&ziel, name("-1")).unwrap();
        let (mut datei, ..) = oeffnen(&logs, ZEIT, 1).unwrap();
        datei.write_all(b"neu").unwrap();
        assert_eq!(std::fs::read_to_string(&ziel).unwrap(), "fremd");
        assert_eq!(std::fs::read_to_string(name("-2")).unwrap(), "neu");
        // Ordner im laufenden Betrieb ausgetauscht: Geschrieben wird weiter nur in die eigene Datei.
        let weg = temp.path().join("weg");
        std::fs::rename(&logs, &weg).unwrap();
        symlink(&fremd, &logs).unwrap();
        datei.write_all(b" mehr").unwrap();
        let eigene = weg.join(format!("local-voice-{ZEIT}-1-2.log"));
        assert_eq!(std::fs::read_to_string(eigene).unwrap(), "neu mehr");
        assert!(namen(&fremd).is_empty());
    }

    /// Die Ketten aus `run` (Datei und Ansicht: `erlaubt`, Konsole: `tippt`), gefüttert mit einem Merkwort auf
    /// allen Stufen.
    #[test]
    fn merkwort_der_tippbibliothek_steht_weder_in_datei_noch_ansicht_noch_konsole() {
        use tauri_plugin_log::fern;
        type Filter = fn(&Metadata) -> bool;
        let faelle: [(&str, Filter); 2] = [
            ("datei und ansicht", |m| erlaubt(m, LevelFilter::Trace)),
            ("konsole", |m| !tippt(m)),
        ];
        for (fall, filter) in faelle {
            let temp = tempfile::tempdir().unwrap();
            let (datei, _, rest) = oeffnen(temp.path(), ZEIT, 1).unwrap();
            let schreiber = Schreiber::mit(Ablage {
                stand: Stand::Offen {
                    datei: Box::new(datei),
                    rest,
                    siegel: None,
                },
                ordner: || None,
                melden: |_| {},
            });
            let (_, logger) = fern::Dispatch::new()
                .level(LevelFilter::Trace)
                .filter(filter)
                .chain(fern::Output::writer(Box::new(schreiber), "\n"))
                .into_log();
            let schreiben = |ziel: &str, level, text: &str| {
                logger.log(
                    &log::Record::builder()
                        .target(ziel)
                        .level(level)
                        .args(format_args!("{text}"))
                        .build(),
                );
            };
            for ziel in [
                "enigo",
                "enigo::platform::win_impl",
                "enigo::platform::macos_impl",
            ] {
                for level in [Level::Warn, Level::Info, Level::Debug, Level::Trace] {
                    schreiben(ziel, level, "Merkwort-Zimtstern");
                }
            }
            schreiben("local_voice_ai_lib", Level::Debug, "eigene Zeile");
            logger.flush();
            let datei = temp.path().join(format!("local-voice-{ZEIT}-1.log"));
            assert_eq!(
                std::fs::read_to_string(datei).unwrap(),
                "eigene Zeile\n",
                "{fall}"
            );
        }
    }
}
