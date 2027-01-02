use super::*;
use std::collections::BTreeMap;

const ZEILE: &str = "[2026-08-17][12:03:04][enigo][DEBUG] text: Merkwort-Zimtstern";

/// Umkehrbar, an die Kennung gebunden und mit Prüfsumme: ein falscher Schlüssel fällt auf.
fn drehen(daten: &[u8], id: &str, schluessel: u8) -> Vec<u8> {
    let k = id.bytes().fold(schluessel, |a, b| a.wrapping_add(b)) | 0x80;
    daten.iter().map(|b| b ^ k).collect()
}
fn zu(klar: &[u8], id: &str, schluessel: u8) -> Result<Vec<u8>, String> {
    let mut alles = Sha256::digest(klar).to_vec();
    alles.extend_from_slice(klar);
    Ok(drehen(&alles, id, schluessel))
}
fn auf(blob: &[u8], id: &str, schluessel: u8) -> Result<Zeroizing<Vec<u8>>, String> {
    let alles = drehen(blob, id, schluessel);
    let (summe, klar) = alles.split_at_checked(32).ok_or("kurz")?;
    if Sha256::digest(klar).as_slice() != summe {
        return Err("falscher Schlüssel".into());
    }
    Ok(Zeroizing::new(klar.to_vec()))
}
const GUT: Tresor<'static> = Tresor {
    schuetzen: &|k, id| zu(k, id, 1),
    oeffnen: &|b, id| auf(b, id, 1),
};
const WEITER: Haken<'static> = &|_| Ok(());

struct Aufbau {
    _temp: tempfile::TempDir,
    quellen: Vec<PathBuf>,
    tresor: PathBuf,
}

/// Eigener Ordner und der unter der früheren Kennung.
fn aufbau() -> Aufbau {
    let temp = tempfile::tempdir().unwrap();
    let wurzel = temp.path().canonicalize().unwrap();
    let eigener = wurzel
        .join(crate::appdata_migration::NEW_IDENTIFIER)
        .join("logs");
    let quellen = quellordner(&eigener, false);
    assert_eq!(quellen.len(), 2);
    for q in &quellen {
        std::fs::create_dir_all(q).unwrap();
    }
    Aufbau {
        tresor: eigener.parent().unwrap().join("altprotokolle"),
        quellen,
        _temp: temp,
    }
}

fn dateien(ordner: &Path) -> BTreeMap<String, Vec<u8>> {
    let Ok(liste) = std::fs::read_dir(ordner) else {
        return BTreeMap::new();
    };
    liste
        .map(|e| e.unwrap())
        .filter(|e| e.file_type().unwrap().is_file())
        .map(|e| {
            (
                e.file_name().into_string().unwrap(),
                std::fs::read(e.path()).unwrap_or_default(),
            )
        })
        .collect()
}

fn enthaelt(daten: &[u8], wort: &str) -> bool {
    daten.windows(wort.len()).any(|f| f == wort.as_bytes())
}

/// Entschlüsselter Protokollinhalt aller Sicherungen, ohne die Herkunftszeile.
fn inhalte(tresorordner: &Path) -> Vec<String> {
    let mut alle: Vec<String> = auflisten(tresorordner)
        .unwrap()
        .iter()
        .map(|s| {
            let klar = lesen(&sicherungspfad(tresorordner, s), &s.id, &GUT).unwrap();
            let text = String::from_utf8(klar.to_vec()).unwrap();
            text.split_once('\n').unwrap().1.to_string()
        })
        .collect();
    alle.sort();
    alle
}

#[test]
fn jede_altdatei_wird_verschluesselt_gesichert_und_das_original_verschwindet() {
    let a = aufbau();
    let orte = [
        (0, "handy.log"),
        (0, "handy_2026-08-17_12-03-04.log"),
        (0, "handy_2026-08-17_12-03-04.log.bak"),
        (0, "handy - Kopie.log"),
        (1, "handy.log"),
        (1, "handy.log.vor-m3-2026-08-17"),
    ];
    let mut soll = Vec::new();
    for (nr, (o, name)) in orte.iter().enumerate() {
        let text = format!("Rest einer Zeile\n{ZEILE} Nummer {nr}\r\n");
        std::fs::write(a.quellen[*o].join(name), &text).unwrap();
        soll.push(text);
    }
    let fremd = "local-voice-20261230120000-7.log";
    std::fs::write(a.quellen[0].join(fremd), ZEILE).unwrap();

    let e = sichern(&a.quellen, &a.tresor, &GUT, WEITER);
    assert_eq!(
        e,
        Ergebnis {
            gesichert: 6,
            fehler: vec![]
        }
    );
    assert_eq!(dateien(&a.quellen[0]).keys().collect::<Vec<_>>(), [fremd]);
    assert!(dateien(&a.quellen[1]).is_empty());
    for (name, roh) in dateien(&a.tresor) {
        assert!(!enthaelt(&roh, "Zimtstern"), "{name}");
        assert!(!enthaelt(&roh, "handy"), "{name}");
    }
    soll.sort();
    assert_eq!(inhalte(&a.tresor), soll);
}

