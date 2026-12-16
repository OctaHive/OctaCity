import type { components } from '../../.generated/api/schema';
import { useDraftRowKeys } from './useDraftRowKeys';
import styles from './FactoryPublicCheckDiagnostics.module.css';
import { usePresentation } from '../app/presentation/PresentationProvider';
import { preparationFailureMessages } from './preparationFailureMessages';

type RunCompletion = NonNullable<
  components['schemas']['FactoryRunSummaryResource']['diagnostics']['completion']
>;
export type CompletionChecks = Pick<
  RunCompletion,
  | 'command_status'
  | 'preparation_failure'
  | 'public_check_failures'
  | 'triage_review_reason'
  | 'publication_failure'
>;

/** Displays the server's classified reason without interpreting its original payload. */
export function FactoryCompletionCheckDiagnostics({
  checks,
  terminal,
}: {
  checks?: CompletionChecks | undefined;
  terminal?: string;
}) {
  const { t } = usePresentation();
  if (!checks) return null;
  const {
    preparation_failure,
    public_check_failures,
    triage_review_reason,
    publication_failure,
    command_status,
  } = checks;
  const hasBlocker = public_check_failures?.some((check) => check.blocker_reason);
  let reason: string | undefined;
  if (triage_review_reason) reason = t(`triageResult.value.${triage_review_reason}`);
  else if (publication_failure) reason = t(`factory.publicationFailure.${publication_failure}`);
  else if (preparation_failure && (!hasBlocker || preparation_failure !== 'check_execution_failed'))
    reason = t(preparationFailureMessages[preparation_failure]);
  else if (!hasBlocker) {
    if (command_status === 'environment_unavailable') reason = t('factory.environmentUnavailable');
    else if (command_status === 'needs_input') reason = t('factory.verificationNeedsInput');
    else if (terminal === 'pr_rework_inputs_unavailable')
      reason = t('factory.prReworkInputsUnavailable');
    else if (terminal === 'pr_rework_head_mismatch') reason = t('factory.prReworkHeadMismatch');
    else if (terminal) reason = t('factory.terminalReached', { terminal });
  }
  return (
    <>
      {reason ? <p>{reason}</p> : null}
      <FactoryPublicCheckDiagnostics failures={public_check_failures} />
    </>
  );
}

/** Public, producer-redacted observations. React renders report text without interpreting markup. */
export function FactoryPublicCheckDiagnostics({
  failures,
}: {
  failures?: readonly components['schemas']['FactoryPublicCheckDiagnostic'][] | undefined;
}) {
  const { t } = usePresentation();
  const keys = useDraftRowKeys(failures ?? []);
  if (!failures?.length) return null;
  return (
    <section aria-label={t('factoryActions.checkFailures')}>
      <h4>{t('factoryActions.checkFailures')}</h4>
      <ul>
        {failures.map((failure, index) => (
          <li key={keys[index]} className={styles.entry}>
            <code>{failure.command}</code>
            <p>
              {failure.exit_code === -1
                ? t('factoryActions.checkNotStarted')
                : t('factoryActions.checkExitCode', { code: failure.exit_code })}
            </p>
            {failure.blocker_reason ? (
              <p>{t(`factoryActions.checkBlocker.${failure.blocker_reason}`)}</p>
            ) : null}
            {failure.diagnostic || !failure.blocker_reason ? (
              <p>{failure.diagnostic ?? t('factoryActions.checkExplanationMissing')}</p>
            ) : null}
          </li>
        ))}
      </ul>
    </section>
  );
}
