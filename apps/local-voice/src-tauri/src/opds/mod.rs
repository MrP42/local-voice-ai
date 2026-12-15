//! OPDS 1.2 (#1210). Freigabe und Kennwort gelten nur für diese Sitzung.
//! HTTP im vertrauenswürdigen LAN, keine Firewall-Änderung und kein Autostart.
//! Anmeldung per HTTP Basic: das Kennwort steht weder in der Adresse noch in
//! Katalog-Links. Ohne TLS ist es im LAN mitlesbar; die Oberfläche sagt das.

mod catalog;
mod publications;
#[cfg(test)]
mod tests;

use crate::netz::proxy_auth::{konstant_gleich, lies_kopf};
use crate::projekte::{dienst::ProjektDienst, zustand::ProjekteZustand};
use base64::{engine::general_purpose::STANDARD, Engine};
use rand::RngCore;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::State;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, Mutex, Semaphore};
use tokio::task::JoinHandle;

#[derive(Default, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OpdsStatus {
    enabled: bool,
    /// Katalogadresse ohne Geheimnis.
    url: Option<String>,
    /// Benutzername für die HTTP-Basic-Anmeldung.
    user: Option<String>,
    /// Aktuelles Kennwort. Nur zum Abtippen im Lesegerät.
    password: Option<String>,
    /// Zeitpunkt (ms seit 1970), ab dem ein neues Kennwort gilt.
    password_expires_ms: Option<i64>,
    /// IDs der freigegebenen Suite-Projekte.
    collection_ids: Vec<String>,
    requests: u64,
    recent_ms: Vec<i64>,
}

/// Liefert aktives Profil und Sitzungsrevision. Die Freigabe endet, sobald
/// sich der Wert ändert.
type ProfileProbe = Arc<dyn Fn() -> Option<String> + Send + Sync>;

#[derive(Clone)]
struct Share {
    projects: Arc<ProjektDienst>,
    data: PathBuf,
    ids: Vec<String>,
    /// Profil beim Einschalten und die Abfrage des aktuellen Profils.
    profile: Option<(String, ProfileProbe)>,
    /// Höchstens eine blockierende Katalog- oder EPUB-Erzeugung zur Zeit,
    /// auch wenn ein abgebrochener Abruf noch ausläuft.
    jobs: Arc<Semaphore>,
    #[cfg(test)]
    pause: Option<Arc<tokio::sync::Notify>>,
}

/// Setzt beim Verwerfen des Abrufs (Zeitlimit, Ausschalten) das Abbruchsignal.
struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

const USER: &str = "lesen";
/// Ohne Verwechslungszeichen (0/O, 1/l/I), gut auf E-Readern abzutippen.
const ALPHABET: &[u8] = b"abcdefghijkmnpqrstuvwxyz23456789";

