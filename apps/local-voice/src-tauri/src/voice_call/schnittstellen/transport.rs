//! Direkte DNS-, TCP/TLS- und HTTP/1.1-Adapter ohne Proxy oder Verbindungszustand
//! zwischen Aufrufen. TLS prueft Zertifikat und urspruenglichen Hostnamen.
use std::io::{self, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc::{self, Receiver, RecvTimeoutError, Sender},
    Arc, Mutex,
};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::anbindung::{
    Antwort, Lauf, Namensaufloesung, Verbindung, Verbindungsaufbau, Ziel, MAX_ANTWORT_BYTES,
};
use super::http1::{baue_anfragebytes, lies_antwort_gezaehlt, Rohantwort};
use super::kodierung::Wert;

/// Zaehlt jedes vom Strom angenommene Teilstueck unmittelbar.
pub(crate) fn schreibe_gezaehlt(
    ziel: &mut impl Write,
    mut bytes: &[u8],
    zaehler: &AtomicUsize,
) -> io::Result<()> {
    while !bytes.is_empty() {
        match ziel.write(bytes) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => {
                zaehler.fetch_add(n, Ordering::SeqCst);
                bytes = &bytes[n..];
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

static HINTERGRUND_ANZAHL: AtomicUsize = AtomicUsize::new(0);

#[cfg(test)]
pub(super) static HINTERGRUND_TEST_MUTEX: Mutex<()> = Mutex::new(());

#[cfg(test)]
pub(super) fn hintergrund_anzahl() -> usize {
    HINTERGRUND_ANZAHL.load(Ordering::SeqCst)
}

#[cfg(test)]
pub(super) fn hintergrund_test_sperre() -> std::sync::MutexGuard<'static, ()> {
    // Ein fehlgeschlagener Test darf die uebrigen nicht ueber eine vergiftete Sperre mitreissen.
    let sperre = HINTERGRUND_TEST_MUTEX
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let ende = Instant::now() + Duration::from_secs(30);
    while hintergrund_anzahl() != 0 && Instant::now() < ende {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(hintergrund_anzahl(), 0);
    sperre
}

struct Hintergrundwache;

impl Hintergrundwache {
    fn neu() -> Result<Self, &'static str> {
        HINTERGRUND_ANZAHL
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |anzahl| {
                (anzahl < 16).then_some(anzahl + 1)
            })
            .map(|_| Self)
            .map_err(|_| "netzfehler")
    }
}

impl Drop for Hintergrundwache {
    fn drop(&mut self) {
        HINTERGRUND_ANZAHL.fetch_sub(1, Ordering::SeqCst);
    }
}

#[cfg(test)]
type NotbremsenProtokoll = Arc<dyn Fn(&str) + Send + Sync>;

#[cfg(test)]
std::thread_local! {
    static NOTBREMSEN_PROTOKOLL: std::cell::RefCell<Option<NotbremsenProtokoll>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(super) fn mit_notbremsen_protokoll_fuer_test<T>(
    protokoll: NotbremsenProtokoll,
    f: impl FnOnce() -> T,
) -> T {
    struct Wiederherstellen(Option<NotbremsenProtokoll>);
    impl Drop for Wiederherstellen {
        fn drop(&mut self) {
            NOTBREMSEN_PROTOKOLL.with(|p| p.replace(self.0.take()));
        }
    }
    let _schutz = Wiederherstellen(NOTBREMSEN_PROTOKOLL.with(|p| p.replace(Some(protokoll))));
    f()
}

#[derive(Default)]
struct Notbremse {
    halt: AtomicBool,
    socket: Mutex<Option<TcpStream>>,
    threads: Mutex<Vec<JoinHandle<()>>>,
    wartefrist: Mutex<Option<Instant>>,
    frist_gemeldet: AtomicBool,
    #[cfg(test)]
    protokoll: Option<NotbremsenProtokoll>,
    #[cfg(test)]
    shutdown_not_connected: AtomicBool,
}

const STOPP_WARTEZEIT: Duration = Duration::from_secs(2);

fn protokolliere_shutdown(ergebnis: io::Result<()>) {
    if let Err(fehler) = ergebnis {
        log::warn!("schnittstellen: shutdown fehlerart={:?}", fehler.kind());
    }
}

impl Notbremse {
    #[cfg(test)]
    fn protokolliere_ports(&self, punkt: &str, socket: &TcpStream) {
        if let Some(protokoll) = &self.protokoll {
            protokoll(&format!(
                "{punkt}: local_addr-Port={:?}, peer_addr-Port={:?}",
                socket.local_addr().map(|a| a.port()).map_err(|e| e.kind()),
                socket.peer_addr().map(|a| a.port()).map_err(|e| e.kind())
            ));
        }
    }

    fn ausloesen(&self) {
        self.halt.store(true, Ordering::SeqCst);
        // Auch bei WSAENOTCONN den Klon freigeben: sonst haelt er nach dem
        // Ende des Originalbesitzers die Verbindung weiter offen.
        if let Some(socket) = self.socket.lock().unwrap().take() {
            #[cfg(test)]
            self.protokolliere_ports("ausloesen()/shutdown TCP-Klon", &socket);
            #[cfg(test)]
            let ergebnis: io::Result<()> = if self.shutdown_not_connected.load(Ordering::SeqCst) {
                Err(io::ErrorKind::NotConnected.into())
            } else {
                socket.shutdown(Shutdown::Both)
            };
            #[cfg(not(test))]
            let ergebnis = socket.shutdown(Shutdown::Both);
            #[cfg(test)]
            if let Some(protokoll) = &self.protokoll {
                protokoll(&format!(
                    "ausloesen()/shutdown Ergebnis: {:?}",
                    ergebnis.as_ref().map_err(|e| (e.kind(), e.raw_os_error()))
                ));
            }
            protokolliere_shutdown(ergebnis);
        } else {
            #[cfg(test)]
            if let Some(protokoll) = &self.protokoll {
                protokoll("ausloesen()/shutdown: kein TCP-Klon registriert");
            }
        }
    }

    fn stoppen(&self) {
        let beginn = Instant::now();
        #[cfg(test)]
        if let Some(protokoll) = &self.protokoll {
            protokoll("stoppen() aufgerufen; Hintergrund-Warten Start (Frist 2 s, kein blockierender Join)");
        }
        self.ausloesen();
        #[cfg(test)]
        if let Some(protokoll) = &self.protokoll {
            protokoll("stoppen(): ausloesen()/shutdown zurueck");
        }
        // Auch ein beim fehlgeschlagenen Ergebnisversand zerstoertes HttpVerbindung
        // kann hier landen. Kein Hintergrundthread wartet auf sich oder seine Kollegen.
        let selbst = std::thread::current().id();
        if self
            .threads
            .lock()
            .unwrap()
            .iter()
            .any(|t| t.thread().id() == selbst)
        {
            #[cfg(test)]
            if let Some(protokoll) = &self.protokoll {
                protokoll(&format!(
                    "Hintergrund-Warten Ende: eigener Thread, Dauer {:?}",
                    beginn.elapsed()
                ));
            }
            return;
        }
        // antwort() und der anschliessende Drop teilen sich dieselbe Frist.
        let ende = *self
            .wartefrist
            .lock()
            .unwrap()
            .get_or_insert(beginn + STOPP_WARTEZEIT);
        loop {
            if self.threads.lock().unwrap().iter().all(JoinHandle::is_finished) {
                #[cfg(test)]
                if let Some(protokoll) = &self.protokoll {
                    protokoll(&format!(
                        "Hintergrund-Warten Ende: alle beendet, Dauer {:?}",
                        beginn.elapsed()
                    ));
                }
                return;
            }
            let Some(rest) = ende.checked_duration_since(Instant::now()) else {
                #[cfg(test)]
                if let Some(protokoll) = &self.protokoll {
                    protokoll(&format!(
                        "Hintergrund-Warten Ende: Fristablauf, Dauer {:?}",
                        beginn.elapsed()
                    ));
                }
                if !self.frist_gemeldet.swap(true, Ordering::SeqCst) {
                    log::warn!("schnittstellen: hintergrund_zeitlimit");
                }
                return;
            };
            // Keine Sperre waehrend des Wartens; insbesondere kann der Aufbau-Thread
            // noch den Versandthread eintragen, bevor er selbst endet.
            std::thread::sleep(rest.min(Duration::from_millis(2)));
        }
    }
}

/// Wartet abbrechbar auf blockierende Systemaufrufe. Bei Abbruch oder Fristende
/// bleibt der Thread bis zum Ende seines Systemaufrufs zurueck; sein Ergebnis
/// wird verworfen. Insbesondere laesst sich getaddrinfo nicht unterbrechen.
fn im_hintergrund<T: Send + 'static>(
    lauf: &Lauf,
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, &'static str> {
    im_hintergrund_mit_bremse(lauf, None, f)
}

fn im_hintergrund_mit_bremse<T: Send + 'static>(
    lauf: &Lauf,
    bremse: Option<&Notbremse>,
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, &'static str> {
    lauf.pruefen()?;
    let wache = Hintergrundwache::neu()?;
    let (tx, rx) = mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("lva-schnittstelle".into())
        .spawn(move || {
            let _wache = wache;
            let _ = tx.send(f());
        })
        .map_err(|_| "netzfehler")?;
    if let Some(bremse) = bremse {
        bremse.threads.lock().unwrap().push(thread);
    }
    loop {
        lauf.pruefen()?;
        let rest = lauf.rest().ok_or("zeitlimit")?;
        match rx.recv_timeout(rest.min(Duration::from_millis(20))) {
            Ok(v) => return Ok(v),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err("netzfehler"),
        }
    }
}

