//! Gemeinsamer, unverdrahteter Live-Kern (lva#1158 / Ü1).
//!
//! Je Quelle ein Kern; Erkennungen sind kumulative Fassungen eines Segments mit
//! streng steigender Kennung. Adapter liefern absolute Zeiten in Millisekunden.
//! Vor dem nächsten Segment muss das vorige endgültig sein. Ein Mutex beim
//! späteren Besitzer serialisiert Eingang, Epochenwechsel, Annahme und Ausgabe.
//! Keine Threads, Uhr, Dateizugriffe, Modellaufrufe, Tauri-Befehle oder Logs.

mod events;
mod saetze;

use std::collections::{BTreeMap, VecDeque};

use crate::media_translation::cache::{Cache, CacheArt, Schluessel, SpeicherAblage};
use crate::reader_live::epoche::Generation;
pub use events::{Stand, Text, Untertitel, EREIGNIS};
pub use saetze::{KOMMA, MAX_WOERTER, PAUSE_MS};

pub const VORLAUF_MS: u64 = 30_000;
pub const MAX_OFFENE_AUFTRAEGE: usize = 4;
pub const CACHE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fehler {
    AlteEpoche,
    UngueltigeEingabe,
    OffenesSegment,
    Abgeschlossen,
    Uebersetzung,
    NichtLokal,
    RouteGeaendert,
}

/// Tatsächlicher Versandweg des Adapters, einschließlich aller Rückfälle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Lokal,
    Extern,
}

/// Je Quelle bzw. Operation ausdrücklich festlegen; kein stiller Cloud-Rückfall.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Routenvorgabe {
    NurLokal,
    ExternErlaubt,
}

/// Vollständige aktuelle Fassung, keine Token-Deltas. Gleiche Kennung ersetzt.
#[derive(Clone, PartialEq, Eq)]
pub struct Erkennung {
    pub epoche: u64,
    pub kennung: u64,
    pub von_ms: u64,
    pub bis_ms: u64,
    pub text: String,
    pub stand: Stand,
}

/// Muss die tatsächliche Modell-/Routenrevision und Promptversion beschreiben.
/// Änderungen über `Kern::konfigurieren` anwenden, damit die Epoche fortläuft.
#[derive(Clone, Default)]
pub struct CacheProfil {
    pub modellrevision: String,
    pub kontext: String,
    pub prompt_version: String,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Auftrag {
    id: u64,
    epoche: u64,
    nr: u64,
    sprache: String,
    schluessel: Schluessel,
    route: Route,
    routenvorgabe: Routenvorgabe,
}

impl std::fmt::Debug for Auftrag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Auftrag")
            .field("id", &self.id)
            .field("epoche", &self.epoche)
            .field("nr", &self.nr)
            .finish_non_exhaustive()
    }
}

impl Auftrag {
    /// Vor dem Versand erneut prüfen: Ein Anbieterwechsel zwischen Planung und
    /// Ausführung darf weder Inhalte versenden noch den falschen Cache füllen.
    /// Asynchrone Adapter rufen dies außerhalb der Besitzersperre auf und nehmen
    /// das Ergebnis danach unter derselben Sperre wie den Epochenwechsel an.
    pub fn ausfuehren(&self, uebersetzer: &mut impl Uebersetzer) -> Result<String, Fehler> {
        let route = uebersetzer.route();
        pruefe_route(self.routenvorgabe, route)?;
        if route != self.route {
            return Err(Fehler::RouteGeaendert);
        }
        uebersetzer.uebersetzen(self)
    }

    pub fn text(&self) -> &str {
        &self.schluessel.eingabe
    }
    pub fn quellsprache(&self) -> &str {
        &self.schluessel.quell_sprache
    }
    pub fn zielsprache(&self) -> &str {
        &self.sprache
    }
    pub fn epoche(&self) -> u64 {
        self.epoche
    }
}

