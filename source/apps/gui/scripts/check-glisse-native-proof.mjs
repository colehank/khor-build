// One real process-ownership query, without SDK loading or a S5 pass claim.
import assert from 'node:assert/strict';
import {writeFile} from 'node:fs/promises';
import {isAbsolute} from 'node:path';
import {probeWindowsNativeProcess} from './installed-gui/glisse-windows-native.mjs';
const out=process.env.KHOR_NATIVE_PROOF_OUT;assert(out&&isAbsolute(out),'provide an absolute KHOR_NATIVE_PROOF_OUT');
const events=[];let ok=false;
try{
 const options=JSON.parse(process.env.KHOR_NATIVE_PROOF_OPTIONS??'null');
 await probeWindowsNativeProcess(options,async event=>{events.push(event);await writeFile(out,JSON.stringify({schema:1,events},null,2));});
 ok=true;
}catch(error){
 if(!events.length){events.push({ok:false,stage:'request',kind:'argument',categoryCode:0,hresult:0,checkCode:0,exitCode:null,signalCode:0,timedOut:false,stdinFailed:false,stdoutBytes:0,stderrBytes:0,durationMs:0});await writeFile(out,JSON.stringify({schema:1,events},null,2));}
 process.exitCode=1;
}
console.log(JSON.stringify({scope:'native process ownership only; full CDP target and S5 still required',ok}));
