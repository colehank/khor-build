import assert from 'node:assert/strict';
import path from 'node:path';

async function pixels(page,png){
  return page.evaluate(async data=>{
    const image=new Image();image.src='data:image/png;base64,'+data;await image.decode();
    const canvas=document.createElement('canvas');canvas.width=image.width;canvas.height=image.height;
    const ctx=canvas.getContext('2d');ctx.drawImage(image,0,0);
    return [...ctx.getImageData(0,0,canvas.width,canvas.height).data];
  },png.toString('base64'));
}
const luminance=rgb=>rgb.map(v=>{v/=255;return v<=.04045?v/12.92:((v+.055)/1.055)**2.4}).reduce((sum,v,i)=>sum+v*[.2126,.7152,.0722][i],0);
const contrast=(fg,bg)=>{const a=luminance(fg),b=luminance(bg);return(Math.max(a,b)+.05)/(Math.min(a,b)+.05)};

// An independent native-compositor control. Some headless WebKit builds
// accept backdrop-filter syntactically but do not draw it, even outside Khor.
async function nativeBackdrop(page){
  const control=await page.evaluateHandle(()=>{
    const root=document.createElement('div');root.setAttribute('aria-hidden','true');
    Object.assign(root.style,{position:'fixed',left:'0',top:'0',width:'40px',height:'40px',zIndex:'2147483647',background:'white',pointerEvents:'none'});
    const filter=document.createElement('div');Object.assign(filter.style,{position:'absolute',inset:'0',backdropFilter:'invert(1)',webkitBackdropFilter:'invert(1)'});root.append(filter);document.body.append(root);return root;
  });
  try{
    await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
    const bytes=await pixels(page,await page.screenshot({clip:{x:12,y:12,width:16,height:16}}));
    return bytes.filter((_,i)=>i%4!==3).reduce((a,b)=>a+b,0)/(bytes.length/4*3)<40;
  }finally{await control.evaluate(el=>el.remove());await control.dispose();}
}

/** Actual foreground contrast and background suppression, rather than a
 * prescribed opacity/blur number. The real controls and composer stay mounted. */
