// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it, vi } from 'vitest';
import { configurationFixture } from '../../../tests/fixtures/factory';
import { StepTask } from './StepTask';
afterEach(cleanup);
it('edits an explicit human decision request as part of the immutable Flow', async () => {
  const original = configurationFixture().configuration.flow.closure.definitions[0]!.nodes[0]!;
  const change = vi.fn();
  render(
    <StepTask
      node={{ ...original, kind: 'human_gate', task: ['Inspect this candidate'] }}
      onChange={change}
    />,
  );
  const input = screen.getByDisplayValue('Inspect this candidate');
  await userEvent.type(input, '.');
  expect(change).toHaveBeenLastCalledWith({ task: ['Inspect this candidate.'] });
  expect(
    screen.getByText(
      'Human decisions have no response deadline. This text is shown to the operator; do not put secrets or protected test source here.',
    ),
  ).toBeTruthy();
});
