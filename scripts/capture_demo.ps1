[CmdletBinding()]
param(
    [string]$Exe = 'target\release\sigm-desktop.exe',
    [string]$DataDir = 'E:\Temp\opencode\sigm-demo',
    [string]$OutDir = 'docs\assets',
    [string]$Project = 'examples\proyecto-ejemplo.json',
    [switch]$Gif
)

# Captura la aplicacion real de SIGM Desktop (ventana cliente) y opcionalmente
# graba frames para el GIF de demostracion.
# Uso:
#   powershell -ExecutionPolicy Bypass -File scripts\capture_demo.ps1 -Gif
# Requiere sesion de escritorio interactiva desbloqueada (CopyFromScreen).

$ErrorActionPreference = 'Stop'

Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms

if (-not ('SigmNative' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public static class SigmNative {
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left; public int Top; public int Right; public int Bottom; }

    [StructLayout(LayoutKind.Sequential)]
    public struct POINT { public int X; public int Y; }

    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hWnd, out RECT lpRect);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr hWnd, ref POINT lpPoint);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int X, int Y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint dwFlags, uint dx, uint dy, uint dwData, UIntPtr dwExtraInfo);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);
    [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr hWnd, int X, int Y, int nWidth, int nHeight, bool bRepaint);
    [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr hWndInsertAfter, int X, int Y, int cx, int cy, uint uFlags);
    [DllImport("gdi32.dll")] public static extern bool DeleteObject(IntPtr hObject);

    public static int[] GetClientRectArray(IntPtr hWnd) {
        RECT r;
        GetClientRect(hWnd, out r);
        return new int[] { r.Left, r.Top, r.Right, r.Bottom };
    }

    public static int[] GetWindowRectArray(IntPtr hWnd) {
        RECT r;
        GetWindowRect(hWnd, out r);
        return new int[] { r.Left, r.Top, r.Right, r.Bottom };
    }

    public static int[] ClientToScreenArray(IntPtr hWnd, int x, int y) {
        POINT p;
        p.X = x;
        p.Y = y;
        ClientToScreen(hWnd, ref p);
        return new int[] { p.X, p.Y };
    }
}
'@ -Language CSharp
}

$root = Split-Path -Parent $PSScriptRoot

if (-not [System.IO.Path]::IsPathRooted($Exe)) { $Exe = Join-Path $root $Exe }
if (-not [System.IO.Path]::IsPathRooted($OutDir)) { $OutDir = Join-Path $root $OutDir }
if (-not [System.IO.Path]::IsPathRooted($Project)) { $Project = Join-Path $root $Project }

# Coordenadas relativas al area cliente de la ventana (1360x840).
# Si la distribucion real de la UI difiere, ajustar aqui tras una captura de
# diagnostico. Nunca recortar la barra de aviso legal.
$Layout = @{
    ToolMover   = @(246, 20)
    ToolArea    = @(378, 20)
    TabCapas    = @(36, 66)
    TabMisDatos = @(165, 66)
    LayerCheck  = @(20, 143)
    CheckDepartamento = @(20, 441)
    CheckMunicipio    = @(20, 483)
    ZoomIn      = @(1326, 669)
    ZoomOut     = @(1326, 696)
    DrawPoints  = @(@(440, 260), @(620, 260), @(620, 420), @(440, 420))
    DrawFinish  = @(530, 340)
    PolygonFicha = @(910, 412)
}

$GifDir = 'E:\Temp\opencode\sigm-gif-frames'
$script:FrameIndex = 0

function Wait-MainWindow {
    param([System.Diagnostics.Process]$Process, [int]$TimeoutSeconds = 30)
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        $Process.Refresh()
        if ($Process.HasExited) {
            throw "el proceso termino antes de abrir ventana (exit=$($Process.ExitCode))"
        }
        if ($Process.MainWindowHandle -ne [IntPtr]::Zero) {
            return $Process.MainWindowHandle
        }
        Start-Sleep -Milliseconds 200
    }
    throw "timeout esperando la ventana principal ($TimeoutSeconds s)"
}

