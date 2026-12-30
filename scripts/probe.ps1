param(
    [ValidateSet('baseline','eco','capture','dock','dock-eco')][string]$Mode = 'capture',
    [ValidateRange(2,86400)][int]$Samples = 20,
    [switch]$Idle,
    [switch]$Snapshot
)
$ErrorActionPreference = 'Stop'
if (Get-Process glasshell -ErrorAction SilentlyContinue) { throw 'Close glasshell first' }
$root = Split-Path $PSScriptRoot
$log = "$root\target\probe-$Mode"
$arguments = @("--$Mode")
if ($Snapshot) { $arguments += '--snapshot' }
$p = Start-Process "$root\target\release\glasshell.exe" -WorkingDirectory $root -ArgumentList $arguments -PassThru -WindowStyle Hidden -RedirectStandardOutput "$log.out" -RedirectStandardError "$log.err"
try {
    Start-Sleep -Milliseconds 750
    if ($p.HasExited) { throw 'glasshell exited at startup' }
    $limit = if ($Mode -like 'dock*') { 200 } else { 90 }
    if ($Mode -like 'dock*' -and @(Get-Process glasshell).Count -lt 2) { throw 'Missing watchdog' }
    & "$PSScriptRoot\measure.ps1" -LimitMB $limit -Samples $Samples -Idle:$Idle |
        Tee-Object -FilePath "$log.txt"
} finally {
    if (!$p.HasExited) {
        if (!$p.CloseMainWindow() -or !$p.WaitForExit(2000)) { $p.Kill(); $p.WaitForExit() }
    }
    Get-Content "$log.out","$log.err" -Encoding UTF8
}
if ((Get-Item "$log.err").Length) { throw "See $log.err" }
if ($Mode -in 'capture','dock' -and !(Select-String -Path "$log.out" -Pattern '^Live frames: [1-9]')) {
    throw 'No live frame confirmed'
}
