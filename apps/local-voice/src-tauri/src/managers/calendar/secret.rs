//! Geheimnisse der Kalenderquellen (ICS-Adresse, Graph-Token) und weiterer Zugaenge,
//! unter Windows mit DPAPI, unter macOS mit einem Schluessel im Anmelde-Schluesselbund
//! verschluesselt in `<appdata>/secrets/<id>.bin`
//! (M5, `entwurf/m5-m6-kalender-export.md` §3 „Geheimnisse“).
//!
//! - Nicht in `settings_store.json`, nicht in `meetings.db`, nicht im Geraete-Sync.
//! - Benutzerbereich (`CryptProtectData` ohne `CRYPTPROTECT_LOCAL_MACHINE`): nur
//!   dasselbe Windows-Konto entschluesselt. Ein anderer Benutzer oder ein
//!   kopierter Portable-Ordner bekommt einen Fehler, keine Daten.
//! - Zusatzgeheimnis (Entropy) = fester Text + Name: eine `.bin`, die unter einem
//!   anderen Namen abgelegt wird, laesst sich nicht entschluesseln.
//! - Schreiben: erst in eine eindeutig benannte Temp-Datei im selben Ordner,
//!   `sync_all`, dann atomar umbenennen. Ein Abbruch laesst den alten Stand oder
//!   nichts zurueck, nie eine halbe Datei. Ein Rest `*.tmp` nach hartem Abbruch
//!   enthaelt nur Geheimtext.
//! - Klartext liegt nur in `Zeroizing`-Puffern; der vom System gelieferte Puffer
//!   wird vor `LocalFree` ueberschrieben.
//! - Keine Fehlermeldung enthaelt Klartext oder Adresse.
//! - macOS (lva#134): gleiche Dateien, Umschlag XChaCha20-Poly1305 mit dem
//!   Zusatzgeheimnis als AAD; der Schluessel liegt im Anmelde-Schluesselbund.
//! - Linux: `secret_put` meldet Fehler; es wird nie unverschluesselt gespeichert.
//!
//! Namensraeume (A1, Register „Integrationen“): `Namespace::Calendar` ist der
//! bisherige Raum (Datei `<id>.bin`, Zusatzgeheimnis `calendar-secret@1:<id>`)
//! und bleibt Byte fuer Byte unveraendert: bestehende Kalenderquellen brauchen
//! keinen Neu-Login. `Namespace::Integration` legt Geheimnisse je Integration
//! und Fach (`slot`) als `int-<id>-<slot>.bin` mit EIGENEM Zusatzgeheimnis
//! (`integration-secret@1:`) ab: eine `.bin` laesst sich weder in den anderen
//! Raum noch unter einen anderen Namen kopieren. Die Vorsilbe `int-` ist dem
//! Integrationsraum vorbehalten.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::RwLock;

use zeroize::Zeroizing;

const MAGIC: &[u8; 4] = b"LVS1";
const ENTROPY_PREFIX: &str = "local-voice-ai/calendar-secret@1:";
const ENTROPY_PREFIX_INTEGRATION: &str = "local-voice-ai/integration-secret@1:";
/// Dateivorsilbe des Integrationsraums; fuer den Kalenderraum gesperrt.
pub const INTEGRATION_FILE_PREFIX: &str = "int-";
const MAX_NAME_LEN: usize = 64;
/// Ein Geheimnis ist eine Adresse oder ein Token; mehr ist ein Fehler.
const MAX_SECRET_BYTES: usize = 64 * 1024;

static SECRETS_DIR: RwLock<Option<PathBuf>> = RwLock::new(None);
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Ordner der Geheimnisse einer App-Instanz: `<meetings-Sandbox>/secrets`, wenn
/// `LVA_MEETINGS_DIR` gesetzt ist (Harness/Tests beruehren nie echte Geheimnisse),
/// sonst `<appdata>/secrets`.
pub fn secrets_dir_for(app: &tauri::AppHandle) -> anyhow::Result<PathBuf> {
    if let Some(sandbox) = std::env::var(super::super::meetings::MEETINGS_DIR_ENV)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        return Ok(PathBuf::from(sandbox).join("secrets"));
    }
    Ok(crate::portable::app_data_dir(app)?.join("secrets"))
}

