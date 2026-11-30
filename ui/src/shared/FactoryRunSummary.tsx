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
import { FactoryActionDetails } from './FactoryActionDetails';
import styles from './FactoryRead.module.css';
import notice from './QueryStateNotice.module.css';

const preparationMessages = {
  dependency_mismatch: 'factory.preparationDependencyMismatch',
  generated_contract_mismatch: 'factory.preparationContractMismatch',
  toolchain_unavailable: 'factory.preparationToolchainUnavailable',
  preparation_timed_out: 'factory.preparationTimedOut',
  workspace_exhausted: 'factory.preparationWorkspaceExhausted',
  check_execution_failed: 'factory.checkExecutionFailed',
  check_timed_out: 'factory.checkTimedOut',
  check_output_limit_exceeded: 'factory.checkOutputLimitExceeded',
  check_dependency_unavailable: 'factory.checkDependencyUnavailable',
  check_browser_unavailable: 'factory.checkBrowserUnavailable',
  assertion_result_missing: 'factory.assertionResultMissing',
} as const;

const budgetResourceMessages = {
  attempts: 'factory.budgetAttempts',
  elapsed_time: 'factory.budgetTime',
  tokens: 'factory.budgetTokens',
  cost: 'factory.budgetCost',
  output_bytes: 'factory.budgetOutput',
} as const;

const metrics = [
  ['attempts', 'max_attempts', 'factory.budgetAttempts'],
  ['tokens', 'max_tokens', 'factory.budgetTokens'],
  ['cost_micro_units', 'max_cost_micro_units', 'factory.budgetCost'],
  ['elapsed_millis', 'max_elapsed_millis', 'factory.budgetTime'],
  ['output_bytes', 'max_output_bytes', 'factory.budgetOutput'],
] as const;

