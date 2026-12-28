import { cleanup, fireEvent, render, waitFor } from '@testing-library/svelte';
import { afterEach, expect, it, vi } from 'vitest';
import GitHubPanel from './GitHubPanel.svelte';

const { apiMock } = vi.hoisted(() => ({
  apiMock: {
    githubAccounts: vi.fn(),
    githubRepositories: vi.fn(),
    githubPullRequests: vi.fn(),
    githubPullDetails: vi.fn(),
    githubAssignedIssues: vi.fn(),
    githubReplyToReviewComment: vi.fn(),
  },
}));

vi.mock('../api', () => ({ api: apiMock }));

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

it('offers GitHub CLI browser sign-in when no saved accounts are available', async () => {
  apiMock.githubAccounts.mockResolvedValue([]);
  const onSignIn = vi.fn();
  const onOpenTerminal = vi.fn();
  const { findByRole } = render(GitHubPanel, {
    props: { onSignIn, onOpenTerminal },
  });

  await fireEvent.click(await findByRole('button', { name: 'Sign in with GitHub' }));

  expect(onOpenTerminal).toHaveBeenCalledOnce();
  expect(onSignIn).toHaveBeenCalledOnce();
});

it('shows PR checks and review threads, and only posts a reply after explicit submit', async () => {
  const pull = {
    number: 7,
    title: 'Fix editor lag',
    body: 'Keep the editor responsive.',
    state: 'open',
    htmlUrl: 'https://github.com/acme/editor/pull/7',
    createdAt: '2026-12-01T10:00:00Z',
    updatedAt: '2026-12-02T10:00:00Z',
    mergedAt: '',
    draft: false,
    mergeable: true,
    mergeableState: 'clean',
    headRef: 'fix/editor-lag',
    headSha: 'abc123',
    headRepo: 'acme/editor',
    baseRef: 'main',
    author: 'dev',
    requestedReviewers: [],
    assignees: [],
    labels: [],
    reviewCommentCount: 1,
  };
  apiMock.githubAccounts.mockResolvedValue([
    { login: 'dev', hostname: 'github.com', active: true },
  ]);
  apiMock.githubRepositories.mockResolvedValue([
    {
      fullName: 'acme/editor',
      name: 'editor',
      owner: 'acme',
      description: 'A small editor.',
      htmlUrl: 'https://github.com/acme/editor',
      isPrivate: false,
      defaultBranch: 'main',
      updatedAt: '2026-12-02T10:00:00Z',
    },
  ]);
  apiMock.githubPullRequests.mockResolvedValue([pull]);
  apiMock.githubAssignedIssues.mockResolvedValue([]);
  apiMock.githubPullDetails.mockResolvedValue({
    reviews: [
      {
        id: 11,
        user: 'reviewer',
        state: 'CHANGES_REQUESTED',
        body: 'Please handle the stale response.',
        submittedAt: '2026-12-02T10:00:00Z',
        htmlUrl: 'https://github.com/acme/editor/pull/7#review-11',
      },
    ],
    comments: [],
    checks: [
      {
        id: 22,
        name: 'tests',
        status: 'completed',
        conclusion: 'success',
        htmlUrl: 'https://github.com/acme/editor/actions/runs/22',
        startedAt: '2026-12-02T09:00:00Z',
        completedAt: '2026-12-02T09:01:00Z',
      },
    ],
    linkedItems: [],
    reviewThreads: [
      {
        id: 'thread-1',
        isResolved: false,
        isOutdated: false,
        path: 'src/main.cpp',
        line: 3,
        originalLine: 3,
        comments: {
          nodes: [
            {
              databaseId: 33,
              body: 'This response can be stale.',
              createdAt: '2026-12-02T09:30:00Z',
              url: 'https://github.com/acme/editor/pull/7#discussion_r33',
              author: { login: 'reviewer' },
              replyTo: null,
            },
          ],
        },
      },
    ],
    reviewThreadsHasMore: false,
    reviewThreadsCursor: null,
  });
  apiMock.githubReplyToReviewComment.mockResolvedValue(undefined);
  const onNavigateFile = vi.fn();
  const { findByText, findByRole, findAllByRole, getByLabelText, getByRole } = render(
    GitHubPanel,
    { props: { onNavigateFile } },
  );

  await findByText('CI checks');
  expect(await findByText('Fix editor lag')).toBeTruthy();
  expect(await findByText('CHANGES_REQUESTED')).toBeTruthy();
  expect(await findByText('Unresolved')).toBeTruthy();
  expect(await findByText('failure', { exact: true }).catch(() => null)).toBeNull();

  await fireEvent.click(await findByRole('button', { name: 'src/main.cpp:3' }));
  expect(onNavigateFile).toHaveBeenCalledWith('src/main.cpp', 3);

  await fireEvent.click((await findAllByRole('button', { name: 'Reply' }))[0]);
  await fireEvent.input(getByLabelText('Review reply'), {
    target: { value: 'I will fix this.' },
  });
  expect(apiMock.githubReplyToReviewComment).not.toHaveBeenCalled();
  await fireEvent.click(getByRole('button', { name: 'Send reply' }));
  await waitFor(() =>
    expect(apiMock.githubReplyToReviewComment).toHaveBeenCalledWith(
      'dev',
      'acme',
      'editor',
      7,
      33,
      'I will fix this.',
    ),
  );
});
