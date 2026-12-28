//! Ziel des Versandtors aus der Konfiguration (lva#365 P4c-1, Entscheidung E3).
//!
//! Die reine Regel steht hier ohne Tauri-Zustand, damit sie testbar ist; `AppZiel` (zustand.rs) liest
//! die Einstellungen und startet bei einem lokalen Ziel den Server.
//!
//! - Das Ziel kommt nie aus der Oberfläche. Eine `modell`-Kennung wählt nur unter den konfigurierten,
//!   aktivierten Modellen (`llm_models`), sonst `projekt.kein_modell`.
//! - `lokal` gilt nur für den eingebauten Server (`managers::llm::is_local`). Ein Endpunkt auf
//!   `localhost` (Ollama, Proxy, Relay) zählt nicht, weil er weiter ins Netz leiten kann (wie
//!   `voice_call::receiver_is_local`, Codex M5). `compliance::is_local` und `usage::provider_is_local`
//!   zählen Loopback mit und gelten hier ausdrücklich nicht.
//! - Cloud nimmt höchstens `Internal`. `Confidential` nur, wenn das Regelwerk unter dem Profil EU mit
//!   bekannten Anbieterangaben `Allowed` meldet; dann greifen die Ausnahmen je Ablage-Ordner.
//!   `Personal` und höher gibt es nur lokal.
//! - Meldet das Regelwerk `Blocked`, gibt es kein Ziel (`projekt.ziel_compliance`).
//! - Das Fenster ist das Kleinste aus `max_input_tokens`, `context_limit` und (lokal) dem Kontext des
//!   Servers. Kennt ein lokales Ziel nichts davon, gilt [`FENSTER_LOKAL_VORGABE`] (4 096 Token, der
//!   übliche Mindestkontext). Ein Ziel, das nicht streng lokal ist, braucht ein bekanntes Fenster:
//!   sonst `projekt.ziel_fenster` (`ZielUnklar`), weil jede Vorgabe zu groß sein und ein Cloud-Modell
//!   den Prompt dann abschneiden könnte.

use super::dokument::FUNKTION_DOKUMENT;
use super::raum_modell::{Gespeichert, Wahl};
use super::recherche::FUNKTION_RECHERCHE;
use super::tor::{
    klasse_zulaessig, Abbruch, Ziel, AUSGABE_VORGABE, CODE_KLASSE, CODE_MODELL_FEHLT,
    CODE_MODELL_UNLESBAR, FENSTER_LOKAL_VORGABE,
};
use crate::ablage::ki::ZielAnbieter;
use crate::ablage::zusammenfuehren::Klasse as AblageKlasse;
use crate::managers::compliance::{self, ComplianceProfile, Verdict};
use crate::managers::meetings::llm_call::resolve_provider;
use crate::settings::{AppSettings, FunctionModel, FN_VOICE_SPEAKER};
use serde::Serialize;
use specta::Type;
use wai_projekte::Klasse;

pub const CODE_KEIN_MODELL: &str = "projekt.kein_modell";
pub const CODE_COMPLIANCE: &str = "projekt.ziel_compliance";
pub const CODE_ZIEL_LOKAL: &str = "projekt.ziel_lokal";
/// Kein bekanntes Fenster bei einem Ziel, das nicht streng lokal ist.
pub const CODE_FENSTER: &str = "projekt.ziel_fenster";

/// Höchste Datenklasse, die ein Ziel annimmt: lokal alles, Cloud `Confidential` nur unter dem Profil EU mit
/// bekannten, aktuellen Anbieterangaben (`Allowed` mit `eu_ok`, dann mit Ausnahme je Ordner), sonst höchstens
/// `Internal`. Dieselbe Regel nutzt die Anbieterliste der Ablage (`ablage::anbieter`), damit Dialog und
/// Versandtor nie auseinanderlaufen.
pub fn datenklasse_max(
    profil: ComplianceProfile,
    lokal: bool,
    bewertung: &compliance::Assessment,
) -> AblageKlasse {
    if lokal {
        AblageKlasse::Personal
    } else if profil == ComplianceProfile::Eu
        && bewertung.cloud
        && bewertung.verdict == Verdict::Allowed
        && bewertung.reasons.iter().any(|r| r == "eu_ok")
    {
        AblageKlasse::Confidential
    } else {
        AblageKlasse::Internal
    }
}

