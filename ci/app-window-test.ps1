# Build test for the full Nexo window. The stand-in brain asks for it 3 s after start (the line "open_app", exactly what
# the island's expand button makes the real brain send); the app must log that it opened the window.
# Usage: app-window-test.ps1 -Exe <nexo.exe>. Prints APP-WINDOW=PASS or APP-WINDOW=FAIL and exits 1 on failure.
param([string]$Exe)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$out = Join-Path $PSScriptRoot "..\shots"; New-Item -ItemType Directory -Force $out | Out-Null
$log = Join-Path $env:LOCALAPPDATA 'Nexo\app.log'
Remove-Item $log -ErrorAction SilentlyContinue                       # this test reads only its own log

$psi = New-Object Diagnostics.ProcessStartInfo $Exe
$psi.UseShellExecute = $false
$psi.Environment['NEXO_VAULT'] = (Resolve-Path (Join-Path $PSScriptRoot 'stub-vault')).Path
$psi.Environment['NEXO_PROJECT'] = $PSScriptRoot
$psi.Environment['NEXO_STUB_OPEN_APP'] = '1'
$app = [Diagnostics.Process]::Start($psi)
Start-Sleep 14

$b = [Windows.Forms.Screen]::PrimaryScreen.Bounds
$bmp = New-Object Drawing.Bitmap $b.Width, $b.Height
$g = [Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size); $g.Dispose()
$bmp.Save((Join-Path $out "app-window.png"), [Drawing.Imaging.ImageFormat]::Png)

$opened = (Test-Path $log) -and (Select-String -Path $log -Pattern 'app window opened' -Quiet)
$errors = if (Test-Path $log) { (Select-String -Path $log -Pattern 'could not open the app window' | ForEach-Object { $_.Line }) -join ' ' } else { 'no log' }
try { $app.Kill() } catch {}
Get-Process pythonw, python -ErrorAction SilentlyContinue | Stop-Process -ErrorAction SilentlyContinue
if ($opened) { "APP-WINDOW=PASS" } else { "APP-WINDOW=FAIL $errors"; exit 1 }
