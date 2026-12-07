// Production token/completion controller with actual Glisse surfaces.
import assert from "node:assert/strict";
import {mkdirSync,writeFileSync} from "node:fs";import path from "node:path";import {fileURLToPath} from "node:url";
import {build} from "esbuild";import {chromium,webkit} from "playwright-core";
const gui=fileURLToPath(new URL("..",import.meta.url)),out=process.env.KHOR_GLISSE_CONTROLS_OUT??"/Volumes/disk0/Khor/caches/tmp/glisse-controls-20261204";mkdirSync(out,{recursive:true});
const fixture=`
import React,{useRef,useState} from "react";import {createRoot} from "react-dom/client";import {Omnibox} from "./src/components/Omnibox";
function Fixture(){
 const [query,onQuery]=useState(""),[chosen,setChosen]=useState(["dev:a"]),[shown,show]=useState(true);const events=useRef({submits:[],leave:0});
 window.fixture={read:()=>({query,chosen}),events:events.current,hide:()=>show(false)};
 return <main style={{padding:24,width:"min(500px,85vw)"}}>{shown&&<Omnibox label="Tokens" field float query={query} onQuery={onQuery} chosen={chosen}
 onToggle={key=>setChosen(now=>now.includes(key)?now.filter(item=>item!==key):[...now,key])}
 onLeave={()=>events.current.leave++} onSubmit={text=>events.current.submits.push(text)}
 axes={[{key:"devices",label:"Devices",candidates:[{key:"dev:a",label:"Alpha"},{key:"dev:b",label:"Beta"}]},{key:"path",label:"Paths",role:"text",candidates:[{key:"/proj/",label:"/proj/"},{key:"/proj/src/",label:"/proj/src/"}]}]}/>}</main>;
}createRoot(document.getElementById("root")).render(<Fixture/>);
`;
const bundle=await build({stdin:{contents:fixture,resolveDir:gui,loader:"tsx"},bundle:true,format:"iife",write:false,alias:{"@":path.join(gui,"src")},jsx:"automatic",define:{"import.meta.env":"{}"}});
writeFileSync(path.join(out,"omnibox.js"),bundle.outputFiles[0].text);
const engine=process.env.KHOR_BROWSER??"chromium",browser=await(engine==="webkit"?webkit:chromium).launch({executablePath:engine==="webkit"?(process.env.WEBKIT??"/Volumes/disk0/Khor/caches/playwright/webkit-2388/pw_run.sh"):(process.env.CHROME??"/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),headless:true});
const errors=[];
try{
 for(const mobile of[false,true]){
  const page=await browser.newPage({viewport:mobile?{width:390,height:844}:{width:900,height:900},hasTouch:mobile,isMobile:mobile});
  page.on("pageerror",error=>errors.push(error.message));
  await page.route("http://omnibox.test/",route=>route.fulfill({contentType:"text/html",body:'<html data-theme="dark"><style>:root{--glass-btn:32px;--radius-menu:12px;--radius-glass-btn:16px;--menu-inset:0px}.size-icon-rail{width:20px;height:20px}.size-affordance{width:16px;height:16px}.min-h-glass-btn{min-height:var(--glass-btn)}.size-glass-btn{width:var(--glass-btn);height:var(--glass-btn)}.flex{display:flex}.flex-wrap{flex-wrap:wrap}.flex-1{flex:1}.items-center{align-items:center}.min-w-0{min-width:0}.w-full{width:100%}.relative{position:relative}.absolute{position:absolute}.top-full{top:100%}.z-20{z-index:20}.bg-transparent{background:transparent}.border-0{border:0}.overflow-hidden{overflow:hidden}</style><body style="margin:0;background:#101010;color:white"><div id="root"></div></body></html>'}));
  await page.goto("http://omnibox.test/");await page.addScriptTag({content:bundle.outputFiles[0].text});await page.waitForFunction(()=>window.fixture);
  const input=page.getByRole("searchbox",{name:"Tokens",exact:true}),surface=page.locator("[data-omnibox]");
  assert(await surface.evaluate(el=>el.classList.contains("lg-glass")));assert.equal(await surface.locator(".lg-glass").count(),0,"no nested control glass");
  await input.focus();await page.locator('[data-chip-remove="dev:a"]').click();assert.deepEqual(await page.evaluate(()=>fixture.read().chosen),[]);assert(await input.evaluate(el=>el===document.activeElement));
  await input.fill("Bet");await input.dispatchEvent("keydown",{key:"Enter",code:"Enter",keyCode:229,isComposing:false,bubbles:true,cancelable:true});assert.deepEqual(await page.evaluate(()=>fixture.read().chosen),[]);
  await input.press("Enter");assert.deepEqual(await page.evaluate(()=>fixture.read().chosen),["dev:b"]);assert.equal(await input.inputValue(),"");
  await input.press("Backspace");assert.deepEqual(await page.evaluate(()=>fixture.read().chosen),[],"tokens delete whole");
  await input.click();await page.locator('[data-omni-item="dev:b"]').click();assert.deepEqual(await page.evaluate(()=>fixture.read().chosen),["dev:b"]);assert(await input.evaluate(el=>el===document.activeElement));
  await input.fill("literal");await page.locator("[data-search-clear]").click();assert.deepEqual(await page.evaluate(()=>fixture.read()),{query:"",chosen:[]});assert(await input.evaluate(el=>el===document.activeElement));
  await input.fill("/pr");await input.press("Tab");assert.equal(await input.inputValue(),"/proj/");assert.deepEqual(await page.evaluate(()=>fixture.events.submits),[]);
  await input.press("Enter");assert.deepEqual(await page.evaluate(()=>fixture.events.submits),["/proj/"]);
  await page.locator('[data-omni-item="/proj/src/"]').click();assert.deepEqual(await page.evaluate(()=>fixture.events.submits),["/proj/","/proj/src/"]);assert.equal(await input.inputValue(),"/proj/src/");
  await input.press("Escape");assert.equal(await page.locator("[data-omni-menu]").count(),0,"closed menu unmounts SDK material");
  await input.press("Escape");assert.equal(await page.evaluate(()=>fixture.events.leave),1);
  await input.click();assert(await page.locator("[data-omni-menu]").evaluate(el=>el.classList.contains("lg-glass")));
  await page.evaluate(()=>{Object.defineProperty(document,"hidden",{configurable:true,value:true});document.dispatchEvent(new Event("visibilitychange"))});
  await page.waitForFunction(()=>document.querySelector("[data-omni-menu]")?.getAttribute("data-khor-native")==="hidden-menu");assert.equal(await page.locator("[data-omni-menu].lg-glass").count(),0);
  await page.evaluate(()=>{Object.defineProperty(document,"hidden",{configurable:true,value:false});document.dispatchEvent(new Event("visibilitychange"))});
  await page.waitForFunction(()=>document.querySelector("[data-omni-menu]")?.classList.contains("lg-glass"));assert.equal(await input.inputValue(),"/proj/src/");
  await page.screenshot({path:path.join(out,engine+(mobile?"-omnibox-mobile.png":"-omnibox-desktop.png"))});await page.evaluate(()=>fixture.hide());assert.equal(await page.locator("[data-omnibox], [data-omni-menu]").count(),0);
  await page.close();
 }
 assert.deepEqual(errors,[]);console.log("Omnibox: SDK material without nested lenses; token remove/Backspace/clear-all, native focus/IME, Tab completion/Enter navigation/row release, Escape, hidden bare menu and unmount passed on desktop/touch.");
}finally{await browser.close()}
