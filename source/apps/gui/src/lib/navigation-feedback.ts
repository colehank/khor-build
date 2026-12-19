/** The guard confirms a destination before its heavier content transition.
 * This store wakes only navigation controls; the SDK still owns the lens. */
export function navigationSelection(actual:string|null|undefined,pending:{from:string|null;next:string}|null){
 return pending&&(actual===pending.from||actual===pending.next)?pending.next:actual;
}
export class NavigationFeedback {
 private pending:{from:string|null;next:string}|null=null;
 private listeners=new Set<()=>void>();
 subscribe=(listener:()=>void)=>{this.listeners.add(listener);return()=>{this.listeners.delete(listener)}};
 snapshot=()=>this.pending;
 isCurrent(actual:string|null,key:string){return actual===key&&navigationSelection(actual,this.pending)===key;}
 confirm(from:string|null,next:string){this.pending={from,next};for(const listener of this.listeners)listener();}
 // A transition can still finish synchronously before the next paint. Give
 // the approved selection a frame, then start the wide two-pane commit. A
 // background window can suspend RAF indefinitely, so keep a bounded fallback.
 afterSelection(stillCurrent:()=>boolean, show:()=>void){
   const choice=this.pending;
   let done=false;
   const finish=()=>{
     if(done)return;
     done=true;
     cancelAnimationFrame(frame);
     clearTimeout(timer);
     if(this.pending!==choice)return;
     if(stillCurrent())show();
     else {
       this.pending=null;
       for(const listener of this.listeners)listener();
     }
   };
   let timer=setTimeout(finish,100);
   const frame=requestAnimationFrame(()=>{
     clearTimeout(timer);
     timer=setTimeout(finish,0);
   });
 }
 settle(actual:string|null){if(this.pending&&(actual===this.pending.next||actual!==this.pending.from)){this.pending=null;for(const listener of this.listeners)listener();}}
}
