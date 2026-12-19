import type {HTMLAttributes,ReactNode} from 'react';
import {FaceMark} from '@/components/FaceMark';
import {IconDevices,IconSessions,IconQuota,IconFiles,IconBrowser,IconBranch,IconMore,IconAppearance,IconNetwork,IconShield,IconStore,IconPulse,IconInfo} from '@/components/icons';
import type {Avatar} from '@/gen/bindings/Avatar';

const marks={devices:IconDevices,sessions:IconSessions,quota:IconQuota,workspaces:IconFiles,browser:IconBrowser,branch:IconBranch,
 settings:IconMore,appearance:IconAppearance,connection:IconNetwork,security:IconShield,store:IconStore,doctor:IconPulse,about:IconInfo};
export type HeaderKind=keyof typeof marks;
export function HeaderTypeAvatar({kind,face=null}:{kind:HeaderKind;face?:Avatar|null}){
 const Mark=marks[kind];
 return <FaceMark face={{machine:face}} mark={{key:kind,glyph:className=><Mark className={className}/>}} size="head"/>;
}
/** Page, machine and session identities share the same scale-aware title. */
export function HeaderTitle({children,...props}:HTMLAttributes<HTMLSpanElement>){
 return <span {...props} data-compact-title className="min-w-0 truncate text-headline font-title">{children}</span>;
}
export function HeaderIdentity({avatar,title,children}:{avatar:ReactNode;title:ReactNode;children?:ReactNode}){
 return <>{avatar}<span data-header-identity className="flex min-w-0 flex-1 flex-col"><HeaderTitle>{title}</HeaderTitle>{children}</span></>;
}
