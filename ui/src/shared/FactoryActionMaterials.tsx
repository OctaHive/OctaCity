import { useId, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { createIssueResultPanelsApi, type IssueResultPanelsApi } from '../api/issueResults';
import { queryKeys } from '../app/query';
import { usePresentation } from '../app/presentation/PresentationProvider';
import { IssueArtifactContent } from './IssueArtifactContent';
import { sameFactoryCandidate } from './factoryCandidate';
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
  canApprove = true,
  api = defaultApi,
}: {
  projectId: string;
  issueId: string;
  workId: string;
  records: readonly string[];
  codeReview: boolean;
  candidate?: components['schemas']['FactoryCandidateSubject'] | null;
  canApprove?: boolean;
  api?: Pick<IssueResultPanelsApi, 'artifacts' | 'content'>;
}) {
  const { t } = usePresentation();
  const materialsId = useId();
  const [after, setAfter] = useState<string | null>(null);
  const query = useQuery({
    queryKey: queryKeys.issueArtifacts(projectId, issueId, workId, after),
    gcTime: 0,
    retry: false,
    queryFn: ({ signal }) => api.artifacts(projectId, issueId, workId, after, signal),
  });
  const page = query.data;
  const canReadContent = !query.error && page?.coverage === 'partial';
  const candidateReview = codeReview || candidate != null;
  const items =
    page?.items.filter((item) => {
      const patch = item.metadata?.media_type === 'text/x-diff';
      if (item.group === 'original_input') return !candidateReview || !patch;
      if (item.record === null || !records.includes(item.record)) return false;
      if (!candidateReview) return true;
      if (!patch && item.specification_approvals?.some((approval) => records.includes(approval)))
        return true;
      if (item.subject == null) return !patch && item.group === 'report';
      return sameFactoryCandidate(item.subject, candidate);
    }) ?? [];
  const candidatePatch =
    candidateReview && canReadContent
      ? items.find(
          (item) =>
            item.candidate_patch === true &&
            item.metadata?.media_type === 'text/x-diff' &&
            item.availability === 'available',
        )
      : undefined;
  const emptyCandidatePatch = candidatePatch?.artifact.encoded_size === 0;
  const visibleItems = emptyCandidatePatch
    ? items.filter((item) => item !== candidatePatch)
    : items;
  const previewWarning = (
    <p>{t(canApprove ? 'factoryActions.patchMissing' : 'factoryActions.patchUnavailable')}</p>
  );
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
      {candidatePatch ? (
        <p>
          {candidatePatch.patch_base_revision
            ? t(
                candidatePatch.patch_base_revision === candidatePatch.subject?.exact.base_revision
                  ? 'factoryActions.originalPatchBase'
                  : 'factoryActions.incrementalPatchBase',
                { revision: candidatePatch.patch_base_revision },
              )
            : t('factoryActions.patchBaseUnavailable')}
        </p>
      ) : null}
      {visibleItems.map((item) => {
        const comparisonBase =
          item.candidate_bundle && sameFactoryCandidate(item.subject, candidate)
            ? item.subject?.exact.base_revision
            : undefined;
        const archiveTitle = comparisonBase
          ? `${materialsId}-${item.artifact.artifact_id}`
          : undefined;
        return (
          <div
            key={item.artifact.artifact_id}
            role={comparisonBase ? 'group' : undefined}
            aria-labelledby={archiveTitle}
          >
            {archiveTitle ? <p id={archiveTitle}>{t('factoryActions.comparisonArchive')}</p> : null}
            <p>{item.metadata?.name ?? t('issueResults.unavailableArtifact')}</p>
            {comparisonBase ? (
              <p>{t('factoryActions.comparisonBase', { revision: comparisonBase })}</p>
            ) : null}
            <p>{t(`issueResults.availability.${item.availability}`)}</p>
            {item.subject ? (
              <p>
                {item.subject.candidate_revision} · {item.subject.changeset_digest}
              </p>
            ) : null}
            {item.record ? <p>{item.record}</p> : null}
            {canReadContent && item.availability === 'available' && item.metadata ? (
              <IssueArtifactContent
                api={api}
                issue={{ project_id: projectId, id: issueId }}
                work={workId}
                artifact={{ ...item.metadata, id: item.artifact.artifact_id }}
                previewWarning={canApprove && item === candidatePatch ? previewWarning : undefined}
              />
            ) : null}
          </div>
        );
      })}
      {emptyCandidatePatch ? (
        <p>{t('factoryActions.emptyIncrementalPatch')}</p>
      ) : candidateReview && !candidatePatch ? (
        previewWarning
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
