[CmdletBinding()]
param(
    [string]$Installer = 'dist\SIGM-Desktop-0.6.0-setup-x64.exe',
    [string]$CleanRoot = 'E:\Temp\opencode\sigm-installer-test',
    [ValidateSet('Full', 'InstallOnly')]
    [string]$Mode = 'Full',
    # Solo para verificar que un fallo de la GUI bloquea la prueba (gate). Nunca usar en la ejecucion normal.
    [switch]$SimulateGuiFailure
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not [System.IO.Path]::IsPathRooted($Installer)) {
    $Installer = Join-Path $root $Installer
}
$expectedExe = Join-Path $root 'target\release\sigm-desktop.exe'
$version = '0.6.0'

Add-Type -AssemblyName System.Drawing
if (-not ('SigmTestNative' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public static class SigmTestNative {
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left; public int Top; public int Right; public int Bottom; }

    public delegate bool EnumProc(IntPtr hWnd, IntPtr lParam);

    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr lParam);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr hWnd, System.Text.StringBuilder sb, int max);

    public static int[] GetWindowRectArray(IntPtr hWnd) {
        RECT r;
        GetWindowRect(hWnd, out r);
        return new int[] { r.Left, r.Top, r.Right, r.Bottom };
    }

    public static IntPtr FindMainWindow(int targetPid) {
        IntPtr best = IntPtr.Zero;
        long bestArea = 0;
        EnumWindows(delegate (IntPtr hWnd, IntPtr lParam) {
            uint pid;
            GetWindowThreadProcessId(hWnd, out pid);
            if (pid != (uint)targetPid || !IsWindowVisible(hWnd)) { return true; }
            System.Text.StringBuilder sb = new System.Text.StringBuilder(256);
            GetWindowText(hWnd, sb, sb.Capacity);
            if (sb.Length == 0) { return true; }
            RECT r;
            if (!GetWindowRect(hWnd, out r)) { return true; }
            long w = r.Right - r.Left;
            long h = r.Bottom - r.Top;
            if (w <= 0 || h <= 0) { return true; }
            long area = w * h;
            if (area > bestArea) { bestArea = area; best = hWnd; }
            return true;
        }, IntPtr.Zero);
        return best;
    }
}
'@
}

$installDir = Join-Path $CleanRoot 'install'
$dataDir = Join-Path $CleanRoot 'data'
$resultPath = Join-Path $CleanRoot 'resultado.txt'
$script:summaryLines = New-Object System.Collections.Generic.List[string]
$oldData = $env:SIGM_DATA_DIR
$oldProject = $env:SIGM_OPEN_PROJECT
$script:guiProc = $null
$script:guiHwnd = [IntPtr]::Zero
$exitCode = 0
$runGui = $Mode -eq 'Full'

function Assert-True {
    param([bool]$Condition, [string]$Message)
    if (-not $Condition) { throw "ASSERT: $Message" }
}

function Write-Resultado {
    param([string]$Status)
    $lines = New-Object System.Collections.Generic.List[string]
    $lines.Add("fecha=" + (Get-Date -Format 'yyyy-MM-dd HH:mm:ss zzz'))
    $lines.Add("equipo=$env:COMPUTERNAME")
    $lines.Add("resultado=$Status")
    $entorno = if ($env:GITHUB_ACTIONS -eq 'true') { "GitHub Actions windows-latest (VM Windows x64 limpia)" } elseif (-not $runGui) { "perfil limpio local (solo instalacion/desinstalacion, sin GUI)" } else { "perfil limpio local (no VM / no Windows Sandbox)" }
    $lines.Add("entorno=$entorno")
    $lines.Add("installer=$Installer")
    $lines.Add("clean_root=$CleanRoot")
    $lines.Add("install_dir=$installDir")
    foreach ($line in $script:summaryLines) { $lines.Add($line) }
    New-Item -ItemType Directory -Force -Path $CleanRoot | Out-Null
    [System.IO.File]::WriteAllLines($resultPath, $lines.ToArray(), (New-Object System.Text.UTF8Encoding($false)))
}

function Save-WindowCapture {
    param([IntPtr]$Handle, [string]$Path)
    [void][SigmTestNative]::ShowWindow($Handle, 9)
    [void][SigmTestNative]::SetForegroundWindow($Handle)
    Start-Sleep -Milliseconds 700
    $rect = [SigmTestNative]::GetWindowRectArray($Handle)
    $w = $rect[2] - $rect[0]
    $h = $rect[3] - $rect[1]
    Assert-True ($w -ge 400 -and $h -ge 300) "rect ventana invalido: ${w}x${h}"
    $bmp = New-Object System.Drawing.Bitmap($w, $h)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    try {
        $g.CopyFromScreen($rect[0], $rect[1], 0, 0, (New-Object System.Drawing.Size($w, $h)))
        $bmp.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $g.Dispose()
        $bmp.Dispose()
    }
    return (Get-Item -LiteralPath $Path).Length
}

