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

/// Eine Datenbank ohne `audio_state` (vor der Tonloeschung) wird ebenso abgeglichen.
#[test]
fn abgleich_ohne_spalte_audio_state() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE meetings (id TEXT, deleted_at INTEGER)")
        .unwrap();
    let ohne = loeschen::fort_sql(&conn).unwrap();
    assert!(!ohne.contains("audio_state"));
    conn.execute_batch("ALTER TABLE meetings ADD COLUMN audio_state TEXT")
        .unwrap();
    assert!(loeschen::fort_sql(&conn).unwrap().contains("audio_state"));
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
        fs::read_dir(self.pfad(loeschen::ORDNER)).map_or(0, |d| d.count())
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
    let cache = fs::read_to_string(t.pfad("meeting-source-hashes.json")).unwrap();
    assert!(!cache.contains("Gespraech"), "{cache}");
    assert_eq!(t.pruefen(&p).zustand, Zustand::Papierkorb);
    assert_eq!(t.pruefen(&andere).zustand, Zustand::Papierkorb);
    assert!(
        p.exists() && andere.exists(),
        "die Dateien des Nutzers bleiben"
    );
}

/// Abnahme 4: nach einem Absturz vor der Uebergabe verschwindet die eingetragene Kopie. Eine
/// Datei ohne Eintrag bleibt, auch mit frueherem Namensanfang und im privaten Ordner.
#[test]
fn nur_eingetragene_kopien_verschwinden() {
    let t = Test::neu();
    let privat = t.pfad(loeschen::ORDNER);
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
    storage::cache_aendern(t.dir.path(), |c| {
        for p in [&rest, &ausserhalb] {
            c.eintraege.insert(
                p.to_str().unwrap().into(),
                storage::Hash {
                    sha256: "0".repeat(64),
                    original: "x.wav".into(),
                    groesse: 1,
                    zeit: 1,
                    dauer_ms: None,
                    eigen: true,
                },
            );
        }
    })
    .unwrap();
    aufraeumen(&t.store).unwrap();
    t.pruefen(&fremd[0]);
    assert!(!rest.exists());
    assert!(fremd.iter().chain([&ausserhalb]).all(|p| p.exists()));
    assert!(storage::cache(t.dir.path()).unwrap().eintraege.is_empty());
    // Dasselbe beim Loeschen: ein Gespraech, dessen Quelle zufaellig so heisst.
    let id = t.alt(&fremd[0]);
    assert_eq!(kopien_loeschen(&t.store, &id), (0, true));
    t.store.soft_delete_meeting(&id).unwrap();
    assert!(nach_loeschen(&t.store));
    assert!(fremd[0].exists());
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
        pfade(&t.store, &t.job, vec![]).err().unwrap(),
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

    fn einschalten(&self) -> (Quelle, PathBuf) {
        let q = self.quelle("aufnahmen");
        let q = automatik_setzen(self.dir.path(), &q.id, true, false, true).unwrap();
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
    automatik_setzen(t.dir.path(), &q.id, true, false, true).unwrap();
    // Erst anlegen, dann loeschen: sonst vergibt das Dateisystem dieselbe Kennung erneut.
    wav(&neu, 2);
    stempeln(&neu);
    fs::remove_file(&alt).unwrap();
    assert_eq!(t.takte(&mut flink()).len(), 1);
    let stand = fs::read_to_string(t.pfad("meeting-source-auto.json")).unwrap();
    assert!(!stand.contains("alt.wav") && !stand.contains("neu.wav"));
}

/// Codex 6: ausgeschaltet, waehrend die Aufnahme schon geprueft und kopiert wird.
#[test]
fn ausschalten_waehrend_der_uebernahme_laedt_nichts_mehr() {
    let _einzeln = EINZELN.lock().unwrap_or_else(|e| e.into_inner());
    let t = Test::neu();
    let (q, ordner) = t.einschalten();
    let p = ordner.join("a.wav");
    wav(&p, 1);
    let laden = |freigabe: &dyn Fn()| {
        let neu = transfer::Neu {
            aufnahme: t.pruefen(&p),
            projekt: None,
            metadaten: None,
        };
        transfer::laden(&t.store, &t.job, vec![neu], false, 1, &|| {
            freigabe();
            automatik::freigeben(t.dir.path(), &t.job, &q)
        })
    };
    // Aus und wieder an ist eine neue Bestaetigung: die alte Uebernahme gilt nicht mehr.
    let aus = || drop(automatik_setzen(t.dir.path(), &q.id, false, false, false).unwrap());
    let aus_an = || {
        aus();
        std::thread::sleep(Duration::from_millis(3));
        automatik_setzen(t.dir.path(), &q.id, true, true, true).unwrap();
    };
    for umschalten in [&aus as &dyn Fn(), &aus_an] {
        assert_eq!(laden(umschalten).unwrap_err(), "ausgeschaltet");
        assert_eq!((t.zahl("import_queue"), t.kopien()), (0, 0));
    }
}

/// Codex 6: geloescht, bevor die Automatik sich den Inhalt gemerkt hat.
#[test]
fn geloescht_vor_dem_vermerk_kommt_nicht_wieder() {
    let _einzeln = EINZELN.lock().unwrap_or_else(|e| e.into_inner());
    let t = Test::neu();
    let (_, ordner) = t.einschalten();
    wav(&ordner.join("a.wav"), 1);
    let ids = t.takte(&mut flink());
    storage::stand_aendern(t.dir.path(), |s| *s = Default::default()).unwrap();
    t.store.soft_delete_meeting(&ids[0]).unwrap();
    assert!(nach_loeschen(&t.store));
    assert!(t.takte(&mut flink()).is_empty());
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
        automatik_setzen(t.dir.path(), &q.id, true, false, false)
            .err()
            .as_deref(),
        Some("einwilligung_fehlt")
    );
    let q = automatik_setzen(t.dir.path(), &q.id, true, false, true).unwrap();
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
    let ids = t.takte(&mut flink());
    assert_eq!(ids.len(), 1);
    // Abgestuerzt zwischen Einreihen und Vermerk.
    storage::stand_aendern(t.dir.path(), |s| {
        s.erledigt.clear();
        s.quellen.values_mut().for_each(|m| m.clear());
    })
    .unwrap();
    assert!(t.takte(&mut flink()).is_empty());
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
    let mut a = flink();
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
