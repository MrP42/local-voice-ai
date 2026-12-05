use super::*;
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    name: String,
    ausgang: Option<serde_json::Value>,
    #[serde(default)]
    segmente: Vec<Segment>,
    schritte: Vec<Step>,
    erwartet: Expected,
    #[serde(default)]
    merge: bool,
}
#[derive(Deserialize)]
struct Expected {
    stand: String,
    verworfen: Vec<Rejection>,
}

fn check(f: &Fixture, steps: &[Step]) {
    let initial = f.ausgang.as_ref().map(|v| decode_v1(v).expect("v1"));
    let mut log = StandLog::new(initial.clone(), f.segmente.clone());
    // Deliberately replay every prefix: an unresolved predecessor may arrive later.
    for step in steps {
        log.merge(std::slice::from_ref(step));
        let _prefix = log.result();
    }
    let result = log.result();
    assert_eq!(
        result.stand.canonical_json(),
        f.erwartet.stand,
        "{}",
        f.name
    );
    assert_eq!(result.rejections, f.erwartet.verworfen, "{}", f.name);
    let before = result.stand.canonical_json();
    log.merge(steps);
    assert_eq!(log.result().stand.canonical_json(), before, "duplicate log");
    if let Some(v1) = &initial {
        let migrated = migrate(v1);
        assert_eq!(
            open_stand(&f.ausgang.as_ref().expect("v1").to_string()).expect("open v1"),
            migrated
        );
        let again = open_stand(&migrated.canonical_json()).expect("open v2");
        assert_eq!(again, migrated, "migration is repeatable");
        assert_eq!(reduce(&migration_steps(v1), &[], None).stand, migrated);
    }
}

fn permutations(f: &Fixture, steps: &mut [Step], index: usize) {
    if index == steps.len() {
        check(f, steps);
    } else {
        for i in index..steps.len() {
            steps.swap(index, i);
            permutations(f, steps, index + 1);
            steps.swap(index, i);
        }
    }
}

#[test]
fn live_stand_shared_vectors() {
    let directory = std::env::var_os("STAND_FIXTURES")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            let mut root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
            loop {
                let candidate = root.join("tooling/fixtures/stand");
                if candidate.join("01-leer.json").is_file() {
                    break candidate;
                }
                assert!(root.pop(), "fixture directory not found");
            }
        });
    let mut files: Vec<_> = std::fs::read_dir(directory)
        .expect("stand fixtures")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    assert!(files.len() >= 13, "required acceptance cases");
    for file in files {
        let f: Fixture =
            serde_json::from_slice(&std::fs::read(&file).expect("read")).expect("fixture");
        check(&f, &f.schritte);
        if f.merge {
            permutations(&f, &mut f.schritte.clone(), 0);
        }
    }
}
