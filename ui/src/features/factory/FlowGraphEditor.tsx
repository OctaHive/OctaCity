import { resolveDraftBindings } from './draftBindings';
import { publishCandidateAction } from './PublicationStep';
import { StepResults, type ResultDraft } from './StepResults';
import { FACTORY_AUTHORING_SCHEMAS } from '../../../.generated/api/factory-authoring';
import { FlowCodeSources, type CodeResourceServices } from './FlowCodeSources';
import { StepTask } from './StepTask';
import { StepVerification } from './StepVerification';
import { InstalledVerificationLaunch } from './VerificationLaunch';
import { StepCode } from './StepCode';
import { emptyFactoryPermissions } from './emptyFlowDraft';
import { factoryFieldId } from './fieldFocus';
import { FlowCanvas } from './FlowCanvas';
import { useDraftRowKeys } from '../../shared/useDraftRowKeys';
import type { components } from '../../../.generated/api/schema';
import { useEffect, useRef, useState } from 'react';
import { usePresentation } from '../../app/presentation/PresentationProvider';
import { SelectMenu } from '../../shared/SelectMenu';
import type { MessageKey } from '../../app/presentation/messages';
import styles from './Factory.module.css';
import type { RoleServices } from './StageProfiles';
import { FlowPrimitives, type FlowAuthoringServices, type PrimitiveDraft } from './FlowPrimitives';
import { StepExecutor } from './StepExecutor';
import { StepCapture } from './StepCapture';
import { ExecutionProfiles } from './ExecutionProfiles';
import { FlowSettings } from './FlowSettings';
import { FlowBindings } from './FlowBindings';
import type { FlowIssueServices } from './FlowIssueStatus';
import type { FlowSourceServices } from './FlowSourceUpdate';
import { FlowProjections } from './FlowProjections';
import { FlowTransitions } from './FlowTransitions';
import { PermissionEditor } from './ResourceEditors';
import { AccessRequirements, PublicationAccessRequirements } from './AccessRequirements';
import { BudgetSettings } from './BudgetSettings';
import { profileBudget, flowBudget, flatGraphLimits } from './flowRequirements';
import { FlowDocuments, type FlowDocumentServices } from './FlowDocuments';
import { FlowProcess } from './FlowProcess';
import { FlowIssueSnapshot } from './FlowIssueSnapshot';
import { registerFlowSchemas } from './flowSchemas';

type Draft = components['schemas']['FactoryFlowDefinitionDraft'];
type NodePatch = Partial<components['schemas']['FactoryFlowNodeDefinition']>;
interface Props {
  onStepEditingChange?: ((editing: boolean) => void) | undefined;
  codeResources?: CodeResourceServices | undefined;
  authoring?: FlowAuthoringServices | undefined;
  value: Draft;
  choices: readonly components['schemas']['FactoryConfigurationChoiceResource'][];
  subflows: readonly components['schemas']['FactoryFlowDefinitionDetails'][];
  onChange: (value: Draft) => void;
  sources?: FlowSourceServices;
  roles?: RoleServices | undefined;
  documents?: FlowDocumentServices | undefined;
  onProcessEditingChange?: ((editing: boolean) => void) | undefined;
  issueStatus?: FlowIssueServices | undefined;
}

const NODE_KINDS = {
  build_command: 'factory.kind.build_command',
  reasoning: 'factory.kind.reasoning',
  decision_signal: 'factory.kind.decision_signal',
  deterministic_gate: 'factory.kind.deterministic_gate',
  fan_out: 'factory.kind.fan_out',
  join: 'factory.kind.join',
  human_gate: 'factory.kind.human_gate',
  trusted_action: 'factory.kind.trusted_action',
  subflow_call: 'factory.kind.subflow_call',
} satisfies Record<components['schemas']['FactoryFlowNodeKind'], MessageKey>;

