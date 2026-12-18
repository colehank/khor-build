param([Parameter(Mandatory=$true)][string]$Release)
$ErrorActionPreference='Stop';$ProgressPreference='SilentlyContinue'
if([Security.Principal.WindowsIdentity]::GetCurrent().User.Value -ne 'S-1-5-18'){throw 'SYSTEM installation required'}
$root='C:\ProgramData\KhorBuild';$c=Get-Content "$root\bootstrap.json" -Raw -Encoding UTF8|ConvertFrom-Json
$volume=$c.volume;$tools=Join-Path $volume 'tools';$sid=$c.account_sid
if(Get-LocalGroupMember -SID 'S-1-5-32-544'|Where-Object {$_.SID.Value -eq $sid}){throw 'The worker must remain a non-administrator'}
if(-not(Get-LocalGroupMember -SID 'S-1-5-32-545'|Where-Object {$_.SID.Value -eq $sid})){
 Add-LocalGroupMember -SID 'S-1-5-32-545' -Member $c.account
}
$existing=Get-ScheduledTask -TaskName KhorBuild-Runner -ErrorAction SilentlyContinue
if($existing -and $existing.State -eq 'Running'){throw 'Stop the idle runner before changing its installation'}
function Protect([string]$path,[bool]$workerRead=$true){
 New-Item -ItemType Directory $path -Force|Out-Null
 $acl=New-Object Security.AccessControl.DirectorySecurity
 $acl.SetSecurityDescriptorSddlForm('O:SYG:SYD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)')
 Set-Acl $path $acl
 if($workerRead){& icacls.exe $path /grant ("*"+$sid+':(OI)(CI)RX')|Out-Null;if($LASTEXITCODE){throw 'ACL grant failed'}}
}
foreach($name in @('config','status','supervisor')){Protect (Join-Path $root $name)}
& icacls.exe $root /grant ("*"+$sid+':RX')|Out-Null
Protect $Release
Protect $tools
Protect (Join-Path $volume 'admin') $false
$archives=@{
 'runner.zip'='F9DB00513C1FD98332B2A58C3A4DDC9598074E90F729F465C71A3057048EC54D'
 'python.zip'='06B07D3DF1DD2634C2B08005E5A768BDE4918EA0F36CD6BBA21AE19136C9174E'
}
foreach($name in $archives.Keys){
 $archive=Join-Path $volume ('admin\downloads\'+$name)
 if((Get-FileHash $archive -Algorithm SHA256).Hash -ne $archives[$name]){throw "Pinned archive mismatch: $name"}
 $destination=Join-Path $tools $(if($name -eq 'runner.zip'){'runner-2.339.1'}else{'python-3.13.17'})
 if(-not(Test-Path "$destination\.khor-extracted")){Expand-Archive $archive $destination -Force;[IO.File]::WriteAllText("$destination\.khor-extracted",$archives[$name])}
}
if((Get-FileHash "$tools\rustup-init.exe" -Algorithm SHA256).Hash -ne '0DC87B5146CAE6CC2F7DD73BA0C44D5937CDBB50B3937D6A5BB3B9A8F303876B'){throw 'Rustup checksum mismatch'}
$python="$tools\python\python.exe"
if(-not(Test-Path $python)){
 $registry='HKLM:\Software\Python\PythonCore\3.13\InstallPath'
 if(Test-Path $registry){throw 'An existing machine Python must be inspected before installation'}
 $env:TEMP="$volume\admin\tmp";$env:TMP=$env:TEMP
 $installer="$tools\python-3.13.17\python-3.13.17-amd64.exe"
 $pythonArgs=@('/quiet',"TargetDir=$tools\python",'InstallAllUsers=1','Include_launcher=0','PrependPath=0','AssociateFiles=0','Shortcuts=0','Include_test=0','Include_doc=0','Include_tcltk=0','Include_pip=1')
 $p=Start-Process $installer -ArgumentList $pythonArgs -PassThru -Wait -WindowStyle Hidden
 if($p.ExitCode -notin @(0,3010)){throw ('Managed Python install failed: '+$p.ExitCode)}
}
& $python -I -c 'import ssl,tomllib; print(ssl.OPENSSL_VERSION)'
if($LASTEXITCODE){throw 'Managed Python unusable'}
if(-not(Test-Path "$tools\python\python3.exe")){Copy-Item $python "$tools\python\python3.exe"}
$sdk="$volume\cache\toolcache\Python\3.13.17"
New-Item -ItemType Directory $sdk -Force|Out-Null
if(-not(Test-Path "$sdk\x64")){New-Item -ItemType Junction -Path "$sdk\x64" -Target "$tools\python"|Out-Null}
if((Get-Item "$sdk\x64").Target -ne "$tools\python"){throw 'Unexpected Python cache junction'}
[IO.File]::WriteAllText("$sdk\x64.complete",'')
foreach($name in @('home','work','cache','logs','tmp')){New-Item -ItemType Directory (Join-Path $volume $name) -Force|Out-Null}
$profile='HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\'+$sid
$workerHome=Join-Path $volume 'home'
if((Get-LocalUser -Name $c.account).SID.Value -ne $sid){throw 'Build account identity changed'}
if(-not(Test-Path $profile)){
 if(-not('KhorProfileFactory' -as [type])){
  Add-Type @'
using System;using System.Text;using System.Runtime.InteropServices;
public static class KhorProfileFactory{
 [DllImport("userenv.dll",CharSet=CharSet.Unicode)]public static extern int CreateProfile(string sid,string name,StringBuilder path,uint capacity);
}
'@
 }
 $profileBuffer=New-Object Text.StringBuilder 260
 $profileResult=[KhorProfileFactory]::CreateProfile($sid,$c.account,$profileBuffer,260)
 if($profileResult){throw ('Windows profile initialization failed: '+$profileResult)}
}
if(Test-Path $profile){
 $old=(Get-ItemProperty $profile).ProfileImagePath
 if($old -eq ('C:\Users\'+$c.account)){
  # CreateProfile initializes the SID-specific hive and metadata. Move that
  # data before the account's first service logon, rather than inventing a
  # partially populated ProfileList registration.
  & robocopy.exe $old $workerHome /E /COPY:DAT /DCOPY:DAT /XJ /R:1 /W:1 /NFL /NDL /NJH /NJS|Out-Null
  if($LASTEXITCODE -gt 7){throw 'Cannot stage the initialized profile on E:'}
  $old=$workerHome
 }
 if($old -and $old -ne $workerHome){
  if($old -ne 'C:\Users\TEMP'){throw 'Unexpected worker profile; preserve and inspect'}
  # Only the isolated build account's failed temporary-profile registration is
  # repaired. Preserve the receipt and never delete the shared TEMP directory.
  Get-ItemProperty $profile|ConvertTo-Json -Depth 5|Set-Content ("$root\control\profile-before-repair-"+[Guid]::NewGuid().ToString('N')+'.json')
  $hive=[Microsoft.Win32.Registry]::Users.OpenSubKey($sid)
  if($hive){
   $hive.Close();$hive=$null
   # Registry-provider handles can survive an earlier failed provisioning
   # attempt in this long-lived controller. Release them before native unload.
   [GC]::Collect();[GC]::WaitForPendingFinalizers()
   $savedPreference=$ErrorActionPreference;$ErrorActionPreference='Continue'
   $unloadOutput=& reg.exe unload ('HKU\'+$sid) 2>&1|Out-String;$unloadCode=$LASTEXITCODE
   $ErrorActionPreference=$savedPreference
   if($unloadCode){throw ('Build profile is still in use; unload exit '+$unloadCode)}
  }
 }
}
if(-not(Test-Path "$workerHome\NTUSER.DAT")){
 Copy-Item 'C:\Users\Default\NTUSER.DAT' "$workerHome\NTUSER.DAT"
 & icacls.exe "$workerHome\NTUSER.DAT" /grant ("*"+$sid+':F')|Out-Null
 if($LASTEXITCODE){throw 'Cannot initialize the managed worker hive'}
}
if((Get-Item "$workerHome\NTUSER.DAT" -Force).Attributes -band [IO.FileAttributes]::ReparsePoint){throw 'Worker hive must not be a reparse point'}
if(Test-Path ($profile+'.bak')){
 $backup=(Get-ItemProperty ($profile+'.bak')).ProfileImagePath
 if($backup -ne $workerHome){throw 'Unexpected backup profile; preserve and inspect'}
 Get-ItemProperty ($profile+'.bak')|ConvertTo-Json -Depth 5|Set-Content ("$root\control\profile-backup-"+[Guid]::NewGuid().ToString('N')+'.json')
 Remove-Item ($profile+'.bak') -Recurse
}
New-Item $profile -Force|Out-Null
New-ItemProperty $profile ProfileImagePath -PropertyType ExpandString -Value $workerHome -Force|Out-Null
foreach($name in @('State','Flags','RefCount')){New-ItemProperty $profile $name -PropertyType DWord -Value 0 -Force|Out-Null}
$policy=@{}
foreach($property in (Get-Content "$Release\policy.json" -Raw -Encoding UTF8|ConvertFrom-Json).PSObject.Properties){$policy[$property.Name]=$property.Value}
if($policy.machine -ne 'khor-build-win' -or $policy.heavy_slots -ne 1 -or $policy.cpu_budget -le 0 -or $policy.memory_gib -le 0 -or $policy.storage_root -ne $volume -or $policy.managed_total_limit_bytes -ne 120000000000){throw 'Invalid signed Windows machine card'}
$policy.repository='colehank/khor-build';$policy.owner_id=72941250;$policy.workflow_path='.github/workflows/fleet.yml';$policy.workflow_commit=('0'*40);$policy.account_sid=$sid
$policy.worker_command=@("$tools\runner-2.339.1\bin\Runner.Listener.exe",'run','--startuptype','service')
$policy.external_storage_roots=@('C:\Program Files (x86)\Windows Kits\10','C:\Program Files (x86)\Microsoft Visual Studio\Installer');$policy.external_storage_overhead_bytes=1073741824
$utf8=New-Object Text.UTF8Encoding($false)
[IO.File]::WriteAllText("$root\config\policy.json",($policy|ConvertTo-Json -Depth 5),$utf8)
# Composite actions such as rust-toolchain require Git Bash. Keep usr\bin out
# of the compiler PATH so its link.exe cannot shadow the MSVC linker.
$env:PATH='C:\Program Files\Git\bin;C:\Windows\System32;C:\Windows;C:\Windows\System32\WindowsPowerShell\v1.0;C:\Windows\System32\OpenSSH;C:\Program Files\Git\cmd'
$dev='"'+$tools+'\vs2022\Common7\Tools\VsDevCmd.bat" -no_logo -arch=x64 -host_arch=x64 >nul && set'
$compileEnv=@{}
foreach($line in (& cmd.exe /d /s /c $dev)){
 if($line -match '^([^=]+)=(.*)$'){
  $envName=$matches[1];$envValue=$matches[2]
  if($envName -match '^(PATH|INCLUDE|LIB|LIBPATH|VCINSTALLDIR|VCToolsInstallDir|WindowsSdkDir|WindowsSDKVersion|UCRTVersion|UniversalCRTSdkDir)$'){$compileEnv[$envName]=$envValue}
 }
}
if(-not $compileEnv['VCToolsInstallDir']){throw 'MSVC environment was not initialized'}
$compileEnv['PATH']="$tools\python;$tools\python\Scripts;$volume\cache\cargo\bin;"+$compileEnv['PATH']
foreach($pair in @(
 @('CARGO_HOME',"$volume\cache\cargo"),@('RUSTUP_HOME',"$volume\cache\rustup"),@('CARGO_TARGET_DIR',"$volume\cache\targets"),
 @('CARGO_BUILD_JOBS',[string]$policy.cargo_jobs),@('RUST_TEST_THREADS',[string]$policy.test_threads),@('RUSTUP_DIST_SERVER','https://mirrors.ustc.edu.cn/rust-static'),@('RUSTUP_UPDATE_ROOT','https://rsproxy.cn/rustup'),
 @('RUNNER_TOOL_CACHE',"$volume\cache\toolcache"),@('AGENT_TOOLSDIRECTORY',"$volume\cache\toolcache"),
 @('PSExecutionPolicyPreference','RemoteSigned'),
 @('npm_config_cache',"$volume\cache\npm"),@('npm_config_registry','https://registry.npmmirror.com'),@('PIP_CACHE_DIR',"$volume\cache\pip"),@('PIP_INDEX_URL','https://mirrors.aliyun.com/pypi/simple/'),
 @('ACTIONS_RUNNER_HOOK_JOB_STARTED',"$Release\job-started.ps1"),@('ACTIONS_RUNNER_HOOK_JOB_COMPLETED',"$Release\job-completed.ps1"),@('GIT_TERMINAL_PROMPT','0')
)){$compileEnv[$pair[0]]=$pair[1]}
if(Test-Path "$root\config\github-source-key"){
 $keyAcl=New-Object Security.AccessControl.FileSecurity
 $keyAcl.SetSecurityDescriptorSddlForm('O:SYG:SYD:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FR;;;'+$sid+')')
 Set-Acl "$root\config\github-source-key" $keyAcl
 # Git's SSH also runs with the service token's stripped privileges; native
 # Windows OpenSSH exits 255 before emitting output with that token.
 $compileEnv['GIT_SSH_COMMAND']='"C:/Program Files/Git/usr/bin/ssh.exe" -F C:/ProgramData/KhorBuild/config/ssh-empty.conf -i C:/ProgramData/KhorBuild/config/github-source-key -o BatchMode=yes -o IdentitiesOnly=yes -o IdentityAgent=none -o StrictHostKeyChecking=yes -o UserKnownHostsFile='+$Release.Replace('\','/')+'/github-known-hosts -o GlobalKnownHostsFile=NUL'
}
[IO.File]::WriteAllText("$root\config\worker-env.json",($compileEnv|ConvertTo-Json),$utf8)
& C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe /nologo /platform:x64 /target:exe /optimize+ /reference:System.Security.dll /reference:System.Web.Extensions.dll "/out:$root\supervisor\WindowsSupervisor.exe" "$Release\WindowsSupervisor.cs"
if($LASTEXITCODE){throw 'Windows supervisor compilation failed'}
[IO.File]::WriteAllText("$root\current.txt",$Release,$utf8)
$action=New-ScheduledTaskAction -Execute 'C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe' -Argument ('-NoProfile -NonInteractive -ExecutionPolicy Bypass -File "'+$Release+'\start-windows.ps1"')
$principal=New-ScheduledTaskPrincipal -UserId SYSTEM -LogonType ServiceAccount -RunLevel Highest
$settings=New-ScheduledTaskSettingsSet -StartWhenAvailable -ExecutionTimeLimit ([TimeSpan]::Zero) -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1) -Priority 7
Register-ScheduledTask -TaskName KhorBuild-Runner -Action $action -Trigger (New-ScheduledTaskTrigger -AtStartup) -Principal $principal -Settings $settings -Force|Out-Null
@{installed=$true;runner_started=$false;python=$python;work="$volume\work"}|ConvertTo-Json
