# Lays one version of the control engine on this PC (docs/tools.md, 「The PC tool」). The lines put before this
# text set $version, $files, $stage and $mode, and $port and $token where the files come over a socket.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
# A login with no console may refuse the setting.
try { [Console]::OutputEncoding = New-Object Text.UTF8Encoding $false } catch { }
$root = Join-Path (Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'bmo') 'control'
$final = Join-Path $root $version
$staged = Join-Path $root $stage

function Test-File($folder, $file) {
  $path = Join-Path $folder $file.name
  (Test-Path -LiteralPath $path -PathType Leaf) -and
    (Get-Item -LiteralPath $path).Length -eq $file.size -and
    (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -eq $file.sha256
}

function Test-Whole($folder) {
  foreach ($file in $files) {
    if (-not (Test-File $folder $file)) { return $false }
  }
  $true
}

# Points current.txt at the version, then drops what of the others can be dropped. A folder another call is
# laying into is left for an hour.
function Set-Current {
  [IO.File]::WriteAllText((Join-Path $root 'current.txt'), $version)
  $old = (Get-Date).AddHours(-1)
  Get-ChildItem -LiteralPath $root -Directory |
    Where-Object { $_.Name -ne $version -and ($_.Name -notlike '*.laying' -or $_.LastWriteTime -lt $old) } |
    ForEach-Object { Remove-Item -LiteralPath $_.FullName -Recurse -Force -ErrorAction SilentlyContinue }
}

function Install-Staged {
  foreach ($file in $files) {
    if (-not (Test-File $staged $file)) { throw "$($file.name) did not arrive whole" }
  }
  if (-not (Test-Whole $final)) {
    if (Test-Path -LiteralPath $final) { Remove-Item -LiteralPath $final -Recurse -Force }
    Move-Item -LiteralPath $staged -Destination $final
  }
  Set-Current
}

function Read-Exactly($from, $file) {
  $into = [IO.File]::Create((Join-Path $staged $file.name))
  try {
    $buffer = New-Object byte[] 65536
    $left = [long]$file.size
    while ($left -gt 0) {
      $read = $from.Read($buffer, 0, [int][Math]::Min($left, $buffer.Length))
      if ($read -eq 0) { throw "the channel closed inside $($file.name)" }
      $into.Write($buffer, 0, $read)
      $left -= $read
    }
  } finally {
    $into.Dispose()
  }
}

function Receive-Files {
  $listener = New-Object Net.Sockets.TcpListener([Net.IPAddress]::Loopback, $port)
  $listener.Start()
  try {
    '@@ready'
    $accepted = $listener.AcceptTcpClientAsync()
    if (-not $accepted.Wait(60000)) { throw 'nothing connected to take the files' }
    $socket = $accepted.Result.GetStream()
    $socket.ReadTimeout = 60000
    try {
      $given = New-Object Text.StringBuilder
      while ($given.Length -le $token.Length) {
        $byte = $socket.ReadByte()
        if ($byte -lt 0 -or $byte -eq 10) { break }
        [void]$given.Append([char]$byte)
      }
      if ($given.ToString() -cne $token) { throw 'the token is not this call''s' }
      foreach ($file in $files) { Read-Exactly $socket $file }
      Install-Staged
      $said = 'laid'
    } catch {
      $said = $_.Exception.Message -replace '\s+', ' '
    }
    $bytes = [Text.Encoding]::UTF8.GetBytes("$said`n")
    $socket.Write($bytes, 0, $bytes.Length)
    $socket.Flush()
    # Held until the other side has read the line and let go.
    try { [void]$socket.ReadByte() } catch { }
  } finally {
    $listener.Stop()
  }
}

try {
  if ($mode -eq 'former') {
    # For an agent that still looks for the relay under a former name.
    foreach ($name in 'BMO-PC-Control-Link.exe', 'bmo-control-relay.exe') {
      Copy-Item -LiteralPath (Join-Path $final 'BMO-Specter-Link.exe') -Destination (Join-Path $final $name) -Force
    }
    '@@laid'
  } elseif ($mode -eq 'commit') {
    Install-Staged
    '@@laid'
  } elseif (Test-Whole $final) {
    Set-Current
    '@@whole'
  } else {
    New-Item -ItemType Directory -Force -Path $staged | Out-Null
    if ($mode -eq 'prepare') { "@@stage`t$staged" } else { Receive-Files }
  }
} catch {
  [Console]::Error.WriteLine($_.Exception.Message)
  exit 1
} finally {
  if ($mode -ne 'prepare' -and (Test-Path -LiteralPath $staged)) {
    Remove-Item -LiteralPath $staged -Recurse -Force -ErrorAction SilentlyContinue
  }
}
