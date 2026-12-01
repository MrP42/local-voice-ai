//! Reihenfolge der Kontext-Aufrufe (lva#992). Die Oberfläche nummeriert jeden
//! `lexikon_kontext`-Aufruf beim Senden fortlaufend (`epoche`) und trägt eine
//! Sitzungskennung (`sitzung`, je Laden der Oberfläche neu). Ein Aufruf, der
//! nach einem neueren eintrifft, trägt eine kleinere Epoche und wird verworfen:
//! so kann ein verspätet antwortender alter Kontext nie den neuen überschreiben.
//! Reine Logik ohne Abhängigkeiten, damit sie ohne den Tauri-Baum prüfbar bleibt.

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct EpochenSchloss {
    sitzung: u32,
    zuletzt: u32,
}

impl EpochenSchloss {
    /// `true`: der Aufruf ist aktuell und wird angewendet. Eine neue Sitzung
    /// gilt immer (die Oberfläche wurde neu geladen, ihre Zähler beginnen neu);
    /// innerhalb einer Sitzung zählen nur Aufrufe, die nicht älter sind als der
    /// zuletzt angenommene. Ohne Angaben (0, 0) gilt der Aufruf stets.
    pub fn annehmen(&mut self, sitzung: u32, epoche: u32) -> bool {
        if sitzung == self.sitzung && epoche < self.zuletzt {
            return false;
        }
        self.sitzung = sitzung;
        self.zuletzt = epoche;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::EpochenSchloss;

    #[test]
    fn neuerer_aufruf_gewinnt_gegen_verspaeteten_aelteren() {
        let mut s = EpochenSchloss::default();
        assert!(s.annehmen(7, 1));
        assert!(s.annehmen(7, 3));
        assert!(!s.annehmen(7, 2), "verspäteter älterer Aufruf muss verworfen werden");
        assert!(s.annehmen(7, 3), "gleiche Epoche (Wiederholung) bleibt gültig");
        assert!(s.annehmen(7, 4));
    }

    #[test]
    fn neue_sitzung_setzt_zurueck() {
        let mut s = EpochenSchloss::default();
        assert!(s.annehmen(7, 500));
        assert!(s.annehmen(9, 1), "neu geladene Oberfläche beginnt wieder bei 1");
        assert!(!s.annehmen(9, 0));
        assert!(s.annehmen(9, 2));
    }

    #[test]
    fn ohne_angaben_gilt_jeder_aufruf() {
        let mut s = EpochenSchloss::default();
        assert!(s.annehmen(0, 0));
        assert!(s.annehmen(0, 0));
    }
}
