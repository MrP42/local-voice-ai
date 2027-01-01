//! Lokale A1-Sicherung. Der Datenbankabzug entsteht unter der Lesesperre des
//! Versands. Unter der Ablagesperre folgen Zuordnung, Journal, Freigaben und
//! Originale. Die Wiederherstellung veröffentlicht nur einen vollständigen Baum.

use super::*;
use wai_projekte::Projekt;

const MANIFEST: &str = "projektstand.json";
const DATENBANKEN: [&str; 2] = ["projekte/projekte.db", "projekte/recherche.db"];

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Manifest {
    v: u32,
    dateien: BTreeMap<String, String>,
}

fn fehler() -> Fehler {
    Fehler::speicher("Die gemeinsame Sicherung ist nicht vollständig oder nicht lesbar.")
}

fn pruefe_pfad(pfad: &Path) -> Res<()> {
    if !pfad.is_absolute()
        || pfad
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(fehler());
    }
    for teil in pfad.ancestors() {
        let m = fs::symlink_metadata(teil).map_err(|_| fehler())?;
        if ist_umweg(&m) || !m.is_dir() {
            return Err(fehler());
        }
    }
    Ok(())
}

pub(crate) fn vorbereiten(ziel: &Path) -> Res<PathBuf> {
    let dir = ziel.parent().ok_or_else(fehler)?;
    pruefe_pfad(dir)?;
    if !matches!(fs::symlink_metadata(ziel), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
        return Err(fehler());
    }
    let arbeit = dir.join(neue_id(".projekt-"));
    fs::create_dir(&arbeit).map_err(|_| fehler())?;
    fs::create_dir(arbeit.join("projekte")).map_err(|_| fehler())?;
    fs::create_dir(arbeit.join("ablage")).map_err(|_| fehler())?;
    Ok(arbeit)
}

fn datei(pfad: &Path) -> Res<bool> {
    match fs::symlink_metadata(pfad) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Ok(m) if m.is_file() && !ist_umweg(&m) && !super::super::pfad_hartverknuepft(pfad) => {
            Ok(true)
        }
        _ => Err(fehler()),
    }
}

fn kopieren(a: &Ablage, quelle: &Path, ziel: &Path) -> Res<String> {
    if !datei(quelle)? {
        return Err(fehler());
    }
    let ordner = ziel.parent().ok_or_else(fehler)?;
    fs::create_dir_all(ordner).map_err(|_| fehler())?;
    let tmp = ordner.join(neue_id(".teil-"));
    let (sha, _) = a
        .kopieren_und_ablegen(quelle, &tmp, ziel)
        .map_err(|_| fehler())?;
    super::super::ordner_sync(ordner);
    Ok(sha)
}

/// Nur feste Namen und aus dem geprüften Journal abgeleitete Kennungen.
/// Ein fremdes Manifest kann weder Quell- noch Zielpfade vorgeben.
fn ablage_dateien(a: &Ablage) -> Res<BTreeMap<String, Option<String>>> {
    pruefe_pfad(&a.dir)?;
    let (st, _) = a.projektstand(false)?;
    if st.projektanker.is_none() {
        return Err(fehler());
    }
    let mut dateien = BTreeMap::new();
    for name in [JOURNAL, projekte::DATEI, freigabe::DATEI, freigabe::VORHER] {
        if datei(&a.dir.join(name))? {
            dateien.insert(name.to_string(), None);
        }
    }
    for d in st.dateien.values() {
        for f in &d.fassungen {
            let rel = format!("{DATEIEN}/{}/{}", d.id, original_name(&f.fas, &f.typ));
            if dateien
                .insert(rel, Some(f.original_sha256.clone()))
                .is_some()
            {
                return Err(fehler());
            }
        }
    }
    for g in &st.gefunden {
        let rel = format!("{DATEIEN}/{}/{}", g.dat, original_name(&g.fas, &g.typ));
        if dateien.insert(rel, None).is_some() {
            return Err(fehler());
        }
    }
    // Ein noch nicht erfasster Fund darf beim Sichern nicht verschwinden.
    let basis = a.dir.join(DATEIEN);
    ohne_umweg(&a.dir, DATEIEN)?;
    if basis.try_exists().map_err(|_| fehler())? {
        pruefe_pfad(&basis)?;
        for dat in fs::read_dir(&basis).map_err(|_| fehler())? {
            let dat = dat.map_err(|_| fehler())?;
            let id = dat.file_name().into_string().map_err(|_| fehler())?;
            if !id_gueltig(PRAEFIX_DATEI, &id) {
                return Err(fehler());
            }
            pruefe_pfad(&dat.path())?;
            for eintrag in fs::read_dir(dat.path()).map_err(|_| fehler())? {
                let name = eintrag
                    .map_err(|_| fehler())?
                    .file_name()
                    .into_string()
                    .map_err(|_| fehler())?;
                if !dateien.contains_key(&format!("{DATEIEN}/{id}/{name}")) {
                    return Err(fehler());
                }
            }
        }
    }
    Ok(dateien)
}

