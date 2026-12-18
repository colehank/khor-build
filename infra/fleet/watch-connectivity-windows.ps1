$ErrorActionPreference='Stop'
$ProgressPreference='SilentlyContinue'
$root=$PSScriptRoot
$mutex=New-Object Threading.Mutex($false,'Global\KhorBuildSystemConnectivity')
if (-not $mutex.WaitOne(0)) { exit 0 }
function Write-Log([string]$Message) {
    $path=Join-Path $root 'watchdog.log'
    if ((Test-Path $path) -and (Get-Item $path).Length -gt 2MB) { Move-Item $path ($path+'.previous') -Force }
    Add-Content -LiteralPath $path -Value ((Get-Date -Format o)+' '+$Message)
}
try {
    Write-Log 'SYSTEM connectivity watchdog started; using native sshd service port22'
    while ($true) {
        try {
            if ((Get-Service -Name sshd).Status -ne 'Running') { Start-Service -Name sshd }
            $exe=Join-Path $root 'iroh-ssh.exe'
            $running=@(Get-CimInstance Win32_Process -Filter "Name='iroh-ssh.exe'" | Where-Object {
                $_.ExecutablePath -eq $exe -and $_.CommandLine -match '\bserver\b'
            })
            if (-not $running.Count) {
                Write-Log 'starting iroh transport with existing endpoint identity'
                Start-Process -FilePath $exe -ArgumentList @('server','--persist','--ssh-port','22','--key-dir',(Join-Path $root 'identity')) `
                    -WindowStyle Hidden -RedirectStandardOutput (Join-Path $root 'iroh.stdout.log') -RedirectStandardError (Join-Path $root 'iroh.stderr.log') | Out-Null
            }
        } catch { Write-Log $_.Exception.Message }
        Start-Sleep -Seconds 10
    }
} finally { $mutex.ReleaseMutex();$mutex.Dispose() }
