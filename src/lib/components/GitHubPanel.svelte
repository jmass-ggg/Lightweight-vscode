<script lang="ts">
  import { onMount } from 'svelte';
  import { api } from '../api';
  import type {
    GitHubAccount,
    GitHubAssignedIssue,
    GitHubPullDetails,
    GitHubPullRequest,
    GitHubRepository,
    GitStatus,
    WorkspaceInfo,
  } from '../types';

  let {
    workspace = null,
    gitStatus = null,
    onSignIn = () => {},
    onNavigateFile = () => {},
    onOpenTerminal = () => {},
    onClose = () => {},
    onError = () => {},
  }: {
    workspace?: WorkspaceInfo | null;
    gitStatus?: GitStatus | null;
    onSignIn?: () => void | Promise<void>;
    onNavigateFile?: (path: string, line: number, column?: number) => void | Promise<void>;
    onOpenTerminal?: () => void;
    onClose?: () => void;
    onError?: (message: string) => void;
  } = $props();

  let accounts = $state<GitHubAccount[]>([]);
  let selectedAccount = $state('');
  let repositories = $state<GitHubRepository[]>([]);
  let selectedRepositoryName = $state('');
  let pullRequests = $state<GitHubPullRequest[]>([]);
  let selectedPull = $state<GitHubPullRequest | null>(null);
  let details = $state<GitHubPullDetails | null>(null);
  let assignedIssues = $state<GitHubAssignedIssue[]>([]);
  let pullState = $state<'open' | 'closed' | 'all'>('open');
  let replyCommentId = $state<number | null>(null);
  let replyBody = $state('');
  let loadingAccounts = $state(false);
  let loadingRepositories = $state(false);
  let loadingPulls = $state(false);
  let loadingDetails = $state(false);
  let sendingReply = $state(false);
  let error = $state('');
  let accountRequest = 0;
  let repositoryRequest = 0;
  let pullRequest = 0;
  let detailsRequest = 0;

  let selectedRepository = $derived(
    repositories.find((repository) => repository.fullName === selectedRepositoryName) || null,
  );
  let lifecycleStage = $derived.by(() => {
    const files = gitStatus?.files ?? [];
    const workingChanges = files.some(
      (file) => file.untracked || file.worktreeStatus.trim() !== '',
    );
    const stagedChanges = files.some((file) => file.indexStatus.trim() !== '');
    let stage = -1;

    if (workingChanges) stage = 0;
    else if (stagedChanges) stage = 1;
    else if (gitStatus?.ahead) stage = 2;
    else if (gitStatus?.upstream && gitStatus.head) stage = 3;
    else if (gitStatus?.head) stage = 2;
    if (selectedPull) stage = Math.max(stage, 4);
    if (details?.checks.length) stage = Math.max(stage, 5);
    if (details?.reviews.length || details?.reviewThreads.length) stage = Math.max(stage, 6);

    const latestReviewByUser = new Map<string, string>();
    for (const review of [...(details?.reviews ?? [])].sort((left, right) =>
      left.submittedAt.localeCompare(right.submittedAt),
    )) {
      latestReviewByUser.set(review.user, review.state.toUpperCase());
    }
    const hasRequestedChanges = [...latestReviewByUser.values()].includes('CHANGES_REQUESTED');
    const hasApproval = [...latestReviewByUser.values()].includes('APPROVED');
    if (hasApproval && !hasRequestedChanges) stage = Math.max(stage, 7);
    if (selectedPull?.mergedAt) stage = 8;
    return stage;
  });
  let hasFailedChecks = $derived(
    details?.checks.some(
      (check) =>
        check.status === 'completed' &&
        ['failure', 'cancelled', 'timed_out', 'action_required', 'startup_failure'].includes(
          check.conclusion.toLowerCase(),
        ),
    ) ?? false,
  );
  let hasConflicts = $derived(
    gitStatus?.files.some((file) => file.conflicted) === true ||
      selectedPull?.mergeable === false ||
      selectedPull?.mergeableState === 'dirty',
  );
  let latestReviewStates = $derived.by(() => {
    const states = new Map<string, string>();
    for (const review of [...(details?.reviews ?? [])].sort((left, right) =>
      left.submittedAt.localeCompare(right.submittedAt),
    )) {
      states.set(review.user, review.state.toUpperCase());
    }
    return [...states.entries()];
  });

  const lifecycleLabels = [
    'Local changes',
    'Staging',
    'Commit',
    'Push',
    'Pull request',
    'CI checks',
    'Review',
    'Approval',
    'Merge',
  ];

  onMount(() => {
    void refreshAccounts();
  });

  async function refreshAccounts() {
    const request = ++accountRequest;
    loadingAccounts = true;
    error = '';
    try {
      const nextAccounts = await api.githubAccounts();
      if (request !== accountRequest) return;
      accounts = nextAccounts;
      const nextAccount =
        nextAccounts.find((account) => account.login === selectedAccount)?.login ||
        nextAccounts.find((account) => account.active)?.login ||
        nextAccounts[0]?.login ||
        '';
      selectedAccount = nextAccount;
      if (nextAccount) {
        await refreshRepositories(nextAccount);
      } else {
        repositories = [];
        selectedRepositoryName = '';
        pullRequests = [];
        assignedIssues = [];
        selectedPull = null;
        details = null;
      }
    } catch (cause) {
      if (request === accountRequest) {
        error = cause instanceof Error ? cause.message : 'Could not read GitHub accounts.';
      }
    } finally {
      if (request === accountRequest) loadingAccounts = false;
    }
  }

  async function refreshRepositories(account = selectedAccount) {
    if (!account) return;
    const request = ++repositoryRequest;
    loadingRepositories = true;
    error = '';
    try {
      const nextRepositories = await api.githubRepositories(account);
      if (request !== repositoryRequest || account !== selectedAccount) return;
      repositories = nextRepositories;
      const nextName =
        nextRepositories.find((repository) => repository.fullName === selectedRepositoryName)
          ?.fullName || nextRepositories[0]?.fullName || '';
      selectedRepositoryName = nextName;
      if (nextName) {
        await refreshRepositoryData(account, nextRepositories.find((repository) => repository.fullName === nextName)!);
      } else {
        pullRequests = [];
        assignedIssues = [];
        selectedPull = null;
        details = null;
      }
    } catch (cause) {
      if (request === repositoryRequest) {
        error = cause instanceof Error ? cause.message : 'Could not load GitHub repositories.';
      }
    } finally {
      if (request === repositoryRequest) loadingRepositories = false;
    }
  }

  async function refreshRepositoryData(
    account = selectedAccount,
    repository = selectedRepository,
  ) {
    if (!account || !repository) return;
    const request = ++pullRequest;
    loadingPulls = true;
    error = '';
    try {
      const [nextPulls, nextIssues] = await Promise.all([
        api.githubPullRequests(account, repository.owner, repository.name, pullState),
        api.githubAssignedIssues(account, repository.owner, repository.name),
      ]);
      if (
        request !== pullRequest ||
        account !== selectedAccount ||
        repository.fullName !== selectedRepositoryName
      ) {
        return;
      }
      pullRequests = nextPulls;
      assignedIssues = nextIssues;
      const currentBranchPull =
        nextPulls.find((pull) => pull.headRef === gitStatus?.branch) || nextPulls[0] || null;
      selectedPull = currentBranchPull;
      details = null;
      replyCommentId = null;
      if (currentBranchPull) await loadPullDetails(currentBranchPull);
    } catch (cause) {
      if (request === pullRequest) {
        error = cause instanceof Error ? cause.message : 'Could not load pull requests and issues.';
      }
    } finally {
      if (request === pullRequest) loadingPulls = false;
    }
  }

  async function loadPullDetails(pull: GitHubPullRequest) {
    const repository = selectedRepository;
    if (!repository || !selectedAccount) return;
    const request = ++detailsRequest;
    loadingDetails = true;
    try {
      const result = await api.githubPullDetails(
        selectedAccount,
        repository.owner,
        repository.name,
        pull.number,
        pull.headSha,
      );
      if (
        request === detailsRequest &&
        selectedPull?.number === pull.number &&
        repository.fullName === selectedRepositoryName
      ) {
        details = result;
      }
    } catch (cause) {
      if (request === detailsRequest) {
        error = cause instanceof Error ? cause.message : 'Could not load pull request details.';
      }
    } finally {
      if (request === detailsRequest) loadingDetails = false;
    }
  }

  async function chooseRepository(event: Event) {
    const fullName = (event.currentTarget as HTMLSelectElement).value;
    selectedRepositoryName = fullName;
    const repository = repositories.find((item) => item.fullName === fullName);
    selectedPull = null;
    details = null;
    if (repository) await refreshRepositoryData(selectedAccount, repository);
  }

  async function choosePull(pull: GitHubPullRequest) {
    selectedPull = pull;
    details = null;
    replyCommentId = null;
    await loadPullDetails(pull);
  }

  async function sendReply() {
    const repository = selectedRepository;
    const pull = selectedPull;
    const body = replyBody.trim();
    if (!repository || !pull || !selectedAccount || !replyCommentId || !body || sendingReply) return;
    sendingReply = true;
    error = '';
    try {
      await api.githubReplyToReviewComment(
        selectedAccount,
        repository.owner,
        repository.name,
        pull.number,
        replyCommentId,
        body,
      );
      replyBody = '';
      replyCommentId = null;
      await loadPullDetails(pull);
    } catch (cause) {
      error = cause instanceof Error ? cause.message : 'Could not send the review reply.';
      onError(error);
    } finally {
      sendingReply = false;
    }
  }

  function formatTime(value: string) {
    if (!value) return '—';
    const date = new Date(value);
    return Number.isNaN(date.getTime()) ? value : date.toLocaleString();
  }
