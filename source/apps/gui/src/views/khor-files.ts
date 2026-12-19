/** Khor conversations share draft/preview state with ACP; their server
 * resolves the execution home instead of borrowing an ACP view lease. */
import {fileTransfer} from '@/api';
import {usePendingFiles} from '@/views/chat-files';

export function useKhorFiles(session:string,into:string|null,machine:string|null){
 const owner={id:session,kind:'khor' as const};
 return usePendingFiles({owner,beginTransfer:(token,into)=>fileTransfer(owner,token,'begin',{into})},into,'khor:'+session,machine);
}
