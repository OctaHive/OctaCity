import { environmentPreparationMessage } from './executionPreparation';
import { Link } from 'react-router-dom';
import { usePresentation } from '../app/presentation/PresentationProvider';
import type { components } from '../../.generated/api/schema';
type FactoryRun = Pick<
  components['schemas']['FactoryRunSummaryResource'],
  'id' | 'diagnostics' | 'state' | 'version' | 'configuration_id' | 'project_id'
> & { issue_association?: components['schemas']['IssueWorkAssociation'] | null };
import { FactoryExecutionFailureDetails } from './FactoryExecutionFailureDetails';
import { AccessProfileConflict } from './AccessProfileConflict';
import { FactoryCompletionCheckDiagnostics } from './FactoryPublicCheckDiagnostics';
import { FactoryActionDetails } from './FactoryActionDetails';
import styles from './FactoryRead.module.css';
import notice from './QueryStateNotice.module.css';

const failureNotice = `${notice.notice} ${notice.failure}`;

const metrics = {
  attempts: ['attempts', 'max_attempts', 'factory.budgetAttempts'],
  tokens: ['tokens', 'max_tokens', 'factory.budgetTokens'],
  cost: ['cost_micro_units', 'max_cost_micro_units', 'factory.budgetCost'],
  elapsed_time: ['elapsed_millis', 'max_elapsed_millis', 'factory.budgetTime'],
  output_bytes: ['output_bytes', 'max_output_bytes', 'factory.budgetOutput'],
} as const;

const executionTraceMessages = {
  sensitive_material: 'factory.flowExecutionTraceSensitive',
  invalid_format: 'factory.flowExecutionTraceFormat',
  invalid_sequence: 'factory.flowExecutionTraceSequence',
  integrity_mismatch: 'factory.flowExecutionTraceIntegrity',
} as const;

