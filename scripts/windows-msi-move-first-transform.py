"""Private MoveFiles/partial execution experiment; no installer is invoked here."""
from pathlib import Path
import importlib.util
import json
import os
import re
import shutil
import traceback

spec = importlib.util.spec_from_file_location('qualified_native_database_api',
    Path(__file__).with_name('windows-msi-upgrade-sequence-transform.py'))
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
DatabaseApi, digest = module.DatabaseApi, module.digest


def prepare_transform(package, expected_sha, private, report):
    assert os.name == 'nt' and os.environ.get('GITHUB_ACTIONS') == 'true'
    package, report = Path(package).resolve(strict=True), Path(report).resolve(strict=True)
    private = Path(private)
    temporary = Path(os.environ['RUNNER_TEMP']).resolve(strict=True)
    parent = private.parent.resolve(strict=True)
    assert parent.is_relative_to(temporary) and parent != temporary
    assert package.is_relative_to(parent) and not package.is_symlink()
    assert report.is_relative_to(temporary) and report != temporary
    assert digest(package) == expected_sha
    private.mkdir(mode=0o700)
    private = private.resolve(strict=True)
    assert ';' not in str(private)
    copies = [private / name for name in ['modified.msi', 'view.msi', 'applied.msi']]
    for target in copies:
        assert not target.exists()
        shutil.copyfile(package, target)
        assert digest(target) == expected_sha
    api, handles = DatabaseApi(), []
    try:
        original = api.open(package)
        handles.append(original)
        changed = api.open(copies[0], writable=True)
        handles.append(changed)
        fields = ['Action', 'Condition', 'Sequence']
        query = 'SELECT `Action`,`Condition`,`Sequence` FROM `InstallExecuteSequence`'
        before = api.sql(original, query, fields)
        indexed = {r['Action']: r for r in before}
        assert len(indexed) == len(before)
        assert 'MoveFiles' not in indexed and 'InstallExecute' not in indexed
        assert indexed['RemoveExistingProducts']['Sequence'] == '1501'
        assert int(indexed['CreateFolders']['Sequence']) < 3800 < 3850 < 3851
        assert 3851 < int(indexed['InstallFiles']['Sequence']) < int(indexed['InstallFinalize']['Sequence'])
        assert not any(int(r['Sequence']) in [3800, 3850, 3851] for r in before)
        product, = api.sql(original, "SELECT `Value` FROM `Property` WHERE `Property`='ProductCode'", ['Value'])
        product = product['Value']
        assert re.fullmatch(r'\{[0-9A-Fa-f-]{36}\}', product)
        file, = api.sql(original, "SELECT `File`,`Component_`,`FileName` FROM `File` WHERE `File`='Bin_khor.exe'",
                        ['File', 'Component_', 'FileName'])
        assert file['Component_'] == 'khor.exe' and file['FileName'] == 'khor.exe'
        component, = api.sql(original, "SELECT `Component`,`ComponentId`,`Directory_` FROM `Component` WHERE `Component`='khor.exe'",
                             ['Component', 'ComponentId', 'Directory_'])
        assert component['Directory_'] == 'INSTALLDIR'
        tables = {r['Name'] for r in api.sql(original, 'SELECT `Name` FROM `_Tables`', ['Name'])}
        assert 'MoveFile' not in tables
        short = 'KR' + product[1:-1].replace('-', '')[:6].upper() + '.EXE'
        long = 'khor-retained-' + product[1:-1].lower() + '.exe'
        move = dict(FileKey='KhorRetainPreviousCli', Component_='khor.exe', SourceName='khor.exe',
                    DestName=short + '|' + long, SourceFolder='INSTALLDIR', DestFolder='INSTALLDIR', Options='1')
        columns = ['FileKey', 'Component_', 'SourceName', 'DestName', 'SourceFolder', 'DestFolder', 'Options']
        schema = dict(FileKey=11592, Component_=3400, SourceName=8191, DestName=8191,
                      SourceFolder=7496, DestFolder=3400, Options=1282)
        api.sql(changed, 'CREATE TABLE `MoveFile` (`FileKey` CHAR(72) NOT NULL, '
            '`Component_` CHAR(72) NOT NULL, `SourceName` CHAR(255) LOCALIZABLE, '
            '`DestName` CHAR(255) LOCALIZABLE, `SourceFolder` CHAR(72), '
            '`DestFolder` CHAR(72) NOT NULL, `Options` SHORT NOT NULL PRIMARY KEY `FileKey`)')
        names = ','.join('`' + name + '`' for name in columns)
        values = ','.join("'" + move[name] + "'" for name in columns[:-1]) + ',1'
        api.sql(changed, 'INSERT INTO `MoveFile` (' + names + ') VALUES (' + values + ')')
        for name, sequence in [('MoveFiles', 3800), ('InstallExecute', 3850)]:
            api.sql(changed, "INSERT INTO `InstallExecuteSequence` (`Action`,`Sequence`) VALUES ('"
                    + name + "'," + str(sequence) + ')')
        api.sql(changed, "UPDATE `InstallExecuteSequence` SET `Sequence`=3851 WHERE `Action`='RemoveExistingProducts'")
        expected = dict(indexed)
        expected['MoveFiles'] = dict(Action='MoveFiles', Condition=None, Sequence='3800')
        expected['InstallExecute'] = dict(Action='InstallExecute', Condition=None, Sequence='3850')
        expected['RemoveExistingProducts'] = dict(indexed['RemoveExistingProducts'], Sequence='3851')
        api.check('MsiDatabaseCommit', changed)
        after = api.sql(changed, query, fields)
        assert {r['Action']: r for r in after} == expected
        actual_move = api.sql(changed, 'SELECT ' + names + ' FROM `MoveFile`', columns)
        assert actual_move == [move]
        native_schema = api.sql(changed, "SELECT `Name`,`Number`,`Type` FROM `_Columns` WHERE `Table`='MoveFile'",
                               ['Name', 'Number', 'Type'])
        assert {r['Name']: int(r['Type']) for r in native_schema} == schema
        assert {r['Name']: int(r['Number']) for r in native_schema} == {name:i for i,name in enumerate(columns,1)}
        transform = private / 'move-first.mst'
        api.check('MsiDatabaseGenerateTransformW', changed, original, str(transform), 0, 0)
        api.check('MsiCreateTransformSummaryInfoW', changed, original, str(transform), 0, 2339)
        view = api.open(copies[1], writable=True)
        handles.append(view)
        api.check('MsiDatabaseApplyTransformW', view, str(transform), 0x100)
        differences = api.sql(view, 'SELECT `Table`,`Column`,`Row`,`Data`,`Current` FROM `_TransformView`',
                              ['Table', 'Column', 'Row', 'Data', 'Current'])
        with (report / 'move-first-transform-view.json').open('x', encoding='utf-8') as f:
            json.dump(dict(differences=differences, expectedSequence=list(expected.values()),
                expectedMove=move, nativeMoveSchema=native_schema), f, indent=2)
        assert differences and {r['Table'] for r in differences} == {'InstallExecuteSequence', 'MoveFile'}
        sequence_changes = [r for r in differences if r['Table'] == 'InstallExecuteSequence']
        assert all(r['Row'] in ['MoveFiles', 'InstallExecute', 'RemoveExistingProducts'] for r in sequence_changes)
        for action in ['MoveFiles', 'InstallExecute']:
            rows = [r for r in sequence_changes if r['Row'] == action]
            assert len([r for r in rows if r['Column'] == 'INSERT']) == 1
            for row in rows:
                assert row['Current'] is None
                if row['Column'] == 'INSERT':
                    assert row['Data'] is None
                else:
                    assert row['Column'] in fields and row['Data'] == expected[action][row['Column']]
        rows = [r for r in sequence_changes if r['Row'] == 'RemoveExistingProducts']
        assert rows == [dict(Table='InstallExecuteSequence', Column='Sequence', Row='RemoveExistingProducts', Data='3851', Current='1501')]
        move_changes = [r for r in differences if r['Table'] == 'MoveFile']
        assert len([r for r in move_changes if r['Column'] == 'CREATE' and r['Row'] is None]) == 1
        for row in move_changes:
            if row['Row'] is None:
                assert row['Column'] == 'CREATE' or (row['Column'] in schema and int(row['Data']) == schema[row['Column']])
            else:
                assert row['Row'] == move['FileKey']
                if row['Column'] == 'INSERT':
                    assert row['Data'] is None
                else:
                    assert row['Column'] in columns and row['Data'] == move[row['Column']]
        destination = api.open(copies[2], writable=True)
        handles.append(destination)
        api.check('MsiDatabaseApplyTransformW', destination, str(transform), 0)
        assert {r['Action']: r for r in api.sql(destination, query, fields)} == expected
        assert api.sql(destination, 'SELECT ' + names + ' FROM `MoveFile`', columns) == [move]
        api.check('MsiDatabaseCommit', destination)
        # ERROR_NO_DATA proves the independently applied database equals the authored database.
        assert api.api.MsiDatabaseGenerateTransformW(destination, changed, None, 0, 0) == 232
        assert digest(package) == expected_sha
        evidence = report / 'move-first.mst'
        assert not evidence.exists()
        shutil.copyfile(transform, evidence)
        assert digest(evidence) == digest(transform)
        result = dict(originalPackageSHA256=expected_sha, originalPackageUnchanged=True,
            transformSHA256=digest(transform), transformBytes=transform.stat().st_size,
            originalSequence=before, modifiedSequence=after, completeNativeTransformView=differences,
            actualCliComponent=component, moveRow=move, moveSchema=native_schema,
            retainedFileName=long, independentAppliedDatabaseExactlyEqualToAuthoredDatabase=True,
            move3800Execute3850Remove3851BeforeInstallFiles=True, originalRollbackTransactionBoundaryKept=True,
            noKhorOrMsiInstallationOrProductBuild=True, onlySyntheticDiagnosticNotInstallerQualification=True)
        with (report / 'move-first-transform.json').open('x', encoding='utf-8') as f:
            json.dump(result, f, indent=2)
        return transform
    except BaseException as error:
        with (report / 'move-first-transform-error.json').open('x', encoding='utf-8') as f:
            json.dump(dict(error=repr(error), traceback=traceback.format_exc()), f, indent=2)
        raise
    finally:
        for handle in reversed(handles):
            api.close(handle)
