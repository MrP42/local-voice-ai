//! Was in `handy.log` steht und wie lange es bleibt.
//!
//! Fremdbibliotheken protokollieren auf den Stufen Debug und Trace auch Inhalte: `enigo`
//! schreibt dort jeden getippten Text aus, also das Diktat. Ihre Stufe ist deshalb fest
//! gedeckelt, unabhängig von der Einstellung des Nutzers.
use log::{LevelFilter, Metadata};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use tauri::{plugin::TauriPlugin, Wry};
use tauri_plugin_log::fern;

/// Größe einer Datei. Mit den Archiven belegt das Protokoll höchstens rund 10 MB.
const MAX_BYTES: u64 = 2_000_000;
/// Ältere Dateien (`handy.log.1` ist die jüngste) neben der laufenden.
const ARCHIVE: usize = 4;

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

/// Erste Zeile jeder Datei dieser Fassung. Fehlt sie, stammt `handy.log` von einer früheren Version und kann
/// getippte Diktate enthalten: Der Inhalt wird vor der ersten Zeile entfernt. Der Vermerk steht in der Datei selbst,
/// damit weder ein zweiter Start noch eine zweite Instanz das neue Protokoll löscht.
const KOPF: &[u8] = b"# Local Voice Protokoll 2 (ohne getippten Text)\n";
/// Längere Einträge werden gekürzt, damit die Obergrenze gilt.
const MAX_EINTRAG: usize = 64 * 1024;
/// Nach einem Fehler so lange ohne Datei weiter, dann ein neuer Versuch.
const PAUSE: Duration = Duration::from_secs(60);

static ORDNER: OnceLock<PathBuf> = OnceLock::new();

/// Merkt sich den Protokollordner, bevor das Log-Plugin die erste Zeile schreibt.
pub fn ordner_plugin() -> TauriPlugin<Wry> {
    tauri::plugin::Builder::new("protokoll-ordner")
        .setup(|app, _| {
            if let Ok(ordner) = crate::portable::app_log_dir(app) {
                let _ = ORDNER.set(ordner);
            }
            Ok(())
        })
        .build()
}

/// Ausgabe in `handy.log` für das Log-Plugin. Statt dessen eigener Datei: Die ließe den Start der App scheitern, wenn
/// Windows die Datei sperrt, und löscht beim Archivieren jede Datei namens `handy_*.log`.
pub fn ausgabe() -> fern::Dispatch {
    fern::Dispatch::new().chain(fern::Output::writer(
        Box::new(Protokoll::neu(|| ORDNER.get().cloned())),
        "\n",
    ))
}

type Ordner = Box<dyn Fn() -> Option<PathBuf> + Send>;

/// Schreibt `handy.log` und archiviert nach `handy.log.1` bis `handy.log.4`. Meldet nie einen Fehler: Ohne Datei
/// fallen Zeilen weg, die App läuft weiter.
struct Protokoll {
    ordner: Ordner,
    datei: Option<File>,
    groesse: u64,
    puffer: Vec<u8>,
    gesperrt_bis: Option<Instant>,
}

impl Protokoll {
    fn neu(ordner: impl Fn() -> Option<PathBuf> + Send + 'static) -> Self {
        Self {
            ordner: Box::new(ordner),
            datei: None,
            groesse: 0,
            puffer: Vec::new(),
            gesperrt_bis: None,
        }
    }

    fn schreibe(&mut self, zeile: &[u8]) -> io::Result<()> {
        let ordner = (self.ordner)().ok_or(io::ErrorKind::NotFound)?;
        let laenge = zeile.len() as u64;
        if self.datei.is_none() || self.groesse + laenge > MAX_BYTES {
            // Vor dem Umbenennen schließen: Windows verweigert es sonst je nach Freigabe.
            self.datei = None;
            let datei = oeffnen(&ordner, laenge)?;
            self.groesse = datei.metadata()?.len();
            self.datei = Some(datei);
        }
        if let Some(datei) = self.datei.as_mut() {
            datei.write_all(zeile)?;
            self.groesse += laenge;
        }
        Ok(())
    }
}

