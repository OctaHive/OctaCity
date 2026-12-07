// @vitest-environment jsdom
import { Blob as BinaryBlob } from 'node:buffer';
import { QueryClientProvider } from '@tanstack/react-query';
import { act, cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it, vi } from 'vitest';
import { createConsoleQueryClient } from '../app/query';
import { artifactsPage, record, subject } from '../../tests/fixtures/issueResultPanels';
import type { IssueResultPanelsApi } from '../api/issueResults';
import { ManagementApiError } from '../api/client';
import { FactoryActionMaterials } from './FactoryActionMaterials';

afterEach(cleanup);

it('distinguishes a rework patch from the archive for comparison against the original revision', async () => {
  const page = artifactsPage();
  const patch = page.items[0]!;
  patch.group = 'output';
  patch.record = record;
  patch.subject = subject;
  patch.candidate_patch = true;
  patch.metadata = { ...patch.metadata!, name: 'change-set.patch', media_type: 'text/x-diff' };
  const bundle = {
    ...patch,
    candidate_patch: false,
    candidate_bundle: true,
    artifact: { ...patch.artifact, artifact_id: 'candidate-bundle' },
    metadata: {
      ...patch.metadata,
      name: 'change-set.bundle',
      media_type: 'application/vnd.octacity.changeset-git-bundle.v1',
    },
  };
  page.items = [bundle, { ...patch, patch_base_revision: 'previous-candidate' }];
  const content = vi
    .fn()
    .mockResolvedValue(new BinaryBlob(['candidate diff'], { type: 'text/plain' }));
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <FactoryActionMaterials
        api={{ artifacts: vi.fn().mockResolvedValue(page), content }}
        projectId="delivery"
        issueId="original-issue"
        workId="original-work"
        records={[record]}
        candidate={subject}
        codeReview
      />
    </QueryClientProvider>,
  );
  const archive = await screen.findByRole('group', { name: 'Full comparison archive' });
  expect(within(archive).getByText('change-set.bundle')).toBeTruthy();
  expect(within(archive).getByText(/compare all changes against original-base/i)).toBeTruthy();
  expect(within(archive).getByRole('button', { name: 'Download' })).toBeTruthy();
  expect(within(archive).queryByRole('button', { name: 'Preview' })).toBeNull();
  const patchBase =
    'This patch shows only the changes made since the previous candidate previous-candidate.';
  expect(screen.getByText(patchBase)).toBeTruthy();
  expect(screen.getAllByRole('button', { name: 'Download' })).toHaveLength(2);
  expect(screen.getAllByRole('button', { name: 'Preview' })).toHaveLength(1);
  expect(content).not.toHaveBeenCalled();
  await userEvent.click(screen.getByRole('button', { name: 'Preview' }));
  expect(await screen.findByText('candidate diff')).toBeTruthy();
  expect(screen.getByText(patchBase)).toBeTruthy();
  expect(content).toHaveBeenCalledWith(
    'delivery',
    'original-issue',
    'original-work',
    patch.artifact.artifact_id,
    'preview',
    expect.any(AbortSignal),
  );
});

it('keeps the warning after previewing a different diff from the same candidate', async () => {
  const page = artifactsPage();
  const [other] = page.items;
  other!.group = 'output';
  other!.record = record;
  other!.subject = subject;
  other!.metadata!.media_type = 'text/x-diff';
  page.items = [other!];
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <FactoryActionMaterials
        api={{
          artifacts: vi.fn().mockResolvedValue(page),
          content: vi
            .fn()
            .mockResolvedValue(new BinaryBlob(['other diff'], { type: 'text/plain' })),
        }}
        projectId="delivery"
        issueId="original-issue"
        workId="original-work"
        records={[record]}
        candidate={subject}
        codeReview
      />
    </QueryClientProvider>,
  );
  await userEvent.click(await screen.findByRole('button', { name: 'Preview' }));
  await screen.findByText('other diff');
  expect(screen.getByText(/Inspect the diff before approval/)).toBeTruthy();
});