/// Legt den Ordner fuer `secret_put/get/delete` fest (beim Start des
/// Kalenderdienstes).
pub fn init_dir(dir: PathBuf) {
    *SECRETS_DIR.write().unwrap_or_else(|e| e.into_inner()) = Some(dir);
}

/// Ist der Geheimnisordner schon festgelegt?
pub fn dir_initialized() -> bool {
    SECRETS_DIR
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .is_some()
}

fn current_dir() -> Result<PathBuf, String> {
    current_dir_from(&SECRETS_DIR)
}

fn current_dir_from(dir: &RwLock<Option<PathBuf>>) -> Result<PathBuf, String> {
    dir.read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .ok_or_else(|| "Der Geheimnisspeicher ist nicht initialisiert.".to_string())
}

pub fn secret_put(name: &str, data: &[u8]) -> Result<(), String> {
    put_in(&current_dir()?, name, data)
}

/// `Ok(None)`, wenn es das Geheimnis nicht gibt. `Err`, wenn die Datei da ist,
/// sich aber nicht entschluesseln laesst (anderer Benutzer, beschaedigt).
pub fn secret_get(name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
    get_in(&current_dir()?, name)
}

/// Loescht das Geheimnis; ein fehlendes ist kein Fehler.
pub fn secret_delete(name: &str) {
    if let Ok(dir) = current_dir() {
        delete_in(&dir, name);
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME_LEN
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn secret_path(dir: &Path, name: &str) -> Result<PathBuf, String> {
    if !valid_name(name) {
        return Err("Ungültiger Name für ein Geheimnis.".to_string());
    }
    Ok(dir.join(format!("{name}.bin")))
}

fn entropy_for(name: &str) -> Vec<u8> {
    format!("{ENTROPY_PREFIX}{name}").into_bytes()
}

fn entropy_for_ns(ns: Namespace, name: &str) -> Vec<u8> {
    match ns {
        Namespace::Calendar => entropy_for(name),
        Namespace::Integration => format!("{ENTROPY_PREFIX_INTEGRATION}{name}").into_bytes(),
    }
}

pub(crate) fn put_in(dir: &Path, name: &str, data: &[u8]) -> Result<(), String> {
    // Der Kalenderraum darf nie in den Integrationsraum schreiben.
    if name.starts_with(INTEGRATION_FILE_PREFIX) {
        return Err("Ungültiger Name für ein Geheimnis.".to_string());
    }
    put_raw(dir, name, &entropy_for(name), data)
}

fn put_raw(dir: &Path, name: &str, entropy: &[u8], data: &[u8]) -> Result<(), String> {
    let target = secret_path(dir, name)?;
    if data.is_empty() || data.len() > MAX_SECRET_BYTES {
        return Err("Das Geheimnis ist leer oder zu groß.".to_string());
    }
    let blob = dpapi::protect(data, entropy)?;
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("Ordner für Geheimnisse nicht anlegbar: {e}"))?;

    let tmp = dir.join(format!(
        "{name}.{}.{}.tmp",
        std::process::id(),
        TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let write = || -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(MAGIC)?;
        f.write_all(&blob)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, &target)
    };
    match write() {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(format!("Geheimnis nicht speicherbar: {e}"))
        }
    }
}

pub(crate) fn get_in(dir: &Path, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
    get_raw(dir, name, &entropy_for(name))
}

fn get_raw(dir: &Path, name: &str, entropy: &[u8]) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
    let path = secret_path(dir, name)?;
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("Geheimnis nicht lesbar: {e}")),
    };
    let Some(blob) = bytes.strip_prefix(MAGIC.as_slice()) else {
        return Err("Das Geheimnis ist beschädigt: Adresse neu eingeben.".to_string());
    };
    dpapi::unprotect(blob, entropy).map(Some)
}

pub(crate) fn delete_in(dir: &Path, name: &str) {
    if let Ok(path) = secret_path(dir, name) {
        let _ = std::fs::remove_file(path);
    }
}

