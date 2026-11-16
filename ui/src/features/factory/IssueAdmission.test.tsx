// @vitest-environment jsdom
import { useState } from 'react';
import { cleanup, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it } from 'vitest';
import { PresentationProvider } from '../../app/presentation/PresentationProvider';
import { DEFAULT_PREFERENCES } from '../../app/presentation/preferences';
import { translate } from '../../app/presentation/messages';
import { factoryIssueFieldsFixture } from '../../../tests/fixtures/factoryIssueFields';
import { IssueAdmission, type IssueAdmissionPolicy } from './IssueAdmission';

afterEach(cleanup);

it('restores Project priority defaults after clearing and reselecting the field', async () => {
  const field = factoryIssueFieldsFixture().issue_fields.fields.find(
    ({ source }) => source.kind === 'priority',
  )!;
  let selected: IssueAdmissionPolicy | undefined;
  function Harness() {
    const [value, setValue] = useState<IssueAdmissionPolicy>({
      priority: { field: 'priority', values: { urgent: 87, routine: 9 } },
      risk: { field: 'priority', values: { urgent: 'high', routine: 'low' } },
      allowed: { priority: ['urgent'] },
    });
    return (
      <IssueAdmission
        value={value}
        fields={[{ alias: 'priority', field, required: true }]}
        onChange={(next) => {
          selected = next;
          setValue(next!);
        }}
      />
    );
  }
  render(
    <PresentationProvider>
      <Harness />
    </PresentationProvider>,
  );
  expect(selected).toBeUndefined();
  await userEvent.click(screen.getByRole('combobox', { name: 'Admission priority field' }));
  await userEvent.click(screen.getByRole('option', { name: 'Choose an option' }));
  await userEvent.click(screen.getByRole('combobox', { name: 'Admission priority field' }));
  await userEvent.click(screen.getByRole('option', { name: 'Priority · priority' }));
  expect(selected).toEqual({
    priority: { field: 'priority', values: { urgent: 100, routine: 0 } },
    risk: { field: 'priority', values: { urgent: 'high', routine: 'low' } },
    allowed: { priority: ['urgent'] },
  });
  expect(screen.queryByRole('alert')).toBeNull();
});

it('starts admission with Project priority order and matching risk levels without manual scores', async () => {
  const offered = factoryIssueFieldsFixture().issue_fields.fields;
  const priority = offered.find(({ source }) => source.kind === 'priority')!;
  const risk = {
    ...offered.find(({ source }) => source.kind === 'property')!,
    name: 'Release risk',
    source: { kind: 'property' as const, id: 'release_risk' },
    shape: { type: 'enum' as const, values: ['low', 'high'] },
  };
  let selected: IssueAdmissionPolicy | undefined;
  function Harness() {
    const [value, setValue] = useState<IssueAdmissionPolicy>();
    return (
      <IssueAdmission
        value={value}
        fields={[
          { alias: 'queue', field: priority, required: true },
          { alias: 'exposure', field: risk, required: true },
        ]}
        onChange={(next) => {
          selected = next;
          setValue(next);
        }}
      />
    );
  }
  render(
    <PresentationProvider>
      <Harness />
    </PresentationProvider>,
  );
  await userEvent.click(screen.getByRole('checkbox', { name: 'Map Issue fields to admission' }));
  expect(selected).toEqual({
    priority: { field: 'queue', values: { urgent: 100, routine: 0 } },
    risk: { field: 'exposure', values: { low: 'low', high: 'high' } },
    allowed: {},
  });
  expect(screen.queryByRole('spinbutton')).toBeNull();
  expect(
    screen.getByText(
      'All field values are allowed. Add a filter to restrict which Issues can start.',
    ),
  ).toBeTruthy();
  await userEvent.click(screen.getByText('Advanced admission settings'));
  expect(await screen.findByText('Admission risk: low')).toBeTruthy();
  expect(screen.getByText('Admission risk: high')).toBeTruthy();
});

it('adds and removes a field filter without rendering a checkbox for every choice', async () => {
  let selected: IssueAdmissionPolicy | undefined;
  const field = factoryIssueFieldsFixture().issue_fields.fields.find(
    ({ source }) => source.kind === 'priority',
  )!;
  function Harness() {
    const [value, setValue] = useState<IssueAdmissionPolicy>({
      priority: { field: 'priority', values: { urgent: 80, routine: 20 } },
      risk: { field: 'priority', values: { urgent: 'high', routine: 'low' } },
      allowed: {},
    });
    return (
      <IssueAdmission
        value={value}
        fields={[{ alias: 'priority', field, required: true }]}
        onChange={(next) => {
          selected = next;
          setValue(next!);
        }}
      />
    );
  }
  render(
    <PresentationProvider>
      <Harness />
    </PresentationProvider>,
  );
  expect(screen.getAllByRole('checkbox')).toHaveLength(1);
  await userEvent.click(screen.getByRole('combobox', { name: 'Add allowed value' }));
  await userEvent.click(screen.getByRole('option', { name: 'urgent' }));
  expect(selected?.allowed).toEqual({ priority: ['urgent'] });
  expect(screen.getByText('Only the selected values are allowed for this field.')).toBeTruthy();
  await userEvent.click(screen.getByRole('button', { name: 'Remove urgent from priority filter' }));
  expect(selected?.allowed).toEqual({});
  expect(
    screen.getByText(
      'All field values are allowed. Add a filter to restrict which Issues can start.',
    ),
  ).toBeTruthy();
});