#[test]
fn fremde_dateien_bleiben_und_werden_nur_bei_passendem_namen_gemeldet() {
    let a = aufbau();
    for name in ["notiz.txt", "andere.log", "handyliste.txt", "handylog.txt"] {
        std::fs::write(a.quellen[0].join(name), ZEILE).unwrap();
    }
    std::fs::write(a.quellen[0].join("handy.log.leer"), "").unwrap();
    std::fs::create_dir(a.quellen[0].join("handy.log.ordner")).unwrap();
    let vorher = dateien(&a.quellen[0]);
    assert_eq!(
        sichern(&a.quellen, &a.tresor, &GUT, WEITER),
        Ergebnis::default()
    );
    assert_eq!(dateien(&a.quellen[0]), vorher);

    std::fs::write(a.quellen[0].join("handy.log.txt"), "Einkaufsliste\n").unwrap();
    let e = sichern(&a.quellen, &a.tresor, &GUT, WEITER);
    assert_eq!(
        e,
        Ergebnis {
            gesichert: 0,
            fehler: vec![Grund::Unklar]
        }
    );
    assert!(a.quellen[0].join("handy.log.txt").exists());
    assert!(auflisten(&a.tresor).unwrap().is_empty());
}

#[test]
fn abbruch_nach_jedem_schritt_verliert_nichts_und_der_naechste_start_macht_weiter() {
    for stelle in [
        Schritt::Gelesen,
        Schritt::TempGeschrieben,
        Schritt::Umbenannt,
        Schritt::Geprueft,
        Schritt::Entfernt,
    ] {
        let a = aufbau();
        let pfad = a.quellen[0].join("handy.log");
        std::fs::write(&pfad, ZEILE).unwrap();
        sichern(&a.quellen, &a.tresor, &GUT, &|s| {
            if s == stelle {
                Err(Grund::Datei)
            } else {
                Ok(())
            }
        });
        if stelle == Schritt::Entfernt {
            assert!(!pfad.exists());
            assert_eq!(inhalte(&a.tresor), [ZEILE]);
        } else {
            assert_eq!(std::fs::read_to_string(&pfad).unwrap(), ZEILE, "{stelle:?}");
        }
        let e = sichern(&a.quellen, &a.tresor, &GUT, WEITER);
        assert!(e.fehler.is_empty(), "{stelle:?}");
        assert!(!pfad.exists(), "{stelle:?}");
        // Genau eine Sicherung, kein Rest, keine doppelte.
        assert_eq!(inhalte(&a.tresor), [ZEILE], "{stelle:?}");
        assert_eq!(dateien(&a.tresor).len(), 2, "{stelle:?}");
    }
}

#[test]
fn fehlender_oder_falscher_schluessel_laesst_den_klartext_stehen_und_warnt() {
    let ohne = Tresor {
        schuetzen: &|_, _| Err("kein Schlüssel".into()),
        oeffnen: &|_, _| Err("kein Schlüssel".into()),
    };
    let falsch = Tresor {
        schuetzen: &|k, id| zu(k, id, 1),
        oeffnen: &|b, id| auf(b, id, 2),
    };
    let verfaelscht = Tresor {
        schuetzen: &|k, id| zu(k, id, 1),
        oeffnen: &|b, id| {
            auf(b, id, 1).map(|mut k| {
                k.pop();
                k
            })
        },
    };
    for tresor in [ohne, falsch, verfaelscht] {
        let a = aufbau();
        let pfad = a.quellen[1].join("handy.log");
        std::fs::write(&pfad, ZEILE).unwrap();
        let e = sichern(&a.quellen, &a.tresor, &tresor, WEITER);
        assert_eq!(
            e,
            Ergebnis {
                gesichert: 0,
                fehler: vec![Grund::Schluessel]
            }
        );
        assert_eq!(std::fs::read_to_string(&pfad).unwrap(), ZEILE);
    }
}