// ---------------------------------------------------------------------------
// Namensraeume (A1)
// ---------------------------------------------------------------------------

/// Raum eines Geheimnisses (siehe Moduldoku).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Namespace {
    /// Bisheriger Raum der Kalenderquellen: Dateiname = Quell-ID.
    Calendar,
    /// Geheimnisse der Integrationen: `int-<id>-<slot>`.
    Integration,
}

/// Verweis auf ein Geheimnis: Raum, Integrations-/Quell-ID und Fach. Ein
/// Integrations-Geheimnis hat mehrere Faecher (`token`, `password`, ...); im
/// Kalenderraum gibt es je ID genau eines (`main`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretRef {
    pub ns: Namespace,
    pub id: String,
    pub slot: String,
}

/// Zustand eines Geheimnisses, ohne den Inhalt preiszugeben.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SecretStatus {
    Present,
    Missing,
    /// Vorhanden, aber nicht entschluesselbar (anderer Benutzer, beschaedigt).
    /// Der Text ist eine Klartextmeldung ohne Geheimnis.
    Broken(String),
}

fn valid_slot(slot: &str) -> bool {
    !slot.is_empty()
        && slot.len() <= 16
        && slot
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

impl SecretRef {
    /// Geheimnis einer Kalenderquelle (bisheriger Name, kein Neu-Login).
    pub fn calendar(source_id: &str) -> Self {
        Self {
            ns: Namespace::Calendar,
            id: source_id.to_string(),
            slot: "main".to_string(),
        }
    }

    /// Geheimnis einer Integration (z. B. Fach `token`, `password`).
    pub fn integration(integration_id: &str, slot: &str) -> Self {
        Self {
            ns: Namespace::Integration,
            id: integration_id.to_string(),
            slot: slot.to_string(),
        }
    }

    /// Dateiname (ohne `.bin`). Fehler bei einer ID oder einem Fach, die den
    /// Namensraum verlassen koennten.
    pub fn name(&self) -> Result<String, String> {
        let bad = || Err("Ungültiger Name für ein Geheimnis.".to_string());
        match self.ns {
            Namespace::Calendar => {
                if self.slot != "main"
                    || !valid_name(&self.id)
                    || self.id.starts_with(INTEGRATION_FILE_PREFIX)
                {
                    return bad();
                }
                Ok(self.id.clone())
            }
            Namespace::Integration => {
                if !valid_slot(&self.slot) || !valid_name(&self.id) {
                    return bad();
                }
                let name = format!("{INTEGRATION_FILE_PREFIX}{}-{}", self.id, self.slot);
                if !valid_name(&name) {
                    return bad();
                }
                Ok(name)
            }
        }
    }
}

pub fn secret_put_ref(r: &SecretRef, data: &[u8]) -> Result<(), String> {
    put_ref_in(&current_dir()?, r, data)
}

pub fn secret_get_ref(r: &SecretRef) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
    get_ref_in(&current_dir()?, r)
}

pub fn secret_delete_ref(r: &SecretRef) {
    if let Ok(dir) = current_dir() {
        delete_ref_in(&dir, r);
    }
}

pub fn secret_status_ref(r: &SecretRef) -> SecretStatus {
    match current_dir() {
        Ok(dir) => status_ref_in(&dir, r),
        Err(e) => SecretStatus::Broken(e),
    }
}

/// Loescht alle Faecher einer Integration im globalen Speicher.
pub fn secret_delete_all_for_integration(integration_id: &str) -> usize {
    match current_dir() {
        Ok(dir) => delete_all_for_integration_in(&dir, integration_id),
        Err(_) => 0,
    }
}

pub(crate) fn put_ref_in(dir: &Path, r: &SecretRef, data: &[u8]) -> Result<(), String> {
    let name = r.name()?;
    put_raw(dir, &name, &entropy_for_ns(r.ns, &name), data)
}

pub(crate) fn get_ref_in(dir: &Path, r: &SecretRef) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
    let name = r.name()?;
    get_raw(dir, &name, &entropy_for_ns(r.ns, &name))
}

