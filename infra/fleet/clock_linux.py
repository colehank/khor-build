"""Offline nodes synchronize time over the private LAN with Turing's existing NTP."""
from pathlib import Path
import subprocess


def install(host):
    if host == 'turing':
        extra = Path('/etc/chrony/khor-build.conf')
        text = 'bindaddress 192.168.10.103\nallow 192.168.10.8/32\nallow 192.168.10.34/32\n'
        main = Path('/etc/chrony/chrony.conf')
        original = main.read_text().replace('include /etc/khor-build/chrony-server.conf', 'include /etc/chrony/khor-build.conf')
        main.write_text(original)
        include = 'include /etc/chrony/khor-build.conf'
        changed = not extra.exists() or extra.read_text() != text or include not in original
        if include not in original:
            backup = Path('/etc/khor-build/chrony.conf.before-khor')
            if not backup.exists():
                backup.write_text(original)
                backup.chmod(0o600)
            main.write_text(original + '\n# Private Khor builder time synchronization\n' + include + '\n')
        extra.write_text(text)
        active = subprocess.run(['/bin/systemctl', 'is-active', '--quiet', 'chrony.service'])
        if changed or active.returncode:
            subprocess.run(['/bin/systemctl', 'restart', 'chrony.service'], check=True)
    else:
        masked = subprocess.check_output(['/bin/systemctl', 'show', 'systemd-timesyncd.service', '--property=LoadState', '--value'], text=True).strip() == 'masked'
        if masked and Path('/usr/sbin/ntpd').exists():
            # Hinton already has ntpd and explicitly masks timesyncd. Retain
            # that daemon choice and add only the private upstream.
            main = Path('/etc/ntp.conf')
            original = main.read_text().replace('includefile /etc/khor-build/ntp-client.conf', 'includefile /etc/ntp/khor-build.conf')
            main.write_text(original)
            Path('/etc/ntp').mkdir(exist_ok=True)
            extra = Path('/etc/ntp/khor-build.conf')
            text = 'server 192.168.10.103 iburst prefer\n'
            include = 'includefile /etc/ntp/khor-build.conf'
            changed = not extra.exists() or extra.read_text() != text or include not in original
            if include not in original:
                backup = Path('/etc/khor-build/ntp.conf.before-khor')
                if not backup.exists():
                    backup.write_text(original)
                    backup.chmod(0o600)
                main.write_text(original + '\n' + include + '\n')
            extra.write_text(text)
            subprocess.run(['/bin/systemctl', 'enable', '--now', 'ntp.service'], check=True)
            if changed:
                subprocess.run(['/bin/systemctl', 'restart', 'ntp.service'], check=True)
            return
        directory = Path('/etc/systemd/timesyncd.conf.d')
        directory.mkdir(exist_ok=True)
        config = directory / 'khor-build.conf'
        text = '[Time]\nNTP=192.168.10.103\nFallbackNTP=\n'
        changed = not config.exists() or config.read_text() != text
        config.write_text(text)
        subprocess.run(['/usr/bin/timedatectl', 'set-ntp', 'true'], check=True)
        if changed:
            subprocess.run(['/bin/systemctl', 'restart', 'systemd-timesyncd.service'], check=True)
