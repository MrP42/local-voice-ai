use super::*;
use crate::ablage::eintrag::{self, naht};
use crate::managers::meetings::{
    parts,
    store::{MeetingSource, MeetingStatus},
};
use std::fs;
use std::path::PathBuf;
use tempfile::TempDir;
use ulid::Ulid;

struct Test {
    dir: TempDir,
    store: MeetingStore,
    job: Auftrag,
}

impl Test {
    fn neu() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = MeetingStore::open_at(&dir.path().join("test.db")).unwrap();
        let job = Auftrag::neu(Ulid::new().to_string(), None).unwrap();
        Self { dir, store, job }
    }

    fn pfad(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn quelle(&self, name: &str) -> Quelle {
        let p = self.pfad(name);
        fs::create_dir(&p).unwrap();
        speichern(
            self.dir.path(),
            Quelle {
                id: String::new(),
                pfad: p.to_str().unwrap().into(),
                name: name.into(),
                projekt_id: None,
                automatisch: false,
                ab_ms: None,
                dauerbestaetigt_ms: None,
            },
        )
        .unwrap()
    }

    fn pruefen(&self, pfad: &Path) -> Aufnahme {
        pfade(
            self.dir.path(),
            &self.store,
            &self.job,
            vec![pfad.to_str().unwrap().into()],
        )
        .unwrap()
        .aufnahmen
        .pop()
        .unwrap()
    }

    fn alt(&self, pfad: &Path) -> String {
        let m = self
            .store
            .create_meeting("Termin", MeetingSource::Import, Some(1))
            .unwrap();
        self.store
            .set_source_path(&m.id, pfad.to_str().unwrap())
            .unwrap();
        self.store.set_status(&m.id, MeetingStatus::Ready).unwrap();
        m.id
    }
}

fn wav(p: &Path, wert: i16) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 16_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(p, spec).unwrap();
    for _ in 0..1600 {
        w.write_sample(wert).unwrap();
    }
    w.finalize().unwrap();
}

fn film(p: &Path, sekunden: u32) {
    let mut daten = Vec::<u8>::new();
    for (len, art) in [(36u32, b"moov"), (28, b"mvhd")] {
        daten.extend(len.to_be_bytes());
        daten.extend(art);
    }
    for n in [0, sekunden + 2_082_844_800, 0, 1000, 12345] {
        daten.extend(n.to_be_bytes());
    }
    fs::write(p, daten).unwrap();
}

#[test]
fn umbenannt_zweite_quelle_und_alle_neuen_zweimal() {
    let t = Test::neu();
    let mut a = t.quelle("a");
    let projekt = t.store.folder_save(None, "Projekt", None).unwrap();
    a.projekt_id = Some(projekt.id.clone());
    a.ab_ms = Some(123);
    a.dauerbestaetigt_ms = Some(124);
    speichern(t.dir.path(), a.clone()).unwrap();
    let gespeichert = liste(t.dir.path()).unwrap();
    // Speichern allein darf die Automatik nie einrichten (nur `automatik_setzen`).
    assert_eq!(gespeichert[0].ab_ms, None);
    assert_eq!(gespeichert[0].dauerbestaetigt_ms, None);
    let b = t.quelle("b");
    let original = Path::new(&a.pfad).join("a.wav");
    let kopie = Path::new(&b.pfad).join("b.wav");
    wav(&original, 1);
    fs::copy(&original, &kopie).unwrap();
    let scan = bestand(t.dir.path(), &t.store, &t.job, &[]).unwrap();
    assert_eq!(scan.aufnahmen.len(), 1);
    assert_eq!(scan.aufnahmen[0].zustand, Zustand::Neu);
    assert_eq!(scan.aufnahmen[0].dauer_ms, Some(100));
    assert!(matches!(
        scan.aufnahmen[0].zeitquelle,
        Some(Zeitquelle::Aenderungszeit)
    ));
    let ids = alle(t.dir.path(), &t.store, &t.job, &[], true).unwrap();
    assert_eq!(ids.len(), 1);
    assert_eq!(
        t.store.meeting_folder_ids(&ids[0]).unwrap(),
        vec![projekt.id]
    );
    assert!(alle(t.dir.path(), &t.store, &t.job, &[], true)
        .unwrap()
        .is_empty());
    assert_eq!(t.store.queue_rows().unwrap().len(), 1);
    fs::remove_file(original).unwrap();
    let neu = Path::new(&b.pfad).join("neu.wav");
    fs::rename(kopie, &neu).unwrap();
    let treffer = t.pruefen(&neu);
    assert_eq!(treffer.zustand, Zustand::InWarteschlange);
    assert_eq!(treffer.meeting_id, Some(ids[0].clone()));
    let m = t.store.get_meeting(&ids[0]).unwrap().unwrap();
    assert_eq!(
        m.started_at,
        scan.aufnahmen[0].beginn_ms.map(|ms| ms / 1000)
    );
    assert_eq!(
        fs::read(m.source_path.unwrap()).unwrap(),
        fs::read(neu).unwrap()
    );
}

