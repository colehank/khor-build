import {useLayoutEffect, useRef, useState, type RefObject} from 'react';
import {completeAgentCommand, matchingAgentCommands, type AgentCommand} from '@/lib/agent-commands';
import {browseFileMention, fileMention, parentFileMention, type FileMentionChoice} from '@/lib/file-mentions';
import type {ComposerInputHandle,ComposerSelection} from '@/components/ComposerInput';
import {includesAttachment, pathAttachment, type Attachment} from '@/lib/term-attachments';
import {useFileMention} from '@/hooks/use-file-mention';
import {directoryPrefix} from '@/lib/path-input';
import type {PendingFile} from '@/lib/composer-files';

export type ComposerCompletion = AgentCommand | FileMentionChoice;
type FileReferences = {machine: string; root: string; from: string | null; shown: string; selected: Attachment[];fileFor:(entry:Attachment)=>PendingFile|undefined; onChoose: (entry: Attachment, replaced: Attachment[]) => PendingFile|undefined;onRemove:(entry:Attachment)=>void};

/** Selection and dismissal belong to this editor; the adapter owns the candidate names. */
export function useAgentCommandCompletion({scope, commands, text, onChange, input, enabled = true, references}: {
  scope: string; commands: AgentCommand[]; text: string; onChange: (text: string) => void;
  input: RefObject<ComposerInputHandle | null>; enabled?: boolean;
  /** Khor fallback only; a native adapter reference source must own @ first. */
  references?: FileReferences;
}) {
  type Selection = {scope: string; text: string; start: number; end: number};
  const [selection, setSelection] = useState<Selection | null>(null);
  const lastSelection = useRef<Selection | null>(null);
  const pendingSelection = useRef<Selection | null>(null);
  const [focused, setFocused] = useState(false);
  const [preview,setPreview]=useState<{scope:string;source:Attachment}|null>(null);
  const [dismissed, setDismissed] = useState<string | null>(null);
  const start = selection?.scope === scope && selection.text === text ? selection.start : text.length;
  const end = selection?.scope === scope && selection.text === text ? selection.end : start;
  const key = JSON.stringify([scope, text, start, end]);
  const previewing=preview?.scope===scope;
  const available = enabled && (focused||previewing) && dismissed !== key;
  const mention = available && references ? fileMention(text, start, end) : null;
  const files = useFileMention(scope, references?.machine ?? '', references?.root ?? '', mention?.query ?? null);
  const choices: ComposerCompletion[] = mention ? files.choices : available ? matchingAgentCommands(commands, text, start, end) : [];
  const remember = (next: Selection) => {
    const last = lastSelection.current;
    if (last?.scope === next.scope && last.text === next.text && last.start === next.start && last.end === next.end) return false;
    lastSelection.current = next; setSelection(next); setDismissed(null); return true;
  };
  const track = (field: ComposerSelection) => {
    return remember({scope, text: field.value, start: field.selectionStart, end: field.selectionEnd});
  };
  useLayoutEffect(() => {
    const next = pendingSelection.current, field = input.current;
    if (!next) return;
    if (next.scope !== scope) {pendingSelection.current = null;return;}
    if (!field || text !== next.text || field.value !== next.text) return;
    pendingSelection.current = null;
    field.focus({preventScroll: true});
    field.setSelectionRange(next.start, next.end);
  }, [scope, text, input, start, end,previewing]);
  const edit = (next: {text: string; cursor: number}) => {
    const selected = {scope, text: next.text, start: next.cursor, end: next.cursor};
    pendingSelection.current = selected;
    if(input.current)input.current.replaceText(next.text,next.cursor);else onChange(next.text);
    remember(selected);
  };
  const choose = (name: string) => {
    const choice = choices.find(command => command.name === name);
    if (!choice) return;
    const isFile = 'kind' in choice && choice.kind === 'file';
    if (isFile && references && mention) {
      const entry = pathAttachment(choice.name, references.from, references.shown, choice.dir, choice.dir ? null : choice.size);
      if(references.selected.some(parent=>parent.key!==entry.key&&includesAttachment(parent,entry)))return;
      const file=references.fileFor(entry)??references.onChoose(entry,references.selected.filter(child => includesAttachment(entry,child)));
      if(file)input.current?.insertReference(file,mention.from,mention.to);return;
    }
    const next = completeAgentCommand(text, name, start, end);
    if (!next) return;
    edit(next);
  };
  const sourceOf=(name:string)=>{
    const choice=choices.find(choice=>choice.name===name);
    return choice&&'kind'in choice&&references?pathAttachment(choice.name,references.from,references.shown,choice.dir,choice.dir?null:choice.size):null;
  };
  const fileState=(name:string)=>{
    const source=sourceOf(name),parent=source?references?.selected.find(parent=>parent.key===source.key||includesAttachment(parent,source)):null;
    return {selected:!!parent,disabled:!!parent&&parent.key!==source?.key};
  };
  const toggleFile=(name:string)=>{
    const source=sourceOf(name);if(!source||fileState(name).disabled)return;
    if(references?.selected.some(entry=>entry.key===source.key))references.onRemove(source);else choose(name);
  };
  const enter = (name: string) => {
    const choice = choices.find(choice => choice.name === name);
    if (!mention || !choice || !('kind' in choice) || !choice.dir) return false;
    const query = choice.label + directoryPrefix(choice.name).slice(choice.name.length);
    const next = browseFileMention(text, query, start, end);
    if (!next) return false;
    edit(next); return true;
  };
  const location = files.state?.status === 'ready' ? files.state.location : mention && !/[\\/]/.test(mention.query) ? references?.root || null : null;
  const parentQuery = mention ? parentFileMention(mention.query, location) : null;
  const up = () => {
    if (parentQuery === null) return false;
    const next = browseFileMention(text, parentQuery, start, end);
    if (!next) return false;
    edit(next); return true;
  };
  const tab = (name: string | undefined, backwards: boolean) => {
    if (!available) return false;
    if (backwards) return mention ? up() : false;
    if (!name || !choices.some(choice => choice.name === name)) return false;
    if (enter(name)) return true;
    choose(name); return true;
  };
  return {choices, files: mention ? files.state : null, open: choices.length > 0 || mention !== null, choose, track,
    fileState,toggleFile,preview:previewing?preview.source:null,previewSource:(source:Attachment)=>setPreview({scope,source}),previewFile:(name:string)=>{const source=sourceOf(name);if(source)setPreview({scope,source});},closePreview:()=>{
      pendingSelection.current={scope,text,start,end};setPreview(null);setFocused(true);
    },
    enter, up, tab, canGoUp: parentQuery !== null,
    focus: () => setFocused(true), blur: () => setFocused(false), dismiss: () => setDismissed(key)};
}
