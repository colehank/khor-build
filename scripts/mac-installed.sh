#!/bin/bash
# Run the product's package and installed-client checks on a disposable Mac.
set -euo pipefail
umask 077
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
export HOME="$RUNNER_TEMP/mac-fixture-home"
export KHOR_HOME="$HOME/store"
export KHOR_RUNTIME_DIR="$HOME/runtime"
export KHOR_AGENT_BUNDLE="$PWD/apps/agent/dist/khor-agent"
export KHOR_STARTUP_TRACE="$RUNNER_TEMP/mac-install-evidence/startup.tsv"
[[ ! -L "$HOME" && ! -L "$KHOR_RUNTIME_DIR" ]]
mkdir -p "$HOME" "$KHOR_RUNTIME_DIR"
evidence="$RUNNER_TEMP/mac-install-evidence"
ownership="$(id -u):700"
[[ "$(stat -f '%u:%Lp' "$HOME")" == "$ownership" ]]
[[ "$(stat -f '%u:%Lp' "$KHOR_RUNTIME_DIR")" == "$ownership" ]]
printf '%s\t%s\n' "$1" "$ownership" >>"$evidence/runtime-permissions.tsv"
case "$1" in
  frontend)
    export CARGO_TARGET_DIR="$RUNNER_TEMP/frontend-target"
    npm ci --prefix apps/agent
    node apps/agent/build.mjs "$TARGET" "$KHOR_AGENT_BUNDLE"
    npm ci --prefix apps/gui
    npm run build --prefix apps/gui
    python3 scripts/khor_lab/fixture_data.py .
    mkdir frontend
    cp -R apps/gui/dist frontend/dist
    cp -R apps/gui/src/gen frontend/gen
    cp apps/gui/dev/lab/data/world.generated.json frontend/lab-world.generated.json
    python3 scripts/release_manifest.py create --root frontend --kind frontend
    python3 scripts/release_manifest.py verify --root frontend
    cp frontend/receipt.json "$evidence/frontend.json"
    cargo clean --target-dir "$CARGO_TARGET_DIR"
    ;;
  package)
    cargo build --locked --release --target "$TARGET" -p khor-cli --bin khor --bin khor-server -p khor-node --bin khor-session-host
    mkdir -p apps/gui/src-tauri/binaries
    for name in khor khor-server khor-session-host; do
      cp "target/$TARGET/release/$name" "apps/gui/src-tauri/binaries/$name-$TARGET"
    done
    python3 scripts/apple_release.py mac-build --target "$TARGET" --signed false
    python3 scripts/mac_notarization.py package-build --target "$TARGET" --signed false
    python3 scripts/release_manifest.py verify --root mac-build
    cp mac-build/receipt.json "$evidence/package.json"
    cp mac-build/signed.txt "$evidence/signed.txt"
    ;;
  installed)
    packages=(mac-build/*.pkg)
    test "${#packages[@]}" -eq 1 && test -f "${packages[0]}"
    python3 scripts/check-desktop-installer.py --package "${packages[0]}" --output "$evidence/installation.json"
    python3 scripts/release_manifest.py verify --root mac-build
    ;;
  development)
    programs="target/$TARGET/release/bundle/macos/Khor.app/Contents/MacOS"
    python3 scripts/check-development-resident.py "$programs/khor-gui" "$programs/khor" \
      --report "$evidence/development-window" 2>&1 | tee "$evidence/development-window.log"
    ;;
  *) exit 2 ;;
esac
df -h "$RUNNER_TEMP"