/// Die Einstellungen mit der Modellwahl eines Raums als Modell der Funktion (lva#1242 X3). `None`, wenn
/// es das Modell auf diesem Gerät nicht (mehr) gibt oder seine Verbindung nicht nutzbar ist: Dann
/// wird nichts gesendet, und die Oberfläche sagt es. Geprüft wird die Nutzbarkeit, weil ein nur
/// ausgewähltes Modell ohne installierte CLI sonst still durch ein anderes ersetzt würde.
pub fn raum_einstellungen(
    einstellungen: &AppSettings,
    funktion: &str,
    wahl: &Wahl,
) -> Option<AppSettings> {
    if !einstellungen.llm_model_usable(&wahl.modell) {
        return None;
    }
    // Ohne eigene Denktiefe bleibt die der Funktion, wenn sie dasselbe Modell meint.
    let effort = wahl.effort.clone().or_else(|| {
        einstellungen
            .function_models
            .get(funktion)
            .filter(|f| f.model_id == wahl.modell)
            .and_then(|f| f.effort.clone())
    });
    let mut s = einstellungen.clone();
    s.function_models.insert(
        funktion.to_string(),
        FunctionModel {
            model_id: wahl.modell.clone(),
            effort,
        },
    );
    Some(s)
}

/// Die Einstellungen, mit denen die Funktion sendet, auf Wunsch mit einem ausdrücklich genannten
/// Modell (`None`, wenn es nicht wählbar ist).
fn mit_modell(
    einstellungen: &AppSettings,
    funktion: &str,
    modell: Option<&str>,
) -> Option<AppSettings> {
    let mut s = einstellungen.for_function(funktion);
    if let Some(id) = modell {
        if !s.llm_model_selectable(id) {
            return None;
        }
        s.llm_active_model_id = Some(id.to_string());
        s.sync_legacy_from_llm();
    }
    Some(s)
}

/// Läuft das Modell, an das die Funktion senden würde, auf diesem Gerät?
fn ist_lokal(einstellungen: &AppSettings, funktion: &str, modell: Option<&str>) -> bool {
    mit_modell(einstellungen, funktion, modell)
        .and_then(|s| resolve_provider(&s).ok())
        .is_some_and(|(p, _, _)| crate::managers::llm::is_local(&p))
}

/// Bestimmt das Ziel aus den Einstellungen. `heute` als `YYYY-MM-DD` (Alter der Anbieterangaben).
/// `server_kontext`: Kontext des lokalen Servers in Token, falls bekannt; er begrenzt nur das Fenster
/// eines lokalen Ziels. `pinned_local` setzt der Aufrufer nach dem Start des Servers.
pub fn aus_einstellungen(
    einstellungen: &AppSettings,
    funktion: &str,
    modell: Option<&str>,
    heute: &str,
    server_kontext: Option<u32>,
) -> Result<Ziel, Abbruch> {
    let kein_modell = Abbruch::ZielUnklar {
        code: CODE_KEIN_MODELL,
    };
    let s = mit_modell(einstellungen, funktion, modell).ok_or_else(|| kein_modell.clone())?;
    let (provider, name, schluessel) = resolve_provider(&s).map_err(|_| kein_modell)?;
    let lokal = crate::managers::llm::is_local(&provider);
    let bewertung = compliance::assess(
        s.compliance_profile,
        &provider,
        compliance::training_opt_out_for(&s, &provider),
        heute,
    );
    if bewertung.verdict == Verdict::Blocked {
        return Err(Abbruch::ZielUnklar {
            code: CODE_COMPLIANCE,
        });
    }
    let datenklasse_max = datenklasse_max(s.compliance_profile, lokal, &bewertung);
    let (kontext, eingabe, ausgabe) = s
        .active_llm_model()
        .map(|(_, m)| (m.context_limit, m.max_input_tokens, m.max_output_tokens))
        .unwrap_or_default();
    let server = server_kontext.filter(|_| lokal);
    let fenster = match [kontext, eingabe, server]
        .into_iter()
        .flatten()
        .filter(|n| *n > 0)
        .min()
    {
        Some(n) => n,
        None if lokal => FENSTER_LOKAL_VORGABE,
        None => return Err(Abbruch::ZielUnklar { code: CODE_FENSTER }),
    };
    let ausgabe = ausgabe.filter(|n| *n > 0).unwrap_or(AUSGABE_VORGABE);
    Ok(Ziel {
        anbieter: ZielAnbieter {
            id: provider.id.clone(),
            lokal,
            datenklasse_max,
        },
        provider,
        modell: name,
        schluessel: Some(schluessel).filter(|k| !k.is_empty()),
        pinned_local: None,
        fenster,
        ausgabe,
    })
}

