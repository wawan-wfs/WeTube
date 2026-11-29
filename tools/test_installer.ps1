$ErrorActionPreference = 'Stop'
$root = (Resolve-Path .).Path
$evidence = Join-Path $root 'installer-evidence'
New-Item -ItemType Directory -Force $evidence | Out-Null
# Use the installer's actual default, not a /DIR override.
$suite = Join-Path $env:LOCALAPPDATA 'Programs\WFS Project'
$app = Join-Path $suite 'WeTube Desktop'
$reg = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{0F9A10D4-4D59-4CB5-9299-A6984FCF4AC0}_is1'
$group = Join-Path ([Environment]::GetFolderPath([Environment+SpecialFolder]::Programs)) 'WFS Project\WeTube Desktop'
if ((Test-Path -LiteralPath $app) -or (Test-Path -LiteralPath $reg) -or (Test-Path -LiteralPath $group)) {
    throw 'Clean installation test requires an uninstalled WeTube profile and no existing application directory or menu group'
}
$sibling = Join-Path $suite ('AcceptanceSibling-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $sibling -Force | Out-Null
$siblingMarker = Join-Path $sibling 'keep.txt'
[IO.File]::WriteAllText($siblingMarker,'other WFS application must survive')
$env:WETUBE_NATIVE_DATA_DIR = Join-Path $env:RUNNER_TEMP ('wetube-profile-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $env:WETUBE_NATIVE_DATA_DIR -Force | Out-Null
$profileMarker = Join-Path $env:WETUBE_NATIVE_DATA_DIR 'keep.txt'
[IO.File]::WriteAllText($profileMarker,'existing WeTube profile must survive')
$setup = Get-ChildItem native-src/dist/*-setup.exe -File
if (@($setup).Count -ne 1) { throw 'Expected exactly one installer' }
function Run-Wait($file, $arguments, $seconds) {
    $p = Start-Process -FilePath $file -ArgumentList $arguments -PassThru
    if (!$p.WaitForExit($seconds * 1000)) {
        Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
        throw "Process timeout: $file"
    }
    if ($p.ExitCode -ne 0) { throw "Process failed: $file exit $($p.ExitCode)" }
}
function Quote($s) { return ([char]34 + $s + [char]34) }
function Assert-Retained {
    if (!(Test-Path -LiteralPath $siblingMarker -PathType Leaf) -or [IO.File]::ReadAllText($siblingMarker) -cne 'other WFS application must survive') { throw 'Shared WFS Project sibling changed' }
    if (!(Test-Path -LiteralPath $profileMarker -PathType Leaf) -or [IO.File]::ReadAllText($profileMarker) -cne 'existing WeTube profile must survive') { throw 'Local profile changed' }
}
function Assert-RegisteredLocation {
    $location = (Get-ItemProperty -LiteralPath $reg -Name InstallLocation).InstallLocation
    if ([IO.Path]::GetFullPath($location).TrimEnd([char]92) -ne [IO.Path]::GetFullPath($app).TrimEnd([char]92)) { throw "Wrong registered install location: $location" }
}
function Run-Rejected($path, $name, $expected) {
    $log = Join-Path $evidence $name
    $p = Start-Process -FilePath $setup.FullName -ArgumentList @('/SP-','/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART',('/DIR=' + (Quote $path)),('/LOG=' + (Quote $log))) -PassThru
    if (!$p.WaitForExit(90000)) {
        Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
        throw 'Rejected-destination test timed out'
    }
    if ($p.ExitCode -eq 0) { throw "Unsafe destination unexpectedly accepted: $path" }
    if (Test-Path -LiteralPath (Join-Path $path 'wetube.exe')) { throw 'Rejected destination contains installed executable' }
    if (!(Test-Path -LiteralPath $log -PathType Leaf)) { throw 'Missing destination rejection log' }
    if (!(Select-String -LiteralPath $log -SimpleMatch ("WeTube: destination rejected: " + $expected) -Quiet)) { throw "Destination rejection reason was not observed: $expected" }
    Assert-Retained
}
try {
    # Negative test for a direct installation into the shared parent.
    Run-Rejected $suite 'reject-parent.log' 'Select the WeTube Desktop child folder'
    if (Test-Path -LiteralPath $reg) { throw 'Rejected installation registered an application' }
    # A syntactically valid path through a junction must still be rejected.
    # The empty target makes this different from a nonempty-folder rejection.
    $junctionRoot = Join-Path $env:RUNNER_TEMP ('wetube-junction-' + [Guid]::NewGuid().ToString('N'))
    $target = Join-Path $sibling 'EmptyJunctionTarget'
    New-Item -ItemType Directory -Path $junctionRoot,$target -Force | Out-Null
    $junction = Join-Path $junctionRoot 'WFS Project'
    try {
        New-Item -ItemType Junction -Path $junction -Target $target -ErrorAction Stop | Out-Null
        if (-not ((Get-Item -LiteralPath $junction -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Junction fixture was not a reparse point' }
        Run-Rejected (Join-Path $junction 'WeTube Desktop') 'reject-junction.log' 'WeTube cannot install through a junction or symbolic link.'
        if (@(Get-ChildItem -LiteralPath $target -Force).Count -ne 0) { throw 'Junction target was modified' }
        if (Test-Path -LiteralPath $reg) { throw 'Rejected junction installation registered an application' }
    } finally {
        # Never recursively traverse the junction during fixture cleanup.
        if (Test-Path -LiteralPath $junction) { [IO.Directory]::Delete($junction,$false) }
        if (Test-Path -LiteralPath $junctionRoot) { [IO.Directory]::Delete($junctionRoot,$false) }
        if (Test-Path -LiteralPath $target) { [IO.Directory]::Delete($target,$false) }
    }
    # No /DIR: assert actual Inno default. Explicitly exercise the optional desktop task.
    Run-Wait $setup.FullName @('/SP-','/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/TASKS=desktopicon',('/LOG=' + (Quote (Join-Path $evidence 'install.log')))) 600
    $exe = Join-Path $app 'wetube.exe'
    $dll = Join-Path $app 'libmpv-2.dll'
    if (!(Test-Path $exe -PathType Leaf) -or !(Test-Path $dll -PathType Leaf)) { throw 'Installed exe or DLL missing' }
    $sha = (Get-FileHash $dll -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($sha -ne '88504ee5560942a955405e99dfb5971368e4cf851321f36565bf2a667271db1b') { throw 'Installed DLL hash mismatch' }
    $exeSha = (Get-FileHash $exe -Algorithm SHA256).Hash
    $buildSha = (Get-FileHash native-src/target/release/wetube.exe -Algorithm SHA256).Hash
    if ($exeSha -ne $buildSha) { throw 'Installed executable hash mismatch' }
    Assert-RegisteredLocation
    Assert-Retained
    $shortcut = Join-Path $group 'WeTube Desktop.lnk'
    $uninstallShortcut = Join-Path $group 'Uninstall WeTube Desktop.lnk'
    $desktopShortcut = Join-Path ([Environment]::GetFolderPath([Environment+SpecialFolder]::DesktopDirectory)) 'WeTube Desktop.lnk'
    foreach ($link in @($shortcut,$uninstallShortcut,$desktopShortcut)) {
        if (!(Test-Path -LiteralPath $link -PathType Leaf)) { throw "Missing shortcut: $link" }
    }
    $shell = New-Object -ComObject WScript.Shell
    $programLink = $shell.CreateShortcut($shortcut)
    $desktopLink = $shell.CreateShortcut($desktopShortcut)
    $removeLink = $shell.CreateShortcut($uninstallShortcut)
    if ($programLink.TargetPath -ne $exe -or $programLink.WorkingDirectory -ne $app -or $desktopLink.TargetPath -ne $exe -or $removeLink.TargetPath -ne (Join-Path $app 'unins000.exe')) { throw 'Shortcut target/working directory mismatch' }
    @{status='PASS'; install_path=$app; start_menu=$group; registered_location_verified=$true; parent_rejected=$true; junction_rejected=$true; shortcut_targets_verified=$true; sibling_preserved=$true; profile_preserved=$true} | ConvertTo-Json | Set-Content (Join-Path $evidence 'install-layout.json')
    # A second copy with the same AppId must be rejected before writing.
    $other = Join-Path $env:RUNNER_TEMP ('wetube-relocate-' + [Guid]::NewGuid().ToString('N') + '\WFS Project\WeTube Desktop')
    Run-Rejected $other 'reject-relocation.log' 'WeTube is already installed elsewhere.'
    Assert-RegisteredLocation
    # Actual same-folder reinstall: reuse the exact verified runtime.
    $upgradeLog = Join-Path $evidence 'upgrade.log'
    Run-Wait $setup.FullName @('/SP-','/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/TASKS=desktopicon',('/LOG=' + (Quote $upgradeLog))) 600
    Assert-RegisteredLocation
    Assert-Retained
    if ((Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -ne $buildSha -or (Get-FileHash -LiteralPath $dll -Algorithm SHA256).Hash.ToLowerInvariant() -ne $sha) { throw 'Upgrade altered verified binary bytes' }
    if (!(Select-String -LiteralPath $upgradeLog -SimpleMatch 'WeTube: reused verified installed libmpv runtime.' -Quiet)) { throw 'Verified runtime reuse was not observed' }
    @{status='PASS'; in_place=$true; relocation_rejected=$true; runtime_reused=$true; registered_location_verified=$true; profile_preserved=$true; sibling_preserved=$true} | ConvertTo-Json | Set-Content (Join-Path $evidence 'upgrade.json')
    # Inno Setup pads fixed-width version-resource strings with trailing spaces.
    # Do not normalize internal characters, case, prefixes or leading whitespace.
    function Normalize-ResourceValue([string]$value) {
        return $value.TrimEnd([char[]]@([char]32, [char]0))
    }
    $brand = 'WeTube Desktop by WFS Project'
    $company = 'WFS Project'
    $vi = [Diagnostics.FileVersionInfo]::GetVersionInfo($exe)
    $si = [Diagnostics.FileVersionInfo]::GetVersionInfo($setup.FullName)
    $raw = [ordered]@{
        exe_product=$vi.ProductName; exe_description=$vi.FileDescription; exe_company=$vi.CompanyName
        setup_product=$si.ProductName; setup_description=$si.FileDescription; setup_company=$si.CompanyName
    }
    $raw | ConvertTo-Json | Set-Content (Join-Path $evidence 'branding-raw.json')
    $norm = [ordered]@{}
    foreach ($key in $raw.Keys) { $norm[$key] = Normalize-ResourceValue $raw[$key] }
    $exeOk = ($norm.exe_product -ceq $brand -and $norm.exe_description -ceq $brand -and $norm.exe_company -ceq $company)
    $setupOk = ($norm.setup_product -ceq $brand -and $norm.setup_description -ceq $brand -and $norm.setup_company -ceq $company)
    $norm.status = if ($exeOk -and $setupOk) { 'PASS' } else { 'FAIL' }
    $norm | ConvertTo-Json | Set-Content (Join-Path $evidence 'branding.json')
    if (!$exeOk) { throw 'Installed executable branding metadata mismatch; see branding-raw.json' }
    if (!$setupOk) { throw 'Installer branding metadata mismatch; see branding-raw.json' }
    $fixture = Join-Path $evidence 'local.ppm'
    $header = [Text.Encoding]::ASCII.GetBytes(('P6' + [char]10 + '160 90' + [char]10 + '255' + [char]10))
    $pixels = [byte[]]::new(160 * 90 * 3)
    for ($i=0; $i -lt $pixels.Length; $i+=3) {
        $pixels[$i] = 210; $pixels[$i+1] = 65; $pixels[$i+2] = 125
    }
    [IO.File]::WriteAllBytes($fixture, [byte[]]($header + $pixels))
    $report = Join-Path $evidence 'renderer.json'
    Run-Wait $exe @('--runtime-self-test',(Quote $fixture),(Quote $report)) 45
    $result = Get-Content $report -Raw | ConvertFrom-Json
    if ($result.status -ne 'PASS' -or !$result.file_loaded -or $result.frame_width -le 0 -or $result.frame_height -le 0) { throw 'Native renderer did not pass' }
    $motion = Join-Path $evidence 'motion.avi'
    python tools/motion_fixture.py $motion
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    $motionReport = Join-Path $evidence 'motion.json'
    Run-Wait $exe @('--runtime-video-test',(Quote $motion),(Quote $motionReport)) 45
    $moving = Get-Content $motionReport -Raw | ConvertFrom-Json
    if ($moving.status -ne 'PASS' -or !$moving.distinct_frames -or !$moving.seek_confirmed) { throw 'Moving video/seek acceptance failed' }
    $gui = Start-Process -FilePath $exe -PassThru
    try {
        $window = [IntPtr]::Zero
        for ($i=0;$i -lt 30;$i++) {
            Start-Sleep -Seconds 1
            $gui.Refresh()
            if ($gui.HasExited) { throw "GUI exited: $($gui.ExitCode)" }
            $window = $gui.MainWindowHandle
            if ($window -ne [IntPtr]::Zero) { break }
        }
        if ($window -eq [IntPtr]::Zero) { throw 'No native window within 30 seconds' }
        if ($gui.MainWindowTitle -notlike '*WeTube Desktop by WFS Project*') { throw 'Native window title branding mismatch' }
        @{status='PASS'; window_handle=$window.ToInt64(); title=$gui.MainWindowTitle; scope='native window created; no interaction or YouTube playback verified'} | ConvertTo-Json | Set-Content (Join-Path $evidence 'gui-startup.json')
        # Optional screenshot evidence of the actual foreground native window.
        # A headless/occluded desktop is NOT TESTED, never substituted by a fixture.
        $shot = [ordered]@{status='NOT TESTED'; scope='actual visible window capture only; not visual acceptance'}
        try {
            Add-Type -AssemblyName System.Drawing
            Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class WetubeWindowEvidence {
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
}
'@
            Start-Sleep -Milliseconds 1200
            $rect = New-Object 'WetubeWindowEvidence+RECT'
            if (![WetubeWindowEvidence]::IsWindowVisible($window) -or [WetubeWindowEvidence]::GetForegroundWindow() -ne $window) { throw 'Native window is not visible and foreground' }
            if (![WetubeWindowEvidence]::GetWindowRect($window, [ref]$rect)) { throw 'Could not read native bounds' }
            $width = $rect.Right - $rect.Left
            $height = $rect.Bottom - $rect.Top
            if ($width -lt 320 -or $height -lt 200 -or $width -gt 7680 -or $height -gt 4320) { throw 'Invalid capture dimensions' }
            $bitmap = [Drawing.Bitmap]::new($width, $height)
            try {
                $graphics = [Drawing.Graphics]::FromImage($bitmap)
                try {
                    $graphics.CopyFromScreen($rect.Left, $rect.Top, 0, 0, $bitmap.Size)
                } finally { $graphics.Dispose() }
                if ([WetubeWindowEvidence]::GetForegroundWindow() -ne $window) { throw 'Foreground changed during capture' }
                $colors = [System.Collections.Generic.HashSet[int]]::new()
                for ($y=0; $y -lt $height; $y += [Math]::Max(1,[int]($height/16))) {
                    for ($x=0; $x -lt $width; $x += [Math]::Max(1,[int]($width/16))) {
                        [void]$colors.Add($bitmap.GetPixel($x,$y).ToArgb())
                    }
                }
                if ($colors.Count -lt 8) { throw 'Capture is uniform or has insufficient visible content' }
                $png = Join-Path $evidence 'native-window.png'
                $bitmap.Save($png, [Drawing.Imaging.ImageFormat]::Png)
                $shot.status = 'CAPTURED'
                $shot.width = $width; $shot.height = $height
                $shot.sha256 = (Get-FileHash -LiteralPath $png -Algorithm SHA256).Hash
            } finally { $bitmap.Dispose() }
        } catch {
            $shot.reason = $_.Exception.Message
        } finally {
            $shot | ConvertTo-Json | Set-Content (Join-Path $evidence 'screenshot.json')
        }

    } finally {
        if (!$gui.HasExited) {
            $null = $gui.CloseMainWindow()
            if (!$gui.WaitForExit(5000)) { Stop-Process -Id $gui.Id -Force }
        }
    }
    @{status='PASS'; installed_exe_sha256=$exeSha; installed_dll_sha256=$sha; installer_sha256=(Get-FileHash $setup.FullName -Algorithm SHA256).Hash} | ConvertTo-Json | Set-Content (Join-Path $evidence 'install.json')
} finally {
    $uninstaller = Join-Path $app 'unins000.exe'
    if (Test-Path $uninstaller -PathType Leaf) {
        Run-Wait $uninstaller @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART',('/LOG=' + (Quote (Join-Path $evidence 'uninstall.log')))) 120
        if ((Test-Path (Join-Path $app 'wetube.exe')) -or (Test-Path (Join-Path $app 'libmpv-2.dll'))) { throw 'Uninstall left app binaries' }
        Assert-Retained
        if ((Test-Path -LiteralPath $reg) -or (Test-Path -LiteralPath (Join-Path $group 'WeTube Desktop.lnk')) -or (Test-Path -LiteralPath (Join-Path $group 'Uninstall WeTube Desktop.lnk')) -or (Test-Path -LiteralPath (Join-Path ([Environment]::GetFolderPath([Environment+SpecialFolder]::DesktopDirectory)) 'WeTube Desktop.lnk'))) { throw 'Uninstall left registration or application shortcuts' }
        @{status='PASS'; app_binaries_removed=$true; sibling_preserved=$true; profile_preserved=$true; shortcuts_removed=$true} | ConvertTo-Json | Set-Content (Join-Path $evidence 'uninstall.json')
    }
    if (Test-Path $env:WETUBE_NATIVE_DATA_DIR) { Remove-Item -LiteralPath $env:WETUBE_NATIVE_DATA_DIR -Recurse -Force }
    # Remove only the test-created unique sibling; never the WFS Project parent.
    if (Test-Path -LiteralPath $sibling) { Remove-Item -LiteralPath $sibling -Recurse -Force }
}
