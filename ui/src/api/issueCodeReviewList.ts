import {
  focusManager,
  type QueryClient,
  type QueryKey,
  type QueryState,
} from '@tanstack/react-query';
import type { components } from '../../.generated/api/schema';
import { OPERATOR_ATTENTION_REFRESH_MILLISECONDS } from '../app/query';
import { ManagementApiError, managementApi, requireManagementResponse } from './client';

type IssueCodeReviewPage = components['schemas']['IssueCodeReviewPage'];
type ContinuationDiscovery = 'bounded' | 'publication' | 'retained' | false;
type IssuePrRead = { state: QueryState<IssueCodeReviewPage> };
export type IssuePrDiscovery = { retries: number; lastSeenSequence: number };

// QueryState counters are cumulative. Remember the first failure of each outage per cached query.
const exactReadOutages = new WeakMap<IssuePrRead, { dataUpdates: number; firstError: number }>();
const firstEmptyRead = new WeakMap<IssuePrRead, number>();

export const REVIEW_PAGE_LIMIT = 20;
const CONTINUATION_RETRY_LIMIT = 3;
const CONTINUATION_BACKOFF_MILLISECONDS = 60_000;

/** Retained review membership shared by Issue and Factory Run views. */
export function createIssueCodeReviewList(client = managementApi) {
  return {
    async list(
      project_id: string,
      issue_id: string,
      after: string | null,
      signal?: AbortSignal,
      run_id?: string,
    ) {
      return requireManagementResponse(
        (
          await client.GET('/api/v1/projects/{project_id}/issues/{issue_id}/code-reviews', {
            params: {
              path: { project_id, issue_id },
              query: {
                limit: REVIEW_PAGE_LIMIT,
                ...(after ? { after } : {}),
                ...(run_id ? { run_id } : {}),
              },
            },
            signal: signal ?? null,
          })
        ).data,
      );
    },
  };
}
export const issueCodeReviewList = createIssueCodeReviewList();

export function issuePrReadUnavailable(error: unknown): boolean {
  return error instanceof ManagementApiError && error.status === 503;
}

/** A temporary failure of an exact Run read takes priority over cached publication facts. */
export function exactIssuePrContinuationRefresh(
  query: IssuePrRead,
  discover: ContinuationDiscovery,
  focusedRework?: string,
) {
  const { state } = query;
  if (issuePrReadUnavailable(state.error)) {
    let outage = exactReadOutages.get(query);
    if (outage?.dataUpdates !== state.dataUpdateCount) {
      outage = { dataUpdates: state.dataUpdateCount, firstError: state.errorUpdateCount };
      exactReadOutages.set(query, outage);
    }
    const failures = state.errorUpdateCount - outage.firstError + 1;
    return issuePrContinuationRefresh(undefined, failures, 'retained', focusedRework);
  }
  // An uncached refetch clears the error while the request is still in flight.
  if (state.fetchStatus === 'idle') exactReadOutages.delete(query);

  let reads = state.dataUpdateCount + state.errorUpdateCount;
  if (state.status === 'success' && state.data) {
    if (state.data.items.length === 0) {
      const firstRead = firstEmptyRead.get(query) ?? state.dataUpdateCount;
      firstEmptyRead.set(query, firstRead);
      reads = state.dataUpdateCount - firstRead + 1;
    } else {
      firstEmptyRead.delete(query);
    }
  }
  return issuePrContinuationRefresh(state.data, reads, discover, focusedRework);
}

export function issuePrListRefresh(query: IssuePrRead) {
  return hasContinuationProgress(query.state.data)
    ? OPERATOR_ATTENTION_REFRESH_MILLISECONDS
    : false;
}