function Resize-Client {
    param([IntPtr]$Hwnd, [int]$Width, [int]$Height)
    $wr = [SigmNative]::GetWindowRectArray($Hwnd)
    $cr = [SigmNative]::GetClientRectArray($Hwnd)
    $extraW = ($wr[2] - $wr[0]) - ($cr[2] - $cr[0])
    $extraH = ($wr[3] - $wr[1]) - ($cr[3] - $cr[1])
    [void][SigmNative]::MoveWindow($Hwnd, $wr[0], $wr[1], $Width + $extraW, $Height + $extraH, $true)
}

function Focus-Client {
    param([IntPtr]$Hwnd)
    [void][SigmNative]::ShowWindow($Hwnd, 9)
    [void][SigmNative]::SetWindowPos($Hwnd, [IntPtr](-1), 0, 0, 0, 0, 0x0001 -bor 0x0002)
    [void][SigmNative]::BringWindowToTop($Hwnd)
    [void][SigmNative]::SetForegroundWindow($Hwnd)
    Start-Sleep -Milliseconds 350
}

function Save-ClientPng {
    param([IntPtr]$Hwnd, [string]$Path)
    Focus-Client -Hwnd $Hwnd
    $r = [SigmNative]::GetClientRectArray($Hwnd)
    $w = $r[2] - $r[0]
    $h = $r[3] - $r[1]
    if ($w -le 0 -or $h -le 0) { throw "rect cliente invalido: ${w}x${h}" }
    $origin = [SigmNative]::ClientToScreenArray($Hwnd, 0, 0)
    $dir = Split-Path -Parent $Path
    if ($dir -and -not (Test-Path -LiteralPath $dir)) {
        New-Item -ItemType Directory -Force -Path $dir | Out-Null
    }
    $bmp = New-Object System.Drawing.Bitmap($w, $h)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    try {
        $g.CopyFromScreen($origin[0], $origin[1], 0, 0, (New-Object System.Drawing.Size($w, $h)))
        $bmp.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $g.Dispose()
        $bmp.Dispose()
    }
}

