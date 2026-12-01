import styles from './Factory.module.css';
import { useState } from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { Link, useSearchParams } from 'react-router-dom';
import { isCommandQueryReady, queryKeys } from '../../app/query';
import { usePresentation } from '../../app/presentation/PresentationProvider';
import { sameFactoryCandidate } from '../../shared/factoryCandidate';
import { ConfirmedCommand } from '../../shared/ConfirmedCommand';
import { requireVersionedMutationHeaders } from '../../shared/confirmedIntent';
import type { FactoryApi, FactoryRun, FactoryConfigurationDetails, FactoryDiagnostic } from './api';
import type { components } from '../../../.generated/api/schema';
import { PendingProfileChoice } from './PendingProfileChoice';
import { SelectMenu } from '../../shared/SelectMenu';
import { HumanGateResponse, OperatorRequest } from '../../shared/FactoryNodeResponseFields';
import { FactoryActionDetails } from '../../shared/FactoryActionDetails';
import { QueryFailureNotice } from '../../shared/QueryStateNotice';
import { factoryNodeConsequence } from '../../shared/factoryNodeConsequence';
import {
  FactoryCommandReviewNotice,
  type CommandRead,
} from '../../shared/FactoryCommandReviewNotice';
import type { FactoryActionObservation } from '../../api/factoryActions';
import { ManagementApiError } from '../../api/client';

export type FactoryAttempt = Extract<FactoryDiagnostic, { kind: 'node_attempt' }>['record'];
export type FactoryFlowRun = Extract<FactoryDiagnostic, { kind: 'flow_run' }>['record'];
export type RunCommandRead = Omit<CommandRead, 'label'> & {
  checkVersion: (version: number) => boolean;
};
type Props = {
  api: FactoryApi;
  run: FactoryRun;
  runRead: RunCommandRead;
  configuration?: FactoryConfigurationDetails | undefined;
  profileSelections?: readonly components['schemas']['FactoryProfileSelectionProjection'][];
  attempts: readonly FactoryAttempt[];
  flowRuns: readonly FactoryFlowRun[];
  onRefresh: () => Promise<unknown>;
};
type Intent =
  | { kind: 'cancel'; runId: string }
  | {
      kind: 'response';
      runId: string;
      nodeId: string;
      body: components['schemas']['FactoryNodeResponseRequest'];
    }
  | {
      kind: 'operation';
      runId: string;
      nodeId: string;
      body: components['schemas']['FactoryNodeOperationRequest'];
    }
  | { kind: 'retry'; runId: string; nodeId: string }
  | {
      kind: 'profile';
      deadline: number;
      runId: string;
      inputDigest: string;
      body: components['schemas']['SelectFactoryProfileRequest'];
    };
type Review = {
  request: Intent;
  version: number;
  returnFocus: HTMLElement;
  consequence: string;
  observation?: { nodeId: string; key: ReturnType<typeof queryKeys.factoryAction> };
};

function matchesObservation(
  observation: FactoryActionObservation | undefined,
  runId: string,
  nodeId: string | undefined,
  version: number,
) {
  return (
    observation?.run_id === runId &&
    observation.node_attempt_id === nodeId &&
    observation.run_version === version
  );
}

