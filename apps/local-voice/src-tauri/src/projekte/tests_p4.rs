//! lva#365 P4a: Texte, Projektdateien und KI-Kontext über den Dienst. Echter `MeetingStore` und
//! echte Projektablage in Temp-Ordnern; nur synthetische Daten.

use super::dateien;
use super::dienst::ProjektDienst;
use super::kontext::{self, Form, KontextForm};
use super::lokaler_principal;
use super::quellen::{Inhalt, ProdQuellen, SeiteKurz};
use super::recherche::RechercheStore;
use crate::managers::meetings::search::index::tests::tmp_store;
use regex::Regex;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use wai_projekte::Klasse;

const GEHEIM: &str = "KONTROLLTEXT-P4-91c2";

struct Env {
    _dir: tempfile::TempDir,
    _mdir: tempfile::TempDir,
    ablage: PathBuf,
    projekte: Arc<ProjektDienst>,
    seiten: Arc<Mutex<Option<Vec<SeiteKurz>>>>,
    texte: Arc<Mutex<HashMap<String, String>>>,
}

async fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let (mdir, store) = tmp_store();
    env_mit_store(dir, mdir, store).await
}

async fn env_mit_store(
    dir: tempfile::TempDir,
    mdir: tempfile::TempDir,
    store: crate::managers::meetings::store::MeetingStore,
) -> Env {
    let store = Arc::new(store);
    let seiten = Arc::new(Mutex::new(Some(Vec::<SeiteKurz>::new())));
    let texte = Arc::new(Mutex::new(HashMap::<String, String>::new()));
    let (s, t) = (seiten.clone(), texte.clone());
    let quellen = Arc::new(
        ProdQuellen::neu(store, || Ok(Vec::<Inhalt>::new()))
            .mit_seiten(move || {
                s.lock()
                    .unwrap()
                    .clone()
                    .ok_or_else(|| "nicht verfügbar".to_string())
            })
            .mit_texten(move |link, _w| match t.lock().unwrap().get(link) {
                Some(x) => Form::Text(x.clone()),
                None => Form::Fehlt(kontext::hinweis::KEIN_TEXT),
            }),
    );
    let ablage = dir.path().join("projekte");
    std::fs::create_dir_all(&ablage).unwrap();
    let rstore = RechercheStore::open(ablage.join("recherche.db"))
        .await
        .unwrap();
    let projekte = Arc::new(
        ProjektDienst::open(
            ablage.join("projekte.db"),
            quellen,
            rstore,
            lokaler_principal(),
        )
        .await
        .unwrap()
        .with_ablage(ablage.clone()),
    );
    Env {
        _dir: dir,
        _mdir: mdir,
        ablage,
        projekte,
        seiten,
        texte,
    }
}

pub(crate) async fn versandumgebung_mit_besprechungen() -> (
    tempfile::TempDir,
    tempfile::TempDir,
    Arc<ProjektDienst>,
    String,
    String,
    String,
) {
    use crate::managers::meetings::search::index::tests::ready_meeting;
    let (mdir, store) = tmp_store();
    let a = ready_meeting(&store, "Auszug", 1_750_000_000);
    let b = ready_meeting(&store, "Karte", 1_750_000_001);
    let e = env_mit_store(tempfile::tempdir().unwrap(), mdir, store).await;
    let p = e
        .projekte
        .anlegen("P", Klasse::Personal, false)
        .await
        .unwrap()
        .id;
    (e._dir, e._mdir, e.projekte, p, a.id, b.id)
}

pub(crate) async fn versandumgebung() -> (
    tempfile::TempDir,
    tempfile::TempDir,
    Arc<ProjektDienst>,
    String,
) {
    let e = env().await;
    let p = e
        .projekte
        .anlegen("P", Klasse::Personal, false)
        .await
        .unwrap()
        .id;
    seite(&e, "page_test", "Beleg");
    seite(&e, "page_frei", "Beleg");
    (e._dir, e._mdir, e.projekte, p)
}

fn seite(e: &Env, id: &str, text: &str) {
    e.seiten.lock().unwrap().as_mut().unwrap().push(SeiteKurz {
        id: id.into(),
        titel: format!("Text {id}"),
        lesbar: true,
    });
    e.texte
        .lock()
        .unwrap()
        .insert(format!("wai://lva/seite/{id}"), text.into());
}

async fn projekt(e: &Env) -> String {
    e.projekte
        .anlegen("Wärmeplanung", Klasse::Internal, false)
        .await
        .unwrap()
        .id
}

fn quelle(e: &Env, name: &str, inhalt: &str) -> PathBuf {
    let q = e._dir.path().join("quelle");
    std::fs::create_dir_all(&q).unwrap();
    let p = q.join(name);
    std::fs::write(&p, inhalt).unwrap();
    p
}

#[tokio::test]
async fn text_zuordnen_ist_kontext_und_ausschalten_nimmt_ihn_heraus() {
    let e = env().await;
    let p = projekt(&e).await;
    seite(&e, "s1", "Erlaubter Text");
    seite(&e, "s2", GEHEIM);
    e.projekte.seite_zuordnen(&p, "s1").await.unwrap();
    e.projekte.seite_zuordnen(&p, "s2").await.unwrap();
    let k = e.projekte.kontext_fuer_test(&p).await.unwrap();
    assert_eq!(k.uebersicht.count, 2, "bewusst zugeordnet: an");
    let s2 = e
        .projekte
        .eintraege(&p)
        .await
        .unwrap()
        .into_iter()
        .find(|x| x.link.as_deref() == Some("wai://lva/seite/s2"))
        .unwrap();
    let u = e
        .projekte
        .kontext_schalten(&p, &s2.id, false, None, None)
        .await
        .unwrap();
    assert_ne!(u.stand, k.uebersicht.stand);
    let k2 = e.projekte.kontext_fuer_test(&p).await.unwrap();
    assert!(!kontext::als_text(&k2).contains(GEHEIM));
    assert_eq!(k2.uebersicht.count, 1);
    // Erneutes Zuordnen schaltet ein bewusstes „aus“ nicht wieder ein.
    e.projekte.seite_zuordnen(&p, "s2").await.unwrap();
    assert!(!kontext::als_text(&e.projekte.kontext_fuer_test(&p).await.unwrap()).contains(GEHEIM));
    // Falsche Form wird abgewiesen.
    assert!(e
        .projekte
        .kontext_schalten(&p, &s2.id, true, Some(KontextForm::Kurzbuch), None)
        .await
        .is_err());
}

#[tokio::test]
async fn nicht_verfuegbarer_seitenbestand_entfernt_keine_mitgliedschaft() {
    let e = env().await;
    let p = projekt(&e).await;
    seite(&e, "s1", "Text");
    e.projekte.seite_zuordnen(&p, "s1").await.unwrap();
    // Bestand vorübergehend nicht lesbar: der Abgleich darf nicht entfernen.
    *e.seiten.lock().unwrap() = None;
    assert!(e.projekte.abgleichen().await.is_err());
    *e.seiten.lock().unwrap() = Some(vec![]);
    // Bestand gelesen, Seite weg: jetzt ist sie verwaist.
    assert_eq!(e.projekte.abgleichen().await.unwrap(), 1);
}

#[tokio::test]
async fn datei_hinzufuegen_kontext_und_entfernen_in_den_papierkorb() {
    let e = env().await;
    let p = projekt(&e).await;
    let ids = e
        .projekte
        .dateien_hinzufuegen(
            &p,
            &[
                quelle(&e, "notiz.md", GEHEIM),
                quelle(&e, "plan.pdf", "%PDF"),
            ],
        )
        .await
        .unwrap();
    assert_eq!(ids.len(), 2);
    let liste = e.projekte.eintraege(&p).await.unwrap();
    assert_eq!(liste.len(), 2);
    let k = e.projekte.kontext_fuer_test(&p).await.unwrap();
    assert_eq!(k.uebersicht.count, 1);
    assert!(kontext::als_text(&k).contains(GEHEIM));
    let pdf = k
        .uebersicht
        .rows
        .iter()
        .find(|r| r.hint.as_deref() == Some(kontext::hinweis::FORMAT));
    assert!(pdf.is_some(), "PDF nur mit Formathinweis");
    assert!(e.projekte.datei_entfernen(&p, &ids[0]).await.unwrap());
    let liste = e.projekte.eintraege(&p).await.unwrap();
    assert_eq!(liste.len(), 1);
    let korb = e.ablage.join(&p).join(dateien::PAPIERKORB);
    assert_eq!(std::fs::read_dir(korb).unwrap().count(), 1);
    assert!(!kontext::als_text(&e.projekte.kontext_fuer_test(&p).await.unwrap()).contains(GEHEIM));
}

#[tokio::test]
async fn absturz_vor_dem_eintragen_wird_beim_wiederanlauf_eingetragen() {
    let e = env().await;
    let p = projekt(&e).await;
    // Schritte 1–4 ohne den Dienst: Datei abgelegt, keine Mitgliedschaft.
    dateien::hinzufuegen(&e.ablage, &p, &quelle(&e, "a.txt", "a")).unwrap();
    // Absturz zwischen Ablegen und Journal: Datei ohne Eintrag.
    std::fs::write(e.ablage.join(&p).join(dateien::DATEIEN).join("b.txt"), "b").unwrap();
    assert!(e.projekte.eintraege(&p).await.unwrap().is_empty());
    assert_eq!(e.projekte.dateien_wiederanlauf().await.unwrap(), 1);
    let liste = e.projekte.eintraege(&p).await.unwrap();
    assert_eq!(liste.len(), 1, "nur die abgelegte, nicht die gefundene");
    let gefunden = e.projekte.gefundene_dateien(&p).await.unwrap();
    assert_eq!(gefunden.len(), 1);
    e.projekte
        .gefundene_datei_aufnehmen(&p, &gefunden[0].id)
        .await
        .unwrap();
    assert_eq!(e.projekte.eintraege(&p).await.unwrap().len(), 2);
    // Zweiter Lauf: nichts zu tun.
    assert_eq!(e.projekte.dateien_wiederanlauf().await.unwrap(), 0);
}

#[tokio::test]
async fn projekt_loeschen_legt_den_ordner_in_den_papierkorb() {
    let e = env().await;
    let p = projekt(&e).await;
    e.projekte
        .dateien_hinzufuegen(&p, &[quelle(&e, "a.txt", "a")])
        .await
        .unwrap();
    e.projekte.loeschen(&p).await.unwrap();
    assert!(!e.ablage.join(&p).exists());
    assert_eq!(
        std::fs::read_dir(e.ablage.join(dateien::PROJEKT_PAPIERKORB))
            .unwrap()
            .count(),
        1
    );
    // Verwaister Ordner (Absturz nach dem Löschen in der Datenbank) wird nachgeräumt.
    let q = projekt(&e).await;
    e.projekte
        .dateien_hinzufuegen(&q, &[quelle(&e, "b.txt", "b")])
        .await
        .unwrap();
    e.projekte
        .verz_fuer_test()
        .projekt_loeschen(&lokaler_principal(), &q)
        .await
        .unwrap();
    assert_eq!(
        e.projekte.verwaiste_projektordner_raeumen().await.unwrap(),
        1
    );
    assert!(!e.ablage.join(&q).exists());
}

