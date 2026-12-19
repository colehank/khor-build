/** A session directory's location editor. Completion and candidate scrolling
 * belong to shared fields; committing a directory asks its machine. */
import {useEffect,useRef,useState} from 'react';
import {fetchLs,said,type DeviceRow} from '@/api';
import {MachineAvatar} from '@/components/Avatar';
import {PathField} from '@/components/PathField';
import {Combobox} from '@/components/ui/combobox';
import {useFieldDismiss} from '@/hooks/use-field-dismiss';
import {directoryPrefix,homeRelative} from '@/lib/path-input';
import {imeKey} from '@/lib/ime';
import {gui} from '@/gen/catalog';

type Props={
 device:DeviceRow;devices:DeviceRow[];path:string;base?:string;mobile:boolean;
 onDirectory:(device:DeviceRow,path:string)=>void;
 onFile:(device:DeviceRow,path:string)=>void;onLeave:()=>void;
};
export function ContentPathField({device,devices,path,base=path,mobile,onDirectory,onFile,onLeave}:Props) {
 const [draft,setDraft]=useState(path||'~/');
 const [choosing,setChoosing]=useState(false),[machineQuery,setMachineQuery]=useState('');
 const [error,setError]=useState(''),[busy,setBusy]=useState(false);
 const seat=useRef<HTMLDivElement>(null),machineInput=useRef<HTMLInputElement>(null),pathInput=useRef<HTMLInputElement>(null);
 const turn=useRef(0);
 useFieldDismiss(true,()=>[seat.current],onLeave);
 useEffect(()=>()=>{turn.current++;},[]);
 const choose=(query='')=>{setChoosing(true);setMachineQuery(query);};
 const pick=async(d:DeviceRow)=>{
   if(d.id===device.id){setChoosing(false);return;}
   const ticket=++turn.current;setBusy(true);setError('');
   try{const ls=await fetchLs(d.name,'');if(ticket===turn.current)onDirectory(d,ls.path);}
   catch(e){if(ticket===turn.current)setError(said(e));}
   finally{if(ticket===turn.current)setBusy(false);}
 };
 const go=async()=>{
   let value=draft.trim();if(!value)return;
   const ticket=++turn.current;setBusy(true);setError('');
   try{
     if(/^~([\\/]|$)/.test(value)){
       const home=await fetchLs(device.name,'');value=homeRelative(home.path,value.slice(2));
     }else if(!/^(\/|[a-z]:[\\/]|\\\\)/i.test(value)){
       const parent=base||(await fetchLs(device.name,'')).path;value=directoryPrefix(parent)+value;
     }
     if(ticket!==turn.current)return;
     try{const ls=await fetchLs(device.name,value);if(ticket===turn.current)onDirectory(device,ls.path);}
     catch{if(ticket===turn.current)onFile(device,value);}
   }catch(e){if(ticket===turn.current)setError(said(e));}
   finally{if(ticket===turn.current)setBusy(false);}
 };
 return <div ref={seat} className="content-path-editor" data-content-path-editor aria-busy={busy}>
   <button type="button" data-content-path-machine data-band-control data-glass-hit aria-label={`${gui.page_machine}：${device.shown}`} aria-expanded={choosing} className="content-location-face" onPointerDown={e=>e.preventDefault()} onClick={()=>{if(choosing)setChoosing(false);else choose();}}>
     <MachineAvatar face={device.face} className="size-tab-face"/>
   </button>
   {choosing?<Combobox ref={machineInput} autoFocus hideToggle embedded data-path-in-pill
     aria-label={gui.page_choose_machine} placeholder={gui.page_choose_machine} inputValue={machineQuery} value={device.id}
     items={devices.map(row=>({value:row.id,label:row.shown}))}
     filter={(item,text)=>{const row=devices.find(row=>row.id===item.value);return `${row?.shown} ${row?.name}`.toLocaleLowerCase().includes(text.replace(/^@/,'').toLocaleLowerCase());}}
     renderItem={item=><span className="flex min-w-0 items-center gap-in"><MachineAvatar face={devices.find(row=>row.id===item.value)?.face??null} className="size-kind-mark"/><span className="truncate">{item.label}</span></span>}
     onInputValueChange={setMachineQuery} onItemSelect={id=>{const row=devices.find(row=>row.id===id);if(row)void pick(row);}}
     side={mobile?'top':undefined} empty={gui.no_matches}
     onKeyDown={event=>{if(imeKey(event))return;if(event.key==='Escape'){event.preventDefault();event.stopPropagation();setChoosing(false);}}}
   />:<PathField ref={pathInput} machine={device.name} value={draft} onValueChange={value=>{if(value.startsWith('@'))choose(value);else setDraft(value);}} inPill files keepHome={false} autoFocus placement={mobile?'above':'below'} menuLayout="overlay" aria-label={gui.dir_path_hint} onFocus={e=>e.currentTarget.select()} onKeyDown={e=>{if(e.key==='Backspace'&&e.currentTarget.selectionStart===0&&e.currentTarget.selectionEnd===0){e.preventDefault();choose();}if(e.key==='Escape'&&e.currentTarget.getAttribute('aria-expanded')!=='true'){e.preventDefault();e.stopPropagation();onLeave();}}} onSubmit={()=>void go()}/>}
   {error&&<p role="alert" className="content-location-error">{error}</p>}
 </div>;
}
