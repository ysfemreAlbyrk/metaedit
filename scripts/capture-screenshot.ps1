$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName UIAutomationClient
Add-Type -Name U32 -Namespace W -MemberDefinition '[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool GetWindowRect(System.IntPtr h, out RECT r); [System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool PrintWindow(System.IntPtr h, System.IntPtr dc, uint flags); public struct RECT { public int L,T,R,B; }'

$root = [System.Windows.Automation.AutomationElement]::RootElement
$cond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, "metaedit")
$win = $root.FindFirst([System.Windows.Automation.TreeScope]::Children, $cond)
if (-not $win) { Write-Output "no window"; exit 1 }
$hwnd = [System.IntPtr]$win.Current.NativeWindowHandle

$r = New-Object 'W.U32+RECT'
[W.U32]::GetWindowRect($hwnd, [ref]$r) | Out-Null
$w = $r.R - $r.L; $h = $r.B - $r.T
$b = New-Object System.Drawing.Bitmap $w, $h
$g = [System.Drawing.Graphics]::FromImage($b)
$dc = $g.GetHdc()
# PW_RENDERFULLCONTENT = 2 — asks the window to render itself (works when occluded)
$ok = [W.U32]::PrintWindow($hwnd, $dc, 2)
$g.ReleaseHdc($dc)
if (-not $ok) { Write-Output "PrintWindow failed"; exit 1 }
$b.Save('C:\Users\albayrak\Projeler\metadata-editor-rust\assets\screenshot.png', [System.Drawing.Imaging.ImageFormat]::Png)
Write-Output "captured ${w}x${h} via PrintWindow"
