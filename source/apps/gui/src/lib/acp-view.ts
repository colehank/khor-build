/** ACP v1 display projection shared by hosted sessions and durable khor turns. */
export type AcpDiff = { path: string; old: string | null; next: string };
export type AcpPatch = { path: string; text: string };
export type AcpTool = {
  presentation?:import('@/gen/bindings/ToolPresentation').ToolPresentation;
  deferred?:boolean;
  sourceRecords?:import('@/gen/bindings/HistoryRecordRef').HistoryRecordRef[];
  sourceTool?:import('@/gen/bindings/HistoryTool').HistoryTool;
  toolChange?:{content:boolean;output:boolean;locations:boolean;clear:boolean};
  name?:string;
  id: string; title: string; kind: string; status: string; raw: unknown;
  locationLines?:Partial<Record<string,number>>;
  where: string[]; diff: AcpDiff | null; out: string | null;
  diffs?: AcpDiff[]; patches?: AcpPatch[]; media?:AcpResource[];
  commandAction?: { type: "read" | "listFiles" | "search"; subject: string | null };
};
export type AcpCompaction = {who:"compaction";id:string;status:string;summary:(string | AcpResource)[];error:string|null};
export type AcpResource = {who:"resource";author?:"user"|"agent"|"thought";messageId?:string;kind:string;name:string;uri?:string;data?:string;mime?:string;audience?:string[]};
export type AcpPlan={who:"plan";entries:{content:string;status:string}[]};
export type MessageSemantic='reasoning_summary'|'commentary'|'partial_answer'|'final_answer'|'answer';
export type AcpItem = AcpPlan | AcpCompaction | AcpResource | { who: "user" | "agent" | "thought"; text: string; messageId?: string; semantic?: MessageSemantic } | (AcpTool & { who: "tool" });

/** Sender comes from the message envelope, never a content audience hint. */
export function isUserMessage(item:{who:string;author?:unknown}):boolean{
 return item.who==='user'||item.who==='resource'&&item.author==='user';
}

// Count the JSON data's actual two-space display before materializing it.
// Transport values are plain JSON; non-JSON/cyclic input cannot claim a
// complete bounded projection. The normal renderer retains JSON.stringify.
function prettyInputFits(value: unknown, limit: number): boolean {
  let bytes = 0;
  const add = (size: number) => (bytes += size) <= limit;
  const string = (text: string) => {
    if (!add(2)) return false;
    for (const char of text) {
      const point = char.codePointAt(0)!;
      const escaped = char === '"' || char === '\\' || '\b\t\n\f\r'.includes(char);
      const size = escaped ? 2 : point < 32 || (point >= 0xd800 && point <= 0xdfff) ? 6
        : point < 0x80 ? 1 : point < 0x800 ? 2 : point < 0x10000 ? 3 : 4;
      if (!add(size)) return false;
    }
    return true;
  };
  const ancestors = new Set<object>();
  const walk = (entry: unknown, depth: number): boolean => {
    if (typeof entry === 'string') return string(entry);
    if (entry === null || entry === undefined) return add(4);
    if (typeof entry === 'boolean') return add(entry ? 4 : 5);
    if (typeof entry === 'number') return add(Number.isFinite(entry) ? String(entry).length : 4);
    if (typeof entry !== 'object' || depth >= 128 || ancestors.has(entry)) return false;
    const array = Array.isArray(entry);
    if (!array && Object.getPrototypeOf(entry) !== Object.prototype && Object.getPrototypeOf(entry) !== null) return false;
    ancestors.add(entry);
    if (!add(1)) return false;
    const keys = array ? null : Object.keys(entry).filter(key => {
      const type = typeof (entry as Record<string, unknown>)[key];
      return type !== 'undefined' && type !== 'function' && type !== 'symbol';
    });
    const count = array ? entry.length : keys!.length;
    for (let index = 0; index < count; index++) {
      if ((index && !add(1)) || !add(1 + (depth + 1) * 2)) return false;
      if (keys && (!string(keys[index]) || !add(2))) return false;
      const child = array ? entry[index] : (entry as Record<string, unknown>)[keys![index]];
      if (!walk(child, depth + 1)) return false;
    }
    ancestors.delete(entry);
    return (!count || add(1 + depth * 2)) && add(1);
  };
  return walk(value, 0);
}

/** One definition of the input text used by tool rendering, copying and
 * source search. A finite budget rejects before constructing pretty JSON. */
