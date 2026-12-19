// A directory box that completes as it is typed in (2026-09-27).
//
// With no caller context, start at the selected machine's actual home (2026-10-18).
// Explicit paths stay intact; erasing a field does not fight the user's input.
// Focus offers the typed parent's children, with a bounded scrolling list.
//
// **Completion, not validation.** A machine that is slow, unreachable or
// refuses the listing means no suggestions and nothing else: the box
// keeps taking anything, and whether the path is real is still the
// verb's question, answered in the verb's own sentence (`DirPicker`'s
// head says why a check here would be a third opinion).
//
// **One listing per parent, per opening.** The cache lives as long as
// this component, and every dialog that draws it unmounts it on close, so
// a directory made since the last opening is listed afresh while typing
// back and forth over one parent asks once.
import {useEffect,useRef,useState,lazy,Suspense,type ComponentProps,type ReactNode} from 'react';
import {fetchLs,type DirListing} from '@/api';
import {Combobox} from '@/components/ui/combobox';
import {FieldIconButton} from '@/components/ui/input';
import {IconFiles} from '@/components/icons';
import {Spinner} from 'glisse';
import {gui} from '@/gen/catalog';
import {imeKey} from '@/lib/ime';
import {directoryPrefix,homeRelative,settledPath,splitPath} from '@/lib/path-input';
export {settledPath,splitPath} from '@/lib/path-input';
const PathLocationPicker=lazy(()=>import('@/components/PathLocationPicker'));
const SETTLE_MS=120;
type Offer = {
  /** Only the exact input this listing was filtered for can offer its rows. */
  typed: string;
  /** The typed parent these names complete, exactly as typed. */
  parent: string;
  /** The same parent as the machine spells it — for `~`, the real home. */
  real: string;
  names: string[];
  /** Which of `names` are directories (a file completes without `/`). */
  dirs: Set<string>;
  truncated: boolean;
};

