// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it, vi } from 'vitest';
import type { components } from '../../.generated/api/schema';
import { HumanGateResponse } from './FactoryNodeResponseFields';

afterEach(cleanup);

it.each(['renamed outcome', 'new schema version'] as const)(
  'keeps an editable human response usable with a %s',
  async (change) => {
    const reference = {
      identity: 'factory.ticket-delivery.human-code-review',
      version: change === 'new schema version' ? 'v2' : 'v1',
      digest: 'd'.repeat(64),
    };
    const shape: components['schemas']['FactoryFlowValueSchema'] = {
      type: 'object',
      fields: {
        reason: { required: true, value: { type: 'string', min_bytes: 1, max_bytes: 2048 } },
        ...(change === 'new schema version'
          ? { checked: { required: true, value: { type: 'boolean' as const } } }
          : {}),
      },
    };
    const onReview = vi.fn();
    const outcome = change === 'renamed outcome' ? 'accepted' : 'approved';
    render(
      <HumanGateResponse
        outcomes={[{ key: outcome, kind: 'success', schema: reference }]}
        schemas={[{ reference, shape }]}
        onReview={onReview}
      />,
    );
    await userEvent.type(
      screen.getByRole('textbox', { name: 'Human response · reason' }),
      'Reviewed',
    );
    if (change === 'new schema version')
      await userEvent.click(screen.getByRole('checkbox', { name: 'Human response · checked' }));
    await userEvent.click(screen.getByRole('button', { name: 'Review HumanGate response' }));
    expect(onReview).toHaveBeenCalledWith(
      {
        outcome,
        value: {
          reason: 'Reviewed',
          ...(change === 'new schema version' ? { checked: true } : {}),
        },
      },
      expect.any(HTMLElement),
    );
  },
);
