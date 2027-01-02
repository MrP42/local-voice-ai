//! Alte Protokolle: fragen und verbindlich erinnern (lva#1412).
//!
//! Bis lva#1352 konnte `handy.log` getippte Diktate im Klartext enthalten, auch die Ausgaben der Server konnten Text
//! nennen. Dieses Modul zeigt die liegen gebliebenen Dateien und löscht genau die, die jemand auswählt und ein
//! zweites Mal bestätigt. Von selbst löscht, verschiebt und ändert es nichts.
//!
//! 1. `erfassen` liest die bekannten Ordner und gibt eine Liste aus. Entschieden wird nur über Dateien dieser Liste.
//! 2. `freigeben` hält die Auswahl im Kern fest. Der Kern fragt selbst nach, in einem Fenster des Systems: Die
//!    Oberfläche kann das Löschen nur anstoßen, nicht bestätigen.
//! 3. `loeschen` verbraucht die Freigabe und löscht jede Datei nur, wenn sie noch dieselbe Fassung ist.
//!
//! Dazu kommen eigene Protokolle im heutigen Format (lva#1356), die die App nicht von selbst löscht: unvollständige
//! Läufe und solche, die nicht mehr zu Kopf oder Abschluss passen. Sie enthalten kein Diktat, deshalb drängen sie erst,
//! wenn es viele sind, der Platz knapp wird oder etwas nicht stimmt.
//!
//! Jede andere Entscheidung dazwischen, auch in einem zweiten Fenster oder Prozess, macht Liste und Freigabe ungültig.
mod datei;
mod nachweis;

pub use datei::{
    allein_oeffnen, entfernen, kennung, lauf_endete, lauf_sperren, lesend_oeffnen, umleitung,
    KANN_LOESCHEN,
};

use crate::beenden::systemdialog::{self, Frage};
use crate::protokolldatei::{belegt, NACHFRAGE_AB};
use crate::protokolle_aufraeumen::Inhalt;
use chrono::Utc;
use datei::{Art, Fund, Quelle};
pub use nachweis::Sperre;
use nachweis::{Eintrag, Nachweis, Stand as Nachweisstand, Vorgang};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, TryLockError};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use tauri_plugin_opener::OpenerExt;

/// „Später entscheiden“ gilt so lange.
const FRIST_SEKUNDEN: i64 = 7 * 86_400;
/// So lange darf zwischen Auswahl und zweiter Bestätigung liegen.
const FREIGABE_GILT: Duration = Duration::from_secs(10 * 60);
/// Ab so vielen unvollständigen Läufen fragt die App.
const VIELE_LAEUFE: usize = 10;
/// So viele ausgegebene Listen bleiben gültig, falls mehrere Ansichten offen sind.
const MAX_LISTEN: usize = 4;
/// So viele Dateien zeigt das Bestätigungsfenster vollständig an, mehr löscht ein Durchgang nicht. Der Rest bleibt in
/// der Liste.
const MAX_JE_FRAGE: usize = 40;

