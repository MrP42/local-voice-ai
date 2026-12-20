use super::*;

fn voice(frames: usize, f: impl Fn(usize, usize) -> f32) -> Vec<u8> {
    let vals: Vec<f32> = (0..512)
        .flat_map(|ch| (0..frames).map(move |t| (ch, t)))
        .map(|(ch, t)| f(ch, t))
        .collect();
    write_speaker(&vals, frames)
}

fn store() -> (tempfile::TempDir, DraftStore) {
    let tmp = tempfile::tempdir().unwrap();
    let s = DraftStore {
        root: tmp.path().to_path_buf(),
    };
    (tmp, s)
}

#[test]
fn geschriebene_stimmen_sind_gueltig_und_lesen_sich_zurueck() {
    let b = voice(125, |ch, t| ch as f32 * 0.01 - t as f32 * 0.001);
    validate_voice_bytes(&b).unwrap();
    let (v, t) = read_speaker(&b).unwrap();
    assert_eq!(t, 125);
    assert_eq!(v.len(), 512 * 125);
    assert!((v[3 * 125 + 7] - (0.03 - 0.007)).abs() < 1e-6);
    // Datenbeginn auf 8 Byte ausgerichtet.
    let hlen = u64::from_le_bytes(b[..8].try_into().unwrap()) as usize;
    assert_eq!((8 + hlen) % 8, 0);
}

#[test]
fn bf16_wird_gelesen() {
    // Eine BF16-Datei von Hand: 1.0 = 0x3F80.
    let n = 512 * 2 * 2;
    let mut header = format!(
        "{{\"speaker_wavs\":{{\"dtype\":\"BF16\",\"shape\":[1,512,2],\"data_offsets\":[0,{n}]}}}}"
    )
    .into_bytes();
    while (8 + header.len()) % 8 != 0 {
        header.push(b' ');
    }
    let mut b = (header.len() as u64).to_le_bytes().to_vec();
    b.extend_from_slice(&header);
    for _ in 0..512 * 2 {
        b.extend_from_slice(&0x3F80u16.to_le_bytes());
    }
    let (v, t) = read_speaker(&b).unwrap();
    assert_eq!(t, 2);
    assert!(v.iter().all(|x| (*x - 1.0).abs() < 1e-6));
}

#[test]
fn mischen_und_charakter_rechnen_wie_beschrieben() {
    let a = vec![1.0f32; 512 * 4];
    let b = vec![3.0f32; 512 * 3];
    let (m, t) = tune((&a, 4), Some((&b, 3)), 0.25, 1.0, None);
    assert_eq!(t, 3, "auf die kürzere gekürzt");
    assert!(m.iter().all(|x| (*x - 1.5).abs() < 1e-6));
    let mean = vec![0.0f32; 512 * 4];
    let (c, _) = tune((&a, 4), None, 0.9, 1.5, Some((&mean, 4)));
    assert!(
        c.iter().all(|x| (*x - 1.5).abs() < 1e-6),
        "ohne b kein Mischen"
    );
    // Grenzen werden eingehalten, NaN fällt auf neutral.
    let (c, _) = tune((&a, 4), None, 0.0, f32::NAN, Some((&mean, 4)));
    assert!(c.iter().all(|x| (*x - 1.0).abs() < 1e-6));
    let (c, _) = tune((&a, 4), None, 0.0, 99.0, Some((&mean, 4)));
    assert!(c.iter().all(|x| (*x - CHARACTER_RANGE.1).abs() < 1e-6));
}

#[test]
fn mittel_ueber_stimmen() {
    let m = mean_of(&[(vec![1.0; 512 * 2], 2), (vec![3.0; 512 * 3], 3)]).unwrap();
    assert_eq!(m.1, 2);
    assert!(m.0.iter().all(|x| (*x - 2.0).abs() < 1e-6));
    assert!(mean_of(&[]).is_none());
}

#[test]
fn entwurf_mit_kandidaten_versionen_und_feintuning() {
    let (_tmp, s) = store();
    let d = s
        .create(
            "Weihnachtsmann",
            "de",
            "{\"alter\":\"alt\"}",
            "Ein alter Mann.",
            "Ho ho ho!",
        )
        .unwrap();
    assert_eq!(s.list().len(), 1);
    let d2 = s
        .add_candidates(
            &d.id,
            "Ein alter Mann.",
            &[
                ("vox_emb_a".into(), "2027-01-19".into()),
                ("../x".into(), String::new()),
            ],
        )
        .unwrap();
    assert_eq!(d2.candidates.len(), 1, "unsichere Kennung verworfen");
    let p = s
        .set_candidate_audio(&d.id, "vox_emb_a", b"RIFFxxxxWAVE")
        .unwrap();
    assert!(p.is_file());
    let v1 = s
        .add_version(
            &d.id,
            &voice(125, |_, _| 1.0),
            "design",
            "",
            "Kandidat vox_emb_a",
        )
        .unwrap();
    assert_eq!(v1.versions[0].id, "v1");
    let v2 = s
        .add_version(&d.id, &voice(125, |_, _| 3.0), "design", "tiefer", "")
        .unwrap();
    assert_eq!(v2.versions[1].label, "tiefer");
    let req = TuneRequest {
        a: "v1".into(),
        b: Some("v2".into()),
        weight: 0.5,
        character: 1.0,
        label: "Mischung".into(),
    };
    let d3 = s.tune(&d.id, &req, None).unwrap();
    let v3 = d3.versions.last().unwrap();
    assert_eq!(v3.origin, "mix");
    assert!(v3.note.contains("50 %"), "{}", v3.note);
    let (vals, _) = read_speaker(&s.version_bytes(&d.id, &v3.id).unwrap()).unwrap();
    assert!(vals.iter().all(|x| (*x - 2.0).abs() < 1e-6));
    // Veröffentlichen merken und wiederfinden.
    s.set_published(&d.id, "weihnachtsmann", "v3").unwrap();
    assert_eq!(s.for_voice("Weihnachtsmann").unwrap().id, d.id);
    // Version entfernen, Entwurf löschen.
    let d4 = s.remove_version(&d.id, "v1").unwrap();
    assert_eq!(d4.versions.len(), 2);
    s.delete(&d.id).unwrap();
    assert!(s.list().is_empty());
}

#[test]
fn ungueltige_eingaben_werden_abgelehnt() {
    let (_tmp, s) = store();
    assert!(s.get("../etwas").is_err());
    assert!(s.create("x", "deutsch", "", "", "").is_err());
    let d = s.create("x", "de", "", "", "").unwrap();
    assert!(s
        .add_version(&d.id, b"keine stimme", "design", "", "")
        .is_err());
    assert!(s.version_path(&d.id, "v9").is_err());
    assert!(s
        .update(
            &d.id,
            DraftPatch {
                traits: Some("x".repeat(9000)),
                ..Default::default()
            }
        )
        .is_err());
}
