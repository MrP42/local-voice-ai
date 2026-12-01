//! Reihenfolge der Kontext-Aufrufe (lva#992). Die Oberfläche nummeriert jeden
//! `lexikon_kontext`-Aufruf beim Senden fortlaufend (`epoche`) und trägt eine
//! Sitzungskennung (`sitzung`, wächst mit der Startzeit der Oberfläche). Ein Aufruf, der
//! nach einem neueren eintrifft, trägt eine kleinere Epoche und wird verworfen:
//! so kann ein verspätet antwortender alter Kontext nie den neuen überschreiben.
//! Reine Logik ohne Abhängigkeiten, damit sie ohne den Tauri-Baum prüfbar bleibt.

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct EpochenSchloss {
    sitzung: u32,
    zuletzt: u32,
}

impl EpochenSchloss {
    /// `true`: der Aufruf ist aktuell und wird angewendet. Verglichen wird das Paar
    /// (Sitzung, Epoche) lexikographisch: die Sitzung wächst mit der Startzeit der
    /// Oberfläche, die Epoche zählt darin hoch. Ein Aufruf, der kleiner ist als der
    /// zuletzt angenommene, gilt nicht, auch nicht der verspätete einer früheren
    /// Sitzung. Ein alter Client ohne Angaben (0, 0) gilt nur, solange noch nie ein
    /// Paar über (0, 0) angenommen wurde.
    pub fn annehmen(&mut self, sitzung: u32, epoche: u32) -> bool {
        if (sitzung, epoche) < (self.sitzung, self.zuletzt) {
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
    fn neuere_sitzung_gewinnt_und_alte_sitzung_bleibt_ausgesperrt() {
        let mut s = EpochenSchloss::default();
        assert!(s.annehmen(7, 500));
        assert!(s.annehmen(9, 1), "später gestartete Oberfläche beginnt wieder bei 1");
        assert!(!s.annehmen(7, 499), "verspäteter Aufruf der alten Sitzung darf nicht mehr gelten");
        assert!(!s.annehmen(7, 501), "auch kein neuer Aufruf der alten Sitzung");
        assert!(!s.annehmen(9, 0));
        assert!(s.annehmen(9, 2));
    }

    #[test]
    fn alter_client_ohne_angaben_gilt_nur_vor_der_ersten_epoche() {
        let mut s = EpochenSchloss::default();
        assert!(s.annehmen(0, 0));
        assert!(s.annehmen(0, 0));
        assert!(s.annehmen(7, 1));
        assert!(!s.annehmen(0, 0), "(0, 0) darf einen angenommenen Stand nicht zurücksetzen");
        assert!(s.annehmen(7, 2));
    }
}