/** A component-memory draft over the closed technical grammar; names have no special meaning. */
export function FlowGraphEditor({
  value,
  codeResources,
  authoring,
  onChange: commitDraft,
  choices,
  subflows,
  sources,
  issueStatus,
  roles,
  documents,
  onProcessEditingChange,
  onStepEditingChange,
}: Props) {
  const { t } = usePresentation();
  const [selected, setSelected] = useState(() =>
    Math.max(
      0,
      value.root.nodes.findIndex((node) => node.key === value.root.entry),
    ),
  );
  const nodeKeys = useDraftRowKeys(value.root.nodes);
  const [initialNodeKeys] = useState(() => new Set(nodeKeys));
  const [newFlow] = useState(value.root.nodes.length === 0);
  const [automaticBounds, setAutomaticBounds] = useState(newFlow);
  const [budgetCalculation, setBudgetCalculation] = useState({ run: newFlow, admission: newFlow });
  const [stepBudgetCalculation, setStepBudgetCalculation] = useState<Record<string, boolean>>({});
  const onChange = (next: Draft, calculateBounds = automaticBounds) => {
    next = resolveDraftBindings(value, next);
    const priorInput =
      value.root.nodes.find((node) => node.key === value.root.entry)?.input_schema ?? null;
    const entry = next.root.nodes.find((node) => node.key === next.root.entry);
    // Preserve a deliberately separate manual edit. Otherwise the root follows
    // its entry contract, as required by the existing server graph validator.
    if (
      entry &&
      sameInputSchema(next.root.input_schema, value.root.input_schema) &&
      sameInputSchema(priorInput, value.root.input_schema)
    )
      next = { ...next, root: { ...next.root, input_schema: entry.input_schema } };
    const budget = budgetCalculation.run ? flowBudget(next.root) : null;
    if (budget)
      next = { ...next, root: { ...next.root, execution: { ...next.root.execution, budget } } };
    if (budgetCalculation.admission)
      next = { ...next, limits: { ...next.limits, budget: next.root.execution.budget } };
    const bounds = flatGraphLimits(next.root);
    if (calculateBounds && bounds) next = { ...next, limits: { ...next.limits, ...bounds } };
    if (!bounds) {
      if (automaticBounds) setAutomaticBounds(false);
      if (budgetCalculation.run) setBudgetCalculation((current) => ({ ...current, run: false }));
    }
    const replaced = value.root.nodes.flatMap((previous) => {
      const current = next.root.nodes.find((node) => node.key === previous.key);
      return previous.input_schema &&
        !sameInputSchema(previous.input_schema, current?.input_schema ?? null)
        ? [previous.input_schema]
        : [];
    });
    commitDraft(registerFlowSchemas(next, [], replaced, subflows));
  };
  const [stepDrafts, setStepDrafts] = useState<Record<string, PrimitiveDraft>>({});
  const [inputPending, setInputPending] = useState(false);
  const [snapshotEditing, setSnapshotEditing] = useState(false);
  const [verificationPending, setVerificationPending] = useState(false);
  const [resultDrafts, setResultDrafts] = useState<Record<string, ResultDraft>>({});
  const isEditing =
    inputPending ||
    snapshotEditing ||
    verificationPending ||
    nodeKeys.some((key) => !!stepDrafts[key] || !!resultDrafts[key]);
  useEffect(() => {
    onStepEditingChange?.(isEditing);
  }, [isEditing, onStepEditingChange]);
  const changeStepDraft = (draft: PrimitiveDraft | undefined) =>
    setStepDrafts((current) => {
      const next = { ...current };
      const key = nodeKeys[selected];
      if (key) {
        if (draft) next[key] = draft;
        else delete next[key];
      }
      return next;
    });
  const [settings, setSettings] = useState(false);
  const [bindingRevision, setBindingRevision] = useState(0);
  const [admissionDeclarations] = useState(() => structuredClone(value.limits.permissions));
  const [permissionPreset, setPermissionPreset] = useState('');
  const permissionPresets = choices.filter(
    (choice) => choice.kind === 'permission_ceiling' && choice.metadata?.permission_declarations,
  );
  const permissionDeclarations =
    permissionPresets.find((choice) => choice.identity === permissionPreset)?.metadata
      ?.permission_declarations ?? admissionDeclarations;
  const node = value.root.nodes[selected];

  const latestValueRef = useRef(value);
  latestValueRef.current = value;
  const patchNode = (patch: NodePatch, schemas: Draft['data_schemas'] = []): Draft => {
    const current = latestValueRef.current;
    let root = {
      ...current.root,
      nodes: current.root.nodes.map((item, index) =>
        index === selected ? { ...item, ...patch } : item,
      ),
    };
    const previous = current.root.nodes[selected];
    const next = root.nodes[selected];
    if (
      previous?.kind === 'reasoning' &&
      next?.kind === 'reasoning' &&
      previous.outcomes.length === next.outcomes.length
    ) {
      const renamed = previous.outcomes.flatMap((outcome, index) => {
        const replacement = next.outcomes[index];
        return replacement && outcome.key !== replacement.key
          ? [{ old: outcome.key, next: replacement.key }]
          : [];
      });
      if (renamed.length === 1)
        root = renameAgentOutcome(root, next.key, renamed[0]!.old, renamed[0]!.next);
    }
    return registerFlowSchemas(
      { ...current, root: followCompletionSchemas(current.root, root) },
      schemas,
      [],
    );
  };

  const updateNode = (patch: NodePatch, schemas?: Draft['data_schemas']) =>
    onChange(patchNode(patch, schemas));
  const addStep = () => {
    setSelected(value.root.nodes.length);
    onChange({
      ...value,
      root: {
        ...value.root,
        nodes: [
          ...value.root.nodes,
          {
            key: '',
            kind: 'human_gate',
            code: { kind: 'none' },
            required: true,
            outcomes: [],
            input_schema: null,
            subflow: null,
            budget: { ...value.root.execution.budget },
            permissions: emptyFactoryPermissions(),
          },
        ],
      },
    });
  };
  const copiedExecution = node ? (
    <ExecutionProfiles
      value={value}
      node={node}
      choices={choices}
      flows={subflows}
      onChange={(next) => {
        setBindingRevision((revision) => revision + 1);
        onChange(next);
      }}
    />
  ) : null;
  return (
    <section className={styles.editor} data-factory-field="/root" tabIndex={-1}>
      <h3>{t('factory.graphEditor')}</h3>
      {authoring ? (
        <FlowIssueSnapshot
          value={value}
          services={authoring}
          subflows={subflows}
          onChange={onChange}
          onEditingChange={setSnapshotEditing}
        />
      ) : null}
      <label>
        {t('factory.pipelineName')}
        <input
          value={value.root.name ?? ''}
          maxLength={
            FACTORY_AUTHORING_SCHEMAS.FactoryFlowRootDraft.properties.name.anyOf[0].maxLength
          }
          onChange={(event) =>
            onChange({ ...value, root: { ...value.root, name: event.target.value || null } })
          }
          onBlur={(event) => {
            const name = event.target.value.trim() || null;
            if (name !== (value.root.name ?? null))
              onChange({ ...value, root: { ...value.root, name } });
          }}
        />
      </label>
      {authoring &&
      value.root.nodes.some((node) => node.action?.action === publishCandidateAction) ? (
        <PublicationAccessRequirements value={value} services={authoring} onChange={onChange} />
      ) : (
        <AccessRequirements value={value} onChange={onChange} />
      )}
      {documents ? (
        <FlowProcess
          value={value}
          services={documents}
          onChange={onChange}
          onEditingChange={onProcessEditingChange}
        />
      ) : null}
      {codeResources ? (
        <FlowCodeSources
          root={value.root}
          services={codeResources}
          onChange={(root) => onChange({ ...value, root })}
        />
      ) : null}
      <FlowCanvas
        onAddStep={addStep}
        value={value.root}
        selected={selected}
        stepSelectionDisabled={verificationPending}
        onSelect={setSelected}
        repeatCeiling={value.limits.max_repeat_count}
        onChange={(root) => onChange({ ...value, root })}
      />
      <button
        type="button"
        data-factory-settings
        aria-expanded={settings}
        onClick={() => setSettings(!settings)}
      >
        {t('factory.flowSettings')}
      </button>
      {settings ? (
        <>
          {permissionPresets.length ? (
            <SelectMenu
              ariaLabel={t('factory.permissionPreset')}
              value={permissionPreset}
              options={[
                { value: '', label: t('factory.baselineDeclarations') },
                ...permissionPresets.map((choice) => ({
                  value: choice.identity,
                  label: `${choice.alias} · ${choice.reference.reference.version}`,
                })),
              ]}
              onValueChange={setPermissionPreset}
            />
          ) : null}
          <FlowSettings
            flows={subflows}
            flowApi={authoring?.api}
            budgetCalculation={budgetCalculation}
            onBudgetCalculationChange={(kind, automatic) =>
              setBudgetCalculation((current) => ({ ...current, [kind]: automatic }))
            }
            automaticBounds={automaticBounds}
            onAutomaticBoundsChange={(automatic) => {
              setAutomaticBounds(automatic);
              onChange(value, automatic);
            }}
            value={value}
            choices={choices}
            permissionDeclarations={permissionDeclarations}
            onChange={onChange}
          />
        </>
      ) : null}
      {node === undefined ? null : (
        <fieldset
          data-factory-field={`/root/nodes/${selected}`}
          tabIndex={-1}
          disabled={verificationPending}
        >
          <legend>{t('factory.node')}</legend>
          {stepDrafts[nodeKeys[selected] ?? ''] ? (
            <>
              <p role="status">{t('factory.unappliedStepChanges')}</p>
              <button
                type="button"
                onClick={() => {
                  changeStepDraft(undefined);
                  setBindingRevision((revision) => revision + 1);
                }}
              >
                {t('factory.discardStepChanges')}
              </button>
            </>
          ) : null}
          <label>
            {t('factory.nodeName')}
            <input
              id={factoryFieldId(`/root/nodes/${selected}/key`)}
              value={node.key}
              onChange={(event) => onChange(renameNode(value, selected, event.target.value))}
            />
          </label>
          <SelectMenu
            ariaLabel={t('factory.nodeKind')}
            value={node.kind}
            options={Object.entries(NODE_KINDS).map(([kind, label]) => ({
              value: kind,
              label: t(label),
            }))}
            onValueChange={(kind) => {
              const next = structuredClone(value);
              const target = next.root.nodes[selected];
              if (target === undefined || !Object.hasOwn(NODE_KINDS, kind)) return;
              changeStepDraft(undefined);
              target.kind = kind as keyof typeof NODE_KINDS;
              if (target.kind !== 'reasoning') {
                target.task = null;
                target.scoped_validation_runner = null;
              }
              if (target.kind !== 'build_command')
                for (const caller of next.root.nodes)
                  if (caller.scoped_validation_runner === target.key)
                    caller.scoped_validation_runner = null;
              target.profile_selection = null;
              target.build = null;
              target.action = null;
              target.gate = null;
              target.accepted_work_outcomes = [];
              target.subflow = null;
              target.operator_requests = null;
              onChange(next);
            }}
          />
          {node.kind === 'subflow_call' ? (
            copiedExecution
          ) : subflows.length ? (
            <details>
              <summary>{t('factory.reuseStepContracts')}</summary>
              {copiedExecution}
            </details>
          ) : null}
          <StepResults
            key={nodeKeys[selected]}
            node={node}
            nodes={value.root.nodes}
            schemas={value.data_schemas}
            services={authoring}
            draft={resultDrafts[nodeKeys[selected] ?? '']}
            onDraftChange={(draft) => {
              const key = nodeKeys[selected]!;
              setResultDrafts((current) => {
                const next = { ...current };
                if (draft) next[key] = draft;
                else delete next[key];
                return next;
              });
            }}
            onChange={updateNode}
          />
          {authoring &&
          (node.kind === 'decision_signal' ||
            node.kind === 'deterministic_gate' ||
            node.kind === 'human_gate' ||
            node.kind === 'build_command' ||
            node.kind === 'reasoning' ||
            node.kind === 'trusted_action') ? (
            <FlowPrimitives
              fieldPath={
                node.kind === 'build_command' ? `/root/nodes/${selected}/build` : undefined
              }
              key={`${selected}:${node.kind}:${bindingRevision}`}
              draft={stepDrafts[nodeKeys[selected] ?? '']}
              onDraftChange={changeStepDraft}
              resultEditing={!!resultDrafts[nodeKeys[selected] ?? '']}
              inputPending={inputPending}
              node={node}
              schemas={value.data_schemas}
              services={authoring}
              onChange={updateNode}
            />
          ) : null}
          <StepTask node={node} onChange={updateNode} />
          <StepExecutor
            fieldPath={`/root/nodes/${selected}/build`}
            authoring={authoring}
            key={`${nodeKeys[selected]}:${bindingRevision}`}
            node={node}
            choices={choices}
            services={roles}
            onChange={updateNode}
          />
          <StepCapture
            node={node}
            onChange={updateNode}
            defaults={value.execution_defaults?.[node.key]}
            onDefaultsChange={(patch) =>
              onChange({
                ...value,
                execution_defaults: {
                  ...value.execution_defaults,
                  [node.key]: { ...value.execution_defaults![node.key]!, ...patch },
                },
              })
            }
          />
          {authoring && node.kind === 'build_command' ? (
            <InstalledVerificationLaunch
              root={value.root}
              node={node}
              services={authoring}
              onChange={(root) => onChange({ ...value, root })}
            />
          ) : null}
          <FlowBindings
            authoring={authoring}
            onPendingChange={setInputPending}
            sourceDraft={stepDrafts[nodeKeys[selected] ?? '']?.reporter}
            onSourceDraftChange={(reporter) => changeStepDraft(reporter ? { reporter } : undefined)}
            key={bindingRevision}
            documentsManaged={!!documents}
            issueStatus={issueStatus}
            sources={sources}
            node={node}
            root={value.root}
            schemas={value.data_schemas}
            onChange={(next, schemas) => updateNode(next, schemas)}
          />
          {codeResources ? (
            <StepCode
              authoring={authoring}
              node={node}
              root={value.root}
              services={codeResources}
              onChange={updateNode}
            />
          ) : null}
          {documents ? (
            <FlowDocuments
              key={node.key}
              node={node}
              services={documents}
              onChange={updateNode}
              processManaged={value.root.process != null}
            />
          ) : null}
          {documents && (node.kind === 'reasoning' || node.protected_verification) ? (
            <StepVerification
              key={`verification:${nodeKeys[selected]}`}
              node={node}
              authoring={authoring}
              documents={documents}
              code={codeResources}
              // A verification attachment cannot change the calculated Flow settings.
              onChange={(patch) => commitDraft(patchNode(patch))}
              onPendingChange={setVerificationPending}
            />
          ) : null}
          <BudgetSettings
            key={`budget:${nodeKeys[selected]}`}
            automatic={
              stepBudgetCalculation[nodeKeys[selected]!] ??
              !initialNodeKeys.has(nodeKeys[selected]!)
            }
            onAutomaticChange={(automatic) =>
              setStepBudgetCalculation((current) => ({
                ...current,
                [nodeKeys[selected]!]: automatic,
              }))
            }
            suggested={profileBudget(node)}
            source={t('factory.profileBudgetSource')}
            fieldPath={`/root/nodes/${selected}/budget`}
            label={t('factory.nodeBudget')}
            value={node.budget}
            ceiling={value.root.execution.budget}
            onChange={(budget) => updateNode({ budget })}
          />
          <details>
            <summary>{t('factory.manualStepAccess')}</summary>
            <PermissionEditor
              fieldPath={`/root/nodes/${selected}/permissions`}
              label={t('factory.nodePermissions')}
              value={node.permissions}
              ceiling={value.root.execution.permissions}
              choices={choices}
              onChange={(permissions) => updateNode({ permissions })}
            />
          </details>
          <details>
            <summary>{t('factory.advancedStepSettings')}</summary>
            <label>
              <input
                type="checkbox"
                checked={node.required}
                onChange={(event) => updateNode({ required: event.target.checked })}
              />
              {t('factory.requiredBranch')}
            </label>
            <label>
              {t('factory.executionRetries')}
              <input
                type="number"
                min={0}
                max={value.root.execution.budget.max_attempts}
                value={node.max_execution_retries ?? 0}
                onChange={(event) =>
                  updateNode({ max_execution_retries: Number(event.target.value) })
                }
              />
            </label>
            <SelectMenu
              ariaLabel={t('factory.namedPool')}
              value={node.phase_pool ?? ''}
              options={[
                { value: '', label: t('factory.none') },
                ...Object.keys(value.pools ?? {}).map((name) => ({ value: name, label: name })),
              ]}
              onValueChange={(phase_pool) => updateNode({ phase_pool: phase_pool || null })}
            />
          </details>
          <button
            type="button"
            className={styles.removeStep}
            onClick={() => {
              const key = node.key;
              onChange({
                ...value,
                root: {
                  ...value.root,
                  ...(value.root.process
                    ? { process: updateProcessRecipients(value.root.process, key, null) }
                    : {}),
                  entry: value.root.entry === key ? '' : value.root.entry,
                  nodes: value.root.nodes
                    .filter((_, index) => index !== selected)
                    .map((node) =>
                      node.scoped_validation_runner === key
                        ? { ...node, scoped_validation_runner: null }
                        : node,
                    ),
                  transitions: value.root.transitions.filter(
                    (edge) =>
                      edge.predecessor !== key &&
                      !(edge.target.kind === 'node' && edge.target.key === key) &&
                      edge.exhausted_node !== key,
                  ),
                  context_projections: value.root.context_projections.filter(
                    (edge) => edge.predecessor !== key && edge.successor !== key,
                  ),
                  data_projections: value.root.data_projections.filter(
                    (edge) => edge.predecessor !== key && edge.successor !== key,
                  ),
                },
              });
              setSelected(Math.max(0, selected - 1));
            }}
          >
            {t('factory.removeNode')}
          </button>
        </fieldset>
      )}
      <FlowProjections value={value.root} onChange={(root) => onChange({ ...value, root })} />
      <FlowTransitions
        repeatCeiling={value.limits.max_repeat_count}
        value={value.root}
        onChange={(root) => onChange({ ...value, root })}
      />
    </section>
  );
}

