"""Pin only the build proxy's GitHub route to a live, official TLS-verified IP."""
import ipaddress
import json
from pathlib import Path
import socket
import ssl
import subprocess
import urllib.request


def refresh():
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    with opener.open(urllib.request.Request('https://api.github.com/meta', headers={'User-Agent': 'khor-build-route'}), timeout=10) as response:
        ranges = [ipaddress.ip_network(value) for value in json.load(response)['web']]
    target = Path('/etc/khor-build/egress-hosts')
    candidates = [target.read_text().split()[0]] if target.exists() else []
    candidates += ['140.82.112.3', '140.82.113.3']
    candidates += [item[4][0] for item in socket.getaddrinfo('github.com', 443, socket.AF_INET, socket.SOCK_STREAM)]
    candidates += [str(net.network_address) for net in ranges if net.version == 4 and net.prefixlen == 32][:8]
    for address in dict.fromkeys(candidates):
        if not any(ipaddress.ip_address(address) in net for net in ranges):
            continue
        try:
            with socket.create_connection((address, 443), timeout=4) as raw:
                with ssl.create_default_context().wrap_socket(raw, server_hostname='github.com') as connection:
                    connection.sendall(b'HEAD / HTTP/1.1\r\nHost: github.com\r\nConnection: close\r\n\r\n')
                    if not connection.recv(256).startswith(b'HTTP/1.1 200 '):
                        continue
        except (OSError, ssl.SSLError):
            continue
        target = Path('/etc/khor-build/egress-hosts')
        text = address + ' github.com\n'
        if not target.exists() or target.read_text() != text:
            temporary = target.with_suffix('.new')
            temporary.write_text(text)
            temporary.chmod(0o644)
            temporary.replace(target)
            active = subprocess.run(['/bin/systemctl', 'is-active', '--quiet', 'khor-build-egress.service'])
            can_reload = subprocess.check_output(['/bin/systemctl', 'show', 'khor-build-egress.service', '--property=CanReload', '--value'], text=True).strip()
            if active.returncode == 0 and can_reload == 'yes':
                subprocess.run(['/bin/systemctl', 'reload', 'khor-build-egress.service'], check=True)
        print('Build-only github.com route verified against GitHub metadata and TLS: ' + address)
        return
    raise RuntimeError('No reachable TLS-verified official GitHub address; previous route retained')


if __name__ == '__main__':
    refresh()
