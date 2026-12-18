$ErrorActionPreference='Stop'
foreach($name in @('PYTHONPATH','PYTHONHOME','PYTHONSTARTUP','PYTHONUSERBASE')){
 Remove-Item ('Env:\'+$name) -ErrorAction SilentlyContinue
}
& 'E:\KhorBuild\volume\tools\python\python.exe' -I -S (Join-Path $PSScriptRoot 'gate.py') complete
exit $LASTEXITCODE
