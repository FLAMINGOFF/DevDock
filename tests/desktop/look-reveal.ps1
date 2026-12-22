param([int]$Offset = 0)
$ErrorActionPreference = 'Stop'
Add-Type -Path "$PSScriptRoot\look.cs"

$shell = New-Object -ComObject Shell.Application
function State {
  $windows = try { @($shell.Windows()) } catch { return 'no list' }
  $parts = foreach ($window in $windows) {
    try {
      $selected = @($window.Document.SelectedItems() | ForEach-Object { $_.Path }) -join ','
      '{0} [{1}]' -f $window.ReadyState, $selected
    } catch { 'not ready' }
  }
  if ($parts) { $parts -join ' ; ' } else { 'no window' }
}
function CloseAll {
  $shell.Windows() | ForEach-Object { $_.Quit() }
  foreach ($_ in 1..100) { if ($shell.Windows().Count -eq 0) { break }; Start-Sleep -Milliseconds 100 }
  Start-Sleep -Milliseconds 500
}
# Reports when the window has listed the folder, when the file is selected, and whether it stays so.
function Attempt($title, $target, $delay) {
  $thread = [Look]::RevealTwice($target, $delay)
  $listed = 'never'
  $changes = @()
  $last = $false
  $end = 30000
  while ([Look]::Now() -lt $end) {
    $at = [Look]::Now()
    $now = State
    if ($listed -eq 'never' -and $now -like '4 *') { $listed = $at }
    $is = $now -eq "4 [$target]"
    if ($is -ne $last) { $changes += $at; $last = $is }
    if ($end -eq 30000 -and -not $thread.IsAlive) { $end = $at + 4000 }
    Start-Sleep -Milliseconds 10
  }
  $result = if ($last) { 'SELECTED' } else { 'NO' }
  '{0,-34} +{1,-5} calls{2}, listed {3}, {4} at {5}, windows {6}' -f $title, $delay, [Look]::Calls(), $listed, $result, ($changes -join ' '), $shell.Windows().Count
  if (-not $last) { '    ' + $now }
  CloseAll
}
$script:number = 0
function Fresh($count) {
  $script:number++
  $dir = "C:\dev\reveal\$script:number"
  [void](New-Item -ItemType Directory $dir)
  foreach ($i in 1..$count) { [IO.File]::WriteAllText("$dir\" + $i.ToString('D5') + '.txt', 'x') }
  "$dir\" + ([int]($count * 0.6)).ToString('D5') + '.txt'
}
$delays = 300, 500, 1000
function Next { $script:turn++; $delays[($script:turn + $Offset) % 3] }
$script:turn = 0

$package = @(Get-ChildItem C:\Windows\servicing\Packages -Filter *.mum | Select-Object -First 1)[0].FullName
$old = 'C:\Program Files\Git\LICENSE.txt', 'C:\Windows\System32\notepad.exe', 'C:\Windows\SysWOW64\notepad.exe', $package,
  'C:\Program Files\Git\usr\bin\bash.exe', 'C:\Program Files\Git\mingw64\bin\git.exe', 'C:\Windows\explorer.exe', 'C:\Windows\System32\drivers\etc\hosts'
foreach ($file in $old) {
  if (-not (Test-Path $file)) { "no $file"; continue }
  $count = @(Get-ChildItem (Split-Path $file) -Force).Count
  Attempt "$count in $(Split-Path -Leaf (Split-Path $file))" $file (Next)
}
foreach ($round in 1..3) { foreach ($_ in $delays) { Attempt 'fresh' (Fresh 5) (Next) } }
foreach ($_ in $delays) { Attempt '5000 fresh' (Fresh 5000) (Next) }
foreach ($_ in $delays) { Attempt '20000 fresh' (Fresh 20000) (Next) }
foreach ($count in 2, 4, 6, 8) {
  $busy = foreach ($_ in 1..$count) { Start-Process powershell '-NoProfile -Command "while ($true) {}"' -PassThru -WindowStyle Hidden }
  Start-Sleep -Seconds 2
  try { foreach ($_ in 1..3) { Attempt "fresh, $count busy" (Fresh 5) 500 } } finally { $busy | Stop-Process -Force }
}
