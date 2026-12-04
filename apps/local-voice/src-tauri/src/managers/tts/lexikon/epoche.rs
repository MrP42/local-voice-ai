//! Reihenfolge der Kontext-Aufrufe (lva#992). Die Oberfläche nummeriert jeden
//! `lexikon_kontext`-Aufruf beim Senden fortlaufend (`epoche`) und trägt eine
//! vom Kern pro Seitenladung vergebene Ladezählung (`sitzung`). Ein Aufruf derselben Sitzung, der
//! nach einem neueren eintrifft, trägt eine kleinere Epoche und wird verworfen:
//! so kann ein verspätet antwortender alter Kontext nie den neuen überschreiben.
//! Nur eine höhere Ladezählung darf die aktuelle Sitzung ablösen.
//! Reine Logik ohne Abhängigkeiten, damit sie ohne den Tauri-Baum prüfbar bleibt.

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct EpochenSchloss {
    sitzung: u32,
    zuletzt: u32,
}

impl EpochenSchloss {
    /// Vergibt unabhängig vom Browser-Speicher die nächste Sitzung. Bereits bei
    /// der Vergabe bleiben alte Aufrufe ausgesperrt; die neue Epoche beginnt bei 0.
    /// Bei erschöpftem u32-Raum niemals auf eine alte Sitzung zurückspringen.
    pub fn neue_sitzung(&mut self) -> Option<u32> {
        self.sitzung = self.sitzung.checked_add(1)?;
        self.zuletzt = 0;
        Some(self.sitzung)
    }

    /// `true`: der Aufruf ist aktuell und wird angewendet. Nur eine nachweislich
    /// neuere Sitzung (höhere Ladezählung) löst die bisherige ab, auch wenn die
    /// ältere noch nie angenommen wurde. Innerhalb derselben Sitzung zählt die
    /// Epoche hoch. 0 = alter Client ohne Sitzungsangabe.
    pub fn annehmen(&mut self, sitzung: u32, epoche: u32) -> bool {
        if sitzung != self.sitzung {
            if sitzung < self.sitzung {
                return false;
            }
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
    fn backend_vergabe_ersetzt_auch_eine_grosse_alte_zufallszahl() {
        let mut s = EpochenSchloss::default();
        assert_eq!(s.neue_sitzung(), Some(1));
        assert!(s.annehmen(1, 500));
        assert_eq!(s.neue_sitzung(), Some(2));
        assert!(!s.annehmen(1, 501));
        assert!(s.annehmen(2, 1));
        assert!(s.annehmen(4_000_000_000, 99));
        assert_eq!(s.neue_sitzung(), Some(4_000_000_001));
        assert!(!s.annehmen(4_000_000_000, 100));
        assert!(s.annehmen(4_000_000_001, 1));
        assert_eq!(s.neue_sitzung(), Some(4_000_000_002));
        assert!(s.annehmen(4_000_000_002, 1));
    }

    #[test]
    fn sitzungsvergabe_laeuft_nicht_auf_null_ueber() {
        let mut s = EpochenSchloss::default();
        assert!(s.annehmen(u32::MAX, 42));
        assert_eq!(s.neue_sitzung(), None);
        assert!(!s.annehmen(0, 0));
        assert!(!s.annehmen(u32::MAX, 41));
        assert!(s.annehmen(u32::MAX, 43));
    }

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
        // Auch innerhalb derselben Sekunde steigt die Ladezählung beim Reload.
        assert!(s.annehmen(16, 500));
        assert!(s.annehmen(17, 1), "Reload muss sofort neue Kontexte annehmen");
        assert!(!s.annehmen(16, 501), "alte Sitzung bleibt ausgemustert");
        assert!(!s.annehmen(17, 0), "Epochen derselben Sitzung bleiben geordnet");
        assert!(s.annehmen(17, 2));
        assert!(s.annehmen(23, 1));
        assert!(!s.annehmen(17, 3), "auch die zweite Sitzung bleibt ausgemustert");
        assert!(!s.annehmen(16, 502));
        assert!(!s.annehmen(0, 0), "alter Client darf die Sitzung nicht zurücksetzen");
        assert!(s.annehmen(23, 2));
    }

    #[test]
    fn unbekannte_alte_sitzung_darf_neue_nicht_verdraengen() {
        let mut s = EpochenSchloss::default();
        assert!(s.annehmen(9, 1));
        assert!(!s.annehmen(7, 1), "auch eine unbekannte alte Sitzung bleibt ausgesperrt");
        assert!(s.annehmen(9, 2), "die neue Sitzung muss weiterhin gelten");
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
