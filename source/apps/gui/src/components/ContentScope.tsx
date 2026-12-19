/** Both browsing sources share one leading seat, including their menu. */
import {IconBrowser,IconFiles,IconChevronUp,IconChevronDown} from '@/components/icons';
import {ActionMenu} from '@/components/ui/action-menu';
import {Button} from '@/components/ui/button';
import {gui} from '@/gen/catalog';
import {SegmentedControl} from '@/components/ui/segmented-control';
import type {ContentSource} from '@/hooks/use-content-navigation';

export function ContentScope({value,onChange,inPill=false,segmented=false}:{value:ContentSource;onChange:(source:ContentSource)=>void;inPill?:boolean;segmented?:boolean}) {
  const sources=['workspace','browser'] as const;
  if(segmented)return <SegmentedControl label={gui.content_scope} value={value} onChange={onChange} appearance="glass"
    mark={{'data-content-scope':true,'data-content-scope-nav':true,'data-content-scope-segmented':true}}
    options={sources.map(source=>({key:source,title:source==='workspace'?gui.workspaces_tab:gui.browser_tab,
      mark:{'data-content-source':source},
      icon:source==='workspace'?<IconFiles/>:<IconBrowser/>,label:source==='workspace'?gui.workspaces_tab:gui.browser_tab}))}/>;
  const glyph=value==='workspace'?<IconFiles/>:<IconBrowser/>;
  return <ActionMenu label={gui.content_scope} align="start"
    trigger={<Button data-band-control data-content-scope data-in-pill={inPill||undefined} aria-label={gui.content_scope}
      variant={inPill?'ghost':'glass'} size="auto" className={inPill?'content-source-inline':'content-source-desktop'}>
      <span className="content-source-glyph">{glyph}</span>
      {inPill?<IconChevronUp className="content-source-chevron"/>:<IconChevronDown className="content-source-chevron"/>}
    </Button>}
    items={sources.map(source=>({icon:source==='workspace'?<IconFiles/>:<IconBrowser/>,label:<span data-content-source={source} aria-current={source===value?'page':undefined}>{source==='workspace'?gui.workspaces_tab:gui.browser_tab}</span>,onSelect:()=>onChange(source)}))}/>;
}
