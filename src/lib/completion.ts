export type LspCompletionItem = Record<string, unknown>;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

export function normalizeLspSnippet(value: string): string {
  let normalized = '';
  for (let index = 0; index < value.length; index += 1) {
    const character = value[index];
    if (character === '\\') {
      const next = value[index + 1];
      if (next === '$') {
        if (value[index + 2] === '{') {
          normalized += '$\\{';
          index += 2;
        } else {
          normalized += '$';
          index += 1;
        }
        continue;
      }
      if (next === '\\') {
        normalized += '\\';
        index += 1;
        continue;
      }
      if (next === '}') {
        normalized += '\\}';
        index += 1;
        continue;
      }
    }
    if (character === '$') {
      const tabStop = /^\d+/.exec(value.slice(index + 1))?.[0];
      if (tabStop) {
        normalized += '${' + tabStop + '}';
        index += tabStop.length;
        continue;
      }
    }
    normalized += character;
  }
  return normalized;
}

export function completionItemsFromResponse(response: unknown): LspCompletionItem[] {
  const list = isRecord(response) && Array.isArray(response.items) ? response : null;
  const rawItems: unknown[] = Array.isArray(response)
    ? response
    : list
      ? list.items as unknown[]
      : [];
  const defaults = list && isRecord(list.itemDefaults) ? list.itemDefaults : {};

  return rawItems.flatMap((raw) => {
    if (!isRecord(raw)) return [];
    const item = { ...raw };
    for (const field of ['commitCharacters', 'insertTextFormat', 'insertTextMode', 'data']) {
      if (item[field] === undefined && defaults[field] !== undefined) {
        item[field] = defaults[field];
      }
    }

    if (item.textEdit === undefined && defaults.editRange !== undefined) {
      const text = item.textEditText ?? item.insertText ?? item.label;
      if (typeof text === 'string') {
        const editRange = defaults.editRange;
        const rangeFields = isRecord(editRange) && 'start' in editRange
          ? { range: editRange }
          : isRecord(editRange)
            ? editRange
            : { range: editRange };
        item.textEdit = {
          ...rangeFields,
          newText: text,
        };
      }
    }

    return [item];
  });
}
