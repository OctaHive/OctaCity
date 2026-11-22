import { replaceEqualDeep } from '@tanstack/react-query';
import type { components } from '../../../.generated/api/schema';
import { sourceReferenceKey } from '../../shared/sourceReferences';
import { isFactoryGateProgram } from './validateDraft';

type S = components['schemas'];
type Reference = S['FactoryImmutableReferenceResource'];

/** Schema identity is part of its digest; reuse a registered contract before normalizing a new one. */
export function equivalentFlowSchema(
  schemas: readonly S['FactoryFlowDataSchema'][],
  shape: S['FactoryFlowValueSchema'],
) {
  return schemas.find((schema) => replaceEqualDeep(schema.shape, shape) === schema.shape);
}

export function referencesFlowSchema(value: unknown, reference: Reference): boolean {
  if (!value || typeof value !== 'object') return false;
  if (
    'identity' in value &&
    value.identity === reference.identity &&
    'version' in value &&
    value.version === reference.version &&
    'digest' in value &&
    value.digest === reference.digest
  )
    return true;
  return Object.values(value).some((child) => referencesFlowSchema(child, reference));
}

function pinnedDefinitions(
  draft: S['FactoryFlowDefinitionDraft'],
  subflows: readonly S['FactoryFlowDefinitionDetails'][],
): S['FactoryFlowDefinition'][] | null {
  const key = (reference: S['FactoryFlowDefinition']['reference']) =>
    JSON.stringify([reference.id, reference.version, reference.digest]);
  const available = new Map(
    subflows.flatMap(({ flow }) =>
      flow.closure.definitions.map(
        (definition) => [key(definition.reference), definition] as const,
      ),
    ),
  );
  const pending = draft.root.nodes.flatMap((node) => (node.subflow ? [node.subflow] : []));
  const seen = new Set<string>();
  const definitions: S['FactoryFlowDefinition'][] = [];
  while (pending.length) {
    const reference = pending.pop()!;
    const identity = key(reference);
    if (seen.has(identity)) continue;
    seen.add(identity);
    const definition = available.get(identity);
    // A partial explorer page cannot establish that a schema has no live consumers.
    if (!definition) return null;
    definitions.push(definition);
    pending.push(...definition.nodes.flatMap((node) => (node.subflow ? [node.subflow] : [])));
  }
  return definitions;
}

/** Retire replaced inputs only with complete reachability information for their pinned closure. */
export function registerFlowSchemas(
  draft: S['FactoryFlowDefinitionDraft'],
  additions: readonly S['FactoryFlowDataSchema'][],
  replaced: readonly Reference[],
  subflows: readonly S['FactoryFlowDefinitionDetails'][] = [],
): S['FactoryFlowDefinitionDraft'] {
  const { data_schemas: existing, ...consumers } = draft;
  const obsolete = new Set(replaced.map(sourceReferenceKey));
  const children = obsolete.size ? pinnedDefinitions(draft, subflows) : [];
  const seen = new Set<string>();
  const data_schemas = [...existing, ...additions].filter((schema) => {
    const key = sourceReferenceKey(schema.reference);
    if (seen.has(key)) return false;
    seen.add(key);
    return (
      !obsolete.has(key) ||
      children === null ||
      referencesFlowSchema(consumers, schema.reference) ||
      referencesFlowSchema(children, schema.reference)
    );
  });
  return { ...draft, data_schemas };
}

type Draft = S['FactoryFlowDefinitionDraft'];