fn restzeit(ende: Instant) -> Result<Duration, &'static str> {
    ende.checked_duration_since(Instant::now())
        .filter(|rest| !rest.is_zero())
        .ok_or("zeitlimit")
}

fn netzfehler(ende: Instant) -> &'static str {
    if restzeit(ende).is_err() {
        "zeitlimit"
    } else {
        "netzfehler"
    }
}

/// Liefert alle Adressen aus genau einem lokalen Aufloesungsvorgang.
#[derive(Default, Clone, Copy)]
pub struct SystemDns;

impl Namensaufloesung for SystemDns {
    fn aufloesen(&mut self, host: &str, lauf: &Lauf) -> Result<Vec<String>, &'static str> {
        lauf.pruefen()?;
        if host.eq_ignore_ascii_case("localhost") {
            return Ok(vec!["127.0.0.1".into(), "::1".into()]);
        }
        let host = host.to_owned();
        im_hintergrund(lauf, move || {
            let adressen = (host.as_str(), 0u16)
                .to_socket_addrs()
                .map_err(|_| "netzfehler")?;
            let mut ips = Vec::new();
            for adresse in adressen {
                let ip = adresse.ip().to_string();
                if !ips.contains(&ip) {
                    ips.push(ip);
                }
            }
            Ok(ips)
        })?
    }
}

