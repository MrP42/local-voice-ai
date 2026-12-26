//! Belege für Seitentext (lva#1242, Codex zum Entwurf Runde 4).
//!
//! Ob ein Text zu einer Vorlesen-Seite gehört, entscheidet Rust, nicht der Aufrufer. Lädt die
//! Oberfläche eine Seite, stellt Rust einen undurchsichtigen, sitzungsgebundenen Beleg aus
//! ([`ausstellen`]). Er hält den Textstand der Seite, den Rust selbst gelesen hat. Beim Versand nennt
//! die Oberfläche den Beleg, und Rust prüft die Ableitung ([`pruefen`]): Der gesendete Text muss ein
//! **zusammenhängender** Ausschnitt eines Textfelds aus einem belegten Stand dieser Seite sein, bis
//! auf die zulässigen Formatoperationen der Oberfläche (Markdown-Zeichen, Satzzeichen,
//! Leerraum, Groß- und Kleinschreibung, Seitenmarken `{{S. n}}`, Tag-Schreibweise `[…]`).
//! Ein Ausschnitt eines Stands enthält nichts, was nicht schon in diesem Stand steht. Ein Stück aus
//! einer anderen Seite oder aus mehreren Seiten besteht die Prüfung deshalb nicht.
//!
//! Was Rust selbst aus belegtem Text erzeugt (Übersetzung, Aufbereitung, Zusammenfassung, gelesene
//! KI-Dokumente der Seite), trägt die Herkunft des Auftrags ([`ableiten`]). Fehlt ein Beleg, ist er
//! unbekannt oder abgelaufen, oder besteht der Text die Prüfung nicht, gilt der Text als unbelegt. Er geht
//! dann nur an Ziele auf diesem Rechner. Ein Fehlschlag sperrt also, statt freizugeben.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

use once_cell::sync::Lazy;

/// Höchstzahl gleichzeitig gültiger Belege (die ältesten verfallen zuerst).
const MAX_BELEGE: usize = 256;
/// Belegte Stände, die je Seite aufbewahrt werden (Laden, mehrere Speicherstände dazwischen).
const STAENDE_JE_SEITE: usize = 4;
/// Obergrenze für abgeleitete Texte je Seite (in Kernzeichen); ältere fallen zuerst heraus.
const MAX_ABGELEITET: usize = 8_000_000;

#[derive(Default)]
struct Seite {
    /// Je belegtem Stand die Kerne seiner Textfelder.
    staende: VecDeque<Vec<String>>,
    /// Kerne der abgeleiteten Texte, je Auftrag ein Eintrag (Schlüssel = Auftrag).
    abgeleitet: VecDeque<(String, String)>,
    zeichen: usize,
}

#[derive(Default)]
struct Buch {
    belege: HashMap<String, String>,
    reihenfolge: VecDeque<String>,
    seiten: HashMap<String, Seite>,
}

static BUCH: Lazy<Mutex<Buch>> = Lazy::new(|| Mutex::new(Buch::default()));

fn buch() -> std::sync::MutexGuard<'static, Buch> {
    BUCH.lock().unwrap_or_else(|e| e.into_inner())
}

/// Der vergleichbare Kern eines Textes: nur Buchstaben und Ziffern, klein, ohne Seitenmarken
/// `{{S. n}}` und ohne Tags `[…]`. Die Oberfläche schreibt Tags in eine andere Form um, als sie in
/// der Seite stehen (`canonicalizeTags`), deshalb zählt ihr Inhalt nicht. Sprechermarken `<…>`
/// bleiben: Sie stehen gleich in der Seite und im gesendeten Text.
pub fn kern(text: &str) -> String {
    let mut aus = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if let Some(n) = marke_laenge(rest) {
            rest = &rest[n..];
            continue;
        }
        if c.is_alphanumeric() {
            aus.extend(c.to_lowercase());
        }
        rest = &rest[c.len_utf8()..];
    }
    aus
}

/// Länge einer Seitenmarke `{{S. 12}}` oder eines Tags `[lacht]` am Anfang von `s`.
fn marke_laenge(s: &str) -> Option<usize> {
    if let Some(r) = s.strip_prefix("{{S.") {
        let r = r.strip_prefix(' ').unwrap_or(r);
        let ziffern = r.bytes().take_while(u8::is_ascii_digit).count();
        if (1..=5).contains(&ziffern) && r[ziffern..].starts_with("}}") {
            return Some(s.len() - r.len() + ziffern + 2);
        }
        return None;
    }
    let r = s.strip_prefix('[')?;
    let ende = r.find(']')?;
    let innen = &r[..ende];
    (!innen.is_empty() && innen.chars().count() <= 60 && !innen.contains('\n'))
        .then_some(1 + ende + 1)
}

/// Stellt für den gelesenen Stand einer Seite einen Beleg aus. `felder` sind alle Textfelder,
/// die Rust für diese Seite gelesen hat.
pub fn ausstellen(seite: &str, felder: impl IntoIterator<Item = String>) -> String {
    let kerne: Vec<String> = felder
        .into_iter()
        .map(|f| kern(&f))
        .filter(|k| !k.is_empty())
        .collect();
    let beleg = format!("{:032x}", rand::random::<u128>());
    let mut b = buch();
    let eintrag = b.seiten.entry(seite.to_string()).or_default();
    eintrag.staende.push_back(kerne);
    while eintrag.staende.len() > STAENDE_JE_SEITE {
        eintrag.staende.pop_front();
    }
    b.belege.insert(beleg.clone(), seite.to_string());
    b.reihenfolge.push_back(beleg.clone());
    while b.reihenfolge.len() > MAX_BELEGE {
        if let Some(alt) = b.reihenfolge.pop_front() {
            b.belege.remove(&alt);
        }
    }
    beleg
}