#[test]
fn eine_gescheiterte_datei_haelt_die_uebrigen_nicht_auf() {
    let a = aufbau();
    std::fs::write(a.quellen[0].join("handy.log"), "kein Protokoll").unwrap();
    std::fs::write(a.quellen[1].join("handy.log"), ZEILE).unwrap();
    let e = sichern(&a.quellen, &a.tresor, &GUT, WEITER);
    assert_eq!(
        e,
        Ergebnis {
            gesichert: 1,
            fehler: vec![Grund::Unklar]
        }
    );
}

#[test]
fn zwei_starts_zugleich_sichern_jede_datei_genau_einmal() {
    for _ in 0..20 {
        let a = aufbau();
        for nr in 0..5 {
            std::fs::write(
                a.quellen[0].join(format!("handy.log.{nr}")),
                format!("{ZEILE} {nr}"),
            )
            .unwrap();
        }
        let start = std::sync::Barrier::new(2);
        let lauf = || {
            start.wait();
            sichern(&a.quellen, &a.tresor, &GUT, WEITER)
        };
        let (x, y) = std::thread::scope(|s| {
            let x = s.spawn(lauf);
            (lauf(), x.join().unwrap())
        });
        assert!(x.fehler.is_empty() && y.fehler.is_empty(), "{x:?} {y:?}");
        assert_eq!(x.gesichert + y.gesichert, 5);
        assert_eq!(inhalte(&a.tresor).len(), 5);
        assert!(dateien(&a.quellen[0]).is_empty());
    }
}

#[test]
fn nach_einem_versionsrueckfall_wird_erneut_gesichert() {
    let a = aufbau();
    let pfad = a.quellen[0].join("handy.log");
    for nr in 1..=2 {
        std::fs::write(&pfad, format!("{ZEILE} {nr}")).unwrap();
        assert_eq!(sichern(&a.quellen, &a.tresor, &GUT, WEITER).gesichert, 1);
        assert!(!pfad.exists());
    }
    assert_eq!(inhalte(&a.tresor).len(), 2);
}

#[test]
fn hardlinks_bleiben_unberuehrt() {
    let a = aufbau();
    let fremd = a.quellen[0].parent().unwrap().join("fremd.txt");
    std::fs::write(&fremd, ZEILE).unwrap();
    std::fs::hard_link(&fremd, a.quellen[0].join("handy.log")).unwrap();
    let e = sichern(&a.quellen, &a.tresor, &GUT, WEITER);
    assert_eq!(
        e,
        Ergebnis {
            gesichert: 0,
            fehler: vec![Grund::Unklar]
        }
    );
    assert!(a.quellen[0].join("handy.log").exists() && fremd.exists());
    assert!(auflisten(&a.tresor).unwrap().is_empty());
}

#[cfg(unix)]
#[test]
fn verweise_und_umgeleitete_ordner_bleiben_unberuehrt() {
    use std::os::unix::fs::symlink;
    // Die Datei selbst ist ein Verweis.
    let a = aufbau();
    let fremd = a.quellen[0].parent().unwrap().join("fremd.txt");
    std::fs::write(&fremd, ZEILE).unwrap();
    symlink(&fremd, a.quellen[0].join("handy.log")).unwrap();
    let e = sichern(&a.quellen, &a.tresor, &GUT, WEITER);
    assert_eq!((e.gesichert, e.fehler.len()), (0, 1));
    assert_eq!(std::fs::read_to_string(&fremd).unwrap(), ZEILE);

    // Der Protokollordner, der App-Ordner darüber, der Ordner der Sicherungen.
    for umgeleitet in 0..3 {
        let a = aufbau();
        let app = a.quellen[0].parent().unwrap().to_path_buf();
        let woanders = app.parent().unwrap().join("woanders");
        let stelle = [a.quellen[0].clone(), app, a.tresor.clone()][umgeleitet].clone();
        std::fs::write(a.quellen[0].join("handy.log"), ZEILE).unwrap();
        if stelle.exists() {
            std::fs::rename(&stelle, &woanders).unwrap();
        } else {
            std::fs::create_dir(&woanders).unwrap();
        }
        symlink(&woanders, &stelle).unwrap();
        let e = sichern(&a.quellen, &a.tresor, &GUT, WEITER);
        assert_eq!(
            e,
            Ergebnis {
                gesichert: 0,
                fehler: vec![Grund::Ordner]
            }
        );
        assert_eq!(
            std::fs::read_to_string(a.quellen[0].join("handy.log")).unwrap(),
            ZEILE
        );
    }
}

