import { useId, useState } from 'react';

/** Presentation-only row identities survive field edits and removal of earlier rows. */
export function useDraftRowKeys<T>(
  items: readonly T[],
  logicalKey?: (item: T) => string,
): readonly string[] {
  const rowId = useId();
  const [previous, setPrevious] = useState(() => ({
    items,
    keys: items.map((_, index) => `${rowId}:${index}`),
    next: items.length,
  }));
  const sameLength = previous.items.length === items.length;
  if (sameLength && items.every((item, index) => item === previous.items[index]))
    return previous.keys;
  // Scalar edits have no object identity: retain their row positions at equal length.
  if (sameLength && items.every((item) => item === null || typeof item !== 'object')) {
    setPrevious({ ...previous, items });
    return previous.keys;
  }
  const claimed = new Set<number>();
  const matches = items.map((item) => {
    let index = previous.items.findIndex(
      (candidate, index) => candidate === item && !claimed.has(index),
    );
    // A deletion may rebuild surviving rows too. Use an unambiguous logical key
    // before falling back to positions for ordinary field edits and renames.
    if (index < 0 && logicalKey) {
      const key = logicalKey(item);
      const candidates = previous.items.filter((row) => logicalKey(row) === key);
      const match = previous.items.indexOf(candidates[0]!);
      if (candidates.length === 1 && items.filter((row) => logicalKey(row) === key).length === 1)
        index = match;
    }
    if (index >= 0) claimed.add(index);
    return index;
  });
  let next = previous.next;
  const keys = matches.map((match, index) => {
    if (match >= 0) return previous.keys[match]!;
    if ((!logicalKey || sameLength) && index < previous.keys.length && !claimed.has(index)) {
      claimed.add(index);
      return previous.keys[index]!;
    }
    return `${rowId}:${next++}`;
  });
  setPrevious({ items, keys, next });
  return keys;
}
