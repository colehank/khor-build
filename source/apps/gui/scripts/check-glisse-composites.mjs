// Source-only integration checks for native Glisse facades and rich choices.
import assert from "node:assert/strict";
import {pickPopup} from "./popup-helpers.mjs";
import {mkdirSync,writeFileSync,readFileSync} from "node:fs";
import path from "node:path";
import {fileURLToPath} from "node:url";
import {build} from "esbuild";
import {chromium,webkit} from "playwright-core";
const gui=fileURLToPath(new URL("..",import.meta.url));
const artifacts=process.env.KHOR_GLISSE_CONTROLS_OUT ?? "/Volumes/disk0/Khor/caches/tmp/glisse-controls-20261204";
mkdirSync(artifacts,{recursive:true});
const fixture=`
import React,{useRef,useState} from "react";import {createRoot} from "react-dom/client";
import {Checkbox} from "./src/components/ui/checkbox";
import {RadioGroup} from "./src/components/ui/radio-group";
import {Stepper} from "./src/components/ui/stepper";
import {Select} from "./src/components/ui/select";
import {Progress} from "./src/components/ui/progress";
import {Spinner} from "./src/components/ui/spinner";
import {ChoiceField} from "./src/components/ui/choice-field";
import {PopupButton} from "./src/components/ui/popup-button";
import {GlassCircle,GlassCapsule,GlassItem} from "./src/components/Glass";
import {Toolbar as GlassToolbar} from "glisse";
import {ContentScope} from "./src/components/ContentScope";
import {ConfigSections} from "./src/views/more/ConfigRows";
import {OverlayPortalContext} from "./src/components/ui/overlay-portal";
window.configFixture={rows:[{name:"limit",label:"Limit",note:null,value:"off",page:"appearance",section:"example",section_label:"Example",choices:[{value:"off",label:"Off"},...Array.from({length:15},(_,i)=>({value:String(i+1),label:String(i+1)}))]},{name:"theme",label:"Theme",note:null,value:"dark",page:"appearance",section:"example",section_label:"Example",choices:[{value:"light",label:"Light"},{value:"dark",label:"Dark"},{value:"auto",label:"Automatic"}]}]};
function Fixture(){
 const [check,setCheck]=useState(false),[radio,setRadio]=useState("a"),[number,setNumber]=useState(1),[select,setSelect]=useState("a"),[plain,setPlain]=useState("a"),[literal,setLiteral]=useState(""),[checked,setChecked]=useState(new Set()),[multi,setMulti]=useState(""),[host,setHost]=useState(null);
 const [scope,setScope]=useState("workspace");
 const [configTick,setConfigTick]=useState(0);
 const events=useRef({action:0,pick:0,submit:0,circle:0,item:0,toolbar:0});
 window.fixture={read:()=>({check,radio,number,select,plain,literal,scope,checked:[...checked]}),events:events.current,open:()=>host.showModal(),configRender:()=>setConfigTick(n=>n+1)};
 const options=[{id:"a",label:"Alpha"},{id:"b",label:"Beta",terms:"second"}];
 return <main style={{padding:20,display:"grid",gap:12,width:"min(500px,90vw)"}}>
  <Checkbox aria-label="Check" checked={check} onCheckedChange={setCheck}/>
  <Checkbox aria-label="Mixed" indeterminate/>
  <RadioGroup aria-label="Radio" value={radio} onValueChange={setRadio} items={[{value:"a",label:"Radio A"},{value:"b",label:"Radio B"}]}/>
  <Stepper aria-label="Number" value={number} onValueChange={setNumber} min={0} max={2}/>
  <Select aria-label="Select" value={select} onValueChange={setSelect} items={[{value:"a",label:"Select A"},{value:"b",label:"Select B"}]}/>
  <Progress aria-label="Known progress" value={45} max={100}/><Progress aria-label="Unknown progress"/><Spinner aria-label="Loading"/>
  <GlassCircle aria-label="Circle" tip={false} onClick={()=>events.current.circle++}><svg viewBox="0 0 24 24"><path d="M6 12h12"/></svg></GlassCircle>
  <GlassCapsule><GlassItem aria-label="Text action" tip={false}>Text action</GlassItem><GlassItem aria-label="Item" tip={false} onClick={()=>events.current.item++}><svg viewBox="0 0 24 24"><path d="M6 12h12"/></svg></GlassItem></GlassCapsule>
  <GlassToolbar aria-label="Tools" items={[[{label:"Toolbar act",onSelect:()=>events.current.toolbar++}]]}/>
  <ChoiceField presentation="plain" label="Entity" selected={plain} value={options.find(o=>o.id===plain).label} options={options} onPick={id=>{events.current.pick++;setPlain(id)}} onSubmit={()=>events.current.submit++}/>
  <ChoiceField label="Literal" value={literal} onInput={setLiteral} options={[{id:"rich",label:"Rich",icon:<svg viewBox="0 0 24 24"/>}]} onPick={setLiteral} actions={[{id:"act",label:"Action",run:()=>events.current.action++}]}/>
  <ChoiceField label="Multiple" value="Choose" checked={checked} keepOpenOnPick options={options} onPick={id=>setChecked(now=>{const next=new Set(now);next.has(id)?next.delete(id):next.add(id);return next})}/>
  <ChoiceField label="Multiline" value={multi} onInput={setMulti} multiline options={[]} onPick={()=>{}}/>
  <ContentScope value={scope} onChange={setScope} segmented/>
  <PopupButton label="Unknown" value="retired" choices={[{value:"a",label:"Alpha"}]} onPick={()=>{}}/>
  <ConfigSections page="appearance" onChanged={()=>setConfigTick(n=>n+1)}/>
  <dialog ref={setHost}><OverlayPortalContext.Provider value={host}><ChoiceField label="Dialog choice" value="" options={[{id:"d",label:"Dialog row",icon:<svg viewBox="0 0 24 24"/>}]} onPick={()=>{}}/></OverlayPortalContext.Provider></dialog>
 </main>
}createRoot(document.getElementById("root")).render(<Fixture/>);
`;
const built=await build({stdin:{contents:fixture,resolveDir:gui,loader:"tsx"},bundle:true,format:"iife",write:false,alias:{"@":path.join(gui,"src")},jsx:"automatic",plugins:[{name:"config-backend",setup(build){
 build.onLoad({filter:/\/ConfigRows\.tsx$/},args=>({contents:readFileSync(args.path,"utf8").replace('"@/api"','"fixture:config-api"').replace('"@/settings"','"fixture:config-settings"').replace('"@/views/more/MorePage"','"fixture:config-page"'),loader:"tsx",resolveDir:path.dirname(args.path)}));
 build.onResolve({filter:/^fixture:config-/},args=>({path:args.path,namespace:"config-backend"}));
 build.onLoad({filter:/.*/,namespace:"config-backend"},args=>({contents:args.path==="fixture:config-api"?'export async function setConfig(name,value){window.configFixture.rows=window.configFixture.rows.map(row=>row.name===name?{...row,value}:row)}':args.path==="fixture:config-settings"?'export const useSettings=()=>window.configFixture.rows;export const useSettingsReread=()=>()=>{};':'export const MoreSection=({children})=>children;'}));
}}]});
writeFileSync(path.join(artifacts,"composites.js"),built.outputFiles[0].text);
const engine=process.env.KHOR_BROWSER ?? "chromium";
const browser=await (engine==="webkit"?webkit:chromium).launch({executablePath:engine==="webkit"?(process.env.WEBKIT ?? "/Volumes/disk0/Khor/caches/playwright/webkit-2388/pw_run.sh"):(process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),headless:true});
const errors=[];
try {
 for(const mobile of [false,true]){
  const page=await browser.newPage({viewport:mobile?{width:390,height:844}:{width:900,height:1200},hasTouch:mobile,isMobile:mobile});
  page.on("pageerror",error=>{errors.push(error.message);console.error(error.message)});
  await page.route("http://glisse-controls.test/",route=>route.fulfill({contentType:"text/html",body:'<html data-theme="dark"><style>.z-50{z-index:50}.size-icon-rail{width:20px;height:20px}.sr-only{position:absolute;width:1px;height:1px;padding:0;margin:-1px;overflow:hidden;clip:rect(0,0,0,0);white-space:nowrap;border:0}</style><body style="margin:0;background:#101010;color:white"><div id="root"></div></body></html>'}));
  await page.goto("http://glisse-controls.test/");
  await page.addScriptTag({content:built.outputFiles[0].text});await page.waitForFunction(()=>window.fixture);
  await page.getByRole("checkbox",{name:"Check",exact:true}).check();assert.equal(await page.evaluate(()=>fixture.read().check),true);
  assert(await page.getByRole("checkbox",{name:"Mixed"}).evaluate(el=>el.indeterminate));
  await page.getByRole("radio",{name:"Radio B"}).check();assert.equal(await page.evaluate(()=>fixture.read().radio),"b");
  await page.getByRole("group",{name:"Number",exact:true}).getByRole("button",{name:"Increase"}).click();assert.equal(await page.evaluate(()=>fixture.read().number),2,"pointer stepping fires once");
  assert.equal(await page.getByRole("group",{name:"Number",exact:true}).getByRole("button",{name:"Increase"}).getAttribute("aria-disabled"),"true");
  await page.getByRole("combobox",{name:"Select",exact:true}).selectOption("b");assert.equal(await page.evaluate(()=>fixture.read().select),"b");
  assert.equal(await page.getByRole("progressbar",{name:"Known progress",exact:true}).getAttribute("aria-valuenow"),"45");
  assert.equal(await page.getByRole("progressbar",{name:"Unknown progress",exact:true}).getAttribute("data-indeterminate"),"");
  assert(await page.locator(".lg-spinner").count()>0);
  for(const [name,event] of [["Circle","circle"],["Item","item"],["Toolbar act","toolbar"]]){await page.getByRole("button",{name,exact:true}).click();assert.equal(await page.evaluate(key=>fixture.events[key],event),1);}
  assert.equal(await page.getByRole("button",{name:"Text action",exact:true}).getAttribute("data-icon"),null);
  const config=page.locator('[data-config-row="limit"]');
  assert.equal(await config.getAttribute("data-value"),"off");
  await config.getByRole("button",{name:"Increase"}).click();await page.waitForFunction(()=>configFixture.rows[0].value==="1");assert.equal(await config.getAttribute("data-value"),"1");
  await config.getByRole("button",{name:"Decrease"}).click();await page.waitForFunction(()=>configFixture.rows[0].value==="off");assert.equal(await config.getByRole("button",{name:"Decrease"}).getAttribute("aria-disabled"),"true");
  const theme=page.locator('[data-setting-select="theme"]');assert.equal(await theme.evaluate(el=>el.tagName),"BUTTON","actual ConfigSections text choice uses SDK Menu");assert.equal(await theme.getAttribute("data-control-size"),mobile?"lg":"md");
  await pickPopup(theme,"light");await page.waitForFunction(()=>configFixture.rows.find(row=>row.name==="theme").value==="light");
  const unknown=page.getByRole("button",{name:"Unknown: retired",exact:true});assert.equal(await unknown.getAttribute("value"),"retired");assert.equal(await unknown.innerText(),"retired","unknown persisted choice remains visible");
  const scope=page.locator("[data-content-scope-segmented]");assert(await scope.evaluate(el=>el.classList.contains("lg-segmented")));
  await scope.getByRole("radio").nth(0).focus();await scope.getByRole("radio").nth(0).press("ArrowRight");assert.equal(await page.evaluate(()=>fixture.read().scope),"browser");assert.equal(await scope.getByRole("radio").nth(1).getAttribute("aria-checked"),"true");
  const entity=page.getByRole("combobox",{name:"Entity",exact:true});await entity.fill("second");await entity.press("Enter");
  await page.waitForFunction(()=>fixture.read().plain==="b");assert.equal(await entity.inputValue(),"Beta");assert.equal(await page.evaluate(()=>fixture.events.pick),1);
  await entity.press("Control+Enter");assert.equal(await page.evaluate(()=>fixture.events.submit),1);
  await entity.fill("");assert.equal(await entity.inputValue(),"","empty query uses the public text callback");await entity.press("Escape");assert.equal(await entity.inputValue(),"Beta");
  const literal=page.getByRole("combobox",{name:"Literal",exact:true});await literal.fill("literal text");await literal.press("Tab");assert.equal(await page.evaluate(()=>fixture.read().literal),"literal text","literal fields never reset to selected labels");
  await literal.click();await page.getByRole("option",{name:"Action",exact:true}).click();assert.equal(await page.evaluate(()=>fixture.events.action),1);
  await page.getByRole("combobox",{name:"Multiple",exact:true}).click();await page.getByRole("listbox",{name:"Multiple",exact:true}).getByRole("option",{name:"Beta",exact:true}).click();assert.deepEqual(await page.evaluate(()=>fixture.read().checked),["b"]);assert.equal(await page.getByRole("combobox",{name:"Multiple",exact:true}).getAttribute("aria-expanded"),"true");
  const multiline=page.getByRole("combobox",{name:"Multiline",exact:true});await multiline.fill("line one\nline two\nline three");assert(await multiline.evaluate(el=>el.clientHeight>=el.scrollHeight-2));
  await multiline.press("Escape");await page.evaluate(()=>fixture.open());await page.getByRole("combobox",{name:"Dialog choice",exact:true}).click();
  assert(await page.locator("dialog [role=listbox]").count()>0,"rich choices portal into owning native dialog");await page.getByRole("option",{name:"Dialog row",exact:true}).click();
  await page.screenshot({path:path.join(artifacts,engine+(mobile?"-composites-mobile.png":"-composites-desktop.png"))});await page.close();
 }
 assert.deepEqual(errors,[]);
 console.log("Glisse composites: checkbox/radio/stepper/select/progress/spinner, glass controls/toolbar, plain entity and rich literal/multi/action/multiline choices, native dialog portal passed on desktop and touch.");
} finally {await browser.close()}