#[tokio::test]
async fn fremde_projektdatei_liefert_keinen_text() {
    let e = env().await;
    let p = projekt(&e).await;
    let q = projekt(&e).await;
    let ids = e
        .projekte
        .dateien_hinzufuegen(&q, &[quelle(&e, "g.md", GEHEIM)])
        .await
        .unwrap();
    assert_eq!(ids.len(), 1);
    let k = e.projekte.kontext_fuer_test(&p).await.unwrap();
    assert!(k.texte.is_empty());
}

/// Freischaltung (P4c-4): Die Sperre ist aufgehoben, und trotzdem gibt es Kontext nur über das Versandtor.
/// Was der Dienst sonst nach außen gibt (Übersicht, Einträge, Projekte), trägt keinen Inhalt; den Text der
/// Einträge liefert allein `kontext_fuer_ki`, und das ruft nur das Tor (Quelltest `ohne_tor_kein_kontext_im_code`).
/// Die Abnahme setzt die Freischaltung voraus; bei gesetztem Rückbau (`PROJEKT_KI_FREIGEGEBEN = false`)
/// gilt die Gegenprobe: `kontext_fuer_ki` liefert dann nur einen Fehler.
#[tokio::test]
async fn ohne_tor_kein_kontext() {
    let e = env().await;
    let p = projekt(&e).await;
    seite(&e, "s1", GEHEIM);
    e.projekte.seite_zuordnen(&p, "s1").await.unwrap();
    // Die Übersicht zeigt den Eintrag (ohne Inhalt) …
    let u = e.projekte.kontext_uebersicht(&p).await.unwrap();
    assert_eq!(u.count, 1);
    // … ebenso Einträge und Projektliste: alles, was nach außen geht, ist frei von Inhalten.
    let nach_aussen = serde_json::to_string(&(
        &u,
        e.projekte.eintraege(&p).await.unwrap(),
        e.projekte.projekte().await.unwrap(),
    ))
    .unwrap();
    assert!(!nach_aussen.contains(GEHEIM), "Inhalt ohne Tor sichtbar");
    let k = e.projekte.kontext_fuer_ki(&p).await;
    if super::dienst::ki_freigegeben() {
        // Mit dem Tor (und nur so) kommt der Text an: Gegenprobe, dass der Test etwas sehen könnte.
        assert!(kontext::als_text(&k.unwrap()).contains(GEHEIM));
    } else {
        assert!(k.is_err(), "Rückbau: kein Kontext, auch nicht für das Tor");
    }
    // Ein Fehler trägt nie Inhalt.
    let f = e.projekte.kontext_fuer_ki("kein-projekt").await;
    assert!(f.is_err());
    assert!(!format!("{:?}", f.err()).contains(GEHEIM));
}

/// Der Rückbau bleibt ein Wert: Die Sperre steht als eine Konstante (`bool`) in `dienst.rs`, und
/// `kontext_fuer_ki` prüft sie vor dem Lesen jedes Inhalts. Der Test hängt nicht am Wert der Konstante.
#[test]
fn rueckbau_ist_eine_konstante_vor_dem_lesen() {
    let q = include_str!("dienst.rs").replace("\r\n", "\n");
    let konstante = Regex::new(r"const PROJEKT_KI_FREIGEGEBEN: bool = (true|false);").unwrap();
    assert_eq!(konstante.find_iter(&q).count(), 1, "genau eine Konstante");
    assert_eq!(q.matches("const PROJEKT_KI_FREIGEGEBEN").count(), 1);
    let f = &q[q.find("pub(super) async fn kontext_fuer_ki(").unwrap()..];
    let f = &f[..f.find("\n    }\n").unwrap()];
    assert!(f.find("PROJEKT_KI_FREIGEGEBEN").unwrap() < f.find("kontext_bauen(").unwrap());
}

/// Allowlist: den Kontext mit Inhalten baut nur `kontext_bauen` (privat in `dienst.rs`), und das
/// rufen nur die erlaubten Zugänge auf.
#[test]
fn kontext_mit_inhalten_nur_ueber_erlaubte_zugaenge() {
    const ERLAUBT: [&str; 4] = [
        "kontext_bauen",
        "kontext_uebersicht",
        "kontext_fuer_ki",
        "kontext_fuer_test",
    ];
    let quelle = include_str!("dienst.rs");
    let mut treffer = 0;
    for (pos, _) in quelle.match_indices("kontext_bauen(") {
        let davor = &quelle[..pos];
        let start = davor.rfind("fn ").expect("umschließende Funktion") + 3;
        let name: String = quelle[start..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        assert!(ERLAUBT.contains(&name.as_str()), "kontext_bauen aus {name}");
        treffer += 1;
    }
    assert_eq!(treffer, 4, "Definition und drei erlaubte Aufrufe");
    assert!(
        quelle.contains("    async fn kontext_bauen("),
        "kontext_bauen bleibt privat"
    );
    // Der volle Kontext ist sonst nirgends öffentlich.
    assert!(!quelle.contains("pub async fn kontext("));
    assert!(!quelle.contains("pub(super) async fn kontext("));
    assert!(!quelle.contains("pub(crate) async fn kontext("));
}

// ---------------------------------------------------------------- Quelltests über alle Wege (P4c-4)
//
// Die Wege: Chat und Sprache (W1, W2: `voice_call/projekt.rs`), Recherche (`recherche.rs`), KI-Dokument
// (`dokument.rs`) und Stapel (`tor.rs`, `einzellauf`). Jeder Modellaufruf im Projekt steht hinter
// `vor_versand`; jeder andere Modellaufruf der App kennt den Projektkontext nicht.

/// Ist die Datei eine Testdatei? `tests.rs`, `tests_*.rs`, `*_tests.rs` und alles unter `tests/`, dazu jede
/// Datei, die ihr Elternmodul unter `#[cfg(test)]` einbindet (`testkit.rs`, `test_support.rs`, Quelltests).
/// Bewusst nicht jede Datei mit „test“ im Namen: `selftest.rs` und `agent_bridge/test_tools.rs` sind
/// Produktivcode und gehören geprüft.
fn ist_testdatei(rel: &str, alle: &BTreeMap<String, String>) -> bool {
    let teile: Vec<&str> = rel.split('/').collect();
    let (datei, ordner) = teile.split_last().unwrap();
    let stamm = datei.trim_end_matches(".rs");
    if ordner.contains(&"tests")
        || stamm == "tests"
        || stamm.starts_with("tests_")
        || stamm.ends_with("_tests")
    {
        return true;
    }
    let eltern: Vec<String> = if ordner.is_empty() {
        vec!["lib.rs".into(), "main.rs".into()]
    } else {
        let dir = ordner.join("/");
        vec![format!("{dir}.rs"), format!("{dir}/mod.rs")]
    };
    let muster = Regex::new(&format!(
        r"#\[cfg\(test\)\]\s*(?:pub(?:\([a-z]+\))?\s+)?mod\s+{}\s*;",
        regex::escape(stamm)
    ))
    .unwrap();
    eltern
        .iter()
        .filter_map(|e| alle.get(e))
        .any(|src| muster.is_match(src))
}

/// Alle Quelldateien der App (ohne Testdateien) als `(Pfad, Code)`. Der Code ist ohne den eingebetteten
/// Testteil und ohne Kommentarzeilen; Zeilenenden sind vereinheitlicht (ein Windows-Checkout liefert `\r\n`).
fn quelldateien() -> Vec<(String, String)> {
    fn sammeln(dir: &std::path::Path, aus: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().filter_map(Result::ok) {
            let p = e.path();
            if p.is_dir() {
                sammeln(&p, aus);
            } else if p.extension().is_some_and(|x| x == "rs") {
                aus.push(p);
            }
        }
    }
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut pfade = Vec::new();
    sammeln(&src, &mut pfade);
    let alle: BTreeMap<String, String> = pfade
        .into_iter()
        .map(|p| {
            let rel = p
                .strip_prefix(&src)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let roh = std::fs::read_to_string(&p)
                .unwrap_or_else(|e| panic!("{rel}: {e}"))
                .replace("\r\n", "\n");
            (rel, roh)
        })
        .collect();
    alle.iter()
        .filter(|(rel, _)| !ist_testdatei(rel, &alle))
        .map(|(rel, roh)| {
            let ohne_tests = roh
                .split("\n#[cfg(test)]\nmod tests {")
                .next()
                .unwrap_or(roh);
            let code = ohne_tests
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n");
            (rel.clone(), code)
        })
        .collect()
}

/// Die Auswahl der Quelldateien trifft Produktivcode mit „test“ im Namen und lässt die Testdateien weg.
#[test]
fn quelldateien_nehmen_produktivcode_mit_test_im_namen_und_keine_testdateien() {
    let namen: Vec<String> = quelldateien().into_iter().map(|(r, _)| r).collect();
    for da in [
        "selftest.rs",
        "agent_bridge/test_tools.rs",
        "projekte/tor.rs",
    ] {
        assert!(namen.iter().any(|n| n == da), "{da} fehlt");
    }
    for weg in [
        "projekte/tests_p4.rs",
        "projekte/tests.rs",
        "voice_call/projekt_quelltests.rs",
        "voice_call/projekt/tests.rs",
        "agent_bridge/testkit.rs",
        "commands/voice_tools/projekt_tests.rs",
    ] {
        assert!(!namen.iter().any(|n| n == weg), "{weg} ist Testcode");
    }
}

fn code_von<'a>(dateien: &'a [(String, String)], rel: &str) -> &'a str {
    dateien
        .iter()
        .find(|(r, _)| r == rel)
        .unwrap_or_else(|| panic!("{rel} fehlt"))
        .1
        .as_str()
}

/// Der Rumpf der Funktion `name`: von `fn name(` bis zur schließenden Klammer in derselben Einrückung.
fn rumpf<'a>(code: &'a str, name: &str) -> &'a str {
    let start = code
        .find(&format!("fn {name}("))
        .unwrap_or_else(|| panic!("fn {name} fehlt"));
    let zeile = code[..start].rfind('\n').map_or(0, |i| i + 1);
    let einzug = " ".repeat(code[zeile..start].len() - code[zeile..start].trim_start().len());
    let ende = code[start..]
        .find(&format!("\n{einzug}}}\n"))
        .map_or(code.len(), |e| start + e + 1);
    &code[zeile..ende]
}

