//! Gemeinsamer Schutzvertrag R2a. Keine Inhalte, keine Freigaben als Vorgabe.
//! Der Aufrufer liest den Stand aus seinem Speicher erneut vor Versand und Ergebnisübernahme.
use serde::Deserialize;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Intervall {
    pub start: u64,
    pub end: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Einwilligung {
    pub start: u64,
    pub end: u64,
    pub purpose: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Zustimmung {
    pub purpose: String,
    pub target: String,
    pub fingerprint: String,
    pub data_scope: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Ziel {
    pub id: String,
    pub fingerprint: String,
    pub kind: String,
    pub rank: i64,
    pub available: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Schutz {
    pub purpose: Option<String>,
    pub classes: Vec<String>,
    pub requires_consent: bool,
    pub pieces: Vec<Intervall>,
    pub intervals: Vec<Einwilligung>,
    pub revoked: Option<bool>,
    pub deleted: Option<bool>,
    pub epoch: Option<u64>,
    pub current_epoch: Option<u64>,
    pub online: Option<bool>,
    pub external_allowed: Option<bool>,
    pub consent: Option<Zustimmung>,
    pub data_scope: Option<String>,
}

/// Dieselben Drahtnamen wie `sync/ablage`: „intern“ heißt im Speicher `internal`.
pub fn hoechste_klasse(klassen: &[String]) -> Option<u8> {
    if klassen.is_empty() {
        return None;
    }
    klassen.iter().try_fold(0, |max, k| {
        let n = match k.as_str() {
            "public" => 0,
            "internal" => 1,
            "confidential" => 2,
            "personal" => 3,
            _ => return None,
        };
        Some(max.max(n))
    })
}

/// Für alle Sammlungen und Aufträge. Keine Ausnahmefreigabe in Etappe 0.
pub fn abgleich(klassen: &[String]) -> &'static str {
    match hoechste_klasse(klassen) {
        Some(0 | 1) => "sync",
        Some(_) => "local",
        None => "hold",
    }
}

fn intervalle_gueltig(s: &Schutz, zweck: &str) -> bool {
    if !s.requires_consent {
        return true;
    }
    if s.pieces.is_empty() {
        return false;
    }
    let mut intervalle: Vec<_> = s
        .intervals
        .iter()
        .filter(|i| i.purpose == zweck && i.start < i.end)
        .collect();
    intervalle.sort_by_key(|i| i.start);
    s.pieces.iter().all(|p| {
        if p.start >= p.end {
            return false;
        }
        let mut bis = p.start;
        for i in &intervalle {
            if i.start > bis {
                break;
            }
            bis = bis.max(i.end);
            if bis >= p.end {
                return true;
            }
        }
        false
    })
}

/// Stabiler Grund statt Fehlertext mit Inhalt. Lokal ersetzt nur die externe Zustimmung,
/// niemals Einwilligungsintervalle, Löschung oder die gültige Schreiber-Epoche.
pub fn entscheiden(s: &Schutz, z: &Ziel) -> &'static str {
    let Some(zweck) = s.purpose.as_deref().filter(|p| !p.trim().is_empty()) else {
        return "purpose";
    };
    if s.deleted != Some(false) {
        return if s.deleted == Some(true) {
            "deleted"
        } else {
            "unknown_state"
        };
    }
    if s.epoch.is_none() || s.current_epoch.is_none() {
        return "unknown_state";
    }
    if s.epoch != s.current_epoch {
        return "stale_epoch";
    }
    let Some(klasse) = hoechste_klasse(&s.classes) else {
        return "unknown_class";
    };
    if !intervalle_gueltig(s, zweck) {
        return "consent_interval";
    }
    if !z.available || z.id.is_empty() || z.fingerprint.is_empty() {
        return "unavailable";
    }
    if z.kind == "local" {
        return "allowed";
    }
    if !matches!(z.kind.as_str(), "cloud" | "relay") {
        return "unknown_target";
    }
    match s.revoked {
        Some(false) => (),
        Some(true) => return "revoked",
        None => return "unknown_state",
    }
    if klasse > 1 {
        return "data_class";
    }
    if s.external_allowed != Some(true) {
        return "policy";
    }
    if s.online != Some(true) {
        return "offline";
    }
    match &s.consent {
        Some(c)
            if c.purpose == zweck
                && c.target == z.id
                && c.fingerprint == z.fingerprint
                && s.data_scope
                    .as_deref()
                    .is_some_and(|d| !d.is_empty() && d == c.data_scope) =>
        {
            "allowed"
        }
        _ => "consent_scope",
    }
}

/// Erst alle Schranken, dann Ranking. Ziele stammen ausschließlich aus der Konfiguration.
pub fn waehlen<'a>(s: &Schutz, ziele: &'a [Ziel]) -> Option<&'a Ziel> {
    ziele
        .iter()
        .filter(|z| entscheiden(s, z) == "allowed")
        .max_by(|a, b| a.rank.cmp(&b.rank).then_with(|| b.id.cmp(&a.id)))
}