/// Adapter kann synchron ausführen oder den Auftrag extern asynchron bearbeiten
/// und später an `Kern::annehmen` zurückgeben. Fehler dürfen keine Texte tragen.
pub trait Uebersetzer {
    /// Nur Lokal melden, wenn auch Fehlerpfade niemals extern versenden.
    /// Die Route muss während eines Aufrufs unverändert bleiben.
    fn route(&self) -> Route;

    fn uebersetzen(&mut self, auftrag: &Auftrag) -> Result<String, Fehler>;
}

fn pruefe_route(vorgabe: Routenvorgabe, route: Route) -> Result<(), Fehler> {
    if vorgabe == Routenvorgabe::NurLokal && route != Route::Lokal {
        Err(Fehler::NichtLokal)
    } else {
        Ok(())
    }
}

#[derive(Default)]
struct Zielstand {
    angefordert: bool,
    ergebnis: Option<Result<String, Fehler>>,
    ausgegeben: bool,
    sichtbar: bool,
    /// Letzte veröffentlichte Fassung, unabhängig vom laufenden Übersetzungsjob.
    letzte_ausgabe: Option<Untertitel>,
}

struct Einheit {
    nr: u64,
    von_ms: u64,
    bis_ms: u64,
    text: String,
    stand: Stand,
    ziele: BTreeMap<String, Zielstand>,
}

pub struct Kern {
    strom: String,
    quelle: String,
    ziele: Vec<String>,
    profil: CacheProfil,
    routenvorgabe: Routenvorgabe,
    epoche: Generation,
    nummer: u64,
    auftrag_id: u64,
    aktuelle: Option<Erkennung>,
    aktuelle_nummern: Vec<u64>,
    einheiten: VecDeque<Einheit>,
    offen: BTreeMap<u64, Auftrag>,
    cache: Cache<SpeicherAblage>,
    /// Ende der vorigen abgeschlossenen Erkennung, nicht der aktuellen Revision.
    untergrenze_ms: u64,
}

impl Kern {
    /// Für begrenzte Live-Adapter: wartende Einheiten und älteste Quellposition.
    /// Bereits vollständig ausgegebene Endsätze werden in ereignisse entfernt.
    pub fn rueckstand(&self) -> (usize, Option<u64>) {
        (
            self.einheiten.len(),
            self.einheiten.front().map(|u| u.von_ms),
        )
    }

    /// Stromkennung je neuem Kern eindeutig vergeben, niemals für eine abgelöste
    /// Instanz wiederverwenden. Konfigurationswechsel nutzen `konfigurieren`.
    pub fn neu(
        strom: String,
        quelle: String,
        mut ziele: Vec<String>,
        profil: CacheProfil,
        routenvorgabe: Routenvorgabe,
    ) -> Result<Self, Fehler> {
        ziele.sort();
        ziele.dedup();
        if strom.trim().is_empty()
            || quelle.trim().is_empty()
            || ziele.is_empty()
            || ziele.iter().any(|s| s.trim().is_empty())
        {
            return Err(Fehler::UngueltigeEingabe);
        }
        Ok(Self {
            strom,
            quelle,
            ziele,
            profil,
            routenvorgabe,
            epoche: Generation::default(),
            nummer: 0,
            auftrag_id: 0,
            aktuelle: None,
            aktuelle_nummern: Vec::new(),
            einheiten: VecDeque::new(),
            offen: BTreeMap::new(),
            cache: Cache::neu(SpeicherAblage::default(), CACHE_BYTES),
            untergrenze_ms: 0,
        })
    }

    /// Sprach-/Modellwechsel unter Beibehaltung der Stromidentität. Erst nach
    /// erfolgreicher Prüfung ändern; alte Aufträge und Zeilen werden abgelöst.
    pub fn konfigurieren(
        &mut self,
        quelle: String,
        mut ziele: Vec<String>,
        profil: CacheProfil,
        routenvorgabe: Routenvorgabe,
    ) -> Result<u64, Fehler> {
        ziele.sort();
        ziele.dedup();
        if quelle.trim().is_empty() || ziele.is_empty() || ziele.iter().any(|s| s.trim().is_empty())
        {
            return Err(Fehler::UngueltigeEingabe);
        }
        self.quelle = quelle;
        self.ziele = ziele;
        self.profil = profil;
        self.routenvorgabe = routenvorgabe;
        Ok(self.wechseln())
    }

