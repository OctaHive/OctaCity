import type { IssueWorkflowsApi } from '../../api/issueWorkflows';
import { factoryResourceId } from './filters';
import { useEffect, useRef, useState } from 'react';
import { ConfigurationPolicyOverview } from './ConfigurationPolicyBinding';
import { FactoryAuthoring } from './FactoryAuthoring';
import { FactoryWorkForm, type FactoryWorkSources } from './FactoryWorkForm';
import { useQuery } from '@tanstack/react-query';
import { Link, useSearchParams } from 'react-router-dom';
import { queryKeys } from '../../app/query';
import { usePresentation } from '../../app/presentation/PresentationProvider';
import { PagedExplorerBranch, useCursorPage } from '../../shared/PagedExplorerBranch';
import { QueryFailureNotice, QueryLoadingNotice } from '../../shared/QueryStateNotice';
import type { FactoryApi, FactoryConfiguration, FactoryFlowDetails } from './api';
import { FactoryPipelineInputs } from './FactoryPipelineInputs';
import { FactoryPools } from './FactoryPools';
import { ManagementApiError } from '../../api/client';
import { useFactoryChoices } from './useFactoryChoices';
import styles from './Factory.module.css';
import { aiSettingsPath } from '../../app/routes';
import { flowLabel } from './flowLabels';
import { VersionPicker } from './VersionPicker';
import { BUDGET_LABELS } from './ResourceEditors';
import { formatBytes } from '../../shared/display';
import {
  FactoryDefinitionDeletion,
  type FactoryDeletionSelection,
} from './FactoryDefinitionDeletion';

