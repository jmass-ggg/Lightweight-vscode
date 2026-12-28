<script lang="ts">
  import { api } from '../api';
  import type { GitFileStatus, GitStatus, WorkspaceInfo } from '../types';

  let {
    workspace = null,
    refreshKey = 0,
    onOpenGraph = () => {},
    onStatus = () => {},
    onError = () => {},
  }: {
    workspace?: WorkspaceInfo | null;
    refreshKey?: number;
    onOpenGraph?: () => void;
    onStatus?: (status: GitStatus | null) => void;
    onError?: (message: string) => void;
  } = $props();

  let status = $state<GitStatus | null>(null);
  let branches = $state<Array<{ name: string; remote: boolean; current: boolean }>>([]);
  let commitMessage = $state('');
  let branchName = $state('');
  let selectedPath = $state('');
  let selectedStaged = $state(false);
  let diff = $state('');
  let error = $state('');
  let notice = $state('');
  let loading = $state(false);
  let busy = $state('');
  let requestId = 0;

  let stagedFiles = $derived(
    status?.files.filter((file) => file.indexStatus.trim() !== '') ?? [],
  );
  let changedFiles = $derived(
    status?.files.filter(
      (file) => file.untracked || file.worktreeStatus.trim() !== '',
    ) ?? [],
  );

  $effect(() => {
    const root = workspace?.root;
    refreshKey;
    if (!root) {
      status = null;
      branches = [];
      onStatus(null);
      return;
    }
    void refresh(root);
  });

  async function refresh(root = workspace?.root) {
    if (!root) return;
    const currentRequest = ++requestId;
    loading = true;
    error = '';
    try {
      const [freshStatus, freshBranches] = await Promise.all([
        api.gitStatus(),
        api.gitBranches(),
      ]);
      if (currentRequest !== requestId || workspace?.root !== root) return;
      status = freshStatus;
      branches = freshBranches.map(({ name, remote, current }) => ({
        name,
        remote,
        current,
      }));
      onStatus(freshStatus);
      if (selectedPath && !freshStatus.files.some((file) => file.path === selectedPath)) {
        selectedPath = '';
        diff = '';
      }
    } catch (cause) {
      if (currentRequest !== requestId) return;
      status = null;
      branches = [];
      onStatus(null);
      error = cause instanceof Error ? cause.message : 'Could not read Git status.';
    } finally {
      if (currentRequest === requestId) loading = false;
    }
  }

  async function showDiff(file: GitFileStatus, staged: boolean) {
    selectedPath = file.path;
    selectedStaged = staged;
    try {
      diff = await api.gitWorkingDiff(file.path, staged);
    } catch (cause) {
      diff = '';
      onError(cause instanceof Error ? cause.message : 'Could not read this diff.');
    }
  }

  async function operation(label: string, action: () => Promise<{ message: string; status: GitStatus }>) {
    busy = label;
    error = '';
    notice = '';
    try {
      const result = await action();
      status = result.status;
      onStatus(result.status);
      notice = result.message;
      if (selectedPath && !result.status.files.some((file) => file.path === selectedPath)) {
        selectedPath = '';
        diff = '';
      } else if (selectedPath) {
        const current = result.status.files.find((file) => file.path === selectedPath);
        if (current) await showDiff(current, selectedStaged);
      }
      if (label === 'fetch' || label === 'pull' || label === 'push') {
        branches = (await api.gitBranches()).map(({ name, remote, current }) => ({
          name,
          remote,
          current,
        }));
      }
    } catch (cause) {
      error = cause instanceof Error ? cause.message : `Git ${label} failed.`;
    } finally {
      busy = '';
    }
  }

  function stageAll() {
    const paths = [...new Set(changedFiles.map((file) => file.path))];
    if (paths.length) void operation('stage', () => api.gitStage(paths));
  }

  function unstageAll() {
    const paths = [...new Set(stagedFiles.map((file) => file.path))];
    if (paths.length) void operation('unstage', () => api.gitUnstage(paths));
  }

  function commit() {
    void operation('commit', () => api.gitCommit(commitMessage)).then(() => {
      if (!error) commitMessage = '';
    });
  }

  function selectBranch(event: Event) {
    const select = event.currentTarget as HTMLSelectElement;
    if (select.value) void operation('switch', () => api.gitCheckoutBranch(select.value));
  }

  function createBranch() {
    const name = branchName.trim();
    if (!name) return;
    void operation('branch', () => api.gitCreateBranch(name)).then(() => {
      if (!error) branchName = '';
    });
  }