#[test]
fn papierkorb_und_geloeschte_quelle_mit_cache() {
    let t = Test::neu();
    let p = t.pfad("alt.wav");
    let kopie = t.pfad("anders.wav");
    wav(&p, 2);
    fs::copy(&p, &kopie).unwrap();
    let id = t.alt(&p);
    assert_eq!(t.pruefen(&kopie).zustand, Zustand::Vorhanden);
    fs::remove_file(p).unwrap();
    t.store.soft_delete_meeting(&id).unwrap();
    let a = t.pruefen(&kopie);
    assert_eq!(a.zustand, Zustand::Papierkorb);
    assert_eq!(a.meeting_id, Some(id));
    assert_eq!(a.titel.as_deref(), Some("Termin"));
}

#[test]
fn teil_einer_zusammengelegten_besprechung() {
    let t = Test::neu();
    let ziel = t.alt(&t.pfad("erste.wav"));
    let p = t.pfad("zweite.wav");
    wav(&p, 3);
    t.store.get_connection().unwrap().execute(
        "INSERT INTO meeting_parts (meeting_id,part_index,title,source_path,offset_ms,duration_ms,created_at)
         VALUES (?1,1,'Teil',?2,100,100,1)", rusqlite::params![ziel,p.to_str().unwrap()]
    ).unwrap();
    let a = t.pruefen(&p);
    assert_eq!(a.zustand, Zustand::Vorhanden);
    assert_eq!(a.meeting_id, Some(ziel));
}

#[test]
fn name_und_dauer_sind_nur_ein_verdacht() {
    let t = Test::neu();
    let id = t.alt(&t.pfad("weg/a.wav"));
    t.store.set_audio_paths(&id, None, None, Some(100)).unwrap();
    let p = t.pfad("a.wav");
    wav(&p, 4);
    assert_eq!(t.pruefen(&p).zustand, Zustand::VermutlichVorhanden);
}

#[test]
fn icloud_und_onedrive_platzhalter_ohne_lesezugriff() {
    let t = Test::neu();
    let q = t.quelle("cloud");
    let mut pfade = Vec::new();
    for (name, attr, tag) in [
        (
            "icloud.m4a",
            eintrag::ATTR_RECALL_ON_DATA_ACCESS,
            0x9000_101a,
        ),
        ("onedrive.wav", eintrag::ATTR_OFFLINE, 0x9000_001a),
        ("online.mp4", eintrag::ATTR_RECALL_ON_OPEN, 0x9000_001a),
    ] {
        let p = Path::new(&q.pfad).join(name);
        fs::write(&p, b"test").unwrap();
        naht::setzen(&p, attr | eintrag::ATTR_REPARSE_POINT, tag);
        pfade.push(p);
    }
    let liste = bestand(t.dir.path(), &t.store, &t.job, &[]).unwrap();
    assert_eq!(liste.aufnahmen.len(), 3);
    for a in liste.aufnahmen {
        assert_eq!(a.zustand, Zustand::NurOnline);
        assert!(a.sha256.is_none());
        assert_eq!(naht::stufe2_aufrufe(Path::new(&a.pfad)), 0);
    }
    assert!(pfade.iter().all(|p| naht::stufe2_aufrufe(p) == 0));
    naht::leeren();
}

