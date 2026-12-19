import { useEffect, useRef, useState } from "react";
import { type DeviceRow } from "@/api";
import { sessionMark } from "@/components/BrandIcons";
import { ImportCalm, ImportMachinePicker, ImportResult, ImportSearch, importMachineInScope, toggleImportMachine } from "@/components/ImportPicker";
import { RegionState } from "@/components/RegionState";
import { Button } from "@/components/ui/button";
import { DialogBody, TaskActions } from "@/components/ui/dialog";
import { gui } from "@/gen/catalog";
import { imeKey } from "@/lib/ime";
import {subscriptionMachines,useSubscriptionDiscovery,subscriptionKey,type DiscoveredSubscription} from "@/hooks/use-subscription-discovery";

/** The same search → machine filter → select-before-saving flow as session import. */
export function SubscriptionImport({ devices, registered, onSelect, onCancel, machine, provider, actions=true }: {
  devices: DeviceRow[];
  registered: string[];
  onSelect: (row: DiscoveredSubscription) => void;
  onCancel: () => void;
  machine?:string;
  provider?:string;
  actions?:boolean;
}) {
  const machines=subscriptionMachines(devices).filter(device=>!machine||device.id===machine);
  const {rows:discovered,pending,failed,refresh,ready}=useSubscriptionDiscovery(machines);
  const [q, setQ] = useState("");
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [active, setActive] = useState(0);
  const list = useRef<HTMLDivElement>(null);


  const words = q.toLocaleLowerCase().trim().split(/\s+/).filter(Boolean);
  const rows=discovered.filter(row=>importMachineInScope(row.device.id,picked,row.device))
    .filter(row=>(!provider||row.provider===provider)&&(machine||row.account===null||!registered.includes(row.account)));
  const shown = rows.filter((r) => words.every((word) =>
    [r.vendor, r.provider, r.device.shown, r.device.name].some((text) => text.toLocaleLowerCase().includes(word))));


  useEffect(() => setActive(0), [q, picked]);
  useEffect(() => {
    list.current?.querySelector<HTMLElement>("[data-active]")?.scrollIntoView({ block: "nearest" });
  }, [active]);

  const go = (row: DiscoveredSubscription) => {
    if (ready(row.device.id)) onSelect(row);
  };

  return <>
    <DialogBody data-subscription-body>
      {!machine && <ImportSearch label={gui.subscriptions_search} value={q} onChange={setQ} onKeyDown={(e) => {
        if (imeKey(e)) return;
        if (e.key === "ArrowDown") { e.preventDefault(); setActive((i) => Math.max(0, Math.min(shown.length - 1, i + 1))); }
        else if (e.key === "ArrowUp") { e.preventDefault(); setActive((i) => Math.max(0, i - 1)); }
        else if (e.key === "Enter" && shown[active]) { e.preventDefault(); go(shown[active]); }
      }} />}
      {!machine && machines.length > 0 && <div data-subscription-machines className="flex-none">
        <ImportMachinePicker machines={machines.map((device) => ({ id: device.id, name: device.shown, device }))}
          picked={picked} onPick={(id) => setPicked((held) => toggleImportMachine(held, id))} />
      </div>}
      <div ref={list} data-subscription-choices className="-mx-in flex min-w-0 flex-none flex-col px-in" aria-busy={pending || undefined}>
        {shown.map((row, index) => {
          const Glyph = sessionMark("agent", row.provider);
          return <ImportResult key={subscriptionKey(row)} data-subscription-machine={row.device.id} data-subscription-provider={row.provider}
            glyph={<Glyph className="size-5" />} title={row.vendor} detail={row.account && (machine || registered.includes(row.account)) ? gui.account_registered : row.device.shown}
            active={q !== "" && index === active} disabled={!ready(row.device.id)} onClick={() => go(row)} />;
        })}
        {shown.length === 0 && (pending ? <RegionState state="loading-never" /> : failed.length === 0 &&
          <ImportCalm sentence={machines.length === 0 ? gui.subscriptions_no_computers : q ? gui.no_matches : gui.subscriptions_empty} mark={{ "data-subscription-empty": "" }} />)}
      </div>
      {failed.map(({device:d,error}) => <div key={d.id} data-subscription-status={d.id} className="flex-none [&>[data-empty-state]]:h-auto [&>[data-empty-state]]:p-3">
        <RegionState state="error" message={`${d.shown} · ${error}`}
          onRetry={d.paused ? undefined : refresh} />
      </div>)}
      {rows.length > 0 && <p className="flex-none text-caption text-muted-foreground">{gui.subscriptions_note}</p>}
    </DialogBody>
    {actions && <TaskActions close={<Button data-dialog-cancel onClick={onCancel}>{gui.close}</Button>}/>}
  </>;
}
