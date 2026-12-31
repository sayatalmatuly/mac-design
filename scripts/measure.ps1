param(
    [ValidateRange(1,200)][int]$LimitMB = 200,
    [ValidateRange(2,86400)][int]$Samples = 30,
    [switch]$Idle,
    [switch]$SelfTest
)
$ErrorActionPreference = 'Stop'

function Test-MemoryLimit([long[]]$Bytes, [int]$Limit) {
    return ($Bytes | Measure-Object -Sum).Sum -le $Limit * 1000000
}

if ($SelfTest) {
    foreach ($limit in 90, 200, 300) {
        if (!(Test-MemoryLimit @(40000000, ($limit * 1000000 - 40000000)) $limit)) { throw 'Rejected boundary' }
        if (Test-MemoryLimit @(40000000, ($limit * 1000000 - 39999999)) $limit) { throw 'Missed combined overflow' }
    }
    'Limits OK'
    exit 0
}

$processes = @(Get-Process -Name glasshell,glasshell-watchdog -ErrorAction SilentlyContinue)
if (!$processes.Count) { throw 'Start glasshell first' }
$ids = $processes.Id
$processes | Where-Object MainWindowTitle | ForEach-Object { $_.MainWindowTitle }
$paths = @('ID Process','Working Set - Private','Private Bytes','% Processor Time') |
    ForEach-Object { "\Process(glasshell*)\$_" }
$paths += '\GPU Process Memory(*)\Dedicated Usage','\GPU Process Memory(*)\Shared Usage'
$peak = [long[]]@(0,0,0,0)
$count = 0
Get-Counter -Counter $paths -SampleInterval 1 -MaxSamples $Samples | ForEach-Object {
    $rows = $_.CounterSamples
    $instances = @($rows | Where-Object { $_.Path.EndsWith('\id process') })
    if ($instances.Count -ne $ids.Count -or ($instances | Where-Object { $_.RawValue -notin $ids })) {
        throw 'Process set changed during measurement'
    }
    $ws = @($rows | Where-Object { $_.Path.EndsWith('\working set - private') })
    $private = @($rows | Where-Object { $_.Path.EndsWith('\private bytes') })
    $cpu = @($rows | Where-Object { $_.Path.EndsWith('\% processor time') })
    $gpu = @($rows | Where-Object { $_.InstanceName -match '^pid_(\d+)_' -and [int]$Matches[1] -in $ids })
    if ($ws.Count -ne $ids.Count -or $private.Count -ne $ids.Count -or $cpu.Count -ne $ids.Count) {
        throw 'Incomplete process counters'
    }
    $dedicated = @($gpu | Where-Object { $_.Path.EndsWith('\dedicated usage') })
    $shared = @($gpu | Where-Object { $_.Path.EndsWith('\shared usage') })
    if (!$dedicated.Count -or !$shared.Count) { throw 'GPU counters unavailable for glasshell' }
    $i = 0
    foreach ($group in $ws,$private,$dedicated,$shared) {
        $sum = ($group | Measure-Object -Property RawValue -Sum).Sum
        $peak[$i] = [Math]::Max($peak[$i], [long]$sum)
        $i++
    }
    if (!(Test-MemoryLimit $ws.RawValue $LimitMB)) {
        throw "Private working set $($peak[0]) bytes exceeds $LimitMB MB"
    }
    if (!(Test-MemoryLimit $dedicated.RawValue 300)) {
        throw "Dedicated GPU memory $($peak[2]) bytes exceeds 300 MB"
    }
    $ticks = ($cpu | Measure-Object -Property RawValue -Sum).Sum
    $time = $cpu[0].SecondValue
    if (!$count) { $start = $time; $initial = $ticks }
    $count++
}
if ($count -ne $Samples -or $time -le $start) { throw 'Incomplete sampling interval' }
$percent = 100 * ($ticks - $initial) / ($time - $start)
"PID $ids | $count samples | decimal MB | one-core CPU {0:F3}%" -f $percent
'Peak private WS {0:F3} | private bytes {1:F3} | GPU dedicated {2:F3} | GPU shared {3:F3}' -f (
    $peak[0]/1e6), ($peak[1]/1e6), ($peak[2]/1e6), ($peak[3]/1e6)
if ($Idle -and $percent -gt 1) { throw 'Idle CPU must not exceed 1% of one core' }
