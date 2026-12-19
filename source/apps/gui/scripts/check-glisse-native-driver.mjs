// Pure protocol/DOM-contract tests. Does not claim a Windows installed run.
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {validateNativeProcessFacts,validBundledUrl,decodeNativeProcessReply} from './installed-gui/glisse-windows-native.mjs';
import {glisseControlImplementation} from './installed-gui/glisse-comparison.mjs';
const facts={appAlive:true,imageMatches:true,descendsFromApp:true,profileMatches:true,windowFound:true,appPid:17,browserPid:23,browserName:'msedgewebview2.exe',appStart:'1234',browserStart:'1235',refreshHz:60};
assert.equal(validateNativeProcessFacts({...facts},17).browserPid,23);
for(const key of ['appAlive','imageMatches','descendsFromApp','profileMatches','windowFound'])assert.throws(()=>validateNativeProcessFacts({...facts,[key]:false},17));
for(const changed of [{appPid:18},{browserPid:0},{browserName:'chrome.exe'},{appStart:''},{browserStart:''}])assert.throws(()=>validateNativeProcessFacts({...facts,...changed},17));
for(const url of ['http://tauri.localhost/','https://tauri.localhost/index.html'])assert(validBundledUrl(url));
for(const url of ['https://example.com/','http://tauri.localhost.example/','http://127.0.0.1/','data:text/html,hello','bad'])assert(!validBundledUrl(url));
const control=({native=false,radio=false,segmented=false,tab=false}={})=>({
 hasAttribute:key=>native&&key==='data-navigation-glass-native',
 matches:selector=>selector==='[role=radiogroup]'&&(radio||segmented)||selector==='.lg-radio-group'&&radio,
 querySelector:selector=>selector==='.lg-radio'?radio:selector==='.lg-tab,.lg-tab-lens,.lg-segmented-thumb'&&(tab||segmented),
});
assert.equal(glisseControlImplementation(control({tab:true})),'glisse');
assert.equal(glisseControlImplementation(control({segmented:true})),'glisse','SDK SegmentedControl has role=radiogroup but is a spring control');
assert.equal(glisseControlImplementation(control({radio:true})),'glisse-radio-group');
assert.equal(glisseControlImplementation(control({native:true})),'native-navigation');
assert.equal(glisseControlImplementation(control()),'unknown');
const fail=decodeNativeProcessReply({stdout:JSON.stringify({ok:false,stage:'display-type',kind:'permission',categoryCode:1,hresult:-2147024891,message:'private-token',path:'private-home'}),stderr:'private-home private-token',code:31});
assert.equal(fail.diagnostic.stage,'display-type');assert.equal(fail.diagnostic.kind,'permission');assert.equal(fail.diagnostic.hresult,-2147024891);assert(!JSON.stringify(fail).includes('private-'));
const success=decodeNativeProcessReply({stdout:JSON.stringify({ok:true,facts}),code:0});assert.deepEqual(success.facts,facts);
assert(!decodeNativeProcessReply({stdout:JSON.stringify({ok:true,facts}),code:31}).facts,'a successful frame cannot override nonzero process exit');
assert.equal(decodeNativeProcessReply({stderr:'ParserError private-home',code:1}).diagnostic.kind,'parse');
assert.equal(decodeNativeProcessReply({stdout:'bad',code:0}).diagnostic.kind,'invalid-reply');
assert.equal(decodeNativeProcessReply({stdout:'',code:1,stdinFailed:true}).diagnostic.stage,'stdin');
assert.equal(decodeNativeProcessReply({stdout:JSON.stringify({ok:false,stage:'request',kind:'argument'}),code:31,stdinFailed:true}).diagnostic.stage,'request','late EPIPE must not hide the actual PowerShell stage');
assert.equal(decodeNativeProcessReply({spawnCode:'ENOENT'}).diagnostic.kind,'not-found');
assert.equal(decodeNativeProcessReply({timedOut:true,signal:'SIGTERM'}).diagnostic.kind,'timeout');
assert.equal(decodeNativeProcessReply({stdout:'{"progress":true,"stage":"request"}\n{"progress":true,"stage":"listen-port"}\n',timedOut:true}).diagnostic.stage,'listen-port','timeouts retain the last flushed real PowerShell stage');
assert.deepEqual(decodeNativeProcessReply({stdout:'{"progress":true,"stage":"request"}\n'+JSON.stringify({ok:true,facts}),code:0}).facts,facts);
assert(!decodeNativeProcessReply({stdout:'private-unexpected-frame\n'+JSON.stringify({ok:true,facts}),code:0}).facts,'malformed progress cannot become a successful proof');
assert.equal(decodeNativeProcessReply({stdout:JSON.stringify({ok:false,stage:'private-home',kind:'private-token'}),code:31}).diagnostic.stage,'process','protocol labels must belong to fixed enums');
const source=await readFile(new URL('./installed-gui/glisse-windows-native.mjs',import.meta.url),'utf8');
const native=await readFile(new URL('./installed-gui/glisse-win32-proof.py',import.meta.url),'utf8');
assert(source.includes('Target.getTargetInfo')&&source.includes("['-I','-B',script]")&&!source.includes('powershell.exe'));
assert(native.includes('GetExtendedTcpTable')&&native.includes('QueryFullProcessImageNameW')&&native.includes('CommandLineToArgvW'));
assert(!/CreateToolhelp32Snapshot|ReadProcessMemory|EnumProcesses/.test(native),'ownership may not enumerate process metadata or inspect remote memory');
assert.equal(decodeNativeProcessReply({stdout:JSON.stringify({ok:false,stage:'listen-port',kind:'ownership',checkCode:9}),code:31}).diagnostic.checkCode,9);
console.log('PASS installed Glisse native ownership, fixed private-safe process diagnostics and exact SDK segmented-vs-radio contract (not native acceptance)');
