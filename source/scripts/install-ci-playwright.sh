#!/usr/bin/env bash
set -euo pipefail

# Prevent a partial apt update from installing versions from an old index.
printf '%s\n' 'APT::Update::Error-Mode "any";' |
    sudo tee /etc/apt/apt.conf.d/99-khor-browser-index >/dev/null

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

install_browsers https://azure.archive.ubuntu.com/ubuntu "$@" ||
    install_browsers https://archive.ubuntu.com/ubuntu "$@"
