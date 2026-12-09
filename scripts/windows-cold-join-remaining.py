"""Run only the two previously unexecuted tests from the exact original native PE."""
from pathlib import Path
import ctypes
from ctypes import wintypes
import hashlib,json,os,shutil,subprocess,sys,time,traceback

ROOT=Path(os.environ['RUNNER_TEMP'])/'cold-join-remaining-private'
REPORT=Path(os.environ['RUNNER_TEMP'])/'cold-join-remaining-evidence'
PACKET=Path(os.environ['RUNNER_TEMP'])/'cold-join-remaining-source'
RECEIPTS=Path(os.environ['RUNNER_TEMP'])/'cold-join-remaining-receipts'
IMAGES=Path(os.environ['RUNNER_TEMP'])/'cold-join-remaining-images'
ROOT.mkdir();REPORT.mkdir()
sha=lambda p:hashlib.sha256(Path(p).read_bytes()).hexdigest()
save=lambda name,value:(REPORT/name).write_text(json.dumps(value,indent=2)+'\n',encoding='utf-8')
environment=dict(os.environ)
for key in list(environment):
    if key.endswith(('_TOKEN','_API_KEY'))or key.startswith('KHOR_')or key in ['RUST_MIN_STACK','TOKIO_WORKER_THREADS','RUSTFLAGS','CARGO_ENCODED_RUSTFLAGS']:
        environment.pop(key,None)
for name in ['home','runtime','tmp']:(ROOT/name).mkdir()
environment.update(HOME=str(ROOT/'home'),USERPROFILE=str(ROOT/'home'),KHOR_HOME=str(ROOT/'home/store'),
    KHOR_RUNTIME_DIR=str(ROOT/'runtime'),XDG_RUNTIME_DIR=str(ROOT/'runtime'),TMP=str(ROOT/'tmp'),
    TEMP=str(ROOT/'tmp'),TMPDIR=str(ROOT/'tmp'))
kernel=ctypes.WinDLL('kernel32',use_last_error=True)
kernel.GetProcessTimes.argtypes=[wintypes.HANDLE]+[ctypes.c_void_p]*4
kernel.GetProcessTimes.restype=wintypes.BOOL
result=dict(exit=1,commands=[],onlyTwoPreviouslyUnexecutedNativeTests=True,noCompilerOrKhorProductStarted=True,
    originalFailed31GateRetained=True,noWhole31OrNewSourceQualification=True,wholeGoalComplete=False)
def birth(process):
    values=[ctypes.c_uint64()for _ in range(4)]
    assert kernel.GetProcessTimes(wintypes.HANDLE(int(process._handle)),*(ctypes.byref(value)for value in values))
    return values[0].value
def checked(args,label):
    began=time.monotonic()
    startup=subprocess.STARTUPINFO();startup.dwFlags|=subprocess.STARTF_USESHOWWINDOW;startup.wShowWindow=subprocess.SW_HIDE
    with(REPORT/(label+'.stdout.log')).open('xb')as out,(REPORT/(label+'.stderr.log')).open('xb')as err:
        process=subprocess.Popen(args,cwd=ROOT,env=environment,stdin=subprocess.DEVNULL,stdout=out,stderr=err,
            creationflags=subprocess.CREATE_NEW_CONSOLE,startupinfo=startup)
        started=birth(process)
        try:process.wait(timeout=300)
        except BaseException:
            if process.poll()is None:
                assert birth(process)==started;process.kill()
            process.wait(timeout=15);raise
        finally:
            result['commands'].append(dict(argv=args,pid=process.pid,birth=started,exit=process.poll(),
                seconds=time.monotonic()-began,timeoutSeconds=300,independentHiddenConsole=True))
            save('commands.json',result['commands'])
    assert process.returncode==0,(label,process.returncode)
def inventory(bare,build):
    command=['git','-c','core.hooksPath='+os.devnull,'-c','core.fsmonitor=false','--git-dir='+str(bare)]
    rows=subprocess.check_output(command+['ls-tree','-rz',build],env=environment).split(b'\0')
    reader=subprocess.Popen(command+['cat-file','--batch'],env=environment,stdin=subprocess.PIPE,stdout=subprocess.PIPE)
    files={}
    for raw in rows:
        if not raw:continue
        header,name=raw.split(b'\t',1);mode,kind,oid=header.decode().split();assert kind=='blob'and mode in ['100644','100755']
        reader.stdin.write((oid+'\n').encode());reader.stdin.flush();header=reader.stdout.readline().decode().split();assert header[:2]==[oid,'blob']
        size=int(header[2]);body=reader.stdout.read(size);assert len(body)==size and reader.stdout.read(1)==b'\n'
        files[os.fsdecode(name)]=hashlib.sha256(body).hexdigest()
    reader.stdin.close();assert reader.wait(timeout=30)==0 and len(files)==3581
    return files
