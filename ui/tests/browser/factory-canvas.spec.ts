import { translate, type MessageKey } from '../../src/app/presentation/messages';
import { expect, test, type Page } from '@playwright/test';
import type { components } from '../../.generated/api/schema';
import { factoryRoleFixture } from '../fixtures/factoryRoles';
import { authoredSchemaShape, configurationFixture } from '../fixtures/factory';
import { installOperatorFixture } from './operatorFixture';
import { factoryIssueFieldsFixture } from '../fixtures/factoryIssueFields';

async function openGraph(
  page: Page,
  options: {
    language?: 'en' | 'ru';
    executor?: boolean;
    issueSnapshot?: boolean;
    missingExecutors?: boolean;
  } = {},
) {
  await installOperatorFixture(page);
  const configuration = configurationFixture().configuration;
  const flow = structuredClone(configuration.flow);
  const root = flow.closure.definitions.find((item) => item.reference.id === flow.closure.root.id)!;
  const schema = flow.data_schemas[0]!.reference;
  root.entry = 'first';
  root.input_schema = null;
  root.nodes = ['first', 'second', 'third'].map((key) => ({
    key,
    kind: 'human_gate',
    required: true,
    subflow: null,
    input_schema: null,
    budget: root.execution.budget,
    permissions: root.execution.permissions,
    outcomes: [{ key: 'observed', kind: 'success', schema }],
  }));
  if (options.missingExecutors) {
    root.nodes[1]!.kind = 'reasoning';
    root.nodes[2]!.kind = 'build_command';
  }
  if (options.issueSnapshot) {
    const input = { identity: 'issue-input', version: '1', digest: 'a'.repeat(64) };
    flow.data_schemas.push({
      reference: input,
      shape: {
        type: 'object',
        fields: { component: { required: false, value: { type: 'enum', values: ['payments'] } } },
      },
    });
    flow.issue_snapshot = {
      version: 1,
      definition_version: 7,
      schema: input,
      fields: { component: { source: { kind: 'component' }, required: false } },
    };
    root.input_schema = schema;
    root.nodes[0]!.input_schema = schema;
    root.nodes[0]!.input_binding = {
      sources: { issue: { source: 'incoming', schema: input, path: '' } },
      mapping: {
        value: {
          mapping: 'if_present',
          path: '/issue/component',
          then: { mapping: 'constant', value: true },
          otherwise: { mapping: 'constant', value: false },
        },
      },
    };
  }
  if (options.executor) {
    const { profile, role, choice, capability } = factoryRoleFixture();
    const node = root.nodes[0]!;
    node.kind = 'reasoning';
    root.input_schema = schema;
    node.input_schema = schema;
    node.input_binding = {
      sources: { work: { source: 'work', path: '' } },
      mapping: { value: { mapping: 'constant', value: true } },
    };
    node.code = { kind: 'none' };
    node.profile_selection = {
      role: profile.role,
      candidates: {
        selected: {
          profile,
          build: {
            build_configuration: profile.definition.build_configuration,
            plugin: profile.definition.toolchain.plugin,
            tool: profile.definition.toolchain.executable,
            model_or_tool: profile.definition.toolchain.model,
            task_digest: 'd'.repeat(64),
            result_output: 'result.json',
            result_output_kind: 'report',
            result_outcome: 'observed',
          },
        },
      },
      policy: { mode: 'manual', candidate: 'selected' },
      failure: { kind: 'manual_selection' },
      selection_budget: {
        attempts: 0,
        elapsed_millis: 0,
        tokens: 0,
        cost_micro_units: 0,
        output_bytes: 0,
      },
    };
    const project = profile.reference.project_id;
    await page.route(
      `**/api/v1/projects/${project}/factory-role-profiles/${profile.reference.id}/versions/1`,
      (route) => route.fulfill({ json: profile }),
    );
    await page.route(
      `**/api/v1/projects/${project}/factory-roles/${role.reference.id}/versions/1`,
      (route) => route.fulfill({ json: role }),
    );
    await page.route(`**/api/v1/projects/${project}/factory-profile-capabilities`, (route) =>
      route.fulfill({ json: { items: [choice], total: 1, next_cursor: null } }),
    );
    await page.route(
      `**/api/v1/projects/${project}/factory-profile-capabilities/${choice.alias}`,
      (route) => route.fulfill({ json: capability }),
    );
  }
  root.context_projections = [];
  root.data_projections = [];
  root.terminals = [{ key: 'finished', schema }];
  root.transitions = [
    {
      predecessor: 'first',
      outcome: 'observed',
      target: { kind: 'node', key: 'second' },
      max_repeats: 0,
      exhausted_terminal: null,
    },
    {
      predecessor: 'second',
      outcome: 'observed',
      target: { kind: 'node', key: 'third' },
      max_repeats: 0,
      exhausted_terminal: null,
    },
    {
      predecessor: 'third',
      outcome: 'observed',
      target: { kind: 'terminal', key: 'finished' },
      max_repeats: 0,
      exhausted_terminal: null,
    },
  ];
  flow.closure.definitions = [root];
  const owner = configuration.reference.project_id;
  await page.route(`**/api/v1/projects/${owner}/flow-definitions*`, (route) =>
    route.fulfill({
      json: {
        items: [{ flow, project_id: owner, published_at_unix_ms: 1 }],
        total: 1,
        next_cursor: null,
      },
    }),
  );
  await page.route(`**/api/v1/flow-definitions/${flow.closure.root.id}/versions/*`, (route) =>
    route.fulfill({ json: { flow, project_id: owner, published_at_unix_ms: 1 } }),
  );
  await page.route(`**/api/v1/projects/${owner}/factory-authoring-capabilities`, (route) =>
    route.fulfill({
      json: {
        commands: [],
        human_gates: [],
        deterministic_gate: {
          policy: { identity: 'factory.declarative-gate', version: 'v1', digest: 'a'.repeat(64) },
          parameter_contract: 'declarative_gate_v1',
          max_parameter_bytes: 8192,
          resource_modes: ['none'],
        },
        build_resource_modes: ['repository'],
        source_free_incompatibility: 'executor_support_required',
      },
    }),
  );
  const validations: components['schemas']['CreateFactoryFlowDefinitionRequest'][] = [];
  const mutations: string[] = [];
  page.on('request', (request) => {
    if (request.method() !== 'GET' && !request.url().endsWith('/flow-definitions/validate'))
      mutations.push(request.url());
  });
  await page.route('**/api/v1/flow-definitions/validate', async (route) => {
    const body = route
      .request()
      .postDataJSON() as components['schemas']['CreateFactoryFlowDefinitionRequest'];
    validations.push(body);
    await route.fulfill({
      json: {
        closure: {
          root: flow.closure.root,
          definitions: [{ ...body.definition.root, reference: flow.closure.root }],
        },
        data_schemas: body.definition.data_schemas,
        limits: body.definition.limits,
        ...(body.definition.issue_snapshot
          ? { issue_snapshot: body.definition.issue_snapshot }
          : {}),
      },
    });
  });
  await page.goto(`/factory?project_id=${owner}`);
  if (options.language === 'ru') {
    await page.getByLabel('Operator menu').click();
    await page.getByRole('combobox', { name: 'Language', exact: true }).click();
    await page.getByRole('option', { name: 'Russian', exact: true }).click();
    await page.keyboard.press('Escape');
  }
  await page
    .getByRole('button', {
      name: 'first · v1',
    })
    .click();
  await page
    .getByRole('button', {
      name: options.language === 'ru' ? 'Редактировать черновик Flow' : 'Edit Flow draft',
    })
    .click();
  await expect(
    page.getByRole('region', { name: options.language === 'ru' ? 'Граф шагов' : 'Step graph' }),
  ).toBeVisible();
  return { validations, mutations };
}

