# 下载与 WebView2 同版本的驱动，并告诉后面的步骤它在哪里。镜像自带的驱动对应的是 Edge。
$ErrorActionPreference = 'Stop'
$clients = 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients'
$version = (Get-ItemProperty "$clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}").pv
$folder = Join-Path $env:RUNNER_TEMP edgedriver
Invoke-WebRequest "https://msedgedriver.microsoft.com/$version/edgedriver_win64.zip" -OutFile "$folder.zip"
Expand-Archive "$folder.zip" $folder
"EDGEWEBDRIVER=$folder" >> $env:GITHUB_ENV
