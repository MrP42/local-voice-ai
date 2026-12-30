use super::*;
use crate::ablage::eintrag::{self, naht};
use crate::managers::meetings::{
    parts,
    store::{MeetingSource, MeetingStatus},
};
use std::fs;
use std::path::{Path, PathBuf};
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
            &self.store,
            Quelle {
                id: String::new(),
                pfad: p.to_str().unwrap().into(),
                name: name.into(),
                projekt_id: None,
                automatisch: false,
                ab_ms: None,
                dauerbestaetigt_ms: None,
                generation: 0,
            },
        )
        .unwrap()
    }

    fn pruefen(&self, pfad: &Path) -> Aufnahme {
        pfade(&self.store, &self.job, vec![pfad.to_str().unwrap().into()])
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

/// Zuletzt geaendert vor einer Stunde: die Aufnahme lag schon da, als das Gespraech entstand.
fn aelter(p: &Path) {
    fs::File::options()
        .write(true)
        .open(p)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - Duration::from_secs(3600))
        .unwrap();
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
    speichern(&t.store, a.clone()).unwrap();
    let gespeichert = liste(&t.store).unwrap();
    // Speichern allein darf die Automatik nie einrichten (nur `automatik_setzen`).
    assert_eq!(gespeichert[0].ab_ms, None);
    assert_eq!(gespeichert[0].dauerbestaetigt_ms, None);
    let b = t.quelle("b");
    let original = Path::new(&a.pfad).join("a.wav");
    let kopie = Path::new(&b.pfad).join("b.wav");
    wav(&original, 1);
    fs::copy(&original, &kopie).unwrap();
    let scan = bestand(&t.store, &t.job, &[]).unwrap();
    assert_eq!(scan.aufnahmen.len(), 1);
    assert_eq!(scan.aufnahmen[0].zustand, Zustand::Neu);
    assert_eq!(scan.aufnahmen[0].dauer_ms, Some(100));
    assert!(matches!(
        scan.aufnahmen[0].zeitquelle,
        Some(Zeitquelle::Aenderungszeit)
    ));
    let ids = alle(&t.store, &t.job, &[], true).unwrap();
    assert_eq!(ids.len(), 1);
    assert_eq!(
        t.store.meeting_folder_ids(&ids[0]).unwrap(),
        vec![projekt.id]
    );
    assert!(alle(&t.store, &t.job, &[], true).unwrap().is_empty());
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
    let (p, kopie) = (t.pfad("alt.wav"), t.pfad("anders.wav"));
    wav(&p, 2);
    fs::copy(&p, &kopie).unwrap();
    let ids = super::auswahl(&t.store, &t.job, t.wahl(&[&p]), None, false, true).unwrap();
    t.store.queue_finish(&ids[0]).unwrap();
    assert_eq!(t.pruefen(&kopie).zustand, Zustand::Vorhanden);
    fs::remove_file(p).unwrap();
    t.store.soft_delete_meeting(&ids[0]).unwrap();
    assert!(nach_loeschen(&t.store));
    let a = t.pruefen(&kopie);
    assert_eq!(a.zustand, Zustand::Papierkorb);
    assert_eq!((a.meeting_id, a.titel), (None, None), "nur der Inhalt");
}

/// Abnahme 1: am Pfad eines frueheren Imports liegt eine andere Aufnahme, gleich lang und mit
/// aelterer Zeit. Nichts davon belegt sie, also ein Verdacht, der nicht sperrt.
#[test]
fn eine_ersetzte_quelle_ist_nur_ein_verdacht() {
    let t = Test::neu();
    let p = t.pfad("rekorder.wav");
    let id = t.alt(&p);
    t.store.set_audio_paths(&id, None, None, Some(100)).unwrap();
    wav(&p, 7);
    aelter(&p);
    assert_eq!(t.pruefen(&p).zustand, Zustand::VermutlichVorhanden);
    let kopie = t.pfad("unter-anderem-namen.wav");
    fs::copy(&p, &kopie).unwrap();
    assert_eq!(t.pruefen(&kopie).zustand, Zustand::Neu, "nichts gelernt");
    let ids = super::auswahl(&t.store, &t.job, t.wahl(&[&p]), None, false, true).unwrap();
    assert_eq!(ids.len(), 1, "ausdruecklich gewaehlt");
    // Geloescht wird das alte Gespraech: sein unbelegter Inhalt sperrt nichts.
    let andere = t.pfad("zweiter.wav");
    let id = t.alt(&andere);
    t.store.set_audio_paths(&id, None, None, Some(100)).unwrap();
    wav(&andere, 8);
    aelter(&andere);
    assert_eq!(t.pruefen(&andere).zustand, Zustand::VermutlichVorhanden);
    t.store.soft_delete_meeting(&id).unwrap();
    assert!(nach_loeschen(&t.store));
    assert_eq!(t.pruefen(&andere).zustand, Zustand::Neu);
}

impl Test {
    fn wahl(&self, pfade: &[&Path]) -> Vec<Auswahl> {
        let einzeln = |p: &&Path| {
            let a = self.pruefen(p);
            Auswahl {
                pfad: a.pfad,
                sha256: a.sha256.unwrap(),
            }
        };
        pfade.iter().map(einzeln).collect()
    }

    fn kopien(&self) -> usize {
        fs::read_dir(self.pfad(ORDNER)).map_or(0, |d| d.count())
    }

    fn zahl(&self, tabelle: &str) -> i64 {
        self.store
            .get_connection()
            .unwrap()
            .query_row(&format!("SELECT COUNT(*) FROM {tabelle}"), [], |r| r.get(0))
            .unwrap()
    }

    fn sql(&self, sql: &str) {
        self.store
            .get_connection()
            .unwrap()
            .execute_batch(sql)
            .unwrap();
    }
}

