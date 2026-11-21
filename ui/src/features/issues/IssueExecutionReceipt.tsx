import { Link } from 'react-router-dom';
import { usePresentation } from '../../app/presentation/PresentationProvider';
import type { IssueExecution } from './executionApi';
/** Displays the last retained observation; it never resumes a publication. */
export function ExecutionPreparationStatus({ execution }: { execution: IssueExecution }) {
  const { t } = usePresentation();
  const blocker = execution.state === 'pending' ? execution.preparation_blocker : undefined;
  return (
    <p role={blocker?.kind === 'failed' ? 'alert' : undefined}>
      {blocker?.kind === 'failed'
        ? t(`issues.preparation.${blocker.failure}`)
        : blocker?.kind === 'run_limit'
          ? t('issues.executionRunLimit', {
              active: blocker.active_runs,
              maximum: blocker.max_active_runs,
            })
          : t(
              execution.state === 'pending'
                ? 'issues.executionPending'
                : 'issues.executionAdmitted',
            )}
    </p>
  );
}
/** Preparation and admission describe publication only; Run outcome and business status are separate. */
export function ExecutionReceipt({
  execution,
  currentVersion,
}: {
  execution: IssueExecution;
  currentVersion: number;
}) {
  const { t } = usePresentation();
  return (
    <>
      <ExecutionPreparationStatus execution={execution} />
      <p>{t('issues.executionReview', { version: execution.intent.expected_version })}</p>
      {execution.intent.expected_version !== currentVersion ? (
        <p>{t('issues.executionEarlierRequirements')}</p>
      ) : null}
      {execution.association ? (
        <>
          <p>
            {t('issues.executionAssociation', {
              work: execution.association.work_id,
              run: execution.association.run_id,
            })}
          </p>
          <Link to={`/factory/${encodeURIComponent(execution.association.run_id)}`}>
            {t('issues.openRun')}
          </Link>
        </>
      ) : null}
    </>
  );
}
