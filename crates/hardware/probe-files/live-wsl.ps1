
$ErrorActionPreference = 'SilentlyContinue'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$t = [char]9
$nl = [char]10
$out = [Console]::Out
# The run's first block, printed before anything slow: an empty Windows side, which only sets the run's start.
try { $out.Write("@@winend$nl"); $out.Flush() } catch { exit }
# The parts that hardly change are asked in the background, the system's and the storage's each on a
# runspace of a pool of their own, so a query that hangs costs only its own figures: each reading carries the
# last answers, and an asking still out is not asked again.
$pool = [RunspaceFactory]::CreateRunspacePool(1, 2)
$pool.Open()
function NewAsking($script) { @{ script = $script; ps = $null; done = $null; answer = @() } }
function Ask($asking) {
  if ($asking.ps) { return }
  $asking.ps = [PowerShell]::Create()
  $asking.ps.RunspacePool = $pool
  [void]$asking.ps.AddScript($asking.script)
  $asking.done = $asking.ps.BeginInvoke()
}
function Take($asking) {
  if (-not $asking.ps -or -not $asking.done.IsCompleted) { return }
  try { $asking.answer = @($asking.ps.EndInvoke($asking.done)) } catch {}
  $asking.ps.Dispose()
  $asking.ps = $null
}
# The edition, the boot time and the memory's size, the CPU's model, and the page file as the swap.
$system = NewAsking @'
$ErrorActionPreference = 'SilentlyContinue'
$t = [char]9
$found = New-Object Collections.Generic.List[string]
$os = Get-CimInstance Win32_OperatingSystem
if ($os) { $found.Add("os$t$($os.Caption)$t$($os.BuildNumber)$t$($os.Version)") }
$cpu = @(Get-CimInstance Win32_Processor)
if ($cpu.Count -gt 0) { $found.Add("model$t$($cpu[0].Name.Trim())$t$(($cpu | Measure-Object NumberOfCores -Sum).Sum)$t$(($cpu | Measure-Object NumberOfLogicalProcessors -Sum).Sum)") }
$page = @(Get-CimInstance Win32_PageFileUsage)
if ($page.Count -gt 0) { $found.Add("swap$t$(($page | Measure-Object AllocatedBaseSize -Sum).Sum)$t$(($page | Measure-Object CurrentUsage -Sum).Sum)") }
[pscustomobject]@{ lines = $found.ToArray(); boot = $(if ($os) { $os.LastBootUpTime }); totalKb = $(if ($os) { $os.TotalVisibleMemorySize }) }
'@
# Each physical disk, and the lettered volumes on it.
$storage = NewAsking @'
$ErrorActionPreference = 'SilentlyContinue'
$t = [char]9
foreach ($d in Get-PhysicalDisk) { "disk$t$($d.DeviceId)$t$($d.FriendlyName)$t$($d.MediaType)$t$($d.BusType)$t$($d.Size)" }
foreach ($p in Get-Partition) {
  if (-not $p.DriveLetter -or $p.DriveLetter -eq [char]0) { continue }
  $v = Get-Volume -DriveLetter $p.DriveLetter
  if ($v -and $v.Size -gt 0) { "vol$t$($p.DiskNumber)$t$($p.DriveLetter):$t$($v.FileSystem)$t$($v.Size)$t$($v.SizeRemaining)" }
}
'@
Ask $system
Ask $storage

