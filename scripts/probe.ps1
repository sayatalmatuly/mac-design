param(
    [ValidateSet('baseline','eco','capture','dock','dock-eco')][string]$Mode = 'capture',
    [ValidateRange(2,86400)][int]$Samples = 20,
    [switch]$Idle,
    [switch]$Controls,
    [switch]$Search,
    [switch]$Settings,
    [switch]$Snapshot
)
$ErrorActionPreference = 'Stop'
if (Get-Process glasshell -ErrorAction SilentlyContinue) { throw 'Close glasshell first' }
$root = Split-Path $PSScriptRoot
$log = "$root\target\probe-$Mode"
$arguments = @("--$Mode")
if ($Snapshot) { $arguments += '--snapshot' }
if (($Search -and $Controls) -or ($Settings -and ($Search -or $Controls))) { throw 'Measure one panel at a time' }
$panel = if ($Settings) { 'Settings' } elseif ($Search) { 'Search' } elseif ($Controls) { 'Controls' }
if ($panel) {
    if ($Mode -notlike 'dock*') { throw 'Panels require dock or dock-eco' }
    $arguments += "--$($panel.ToLowerInvariant())"
    $log += "-$($panel.ToLowerInvariant())"
}
$p = Start-Process "$root\target\release\glasshell.exe" -WorkingDirectory $root -ArgumentList $arguments -PassThru -WindowStyle Hidden -RedirectStandardOutput "$log.out" -RedirectStandardError "$log.err"
try {
    $ready = if ($panel) { "^$panel ready:" } elseif ($Mode -eq 'baseline') { '^Baseline' } else { '^(Capture|Eco)$' }
    for ($i = 0; $i -lt 100 -and !$p.HasExited; $i++) {
        if (Select-String -Path "$log.out" -Pattern $ready) { break }
        Start-Sleep -Milliseconds 100
    }
    if ($p.HasExited -or $i -eq 100) { throw 'glasshell did not finish startup' }
    $limit = if ($Mode -like 'dock*') { 200 } else { 90 }
    if ($Mode -like 'dock*' -and @(Get-Process glasshell).Count -lt 2) { throw 'Missing watchdog' }
    & "$PSScriptRoot\measure.ps1" -LimitMB $limit -Samples $Samples -Idle:$Idle |
        Tee-Object -FilePath "$log.txt"
    if ($p.HasExited) { throw 'glasshell exited during measurement' }
    $unexpected = if ($panel) { "^$panel closed" } else { '^(Controls|Search|Settings) ready:' }
    if (Select-String -Path "$log.out" -Pattern $unexpected) {
        throw 'Panel visibility changed during measurement'
    }
} finally {
    if (!$p.HasExited) {
        if ($Mode -like 'dock*') {
            Start-Process "$root\target\release\glasshell.exe" -ArgumentList '--restore' -WindowStyle Hidden -Wait
        } else { $null = $p.CloseMainWindow() }
        if (!$p.WaitForExit(4000)) { $p.Kill(); $p.WaitForExit(); throw 'glasshell did not exit normally' }
    }
    Get-Content "$log.out","$log.err" -Encoding UTF8
}
if ((Get-Item "$log.err").Length) { throw "See $log.err" }
if ($Mode -in 'capture','dock' -and !(Select-String -Path "$log.out" -Pattern '^Live frames: [1-9]')) {
    throw 'No live frame confirmed'
}
if ($panel -and !$Settings -and $Mode -eq 'dock' -and !(Select-String -Path "$log.out" -Pattern "^$panel live frames: [1-9]")) {
    throw "No live frame confirmed for $panel"
}
