// Real SessionLinkScope -> real handoff events. React rendering/known-file
// discovery are controlled; no App, browser, transport or user store starts.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {createRequire} from 'node:module';
import {sessionCwdOnScreen} from '../src/lib/session-cwd.ts';
import {askOpenPath,askOpenUrl,OPEN_PATH_EVENT,OPEN_URL_EVENT} from '../src/lib/composer-handoff.ts';
const require=createRequire(import.meta.url);
// typescript is already a GUI devDependency. An explicit module path lets the
// source-only coordinator use its installed parser without installing packages.
const ts=require(process.env.KHOR_TYPESCRIPT_MODULE||'typescript');
let source=readFileSync(new URL('../src/views/SessionLinkScope.tsx',import.meta.url),'utf8');
assert(process.argv.slice(2).every(arg=>arg==='--drop-session'),'Only --drop-session is supported; legacy App.sessionHome no longer exists');
const negative=process.argv.includes('--drop-session');
if(negative)source=source.replaceAll(',row.id)',')');
const transformed=ts.transpileModule(source,{fileName:'SessionLinkScope.tsx',reportDiagnostics:true,compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.ESNext,jsx:ts.JsxEmit.React}});
assert.deepEqual(transformed.diagnostics,[],'production scope must parse');
const code=transformed.outputText.replace(/^import .*;\n/gm,'').replace('export function SessionLinkScope','function SessionLinkScope');
const React={createElement:(type,props,...children)=>({type,props,children})};
const known=()=>true,see=()=>{},discoveries=[];
const SessionLinkScope=Function('React','useMemo','useKnownFiles','sessionCwdOnScreen','LinkHomeProvider','ShowFileProvider','askOpenPath','askOpenUrl',code+';return SessionLinkScope;')(
  React,run=>run(),(machine,root)=>{discoveries.push({machine,root});return {known,see};},sessionCwdOnScreen,'LinkHomeProvider','ShowFileProvider',askOpenPath,askOpenUrl);
const saved={window:globalThis.window,CustomEvent:globalThis.CustomEvent,document:globalThis.document};
const calls=[];globalThis.window=new EventTarget();
globalThis.CustomEvent=class extends Event{constructor(type,{detail}){super(type);this.detail=detail;}};
globalThis.document={querySelector:()=>null};
for(const name of [OPEN_PATH_EVENT,OPEN_URL_EVENT])window.addEventListener(name,event=>calls.push({name,...event.detail}));
const row=(id='session-a',home='agent-machine',place='/project')=>({id,home,place});
function render(session=row()){
 const tree=SessionLinkScope({row:session,children:'same-content'});
 assert.equal(tree.type,'LinkHomeProvider');const nested=tree.children[0];assert.equal(nested.type,'ShowFileProvider');
 return {home:tree.props.value,showFile:nested.props.value};
}
const results=[];
function check(name,run){try{calls.length=0;run();results.push({name,pass:true});}catch(error){results.push({name,pass:false,error:String(error)});}}
try{
 check('ordinary file preserves exact path, line, machine and originating session',()=>{render().home.open('/project/a.ts',19);assert.deepEqual(calls,[{name:OPEN_PATH_EVENT,machine:'agent-machine',path:'/project/a.ts',dir:false,line:19,session:'session-a'}]);});
 check('ordinary URL preserves exact address and originating session',()=>{render().home.openPage('http://localhost:8080/a?q=1');assert.deepEqual(calls,[{name:OPEN_URL_EVENT,machine:'agent-machine',url:'http://localhost:8080/a?q=1',session:'session-a'}]);});
 check('URL works without a session working directory',()=>{const f=render(row('no-cwd','machine',''));assert(f.home);assert.equal(f.home.root,'');f.home.openPage('https://example.invalid/');assert.deepEqual(calls,[{name:OPEN_URL_EVENT,machine:'machine',url:'https://example.invalid/',session:'no-cwd'}]);});
 check('no selected conversation has neither context nor file handoff',()=>{const f=render(null);assert.equal(f.home,null);f.showFile('machine','/project/a.ts');assert.deepEqual(calls,[]);});
 check('ShowFile uses actual source machine and the same session identity',()=>{render().showFile('file-machine','C:\\Work\\a b.txt');assert.deepEqual(calls,[{name:OPEN_PATH_EVENT,machine:'file-machine',path:'C:\\Work\\a b.txt',dir:false,line:null,session:'session-a'}]);});
 check('workspace and retained scopes cannot borrow another session identity',()=>{const first=render(row('workspace-child','remote-a')),second=render(row('retained-tab','remote-b'));first.home.open('/a',null);second.home.openPage('https://example.invalid/b');first.showFile('remote-a','/c');assert.deepEqual(calls.map(call=>[call.machine,call.session]),[['remote-a','workspace-child'],['remote-b','retained-tab'],['remote-a','workspace-child']]);});
 check('current runtime cwd and known-file ownership stay with this scope',()=>{const f=render({...row(),doing:{cwd:'/running'}});assert.equal(f.home.root,'/running');assert.equal(f.home.known,known);assert.equal(f.home.see,see);assert.deepEqual(discoveries.at(-1),{machine:'agent-machine',root:'/running'});});
 check('a kept terminal cannot supply another scope working directory',()=>{document.querySelector=()=>({dataset:{keptTerminal:'other'},querySelector:()=>({__marks:{cwd:()=>'/wrong'}})});assert.equal(render().home.root,'/project');});
 check('matching visible terminal supplies current directory without changing source identity',()=>{document.querySelector=()=>({dataset:{keptTerminal:'session-a'},querySelector:()=>({__marks:{cwd:()=>'/visible'}})});const f=render();assert.equal(f.home.root,'/visible');f.home.open('/visible/file',7);assert.equal(calls[0].session,'session-a');});
}finally{globalThis.window=saved.window;globalThis.CustomEvent=saved.CustomEvent;globalThis.document=saved.document;}
console.log(JSON.stringify({mode:negative?'negative control: omit source session':'production',results},null,2));assert(results.every(result=>result.pass),'session content routing regressions');