/** Summarises recorded facts without reconstructing decisions or execution policy in the browser. */
export function FactoryRunSummary({ run }: { run: FactoryRun }) {
  const { locale, t } = usePresentation();
  const { diagnostics, id, state } = run;
  const runRoute = `/factory/${encodeURIComponent(id)}`;
  const { usage, limit: budgetLimit, usage_incomplete: incompleteUsage } = diagnostics.budget;
  const association = run.issue_association;
  const issuePath =
    association &&
    `/projects/${encodeURIComponent(association.project_id)}/issues/${encodeURIComponent(association.issue_id)}`;
  const failure = diagnostics.execution_failure;
  const preparationFailure = failure?.preparation_failure;
  const credentialFailure = failure?.credential_check_failure;
  const unavailableExecution = diagnostics.execution_unavailable;
  const recoveringPublication = diagnostics.publication_recovery;
  const rejection = failure?.rejection;
  const budgetExceeded = failure?.budget_exceeded;
  const budgetCause = budgetExceeded
    ? t('factory.executionBudgetExceeded', {
        resource: t(metrics[budgetExceeded.resource][2]),
        actual: budgetExceeded.actual,
        limit: budgetExceeded.limit,
      })
    : null;
  const environmentFailure = environmentPreparationMessage(failure?.environment_failure);
  const executionCause = credentialFailure
    ? t(`factory.credentialCheck.${credentialFailure}`)
    : failure?.credential_check_failed
      ? t('factory.credentialAccessFailed')
      : environmentFailure
        ? t(environmentFailure)
        : failure?.execution_timed_out
          ? t('factory.executionTimedOut')
          : failure?.execution_not_started
            ? t('factory.executionEnvironmentNotStarted')
            : null;
  const publicationTimeout = (phase: components['schemas']['FactoryPublicationPhase']) =>
    phase === 'confirmation_window'
      ? t('factory.prNotSent')
      : t('factory.publicationTimeout', { operation: t(`factory.publicationPhase.${phase}`) });
  const publicationPreparation = (
    failure: components['schemas']['FactoryPublicationPreparationFailure'],
  ) => t(`factory.publicationPreparation.${failure}`);
  const rejectionCause =
    rejection?.kind === 'pr_rework_verification_unavailable' ||
    rejection?.kind === 'pr_rework_verification_mismatch'
      ? t(`factory.buildPreparation.${rejection.kind}`)
      : rejection?.kind === 'validation_inputs_unavailable' ||
          rejection?.kind === 'validation_evidence_expired'
        ? t(`factory.validationRejection.${rejection.kind}`)
        : rejection?.kind === 'publication_timed_out'
          ? publicationTimeout(rejection.phase)
          : rejection?.kind === 'publication_preparation_failed'
            ? publicationPreparation(rejection.failure)
            : rejection?.kind === 'publication_unconfirmed'
              ? t('factory.publicationUnconfirmed')
              : null;
  const execution = diagnostics.failure_context;
  const buildLimitConflict = execution?.limits.some((limit) =>
    limit.sources.some((source) => source.kind === 'build_configuration'),
  );
  const inputRejection = diagnostics.input_rejection;
  const flowFailure = diagnostics.flow_failure;
  const traceFailure =
    flowFailure?.reason?.kind === 'execution_trace_invalid' ? flowFailure.reason.detail : undefined;
  const traceFailureMessage =
    traceFailure && Object.hasOwn(executionTraceMessages, traceFailure)
      ? executionTraceMessages[traceFailure]
      : 'factory.flowExecutionTraceInvalid';
  const flowFailureMessages = {
    control: 'factory.flowControlInvalid',
    input_preparation: 'factory.flowInputInvalid',
    context_preparation: 'factory.flowContextInvalid',
    node_execution: 'factory.flowExecutionInvalid',
  } as const;
  const blocked =
    state === 'stopped' &&
    (flowFailure || inputRejection || failure?.access_conflict || preparationFailure);
  const completion = state === 'completed' ? diagnostics.completion : null;
  const completionFailed = completion?.kind === 'failure';
  const baselineCheckFailed =
    completionFailed &&
    completion.public_check_failures?.some((check) => check.blocker_reason === 'baseline_failure');
  const hasCompletionCause =
    completionFailed &&
    (completion.preparation_failure ||
      completion.public_check_failures?.some((check) => check.blocker_reason));
  const runState = blocked
    ? 'blocked'
    : (completion?.outcome ?? (state === 'stopped' ? t('factory.executionFailed') : state));
  const facts = [
    ['factory.state', `${runState} · v${run.version}`, false],
    ['factory.currentActiveAttempts', diagnostics.active_node_count, false],
    ['factory.baseRevision', diagnostics.base_revision, true],
    [
      'factory.candidate',
      diagnostics.candidate?.candidate_revision ?? t('factory.noCandidate'),
      true,
    ],
    ['factory.decision', diagnostics.latest_decision?.outcome ?? t('factory.noDecision'), false],
    ['factory.delivery', diagnostics.delivery?.state ?? t('factory.noDelivery'), false],
  ] as const;
  const stepHref = (attempt: string) => {
    const encoded = encodeURIComponent(attempt);
    return `${runRoute}?diagnostic=node-attempts&diagnostic_id=${encoded}&node_attempt_id=${encoded}`;
  };
  const selection = association
    ? new URLSearchParams({
        section: 'runs',
        ...(association.request_id
          ? { execution: association.request_id }
          : { work: association.work_id }),
      })
    : null;
  return (
    <section className={styles.panel} aria-label={t('factory.runOverview')}>
      <h2>{t('factory.runOverview')}</h2>
      {diagnostics.human_actions?.map((action) => (
        <div key={action.node_attempt_id} className={notice.notice}>
          <p role="status">{t('factoryActions.waitingAt', { node: action.node_key })}</p>
          <FactoryActionDetails action={action} association={association} />
          <Link
            to={
              association
                ? `${issuePath}?section=actions&action_run=${encodeURIComponent(run.id)}&action_attempt=${encodeURIComponent(action.node_attempt_id)}`
                : `/factory-actions?project_id=${encodeURIComponent(run.project_id)}&action_run=${encodeURIComponent(run.id)}&action_attempt=${encodeURIComponent(action.node_attempt_id)}`
            }
          >
            {t('factoryActions.review')}
          </Link>
        </div>
      ))}
      {recoveringPublication && (
        <div className={notice.notice} role="status">
          {!recoveringPublication.preparation_failure &&
            recoveringPublication.phase !== 'confirmation_window' && (
              <strong>{t('factory.projection.pending')}</strong>
            )}
          {recoveringPublication.phase && <p>{publicationTimeout(recoveringPublication.phase)}</p>}
          {recoveringPublication.preparation_failure && (
            <p>{publicationPreparation(recoveringPublication.preparation_failure)}</p>
          )}
          <Link to={stepHref(recoveringPublication.node_attempt_id)}>
            {t('factory.nodeTarget', { name: recoveringPublication.node })}
          </Link>
        </div>
      )}
      {(state === 'waiting' || state === 'running' || state === 'stopped') &&
      unavailableExecution ? (
        <div role="alert" className={failureNotice}>
          <div className={notice.content}>
            <strong>{t('factory.executionBlocked')}</strong>
            <p>{t('factory.retainedExecutionUnavailable')}</p>
            <p>{t('factory.failureStep', { node: unavailableExecution.node })}</p>
            <Link to={stepHref(unavailableExecution.id)}>{t('factory.openStepDiagnostics')}</Link>
          </div>
        </div>
      ) : null}
      {completion ? (
        <div role={completionFailed ? 'alert' : 'status'} className={notice.notice}>
          <div className={notice.content}>
            <strong>
              {baselineCheckFailed
                ? t('factory.baselineCheckFailed')
                : t('factory.runOutcome', { outcome: completion.outcome })}
            </strong>
            <p>
              {completionFailed
                ? t('factory.failureStep', { node: execution?.node ?? completion.node })
                : t('factory.nodeTarget', { name: completion.node })}
            </p>
            <FactoryCompletionCheckDiagnostics checks={completion} terminal={completion.terminal} />
            <Link
              to={
                hasCompletionCause
                  ? `${runRoute}?diagnostic=node-completions&node_attempt_id=${encodeURIComponent(completion.node_attempt_id)}`
                  : stepHref(execution?.node_attempt_id ?? completion.node_attempt_id)
              }
            >
              {t('factory.openStepDiagnostics')}
            </Link>
            {execution ? (
              <FactoryExecutionFailureDetails run={run} context={execution} />
            ) : completionFailed ? (
              <p>{t('factory.historicalLimitsUnavailable')}</p>
            ) : null}
          </div>
        </div>
      ) : null}
      {incompleteUsage ? (
        <p role="alert" className={notice.notice}>
          {t(
            state === 'cancelled'
              ? 'factory.cancelledUsageUnavailable'
              : 'factory.stoppedUsageUnavailable',
          )}
        </p>
      ) : null}
      {state === 'stopped' && flowFailure ? (
        <div role="alert" className={failureNotice}>
          <div className={notice.content}>
            <strong>{t('factory.executionBlocked')}</strong>
            {flowFailure.node ? (
              <p>{t('factory.failureStep', { node: flowFailure.node })}</p>
            ) : null}
            <p>
              {flowFailure.reason?.kind === 'context_input_invalid'
                ? t('factory.flowContextInputInvalid', { input: flowFailure.reason.input })
                : flowFailure.reason?.kind === 'profile_selection_timed_out'
                  ? t('factory.flowProfileSelectionTimedOut')
                  : flowFailure.reason?.kind === 'node_execution_timed_out'
                    ? t('factory.flowNodeExecutionTimedOut', {
                        limitMillis: new Intl.NumberFormat(locale).format(
                          flowFailure.reason.limit_millis,
                        ),
                      })
                    : flowFailure.reason?.kind === 'execution_trace_invalid'
                      ? t(traceFailureMessage)
                      : t(flowFailureMessages[flowFailure.phase])}
            </p>
            <Link
              to={`${runRoute}?${new URLSearchParams({
                diagnostic: 'flow-runs',
                diagnostic_id: flowFailure.flow_run_id,
              })}`}
            >
              {t('factory.openFlowDiagnostics')}
            </Link>
          </div>
        </div>
      ) : state === 'stopped' && inputRejection ? (
        <div role="alert" className={failureNotice}>
          <div className={notice.content}>
            <strong>{t('factory.executionBlocked')}</strong>
            <p>{t('factory.failureStep', { node: inputRejection.node })}</p>
            <p>{t('factory.inputContractRejected')}</p>
            <p>
              {t('factory.inputSchema')}: {inputRejection.schema.identity} ·{' '}
              {inputRejection.schema.version}
            </p>
          </div>
        </div>
      ) : state === 'stopped' ? (
        <div role="alert" aria-label={t('factory.failureHeading')} className={failureNotice}>
          <div className={notice.content}>
            <strong>{t(blocked ? 'factory.executionBlocked' : 'factory.failureHeading')}</strong>
            <p role="status">{t('factory.runStopped')}</p>
            {execution || failure ? (
              <p>{t('factory.failureStep', { node: execution?.node ?? failure!.node })}</p>
            ) : null}
            {failure?.access_conflict ? (
              <>
                <AccessProfileConflict conflict={failure.access_conflict} />
                <Link
                  to={`/factory?${new URLSearchParams({
                    project_id: run.project_id,
                    configuration_id: run.configuration_id,
                    edit_configuration: run.configuration_id,
                    focus_field: '/permission_ceiling',
                  })}`}
                >
                  {t('factory.reviewAccessProfile')}
                </Link>
              </>
            ) : rejectionCause ? (
              <>
                {budgetCause ? <p className={notice.requestIdentity}>{budgetCause}</p> : null}
                {executionCause ? <p>{executionCause}</p> : null}
                <p>{rejectionCause}</p>
              </>
            ) : rejection?.kind === 'repository_check_targets' ? (
              <p>{t('factory.repositoryCheckTargetsMismatch')}</p>
            ) : rejection?.kind === 'repository_checks' ? (
              <>
                {rejection.missing.length ? (
                  <p>
                    {t('factory.repositoryChecksMissing', { checks: rejection.missing.join(', ') })}
                  </p>
                ) : null}
                {rejection.duplicated.length ? (
                  <p>
                    {t('factory.repositoryChecksDuplicate', {
                      checks: rejection.duplicated.join(', '),
                    })}
                  </p>
                ) : null}
                {rejection.unexpected ? (
                  <p>{t('factory.repositoryChecksUnexpected', { count: rejection.unexpected })}</p>
                ) : null}
              </>
            ) : (
              <p className={notice.requestIdentity}>
                {budgetCause ??
                  (preparationFailure
                    ? t(
                        buildLimitConflict
                          ? 'factory.buildLimitConflict'
                          : `factory.buildPreparation.${preparationFailure}`,
                      )
                    : (executionCause ??
                      (rejection?.kind === 'string_bytes'
                        ? t('factory.failureStringBytes', {
                            field: rejection.path,
                            actual: rejection.actual,
                            minimum: rejection.minimum,
                            maximum: rejection.maximum,
                          })
                        : rejection?.kind === 'schema'
                          ? t('factory.failureSchema')
                          : failure?.runner_failure
                            ? t(`factory.runnerFailure.${failure.runner_failure}`)
                            : t('factory.failureUnknown'))))}
              </p>
            )}
            {environmentFailure && failure?.environment_image ? (
              <p className={notice.requestIdentity}>
                {t('environmentPreparation.pinnedImage')} <code>{failure.environment_image}</code>
              </p>
            ) : null}
            {execution ? <FactoryExecutionFailureDetails run={run} context={execution} /> : null}
            {failure ? (
              <Link to={stepHref(failure.node_attempt_id)}>{t('factory.failureOpenStep')}</Link>
            ) : null}
          </div>
        </div>
      ) : null}
      {state === 'stopped' ? <p>{t('factory.stoppedHoldsSlot')}</p> : null}
      {issuePath ? (
        <Link to={`${issuePath}?${selection}`}>{t('factoryActions.task')}</Link>
      ) : run.issue_association === null ? (
        <p>{t('issues.taskLinkUnavailable')}</p>
      ) : null}
      <dl className={styles.runFacts}>
        {facts.map(([label, value, identity]) => (
          <div key={label}>
            <dt>{t(label)}</dt>
            <dd className={identity ? styles.identity : undefined}>{value}</dd>
          </div>
        ))}
      </dl>
      <section aria-label={t('factory.actualConsumption')}>
        <h3>{t('factory.actualConsumption')}</h3>
        <p className={styles.supportingText}>{t('factory.budgetUsageLimit')}</p>
        <dl className={styles.budgetMetrics}>
          {Object.values(metrics).map(([used, limit, label]) => {
            const amount = usage[used];
            const known = typeof amount === 'number' ? amount : amount.known_micro_units;
            const incomplete = incompleteUsage && used !== 'attempts';
            const totalKnown = !incomplete && typeof amount === 'number';
            return (
              <div key={used}>
                <dt>{t(label)}</dt>
                <dd>
                  {totalKnown ? amount : <span>{t('factory.costUnknown')}</span>}
                  {(totalKnown || incomplete) && <span> / {budgetLimit[limit]}</span>}
                  {!totalKnown && known > 0 && (
                    <span>
                      {' · '}
                      {incomplete
                        ? t('factory.knownUsageSubtotal', { used: known })
                        : t('factory.knownCostSubtotal', {
                            used: known,
                            limit: budgetLimit[limit],
                          })}
                    </span>
                  )}
                </dd>
              </div>
            );
          })}
        </dl>
      </section>
    </section>
  );
}
