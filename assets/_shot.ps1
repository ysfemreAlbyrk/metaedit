param([string]$Out = "screenshot.png")
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public class WinCap {
    [DllImport("user32.dll")] public static extern IntPtr FindWindow(string c, string n);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    public struct RECT { public int Left, Top, Right, Bottom; }
}
"@
$proc = Get-Process metaedit-gui -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $proc) { Write-Error "metaedit-gui not running"; exit 1 }
$h = $proc.MainWindowHandle
# GetWindowRect in a DPI-unaware process returns virtualized (DIP) sizes;
# switch to DPI-aware first so the bitmap matches real physical pixels —
# otherwise a 150%-scale window gets only its left/top slice captured.
[WinCap]::SetProcessDPIAware() | Out-Null
[WinCap]::ShowWindow($h, 9) | Out-Null   # SW_RESTORE
[WinCap]::SetForegroundWindow($h) | Out-Null
Start-Sleep -Milliseconds 300
$r = New-Object WinCap+RECT
[WinCap]::GetWindowRect($h, [ref]$r) | Out-Null
$w = $r.Right - $r.Left; $hh = $r.Bottom - $r.Top
$bmp = New-Object System.Drawing.Bitmap $w, $hh
$g = [System.Drawing.Graphics]::FromImage($bmp)
$dc = $g.GetHdc()
[WinCap]::PrintWindow($h, $dc, 2) | Out-Null   # PW_RENDERFULLCONTENT
$g.ReleaseHdc($dc); $g.Dispose()
$out = Join-Path $PSScriptRoot $Out
$bmp.Save($out)
$bmp.Dispose()
Write-Output "saved $out ($w x $hh)"