fn kopiere_ablage(a: &Ablage, arbeit: &Path, manifest: &mut Manifest) -> Res<()> {
    for (rel, erwartet) in ablage_dateien(a)? {
        ohne_umweg(&a.dir, &rel)?;
        let name = format!("ablage/{rel}");
        let sha = kopieren(a, &a.dir.join(&rel), &arbeit.join(&name))?;
        if erwartet.is_some_and(|e| e != sha) {
            return Err(fehler());
        }
        manifest.dateien.insert(name, sha);
    }
    Ok(())
}

fn veroeffentlichen(arbeit: &Path, ziel: &Path) -> Res<()> {
    super::super::ordner_sync(&arbeit.join("projekte"));
    super::super::ordner_sync(&arbeit.join("ablage"));
    super::super::ordner_sync(arbeit);
    verschieben_ohne_ersetzen(arbeit, ziel).map_err(|_| fehler())?;
    super::super::ordner_sync(ziel.parent().ok_or_else(fehler)?);
    Ok(())
}

pub(crate) fn sichern(
    a: &Ablage,
    projekte: &Path,
    alle: &[Projekt],
    arbeit: &Path,
    ziel: &Path,
) -> Res<()> {
    let _g = crate::ablage::versuchen().ok_or_else(fehler)?;
    pruefe_pfad(projekte)?;
    let (st, _) = a.projektstand(false)?;
    st.projektbestand_pruefen(alle)?;
    if alle.len() != st.projektwurzeln.len() {
        return Err(fehler());
    }
    let mut manifest = Manifest {
        v: 1,
        dateien: BTreeMap::new(),
    };
    for rel in DATENBANKEN {
        let pfad = arbeit.join(rel);
        if !datei(&pfad)? {
            return Err(fehler());
        }
        fs::OpenOptions::new()
            .write(true)
            .open(&pfad)
            .and_then(|f| f.sync_all())
            .map_err(|_| fehler())?;
        manifest
            .dateien
            .insert(rel.into(), sha256_datei(&pfad).map_err(|_| fehler())?);
    }
    kopiere_ablage(a, arbeit, &mut manifest)?;
    let roh = serde_json::to_vec(&manifest).map_err(|_| fehler())?;
    schreibe_atomar(&arbeit.join(MANIFEST), &roh)?;
    veroeffentlichen(arbeit, ziel)
}

pub(crate) fn wiederherstellen(quelle: &Path, ziel: &Path) -> Res<()> {
    let _g = sperren();
    pruefe_pfad(quelle)?;
    pruefe_pfad(&quelle.join("projekte"))?;
    let pfad = quelle.join(MANIFEST);
    if !datei(&pfad)? {
        return Err(fehler());
    }
    let roh = fs::read(pfad).map_err(|_| fehler())?;
    let erwartet: Manifest = serde_json::from_slice(&roh).map_err(|_| fehler())?;
    let arbeit = vorbereiten(ziel)?;
    let a = Ablage::neu(quelle.join("ablage"));
    let mut manifest = Manifest {
        v: 1,
        dateien: BTreeMap::new(),
    };
    for rel in DATENBANKEN {
        let sha = kopieren(&a, &quelle.join(rel), &arbeit.join(rel))?;
        manifest.dateien.insert(rel.into(), sha);
    }
    kopiere_ablage(&a, &arbeit, &mut manifest)?;
    if manifest != erwartet {
        return Err(fehler());
    }
    veroeffentlichen(&arbeit, ziel)
}
