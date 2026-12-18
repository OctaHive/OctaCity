import { fakeIssueReviewConnections } from '../../../tests/fixtures/issueTestSupport';
// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, within, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it, vi } from 'vitest';
import { setup, issue, fakeIssueCodeReviewsApi } from '../../../tests/fixtures/issueTestSupport';
import {
  reviewConnectionFixture,
  reviewFixture,
  reviewPage,
  reviewResourcesFixture,
} from '../../../tests/fixtures/issueCodeReviews';
import { fakeResultPanels } from '../../../tests/fixtures/issueResultPanels';
import { focusManager, QueryClientProvider } from '@tanstack/react-query';
import { MemoryRouter } from 'react-router-dom';
import { createConsoleQueryClient, queryKeys } from '../../app/query';
import { ManagementApiError } from '../../api/client';
import { IssueCodeReviews } from './IssueCodeReviews';

afterEach(cleanup);

it.each([
  { previousReads: 'none', stillMissing: false },
  { previousReads: 'none', stillMissing: true },
  { previousReads: 'monitor polling', stillMissing: true },
  { previousReads: 'compact summary', stillMissing: true },
  { previousReads: 'Results focus', stillMissing: true },
])(
  'shares one discovery budget across PRs after $previousReads ($stillMissing still missing)',
  async ({ previousReads, stillMissing }) => {
    vi.useFakeTimers();
    const closed = reviewFixture();
    closed.observation!.state = 'closed';
    closed.continuation = { state: 'closed', reasons: [], runs: [] };
    const recent = reviewFixture();
    recent.association.id = 'cd'.repeat(32);
    recent.association.sequence = 2;
    recent.association.selection.item.item = 'native-mr-43';
    recent.association.provenance = { kind: 'delivery', receipt: 'ef'.repeat(32) };
    recent.observation!.number = 'PR-43';
    const manualAttachment = reviewFixture();
    manualAttachment.association.id = 'bc'.repeat(32);
    manualAttachment.association.sequence = 3;
    manualAttachment.association.selection.item.item = 'native-mr-44';
    manualAttachment.observation!.number = 'PR-44';
    const newReviews = [recent, manualAttachment];
    const rows = previousReads === 'monitor polling' ? [closed] : [closed, ...newReviews];
    if (previousReads === 'monitor polling') {
      closed.observation!.state = 'open';
      closed.continuation.state = 'waiting_review';
    }
    const list = vi.fn(async () => reviewPage(structuredClone(rows)));
    const client = createConsoleQueryClient();
    const api = { ...fakeIssueCodeReviewsApi(), list };
    const view = (compact: boolean) => (
      <QueryClientProvider client={client}>
        <MemoryRouter>
          <IssueCodeReviews issue={issue} api={api} compact={compact} />
        </MemoryRouter>
      </QueryClientProvider>
    );
    try {
      const { rerender } = render(view(previousReads === 'compact summary'));
      await act(() => vi.advanceTimersByTimeAsync(10));
      expect(list).toHaveBeenCalledTimes(1);
      if (previousReads === 'monitor polling') {
        await act(() => vi.advanceTimersByTimeAsync(45_000));
        expect(list).toHaveBeenCalledTimes(4);
        closed.observation!.state = 'closed';
        closed.continuation.state = 'closed';
        rows.push(...newReviews);
        await act(() => vi.advanceTimersByTimeAsync(15_000));
        expect(list).toHaveBeenCalledTimes(5);
      }
      if (previousReads === 'compact summary' || previousReads === 'Results focus') {
        for (let change = 0; change < 3; change += 1) {
          focusManager.setFocused(false);
          await act(async () => {
            focusManager.setFocused(true);
            await vi.advanceTimersByTimeAsync(10);
          });
        }
        expect(list).toHaveBeenCalledTimes(4);
        if (previousReads === 'compact summary') {
          rerender(view(false));
          await act(() => vi.advanceTimersByTimeAsync(10));
        }
      }
      expect(screen.getByText('PR closed')).toBeTruthy();
      let normalReads = list.mock.calls.length;

      if (previousReads === 'monitor polling') {
        recent.continuation = { state: 'waiting_review', reasons: [], runs: [] };
        await act(() => vi.advanceTimersByTimeAsync(15_000));
        expect(list).toHaveBeenCalledTimes(normalReads + 1);
        expect(screen.getByText('Waiting for human review')).toBeTruthy();
        normalReads += 1;
      }
      recent.observation!.state = 'merged';
      recent.continuation = { state: 'merged', reasons: [], runs: [] };
      if (!stillMissing) {
        manualAttachment.observation!.state = 'closed';
        manualAttachment.continuation = { state: 'closed', reasons: [], runs: [] };
      }
      await act(() => vi.advanceTimersByTimeAsync(15_000));
      expect(list).toHaveBeenCalledTimes(normalReads + 1);
      expect(screen.getByText('PR merged')).toBeTruthy();

      await act(() => vi.advanceTimersByTimeAsync(30_000));
      expect(list).toHaveBeenCalledTimes(normalReads + (stillMissing ? 3 : 1));
      await act(() => vi.advanceTimersByTimeAsync(120_000));
      expect(list).toHaveBeenCalledTimes(normalReads + (stillMissing ? 3 : 1));
    } finally {
      focusManager.setFocused(undefined);
      vi.useRealTimers();
    }
  },
);

function publishedReview(sequence: number) {
  const review = reviewFixture();
  review.association.sequence = sequence;
  review.association.id = String(sequence).padStart(64, '0');
  review.association.selection.item.item = `native-mr-${sequence}`;
  review.association.provenance = {
    kind: 'delivery',
    receipt: String(sequence + 5).padStart(64, '0'),
  };
  review.observation!.number = `PR-${sequence}`;
  return review;
}