/// Ohne Tor kein Kontext, im Code: Den Kontexttext baut und liefert nur das Tor, und kein öffentlicher Zugang
/// des Dienstes gibt einen Kontext mit Inhalten heraus (`kontext_fuer_ki` ist `pub(super)`). Die Prüfung
/// geht über Wörter statt über Pfade (`kontext::als_text(`), damit eine Umbenennung beim Import sie nicht
/// umgeht: jeder Aufruf von `als_text(`, jeder `Kontext>` oder `Kontext,` in einer Signatur, jedes
/// `KiBereich::Projekt(`.
#[test]
fn ohne_tor_kein_kontext_im_code() {
    let dateien = quelldateien();
    let aufruf = Regex::new(r"\bals_text\s*\(").unwrap();
    let alias = Regex::new(r"\bals_text\s+as\b").unwrap();
    // Aufrufe, nicht die Definitionen (`fn als_text(`).
    let mit_text: Vec<&str> = dateien
        .iter()
        .filter(|(_, c)| {
            aufruf
                .find_iter(c)
                .any(|m| !c[..m.start()].trim_end().ends_with("fn"))
        })
        .map(|(r, _)| r.as_str())
        .collect();
    assert_eq!(mit_text, vec!["projekte/tor.rs"], "Kontexttext nur im Tor");
    for (rel, code) in &dateien {
        assert!(
            !alias.is_match(code),
            "{rel}: `als_text` unter anderem Namen"
        );
    }
    // Der Kontexttyp mit Inhalten (nicht der gleichnamige des Sprachdienstes) steht nur im Dienst, im
    // Tor und in seinem eigenen Modul, und nie in einer öffentlichen Signatur von Dienst oder Tor.
    let typ = Regex::new(r"\bKontext\s*[>,]|\bKontext\s+as\b").unwrap();
    for (rel, code) in &dateien {
        let betrifft_projekte = rel.starts_with("projekte/") || code.contains("projekte::");
        for zeile in code.lines().filter(|z| typ.is_match(z)) {
            if !betrifft_projekte {
                continue;
            }
            // Der Transport hat einen eigenen Typ gleichen Namens (Anbieterdaten, kein Projektinhalt).
            // Ausgenommen ist nur diese eine Importzeile; ein Import aus `projekte` fiele weiter auf.
            if rel == "llm_versand/transport/http.rs"
                && zeile == "use super::{Ausgabe, Fehlschlag, Kontext, Versuch};"
            {
                let eltern = code_von(&dateien, "llm_versand/transport/mod.rs");
                assert!(eltern.contains("struct Kontext<'a>"));
                assert!(!eltern.contains("projekte::kontext"));
                continue;
            }
            // Ebenso der Sprachdienst, dessen Typ in seinem eigenen Modul steht.
            if rel == "sprachdienst/app.rs"
                && zeile == "use super::kontext::{Konfig, Kontext, Meldung};"
            {
                let eigenes = code_von(&dateien, "sprachdienst/kontext.rs");
                assert!(eigenes.contains("pub struct Kontext {"));
                assert!(!eigenes.contains("projekte::"));
                continue;
            }
            assert!(
                [
                    "projekte/dienst.rs",
                    "projekte/tor.rs",
                    "projekte/kontext.rs"
                ]
                .contains(&rel.as_str()),
                "{rel}: Kontext mit Inhalten nur in Dienst, Tor und kontext.rs: {zeile}"
            );
            let z = zeile.trim_start();
            if rel == "projekte/kontext.rs" {
                continue;
            }
            assert!(
                !z.starts_with("pub async fn")
                    && !z.starts_with("pub fn")
                    && !z.starts_with("pub(crate)"),
                "{rel}: Kontext mit Inhalten darf nicht öffentlich sein: {z}"
            );
        }
    }
    // Der Projektbereich der Ablage-Auszüge wird nur im Tor aufgebaut (in `ablage/ki.rs` steht der Typ selbst).
    let bereich: Vec<&str> = dateien
        .iter()
        .filter(|(r, c)| r != "ablage/ki.rs" && c.contains("KiBereich::Projekt("))
        .map(|(r, _)| r.as_str())
        .collect();
    assert_eq!(
        bereich,
        vec!["projekte/tor.rs"],
        "KiBereich::Projekt nur im Tor"
    );
}

/// Allowlist der Modellaufrufe (`send_chat_completion*`): Jede Datei der App mit einem direkten Aufruf ist
/// hier eingeordnet, entweder als Projektweg (hinter dem Tor) oder als Aufrufer ohne Projektkontext (der das
/// Projektmodul nicht kennt). Ein neuer Aufruf in einer unbekannten Datei lässt den Test scheitern.
#[test]
fn allowlist_modellaufrufe_alle_wege_ueber_das_tor() {
    const PROJEKTWEGE: [&str; 4] = [
        "voice_call/mod.rs",
        "voice_call/turn.rs",
        "voice_call/projekt.rs",
        "projekte/zustand.rs",
    ];
    // Das Buchgespräch trägt keinen Projektkontext, sein Modell hängt aber an der Klasse der Seite.
    const SEITENWEGE: [&str; 1] = ["book_ai/talk/mod.rs"];
    const OHNE_PROJEKTKONTEXT: [&str; 8] = [
        "actions.rs",
        "books.rs",
        "managers/meetings/chat/controller.rs",
        "summarizer.rs",
        "sync/booktalk_relay.rs",
        // Modell-Relay: versendet Nachrichten der Anfrage, liest keinen Projektkontext und nutzt kein Tor.
        "sync/model_chat.rs",
        "tagging.rs",
        "translator.rs",
    ];
    let dateien = quelldateien();
    let mit_aufruf: Vec<&str> = dateien
        .iter()
        // `llm_versand/` ist der Transport und die Übergangsfassade selbst (lva#604), kein Aufrufer.
        .filter(|(r, c)| {
            r != "llm_client.rs"
                && !r.starts_with("llm_versand/")
                && c.contains("send_chat_completion")
        })
        .map(|(r, _)| r.as_str())
        .collect();
    for rel in &mit_aufruf {
        assert!(
            PROJEKTWEGE.contains(rel)
                || SEITENWEGE.contains(rel)
                || OHNE_PROJEKTKONTEXT.contains(rel),
            "{rel}: neuer Modellaufruf. Hier einordnen: Projektweg (hinter vor_versand), Seitenweg (hinter netz_erlaubt) oder ohne Projektkontext"
        );
    }
    for rel in PROJEKTWEGE
        .iter()
        .chain(SEITENWEGE.iter())
        .chain(OHNE_PROJEKTKONTEXT.iter())
    {
        assert!(
            mit_aufruf.contains(rel),
            "{rel} ruft kein send_chat_completion* mehr: die Liste pflegen"
        );
    }
    // Seitenwege kennen vom Projektmodul nur die Bindung und fragen sie unmittelbar vor dem einzigen Versand.
    for rel in SEITENWEGE {
        let code = code_von(&dateien, rel);
        let bindung = "use crate::projekte::zustand::Seitenbindung;";
        assert_eq!(code.matches("projekte::").count(), 1, "{rel}");
        assert!(code.contains(bindung), "{rel}");
        for verboten in [
            "wai_projekte",
            "ProjektTor",
            "kontext_fuer_ki",
            "KontextQuelle",
        ] {
            assert!(!code.contains(verboten), "{rel}: `{verboten}` ohne Tor");
        }
        assert_eq!(code.matches("send_chat_completion").count(), 1, "{rel}");
        let klasse = code
            .find("!self.seite.netz_erlaubt().await")
            .expect("Klassenprüfung fehlt");
        assert!(klasse < code.find("send_chat_completion").unwrap(), "{rel}");
        assert!(
            code.contains("self.seite.nachweis().mit_freitext().mit(call)"),
            "{rel}"
        );
    }
    // Aufrufer ohne Projektkontext kennen weder das Tor noch den Kontext.
    for rel in OHNE_PROJEKTKONTEXT {
        let code = code_von(&dateien, rel);
        for verboten in [
            "projekte::",
            "wai_projekte",
            "ProjektTor",
            "kontext_fuer_ki",
            "KontextQuelle",
        ] {
            // Skripte dürfen ausschließlich den Buchnachweis des Kerns verwenden.
            if rel == "books.rs" && verboten == "projekte::" {
                assert_eq!(code.matches("projekte::").count(), 8);
                assert_eq!(
                    code.matches("versandschutz::bibliothek_schreiben()")
                        .count(),
                    5
                );
                assert!(code.contains("Nachweis::seite(&buch)"));
                assert!(code.contains("Nachweis::ohne()"));
                assert!(code.contains("Seitenbindung::neu(&app, id).await"));
                assert!(code.contains(".mit(generate("));
                continue;
            }
            // Prompt und Beleg müssen aus derselben Eingabe stammen.
            if rel == "managers/meetings/chat/controller.rs" && verboten == "projekte::" {
                let aufruf = rumpf(code, "call_llm");
                assert!(aufruf.contains("build_user_prompt(eingabe)"));
                assert!(aufruf.contains("eingabe\n        .nachweis()"));
                // Text geteilt: Die Aufruferliste zählt sonst diese Datei als Nutzer der Fassade.
                assert!(aufruf.contains(concat!(
                    ".mit(crate::llm_versand::",
                    "uebergang::send_chat_completion_stream("
                )));
                let prompt = code_von(&dateien, "managers/meetings/chat/prompt.rs");
                let beleg = rumpf(prompt, "nachweis");
                assert!(beleg.contains("ex.meeting_id.clone()"));
                assert!(beleg.contains("karte.meeting.id.clone()"));
                assert!(beleg.contains("self.history.trim()"));
                assert!(beleg.contains("self.question.trim()"));
                assert!(beleg.contains("versandschutz::Nachweis::besprechungen(ids)"));
                assert!(beleg.contains("nachweis.mit_freitext()"));
            }
            assert!(!code.contains(verboten), "{rel}: `{verboten}` ohne Tor");
        }
    }
}

/// Im Projektzweig steht `vor_versand` vor jedem Modellaufruf: Chat und Sprache (die Zweige kehren vor dem
/// gewöhnlichen Versand zurück, der Sendeweg des Projekts steht hinter `vor_versand`), KI-Dokument und
/// Stapel (`einzellauf`), Recherche (die Modellquelle der Einstellungen gilt nur ohne Projektkontext).
#[test]
fn projektzweig_vor_versand_steht_vor_jedem_modellaufruf() {
    let dateien = quelldateien();
    // W1: Chat mit Texteingabe und Sprachgespräch Stufe 1.
    let r = rumpf(code_von(&dateien, "voice_call/mod.rs"), "voice_call_chat");
    let zweig = r.find("return projekt::chat(").expect("Projektzweig fehlt");
    assert!(zweig < r.find("send_chat_completion_stream_routed(").unwrap());
    // W2: Sprachgespräch Stufe 2 (Sprecher und Denker).
    let r = rumpf(code_von(&dateien, "voice_call/turn.rs"), "voice_call_turn");
    let zweig = r.find("projekt::durchgang(").expect("Projektzweig fehlt");
    assert!(zweig < r.find("send_chat_completion_stream(").unwrap());
    // Der Kern beider: erst das Tor, dann der Versand; der einzige Sendeweg des Projekts ist `LlmWeg`.
    let projekt = code_von(&dateien, "voice_call/projekt.rs");
    let kern = rumpf(projekt, "durchlauf_kern");
    assert!(kern.find(".vor_versand(").unwrap() < kern.find("weg.senden(").unwrap());
    assert_eq!(projekt.matches("send_chat_completion").count(), 1);
    assert!(
        projekt.find("impl Modellweg for LlmWeg").unwrap()
            < projekt.find("send_chat_completion").unwrap()
    );
    // KI-Dokument und Stapel: derselbe Einzellauf, der Versand steht hinter dem Tor.
    let tor = code_von(&dateien, "projekte/tor.rs");
    let lauf = rumpf(tor, "einzellauf");
    assert!(lauf.find("self.vor_versand(").unwrap() < lauf.find("versand.senden(").unwrap());
    assert!(rumpf(tor, "stapel").contains("self.einzellauf("));
    let dokument = code_von(&dateien, "projekte/dokument.rs");
    assert!(dokument.contains(".einzellauf("));
    assert!(!dokument.contains("send_chat_completion"));
    // Recherche: mit Projektkontext das Ziel aus dem Tor, die Modellquelle der Einstellungen nur ohne.
    // Die Reihenfolge sichert der Typ: `weg_modell` nimmt ein `FreigegebenesZiel`, das nur eine Freigabe
    // oder Fortsetzung des Tors herausgibt (Feld privat in `tor.rs`). Ein Test auf Dateipositionen wäre
    // hier falsch-grün (`weg_modell` steht ohnehin hinter dem Halt); geprüft wird darum die Form.
    let rech = code_von(&dateien, "projekte/recherche.rs");
    assert!(!rech.contains("send_chat_completion"));
    assert!(
        rech.contains("fn weg_modell(weg: Arc<dyn Modellweg>, ziel: FreigegebenesZiel)"),
        "weg_modell nimmt nur ein vom Tor freigegebenes Ziel"
    );
    assert_eq!(rech.matches("weg.senden(").count(), 1, "ein Sendeweg");
    assert!(rumpf(rech, "weg_modell").contains("weg.senden("));
    assert!(
        !rech.contains("Ziel {"),
        "kein Ziel-Literal in der Recherche"
    );
    // Beide Aufrufer (Lauf mit der Freigabe `f`, Fortsetzen mit der `fortsetzung`) holen das Ziel aus dem Tor
    // und reichen genau dieses an `weg_modell`.
    let beleg = Regex::new(r"let (\w+) = (f|fortsetzung)\.freigegebenes_ziel\(\);").unwrap();
    let belege: Vec<(String, String)> = beleg
        .captures_iter(rech)
        .map(|c| (c[1].to_string(), c[2].to_string()))
        .collect();
    let woher: Vec<&str> = belege.iter().map(|(_, q)| q.as_str()).collect();
    assert_eq!(woher, vec!["f", "fortsetzung"], "Freigabe und Fortsetzung");
    assert_eq!(
        rech.matches("weg_modell(").count(),
        3,
        "Definition und zwei Aufrufe"
    );
    for (var, _) in &belege {
        assert!(
            rech.contains(&format!("weg_modell(ki.weg.clone(), {var})")),
            "weg_modell bekommt das Ziel aus dem Tor ({var})"
        );
    }
    let ohne = rech
        .match_indices("self.modelle.modell(")
        .collect::<Vec<_>>();
    assert_eq!(ohne.len(), 2, "Lauf und Fortsetzen");
    for (pos, _) in ohne {
        assert!(
            rech[pos.saturating_sub(60)..pos].contains("None =>"),
            "die Modellquelle der Einstellungen gilt nur ohne Projektkontext"
        );
    }
    // Jeder Weg des Tors hat genau eine Stelle im Code, die ihn eröffnet (Chat und Sprache teilen sich
    // `Weg::Sprache`).
    for (weg, rel) in [
        ("Weg::Sprache", "voice_call/projekt.rs"),
        ("Weg::Recherche", "projekte/recherche.rs"),
        ("Weg::Dokument", "projekte/dokument.rs"),
        ("Weg::Stapel", "projekte/tor.rs"),
    ] {
        let stellen: Vec<&str> = dateien
            .iter()
            .filter(|(_, c)| c.contains(&format!("weg: {weg},")))
            .map(|(r, _)| r.as_str())
            .collect();
        assert_eq!(stellen, vec![rel], "{weg}");
    }
}

