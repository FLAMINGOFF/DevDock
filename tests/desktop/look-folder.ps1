param([string]$Mode, [int]$Offset = 0)
$ErrorActionPreference = 'Stop'
Add-Type -Path "$PSScriptRoot\look.cs"
$path = 'C:\dev\folders\one'
if ($Mode -eq 'watch') { [Look]::WatchFolder(4000); return }
if ($Mode) { [Look]::TryFolder($Mode, $path); return }

[void](New-Item -ItemType Directory $path)
function Run($mode) { powershell -NoProfile -File $PSCommandPath -Mode $mode }
$modes = 'title', 'visible', 'view', 'address'
"first: $($modes[$Offset % 4])"
Run $modes[$Offset % 4]
'nobody touches it'
Run 'watch'
Run 'watch'
foreach ($round in 0..3) { foreach ($i in 0..3) { Run $modes[($i + $round) % 4] } }
'busy machine'
$busy = foreach ($_ in 1..12) { Start-Process powershell '-NoProfile -Command "while ($true) {}"' -PassThru -WindowStyle Hidden }
Start-Sleep -Seconds 3
try {
  Run 'watch'
  foreach ($round in 0..3) { foreach ($i in 0..3) { Run $modes[($i + $round) % 4] } }
} finally { $busy | Stop-Process -Force }