for (const language of ['en', 'ru'] as const) {
  test(`${language}: validation blockers select and focus an unconfigured step while connecting`, async ({
    page,
  }) => {
    const { mutations } = await openGraph(page, { language, missingExecutors: true });
    const t = (key: MessageKey) => translate(language, key);
    const graph = page.getByRole('region', { name: t('factory.stepGraph'), exact: true });
    await graph
      .getByRole('button', {
        name: translate(language, 'factory.connectGraphStep', { name: 'first' }),
        exact: true,
      })
      .click();
    for (const [number, name, group] of [
      [2, 'second', 'factory.executor'],
      [3, 'third', 'factory.commandStep'],
    ] as const) {
      await page
        .getByRole('button', {
          name: translate(language, 'factory.stepFieldLabel', {
            number,
            field: t('factory.executor'),
          }),
          exact: true,
        })
        .click();
      await expect(
        page.getByRole('textbox', { name: t('factory.nodeName'), exact: true }),
      ).toHaveValue(name);
      await expect(
        graph.getByRole('button', {
          name: translate(language, 'factory.editGraphStep', { name }),
          exact: true,
        }),
      ).toHaveAttribute('aria-pressed', 'true');
      await expect(page.getByRole('group', { name: t(group), exact: true })).toBeFocused();
    }
    await expect(
      graph
        .getByRole('group', { name: t('factory.newGraphRoute'), exact: true })
        .getByRole('combobox', { name: t('factory.target'), exact: true }),
    ).toHaveText(t('factory.chooseInput'));
    expect(mutations).toEqual([]);
  });

  test(`${language}: explains admission defaults and edits compact filters on a narrow screen`, async ({
    page,
  }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await openGraph(page, { language });
    const capabilities = factoryIssueFieldsFixture();
    const risk = capabilities.issue_fields.fields.find(
      ({ source }) => source.kind === 'property' && source.id === 'impact',
    )!;
    risk.name = 'Release exposure';
    risk.shape = { type: 'enum', values: ['low', 'high'] };
    await page.route('**/api/v1/projects/*/factory-authoring-capabilities', (route) =>
      route.fulfill({ json: capabilities }),
    );
    const t = (key: MessageKey) => translate(language, key);
    await page
      .getByRole('button', { name: t('factory.configureIssueSnapshot'), exact: true })
      .click();
    for (const name of [
      t('issues.priority'),
      translate(language, 'factory.issuePropertyField', { name: 'Release exposure' }),
    ]) {
      await page.getByRole('checkbox', { name, exact: true }).check();
      await page
        .getByRole('checkbox', {
          name: translate(language, 'factory.requiredIssueField', { name }),
          exact: true,
        })
        .check();
    }
    const admission = page.getByRole('group', {
      name: t('factory.snapshotAdmission'),
      exact: true,
    });
    await admission
      .getByRole('checkbox', { name: t('factory.enableSnapshotAdmission'), exact: true })
      .check();
    await expect(admission.getByRole('spinbutton')).toHaveCount(0);
    await expect(admission.getByRole('checkbox')).toHaveCount(1);
    await expect(
      admission.getByText(
        translate(language, 'factory.admissionRiskSummary', {
          choice: 'low',
          risk: t('triageResult.value.low'),
        }),
        { exact: true },
      ),
    ).toBeVisible();
    await admission
      .getByRole('combobox', { name: t('factory.admissionFilterField'), exact: true })
      .click();
    await page
      .getByRole('option', {
        name: translate(language, 'factory.issuePropertyField', { name: 'Release exposure' }),
        exact: true,
      })
      .click();
    await admission
      .getByRole('combobox', { name: t('factory.admissionAddValue'), exact: true })
      .click();
    await page.getByRole('option', { name: 'low', exact: true }).click();
    await expect(
      admission.getByText(t('factory.admissionFilterHelp'), { exact: true }),
    ).toBeVisible();
    const advanced = admission.locator('summary');
    await advanced.focus();
    await page.keyboard.press('Enter');
    await expect(
      admission.getByText(translate(language, 'factory.admissionRisk', { choice: 'high' }), {
        exact: true,
      }),
    ).toBeVisible();
    await expect(
      admission.getByRole('spinbutton', {
        name: translate(language, 'factory.schedulingPriority', { choice: 'urgent' }),
        exact: true,
      }),
    ).toHaveValue('100');
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth),
    ).toBe(true);
  });

  test(`${language}: preserves a renamed snapshot consumer after reopening stale settings`, async ({
    page,
  }) => {
    await page.setViewportSize({ width: 390, height: 900 });
    const { validations } = await openGraph(page, { language });
    const t = (key: MessageKey) => translate(language, key);
    await page.route('**/api/v1/projects/*/factory-authoring-capabilities', (route) =>
      route.fulfill({ json: factoryIssueFieldsFixture() }),
    );
    let sequence = 0;
    await page.route('**/api/v1/flow-data-schemas/validate', async (route) => {
      const body: components['schemas']['ValidateFactoryFlowDataSchemaRequest'] = route
        .request()
        .postDataJSON();
      await route.fulfill({
        json: {
          reference: {
            identity: body.identity,
            version: body.version,
            digest: (++sequence).toString().repeat(64),
          },
          shape: authoredSchemaShape(body),
        },
      });
    });
    const configure = page.getByRole('button', {
      name: t('factory.configureIssueSnapshot'),
      exact: true,
    });
    await configure.click();
    await page.getByRole('checkbox', { name: t('classification.component'), exact: true }).check();
    await page
      .getByRole('checkbox', { name: `first: ${t('classification.component')}`, exact: true })
      .check();
    await page.getByRole('button', { name: t('factory.useIssueSnapshot'), exact: true }).click();
    await expect(
      page.getByRole('button', { name: t('factory.removeIssueSnapshot'), exact: true }),
    ).toBeVisible();
    await configure.click();
    await page.getByRole('textbox', { name: t('factory.nodeName'), exact: true }).fill('renamed');
    await expect(
      page.getByRole('button', { name: t('factory.useIssueSnapshot'), exact: true }),
    ).toBeDisabled();
    await expect(
      page.getByRole('alert').filter({ hasText: t('factory.snapshotDraftChanged') }),
    ).toBeVisible();
    await page.getByRole('button', { name: t('projectDocument.cancel'), exact: true }).focus();
    await page.keyboard.press('Enter');
    await configure.click();
    await expect(
      page.getByRole('checkbox', {
        name: `renamed: ${t('classification.component')}`,
        exact: true,
      }),
    ).toBeChecked();
    await page.getByRole('button', { name: t('factory.useIssueSnapshot'), exact: true }).click();
    await page.getByRole('button', { name: t('factory.validateDraft'), exact: true }).click();
    await expect.poll(() => validations.length).toBe(1);
    const draft = validations[0]!.definition;
    const node = draft.root.nodes.find((node) => node.key === 'renamed')!;
    expect(node.input_schema).toEqual(draft.issue_snapshot!.schema);
    expect(node.input_binding).toEqual({
      sources: { issue: { source: 'incoming', schema: draft.issue_snapshot!.schema, path: '' } },
      mapping: { value: { mapping: 'pointer', path: '/issue' } },
    });
    expect(draft.root.entry).toBe('renamed');
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth),
    ).toBe(true);
  });

  test(`${language}: reconciles a retired snapshot field explicitly with the keyboard`, async ({
    page,
  }) => {
    await page.setViewportSize({ width: 390, height: 900 });
    const { validations } = await openGraph(page, { language });
    const t = (key: MessageKey) => translate(language, key);
    let capabilities = factoryIssueFieldsFixture();
    await page.route('**/api/v1/projects/*/factory-authoring-capabilities', (route) =>
      route.fulfill({ json: capabilities }),
    );
    let sequence = 0;
    await page.route('**/api/v1/flow-data-schemas/validate', async (route) => {
      const body: components['schemas']['ValidateFactoryFlowDataSchemaRequest'] = route
        .request()
        .postDataJSON();
      await route.fulfill({
        json: {
          reference: {
            identity: body.identity,
            version: body.version,
            digest: (++sequence).toString().repeat(64),
          },
          shape: authoredSchemaShape(body),
        },
      });
    });
    const configure = page.getByRole('button', {
      name: t('factory.configureIssueSnapshot'),
      exact: true,
    });
    await configure.click();
    await page.getByRole('checkbox', { name: t('classification.component'), exact: true }).check();
    const environment = translate(language, 'factory.issuePropertyField', { name: 'Environment' });
    await page.getByRole('checkbox', { name: environment, exact: true }).check();
    await page
      .getByRole('checkbox', { name: `first: ${t('classification.component')}`, exact: true })
      .check();
    await page.getByRole('checkbox', { name: `first: ${environment}`, exact: true }).check();
    await page.getByRole('button', { name: t('factory.useIssueSnapshot'), exact: true }).click();
    await expect(
      page.getByRole('button', { name: t('factory.removeIssueSnapshot'), exact: true }),
    ).toBeVisible();
    capabilities = {
      ...capabilities,
      issue_fields: {
        ...capabilities.issue_fields,
        definition_version: 8,
        classification: { ...capabilities.issue_fields.classification, definition_version: 8 },
        fields: capabilities.issue_fields.fields.filter(
          (field) => !(field.source.kind === 'property' && field.source.id === 'environment'),
        ),
      },
    };
    await configure.click();
    await expect(
      page.getByRole('alert').filter({
        hasText: translate(language, 'factory.unavailableSnapshotField', {
          alias: 'environment',
        }),
      }),
    ).toBeVisible();
    await expect(
      page.getByRole('button', { name: t('factory.useIssueSnapshot'), exact: true }),
    ).toBeDisabled();
    await page
      .getByRole('button', {
        name: translate(language, 'factory.removeUnavailableSnapshotField', {
          alias: 'environment',
        }),
        exact: true,
      })
      .focus();
    await page.keyboard.press('Enter');
    await page.getByRole('button', { name: t('factory.useIssueSnapshot'), exact: true }).click();
    await page.getByRole('button', { name: t('factory.validateDraft'), exact: true }).click();
    await expect.poll(() => validations.length).toBe(1);
    expect(validations[0]!.definition.issue_snapshot).toMatchObject({
      definition_version: 8,
      fields: { component: { source: { kind: 'component' }, required: false } },
    });
    expect(validations[0]!.definition.issue_snapshot!.fields).not.toHaveProperty('environment');
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth),
    ).toBe(true);
  });

  test(`${language}: preserves a published snapshot and reviews its presence-only dependency`, async ({
    page,
  }) => {
    await page.setViewportSize({ width: 390, height: 900 });
    const { validations } = await openGraph(page, { language, issueSnapshot: true });
    const t = (key: MessageKey) => translate(language, key);
    await expect(
      page.getByRole('button', { name: t('factory.removeIssueSnapshot'), exact: true }),
    ).toBeVisible();
    await page.getByRole('button', { name: t('factory.validateDraft'), exact: true }).click();
    await expect.poll(() => validations.length).toBe(1);
    expect(validations[0]!.definition.issue_snapshot).toBeDefined();
    await page.getByRole('button', { name: t('factory.reviewPublication'), exact: true }).click();
    await expect(
      page
        .getByRole('dialog')
        .getByText(
          `first · ${translate(language, 'factory.snapshotPresenceChecks', { fields: '/component' })}`,
          { exact: true },
        ),
    ).toBeVisible();
  });

  test(`${language}: authors bounded Issue snapshot projections with the keyboard on a narrow layout`, async ({
    page,
  }, info) => {
    await page.setViewportSize({ width: 390, height: 900 });
    const { validations } = await openGraph(page, { language });
    const t = (key: MessageKey) => translate(language, key);
    await page.route('**/api/v1/projects/*/factory-authoring-capabilities', (route) =>
      route.fulfill({ json: factoryIssueFieldsFixture() }),
    );
    let sequence = 0;
    await page.route('**/api/v1/flow-data-schemas/validate', async (route) => {
      const body: components['schemas']['ValidateFactoryFlowDataSchemaRequest'] = route
        .request()
        .postDataJSON();
      await route.fulfill({
        json: {
          reference: {
            identity: body.identity,
            version: body.version,
            digest: (++sequence).toString().repeat(64),
          },
          shape: authoredSchemaShape(body),
        },
      });
    });
    const configure = page.getByRole('button', {
      name: t('factory.configureIssueSnapshot'),
      exact: true,
    });
    await configure.focus();
    await page.keyboard.press('Enter');
    const component = page.getByRole('checkbox', {
      name: t('classification.component'),
      exact: true,
    });
    await component.focus();
    await page.keyboard.press('Space');
    const required = page.getByRole('checkbox', {
      name: translate(language, 'factory.requiredIssueField', {
        name: t('classification.component'),
      }),
      exact: true,
    });
    await required.focus();
    await page.keyboard.press('Space');
    await page
      .getByRole('checkbox', { name: t('factory.includeIssueMaterials'), exact: true })
      .check();
    await page
      .getByRole('spinbutton', { name: t('factory.maximumMaterialEntries'), exact: true })
      .fill('2');
    await page
      .getByRole('spinbutton', { name: t('factory.maximumMaterialBytes'), exact: true })
      .fill('2048');
    await page.getByRole('button', { name: t('factory.addEvidence'), exact: true }).click();
    await page
      .getByRole('textbox', { name: t('factory.evidenceAlias'), exact: true })
      .fill('proofs');
    await page
      .getByRole('spinbutton', { name: t('factory.evidenceMaximum'), exact: true })
      .fill('2');
    await page
      .getByRole('checkbox', { name: t('factory.requireObservation'), exact: true })
      .check();
    await expect(
      page.getByRole('button', { name: t('factory.useIssueSnapshot'), exact: true }),
    ).toBeDisabled();
    for (const [key, identity, digest] of [
      ['factory.evidenceEnvironment', 'staging', 'd'.repeat(64)],
      ['factory.evidenceCriterion', 'component-check', 'c'.repeat(64)],
    ] as const) {
      const group = page.getByRole('group', { name: t(key), exact: true });
      await group
        .getByRole('textbox', { name: t('factory.referenceIdentity'), exact: true })
        .fill(identity);
      await group
        .getByRole('textbox', { name: t('factory.referenceVersion'), exact: true })
        .fill('v1');
      await group
        .getByRole('textbox', { name: t('factory.referenceDigest'), exact: true })
        .fill(digest);
    }
    for (const name of [
      `first: ${translate(language, 'factory.evidenceProjection', { alias: 'proofs' })}`,
      `first: ${t('classification.component')}`,
      `first: ${t('factory.issueMaterials')}`,
      `second: ${t('classification.component')}`,
    ])
      await page.getByRole('checkbox', { name, exact: true }).check();
    await page.screenshot({ path: info.outputPath('issue-snapshot.png'), fullPage: true });
    await page.getByRole('button', { name: t('factory.useIssueSnapshot'), exact: true }).click();
    await expect(
      page.getByRole('button', { name: t('factory.removeIssueSnapshot'), exact: true }),
    ).toBeVisible();
    await configure.click();
    await expect(
      page.getByRole('spinbutton', { name: t('factory.evidenceMaximum'), exact: true }),
    ).toHaveValue('2');
    await expect(
      page.getByRole('checkbox', {
        name: `first: ${translate(language, 'factory.evidenceProjection', { alias: 'proofs' })}`,
        exact: true,
      }),
    ).toBeChecked();
    await expect(
      page.getByRole('checkbox', { name: t('factory.requireObservation'), exact: true }),
    ).toBeChecked();
    await page.getByRole('button', { name: t('factory.useIssueSnapshot'), exact: true }).click();
    await page.getByRole('button', { name: t('factory.validateDraft'), exact: true }).click();
    await expect.poll(() => validations.length).toBe(1);
    const definition = validations[0]!.definition;
    expect(definition.accepted_predecessor).toBeUndefined();
    expect(definition.issue_snapshot).toMatchObject({
      definition_version: 7,
      fields: { component: { source: { kind: 'component' }, required: true } },
      evidence: {
        proofs: {
          field: 'component',
          required: true,
          maximum: 2,
          observation: {
            environment: { identity: 'staging', version: 'v1', digest: 'd'.repeat(64) },
            criterion: { identity: 'component-check', version: 'v1', digest: 'c'.repeat(64) },
            finding: 'matched',
          },
        },
      },
      materials: { materials: { source: { kind: 'selected', max_entries: 2 }, max_bytes: 2048 } },
    });
    expect(definition.root.nodes[1]?.input_binding?.mapping.value).toEqual({
      mapping: 'object',
      fields: { component: { mapping: 'pointer', path: '/issue/component' } },
    });
    expect(definition.root.nodes[2]?.input_binding ?? null).toBeNull();
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth),
    ).toBe(true);
  });
}