/// Codex 2: bricht das Anlegen in der Mitte ab, bleibt nichts zurueck, weder Gespraech noch Kopie.
#[test]
fn mehrere_aufnahmen_ganz_oder_gar_nicht() {
    let t = Test::neu();
    let (a, b) = (t.pfad("a.wav"), t.pfad("b.wav"));
    wav(&a, 1);
    wav(&b, 2);
    let leer = |t: &Test| {
        for tabelle in ["meetings", "import_queue", "meeting_append_pending"] {
            assert_eq!(t.zahl(tabelle), 0, "{tabelle}");
        }
        assert_eq!(t.kopien(), 0);
    };
    t.sql(
        "CREATE TRIGGER halt BEFORE INSERT ON meeting_append_pending
         BEGIN SELECT RAISE(ABORT, 'test'); END",
    );
    let wahl = t.wahl(&[&a, &b]);
    assert_eq!(
        super::auswahl(&t.store, &t.job, wahl, None, true, true).unwrap_err(),
        "warteschlange"
    );
    leer(&t);
    t.sql(
        "DROP TRIGGER halt;
         CREATE TRIGGER halt BEFORE INSERT ON import_queue
         WHEN (SELECT COUNT(*) FROM import_queue) > 0
         BEGIN SELECT RAISE(ABORT, 'test'); END",
    );
    let wahl = t.wahl(&[&a, &b]);
    assert!(super::auswahl(&t.store, &t.job, wahl, None, false, true).is_err());
    leer(&t);
    t.sql("DROP TRIGGER halt");
    let wahl = t.wahl(&[&a, &b]);
    let ids = super::auswahl(&t.store, &t.job, wahl, None, true, true).unwrap();
    assert_eq!((ids.len(), t.kopien()), (2, 2));
}

/// Codex 3: mit dem Gespraech gehen Kopie und Name; ein Fingerabdruck verhindert den Reimport.
#[test]
fn loeschen_nimmt_kopie_und_namen_mit() {
    let t = Test::neu();
    let p = t.pfad("Vertrauliches Gespraech.wav");
    wav(&p, 9);
    let ids = super::auswahl(&t.store, &t.job, t.wahl(&[&p]), None, false, true).unwrap();
    assert_eq!(t.kopien(), 1);
    t.store.queue_finish(&ids[0]).unwrap();
    // Nur der Ton: die Kopie geht, das Gespraech bleibt bekannt.
    assert_eq!(
        kopien_loeschen(&t.store, &ids[0]),
        (0, true),
        "noch gebraucht"
    );
    t.sql("UPDATE meetings SET audio_state = 'deleted'");
    assert_eq!(kopien_loeschen(&t.store, &ids[0]), (1, true));
    assert_eq!(t.kopien(), 0);
    assert_eq!(t.pruefen(&p).meeting_id, Some(ids[0].clone()));

    let andere = t.pfad("Zweites Gespraech.wav");
    wav(&andere, 10);
    let zweite = super::auswahl(&t.store, &t.job, t.wahl(&[&andere]), None, false, true).unwrap();
    for id in [&ids[0], &zweite[0]] {
        t.store.soft_delete_meeting(id).unwrap();
    }
    assert!(nach_loeschen(&t.store));
    assert_eq!(t.kopien(), 0);
    let namen = t.zahl("import_copies WHERE path LIKE '%Gespraech%'")
        + t.zahl(
            "meetings WHERE title <> '' OR source_path IS NOT NULL OR metadata_json IS NOT NULL",
        );
    assert_eq!((namen, t.zahl("import_copies")), (0, 0));
    assert_eq!(t.pruefen(&p).zustand, Zustand::Papierkorb);
    assert_eq!(t.pruefen(&andere).zustand, Zustand::Papierkorb);
    assert!(
        p.exists() && andere.exists(),
        "die Dateien des Nutzers bleiben"
    );
}

/// Codex 4: dieselbe Aufnahme aus zwei Ordnern, beide angekreuzt.
#[test]
fn gleicher_inhalt_in_zwei_ordnern_wird_einmal_geladen() {
    let t = Test::neu();
    let (a, b) = (t.pfad("a.wav"), t.pfad("b.wav"));
    wav(&a, 1);
    fs::copy(&a, &b).unwrap();
    let wahl = t.wahl(&[&a, &b]);
    let ids = super::auswahl(&t.store, &t.job, wahl, None, true, true).unwrap();
    assert_eq!(ids.len(), 1);
    assert_eq!(t.zahl("meeting_append_pending"), 0);
}

/// Codex 7: Netzpfade werden nur als Text verglichen, Verknuepfungen nicht verfolgt.
#[test]
fn ordnervergleich_ruft_keine_netzpfade_auf() {
    let t = Test::neu();
    let a = t.pfad("a");
    fs::create_dir(&a).unwrap();
    assert!(gleicher_ordner(&a, &a.join(".")));
    assert!(!gleicher_ordner(&a, &t.pfad("b")));
    let netz = Path::new(r"\\server\freigabe");
    assert!(gleicher_ordner(netz, Path::new(r"\\Server\Freigabe")));
    assert!(!gleicher_ordner(netz, &a));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&a, t.pfad("link")).unwrap();
        assert!(!gleicher_ordner(&a, &t.pfad("link")));
    }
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
    let liste = bestand(&t.store, &t.job, &[]).unwrap();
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
fn gruppe_vormerken_in_aufnahme_reihenfolge() {
    let t = Test::neu();
    let erste = t.pfad("z.m4a");
    let zweite = t.pfad("a.m4a");
    film(&erste, 1_700_000_000);
    film(&zweite, 1_700_000_100);
    let b = pfade(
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
    let ids = super::auswahl(&t.store, &t.job, auswahl, None, true, true).unwrap();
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
    let err = pfade(&t.store, &t.job, vec![p.to_str().unwrap().into()])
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
        super::auswahl(&t.store, &t.job, auswahl(), None, false, false).unwrap_err(),
        "einwilligung_fehlt"
    );
    wav(&p, 2);
    assert_eq!(
        super::auswahl(&t.store, &t.job, auswahl(), None, false, true).unwrap_err(),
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
    let b = bestand(&t.store, &t.job, &[]).unwrap();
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
            neu.extend(automatik.takt(&self.store, None, &|_| false).unwrap());
        }
        neu
    }

    fn einschalten(&self) -> (Quelle, PathBuf) {
        let q = self.quelle("aufnahmen");
        let q = automatik_setzen(&self.store, &q.id, true, false, true, None).unwrap();
        (q, self.pfad("aufnahmen"))
    }

    fn auto(&self, id: &str) -> AutoStand {
        auto_stand()
            .into_iter()
            .find(|s| s.quelle_id == id)
            .unwrap_or_default()
    }
}

