<#
.SYNOPSIS
  Uses the real glint-daemon on this Windows desktop (WIN-003, WIN-004,
  WIN-005, COR-010).

.DESCRIPTION
  Starts the core with a data directory of its own, looks at the default theme's
  panel on the screen, clicks it, restarts Explorer, crashes a page and ends the
  core in every way Windows has. After each end the work area has to be what it
  was, and no window may be left.

  It moves the mouse, types keys and restarts Explorer. Close your work first.

    cargo build -p glint-daemon-app
    pwsh apps/daemon/e2e/windows-surfaces.ps1 target/debug/glint-daemon.exe
#>
param(
    [Parameter(Mandatory)] [string] $Daemon,
    # Where to keep a picture of every step.
    [string] $Pictures,
    # For the script itself: a process, and what to do in its console.
    [uint32[]] $Console
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
Add-Type -AssemblyName System.Drawing, System.Windows.Forms

Add-Type -ReferencedAssemblies System.Drawing.Common, System.Drawing.Primitives, System.Collections, System.Runtime.InteropServices, System.Diagnostics.Process, System.ComponentModel.Primitives, System.IO.Pipes, System.Threading.Thread, Microsoft.Win32.Primitives, System.Private.Windows.GdiPlus, System.Private.Windows.Core -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Text;

public struct Area {
    public int Left, Top, Right, Bottom;
    public override string ToString() { return Left + "," + Top + "," + Right + "," + Bottom; }
}

public class Shown {
    public IntPtr Handle;
    public uint Process;
    public string Class, Title;
    public bool Visible, Topmost;
    public Area Area;
}

public static class Desk {
    delegate bool Found(IntPtr window, IntPtr list);
    [DllImport("user32.dll")] static extern bool EnumWindows(Found found, IntPtr list);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr window, StringBuilder name, int size);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr window, StringBuilder name, int size);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out Area area);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern int GetWindowLongW(IntPtr window, int index);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] static extern bool SystemParametersInfoW(uint action, uint number, out Area area, uint flags);
    [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(System.Drawing.Point point);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr window, uint kind);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint x, uint y, uint data, IntPtr extra);
    [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint flags, IntPtr extra);
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool AttachConsole(uint process);
    [DllImport("kernel32.dll")] static extern bool FreeConsole();
    [DllImport("kernel32.dll")] static extern IntPtr GetConsoleWindow();
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool GenerateConsoleCtrlEvent(uint what, uint group);

    public static void KnowPixels() {
        SetProcessDpiAwarenessContext(new IntPtr(-4));
        SetThreadDpiAwarenessContext(new IntPtr(-4));
    }

    public static Area WorkArea() {
        Area area;
        SystemParametersInfoW(0x30, 0, out area, 0);
        return area;
    }

    public static List<Shown> Windows() {
        var list = new List<Shown>();
        EnumWindows((window, _) => {
            var name = new StringBuilder(256);
            var title = new StringBuilder(256);
            GetClassNameW(window, name, 256);
            GetWindowTextW(window, title, 256);
            var shown = new Shown { Handle = window, Class = name.ToString(), Title = title.ToString() };
            GetWindowThreadProcessId(window, out shown.Process);
            shown.Visible = IsWindowVisible(window);
            shown.Topmost = (GetWindowLongW(window, -20) & 8) != 0;
            GetWindowRect(window, out shown.Area);
            list.Add(shown);
            return true;
        }, IntPtr.Zero);
        return list;
    }

    /// The top-level window that a click at this point reaches.
    public static IntPtr At(int x, int y) {
        return GetAncestor(WindowFromPoint(new System.Drawing.Point(x, y)), 2);
    }

    public static void Click(int x, int y) {
        SetCursorPos(x, y);
        System.Threading.Thread.Sleep(150);
        mouse_event(2, 0, 0, 0, IntPtr.Zero);
        System.Threading.Thread.Sleep(50);
        mouse_event(4, 0, 0, 0, IntPtr.Zero);
    }

    public static void Key(byte key) {
        keybd_event(key, 0, 0, IntPtr.Zero);
        keybd_event(key, 0, 2, IntPtr.Zero);
    }

    /// Leaves the own console for the one of `process` and does there what a
    /// person would: Ctrl+C (0), Ctrl+Break (1) or the close button (2).
    public static void Console(uint process, uint what) {
        FreeConsole();
        if (!AttachConsole(process)) throw new Win32Exception();
        var window = GetConsoleWindow();
        if (what != 2) {
            if (!GenerateConsoleCtrlEvent(what, 0)) throw new Win32Exception();
            return;
        }
        FreeConsole();
        if (window == IntPtr.Zero) throw new Exception("the console has no window");
        PostMessageW(window, 0x10, IntPtr.Zero, IntPtr.Zero);
    }
}

