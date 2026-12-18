import { Link } from 'react-router-dom';
import { skipToken, useQuery } from '@tanstack/react-query';
import type { components } from '../../.generated/api/schema';
import { usePresentation } from '../app/presentation/PresentationProvider';
import { queryKeys } from '../app/query';
import {
  exactIssuePrContinuationRefresh,
  issuePrReadUnavailable,
  type issueCodeReviewList,
} from '../api/issueCodeReviewList';

type Continuation = components['schemas']['IssuePrContinuation'];
type PublicationDetails = Pick<
  components['schemas']['IssuePrContinuationRun'],
  'verification' | 'summary' | 'result_pending'
>;
type PublicationReader = {
  projectId: string;
  issueId: string;
  list: typeof issueCodeReviewList.list;
};

function continuationReasonMessage(reason: NonNullable<Continuation['reason']>) {
  switch (reason) {
    case 'profile_selection_timed_out':
      return 'factory.flowProfileSelectionTimedOut';
    case 'execution_trace_invalid':
      return 'factory.flowExecutionTraceInvalid';
    default:
      return `prContinuation.reason.${reason}` as const;
  }
}

/** GitHub navigation uses the retained PR's repository and an exact Git object ID. */
function ShaLink({ sha, reviewUrl }: { sha: string; reviewUrl: string | null | undefined }) {
  const url = reviewUrl && URL.canParse(reviewUrl) ? new URL(reviewUrl) : undefined;
  const repository = url?.pathname.match(/^(\/[^/]+\/[^/]+)\/pull\/[1-9]\d*\/?$/)?.[1];
  if (
    url?.protocol !== 'https:' ||
    url.username ||
    url.password ||
    url.search ||
    url.hash ||
    !repository ||
    !/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(sha)
  )
    return <code>{sha}</code>;
  return (
    <a href={`${url.origin}${repository}/commit/${sha}`} target="_blank" rel="noreferrer noopener">
      <code>{sha}</code>
    </a>
  );
}

