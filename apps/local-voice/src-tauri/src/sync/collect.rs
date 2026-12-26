//! Brücke zwischen Sync-Objekten und den lokalen Daten: Seiten aus
//! `projects/*` und die synchronisierte Teilmenge der Einstellungen. Baut
//! Objekte (Klartext-JSON) und wendet empfangene an. Kennt keinen Schlüssel
//! und keinen Server.

use crate::commands::pages;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use tauri::AppHandle;

pub const COLLECTION_PAGE: &str = "page";
pub const COLLECTION_SETTINGS: &str = "settings";
pub const SETTINGS_OBJECT_ID: &str = "app";

/// Einstellungen, die zwischen Geräten gleich sein sollen. Pfade, Ports,
/// Tastenkürzel, Geräte- und Engine-Wahl bleiben gerätespezifisch.
pub const SYNCED_SETTINGS: &[&str] = &[
    "app_language",
    "theme",
    "custom_words",
    "tts_seed",
    "tts_idle_minutes",
    "tts_max_chars",
    "tts_translate_lang",
    "tts_volume",
    "tts_normalize",
    "tts_prewarm",
    "tts_enhance",
    "tts_enhance_strength",
    "tts_reference_auto_transcribe",
    "tts_speed",
    "tts_flow",
    "tts_export_format",
    "tts_export_bitrate",
    "tts_context_menu",
    "tts_tag_favorites",
    "tts_tag_provider",
    "tts_tag_model",
];

/// Größte Klartextlänge, die der Hub trägt (Spec Abschnitt 4). 3 MiB, damit
/// lange Transkripte in ein Objekt passen; base64 + Hülle bleibt unter der
/// 5-MiB-Grenze des Hostings (wai-portal: MAX_PAYLOAD_BYTES 4 300 000).
pub const MAX_PLAINTEXT: usize = 3 * 1024 * 1024;

/// Größte base64-Payload je Objekt, die der Hub annimmt und zurückgibt
/// (wai-portal `VoiceSyncController::MAX_PAYLOAD_BYTES`).
pub const HUB_MAX_PAYLOAD: usize = 4_300_000;

#[derive(Clone, Debug, PartialEq)]
pub struct LocalObject {
    pub collection: &'static str,
    pub id: String,
    pub value: Value,
}

/// Kanonische Form: Schlüssel rekursiv sortiert, kompakt. Zwei Geräte mit
/// gleichem Inhalt kommen so auf denselben Hash.
pub fn canonical(value: &Value) -> String {
    fn sort(v: &Value) -> Value {
        match v {
            Value::Object(m) => {
                let sorted: BTreeMap<_, _> = m.iter().map(|(k, v)| (k.clone(), sort(v))).collect();
                Value::Object(sorted.into_iter().collect::<Map<_, _>>())
            }
            Value::Array(a) => Value::Array(a.iter().map(sort).collect()),
            other => other.clone(),
        }
    }
    serde_json::to_string(&sort(value)).unwrap_or_default()
}

