/** A session's webpage keeps the browser's address, exit choice and
 * native history. Its one deck carries the owning session identity. */
import {useRef,useState,type ReactNode} from 'react';
import {focusPageAddress} from '@/lib/page-address-focus';
import {forgetRecentByDevice,pageStep,said,type DeviceRow} from '@/api';
import {useLoading} from '@/browse/use-loading';
import {pageFail} from '@/browse/page-fail';
import {PillProgress} from '@/components/SessionBar';
import {ContentDeck,ContentPill} from '@/components/ContentDeck';
import {ContentToolbar} from '@/components/ContentToolbar';
import {NewTabPage} from '@/browse/NewTabPage';
import {usePlaces} from '@/browse/use-places';
import {PAGES} from '@/views/PagesKind';
import {PageField} from '@/browse/PageField';
import {GlassCircle} from '@/components/Glass';
import {IconBack,IconClose} from '@/components/icons';
import {PageHistory,PageReload,usePageSteps} from '@/browse/PageControls';
import {gui} from '@/gen/catalog';
import type {ContentTab} from '@/hooks/use-session-content';
import {ContentDocumentBand,type DeckOwner} from '@/views/MobileSessionContent';

export function MobileContentPage({tab,handle,device,devices,face,content,navigation,onPoint,children,desktop=false}: DeckOwner & {
  desktop?:boolean;
  tab:ContentTab;handle:string;device:DeviceRow;devices:DeviceRow[];
  onPoint:(device:DeviceRow,path:string)=>void;children:(onBusy:(busy:boolean)=>void,suspended?:boolean)=>ReactNode;
}) {
  const places=usePlaces(PAGES);
  const surface=useRef<HTMLDivElement>(null);
  const [error,setError]=useState('');
  const field=navigation.editor(handle),editing=!!field.editing,draft=editing?field.address??tab.url:tab.url;
  // A draft belongs to this edit. Leaving returns to the retained page;
  // the next edit starts from that page's current address.
  const setEditing=(editing:boolean)=>navigation.edit(handle,{editing,address:editing?field.address??tab.url:undefined,...(!editing?{exitPrompt:undefined}:{})});
  const go=(device:DeviceRow,url:string)=>{navigation.edit(handle,{editing:false,address:url});onPoint(device,url);};
  const setDraft=(address:string)=>navigation.edit(handle,{editing:true,address});
  const load=useLoading([handle],handle),busy=load.busy(handle),share=load.share(handle),steps=usePageSteps(handle);
  const observed=load.state(handle),failed=observed?.phase==='failed'?pageFail(observed.error):null;
  const onBusy=(busy:boolean)=>load.errand(handle,busy);
  const progress=(busy||share!==undefined)?<PillProgress share={share??null}/>:null;
  const [listSeat,setListSeat]=useState<HTMLDivElement|null>(null);
  const browse=(source:'workspace'|'browser')=>{navigation.update(tab.session,{source});navigation.browse(tab.session);};
  const revisit=(id:string,url:string)=>{const d=devices.find(d=>d.id===id);if(d)go(d,url);else navigation.edit(handle,{editing:true,address:url,exitPrompt:(field.exitPrompt??0)+1});};
  const forget=async(id:string,path:string)=>{try{await forgetRecentByDevice('page',id,path);places.reload();}catch(e){setError(said(e));}};
  return <div ref={surface} className="mobile-content-page">
    <div className="session-content-web" hidden={editing}>{children(onBusy,editing)}</div>
    {editing&&<div data-content-page-landing className="mobile-content-places"><NewTabPage kind={PAGES} places={places} devices={devices} narrow={!desktop} onOpen={revisit} onForget={p=>void forget(p.device,p.place)}/></div>}
    {(error||failed)&&<p role="alert" className="session-content-error" title={failed?.detail}>{error||failed?.reason}{failed&&<button type="button" className="text-brand-strong" onClick={()=>void pageStep(handle,failed.pass?'pass':'retry').catch(()=>{})}>{failed.pass?gui.page_pass:gui.region_retry}</button>}</p>}
    <div ref={setListSeat} className="mobile-content-page-list"/>
    {desktop?<ContentToolbar kind="page" source="browser" onSource={browse} onBack={()=>navigation.returnToPicker(tab.session)} progress={progress}>
      <PageHistory tab={handle} steps={steps}/>
      <PageField inPill suggestAddresses={false} steps={false} tab={handle} machine={device} devices={devices} at={draft} onDraft={setDraft} first={device.id} autoFocus={editing} onEditingChange={setEditing} onLeave={()=>setEditing(false)} onMachine={d=>onPoint(d,draft)} onGo={(url,d)=>go(d,url)}/>
      <PageReload tab={handle} busy={busy}/>
    </ContentToolbar>:<ContentDeck>
      <GlassCircle data-content-back aria-label={gui.back} onClick={()=>navigation.returnToPicker(tab.session)}><IconBack/></GlassCircle>
      <ContentPill className="relative">
        {!editing&&<PageHistory tab={handle} steps={steps}/>}
        {editing?<div className="mobile-content-page-editor"><PageField suggestAddresses={false} tab={handle} machine={device} devices={devices} at={draft} onDraft={setDraft} first={device.id} steps={false} autoFocus inPill listSeat={listSeat} onLeave={()=>setEditing(false)} onMachine={d=>onPoint(d,draft)} onGo={(url,d)=>go(d,url)}/></div>:<>
          <div className="mobile-page-identity"><ContentDocumentBand session={tab.session} face={face} content={content} navigation={navigation} title={tab.title||tab.url.replace(/^https?:\/\//,'').replace(/\/$/,'')} onTitle={()=>focusPageAddress(()=>setEditing(true),surface.current)}/></div>
        </>}
        {!editing&&<PageReload tab={handle} busy={busy}/>}
        {progress}
      </ContentPill>
      {editing&&<GlassCircle data-content-edit-end data-sheet-hold aria-label={gui.edit_done} onMouseDown={e=>e.preventDefault()} onClick={()=>{(document.activeElement as HTMLElement|null)?.blur();setEditing(false);}}><IconClose/></GlassCircle>}
    </ContentDeck>}
  </div>;
}