    /// Sprung: alle offenen Eingänge und Ergebnisse fallen weg. Fertiger Cache
    /// bleibt für dieselbe Konfiguration nutzbar.
    pub fn wechseln(&mut self) -> u64 {
        self.aktuelle = None;
        self.aktuelle_nummern.clear();
        self.einheiten.clear();
        self.offen.clear();
        self.untergrenze_ms = 0;
        self.epoche.weiter()
    }

    pub fn eingang(&mut self, e: Erkennung) -> Result<(), Fehler> {
        if !self.epoche.aktuell(e.epoche) {
            return Err(Fehler::AlteEpoche);
        }
        if e.bis_ms < e.von_ms {
            return Err(Fehler::UngueltigeEingabe);
        }
        if let Some(alt) = &self.aktuelle {
            if e.kennung < alt.kennung {
                return Err(Fehler::Abgeschlossen);
            }
            if e == *alt {
                return Ok(());
            }
            if e.kennung == alt.kennung {
                if alt.stand == Stand::Endgueltig {
                    return Err(Fehler::Abgeschlossen);
                }
            } else {
                if alt.stand != Stand::Endgueltig {
                    return Err(Fehler::OffenesSegment);
                }
                self.untergrenze_ms = alt.bis_ms.max(self.untergrenze_ms);
                self.aktuelle_nummern.clear();
            }
        }
        let fertig = e.stand == Stand::Endgueltig;
        self.aktuelle = Some(e);
        self.bilden(fertig);
        Ok(())
    }

    /// Expliziter Tick der Quellzeit, keine Systemuhr. Pause schließt nur den
    /// Teilsatz; erst ein endgültiger ASR-Eingang macht ihn export-/cachefähig.
    pub fn pause(&mut self, epoche: u64, jetzt_ms: u64) -> Result<Option<u64>, Fehler> {
        if !self.epoche.aktuell(epoche) {
            return Err(Fehler::AlteEpoche);
        }
        let Some(e) = &self.aktuelle else {
            return Ok(None);
        };
        if e.stand == Stand::Endgueltig || jetzt_ms.saturating_sub(e.bis_ms) < PAUSE_MS {
            return Ok(None);
        }
        self.bilden(true);
        Ok(self.aktuelle_nummern.last().copied())
    }

