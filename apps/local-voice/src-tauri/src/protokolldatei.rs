//! Was im Protokoll steht und wohin es geschrieben wird.
//!
//! Fremdbibliotheken protokollieren auf den Stufen Debug und Trace auch Inhalte: `enigo`
//! schreibt dort jeden getippten Text aus, also das Diktat. Ihre Stufe ist deshalb fest
//! gedeckelt, unabhängig von der Einstellung des Nutzers.
//!
//! Jeder Programmlauf legt eine eigene, neue Datei `local-voice-<Zeit>-<Prozess>.log` an. Zwei Läufe
//! teilen sich nie eine Datei, also braucht es weder Sperre noch Rotation, und ein vorhandener
//! Verweis oder Hardlink wird nie beschrieben. Dieses Modul löscht, leert und benennt nichts um;
//! abgeschlossene Läufe räumt `protokolle_aufraeumen` auf, alte Protokolle (`handy.log`) sichert `altprotokolle`.
use log::{LevelFilter, Metadata};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const PRAEFIX: &str = "local-voice-";
const ENDUNG: &str = ".log";
/// So viel schreibt ein Lauf höchstens.
pub(crate) const MAX_JE_LAUF: u64 = 5_000_000;
/// So viel dürfen alle eigenen Protokolle zusammen belegen, danach schreibt kein neuer Lauf mehr.
const MAX_GESAMT: u64 = 50_000_000;
/// Mit weniger Platz lohnt kein neuer Lauf.
const MINDESTENS: u64 = 100_000;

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
    /// Frühere Protokolle blieben liegen, weil sie sich nicht sicher zuordnen oder entfernen ließen.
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
static MELDER: OnceLock<Melder> = OnceLock::new();
static STOERUNG: Mutex<Option<Stoerung>> = Mutex::new(None);

