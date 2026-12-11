from pathlib import Path
import fcntl,hashlib,json,os,subprocess,sys
root=Path(sys.argv[1]);root.mkdir(mode=0o700);control=Path(__file__).parent
request=json.loads((control/'runtime-native-idle-kernel-request.json').read_text())
meta=json.loads(subprocess.check_output(['gh','api','repos/colehank/khor-build/actions/runs/48692938497']))
assert meta['head_sha']=='7041c3cbb1b12c17e9d478908490b9276784384d'and meta['status']=='completed'and meta['conclusion']=='failure'
for lane,pin in request['lanes'].items():
 item=json.loads(subprocess.check_output(['gh','api','repos/colehank/khor-build/actions/artifacts/'+str(pin['artifactId'])]))
 assert item['workflow_run']['id']==48692938497 and item['workflow_run']['head_sha']==meta['head_sha']and not item['expired']
 assert item['digest']=='sha256:'+pin['archiveSHA256']and item['size_in_bytes']==pin['archiveBytes']
 target=root.parent/('kernel-input-'+lane);target.mkdir(mode=0o700)
 archive=target/'original.zip'
 with archive.open('xb')as out:subprocess.run(['gh','api','repos/colehank/khor-build/actions/artifacts/'+str(pin['artifactId'])+'/zip'],stdout=out,check=True,timeout=180)
 h=hashlib.sha256()
 with archive.open('rb')as f:
  for b in iter(lambda:f.read(1024**2),b''):h.update(b)
 assert h.hexdigest()==pin['archiveSHA256']and archive.stat().st_size==pin['archiveBytes'];pin['remotePath']=str(target)
 (root/(lane+'-provider-artifact.json')).write_text(json.dumps(item,indent=2))
request['archiveRoot']=str(root.parent/('native-kernel-archive-'+request['nonce']))
for name in ['worker.py','guard.py']:
 body=(control/('runtime-native-idle-kernel-'+name)).read_bytes();assert hashlib.sha256(body).hexdigest()==request['inputSHA256'][name];(root/name).write_bytes(body)
(root/'request.json').write_text(json.dumps(request,indent=2))
# The runner is disposable. Record and permit its private user/PID/net namespace.
settings={}
setting=Path('/proc/sys/kernel/apparmor_restrict_unprivileged_userns')
if setting.exists():
 settings['before']=setting.read_text().strip()
 if settings['before']!='0':subprocess.run(['sudo','sysctl','-w','kernel.apparmor_restrict_unprivileged_userns=0'],check=True)
 settings['during']=setting.read_text().strip()
(root/'runner-namespace-setting.json').write_text(json.dumps(settings))
lock=open('/tmp/khor-runtime-architecture-field.lock','a');fcntl.flock(lock,fcntl.LOCK_EX|fcntl.LOCK_NB);os.dup2(lock.fileno(),9);os.set_inheritable(9,True)
env={k:v for k,v in os.environ.items()if 'TOKEN'not in k and not k.startswith(('KHOR_','CARGO_','RUST','TOKIO_'))}
result=subprocess.run([sys.executable,'-B','-S',str(root/'guard.py'),str(root)],pass_fds=(9,),env=env)
if setting.exists()and settings['before']!='0':subprocess.run(['sudo','sysctl','-w','kernel.apparmor_restrict_unprivileged_userns='+settings['before']],check=True)
sys.exit(result.returncode)
