import type {ComposerFiles} from '@/lib/composer-files';
import {deviceAttachments} from '@/lib/term-attachments';

export const COMPOSER_THUMB_MAX=1024*1024;
/** Shared browser-file staging for the picker and image annotation. */
export function addDeviceComposerFiles(store:ComposerFiles,files:File[]){
 const items=deviceAttachments(files,false,'这台设备').map(source=>{
  const file=source.device!.files[0].file;
  return {key:store.key(),name:source.name,size:source.size,thumb:file.type.startsWith('image/')&&file.size<=COMPOSER_THUMB_MAX?URL.createObjectURL(file):null,
   inline:null,path:null,error:null,source,reference:false};
 });store.add(items);return items;
}
