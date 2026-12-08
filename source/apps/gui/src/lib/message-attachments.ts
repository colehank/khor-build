import type {AcpResource} from './acp-view';

type Part={who:string;kind?:string;name?:string;author?:string;messageId?:string;historyRecords?:{record:{start:number;end:number;missing_start?:boolean;missing_end?:boolean}|null}[]};
export type UserMessageGroup={indices:number[];resources:AcpResource[]};
/** A message ID or one verified source record establishes attachment ownership.
 * Adjacency alone never joins separately submitted user messages. sameRecord
 * is reserved for a fully hydrated, canonical single-record projection. */
export function messageAttachments<T extends Part>(items:readonly T[],sameRecord=false){
 const groups=new Map<number,UserMessageGroup>(),owner=new Map<number,number>();
 let previous=-1,first=-1,identity:string|undefined;
 const resource=(item:Part):item is AcpResource=>item.who==='resource'&&typeof item.kind==='string'&&typeof item.name==='string';
 const user=(item:Part)=>item.who==='user'||resource(item)&&item.author==='user';
 const same=(a:Part,b:Part)=>{
  if(a.messageId!==undefined&&b.messageId!==undefined)return a.messageId===b.messageId;
  if(sameRecord)return true;
  for(const {record:left} of a.historyRecords??[]){
   if(left&&!left.missing_start&&!left.missing_end&&b.historyRecords?.some(({record:right})=>right&&!right.missing_start&&!right.missing_end&&left.start===right.start&&left.end===right.end))return true;
  }
  return false;
 };
 for(let index=0;index<items.length;index++){
  const item=items[index];
  if(!user(item)){previous=-1;first=-1;identity=undefined;continue;}
  const changedIdentity=identity!==undefined&&item.messageId!==undefined&&identity!==item.messageId;
  if(previous<0||changedIdentity||!same(items[previous],item)){first=index;identity=item.messageId;}
  else identity??=item.messageId;
  const group=groups.get(first)??{indices:[],resources:[]};
  group.indices.push(index);
  if(resource(item))group.resources.push(item);
  groups.set(first,group);owner.set(index,first);previous=index;
 }
 // Plain text keeps its existing rendering and source anchors.
 for(const [index,group] of groups)if(!group.resources.length){groups.delete(index);for(const part of group.indices)owner.delete(part);}
 return {groups,owner};
}

export function attachmentName(item:AcpResource){
 if(item.name&&item.name!==item.mime)return item.name;
 return item.kind==='image'?'图片':item.kind==='audio'?'音频':item.kind==='video'?'视频':'附件';
}
export function messageAttachmentText(items:readonly {who:string;text?:string}[],group:UserMessageGroup,full?:{index:number;text:string}){
 return group.indices.flatMap(index=>{const item=items[index];return item.who==='user'?[full?.index===index?full.text:item.text??'']:[]}).join('\n\n');
}
