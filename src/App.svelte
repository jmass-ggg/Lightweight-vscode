<script lang="ts">
  import { onDestroy, onMount, tick } from 'svelte';
  import { SvelteMap } from 'svelte/reactivity';
  import { api, onLspDiagnostics, onRunExit, onRunOutput, onWorkspaceChanged } from './lib/api';
  import { languageForPath } from './lib/languages';
  import { updateTabContent } from './lib/editor-state';
  import { fontZoomAction } from './lib/shortcuts';
  import {
    CompilerDiagnosticStream,
    mapBuildDiagnostic,
    mapLspDiagnostic,
    mergeProblems,
    replaceProblemsForPath,
  } from './lib/lsp';
  import type { UnlistenFn } from '@tauri-apps/api/event';
  import type {
    AgentAvailability,
    AppSettings,
    CursorPosition,
    EditorTab,
    GitStatus,
    LspDiagnosticBatch,
    ProblemItem,
    ProcessMetrics,
    RunOutputEvent,
    TerminalSession,
    ThemeName,
    WorkspaceInfo,
  } from './lib/types';
  import FileExplorer from './lib/components/FileExplorer.svelte';
  import EditorTabs from './lib/components/EditorTabs.svelte';
  import CodeEditor from './lib/components/CodeEditor.svelte';
  import ProblemsPanel from './lib/components/ProblemsPanel.svelte';
  import TerminalView from './lib/components/TerminalView.svelte';
  import SourceControl from './lib/components/SourceControl.svelte';
  import GitGraph from './lib/components/GitGraph.svelte';
  import GitHubPanel from './lib/components/GitHubPanel.svelte';

  let workspace = $state<WorkspaceInfo | null>(null);
  let tabs = $state<EditorTab[]>([]);
  let activePath = $state<string | null>(null);
  let cursor = $state<CursorPosition>({ line: 1, column: 1 });
  let settings = $state<AppSettings>({
    theme: 'dark',
    fontSize: 14,
    autoSave: false,
    terminalFontSize: 12,
    agentFontSize: 12,
    explorerWidth: 250,
    agentWidth: 400,
    bottomHeight: 250,
    customRuns: [],
    extraIgnoredDirectories: [],
    showHiddenFiles: false,
    showGeneratedDirectories: false,
    customCommands: {},
    lspIdleSeconds: 600,
  });
  let showExplorer = $state(true);
  let showGitPanel = $state(false);
  let showGitHubPanel = $state(false);
  let showGitGraph = $state(false);
  let gitRefreshKey = $state(0);
  let gitStatus = $state<GitStatus | null>(null);
  let showAgents = $state(true);
  let showBottom = $state(false);
  let bottomTab = $state<'terminal' | 'problems' | 'output'>('terminal');
  let activeQuickPanel = $state<'terminal' | 'agents'>('terminal');
  let explorerWidth = $state(250);
  let agentWidth = $state(400);
  let bottomHeight = $state(250);
  let dragging = $state<'explorer' | 'agents' | 'bottom' | null>(null);
  let findRequest = $state(0);
  let replaceRequest = $state(0);
  let searchOpen = $state(false);
  let searchQuery = $state('');
  let searchResults = $state<Array<{ path: string; name: string; isDir: boolean }>>([]);
  let commandOpen = $state(false);
  let paletteQuery = $state('');
  let commandActions = $state<Array<{ name: string; run: () => void }>>([]);
  let fileError = $state('');
  let notice = $state('');
  let output = $state('');
  let runId = $state('');
  let running = $state(false);
  let startingRun = $state(false);
  let pendingRunEvents: RunOutputEvent[] = [];
  let queuedRunOutput: RunOutputEvent[] = [];
  let runOutputTimer: ReturnType<typeof setTimeout> | undefined;
  let compilerStreams = new Map<string, CompilerDiagnosticStream>();
  let metrics = $state<ProcessMetrics | null>(null);
  let agentAvailability = $state<AgentAvailability[]>([]);
  let agentSessions = $state<TerminalSession[]>([]);
  let terminalSessions = $state<TerminalSession[]>([]);
  let agentKind = $state('claude');
  let agentCwd = $state('');
  let allowSharedAgents = $state(false);
  let problems = $state<ProblemItem[]>([]);
  let lspStatus = $state<{ language: string; state: string; hint: string }>({
    language: '',
    state: '',
    hint: '',
  });
  let diagnosticsByPath = new SvelteMap<string, LspDiagnosticBatch>();
  const pendingLspDiagnostics = new Map<string, LspDiagnosticBatch>();
  let lspDiagnosticTimer: ReturnType<typeof setTimeout> | undefined;
  let quickFixProblem = $state<ProblemItem | null>(null);
  let quickFixActions = $state<unknown[]>([]);
  let editorRef = $state<CodeEditor | null>(null);
  let statusTimer: ReturnType<typeof setTimeout> | undefined;
  let fontSizeSaveTimer: ReturnType<typeof setTimeout> | undefined;
  let autoSaveTimers = new Map<string, ReturnType<typeof setTimeout>>();
  let unlisteners: UnlistenFn[] = [];
  let workspaceListener: UnlistenFn | undefined;
  let menuOpen = $state(false);
  let saveInProgress = $state(false);
  let fileOpenGeneration = 0;

  let activeTab = $derived(tabs.find((tab) => tab.path === activePath) || null);
  let documentSnapshots = $derived.by(() =>
    tabs
      .filter((tab): tab is EditorTab & { path: string } => tab.path !== null)
      .map((tab) => [tab.path, tab.content] as [string, string]),
  );
  let totalErrors = $derived(problems.filter((problem) => problem.severity === 'error').length);
  let totalWarnings = $derived(problems.filter((problem) => problem.severity === 'warning').length);
  let currentLanguage = $derived(
    activeTab?.path ? languageForPath(activeTab.path).label : 'Plain Text',
  );
  let breadcrumbParts = $derived.by(() => {
    if (!activeTab?.path || !workspace?.root) return [];
    const relative = activeTab.path.startsWith(workspace.root)
      ? activeTab.path.slice(workspace.root.length).replace(/^[/\\]/, '')
      : activeTab.path;
    return relative.split(/[\\/]/).filter(Boolean);
  });
  let rootName = $derived(workspace?.name || 'No Folder');

  function setNotice(message: string) {
    notice = message;
    if (statusTimer) clearTimeout(statusTimer);
    statusTimer = setTimeout(() => (notice = ''), 5000);
  }

  function focusOnAttach(node: HTMLInputElement) {
    node.focus();
  }

  function setError(message: string) {
    fileError = message;
    setNotice(message);
  }

  function markTabDirty(path: string | null) {
    const index = tabs.findIndex((tab) => tab.path === path);
    if (index < 0) return;
    scheduleAutoSave(path);
    if (!tabs[index].dirty) {
      tabs = tabs.map((tab, tabIndex) =>
        tabIndex === index ? { ...tab, dirty: true } : tab,
      );
    }
  }

  const autoSaveDelayMs = 900;

  function clearAutoSave(path?: string) {
    if (path !== undefined) {
      const timer = autoSaveTimers.get(path);
      if (timer) clearTimeout(timer);
      autoSaveTimers.delete(path);
      return;
    }
    for (const timer of autoSaveTimers.values()) clearTimeout(timer);
    autoSaveTimers.clear();
  }

  function scheduleAutoSave(path: string | null) {
    if (!settings.autoSave || !path) return;
    clearAutoSave(path);
    const timer = setTimeout(() => {
      autoSaveTimers.delete(path);
      const tab = tabs.find((item) => item.path === path);
      if (!settings.autoSave || !tab?.dirty) return;
      if (saveInProgress) {
        scheduleAutoSave(path);
        return;
      }
      void saveTab(tab, false, true);
    }, autoSaveDelayMs);
    autoSaveTimers.set(path, timer);
  }

  function flushActiveEditorState() {
    const snapshot = editorRef?.flushDocument();
    if (!snapshot) return null;
    const index = tabs.findIndex((tab) => tab.path === snapshot.path);
    if (index >= 0 && tabs[index].cursor !== snapshot.cursor) {
      tabs = tabs.map((tab, tabIndex) =>
        tabIndex === index ? { ...tab, cursor: snapshot.cursor } : tab,
      );
    }
    return snapshot;
  }

  function activatePath(path: string | null) {
    if (path !== activePath) flushActiveEditorState();
    activePath = path;
  }

  async function loadWorkspace(path: string) {
    try {
      workspace = await api.openWorkspace(path);
      agentCwd = workspace.root;
      gitRefreshKey += 1;
      showGitGraph = false;
      showBottom = false;
      setNotice(`Opened ${workspace.root}`);
    } catch (error) {
      setError(error instanceof Error ? error.message : 'Could not open this project.');
    }
  }

  async function chooseWorkspace() {
    try {
      const path = await api.chooseWorkspace();
      if (path) await loadWorkspace(path);
    } catch (error) {
      setError(error instanceof Error ? error.message : 'Folder picker is unavailable.');
    }
  }

  async function openFile(path: string) {
    const generation = ++fileOpenGeneration;
    const existing = tabs.find((tab) => tab.path === path);
    if (existing) {
      activatePath(path);
      return;
    }
    try {
      const content = await api.readFile(path);
      const name = path.split(/[\\/]/).at(-1) || path;
      const language = languageForPath(path).label;
      const tab: EditorTab = {
        path,
        name,
        content,
        savedContent: content,
        dirty: false,
        cursor: 0,
        language,
        externalChange: false,
      };
      if (!tabs.some((item) => item.path === path)) tabs = [...tabs, tab];
      if (generation === fileOpenGeneration) activatePath(path);
      diagnosticsByPath.set(path, diagnosticsByPath.get(path) || { path, language: language.toLowerCase(), version: null, diagnostics: [] });
    } catch (error) {
      setError(error instanceof Error ? error.message : `Could not open ${path}.`);
    }
  }

  function updateContent(path: string | null, content: string) {
    tabs = updateTabContent(tabs, path, content);
  }

  function updateCursor(path: string | null, offset: number, position: CursorPosition) {
    void path;
    void offset;
    if (cursor.line !== position.line || cursor.column !== position.column) cursor = position;
  }

  async function saveTab(tab: EditorTab | null, saveAs = false, automatic = false) {
    if (!tab) return;
    if (saveInProgress) {
      if (automatic && tab.dirty) scheduleAutoSave(tab.path);
      return;
    }
    if (tab.path) clearAutoSave(tab.path);
    saveInProgress = true;
    const currentDocument = tab.path === activePath ? editorRef?.flushDocument() : null;
    const contentToSave =
      currentDocument?.path === tab.path ? currentDocument.content : tab.content;
    try {
      if (saveAs || !tab.path) {
        const path = await api.saveFileAs(tab.name, contentToSave);
        if (!path) return;
        tabs = tabs.map((item) =>
          item.path === tab.path && item.name === tab.name
            ? {
                ...item,
                path,
                name: path.split(/[\\/]/).at(-1) || item.name,
                savedContent: contentToSave,
                dirty: item.content !== contentToSave,
              }
            : item,
        );
        activatePath(path);
      } else {
        const latest = tabs.find((item) => item.path === tab.path);
        if (!latest) return;
        const diskContent = await api.readFile(tab.path);
        if (automatic && !settings.autoSave) return;
        if (diskContent !== latest.savedContent && diskContent !== contentToSave) {
          if (automatic) {
            tabs = tabs.map((item) =>
              item.path === tab.path ? { ...item, externalChange: true } : item,
            );
            setNotice(`Auto-save paused for ${tab.name}: the file changed outside Lumen.`);
            return;
          }
          const overwrite = window.confirm(
            `${tab.name} changed on disk after it was opened. Overwrite the disk version with your editor contents?`,
          );
          if (!overwrite) {
            tabs = tabs.map((item) =>
              item.path === tab.path ? { ...item, externalChange: true } : item,
            );
            return;
          }
        }
        const savedPath = await api.writeFile(tab.path, contentToSave, diskContent);
        tabs = tabs.map((item) =>
          item.path === tab.path
            ? {
                ...item,
                savedContent: contentToSave,
                dirty: item.content !== contentToSave,
                externalChange: false,
              }
            : item,
        );
        if (!automatic) setNotice(`Saved ${savedPath.split(/[\\/]/).at(-1)}`);
      }
    } catch (error) {
      const code = (error as { code?: string } | null)?.code;
      if (code === 'FILE_CHANGED' && tab.path) {
        tabs = tabs.map((item) =>
          item.path === tab.path ? { ...item, externalChange: true } : item,
        );
      }
      setError(error instanceof Error ? error.message : 'Could not save this file.');
    } finally {
      saveInProgress = false;
    }
  }

  async function saveActive() {
    await saveTab(activeTab);
  }

  async function saveAll() {
    for (const tab of tabs) {
      if (tab.dirty) await saveTab(tab);
    }
  }

  function closeTab(path: string | null) {
    if (path) clearAutoSave(path);
    if (activePath === path) flushActiveEditorState();
    const tab = tabs.find((item) => item.path === path);
    if (tab?.dirty && !window.confirm(`Discard unsaved changes in ${tab.name}?`)) return;
    const remaining = tabs.filter((item) => item.path !== path);
    tabs = remaining;
    if (activePath === path) activatePath(remaining.at(-1)?.path || null);
    if (tab?.path) {
      diagnosticsByPath.delete(tab.path);
      problems = problems.filter((problem) => problem.path !== tab.path);
    }
  }

  function closeActiveTab() {
    closeTab(activePath);
  }

  function switchTab(direction = 1) {
    if (!tabs.length) return;
    const index = tabs.findIndex((tab) => tab.path === activePath);
    const next = (index + direction + tabs.length) % tabs.length;
    activatePath(tabs[next].path);
  }

  function createUntitled() {
    if (tabs.some((tab) => tab.path === null)) {
      activatePath(null);
      void tick().then(() => editorRef?.focusEditor());
      return;
    }
    const name = 'Untitled';
    const tab: EditorTab = {
      path: null,
      name,
      content: '',
      savedContent: '',
      dirty: false,
      cursor: 0,
      language: 'Plain Text',
      externalChange: false,
    };
    tabs = [...tabs, tab];
    activatePath(null);
    void tick().then(() => editorRef?.focusEditor());
  }

  async function openQuickSearch() {
    searchOpen = true;
    searchQuery = '';
    searchResults = [];
    await updateSearch();
  }

  async function updateSearch() {
    if (!workspace || searchQuery.trim().length < 1) {
      searchResults = [];
      return;
    }
    try {
      searchResults = await api.searchWorkspace(searchQuery, 300);
    } catch {
      searchResults = [];
    }
  }

  function openSearchResult(path: string) {
    searchOpen = false;
    void openFile(path);
  }

  function applyLspBatch(batch: LspDiagnosticBatch) {
    if (!tabs.some((tab) => tab.path === batch.path)) return;
    const current = diagnosticsByPath.get(batch.path);
    const pending = pendingLspDiagnostics.get(batch.path);
    const latestVersion = pending?.version ?? current?.version;
    if (
      latestVersion !== null &&
      latestVersion !== undefined &&
      batch.version !== null &&
      batch.version < latestVersion
    ) return;
    pendingLspDiagnostics.set(batch.path, batch);
    if (!lspDiagnosticTimer) {
      lspDiagnosticTimer = setTimeout(flushLspDiagnostics, 48);
    }
  }

  function flushLspDiagnostics() {
    lspDiagnosticTimer = undefined;
    if (!pendingLspDiagnostics.size) return;
    const batches = [...pendingLspDiagnostics.values()];
    pendingLspDiagnostics.clear();
    let nextProblems = problems;
    for (const batch of batches) {
      if (!tabs.some((tab) => tab.path === batch.path)) continue;
      const current = diagnosticsByPath.get(batch.path);
      if (
        current?.version !== null &&
        current?.version !== undefined &&
        batch.version !== null &&
        batch.version < current.version
      ) continue;
      diagnosticsByPath.set(batch.path, batch);
      const items = batch.diagnostics.map((diagnostic) =>
        mapLspDiagnostic(batch.path, batch.language, diagnostic, batch.version),
      );
      nextProblems = replaceProblemsForPath(
        nextProblems,
        batch.path,
        items,
        (item) => item.origin === 'lsp',
      );
    }
    if (nextProblems !== problems) problems = nextProblems;
  }

  function receiveRunOutput(event: RunOutputEvent) {
    if (!runId) {
      if (startingRun) {
        pendingRunEvents.push(event);
        if (pendingRunEvents.length > 256) pendingRunEvents.splice(0, pendingRunEvents.length - 256);
      }
      return;
    }
    if (event.runId !== runId) return;
    queuedRunOutput.push(event);
    if (!runOutputTimer) runOutputTimer = setTimeout(flushRunOutput, 16);
  }

  function flushRunOutput() {
    runOutputTimer = undefined;
    if (!queuedRunOutput.length) return;
    const events = queuedRunOutput;
    queuedRunOutput = [];
    const outputChunks: string[] = [];
    const mappedProblems: ProblemItem[] = [];
    for (const event of events) {
      outputChunks.push(event.data);
      const key = `${event.runId}\0${event.stage}\0${event.stream}`;
      let stream = compilerStreams.get(key);
      if (!stream) {
        stream = new CompilerDiagnosticStream(event.stage);
        compilerStreams.set(key, stream);
      }
      mappedProblems.push(...stream.push(event.data).flatMap((item) => {
        const path = resolveDiagnosticPath(item.path, workspace?.root || '');
        if (!path) return [];
        return [mapBuildDiagnostic(path, item.line, item.column, item.severity, item.message, item.source)];
      }));
    }
    const text = outputChunks.join('');
    output = (output + text).slice(-500_000);
    if (mappedProblems.length) problems = mergeProblems(problems, mappedProblems);
  }

  function addCompilerProblems(parsed: ReturnType<CompilerDiagnosticStream['push']>) {
    const mapped = parsed
      .map((item) => {
        const path = resolveDiagnosticPath(item.path, workspace?.root || '');
        if (!path) return null;
        return mapBuildDiagnostic(path, item.line, item.column, item.severity, item.message, item.source);
      })
      .filter((item): item is ProblemItem => item !== null);
    if (mapped.length) problems = mergeProblems(problems, mapped);
  }

  function flushCompilerDiagnostics(forRunId: string) {
    const prefix = `${forRunId}\0`;
    for (const [key, stream] of compilerStreams) {
      if (!key.startsWith(prefix)) continue;
      addCompilerProblems(stream.flush());
      compilerStreams.delete(key);
    }
  }

  function resolveDiagnosticPath(path: string, root: string): string | null {
    if (/^(?:[A-Za-z]:[\\/]|\/)/.test(path)) return path;
    if (root) return `${root.replace(/[\\/]$/, '')}/${path.replace(/^[\\/]/, '')}`;
    return null;
  }

  async function runActive() {
    if (!activeTab) return;
    if (running) {
      setNotice('A program is already running. Stop it before starting another.');
      return;
    }
    if (activeTab.dirty) {
      await saveTab(activeTab);
      if (tabs.find((tab) => tab.path === activePath)?.dirty) return;
    }
    const path = tabs.find((tab) => tab.path === activePath)?.path;
    if (!path) {
      setNotice('Save this file to a project before running it.');
      return;
    }
    showBottom = true;
    bottomTab = 'output';
    output = '';
    problems = problems.filter((item) => item.origin !== 'compiler');
    compilerStreams = new Map();
    pendingRunEvents = [];
    queuedRunOutput = [];
    if (runOutputTimer) clearTimeout(runOutputTimer);
    runOutputTimer = undefined;
    startingRun = true;
    running = true;
    try {
      runId = await api.runFile(path);
      startingRun = false;
      const queued = pendingRunEvents;
      pendingRunEvents = [];
      for (const event of queued) {
        if (event.runId === runId) queuedRunOutput.push(event);
      }
      if (queuedRunOutput.length && !runOutputTimer) runOutputTimer = setTimeout(flushRunOutput, 16);
      setNotice('Build and run started.');
    } catch (error) {
      startingRun = false;
      running = false;
      pendingRunEvents = [];
      queuedRunOutput = [];
      if (runOutputTimer) clearTimeout(runOutputTimer);
      runOutputTimer = undefined;
      setError(error instanceof Error ? error.message : 'Could not start the program.');
    }
  }

  async function stopRun() {
    if (!runId) return;
    try {
      await api.stopRun(runId);
      setNotice('Stop requested.');
    } catch (error) {
      setError(error instanceof Error ? error.message : 'Could not stop the program.');
    }
  }

  async function navigateProblem(
    path: string,
    line: number,
    column: number,
    endLine = line,
    endColumn = column + 1,
  ) {
    if (!tabs.some((tab) => tab.path === path)) {
      await openFile(path);
    }
    if (!tabs.some((tab) => tab.path === path)) return;
    activatePath(path);
    await tick();
    await editorRef?.navigateTo(line, column, endLine, endColumn);
    activeQuickPanel = 'terminal';
  }

  async function fixWithAi(problem: ProblemItem) {
    if (activePath === problem.path) flushActiveEditorState();
    if (!agentAvailability.length) {
      try {
        agentAvailability = await api.availableAgents();
      } catch {
        agentAvailability = [];
      }
    }
    const installed = agentAvailability.filter((agent) => agent.installed);
    if (!installed.length) {
      setError(agentAvailability.map((agent) => agent.installationHint).join('\n'));
      return;
    }
    const names = installed.map((agent) => `${agent.label} (${agent.id})`).join('\n');
    const choice = window.prompt(`Choose an installed agent:\n${names}\n\nEnter its id:`, agentKind);
    if (!choice || !installed.some((agent) => agent.id === choice)) return;
    agentKind = choice;
    agentCwd = workspace?.root || '';
    showAgents = true;
    try {
      agentSessions = await api.terminalGroupList('agents');
      const existing = agentSessions.find(
        (session) => session.state === 'running' && session.agentId === agentKind && session.cwd === agentCwd,
      );
      if (existing) {
        setNotice('Choose the active agent terminal to provide this diagnostic context.');
        activeQuickPanel = 'agents';
        return;
      }
      const content = activeTab?.path === problem.path ? activeTab.content : await api.readFile(problem.path);
      const lines = content.split('\n');
      const start = Math.max(0, problem.line - 5);
      const context = lines
        .slice(start, Math.min(lines.length, problem.line + 4))
        .map((line, index) => `${start + index + 1}: ${line}`)
        .join('\n');
      const contextMessage = `Please inspect this diagnostic and suggest a fix. Do not change files until I approve.\n\nFile: ${problem.path}\nLine: ${problem.line}, column ${problem.column}\nSeverity: ${problem.severity}\nSource: ${problem.source}\nDiagnostic: ${problem.message}\n\nNearby code:\n${context}\n`;
      if (!window.confirm(`Start ${installed.find((agent) => agent.id === agentKind)?.label} in ${agentCwd} with this diagnostic context?`)) return;
      const session = await api.startAgent(agentKind, agentCwd, allowSharedAgents, 100, 30);
      agentSessions = [...agentSessions, session];
      activeQuickPanel = 'agents';
      setNotice('Agent started. Review and send the diagnostic context in its terminal.');
      void api.terminalWrite(session.id, `${contextMessage}\n`);
    } catch (error) {
      setError(error instanceof Error ? error.message : 'Could not start the AI fix session.');
    }
  }

  async function quickFix(problem: ProblemItem) {
    if (activePath !== problem.path) await openFile(problem.path);
    if (!tabs.some((tab) => tab.path === problem.path)) return;
    activatePath(problem.path);
    await tick();
    quickFixProblem = problem;
    quickFixActions = [];
    await editorRef?.requestQuickFix(problem);
  }

  function showQuickFixes(problem: ProblemItem, actions: unknown[]) {
    quickFixProblem = problem;
    quickFixActions = actions;
  }

  async function executeQuickFix(action: unknown) {
    if (!quickFixProblem) return;
    await editorRef?.applyCodeAction(quickFixProblem, action);
    quickFixActions = [];
    quickFixProblem = null;
  }

  async function startShellFor(path: string, group: 'terminal' | 'agents') {
    agentCwd = path;
    if (group === 'terminal') {
      showBottom = true;
      bottomTab = 'terminal';
      activeQuickPanel = 'terminal';
      try {
        const session = await api.startGroupedShell(path, 'terminal', 100, 30);
        terminalSessions = [...terminalSessions, session];
      } catch (error) {
        setError(error instanceof Error ? error.message : 'Could not start a terminal in this folder.');
      }
    } else {
      showAgents = true;
      activeQuickPanel = 'agents';
      const choice = window.prompt('Which agent should open?', agentKind);
      if (choice) agentKind = choice;
    }
  }

  async function loadSettings() {
    try {
      settings = await api.getSettings();
      explorerWidth = settings.explorerWidth;
      agentWidth = settings.agentWidth;
      bottomHeight = settings.bottomHeight;
      document.documentElement.dataset.theme = settings.theme;
    } catch {
      // Defaults keep the web preview usable without Tauri IPC.
    }
  }

  async function persistSettings() {
    settings = {
      ...settings,
      explorerWidth,
      agentWidth,
      bottomHeight,
    };
    try {
      await api.saveSettings(settings);
    } catch {
      // The panel remains usable if settings storage is unavailable.
    }
  }

  function changeFontSize(amount: number) {
    const fontSize = Math.max(9, Math.min(32, settings.fontSize + amount));
    if (fontSize === settings.fontSize) return;
    settings = { ...settings, fontSize };
    if (fontSizeSaveTimer) clearTimeout(fontSizeSaveTimer);
    fontSizeSaveTimer = setTimeout(() => {
      fontSizeSaveTimer = undefined;
      void persistSettings();
    }, 180);
  }

  function changePanelFontSize(group: 'terminal' | 'agents', amount: number) {
    const key = group === 'terminal' ? 'terminalFontSize' : 'agentFontSize';
    const fontSize = Math.max(8, Math.min(32, settings[key] + amount));
    if (fontSize === settings[key]) return;
    settings = { ...settings, [key]: fontSize };
    if (fontSizeSaveTimer) clearTimeout(fontSizeSaveTimer);
    fontSizeSaveTimer = setTimeout(() => {
      fontSizeSaveTimer = undefined;
      void persistSettings();
    }, 180);
  }

  async function toggleAutoSave() {
    const autoSave = !settings.autoSave;
    settings = { ...settings, autoSave };
    if (autoSave) {
      for (const tab of tabs) {
        if (tab.dirty && tab.path) scheduleAutoSave(tab.path);
      }
    } else {
      clearAutoSave();
    }
    await persistSettings();
  }

  async function signInToGitHub() {
    try {
      const session = await api.startGroupedShell(workspace?.root || null, 'terminal', 100, 30);
      showBottom = true;
      bottomTab = 'terminal';
      await tick();
      await api.terminalWrite(session.id, 'gh auth login --hostname github.com --web\n');
      setNotice('Complete GitHub sign-in in the Terminal panel, then refresh accounts.');
    } catch (error) {
      setError(error instanceof Error ? error.message : 'Could not start GitHub sign-in.');
    }
  }

  async function navigateGitHubComment(path: string, line: number, column = 1) {
    if (!workspace || path.startsWith('/') || path.startsWith('\\')) return;
    const parts = path.split(/[\\/]/).filter(Boolean);
    if (parts.some((part) => part === '.' || part === '..')) return;
    const separator = workspace.root.includes('\\') ? '\\' : '/';
    const root = workspace.root.replace(/[\\/]+$/, '');
    await navigateProblem(
      `${root}${separator}${parts.join(separator)}`,
      Math.max(1, line),
      Math.max(1, column),
    );
  }

  function beginResize(kind: 'explorer' | 'agents' | 'bottom', event: PointerEvent) {
    event.preventDefault();
    dragging = kind;
    const startX = event.clientX;
    const startY = event.clientY;
    const startExplorerWidth = explorerWidth;
    const startAgentWidth = agentWidth;
    const startBottomHeight = bottomHeight;
    const onMove = (move: PointerEvent) => {
      if (dragging === 'explorer') {
        explorerWidth = Math.max(
          180,
          Math.min(420, startExplorerWidth + move.clientX - startX),
        );
      }
      if (dragging === 'agents') {
        agentWidth = Math.max(
          300,
          Math.min(700, startAgentWidth - move.clientX + startX),
        );
      }
      if (dragging === 'bottom') {
        bottomHeight = Math.max(
          150,
          Math.min(600, startBottomHeight - move.clientY + startY),
        );
      }
    };
    const onUp = () => {
      dragging = null;
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
      void persistSettings();
    };
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
  }

  function resizeByKeyboard(kind: 'explorer' | 'agents' | 'bottom', event: KeyboardEvent) {
    const step = event.shiftKey ? 40 : 10;
    if (kind === 'explorer' && ['ArrowLeft', 'ArrowRight'].includes(event.key)) {
      explorerWidth = Math.max(
        180,
        Math.min(420, explorerWidth + (event.key === 'ArrowRight' ? step : -step)),
      );
    } else if (kind === 'agents' && ['ArrowLeft', 'ArrowRight'].includes(event.key)) {
      agentWidth = Math.max(
        300,
        Math.min(700, agentWidth + (event.key === 'ArrowLeft' ? step : -step)),
      );
    } else if (kind === 'bottom' && ['ArrowUp', 'ArrowDown'].includes(event.key)) {
      bottomHeight = Math.max(
        150,
        Math.min(600, bottomHeight + (event.key === 'ArrowUp' ? step : -step)),
      );
    } else {
      return;
    }
    event.preventDefault();
    void persistSettings();
  }

  function commandList() {
    commandActions = [
      { name: 'File: Open Folder…', run: () => void chooseWorkspace() },
      { name: 'File: Save', run: () => void saveActive() },
      { name: 'File: Save All', run: () => void saveAll() },
      { name: 'File: New File', run: createUntitled },
      { name: 'View: Toggle Explorer', run: () => (showExplorer = !showExplorer) },
      { name: 'View: Toggle Source Control', run: () => {
        showGitPanel = !showGitPanel;
        showExplorer = !showGitPanel;
      } },
      { name: 'View: Git Graph', run: () => (showGitGraph = true) },
      { name: 'View: Toggle AI Agents', run: () => (showAgents = !showAgents) },
      { name: 'View: Toggle Terminal', run: () => (showBottom = !showBottom) },
      { name: 'Run: Build and Run', run: () => void runActive() },
      { name: 'Run: Stop', run: () => void stopRun() },
      { name: 'Editor: Find', run: () => (findRequest += 1) },
      { name: 'Editor: Replace', run: () => (replaceRequest += 1) },
      { name: 'Settings: Toggle Theme', run: () => void toggleTheme() },
      { name: `Settings: Turn Auto Save ${settings.autoSave ? 'Off' : 'On'}`, run: () => void toggleAutoSave() },
    ];
    commandOpen = true;
    paletteQuery = '';
  }

  async function toggleTheme() {
    settings = { ...settings, theme: settings.theme === 'dark' ? 'light' : 'dark' };
    document.documentElement.dataset.theme = settings.theme;
    await persistSettings();
  }

  function handleGlobalKeydown(event: KeyboardEvent) {
    const target = event.target as HTMLElement | null;
    const fontZoom = fontZoomAction(event);
    if (fontZoom) {
      event.preventDefault();
      const delta = fontZoom === 'increase-font' ? 1 : -1;
      if (target?.closest('.agents-pane')) {
        changePanelFontSize('agents', delta);
      } else if (target?.closest('.bottom-pane .terminal-view')) {
        changePanelFontSize('terminal', delta);
      } else {
        changeFontSize(delta);
      }
      return;
    }
    if (event.key === 'Escape') {
      searchOpen = false;
      commandOpen = false;
      menuOpen = false;
      return;
    }
    if (event.ctrlKey && event.key === ' ' && activeTab) return;
    const inTerminal = Boolean(target?.closest('.xterm'));
    const inEditor = Boolean(target?.closest('.cm-editor'));
    const toggleTerminal = event.ctrlKey && event.key.toLowerCase() === 'j';
    if (inTerminal && !event.altKey && event.key !== 'F5' && !toggleTerminal) return;
    if (event.ctrlKey && event.altKey && event.key.toLowerCase() === 'a') {
      event.preventDefault();
      showAgents = !showAgents;
      return;
    }
    if (event.ctrlKey && event.key.toLowerCase() === 'j') {
      event.preventDefault();
      showBottom = !showBottom;
      if (showBottom) bottomTab = 'terminal';
      return;
    }
    if (event.ctrlKey && event.key.toLowerCase() === 'b') {
      event.preventDefault();
      showExplorer = !showExplorer;
      return;
    }
    if (event.ctrlKey && event.shiftKey && event.key.toLowerCase() === 'p') {
      event.preventDefault();
      commandList();
      return;
    }
    if (event.ctrlKey && !event.shiftKey && event.key.toLowerCase() === 'p') {
      event.preventDefault();
      void openQuickSearch();
      return;
    }
    if (event.ctrlKey && event.shiftKey && event.key.toLowerCase() === 'n') {
      event.preventDefault();
      createUntitled();
      return;
    }
    if (event.ctrlKey && event.shiftKey && event.key.toLowerCase() === 't') {
      event.preventDefault();
      showBottom = true;
      bottomTab = 'terminal';
      void api.startGroupedShell(workspace?.root || null, 'terminal', 100, 30).then((session) => {
        terminalSessions = [...terminalSessions, session];
      }).catch((error) => setError(error instanceof Error ? error.message : 'Could not start terminal.'));
      return;
    }
    if (event.key === 'F5' && event.shiftKey) {
      event.preventDefault();
      void stopRun();
      return;
    }
    if (event.key === 'F5') {
      event.preventDefault();
      void runActive();
      return;
    }
    if (event.ctrlKey && event.key.toLowerCase() === 'w') {
      event.preventDefault();
      closeActiveTab();
      return;
    }
    if (event.ctrlKey && event.key === 'Tab') {
      event.preventDefault();
      switchTab(event.shiftKey ? -1 : 1);
      return;
    }
    if (event.ctrlKey && event.key.toLowerCase() === 's') {
      event.preventDefault();
      void saveTab(activeTab, event.shiftKey);
      return;
    }
    if (event.ctrlKey && event.key.toLowerCase() === 'f') {
      event.preventDefault();
      findRequest += 1;
      return;
    }
    if (event.ctrlKey && event.key.toLowerCase() === 'h') {
      event.preventDefault();
      replaceRequest += 1;
      return;
    }
    if (!inEditor && event.ctrlKey && event.key.toLowerCase() === '.') return;
  }

  function handleResize() {
    if (dragging) return;
    void persistSettings();
  }

  function quickFixLabel(action: unknown, index: number): string {
    const item = action as { title?: string; kind?: string };
    return item.title || item.kind || `Code action ${index + 1}`;
  }

  async function refreshMetrics() {
    try {
      metrics = await api.metricsSnapshot();
    } catch {
      metrics = null;
    }
  }

  onMount(() => {
    if (tabs.length === 0) createUntitled();
    void loadSettings();
    void refreshMetrics();
    if (import.meta.env.DEV) {
      const developmentQuery = new URLSearchParams(window.location.search);
      const developmentWorkspace = developmentQuery.get('workspace');
      if (developmentWorkspace) void loadWorkspace(developmentWorkspace);
      if (developmentQuery.get('view') === 'git-graph') showGitGraph = true;
      if (developmentQuery.get('view') === 'source-control') {
        showGitPanel = true;
        showExplorer = false;
      }
    }
    const interval = window.setInterval(() => void refreshMetrics(), 15_000);
    void api.workspaceInfo().then((info) => {
      if (info) {
        workspace = info;
        agentCwd = info.root;
        gitRefreshKey += 1;
      }
    }).catch(() => {});
    void api.availableAgents().then((items) => (agentAvailability = items)).catch(() => {});
    void onLspDiagnostics(applyLspBatch).then((unlisten) => unlisteners.push(unlisten));
    void onRunOutput(receiveRunOutput).then((unlisten) => unlisteners.push(unlisten));
    void onRunExit((event) => {
      if (event.runId !== runId) return;
      if (runOutputTimer) clearTimeout(runOutputTimer);
      runOutputTimer = undefined;
      flushRunOutput();
      flushCompilerDiagnostics(event.runId);
      running = false;
      startingRun = false;
      runId = '';
      setNotice(`Program exited with code ${event.exitCode}${event.cancelled ? ' (stopped)' : ''}.`);
    }).then((unlisten) => unlisteners.push(unlisten));
    void onWorkspaceChanged((paths) => {
      if (paths.length) gitRefreshKey += 1;
      for (const path of paths) {
        const tab = tabs.find((item) => item.path === path);
        if (!tab) continue;
        void api.readFile(path).then((content) => {
          const latest = tabs.find((item) => item.path === path);
          if (!latest) return;
          if (latest.dirty) {
            tabs = tabs.map((item) => item.path === path ? { ...item, externalChange: true } : item);
          } else {
            tabs = tabs.map((item) =>
              item.path === path
                ? { ...item, content, savedContent: content, externalChange: false }
                : item,
            );
          }
        }).catch(() => {});
      }
    }).then((unlisten) => {
      workspaceListener = unlisten;
      unlisteners.push(unlisten);
    });
    const resetInterval = () => window.clearInterval(interval);
    window.addEventListener('resize', handleResize);
    return () => {
      resetInterval();
      window.removeEventListener('resize', handleResize);
      workspaceListener?.();
      for (const unlisten of unlisteners) unlisten();
      if (statusTimer) clearTimeout(statusTimer);
    };
  });

  onDestroy(() => {
    for (const unlisten of unlisteners) unlisten();
    clearAutoSave();
    if (statusTimer) clearTimeout(statusTimer);
    if (fontSizeSaveTimer) clearTimeout(fontSizeSaveTimer);
    if (runOutputTimer) clearTimeout(runOutputTimer);
    if (lspDiagnosticTimer) clearTimeout(lspDiagnosticTimer);
  });

  $effect(() => {
    if (settings.theme) document.documentElement.dataset.theme = settings.theme;
  });

  $effect(() => {
    const activeLanguage = activeTab?.path ? languageForPath(activeTab.path).id : '';
    if (lspStatus.language && activeLanguage !== lspStatus.language) {
      lspStatus = { language: '', state: '', hint: '' };
    }
  });
