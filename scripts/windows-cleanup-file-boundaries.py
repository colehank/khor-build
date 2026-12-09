"""Exercise the exact fixture method against real, private Windows file locks."""
from pathlib import Path
import ctypes
from ctypes import wintypes as w
import hashlib
import importlib.util
import json
import os
import threading
import time
import traceback
import types

CONTROL=Path(__file__).resolve().parent
root=Path(os.environ['RUNNER_TEMP'])/'cleanup-file-boundaries-private'
root.mkdir(mode=0o700)
for name,key in [('home','HOME'),('run','XDG_RUNTIME_DIR'),('tmp','TMPDIR')]:
 p=root/name;p.mkdir(mode=0o700);os.environ[key]=str(p)
os.environ.update(USERPROFILE=str(root/'home'),TEMP=str(root/'tmp'),TMP=str(root/'tmp'))
report=Path(os.environ['RUNNER_TEMP'])/'runtime-windows-duplicate-cleanup-diagnostics-evidence'
report.mkdir(mode=0o700,exist_ok=True)
spec=importlib.util.spec_from_file_location('exact_native_cleanup_fixture',CONTROL/'runtime-windows-live-fixture.py')
module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module)
kernel=ctypes.WinDLL('kernel32',use_last_error=True)
kernel.CreateFileW.argtypes=[w.LPCWSTR,w.DWORD,w.DWORD,ctypes.c_void_p,w.DWORD,w.DWORD,w.HANDLE]
kernel.CreateFileW.restype=w.HANDLE
kernel.CloseHandle.argtypes=[w.HANDLE];kernel.CloseHandle.restype=w.BOOL
kernel.SetFileAttributesW.argtypes=[w.LPCWSTR,w.DWORD];kernel.SetFileAttributesW.restype=w.BOOL
payload=b'private native fixture cleanup boundary\n'
rows=[]
def context():
 events=[]
 return types.SimpleNamespace(root=root,record=lambda event,**v:events.append(dict(event=event,**v))),events
def locked(path):
 handle=kernel.CreateFileW(str(path),0xc0000000,3,None,3,0x80,None)
 assert handle and handle!=ctypes.c_void_p(-1).value
 return handle
result=dict(exit=1,scope='exact cleanup method and private real Win32 files only',noKhorOrMsiOrCompilerExecuted=True,
            noProductLifecycleResourceSigningOrBusyQualification=True,cases=rows,wholeGoalComplete=False)
try:
 assert os.name=='nt'and os.environ.get('GITHUB_ACTIONS')=='true'
 method=module.Fixture.unlink_private_resident_log
 # The measured sharing violation clears while the original file remains owned.
 path=root/'live-transient-resident.private.log';path.write_bytes(payload)
 handle=locked(path);ctx,events=context();closed=[]
 def release():
  time.sleep(.12);assert kernel.CloseHandle(handle);closed.append(True)
 thread=threading.Thread(target=release);thread.start();began=time.monotonic()
 try:observed=method(ctx,path)
 finally:thread.join(timeout=5)
 assert closed==[True]and not thread.is_alive()and not path.exists()
 assert observed['sharingRetries']>=1 and events
 assert all(e['event']=='private_resident_log_sharing_retry'and e['winerror']==32 and e['budgetSeconds']==2.0 for e in events)
 rows.append(dict(case='transient-sharing-released',passed=True,sharingRetries=observed['sharingRetries'],
                  seconds=time.monotonic()-began,fileRemoved=True))
 # A handle that stays open must still cause the original sharing error.
 path=root/'live-still-locked-resident.private.log';path.write_bytes(payload)
 handle=locked(path);ctx,events=context();began=time.monotonic();caught=None
 try:
  try:method(ctx,path)
  except OSError as error:caught=error
  elapsed=time.monotonic()-began
  assert isinstance(caught,PermissionError)and caught.winerror==32
  assert path.read_bytes()==payload and events and elapsed>=2.0
  rows.append(dict(case='persistent-sharing-still-fails',passed=True,winerror=caught.winerror,
                   sharingRetries=len(events),seconds=elapsed,fileRetainedAtFailure=True,
                   retainedSHA256=hashlib.sha256(path.read_bytes()).hexdigest()))
 finally:
  assert kernel.CloseHandle(handle)
  path.unlink()
 # Access denied is unrelated to the measured sharing transition: no retry.
 path=root/'live-readonly-resident.private.log';path.write_bytes(payload)
 assert kernel.SetFileAttributesW(str(path),1)
 ctx,events=context();began=time.monotonic();caught=None
 try:
  try:method(ctx,path)
  except OSError as error:caught=error
  assert isinstance(caught,PermissionError)and caught.winerror==5 and events==[]
  assert path.read_bytes()==payload
  rows.append(dict(case='access-denied-not-retried',passed=True,winerror=caught.winerror,
                   sharingRetries=0,seconds=time.monotonic()-began,fileRetainedAtFailure=True))
 finally:
  assert kernel.SetFileAttributesW(str(path),0x80)
  path.unlink()
 assert len(rows)==3 and all(r['passed']for r in rows)
 result.update(exit=0,actualTransientSuccessAndPersistentSharingAndAccessDeniedFailuresVerified=True,
               exactFixtureSHA256=hashlib.sha256((CONTROL/'runtime-windows-live-fixture.py').read_bytes()).hexdigest())
except BaseException as error:
 result.update(errorType=type(error).__name__,stack=traceback.format_tb(error.__traceback__))
finally:
 (report/'cleanup-file-boundaries.json').write_text(json.dumps(result,indent=2)+'\n')
print(json.dumps(dict(exit=result['exit'],cases=len(rows),wholeGoalComplete=False)),flush=True)
raise SystemExit(result['exit'])
