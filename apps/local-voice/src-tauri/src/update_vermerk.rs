//! Reine Logik der Update-Vermerke (lva#941, Folge zu #939): SemVer-Vergleich und die
//! Vermerk-Zugriffe ueber einen schmalen Speicher-Trait. Bewusst ohne Tauri-Abhaengigkeit,
//! damit Startpfad und Einmaligkeit ohne Laufzeit testbar sind.
use serde_json::Value;
use std::cmp::Ordering;

pub const NACH_START_ZEIGEN: &str = "update_nach_start_zeigen";
pub const LETZTER_START: &str = "update_letzter_start";

/// Schmale Sicht auf den Einstellungsspeicher (in der App: `tauri_plugin_store::Store`).
pub trait Vermerke {
    fn lesen(&self, schluessel: &str) -> Option<Value>;
    fn setzen(&self, schluessel: &str, wert: Value);
    fn loeschen(&self, schluessel: &str) -> bool;
    fn speichern(&self) -> Result<(), String>;
}

#[derive(Debug, PartialEq, Eq)]
struct SemVer {
    kern: [u64; 3],
    vorab: Vec<String>,
}

fn kennung_ok(k: &str) -> bool {
    !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn ziffern(k: &str) -> bool {
    !k.is_empty() && k.bytes().all(|b| b.is_ascii_digit())
}

/// SemVer 2.0.0 (optional mit fuehrendem `v`); Build-Kennungen werden geprueft und verworfen,
/// weil sie die Rangfolge nicht beeinflussen.
fn parse(s: &str) -> Option<SemVer> {
    let s = s.trim();
    let s = s.strip_prefix('v').unwrap_or(s);
    let (rest, build) = match s.split_once('+') {
        Some((rest, build)) => (rest, Some(build)),
        None => (s, None),
    };
    if build.is_some_and(|b| !b.split('.').all(kennung_ok)) {
        return None;
    }
    let (kern, vorab) = match rest.split_once('-') {
        Some((kern, vorab)) => (kern, Some(vorab)),
        None => (rest, None),
    };
    let mut teile = kern.split('.');
    let mut zahl = || {
        let t = teile.next()?;
        if !ziffern(t) || (t.len() > 1 && t.starts_with('0')) {
            return None;
        }
        t.parse::<u64>().ok()
    };
    let kern_zahlen = [zahl()?, zahl()?, zahl()?];
    if teile.next().is_some() {
        return None;
    }
    let vorab = match vorab {
        None => Vec::new(),
        Some(v) => {
            let ids: Vec<&str> = v.split('.').collect();
            let gueltig = ids
                .iter()
                .all(|k| kennung_ok(k) && !(ziffern(k) && k.len() > 1 && k.starts_with('0')));
            if !gueltig {
                return None;
            }
            ids.into_iter().map(str::to_owned).collect()
        }
    };
    Some(SemVer {
        kern: kern_zahlen,
        vorab,
    })
}

fn vergleiche_kennung(a: &str, b: &str) -> Ordering {
    match (ziffern(a), ziffern(b)) {
        // Ziffernfolgen ohne fuehrende Null: erst Laenge, dann lexikografisch (kein Ueberlauf).
        (true, true) => a.len().cmp(&b.len()).then_with(|| a.cmp(b)),
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (false, false) => a.cmp(b),
    }
}

impl SemVer {
    fn rang(&self, anderer: &Self) -> Ordering {
        self.kern.cmp(&anderer.kern).then_with(|| {
            match (self.vorab.is_empty(), anderer.vorab.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self
                    .vorab
                    .iter()
                    .zip(&anderer.vorab)
                    .map(|(a, b)| vergleiche_kennung(a, b))
                    .find(|o| o.is_ne())
                    .unwrap_or_else(|| self.vorab.len().cmp(&anderer.vorab.len())),
            }
        })
    }
}

/// Rangfolge zweier SemVer-Versionen; `None`, wenn eine nicht lesbar ist.
pub fn vergleiche(a: &str, b: &str) -> Option<Ordering> {
    Some(parse(a)?.rang(&parse(b)?))
}

/// Sichtbar starten, wenn die laufende Version die per Oberflaeche bestaetigte erreicht.
/// Ein gescheitertes Update (aeltere Version laeuft) startet wie eingestellt.
pub fn nach_update_zeigen_fuer(vermerk: Option<&str>, laufend: &str) -> bool {
    vermerk
        .and_then(|v| vergleiche(laufend, v))
        .is_some_and(Ordering::is_ge)
}

/// `true`, wenn `jetzt` echt neuer ist als die zuletzt gestartete Version.
pub fn aktualisiert(vorher: Option<&str>, jetzt: &str) -> bool {
    vorher
        .and_then(|v| vergleiche(jetzt, v))
        .is_some_and(Ordering::is_gt)
}

/// Setzt (`Some`) oder loescht (`None`) den Vermerk "nach Neustart sichtbar starten".
/// Speicherfehler werden zurueckgegeben, nie verschluckt.
pub fn vermerk_setzen(speicher: &impl Vermerke, version: Option<&str>) -> Result<(), String> {
    match version {
        Some(v) => speicher.setzen(NACH_START_ZEIGEN, Value::String(v.to_owned())),
        None => {
            if !speicher.loeschen(NACH_START_ZEIGEN) {
                return Ok(());
            }
        }
    }
    speicher.speichern()
}

/// Ergebnis der Startpruefung: ob sichtbar gestartet wird, plus ein Speicherfehler beim Loeschen.
#[derive(Debug, PartialEq, Eq)]
pub struct StartVermerk {
    pub zeigen: bool,
    pub fehler: Option<String>,
}

/// Liest und loescht den Vermerk. Ein vorhandener, aber unlesbarer Vermerk (kein String)
/// wird ebenfalls entfernt und startet wie eingestellt. Ein zweiter Aufruf findet nichts mehr.
pub fn start_pruefen(speicher: &impl Vermerke, laufend: &str) -> StartVermerk {
    let Some(wert) = speicher.lesen(NACH_START_ZEIGEN) else {
        return StartVermerk {
            zeigen: false,
            fehler: None,
        };
    };
    speicher.loeschen(NACH_START_ZEIGEN);
    StartVermerk {
        zeigen: nach_update_zeigen_fuer(wert.as_str(), laufend),
        fehler: speicher.speichern().err(),
    }
}

/// Schreibt die laufende Version als "letzten Start" und meldet, auf welche Version die App
/// seit dem letzten Start aktualisiert wurde. Bei Speicherfehler `Err`.
pub fn start_version_merken(
    speicher: &impl Vermerke,
    laufend: &str,
) -> Result<Option<String>, String> {
    let vorher = speicher
        .lesen(LETZTER_START)
        .and_then(|v| v.as_str().map(str::to_owned));
    let neuer = aktualisiert(vorher.as_deref(), laufend);
    speicher.setzen(LETZTER_START, Value::String(laufend.to_owned()));
    speicher.speichern()?;
    Ok(neuer.then(|| laufend.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{cell::RefCell, collections::BTreeMap, sync::OnceLock};

    #[derive(Default)]
    struct Attrappe {
        daten: RefCell<BTreeMap<String, Value>>,
        speichern_scheitert: bool,
        gespeichert: RefCell<u32>,
    }

    impl Vermerke for Attrappe {
        fn lesen(&self, k: &str) -> Option<Value> {
            self.daten.borrow().get(k).cloned()
        }
        fn setzen(&self, k: &str, w: Value) {
            self.daten.borrow_mut().insert(k.into(), w);
        }
        fn loeschen(&self, k: &str) -> bool {
            self.daten.borrow_mut().remove(k).is_some()
        }
        fn speichern(&self) -> Result<(), String> {
            *self.gespeichert.borrow_mut() += 1;
            if self.speichern_scheitert {
                Err("platte voll".into())
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn rangfolge_nach_semver_spezifikation() {
        let reihe = [
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
            "1.0.1",
            "1.1.0",
            "2.0.0",
        ];
        for (i, a) in reihe.iter().enumerate() {
            for (j, b) in reihe.iter().enumerate() {
                assert_eq!(vergleiche(a, b), Some(i.cmp(&j)), "{a} <=> {b}");
            }
        }
        assert_eq!(vergleiche("0.9.0", "0.10.0"), Some(Ordering::Less));
        assert_eq!(vergleiche("1.0.0-9", "1.0.0-10"), Some(Ordering::Less));
        assert_eq!(
            vergleiche("1.0.0-99999999999999999999", "1.0.0-x"),
            Some(Ordering::Less)
        );
    }

    #[test]
    fn build_kennung_zaehlt_nicht_und_v_praefix_ist_erlaubt() {
        assert_eq!(vergleiche("1.2.3+abc", "1.2.3+xyz"), Some(Ordering::Equal));
        assert_eq!(vergleiche("v1.2.3", "1.2.3"), Some(Ordering::Equal));
        assert_eq!(
            vergleiche("1.2.3-rc.1+build.5", "1.2.3"),
            Some(Ordering::Less)
        );
    }

    #[test]
    fn ungueltige_versionen_ergeben_none() {
        for s in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "a.b.c",
            "01.2.3",
            "1.2.3-",
            "1.2.3-a..b",
            "1.2.3-01",
            "1.2.3+",
            "1.2.3+a_b",
            "1.2.-3",
        ] {
            assert_eq!(vergleiche(s, "1.0.0"), None, "{s:?}");
            assert_eq!(vergleiche("1.0.0", s), None, "{s:?}");
        }
    }

    #[test]
    fn aktualisiert_nur_bei_echtem_anstieg_auch_mit_vorabkennung() {
        assert!(aktualisiert(Some("1.2.3"), "1.2.4"));
        assert!(aktualisiert(Some("1.2.3-rc.1"), "1.2.3"));
        assert!(aktualisiert(Some("1.2.3-rc.1"), "1.2.3-rc.2"));
        assert!(aktualisiert(Some("1.2.3"), "1.3.0-beta.1"));
        for (vorher, jetzt) in [
            (None, "1.2.4"),
            (Some("1.2.4"), "1.2.4"),
            (Some("1.2.5"), "1.2.4"),
            (Some("ungueltig"), "1.2.4"),
            (Some("1.2.4"), "ungueltig"),
            (Some("1.2.3"), "1.2.3-rc.1"),
            (Some("1.2.3+a"), "1.2.3+b"),
        ] {
            assert!(!aktualisiert(vorher, jetzt), "{vorher:?} -> {jetzt}");
        }
    }

    #[test]
    fn nach_update_sichtbar_nur_mit_vermerk_und_erreichter_version() {
        assert!(!nach_update_zeigen_fuer(None, "0.31.0"));
        assert!(nach_update_zeigen_fuer(Some("0.31.0"), "0.31.0"));
        assert!(nach_update_zeigen_fuer(Some("0.31.0"), "0.31.1"));
        assert!(!nach_update_zeigen_fuer(Some("0.31.1"), "0.31.0"));
        assert!(!nach_update_zeigen_fuer(Some("kaputt"), "0.31.0"));
        // Vorab-/Build-Kennungen (zuvor stets false).
        assert!(nach_update_zeigen_fuer(Some("0.32.0-rc.1"), "0.32.0-rc.1"));
        assert!(nach_update_zeigen_fuer(Some("0.32.0-rc.1"), "0.32.0"));
        assert!(!nach_update_zeigen_fuer(Some("0.32.0"), "0.32.0-rc.1"));
        assert!(nach_update_zeigen_fuer(Some("0.32.0+a"), "0.32.0+b"));
    }

    #[test]
    fn setzen_speichert_und_loeschen_ohne_vermerk_schreibt_nicht() {
        let s = Attrappe::default();
        vermerk_setzen(&s, Some("1.2.3")).unwrap();
        assert_eq!(s.lesen(NACH_START_ZEIGEN), Some(json!("1.2.3")));
        assert_eq!(*s.gespeichert.borrow(), 1);
        vermerk_setzen(&s, None).unwrap();
        assert_eq!(
            (s.lesen(NACH_START_ZEIGEN), *s.gespeichert.borrow()),
            (None, 2)
        );
        vermerk_setzen(&s, None).unwrap();
        assert_eq!(*s.gespeichert.borrow(), 2);
    }

    #[test]
    fn speicherfehler_beim_setzen_werden_zurueckgegeben() {
        let s = Attrappe {
            speichern_scheitert: true,
            ..Default::default()
        };
        assert_eq!(vermerk_setzen(&s, Some("1.2.3")), Err("platte voll".into()));
        // Auch das Loeschen eines vorhandenen Vermerks darf nicht still scheitern.
        assert_eq!(vermerk_setzen(&s, None), Err("platte voll".into()));
    }

    #[test]
    fn start_zeigt_einmal_und_loescht_den_vermerk() {
        let s = Attrappe::default();
        vermerk_setzen(&s, Some("1.2.3-rc.1")).unwrap();
        let erst = start_pruefen(&s, "1.2.3");
        assert_eq!(
            erst,
            StartVermerk {
                zeigen: true,
                fehler: None
            }
        );
        assert_eq!(s.lesen(NACH_START_ZEIGEN), None);
        // Zweiter Start im selben Speicher: kein Vermerk mehr.
        assert_eq!(
            start_pruefen(&s, "1.2.3"),
            StartVermerk {
                zeigen: false,
                fehler: None
            }
        );
    }

    #[test]
    fn start_ohne_vermerk_schreibt_nichts() {
        let s = Attrappe::default();
        assert_eq!(
            start_pruefen(&s, "1.2.3"),
            StartVermerk {
                zeigen: false,
                fehler: None
            }
        );
        assert_eq!(*s.gespeichert.borrow(), 0);
    }

    #[test]
    fn gescheitertes_update_und_unlesbarer_vermerk_werden_entfernt_ohne_zeigen() {
        for wert in [json!("1.2.4"), json!("kaputt"), json!(42), json!(null)] {
            let s = Attrappe::default();
            s.setzen(NACH_START_ZEIGEN, wert.clone());
            assert!(!start_pruefen(&s, "1.2.3").zeigen, "{wert}");
            assert_eq!(s.lesen(NACH_START_ZEIGEN), None, "{wert}");
        }
    }

    #[test]
    fn start_meldet_speicherfehler_beim_loeschen_sichtbar() {
        let s = Attrappe {
            speichern_scheitert: true,
            ..Default::default()
        };
        s.setzen(NACH_START_ZEIGEN, json!("1.2.3"));
        let r = start_pruefen(&s, "1.2.3");
        assert!(r.zeigen);
        assert_eq!(r.fehler.as_deref(), Some("platte voll"));
    }

    #[test]
    fn once_lock_wertet_die_pruefung_hoechstens_einmal_aus() {
        // Spiegelt `update_gate::nach_update_zeigen`: OnceLock + start_pruefen.
        let s = Attrappe::default();
        vermerk_setzen(&s, Some("1.2.3")).unwrap();
        let einmal: OnceLock<bool> = OnceLock::new();
        let lesen = || *einmal.get_or_init(|| start_pruefen(&s, "1.2.3").zeigen);
        assert!(lesen());
        // Vermerk wird danach neu gesetzt (zweites Update im selben Prozess): Ergebnis bleibt.
        s.setzen(NACH_START_ZEIGEN, json!("9.9.9"));
        assert!(lesen());
        assert_eq!(s.lesen(NACH_START_ZEIGEN), Some(json!("9.9.9")));
    }

    #[test]
    fn letzter_start_wird_gemerkt_und_anstieg_gemeldet() {
        let s = Attrappe::default();
        assert_eq!(start_version_merken(&s, "1.2.3-rc.1"), Ok(None));
        assert_eq!(s.lesen(LETZTER_START), Some(json!("1.2.3-rc.1")));
        assert_eq!(start_version_merken(&s, "1.2.3-rc.1"), Ok(None));
        assert_eq!(start_version_merken(&s, "1.2.3"), Ok(Some("1.2.3".into())));
        assert_eq!(start_version_merken(&s, "1.2.2"), Ok(None));
        assert_eq!(s.lesen(LETZTER_START), Some(json!("1.2.2")));
    }

    #[test]
    fn letzter_start_gibt_speicherfehler_zurueck() {
        let s = Attrappe {
            speichern_scheitert: true,
            ..Default::default()
        };
        assert_eq!(start_version_merken(&s, "1.2.3"), Err("platte voll".into()));
    }
}
