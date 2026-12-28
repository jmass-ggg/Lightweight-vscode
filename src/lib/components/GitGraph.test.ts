import { fireEvent, render, waitFor } from '@testing-library/svelte';
import { beforeEach, expect, it, vi } from 'vitest';
import type { GitLogPage, GitStatus } from '../types';
import GitGraph from './GitGraph.svelte';

const { apiMock } = vi.hoisted(() => ({
  apiMock: {
    gitStatus: vi.fn(),
    gitBranches: vi.fn(),
    gitTags: vi.fn(),
    gitLogPage: vi.fn(),
    gitChangedFiles: vi.fn(),
    gitCommitDiff: vi.fn(),
  },
}));

vi.mock('../api', () => ({ api: apiMock }));

const mergeHash = 'abcdef0123456789abcdef0123456789abcdef01';
const status: GitStatus = {
  repositoryRoot: '/workspace',
  branch: 'main',
  head: mergeHash,
  detached: false,
  upstream: 'origin/main',
  ahead: 2,
  behind: 1,
  files: [],
};

const page: GitLogPage = {
  commits: [
    {
      hash: mergeHash,
      parents: [
        '1111111111111111111111111111111111111111',
        '2222222222222222222222222222222222222222',
      ],
      author: 'Alice',
      email: 'alice@example.test',
      timestamp: '2026-12-23T08:00:00Z',
      message: 'Merge feature branch',
      references: ['HEAD → main', 'tag: v1'],
      head: true,
      unpushed: true,
    },
    {
      hash: '1111111111111111111111111111111111111111',
      parents: [],
      author: 'Bob',
      email: 'bob@example.test',
      timestamp: '2026-12-22T08:00:00Z',
      message: 'Mainline change',
      references: ['origin/main'],
      head: false,
      unpushed: false,
    },
  ],
  hasMore: false,
  nextOffset: 2,
};

beforeEach(() => {
  vi.clearAllMocks();
  apiMock.gitStatus.mockResolvedValue(status);
  apiMock.gitBranches.mockResolvedValue([
    {
      name: 'main',
      commit: mergeHash,
      upstream: 'origin/main',
      current: true,
      remote: false,
      ahead: 2,
      behind: 1,
    },
    {
      name: 'origin/main',
      commit: '1111111111111111111111111111111111111111',
      upstream: null,
      current: false,
      remote: true,
      ahead: 0,
      behind: 0,
    },
  ]);
  apiMock.gitTags.mockResolvedValue([
    { name: 'v1', commit: mergeHash },
  ]);
  apiMock.gitLogPage.mockResolvedValue(page);
  apiMock.gitChangedFiles.mockResolvedValue([
    { path: 'src/feature.ts', status: 'M' },
  ]);
  apiMock.gitCommitDiff.mockResolvedValue(
    'diff --git a/src/feature.ts b/src/feature.ts\n+const answer = 42;',
  );
});

it('shows HEAD, merge parents, branch and tag refs, then loads the selected commit diff', async () => {
  const { findAllByText, findByRole, findByText, getByText } = render(GitGraph, {
    props: {
      workspace: {
        root: '/workspace',
        name: 'workspace',
        gitBranch: 'main',
      },
    },
  });

  const commit = await findByRole('button', {
    name: /Merge feature branch, Alice, abcdef0123, merge commit/,
  });
  expect(getByText('main')).toBeTruthy();
  expect((await findAllByText('origin/main')).length).toBeGreaterThan(0);
  expect(getByText('◆ v1')).toBeTruthy();
  expect(getByText('2 ↑ · 1 ↓')).toBeTruthy();

  await fireEvent.click(commit);
  expect((await findAllByText('src/feature.ts')).length).toBeGreaterThan(0);
  await waitFor(() => expect(apiMock.gitCommitDiff).toHaveBeenCalledWith(mergeHash, 'src/feature.ts'));
  expect(await findByText('+const answer = 42;')).toBeTruthy();
  expect(getByText('22222222')).toBeTruthy();
});
