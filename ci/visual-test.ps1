# Visual test on the build machine: a red window fills the screen, Nexo starts in front of it, and a screenshot
# checks that the area around the island shows red (see-through) while the island itself is dark.
# Usage: visual-test.ps1 -Exe <nexo.exe> -Name <variant> [-Env "NAME=value"]
param([string]$Exe, [string]$Name, [string[]]$Env = @())
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$out = Join-Path $PSScriptRoot "..\shots"; New-Item -ItemType Directory -Force $out | Out-Null

function Shot {
  $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds
  $bmp = New-Object Drawing.Bitmap $b.Width, $b.Height
  $g = [Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size); $g.Dispose()
  $bmp
}
$isRed = { param($c) $c.R -gt 180 -and $c.G -lt 80 -and $c.B -lt 80 }
$isDark = { param($c) $c.R -lt 60 -and $c.G -lt 60 -and $c.B -lt 60 }

# 1. the red background, in a separate process so it keeps drawing. It hides its own console window first (that console
#    covered the top of the screen in run 4) and then shows a borderless red form over the whole screen. Not started
#    with -WindowStyle Hidden: Windows applies that to the first window the process shows, which hid the form (run 3).
$redScript = Join-Path $env:RUNNER_TEMP 'nexo-red.ps1'
@'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Nx -Name Win -MemberDefinition '[DllImport("kernel32.dll")] public static extern System.IntPtr GetConsoleWindow(); [DllImport("user32.dll")] public static extern bool ShowWindow(System.IntPtr h, int n);'
[Nx.Win]::ShowWindow([Nx.Win]::GetConsoleWindow(), 0) | Out-Null
$f = New-Object Windows.Forms.Form
$f.BackColor = [Drawing.Color]::Red; $f.FormBorderStyle = 'None'; $f.StartPosition = 'Manual'
$f.Bounds = [Windows.Forms.Screen]::PrimaryScreen.Bounds; $f.ShowInTaskbar = $false
$f.Add_Shown({ $f.Activate() })
[Windows.Forms.Application]::Run($f)
'@ | Set-Content -Encoding UTF8 $redScript
$red = Start-Process powershell -PassThru -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $redScript
# wait for the red (up to 20 s: a cold PowerShell start took over 5 s in run 8)
for ($i = 0; $i -lt 40; $i++) {
  Start-Sleep -Milliseconds 500
  $pre = Shot
  $preFar = $pre.GetPixel(30, [int]($pre.Height / 2)); $preTop = $pre.GetPixel([int]($pre.Width / 2), 10)
  if ((& $isRed $preFar) -and (& $isRed $preTop)) { break }
}
"$Name  before Nexo: far=$($preFar.Name) top=$($preTop.Name)"
$pre.Save((Join-Path $out "$Name-before.png"), [Drawing.Imaging.ImageFormat]::Png)
if (-not ((& $isRed $preFar) -and (& $isRed $preTop))) {
  "$Name  RESULT=NO-SCREEN (the red background is not on screen before Nexo starts: test setup, not the app)"
  try { $red.Kill() } catch {}; Start-Sleep 2; return 'NO-SCREEN'
}

# 2. Nexo, with the stand-in brain
$psi = New-Object Diagnostics.ProcessStartInfo $Exe
$psi.UseShellExecute = $false
$psi.Environment['NEXO_VAULT'] = (Resolve-Path (Join-Path $PSScriptRoot 'stub-vault')).Path
$psi.Environment['NEXO_PROJECT'] = $PSScriptRoot
# Its own Nexo home with the full window off at start: this test looks at the island alone.
$nexoHome = Join-Path ([IO.Path]::GetTempPath()) "nexo-visual-$Name"; New-Item -ItemType Directory -Force $nexoHome | Out-Null
[IO.File]::WriteAllText((Join-Path $nexoHome 'settings.json'), '{"ui": {"open_main_on_start": false}}')   # no BOM
$psi.Environment['NEXO_HOME'] = $nexoHome
foreach ($e in $Env) { $k, $v = $e -split '=', 2; $psi.Environment[$k] = $v }
Remove-Item (Join-Path $env:LOCALAPPDATA 'Nexo\app.log') -ErrorAction SilentlyContinue   # each variant reads only its own log
$app = [Diagnostics.Process]::Start($psi)
Start-Sleep 12

# 3. screenshot and pixel checks
$bmp = Shot; $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds
$png = Join-Path $out "$Name.png"; $bmp.Save($png, [Drawing.Imaging.ImageFormat]::Png)
$cx = [int]($b.Width / 2)
$island = $bmp.GetPixel($cx, 10)                 # inside the 150x38 pill
$around = $bmp.GetPixel($cx, 200)                # inside the window, below the pill
$beside = $bmp.GetPixel($cx + 300, 20)           # inside the window, beside the pill
$far    = $bmp.GetPixel(30, [int]($b.Height / 2))  # well outside the window
"$Name  screen=$($b.Width)x$($b.Height)  island=$($island.Name)  around=$($around.Name)  beside=$($beside.Name)  far=$($far.Name)"
$result = if (-not (& $isRed $far)) { 'NO-SCREEN (the red background went away while Nexo ran)' }
          elseif ((& $isRed $around) -and (& $isRed $beside) -and (& $isDark $island)) { 'PASS' }
          else { 'FAIL' }
"$Name  RESULT=$result"
# 4. the click area follows the page: the stand-in page reports 300x200 after 2 s; the app logs each new size.
$log = Join-Path $env:LOCALAPPDATA 'Nexo\app.log'
$sizes = if (Test-Path $log) { Select-String -Path $log -Pattern 'island size (\d+)x(\d+)' | Select-Object -Last 3 | ForEach-Object { $_.Line } } else { @() }
$click = if ($sizes -match 'island size 300x200') { 'PASS' } else { 'FAIL (the app never received the page''s island size: clicks only work on the closed island)' }
"$Name  CLICK-AREA=$click"
if ($result -ne 'PASS' -or $click -ne 'PASS') {                     # a failure must be explainable: show what the app did
  "$Name  app.log:"; if (Test-Path $log) { Get-Content $log | Select-Object -Last 12 | ForEach-Object { "    $_" } } else { "    (no log: the app did not start)" }
  "$Name  app still running: $(-not $app.HasExited)"
}
try { $app.Kill() } catch {}; try { $red.Kill() } catch {}
Get-Process pythonw, python -ErrorAction SilentlyContinue | Stop-Process -ErrorAction SilentlyContinue
Start-Sleep 2
$result
