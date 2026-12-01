import { CONSOLE_PATHS } from '../../app/routes';
import { factoryRunOutcome } from '../../shared/factoryRunOutcome';
import type { IssueWorkflowsApi } from '../../api/issueWorkflows';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { Link, useParams, useSearchParams } from 'react-router-dom';
import type { FactoryWorkSources } from './FactoryWorkForm';
import { FactoryDefinitions } from './FactoryDefinitions';
import { FactoryRunDiagnostics } from './FactoryRunDiagnostics';
import {
  AGENT_ACTIVITY_REFRESH_MILLISECONDS,
  isCommandQueryReady,
  OPERATOR_ATTENTION_REFRESH_MILLISECONDS,
  queryKeys,
} from '../../app/query';
import { usePresentation } from '../../app/presentation/PresentationProvider';
import { PagedExplorerBranch, useCursorPage } from '../../shared/PagedExplorerBranch';
import {
  QueryBackgroundNotice,
  QueryFailureNotice,
  QueryLoadingNotice,
} from '../../shared/QueryStateNotice';
import type { FactoryApi, FactoryRun } from './api';
import { factorySearch, readFactoryFilters, readFactoryProjectId } from './filters';
import styles from './Factory.module.css';

export function FactoryLandingView({
  api,
  workSources,
  workflows,
}: {
  api: FactoryApi;
  workSources?: FactoryWorkSources | undefined;
  workflows?: IssueWorkflowsApi | undefined;
}) {
  const { t } = usePresentation();
  const [params] = useSearchParams();
  const filters = readFactoryFilters(params);
  const projectId = readFactoryProjectId(params);
  const query = useCursorPage(queryKeys.factoryRuns(projectId, filters), (cursor, signal) =>
    api.listRuns(projectId, filters, cursor, signal),
  );
  return (
    <section className={styles.workspace}>
      <h1>{t('section.factory')}</h1>
      <Link to={CONSOLE_PATHS.factoryActions}>{t('factoryActions.workspace')}</Link>
      <p>{t('factory.introduction')}</p>
      {projectId ? (
        <FactoryDefinitions
          workflows={workflows}
          key={projectId}
          api={api}
          workSources={workSources}
          projectId={projectId}
        />
      ) : null}
      <PagedExplorerBranch
        query={query}
        empty={t('factory.noRuns')}
        labels={{
          failure: t('section.factory'),
          loading: t('section.factory'),
          stale: t('section.factory'),
          loadMore: t('factory.moreRuns'),
          loadingMore: t('section.factory'),
        }}
      >
        {(items) => (
          <ul>
            {items.map((run) => (
              <li key={run.id}>
                <Link to={`/factory/${encodeURIComponent(run.id)}${factorySearch(filters)}`}>
                  {run.external_identity}
                </Link>
                <span> · {factoryRunOutcome(run)}</span>
              </li>
            ))}
          </ul>
        )}
      </PagedExplorerBranch>
    </section>
  );
}

export function FactoryRunView({ api }: { api: FactoryApi }) {
  const { factoryRunId } = useParams();
  const [params] = useSearchParams();
  const { t, preferences, toggleFavorite } = usePresentation();
  const client = useQueryClient();
  const runKey = queryKeys.factoryRun(factoryRunId ?? null);
  const query = useQuery<FactoryRun>({
    queryKey: runKey,
    refetchInterval: (query) => {
      const state = query.state.data?.state;
      if (state === 'running' || state === 'waiting') return AGENT_ACTIVITY_REFRESH_MILLISECONDS;
      return state === 'stopped' || state === 'admitted'
        ? OPERATOR_ATTENTION_REFRESH_MILLISECONDS
        : false;
    },
    queryFn: ({ signal }) => {
      if (factoryRunId === undefined) throw new Error('Factory Run route is missing');
      return api.getRun(factoryRunId, signal);
    },
  });
  if (query.isPending) return <QueryLoadingNotice label={t('factory.run')} />;
  if (query.data === undefined)
    return (
      <QueryFailureNotice error={query.error} title={t('factory.run')} onRetry={query.refetch} />
    );
  const ownerParams = new URLSearchParams(factorySearch(readFactoryFilters(params)));
  ownerParams.set('project_id', query.data.project_id);
  ownerParams.set('configuration_id', query.data.configuration_id);
  ownerParams.set('configuration_version', String(query.data.configuration_version));
  const favorite = preferences.favorites.some(
    (identity) => identity.kind === 'factory_run' && identity.id === query.data.id,
  );
  return (
    <section className={styles.workspace}>
      <header className={styles.runHeader}>
        <div>
          <h1>{t('factory.run')}</h1>
          <h2>{query.data.external_identity}</h2>
        </div>
        <div className={styles.runToolbar}>
          <button
            type="button"
            aria-pressed={favorite}
            onClick={() => toggleFavorite({ kind: 'factory_run', id: query.data.id })}
          >
            {t(favorite ? 'factory.removeFavorite' : 'factory.addFavorite')}
          </button>
          <Link to={`/factory?${ownerParams.toString()}`}>{t('factory.openProject')}</Link>
        </div>
      </header>
      <QueryBackgroundNotice
        label={t('factory.run')}
        error={query.error}
        fetching={query.isFetching}
        onRetry={query.refetch}
      />
      <FactoryRunDiagnostics
        key={query.data.id}
        api={api}
        run={query.data}
        runRead={{
          ready: isCommandQueryReady(query),
          fetchStatus: query.fetchStatus,
          error: query.error,
          refetch: query.refetch,
          checkVersion: (version) => {
            const current = client.getQueryState<FactoryRun>(runKey);
            return isCommandQueryReady(current) && current?.data?.version === version;
          },
        }}
      />
    </section>
  );
}
