// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react';
import { afterEach, expect, it } from 'vitest';
import { FactoryPublicCheckDiagnostics } from './FactoryPublicCheckDiagnostics';

afterEach(cleanup);
it('identifies an incomplete historical report next to its actual command and exit status', () => {
  render(
    <FactoryPublicCheckDiagnostics
      failures={[{ command: 'project-check --test', exit_code: 2 }]}
    />,
  );
  expect(screen.getByText('project-check --test')).toBeTruthy();
  expect(screen.getByText('Exit code: 2')).toBeTruthy();
  expect(
    screen.getByText(
      'The executor did not include an explanation for this failed command in its report.',
    ),
  ).toBeTruthy();
});