/** Commands capture exact targets and versions once; only REST can accept a disposition. */
export function FactoryRunCommands({
  api,
  run,
  runRead,
  onRefresh,
  configuration,
  attempts,
  flowRuns,
  profileSelections = [],
}: Props) {
  const { t } = usePresentation();
  const queryClient = useQueryClient();
  const [recordedProfiles, setRecordedProfiles] = useState<string[]>([]);
  const [recordedNodes, setRecordedNodes] = useState<string[]>([]);
  const [review, setReview] = useState<Review | null>(null);
  const [params, setParams] = useSearchParams();
  const selectedId = params.get('node_attempt_id');
  const terminal = run.state === 'cancelled' || run.state === 'completed';
  const commandsDisabled = terminal || !runRead.ready || review !== null;
  const current = attempts.filter(
    (attempt) => attempt.retryable || (attempt.active && attempt.node_kind === 'human_gate'),
  );
  const waiting =
    run.state === 'waiting'
      ? run.diagnostics.current_nodes.filter(
          (node) => node.node_kind === 'human_gate' && !attempts.some(({ id }) => id === node.id),
        )
      : [];
  const indexed = run.diagnostics.human_actions;
  const targetId = selectedId ?? current[0]?.id ?? indexed?.[0]?.node_attempt_id ?? waiting[0]?.id;
  const loaded = attempts.some(({ id }) => id === targetId);
  const selectedAttempt = current.find((attempt) => attempt.id === targetId);
  const flow = flowRuns.find((flow) => flow.id === selectedAttempt?.flow_run_id);
  const definition = configuration?.configuration.flow.closure.definitions.find(
    (definition) =>
      definition.reference.id === flow?.definition.id &&
      definition.reference.version === flow.definition.version &&
      definition.reference.digest === flow.definition.digest,
  );
  const node = definition?.nodes.find((node) => node.key === selectedAttempt?.node_key);
  const humanAction = indexed?.find((action) => action.node_attempt_id === targetId);
  const locallyRecorded = recordedNodes.includes(`${run.id}:${targetId}`);
  const diagnosticTarget = params.get('diagnostic_id') === targetId;
  const knownTarget =
    run.diagnostics.execution_failure?.node_attempt_id === targetId ||
    waiting.some(({ id }) => id === targetId);
  // A bounded summary may omit this gate. Observe its exact server eligibility,
  // which also distinguishes a recorded response from a still-active attempt.
  const needsAction =
    !terminal &&
    !!targetId &&
    ((!loaded && (!diagnosticTarget || knownTarget)) ||
      (selectedAttempt?.node_kind === 'human_gate' &&
        (indexed !== undefined || !!node?.operator_requests))) &&
    !humanAction &&
    !locallyRecorded;
  const actionKey = queryKeys.factoryAction(run.id, targetId ?? null, {
    projectId: run.project_id,
    issueId: null,
    runVersion: run.version,
  });
  const action = useQuery({
    queryKey: actionKey,
    enabled: needsAction,
    retry: false,
    // Run refresh already observes changes to the version. A missing index
    // entry may require one authoritative read, so do not poll this fallback.
    staleTime: Infinity,
    queryFn: ({ signal }) => api.observeNodeAction(run.id, targetId!, signal),
  });
  const status = action.error instanceof ManagementApiError ? action.error.status : undefined;
  const canDisplayObservation =
    action.error === null ||
    status === null ||
    status === 429 ||
    (status !== undefined && status >= 500);
  const observed =
    canDisplayObservation && matchesObservation(action.data, run.id, targetId, run.version)
      ? action.data
      : null;
  const waitingAction = observed?.state === 'waiting' ? observed.description : null;
  const actionReady = isCommandQueryReady(action);
  const reviewObservation = review?.observation;
  const reviewCurrent =
    !terminal &&
    review?.request.runId === run.id &&
    review.version === run.version &&
    (!reviewObservation ||
      (reviewObservation.nodeId === targetId && (!actionReady || !!waitingAction)));
  const displayedAction = humanAction ?? waitingAction;
  const selected = selectedAttempt ?? displayedAction;
  const candidate = displayedAction ? displayedAction.candidate : run.diagnostics.candidate;
  const decision = run.diagnostics.latest_decision;
  const acceptedCandidate =
    decision?.outcome === 'accept' && sameFactoryCandidate(candidate, decision.subject);
  const label = (node: string, flowId: string, cycleId: string) =>
    `${node} · ${flowId} · ${cycleId}`;
  const optionLabels = new Map(
    indexed?.map((action) => [
      action.node_attempt_id,
      label(action.node_key, action.flow_run_id, action.cycle_id),
    ]),
  );
  for (const waitingNode of waiting) {
    optionLabels.set(
      waitingNode.id,
      label(waitingNode.node, waitingNode.flow_run_id, waitingNode.cycle_id),
    );
  }
  if (waitingAction)
    optionLabels.set(
      waitingAction.node_attempt_id,
      label(waitingAction.node_key, waitingAction.flow_run_id, waitingAction.cycle_id),
    );
  for (const attempt of current) {
    optionLabels.set(attempt.id, `${attempt.node_key} · ${attempt.number} · ${attempt.cycle_id}`);
  }
  const attemptOptions = Array.from(optionLabels, ([value, label]) => ({ value, label }));
  if (targetId && optionLabels.size && !optionLabels.has(targetId)) {
    attemptOptions.unshift({
      value: targetId,
      label: attempts.find(({ id }) => id === targetId)?.node_key ?? targetId,
    });
  }
  const response =
    displayedAction?.kind.kind === 'respond'
      ? displayedAction.kind
      : node?.kind === 'human_gate' && configuration
        ? {
            binding: node.operator_requests,
            outcomes: node.outcomes,
            schemas: configuration.configuration.flow.data_schemas,
          }
        : null;
  const retryable = displayedAction
    ? displayedAction.kind.kind === 'retry'
    : selectedAttempt?.retryable;
  const nodeRecorded = locallyRecorded || (needsAction && observed?.state === 'recorded');
  const openReview = (request: Intent, returnFocus: HTMLElement, consequence: string) =>
    setReview({
      request,
      returnFocus,
      consequence,
      version: run.version,
      ...(needsAction && targetId && 'nodeId' in request
        ? { observation: { nodeId: targetId, key: actionKey } }
        : {}),
    });
  return (
    <section className={styles.panel}>
      <h2>{t('factory.runCommands')}</h2>
      <p>{t('factory.commandAuthority')}</p>
      <button
        type="button"
        disabled={commandsDisabled}
        onClick={(event) =>
          setReview({
            request: { kind: 'cancel', runId: run.id },
            version: run.version,
            returnFocus: event.currentTarget,
            consequence: t('factory.cancelConsequence', { id: run.id, version: run.version }),
          })
        }
      >
        {t('factory.requestCancellation')}
      </button>
      {profileSelections
        .filter((item) => !terminal && !recordedProfiles.includes(item.input_digest))
        .map((item) => (
          <PendingProfileChoice
            key={`${item.id}:${item.deadline}`}
            selection={item}
            disabled={commandsDisabled}
            onReview={(profile, target) =>
              openReview(
                {
                  kind: 'profile',
                  deadline: item.deadline,
                  runId: run.id,
                  inputDigest: item.input_digest,
                  body: { profile },
                },
                target,
                `${item.node} · ${item.flow_run_id} · ${item.cycle_id} · ${item.input_digest} · ${profile.id} v${profile.version} · v${run.version}`,
              )
            }
          />
        ))}
      {targetId ? (
        <>
          {current.length > 0 || attemptOptions.length > 1 ? (
            <SelectMenu
              ariaLabel={t('factory.commandNode')}
              disabled={terminal || review !== null}
              value={targetId}
              onValueChange={(value) => {
                const next = new URLSearchParams(params);
                next.set('node_attempt_id', value);
                setParams(next);
              }}
              options={attemptOptions}
            />
          ) : null}
          {displayedAction ? (
            <FactoryActionDetails action={displayedAction} association={run.issue_association} />
          ) : null}
          <fieldset
            disabled={
              commandsDisabled || nodeRecorded || (needsAction && (!actionReady || !waitingAction))
            }
          >
            {selectedAttempt?.node_kind === 'human_gate' &&
            selectedAttempt.input_summary?.accepted_results.length ? (
              <div>
                <p>{t('factory.acceptedResults')}</p>
                <ul>
                  {selectedAttempt.input_summary.accepted_results.map(
                    ({ node, outcome, digest }) => (
                      <li key={digest}>{`${node} · ${outcome}`}</li>
                    ),
                  )}
                </ul>
              </div>
            ) : null}
            {selected && response && !response.binding ? (
              <HumanGateResponse
                key={targetId}
                outcomes={response.outcomes}
                schemas={response.schemas}
                onReview={(body, target) =>
                  openReview(
                    { kind: 'response', runId: run.id, nodeId: targetId, body },
                    target,
                    factoryNodeConsequence(
                      t,
                      selected,
                      run.id,
                      run.version,
                      body.outcome,
                      displayedAction?.candidate,
                    ),
                  )
                }
              />
            ) : null}
            {selected && response?.binding ? (
              <OperatorRequest
                key={targetId}
                binding={response.binding}
                acceptedCandidate={acceptedCandidate}
                onReview={(body, target) =>
                  openReview(
                    { kind: 'operation', runId: run.id, nodeId: targetId, body },
                    target,
                    factoryNodeConsequence(
                      t,
                      selected,
                      run.id,
                      run.version,
                      body.disposition,
                      candidate,
                    ),
                  )
                }
              />
            ) : null}
            {selected && retryable ? (
              <button
                type="button"
                onClick={(event) =>
                  openReview(
                    { kind: 'retry', runId: run.id, nodeId: targetId },
                    event.currentTarget,
                    factoryNodeConsequence(t, selected, run.id, run.version, 'retry'),
                  )
                }
              >
                {t('factory.requestNodeRetry')}
              </button>
            ) : null}
          </fieldset>
        </>
      ) : null}
      {nodeRecorded ? <p role="status">{t('factoryActions.recorded')}</p> : null}
      {needsAction && action.error ? (
        <QueryFailureNotice
          title={t('factory.runCommands')}
          error={action.error}
          onRetry={() => action.refetch()}
        />
      ) : null}
      {review ? (
        <ConfirmedCommand
          title={t('factory.confirmRunCommand')}
          consequence={review.consequence}
          confirmLabel={t('factory.confirmCommand')}
          request={review.request}
          version={review.version}
          checkReady={() => {
            if (!runRead.checkVersion(review.version)) return false;
            if (!reviewObservation) return true;
            const current = queryClient.getQueryState<FactoryActionObservation>(
              reviewObservation.key,
            );
            return (
              isCommandQueryReady(current) &&
              current?.data?.state === 'waiting' &&
              !!current.data.description &&
              matchesObservation(current.data, run.id, reviewObservation.nodeId, review.version)
            );
          }}
          ready={runRead.ready && reviewCurrent && (!reviewObservation || actionReady)}
          blockedNotice={
            <FactoryCommandReviewNotice
              current={reviewCurrent}
              reads={[
                { ...runRead, label: t('factory.run') },
                ...(reviewObservation
                  ? [
                      {
                        ready: actionReady,
                        fetchStatus: action.fetchStatus,
                        error: action.error,
                        label: t('factoryActions.selected'),
                        refetch: action.refetch,
                      },
                    ]
                  : []),
              ]}
            />
          }
          {...(review.request.kind === 'profile' ? { deadline: review.request.deadline } : {})}
          returnFocus={review.returnFocus}
          queryClient={queryClient}
          invalidations={[
            { queryKey: queryKeys.factoryRun(run.id) },
            { queryKey: queryKeys.factoryDiagnosticRoot(run.id) },
            { queryKey: queryKeys.factoryRuns(run.project_id, {}) },
            { queryKey: queryKeys.factoryRuns(null, {}) },
            { queryKey: queryKeys.factoryPoolRoot(run.project_id) },
            { queryKey: queryKeys.audit },
          ]}
          execute={(attempt) => {
            const request = structuredClone(attempt.request) as Intent;
            const headers = requireVersionedMutationHeaders(attempt.headers);
            switch (request.kind) {
              case 'profile':
                return api
                  .selectProfile(request.runId, request.inputDigest, request.body, headers)
                  .then((result) => {
                    setRecordedProfiles((current) => [...current, request.inputDigest]);
                    return result;
                  });
              case 'cancel':
                return api.cancelRun(request.runId, headers);
              case 'response':
                return api.respondNode(request.runId, request.nodeId, request.body, headers);
              case 'operation':
                return api.requestNodeOperation(
                  request.runId,
                  request.nodeId,
                  request.body,
                  headers,
                );
              case 'retry':
                return api.retryNode(request.runId, request.nodeId, headers);
            }
          }}
          onClose={() => setReview(null)}
          onSucceeded={() => {
            const request = review.request;
            if (request.kind === 'operation' || request.kind === 'response')
              setRecordedNodes((current) => [...current, `${request.runId}:${request.nodeId}`]);
          }}
          onRefresh={onRefresh}
          renderSuccess={(result) => (
            <>
              <p>
                {result.cancellation_requested
                  ? t('factory.cancellationRequested')
                  : t('factory.commandRecorded')}
              </p>
              <p>
                {result.state} · v{result.version} · {result.disposition}
              </p>
              <Link to={`/factory/${encodeURIComponent(result.run_id)}?diagnostic=audit`}>
                {t('command.viewAudit')}
              </Link>
            </>
          )}
        />
      ) : null}
    </section>
  );
}
