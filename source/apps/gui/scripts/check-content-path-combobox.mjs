// Shared address editor: candidate selection stays inside its owning editor.
// Directory IO is mocked and the unused lazy picker is isolated. No host process or native build.
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {build} from 'esbuild';
import {chromium} from 'playwright-core';
const gui=fileURLToPath(new URL('..',import.meta.url));assert(process.env.CHECK_OUT);await fs.mkdir(process.env.CHECK_OUT,{recursive:true});
const built=await build({stdin:{resolveDir:gui,loader:'tsx',contents:`
import React from 'react';import {createRoot} from 'react-dom/client';import {ContentPathField} from './src/views/ContentPathField';
const devices=[{id:'local',name:'local',shown:'Local',face:null},{id:'remote',name:'remote',shown:'Remote',face:null}];
window.pathProbe={leaves:0,directories:[]};
createRoot(document.getElementById('root')).render(<><div style={{width:'min(480px,90vw)',height:44}}><ContentPathField device={devices[0]} devices={devices} path="/project/" mobile={false} onDirectory={(device,path)=>window.pathProbe.directories.push({machine:device.name,path})} onFile={()=>{throw Error('Unexpected file route')}} onLeave={()=>window.pathProbe.leaves++}/></div><button id="outside">Outside</button></>);
`},bundle:true,format:'iife',write:false,jsx:'automatic',alias:{'@':path.join(gui,'src')},plugins:[{name:'directory-fixture',setup(build){build.onResolve({filter:/^@\/api$/},()=>({path:'api',namespace:'directory-fixture'}));build.onResolve({filter:/^@\/components\/PathLocationPicker$/},()=>({path:'picker',namespace:'directory-fixture'}));build.onLoad({filter:/.*/,namespace:'directory-fixture'},args=>({contents:args.path==='picker'?'export default ()=>null;':`export const said=String;export const fetchLs=async(machine,path)=>({path:path||(machine==='remote'?'/remote/home':'/project'),entries:[{name:'docs',dir:true}],truncated:false});`}));}}]});
const browser=await chromium.launch({channel:'chrome',headless:true}),results=[];
try{for(const width of [1200,390]){const page=await browser.newPage({viewport:{width,height:850}}),errors=[];page.setDefaultTimeout(10000);page.on('pageerror',error=>errors.push(error.message));try{
 await page.route('http://address.test/',route=>route.fulfill({contentType:'text/html',body:'<html><style>.content-path-editor{display:flex;align-items:center;gap:8px;height:100%}.size-tab-face,.size-kind-mark{width:20px;height:20px}body{padding:20px}#outside{margin-top:300px}</style><div id="root"></div></html>'}));await page.goto('http://address.test/');await page.addScriptTag({content:built.outputFiles[0].text});
 const input=page.locator('[data-content-path-editor] input');await input.waitFor();await page.locator('[data-path-completion=docs]').waitFor();await page.locator('[data-path-completion=docs]').click();assert.equal(await input.inputValue(),'/project/docs/');
 await page.waitForTimeout(160);assert.equal(await page.evaluate(()=>pathProbe.leaves),0,'portaled directory candidates belong to the address field');await input.press('Escape');await input.press('Enter');await page.waitForFunction(()=>pathProbe.directories.length===1);assert.equal(await page.evaluate(()=>pathProbe.directories[0].path),'/project/docs/');
 await page.locator('[data-content-path-machine]').click();const remote=page.getByRole('option',{name:'Remote',exact:true});await remote.waitFor();await remote.click();await page.waitForFunction(()=>pathProbe.directories.length===2);assert.deepEqual(await page.evaluate(()=>pathProbe.directories[1]),{machine:'remote',path:'/remote/home'});assert.equal(await page.evaluate(()=>pathProbe.leaves),0,'machine candidates share the same owner too');
 await page.locator('#outside').click();await page.waitForFunction(()=>pathProbe.leaves===1);assert.deepEqual(errors,[]);results.push({width,ok:true});await page.screenshot({path:process.env.CHECK_OUT+`/address-${width}.png`});
 }catch(error){results.push({width,ok:false,error:error.message,errors});}await page.close();}}finally{await browser.close();}
await fs.writeFile(process.env.CHECK_OUT+'/results.json',JSON.stringify(results,null,2));console.log(JSON.stringify(results));if(results.some(result=>!result.ok))process.exitCode=1;