export function toolInputText(raw: unknown, maxBytes = Infinity): {
  text: string | undefined; command: boolean; complete: boolean;
} {
  const command = raw && typeof raw === 'object' && typeof (raw as Record<string, unknown>).command === 'string'
    ? (raw as { command: string }).command : null;
  if (command !== null) {
    if (Number.isFinite(maxBytes)) {
      let bytes = 0;
      for (const char of command) {
        const point = char.codePointAt(0)!;
        bytes += point < 0x80 ? 1 : point < 0x800 ? 2 : point < 0x10000 ? 3 : 4;
        if (bytes > maxBytes) return { text: undefined, command: Boolean(command), complete: false };
      }
    }
    return { text: command, command: Boolean(command), complete: true };
  }
  if (raw !== undefined && Number.isFinite(maxBytes) && !prettyInputFits(raw, maxBytes))
    return { text: undefined, command: false, complete: false };
  return { text: JSON.stringify(raw, null, 2), command: false, complete: true };
}
type AcpBlock={_meta?:Record<string,unknown>;annotations?:{audience?:string[]};type?:string;text?:string;uri?:string;name?:string;data?:string;mimeType?:string;resource?:{text?:string;blob?:string;uri?:string;mimeType?:string}};
function contentResource(content:AcpBlock,author?:AcpResource['author']):AcpResource{
 return {who:'resource',...(author?{author}:{}),kind:content.type??'unknown',name:content.name??content.resource?.uri??content.uri??content.mimeType??'附件',uri:content.uri??content.resource?.uri,data:content.data??content.resource?.blob,mime:content.mimeType??content.resource?.mimeType,audience:content.annotations?.audience};
}
export type AcpUpdate = {
  _meta?:Record<string,unknown>;
  messageId?: string;
  compactionId?:string;summary?:AcpBlock[]|null;error?:string|null;
  sessionUpdate?: string; toolCallId?: string; name?:string|null; title?: string | null; kind?: string; status?: string;
  rawInput?: unknown; rawOutput?: unknown; locations?: { path?: string; line?: number }[];
  content?: AcpBlock | { type?: string; content?: AcpBlock; path?: string; oldText?: string | null; newText?: string }[] | null;
  entries?: { content?: string; status?: string; priority?: string }[];
};

/** The Codex app server parses simple shell actions. Use its facts for
 * display and leave mixed or unknown commands under the original tool kind. */
function codexCommandAction(raw: Record<string, unknown>, kind: AcpUpdate["kind"]): AcpTool["commandAction"] {
  if ((kind && kind !== "execute") || raw.type !== "commandExecution" ||
    !Array.isArray(raw.commandActions) || raw.commandActions.length !== 1) return;
  const action = raw.commandActions[0] as { type?: unknown; name?: unknown; path?: unknown; query?: unknown } | null;
  if (!action || (action.type !== "read" && action.type !== "listFiles" && action.type !== "search")) return;
  const subject = action.type === "read" ? action.name ?? action.path : action.type === "search" ? action.query ?? action.path : action.path;
  return { type: action.type, subject: typeof subject === "string" && subject.trim() ? subject : null };
}

