// Source-only lexical binding check across the shell extraction. Imports are
// deliberately unresolved; full type checking remains the Quality job's duty.
// No dependency installation, emitted code, browser or native build is needed.
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {createRequire} from 'node:module';
import {fileURLToPath} from 'node:url';
const require=createRequire(import.meta.url);
const ts=require(process.env.KHOR_TYPESCRIPT_MODULE||'typescript');
const root=fileURLToPath(new URL('..',import.meta.url)).replace(/\/$/,'');
const files=['src/App.tsx','src/hooks/use-shell-readings.ts','src/hooks/use-shell-navigation.ts','src/lib/shell-navigation.ts','src/lib/update-lifecycle.ts'].map(path=>root+'/'+path);
const sourceRef=process.argv.find(arg=>arg.startsWith('--source-ref='))?.slice('--source-ref='.length);
const options={noEmit:true,noResolve:true,skipLibCheck:true,target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.ESNext,jsx:ts.JsxEmit.ReactJSX};
const host=ts.createCompilerHost(options),read=host.readFile;
host.readFile=path=>sourceRef&&files.includes(path)?execFileSync('git',['show',sourceRef+':apps/gui/'+path.slice(root.length+1)],{cwd:root,encoding:'utf8'}):read(path);
const program=ts.createProgram(files,options,host);
// NoResolve marks imported packages as unavailable, but it still binds local
// variables throughout nested closures, callback arguments and JSX expressions.
const missing=new Set([2304,2552,18004]);
const diagnostics=[...program.getSyntacticDiagnostics(),...program.getSemanticDiagnostics().filter(item=>missing.has(item.code))];
const errors=diagnostics.map(item=>{const pos=item.file?.getLineAndCharacterOfPosition(item.start??0);return {file:item.file?.fileName.slice(root.length+1),line:pos?pos.line+1:null,code:item.code,message:ts.flattenDiagnosticMessageText(item.messageText,' ')};});
console.log(JSON.stringify({mode:sourceRef?'source '+sourceRef:'production',files:files.length,errors},null,2));
assert.equal(errors.length,0,'shell extraction contains an unbound source identifier or syntax error');
