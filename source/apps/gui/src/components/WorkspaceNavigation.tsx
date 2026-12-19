import { SegmentedControl } from '@/components/ui/segmented-control';
import { IconBranch, IconFileTray, IconHistory, IconSessions } from '@/components/icons';
import { gui } from '@/gen/catalog';
import type { WorkspaceSidebarView } from '@/views/workspace/workspace-memory';
import '@/styles/workspace-navigation.css';

import type { ReactNode } from "react";

export function WorkspaceNavigation({branch,repo,view,onView,withSessions=false,seat='workspace',branchPicker}:{
  branchPicker?:ReactNode;
  branch:string;repo:boolean;view:WorkspaceSidebarView;onView:(view:WorkspaceSidebarView)=>void;withSessions?:boolean;seat?:'workspace'|'session';
}) {
  if(!repo&&!withSessions)return null;
  return <div data-workspace-navigation data-seat={seat} data-view={view} data-repository={repo||undefined} data-with-sessions={withSessions || undefined} className="min-h-12 pb-1.5">
    {!branchPicker&&<span data-workspace-branch-icon aria-hidden>{repo&&<IconBranch/>}</span>}
    <div data-workspace-branch>{branchPicker ?? <span title={branch}>{branch}</span>}</div>
    <SegmentedControl<WorkspaceSidebarView> label={gui.workspaces_tab} value={view} onChange={onView} appearance="glass"
      mark={{'data-workspace-destinations':true}} options={[
        {key:'files',label:gui.workspace_tree,icon:<IconFileTray/>,mark:{'data-workspace-view':'files'}},
        ...(repo?[{key:'history' as const,label:gui.commit_history,icon:<IconHistory/>,mark:{'data-workspace-view':'history'}}]:[]),
        ...(withSessions?[{key:'sessions' as const,label:gui.workspace_sessions,icon:<IconSessions/>,mark:{'data-workspace-view':'sessions'}}]:[]),
      ]}/>
  </div>;
}
