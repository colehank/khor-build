import {fileTransfer,termDropStage,termDropStageInto,termDropFolder,termDropForget,type FileTransferOwner,type FileTransferProgress} from '@/api';
import type {DropItem} from '@/gen/bindings/DropItem';
import type {PendingFile} from '@/lib/composer-files';

/** One confirmed file, one cancellable server job. The source and destination
 * are captured before any bytes move; only the final receipt supplies a path. */
export async function transferComposerFile(file:PendingFile,owner:FileTransferOwner,begin:(token:string,into:string|null)=>Promise<unknown>,into:string|null,signal:AbortSignal,report:(state:'uploading'|'transferring',progress:number|null)=>void,token:string){
 const source=file.source;if(!source)throw new Error('请重新选择此文件');
 const staged:string[]=[];let begun=false,stopped=false,timer:ReturnType<typeof setTimeout>|undefined;
 const cancel=()=>{if(begun)void fileTransfer(owner,token,'cancel').catch(()=>{});};
 signal.addEventListener('abort',cancel,{once:true});
 const uploaded=!!source.device;
 const poll=async()=>{
  try{const state=await fileTransfer<FileTransferProgress>(owner,token,'progress');if(!stopped&&!signal.aborted&&state.state==='transferring')report('transferring',state.progress===null?null:(uploaded ? 0.5 : 0)+(uploaded ? 0.5 : 1)*state.progress);}catch{/* Delivery's receipt owns success/failure; a lost poll invents no progress. */}
  if(!stopped&&!signal.aborted)timer=setTimeout(()=>void poll(),350);
 };
 try{
  await begin(token,into);begun=true;signal.throwIfAborted();
  let items:DropItem[];
  if(source.device){
   const total=source.device.files.reduce((sum,item)=>sum+item.file.size,0);let sent=0;
   const progress=(size:number)=>(fraction:number)=>report('uploading',total?((sent+size*fraction)/total)*.5:0);
   if(source.dir){
    const folder=await termDropFolder(source.name,source.device.dirs);staged.push(folder);signal.throwIfAborted();
    for(const item of source.device.files){signal.throwIfAborted();await termDropStageInto(folder,item.relative,item.file,{signal,onProgress:progress(item.file.size)});sent+=item.file.size;}
    items=[{path:folder,from:null,keep:false}];
   }else{
    const file=source.device.files[0]?.file;if(!file)throw new Error('文件已不可用，请重新选择');
    const path=await termDropStage(file,{signal,onProgress:progress(file.size)});staged.push(path);items=[{path,from:null,keep:false}];
   }
  }else items=[{path:source.path,from:source.from,keep:true}];
  signal.throwIfAborted();report('transferring',uploaded ? 0.5 : 0);void poll();
  const paths=await fileTransfer<string[]>(owner,token,'run',{items});signal.throwIfAborted();
  const path=paths[0];if(paths.length!==1||typeof path!=='string'||!path)throw new Error('文件尚未确认送达');
  return path;
 }finally{
  stopped=true;if(timer)clearTimeout(timer);signal.removeEventListener('abort',cancel);
  if(signal.aborted&&begun)await fileTransfer(owner,token,'cancel').catch(()=>{});
  await termDropForget([...staged,...(source.native?[source.path]:[])]).catch(()=>{});
 }
}