/// Ein Modell, an das ein Aufruf gehen würde.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AufrufZiel {
    pub modell: Option<String>,
    pub lokal: bool,
}

/// Wohin Recherche und Dokumente senden. Für beide gilt das Raummodell nicht (Entscheid c zu #1242);
/// die Oberfläche nennt deshalb vor dem Aufruf das tatsächliche Ziel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AufrufZiele {
    pub recherche: AufrufZiel,
    pub recherche_mit_kontext: AufrufZiel,
    pub dokument: AufrufZiel,
}

/// Gleiche Auflösung wie beim Versand: ohne Projektkontext fragt die Recherche das Standardmodell der
/// App (`AppModelle`), sonst gilt das Modell der Funktion wie im Versandtor.
pub fn aufruf_ziele(einstellungen: &AppSettings) -> AufrufZiele {
    let ziel = |s: AppSettings| AufrufZiel {
        lokal: resolve_provider(&s).is_ok_and(|(p, _, _)| crate::managers::llm::is_local(&p)),
        modell: s.llm_active_model_id,
    };
    AufrufZiele {
        recherche: ziel(einstellungen.clone()),
        recherche_mit_kontext: ziel(einstellungen.for_function(FUNKTION_RECHERCHE)),
        dokument: ziel(einstellungen.for_function(FUNKTION_DOKUMENT)),
    }
}

/// Woher das Modell eines Raums kommt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum RaumModellZustand {
    /// Keine eigene Wahl: Standard der App.
    Standard,
    /// Die am Raum gespeicherte Wahl.
    Raum,
    /// Das gespeicherte Modell gibt es hier nicht (mehr): Es wird nichts gesendet.
    Fehlt,
    /// Die gespeicherte Wahl ist nicht lesbar: Es wird nichts gesendet.
    Unlesbar,
}

/// Ein wählbares Modell und, falls der Raum es nicht annimmt, der Code der Ablehnung.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
pub struct RaumModellEintrag {
    pub id: String,
    pub grund: Option<String>,
    /// Läuft das Modell auf diesem Gerät? Vorgeschlagen werden nur solche.
    pub lokal: bool,
}

/// Stand der Modellwahl eines Raums für die Oberfläche (lva#1242 X3).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RaumModellSicht {
    pub zustand: RaumModellZustand,
    /// Gespeicherte Kennung, auch wenn es das Modell nicht mehr gibt.
    pub gewaehlt: Option<String>,
    pub effort: Option<String>,
    /// Name des gespeicherten Modells beim Speichern (`remote_id`, `label`).
    pub name: Option<String>,
    pub label: Option<String>,
    /// Das Modell, an das der nächste Versand ginge.
    pub wirksam: Option<String>,
    /// Standard der App für das Gespräch.
    pub standard: Option<String>,
    /// Wirksame Schutzklasse des Raums.
    pub klasse: String,
    /// Darf an `wirksam` gesendet werden? Sonst nennt `grund` den Code.
    pub zulaessig: bool,
    pub grund: Option<String>,
    /// Ohne eigene Wahl ginge das Gespräch an die Cloud: erst nach Bestätigung (Wahl des Modells).
    pub bestaetigen: bool,
    pub modelle: Vec<RaumModellEintrag>,
}

/// Warum der Raum dieses Ziel nicht annimmt; `None`: zulässig. Gleiche Regeln wie im Versandtor.
fn ablehnung(
    einstellungen: &AppSettings,
    modell: Option<&str>,
    klasse: Klasse,
    heute: &str,
) -> Option<&'static str> {
    match aus_einstellungen(einstellungen, FN_VOICE_SPEAKER, modell, heute, None) {
        Ok(z) if klasse_zulaessig(klasse, &z) => None,
        Ok(_) => Some(CODE_KLASSE),
        Err(Abbruch::ZielUnklar { code }) => Some(code),
        Err(_) => Some(CODE_KEIN_MODELL),
    }
}

