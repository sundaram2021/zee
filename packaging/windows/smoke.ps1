# Run only in a disposable Windows account, after cargo build --release.
param(
    [string] $PreviousExe,
    [Parameter(Mandatory)][string] $CurrentExe,
    [string] $Compiler = 'iscc.exe'
)

$ErrorActionPreference = 'Stop'
$app = Join-Path $env:LOCALAPPDATA 'Programs\Zee'
$exe = Join-Path $app 'Zee.exe'
$marker = Join-Path $app '.zee-managed'
$desktop = Join-Path ([Environment]::GetFolderPath('DesktopDirectory')) 'Zee.lnk'
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'Zee.lnk'
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Zee.Native_is1'
foreach ($path in $app, $desktop, $menu, $key) {
    if (Test-Path $path) { throw "Already exists: $path" }
}
$work = New-Item -Type Directory (Join-Path $env:TEMP ([guid]::NewGuid()))
$oldData = $env:ZEE_DATA
$env:ZEE_DATA = New-Item -Type Directory (Join-Path $work 'data')
$sentinel = Join-Path $env:ZEE_DATA 'user.txt'

function Build($source, $version) {
    & $Compiler /Q "/DSourceExe=$(Resolve-Path $source)" "/DAppVersion=$version" "/O$work" "$PSScriptRoot\zee.iss"
    if ($LASTEXITCODE) { throw "Compiler failed: $LASTEXITCODE" }
    return Join-Path $work "Zee-$version-windows-x64-setup.exe"
}

function Run-Setup($file, [bool] $success) {
    $process = Start-Process $file '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -Wait -PassThru
    if (($process.ExitCode -eq 0) -ne $success) { throw "$file exit $($process.ExitCode)" }
}

function Check-Install($source, $version) {
    if ((Get-FileHash $exe).Hash -ne (Get-FileHash $source).Hash) { throw 'Wrong executable' }
    if ([IO.File]::ReadAllText($marker, [Text.Encoding]::ASCII) -cne ("zee-v1" + [char]10)) { throw 'Wrong marker' }
    if ((Get-ItemProperty $key).DisplayVersion -ne $version) { throw 'Wrong installed version' }
    foreach ($link in $desktop, $menu) {
        if ((New-Object -ComObject WScript.Shell).CreateShortcut($link).TargetPath -ne $exe) { throw "Bad shortcut $link" }
    }
    if ((Get-Content $sentinel) -ne 'keep') { throw 'Lost data' }
}

