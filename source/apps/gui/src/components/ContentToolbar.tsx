/** One desktop content toolbar, retained across picker, file and webpage. */
import {useCallback,type ReactNode} from 'react';
import {NavigationGlass} from '@/components/NavigationGlass';
import {Toolbar} from 'glisse';
import {ContentScope} from '@/components/ContentScope';
import {GlassCircle,GlassItem} from '@/components/Glass';
import {IconBack,IconClose} from '@/components/icons';
import {gui} from '@/gen/catalog';
import './deck-layout.css';
import type {ContentSource} from '@/hooks/use-content-navigation';
import {band} from '@/lib/scroll-edge';

export function ContentToolbar({kind,source,onSource,children,actions,progress,onClose,onBack,pinned=false,bareLocation=false}:{
  kind:'picker'|'file'|'page'|'commit';source:ContentSource;onSource:(source:ContentSource)=>void;
  children:ReactNode;actions?:ReactNode;progress?:ReactNode;onClose?:()=>void;onBack?:()=>void;pinned?:boolean;bareLocation?:boolean;
}) {
  const bind=useCallback((head:HTMLDivElement|null)=>{
    const locateLanding=kind==='page'?()=>head?.parentElement?.querySelector<HTMLElement>(':scope > [data-content-page-landing]')??null:undefined;
    return band(head,locateLanding);
  },[kind]);
  const entries:ReactNode[]=[<div key="scope" data-content-toolbar-source>
    <div data-content-source-wide><ContentScope value={source} onChange={onSource} segmented/></div>
    <div data-content-source-compact><ContentScope value={source} onChange={onSource}/></div>
  </div>];
  entries.push(<NavigationGlass key="location" decoration bare={bareLocation} data-content-location-layer className="deck-pill-row content-location-pill relative">
    {onBack&&<GlassItem data-content-back aria-label={gui.back} tipSide="top" onClick={onBack}><IconBack/></GlassItem>}
    {children}{progress}
  </NavigationGlass>);
  if(actions)entries.push(<div key="actions" data-content-toolbar-actions>{actions}</div>);
  if(onClose)entries.push(<GlassCircle key="close" data-content-close disabled={pinned} aria-label={gui.close_tab} tipSide="top" onClick={onClose}><IconClose/></GlassCircle>);
  return <div ref={bind} data-band data-content-toolbar={kind} data-content-page-bar={kind==='page'||undefined}
    data-toolbar-actions={!!actions||undefined} data-toolbar-close={!!onClose||undefined} className="content-toolbar-frame">
    <Toolbar data-khor-glisse="content-toolbar" className="session-content-location-bar" items={entries}/>
  </div>;
}