for (const language of ['en', 'ru'] as const) {
  for (const width of [390, 1280]) {
    test(`${language}: keeps both step actions inside their card at ${width}px with long names`, async ({
      page,
    }, info) => {
      await page.setViewportSize({ width, height: 900 });
      const { mutations } = await openGraph(page, { language });
      const t = (key: MessageKey) => translate(language, key);
      await page
        .getByRole('textbox', { name: t('factory.nodeName'), exact: true })
        .fill('project_check');
      const graph = page.getByRole('region', { name: t('factory.stepGraph'), exact: true });
      await graph.getByRole('button', { name: t('workflow.fitGraph'), exact: true }).click();
      await graph
        .getByRole('button', {
          name: translate(language, 'factory.editGraphStep', { name: 'second' }),
          exact: true,
        })
        .click();
      await page
        .getByRole('textbox', { name: t('factory.nodeName'), exact: true })
        .fill('systems_analysis_with_a_long_explicit_step_name');
      for (const card of await graph.getByRole('article').all()) {
        const owner = (await card.boundingBox())!;
        const buttons = await card.getByRole('button').all();
        expect(buttons).toHaveLength(2);
        for (const button of buttons) {
          const box = (await button.boundingBox())!;
          expect(box.x).toBeGreaterThan(owner.x);
          expect(box.y).toBeGreaterThan(owner.y);
          expect(box.x + box.width).toBeLessThan(owner.x + owner.width);
          expect(box.y + box.height).toBeLessThan(owner.y + owner.height);
        }
      }
      const scale = (await graph
        .getByLabel(t('workflow.zoomLevel'), { exact: true })
        .boundingBox())!;
      expect(scale.height).toBeGreaterThanOrEqual(32);
      if (width === 1280) {
        const zoom = (await graph
          .getByRole('button', { name: t('workflow.zoomOut'), exact: true })
          .boundingBox())!;
        expect(Math.abs(scale.y + scale.height / 2 - zoom.y - zoom.height / 2)).toBeLessThanOrEqual(
          1,
        );
      }
      await graph.getByRole('button', { name: t('workflow.fitGraph'), exact: true }).click();
      expect(
        await page.evaluate(() => document.documentElement.scrollWidth - innerWidth),
      ).toBeLessThanOrEqual(1);
      expect(mutations).toEqual([]);
      await graph.screenshot({ path: info.outputPath('contained-step-actions.png') });
    });
  }
}