export function sameInputSchema(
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

/** Follow only whole-result connections whose old producers agree with the saved input.
 * Custom projections and divergent fan-in remain explicit operator contracts. */
export function followInputSchemas(
  previous: Draft['root'],
  next: Draft['root'],
  repairExisting = false,
): Draft['root'] {
  const schema = (root: Draft['root'], node: string, outcome: string) =>
    root.nodes.find((item) => item.key === node)?.outcomes.find((item) => item.key === outcome)
      ?.schema;
  const copiesWholeInput = (mapping: S['FactoryFlowDataMapping'] | null | undefined) =>
    mapping?.value.mapping === 'pointer' && mapping.value.path === '';
  let nodes = next.nodes;
  for (let pass = 0; pass < nodes.length; pass++) {
    let changed = false;
    nodes = nodes.map((node) => {
      const original = previous.nodes.find((item) => item.key === node.key);
      const mapping = original?.input_binding?.mapping.value;
      if (!original?.input_schema || mapping?.mapping !== 'pointer') return node;
      const source = Object.entries(original.input_binding!.sources).find(
        ([alias]) => mapping.path === `/${alias.replaceAll('~', '~0').replaceAll('/', '~1')}`,
      )?.[1];
      if (
        !source ||
        source.path !== '' ||
        (source.source !== 'record' && source.source !== 'predecessor') ||
        (source.view ?? 'payload') !== 'payload'
      )
        return node;
      const producers =
        source.source === 'record'
          ? [{ predecessor: source.node, outcome: source.outcome }]
          : source.source === 'predecessor'
            ? previous.transitions.filter(
                (edge) =>
                  (edge.target.kind === 'node' && edge.target.key === node.key) ||
                  edge.exhausted_node === node.key,
              )
            : [];
      if (
        !producers.length ||
        !producers.every((edge) =>
          followsSchema(
            schema(previous, edge.predecessor, edge.outcome),
            original.input_schema,
            repairExisting,
          ),
        )
      )
        return node;
      const after = producers.map((edge) =>
        schema({ ...next, nodes }, edge.predecessor, edge.outcome),
      );
      const reference = after[0];
      if (!reference || !after.every((item) => sameInputSchema(item ?? null, reference)))
        return node;
      const program = node.gate?.parameters;
      const copiesOutput = (outcome: string) =>
        node.kind === 'fan_out' ||
        (node.kind === 'deterministic_gate' &&
          isFactoryGateProgram(program) &&
          copiesWholeInput(program.outputs?.[outcome] ?? program.default_output) &&
          (outcome !== program.fallback ||
            !program.precondition_failure_output ||
            copiesWholeInput(program.precondition_failure_output)));
      const outcomes = node.outcomes.map((outcome) =>
        copiesOutput(outcome.key) &&
        followsSchema(outcome.schema, original.input_schema, repairExisting) &&
        !sameInputSchema(outcome.schema, reference)
          ? { ...outcome, schema: reference }
          : outcome,
      );
      if (
        sameInputSchema(node.input_schema, reference) &&
        outcomes.every((outcome, index) => outcome === node.outcomes[index])
      )
        return node;
      changed = true;
      return { ...node, input_schema: reference, outcomes };
    });
    if (!changed) break;
  }
  return {
    ...next,
    nodes,
    data_projections: next.data_projections.map((projection) => {
      const before = schema(previous, projection.predecessor, projection.outcome);
      const after = schema({ ...next, nodes }, projection.predecessor, projection.outcome);
      return after && followsSchema(before, projection.schema, repairExisting)
        ? { ...projection, schema: after }
        : projection;
    }),
  };
}

/** A completion follows its producers; shared or manually divergent contracts stay explicit. */
export function followCompletionSchemas(
  previous: Draft['root'],
  next: Draft['root'],
  repairExisting = false,
): Draft['root'] {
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
      if (
        !before.length ||
        !before.every((schema) => followsSchema(schema, terminal.schema, repairExisting))
      )
        return terminal;
      const after = incoming(next, terminal.key);
      const schema = after[0];
      return schema && after.every((candidate) => sameInputSchema(candidate, schema))
        ? { ...terminal, schema }
        : terminal;
    }),
  };
}

/** Repair is explicitly reviewed and limited to whole-result links in the same named schema revision.
 * A different schema identity/version or divergent producers remains an operator-owned mapping. */
function followsSchema(
  source: Reference | null | undefined,
  saved: Reference | null,
  repair: boolean,
) {
  return (
    sameInputSchema(source ?? null, saved) ||
    (repair && !!saved && source?.identity === saved.identity && source.version === saved.version)
  );
}

/** Exact changed schema references, shared by the proposal review and its apply guard. */
export function flowSchemaChanges(before: Draft['root'], after: Draft['root']) {
  const entries = (root: Draft['root']) => [
    ...root.nodes.flatMap((node) => [
      { owner: node.key, field: 'input' as const, slot: '', schema: node.input_schema },
      ...node.outcomes.map((outcome) => ({
        owner: node.key,
        field: 'output' as const,
        slot: outcome.key,
        schema: outcome.schema,
      })),
    ]),
    ...root.terminals.map((terminal) => ({
      owner: terminal.key,
      field: 'terminal' as const,
      slot: '',
      schema: terminal.schema,
    })),
    ...root.data_projections.map((item) => ({
      owner: `${item.predecessor} → ${item.successor}`,
      field: 'projection' as const,
      slot: item.outcome,
      schema: item.schema,
    })),
  ];
  const key = (entry: ReturnType<typeof entries>[number]) =>
    JSON.stringify([entry.owner, entry.field, entry.slot]);
  const original = new Map(entries(before).map((entry) => [key(entry), entry.schema]));
  return entries(after).flatMap((entry) => {
    const previous = original.get(key(entry));
    return sameInputSchema(previous ?? null, entry.schema)
      ? []
      : [{ ...entry, before: previous ?? null }];
  });
}
