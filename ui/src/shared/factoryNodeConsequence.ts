import type { components } from '../../.generated/api/schema';
import type { usePresentation } from '../app/presentation/PresentationProvider';

export function factoryNodeConsequence(
  t: ReturnType<typeof usePresentation>['t'],
  step: { node_key: string; flow_run_id: string; cycle_id: string },
  run: string,
  version: number,
  outcome: string,
  candidate?: components['schemas']['FactoryCandidateSubject'] | null,
) {
  const target = t('factory.nodeConsequence', {
    run,
    node: step.node_key,
    flow: step.flow_run_id,
    cycle: step.cycle_id,
    version,
    outcome,
  });
  return candidate
    ? `${target} · ${candidate.exact.repository_id} · ${candidate.exact.base_revision} · ${candidate.candidate_revision}`
    : target;
}
