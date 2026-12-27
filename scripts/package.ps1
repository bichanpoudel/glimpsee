# Builds the release and writes dist/glimpsee-<version>-windows-x64.zip and its .sha256.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$target = 'x86_64-pc-windows-msvc'
$root = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $root 'dist'
$stage = Join-Path $dist 'stage'
$pdfium = Join-Path $root 'pdfium'

# Collects the licence files shipped with every crate linked into the exe.
function Write-CrateLicenses([string]$OutFile) {
    $crates = & cargo tree --locked --target $target --edges normal --prefix none --format '{p}|{l}|{r}'
    if ($LASTEXITCODE -ne 0) { throw 'cargo tree failed' }
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
    $text = New-Object Text.StringBuilder
    foreach ($line in ($crates -replace ' \(\*\)$', '' | Sort-Object -Unique)) {
        if ($line -notmatch '^(\S+) v(\S+?)( \([^)]*\))*\|([^|]*)\|(.*)$') { continue }
        $name = $Matches[1]; $crateVersion = $Matches[2]; $license = $Matches[4]; $repository = $Matches[5]
        if ($name -eq 'glimpsee') { continue }
        [void]$text.AppendLine(('=' * 78)).AppendLine("$name $crateVersion - $license").AppendLine($repository).AppendLine()
        $dir = Get-Item -Path (Join-Path $cargoHome "registry\src\*\$name-$crateVersion") | Select-Object -First 1
        if (-not $dir) { throw "Source of $name $crateVersion not found" }
        $files = @(Get-ChildItem -LiteralPath $dir.FullName -File -Recurse | Where-Object {
                $_.Name -match '^(LICEN[SC]E|COPYING|NOTICE|UNLICENSE)' -or ($_.Extension -eq '.txt' -and $_.Directory.Name -eq 'fonts')
            })
        if ($files.Count -eq 0) { [void]$text.AppendLine('(The crate ships no licence file; see THIRD_PARTY.md.)').AppendLine() }
        foreach ($file in $files) {
            [void]$text.AppendLine("--- $($file.Name)").AppendLine([IO.File]::ReadAllText($file.FullName)).AppendLine()
        }
    }
    if ($text.Length -eq 0) { throw 'No crates were listed' }
    [IO.File]::WriteAllText($OutFile, $text.ToString())
}

Push-Location $root
try {
    if (-not (Test-Path -LiteralPath (Join-Path $pdfium 'pdfium.dll'))) {
        & (Join-Path $PSScriptRoot 'fetch-pdfium.ps1')
    }

    $version = [regex]::Match([IO.File]::ReadAllText((Join-Path $root 'Cargo.toml')), '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value
    if (-not $version) { throw 'No version found in Cargo.toml' }

    # A static C runtime, so users do not need the Visual C++ redistributable.
    # Remapped paths keep the builder's user name out of the exe.
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
    $flags = "target.$target.rustflags=['-C','target-feature=+crt-static','--remap-path-prefix=$cargoHome=cargo','--remap-path-prefix=$root=glimpsee']"
    & cargo build --release --locked --target $target --config $flags
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }
    $metadata = & cargo metadata --locked --no-deps --format-version 1
    if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed' }
    $targetDir = ($metadata | ConvertFrom-Json).target_directory

    if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
    New-Item -ItemType Directory -Force $stage | Out-Null
    Copy-Item -LiteralPath (Join-Path $targetDir "$target\release\glimpsee.exe") -Destination $stage
    Copy-Item -LiteralPath (Join-Path $pdfium 'pdfium.dll'), (Join-Path $root 'LICENSE'), (Join-Path $root 'THIRD_PARTY.md') -Destination $stage
    Copy-Item -LiteralPath (Join-Path $pdfium 'licenses') -Destination (Join-Path $stage 'pdfium-licenses') -Recurse
    Write-CrateLicenses (Join-Path $stage 'RUST_LICENSES.txt')

    $name = "glimpsee-$version-windows-x64.zip"
    $zip = Join-Path $dist $name
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip -Force
    $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $zip).Hash.ToLowerInvariant()
    [IO.File]::WriteAllText("$zip.sha256", "$hash  $name`n")
    Remove-Item -LiteralPath $stage -Recurse -Force
    Write-Host "Created $zip"
} finally {
    Pop-Location
}