it('keeps new PRs from the third discovery response in the same series', async () => {
  vi.useFakeTimers();
  const rows = [reviewFixture()];
  const list = vi.fn(async () => reviewPage(structuredClone(rows)));
  try {
    render(
      <QueryClientProvider client={createConsoleQueryClient()}>
        <MemoryRouter>
          <IssueCodeReviews issue={issue} api={{ ...fakeIssueCodeReviewsApi(), list }} />
        </MemoryRouter>
      </QueryClientProvider>,
    );
    await act(() => vi.advanceTimersByTimeAsync(31_000));
    expect(list).toHaveBeenCalledTimes(3);

    rows.push(publishedReview(2));
    await act(() => vi.advanceTimersByTimeAsync(15_000));
    expect(screen.getByRole('heading', { name: /PR-2/ })).toBeTruthy();
    expect(list).toHaveBeenCalledTimes(4);
    await act(() => vi.advanceTimersByTimeAsync(90_000));
    expect(list).toHaveBeenCalledTimes(4);

    focusManager.setFocused(false);
    await act(async () => {
      focusManager.setFocused(true);
      await vi.advanceTimersByTimeAsync(60_000);
    });
    expect(list).toHaveBeenCalledTimes(5);
  } finally {
    cleanup();
    focusManager.setFocused(undefined);
    vi.useRealTimers();
  }
});

it('restarts one discovery series when new PRs appear after the previous budget is spent', async () => {
  vi.useFakeTimers();
  const rows = [reviewFixture()];
  const list = vi.fn(async () => reviewPage(structuredClone(rows)));
  try {
    render(
      <QueryClientProvider client={createConsoleQueryClient()}>
        <MemoryRouter>
          <IssueCodeReviews issue={issue} api={{ ...fakeIssueCodeReviewsApi(), list }} />
        </MemoryRouter>
      </QueryClientProvider>,
    );
    await act(() => vi.advanceTimersByTimeAsync(46_000));
    expect(list).toHaveBeenCalledTimes(4);

    const recent = publishedReview(2);
    rows.push(recent, publishedReview(3));
    focusManager.setFocused(false);
    await act(async () => {
      focusManager.setFocused(true);
      await vi.advanceTimersByTimeAsync(10);
    });
    expect(list).toHaveBeenCalledTimes(5);
    expect(screen.getByRole('heading', { name: /PR-2/ })).toBeTruthy();
    expect(screen.getByRole('heading', { name: /PR-3/ })).toBeTruthy();

    recent.observation!.state = 'merged';
    recent.continuation = { state: 'merged', reasons: [], runs: [] };
    await act(() => vi.advanceTimersByTimeAsync(15_000));
    expect(screen.getByText('PR merged')).toBeTruthy();
    rows.push(publishedReview(4));
    await act(() => vi.advanceTimersByTimeAsync(90_000));
    expect(screen.getByRole('heading', { name: /PR-4/ })).toBeTruthy();
    expect(list).toHaveBeenCalledTimes(8);
  } finally {
    cleanup();
    focusManager.setFocused(undefined);
    vi.useRealTimers();
  }
});

it.each([1, 3])(
  'keeps %i spent discovery retries when returning to the first page',
  async (spent) => {
    vi.useFakeTimers();
    const firstPage = Array.from({ length: 20 }, (_, index) => publishedReview(index + 1));
    const list = vi.fn(async (_project: string, _issue: string, after: string | null) =>
      after
        ? reviewPage([publishedReview(21)])
        : { ...reviewPage(firstPage), next_cursor: 'page-2' },
    );
    try {
      render(
        <QueryClientProvider client={createConsoleQueryClient()}>
          <MemoryRouter>
            <IssueCodeReviews issue={issue} api={{ ...fakeIssueCodeReviewsApi(), list }} />
          </MemoryRouter>
        </QueryClientProvider>,
      );
      await act(() => vi.advanceTimersByTimeAsync(spent * 15_000 + 10));
      expect(list).toHaveBeenCalledTimes(1 + spent);

      fireEvent.click(screen.getByRole('button', { name: 'Next page' }));
      await act(() => vi.advanceTimersByTimeAsync(60_000));
      expect(screen.getByRole('heading', { name: /PR-21/ })).toBeTruthy();
      expect(list).toHaveBeenCalledTimes(2 + spent);
      fireEvent.click(screen.getByRole('button', { name: 'First page' }));
      await act(() => vi.advanceTimersByTimeAsync(10));
      expect(screen.getByRole('heading', { name: /^PR-1 ·/ })).toBeTruthy();
      expect(list).toHaveBeenCalledTimes(3 + spent);

      await act(() => vi.advanceTimersByTimeAsync(60_000));
      expect(list).toHaveBeenCalledTimes(6);
    } finally {
      cleanup();
      vi.useRealTimers();
    }
  },
);

