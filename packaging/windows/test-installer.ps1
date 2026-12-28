#requires -Version 7
# Installs Glint, uses it and removes it again, and compares the desktop before
# and after (COR-008, REL-003). It changes the account that runs it, so it is
# for a throwaway one.
#
#   test-installer.ps1 -Installer PATH [-Desktop] [-ExpectNoWebView2]
#
# -Desktop also opens the manager's window and lets Glint change the wallpaper,
# which needs an account that is signed in to a desktop.
param(
    [Parameter(Mandatory)][string]$Installer,
    [switch]$Desktop,
    [switch]$ExpectNoWebView2
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$app = "$env:LOCALAPPDATA\Programs\Glint"
$data = "$env:LOCALAPPDATA\Glint\data"
$config = "$env:APPDATA\Glint"
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$uninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{8A6B7C0E-6C1B-4C53-9B5A-3D0C1B8C5E21}_is1'
$work = (New-Item -ItemType Directory -Force "$env:TEMP\glint-installer-test").FullName

function Assert([bool]$Condition, [string]$What) {
    if (-not $Condition) { throw "FAILED: $What" }
    Write-Host "ok: $What"
}
function Start-Program([string]$File, [string[]]$Arguments) {
    $process = Start-Process $File $Arguments -PassThru -Wait
    $process.ExitCode
}
function Get-StartupCommand { (Get-ItemProperty $run -ErrorAction Ignore).PSObject.Properties['Glint']?.Value }
function Test-Core {
    & "$app\glint.exe" --require-core theme list *> $null
    $LASTEXITCODE -eq 0
}
function Wait-Until([scriptblock]$Condition, [string]$What) {
    foreach ($attempt in 1..150) {
        if (& $Condition) { return }
        Start-Sleep -Milliseconds 200
    }
    throw "FAILED: timed out: $What"
}

Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System.Runtime.InteropServices;
[ComImport, Guid("B92B56A9-8B55-4E14-9A89-0199BBB6F93B"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IDesktopWallpaper {
    void SetWallpaper([MarshalAs(UnmanagedType.LPWStr)] string monitor, [MarshalAs(UnmanagedType.LPWStr)] string wallpaper);
    [return: MarshalAs(UnmanagedType.LPWStr)] string GetWallpaper([MarshalAs(UnmanagedType.LPWStr)] string monitor);
    [return: MarshalAs(UnmanagedType.LPWStr)] string GetMonitorDevicePathAt(uint index);
}
[ComImport, Guid("C2CF3110-460E-4FC1-B9D0-8A1C0C9CC4BD")] public class DesktopWallpaperClass { }
public static class Wallpaper {
    static IDesktopWallpaper Desktop { get { return (IDesktopWallpaper)new DesktopWallpaperClass(); } }
    public static string Monitor() { return Desktop.GetMonitorDevicePathAt(0); }
    public static string Shown() { return Desktop.GetWallpaper(Monitor()); }
}
'@

# What a removed Glint must leave as it was.
function Get-Desktop {
    [ordered]@{
        WorkAreas = @([System.Windows.Forms.Screen]::AllScreens | ForEach-Object { "$($_.WorkingArea)" })
        # A new account has no such key yet; one without entries is the same.
        Startup = @((Get-Item $run -ErrorAction Ignore)?.Property | Where-Object { $_ })
        FileType = Test-Path 'HKCU:\Software\Classes\.glint'
        Wallpaper = $Desktop ? [Wallpaper]::Shown() : 'not looked at'
    } | ConvertTo-Json
}

& "$env:SystemRoot\System32\whoami.exe" /groups | Select-String 'Mandatory Label'
$before = Get-Desktop
Write-Host $before

# Quietly, with the defaults.
Assert ((Start-Program $Installer @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=`"$work\install.log`"")) -eq 0) 'the installer succeeds'
Select-String -Path "$work\install.log" -Pattern 'WebView2 Runtime' | ForEach-Object Line
$missing = [bool](Select-String -Quiet -Path "$work\install.log" -Pattern 'WebView2 Runtime: missing')
Assert ($missing -eq $ExpectNoWebView2) "the installer sees whether WebView2 is there (missing: $missing)"
Assert (Test-Path "HKCU:\$uninstallKey") 'it is installed for this user'
Assert (-not (Test-Path "HKLM:\$uninstallKey")) 'and not for the computer'
Assert ((& "$app\glint.exe" version) -match '^glint') 'the command line runs'
Assert (-not (Get-StartupCommand)) 'nothing starts at sign-in before the first start'
foreach ($program in 'glint.exe', 'glint-daemon.exe', 'glint-desktop.exe') {
    $signature = Get-AuthenticodeSignature "$app\$program"
    Write-Host "${program}: signature $($signature.Status)"
}

# What the start menu does, without the manager where there is no desktop.
Start-Process "$app\glint-daemon.exe" ($Desktop ? @('--manager') : @('--use', 'default'))
Wait-Until { Test-Core } 'the core starts'
Assert ((Get-StartupCommand) -eq "`"$app\glint-daemon.exe`"") 'the first start adds the entry for the sign-in'
if ($Desktop) {
    Wait-Until { (Get-Process glint-desktop -ErrorAction Ignore).MainWindowTitle -match 'Glint' } "the manager's window opens"
    Write-Host 'ok: the start menu entry opens the manager'
}

# A second installation over a running one: an update.
Assert ((Start-Program $Installer @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=`"$work\update.log`"")) -eq 0) 'installing over a running Glint succeeds'
Assert (-not (Test-Core)) 'it stopped the core first'

# The command of the entry, run the way Explorer runs it.
(New-Object -ComObject WScript.Shell).Run((Get-StartupCommand), 1, $false) | Out-Null
Wait-Until { Test-Core } 'the entry starts the core'
$core = Get-Process glint-daemon
Assert (@($core).Count -eq 1 -and $core.SessionId -eq (Get-Process -Id $PID).SessionId) 'the entry starts one core in the session of the user'
Assert ($core.MainWindowHandle -eq 0) 'it has no window'

# Opting out.
Assert ((Start-Program "$app\glint-daemon.exe" @('--stop')) -eq 0) 'the core stops when asked'
New-Item -ItemType Directory -Force $config | Out-Null
Set-Content "$config\config.toml" "[app]`nstartup = `"manual`""
Start-Process "$app\glint-daemon.exe"
Wait-Until { Test-Core } 'the core starts again'
Assert (-not (Get-StartupCommand)) 'startup = "manual" removes the entry'
Remove-Item "$config\config.toml"
Start-Program "$app\glint-daemon.exe" @('--stop') | Out-Null

# A slideshow of Glint's, as a profile records it, is running when Glint goes.
if ($Desktop) {
    $pictures = foreach ($color in 'DimGray', 'Silver') {
        $bitmap = [System.Drawing.Bitmap]::new(64, 64)
        [System.Drawing.Graphics]::FromImage($bitmap).Clear([System.Drawing.Color]::$color)
        $bitmap.Save("$work\$color.bmp", [System.Drawing.Imaging.ImageFormat]::Bmp)
        "$work\$color.bmp"
    }
    $monitor = [Wallpaper]::Monitor()
    @{ $monitor = @{ slideshow = @{ everySeconds = 600; pictures = $pictures }; before = [Wallpaper]::Shown() } } |
        ConvertTo-Json -Depth 5 | Set-Content "$data\slideshows.json"
}
Start-Process "$app\glint-daemon.exe"
Wait-Until { Test-Core } 'the core starts for the last time'
Assert ([bool](Get-StartupCommand)) 'the entry is back'
if ($Desktop) {
    Wait-Until { [Wallpaper]::Shown() -in $pictures } 'the slideshow shows its picture'
    Write-Host "ok: Glint changed the wallpaper to $([Wallpaper]::Shown())"
}

Assert ((Start-Program "$app\unins000.exe" @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=`"$work\uninstall.log`"")) -eq 0) 'the uninstaller succeeds'
Select-String -Path "$work\uninstall.log" -Pattern 'exit code' | ForEach-Object Line
Wait-Until { -not (Test-Path $app) } 'the programs are gone'
Assert (-not (Get-Process glint-daemon, glint-desktop -ErrorAction Ignore)) 'nothing of Glint runs any more'
Assert (-not (Test-Path "HKCU:\$uninstallKey")) 'it is no longer installed'
Assert (Test-Path "$data\glint.sqlite3") 'the themes and settings of the user are still there'
$after = Get-Desktop
Write-Host $after
Assert ($after -eq $before) 'work area, wallpaper, startup entries and file type are as before'
# What packaging/README.md says for a user who wants these gone as well.
icacls "$data\store" /remove:d '*S-1-1-0' /T /Q | Out-Null
Remove-Item -Recurse -Force "$env:LOCALAPPDATA\Glint", $config, $work
Assert (-not (Test-Path "$env:LOCALAPPDATA\Glint")) 'the themes and settings go too when the user wants that'