#[test]
fn datei_aendert_sich_beim_hashen() {
    let t = Test::neu();
    let p = t.pfad("wechsel.wav");
    wav(&p, 1);
    let r = scan::roh(&p).unwrap();
    let einmal = AtomicBool::new(false);
    let h = scan::hash(&p, r, &|| {
        if !einmal.swap(true, Ordering::Relaxed) {
            // Der Schreibzugriff ist unter Windows am offenen Handle gesperrt.
            // Eine geaenderte Kennung simuliert dort den Austausch am Namen.
            #[cfg(windows)]
            naht::id_folge(&p, &[(42, 42)]);
            #[cfg(not(windows))]
            fs::write(&p, b"neu").unwrap();
        }
        false
    });
    naht::leeren();
    assert!(einmal.load(Ordering::Relaxed));
    assert!(h.is_err());
}

#[test]
fn beschaedigtes_json_bleibt_erhalten() {
    let t = Test::neu();
    let q = t.quelle("a");
    let datei = t.pfad("meeting-sources.json");
    fs::write(&datei, b"{").unwrap();
    assert_eq!(speichern(t.dir.path(), q).err().unwrap(), "json_ungueltig");
    assert_eq!(fs::read(datei).unwrap(), b"{");
    let cache = t.pfad("meeting-source-hashes.json");
    fs::write(&cache, b"null").unwrap();
    assert_eq!(
        pfade(t.dir.path(), &t.store, &t.job, vec![]).err().unwrap(),
        "json_ungueltig"
    );
    assert_eq!(fs::read(cache).unwrap(), b"null");
}

#[test]
fn gruppe_vormerken_in_aufnahme_reihenfolge() {
    let t = Test::neu();
    let erste = t.pfad("z.m4a");
    let zweite = t.pfad("a.m4a");
    film(&erste, 1_700_000_000);
    film(&zweite, 1_700_000_100);
    let b = pfade(
        t.dir.path(),
        &t.store,
        &t.job,
        vec![
            zweite.to_str().unwrap().into(),
            erste.to_str().unwrap().into(),
        ],
    )
    .unwrap();
    assert_eq!(
        b.gruppen,
        vec![vec![
            erste.to_str().unwrap().to_string(),
            zweite.to_str().unwrap().to_string()
        ]]
    );
    assert!(t.store.queue_rows().unwrap().is_empty());
    let auswahl = b
        .aufnahmen
        .into_iter()
        .map(|a| {
            assert_eq!(a.dauer_ms, Some(12345));
            assert!(matches!(a.zeitquelle, Some(Zeitquelle::Metadaten)));
            Auswahl {
                pfad: a.pfad,
                sha256: a.sha256.unwrap(),
            }
        })
        .collect();
    let ids = super::auswahl(t.dir.path(), &t.store, &t.job, auswahl, None, true, true).unwrap();
    let wartend = t.store.queue_rows().unwrap();
    assert_eq!(
        wartend
            .into_iter()
            .map(|r| r.meeting_id)
            .collect::<Vec<_>>(),
        ids
    );
    assert_eq!(
        t.store.append_pending_of(&ids[0]).unwrap()[0].meeting_id,
        ids[1]
    );
    let ziel = t.store.get_meeting(&ids[0]).unwrap().unwrap();
    assert_eq!(ziel.started_at, Some(1_700_000_000));
    assert_eq!(ziel.title, "z");
    for id in &ids {
        t.store.queue_finish(id).unwrap();
        let audio = t.pfad(&format!("{id}.wav"));
        wav(&audio, 5);
        t.store
            .set_audio_paths(id, audio.to_str(), None, Some(100))
            .unwrap();
        t.store.set_status(id, MeetingStatus::Ready).unwrap();
    }
    parts::merge_into_first(&t.store, &ids, t.dir.path()).unwrap();
    assert_eq!(t.store.meeting_parts(&ids[0]).unwrap().len(), 2);
    assert_eq!(
        t.store.meeting_parts(&ids[0]).unwrap()[0].source_path,
        ziel.source_path
    );
    assert!(t.store.get_meeting(&ids[1]).unwrap().is_none());
    assert_eq!(t.pruefen(&zweite).meeting_id, Some(ids[0].clone()));
}

