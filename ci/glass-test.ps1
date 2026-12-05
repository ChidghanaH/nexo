# Glass test on a real Windows desktop: a striped background (red and white, 6 px), Nexo in front with the stand-in
# brain's glass page (a light glass capsule, 280 x 64 at the top centre, which grows to 620 x 390 9 s after it loads).
# Checks, from screenshots:
#   BLUR      the stripes behind the island are blurred together (real desktop blur), not visible stripe by stripe
#   CORNERS   just outside the rounded corner, and beside the island inside the window, the stripes are untouched
#             (no rectangle, no black or white corner, no blur outside the shape)
#   MORPH     after the island grew, the blur covers the bigger shape and still stops at its edge
#   FLASH     no dark frame in the window area while Nexo starts (screenshots every ~100 ms for 4 s)
#   BACKDROP  the app told the page which material to paint (blur, or none with NEXO_NO_GLASS)
# Usage: glass-test.ps1 -Exe <nexo.exe> -Name <variant> [-Env "NAME=value"] [-Expect blur|none]
param([string]$Exe, [string]$Name, [string[]]$Env = @(), [string]$Expect = 'blur')
$ErrorActionPreference = 'Stop'
trap { "$Name  GLASS=FAIL the test script itself broke: $_"; exit 1 }
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$out = Join-Path $PSScriptRoot "..\shots"; New-Item -ItemType Directory -Force $out | Out-Null

function Shot {
  $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds
  $bmp = New-Object Drawing.Bitmap $b.Width, $b.Height
  $g = [Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size); $g.Dispose()
  $bmp
}
$sum = { param($c) [int]$c.R + [int]$c.G + [int]$c.B }
# a stripe pixel as drawn: pure red or pure white (a little tolerance for screen capture)
$isStripe = { param($c) ($c.R -gt 235 -and $c.G -lt 25 -and $c.B -lt 25) -or ($c.R -gt 235 -and $c.G -gt 235 -and $c.B -gt 235) }
# the spread of brightness along a row: stripes give ~510, a blurred stripe pattern much less
function Spread($bmp, [int]$x0, [int]$x1, [int]$y) {
  $vals = for ($x = $x0; $x -le $x1; $x++) { & $sum $bmp.GetPixel($x, $y) }
  ($vals | Measure-Object -Maximum).Maximum - ($vals | Measure-Object -Minimum).Minimum
}

# 1. the striped background in its own process (as in visual-test.ps1: hide its console, then a borderless form)
$bgScript = Join-Path $env:RUNNER_TEMP 'nexo-stripes.ps1'
@'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Nx -Name Win -MemberDefinition '[DllImport("kernel32.dll")] public static extern System.IntPtr GetConsoleWindow(); [DllImport("user32.dll")] public static extern bool ShowWindow(System.IntPtr h, int n);'
[Nx.Win]::ShowWindow([Nx.Win]::GetConsoleWindow(), 0) | Out-Null
$f = New-Object Windows.Forms.Form
$f.BackColor = [Drawing.Color]::White; $f.FormBorderStyle = 'None'; $f.StartPosition = 'Manual'
$f.Bounds = [Windows.Forms.Screen]::PrimaryScreen.Bounds; $f.ShowInTaskbar = $false
$f.Add_Paint({ param($s, $e) $br = New-Object Drawing.SolidBrush ([Drawing.Color]::FromArgb(255, 255, 0, 0))
  for ($x = 0; $x -lt $f.Width; $x += 12) { $e.Graphics.FillRectangle($br, $x, 0, 6, $f.Height) } })
$f.Add_Shown({ $f.Activate() })
[Windows.Forms.Application]::Run($f)
'@ | Set-Content -Encoding UTF8 $bgScript
$bg = Start-Process powershell -PassThru -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $bgScript
$b = [Windows.Forms.Screen]::PrimaryScreen.Bounds; $cx = [int]($b.Width / 2)
for ($i = 0; $i -lt 40; $i++) { Start-Sleep -Milliseconds 500; $pre = Shot; if ((Spread $pre ($cx - 30) ($cx + 30) 40) -gt 400) { break } }
if ((Spread $pre ($cx - 30) ($cx + 30) 40) -le 400) { "$Name  GLASS=NO-SCREEN (the stripes are not on screen: test setup, not the app)"; try { $bg.Kill() } catch {}; return }

