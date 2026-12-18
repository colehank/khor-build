$ErrorActionPreference='Stop'
$root='C:\ProgramData\KhorBuild'
$config=Get-Content "$root\bootstrap.json" -Raw|ConvertFrom-Json
$volume=$config.volume
$admin=Join-Path $volume 'admin'
$tools=Join-Path $volume 'tools'
foreach($p in @($admin,$tools)) {
 New-Item -ItemType Directory -Path $p -Force|Out-Null
 $acl=New-Object Security.AccessControl.DirectorySecurity
 $acl.SetSecurityDescriptorSddlForm('O:SYG:SYD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)')
 Set-Acl -LiteralPath $p -AclObject $acl
}
& icacls.exe $tools /grant ("*"+$config.account_sid+':(OI)(CI)RX')|Out-Null
if($LASTEXITCODE){throw 'Cannot protect tool root'}
$temp=Join-Path $admin 'tmp'
New-Item -ItemType Directory -Path $temp -Force|Out-Null
$env:TEMP=$temp;$env:TMP=$temp
$receipt="$root\control\vs-install.json"
try {
 $exe=Join-Path $admin 'vs_buildtools.exe'
 [Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12
 Invoke-WebRequest -UseBasicParsing -Uri 'https://aka.ms/vs/17/release/vs_buildtools.exe' -OutFile $exe
 $signature=Get-AuthenticodeSignature $exe
 if($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'CN=Microsoft Corporation'){throw 'Microsoft installer signature rejected'}
 $capacity=(Get-Volume -FilePath ($volume+'\')).SizeRemaining
 if($capacity -lt 30GB){throw 'Managed volume has less than 30 GiB available before setup'}
 @{state='installing';time=[DateTime]::UtcNow.ToString('o');sha256=(Get-FileHash $exe -Algorithm SHA256).Hash}|ConvertTo-Json|Set-Content $receipt
 $arguments=@('--quiet','--wait','--norestart','--nocache','--installPath',"$tools\vs2022",'--path',"cache=$admin\vs-cache",'--path',"shared=$tools\VSShared",'--add','Microsoft.VisualStudio.Component.VC.Tools.x86.x64','--add','Microsoft.VisualStudio.Component.Windows11SDK.26100')
 $p=Start-Process -FilePath $exe -ArgumentList $arguments -PassThru -Wait -WindowStyle Hidden
 if($p.ExitCode -notin @(0,3010)){throw ('Build Tools setup exit '+$p.ExitCode)}
 $vswhere="${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
 $instances=& $vswhere -all -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -format json|ConvertFrom-Json
 @{state='complete';exit_code=$p.ExitCode;reboot_required=($p.ExitCode -eq 3010);time=[DateTime]::UtcNow.ToString('o');instances=$instances;volume_free=(Get-Volume -FilePath ($volume+'\')).SizeRemaining}|ConvertTo-Json -Depth 6|Set-Content $receipt
} catch {
 @{state='failed';error=$_.Exception.Message;time=[DateTime]::UtcNow.ToString('o')}|ConvertTo-Json|Set-Content $receipt
 throw
}