/// Warum etwas nicht geht. Die Oberfläche übersetzt das Kürzel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
#[specta(rename = "AltprotokollGrund")]
pub enum Grund {
    /// Die Datei oder ein Ordner darüber ist ein Verweis.
    Verweis,
    /// Hardlink: Die Datei hat einen weiteren Namen.
    MehrereNamen,
    /// Es hängen weitere Datenströme an der Datei.
    Zusatz,
    /// Liegt nur in der Cloud.
    Cloud,
    /// Der Inhalt weist die Datei nicht als Protokoll der App aus.
    Herkunft,
    /// Inhalt von uns, aber kein Name, den wir vergeben.
    Name,
    /// Ein anderes Programm oder Fenster arbeitet damit.
    Benutzt,
    Unlesbar,
    /// Seit der Bestätigung geändert, ersetzt oder verschwunden.
    Geaendert,
    /// Das Löschen ist gescheitert.
    Datei,
    /// Inzwischen wurde anderswo entschieden, oder die Bestätigung ist abgelaufen.
    Veraltet,
    /// Die Entscheidung ließ sich nicht festhalten. Ohne Nachweis wird nichts gelöscht.
    Nachweis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
#[specta(rename = "AltprotokollEntscheidung")]
pub enum Entscheidung {
    Offen,
    Spaeter,
    Behalten,
}

#[derive(Clone, Debug, Serialize, specta::Type)]
#[specta(rename = "AltprotokollDatei")]
pub struct Datei {
    pub id: u32,
    pub name: String,
    pub ordner: String,
    #[specta(type = f64)]
    pub groesse: u64,
    /// Millisekunden seit 1970.
    #[specta(type = f64)]
    pub geaendert: i64,
    /// Warum die App sie nicht löschen kann.
    pub hindernis: Option<Grund>,
    pub entscheidung: Entscheidung,
    /// Ein bestätigtes Löschen wurde nicht fertig.
    pub abgebrochen: bool,
    /// Protokoll eines Programmstarts nach heutigem Muster, ohne Diktat.
    pub lauf: bool,
    /// Ohne Entscheidung fragt und erinnert die App. Sonst steht die Datei nur in der Verwaltung.
    pub draengt: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[specta(rename = "AltprotokollOrdner")]
pub struct Ordner {
    pub pfad: String,
    pub grund: Grund,
}

#[derive(Clone, Debug, Serialize, specta::Type)]
#[specta(rename = "AltprotokollStand")]
pub struct Stand {
    /// Weist diese Liste aus; jede Entscheidung nennt sie.
    pub liste: String,
    pub dateien: Vec<Datei>,
    /// Hier konnte die App nicht nachsehen.
    pub ungeprueft: Vec<Ordner>,
    /// Jetzt fragen: etwas ist neu oder die Frist ist um.
    pub fragen: bool,
    /// Löscht die App auf diesem System selbst?
    pub kann_loeschen: bool,
    /// Wo die Entscheidungen festgehalten sind, sobald es welche gibt.
    pub nachweis: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[specta(rename = "AltprotokollErgebnis")]
pub struct Ergebnis {
    pub name: String,
    pub ordner: String,
    /// `None`: gelöscht.
    pub grund: Option<Grund>,
}

struct Liste {
    kennwort: String,
    /// Stand des Nachweises, zu dem sie gehört.
    laenge: u64,
    funde: Vec<Fund>,
}

/// Verlässt den Kern nie und gilt einmal.
#[derive(Debug)]
struct Freigabe {
    laenge: u64,
    funde: Vec<Fund>,
    seit: Instant,
}

struct Verwaltung {
    quellen: Vec<Quelle>,
    nachweis: Nachweis,
    listen: Mutex<VecDeque<Liste>>,
    /// Es fragt immer nur ein Fenster.
    fragt: Mutex<()>,
}

fn kennwort() -> String {
    format!("{:032x}", rand::random::<u128>())
}

/// Ist es Zeit, erneut zu fragen? Liegt die Entscheidung in der Zukunft, wurde die Uhr zurückgestellt: dann auch.
fn faellig(zeit: i64, jetzt: i64) -> bool {
    !(0..FRIST_SEKUNDEN).contains(&(jetzt - zeit))
}

impl Verwaltung {
    fn neu(quellen: Vec<Quelle>, nachweisordner: PathBuf) -> Self {
        Self {
            quellen,
            nachweis: Nachweis::neu(nachweisordner),
            listen: Mutex::default(),
            fragt: Mutex::default(),
        }
    }

    fn suchen(&self) -> (Vec<Fund>, Vec<Ordner>) {
        let (mut funde, mut ungeprueft) = (Vec::new(), Vec::new());
        for quelle in &self.quellen {
            let mut melden = |pfad: &std::path::Path, grund| {
                let ordner = Ordner {
                    pfad: pfad.to_string_lossy().into_owned(),
                    grund,
                };
                if !ungeprueft.contains(&ordner) {
                    ungeprueft.push(ordner);
                }
            };
            // Erst der Weg dorthin, dann der Ordner: Hinter einem Verweis wird nichts geöffnet.
            let eintraege = match datei::umleitung(&quelle.ordner) {
                Ok(Some(verweis)) => {
                    melden(&verweis, Grund::Verweis);
                    continue;
                }
                Ok(None) => std::fs::read_dir(&quelle.ordner),
                Err(e) => Err(e),
            };
            let eintraege = match eintraege {
                Ok(eintraege) => eintraege,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(_) => {
                    melden(&quelle.ordner, Grund::Unlesbar);
                    continue;
                }
            };
            for eintrag in eintraege {
                match eintrag {
                    Ok(eintrag) => {
                        // Kein unlesbarer Name passt auf unsere Muster.
                        if let Some(name) = eintrag.file_name().to_str() {
                            funde.extend(datei::untersuchen(&quelle.ordner, name, quelle.art));
                        }
                    }
                    Err(_) => melden(&quelle.ordner, Grund::Unlesbar),
                }
            }
        }
        funde.sort_by_key(Fund::pfad);
        (funde, ungeprueft)
    }

