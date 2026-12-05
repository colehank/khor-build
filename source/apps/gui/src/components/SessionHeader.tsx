import {useLayoutEffect} from 'react';
import {TabAvatar} from '@/browse/TabStrip';
import {PillFace} from '@/components/ContentDeck';
import {DeckBand} from '@/components/DeckBand';
import {GlassCircle} from '@/components/Glass';
import {band} from '@/lib/scroll-edge';
import {IconBack} from '@/components/icons';
import type {SessionHeaderProps} from '@/components/SessionBar';
import {gui} from '@/gen/catalog';
import '@/styles/session-layout.css';

export function SessionHeader({barRef,onBack,children,hidden,faces,active,onFocus,onOpenContent,onOverview,onNew}:SessionHeaderProps){
  useLayoutEffect(() => {
    if (!hidden) return band(barRef.current);
  }, [barRef, hidden]);
  return <header ref={barRef} data-band={!hidden || undefined} data-band-reach data-session-bar data-session-deck data-session-header style={hidden?{visibility:'hidden'}:undefined}>
    <GlassCircle data-lab-model-back aria-label={gui.back} onClick={onBack}><IconBack/></GlassCircle>
    {!hidden && <DeckBand placement="header" faces={faces} active={active} onFocus={onFocus}
      onTitle={onOpenContent} onOverview={onOverview} onNew={onNew}
      renderFace={face=><>
        <PillFace data-session-avatar aria-hidden="true"><TabAvatar f={face} bare="size-tab-face" seat="tab"/></PillFace>
        <span data-session-header-title className="min-w-0 truncate">{face.label}</span>
      </>}/>}
    {children}
  </header>;
}
