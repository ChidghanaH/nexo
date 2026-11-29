# Visual test on the build machine: a red window fills the screen, Nexo starts in front of it, and a screenshot
# checks that the area around the island shows red (see-through) while the island itself is dark.
# Usage: visual-test.ps1 -Exe <nexo.exe> -Name <variant> [-Env "NAME=value"]
param([string]$Exe, [string]$Name, [string[]]$Env = @())
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$out = Join-Path $PSScriptRoot "..\shots"; New-Item -ItemType Directory -Force $out | Out-Null

# 1. the red background (a separate process, so it keeps drawing)
$red = Start-Process powershell -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile','-Command',
  'Add-Type -AssemblyName System.Windows.Forms; $f = New-Object Windows.Forms.Form; $f.BackColor = "Red"; $f.FormBorderStyle = "None"; $f.WindowState = "Maximized"; $f.ShowInTaskbar = $false; [Windows.Forms.Application]::Run($f)'
Start-Sleep 4

# 2. Nexo, with the stand-in brain
$psi = New-Object Diagnostics.ProcessStartInfo $Exe
$psi.UseShellExecute = $false
$psi.Environment['NEXO_VAULT'] = (Resolve-Path (Join-Path $PSScriptRoot 'stub-vault')).Path
$psi.Environment['NEXO_PROJECT'] = $PSScriptRoot
foreach ($e in $Env) { $k, $v = $e -split '=', 2; $psi.Environment[$k] = $v }
$app = [Diagnostics.Process]::Start($psi)
Start-Sleep 12

# 3. screenshot and pixel checks
$b = [Windows.Forms.Screen]::PrimaryScreen.Bounds
$bmp = New-Object Drawing.Bitmap $b.Width, $b.Height
$g = [Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size)
$png = Join-Path $out "$Name.png"; $bmp.Save($png, [Drawing.Imaging.ImageFormat]::Png)
$cx = [int]($b.Width / 2)
$island = $bmp.GetPixel($cx, 10)                 # inside the 150x38 pill
$around = $bmp.GetPixel($cx, 200)                # inside the window, below the pill
$beside = $bmp.GetPixel($cx + 300, 20)           # inside the window, beside the pill
$far    = $bmp.GetPixel(30, [int]($b.Height / 2))  # well outside the window
"$Name  screen=$($b.Width)x$($b.Height)  island=$($island.Name)  around=$($around.Name)  beside=$($beside.Name)  far=$($far.Name)"
$isRed = { param($c) $c.R -gt 180 -and $c.G -lt 80 -and $c.B -lt 80 }
$isDark = { param($c) $c.R -lt 60 -and $c.G -lt 60 -and $c.B -lt 60 }
$result = if (-not (& $isRed $far)) { 'NO-SCREEN (the screenshot shows no red background: capture not possible here)' }
          elseif ((& $isRed $around) -and (& $isRed $beside) -and (& $isDark $island)) { 'PASS' }
          else { 'FAIL' }
"$Name  RESULT=$result"
try { $app.Kill() } catch {}; try { $red.Kill() } catch {}
Get-Process pythonw, python -ErrorAction SilentlyContinue | Stop-Process -ErrorAction SilentlyContinue
Start-Sleep 2
$result
