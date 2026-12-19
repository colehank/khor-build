import type {ReactNode} from 'react';
import type {DeviceRow} from '@/api';
import {MachineFace} from '@/components/SessionFace';
import {HeaderIdentity} from '@/components/HeaderIdentity';

/** Machine page identity, also used by tasks browsing that machine. */
export function MachineIdentity({row,children}:{row:DeviceRow;children?:ReactNode}){
 return <HeaderIdentity avatar={<MachineFace face={row.face} system={row.vitals?.vitals.system??null} size="head"/>}
  title={<span data-head-name data-machine-identity>{row.shown}</span>}>{children}</HeaderIdentity>;
}