function details(u: AcpUpdate) {
  const content = Array.isArray(u.content) ? u.content : [];
  const diffs: AcpDiff[] = content.filter((c) => c.type === "diff" && typeof c.newText === "string").map((c) => ({ path: c.path ?? "", old: c.oldText ?? null, next: c.newText! }));
  const raw = u.rawOutput && typeof u.rawOutput === "object" ? u.rawOutput as Record<string, unknown> : {};
  // Codex supplies unified patches, not full before/after files. Preserve that
  // distinction instead of treating a patch fragment as a complete new file.
  const patches: AcpPatch[] = (Array.isArray(raw.changes) ? raw.changes : []).filter((c) => c && typeof c.path === "string" && typeof c.diff === "string").map((c) => ({ path: c.path, text: c.diff }));
  const texts = content.flatMap((c) => c.type === "content" && c.content?.type === "text" && typeof c.content.text === "string" ? [c.content.text] : c.type==='content'&&typeof c.content?.resource?.text==='string'?[c.content.resource.text]:[]);
  let media=content.flatMap(c=>c.type==='content'&&c.content&&c.content.type!=='text'?[contentResource(c.content)]:[]);
  // Earlier Codex adapters retained generated pixels/MCP media only in the
  // original app-server item. Replay them without rewriting that recording.
  if(!media.length&&raw.type==='imageGeneration'&&typeof raw.result==='string'&&raw.result){
    media=[{who:'resource',kind:'image',name:'result.png',mime:'image/png',data:raw.result,uri:typeof raw.savedPath==='string'?raw.savedPath:undefined}];
  }else if(!media.length&&raw.type==='mcpToolCall'){
    const result=raw.result&&typeof raw.result==='object'?raw.result as Record<string,unknown>:{};
    media=(Array.isArray(result.content)?result.content:[]).flatMap(block=>block&&typeof block==='object'&&block.type!=='text'?[contentResource(block as AcpBlock)]:[]);
  }
  const rawText = "content" in u || u.rawOutput == null ? null : typeof u.rawOutput === "string" ? u.rawOutput : JSON.stringify(u.rawOutput, null, 2);
  const commandAction = codexCommandAction(raw, u.kind);
  const presentation=raw.type==='fileChange'?{action:'edit',subject:Array.isArray(raw.changes)&&raw.changes.length===1?raw.changes[0].path:null}
   :raw.type==='imageGeneration'?{action:'imageGeneration',subject:null}:raw.type==='imageView'?{action:'imageView',subject:typeof raw.path==='string'?raw.path:null}:undefined;
  return { diffs, patches, ...(presentation?{presentation}:{}), ...(media.length?{media}:{}), ...(commandAction ? { commandAction } : {}),
    out: texts.length ? texts.join("\n") : patches.length ? null : rawText };
}