# 2. Nexo with the glass page
$psi = New-Object Diagnostics.ProcessStartInfo $Exe
$psi.UseShellExecute = $false
$psi.Environment['NEXO_VAULT'] = (Resolve-Path (Join-Path $PSScriptRoot 'stub-vault')).Path
$psi.Environment['NEXO_PROJECT'] = $PSScriptRoot
$psi.Environment['NEXO_STUB_PAGE'] = 'glass'
$stubLog = Join-Path ([IO.Path]::GetTempPath()) "nexo-stub-$Name.log"; Remove-Item $stubLog -ErrorAction SilentlyContinue
$psi.Environment['NEXO_STUB_LOG'] = $stubLog
$nexoHome = Join-Path ([IO.Path]::GetTempPath()) "nexo-glass-$Name"; New-Item -ItemType Directory -Force $nexoHome | Out-Null
[IO.File]::WriteAllText((Join-Path $nexoHome 'settings.json'), '{"ui": {"open_main_on_start": false}}')
$psi.Environment['NEXO_HOME'] = $nexoHome
foreach ($e in $Env) { $k, $v = $e -split '=', 2; $psi.Environment[$k] = $v }
Remove-Item (Join-Path $env:LOCALAPPDATA 'Nexo\app.log') -ErrorAction SilentlyContinue
$app = [Diagnostics.Process]::Start($psi)

# FLASH: while it starts, the window's area outside the island must never go dark
$dark = 0; $frames = 0; $t0 = Get-Date
while (((Get-Date) - $t0).TotalSeconds -lt 3.5) {
  $s = Shot; $frames++
  foreach ($p in @(@(($cx + 300), 30), @($cx, 300), @(($cx - 330), 200))) {
    $c = $s.GetPixel($p[0], $p[1]); if ((& $sum $c) -lt 200) { $dark++ }
  }
  if ($dark -eq 1 -and -not $flashSaved) { $s.Save((Join-Path $out "$Name-flash.png"), [Drawing.Imaging.ImageFormat]::Png); $flashSaved = $true }
  $s.Dispose()
}
$flash = if ($dark -eq 0) { "PASS ($frames frames)" } else { "FAIL ($dark dark samples in $frames frames)" }

# 3. the closed capsule (280 x 64, top 10): blur inside, untouched stripes outside the corner and beside
Start-Sleep -Seconds 3   # the brain and page are up well before this (visual-test.ps1 waits 12 s for everything)
$k = 1.0   # the runner's display is at 100 %; a scaled display would need k = DPI / 96
$s1 = Shot; $s1.Save((Join-Path $out "$Name-closed.png"), [Drawing.Imaging.ImageFormat]::Png)
$left = $cx - 140; $top = 10
$inside = Spread $s1 ($cx - 40) ($cx + 40) ($top + 32)
$corner = $s1.GetPixel($left + 2, $top + 2); $beside = $s1.GetPixel($cx + 300, 30); $below = $s1.GetPixel($cx, $top + 64 + 20)
$blur = if ($Expect -eq 'blur') { if ($inside -lt 150) { "PASS (spread $inside)" } else { "FAIL (spread $($inside): stripes still sharp behind the island)" } }
        else { if ($inside -lt 150) { "PASS-SOLID (spread $inside)" } else { "FAIL (spread $inside)" } }
$corners = if ((& $isStripe $corner) -and (& $isStripe $beside) -and (& $isStripe $below)) { 'PASS' }
           else { "FAIL (corner=$($corner.Name) beside=$($beside.Name) below=$($below.Name))" }

# 4. after the page grew to 620 x 390 (9 s after loading, 0.6 s long): blur covers it, stops at its edge
Start-Sleep -Seconds 7
$s2 = Shot; $s2.Save((Join-Path $out "$Name-open.png"), [Drawing.Imaging.ImageFormat]::Png)
$insideOpen = Spread $s2 ($cx - 40) ($cx + 40) 300
$outsideOpen = $s2.GetPixel($cx + 325, 60); $cornerOpen = $s2.GetPixel($cx - 310 + 2, 10 + 2)
$morph = if ($insideOpen -lt 150 -and (& $isStripe $outsideOpen) -and (& $isStripe $cornerOpen)) { "PASS (spread $insideOpen)" }
         else { "FAIL (inside spread $insideOpen, outside=$($outsideOpen.Name), corner=$($cornerOpen.Name))" }

# 5. what the app told the page
$told = if (Test-Path $stubLog) { (Get-Content $stubLog) -join ', ' } else { '(nothing)' }
$backdrop = if ($told -match "backdrop $Expect") { "PASS ($told)" } else { "FAIL (expected $Expect, page heard: $told)" }

"$Name  BLUR=$blur"
"$Name  CORNERS=$corners"
"$Name  MORPH=$morph"
"$Name  FLASH=$flash"
"$Name  BACKDROP=$backdrop"
$ok = ($blur -like 'PASS*') -and ($corners -eq 'PASS') -and ($morph -like 'PASS*') -and ($flash -like 'PASS*') -and ($backdrop -like 'PASS*')
"$Name  GLASS=$(if ($ok) { 'PASS' } else { 'FAIL' })"
if (-not $ok) {
  $log = Join-Path $env:LOCALAPPDATA 'Nexo\app.log'
  "$Name  app.log:"; if (Test-Path $log) { Get-Content $log | Select-Object -Last 20 | ForEach-Object { "    $_" } } else { "    (no log)" }
}
try { $app.Kill() } catch {}; try { $bg.Kill() } catch {}
Get-Process pythonw, python -ErrorAction SilentlyContinue | Stop-Process -ErrorAction SilentlyContinue
Start-Sleep 2
