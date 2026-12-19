/** A session owns its unsent files, including work still in flight.
 * Views subscribe; leaving a view does not cancel or reassign its uploads. */
import type {Attachment} from '@/lib/term-attachments';
import type {ComposerReference,MentionRange} from '@/lib/composer-references';
export type FileTransfer={token:string;state:'uploading'|'transferring'|'completed'|'failed'|'awaiting';progress:number|null};
export type PendingFile={key:string;name:string;size:number|null;thumb:string|null;inline:[string,string]|null;path:string|null;error:string|null;encoding?:boolean;source?:Attachment;landedInto?:string|null;landedOn?:string|null;reference?:boolean;annotation?:string;mentions?:MentionRange[];transfer?:FileTransfer};
export const fileTransferring=(file:Pick<PendingFile,'transfer'>)=>file.transfer?.state==='uploading'||file.transfer?.state==='transferring';
export const fileReadyOn=(file:PendingFile,machine:string|null)=>file.path!==null&&!fileTransferring(file)&&!file.error&&(file.reference?file.source?.from===machine:file.landedOn!==undefined?file.landedOn===machine:!file.source||file.source.from===machine);
export class ComposerFiles {
  private items:PendingFile[]=[];
  private listeners=new Set<()=>void>();
  private sequence=0;
  private retired=false;
  private transfers=new Map<string,AbortController>();
  private revoke:(url:string)=>void;
  constructor(revoke:(url:string)=>void=url=>URL.revokeObjectURL(url)){this.revoke=revoke;}
  readonly snapshot=()=>this.items;
  readonly subscribe=(listener:()=>void)=>{this.listeners.add(listener);return()=>{this.listeners.delete(listener);};};
  key(){return `attachment:${++this.sequence}`;}
  add(items:PendingFile[]){if(this.retired){for(const item of items)if(item.thumb)this.revoke(item.thumb);return;}this.update([...this.items,...items]);}
  patch(key:string,patch:Partial<PendingFile>){
    if(!this.items.some(item=>item.key===key))return;
    this.update(this.items.map(item=>item.key===key?{...item,...patch}:item));
  }
  private release(item:PendingFile){this.transfers.get(item.key)?.abort();this.transfers.delete(item.key);if(item.thumb)this.revoke(item.thumb);}
  remove(key:string){const item=this.items.find(item=>item.key===key);if(item)this.release(item);this.update(this.items.filter(item=>item.key!==key));}
  clear(){for(const item of this.items)this.release(item);this.update([]);}
  startTransfer(key:string,work:(signal:AbortSignal,report:(state:'uploading'|'transferring',progress:number|null)=>void,token:string)=>Promise<Partial<PendingFile>>){
    const item=this.items.find(file=>file.key===key);if(!item||this.retired||this.transfers.has(key))return;
    const controller=new AbortController(),token=Array.from(crypto.getRandomValues(new Uint8Array(16)),value=>value.toString(16).padStart(2,'0')).join('');this.transfers.set(key,controller);
    const current=()=>!controller.signal.aborted&&!this.retired&&this.transfers.get(key)===controller&&this.items.some(item=>item.key===key);
    const report=(state:'uploading'|'transferring',progress:number|null)=>{if(current())this.patch(key,{transfer:{token,state,progress}});};
    this.patch(key,{error:null,path:null,transfer:{token,state:item.source?.device?'uploading':'transferring',progress:0}});
    void work(controller.signal,report,token).then(result=>{if(current())this.patch(key,{...result,error:null,encoding:false,transfer:{token,state:'completed',progress:1}});},error=>{if(current())this.patch(key,{encoding:false,error:String(error?.message??error),transfer:{token,state:'failed',progress:null}});}).finally(()=>{if(this.transfers.get(key)===controller)this.transfers.delete(key);});
  }
  /** One transaction reconciles inline references and their attached files.
   * History can restore the source without copying it or guessing its path. */
  syncReferences(references:readonly ComposerReference[]){
    if(this.retired)return;
    const groups=new Map<string,{file:PendingFile;mentions:MentionRange[]}>();
    for(const {file,from,to} of references){let group=groups.get(file.key);if(!group){group={file,mentions:[]};groups.set(file.key,group);}group.mentions.push({from,to});}
    const next:PendingFile[]=[];
    for(const item of this.items){
      const group=groups.get(item.key);
      if(group){next.push({...item,mentions:group.mentions});groups.delete(item.key);}
      else if(!item.mentions?.length)next.push(item);
      else this.release(item);
    }
    for(const {file,mentions} of groups.values()){
      // Undo never restarts a cancelled transfer or claims its old in-flight
      // path. Completed receipts and ordinary references remain reusable.
      const active=fileTransferring(file);
      next.push({...file,thumb:null,mentions,...(active?{path:null,transfer:{token:'',state:'awaiting' as const,progress:null}}:{})});
    }
    this.update(next);
  }
  retire(){this.retired=true;this.clear();}
  private update(items:PendingFile[]){this.items=items;for(const listener of this.listeners)listener();}
}
const owners=new Map<string,ComposerFiles>();
export function composerFiles(session:string){let files=owners.get(session);if(!files){files=new ComposerFiles();owners.set(session,files);}return files;}
export function discardComposerFiles(session:string){owners.get(session)?.retire();owners.delete(session);}
export function composerReady(items:readonly PendingFile[]){return items.every(item=>item.path!==null&&!fileTransferring(item)&&!item.encoding&&!item.error);}

export function composerFilesAtRisk(){return [...owners.values()].some(files=>files.snapshot().length>0);}

export function retainComposerFiles(sessions:readonly string[]){
 const live=new Set(sessions);
 for(const [owner,files] of owners)if(!live.has(owner)&&!(owner.startsWith('khor:')&&live.has(owner.slice(5)))){files.retire();owners.delete(owner);}
}
