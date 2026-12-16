import { useId } from 'react';
import type { FlowAuthoringServices } from './FlowPrimitives';
import { FlowWorkTask } from './FlowWorkTask';
import { useDraftRowKeys } from '../../shared/useDraftRowKeys';
import type { components } from '../../../.generated/api/schema';
import { FACTORY_AUTHORING_SCHEMAS } from '../../../.generated/api/factory-authoring';
import type { MessageKey } from '../../app/presentation/messages';
import { usePresentation } from '../../app/presentation/PresentationProvider';
import { AcceptedResultFields } from './AcceptedResultFields';
import { ValueMappingEditor } from './ValueMappingEditor';
import { SelectMenu } from '../../shared/SelectMenu';
import { FlowIssueStatus, type FlowIssueServices } from './FlowIssueStatus';
import {
  FlowSourceUpdate,
  type FlowSourceServices,
  type SourceUpdateDraft,
} from './FlowSourceUpdate';
import { documentSelections } from './flowDocumentBindings';
import { FlowSchemaSelect } from './FlowSchemaSelect';

type Node = components['schemas']['FactoryFlowNodeDefinition'];
type Root = components['schemas']['FactoryFlowRootDraft'];
type Schema = components['schemas']['FactoryFlowDataSchema'];
type Source = components['schemas']['FactoryFlowInputSource'];
type Context = components['schemas']['FactoryFlowContextBinding'];
const SOURCES = {
  node_configuration: 'factory.source.node_configuration',
  caller_input: 'factory.source.caller_input',
  predecessor: 'factory.source.predecessor',
  incoming: 'factory.source.incoming',
  optional_incoming: 'factory.source.optional_incoming',
  work: 'factory.source.work',
  record: 'factory.source.record',
  record_unless_incoming: 'factory.source.record_unless_incoming',
} satisfies Record<Source['source'], MessageKey>;
const SCHEMA_SOURCES = new Set<string>(['incoming', 'optional_incoming', 'record_unless_incoming']);
const MAX_SOURCE_PATH_BYTES = FACTORY_AUTHORING_SCHEMAS.FactoryFlowPointer['x-max-utf8-bytes'];
const CONTEXT = {
  task: 'factory.context.task',
  specification: 'factory.context.specification',
  typed_result: 'factory.context.typed_result',
  bounded_summary: 'factory.context.bounded_summary',
  evidence: 'factory.context.evidence',
  policy: 'factory.context.policy',
  repository_range: 'factory.context.repository_range',
  repository_fragment: 'factory.context.repository_fragment',
} satisfies Record<components['schemas']['FactoryFlowContextSelection']['source_kind'], MessageKey>;
/** Bounded input selectors and explicit Context entries, separate from control dependencies. */
export function FlowBindings({
  node,
  authoring,
  onPendingChange,
  root,
  schemas,
  onChange,
  sources: services,
  issueStatus,
  documentsManaged = false,
  sourceDraft,
  onSourceDraftChange,
}: {
  node: Node;
  authoring?: FlowAuthoringServices | undefined;
  onPendingChange?: ((pending: boolean) => void) | undefined;
  root: Root;
  schemas: readonly Schema[];
  onChange: (node: Node, schemas?: Schema[]) => void;
  sources?: FlowSourceServices | undefined;
  issueStatus?: FlowIssueServices | undefined;
  documentsManaged?: boolean;
  sourceDraft?: SourceUpdateDraft | undefined;
  onSourceDraftChange?: ((draft: SourceUpdateDraft | undefined) => void) | undefined;
}) {
  const { t } = usePresentation();
  const sources = node.input_binding?.sources ?? {};
  const entries = node.context_binding?.entries ?? {};
  const sourceKeys = useDraftRowKeys(Object.values(sources));
  const documentKeys = new Set(
    documentsManaged ? documentSelections(node).map((entry) => entry.key) : [],
  );
  const editableEntries = Object.entries(entries).filter(([key]) => !documentKeys.has(key));
  const collections = node.context_binding?.artifact_collections ?? {};
  const contextCount =
    Object.keys(entries).length +
    Object.keys(collections).length +
    Number(!!node.context_binding?.work_task) +
    Number(!!node.context_binding?.work_acceptance);
  const candidate = node.context_binding?.candidate_revision;
  const captureOnWorkBase = node.context_binding?.capture_on_work_base_when_present;
  const captureOnWorkBaseHelpId = useId();
  const updateSources = (sources: Record<string, Source>) =>
    onChange({
      ...node,
      input_binding: {
        mapping: node.input_binding?.mapping ?? { value: { mapping: 'object', fields: {} } },
        sources,
      },
    });
  const updateContext = (patch: Partial<Context>) => {
    const next = { ...node.context_binding, entries, ...patch };
    const hasBinding =
      Object.keys(next.entries).length ||
      Object.keys(next.artifact_collections ?? {}).length ||
      next.work_task ||
      next.candidate_revision;
    onChange({ ...node, context_binding: hasBinding ? next : null });
  };
  return (
    <section>
      <FlowWorkTask key={node.key} node={node} onChange={onChange} />
      {issueStatus && node.action?.action === 'transition_issue' ? (
        <FlowIssueStatus
          key={`issue:${node.key}`}
          node={node}
          services={issueStatus}
          onChange={onChange}
        />
      ) : null}
      {services &&
      onSourceDraftChange &&
      node.kind === 'trusted_action' &&
      (!node.action || node.action.action === 'set_status') ? (
        <FlowSourceUpdate
          key={`source:${node.key}`}
          draft={sourceDraft}
          onDraftChange={onSourceDraftChange}
          node={node}
          services={services}
          onChange={onChange}
        />
      ) : null}
      <AcceptedResultFields
        key={`accepted:${node.key}`}
        node={node}
        root={root}
        schemas={schemas}
        services={authoring}
        onPendingChange={onPendingChange}
        onChange={onChange}
      />
      <details>
        <summary>{t('factory.advancedMappings')}</summary>
        <FlowSchemaSelect
          schemas={schemas}
          nodes={root.nodes}
          allowNone
          ariaLabel={t('factory.inputSchema')}
          value={String(
            schemas.findIndex((schema) => schema.reference.digest === node.input_schema?.digest),
          )}
          onValueChange={(index) =>
            onChange({ ...node, input_schema: schemas[Number(index)]?.reference ?? null })
          }
        />
        <h4>{t('factory.inputMapping')}</h4>
        <ValueMappingEditor
          value={node.input_binding?.mapping.value ?? { mapping: 'object', fields: {} }}
          onChange={(value) =>
            onChange({ ...node, input_binding: { sources, mapping: { value } } })
          }
        />
        <h4>{t('factory.inputSources')}</h4>
        <button
          type="button"
          disabled={Object.keys(sources).length >= 64 || Object.hasOwn(sources, '')}
          onClick={() => updateSources({ ...sources, '': { source: 'work', path: '' } })}
        >
          {t('factory.addInputSource')}
        </button>
        {Object.entries(sources).map(([name, source], index) => (
          <fieldset key={sourceKeys[index]}>
            <label>
              {t('factory.inputSourceName')}
              <input
                maxLength={128}
                value={name}
                onChange={(event) => updateSources(rename(sources, name, event.target.value))}
              />
            </label>
            <SelectMenu
              ariaLabel={t('factory.inputSource')}
              value={source.source}
              options={Object.entries(SOURCES)
                .filter(([kind]) => !SCHEMA_SOURCES.has(kind) || schemas.length > 0)
                .map(([kind, label]) => ({ value: kind, label: t(label) }))}
              onValueChange={(kind) => {
                const schema = schemas[0];
                const first = root.nodes[0];
                let next: Source;
                switch (kind) {
                  case 'incoming':
                  case 'optional_incoming':
                    if (!schema) return;
                    next = { source: kind, path: '', schema: schema.reference };
                    break;
                  case 'record':
                  case 'record_unless_incoming': {
                    const record = {
                      path: '',
                      node: first?.key ?? '',
                      outcome: first?.outcomes[0]?.key ?? '',
                    };
                    if (kind === 'record_unless_incoming') {
                      if (!schema) return;
                      next = { ...record, source: kind, schema: schema.reference };
                    } else {
                      next = { ...record, source: kind };
                    }
                    break;
                  }
                  case 'node_configuration':
                  case 'caller_input':
                  case 'predecessor':
                  case 'work':
                    next = { source: kind, path: '' };
                    break;
                  default:
                    return;
                }
                updateSources({ ...sources, [name]: next });
              }}
            />
            <label>
              {t('factory.sourcePath')}
              <input
                maxLength={MAX_SOURCE_PATH_BYTES}
                value={source.path}
                onChange={(event) =>
                  updateSources({ ...sources, [name]: { ...source, path: event.target.value } })
                }
              />
            </label>
            {source.source === 'record_unless_incoming' ? (
              <label>
                {t('factory.alternateInputPath')}
                <input
                  maxLength={MAX_SOURCE_PATH_BYTES}
                  value={source.unless_path ?? ''}
                  onChange={(event) =>
                    updateSources({
                      ...sources,
                      [name]: { ...source, unless_path: event.target.value },
                    })
                  }
                />
              </label>
            ) : null}
            {'schema' in source ? (
              <FlowSchemaSelect
                schemas={schemas}
                nodes={root.nodes}
                ariaLabel={t('factory.sourceSchema')}
                value={String(
                  schemas.findIndex((schema) => schema.reference.digest === source.schema.digest),
                )}
                onValueChange={(index) => {
                  const schema = schemas[Number(index)];
                  if (schema)
                    updateSources({ ...sources, [name]: { ...source, schema: schema.reference } });
                }}
              />
            ) : null}
            {'node' in source ? (
              <>
                <SelectMenu
                  ariaLabel={t('factory.sourceNode')}
                  value={source.node}
                  options={root.nodes.map((node) => ({ value: node.key, label: node.key }))}
                  onValueChange={(key) =>
                    updateSources({
                      ...sources,
                      [name]: {
                        ...source,
                        node: key,
                        outcome:
                          root.nodes.find((node) => node.key === key)?.outcomes[0]?.key ?? '',
                      },
                    })
                  }
                />
                <SelectMenu
                  ariaLabel={t('factory.transitionOutcome')}
                  value={source.outcome}
                  options={(
                    root.nodes.find((node) => node.key === source.node)?.outcomes ?? []
                  ).map((outcome) => ({ value: outcome.key, label: outcome.key }))}
                  onValueChange={(outcome) =>
                    updateSources({ ...sources, [name]: { ...source, outcome } })
                  }
                />
              </>
            ) : null}
            {source.source === 'record' ||
            source.source === 'record_unless_incoming' ||
            source.source === 'predecessor' ? (
              <SelectMenu
                ariaLabel={t('factory.recordView')}
                value={source.view ?? 'payload'}
                options={[
                  { value: 'payload', label: t('factory.payload') },
                  { value: 'metadata', label: t('factory.metadata') },
                  { value: 'input_payload', label: t('factory.retainedStepInput') },
                  { value: 'primary_artifact', label: t('factory.primaryStepArtifact') },
                ]}
                onValueChange={(view) => {
                  if (
                    view === 'payload' ||
                    view === 'metadata' ||
                    view === 'input_payload' ||
                    view === 'primary_artifact'
                  )
                    updateSources({ ...sources, [name]: { ...source, view } });
                }}
              />
            ) : null}
            <button
              type="button"
              onClick={() =>
                updateSources(
                  Object.fromEntries(Object.entries(sources).filter(([key]) => key !== name)),
                )
              }
            >
              {t('factory.removeInputSource')}
            </button>
          </fieldset>
        ))}
        <h4>{t('factory.contextEntries')}</h4>
        <label>
          <input
            type="checkbox"
            checked={!!candidate}
            onChange={(event) =>
              updateContext({
                candidate_revision: event.target.checked
                  ? { value: { mapping: 'pointer', path: '' } }
                  : null,
                ...(!event.target.checked && {
                  candidate_when_present: null,
                  ...(captureOnWorkBase != null && {
                    capture_on_work_base_when_present: null,
                  }),
                }),
              })
            }
          />
          {t('factory.selectCandidateRevision')}
        </label>
        {candidate ? (
          <fieldset>
            <legend>{t('factory.candidateRevisionMapping')}</legend>
            <ValueMappingEditor
              value={candidate.value}
              onChange={(value) => updateContext({ candidate_revision: { value } })}
            />
            <ContextGuard
              value={node.context_binding?.candidate_when_present}
              onChange={(candidate_when_present) => updateContext({ candidate_when_present })}
            />
            <label>
              <input
                type="checkbox"
                checked={captureOnWorkBase != null}
                onChange={(event) =>
                  updateContext({
                    capture_on_work_base_when_present: event.target.checked ? '' : null,
                  })
                }
              />
              {t('factory.captureOnWorkBase')}
            </label>
            {captureOnWorkBase != null ? (
              <>
                <label>
                  {t('factory.captureOnWorkBasePath')}
                  <input
                    aria-describedby={captureOnWorkBaseHelpId}
                    maxLength={MAX_SOURCE_PATH_BYTES}
                    value={captureOnWorkBase}
                    onChange={(event) =>
                      updateContext({ capture_on_work_base_when_present: event.target.value })
                    }
                  />
                </label>
                <small id={captureOnWorkBaseHelpId}>{t('factory.captureOnWorkBaseHelp')}</small>
              </>
            ) : null}
          </fieldset>
        ) : null}
        <ContextEntries
          values={entries}
          visible={editableEntries}
          contextCount={contextCount}
          onChange={(entries) => updateContext({ entries })}
        />
        <fieldset>
          <legend>{t('factory.artifactCollections')}</legend>
          <ContextEntries
            collection
            values={collections}
            visible={Object.entries(collections)}
            contextCount={contextCount}
            onChange={(artifact_collections) => updateContext({ artifact_collections })}
          />
        </fieldset>
      </details>
    </section>
  );
}