/// Junctions brauchen unter Windows keine besonderen Rechte.
#[cfg(windows)]
#[test]
fn junctions_und_offene_dateien_bleiben_unberuehrt() {
    let a = aufbau();
    let woanders = a.quellen[0].parent().unwrap().join("woanders");
    std::fs::rename(&a.quellen[0], &woanders).unwrap();
    std::fs::write(woanders.join("handy.log"), ZEILE).unwrap();
    let ok = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&a.quellen[0])
        .arg(&woanders)
        .output()
        .unwrap();
    assert!(ok.status.success());
    let e = sichern(&a.quellen, &a.tresor, &GUT, WEITER);
    assert_eq!(
        e,
        Ergebnis {
            gesichert: 0,
            fehler: vec![Grund::Ordner]
        }
    );
    assert_eq!(
        std::fs::read_to_string(woanders.join("handy.log")).unwrap(),
        ZEILE
    );

    // Eine ältere Version hat ihr Protokoll noch offen.
    let a = aufbau();
    let pfad = a.quellen[0].join("handy.log");
    std::fs::write(&pfad, ZEILE).unwrap();
    let offen = OpenOptions::new().append(true).open(&pfad).unwrap();
    let e = sichern(&a.quellen, &a.tresor, &GUT, WEITER);
    assert_eq!(
        e,
        Ergebnis {
            gesichert: 0,
            fehler: vec![Grund::Benutzt]
        }
    );
    drop(offen);
    assert_eq!(sichern(&a.quellen, &a.tresor, &GUT, WEITER).gesichert, 1);
}

/// Wird die Datei nach dem Sichern gegen eine andere getauscht oder verlängert, bleibt sie stehen. Unter Windows
/// verhindert das schon die ausschließliche Öffnung.
#[cfg(unix)]
#[test]
fn austausch_und_nachschub_waehrend_des_sicherns_verlieren_nichts() {
    for tauschen in [true, false] {
        let a = aufbau();
        let pfad = a.quellen[0].join("handy.log");
        std::fs::write(&pfad, ZEILE).unwrap();
        let e = sichern(&a.quellen, &a.tresor, &GUT, &|s| {
            if s == Schritt::Geprueft {
                if tauschen {
                    std::fs::rename(&pfad, pfad.with_extension("weg")).unwrap();
                    std::fs::write(&pfad, "neu").unwrap();
                } else {
                    let mut d = OpenOptions::new().append(true).open(&pfad).unwrap();
                    d.write_all(b"\nneu").unwrap();
                }
            }
            Ok(())
        });
        assert_eq!((e.gesichert, e.fehler.len()), (0, 1));
        assert!(std::fs::read_to_string(&pfad).unwrap().ends_with("neu"));
    }
}

#[test]
fn beschaedigte_sicherung_zaehlt_nicht_als_vorhanden() {
    let a = aufbau();
    let pfad = a.quellen[0].join("handy.log");
    std::fs::write(&pfad, ZEILE).unwrap();
    sichern(&a.quellen, &a.tresor, &GUT, &|s| match s {
        Schritt::Geprueft => Err(Grund::Datei),
        _ => Ok(()),
    });
    let alt = auflisten(&a.tresor).unwrap().remove(0);
    // Unter älterer Kennung ablegen: unlesbar, aber mit derselben Marke.
    let marke = alt.id.split_once('-').unwrap().1;
    let kaputt = a.tresor.join(format!("20260101000000-{marke}{ENDUNG}"));
    std::fs::rename(sicherungspfad(&a.tresor, &alt), &kaputt).unwrap();
    assert_eq!(sichern(&a.quellen, &a.tresor, &GUT, WEITER).gesichert, 1);
    assert!(kaputt.exists());
    assert_eq!(auflisten(&a.tresor).unwrap().len(), 2);
}

#[test]
fn nach_sieben_tagen_wird_gefragt_bis_entschieden_ist() {
    let eine = |id: &str, tage: i64, behalten| Sicherung {
        id: id.into(),
        zeit: 1_000_000_000 - tage * 86_400,
        bytes: 1,
        behalten,
    };
    let alle = [
        eine("jung", 6, false),
        eine("alt", 7, false),
        eine("entschieden", 30, true),
        eine("zukunft", -30, false),
    ];
    assert_eq!(faellig(&alle, 1_000_000_000), ["alt", "zukunft"]);
}

