// @vitest-environment jsdom
import { Blob as BinaryBlob } from 'node:buffer';
import { QueryClientProvider } from '@tanstack/react-query';
import { cleanup, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it, vi } from 'vitest';
import { createConsoleQueryClient } from '../app/query';
import { artifactsPage, record, subject } from '../../tests/fixtures/issueResultPanels';
import type { IssueResultPanelsApi } from '../api/issueResults';
import { FactoryActionMaterials } from './FactoryActionMaterials';

afterEach(cleanup);
it.each([true, false])(
  'selects the current candidate diff after rework (present: %s)',
  async (present) => {
    const page = artifactsPage();
    const current = page.items[0]!;
    current.group = 'output';
    current.record = record;
    current.subject = subject;
    current.metadata!.name = 'change-set.patch';
    current.metadata!.media_type = 'text/x-diff';
    const old = structuredClone(current);
    old.artifact.artifact_id = 'previous-patch';
    old.record = 'ef'.repeat(32);
    old.subject = {
      ...subject,
      candidate_revision: 'previous-head',
      changeset_digest: '99'.repeat(32),
    };
    page.items = present ? [old, current] : [old];
    const api = {
      artifacts: vi.fn<IssueResultPanelsApi['artifacts']>().mockResolvedValue(page),
      content: vi
        .fn<IssueResultPanelsApi['content']>()
        .mockImplementation(async () =>
          new Response('current diff', { headers: { 'Content-Type': 'text/plain' } }).blob(),
        ),
    };
    render(
      <QueryClientProvider client={createConsoleQueryClient()}>
        <FactoryActionMaterials
          api={api}
          projectId="delivery"
          issueId="original-issue"
          workId="original-work"
          records={[old.record, record]}
          candidate={subject}
          codeReview
        />
      </QueryClientProvider>,
    );
    await waitFor(() => expect(api.artifacts).toHaveBeenCalledTimes(1));
    if (present) {
      await screen.findByText('change-set.patch');
      expect(screen.getAllByText('change-set.patch')).toHaveLength(1);
      expect(screen.getByText(/historical-head/)).toBeTruthy();
      await userEvent.click(screen.getByRole('button', { name: 'Preview' }));
      await waitFor(() =>
        expect(api.content).toHaveBeenCalledWith(
          'delivery',
          'original-issue',
          'original-work',
          current.artifact.artifact_id,
          'preview',
          expect.any(AbortSignal),
        ),
      );
    } else {
      await screen.findByText(/No code diff on this page/);
      expect(screen.queryByText('change-set.patch')).toBeNull();
    }
  },
);
it('previews only explicitly selected original decision materials, pages them, and releases private text on close', async () => {
  const page = artifactsPage();
  const patch = page.items[0]!;
  patch.group = 'output';
  patch.record = record;
  patch.subject = subject;
  patch.metadata!.name = 'change-set.patch';
  patch.metadata!.media_type = 'text/x-diff';
  page.items[1]!.metadata!.name = 'Unrelated private material';
  page.items[1]!.record = 'other-record';
  const api = {
    artifacts: vi.fn<IssueResultPanelsApi['artifacts']>().mockResolvedValue(page),
    content: vi
      .fn()
      .mockResolvedValue(
        new BinaryBlob(['-old\n+<script>inert()</script>'], { type: 'text/plain' }),
      ),
  };
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <FactoryActionMaterials
        api={api}
        projectId="delivery"
        issueId="original-issue"
        workId="original-work"
        records={[record]}
        candidate={subject}
        codeReview
      />
    </QueryClientProvider>,
  );
  await screen.findByText('change-set.patch');
  expect(screen.queryByText('Unrelated private material')).toBeNull();
  expect(api.artifacts).toHaveBeenCalledWith(
    'delivery',
    'original-issue',
    'original-work',
    null,
    expect.any(AbortSignal),
  );
  expect(api.content).not.toHaveBeenCalled();
  await userEvent.click(screen.getByRole('button', { name: 'Preview' }));
  expect(await screen.findByText(/\+<script>inert\(\)<\/script>/)).toBeTruthy();
  expect(document.querySelector('script')).toBeNull();
  expect(api.content).toHaveBeenCalledWith(
    'delivery',
    'original-issue',
    'original-work',
    patch.artifact.artifact_id,
    'preview',
    expect.any(AbortSignal),
  );
  await userEvent.click(screen.getByRole('button', { name: 'Close preview' }));
  await waitFor(() => expect(screen.queryByText(/inert\(\)/)).toBeNull());
  await userEvent.click(screen.getByRole('button', { name: 'More materials' }));
  await waitFor(() =>
    expect(api.artifacts).toHaveBeenLastCalledWith(
      'delivery',
      'original-issue',
      'original-work',
      'artifact-tail',
      expect.any(AbortSignal),
    ),
  );
});