function ContextGuard({
  value,
  onChange,
}: {
  value: string | null | undefined;
  onChange: (value: string | null) => void;
}) {
  const { t } = usePresentation();
  return (
    <label>
      {t('factory.contextWhenPresent')}
      <input
        maxLength={MAX_SOURCE_PATH_BYTES}
        value={value ?? ''}
        onChange={(event) => onChange(event.target.value || null)}
      />
    </label>
  );
}

function ContextEntries({
  values,
  visible,
  contextCount,
  collection = false,
  onChange,
}: {
  values: Context['entries'];
  visible: [string, Context['entries'][string]][];
  contextCount: number;
  collection?: boolean;
  onChange: (values: Context['entries']) => void;
}) {
  const { t } = usePresentation();
  const rowKeys = useDraftRowKeys(visible.map(([, entry]) => entry));
  return (
    <>
      <button
        type="button"
        disabled={
          contextCount >=
            FACTORY_AUTHORING_SCHEMAS.FactoryFlowContextBinding.properties.entries.maxProperties ||
          Object.hasOwn(values, '')
        }
        onClick={() =>
          onChange({
            ...values,
            '': {
              source_kind: collection ? 'evidence' : 'bounded_summary',
              source: { value: { mapping: 'pointer', path: '' } },
            },
          })
        }
      >
        {t(collection ? 'factory.addArtifactCollection' : 'factory.addContextEntry')}
      </button>
      {visible.map(([name, entry], index) => (
        <fieldset key={rowKeys[index]}>
          <label>
            {t('factory.contextEntryName')}
            <input
              maxLength={128}
              value={name}
              onChange={(event) => onChange(rename(values, name, event.target.value))}
            />
          </label>
          <SelectMenu
            ariaLabel={t('factory.contextKind')}
            value={entry.source_kind}
            options={Object.entries(CONTEXT).map(([kind, label]) => ({
              value: kind,
              label: t(label),
            }))}
            onValueChange={(kind) => {
              if (Object.hasOwn(CONTEXT, kind))
                onChange({
                  ...values,
                  [name]: { ...entry, source_kind: kind as keyof typeof CONTEXT },
                });
            }}
          />
          <ValueMappingEditor
            value={entry.source.value}
            onChange={(value) => onChange({ ...values, [name]: { ...entry, source: { value } } })}
          />
          <ContextGuard
            value={entry.when_present}
            onChange={(when_present) => onChange({ ...values, [name]: { ...entry, when_present } })}
          />
          <button
            type="button"
            onClick={() =>
              onChange(Object.fromEntries(Object.entries(values).filter(([key]) => key !== name)))
            }
          >
            {t('factory.removeContextEntry')}
          </button>
        </fieldset>
      ))}
    </>
  );
}
function rename<T>(values: Record<string, T>, old: string, name: string): Record<string, T> {
  if (name !== old && Object.hasOwn(values, name)) return values;
  return Object.fromEntries(
    Object.entries(values).map(([key, value]) => [key === old ? name : key, value]),
  );
}