#[tokio::test]
async fn bestand_alle_klassen_leer_archiviert_und_ohne_projekte() {
    use super::versandschutz::{Nachweis, TESTBESTAND};
    for (klasse, art9, gesperrt) in [
        (Klasse::Public, false, false),
        (Klasse::Internal, false, false),
        (Klasse::Personal, false, true),
        (Klasse::Special, false, true),
        (Klasse::Restricted, false, true),
        (Klasse::Internal, true, true),
    ] {
        let e = env().await;
        let data = e._dir.path().to_owned();
        let d = &e.projekte;
        assert!(!d.geschuetzter_bestand(&data).await);
        assert!(d.verz_index.lock().await.is_none());
        let p = d.anlegen("P", klasse, art9).await.unwrap().id;
        assert!(!d.geschuetzter_bestand(&data).await);
        seite(&e, "page_test", "Beleg");
        if klasse == Klasse::Public {
            // Die Seite selbst hat die Mindestklasse INTERNAL.
            assert!(d.seite_zuordnen(&p, "page_test").await.is_err());
        } else {
            d.seite_zuordnen(&p, "page_test").await.unwrap();
        }
        d.archivieren_fuer_test(&p).await.unwrap();
        assert_eq!(d.geschuetzter_bestand(&data).await, gesperrt);
        let pruefung = TESTBESTAND
            .scope((d.clone(), data), Nachweis::ohne().pruefen())
            .await;
        assert_eq!(pruefung.is_err(), gesperrt);
    }
}

#[tokio::test]
async fn mehrfachzuordnung_aendert_kontextstand_und_sperrt_den_neuversuch() {
    use super::versandschutz::{Nachweis, TESTBESTAND};
    let e = env().await;
    let d = &e.projekte;
    let data = e._dir.path().to_owned();
    let p = projekt(&e).await;
    let privat = d.anlegen("P", Klasse::Personal, false).await.unwrap().id;
    seite(&e, "page_test", "Beleg");
    d.seite_zuordnen(&p, "page_test").await.unwrap();
    let k = d.kontext_fuer_test(&p).await.unwrap();
    assert_eq!(k.texte[0].klasse, Klasse::Internal);
    let (bindung, _) = super::zustand::Seitenbindung::test(Klasse::Internal);
    let nachweis = Nachweis::seite(&bindung);
    TESTBESTAND
        .scope((d.clone(), data.clone()), async {
            let mut anfragen = 0;
            for versuch in 0..2 {
                if versuch == 1 {
                    d.seite_zuordnen(&privat, "page_test").await.unwrap();
                }
                if let Ok(_schutz) = nachweis.clone().pruefen().await {
                    anfragen += 1;
                }
            }
            assert_eq!(anfragen, 1);
            assert!(Nachweis::ohne().pruefen().await.is_err());
        })
        .await;
    let neu = d.kontext_fuer_test(&p).await.unwrap();
    assert_eq!(neu.texte[0].klasse, Klasse::Personal);
    assert_ne!(k.uebersicht.stand, neu.uebersicht.stand);
    assert_eq!(d.seitenklasse(&data, "page_test").await, Klasse::Personal);
}

#[tokio::test]
async fn unlesbarer_bestand_und_buchindex_mit_fassung() {
    let e = env().await;
    let d = &e.projekte;
    let data = e._dir.path();
    let p = projekt(&e).await;
    let buch = data.join("books").join("book_test");
    std::fs::create_dir_all(&buch).unwrap();
    let meta = buch.join("buch.json");
    std::fs::write(&meta, "{").unwrap();
    assert_eq!(d.seitenklasse(data, "book_test").await, Klasse::Restricted);
    assert!(d.verz_index.lock().await.is_none());
    seite(&e, "page_test", "Beleg");
    d.seite_zuordnen(&p, "page_test").await.unwrap();
    let _schutz = super::versandschutz::bibliothek_schreiben().await;
    std::fs::write(
        &meta,
        r#"{"id":"book_test","title":"B","created_ms":0,"page_ids":["page_test"],"characters":[]}"#,
    )
    .unwrap();
    drop(_schutz);
    assert_eq!(d.seitenklasse(data, "book_test").await, Klasse::Internal);
    let leser = super::versandschutz::lesen().await;
    assert_eq!(
        d.seitenklasse_gesperrt(data, "book_test").await,
        Klasse::Internal
    );
    let alt = d.verz_index.lock().await.clone().unwrap();
    assert_eq!(
        d.seitenklasse_gesperrt(data, "book_test").await,
        Klasse::Internal
    );
    assert!(Arc::ptr_eq(
        &alt,
        d.verz_index.lock().await.as_ref().unwrap()
    ));
    drop(leser);
    let _schutz = super::versandschutz::bibliothek_schreiben().await;
    std::fs::write(&meta, "{").unwrap();
    drop(_schutz);
    assert_eq!(d.seitenklasse(data, "book_test").await, Klasse::Restricted);
}

#[tokio::test]
async fn sql_buchscan_und_uebergabe_beide_reihenfolgen() {
    use super::versandschutz::{Nachweis, TESTBESTAND, TESTPAUSE};
    use tokio::sync::Barrier;
    for punkt in [1, 2] {
        let e = env().await;
        let d = &e.projekte;
        let p = d.anlegen("P", Klasse::Personal, false).await.unwrap().id;
        let data = e._dir.path().to_owned();
        seite(&e, "page_test", "Beleg");
        let (seite, _) = super::zustand::Seitenbindung::test(Klasse::Internal);
        let nachweis = Nachweis::seite(&seite);
        let buch = data.join("books").join("book_test");
        std::fs::create_dir_all(&buch).unwrap();
        std::fs::write(
            buch.join("buch.json"),
            r#"{"id":"book_test","title":"B","created_ms":0,"page_ids":["page_test"],"characters":[]}"#,
        ).unwrap();
        let (buch, _) = super::zustand::Seitenbindung::test_mit_id("book_test", Klasse::Internal);
        let nachweis = if punkt == 1 {
            Nachweis::seite(&buch)
        } else {
            nachweis
        };
        use crate::managers::tts::providers::{
            openai_speech::TESTSERVER_IM_NETZ,
            test_http::{speech_reply, FakeServer},
            CancelToken, OpenAiSpeechConfig, OpenAiSpeechProvider, SynthesisOptions, TtsProvider,
        };
        let server = FakeServer::start(|req| speech_reply(req, std::time::Duration::ZERO)).await;
        let provider = OpenAiSpeechProvider::new(OpenAiSpeechConfig {
            base_url: format!("{}/v1", server.root),
            model: "test-modell".into(),
            ..Default::default()
        });
        let opts = SynthesisOptions::default();
        let cancel = CancelToken::detached();
        let senden = || {
            TESTBESTAND.scope(
                (d.clone(), data.clone()),
                nachweis.clone().mit(
                    TESTSERVER_IM_NETZ.scope((), provider.synthesize("Beleg", &opts, &cancel)),
                ),
            )
        };
        let erreicht = Arc::new(Barrier::new(2));
        let weiter = Arc::new(Barrier::new(2));
        let versand = TESTPAUSE.scope((punkt, erreicht.clone(), weiter.clone()), senden());
        let zuordnung = async {
            erreicht.wait().await;
            let mut schreiben = Box::pin(d.seite_zuordnen(&p, "page_test"));
            assert!(futures_util::poll!(&mut schreiben).is_pending());
            weiter.wait().await;
            schreiben.await.unwrap();
        };
        let (antwort, ()) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            tokio::join!(versand, zuordnung)
        })
        .await
        .unwrap();
        antwort.unwrap();
        assert_eq!(server.count("/v1/audio/speech"), 1);
        assert!(TESTBESTAND
            .scope((d.clone(), data.clone()), nachweis.clone().pruefen())
            .await
            .is_err());

        // Umgekehrte Reihenfolge: die Zuordnung ist abgeschlossen, bevor
        // der Leser die Prüfung beginnen darf.
        d.seite_entfernen(&p, "page_test").await.unwrap();
        let start = Barrier::new(2);
        let schreiben = async {
            d.seite_zuordnen(&p, "page_test").await.unwrap();
            start.wait().await;
        };
        let danach = async {
            start.wait().await;
            assert!(senden().await.is_err());
        };
        tokio::join!(schreiben, danach);
        assert_eq!(server.count("/v1/audio/speech"), 1);
    }
}