test('moves a step with pointer and keyboard while preserving the exact validated Flow and browser storage', async ({
  page,
}) => {
  const { validations, mutations } = await openGraph(page);
  await page.getByRole('button', { name: 'Validate draft', exact: true }).click();
  await expect.poll(() => validations.length).toBe(1);
  const graph = page.getByRole('region', { name: 'Step graph' });
  const step = graph.getByRole('button', { name: 'Edit step: first', exact: true });
  await step.scrollIntoViewIfNeeded();
  const before = (await step.boundingBox())!;
  await page.mouse.move(before.x + before.width / 2, before.y + before.height / 2);
  await page.mouse.down();
  await page.mouse.move(before.x + before.width / 2 + 48, before.y + before.height / 2 + 24, {
    steps: 8,
  });
  await page.mouse.up();
  await expect.poll(async () => (await step.boundingBox())!.x).toBeCloseTo(before.x + 48, 0);
  await step.focus();
  const keyboardStart = (await step.boundingBox())!;
  await step.press('Alt+ArrowRight');
  await expect.poll(async () => (await step.boundingBox())!.x).toBeCloseTo(keyboardStart.x + 16, 0);

  await page.getByRole('button', { name: 'Validate draft', exact: true }).click();
  await expect.poll(() => validations.length).toBe(2);
  expect(validations[1]).toEqual(validations[0]);
  expect(mutations).toEqual([]);
  const storage = await page.evaluate(
    () => `${JSON.stringify(localStorage)}${JSON.stringify(sessionStorage)}`,
  );
  expect(storage).not.toContain('first');
});