it('keeps the third discovery response in its series when Checks receives it on another page', async () => {
  vi.useFakeTimers();
  const rows = [reviewFixture()];
  let firstPageReads = 0;
  let thirdRetrySignal: AbortSignal | undefined;
  let finishThirdRetry!: (page: ReturnType<typeof reviewPage>) => void;
  const thirdRetry = new Promise<ReturnType<typeof reviewPage>>((resolve) => {
    finishThirdRetry = resolve;
  });
  const list = vi.fn(
    async (_project: string, _issue: string, after: string | null, signal?: AbortSignal) => {
      if (after) {
        throw new ManagementApiError({
          code: 'invalid_request',
          status: 400,
          message: 'Review cursor expired',
          requestId: null,
          retryAfterMilliseconds: null,
        });
      }
      firstPageReads += 1;
      if (firstPageReads === 5) {
        thirdRetrySignal = signal;
        return thirdRetry;
      }
      return reviewPage(structuredClone(rows));
    },
  );
  const results = () => within(screen.getByRole('region', { name: 'Pull and merge requests' }));
  const advance = (milliseconds: number) => act(() => vi.advanceTimersByTimeAsync(milliseconds));
  const panels = fakeResultPanels(vi);
  panels.externalChecks.mockImplementation(async (_project, _issue, association) => ({
    association: rows.find((row) => row.association.id === association)!.association,
    availability: 'available',
    coverage: 'partial',
    source: 'external_ci',
    items: [],
    next_cursor: null,
  }));
  try {
    const { router } = setup(
      `/projects/delivery/issues/${issue.id}?section=results&result_pane=checks&review_after=stale`,
      undefined,
      { issueCodeReviewsApi: { ...fakeIssueCodeReviewsApi(), list }, issueResultPanelsApi: panels },
    );
    await act(() => vi.dynamicImportSettled());
    await advance(100);
    expect(firstPageReads).toBe(1);
    fireEvent.click(results().getByRole('button', { name: 'First page' }));
    await advance(46_000);
    expect(firstPageReads).toBe(5);
    expect(thirdRetrySignal?.aborted).toBe(false);

    await act(async () => {
      await router.navigate(-1);
    });
    await advance(10);
    expect(results().getByRole('button', { name: 'First page' })).toBeTruthy();
    expect(thirdRetrySignal?.aborted).toBe(false);

    rows.push(publishedReview(2));
    await act(async () => {
      finishThirdRetry(reviewPage(structuredClone(rows)));
    });
    await advance(10);
    expect(screen.getByRole('region', { name: 'External CI · PR-2' })).toBeTruthy();

    fireEvent.click(results().getByRole('button', { name: 'First page' }));
    await advance(10);
    expect(results().getByRole('heading', { name: /^PR-2 ·/ })).toBeTruthy();
    expect(firstPageReads).toBe(6);
    await advance(60_000);
    expect(firstPageReads).toBe(6);
  } finally {
    cleanup();
    vi.useRealTimers();
  }
});

it.each([
  ['profile_selection_timed_out', /The configured profile-selection deadline expired/],
  ['execution_trace_invalid', /The execution journal failed verification/],
] as const)('shows the saved %s on the Issue and its stopped Run', async (reason, message) => {
  const row = reviewFixture();
  row.continuation = {
    state: 'blocked',
    reason,
    reasons: [],
    runs: [{ run_id: 'rework-run', state: 'stopped', head: 'base', reasons: [], failure: reason }],
  };
  const list = vi.fn(async () => reviewPage([row]));
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <MemoryRouter>
        <IssueCodeReviews issue={issue} api={{ ...fakeIssueCodeReviewsApi(), list }} />
      </MemoryRouter>
    </QueryClientProvider>,
  );
  const panel = await screen.findByRole('region', { name: 'Delivery continuation' });
  expect(within(panel).getAllByText(message)).toHaveLength(2);
});