it('explains why an empty incremental patch cannot show the candidate changes', async () => {
  const page = artifactsPage();
  const patch = page.items[0]!;
  patch.group = 'output';
  patch.record = record;
  patch.subject = subject;
  patch.candidate_patch = true;
  patch.artifact.encoded_size = 0;
  patch.metadata = { ...patch.metadata!, name: 'change-set.patch', media_type: 'text/x-diff' };
  const bundle = {
    ...patch,
    candidate_patch: false,
    artifact: { ...patch.artifact, artifact_id: 'candidate-bundle', encoded_size: 128 },
    metadata: {
      ...patch.metadata,
      name: 'change-set.bundle',
      media_type: 'application/vnd.octacity.changeset-git-bundle.v1',
    },
  };
  page.items = [bundle, patch];
  const content = vi.fn();
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <FactoryActionMaterials
        api={{ artifacts: vi.fn().mockResolvedValue(page), content }}
        projectId="delivery"
        issueId="original-issue"
        workId="original-work"
        records={[record]}
        candidate={subject}
        codeReview
      />
    </QueryClientProvider>,
  );
  expect(await screen.findByText(/This attempt made no further edits/)).toBeTruthy();
  expect(screen.queryByRole('button', { name: 'Preview' })).toBeNull();
  expect(screen.getByRole('button', { name: 'Download' })).toBeTruthy();
  expect(content).not.toHaveBeenCalled();
});

it('warns when the initial inventory request fails', async () => {
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <FactoryActionMaterials
        api={{
          artifacts: vi.fn().mockRejectedValue(
            new ManagementApiError({
              code: 'forbidden',
              message: 'Inventory denied',
              status: 403,
              requestId: null,
              retryAfterMilliseconds: null,
            }),
          ),
          content: vi.fn(),
        }}
        projectId="delivery"
        issueId="original-issue"
        workId="original-work"
        records={[record]}
        candidate={subject}
        codeReview
      />
    </QueryClientProvider>,
  );
  await screen.findByText('Inventory denied');
  expect(screen.getByText(/Inspect the diff before approval/)).toBeTruthy();
});

it('keeps the diff warning when the artifact can be listed but the preview is denied', async () => {
  const page = artifactsPage();
  const patch = page.items[0]!;
  patch.group = 'output';
  patch.candidate_patch = true;
  patch.record = record;
  patch.subject = subject;
  patch.metadata!.media_type = 'text/x-diff';
  page.items = [patch];
  const content = vi.fn().mockRejectedValue(
    new ManagementApiError({
      code: 'forbidden',
      message: 'Preview denied',
      status: 403,
      requestId: null,
      retryAfterMilliseconds: null,
    }),
  );
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <FactoryActionMaterials
        api={{ artifacts: vi.fn().mockResolvedValue(page), content }}
        projectId="delivery"
        issueId="original-issue"
        workId="original-work"
        records={[record]}
        candidate={subject}
        codeReview
      />
    </QueryClientProvider>,
  );
  await userEvent.click(await screen.findByRole('button', { name: 'Preview' }));
  await screen.findByText('Preview denied');
  expect(screen.getByText(/Inspect the diff before approval/)).toBeTruthy();
});

it('shows the exact approved specification without treating expired or unbound patches as reviewable', async () => {
  const page = artifactsPage();
  const patch = page.items[0]!;
  patch.group = 'output';
  patch.candidate_patch = true;
  patch.record = record;
  patch.subject = subject;
  patch.availability = 'expired';
  patch.metadata!.name = 'Expired candidate patch';
  patch.metadata!.media_type = 'text/x-diff';
  const specification = structuredClone(patch);
  specification.artifact.artifact_id = 'approved-specification';
  specification.record = '12'.repeat(32);
  specification.subject = { ...subject, candidate_revision: 'specification-head' };
  specification.availability = 'available';
  const approval = '23'.repeat(32);
  specification.specification_approvals = [approval];
  specification.metadata!.name = 'Approved specification';
  specification.metadata!.media_type = 'application/json';
  const specificationBundle = {
    ...specification,
    artifact: { ...specification.artifact, artifact_id: 'approved-specification-bundle' },
    candidate_patch: false,
    candidate_bundle: true,
    metadata: {
      ...specification.metadata!,
      name: 'Approved specification archive',
      media_type: 'application/vnd.octacity.changeset-git-bundle.v1',
    },
  };
  const other = structuredClone(specification);
  other.artifact.artifact_id = 'other-output';
  other.metadata!.name = 'Unselected specification output';
  other.specification_approvals = ['34'.repeat(32)];
  const originalPatch = structuredClone(patch);
  originalPatch.artifact.artifact_id = 'original-patch';
  originalPatch.group = 'original_input';
  originalPatch.record = null;
  originalPatch.subject = null;
  originalPatch.availability = 'available';
  originalPatch.metadata!.name = 'Unbound original patch';
  page.items = [patch, specification, specificationBundle, other, originalPatch];
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <FactoryActionMaterials
        api={{ artifacts: vi.fn().mockResolvedValue(page), content: vi.fn() }}
        projectId="delivery"
        issueId="original-issue"
        workId="original-work"
        records={[record, specification.record, approval]}
        candidate={subject}
        codeReview
      />
    </QueryClientProvider>,
  );
  await screen.findByText('Approved specification');
  expect(screen.getByText('Approved specification archive')).toBeTruthy();
  expect(screen.queryByRole('group', { name: 'Full comparison archive' })).toBeNull();
  expect(screen.getByText(/Inspect the diff before approval/)).toBeTruthy();
  expect(screen.queryByText('Unselected specification output')).toBeNull();
  expect(screen.queryByText('Unbound original patch')).toBeNull();
});

