import {addDeviceComposerFiles} from '@/lib/composer-file-input';
import {composerFiles} from '@/lib/composer-files';
import type {AnnotationTarget} from '@/components/ImageAnnotationTarget';
import {annotationFile,saveImageAnnotation,type ImageAnnotation} from '@/lib/image-annotations';
/** Only stages a draft. Upload and AI submission remain owned by explicit Send. */
export async function stageImageAnnotation(target:AnnotationTarget,record:ImageAnnotation,pendingKey?:string){
 const file=await annotationFile(record),store=composerFiles(target.kind==='khor'?`khor:${target.id}`:target.id);
 // Editable state and pixels are committed together by this explicit handoff.
 await saveImageAnnotation(record);
 const old=store.snapshot().find(item=>pendingKey?item.key===pendingKey:item.annotation===record.key);
 const added=addDeviceComposerFiles(store,[file]);
 store.patch(added[0].key,{annotation:record.key});
 if(old)store.remove(old.key);
}
