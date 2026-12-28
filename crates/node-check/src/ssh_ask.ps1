# Bridges one socket to the control engine of this PC: the relay current.txt names, serving every request the socket
# carries. The lines put before this text set $port and $token.
$ErrorActionPreference = 'Stop'

$root = Join-Path (Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'bmo') 'control'
$current = Join-Path $root 'current.txt'
$relay = $null
if (Test-Path -LiteralPath $current) {
  $relay = Join-Path (Join-Path $root "$(Get-Content -LiteralPath $current)".Trim()) 'BMO-Specter-Link.exe'
}
if (-not $relay -or -not (Test-Path -LiteralPath $relay)) { '@@absent'; return }

$listener = New-Object Net.Sockets.TcpListener([Net.IPAddress]::Loopback, $port)
$listener.Start()
$caller = $null
$engine = $null
try {
  '@@ready'
  $accepted = $listener.AcceptTcpClientAsync()
  if (-not $accepted.Wait(60000)) { return }
  $caller = $accepted.Result
  $listener.Stop()
  $socket = $caller.GetStream()
  $socket.ReadTimeout = 60000
  $given = New-Object Text.StringBuilder
  while ($given.Length -le $token.Length) {
    $byte = $socket.ReadByte()
    if ($byte -lt 0 -or $byte -eq 10) { break }
    [void]$given.Append([char]$byte)
  }
  if ($given.ToString() -cne $token) { return }
  # Windows PowerShell would put a byte order mark before the first line where the console reads UTF-8 with one.
  try { [Console]::InputEncoding = New-Object Text.UTF8Encoding $false } catch { }
  $start = New-Object Diagnostics.ProcessStartInfo($relay, '--serve')
  $start.UseShellExecute = $false
  $start.CreateNoWindow = $true
  $start.RedirectStandardInput = $true
  $start.RedirectStandardOutput = $true
  $engine = [Diagnostics.Process]::Start($start)
  $into = $engine.StandardInput.BaseStream
  $back = $engine.StandardOutput.BaseStream.CopyToAsync($socket)
  $buffer = New-Object byte[] 65536
  while ($true) {
    $read = $socket.ReadAsync($buffer, 0, $buffer.Length)
    [void][Threading.Tasks.Task]::WaitAny([Threading.Tasks.Task[]]@($read, $back))
    # A read that failed has no result, which is not zero.
    if ($read.Status -ne 'RanToCompletion' -or $read.Result -eq 0) { break }
    $into.Write($buffer, 0, $read.Result)
    $into.Flush()
  }
} finally {
  $listener.Stop()
  if ($caller) { $caller.Close() }
  if ($engine) {
    # The relay ends by itself once its input closes, clearing up a start it has under way.
    try { $engine.StandardInput.BaseStream.Close() } catch { }
    if (-not $engine.WaitForExit(60000)) { $engine.Kill() }
  }
}