export function PathField({
  machine,
  value,
  onValueChange,
  onSubmit,
  keepHome = true,
  files = false,
  placement = "below",
  menuLayout: _menuLayout = "adaptive",
  inPill = false,
  icon,
  onKeyDown,
  ...rest
}: Omit<ComponentProps<"input">, "value" | "defaultValue" | "onChange" | "onKeyDown" | "size"> & {
  /** Where the directory is; `""` is this machine, the API's spelling. */
  machine: string;
  value: string;
  onValueChange: (value: string) => void;
  /** Enter with no suggestion lit — the form's own Enter. */
  onSubmit?: () => void;
  /** Whether an accepted completion keeps a typed `~`. The wizard's
      verbs expand `~` on the machine that runs them; `ws_add` takes
      absolute paths only, so its box swaps in the home the listing
      answered with rather than handing it a `~` to refuse. */
  keepHome?: boolean;
  /** Offer files too, not only directories — the conversation's 「a file
      on this machine」 (round CHAT). A file completes without a `/`. */
  files?: boolean;
  /** Bottom-deck completion opens above the field, inside the sheet. */
  placement?: "above" | "below";
  /** @deprecated The common Glisse Combobox owns floating placement for all fields. */
  menuLayout?: "adaptive" | "overlay";
  /** The surrounding navigation capsule already supplies the material. */
  inPill?: boolean;
  icon?: ReactNode;
  onKeyDown?: ComponentProps<"input">["onKeyDown"];
}) {
  const cache=useRef(new Map<string,Promise<DirListing|null>>());
  const [offer,setOffer]=useState<Offer|null>(null),[picking,setPicking]=useState(false);
  const [home,setHome]=useState<{machine:string;path:string}|null>(null);
  const [focused,setFocused]=useState(false);
  // A queued home effect may still hold React's pre-focus state.
  const focus=useRef(false);
  const edits=useRef({machine,typed:false});
  if(edits.current.machine!==machine)edits.current={machine,typed:false};
  useEffect(()=>{
    let live=true;
    fetchLs(machine,"").then(got=>{if(live)setHome({machine,path:directoryPrefix(got.path)})},()=>{if(live&&keepHome)setHome({machine,path:"~/"})});
    return()=>{live=false};
  },[machine,keepHome]);
  useEffect(()=>{
    // A delayed home can land between focus and the first keystroke.
    // Leave the caret alone. Blur can still fill an untouched field.
    if(!focus.current&&value===""&&!edits.current.typed&&home?.machine===machine)onValueChange(home.path);
  },[focused,value,machine,home,onValueChange]);

  // A different machine is a different disk: nothing listed for the
  // last one says anything about this one.
  useEffect(() => {
    cache.current.clear();
  }, [machine]);

  useEffect(() => {
    const cut = splitPath(value);
    if (cut === null) {
      setOffer(null);
      return;
    }
    let live = true;
    const ls = (path: string) => {
      const key = `${machine}\0${path}`;
      let got = cache.current.get(key);
      if (!got) {
        // Silent on failure, by the ruling above: no suggestions is the
        // whole of what a machine that cannot answer costs.
        got = fetchLs(machine, path).catch(() => null);
        cache.current.set(key, got);
      }
      return got;
    };
    const timer = setTimeout(async () => {
      const { parent, leaf } = cut;
      let real: string;
      if (/^~[\\/]/.test(parent)) {
        // `""` is how `ls` asks for that machine's home; its answer
        // carries the real path, the only way to learn what that home
        // is called.
        const home = await ls("");
        if (!home) return live && setOffer(null);
        const under = settledPath(parent.slice(2));
        real = under === "" ? home.path : homeRelative(home.path,under);
      } else {
        real = settledPath(parent);
      }
      const got = await ls(/^~[\\/]$/.test(parent) ? "" : real);
      if (!live) return;
      if (!got) return setOffer(null);
      const low = leaf.toLowerCase();
      const names = got.entries
        .filter(
          (e) =>
            (e.dir || files) &&
            e.name !== leaf &&
            e.name.toLowerCase().startsWith(low) &&
            // Dot-named directories only when a dot was typed — a
            // shell's rule, and the one that keeps a home's forty
            // `.cache`s out of the first screen.
            (leaf.startsWith(".") || !e.name.startsWith(".")),
        )
        .map((e) => e.name);
      setOffer({ typed:value, parent, real: got.path, names, truncated:got.truncated, dirs: new Set(got.entries.filter((e) => e.dir).map((e) => e.name)) });
    }, SETTLE_MS);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [value, machine, files]);


  const fresh=offer?.typed===value?offer:null,names=fresh?.names??[];
  const take = (name: string) => {
    if (!fresh) return;
    const base =
      !keepHome && /^~[\\/]/.test(fresh.parent)
        ? directoryPrefix(fresh.real)
        : fresh.parent;
    onValueChange(fresh.dirs.has(name) ? directoryPrefix(`${base}${name}`) : `${base}${name}`);
  };


 const browser=picking?<Suspense fallback={null}><PathLocationPicker key={machine} machine={machine} path={settledPath(value)} onCancel={()=>setPicking(false)} onPick={path=>{onValueChange(path);setPicking(false);}}/></Suspense>:null;
 const trailing=!files?<FieldIconButton data-path-browse aria-label={gui.dir_picker} title={gui.dir_picker} disabled={rest.disabled||picking} onMouseDown={event=>event.preventDefault()} onClick={()=>setPicking(true)}>{picking?<Spinner size="sm"/>:<IconFiles/>}</FieldIconButton>:undefined;
 return <><Combobox {...rest} embedded={inPill} data-path-field data-path-in-pill={inPill||undefined}
  icon={icon} trailing={trailing} hideToggle={!!trailing} allowCustom keepOpen
  placeholder={rest.placeholder??gui.dir_path_hint} inputValue={value} value={null}
  items={names.map(name=>({value:name,label:name,mark:{'data-path-completion':name,'data-omni-item':name}}))} filter={()=>true} empty={null}
  listMark={{'data-path-suggestions':true}} listNote={fresh?.truncated?gui.path_results_cut:undefined} side={placement==='above'?'top':undefined}
  onFocus={event=>{focus.current=true;setFocused(true);rest.onFocus?.(event);}}
  onBlur={event=>{focus.current=false;setFocused(false);rest.onBlur?.(event);}}
  onInputValueChange={next=>{edits.current.typed=true;onValueChange(next);}}
  onItemSelect={take}
  onKeyDown={event=>{
   if(imeKey(event))return;onKeyDown?.(event);if(event.defaultPrevented)return;
   const active=document.getElementById(event.currentTarget.getAttribute('aria-activedescendant')??'')?.getAttribute('data-path-completion');
   if(event.key==='Tab'&&!event.shiftKey&&names.length){event.preventDefault();take(active??names[0]);}
   else if(event.key==='Enter'&&!active)onSubmit?.();
  }}/>{browser}</>;
}
