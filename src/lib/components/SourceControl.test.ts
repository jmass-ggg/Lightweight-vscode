import { fireEvent, render, waitFor } from '@testing-library/svelte';
import { beforeEach, expect, it, vi } from 'vitest';
import type { GitOperationResult, GitStatus } from '../types';
import SourceControl from './SourceControl.svelte';

const { apiMock } = vi.hoisted(() => ({
  apiMock: {
    gitStatus: vi.fn(),
    gitBranches: vi.fn(),
    gitStage: vi.fn(),
    gitUnstage: vi.fn(),
    gitCommit: vi.fn(),
    gitCheckoutBranch: vi.fn(),
    gitCreateBranch: vi.fn(),
    gitPush: vi.fn(),
    gitPull: vi.fn(),
    gitFetch: vi.fn(),
    gitWorkingDiff: vi.fn(),
  },
}));

vi.mock('../api', () => ({ api: apiMock }));

const cleanStatus: GitStatus = {
  repositoryRoot: '/workspace',
  branch: 'main',
  head: '0123456789012345678901234567890123456789',
  detached: false,
  upstream: 'origin/main',
  ahead: 1,
  behind: 2,
  files: [],
};

const dirtyStatus: GitStatus = {
  ...cleanStatus,
  files: [
    {
      path: 'notes with spaces.txt',
      indexStatus: '',
      worktreeStatus: '',
      untracked: true,
      conflicted: false,
    },
    {
      path: 'src/main.rs',
      indexStatus: 'M',
      worktreeStatus: ' ',
      untracked: false,
      conflicted: false,
    },
  ],
};

function operationResult(status: GitStatus = cleanStatus): GitOperationResult {
  return { message: 'Git test operation completed.', status };
}

beforeEach(() => {
  vi.clearAllMocks();
  apiMock.gitStatus.mockResolvedValue(dirtyStatus);
  apiMock.gitBranches.mockResolvedValue([
    {
      name: 'main',
      commit: cleanStatus.head!,
      upstream: 'origin/main',
      current: true,
      remote: false,
      ahead: 1,
      behind: 2,
    },
  ]);
  apiMock.gitStage.mockResolvedValue(operationResult(cleanStatus));
  apiMock.gitUnstage.mockResolvedValue(operationResult(cleanStatus));
  apiMock.gitCommit.mockResolvedValue(operationResult(cleanStatus));
  apiMock.gitCheckoutBranch.mockResolvedValue(operationResult(cleanStatus));
  apiMock.gitCreateBranch.mockResolvedValue(operationResult(cleanStatus));
  apiMock.gitPush.mockResolvedValue(operationResult(cleanStatus));
  apiMock.gitPull.mockResolvedValue(operationResult(cleanStatus));
  apiMock.gitFetch.mockResolvedValue(operationResult(cleanStatus));
  apiMock.gitWorkingDiff.mockResolvedValue('diff --git a/src/main.rs b/src/main.rs');
});

it('shows the real branch tracking counts and stages a literal path with spaces', async () => {
  const { findByText, findByRole } = render(SourceControl, {
    props: {
      workspace: {
        root: '/workspace',
        name: 'workspace',
        gitBranch: 'main',
      },
    },
  });

  expect(await findByText('1 ahead · 2 behind origin/main')).toBeTruthy();
  await fireEvent.click(await findByRole('button', { name: 'Stage notes with spaces.txt' }));
  await waitFor(() =>
    expect(apiMock.gitStage).toHaveBeenCalledWith(['notes with spaces.txt']),
  );
});

it('loads a selected file diff and opens the graph view on request', async () => {
  const onOpenGraph = vi.fn();
  const { findByRole, findByText } = render(SourceControl, {
    props: {
      workspace: {
        root: '/workspace',
        name: 'workspace',
        gitBranch: 'main',
      },
      onOpenGraph,
    },
  });

  await fireEvent.click(await findByRole('button', { name: /^M src\/main\.rs$/ }));
  expect(await findByText('diff --git a/src/main.rs b/src/main.rs')).toBeTruthy();
  await fireEvent.click(await findByRole('button', { name: 'Open Git Graph' }));
  expect(onOpenGraph).toHaveBeenCalledOnce();
});
