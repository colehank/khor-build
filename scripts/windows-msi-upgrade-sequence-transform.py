"""Prepare one private MSI sequence diagnostic; never install or run a product."""
from pathlib import Path
import ctypes
import hashlib
import json
import os
import shutil


def digest(path):
    h = hashlib.sha256()
    with Path(path).open('rb') as f:
        for part in iter(lambda: f.read(1024 * 1024), b''):
            h.update(part)
    return h.hexdigest()


class DatabaseApi:
    def __init__(self):
        assert os.name == 'nt' and os.environ.get('GITHUB_ACTIONS') == 'true'
        self.api = ctypes.WinDLL('msi', use_last_error=True)
        u, text, ptr = ctypes.c_uint, ctypes.c_wchar_p, ctypes.POINTER(ctypes.c_uint)
        signatures = {
            'MsiOpenDatabaseW': ([text, text, ptr], u),
            'MsiCloseHandle': ([u], u),
            'MsiDatabaseOpenViewW': ([u, text, ptr], u),
            'MsiViewExecute': ([u, u], u),
            'MsiViewFetch': ([u, ptr], u),
            'MsiViewClose': ([u], u),
            'MsiRecordIsNull': ([u, u], ctypes.c_int),
            'MsiRecordGetStringW': ([u, u, text, ptr], u),
            'MsiDatabaseCommit': ([u], u),
            'MsiDatabaseGenerateTransformW': ([u, u, text, ctypes.c_int, ctypes.c_int], u),
            'MsiCreateTransformSummaryInfoW': ([u, u, text, ctypes.c_int, ctypes.c_int], u),
            'MsiDatabaseApplyTransformW': ([u, text, ctypes.c_int], u),
        }
        for name, (args, result) in signatures.items():
            function = getattr(self.api, name)
            function.argtypes, function.restype = args, result

    def check(self, name, *args):
        code = int(getattr(self.api, name)(*args))
        assert code == 0, (name, code)

    def open(self, path, writable=False):
        handle = ctypes.c_uint()
        # MSIDBOPEN_READONLY=0, MSIDBOPEN_TRANSACT=1 are pointer constants.
        mode = ctypes.cast(ctypes.c_void_p(1 if writable else 0), ctypes.c_wchar_p)
        self.check('MsiOpenDatabaseW', str(path), mode, ctypes.byref(handle))
        assert handle.value
        return handle.value

    def close(self, handle):
        self.check('MsiCloseHandle', handle)

    def string(self, record, field):
        if self.api.MsiRecordIsNull(record, field):
            return None
        size = ctypes.c_uint(0)
        code = self.api.MsiRecordGetStringW(record, field, None, ctypes.byref(size))
        assert code in [0, 234], ('MsiRecordGetStringW length', code)
        value = ctypes.create_unicode_buffer(size.value + 1)
        size.value += 1
        self.check('MsiRecordGetStringW', record, field, value, ctypes.byref(size))
        return value.value

    def sql(self, database, query, fields=None):
        view = ctypes.c_uint()
        self.check('MsiDatabaseOpenViewW', database, query, ctypes.byref(view))
        try:
            self.check('MsiViewExecute', view.value, 0)
            rows = []
            if fields is not None:
                while True:
                    record = ctypes.c_uint()
                    code = self.api.MsiViewFetch(view.value, ctypes.byref(record))
                    if code == 259:  # ERROR_NO_MORE_ITEMS
                        break
                    assert code == 0, ('MsiViewFetch', code)
                    try:
                        rows.append({name: self.string(record.value, i)
                                     for i, name in enumerate(fields, 1)})
                    finally:
                        self.close(record.value)
            self.check('MsiViewClose', view.value)
            return rows
        finally:
            self.close(view.value)


