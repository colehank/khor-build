import {useState} from 'react';
import {createRoot} from 'react-dom/client';
import {PlusSeat,SendSeat,StopSeat,WhoSeat} from '@/views/Composer';
import {ContentSearch} from '@/components/ContentSearch';
import {ImportSearch} from '@/components/ImportPicker';
import {AgentInteraction} from '@/components/AgentInteraction';
import {ComposerAttachments} from '@/views/chat-files';
import {PlotSettings} from '@/components/PlotControls';
import {TooltipProvider} from '@/components/ui/tooltip';
import {IconTerminal} from '@/components/icons';
import '@/styles/tokens.css';
import '@/styles/app.css';
import '@/styles/glisse-theme.css';

function Fixture(){
 const [query,setQuery]=useState('notes'),[importQuery,setImportQuery]=useState('remote'),[sent,setSent]=useState(0),[stopped,setStopped]=useState(0),[added,setAdded]=useState(0),[entered,setEntered]=useState(0),[answer,setAnswer]=useState<unknown>(null);
 const [axis,setAxis]=useState('latency');
 return <TooltipProvider><main className="flex flex-col gap-pane p-pane">
  <section data-compose-proof className="flex items-center gap-in"><textarea aria-label="Draft" defaultValue="hello"/><PlusSeat onClick={()=>setAdded(n=>n+1)}/><SendSeat keepFocus onSend={()=>setSent(n=>n+1)}/><StopSeat tip={false} onStop={()=>setStopped(n=>n+1)}/><WhoSeat who={{name:'Agent',Mark:IconTerminal,model:'model',usage:null}} tip={false}/></section>
  <section data-busy-proof><SendSeat busy onSend={()=>setSent(n=>n+1)}/></section>
  <ContentSearch label="Content search" value={query} onChange={setQuery} onEditing={()=>{}} onEnter={()=>setEntered(n=>n+1)}/>
  <ImportSearch label="Import search" value={importQuery} onChange={setImportQuery}/>
  <AgentInteraction request={{mode:'form',message:'Confirm inputs',requestedSchema:{properties:{agree:{type:'boolean',title:'Agree'}},required:['agree']}}} onAnswer={async value=>{setAnswer(value)}}/>
  <PlotSettings rows={[{key:'x',word:'Axis',chosen:axis,options:[{key:'latency',word:'Latency'},{key:'cpu',word:'CPU'}]}]} onPick={(_,value)=>setAxis(value)}/>
  <div data-attachment-proof style={{position:'relative',marginTop:180,minHeight:120}}><ComposerAttachments items={[]} documents={[["design.md","Draft content"]]} onRemove={()=>{}} onRemoveDocument={()=>{}} machine="fixture" here/></div>
  <output data-readout>{JSON.stringify({query,importQuery,sent,stopped,added,entered,answer})}</output>
 </main></TooltipProvider>;
}
createRoot(document.getElementById('root')!).render(<Fixture/>);
