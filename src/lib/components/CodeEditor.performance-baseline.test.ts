import { render, waitFor } from '@testing-library/svelte';
import { afterEach, expect, it, vi } from 'vitest';
import { EditorView } from '@codemirror/view';
import CodeEditor from './CodeEditor.svelte';

const { apiMock } = vi.hoisted(() => ({
  apiMock: {
    lspOpenDocument: vi.fn(),
    lspChangeDocument: vi.fn(),
    lspCloseDocument: vi.fn(),
    lspCompletion: vi.fn(),
    lspCancelRequest: vi.fn(),
  },
}));

vi.mock('../api', () => ({ api: apiMock }));

afterEach(() => {
  vi.clearAllMocks();
});

it('profiles editor updates against 1,000 and 10,000 line documents', async () => {
  apiMock.lspOpenDocument.mockResolvedValue({
    language: 'cpp',
    label: 'clangd',
    installed: true,
    commandPath: '/usr/bin/clangd',
    installationHint: '',
  });
  apiMock.lspChangeDocument.mockResolvedValue(undefined);
  apiMock.lspCloseDocument.mockResolvedValue(undefined);
  const samples: Record<number, number[]> = {};

  for (const lineCount of [1_000, 10_000]) {
    const content = Array.from({ length: lineCount }, (_, index) => `int value_${index} = ${index};`).join('\n');
    const { container, unmount } = render(CodeEditor, {
      props: {
        file: {
          path: '/workspace/profile.cpp',
          name: 'profile.cpp',
          content,
          savedContent: content,
          dirty: false,
          cursor: content.length,
          language: 'C++',
          externalChange: false,
        },
        onChange: vi.fn(),
        onCursor: vi.fn(),
      },
    });

    await waitFor(() => expect(EditorView.findFromDOM(container.querySelector('.cm-editor')!)).not.toBeNull());
    const view = EditorView.findFromDOM(container.querySelector('.cm-editor')!)!;
    view.dispatch({ selection: { anchor: view.state.doc.length } });
    samples[lineCount] = [];
    for (let index = 0; index < 150; index += 1) {
      const started = performance.now();
      view.dispatch({
        changes: { from: view.state.doc.length, insert: 'x' },
        selection: { anchor: view.state.doc.length + 1 },
      });
      samples[lineCount].push(performance.now() - started);
    }
    unmount();
  }

  const summarize = (values: number[]) => {
    const sorted = [...values].sort((a, b) => a - b);
    return {
      medianMs: Number(sorted[Math.floor(sorted.length * 0.5)].toFixed(3)),
      p95Ms: Number(sorted[Math.floor(sorted.length * 0.95)].toFixed(3)),
      maxMs: Number(Math.max(...sorted).toFixed(3)),
    };
  };
  console.log('EDITOR_TYPING_BASELINE', {
    '1000 lines': summarize(samples[1_000]),
    '10000 lines': summarize(samples[10_000]),
  });
});