it('warns when an available patch is left in the cache after a failed refresh', async () => {
  const page = artifactsPage();
  const patch = page.items[0]!;
  patch.group = 'output';
  patch.candidate_patch = true;
  patch.record = record;
  patch.subject = subject;
  patch.metadata!.media_type = 'text/x-diff';
  page.items = [patch];
  const client = createConsoleQueryClient();
  const artifacts = vi
    .fn()
    .mockResolvedValueOnce(page)
    .mockRejectedValueOnce(new Error('Read failed'));
  render(
    <QueryClientProvider client={client}>
      <FactoryActionMaterials
        api={{ artifacts, content: vi.fn() }}
        projectId="delivery"
        issueId="original-issue"
        workId="original-work"
        records={[record]}
        candidate={subject}
        codeReview
      />
    </QueryClientProvider>,
  );
  await screen.findByRole('button', { name: 'Preview' });
  await act(() => client.invalidateQueries());
  await waitFor(() => expect(screen.queryByRole('button', { name: 'Preview' })).toBeNull());
  expect(screen.getByText(/Inspect the diff before approval/)).toBeTruthy();
});

it.each([
  { present: true, codeReview: true },
  { present: false, codeReview: true },
  { present: true, codeReview: false },
])(
  'selects the current candidate diff after rework (present: $present, review: $codeReview)',
  async ({ present, codeReview }) => {
    const page = artifactsPage();
    const current = page.items[0]!;
    current.group = 'output';
    current.candidate_patch = true;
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
    const requirements = structuredClone(current);
    requirements.artifact.artifact_id = 'approved-requirements';
    requirements.record = '12'.repeat(32);
    requirements.group = 'report';
    requirements.subject = null;
    requirements.metadata!.name = 'Approved requirements';
    requirements.metadata!.media_type = 'text/plain';
    const unboundPatch = structuredClone(old);
    unboundPatch.artifact.artifact_id = 'unbound-patch';
    unboundPatch.group = 'report';
    unboundPatch.subject = null;
    page.items = [requirements, old, unboundPatch, ...(present ? [current] : [])];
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
          records={[old.record, record, requirements.record]}
          candidate={subject}
          codeReview={codeReview}
        />
      </QueryClientProvider>,
    );
    await screen.findByText('Approved requirements');
    if (present) {
      const patch = await screen.findByText('change-set.patch');
      expect(screen.getAllByText('change-set.patch')).toHaveLength(1);
      expect(screen.getByText(/historical-head/)).toBeTruthy();
      await userEvent.click(within(patch.closest('div')!).getByRole('button', { name: 'Preview' }));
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
      await screen.findByText(/Inspect the diff before approval/);
      expect(screen.queryByText('change-set.patch')).toBeNull();
    }
  },
);
it('previews only explicitly selected original decision materials, pages them, and releases private text on close', async () => {
  const page = artifactsPage();
  const patch = page.items[0]!;
  patch.group = 'output';
  patch.candidate_patch = true;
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
  expect(screen.queryByText(/Inspect the diff before approval/)).toBeNull();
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
