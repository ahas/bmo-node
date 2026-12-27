# The port the run takes its reader's beats on, none where it is sent none.
param($port)

$ErrorActionPreference = 'SilentlyContinue'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$t = [char]9
$nl = [char]10
$out = [Console]::Out
# The beats come over a channel the reader's login forwards to this port, listened on before the first block, at
# whose coming the reader connects.
$door = $null
if ($port) {
  $door = New-Object Net.Sockets.TcpListener([Net.IPAddress]::Loopback, $port)
  try { $door.Start() } catch { [Console]::Error.WriteLine("the probe could not listen on port ${port}: $($_.Exception.Message)"); [Environment]::Exit(1) }
}
# The run's first block, printed before anything slow: it only sets the run's start.
$clock = [Diagnostics.Stopwatch]::StartNew()
try { $out.Write("@@windows$nl@@host$nl$env:COMPUTERNAME$nl@@uptime$nl$($clock.Elapsed.TotalSeconds)$nl@@end$nl"); $out.Flush() } catch { [Environment]::Exit(0) }
# Below a game's priority.
[Diagnostics.Process]::GetCurrentProcess().PriorityClass = 'BelowNormal'
# The run ends where its reader's beats stop for twenty seconds or their channel closes, whatever the rest waits on.
$watch = [PowerShell]::Create()
[void]$watch.AddScript(@'
param($door)
$why = "the reader's beats did not reach the probe within twenty seconds"
try {
  $came = $door.AcceptTcpClientAsync()
  if ($came.Wait(20000)) {
    $door.Stop()
    $beats = $came.Result.GetStream()
    $beats.ReadTimeout = 20000
    $beat = New-Object byte[] 64
    while ($beats.Read($beat, 0, 64) -gt 0) {}
    $why = 'the reader let go of the probe'
  }
} catch {}
[Console]::Error.WriteLine($why)
[Diagnostics.Process]::GetCurrentProcess().Kill()
'@).AddArgument($door)
[void]$watch.BeginInvoke()
# One run reads a computer: the holder of this lock. Another waits for it half a minute.
$lock = $null
$why = 'another run has not let go of this computer for 30 seconds'
$waiting = [Diagnostics.Stopwatch]::StartNew()
while (-not $lock -and $waiting.Elapsed.TotalSeconds -lt 30) {
  $mutex = $null
  try {
    $mutex = [Threading.Mutex]::new($false, 'Global\bmo-hardware-probe')
    if ($mutex.WaitOne(1000)) { $lock = $mutex }
  } catch [Threading.AbandonedMutexException] { $lock = $mutex }
  catch { $why = "the hardware probe's lock could not be taken: $($_.Exception.Message)"; Start-Sleep -Seconds 1 }
}
if (-not $lock) {
  [Console]::Error.WriteLine($why)
  [Environment]::Exit(1)
}
# The parts that hardly change are asked in the background, the system's and the storage's each on a
# runspace of a pool of their own, so a query that hangs costs only its own figures: each reading carries the
# last answers, and an asking still out is not asked again.
$pool = [RunspaceFactory]::CreateRunspacePool(1, 6)
$pool.Open()
function NewAsking($script, $name) { @{ script = $script; ps = $null; done = $null; answer = @(); name = $name; began = $null; letters = $null; rest = $null; due = $false } }
# What reads the drives is left alone for six hours once it has not answered for twenty seconds, or until the
# drive letters change. A note in the temporary folder carries that to the next run.
function Note($asking) { Join-Path ([IO.Path]::GetTempPath()) "bmo-hardware-probe-$($asking.name).txt" }
function Keep($asking) { try { [IO.File]::WriteAllLines((Note $asking), [string[]](@("$($asking.rest.Ticks)", $asking.letters) + @($asking.answer))) } catch {} }
function Recall($asking) {
  try {
    $kept = [IO.File]::ReadAllLines((Note $asking))
    $until = [DateTime]::new([long]$kept[0])
    if ($until -gt [DateTime]::UtcNow -and $kept[1] -eq $seen) { $asking.rest = $until; $asking.letters = $kept[1]; $asking.answer = @($kept | Select-Object -Skip 2) }
  } catch {}
}
# An asking still out keeps resting whatever changes, and is judged by the letters it was asked under once it ends.
function Spare($asking) {
  if ($asking.ps -and -not $asking.rest -and $asking.began.Elapsed.TotalSeconds -gt 20) { $asking.rest = [DateTime]::UtcNow.AddHours(6); Keep $asking }
  if ($asking.rest -and -not $asking.ps -and ([DateTime]::UtcNow -gt $asking.rest -or $asking.letters -ne $seen)) {
    $asking.rest = $null
    $asking.due = $true
    # Temperatures from before the rest are not said again.
    if ($asking.name -eq 'sensors') { $asking.answer = @() }
  }
}
function Ask($asking, $with) {
  if ($asking.ps -or $asking.rest) { return }
  $asking.began = [Diagnostics.Stopwatch]::StartNew()
  $asking.letters = $seen
  $asking.due = $false
  $asking.ps = [PowerShell]::Create()
  $asking.ps.RunspacePool = $pool
  [void]$asking.ps.AddScript($asking.script)
  if ($with) { [void]$asking.ps.AddArgument($with) }
  $asking.done = $asking.ps.BeginInvoke()
}
function Take($asking) {
  if (-not $asking.ps -or -not $asking.done.IsCompleted) { return }
  try { $asking.answer = @($asking.ps.EndInvoke($asking.done)) } catch {}
  $asking.ps.Dispose()
  $asking.ps = $null
  if ($asking.rest) { Keep $asking }
}
# The edition, the boot time and the memory's size, and the page file as the swap.
$system = NewAsking @'
$ErrorActionPreference = 'SilentlyContinue'
$t = [char]9
$found = New-Object Collections.Generic.List[string]
$os = Get-CimInstance Win32_OperatingSystem
if ($os) { $found.Add("os$t$($os.Caption)$t$($os.BuildNumber)$t$($os.Version)") }
$page = @(Get-CimInstance Win32_PageFileUsage)
if ($page.Count -gt 0) { $found.Add("swap$t$(($page | Measure-Object AllocatedBaseSize -Sum).Sum)$t$(($page | Measure-Object CurrentUsage -Sum).Sum)") }
[pscustomobject]@{ lines = $found.ToArray(); boot = $(if ($os) { $os.LastBootUpTime }); totalKb = $(if ($os) { $os.TotalVisibleMemorySize }) }
'@
# The CPU's model never changes: asked until it answers.
$model = NewAsking @'
$ErrorActionPreference = 'SilentlyContinue'
$t = [char]9
$cpu = @(Get-CimInstance Win32_Processor)
if ($cpu.Count -gt 0) { "model$t$($cpu[0].Name.Trim())$t$(($cpu | Measure-Object NumberOfCores -Sum).Sum)$t$(($cpu | Measure-Object NumberOfLogicalProcessors -Sum).Sum)" }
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
'@ 'storage'
# Those volumes' size and free space alone, without the storage's WMI.
$volumes = NewAsking @'
param($vols)
$t = [char]9
foreach ($line in $vols) {
  try {
    $c = $line.Split($t)
    $d = [IO.DriveInfo]::new($c[2])
    if ($d.IsReady -and $d.TotalSize -gt 0) { "vol$t$($c[1])$t$($c[2])$t$($c[3])$t$($d.TotalSize)$t$($d.TotalFreeSpace)" }
  } catch {}
}
'@ 'volumes'
# Once a run: the probes earlier readers left, told by the script their command carries.
$leftovers = NewAsking @'
$ErrorActionPreference = 'SilentlyContinue'
$found = @(Get-CimInstance Win32_Process -Filter "Name = 'powershell.exe'")
$me = $found | Where-Object { $_.ProcessId -eq $PID }
if (-not $me) { return }
foreach ($one in $found) {
  if ($one.ProcessId -eq $PID -or $one.ProcessId -eq $me.ParentProcessId -or $one.CreationDate -ge $me.CreationDate) { continue }
  # A probe's command carries its script packed, as it stands or inside an encoded command.
  $text = [string]$one.CommandLine
  try {
    if ($text -match '-EncodedCommand\s+([A-Za-z0-9+/=]+)') { $text = [Text.Encoding]::Unicode.GetString([Convert]::FromBase64String($Matches[1])) }
    if ($text -match "FromBase64String\('([A-Za-z0-9+/=]+)'\)") {
      $z = New-Object IO.Compression.GZipStream((New-Object IO.MemoryStream(,[Convert]::FromBase64String($Matches[1]))), [IO.Compression.CompressionMode]::Decompress)
      $text = (New-Object IO.StreamReader($z, [Text.Encoding]::UTF8)).ReadToEnd()
    } elseif ($text -eq [string]$one.CommandLine) { continue }
    if ($text.Contains('@@win') -and $text.Contains('LibreHardwareMonitorLib.dll')) { Stop-Process -Id $one.ProcessId -Force }
  } catch {}
}
'@
# Each drive's temperatures. Turning a computer's storage on opens every drive, so it is done here, on a
# computer nothing else reads, where a drive that does not answer holds only this.
$sensors = NewAsking @'
param($disks)
$ErrorActionPreference = 'SilentlyContinue'
$t = [char]9
if (-not $disks.IsStorageEnabled) { $disks.IsStorageEnabled = $true }
foreach ($h in $disks.Hardware) {
  $h.Update()
  foreach ($s in $h.Sensors) { if ($null -ne $s.Value -and [string]$s.SensorType -eq 'Temperature') { "temp${t}disk$($h.Identifier.ToString().Split('/')[-1])$t$($s.Name)$t$($s.Value)" } }
}
'@ 'sensors'
$seen = [string][Environment]::GetLogicalDrives()
foreach ($one in $storage, $volumes, $sensors) { Recall $one }
Ask $system
Ask $storage
Ask $model
Ask $leftovers

$env:Path = "$env:Path;$env:ProgramFiles\NVIDIA Corporation\NVSMI"
$nvml = $false
try {
Add-Type -TypeDefinition @'
using System;
using System.Globalization;
using System.Runtime.InteropServices;
using System.Text;
public static class BmoNvml {
  [StructLayout(LayoutKind.Sequential)] struct Utilization { public uint Gpu; public uint Memory; }
  [StructLayout(LayoutKind.Sequential)] struct Memory { public ulong Total; public ulong Free; public ulong Used; }
  [DllImport("nvml.dll")] static extern int nvmlInit_v2();
  [DllImport("nvml.dll")] static extern int nvmlDeviceGetCount_v2(out uint count);
  [DllImport("nvml.dll")] static extern int nvmlDeviceGetHandleByIndex_v2(uint index, out IntPtr device);
  [DllImport("nvml.dll", CharSet = CharSet.Ansi)] static extern int nvmlDeviceGetName(IntPtr device, StringBuilder name, uint length);
  [DllImport("nvml.dll")] static extern int nvmlDeviceGetUtilizationRates(IntPtr device, out Utilization rates);
  [DllImport("nvml.dll")] static extern int nvmlDeviceGetTemperature(IntPtr device, int sensor, out uint celsius);
  [DllImport("nvml.dll")] static extern int nvmlDeviceGetClockInfo(IntPtr device, int type, out uint mhz);
  [DllImport("nvml.dll")] static extern int nvmlDeviceGetMaxClockInfo(IntPtr device, int type, out uint mhz);
  [DllImport("nvml.dll")] static extern int nvmlDeviceGetPowerUsage(IntPtr device, out uint milliwatts);
  [DllImport("nvml.dll")] static extern int nvmlDeviceGetEnforcedPowerLimit(IntPtr device, out uint milliwatts);
  [DllImport("nvml.dll")] static extern int nvmlDeviceGetMemoryInfo(IntPtr device, out Memory memory);
  [DllImport("nvml.dll")] static extern int nvmlDeviceGetFanSpeed(IntPtr device, out uint percent);
  [DllImport("nvml.dll")] static extern int nvmlDeviceGetTemperatureThreshold(IntPtr device, int type, out uint celsius);
  [DllImport("nvml.dll")] static extern int nvmlDeviceGetCurrentClocksThrottleReasons(IntPtr device, out ulong reasons);
  const int GRAPHICS = 0;
  const int MEM = 2;
  const int SLOWDOWN = 1;
  const ulong SW_THERMAL = 0x20;
  const ulong HW_THERMAL = 0x40;
  static IntPtr[] devices = new IntPtr[0];
  static string[] names = new string[0];
  public static bool Open() {
    uint count;
    if (nvmlInit_v2() != 0 || nvmlDeviceGetCount_v2(out count) != 0) return false;
    devices = new IntPtr[count];
    names = new string[count];
    for (uint i = 0; i < count; i++) {
      StringBuilder name = new StringBuilder(96);
      nvmlDeviceGetHandleByIndex_v2(i, out devices[i]);
      names[i] = nvmlDeviceGetName(devices[i], name, 96) == 0 ? name.ToString().Replace(",", " ") : "GPU " + i;
    }
    return true;
  }
  static string Cell(int status, double value) {
    return status == 0 ? Math.Round(value, 2).ToString(CultureInfo.InvariantCulture) : "";
  }
  static string Flag(int status, bool on) {
    return status == 0 ? (on ? "Active" : "Not Active") : "";
  }
  public static string[] Read() {
    string[] lines = new string[devices.Length];
    for (int i = 0; i < devices.Length; i++) {
      IntPtr d = devices[i];
      Utilization use; Memory memory;
      uint celsius, mhz, most, memoryMhz, watts, limit, fan, slowdown;
      ulong reasons;
      int useOk = nvmlDeviceGetUtilizationRates(d, out use);
      int celsiusOk = nvmlDeviceGetTemperature(d, 0, out celsius);
      int mhzOk = nvmlDeviceGetClockInfo(d, GRAPHICS, out mhz);
      int mostOk = nvmlDeviceGetMaxClockInfo(d, GRAPHICS, out most);
      int memoryMhzOk = nvmlDeviceGetClockInfo(d, MEM, out memoryMhz);
      int wattsOk = nvmlDeviceGetPowerUsage(d, out watts);
      int limitOk = nvmlDeviceGetEnforcedPowerLimit(d, out limit);
      int memoryOk = nvmlDeviceGetMemoryInfo(d, out memory);
      int fanOk = nvmlDeviceGetFanSpeed(d, out fan);
      int reasonsOk = nvmlDeviceGetCurrentClocksThrottleReasons(d, out reasons);
      int slowdownOk = nvmlDeviceGetTemperatureThreshold(d, SLOWDOWN, out slowdown);
      lines[i] = String.Join(", ", new string[] {
        i.ToString(CultureInfo.InvariantCulture), names[i], Cell(useOk, use.Gpu), Cell(celsiusOk, celsius), Cell(mhzOk, mhz), Cell(mostOk, most),
        Cell(memoryMhzOk, memoryMhz), Cell(wattsOk, watts / 1000.0), Cell(limitOk, limit / 1000.0),
        Cell(memoryOk, Math.Round(memory.Used / 1048576.0)), Cell(memoryOk, Math.Round(memory.Total / 1048576.0)), Cell(fanOk, fan),
        Flag(reasonsOk, (reasons & HW_THERMAL) != 0), Flag(reasonsOk, (reasons & SW_THERMAL) != 0), Cell(slowdownOk, slowdown) });
    }
    return lines;
  }
}
'@
$nvml = [BmoNvml]::Open()
} catch { $nvml = $false }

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
$disks = $null
$library = 'missing'
if (Test-Path $lib) {
  try {
    Add-Type -Path $lib
    $pc = New-Object LibreHardwareMonitor.Hardware.Computer
    $pc.IsCpuEnabled = $true; $pc.IsMotherboardEnabled = $true
    $disks = New-Object LibreHardwareMonitor.Hardware.Computer
    $disks.Open()
    $pc.Open()
    $library = 'ok'
  } catch { $library = "failed$t$($_.Exception.Message)"; $pc = $null; $disks = $null }
}
function Walk($h, $lines) {
  $h.Update()
  $type = [string]$h.HardwareType
  $name = $type + ':' + $h.Name
  foreach ($s in $h.Sensors) {
    if ($null -eq $s.Value) { continue }
    $kind = [string]$s.SensorType
    if ($kind -eq 'Temperature') { $lines.Add("temp$t$name$t$($s.Name)$t$($s.Value)") }
    elseif ($kind -eq 'Fan') { $lines.Add("fan$t$name$t$($s.Name)$t$($s.Value)") }
    elseif ($kind -eq 'Power' -and $type -eq 'Cpu' -and $s.Name -eq 'Package') { $lines.Add("cpupower$t$($s.Value)") }
  }
  foreach ($sub in $h.SubHardware) { Walk $sub $lines }
}
$boot = $null
$totalKb = $null
$k = 0
$next = [DateTime]::UtcNow
while ($true) {
  if ($k % 30 -eq 0) {
    Ask $system
    if (-not $model.answer) { Ask $model }
    # The disks are asked again on a change of drive letters, every half hour, and until they answer.
    $letters = [string][Environment]::GetLogicalDrives()
    if ($letters -ne $seen) { $seen = $letters; $storage.due = $true }
    if ($k -gt 0 -and -not $storage.ps) {
      if ($k % 1800 -eq 0 -or $storage.due -or -not $storage.answer) { Ask $storage }
      else { Ask $volumes @($storage.answer -like "vol$t*") }
    }
    # The run's first reading waits up to ten seconds for the answers, so a run starts with them where they come.
    if ($k -eq 0) {
      $waited = [Diagnostics.Stopwatch]::StartNew()
      foreach ($one in $system, $storage, $model, $leftovers) {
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
  foreach ($one in $storage, $volumes, $sensors) { Spare $one }
  Take $system
  Take $storage
  Take $model
  Take $volumes
  Take $leftovers
  Take $sensors
  $known = $system.answer | Select-Object -Last 1
  if ($known) { $boot = $known.boot; $totalKb = $known.totalKb }
  $lines = New-Object Collections.Generic.List[string]
  $lines.Add('@@windows'); $lines.Add('@@host'); $lines.Add($env:COMPUTERNAME); $lines.Add('@@uptime')
  if ($boot) { $lines.Add("$(((Get-Date) - $boot).TotalSeconds)") } else { $lines.Add("$($clock.Elapsed.TotalSeconds)") }
  $lines.Add('@@win')
  if ($known) { foreach ($one in $known.lines) { $lines.Add([string]$one) } }
  foreach ($one in $model.answer) { $lines.Add([string]$one) }
  foreach ($one in $storage.answer) {
    $line = [string]$one
    if ($line.StartsWith("vol$t")) {
      $same = ($line.Split($t)[0..2] -join $t) + $t
      foreach ($new in $volumes.answer) { if (([string]$new).StartsWith($same)) { $line = [string]$new } }
    }
    $lines.Add($line)
  }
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
  if ($pc) {
    foreach ($h in $pc.Hardware) { Walk $h $lines }
  }
  # Reading a drive's sensors opens the drive, so they are asked every 300 readings and carried between.
  if ($disks) {
    if ($k % 300 -eq 1 -or $sensors.due) { Ask $sensors $disks }
    if (-not $sensors.rest) { foreach ($one in $sensors.answer) { $lines.Add($one) } }
  }
  $lines.Add('@@gpu'); if ($nvml) { foreach ($g in [BmoNvml]::Read()) { $lines.Add($g) } }; $lines.Add('@@end')
  try { $out.Write(($lines -join $nl) + $nl); $out.Flush() } catch { break }
}
if ($pc) { $pc.Close() }
# A query that never answered still holds its runspace, and the run ends whatever is under way.
[Environment]::Exit(0)
