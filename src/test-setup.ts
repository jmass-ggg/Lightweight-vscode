import '@testing-library/svelte';

if (typeof Range !== 'undefined' && !Range.prototype.getClientRects) {
  const emptyRect = {
    x: 0,
    y: 0,
    top: 0,
    right: 0,
    bottom: 0,
    left: 0,
    width: 0,
    height: 0,
    toJSON: () => ({}),
  } as DOMRect;
  Object.defineProperties(Range.prototype, {
    getClientRects: { value: () => [] },
    getBoundingClientRect: { value: () => emptyRect },
  });
}