    /// Hält fest, was aus bestätigten Löschungen wurde, deren Ergebnis ein Absturz verschluckt hat.
    /// Gelöscht wird dabei nichts: Die Datei steht wieder zur Entscheidung.
    fn nachtragen(&self, jetzt: i64) -> Result<(), Grund> {
        if self.nachweis.lesen()?.offene_bestaetigungen().is_empty() {
            return Ok(());
        }
        let sperre = self.nachweis.sperren()?;
        // Unter der Sperre noch einmal: Ein anderes Fenster kann gerade fertig geworden sein.
        let eintraege: Vec<Eintrag> = self
            .nachweis
            .lesen()?
            .offene_bestaetigungen()
            .into_iter()
            .map(|e| Eintrag {
                zeit: jetzt,
                vorgang: match std::fs::symlink_metadata(e.pfad()) {
                    Err(f) if f.kind() == io::ErrorKind::NotFound => Vorgang::Verschwunden,
                    _ => Vorgang::Abgebrochen,
                },
                ..e
            })
            .collect();
        if eintraege.is_empty() {
            return Ok(());
        }
        self.nachweis.anhaengen(&sperre, &eintraege)
    }

    /// Wird es mit den eigenen Protokollen eng? Zählt mit, was laufende Programme noch schreiben dürfen.
    fn eng(&self, funde: &[Fund]) -> bool {
        let unvollstaendig = funde
            .iter()
            .filter(|f| f.inhalt == Some(Inhalt::Unvollstaendig) && f.hindernis.is_none())
            .count();
        unvollstaendig >= VIELE_LAEUFE
            || self
                .quellen
                .iter()
                .filter(|q| q.art == Art::Lauf)
                .any(|q| belegt(&q.ordner).is_ok_and(|b| b >= NACHFRAGE_AB))
    }

    fn erfassen(&self, jetzt: i64) -> Stand {
        // Lässt sich der Nachweis nicht lesen oder ergänzen, gilt nichts als entschieden. Entscheidungen scheitern
        // dann sichtbar.
        let _ = self.nachtragen(jetzt);
        let nachweis = self
            .nachweis
            .lesen()
            .unwrap_or_else(|_| Nachweisstand::default());
        let (mut funde, ungeprueft) = self.suchen();
        let eng = self.eng(&funde);
        // Um vollständige Läufe kümmert sich das Aufräumen. Zur Wahl stehen sie erst, wenn Platz fehlt.
        funde.retain(|f| eng || f.auffaellig || f.inhalt != Some(Inhalt::Vollstaendig));
        let mut fragen = false;
        let dateien = funde
            .iter()
            .zip(0u32..)
            .map(|(fund, id)| {
                let zuletzt = nachweis.zuletzt(fund);
                let entscheidung = match zuletzt.map(|e| (e.vorgang, e.zeit)) {
                    Some((Vorgang::Behalten, _)) => Entscheidung::Behalten,
                    Some((Vorgang::Spaeter, zeit)) if !faellig(zeit, jetzt) => {
                        Entscheidung::Spaeter
                    }
                    _ => Entscheidung::Offen,
                };
                let draengt = eng && fund.art == Art::Lauf || fund.auffaellig;
                fragen |= draengt && entscheidung == Entscheidung::Offen;
                Datei {
                    id,
                    name: fund.name.clone(),
                    ordner: fund.ordner.to_string_lossy().into_owned(),
                    groesse: fund.fassung.groesse,
                    geaendert: fund.fassung.geaendert / 1_000_000,
                    hindernis: fund.hindernis,
                    entscheidung,
                    abgebrochen: zuletzt.is_some_and(|e| e.vorgang == Vorgang::Abgebrochen),
                    lauf: fund.art == Art::Lauf,
                    draengt,
                }
            })
            .collect();
        let liste = Liste {
            kennwort: kennwort(),
            laenge: nachweis.laenge,
            funde,
        };
        let stand = Stand {
            liste: liste.kennwort.clone(),
            dateien,
            ungeprueft,
            fragen,
            kann_loeschen: KANN_LOESCHEN,
            nachweis: (nachweis.laenge > 0)
                .then(|| self.nachweis.pfad().to_string_lossy().into_owned()),
        };
        let mut listen = self.listen.lock().unwrap_or_else(|e| e.into_inner());
        listen.push_back(liste);
        while listen.len() > MAX_LISTEN {
            listen.pop_front();
        }
        stand
    }

