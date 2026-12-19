// Each physical window must keep making successful, correct reads. Never
// combine a short phase with a long phase or a failed peer with a fast peer.
export function assessReadStability({readings, events, launchMs, seconds, renderSamples, faults}) {
    const failures = [];
    const failureReasons=[];
    const reason=(code,phase_code=-1,window_code=-1,observed=0,limit=0,count=1)=>failureReasons.push({code,phase_code,window_code,observed,limit,count});
    const metrics = {};
    const required = ['single_30m', 'double_sync_same_phase', 'double_sync_offset_1s'];
    if (!(seconds >= 1800)){failures.push('short smoke');reason(0,-1,-1,seconds,1800);}
    if (!(launchMs > 0 && launchMs <= 2000)){failures.push('cold start');reason(1,-1,-1,Number.isFinite(launchMs)?launchMs:-1,2000);}
    const stats = values => {
        const sorted = [...values].sort((a,b) => a-b);
        return {count:sorted.length, p50:sorted[Math.ceil(.5*sorted.length)-1]??null,
            p95:sorted[Math.ceil(.95*sorted.length)-1]??null, max:sorted.at(-1)??null};
    };
    for (const phase of required) {
        for (const window of phase === 'single_30m' ? ['native'] : ['native','web']) {
            const key = phase + '/' + window;
            const samples = readings.filter(r=>r.phase===phase && r.window===window);
            const healthy = samples.filter(r=>r.ok);
            const transport = stats(healthy.map(r=>r.duration));
            const rendered = stats(renderSamples.filter(r=>r.window===window && r.phase===phase).map(r=>r.duration));
            const errors = samples.length - healthy.length;
            const failureCounts=Array.from({length:6},(_,code)=>({code,count:samples.filter(row=>!row.ok&&row.failure_code===code).length}));
            const unknown=samples.filter(row=>!row.ok&&!Number.isInteger(row.failure_code)).length;
            failureCounts.push({code:-1,count:unknown});
            metrics[key] = {transport,rendered,errors,failureCounts};
            const p=required.indexOf(phase)+1,w=['native','web'].indexOf(window);
            if(errors)reason(2,p,w,errors,0,errors);
            if(transport.count<100)reason(3,p,w,transport.count,100);
            if(transport.p95>500)reason(4,p,w,transport.p95,500);
            if(rendered.count<100)reason(5,p,w,rendered.count,100);
            if(rendered.p95>500)reason(6,p,w,rendered.p95,500);
            if (errors || transport.count<100 || transport.p95>500 ||
                rendered.count<100 || rendered.p95>500) failures.push(key);
        }
    }
    const release = events.find(e=>e.operation==='lock_released')?.at;
    const recovery = readings.find(r=>r.window==='native' && r.ok && r.at>=release && !r.stale);
    const recoveryMs = recovery ? recovery.at-release : null;
    if (recoveryMs===null || recoveryMs>5000){failures.push('automatic GUI recovery');reason(7,-1,-1,recoveryMs??-1,5000);}
    for (const action of ['navigation_depart','navigation_return','lock_held','lock_released']) {
        if (!events.some(e=>e.operation===action)){failures.push('missing '+action);reason(8+['navigation_depart','navigation_return','lock_held','lock_released'].indexOf(action));}
    }
    if (faults.length) failures.push('window, notification or navigation failure');
    for(const kind of ['page','status','commit','failed']){
        const count=faults.filter(fault=>fault.kind===kind).length;
        if(count)reason(12+['page','status','commit','failed'].indexOf(kind),-1,-1,count,0,count);
    }
    const unknown=faults.filter(fault=>!['page','status','commit','failed'].includes(fault.kind)).length;
    if(unknown)reason(16,-1,-1,unknown,0,unknown);
    const reasonCounts=Array.from({length:17},(_,code)=>({code,count:failureReasons.filter(row=>row.code===code).reduce((sum,row)=>sum+row.count,0)}));
    return {metrics,launchMs,recoveryMs,failures,failureReasons,reasonCounts,passed:!failures.length};
}