try {
    Assert-True (-not ($SimulateGuiFailure -and -not $runGui)) "SimulateGuiFailure solo aplica a -Mode Full"
    Assert-True (Test-Path -LiteralPath $Installer) "no existe instalador: $Installer"
    Assert-True (Test-Path -LiteralPath $expectedExe) "no existe exe release: $expectedExe"

    if (Test-Path -LiteralPath $CleanRoot) {
        Remove-Item -LiteralPath $CleanRoot -Recurse -Force
    }
    New-Item -ItemType Directory -Force -Path $installDir, $dataDir | Out-Null

    $installerHash = (Get-FileHash -Algorithm SHA256 -Path $Installer).Hash.ToLowerInvariant()
    $expectedHash = (Get-FileHash -Algorithm SHA256 -Path $expectedExe).Hash.ToLowerInvariant()
    $script:summaryLines.Add("installer_sha256=$installerHash")
    $script:summaryLines.Add("expected_exe_sha256=$expectedHash")

    # 3. Instalacion silenciosa
    $logPath = Join-Path $CleanRoot 'install.log'
    $installArgs = @(
        '/VERYSILENT',
        '/SUPPRESSMSGBOXES',
        '/NORESTART',
        "/DIR=`"$installDir`"",
        "/LOG=`"$logPath`""
    )
    $p = Start-Process -FilePath $Installer -ArgumentList $installArgs -Wait -PassThru
    Assert-True ($p.ExitCode -eq 0) "instalacion silenciosa devolvio $($p.ExitCode)"

    # 4. Archivos instalados y hash
    $installedExe = Join-Path $installDir 'sigm-desktop.exe'
    Assert-True (Test-Path -LiteralPath $installedExe) "falta $installedExe"
    Assert-True (Test-Path -LiteralPath (Join-Path $installDir 'README.md')) "falta README.md instalado"
    Assert-True (Test-Path -LiteralPath (Join-Path $installDir 'LICENSE')) "falta LICENSE instalado"
    $installedHash = (Get-FileHash -Algorithm SHA256 -Path $installedExe).Hash.ToLowerInvariant()
    $script:summaryLines.Add("installed_exe_sha256=$installedHash")
    Assert-True ($installedHash -eq $expectedHash) "hash del exe instalado no coincide con target release"

    # 5. Smoke CLI --self-check
    $env:SIGM_DATA_DIR = $dataDir
    Remove-Item Env:SIGM_OPEN_PROJECT -ErrorAction SilentlyContinue
    $p = Start-Process -FilePath $installedExe -ArgumentList '--self-check' -Wait -PassThru
    Assert-True ($p.ExitCode -eq 0) "self-check devolvio $($p.ExitCode)"
    $reportPath = Join-Path $dataDir 'self-check.txt'
    Assert-True (Test-Path -LiteralPath $reportPath) "no se creo $reportPath"
    $report = Get-Content -Raw -Path $reportPath
    foreach ($needle in @('status=ok', "version=$version", 'schema=2', 'legal_notice=ok')) {
        Assert-True ($report.Contains($needle)) "self-check.txt no contiene '$needle'"
    }
    $script:summaryLines.Add("self_check=$($report.Trim() -replace '`r?`n', ' | ')")

    # 6. Smoke GUI (obligatorio en Mode Full; nunca se omite tras un fallo)
    $smokePath = ''; $smokeSize = 0
    if ($runGui) {
    $env:SIGM_DATA_DIR = $dataDir
    $script:guiProc = Start-Process -FilePath $installedExe -PassThru
    $deadline = (Get-Date).AddSeconds(15)
    $hwnd = [IntPtr]::Zero
    while ((Get-Date) -lt $deadline) {
        $script:guiProc.Refresh()
        if ($script:guiProc.HasExited) {
            throw "la GUI termino antes de mostrar ventana (exit=$($script:guiProc.ExitCode))"
        }
        $candidate = [SigmTestNative]::FindMainWindow($script:guiProc.Id)
        if ($candidate -ne [IntPtr]::Zero) {
            $candidateRect = [SigmTestNative]::GetWindowRectArray($candidate)
            $cw = $candidateRect[2] - $candidateRect[0]
            $ch = $candidateRect[3] - $candidateRect[1]
            if ($cw -ge 400 -and $ch -ge 300) {
                $hwnd = $candidate
                break
            }
        }
        Start-Sleep -Milliseconds 200
    }
    Assert-True ($hwnd -ne [IntPtr]::Zero) "ventana principal no aparecio en 15 s"
    $script:guiHwnd = $hwnd
    Start-Sleep -Seconds 3
    $script:guiProc.Refresh()
    Assert-True (-not $script:guiProc.HasExited) "proceso GUI no sigue vivo"

    $smokePath = Join-Path $CleanRoot 'smoke.png'
    $smokeSize = Save-WindowCapture -Handle $hwnd -Path $smokePath
    Assert-True ($smokeSize -gt 5000) "smoke.png vacio o demasiado pequeno ($smokeSize bytes)"
    $captureRect = [SigmTestNative]::GetWindowRectArray($hwnd)
    $captureW = $captureRect[2] - $captureRect[0]
    $captureH = $captureRect[3] - $captureRect[1]
    $script:summaryLines.Add("smoke_png=$smokePath bytes=$smokeSize size=${captureW}x${captureH}")
    if ($SimulateGuiFailure) {
        throw 'fallo GUI simulado para verificar el gate'
    }

    [void]$script:guiProc.CloseMainWindow()
    if (-not $script:guiProc.WaitForExit(5000)) {
        if (-not $script:guiProc.HasExited) {
            Stop-Process -Id $script:guiProc.Id -Force -ErrorAction SilentlyContinue
        }
    }
    $script:guiProc = $null
    $script:guiHwnd = [IntPtr]::Zero
    } else {
        $script:summaryLines.Add("gui_smoke=omitido (Mode InstallOnly)")
    }

    # 7. Desinstalacion silenciosa
    $unins = Join-Path $installDir 'unins000.exe'
    Assert-True (Test-Path -LiteralPath $unins) "falta unins000.exe"
    $u = Start-Process -FilePath $unins -ArgumentList @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART') -Wait -PassThru
    Assert-True ($u.ExitCode -eq 0) "desinstalacion devolvio $($u.ExitCode)"
    $deadline = (Get-Date).AddSeconds(10)
    while ((Get-Date) -lt $deadline -and (Test-Path -LiteralPath $installedExe)) {
        Start-Sleep -Milliseconds 250
    }
    Start-Sleep -Seconds 1
    Assert-True (-not (Test-Path -LiteralPath $installedExe)) "el exe sigue presente tras desinstalar: $installedExe"
    $shortcut = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\SIGM Desktop.lnk'
    $shortcutAlt = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\SIGM Desktop\SIGM Desktop.lnk'
    Assert-True ((-not (Test-Path -LiteralPath $shortcut)) -and (-not (Test-Path -LiteralPath $shortcutAlt))) "acceso directo residual: $shortcut"
    $script:summaryLines.Add("uninstall=ok")
    $script:summaryLines.Add("shortcut_removed=$shortcut")

    Write-Resultado -Status 'PASS'
    Write-Host ("Instalador: {0}" -f $Installer)
    Write-Host ("SHA-256 instalador: {0}" -f $installerHash)
    Write-Host ("SHA-256 exe instalado: {0}" -f $installedHash)
    if ($runGui) { Write-Host ("Smoke PNG: {0} ({1} bytes)" -f $smokePath, $smokeSize) }
    Write-Host ("Resultado: {0}" -f $resultPath)
    Write-Host 'PASS'
} catch {
    $message = $_.Exception.Message
    Write-Host "FAIL: $message"
    $script:summaryLines.Add("error=$message")
    if ($script:guiHwnd -ne [IntPtr]::Zero -and $script:guiProc -and -not $script:guiProc.HasExited) {
        try {
            $failurePath = Join-Path $CleanRoot 'smoke-failure.png'
            $failureSize = Save-WindowCapture -Handle $script:guiHwnd -Path $failurePath
            $script:summaryLines.Add("failure_png=$failurePath bytes=$failureSize")
        } catch {
            $script:summaryLines.Add("failure_png=no disponible ($($_.Exception.Message))")
        }
    }
    try { Write-Resultado -Status 'FAIL' } catch { Write-Host "No se pudo escribir resultado: $($_.Exception.Message)" }
    $exitCode = 1
} finally {
    if ($script:guiProc -and -not $script:guiProc.HasExited) {
        try { Stop-Process -Id $script:guiProc.Id -Force -ErrorAction SilentlyContinue } catch { }
    }
    if ($SimulateGuiFailure -and (Test-Path -LiteralPath $installDir)) {
        $uninsSim = Join-Path $installDir 'unins000.exe'
        if (Test-Path -LiteralPath $uninsSim) {
            try {
                Start-Process -FilePath $uninsSim -ArgumentList @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART') -Wait | Out-Null
            } catch { }
        }
    }
    if ($null -ne $oldData) { $env:SIGM_DATA_DIR = $oldData } else { Remove-Item Env:SIGM_DATA_DIR -ErrorAction SilentlyContinue }
    if ($null -ne $oldProject) { $env:SIGM_OPEN_PROJECT = $oldProject } else { Remove-Item Env:SIGM_OPEN_PROJECT -ErrorAction SilentlyContinue }
}
exit $exitCode
