# Build test for the full Nexo window and the island that follows it, on a real Windows desktop.
# Run 1, the owner's defaults: the window opens at start and the island fades out; minimised -> island back; restored ->
#   island away; closed -> island back. The stand-in brain also sends "open_app" after 3 s (the island's button): the
#   open window is reused, never a second one.
# Run 2, island switched off: the window opens at start, the island never shows, closing the window quits Nexo.
# Every check reads the app's own log lines. Usage: app-window-test.ps1 -Exe <nexo.exe>.
# Prints APP-WINDOW=PASS or APP-WINDOW=FAIL <reasons> and exits 1 on failure.
param([string]$Exe)
$ErrorActionPreference = 'Stop'
trap { "APP-WINDOW=FAIL the test script itself broke: $_"; exit 1 }   # a broken script must never look like a pass
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class W {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc f, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  public static List<IntPtr> Of(uint pid) {
    var all = new List<IntPtr>();
    EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); if (p == pid && IsWindowVisible(h)) all.Add(h); return true; }, IntPtr.Zero);
    return all;
  }
  public static int Width(IntPtr h) { RECT r; GetWindowRect(h, out r); return r.R - r.L; }
}
'@
$out = Join-Path $PSScriptRoot "..\shots"; New-Item -ItemType Directory -Force $out | Out-Null
$log = Join-Path $env:LOCALAPPDATA 'Nexo\app.log'
$fails = @()

function Shot($name) {
  $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds
  $bmp = New-Object Drawing.Bitmap $b.Width, $b.Height
  $g = [Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size); $g.Dispose()
  $bmp.Save((Join-Path $out "$name.png"), [Drawing.Imaging.ImageFormat]::Png)
}
function Count($pattern) { if (Test-Path $log) { @(Select-String -Path $log -SimpleMatch -Pattern $pattern).Count } else { 0 } }
function Start-Nexo($name, $settings) {
  Remove-Item $log -ErrorAction SilentlyContinue                     # each run reads only its own log
  $nexoHome = Join-Path ([IO.Path]::GetTempPath()) "nexo-app-$name"; New-Item -ItemType Directory -Force $nexoHome | Out-Null
  [IO.File]::WriteAllText((Join-Path $nexoHome 'settings.json'), $settings)   # no BOM
  $psi = New-Object Diagnostics.ProcessStartInfo $Exe
  $psi.UseShellExecute = $false
  $psi.Environment['NEXO_VAULT'] = (Resolve-Path (Join-Path $PSScriptRoot 'stub-vault')).Path
  $psi.Environment['NEXO_PROJECT'] = $PSScriptRoot
  $psi.Environment['NEXO_HOME'] = $nexoHome
  $psi.Environment['NEXO_STUB_OPEN_APP'] = '1'
  [Diagnostics.Process]::Start($psi)
}
function App-Window($proc) {                                          # the full window is the wide one (island: 680 px CSS)
  [W]::Of([uint32]$proc.Id) | Sort-Object { [W]::Width($_) } -Descending | Select-Object -First 1
}

# ---- run 1: defaults ----
$app = Start-Nexo 'defaults' '{}'
Start-Sleep 12
Shot 'app-1-open'
if ((Count 'app window opened') -ne 1) { $fails += "opened $(Count 'app window opened') times (want 1)" }
if ((Count 'app window shown') -lt 1) { $fails += 'the island button did not reuse the open window' }
if ((Count 'island hidden (app window open)') -lt 1) { $fails += 'island not hidden while the window is open' }
$h = App-Window $app
if (-not $h) { $fails += 'no app window found' } else {
  [void][W]::ShowWindow($h, 6); Start-Sleep 3; Shot 'app-2-minimised'          # SW_MINIMIZE
  if ((Count 'island shown (app window minimised)') -lt 1) { $fails += 'island not back on minimise' }
  [void][W]::ShowWindow($h, 9); Start-Sleep 3                                     # SW_RESTORE
  if ((Count 'island hidden (app window open)') -lt 2) { $fails += 'island not hidden again on restore' }
  [void][W]::PostMessage($h, 0x10, [IntPtr]::Zero, [IntPtr]::Zero); Start-Sleep 3; Shot 'app-3-closed'   # WM_CLOSE
  if ((Count 'island shown (app window closed)') -lt 1) { $fails += 'island not back on close' }
  if ($app.HasExited) { $fails += 'Nexo quit when the window closed (the island should stay)' }
}
$errs = if (Test-Path $log) { (Select-String -Path $log -Pattern 'could not open the app window' | ForEach-Object { $_.Line }) -join ' ' } else { 'no log' }
if ($errs) { $fails += $errs }
"run 1 log:"; if (Test-Path $log) { Get-Content $log | Select-Object -Last 15 }
try { $app.Kill() } catch {}
Get-Process pythonw, python -ErrorAction SilentlyContinue | Stop-Process -ErrorAction SilentlyContinue
Start-Sleep 2

# ---- run 2: island switched off ----
$app = Start-Nexo 'no-island' '{"ui": {"island_enabled": false, "open_main_on_start": false}}'
Start-Sleep 12
if ((Count 'app window opened') -ne 1) { $fails += 'island off: the window did not open at start (Nexo would be invisible)' }
if ((Count 'island shown') -gt 0) { $fails += 'island off: the island was shown' }
$h = App-Window $app
if ($h) { [void][W]::PostMessage($h, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) }
if (-not $app.WaitForExit(8000)) { $fails += 'island off: Nexo kept running invisibly after the window closed' }
"run 2 log:"; if (Test-Path $log) { Get-Content $log | Select-Object -Last 8 }
try { $app.Kill() } catch {}
Get-Process pythonw, python -ErrorAction SilentlyContinue | Stop-Process -ErrorAction SilentlyContinue

if ($fails.Count -eq 0) { "APP-WINDOW=PASS" } else { "APP-WINDOW=FAIL " + ($fails -join '; '); exit 1 }