export async function checkGlassReadability(page,{report,name}){
  if(!await nativeBackdrop(page))return {pixelSupported:false,reason:'Independent backdrop-filter control is not drawn by this browser renderer'};
  const field=page.locator('[data-chat-input]:visible'),glass=page.locator('[data-chat-box]');
  const palette=await glass.evaluate(el=>{
    const canvas=document.createElement('canvas');canvas.width=canvas.height=1;const ctx=canvas.getContext('2d');
    return Object.fromEntries(['foreground','muted-foreground','destructive'].map(role=>{const probe=document.createElement('span');probe.style.color='var(--'+role+')';el.append(probe);const colour=getComputedStyle(probe).color;probe.remove();ctx.clearRect(0,0,1,1);ctx.fillStyle=colour;ctx.fillRect(0,0,1,1);return[role,[...ctx.getImageData(0,0,1,1).data]]}));
  });
  await page.evaluate(()=>{
    const glass=document.querySelector('[data-chat-box]'),root=document.querySelector('[data-chat-column] > [data-virtual-list]')??document.querySelector('[data-chat-column]'),scroll=document.querySelector('[data-chat-scroll]');
    const row=[...root.children].reverse().find(el=>el.getBoundingClientRect().height>=glass.offsetHeight);
    if(!row)throw new Error('No bounded backing row for the readability check');
    const background=document.createElement('div');background.dataset.glassCalibration='';
    Object.assign(background.style,{position:'absolute',inset:'0',overflow:'hidden',pointerEvents:'none',zIndex:'1',font:'inherit',lineHeight:'1.5'});row.append(background);
    scroll.dispatchEvent(new WheelEvent('wheel',{deltaY:-180,bubbles:true}));scroll.scrollTop+=row.getBoundingClientRect().top-glass.getBoundingClientRect().top;scroll.dispatchEvent(new Event('scroll'));
  });
  const masking=await page.addStyleTag({content:'[data-chat-box] :is([data-composer-text],[data-composer-actions]) { opacity:0 !important; }'});
  const samples=[];
  try{
    // Use the actual visible media source when available. The colourful SVG
    // fallback is a fixed Lab image, not a replacement glass implementation.
    const image=await page.evaluate(()=>document.querySelector('[data-chat-result-media] img')?.currentSrc??'');
    for(const background of ['black','white-code','dense-text','image']){
      await page.evaluate(({background,image})=>{
        const node=document.querySelector('[data-glass-calibration]');
        node.style.background=background==='black'?'black':background==='white-code'?'white':'var(--canvas-solid)';
        node.style.color=background==='white-code'?'black':'var(--foreground)';
        node.textContent=background==='dense-text'?'背景正文应安静经过，输入文字与按钮始终清晰。'.repeat(80):background==='white-code'?'const record = await readHistory();\n'.repeat(70):'';
        if(background==='image'){
          const source=image||'data:image/svg+xml,'+encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="600" height="300"><defs><linearGradient id="g"><stop stop-color="#ffca60"/><stop offset=".5" stop-color="#1288cb"/><stop offset="1" stop-color="#a12259"/></linearGradient></defs><rect width="600" height="300" fill="url(#g)"/><circle cx="340" cy="120" r="85" fill="#fff4d9"/></svg>');
          const img=document.createElement('img');Object.assign(img.style,{width:'100%',height:'100%',objectFit:'cover'});img.src=source;node.append(img);
        }
      },{background,image});
      await page.waitForFunction(()=>[...document.querySelectorAll('[data-glass-calibration] img')].every(img=>img.complete&&img.naturalWidth));
      for(const focused of [false,true]){
        const before=await glass.boundingBox();
        await field.evaluate((el,focused)=>focused?el.focus({preventScroll:true}):el.blur(),focused);
        await page.waitForTimeout(300);
        const box=await glass.boundingBox();
        for(const key of ['x','y','width','height'])assert(Math.abs(box[key]-before[key])<.5,'Focus protection changes paint, not composer geometry');
        const bytes=await pixels(page,await page.screenshot({clip:{x:Math.ceil(box.x+box.width*.25),y:Math.ceil(box.y+box.height*.3),width:Math.floor(box.width*.5),height:Math.floor(box.height*.4)}}));
        const mean=[0,0,0],minimum=Object.fromEntries(Object.keys(palette).map(role=>[role,Infinity]));
        let sum=0,squares=0,count=0;
        for(let i=0;i<bytes.length;i+=4){
          const bg=bytes.slice(i,i+3),v=luminance(bg);sum+=v;squares+=v*v;count++;
          bg.forEach((n,k)=>mean[k]+=n);
          for(const [role,colour]of Object.entries(palette)){
            const alpha=colour[3]/255,ink=bg.map((v,k)=>colour[k]*alpha+v*(1-alpha));minimum[role]=Math.min(minimum[role],contrast(ink,bg));
          }
        }
        samples.push({background,focused,mean:mean.map(v=>v/count),deviation:Math.sqrt(Math.max(0,squares/count-(sum/count)**2)),minimum});
        for(const [role,ratio]of Object.entries(minimum))assert(ratio>=4.5,`${background}, focus=${focused}: ${role} contrast ${ratio.toFixed(2)} must reach 4.5`);
        if(background==='dense-text')assert(samples.at(-1).deviation<.04,'Backing text must lose its distracting sharp detail');
      }
    }
    for(const focused of [false,true]){
      const a=samples.find(x=>x.background==='black'&&x.focused===focused),b=samples.find(x=>x.background==='white-code'&&x.focused===focused);
      const range=Math.max(...a.mean.map((v,i)=>Math.abs(v-b.mean[i])));
      assert(range>5&&range<80,`Background must still flow through a bounded centre: ${range}`);
    }
    const idle=samples.find(x=>x.background==='dense-text'&&!x.focused),typing=samples.find(x=>x.background==='dense-text'&&x.focused);
    assert(typing.deviation<=idle.deviation+.005,'Typing must not expose more backing-text detail');
    return {pixelSupported:true,samples};
  }finally{
    await masking.evaluate(el=>el.remove());
    await page.evaluate(()=>document.querySelector('[data-glass-calibration]')?.remove());
    await field.evaluate(el=>el.blur());
    await page.waitForTimeout(300);
    await page.screenshot({path:path.join(report,name+'-readability.png')});
  }
}
