// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it } from 'vitest';
import { createManagementApiClient } from '../api/client';
import { PresentationProvider, usePresentation } from '../app/presentation/PresentationProvider';
import { IssueSnapshotProblems } from './IssueSnapshotProblems';
import { ManagementApiError } from '../api/client';

afterEach(cleanup);
it('explains the access policy conflict at Issue admission without private test contents', () => {
  const error = new ManagementApiError({
    code: 'invalid_request',
    message: 'application command is invalid',
    requestId: null,
    status: 400,
    retryAfterMilliseconds: null,
    validationIssues: [
      {
        field: '/permission_ceiling',
        code: 'access_profile_conflict',
        node: 'protected_tests',
        access_conflict: {
          name: 'Delivery',
          profile: { project_id: 'project', id: 'access', version: 3, digest: 'a'.repeat(64) },
          category: 'plugins',
          required: { identity: 'codex', version: '0.10.0', digest: 'b'.repeat(64) },
        },
      },
    ],
  });
  render(<IssueSnapshotProblems error={error} />);
  const alert = screen.getByRole('alert');
  expect(alert.textContent).toContain('protected_tests');
  expect(alert.textContent).toContain('Delivery · v3');
  expect(alert.textContent).toContain('codex · 0.10.0');
  expect(alert.textContent).not.toContain('access_profile_conflict');
});
function Language() {
  const { setLanguage } = usePresentation();
  return <button onClick={() => setLanguage('ru')}>Russian</button>;
}
it.each([
  [
    'execution_contract_unavailable',
    'No compatible execution environment is installed.',
    'Совместимое окружение выполнения не установлено.',
  ],
  [
    'retained_execution_unavailable',
    'The execution environment saved for this Run is unavailable.',
    'Окружение выполнения, сохранённое для этого Run, недоступно.',
  ],
])('shows the HTTP %s blocker with its step and recovery guidance', async (code, en, ru) => {
  const api = createManagementApiClient(
    async () =>
      new Response(
        JSON.stringify({
          code: 'invalid_request',
          message: 'application command is invalid',
          request_id: 'review-request',
          diagnostics: {
            errors: [
              {
                field: '/build/execution_contract',
                code,
                node: 'implementation',
                definition: {
                  id: '11111111-1111-4111-8111-111111111111',
                  version: 2,
                  digest: 'a'.repeat(64),
                },
              },
            ],
          },
        }),
        { status: 400, headers: { 'content-type': 'application/json' } },
      ),
  );
  const error = await api.GET('/api/v1/openapi.json').catch((error: unknown) => error);
  render(
    <PresentationProvider storage={{ getItem: () => null, setItem: () => undefined }}>
      <Language />
      <IssueSnapshotProblems error={error} />
    </PresentationProvider>,
  );
  expect(screen.getByRole('alert').textContent).toContain(en);
  expect(screen.getByRole('alert').textContent).toContain('implementation');
  expect(screen.getByRole('alert').textContent).toContain('v2');
  await userEvent.setup().click(screen.getByRole('button', { name: 'Russian' }));
  expect(screen.getByRole('alert').textContent).toContain(ru);
});
