[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$version = '0.6.0'
$installerName = "SIGM-Desktop-$version-setup-x64.exe"
$installerPath = Join-Path $root "dist\$installerName"

Write-Host 'Compilando sigm-desktop en release...'
& cargo build --release -p sigm-app --locked
if ($LASTEXITCODE -ne 0) {
    Write-Error "cargo build fallo con codigo $LASTEXITCODE"
    exit 1
}

function Find-Iscc {
    $cmd = Get-Command iscc -ErrorAction SilentlyContinue
    if ($cmd) {
        if ($cmd.Source) { return $cmd.Source }
        if ($cmd.Path) { return $cmd.Path }
    }
    $candidates = New-Object System.Collections.Generic.List[string]
    $pf86 = [Environment]::GetEnvironmentVariable('ProgramFiles(x86)')
    if ($pf86) { $candidates.Add((Join-Path $pf86 'Inno Setup 6\ISCC.exe')) }
    if ($env:ProgramFiles) { $candidates.Add((Join-Path $env:ProgramFiles 'Inno Setup 6\ISCC.exe')) }
    if ($env:LOCALAPPDATA) { $candidates.Add((Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe')) }
    foreach ($candidate in $candidates) {
        if (Test-Path -LiteralPath $candidate) { return $candidate }
    }
    return $null
}

$iscc = Find-Iscc
if (-not $iscc) {
    Write-Host 'Inno Setup no encontrado. Intentando instalar con winget...'
    $winget = Get-Command winget -ErrorAction SilentlyContinue
    if ($winget) {
        & winget install --id JRSoftware.InnoSetup --silent --accept-package-agreements --accept-source-agreements
        $wingetCode = $LASTEXITCODE
        if ($wingetCode -ne 0) {
            Write-Host "winget termino con codigo $wingetCode"
        }
    } else {
        Write-Host 'winget no esta disponible en este equipo.'
    }
    $iscc = Find-Iscc
}
if (-not $iscc) {
    Write-Host 'No se pudo instalar Inno Setup automaticamente.'
    Write-Host 'Instalacion manual:'
    Write-Host '  1. winget install --id JRSoftware.InnoSetup --silent --accept-package-agreements --accept-source-agreements'
    Write-Host '  2. O descargar Inno Setup 6 desde https://jrsoftware.org/isdl.php'
    exit 1
}
Write-Host "ISCC: $iscc"

& $iscc 'installer\sigm-desktop.iss'
if ($LASTEXITCODE -ne 0) {
    Write-Error "ISCC fallo con codigo $LASTEXITCODE"
    exit 1
}

if (-not (Test-Path -LiteralPath $installerPath)) {
    Write-Error "No se genero el instalador esperado: $installerPath"
    exit 1
}

$hash = (Get-FileHash -Algorithm SHA256 -Path $installerPath).Hash.ToLowerInvariant()
$size = (Get-Item -LiteralPath $installerPath).Length
$sumsPath = Join-Path $root 'dist\SHA256SUMS.txt'
$line = "$hash  $installerName"
[System.IO.File]::WriteAllText($sumsPath, $line + "`n", (New-Object System.Text.UTF8Encoding($false)))

Write-Host ("Instalador: {0}" -f $installerPath)
Write-Host ("Tamano: {0} bytes" -f $size)
Write-Host ("SHA-256: {0}" -f $hash)
Write-Host ("Sumas: {0}" -f $sumsPath)
exit 0