function Click-Client {
    param([IntPtr]$Hwnd, [int]$X, [int]$Y, [string]$Button = 'left')
    [void][SigmNative]::SetForegroundWindow($Hwnd)
    $pos = [SigmNative]::ClientToScreenArray($Hwnd, $X, $Y)
    [void][SigmNative]::SetCursorPos($pos[0], $pos[1])
    Start-Sleep -Milliseconds 120
    if ($Button -eq 'right') {
        $down = 0x0008
        $up = 0x0010
    } else {
        $down = 0x0002
        $up = 0x0004
    }
    [SigmNative]::mouse_event([uint32]$down, [uint32]0, [uint32]0, [uint32]0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 60
    [SigmNative]::mouse_event([uint32]$up, [uint32]0, [uint32]0, [uint32]0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 200
}

function Capture-GifFrame {
    param([IntPtr]$Hwnd, [string]$Dir)
    $script:FrameIndex++
    $path = Join-Path $Dir ('frame-{0:d3}.png' -f $script:FrameIndex)
    [void][SigmNative]::SetForegroundWindow($Hwnd)
    Start-Sleep -Milliseconds 120
    Save-ClientPng -Hwnd $Hwnd -Path $path
}

function Add-GifFrame {
    param([IntPtr]$Hwnd, [string]$Dir, [int]$DelayMs = 650)
    Start-Sleep -Milliseconds $DelayMs
    Capture-GifFrame -Hwnd $Hwnd -Dir $Dir
}

$oldData = $env:SIGM_DATA_DIR
$oldProject = $env:SIGM_OPEN_PROJECT
$proc = $null
$exitCode = 0

try {
    if (-not (Test-Path -LiteralPath $Exe)) { throw "no existe el ejecutable: $Exe" }
    if (-not (Test-Path -LiteralPath $Project)) { throw "no existe el proyecto: $Project" }
    if (-not (Test-Path -LiteralPath $DataDir)) {
        throw "no existe DataDir: $DataDir (ejecutar antes el seed demo, ver docs/CAPTURAS.md)"
    }
    New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

    $env:SIGM_DATA_DIR = $DataDir
    $env:SIGM_OPEN_PROJECT = (Resolve-Path -LiteralPath $Project).Path

    $proc = Start-Process -FilePath $Exe -WorkingDirectory $root -PassThru
    $hwnd = Wait-MainWindow -Process $proc -TimeoutSeconds 30
    [void][SigmNative]::ShowWindow($hwnd, 9)
    [void][SigmNative]::SetForegroundWindow($hwnd)
    Resize-Client -Hwnd $hwnd -Width 1360 -Height 840
    Start-Sleep -Seconds 3
    $proc.Refresh()
    if ($proc.MainWindowHandle -ne [IntPtr]::Zero) { $hwnd = $proc.MainWindowHandle }

    # 1) Mapa principal con proyecto de ejemplo cargado
    Save-ClientPng -Hwnd $hwnd -Path (Join-Path $OutDir '01-mapa-principal.png')
    Start-Sleep -Milliseconds 300

    # 2) Medicion de area: activar herramienta Area y dibujar poligono de 4 vertices
    $p = $Layout.ToolArea
    Click-Client -Hwnd $hwnd -X $p[0] -Y $p[1]
    Start-Sleep -Milliseconds 300
    foreach ($pt in $Layout.DrawPoints) {
        Click-Client -Hwnd $hwnd -X $pt[0] -Y $pt[1]
    }
    $finish = $Layout.DrawFinish
    Click-Client -Hwnd $hwnd -X $finish[0] -Y $finish[1] -Button 'right'
    Start-Sleep -Milliseconds 600
    $pTab = $Layout.TabMisDatos
    Click-Client -Hwnd $hwnd -X $pTab[0] -Y $pTab[1]
    Start-Sleep -Milliseconds 500
    Save-ClientPng -Hwnd $hwnd -Path (Join-Path $OutDir '02-medicion-area.png')
    Start-Sleep -Milliseconds 300
    $pTab = $Layout.TabCapas
    Click-Client -Hwnd $hwnd -X $pTab[0] -Y $pTab[1]
    Start-Sleep -Milliseconds 400

    # 3) Volver a Mover (Escape dos veces + boton Mover), abrir ficha del poligono
    [void][SigmNative]::SetForegroundWindow($hwnd)
    [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
    Start-Sleep -Milliseconds 250
    [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
    Start-Sleep -Milliseconds 250
    $p = $Layout.ToolMover
    Click-Client -Hwnd $hwnd -X $p[0] -Y $p[1]
    Start-Sleep -Milliseconds 250
    # Ocultar Departamento y Municipio para que el clic seleccione el poligono de titulo-vigente
    $p = $Layout.CheckDepartamento
    Click-Client -Hwnd $hwnd -X $p[0] -Y $p[1]
    Start-Sleep -Milliseconds 300
    $p = $Layout.CheckMunicipio
    Click-Client -Hwnd $hwnd -X $p[0] -Y $p[1]
    Start-Sleep -Milliseconds 400
    $p = $Layout.PolygonFicha
    Click-Client -Hwnd $hwnd -X $p[0] -Y $p[1]
    Start-Sleep -Milliseconds 700
    Save-ClientPng -Hwnd $hwnd -Path (Join-Path $OutDir '03-ficha-area.png')
    Start-Sleep -Milliseconds 300

    # 4) Frames GIF (opcional): alternar capa, zoom, area, poligono, ficha
    if ($Gif) {
        if (Test-Path -LiteralPath $GifDir) {
            Remove-Item -LiteralPath $GifDir -Recurse -Force
        }
        New-Item -ItemType Directory -Force -Path $GifDir | Out-Null
        $script:FrameIndex = 0
        [void][SigmNative]::SetForegroundWindow($hwnd)

        # Asegurar pestana Capas para alternar checkbox
        $p = $Layout.TabCapas
        Click-Client -Hwnd $hwnd -X $p[0] -Y $p[1]
        Start-Sleep -Milliseconds 300
        # Alternar checkbox de la primera capa (apagar y encender)
        $p = $Layout.LayerCheck
        Click-Client -Hwnd $hwnd -X $p[0] -Y $p[1]
        Add-GifFrame -Hwnd $hwnd -Dir $GifDir
        Add-GifFrame -Hwnd $hwnd -Dir $GifDir
        Click-Client -Hwnd $hwnd -X $p[0] -Y $p[1]
        Add-GifFrame -Hwnd $hwnd -Dir $GifDir

        # Botones de zoom + y -
        $p = $Layout.ZoomIn
        Click-Client -Hwnd $hwnd -X $p[0] -Y $p[1]
        Add-GifFrame -Hwnd $hwnd -Dir $GifDir
        Click-Client -Hwnd $hwnd -X $p[0] -Y $p[1]
        Add-GifFrame -Hwnd $hwnd -Dir $GifDir
        $p = $Layout.ZoomOut
        Click-Client -Hwnd $hwnd -X $p[0] -Y $p[1]
        Add-GifFrame -Hwnd $hwnd -Dir $GifDir
        Click-Client -Hwnd $hwnd -X $p[0] -Y $p[1]
        Add-GifFrame -Hwnd $hwnd -Dir $GifDir
        $p = $Layout.ZoomIn
        Click-Client -Hwnd $hwnd -X $p[0] -Y $p[1]
        Add-GifFrame -Hwnd $hwnd -Dir $GifDir

        # Seleccionar Area y dibujar poligono
        $p = $Layout.ToolArea
        Click-Client -Hwnd $hwnd -X $p[0] -Y $p[1]
        Add-GifFrame -Hwnd $hwnd -Dir $GifDir
        foreach ($pt in $Layout.DrawPoints) {
            Click-Client -Hwnd $hwnd -X $pt[0] -Y $pt[1]
            Add-GifFrame -Hwnd $hwnd -Dir $GifDir
        }
        $finish = $Layout.DrawFinish
        Click-Client -Hwnd $hwnd -X $finish[0] -Y $finish[1] -Button 'right'
        Add-GifFrame -Hwnd $hwnd -Dir $GifDir
        Add-GifFrame -Hwnd $hwnd -Dir $GifDir

        # Volver a Mover y abrir ficha
        [void][SigmNative]::SetForegroundWindow($hwnd)
        [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
        Start-Sleep -Milliseconds 250
        [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
        Start-Sleep -Milliseconds 250
        $p = $Layout.ToolMover
        Click-Client -Hwnd $hwnd -X $p[0] -Y $p[1]
        Add-GifFrame -Hwnd $hwnd -Dir $GifDir
        $p = $Layout.PolygonFicha
        Click-Client -Hwnd $hwnd -X $p[0] -Y $p[1]
        Add-GifFrame -Hwnd $hwnd -Dir $GifDir
        Add-GifFrame -Hwnd $hwnd -Dir $GifDir
        # Cerrar ficha y volver a mostrar capas
        $p = $Layout.PolygonFicha
        Click-Client -Hwnd $hwnd -X $p[0] -Y $p[1]
        Add-GifFrame -Hwnd $hwnd -Dir $GifDir
    }

    # Validacion de PNG
    foreach ($name in @('01-mapa-principal.png', '02-medicion-area.png', '03-ficha-area.png')) {
        $path = Join-Path $OutDir $name
        if (-not (Test-Path -LiteralPath $path)) { throw "falta captura: $name" }
        $len = (Get-Item -LiteralPath $path).Length
        if ($len -le 20KB) { throw "captura demasiado pequena: $name ($len bytes)" }
        Write-Host ("{0}: {1} bytes" -f $name, $len)
    }

    if ($Gif) {
        $count = @(Get-ChildItem -LiteralPath $GifDir -Filter 'frame-*.png' -File).Count
        if ($count -lt 12) { throw "frames GIF insuficientes: $count (minimo 12)" }
        Write-Host ("frames GIF: {0} en {1}" -f $count, $GifDir)
    }
    Write-Host ("capturas OK en {0}" -f $OutDir)
} catch {
    Write-Host ("ERROR: " + $_.Exception.Message)
    $exitCode = 1
} finally {
    if ($proc -and -not $proc.HasExited) {
        try {
            $proc.Refresh()
            [void]$proc.CloseMainWindow()
            if (-not $proc.WaitForExit(5000)) {
                if (-not $proc.HasExited) {
                    Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
                }
            }
        } catch {
            try { Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue } catch { }
        }
    }
    if ($null -ne $oldData) { $env:SIGM_DATA_DIR = $oldData } else { Remove-Item Env:SIGM_DATA_DIR -ErrorAction SilentlyContinue }
    if ($null -ne $oldProject) { $env:SIGM_OPEN_PROJECT = $oldProject } else { Remove-Item Env:SIGM_OPEN_PROJECT -ErrorAction SilentlyContinue }
}
exit $exitCode