/// A core with a console of its own, its output in a file and its control
/// channel open.
public class Core {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct Startup {
        public int Size;
        public string Reserved, Desktop, Title;
        public int X, Y, Width, Height, Columns, Rows, Fill, Flags;
        public short Show, ReservedBytes;
        public IntPtr More, Input, Output, Error;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct Started { public IntPtr Process, Thread; public uint ProcessId, ThreadId; }
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool CreateProcessW(string program, StringBuilder line, IntPtr a, IntPtr b, bool inherit, uint flags, IntPtr environment, string directory, ref Startup startup, out Started started);

    public System.Diagnostics.Process Process;
    System.IO.Pipes.AnonymousPipeServerStream input;
    System.IO.FileStream output;

    public Core(string program, string arguments, string log) {
        var inherited = System.IO.HandleInheritability.Inheritable;
        input = new System.IO.Pipes.AnonymousPipeServerStream(System.IO.Pipes.PipeDirection.Out, inherited);
        output = new System.IO.FileStream(log, System.IO.FileMode.Create, System.IO.FileAccess.Write, System.IO.FileShare.ReadWrite | System.IO.FileShare.Inheritable);
        var startup = new Startup();
        startup.Size = Marshal.SizeOf(startup);
        startup.Flags = 0x100 | 1;
        startup.Show = 7; // minimized, not in front
        startup.Input = input.ClientSafePipeHandle.DangerousGetHandle();
        startup.Output = output.SafeFileHandle.DangerousGetHandle();
        startup.Error = startup.Output;
        Started started;
        const uint newConsole = 0x10;
        if (!CreateProcessW(program, new StringBuilder("\"" + program + "\" " + arguments), IntPtr.Zero, IntPtr.Zero, true, newConsole, IntPtr.Zero, null, ref startup, out started)) throw new Win32Exception();
        Process = System.Diagnostics.Process.GetProcessById((int)started.ProcessId);
        // Opens the handle that knows the exit code later.
        var _ = Process.Handle;
        input.DisposeLocalCopyOfClientHandle();
    }

    public void Say(string line) {
        var bytes = Encoding.UTF8.GetBytes(line + "\n");
        input.Write(bytes, 0, bytes.Length);
        input.Flush();
    }
}
'@

if ($Console) {
    [Desk]::Console($Console[0], $Console[1])
    exit
}
[Desk]::KnowPixels()
$Daemon = (Resolve-Path $Daemon).Path
$root = Join-Path ([IO.Path]::GetTempPath()) "glint-surfaces-$PID"
New-Item -ItemType Directory $root | Out-Null
$env:GLINT_HOME = Join-Path $root 'home'
Remove-Item Env:GLINT_SURFACES -ErrorAction Ignore
$script:run = 0
$script:core = $null
$script:log = $null
if ($Pictures) { New-Item -ItemType Directory -Force $Pictures | Out-Null }

function Log { Get-Content $script:log -ErrorAction Ignore | Out-String }

function Wait-For([string] $What, [scriptblock] $Condition, [int] $Seconds = 60) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while ($watch.Elapsed.TotalSeconds -lt $Seconds) {
        $value = & $Condition
        if ($value) {
            Write-Host ("  ok   {0} ({1:n1} s)" -f $What, $watch.Elapsed.TotalSeconds)
            return $value
        }
        Start-Sleep -Milliseconds 50
    }
    throw "not in ${Seconds} s: $What"
}

function Check([string] $What, [bool] $Good, $Seen = '') {
    if (-not $Good) { throw "wrong: $What; seen: $Seen" }
    Write-Host "  ok   $What $(if ("$Seen") { "($Seen)" })"
}

function Step([string] $Name) { Write-Host "`n$Name" }