pub fn hash(value: &Value) -> String {
    let digest = Sha256::digest(canonical(value).as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Alle lokalen Objekte: eine je Seite, eines für die Einstellungen.
/// Unter der Seiten-Sperre: eine halb geschriebene Seite darf nicht als
/// Stand gelten.
///
/// Zweiter Wert: Seiten, die im Index stehen, deren Ordner aber gerade nicht
/// eindeutig zu finden ist (fehlt oder liegt doppelt, lva#365) oder deren
/// `state.json` nicht lesbar oder ungültig ist. Sie werden in
/// diesem Lauf weder hochgeladen (ein leerer Stand überschriebe den Text auf
/// den anderen Geräten) noch als gelöscht gemeldet, und sie halten den Sync
/// der übrigen Seiten nicht an.
pub fn collect(app: &AppHandle) -> Result<(Vec<LocalObject>, Vec<String>), String> {
    let _guard = pages::lock();
    let index = pages::load_index(app)?;
    let (mut out, held) = collect_pages(&index.pages, |page| {
        pages::page_lookup_in(app, &page.id, Some(page.buch.as_deref()))
    });
    if !held.is_empty() {
        log::warn!(
            "Sync: {} Seite(n) ohne eindeutigen Ordner oder lesbaren Zustand, in diesem Lauf zurückgehalten",
            held.len()
        );
    }
    out.push(LocalObject {
        collection: COLLECTION_SETTINGS,
        id: SETTINGS_OBJECT_ID.to_string(),
        value: settings_subset(
            &serde_json::to_value(crate::settings::get_settings(app)).unwrap_or(Value::Null),
        ),
    });
    Ok((out, held))
}

fn collect_pages(
    index: &[pages::PageInfo],
    mut lookup: impl FnMut(&pages::PageInfo) -> Result<Option<std::path::PathBuf>, String>,
) -> (Vec<LocalObject>, Vec<String>) {
    let mut out = Vec::new();
    let mut held = Vec::new();
    for page in index {
        let state = lookup(page).and_then(|dir| {
            let dir = dir.ok_or_else(|| "Seitenordner fehlt".to_string())?;
            read_state_file(&dir)
        });
        match state {
            Ok(state) => out.push(LocalObject {
                collection: COLLECTION_PAGE,
                id: page.id.clone(),
                value: seiten_wert(page, state),
            }),
            Err(_) => held.push(page.id.clone()),
        }
    }
    (out, held)
}

pub fn settings_subset(all: &Value) -> Value {
    let mut m = Map::new();
    if let Value::Object(src) = all {
        for k in SYNCED_SETTINGS {
            if let Some(v) = src.get(*k) {
                m.insert((*k).to_string(), v.clone());
            }
        }
    }
    Value::Object(m)
}

/// Upload-Stand: fehlend oder leer ist `null`, kaputt wird zurückgehalten.
fn read_state_file(dir: &std::path::Path) -> Result<Value, String> {
    match read_local_state(dir)? {
        LocalState::Absent => Ok(Value::Null),
        LocalState::Valid(state) => Ok(state),
        LocalState::Broken(_) => Err("Seitenzustand enthält ungültiges JSON".into()),
    }
}

/// Was lokal in `state.json` steht, ohne etwas zu verschleiern: eine unlesbare
/// oder ungültige Datei ist KEIN leerer Stand (#907, Review Runde 3).
#[derive(Debug, PartialEq)]
enum LocalState {
    /// Keine Datei (oder nur Leerraum): nichts zu retten.
    Absent,
    Valid(Value),
    /// Datei da, aber kein gültiges JSON: die Rohbytes sind rettbar.
    Broken(Vec<u8>),
}

/// `state.json` lesen. Ein Lesefehler außer „nicht vorhanden“ ist ein Fehler
/// (der Aufrufer bricht ab, bevor er etwas ändert).
fn read_local_state(dir: &std::path::Path) -> Result<LocalState, String> {
    let bytes = match std::fs::read(dir.join("state.json")) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(LocalState::Absent),
        Err(e) => return Err(format!("Seitenzustand nicht lesbar: {e}")),
    };
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Ok(LocalState::Absent);
    }
    Ok(match serde_json::from_slice::<Value>(&bytes) {
        Ok(v) => LocalState::Valid(v),
        Err(_) => LocalState::Broken(bytes),
    })
}

/// Empfangene Seite auf den Seitenordner anwenden (ohne AppHandle, testbar):
/// Konfliktentscheidung, Sichern des lokalen Stands, Schreiben oder Entfernen.
/// `local_title` ist der Titel der lokalen Seite, `None`, wenn sie nicht im Index
/// steht (dann gibt es nichts zu vergleichen). `save_copy(titel, bytes)` legt die
/// Konfliktkopie an (`bytes` = Inhalt ihrer `state.json`) und liefert ihre Kennung.
/// Ein lokaler Stand, der nicht gelesen oder nicht als JSON verstanden wird,
/// wird als Rohbytes gesichert, bevor er überschrieben oder entfernt wird; ein
/// Lesefehler bricht ab, ohne etwas zu ändern. `true`, wenn eine Kopie entstand.
///
/// `local_klasse` ist die Schutzklasse im lokalen Index: sie gehört zum lokalen Wert wie beim
/// Hochladen (`seiten_wert`), sonst wiche der Hash eingestufter Seiten immer vom bestätigten ab
/// und jeder Empfang sähe wie ein Konflikt aus (lva#1242). Zweiter Rückgabewert: ob der
/// empfangene Inhalt vom lokalen abweicht (dann gilt die lokale Klasse nicht für ihn).
fn apply_state_to_dir(
    dir: &std::path::Path,
    local_title: Option<&str>,
    local_klasse: Option<&str>,
    value: &Value,
    synced_hash: Option<&str>,
    save_copy: &mut dyn FnMut(&str, Option<Vec<u8>>) -> Result<String, String>,
) -> Result<(bool, bool), String> {
    let mut conflict = false;
    let mut inhalt_neu = true;
    if let Some(title) = local_title {
        let rescue: Option<Option<Vec<u8>>> = match read_local_state(dir)? {
            LocalState::Absent => {
                let fresh = wert(title, Value::Null, local_klasse);
                let unsynced = synced_hash.is_none_or(|h| h != hash(&fresh));
                inhalt_neu = pages_differ(&fresh, value);
                (unsynced && fresh.get("title") != value.get("title")).then_some(None)
            }
            LocalState::Broken(raw) => Some(Some(raw)),
            LocalState::Valid(state) => {
                let fresh = wert(title, state.clone(), local_klasse);
                let unsynced = synced_hash.is_none_or(|h| h != hash(&fresh));
                inhalt_neu = pages_differ(&fresh, value);
                (unsynced && inhalt_neu).then(|| {
                    (!state.is_null())
                        .then(|| serde_json::to_vec(&state).ok())
                        .flatten()
                })
            }
        };
        if let Some(bytes) = rescue {
            save_copy(title, bytes)?;
            conflict = true;
        }
    }
    // Der empfangene Stand gilt vollständig (auch fremde Felder): was ein anderes
    // Gerät gelöscht hat, bleibt gelöscht und kommt nicht wieder hoch (#907).
    // Erhalten bleiben fremde Felder nur beim Autosave (`pages::merge_state_maps`).
    write_received_state(dir, value.get("state").unwrap_or(&Value::Null))?;
    Ok((conflict, inhalt_neu))
}

