import {beginHistoryRequest,cancelHistoryRequest,fetchHistoryPage,fetchHistoryRecord,fetchSessionContent,sessionImport,type ImportRow} from '@/api';
import type {HistoryEntry} from '@/gen/bindings/HistoryEntry';
import {gui} from '@/gen/catalog';
import {historySource} from '@/lib/history-source';

export type ImportPreview={home:string;row:ImportRow;id:string;locator:string};

export async function openImportPreview(home:string,row:ImportRow):Promise<ImportPreview>{
  const reply=await sessionImport(home,{kind:'preview',agent:row.agent,native_id:row.native_id});
  if(reply.kind!=='previewed'||reply.home!==home)throw new Error(gui.import_source_changed);
  return {home,row,id:reply.id,locator:reply.locator};
}

/** Only public conversation messages, never thoughts or tool output. A bounded
 * tail may begin partway through a message; the list needs an excerpt only. */
export function latestImportMessage(entries:readonly HistoryEntry[]):string{
  let text='',speaker='',message:number|undefined;
  for(const entry of entries){
    if(entry.frame.kind!=='note')continue;
    const update=(entry.frame.update as {update?:{sessionUpdate?:string;content?:{type?:string;text?:string}}})?.update;
    const kind=update?.sessionUpdate;
    if(kind!=='agent_message_chunk'&&kind!=='user_message_chunk')continue;
    if(entry.starts_message||kind!==speaker||entry.message&&entry.message.start!==message)text='';
    speaker=kind;message=entry.message?.start;
    if(update?.content?.type==='text'&&typeof update.content.text==='string')text=(text+update.content.text).slice(-512);
  }
  return text.replace(/\s+/g,' ').trim();
}

/** Reuses the canonical bounded reader, with its indexing and lease cleanup.
 * No list admission, control attachment, follow loop or transcript-wide scan. */
export async function readImportMessage(preview:ImportPreview,signal:AbortSignal){
  const content=await fetchSessionContent(preview.id,preview.locator);
  if(signal.aborted||content.kind!=='available')return '';
  const {id}=preview,{binding}=content;
  const source=historySource(id,{
    begin:()=>beginHistoryRequest(id,binding),cancel:key=>cancelHistoryRequest(id,binding,key),
    page:(_,key,cursor,newer)=>fetchHistoryPage(id,binding,key,cursor,newer,true),
    record:(_,key,cursor,from)=>fetchHistoryRecord(id,binding,key,cursor,from),
  });
  try{return latestImportMessage((await source.page(null,false,signal))?.entries??[]);}
  finally{await source.dispose();}
}