function Surfaces([switch] $Hidden) {
    @([Desk]::Windows() | Where-Object {
            $_.Class -eq 'GlintSurface' -and ($Hidden -or $_.Visible)
        })
}

# The low surfaces: the panel at the top edge, the dock near the bottom.
function Panel {
    Surfaces | Where-Object { $_.Area.Bottom - $_.Area.Top -lt 100 -and $_.Area.Top -lt 100 } |
        Select-Object -First 1
}

function Dock {
    Surfaces | Where-Object { $_.Area.Bottom - $_.Area.Top -lt 100 -and $_.Area.Top -ge 100 } |
        Select-Object -First 1
}

function Popup {
    Surfaces | Where-Object { $_.Area.Bottom - $_.Area.Top -ge 100 } | Select-Object -First 1
}

# How many colors an area of the screen has, and the share of the most common.
function Look([Area] $Area, [string] $Name) {
    $width, $height = ($Area.Right - $Area.Left), ($Area.Bottom - $Area.Top)
    $bitmap = [Drawing.Bitmap]::new($width, $height)
    $canvas = [Drawing.Graphics]::FromImage($bitmap)
    $canvas.CopyFromScreen($Area.Left, $Area.Top, 0, 0, $bitmap.Size)
    $canvas.Dispose()
    $colors = @{}
    for ($y = 0; $y -lt $height; $y += 1) {
        for ($x = 0; $x -lt $width; $x += 2) {
            $color = $bitmap.GetPixel($x, $y).ToArgb()
            $colors[$color] = 1 + $colors[$color]
        }
    }
    if ($Pictures) { $bitmap.Save((Join-Path $Pictures "$Name.png")) }
    $bitmap.Dispose()
    $most = $colors.GetEnumerator() | Sort-Object Value -Descending | Select-Object -First 1
    $total = ($colors.Values | Measure-Object -Sum).Sum
    [pscustomobject]@{
        Colors = $colors.Count
        Most   = '{0:x6}' -f ($most.Key -band 0xffffff)
        Share  = [math]::Round($most.Value / $total, 3)
    }
}

# A page has text and icons; an empty window has one color, or two with a mark.
function Wait-Page([scriptblock] $Window, [string] $Name) {
    $seen = Wait-For "$Name is drawn" {
        $window = & $Window
        if (-not $window) { return }
        $seen = Look $window.Area $Name
        if ($seen.Colors -gt 20) { $seen }
    }
    Write-Host "       $Name on the screen: $($seen.Colors) colors, mostly #$($seen.Most) ($($seen.Share))"
}

function Start-Core {
    $script:run += 1
    $script:log = Join-Path $root "core-$run.txt"
    $script:core = [Core]::new($Daemon, '', $script:log)
    Wait-For 'the core is ready' {
        if ($core.Process.HasExited) { throw "the core ended with $($core.Process.ExitCode)" }
        (Log) -match 'ipc listening'
    } | Out-Null
    Wait-For 'the panel is there and has its edge' {
        (Panel) -and "$([Desk]::WorkArea())" -ne $before
    } | Out-Null
}

function Wait-End([string] $Reason, [int[]] $Codes = 0) {
    Wait-For 'the core has ended' { $core.Process.HasExited } 15 | Out-Null
    $log = Log
    if ($Reason) {
        Check "it stopped cleanly, $Reason" ($log -match "shutdown $Reason" -and $log -match 'stopping -> stopped') `
            (($log -split "`n" | Select-Object -Last 3) -join ' | ').Trim()
        Check 'its exit code' ($Codes -contains $core.Process.ExitCode) $core.Process.ExitCode
    }
    Wait-For 'the work area is what it was' { "$([Desk]::WorkArea())" -eq $before } 15 | Out-Null
    Check 'no window is left' (@(Surfaces -Hidden).Count -eq 0)
}