/** Published identities are selected from visible bounded pages; edits use separate drafts. */
export function FactoryDefinitions({
  api,
  workflows,
  projectId,
  workSources,
}: {
  api: FactoryApi;
  workflows?: IssueWorkflowsApi | undefined;
  projectId: string;
  workSources?: FactoryWorkSources | undefined;
}) {
  const { t } = usePresentation();
  const configurationsHeadingRef = useRef<HTMLHeadingElement>(null);
  const flowsHeadingRef = useRef<HTMLHeadingElement>(null);
  const [deleting, setDeleting] = useState<FactoryDeletionSelection | null>(null);
  const [manualAuthoring, setManualAuthoring] = useState<{
    kind: 'flow' | 'configuration' | 'work';
    id: string | null;
    version: number | null;
  } | null>(null);
  const [params, setParams] = useSearchParams();
  const choices = useFactoryChoices(api, projectId);
  const canAuthor = choices.data !== undefined && choices.error === null;
  const configurations = useCursorPage(
    queryKeys.factoryConfigurations(projectId),
    (cursor, signal) => api.listConfigurations(projectId, cursor, signal),
  );
  const flows = useCursorPage(queryKeys.factoryFlows(projectId), async (cursor, signal) => {
    const page = await api.listFlows(projectId, cursor, signal);
    return {
      ...page,
      items: page.items.map((item) => ({ ...item, id: item.flow.closure.root.id })),
    };
  });
  const hasPublishedFlow =
    flows.data?.pages.some((page) => page.items.length > 0) && !flows.isError;
  const selectedConfiguration = factoryResourceId(params.get('configuration_id'));
  const selectedFlow = factoryResourceId(params.get('flow_definition_id'));
  // Both entry points resolve one active draft. Creation guards and editor
  // mounting must never disagree about a correction opened from Run details.
  const correction =
    selectedConfiguration && params.get('edit_configuration') === selectedConfiguration
      ? {
          kind: 'configuration' as const,
          id: selectedConfiguration,
          version: readVersion(params.get('configuration_version'), 0),
        }
      : selectedFlow && params.get('edit_flow') === selectedFlow
        ? {
            kind: 'flow' as const,
            id: selectedFlow,
            version: readVersion(params.get('flow_version'), 0),
          }
        : null;
  const authoring = manualAuthoring ?? correction;

  const listedConfiguration = configurations.data?.pages
    .flatMap(({ items }) => items)
    .find(({ id }) => id === selectedConfiguration);
  const listedFlow = flows.data?.pages
    .flatMap(({ items }) => items)
    .find(({ id }) => id === selectedFlow);

  const retainedConfiguration = useDraftSummary(
    projectId,
    authoring?.kind === 'configuration' && authoring.id === selectedConfiguration
      ? selectedConfiguration
      : null,
    listedConfiguration,
  );
  const retainedFlow = useDraftSummary(
    projectId,
    authoring?.kind === 'flow' && authoring.id === selectedFlow ? selectedFlow : null,
    listedFlow,
  );

  const currentConfiguration = useQuery({
    queryKey: queryKeys.factoryCurrent('configuration', selectedConfiguration ?? ''),
    queryFn: ({ signal }) => {
      if (!selectedConfiguration) throw new Error('Configuration selection is missing');
      return api.currentConfiguration(selectedConfiguration, signal);
    },
    enabled:
      selectedConfiguration !== null && configurations.data !== undefined && !listedConfiguration,
    refetchOnMount: false,
  });
  const currentFlow = useQuery({
    queryKey: queryKeys.factoryCurrent('flow', selectedFlow ?? ''),
    queryFn: ({ signal }) => {
      if (!selectedFlow) throw new Error('Flow selection is missing');
      return api.currentFlow(selectedFlow, signal);
    },
    enabled: selectedFlow !== null && flows.data !== undefined && !listedFlow,
    refetchOnMount: false,
  });
  const revealedConfiguration =
    currentConfiguration.data?.configuration.reference.project_id === projectId
      ? {
          ...currentConfiguration.data.configuration.reference,
          enabled: currentConfiguration.data.configuration.enabled,
          created_at_unix_ms: currentConfiguration.data.published_at_unix_ms,
          published_at_unix_ms: currentConfiguration.data.published_at_unix_ms,
        }
      : null;
  const revealedFlow =
    currentFlow.data?.project_id === projectId
      ? { ...currentFlow.data, id: currentFlow.data.flow.closure.root.id }
      : null;
  // Resolve a versionless correction once, before mounting an editor with unsaved state.
  const correctionParameter = correction?.version === 0 ? `${correction.kind}_version` : null;
  const correctionVersion =
    correction?.kind === 'configuration'
      ? (listedConfiguration ?? revealedConfiguration)?.version
      : (listedFlow ?? revealedFlow)?.flow.closure.root.version;
  useEffect(() => {
    if (!correctionParameter || correctionVersion === undefined) return;
    const next = new URLSearchParams(params);
    next.set(correctionParameter, String(correctionVersion));
    setParams(next, { replace: true });
  }, [correctionParameter, correctionVersion, params, setParams]);

  const withoutCorrection = () => {
    const next = new URLSearchParams(params);
    for (const key of ['edit_configuration', 'edit_flow', 'focus_field']) next.delete(key);
    return next;
  };
  const select = (kind: 'configuration' | 'flow', id: string, version: number, replace = false) => {
    setManualAuthoring(null);
    const next = withoutCorrection();
    next.set(kind === 'configuration' ? 'configuration_id' : 'flow_definition_id', id);
    next.set(`${kind}_version`, String(version));
    setParams(next, { replace });
  };
  const discard = () => {
    setManualAuthoring(null);
    setParams(withoutCorrection(), { replace: true });
  };
  return (
    <section className={styles.definitions}>
      <Link to={aiSettingsPath(projectId)}>{t('factory.agents')}</Link>
      {choices.isPending ? <QueryLoadingNotice label={t('factory.choices')} /> : null}
      {choices.error !== null ? (
        <QueryFailureNotice
          title={
            choices.error instanceof ManagementApiError &&
            choices.error.code === 'capability_unavailable'
              ? t('factory.authoringUnavailable')
              : t('factory.choices')
          }
          error={choices.error}
          onRetry={choices.refetch}
        />
      ) : null}
      <button
        type="button"
        disabled={!canAuthor || authoring !== null || !hasPublishedFlow}
        onClick={() => setManualAuthoring({ kind: 'configuration', id: null, version: null })}
      >
        {t('factory.createConfiguration')}
      </button>
      {flows.data && !hasPublishedFlow && !flows.isError ? (
        <p>{t('factory.pipelineNeedsGraph')}</p>
      ) : null}
      <button
        type="button"
        disabled={!canAuthor || authoring !== null}
        onClick={() => setManualAuthoring({ kind: 'flow', id: null, version: null })}
      >
        {t('factory.addPipeline')}
      </button>
      <button
        type="button"
        disabled={!canAuthor || authoring !== null || workSources === undefined}
        onClick={() => setManualAuthoring({ kind: 'work', id: null, version: null })}
      >
        {t('factory.admitWork')}
      </button>
      {authoring?.kind === 'work' && workSources ? (
        <FactoryWorkForm
          api={api}
          sources={workSources}
          projectId={projectId}
          onDiscard={() => setManualAuthoring(null)}
        />
      ) : authoring?.kind !== 'work' && authoring?.id === null ? (
        <FactoryAuthoring
          repositories={workSources}
          workflows={workflows}
          key={authoring.kind}
          api={api}
          projectId={projectId}
          kind={authoring.kind}
          onDiscard={() => setManualAuthoring(null)}
        />
      ) : null}
      <h2 ref={configurationsHeadingRef} tabIndex={-1}>
        {t('factory.configurations')}
      </h2>
      {currentConfiguration.isError ? (
        <QueryFailureNotice
          title={t('factory.configurations')}
          error={currentConfiguration.error}
          onRetry={currentConfiguration.refetch}
        />
      ) : null}
      <PagedExplorerBranch
        query={configurations}
        revealed={revealedConfiguration ?? retainedConfiguration}
        labels={labels(t('factory.configurations'), t('factory.moreConfigurations'))}
        empty={t('factory.unconfigured')}
      >
        {(items) => (
          <ul className={styles.definitionList}>
            {items.map((item) => (
              <li key={item.id} className={styles.definitionItem}>
                <button
                  type="button"
                  onClick={() => select('configuration', item.id, item.version)}
                >
                  {t('factory.inspectConfiguration', { version: item.version })}
                </button>
                {selectedConfiguration === item.id ? (
                  <ConfigurationDetails
                    onDelete={(trigger) =>
                      setDeleting({
                        kind: 'configuration',
                        id: item.id,
                        projectId,
                        version: item.version,
                        name: t('factory.configurations'),
                        trigger,
                      })
                    }
                    workflows={workflows}
                    key={`${item.id}:${params.get('configuration_version')}`}
                    api={api}
                    summary={item}
                    repositories={workSources}
                    canAuthor={canAuthor}
                    onManual={
                      workSources
                        ? () => setManualAuthoring({ kind: 'work', id: null, version: null })
                        : undefined
                    }
                    editing={
                      authoring?.kind === 'configuration' &&
                      authoring.id === item.id &&
                      authoring.version ===
                        readVersion(params.get('configuration_version'), item.version)
                    }
                    onEdit={() =>
                      setManualAuthoring({
                        kind: 'configuration',
                        id: item.id,
                        version: readVersion(params.get('configuration_version'), item.version),
                      })
                    }
                    onDiscard={discard}
                    version={readVersion(params.get('configuration_version'), item.version)}
                    changeVersion={(selected) => select('configuration', item.id, selected)}
                  />
                ) : null}
              </li>
            ))}
          </ul>
        )}
      </PagedExplorerBranch>
      <h2 ref={flowsHeadingRef} tabIndex={-1}>
        {t('factory.flows')}
      </h2>
      {currentFlow.isError ? (
        <QueryFailureNotice
          title={t('factory.flows')}
          error={currentFlow.error}
          onRetry={currentFlow.refetch}
        />
      ) : null}
      <PagedExplorerBranch
        query={flows}
        revealed={revealedFlow ?? retainedFlow}
        labels={labels(t('factory.flows'), t('factory.moreFlows'))}
        empty={t('factory.noFlows')}
      >
        {(items) => (
          <ul className={styles.definitionList}>
            {items.map((item) => (
              <li key={item.id} className={styles.definitionItem}>
                <button
                  type="button"
                  onClick={() => select('flow', item.id, item.flow.closure.root.version)}
                >
                  {flowLabel(item.flow, t('factory.immutableFlow'))}
                </button>
                {selectedFlow === item.id ? (
                  <FlowDetails
                    onDelete={(trigger) =>
                      setDeleting({
                        kind: 'flow',
                        id: item.id,
                        projectId,
                        version: item.flow.closure.root.version,
                        name: flowLabel(item.flow, t('factory.immutableFlow')),
                        trigger,
                      })
                    }
                    repositories={workSources}
                    workflows={workflows}
                    key={`${item.id}:${params.get('flow_version')}`}
                    api={api}
                    summary={item}
                    canAuthor={canAuthor}
                    editing={
                      authoring?.kind === 'flow' &&
                      authoring.id === item.id &&
                      authoring.version ===
                        readVersion(params.get('flow_version'), item.flow.closure.root.version)
                    }
                    onEdit={() =>
                      setManualAuthoring({
                        kind: 'flow',
                        id: item.id,
                        version: readVersion(
                          params.get('flow_version'),
                          item.flow.closure.root.version,
                        ),
                      })
                    }
                    onDiscard={discard}
                    version={readVersion(
                      params.get('flow_version'),
                      item.flow.closure.root.version,
                    )}
                    changeVersion={(selected, replace) =>
                      select('flow', item.id, selected, replace)
                    }
                  />
                ) : null}
              </li>
            ))}
          </ul>
        )}
      </PagedExplorerBranch>
      {deleting ? (
        <FactoryDefinitionDeletion
          selection={deleting}
          api={api}
          fallbackFocusRef={deleting.kind === 'flow' ? flowsHeadingRef : configurationsHeadingRef}
          onClose={() => setDeleting(null)}
          onDeleted={() => {
            const next = new URLSearchParams(params);
            next.delete(deleting.kind === 'flow' ? 'flow_definition_id' : 'configuration_id');
            next.delete(deleting.kind === 'flow' ? 'flow_version' : 'configuration_version');
            setParams(next, { replace: true });
            setManualAuthoring((current) =>
              current?.kind === deleting.kind && current.id === deleting.id ? null : current,
            );
            setDeleting(null);
          }}
        />
      ) : null}
    </section>
  );
}