struct KlarStrom {
    socket: TcpStream,
    ende: Instant,
    bremse: Arc<Notbremse>,
}

impl KlarStrom {
    fn neu(socket: TcpStream, ende: Instant, bremse: Arc<Notbremse>) -> io::Result<Self> {
        socket.set_nonblocking(true)?;
        Ok(Self {
            socket,
            ende,
            bremse,
        })
    }

    fn ausfuehren<T>(&mut self, mut io: impl FnMut(&mut TcpStream) -> io::Result<T>) -> io::Result<T> {
        loop {
            if self.bremse.halt.load(Ordering::SeqCst) {
                return Err(io::ErrorKind::ConnectionAborted.into());
            }
            let rest = self
                .ende
                .checked_duration_since(Instant::now())
                .filter(|rest| !rest.is_zero())
                .ok_or(io::ErrorKind::TimedOut)?;
            match io(&mut self.socket) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    std::thread::sleep(rest.min(Duration::from_millis(20)));
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                ergebnis => return ergebnis,
            }
        }
    }
}

enum Strom {
    Klar(KlarStrom),
    Tls(Box<native_tls::TlsStream<TcpStream>>),
}

impl Strom {
    fn tcp(&self) -> &TcpStream {
        match self {
            Self::Klar(strom) => &strom.socket,
            Self::Tls(strom) => strom.get_ref(),
        }
    }
}

impl Read for Strom {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Klar(strom) => strom.ausfuehren(|socket| socket.read(bytes)),
            Self::Tls(strom) => strom.read(bytes),
        }
    }
}

impl Write for Strom {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self {
            Self::Klar(strom) => strom.ausfuehren(|socket| socket.write(bytes)),
            Self::Tls(strom) => strom.write(bytes),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Klar(strom) => strom.ausfuehren(Write::flush),
            Self::Tls(strom) => strom.flush(),
        }
    }
}

/// Verbindet ausschliesslich zur geprueften IP, TLS verwendet den Zielhost.
#[derive(Default, Clone, Copy)]
pub struct TcpTlsAufbau;

fn verbinde_tls(
    stream: TcpStream,
    host: &str,
    ende: Instant,
    bremse: &Notbremse,
) -> Result<native_tls::TlsStream<TcpStream>, &'static str> {
    let connector = native_tls::TlsConnector::builder()
        .min_protocol_version(Some(native_tls::Protocol::Tlsv12))
        .build()
        .map_err(|_| netzfehler(ende))?;
    // Nicht auf shutdown eines Windows-Klons angewiesen sein: bei WouldBlock
    // behalten wir den Handshake und pruefen Abbruch/Frist vor dem Fortsetzen.
    stream
        .set_nonblocking(true)
        .map_err(|_| netzfehler(ende))?;
    let mut ergebnis = connector.connect(host, stream);
    loop {
        if bremse.halt.load(Ordering::SeqCst) {
            return Err("abgebrochen");
        }
        let rest = restzeit(ende)?;
        match ergebnis {
            Ok(tls) => {
                tls.get_ref()
                    .set_nonblocking(false)
                    .map_err(|_| netzfehler(ende))?;
                return Ok(tls);
            }
            Err(native_tls::HandshakeError::WouldBlock(handshake)) => {
                std::thread::sleep(rest.min(Duration::from_millis(20)));
                ergebnis = handshake.handshake();
            }
            Err(native_tls::HandshakeError::Failure(_)) => return Err(netzfehler(ende)),
        }
    }
}

impl Verbindungsaufbau for TcpTlsAufbau {
    type Verbunden = HttpVerbindung;

    fn verbinden(
        &mut self,
        ziel: &Ziel,
        ip: IpAddr,
        lauf: &Lauf,
    ) -> Result<Self::Verbunden, &'static str> {
        let ziel = ziel.clone();
        let ende = lauf.ende();
        let bremse = Arc::new(Notbremse {
            #[cfg(test)]
            protokoll: NOTBREMSEN_PROTOKOLL.with(|p| p.borrow().clone()),
            ..Notbremse::default()
        });
        let hintergrund = Arc::clone(&bremse);
        let ergebnis = im_hintergrund_mit_bremse(lauf, Some(&bremse), move || {
            let rest = restzeit(ende)?;
            let stream = TcpStream::connect_timeout(&SocketAddr::new(ip, ziel.port), rest)
                .map_err(|_| netzfehler(ende))?;
            if hintergrund.halt.load(Ordering::SeqCst) {
                return Err("abgebrochen");
            }
            stream.set_nodelay(true).map_err(|_| netzfehler(ende))?;
            let rest = restzeit(ende)?.max(Duration::from_millis(1));
            stream
                .set_read_timeout(Some(rest))
                .map_err(|_| netzfehler(ende))?;
            stream
                .set_write_timeout(Some(rest))
                .map_err(|_| netzfehler(ende))?;
            let strom = if ziel.tls {
                let tls = verbinde_tls(stream, &ziel.host, ende, &hintergrund)?;
                Strom::Tls(Box::new(tls))
            } else {
                Strom::Klar(
                    KlarStrom::neu(stream, ende, Arc::clone(&hintergrund))
                        .map_err(|_| "netzfehler")?,
                )
            };
            // Waehrend des Handshakes beendet der Aufbau selbst seinen Originalsocket.
            // Den Klon erst fuer die anschliessenden HTTP-Operationen registrieren.
            let peer = strom.tcp().peer_addr().map_err(|_| "netzfehler")?;
            let klon = strom.tcp().try_clone().map_err(|_| "netzfehler")?;
            if klon.peer_addr().map_err(|_| "netzfehler")? != peer {
                return Err("netzfehler");
            }
            #[cfg(test)]
            hintergrund.protokolliere_ports("verbinden() gepruefter TCP-Klon", &klon);
            *hintergrund.socket.lock().unwrap() = Some(klon);
            // Der Vordergrund kann schon vor dem Eintragen des Klons aufgegeben haben.
            if hintergrund.halt.load(Ordering::SeqCst) {
                hintergrund.ausloesen();
                return Err("abgebrochen");
            }
            restzeit(ende)?;
            HttpVerbindung::neu(strom, ziel, ende, hintergrund)
        })
        .and_then(|ergebnis| ergebnis);
        if ergebnis.is_err() {
            bremse.stoppen();
        }
        ergebnis
    }
}

