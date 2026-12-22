param([string]$Path, [int]$Pause)
$ErrorActionPreference = 'Stop'
Add-Type -Path "$PSScriptRoot\look.cs"
if ($Path) { [Look]::TryFolder($Path, $Pause); return }

$folders = 'C:\dev\folders\one', 'C:\dev\folders\two', 'C:\dev\deep\work', 'C:\dev\deep\work\Harbor2'
[void](New-Item -ItemType Directory $folders)
function Rounds($count) {
  foreach ($round in 1..$count) {
    foreach ($pause in 1, 50, 500) {
      foreach ($folder in $folders) { powershell -NoProfile -File $PSCommandPath -Path $folder -Pause $pause }
    }
  }
}
Rounds 3
'busy machine'
$busy = foreach ($_ in 1..12) { Start-Process powershell '-NoProfile -Command "while ($true) {}"' -PassThru -WindowStyle Hidden }
Start-Sleep -Seconds 3
try { Rounds 2 } finally { $busy | Stop-Process -Force }