#[test]
fn kalender_oder_pause_bis_dreissig_minuten() {
    let aufnahme = |ms: i64| Aufnahme {
        quelle_id: None,
        pfad: ms.to_string(),
        name: String::new(),
        groesse: None,
        beginn_ms: Some(ms),
        zeitquelle: None,
        dauer_ms: Some(1000),
        sha256: None,
        zustand: Zustand::Neu,
        meeting_id: None,
        titel: None,
    };
    let a = aufnahme(0i64);
    let b = aufnahme(1_801_000);
    let c = aufnahme(3_602_001);
    let liste = [&a, &b, &c];
    assert_eq!(
        vorschlaege(&liste, &[]),
        vec![vec![a.pfad.clone(), b.pfad.clone()]]
    );
    let termin = CalEvent {
        key: "t".into(),
        source_id: "s".into(),
        uid: "u".into(),
        title: "test".into(),
        starts_at: 1_801_000,
        ends_at: 4_000_000,
        all_day: false,
        cancelled: false,
        location: None,
        join_url: None,
        description: None,
        instance_start: None,
        attendees: vec![],
    };
    assert_eq!(vorschlaege(&liste, &[termin])[0].len(), 3);
}

#[test]
fn abbruch_und_feste_fehlercodes() {
    let t = Test::neu();
    let p = t.pfad("privat.wav");
    wav(&p, 1);
    assert!(abbrechen(&t.job.id));
    let err = pfade(
        t.dir.path(),
        &t.store,
        &t.job,
        vec![p.to_str().unwrap().into()],
    )
    .err()
    .unwrap();
    assert_eq!(err, "abgebrochen");
    assert!(t.store.queue_rows().unwrap().is_empty());
}

#[test]
fn ersetzte_aufnahme_und_fehlende_einwilligung() {
    let t = Test::neu();
    let p = t.pfad("vertraulich.wav");
    wav(&p, 1);
    let a = t.pruefen(&p);
    let auswahl = || {
        vec![Auswahl {
            pfad: a.pfad.clone(),
            sha256: a.sha256.clone().unwrap(),
        }]
    };
    assert_eq!(
        super::auswahl(
            t.dir.path(),
            &t.store,
            &t.job,
            auswahl(),
            None,
            false,
            false
        )
        .unwrap_err(),
        "einwilligung_fehlt"
    );
    wav(&p, 2);
    assert_eq!(
        super::auswahl(t.dir.path(), &t.store, &t.job, auswahl(), None, false, true).unwrap_err(),
        "bestand_geaendert"
    );
    assert!(t.store.queue_rows().unwrap().is_empty());
}