/// 20 Zeichen aus 32 = 100 Bit, in Vierergruppen.
fn password() -> Result<String, String> {
    let mut bytes = [0u8; 20];
    rand::rngs::OsRng
        .try_fill_bytes(&mut bytes)
        .map_err(|_| "opds.token")?;
    let chars: Vec<char> = bytes
        .iter()
        .map(|b| char::from(ALPHABET[usize::from(*b) % ALPHABET.len()]))
        .collect();
    Ok(chars
        .chunks(4)
        .map(|c| c.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join("-"))
}

fn basic(password: &str) -> String {
    STANDARD.encode(format!("{USER}:{password}"))
}

/// Klartext-HTTP im eigenen LAN ist eine bewusste Ausnahme (Entscheidung
/// zu PR #1224: viele E-Reader scheitern an selbstsignierten Zertifikaten).
/// Ausgleich: das Kennwort gilt höchstens eine Stunde und wird dann neu
/// erzeugt; ein mitgelesenes Kennwort verfällt damit von selbst.
pub(super) const PASSWORD_TTL: Duration = Duration::from_secs(60 * 60);

struct Credential {
    password: String,
    expected: String,
    issued: Instant,
    issued_ms: i64,
}

impl Credential {
    fn new(now: Instant) -> Result<Self, String> {
        let password = password()?;
        Ok(Self {
            expected: basic(&password),
            password,
            issued: now,
            issued_ms: chrono::Utc::now().timestamp_millis(),
        })
    }

    /// Rotiert nach Ablauf. Schlägt die Erzeugung fehl, gilt kein Kennwort.
    fn current(&mut self, now: Instant) -> Option<&Self> {
        if now.duration_since(self.issued) >= PASSWORD_TTL {
            *self = Self::new(now).ok()?;
        }
        Some(self)
    }

    fn expires_ms(&self) -> i64 {
        self.issued_ms + PASSWORD_TTL.as_millis() as i64
    }
}

type SharedCredential = Arc<std::sync::Mutex<Credential>>;

/// Eine Erzeugung zur Zeit über alle Freigaben hinweg: auch ein nach dem
/// Ausschalten noch auslaufender Export blockiert eine neue Freigabe.
static JOBS: std::sync::LazyLock<Arc<Semaphore>> =
    std::sync::LazyLock::new(|| Arc::new(Semaphore::new(1)));

/// Genau ein `Authorization: Basic …`-Feld mit dem erwarteten Wert.
fn authorized(head: &str, expected: &str) -> bool {
    let mut values = head.split("\r\n").skip(1).filter_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("authorization")
            .then_some(value.trim())
    });
    let Some(value) = values.next() else {
        return false;
    };
    let Some((scheme, token)) = value.split_once(' ') else {
        return false;
    };
    values.next().is_none()
        && scheme.eq_ignore_ascii_case("Basic")
        && konstant_gleich(token.trim().as_bytes(), expected.as_bytes())
}

/// Drosselung je Minute: Abrufe, ausgelieferte Bytes und Fehlanmeldungen.
const MAX_REQUESTS: u32 = 120;
const MAX_BYTES: u64 = 512 * 1024 * 1024;
const MAX_FAILURES: u32 = 10;
const WINDOW: Duration = Duration::from_secs(60);

struct Limiter {
    start: Instant,
    requests: u32,
    bytes: u64,
    failures: u32,
}

impl Limiter {
    fn new() -> Self {
        Self {
            start: Instant::now(),
            requests: 0,
            bytes: 0,
            failures: 0,
        }
    }

    fn roll(&mut self, now: Instant) {
        if now.duration_since(self.start) >= WINDOW {
            *self = Self {
                start: now,
                ..Self::new()
            };
        }
    }

    /// Nimmt einen Abruf an oder verlangt eine Pause.
    fn admit(&mut self, now: Instant) -> bool {
        self.roll(now);
        if self.requests >= MAX_REQUESTS || self.bytes >= MAX_BYTES || self.failures >= MAX_FAILURES
        {
            return false;
        }
        self.requests += 1;
        true
    }
}

#[derive(Default)]
pub struct Opds(Option<Session>);

struct Session {
    share: Share,
    url: String,
    credential: SharedCredential,
    stop: oneshot::Sender<()>,
    task: JoinHandle<Option<TcpListener>>,
    audit: Arc<Mutex<Audit>>,
}

#[derive(Default)]
struct Audit {
    count: u64,
    recent: Vec<i64>,
}

fn lan_address(address: &str) -> Result<Ipv4Addr, String> {
    address
        .parse::<Ipv4Addr>()
        .ok()
        .filter(Ipv4Addr::is_private)
        .ok_or_else(|| "opds.invalid_address".into())
}

fn interface_prefix(local: Ipv4Addr) -> Option<u8> {
    #[cfg(test)]
    if local.is_loopback() {
        return Some(8);
    }
    let interfaces = sysinfo::Networks::new_with_refreshed_list();
    unique_prefix(
        local,
        interfaces
            .iter()
            .flat_map(|(_, interface)| interface.ip_networks()),
    )
}

fn unique_prefix<'a>(
    local: Ipv4Addr,
    networks: impl Iterator<Item = &'a sysinfo::IpNetwork>,
) -> Option<u8> {
    let mut matches = networks.filter(|network| network.addr == IpAddr::V4(local));
    let prefix = matches.next()?.prefix;
    (matches.next().is_none() && (1..=32).contains(&prefix)).then_some(prefix)
}

