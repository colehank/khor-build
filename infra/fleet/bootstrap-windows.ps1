param(
    [Parameter(Mandatory=$true)][string]$DeploymentPublicKey,
    [Parameter(Mandatory=$true)][string]$ControllerSource,
    [Parameter(Mandatory=$true)][string]$BuildSshPublicKey
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Security
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = New-Object Security.Principal.WindowsPrincipal($identity)
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Run this one-time bootstrap in an Administrator PowerShell window.'
}
if (-not $DeploymentPublicKey.StartsWith('ssh-ed25519 ') -or -not $BuildSshPublicKey.StartsWith('ssh-ed25519 ')) { throw 'Missing public keys' }
$root = 'C:\ProgramData\KhorBuild'
$diskRoot = 'E:\KhorBuild'
$volume = Join-Path $diskRoot 'volume'
$disk = Join-Path $diskRoot 'workspace.vhdx'
$control = Join-Path $root 'control'
$requests = Join-Path $root 'requests'
$responses = Join-Path $root 'responses'
$account = 'KhorBuildSvc'
$sshKeygen = 'C:\Windows\System32\OpenSSH\ssh-keygen.exe'
if (-not (Test-Path $sshKeygen)) { throw 'Windows OpenSSH ssh-keygen is required for signature verification' }
if ((Get-Volume -DriveLetter E).FileSystem -ne 'NTFS') { throw 'The selected E: volume must be NTFS' }
if ((Get-Volume -DriveLetter E).SizeRemaining -lt 260GB) { throw 'E: does not meet the storage admission reserve' }
if ((Test-Path $root) -and -not (Test-Path (Join-Path $root 'bootstrap.json'))) {
    throw 'KhorBuild root already exists without our receipt; preserve and inspect it'
}
if ((Test-Path $diskRoot) -and -not (Test-Path (Join-Path $root 'bootstrap.json'))) {
    throw 'E:\KhorBuild already exists without our receipt; preserve and inspect it'
}
if (Get-LocalUser -Name $account -ErrorAction SilentlyContinue) {
    if (-not (Test-Path (Join-Path $root 'bootstrap.json'))) { throw 'Existing account was not created by this installer' }
} else {
    $bytes = New-Object byte[] 48
    $rng = [Security.Cryptography.RandomNumberGenerator]::Create()
    $rng.GetBytes($bytes)
    $password = [Convert]::ToBase64String($bytes) + '!kB9'
    New-LocalUser -Name $account -Password (ConvertTo-SecureString $password -AsPlainText -Force) `
        -Description 'Khor isolated build account' -PasswordNeverExpires -UserMayNotChangePassword | Out-Null
}
$user = Get-LocalUser -Name $account
$sid = $user.SID.Value
if (Get-LocalGroupMember -SID 'S-1-5-32-544' | Where-Object {$_.SID.Value -eq $sid}) {
    throw 'The build account must not be an administrator'
}
foreach ($directory in @($root,$control,$requests,$responses,$diskRoot)) {
    New-Item -ItemType Directory -Path $directory -Force | Out-Null
}
$utf8 = New-Object Text.UTF8Encoding($false)
$operatorSid = $identity.User.Value
function Protect-Root([string]$Path) {
    $acl = New-Object Security.AccessControl.DirectorySecurity
    $acl.SetSecurityDescriptorSddlForm('D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)')
    Set-Acl -LiteralPath $Path -AclObject $acl
}
Protect-Root $root
foreach ($directory in @($control,$requests,$responses)) { Protect-Root $directory }
& icacls.exe $requests /grant "*${operatorSid}:(OI)(CI)M" | Out-Null
& icacls.exe $responses /grant "*${operatorSid}:(OI)(CI)RX" | Out-Null
if ($password) {
    $protected = [Security.Cryptography.ProtectedData]::Protect($utf8.GetBytes($password),$null,[Security.Cryptography.DataProtectionScope]::LocalMachine)
    [IO.File]::WriteAllBytes((Join-Path $control 'account-secret.bin'),$protected)
    $password = $null
}
if (-not (Test-Path $disk)) {
    New-Item -ItemType Directory -Path $volume -Force | Out-Null
    if (@(Get-ChildItem -LiteralPath $volume -Force).Count) { throw 'The managed mount directory must be empty before disk creation' }
    # 110000 MiB = 115343360000 bytes. Dynamic allocation avoids occupying it upfront.
    # The remaining space below the user's 120000000000-byte budget covers VHDX
    # metadata and the small protected controller, which are monitored separately.
    $commands = @(
        "create vdisk file=`"$disk`" maximum=110000 type=expandable",
        "select vdisk file=`"$disk`"",'attach vdisk','create partition primary',
        'format fs=ntfs label=KhorBuild quick',"assign mount=`"$volume`"",'exit'
    ) -join "`r`n"
    $diskpartFile = Join-Path $control 'create-volume.txt'
    [IO.File]::WriteAllText($diskpartFile,$commands,[Text.Encoding]::ASCII)
    $diskOutput = & diskpart.exe /s $diskpartFile 2>&1 | Out-String
    [IO.File]::WriteAllText((Join-Path $control 'diskpart-create.log'),$diskOutput,$utf8)
    if ($LASTEXITCODE -ne 0) { throw 'DiskPart failed; see the protected diskpart-create.log' }
}
$mounted = Get-Volume -FilePath ($volume+'\') -ErrorAction Stop
if ($mounted.FileSystem -ne 'NTFS' -or $mounted.FileSystemLabel -ne 'KhorBuild' -or
    $mounted.UniqueId -eq (Get-Volume -DriveLetter E).UniqueId -or
    $mounted.Size -gt 115343360000 -or $mounted.Size -lt 110000000000) {
    throw 'The mount is not the expected managed virtual volume; no runner will be enabled'
}
Protect-Root $volume
foreach ($name in @('home','work','cache','tools','logs','tmp')) {
    $directory = Join-Path $volume $name
    New-Item -ItemType Directory -Path $directory -Force | Out-Null
    Protect-Root $directory
    & icacls.exe $directory /grant "*${sid}:(OI)(CI)M" | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "Cannot grant worker access to $directory" }
}
Protect-Root $diskRoot
& icacls.exe $diskRoot /grant "*${sid}:RX" | Out-Null
& icacls.exe $volume /grant "*${sid}:RX" | Out-Null
[IO.File]::WriteAllText((Join-Path $control 'allowed-signers'),('khor-deployer ' + $DeploymentPublicKey.Trim() + "`n"),$utf8)
[IO.File]::WriteAllText((Join-Path $root 'controller.ps1'),$ControllerSource,$utf8)
$metadata = [ordered]@{schema=1;host='khor-build-win';account=$account;account_sid=$sid;operator_sid=$operatorSid;root=$root;disk_root=$diskRoot;volume=$volume;virtual_disk=$disk;virtual_disk_mib=110000;managed_total_limit_bytes=120000000000;ssh_keygen=$sshKeygen;runner_started=$false}
[IO.File]::WriteAllText((Join-Path $root 'bootstrap.json'),($metadata|ConvertTo-Json -Depth 5),$utf8)
$action = New-ScheduledTaskAction -Execute 'C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe' `
    -Argument ('-NoProfile -ExecutionPolicy Bypass -File "' + $root + '\controller.ps1"')
$trigger = New-ScheduledTaskTrigger -AtStartup
$taskPrincipal = New-ScheduledTaskPrincipal -UserId 'SYSTEM' -LogonType ServiceAccount -RunLevel Highest
$settings = New-ScheduledTaskSettingsSet -StartWhenAvailable -ExecutionTimeLimit ([TimeSpan]::Zero) `
    -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1)
