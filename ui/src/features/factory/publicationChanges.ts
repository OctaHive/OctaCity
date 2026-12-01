import type { FactoryConfigurationDetails, FactoryFlowDetails } from './api';

type Publication = FactoryConfigurationDetails | FactoryFlowDetails;

function content(publication: Publication) {
  return 'flow' in publication ? publication.flow : publication.configuration;
}

function fields(value: unknown): Map<string, unknown> | null {
  return value !== null && typeof value === 'object' ? new Map(Object.entries(value)) : null;
}

/** Compares the published payloads by JSON pointer, including settings omitted in overview cards. */
export function publicationChanges(base: Publication, current: Publication): string {
  const lines: string[] = [];
  function compare(before: unknown, after: unknown, path: string) {
    if (before === after) return;
    const previous = fields(before);
    const next = fields(after);
    if (previous && next && Array.isArray(before) === Array.isArray(after)) {
      for (const key of new Set([...previous.keys(), ...next.keys()])) {
        const segment = key.replaceAll('~', '~0').replaceAll('/', '~1');
        compare(previous.get(key), next.get(key), `${path}/${segment}`);
      }
    } else {
      if (before !== undefined) lines.push(`- ${path} = ${JSON.stringify(before)}`);
      if (after !== undefined) lines.push(`+ ${path} = ${JSON.stringify(after)}`);
    }
  }
  compare(content(base), content(current), '');
  return lines.join('\n');
}