</script>

<section class="source-control" aria-label="Source Control">
  <header class="source-control-heading">
    <div>
      <strong>Source Control</strong>
      <span>{workspace?.name || 'No folder open'}</span>
    </div>
    <div class="source-control-actions">
      <button title="Refresh Git status" aria-label="Refresh Git status" disabled={loading || !workspace} onclick={() => void refresh()}>↻</button>
      <button title="Open Git Graph" aria-label="Open Git Graph" onclick={onOpenGraph}>Graph</button>
    </div>
  </header>

  {#if workspace}
    {#if status}
      <section class="git-branch-card" aria-label="Current branch">
        <div class="git-field-label">CURRENT BRANCH</div>
        <div class="git-current-branch">
          <span aria-hidden="true">⑂</span>
          {#if status.detached}
            <span title={status.head || 'Detached HEAD'}>Detached at {(status.head || '').slice(0, 8)}</span>
          {:else}
            <select aria-label="Switch local branch" value={status.branch || ''} disabled={Boolean(busy)} onchange={selectBranch}>
              {#each branches.filter((branch) => !branch.remote) as branch (branch.name)}
                <option value={branch.name}>{branch.name}{branch.current ? ' · current' : ''}</option>
              {/each}
            </select>
          {/if}
        </div>
        <div class="git-upstream">
          {#if status.upstream}
            {status.ahead} ahead · {status.behind} behind {status.upstream}
          {:else}
            No upstream configured
          {/if}
        </div>
        <form class="git-create-branch" onsubmit={(event) => { event.preventDefault(); createBranch(); }}>
          <input bind:value={branchName} aria-label="New branch name" placeholder="Create branch…" disabled={Boolean(busy)} />
          <button type="submit" title="Create and switch to branch" aria-label="Create and switch to branch" disabled={!branchName.trim() || Boolean(busy)}>＋</button>
        </form>
        <div class="git-remote-actions">
          <button disabled={Boolean(busy)} onclick={() => void operation('fetch', api.gitFetch)}>Fetch</button>
          <button disabled={Boolean(busy) || !status.upstream} onclick={() => void operation('pull', api.gitPull)}>Pull</button>
          <button disabled={Boolean(busy) || status.detached} onclick={() => void operation('push', api.gitPush)}>Push</button>
        </div>
      </section>

      <section class="git-changes-section">
        <header>
          <strong>Changes</strong>
          <span>{changedFiles.length}</span>
          <button disabled={!changedFiles.length || Boolean(busy)} onclick={stageAll}>Stage All</button>
        </header>
        {#if changedFiles.length}
          <div class="git-file-list">
            {#each changedFiles as file (file.path)}
              <div class={{ 'git-file-row': true, selected: selectedPath === file.path && !selectedStaged }}>
                <button class="git-file-name" title={file.path} onclick={() => void showDiff(file, false)}>
                  <span class={{ 'git-file-mark': true, conflict: file.conflicted }}>
                    {file.conflicted ? '!' : file.untracked ? 'U' : file.worktreeStatus}
                  </span>
                  <span>{file.path}</span>
                </button>
                <button class="git-file-action" title="Stage file" aria-label={`Stage ${file.path}`} disabled={Boolean(busy)} onclick={() => void operation('stage', () => api.gitStage([file.path]))}>＋</button>
              </div>
            {/each}
          </div>
        {:else}
          <div class="git-empty">No unstaged changes</div>
        {/if}
      </section>

      <section class="git-changes-section">
        <header>
          <strong>Staged Changes</strong>
          <span>{stagedFiles.length}</span>
          <button disabled={!stagedFiles.length || Boolean(busy)} onclick={unstageAll}>Unstage All</button>
        </header>
        {#if stagedFiles.length}
          <div class="git-file-list">
            {#each stagedFiles as file (file.path)}
              <div class={{ 'git-file-row': true, selected: selectedPath === file.path && selectedStaged }}>
                <button class="git-file-name" title={file.path} onclick={() => void showDiff(file, true)}>
                  <span class="git-file-mark">{file.indexStatus}</span>
                  <span>{file.path}</span>
                </button>
                <button class="git-file-action" title="Unstage file" aria-label={`Unstage ${file.path}`} disabled={Boolean(busy)} onclick={() => void operation('unstage', () => api.gitUnstage([file.path]))}>−</button>
              </div>
            {/each}
          </div>
        {:else}
          <div class="git-empty">No staged changes</div>
        {/if}
      </section>

      <section class="git-commit-box">
        <textarea
          bind:value={commitMessage}
          aria-label="Commit message"
          placeholder="Commit message"
          rows="3"
          disabled={Boolean(busy)}
          onkeydown={(event) => {
            if ((event.ctrlKey || event.metaKey) && event.key === 'Enter') {
              event.preventDefault();
              commit();
            }
          }}
        ></textarea>
        <button class="primary-button" disabled={!stagedFiles.length || !commitMessage.trim() || Boolean(busy)} onclick={commit}>
          {busy === 'commit' ? 'Committing…' : 'Commit'}
        </button>
      </section>

      {#if selectedPath}
        <section class="git-working-diff" aria-label="Selected file diff">
          <header>
            <span>{selectedPath}</span>
            <button aria-label="Close diff" onclick={() => { selectedPath = ''; diff = ''; }}>×</button>
          </header>
          <pre>{diff || 'No text diff available. Stage an untracked file to view its staged patch.'}</pre>
        </section>
      {/if}
    {:else if loading}
      <div class="git-loading">Reading repository status…</div>
    {:else}
      <div class="git-unavailable">
        <span>⑂</span>
        <strong>Git repository unavailable</strong>
        <p>Open a folder inside a Git repository to use Source Control.</p>
      </div>
    {/if}
  {:else}
    <div class="git-unavailable">
      <strong>Open a project folder</strong>
      <p>Source Control works with the current workspace.</p>
    </div>
  {/if}

  {#if busy}<div class="git-operation-status" role="status">Git {busy}…</div>{/if}
  {#if notice}<div class="git-operation-notice" role="status">{notice}</div>{/if}
  {#if error}<div class="git-operation-error" role="alert">{error}</div>{/if}
</section>

<style>
  .source-control { display: flex; width: 100%; height: 100%; min-height: 0; flex-direction: column; overflow: hidden; color: var(--text); font-size: 12px; }
  .source-control-heading { display: flex; min-height: 44px; align-items: center; justify-content: space-between; gap: 8px; padding: 0 10px 0 14px; border-bottom: 1px solid var(--border); }
  .source-control-heading > div:first-child { display: flex; min-width: 0; flex-direction: column; gap: 2px; }
  .source-control-heading strong { font-size: 11px; font-weight: 700; letter-spacing: .06em; text-transform: uppercase; }
  .source-control-heading span { overflow: hidden; color: var(--text-quiet); text-overflow: ellipsis; white-space: nowrap; }
  .source-control-actions { display: flex; gap: 4px; }
  .source-control button { border: 1px solid var(--border); border-radius: 4px; padding: 4px 7px; background: var(--panel-raised); color: var(--text-muted); cursor: pointer; }
  .source-control button:hover:not(:disabled) { color: var(--text); border-color: var(--accent); }
  .source-control button:disabled { cursor: default; opacity: .45; }
  .git-branch-card { display: flex; flex-direction: column; gap: 7px; padding: 12px 13px; border-bottom: 1px solid var(--border); }
  .git-field-label { color: var(--text-quiet); font-size: 9px; font-weight: 700; letter-spacing: .08em; }
  .git-current-branch { display: flex; align-items: center; gap: 7px; color: var(--accent); font-weight: 600; }
  .git-current-branch select { width: 100%; min-width: 0; border: 1px solid var(--border); border-radius: 4px; padding: 5px 6px; background: var(--panel-raised); color: var(--text); font-size: 12px; }
  .git-upstream { overflow: hidden; color: var(--text-quiet); font-size: 10px; text-overflow: ellipsis; white-space: nowrap; }
  .git-create-branch { display: flex; gap: 4px; }
  .git-create-branch input { width: 100%; min-width: 0; border: 1px solid var(--border); border-radius: 4px; padding: 5px 7px; background: var(--panel-deep); color: var(--text); font-size: 11px; }
  .git-create-branch button { flex: none; }
  .git-remote-actions { display: flex; gap: 5px; }
  .git-remote-actions button { flex: 1; }
  .git-changes-section { min-height: 90px; overflow: auto; border-bottom: 1px solid var(--border-subtle); }
  .git-changes-section > header { position: sticky; top: 0; z-index: 1; display: flex; min-height: 31px; align-items: center; gap: 6px; padding: 0 9px 0 13px; background: var(--panel); }
  .git-changes-section > header strong { font-size: 11px; }
  .git-changes-section > header > span { min-width: 17px; border-radius: 9px; padding: 1px 5px; background: var(--panel-raised); color: var(--text-quiet); text-align: center; font-size: 10px; }
  .git-changes-section > header button { margin-left: auto; border: 0; padding: 3px 4px; background: transparent; font-size: 10px; }
  .git-file-row { display: flex; align-items: center; min-width: 0; height: 27px; }
  .git-file-row.selected { background: color-mix(in srgb, var(--accent) 12%, transparent); }
  .git-file-name { display: flex; flex: 1; min-width: 0; align-items: center; gap: 7px; border: 0 !important; border-radius: 0 !important; padding: 4px 8px 4px 13px !important; background: transparent !important; text-align: left; }
  .git-file-name > span:last-child { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .git-file-mark { width: 14px; flex: none; color: var(--warning); font: 10px var(--mono); text-align: center; }
  .git-file-mark.conflict { color: var(--error); font-weight: 700; }
  .git-file-action { flex: none; width: 25px; height: 23px; margin-right: 5px; border: 0 !important; padding: 2px !important; background: transparent !important; }
  .git-empty { padding: 7px 13px 10px; color: var(--text-quiet); font-size: 11px; }
  .git-commit-box { display: flex; flex-direction: column; gap: 7px; padding: 10px 12px; border-bottom: 1px solid var(--border); }
  .git-commit-box textarea { resize: vertical; min-height: 55px; border: 1px solid var(--border); border-radius: 4px; padding: 7px; background: var(--panel-deep); color: var(--text); font: 11px var(--sans); }
  .git-commit-box .primary-button { justify-content: center; min-height: 29px; }
  .git-working-diff { display: flex; min-height: 100px; flex: 1; flex-direction: column; overflow: hidden; }
  .git-working-diff header { display: flex; align-items: center; justify-content: space-between; gap: 8px; padding: 6px 10px; border-bottom: 1px solid var(--border); color: var(--text-muted); }
  .git-working-diff header span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .git-working-diff pre { flex: 1; overflow: auto; margin: 0; padding: 8px; color: var(--text-muted); font: 10px/1.55 var(--mono); white-space: pre; }
  .git-loading, .git-unavailable { padding: 24px 18px; color: var(--text-quiet); text-align: center; }
  .git-unavailable span { display: block; margin-bottom: 10px; color: var(--accent); font-size: 28px; }
  .git-unavailable strong { display: block; color: var(--text-muted); }
  .git-unavailable p { line-height: 1.5; }
  .git-operation-status, .git-operation-notice, .git-operation-error { margin: 8px 10px; padding: 7px; border-radius: 4px; background: var(--panel-raised); color: var(--text-muted); font-size: 10px; }
  .git-operation-notice { color: var(--accent); }
  .git-operation-error { color: var(--error); overflow-wrap: anywhere; }
</style>