Register-ScheduledTask -TaskName 'KhorBuild-Control' -Action $action -Trigger $trigger -Principal $taskPrincipal -Settings $settings -Force | Out-Null
Start-ScheduledTask -TaskName 'KhorBuild-Control'
# Preserve existing administrator keys and the existing sshd host identity.
# A SYSTEM-hosted sshd can manage the build account without a second desktop UAC.
$adminKeys = 'C:\ProgramData\ssh\administrators_authorized_keys'
if (-not (Test-Path $adminKeys)) { [IO.File]::WriteAllText($adminKeys,'',$utf8) }
$existingKeys = [IO.File]::ReadAllText($adminKeys)
$keyBody = ($BuildSshPublicKey.Trim() -split '\s+')[1]
if ($existingKeys -notmatch [regex]::Escape($keyBody)) {
    [IO.File]::AppendAllText($adminKeys,"`r`n"+$BuildSshPublicKey.Trim()+"`r`n",$utf8)
}
& icacls.exe $adminKeys /inheritance:r /grant:r '*S-1-5-18:F' '*S-1-5-32-544:F' | Out-Null
Set-Service -Name sshd -StartupType Automatic
Start-Service -Name sshd
$hostKey = & $sshKeygen -lf 'C:\ProgramData\ssh\ssh_host_ed25519_key.pub'
[ordered]@{ssh_host_key=$hostKey;controller_state=(Get-ScheduledTask -TaskName 'KhorBuild-Control').State.ToString();bootstrap_complete=$true;host='khor-build-win';account=$account;administrator=$false;workspace=$volume;virtual_capacity_bytes=115343360000;managed_limit_bytes=120000000000;runner_started=$false}|ConvertTo-Json