try {
    if (!$PreviousExe) {
        $PreviousExe = Join-Path $work 'previous.exe'
        $stub = Join-Path $work 'prior.rs'
        Set-Content $stub 'fn main() {}' -Encoding Ascii
        & rustc $stub -o $PreviousExe
        if ($LASTEXITCODE) { throw 'Could not build prior test executable' }
    }
    $previous = Build $PreviousExe '1.0.0'
    $current = Build $CurrentExe '1.1.0'
    Set-Content $sentinel 'keep'
    foreach ($link in $desktop, $menu) {
        Set-Content $link 'unrelated'
        Run-Setup $previous $false
        if ((Get-Content $link) -ne 'unrelated' -or (Test-Path $app)) { throw "Collision: $link" }
        Remove-Item $link
    }
    Write-Host 'PASS fresh shortcut collisions refused'
    New-Item -Type Directory $app | Out-Null
    $journal = "$marker.pending"
    Set-Content $journal 'recover'
    Run-Setup $previous $false
    if ((Get-Content $journal) -ne 'recover' -or (Test-Path $exe)) { throw 'Changed pending directory' }
    Remove-Item $journal
    Set-Content $exe 'portable'
    Run-Setup $previous $false
    if ((Get-Content $exe) -ne 'portable') { throw 'Overwrote portable copy' }
    Remove-Item $exe
    [IO.Directory]::Delete($app)
    Write-Host 'PASS portable copy refused'

    Run-Setup $previous $true
    Check-Install $PreviousExe '1.0.0'
    Write-Host 'PASS clean install, marker, registration and shortcuts'
    function Refuse-Busy {
        Run-Setup $current $false
        Run-Setup (Join-Path $app 'unins000.exe') $false
        Check-Install $PreviousExe '1.0.0'
    }
    Set-Content $journal 'recover'
    Refuse-Busy
    if ((Get-Content $journal) -ne 'recover') { throw 'Changed pending journal' }
    Remove-Item $journal
    $target = New-Item -ItemType Directory (Join-Path $work 'journal-target')
    New-Item -ItemType Junction -Path $journal -Target $target.FullName | Out-Null
    [IO.Directory]::Delete($target.FullName)
    Refuse-Busy
    [IO.Directory]::Delete($journal)
    $busy = [IO.File]::Open($marker, 'Open', 'Read', 'ReadWrite, Delete')
    try {
        $busy.Lock(0x40000000, 1)
        Refuse-Busy
    } finally { $busy.Dispose() }
    Write-Host 'PASS pending recovery, dangling junction and concurrent update refused'
    [IO.File]::WriteAllBytes($marker, [Text.Encoding]::ASCII.GetBytes('zee-v1'))
    Run-Setup $current $false
    if ((Get-FileHash $exe).Hash -ne (Get-FileHash $PreviousExe).Hash) { throw 'Replaced unmanaged binary' }
    [IO.File]::WriteAllBytes($marker, [Text.Encoding]::ASCII.GetBytes("zee-v1" + [char]10))
    Write-Host 'PASS invalid marker refused'
    $digest = "$marker.sha256"
    $hash = (Get-FileHash $exe).Hash.ToLowerInvariant()
    if ([IO.File]::ReadAllBytes($digest).Length -ne 65 -or [IO.File]::ReadAllText($digest) -cne ($hash + [char]10)) { throw 'Wrong EXE hash' }
    foreach ($path in $exe, $digest, (Join-Path $app 'LICENSE'), $desktop, $menu) {
        $bytes = [IO.File]::ReadAllBytes($path)
        try {
            Set-Content $path 'replacement'
            Run-Setup $current $false
            Run-Setup (Join-Path $app 'unins000.exe') $false
            if ((Get-Content $path) -ne 'replacement') { throw "Overwrote $path" }
        } finally {
            [IO.File]::WriteAllBytes($path, $bytes)
        }
        Check-Install $PreviousExe '1.0.0'
    }
    Write-Host 'PASS upgrade and uninstall refused changed files and shortcuts'
    $ownership = 'HKCU:\Software\Zee.Native\Ownership'
    foreach ($name in 'DesktopPath', 'MenuPath') {
        $original = Get-ItemPropertyValue $ownership $name
        try {
            Set-ItemProperty $ownership $name (Join-Path $work 'redirected.lnk')
            Run-Setup $current $false
            Run-Setup (Join-Path $app 'unins000.exe') $false
            Check-Install $PreviousExe '1.0.0'
        } finally {
            Set-ItemProperty $ownership $name $original
        }
    }
    Write-Host 'PASS upgrade and uninstall refused shortcut path mismatches'
    $lock = [IO.File]::OpenRead($exe)
    try { Run-Setup $current $false } finally { $lock.Dispose() }
    Check-Install $PreviousExe '1.0.0'
    Write-Host 'PASS locked upgrade left previous install intact'

    Run-Setup $current $true
    Check-Install $CurrentExe '1.1.0'
    Write-Host 'PASS upgrade retry, binary replacement and data preservation'
    Start-Process $desktop
    for ($i = 0; $i -lt 100; $i++) {
        Start-Sleep -Milliseconds 200
        $window = Get-Process Zee -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe -and $_.MainWindowHandle -and $_.MainWindowTitle -like '*Zee*' }
        if ($window) { break }
    }
    Start-Sleep -Seconds 2
    if (!$window -or $window.HasExited -or !$window.Responding) { throw 'No responsive Zee window' }
    Write-Host "PASS desktop launch: $($window.MainWindowTitle)"
    if (!$window.CloseMainWindow() -or !$window.WaitForExit(10000)) { throw 'Zee did not close' }

    Run-Setup (Join-Path $app 'unins000.exe') $true
    foreach ($path in $exe, $marker, $digest, $desktop, $menu, $key, $ownership, $app) {
        if (Test-Path $path) { throw "Not removed: $path" }
    }
    if ((Get-Content $sentinel) -ne 'keep') { throw 'Uninstaller removed data' }
    Write-Host 'PASS uninstall preserved data'
} finally {
    $env:ZEE_DATA = $oldData
    Remove-Item -Recurse -Force $work
}