try:
    assert os.name=='nt'and os.environ.get('GITHUB_ACTIONS')=='true'
    assert shutil.disk_usage(ROOT).free>=15*2**30
    class Memory(ctypes.Structure):
        _fields_=[('length',wintypes.DWORD),('load',wintypes.DWORD)]+[(name,ctypes.c_uint64)for name in
            ['totalPhysical','availablePhysical','totalPage','availablePage','totalVirtual','availableVirtual','availableExtended']]
    memory=Memory();memory.length=ctypes.sizeof(memory)
    assert ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(memory))and memory.availablePhysical>=2*2**30
    result['admission']=dict(diskFreeBytes=shutil.disk_usage(ROOT).free,memoryAvailableBytes=memory.availablePhysical)
    info=json.loads((PACKET/'source.json').read_text());source=json.loads((RECEIPTS/'source.json').read_text());assert source==info
    assert source['base_commit']=='346b480356ad966fc1f76fb9ed5956d14bdbe910'and source['tree']=='038c5062085542d24c873737c19363caff59e25d'
    assert source['snapshot_commit']=='b5195237c3de430c28528ed35f8f0832f3f78a1b'and source['build_commit']=='eb403ef1aa13f6789c3dafb8515ab7fa0206c046'
    assert not source['dirty'];save('source.json',source)
    before=json.loads((RECEIPTS/'source-before.json').read_text());assert before==json.loads((RECEIPTS/'source-after.json').read_text())
    bare=ROOT/'source.git';subprocess.run(['git','init','--bare','--template=',str(bare)],env=environment,check=True,capture_output=True)
    shutil.copytree(PACKET/'source.git/objects',bare/'objects',dirs_exist_ok=True)
    (bare/'refs/heads').mkdir(exist_ok=True);(bare/'refs/heads/audit').write_text(source['build_commit']+'\n');(bare/'HEAD').write_text('ref: refs/heads/audit\n')
    subprocess.run(['git','-c','core.hooksPath='+os.devnull,'--git-dir='+str(bare),'fsck','--strict','--no-dangling'],env=environment,check=True,capture_output=True)
    actual=inventory(bare,source['build_commit']);assert actual==before;save('source-before.json',actual)
    frozen=json.loads((RECEIPTS/'khor_node-frozen.json').read_text());assert frozen['runnableSHA256']=='cd3c60ff5305ce7a73075665a77270ff24ffc3dbf783e256ea86e94086a16bf9'
    original=IMAGES/'khor-node-tests.exe';assert sha(original)==frozen['runnableSHA256'];program=ROOT/'khor-node-tests.exe';shutil.copyfile(original,program);assert sha(program)==sha(original)
    save('original-node-frozen.json',frozen)
    checked([str(program),'--list'],'inventory')
    names=['keeper::tests::cancelled_contender_does_not_replace_the_owner_receipt',
           'keeper::tests::unready_owner_times_out_without_replacing_its_receipt']
    listed=(REPORT/'inventory.stdout.log').read_text();assert all(name+': test'in listed for name in names)
    for index,name in enumerate(names):
        label='case-'+str(index);checked([str(program),name,'--exact','--include-ignored','--show-output','--test-threads=1'],label)
        text=(REPORT/(label+'.stdout.log')).read_text();assert 'test '+name+' ... ok'in text and 'test result: ok. 1 passed; 0 failed; 0 ignored;'in text
        if index==1:assert result['commands'][-1]['seconds']>=30
    after=inventory(bare,source['build_commit']);assert actual==after;save('source-after.json',after)
    assert sha(program)==frozen['runnableSHA256'];result.update(exit=0,names=names,source=source,
        programSHA256=sha(program),all3581SourceObjectsBeforeAfterExact=True,defaultStacksAndOriginal300SecondPerCaseBudget=True,
        scriptSHA256=sha(__file__),originalNativeRun=48309267372,twoSkippedCasesActuallyPassed=True)
except BaseException as error:
    result.update(error=repr(error),traceback=traceback.format_exc())
finally:
    save('result.json',result);print(json.dumps({k:v for k,v in result.items()if k not in ['commands','source']}),flush=True)
sys.exit(result['exit'])
