"""Builder-only mirrors and a reconnecting, loopback-only cluster egress tunnel."""
from pathlib import Path
import pwd
import subprocess
import time
import urllib.error
import urllib.request


def probe(host):
    def pid():
        return subprocess.check_output(['/bin/systemctl', 'show', 'khor-build-egress.service', '--property=MainPID', '--value'], text=True).strip()
    before = pid()
    if before == '0':
        raise RuntimeError('Build egress is not running')
    subprocess.run(['/bin/systemctl', 'kill', '--signal=KILL', '--kill-who=main', 'khor-build-egress.service'], check=True)
    deadline = time.monotonic() + 25
    while time.monotonic() < deadline:
        after = pid()
        if after not in {'0', before}:
            break
        time.sleep(0.5)
    else:
        raise RuntimeError('Build egress did not reconnect after its process was killed')
    proxy = environment(host)['https_proxy']
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({'http': proxy, 'https': proxy}))
    checks = []
    for url in ['https://api.github.com', 'https://rsproxy.cn/index/config.json',
                'https://mirrors.aliyun.com/pypi/simple/pip/']:
        started = time.monotonic()
        request = urllib.request.Request(url, headers={'User-Agent': 'khor-egress-probe'})
        deadline = time.monotonic() + 25
        while True:
            try:
                with opener.open(request, timeout=8) as response:
                    checks.append({'url': url, 'status': response.status, 'seconds': round(time.monotonic()-started, 3)})
                break
            except (urllib.error.URLError, TimeoutError):
                if time.monotonic() >= deadline:
                    raise
                time.sleep(0.5)
    return {'proxy': proxy, 'process_restarted': before != after, 'checks': checks}


def environment(host):
    proxy = 'http://127.0.0.1:' + ('17891' if host == 'turing' else '17890')
    bypass = 'localhost,127.0.0.1,::1,192.168.10.103,172.16.185.103'
    return {
        'http_proxy': proxy, 'https_proxy': proxy, 'HTTP_PROXY': proxy, 'HTTPS_PROXY': proxy,
        'no_proxy': bypass, 'NO_PROXY': bypass,
        'RUSTUP_DIST_SERVER': 'https://mirrors.ustc.edu.cn/rust-static',
        'RUSTUP_UPDATE_ROOT': 'https://rsproxy.cn/rustup',
        'npm_config_registry': 'https://registry.npmmirror.com',
        'PIP_INDEX_URL': 'https://mirrors.aliyun.com/pypi/simple/',
        'PIP_DISABLE_PIP_VERSION_CHECK': '1',
    }