#[test]
fn nur_die_bestaetigten_werden_geloescht() {
    let a = aufbau();
    for nr in 0..3 {
        std::fs::write(
            a.quellen[0].join(format!("handy.log.{nr}")),
            format!("{ZEILE} {nr}"),
        )
        .unwrap();
    }
    sichern(&a.quellen, &a.tresor, &GUT, WEITER);
    std::fs::write(a.tresor.join("fremd.lvsicher"), "fremd").unwrap();
    let alle = auflisten(&a.tresor).unwrap();
    assert_eq!(alle.len(), 3);

    behalten(&a.tresor, std::slice::from_ref(&alle[0].id)).unwrap();
    assert!(auflisten(&a.tresor).unwrap()[0].behalten);
    assert_eq!(inhalte(&a.tresor).len(), 3, "bleibt lesbar");

    loeschen(
        &a.tresor,
        &[alle[1].id.clone(), "fremd".into(), "../x".into()],
    )
    .unwrap();
    let rest: Vec<String> = auflisten(&a.tresor)
        .unwrap()
        .into_iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(rest, [alle[0].id.clone(), alle[2].id.clone()]);
    assert!(a.tresor.join("fremd.lvsicher").exists());
}

#[test]
fn wiederherstellen_schreibt_den_inhalt_bytegenau_und_ersetzt_nichts() {
    let a = aufbau();
    let inhalt = [ZEILE.as_bytes(), b"\r\n\n\x00\xff Ende"].concat();
    std::fs::write(a.quellen[0].join("handy.log"), &inhalt).unwrap();
    std::fs::write(a.quellen[1].join("handy.log"), ZEILE).unwrap();
    sichern(&a.quellen, &a.tresor, &GUT, WEITER);
    let ziel = tempfile::tempdir().unwrap();
    std::fs::write(ziel.path().join("handy.log"), "meins").unwrap();
    let n = wiederherstellen(&a.tresor, ziel.path(), &a.quellen, &GUT).unwrap();
    assert_eq!(n, 2);
    let da = dateien(ziel.path());
    assert_eq!(da["handy.log"], b"meins");
    let mut neu = vec![da["handy.log (2)"].clone(), da["handy.log (3)"].clone()];
    neu.sort();
    let mut soll = vec![inhalt, ZEILE.as_bytes().to_vec()];
    soll.sort();
    assert_eq!(neu, soll);
    assert_eq!(auflisten(&a.tresor).unwrap().len(), 2);
    // Zurück in den Protokollordner ginge es beim nächsten Start wieder in die Sicherung.
    assert_eq!(
        wiederherstellen(&a.tresor, &a.quellen[0], &a.quellen, &GUT),
        Err(Grund::Ordner)
    );
}

#[test]
fn ein_fremder_name_in_der_sicherung_verlaesst_den_zielordner_nicht() {
    let ziel = tempfile::tempdir().unwrap();
    for name in ["../handy.log", "/tmp/handy.log", "autostart.bat", ""] {
        let klar = format!(
            "{}\nInhalt",
            serde_json::json!({"name": name, "ordner": ""})
        );
        assert_eq!(
            ausschreiben(klar.as_bytes(), ziel.path()),
            Err(Grund::Unklar),
            "{name}"
        );
    }
    assert!(dateien(ziel.path()).is_empty());
}

#[test]
fn portabel_gilt_nur_der_ordner_neben_dem_programm() {
    let data = Path::new("Data").join("logs");
    assert_eq!(quellordner(&data, true), [data.clone()]);
    assert_eq!(quellordner(&data, false), [data]);
}

/// Mit dem echten Schutz des Systems (DPAPI, auf dem Mac der Umschlag des Tresors).
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn echter_schutz_des_systems_haelt_die_probe() {
    let a = aufbau();
    let gross = format!("{ZEILE}\n").repeat(20_000);
    std::fs::write(a.quellen[0].join("handy.log"), &gross).unwrap();
    let e = sichern(&a.quellen, &a.tresor, &SYSTEM, WEITER);
    assert_eq!(
        e,
        Ergebnis {
            gesichert: 1,
            fehler: vec![]
        }
    );
    for roh in dateien(&a.tresor).values() {
        assert!(!enthaelt(roh, "Zimtstern"));
    }
    let ziel = tempfile::tempdir().unwrap();
    wiederherstellen(&a.tresor, ziel.path(), &a.quellen, &SYSTEM).unwrap();
    assert_eq!(dateien(ziel.path())["handy.log"], gross.as_bytes());
}

/// Ohne Geheimnisspeicher (Linux) bleibt alles, wie es ist.
#[cfg(not(any(windows, target_os = "macos")))]
#[test]
fn ohne_geheimnisspeicher_bleibt_der_klartext_stehen() {
    let a = aufbau();
    let pfad = a.quellen[0].join("handy.log");
    std::fs::write(&pfad, ZEILE).unwrap();
    let e = sichern(&a.quellen, &a.tresor, &SYSTEM, WEITER);
    assert_eq!(
        e,
        Ergebnis {
            gesichert: 0,
            fehler: vec![Grund::Schluessel]
        }
    );
    assert_eq!(std::fs::read_to_string(&pfad).unwrap(), ZEILE);
}