it.each(['empty', 'pending', 'unverified'] as const)(
  'backs off legacy proof reads and resets after recovery (%s cache)',
  async (cached) => {
    vi.useFakeTimers();
    const row = reviewFixture();
    const run = 'previous-publication';
    const commit = 'a'.repeat(40);
    row.continuation = {
      state: 'closed',
      reasons: [],
      runs: [],
      latest_publication: { run_id: run, verified_commit: commit, summary: 'confirmed' },
    };
    const client = createConsoleQueryClient();
    if (cached !== 'empty') {
      client.setQueryData(
        queryKeys.issuePrContinuation(row.association.project_id, row.association.issue_id, run),
        reviewPage([
          {
            ...row,
            continuation: {
              state: 'closed',
              reasons: [],
              runs: [
                {
                  run_id: run,
                  state: 'completed',
                  head: 'base',
                  reasons: [],
                  verified_commit: commit,
                  summary: 'confirmed',
                  ...(cached === 'pending' && { result_pending: true }),
                },
              ],
            },
          },
        ]),
      );
    }
    let response: 'unavailable' | 'pending' | 'verified' = 'unavailable';
    const list = vi.fn(
      async (
        _project: string,
        _issue: string,
        _after: string | null,
        _signal?: AbortSignal,
        id?: string,
      ) => {
        if (!id) return reviewPage([row]);
        if (response === 'unavailable')
          throw new ManagementApiError({
            status: 503,
            code: 'unavailable',
            message: 'A required server dependency is unavailable',
            requestId: null,
            retryAfterMilliseconds: null,
          });
        return reviewPage([
          {
            ...row,
            continuation: {
              state: 'closed',
              reasons: [],
              runs: [
                {
                  run_id: run,
                  state: 'completed',
                  head: 'base',
                  reasons: [],
                  verified_commit: commit,
                  ...(response === 'pending'
                    ? { result_pending: true }
                    : {
                        verification: { protected_checks_passed: true, passed_public_targets: [] },
                      }),
                },
              ],
            },
          },
        ]);
      },
    );
    try {
      render(
        <QueryClientProvider client={client}>
          <MemoryRouter>
            <IssueCodeReviews issue={issue} api={{ ...fakeIssueCodeReviewsApi(), list }} />
          </MemoryRouter>
        </QueryClientProvider>,
      );
      const proofReads = () => list.mock.calls.filter((args) => args[4] === run).length;
      await act(() => vi.advanceTimersByTimeAsync(46_000));
      const panel = within(screen.getByRole('region', { name: 'Delivery continuation' }));
      expect(panel.getByText(commit)).toBeTruthy();
      expect(
        panel.getByText('The publication result is temporarily unavailable. This view will retry.'),
      ).toBeTruthy();
      expect(proofReads()).toBe(4);
      await act(() => vi.advanceTimersByTimeAsync(58_000));
      expect(proofReads()).toBe(4);
      await act(() => vi.advanceTimersByTimeAsync(2_000));
      expect(proofReads()).toBe(5);
      response = 'pending';
      await act(() => vi.advanceTimersByTimeAsync(60_000));
      expect(proofReads()).toBe(6);
      expect(panel.getByText(commit)).toBeTruthy();
      response = 'unavailable';
      await act(() => vi.advanceTimersByTimeAsync(15_000));
      expect(proofReads()).toBe(7);
      await act(() => vi.advanceTimersByTimeAsync(15_000));
      expect(proofReads()).toBe(8);
      response = 'verified';
      await act(() => vi.advanceTimersByTimeAsync(15_000));
      expect(proofReads()).toBe(9);
      expect(panel.getByText('Protected checks passed')).toBeTruthy();
      expect(panel.queryByText(/The publication result is temporarily unavailable/)).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  },
);

it.each(['running', 'stopped'] as const)(
  'keeps refreshing a closed PR until its %s rework is cancelled',
  async (stateBeforeCancellation) => {
    vi.useFakeTimers();
    const row: ReturnType<typeof reviewFixture> = {
      ...reviewFixture(),
      continuation: {
        state: 'closed',
        reasons: [],
        runs: [{ run_id: 'rework-run', state: 'running', head: 'base', reasons: [] }],
      },
    };
    const list = vi.fn(async () => reviewPage([structuredClone(row)]));
    try {
      render(
        <QueryClientProvider client={createConsoleQueryClient()}>
          <MemoryRouter>
            <IssueCodeReviews issue={issue} api={{ ...fakeIssueCodeReviewsApi(), list }} />
          </MemoryRouter>
        </QueryClientProvider>,
      );
      await act(() => vi.advanceTimersByTimeAsync(10));
      const panel = screen.getByRole('region', { name: 'Delivery continuation' });
      expect(within(panel).getByText('PR closed')).toBeTruthy();
      if (stateBeforeCancellation === 'stopped') {
        row.continuation!.runs[0] = { ...row.continuation!.runs[0]!, state: 'stopped' };
        await act(() => vi.advanceTimersByTimeAsync(15_010));
        expect(within(panel).getByText('Stopped')).toBeTruthy();
      }
      row.continuation!.runs[0] = { ...row.continuation!.runs[0]!, state: 'cancelled' };
      await act(() => vi.advanceTimersByTimeAsync(15_010));
      expect(within(panel).getByText('Cancelled')).toBeTruthy();
      const count = list.mock.calls.length;
      await act(() => vi.advanceTimersByTimeAsync(60_000));
      expect(list).toHaveBeenCalledTimes(count);
    } finally {
      vi.useRealTimers();
    }
  },
);

it.each([false, true])(
  'restarts bounded discovery when a legacy Run disappears after pending proof (%s)',
  async (initiallyPending) => {
    vi.useFakeTimers();
    let pending = initiallyPending;
    const row = reviewFixture();
    const run = 'previous-publication';
    const commit = 'a'.repeat(40);
    row.continuation = {
      state: 'closed',
      reasons: [],
      runs: [],
      latest_publication: { run_id: run, verified_commit: commit, summary: 'confirmed' },
    };
    const list = vi.fn(
      async (
        _project: string,
        _issue: string,
        _after: string | null,
        _signal?: AbortSignal,
        id?: string,
      ) => {
        if (!id) return reviewPage([row]);
        return reviewPage(
          pending
            ? [
                {
                  ...row,
                  continuation: {
                    state: 'closed',
                    reasons: [],
                    runs: [
                      {
                        run_id: run,
                        state: 'completed',
                        head: 'base',
                        reasons: [],
                        verified_commit: commit,
                        result_pending: true,
                      },
                    ],
                  },
                },
              ]
            : [],
        );
      },
    );
    try {
      render(
        <QueryClientProvider client={createConsoleQueryClient()}>
          <MemoryRouter>
            <IssueCodeReviews issue={issue} api={{ ...fakeIssueCodeReviewsApi(), list }} />
          </MemoryRouter>
        </QueryClientProvider>,
      );
      const proofReads = () => list.mock.calls.filter((args) => args[4] === run).length;
      await act(() => vi.advanceTimersByTimeAsync(46_000));
      expect(proofReads()).toBe(4);
      await act(() => vi.advanceTimersByTimeAsync(120_000));
      expect(proofReads()).toBe(initiallyPending ? 12 : 4);
      if (!initiallyPending) return;

      pending = false;
      await act(() => vi.advanceTimersByTimeAsync(30_000));
      expect(proofReads()).toBe(14);
      pending = true;
      await act(() => vi.advanceTimersByTimeAsync(15_000));
      expect(proofReads()).toBe(15);
      expect(
        screen.getByText(
          'The publication result is temporarily unavailable. This view will retry.',
        ),
      ).toBeTruthy();

      pending = false;
      await act(() => vi.advanceTimersByTimeAsync(60_000));
      expect(proofReads()).toBe(19);
      await act(() => vi.advanceTimersByTimeAsync(60_000));
      expect(proofReads()).toBe(19);
    } finally {
      vi.useRealTimers();
    }
  },
);

it('shows queued PR rework and keeps the previous verified commit separate from the observed head', async () => {
  const review = reviewFixture();
  const head = 'a'.repeat(40);
  const verified = 'b'.repeat(40);
  const row: ReturnType<typeof reviewFixture> = {
    ...review,
    observation: { ...review.observation!, head, url: 'https://github.example/team/code/pull/42' },
    continuation: {
      state: 'queued',
      observed_at: 1700000000000,
      head,
      reasons: ['required_check'],
      origin_run_id: 'original-delivery',
      runs: [
        {
          run_id: 'rework-run',
          state: 'completed',
          head: 'c'.repeat(40),
          reasons: ['human_review'],
          verified_commit: verified,
        },
      ],
    },
  };
  const reviews = {
    ...fakeIssueCodeReviewsApi(),
    list: vi.fn().mockResolvedValue(reviewPage([row])),
  };
  setup(`/projects/delivery/issues/${issue.id}?section=results`, undefined, {
    issueCodeReviewsApi: reviews,
  });
  const panel = await screen.findByRole('region', { name: 'Delivery continuation' });
  expect(within(panel).getByText('Rework queued')).toBeTruthy();
  expect(within(panel).getByText('Required check failed')).toBeTruthy();
  expect(within(panel).getByRole('link', { name: head }).getAttribute('href')).toBe(
    `https://github.example/team/code/commit/${head}`,
  );
  expect(within(panel).getByRole('link', { name: verified }).getAttribute('href')).toBe(
    `https://github.example/team/code/commit/${verified}`,
  );
  expect(
    within(panel).getByRole('link', { name: 'Original Delivery Run' }).getAttribute('href'),
  ).toBe('/factory/original-delivery');
  expect(within(panel).getByRole('link', { name: 'Rework Run' }).getAttribute('href')).toBe(
    '/factory/rework-run',
  );
});

it.each([false, true])(
  'shows the latest publication outside recent Runs (legacy receipt: %s)',
  async (legacy) => {
    const review = reviewFixture();
    const commit = 'd'.repeat(40);
    const verification = { protected_checks_passed: true, passed_public_targets: ['ui:unit'] };
    review.observation!.url = 'https://github.example/team/code/pull/42';
    review.continuation = {
      state: 'merged',
      reasons: [],
      runs: [{ run_id: 'recent-run', state: 'cancelled', head: 'base', reasons: [] }],
      latest_publication: {
        run_id: 'published-run',
        verified_commit: commit,
        summary: 'confirmed',
        ...(legacy ? {} : { verification }),
      },
    };
    const list = vi.fn(
      async (
        _project: string,
        _issue: string,
        _after: string | null,
        _signal?: AbortSignal,
        run?: string,
      ) =>
        reviewPage(
          run === 'published-run'
            ? [
                {
                  ...review,
                  continuation: {
                    state: 'merged',
                    reasons: [],
                    runs: [
                      {
                        run_id: run,
                        state: 'completed',
                        head: 'base',
                        reasons: [],
                        verified_commit: commit,
                        verification,
                      },
                    ],
                  },
                },
              ]
            : [review],
        ),
    );
    setup(`/projects/delivery/issues/${issue.id}?section=results`, undefined, {
      issueCodeReviewsApi: { ...fakeIssueCodeReviewsApi(), list },
    });
    const panel = await screen.findByRole('region', { name: 'Delivery continuation' });
    expect(within(panel).getByRole('link', { name: commit }).getAttribute('href')).toBe(
      `https://github.example/team/code/commit/${commit}`,
    );
    expect(await within(panel).findByText('ui:unit')).toBeTruthy();
    expect(list.mock.calls.filter((args) => args[4] === 'published-run')).toHaveLength(
      legacy ? 1 : 0,
    );
  },
);

it('opens retained PR/MR facts from the compact summary in Results without selecting or starting a Run', async () => {
  const reviews = {
    ...fakeIssueCodeReviewsApi(),
    list: vi.fn().mockResolvedValue(reviewPage()),
    attach: vi.fn(),
    refresh: vi.fn(),
    observations: vi.fn(),
  };
  const { router } = setup(
    `/projects/delivery/issues/${issue.id}?execution=old-request`,
    undefined,
    { issueCodeReviewsApi: reviews },
  );
  const summary = await screen.findByRole('region', { name: 'PR/MR summary' });
  const link = await within(summary).findByRole('link', {
    name: 'MR-42 · Preserve manual tasks <script>',
  });
  await userEvent.click(link);
  const results = await screen.findByRole('region', { name: 'Pull and merge requests' });
  expect(
    await within(results).findByRole('heading', { name: 'MR-42 · Preserve manual tasks <script>' }),
  ).toBeTruthy();
  for (const fact of [
    'independent-forge · native-code',
    'Visible author',
    'Open',
    'head-two',
    'base-one',
    '3',
    '12',
    '4',
    'Review pending',
    '2 external checks passed',
  ]) {
    expect(within(results).getByText(fact, { exact: true })).toBeTruthy();
  }
  expect(within(results).getByRole('link', { name: 'Open review' }).getAttribute('href')).toBe(
    'https://forge.example/team/code/reviews/42',
  );
  expect(
    within(results).getByText('Retained observation; freshness is not confirmed.'),
  ).toBeTruthy();
  expect(new URLSearchParams(router.state.location.search).get('execution')).toBe('old-request');
  expect(results.querySelector('script')).toBeNull();
  expect(reviews.attach).not.toHaveBeenCalled();
  expect(reviews.refresh).not.toHaveBeenCalled();
});

it('labels revoked read authority and unsupported fields while leaving local editing and another ticket source usable', async () => {
  const review = reviewFixture();
  review.availability = 'blocked';
  Object.assign(review.observation!, {
    author: null,
    state: null,
    draft: null,
    changed_files: null,
    additions: null,
    deletions: null,
    review: null,
    checks: null,
  });
  const reviews = {
    ...fakeIssueCodeReviewsApi(),
    list: vi.fn().mockResolvedValue(reviewPage([review])),
  };
  const sources = fakeIssueSourcesApi();
  sources.review.mockResolvedValue(issueSourceReview(true));
  const { api } = setup(`/projects/delivery/issues/${issue.id}?section=results`, undefined, {
    issueCodeReviewsApi: reviews,
    issueSourcesApi: sources,
  });
  const results = await screen.findByRole('region', { name: 'Pull and merge requests' });
  expect(
    await within(results).findByText('Read capability blocked; retained facts may be stale.'),
  ).toBeTruthy();
  expect(within(results).getAllByText('Not reported').length).toBe(8);
  expect(within(results).getByRole('button', { name: 'Refresh PR/MR' })).toHaveProperty(
    'disabled',
    true,
  );
  expect(
    (
      await within(
        screen.getByRole('region', { name: 'Source and synchronization' }),
      ).findAllByText(/opaque-7/u)
    ).length,
  ).toBeGreaterThan(0);
  await userEvent.click(screen.getByRole('link', { name: 'Overview' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Edit requirements' }));
  expect(await screen.findByRole('textbox', { name: 'Title' })).toBeTruthy();
  expect(api.edit).not.toHaveBeenCalled();
});
import { fakeIssueSourcesApi } from '../../../tests/fixtures/issueTestSupport';
import { issueSourceReview } from '../../../tests/fixtures/issueSources';

it('attaches only a selected authorized code repository after a frozen current-version review, with exact retry', async () => {
  const review = reviewFixture();
  const reviews = {
    ...fakeIssueCodeReviewsApi(),
    list: vi.fn().mockResolvedValue(reviewPage([])),
    attach: vi
      .fn()
      .mockRejectedValueOnce(
        new ManagementApiError({
          code: 'transport_failure',
          status: null,
          message: 'Acknowledgement lost',
          requestId: null,
          retryAfterMilliseconds: null,
        }),
      )
      .mockResolvedValue({ disposition: 'replayed', association: review.association }),
  };
  const connections = {
    ...fakeIssueReviewConnections(),
    listConnections: vi
      .fn()
      .mockResolvedValue({ items: [reviewConnectionFixture()], next_cursor: null }),
    listProjectResources: vi.fn().mockResolvedValue(reviewResourcesFixture()),
  };
  setup(`/projects/delivery/issues/${issue.id}?section=results`, undefined, {
    issueCodeReviewsApi: reviews,
    issueReviewConnections: connections,
  });
  const results = await screen.findByRole('region', { name: 'Pull and merge requests' });
  await userEvent.click(within(results).getByRole('button', { name: 'Attach PR/MR' }));
  await userEvent.click(await within(results).findByRole('combobox', { name: 'Code connection' }));
  await userEvent.click(screen.getByRole('option', { name: 'Code forge · fake-mr' }));
  await userEvent.click(await within(results).findByRole('combobox', { name: 'Code repository' }));
  await userEvent.click(
    await screen.findByRole('option', { name: 'team/code · review-profile / v1' }),
  );
  await userEvent.type(
    within(results).getByRole('textbox', { name: 'Native PR/MR ID' }),
    'native-mr-42',
  );
  await userEvent.click(within(results).getByRole('button', { name: 'Review attachment' }));
  const dialog = screen.getByRole('dialog');
  expect(dialog.textContent).toContain('native-mr-42');
  expect(reviews.attach).not.toHaveBeenCalled();
  await userEvent.click(within(dialog).getByRole('button', { name: 'Attach PR/MR' }));
  await userEvent.click(await within(dialog).findByRole('button', { name: 'Retry same command' }));
  expect(await within(dialog).findByText('PR/MR attached.')).toBeTruthy();
  expect(reviews.attach).toHaveBeenCalledTimes(2);
  const [, , body, headers] = reviews.attach.mock.calls[0]!;
  expect(body).toEqual({ selection: review.association.selection });
  expect(headers).toEqual({ 'If-Match': '"1"', 'Idempotency-Key': expect.any(String) });
  expect(reviews.attach.mock.calls[1]).toEqual(reviews.attach.mock.calls[0]);
  expect(connections.listProjectResources).toHaveBeenCalledWith(
    reviewConnectionFixture().id,
    'delivery',
    expect.any(AbortSignal),
  );
});
it('keeps the original execution head historical after the review advances and pages its retained observations on demand', async () => {
  const review = reviewFixture();
  review.association.binding = {
    association: {
      issue_id: issue.id,
      project_id: 'delivery',
      request_id: 'original-request',
      requirements_version: 1,
      work_id: 'original-work',
      run_id: 'original-run',
    },
    record: 'bc'.repeat(32),
    candidate: {
      exact: { project_id: 'delivery', repository_id: 'code', base_revision: 'base-one' },
      candidate_revision: 'head-one',
      changeset_digest: 'cd'.repeat(32),
    },
  };
  const old = {
    ...review.observation!,
    head: 'head-one',
    checks: 'Old-head checks passed',
    observed_at: 1699999999000,
  };
  const reviews = {
    ...fakeIssueCodeReviewsApi(),
    list: vi.fn().mockResolvedValue(reviewPage([review])),
    observations: vi
      .fn()
      .mockResolvedValueOnce({
        association: review.association,
        items: [
          {
            id: 'de'.repeat(32),
            sequence: 1,
            association_id: review.association.id,
            observation: old,
          },
        ],
        availability: 'available',
        next_cursor: 'history-page-two',
      })
      .mockResolvedValue({
        association: review.association,
        items: [],
        availability: 'blocked',
        next_cursor: null,
      }),
  };
  setup(
    `/projects/delivery/issues/${issue.id}?section=results&execution=original-request`,
    undefined,
    { issueCodeReviewsApi: reviews },
  );
  const section = await screen.findByRole('region', { name: 'Pull and merge requests' });
  expect(
    await within(section).findByText(
      'Historical execution head: head-one. Current review head differs.',
    ),
  ).toBeTruthy();
  expect(reviews.observations).not.toHaveBeenCalled();
  await userEvent.click(within(section).getByRole('button', { name: 'Observation history' }));
  const history = await within(section).findByRole('region', { name: 'Retained review history' });
  expect(await within(history).findByText('Old-head checks passed')).toBeTruthy();
  expect(within(history).getByText('head-one', { exact: true })).toBeTruthy();
  await userEvent.click(within(history).getByRole('button', { name: 'Next page' }));
  await within(history).findByText('Read capability blocked; retained facts may be stale.');
  expect(reviews.observations).toHaveBeenLastCalledWith(
    'delivery',
    issue.id,
    review.association.id,
    'history-page-two',
    expect.any(AbortSignal),
  );
});

it('refreshes only after confirmation and keeps last known facts visibly stale during provider outage', async () => {
  const reviews = {
    ...fakeIssueCodeReviewsApi(),
    list: vi.fn().mockResolvedValue(reviewPage()),
    refresh: vi.fn().mockRejectedValue(
      new ManagementApiError({
        code: 'unavailable',
        status: 503,
        message: 'Review provider unavailable',
        requestId: null,
        retryAfterMilliseconds: null,
      }),
    ),
  };
  setup(`/projects/delivery/issues/${issue.id}?section=results`, undefined, {
    issueCodeReviewsApi: reviews,
  });
  const results = await screen.findByRole('region', { name: 'Pull and merge requests' });
  await userEvent.click(await within(results).findByRole('button', { name: 'Refresh PR/MR' }));
  expect(reviews.refresh).not.toHaveBeenCalled();
  const dialog = screen.getByRole('dialog');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Refresh PR/MR' }));
  await within(dialog).findByText('Review provider unavailable');
  expect(reviews.refresh).toHaveBeenCalledWith(
    'delivery',
    issue.id,
    reviewFixture().association.id,
    { 'Idempotency-Key': expect.any(String) },
  );
  await userEvent.click(within(dialog).getByRole('button', { name: 'Abandon' }));
  expect(
    within(results).getByText('Refresh failed; showing the last known observation.'),
  ).toBeTruthy();
  expect(within(results).getByText('head-two', { exact: true })).toBeTruthy();
  await userEvent.click(screen.getByRole('link', { name: 'Overview' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Edit requirements' }));
  expect(await screen.findByRole('textbox', { name: 'Title' })).toBeTruthy();
});

it('pages one bounded review collection without losing selected execution and recovers from a failed retained read', async () => {
  const second = reviewFixture();
  second.association.id = 'ef'.repeat(32);
  second.observation!.number = 'PR-99';
  const reviews = {
    ...fakeIssueCodeReviewsApi(),
    list: vi
      .fn()
      .mockResolvedValueOnce({ ...reviewPage(), next_cursor: 'review-page-two' })
      .mockRejectedValueOnce(
        new ManagementApiError({
          code: 'invalid_request',
          status: 400,
          message: 'Review cursor expired',
          requestId: null,
          retryAfterMilliseconds: null,
        }),
      )
      .mockResolvedValue(reviewPage([second])),
  };
  const { router, queryClient } = setup(
    `/projects/delivery/issues/${issue.id}?section=results&execution=old-request`,
    undefined,
    { issueCodeReviewsApi: reviews },
  );
  const section = await screen.findByRole('region', { name: 'Pull and merge requests' });
  await userEvent.click(await within(section).findByRole('button', { name: 'Next page' }));
  await within(section).findByText('Review cursor expired');
  await userEvent.click(within(section).getByRole('button', { name: 'First page' }));
  await within(section).findByRole('heading', { name: 'PR-99 · Preserve manual tasks <script>' });
  expect(new URLSearchParams(router.state.location.search).get('execution')).toBe('old-request');
  expect(reviews.list).toHaveBeenCalledWith(
    'delivery',
    issue.id,
    'review-page-two',
    expect.any(AbortSignal),
  );
  reviews.list.mockRejectedValue(
    new ManagementApiError({
      code: 'unavailable',
      status: 503,
      message: 'Retained read failed',
      requestId: null,
      retryAfterMilliseconds: null,
    }),
  );
  await queryClient.invalidateQueries({ queryKey: queryKeys.issueRoot('delivery', issue.id) });
  await within(section).findByText('Retained read failed');
  expect(
    within(section).getByRole('heading', { name: 'PR-99 · Preserve manual tasks <script>' }),
  ).toBeTruthy();
});

it('preserves manual creation when review reads are unavailable and needs no connection for the task', async () => {
  const reviews = {
    ...fakeIssueCodeReviewsApi(),
    list: vi.fn().mockRejectedValue(
      new ManagementApiError({
        code: 'capability_unavailable',
        status: 422,
        message: 'Review capability unavailable',
        requestId: null,
        retryAfterMilliseconds: null,
      }),
    ),
  };
  const { api } = setup('/projects/delivery/issues', undefined, { issueCodeReviewsApi: reviews });
  await userEvent.click(await screen.findByRole('button', { name: 'Create task' }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Title' }), 'Independent manual task');
  await userEvent.click(screen.getByRole('button', { name: 'Review task' }));
  const dialog = screen.getByRole('dialog');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Create task' }));
  await userEvent.click(await within(dialog).findByRole('link', { name: 'Open ISS-42' }));
  await screen.findByText('Review capability unavailable');
  expect(screen.getByRole('heading', { name: 'ISS-42 · Investigate checkout' })).toBeTruthy();
  expect(api.create).toHaveBeenCalledWith(
    'delivery',
    { title: 'Independent manual task', description: '', acceptance: null, priority: null },
    { 'Idempotency-Key': expect.any(String) },
  );
});

it('does not offer ticket-read or Delivery grants as review-read choices', async () => {
  const resources = reviewResourcesFixture();
  resources.resources[0]!.capabilities[0]!.purpose = 'task_read';
  const connections = {
    ...fakeIssueReviewConnections(),
    listConnections: vi
      .fn()
      .mockResolvedValue({ items: [reviewConnectionFixture()], next_cursor: null }),
    listProjectResources: vi.fn().mockResolvedValue(resources),
  };
  const reviews = fakeIssueCodeReviewsApi();
  setup(`/projects/delivery/issues/${issue.id}?section=results`, undefined, {
    issueCodeReviewsApi: reviews,
    issueReviewConnections: connections,
  });
  const results = await screen.findByRole('region', { name: 'Pull and merge requests' });
  await userEvent.click(within(results).getByRole('button', { name: 'Attach PR/MR' }));
  await userEvent.click(await within(results).findByRole('combobox', { name: 'Code connection' }));
  await userEvent.click(screen.getByRole('option', { name: 'Code forge · fake-mr' }));
  await within(results).findByText(
    'No authorized repository-read choices. An installed connection alone does not establish review capability.',
  );
  await userEvent.type(
    within(results).getByRole('textbox', { name: 'Native PR/MR ID' }),
    'native-mr-42',
  );
  expect(within(results).getByRole('button', { name: 'Review attachment' })).toHaveProperty(
    'disabled',
    true,
  );
  expect(reviews.attach).not.toHaveBeenCalled();
});

it('uses the Project grant’s retained connection version instead of retargeting an attachment to latest metadata', async () => {
  const original = reviewConnectionFixture();
  const latest = structuredClone(original);
  latest.version = 3;
  latest.definition.installation = {
    identity: 'different-installation',
    version: 'v2',
    digest: '03'.repeat(32),
  };
  const connections = {
    ...fakeIssueReviewConnections(),
    listConnections: vi.fn().mockResolvedValue({ items: [latest], next_cursor: null }),
    listProjectResources: vi.fn().mockResolvedValue(reviewResourcesFixture()),
    getProjectAccess: vi.fn().mockResolvedValue({
      access: {
        connection_id: original.id,
        connection_version: 2,
        version: 7,
        project_id: 'delivery',
        resources: [],
        published_at_unix_ms: 1,
      },
    }),
    getConnectionVersion: vi.fn().mockResolvedValue(original),
  };
  const reviews = fakeIssueCodeReviewsApi();
  reviews.attach.mockResolvedValue({
    disposition: 'applied',
    association: reviewFixture().association,
  });
  setup(`/projects/delivery/issues/${issue.id}?section=results`, undefined, {
    issueCodeReviewsApi: reviews,
    issueReviewConnections: connections,
  });
  const results = await screen.findByRole('region', { name: 'Pull and merge requests' });
  await userEvent.click(within(results).getByRole('button', { name: 'Attach PR/MR' }));
  await userEvent.click(await within(results).findByRole('combobox', { name: 'Code connection' }));
  await userEvent.click(screen.getByRole('option', { name: 'Code forge · fake-mr' }));
  await userEvent.click(await within(results).findByRole('combobox', { name: 'Code repository' }));
  await userEvent.click(
    await screen.findByRole('option', { name: 'team/code · review-profile / v1' }),
  );
  await userEvent.type(
    within(results).getByRole('textbox', { name: 'Native PR/MR ID' }),
    'native-mr-42',
  );
  await userEvent.click(within(results).getByRole('button', { name: 'Review attachment' }));
  await userEvent.click(
    within(screen.getByRole('dialog')).getByRole('button', { name: 'Attach PR/MR' }),
  );
  await waitFor(() => expect(reviews.attach).toHaveBeenCalled());
  expect(reviews.attach.mock.calls[0]![2]).toEqual({
    selection: reviewFixture().association.selection,
  });
});

it('does not review native IDs containing Unicode control characters', async () => {
  const connections = {
    ...fakeIssueReviewConnections(),
    listConnections: vi
      .fn()
      .mockResolvedValue({ items: [reviewConnectionFixture()], next_cursor: null }),
    listProjectResources: vi.fn().mockResolvedValue(reviewResourcesFixture()),
  };
  setup(`/projects/delivery/issues/${issue.id}?section=results`, undefined, {
    issueReviewConnections: connections,
  });
  const results = await screen.findByRole('region', { name: 'Pull and merge requests' });
  await userEvent.click(within(results).getByRole('button', { name: 'Attach PR/MR' }));
  await userEvent.click(await within(results).findByRole('combobox', { name: 'Code connection' }));
  await userEvent.click(screen.getByRole('option', { name: 'Code forge · fake-mr' }));
  await userEvent.click(await within(results).findByRole('combobox', { name: 'Code repository' }));
  await userEvent.click(
    await screen.findByRole('option', { name: 'team/code · review-profile / v1' }),
  );
  await userEvent.type(
    within(results).getByRole('textbox', { name: 'Native PR/MR ID' }),
    'bad\u0085id',
  );
  expect(within(results).getByRole('button', { name: 'Review attachment' })).toHaveProperty(
    'disabled',
    true,
  );
});
