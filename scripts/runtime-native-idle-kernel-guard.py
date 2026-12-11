from pathlib import Path
import datetime,hashlib,json,os,subprocess,sys,tarfile,time,traceback
root=Path(sys.argv[1]);request=json.loads((root/'request.json').read_text());archive=Path(request['archiveRoot'])
def save(name,value):
 with(root/name).open('x')as f:json.dump(value,f,indent=2)
def digest(path):
 h=hashlib.sha256()
 with Path(path).open('rb')as f:
  for b in iter(lambda:f.read(1024**2),b''):h.update(b)
 return h.hexdigest()
s=(Path('/proc')/str(os.getpid())/'stat').read_text().rsplit(')',1)[1].split()
save('controller.json',dict(pid=os.getpid(),birth=s[19],nonce=request['nonce'],hostUtc=datetime.datetime.now(datetime.timezone.utc).isoformat()))
try:
 for name,expected in request['inputSHA256'].items():assert digest(root/name)==expected,name
 command=['timeout','--kill-after=10s','900s','unshare','-Urnpf','--net','--mount-proc','--kill-child',sys.executable,'-B','-S',str(root/'worker.py'),str(root)]
 with(root/'namespace.stdout.log').open('xb')as out,(root/'namespace.stderr.log').open('xb')as err:
  started=time.monotonic();child=subprocess.Popen(command,stdin=subprocess.DEVNULL,stdout=out,stderr=err,pass_fds=(9,));code=child.wait()
 save('execution.json',dict(command=command,exit=code,elapsedSeconds=time.monotonic()-started,onlyOwnedPidNamespace=True,fieldLockHeld=True,wholeGoalComplete=False))
 for name,expected in request['inputSHA256'].items():assert digest(root/name)==expected,name
 for lane in ['baseline','candidate']:
  item=request['lanes'][lane];assert digest(Path(item['remotePath'])/'original.zip')==item['archiveSHA256']
except BaseException:
 code=1;save('guard-failure.json',dict(traceback=traceback.format_exc(),wholeGoalComplete=False))
archive.mkdir(mode=0o700)
files={p.relative_to(root).as_posix():p for p in root.iterdir()if p.is_file()and p.name!='controller.log'}
for lane in ['baseline','candidate']:
 p=root/lane
 if p.is_dir():
  for name in ['stdout.log','stderr.log','kernel-threads.jsonl']:
   if(p/name).is_file():files[(p/name).relative_to(root).as_posix()]=p/name
with tarfile.open(archive/'terminal.tar.gz','x:gz')as tar:
 for name,path in sorted(files.items()):tar.add(path,arcname=name,recursive=False)
receipt=dict(exit=code,archive=str(archive/'terminal.tar.gz'),archiveBytes=(archive/'terminal.tar.gz').stat().st_size,archiveSHA256=digest(archive/'terminal.tar.gz'),members={name:dict(sha256=digest(path),bytes=path.stat().st_size)for name,path in files.items()},productResourceQualification=False,wholeGoalComplete=False)
with(archive/'receipt.json').open('x')as f:json.dump(receipt,f,indent=2)
save('terminal.json',receipt)
print(json.dumps(receipt));sys.exit(code)