fn nearby(local: Ipv4Addr, prefix: u8, peer: IpAddr) -> bool {
    let IpAddr::V4(ip) = peer else { return false };
    (1..=32).contains(&prefix)
        && (ip.is_private() || local.is_loopback() && ip.is_loopback())
        && (u32::from(local) ^ u32::from(ip)).leading_zeros() >= u32::from(prefix)
}

impl Share {
    async fn same_profile(&self) -> bool {
        let Some((id, probe)) = self.profile.clone() else {
            return true;
        };
        tokio::task::spawn_blocking(move || probe().is_some_and(|now| now == id))
            .await
            .unwrap_or(false)
    }

    async fn active_ids(&self) -> Option<Vec<String>> {
        if !self.same_profile().await {
            return None;
        }
        let active = self
            .projects
            .verzeichnis()
            .projekte_auflisten(&crate::projekte::lokaler_principal(), false)
            .await
            .ok()?;
        let ids: Vec<_> = self
            .ids
            .iter()
            .filter(|id| active.iter().any(|project| &project.id == *id))
            .cloned()
            .collect();
        (!ids.is_empty()).then_some(ids)
    }
}

impl Opds {
    async fn status(&mut self) -> OpdsStatus {
        let Some(s) = self.0.as_ref().filter(|s| !s.task.is_finished()) else {
            return OpdsStatus::default();
        };
        let Some(collection_ids) = s.share.active_ids().await else {
            self.disable().await;
            return OpdsStatus::default();
        };
        let credential = {
            let mut c = s.credential.lock().unwrap_or_else(|e| e.into_inner());
            c.current(Instant::now())
                .map(|c| (c.password.clone(), c.expires_ms()))
        };
        let Some((password, expires)) = credential else {
            self.disable().await;
            return OpdsStatus::default();
        };
        let audit = s.audit.lock().await;
        OpdsStatus {
            enabled: true,
            url: Some(s.url.clone()),
            user: Some(USER.into()),
            password: Some(password),
            password_expires_ms: Some(expires),
            collection_ids,
            requests: audit.count,
            recent_ms: audit.recent.clone(),
        }
    }

    async fn start(&mut self, listener: TcpListener, share: Share) -> Result<OpdsStatus, String> {
        let addr = listener.local_addr().map_err(|_| "opds.bind")?;
        let url = format!("http://{addr}/opds/");
        let credential = Arc::new(std::sync::Mutex::new(Credential::new(Instant::now())?));
        self.run(listener, share, url, credential, Arc::default());
        Ok(self.status().await)
    }

    fn run(
        &mut self,
        listener: TcpListener,
        share: Share,
        url: String,
        credential: SharedCredential,
        audit: Arc<Mutex<Audit>>,
    ) {
        let (stop, rx) = oneshot::channel();
        let task = tokio::spawn(serve(
            listener,
            share.clone(),
            url.clone(),
            credential.clone(),
            audit.clone(),
            rx,
        ));
        self.0 = Some(Session {
            share,
            url,
            credential,
            stop,
            task,
            audit,
        });
    }

    async fn disable(&mut self) {
        if let Some(session) = self.0.take() {
            let _ = session.stop.send(());
            // Erst nach Ende des laufenden Abrufs und Schließen des Listeners zurückkehren.
            drop(session.task.await);
        }
    }

    async fn set_collections(&mut self, ids: Vec<String>) -> Result<OpdsStatus, String> {
        if ids.is_empty() {
            self.disable().await;
        } else {
            let mut s = self.0.take().ok_or("opds.disabled")?;
            let _ = s.stop.send(());
            let listener = s.task.await.ok().flatten().ok_or("opds.stopped")?;
            s.share.ids = ids;
            s.share
                .collections()
                .await
                .ok_or("opds.invalid_collections")?;
            self.run(listener, s.share, s.url, s.credential, s.audit);
        }
        Ok(self.status().await)
    }
}

