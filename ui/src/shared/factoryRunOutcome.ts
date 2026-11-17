import type { components } from '../../.generated/api/schema';

/** The server's resolved outcome supersedes the technical completed state. */
export function factoryRunOutcome(
  run: Pick<components['schemas']['FactoryRunSummaryResource'], 'state' | 'diagnostics'>,
): string {
  return run.state === 'completed' ? (run.diagnostics.completion?.outcome ?? run.state) : run.state;
}
