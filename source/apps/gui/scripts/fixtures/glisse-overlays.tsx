import {useState} from 'react';
import {ActionMenu} from '@/components/ui/action-menu';
import {createRoot} from 'react-dom/client';
import 'glisse/styles.css';
import '@/styles/tokens.css';
import '@/styles/app.css';
import '@/styles/glisse-theme.css';
import '@/styles/session-content.css';
import {Dialog,DialogContent,DialogTitle,DialogFooter,DialogTrigger,DialogClose,TaskOverlay,TaskActions} from '@/components/ui/dialog';
import {AppMenu} from '@/components/ui/dropdown-menu';
import {Popover,PopoverContent,PopoverTrigger} from '@/components/ui/popover';
import {Button} from '@/components/ui/button';
import {useShortcuts} from '@/lib/shortcuts';
import {PopupButton,MultiPopupButton} from '@/components/ui/popup-button';
import {ContentScope} from '@/components/ContentScope';
import {SeatBar,SeatPick} from '@/components/SeatTitle';
import type {SideSeat} from '@/hooks/use-session-side';
import type {ContentSource} from '@/hooks/use-content-navigation';
import {MobileContentSheet} from '@/views/MobileSessionContent';
import {SessionPlaceSheet} from '@/views/SessionPlaceSheet';
import {ContentDeck,ContentPill} from '@/components/ContentDeck';
import {Omnibox} from '@/components/Omnibox';
import {TooltipProvider,Tooltip,TooltipTrigger,TooltipContent} from '@/components/ui/tooltip';
import {AppContextMenu} from '@/components/ui/context-menu';

function RootMenuProbe(){
 return <div data-menu-peers className="flex items-center gap-in">
  <AppContextMenu aria-label="Row actions" contentProps={{'data-peer-context-list':true}} items={[{label:'Row action'}]}><button data-peer-context>Row</button></AppContextMenu>
  <AppContextMenu aria-label="SDK context actions" items={[{label:'Context action'}]}><button data-peer-sdk-context>Context</button></AppContextMenu>
  <div className="flex-1"/>
  <AppMenu data-peer-sdk aria-label="Peer actions" items={[{label:'Peer action'}]}/>
 </div>;
}

// Real persistent content owners, without terminal/native-page transports.
function PersistentContentProbe(){
 const [mobile,setMobile]=useState(false),[place,setPlace]=useState(false),[seat,onSeat]=useState<SideSeat>('recent'),[source,setSource]=useState<ContentSource>('workspace');
 return <section data-persistent-probe>
  <button data-open-mobile-content onClick={()=>setMobile(true)}>Open content deck</button><button data-open-place onClick={()=>setPlace(true)}>Open session side</button>
  <div data-session-screen data-persistent-host style={{position:'relative',height:600,width:390,maxWidth:'100%'}}>
   <div data-retained-editor style={{height:140,overflow:'auto'}}><input aria-label="Retained underlying draft" defaultValue="kept"/><p style={{height:400}}>Underlying content</p></div>
   {mobile&&<MobileContentSheet onClose={()=>setMobile(false)}><input data-mobile-draft aria-label="Content deck draft" defaultValue="kept"/><ContentDeck style={{marginTop:'auto'}}><ContentPill><ContentScope value={source} onChange={setSource} inPill/></ContentPill><output data-mobile-content-source>{source}</output></ContentDeck></MobileContentSheet>}
  </div>
  {place&&<SessionPlaceSheet open onOpenChange={setPlace} seat={seat} onSeat={onSeat} who={{face:null,title:'Session',word:null,kind:'shell',category:null}}><input data-side-find aria-label="Session side draft" defaultValue="kept"/></SessionPlaceSheet>}
 </section>;
}

// Mirrors a kept domain owner's visibility gate. This does not mount the
// terminal transport or simulate its OSC52 parser.
function KeptQuestionProbe(){
 const [active,setActive]=useState(false),[pending,setPending]=useState(false),[accepted,setAccepted]=useState(0),[front,setFront]=useState(0);
 return <>
  <button data-kept-request onClick={()=>setPending(true)}>Background request</button>
  <button data-kept-toggle onClick={()=>setActive(value=>!value)}>Toggle owner</button>
  <button data-kept-front onClick={()=>setFront(value=>value+1)}>Foreground action</button>
  <output data-kept-state>{JSON.stringify({active,pending,accepted,front})}</output>
  <div aria-hidden={!active||undefined} style={active?{display:'contents'}:{visibility:'hidden',pointerEvents:'none',position:'absolute',inset:0,display:'flex'}}>
   <Dialog open={active&&pending} onOpenChange={open=>{if(!open)setPending(false);}}>
    <DialogContent data-kept-question><DialogTitle>Background owner question</DialogTitle><DialogFooter>
     <Button data-kept-accept onClick={()=>{setAccepted(value=>value+1);setPending(false);}}>Accept background request</Button>
    </DialogFooter></DialogContent>
   </Dialog>
  </div>
 </>;
}