function ConfigurationDetails({
  repositories,
  onManual,
  api,
  workflows,
  summary,
  version,
  changeVersion,
  editing,
  onEdit,
  onDiscard,
  onDelete,
  canAuthor,
}: {
  onManual?: (() => void) | undefined;
  repositories?: FactoryWorkSources | undefined;
  api: FactoryApi;
  workflows?: IssueWorkflowsApi | undefined;
  summary: FactoryConfiguration;
  version: number;
  changeVersion: (version: number) => void;
  editing: boolean;
  onEdit: () => void;
  onDiscard: () => void;
  onDelete: (trigger: HTMLElement) => void;
  canAuthor: boolean;
}) {
  const { t, locale } = usePresentation();
  const query = useQuery({
    queryKey: queryKeys.factoryConfiguration(summary.id, version),
    queryFn: ({ signal }) => api.getConfiguration(summary.id, version, signal),
  });
  if (query.isPending) return <QueryLoadingNotice label={t('factory.configurations')} />;
  if (query.data === undefined)
    return (
      <QueryFailureNotice
        title={t('factory.configurations')}
        error={query.error}
        onRetry={query.refetch}
      />
    );
  const configuration = query.data.configuration;
  return (
    <section
      className={styles.definitionDetails}
      aria-label={t('factory.configurationVersion', { version })}
    >
      <header className={styles.definitionToolbar}>
        <h3>{t('factory.configurationVersion', { version })}</h3>
        <VersionPicker current={summary.version} selected={version} onChange={changeVersion} />
      </header>
      <dl className={styles.definitionFacts}>
        <div>
          <dt>{t('factory.rootFlow')}</dt>
          <dd>{flowLabel(configuration.flow, t('factory.immutableFlow'))}</dd>
        </div>
        <div>
          <dt>{t('factory.executionIntake')}</dt>
          <dd>
            {t(configuration.enabled ? 'factory.executionEnabled' : 'factory.executionDisabled')}
          </dd>
        </div>
      </dl>
      <section>
        <h4>{t('factory.hardBudget')}</h4>
        <dl className={styles.definitionFacts}>
          {(Object.keys(BUDGET_LABELS) as (keyof typeof configuration.hard_budget)[]).map((key) => (
            <div key={key}>
              <dt>
                {t(
                  key === 'max_elapsed_millis'
                    ? 'factory.executionTime'
                    : key === 'max_output_bytes'
                      ? 'factory.resultSizeLimit'
                      : BUDGET_LABELS[key],
                )}
              </dt>
              <dd>
                {key === 'max_output_bytes'
                  ? formatBytes(configuration.hard_budget[key], locale)
                  : key === 'max_elapsed_millis'
                    ? t('factory.elapsedSeconds', {
                        value: (configuration.hard_budget[key] / 1000).toLocaleString(locale),
                      })
                    : configuration.hard_budget[key].toLocaleString(locale)}
              </dd>
            </div>
          ))}
        </dl>
      </section>
      <ConfigurationPolicyOverview
        project={configuration.reference.project_id}
        kind="launch"
        binding={configuration.admission_policy}
      />
      <ConfigurationPolicyOverview
        project={configuration.reference.project_id}
        kind="access"
        binding={configuration.permission_ceiling}
      />
      <details>
        <summary>{t('factory.definitionDetails')}</summary>
        <dl className={styles.definitionFacts}>
          <div>
            <dt>{t('factory.admissionPolicy')}</dt>
            <dd>
              <span>
                {'project_policy' in configuration.admission_policy
                  ? `${configuration.admission_policy.project_policy.id} · ${configuration.admission_policy.project_policy.version}`
                  : `${configuration.admission_policy.identity} · ${configuration.admission_policy.version}`}
              </span>
              <br />
              {'project_policy' in configuration.admission_policy
                ? configuration.admission_policy.project_policy.digest
                : configuration.admission_policy.digest}
            </dd>
          </div>
          <div>
            <dt>{t('factory.permissionCeiling')}</dt>
            <dd>
              <span>
                {'project_policy' in configuration.permission_ceiling
                  ? `${configuration.permission_ceiling.project_policy.id} · ${configuration.permission_ceiling.project_policy.version}`
                  : `${configuration.permission_ceiling.identity} · ${configuration.permission_ceiling.version}`}
              </span>
              <br />
              {'project_policy' in configuration.permission_ceiling
                ? configuration.permission_ceiling.project_policy.digest
                : configuration.permission_ceiling.digest}
            </dd>
          </div>
          {Object.entries(configuration.hard_budget).map(([key, amount]) => (
            <div key={key}>
              <dt>{key}</dt>
              <dd>{amount}</dd>
            </div>
          ))}
        </dl>
      </details>
      {editing ? (
        <FactoryAuthoring
          repositories={repositories}
          workflows={workflows}
          api={api}
          baseline={query.data}
          onDiscard={onDiscard}
        />
      ) : (
        <div className={styles.definitionActions}>
          <button type="button" disabled={!canAuthor} onClick={onEdit}>
            {t('factory.editConfiguration')}
          </button>
          <button type="button" onClick={(event) => onDelete(event.currentTarget)}>
            {t('factory.deleteConfiguration')}
          </button>
        </div>
      )}
      <FactoryPipelineInputs
        configuration={query.data}
        onManual={onManual}
        repositories={repositories}
      />
      <FactoryPools api={api} configuration={query.data} />
    </section>
  );
}