/// Die Seite, zu der `text` unter diesem Beleg gehört; `None`, wenn der Beleg unbekannt ist oder
/// der Text kein zusammenhängender Ausschnitt eines belegten Stands dieser Seite ist.
pub fn pruefen(beleg: &str, text: &str) -> Option<String> {
    let b = buch();
    let seite = b.belege.get(beleg)?;
    let k = kern(text);
    let stand = b.seiten.get(seite)?;
    let belegt = stand
        .staende
        .iter()
        .flatten()
        .chain(stand.abgeleitet.iter().map(|(_, k)| k))
        .any(|feld| feld.contains(k.as_str()));
    belegt.then(|| seite.clone())
}

/// Merkt einen Text, den Rust aus belegtem Text dieser Seite erzeugt hat. `auftrag` fasst die
/// Teile eines laufenden Auftrags (etwa einer Übersetzung im Strom) zu einem Text zusammen:
/// Ein zweiter Aufruf mit demselben Schlüssel hängt an.
pub fn ableiten(seite: &str, auftrag: &str, text: &str) {
    let k = kern(text);
    if k.is_empty() {
        return;
    }
    let mut b = buch();
    let eintrag = b.seiten.entry(seite.to_string()).or_default();
    eintrag.zeichen += k.len();
    match eintrag
        .abgeleitet
        .iter_mut()
        .find(|(a, _)| !auftrag.is_empty() && a == auftrag)
    {
        Some((_, vorhanden)) => vorhanden.push_str(&k),
        None => eintrag.abgeleitet.push_back((auftrag.to_string(), k)),
    }
    while eintrag.zeichen > MAX_ABGELEITET && eintrag.abgeleitet.len() > 1 {
        if let Some((_, alt)) = eintrag.abgeleitet.pop_front() {
            eintrag.zeichen -= alt.len();
        }
    }
}

/// Alle Textwerte eines Seitenzustands (`state.json`), rekursiv.
pub fn textfelder(wert: &serde_json::Value, aus: &mut Vec<String>) {
    match wert {
        serde_json::Value::String(s) => aus.push(s.clone()),
        serde_json::Value::Array(a) => a.iter().for_each(|w| textfelder(w, aus)),
        serde_json::Value::Object(o) => o.values().for_each(|w| textfelder(w, aus)),
        _ => {}
    }
}

#[cfg(test)]
pub fn vergessen() {
    *buch() = Buch::default();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kern_laesst_nur_formatierung_weg() {
        assert_eq!(
            kern("## Kapitel 1\n\n**Anna** sagt: „Ja.“"),
            "kapitel1annasagtja"
        );
        assert_eq!(kern("Wort {{S. 12}} weiter"), "wortweiter");
        assert_eq!(kern("<Mara> [lacht] Hallo"), "maraHallo".to_lowercase());
        assert_eq!(kern("[] [x"), "x", "kein Tag ohne Inhalt und ohne Ende");
    }

    #[test]
    fn nur_ein_zusammenhaengender_ausschnitt_der_eigenen_seite_ist_belegt() {
        let a = ausstellen(
            "pa",
            ["Der Hund bellt laut. Die Katze schläft.".to_string()],
        );
        let b = ausstellen("pb", ["Ganz anderer Text mit Katze.".to_string()]);
        assert_eq!(
            pruefen(&a, "# Der **Hund** bellt laut.").as_deref(),
            Some("pa")
        );
        assert_eq!(pruefen(&a, "die katze SCHLÄFT").as_deref(), Some("pa"));
        assert_eq!(
            pruefen(&a, "Der Hund schläft."),
            None,
            "Stücke, nicht zusammenhängend"
        );
        assert_eq!(
            pruefen(&b, "Der Hund bellt laut."),
            None,
            "Text einer anderen Seite"
        );
        assert_eq!(
            pruefen(&a, "Katze. Ganz anderer"),
            None,
            "gemischte Quellen"
        );
        assert_eq!(pruefen("unbekannt", "Der Hund"), None);
    }

    #[test]
    fn abgeleitete_texte_tragen_die_herkunft_und_haengen_im_auftrag_an() {
        let a = ausstellen("pc", ["Guten Morgen".to_string()]);
        assert_eq!(pruefen(&a, "Good morning, dear"), None);
        ableiten("pc", "job1", "Good morning,");
        ableiten("pc", "job1", " dear");
        assert_eq!(pruefen(&a, "Good morning, dear").as_deref(), Some("pc"));
        let fremd = ausstellen("pd", ["x".to_string()]);
        assert_eq!(
            pruefen(&fremd, "Good morning"),
            None,
            "nur für die eigene Seite"
        );
    }

    #[test]
    fn alte_staende_derselben_seite_bleiben_eine_weile_belegt() {
        let erst = ausstellen("pe", ["Alter Stand".to_string()]);
        let neu = ausstellen("pe", ["Neuer Stand".to_string()]);
        assert_eq!(pruefen(&neu, "Alter Stand").as_deref(), Some("pe"));
        assert_eq!(pruefen(&erst, "Neuer Stand").as_deref(), Some("pe"));
        for i in 0..STAENDE_JE_SEITE {
            ausstellen("pe", [format!("Stand {i}")]);
        }
        assert_eq!(pruefen(&neu, "Alter Stand"), None, "verdrängt");
    }

    #[test]
    fn textfelder_sammelt_jeden_text_des_zustands() {
        let mut f = Vec::new();
        textfelder(
            &serde_json::json!({"text": "a", "summary": "b", "n": 3, "x": {"y": ["c"]}}),
            &mut f,
        );
        f.sort();
        assert_eq!(f, ["a", "b", "c"]);
    }
}