/// Eine Anfrage je Verbindung; Schreiben und Lesen laufen im Hintergrund.
pub struct HttpVerbindung {
    anfrage: Option<Sender<Vec<u8>>>,
    ziel: Ziel,
    bremse: Arc<Notbremse>,
    gesendet: Arc<AtomicUsize>,
    empfangen: Arc<AtomicUsize>,
    ergebnis: Receiver<Result<Rohantwort, &'static str>>,
}

impl HttpVerbindung {
    #[cfg(test)]
    pub(super) fn hintergrundende_fuer_test(&self, frist: Duration) -> bool {
        let ende = Instant::now() + frist;
        loop {
            if self.bremse.threads.lock().unwrap().iter().all(JoinHandle::is_finished) {
                return true;
            }
            if Instant::now() >= ende {
                return false;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[cfg(test)]
    pub(super) fn hintergrundergebnis_fuer_test(
        &self,
        frist: Duration,
    ) -> Result<Result<(), &'static str>, RecvTimeoutError> {
        // Beobachtet den Thread ohne antwort(), das selbst die Notbremse ausloesen kann.
        self.ergebnis
            .recv_timeout(frist)
            .map(|ergebnis| ergebnis.map(|_| ()))
    }

    fn neu(
        mut strom: Strom,
        ziel: Ziel,
        ende: Instant,
        bremse: Arc<Notbremse>,
    ) -> Result<Self, &'static str> {
        let wache = Hintergrundwache::neu()?;
        let gesendet = Arc::new(AtomicUsize::new(0));
        let zaehler = Arc::clone(&gesendet);
        let empfangen = Arc::new(AtomicUsize::new(0));
        let empfangen_zaehler = Arc::clone(&empfangen);
        let hintergrund = Arc::clone(&bremse);
        let (anfrage, bytes_rx) = mpsc::channel::<Vec<u8>>();
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("lva-schnittstelle".into())
            .spawn(move || {
                let _wache = wache;
                let ergebnis = (|| {
                    let mut warten = || {
                        if hintergrund.halt.load(Ordering::SeqCst) {
                            Err("abgebrochen")
                        } else {
                            restzeit(ende).map(|_| ())
                        }
                    };
                    let bytes = loop {
                        warten()?;
                        let rest = restzeit(ende)?;
                        match bytes_rx.recv_timeout(rest.min(Duration::from_millis(20))) {
                            Ok(bytes) => break bytes,
                            Err(RecvTimeoutError::Timeout) => {}
                            Err(RecvTimeoutError::Disconnected) => return Err("netzfehler"),
                        }
                    };
                    warten()?;
                    let rest = restzeit(ende)?.max(Duration::from_millis(1));
                    strom
                        .tcp()
                        .set_write_timeout(Some(rest))
                        .map_err(|_| "netzfehler")?;
                    #[cfg(test)]
                    hintergrund.protokolliere_ports("senden() Schreibstrom", strom.tcp());
                    schreibe_gezaehlt(&mut strom, &bytes, &zaehler).map_err(|_| "netzfehler")?;
                    let rest = restzeit(ende)?;
                    strom
                        .tcp()
                        .set_read_timeout(Some(rest.min(Duration::from_millis(100))))
                        .map_err(|_| "netzfehler")?;
                    warten()?;
                    #[cfg(test)]
                    hintergrund.protokolliere_ports("antwort() Lesestrom", strom.tcp());
                    lies_antwort_gezaehlt(
                        &mut strom,
                        MAX_ANTWORT_BYTES,
                        &mut warten,
                        &empfangen_zaehler,
                    )
                })();
                if ergebnis.is_err() {
                    hintergrund.ausloesen();
                    // Der Besitzer beendet den Originalsocket selbst, auch wenn
                    // shutdown auf dem Klon mit NotConnected fehlgeschlagen ist.
                    protokolliere_shutdown(strom.tcp().shutdown(Shutdown::Both));
                }
                drop(strom);
                let _ = tx.send(ergebnis);
            })
            .map_err(|_| "netzfehler")?;
        bremse.threads.lock().unwrap().push(thread);
        Ok(Self {
            anfrage: Some(anfrage),
            ziel,
            bremse,
            gesendet,
            empfangen,
            ergebnis: rx,
        })
    }
}

impl Drop for HttpVerbindung {
    fn drop(&mut self) {
        self.bremse.stoppen();
    }
}

impl Verbindung for HttpVerbindung {
    fn senden(&mut self, anfrage: &Wert) -> Result<(), &'static str> {
        if self.bremse.halt.load(Ordering::SeqCst) {
            return Err("netzfehler");
        }
        let sender = self.anfrage.take().ok_or("netzfehler")?;
        let bytes = baue_anfragebytes(&self.ziel, anfrage).map_err(|_| "netzfehler")?;
        // Bis zum ersten Schreiben bleibt nur die Aufwachzeit des laufenden Threads.
        sender.send(bytes).map_err(|_| "netzfehler")
    }