/// Wie [`ablehnung`] für ein bestimmtes Modell, so wie der Raum es wählen würde.
fn ablehnung_wahl(
    einstellungen: &AppSettings,
    wahl: &Wahl,
    klasse: Klasse,
    heute: &str,
) -> Option<&'static str> {
    match raum_einstellungen(einstellungen, FN_VOICE_SPEAKER, wahl) {
        Some(s) => ablehnung(&s, Some(&wahl.modell), klasse, heute),
        None => Some(CODE_KEIN_MODELL),
    }
}

fn nur_modell(id: &str) -> Wahl {
    Wahl {
        modell: id.to_string(),
        effort: None,
        remote_id: String::new(),
        label: String::new(),
    }
}

/// Stand der Modellwahl eines Raums, nach denselben Regeln wie das Versandtor (`ziel_bestimmen`).
pub fn raum_sicht(
    einstellungen: &AppSettings,
    gespeichert: &Gespeichert,
    klasse: Klasse,
    heute: &str,
) -> RaumModellSicht {
    let standard = einstellungen
        .for_function(FN_VOICE_SPEAKER)
        .llm_active_model_id;
    let wahl = match gespeichert {
        Gespeichert::Wahl(w) => Some(w),
        _ => None,
    };
    let (zustand, wirksam, grund) = match gespeichert {
        Gespeichert::Unlesbar => (
            RaumModellZustand::Unlesbar,
            None,
            Some(CODE_MODELL_UNLESBAR),
        ),
        Gespeichert::Wahl(w) if einstellungen.llm_model_usable(&w.modell) => (
            RaumModellZustand::Raum,
            Some(w.modell.clone()),
            ablehnung_wahl(einstellungen, w, klasse, heute),
        ),
        Gespeichert::Wahl(_) => (RaumModellZustand::Fehlt, None, Some(CODE_MODELL_FEHLT)),
        Gespeichert::Keine => (
            RaumModellZustand::Standard,
            standard.clone(),
            ablehnung(einstellungen, None, klasse, heute),
        ),
    };
    let bestaetigen = matches!(zustand, RaumModellZustand::Standard)
        && grund.is_none()
        && !ist_lokal(einstellungen, FN_VOICE_SPEAKER, None);
    let modelle = einstellungen
        .llm_models
        .iter()
        .filter(|m| einstellungen.llm_model_selectable(&m.id))
        .map(|m| RaumModellEintrag {
            id: m.id.clone(),
            grund: ablehnung_wahl(einstellungen, &nur_modell(&m.id), klasse, heute)
                .map(str::to_string),
            lokal: ist_lokal(einstellungen, FN_VOICE_SPEAKER, Some(&m.id)),
        })
        .collect();
    RaumModellSicht {
        zustand,
        gewaehlt: wahl.map(|w| w.modell.clone()),
        effort: wahl.and_then(|w| w.effort.clone()),
        name: wahl.map(|w| w.remote_id.clone()),
        label: wahl.map(|w| w.label.clone()),
        wirksam,
        standard,
        klasse: super::dienst::klasse_text(klasse).to_string(),
        zulaessig: grund.is_none(),
        grund: grund.map(str::to_string),
        bestaetigen,
        modelle,
    }
}

/// Prüft eine neue Wahl und ergänzt den Namen. Gespeichert wird nur, was der Raum jetzt annimmt;
/// ändert sich das später, meldet es die Oberfläche und das Tor lehnt ab.
pub fn raum_wahl(
    einstellungen: &AppSettings,
    modell: &str,
    effort: Option<String>,
    klasse: Klasse,
    heute: &str,
) -> Result<Wahl, String> {
    let effort = effort.filter(|e| !e.trim().is_empty());
    if let Some(e) = &effort {
        if !crate::managers::llm::cli::valid_effort(e) {
            return Err("projekte.invalid: Unbekannte Denktiefe.".into());
        }
    }
    if let Some(code) = ablehnung_wahl(einstellungen, &nur_modell(modell), klasse, heute) {
        return Err(if code == CODE_KLASSE {
            Abbruch::Klasse { code }.to_string()
        } else {
            Abbruch::ZielUnklar { code }.to_string()
        });
    }
    let m = einstellungen
        .llm_models
        .iter()
        .find(|m| m.id == modell)
        .ok_or_else(|| {
            Abbruch::ZielUnklar {
                code: CODE_KEIN_MODELL,
            }
            .to_string()
        })?;
    Ok(Wahl {
        modell: m.id.clone(),
        effort,
        remote_id: m.remote_id.clone(),
        label: m.label.clone(),
    })
}
