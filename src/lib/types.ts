export interface WorkspaceInfo {
  root: string;
  name: string;
  gitBranch: string | null;
}

export interface GitFileStatus {
  path: string;
  indexStatus: string;
  worktreeStatus: string;
  untracked: boolean;
  conflicted: boolean;
}

export interface GitStatus {
  repositoryRoot: string;
  branch: string | null;
  head: string | null;
  detached: boolean;
  upstream: string | null;
  ahead: number;
  behind: number;
  files: GitFileStatus[];
}

export interface GitBranch {
  name: string;
  commit: string;
  upstream: string | null;
  current: boolean;
  remote: boolean;
  ahead: number;
  behind: number;
}

export interface GitTag {
  name: string;
  commit: string;
}

export interface GitCommit {
  hash: string;
  parents: string[];
  author: string;
  email: string;
  timestamp: string;
  message: string;
  references: string[];
  head: boolean;
  unpushed: boolean;
}

export interface GitLogPage {
  commits: GitCommit[];
  hasMore: boolean;
  nextOffset: number;
}

export interface GitChangedFile {
  path: string;
  status: string;
}

export interface GitOperationResult {
  message: string;
  status: GitStatus;
}

export interface GitHubAccount {
  login: string;
  hostname: string;
  active: boolean;
}

export interface GitHubRepository {
  fullName: string;
  name: string;
  owner: string;
  description: string;
  htmlUrl: string;
  isPrivate: boolean;
  defaultBranch: string;
  updatedAt: string;
}

export interface GitHubPullRequest {
  number: number;
  title: string;
  body: string;
  state: 'open' | 'closed' | string;
  htmlUrl: string;
  createdAt: string;
  updatedAt: string;
  mergedAt: string;
  draft: boolean;
  mergeable: boolean | null;
  mergeableState: string;
  headRef: string;
  headSha: string;
  headRepo: string;
  baseRef: string;
  author: string;
  requestedReviewers: string[];
  assignees: string[];
  labels: string[];
  reviewCommentCount: number;
}

export interface GitHubReview {
  id: number;
  user: string;
  state: string;
  body: string;
  submittedAt: string;
  htmlUrl: string;
}

export interface GitHubReviewComment {
  id: number;
  inReplyToId: number | null;
  user: string;
  body: string;
  path: string;
  line: number | null;
  originalLine: number | null;
  side: string;
  diffHunk: string;
  commitId: string;
  createdAt: string;
  htmlUrl: string;
}

export interface GitHubReviewThreadComment {
  databaseId: number | null;
  body: string;
  createdAt: string;
  url: string;
  author: { login: string } | null;
  replyTo: { databaseId: number | null } | null;
}

export interface GitHubReviewThread {
  id: string;
  isResolved: boolean;
  isOutdated: boolean;
  path: string;
  line: number | null;
  originalLine: number | null;
  comments: { nodes: GitHubReviewThreadComment[] };
}

export interface GitHubCheckRun {
  id: number;
  name: string;
  status: string;
  conclusion: string;
  htmlUrl: string;
  startedAt: string;
  completedAt: string;
}

export interface GitHubLinkedItem {
  number: number;
  title: string;
  state: string;
  htmlUrl: string;
  kind: 'pull-request' | 'issue';
}

export interface GitHubPullDetails {
  reviews: GitHubReview[];
  comments: GitHubReviewComment[];
  checks: GitHubCheckRun[];
  linkedItems: GitHubLinkedItem[];
  reviewThreads: GitHubReviewThread[];
  reviewThreadsHasMore: boolean;
  reviewThreadsCursor: string | null;
}

export interface GitHubAssignedIssue {
  number: number;
  title: string;
  body: string;
  state: string;
  htmlUrl: string;
  updatedAt: string;
  author: string;
  assignees: string[];
  labels: string[];
}

export interface FileEntry {
  name: string;
  path: string;
  isDir: boolean;
  size: number;
  gitStatus?: 'modified' | 'added' | 'deleted' | string | null;
}

export interface DirectoryPage {
  entries: FileEntry[];
  nextOffset: number | null;
}

export interface EditorTab {
  path: string | null;
  name: string;
  content: string;
  savedContent: string;
  dirty: boolean;
  cursor: number;
  language: string;
  externalChange: boolean;
}

export interface CursorPosition {
  line: number;
  column: number;
}

export type ThemeName = 'dark' | 'light';

export interface CommandTemplate {
  program: string;
  args: string[];
}

export interface CustomRun {
  name: string;
  extensions: string[];
  build: CommandTemplate | null;
  run: CommandTemplate;
}

export interface AppSettings {
  theme: ThemeName;
  fontSize: number;
  autoSave: boolean;
  terminalFontSize: number;
  agentFontSize: number;
  explorerWidth: number;
  agentWidth: number;
  bottomHeight: number;
  customRuns: CustomRun[];
  extraIgnoredDirectories: string[];
  showHiddenFiles: boolean;
  showGeneratedDirectories: boolean;
  customCommands: Record<string, string>;
  lspIdleSeconds: number;
}

export interface AgentAvailability {
  id: 'claude' | 'codex' | 'gemini';
  label: string;
  installed: boolean;
  commandPath: string | null;
  installationHint: string;
}

export interface TerminalSession {
  id: string;
  kind: 'shell' | 'agent';
  group?: string;
  agentId: string | null;
  title: string;
  cwd: string;
  state: 'running' | 'stopped' | 'closed';
  cols: number;
  rows: number;
  processId: number | null;
}

export type TerminalInfo = TerminalSession;

export interface LspPosition {
  line: number;
  character: number;
}

export interface LspRange {
  start: LspPosition;
  end: LspPosition;
}

export interface LspDiagnostic {
  range: LspRange;
  severity: number | null;
  message: string;
  source: string | null;
  code: string | number | null;
}

export interface EditorDiagnostic extends LspDiagnostic {
  path: string;
  language: string;
  version: number | null;
  lsp: true;
}

export interface LspDiagnosticBatch {
  path: string;
  language: string;
  version: number | null;
  diagnostics: LspDiagnostic[];
}

export interface ProblemItem {
  id: string;
  path: string;
  line: number;
  column: number;
  endLine: number;
  endColumn: number;
  severity: 'error' | 'warning' | 'info' | 'hint';
  message: string;
  source: string;
  language: string;
  origin: 'lsp' | 'compiler';
  version?: number;
  lspDiagnostic?: LspDiagnostic;
}

export interface LspServerStatus {
  language: string;
  label: string;
  installed: boolean;
  commandPath: string | null;
  installationHint: string;
}

export interface LspTextChange {
  range: LspRange;
  text: string;
}

export interface BuildDiagnostic {
  path: string;
  line: number;
  column: number;
  severity: 'error' | 'warning';
  message: string;
  source: string;
}

export interface ProcessMetrics {
  nativeProcessRssKb: number | null;
  platform: string;
}

export interface RunOutputEvent {
  runId: string;
  stage: string;
  stream: string;
  data: string;
}

export interface RunExitEvent {
  runId: string;
  exitCode: number;
  cancelled: boolean;
}

export interface TerminalOutputEvent {
  sessionId: string;
  data: string;
}

export interface TerminalExitEvent {
  sessionId: string;
  exitCode: number;
}

export interface AppErrorPayload {
  code?: string;
  message?: string;
}
