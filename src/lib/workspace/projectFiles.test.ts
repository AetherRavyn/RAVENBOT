// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import {
  onProjectFileOpen,
  PROJECT_FILE_OPEN_EVENT,
  queueProjectFileOpen,
  requestProjectFileOpen,
  searchWorkspaceFiles,
  takeProjectFileOpen,
  type ProjectFileTarget,
} from "./projectFiles";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const invokeMock = vi.mocked(invoke);
const target: ProjectFileTarget = {
  projectId: "office-1",
  projectName: "Acme",
  root: "/projects/acme",
  relativePath: "src/main.rs",
  name: "main.rs",
  sizeBytes: 42,
  isBinary: false,
};

beforeEach(() => {
  invokeMock.mockReset();
  takeProjectFileOpen();
});

afterEach(() => {
  takeProjectFileOpen();
});

describe("project file search", () => {
  it("passes the query and limit to the bounded backend search", async () => {
    invokeMock.mockResolvedValue({
      items: [],
      truncated: false,
      searchedRoots: 2,
      visitedEntries: 100,
    });
    const result = await searchWorkspaceFiles("main", 20);
    expect(invokeMock).toHaveBeenCalledWith("search_workspace_files", {
      query: "main",
      limit: 20,
    });
    expect(result.searchedRoots).toBe(2);
    expect(result.visitedEntries).toBe(100);
  });

  it("keeps a pending target across a view mount and emits it live", () => {
    const seen: ProjectFileTarget[] = [];
    const unlisten = onProjectFileOpen((item) => seen.push(item));
    queueProjectFileOpen(target);
    expect(takeProjectFileOpen()).toEqual(target);
    expect(takeProjectFileOpen()).toBeNull();

    requestProjectFileOpen(target);
    expect(seen).toEqual([target]);
    unlisten();
  });
});
