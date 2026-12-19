// Trusted server opt-in only: never accept a backend address from a Lab URL.
export const localReadCommands=['devices','load','quota_board','usage','quota','about','road_share','subscription_candidates','preview_account'];
export const localReadBlocked=['pin_device','forget_device','rename_device','set_watch','set_receive_dir','set_paused','set_machine_paused','set_avatar','set_label','set_seat','pin_account','rename_account','register_account','update_account','remove_account','import_subscription'];
export const localReadOnlyMessage='这是本机真实数据的只读预览，请在正式 App 中修改';

export function isLocalRead(command,body={}){
 return localReadCommands.includes(command)||(command==='khor_agent'&&body.action==='read');
}
