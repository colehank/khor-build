// Actual list-pane search components on native Glisse SearchField.
import assert from "node:assert/strict";
import {mkdirSync,writeFileSync} from "node:fs";
import path from "node:path";
import {fileURLToPath} from "node:url";
import {build} from "esbuild";
import {chromium,webkit} from "playwright-core";
const gui=fileURLToPath(new URL("..",import.meta.url));
const out=process.env.KHOR_GLISSE_CONTROLS_OUT ?? "/Volumes/disk0/Khor/caches/tmp/glisse-controls-20261204";
mkdirSync(out,{recursive:true});
const fixture=`
import React,{useRef,useState} from "react";import {createRoot} from "react-dom/client";
import {TooltipProvider} from "./src/components/ui/tooltip";
import {SideFind} from "./src/components/SideFind";import {PaneBar} from "./src/components/PaneBar";import {Button} from "./src/components/ui/button";
function Fixture(){
 const [side,setSide]=useState(""),[pane,setPane]=useState(""),[head,setHead]=useState("");
 const events=useRef({enter:0,plus:0});window.fixture={read:()=>({side,pane,head}),events:events.current};
 return <main style={{padding:20,display:"grid",gap:24,width:"min(500px,90vw)"}}>
 <SideFind label="Side search" query={side} onQuery={setSide} onEnter={()=>events.current.enter++} leading={<span>Scope</span>} plus={<Button onClick={()=>events.current.plus++}>Add</Button>}/>
 <PaneBar seat="side" inline title="Pane" searchLabel="Pane search" query={pane} onQuery={setPane}/>
 <PaneBar seat="head" searchLabel="Head search" query={head} onQuery={setHead}/>
 </main>;
}createRoot(document.getElementById("root")).render(<TooltipProvider><Fixture/></TooltipProvider>);
`;
const bundle=await build({stdin:{contents:fixture,resolveDir:gui,loader:"tsx"},bundle:true,format:"iife",write:false,alias:{"@":path.join(gui,"src")},jsx:"automatic",define:{"import.meta.env":"{}"}});
writeFileSync(path.join(out,"pane-search.js"),bundle.outputFiles[0].text);
const engine=process.env.KHOR_BROWSER ?? "chromium";
const browser=await (engine==="webkit"?webkit:chromium).launch({executablePath:engine==="webkit"?(process.env.WEBKIT ?? "/Volumes/disk0/Khor/caches/playwright/webkit-2388/pw_run.sh"):(process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),headless:true});
const errors=[];
try {
 for(const mobile of [false,true]){
  const page=await browser.newPage({viewport:mobile?{width:390,height:844}:{width:900,height:1000},hasTouch:mobile,isMobile:mobile});
  page.on("pageerror",error=>errors.push(error.message));
  await page.route("http://pane-search.test/",route=>route.fulfill({contentType:"text/html",body:'<html data-theme="dark"><style>.size-icon-rail{width:20px;height:20px}.flex{display:flex}.items-center{align-items:center}.min-w-0{min-width:0}.flex-1{flex:1}.gap-in{gap:8px}</style><body style="background:#101010;color:white;margin:0"><div id="root"></div></body></html>'}));
  await page.goto("http://pane-search.test/");await page.addScriptTag({content:bundle.outputFiles[0].text});await page.waitForFunction(()=>window.fixture);
  const side=page.getByRole("searchbox",{name:"Side search",exact:true});
  assert(await side.evaluate(el=>el.parentElement.classList.contains("lg-input")));
  await side.fill("中文");assert.equal(await page.evaluate(()=>fixture.read().side),"中文");
  await side.dispatchEvent("keydown",{key:"Enter",code:"Enter",keyCode:229,isComposing:false,bubbles:true,cancelable:true});assert.equal(await page.evaluate(()=>fixture.events.enter),0);assert(await side.evaluate(el=>el===document.activeElement));
  await side.dispatchEvent("keydown",{key:"Enter",code:"Enter",isComposing:true,bubbles:true,cancelable:true});assert.equal(await page.evaluate(()=>fixture.events.enter),0);
  await page.locator(".lg-input").filter({has:side}).getByRole("button",{name:"Clear",exact:true}).click();assert.equal(await side.inputValue(),"");assert(await side.evaluate(el=>el===document.activeElement));
  await side.fill("abc");await side.press("Escape");assert.equal(await side.inputValue(),"");await side.press("Enter");assert.equal(await page.evaluate(()=>fixture.events.enter),1);assert.equal(await side.evaluate(el=>el===document.activeElement),!mobile);
  await page.getByRole("button",{name:"Add",exact:true}).click();assert.equal(await page.evaluate(()=>fixture.events.plus),1);
  const open=page.locator("[data-search-open]");await open.click();
  const pane=page.getByRole("searchbox",{name:"Pane search",exact:true});await pane.waitFor();await page.waitForFunction(()=>document.activeElement?.hasAttribute("data-pane-search"));
  await pane.fill("filter");assert.equal(await page.evaluate(()=>fixture.read().pane),"filter");
  await pane.dispatchEvent("keydown",{key:"Escape",keyCode:229,isComposing:false,bubbles:true,cancelable:true});assert.equal(await pane.inputValue(),"filter","composition Escape must not clear");
  await pane.press("Escape");assert.equal(await pane.inputValue(),"");assert.equal(await pane.count(),1);
  await pane.press("Escape");await open.waitFor();await page.waitForFunction(()=>document.activeElement?.hasAttribute("data-search-open"));
  await open.click();await pane.fill("again");await page.locator(".lg-input").filter({has:pane}).getByRole("button",{name:"Clear",exact:true}).click();assert.equal(await page.evaluate(()=>fixture.read().pane),"");assert(await pane.evaluate(el=>el===document.activeElement));
  const head=page.getByRole("searchbox",{name:"Head search",exact:true});await head.fill("head");await head.press("Enter");assert.equal(await head.evaluate(el=>el===document.activeElement),!mobile);
  await page.screenshot({path:path.join(out,engine+(mobile?"-pane-search-mobile.png":"-pane-search-desktop.png"))});await page.close();
 }
 assert.deepEqual(errors,[]);
 console.log("Pane search: real SDK SearchField, controlled query, clear/focus, leading/+ preservation, IME229/composition, Escape clear/close/focus return and pointer-based Enter dismissal passed on desktop/touch.");
} finally {await browser.close()}
