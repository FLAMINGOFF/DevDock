param([int]$Offset = 0)
$ErrorActionPreference = 'Stop'
Add-Type -Path "$PSScriptRoot\look.cs"
$policy = Get-ItemProperty HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System
"UAC $($policy.EnableLUA), this script $([Look]::Integrity($PID))"
Get-Process explorer | ForEach-Object { "explorer $($_.Id) $([Look]::Integrity($_.Id))" }

$shell = New-Object -ComObject Shell.Application
function State {
  $windows = try { @($shell.Windows()) } catch { return 'no list' }
  $parts = foreach ($window in $windows) {
    try {
      $selected = @($window.Document.SelectedItems() | ForEach-Object { $_.Name }) -join ','
      $focused = try { $window.Document.FocusedItem.Name } catch { '?' }
      'view {0:x} state {1} selected [{2}] focused [{3}]' -f [int64][Look]::View([IntPtr]$window.HWND), $window.ReadyState, $selected, $focused
    } catch { 'not ready' }
  }
  if ($parts) { $parts -join ' ; ' } else { 'no window' }
}
function CloseAll {
  $shell.Windows() | ForEach-Object { $_.Quit() }
  foreach ($_ in 1..100) { if ($shell.Windows().Count -eq 0) { break }; Start-Sleep -Milliseconds 100 }
  Start-Sleep -Milliseconds 500
}
function Attempt($title, $target, $times, $verbose) {
  $name = Split-Path -Leaf $target
  $thread = [Look]::RevealAt($target, $times)
  $last = ''
  $selected = @()
  $log = @()
  while ([Look]::Now() -lt $times[-1] + 4000) {
    $at = [Look]::Now()
    $now = State
    if ($now -ne $last) {
      $log += "    $at ms $now"
      if (($now -like "*selected ``[$name``]*") -ne ($last -like "*selected ``[$name``]*")) { $selected += $at }
      $last = $now
    }
    Start-Sleep -Milliseconds 10
  }
  $thread.Join()
  $result = if ($last -like "*selected ``[$name``]*") { 'SELECTED' } else { 'no' }
  '{0,-30} calls{1}, {2} (changes at {3}), windows {4}' -f $title, [Look]::Calls(), $result, ($selected -join ' '), $shell.Windows().Count
  if ($verbose) { $log }
  CloseAll
}
$script:number = 0
function Fresh {
  $script:number++
  $dir = "C:\dev\reveal\$script:number"
  [void](New-Item -ItemType Directory $dir)
  foreach ($i in 1..5) { [IO.File]::WriteAllText("$dir\0000$i.txt", 'x') }
  "$dir\00003.txt"
}

$old = 'C:\Program Files\Git\LICENSE.txt', 'C:\Program Files\nodejs\LICENSE', 'C:\Program Files\7-Zip\License.txt',
  'C:\Windows\System32\drivers\etc\hosts', 'C:\Program Files\PowerShell\7\LICENSE.txt', 'C:\Program Files\CMake\doc\cmake\Copyright.txt'
foreach ($file in $old) { if (Test-Path $file) { Attempt $file $file @(0) $true } }
Attempt 'fresh' (Fresh) @(0) $true
Attempt 'fresh' (Fresh) @(0) $true
$delays = 100, 250, 500, 1000, 2000
function Delays($title, $rounds) {
  foreach ($round in 1..$rounds) {
    foreach ($i in 0..4) {
      $delay = $delays[($i + $round + $Offset) % 5]
      Attempt "$title, again after $delay" (Fresh) @(0, $delay) ($round -eq 1)
    }
  }
}
Delays 'fresh' 3
Attempt 'fresh, three' (Fresh) @(0, 300, 1000) $true
$busy = foreach ($_ in 1..12) { Start-Process powershell '-NoProfile -Command "while ($true) {}"' -PassThru -WindowStyle Hidden }
Start-Sleep -Seconds 3
try { Delays 'busy' 2 } finally { $busy | Stop-Process -Force }