function sameInputSchema(
  left: Draft['root']['input_schema'],
  right: Draft['root']['input_schema'],
) {
  return (
    left === right ||
    (!!left &&
      !!right &&
      left.identity === right.identity &&
      left.version === right.version &&
      left.digest === right.digest)
  );
}

/** A completion follows its producers; shared or manually divergent contracts stay explicit. */
function followCompletionSchemas(previous: Draft['root'], next: Draft['root']): Draft['root'] {
  const incoming = (root: Draft['root'], terminal: string) =>
    root.transitions
      .filter(
        (edge) =>
          (edge.target.kind === 'terminal' && edge.target.key === terminal) ||
          edge.exhausted_terminal === terminal,
      )
      .map(
        (edge) =>
          root.nodes
            .find((node) => node.key === edge.predecessor)
            ?.outcomes.find((outcome) => outcome.key === edge.outcome)?.schema ?? null,
      );
  return {
    ...next,
    terminals: next.terminals.map((terminal) => {
      const before = incoming(previous, terminal.key);
      if (!before.length || !before.every((schema) => sameInputSchema(schema, terminal.schema)))
        return terminal;
      const after = incoming(next, terminal.key);
      const schema = after[0];
      return schema && after.every((candidate) => sameInputSchema(candidate, schema))
        ? { ...terminal, schema }
        : terminal;
    }),
  };
}