    fn bilden(&mut self, rest: bool) {
        let e = self.aktuelle.as_ref().expect("current input");
        let bereiche = saetze::bereiche(&e.text, rest);
        let anzahl = bereiche.len();
        let von = e.von_ms.max(self.untergrenze_ms);
        let bis = e.bis_ms.max(von);
        // Ohne Wortzeiten nur eine proportionale Näherung; keine Wortgenauigkeit.
        let laenge = e.text.chars().count().max(1) as u128;
        let zeit = |byte: usize| {
            von + (((bis - von) as u128 * e.text[..byte].chars().count() as u128) / laenge) as u64
        };
        for (index, bereich) in bereiche.into_iter().enumerate() {
            let text = e.text[bereich.clone()].trim().to_owned();
            let nr = if let Some(nr) = self.aktuelle_nummern.get(index) {
                *nr
            } else {
                self.nummer += 1;
                self.aktuelle_nummern.push(self.nummer);
                self.nummer
            };
            let mut neu = Einheit {
                nr,
                von_ms: zeit(bereich.start),
                bis_ms: zeit(bereich.end),
                text,
                stand: e.stand,
                ziele: self
                    .ziele
                    .iter()
                    .map(|s| (s.clone(), Zielstand::default()))
                    .collect(),
            };
            if let Some(alt) = self.einheiten.iter_mut().find(|u| u.nr == nr) {
                // Pause und identische Revisionen erzeugen keine Doppelausgabe.
                if alt.text == neu.text && alt.stand == neu.stand {
                    if alt.von_ms != neu.von_ms || alt.bis_ms != neu.bis_ms {
                        alt.von_ms = neu.von_ms;
                        alt.bis_ms = neu.bis_ms;
                        for z in alt.ziele.values_mut() {
                            z.ausgegeben = false;
                        }
                    }
                    continue;
                }
                for (sprache, z) in &alt.ziele {
                    if let Some(neu) = neu.ziele.get_mut(sprache) {
                        neu.sichtbar = z.sichtbar;
                        neu.letzte_ausgabe = z.letzte_ausgabe.clone();
                    }
                }
                self.offen.retain(|_, a| a.nr != nr);
                *alt = neu;
            } else {
                self.einheiten.push_back(neu);
            }
        }
        // Revidierte Satzgrenzen können weniger Einheiten ergeben. Bereits
        // sichtbare Restzeilen werden explizit geleert statt stehen zu bleiben.
        for nr in &self.aktuelle_nummern[anzahl..] {
            self.offen.retain(|_, a| a.nr != *nr);
            if let Some(u) = self.einheiten.iter_mut().find(|u| u.nr == *nr) {
                // Auch unverändert leere Zeilen müssen der revidierten
                // Zeitachse folgen und bei Zeitänderungen erneut ausgegeben werden.
                if u.text.is_empty() && u.stand == e.stand && u.von_ms == bis && u.bis_ms == bis {
                    continue;
                }
                u.text.clear();
                u.von_ms = bis;
                u.bis_ms = bis;
                u.stand = e.stand;
                for z in u.ziele.values_mut() {
                    *z = Zielstand {
                        angefordert: true,
                        ergebnis: Some(Ok(String::new())),
                        ausgegeben: false,
                        sichtbar: z.sichtbar,
                        letzte_ausgabe: z.letzte_ausgabe.clone(),
                    };
                }
            }
        }
    }

    /// Plant nur bis zum Vorlauf und höchstens vier gleichzeitig offene Jobs.
    /// Cachetreffer sind anschließend über `ereignisse` abholbar.
    pub fn auftraege(
        &mut self,
        position_ms: u64,
        uebersetzer: &impl Uebersetzer,
    ) -> Result<Vec<Auftrag>, Fehler> {
        let route = uebersetzer.route();
        pruefe_route(self.routenvorgabe, route)?;
        let mut jobs = Vec::new();
        for u in &mut self.einheiten {
            if u.von_ms > position_ms.saturating_add(VORLAUF_MS) {
                break;
            }
            for (sprache, z) in &mut u.ziele {
                if z.angefordert {
                    continue;
                }
                let schluessel = Schluessel {
                    art: CacheArt::Uebersetzung,
                    spur: self.strom.clone(),
                    modellrevision: self.profil.modellrevision.clone(),
                    quell_sprache: self.quelle.clone(),
                    ziel_sprache: sprache.clone(),
                    kontext: self.profil.kontext.clone(),
                    prompt_version: self.profil.prompt_version.clone(),
                    pipeline_version: format!("{EREIGNIS}/{route:?}"),
                    eingabe: u.text.clone(),
                };
                if u.stand == Stand::Endgueltig {
                    if let Ok(Some(bytes)) = self.cache.holen(&schluessel) {
                        if let Ok(text) = String::from_utf8(bytes) {
                            z.angefordert = true;
                            z.ergebnis = Some(Ok(text));
                            continue;
                        }
                    }
                }
                if self.offen.len() >= MAX_OFFENE_AUFTRAEGE {
                    return Ok(jobs);
                }
                self.auftrag_id += 1;
                let a = Auftrag {
                    id: self.auftrag_id,
                    epoche: self.epoche.wert(),
                    nr: u.nr,
                    sprache: sprache.clone(),
                    schluessel,
                    route,
                    routenvorgabe: self.routenvorgabe,
                };
                z.angefordert = true;
                self.offen.insert(a.id, a.clone());
                jobs.push(a);
            }
        }
        Ok(jobs)
    }

