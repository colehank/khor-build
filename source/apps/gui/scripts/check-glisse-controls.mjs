// Real SDK controls and the application compatibility boundary, source-only.
// Build artifacts stay outside the worktree; no native generation/build hooks.
import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";
import { chromium, webkit } from "playwright-core";

const gui = fileURLToPath(new URL("..", import.meta.url));
const artifacts = process.env.KHOR_GLISSE_CONTROLS_OUT ?? "/Volumes/disk0/Khor/caches/tmp/glisse-controls-20261204";
mkdirSync(artifacts, { recursive: true });
const fixture = `
import React,{useRef,useState} from "react";
import {createRoot} from "react-dom/client";
import {Button} from "./src/components/ui/button";
import {Input,SearchField} from "./src/components/ui/input";
import {Switch} from "./src/components/settings/Switch";
import {Slider} from "./src/components/settings/Slider";
import {SegmentedControl} from "./src/components/ui/segmented-control";
function Fixture(){
 const [text,setText]=useState(""),[search,setSearch]=useState("query"),[on,setOn]=useState(false),[range,setRange]=useState(2),[choice,setChoice]=useState("a");
 const ref=useRef(null), counts=useRef({click:0,submit:0,input:0,change:0,switch:0,composition:0});
 window.fixture={counts:counts.current,focus:()=>ref.current.focus(),read:()=>({text,search,on,range,choice})};
 return <main style={{padding:24,display:"grid",gap:16,width:500}}>
  <form onSubmit={e=>{e.preventDefault();counts.current.submit++}}>
   <Button aria-label="Press" onClick={()=>counts.current.click++}>Press</Button>
   <Button type="submit">Submit</Button>
   <Button size="md">Explicit medium</Button>
   <Button disabled>Disabled</Button>
   <Button loading>Loading</Button>
   <Button size="icon" aria-label="Icon"><svg viewBox="0 0 24 24"><path d="M4 12h16" stroke="currentColor"/></svg></Button>
  </form>
  <Input ref={ref} aria-label="Legacy input" value={text} onInput={()=>counts.current.input++} onChange={e=>{if(e.target!==e.currentTarget)throw Error("bad currentTarget");counts.current.change++;setText(e.currentTarget.value)}} onCompositionEnd={()=>counts.current.composition++}/>
  <SearchField aria-label="Search" value={search} onValueChange={setSearch}/>
  <Switch label="Switch" on={on} onToggle={()=>{counts.current.switch++;setOn(!on)}}/>
  <Switch label="Disabled switch" on={false} disabled onToggle={()=>{throw Error("disabled switched")}}/>
  <Slider label="Scale" value={range} min={1} max={4} ticks={4} onChange={setRange} small="A" large="A"/>
  <SegmentedControl label="View" value={choice} onChange={setChoice} options={[{key:"a",label:"Alpha"},{key:"b",label:"Beta"},{key:"c",label:"Gamma"}]}/>
  <SegmentedControl label="Disabled choice" value="a" onChange={()=>{}} options={[{key:"a",label:"Available"},{key:"b",label:"Unavailable",disabled:true}]}/>
 </main>
}
createRoot(document.getElementById("root")).render(<Fixture/>);
`;
const built = await build({stdin:{contents:fixture,resolveDir:gui,loader:"tsx"},bundle:true,format:"iife",write:false,alias:{"@":path.join(gui,"src")},jsx:"automatic",plugins:[{name:"quiet-haptics",setup(build){build.onResolve({filter:/^@\/lib\/haptics$/},()=>({path:"haptics",namespace:"fixture"}));build.onLoad({filter:/.*/,namespace:"fixture"},()=>({contents:"export const feel=()=>{};"}));}}]});
writeFileSync(path.join(artifacts,"controls.js"),built.outputFiles[0].text);
const engine=process.env.KHOR_BROWSER ?? "chromium";
const browser=await (engine==="webkit"?webkit:chromium).launch({executablePath:engine==="webkit"?(process.env.WEBKIT ?? "/Volumes/disk0/Khor/caches/playwright/webkit-2388/pw_run.sh"):(process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),headless:true});
const errors=[];
try{
 for(const mobile of [false,true]){
  const page=await browser.newPage({viewport:mobile?{width:390,height:844}:{width:900,height:900},hasTouch:mobile,isMobile:mobile});
  page.on("pageerror",error=>errors.push(error.message));
  await page.setContent('<html data-theme="dark"><body style="margin:0;background:#101010;color:white"><div id="root"></div></body></html>');
  await page.addScriptTag({content:built.outputFiles[0].text});
  await page.waitForFunction(()=>window.fixture);
  assert(await page.getByRole("button",{name:"Press",exact:true}).evaluate(el=>el.hasAttribute('data-khor-action')&&!el.classList.contains('lg-glass')),'ordinary content actions have no optical surface');
  assert.equal(await page.getByRole("button",{name:"Press",exact:true}).getAttribute("data-control-size"),"default");
  assert.equal(await page.getByRole("button",{name:"Explicit medium",exact:true}).getAttribute("data-control-size"),"md");
  await page.getByRole("button",{name:"Press",exact:true}).click();
  assert.equal(await page.evaluate(()=>fixture.counts.click),1);
  assert.equal(await page.evaluate(()=>fixture.counts.submit),0,"default action must not submit forms");
  await page.getByRole("button",{name:"Submit",exact:true}).click();
  assert.equal(await page.evaluate(()=>fixture.counts.submit),1);
  assert(await page.getByRole("button",{name:"Disabled",exact:true}).isDisabled());
  assert.equal(await page.getByRole("button",{name:"Loading",exact:true}).getAttribute("aria-busy"),"true");
  assert.equal(await page.getByRole("button",{name:"Icon",exact:true}).getAttribute("data-icon-only"),"true");
  assert.equal(await page.getByRole("textbox",{name:"Legacy input"}).evaluate(el=>el.parentElement.dataset.size),mobile?"lg":"md");
  await page.evaluate(()=>fixture.focus());
  assert(await page.getByRole("textbox",{name:"Legacy input"}).evaluate(el=>el===document.activeElement));
  await page.getByRole("textbox",{name:"Legacy input"}).fill("中文 abc");
  assert.equal(await page.evaluate(()=>fixture.read().text),"中文 abc");
  assert.equal(await page.evaluate(()=>fixture.counts.change),1,"legacy callback fires once");
  assert.equal(await page.evaluate(()=>fixture.counts.input),1);
  await page.getByRole("textbox",{name:"Legacy input"}).dispatchEvent("compositionend",{data:"文"});
  assert.equal(await page.evaluate(()=>fixture.counts.composition),1,"composition event remains native");
  await page.locator(".lg-input").filter({has:page.getByRole("searchbox",{name:"Search"})}).getByRole("button").click();
  assert.equal(await page.evaluate(()=>fixture.read().search),"","public value API supports SDK clearing");
  const switchBox=await page.getByRole("switch",{name:"Switch",exact:true}).boundingBox();
  assert(Math.abs(switchBox.height-(mobile?26:20))<0.1,"Switch appearance follows pointer size");
  assert(Math.abs(switchBox.width-(mobile?62:48))<0.5,"SDK thumb and track scale together");
  await page.getByRole("switch",{name:"Switch",exact:true}).click();
  assert.equal(await page.evaluate(()=>fixture.read().on),true);
  assert.equal(await page.evaluate(()=>fixture.counts.switch),1);
  assert(await page.getByRole("switch",{name:"Disabled switch"}).isDisabled());
  await page.getByRole("slider",{name:"Scale"}).focus();
  await page.getByRole("slider",{name:"Scale"}).press("ArrowRight");
  assert.equal(await page.evaluate(()=>fixture.read().range),3);
  const group=page.getByRole("radiogroup",{name:"View",exact:true});
  assert(await group.evaluate(el=>el.classList.contains("lg-segmented")));
  await group.getByRole("radio",{name:"Alpha",exact:true}).focus();
  await group.getByRole("radio",{name:"Alpha",exact:true}).press("ArrowRight");
  assert.equal(await page.evaluate(()=>fixture.read().choice),"b");
  assert.equal(await group.getByRole("radio",{name:"Beta",exact:true}).getAttribute("aria-checked"),"true");
  assert(await page.getByRole("radio",{name:"Unavailable",exact:true}).isDisabled());
  await page.screenshot({path:path.join(artifacts,engine+(mobile?"-mobile.png":"-desktop.png"))});
  await page.close();
 }
 assert.deepEqual(errors,[]);
 console.log("Glisse controls: real SDK roots, form/disabled/loading/icon semantics, native refs/events/IME, clearable search, switch/slider/segment keyboard and disabled choices passed on desktop and touch.");
}finally{await browser.close()}
