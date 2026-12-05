//! Desktop-Sitzung um Ü1. Der Besitzer serialisiert Eingang, Ausgabe und Stopp.
//! Audio, ASR und Übersetzung laufen außerhalb dieser Sperre.
pub mod erkennung;

/// Vor Modellwahl und Capture prüfen; explizite Plattform macht alle Zweige testbar.
pub fn pruefe_quelle(systemton: bool, plattform: &str) -> Result<(), &'static str> {
    if systemton && plattform != "windows" {
        Err("quelle_nicht_verfuegbar")
    } else {
        Ok(())
    }
}
use crate::live_uebersetzung::{
    Auftrag, CacheProfil, Erkennung, Fehler, Kern, Routenvorgabe, Text, Uebersetzer, Untertitel,
};

/// Gemeinsame Befehlslogik; ein fehlgeschlagener Start belegt keinen Slot.
pub struct Steuerung<L> {
    lauf: Option<L>,
}
impl<L> Default for Steuerung<L> {
    fn default() -> Self {
        Self { lauf: None }
    }
}
impl<L> Steuerung<L> {
    pub fn starten(
        &mut self,
        lokal: bool,
        start: impl FnOnce() -> Result<L, &'static str>,
    ) -> Result<(), &'static str> {
        if self.lauf.is_some() {
            return Err("already_running");
        }
        if !lokal {
            return Err("no_local_model");
        }
        self.lauf = Some(start()?);
        Ok(())
    }
    pub fn stoppen(&mut self) -> Option<L> {
        self.lauf.take()
    }
}

pub struct Sitzung {
    kern: Kern,
    strom: String,
    quelle: String,
    position: u64,
    gestoppt: bool,
}
impl Sitzung {
    pub fn neu(
        strom: String,
        quelle: String,
        ziele: Vec<String>,
        profil: CacheProfil,
    ) -> Result<Self, Fehler> {
        let kern = Kern::neu(
            strom.clone(),
            quelle.clone(),
            ziele,
            profil,
            Routenvorgabe::NurLokal,
        )?;
        Ok(Self {
            kern,
            strom,
            quelle,
            position: 0,
            gestoppt: false,
        })
    }
    pub fn eingang(
        &mut self,
        e: Erkennung,
        mut emit: impl FnMut(Untertitel),
    ) -> Result<(), &'static str> {
        if self.gestoppt {
            return Err("stopped");
        }
        // Ein dauerhaft langsamer Übersetzer darf auch hinter der begrenzten
        // ASR-Queue keinen unbegrenzten Textvorrat im Kern ansammeln.
        let (offen, von) = self.kern.rueckstand();
        if offen >= 64 || von.is_some_and(|von| e.bis_ms.saturating_sub(von) > 30_000) {
            return Err("translation_overflow");
        }
        self.kern
            .eingang(e.clone())
            .map_err(|_| "recognition_sequence")?;
        self.position = e.bis_ms;
        let text = Text {
            sprache: self.quelle.clone(),
            text: e.text,
        };
        // Eigener Originalstrom: ASR-Segmente und Ü1-Teilsätze haben verschiedene
        // Koordinaten. Auch bei Ziel == Quelle kollidiert kein Ersetzungsschlüssel.
        emit(Untertitel {
            strom: format!("{}/original", self.strom),
            epoche: e.epoche,
            nr: e.kennung,
            von_ms: e.von_ms,
            bis_ms: e.bis_ms,
            quelle: text.clone(),
            ziel: text,
            stand: e.stand,
        });
        Ok(())
    }
    pub fn auftraege(&mut self, u: &impl Uebersetzer) -> Result<Vec<Auftrag>, Fehler> {
        if self.gestoppt {
            return Ok(Vec::new());
        }
        self.kern.auftraege(self.position, u)
    }
    pub fn ausgeben(&mut self, emit: impl FnMut(Untertitel)) {
        if !self.gestoppt {
            self.kern.ereignisse().into_iter().for_each(emit);
        }
    }
    pub fn annehmen(
        &mut self,
        a: &Auftrag,
        r: Result<String, Fehler>,
        emit: impl FnMut(Untertitel),
    ) -> bool {
        if !self.gestoppt {
            let angenommen = self.kern.annehmen(a, r);
            self.ausgeben(emit);
            return angenommen;
        }
        false
    }
    pub fn stoppen(&mut self) {
        self.gestoppt = true;
        self.kern.wechseln();
    }
}

#[cfg(test)]
mod tests;