    /// Die genannten Dateien einer ausgegebenen Liste und deren Stand. Unbekanntes lehnt der Kern ab.
    fn auswahl(&self, liste: &str, ids: &[u32]) -> Result<(Vec<Fund>, u64), Grund> {
        let listen = self.listen.lock().unwrap_or_else(|e| e.into_inner());
        let liste = listen
            .iter()
            .find(|l| l.kennwort == liste)
            .ok_or(Grund::Veraltet)?;
        let mut ids = ids.to_vec();
        ids.sort_unstable();
        ids.dedup();
        let funde: Option<Vec<Fund>> = ids
            .iter()
            .map(|id| liste.funde.get(*id as usize).cloned())
            .collect();
        match funde {
            Some(funde) if !funde.is_empty() => Ok((funde, liste.laenge)),
            _ => Err(Grund::Veraltet),
        }
    }

    /// „Behalten“ und „Später“.
    fn entscheiden(
        &self,
        liste: &str,
        ids: &[u32],
        vorgang: Vorgang,
        jetzt: i64,
    ) -> Result<(), Grund> {
        let (funde, laenge) = self.auswahl(liste, ids)?;
        let sperre = self.nachweis.sperren()?;
        if self.nachweis.lesen()?.laenge != laenge {
            return Err(Grund::Veraltet);
        }
        let eintraege: Vec<Eintrag> = funde
            .iter()
            .map(|f| Eintrag::neu(f, vorgang, None, jetzt))
            .collect();
        self.nachweis.anhaengen(&sperre, &eintraege)
    }

    /// Hält die Auswahl für die zweite Bestätigung fest.
    fn freigeben(&self, liste: &str, ids: &[u32]) -> Result<Freigabe, Grund> {
        if !KANN_LOESCHEN {
            return Err(Grund::Datei);
        }
        let (mut funde, laenge) = self.auswahl(liste, ids)?;
        if let Some(grund) = funde.iter().find_map(|f| f.hindernis) {
            return Err(grund);
        }
        if self.nachweis.lesen()?.laenge != laenge {
            return Err(Grund::Veraltet);
        }
        funde.truncate(MAX_JE_FRAGE);
        Ok(Freigabe {
            laenge,
            funde,
            seit: Instant::now(),
        })
    }

