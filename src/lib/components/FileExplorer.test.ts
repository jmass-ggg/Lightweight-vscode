import { fireEvent, render, waitFor } from '@testing-library/svelte';
import { beforeEach, expect, it, vi } from 'vitest';
import type { DirectoryPage } from '../types';
import FileExplorer from './FileExplorer.svelte';

const { apiMock, onWorkspaceChangedMock } = vi.hoisted(() => ({
  apiMock: {
    listDirectory: vi.fn(),
  },
  onWorkspaceChangedMock: vi.fn(),
}));

vi.mock('../api', () => ({
  api: apiMock,
  onWorkspaceChanged: onWorkspaceChangedMock,
}));

beforeEach(() => {
  vi.clearAllMocks();
  onWorkspaceChangedMock.mockResolvedValue(() => {});
});

it('keeps the visible file rows mounted while refreshing an expanded directory', async () => {
  const firstEntry = {
    name: 'main.ts',
    path: '/workspace/main.ts',
    isDir: false,
    size: 12,
  };
  apiMock.listDirectory.mockResolvedValueOnce({
    entries: [firstEntry],
    nextOffset: null,
  } satisfies DirectoryPage);

  const { findByRole, getByRole } = render(FileExplorer, {
    props: {
      workspace: {
        root: '/workspace',
        name: 'workspace',
        gitBranch: null,
      },
    },
  });
  const firstRow = await findByRole('treeitem', { name: /main\.ts/ });

  let resolveRefresh!: (page: DirectoryPage) => void;
  apiMock.listDirectory.mockImplementationOnce(
    () => new Promise<DirectoryPage>((resolve) => { resolveRefresh = resolve; }),
  );
  await fireEvent.click(getByRole('button', { name: 'Refresh Explorer' }));
  await waitFor(() => expect(apiMock.listDirectory).toHaveBeenCalledTimes(2));

  expect(getByRole('treeitem', { name: /main\.ts/ })).toBe(firstRow);

  resolveRefresh({
    entries: [
      firstEntry,
      {
        name: 'readme.md',
        path: '/workspace/readme.md',
        isDir: false,
        size: 24,
      },
    ],
    nextOffset: null,
  });

  expect(await findByRole('treeitem', { name: /readme\.md/ })).not.toBeNull();
  expect(getByRole('treeitem', { name: /main\.ts/ })).toBe(firstRow);
});
