param([Parameter(Mandatory=$true)][ValidateSet('register','probe','start','stop','verify')][string]$Action,$Request)
$ErrorActionPreference='Stop';$ProgressPreference='SilentlyContinue'
if([Security.Principal.WindowsIdentity]::GetCurrent().User.Value -ne 'S-1-5-18'){throw 'SYSTEM controller required'}
$root='C:\ProgramData\KhorBuild';$c=Get-Content "$root\bootstrap.json" -Raw -Encoding UTF8|ConvertFrom-Json
$release=(Get-Content "$root\current.txt" -Raw -Encoding UTF8).Trim();$volume=$c.volume
$runner=Join-Path $volume 'tools\runner-2.339.1';$utf8=New-Object Text.UTF8Encoding($false)
function Is-Running{$task=Get-ScheduledTask -TaskName KhorBuild-Runner -ErrorAction SilentlyContinue;return ($task -and $task.State -eq 'Running')}
function Bounded([string[]]$Command){
 [IO.File]::WriteAllText("$root\config\setup-command.json",(ConvertTo-Json -InputObject $Command -Compress),$utf8)
 & "$root\supervisor\WindowsSupervisor.exe" setup $root
 if($LASTEXITCODE){throw ('Bounded worker setup failed: '+$LASTEXITCODE)}
}
switch($Action){
 'stop'{Stop-ScheduledTask KhorBuild-Runner;@{stopped=$true}|ConvertTo-Json}
 'start'{
  if(-not(Test-Path "$runner\.runner")){throw 'Isolated runner is not registered'}
  Start-ScheduledTask KhorBuild-Runner
  @{started=$true}|ConvertTo-Json
 }
 'verify'{
  $task=Get-ScheduledTask KhorBuild-Runner
  @{task_state=$task.State.ToString();registered=(Test-Path "$runner\.runner");status=$(if(Test-Path "$root\status\resource.json"){Get-Content "$root\status\resource.json" -Raw -Encoding UTF8|ConvertFrom-Json}else{$null})}|ConvertTo-Json -Depth 6
 }
 'probe'{
  if(Is-Running){throw 'Probe only a stopped idle runner'}
  & "$root\supervisor\WindowsSupervisor.exe" probe $root
  if($LASTEXITCODE){throw 'Windows kernel constraint probe failed'}
  Get-Content "$root\control\job-probe.json" -Raw
 }
 'register'{
  if(Is-Running){throw 'Stop the idle runner before provisioning'}
  $envPath="$root\config\worker-env.json"
  $environment=Get-Content $envPath -Raw -Encoding UTF8|ConvertFrom-Json
  if($Request.reconfigure){
   $backup=Join-Path $volume ('admin\runner-identity-'+[Guid]::NewGuid().ToString('N'))
   New-Item -ItemType Directory $backup|Out-Null
   foreach($name in @('.runner','.credentials','.credentials_rsaparams','.env','.path')){
    if(Test-Path "$runner\$name"){Move-Item "$runner\$name" $backup}
   }
  }
  if($Request.source_key){
   [IO.File]::WriteAllText("$root\config\github-source-key",$Request.source_key,$utf8)
   $environment|Add-Member -Force NoteProperty GIT_SSH_COMMAND ('"C:/Program Files/Git/usr/bin/ssh.exe" -F C:/ProgramData/KhorBuild/config/ssh-empty.conf -i C:/ProgramData/KhorBuild/config/github-source-key -o BatchMode=yes -o IdentitiesOnly=yes -o IdentityAgent=none -o StrictHostKeyChecking=yes -o UserKnownHostsFile='+$release.Replace('\','/')+'/github-known-hosts -o GlobalKnownHostsFile=NUL')
   [IO.File]::WriteAllText("$root\config\ssh-empty.conf",'',$utf8)
  }
  try {
   [IO.File]::WriteAllText($envPath,($environment|ConvertTo-Json),$utf8)
   Bounded @('C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe','-NoProfile','-NonInteractive','-ExecutionPolicy','Bypass','-File',"$release\worker-setup-windows.ps1")
   if(-not(Test-Path "$runner\.runner")){
    if($Request.token -notmatch '^[A-Za-z0-9_=-]{10,256}$'){throw 'Missing scoped registration token'}
    & icacls.exe $runner /grant ("*"+$c.account_sid+':(OI)(CI)M')|Out-Null
    if($LASTEXITCODE){throw 'Cannot prepare registration directory'}
    $environment|Add-Member -Force NoteProperty ACTIONS_RUNNER_INPUT_TOKEN $Request.token
    [IO.File]::WriteAllText($envPath,($environment|ConvertTo-Json),$utf8)
    Bounded @("$runner\bin\Runner.Listener.exe",'configure','--unattended','--replace','--url','https://github.com/colehank/khor-build','--name','khor-fleet-win','--labels','khor-fleet,khor-windows-x64','--no-default-labels','--disableupdate','--work',"$volume\work")
   }
  }finally{
   $environment.PSObject.Properties.Remove('ACTIONS_RUNNER_INPUT_TOKEN')
   [IO.File]::WriteAllText($envPath,($environment|ConvertTo-Json),$utf8)
   & icacls.exe $runner /setowner '*S-1-5-18' /T /C|Out-Null
   & icacls.exe $runner /reset /T /C|Out-Null
   New-Item -ItemType Directory "$runner\_diag" -Force|Out-Null
   & icacls.exe "$runner\_diag" /grant ("*"+$c.account_sid+':(OI)(CI)M')|Out-Null
   if($LASTEXITCODE){throw 'Cannot protect runner after registration'}
  }
  @{registered=(Test-Path "$runner\.runner");runner_started=$false}|ConvertTo-Json
 }
}
