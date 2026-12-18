$ErrorActionPreference = 'Stop'
$root = 'C:\ProgramData\KhorBuild'
$config = Get-Content (Join-Path $root 'bootstrap.json') -Raw | ConvertFrom-Json
$utf8 = New-Object Text.UTF8Encoding($false)
$control = Join-Path $root 'control'
while ($true) {
    foreach ($file in @(Get-ChildItem (Join-Path $root 'requests') -Filter '*.json' -File)) {
        $reply = @{request=$file.BaseName;success=$false}
        $temporary = Join-Path $control ([Guid]::NewGuid().ToString('N'))
        try {
            if ($file.Length -gt 16777216 -or ($file.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Invalid request file' }
            $envelope = Get-Content $file.FullName -Raw | ConvertFrom-Json
            $body = [Convert]::FromBase64String($envelope.payload)
            $signature = [Convert]::FromBase64String($envelope.signature)
            New-Item -ItemType Directory -Path $temporary | Out-Null
            $sigFile = Join-Path $temporary 'request.sig'
            [IO.File]::WriteAllBytes($sigFile,$signature)
            $info = New-Object Diagnostics.ProcessStartInfo
            $info.FileName = $config.ssh_keygen
            $info.Arguments = '-Y verify -f "' + $control + '\allowed-signers" -I khor-deployer -n khor-build-deploy -s "' + $sigFile + '"'
            $info.UseShellExecute = $false
            $info.RedirectStandardInput = $true
            $info.RedirectStandardOutput = $true
            $info.RedirectStandardError = $true
            $process = [Diagnostics.Process]::Start($info)
            $process.StandardInput.BaseStream.Write($body,0,$body.Length)
            $process.StandardInput.Close()
            if (-not $process.WaitForExit(15000)) { $process.Kill(); throw 'Signature verification timed out' }
            if ($process.ExitCode -ne 0) { throw 'Owner signature rejected' }
            $request = $utf8.GetString($body) | ConvertFrom-Json
            $now = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
            if ($request.host -ne 'khor-build-win' -or [Math]::Abs($now - $request.issued_at) -gt 7200) { throw 'Wrong host or expired request' }
            if ($request.nonce -notmatch '^[a-f0-9]{32}$') { throw 'Invalid request nonce' }
            $nonce = Join-Path $control ('nonce-' + $request.nonce)
            $stream = [IO.File]::Open($nonce,[IO.FileMode]::CreateNew);$stream.Close()
            if ($request.action -eq 'deploy') {
                $release = Join-Path (Join-Path $root 'releases') $request.nonce
                New-Item -ItemType Directory -Path $release -Force | Out-Null
                foreach ($property in $request.files.PSObject.Properties) {
                    $relative = $property.Name
                    if ([IO.Path]::IsPathRooted($relative) -or (($relative -split '[\\/]') -contains '..')) { throw 'Invalid release path' }
                    $target = [IO.Path]::GetFullPath((Join-Path $release $relative))
                    if (-not $target.StartsWith($release+'\',[StringComparison]::OrdinalIgnoreCase)) { throw 'Release path escaped root' }
                    New-Item -ItemType Directory -Path ([IO.Path]::GetDirectoryName($target)) -Force | Out-Null
                    [IO.File]::WriteAllBytes($target,[Convert]::FromBase64String($property.Value))
                }
                $installer = Join-Path $release 'install-windows.ps1'
                if (-not (Test-Path $installer)) { throw 'Signed release has no Windows installer' }
                $output = & $installer -Release $release 2>&1 | Out-String
            } elseif ($request.action -in @('register','probe','start','stop','verify')) {
                $current = (Get-Content (Join-Path $root 'current.txt') -Raw).Trim()
                $driver = Join-Path $current 'host-windows.ps1'
                $output = & $driver -Action $request.action -Request $request 2>&1 | Out-String
            } else { throw 'Unsupported signed action' }
            $reply.success = $true
            $reply.output = $output
        } catch {
            $reply.error = $_.Exception.Message
        } finally {
            if (Test-Path $temporary) { Remove-Item $temporary -Recurse -Force }
            [IO.File]::WriteAllText((Join-Path (Join-Path $root 'responses') ($file.BaseName+'.json')),($reply|ConvertTo-Json -Depth 8),$utf8)
            Remove-Item $file.FullName -Force
        }
    }
    Start-Sleep -Seconds 3
}