/// Muss vor dem ersten Eintrag laufen. `melder` darf nicht selbst protokollieren.
pub fn einrichten(ordner: Option<PathBuf>, melder: impl Fn(Stoerung) + Send + Sync + 'static) {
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

pub(crate) fn melden(stoerung: Stoerung) {
    {
        let mut bisher = STOERUNG.lock().unwrap_or_else(|e| e.into_inner());
        // Dass nichts mehr protokolliert wird, wiegt schwerer als liegen gebliebene Dateien.
        if stoerung == Stoerung::Aufraeumen && bisher.is_some() {
            return;
        }
        *bisher = Some(stoerung);
    }
    if let Some(melder) = MELDER.get() {
        melder(stoerung);
    }
}

pub(crate) fn ist_verweis(pfad: &Path) -> io::Result<bool> {
    // Unter Windows gelten auch Junctions als Verweis, Cloud-Platzhalter (OneDrive) nicht.
    Ok(std::fs::symlink_metadata(pfad)?.file_type().is_symlink())
}

/// Legt den Protokollordner an und lehnt ihn ab, wenn er oder der App-Ordner darüber umgeleitet ist. Weiter oben sind
/// Verweise üblich (`/var` auf dem Mac, umgeleitete Profile) und Sache des Systems.
pub(crate) fn ordner_pruefen(ordner: &Path) -> io::Result<()> {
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
pub(crate) fn ist_eigene(name: &str) -> bool {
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

/// Erste Zeile jeder Datei. Sie nennt den Namen: So erkennt das Aufräumen eigene Dateien, auch gegen Kopien unter
/// anderem Namen.
pub(crate) fn kopf(name: &str) -> String {
    format!("Local Voice AI, Protokoll {name}\n")
}

fn belegt(ordner: &Path) -> io::Result<u64> {
    let mut summe = 0;
    for eintrag in std::fs::read_dir(ordner)? {
        let eintrag = eintrag?;
        if ist_eigene(&eintrag.file_name().to_string_lossy()) {
            summe += eintrag.metadata()?.len();
        }
    }
    Ok(summe)
}

/// Neue Datei und wie viel dieser Lauf hineinschreiben darf.
pub(crate) fn oeffnen(ordner: &Path, zeit: &str, prozess: u32) -> Result<(File, u64), Stoerung> {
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
            .append(true)
            .create_new(true)
            .open(ordner.join(&name))
        {
            // Wurde der Ordner zwischen Prüfung und Anlegen ausgetauscht, bleibt nur eine leere Datei zurück.
            Ok(mut datei) => {
                ordner_pruefen(ordner).map_err(|_| Stoerung::Ordner)?;
                // Daran erkennt das Aufräumen einen laufenden Schreiber. Unter Windows genügt die offene Datei, eine
                // Sperre hielte dort auch Leser ab.
                if cfg!(not(windows)) {
                    let _ = datei.try_lock();
                }
                let kopf = kopf(&name);
                datei
                    .write_all(kopf.as_bytes())
                    .map_err(|_| Stoerung::Ordner)?;
                return Ok((datei, frei.min(MAX_JE_LAUF) - kopf.len() as u64));
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(_) => break,
        }
    }
    Err(Stoerung::Ordner)
}

enum Stand {
    Wartet,
    Offen { datei: File, rest: u64 },
    Aus,
}

/// Ziel des Log-Plugins. Meldet nie einen Fehler zurück: Ohne Protokoll läuft die App weiter und warnt.
pub struct Schreiber {
    stand: Stand,
    ordner: fn() -> Option<PathBuf>,
    melden: fn(Stoerung),
}

impl Schreiber {
    pub fn neu() -> Self {
        Self {
            stand: Stand::Wartet,
            ordner: || ORDNER.get().cloned(),
            melden,
        }
    }

    fn aus(&mut self, grund: Stoerung) {
        self.stand = Stand::Aus;
        (self.melden)(grund);
    }
}

impl Write for Schreiber {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.write_all(buf)?;
        Ok(buf.len())
    }

    /// Ein Aufruf ist ein ganzer Eintrag, er wird ganz oder gar nicht geschrieben.
    fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        if matches!(self.stand, Stand::Wartet) {
            let Some(ordner) = (self.ordner)() else {
                return Ok(());
            };
            let zeit = chrono::Local::now().format("%Y%m%d%H%M%S").to_string();
            match oeffnen(&ordner, &zeit, std::process::id()) {
                Ok((datei, rest)) => self.stand = Stand::Offen { datei, rest },
                Err(grund) => self.aus(grund),
            }
        }
        if let Stand::Offen { datei, rest } = &mut self.stand {
            let laenge = buf.len() as u64;
            if laenge > *rest {
                self.aus(Stoerung::Lauf);
            } else if datei.write_all(buf).is_err() {
                self.aus(Stoerung::Ordner);
            } else {
                *rest -= laenge;
            }
        }
        Ok(())
    }

    fn write_fmt(&mut self, args: std::fmt::Arguments<'_>) -> io::Result<()> {
        self.write_all(args.to_string().as_bytes())
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Stand::Offen { datei, .. } = &mut self.stand {
            let _ = datei.flush();
        }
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

    /// Der Inhalt ohne die Kopfzeile, die den eigenen Dateinamen nennen muss.
    fn nach_kopf(datei: &Path) -> String {
        let text = std::fs::read_to_string(datei).unwrap();
        let kopf = kopf(datei.file_name().unwrap().to_str().unwrap());
        text.strip_prefix(&kopf).unwrap().to_string()
    }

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
            let (mut datei, _) = oeffnen(&ordner, ZEIT, prozess).unwrap();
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
            assert_eq!(nach_kopf(&datei), text);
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
        let (_, frei) = oeffnen(temp.path(), ZEIT, 2).unwrap();
        assert!(frei < MINDESTENS && frei > MINDESTENS - 100);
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
        let (datei, _) = oeffnen(temp.path(), ZEIT, 1).unwrap();
        let mut schreiber = Schreiber {
            stand: Stand::Offen { datei, rest: 10 },
            ordner: || None,
            melden: |s| GEMELDET.lock().unwrap().push(s),
        };
        for text in ["sechs.", "sieben.", "vier"] {
            write!(schreiber, "{text}").unwrap();
        }
        let datei = temp.path().join(format!("local-voice-{ZEIT}-1.log"));
        assert_eq!(nach_kopf(&datei), "sechs.");
        assert_eq!(*GEMELDET.lock().unwrap(), [Stoerung::Lauf]);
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
        let (mut datei, _) = oeffnen(&logs, ZEIT, 1).unwrap();
        datei.write_all(b"neu").unwrap();
        assert_eq!(std::fs::read_to_string(&ziel).unwrap(), "fremd");
        assert_eq!(nach_kopf(&name("-2")), "neu");
        // Ordner im laufenden Betrieb ausgetauscht: Geschrieben wird weiter nur in die eigene Datei.
        let weg = temp.path().join("weg");
        std::fs::rename(&logs, &weg).unwrap();
        symlink(&fremd, &logs).unwrap();
        datei.write_all(b" mehr").unwrap();
        let eigene = weg.join(format!("local-voice-{ZEIT}-1-2.log"));
        assert_eq!(nach_kopf(&eigene), "neu mehr");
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
            let (datei, rest) = oeffnen(temp.path(), ZEIT, 1).unwrap();
            let schreiber = Schreiber {
                stand: Stand::Offen { datei, rest },
                ordner: || None,
                melden: |_| {},
            };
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
            assert_eq!(nach_kopf(&datei), "eigene Zeile\n", "{fall}");
        }
    }
}
