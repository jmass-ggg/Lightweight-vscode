import { fireEvent, render, waitFor } from '@testing-library/svelte';
import { expect, it, vi } from 'vitest';
import { currentCompletions } from '@codemirror/autocomplete';
import { redo, undo } from '@codemirror/commands';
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

apiMock.lspOpenDocument.mockResolvedValue({
  language: 'cpp',
  label: 'clangd',
  installed: true,
  commandPath: '/usr/bin/clangd',
  installationHint: '',
});
apiMock.lspChangeDocument.mockResolvedValue(undefined);
apiMock.lspCloseDocument.mockResolvedValue(undefined);
apiMock.lspCancelRequest.mockResolvedValue(undefined);

function sourceFile(content: string, path = '/workspace/main.cpp') {
  const name = path.split('/').at(-1) || path;
  return {
    path,
    name,
    content,
    savedContent: content,
    dirty: false,
    cursor: 0,
    language: path.endsWith('.rs') ? 'Rust' : path.endsWith('.py') ? 'Python' : 'C++',
    externalChange: false,
  };
}

function cppCompletion(start: number, end: number, label = 'cout') {
  return {
    items: [
      {
        label,
        filterText: label,
        insertText: label,
        textEdit: {
          range: {
            start: { line: 0, character: start },
            end: { line: 0, character: end },
          },
          newText: label,
        },
      },
    ],
  };
}

it('mounts an editable CodeMirror surface and reports typed changes', async () => {
  const onChange = vi.fn();
  const { container } = render(CodeEditor, {
    props: {
      file: {
        path: null,
        name: 'Untitled',
        content: '',
        savedContent: '',
        dirty: false,
        cursor: 0,
        language: 'Plain Text',
        externalChange: false,
      },
      onChange,
    },
  });

  const editor = container.querySelector<HTMLElement>('.cm-content');
  expect(editor).not.toBeNull();
  expect(editor?.getAttribute('contenteditable')).toBe('true');

  editor!.textContent = 'hello';
  await fireEvent.input(editor!, { inputType: 'insertText', data: 'hello' });
  await waitFor(() => expect(onChange).toHaveBeenCalledWith(null, 'hello'));
});

it('keeps typing state local and sends only incremental LSP changes', async () => {
  vi.clearAllMocks();
  apiMock.lspOpenDocument.mockResolvedValue({
    language: 'cpp',
    label: 'clangd',
    installed: true,
    commandPath: '/usr/bin/clangd',
    installationHint: '',
  });
  apiMock.lspChangeDocument.mockResolvedValue(undefined);
  const onChange = vi.fn();
  const onDirty = vi.fn();
  const { container, unmount } = render(CodeEditor, {
    props: {
      file: sourceFile('int value = 0;'),
      onChange,
      onDirty,
    },
  });
  const dom = container.querySelector<HTMLElement>('.cm-editor')!;
  const view = EditorView.findFromDOM(dom)!;

  await waitFor(() => expect(apiMock.lspOpenDocument).toHaveBeenCalled());
  await new Promise((resolve) => setTimeout(resolve, 0));
  apiMock.lspChangeDocument.mockClear();
  view.dispatch({
    changes: { from: view.state.doc.length, insert: ';' },
    selection: { anchor: view.state.doc.length + 1 },
  });

  expect(onDirty).toHaveBeenCalledWith('/workspace/main.cpp');
  expect(onChange).not.toHaveBeenCalled();
  await waitFor(() => expect(apiMock.lspChangeDocument).toHaveBeenCalledTimes(1));
  expect(apiMock.lspChangeDocument.mock.calls[0]).toHaveLength(4);
  expect(apiMock.lspChangeDocument.mock.calls[0][3]).toEqual([{
    range: {
      start: { line: 0, character: 14 },
      end: { line: 0, character: 14 },
    },
    text: ';',
  }]);

  unmount();
});

it.each([
  { typed: 'std::', completion: 'cout', start: 5, end: 5, path: '/workspace/main.cpp', accept: 'Tab' },
  { typed: 'std::co', completion: 'cout', start: 5, end: 7, path: '/workspace/main.cpp', accept: 'Enter' },
  { typed: 'std::cou', completion: 'cout', start: 5, end: 8, path: '/workspace/main.cpp', accept: 'Tab' },
  { typed: 'std::', completion: 'vector', start: 5, end: 5, path: '/workspace/main.cpp', accept: 'Enter' },
  { typed: 'std::co', completion: 'count', start: 5, end: 7, path: '/workspace/main.cpp', accept: 'Tab' },
  { typed: 'object.', completion: 'member', start: 7, end: 7, path: '/workspace/main.cpp', accept: 'Enter' },
  { typed: 'Vec::', completion: 'new', start: 5, end: 5, path: '/workspace/main.rs', accept: 'Tab' },
  { typed: 'pri', completion: 'print', start: 0, end: 3, path: '/workspace/main.py', accept: 'Enter' },
])(
  'accepts $completion for "$typed" with $accept and preserves text outside the edit range',
  async ({ typed, completion, start, end, path, accept }) => {
    vi.clearAllMocks();
    apiMock.lspOpenDocument.mockResolvedValue({
      language: path.endsWith('.rs') ? 'rust' : path.endsWith('.py') ? 'python' : 'cpp',
      label: path.endsWith('.rs') ? 'rust-analyzer' : path.endsWith('.py') ? 'Pyright' : 'clangd',
      installed: true,
      commandPath: '/usr/bin/clangd',
      installationHint: '',
    });
    apiMock.lspChangeDocument.mockResolvedValue(undefined);
    apiMock.lspCloseDocument.mockResolvedValue(undefined);
    apiMock.lspCancelRequest.mockResolvedValue(undefined);
    apiMock.lspCompletion.mockResolvedValueOnce({
      items: [{
        ...cppCompletion(start, end, completion).items[0],
        label: completion,
        insertText: completion,
        textEdit: {
          range: {
            start: { line: 0, character: start },
            end: { line: 0, character: end },
          },
          newText: completion,
        },
      }],
    });
    const { container } = render(CodeEditor, { props: { file: sourceFile(typed, path) } });
    const editor = container.querySelector<HTMLElement>('.cm-content');
    expect(editor).not.toBeNull();
    editor!.focus();

    await fireEvent.keyDown(editor!, { key: 'End', code: 'End' });
    await fireEvent.keyDown(editor!, {
      key: ' ',
      code: 'Space',
      ctrlKey: true,
    });

    await waitFor(() => expect(apiMock.lspCompletion).toHaveBeenCalled());
    await waitFor(() => expect(container.querySelector('.cm-tooltip-autocomplete')).not.toBeNull());
    await fireEvent.keyDown(editor!, { key: accept, code: accept });

    const expected = `${typed.slice(0, start)}${completion}${typed.slice(end)}`;
    await waitFor(() => expect(editor!.textContent).toBe(expected));
    expect(container.querySelector('.cm-tooltip-autocomplete')).toBeNull();
  },
);