export function PrContinuation({
  continuation,
  reviewUrl,
  focusRunId,
  focusedReadUnavailable = false,
  publicationReader,
}: {
  continuation: Continuation;
  reviewUrl: string | null | undefined;
  focusRunId?: string;
  focusedReadUnavailable?: boolean;
  publicationReader: PublicationReader;
}) {
  const { t, locale } = usePresentation();
  const historicalRun = focusRunId && focusRunId !== continuation.origin_run_id;
  const runs = historicalRun
    ? continuation.runs.filter((run) => run.run_id === focusRunId)
    : continuation.runs;
  const latest = historicalRun ? undefined : continuation.latest_publication;
  const legacyRun = latest && !latest.verification ? latest.run_id : undefined;
  const legacy = useQuery({
    queryKey: queryKeys.issuePrContinuation(
      publicationReader.projectId,
      publicationReader.issueId,
      legacyRun ?? '',
    ),
    queryFn: legacyRun
      ? ({ signal }) =>
          publicationReader.list(
            publicationReader.projectId,
            publicationReader.issueId,
            null,
            signal,
            legacyRun,
          )
      : skipToken,
    refetchInterval: (query) =>
      legacyRun ? exactIssuePrContinuationRefresh(query, 'bounded', legacyRun) : false,
  });
  const legacyResult = legacy.data?.items
    .flatMap((review) => review.continuation?.runs ?? [])
    .find((run) => run.run_id === legacyRun && run.verified_commit === latest?.verified_commit);
  const verification = latest?.verification ?? legacyResult?.verification;
  const publicationReadUnavailable = issuePrReadUnavailable(legacy.error);
  const publication = latest && {
    ...latest,
    ...(verification && { verification }),
    ...(legacyResult?.result_pending && { result_pending: true }),
  };
  const runUrl = (id: string) => `/factory/${encodeURIComponent(id)}`;
  return (
    <section aria-label={t('prContinuation.title')}>
      <h4>{t('prContinuation.title')}</h4>
      {!historicalRun && (
        <>
          <p role="status">{t(`prContinuation.state.${continuation.state}`)}</p>
          {continuation.reason && <p>{t(continuationReasonMessage(continuation.reason))}</p>}
          {continuation.reasons.map((reason) => (
            <p key={reason}>{t(`prContinuation.trigger.${reason}`)}</p>
          ))}
        </>
      )}
      <dl>
        {continuation.head && (
          <>
            <dt>{t('issueReviews.head')}</dt>
            <dd>
              <ShaLink sha={continuation.head} reviewUrl={reviewUrl} />
            </dd>
          </>
        )}
        {continuation.observed_at != null && (
          <>
            <dt>{t('issueReviews.observed')}</dt>
            <dd>{new Date(continuation.observed_at).toLocaleString(locale)}</dd>
          </>
        )}
        {continuation.review && (
          <>
            <dt>{t('issueReviews.review')}</dt>
            <dd>{continuation.review}</dd>
          </>
        )}
      </dl>
      {!historicalRun && continuation.checks && (
        <>
          <p>{t('prContinuation.requiredChecks')}</p>
          <ul>
            {continuation.checks.items.map((check) => (
              <li key={check.id}>
                {check.name} · {t(`issueResults.state.${check.state}`)}
              </li>
            ))}
          </ul>
          {continuation.checks.has_more && <p>{t('issueResults.moreExternal')}</p>}
        </>
      )}
      {continuation.origin_run_id && focusRunId !== continuation.origin_run_id && (
        <Link to={runUrl(continuation.origin_run_id)}>{t('prContinuation.originalRun')}</Link>
      )}
      {publication && !runs.some((run) => run.run_id === publication.run_id) && (
        <div>
          <Link to={runUrl(publication.run_id)}>{t('prContinuation.reworkRun')}</Link>
          <dl>
            <dt>{t('prContinuation.verifiedCommit')}</dt>
            <dd>
              <ShaLink sha={publication.verified_commit} reviewUrl={reviewUrl} />
            </dd>
          </dl>
          <PublicationVerification
            details={publication}
            readUnavailable={publicationReadUnavailable}
          />
        </div>
      )}
      {runs.length > 0 && (
        <ul>
          {runs.map((run) => (
            <li key={run.run_id}>
              {run.run_id !== focusRunId && (
                <Link to={runUrl(run.run_id)}>{t('prContinuation.reworkRun')}</Link>
              )}
              <p>{t(`prContinuation.run.${run.state}`)}</p>
              {run.reasons.map((reason) => (
                <p key={reason}>{t(`prContinuation.trigger.${reason}`)}</p>
              ))}
              {run.publication_failure && (
                <p>{t(`factory.publicationFailure.${run.publication_failure}`)}</p>
              )}
              {!run.publication_failure && run.failure && (
                <p>
                  {run.failure_input
                    ? t('factory.flowContextInputInvalid', { input: run.failure_input })
                    : t(continuationReasonMessage(run.failure))}
                </p>
              )}
              <dl>
                <dt>{t('prContinuation.inputHead')}</dt>
                <dd>
                  <ShaLink sha={run.head} reviewUrl={reviewUrl} />
                </dd>
                {run.verified_commit && (
                  <>
                    <dt>{t('prContinuation.verifiedCommit')}</dt>
                    <dd>
                      <ShaLink sha={run.verified_commit} reviewUrl={reviewUrl} />
                    </dd>
                  </>
                )}
              </dl>
              <PublicationVerification
                details={publication?.run_id === run.run_id ? publication : run}
                readUnavailable={
                  publication?.run_id === run.run_id
                    ? publicationReadUnavailable
                    : run.run_id === focusRunId && focusedReadUnavailable
                }
              />
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function PublicationVerification({
  details,
  readUnavailable,
}: {
  details: PublicationDetails;
  readUnavailable: boolean;
}) {
  const { t } = usePresentation();
  return (
    <>
      {details.verification?.protected_checks_passed && (
        <p>{t('prContinuation.protectedChecksPassed')}</p>
      )}
      {!!details.verification?.passed_public_targets.length && (
        <ul>
          {details.verification.passed_public_targets.map((target) => (
            <li key={target}>
              <code>{target}</code>
            </li>
          ))}
        </ul>
      )}
      {details.summary && <p>{t(`prContinuation.summary.${details.summary}`)}</p>}
      {(details.result_pending || (readUnavailable && !details.verification)) && (
        <p>{t('prContinuation.resultPending')}</p>
      )}
    </>
  );
}
