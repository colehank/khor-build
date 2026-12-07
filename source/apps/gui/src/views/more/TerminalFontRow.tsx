import {useRef,useState} from "react";
import {IconChevronDown,IconChevronUp,IconClose} from "@/components/icons";
import {ActionMenu,type ActionMenuItem} from "@/components/ui/action-menu";
import {FONT_MAX_MB,addFontFile,fontsHere,removeFont,setTermFont,stackOf,useTermFont} from "@/lib/term-font";
import {gui} from "@/gen/catalog";
const ROW="flex items-center gap-row px-row py-in";

export function TerminalFontRow() {
  const f=useTermFont();
  const [here]=useState(()=>fontsHere());
  const [refused,setRefused]=useState<string|null>(null);
  const [open,setOpen]=useState(false);
  const picker=useRef<HTMLInputElement>(null);
  const name=f.choice||gui.term_font_system;
  const pick = (file: File | undefined) => {
    if (!file) return;
    setRefused(null);
    void addFontFile(file).then((why) => {
      if (why === "too-big") setRefused(gui.term_font_too_big(FONT_MAX_MB));
      else if (why === "bad") setRefused(gui.term_font_bad(file.name));
    });
  };
  const item=(family:string,label:string):ActionMenuItem=>({
    label:<span className="min-w-0 flex-1 truncate" style={{fontFamily:stackOf(family)}}>{label}</span>,
    checked:f.choice===family,role:'menuitemradio',mark:{'data-term-font-option':family||'system','data-on':f.choice===family||undefined},onSelect:()=>setTermFont(family),
  });
  return <>
        <div data-setting-row="popup" data-setting-row-name="term-font" className={ROW}>
          <span className="min-w-0 flex-1 text-body">{gui.term_font}</span>
          <ActionMenu label={gui.term_font} open={open} onOpenChange={setOpen} trigger={<button
                type="button"
                data-term-font
                aria-label={`${gui.term_font}: ${name}`}
                className="-mr-xxs flex h-ctl-md min-w-0 items-center gap-in rounded-sm pr-xxs pl-in text-body hover:bg-fill"
              >
                <span className="min-w-0 truncate">{name}</span>
                <span
                  data-setting-trail
                  className="flex h-4.5 w-4 flex-none flex-col items-center justify-center rounded-xs bg-fill-strong text-muted-foreground"
                >
                  <IconChevronUp centred className="-mb-(--chevron-pair) size-2.5" />
                  <IconChevronDown centred className="size-2.5" />
                </span>
              </button>} contentProps={{'data-term-font-menu':true}}
            items={[item('',gui.term_font_system),...here.map(name=>item(name,name))]}
            footer={<>
              {!!f.added.length&&<div className="border-t border-border pt-xxs"><div className="px-row py-xxs text-caption text-muted-foreground">{gui.term_font_added}</div>
                {f.added.map(font=><div key={font.family} className="flex items-center gap-in px-row">
                  <button type="button" role="menuitemradio" aria-checked={f.choice===font.family} data-term-font-option={font.family} className="min-h-menu-item min-w-0 flex-1 text-start" style={{fontFamily:stackOf(font.family)}} onClick={()=>{setTermFont(font.family);setOpen(false);}}>{font.family}</button>
                  <button type="button" data-term-font-remove={font.family} aria-label={`${gui.remove} ${font.family}`} title={gui.remove} onClick={()=>void removeFont(font.family)} className="grid size-6 flex-none place-items-center rounded-full text-muted-foreground hover:bg-fill-strong"><IconClose className="size-3.5"/></button>
                </div>)}
              </div>}
              <button type="button" data-term-font-add className="flex min-h-menu-item w-full items-center border-t border-border px-row text-start" onClick={()=>{setOpen(false);picker.current?.click();}}>{gui.term_font_add}</button>
            </>}/>

          <input
            ref={picker}
            type="file"
            hidden
            accept=".ttf,.otf,.woff,.woff2"
            onChange={(e) => {
              pick(e.target.files?.[0]);
              e.target.value = "";
            }}
          />
        </div>
        {refused && (
          <div data-term-font-refused className="px-row text-callout text-destructive">
            {refused}
          </div>
        )}
  </>;
}