/// Empfangenen Arbeitsstand schreiben. `null` heißt „die Seite hat keinen Stand“:
/// die lokale `state.json` wird entfernt, damit der Stand lokal wie beim Absender
/// aussieht und das Ledger (bestätigt den Hash des empfangenen Objekts) stimmt.
/// Ein lokaler Text wäre vorher als Konfliktkopie gesichert, falls ungesichert.
fn write_received_state(dir: &std::path::Path, state: &Value) -> Result<(), String> {
    let path = dir.join("state.json");
    if state.is_null() {
        return match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("Seitenzustand entfernen: {e}")),
        };
    }
    let raw = serde_json::to_string(state).map_err(|e| e.to_string())?;
    pages::write_atomic(&path, raw.as_bytes())
}

/// Frischer Stand EINER Seite (Titel + Arbeitsstand), oder None, wenn sie
/// nicht (mehr) im Index steht. Für den Konfliktvergleich unmittelbar vor dem
/// Anwenden — ein Schnappschuss vom Zyklusanfang kann veraltet sein.
/// Ein fehlender Ordner oder kaputter Arbeitsstand liefert einen Fehler,
/// damit die Seite nicht als leer hochgeladen wird.
pub fn read_page(app: &AppHandle, id: &str) -> Result<Option<Value>, String> {
    let index = pages::load_index(app)?;
    let Some(page) = index.pages.iter().find(|p| p.id == id) else {
        return Ok(None);
    };
    let dir = pages::page_lookup(app, id)?.ok_or_else(|| "Seitenordner fehlt".to_string())?;
    let state = read_state_file(&dir)?;
    Ok(Some(seiten_wert(page, state)))
}

/// Wert einer Seite im Abgleich. Die Schutzklasse reist mit (lva#1242), aber nur, wenn sie
/// gesetzt ist: so ändert sich der Hash nicht eingestufter Seiten nicht, und ältere Geräte sehen
/// denselben Wert wie bisher.
fn seiten_wert(page: &pages::PageInfo, state: Value) -> Value {
    wert(&page.title, state, page.klasse.as_deref())
}

fn wert(title: &str, state: Value, klasse: Option<&str>) -> Value {
    match klasse {
        Some(k) => json!({ "title": title, "state": state, "klasse": k }),
        None => json!({ "title": title, "state": state }),
    }
}

/// Schutzklasse nach dem Abgleich (lva#1242). Sie beschreibt den Inhalt, der danach auf der
/// Seite steht, und sinkt nie unbemerkt:
/// - Ein unbekannter Wert (lokal oder fern) bleibt stehen und sperrt, statt als „nicht da“ zu
///   gelten und einer bekannten, niedrigeren Klasse Platz zu machen.
/// - Beide bekannt: die höhere gewinnt.
/// - Fremder Inhalt ohne Klasse: die Freigabe ruht (nicht eingestuft); nur bei unverändertem
///   Inhalt bleibt die lokale Klasse.
/// - Lokal nicht eingestuft, fern eingestuft: die ferne Klasse gilt für den fernen Inhalt.
fn klasse_nach_abgleich(
    lokal: Option<&str>,
    fern: Option<&str>,
    inhalt_neu: bool,
) -> Option<String> {
    use crate::projekte::dienst::{klasse_aus_text, klasse_text};
    fn unbekannt(k: Option<&str>) -> Option<&str> {
        k.filter(|k| klasse_aus_text(k).is_none())
    }
    if let Some(u) = unbekannt(lokal).or(unbekannt(fern)) {
        return Some(u.to_string());
    }
    let l = lokal.and_then(klasse_aus_text);
    let f = fern.and_then(klasse_aus_text);
    match (l, f) {
        (Some(a), Some(b)) => Some(klasse_text(a.max(b)).to_string()),
        (Some(a), None) => (!inhalt_neu).then(|| klasse_text(a).to_string()),
        (None, Some(b)) => Some(klasse_text(b).to_string()),
        (None, None) => None,
    }
}

