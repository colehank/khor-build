"""Materialize the pinned MSI source before the bundler signs the package."""
import hashlib
import json
from pathlib import Path
import shutil
import tempfile
import uuid


def digest(path: Path) -> str:
    value = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            value.update(block)
    return value.hexdigest()


def prepare(gui: Path, build_directory: Path) -> Path:
    locked = json.loads((gui / "package-lock.json").read_text())
    if locked["packages"]["node_modules/@tauri-apps/cli"]["version"] != "2.12.1":
        raise ValueError("Reconcile the runtime WiX template before changing Tauri CLI")
    source = gui / "packaging/windows-runtime.wxs"
    text = source.read_text()
    if text.count("@KHOR_PRODUCT_CODE@") != 1 or text.count("@KHOR_PRODUCT_CODE_LOWER@") != 2:
        raise ValueError("The runtime WiX template has unexpected product identifiers")
    product = str(uuid.uuid4())
    text = text.replace("@KHOR_PRODUCT_CODE@", product.upper())
    text = text.replace("@KHOR_PRODUCT_CODE_LOWER@", product)
    build_directory.mkdir(parents=True, exist_ok=True)
    directory = Path(tempfile.mkdtemp(prefix="khor-wix-", dir=build_directory.resolve()))
    template = directory / "main.wxs"
    template.write_text(text, encoding="utf-8")
    shutil.copyfile(gui / "packaging/TAURI-WIX-LICENSE-MIT", directory / "LICENSE-MIT")
    evidence = dict(productCode=product.upper(), retainedFile="khor-retained-" + product + ".exe",
                    sourceSHA256=hashlib.sha256(source.read_bytes()).hexdigest(),
                    templateSHA256=hashlib.sha256(template.read_bytes()).hexdigest(),
                    upstreamGitBlob="dec39dadb4bc9160d108d19094987ada2a6eb996",
                    tauriCliVersion="2.12.1", authoredBeforeBundlingAndSigning=True,
                    noPostSigningMsiEditOrExternalTransform=True)
    (directory / "provenance.json").write_text(json.dumps(evidence, indent=2) + "\n", encoding="utf-8")
    return template


def verify(package: Path, template: Path) -> None:
    """Read the finished MSI; authoring or signing mistakes must fail the build."""
    import ctypes
    from ctypes import POINTER, byref
    from ctypes.wintypes import LPCWSTR, LPWSTR, UINT

    evidence = json.loads((template.parent / "provenance.json").read_text())
    before = digest(package)
    api = ctypes.WinDLL("msi.dll")
    api.MsiOpenDatabaseW.argtypes = [LPCWSTR, LPCWSTR, POINTER(UINT)]
    api.MsiDatabaseOpenViewW.argtypes = [UINT, LPCWSTR, POINTER(UINT)]
    api.MsiViewExecute.argtypes = [UINT, UINT]
    api.MsiViewFetch.argtypes = [UINT, POINTER(UINT)]
    api.MsiRecordGetStringW.argtypes = [UINT, UINT, LPWSTR, POINTER(UINT)]
    api.MsiRecordIsNull.argtypes = [UINT, UINT]
    api.MsiCloseHandle.argtypes = [UINT]
    db = UINT()

    def check(code):
        if code:
            raise ValueError(f"Cannot inspect runtime MSI authoring (Windows Installer error {code})")

    def rows(query, columns):
        view, record = UINT(), UINT()
        try:
            check(api.MsiDatabaseOpenViewW(db, query, byref(view)))
            check(api.MsiViewExecute(view, 0))
            result = []
            while (code := api.MsiViewFetch(view, byref(record))) != 259:
                check(code)
                try:
                    row = {}
                    for index, name in enumerate(columns, 1):
                        if api.MsiRecordIsNull(record, index):
                            row[name] = None
                            continue
                        length = UINT(0)
                        code = api.MsiRecordGetStringW(record, index, None, byref(length))
                        if code not in (0, 234):
                            check(code)
                        length.value += 1
                        value = ctypes.create_unicode_buffer(length.value)
                        check(api.MsiRecordGetStringW(record, index, value, byref(length)))
                        row[name] = value.value
                    result.append(row)
                finally:
                    api.MsiCloseHandle(record)
            return result
        finally:
            if view.value:
                api.MsiCloseHandle(view)

    try:
        check(api.MsiOpenDatabaseW(str(package.resolve()), None, byref(db)))
        properties = dict((r["Property"], r["Value"]) for r in rows(
            "SELECT `Property`,`Value` FROM `Property`", ["Property", "Value"]))
        if str(uuid.UUID(properties["ProductCode"])) != evidence["productCode"].lower():
            raise ValueError("The MSI does not use the retained CLI's product identity")
        if properties.get("MSIRESTARTMANAGERCONTROL") != "Disable":
            raise ValueError("The MSI must retain live runtime processes during replacement")
        sequence = {r["Action"]: r["Sequence"] for r in rows(
            "SELECT `Action`,`Sequence` FROM `InstallExecuteSequence`", ["Action", "Sequence"])}
        expected = dict(MoveFiles="3800", InstallExecute="3850", RemoveExistingProducts="3851",
                        InstallFiles="4000", InstallFinalize="6600")
        if any(sequence.get(name) != position for name, position in expected.items()):
            raise ValueError("The MSI does not retain the old CLI before removing its package")
        columns = ["FileKey", "Component_", "SourceName", "DestName", "SourceFolder", "DestFolder", "Options"]
        moves = rows("SELECT " + ",".join("`" + name + "`" for name in columns) + " FROM `MoveFile`", columns)
        if len(moves) != 1:
            raise ValueError("The MSI must retain exactly the previous installed CLI")
        move = dict(moves[0])
        move["DestName"] = move["DestName"].split("|")[-1]
        if move != dict(FileKey="KhorRetainPreviousCli", Component_="khor.exe", SourceName="khor.exe",
                        DestName=evidence["retainedFile"], SourceFolder="INSTALLDIR", DestFolder="INSTALLDIR", Options="1"):
            raise ValueError("The MSI's CLI retention differs from the verified runtime scheme")
        cleanup = rows("SELECT `Component_`,`FileName`,`DirProperty`,`InstallMode` FROM `RemoveFile` "
                       "WHERE `FileKey`='KhorRemoveRetainedCli'", ["Component_", "FileName", "DirProperty", "InstallMode"])
        normalized_cleanup = [dict(row, FileName=(row["FileName"] or "").split("|")[-1]) for row in cleanup]
        if normalized_cleanup != [dict(Component_="khor.exe", FileName=evidence["retainedFile"], DirProperty="INSTALLDIR", InstallMode="2")]:
            raise ValueError("The MSI must clean only its own retained CLI at uninstall")
    finally:
        if db.value:
            api.MsiCloseHandle(db)
    if digest(package) != before:
        raise ValueError("Reading the authored MSI unexpectedly changed its signed bytes")
    (template.parent / "msi-tables.json").write_text(json.dumps(dict(
        msiSHA256=before, productCode=properties["ProductCode"], sequence=expected,
        moveFile=moves, removeFile=cleanup, readOnlyInspection=True,
        noPostSigningMsiMutation=True), indent=2) + "\n", encoding="utf-8")
