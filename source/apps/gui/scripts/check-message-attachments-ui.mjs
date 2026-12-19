// Production sent-message controls; data and file opens are isolated fixtures.
import assert from 'node:assert/strict';
import {mkdirSync,mkdtempSync,rmSync,writeFileSync} from 'node:fs';
import {fileURLToPath} from 'node:url';
import {join} from 'node:path';
import {createServer} from 'vite';
import {chromium} from 'playwright-core';
const root=fileURLToPath(new URL('..',import.meta.url)),out=process.env.MESSAGE_ATTACHMENTS_EVIDENCE;
assert(out,'Provide a private evidence directory');mkdirSync(out,{recursive:true});
const fixture=mkdtempSync(join(root,'.message-attachments-check-')),port=24919,results=[];
writeFileSync(join(fixture,'index.html'),'<meta name="viewport" content="width=device-width,initial-scale=1"><div id="root"></div><script type="module" src="./probe.tsx"></script>');
writeFileSync(join(fixture,'probe.tsx'),`import React,{useState} from 'react';import{createRoot}from'react-dom/client';import{UserChatMessage}from'/src/views/UserChatMessage';import{AgentTranscript}from'/src/components/ai-elements/content';import{TooltipProvider}from'/src/components/ui/tooltip';import '/src/styles/tokens.css';import '/src/styles/app.css';import '/src/styles/glisse-theme.css';
const image={who:'resource',author:'user',kind:'image',name:'image/png',mime:'image/png',data:'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aT2kAAAAASUVORK5CYII='}as const;
function Probe(){const mode=new URLSearchParams(location.search).get('mode'),[opened,setOpened]=useState(''),paths=mode==='bare-path-image'||mode==='bare-path-image-unlisted'?['/image.png']:mode==='bare-path-file'?['/one.txt']:mode==='one-path'?['/one.txt']:mode==='many-path'?['/one.txt','/two.txt']:mode==='mixed'?['/one.txt']:[],resources=mode==='one-resource'||mode==='mixed'||mode==='bare-resource'||mode==='bare-marker-resource'?[image]:mode==='many-resource'?[image,{...image,name:'Second image'}]:[];return <TooltipProvider><main data-chat-scroll style={{height:'100vh',overflow:'auto',padding:'var(--gap-pane)'}}><div className="mx-auto max-w-measure text-read">{mode==='acp-message'?<AgentTranscript updates={[{sessionUpdate:'user_message_chunk',messageId:'prompt',content:{type:'text',text:'Review these attachments'}},{sessionUpdate:'user_message_chunk',messageId:'prompt',content:{type:'image',mimeType:image.mime,data:image.data}}].map(update=>JSON.stringify(update))} busy={false} fallback="" onOpenFile={setOpened}/>:<UserChatMessage text={(mode==='bare-marker-resource'?'[Image #1]':mode.startsWith('bare-')?'':'Review these attachments')+paths.map(path=>'\\n@'+path).join('')} resources={resources} machine="" shown="Fixture" onOpenFile={setOpened}/>}<output data-opened-path>{opened}</output></div></main></TooltipProvider>};createRoot(document.getElementById('root')).render(<Probe/>);`);
let server,browser;
try{
 server=await createServer({root,configFile:join(root,'vite.config.ts'),cacheDir:join(out,'vite-cache'),optimizeDeps:{entries:[join(fixture,'index.html')]},server:{host:'127.0.0.1',port,strictPort:true,hmr:false},clearScreen:false});await server.listen();
 browser=await chromium.launch({headless:true,channel:'chrome'});
 for(const width of [1200,390])for(const mode of ['one-resource','many-resource','one-path','many-path','mixed','acp-message','bare-resource','bare-path-file','bare-path-image','bare-marker-resource','bare-path-image-unlisted']){
  const page=await browser.newPage({viewport:{width,height:900},colorScheme:'dark'}),errors=[];page.on('pageerror',error=>errors.push(String(error)));
  await page.addInitScript(()=>{window.__TAURI_INTERNALS__={metadata:{currentWindow:{label:'main'},currentWebview:{label:'main',windowLabel:'main'}},invoke:async cmd=>cmd.startsWith('plugin:event|')?0:cmd==='ls'?{path:'/',entries:new URLSearchParams(location.search).get('mode')==='bare-path-image-unlisted'?[]:[{name:'image.png',dir:false,size:68}]}:cmd==='stat_text'?{total:68,at_ms:0,digest:'fixture'}:cmd==='preview'?{media:'image/png',data:'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aT2kAAAAASUVORK5CYII=',cut:false}:null,transformCallback:()=>0,unregisterCallback:()=>{},convertFileSrc:path=>path};window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};});
  try{
   await page.goto('http://127.0.0.1:'+port+'/'+fixture.split('/').at(-1)+'/index.html?mode='+mode);await page.evaluate(()=>document.documentElement.dataset.theme='dark');
   if(mode.startsWith('bare-')){
    const article=page.locator('[data-chat-user-message]');await article.waitFor();
    assert.equal(await article.locator('[data-message-attachment-preview]').count(),0,'A single attachment without words renders its content, not a chip');
    if(mode==='bare-path-file'){await article.locator('[data-chat-file]').click();assert.equal(await page.locator('[data-opened-path]').textContent(),'/one.txt');}
    else{await article.locator('[data-chat-image]').waitFor();await article.locator('[data-chat-media-preview]').click();if(mode==='bare-path-image'||mode==='bare-path-image-unlisted')assert.equal(await page.locator('[data-opened-path]').textContent(),'/image.png');else{await page.locator('[data-image-resource-preview]:visible').waitFor();await page.keyboard.press('Escape');await page.locator('[data-image-resource-preview]:visible').waitFor({state:'hidden'});}}
    assert.deepEqual(errors,[]);results.push({width,mode,inlineContent:true,errors});await page.screenshot({path:join(out,mode+'-'+width+'.png')});continue;
   }
   const trigger=page.locator('[data-message-attachment-preview]');await trigger.waitFor();const single=mode.startsWith('one-')||mode==='acp-message';
   assert.equal(await trigger.getAttribute('data-attachment-count'),single?'1':'2');if(mode==='acp-message'){assert.equal(await page.locator('[data-chat-user-message]').count(),1,'ACP text and image share one message');assert((await page.locator('[data-chat-user-message]').textContent()).includes('Review these attachments'));}assert.equal(await page.locator('[data-attachment-details][data-expanded]').count(),0);
   await trigger.click();
   if(single){
    assert.equal(await trigger.getAttribute('aria-expanded'),null,'Single attachment is a direct action');
    assert.equal(await page.locator('[data-attachment-details][data-expanded]').count(),0,'Single attachment does not open a list');
    if(mode==='one-path')assert.equal(await page.locator('[data-opened-path]').textContent(),'/one.txt','Existing file preview owner receives the exact path');
    else{await page.locator('[data-image-resource-preview]:visible').waitFor();await page.keyboard.press('Escape');await page.locator('[data-image-resource-preview]:visible').waitFor({state:'hidden'});}
   }else{
    await page.locator('[data-message-attachment-details][data-expanded]').waitFor();assert.equal(await page.locator('[data-message-attachment-list] [data-attachment-row]').count(),2);
    assert.equal(await trigger.getAttribute('aria-expanded'),'true');assert.equal(await page.locator('[data-image-resource-preview]:visible').count(),0,'Multiple attachments first open the list');
    if(mode!=='many-path'){await page.locator('[data-message-resource]').first().click();await page.locator('[data-image-resource-preview]:visible').waitFor();await page.keyboard.press('Escape');await page.locator('[data-image-resource-preview]:visible').waitFor({state:'hidden'});}
    else{await page.locator('[data-chat-file="/two.txt"]').click();assert.equal(await page.locator('[data-opened-path]').textContent(),'/two.txt');}
   }
   assert.deepEqual(errors,[]);results.push({width,mode,singleDirect:single,multipleDisclosure:!single,errors});await page.screenshot({path:join(out,mode+'-'+width+'.png')});
  }finally{await page.close();}
 }
 console.log(JSON.stringify(results));writeFileSync(join(out,'results.json'),JSON.stringify(results,null,2));
}finally{await browser?.close();await server?.close();rmSync(fixture,{recursive:true,force:true});}
