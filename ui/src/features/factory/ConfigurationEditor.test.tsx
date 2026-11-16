// @vitest-environment jsdom
import { useState } from 'react';
import { cleanup, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it, vi } from 'vitest';
import { configurationFixture } from '../../../tests/fixtures/factory';
import { ConfigurationEditor } from './ConfigurationEditor';
afterEach(cleanup);

it('shows the retained root Flow even when the visible page only lists a newer version', async () => {
  const { enabled, flow, hard_budget, wip_limits } = configurationFixture().configuration;
  const newer = structuredClone(flow);
  newer.closure.root.version = 2;
  newer.closure.definitions[0]!.reference.version = 2;
  const onChange = vi.fn();
  function Harness() {
    const [value, setValue] = useState({ enabled, flow, hard_budget, wip_limits });
    return (
      <ConfigurationEditor
        value={value}
        policies={{ launch: null, access: null }}
        flows={[{ project_id: 'project', flow: newer, published_at_unix_ms: 1 }]}
        onChange={(next) => {
          setValue(next);
          onChange(next);
        }}
      />
    );
  }
  render(<Harness />);
  const picker = screen.getByRole('combobox', { name: 'Root Flow' });
  expect(picker.textContent).toContain('implement · v1');
  await userEvent.click(picker);
  await userEvent.click(screen.getByRole('option', { name: 'implement · v2' }));
  expect(onChange).toHaveBeenCalledWith({ enabled, flow: newer, hard_budget, wip_limits });
  await userEvent.click(picker);
  await userEvent.click(screen.getByRole('option', { name: 'implement · v1' }));
  expect(onChange).toHaveBeenLastCalledWith({ enabled, flow, hard_budget, wip_limits });
});

it('updates the configuration budget with the selected Flow until the operator chooses manual limits', async () => {
  const fixture = configurationFixture().configuration;
  const initial = {
    enabled: fixture.enabled,
    flow: structuredClone(fixture.flow),
    hard_budget: {
      max_attempts: 3,
      max_elapsed_millis: 600000,
      max_tokens: 20000,
      max_cost_micro_units: 2000000,
      max_output_bytes: 2097152,
    },
    wip_limits: fixture.wip_limits,
  };
  initial.flow.limits.budget = structuredClone(initial.hard_budget);
  const newer = structuredClone(initial.flow);
  newer.closure.root.version = 2;
  newer.closure.definitions[0]!.reference.version = 2;
  const nextBudget = {
    max_attempts: 4,
    max_elapsed_millis: 660000,
    max_tokens: 25000,
    max_cost_micro_units: 3000000,
    max_output_bytes: 3145728,
  };
  newer.limits.budget = nextBudget;
  let observed = initial;
  const changes = vi.fn();
  function Harness() {
    const [value, setValue] = useState(initial);
    return (
      <ConfigurationEditor
        value={value}
        policies={{ launch: null, access: null }}
        flows={[{ project_id: 'project', flow: newer, published_at_unix_ms: 1 }]}
        onChange={(next) => {
          observed = next;
          changes(next);
          setValue(next);
        }}
      />
    );
  }
  render(<Harness />);
  const user = userEvent.setup();
  const selectFlow = async (version: number) => {
    await user.click(screen.getByRole('combobox', { name: 'Root Flow' }));
    await user.click(screen.getByRole('option', { name: `implement · v${version}` }));
  };
  await selectFlow(2);
  expect(changes).toHaveBeenCalledTimes(1);
  expect(observed).toEqual({ ...initial, flow: newer, hard_budget: nextBudget });

  const calculation = screen.getByRole('combobox', {
    name: 'Configuration run budget · Calculation',
  });
  expect(calculation.textContent).toContain('Calculate automatically');
  await user.click(calculation);
  await user.click(screen.getByRole('option', { name: 'Set manually' }));
  const elapsed = screen.getByRole('spinbutton', {
    name: 'Configuration run budget · Elapsed time (ms)',
  });
  await user.clear(elapsed);
  await user.type(elapsed, '620000');
  await selectFlow(1);
  expect(observed.hard_budget).toEqual({ ...nextBudget, max_elapsed_millis: 620000 });
  await selectFlow(2);
  expect(observed.hard_budget.max_elapsed_millis).toBe(620000);
  await user.click(calculation);
  await user.click(screen.getByRole('option', { name: 'Calculate automatically' }));
  expect(observed.hard_budget).toEqual(nextBudget);
  await selectFlow(1);
  expect(observed.hard_budget).toEqual(initial.hard_budget);
  expect(newer.limits.budget).toEqual(nextBudget);
});

it('retains an existing custom ceiling when another Flow is selected', async () => {
  const { enabled, flow, hard_budget: prior, wip_limits } = configurationFixture().configuration;
  const hard_budget = { ...prior, max_elapsed_millis: 15000 };
  const newer = structuredClone(flow);
  newer.closure.root.version = 2;
  newer.closure.definitions[0]!.reference.version = 2;
  newer.limits.budget.max_elapsed_millis = 20000;
  const changed = vi.fn();
  function Harness() {
    const [value, setValue] = useState({ enabled, flow, hard_budget, wip_limits });
    return (
      <ConfigurationEditor
        value={value}
        policies={{ launch: null, access: null }}
        flows={[{ project_id: 'project', flow: newer, published_at_unix_ms: 1 }]}
        onChange={(next) => {
          changed(next);
          setValue(next);
        }}
      />
    );
  }
  render(<Harness />);
  await userEvent.click(screen.getByRole('combobox', { name: 'Root Flow' }));
  await userEvent.click(screen.getByRole('option', { name: 'implement · v2' }));
  expect(changed).toHaveBeenLastCalledWith({ enabled, flow: newer, hard_budget, wip_limits });
});
