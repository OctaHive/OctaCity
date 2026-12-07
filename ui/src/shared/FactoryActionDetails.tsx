import { Link } from 'react-router-dom';
import type { FactoryActionItem } from '../api/factoryActions';
import { usePresentation } from '../app/presentation/PresentationProvider';
import { FactoryActionMaterials } from './FactoryActionMaterials';
import { useDraftRowKeys } from './useDraftRowKeys';
import { FactoryPublicCheckDiagnostics } from './FactoryPublicCheckDiagnostics';
import { preparationFailureMessages } from './preparationFailureMessages';

const checks = ['correctness', 'maintainability', 'public_tests', 'security'] as const;

/** Only the server's closed, frozen explanation enters this card; no input JSON or process logs. */
export function FactoryActionDetails({
  action,
  association,
}: {
  action: FactoryActionItem['action'];
  association?:
    | {
        project_id: string;
        issue_id: string;
        work_id: string;
      }
    | null
    | undefined;
}) {
  const { t } = usePresentation();
  const instructions = action.context?.instructions ?? [];
  const instructionKeys = useDraftRowKeys(instructions);
  if (action.kind.kind !== 'respond') return null;
  const binding = action.kind.binding;
  const canApprove = binding
    ? binding.operation !== 'escalation'
    : action.kind.outcomes.some(({ kind }) => kind === 'success');
  const review = action.context?.review_checks;
  const codeReview = review !== undefined && Object.keys(review).length > 0;
  const legacyReview =
    binding?.operation === 'escalation' &&
    Object.keys(binding.outcomes).length === 1 &&
    'abort' in binding.outcomes &&
    checks.some((check) => review?.[check] !== undefined);
  const explainedFailure = action.context?.public_check_failures?.some(
    (failure) => failure.diagnostic || failure.blocker_reason,
  );

  return (
    <section aria-label={t('factoryActions.explanation')}>
      <h3>{t('factoryActions.explanation')}</h3>
      <p>{t('factoryActions.noDeadline')}</p>
      {action.context?.preparation_failure ? (
        <p>{t(preparationFailureMessages[action.context.preparation_failure])}</p>
      ) : explainedFailure ? null : review?.public_tests === 'indeterminate' ? (
        <p>{t('factoryActions.publicCauseNotRetained')}</p>
      ) : instructions.length === 0 && Object.values(review ?? {}).includes('indeterminate') ? (
        <p>{t('factoryActions.reviewUncertain')}</p>
      ) : null}
      <FactoryPublicCheckDiagnostics failures={action.context?.public_check_failures} />
      {legacyReview ? <p>{t('factoryActions.retainedClosureOnly')}</p> : null}
      {instructions.map((instruction, index) => (
        <p key={instructionKeys[index]}>{instruction}</p>
      ))}
      <ul>
        {checks.map((check) => {
          const status = action.context?.review_checks[check];
          return status ? (
            <li key={check}>
              {t(`factoryActions.check.${check}`)}: {t(`factoryActions.checkStatus.${status}`)}
            </li>
          ) : null;
        })}
      </ul>
      {action.context?.sources.length ? (
        <>
          <h4>{t('factoryActions.materials')}</h4>
          <ul>
            {action.context.sources.map((source) => (
              <li key={source.record_digest}>
                <Link
                  to={`/factory/${encodeURIComponent(action.run_id)}?diagnostic=node-attempts&diagnostic_id=${encodeURIComponent(source.node_attempt_id)}&node_attempt_id=${encodeURIComponent(source.node_attempt_id)}`}
                >
                  {source.node} · {t('factoryActions.openSource')}
                </Link>
              </li>
            ))}
          </ul>
        </>
      ) : null}
      {association && action.context && action.context.sources.length > 0 ? (
        <FactoryActionMaterials
          key={`${action.run_id}:${action.node_attempt_id}`}
          projectId={association.project_id}
          issueId={association.issue_id}
          workId={action.work_id}
          records={action.context.sources.map((source) => source.record_digest)}
          codeReview={codeReview}
          candidate={action.candidate}
          canApprove={canApprove}
        />
      ) : codeReview || action.candidate ? (
        <p>{t(canApprove ? 'factoryActions.patchMissing' : 'factoryActions.patchUnavailable')}</p>
      ) : null}
    </section>
  );
}
