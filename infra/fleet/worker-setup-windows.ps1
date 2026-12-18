$ErrorActionPreference='Stop';$ProgressPreference='SilentlyContinue'
$root='C:\ProgramData\KhorBuild';$c=Get-Content "$root\config\policy.json" -Raw -Encoding UTF8|ConvertFrom-Json
$volume=$c.storage_root
& 'C:\Program Files\Git\cmd\git.exe' config --global url.ssh://git@ssh.github.com:443/colehank/khor.insteadOf https://github.com/colehank/khor
if($LASTEXITCODE){throw 'Cannot configure source transport'}
& 'C:\Program Files\Git\cmd\git.exe' config --global remote.origin.promisor true
& 'C:\Program Files\Git\cmd\git.exe' config --global remote.origin.partialclonefilter blob:none
& "$volume\tools\rustup-init.exe" -y --no-modify-path --profile minimal --default-toolchain 1.95.0
if($LASTEXITCODE){throw 'Rust toolchain installation failed'}
& "$env:CARGO_HOME\bin\rustup.exe" component add rustfmt clippy
if($LASTEXITCODE){throw 'Rust component installation failed'}
$cargo=Join-Path $env:CARGO_HOME 'config.toml'
[IO.File]::WriteAllText($cargo,"[source.crates-io]`nreplace-with = 'rsproxy-sparse'`n[source.rsproxy-sparse]`nregistry = 'sparse+https://rsproxy.cn/index/'`n[net]`ngit-fetch-with-cli = true`n",(New-Object Text.UTF8Encoding($false)))
& "$volume\cache\cargo\bin\rustc.exe" --version
if($LASTEXITCODE){throw 'Rust executable validation failed'}