/// Eine empfangene Seite anwenden: fehlt sie, entsteht sie am Ende der Liste;
/// sonst werden Titel und Arbeitsstand ersetzt. Die Reihenfolge bleibt
/// gerätelokal. `synced_hash` ist der zuletzt bestätigte Hash dieser Seite:
/// weicht der frische lokale Stand davon UND vom Server-Stand ab, wird er
/// vorher als Konfliktkopie gesichert — unter der Sperre, damit zwischen
/// Vergleich und Schreiben niemand dazwischenkommt.
pub fn apply_page(
    app: &AppHandle,
    id: &str,
    value: &Value,
    synced_hash: Option<&str>,
    device_name: &str,
) -> Result<bool, String> {
    let _guard = pages::lock();
    let (local_title, local_klasse) = pages::load_index(app)?
        .pages
        .iter()
        .find(|p| p.id == id)
        .map(|p| (Some(p.title.clone()), p.klasse.clone()))
        .unwrap_or_default();
    let title = value
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("Seite")
        .to_string();
    let dir = pages::page_path_or_new(app, id)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("Seitenordner: {e}"))?;
    let (conflict, inhalt_neu) = apply_state_to_dir(
        &dir,
        local_title.as_deref(),
        local_klasse.as_deref(),
        value,
        synced_hash,
        &mut |t, bytes| {
            // Die Kopie trägt den lokalen Inhalt und damit die lokale Klasse (lva#1242).
            let copy = conflict_copy(app, t, bytes.as_deref(), device_name, local_klasse.clone())?;
            log::info!("Sync-Konflikt bei {id}: lokale Fassung als {copy} gesichert");
            Ok(copy)
        },
    )?;
    let fern_klasse = value.get("klasse").and_then(Value::as_str);
    let mut index = pages::load_index(app)?;
    match index.pages.iter_mut().find(|p| p.id == id) {
        Some(p) => {
            p.title = title;
            p.klasse = klasse_nach_abgleich(p.klasse.as_deref(), fern_klasse, inhalt_neu);
        }
        None => index.pages.push(pages::PageInfo {
            id: id.to_string(),
            title,
            klasse: klasse_nach_abgleich(None, fern_klasse, true),
            ..Default::default()
        }),
    }
    pages::store_index(app, &index)?;
    Ok(conflict)
}

/// Tombstone: Seite aus dem Index nehmen, Ordner nach `projects/_geloescht/`
/// schieben — Dateien bleiben, der Nutzer räumt selbst auf.
pub fn tombstone_page(app: &AppHandle, id: &str) -> Result<(), String> {
    let _guard = pages::lock();
    // Erst auflösen (der Index-Eintrag nennt das Buch), dann austragen. Liegt
    // die Seite doppelt vor, ändert sich nichts.
    let found = pages::page_lookup(app, id)?;
    let mut index = pages::load_index(app)?;
    let before = index.pages.len();
    index.pages.retain(|p| p.id != id);
    if index.pages.len() != before {
        pages::store_index(app, &index)?;
    }
    if let Some(dir) = found.filter(|d| d.is_dir()) {
        let trash = pages::projects_root(app)?.join("_geloescht");
        std::fs::create_dir_all(&trash).map_err(|e| format!("Papierkorb: {e}"))?;
        let mut target = trash.join(id);
        if target.exists() {
            target = trash.join(format!("{id}-{}", chrono::Utc::now().timestamp_millis()));
        }
        std::fs::rename(&dir, &target).map_err(|e| format!("Seite verschieben: {e}"))?;
    }
    Ok(())
}

