//! Reihenfolge der Kontext-Aufrufe (lva#992). Die Oberfläche nummeriert jeden
//! `lexikon_kontext`-Aufruf beim Senden fortlaufend (`epoche`) und trägt eine
//! zufällige Sitzungskennung (`sitzung`) je Laden. Ein Aufruf derselben Sitzung, der
//! nach einem neueren eintrifft, trägt eine kleinere Epoche und wird verworfen:
//! so kann ein verspätet antwortender alter Kontext nie den neuen überschreiben.
//! Ausgemusterte Sitzungen bleiben bis zum Ende des Backend-Prozesses gesperrt.
//! Reine Logik ohne Abhängigkeiten, damit sie ohne den Tauri-Baum prüfbar bleibt.

use std::collections::HashSet;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct EpochenSchloss {
    sitzung: u32,
    zuletzt: u32,
    ausgemustert: HashSet<u32>,
}

impl EpochenSchloss {
    /// `true`: der Aufruf ist aktuell und wird angewendet. Eine unbekannte Sitzung
    /// löst die bisherige ab, unabhängig vom Zahlenwert ihrer zufälligen Kennung.
    /// Eine ausgemusterte Sitzung gilt nie wieder; innerhalb derselben Sitzung
    /// zählt die Epoche hoch. 0 = alter Client ohne Sitzungsangabe, der keine
    /// Sitzung mit Kennung ablösen darf.
    pub fn annehmen(&mut self, sitzung: u32, epoche: u32) -> bool {
        if sitzung != self.sitzung {
            if sitzung == 0 || self.ausgemustert.contains(&sitzung) {
                return false;
            }
            self.ausgemustert.insert(self.sitzung);
        } else if epoche < self.zuletzt {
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
    fn neuladen_in_derselben_sekunde_beginnt_mit_neuer_sitzung_bei_eins() {
        let mut s = EpochenSchloss::default();
        // Zwei Ladungen innerhalb derselben Sekunde: zufällige u32-Kennungen,
        // deren Zahlenwert keine zeitliche Reihenfolge ausdrückt.
        assert!(s.annehmen(4_000_000_000, 500));
        assert!(s.annehmen(17, 1), "Reload muss sofort neue Kontexte annehmen");
        assert!(!s.annehmen(4_000_000_000, 501), "alte Sitzung bleibt ausgemustert");
        assert!(!s.annehmen(17, 0), "Epochen derselben Sitzung bleiben geordnet");
        assert!(s.annehmen(17, 2));
        assert!(s.annehmen(23, 1));
        assert!(!s.annehmen(17, 3), "auch die zweite Sitzung bleibt ausgemustert");
        assert!(!s.annehmen(4_000_000_000, 502));
        assert!(!s.annehmen(0, 0), "alter Client darf die Sitzung nicht zurücksetzen");
        assert!(s.annehmen(23, 2));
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