/// Ohne Wartezeit: sie haben ihre eigenen Tests.
fn flink() -> Automatik {
    let mut a = Automatik::default();
    (a.ruhe, a.ruhe_ungewiss) = (Duration::ZERO, Duration::ZERO);
    a
}

/// Codex 5: eine Aufnahme, die noch geschrieben wird, laedt erst, wenn sie fertig ist.
#[test]
fn eine_halbe_aufnahme_wartet() {
    let _einzeln = EINZELN.lock().unwrap_or_else(|e| e.into_inner());
    let t = Test::neu();
    let (q, ordner) = t.einschalten();
    let (fertig, p) = (t.pfad("fertig.wav"), ordner.join("a.wav"));
    wav(&fertig, 1);
    let ganz = fs::read(&fertig).unwrap();
    fs::write(&p, &ganz[..ganz.len() / 2]).unwrap();
    let mut a = flink();
    a.ruhe_ungewiss = Duration::from_secs(600);
    assert!(t.takte(&mut a).is_empty());
    assert_eq!(t.auto(&q.id).nicht_lesbar, 0, "noch kein Fehler");
    a.ruhe_ungewiss = Duration::ZERO;
    assert!(t.takte(&mut a).is_empty());
    assert_eq!(t.auto(&q.id).nicht_lesbar, 1, "aber irgendwann sichtbar");
    fs::write(&p, &ganz).unwrap();
    assert_eq!(t.takte(&mut a).len(), 1);

    // Auch eine vollstaendige Datei liegt erst eine Weile still.
    wav(&ordner.join("b.wav"), 2);
    let mut a = Automatik::default();
    assert!(a.ruhe >= Duration::from_secs(30));
    assert!(t.takte(&mut a).is_empty());
}

#[test]
fn vollstaendigkeit_aus_dem_container() {
    let t = Test::neu();
    let p = t.pfad("a");
    let urteil = |daten: &[u8]| {
        fs::write(&p, daten).unwrap();
        media::vollstaendig(&mut fs::File::open(&p).unwrap()).unwrap()
    };
    let film = t.pfad("film.m4a");
    super::tests::film(&film, 1_700_000_000);
    let moov = fs::read(&film).unwrap();
    let kasten = |art: &[u8; 4], len: u32, n: usize| {
        let mut b = len.to_be_bytes().to_vec();
        b.extend(art);
        b.resize(n, 0);
        b
    };
    let mdat = kasten(b"mdat", 64, 64);
    assert_eq!(urteil(&[mdat.clone(), moov.clone()].concat()), Some(true));
    assert_eq!(urteil(&mdat), Some(false), "ohne Index");
    assert_eq!(
        urteil(&kasten(b"mdat", 640, 64)),
        Some(false),
        "abgeschnitten"
    );
    assert_eq!(urteil(&kasten(b"mdat", 0, 64)), None, "bis zum Dateiende");
    let stuecke = [moov, kasten(b"moof", 16, 16)].concat();
    assert_eq!(urteil(&stuecke), None, "in Stuecken geschrieben");
    assert_eq!(urteil(b"ID3 irgendein MP3"), None);
    assert_eq!(urteil(b""), Some(false));
}

/// Codex 5: gleiche Groesse und Zeit wie eine verschwundene Datei, aber eine andere Aufnahme.
#[test]
fn gleiche_groesse_und_zeit_sind_keine_umbenennung() {
    let _einzeln = EINZELN.lock().unwrap_or_else(|e| e.into_inner());
    let t = Test::neu();
    let q = t.quelle("aufnahmen");
    let ordner = t.pfad("aufnahmen");
    let (alt, neu) = (ordner.join("alt.wav"), ordner.join("neu.wav"));
    let zeit = std::time::SystemTime::now() - Duration::from_secs(3600);
    let stempeln = |p: &Path| {
        let f = fs::File::options().write(true).open(p).unwrap();
        f.set_modified(zeit).unwrap();
    };
    wav(&alt, 1);
    stempeln(&alt);
    automatik_setzen(&t.store, &q.id, true, false, true, None).unwrap();
    // Erst anlegen, dann loeschen: sonst vergibt das Dateisystem dieselbe Kennung erneut.
    wav(&neu, 2);
    stempeln(&neu);
    fs::remove_file(&alt).unwrap();
    assert_eq!(t.takte(&mut flink()).len(), 1);
}

