"""Read-only kernel counter around the original immutable native workload."""
from pathlib import Path
import datetime, hashlib, io, json, os, selectors, shutil, signal, struct, subprocess, sys, time, traceback, zipfile
os.umask(0o077)
ROOT=Path(sys.argv[1]); REQUEST=json.loads((ROOT/'request.json').read_text())
NAME='native_runtime_idle_tests::periodic_native_work_retires_idle_peak_without_cancelling_active_io'
def save(name,value):
 with(ROOT/name).open('x')as f:json.dump(value,f,indent=2)
def sha(path):
 h=hashlib.sha256()
 with Path(path).open('rb')as f:
  for b in iter(lambda:f.read(1024**2),b''):h.update(b)
 return h.hexdigest()
def proc(pid):
 p=Path('/proc')/str(pid);s=(p/'stat').read_text();f=s.rsplit(')',1)[1].split()
 return dict(pid=pid,birth=f[19],state=f[0],cpuTicks=int(f[11])+int(f[12]))
def snapshot(pid,birth):
 p=Path('/proc')/str(pid);before=proc(pid);assert before['birth']==birth
 rows=[]
 for task in sorted((p/'task').iterdir(),key=lambda p:int(p.name)):
  try:
   s=(task/'stat').read_text();head,tail=s.rsplit(')',1);f=tail.split()
   rows.append(dict(tid=int(task.name),birth=f[19],name=head.split('(',1)[1],state=f[0],cpuTicks=int(f[11])+int(f[12])))
  except FileNotFoundError:pass
 assert proc(pid)['birth']==birth
 return dict(monotonic=time.monotonic(),pid=pid,birth=birth,threads=rows,count=len(rows))
def resources():
 mem=int(next(v.split()[1]for v in Path('/proc/meminfo').read_text().splitlines()if v.startswith('MemAvailable:')))*1024
 pss=0
 for p in Path('/proc').iterdir():
  if p.name.isdigit():
   try:pss+=int(next(v.split()[1]for v in(p/'smaps_rollup').read_text().splitlines()if v.startswith('Pss:')))*1024
   except (FileNotFoundError,ProcessLookupError,PermissionError):pass
 scratch=sum(p.stat().st_size for p in ROOT.rglob('*')if p.is_file()and not p.is_symlink())
 row=dict(monotonic=time.monotonic(),memoryAvailableBytes=mem,ssdFreeBytes=shutil.disk_usage('/tmp').free,pssBytes=pss,scratchBytes=scratch)
 with(ROOT/'resources.jsonl').open('a')as f:f.write(json.dumps(row)+'\n')
 assert mem>=REQUEST['minimumMemoryAvailableBytes'] and row['ssdFreeBytes']>=10*2**30 and pss<=1536*2**20 and scratch<=6*2**30,row
 return row