test('edits routes with the keyboard and fits every step on a narrow canvas without execution effects', async ({
  page,
}) => {
  const { validations, mutations } = await openGraph(page);
  const graph = page.getByRole('region', { name: 'Step graph' });
  await graph.getByRole('button', { name: 'Edit route: first → second (observed)' }).focus();
  await page.keyboard.press('Enter');
  await graph
    .getByRole('group', { name: 'Selected route' })
    .getByRole('button', { name: 'Remove transition' })
    .focus();
  await page.keyboard.press('Enter');
  await graph.getByRole('button', { name: 'Connect from first' }).focus();
  await page.keyboard.press('Enter');
  const route = graph.getByRole('group', { name: 'New route' });
  await route.getByRole('combobox', { name: 'Target' }).focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('option').first()).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('option', { name: 'Step · second' })).toBeFocused();
  await page.keyboard.press('Enter');
  await route.getByRole('button', { name: 'Add route' }).focus();
  await page.keyboard.press('Enter');
  await page.getByRole('button', { name: 'Validate draft', exact: true }).click();
  await expect.poll(() => validations.length).toBe(1);
  expect(validations[0]!.definition.root.transitions).toHaveLength(3);
  expect(validations[0]!.definition.root.transitions).toContainEqual({
    predecessor: 'first',
    outcome: 'observed',
    target: { kind: 'node', key: 'second' },
    max_repeats: 0,
    exhausted_terminal: null,
  });
  expect(validations[0]!.definition.root.data_projections).toEqual([]);
  expect(validations[0]!.definition.root.context_projections).toEqual([]);
  await page.setViewportSize({ width: 390, height: 844 });
  // The global reduced-motion rule sets transition-duration for every element.
  // Amplify that duration to detect accidental interpolation of the camera deterministically.
  await page.addStyleTag({
    content: '[aria-label="Flow graph"] * { transition-duration: 1s !important; }',
  });
  await graph.getByRole('button', { name: 'Fit graph' }).click();
  const canvas = graph.getByRole('region', { name: 'Flow graph' });
  const visible = (await canvas.boundingBox())!;
  for (const card of await graph.getByRole('article').all()) {
    const box = (await card.boundingBox())!;
    expect(box.x).toBeGreaterThan(visible.x);
    expect(box.x + box.width).toBeLessThan(visible.x + visible.width);
    expect(box.y).toBeGreaterThan(visible.y);
    expect(box.y + box.height).toBeLessThan(visible.y + visible.height);
  }
  expect(mutations).toEqual([]);
  await graph.screenshot({ path: '/tmp/octacity-section4-canvas-narrow.png' });
});