function locationLines(locations:AcpUpdate['locations']):Record<string,number>{
 return Object.fromEntries((locations??[]).flatMap(p=>p.path&&typeof p.line==='number'&&Number.isInteger(p.line)&&p.line>0&&p.line<=0xffffffff?[[p.path,p.line]]:[]));
}
export function applyAcpUpdate<T extends { who: string }>(out: (AcpItem | T)[], u: AcpUpdate, paintUser = true): boolean {
  if(u.sessionUpdate==='plan'&&Array.isArray(u.entries)){
    const plan:AcpPlan={who:'plan',entries:u.entries.filter(entry=>typeof entry.content==='string').map(entry=>({content:entry.content!,status:entry.status??'pending'}))};
    for(let index=out.length-1;index>=0;index--){
      if(isUserMessage(out[index])||out[index].who==='boundary')break;
      if(out[index].who==='plan'){out[index]=plan;return true;}
    }
    out.push(plan);return true;
  }
  if ((u.sessionUpdate==='compaction_update'||u.sessionUpdate==='compaction_summary_chunk')&&u.compactionId) {
    const at=out.findIndex(i=>i.who==='compaction'&&'id' in i&&i.id===u.compactionId);
    const prior: AcpCompaction = at < 0
      ? {who:'compaction',id:u.compactionId,status:'in_progress',summary:[],error:null}
      : out[at] as AcpCompaction;
    const next = {...prior};
    const chunk = u.sessionUpdate === 'compaction_summary_chunk';
    const blocks = chunk && u.content && !Array.isArray(u.content) ? [u.content] : u.summary;
    if (chunk || 'summary' in u) {
      next.summary = chunk ? [...prior.summary] : [];
      for (const block of blocks ?? []) {
        if (block.type !== 'text') {
          next.summary.push(contentResource(block));
          if (block.resource?.text) next.summary.push(block.resource.text);
        } else if (block.text) {
          const last = next.summary.at(-1);
          if (typeof last === 'string') next.summary[next.summary.length - 1] = last + block.text;
          else next.summary.push(block.text);
        }
      }
    }
    if (!chunk && u.status) next.status = u.status;
    if (!chunk && 'error' in u) next.error = u.error ?? null;
    if(at<0)out.push(next);else out[at]=next;
    return true;
  }
  if (["agent_message_chunk", "agent_thought_chunk", "user_message_chunk"].includes(u.sessionUpdate ?? "")) {
    const metadata=u._meta?.['io.khor.message']??(!Array.isArray(u.content)?u.content?._meta?.['io.khor.message']:undefined);
    const kind=metadata&&typeof metadata==='object'?(metadata as {kind?:unknown}).kind:undefined;
    const semantic=typeof kind==='string'&&['reasoning_summary','commentary','partial_answer','final_answer','answer'].includes(kind)?kind as MessageSemantic:undefined;
    const who = u.sessionUpdate==='user_message_chunk'?'user':semantic==='reasoning_summary'||u.sessionUpdate==='agent_thought_chunk'?'thought':'agent';
    if(who!=='user'&&['raw_reasoning','encrypted_reasoning','internal'].includes(String(kind)))return false;
    const text = !Array.isArray(u.content) && u.content?.type === "text" ? u.content.text ?? "" : "";
    if(who==='user'&&!paintUser)return false;
    if(!text){
      const c=!Array.isArray(u.content)?u.content:null;
      if(!c||c.type==='text')return false;
      out.push({...contentResource(c,who),...(typeof u.messageId==='string'?{messageId:u.messageId}:{})});
      if(c.resource?.text)out.push({who,text:c.resource.text});
      return true;
    }
    const last = out[out.length - 1];
    const messageId = typeof u.messageId === "string" ? u.messageId : undefined;
    const priorId = last && "messageId" in last ? last.messageId : undefined;
    // Omission reports no new identity; only two different explicit IDs
    // establish a message boundary. Remember a newly reported ID thereafter.
    if (last?.who === who && "text" in last && typeof last.text === "string"
      && last.semantic===semantic && (priorId === undefined || messageId === undefined || priorId === messageId))
      out[out.length - 1] = { ...last, text: last.text + text, ...(messageId === undefined ? {} : { messageId }) };
    else out.push({ who, text, ...(semantic?{semantic}:{}), ...(messageId === undefined ? {} : { messageId }) });
    return true;
  }
  if (u.sessionUpdate !== "tool_call" && u.sessionUpdate !== "tool_call_update") return false;
  if (!u.toolCallId) return false;
  const data = details(u);
  // A repeated start for the same invocation updates the original row. IDs may
  // be reused after a user/turn boundary; content boundaries alone do not reset it.
  let repeated = false;
  if (u.sessionUpdate === "tool_call") {
    for (let i = out.length - 1; i >= 0; i--) {
      const item = out[i];
      if (isUserMessage(item) || item.who === 'boundary' && 'turn' in item && item.turn) break;
      if (item.who === 'tool' && (item as AcpTool).id === u.toolCallId) { repeated = true; break; }
    }
  }
  if (u.sessionUpdate === "tool_call" && !repeated) {
    out.push({ who: "tool", id: u.toolCallId,...(u.name?{name:u.name}:{}), title: u.title ?? "", kind: u.kind ?? "other", status: u.status ?? "pending", raw: u.rawInput ?? null,
      locationLines:locationLines(u.locations),
      where: (u.locations ?? []).flatMap((l) => l.path ? [l.path] : []), diff: data.diffs[0] ?? null, ...data });
    return true;
  }
  for (let i = out.length - 1; i >= 0; i--) {
    if (out[i].who !== "tool" || (out[i] as AcpTool).id !== u.toolCallId) continue;
    const at = out[i] as AcpTool & { who: "tool" };
    const replacesContent = "content" in u;
    const clearsContent = replacesContent && (u.content == null || (Array.isArray(u.content) && u.content.length === 0));
    out[i] = { ...at,...(u.name?{name:u.name}:{}),...(data.presentation?{presentation:data.presentation}:{}), title: u.title ?? at.title, kind: u.kind ?? at.kind, status: u.status ?? at.status, raw: u.rawInput ?? at.raw,
      locationLines:u.locations?locationLines(u.locations):at.locationLines,
      where: u.locations ? u.locations.flatMap((l) => l.path ? [l.path] : []) : at.where,
      // A reported edit remains a transcript artifact when Claude replaces
      // its content with a textual execution receipt. Explicit clears remove it.
      diff: clearsContent ? null : data.diffs[0] ?? at.diff,
      diffs: clearsContent ? [] : data.diffs.length ? data.diffs : at.diffs,
      patches: u.rawOutput != null ? data.patches : at.patches,
      ...(u.kind && u.kind !== "execute" ? { commandAction: undefined } : data.commandAction ? { commandAction: data.commandAction } : {}),
      ...((replacesContent&&(at.media||data.media)||data.media?.length)?{media:data.media??[]}:{}),
      out: replacesContent || u.rawOutput != null ? data.out : at.out };
    return true;
  }
  return false;
}

/** Process before a finished turn's final answer. Keep leading user attachments and
 * an answer followed by more tool work in the main transcript. */
