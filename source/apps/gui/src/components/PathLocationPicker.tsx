import {useEffect,useRef,useState} from 'react';
import {fetchDevices,nativeFolders,said,termPickFolders,type DeviceRow} from '@/api';
import {Dialog,DialogTitle,TaskOverlay} from '@/components/ui/dialog';
import {Button} from '@/components/ui/button';
import {GlassCircle} from '@/components/Glass';
import {HeaderIdentity,HeaderTypeAvatar} from '@/components/HeaderIdentity';
import {IconClose} from '@/components/icons';
import {DirectoryBody} from '@/views/TermFiles';
import {useWindowNarrow} from '@/hooks/use-narrow';
import {gui} from '@/gen/catalog';
import '@/views/composer-attachment-picker.css';

/** Chooses a location on the specified execution machine; never imports files
 * or transfers browser-selected bytes to manufacture a directory path. */
export default function PathLocationPicker({machine,path,onPick,onCancel}:{machine:string;path:string;onPick:(path:string)=>void;onCancel:()=>void}){
 const narrow=useWindowNarrow(),callbacks=useRef({onPick,onCancel});callbacks.current={onPick,onCancel};
 const [target,setTarget]=useState<DeviceRow|null>(null),[ready,setReady]=useState<string|null>(null),[error,setError]=useState<string|null>(null),[native,setNative]=useState(false);
 useEffect(()=>{
  let live=true;
  void (async()=>{
   try{
    const devices=await fetchDevices();if(!live)return;
    const target=devices.find(device=>device.name===machine||device.id===machine||!machine&&device.me);
    if(!target)throw new Error(gui.new_session_machine_missing);
    // Native means the viewing App can return real paths on this same host.
    // A web face (even on localhost) uses the shared in-app directory browser.
    if(target.me&&target.hosts&&nativeFolders()){
     setNative(true);
     try{
      const paths=await termPickFolders();if(!live)return;
      if(paths[0])callbacks.current.onPick(paths[0]);else callbacks.current.onCancel();
      return;
     }catch(error){if(!live)return;setError(said(error));}finally{if(live)setNative(false);}
    }
    if(live)setTarget(target);
   }catch(error){if(live)setError(said(error));}
  })();
  return()=>{live=false;};
 },[machine]);
 // Wait for the native dialog without stacking a second task behind it.
 if(native||!target&&!error)return null;
 return <Dialog open onOpenChange={open=>{if(!open)callbacks.current.onCancel();}}>
  <TaskOverlay purpose="selection" layout="content" initialHeight="large" maxHeight="large" data-path-location-picker data-picker-browsing className="gap-0 overflow-hidden">
   <DialogTitle className="sr-only">{gui.dir_picker}</DialogTitle>
   <header data-path-picker-header className="flex min-h-touch shrink-0 items-center gap-in px-row py-in">
    <GlassCircle data-path-picker-cancel aria-label={gui.delete_keep} onClick={()=>callbacks.current.onCancel()}><IconClose/></GlassCircle>
    <HeaderIdentity avatar={<HeaderTypeAvatar kind="workspaces" face={target?.face??null}/>} title={gui.dir_picker}>
      <span className="truncate text-callout text-muted-foreground">{target?.shown}</span>
    </HeaderIdentity>
    <Button variant="primary" size="auto" data-path-picker-confirm aria-label={gui.dir_picker_take} disabled={!ready} onClick={()=>{if(ready)callbacks.current.onPick(ready);}}>{gui.files_select}</Button>
   </header>
   {target&&<DirectoryBody key={target.id} place={{machine:target,path}} onClose={()=>callbacks.current.onCancel()} onOpen={()=>{}} browsing directoriesOnly hideBack showIdentity={false} addressTop={!narrow} onDirectory={setReady}/>}
   {error&&<p role="alert" className="px-row py-in text-callout text-destructive">{error}</p>}
  </TaskOverlay>
 </Dialog>;
}
