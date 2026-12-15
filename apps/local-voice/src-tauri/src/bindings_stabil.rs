//! lva#1217: `src/bindings.ts` soll auf jedem Rechner byte-gleich entstehen.
//!
//! specta-typescript ordnet die Typen nicht überall gleich (am Windows-Tor wechselten
//! `PrepTarget` und `PrepTrigger` die Plätze) und schreibt Leerzeichen am Zeilenende
//! (`export type X = `), die Editoren und Formatierer still entfernen. Beides erzeugt
//! Abweichungen ohne inhaltliche Änderung. Diese Nachbearbeitung entfernt die
//! Leerzeichen am Zeilenende und sortiert die Typdeklarationen nach Namen (Bytefolge),
//! jeweils mit ihrem JSDoc-Block davor. Alles andere bleibt unverändert.

const TYPEN_ANFANG: &str = "/** user-defined types **/";
const TYPEN_ENDE: &str = "/** tauri-specta globals **/";
const DEKLARATION: &str = "export type ";

/// Name der Deklaration in `zeile` (`export type Name<T> = …` → `Name`).
fn typname(zeile: &str) -> &str {
    let rest = &zeile[DEKLARATION.len()..];
    let ende = rest
        .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
        .unwrap_or(rest.len());
    &rest[..ende]
}

/// Beginn des JSDoc-Blocks direkt vor der Deklaration in Zeile `i` (sonst `i`).
fn mit_doku(zeilen: &[&str], untergrenze: usize, i: usize) -> usize {
    if i == untergrenze || !zeilen[i - 1].ends_with("*/") {
        return i;
    }
    (untergrenze..i)
        .rev()
        .find(|&k| zeilen[k].starts_with("/**"))
        .unwrap_or(i)
}

/// Stabile Fassung der von tauri-specta erzeugten Bindings (siehe Moduldoku).
pub fn bindings_stabil(text: &str) -> String {
    let zeilen: Vec<&str> = text.split('\n').map(str::trim_end).collect();
    let anfang = zeilen.iter().position(|z| *z == TYPEN_ANFANG);
    let ende = zeilen.iter().position(|z| *z == TYPEN_ENDE);
    let (anfang, ende) = match (anfang, ende) {
        (Some(a), Some(e)) if a < e => (a + 1, e),
        _ => return zeilen.join("\n"),
    };
    let starts: Vec<usize> = (anfang..ende)
        .filter(|&i| zeilen[i].starts_with(DEKLARATION))
        .collect();
    if starts.is_empty() {
        return zeilen.join("\n");
    }
    // Leerzeilen am Ende des Abschnitts gehören keiner Deklaration.
    let mut schluss = ende;
    while schluss > anfang && zeilen[schluss - 1].is_empty() {
        schluss -= 1;
    }
    let bloecke_ab: Vec<usize> = starts
        .iter()
        .map(|&i| mit_doku(&zeilen, anfang, i))
        .collect();
    let mut bloecke: Vec<(&str, &[&str])> = bloecke_ab
        .iter()
        .zip(&starts)
        .enumerate()
        .map(|(n, (&von, &dekl))| {
            let bis = bloecke_ab.get(n + 1).copied().unwrap_or(schluss);
            (typname(zeilen[dekl]), &zeilen[von..bis])
        })
        .collect();
    bloecke.sort_by(|a, b| a.0.cmp(b.0));

    let mut aus: Vec<&str> = Vec::with_capacity(zeilen.len());
    aus.extend_from_slice(&zeilen[..bloecke_ab[0]]);
    for (_, block) in bloecke {
        aus.extend_from_slice(block);
    }
    aus.extend_from_slice(&zeilen[schluss..]);
    aus.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROH: &str = "// kopf \n/** user-defined commands **/\nexport const commands = { \n};\n\n/** user-defined types **/\n\n/**\n * Was die Oberfläche melden darf.\n */\nexport type PrepTrigger = \n/**\n * Anzeige.\n */\n\"view\" | \n\"click\"\n/**\n * Ziel.\n */\nexport type PrepTarget = { local: boolean }\nexport type Alpha<T> = T\n\n/** tauri-specta globals **/\nexport type Result<T, E> =\n  | { status: \"ok\" }\n";

    #[test]
    fn sortiert_typen_mit_ihrer_doku_und_entfernt_zeilenend_leerzeichen() {
        let aus = bindings_stabil(ROH);
        assert!(aus.lines().all(|z| z == z.trim_end()), "{aus}");
        let a = aus.find("export type Alpha").unwrap();
        let ziel = aus.find("export type PrepTarget").unwrap();
        let ausloeser = aus.find("export type PrepTrigger").unwrap();
        assert!(a < ziel && ziel < ausloeser, "{aus}");
        // Die Doku wandert mit ihrer Deklaration, auch die der Varianten.
        assert!(aus.contains(" * Ziel.\n */\nexport type PrepTarget"));
        assert!(aus.contains(
            " * Was die Oberfläche melden darf.\n */\nexport type PrepTrigger =\n/**\n * Anzeige.\n */\n\"view\" |\n\"click\"\n"
        ));
        // Kopf, Leerzeile vor `globals` und Schluss bleiben, `Result` wird nicht einsortiert.
        assert!(aus.starts_with("// kopf\n/** user-defined commands **/\n"));
        assert!(
            aus.contains("\"click\"\n\n/** tauri-specta globals **/\nexport type Result<T, E> =\n")
        );
        assert!(aus.ends_with("\n"));
    }

    #[test]
    fn ist_idempotent_und_unabhaengig_von_der_eingangsreihenfolge() {
        let einmal = bindings_stabil(ROH);
        assert_eq!(bindings_stabil(&einmal), einmal);
        let getauscht = ROH.replace("export type Alpha<T> = T\n", "").replace(
            "/** user-defined types **/\n\n",
            "/** user-defined types **/\n\nexport type Alpha<T> = T\n",
        );
        assert_eq!(bindings_stabil(&getauscht), einmal);
    }
}
