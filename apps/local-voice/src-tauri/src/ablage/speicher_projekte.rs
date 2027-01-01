//! A1. Die Zuordnung bleibt außerhalb der Abgleichobjekte. Das Journal kennt nur
//! Prüfsummen, die erste offene Reservierung und den Löschauftrag. Die Sperre der Ablage umfasst jeden
//! Übergang. Während der Datenbankoperation sperrt der Auftrag den Dateibereich.

use super::*;
use wai_projekte::Projekt;

pub(super) const DATEI: &str = "projektbindungen.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct ProjektBindung {
    pub id: String,
    pub titel: String,
    pub archiviert: bool,
    pub revision: String,
}

#[derive(Debug, Serialize, specta::Type)]
#[serde(tag = "zustand", rename_all = "snake_case")]
pub enum OrdnerVorschau {
    Bereit {
        dateien: u32,
        unterordner: u32,
        stand: String,
    },
    Unklar,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Anker {
    hash: Vec<u8>,
    vorbereitet: Option<Vec<u8>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    erste_reservierung: Option<Zuordnung>,
    loeschung: Option<Loeschung>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Loeschung {
    projekt: String,
    ordner: String,
    stand: String,
    papierkorb: bool,
    pruefsumme: Vec<u8>,
}

impl Loeschung {
    fn pruefsumme(&self) -> Res<Vec<u8>> {
        let felder = (&self.projekt, &self.ordner, &self.stand, self.papierkorb);
        let roh = serde_json::to_vec(&felder).map_err(|_| unklar())?;
        Ok(sha2_digest(&roh))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Bindung {
    projekt: String,
    ordner: String,
    minimum: Klasse,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Zuordnung {
    v: u32,
    geraet: String,
    eintraege: Vec<Bindung>,
}

pub(super) fn unklar() -> Fehler {
    Fehler::neu(
        "ablage.projektordner_unklar",
        "Die Zuordnung der Projektordner ist unklar.",
    )
}

fn geaendert() -> Fehler {
    Fehler::neu(
        "ablage.projektordner_geaendert",
        "Der Projektordner hat sich geändert. Bitte erneut prüfen.",
    )
}

fn geschuetzt() -> Fehler {
    Fehler::neu(
        "ablage.projektordner",
        "Dieser Ordner gehört zu einem Projekt.",
    )
}

fn minimum(p: &Projekt) -> Klasse {
    use crate::projekte::tor::{klasse_wirksam, projekt_in_ablage};
    projekt_in_ablage(klasse_wirksam(
        p.data_class,
        p.data_class,
        p.special_category,
    ))
    .max(Klasse::Internal)
}

pub(super) fn name(st: &Stand, id: &str, titel: &str) -> Res<String> {
    let wunsch = bereinigen(titel).unwrap_or_else(|_| "Projekt".into());
    let belegt = st
        .kinder(&st.eltern(), None)
        .into_iter()
        .filter(|o| o.id != id && o.papierkorb.wert.is_none())
        .map(|o| vergleichsschluessel(&o.name.wert))
        .collect::<BTreeSet<_>>();
    if !belegt.contains(&vergleichsschluessel(&wunsch)) {
        return Ok(wunsch);
    }
    for n in 2..=belegt.len() + 1 {
        let zusatz = format!(" ({n})");
        let kurz = wunsch
            .chars()
            .take(MAX_NAME - zusatz.len())
            .collect::<String>();
        let kandidat = format!("{}{zusatz}", kurz.trim_end());
        if !belegt.contains(&vergleichsschluessel(&kandidat)) {
            return bereinigen(&kandidat);
        }
    }
    Err(unklar())
}

impl Stand {
    fn bindung(&self, projekt: &str) -> Option<&Bindung> {
        self.projektwurzeln.values().find(|b| b.projekt == projekt)
    }

    pub(super) fn wurzel_pruefen(&self, id: &str) -> Res<()> {
        if self.projektwurzeln.contains_key(id) {
            return Err(geschuetzt());
        }
        Ok(())
    }

    pub(super) fn im_projekt(&self, id: &str) -> bool {
        if self.projektwurzeln.is_empty() {
            return false;
        }
        let mut aktuell = Some(id);
        for _ in 0..=self.ordner.len() {
            let Some(id) = aktuell else { break };
            if self.projektwurzeln.contains_key(id) {
                return true;
            }
            aktuell = self.ordner.get(id).and_then(|o| o.eltern.wert.as_deref());
        }
        false
    }

    pub(super) fn projektbereich(&self) -> BTreeSet<String> {
        if self.projektwurzeln.is_empty() {
            return BTreeSet::new();
        }
        self.ordner
            .keys()
            .filter(|id| self.im_projekt(id))
            .chain(
                self.dateien
                    .values()
                    .filter(|d| self.im_projekt(&d.ordner.wert))
                    .map(|d| &d.id),
            )
            .cloned()
            .collect()
    }

    pub(super) fn einstellungen_pruefen(&self, id: &str, e: &AblageEinstellungen) -> Res<()> {
        if self.im_projekt(id) && e.nur_geraet == Some(false) {
            return Err(geschuetzt());
        }
        if let (Some(b), Some(k)) = (self.projektwurzeln.get(id), &e.datenklasse) {
            let klasse = Klasse::aus_text(k)
                .unwrap_or(Klasse::Internal)
                .max(Klasse::Internal);
            if klasse < b.minimum {
                return Err(geschuetzt());
            }
        }
        Ok(())
    }

    /// Die vorhandene Lokalisierung muss vor dem Verschieben abgeschlossen sein.
    pub(super) fn verschieben_pruefen(&self, id: &str, ziel: &str) -> Res<()> {
        if !self.im_projekt(ziel) {
            return Ok(());
        }
        let eltern = self.eltern();
        let ordner = unterbaum_von(self, &eltern, id);
        let teilnahme = self.teilnahmen();
        let synchron = |id: &str| {
            self.befreit.iter().any(|b| b == id)
                || teilnahme.get(id) != Some(&crate::sync::ablage::Teilnahme::Lokal)
        };
        if ordner
            .iter()
            .any(|o| synchron(o) || !zf::wirksam_nur_geraet(&self.ordner, &eltern, o))
            || self
                .dateien
                .values()
                .any(|d| ordner.contains(&d.ordner.wert) && synchron(&d.id))
        {
            return Err(Fehler::neu(
                "ablage.projektordner",
                "Zuerst „Nur dieses Gerät“ bestätigen.",
            ));
        }
        Ok(())
    }

    /// Auch bei späterem Herausverschieben bleibt der erreichte Schutz erhalten.
    pub(super) fn schutz_festhalten(&mut self) -> Res<()> {
        if self.projektwurzeln.is_empty() {
            return Ok(());
        }
        let eltern = self.eltern();
        let mut lokal = self.lokal_menge();
        let mut aenderungen = Vec::new();
        for d in self.dateien.values() {
            if !self.im_projekt(&d.ordner.wert) {
                continue;
            }
            let klasse = zf::wirksame_klasse_datei(&self.ordner, &eltern, d);
            if klasse == Klasse::Unbekannt {
                return Err(unklar());
            }
            lokal.insert(d.id.clone());
            if !d.nur_geraet_min || Klasse::aus_text(&d.klasse_min.wert) != Some(klasse) {
                aenderungen.push((d.id.clone(), klasse));
            }
        }
        for id in self.ordner.keys() {
            if self.im_projekt(id) {
                lokal.insert(id.clone());
            }
        }
        if !aenderungen.is_empty() {
            let z = self.zaehler()?;
            for (id, klasse) in aenderungen {
                let d = self.dateien.get_mut(&id).ok_or_else(unklar)?;
                d.klasse_min = Register::neu(klasse.text().into(), z, &self.geraet);
                d.nur_geraet_min = true;
            }
        }
        self.befreit.retain(|id| !lokal.contains(id));
        self.lokal = lokal.into_iter().collect();
        Ok(())
    }

    pub(super) fn projektbestand_pruefen(&self, projekte: &[Projekt]) -> Res<()> {
        for b in self.projektwurzeln.values() {
            if self.projekt_sicht(&b.ordner, projekte).is_none() {
                return Err(unklar());
            }
        }
        Ok(())
    }

    pub(super) fn projekt_sicht(&self, id: &str, projekte: &[Projekt]) -> Option<ProjektBindung> {
        let b = self.projektwurzeln.get(id)?;
        let p = projekte.iter().find(|p| p.id == b.projekt)?;
        if b.minimum < minimum(p) {
            return None;
        }
        Some(ProjektBindung {
            id: p.id.clone(),
            titel: p.title.clone(),
            archiviert: p.archived,
            revision: p.revision.to_string(),
        })
    }

    fn pruefen(&self, vorbereitet: bool) -> Res<()> {
        let lokal = self.lokal_menge();
        let befreit = self.befreit_menge();
        let eltern = self.eltern();
        for b in self.projektwurzeln.values() {
            let id = &b.ordner;
            if self.begraben.contains(id)
                || self.weiterleitung.contains_key(id)
                || self.weiterleitung.values().any(|ziel| ziel == id)
            {
                return Err(unklar());
            }
            let Some(o) = self.ordner.get(id) else {
                if vorbereitet
                    && !lokal.contains(id)
                    && !self
                        .ordner
                        .values()
                        .any(|o| o.eltern.wert.as_ref() == Some(id))
                    && !self.dateien.values().any(|d| d.ordner.wert == *id)
                {
                    continue;
                }
                return Err(unklar());
            };
            if o.eltern.wert.is_some()
                || o.papierkorb.wert.is_some()
                || !o.nur_geraet.wert
                || !lokal.contains(id)
                || o.extra.contains_key("lva_projekt_v1")
                || (!vorbereitet && zf::wirksame_klasse(&self.ordner, &eltern, id) < b.minimum)
            {
                return Err(unklar());
            }
        }
        for id in self.ordner.keys().filter(|id| self.im_projekt(id)) {
            if !lokal.contains(id)
                || befreit.contains(id)
                || zf::wirksame_klasse(&self.ordner, &eltern, id) == Klasse::Unbekannt
            {
                return Err(unklar());
            }
        }
        for d in self
            .dateien
            .values()
            .filter(|d| self.im_projekt(&d.ordner.wert))
        {
            if !lokal.contains(&d.id)
                || befreit.contains(&d.id)
                || !d.nur_geraet_min
                || zf::wirksame_klasse_datei(&self.ordner, &eltern, d) == Klasse::Unbekannt
            {
                return Err(unklar());
            }
        }
        Ok(())
    }
}

impl Ablage {
    /// Nur der Angleich darf einen vorbereiteten Stand oder einen Löschauftrag öffnen.
    pub(super) fn bindungen_lesen(&self, st: &mut Stand, wiederanlauf: bool) -> Res<()> {
        let pfad = self.dir.join(DATEI);
        let meta = match fs::symlink_metadata(&pfad) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && st.projektanker.is_none() => {
                return Ok(());
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Ok(m) if m.is_file() && !ist_umweg(&m) => Some(m),
            _ => return Err(unklar()),
        };
        let anker = st.projektanker.as_ref().ok_or_else(unklar)?;
        if let Some(auftrag) = &anker.loeschung {
            if auftrag.pruefsumme != auftrag.pruefsumme()? {
                return Err(unklar());
            }
        }
        if !wiederanlauf && (anker.vorbereitet.is_some() || anker.loeschung.is_some()) {
            return Err(unklar());
        }
        let erste = anker
            .erste_reservierung
            .as_ref()
            .map(|z| {
                let roh = serde_json::to_vec(z).map_err(|_| unklar())?;
                if !anker.hash.is_empty()
                    || anker.loeschung.is_some()
                    || anker.vorbereitet.as_ref() != Some(&sha2_digest(&roh))
                    || roh.len() > 16 * 1024 * 1024
                {
                    return Err(unklar());
                }
                Ok(roh)
            })
            .transpose()?;
        let roh = if let Some(meta) = &meta {
            if meta.len() > 16 * 1024 * 1024 || super::super::pfad_hartverknuepft(&pfad) {
                return Err(unklar());
            }
            fs::read(&pfad).map_err(|_| unklar())?
        } else {
            erste.ok_or_else(unklar)?
        };
        let hash = sha2_digest(&roh);
        let neu = anker.vorbereitet.as_ref() == Some(&hash);
        if !neu && anker.hash != hash {
            return Err(unklar());
        }
        let z: Zuordnung = serde_json::from_slice(&roh).map_err(|_| unklar())?;
        if z.v != 1 || z.geraet != st.geraet {
            return Err(unklar());
        }
        let mut projekte = BTreeSet::new();
        for b in z.eintraege {
            if !crate::projekte::herkunft::suite_id_gueltig(&b.projekt)
                || !projekte.insert(b.projekt.clone())
                || !id_gueltig(PRAEFIX_ORDNER, &b.ordner)
                || super::super::system::ist_ordner(&b.ordner)
                || !matches!(b.minimum, Klasse::Internal | Klasse::Personal)
                || st.projektwurzeln.insert(b.ordner.clone(), b).is_some()
            {
                return Err(unklar());
            }
        }
        st.pruefen(neu)?;
        if wiederanlauf {
            if meta.is_none() {
                schreibe_atomar(&pfad, &roh).map_err(|_| unklar())?;
                #[cfg(test)]
                haken(Schritt::ProjektReserviert)?;
            }
            let anker = st.projektanker.as_mut().ok_or_else(unklar)?;
            anker.erste_reservierung = None;
            anker.hash = hash;
            anker.vorbereitet = None;
        }
        Ok(())
    }

    /// Vor dem ersten Schreiben steht der unabhängige Nachweis im Journal.
    /// Erst nach der atomaren Reservierung dürfen Wurzeln sichtbar werden.
    fn reservieren(&self, st: &mut Stand, eintraege: &BTreeMap<String, Bindung>) -> Res<()> {
        let zuordnung = Zuordnung {
            v: 1,
            geraet: st.geraet.clone(),
            eintraege: eintraege.values().cloned().collect(),
        };
        let roh = serde_json::to_vec(&zuordnung).map_err(|_| unklar())?;
        if roh.len() > 16 * 1024 * 1024 {
            return Err(unklar());
        }
        let hash = sha2_digest(&roh);
        let anker = st.projektanker.get_or_insert(Anker {
            hash: Vec::new(),
            vorbereitet: None,
            erste_reservierung: Some(zuordnung),
            loeschung: None,
        });
        if anker.hash == hash {
            return Ok(());
        }
        anker.vorbereitet = Some(hash.clone());
        self.sichern(st)?;
        #[cfg(test)]
        haken(Schritt::ProjektVorbereitet)?;
        schreibe_atomar(&self.dir.join(DATEI), &roh).map_err(|_| unklar())?;
        #[cfg(test)]
        haken(Schritt::ProjektReserviert)?;
        let anker = st.projektanker.as_mut().ok_or_else(unklar)?;
        anker.hash = hash;
        anker.vorbereitet = None;
        anker.erste_reservierung = None;
        Ok(())
    }

    pub(super) fn projektstand(&self, wiederanlauf: bool) -> Res<(Stand, bool)> {
        let (mut st, frisch) = self.lage_intern().map_err(|_| unklar())?;
        let offen = st
            .projektanker
            .as_ref()
            .is_some_and(|a| a.vorbereitet.is_some());
        self.bindungen_lesen(&mut st, wiederanlauf)?;
        if !st.journal.is_empty() {
            return Err(geaendert());
        }
        if !frisch {
            for eintrag in fs::read_dir(&self.dir).map_err(|_| unklar())? {
                let name = eintrag.map_err(|_| unklar())?.file_name();
                if name.to_string_lossy().starts_with(uebergang::UEBERGANG) {
                    return Err(geaendert());
                }
            }
        }
        if frisch && !wiederanlauf {
            return Err(unklar());
        }
        if frisch {
            let o = neuer_ordner(st.geraet(), None, STANDARD_ORDNER, 1);
            st.ordner.insert(o.id.clone(), o);
        }
        st.vorher = Some(st.vorher_berechnen());
        Ok((st, offen))
    }

    /// Immer mit dem vollständigen Projektbestand einschließlich Archiv aufrufen.
    #[cfg(test)]
    pub(crate) fn projekte_angleichen(
        &self,
        projekte: &[Projekt],
        widerrufen: impl Fn(),
    ) -> Res<()> {
        let _g = sperren();
        self.projekte_angleichen_gesperrt(projekte, widerrufen)
    }

    pub(crate) fn projekte_angleichen_gesperrt(
        &self,
        projekte: &[Projekt],
        widerrufen: impl Fn(),
    ) -> Res<()> {
        let (mut st, mut geaendert) = self.projektstand(true)?;
        if let Some(auftrag) = st.projektanker.as_ref().and_then(|a| a.loeschung.clone()) {
            self.loeschung_beenden(&mut st, &auftrag, projekte)?;
            geaendert = false;
        }
        if st
            .projektwurzeln
            .values()
            .any(|b| !projekte.iter().any(|p| p.id == b.projekt))
        {
            return Err(unklar());
        }
        let mut neu = st.projektwurzeln.clone();
        let mut gesehen = BTreeSet::new();
        let mut anstiege = BTreeSet::new();
        for p in projekte {
            if !crate::projekte::herkunft::suite_id_gueltig(&p.id) || !gesehen.insert(&p.id) {
                return Err(unklar());
            }
            let klasse = minimum(p);
            if let Some(b) = st.bindung(&p.id) {
                if klasse > b.minimum
                    || st.ordner.get(&b.ordner).is_some_and(|o| {
                        Klasse::aus_text(&o.datenklasse.wert).unwrap_or(Klasse::Internal)
                            < b.minimum
                    })
                {
                    anstiege.insert(b.ordner.clone());
                }
                neu.get_mut(&b.ordner).ok_or_else(unklar)?.minimum = klasse;
            } else {
                let ordner = neue_id(PRAEFIX_ORDNER);
                if super::super::system::ist_ordner(&ordner)
                    || st.ordner.contains_key(&ordner)
                    || st.lokal.contains(&ordner)
                    || st.begraben.contains(&ordner)
                    || st.weiterleitung.contains_key(&ordner)
                    || neu.contains_key(&ordner)
                    || st
                        .ordner
                        .values()
                        .any(|o| o.eltern.wert.as_ref() == Some(&ordner))
                    || st.dateien.values().any(|d| d.ordner.wert == ordner)
                {
                    return Err(unklar());
                }
                neu.insert(
                    ordner.clone(),
                    Bindung {
                        projekt: p.id.clone(),
                        ordner,
                        minimum: klasse,
                    },
                );
            }
        }
        if !anstiege.is_empty() {
            let mut betroffen = Vec::new();
            for id in &anstiege {
                betroffen.extend(unterbaum_von(&st, &st.eltern(), id));
            }
            for datei in [freigabe::DATEI, freigabe::VORHER] {
                let pfad = self.dir.join(datei);
                match fs::symlink_metadata(&pfad) {
                    Ok(m)
                        if m.is_file()
                            && !ist_umweg(&m)
                            && !super::super::pfad_hartverknuepft(&pfad) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    _ => return Err(unklar()),
                }
            }
            if freigabe::laden(&self.dir).ist_unklar() {
                return Err(unklar());
            }
            freigabe::ausnahmen_entziehen(&self.dir, &betroffen).map_err(|_| unklar())?;
            widerrufen();
        }
        if st.projektanker.is_none() || st.projektwurzeln != neu {
            self.reservieren(&mut st, &neu)?;
            st.projektwurzeln = neu;
            geaendert = true;
        }
        for p in projekte {
            let b = st.bindung(&p.id).ok_or_else(unklar)?.clone();
            let name = name(&st, &b.ordner, &p.title)?;
            if st.ordner.get(&b.ordner).is_some_and(|o| {
                o.name.wert == name
                    && Klasse::aus_text(&o.datenklasse.wert).unwrap_or(Klasse::Internal)
                        >= b.minimum
            }) {
                continue;
            }
            let z = st.zaehler()?;
            if let Some(o) = st.ordner.get_mut(&b.ordner) {
                if o.name.wert != name {
                    o.name = Register::neu(name, z, &st.geraet);
                    geaendert = true;
                }
                let klasse = Klasse::aus_text(&o.datenklasse.wert).unwrap_or(Klasse::Internal);
                if klasse < b.minimum {
                    o.datenklasse = Register::neu(b.minimum.text().into(), z, &st.geraet);
                    geaendert = true;
                }
            } else {
                let mut o = neuer_ordner(st.geraet(), None, &name, z);
                o.id = b.ordner.clone();
                o.nur_geraet = Register::neu(true, z, &st.geraet);
                o.datenklasse = Register::neu(b.minimum.text().into(), z, &st.geraet);
                st.ordner.insert(o.id.clone(), o);
                geaendert = true;
            }
        }
        if geaendert {
            self.sichern(&mut st)?;
            #[cfg(test)]
            haken(Schritt::ProjektAbgeschlossen)?;
        }
        Ok(())
    }
}

impl Ablage {
    pub(crate) fn projektschutz_pruefen_gesperrt(&self, p: &Projekt) -> Res<()> {
        let (st, _) = self.projektstand(false)?;
        let b = st.bindung(&p.id).ok_or_else(unklar)?;
        if b.minimum < minimum(p) {
            return Err(unklar());
        }
        Ok(())
    }

    pub(crate) fn projekt_id(&self, id: &str) -> Res<Option<String>> {
        let _g = sperren();
        self.projekt_id_gesperrt(id)
    }

    pub(crate) fn projekt_id_gesperrt(&self, id: &str) -> Res<Option<String>> {
        let (mut st, _) = self.lage_intern().map_err(|_| unklar())?;
        self.bindungen_lesen(&mut st, false)?;
        Ok(st.projektwurzeln.get(id).map(|b| b.projekt.clone()))
    }

    fn vorschau(&self, st: &Stand, projekt: &str, ordner: &str) -> Res<(u32, u32, String)> {
        let ordner_ids = unterbaum_von(st, &st.eltern(), ordner);
        let ordnerliste = ordner_ids
            .iter()
            .filter_map(|id| st.ordner.get(id))
            .collect::<Vec<_>>();
        let dateien = st
            .dateien
            .values()
            .filter(|d| ordner_ids.contains(&d.ordner.wert))
            .collect::<Vec<_>>();
        for d in &dateien {
            if d.fassungen.is_empty() || st.gefunden.iter().any(|g| g.dat == d.id) {
                return Err(unklar());
            }
            for f in &d.fassungen {
                let rel = format!("{DATEIEN}/{}/{}", d.id, original_name(&f.fas, &f.typ));
                ohne_umweg(&self.dir, &rel).map_err(|_| unklar())?;
                let pfad = self.dir.join(rel);
                let m = fs::symlink_metadata(&pfad).map_err(|_| unklar())?;
                if !m.is_file() || m.len() != f.size || super::super::pfad_hartverknuepft(&pfad) {
                    return Err(unklar());
                }
            }
        }
        let roh = serde_json::to_vec(&(&st.geraet, projekt, ordner, &ordnerliste, &dateien))
            .map_err(|_| unklar())?;
        let stand = crate::ablage::extrakt::hex(&sha2_digest(&roh));
        let anzahl = u32::try_from(dateien.len()).map_err(|_| unklar())?;
        let unterordner =
            u32::try_from(ordnerliste.len().saturating_sub(1)).map_err(|_| unklar())?;
        Ok((anzahl, unterordner, stand))
    }

    pub(crate) fn projekt_vorschau_gesperrt(
        &self,
        p: &Projekt,
        alle: &[Projekt],
    ) -> Res<OrdnerVorschau> {
        let (st, _) = self.projektstand(false)?;
        st.projektbestand_pruefen(alle)?;
        let b = st.bindung(&p.id);
        if st.projektanker.is_none() || b.is_some_and(|b| b.minimum < minimum(p)) {
            return Err(unklar());
        }
        let id = b.map_or("", |b| b.ordner.as_str());
        let (dateien, unterordner, stand) = self.vorschau(&st, &p.id, id)?;
        Ok(OrdnerVorschau::Bereit {
            dateien,
            unterordner,
            stand,
        })
    }

    #[cfg(test)]
    pub(crate) fn projekt_loeschung_vorbereiten(
        &self,
        p: &Projekt,
        alle: &[Projekt],
        papierkorb: bool,
        erwartet: Option<&str>,
    ) -> Res<()> {
        let _g = sperren();
        self.projekt_loeschung_vorbereiten_gesperrt(p, alle, papierkorb, erwartet)
    }

    pub(crate) fn projekt_loeschung_vorbereiten_gesperrt(
        &self,
        p: &Projekt,
        alle: &[Projekt],
        papierkorb: bool,
        erwartet: Option<&str>,
    ) -> Res<()> {
        let (mut st, _) = self.projektstand(false)?;
        st.projektbestand_pruefen(alle)?;
        if st.projektanker.is_none() {
            return Err(unklar());
        }
        let b = st.bindung(&p.id);
        if b.is_some_and(|b| b.minimum < minimum(p)) {
            return Err(unklar());
        }
        let ordner = b.map_or("", |b| b.ordner.as_str()).to_string();
        let (dateien, unterordner, stand) = self.vorschau(&st, &p.id, &ordner)?;
        if erwartet.is_some_and(|e| e != stand) || (papierkorb && erwartet.is_none()) {
            return Err(geaendert());
        }
        let mut auftrag = Loeschung {
            projekt: p.id.clone(),
            ordner,
            stand,
            papierkorb: papierkorb || (dateien == 0 && unterordner == 0),
            pruefsumme: Vec::new(),
        };
        auftrag.pruefsumme = auftrag.pruefsumme()?;
        st.projektanker.as_mut().ok_or_else(unklar)?.loeschung = Some(auftrag);
        self.sichern(&mut st).map_err(|_| unklar())
    }

    pub(crate) fn loeschauftrag_pruefen_gesperrt(&self, projekt: &str) -> Res<()> {
        let (mut st, _) = self.lage_intern().map_err(|_| unklar())?;
        let anker = st.projektanker.as_ref().ok_or_else(unklar)?;
        if anker.vorbereitet.is_some() {
            return Err(unklar());
        }
        let auftrag = anker.loeschung.clone().ok_or_else(unklar)?;
        self.bindungen_lesen(&mut st, true)?;
        let ordner = st.bindung(projekt).map_or("", |b| b.ordner.as_str());
        if auftrag.projekt != projekt || auftrag.ordner != ordner {
            return Err(unklar());
        }
        let (_, _, stand) = self.vorschau(&st, projekt, ordner)?;
        if stand != auftrag.stand {
            return Err(geaendert());
        }
        Ok(())
    }

    fn loeschung_beenden(
        &self,
        st: &mut Stand,
        auftrag: &Loeschung,
        projekte: &[Projekt],
    ) -> Res<()> {
        let vorhanden = projekte.iter().any(|p| p.id == auftrag.projekt);
        if st
            .bindung(&auftrag.projekt)
            .is_some_and(|b| b.ordner != auftrag.ordner)
            || st
                .projektwurzeln
                .get(&auftrag.ordner)
                .is_some_and(|b| b.projekt != auftrag.projekt)
            || (vorhanden && !auftrag.ordner.is_empty() && st.bindung(&auftrag.projekt).is_none())
        {
            return Err(unklar());
        }
        if !auftrag.ordner.is_empty() {
            let o = st.ordner.get(&auftrag.ordner).ok_or_else(unklar)?;
            if o.eltern.wert.is_some() || !o.nur_geraet.wert || o.papierkorb.wert.is_some() {
                return Err(unklar());
            }
        }
        let (_, _, stand) = self.vorschau(st, &auftrag.projekt, &auftrag.ordner)?;
        if stand != auftrag.stand {
            return Err(unklar());
        }
        if !vorhanden && !auftrag.ordner.is_empty() {
            let z = st.zaehler()?;
            let mut neu = st.projektwurzeln.clone();
            neu.remove(&auftrag.ordner);
            self.reservieren(st, &neu)?;
            st.projektwurzeln = neu;
            let o = st.ordner.get_mut(&auftrag.ordner).ok_or_else(unklar)?;
            if auftrag.papierkorb {
                o.papierkorb = Register::neu(Some(jetzt_ms()), z, &st.geraet);
            }
        }
        st.projektanker.as_mut().ok_or_else(unklar)?.loeschung = None;
        self.sichern(st)?;
        Ok(())
    }

    pub(crate) fn projekt_loeschung_abschliessen_gesperrt(&self, projekte: &[Projekt]) -> Res<()> {
        let (mut st, _) = self.projektstand(true)?;
        let auftrag = st
            .projektanker
            .as_ref()
            .and_then(|a| a.loeschung.clone())
            .ok_or_else(unklar)?;
        self.loeschung_beenden(&mut st, &auftrag, projekte)
    }
}