#[test]
fn keine_unbelegten_formate_oder_verknuepfungen() {
    let t = Test::neu();
    let q = t.quelle("a");
    for ext in ["qta", "caf", "amr", "3gp"] {
        fs::write(Path::new(&q.pfad).join(format!("datei.{ext}")), b"test").unwrap();
    }
    let p = Path::new(&q.pfad).join("link.wav");
    fs::write(&p, b"test").unwrap();
    naht::setzen(
        &p,
        eintrag::ATTR_REPARSE_POINT,
        eintrag::REPARSE_TAG_SYMLINK,
    );
    let b = bestand(t.dir.path(), &t.store, &t.job, &[]).unwrap();
    naht::leeren();
    assert_eq!(b.aufnahmen.len(), 1);
    assert_eq!(b.aufnahmen[0].zustand, Zustand::NichtLesbar);
}

// ---- K2: Automatik ----------------------------------------------------------

impl Test {
    /// Zwei Takte: im ersten wird die neue Datei gesehen, im zweiten geladen.
    fn takte(&self, automatik: &mut Automatik) -> Vec<String> {
        let mut neu = Vec::new();
        for _ in 0..2 {
            neu.extend(
                automatik
                    .takt(self.dir.path(), &self.store, None, &|_| false)
                    .unwrap(),
            );
        }
        neu
    }

    fn auto(&self, id: &str) -> AutoStand {
        auto_stand()
            .into_iter()
            .find(|s| s.quelle_id == id)
            .unwrap_or_default()
    }
}

/// Der Takt teilt sich Auftrag und Anzeige mit allen Quellen: ein Test zur Zeit.
static EINZELN: Mutex<()> = Mutex::new(());

#[test]
fn automatik_laedt_nur_neues_und_jeden_inhalt_genau_einmal() {
    let _einzeln = EINZELN.lock().unwrap_or_else(|e| e.into_inner());
    let t = Test::neu();
    let q = t.quelle("aufnahmen");
    let ordner = t.pfad("aufnahmen");
    wav(&ordner.join("alt.wav"), 1);
    assert_eq!(
        automatik_setzen(t.dir.path(), &q.id, true, false, false)
            .err()
            .as_deref(),
        Some("einwilligung_fehlt")
    );
    let q = automatik_setzen(t.dir.path(), &q.id, true, false, true).unwrap();
    assert!(q.automatisch && q.ab_ms.is_some());

    let mut a = Automatik::default();
    assert!(t.takte(&mut a).is_empty(), "der Bestand gilt als bekannt");
    fs::rename(ordner.join("alt.wav"), ordner.join("umbenannt.wav")).unwrap();
    assert!(t.takte(&mut a).is_empty(), "umbenannt ist nicht neu");

    wav(&ordner.join("neu.wav"), 2);
    let ids = t.takte(&mut a);
    assert_eq!(ids.len(), 1);
    let m = t.store.get_meeting(&ids[0]).unwrap().unwrap();
    assert_eq!(
        m.consent_confirmed_at,
        q.dauerbestaetigt_ms.map(|ms| ms / 1000)
    );
    assert_eq!(t.auto(&q.id).geladen, 1);

    // Neustart der App, dann eine Kopie desselben Inhalts unter anderem Namen.
    let mut a = Automatik::default();
    assert!(t.takte(&mut a).is_empty());
    std::thread::sleep(std::time::Duration::from_millis(20));
    wav(&ordner.join("kopie.wav"), 2);
    assert!(t.takte(&mut a).is_empty());

    // Endgueltig geloescht: derselbe Inhalt kommt auch als neue Datei nicht wieder.
    let conn = t.store.get_connection().unwrap();
    conn.execute("DELETE FROM import_queue", []).unwrap();
    conn.execute("DELETE FROM meetings WHERE id = ?1", [&ids[0]])
        .unwrap();
    wav(&ordner.join("noch-einmal.wav"), 2);
    assert!(t.takte(&mut a).is_empty());

    automatik_setzen(t.dir.path(), &q.id, false, false, false).unwrap();
    wav(&ordner.join("spaeter.wav"), 3);
    assert!(t.takte(&mut a).is_empty(), "ausgeschaltet");
}

