import { skipToken, useQuery } from '@tanstack/react-query';
import type { components } from '../../.generated/api/schema';
import { queryKeys } from '../app/query';
import { usePresentation } from '../app/presentation/PresentationProvider';
import {
  exactIssuePrContinuationRefresh,
  issueCodeReviewList,
  issuePrReadUnavailable,
} from '../api/issueCodeReviewList';
import { PrContinuation } from './PrContinuation';
import { QueryFailureNotice } from './QueryStateNotice';

type Run = Pick<
  components['schemas']['FactoryRunSummaryResource'],
  'id' | 'source' | 'diagnostics' | 'issue_association'
>;

/** Reuses the Issue's protected retained read with an exact historical Run filter. */
export function IssuePrContinuationForRun({ run }: { run: Run }) {
  const { t } = usePresentation();
  const association = run.issue_association;
  const rework = run.source === 'delivery-pr-rework';
  const publishedPr = run.diagnostics.completion?.published_pr === true;
  const query = useQuery({
    queryKey: queryKeys.issuePrContinuation(
      association?.project_id ?? '',
      association?.issue_id ?? '',
      run.id,
    ),
    refetchOnWindowFocus: true,
    queryFn:
      association && (rework || publishedPr)
        ? ({ signal }) =>
            issueCodeReviewList.list(
              association.project_id,
              association.issue_id,
              null,
              signal,
              run.id,
            )
        : skipToken,
    refetchInterval: (query) =>
      exactIssuePrContinuationRefresh(
        query,
        rework ? 'retained' : publishedPr && 'publication',
        rework ? run.id : undefined,
      ),
  });
  if (rework && query.isError && !query.data)
    return (
      <QueryFailureNotice
        title={t('prContinuation.title')}
        error={query.error}
        onRetry={query.refetch}
      />
    );
  return query.data?.items.map(
    (review) =>
      review.continuation && (
        <PrContinuation
          key={review.association.id}
          continuation={review.continuation}
          reviewUrl={review.observation?.url}
          focusRunId={run.id}
          focusedReadUnavailable={issuePrReadUnavailable(query.error)}
          publicationReader={{
            projectId: review.association.project_id,
            issueId: review.association.issue_id,
            list: issueCodeReviewList.list,
          }}
        />
      ),
  );
}