def prepare_transform(package, expected_sha, private, report):
    assert os.name == 'nt' and os.environ.get('GITHUB_ACTIONS') == 'true'
    package = Path(package).resolve(strict=True)
    private, report = Path(private), Path(report).resolve(strict=True)
    temporary = Path(os.environ['RUNNER_TEMP']).resolve(strict=True)
    assert private.parent.resolve(strict=True).is_relative_to(temporary)
    assert package.is_relative_to(private.parent.resolve()) and not package.is_symlink()
    assert report.is_relative_to(temporary) and report != temporary
    assert digest(package) == expected_sha
    private.mkdir(mode=0o700)
    private = private.resolve(strict=True)
    assert ';' not in str(private) and not private.is_symlink()
    modified, view_copy, applied = [private / name for name in ['modified.msi', 'view.msi', 'applied.msi']]
    for target in [modified, view_copy, applied]:
        assert not target.exists()
        shutil.copyfile(package, target)
        assert digest(target) == expected_sha
    api = DatabaseApi()
    handles = []
    try:
        original = api.open(package)
        handles.append(original)
        changed = api.open(modified, writable=True)
        handles.append(changed)
        query = 'SELECT `Action`,`Condition`,`Sequence` FROM `InstallExecuteSequence`'
        fields = ['Action', 'Condition', 'Sequence']
        before = api.sql(original, query, fields)
        indexed = {r['Action']: r for r in before}
        assert len(indexed) == len(before)
        end = int(indexed['InstallFinalize']['Sequence'])
        files = int(indexed['InstallFiles']['Sequence'])
        old_remove = int(indexed['RemoveExistingProducts']['Sequence'])
        assert old_remove < files < end
        inserted = 'InstallExecute' not in indexed
        execute = end - 100 if inserted else int(indexed['InstallExecute']['Sequence'])
        remove = execute + 1
        assert files < execute < remove < end
        assert not any(int(r['Sequence']) == remove for r in before)
        expected = dict(indexed)
        if inserted:
            assert not any(int(r['Sequence']) == execute for r in before)
            api.sql(changed, "INSERT INTO `InstallExecuteSequence` (`Action`,`Sequence`) VALUES ('InstallExecute'," + str(execute) + ')')
            expected['InstallExecute'] = dict(Action='InstallExecute', Condition=None, Sequence=str(execute))
        api.sql(changed, 'UPDATE `InstallExecuteSequence` SET `Sequence`=' + str(remove)
                + " WHERE `Action`='RemoveExistingProducts'")
        expected['RemoveExistingProducts'] = dict(indexed['RemoveExistingProducts'], Sequence=str(remove))
        api.check('MsiDatabaseCommit', changed)
        after = api.sql(changed, query, fields)
        assert {r['Action']: r for r in after} == expected
        transform = private / 'upgrade-sequence.mst'
        api.check('MsiDatabaseGenerateTransformW', changed, original, str(transform), 0, 0)
        # Require same product, language, full version and UpgradeCode; suppress no errors.
        validation = 1 | 2 | 32 | 256 | 2048
        api.check('MsiCreateTransformSummaryInfoW', changed, original, str(transform), 0, validation)
        view = api.open(view_copy, writable=True)
        handles.append(view)
        api.check('MsiDatabaseApplyTransformW', view, str(transform), 0x100)
        differences = api.sql(view, 'SELECT `Table`,`Column`,`Row`,`Data`,`Current` FROM `_TransformView`',
                              ['Table', 'Column', 'Row', 'Data', 'Current'])
        with (report / 'native-transform-view.json').open('x', encoding='utf-8') as f:
            json.dump(dict(differences=differences, originalSequence=before, expectedSequence=list(expected.values()),
                transformSHA256=digest(transform), originalPackageSHA256=expected_sha), f, indent=2)
        assert differences and all(r['Table'] == 'InstallExecuteSequence' for r in differences)
        assert all(r['Row'] in ['RemoveExistingProducts', 'InstallExecute'] for r in differences)
        changes = [r for r in differences if r['Row'] == 'RemoveExistingProducts']
        assert len(changes) == 1 and changes[0]['Column'] == 'Sequence'
        assert changes[0]['Data'] == str(remove) and changes[0]['Current'] == str(old_remove)
        inserted_rows = [r for r in differences if r['Row'] == 'InstallExecute']
        if inserted:
            markers = [r for r in inserted_rows if r['Column'] == 'INSERT']
            assert len(markers) == 1
            assert all(r['Data'] is None and r['Current'] is None for r in markers)
            cells = [r for r in inserted_rows if r['Column'] != 'INSERT']
            assert all(r['Column'] in ['Action', 'Condition', 'Sequence'] for r in cells)
            assert len({r['Column'] for r in cells}) == len(cells)
            for row in cells:
                assert row['Data'] == expected['InstallExecute'][row['Column']]
                assert row['Current'] in [None, '']
        else:
            assert not inserted_rows
        destination = api.open(applied, writable=True)
        handles.append(destination)
        api.check('MsiDatabaseApplyTransformW', destination, str(transform), 0)
        actual = api.sql(destination, query, fields)
        assert {r['Action']: r for r in actual} == expected
        api.check('MsiDatabaseCommit', destination)
        assert digest(package) == expected_sha
        evidence = report / 'upgrade-sequence.mst'
        assert not evidence.exists()
        shutil.copyfile(transform, evidence)
        assert digest(evidence) == digest(transform)
        result = dict(originalPackageSHA256=expected_sha, originalPackageUnchanged=True,
            transformSHA256=digest(transform), transformBytes=transform.stat().st_size,
            originalSequence=before, modifiedSequence=after, appliedSequence=actual,
            completeNativeTransformView=differences, onlyInstallExecuteSequenceChanged=True,
            insertedInstallExecute=inserted, oldRemoveSequence=old_remove,
            installExecuteSequence=execute, newRemoveSequence=remove, installFinalizeSequence=end,
            staysInsideOriginalInstallerRollbackTransaction=True, validationFlags=validation,
            suppressedTransformErrors=0, noProductBuildOrInstallation=True,
            onlySyntheticDiagnosticNotInstallerQualification=True)
        with (report / 'upgrade-sequence-transform.json').open('x', encoding='utf-8') as f:
            json.dump(result, f, indent=2)
        return transform
    finally:
        for handle in reversed(handles):
            api.close(handle)
