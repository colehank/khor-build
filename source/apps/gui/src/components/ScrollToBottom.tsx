import type {ComponentProps} from 'react';
import {GlassCircle} from '@/components/Glass';
import {ConversationGlassCircle} from '@/components/ConversationGlass';
import {IconArrow} from '@/components/icons';
import {gui} from '@/gen/catalog';
import {cn} from '@/lib/utils';

type ReplyStatus = 'replying' | 'complete';

/** The same floating return control for agent chat, Khor chat and terminal history. */
export function ScrollToBottom({fresh=false,replyStatus,placement='viewport',material,className,...props}:Omit<ComponentProps<typeof GlassCircle>,'children'>&{
  fresh?:boolean;replyStatus?:ReplyStatus;placement?:'viewport'|'composer';material?:'conversation';
}){
  const label = replyStatus === 'replying' ? gui.chat_bottom_replying
    : replyStatus === 'complete' ? gui.chat_bottom_complete : fresh ? gui.new_below : gui.to_bottom;
  const Control=material==='conversation'?ConversationGlassCircle:GlassCircle;
  return <Control {...props} aria-label={props['aria-label'] ?? label} tipSide="top"
    data-scroll-return data-scroll-to-bottom data-fresh={fresh}
    className={cn('absolute z-10',placement==='composer'?'bottom-full right-0 mb-in':'bottom-in right-row',className)}>
    <IconArrow to="down"/>
    {replyStatus === 'replying' && <span aria-hidden="true" data-chat-bottom-ring
      className="pointer-events-none absolute -inset-xxs rounded-full border-(length:--badge-stroke) border-transparent border-t-state-busy motion-safe:animate-spin" />}
    {replyStatus === 'complete' && <span aria-hidden="true" data-chat-bottom-dot
      className="pointer-events-none absolute right-0 top-0 size-in rounded-full bg-badge" />}
  </Control>;
}
