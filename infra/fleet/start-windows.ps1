$ErrorActionPreference='Stop'
$root='C:\ProgramData\KhorBuild';$c=Get-Content "$root\bootstrap.json" -Raw -Encoding UTF8|ConvertFrom-Json
if(-not(Test-Path ($c.volume+'\home\NTUSER.DAT'))){
 # The profile may be initialized by the first supervised service logon.
 if(-not(Test-Path $c.virtual_disk)){throw 'Managed build disk is missing'}
}
if(-not(Get-DiskImage -ImagePath $c.virtual_disk).Attached){Mount-DiskImage -ImagePath $c.virtual_disk -NoDriveLetter|Out-Null}
$mounted=Get-Volume -FilePath ($c.volume+'\')
if($mounted.FileSystemLabel -ne 'KhorBuild' -or $mounted.Size -gt 115343360000){throw 'Unexpected managed volume'}
$runner=Join-Path $c.volume 'tools\runner-2.339.1\.runner'
if(-not(Test-Path $runner)){throw 'Register the isolated runner before enabling it'}
& "$root\supervisor\WindowsSupervisor.exe" run $root
exit $LASTEXITCODE