function Fixture(){
 const [task,setTask]=useState(false),[selection,setSelection]=useState(false),[saved,setSaved]=useState(''),[dirty,setDirty]=useState(false),[value,setValue]=useState('first'),[checked,setChecked]=useState(false),[multi,setMulti]=useState<string[]>([]),[popupAction,setPopupAction]=useState(0);
 const [searchOpen,setSearchOpen]=useState(false);
 const [taskQuery,setTaskQuery]=useState('');
 const [taskPicked,setTaskPicked]=useState('');
 const [nested,setNested]=useState('');
 const [seat,onSeat]=useState<SideSeat>('recent'),[source,setSource]=useState<ContentSource>('workspace');
 useShortcuts({locked:false,go:()=>{},settings:()=>{},me:()=>{},doctor:()=>{},closePage:null,lock:null,find:()=>setSearchOpen(true),import:()=>{},toggleList:null,listFolded:false,order:[]});
 return <main style={{padding:30}}>
  <KeptQuestionProbe/>
  <PersistentContentProbe/>
  <section data-remaining-menus><SeatPick.Provider value={{seat,onSeat:next=>{onSeat(next);document.querySelector<HTMLInputElement>('[data-retained-editor] input')?.focus({preventScroll:true});}}}><SeatBar/></SeatPick.Provider><ContentScope value={source} onChange={setSource} inPill/><output data-menu-destinations>{JSON.stringify({seat,source})}</output></section>
  {searchOpen&&<input data-shortcut-search autoFocus aria-label="Shell search" onKeyDown={event=>{if(event.key==='Escape'){event.preventDefault();setSearchOpen(false);}}}/>}
  <button data-open-task onClick={()=>{setDirty(false);setTask(true);}}>Edit</button>
  <button data-open-selection onClick={()=>setSelection(true)}>Choose</button>
  <output data-saved>{saved}</output>
  <AppMenu aria-label="Actions" data-plain-menu items={[{label:'Open editor',onSelect:()=>setTask(true)},'separator',{label:'Unavailable',disabled:true}]}/>
  <Dialog><DialogTrigger asChild><button data-confirm-trigger>Confirm</button></DialogTrigger><DialogContent data-confirm><DialogTitle>Continue?</DialogTitle><DialogFooter><DialogClose asChild><button data-confirm-close>Close</button></DialogClose></DialogFooter></DialogContent></Dialog>
  <Dialog open={task} onOpenChange={setTask}><TaskOverlay purpose="edit" data-editor><DialogTitle>Editor</DialogTitle>
   <TaskActions cancel={<Button data-cancel onClick={()=>setTask(false)}>Cancel</Button>} primary={<Button data-save type="submit" form="fixture-form">Save</Button>} dirty={dirty}/>
   <form id="fixture-form" onSubmit={event=>{event.preventDefault();setSaved('saved');setTask(false);}}><label>Name<input aria-label="Name" onChange={()=>setDirty(true)}/></label></form>
   <RootMenuProbe/>
   <Omnibox label="Task search" query={taskQuery} onQuery={setTaskQuery} axes={[{key:'task',label:'',candidates:[{key:'task:result',label:'Task result'}]}]} chosen={[]} onToggle={setTaskPicked}/><output data-task-search-pick>{taskPicked}</output>
   <Tooltip><TooltipTrigger asChild><button data-task-tooltip-trigger>Field help</button></TooltipTrigger><TooltipContent>Help inside modal</TooltipContent></Tooltip>
   <PopupButton label="Choice" value={value} choices={[{value:'first',label:'First',note:'Rich option'},{value:'second',label:'Second',note:'Another option'}]} onPick={setValue}/>
   <MultiPopupButton mark={{'data-multi-popup':true}} label="Multiple choices" value={multi} choices={[{value:'a',label:'Alpha',group:'Letters',note:'First letter'},{value:'b',label:'Beta',group:'Letters'},{value:'blocked',label:'Blocked',group:'Other',disabled:true}]} onPick={setMulti} actions={[{label:'Open detail action',run:()=>setPopupAction(value=>value+1)}]}/>
   <output data-popup-readout>{JSON.stringify({multi,popupAction})}</output>
   <ActionMenu label="Rich menu" trigger={<button data-rich-trigger>Rich menu</button>} items={[
    {label:'Keep selected',checked,role:'menuitemcheckbox',keepOpen:true,onSelect:()=>setChecked(value=>!value)},
    {label:'Nested choices',mark:{'data-nested-trigger':true},items:[{label:'Nested action',mark:{'data-nested-content':true},onSelect:()=>setNested('chosen')}]},
   ]}/>
   <output data-nested-value>{nested}</output>
   <Popover><PopoverTrigger asChild><button data-popover-trigger>Facts</button></PopoverTrigger><PopoverContent><span data-fact>Fact inside modal</span></PopoverContent></Popover>
  </TaskOverlay></Dialog>
  <Dialog open={selection} onOpenChange={setSelection}><TaskOverlay purpose="selection" data-selection><DialogTitle>Choices</DialogTitle><TaskActions close={<Button onClick={()=>setSelection(false)}>Close choices</Button>}/><input aria-label="Filter"/>{Array.from({length:50},(_,i)=><p key={i}>Candidate {i+1}</p>)}</TaskOverlay></Dialog>
 </main>;
}
createRoot(document.getElementById('root')!).render(<TooltipProvider delayDuration={0}><Fixture/></TooltipProvider>);
