"""Read PE64 import names without loading or executing the image."""
from pathlib import Path
import json
import hashlib
import mmap
import struct
import sys


def imports(path):
    with Path(path).open('rb') as stream, mmap.mmap(stream.fileno(), 0, access=mmap.ACCESS_READ) as data:
        def number(offset, fmt='I'):
            return struct.unpack_from('<' + fmt, data, offset)[0]

        def word(offset):
            end = data.find(b'\0', offset, min(len(data), offset + 65536))
            assert end >= offset
            return data[offset:end].decode('ascii', errors='replace')

        assert data[:2] == b'MZ'
        pe = number(0x3c)
        assert data[pe:pe + 4] == b'PE\0\0' and number(pe + 4, 'H') == 0x8664
        opt = pe + 24
        assert number(opt, 'H') == 0x20b
        sections = opt + number(pe + 20, 'H')
        headers = number(opt + 60)
        base = number(opt + 24, 'Q')

        def at(rva):
            if rva < headers:
                return rva
            for i in range(number(pe + 6, 'H')):
                section = sections + 40 * i
                size, start, raw_size, raw = struct.unpack_from('<IIII', data, section + 8)
                if start <= rva < start + max(size, raw_size):
                    result = raw + rva - start
                    assert 0 <= result < len(data)
                    return result
            raise ValueError(f'Unmapped PE RVA {rva:x}')

        def thunks(rva):
            names = []
            pos = at(rva)
            while value := number(pos, 'Q'):
                names.append({'ordinal': value & 0xffff} if value >> 63 else {'name': word(at(value) + 2)})
                pos += 8
            return names

        result = []
        for delay, index, width in [(False, 1, 20), (True, 13, 32)]:
            rva, size = struct.unpack_from('<II', data, opt + 112 + index * 8)
            if not rva or not size:
                continue
            pos = at(rva)
            for _ in range(size // width):
                values = struct.unpack_from('<' + 'I' * (width // 4), data, pos)
                if not any(values):
                    break
                if delay:
                    convert = lambda address: address if values[0] & 1 else address - base
                    name, table = convert(values[1]), convert(values[4])
                else:
                    name, table = values[3], values[0] or values[4]
                result.append({'dll': word(at(name)), 'delay': delay, 'symbols': thunks(table)})
                pos += width
        return result


def section_digests(path):
    with Path(path).open('rb') as stream, mmap.mmap(stream.fileno(), 0, access=mmap.ACCESS_READ) as data:
        pe = struct.unpack_from('<I', data, 0x3c)[0]
        count = struct.unpack_from('<H', data, pe + 6)[0]
        start = pe + 24 + struct.unpack_from('<H', data, pe + 20)[0]
        result = {}
        for i in range(count):
            pos = start + i * 40
            name = data[pos:pos + 8].rstrip(b'\0').decode('ascii')
            size, offset = struct.unpack_from('<II', data, pos + 16)
            assert offset + size <= len(data)
            result[name] = dict(bytes=size, sha256=hashlib.sha256(data[offset:offset + size]).hexdigest())
        assert '.text' in result
        return result


def prepare_common_controls(program, output):
    """Prepare this test's Windows activation resource, retaining every code byte."""
    import os
    import subprocess
    import xml.etree.ElementTree as ET

    assert os.name == 'nt'
    before = section_digests(program)
    tools = list((Path(os.environ['ProgramFiles(x86)']) / 'Windows Kits/10/bin').glob('*/x64/mt.exe'))
    assert tools, 'Windows SDK manifest tool unavailable'
    mt = sorted(tools, key=lambda p: p.parent.parent.name)[-1]
    extracted = output / 'compiled.manifest'
    result = subprocess.run([str(mt), f'-inputresource:{program};#1', '-out:' + str(extracted)],
                            capture_output=True, timeout=30)
    (output / 'manifest-extract.log').write_bytes(result.stdout + result.stderr)
    namespace = 'urn:schemas-microsoft-com:asm.v1'
    ET.register_namespace('', namespace)
    assembly = ET.fromstring(extracted.read_bytes()) if result.returncode == 0 else ET.Element(
        '{' + namespace + '}assembly', manifestVersion='1.0')
    identities = [e for e in assembly.iter() if e.attrib.get('name') == 'Microsoft.Windows.Common-Controls']
    if identities:
        assert len(identities) == 1 and identities[0].attrib.get('version') == '6.0.0.0'
    else:
        dependency = ET.SubElement(assembly, '{' + namespace + '}dependency')
        dependent = ET.SubElement(dependency, '{' + namespace + '}dependentAssembly')
        ET.SubElement(dependent, '{' + namespace + '}assemblyIdentity', {
            'type': 'win32', 'name': 'Microsoft.Windows.Common-Controls', 'version': '6.0.0.0',
            'processorArchitecture': '*', 'publicKeyToken': '6595b64144ccf1df', 'language': '*',
        })
        manifest = output / 'common-controls.manifest'
        ET.ElementTree(assembly).write(manifest, encoding='utf-8', xml_declaration=True)
        changed = subprocess.run([str(mt), '-manifest', str(manifest), f'-outputresource:{program};#1'],
                                 capture_output=True, timeout=30)
        (output / 'manifest-apply.log').write_bytes(changed.stdout + changed.stderr)
        assert changed.returncode == 0
    after = section_digests(program)
    assert {k: v for k, v in before.items() if k != '.rsrc'} == {
        k: v for k, v in after.items() if k != '.rsrc'
    }, 'Preparing the activation resource must preserve every original code and data section'
    return dict(compiledSections=before, preparedSections=after, alreadyActivated=bool(identities),
                originalCodeAndDataUnchanged=True)


if __name__ == '__main__':
    print(json.dumps(imports(sys.argv[1]), indent=2))