    /// Nur exakt ausgegebene, weiterhin aktuelle Jobs dürfen Cache/Ausgabe ändern.
    /// Derselbe Job wird höchstens einmal angenommen, auch bei Fehlern.
    pub fn annehmen(&mut self, a: &Auftrag, ergebnis: Result<String, Fehler>) -> bool {
        if !self.epoche.aktuell(a.epoche) || self.offen.get(&a.id) != Some(a) {
            return false;
        }
        self.offen.remove(&a.id);
        let Some(u) = self.einheiten.iter_mut().find(|u| u.nr == a.nr) else {
            return false;
        };
        let Some(z) = u.ziele.get_mut(&a.sprache) else {
            return false;
        };
        let ergebnis = ergebnis.and_then(|s| {
            if s.trim().is_empty() {
                Err(Fehler::Uebersetzung)
            } else {
                Ok(s)
            }
        });
        if u.stand == Stand::Endgueltig {
            if let Ok(text) = &ergebnis {
                let _ = self.cache.ablegen(&a.schluessel, text.as_bytes(), a.id);
            }
        }
        z.ergebnis = Some(ergebnis);
        true
    }

    /// Ausgabe je Zielsprache in Quellreihenfolge, auch bei vertauschter
    /// Fertigstellung. Fehler überspringen eine Einheit, blockieren aber nicht.
    /// Der gesamte Rückgabewert ist atomar anzuwenden: Zuerst wechseln alle
    /// veröffentlichten Fassungen auf die aktuelle Zeitachse, unabhängig von
    /// offenen Jobs. Erst danach folgen fertige Texte in Quellreihenfolge.
    pub fn ereignisse(&mut self) -> Vec<Untertitel> {
        let mut out = Vec::new();
        // Zeit und Text haben getrennte Veröffentlichungsstände. Eine reine
        // Zeitkorrektur behält auch den alten Stand (insbesondere vorläufig).
        for sprache in &self.ziele {
            for u in &mut self.einheiten {
                let z = u.ziele.get_mut(sprache).expect("configured target");
                if let Some(alt) = &mut z.letzte_ausgabe {
                    if alt.von_ms != u.von_ms || alt.bis_ms != u.bis_ms {
                        alt.von_ms = u.von_ms;
                        alt.bis_ms = u.bis_ms;
                        out.push(alt.clone());
                    }
                }
            }
        }
        for sprache in &self.ziele {
            for u in &mut self.einheiten {
                let z = u.ziele.get_mut(sprache).expect("configured target");
                if z.ausgegeben {
                    continue;
                }
                let Some(ergebnis) = &z.ergebnis else {
                    break;
                };
                let text = match ergebnis {
                    Ok(text) => Some(text.as_str()),
                    Err(_) if z.sichtbar => Some(""),
                    Err(_) => None,
                };
                if let Some(text) = text {
                    let zurueckziehen = ergebnis.is_err();
                    let ausgabe = Untertitel {
                        strom: self.strom.clone(),
                        epoche: self.epoche.wert(),
                        nr: u.nr,
                        von_ms: u.von_ms,
                        bis_ms: u.bis_ms,
                        quelle: Text {
                            sprache: self.quelle.clone(),
                            text: if zurueckziehen {
                                String::new()
                            } else {
                                u.text.clone()
                            },
                        },
                        ziel: Text {
                            sprache: sprache.clone(),
                            text: text.to_owned(),
                        },
                        stand: u.stand,
                    };
                    if z.letzte_ausgabe.as_ref() != Some(&ausgabe) {
                        z.letzte_ausgabe = Some(ausgabe.clone());
                        out.push(ausgabe);
                    }
                    z.sichtbar = !text.is_empty();
                }
                z.ausgegeben = true;
            }
        }
        while self
            .einheiten
            .front()
            .is_some_and(|u| u.stand == Stand::Endgueltig && u.ziele.values().all(|z| z.ausgegeben))
        {
            self.einheiten.pop_front();
        }
        out
    }
}

#[cfg(test)]
mod tests;