impl Write for Protokoll {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.puffer.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut zeile = std::mem::take(&mut self.puffer);
        if zeile.is_empty() || self.gesperrt_bis.is_some_and(|bis| Instant::now() < bis) {
            return Ok(());
        }
        if zeile.len() > MAX_EINTRAG {
            zeile.truncate(MAX_EINTRAG);
            zeile.extend_from_slice(" … gekürzt\n".as_bytes());
        }
        self.gesperrt_bis = None;
        if self.schreibe(&zeile).is_err() {
            self.datei = None;
            self.gesperrt_bis = Some(Instant::now() + PAUSE);
        }
        Ok(())
    }
}

/// Öffnet `handy.log` zum Anhängen von `laenge` Bytes. Alles, was dabei löscht oder umbenennt, geschieht unter einer
/// Sperre, damit zwei Instanzen sich nicht in die Quere kommen.
fn oeffnen(ordner: &Path, laenge: u64) -> io::Result<File> {
    std::fs::create_dir_all(ordner)?;
    // Zeigt der Ordner selbst woandershin, gehören die Dateien dort womöglich jemand anderem.
    if !std::fs::symlink_metadata(ordner)?.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    let _sperre = sperren(&ordner.join("handy.lock"))?;
    let pfad = ordner.join("handy.log");
    let mut groesse = groesse(&pfad)?;
    if groesse.is_some() && !ist_eigene(&pfad)? {
        // Leeren statt löschen: gelingt auch, wenn ein anderes Programm die Datei offen hält.
        OpenOptions::new().write(true).open(&pfad)?.set_len(0)?;
        groesse = Some(0);
    }
    if groesse.is_some_and(|g| g + laenge > MAX_BYTES) {
        archivieren(ordner, &pfad)?;
        groesse = None;
    }
    let mut datei = OpenOptions::new().create(true).append(true).open(&pfad)?;
    if groesse.unwrap_or(0) == 0 {
        datei.write_all(KOPF)?;
    }
    Ok(datei)
}

