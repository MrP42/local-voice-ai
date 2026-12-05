//! Gemeinsamer Generationenzähler. Besitzer prüfen und veröffentlichen Ergebnisse
//! unter derselben Sperre; ein Token allein ersetzt diese Sperre nicht.

#[derive(Default)]
pub(crate) struct Generation(u64);

impl Generation {
    pub(crate) fn wert(&self) -> u64 {
        self.0
    }

    pub(crate) fn weiter(&mut self) -> u64 {
        // Niemals umlaufen und damit einen alten Auftrag wieder gültig machen.
        self.0 = self.0.checked_add(1).expect("generation exhausted");
        self.0
    }

    pub(crate) fn aktuell(&self, token: u64) -> bool {
        self.0 == token
    }
}