#[tokio::test]
async fn netzstimme_bestand_und_zuordnung_zwischen_zwei_anfragen() {
    use super::versandschutz::{Nachweis, TESTBESTAND};
    use crate::managers::tts::providers::{
        openai_speech::TESTSERVER_IM_NETZ,
        test_http::{speech_reply, FakeServer, Reply},
        CancelToken, OpenAiSpeechConfig, OpenAiSpeechProvider, SynthesisOptions, TtsProvider,
    };
    let e = env().await;
    let d = &e.projekte;
    let privat = d.anlegen("P", Klasse::Personal, false).await.unwrap().id;
    seite(&e, "page_test", "Beleg");
    // Wie ein echter Sprachserver: andere Pfade gibt es nicht.
    let server = FakeServer::start(|req| {
        if req.path == "/v1/audio/speech" {
            speech_reply(req, std::time::Duration::ZERO)
        } else {
            Reply::text(404, "")
        }
    })
    .await;
    let provider = OpenAiSpeechProvider::new(OpenAiSpeechConfig {
        base_url: format!("{}/v1", server.root),
        model: "test-modell".into(),
        ..Default::default()
    });
    let opts = SynthesisOptions::default();
    let cancel = CancelToken::detached();
    let senden = || TESTSERVER_IM_NETZ.scope((), provider.synthesize("Beleg", &opts, &cancel));
    let (seite, _) = super::zustand::Seitenbindung::test(Klasse::Internal);
    let nachweis = seite.nachweis();
    TESTBESTAND
        .scope((d.clone(), e._dir.path().to_owned()), async {
            Nachweis::ohne().mit(senden()).await.unwrap();
            nachweis.clone().mit(senden()).await.unwrap();
            d.seite_zuordnen(&privat, "page_test").await.unwrap();
            assert!(nachweis.mit(senden()).await.is_err());
            assert!(Nachweis::ohne().mit(senden()).await.is_err());
            assert_eq!(server.count("/v1/audio/speech"), 2);
            // Derselbe Server auf dem eigenen Rechner ist keine Netzstimme.
            let lokal = provider.synthesize("Beleg", &opts, &cancel);
            Nachweis::ohne().mit(lokal).await.unwrap();
            assert_eq!(server.count("/v1/audio/speech"), 3);
        })
        .await;
}

