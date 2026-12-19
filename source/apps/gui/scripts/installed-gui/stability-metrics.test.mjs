import assert from 'node:assert/strict';
import {test} from 'node:test';
import {assessReadStability} from './stability-metrics.mjs';

function fixture() {
    const phases=['single_30m','double_sync_same_phase','double_sync_offset_1s'];
    const readings=phases.flatMap(phase=>['native','web'].flatMap(window=>
        Array.from({length:100},()=>({phase,window,ok:true,at:1,duration:120}))));
    const events=['lock_held','navigation_depart','navigation_return','lock_released']
        .map((operation,i)=>({operation,at:1000*i+500}));
    return {events,seconds:1800,readings:[...readings,{window:'native',ok:true,at:3600}],
        launchMs:850,renderSamples:structuredClone(readings),faults:[]};
}
test('requires both windows in both sync phases and fresh renders',()=>{
    assert(assessReadStability(fixture()).passed);
    for(const change of [
        s=>s.readings.pop(), s=>s.renderSamples.pop(), s=>s.events.shift(), s=>s.seconds=60,
        s=>s.readings.at(-1).stale=true, s=>s.readings.at(-1).at+=5000,
        s=>s.readings[0].ok=false, s=>s.faults.push('disconnected'), s=>s.launchMs=2001,
        s=>s.renderSamples.slice(-6).forEach(r=>r.duration=501),
    ]) {
        const s=fixture(); change(s);
        assert(!assessReadStability(s).passed);
    }
});
