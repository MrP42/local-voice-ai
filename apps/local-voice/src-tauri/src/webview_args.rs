//! Browser-Argumente der WebView2-Fenster (Windows), lva#1314.
//!
//! ClearType rechnet mit dem Subpixelraster R-G-B. Auf OLED-Bildschirmen mit
//! anderem Raster werden daraus farbige, ausgefranste Buchstabenränder. Mit
//! `--disable-lcd-text` glättet Chromium die Schrift in Graustufen.
//!
//! Alle Fenster teilen sich einen WebView2-Datenordner und damit einen
//! Browserprozess. Weichen die Argumente eines Fensters ab, schlägt dessen
//! Erstellung fehl. Deshalb nutzt jedes Fenster genau diesen Wert.

/// `additional_browser_args` ersetzt die Vorgaben von wry (0.55), darum stehen
/// sie hier mit. Andere Plattformen ignorieren den Wert.
pub const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
     --autoplay-policy=no-user-gesture-required --disable-lcd-text";

#[cfg(test)]
mod tests {
    use super::BROWSER_ARGS;

    #[test]
    fn behaelt_die_vorgaben_von_wry_und_schaltet_cleartype_ab() {
        assert_eq!(
            BROWSER_ARGS.split(' ').collect::<Vec<_>>(),
            [
                "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection",
                "--autoplay-policy=no-user-gesture-required",
                "--disable-lcd-text",
            ]
        );
    }

    /// Ein Fenster ohne diese Argumente ließe sich neben den anderen nicht öffnen.
    #[test]
    fn jedes_fenster_nutzt_dieselben_argumente() {
        fn rust_dateien(ordner: &std::path::Path, liste: &mut Vec<std::path::PathBuf>) {
            for eintrag in std::fs::read_dir(ordner).unwrap() {
                let pfad = eintrag.unwrap().path();
                if pfad.is_dir() {
                    rust_dateien(&pfad, liste);
                } else if pfad.extension().is_some_and(|e| e == "rs") {
                    liste.push(pfad);
                }
            }
        }
        let quelle = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut dateien = Vec::new();
        rust_dateien(&quelle, &mut dateien);
        // Zusammengesetzt, damit diese Datei sich nicht selbst zählt.
        let fenster = concat!("WebviewWindowBuilder", "::new(");
        let argumente = concat!(
            ".additional_browser_args(crate::webview_args",
            "::BROWSER_ARGS)"
        );
        let mut gesamt = 0;
        for datei in dateien {
            let text = std::fs::read_to_string(&datei).unwrap();
            let anzahl = text.matches(fenster).count();
            assert_eq!(
                anzahl,
                text.matches(argumente).count(),
                "{}",
                datei.display()
            );
            gesamt += anzahl;
        }
        assert!(gesamt >= 3, "Fenster nicht gefunden: {gesamt}");
    }
}
