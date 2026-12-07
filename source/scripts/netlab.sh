#!/bin/sh
# Run the network lab (docs/NETLAB.md): every scenario in
# `crates/cli/tests/netlab.rs`, on a Linux box, and print the results.
#
#   scripts/netlab.sh [--on <ssh-host>] [<test-name-filter>...]
#
# Off Linux it runs on `--on` (default turing): the working tree is
# rsynced to that box and this script runs there. The lab
# needs Linux network namespaces, entered unprivileged through a user
# namespace; nothing here asks for root.
#
# On Turing, source and build output live in ~/khor-netlab. Other hosts
# use /tmp/khor-netlab-* by default. A Linux caller can set NETLAB_ROOT
# for build output, temporary state and logs. The lab uses scratch
# homes and never installs or updates running Khor. Missing tools come
# from the distribution's packages unpacked into $NETLAB_TOOLS (apt-get download, no root) when
# the box has none.
#
# Output: the `[netlab-result]` lines, as a table, and the full log
# in runs/ under NETLAB_ROOT, or /tmp/khor-netlab-run otherwise.
set -eu

HOST=turing
while [ $# -gt 0 ]; do
    case $1 in
        --on)
            [ $# -ge 2 ] || { echo 'netlab: --on needs an SSH host' >&2; exit 2; }
            HOST=$2; shift 2 ;;
        *) break ;;
    esac
done

if [ "$(uname -s)" != Linux ]; then
    REPO=$(cd "$(dirname "$0")/.." && pwd)
    if [ "$HOST" = turing ]; then
        ssh "$HOST" 'umask 077; mkdir -p "$HOME/khor-netlab/src/runner"'
        REMOTE_SRC=khor-netlab/src/runner
        remote='NETLAB_ROOT="$HOME/khor-netlab" sh "$HOME/khor-netlab/src/runner/scripts/netlab.sh"'
    else
        REMOTE_SRC=/tmp/khor-netlab-src
        remote='sh /tmp/khor-netlab-src/scripts/netlab.sh'
    fi
    rsync -a --delete --exclude /target --exclude node_modules --exclude .git \
        --exclude /apps/gui/dist "$REPO/" "$HOST:$REMOTE_SRC/"
    for arg do
        # The sentinel preserves trailing newlines through command substitution.
        quoted=$(printf '%sX' "$arg" | sed "s/'/'\\\\''/g")
        quoted=${quoted%X}
        remote="$remote '$quoted'"
    done
    exec ssh "$HOST" "$remote"
fi

THREADS=${NETLAB_TEST_THREADS:-8}
case "$THREADS" in
    ''|0|*[!0-9]*) echo 'netlab: NETLAB_TEST_THREADS must be positive' >&2; exit 2 ;;
esac
DIAGNOSTIC_FEATURE=
case ${NETLAB_DIAGNOSTICS:-0} in
    0) ;;
    1|lifecycle) DIAGNOSTIC_FEATURE=--features=net-diagnostics ;;
    *) echo 'netlab: NETLAB_DIAGNOSTICS must be 0, 1 or lifecycle' >&2; exit 2 ;;
esac
SRC=$(cd "$(dirname "$0")/.." && pwd)
TOOLS=${NETLAB_TOOLS:-$HOME/khor-netlab/tools}
export PATH="$TOOLS/bin:$HOME/.cargo/bin:$PATH"
export CARGO_INCREMENTAL=0
if [ -z "${NETLAB_ROOT:-}" ] && [ "$(hostname -s)" = turing ]; then
    NETLAB_ROOT=$HOME/khor-netlab
fi
if [ -n "${NETLAB_ROOT:-}" ]; then
    export TMPDIR="$NETLAB_ROOT/t"
    mkdir -p "$TMPDIR"
    export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$NETLAB_ROOT/target}"
    RUN=${NETLAB_RUN_DIR:-$NETLAB_ROOT/runs}