$proc = New-Object Diagnostics.PerformanceCounterCategory 'Processor Information'
$meter = $null
if ([Diagnostics.PerformanceCounterCategory]::Exists('Energy Meter')) { $meter = New-Object Diagnostics.PerformanceCounterCategory 'Energy Meter' }
$avail = New-Object Diagnostics.PerformanceCounter('Memory', 'Available KBytes')
function Sample($cat) { if ($cat) { $cat.ReadCategory() } else { $null } }
function Cooked($old, $new, $counter, $instance) {
  if ($null -eq $old -or $null -eq $new) { return $null }
  $a = $old[$counter]; $b = $new[$counter]
  if ($null -eq $a -or $null -eq $b) { return $null }
  $x = $a[$instance]; $y = $b[$instance]
  if ($null -eq $x -or $null -eq $y) { return $null }
  [Diagnostics.CounterSample]::Calculate($x.Sample, $y.Sample)
}
$lastProc = Sample $proc
$lastMeter = Sample $meter
$threads = @()
foreach ($n in $lastProc['% processor utility'].Keys) {
  if ($n -match '^(\d+),(\d+)$') { $threads += [pscustomobject]@{ name = $n; order = [int]$Matches[1] * 1024 + [int]$Matches[2] } }
}
$threads = @($threads | Sort-Object order | ForEach-Object { $_.name })
$lib = Join-Path $env:ProgramData 'bmo\lhm\LibreHardwareMonitorLib.dll'
$pc = $null
$library = 'missing'
if (Test-Path $lib) {
  try {
    Add-Type -Path $lib
    $pc = New-Object LibreHardwareMonitor.Hardware.Computer
    $pc.IsCpuEnabled = $true; $pc.IsMotherboardEnabled = $true; $pc.IsStorageEnabled = $true
    $pc.Open()
    $library = 'ok'
  } catch { $library = "failed$t$($_.Exception.Message)"; $pc = $null }
}
function Walk($h, $lines) {
  $h.Update()
  $type = [string]$h.HardwareType
  $name = if ($type -eq 'Storage') { 'disk' + $h.Identifier.ToString().Split('/')[-1] } else { $type + ':' + $h.Name }
  foreach ($s in $h.Sensors) {
    if ($null -eq $s.Value) { continue }
    $kind = [string]$s.SensorType
    if ($kind -eq 'Temperature') { $lines.Add("temp$t$name$t$($s.Name)$t$($s.Value)") }
    elseif ($kind -eq 'Fan') { $lines.Add("fan$t$name$t$($s.Name)$t$($s.Value)") }
    elseif ($kind -eq 'Power' -and $type -eq 'Cpu' -and $s.Name -eq 'Package') { $lines.Add("cpupower$t$($s.Value)") }
  }
  foreach ($sub in $h.SubHardware) { Walk $sub $lines }
}
$drives = @()
$boot = $null
$totalKb = $null
$k = 0
$next = [DateTime]::UtcNow
while ($true) {
  if ($k % 30 -eq 0) {
    Ask $system
    Ask $storage
    # The run's first reading waits up to ten seconds for the answers, so a run starts with them where they come.
    if ($k -eq 0) {
      $waited = [Diagnostics.Stopwatch]::StartNew()
      foreach ($one in $system, $storage) {
        $left = 10000 - $waited.ElapsedMilliseconds
        if ($one.ps -and $left -gt 0) { [void]$one.done.AsyncWaitHandle.WaitOne([int]$left) }
      }
    }
  }
  $k++
  $next = $next.AddMilliseconds(1000)
  $wait = ($next - [DateTime]::UtcNow).TotalMilliseconds
  if ($wait -gt 0) { Start-Sleep -Milliseconds $wait } else { $next = [DateTime]::UtcNow }
  $nowProc = Sample $proc
  $nowMeter = Sample $meter
  Take $system
  Take $storage
  $known = $system.answer | Select-Object -Last 1
  if ($known) { $boot = $known.boot; $totalKb = $known.totalKb }
  $lines = New-Object Collections.Generic.List[string]
  
  if ($known) { foreach ($one in $known.lines) { $lines.Add([string]$one) } }
  foreach ($one in $storage.answer) { $lines.Add([string]$one) }
  if ($totalKb) { $lines.Add("mem$t$totalKb$t$($avail.RawValue)") }
  if ($boot) { $lines.Add("uptime$t$([int]((Get-Date) - $boot).TotalSeconds)") }
  $lines.Add("total$t$(Cooked $lastProc $nowProc '% processor utility' '_Total')")
  $watts = Cooked $lastMeter $nowMeter 'power' 'rapl_package0_pkg'
  if ($null -ne $watts) { $lines.Add("power$t$($watts / 1000)") }
  $index = 0
  foreach ($n in $threads) {
    $use = Cooked $lastProc $nowProc '% processor utility' $n
    $freq = Cooked $lastProc $nowProc 'processor frequency' $n
    $perf = Cooked $lastProc $nowProc '% processor performance' $n
    $lines.Add("cpu$t$index$t$use$t$($freq * $perf / 100)")
    $index++
  }
  $lastProc = $nowProc
  $lastMeter = $nowMeter
  $lines.Add("lhm$t$library")
  # Reading a drive's sensors opens the drive, so the disks' are read every thirty readings and carried between.
  if ($pc) {
    if ($k % 30 -eq 1) { $drives = New-Object Collections.Generic.List[string] }
    foreach ($h in $pc.Hardware) {
      if ([string]$h.HardwareType -ne 'Storage') { Walk $h $lines } elseif ($k % 30 -eq 1) { Walk $h $drives }
    }
    foreach ($one in $drives) { $lines.Add($one) }
  }
  $lines.Add('@@winend')
  try { $out.Write(($lines -join $nl) + $nl); $out.Flush() } catch { break }
}
if ($pc) { $pc.Close() }
# A query that never answered still holds its runspace, and the run ends whatever is under way.
[Environment]::Exit(0)
