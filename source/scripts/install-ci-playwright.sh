#!/usr/bin/env bash
set -euo pipefail

# A slow archive can leave the previous dependency install finishing when
# Playwright retries. Let apt wait for its lock, never unlink it or kill dpkg.
# Keep download stalls inside the existing per-mirror timeout and reject a
# partial index even on the fallback archive.
printf '%s\n' 'APT::Update::Error-Mode "any";' 'DPkg::Lock::Timeout "90";' \
    'Acquire::http::Timeout "30";' 'Acquire::https::Timeout "30";' 'Acquire::Retries "2";' |
    sudo tee /etc/apt/apt.conf.d/99-khor-browser-index >/dev/null

# Playwright and the fonts use the Ubuntu archives only. A hosted runner
# also carries unrelated vendor feeds (e.g. Microsoft) which can return
# HTTP 403. Keep strict index checks for every archive we actually use.
if [[ ${GITHUB_ACTIONS:-} == true && -s /etc/apt/sources.list.d/ubuntu.sources ]]; then
    trap 'sudo rm -f /etc/apt/apt.conf.d/99-khor-browser-sources' EXIT
    printf '%s\n' 'Dir::Etc::sourcelist "/etc/apt/sources.list.d/ubuntu.sources";' \
        'Dir::Etc::sourceparts "-";' |
        sudo tee /etc/apt/apt.conf.d/99-khor-browser-sources >/dev/null
fi

install_browsers() {
    local archive=$1
    shift
    local sources
    for sources in /etc/apt/apt-mirrors.txt /etc/apt/sources.list /etc/apt/sources.list.d/*.list /etc/apt/sources.list.d/*.sources; do
        [ -f "$sources" ] || continue
        sudo sed -i -E "s|https?://([[:alnum:]-]+\\.)*archive\\.ubuntu\\.com/ubuntu|$archive|g" "$sources" || return
    done
    timeout --kill-after=30s 15m bash -ec '
        node node_modules/playwright-core/cli.js install --with-deps "$@"
        if [ "${KHOR_LAB_CJK_FONTS:-0}" = 1 ]; then
            sudo apt-get install --no-install-recommends -y fonts-noto-cjk
        fi
    ' bash "$@"
}

install_browsers https://archive.ubuntu.com/ubuntu "$@" ||
    install_browsers https://azure.archive.ubuntu.com/ubuntu "$@"
