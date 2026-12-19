// Small real Windows input contrast. No App, ownership claim, user data,
// network, dependency install or compilation. Does not validate native S5.
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {writeFile} from 'node:fs/promises';
import {join,isAbsolute} from 'node:path';
assert(process.platform==='win32','run the input contrast on Windows');
const out=process.env.KHOR_PROOF_INPUT_OUT;assert(out&&isAbsolute(out),'pass absolute KHOR_PROOF_INPUT_OUT');
const system=Object.fromEntries(Object.entries(process.env).filter(([key])=>/^(SystemRoot|WinDir|ComSpec|TEMP|TMP|Path|PATHEXT)$/i.test(key)));
const executable=join(process.env.SystemRoot,'System32','WindowsPowerShell','v1.0','powershell.exe');
const payload=JSON.stringify({marker:'isolated-input',count:3});
const scripts={
 noop:`$ErrorActionPreference='Stop';[Console]::Out.WriteLine('{"ok":true}')`,
 environment:`$ErrorActionPreference='Stop';$task=$env:KHOR_NATIVE_PROOF_REQUEST|ConvertFrom-Json;if($task.marker -ne 'isolated-input' -or $task.count -ne 3){exit 32};[Console]::Out.WriteLine('{"ok":true}')`,
 'stdin-read-to-end':`$ErrorActionPreference='Stop';[Console]::InputEncoding=[Text.UTF8Encoding]::new($false);$task=[Console]::In.ReadToEnd()|ConvertFrom-Json;if($task.marker -ne 'isolated-input' -or $task.count -ne 3){exit 32};[Console]::Out.WriteLine('{"ok":true}')`,
};
const results=[];
for(const mode of ['noop','environment','stdin-read-to-end']){
 const began=performance.now(),piped=mode==='stdin-read-to-end';let stdout='',stderrBytes=0,stdoutBytes=0,timedOut=false,spawnFailed=false,stdinFailed=false;
 const child=spawn(executable,['-NoProfile','-NonInteractive','-EncodedCommand',Buffer.from(scripts[mode],'utf16le').toString('base64')],{env:{...system,...(mode==='environment'?{KHOR_NATIVE_PROOF_REQUEST:payload}:{})},stdio:[piped?'pipe':'ignore','pipe','pipe'],windowsHide:true});
 child.stdout.setEncoding('utf8').on('data',chunk=>{stdoutBytes+=Buffer.byteLength(chunk);stdout=(stdout+chunk).slice(-4096)});
 child.stderr.on('data',chunk=>stderrBytes+=chunk.length);child.once('error',()=>spawnFailed=true);child.stdin?.on('error',()=>stdinFailed=true);
 const done=new Promise(resolve=>child.once('close',(code,signal)=>resolve({code,signal})));
 const timer=setTimeout(()=>{timedOut=true;child.kill();},3000);if(piped)child.stdin.end(payload);
 let exit;try{exit=await done;}finally{clearTimeout(timer);}
 let reply;try{reply=JSON.parse(stdout.replace(/^\uFEFF/,'').trim());}catch{}
 results.push({mode,ok:exit.code===0&&reply?.ok===true&&!timedOut&&!spawnFailed,exitCode:Number.isInteger(exit.code)?exit.code:null,signalCode:exit.signal==='SIGTERM'?1:exit.signal?2:0,timedOut,spawnFailed,stdinFailed,stdoutBytes,stderrBytes,durationMs:performance.now()-began});
 await writeFile(out,JSON.stringify({schema:1,scope:'PowerShell input only; not native ownership or S5 acceptance',results},null,2));
}
console.log(JSON.stringify({scope:'PowerShell input contrast only',results}));
assert(results[0].ok&&results[1].ok,'PowerShell startup/environment input control failed');
