import { describe, expect, it } from 'vitest';
import { completionItemsFromResponse, normalizeLspSnippet } from './completion';

describe('LSP completion list defaults', () => {
  it('normalizes LSP tab-stop shorthand for CodeMirror snippets', () => {
    expect(normalizeLspSnippet('call($1, $2)$0')).toBe('call(${1}, ${2})${0}');
    expect(normalizeLspSnippet('$1name')).toBe('${1}name');
    expect(normalizeLspSnippet('print(\\$1)')).toBe('print($1)');
    expect(normalizeLspSnippet('call(\\\\$1)')).toBe('call(\\${1})');
    expect(normalizeLspSnippet('\\${1}')).toBe('$\\{1}');
  });

  it('inherits plain default edit ranges and completion format fields', () => {
    const range = {
      start: { line: 2, character: 4 },
      end: { line: 2, character: 6 },
    };
    const [item] = completionItemsFromResponse({
      itemDefaults: {
        editRange: range,
        insertTextFormat: 2,
        commitCharacters: ['.', '('],
      },
      items: [{ label: 'method', textEditText: 'method(${1:value})' }],
    });

    expect(item.textEdit).toEqual({ range, newText: 'method(${1:value})' });
    expect(item.insertTextFormat).toBe(2);
    expect(item.commitCharacters).toEqual(['.', '(']);
  });

  it('preserves insert and replace ranges from default InsertReplaceEdit data', () => {
    const insert = {
      start: { line: 0, character: 2 },
      end: { line: 0, character: 4 },
    };
    const replace = {
      start: { line: 0, character: 2 },
      end: { line: 0, character: 7 },
    };
    const [item] = completionItemsFromResponse({
      itemDefaults: { editRange: { insert, replace } },
      items: [{ label: 'cout', textEditText: 'cout' }],
    });

    expect(item.textEdit).toEqual({ insert, replace, newText: 'cout' });
  });

  it('keeps item-level fields ahead of defaults and accepts array responses', () => {
    const [item] = completionItemsFromResponse({
      itemDefaults: {
        editRange: {
          start: { line: 0, character: 0 },
          end: { line: 0, character: 3 },
        },
        insertTextFormat: 2,
      },
      items: [{
        label: 'print',
        insertText: 'print',
        insertTextFormat: 1,
        textEdit: {
          range: {
            start: { line: 0, character: 0 },
            end: { line: 0, character: 3 },
          },
          newText: 'print',
        },
      }],
    });

    expect(item.insertTextFormat).toBe(1);
    expect(item.textEdit).toMatchObject({ newText: 'print' });
    expect(completionItemsFromResponse([{ label: 'fallback' }])).toEqual([{ label: 'fallback' }]);
    expect(completionItemsFromResponse({ items: 'invalid' })).toEqual([]);
  });
});