def install(host, operator_uid):
    if host == 'turing':
        from egress_dns import refresh
        refresh()
        # A separate loopback-only Squid instance uses Turing's working direct
        # egress. Leave the existing Squid ACLs and Clash routing untouched.
        Path('/etc/khor-build/egress-squid.conf').write_text('''http_port 127.0.0.1:17891
hosts_file /etc/khor-build/egress-hosts
dns_v4_first on
connect_timeout 10 seconds
forward_timeout 30 seconds
negative_dns_ttl 15 seconds
positive_dns_ttl 2 minutes
visible_hostname khor-turing-egress
pid_filename none
access_log none
cache_log /dev/null
cache_store_log none
cache deny all
cache_mem 16 MB
memory_pools off
shutdown_lifetime 1 seconds
acl local src 127.0.0.1/32
acl safe port 80 443
acl tls port 443
acl tunnel method CONNECT
http_access deny !safe
http_access deny tunnel !tls
http_access allow local
http_access deny all
''')
        Path('/etc/systemd/system/khor-build-egress.service').write_text('''[Unit]
Description=Loopback-only Khor build egress proxy
After=network-online.target
Wants=network-online.target
StartLimitIntervalSec=0
[Service]
User=proxy
Group=proxy
ExecStart=/usr/sbin/squid -N -f /etc/khor-build/egress-squid.conf -n khorbuildegress
ExecReload=/bin/kill -HUP $MAINPID
Restart=always
RestartSec=5
NoNewPrivileges=yes
CapabilityBoundingSet=
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes
TasksMax=64
MemoryLimit=256M
CPUQuota=50%
[Install]
WantedBy=multi-user.target
''')
        subprocess.run(['/usr/sbin/squid', '-k', 'parse', '-f', '/etc/khor-build/egress-squid.conf', '-n', 'khorbuildegress'], check=True, capture_output=True)
        subprocess.run(['/bin/systemctl', 'daemon-reload'], check=True)
        subprocess.run(['/bin/systemctl', 'enable', '--now', 'khor-build-egress.service'], check=True)
        subprocess.run(['/bin/systemctl', 'reload', 'khor-build-egress.service'], check=True)
        Path('/etc/systemd/system/khor-build-github-route.service').write_text('''[Unit]
Description=Refresh verified official GitHub address for the build proxy
After=network-online.target
[Service]
Type=oneshot
ExecStart=/usr/bin/python3 -I -S /opt/khor-build/current/egress_dns.py
TimeoutStartSec=90
Nice=19
''')
        Path('/etc/systemd/system/khor-build-github-route.timer').write_text('''[Unit]
Description=Refresh build-only GitHub routing
[Timer]
OnBootSec=30
OnUnitInactiveSec=10min
[Install]
WantedBy=timers.target
''')
        subprocess.run(['/bin/systemctl', 'daemon-reload'], check=True)
        subprocess.run(['/bin/systemctl', 'enable', '--now', 'khor-build-github-route.timer'], check=True)
        user = pwd.getpwuid(operator_uid)
        home = Path(user.pw_dir)
        keys = home / '.ssh/khor-build-cluster'
        binary = home / 'khor-build/cache/downloads/runner-2.339.1/iroh-ssh.linux'
        mac_unit = Path('/etc/systemd/system/khor-build-mac-egress.service')
        previous_mac_unit = mac_unit.read_text() if mac_unit.exists() else ''
        mac_unit.write_text('''[Unit]
Description=Khor Mac egress over authenticated iroh SSH
After=network-online.target remote-fs.target khor-build-egress.service
Wants=network-online.target khor-build-egress.service
StartLimitIntervalSec=0
[Service]
User={user}
WorkingDirectory=/
ExecStart=/usr/bin/ssh -NT -o BatchMode=yes -o IdentitiesOnly=yes -o StrictHostKeyChecking=yes -o ExitOnForwardFailure=yes -o ConnectTimeout=25 -o ServerAliveInterval=15 -o ServerAliveCountMax=3 -o UserKnownHostsFile={keys}/known_hosts -i {keys}/id_ed25519 -o "ProxyCommand={binary} proxy %%h:%%p" -R 127.0.0.1:17890:127.0.0.1:17891 -R 127.0.0.1:17443:ssh.github.com:443 z9@3d19499022b2398e38e308a054647520183c95b6b3486cece556df04a730de3e
Restart=always
RestartSec=5
NoNewPrivileges=yes
CapabilityBoundingSet=
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes
TasksMax=64
MemoryLimit=256M
CPUQuota=50%
[Install]
WantedBy=multi-user.target
'''.format(user=user.pw_name, keys=keys, binary=binary))
        subprocess.run(['/bin/systemctl', 'daemon-reload'], check=True)
        # Optional escape hatch, not a dependency of the dedicated Mac runner.
        # On this path the persistent iroh tunnel drops connections under load.
        if Path('/etc/khor-build/mac-egress-enabled').is_file():
            subprocess.run(['/bin/systemctl', 'enable', '--now', 'khor-build-mac-egress.service'], check=True)
            if previous_mac_unit != mac_unit.read_text():
                subprocess.run(['/bin/systemctl', 'restart', 'khor-build-mac-egress.service'], check=True)
        else:
            subprocess.run(['/bin/systemctl', 'disable', '--now', 'khor-build-mac-egress.service'], check=True)
        return
    user = pwd.getpwuid(operator_uid)
    keys = Path(user.pw_dir) / '.ssh/khor-build-cluster'
    # The shared NFS home is root-squashed. SSH reads these files after systemd
    # changes to the operator UID. Its forwarding-only key is never the CI key.
    unit = '''[Unit]
Description=Khor cluster egress through Turing
After=network-online.target remote-fs.target
Wants=network-online.target
StartLimitIntervalSec=0

[Service]
User={user}
WorkingDirectory=/
ExecStart=/usr/bin/ssh -NT -o BatchMode=yes -o IdentitiesOnly=yes -o StrictHostKeyChecking=yes -o ExitOnForwardFailure=yes -o ConnectTimeout=10 -o ServerAliveInterval=15 -o ServerAliveCountMax=3 -o UserKnownHostsFile={keys}/known_hosts -i {keys}/id_ed25519 -L 127.0.0.1:17890:127.0.0.1:17891 -L 127.0.0.1:17443:ssh.github.com:443 {user}@192.168.10.103
Restart=always
RestartSec=5
NoNewPrivileges=yes
CapabilityBoundingSet=
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes
UMask=0077
TasksMax=16
MemoryMax=64M
CPUQuota=25%

[Install]
WantedBy=multi-user.target
'''.format(user=user.pw_name, keys=keys)
    Path('/etc/systemd/system/khor-build-egress.service').write_text(unit)
    subprocess.run(['/bin/systemctl', 'daemon-reload'], check=True)
    subprocess.run(['/bin/systemctl', 'enable', '--now', 'khor-build-egress.service'], check=True)
    subprocess.run(['/bin/systemctl', 'restart', 'khor-build-egress.service'], check=True)
