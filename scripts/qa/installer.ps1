# Test the actual setup and uninstaller under target/qa. Never launch VRCue.
# Use a Windows test account without an existing VRCue installation or shortcuts.
$ErrorActionPreference = 'Stop'
if (!(Test-Path -LiteralPath 'scripts/release/VRCue.iss')) { throw 'Run from the repository root' }
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\app.vrcue.desktop_is1'
if (Test-Path -LiteralPath $key) { throw 'Existing installation, test skipped' }
$shortcuts = @('Programs','Desktop') | ForEach-Object {Join-Path ([Environment]::GetFolderPath($_)) 'VRCue.lnk'}
foreach ($file in $shortcuts) {
    if (Test-Path -LiteralPath $file) { throw "Shortcut already exists $file" }
}

$version = (Get-Content -LiteralPath 'apps/desktop/src-tauri/tauri.conf.json' -Raw | ConvertFrom-Json).version
$setup = (Resolve-Path -LiteralPath "out/VRCue-$version-windows-x64-setup.exe").Path
$zip = (Resolve-Path -LiteralPath "out/VRCue-$version-windows-x64.zip").Path
foreach ($file in @($setup, $zip)) {
    if ((Get-FileHash -LiteralPath $file).Hash -ne (Get-Content -LiteralPath "$file.sha256").Split(' ')[0]) {
        throw "Bad checksum for $file"
    }
}
$testBase = (New-Item -ItemType Directory -Force -Path 'target/qa').FullName
$trial = (New-Item -ItemType Directory -Path (Join-Path $testBase ('installer-'+[guid]::NewGuid().ToString('N').Substring(0,8)))).FullName
$dest = Join-Path $trial 'VRCue 测试'
$uninstall = Join-Path $dest 'unins000.exe'
Write-Output "Testing $trial"

function Invoke-TrialSetup([string]$Label,[bool]$AutoDir=$false,[bool]$Blocked=$false) {
    $log = Join-Path $trial ($Label+'.log')
    $params = @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/SP-','/LANG=zh','/TASKS=desktopicon',('/LOG="'+$log+'"'))
    if ($AutoDir) {
        if ((Get-ItemProperty -LiteralPath $key).InstallLocation.TrimEnd('\') -ne $dest) {
            throw 'Unexpected previous installation'
        }
    } else {
        $params += '/DIR="'+$dest+'"'
    }
    $process = Start-Process -FilePath $setup -WindowStyle Hidden -ArgumentList $params -Wait -PassThru
    if ($Blocked) {
        if ($process.ExitCode -eq 0 -or !(Select-String -LiteralPath $log -SimpleMatch 'PrepareToInstall failed')) { throw "Should have blocked $Label" }
        Write-Output "Blocked $Label"
        return
    }
    if ($process.ExitCode -ne 0) { Get-Content -LiteralPath $log -Tail 15; throw "$Label failed with $($process.ExitCode)" }
    $app = Get-ItemProperty -LiteralPath $key
    if ($app.InstallLocation.TrimEnd('\') -ne $dest -or $app.DisplayVersion -ne $version -or $app.UninstallString -ne ('"'+$uninstall+'"')) { throw 'Wrong registration' }
    $shell = New-Object -ComObject WScript.Shell
    foreach ($file in $shortcuts) {
        if ($shell.CreateShortcut($file).TargetPath -ne (Join-Path $dest 'VRCue.exe')) { throw "Wrong shortcut $file" }
    }
    $manifest = Join-Path $dest 'Checksums.sha256'
    $list = Get-Content -LiteralPath $manifest -Encoding UTF8
    $expected = Get-Content -LiteralPath 'scripts/release/portable-files.txt' -Encoding UTF8
    if ($list.Count -ne $expected.Count - 1) { throw 'Incorrect file count' }
    foreach ($row in $list) {
        $hash,$name = $row -split '  ',2
        if ($name -notin $expected) { throw "Unexpected file $name" }
        if ((Get-FileHash -LiteralPath (Join-Path $dest $name)).Hash -ne $hash) { throw "Bad installed file $name" }
    }
    Write-Output "OK $Label - registration, shortcuts and all file digests"
}
function Assert-TrialData {
    foreach ($sub in @('Data','Cache','Logs','Runtime','Exports')) {
        if ((Get-Content -LiteralPath (Join-Path $dest "$sub\fixture\sentinel")) -ne $sub) { throw "Lost $sub" }
    }
}
function Invoke-TrialUninstall {
    if (!(Test-Path -LiteralPath $key)) { return }
    $registered = (Get-ItemProperty -LiteralPath $key).UninstallString
    if ($registered -ne ('"'+$uninstall+'"') -or !$uninstall.StartsWith($trial+'\')) { throw 'Unsafe uninstall target' }
    $process = Start-Process -FilePath $uninstall -WindowStyle Hidden -ArgumentList @('/VERYSILENT','/NORESTART','/SUPPRESSMSGBOXES',('/LOG="'+$trial+'\uninstall.log"')) -PassThru -Wait
    if ($process.ExitCode -ne 0) { throw "Uninstall failed $($process.ExitCode)" }
    foreach ($item in @($key,$uninstall,(Join-Path $dest 'VRCue.exe')) + $shortcuts) {
        if (Test-Path -LiteralPath $item) { throw "Not removed $item" }
    }
    Write-Output 'OK uninstall removed registration, shortcuts and binaries'
}

try {
    [void](New-Item -ItemType Directory -Path $dest)
    $foreign = Join-Path $dest 'foreign.txt'
    Set-Content -LiteralPath $foreign -Value 'unrelated'
    Invoke-TrialSetup unrelated $false $true
    if ((Get-Content -LiteralPath $foreign) -ne 'unrelated') { throw 'Unrelated file changed' }
    Remove-Item -LiteralPath $foreign
    Invoke-TrialSetup fresh
    foreach ($sub in @('Data','Cache','Logs','Runtime','Exports')) {
        [void](New-Item -ItemType Directory -Path (Join-Path $dest "$sub\fixture") -Force)
        Set-Content -LiteralPath (Join-Path $dest "$sub\fixture\sentinel") -Value $sub
    }
    $lock = [IO.File]::Open((Join-Path $dest 'Tools\VRCueHost.exe'), 'Open', 'Read', 'Read')
    try { Invoke-TrialSetup locked $true $true } finally { $lock.Dispose() }
    Set-Content -LiteralPath (Join-Path $dest 'Readme.txt') -Value 'previous version'
    Invoke-TrialSetup overlay $true
    Assert-TrialData
    Invoke-TrialUninstall
    Assert-TrialData
    Write-Output 'OK kept data in silent uninstall'
    Invoke-TrialSetup reinstall
    Assert-TrialData
} finally {
    Invoke-TrialUninstall
}
Assert-TrialData
Write-Output 'All installer smoke checks passed'
