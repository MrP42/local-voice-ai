//! Ausgabe von Hilfsprozessen (llama-server, Fish Speech).
//!
//! Was ein fremder Server ausgibt, kann Gesprochenes oder Geschriebenes nennen. Es kommt deshalb nie auf den
//! Datenträger: Die letzten Kilobyte bleiben im Arbeitsspeicher, ins Protokoll gehen nur feste Kürzel aus `MUSTER`.
use std::collections::VecDeque;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MAX_BYTES: usize = 256 * 1024;

/// Merkmal in der Ausgabe (klein geschrieben) und das Kürzel dafür.
const MUSTER: [(&str, &str); 13] = [
    ("out of memory", "speicher_voll"),
    ("failed to allocate", "speicher_voll"),
    ("illegal memory access", "gpu_speicherzugriff"),
    ("device lost", "gpu_verloren"),
    ("errordevicelost", "gpu_verloren"),
    ("cuda error", "gpu_fehler"),
    ("failed to load model", "modell_laden"),
    ("error loading model", "modell_laden"),
    ("address already in use", "port_belegt"),
    ("couldn't bind", "port_belegt"),
    ("modulenotfounderror", "paket_fehlt"),
    ("jsondecodeerror", "datei_beschaedigt"),
    ("traceback (most recent call last)", "python_fehler"),
];

/// Die Kürzel zu `text`, durch Komma getrennt. Enthält nie etwas aus `text` selbst.
pub fn diagnose(text: &str) -> String {
    let klein = text.to_lowercase();
    let mut codes: Vec<&str> = Vec::new();
    for (merkmal, code) in MUSTER {
        if klein.contains(merkmal) && !codes.contains(&code) {
            codes.push(code);
        }
    }
    if codes.is_empty() {
        codes.push("unbekannt");
    }
    codes.join(",")
}

#[derive(Default)]
struct Puffer {
    bytes: VecDeque<u8>,
    /// So viele Ströme sind noch offen.
    offen: u8,
}

#[derive(Clone, Default)]
pub struct Kindausgabe(Arc<Mutex<Puffer>>);

impl Kindausgabe {
    /// Vor dem Start: Beide Ströme laufen in den Arbeitsspeicher.
    pub fn umleiten(cmd: &mut Command) {
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    }

    /// Nach dem Start: liest beide Ströme, bis sie enden. Ohne Leser bliebe der Prozess bei vollem Strom stehen.
    pub fn mitlesen(child: &mut Child) -> Self {
        let ausgabe = Self::default();
        if let Some(strom) = child.stdout.take() {
            ausgabe.lesen(strom);
        }
        if let Some(strom) = child.stderr.take() {
            ausgabe.lesen(strom);
        }
        ausgabe
    }

    fn sperren(&self) -> std::sync::MutexGuard<'_, Puffer> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn lesen(&self, mut strom: impl Read + Send + 'static) {
        self.sperren().offen += 1;
        let ziel = self.clone();
        std::thread::spawn(move || {
            let mut block = [0u8; 8192];
            loop {
                match strom.read(&mut block) {
                    Ok(0) => break,
                    Ok(n) => ziel.anhaengen(&block[..n]),
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            ziel.sperren().offen -= 1;
        });
    }

    fn anhaengen(&self, block: &[u8]) {
        let mut puffer = self.sperren();
        puffer.bytes.extend(block);
        let zu_viel = puffer.bytes.len().saturating_sub(MAX_BYTES);
        puffer.bytes.drain(..zu_viel);
    }

    /// Das Ende der Ausgabe. Nur für Entscheidungen und die Anzeige, nie für Protokoll oder Datenträger.
    pub fn text(&self) -> String {
        let puffer = self.sperren();
        let (a, b) = puffer.bytes.as_slices();
        String::from_utf8_lossy(&[a, b].concat()).into_owned()
    }

    /// Wie `text`, nach dem Ende des Prozesses: Die letzten Zeilen können noch unterwegs sein. Ein Enkelprozess kann
    /// den Strom offen halten, deshalb mit Frist.
    pub fn text_nach_ende(&self) -> String {
        let bis = Instant::now() + Duration::from_millis(300);
        while self.sperren().offen > 0 && Instant::now() < bis {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.text()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnose_nennt_nur_feste_kuerzel() {
        let text = "prompt: Merkwort-Zimtstern\nCUDA error: an illegal memory access\nRuntimeError: CUDA out of memory";
        assert_eq!(
            diagnose(text),
            "speicher_voll,gpu_speicherzugriff,gpu_fehler"
        );
        assert_eq!(diagnose("Merkwort-Zimtstern"), "unbekannt");
        assert_eq!(diagnose(""), "unbekannt");
    }

    #[test]
    fn es_bleibt_nur_das_ende_der_ausgabe() {
        let ausgabe = Kindausgabe::default();
        ausgabe.anhaengen(b"anfang");
        ausgabe.anhaengen(&vec![b'x'; MAX_BYTES]);
        ausgabe.anhaengen(b"ende");
        let text = ausgabe.text();
        assert_eq!(text.len(), MAX_BYTES);
        assert!(text.ends_with("ende") && !text.contains("anfang"));
    }

    #[test]
    fn beide_stroeme_eines_prozesses_werden_bis_zum_ende_gelesen() {
        let mut cmd = if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.args(["/C", "echo eins& echo zwei 1>&2"]);
            c
        } else {
            let mut c = Command::new("sh");
            c.args(["-c", "echo eins; echo zwei >&2"]);
            c
        };
        Kindausgabe::umleiten(&mut cmd);
        let mut child = cmd.spawn().unwrap();
        let ausgabe = Kindausgabe::mitlesen(&mut child);
        child.wait().unwrap();
        let text = ausgabe.text_nach_ende();
        assert!(text.contains("eins") && text.contains("zwei"), "{text}");
    }
}