/// Auflage A: eine Dauerbestaetigung ist als solche gekennzeichnet, mit Bezug zum Ordner.
#[test]
fn ordnerbestaetigung_steht_am_gespraech() {
    let _einzeln = EINZELN.lock().unwrap_or_else(|e| e.into_inner());
    let t = Test::neu();
    let (q, ordner) = t.einschalten();
    wav(&ordner.join("a.wav"), 1);
    let ids = t.takte(&mut flink());
    let erwartet = Ordnerbestaetigung {
        quelle_id: q.id,
        quelle_name: q.name,
        bestaetigt_ms: q.dauerbestaetigt_ms.unwrap(),
    };
    assert_eq!(ordnerbestaetigung(&t.store, &ids[0]), Ok(Some(erwartet)));
    let p = t.pfad("einzeln.wav");
    wav(&p, 2);
    let ids = super::auswahl(&t.store, &t.job, t.wahl(&[&p]), None, false, true).unwrap();
    assert_eq!(ordnerbestaetigung(&t.store, &ids[0]), Ok(None));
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
        automatik_setzen(&t.store, &q.id, true, false, false, None)
            .err()
            .as_deref(),
        Some("einwilligung_fehlt")
    );
    let q = automatik_setzen(&t.store, &q.id, true, false, true, None).unwrap();
    assert!(q.automatisch && q.ab_ms.is_some());

    let mut a = flink();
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
    let mut a = flink();
    assert!(t.takte(&mut a).is_empty());
    std::thread::sleep(std::time::Duration::from_millis(20));
    wav(&ordner.join("kopie.wav"), 2);
    assert!(t.takte(&mut a).is_empty());

    // Geloescht: derselbe Inhalt kommt auch als neue Datei nicht wieder, auch nach Neustart.
    t.store.soft_delete_meeting(&ids[0]).unwrap();
    assert!(nach_loeschen(&t.store));
    let mut a = flink();
    wav(&ordner.join("noch-einmal.wav"), 2);
    assert!(t.takte(&mut a).is_empty());

    automatik_setzen(&t.store, &q.id, false, false, false, None).unwrap();
    wav(&ordner.join("spaeter.wav"), 3);
    assert!(t.takte(&mut a).is_empty(), "ausgeschaltet");
}