#[tokio::test]
async fn netzstimme_uebergabe_blockiert_zuordnung_nur_bis_zum_header() {
    use super::versandschutz::{TESTBESTAND, TESTPAUSE};
    use crate::managers::tts::providers::{
        openai_speech::TESTSERVER_IM_NETZ,
        test_http::{FakeServer, Reply, StreamEnd},
        AudioEncoding, CancelToken, OpenAiSpeechConfig, OpenAiSpeechProvider, SynthesisOptions,
        TtsProvider,
    };
    use std::time::Duration;
    use tokio::sync::Barrier;

    let e = env().await;
    let d = &e.projekte;
    let privat = d.anlegen("P", Klasse::Personal, false).await.unwrap().id;
    seite(&e, "page_test", "Beleg");
    let server =
        FakeServer::start(|_| Reply::stream(vec![vec![0; 8]], Duration::ZERO, StreamEnd::Stall))
            .await;
    let provider = OpenAiSpeechProvider::new(OpenAiSpeechConfig {
        base_url: format!("{}/v1", server.root),
        model: "test-modell".into(),
        ..Default::default()
    });
    let cancel = CancelToken::detached();
    let opts = SynthesisOptions {
        format: AudioEncoding::Pcm16Le,
        timeout: Duration::from_secs(10),
        ..Default::default()
    };
    let erreicht = Arc::new(Barrier::new(2));
    let weiter = Arc::new(Barrier::new(2));
    let synthese = TESTBESTAND.scope(
        (d.clone(), e._dir.path().to_owned()),
        TESTPAUSE.scope(
            (2, erreicht.clone(), weiter.clone()),
            TESTSERVER_IM_NETZ.scope((), provider.synthesize("Beleg", &opts, &cancel)),
        ),
    );
    let zuordnung = async {
        erreicht.wait().await;
        let mut schreiben = Box::pin(d.seite_zuordnen(&privat, "page_test"));
        assert!(futures_util::poll!(&mut schreiben).is_pending());
        weiter.wait().await;
        schreiben.await.unwrap();
        while server.count("/v1/audio/speech") == 0 {
            tokio::task::yield_now().await;
        }
        assert_eq!(server.count("/v1/audio/speech"), 1);
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        tokio::select! {
            _ = synthese => panic!("Antwortkörper ist noch offen"),
            _ = zuordnung => {}
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn schreiber_wartet_nicht_auf_antwortheader() {
    use super::versandschutz::{Nachweis, TESTBESTAND};
    use crate::managers::tts::providers::{
        openai_speech::TESTSERVER_IM_NETZ,
        test_http::{FakeServer, Reply},
        CancelToken, OpenAiSpeechConfig, OpenAiSpeechProvider, SynthesisOptions, TtsProvider,
    };
    use std::time::Duration;
    let (dir, _mdir, d, p) = versandumgebung().await;
    let server = FakeServer::start(|_| Reply::Hang).await;
    let provider = OpenAiSpeechProvider::new(OpenAiSpeechConfig {
        base_url: format!("{}/v1", server.root),
        model: "test-modell".into(),
        ..Default::default()
    });
    let opts = SynthesisOptions::default();
    let cancel = CancelToken::detached();
    let versand = TESTBESTAND.scope(
        (d.clone(), dir.path().to_owned()),
        Nachweis::ohne()
            .mit(TESTSERVER_IM_NETZ.scope((), provider.synthesize("Beleg", &opts, &cancel))),
    );
    let schreiben = async {
        while server.count("/v1/audio/speech") == 0 {
            tokio::task::yield_now().await;
        }
        d.seite_zuordnen(&p, "page_test").await.unwrap();
    };
    tokio::time::timeout(Duration::from_secs(3), async {
        tokio::select! {
            _ = versand => panic!("Antwort steht noch aus"),
            _ = schreiben => {}
        }
    })
    .await
    .unwrap();
    assert_eq!(server.count("/v1/audio/speech"), 1);
}

#[tokio::test]
async fn sprachdienst_agentenbruecke_workflows_herkunftsmatrix() {
    use super::versandschutz::{Nachweis, TESTBESTAND};
    use crate::managers::tts::providers::{
        openai_speech::TESTSERVER_IM_NETZ,
        test_http::{speech_reply, FakeServer},
        CancelToken, OpenAiSpeechConfig, OpenAiSpeechProvider, SynthesisOptions, TtsProvider,
    };
    let (dir, _mdir, d, p) = versandumgebung().await;
    let (seite, _) = super::zustand::Seitenbindung::test(Klasse::Internal);
    let alt = seite.nachweis();
    let (falsch, _) = super::zustand::Seitenbindung::test_mit_id("page_frei", Klasse::Internal);
    d.seite_zuordnen(&p, "page_test").await.unwrap();
    let server = FakeServer::start(|req| speech_reply(req, std::time::Duration::ZERO)).await;
    let provider = OpenAiSpeechProvider::new(OpenAiSpeechConfig {
        base_url: format!("{}/v1", server.root),
        model: "test-modell".into(),
        ..Default::default()
    });
    let opts = SynthesisOptions::default();
    let cancel = CancelToken::detached();
    let senden = || provider.synthesize("Fremder Text", &opts, &cancel);
    TESTBESTAND
        .scope(
            (d, dir.path().to_owned()),
            TESTSERVER_IM_NETZ.scope((), async {
                for (fall, nachweis) in [
                    ("fehlend", Nachweis::ohne()),
                    ("falsch", falsch.nachweis()),
                    ("veraltet", alt),
                ] {
                    let dienst = crate::sprachdienst::app::sprachauftrag(senden());
                    let agent = crate::agent_bridge::tools::app_host::audioauftrag(senden());
                    let workflow = crate::managers::workflows::app_services::audioauftrag(senden());
                    let (a, b, c) = nachweis
                        .mit(async { tokio::join!(dienst, agent, workflow) })
                        .await;
                    assert!(a.is_err() && b.is_err() && c.is_err(), "{fall}");
                    assert!(server.requests().is_empty(), "{fall}");
                }
            }),
        )
        .await;
}

#[tokio::test]
async fn bestand_wird_bis_zum_schreiben_wiederverwendet() {
    use super::versandschutz::{testfassung, Nachweis, TESTBESTAND, TESTPAUSE};
    use tokio::sync::Barrier;
    let (dir, _mdir, d, p) = versandumgebung().await;
    let lesen = || {
        TESTBESTAND.scope(
            (d.clone(), dir.path().to_owned()),
            Nachweis::ohne().pruefen(),
        )
    };
    // Schreibt ein anderer Test zwischen den beiden Lesungen, ist eine neue Lesung richtig: dann wiederholen.
    let mut wiederverwendet = false;
    for _ in 0..200 {
        let vorher = testfassung();
        drop(lesen().await.unwrap());
        let (erreicht, weiter) = (Arc::new(Barrier::new(2)), Arc::new(Barrier::new(2)));
        tokio::select! {
            r = TESTPAUSE.scope((1, erreicht.clone(), weiter), lesen()) => {
                drop(r.unwrap());
                wiederverwendet = true;
                break;
            }
            _ = erreicht.wait() => assert_ne!(
                testfassung(),
                vorher,
                "neu gelesen, obwohl niemand geschrieben hat"
            ),
        }
    }
    assert!(wiederverwendet, "der Bestand wurde nie wiederverwendet");
    d.seite_zuordnen(&p, "page_test").await.unwrap();
    assert!(lesen().await.is_err());
}

#[tokio::test]
async fn fremde_buchaenderung_sperrt_sofort() {
    use super::tests_p4c as f;
    use super::versandschutz::{Nachweis, TESTBESTAND};
    let e = f::env().await;
    let d = &e.dienst;
    let p = f::projekt(&e, Klasse::Personal).await;
    let data = e.ordner.parent().unwrap();
    f::seite(&e, "page_frei", "Beleg");
    f::buch(&e, "book_test", None, "Beleg");
    let buch = data.join("books/book_test");
    std::fs::create_dir_all(&buch).unwrap();
    let meta = buch.join("buch.json");
    std::fs::write(
        &meta,
        r#"{"id":"book_test","title":"B","created_ms":0,"page_ids":["page_test"],"characters":[]}"#,
    )
    .unwrap();
    d.buch_zuordnen(&p, "book_test").await.unwrap();
    let (seite, _) = super::zustand::Seitenbindung::test_mit_id("page_frei", Klasse::Internal);
    let lesen = || {
        TESTBESTAND.scope(
            (d.clone(), data.to_owned()),
            Nachweis::seite(&seite).pruefen(),
        )
    };
    // Das Buch gibt die Schutzklasse an die neu aufgenommene Seite weiter.
    drop(lesen().await.unwrap());
    assert!(d.verz_index.lock().await.is_some());
    std::fs::write(
        &meta,
        r#"{"id":"book_test","title":"B","created_ms":0,"page_ids":["page_test","page_frei"],"characters":[]}"#,
    )
    .unwrap();
    assert!(lesen().await.is_err());
}

#[test]
fn herkunftsmatrix_einstiege_nur_ueber_freitext() {
    // Die drei echten Einstiege benötigen Tauri-Zustand und einen TtsManager.
    // Je Datei genau ein Aufruf, direkt in der geprüften Hülle.
    for (code, einstieg, huelle, aufruf) in [
        (
            include_str!("../sprachdienst/app.rs"),
            "fn sprechen(",
            "sprachauftrag",
            "tts.synthesize_wavs(&text,stimme.as_deref(),&abbruch).await",
        ),
        (
            include_str!("../agent_bridge/tools/app_host.rs"),
            "fn render_audio(",
            "audioauftrag",
            "tts.speak_to_file(text,&target_text,None,)",
        ),
        (
            include_str!("../managers/workflows/app_services.rs"),
            "fn render_speech(",
            "audioauftrag",
            "tts.speak_to_file(text,&out_text,None)",
        ),
    ] {
        let funktion = code
            .split_once(einstieg)
            .unwrap()
            .1
            .split_once("\n    }")
            .unwrap()
            .0;
        let funktion: String = funktion.chars().filter(|c| !c.is_whitespace()).collect();
        let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
        let erwartung = if huelle == "sprachauftrag" {
            format!("{huelle}(asyncmove{{{aufruf}}})")
        } else {
            format!("{huelle}({aufruf})")
        };
        assert_eq!(funktion.matches(&erwartung).count(), 1, "{einstieg}");
        assert_eq!(funktion.matches("tts.").count(), 2);
        for weg in [
            "speak_to_file(",
            "synthesize_wavs(",
            "synthesize(",
            "speak(",
        ] {
            assert_eq!(code.matches(weg).count(), usize::from(aufruf.contains(weg)));
        }
        let definition = code.split_once(&format!("asyncfn{huelle}<")).unwrap().1;
        assert!(definition
            .split_once('}')
            .unwrap()
            .0
            .contains("Nachweis::auftrag().mit_freitext().mit(lauf).await"));
    }
}

#[tokio::test]
async fn echte_tts_einstiege_senden_nur_freien_text() {
    use super::versandschutz::Nachweis;
    use crate::agent_bridge::tools::{app_host::AppHost, Host};
    use crate::managers::tts::{
        attrappe::{Stimme, TestStimme, Zugang},
        providers::{
            test_http::{speech_reply, FakeServer},
            OpenAiSpeechConfig, OpenAiSpeechProvider,
        },
    };
    use crate::managers::workflows::{app_actions::AppServices, app_services::AppServicesImpl};
    use crate::sprachdienst::{app::AppSprache, engine::Sprache};
    use std::sync::atomic::AtomicBool;

    let e = env().await;
    let p = e
        .projekte
        .anlegen("P", Klasse::Personal, false)
        .await
        .unwrap()
        .id;
    seite(&e, "page_test", "Geschützt");
    let server = FakeServer::start(|req| speech_reply(req, std::time::Duration::ZERO)).await;
    let stimme = Arc::new(TestStimme {
        provider: OpenAiSpeechProvider::new(OpenAiSpeechConfig {
            base_url: format!("{}/v1", server.root),
            model: "test-modell".into(),
            ..Default::default()
        }),
        dienst: e.projekte.clone(),
        ordner: e._dir.path().to_owned(),
    });
    let aufrufen = |text: &'static str, nachweis: Option<Nachweis>| {
        let stimme = stimme.clone();
        let lauf = move || {
            let sprache = AppSprache {
                app: Zugang::Test(stimme.clone()),
            };
            let host = AppHost {
                app: Zugang::Test(stimme.clone()),
            };
            let workflow = AppServicesImpl {
                app: Zugang::Test(stimme.clone()),
            };
            let abbruch = Arc::new(AtomicBool::new(false));
            [
                sprache.sprechen(text, None, &abbruch).is_ok(),
                host.render_audio("page_test", text, "agent").is_ok(),
                workflow
                    .render_speech(text, &stimme.ordner.join("workflow.wav"), &|| false)
                    .is_ok(),
            ]
        };
        tokio::task::spawn_blocking(move || match nachweis {
            Some(nachweis) => nachweis.mit_synchron(lauf),
            None => lauf(),
        })
    };
    assert_eq!(aufrufen("Frei", None).await.unwrap(), [true; 3]);
    assert_eq!(server.count("/v1/audio/speech"), 3);
    e.projekte.seite_zuordnen(&p, "page_test").await.unwrap();
    assert_eq!(aufrufen("Geschützt", None).await.unwrap(), [false; 3]);
    assert_eq!(server.requests().len(), 3);
    for req in server.requests() {
        assert_eq!(req.json()["input"], "Frei");
    }

    // Ein gültiger freier Nachweis des Aufrufers gilt nicht für den fremden Text der drei Einstiege.
    seite(&e, "page_frei", "Beleg");
    let (frei, _) = super::zustand::Seitenbindung::test_mit_id("page_frei", Klasse::Internal);
    let gegenprobe = stimme.clone();
    let nachweis = frei.nachweis();
    tokio::task::spawn_blocking(move || {
        nachweis.mit_synchron(|| {
            tauri::async_runtime::block_on(Stimme::Test(gegenprobe).synthesize_wavs(
                "Frei",
                None,
                &Arc::new(AtomicBool::new(false)),
            ))
        })
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(server.requests().len(), 4);
    assert_eq!(
        aufrufen("Geschützt", Some(frei.nachweis())).await.unwrap(),
        [false; 3]
    );
    assert_eq!(server.requests().len(), 4);
}

/// Wechselt der Inhalt zwischen zwei Lesevorgängen hin und zurück, darf die freie
/// Zuordnung nie unter der Prüfsumme der geschützten stehen.
#[tokio::test]
async fn buchindex_wertet_genau_die_geprueften_bytes_aus() {
    use super::versandschutz::buchindex_lesen;
    use crate::library_layout::VOR_DEM_LESEN;

    let (e, meta, schutz) = freie_seite_neben_personal_buch().await;
    drop(schutz);
    let data = e.ordner.parent().unwrap().to_owned();
    let geschuetzt = std::fs::read_to_string(&meta).unwrap();
    let frei = geschuetzt.replace("page_test", "page_frei");
    let (ziel, mut lesung) = (meta.clone(), 0);
    VOR_DEM_LESEN.with(|haken| {
        *haken.borrow_mut() = Some(Box::new(move |pfad: &std::path::Path| {
            if pfad == ziel {
                lesung += 1;
                std::fs::write(&ziel, if lesung == 2 { &frei } else { &geschuetzt }).unwrap();
            }
        }));
    });
    let mut index = None;
    for _ in 0..3 {
        index = buchindex_lesen(data.clone(), 1, index);
        if let Some(index) = &index {
            assert!(index.buecher["book_test"].contains("page_test"));
        }
    }
    VOR_DEM_LESEN.with(|haken| haken.borrow_mut().take());
    assert!(index.is_some());
}

/// Erst die Auskunft bei der Übergabe zeigt, dass ein Modell am lokalen Server
/// extern rechnet. „Nur lokal“ gilt dann auch hier, das lokale Modell bleibt frei.
#[tokio::test]
async fn nur_lokal_sperrt_extern_rechnendes_modell_am_lokalen_server() {
    use super::versandschutz::{testprofil, Nachweis, TESTBESTAND};
    use crate::managers::tts::providers::test_http::{FakeServer, Reply};

    let e = super::tests_p4c::env().await;
    let data = e.ordner.parent().unwrap().to_owned();
    let server = FakeServer::start(|req| {
        if req.path != "/api/show" {
            Reply::text(404, "")
        } else if String::from_utf8_lossy(&req.body).contains("extern") {
            Reply::json(200, serde_json::json!({"remote_host":"https://ollama.com"}))
        } else {
            Reply::json(200, serde_json::json!({"details":{}}))
        }
    })
    .await;
    let basis = format!("http://127.0.0.1:{}/v1", server.port);
    let pfad = data.join("profil.json");
    let profil = |wert: &str| {
        let roh = serde_json::json!({"settings":{"compliance_profile":wert}});
        std::fs::write(&pfad, roh.to_string()).unwrap();
    };
    profil("eu");
    testprofil(&pfad);
    TESTBESTAND
        .scope((e.dienst.clone(), data.clone()), async {
            for (wert, extern_frei) in [("eu", true), ("local_only", false)] {
                profil(wert);
                for modell in ["extern", "m:cloud"] {
                    let ergebnis = Nachweis::ohne().ollama(&basis, modell, true).await;
                    assert_eq!(ergebnis.is_ok(), extern_frei, "{wert} {modell}");
                }
                let lokal = Nachweis::ohne().ollama(&basis, "m", true).await.unwrap();
                assert!(lokal.netzschutz.is_none(), "{wert}");
            }
        })
        .await;
}

/// Eine beschädigte Seitenkennung darf nicht dazu führen, dass die Seite als frei gilt.
#[tokio::test]
async fn buchindex_sperrt_bei_beschaedigter_seitenkennung() {
    use super::versandschutz::buchindex_lesen;

    let (e, meta, schutz) = freie_seite_neben_personal_buch().await;
    drop(schutz);
    let data = e.ordner.parent().unwrap().to_owned();
    let index_pfad = crate::library_layout::index_pfad(&data);
    std::fs::create_dir_all(index_pfad.parent().unwrap()).unwrap();
    let index = |id: &str| {
        let seite = serde_json::json!({"id":id,"title":"S","created_ms":0,"updated_ms":0,"buch":"book_test"});
        std::fs::write(
            &index_pfad,
            serde_json::json!({"pages":[seite]}).to_string(),
        )
        .unwrap();
    };
    let buch = std::fs::read_to_string(&meta).unwrap();
    std::fs::write(&meta, buch.replace("\"page_test\"", "")).unwrap();

    index("page_test");
    let gut = buchindex_lesen(data.clone(), 1, None).unwrap();
    assert!(gut.buecher["book_test"].contains("page_test"));
    index("page_test ");
    assert!(buchindex_lesen(data.clone(), 1, Some(gut.clone())).is_none());
    assert!(buchindex_lesen(data.clone(), 1, None).is_none());

    index("page_test");
    std::fs::write(&meta, buch.replace("\"page_test\"", "\"page_test \"")).unwrap();
    assert!(buchindex_lesen(data, 1, Some(gut)).is_none());
}

pub(crate) async fn freie_seite_neben_personal_buch() -> (
    super::tests_p4c::Env,
    PathBuf,
    super::versandschutz::Versandschutz,
) {
    use super::tests_p4c as f;
    use super::versandschutz::TESTBESTAND;

    let e = f::env().await;
    let p = f::projekt(&e, Klasse::Personal).await;
    let data = e.ordner.parent().unwrap().to_owned();
    f::seite(&e, "page_frei", "Beleg");
    f::buch(&e, "book_test", None, "Beleg");
    let buch = data.join("books/book_test");
    std::fs::create_dir_all(&buch).unwrap();
    let meta = buch.join("buch.json");
    std::fs::write(
        &meta,
        r#"{"id":"book_test","title":"B","created_ms":0,"page_ids":["page_test"],"characters":[]}"#,
    )
    .unwrap();
    e.dienst.buch_zuordnen(&p, "book_test").await.unwrap();
    let (seite, _) = super::zustand::Seitenbindung::test_mit_id("page_frei", Klasse::Internal);
    let schutz = TESTBESTAND
        .scope((e.dienst.clone(), data), seite.nachweis().pruefen())
        .await
        .unwrap();
    assert!(e.dienst.verz_index.lock().await.is_some());
    (e, meta, schutz)
}

pub(crate) fn seite_extern_ersetzen(meta: &std::path::Path) {
    let alt = std::fs::metadata(meta).unwrap();
    let zeit = alt.modified().unwrap();
    let text = std::fs::read_to_string(meta).unwrap();
    let neu = text.replace("page_test", "page_frei");
    assert_ne!(text, neu);
    assert_eq!(text.len(), neu.len());
    std::fs::write(meta, neu).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(meta)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_modified(zeit))
        .unwrap();
    let aktuell = std::fs::metadata(meta).unwrap();
    assert_eq!(aktuell.len(), alt.len());
    assert_eq!(aktuell.modified().unwrap(), zeit);
}

#[tokio::test]
async fn buchindex_erkennt_ersatz_bei_gleicher_groesse_und_zeit() {
    use super::versandschutz::testfassung;
    let (e, meta, schutz) = freie_seite_neben_personal_buch().await;
    let data = e.ordner.parent().unwrap();
    // Der gehaltene Leser verhindert auch Schreibzugriffe anderer Tests.
    let vorher = testfassung();
    seite_extern_ersetzen(&meta);
    assert_eq!(
        e.dienst.seitenklasse_gesperrt(data, "page_frei").await,
        Klasse::Personal
    );
    assert_eq!(testfassung(), vorher);
    drop(schutz);
}

/// Bestand wie beim gemeldeten Fehler: ein Projekt PERSONAL mit einer Besprechung, daneben der
/// Gesprächsspeicher der App.
async fn personal_bestand_mit_gespraechen() -> (
    Env,
    Arc<crate::conversations::store::ConversationStore>,
    PathBuf,
) {
    let (e, gespraeche, _, data) = personal_projekt_mit_gespraechen(
        crate::conversations::store::ConversationStore::open_in_memory().unwrap(),
    )
    .await;
    (e, gespraeche, data)
}

/// Ein Projekt der Klasse PERSONAL mit einer einzigen Seite; daneben die Gespräche.
async fn personal_projekt_mit_gespraechen(
    gespraeche: crate::conversations::store::ConversationStore,
) -> (
    Env,
    Arc<crate::conversations::store::ConversationStore>,
    String,
    PathBuf,
) {
    let mut e = env().await;
    let gespraeche = Arc::new(gespraeche);
    Arc::get_mut(&mut e.projekte).unwrap().gespraeche = Some(gespraeche.clone());
    let p = e
        .projekte
        .anlegen("P", Klasse::Personal, false)
        .await
        .unwrap()
        .id;
    seite(&e, "page_test", "Beleg");
    e.projekte.seite_zuordnen(&p, "page_test").await.unwrap();
    let data = e._dir.path().to_owned();
    assert!(e.projekte.geschuetzter_bestand(&data).await);
    (e, gespraeche, p, data)
}

#[tokio::test]
async fn veraltete_loeschung_aendert_keine_datei_und_keine_gespraechssperre() {
    use crate::conversations::store::{ConversationStore, Versandstand};

    fn bytes(wurzel: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut dateien = BTreeMap::new();
        for eintrag in std::fs::read_dir(wurzel).unwrap() {
            let pfad = eintrag.unwrap().path();
            if pfad.is_dir() {
                dateien.extend(bytes(&pfad));
            } else {
                dateien.insert(pfad.clone(), std::fs::read(pfad).unwrap());
            }
        }
        dateien
    }

    let ordner = tempfile::tempdir().unwrap();
    let pfad = ordner.path().join("gespraeche.db");
    let (mut e, store, p, data) =
        personal_projekt_mit_gespraechen(ConversationStore::open(&pfad).unwrap()).await;
    let dir = data.join("ablage");
    let d = Arc::get_mut(&mut e.projekte).unwrap();
    d.dokumentenablage_fuer_test(dir.clone());
    d.projektordner_angleichen().await.unwrap();
    let id = d
        .ablage_sicht()
        .await
        .unwrap()
        .ordner
        .into_iter()
        .find(|o| o.projekt.is_some())
        .unwrap()
        .id;
    let crate::ablage::speicher::OrdnerVorschau::Bereit { stand, .. } =
        d.projekt_ordner_vorschau(&p).await
    else {
        panic!("Vorschau fehlt")
    };
    crate::ablage::speicher::Ablage::neu(&dir)
        .ordner_anlegen(Some(&id), "Teil")
        .unwrap();

    let gespraech = crate::conversations::frei_anlegen(store.clone(), None)
        .await
        .unwrap()
        .id;
    store.vermerk_fuer_test(&gespraech, None);
    assert!(matches!(
        store.versandbereich(&gespraech).unwrap().unwrap().1,
        Versandstand::Fehlt
    ));
    let vorher = (bytes(&data), bytes(ordner.path()));
    let fehler = d
        .loeschen_mit_ordner(&p, Some("papierkorb"), Some(&stand))
        .await
        .unwrap_err();
    assert_eq!(fehler.code, "ablage.projektordner_geaendert");
    assert!((bytes(&data), bytes(ordner.path())) == vorher);
    assert!(matches!(
        store.versandbereich(&gespraech).unwrap().unwrap().1,
        Versandstand::Fehlt
    ));
    assert!(d.projekt(&p).await.is_ok());
}

/// Vermerk und Bestand entscheiden zusammen. Fällt der letzte geschützte Inhalt weg, bleiben die nicht
/// freien Gespräche gesperrt, auch nach einem Neustart und ohne ihren Vermerk.
#[tokio::test]
async fn vermerkmatrix_letzter_bestand_entfernt_herabgestuft_neustart_vermerkverlust() {
    use super::versandschutz::{Nachweis, TESTBESTAND};
    use crate::conversations::store::ConversationStore;
    use crate::conversations::{frei_anlegen, loeschen};
    use crate::llm_versand::{fehler::grund, VersandFehler};

    // Frei, App-Bezug, ohne Vermerk, beschädigt.
    async fn vier(s: &Arc<ConversationStore>) -> [String; 4] {
        let mut ids: [String; 4] = Default::default();
        for id in &mut ids {
            *id = frei_anlegen(s.clone(), None).await.unwrap().id;
        }
        s.app_bezug_setzen(&ids[1]).unwrap();
        s.vermerk_fuer_test(&ids[2], None);
        s.vermerk_fuer_test(&ids[3], Some("{"));
        ids
    }
    async fn gruende(d: &Arc<ProjektDienst>, data: &Path, ids: &[String]) -> Vec<&'static str> {
        let mut aus = Vec::new();
        for id in ids {
            let fehler = TESTBESTAND
                .scope(
                    (d.clone(), data.to_owned()),
                    Nachweis::gespraech_fuer_test(id).pruefen(),
                )
                .await
                .err();
            aus.push(match fehler {
                None => "frei",
                Some(f) if f == VersandFehler::gesperrt(grund::APP_BEZUG) => "app",
                Some(f) if f == VersandFehler::gesperrt(grund::ALTBESTAND) => "alt",
                Some(_) => "anders",
            });
        }
        aus
    }
    const GESPERRT: [&str; 4] = ["frei", "app", "alt", "alt"];

    // Ohne geschützten Bestand sperrt nur ein beschädigter Vermerk.
    {
        let mut e = env().await;
        let s = Arc::new(ConversationStore::open_in_memory().unwrap());
        Arc::get_mut(&mut e.projekte).unwrap().gespraeche = Some(s.clone());
        let ids = vier(&s).await;
        let data = e._dir.path().to_owned();
        let soll = ["frei", "frei", "frei", "alt"];
        assert_eq!(gruende(&e.projekte, &data, &ids).await, soll);
        // Auch ein leeres Projekt der Klasse PERSONAL ist noch kein Bestand.
        e.projekte
            .anlegen("Leer", Klasse::Personal, false)
            .await
            .unwrap();
        assert_eq!(gruende(&e.projekte, &data, &ids).await, soll);
    }

    for weg in ["seite", "projekt", "herabgestuft", "gespraech"] {
        let ordner = tempfile::tempdir().unwrap();
        let pfad = ordner.path().join("gespraeche.db");
        let (mut e, s, p, data) =
            personal_projekt_mit_gespraechen(ConversationStore::open(&pfad).unwrap()).await;
        let ids = vier(&s).await;
        let d = e.projekte.clone();
        // Bei zwei Wegen hängt der Schutz nicht an der Seite.
        let mut geschuetzt = String::new();
        if weg == "gespraech" || weg == "herabgestuft" {
            let (projekt, klasse) = if weg == "gespraech" {
                let frei = d.anlegen("Frei", Klasse::Internal, false).await.unwrap().id;
                (frei, "PERSONAL")
            } else {
                (p.clone(), "INTERNAL")
            };
            geschuetzt = s
                .create_in_project_class(None, &projekt, klasse, false)
                .unwrap()
                .id;
            d.seite_entfernen(&p, "page_test").await.unwrap();
            assert!(d.geschuetzter_bestand(&data).await, "{weg}");
        }
        match weg {
            "seite" => {
                // Lässt sich die Sperre nicht sichern, bleibt der Bestand.
                let liste = ordner.path().join("gespraeche.versandsperren.json");
                std::fs::write(&liste, "{").unwrap();
                assert!(d.seite_entfernen(&p, "page_test").await.is_err());
                assert!(d.geschuetzter_bestand(&data).await);
                assert_eq!(gruende(&d, &data, &ids).await, GESPERRT);
                std::fs::remove_file(&liste).unwrap();
                d.seite_entfernen(&p, "page_test").await.unwrap();
            }
            "projekt" => {
                d.loeschen(&p).await.unwrap();
            }
            "herabgestuft" => {
                // Eine andere App senkt die Klasse in der gemeinsamen Datenbank. Davor lief eine Prüfung.
                assert_eq!(gruende(&d, &data, &ids).await, GESPERRT);
                let alt = d.projekt(&p).await.unwrap();
                d.verzeichnis()
                    .projekt_aendern(
                        &lokaler_principal(),
                        &p,
                        alt.revision,
                        wai_projekte::Aenderung {
                            data_class: Some(Klasse::Internal),
                            ..Default::default()
                        },
                    )
                    .await
                    .unwrap();
                drop(super::versandschutz::bibliothek_schreiben().await);
            }
            _ => {
                loeschen(s.clone(), geschuetzt).await.unwrap();
            }
        }
        assert!(!d.geschuetzter_bestand(&data).await, "{weg}");
        assert_eq!(gruende(&d, &data, &ids).await, GESPERRT, "{weg}");

        // Neustart und verlorener Vermerk: Der Grund wird ungenauer, die Sperre bleibt. Ein neues
        // Gespräch ist frei.
        drop((d, s));
        let s = Arc::new(ConversationStore::open(&pfad).unwrap());
        Arc::get_mut(&mut e.projekte).unwrap().gespraeche = Some(s.clone());
        assert_eq!(gruende(&e.projekte, &data, &ids).await, GESPERRT, "{weg}");
        for id in &ids[1..] {
            s.vermerk_fuer_test(id, None);
        }
        assert_eq!(
            gruende(&e.projekte, &data, &ids).await,
            ["frei", "alt", "alt", "alt"],
            "{weg}"
        );
        let neu = frei_anlegen(s.clone(), None).await.unwrap().id;
        assert_eq!(gruende(&e.projekte, &data, &[neu]).await, ["frei"]);
    }
}

/// Eine andere App senkt die Klasse in der gemeinsamen Datenbank, ohne dass hier davor etwas verschickt,
/// geprüft oder am Projekt geändert wurde. Danach startet die App neu.
#[tokio::test]
async fn herabstufung_von_aussen_ohne_vorherigen_versand() {
    use super::versandschutz::{Nachweis, TESTBESTAND};
    use crate::conversations::{anhaengen, frei_anlegen, store::ConversationStore};
    use crate::voice_call::freigabe::{app_bezug_merken, tests as chat};

    for liste_verloren in [false, true] {
        let ordner = tempfile::tempdir().unwrap();
        let pfad = ordner.path().join("gespraeche.db");
        let (e, s, p, data) =
            personal_projekt_mit_gespraechen(ConversationStore::open(&pfad).unwrap()).await;
        let mut ids = Vec::new();
        for _ in 0..4 {
            ids.push(frei_anlegen(s.clone(), None).await.unwrap().id);
        }
        let [frei, werkzeug, anhang, alt] = ids.as_slice() else {
            unreachable!()
        };
        s.vermerk_fuer_test(alt, None);
        // Beim Öffnen der Projekte.
        e.projekte.sperren_beim_start().await;
        // Danach, sobald ein Gespräch App-Inhalte bekommt.
        TESTBESTAND
            .scope((e.projekte.clone(), data.clone()), async {
                app_bezug_merken(&s, werkzeug).await.unwrap();
                let mut eintrag = chat::eintrag("user", "Siehe Datei");
                eintrag.attachments = vec![chat::anhang()];
                anhaengen(s.clone(), anhang.clone(), eintrag).await.unwrap();
            })
            .await;

        let stand = e.projekte.projekt(&p).await.unwrap().revision;
        let andere_app = wai_projekte::Projektverzeichnis::oeffnen(e.ablage.join("projekte.db"))
            .await
            .unwrap();
        let aenderung = wai_projekte::Aenderung {
            data_class: Some(Klasse::Internal),
            ..Default::default()
        };
        andere_app
            .projekt_aendern(&lokaler_principal(), &p, stand, aenderung)
            .await
            .unwrap();
        if liste_verloren {
            std::fs::remove_file(ordner.path().join("gespraeche.versandsperren.json")).unwrap();
        }

        drop(s);
        let Env {
            _dir,
            _mdir,
            seiten,
            ..
        } = e;
        let seiten = seiten.lock().unwrap().clone();
        let (mdir, besprechungen) = tmp_store();
        let mut neu = env_mit_store(_dir, mdir, besprechungen).await;
        *neu.seiten.lock().unwrap() = seiten;
        let s = Arc::new(ConversationStore::open(&pfad).unwrap());
        Arc::get_mut(&mut neu.projekte).unwrap().gespraeche = Some(s);
        assert!(!neu.projekte.geschuetzter_bestand(&data).await);
        for id in &ids {
            let frei_gegeben = TESTBESTAND
                .scope(
                    (neu.projekte.clone(), data.clone()),
                    Nachweis::gespraech_fuer_test(id).pruefen(),
                )
                .await
                .is_ok();
            assert_eq!(frei_gegeben, id == frei, "{id} {liste_verloren}");
        }
    }
}

/// Ein gelöschtes Projekt lässt seine Gespräche zurück (lva#1439). Sie sperren nur sich selbst: Gespräche
/// aus früheren Versionen und neue funktionieren neben einem anderen Projekt, ohne ein einziges Projekt,
/// nach jedem Neustart und nach dem Löschen des verwaisten Gesprächs. Gegenprobe mit wirklich geschütztem
/// Bestand, als verwaistes Gespräch und im anderen Projekt.
#[tokio::test]
async fn verwaistes_projektgespraech_sperrt_nur_sich_selbst() {
    use super::versandschutz::{Nachweis, TESTBESTAND};
    use crate::conversations::{frei_anlegen, loeschen, store::ConversationStore};

    let intern = ("INTERNAL", Klasse::Internal);
    let personal = ("PERSONAL", Klasse::Personal);
    for (a, b) in [(intern, intern), (personal, intern), (intern, personal)] {
        let geschuetzt = a == personal || b == personal;
        let ordner = tempfile::tempdir().unwrap();
        let pfad = ordner.path().join("gespraeche.db");
        let liste = ordner.path().join("gespraeche.versandsperren.json");
        let mut e = env().await;
        let data = e._dir.path().to_owned();
        let mut s = Arc::new(ConversationStore::open(&pfad).unwrap());
        // Wie nach dem Update: ohne Vermerk und ohne Sperrliste.
        let alt = s.create(None).unwrap().id;
        s.vermerk_fuer_test(&alt, None);
        let (mut projekte, mut waisen) = (Vec::new(), Vec::new());
        for (text, klasse) in [a, b] {
            let p = e.projekte.anlegen("P", klasse, false).await.unwrap().id;
            let g = s.create_in_project_class(None, &p, text, false).unwrap();
            projekte.push(p);
            waisen.push(g.id);
        }
        Arc::get_mut(&mut e.projekte).unwrap().gespraeche = Some(s.clone());

        // Erst jedes Projekt, zuletzt die verwaisten Gespräche.
        let schritte = projekte.into_iter().map(Some).chain([None]);
        for (schritt, projekt) in schritte.enumerate() {
            match projekt {
                Some(p) => drop(e.projekte.loeschen(&p).await.unwrap()),
                None => {
                    let scope = (e.projekte.clone(), data.clone());
                    for id in std::mem::take(&mut waisen) {
                        let s = s.clone();
                        let weg = TESTBESTAND.scope(scope.clone(), loeschen(s, id));
                        assert!(weg.await.unwrap());
                    }
                }
            }
            // Vor und nach einem Neustart.
            for _ in 0..2 {
                let d = e.projekte.clone();
                TESTBESTAND
                    .scope((d.clone(), data.clone()), async {
                        let fall = format!("{a:?} {b:?} Schritt {schritt}");
                        let frei = |id: &str| Nachweis::gespraech_fuer_test(id).pruefen();
                        let bestand = geschuetzt && schritt < 2;
                        assert_eq!(d.geschuetzter_bestand(&data).await, bestand, "{fall}");
                        assert_eq!(frei(&alt).await.is_ok(), !geschuetzt, "{fall}");
                        let neu = frei_anlegen(s.clone(), None).await.unwrap().id;
                        assert!(frei(&neu).await.is_ok(), "{fall}");
                        assert_eq!(Nachweis::ohne().pruefen().await.is_ok(), !bestand);
                        for id in waisen.iter().take(schritt + 1) {
                            assert!(frei(id).await.is_err(), "{fall}");
                        }
                        assert_eq!(liste.exists(), geschuetzt, "{fall}");
                    })
                    .await;
                drop(d);
                s = Arc::new(ConversationStore::open(&pfad).unwrap());
                Arc::get_mut(&mut e.projekte).unwrap().gespraeche = Some(s.clone());
                drop(super::versandschutz::bibliothek_schreiben().await);
                e.projekte.sperren_beim_start().await;
            }
        }
    }
}

/// Die Gesprächsdatenbank ging nicht auf: Keine Änderung, die den Schutz mindern kann, denn die Sperren
/// lassen sich nicht sichern.
#[tokio::test]
async fn ohne_gespraechsspeicher_bleibt_geschuetzter_bestand() {
    let (mut e, _s, p, data) = personal_projekt_mit_gespraechen(
        crate::conversations::store::ConversationStore::open_in_memory().unwrap(),
    )
    .await;
    let d = Arc::get_mut(&mut e.projekte).unwrap();
    d.gespraeche = None;
    d.gespraeche_fehlen = true;
    let d = &e.projekte;
    assert!(d.seite_entfernen(&p, "page_test").await.is_err());
    assert!(d.loeschen(&p).await.is_err());
    assert!(d.projekt(&p).await.is_ok());
    // Mit dem Speicher (hier: die Kennzeichnung fällt weg) geht es wieder, und der Bestand war noch da.
    Arc::get_mut(&mut e.projekte).unwrap().gespraeche_fehlen = false;
    assert!(e.projekte.geschuetzter_bestand(&data).await);
    e.projekte.seite_entfernen(&p, "page_test").await.unwrap();

    // Ohne geschützten Bestand ist nichts zu sichern.
    let mut leer = env().await;
    Arc::get_mut(&mut leer.projekte).unwrap().gespraeche_fehlen = true;
    leer.projekte
        .anlegen("P", Klasse::Internal, false)
        .await
        .unwrap();
}

/// Umgebung des gemeldeten Fehlers für die Tests des Versands.
pub(crate) async fn chatumgebung() -> (
    (tempfile::TempDir, tempfile::TempDir),
    Arc<ProjektDienst>,
    Arc<crate::conversations::store::ConversationStore>,
    PathBuf,
) {
    let store = crate::conversations::store::ConversationStore::open_in_memory().unwrap();
    chatumgebung_mit(store).await
}

pub(crate) async fn chatumgebung_mit(
    store: crate::conversations::store::ConversationStore,
) -> (
    (tempfile::TempDir, tempfile::TempDir),
    Arc<ProjektDienst>,
    Arc<crate::conversations::store::ConversationStore>,
    PathBuf,
) {
    let (e, gespraeche, _, data) = personal_projekt_mit_gespraechen(store).await;
    ((e._dir, e._mdir), e.projekte, gespraeche, data)
}

/// Dieselbe Umgebung ohne ein einziges Projekt.
pub(crate) async fn leere_chatumgebung() -> (
    (tempfile::TempDir, tempfile::TempDir),
    Arc<ProjektDienst>,
    Arc<crate::conversations::store::ConversationStore>,
    PathBuf,
) {
    let mut e = env().await;
    let store = Arc::new(crate::conversations::store::ConversationStore::open_in_memory().unwrap());
    Arc::get_mut(&mut e.projekte)
        .unwrap()
        .gespraeche_fuer_test(store.clone());
    let data = e._dir.path().to_owned();
    ((e._dir, e._mdir), e.projekte, store, data)
}

/// Kalter und warmer Bestand: Ein neues Gespräch ohne Projekt ist sofort bekannt und frei.
#[tokio::test]
async fn neues_gespraech_ohne_projekt_ist_bei_kaltem_und_warmem_bestand_frei() {
    use super::versandschutz::{testfassung, Nachweis, TESTBESTAND};
    use crate::conversations::frei_anlegen;
    let (e, gespraeche, data) = personal_bestand_mit_gespraechen().await;
    let erstes = frei_anlegen(gespraeche.clone(), None).await.unwrap().id;
    TESTBESTAND
        .scope((e.projekte.clone(), data), async {
            // Erste Prüfung liest den Bestand, danach ist er geteilt.
            assert!(Nachweis::gespraech_fuer_test(&erstes)
                .pruefen()
                .await
                .is_ok());
            let vorher = testfassung();
            let zweites = frei_anlegen(gespraeche.clone(), None).await.unwrap().id;
            assert!(testfassung() > vorher);
            assert!(Nachweis::gespraech_fuer_test(&zweites)
                .pruefen()
                .await
                .is_ok());
            let geschuetzt = gespraeche
                .create_in_project_class(None, "projekt_x", "PERSONAL", false)
                .unwrap()
                .id;
            for id in [geschuetzt.as_str(), "gibt_es_nicht"] {
                assert!(Nachweis::gespraech_fuer_test(id).pruefen().await.is_err());
            }
        })
        .await;
}

#[tokio::test]
async fn unbelegter_text_neben_geschuetztem_bestand_nennt_den_grund() {
    use super::versandschutz::{Nachweis, TESTBESTAND};
    use crate::llm_versand::{fehler::grund, VersandFehler};
    let (e, _gespraeche, data) = personal_bestand_mit_gespraechen().await;
    let fehler = TESTBESTAND
        .scope((e.projekte.clone(), data), Nachweis::ohne().pruefen())
        .await
        .err();
    assert_eq!(fehler, Some(VersandFehler::gesperrt(grund::UNBESTIMMT)));
}