</script>

<section class="github-panel" aria-label="GitHub">
  <header class="github-heading">
    <div>
      <strong>GitHub</strong>
      <span>Accounts, pull requests, reviews, checks, and assigned issues{workspace?.name ? ` · ${workspace.name}` : ''}</span>
    </div>
    <div class="github-actions">
      <button aria-label="Refresh GitHub data" title="Refresh GitHub data" onclick={() => void refreshAccounts()} disabled={loadingAccounts || loadingRepositories || loadingPulls}>↻</button>
      <button aria-label="Close GitHub view" title="Close GitHub view" onclick={onClose}>×</button>
    </div>
  </header>

  {#if error}
    <div class="github-error" role="alert">{error}</div>
  {/if}

  {#if accounts.length === 0 && !loadingAccounts}
    <div class="github-empty">
      <h2>Sign in to GitHub</h2>
      <p>Lumen uses GitHub CLI authentication. Sign-in runs in the integrated terminal and keeps accounts in the existing <code>gh</code> credential store.</p>
      <button class="github-primary" onclick={() => {
        onOpenTerminal();
        void onSignIn();
      }}>Sign in with GitHub</button>
      <button onclick={() => void refreshAccounts()}>Refresh accounts</button>
    </div>
  {:else}
    <div class="github-controls">
      <label>
        Account
        <select
          aria-label="GitHub account"
          value={selectedAccount}
          disabled={loadingAccounts || !accounts.length}
          onchange={(event) => {
            selectedAccount = (event.currentTarget as HTMLSelectElement).value;
            selectedRepositoryName = '';
            pullRequests = [];
            selectedPull = null;
            details = null;
            assignedIssues = [];
            void refreshRepositories(selectedAccount);
          }}
        >
          {#each accounts as account (account.login)}
            <option value={account.login}>{account.login}{account.active ? ' · active in gh' : ''}</option>
          {/each}
        </select>
      </label>
      <label>
        Repository
        <select
          aria-label="GitHub repository"
          value={selectedRepositoryName}
          disabled={loadingRepositories || !repositories.length}
          onchange={(event) => void chooseRepository(event)}
        >
          {#each repositories as repository (repository.fullName)}
            <option value={repository.fullName}>{repository.fullName}</option>
          {/each}
        </select>
      </label>
      <div class="github-inline-actions">
        <button onclick={() => void refreshAccounts()} disabled={loadingAccounts}>Refresh accounts</button>
        <button onclick={() => {
          onOpenTerminal();
          void onSignIn();
        }}>Add account</button>
        <label>
          Pull requests
          <select
            aria-label="Pull request state"
            value={pullState}
            onchange={(event) => {
              pullState = (event.currentTarget as HTMLSelectElement).value as typeof pullState;
              void refreshRepositoryData();
            }}
          >
            <option value="open">Open</option>
            <option value="closed">Closed</option>
            <option value="all">Open and closed</option>
          </select>
        </label>
      </div>
    </div>

    {#if loadingAccounts || loadingRepositories || loadingPulls}
      <div class="github-loading">Loading GitHub data…</div>
    {/if}

    {#if selectedRepository}
      <div class="github-repository-info">
        <div>
          <strong>{selectedRepository.fullName}</strong>
          {#if selectedRepository.isPrivate}<span class="github-private">Private</span>{/if}
        </div>
        <p>{selectedRepository.description || 'No repository description.'}</p>
      </div>

      <section class="github-lifecycle" aria-label="Development lifecycle">
        <h2>Development lifecycle</h2>
        {#if hasConflicts}<p class="github-warning">Conflicting files or branches need attention.</p>{/if}
        {#if hasFailedChecks}<p class="github-warning">One or more CI checks failed.</p>{/if}
        {#if latestReviewStates.some(([, state]) => state === 'CHANGES_REQUESTED')}
          <p class="github-warning">A reviewer requested changes. Later review submissions are tracked per reviewer.</p>
        {/if}
        <ol>
          {#each lifecycleLabels as label, index}
            <li class:complete={index < lifecycleStage} class:current={index === lifecycleStage}>
              <span class="github-stage-dot"></span>{label}
            </li>
          {/each}
        </ol>
      </section>

      <div class="github-content">
        <section class="github-pr-list">
          <h2>{pullState === 'open' ? 'Open pull requests' : pullState === 'closed' ? 'Closed pull requests' : 'Pull requests'}</h2>
          {#if !pullRequests.length && !loadingPulls}
            <p class="github-muted">No pull requests for this repository.</p>
          {/if}
          {#each pullRequests as pull (pull.number)}
            <button
              class:chosen={selectedPull?.number === pull.number}
              class="github-pr-row"
              onclick={() => void choosePull(pull)}
            >
              <strong>#{pull.number} {pull.title}</strong>
              <span>{pull.author} · {pull.headRef} → {pull.baseRef}</span>
              <small>{pull.mergedAt ? 'Merged' : pull.state}{pull.draft ? ' · Draft' : ''} · {pull.reviewCommentCount} comments</small>
            </button>
          {/each}
          <h2 class="github-issues-heading">Assigned issues</h2>
          {#if !assignedIssues.length}
            <p class="github-muted">No assigned issues in this repository.</p>
          {/if}
          {#each assignedIssues as issue (issue.number)}
            <a class="github-issue-row" href={issue.htmlUrl} target="_blank" rel="noreferrer">
              <strong>#{issue.number} {issue.title}</strong>
              <span>{issue.state} · updated {formatTime(issue.updatedAt)}</span>
            </a>
          {/each}
        </section>

        <section class="github-pr-details">
          {#if selectedPull}
            <header class="github-detail-heading">
              <div>
                <h2>#{selectedPull.number} {selectedPull.title}</h2>
                <span>{selectedPull.author} · {selectedPull.headRef} → {selectedPull.baseRef}</span>
              </div>
              <a href={selectedPull.htmlUrl} target="_blank" rel="noreferrer">Open on GitHub ↗</a>
            </header>
            <div class="github-pr-status">
              <span class:warning={selectedPull.mergeable === false || selectedPull.mergeableState === 'dirty'}>
                Merge status: {selectedPull.mergeableState || (selectedPull.mergeable === null ? 'calculating' : selectedPull.mergeable ? 'mergeable' : 'blocked')}
              </span>
              {#if selectedPull.requestedReviewers.length}
                <span>Review requested from {selectedPull.requestedReviewers.join(', ')}</span>
              {/if}
            </div>
            <h3>Description</h3>
            <pre class="github-description">{selectedPull.body || 'No pull request description.'}</pre>
            {#if loadingDetails}<p class="github-muted">Loading reviews and checks…</p>{/if}

            {#if details}
              <section>
                <h3>CI checks</h3>
                {#if !details.checks.length}<p class="github-muted">No checks reported for this commit.</p>{/if}
                {#each details.checks as check (check.id)}
                  <a class:warning={check.conclusion && check.conclusion !== 'success'} class="github-check-row" href={check.htmlUrl} target="_blank" rel="noreferrer">
                    <span>{check.name}</span>
                    <strong>{check.status === 'completed' ? check.conclusion || 'completed' : check.status}</strong>
                    <small>{formatTime(check.completedAt || check.startedAt)}</small>
                  </a>
                {/each}
              </section>

              <section>
                <h3>Reviews</h3>
                {#if !details.reviews.length}<p class="github-muted">No review submissions yet.</p>{/if}
                {#each details.reviews as review (review.id)}
                  <article class="github-review-row">
                    <strong>{review.user}: {review.state}</strong>
                    <time>{formatTime(review.submittedAt)}</time>
                    {#if review.body}<p>{review.body}</p>{/if}
                  </article>
                {/each}
                {#if latestReviewStates.length}
                  <p class="github-muted">Latest state by reviewer: {latestReviewStates.map(([user, state]) => `${user} ${state}`).join(' · ')}</p>
                {/if}
              </section>

              <section>
                <h3>Review threads</h3>
                {#if !details.reviewThreads.length}<p class="github-muted">No review threads.</p>{/if}
                {#each details.reviewThreads as thread (thread.id)}
                  <article class="github-thread">
                    <header>
                      <button onclick={() => void onNavigateFile(thread.path, thread.line ?? thread.originalLine ?? 1)}>
                        {thread.path}:{thread.line ?? thread.originalLine ?? 1}
                      </button>
                      <span class:warning={!thread.isResolved}>{thread.isResolved ? 'Resolved' : 'Unresolved'}{thread.isOutdated ? ' · outdated' : ''}</span>
                    </header>
                    {#each thread.comments.nodes as comment (comment.databaseId ?? comment.createdAt)}
                      <div class="github-thread-comment">
                        <strong>{comment.author?.login || 'Reviewer'} · {formatTime(comment.createdAt)}</strong>
                        <p>{comment.body}</p>
                        {#if comment.databaseId}
                          <button class="github-reply-open" onclick={() => {
                            replyCommentId = comment.databaseId;
                            replyBody = '';
                          }}>Reply</button>
                        {/if}
                      </div>
                    {/each}
                    {#if replyCommentId && thread.comments.nodes.some((comment) => comment.databaseId === replyCommentId)}
                      <form class="github-reply-form" onsubmit={(event) => {
                        event.preventDefault();
                        void sendReply();
                      }}>
                        <textarea bind:value={replyBody} aria-label="Review reply" placeholder="Write a reply…" rows="3"></textarea>
                        <button type="submit" disabled={sendingReply || !replyBody.trim()}>{sendingReply ? 'Sending…' : 'Send reply'}</button>
                        <button type="button" onclick={() => (replyCommentId = null)}>Cancel</button>
                      </form>
                    {/if}
                  </article>
                {/each}
                {#if details.reviewThreadsHasMore}
                  <p class="github-muted">More review threads are available on GitHub.</p>
                {/if}
              </section>

              <section>
                <h3>Linked issues and pull requests</h3>
                {#if !details.linkedItems.length}<p class="github-muted">No linked items reported.</p>{/if}
                {#each details.linkedItems as item (`${item.kind}-${item.number}`)}
                  <a class="github-issue-row" href={item.htmlUrl} target="_blank" rel="noreferrer">
                    <strong>{item.kind === 'pull-request' ? 'PR' : 'Issue'} #{item.number}: {item.title}</strong>
                    <span>{item.state}</span>
                  </a>
                {/each}
              </section>
            {/if}
          {:else}
            <div class="github-detail-empty">
              <h2>Select a pull request</h2>
              <p>Pull request descriptions, review state, comments, linked issues, and CI checks will appear here.</p>
            </div>
          {/if}
        </section>
      </div>
    {:else if accounts.length}
      <div class="github-empty">
        <h2>No repository selected</h2>
        <p>Choose a repository accessible to {selectedAccount}, or add another GitHub account.</p>
      </div>
    {/if}
  {/if}
</section>

<style>
  .github-panel { display: flex; flex: 1; min-width: 0; min-height: 0; flex-direction: column; overflow: hidden; color: var(--text); background: var(--panel-deep); }
  .github-heading { display: flex; flex: none; align-items: center; justify-content: space-between; gap: 12px; padding: 12px 16px; border-bottom: 1px solid var(--border); background: var(--panel); }
  .github-heading > div:first-child { display: flex; flex-direction: column; gap: 3px; }
  .github-heading strong { font-size: 14px; }
  .github-heading span, .github-muted { color: var(--text-muted); font-size: 11px; }
  .github-actions, .github-inline-actions { display: flex; align-items: center; gap: 8px; }
  .github-panel button, .github-panel select, .github-panel textarea { font: inherit; }
  .github-panel button, .github-panel select { min-height: 28px; border: 1px solid var(--border); border-radius: 4px; padding: 3px 8px; color: var(--text); background: var(--panel-raised); cursor: pointer; }
  .github-panel button:disabled { opacity: .45; cursor: default; }
  .github-error, .github-warning { color: var(--warning); }
  .github-error { flex: none; padding: 8px 16px; border-bottom: 1px solid var(--border); background: color-mix(in srgb, var(--warning) 9%, var(--panel)); font-size: 12px; }
  .github-empty { display: grid; align-content: center; justify-items: center; gap: 10px; flex: 1; padding: 24px; text-align: center; }
  .github-empty h2, .github-empty p { margin: 0; }
  .github-empty p { max-width: 520px; color: var(--text-muted); font-size: 12px; line-height: 1.55; }
  .github-primary { color: var(--panel-deep) !important; background: var(--accent) !important; }
  .github-controls { display: grid; grid-template-columns: minmax(160px, 240px) minmax(220px, 1fr) auto; align-items: end; gap: 10px; flex: none; padding: 10px 16px; border-bottom: 1px solid var(--border); }
  .github-controls label { display: grid; gap: 4px; color: var(--text-muted); font-size: 10px; }
  .github-controls select { width: 100%; }
  .github-inline-actions { grid-column: 1 / -1; justify-content: flex-end; }
  .github-inline-actions label { display: flex; grid-template-columns: none; align-items: center; gap: 8px; }
  .github-repository-info { flex: none; padding: 10px 16px; border-bottom: 1px solid var(--border-subtle); }
  .github-repository-info > div { display: flex; align-items: center; gap: 8px; }
  .github-repository-info p { margin: 4px 0 0; color: var(--text-muted); font-size: 11px; }
  .github-private { border: 1px solid var(--border); border-radius: 10px; padding: 1px 6px; color: var(--text-muted); font-size: 9px; }
  .github-lifecycle { flex: none; padding: 8px 16px 10px; border-bottom: 1px solid var(--border); }
  .github-lifecycle h2 { margin: 0 0 6px; font-size: 12px; }
  .github-lifecycle ol { display: flex; flex-wrap: wrap; gap: 5px 13px; margin: 0; padding: 0; list-style: none; }
  .github-lifecycle li { display: inline-flex; align-items: center; gap: 5px; color: var(--text-muted); font-size: 10px; }
  .github-lifecycle li.complete, .github-lifecycle li.current { color: var(--text); }
  .github-stage-dot { width: 7px; height: 7px; border: 1px solid var(--text-quiet); border-radius: 50%; }
  .github-lifecycle li.complete .github-stage-dot { border-color: var(--accent); background: var(--accent); }
  .github-lifecycle li.current .github-stage-dot { border: 2px solid var(--accent); }
  .github-lifecycle .github-warning { margin: 4px 0; font-size: 10px; }
  .github-content { display: grid; grid-template-columns: minmax(230px, 32%) minmax(0, 1fr); flex: 1; min-height: 0; overflow: hidden; }
  .github-pr-list { min-height: 0; overflow: auto; padding: 12px; border-right: 1px solid var(--border); }
  .github-pr-list h2, .github-pr-details h3 { margin: 0 0 8px; font-size: 12px; }
  .github-issues-heading { margin-top: 20px !important; }
  .github-pr-row, .github-issue-row { display: flex; width: 100%; flex-direction: column; align-items: flex-start; gap: 4px; margin-bottom: 6px; padding: 8px; text-align: left; text-decoration: none; }
  .github-pr-row strong, .github-issue-row strong { font-size: 11px; font-weight: 600; }
  .github-pr-row span, .github-issue-row span, .github-pr-row small { color: var(--text-muted); font-size: 10px; }
  .github-pr-row.chosen { border-color: var(--accent); background: color-mix(in srgb, var(--accent) 10%, var(--panel-raised)); }
  .github-pr-details { min-height: 0; overflow: auto; padding: 14px 18px 30px; }
  .github-pr-details section { margin-top: 18px; }
  .github-detail-heading { display: flex; justify-content: space-between; gap: 16px; }
  .github-detail-heading h2 { margin: 0 0 4px; font-size: 16px; }
  .github-detail-heading span, .github-detail-heading a { color: var(--text-muted); font-size: 11px; }
  .github-detail-heading a { flex: none; align-self: flex-start; color: var(--accent); }
  .github-pr-status { display: flex; flex-wrap: wrap; gap: 12px; margin: 10px 0; color: var(--text-muted); font-size: 10px; }
  .github-description { max-height: 240px; overflow: auto; margin: 0; padding: 10px; border: 1px solid var(--border-subtle); border-radius: 4px; background: var(--panel); color: var(--text); font-family: inherit; font-size: 11px; line-height: 1.55; white-space: pre-wrap; }
  .github-check-row { display: grid; grid-template-columns: 1fr auto; gap: 3px 8px; margin: 4px 0; padding: 7px 9px; border: 1px solid var(--border-subtle); border-radius: 4px; color: var(--text); font-size: 11px; text-decoration: none; }
  .github-check-row small { grid-column: 1 / -1; color: var(--text-muted); }
  .github-check-row.warning, .github-pr-status .warning, .github-thread .warning { color: var(--warning); }
  .github-review-row, .github-thread { margin: 6px 0; padding: 9px; border: 1px solid var(--border-subtle); border-radius: 4px; background: var(--panel); }
  .github-review-row time { float: right; color: var(--text-muted); font-size: 10px; }
  .github-review-row p, .github-thread-comment p { margin: 6px 0 0; font-size: 11px; line-height: 1.5; white-space: pre-wrap; }
  .github-thread header { display: flex; justify-content: space-between; gap: 10px; color: var(--text-muted); font-size: 10px; }
  .github-thread header button { border: 0; padding: 0; color: var(--accent); background: transparent; font-size: 11px; }
  .github-thread-comment { margin-top: 8px; padding: 8px; border-left: 2px solid var(--border); background: var(--panel-raised); }
  .github-thread-comment strong { font-size: 10px; }
  .github-reply-open { min-height: 22px !important; margin-top: 6px; padding: 1px 6px !important; font-size: 10px !important; }
  .github-reply-form { display: grid; grid-template-columns: auto auto; gap: 6px; margin-top: 8px; }
  .github-reply-form textarea { grid-column: 1 / -1; resize: vertical; border: 1px solid var(--border); border-radius: 4px; padding: 7px; color: var(--text); background: var(--panel); }
  .github-reply-form button[type="submit"] { color: var(--panel-deep); background: var(--accent); }
  .github-loading { padding: 8px 16px; color: var(--text-muted); font-size: 11px; }
  .github-detail-empty { padding: 30px; color: var(--text-muted); }
  .github-detail-empty h2 { color: var(--text); }
  @media (max-width: 800px) {
    .github-controls { grid-template-columns: 1fr; }
    .github-inline-actions { grid-column: 1; flex-wrap: wrap; justify-content: flex-start; }
    .github-content { grid-template-columns: minmax(180px, 38%) minmax(0, 1fr); }
  }
</style>
