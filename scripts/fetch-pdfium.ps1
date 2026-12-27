# Downloads the pinned PDFium build, checks its SHA-256 and unpacks it to pdfium/.
# To update: change both the URL and the hash.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$url = 'https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F8230/pdfium-win-x64.tgz'
$sha256 = '87e9e231c61305fb571cd18e2fa19f9d95a2f3604bd2214a82153da9bfaebdfa'

$root = Split-Path -Parent $PSScriptRoot
$dest = Join-Path $root 'pdfium'
$temp = Join-Path ([IO.Path]::GetTempPath()) ('glimpsee-pdfium-' + [guid]::NewGuid().ToString('N'))
$archive = Join-Path $temp 'pdfium.tgz'
$unpacked = Join-Path $temp 'unpacked'

[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
New-Item -ItemType Directory -Force $unpacked | Out-Null
try {
    $attempts = 4
    for ($i = 1; $i -le $attempts; $i++) {
        try {
            Invoke-WebRequest -Uri $url -OutFile $archive -UseBasicParsing -TimeoutSec 120
            break
        } catch {
            if ($i -eq $attempts) { throw }
            Write-Host "Download failed ($($_.Exception.Message)), retrying..."
            Start-Sleep -Seconds (2 * $i)
        }
    }

    $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $archive).Hash
    if ($actual -ne $sha256) { throw "PDFium hash mismatch: expected $sha256, got $actual" }

    # Windows' own tar; a GNU tar found on PATH would misread the C: in the path.
    & "$env:SystemRoot\System32\tar.exe" -xzf $archive -C $unpacked
    if ($LASTEXITCODE -ne 0) { throw "tar failed with exit code $LASTEXITCODE" }

    $licenses = Join-Path $dest 'licenses'
    if (Test-Path -LiteralPath $licenses) { Remove-Item -LiteralPath $licenses -Recurse -Force }
    New-Item -ItemType Directory -Force $licenses | Out-Null
    Copy-Item -LiteralPath (Join-Path $unpacked 'LICENSE') -Destination $licenses
    Copy-Item -Path (Join-Path $unpacked 'licenses\*') -Destination $licenses -Recurse -Force
    # The DLL goes last: its presence means the fetch finished.
    Copy-Item -LiteralPath (Join-Path $unpacked 'bin\pdfium.dll') -Destination $dest -Force
    Write-Host "PDFium is ready in $dest"
} finally {
    Remove-Item -LiteralPath $temp -Recurse -Force -ErrorAction SilentlyContinue
}