export function completedTurnProcess(items: readonly AcpItem[]) {
  const first = items.findIndex(item => item.who !== "resource");
  let final = items.length - 1;
  while (final > first) {
    const item = items[final];
    if (item.who === "agent" && item.text.trim()) break;
    final--;
  }
  if (first < 0 || final <= first || items.slice(final + 1).some(item => item.who === "tool")) return;
  const process = items.slice(first, final);
  if(process.some(item=>item.who==='agent'&&item.semantic!=='commentary'))return;
  if (process.some(item => item.who === "user" || item.who === "resource") || !process.some(item => item.who === "tool")) return;
  return { first, final };
}

export function turnElapsed(start?: number | null, end?: number | null) {
  return start != null && end != null && Number.isFinite(start) && Number.isFinite(end) && end >= start
    ? end - start : undefined;
}

/** Only source-labelled commentary belongs to the process. A later tool or
 * answer cannot retroactively turn already visible prose into progress. */
export function agentReplies<T extends AcpItem | { who: "sys" } | { who: "boundary"; turn?: string; missing?: boolean }>(
  items: readonly T[], awaitingReply = false,
) {
  const process = new Set<T>();
  let candidate: T | undefined;
  let latest: T | undefined;
  for (const item of items) {
    if (item.who === "agent") {
      if (!item.text.trim()) continue;
      if(item.semantic==='commentary'){process.add(item);candidate=undefined;continue;}
      candidate = item;
    } else if (item.who === "tool") {
      candidate = undefined;
    } else if (isUserMessage(item) || item.who === "sys" || (item.who === "boundary" && (item.turn || item.missing))) {
      // Native histories may start the next prompt without an explicit turn end.
      if (candidate && (isUserMessage(item) || (item.who === "boundary" && item.turn === "EndTurn"))) latest = candidate;
      candidate = undefined;
    }
  }
  // Visible public prose is never retroactively progress. For legacy streams
  // without a source phase, however, the unfinished next turn does not replace
  // the last delivered reply's marker (including after an image-only prompt).
  if (candidate && (!awaitingReply || (candidate.who === 'agent' && candidate.semantic))) latest = candidate;
  return { process, latest };
}

type ActivityItem = AcpItem | { who: "ask"; answer: string | null } | { who: "sys" };

export function groupAgentActivity(items: readonly ActivityItem[], { contiguousTools = false } = {}) {
  const groups = new Map<number, { kind: "tools" | "permissions"; indices: number[] }>();
  const owner = new Map<number, number>();
  let tools: number[] | undefined;
  let toolGroup:string|undefined;
  let permissions: number[] | undefined;
  for (const [index, item] of items.entries()) {
    if ((contiguousTools && item.who !== "tool") || isUserMessage(item) || item.who === "ask" ||
        (item.who === "agent" && item.text.trim())) tools = undefined;
    if (item.who !== "ask" || item.answer === null) permissions = undefined;
    let indices: number[];
    if (item.who === "tool") {
      const source=item.sourceTool?.summary,position=source&&(contiguousTools?source.span:source.group).position;
      const key=position?`${position.start}:${position.item}`:undefined;
      if(key!==undefined&&toolGroup!==undefined&&key!==toolGroup)tools=undefined;
      toolGroup=key;
      if (!tools) groups.set(index, { kind: "tools", indices: tools = [] });
      indices = tools;
    } else if (item.who === "ask" && item.answer !== null) {
      if (!permissions) groups.set(index, { kind: "permissions", indices: permissions = [] });
      indices = permissions;
    } else continue;
    indices.push(index);
    owner.set(index, indices[0]);
  }
  return { groups, owner };
}

export function projectAcp(updates: readonly string[]) {
  const items: AcpItem[] = [];
  let plan: { content: string; status: string }[] = [];
  for (const encoded of updates) {
    try {
      const u = JSON.parse(encoded) as AcpUpdate;
      if (!u || typeof u !== "object") continue;
      if (u.sessionUpdate === "plan" && Array.isArray(u.entries)) plan = u.entries.map((e) => ({ content: e.content ?? "", status: e.status ?? "pending" }));
      else applyAcpUpdate(items, u);
    } catch { /* An older or damaged optional display record must not lose the turn. */ }
  }
  return { items, plan };
}

/** A completed receipt may contain only tools, or only legacy stdout. */
export function hasTranscriptReply(updates: readonly string[], fallback: string) {
  const { items } = projectAcp(updates);
  return !!agentReplies(items).latest || (!!fallback.trim() && !items.some(item => item.who === "agent" && item.text.trim()));
}