/// Konfliktkopie: der lokale Stand wird eine neue Seite, damit die
/// Server-Fassung das Original übernehmen kann, ohne dass etwas verloren geht.
/// Der Aufrufer hält die Seiten-Sperre (apply_page); deshalb wird der Index
/// hier direkt fortgeschrieben statt über den Befehl `pages_create`, der
/// die Sperre selbst nähme.
pub fn conflict_copy(
    app: &AppHandle,
    title: &str,
    state: Option<&[u8]>,
    device_name: &str,
    klasse: Option<String>,
) -> Result<String, String> {
    let page = pages::PageInfo {
        id: pages::fresh_id(),
        title: format!("{title} (Konflikt von {device_name})"),
        klasse,
        ..Default::default()
    };
    let dir = pages::page_path_or_new(app, &page.id)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("Seitenordner: {e}"))?;
    if let Some(bytes) = state {
        pages::write_atomic(&dir.join("state.json"), bytes)?;
    }
    let mut index = pages::load_index(app)?;
    index.pages.push(page.clone());
    pages::store_index(app, &index)?;
    Ok(page.id)
}

/// Empfangene Einstellungen anwenden: nur die Allowlist, alles andere bleibt.
pub fn apply_settings(app: &AppHandle, value: &Value) -> Result<(), String> {
    let current = crate::settings::get_settings(app);
    let mut all = serde_json::to_value(&current).map_err(|e| e.to_string())?;
    let Value::Object(incoming) = value else {
        return Err("Einstellungen: kein Objekt".into());
    };
    if let Value::Object(dst) = &mut all {
        for k in SYNCED_SETTINGS {
            if let Some(v) = incoming.get(*k) {
                dst.insert((*k).to_string(), v.clone());
            }
        }
    }
    let merged: crate::settings::AppSettings =
        serde_json::from_value(all).map_err(|e| format!("Einstellungen unlesbar: {e}"))?;
    crate::settings::write_settings(app, merged);
    Ok(())
}