</script>

<svelte:window onkeydown={handleGlobalKeydown} />

<div class={{ 'app-shell': true, light: settings.theme === 'light' }}>
  <header class="titlebar">
    <button class="brand" title="Lumen Editor">
      <span class="brand-mark">L</span>
      <span>LUMEN</span>
    </button>
    <div class="menubar">
      <div class="menu-item">
        <button onclick={() => (menuOpen = !menuOpen)}>File</button>
        {#if menuOpen}
          <div class="top-menu">
            <button onclick={() => void chooseWorkspace()}>Open Folder…</button>
            <button onclick={createUntitled}>New File</button>
            <button onclick={() => void saveActive()}>Save</button>
            <button onclick={() => void saveTab(activeTab, true)}>Save As…</button>
            <button
              role="menuitemcheckbox"
              aria-checked={settings.autoSave}
              onclick={() => void toggleAutoSave()}
            >Auto Save after 0.9 s {settings.autoSave ? '✓' : '○'}</button>
          </div>
        {/if}
      </div>
      <button onclick={() => (findRequest += 1)}>Edit</button>
      <button onclick={() => (showBottom = !showBottom)}>View</button>
      <button onclick={() => void runActive()}>Run</button>
      <button onclick={() => void toggleTheme()}>Settings</button>
    </div>
    <div class="title-workspace" title={workspace?.root || ''}>{rootName}</div>
    <div class="title-actions">
      <button class="run-button" disabled={!activeTab || running} onclick={() => void runActive()}><span>▶</span> Run</button>
      {#if running}<button class="stop-button" title="Stop (Shift+F5)" onclick={() => void stopRun()}>■</button>{/if}
    </div>
  </header>

  <main class="workbench">
    <nav class="activity-bar" aria-label="Activity Bar">
      <button
        class={{ 'activity-item': true, active: showExplorer }}
        title="Explorer"
        aria-label="Explorer"
        aria-pressed={showExplorer}
        onclick={() => {
          if (showGitPanel || showGitHubPanel) {
            showGitPanel = false;
            showGitHubPanel = false;
            showExplorer = true;
          } else {
            showExplorer = !showExplorer;
          }
        }}
      >
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 5.5h6l2 2h8v11H4z" /><path d="M4 8h16" /></svg>
      </button>
      <button
        class={{ 'activity-item': true, active: searchOpen }}
        title="Search files by name"
        aria-label="Search files"
        aria-pressed={searchOpen}
        onclick={() => void openQuickSearch()}
      >
        <svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="10.8" cy="10.8" r="6.3" /><path d="m15.5 15.5 4 4" /></svg>
      </button>
      <button
        class={{ 'activity-item': true, active: showGitPanel }}
        title="Source Control"
        aria-label="Source Control"
        aria-pressed={showGitPanel}
        onclick={() => {
          showGitPanel = !showGitPanel;
          showGitHubPanel = false;
          showExplorer = !showGitPanel;
          showGitGraph = false;
        }}
      >
        <svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="6" cy="6" r="2" /><circle cx="18" cy="18" r="2" /><circle cx="18" cy="6" r="2" /><path d="M8 6h4a6 6 0 0 1 6 6v4" /></svg>
      </button>
      <button
        class={{ 'activity-item': true, active: showGitHubPanel }}
        title="GitHub"
        aria-label="GitHub"
        aria-pressed={showGitHubPanel}
        onclick={() => {
          showGitHubPanel = !showGitHubPanel;
          showGitPanel = false;
          showExplorer = !showGitHubPanel;
          showGitGraph = false;
        }}
      >
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 2.4a9.6 9.6 0 0 0-3 18.72c.48.09.65-.21.65-.46v-1.7c-2.65.58-3.21-1.13-3.21-1.13-.44-1.1-1.07-1.39-1.07-1.39-.87-.6.07-.59.07-.59.96.07 1.46.98 1.46.98.86 1.46 2.24 1.04 2.79.8.09-.63.34-1.04.61-1.28-2.12-.24-4.35-1.06-4.35-4.72 0-1.04.37-1.89.98-2.56-.1-.24-.43-1.21.09-2.52 0 0 .8-.26 2.64.98a9.2 9.2 0 0 1 4.8 0c1.83-1.24 2.63-.98 2.63-.98.52 1.31.19 2.28.1 2.52.61.67.97 1.52.97 2.56 0 3.67-2.24 4.48-4.37 4.72.35.3.65.87.65 1.75v2.56c0 .25.17.55.66.46A9.6 9.6 0 0 0 12 2.4Z" /></svg>
      </button>
      <button
        class="activity-item"
        title="Run current file (debugging is not implemented)"
        aria-label="Run current file"
        disabled={!activeTab || running}
        onclick={() => void runActive()}
      >
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="m8 5 11 7-11 7z" /><path d="M5 4v16" /></svg>
      </button>
      <button
        class={{ 'activity-item': true, active: showAgents }}
        title="AI agent sessions"
        aria-label="AI agent sessions"
        aria-pressed={showAgents}
        onclick={() => (showAgents = !showAgents)}
      >
        <svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="8" r="3.2" /><path d="M5.5 19a6.5 6.5 0 0 1 13 0" /><path d="M4 12v4m16-4v4" /></svg>
      </button>
      <div class="activity-spacer"></div>
      <button
        class="activity-item"
        title={`Settings: switch to ${settings.theme === 'dark' ? 'light' : 'dark'} theme`}
        aria-label="Settings: toggle theme"
        onclick={() => void toggleTheme()}
      >
        <svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="3.3" /><path d="M12 2.5v2m0 15v2m9.5-9.5h-2m-15 0h-2m16.2-6.7-1.4 1.4M6.7 17.3l-1.4 1.4m13.4 0-1.4-1.4M6.7 6.7 5.3 5.3" /></svg>
      </button>
    </nav>
    {#if showExplorer || showGitPanel || showGitHubPanel}
      <aside class="explorer-pane" style={`width:${explorerWidth}px`}>
        {#if showGitPanel}
          <SourceControl
            {workspace}
            refreshKey={gitRefreshKey}
            onOpenGraph={() => (showGitGraph = true)}
            onStatus={(status) => {
              gitStatus = status;
              if (workspace && status?.branch && workspace.gitBranch !== status.branch) {
                workspace = { ...workspace, gitBranch: status.branch };
              }
            }}
            onError={setError}
          />
        {:else if showGitHubPanel}
          <GitHubPanel
            {workspace}
            {gitStatus}
            onSignIn={signInToGitHub}
            onNavigateFile={navigateGitHubComment}
            onOpenTerminal={() => {
              showBottom = true;
              bottomTab = 'terminal';
            }}
            onError={setError}
          />
        {:else}
        <FileExplorer
          {workspace}
          selectedPath={activePath}
          showHiddenFiles={settings.showHiddenFiles}
          showGeneratedDirectories={settings.showGeneratedDirectories}
          extraIgnoredDirectories={settings.extraIgnoredDirectories}
          onVisibilityChange={(showHiddenFiles, showGeneratedDirectories) => {
            settings = { ...settings, showHiddenFiles, showGeneratedDirectories };
            void persistSettings();
          }}
          onExtraIgnoredDirectoriesChange={(extraIgnoredDirectories) => {
            settings = { ...settings, extraIgnoredDirectories };
            void persistSettings();
          }}
          onOpenFile={openFile}
          onRenamePath={(oldPath, newPath) => {
            tabs = tabs.map((tab) => tab.path === oldPath ? { ...tab, path: newPath, name: newPath.split(/[\\/]/).at(-1) || tab.name } : tab);
            if (activePath === oldPath) activatePath(newPath);
          }}
          onDeletePath={(path) => {
            tabs = tabs.filter((tab) => tab.path !== path && !tab.path?.startsWith(`${path}/`));
            problems = problems.filter((problem) => problem.path !== path && !problem.path.startsWith(`${path}/`));
            if (activePath === path) activatePath(tabs.at(-1)?.path || null);
          }}
          onOpenWorkspace={chooseWorkspace}
          onOpenTerminal={startShellFor}
          onError={setError}
        />
        {/if}
      </aside>
      <button
        type="button"
        class="resize-handle vertical"
        role="slider"
        aria-orientation="vertical"
        aria-label="Resize file explorer"
        aria-valuemin="180"
        aria-valuemax="420"
        aria-valuenow={explorerWidth}
        tabindex="0"
        onkeydown={(event) => resizeByKeyboard('explorer', event)}
        onpointerdown={(event) => beginResize('explorer', event)}
      ></button>
    {/if}

    <section class="center-pane">
      {#if showGitGraph}
        <GitGraph
          {workspace}
          onBack={() => (showGitGraph = false)}
          onError={setError}
        />
      {:else}
      <div class="editor-topbar">
        <div class="breadcrumb">
          <button onclick={() => void chooseWorkspace()}>{workspace?.name || 'Open a project'}</button>
          {#each breadcrumbParts as part, index (index)}
            <span class="breadcrumb-separator">›</span>
            <span class={{ 'breadcrumb-part': true, current: index === breadcrumbParts.length - 1 }}>{part}</span>
          {/each}
        </div>
        <div class="editor-top-actions">
          <button title="Find (Ctrl+F)" onclick={() => (findRequest += 1)}>⌕</button>
          <button title="Go to file (Ctrl+P)" onclick={() => void openQuickSearch()}>⇧</button>
        </div>
      </div>
      <EditorTabs
        {tabs}
        {activePath}
        onSelect={activatePath}
        onClose={closeTab}
      />
      {#if activeTab}
        <div class="editor-host">
          <CodeEditor
            bind:this={editorRef}
            file={activeTab}
            fontSize={settings.fontSize}
            theme={settings.theme as ThemeName}
            {findRequest}
            {replaceRequest}
            diagnosticBatch={problems}
            openDocuments={documentSnapshots}
            onChange={updateContent}
            onDirty={markTabDirty}
            onCursor={updateCursor}
              onProblems={() => {}}
              onApplyWorkspaceChanges={async (changes) => {
                for (const [path, content] of changes) {
                  const open = tabs.find((tab) => tab.path === path);
                  if (open) {
                    tabs = tabs.map((tab) =>
                      tab.path === path
                        ? { ...tab, content, dirty: content !== tab.savedContent, externalChange: false }
                        : tab,
                    );
                  } else {
                    await api.writeFile(path, content);
                  }
                }
              }}
            onServerStatus={(language, state, hint) => {
              lspStatus = { language, state, hint: hint || '' };
              if (state === 'missing' || state === 'error') {
                setNotice(`${language}: ${hint || 'Language server unavailable.'}`);
              }
            }}
            onGoTo={(path, line, column) => navigateProblem(path, line, column)}
            onQuickFix={showQuickFixes}
          />
        </div>
      {:else}
        <div class="welcome">
          <div class="welcome-logo">L</div>
          <h1>Code, with room to think.</h1>
          <p>A lightweight workspace for native tools and independent AI agents.</p>
          <div class="welcome-actions">
            <button class="primary-button" onclick={() => void chooseWorkspace()}>Open a project</button>
            <button class="quiet-button" onclick={createUntitled}>New untitled file</button>
          </div>
          <div class="welcome-shortcuts">
            <span><kbd>Ctrl</kbd><kbd>P</kbd> Quick open</span>
            <span><kbd>Ctrl</kbd><kbd>J</kbd> Terminal</span>
            <span><kbd>F5</kbd> Build and run</span>
          </div>
        </div>
      {/if}
      {/if}
      {#if showBottom}
        <button
          type="button"
          class="resize-handle horizontal"
          role="slider"
          aria-orientation="horizontal"
          aria-label="Resize bottom panel"
          aria-valuemin="150"
          aria-valuemax="600"
          aria-valuenow={bottomHeight}
          tabindex="0"
          onkeydown={(event) => resizeByKeyboard('bottom', event)}
          onpointerdown={(event) => beginResize('bottom', event)}
        ></button>
        <section class="bottom-pane" style={`height:${bottomHeight}px`}>
          <header class="bottom-heading">
            <div class="bottom-tabs">
              <button class={{ active: bottomTab === 'terminal' }} onclick={() => (bottomTab = 'terminal')}>Terminal</button>
              <button class={{ active: bottomTab === 'problems' }} onclick={() => (bottomTab = 'problems')}>Problems <span class="tab-count">{problems.length || ''}</span></button>
              <button class={{ active: bottomTab === 'output' }} onclick={() => (bottomTab = 'output')}>Output</button>
            </div>
            <div class="bottom-actions">
              <button title="New terminal (Ctrl+Shift+T)" onclick={() => {
                void api.startGroupedShell(workspace?.root || null, 'terminal', 100, 30).then((session) => {
                  terminalSessions = [...terminalSessions, session];
                  bottomTab = 'terminal';
                }).catch((error) => setError(error instanceof Error ? error.message : 'Could not start terminal.'));
              }}>＋</button>
              <button title="Close bottom panel" onclick={() => (showBottom = false)}>×</button>
            </div>
          </header>
          {#if bottomTab === 'terminal'}
            <TerminalView
              {workspace}
              group="terminal"
              active={showBottom}
              fontSize={settings.terminalFontSize}
              onFontSizeChange={(fontSize) =>
                changePanelFontSize('terminal', fontSize - settings.terminalFontSize)}
              onSessions={(sessions) => (terminalSessions = sessions)}
              onError={setError}
            />
          {:else if bottomTab === 'problems'}
            <ProblemsPanel
              {problems}
              workspaceRoot={workspace?.root || ''}
              onNavigate={navigateProblem}
              onFixWithAgent={fixWithAi}
              onQuickFix={quickFix}
            />
          {:else}
            <div class="output-panel">
              <div class="output-heading">Build Output {#if runId}<span>{runId.slice(0, 8)}</span>{/if}</div>
              <pre>{output || 'Build and run output will appear here.'}</pre>
            </div>
          {/if}
        </section>
      {/if}
    </section>

    {#if showAgents}
      <button
        type="button"
        class="resize-handle vertical"
        role="slider"
        aria-orientation="vertical"
        aria-label="Resize AI workspace"
        aria-valuemin="300"
        aria-valuemax="700"
        aria-valuenow={agentWidth}
        tabindex="0"
        onkeydown={(event) => resizeByKeyboard('agents', event)}
        onpointerdown={(event) => beginResize('agents', event)}
      ></button>
      <aside class="agents-pane" style={`width:${agentWidth}px`}>
        <header class="agent-heading">
          <div>
            <span class="panel-heading-label">AGENTS</span>
          </div>
          <div class="panel-actions">
            <button class="icon-button" title="Choose agent working directory" onclick={async () => {
              const path = await api.pickDirectory();
              if (path) agentCwd = path;
            }}>⌖</button>
            <button class="icon-button" title="New agent session" onclick={() => {
              activeQuickPanel = 'agents';
              document.querySelector<HTMLButtonElement>('.agents-pane .terminal-add')?.click();
            }}>＋</button>
          </div>
        </header>
        <div class="agent-working-directory">
          <span>Working directory</span>
          <button title={agentCwd || workspace?.root || 'Choose a project'}>
            {agentCwd.split(/[\\/]/).at(-1) || workspace?.name || 'Choose folder'}
          </button>
        </div>
        <TerminalView
          {workspace}
          group="agents"
          active={showAgents}
          requestedCwd={agentCwd || workspace?.root || null}
          fontSize={settings.agentFontSize}
          onFontSizeChange={(fontSize) =>
            changePanelFontSize('agents', fontSize - settings.agentFontSize)}
          {agentKind}
          allowSharedWorkspace={allowSharedAgents}
          onSessions={(sessions) => (agentSessions = sessions)}
          onAgents={(agents) => (agentAvailability = agents)}
          onError={setError}
          onActivity={setNotice}
        />
      </aside>
    {/if}
  </main>

  <footer class="statusbar">
    <div class="status-left">
      <span title={gitStatus?.branch || workspace?.gitBranch || ''}>
        {#if gitStatus?.detached}
          ⑂ {(gitStatus.head || '').slice(0, 8)}
        {:else if gitStatus?.branch || workspace?.gitBranch}
          ⑂ {gitStatus?.branch || workspace?.gitBranch}
        {:else}
          ⑂ —
        {/if}
      </span>
      <span>Problems <b>{totalErrors} errors</b> <i>{totalWarnings} warnings</i></span>
    </div>
    <div class="status-right">
      <span>{currentLanguage}</span>
      {#if lspStatus.language}
        <span
          class={{ 'status-lsp-error': lspStatus.state === 'error' || lspStatus.state === 'missing' }}
          title={lspStatus.hint || `${lspStatus.language} language server ${lspStatus.state}`}
        >{lspStatus.language} {lspStatus.state === 'ready' ? 'LSP' : lspStatus.state}</span>
      {/if}
      <span>Ln {cursor.line}, Col {cursor.column}</span>
      <span>UTF-8</span>
      {#if metrics?.nativeProcessRssKb !== null && metrics?.nativeProcessRssKb !== undefined}
        <span title="Resident memory of the main native Lumen process only; excludes WebView, language servers, compilers, agents, and PTY child processes">{(metrics.nativeProcessRssKb / 1024).toFixed(0)} MB native</span>
      {/if}
      <span class="status-ai">{running ? 'Running' : 'Ready'}</span>
    </div>
  </footer>
</div>

{#if searchOpen}
  <div class="modal-backdrop" role="presentation" onclick={(event) => {
    if (event.target === event.currentTarget) searchOpen = false;
  }}>
    <div class="quick-open" role="dialog" aria-label="Quick open" tabindex="-1">
      <input {@attach focusOnAttach} bind:value={searchQuery} oninput={() => void updateSearch()} placeholder="Search project files…" />
      <div class="quick-open-results">
        {#each searchResults as result (result.path)}
          <button onclick={() => openSearchResult(result.path)}>
            <span>{result.isDir ? '▸' : '◈'}</span>
            <span>{result.name}</span>
            <small>{result.path}</small>
          </button>
        {/each}
        {#if searchQuery && !searchResults.length}<div class="empty-results">No matching files.</div>{/if}
      </div>
    </div>
  </div>
{/if}

{#if commandOpen}
  <div class="modal-backdrop" role="presentation" onclick={(event) => {
    if (event.target === event.currentTarget) commandOpen = false;
  }}>
    <div class="quick-open command-palette" role="dialog" aria-label="Command palette" tabindex="-1">
      <input {@attach focusOnAttach} bind:value={paletteQuery} placeholder="Type a command…" />
      <div class="quick-open-results">
        {#each commandActions.filter((item) => item.name.toLowerCase().includes(paletteQuery.toLowerCase())) as action (action.name)}
          <button onclick={() => { commandOpen = false; action.run(); }}><span>›</span><span>{action.name}</span></button>
        {/each}
      </div>
    </div>
  </div>
{/if}

{#if quickFixActions.length && quickFixProblem}
  <div class="modal-backdrop" role="presentation" onclick={(event) => {
    if (event.target === event.currentTarget) quickFixActions = [];
  }}>
    <div class="quick-open fixes-dialog" role="dialog" aria-label="Available code actions" tabindex="-1">
      <div class="dialog-heading">Code actions · {quickFixProblem.path.split(/[\\/]/).at(-1)}:{quickFixProblem.line}</div>
      {#each quickFixActions as action, index}
        <button class="fix-choice" onclick={() => void executeQuickFix(action)}><span>✣</span><span>{quickFixLabel(action, index)}</span></button>
      {/each}
      <p>Review before applying. File edits require confirmation.</p>
    </div>
  </div>
{/if}

{#if notice}
  <div class="toast" role="status">{notice}</div>
{/if}
{#if fileError}
  <div class="error-toast" role="alert">{fileError}<button aria-label="Dismiss" onclick={() => (fileError = '')}>×</button></div>
{/if}
