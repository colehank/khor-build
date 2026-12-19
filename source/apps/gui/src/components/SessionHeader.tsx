import {useLayoutEffect} from 'react';
import {TabAvatar} from '@/browse/TabStrip';
import {PillFace} from '@/components/ContentDeck';
import {DeckBand} from '@/components/DeckBand';
import {ConversationGlassCircle} from '@/components/ConversationGlass';
import {band} from '@/lib/scroll-edge';
import {IconBack,IconCompose} from '@/components/icons';
import type {SessionHeaderProps} from '@/components/SessionBar';
import {gui} from '@/gen/catalog';
import {HeaderTitle} from '@/components/HeaderIdentity';
import '@/styles/session-layout.css';
import '@/styles/conversation-glass.css';

export function SessionHeader({barRef,onBack,children,hidden,faces,active,onFocus,onOpenContent,onOverview,onNew}:SessionHeaderProps){
  useLayoutEffect(() => {
    if (!hidden) return band(barRef.current);
  }, [barRef, hidden]);
  return <header ref={barRef} className="deck-row" data-glisse-refraction={hidden?"off":undefined} data-band={!hidden || undefined} data-band-reach data-session-bar data-session-deck data-session-header style={hidden?{visibility:'hidden'}:undefined}>
    <ConversationGlassCircle data-lab-model-back aria-label={gui.back} onClick={onBack}><IconBack/></ConversationGlassCircle>
    <div data-deck-pill data-session-identity-seat className="flex h-glass-btn min-w-0 flex-1 items-center">
    {!hidden && <DeckBand placement="header" faces={faces} active={active} onFocus={onFocus}
      onTitle={onOpenContent} onOverview={onOverview} onNew={onNew}
      renderFace={face=><>
        <PillFace data-session-avatar aria-hidden="true"><TabAvatar f={face} bare="size-tab-face" seat="tab"/></PillFace>
        <HeaderTitle data-session-header-title>{face.label}</HeaderTitle>
      </>}/>}
    </div>
    {children}
    <div data-session-header-actions className="flex-none">
      <ConversationGlassCircle data-session-new aria-label={gui.new_session} onClick={onNew} disabled={!onNew}><IconCompose/></ConversationGlassCircle>
    </div>
  </header>;
}
