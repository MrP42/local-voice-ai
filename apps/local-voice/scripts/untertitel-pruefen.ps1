param([string]$Filter = "")
$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path "$PSScriptRoot/..").Path.Replace('\', '/')
$src = "$repo/src-tauri/src"
$out = "$repo/src-tauri/target/untertitel-pruefstand"
New-Item -ItemType Directory -Force $out | Out-Null
# Nur vorhandene Artefakte; keine Installation, kein Cargo-Netzzugriff.
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "$repo/src-tauri/target" }
$bin = "$target/untertitel-pruefstand"
New-Item -ItemType Directory -Force $bin | Out-Null
$deps = "$repo/src-tauri/target/debug/deps"
$utf8 = New-Object System.Text.UTF8Encoding($false)
$media = [IO.File]::ReadAllText("$src/media_translation/mod.rs") -replace 'pub mod befehle;',''
$media = [regex]::Replace($media, 'pub mod (\w+);', { param($m) '#[path = "' + $src + '/media_translation/' + $m.Groups[1].Value + '.rs"] pub mod ' + $m.Groups[1].Value + ';' })
# Derselbe reine VAD-Trait, ohne Silero/ONNX. Kein Fake der Segmentiererlogik.
$vad = ([IO.File]::ReadAllText("$src/audio_toolkit/vad/mod.rs") -split 'mod silero;')[0]
# Native Fixture-Tests brauchen ONNX und den vollständigen Importer. Der reine
# Segmentierer samt Unit-Tests bleibt bytegleich; nur dieses letzte Testmodul entfällt.
$segmenter = [IO.File]::ReadAllText("$src/managers/meetings/segmenter.rs")
$segmenter = $segmenter.Substring(0, $segmenter.IndexOf('/// Tests mit dem echten Silero'))
[IO.File]::WriteAllText("$out/segmenter.rs", $segmenter.Replace("`r`n", "`n"), $utf8)
$code = @"
mod media { #[path = "$src/media/zeitachse.rs"] pub mod zeitachse; }
mod media_translation { $media }
mod reader_live { #[path = "$src/reader_live/epoche.rs"] pub mod epoche; }
mod audio_toolkit { pub mod vad { $vad } pub use vad::VoiceActivityDetector; }
mod managers { pub mod meetings {
#[path = "$src/managers/meetings/chunker.rs"] pub mod chunker;
#[path = "$out/segmenter.rs"] pub mod segmenter;
} }
#[path = "$src/live_uebersetzung/mod.rs"] mod live_uebersetzung;
#[path = "$src/untertitel/mod.rs"] mod untertitel;
"@
[IO.File]::WriteAllText("$out/pruefung.rs", $code.Replace("`r`n", "`n"), $utf8)
$rustArgs = @('--edition=2021', '--test', "$out/pruefung.rs", '-L', "dependency=$deps", '-o', "$bin/pruefung.exe")
foreach ($lib in @('serde', 'serde_json', 'sha2', 'specta', 'tempfile', 'anyhow')) {
    $rlib = Get-ChildItem "$deps/lib$lib-*.rlib" | Select-Object -First 1
    if (!$rlib) { throw "Vorhandenes Artefakt fehlt: $lib in $deps" }
    $rustArgs += @('--extern', "$lib=$($rlib.FullName)")
}
$rustc = (Get-Command rustc -ErrorAction SilentlyContinue).Source
if (!$rustc) { $rustc = "$env:USERPROFILE/.cargo/bin/rustc.exe" }
# Windows PowerShell behandelt umgeleitete native Warnungen als Fehlerobjekte.
# Maßgeblich ist hier der Exitcode, auch wenn der Aufrufer die Ausgabe sammelt.
$ErrorActionPreference = 'Continue'
& $rustc @rustArgs
$rustExit = $LASTEXITCODE
$ErrorActionPreference = 'Stop'
if ($rustExit -ne 0) { exit $rustExit }
# Auch temporäre Testdateien bleiben im Arbeitsbaum.
$env:TMP = $out
$env:TEMP = $out
$ErrorActionPreference = 'Continue'
if ($Filter) { & "$bin/pruefung.exe" $Filter } else { & "$bin/pruefung.exe" }
exit $LASTEXITCODE
