/** Editable state belongs to an output attachment, never to its original pixels.
 * This module has no marker.js runtime import: reading an image stays lightweight. */
import type {AnnotationState} from '@markerjs/markerjs3';
export type ImageAnnotation={key:string;source:string;rendered:string;state:AnnotationState;name:string;updated:number;
 /** Retained for older documents; message text is now owned solely by the composer. */
 note?:string};
const DATABASE='khor.image-annotations.v1',STORE='images';
const listeners=new Set<(key:string)=>void>();
function open():Promise<IDBDatabase>{return new Promise((resolve,reject)=>{
 const request=indexedDB.open(DATABASE,2);let blocked=false;
 request.onupgradeneeded=()=>{
  const db=request.result;
  if(!db.objectStoreNames.contains(STORE))db.createObjectStore(STORE,{keyPath:'key'});
  // Retain the v2 schema for older clients without binding new edits to originals.
  if(!db.objectStoreNames.contains('working'))db.createObjectStore('working');
 };
 request.onsuccess=()=>{const db=request.result;if(blocked){db.close();return;}db.onversionchange=()=>db.close();resolve(db);};
 request.onerror=()=>reject(request.error??Error('标注存储不可用'));
 request.onblocked=()=>{blocked=true;reject(Error('标注存储被其他窗口占用'));};
});}
export function watchImageAnnotation(ownedKey:string,refresh:()=>void){
 const listener=(key:string)=>{if(key===ownedKey)refresh();};
 listeners.add(listener);return()=>{listeners.delete(listener);};
}
export async function readImageAnnotation(ownedKey:string):Promise<ImageAnnotation|null>{
 const db=await open();try{return await new Promise((resolve,reject)=>{
  const tx=db.transaction(STORE,'readonly'),request=tx.objectStore(STORE).get(ownedKey);let result:ImageAnnotation|null=null;
  request.onsuccess=()=>{result=(request.result as ImageAnnotation|undefined)??null;};
  tx.oncomplete=()=>resolve(result);tx.onabort=()=>reject(tx.error??Error('标注读取失败'));tx.onerror=()=>{};
 });}finally{db.close();}
}
export async function saveImageAnnotation(record:ImageAnnotation):Promise<void>{
 const db=await open();try{await new Promise<void>((resolve,reject)=>{
  const tx=db.transaction(STORE,'readwrite');tx.objectStore(STORE).put(record);
  tx.oncomplete=()=>resolve();tx.onabort=()=>reject(tx.error??Error('标注未能保存'));tx.onerror=()=>{};
 });}finally{db.close();}
 for(const listener of listeners)listener(record.key);
}
export async function annotationFile(record:ImageAnnotation){
 const blob=await (await fetch(record.rendered)).blob();
 const stem=record.name.replace(/\.[^.]+$/,'')||'图片';
 return new File([blob],`${stem}-标注.png`,{type:'image/png'});
}
