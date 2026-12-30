//! Update herunterladen und installieren als Kernbefehle (lva#1375, lva#1377).
//!
//! `plugin-updater` haengt beides an die Oberflaeche: Stuerzt sie waehrend der
//! Installation ab, gibt niemand das Tor in `update_gate` wieder frei. Hier endet
//! die Sperre mit der Installation selbst. Gesucht wird weiter ueber das Plugin;
//! sein `Update` samt Signaturpruefung wird unveraendert benutzt.
use serde::Serialize;
use tauri::{Emitter, Manager, Resource, WebviewWindow};
use tauri_plugin_updater::Update;

use crate::richtlinie::{erlauben, Vorgang};
use crate::update_gate::{self, UpdateGateFehler};

/// Von `Update::download` gegen die Signatur geprueft; `rid` ist genau dieses Update.
struct Paket {
    rid: u32,
    bytes: Vec<u8>,
}
impl Resource for Paket {}

/// `gesamt` fehlt, wenn der Server keine Groesse nennt.
#[derive(Clone, Serialize)]
struct Fortschritt {
    geladen: u64,
    gesamt: Option<u64>,
}

/// Stabile Codes fuer die Oberflaeche, die Ursache steht im Log.
struct Fehler(&'static str);

impl From<UpdateGateFehler> for Fehler {
    fn from(_: UpdateGateFehler) -> Self {
        Fehler("update_sperre")
    }
}

fn fehler(code: &'static str) -> impl FnOnce(tauri_plugin_updater::Error) -> Fehler {
    move |e| {
        log::error!("{code}: {e}");
        Fehler(code)
    }
}

fn gefunden(fenster: &WebviewWindow, rid: u32) -> Result<std::sync::Arc<Update>, String> {
    fenster
        .resources_table()
        .get::<Update>(rid)
        .map_err(|_| "update_unbekannt".into())
}

fn update(fenster: &WebviewWindow, rid: u32) -> Result<std::sync::Arc<Update>, String> {
    erlauben(Vorgang::Selbstupdate)?;
    erlauben(Vorgang::ProgrammDownload)?;
    gefunden(fenster, rid)
}

/// Signatur des ueber `check` gefundenen Pakets. Sie steht fuer genau dessen Bytes:
/// Die Oberflaeche merkt sie sich zum angezeigten Angebot (lva#1382).
#[tauri::command]
#[specta::specta]
pub fn update_angebot(fenster: WebviewWindow, rid: u32) -> Result<String, String> {
    Ok(gefunden(&fenster, rid)?.signature.clone())
}

/// Laedt das ueber `check` gefundene Update `rid`, wenn es noch das bestaetigte
/// `angebot` (Signatur) ist. Ergebnis ist die Kennung des Pakets, der Fortschritt
/// kommt als `lv-update-progress`.
#[tauri::command]
#[specta::specta]
pub async fn update_download(
    fenster: WebviewWindow,
    rid: u32,
    angebot: String,
) -> Result<u32, String> {
    let update = update(&fenster, rid)?;
    if update.signature != angebot {
        return Err("update_angebot".into());
    }
    let mut geladen = 0u64;
    let mut gemeldet = None;
    let bytes = update
        .download(
            |stueck, gesamt| {
                geladen += stueck as u64;
                let prozent = gesamt.filter(|g| *g > 0).map(|g| geladen * 100 / g);
                if gemeldet != Some(prozent) {
                    gemeldet = Some(prozent);
                    let _ = fenster.emit("lv-update-progress", Fortschritt { geladen, gesamt });
                }
            },
            || {},
        )
        .await
        .map_err(|e| fehler("update_download")(e).0.to_string())?;
    Ok(fenster.resources_table().add(Paket { rid, bytes }))
}

/// Installiert das Paket der bestaetigten `version` unter der Reservierung `versuch`. Unter Windows beendet der
/// Installer die App. Das Ende der Installation loest die Sperre selbst; scheitert
/// der Aufruf vorher, gibt die Oberflaeche ihre Reservierung auf.
#[tauri::command]
#[specta::specta]
pub async fn update_install_run(
    fenster: WebviewWindow,
    rid: u32,
    paket: u32,
    versuch: u32,
    version: String,
) -> Result<(), String> {
    let update = update(&fenster, rid)?;
    if update.version != version {
        return Err("update_version".into());
    }
    let paket = fenster
        .resources_table()
        .take::<Paket>(paket)
        .ok()
        .filter(|paket| paket.rid == rid)
        .ok_or("update_paket")?;
    let app = fenster.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || {
        update_gate::installation(&app, versuch, &version, || {
            update
                .install(&paket.bytes)
                .map_err(fehler("update_install"))
        })
    })
    .await
    .map_err(|e| {
        log::error!("update_install: {e}");
        "update_install".to_string()
    })?
    .map_err(|e| e.0.to_string())
}

#[cfg(all(test, windows))]
mod tests {
    /// Unverändert hätte das Plugin die App hier ohne Meldung beendet (lva#1383).
    #[test]
    fn gescheiterter_start_des_installers_ist_ein_fehler() {
        let ordner = tempfile::tempdir().unwrap();
        let utf16 = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let fehlt = ordner.path().join("fehlt-setup.exe");
        let mut aufgeraeumt = false;
        let start = tauri_plugin_updater::starte_installer(
            &utf16(fehlt.to_str().unwrap()),
            &utf16("/UPDATE"),
            || aufgeraeumt = true,
        );
        assert!(start.is_err());
        assert!(!aufgeraeumt, "Fenster und Infobereich müssen bleiben");
    }
}
