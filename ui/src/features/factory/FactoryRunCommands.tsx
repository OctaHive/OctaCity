import styles from './Factory.module.css';
import { useState } from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { Link, useSearchParams } from 'react-router-dom';
import { queryKeys, OPERATOR_ATTENTION_REFRESH_MILLISECONDS } from '../../app/query';
import { usePresentation } from '../../app/presentation/PresentationProvider';
import { ConfirmedCommand } from '../../shared/ConfirmedCommand';
import { requireVersionedMutationHeaders } from '../../shared/confirmedIntent';
import type { FactoryApi, FactoryRun, FactoryConfigurationDetails, FactoryDiagnostic } from './api';
import type { components } from '../../../.generated/api/schema';
import { PendingProfileChoice } from './PendingProfileChoice';
import { SelectMenu } from '../../shared/SelectMenu';
import { HumanGateResponse, OperatorRequest } from '../../shared/FactoryNodeResponseFields';
import { FactoryActionDetails } from '../../shared/FactoryActionDetails';
import { QueryFailureNotice } from '../../shared/QueryStateNotice';

export type FactoryAttempt = Extract<FactoryDiagnostic, { kind: 'node_attempt' }>['record'];
export type FactoryFlowRun = Extract<FactoryDiagnostic, { kind: 'flow_run' }>['record'];
type Props = {
  api: FactoryApi;
  run: FactoryRun;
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
type Review = { request: Intent; version: number; returnFocus: HTMLElement; consequence: string };

/** Commands capture exact targets and versions once; only REST can accept a disposition. */
export function FactoryRunCommands({
  api,
  run,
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
  const candidate = run.diagnostics.candidate;
  const decision = run.diagnostics.latest_decision;
  const acceptedCandidate =
    candidate !== null &&
    decision?.outcome === 'accept' &&
    candidate.candidate_revision === decision.subject.candidate_revision &&
    candidate.changeset_digest === decision.subject.changeset_digest &&
    (['project_id', 'repository_id', 'base_revision'] as const).every(
      (key) => candidate.exact[key] === decision.subject.exact[key],
    );
  const current = attempts.filter(
    (attempt) => attempt.retryable || (attempt.active && attempt.node_kind === 'human_gate'),
  );
  const selected = selectedId ? current.find((attempt) => attempt.id === selectedId) : current[0];
  const flow = flowRuns.find((flow) => flow.id === selected?.flow_run_id);
  const definition = configuration?.configuration.flow.closure.definitions.find(
    (definition) =>
      definition.reference.id === flow?.definition.id &&
      definition.reference.version === flow.definition.version &&
      definition.reference.digest === flow.definition.digest,
  );
  const node = definition?.nodes.find((node) => node.key === selected?.node_key);
  const humanAction = run.diagnostics.human_actions?.find(
    (action) => action.node_attempt_id === selected?.id,
  );
  const locallyRecorded = recordedNodes.includes(`${run.id}:${selected?.id}`);
  // A bounded summary may omit this gate. Observe its exact server eligibility,
  // which also distinguishes a recorded response from a still-active attempt.
  const needsAction =
    !terminal &&
    selected?.node_kind === 'human_gate' &&
    !!node?.operator_requests &&
    !humanAction &&
    !locallyRecorded;
  const action = useQuery({
    queryKey: queryKeys.factoryAction(run.id, selected?.id ?? null, {
      projectId: run.project_id,
      issueId: null,
      runVersion: run.version,
    }),
    enabled: needsAction,
    retry: false,
    refetchInterval: needsAction ? OPERATOR_ATTENTION_REFRESH_MILLISECONDS : false,
    queryFn: ({ signal }) => api.observeNodeAction(run.id, selected!.id, signal),
  });
  const observedWaiting =
    action.error === null &&
    action.data?.state === 'waiting' &&
    action.data.run_id === run.id &&
    action.data.node_attempt_id === selected?.id &&
    action.data.run_version === run.version &&
    action.data.description?.kind.kind === 'respond';
  const nodeRecorded = locallyRecorded || (needsAction && action.data?.state === 'recorded');
  const openReview = (request: Intent, returnFocus: HTMLElement, consequence: string) =>
    setReview({ request, returnFocus, consequence, version: run.version });
  return (
    <section className={styles.panel}>
      <h2>{t('factory.runCommands')}</h2>
      <p>{t('factory.commandAuthority')}</p>
      <button
        type="button"
        disabled={terminal || review !== null}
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
            disabled={terminal || !!review}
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
      {current.length > 0 ? (
        <>
          <SelectMenu
            ariaLabel={t('factory.commandNode')}
            disabled={terminal || review !== null}
            value={selected?.id ?? ''}
            onValueChange={(value) => {
              const next = new URLSearchParams(params);
              next.set('node_attempt_id', value);
              setParams(next);
            }}
            options={current.map((attempt) => ({
              value: attempt.id,
              label: `${attempt.node_key} · ${attempt.number} · ${attempt.cycle_id}`,
            }))}
          />
          <fieldset
            disabled={
              terminal ||
              review !== null ||
              nodeRecorded ||
              (selected?.node_kind === 'human_gate' &&
                (run.diagnostics.human_actions !== undefined || !!node?.operator_requests) &&
                !humanAction &&
                !observedWaiting)
            }
          >
            {humanAction ? (
              <FactoryActionDetails action={humanAction} association={run.issue_association} />
            ) : null}
            {selected?.node_kind === 'human_gate' &&
            selected.input_summary?.accepted_results.length ? (
              <div>
                <p>{t('factory.acceptedResults')}</p>
                <ul>
                  {selected.input_summary.accepted_results.map(({ node, outcome, digest }) => (
                    <li key={digest}>{`${node} · ${outcome}`}</li>
                  ))}
                </ul>
              </div>
            ) : null}
            {selected && node?.kind === 'human_gate' && !node.operator_requests && configuration ? (
              <HumanGateResponse
                key={selected.id}
                outcomes={node.outcomes}
                schemas={configuration.configuration.flow.data_schemas}
                onReview={(body, target) =>
                  openReview(
                    { kind: 'response', runId: run.id, nodeId: selected.id, body },
                    target,
                    t('factory.nodeConsequence', {
                      run: run.id,
                      node: selected.node_key,
                      flow: selected.flow_run_id,
                      cycle: selected.cycle_id,
                      version: run.version,
                      outcome: body.outcome,
                    }),
                  )
                }
              />
            ) : null}
            {selected && node?.kind === 'human_gate' && node.operator_requests ? (
              <OperatorRequest
                key={selected.id}
                binding={node.operator_requests}
                acceptedCandidate={acceptedCandidate}
                onReview={(body, target) =>
                  openReview(
                    { kind: 'operation', runId: run.id, nodeId: selected.id, body },
                    target,
                    `${t('factory.nodeConsequence', { run: run.id, node: selected.node_key, flow: selected.flow_run_id, cycle: selected.cycle_id, version: run.version, outcome: body.disposition })} · ${run.diagnostics.candidate?.exact.repository_id ?? ''} · ${run.diagnostics.base_revision} · ${run.diagnostics.candidate?.candidate_revision ?? ''}`,
                  )
                }
              />
            ) : null}
            {selected?.retryable ? (
              <button
                type="button"
                onClick={(event) =>
                  openReview(
                    { kind: 'retry', runId: run.id, nodeId: selected.id },
                    event.currentTarget,
                    t('factory.nodeConsequence', {
                      run: run.id,
                      node: selected.node_key,
                      flow: selected.flow_run_id,
                      cycle: selected.cycle_id,
                      version: run.version,
                      outcome: 'retry',
                    }),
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
          ready={!terminal}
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
