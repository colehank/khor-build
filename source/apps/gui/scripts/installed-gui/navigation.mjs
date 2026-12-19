import assert from 'node:assert/strict';
import {writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import {checkInstalledControl} from './performance.mjs';
import {controlFailure} from './control-result.mjs';
import {openApplicationControl,closeApplicationControl,ensureSessions} from './glisse-exercise.mjs';

// Keep failures independent so a frame gap in a wide window cannot hide
// a separate layout or selection issue on a narrow one.
export async function checkNavigation(page,{out,build,resize}){
    const results=[];
    const save=()=>writeFile(join(out,'navigation.json'),JSON.stringify(results,null,2));
    async function check(name, selector, view,kind,prepare){
        const result={name,view,passed:false};
        results.push(result);
        try{
            result.checks=await checkInstalledControl(page,{out,build:{...build,...view},name,selector,kind,prepare});
            result.passed=true;
        }catch(error){
            result.error=error.code??error.name;
            result.failure=error.controlFailure??controlFailure(error,1);
            result.numeric=error.numeric??null;
            result.at=String(error.stack).split('\n').filter(s=>/^\s*at .*installed-gui[/\\]/.test(s))
                .slice(0,3).map(s=>s.split(/installed-gui[/\\]/).pop().replace(/[^a-z0-9.:-]/gi,''));
        }
        await save();
        return result;
    }
    for(const [size,width,nav] of [['wide',1200,'[data-landing-strip]'],['narrow',430,'[data-float-nav]']]){
        const outer=await resize(width,740);
        await page.locator(nav).filter({visible:true}).first().waitFor();
        await delay(600);
        const view={...outer,...await page.evaluate(()=>({width:innerWidth,height:innerHeight,dpr:devicePixelRatio}))};
        assert(size==='wide'?view.width>=900:view.width<600,'native resize did not reach requested layout');
        await check(size+'-main',nav,view,'main',()=>ensureSessions(page,nav));
        for(const key of ['import','new']){
            const selector=(key==='import'?'[data-import-header]':'[data-new-session-header]')+' [data-segmented]';
            const result=await check(size+'-'+key,selector,view,key,()=>openApplicationControl(page,{nav,kind:key}));
            try{await closeApplicationControl(page,key);}
            catch(error){
                const failure=controlFailure(error,10);
                if(result.failure)(result.secondaryFailures??=[]).push(failure);else result.failure=failure;
                result.passed=false;await save();
            }
        }
        await save();
    }
    assert(results.length===6 && results.every(row=>row.passed),'one or more motion checks failed');
}
