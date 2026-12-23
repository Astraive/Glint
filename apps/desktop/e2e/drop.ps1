# Drags one file onto a window with the real mouse, the way Explorer does, for
# window.mjs. A small window of its own is the source of the drag.
param([int]$ProcessId, [string]$File, [int]$HoverMs = 1500)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Threading;
public static class Mouse {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
    public static void Move(int x, int y) {
        uint nx = (uint)(x * 65535L / (GetSystemMetrics(0) - 1)), ny = (uint)(y * 65535L / (GetSystemMetrics(1) - 1));
        mouse_event(0x8001, nx, ny, 0, UIntPtr.Zero);
    }
    public static void Button(bool down) { mouse_event(down ? 2u : 4u, 0, 0, 0, UIntPtr.Zero); }
    // On its own thread: DoDragDrop blocks the one that started the drag.
    public static void Drag(int fromX, int fromY, int toX, int toY, int hoverMs) {
        new Thread(() => {
            Move(fromX, fromY); Thread.Sleep(400);
            Button(true); Thread.Sleep(300);
            for (int i = 1; i <= 25; i++) {
                Move(fromX + (toX - fromX) * i / 25, fromY + (toY - fromY) * i / 25);
                Thread.Sleep(30);
            }
            for (int waited = 0; waited < hoverMs; waited += 100) { Move(toX + waited / 100 % 2, toY); Thread.Sleep(100); }
            Button(false);
        }) { IsBackground = true }.Start();
    }
}
"@
$window = (Get-Process -Id $ProcessId).MainWindowHandle
$rect = New-Object Mouse+Rect
if (-not [Mouse]::GetWindowRect($window, [ref]$rect)) { throw 'the manager has no window' }
$screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$toX = [Math]::Min(($rect.Left + $rect.Right) / 2, $screen.Width - 60)
$toY = [Math]::Min(($rect.Top + $rect.Bottom) / 2, $screen.Height - 60)

$form = New-Object System.Windows.Forms.Form
$form.FormBorderStyle = 'None'
$form.StartPosition = 'Manual'
$form.Bounds = New-Object System.Drawing.Rectangle 0, 0, 60, 60
$form.TopMost = $true
$form.ShowInTaskbar = $false
$script:result = 'no drag started'
$form.Add_MouseDown({
    $files = New-Object System.Collections.Specialized.StringCollection
    [void]$files.Add($File)
    $data = New-Object System.Windows.Forms.DataObject
    $data.SetFileDropList($files)
    $script:result = $form.DoDragDrop($data, 'Copy')
    $form.Close()
})
$giveUp = New-Object System.Windows.Forms.Timer
$giveUp.Interval = 20000
$giveUp.Add_Tick({ $form.Close() })
$giveUp.Start()
$form.Add_Shown({
    [void][Mouse]::SetForegroundWindow($form.Handle)
    [Mouse]::Drag(30, 30, $toX, $toY, $HoverMs)
})
[System.Windows.Forms.Application]::Run($form)
Write-Output "drop: $script:result at $toX,$toY"
