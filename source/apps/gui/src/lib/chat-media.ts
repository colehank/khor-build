import type {AcpResource,AcpTool} from './acp-view';
const images=new Set(['image/png','image/jpeg','image/webp','image/gif','image/avif']);
const video=new Set(['video/mp4','video/webm','video/ogg']);
const audio=new Set(['audio/mpeg','audio/mp3','audio/wav','audio/ogg','audio/mp4','audio/webm']);
/** Inline data is already part of the trusted source read; a URI never
 * becomes an automatic remote request. SVG/HTML are not image documents. */
export function inlineMediaKind(item:AcpResource){
 if(!['image','audio','video','resource'].includes(item.kind))return null;
 return item.mime&&images.has(item.mime)?'image':item.mime&&audio.has(item.mime)?'audio':item.mime&&video.has(item.mime)?'video':null;
}
export function inlineMediaSource(item:AcpResource):string|null{
 const kind=inlineMediaKind(item),allowed=kind==='image'?images:kind==='audio'?audio:kind==='video'?video:null;
 if(!allowed||!item.mime||!allowed.has(item.mime)||!item.data||item.data.length>24*1024*1024||!/^[A-Za-z0-9+/]*={0,2}$/.test(item.data)||item.data.length%4!==0)return null;
 return `data:${item.mime};base64,${item.data}`;
}
export function resourceFilePath(uri?:string):string|null{
 if(!uri)return null;
 if(uri.startsWith('/'))return uri;
 try{const url=new URL(uri);return url.protocol==='file:'&&(!url.hostname||url.hostname==='localhost')?decodeURIComponent(url.pathname):null;}catch{return null;}
}

/** Public results stay beside the answer; assistant-only previews stay in the tool. */
export function publicToolMedia(tool:AcpTool){
 return (tool.media??[]).filter(item=>!item.audience||item.audience.includes('user'));
}