/** Summarises recorded facts without reconstructing decisions or execution policy in the browser. */
export function FactoryRunSummary({ run }: { run: FactoryRun }) {
  const { t } = usePresentation();
  const { diagnostics } = run;
  const association = run.issue_association;
  const failure = diagnostics.execution_failure;
  const preparationFailure = failure?.preparation_failure;
  const credentialFailure = failure?.credential_check_failure;
  const unavailableExecution = diagnostics.execution_unavailable;
  const rejection = failure?.rejection;
  const budgetExceeded = failure?.budget_exceeded;
  const environmentFailure = environmentPreparationMessage(failure?.environment_failure);
  const execution = diagnostics.failure_context;
  const buildLimitConflict = execution?.limits.some((limit) =>
    limit.sources.some((source) => source.kind === 'build_configuration'),
  );
  const inputRejection = diagnostics.input_rejection;
  const flowFailure = diagnostics.flow_failure;
  const flowFailureMessages = {
    control: 'factory.flowControlInvalid',
    input_preparation: 'factory.flowInputInvalid',
    context_preparation: 'factory.flowContextInvalid',
    node_execution: 'factory.flowExecutionInvalid',
  } as const;
  const blocked =
    run.state === 'stopped' &&
    (flowFailure || inputRejection || failure?.access_conflict || preparationFailure);
  const completion = run.state === 'completed' ? diagnostics.completion : null;
  const stepHref = (id: string) =>
    `/factory/${encodeURIComponent(run.id)}?diagnostic=node-attempts&diagnostic_id=${encodeURIComponent(id)}&node_attempt_id=${encodeURIComponent(id)}`;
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
      <p className={styles.supportingText}>{t('factory.authoritativeRun')}</p>
      {diagnostics.human_actions?.map((action) => (
        <div key={action.node_attempt_id} className={notice.notice}>
          <p role="status">{t('factoryActions.waitingAt', { node: action.node_key })}</p>
          <FactoryActionDetails action={action} association={association} />
          <Link
            to={
              association
                ? `/projects/${encodeURIComponent(association.project_id)}/issues/${encodeURIComponent(association.issue_id)}?section=actions&action_run=${encodeURIComponent(run.id)}&action_attempt=${encodeURIComponent(action.node_attempt_id)}`
                : `/factory-actions?project_id=${encodeURIComponent(run.project_id)}&action_run=${encodeURIComponent(run.id)}&action_attempt=${encodeURIComponent(action.node_attempt_id)}`
            }
          >
            {t('factoryActions.review')}
          </Link>
        </div>
      ))}
      {(run.state === 'waiting' || run.state === 'running' || run.state === 'stopped') &&
      unavailableExecution ? (
        <div role="alert" className={`${notice.notice} ${notice.failure}`}>
          <div className={notice.content}>
            <strong>{t('factory.executionBlocked')}</strong>
            <p>{t('factory.retainedExecutionUnavailable')}</p>
            <p>{t('factory.failureStep', { node: unavailableExecution.node })}</p>
            <Link to={stepHref(unavailableExecution.id)}>{t('factory.openStepDiagnostics')}</Link>
          </div>
        </div>
      ) : null}
      {completion ? (
        <div role={completion.kind === 'failure' ? 'alert' : 'status'} className={notice.notice}>
          <div className={notice.content}>
            <strong>{t('factory.runOutcome', { outcome: completion.outcome })}</strong>
            <p>{t('factory.failureStep', { node: execution?.node ?? completion.node })}</p>
            <p>
              {completion.preparation_failure
                ? t(preparationMessages[completion.preparation_failure])
                : completion.command_status === 'environment_unavailable'
                  ? t('factory.environmentUnavailable')
                  : completion.command_status === 'needs_input'
                    ? t('factory.verificationNeedsInput')
                    : t('factory.terminalReached', { terminal: completion.terminal })}
            </p>
            <Link to={stepHref(execution?.node_attempt_id ?? completion.node_attempt_id)}>
              {t('factory.openStepDiagnostics')}
            </Link>
            {execution ? (
              <FactoryExecutionFailureDetails run={run} context={execution} />
            ) : completion.kind === 'failure' ? (
              <p>{t('factory.historicalLimitsUnavailable')}</p>
            ) : null}
          </div>
        </div>
      ) : null}
      {diagnostics.budget.usage_incomplete ? (
        <p role="alert" className={notice.notice}>
          {t(
            run.state === 'cancelled'
              ? 'factory.cancelledUsageUnavailable'
              : 'factory.stoppedUsageUnavailable',
          )}
        </p>
      ) : null}
      {run.state === 'stopped' && flowFailure ? (
        <div role="alert" className={`${notice.notice} ${notice.failure}`}>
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
                  : flowFailure.reason?.kind === 'execution_trace_invalid'
                    ? t('factory.flowExecutionTraceInvalid')
                    : t(flowFailureMessages[flowFailure.phase])}
            </p>
            <Link
              to={`/factory/${encodeURIComponent(run.id)}?${new URLSearchParams({
                diagnostic: 'flow-runs',
                diagnostic_id: flowFailure.flow_run_id,
              })}`}
            >
              {t('factory.openFlowDiagnostics')}
            </Link>
          </div>
        </div>
      ) : run.state === 'stopped' && inputRejection ? (
        <div role="alert" className={`${notice.notice} ${notice.failure}`}>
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
      ) : run.state === 'stopped' ? (
        <div
          role="alert"
          aria-label={t('factory.failureHeading')}
          className={`${notice.notice} ${notice.failure}`}
        >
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
            ) : (
              <p className={notice.requestIdentity}>
                {budgetExceeded
                  ? t('factory.executionBudgetExceeded', {
                      resource: t(budgetResourceMessages[budgetExceeded.resource]),
                      actual: budgetExceeded.actual,
                      limit: budgetExceeded.limit,
                    })
                  : preparationFailure
                    ? t(
                        buildLimitConflict
                          ? 'factory.buildLimitConflict'
                          : `factory.buildPreparation.${preparationFailure}`,
                      )
                    : credentialFailure
                      ? t(`factory.credentialCheck.${credentialFailure}`)
                      : failure?.credential_check_failed
                        ? t('factory.credentialAccessFailed')
                        : environmentFailure
                          ? t(environmentFailure)
                          : failure?.execution_timed_out
                            ? t('factory.executionTimedOut')
                            : failure?.execution_not_started
                              ? t('factory.executionEnvironmentNotStarted')
                              : rejection?.kind === 'string_bytes'
                                ? t('factory.failureStringBytes', {
                                    field: rejection.path,
                                    actual: rejection.actual,
                                    minimum: rejection.minimum,
                                    maximum: rejection.maximum,
                                  })
                                : rejection?.kind === 'schema'
                                  ? t('factory.failureSchema')
                                  : t('factory.failureUnknown')}
              </p>
            )}
            {execution ? <FactoryExecutionFailureDetails run={run} context={execution} /> : null}
            {failure ? (
              <Link to={stepHref(failure.node_attempt_id)}>{t('factory.failureOpenStep')}</Link>
            ) : null}
          </div>
        </div>
      ) : null}
      {run.state === 'stopped' ? <p>{t('factory.stoppedHoldsSlot')}</p> : null}
      {association ? (
        <Link
          to={`/projects/${encodeURIComponent(association.project_id)}/issues/${encodeURIComponent(association.issue_id)}?${selection}`}
        >
          {t('factoryActions.task')}
        </Link>
      ) : run.issue_association === null ? (
        <p>{t('issues.taskLinkUnavailable')}</p>
      ) : null}
      <dl className={styles.runFacts}>
        <div>
          <dt>{t('factory.state')}</dt>
          <dd>
            {blocked
              ? 'blocked'
              : completion
                ? completion.outcome
                : run.state === 'stopped'
                  ? t('factory.executionFailed')
                  : run.state}{' '}
            · v{run.version}
          </dd>
        </div>
        <div>
          <dt>{t('factory.currentActiveAttempts')}</dt>
          <dd>{diagnostics.active_node_count}</dd>
        </div>
        <div>
          <dt>{t('factory.baseRevision')}</dt>
          <dd className={styles.identity}>{diagnostics.base_revision}</dd>
        </div>
        <div>
          <dt>{t('factory.candidate')}</dt>
          <dd className={styles.identity}>
            {diagnostics.candidate?.candidate_revision ?? t('factory.noCandidate')}
          </dd>
        </div>
        <div>
          <dt>{t('factory.decision')}</dt>
          <dd>{diagnostics.latest_decision?.outcome ?? t('factory.noDecision')}</dd>
        </div>
        <div>
          <dt>{t('factory.delivery')}</dt>
          <dd>{diagnostics.delivery?.state ?? t('factory.noDelivery')}</dd>
        </div>
      </dl>
      <section aria-label={t('factory.actualConsumption')}>
        <h3>{t('factory.actualConsumption')}</h3>
        <p className={styles.supportingText}>{t('factory.budgetUsageLimit')}</p>
        <dl className={styles.budgetMetrics}>
          {metrics.map(([used, limit, label]) => {
            const amount = diagnostics.budget.usage[used];
            return (
              <div key={used}>
                <dt>{t(label)}</dt>
                <dd>
                  {diagnostics.budget.usage_incomplete && used !== 'attempts' ? (
                    <>
                      <span>{t('factory.costUnknown')}</span>
                      <span> / {diagnostics.budget.limit[limit]}</span>
                      {(typeof amount === 'number' ? amount : amount.known_micro_units) > 0 ? (
                        <span>
                          {' '}
                          ·{' '}
                          {t('factory.knownUsageSubtotal', {
                            used: typeof amount === 'number' ? amount : amount.known_micro_units,
                          })}
                        </span>
                      ) : null}
                    </>
                  ) : typeof amount === 'number' ? (
                    <>
                      {amount} <span>/ {diagnostics.budget.limit[limit]}</span>
                    </>
                  ) : (
                    <>
                      <span>{t('factory.costUnknown')}</span>
                      {amount.known_micro_units > 0 ? (
                        <span>
                          {' '}
                          ·{' '}
                          {t('factory.knownCostSubtotal', {
                            used: amount.known_micro_units,
                            limit: diagnostics.budget.limit[limit],
                          })}
                        </span>
                      ) : null}
                    </>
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