pub(crate) fn delete_ref_in(dir: &Path, r: &SecretRef) {
    if let Ok(name) = r.name() {
        delete_in(dir, &name);
    }
}

/// `Present`, `Missing` oder `Broken(Klartextmeldung)`; der Inhalt verlaesst
/// diese Funktion nie.
pub(crate) fn status_ref_in(dir: &Path, r: &SecretRef) -> SecretStatus {
    match get_ref_in(dir, r) {
        Ok(Some(_)) => SecretStatus::Present,
        Ok(None) => SecretStatus::Missing,
        Err(e) => SecretStatus::Broken(e),
    }
}

/// Loescht ALLE Faecher einer Integration (`int-<id>-*.bin`) und liefert die
/// Zahl der entfernten Dateien. Ein Fach mit `-` im Namen gehoert einer
/// anderen ID (`int-a-b-token` ist ID `a-b`, nicht ID `a`) und bleibt stehen.
pub(crate) fn delete_all_for_integration_in(dir: &Path, integration_id: &str) -> usize {
    if !valid_name(integration_id) {
        return 0;
    }
    let prefix = format!("{INTEGRATION_FILE_PREFIX}{integration_id}-");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let file = entry.file_name().to_string_lossy().into_owned();
        let Some(stem) = file.strip_suffix(".bin") else {
            continue;
        };
        let Some(slot) = stem.strip_prefix(&prefix) else {
            continue;
        };
        if valid_slot(slot) && std::fs::remove_file(entry.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

fn altprotokoll_zusatz(id: &str) -> Vec<u8> {
    format!("local-voice-ai/altprotokoll@1:{id}").into_bytes()
}

/// Alte Protokolle (lva#1412): gleicher Schutz, eigener Raum, ohne die Grenze fuer Geheimnisse.
pub(crate) fn altprotokoll_schuetzen(klar: &[u8], id: &str) -> Result<Vec<u8>, String> {
    dpapi::protect(klar, &altprotokoll_zusatz(id))
}

pub(crate) fn altprotokoll_oeffnen(blob: &[u8], id: &str) -> Result<Zeroizing<Vec<u8>>, String> {
    dpapi::unprotect(blob, &altprotokoll_zusatz(id))
}

#[cfg(windows)]
mod dpapi {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    use zeroize::Zeroizing;

    fn blob_of(data: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr() as *mut u8,
        }
    }

    pub fn protect(data: &[u8], entropy: &[u8]) -> Result<Vec<u8>, String> {
        let input = blob_of(data);
        let ent = blob_of(entropy);
        let mut out = CRYPT_INTEGER_BLOB::default();
        // SAFETY: `input` und `ent` zeigen auf Puffer, die diesen Aufruf
        // ueberleben; `out` wird vom System mit LocalAlloc gefuellt und unten frei gegeben.
        unsafe {
            CryptProtectData(
                &input,
                PCWSTR::null(),
                Some(&ent),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
        .map_err(|e| format!("Verschlüsselung (DPAPI) fehlgeschlagen: {e}"))?;
        // SAFETY: bei Erfolg zeigt `out.pbData` auf `out.cbData` gueltige Bytes.
        let v = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
        // SAFETY: der Puffer stammt aus LocalAlloc.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(out.pbData as _)));
        }
        Ok(v)
    }

    pub fn unprotect(blob: &[u8], entropy: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
        let input = blob_of(blob);
        let ent = blob_of(entropy);
        let mut out = CRYPT_INTEGER_BLOB::default();
        // SAFETY: wie bei `protect`.
        unsafe {
            CryptUnprotectData(
                &input,
                None,
                Some(&ent),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
        .map_err(|_| {
            "Das Geheimnis lässt sich nicht entschlüsseln (anderer Benutzer oder beschädigt): Adresse neu eingeben."
                .to_string()
        })?;
        // SAFETY: bei Erfolg zeigt `out.pbData` auf `out.cbData` gueltige Bytes.
        let plain = Zeroizing::new(
            unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec(),
        );
        // SAFETY: Klartext im Systempuffer vor der Freigabe ueberschreiben.
        unsafe {
            std::ptr::write_bytes(out.pbData, 0, out.cbData as usize);
            let _ = LocalFree(Some(HLOCAL(out.pbData as _)));
        }
        Ok(plain)
    }
}

/// Kann der Tresor auf diesem System Geheimnisse ablegen? Windows (DPAPI) und macOS
/// (Schlüssel im Schlüsselbund, lva#134). Linux bleibt gesperrt, nie Klartext.
pub const VAULT_SUPPORTED: bool = cfg!(any(windows, target_os = "macos"));

/// Umschlag für Systeme ohne DPAPI: XChaCha20-Poly1305 mit zufälligem 24-Byte-Nonce, das
/// Zusatzgeheimnis (Name/Raum) als AAD – eine Datei lässt sich also wie unter DPAPI weder
/// umbenennen noch in den anderen Raum kopieren. Der 256-Bit-Schlüssel liegt nicht auf der
/// Platte, sondern im Schlüsselbund (siehe `keychain`).
#[cfg(not(windows))]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod sealed {
    use chacha20poly1305::aead::{Aead, KeyInit, Payload};
    use chacha20poly1305::{XChaCha20Poly1305, XNonce};
    use rand::RngCore;
    use zeroize::Zeroizing;

    /// Kennung und Version des Umschlags (`LVK1`), damit spätere Formate erkennbar bleiben.
    const MAGIC: &[u8; 4] = b"LVK1";
    const NONCE_LEN: usize = 24;
    pub const KEY_LEN: usize = 32;

    pub fn seal(key: &[u8; KEY_LEN], data: &[u8], aad: &[u8]) -> Result<Vec<u8>, String> {
        let cipher = XChaCha20Poly1305::new(key.into());
        let mut nonce = [0u8; NONCE_LEN];
        rand::rngs::OsRng.fill_bytes(&mut nonce);
        let ct = cipher
            .encrypt(XNonce::from_slice(&nonce), Payload { msg: data, aad })
            .map_err(|_| "Verschlüsselung fehlgeschlagen.".to_string())?;
        let mut out = Vec::with_capacity(MAGIC.len() + NONCE_LEN + ct.len());
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&ct);
        Ok(out)
    }

    pub fn open(
        key: &[u8; KEY_LEN],
        blob: &[u8],
        aad: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, String> {
        const BROKEN: &str =
            "Das Geheimnis lässt sich nicht entschlüsseln (anderer Benutzer oder beschädigt): Zugang neu eingeben.";
        if blob.len() < MAGIC.len() + NONCE_LEN + 16 || &blob[..MAGIC.len()] != MAGIC {
            return Err(BROKEN.to_string());
        }
        let (nonce, ct) = blob[MAGIC.len()..].split_at(NONCE_LEN);
        let cipher = XChaCha20Poly1305::new(key.into());
        cipher
            .decrypt(XNonce::from_slice(nonce), Payload { msg: ct, aad })
            .map(Zeroizing::new)
            .map_err(|_| BROKEN.to_string())
    }

    pub fn new_key() -> Zeroizing<[u8; KEY_LEN]> {
        let mut k = Zeroizing::new([0u8; KEY_LEN]);
        rand::rngs::OsRng.fill_bytes(k.as_mut());
        k
    }
}

/// macOS: der Tresor-Schlüssel als „generisches Passwort“ im Anmelde-Schlüsselbund des
/// Benutzers (Dienst = Bundle-Kennung, Konto `tresor-v1`). Einmal je Prozess gelesen
/// bzw. beim ersten Speichern angelegt; ein anderer Benutzer oder ein kopierter
/// Datenordner hat den Schlüssel nicht und bekommt „beschädigt“, keine Daten.
#[cfg(target_os = "macos")]
mod dpapi {
    use super::sealed::{self, KEY_LEN};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;
    use zeroize::Zeroizing;

    const SERVICE: &str = "de.wolffappliedai.localvoiceai";
    const ACCOUNT: &str = "tresor-v1";
    /// `errSecItemNotFound`
    const NOT_FOUND: i32 = -25300;
    /// `errSecDuplicateItem`
    const DUPLICATE: i32 = -25299;

    /// `userCanceledErr` (Abfrage abgebrochen bzw. „Nicht erlauben“)
    const CANCELED: i32 = -128;
    /// `errSecAuthFailed` (falsches Passwort)
    const AUTH_FAILED: i32 = -25293;
    const DENIED_MSG: &str = "Der Zugriff auf den Schlüsselbund wurde abgelehnt. Die gespeicherten Zugänge bleiben erhalten; macOS fragt beim nächsten App-Start oder beim Speichern eines Zugangs erneut.";

    static KEY: Mutex<Option<Zeroizing<[u8; KEY_LEN]>>> = Mutex::new(None);
    /// Einmal abgelehnt: bis zum nächsten ausdrücklichen Speichern nicht erneut fragen, sonst
    /// erzeugt jede Statusabfrage und jeder Sync einen neuen Passwortdialog (ohne Team-ID fragt
    /// macOS nach jedem Update, lva#429).
    static DENIED: AtomicBool = AtomicBool::new(false);

    fn as_key(bytes: &[u8]) -> Result<Zeroizing<[u8; KEY_LEN]>, String> {
        let arr: [u8; KEY_LEN] = bytes
            .try_into()
            .map_err(|_| "Der Tresor-Schlüssel im Schlüsselbund ist beschädigt.".to_string())?;
        Ok(Zeroizing::new(arr))
    }

    fn read() -> Result<Option<Zeroizing<[u8; KEY_LEN]>>, String> {
        match security_framework::passwords::get_generic_password(SERVICE, ACCOUNT) {
            Ok(v) => {
                let v = Zeroizing::new(v);
                as_key(&v).map(Some)
            }
            Err(e) if e.code() == NOT_FOUND => Ok(None),
            Err(e) if e.code() == CANCELED || e.code() == AUTH_FAILED => {
                DENIED.store(true, Ordering::SeqCst);
                Err(DENIED_MSG.to_string())
            }
            Err(e) => Err(format!(
                "Der Schlüsselbund verweigert den Zugriff auf den Tresor (Zugriff in der Abfrage erlauben, Code {}).",
                e.code()
            )),
        }
    }

    /// Schlüssel holen; `create` legt ihn beim ersten Speichern an (nie beim Lesen).
    fn key(create: bool) -> Result<Option<Zeroizing<[u8; KEY_LEN]>>, String> {
        let mut slot = KEY.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(k) = slot.as_ref() {
            return Ok(Some(k.clone()));
        }
        // Tests nie gegen den echten Schlüsselbund (keine Abfrage, kein Eintrag): ein
        // Prozess-Schlüssel genügt, der Umschlag ist derselbe.
        if cfg!(test) {
            let k = sealed::new_key();
            *slot = Some(k.clone());
            return Ok(Some(k));
        }
        // Speichern ist eine ausdrückliche Handlung: dann darf macOS wieder fragen.
        if create {
            DENIED.store(false, Ordering::SeqCst);
        } else if DENIED.load(Ordering::SeqCst) {
            return Err(DENIED_MSG.to_string());
        }
        if let Some(k) = read()? {
            *slot = Some(k.clone());
            return Ok(Some(k));
        }
        if !create {
            return Ok(None);
        }
        let fresh = sealed::new_key();
        // Nur ANLEGEN, nie ersetzen: ein überschriebener Schlüssel machte alle abgelegten
        // Geheimnisse unlesbar. `set_generic_password` würde aktualisieren.
        let added = security_framework::os::macos::keychain::SecKeychain::default()
            .and_then(|kc| kc.add_generic_password(SERVICE, ACCOUNT, fresh.as_ref()));
        match added {
            Ok(()) => {}
            // Ein zweiter Prozess war schneller: dessen Schlüssel gilt.
            Err(e) if e.code() == DUPLICATE => {
                let k =
                    read()?.ok_or_else(|| "Der Tresor-Schlüssel ist nicht lesbar.".to_string())?;
                *slot = Some(k.clone());
                return Ok(Some(k));
            }
            Err(e) => {
                return Err(format!(
                    "Der Tresor-Schlüssel lässt sich nicht im Schlüsselbund ablegen (Code {}).",
                    e.code()
                ))
            }
        }
        *slot = Some(fresh.clone());
        Ok(Some(fresh))
    }

    pub fn protect(data: &[u8], entropy: &[u8]) -> Result<Vec<u8>, String> {
        let k = key(true)?.ok_or_else(|| "Der Tresor-Schlüssel fehlt.".to_string())?;
        sealed::seal(&k, data, entropy)
    }

    pub fn unprotect(blob: &[u8], entropy: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
        let k = key(false)?.ok_or_else(|| {
            "Das Geheimnis lässt sich nicht entschlüsseln (Tresor-Schlüssel fehlt im Schlüsselbund): Zugang neu eingeben."
                .to_string()
        })?;
        sealed::open(&k, blob, entropy)
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod dpapi {
    use zeroize::Zeroizing;

    const UNSUPPORTED: &str =
        "Geheimnisse werden nur unter Windows (DPAPI) und macOS (Schlüsselbund) verschlüsselt gespeichert.";

    pub fn protect(_data: &[u8], _entropy: &[u8]) -> Result<Vec<u8>, String> {
        Err(UNSUPPORTED.to_string())
    }

    pub fn unprotect(_blob: &[u8], _entropy: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
        Err(UNSUPPORTED.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    #[test]
    fn umschlag_bindet_an_namen_und_schluessel_und_erkennt_schaeden() {
        let key = super::sealed::new_key();
        let other = super::sealed::new_key();
        let blob = super::sealed::seal(&key, b"geheim", b"calendar-secret@1:a").unwrap();
        assert!(
            !blob.windows(6).any(|w| w == b"geheim"),
            "kein Klartext im Blob"
        );
        assert_eq!(
            super::sealed::open(&key, &blob, b"calendar-secret@1:a")
                .unwrap()
                .as_slice(),
            b"geheim"
        );
        assert!(
            super::sealed::open(&key, &blob, b"calendar-secret@1:b").is_err(),
            "anderer Name"
        );
        assert!(
            super::sealed::open(&other, &blob, b"calendar-secret@1:a").is_err(),
            "anderer Schlüssel"
        );
        let mut bad = blob.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(
            super::sealed::open(&key, &bad, b"calendar-secret@1:a").is_err(),
            "verändert"
        );
        assert!(super::sealed::open(&key, b"LVK1", b"x").is_err(), "zu kurz");
        let again = super::sealed::seal(&key, b"geheim", b"calendar-secret@1:a").unwrap();
        assert_ne!(blob, again, "frischer Nonce je Speichern");
    }

    const URL: &str =
        "https://outlook.office365.com/owa/calendar/aaaa-bbbb-cccc/SECRETKEY/reachcalendar.ics";

    fn tmp() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn dpapi_roundtrip() {
        let dir = tmp();
        put_in(dir.path(), "src-01", URL.as_bytes()).unwrap();
        let got = get_in(dir.path(), "src-01").unwrap().unwrap();
        assert_eq!(got.as_slice(), URL.as_bytes());

        // Auf dem Datentraeger steht kein Klartext, nicht einmal Teile der Adresse.
        let raw = std::fs::read(dir.path().join("src-01.bin")).unwrap();
        assert!(raw.starts_with(MAGIC));
        for needle in ["SECRETKEY", "outlook", "reachcalendar"] {
            assert!(
                !raw.windows(needle.len()).any(|w| w == needle.as_bytes()),
                "{needle} im Klartext gefunden"
            );
        }
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn overwrite_replaces_atomically_without_leftovers() {
        let dir = tmp();
        put_in(dir.path(), "src-01", b"https://a.example/1").unwrap();
        put_in(dir.path(), "src-01", b"https://a.example/2").unwrap();
        assert_eq!(
            get_in(dir.path(), "src-01").unwrap().unwrap().as_slice(),
            b"https://a.example/2"
        );
        let names: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["src-01.bin".to_string()], "kein .tmp-Rest");
    }

    #[test]
    fn a_missing_secret_is_none_not_an_error() {
        let dir = tmp();
        assert!(get_in(dir.path(), "nope").unwrap().is_none());
        // Auch im noch nicht angelegten Ordner.
        assert!(get_in(&dir.path().join("gibt-es-nicht"), "nope")
            .unwrap()
            .is_none());
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn a_damaged_blob_is_an_error_with_a_clear_message_and_no_panic() {
        let dir = tmp();
        put_in(dir.path(), "src-01", URL.as_bytes()).unwrap();
        let path = dir.path().join("src-01.bin");
        let mut raw = std::fs::read(&path).unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 0xFF;
        raw[MAGIC.len() + 40] ^= 0xFF;
        std::fs::write(&path, &raw).unwrap();
        let err = get_in(dir.path(), "src-01").unwrap_err();
        assert!(err.contains("neu eingeben"), "{err}");
        assert!(!err.contains("SECRETKEY"));

        // Abgeschnitten und ohne Kennung.
        std::fs::write(&path, &raw[..8]).unwrap();
        assert!(get_in(dir.path(), "src-01").is_err());
        std::fs::write(&path, b"kein Geheimnis").unwrap();
        assert!(get_in(dir.path(), "src-01")
            .unwrap_err()
            .contains("beschädigt"));
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn a_blob_is_bound_to_its_name() {
        let dir = tmp();
        put_in(dir.path(), "src-01", URL.as_bytes()).unwrap();
        std::fs::copy(dir.path().join("src-01.bin"), dir.path().join("src-02.bin")).unwrap();
        assert!(get_in(dir.path(), "src-02").is_err());
        assert!(get_in(dir.path(), "src-01").unwrap().is_some());
    }

    #[test]
    fn delete_is_idempotent() {
        let dir = tmp();
        std::fs::write(dir.path().join("src-01.bin"), b"x").unwrap();
        delete_in(dir.path(), "src-01");
        assert!(!dir.path().join("src-01.bin").exists());
        delete_in(dir.path(), "src-01");
        delete_in(dir.path(), "../src-01");
    }

    #[test]
    fn names_that_could_leave_the_folder_are_refused() {
        let dir = tmp();
        for bad in ["", "../x", "a/b", "a\\b", "a b", "a.b", &"x".repeat(65)] {
            assert!(put_in(dir.path(), bad, b"x").is_err(), "{bad:?}");
            assert!(get_in(dir.path(), bad).is_err(), "{bad:?}");
        }
        assert!(std::fs::read_dir(dir.path()).unwrap().next().is_none());
    }

    #[test]
    fn empty_and_oversized_secrets_are_refused_before_any_file_exists() {
        let dir = tmp();
        assert!(put_in(dir.path(), "src-01", b"").is_err());
        assert!(put_in(dir.path(), "src-01", &vec![b'x'; MAX_SECRET_BYTES + 1]).is_err());
        assert!(std::fs::read_dir(dir.path()).unwrap().next().is_none());
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn a_failed_write_leaves_no_temp_file_and_reports_an_error() {
        let dir = tmp();
        // Das Ziel ist ein nicht leerer Ordner: das Umbenennen muss scheitern.
        let target = dir.path().join("src-01.bin");
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("x"), b"x").unwrap();
        let err = put_in(dir.path(), "src-01", URL.as_bytes()).unwrap_err();
        assert!(err.contains("nicht speicherbar"), "{err}");
        assert!(!err.contains("SECRETKEY"));
        let leftovers: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    #[test]
    fn the_store_needs_init() {
        // Eigener Zustand: Andere Tests dürfen den globalen Speicher initialisieren.
        let dir = RwLock::new(None);
        assert!(current_dir_from(&dir).is_err());

        let path = PathBuf::from("secrets");
        *dir.write().unwrap() = Some(path.clone());
        assert_eq!(current_dir_from(&dir).unwrap(), path);
    }
}
