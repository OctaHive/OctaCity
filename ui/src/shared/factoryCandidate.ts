import type { components } from '../../.generated/api/schema';

type Candidate = components['schemas']['FactoryCandidateSubject'];

export function sameFactoryCandidate(
  left: Candidate | null | undefined,
  right: Candidate | null | undefined,
): boolean {
  return (
    left != null &&
    right != null &&
    left.candidate_revision === right.candidate_revision &&
    left.changeset_digest === right.changeset_digest &&
    left.exact.project_id === right.exact.project_id &&
    left.exact.repository_id === right.exact.repository_id &&
    left.exact.base_revision === right.exact.base_revision
  );
}
