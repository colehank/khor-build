param([string]$Root='C:\ProgramData\KhorBuild\connectivity')
$ErrorActionPreference='Stop'
$ProgressPreference='SilentlyContinue'
$identity=[Security.Principal.WindowsIdentity]::GetCurrent()
$principal=New-Object Security.Principal.WindowsPrincipal($identity)
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'Administrator required' }
$source='C:\Users\admin\AppData\Local\KhorBuildConnectivity'
$endpoint='876e54f7ae02064964771d4e29b733f1aac57bd5902c040af40218d7ab1a5b42'
$utf8=New-Object Text.UTF8Encoding($false)
New-Item -ItemType Directory -Path $Root -Force|Out-Null
$acl=New-Object Security.AccessControl.DirectorySecurity
$acl.SetSecurityDescriptorSddlForm('D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)')
Set-Acl -LiteralPath $Root -AclObject $acl
New-Item -ItemType Directory -Path (Join-Path $Root 'identity') -Force|Out-Null
if (-not (Test-Path (Join-Path $Root 'iroh-ssh.exe'))) { Copy-Item (Join-Path $source 'iroh-ssh.exe') $Root }
foreach($name in @('irohssh_ed25519','irohssh_ed25519.pub')) {
    $target=Join-Path (Join-Path $Root 'identity') $name
    if (-not (Test-Path $target)) { Copy-Item (Join-Path (Join-Path $source 'identity') $name) $target }
}
$info=(& (Join-Path $Root 'iroh-ssh.exe') info --key-dir (Join-Path $Root 'identity')|Out-String)
if ($LASTEXITCODE -ne 0 -or -not $info.Contains($endpoint)) { throw 'Preserved endpoint identity did not match; no switch performed' }
$watch=Join-Path $Root 'watch-connectivity-windows.ps1'
if (-not (Test-Path $watch)) { throw 'Watchdog must be staged before installation' }
Set-Service -Name sshd -StartupType Automatic
Start-Service -Name sshd
$old=Get-ScheduledTask -TaskName 'KhorBuild-UserConnectivity' -ErrorAction SilentlyContinue
if ($old) { Export-ScheduledTask -TaskName 'KhorBuild-UserConnectivity'|Set-Content (Join-Path $Root 'legacy-user-task.xml') }
$action=New-ScheduledTaskAction -Execute 'C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe' `
    -Argument ('-NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "'+$watch+'"')
$settings=New-ScheduledTaskSettingsSet -StartWhenAvailable -ExecutionTimeLimit ([TimeSpan]::Zero) `
    -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1) -MultipleInstances IgnoreNew
$taskPrincipal=New-ScheduledTaskPrincipal -UserId 'SYSTEM' -LogonType ServiceAccount -RunLevel Highest
Register-ScheduledTask -TaskName 'KhorBuild-Connectivity' -Action $action -Trigger (New-ScheduledTaskTrigger -AtStartup) `
    -Settings $settings -Principal $taskPrincipal -Force|Out-Null
# Switch in an independent SYSTEM task: the old transport will disconnect this
# SSH tunnel, so the transaction must survive the requesting SSH session.
$switch=Join-Path $Root 'switch-connectivity-windows.ps1'
if (-not (Test-Path $switch)) { throw 'Independent switch script was not staged' }
$switchAction=New-ScheduledTaskAction -Execute 'C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe' `
    -Argument ('-NoProfile -NonInteractive -ExecutionPolicy Bypass -File "'+$switch+'"')
$switchSettings=New-ScheduledTaskSettingsSet -ExecutionTimeLimit (New-TimeSpan -Minutes 5)
Register-ScheduledTask -TaskName 'KhorBuild-ConnectivitySwitch' -Action $switchAction -Settings $switchSettings `
    -Principal $taskPrincipal -Force|Out-Null
Start-ScheduledTask -TaskName 'KhorBuild-ConnectivitySwitch'
[ordered]@{switch_started=$true;endpoint=$endpoint;native_ssh_port=22;confirmation_deadline_seconds=180}|ConvertTo-Json
