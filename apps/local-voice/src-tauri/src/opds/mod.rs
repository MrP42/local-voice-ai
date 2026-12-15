//! OPDS 1.2 (#1210). Freigabe und Pfad-Token gelten nur für diese Sitzung.
//! HTTP im vertrauenswürdigen LAN, keine Firewall-Änderung und kein Autostart.

mod catalog;
mod publications;
#[cfg(test)]
mod tests;

use crate::netz::proxy_auth::{konstant_gleich, lies_kopf};
use crate::projekte::{dienst::ProjektDienst, zustand::ProjekteZustand};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand::RngCore;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tauri::State;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, Mutex};
use tokio::task::JoinHandle;

#[derive(Default, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OpdsStatus {
    enabled: bool,
    /// Enthält das geheime Pfad-Token. Nur zum Kopieren und für den QR-Code.
    url: Option<String>,
    /// IDs der freigegebenen Suite-Projekte.
    collection_ids: Vec<String>,
    requests: u64,
    recent_ms: Vec<i64>,
}

#[derive(Clone)]
struct Share {
    projects: Arc<ProjektDienst>,
    data: PathBuf,
    ids: Vec<String>,
    #[cfg(test)]
    pause: Option<Arc<tokio::sync::Notify>>,
}

#[derive(Default)]
pub struct Opds(Option<Session>);

struct Session {
    share: Share,
    url: String,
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
    async fn active_ids(&self) -> Option<Vec<String>> {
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
        let audit = s.audit.lock().await;
        OpdsStatus {
            enabled: true,
            url: Some(s.url.clone()),
            collection_ids,
            requests: audit.count,
            recent_ms: audit.recent.clone(),
        }
    }

    async fn start(&mut self, listener: TcpListener, share: Share) -> Result<OpdsStatus, String> {
        let addr = listener.local_addr().map_err(|_| "opds.bind")?;
        let mut bytes = [0; 32];
        rand::rngs::OsRng
            .try_fill_bytes(&mut bytes)
            .map_err(|_| "opds.token")?;
        let url = format!("http://{addr}/{}/", URL_SAFE_NO_PAD.encode(bytes));
        self.run(listener, share, url, Arc::default());
        Ok(self.status().await)
    }

    fn run(&mut self, listener: TcpListener, share: Share, url: String, audit: Arc<Mutex<Audit>>) {
        let (stop, rx) = oneshot::channel();
        let task = tokio::spawn(serve(
            listener,
            share.clone(),
            url.clone(),
            audit.clone(),
            rx,
        ));
        self.0 = Some(Session {
            share,
            url,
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
            self.run(listener, s.share, s.url, s.audit);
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
    audit: Arc<Mutex<Audit>>,
    mut stop: oneshot::Receiver<()>,
) -> Option<TcpListener> {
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
            _ = serve_requests(&listener, &share, &url, &audit) => return None,
        }
    }
}

async fn serve_requests(
    listener: &TcpListener,
    share: &Share,
    url: &str,
    audit: &Mutex<Audit>,
) -> std::io::Result<()> {
    let SocketAddr::V4(addr) = listener.local_addr()? else {
        return Ok(());
    };
    let prefix = url
        .strip_prefix(&format!("http://{addr}/"))
        .ok_or(std::io::ErrorKind::InvalidInput)?;
    loop {
        let (mut stream, peer) = listener.accept().await?;
        let bits = interface_prefix(*addr.ip()).ok_or(std::io::ErrorKind::AddrNotAvailable)?;
        if !nearby(*addr.ip(), bits, peer.ip()) || stream.set_ttl(1).is_err() {
            continue;
        }
        let request = async {
            let head = lies_kopf(&mut stream).await?;
            let mut line = head.split("\r\n").next().unwrap_or_default().split(' ');
            let method = line.next().unwrap_or_default();
            let target = line.next().unwrap_or_default();
            let (token, route) = target
                .strip_prefix('/')
                .map(|s| s.split_once('/').unwrap_or((s, "")))
                .unwrap_or_default();
            if !konstant_gleich(token.as_bytes(), prefix.trim_end_matches('/').as_bytes()) {
                return send(&mut stream, "401 Unauthorized", "text/plain", &[], false).await;
            }
            if !matches!(method, "GET" | "HEAD")
                || !matches!(line.next(), Some("HTTP/1.0" | "HTTP/1.1"))
                || line.next().is_some()
            {
                return send(&mut stream, "400 Bad Request", "text/plain", &[], false).await;
            }
            let Some((kind, body)) = share.response(url, route).await else {
                return send(&mut stream, "404 Not Found", "text/plain", &[], false).await;
            };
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
    let headers = format!("HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n\r\n",body.len());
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
    let share = Share {
        projects: projects
            .dienste()
            .await
            .map_err(|_| "opds.unavailable")?
            .projekte
            .clone(),
        data: crate::commands::pages::data_root(&app).map_err(|_| "opds.unavailable")?,
        ids: collection_ids,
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