function FlowDetails({
  repositories,
  api,
  workflows,
  summary,
  version,
  changeVersion,
  editing,
  onEdit,
  onDiscard,
  onDelete,
  canAuthor,
}: {
  repositories?: FactoryWorkSources | undefined;
  api: FactoryApi;
  workflows?: IssueWorkflowsApi | undefined;
  summary: FactoryFlowDetails;
  version: number;
  changeVersion: (version: number, replace?: boolean) => void;
  editing: boolean;
  onEdit: () => void;
  onDiscard: () => void;
  onDelete: (trigger: HTMLElement) => void;
  canAuthor: boolean;
}) {
  const { t } = usePresentation();
  const query = useQuery({
    queryKey: queryKeys.factoryFlow(summary.flow.closure.root.id, version),
    queryFn: ({ signal }) => api.getFlow(summary.flow.closure.root.id, version, signal),
  });
  if (query.isPending) return <QueryLoadingNotice label={t('factory.flows')} />;
  if (query.data === undefined)
    return (
      <QueryFailureNotice title={t('factory.flows')} error={query.error} onRetry={query.refetch} />
    );
  return (
    <section className={styles.definitionDetails}>
      <header className={styles.definitionToolbar}>
        <h3>
          {query.data.flow.closure.definitions.find(
            (definition) =>
              definition.reference.id === query.data.flow.closure.root.id &&
              definition.reference.version === query.data.flow.closure.root.version,
          )?.name ?? t('factory.immutableFlow')}
        </h3>
        <VersionPicker
          current={summary.flow.closure.root.version}
          selected={version}
          onChange={changeVersion}
        />
      </header>
      {editing ? (
        <FactoryAuthoring
          repositories={repositories}
          workflows={workflows}
          api={api}
          baseline={query.data}
          onDiscard={onDiscard}
          onFlowPublished={(published) => changeVersion(published, true)}
        />
      ) : (
        <button type="button" disabled={!canAuthor} onClick={onEdit}>
          {t('factory.editFlow')}
        </button>
      )}
      {!editing ? (
        <button type="button" onClick={(event) => onDelete(event.currentTarget)}>
          {t('factory.deletePipeline')}
        </button>
      ) : null}
      {query.data.flow.closure.definitions.map((definition) => (
        <section key={`${definition.reference.id}:${definition.reference.version}`}>
          <h4>{definition.entry}</h4>
          <ul>
            {definition.nodes.map((node) => (
              <li key={node.key}>
                {node.key} · {node.kind}
              </li>
            ))}
          </ul>
        </section>
      ))}
    </section>
  );
}

/** Keep an open draft's row mounted while its identity is outside a loaded page. */
function useDraftSummary<T extends { id: string; project_id: string }>(
  projectId: string,
  draftId: string | null,
  listed: T | undefined,
): T | null {
  const [retained, setRetained] = useState<T | null>(null);
  const next =
    listed?.id === draftId && listed.project_id === projectId
      ? listed
      : retained?.id === draftId && retained.project_id === projectId
        ? retained
        : null;
  if (next !== retained) setRetained(next);
  return next;
}

function readVersion(raw: string | null, fallback: number) {
  const value = raw === null ? fallback : Number(raw);
  return Number.isSafeInteger(value) && value > 0 ? value : fallback;
}
function labels(label: string, loadMore: string) {
  return { failure: label, loading: label, stale: label, loadMore, loadingMore: label };
}
