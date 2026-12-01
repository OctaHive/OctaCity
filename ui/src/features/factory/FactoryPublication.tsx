import { fieldWriteMatches } from './issueFields';
import { ISSUE_SNAPSHOT_PROBLEM_LABELS } from '../../shared/IssueSnapshotProblems';
import { useFactoryAuthoringCapabilities } from './useFactoryAuthoringCapabilities';
import { publishCandidateAction } from './PublicationStep';
import { validationFieldLabel, isPermissionField, LimitFailure } from './ValidationIssue';
import { ConstraintReview } from './ConstraintReview';
import { focusFactoryField } from './fieldFocus';
import { useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { Link } from 'react-router-dom';
import type { components } from '../../../.generated/api/schema';
import { ManagementApiError, type ManagementValidationIssue } from '../../api/client';
import { queryKeys } from '../../app/query';
import { usePresentation } from '../../app/presentation/PresentationProvider';
import type { MessageKey } from '../../app/presentation/messages';
import { ConfirmedCommand } from '../../shared/ConfirmedCommand';
import {
  requireVersionedMutationHeaders,
  type ConfirmedMutationAttempt,
} from '../../shared/confirmedIntent';
import { QueryFailureNotice } from '../../shared/QueryStateNotice';
import { validateFlowDraft, validateConfigurationDraft, type DraftIssue } from './validateDraft';
import type { FactoryApi } from './api';
import { OutcomeIssuePresentationReview } from './OutcomeIssuePresentation';
import { IssueFieldSaveReview } from './FillIssueFields';
import { IssueInputReview } from './IssueInputReview';
import { AccessProfileConflict } from '../../shared/AccessProfileConflict';
import { publicationChanges } from './publicationChanges';
import styles from './Factory.module.css';

type Subject =
  | { kind: 'flow'; request: components['schemas']['CreateFactoryFlowDefinitionRequest'] }
  | { kind: 'configuration'; request: components['schemas']['CreateFactoryConfigurationRequest'] };
type Result =
  | components['schemas']['FactoryFlowDefinitionMutationResponse']
  | components['schemas']['FactoryConfigurationMutationResponse'];
type Preview =
  | { kind: 'flow'; value: components['schemas']['FactoryFlowDefinitionValidation'] }
  | { kind: 'configuration'; value: components['schemas']['FactoryConfigurationValidation'] };
type BaselineReview =
  | { kind: 'stale' | 'readFailed'; error: Error }
  | { kind: 'loaded'; version: number; changes: string };

function publishedVersion(resource: Result['resource']) {
  return 'configuration' in resource
    ? resource.configuration.reference.version
    : resource.flow.closure.root.version;
}

function publicationPath(subject: Subject, version: number) {
  const identity = subject.kind === 'flow' ? 'flow_definition_id' : 'configuration_id';
  return `/factory?${new URLSearchParams({
    project_id: subject.request.project_id,
    [identity]: subject.request.id,
    [`${subject.kind}_version`]: String(version),
  })}`;
}

export type FactoryPublicationProps = {
  api: FactoryApi;
  subject: Subject;
  version?: number;
  ready?: boolean;
  onFlowPublished?: (version: number) => void;
};
const ISSUE_LABELS = {
  ...ISSUE_SNAPSHOT_PROBLEM_LABELS,
  missing_input: 'factory.missingInputHelp',
  profile_permissions: 'factory.profilePermissionsHelp',
  execution_mode_permissions: 'factory.executionModePermissionsHelp',
  action_permissions: 'factory.classificationAccessHelp',
  publication_permissions: 'factory.publicationAccessHelp',
  publication_target: 'factory.publicationTargetNeeded',
  profile_budget: 'factory.profileBudgetHelp',
  profile_context: 'factory.profileContextHelp',
  missing_terminal: 'factory.missingTerminalHelp',
  missing_route: 'factory.missingRouteHelp',
  entry_input: 'factory.entryInputHelp',
  enclosing_permissions: 'factory.enclosingPermissionsHelp',
  invalid_contract: 'factory.invalidContract',
  ambiguous_issue_presentation_slot: 'factory.ambiguousIssueSlot',
  unavailable_reference: 'factory.unavailableReference',
  verification_retention_unavailable: 'factory.verificationRetentionUnavailable',
  unmapped_legacy_policy: 'factory.unmappedLegacyPolicy',
  launch_policy_denied: 'factory.launchPolicyDenied',
  permission_exceeds_ceiling: 'factory.accessExceedsPolicyLimit',
  unbounded_cycle: 'factory.unboundedCycle',
  unreachable_node: 'factory.unreachableNode',
  incompatible_schema: 'factory.incompatibleSchema',
  budget_exceeded: 'factory.budgetExceeded',
  budget_exceeds_ceiling: 'factory.budgetExceeded',
  concurrency_exceeds_ceiling: 'factory.concurrencyExceeded',
  configuration_size_exceeds_ceiling: 'factory.invalidContract',
  flow_size_exceeds_ceiling: 'factory.invalidContract',
} satisfies Record<DraftIssue['code'] | ManagementValidationIssue['code'], MessageKey>;

/** An incomplete Configuration has no transport subject yet. */
export function IncompleteFactoryPublication() {
  const { t } = usePresentation();
  return (
    <section aria-label={t('factory.validation')}>
      <h3>{t('factory.validation')}</h3>
      <button type="button" disabled>
        {t('factory.validateDraft')}
      </button>
      <button type="button" disabled>
        {t('factory.reviewPublication')}
      </button>
    </section>
  );
}

/** A validation proof belongs to one exact in-memory draft; the shared helper owns confirmed replay. */
export function FactoryPublication({
  api,
  subject,
  version,
  ready = true,
  onFlowPublished,
}: FactoryPublicationProps) {
  const { t } = usePresentation();
  const queryClient = useQueryClient();
  const regionId = 'factory-validation';
  const [currentVersion, setCurrentVersion] = useState(version);
  const [pending, setPending] = useState(false);
  const [baselineReview, setBaselineReview] = useState<BaselineReview | null>(null);
  const [failure, setFailure] = useState<{ signature: string; error: Error } | null>(null);
  const [proof, setProof] = useState<{ signature: string; preview: Preview } | null>(null);
  const [review, setReview] = useState<{
    signature: string;
    subject: Subject;
    flow: components['schemas']['FactoryFlowConfiguration'];
    returnFocus: HTMLElement;
  } | null>(null);
  const fieldWrites =
    review?.flow.closure.definitions.flatMap((definition) =>
      definition.nodes.flatMap((node) =>
        node.outcomes.flatMap((outcome) =>
          outcome.issue_fields
            ? [
                {
                  key: `${definition.reference.id}:${node.key}:${outcome.key}`,
                  node: node.key,
                  outcome: outcome.key,
                  write: outcome.issue_fields,
                },
              ]
            : [],
        ),
      ),
    ) ?? [];
  const project = subject.request.project_id;
  const publicationRequested =
    subject.kind === 'flow' &&
    subject.request.definition.root.nodes.some(
      (node) => node.action?.action === publishCandidateAction,
    );
  const capabilities = useFactoryAuthoringCapabilities(
    { api, projectId: project },
    fieldWrites.length > 0 || publicationRequested,
    0,
  );
  const currentWriter = capabilities.data?.issue_classification;
  const fieldsReviewed =
    !!currentWriter &&
    !capabilities.isFetching &&
    !capabilities.isError &&
    fieldWrites.every(({ write }) =>
      fieldWriteMatches(write, capabilities.data?.issue_fields, currentWriter, project),
    );
  const latestSignatureRef = useRef('');
  const signature = JSON.stringify([subject, currentVersion]);
  const reviewCurrent = review?.signature === signature;
  const error = failure?.signature === signature ? failure.error : null;
  function setError(error: Error | null) {
    setFailure(error ? { signature, error } : null);
  }
  latestSignatureRef.current = signature;
  const local =
    subject.kind === 'flow'
      ? validateFlowDraft(subject.request.definition, capabilities.data?.candidate_publications)
      : validateConfigurationDraft(subject.request.definition);
  const server = error instanceof ManagementApiError ? error.validationIssues : [];
  const issues = [...local, ...server];
  const returnedErrors =
    proof?.signature === signature ? (proof.preview.value.diagnostics?.errors ?? []) : [];
  const valid =
    !baselineReview &&
    proof?.signature === signature &&
    issues.length === 0 &&
    returnedErrors.length === 0;
  async function validate() {
    if (local.length || pending || baselineReview) return;
    setPending(true);
    setError(null);
    setProof(null);
    const captured = signature;
    const baseline = currentVersion === undefined ? undefined : { expectedVersion: currentVersion };
    try {
      const preview: Preview =
        subject.kind === 'flow'
          ? { kind: 'flow', value: await api.validateFlow(subject.request, baseline) }
          : {
              kind: 'configuration',
              value: await api.validateConfiguration(subject.request, baseline),
            };
      if (latestSignatureRef.current === captured) setProof({ signature: captured, preview });
    } catch (failure) {
      if (
        baseline &&
        failure instanceof ManagementApiError &&
        failure.code === 'precondition_failed'
      ) {
        setBaselineReview({ kind: 'stale', error: failure });
      } else if (latestSignatureRef.current === captured) {
        setError(failure instanceof Error ? failure : new Error('Validation failed'));
      }
    } finally {
      setPending(false);
    }
  }
  async function execute(attempt: ConfirmedMutationAttempt<Subject>): Promise<Result> {
    // The transport serializes a mutable copy; the helper's frozen snapshot remains untouched.
    const captured = structuredClone(attempt.request) as Subject;
    try {
      if (captured.kind === 'flow')
        return currentVersion === undefined
          ? await api.createFlow(captured.request, attempt.headers)
          : await api.replaceFlow(
              captured.request.id,
              { definition: captured.request.definition },
              requireVersionedMutationHeaders(attempt.headers),
            );
      return currentVersion === undefined
        ? await api.createConfiguration(captured.request, attempt.headers)
        : await api.replaceConfiguration(
            captured.request.id,
            { definition: captured.request.definition },
            requireVersionedMutationHeaders(attempt.headers),
          );
    } catch (failure) {
      if (failure instanceof ManagementApiError) {
        if (failure.code === 'precondition_failed' && currentVersion !== undefined) {
          setBaselineReview({ kind: 'stale', error: failure });
          setProof(null);
        } else if (failure.validationIssues.length) {
          setError(failure);
          setProof(null);
        }
      }
      throw failure;
    }
  }
  async function refresh() {
    if (pending || currentVersion === undefined) return;
    setPending(true);
    setProof(null);
    setError(null);
    try {
      const { id } = subject.request;
      const [base, current] = await (subject.kind === 'flow'
        ? Promise.all([api.getFlow(id, currentVersion), api.currentFlow(id)])
        : Promise.all([api.getConfiguration(id, currentVersion), api.currentConfiguration(id)]));
      setBaselineReview({
        kind: 'loaded',
        version: publishedVersion(current),
        changes: publicationChanges(base, current),
      });
    } catch (failure) {
      setBaselineReview({
        kind: 'readFailed',
        error: failure instanceof Error ? failure : new Error('Baseline refresh failed'),
      });
    } finally {
      setPending(false);
    }
  }
  const displayedIssues = new Map(
    [...issues, ...returnedErrors].map((issue, index) => [
      issue.code === 'ambiguous_issue_presentation_slot'
        ? `issue-slot:${index}`
        : `${issue.field}:${issue.code}`,
      issue,
    ]),
  );
  return (
    <section aria-labelledby={`${regionId}-heading`}>
      <h3 id={`${regionId}-heading`}>{t('factory.validation')}</h3>
      {issues.length || returnedErrors.length ? (
        <ul role="alert">
          {Array.from(displayedIssues, ([key, issue]) =>
            'resource' in issue && issue.resource === 'document_bytes' ? (
              <li key={key}>
                <LimitFailure issue={issue} />
              </li>
            ) : (
              <li key={key}>
                <button type="button" onClick={() => focusFactoryField(issue.field)}>
                  {'node' in issue && issue.node
                    ? `${[issue.node, issue.outcome].filter(Boolean).join(' › ')} · `
                    : ''}
                  {validationFieldLabel(issue.field, t)}
                </button>{' '}
                ·{' '}
                {t(
                  issue.code === 'unavailable_reference' && isPermissionField(issue.field)
                    ? 'factory.unavailablePermissionHelp'
                    : (issue.code === 'incompatible_schema' &&
                          /^\/root\/terminals(?:\/|$)/u.test(issue.field)) ||
                        (issue.code === 'invalid_contract' && issue.field === '/root/terminals')
                      ? 'factory.incompatibleCompletionSchema'
                      : issue.field === '/data_schemas'
                        ? 'factory.commandReportSchemaNeeded'
                        : issue.field.endsWith('/protected_verification') &&
                            issue.code === 'invalid_contract'
                          ? 'factory.verificationIncompatible'
                          : issue.field.endsWith('/action/parameters/size_labels') &&
                              issue.code === 'unavailable_reference'
                            ? 'factory.classificationSetupNeeded'
                            : ISSUE_LABELS[issue.code],
                  {
                    name:
                      ('issue_slot' in issue ? issue.issue_slot : undefined) ??
                      issue.field.split('/').at(-1)?.replaceAll('~1', '/').replaceAll('~0', '~') ??
                      '',
                  },
                )}
                <LimitFailure issue={issue} />
                {'access_conflict' in issue && issue.access_conflict ? (
                  <AccessProfileConflict conflict={issue.access_conflict} />
                ) : null}
                <details>
                  <summary>{t('factory.routeDetails')}</summary>
                  <code>{issue.field}</code>
                </details>
              </li>
            ),
          )}
        </ul>
      ) : null}
      {baselineReview && !pending && !review ? (
        baselineReview.kind === 'loaded' ? (
          <div>
            <p role="status">{t('factory.reviewPublicationBaseline')}</p>
            <p>
              {currentVersion !== undefined ? (
                <>
                  <Link
                    to={publicationPath(subject, currentVersion)}
                    target="_blank"
                    rel="noopener"
                  >
                    {t('factory.openDraftBase', { version: currentVersion })}
                  </Link>
                  {' · '}
                </>
              ) : null}
              <Link
                to={publicationPath(subject, baselineReview.version)}
                target="_blank"
                rel="noopener"
              >
                {t('factory.openLatestPublication', { version: baselineReview.version })}
              </Link>
            </p>
            <p>{t('factory.publicationChanges')}</p>
            <pre
              className={styles.publicationChanges}
              role="region"
              aria-label={t('factory.publicationChanges')}
              tabIndex={0}
            >
              {baselineReview.changes || t('factory.noPublicationChanges')}
            </pre>
            <button
              type="button"
              onClick={() => {
                setCurrentVersion(baselineReview.version);
                setBaselineReview(null);
              }}
            >
              {t('factory.useReviewedVersion')}
            </button>
          </div>
        ) : (
          <QueryFailureNotice
            title={t('factory.validation')}
            error={baselineReview.error}
            onRetry={refresh}
            {...(baselineReview.kind === 'stale'
              ? { retryLabel: t('command.refreshCurrent') }
              : {})}
          />
        )
      ) : null}
      {error && server.length === 0 ? (
        <QueryFailureNotice title={t('factory.validation')} error={error} onRetry={validate} />
      ) : error instanceof ManagementApiError && error.requestId ? (
        <p>{t('query.requestId', { id: error.requestId })}</p>
      ) : null}
      <button
        type="button"
        disabled={!ready || pending || !!baselineReview || local.length > 0 || review !== null}
        onClick={() => void validate()}
      >
        {t('factory.validateDraft')}
      </button>
      <button
        type="button"
        disabled={!ready || !valid || returnedErrors.length > 0 || review !== null}
        onClick={(event) => {
          if (!proof) return;
          const flow =
            proof.preview.kind === 'flow'
              ? proof.preview.value
              : proof.preview.value.configuration.flow;
          setReview({
            signature,
            subject: structuredClone(subject),
            flow,
            returnFocus: event.currentTarget,
          });
        }}
      >
        {t('factory.reviewPublication')}
      </button>
      {valid && proof ? (
        <>
          <p>{t('factory.validationPassed')}</p>
          <ValidationPreview preview={proof.preview} />
        </>
      ) : null}
      {review ? (
        <ConfirmedCommand
          title={t(
            subject.kind === 'flow'
              ? 'factory.publishFlowTitle'
              : 'factory.publishConfigurationTitle',
          )}
          consequence={[
            t('factory.publishConsequence'),
            ...actionEffectsSummary(review.flow.closure.definitions, t),
          ].join('\n')}
          renderReview={
            <>
              {!reviewCurrent ? <p role="alert">{t('factory.publicationReviewStale')}</p> : null}
              <OutcomeIssuePresentationReview flow={review.flow} />
              <IssueInputReview flow={review.flow} />
              {fieldWrites.length ? (
                <section aria-label={t('factory.fillIssueFields')}>
                  <h3>{t('factory.fillIssueFields')}</h3>
                  {fieldsReviewed && capabilities.data?.issue_fields ? (
                    fieldWrites.map(({ key, node, outcome, write }) => (
                      <section key={key}>
                        <h4>
                          {node} · {outcome}
                        </h4>
                        <IssueFieldSaveReview
                          write={write}
                          choices={capabilities.data!.issue_fields!}
                        />
                      </section>
                    ))
                  ) : capabilities.isFetching ? (
                    <p role="status">{t('factory.loadingStepCapabilities')}</p>
                  ) : capabilities.error ? (
                    <QueryFailureNotice
                      title={t('factory.fillIssueFields')}
                      error={capabilities.error}
                      onRetry={() => void capabilities.refetch()}
                    />
                  ) : (
                    <p role="alert">{t('factory.fieldFormStale')}</p>
                  )}
                </section>
              ) : null}
            </>
          }
          confirmLabel={t('factory.confirmPublish')}
          request={review.subject}
          ready={ready && reviewCurrent && (!fieldWrites.length || fieldsReviewed)}
          execute={execute}
          queryClient={queryClient}
          invalidations={[
            {
              queryKey:
                subject.kind === 'flow'
                  ? queryKeys.factoryFlows(subject.request.project_id)
                  : queryKeys.factoryConfigurations(subject.request.project_id),
            },
            { queryKey: queryKeys.factoryCurrent(subject.kind, subject.request.id) },
            {
              queryKey:
                subject.kind === 'flow'
                  ? queryKeys.factoryFlowVersions(subject.request.id)
                  : queryKeys.factoryConfigurationVersions(subject.request.id),
            },
            { queryKey: queryKeys.audit },
          ]}
          {...(currentVersion === undefined ? {} : { version: currentVersion, onRefresh: refresh })}
          onClose={() => setReview(null)}
          onSucceeded={(result) => {
            const published = publishedVersion(result.resource);
            setCurrentVersion(published);
            setProof(null);
            if ('flow' in result.resource) onFlowPublished?.(published);
          }}
          returnFocus={review.returnFocus}
          renderSuccess={(result) => (
            <>
              <p>{t('factory.published')}</p>
              <Link to={publicationPath(review.subject, publishedVersion(result.resource))}>
                {t('factory.openPublished')}
              </Link>
            </>
          )}
        />
      ) : null}
    </section>
  );
}
function actionEffectsSummary(
  definitions: readonly components['schemas']['FactoryFlowDefinition'][],
  t: ReturnType<typeof usePresentation>['t'],
) {
  let hasSourceEffects = false;
  const summary = definitions.flatMap((definition) =>
    definition.nodes.flatMap((node) => {
      if (node.profile_selection) {
        const selection = node.profile_selection;
        return [
          `${node.key} · ${t('factory.stageProfiles')} · ${selection.role.id} v${selection.role.version} · ${selection.policy.mode} · ${Object.entries(
            selection.candidates,
          )
            .map(
              ([alias, candidate]) =>
                `${alias}: ${candidate.profile.definition.name} · ${candidate.profile.reference.id} v${candidate.profile.reference.version}`,
            )
            .join(
              '; ',
            )} · ${selection.failure.kind}${selection.failure.kind === 'reserve_profile' ? `: ${selection.failure.candidate}` : ''}`,
        ];
      }
      if (node.action?.action === 'transition_issue') {
        const selected = node.action
          .parameters as components['schemas']['FactoryIssueStatusActionParameters'];
        return [
          `${t('factory.issueStatusAction')} · ${node.key}: ${t('factory.issueStatusPinned', { workflow: selected.workflow_id, version: selected.workflow_version, transition: selected.transition_id, outcome: selected.outcome })}`,
        ];
      }
      if (node.action?.action !== 'set_status') return [];
      const parameters = node.action
        .parameters as components['schemas']['FactoryWorkStatusActionParameters'];
      const update = parameters?.source_update;
      if (!update) return [];
      hasSourceEffects = true;
      return [
        `${node.key}: ${update.effects.status}; ${update.source.resource.identity}; ${update.reporter.configuration.identity} · ${update.reporter.configuration.version} · ${update.reporter.configuration.digest}; ${t('factory.addEffect')}: ${update.effects.add.join(', ')}; ${t('factory.removeEffect')}: ${update.effects.remove.join(', ')}; ${t('factory.taskState')}: ${update.effects.state ?? t('factory.preserveState')}`,
      ];
    }),
  );
  return hasSourceEffects ? [t('factory.independentEffects'), ...summary] : summary;
}
function ValidationPreview({ preview }: { preview: Preview }) {
  const { t } = usePresentation();
  const flow = preview.kind === 'flow' ? preview.value : preview.value.configuration.flow;
  const diagnostics = preview.value.diagnostics;
  return (
    <section>
      <h4>{t('factory.normalized')}</h4>
      <p>{t('factory.definitionCount', { count: flow.closure.definitions.length })}</p>
      <details>
        <summary>{t('factory.admissionLimitsDetails')}</summary>
        <dl>
          {Object.entries(flow.limits.budget).map(([key, value]) => (
            <div key={key}>
              <dt>{key}</dt>
              <dd>{value}</dd>
            </div>
          ))}
        </dl>
      </details>
      <p>{t('factory.authorityNarrowing')}</p>
      {diagnostics ? (
        <>
          <h4>{t('factory.requiredCapabilities')}</h4>
          <ul>
            {[
              ...diagnostics.required_node_capabilities,
              ...diagnostics.required_agent_capabilities,
            ].map((reference) => (
              <li key={`${reference.identity}:${reference.version}:${reference.digest}`}>
                {reference.identity} · {reference.version}
              </li>
            ))}
            {diagnostics.required_backend_capabilities.map((capability) => (
              <li key={capability}>{capability}</li>
            ))}
          </ul>
          <ConstraintReview diagnostics={diagnostics} />
        </>
      ) : null}
    </section>
  );
}