for (const language of ['en', 'ru'] as const)
  test(`keeps the ${language} step inspector and exact profile review usable at phone width`, async ({
    page,
  }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    const { mutations } = await openGraph(page, { language, executor: true });
    const ru = language === 'ru';
    const step = page.getByRole('group', { name: ru ? 'Шаг' : 'Step', exact: true });
    await expect(step).toBeVisible();
    const remove = step.getByRole('button', {
      name: ru ? 'Удалить шаг' : 'Remove step',
      exact: true,
    });
    const color = await remove.evaluate((element) =>
      getComputedStyle(element).color.match(/\d+/g)!.slice(0, 3).map(Number),
    );
    expect(color[0]!).toBeGreaterThan(color[1]!);
    expect(color[0]!).toBeGreaterThan(color[2]!);
    const task = step.getByRole('group', { name: ru ? 'Задание шага' : 'Step task', exact: true });
    await task
      .getByRole('button', { name: ru ? 'Добавить: инструкции задания' : 'Add task instructions' })
      .click();
    const text = task.getByRole('textbox', {
      name: ru ? 'Инструкции задания 1' : 'Task instructions 1',
    });
    await text.fill('Private step assignment');
    expect((await text.boundingBox())!.width).toBeGreaterThanOrEqual(210);
    const executor = step.getByRole('group', {
      name: ru ? 'Исполнитель' : 'Executor',
      exact: true,
    });
    await expect(executor.getByText('test.model', { exact: true })).toBeVisible();
    const link = executor.getByRole('link', {
      name: ru ? 'Посмотреть профиль · default · v1' : 'View profile · default · v1',
    });
    await link.focus();
    await page.keyboard.press('Enter');
    const view = executor.getByRole('region', {
      name: ru ? 'Профиль · default · v1' : 'Profile · default · v1',
    });
    await expect(view.getByText('Use selected skills.')).toBeVisible();
    await view.getByRole('button', { name: ru ? 'Вернуться к шагу' : 'Back to step' }).focus();
    await page.keyboard.press('Enter');
    await expect(text).toHaveValue('Private step assignment');
    await expect(link).toBeFocused();
    await expect(
      step.getByRole('group', {
        name: ru ? 'Инструменты и доступы' : 'Tools and access',
        exact: true,
      }),
    ).toBeVisible();
    const advanced = step.getByText(
      ru ? 'Расширенные привязки входных данных и Context' : 'Advanced input and Context mappings',
      { exact: true },
    );
    await expect(advanced).toBeVisible();
    await expect(
      step.getByRole('button', {
        name: ru ? 'Добавить источник' : 'Add input source',
        exact: true,
      }),
    ).toBeHidden();
    await page
      .getByRole('button', { name: ru ? 'Настройки Flow' : 'Flow settings', exact: true })
      .click();
    for (const name of ru
      ? ['Запуск и очередь', 'Лимиты выполнения', 'Доступы pipeline']
      : ['Start and queue', 'Execution limits', 'Pipeline access'])
      await expect(page.getByRole('group', { name, exact: true })).toBeVisible();
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth),
    ).toBeLessThanOrEqual(1);
    await task.scrollIntoViewIfNeeded();
    await page.screenshot({ path: `/tmp/octacity-section4-step-${language}.png` });
    await remove.scrollIntoViewIfNeeded();
    await page.screenshot({ path: `/tmp/octacity-step-actions-${language}.png` });
    expect(mutations).toEqual([]);
    expect(
      await page.evaluate(() => JSON.stringify(localStorage) + JSON.stringify(sessionStorage)),
    ).not.toContain('Private step assignment');
  });

