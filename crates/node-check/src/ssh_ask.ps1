# Takes one request to the control engine of this PC: straight into the pipe of this user's where somebody holds
# it, else through the relay current.txt names. The lines put before this text set $port and $token.
$ErrorActionPreference = 'Stop'

# The pipe, open; nothing where nobody holds it, it stays busy or another user made it, each of which the relay
# meets and words.
function Open-Engine {
  $pipe = $null
  try {
    $user = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    # Identification: whoever took the name may learn who called, never act as them.
    $pipe = New-Object IO.Pipes.NamedPipeClientStream('.', "bmo-control-$user", [IO.Pipes.PipeDirection]::InOut,
      [IO.Pipes.PipeOptions]::Asynchronous, [Security.Principal.TokenImpersonationLevel]::Identification)
    $pipe.Connect(200)
    if ($pipe.GetAccessControl().GetOwner([Security.Principal.SecurityIdentifier]).Value -eq $user) {
      return $pipe
    }
  } catch { }
  if ($pipe) { $pipe.Dispose() }
}

$engine = Open-Engine
if (-not $engine) {
  $root = Join-Path (Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'bmo') 'control'
  $current = Join-Path $root 'current.txt'
  $relay = $null
  if (Test-Path -LiteralPath $current) {
    $build = Join-Path $root "$(Get-Content -LiteralPath $current)".Trim()
    # A build laid before the program became BMO Specter holds the relay's former name alone.
    $relay = 'BMO-Specter-Link.exe', 'BMO-PC-Control-Link.exe' |
      ForEach-Object { Join-Path $build $_ } |
      Where-Object { Test-Path -LiteralPath $_ } |
      Select-Object -First 1
  }
  if (-not $relay) { '@@absent'; return }
  & $relay --listen $port $token
  return
}

$listener = New-Object Net.Sockets.TcpListener([Net.IPAddress]::Loopback, $port)
$listener.Start()
$caller = $null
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
  # Either side ending ends both: a caller that leaves takes the pipe with it, so the engine stops.
  $ways = [Threading.Tasks.Task[]]@($socket.CopyToAsync($engine), $engine.CopyToAsync($socket))
  [void][Threading.Tasks.Task]::WaitAny($ways)
} finally {
  $listener.Stop()
  $engine.Dispose()
  if ($caller) { $caller.Close() }
}