else
    export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/tmp/khor-netlab-target/khor}"
    RUN=${NETLAB_RUN_DIR:-/tmp/khor-netlab-run}
fi

# nft and conntrack, unpacked from the distribution's packages.
if ! command -v nft >/dev/null 2>&1; then
    command -v apt-get >/dev/null || { echo "netlab: no nft and no apt-get to fetch it" >&2; exit 1; }
    mkdir -p "$TOOLS/debs" "$TOOLS/bin"
    (cd "$TOOLS/debs" && apt-get download nftables libnftables1 conntrack >/dev/null)
    for d in "$TOOLS"/debs/*.deb; do dpkg -x "$d" "$TOOLS/root"; done
    for b in nft conntrack; do
        cat >"$TOOLS/bin/$b" <<EOF
#!/bin/sh
R=$TOOLS/root
LD_LIBRARY_PATH=\$R/usr/lib/x86_64-linux-gnu\${LD_LIBRARY_PATH:+:\$LD_LIBRARY_PATH} exec \$R/usr/sbin/$b "\$@"
EOF
        chmod +x "$TOOLS/bin/$b"
    done
fi
command -v tc >/dev/null || [ -x /usr/sbin/tc ] || { echo "netlab: no tc (iproute2)" >&2; exit 1; }
export PATH="$PATH:/usr/sbin:/sbin"

mkdir -p "$RUN"
RUN=$(mktemp -d "$RUN/$(date +%Y%m%d-%H%M%S).XXXXXX")
BUILD_LOG="$RUN/build.log"
LOG="$RUN/scenarios.log"
if [ -n "$DIAGNOSTIC_FEATURE" ]; then
    export NETLAB_DIAGNOSTICS_DIR="$RUN/diagnostics"
fi
cd "$SRC"
# khor-web's build wants the face's index.html; the lab never serves the
# face, so a scratch copy without one gets a placeholder (the rsync
# above leaves apps/gui/dist alone).
# It names an index script (crates/web/build.rs reads the receipt off it).
if [ ! -f apps/gui/dist/index.html ] || ! grep -q '/assets/index-' apps/gui/dist/index.html; then
    mkdir -p apps/gui/dist/assets
    echo '// netlab: no face' >apps/gui/dist/assets/index-netlab.js
    echo '<!doctype html><title>netlab: no face</title><script type="module" src="/assets/index-netlab.js"></script>' >apps/gui/dist/index.html
fi
echo "netlab: building on $(hostname) (target $CARGO_TARGET_DIR)"
cargo_netlab() {
    if [ -n "$DIAGNOSTIC_FEATURE" ]; then
        set -- "$DIAGNOSTIC_FEATURE" "$@"
    fi
    nice -n 10 cargo test --locked -p khor-cli --test netlab "$@"
}
if cargo_netlab --no-run >"$BUILD_LOG" 2>&1; then
    grep -E '^(error|warning: unused)|Finished' "$BUILD_LOG" || true
else
    status=$?
    cat "$BUILD_LOG" >&2
    echo "netlab: build failed (log $BUILD_LOG)" >&2
    exit "$status"
fi
echo "netlab: running (log $LOG)"
# Scenarios run side by side: each lab is namespaces of its own.
# --nocapture: a green scenario's numbers are the point too.
status=0
cargo_netlab -- --test-threads "$THREADS" --nocapture "$@" >"$LOG" 2>&1 || status=$?

echo
echo "| scenario | today | measured |"
echo "|---|---|---|"
grep '^\[netlab-result\]' "$LOG" | sed 's/^\[netlab-result\] /| /; s/$/ |/' | sort
echo
grep -E '^test result|^test .* (FAILED|ok)$' "$LOG" || true
if [ "$status" -ne 0 ]; then
    cat "$LOG" >&2
    echo "netlab: scenarios failed (log $LOG)" >&2
    exit "$status"
fi
if ! grep -q '^\[netlab-result\]' "$LOG"; then
    echo "netlab: no scenario results; check the filters (log $LOG)" >&2
    exit 2
fi
