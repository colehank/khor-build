$ErrorActionPreference='Stop'
$ProgressPreference='SilentlyContinue'
$root=$PSScriptRoot
$source='C:\Users\admin\AppData\Local\KhorBuildConnectivity'
$accepted=Join-Path $root 'accepted.json'
$utf8=New-Object Text.UTF8Encoding($false)
function Stop-Transport([string]$Executable) {
    Get-CimInstance Win32_Process -Filter "Name='iroh-ssh.exe'"|Where-Object {
        $_.ExecutablePath -eq $Executable -and $_.CommandLine -match '\bserver\b'
    }|ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
}
try {
    if(Test-Path $accepted){Remove-Item $accepted -Force}
    $old=Get-ScheduledTask -TaskName 'KhorBuild-UserConnectivity' -ErrorAction SilentlyContinue
    if($old){Disable-ScheduledTask -TaskName 'KhorBuild-UserConnectivity'|Out-Null;Stop-ScheduledTask -TaskName 'KhorBuild-UserConnectivity'}
    $legacyWatch=Join-Path $source 'KhorBuild-WatchConnectivity.ps1'
    Get-CimInstance Win32_Process -Filter "Name='powershell.exe'"|Where-Object {
        $_.CommandLine -and $_.CommandLine.Contains($legacyWatch)
    }|ForEach-Object {Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue}
    Stop-Transport (Join-Path $source 'iroh-ssh.exe')
    Start-ScheduledTask -TaskName 'KhorBuild-Connectivity'
    $deadline=(Get-Date).AddSeconds(180)
    while((Get-Date) -lt $deadline){
        if(Test-Path $accepted){
            [IO.File]::WriteAllText((Join-Path $root 'switch-result.json'),'{"switched":true,"fresh_administrator_connection_verified":true}',$utf8)
            exit 0
        }
        Start-Sleep -Seconds 2
    }
    throw 'Fresh administrator connection was not confirmed before deadline'
}catch{
    $reason=$_.Exception.Message
    Stop-ScheduledTask -TaskName 'KhorBuild-Connectivity' -ErrorAction SilentlyContinue
    $watch=Join-Path $root 'watch-connectivity-windows.ps1'
    Get-CimInstance Win32_Process -Filter "Name='powershell.exe'"|Where-Object {
        $_.CommandLine -and $_.CommandLine.Contains($watch)
    }|ForEach-Object {Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue}
    Stop-Transport (Join-Path $root 'iroh-ssh.exe')
    Enable-ScheduledTask -TaskName 'KhorBuild-UserConnectivity' -ErrorAction SilentlyContinue|Out-Null
    Start-ScheduledTask -TaskName 'KhorBuild-UserConnectivity' -ErrorAction SilentlyContinue
    [IO.File]::WriteAllText((Join-Path $root 'switch-result.json'),(@{switched=$false;rolled_back=$true;reason=$reason}|ConvertTo-Json),$utf8)
    throw
}