#[test]
fn automatik_holt_nach_absturz_nur_den_vermerk_nach() {
    let _einzeln = EINZELN.lock().unwrap_or_else(|e| e.into_inner());
    let t = Test::neu();
    let q = t.quelle("aufnahmen");
    automatik_setzen(t.dir.path(), &q.id, true, false, true).unwrap();
    wav(&t.pfad("aufnahmen").join("neu.wav"), 4);
    let ids = t.takte(&mut Automatik::default());
    assert_eq!(ids.len(), 1);
    // Abgestuerzt zwischen Einreihen und Vermerk.
    storage::stand_aendern(t.dir.path(), |s| {
        s.erledigt.clear();
        s.quellen.values_mut().for_each(|m| m.clear());
    })
    .unwrap();
    assert!(t.takte(&mut Automatik::default()).is_empty());
    let stand = storage::stand(t.dir.path()).unwrap();
    assert_eq!((stand.erledigt.len(), stand.quellen[&q.id].len()), (1, 1));
}

#[test]
fn automatik_mit_bestand_und_belegtem_ordner() {
    let _einzeln = EINZELN.lock().unwrap_or_else(|e| e.into_inner());
    let t = Test::neu();
    let q = t.quelle("aufnahmen");
    wav(&t.pfad("aufnahmen").join("eins.wav"), 5);
    wav(&t.pfad("aufnahmen").join("zwei.wav"), 6);
    automatik_setzen(t.dir.path(), &q.id, true, true, true).unwrap();
    let mut a = Automatik::default();
    for _ in 0..2 {
        assert!(a
            .takt(t.dir.path(), &t.store, None, &|_| true)
            .unwrap()
            .is_empty());
    }
    assert_eq!(t.auto(&q.id).fehler.as_deref(), Some("ordner_im_ablauf"));
    assert_eq!(t.takte(&mut a).len(), 2);
    assert_eq!(t.auto(&q.id).fehler, None);
}

#[test]
fn speichern_schaltet_die_automatik_nicht() {
    let _einzeln = EINZELN.lock().unwrap_or_else(|e| e.into_inner());
    let t = Test::neu();
    let mut q = t.quelle("aufnahmen");
    q.automatisch = true;
    q.dauerbestaetigt_ms = Some(1);
    let q = speichern(t.dir.path(), q).unwrap();
    assert!(!q.automatisch && q.dauerbestaetigt_ms.is_none());
    let mut q = automatik_setzen(t.dir.path(), &q.id, true, false, true).unwrap();
    q.name = "Neuer Name".into();
    q.automatisch = false;
    let mut q = speichern(t.dir.path(), q).unwrap();
    assert!(q.automatisch, "Umbenennen laesst sie an");
    fs::create_dir(t.pfad("anderer")).unwrap();
    q.pfad = t.pfad("anderer").to_str().unwrap().into();
    assert!(!speichern(t.dir.path(), q).unwrap().automatisch);
}

#[test]
fn befehle_des_nutzers_gehen_der_automatik_vor() {
    let _einzeln = EINZELN.lock().unwrap_or_else(|e| e.into_inner());
    let (tx, rx) = std::sync::mpsc::channel();
    let takt = std::thread::spawn(move || {
        let job = Auftrag::neu(automatik::AUFTRAG.into(), None).unwrap();
        // Andere Tests halten die Sperre kurz selbst.
        loop {
            let r = job.ausfuehren(|| {
                tx.send(()).unwrap();
                loop {
                    job.pruefen()?;
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                #[allow(unreachable_code)]
                Ok(())
            });
            if r.as_ref().err().map(String::as_str) != Some("beschaeftigt") {
                return r;
            }
        }
    });
    rx.recv().unwrap();
    let nutzer = Auftrag::neu(Ulid::new().to_string(), None).unwrap();
    assert_eq!(nutzer.ausfuehren(|| Ok(7)), Ok(7));
    assert_eq!(takt.join().unwrap(), Err("abgebrochen".into()));
}