assert os.getpid()==1,'Controller must be namespace PID1'
subprocess.run(['ip','link','set','lo','up'],check=True)
save('namespace.json',dict(pid=os.getpid(),uid=os.getuid(),namespaces={n:os.readlink('/proc/self/ns/'+n)for n in ['user','pid','net','mnt']},interfaces=subprocess.check_output(['ip','-j','address'],text=True),priority=os.getpriority(os.PRIO_PROCESS,0),loopbackOnly=True))
results=[]
try:
 for lane in ['baseline','candidate']:
  pin=REQUEST['lanes'][lane];archive=Path(pin['remotePath'])/'original.zip'
  assert archive.is_file()and not archive.is_symlink()and sha(archive)==pin['archiveSHA256']
  target=ROOT/lane;target.mkdir(mode=0o700)
  with zipfile.ZipFile(archive)as outer:
   assert outer.namelist()==['actual-test-images.zip']
   body=outer.read('actual-test-images.zip');assert hashlib.sha256(body).hexdigest()==pin['members']['actual-test-images.zip']['sha256']
  with zipfile.ZipFile(io.BytesIO(body))as inner:
   assert set(inner.namelist())=={'khor_agent','native_commands_tests','images-manifest.json'}
   manifest=json.loads(inner.read('images-manifest.json'))
   for name in ['khor_agent','native_commands_tests']:
    image=target/name
    with inner.open(name)as src,image.open('xb')as dst:shutil.copyfileobj(src,dst)
    image.chmod(0o500);expected=pin['physicalArchivedImages'][name]
    assert image.stat().st_size==expected['bytes']and sha(image)==expected['sha256']==manifest[name]['sha256']
    with image.open('rb')as f:header=struct.unpack('<16sHHIQQQIHHHHHH',f.read(64))
    assert header[0][:6]==b'\x7fELF\x02\x01'and header[2]==62
  del body
  for name in ['home','run','tmp','config','cache','data']:(target/name).mkdir(mode=0o700)
  env=dict(PATH='/usr/bin:/bin',HOME=str(target/'home'),XDG_RUNTIME_DIR=str(target/'run'),TMPDIR=str(target/'tmp'),TMP=str(target/'tmp'),TEMP=str(target/'tmp'),XDG_CONFIG_HOME=str(target/'config'),XDG_CACHE_HOME=str(target/'cache'),XDG_DATA_HOME=str(target/'data'),LANG='C.UTF-8',TERM='xterm-256color',KHOR_NATIVE_RUNTIME_IDLE_TEST_CHILD='yes',KHOR_TEST_AGENT_BIN=str(target/'khor_agent'))
  command=[str(target/'native_commands_tests'),NAME,'--exact','--include-ignored','--nocapture','--test-threads=1']
  stderr=(target/'stderr.log').open('xb');started=time.monotonic()
  child=subprocess.Popen(command,cwd=target,env=env,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=stderr)
  identity=proc(child.pid);birth=identity['birth'];save(lane+'-accepted.json',dict(command=command,environment=env,identity=identity,source=pin['logicalSource'],physicalImages=pin['physicalArchivedImages'],timeoutSeconds=300,workloadAndCadenceUnchanged=True,originalInternalNamedCounterKnownInvalid=True,reportingOnlyDirectOriginalChildBranch=True,originalAvailableParallelism=len(os.sched_getaffinity(0))))
  selector=selectors.DefaultSelector();selector.register(child.stdout,selectors.EVENT_READ)
  pending=b'';recent=[];markers=[];last_sample=last_resources=0;raw=(target/'stdout.log').open('xb');kernel=(target/'kernel-threads.jsonl').open('x')
  try:
   while selector.get_map():
    now=time.monotonic();assert now-started<300,'original case timeout'
    if now-last_resources>=1:resources();last_resources=now
    if now-last_sample>=.05:
     try:
      row=snapshot(child.pid,birth);recent.append(row);recent=recent[-32:];kernel.write(json.dumps(row)+'\n');kernel.flush()
     except (FileNotFoundError,ProcessLookupError):pass
     last_sample=now
    for key,_ in selector.select(.02):
     chunk=os.read(key.fileobj.fileno(),65536)
     if not chunk:selector.unregister(key.fileobj);continue
     raw.write(chunk);raw.flush();pending+=chunk
     while b'\n'in pending:
      line,pending=pending.split(b'\n',1)
      token=b'NATIVE_RUNTIME_IDLE_SAMPLE='
      if token in line:
       native=json.loads(line.split(token,1)[1]);assert native['pid']==child.pid and native['birth']==birth
       observed_live=True
       try:row=snapshot(child.pid,birth)
       except (FileNotFoundError,ProcessLookupError):row=recent[-1];observed_live=False
       selection='live_at_marker_read'
       if native['phase']=='shutdown':
        # Reading the final line can race with libtest joining its own thread.
        # Identify the startup pair before the burst and select the most recent
        # raw sample that still contains both, regardless of its worker count.
        startup={(t['tid'],t['birth'])for t in markers[0]['kernel']['threads'][:2]}
        eligible=[r for r in recent if startup.issubset({(t['tid'],t['birth'])for t in r['threads']})]
        assert eligible,'no actual startup-pair observation'
        row=eligible[-1];observed_live=False;selection='last_cached_snapshot_retaining_original_startup_pair'
       assert time.monotonic()-row['monotonic']<=.2,'no timely real kernel observation'
       markers.append(dict(native=native,kernel=row,readMonotonic=time.monotonic(),observedLiveAtRead=observed_live,selection=selection))
   assert not pending,pending[-200:]
   code=child.wait(timeout=5);raw.close();kernel.close();stderr.close();selector.close()
  except BaseException:
   if child.poll()is None:child.terminate()
   try:child.wait(timeout=5)
   except subprocess.TimeoutExpired:child.kill();child.wait(timeout=5)
   raise
  save(lane+'-markers.json',dict(markers=markers,originalStartupPairDefinedBeforeBurst=True))
  assert code==0,code
  assert len(markers)==15
  assert [(m['native']['phase'],m['native']['index'])for m in markers]==[('baseline',i)for i in range(3)]+[('burst_completed',0)]+[('steady',i)for i in range(10)]+[('shutdown',0)]
  assert all(m['native']['namedThreads']==0 and m['native']['threads']==[]for m in markers),'retain original invalid counter evidence'
  assert [m['native']['completedJobs']for m in markers]==[1,2,3,7]+list(range(8,18))+[17]
  counts=[m['kernel']['count']for m in markers];workers={m['native']['availableParallelism']for m in markers};assert len(workers)==1
  assert all(v>=next(iter(workers))+2 for v in counts[:3]),'nonzero actual runtime coverage required'
  assert counts[-1]==2,'runtime workers must be gone while original harness still lives'
  before=[min(counts[:3]),max(counts[:3])];after=[min(counts[10:14]),max(counts[10:14])]
  strict=after[0]>=before[0]and after[1]<=before[1]
  text=(target/'stdout.log').read_text();assert 'NATIVE_RUNTIME_ACTIVE_IO heldMilliseconds=1500 released=false'in text and 'NATIVE_RUNTIME_IDLE_RESULT='in text
  assert 'test result: ok. 1 passed; 0 failed; 0 ignored;'in text
  result=dict(lane=lane,source=pin['logicalSource'],identity=identity,exit=code,elapsedSeconds=time.monotonic()-started,markers=markers,kernelBaselineRange=before,kernelLateSteadyRange=after,strictTwoSidedRecoveryPass=strict,actualCompletedJobs=17,originalWorkloadAndActiveIoHoldPreserved=True,internalZeroCounterInvalid=True,shutdownKernelThreads=counts[-1],programSHA256After={n:sha(target/n)for n in ['native_commands_tests','khor_agent']})
  save(lane+'-result.json',result);results.append(result)
  # Namespace PID1 reaps only its own already exited descendants.
  while True:
   try:
    pid,status=os.waitpid(-1,os.WNOHANG)
    if pid==0:break
   except ChildProcessError:break
 save('result.json',dict(results=[{k:v for k,v in r.items()if k!='markers'}for r in results],diagnosticOnly=True,newCorrectedSamplerNotExecuted=True,currentProductResourceQualification=False,wholeGoalComplete=False))
except BaseException:
 save('failure.json',dict(traceback=traceback.format_exc(),wholeGoalComplete=False));raise
finally:
 # No binary is copied back to the evidence archive; original images stay T1.
 for lane in ['baseline','candidate']:
  for name in ['native_commands_tests','khor_agent']:
   p=ROOT/lane/name
   if p.is_file():p.unlink()
