<script lang="ts">
  import { api } from '../api';
  import type {
    GitBranch,
    GitChangedFile,
    GitCommit,
    GitLogPage,
    GitStatus,
    GitTag,
    WorkspaceInfo,
  } from '../types';

  let {
    workspace = null,
    onBack = () => {},
    onError = () => {},
  }: {
    workspace?: WorkspaceInfo | null;
    onBack?: () => void;
    onError?: (message: string) => void;
  } = $props();

  const ROW_HEIGHT = 42;
  const OVERSCAN = 8;
  const COLORS = ['#76d9d0', '#83a8ff', '#c08af2', '#e6ae64', '#e879a9', '#72c48f', '#e77c76'];
  let status = $state<GitStatus | null>(null);
  let branches = $state<GitBranch[]>([]);
  let tags = $state<GitTag[]>([]);
  let commits = $state<GitCommit[]>([]);
  let hasMore = $state(false);
  let nextOffset = $state(0);
  let loading = $state(false);
  let loadingMore = $state(false);
  let error = $state('');
  let selectedHash = $state('');
  let selectedFiles = $state<GitChangedFile[]>([]);
  let selectedPath = $state('');
  let selectedDiff = $state('');
  let scrollElement = $state<HTMLDivElement | null>(null);
  let scrollTop = $state(0);
  let viewportHeight = $state(600);
  let requestId = 0;

  let visibleStart = $derived(Math.max(0, Math.floor(scrollTop / ROW_HEIGHT) - OVERSCAN));
  let visibleEnd = $derived(
    Math.min(
      commits.length,
      Math.ceil((scrollTop + viewportHeight) / ROW_HEIGHT) + OVERSCAN,
    ),
  );
  let visibleCommits = $derived(
    commits.slice(visibleStart, visibleEnd).map((commit, index) => ({
      commit,
      index: visibleStart + index,
    })),
  );
  let totalHeight = $derived(commits.length * ROW_HEIGHT);
  let selectedCommit = $derived(commits.find((commit) => commit.hash === selectedHash) || null);
  let layout = $derived.by(() => {
    const lanes: Array<string | null> = [];
    const positions = new Map<string, number>();
    for (const commit of commits) {
      let lane = lanes.indexOf(commit.hash);
      if (lane < 0) {
        lane = lanes.indexOf(null);
        if (lane < 0) lane = lanes.length;
        lanes[lane] = commit.hash;
      }
      positions.set(commit.hash, lane);
      const firstParent = commit.parents[0];
      const occupiedParentLane = firstParent ? lanes.indexOf(firstParent) : -1;
      lanes[lane] = firstParent && occupiedParentLane < 0 ? firstParent : null;
      for (const parent of commit.parents.slice(1)) {
        if (lanes.includes(parent)) continue;
        let parentLane = lanes.indexOf(null);
        if (parentLane < 0) parentLane = lanes.length;
        lanes[parentLane] = parent;
      }
    }
    return positions;
  });
  let laneCount = $derived(
    Math.max(1, ...[...layout.values()].map((lane) => lane + 1)),
  );
  let graphWidth = $derived(Math.max(84, laneCount * 20 + 20));
  let hashIndexes = $derived.by(() => new Map(commits.map((commit, index) => [commit.hash, index])));
  let graphPaths = $derived.by(() => {
    const paths: Array<{ key: string; d: string; color: string }> = [];
    for (const { commit, index } of visibleCommits) {
      const lane = layout.get(commit.hash) ?? 0;
      const x1 = 10 + lane * 20;
      const y1 = index * ROW_HEIGHT + ROW_HEIGHT / 2;
      for (const parent of commit.parents) {
        const parentIndex = hashIndexes.get(parent);
        if (parentIndex === undefined || parentIndex <= index) continue;
        const parentLane = layout.get(parent) ?? lane;
        const x2 = 10 + parentLane * 20;
        const targetIndex = Math.min(parentIndex, Math.max(index + 1, visibleEnd - 1));
        const y2 = targetIndex * ROW_HEIGHT + ROW_HEIGHT / 2;
        const bend = Math.max(6, Math.min(18, (y2 - y1) / 2));
        paths.push({
          key: `${commit.hash}-${parent}`,
          d: `M ${x1} ${y1} C ${x1} ${y1 + bend}, ${x2} ${y2 - bend}, ${x2} ${y2}`,
          color: COLORS[parentLane % COLORS.length],
        });
      }
    }
    return paths;
  });

  $effect(() => {
    const root = workspace?.root;
    if (root) void loadRepository(root);
  });

  async function loadRepository(root: string) {
    const id = ++requestId;
    loading = true;
    loadingMore = false;
    error = '';
    selectedHash = '';
    selectedPath = '';
    selectedFiles = [];
    selectedDiff = '';
    commits = [];
    nextOffset = 0;
    hasMore = false;
    try {
      const [freshStatus, freshBranches, freshTags, page] = await Promise.all([
        api.gitStatus(),
        api.gitBranches(),
        api.gitTags(),
        api.gitLogPage(0, 100),
      ]);
      if (id !== requestId || workspace?.root !== root) return;
      status = freshStatus;
      branches = freshBranches;
      tags = freshTags;
      acceptPage(page, false);
      await updateViewport();
    } catch (cause) {
      if (id !== requestId) return;
      error = cause instanceof Error ? cause.message : 'Could not load Git history.';
      status = null;
      branches = [];
      tags = [];
    } finally {
      if (id === requestId) loading = false;
    }
  }

  function acceptPage(page: GitLogPage, append: boolean) {
    commits = append ? [...commits, ...page.commits] : page.commits;
    hasMore = page.hasMore;
    nextOffset = page.nextOffset;
  }

  async function loadMore() {
    if (loadingMore || !hasMore || !workspace) return;
    loadingMore = true;
    try {
      const page = await api.gitLogPage(nextOffset, 100);
      acceptPage(page, true);
    } catch (cause) {
      error = cause instanceof Error ? cause.message : 'Could not load more commits.';
    } finally {
      loadingMore = false;
    }
  }

  function onScroll() {
    if (!scrollElement) return;
    scrollTop = scrollElement.scrollTop;
    viewportHeight = scrollElement.clientHeight || viewportHeight;
    if (
      scrollElement.scrollTop + scrollElement.clientHeight >=
      scrollElement.scrollHeight - ROW_HEIGHT * 8
    ) {
      void loadMore();
    }
  }

  async function updateViewport() {
    await Promise.resolve();
    if (scrollElement) {
      viewportHeight = scrollElement.clientHeight || 600;
      scrollTop = scrollElement.scrollTop;
    }
  }

  function laneColor(hash: string): string {
    return COLORS[(layout.get(hash) ?? 0) % COLORS.length];
  }

  async function selectCommit(commit: GitCommit) {
    selectedHash = commit.hash;
    selectedFiles = [];
    selectedPath = '';
    selectedDiff = '';
    try {
      selectedFiles = await api.gitChangedFiles(commit.hash);
      const first = selectedFiles[0];
      if (first) await selectFile(first);
    } catch (cause) {
      onError(cause instanceof Error ? cause.message : 'Could not read commit changes.');
    }
  }

  async function selectFile(file: GitChangedFile) {
    if (!selectedHash) return;
    selectedPath = file.path;
    try {
      selectedDiff = await api.gitCommitDiff(selectedHash, file.path);
    } catch (cause) {
      selectedDiff = '';
      onError(cause instanceof Error ? cause.message : 'Could not read the commit diff.');
    }
  }

  function formatDate(value: string): string {
    const date = new Date(value);
    return Number.isNaN(date.getTime()) ? value : date.toLocaleString();
  }

  function branchColor(branch: GitBranch): string {
    const branchIndex = branches.indexOf(branch);
    const branchLane = layout.get(branch.commit);
    return branch.current
      ? 'var(--accent)'
      : COLORS[(branchLane ?? branchIndex) % COLORS.length];
  }