#[test]
fn automatik_mit_bestand_und_belegtem_ordner() {
    let _einzeln = EINZELN.lock().unwrap_or_else(|e| e.into_inner());
    let t = Test::neu();
    let q = t.quelle("aufnahmen");
    wav(&t.pfad("aufnahmen").join("eins.wav"), 5);
    wav(&t.pfad("aufnahmen").join("zwei.wav"), 6);
    automatik_setzen(&t.store, &q.id, true, true, true, None).unwrap();
    let mut a = flink();
    for _ in 0..2 {
        assert!(a.takt(&t.store, None, &|_| true).unwrap().is_empty());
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
    let q = speichern(&t.store, q).unwrap();
    assert!(!q.automatisch && q.dauerbestaetigt_ms.is_none());
    let mut q = automatik_setzen(&t.store, &q.id, true, false, true, None).unwrap();
    q.name = "Neuer Name".into();
    q.automatisch = false;
    let mut q = speichern(&t.store, q).unwrap();
    assert!(q.automatisch, "Umbenennen laesst sie an");
    fs::create_dir(t.pfad("anderer")).unwrap();
    q.pfad = t.pfad("anderer").to_str().unwrap().into();
    assert!(!speichern(&t.store, q).unwrap().automatisch);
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

// ---- Abnahme lva#1344 ---------------------------------------------------------

/// Abnahme 2: Name, Kennung, Groesse und Zeit bleiben, die Bytes nicht.
#[test]
fn neue_bytes_unter_gleichem_stand_kommen_einmal() {
    let _einzeln = EINZELN.lock().unwrap_or_else(|e| e.into_inner());
    let t = Test::neu();
    let q = t.quelle("aufnahmen");
    let p = t.pfad("aufnahmen").join("rekorder.wav");
    let zeit = std::time::SystemTime::now() - Duration::from_secs(3600);
    let schreiben = |wert: i16| {
        // Ueberschreiben behaelt die Kennung der Datei.
        wav(&p, wert);
        let f = fs::File::options().write(true).open(&p).unwrap();
        f.set_modified(zeit).unwrap();
    };
    schreiben(1);
    let vorher = scan::roh(&p).unwrap();
    automatik_setzen(&t.store, &q.id, true, false, true, None).unwrap();
    let mut a = flink();
    a.nachpruefen = Duration::ZERO;
    assert!(t.takte(&mut a).is_empty(), "Ausgangsbestand");
    schreiben(2);
    let nachher = scan::roh(&p).unwrap();
    assert_eq!(
        (vorher.groesse, vorher.zeit),
        (nachher.groesse, nachher.zeit)
    );
    assert_eq!(t.takte(&mut a).len(), 1);
    assert!(t.takte(&mut a).is_empty());
    // Ohne Gedaechtnis (Neustart) ebenso.
    assert!(t.takte(&mut flink()).is_empty());
    schreiben(3);
    assert_eq!(t.takte(&mut flink()).len(), 1);
}

/// Abnahme 3: zwei Ordner mit einer Dublette, zwei Sammelimporte zugleich.
#[test]
fn parallele_sammelimporte_laden_jeden_inhalt_einmal() {
    let t = Test::neu();
    let (a, b) = (t.quelle("a"), t.quelle("b"));
    let (a, b) = (Path::new(&a.pfad), Path::new(&b.pfad));
    wav(&a.join("eins.wav"), 1);
    wav(&b.join("zwei.wav"), 2);
    fs::copy(a.join("eins.wav"), b.join("dublette.wav")).unwrap();
    let start = std::sync::Barrier::new(2);
    let laden = || {
        let job = Auftrag::neu(Ulid::new().to_string(), None).unwrap();
        start.wait();
        // Bewusst ohne `ausfuehren`: auch ohne dessen Sperre haelt die Datenbank.
        alle(&t.store, &job, &[], true)
    };
    std::thread::scope(|s| {
        let zweiter = s.spawn(laden);
        let ergebnisse = [laden(), zweiter.join().unwrap()];
        assert!(ergebnisse
            .iter()
            .any(|r| r.as_ref().is_ok_and(|i| i.len() == 2)));
        for r in ergebnisse {
            assert!(
                matches!(&r, Ok(ids) if ids.is_empty() || ids.len() == 2)
                    || matches!(&r, Err(e) if e == "bestand_geaendert"),
                "{r:?}"
            );
        }
    });
    assert_eq!((t.zahl("import_queue"), t.zahl("meetings")), (2, 2));
    assert_eq!((t.zahl("import_copies"), t.kopien()), (2, 2));
}

/// Abnahme 4: Absturz vor der Uebergabe. Nur die eingetragene Kopie verschwindet.
#[test]
fn nur_eingetragene_kopien_verschwinden() {
    let t = Test::neu();
    let privat = t.pfad(ORDNER);
    fs::create_dir(&privat).unwrap();
    let fremd = [
        t.pfad("meeting-import-original.wav"),
        privat.join("meeting-import-original.wav"),
        privat.join(format!("{}.wav", Ulid::new())),
    ];
    let rest = privat.join(format!("{}.wav", Ulid::new()));
    let ausserhalb = t.pfad("eingetragen-aber-ausserhalb.wav");
    for p in fremd.iter().chain([&rest, &ausserhalb]) {
        wav(p, 1);
    }
    for p in [&rest, &ausserhalb] {
        t.eintragen(p, "writing");
    }
    aufraeumen_direkt(&t);
    assert!(!rest.exists());
    assert!(fremd.iter().chain([&ausserhalb]).all(|p| p.exists()));
    assert_eq!(t.zahl("import_copies"), 0);
    // Dasselbe beim Loeschen: ein Gespraech, dessen Quelle zufaellig so heisst.
    for p in &fremd {
        let id = t.alt(p);
        assert_eq!(kopien_loeschen(&t.store, &id), (0, true));
        t.store.soft_delete_meeting(&id).unwrap();
        assert!(nach_loeschen(&t.store));
        assert!(p.exists());
    }
}

/// Abnahme 5: Abschalten, Abbruch oder Ende der App unmittelbar vor der Uebergabe.
#[test]
fn unmittelbar_vor_der_uebergabe_gestoppt_entsteht_kein_auftrag() {
    let _einzeln = EINZELN.lock().unwrap_or_else(|e| e.into_inner());
    let t = Test::neu();
    let (q, ordner) = t.einschalten();
    let p = ordner.join("a.wav");
    wav(&p, 1);
    let laden = |stoeren: &dyn Fn(&Auftrag)| {
        let job = Auftrag::neu(Ulid::new().to_string(), None).unwrap();
        let q = storage::eine(&storage::verbindung(&t.store).unwrap(), &q.id).unwrap();
        let neu = transfer::Neu {
            aufnahme: t.pruefen(&p),
            projekt: None,
            metadaten: None,
        };
        stoeren(&job);
        transfer::laden(&t.store, &job, vec![neu], false, 1, &|tx| {
            storage::freigegeben(tx, &q)
        })
    };
    let aus = || drop(automatik_setzen(&t.store, &q.id, false, false, false, None).unwrap());
    let an = || drop(automatik_setzen(&t.store, &q.id, true, true, true, None).unwrap());
    let nichts = |ergebnis: Result<Vec<String>>, code: &str| {
        assert_eq!(ergebnis.unwrap_err(), code);
        assert_eq!((t.zahl("import_queue"), t.zahl("meetings")), (0, 0));
        assert_eq!((t.zahl("import_copies"), t.kopien()), (0, 0));
    };
    nichts(laden(&|_| aus()), "ausgeschaltet");
    an();
    // Aus und sofort wieder an ist eine neue Bestaetigung: die alte Uebernahme gilt nicht mehr.
    nichts(
        laden(&|_| {
            aus();
            an();
        }),
        "ausgeschaltet",
    );
    nichts(laden(&|job| drop(abbrechen(&job.id))), "abgebrochen");
    assert_eq!(laden(&|_| ()).unwrap().len(), 1);
}

/// Abnahme 5: die Uebergabe selbst. Wer die Sperre hat, wirkt ganz; danach beginnt nichts mehr.
#[test]
fn abbruch_und_uebergabe_schliessen_sich_aus() {
    let _einzeln = EINZELN.lock().unwrap_or_else(|e| e.into_inner());
    let job = Auftrag::neu(Ulid::new().to_string(), None).unwrap();
    let fertig = AtomicBool::new(false);
    std::thread::scope(|s| {
        let (drin, warten) = std::sync::mpsc::channel();
        let (job, fertig) = (&job, &fertig);
        let uebergabe = s.spawn(move || {
            job.uebergeben(|| {
                drin.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(100));
                fertig.store(true, Ordering::SeqCst);
                Ok(())
            })
        });
        warten.recv().unwrap();
        assert!(abbrechen(&job.id));
        assert!(
            fertig.load(Ordering::SeqCst),
            "der Abbruch wartet den Commit ab"
        );
        assert_eq!(uebergabe.join().unwrap(), Ok(()));
    });
    assert_eq!(job.uebergeben(|| Ok(())), Err("abgebrochen".into()));
}

/// Abnahme 7: Netzpfad, ausgetauschte Verknuepfung und Platzhalter. Pruefung (Dialog und Drop)
/// und der Zugang des Laufs (Direktbefehl) lehnen gleich ab, ohne Inhalt zu lesen.
#[test]
fn geschuetzter_zugang_liest_keinen_fremden_inhalt() {
    let t = Test::neu();
    let abgelehnt = |p: &Path, code: &str| {
        assert_eq!(zugaenglich(p).unwrap_err(), code, "{p:?}");
        let zugang = zugang(&t.store, p, &|_, _| false);
        assert_eq!(zugang.err().as_deref(), Some(code), "{p:?}");
        assert_eq!((t.zahl("import_copies"), t.kopien()), (0, 0));
    };
    let platzhalter = t.pfad("online.wav");
    wav(&platzhalter, 1);
    naht::setzen(
        &platzhalter,
        eintrag::ATTR_RECALL_ON_DATA_ACCESS | eintrag::ATTR_REPARSE_POINT,
        0x9000_101a,
    );
    abgelehnt(&platzhalter, "nur_online");
    assert_eq!(naht::stufe2_aufrufe(&platzhalter), 0);
    naht::leeren();
    for netz in [r"\\server\freigabe\a.wav", r"\\?\UNC\server\freigabe\a.wav"] {
        assert!(zugaenglich(Path::new(netz)).is_err());
        assert!(zugang(&t.store, Path::new(netz), &|_, _| false).is_err());
    }
    #[cfg(unix)]
    {
        let (echt, link) = (t.pfad("echt.wav"), t.pfad("link.wav"));
        wav(&echt, 2);
        std::os::unix::fs::symlink(&echt, &link).unwrap();
        abgelehnt(&link, "nicht_lesbar");
        // Nach der Pruefung ausgetauscht: gelesen wird nie ueber den Pfad des Nutzers.
        let ziel = t.pfad("getauscht.wav");
        wav(&ziel, 3);
        assert!(zugaenglich(&ziel).is_ok());
        fs::remove_file(&ziel).unwrap();
        std::os::unix::fs::symlink(&echt, &ziel).unwrap();
        abgelehnt(&ziel, "nicht_lesbar");
        // Ebenso ein ausgetauschter Ordner.
        fs::create_dir(t.pfad("ordner")).unwrap();
        wav(&t.pfad("ordner/a.wav"), 4);
        std::os::unix::fs::symlink(t.pfad("ordner"), t.pfad("umweg")).unwrap();
        abgelehnt(&t.pfad("umweg/a.wav"), "nicht_lesbar");
        fs::write(t.pfad("text.srt"), "1").unwrap();
        std::os::unix::fs::symlink(t.pfad("text.srt"), t.pfad("link.srt")).unwrap();
        assert!(untertitel(&t.pfad("link.srt")).is_err());
        assert_eq!(untertitel(&t.pfad("text.srt")).unwrap(), "1");
    }
}

/// Abnahme 7: der Dekoder bekommt eine private Kopie, nie den Pfad des Nutzers.
#[test]
fn dekoder_sehen_nur_private_kopien() {
    let t = Test::neu();
    let p = t.pfad("a.wav");
    wav(&p, 1);
    let inhalt = fs::read(&p).unwrap();
    {
        let z = zugang(&t.store, &p, &|_, _| false).unwrap();
        assert_ne!(z.pfad(), p);
        wav(&p, 2);
        assert_eq!(fs::read(z.pfad()).unwrap(), inhalt);
        aufraeumen_direkt(&t);
        assert!(z.pfad().exists(), "solange jemand liest");
    }
    assert_eq!((t.zahl("import_copies"), t.kopien()), (0, 0));
    assert!(p.exists());
    let abbruch = zugang(&t.store, &p, &|_, _| true).err();
    assert_eq!(abbruch.as_deref(), Some("abgebrochen"));
    assert_eq!((t.zahl("import_copies"), t.kopien()), (0, 0));
}

/// Abnahme 8: erst das Ende des Lesers, dann die Bereinigung; neue Leser gibt es nicht mehr.
#[test]
fn geloescht_wird_erst_nach_dem_letzten_leser() {
    let t = Test::neu();
    let p = t.pfad("a.wav");
    wav(&p, 1);
    let ids = super::auswahl(&t.store, &t.job, t.wahl(&[&p]), None, false, true).unwrap();
    let kopie = PathBuf::from(t.store.queue_source(&ids[0]).unwrap().unwrap());
    let leser = zugang(&t.store, &kopie, &|_, _| false).unwrap();
    assert_eq!(
        leser.pfad(),
        kopie,
        "die eigene Kopie wird nicht erneut kopiert"
    );
    t.store.soft_delete_meeting(&ids[0]).unwrap();
    assert!(!nach_loeschen(&t.store));
    assert!(kopie.exists());
    let neuer = zugang(&t.store, &kopie, &|_, _| false).err();
    assert_eq!(neuer.as_deref(), Some("kopie_geloescht"));
    drop(leser);
    assert!(nachholen(&t.store));
    assert!(!kopie.exists());
    assert_eq!((t.zahl("import_copies"), t.zahl("import_deleted")), (0, 1));
}

/// Abnahme 8: ein gescheitertes Loeschen bleibt vorgemerkt, auch ueber einen Neustart.
#[test]
fn gescheitertes_loeschen_wird_nach_neustart_nachgeholt() {
    let t = Test::neu();
    let p = t.pfad("a.wav");
    wav(&p, 1);
    let ids = super::auswahl(&t.store, &t.job, t.wahl(&[&p]), None, false, true).unwrap();
    let kopie = PathBuf::from(t.store.queue_source(&ids[0]).unwrap().unwrap());
    let leser = zugang(&t.store, &kopie, &|_, _| false).unwrap();
    t.store.soft_delete_meeting(&ids[0]).unwrap();
    assert!(!nach_loeschen(&t.store));
    drop(leser);
    assert_eq!(t.zahl("import_copies WHERE state = 'removing'"), 1);
    let neu = MeetingStore::open_at(&t.dir.path().join("test.db")).unwrap();
    loeschen::aufraeumen(&neu).unwrap();
    assert!(!kopie.exists());
    assert_eq!(t.zahl("import_copies"), 0);
}

fn kennung(p: &Path) -> String {
    loeschen::kennung(&fs::File::open(p).unwrap()).unwrap()
}

/// Dieselben Bytes als neue Datei am selben Ort, wie nach Ruecksicherung oder PC-Wechsel.
fn ersetzen(p: &Path) {
    let daneben = p.with_extension("neu");
    fs::copy(p, &daneben).unwrap();
    fs::remove_file(p).unwrap();
    fs::rename(&daneben, p).unwrap();
}

impl Test {
    /// Ein importiertes Gespraech und seine Kopie.
    fn importiert(&self) -> (String, PathBuf) {
        let p = self.pfad("a.wav");
        wav(&p, 1);
        let ids =
            super::auswahl(&self.store, &self.job, self.wahl(&[&p]), None, false, true).unwrap();
        let kopie = self.store.queue_source(&ids[0]).unwrap().unwrap();
        (ids[0].clone(), kopie.into())
    }
}

/// Punkt 4: am Pfad der Kopie liegt inzwischen eine fremde Datei. Sie bleibt, der Nutzer erfaehrt es.
#[test]
fn eine_fremde_datei_mit_dem_namen_der_kopie_bleibt() {
    let t = Test::neu();
    let (id, kopie) = t.importiert();
    let fremd = t.pfad("fremd.wav");
    wav(&fremd, 7);
    fs::remove_file(&kopie).unwrap();
    fs::rename(&fremd, &kopie).unwrap();
    let vorher = fs::read(&kopie).unwrap();
    t.store.soft_delete_meeting(&id).unwrap();
    nach_loeschen(&t.store);
    assert_eq!(fs::read(&kopie).unwrap(), vorher);
    let r = reste(&t.store, &t.job).unwrap();
    assert_eq!((r.len(), r[0].art), (1, reste::Restart::Geaendert));
    let e = rest_klaeren(&t.store, &t.job, &r[0].pfad, true).unwrap_err();
    assert_eq!(e, "rest_geaendert");
    rest_klaeren(&t.store, &t.job, &r[0].pfad, false).unwrap();
    assert!(kopie.exists() && reste(&t.store, &t.job).unwrap().is_empty());
}

/// Punkt 4, Mac/Linux: der Austausch passiert zwischen Pruefung und Loeschen.
#[cfg(unix)]
#[test]
fn austausch_im_letzten_moment_loescht_nichts_fremdes() {
    let t = Test::neu();
    let (id, kopie) = t.importiert();
    let fremd = t.pfad("fremd.wav");
    wav(&fremd, 7);
    let bytes = fs::read(&fremd).unwrap();
    let ziel = kopie.clone();
    naht::vor_hochstufen_haken(Some(Box::new(move |q: &Path| {
        if q == ziel && fremd.exists() {
            fs::rename(&fremd, &ziel).unwrap();
        }
    })));
    t.store.soft_delete_meeting(&id).unwrap();
    nach_loeschen(&t.store);
    naht::vor_hochstufen_haken(None);
    assert_eq!(fs::read(&kopie).unwrap(), bytes);
    assert_eq!(t.kopien(), 1, "kein Hilfsordner bleibt");
    assert_eq!(t.zahl("import_copies WHERE state = 'unclear'"), 1);
}

/// Ein ausgetauschter privater Ordner lenkt das Loeschen nicht um.
#[cfg(unix)]
#[test]
fn ein_ausgetauschter_ordner_lenkt_nicht_um() {
    let t = Test::neu();
    let (id, kopie) = t.importiert();
    let privat = kopie.parent().unwrap().to_path_buf();
    let weg = t.pfad("weg");
    fs::rename(&privat, &weg).unwrap();
    std::os::unix::fs::symlink(&weg, &privat).unwrap();
    t.store.soft_delete_meeting(&id).unwrap();
    nach_loeschen(&t.store);
    assert!(weg.join(kopie.file_name().unwrap()).exists());
}

/// Nach Ruecksicherung: lesbar nach Pruefsumme, geloescht nur auf Nachfrage.
#[test]
fn zurueckgesicherte_kopie_ist_lesbar_und_geht_nicht_still() {
    let t = Test::neu();
    let (id, kopie) = t.importiert();
    ersetzen(&kopie);
    let abbruch = zugang(&t.store, &kopie, &|_, _| true).err();
    assert_eq!(abbruch.as_deref(), Some("abgebrochen"));
    for erwartet in [true, false] {
        let schritte = std::cell::Cell::new(0);
        let z = zugang(&t.store, &kopie, &|_, _| {
            schritte.set(schritte.get() + 1);
            false
        });
        assert_eq!(z.unwrap().pfad(), kopie);
        assert_eq!(schritte.get() > 0, erwartet, "nur einmal geprueft");
    }
    t.store.soft_delete_meeting(&id).unwrap();
    nach_loeschen(&t.store);
    assert!(kopie.exists(), "nicht still");
    let r = reste(&t.store, &t.job).unwrap();
    assert_eq!((r.len(), r[0].art), (1, reste::Restart::Loeschbar));
    rest_klaeren(&t.store, &t.job, &r[0].pfad, true).unwrap();
    assert_eq!((t.kopien(), t.zahl("import_copies")), (0, 0));
}

/// Andere Bytes unter dem Namen der Kopie: nicht gelesen, nicht geloescht, erneuerbar.
#[test]
fn verlorene_kopie_wird_aus_gleichem_inhalt_erneuert() {
    let t = Test::neu();
    let (id, kopie) = t.importiert();
    fs::remove_file(&kopie).unwrap();
    wav(&kopie, 9);
    let e = zugang(&t.store, &kopie, &|_, _| false).err();
    assert_eq!(e.as_deref(), Some("kopie_geaendert"));
    let pfad = kopie.to_str().unwrap();
    let r = reste(&t.store, &t.job).unwrap();
    assert_eq!((r.len(), r[0].art), (1, reste::Restart::KopieFehlt));
    let falsch = kopie_erneuern(&t.store, &t.job, pfad, pfad).unwrap_err();
    assert_eq!(falsch, "inhalt_anders");
    let original = t.pfad("a.wav");
    kopie_erneuern(&t.store, &t.job, pfad, original.to_str().unwrap()).unwrap();
    let neu = t.store.queue_source(&id).unwrap().unwrap();
    assert_ne!(neu, pfad);
    assert!(zugang(&t.store, Path::new(&neu), &|_, _| false).is_ok());
    assert!(kopie.exists());
    assert_eq!(t.zahl("import_copies WHERE state = 'unclear'"), 1);
}

/// Punkt 5: das spaetere Ausschalten gilt, auch wenn das Einschalten danach erst fertig wird.
#[test]
fn ausschalten_ueberholt_ein_aelteres_einschalten() {
    let t = Test::neu();
    let vorher = t.quelle("aufnahmen");
    storage::schalten(&t.store, &vorher, None).unwrap();
    let ausgang = storage::Ausgang::default();
    let e = storage::schalten(&t.store, &vorher, Some((&ausgang, 1))).err();
    assert_eq!(e.as_deref(), Some("abgebrochen"));
    assert!(!liste(&t.store).unwrap()[0].automatisch);
}

/// Punkt 2: beim Einschalten nur online, spaeter lesbar: der Nutzer waehlt, auch nach Neustart.
#[test]
fn damals_ungelesen_heisst_selbst_auswaehlen() {
    let _einzeln = EINZELN.lock().unwrap_or_else(|e| e.into_inner());
    let t = Test::neu();
    let q = t.quelle("aufnahmen");
    let p = t.pfad("aufnahmen").join("a.wav");
    wav(&p, 1);
    aelter(&p);
    let zeit = fs::metadata(&p).unwrap().modified().unwrap();
    naht::setzen(
        &p,
        eintrag::ATTR_RECALL_ON_DATA_ACCESS | eintrag::ATTR_REPARSE_POINT,
        0x9000_101a,
    );
    automatik_setzen(&t.store, &q.id, true, false, true, None).unwrap();
    naht::leeren();
    for wert in [1, 1, 2] {
        // Auch andere Bytes unter demselben Namen, gleich gross und gleich alt.
        wav(&p, wert);
        let f = fs::File::options().write(true).open(&p).unwrap();
        f.set_modified(zeit).unwrap();
        assert!(t.takte(&mut flink()).is_empty());
        assert_eq!(t.auto(&q.id).von_hand, 1);
    }
    aelter(&p);
    wav(&p, 3);
    assert_eq!(t.takte(&mut flink()).len(), 1, "neue Aufnahme");
}

/// Projekt der Quelle geloescht: Fehler statt Import ohne Projekt.
#[test]
fn automatik_ohne_ihr_projekt_laedt_nichts() {
    let _einzeln = EINZELN.lock().unwrap_or_else(|e| e.into_inner());
    let t = Test::neu();
    let mut q = t.quelle("aufnahmen");
    q.projekt_id = Some("fehlt".into());
    let q = speichern(&t.store, q).unwrap();
    automatik_setzen(&t.store, &q.id, true, false, true, None).unwrap();
    wav(&t.pfad("aufnahmen").join("a.wav"), 1);
    assert!(t.takte(&mut flink()).is_empty());
    assert_eq!(t.auto(&q.id).fehler.as_deref(), Some("projekt_fehlt"));
    assert_eq!((t.zahl("meetings"), t.kopien()), (0, 0));
}

/// Abnahme 8: zusammengelegt, geht mit dem Ziel jede Kopie und jeder Inhalt bleibt gesperrt.
#[test]
fn zusammengelegtes_gespraech_loescht_alle_seine_kopien() {
    let t = Test::neu();
    let (a, b, ungemessen) = (t.pfad("a.wav"), t.pfad("b.wav"), t.pfad("alt.wav"));
    for (p, wert) in [(&a, 1), (&b, 2), (&ungemessen, 3)] {
        wav(p, wert);
    }
    let ids = super::auswahl(&t.store, &t.job, t.wahl(&[&a, &b]), None, true, true).unwrap();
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
    assert!(nach_loeschen(&t.store));
    assert_eq!(t.kopien(), 2, "das Ziel braucht beide weiter");
    for p in [&a, &b] {
        assert_eq!(t.pruefen(p).meeting_id, Some(ids[0].clone()));
    }
    let altes = t.alt(&ungemessen);
    for id in [&ids[0], &altes] {
        t.store.soft_delete_meeting(id).unwrap();
    }
    assert!(nach_loeschen(&t.store));
    assert_eq!((t.kopien(), t.zahl("import_copies")), (0, 0));
    assert_eq!(t.zahl("import_deleted"), 2, "nur belegte Inhalte");
    for p in [&a, &b] {
        assert_eq!(t.pruefen(p).zustand, Zustand::Papierkorb);
    }
    assert_eq!(t.pruefen(&ungemessen).zustand, Zustand::Neu);
}

/// Punkt aus lva#1396: das Projekt steht mit dem Auftrag fest oder es gibt keinen.
#[test]
fn ohne_projekt_kein_auftrag() {
    let t = Test::neu();
    let p = t.pfad("a.wav");
    wav(&p, 1);
    let wahl = t.wahl(&[&p]);
    let projekt = Some("fehlt".to_string());
    let e = super::auswahl(&t.store, &t.job, wahl, projekt, false, true).unwrap_err();
    assert_eq!(e, "projekt_fehlt");
    let projekt = t.store.folder_save(None, "Projekt", None).unwrap().id;
    t.sql(
        "CREATE TRIGGER halt BEFORE INSERT ON meeting_folder_items
         BEGIN SELECT RAISE(ABORT, 'test'); END",
    );
    let wahl = t.wahl(&[&p]);
    assert!(super::auswahl(&t.store, &t.job, wahl, Some(projekt.clone()), false, true).is_err());
    assert_eq!((t.zahl("meetings"), t.zahl("import_queue")), (0, 0));
    assert_eq!((t.zahl("import_copies"), t.kopien()), (0, 0));
}

const ORDNER: &str = "meeting-imports";

/// Ohne den Auftrag der Automatik, den parallele Tests belegen koennen.
fn aufraeumen_direkt(t: &Test) {
    loeschen::aufraeumen(&t.store).unwrap();
}

impl Test {
    fn eintragen(&self, p: &Path, state: &str) {
        self.store
            .get_connection()
            .unwrap()
            .execute(
                "INSERT INTO import_copies (path, sha256, state, file_id)
                 VALUES (?1, ?2, ?3, ?4)",
                [p.to_str().unwrap(), &"0".repeat(64), state, &kennung(p)],
            )
            .unwrap();
    }
}