for (const language of ['en', 'ru'] as const) {
  test(`authors and connects a step result in ${language} without technical schema setup`, async ({
    page,
  }, testInfo) => {
    const { validations } = await openGraph(page, { language });
    await page.setViewportSize({ width: 390, height: 844 });
    const t = (key: MessageKey) => translate(language, key);
    const advanced = page.getByText(t('factory.advancedContracts'), { exact: true }).first();
    const graph = page.getByRole('region', { name: t('factory.stepGraph'), exact: true });
    expect((await advanced.boundingBox())!.y).toBeGreaterThan((await graph.boundingBox())!.y);
    const normalized: components['schemas']['ValidateFactoryFlowDataSchemaRequest'][] = [];
    await page.route('**/api/v1/flow-data-schemas/validate', async (route) => {
      const body = route
        .request()
        .postDataJSON() as components['schemas']['ValidateFactoryFlowDataSchemaRequest'];
      normalized.push(body);
      await route.fulfill({
        json: {
          shape: authoredSchemaShape(body),
          reference: {
            identity: body.identity,
            version: body.version,
            digest: String(normalized.length).repeat(64),
          },
        },
      });
    });
    const step = page.getByRole('group', { name: t('factory.node'), exact: true });
    await expect(
      page.getByRole('textbox', { name: t('factory.schemaName'), exact: true }),
    ).toHaveCount(0);
    await step.getByRole('button', { name: t('factory.addResult'), exact: true }).click();
    await step.getByText(t('factory.resultDetails'), { exact: true }).last().click();
    const name = step.getByRole('textbox', { name: t('factory.resultName'), exact: true });
    await name.fill('assessment');
    expect((await name.boundingBox())!.width).toBeGreaterThanOrEqual(200);
    await expect(
      page.getByRole('button', { name: t('factory.validateDraft'), exact: true }),
    ).toBeDisabled();
    await step.getByText(t('factory.resultStructure'), { exact: true }).click();
    await step.getByRole('combobox', { name: t('factory.schemaType'), exact: true }).click();
    await page.getByRole('option', { name: t('factory.object'), exact: true }).click();
    for (const field of ['summary', 'private_notes']) {
      await step.getByRole('button', { name: t('factory.addField'), exact: true }).click();
      await step
        .getByRole('textbox', { name: t('factory.fieldName'), exact: true })
        .last()
        .fill(field);
    }
    await step.getByRole('button', { name: t('factory.saveResult'), exact: true }).click();
    await expect(step.getByRole('group', { name: 'assessment', exact: true })).toContainText(
      'summary',
    );
    await step
      .getByRole('group', { name: t('factory.expectedResult'), exact: true })
      .screenshot({ path: testInfo.outputPath('step-results.png') });
    await page
      .getByRole('button', {
        name: translate(language, 'factory.editGraphStep', { name: 'second' }),
        exact: true,
      })
      .press('Enter');
    const inputs = step.getByRole('group', { name: t('factory.acceptedResults'), exact: true });
    const resultField = inputs.getByRole('combobox', {
      name: t('factory.resultField'),
      exact: true,
    });
    const inputField = inputs.getByRole('combobox', {
      name: t('factory.stepInputField'),
      exact: true,
    });
    await expect(inputs.getByRole('combobox')).toHaveCount(1);
    await inputs.getByRole('combobox', { name: t('factory.resultFromStep'), exact: true }).click();
    await page.getByRole('option', { name: 'first', exact: true }).click();
    await expect(resultField).toHaveCount(0);
    await expect(inputField).toHaveCount(0);
    await inputs
      .getByRole('combobox', { name: t('factory.transitionOutcome'), exact: true })
      .click();
    await page.getByRole('option', { name: 'assessment', exact: true }).click();
    await expect(resultField).toBeVisible();
    await expect(inputField).toHaveCount(0);
    await inputs.getByRole('combobox', { name: t('factory.resultField'), exact: true }).click();
    await page.getByRole('option', { name: 'summary', exact: true }).click();
    await expect(inputField).toBeVisible();
    await inputs.screenshot({ path: testInfo.outputPath('progressive-result-fields.png') });
    await inputs
      .getByRole('combobox', { name: t('factory.transitionOutcome'), exact: true })
      .click();
    await page.getByRole('option', { name: t('factory.chooseInput'), exact: true }).click();
    await expect(resultField).toHaveCount(0);
    await expect(inputField).toHaveCount(0);
    await expect(
      inputs.getByRole('textbox', { name: t('factory.resultInputName'), exact: true }),
    ).toHaveCount(0);
    await inputs
      .getByRole('combobox', { name: t('factory.transitionOutcome'), exact: true })
      .click();
    await page.getByRole('option', { name: 'assessment', exact: true }).click();
    await resultField.click();
    await page.getByRole('option', { name: 'summary', exact: true }).click();
    await expect(
      inputs.getByRole('textbox', { name: t('factory.resultInputName'), exact: true }),
    ).toHaveValue('summary');
    await inputs.getByRole('button', { name: t('factory.useAcceptedField'), exact: true }).click();
    await expect(inputs.getByRole('listitem')).toContainText('summary ← first');
    await inputs.screenshot({ path: testInfo.outputPath('result-connection.png') });
    // A data connection grants no control route. Declare the new outcome's
    // route independently, as required by the server graph contract.
    await page.getByRole('button', { name: t('factory.addTransition'), exact: true }).click();
    const transition = page.getByRole('group', {
      name: translate(language, 'factory.transitionNumber', { number: 4 }),
      exact: true,
    });
    await transition
      .getByRole('combobox', { name: t('factory.transitionOutcome'), exact: true })
      .click();
    await page.getByRole('option', { name: 'assessment', exact: true }).click();
    await transition.getByRole('combobox', { name: t('factory.target'), exact: true }).click();
    await page
      .getByRole('option', {
        name: translate(language, 'factory.nodeTarget', { name: 'second' }),
        exact: true,
      })
      .click();
    await page.getByRole('button', { name: t('factory.validateDraft'), exact: true }).click();
    await expect.poll(() => validations.length).toBe(1);
    const node = validations[0]!.definition.root.nodes.find((item) => item.key === 'second')!;
    expect(node.input_binding?.sources).toEqual({
      accepted_0: {
        source: 'record',
        node: 'first',
        outcome: 'assessment',
        view: 'payload',
        path: '/summary',
      },
    });
    expect(authoredSchemaShape(normalized[1])).toEqual({
      type: 'object',
      fields: { summary: { required: true, value: { type: 'boolean' } } },
    });
    expect(node.context_binding ?? null).toBeNull();
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth),
    ).toBe(true);
  });
}