it('uses CompletionList default edit ranges for Tab acceptance', async () => {
  vi.clearAllMocks();
  apiMock.lspOpenDocument.mockResolvedValue({
    language: 'cpp',
    label: 'clangd',
    installed: true,
    commandPath: '/usr/bin/clangd',
    installationHint: '',
  });
  apiMock.lspChangeDocument.mockResolvedValue(undefined);
  apiMock.lspCloseDocument.mockResolvedValue(undefined);
  apiMock.lspCancelRequest.mockResolvedValue(undefined);
  apiMock.lspCompletion.mockResolvedValueOnce({
    itemDefaults: {
      editRange: {
        start: { line: 0, character: 5 },
        end: { line: 0, character: 7 },
      },
      commitCharacters: ['.'],
    },
    items: [{ label: 'cout', textEditText: 'cout' }],
  });
  const { container } = render(CodeEditor, {
    props: { file: sourceFile('std::co') },
  });
  const editor = container.querySelector<HTMLElement>('.cm-content')!;
  editor.focus();
  await fireEvent.keyDown(editor, { key: 'End', code: 'End' });
  await fireEvent.keyDown(editor, { key: ' ', code: 'Space', ctrlKey: true });
  await waitFor(() => expect(container.querySelector('.cm-tooltip-autocomplete')).not.toBeNull());
  const view = EditorView.findFromDOM(editor)!;
  await waitFor(() =>
    expect(currentCompletions(view.state)[0]?.commitCharacters).toEqual(['.']),
  );
  await fireEvent.keyDown(editor, { key: 'Tab', code: 'Tab' });

  await waitFor(() => expect(editor.textContent).toBe('std::cout'));
  expect(container.querySelector('.cm-tooltip-autocomplete')).toBeNull();
});

it('applies a snippet and its additional edits as one undoable completion', async () => {
  vi.clearAllMocks();
  apiMock.lspOpenDocument.mockResolvedValue({
    language: 'typescript',
    label: 'typescript-language-server',
    installed: true,
    commandPath: '/usr/bin/typescript-language-server',
    installationHint: '',
  });
  apiMock.lspChangeDocument.mockResolvedValue(undefined);
  apiMock.lspCloseDocument.mockResolvedValue(undefined);
  apiMock.lspCancelRequest.mockResolvedValue(undefined);
  apiMock.lspCompletion.mockResolvedValueOnce({
    items: [{
      label: 'fn',
      insertTextFormat: 2,
      textEdit: {
        range: {
          start: { line: 0, character: 0 },
          end: { line: 0, character: 3 },
        },
        newText: 'function ${1:name}() { return \\$1 + \\${2}; }$0',
      },
      additionalTextEdits: [{
        range: {
          start: { line: 1, character: 0 },
          end: { line: 1, character: 0 },
        },
        newText: 'const configured = true;\n',
      }],
    }],
  });
  const initial = 'fun\n';
  const { container } = render(CodeEditor, {
    props: { file: sourceFile(initial, '/workspace/main.ts') },
  });
  const content = container.querySelector<HTMLElement>('.cm-content')!;
  content.focus();
  await fireEvent.keyDown(content, { key: 'End', code: 'End' });
  await fireEvent.keyDown(content, { key: ' ', code: 'Space', ctrlKey: true });
  await waitFor(() => expect(container.querySelector('.cm-tooltip-autocomplete')).not.toBeNull());
  await fireEvent.keyDown(content, { key: 'Enter', code: 'Enter' });

  const view = EditorView.findFromDOM(content);
  expect(view).not.toBeNull();
  await waitFor(() =>
    expect(view!.state.doc.toString()).toBe(
      'function name() { return $1 + ${2}; }\nconst configured = true;\n',
    ),
  );
  expect(view!.state.sliceDoc(view!.state.selection.main.from, view!.state.selection.main.to))
    .toBe('name');

  expect(undo(view!)).toBe(true);
  expect(view!.state.doc.toString()).toBe(initial);
  expect(redo(view!)).toBe(true);
  expect(view!.state.doc.toString()).toBe(
    'function name() { return $1 + ${2}; }\nconst configured = true;\n',
  );
});
