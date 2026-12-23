#Requires -Version 7.0
<#
.SYNOPSIS
  Runs the SPK-001 spike through the SPK-002 scenarios that need no person.
.DESCRIPTION
  Meant for a disposable hosted runner: it restarts Explorer. A hosted Windows
  Server machine is no hands-on Windows 11 evidence (ADR 0002), so SPK-002
  stays open whatever this prints.
.PARAMETER Spike
  Path of the built spike-windows-appbar.exe.
.PARAMETER Out
  Directory for logs and screenshots.
#>
param(
    [Parameter(Mandatory)][string]$Spike,
    [Parameter(Mandatory)][string]$Out
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Out | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Glint -Name Native -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
[DllImport("user32.dll")] public static extern bool SystemParametersInfoW(uint action, uint param, ref RECT rect, uint update);
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
[DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
[DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr context);
'@
[Glint.Native]::SetProcessDpiAwarenessContext([IntPtr](-4)) | Out-Null

$failures = [System.Collections.Generic.List[string]]::new()
function Get-WorkArea {
    $rect = [Glint.Native+RECT]::new()
    [Glint.Native]::SystemParametersInfoW(0x30, 0, [ref]$rect, 0) | Out-Null
    "$($rect.Left),$($rect.Top),$($rect.Right),$($rect.Bottom)"
}
function Test-Scenario([string]$Name, $Actual, $Expected) {
    if ("$Actual" -eq "$Expected") { "check.$Name = pass ($Actual)" }
    else { "check.$Name = FAIL ($Actual, expected $Expected)"; $failures.Add($Name) }
}
function Save-Screen([string]$Name, [int]$Height) {
    $width = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds.Width
    $bitmap = [System.Drawing.Bitmap]::new($width, $Height)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $graphics.CopyFromScreen(0, 0, 0, 0, $bitmap.Size)
    $bitmap.Save((Join-Path $Out $Name), [System.Drawing.Imaging.ImageFormat]::Png)
    $graphics.Dispose(); $bitmap.Dispose()
}

'== environment =='
$os = Get-CimInstance Win32_OperatingSystem
"$($os.Caption) $($os.Version), session $((Get-Process -Id $PID).SessionId), explorer processes: $(@(Get-Process explorer -ErrorAction Ignore).Count)"
$screen = [System.Windows.Forms.Screen]::PrimaryScreen
"screen $($screen.Bounds), work area $(Get-WorkArea)"

'== self-check =='
& $Spike --smoke 9 2>&1 | ForEach-Object { "$_" }
Test-Scenario 'smoke_exit_code' $LASTEXITCODE 0

'== interactive run =='
$before = Get-WorkArea
$panel = Start-Process $Spike -PassThru -RedirectStandardError "$Out\panel.err" -RedirectStandardOutput "$Out\panel.out"
Start-Sleep 8
$during = Get-WorkArea
"work area $before -> $during"
Test-Scenario 'work_area_reserved' ($before -ne $during) $true
Save-Screen 'panel.png' 60

'== fullscreen window for 4 s =='
$form = [System.Windows.Forms.Form]::new()
$form.FormBorderStyle = 'None'
$form.StartPosition = 'Manual'
$form.Bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$form.BackColor = 'DarkGreen'
$form.Show()
# Windows lets a background process take the foreground only after input, so
# press and release Alt first.
[Glint.Native]::keybd_event(0x12, 0, 0, [UIntPtr]::Zero)
[Glint.Native]::keybd_event(0x12, 0, 2, [UIntPtr]::Zero)
[Glint.Native]::SetForegroundWindow($form.Handle) | Out-Null
"the fullscreen window has the foreground: $([Glint.Native]::GetForegroundWindow() -eq $form.Handle)"
1..40 | ForEach-Object { [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 100 }
Save-Screen 'fullscreen.png' 60
"ABN_FULLSCREENAPP seen: $(@(Select-String -Path "$Out\panel.err" -Pattern 'ABN_FULLSCREENAPP').Count -gt 0)"
$form.Close(); $form.Dispose()
Start-Sleep 2

'== Explorer restart =='
Stop-Process -Name explorer -Force -ErrorAction Ignore
Start-Sleep 3
"without Explorer: work area $(Get-WorkArea), explorer processes: $(@(Get-Process explorer -ErrorAction Ignore).Count)"
if (-not (Get-Process explorer -ErrorAction Ignore)) { Start-Process explorer.exe }
Start-Sleep 12
Test-Scenario 'reserved_after_explorer_restart' (Get-WorkArea) $during
Test-Scenario 'panel_survived' (-not $panel.HasExited) $true

'== killed without cleanup =='
Stop-Process -Id $panel.Id -Force
Start-Sleep 3
Test-Scenario 'work_area_after_kill' (Get-WorkArea) $before
'panel log:'
Get-Content "$Out\panel.err" | Select-String -NoEmphasis 'FULLSCREEN|TaskbarCreated|registered|NavigationCompleted|error'

"failures = $($failures.Count) $($failures -join ', ')"
exit [int]($failures.Count -gt 0)
