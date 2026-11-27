import { useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { createIssueResultPanelsApi, type IssueResultPanelsApi } from '../api/issueResults';
import { queryKeys } from '../app/query';
import { usePresentation } from '../app/presentation/PresentationProvider';
import { IssueArtifactContent } from './IssueArtifactContent';
import { QueryFailureNotice, QueryLoadingNotice } from './QueryStateNotice';
import type { components } from '../../.generated/api/schema';

const defaultApi = createIssueResultPanelsApi();

/** Lists exact Work materials; content still requires a separate explicit, authorized read. */
export function FactoryActionMaterials({
  projectId,
  issueId,
  workId,
  records,
  codeReview,
  candidate,
  api = defaultApi,
}: {
  projectId: string;
  issueId: string;
  workId: string;
  records: readonly string[];
  codeReview: boolean;
  candidate?: components['schemas']['FactoryCandidateSubject'] | null;
  api?: Pick<IssueResultPanelsApi, 'artifacts' | 'content'>;
}) {
  const { t } = usePresentation();
  const [after, setAfter] = useState<string | null>(null);
  const query = useQuery({
    queryKey: queryKeys.issueArtifacts(projectId, issueId, workId, after),
    gcTime: 0,
    retry: false,
    queryFn: ({ signal }) => api.artifacts(projectId, issueId, workId, after, signal),
  });
  const page = query.data;
  const items =
    page?.items.filter(
      (item) =>
        item.group === 'original_input' ||
        (item.record !== null &&
          records.includes(item.record) &&
          (!codeReview ||
            (candidate &&
              item.subject &&
              item.subject.candidate_revision === candidate.candidate_revision &&
              item.subject.changeset_digest === candidate.changeset_digest &&
              item.subject.exact.project_id === candidate.exact.project_id &&
              item.subject.exact.repository_id === candidate.exact.repository_id &&
              item.subject.exact.base_revision === candidate.exact.base_revision))),
    ) ?? [];
  return (
    <section aria-label={t('factoryActions.materials')}>
      <h4>{t('factoryActions.materials')}</h4>
      {query.isPending ? <QueryLoadingNotice label={t('factoryActions.materials')} /> : null}
      {query.error ? (
        <QueryFailureNotice
          title={t('factoryActions.materials')}
          error={query.error}
          onRetry={query.refetch}
        />
      ) : null}
      {items.map((item) => (
        <div key={item.artifact.artifact_id}>
          <p>{item.metadata?.name ?? t('issueResults.unavailableArtifact')}</p>
          <p>{t(`issueResults.availability.${item.availability}`)}</p>
          {item.subject ? (
            <p>
              {item.subject.candidate_revision} · {item.subject.changeset_digest}
            </p>
          ) : null}
          {item.record ? <p>{item.record}</p> : null}
          {item.availability === 'available' &&
          item.metadata &&
          !query.error &&
          page?.coverage === 'partial' ? (
            <IssueArtifactContent
              api={api}
              issue={{ project_id: projectId, id: issueId }}
              work={workId}
              artifact={{ id: item.artifact.artifact_id, name: item.metadata.name }}
            />
          ) : null}
        </div>
      ))}
      {page && codeReview && !items.some((item) => item.metadata?.media_type === 'text/x-diff') ? (
        <p>{t('factoryActions.patchMissing')}</p>
      ) : null}
      {page?.next_cursor ? (
        <button onClick={() => setAfter(page.next_cursor)}>
          {t('factoryActions.moreMaterials')}
        </button>
      ) : null}
      {after ? <button onClick={() => setAfter(null)}>{t('factoryActions.first')}</button> : null}
    </section>
  );
}
