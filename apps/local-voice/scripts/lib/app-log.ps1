# Protokolle der App in den Abnahmeskripten m3-verify.ps1 und m8-verify.ps1 finden
# und durchsuchen (lva#1352). ASCII only. Geprueft von test-m8-verify.ps1.
#
# Gelesen wird immer nur das Protokoll genau eines Programmlaufs, bestimmt ueber
# Prozess-ID und Startzeit, nie "alle *.log" im Profil des Nutzers: dort liegen auch
# alte Protokolle und fremde Dateien.

$script:AppIdentifier = 'de.wolffappliedai.localvoiceai'

# Datenordner der App: portabel `Data` neben der EXE (wie portable.rs), sonst $null.
function Get-PortableDataDir {
    param([Parameter(Mandatory)][string]$Exe)
    $dir = Split-Path -Parent $Exe
    $marker = Join-Path $dir 'portable'
    if (-not (Test-Path -LiteralPath $marker -PathType Leaf)) { return $null }
    $text = [string](Get-Content -LiteralPath $marker -Raw)
    if (-not $text.Trim().StartsWith('Handy Portable Mode')) { return $null }
    return (Join-Path $dir 'Data')
}

function Get-AppLogDir {
    param([Parameter(Mandatory)][string]$Exe)
    $data = Get-PortableDataDir -Exe $Exe
    if ($data) { return (Join-Path $data 'logs') }
    return (Join-Path (Join-Path $env:LOCALAPPDATA $script:AppIdentifier) 'logs')
}

# Die Protokolldatei dieses Laufs. Wirft, wenn es nicht genau eine gibt: Ohne sie waere
# "nichts gefunden" kein Beleg. Windows vergibt Prozess-IDs erneut, deshalb zaehlt
# zusaetzlich die Zeit im Dateinamen.
function Get-AppLogFile {
    param(
        [Parameter(Mandatory)][string]$LogDir,
        [Parameter(Mandatory)][int]$ProcessId,
        [Parameter(Mandatory)][datetime]$StartedAt
    )
    $since = $StartedAt.AddSeconds(-1).ToString('yyyyMMddHHmmss')
    $hits = @(Get-ChildItem -LiteralPath $LogDir -File -ErrorAction Stop | Where-Object {
            $_.Name -match "^local-voice-(\d{14})-$ProcessId(-\d+)?\.log$" -and $Matches[1] -ge $since
        })
    if ($hits.Count -ne 1) {
        throw "expected exactly one log file of process $ProcessId in $LogDir, found $($hits.Count)"
    }
    return $hits[0].FullName
}

# Welche der Woerter stehen in der Datei? Ein Lesefehler oder eine leere Datei wirft.
function Find-SpokenWords {
    param([Parameter(Mandatory)][string]$Path, [Parameter(Mandatory)][string[]]$Words)
    # ReadWrite: die App haelt ihr Protokoll offen.
    $stream = [System.IO.File]::Open($Path, 'Open', 'Read', 'ReadWrite')
    try {
        $reader = [System.IO.StreamReader]::new($stream, [System.Text.Encoding]::UTF8)
        $text = $reader.ReadToEnd()
    } finally { $stream.Dispose() }
    if ([string]::IsNullOrWhiteSpace($text)) { throw "log file is empty, nothing was checked: $Path" }
    $found = @(foreach ($w in $Words) {
            $n = [regex]::Matches($text, [regex]::Escape($w), 'IgnoreCase').Count
            if ($n -gt 0) { "$w x$n" }
        })
    return , $found
}

# Eigene portable Kopie der App in einem neuen, leeren Ordner. Vom Profil des Nutzers
# kommen nur die Modellwahl und, ueber eine Verknuepfung, die Modelldateien.
function New-IsolatedApp {
    param(
        [Parameter(Mandatory)][string]$Exe,
        [Parameter(Mandatory)][string]$Root,
        [Parameter(Mandatory)][string]$SourceDataDir
    )
    if (Test-Path -LiteralPath $Root) { throw "already exists: $Root" }
    $data = Join-Path $Root 'Data'
    New-Item -ItemType Directory -Path $data -ErrorAction Stop | Out-Null
    $from = Split-Path -Parent $Exe
    Copy-Item -LiteralPath $Exe -Destination $Root -ErrorAction Stop
    Get-ChildItem -LiteralPath $from -Filter '*.dll' -File | Copy-Item -Destination $Root -ErrorAction Stop
    $resources = Join-Path $from 'resources'
    if (Test-Path -LiteralPath $resources) {
        Copy-Item -LiteralPath $resources -Destination $Root -Recurse -ErrorAction Stop
    }
    Set-Content -LiteralPath (Join-Path $Root 'portable') -Value 'Handy Portable Mode' -NoNewline

    $own = @{ log_level = 'trace' }
    $store = Join-Path $SourceDataDir 'settings_store.json'
    $real = (Get-Content -LiteralPath $store -Raw -ErrorAction Stop | ConvertFrom-Json).settings
    foreach ($key in 'selected_model', 'meeting_model') {
        $p = $real.PSObject.Properties[$key]
        if ($p -and $p.Value) { $own[$key] = $p.Value }
    }
    @{ settings = $own } | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $data 'settings_store.json')
    $models = Join-Path $SourceDataDir 'models'
    if (Test-Path -LiteralPath $models) {
        $type = if ($IsWindows) { 'Junction' } else { 'SymbolicLink' }
        New-Item -ItemType $type -Path (Join-Path $data 'models') -Target $models -ErrorAction Stop | Out-Null
    }
    return (Join-Path $Root (Split-Path -Leaf $Exe))
}

# Raeumt nur die eigene Kopie weg. Die Verknuepfung zuerst und fuer sich: Die Modelle des
# Nutzers dahinter duerfen dabei nie geloescht werden.
function Remove-IsolatedApp {
    param([Parameter(Mandatory)][string]$Root)
    $link = Join-Path (Join-Path $Root 'Data') 'models'
    $item = Get-Item -LiteralPath $link -Force -ErrorAction SilentlyContinue
    if ($item) {
        if (-not $item.LinkType) { throw "not a link, leaving everything in place: $link" }
        $item.Delete()
    }
    Remove-Item -LiteralPath $Root -Recurse -Force
}
