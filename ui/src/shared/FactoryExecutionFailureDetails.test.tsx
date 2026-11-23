// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react';
import { createMemoryRouter, RouterProvider } from 'react-router-dom';
import { afterEach, expect, it } from 'vitest';
import type { components } from '../../.generated/api/schema';
import { runFixture } from '../../tests/fixtures/factory';
import { FactoryExecutionFailureDetails } from './FactoryExecutionFailureDetails';
afterEach(cleanup);

it('links the retained role profile ceiling to its exact editor field', () => {
  const kind = 'role_profile';
  const run = runFixture();
  const definition = { id: 'flow-id', version: 2, digest: 'c'.repeat(64) };
  const source: components['schemas']['FactoryExecutionLimitSource'] = {
    kind,
    name: 'Coder',
    reference: { id: 'profile-id', project_id: run.project_id, version: 4, digest: 'd'.repeat(64) },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([
        {
          path: '/',
          element: (
            <FactoryExecutionFailureDetails
              run={run}
              context={{
                node: 'implement',
                node_attempt_id: 'attempt',
                node_index: 4,
                definition,
                build_id: null,
                limits: [
                  {
                    resource: 'elapsed_millis',
                    requested: 900000,
                    effective: 300000,
                    sources: [source],
                  },
                ],
              }}
            />
          ),
        },
      ])}
    />,
  );
  const link = screen.getByRole('link', {
    name: 'Review step executor',
  });
  const url = new URL(link.getAttribute('href')!, 'https://console.test');
  expect(url.searchParams.get('flow_definition_id')).toBe(definition.id);
  expect(url.searchParams.get('flow_version')).toBe('2');
  expect(url.searchParams.get('edit_flow')).toBe(definition.id);
  expect(url.searchParams.get('focus_field')).toBe('/root/nodes/4/build');
  expect(screen.getByText(/does not prove/)).toBeTruthy();
});
