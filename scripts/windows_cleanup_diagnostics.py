"""Read-only observations after an owned fixture cleanup already failed.

Never retry the deletion or change its result. Never shut down an RM process.
No product log contents, environment values, or local credentials are recorded.
"""
import ctypes
from ctypes import wintypes as w
from pathlib import Path
import time
import traceback


def file_observation(path, fixture):
    path=Path(path)
    assert path.parent.resolve()==fixture.root.resolve()
    assert path.name.startswith('live-') and path.name.endswith('-resident.private.log')
    row=dict(path=str(path),monotonic=time.monotonic())
    kernel=ctypes.WinDLL('kernel32',use_last_error=True)
    kernel.CreateFileW.argtypes=[w.LPCWSTR,w.DWORD,w.DWORD,ctypes.c_void_p,w.DWORD,w.DWORD,w.HANDLE]
    kernel.CreateFileW.restype=w.HANDLE
    kernel.CloseHandle.argtypes=[w.HANDLE];kernel.CloseHandle.restype=w.BOOL
    handle=kernel.CreateFileW(str(path),0x10000,7,None,3,0x80,None)
    if handle==ctypes.c_void_p(-1).value:
        row.update(deleteAccessOpenSucceeded=False,deleteAccessOpenWinerror=ctypes.get_last_error())
    else:
        row.update(deleteAccessOpenSucceeded=True)
        assert kernel.CloseHandle(handle)

    class Unique(ctypes.Structure):
        _fields_=[('pid',w.DWORD),('started',w.FILETIME)]
    class Process(ctypes.Structure):
        _fields_=[('unique',Unique),('appName',w.WCHAR*256),('service',w.WCHAR*64),
                 ('appType',ctypes.c_int),('appStatus',w.ULONG),('sessionId',w.DWORD),('restartable',w.BOOL)]
    rm=ctypes.WinDLL('Rstrtmgr',use_last_error=True)
    rm.RmStartSession.argtypes=[ctypes.POINTER(w.DWORD),w.DWORD,w.LPWSTR];rm.RmStartSession.restype=w.DWORD
    rm.RmRegisterResources.argtypes=[w.DWORD,w.UINT,ctypes.c_void_p,w.UINT,ctypes.POINTER(Unique),w.UINT,ctypes.c_void_p]
    rm.RmRegisterResources.restype=w.DWORD
    rm.RmGetList.argtypes=[w.DWORD,ctypes.POINTER(w.UINT),ctypes.POINTER(w.UINT),ctypes.POINTER(Process),ctypes.POINTER(w.DWORD)]
    rm.RmGetList.restype=w.DWORD
    rm.RmEndSession.argtypes=[w.DWORD];rm.RmEndSession.restype=w.DWORD
    session=w.DWORD();key=ctypes.create_unicode_buffer(33)
    code=int(rm.RmStartSession(ctypes.byref(session),0,key));row['rmStartCode']=code
    if code:return row
    try:
        names=(w.LPCWSTR*1)(str(path))
        code=int(rm.RmRegisterResources(session,1,ctypes.cast(names,ctypes.c_void_p),0,None,0,None))
        row['rmRegisterCode']=code
        if code:return row
        needed,count,reasons=w.UINT(),w.UINT(32),w.DWORD();rows=(Process*32)()
        code=int(rm.RmGetList(session,ctypes.byref(needed),ctypes.byref(count),rows,ctypes.byref(reasons)))
        if code==234 and 0<needed.value<=256:
            count=w.UINT(needed.value);rows=(Process*count.value)()
            code=int(rm.RmGetList(session,ctypes.byref(needed),ctypes.byref(count),rows,ctypes.byref(reasons)))
        row.update(rmListCode=code,needed=needed.value,count=count.value,rebootReasons=reasons.value)
        if not code:
            row['affectedProcesses']=[dict(pid=p.unique.pid,
                birth=(p.unique.started.dwHighDateTime<<32)|p.unique.started.dwLowDateTime,
                ownedExactBirth=(fixture.owned.get(p.unique.pid,{}).get('birth')==
                    ((p.unique.started.dwHighDateTime<<32)|p.unique.started.dwLowDateTime)),
                protected=p.unique.pid in fixture.protected,appType=p.appType,sessionId=p.sessionId)
                for p in rows[:count.value]]
    finally:
        row['rmEndCode']=int(rm.RmEndSession(session))
    return row


def cleanup_error(phase,error,fixture):
    row=dict(phase=phase,errorType=type(error).__name__,errno=getattr(error,'errno',None),
             winerror=getattr(error,'winerror',None),strerror=getattr(error,'strerror',None),
             stack=traceback.format_tb(error.__traceback__),diagnosticsOnlyOriginalFailureRetained=True)
    try:
        row['ownedProcessesAtFailure']=[]
        for pid,expected in fixture.owned.items():
            try:
                actual=fixture.identity(pid,physical=False)
                row['ownedProcessesAtFailure'].append(dict(expected=expected,actual=actual))
            except BaseException as inspection_error:
                row['ownedProcessesAtFailure'].append(dict(expected=expected,inspectionErrorType=type(inspection_error).__name__))
        if isinstance(error,OSError):
            path=Path(error.filename)if error.filename else None
            if path is not None and path.parent.resolve()==fixture.root.resolve():
                row['filename']=str(path)
                row['fileObservations']=[]
                for delay in [0,.1,.3,1.0]:
                    if delay:time.sleep(delay)
                    row['fileObservations'].append(file_observation(path,fixture))
    except BaseException as inspection_error:
        row.update(diagnosticErrorType=type(inspection_error).__name__,diagnosticStack=traceback.format_tb(inspection_error.__traceback__))
    return row