</script>

<section class="git-graph-view" aria-label="Git Graph">
  <header class="git-graph-toolbar">
    <button class="back-button" onclick={onBack}>‹ Editor</button>
    <div class="git-graph-title">
      <strong>Git Graph</strong>
      <span>{workspace?.name || 'No repository'}</span>
    </div>
    {#if status}
      <div class="graph-head-status">
        <span class="branch-glyph">⑂</span>
        <strong>{status.branch || `Detached ${(status.head || '').slice(0, 8)}`}</strong>
        {#if status.upstream}<span>{status.ahead} ↑ · {status.behind} ↓</span>{/if}
      </div>
    {/if}
    <button class="refresh-button" aria-label="Refresh Git Graph" title="Refresh Git Graph" disabled={loading} onclick={() => workspace && void loadRepository(workspace.root)}>↻</button>
  </header>

  {#if branches.length || tags.length}
    <div class="git-ref-strip" aria-label="Branches and tags">
      <span class="ref-strip-label">Branches</span>
      {#each branches as branch (branch.name)}
        <span
          class={{ 'ref-pill': true, remote: branch.remote, current: branch.current }}
          style={`--ref-color:${branchColor(branch)}`}
          title={`${branch.remote ? 'Remote' : 'Local'} branch ${branch.name}${branch.upstream ? ` tracking ${branch.upstream}` : ''}${branch.ahead || branch.behind ? ` · ${branch.ahead} ahead, ${branch.behind} behind` : ''}`}
        >{branch.current ? '● ' : ''}{branch.name}</span>
      {/each}
      {#if tags.length}
        <span class="ref-strip-label tag-label">Tags</span>
        {#each tags as tag (tag.name)}
          <span class="tag-pill" title={`${tag.name} · ${tag.commit.slice(0, 10)}`}>◆ {tag.name}</span>
        {/each}
      {/if}
    </div>
  {/if}

  {#if error}
    <div class="git-graph-error" role="alert">{error}</div>
  {/if}

  {#if loading}
    <div class="graph-loading">Loading commit history…</div>
  {:else if status}
    <div class="git-graph-body">
      <div
        class="graph-history"
        bind:this={scrollElement}
        onscroll={onScroll}
        aria-label="Commit history"
      >
        <div class="graph-history-inner" style={`height:${Math.max(totalHeight, ROW_HEIGHT)}px;--graph-width:${graphWidth}px`}>
          <svg
            class="graph-connections"
            width={graphWidth}
            height={Math.max(totalHeight, ROW_HEIGHT)}
            viewBox={`0 0 ${graphWidth} ${Math.max(totalHeight, ROW_HEIGHT)}`}
            aria-hidden="true"
          >
            {#each graphPaths as path (path.key)}
              <path d={path.d} fill="none" stroke={path.color} stroke-width="2" />
            {/each}
            {#each visibleCommits as item (item.commit.hash)}
              <circle
                cx={10 + (layout.get(item.commit.hash) ?? 0) * 20}
                cy={item.index * ROW_HEIGHT + ROW_HEIGHT / 2}
                r={item.commit.parents.length > 1 ? 5 : 4}
                fill={item.commit.head ? 'var(--accent)' : 'var(--panel)'}
                stroke={COLORS[(layout.get(item.commit.hash) ?? 0) % COLORS.length]}
                stroke-width="2.5"
              />
              {#if item.commit.head}
                <circle
                  cx={10 + (layout.get(item.commit.hash) ?? 0) * 20}
                  cy={item.index * ROW_HEIGHT + ROW_HEIGHT / 2}
                  r="8"
                  fill="none"
                  stroke="var(--accent)"
                  stroke-width="1"
                  opacity=".45"
                />
              {/if}
            {/each}
          </svg>
          <div class="graph-virtual-rows" style={`top:${visibleStart * ROW_HEIGHT}px`}>
            {#each visibleCommits as item (item.commit.hash)}
              <button
                class={{ 'graph-commit-row': true, selected: selectedHash === item.commit.hash, head: item.commit.head, merge: item.commit.parents.length > 1 }}
                style={`--commit-color:${COLORS[(layout.get(item.commit.hash) ?? 0) % COLORS.length]}`}
                aria-label={`${item.commit.message}, ${item.commit.author}, ${item.commit.hash.slice(0, 10)}${item.commit.parents.length > 1 ? ', merge commit' : ''}`}
                aria-pressed={selectedHash === item.commit.hash}
                onclick={() => void selectCommit(item.commit)}
              >
                <span class="graph-commit-main">
                  <span class="graph-commit-message">{item.commit.message || '(no subject)'}</span>
                  {#if item.commit.parents.length > 1}<span class="merge-badge">MERGE</span>{/if}
                  {#if item.commit.unpushed}<span class="unpushed-badge" title="Not reachable from a remote branch">↑</span>{/if}
                  <span class="graph-commit-hash">{item.commit.hash.slice(0, 9)}</span>
                </span>
                <span class="graph-commit-meta">
                  <span>{item.commit.author}</span>
                  <time datetime={item.commit.timestamp}>{formatDate(item.commit.timestamp)}</time>
                </span>
                {#if item.commit.parents.length > 0}
                  <span class="graph-parent-list" title="Parent commits">
                    {#each item.commit.parents as parent (parent)}
                      <span>{parent.slice(0, 8)}</span>
                    {/each}
                  </span>
                {/if}
                {#if item.commit.references.length}
                  <span class="graph-row-refs">
                    {#each item.commit.references as reference (reference)}
                      <span style={`--commit-color:${reference.startsWith('tag:') ? 'var(--warning)' : laneColor(item.commit.hash)}`}>{reference}</span>
                    {/each}
                  </span>
                {/if}
              </button>
            {/each}
          </div>
          {#if loadingMore}
            <div class="graph-loading-more">Loading older commits…</div>
          {/if}
          {#if commits.length === 0 && !loading}
            <div class="graph-empty">This repository has no commits yet.</div>
          {/if}
        </div>
      </div>

      <aside class="commit-inspector" aria-label="Selected commit details">
        {#if selectedCommit}
          <header class="commit-inspector-heading">
            <span class="inspector-label">COMMIT</span>
            <strong>{selectedCommit.hash.slice(0, 12)}</strong>
            <p>{selectedCommit.message}</p>
            <div>{selectedCommit.author} &lt;{selectedCommit.email}&gt;</div>
            <time datetime={selectedCommit.timestamp}>{formatDate(selectedCommit.timestamp)}</time>
          </header>
          {#if selectedCommit.parents.length}
            <div class="inspector-parents">
              <strong>Parents</strong>
              {#each selectedCommit.parents as parent (parent)}
                <span>{parent.slice(0, 12)}</span>
              {/each}
            </div>
          {/if}
          <div class="inspector-files-heading">
            <strong>Changed files</strong>
            <span>{selectedFiles.length}</span>
          </div>
          <div class="inspector-files">
            {#each selectedFiles as file (file.path)}
              <button
                class={{ 'inspector-file': true, selected: selectedPath === file.path }}
                onclick={() => void selectFile(file)}
              >
                <span class="file-change-status">{file.status}</span>
                <span>{file.path}</span>
              </button>
            {:else}
              <div class="inspector-empty">No file changes were found for this commit.</div>
            {/each}
          </div>
          {#if selectedPath}
            <div class="commit-diff-heading" title={selectedPath}>{selectedPath}</div>
            <pre class="commit-diff">
              {#each selectedDiff.split('\n') as line, index (index)}
                <span class={{ added: line.startsWith('+') && !line.startsWith('+++'), removed: line.startsWith('-') && !line.startsWith('---') }}>{line}</span>
              {/each}
            </pre>
          {/if}
        {:else}
          <div class="inspector-placeholder">
            <span>⌁</span>
            <strong>Select a commit</strong>
            <p>Review its parent commits, changed files, and patch.</p>
          </div>
        {/if}
      </aside>
    </div>
  {:else}
    <div class="graph-loading">Open a Git repository to view its history.</div>
  {/if}
</section>

<style>
  .git-graph-view { display: flex; min-width: 0; min-height: 0; flex: 1; flex-direction: column; overflow: hidden; background: var(--editor); color: var(--text); }
  .git-graph-toolbar { display: flex; min-height: 44px; align-items: center; gap: 12px; padding: 0 13px; border-bottom: 1px solid var(--border); }
  .git-graph-toolbar button { border: 1px solid var(--border); border-radius: 4px; padding: 5px 8px; background: var(--panel); color: var(--text-muted); cursor: pointer; }
  .git-graph-toolbar button:hover:not(:disabled) { border-color: var(--accent); color: var(--text); }
  .git-graph-toolbar button:disabled { opacity: .45; }
  .git-graph-title { display: flex; flex-direction: column; gap: 2px; }
  .git-graph-title strong { font-size: 13px; }
  .git-graph-title span { color: var(--text-quiet); font-size: 10px; }
  .graph-head-status { display: flex; align-items: center; gap: 7px; margin-left: auto; color: var(--text-muted); font-size: 11px; }
  .graph-head-status strong { color: var(--accent); font-weight: 600; }
  .graph-head-status > span:last-child { color: var(--text-quiet); }
  .graph-head-status .branch-glyph { color: var(--accent); }
  .refresh-button { flex: none; margin-left: 4px; }
  .git-ref-strip { display: flex; min-height: 35px; align-items: center; gap: 5px; overflow-x: auto; padding: 4px 12px; border-bottom: 1px solid var(--border-subtle); scrollbar-width: thin; }
  .ref-strip-label { flex: none; margin-right: 3px; color: var(--text-quiet); font-size: 9px; font-weight: 700; letter-spacing: .05em; text-transform: uppercase; }
  .tag-label { margin-left: 9px; }
  .ref-pill, .tag-pill { flex: none; border: 1px solid color-mix(in srgb, var(--ref-color, var(--border)) 55%, var(--border)); border-radius: 10px; padding: 2px 7px; color: var(--ref-color, var(--text-muted)); font: 10px var(--mono); white-space: nowrap; }
  .ref-pill.remote { border-style: dashed; opacity: .8; }
  .ref-pill.current { background: color-mix(in srgb, var(--ref-color) 12%, transparent); }
  .tag-pill { border-color: color-mix(in srgb, var(--warning) 55%, var(--border)); color: var(--warning); }
  .git-graph-body { display: flex; min-height: 0; flex: 1; overflow: hidden; }
  .graph-history { position: relative; min-width: 0; flex: 1; overflow: auto; overscroll-behavior: contain; scrollbar-width: thin; }
  .graph-history-inner { position: relative; min-width: 560px; }
  .graph-connections { position: absolute; z-index: 1; top: 0; left: 0; overflow: visible; pointer-events: none; }
  .graph-virtual-rows { position: absolute; right: 0; left: 0; z-index: 0; }
  .graph-commit-row { position: relative; display: flex; width: 100%; min-height: 42px; height: 42px; flex-direction: column; align-items: stretch; justify-content: center; gap: 2px; overflow: hidden; border: 0; border-bottom: 1px solid var(--border-subtle); padding: 3px 10px 3px var(--graph-width); background: transparent; color: var(--text); cursor: pointer; text-align: left; }
  .graph-commit-row:hover { background: color-mix(in srgb, var(--hover) 55%, transparent); }
  .graph-commit-row.selected { background: color-mix(in srgb, var(--accent) 10%, var(--panel)); box-shadow: inset 2px 0 var(--accent); }
  .graph-commit-main, .graph-commit-meta { display: flex; min-width: 0; align-items: center; gap: 8px; }
  .graph-commit-message { overflow: hidden; color: var(--text); font-size: 11px; font-weight: 500; text-overflow: ellipsis; white-space: nowrap; }
  .graph-commit-hash { margin-left: auto; color: var(--text-quiet); font: 10px var(--mono); }
  .graph-commit-meta { color: var(--text-quiet); font-size: 9px; }
  .graph-commit-meta time { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .graph-parent-list { display: flex; gap: 4px; color: var(--text-quiet); font: 9px var(--mono); }
  .graph-row-refs { display: flex; min-width: 0; gap: 4px; overflow: hidden; }
  .graph-row-refs > span { overflow: hidden; border: 1px solid color-mix(in srgb, var(--commit-color) 50%, var(--border)); border-radius: 8px; padding: 0 5px; color: var(--commit-color); font-size: 9px; text-overflow: ellipsis; white-space: nowrap; }
  .merge-badge, .unpushed-badge { flex: none; border-radius: 3px; padding: 1px 4px; background: color-mix(in srgb, var(--warning) 13%, transparent); color: var(--warning); font-size: 8px; letter-spacing: .04em; }
  .unpushed-badge { background: color-mix(in srgb, var(--info) 15%, transparent); color: var(--info); font-size: 10px; }
  .graph-loading, .graph-empty { display: grid; min-height: 120px; flex: 1; place-items: center; padding: 24px; color: var(--text-quiet); text-align: center; }
  .graph-loading-more { position: absolute; right: 8px; bottom: 8px; z-index: 2; border: 1px solid var(--border); border-radius: 12px; padding: 5px 9px; background: var(--panel); color: var(--text-muted); font-size: 10px; }
  .git-graph-error { margin: 8px; border: 1px solid color-mix(in srgb, var(--error) 35%, var(--border)); border-radius: 4px; padding: 8px; color: var(--error); font-size: 11px; overflow-wrap: anywhere; }
  .commit-inspector { display: flex; width: min(34%, 360px); min-width: 250px; flex: none; flex-direction: column; overflow: hidden; border-left: 1px solid var(--border); background: var(--panel); }
  .commit-inspector-heading { padding: 14px 14px 10px; border-bottom: 1px solid var(--border); }
  .inspector-label { display: block; margin-bottom: 5px; color: var(--text-quiet); font-size: 9px; font-weight: 700; letter-spacing: .08em; }
  .commit-inspector-heading > strong { color: var(--accent); font: 12px var(--mono); }
  .commit-inspector-heading p { margin: 8px 0; color: var(--text); font-size: 13px; font-weight: 600; }
  .commit-inspector-heading div, .commit-inspector-heading time { display: block; margin-top: 4px; color: var(--text-quiet); font-size: 10px; overflow-wrap: anywhere; }
  .inspector-parents { display: flex; flex-wrap: wrap; gap: 5px; padding: 8px 12px; border-bottom: 1px solid var(--border-subtle); color: var(--text-muted); font-size: 10px; }
  .inspector-parents strong { flex-basis: 100%; color: var(--text-quiet); }
  .inspector-parents span { font: 10px var(--mono); }
  .inspector-files-heading { display: flex; min-height: 30px; align-items: center; gap: 7px; padding: 0 12px; color: var(--text-muted); font-size: 10px; }
  .inspector-files-heading span { color: var(--text-quiet); }
  .inspector-files { max-height: 150px; overflow: auto; border-bottom: 1px solid var(--border); }
  .inspector-file { display: flex; width: 100%; min-width: 0; align-items: center; gap: 7px; border: 0; padding: 5px 10px; background: transparent; color: var(--text-muted); cursor: pointer; text-align: left; font-size: 10px; }
  .inspector-file:hover, .inspector-file.selected { background: var(--hover); color: var(--text); }
  .inspector-file > span:last-child { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .file-change-status { width: 28px; flex: none; color: var(--warning); font: 9px var(--mono); }
  .inspector-empty { padding: 10px; color: var(--text-quiet); font-size: 10px; }
  .commit-diff-heading { overflow: hidden; padding: 7px 10px; border-bottom: 1px solid var(--border-subtle); color: var(--text-quiet); text-overflow: ellipsis; white-space: nowrap; font: 10px var(--mono); }
  .commit-diff { min-height: 0; flex: 1; overflow: auto; margin: 0; padding: 8px 0; color: var(--text-muted); font: 10px/1.55 var(--mono); tab-size: 4; }
  .commit-diff > span { display: block; min-height: 1em; padding: 0 10px; white-space: pre; }
  .commit-diff > span.added { background: color-mix(in srgb, #36865b 17%, transparent); color: #91d6a4; }
  .commit-diff > span.removed { background: color-mix(in srgb, #a3424a 17%, transparent); color: #e9949a; }
  .inspector-placeholder { display: flex; min-height: 180px; flex: 1; flex-direction: column; align-items: center; justify-content: center; padding: 20px; color: var(--text-quiet); text-align: center; }
  .inspector-placeholder > span { color: var(--accent); font-size: 24px; }
  .inspector-placeholder strong { margin-top: 8px; color: var(--text-muted); }
  .inspector-placeholder p { max-width: 210px; font-size: 11px; line-height: 1.5; }
  @media (max-width: 900px) { .commit-inspector { width: 300px; min-width: 240px; } .graph-history-inner { min-width: 420px; } }
  @media (max-width: 700px) { .commit-inspector { width: 40%; min-width: 190px; } }
</style>