for (const language of ['en', 'ru'] as const) {
  test(`${language}: fills Issue fields with the keyboard and retains the form through step and outcome renames`, async ({
    page,
  }, testInfo) => {
    const { validations } = await openGraph(page, { language, executor: true });
    await page.setViewportSize({ width: 390, height: 844 });
    const t = (key: MessageKey) => translate(language, key);
    const capabilities = factoryIssueFieldsFixture();
    await page.route('**/api/v1/projects/*/factory-authoring-capabilities', (route) =>
      route.fulfill({ json: capabilities }),
    );
    const requests: components['schemas']['ValidateFactoryFlowDataSchemaRequest'][] = [];
    await page.route('**/api/v1/flow-data-schemas/validate', async (route) => {
      const body = route
        .request()
        .postDataJSON() as components['schemas']['ValidateFactoryFlowDataSchemaRequest'];
      requests.push(body);
      expect(body).toHaveProperty('issue_fields');
      expect(body).not.toHaveProperty('shape');
      await route.fulfill({
        json: {
          reference: { identity: body.identity, version: body.version, digest: 'e'.repeat(64) },
          shape: {
            type: 'object',
            fields: {
              size: {
                required: true,
                value: { type: 'enum', values: ['small', 'medium', 'large'] },
              },
              'property.impact': {
                required: false,
                value: { type: 'enum', values: ['major', 'minor'] },
              },
            },
          },
        },
      });
    });
    const step = page.getByRole('group', { name: t('factory.node'), exact: true });
    await step.getByRole('button', { name: t('factory.editResult'), exact: true }).press('Enter');
    const toggle = step.getByRole('checkbox', { name: t('factory.fillIssueFields'), exact: true });
    await expect(toggle).not.toBeChecked();
    await toggle.press('Space');
    await step
      .getByRole('checkbox', { name: t('classification.size'), exact: true })
      .press('Space');
    const impact = translate(language, 'factory.issuePropertyField', { name: 'Impact' });
    await step.getByRole('checkbox', { name: impact, exact: true }).press('Space');
    await step
      .getByRole('checkbox', {
        name: translate(language, 'factory.requiredIssueField', { name: impact }),
        exact: true,
      })
      .press('Space');
    await step.screenshot({ path: testInfo.outputPath('fill-issue-fields.png') });
    await step
      .getByRole('textbox', { name: t('factory.nodeName'), exact: true })
      .fill('renamed_analysis');
    await step.getByText(t('factory.resultDetails'), { exact: true }).click();
    await step
      .getByRole('textbox', { name: t('factory.resultName'), exact: true })
      .fill('classified');
    await step.getByRole('button', { name: t('factory.saveResult'), exact: true }).press('Enter');
    await expect(
      step.getByRole('button', { name: t('factory.editResult'), exact: true }),
    ).toBeEnabled();
    await page
      .getByRole('button', {
        name: translate(language, 'factory.editGraphStep', { name: 'second' }),
        exact: true,
      })
      .press('Enter');
    await page
      .getByRole('button', {
        name: translate(language, 'factory.editGraphStep', { name: 'renamed_analysis' }),
        exact: true,
      })
      .press('Enter');
    await step.getByRole('button', { name: t('factory.editResult'), exact: true }).press('Enter');
    await expect(step.getByRole('checkbox', { name: impact, exact: true })).toBeChecked();
    await expect(
      step.getByRole('checkbox', {
        name: translate(language, 'factory.requiredIssueField', { name: impact }),
        exact: true,
      }),
    ).not.toBeChecked();
    await step.getByRole('button', { name: t('factory.saveResult'), exact: true }).press('Enter');
    await page
      .getByRole('button', { name: t('factory.reviewRequiredAccess'), exact: true })
      .click();
    await page
      .getByRole('dialog')
      .getByRole('button', { name: t('factory.applyToDraft'), exact: true })
      .click();
    await page.getByRole('button', { name: t('factory.validateDraft'), exact: true }).click();
    await expect.poll(() => validations.length).toBe(1);
    const first = validations[0]!.definition.root.nodes.find(
      (node) => node.key === 'renamed_analysis',
    )!;
    expect(first.outcomes[0]!.issue_fields?.form.fields).toEqual([
      { field: { kind: 'size' }, required: true },
      { field: { kind: 'property', id: 'impact' }, required: false },
    ]);
    expect(first.profile_selection!.candidates.selected!.build.result_outcome).toBe('classified');
    expect(validations[0]!.definition.root.transitions[0]).toMatchObject({
      predecessor: 'renamed_analysis',
      outcome: 'classified',
    });
    expect(requests).toHaveLength(1);
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth),
    ).toBe(true);
  });
}