/** Reuse the Results query and charge only requests started by its discovery timer. */
export function watchIssuePrDiscovery(
  client: QueryClient,
  queryKey: QueryKey,
  discovery: IssuePrDiscovery,
) {
  const cache = client.getQueryCache();
  const query = cache.find<IssueCodeReviewPage>({ queryKey, exact: true });
  if (!query) return;

  let timer: ReturnType<typeof setTimeout> | undefined;
  let timerRead: 'starting' | 'pending' | undefined;
  let attached = true;

  function stopTimer() {
    clearTimeout(timer);
    timer = undefined;
  }

  const schedule = () => {
    const { state } = query;
    if (state.status === 'pending' || state.fetchStatus !== 'idle') return;

    // Attachment sequences increase on the Issue. Rereading old rows cannot reopen a spent series.
    const previousSequence = discovery.lastSeenSequence;
    // The final timer response still belongs to the series that started it.
    const canRestart = discovery.retries >= CONTINUATION_RETRY_LIMIT && timerRead !== 'pending';
    timerRead = undefined;
    for (const { association, continuation } of state.data?.items ?? []) {
      if (association.sequence <= previousSequence) continue;
      discovery.lastSeenSequence = Math.max(discovery.lastSeenSequence, association.sequence);
      if (!continuation && canRestart) discovery.retries = 0;
    }

    const missing = needsMonitorDiscovery(state.data);
    if (!missing) discovery.retries = 0;
    if (
      !attached ||
      !missing ||
      hasContinuationProgress(state.data) ||
      discovery.retries >= CONTINUATION_RETRY_LIMIT
    ) {
      stopTimer();
      return;
    }
    if (timer !== undefined) return;

    timer = setTimeout(() => {
      timer = undefined;
      if (focusManager.isFocused() && query.isActive() && query.state.fetchStatus === 'idle') {
        timerRead = 'starting';
        void client.refetchQueries(
          { queryKey, exact: true, type: 'active' },
          { cancelRefetch: false },
        );
      }
      schedule();
    }, OPERATOR_ATTENTION_REFRESH_MILLISECONDS);
  };

  // The Checks panel and focus refreshes can update this same cached page.
  const unsubscribe = cache.subscribe((event) => {
    if (event.query !== query) return;
    if (event.type === 'removed') {
      stopTimer();
      unsubscribe();
      return;
    }
    if (event.type !== 'updated') return;
    if (event.action.type === 'fetch') {
      if (!attached) {
        // A separate read replaced the timer request.
        unsubscribe();
        return;
      }
      timerRead = timerRead === 'starting' ? 'pending' : undefined;
      if (timerRead === 'pending') discovery.retries += 1;
    }
    schedule();
    if (!attached && query.state.fetchStatus === 'idle') unsubscribe();
  });
  schedule();
  return () => {
    attached = false;
    stopTimer();
    // Checks can keep the timer request alive after Results changes page.
    if (timerRead !== 'pending' || query.state.fetchStatus === 'idle') unsubscribe();
  };
}

function issuePrContinuationRefresh(
  page: IssueCodeReviewPage | undefined,
  reads: number,
  discover: ContinuationDiscovery,
  focusedRework?: string,
) {
  if (hasContinuationProgress(page, focusedRework)) return OPERATOR_ATTENTION_REFRESH_MILLISECONDS;
  if (!needsMonitorDiscovery(page)) return false;
  const retries = reads - 1;
  if (discover && retries >= 0 && retries < CONTINUATION_RETRY_LIMIT)
    return OPERATOR_ATTENTION_REFRESH_MILLISECONDS;
  // An ordinary publication does not establish that monitoring was configured.
  return discover === 'retained' ||
    (discover === 'publication' && retries === CONTINUATION_RETRY_LIMIT)
    ? CONTINUATION_BACKOFF_MILLISECONDS
    : false;
}

function needsMonitorDiscovery(page: IssueCodeReviewPage | undefined) {
  // An empty page can still gain an attachment.
  return !page?.items.length || page.items.some(({ continuation }) => !continuation);
}

function hasContinuationProgress(page: IssueCodeReviewPage | undefined, focusedRework?: string) {
  return page?.items.some(({ continuation }) => {
    if (!continuation) return false;
    if (focusedRework) {
      return continuation.runs.some((run) => run.run_id === focusedRework && runNeedsRefresh(run));
    }
    return (
      !['closed', 'merged', 'finished'].includes(continuation.state) ||
      continuation.latest_publication?.summary === 'pending' ||
      continuation.runs.some(runNeedsRefresh)
    );
  });
}

function runNeedsRefresh(run: components['schemas']['IssuePrContinuationRun']) {
  // Stopped Runs can still be retried or cancelled, even after the PR closes.
  return (
    (run.state !== 'completed' && run.state !== 'cancelled') ||
    run.result_pending ||
    run.summary === 'pending'
  );
}