# In a process of its own, because it reaches every process of that console.
function Use-Console([uint32] $What) {
    Start-Process pwsh -WindowStyle Hidden -Wait -ArgumentList '-NoProfile', '-Command', `
        "& '$PSCommandPath' x -Console $($core.Process.Id),$What"
}

function Stop-Pages {
    $pages = @(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" |
            Where-Object { $_.CommandLine -like "*$root*" -and $_.CommandLine -like '*--type=renderer*' })
    $pages | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction Ignore }
    $pages.Count
}

try {
    $system = Get-CimInstance Win32_OperatingSystem
    Write-Host "$($system.Caption) $($system.Version), $([Windows.Forms.Screen]::AllScreens.Count) display(s), $([Windows.Forms.SystemInformation]::PrimaryMonitorSize)"
    $before = "$([Desk]::WorkArea())"
    Write-Host "work area before: $before"

    Step 'The default panel'
    Start-Core
    $held = "$([Desk]::WorkArea())"
    Wait-Page { Panel } 'panel'
    $panel = Panel
    Check 'the work area begins where the panel ends' ([Desk]::WorkArea().Top -eq $panel.Area.Bottom) "$held, panel $($panel.Area)"
    Check 'it did not take the keyboard' ([Desk]::GetForegroundWindow() -ne $panel.Handle)
    $taskbar = [Desk]::Windows() | Where-Object Class -EQ 'Shell_TrayWnd'
    Check "Explorer's taskbar is still there" ($taskbar.Visible) $taskbar.Area
    Wait-Page { Dock } 'dock'
    Check 'nothing else is open' (@(Surfaces).Count -eq 2)
    Log | Select-String -Pattern '(?m)^.*(surface|host|display|error|warning).*$' -AllMatches |
        ForEach-Object { $_.Matches.Value.Trim() } | ForEach-Object { Write-Host "       $_" }

    Step 'A click on the panel opens the control center, Escape closes it'
    [Desk]::Click($panel.Area.Right - 24, ($panel.Area.Top + $panel.Area.Bottom) / 2)
    Wait-Page { Popup } 'popup'
    $popup = Popup
    Check 'it has the keyboard' ([Desk]::GetForegroundWindow() -eq $popup.Handle) $popup.Title
    $strip = [Area] $popup.Area
    $strip.Top = $strip.Bottom - 8 * ($strip.Right - $strip.Left) / 360
    $mark = Look $strip 'mark'
    Check "Glint's mark is under the page" ($mark.Most -eq '141518') "#$($mark.Most)"
    [Desk]::Key(0x1b)
    Wait-For 'it is closed' { -not (Popup) } 10 | Out-Null
    $middle = [Desk]::At(($popup.Area.Left + $popup.Area.Right) / 2, ($popup.Area.Top + $popup.Area.Bottom) / 2)
    Check 'a click there reaches what is behind it' ($middle -ne $popup.Handle)

    Step 'A full-screen application, while the control center is open'
    [Desk]::Click($panel.Area.Right - 24, ($panel.Area.Top + $panel.Area.Bottom) / 2)
    Wait-For 'the control center is open' { Popup } | Out-Null
    $game = Start-Process pwsh -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile', '-Command', @'
Add-Type -AssemblyName System.Windows.Forms
$form = [Windows.Forms.Form]@{ FormBorderStyle = 'None'; StartPosition = 'Manual'; TopMost = $true; Text = 'Glint test: full screen'; BackColor = 'Navy' }
$form.Bounds = [Windows.Forms.Screen]::PrimaryScreen.Bounds
$form.Add_Shown({ $form.Activate() })
[Windows.Forms.Application]::Run($form)
'@
    $x = ($panel.Area.Left + $panel.Area.Right) / 2
    $y = ($panel.Area.Top + $panel.Area.Bottom) / 2
    Wait-For 'it covers the panel' {
        $top = [Desk]::Windows() | Where-Object Title -EQ 'Glint test: full screen'
        $top -and [Desk]::At($x, $y) -eq $top.Handle
    } | Out-Null
    Check 'and has the keyboard' ([Desk]::GetForegroundWindow() -eq ([Desk]::Windows() | Where-Object Title -EQ 'Glint test: full screen').Handle)
    Wait-For 'the control center is closed' { -not (Popup) } 10 | Out-Null
    Wait-For 'the panel is hidden' { -not (Panel) } 10 | Out-Null
    Stop-Process -Id $game.Id -Force
    Wait-For 'the panel is in front again' { $now = Panel; $now -and [Desk]::At($x, $y) -eq $now.Handle } | Out-Null
    Wait-For 'it has its edge again' { "$([Desk]::WorkArea())" -eq $held } | Out-Null

    Step 'Explorer restarts'
    $old = [Desk]::Windows() | Where-Object Class -EQ 'Shell_TrayWnd'
    Stop-Process -Name explorer -Force
    $new = {
        $bar = [Desk]::Windows() | Where-Object { $_.Class -eq 'Shell_TrayWnd' -and $_.Visible }
        $bar -and $bar.Handle -ne $old.Handle
    }
    # Windows starts it again, unless the session says otherwise.
    try { Wait-For 'a new taskbar' $new 15 | Out-Null }
    catch {
        Start-Process explorer
        Wait-For 'a new taskbar, after a start by hand' $new | Out-Null
    }
    Wait-For 'the panel has its edge again' { "$([Desk]::WorkArea())" -eq $held } | Out-Null
    Start-Sleep 3
    Check 'and keeps it' ("$([Desk]::WorkArea())" -eq $held) $held
    Check 'the panel is where it was' ("$((Panel).Area)" -eq "$($panel.Area)")
    Wait-Page { Panel } 'panel-after-explorer'

    Step 'The page of the panel crashes'
    Check 'ended the pages' ((Stop-Pages) -gt 0)
    Wait-For 'the core noticed' { (Log) -match 'its page stopped' } | Out-Null
    Start-Sleep 2
    Wait-Page { Panel } 'panel-after-crash'
    Check 'the core goes on' (-not $core.Process.HasExited)
    Check 'the panel kept its edge' ("$([Desk]::WorkArea())" -eq $held)

    Step 'Asked to stop'
    $core.Say('shutdown')
    Wait-End 'requested'

    foreach ($way in 'Ctrl+C', 'Ctrl+Break', 'the console window closes', 'the session ends', 'taskkill without /F') {
        Step "Ends: $way"
        Start-Core
        $id = [uint32] $core.Process.Id
        $hidden = { [Desk]::Windows() | Where-Object { $_.Class -eq 'GlintSession' -and $_.Process -eq $id } }
        switch ($way) {
            'Ctrl+C' { Use-Console 0 }
            'Ctrl+Break' { Use-Console 1 }
            'the console window closes' { Use-Console 2 }
            'the session ends' {
                # What Windows sends at a logoff: every window is asked, then told.
                foreach ($window in [Desk]::Windows() | Where-Object Process -EQ $id) {
                    [Desk]::PostMessageW($window.Handle, 0x11, [IntPtr]::Zero, [IntPtr]::new(0x80000000L)) | Out-Null
                }
                foreach ($window in [Desk]::Windows() | Where-Object Process -EQ $id) {
                    [Desk]::PostMessageW($window.Handle, 0x16, [IntPtr]::new(1), [IntPtr]::new(0x80000000L)) | Out-Null
                }
            }
            default { [Desk]::PostMessageW((& $hidden).Handle, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null }
        }
        # Windows ends a process whose console is closed itself, with this code,
        # as soon as the core has said that it is done.
        $codes = if ($way -eq 'the console window closes') { 0, -1073741510 } else { 0 }
        Wait-End 'session-ending' $codes
    }

    Step 'Asked again and again'
    Start-Core
    $hidden = [Desk]::Windows() | Where-Object { $_.Class -eq 'GlintSession' -and $_.Process -eq $core.Process.Id }
    1..20 | ForEach-Object { [Desk]::PostMessageW($hidden.Handle, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null }
    Wait-End 'session-ending'

    Step 'Ends: killed'
    Start-Core
    Stop-Process -Id $core.Process.Id -Force
    Wait-End ''

    Step 'And it starts again after that'
    Start-Core
    Wait-Page { Panel } 'panel-at-the-end'
    $core.Say('shutdown')
    Wait-End 'requested'
    Write-Host "`nAll of it worked."
}
catch {
    Write-Host "`nFAILED: $_`n$($_.ScriptStackTrace)"
    Write-Host "work area: $([Desk]::WorkArea())"
    [Desk]::Windows() | Where-Object { $_.Class -like 'Glint*' } | ForEach-Object {
        Write-Host "window $($_.Class) $($_.Title) visible=$($_.Visible) topmost=$($_.Topmost) $($_.Area)"
    }
    if ($script:log) { Write-Host "--- output of the last core`n$(Log)" }
    exit 1
}
finally {
    if ($script:core -and -not $core.Process.HasExited) { Stop-Process -Id $core.Process.Id -Force }
}