// Eine Verbindung zur Zeit begrenzt Speicher und Parallelität der EPUB-Erzeugung.
// Der Abbruch verwirft auch die aktuelle Verbindung, einschließlich laufender Downloads.
async fn serve(
    listener: TcpListener,
    mut share: Share,
    url: String,
    credential: SharedCredential,
    audit: Arc<Mutex<Audit>>,
    mut stop: oneshot::Receiver<()>,
) -> Option<TcpListener> {
    let limiter = Mutex::new(Limiter::new());
    // Vor der Prüfung abonnieren, damit auch ein Widerruf beim Start ankommt.
    let mut changes = share.projects.widerrufe();
    loop {
        share.ids = share.active_ids().await?;
        let revoked = async {
            // Bei Überlauf ebenfalls abbrechen und die Freigabe neu prüfen.
            while let Ok(id) = changes.recv().await {
                if id == "*" || share.ids.contains(&id) {
                    break;
                }
            }
        };
        tokio::select! {
            biased;
            _ = &mut stop => return Some(listener),
            _ = revoked => {},
            _ = serve_requests(&listener, &share, &url, &credential, &audit, &limiter) => return None,
        }
    }
}

async fn serve_requests(
    listener: &TcpListener,
    share: &Share,
    url: &str,
    credential: &std::sync::Mutex<Credential>,
    audit: &Mutex<Audit>,
    limiter: &Mutex<Limiter>,
) -> std::io::Result<()> {
    let SocketAddr::V4(addr) = listener.local_addr()? else {
        return Ok(());
    };
    let prefix = url
        .strip_prefix(&format!("http://{addr}"))
        .ok_or(std::io::ErrorKind::InvalidInput)?;
    loop {
        let (mut stream, peer) = listener.accept().await?;
        let bits = interface_prefix(*addr.ip()).ok_or(std::io::ErrorKind::AddrNotAvailable)?;
        if !nearby(*addr.ip(), bits, peer.ip()) || stream.set_ttl(1).is_err() {
            continue;
        }
        // Ein Profilwechsel beendet die Freigabe, auch wenn eine andere
        // Suite-App das Profil umgeschaltet hat.
        if !share.same_profile().await {
            return Ok(());
        }
        let request = async {
            let head = lies_kopf(&mut stream).await?;
            // Erst nach dem Kopf antworten, sonst verwirft der Client die Antwort.
            if !limiter.lock().await.admit(Instant::now()) {
                return send(
                    &mut stream,
                    "429 Too Many Requests",
                    "text/plain",
                    &[],
                    false,
                )
                .await;
            }
            let expected = credential
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .current(Instant::now())
                .map(|c| c.expected.clone())
                .unwrap_or_default();
            if expected.is_empty() || !authorized(&head, &expected) {
                limiter.lock().await.failures += 1;
                return send(&mut stream, "401 Unauthorized", "text/plain", &[], false).await;
            }
            let mut line = head.split("\r\n").next().unwrap_or_default().split(' ');
            let method = line.next().unwrap_or_default();
            let target = line.next().unwrap_or_default();
            let Some(route) = target
                .strip_prefix(prefix)
                .or_else(|| (target == prefix.trim_end_matches('/')).then_some(""))
            else {
                return send(&mut stream, "404 Not Found", "text/plain", &[], false).await;
            };
            if !matches!(method, "GET" | "HEAD")
                || !matches!(line.next(), Some("HTTP/1.0" | "HTTP/1.1"))
                || line.next().is_some()
            {
                return send(&mut stream, "400 Bad Request", "text/plain", &[], false).await;
            }
            let Some((kind, body)) = share.response(url, route).await else {
                return send(&mut stream, "404 Not Found", "text/plain", &[], false).await;
            };
            {
                // Budget vor dem Senden belasten: eine Antwort über dem
                // Restbudget der Minute geht gar nicht erst hinaus.
                let mut limit = limiter.lock().await;
                if limit.bytes.saturating_add(body.len() as u64) > MAX_BYTES {
                    drop(limit);
                    return send(
                        &mut stream,
                        "429 Too Many Requests",
                        "text/plain",
                        &[],
                        false,
                    )
                    .await;
                }
                limit.bytes += body.len() as u64;
            }
            send(&mut stream, "200 OK", kind, &body, method == "HEAD").await?;
            let mut log = audit.lock().await;
            log.count += 1;
            log.recent.insert(0, chrono::Utc::now().timestamp_millis());
            log.recent.truncate(20);
            Ok(())
        };
        let _ = tokio::time::timeout(Duration::from_secs(60), request).await;
    }
}

