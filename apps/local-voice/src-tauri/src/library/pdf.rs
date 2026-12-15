//! Das Original gehört zur frisch angelegten Seite und zieht mit ihr um.
//! Anhänge liegen eine Ebene höher. Ihr Anzeigename ist nie ein Herkunftsnachweis.
use crate::commands::pages;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::Path;

pub(crate) const MAX_BYTES: u64 = 128 * 1024 * 1024;
const READ_ERROR: &str = "PDF nicht lesbar.";

pub(crate) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(crate) fn prepare(path: &Path) -> Result<(String, Option<String>), String> {
    let bytes = std::fs::read(path).map_err(|_| READ_ERROR)?;
    let text = crate::media::pdf_text(&bytes)?;
    // Größere Dokumente weiterhin als Text importieren (OPDS-Limit).
    let hash =
        (bytes.len() as u64 <= MAX_BYTES && bytes.starts_with(b"%PDF-")).then(|| digest(&bytes));
    Ok((text, hash))
}

#[tauri::command]
#[specta::specta]
pub async fn library_prepare_pdf(path: String) -> Result<(String, Option<String>), String> {
    tauri::async_runtime::spawn_blocking(move || prepare(Path::new(&path)))
        .await
        .map_err(|_| READ_ERROR)?
}

// Zwischen der Vorschau und der Bestätigung kann sich die Quelldatei ändern.
pub(crate) fn verified(path: &Path, hash: &str) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|_| READ_ERROR)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| READ_ERROR)?;
    if bytes.len() as u64 > MAX_BYTES || !bytes.starts_with(b"%PDF-") || digest(&bytes) != hash {
        return Err("Die PDF-Datei hat sich seit der Vorschau geändert.".into());
    }
    Ok(bytes)
}

pub(crate) fn store(page: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = page.join("original");
    std::fs::create_dir(&dir)?;
    std::fs::File::create_new(dir.join("source.pdf"))?.write_all(bytes)?;
    std::fs::File::create_new(dir.join("source.sha256"))?.write_all(digest(bytes).as_bytes())
}

#[tauri::command]
#[specta::specta]
pub async fn library_store_pdf(
    app: tauri::AppHandle,
    page_id: String,
    path: String,
    hash: String,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = verified(Path::new(&path), &hash)?;
        let _guard = pages::lock();
        let page = pages::page_path(&app, &page_id)?;
        store(&page, &bytes).map_err(|_| "PDF-Original nicht gespeichert.".to_string())
    })
    .await
    .map_err(|_| "PDF-Import abgebrochen.")?
}
