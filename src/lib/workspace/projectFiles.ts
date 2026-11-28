/**
 * Project-file search and open hand-off.
 *
 * The backend owns the roots and the bounded walk. This module is the small
 * bridge between the command palette and the Projects view: it types the IPC
 * result, carries one pending open across a view mount, and dispatches an event
 * when Projects is already mounted.
 */
import { invoke } from "@tauri-apps/api/core";

export interface WorkspaceFileHit {
  projectId: string;
  projectName: string;
  projectKind: string;
  root: string;
  relativePath: string;
  name: string;
  sizeBytes: number;
  isBinary: boolean;
}

export interface WorkspaceFileSearch {
  items: WorkspaceFileHit[];
  truncated: boolean;
  searchedRoots: number;
  visitedEntries: number;
}

export type ProjectFileTarget = Pick<
  WorkspaceFileHit,
  "projectId" | "projectName" | "root" | "relativePath" | "name" | "sizeBytes" | "isBinary"
>;

export const PROJECT_FILE_OPEN_EVENT = "project-file-open";

let pending: ProjectFileTarget | null = null;

export async function searchWorkspaceFiles(
  query: string,
  limit = 50,
): Promise<WorkspaceFileSearch> {
  const result = await invoke<WorkspaceFileSearch>("search_workspace_files", {
    query,
    limit,
  });
  return {
    items: Array.isArray(result?.items) ? result.items : [],
    truncated: Boolean(result?.truncated),
    searchedRoots: Number(result?.searchedRoots) || 0,
    visitedEntries: Number(result?.visitedEntries) || 0,
  };
}

/** Queue a target without firing the event; used while a view is mounting. */
export function queueProjectFileOpen(target: ProjectFileTarget): void {
  pending = target;
}

export function takeProjectFileOpen(): ProjectFileTarget | null {
  const target = pending;
  pending = null;
  return target;
}

/** Request an open from the palette. Safe before Projects has mounted. */
export function requestProjectFileOpen(target: ProjectFileTarget): void {
  queueProjectFileOpen(target);
  if (typeof window !== "undefined") {
    window.dispatchEvent(new CustomEvent(PROJECT_FILE_OPEN_EVENT, { detail: target }));
  }
}

export function onProjectFileOpen(
  callback: (target: ProjectFileTarget) => void,
): () => void {
  if (typeof window === "undefined") return () => {};
  const handler = (event: Event) => {
    const target = (event as CustomEvent<ProjectFileTarget>).detail;
    if (!target?.projectId || !target.relativePath) return;
    callback(target);
  };
  window.addEventListener(PROJECT_FILE_OPEN_EVENT, handler);
  return () => window.removeEventListener(PROJECT_FILE_OPEN_EVENT, handler);
}