/// Größe einer gewöhnlichen Datei, `None`, wenn es sie nicht gibt; ein Verweis oder Ordner ist ein Fehler.
fn groesse(pfad: &Path) -> io::Result<Option<u64>> {
    match std::fs::symlink_metadata(pfad) {
        Ok(m) if m.is_file() => Ok(Some(m.len())),
        Ok(_) => Err(io::ErrorKind::InvalidInput.into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn ist_eigene(pfad: &Path) -> io::Result<bool> {
    let mut anfang = Vec::new();
    File::open(pfad)?
        .take(KOPF.len() as u64)
        .read_to_end(&mut anfang)?;
    Ok(anfang == KOPF)
}

/// Rückt die Archive eins weiter; das älteste fällt weg. Eine fremde Datei unter einem der Namen bleibt unberührt.
fn archivieren(ordner: &Path, pfad: &Path) -> io::Result<()> {
    let archive: Vec<PathBuf> = (1..=ARCHIVE)
        .map(|n| ordner.join(format!("handy.log.{n}")))
        .collect();
    for a in &archive {
        if groesse(a)?.is_some() && !ist_eigene(a)? {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
    }
    for n in (1..ARCHIVE).rev() {
        if archive[n - 1].exists() {
            std::fs::rename(&archive[n - 1], &archive[n])?;
        }
    }
    std::fs::rename(pfad, &archive[0])
}

/// Sperre zwischen Instanzen, frei mit dem Schließen der Datei. Wartet höchstens eine halbe Sekunde.
fn sperren(pfad: &Path) -> io::Result<File> {
    groesse(pfad)?;
    let datei = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(pfad)?;
    for _ in 0..20 {
        if datei.try_lock().is_ok() {
            return Ok(datei);
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    Err(io::ErrorKind::WouldBlock.into())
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

    fn protokoll(ordner: &Path) -> Protokoll {
        let ordner = ordner.to_path_buf();
        Protokoll::neu(move || Some(ordner.clone()))
    }

    fn zeile(p: &mut Protokoll, text: &str) {
        p.write_all(text.as_bytes()).unwrap();
        p.write_all(b"\n").unwrap();
        p.flush().unwrap();
    }

    fn lies(ordner: &Path, name: &str) -> String {
        std::fs::read_to_string(ordner.join(name)).unwrap()
    }

    /// Der ganze Weg bis in die Datei: Filter, Ausgabe, Inhalt.
    #[test]
    fn merkwort_aus_enigo_steht_nicht_in_der_datei() {
        let temp = tempfile::tempdir().unwrap();
        let ordner = temp.path().join("logs");
        let (_, logger) = fern::Dispatch::new()
            .level(LevelFilter::Trace)
            .filter(|m| erlaubt(m, LevelFilter::Trace))
            .chain(fern::Output::writer(Box::new(protokoll(&ordner)), "\n"))
            .into_log();
        for level in [Level::Warn, Level::Info, Level::Debug, Level::Trace] {
            for ziel in ["enigo::platform::win_impl", "local_voice_ai_lib::input"] {
                logger.log(
                    &log::Record::builder()
                        .target(ziel)
                        .level(level)
                        .args(format_args!("{ziel} {level}"))
                        .build(),
                );
            }
        }
        let inhalt = lies(&ordner, "handy.log");
        assert!(!inhalt.contains("enigo"), "{inhalt}");
        assert_eq!(inhalt.matches("local_voice_ai_lib::input").count(), 4);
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

    #[test]
    fn altes_protokoll_wird_einmal_geleert_auch_bei_zwei_instanzen() {
        let temp = tempfile::tempdir().unwrap();
        let ordner = temp.path();
        std::fs::write(ordner.join("handy.log"), "Merkwort-Zimtstern\n").unwrap();
        let (mut a, mut b) = (protokoll(ordner), protokoll(ordner));
        zeile(&mut a, "erste");
        zeile(&mut b, "zweite");
        // Neustart: Das neue Protokoll bleibt.
        zeile(&mut protokoll(ordner), "dritte");
        let kopf = std::str::from_utf8(KOPF).unwrap();
        assert_eq!(
            lies(ordner, "handy.log"),
            format!("{kopf}erste\nzweite\ndritte\n")
        );
        assert!(!ordner.join("handy.log.1").exists());
    }

    #[test]
    fn viele_starts_zugleich_verlieren_keine_zeile() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("handy.log"), "Merkwort-Zimtstern\n").unwrap();
        std::thread::scope(|s| {
            for n in 0..8 {
                let ordner = temp.path();
                s.spawn(move || zeile(&mut protokoll(ordner), &format!("start {n}")));
            }
        });
        let inhalt = lies(temp.path(), "handy.log");
        assert!(!inhalt.contains("Zimtstern"));
        assert_eq!(inhalt.matches("start ").count(), 8, "{inhalt}");
    }

    #[test]
    fn laesst_sich_altes_nicht_entfernen_wird_nichts_angehaengt_und_nichts_archiviert() {
        let temp = tempfile::tempdir().unwrap();
        let ordner = temp.path();
        let datei = ordner.join("handy.log");
        std::fs::write(&datei, "Merkwort-Zimtstern\n").unwrap();
        // Eine andere Instanz hält die Sperre: Bereinigen ist nicht möglich.
        let sperre = sperren(&ordner.join("handy.lock")).unwrap();
        let mut p = protokoll(ordner);
        zeile(&mut p, "neu");
        assert_eq!(lies(ordner, "handy.log"), "Merkwort-Zimtstern\n");
        assert!(!ordner.join("handy.log.1").exists());
        // Nach der Pause klappt es, ohne Neustart.
        drop(sperre);
        p.gesperrt_bis = None;
        zeile(&mut p, "später");
        let inhalt = lies(ordner, "handy.log");
        assert!(inhalt.ends_with("später\n") && !inhalt.contains("Zimtstern"));
    }

    #[test]
    fn unbrauchbarer_ordner_haelt_nichts_auf() {
        let temp = tempfile::tempdir().unwrap();
        let ordner = temp.path().join("logs");
        std::fs::write(&ordner, "Datei statt Ordner").unwrap();
        zeile(&mut protokoll(&ordner), "neu");
        assert_eq!(
            std::fs::read_to_string(&ordner).unwrap(),
            "Datei statt Ordner"
        );
        zeile(&mut Protokoll::neu(|| None), "ohne Ordner");
    }

    #[test]
    fn archiv_bleibt_begrenzt_und_fremde_dateien_bleiben() {
        let temp = tempfile::tempdir().unwrap();
        let ordner = temp.path();
        for fremd in ["handy_notizen.log", "handy_2026-01-01_00-00-00.log"] {
            std::fs::write(ordner.join(fremd), "fremd").unwrap();
        }
        let mut p = protokoll(ordner);
        // Auch ein übergroßer Eintrag sprengt die Grenze nicht.
        for n in 0..250 {
            zeile(&mut p, &format!("{n} {}", "x".repeat(MAX_EINTRAG * 2)));
        }
        let mut summe = 0;
        for eintrag in std::fs::read_dir(ordner).unwrap() {
            let eintrag = eintrag.unwrap();
            if eintrag
                .file_name()
                .to_string_lossy()
                .starts_with("handy.log")
            {
                let laenge = eintrag.metadata().unwrap().len();
                assert!(laenge <= MAX_BYTES, "{laenge}");
                summe += laenge;
            }
        }
        assert!(summe > 4 * 1_800_000 && summe <= 5 * MAX_BYTES, "{summe}");
        assert!(ordner.join("handy.log.4").exists() && !ordner.join("handy.log.5").exists());
        assert!(lies(ordner, "handy.log").contains("\n249 "));
        assert_eq!(lies(ordner, "handy_notizen.log"), "fremd");
        assert_eq!(lies(ordner, "handy_2026-01-01_00-00-00.log"), "fremd");
    }

    #[test]
    fn fremde_datei_unter_archivnamen_wird_nicht_ueberschrieben() {
        let temp = tempfile::tempdir().unwrap();
        let ordner = temp.path();
        std::fs::write(ordner.join("handy.log.2"), "fremd").unwrap();
        let mut p = protokoll(ordner);
        for _ in 0..40 {
            zeile(&mut p, &"x".repeat(MAX_EINTRAG));
        }
        assert_eq!(lies(ordner, "handy.log.2"), "fremd");
        assert!(groesse(&ordner.join("handy.log")).unwrap().unwrap() <= MAX_BYTES);
    }

    #[cfg(unix)]
    #[test]
    fn verweisen_wird_nicht_gefolgt() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let ziel = temp.path().join("ziel");
        std::fs::create_dir(&ziel).unwrap();
        std::fs::write(ziel.join("handy.log"), "fremd").unwrap();
        // Der Ordner ist ein Verweis.
        let verweis = temp.path().join("logs");
        symlink(&ziel, &verweis).unwrap();
        zeile(&mut protokoll(&verweis), "neu");
        // Die Datei ist ein Verweis.
        let echt = temp.path().join("echt");
        std::fs::create_dir(&echt).unwrap();
        symlink(ziel.join("handy.log"), echt.join("handy.log")).unwrap();
        zeile(&mut protokoll(&echt), "neu");
        assert_eq!(lies(&ziel, "handy.log"), "fremd");
        assert!(!ziel.join("handy.lock").exists());
    }
}
