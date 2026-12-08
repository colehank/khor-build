import {ActionMenu} from '@/components/ui/action-menu';
import {Button} from '@/components/ui/button';
import {IconChevronDown} from '@/components/icons';

/** Delivery is explicit; v1 does not promise a current-tool boundary. */
export function FollowUpDelivery({value,immediate,onChange}:{value:'steer'|'queue';immediate:boolean;onChange:(value:'steer'|'queue')=>void}){
  return <ActionMenu label="发送方式" side="top" align="end"
    trigger={<Button size="auto" variant="ghost" data-chat-delivery data-composer-action className="composer-icon-action flex-none" aria-label={value==='steer'?'发送方式：立即发送':'发送方式：本轮结束后发送'} icon={<IconChevronDown/>}/>}
    items={[
      {label:'立即发送',description:immediate?'追加到当前运行':'此输入将在本轮结束后发送',disabled:!immediate,checked:value==='steer',role:'menuitemradio',onSelect:()=>onChange('steer')},
      {label:'本轮结束后发送',checked:value==='queue',role:'menuitemradio',onSelect:()=>onChange('queue')},
    ]}/>;
}
