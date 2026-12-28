import { describe, expect, it } from 'vitest';
import { lspPositionForOffset, offsetForPosition } from './lsp';

describe('LSP and CodeMirror positions', () => {
  it('converts CodeMirror UTF-16 offsets to zero-based LSP positions', () => {
    const document = '// 😀\nstd::co';
    const offset = document.indexOf('std::co') + 'std::co'.length;

    expect(lspPositionForOffset(document, offset)).toEqual({ line: 1, character: 7 });
  });

  it('maps supplementary Unicode characters without counting UTF-8 bytes', () => {
    const document = 'α😀x';

    expect(offsetForPosition(document, { line: 0, character: 1 })).toBe(1);
    expect(offsetForPosition(document, { line: 0, character: 3 })).toBe(3);
    expect(lspPositionForOffset(document, 3)).toEqual({ line: 0, character: 3 });
  });

  it('clamps positions to CRLF line content without including the carriage return', () => {
    const document = 'α😀x\r\nnext';

    expect(offsetForPosition(document, { line: 0, character: 4 })).toBe(4);
    expect(offsetForPosition(document, { line: 0, character: 99 })).toBe(4);
    expect(lspPositionForOffset(document, 5)).toEqual({ line: 0, character: 4 });
    expect(lspPositionForOffset(document, 6)).toEqual({ line: 1, character: 0 });
  });

  it('clamps negative and out-of-document offsets', () => {
    expect(lspPositionForOffset('', -1)).toEqual({ line: 0, character: 0 });
    expect(offsetForPosition('abc', { line: 0, character: 99 })).toBe(3);
  });
});