    fn loeschen(&self, freigabe: Freigabe, jetzt: i64) -> Result<Vec<Ergebnis>, Grund> {
        if freigabe.seit.elapsed() >= FREIGABE_GILT {
            return Err(Grund::Veraltet);
        }
        let sperre = self.nachweis.sperren()?;
        if self.nachweis.lesen()?.laenge != freigabe.laenge {
            return Err(Grund::Veraltet);
        }
        let bestaetigt: Vec<Eintrag> = freigabe
            .funde
            .iter()
            .map(|f| Eintrag::neu(f, Vorgang::Bestaetigt, None, jetzt))
            .collect();
        self.nachweis.anhaengen(&sperre, &bestaetigt)?;
        let mut festgehalten = true;
        Ok(freigabe
            .funde
            .iter()
            .map(|fund| {
                // Lässt sich nicht mehr festhalten, was geschah, geschieht nichts weiter.
                let grund = if festgehalten {
                    let grund = datei::loeschen(fund).err();
                    let vorgang = match grund {
                        None => Vorgang::Geloescht,
                        Some(_) => Vorgang::Fehlgeschlagen,
                    };
                    festgehalten = self
                        .nachweis
                        .anhaengen(&sperre, &[Eintrag::neu(fund, vorgang, grund, jetzt)])
                        .is_ok();
                    grund
                } else {
                    Some(Grund::Nachweis)
                };
                Ergebnis {
                    name: fund.name.clone(),
                    ordner: fund.ordner.to_string_lossy().into_owned(),
                    grund,
                }
            })
            .collect())
    }
}

/// Was das Bestätigungsfenster zeigt: jede festgehaltene Datei, nach Ordnern.
fn bestaetigungstext(funde: &[Fund], deutsch: bool) -> (String, String) {
    let kopf = match (funde.len(), deutsch) {
        (1, true) => "Diese Datei endgültig löschen?".to_string(),
        (n, true) => format!("Diese {n} Dateien endgültig löschen?"),
        (1, false) => "Delete this file permanently?".to_string(),
        (n, false) => format!("Delete these {n} files permanently?"),
    };
    let mut text = if deutsch {
        "Das lässt sich nicht rückgängig machen."
    } else {
        "This cannot be undone."
    }
    .to_string();
    let mut ordner = None;
    for fund in funde {
        if ordner == Some(&fund.ordner) {
            text.push_str(", ");
        } else {
            text.push_str(&format!("\n\n{}\n", fund.ordner.display()));
            ordner = Some(&fund.ordner);
        }
        text.push_str(&fund.name);
    }
    (kopf, text)
}

// ---------------------------------------------------------------- App

static VERWALTUNG: OnceLock<Verwaltung> = OnceLock::new();

fn verwaltung(app: &AppHandle) -> Result<&'static Verwaltung, Grund> {
    if let Some(v) = VERWALTUNG.get() {
        return Ok(v);
    }
    let logs = crate::portable::app_log_dir(app).map_err(|_| Grund::Unlesbar)?;
    let daten = match crate::portable::data_dir() {
        Some(ordner) => ordner.clone(),
        // Lokal statt servergespeichert: Der Nachweis nennt Dateien dieses Rechners.
        None => app
            .path()
            .app_local_data_dir()
            .map_err(|_| Grund::Unlesbar)?,
    };
    Ok(VERWALTUNG.get_or_init(|| {
        Verwaltung::neu(
            datei::quellen(&logs, &daten, crate::portable::is_portable()),
            daten.join("altprotokolle"),
        )
    }))
}

async fn im_hintergrund<T: Send + 'static>(
    app: AppHandle,
    tun: impl FnOnce(&'static Verwaltung) -> Result<T, Grund> + Send + 'static,
) -> Result<T, Grund> {
    tauri::async_runtime::spawn_blocking(move || tun(verwaltung(&app)?))
        .await
        .unwrap_or(Err(Grund::Datei))
}

fn jetzt() -> i64 {
    Utc::now().timestamp()
}

/// Alte Protokolle und was über sie entschieden ist. Ändert keine von ihnen.
#[specta::specta]
#[tauri::command]
pub async fn altprotokolle_stand(app: AppHandle) -> Result<Stand, Grund> {
    im_hintergrund(app, |v| Ok(v.erfassen(jetzt()))).await
}

/// Keine weitere Nachfrage für genau diese Dateifassungen.
#[specta::specta]
#[tauri::command]
pub async fn altprotokolle_behalten(
    app: AppHandle,
    liste: String,
    ids: Vec<u32>,
) -> Result<(), Grund> {
    im_hintergrund(app, move |v| {
        v.entscheiden(&liste, &ids, Vorgang::Behalten, jetzt())
    })
    .await
}

/// Nach sieben Tagen erneut fragen.
#[specta::specta]
#[tauri::command]
pub async fn altprotokolle_spaeter(
    app: AppHandle,
    liste: String,
    ids: Vec<u32>,
) -> Result<(), Grund> {
    im_hintergrund(app, move |v| {
        v.entscheiden(&liste, &ids, Vorgang::Spaeter, jetzt())
    })
    .await
}

/// Fragt in einem Fenster des Systems nach und löscht erst nach dem Ja. `None`: nicht bestätigt.
#[specta::specta]
#[tauri::command]
pub async fn altprotokolle_loeschen(
    app: AppHandle,
    liste: String,
    ids: Vec<u32>,
) -> Result<Option<Vec<Ergebnis>>, Grund> {
    let fenster = app.clone();
    im_hintergrund(app, move |v| {
        let _allein = match v.fragt.try_lock() {
            Ok(sperre) => sperre,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => return Err(Grund::Benutzt),
        };
        let freigabe = v.freigeben(&liste, &ids)?;
        let deutsch = crate::settings::get_settings(&fenster)
            .app_language
            .to_lowercase()
            .starts_with("de");
        let (kopf, text) = bestaetigungstext(&freigabe.funde, deutsch);
        let (weiter, tun, abbrechen) = if deutsch {
            ("Zurück", "Endgültig löschen", "Abbrechen")
        } else {
            ("Back", "Delete permanently", "Cancel")
        };
        let frage = Frage {
            kopf: &kopf,
            text: &text,
            weiter,
            tun,
            abbrechen,
        };
        if !systemdialog::zeigen(&fenster, &frage) {
            return Ok(None);
        }
        v.loeschen(freigabe, jetzt()).map(Some)
    })
    .await
}

/// Öffnet den Ordner einer gezeigten Datei.
#[specta::specta]
#[tauri::command]
pub async fn altprotokolle_ordner(app: AppHandle, liste: String, id: u32) -> Result<(), Grund> {
    let oeffner = app.clone();
    im_hintergrund(app, move |v| {
        let (funde, _) = v.auswahl(&liste, &[id])?;
        let ordner = funde[0].ordner.to_string_lossy().into_owned();
        oeffner
            .opener()
            .open_path(ordner, None::<String>)
            .map_err(|_| Grund::Unlesbar)
    })
    .await
}

#[cfg(test)]
mod tests;
