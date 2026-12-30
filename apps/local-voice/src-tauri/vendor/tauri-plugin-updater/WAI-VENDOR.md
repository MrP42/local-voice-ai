# tauri-plugin-updater 2.10.1 (vendored, eine Stelle geändert)

**Warum:** Unter Windows wertet das Plugin das Ergebnis von `ShellExecuteW` nicht aus und beendet die
App auch dann, wenn der Installer nicht startet, etwa weil eine Richtlinie ihn sperrt (lva#1383).

**Was:** Inhalt von `tauri-plugin-updater-2.10.1.crate` (crates.io, VCS-Stand siehe `.cargo_vcs_info.json`),
ohne die Quellen der JavaScript-Seite (`guest-js`, `package.json`, Rollup, Banner). Einzige Änderung in
`src/updater.rs`: Der Aufruf steht in `starte_installer` und liefert bei einem Wert bis 32 einen Fehler;
beendet wird nur nach einem gelungenen Start. Das prüft upstream in 2.13.1 auch. Zusätzlich läuft
`on_before_exit` hier erst nach dem gelungenen Start. Upstream ruft es vorher auf: Es blendet die Fenster
aus und leert Infobereich und Ressourcen, die App wäre nach einem Fehler also offen, aber unsichtbar.

**Eingebunden über** `[patch.crates-io]` in `../../Cargo.toml`.

**Entfernen, sobald** die App auf eine Fassung wechselt, die beides so macht: Ordner löschen, den Eintrag in
`[patch.crates-io]` entfernen und den Test in `src/update_install.rs` anpassen.

Lizenz: MIT OR Apache-2.0 (`LICENSE_MIT`, `LICENSE_APACHE-2.0`).