it('keeps reviewed mappings and filters on reopen and uses Critical for an unfamiliar risk vocabulary', async () => {
  const fields = factoryIssueFieldsFixture()
    .issue_fields.fields.filter(
      ({ source }) =>
        source.kind === 'priority' || (source.kind === 'property' && source.id === 'impact'),
    )
    .map((field) => ({
      field,
      alias: field.source.kind === 'priority' ? 'priority' : 'impact',
      required: true,
    }));
  const reviewed: IssueAdmissionPolicy = {
    priority: { field: 'priority', values: { urgent: 87, routine: 9 } },
    risk: { field: 'impact', values: { major: 'high', minor: 'medium' } },
    allowed: { impact: ['major'] },
  };
  let selected: IssueAdmissionPolicy | undefined;
  render(
    <PresentationProvider>
      <IssueAdmission
        value={reviewed}
        fields={fields}
        onChange={(next) => {
          selected = next;
        }}
      />
    </PresentationProvider>,
  );
  expect(selected).toBeUndefined();
  await userEvent.click(screen.getByRole('combobox', { name: 'Admission priority field' }));
  await userEvent.click(screen.getByRole('option', { name: 'Priority · priority' }));
  expect(selected).toBeUndefined();
  await userEvent.click(screen.getByRole('combobox', { name: 'Admission risk field' }));
  await userEvent.click(screen.getByRole('option', { name: 'Project field: Impact · impact' }));
  expect(selected).toBeUndefined();
  await userEvent.click(screen.getByText('Advanced admission settings'));
  expect(
    (await screen.findByRole('spinbutton', { name: 'Scheduling priority: urgent' })).getAttribute(
      'value',
    ),
  ).toBe('87');
  cleanup();
  function Harness() {
    const [value, setValue] = useState<IssueAdmissionPolicy>();
    return (
      <IssueAdmission
        value={value}
        fields={fields}
        onChange={(next) => {
          selected = next;
          setValue(next);
        }}
      />
    );
  }
  render(
    <PresentationProvider>
      <Harness />
    </PresentationProvider>,
  );
  await userEvent.click(screen.getByRole('checkbox', { name: 'Map Issue fields to admission' }));
  // No arbitrary choice field is silently selected as risk.
  expect(selected?.risk).toEqual({ field: '', values: {} });
  await userEvent.click(screen.getByRole('combobox', { name: 'Admission risk field' }));
  await userEvent.click(screen.getByRole('option', { name: 'Project field: Impact · impact' }));
  expect(selected?.risk).toEqual({
    field: 'impact',
    values: { major: 'critical', minor: 'critical' },
  });
  expect(screen.getByText('major → Critical')).toBeTruthy();
});

it.each(['en', 'ru'] as const)(
  'edits reviewed admission with the keyboard and explains invalid scores (%s)',
  async (language) => {
    const user = userEvent.setup();
    const t = (key: Parameters<typeof translate>[1], values = {}) =>
      translate(language, key, values);
    const storage = {
      getItem: () => JSON.stringify({ ...DEFAULT_PREFERENCES, language }),
      setItem: () => {},
    };
    const offered = factoryIssueFieldsFixture().issue_fields.fields;
    const fields = offered
      .filter(
        ({ source }) =>
          source.kind === 'priority' || (source.kind === 'property' && source.id === 'impact'),
      )
      .map((field) => ({
        field,
        alias: field.source.kind === 'priority' ? 'priority' : 'impact',
        required: true,
      }));
    let selected: IssueAdmissionPolicy | undefined;
    function Harness() {
      const [value, setValue] = useState<IssueAdmissionPolicy | undefined>({
        priority: { field: 'priority', values: { urgent: 90 } },
        risk: { field: 'impact', values: { major: 'high' } },
        allowed: {},
      });
      return (
        <IssueAdmission
          value={value}
          fields={fields}
          onChange={(value) => {
            selected = value;
            setValue(value);
          }}
        />
      );
    }
    render(
      <PresentationProvider storage={storage}>
        <Harness />
      </PresentationProvider>,
    );
    await user.click(screen.getByText(t('factory.admissionAdvanced')));
    const score = await screen.findByRole('spinbutton', {
      name: t('factory.schedulingPriority', { choice: 'urgent' }),
    });
    await user.clear(score);
    await user.type(score, '101');
    expect(screen.getByRole('alert').textContent).toBe(t('factory.admissionInvalid'));
    await user.clear(score);
    await user.type(score, '80');
    expect(screen.queryByRole('alert')).toBeNull();
    const risk = screen.getByRole('combobox', {
      name: t('factory.admissionRisk', { choice: 'major' }),
    });
    risk.focus();
    await user.keyboard('{Enter}{Home}{ArrowDown}{Enter}');
    expect(selected).toEqual({
      priority: { field: 'priority', values: { urgent: 80 } },
      risk: { field: 'impact', values: { major: 'low' } },
      allowed: {},
    });
  },
);
