/** Read-only history keeps one reachable way back and one compact identity. */
import {Toolbar,ToolbarTitle} from 'glisse';
import {NavigationGlass} from '@/components/NavigationGlass';
import {GlassCircle} from '@/components/Glass';
import {IconBack} from '@/components/icons';
import {gui} from '@/gen/catalog';
import './deck-layout.css';
export function HistoryDeck({title,subtitle,onBack,commit=false}: {title:string;subtitle:string;onBack:()=>void;commit?:boolean}) {
  return <Toolbar data-khor-glisse="history-toolbar" data-history-deck data-deck-safe className="deck-row" aria-label={gui.commit_history} style={{display:'grid',gridTemplateColumns:'auto minmax(0,1fr)'}} items={[
    <GlassCircle key="back" aria-label={gui.back} data-commit-back={commit?'':undefined} data-history-back={!commit?'':undefined} onClick={onBack}><IconBack/></GlassCircle>,
    <NavigationGlass key="identity" data-history-pill className="deck-pill-row px-row"><ToolbarTitle title={title} subtitle={subtitle}/></NavigationGlass>,
  ]}/>;
}