/** An agent result rename retains routes, accepted inputs/code candidates and compiler result. */
function renameAgentOutcome(
  value: Draft['root'],
  node: string,
  old: string,
  name: string,
): Draft['root'] {
  const root = structuredClone(value);
  for (const edge of [...root.transitions, ...root.context_projections, ...root.data_projections])
    if (edge.predecessor === node && edge.outcome === old) edge.outcome = name;
  for (const step of root.nodes) {
    for (const source of Object.values(step.input_binding?.sources ?? {}))
      if (source.source === 'record' && source.node === node && source.outcome === old)
        source.outcome = name;
    if (
      step.code?.kind === 'source' &&
      step.code.revision.kind === 'accepted_candidate' &&
      step.code.revision.node === node &&
      step.code.revision.outcome === old
    )
      step.code.revision.outcome = name;
    if (step.key !== node) continue;
    for (const build of [
      step.build,
      ...Object.values(step.profile_selection?.candidates ?? {}).map(
        (candidate) => candidate.build,
      ),
    ])
      if (build?.result_outcome === old) build.result_outcome = name;
  }
  return root;
}

function renameNode(value: Draft, index: number, name: string): Draft {
  const next = structuredClone(value);
  const node = next.root.nodes[index];
  if (node === undefined) return next;
  const old = node.key;
  node.key = name;
  if (next.execution_defaults && Object.hasOwn(next.execution_defaults, old)) {
    next.execution_defaults[name] = next.execution_defaults[old]!;
    delete next.execution_defaults[old];
  }
  if (next.root.process) next.root.process = updateProcessRecipients(next.root.process, old, name);
  if (next.root.entry === old) next.root.entry = name;
  for (const edge of next.root.transitions) {
    if (edge.predecessor === old) edge.predecessor = name;
    if (edge.target.kind === 'node' && edge.target.key === old) edge.target.key = name;
    if (edge.exhausted_node === old) edge.exhausted_node = name;
  }
  for (const edge of [...next.root.context_projections, ...next.root.data_projections]) {
    if (edge.predecessor === old) edge.predecessor = name;
    if (edge.successor === old) edge.successor = name;
  }
  for (const target of next.root.nodes) {
    if (target.scoped_validation_runner === old) target.scoped_validation_runner = name;
    if (
      target.code?.kind === 'source' &&
      target.code.revision.kind === 'accepted_candidate' &&
      target.code.revision.node === old
    )
      target.code = { ...target.code, revision: { ...target.code.revision, node: name } };
    for (const source of Object.values(target.input_binding?.sources ?? {}))
      if (source.source === 'record' && source.node === old) source.node = name;
  }
  return next;
}

function updateProcessRecipients(
  process: NonNullable<Draft['root']['process']>,
  old: string,
  replacement: string | null,
) {
  const next = { ...process };
  for (const kind of ['goals', 'criteria'] as const) {
    const document = process[kind];
    if (document)
      next[kind] = {
        ...document,
        recipients:
          replacement === null
            ? document.recipients.filter((key) => key !== old)
            : document.recipients.map((key) => (key === old ? replacement : key)),
      };
  }
  return next;
}