async fn send(
    stream: &mut TcpStream,
    status: &str,
    kind: &str,
    body: &[u8],
    head: bool,
) -> std::io::Result<()> {
    let extra = match status.split(' ').next() {
        Some("401") => "WWW-Authenticate: Basic realm=\"Local Voice AI\", charset=\"UTF-8\"\r\n",
        Some("429") => "Retry-After: 60\r\n",
        _ => "",
    };
    let headers = format!("HTTP/1.1 {status}\r\nConnection: close\r\n{extra}Content-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n\r\n",body.len());
    stream.write_all(headers.as_bytes()).await?;
    if !head {
        stream.write_all(body).await?;
    }
    Ok(())
}

/// Private IPv4-Adressen dieses Rechners mit eindeutigem Netzpräfix (Auswahl in der Oberfläche).
fn private_addresses<'a>(
    networks: impl Iterator<Item = &'a sysinfo::IpNetwork> + Clone,
) -> Vec<String> {
    let mut out: Vec<String> = networks
        .clone()
        .filter_map(|n| match n.addr {
            IpAddr::V4(ip) if ip.is_private() && unique_prefix(ip, networks.clone()).is_some() => {
                Some(ip.to_string())
            }
            _ => None,
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

#[tauri::command]
#[specta::specta]
pub async fn opds_addresses() -> Result<Vec<String>, String> {
    let interfaces = sysinfo::Networks::new_with_refreshed_list();
    Ok(private_addresses(
        interfaces.iter().flat_map(|(_, i)| i.ip_networks()),
    ))
}

/// Nach einem Profilwechsel in dieser App sofort prüfen; die Freigabe endet,
/// wenn das aktive Profil nicht mehr das beim Einschalten ist.
pub(crate) async fn profil_gewechselt(app: &tauri::AppHandle) {
    use tauri::Manager;
    if let Some(state) = app.try_state::<Mutex<Opds>>() {
        state.lock().await.status().await;
    }
}

#[tauri::command]
#[specta::specta]
pub async fn opds_status(state: State<'_, Mutex<Opds>>) -> Result<OpdsStatus, String> {
    Ok(state.lock().await.status().await)
}

#[tauri::command]
#[specta::specta]
pub async fn opds_enable(
    app: tauri::AppHandle,
    state: State<'_, Mutex<Opds>>,
    projects: State<'_, ProjekteZustand>,
    address: String,
    collection_ids: Vec<String>,
) -> Result<OpdsStatus, String> {
    let mut service = state.lock().await;
    service.disable().await;
    let ip = lan_address(&address)?;
    interface_prefix(ip).ok_or("opds.invalid_address")?;
    let probe: ProfileProbe = {
        let app = app.clone();
        Arc::new(move || crate::konto::profil_sitzung(&app))
    };
    let profile = {
        let probe = probe.clone();
        // Ohne lesbares Profil keine Freigabe (fail closed).
        tokio::task::spawn_blocking(move || probe())
            .await
            .ok()
            .flatten()
            .ok_or("opds.unavailable")?
    };
    let share = Share {
        projects: projects
            .dienste()
            .await
            .map_err(|_| "opds.unavailable")?
            .projekte
            .clone(),
        data: crate::commands::pages::data_root(&app).map_err(|_| "opds.unavailable")?,
        ids: collection_ids,
        profile: Some((profile, probe)),
        jobs: JOBS.clone(),
        #[cfg(test)]
        pause: None,
    };
    share
        .collections()
        .await
        .ok_or("opds.invalid_collections")?;
    let listener = TcpListener::bind((ip, 0)).await.map_err(|_| "opds.bind")?;
    // Auch bei kleineren Subnetzen keine Antworten über Router hinaus.
    listener.set_ttl(1).map_err(|_| "opds.bind")?;
    service.start(listener, share).await
}

#[tauri::command]
#[specta::specta]
pub async fn opds_disable(state: State<'_, Mutex<Opds>>) -> Result<OpdsStatus, String> {
    state.lock().await.disable().await;
    Ok(OpdsStatus::default())
}

#[tauri::command]
#[specta::specta]
pub async fn opds_set_collections(
    state: State<'_, Mutex<Opds>>,
    collection_ids: Vec<String>,
) -> Result<OpdsStatus, String> {
    state.lock().await.set_collections(collection_ids).await
}