    fn antwort(&mut self, lauf: &Lauf, max_bytes: usize) -> Result<Antwort, &'static str> {
        let rx = &self.ergebnis;
        loop {
            if let Err(e) = lauf.pruefen() {
                self.bremse.stoppen();
                return Err(e);
            }
            let Some(rest) = lauf.rest() else {
                self.bremse.stoppen();
                return Err("zeitlimit");
            };
            match rx.recv_timeout(rest.min(Duration::from_millis(20))) {
                Ok(Ok(r)) => {
                    if r.koerper.len() > max_bytes {
                        return Err("zu_gross");
                    }
                    return Ok(Antwort {
                        status: r.status,
                        empfangen_bytes: r.koerper.len(),
                        koerper: r.koerper,
                    });
                }
                Ok(Err(e)) => return Err(e),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err("netzfehler"),
            }
        }
    }

    fn gesendet_bytes(&self) -> usize {
        self.gesendet.load(Ordering::SeqCst)
    }

    fn empfangen_bytes(&self) -> usize {
        self.empfangen.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::super::anbindung::Abbruch;
    use super::*;
    use std::net::TcpListener;
    use std::sync::Condvar;

    #[test]
    fn klartext_wiederholt_wouldblock_und_prueft_halt_und_frist() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let socket = TcpStream::connect_timeout(
            &listener.local_addr().unwrap(),
            Duration::from_secs(30),
        )
        .unwrap();
        let (_server, _) = listener.accept().unwrap();
        let bremse = Arc::new(Notbremse::default());
        let mut strom = KlarStrom::neu(
            socket,
            Instant::now() + Duration::from_secs(30),
            Arc::clone(&bremse),
        )
        .unwrap();
        // Synthetischer Schreibstau: WouldBlock ist kein Versandfehler.
        // Gegenprobe: ohne Wiederholung bleiben der zweite Versuch und Ok(3) aus.
        let mut versuche = 0;
        let ergebnis = strom.ausfuehren(|_| {
            versuche += 1;
            if versuche == 1 {
                Err(io::ErrorKind::WouldBlock.into())
            } else {
                Ok(3)
            }
        });
        assert_eq!(ergebnis.unwrap(), 3);
        assert_eq!(versuche, 2);
        versuche = 0;
        let ergebnis = strom.ausfuehren::<usize>(|_| {
            versuche += 1;
            if versuche == 1 {
                bremse.halt.store(true, Ordering::SeqCst);
                Err(io::ErrorKind::WouldBlock.into())
            } else {
                Ok(3)
            }
        });
        assert_eq!(ergebnis.unwrap_err().kind(), io::ErrorKind::ConnectionAborted);
        assert_eq!(versuche, 1);
        bremse.halt.store(false, Ordering::SeqCst);
        strom.ende = Instant::now();
        // Ohne Fristpruefung wuerde die Operation trotz abgelaufener Frist laufen.
        let ergebnis = strom.ausfuehren(|_| Ok(3));
        assert_eq!(ergebnis.unwrap_err().kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn http_abbruch_beendet_original_und_klon_bei_not_connected() {
        let _sperre = hintergrund_test_sperre();
        for abbrechen in [false, true] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let abbruch = Abbruch::neu();
            let lauf = Lauf::fuer_test(Duration::from_secs(30), abbruch.clone());
            let ziel = Ziel {
                host: "localhost".into(),
                port,
                tls: false,
            };
            let mut v = TcpTlsAufbau
                .verbinden(&ziel, "127.0.0.1".parse().unwrap(), &lauf)
                .unwrap();
            let (mut server, _) = listener.accept().unwrap();
            server
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            // Ein gueltiger, offener Klon haelt den Socket am Leben, auch wenn
            // der Originalbesitzer endet. Nur shutdown scheitert synthetisch.
            assert!(v
                .bremse
                .socket
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .peer_addr()
                .is_ok());
            v.bremse
                .shutdown_not_connected
                .store(true, Ordering::SeqCst);
            let anfrage = Wert::Objekt(std::collections::BTreeMap::from([
                ("methode".into(), Wert::from("GET")),
                ("adresse".into(), Wert::from(format!("http://localhost:{port}/"))),
                ("kopfzeilen".into(), Wert::Liste(Vec::new())),
                ("koerper".into(), Wert::Null),
            ]));
            v.senden(&anfrage).unwrap();
            let mut kopf = Vec::new();
            let mut byte = [0];
            while !kopf.ends_with(b"\r\n\r\n") {
                assert_eq!(server.read(&mut byte).unwrap(), 1);
                kopf.push(byte[0]);
            }
            // Gegenprobe: die Anfrage ist angekommen, die Antwort fehlt noch.
            assert!(matches!(
                v.ergebnis.try_recv(),
                Err(mpsc::TryRecvError::Empty)
            ));
            let ergebnis = if abbrechen {
                abbruch.ausloesen();
                v.antwort(&lauf, 20480)
            } else {
                v.antwort(&Lauf::fuer_test(Duration::ZERO, Abbruch::neu()), 20480)
            };
            let beendet = v.hintergrundende_fuer_test(Duration::from_secs(2));
            let socketende = server.read(&mut byte);
            let klon_frei = v.bremse.socket.lock().unwrap().is_none();
            // Auch ohne Fix den Server freigeben, bevor eine Assertion fehlschlaegt.
            let _ = server.shutdown(Shutdown::Both);
            drop(v);
            let erwartet = if abbrechen { "abgebrochen" } else { "zeitlimit" };
            assert!(matches!(ergebnis, Err(e) if e == erwartet));
            assert!(beendet);
            assert!(klon_frei);
            // Ohne Freigabe/Shutdown durch die Besitzer bleibt dies ein Timeout
            // trotz Threadende. v lebte noch waehrend der EOF-Pruefung.
            assert!(
                matches!(socketende, Ok(0))
                    || matches!(socketende, Err(ref e) if e.kind() == io::ErrorKind::ConnectionReset)
            );
        }
    }

    #[test]
    fn tls_abbruch_beendet_den_originalsocket_ohne_shutdown_klon() {
        let _sperre = hintergrund_test_sperre();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let stream = TcpStream::connect_timeout(
            &listener.local_addr().unwrap(),
            Duration::from_secs(30),
        )
        .unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        let (mut server, _) = listener.accept().unwrap();
        server
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        // Ein fehlender Klon bildet die Wirkung des WSAENOTCONN-Falls nach:
        // ausloesen() setzt halt, kann den Originalsocket aber nicht herunterfahren.
        let bremse = Arc::new(Notbremse::default());
        let innen = Arc::clone(&bremse);
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let ergebnis = verbinde_tls(
                stream,
                "localhost",
                Instant::now() + Duration::from_secs(30),
                &innen,
            );
            let _ = tx.send(ergebnis.map(|_| ()));
        });
        let mut puffer = [0; 4096];
        let gelesen = server.read(&mut puffer);
        // Gegenprobe: der Server hat ClientHello empfangen, antwortet aber nicht;
        // der Handshake muss noch leben. Ohne abbrechbaren Handshake bleibt er
        // nach ausloesen() bis zur langen Socket-Frist blockiert.
        let wartet = matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty));
        bremse.ausloesen();
        let ergebnis = rx.recv_timeout(Duration::from_secs(2));
        server
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let socketende = if ergebnis.is_ok() {
            loop {
                match server.read(&mut puffer) {
                    Ok(n) if n > 0 => continue,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    ende => break Some(ende),
                }
            }
        } else {
            None
        };
        // Auch die rote Gegenprobe gibt den wartenden Thread vor der Assertion frei.
        let _ = server.shutdown(Shutdown::Both);
        thread.join().unwrap();
        assert!(matches!(gelesen, Ok(n) if n > 0));
        assert!(wartet);
        assert_eq!(ergebnis, Ok(Err("abgebrochen")));
        assert!(
            matches!(socketende, Some(Ok(0)))
                || matches!(socketende, Some(Err(ref e)) if e.kind() == io::ErrorKind::ConnectionReset)
        );
    }

    struct Freigabesignal(Arc<(Mutex<bool>, Condvar)>);

    impl Drop for Freigabesignal {
        fn drop(&mut self) {
            let (offen, signal) = &*self.0;
            *offen.lock().unwrap() = true;
            signal.notify_all();
        }
    }

    #[test]
    fn notbremse_wartet_auf_das_threadende() {
        let bremse = Arc::new(Notbremse::default());
        // Hier wird das Warten synchronisiert; die produktive Zweisekundenfrist
        // prueft der gesonderte Test mit dauerhaft gesperrtem Hintergrund.
        *bremse.wartefrist.lock().unwrap() = Some(Instant::now() + Duration::from_secs(30));
        let signal = Freigabesignal(Arc::new((Mutex::new(false), Condvar::new())));
        let freigabe = Arc::clone(&signal.0);
        bremse.threads.lock().unwrap().push(std::thread::spawn(move || {
            let (offen, signal) = &*freigabe;
            let mut offen = offen.lock().unwrap();
            while !*offen {
                offen = signal.wait(offen).unwrap();
            }
        }));
        // Gegenprobe: der noch gesperrte Thread ist nachweislich nicht beendet.
        assert!(!bremse.threads.lock().unwrap()[0].is_finished());
        let innen = Arc::clone(&bremse);
        let (tx, rx) = mpsc::channel();
        let stopper = std::thread::spawn(move || {
            innen.stoppen();
            tx.send(()).unwrap();
        });
        let ende = Instant::now() + Duration::from_secs(30);
        while !bremse.halt.load(Ordering::SeqCst) && Instant::now() < ende {
            std::thread::yield_now();
        }
        assert!(bremse.halt.load(Ordering::SeqCst));
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Empty));
        drop(signal);
        rx.recv_timeout(Duration::from_secs(30)).unwrap();
        stopper.join().unwrap();
        assert!(bremse.threads.lock().unwrap()[0].is_finished());
    }

    #[test]
    fn abgebrochener_aufbau_bleibt_bis_zum_threadende_beobachtbar() {
        let _sperre = hintergrund_test_sperre();
        let bremse = Arc::new(Notbremse::default());
        let innen = Arc::clone(&bremse);
        let abbruch = Abbruch::neu();
        let signal = abbruch.clone();
        let lauf = Lauf::fuer_test(Duration::from_secs(30), abbruch);
        assert_eq!(
            im_hintergrund_mit_bremse(&lauf, Some(&bremse), move || {
                signal.ausloesen();
                let ende = Instant::now() + Duration::from_secs(30);
                while !innen.halt.load(Ordering::SeqCst) && Instant::now() < ende {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }),
            Err("abgebrochen")
        );
        // Gegenprobe: das verworfene Ergebnis ist noch kein Threadende.
        assert_eq!(bremse.threads.lock().unwrap().len(), 1);
        assert!(!bremse.threads.lock().unwrap()[0].is_finished());
        bremse.stoppen();
        assert!(bremse.threads.lock().unwrap()[0].is_finished());
        assert!(!bremse.frist_gemeldet.load(Ordering::SeqCst));
    }

    #[test]
    fn notbremse_meldet_die_frist_nur_einmal_auch_beim_drop() {
        let _sperre = hintergrund_test_sperre();
        crate::testlog::installieren();
        let warnungen = || {
            crate::testlog::zeilen()
                .iter()
                .filter(|z| z.ends_with("schnittstellen: hintergrund_zeitlimit"))
                .count()
        };
        let vorher = warnungen();
        let bremse = Arc::new(Notbremse::default());
        let signal = Freigabesignal(Arc::new((Mutex::new(false), Condvar::new())));
        let freigabe = Arc::clone(&signal.0);
        bremse.threads.lock().unwrap().push(std::thread::spawn(move || {
            let (offen, signal) = &*freigabe;
            let mut offen = offen.lock().unwrap();
            while !*offen {
                offen = signal.wait(offen).unwrap();
            }
        }));
        // Gegenprobe: shutdown allein darf keine Warnung ueber das Threadende setzen.
        bremse.ausloesen();
        assert!(!bremse.frist_gemeldet.load(Ordering::SeqCst));
        let innen = Arc::clone(&bremse);
        let (tx, rx) = mpsc::channel();
        let stopper = std::thread::spawn(move || {
            innen.stoppen();
            tx.send(()).unwrap();
        });
        // Ohne begrenztes Warten blockiert dieser Aufruf bis zur Testfreigabe.
        rx.recv_timeout(Duration::from_secs(30)).unwrap();
        stopper.join().unwrap();
        assert!(!bremse.threads.lock().unwrap()[0].is_finished());
        assert!(bremse.frist_gemeldet.load(Ordering::SeqCst));
        assert_eq!(warnungen(), vorher + 1);
        let frist = *bremse.wartefrist.lock().unwrap();
        let (_, ergebnis) = mpsc::channel();
        drop(HttpVerbindung {
            anfrage: None,
            ziel: Ziel {
                host: "localhost".into(),
                port: 1,
                tls: false,
            },
            bremse: Arc::clone(&bremse),
            gesendet: Arc::new(AtomicUsize::new(0)),
            empfangen: Arc::new(AtomicUsize::new(0)),
            ergebnis,
        });
        assert_eq!(*bremse.wartefrist.lock().unwrap(), frist);
        assert_eq!(warnungen(), vorher + 1);
        drop(signal);
        let threads = std::mem::take(&mut *bremse.threads.lock().unwrap());
        for thread in threads {
            thread.join().unwrap();
        }
    }

    #[test]
    fn notbremse_wartet_im_hintergrund_nicht_auf_sich_selbst() {
        let bremse = Arc::new(Notbremse::default());
        let innen = Arc::clone(&bremse);
        let (start_tx, start_rx) = mpsc::channel();
        let (fertig_tx, fertig_rx) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            start_rx.recv().unwrap();
            innen.stoppen();
            fertig_tx.send(()).unwrap();
        });
        bremse.threads.lock().unwrap().push(thread);
        start_tx.send(()).unwrap();
        fertig_rx.recv_timeout(Duration::from_secs(30)).unwrap();
        assert!(!bremse.frist_gemeldet.load(Ordering::SeqCst));
        // Ein Hintergrund-Drop darf auch keine neue Wartefrist starten.
        assert_eq!(*bremse.wartefrist.lock().unwrap(), None);
        bremse.stoppen();
        assert!(bremse.threads.lock().unwrap()[0].is_finished());
    }

    #[test]
    fn shutdown_protokolliert_nur_die_fehlerart() {
        crate::testlog::installieren();
        let warnungen = || {
            crate::testlog::zeilen()
                .iter()
                .filter(|z| z.ends_with("schnittstellen: shutdown fehlerart=Unsupported"))
                .count()
        };
        let vorher = warnungen();
        // Gegenprobe: ein erfolgreicher shutdown erzeugt keine Fehlerwarnung.
        protokolliere_shutdown(Ok(()));
        assert_eq!(warnungen(), vorher);
        protokolliere_shutdown(Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "SYNTHETISCH-INHALT-127.0.0.1",
        )));
        assert_eq!(warnungen(), vorher + 1);
        assert!(!crate::testlog::zeilen()
            .iter()
            .any(|z| z.contains("SYNTHETISCH-INHALT-127.0.0.1")));
    }

    #[test]
    fn panik_gibt_den_hintergrundplatz_frei() {
        let _sperre = hintergrund_test_sperre();
        // Ohne Drop-Wache bliebe nach einer Panik ein Platz dauerhaft belegt.
        let lauf = Lauf::fuer_test(Duration::from_secs(30), Abbruch::neu());
        assert_eq!(
            im_hintergrund::<()>(&lauf, || panic!("Gegenprobe fuer die Drop-Wache")),
            Err("netzfehler")
        );
        let ende = Instant::now() + Duration::from_secs(30);
        while hintergrund_anzahl() != 0 && Instant::now() < ende {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(hintergrund_anzahl(), 0);
    }

    #[test]
    fn zurueckgelassene_arbeiten_bleiben_bis_zum_ende_gezaehlt() {
        // Schuetzt die Grenze auch nach Abbruch; ohne Grenze startet Arbeit Nummer 17.
        let _sperre = hintergrund_test_sperre();
        let signal = Freigabesignal(Arc::new((Mutex::new(false), Condvar::new())));
        let gestartet = Arc::new(AtomicUsize::new(0));
        for _ in 0..16 {
            let signal = Arc::clone(&signal.0);
            let gestartet = Arc::clone(&gestartet);
            let abbruch = Abbruch::neu();
            let ausloeser = abbruch.clone();
            let lauf = Lauf::fuer_test(Duration::from_secs(30), abbruch);
            assert_eq!(
                im_hintergrund(&lauf, move || {
                    gestartet.fetch_add(1, Ordering::SeqCst);
                    // Erst der tatsaechlich gestartete Thread gibt den Aufrufer frei.
                    ausloeser.ausloesen();
                    let (offen, signal) = &*signal;
                    let mut offen = offen.lock().unwrap();
                    while !*offen {
                        offen = signal.wait(offen).unwrap();
                    }
                }),
                Err("abgebrochen")
            );
        }
        assert_eq!(gestartet.load(Ordering::SeqCst), 16);
        assert_eq!(hintergrund_anzahl(), 16);
        let lauf = Lauf::fuer_test(Duration::from_secs(30), Abbruch::neu());
        let weiterer_start = Arc::clone(&gestartet);
        assert_eq!(
            im_hintergrund(&lauf, move || {
                weiterer_start.fetch_add(1, Ordering::SeqCst);
            }),
            Err("netzfehler")
        );
        assert_eq!(gestartet.load(Ordering::SeqCst), 16);
        drop(signal);
        let ende = Instant::now() + Duration::from_secs(30);
        while hintergrund_anzahl() != 0 && Instant::now() < ende {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(hintergrund_anzahl(), 0);
        let lauf = Lauf::fuer_test(Duration::from_secs(30), Abbruch::neu());
        assert_eq!(im_hintergrund(&lauf, || 7), Ok(7));
        let ende = Instant::now() + Duration::from_secs(30);
        while hintergrund_anzahl() != 0 && Instant::now() < ende {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(hintergrund_anzahl(), 0);
    }

    fn produktiver_code(text: &str) -> String {
        let text = text.replace("\r\n", "\n");
        text.split("#[cfg(test)]\nmod tests")
            .next()
            .unwrap()
            .lines()
            .filter(|zeile| !zeile.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn ohne_umwege(code: &str) -> bool {
        [
            "danger_accept",
            "add_root_certificate",
            "proxy",
            "Proxy",
            "env::var",
            "reqwest",
            "set_proxy",
            "HTTP_PROXY",
        ]
        .iter()
        .all(|wort| !code.contains(wort))
    }

    fn mit_tls_pruefung(code: &str) -> bool {
        code.contains("min_protocol_version")
            && code.contains("verbinde_tls(stream, &ziel.host")
            && code.contains("connector.connect(host, stream)")
    }

    fn einmal_gepruefte_ip(code: &str) -> bool {
        code.matches("TcpStream::connect_timeout(&SocketAddr::new(ip")
            .count()
            == 1
            && code.matches("to_socket_addrs").count() == 1
    }

    #[test]
    fn keine_umwege_oder_tls_ausnahmen() {
        // Schuetzt direkte Sockets ohne Umgebungszugriff und ohne TLS-Ausnahmen.
        let code = produktiver_code(include_str!("transport.rs"));
        assert!(ohne_umwege(&code));
        for verboten in [
            "danger_accept",
            "add_root_certificate",
            "proxy",
            "Proxy",
            "env::var",
            "reqwest",
            "set_proxy",
            "HTTP_PROXY",
        ] {
            assert!(!ohne_umwege(&format!("{code}\n{verboten}")));
        }
    }

    #[test]
    fn tls_bindet_den_host_und_die_mindestversion() {
        // Schuetzt TLS 1.2 als Untergrenze und den Hostnamen fuer SNI und Pruefung.
        let code = produktiver_code(include_str!("transport.rs"));
        assert!(mit_tls_pruefung(&code));
        assert!(!mit_tls_pruefung(
            &code.replace("min_protocol_version", "entfernt")
        ));
        assert!(!mit_tls_pruefung(
            &code.replace("verbinde_tls(stream, &ziel.host", "verbinde_tls(stream, &ip")
        ));
        assert!(!mit_tls_pruefung(
            &code.replace(
                "connector.connect(host, stream)",
                "connector.connect(\"falsch.invalid\", stream)",
            )
        ));
    }

    #[test]
    fn genau_eine_aufloesung_und_verbindung_zur_ip() {
        // Schuetzt die einmalige Aufloesung und Verbindung nur zur geprueften IP.
        let code = produktiver_code(include_str!("transport.rs"));
        assert!(einmal_gepruefte_ip(&code));
        for muster in [
            "TcpStream::connect_timeout(&SocketAddr::new(ip",
            "to_socket_addrs",
        ] {
            assert!(!einmal_gepruefte_ip(&code.replace(muster, "entfernt")));
            assert!(!einmal_gepruefte_ip(&format!("{code}\n{muster}")));
        }
    }
}