/// Vergleicht zwei Seiten-Objekte auf den Inhalt, den ein Mensch verliert:
/// Text, Übersetzung, Zusammenfassung, Titel. Reiter und URL zählen nicht.
pub fn pages_differ(a: &Value, b: &Value) -> bool {
    fn essence(v: &Value) -> Value {
        let s = v.get("state").cloned().unwrap_or(Value::Null);
        json!({
            "title": v.get("title"),
            "text": s.get("text"),
            "summary": s.get("summary"),
            "translation": s.get("translation"),
        })
    }
    canonical(&essence(a)) != canonical(&essence(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schutzklasse_reist_mit_und_sinkt_nie() {
        let mut p = pages::PageInfo {
            id: "s1".into(),
            title: "T".into(),
            ..Default::default()
        };
        // Nicht eingestuft: derselbe Wert wie bisher (kein neuer Hash für alte Seiten).
        assert_eq!(
            seiten_wert(&p, json!({"text": "x"})),
            json!({"title": "T", "state": {"text": "x"}})
        );
        p.klasse = Some("PERSONAL".into());
        assert_eq!(seiten_wert(&p, json!({}))["klasse"], json!("PERSONAL"));
        let k = |l: Option<&str>, f: Option<&str>| klasse_nach_abgleich(l, f, false);
        let neu = |l: Option<&str>, f: Option<&str>| klasse_nach_abgleich(l, f, true);
        assert_eq!(
            k(Some("PERSONAL"), Some("INTERNAL")).as_deref(),
            Some("PERSONAL")
        );
        assert_eq!(
            neu(Some("INTERNAL"), Some("SPECIAL")).as_deref(),
            Some("SPECIAL")
        );
        // Ohne ferne Klasse bleibt die lokale nur für unveränderten Inhalt.
        assert_eq!(k(Some("INTERNAL"), None).as_deref(), Some("INTERNAL"));
        assert_eq!(neu(Some("INTERNAL"), None), None);
        assert_eq!(neu(None, Some("PUBLIC")).as_deref(), Some("PUBLIC"));
        // Unbekannte Werte bleiben stehen und sperren, statt einer bekannten Klasse zu weichen.
        assert_eq!(neu(None, Some("geheim")).as_deref(), Some("geheim"));
        assert_eq!(k(Some("geheim"), Some("PUBLIC")).as_deref(), Some("geheim"));
        assert_eq!(
            neu(Some("INTERNAL"), Some("geheim")).as_deref(),
            Some("geheim")
        );
        assert_eq!(k(None, None), None);
    }

    #[test]
    fn kanonisch_ist_reihenfolgeunabhaengig() {
        let a = json!({"b": 1, "a": {"y": [1, {"k": 2, "j": 3}], "x": 0}});
        let b = json!({"a": {"x": 0, "y": [1, {"j": 3, "k": 2}]}, "b": 1});
        assert_eq!(canonical(&a), canonical(&b));
        assert_eq!(hash(&a), hash(&b));
        assert_ne!(hash(&a), hash(&json!({"b": 2})));
    }

    #[test]
    fn einstellungs_teilmenge_laesst_pfade_weg() {
        let all = json!({"tts_seed": 42, "tts_fish_dir": "C:/fish", "theme": "dark", "tts_port": 8080, "bindings": {}});
        let sub = settings_subset(&all);
        assert_eq!(sub, json!({"tts_seed": 42, "theme": "dark"}));
    }

    #[test]
    fn seitenvergleich_ignoriert_reiter() {
        let a = json!({"title": "T", "state": {"text": "x", "tab": "original", "sourceUrl": ""}});
        let b = json!({"title": "T", "state": {"text": "x", "tab": "summary", "sourceUrl": "u"}});
        let c = json!({"title": "T", "state": {"text": "y", "tab": "original"}});
        assert!(!pages_differ(&a, &b));
        assert!(pages_differ(&a, &c));
        assert!(pages_differ(
            &a,
            &json!({"title": "U", "state": {"text": "x"}})
        ));
    }

    /// #907: unbekannte Felder (iPhone-Aufnahme-Metadaten) sind kein Konflikt,
    /// ändern aber den Hash (sie werden synchronisiert).
    #[test]
    fn unbekannte_felder_loesen_keinen_konflikt_aus() {
        let a = json!({"title": "T", "state": {"text": "x"}});
        let b = json!({"title": "T", "state": {"text": "x", "aufnahmen": [{"id": "a1"}]}});
        assert!(!pages_differ(&a, &b));
        assert_ne!(hash(&a), hash(&b));
    }

    /// Das Ledger bestätigt den Hash des empfangenen Objekts. Danach muss der lokale
    /// Stand (wie `read_page` ihn liest) denselben Hash haben, auch bei `state: null`
    /// und bei vorhandener lokaler Datei (#907, Review).
    #[test]
    fn empfangener_stand_ergibt_nach_dem_anwenden_den_bestaetigten_hash() {
        let dir = tempfile::tempdir().unwrap();
        let lokal = json!({"text": "lokal", "aufnahmen": [{"id": "a1"}]});
        let faelle = [
            json!({"text": "fern", "tab": "summary"}),
            json!({"text": "fern", "aufnahmen": [{"id": "a2"}]}),
            Value::Null,
        ];
        for fern_state in faelle {
            std::fs::write(dir.path().join("state.json"), lokal.to_string()).unwrap();
            let fern = json!({"title": "T", "state": fern_state});
            write_received_state(dir.path(), fern.get("state").unwrap()).unwrap();
            let gelesen = json!({"title": "T", "state": read_state_file(dir.path()).unwrap()});
            assert_eq!(hash(&gelesen), hash(&fern), "{fern_state}");
        }
        // Ohne vorhandene Datei bleibt `null` fehlerfrei.
        write_received_state(dir.path(), &Value::Null).unwrap();
    }

    type Kopien = Vec<(String, Option<Vec<u8>>)>;

    #[test]
    fn kaputter_stand_wird_zurueckgehalten_statt_hochgeladen() {
        for bytes in [b"{\"text\": \"halb".as_slice(), &[0xff]] {
            let d = tempfile::tempdir().unwrap();
            let path = d.path().join("state.json");
            std::fs::write(&path, bytes).unwrap();
            let seiten = vec![
                pages::PageInfo {
                    id: "kaputt".into(),
                    ..Default::default()
                },
                pages::PageInfo {
                    id: "heil".into(),
                    title: "Heil".into(),
                    ..Default::default()
                },
            ];
            let heil = tempfile::tempdir().unwrap();
            let (objekte, held) = collect_pages(&seiten, |p| {
                Ok(Some(
                    if p.id == "kaputt" {
                        d.path()
                    } else {
                        heil.path()
                    }
                    .to_path_buf(),
                ))
            });
            assert_eq!(held, vec!["kaputt"]);
            assert_eq!(
                objekte,
                vec![LocalObject {
                    collection: COLLECTION_PAGE,
                    id: "heil".into(),
                    value: json!({"title": "Heil", "state": null}),
                }]
            );
            // Derselbe Leser schützt auch `read_page` vor einem Upload als null.
            assert!(read_state_file(d.path()).is_err());
            assert_eq!(std::fs::read(path).unwrap(), bytes);
        }
    }

    #[test]
    fn unlesbarer_stand_wird_zurueckgehalten() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("state.json")).unwrap();
        let seiten = [pages::PageInfo {
            id: "unlesbar".into(),
            ..Default::default()
        }];
        let (objekte, held) = collect_pages(&seiten, |_| Ok(Some(d.path().to_path_buf())));
        assert!(objekte.is_empty());
        assert_eq!(held, vec!["unlesbar"]);
        assert!(read_state_file(d.path()).is_err());
        assert!(d.path().join("state.json").is_dir());
    }

    #[test]
    fn fehlender_stand_loest_ohne_titelkonflikt_keine_kopie_aus() {
        for bytes in [None, Some("  \n")] {
            for (titel, synced) in [
                ("Fern", None),
                (
                    "Lokal",
                    Some(hash(&json!({"title": "Lokal", "state": null}))),
                ),
            ] {
                let d = tempfile::tempdir().unwrap();
                if let Some(bytes) = bytes {
                    std::fs::write(d.path().join("state.json"), bytes).unwrap();
                }
                let fern = json!({"title": "Fern", "state": {"text": "fern"}});
                let (r, kopien) = anwenden(d.path(), Some(titel), &fern, synced.as_deref());
                assert!(!r.unwrap());
                assert!(kopien.is_empty());
            }
        }
    }

    #[test]
    fn fehlender_stand_sichert_unbestaetigten_titel() {
        for bytes in [None, Some("  \n")] {
            for synced in [None, Some(hash(&json!({"title": "Alt", "state": null})))] {
                let d = tempfile::tempdir().unwrap();
                if let Some(bytes) = bytes {
                    std::fs::write(d.path().join("state.json"), bytes).unwrap();
                }
                let fern = json!({"title": "Fern", "state": {"text": "fern"}});
                let (r, kopien) = anwenden(d.path(), Some("Lokal"), &fern, synced.as_deref());
                assert!(r.unwrap());
                assert_eq!(kopien, vec![("Lokal".to_string(), None)]);
                assert_eq!(read_state_file(d.path()).unwrap(), fern["state"]);
            }
        }
    }

    /// Anwenden mit Konfliktkopie als Aufzeichnung (statt Index/AppHandle).
    fn anwenden(
        dir: &std::path::Path,
        titel: Option<&str>,
        fern: &Value,
        synced: Option<&str>,
    ) -> (Result<bool, String>, Kopien) {
        anwenden_mit(dir, titel, None, fern, synced)
    }

    fn anwenden_mit(
        dir: &std::path::Path,
        titel: Option<&str>,
        klasse: Option<&str>,
        fern: &Value,
        synced: Option<&str>,
    ) -> (Result<bool, String>, Kopien) {
        let mut kopien: Kopien = Vec::new();
        let r = apply_state_to_dir(dir, titel, klasse, fern, synced, &mut |t, b| {
            kopien.push((t.to_string(), b));
            Ok("kopie".to_string())
        });
        (r.map(|(konflikt, _)| konflikt), kopien)
    }

    /// #907, Review Runde 3: Konfliktkopie und Entfernen/Schreiben laufen zusammen
    /// durch dieselbe Funktion wie `apply_page`.
    #[test]
    fn anwenden_sichert_lokalen_stand_vor_dem_ueberschreiben() {
        let datei = |d: &tempfile::TempDir| d.path().join("state.json");
        let lokal = json!({"text": "lokal", "aufnahmen": [{"id": "a1"}]});

        // Gültiger, abweichender, ungesicherter Stand; remote state:null -> Kopie, Datei weg.
        let d = tempfile::tempdir().unwrap();
        std::fs::write(datei(&d), lokal.to_string()).unwrap();
        let (r, kopien) = anwenden(
            d.path(),
            Some("T"),
            &json!({"title": "T", "state": null}),
            None,
        );
        assert!(r.unwrap());
        assert_eq!(kopien.len(), 1);
        let kopie: Value = serde_json::from_slice(kopien[0].1.as_ref().unwrap()).unwrap();
        assert_eq!(kopie, lokal);
        assert!(!datei(&d).exists());

        // Ungültiges JSON: Rohbytes werden gesichert, bei null UND bei Inhalt.
        for fern in [
            json!({"title": "T", "state": null}),
            json!({"title": "T", "state": {"text": "fern"}}),
        ] {
            let d = tempfile::tempdir().unwrap();
            std::fs::write(datei(&d), b"{\"text\": \"halb").unwrap();
            let (r, kopien) = anwenden(d.path(), Some("T"), &fern, None);
            assert!(r.unwrap(), "{fern}");
            assert_eq!(kopien[0].1.as_deref(), Some(&b"{\"text\": \"halb"[..]));
            assert_eq!(datei(&d).exists(), !fern["state"].is_null());
        }

        // Lesefehler (state.json ist ein Ordner): Fehler, nichts geändert, keine Kopie.
        for fern in [
            json!({"title": "T", "state": null}),
            json!({"title": "T", "state": {"text": "fern"}}),
        ] {
            let d = tempfile::tempdir().unwrap();
            std::fs::create_dir(datei(&d)).unwrap();
            let (r, kopien) = anwenden(d.path(), Some("T"), &fern, None);
            assert!(r.is_err(), "{fern}");
            assert!(kopien.is_empty());
            assert!(datei(&d).is_dir());
        }

        // Kein Konflikt: gesichert (Hash stimmt), keine lokale Seite, keine Datei, nur Leerraum.
        let d = tempfile::tempdir().unwrap();
        std::fs::write(datei(&d), lokal.to_string()).unwrap();
        let h = hash(&json!({"title": "T", "state": lokal}));
        let (r, kopien) = anwenden(
            d.path(),
            Some("T"),
            &json!({"title": "T", "state": null}),
            Some(&h),
        );
        assert!(!r.unwrap() && kopien.is_empty() && !datei(&d).exists());
        let d = tempfile::tempdir().unwrap();
        std::fs::write(datei(&d), lokal.to_string()).unwrap();
        let (r, kopien) = anwenden(
            d.path(),
            None,
            &json!({"title": "T", "state": {"text": "n"}}),
            None,
        );
        assert!(!r.unwrap() && kopien.is_empty());
        let d = tempfile::tempdir().unwrap();
        let (r, kopien) = anwenden(
            d.path(),
            Some("T"),
            &json!({"title": "T", "state": {"text": "n"}}),
            None,
        );
        assert!(!r.unwrap() && kopien.is_empty() && datei(&d).exists());
        std::fs::write(datei(&d), "  \n").unwrap();
        let (r, kopien) = anwenden(
            d.path(),
            Some("T"),
            &json!({"title": "T", "state": null}),
            None,
        );
        assert!(!r.unwrap() && kopien.is_empty() && !datei(&d).exists());
    }

    /// lva#1242: Eine eingestufte, unverändert bestätigte Seite empfängt einen neuen Stand ohne
    /// Scheinkonflikt; die Klasse gehört zum lokalen Wert wie beim Hochladen.
    #[test]
    fn eingestufte_seite_ohne_aenderung_ergibt_keinen_scheinkonflikt() {
        let lokal = json!({"text": "lokal"});
        let bestaetigt = hash(&wert("T", lokal.clone(), Some("INTERNAL")));
        let fern = json!({"title": "T", "state": {"text": "fern"}, "klasse": "INTERNAL"});
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("state.json"), lokal.to_string()).unwrap();
        let (r, kopien) = anwenden_mit(
            d.path(),
            Some("T"),
            Some("INTERNAL"),
            &fern,
            Some(&bestaetigt),
        );
        assert!(!r.unwrap() && kopien.is_empty());
        assert_eq!(read_state_file(d.path()).unwrap(), fern["state"]);
        // Ohne die Klasse im lokalen Wert wäre derselbe Empfang ein (Schein-)Konflikt gewesen.
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("state.json"), lokal.to_string()).unwrap();
        let (r, kopien) = anwenden_mit(d.path(), Some("T"), None, &fern, Some(&bestaetigt));
        assert!(r.unwrap() && kopien.len() == 1);
    }

    fn karte(v: &Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap()
    }

    /// #907: Sync-Rundreise. Der empfangene Stand (iPhone, mit Aufnahmen) wird
    /// vollständig übernommen, der Desktop-Autosave behält das Feld, der
    /// zurückgeschickte Stand trägt es, ohne einen Konflikt auszulösen. `apply_page`
    /// übernimmt den empfangenen Stand vollständig, remote Gelöschtes kommt nicht wieder.
    #[test]
    fn sync_rundreise_erhaelt_unbekannte_felder() {
        let aufnahmen = json!([{"id": "a1", "dauer": 12.5}]);
        let empfangen = json!({"text": "Hallo", "tab": "original", "aufnahmen": aufnahmen});
        // apply_page schreibt `state` unverändert; danach speichert der Desktop den Text.
        let autosave = json!({"text": "Hallo Welt", "tab": "original"});
        let lokal = pages::merge_state_maps(karte(&empfangen), karte(&autosave));
        assert_eq!(lokal["text"], "Hallo Welt");
        assert_eq!(lokal["aufnahmen"], aufnahmen);
        let zurueck = json!({"title": "T", "state": Value::Object(lokal)});
        assert!(!pages_differ(
            &zurueck,
            &json!({"title": "T", "state": {"text": "Hallo Welt"}})
        ));
    }
}
