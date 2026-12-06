import { sameExecutorReference } from './ExecutorPicker';
import type { components } from '../../../.generated/api/schema';
import { sourceReferenceKey } from '../../shared/sourceReferences';
import {
  commandBuild,
  commandResourceLimits,
  flowBudget,
  mergePermissions,
  profileBudget,
  profileTimeRequirement,
  stepExecutionRequirements,
} from './flowRequirements';
import {
  registerFlowSchemas,
  sameInputSchema,
  followCompletionSchemas,
  followInputSchemas,
} from './flowSchemas';
import type { RoleServices } from './StageProfiles';

type S = components['schemas'];
export type DependencyDraft = S['FactoryFlowDefinitionDraft'];
type Contract = S['FactoryExecutionContractReference'];
export type DependencyUse = {
  node: string;
  candidate?: string;
  build: S['FactoryFlowBuildBinding'];
  profile?: S['FactoryRoleProfile'];
};
export type DependencyProblem = DependencyUse & { reason?: 'duplicate_profile' };
export type DependencyTarget =
  | { kind: 'command'; command: S['FactoryCommandAuthoringContract'] }
  | { kind: 'profile'; capability: S['FactoryRoleProfileChoice'] };
export type DependencyGroup = {
  before: Contract;
  uses: DependencyUse[];
  targets: DependencyTarget[];
};
export type DependencyUpdate = { group: DependencyGroup; target: DependencyTarget };
export const contractKey = (ref: Contract) => JSON.stringify([ref.identity, ref.major, ref.digest]);
export const dependencyUseKey = (use: DependencyUse) =>
  JSON.stringify([use.node, use.candidate ?? null]);
export const targetContract = (target: DependencyTarget) =>
  (target.kind === 'command'
    ? target.command.execution.execution_contract
    : target.capability.execution_contract)!;
export const targetLabel = (target: DependencyTarget) =>
  target.kind === 'command'
    ? target.command.alias
    : (target.capability.name ?? target.capability.alias);
export const groupKey = (group: DependencyGroup) =>
  `${group.uses[0]?.profile ? 'profile' : 'command'}:${contractKey(group.before)}`;

/** Only explicit logical identities establish upgrade relationships. No image/name inference. */
export function dependencyGroups(
  draft: DependencyDraft,
  commands: readonly S['FactoryCommandAuthoringContract'][],
  profiles: readonly S['FactoryRoleProfileChoice'][],
) {
  const groups = new Map<string, DependencyGroup>();
  const targets: DependencyTarget[] = [
    ...commands
      .filter((command) => command.execution.execution_contract)
      .map((command): DependencyTarget => ({ kind: 'command', command })),
    ...profiles
      .filter((capability) => capability.execution_contract)
      .map((capability): DependencyTarget => ({ kind: 'profile', capability })),
  ];
  for (const node of draft.root.nodes) {
    const uses: DependencyUse[] = [
      ...(node.build ? [{ node: node.key, build: node.build }] : []),
      ...Object.entries(node.profile_selection?.candidates ?? {}).map(([candidate, item]) => ({
        node: node.key,
        candidate,
        ...item,
      })),
    ];
    for (const use of uses) {
      const before = use.build.execution_contract;
      if (!before) continue;
      const kind = use.profile ? 'profile' : 'command';
      const key = `${kind}:${contractKey(before)}`;
      const group = groups.get(key) ?? { before, uses: [], targets: [] };
      group.uses.push(use);
      const timeMismatch = group.uses.some(
        (item) =>
          item.profile &&
          item.profile.definition.budget.max_elapsed_millis <
            profileTimeRequirement(
              draft.root.nodes.find((node) => node.key === item.node)!,
              item.profile,
            ),
      );
      group.targets = targets.filter(
        (target) =>
          target.kind === kind &&
          targetContract(target).identity === before.identity &&
          (contractKey(targetContract(target)) !== contractKey(before) ||
            timeMismatch ||
            (target.kind === 'command' &&
              group.uses.some((use) => {
                const replaced = replacedPlugins(draft, use.node, target.command.permissions);
                return replaced.step.length > 0 || replaced.enclosing.length > 0;
              }))) &&
          (target.kind !== 'command' ||
            (target.command.node_kind ?? 'build_command') === node.kind),
      );
      groups.set(key, group);
    }
  }
  return [...groups.values()].filter(
    (group) =>
      group.targets.length ||
      !targets.some(
        (target) =>
          target.kind === (group.uses[0]?.profile ? 'profile' : 'command') &&
          contractKey(targetContract(target)) === contractKey(group.before),
      ),
  );
}

export async function installedProfiles(services: RoleServices | undefined, signal: AbortSignal) {
  const choices: S['FactoryRoleProfileChoice'][] = [];
  if (!services) return choices;
  let cursor: string | null = null;
  do {
    const page = await services.api.listCapabilities(services.projectId, cursor, signal);
    choices.push(...page.items);
    cursor = page.next_cursor;
  } while (cursor && !signal.aborted);
  return choices;
}

function maximumBudget(
  current: S['FactoryBudget'],
  required: S['FactoryBudget'],
  preserveElapsed = false,
): S['FactoryBudget'] {
  return {
    max_attempts: Math.max(current.max_attempts, required.max_attempts),
    max_elapsed_millis: preserveElapsed
      ? current.max_elapsed_millis
      : Math.max(current.max_elapsed_millis, required.max_elapsed_millis),
    max_tokens: Math.max(current.max_tokens, required.max_tokens),
    max_cost_micro_units: Math.max(current.max_cost_micro_units, required.max_cost_micro_units),
    max_output_bytes: Math.max(current.max_output_bytes, required.max_output_bytes),
  };
}

const profileTimeSettings = (value: S['FactoryRoleProfile']) =>
  JSON.stringify({
    ...value.definition,
    name: '',
    credential_purpose:
      value.definition.execution_binding === 'step' ? null : value.definition.credential_purpose,
    build_configuration:
      value.definition.execution_binding === 'step' ? null : value.definition.build_configuration,
    budget: { ...value.definition.budget, max_elapsed_millis: 0 },
  });

/** A time-only repair may reuse one published profile with identical AI settings and grants.
 * No profiles are created, permissions widened or ambiguous alternatives selected. */
async function profileWithStepTime(
  profile: S['FactoryRoleProfile'],
  required: number,
  roles: RoleServices,
  signal: AbortSignal,
) {
  const expected = profileTimeSettings(profile);
  const matches: S['FactoryRoleProfile'][] = [];
  let cursor: string | null = null;
  const seen = new Set<string>();
  do {
    const page = await roles.api.listProfiles(roles.projectId, profile.role.id, cursor, signal);
    for (const item of page.items) {
      if (!sameExecutorReference(item.role, profile.role)) continue;
      const candidate = await roles.api.getProfile(
        roles.projectId,
        item.reference.id,
        item.reference.version,
        signal,
      );
      if (
        sameExecutorReference(candidate.reference, item.reference) &&
        sameExecutorReference(candidate.role, profile.role) &&
        candidate.definition.budget.max_elapsed_millis === required &&
        profileTimeSettings(candidate) === expected
      )
        matches.push(candidate);
    }
    cursor = page.next_cursor;
    if (cursor && (seen.has(cursor) || seen.size >= 100))
      throw new Error('Profile catalog cursor is invalid');
    if (cursor) seen.add(cursor);
  } while (cursor && !signal.aborted);
  return matches.length === 1 ? matches[0] : undefined;
}

/** Prepare one complete draft; server resolution qualifies unchanged published AI settings. */
export async function prepareDependencies(
  draft: DependencyDraft,
  updates: DependencyUpdate[],
  roles: RoleServices | undefined,
  signal: AbortSignal,
  profiles: Record<string, S['FactoryRoleProfile']> = {},
) {
  const next = structuredClone(draft);
  const additions: S['FactoryFlowDataSchema'][] = [];
  const problems: DependencyProblem[] = [];
  let executorAdoption = false;
  const enclosingRepairs: { node: string; permissions: S['FactoryPermissions'] }[] = [];
  const retired = new Map<
    string,
    {
      plugins: S['FactoryImmutableReferenceResource'][];
      executables: S['FactoryImmutableReferenceResource'][];
    }
  >();
  for (const { group, target } of updates)
    for (const use of group.uses) {
      const node = next.root.nodes.find((node) => node.key === use.node)!;
      const previous = use.build;
      const replacingCommand = target.kind === 'command' && node.kind === 'build_command';
      const permissionOnly =
        target.kind === 'command' &&
        contractKey(targetContract(target)) === contractKey(group.before);
      const requiredElapsed = use.profile
        ? profileTimeRequirement(
            draft.root.nodes.find((node) => node.key === use.node)!,
            use.profile,
          )
        : 0;
      let build: S['FactoryFlowBuildBinding'];
      let permissions: S['FactoryPermissions'] | undefined;
      let timeOnly = false;
      if (target.kind === 'command') {
        const command = target.command;
        build = permissionOnly ? previous : commandBuild(command, previous.result_outcome);
        permissions = command.permissions;
        if (!permissionOnly) {
          if (command.output_definition) additions.push(command.output_definition);
          const output = command.output_definition?.reference ?? command.output_schema;
          if (output) {
            const prior = node.outcomes.find(
              (outcome) => outcome.key === previous.result_outcome,
            )?.schema;
            next.root.data_projections = next.root.data_projections.map((projection) =>
              projection.predecessor === use.node &&
              projection.outcome === previous.result_outcome &&
              sameInputSchema(projection.schema, prior ?? null)
                ? { ...projection, schema: output }
                : projection,
            );
            node.outcomes = node.outcomes.map((outcome) =>
              outcome.key === previous.result_outcome ? { ...outcome, schema: output } : outcome,
            );
          }
        }
      } else {
        let profile = profiles[dependencyUseKey(use)] ?? use.profile;
        if (
          roles &&
          profile &&
          !profiles[dependencyUseKey(use)] &&
          profile.definition.budget.max_elapsed_millis < requiredElapsed
        )
          profile = await profileWithStepTime(profile, requiredElapsed, roles, signal);
        if (!roles || !profile || profile.definition.budget.max_elapsed_millis < requiredElapsed) {
          problems.push(use);
          continue;
        }
        const resolved = await roles.api.resolveExecutionBinding(
          roles.projectId,
          {
            profile: profile.reference,
            capability: target.capability.alias,
            result_outcome: previous.result_outcome,
          },
          signal,
        );
        if (
          resolved.incompatibility ||
          !resolved.build ||
          !resolved.build.execution_contract ||
          contractKey(resolved.build.execution_contract) !== contractKey(targetContract(target))
        ) {
          problems.push(use);
          continue;
        }
        build = {
          ...resolved.build,
          ...(previous.result_tool ? { result_tool: previous.result_tool } : {}),
        };
        if (use.candidate !== undefined)
          node.profile_selection!.candidates[use.candidate]!.profile = profile;
        timeOnly =
          !!use.profile &&
          contractKey(previous.execution_contract!) === contractKey(targetContract(target)) &&
          sourceReferenceKey(previous.plugin) === sourceReferenceKey(build.plugin) &&
          sourceReferenceKey(previous.tool) === sourceReferenceKey(build.tool) &&
          profileTimeSettings(use.profile) === profileTimeSettings(profile);
        permissions =
          profile.definition.execution_binding === 'step'
            ? (build.execution_permissions ?? undefined)
            : profileRequest(profile, build);
      }
      build = {
        ...build,
        ...(previous.capture_write_paths !== undefined
          ? { capture_write_paths: previous.capture_write_paths }
          : {}),
        ...(previous.capture_deliverables !== undefined
          ? { capture_deliverables: previous.capture_deliverables }
          : {}),
      };
      if (use.candidate !== undefined)
        node.profile_selection!.candidates[use.candidate]!.build = build;
      else node.build = build;
      const selectedBudget = profileBudget(node);
      if (selectedBudget) node.budget = maximumBudget(node.budget, selectedBudget);
      // Profile and selection budgets still apply; time-only repair preserves permission requests.
      if (timeOnly) continue;
      if (!permissionOnly) executorAdoption = true;
      const obsolete = retired.get(use.node) ?? { plugins: [], executables: [] };
      if (sourceReferenceKey(previous.plugin) !== sourceReferenceKey(build.plugin))
        obsolete.plugins.push(previous.plugin);
      if (sourceReferenceKey(previous.tool) !== sourceReferenceKey(build.tool))
        obsolete.executables.push(previous.tool);
      const replaced = replacedPlugins(next, use.node, permissions);
      obsolete.plugins.push(...replaced.step, ...replaced.enclosing);
      retired.set(use.node, obsolete);
      if (permissionOnly) {
        if (permissions) {
          node.permissions = replacementPluginRequest(node.permissions, permissions, replaced.step);
          enclosingRepairs.push({ node: use.node, permissions });
        }
        continue;
      }
      Object.assign(node, stepExecutionRequirements(node, permissions, replacingCommand));
    }
  for (const node of next.root.nodes) {
    // Validate the completed proposal, so swaps are independent of update order.
    const candidates = Object.entries(node.profile_selection?.candidates ?? {});
    for (const [alias, candidate] of candidates)
      if (
        candidates.some(
          ([other, value]) =>
            other !== alias &&
            sameExecutorReference(candidate.profile.reference, value.profile.reference),
        ) &&
        !problems.some((problem) => problem.node === node.key && problem.candidate === alias)
      )
        problems.push({
          ...candidate,
          node: node.key,
          candidate: alias,
          reason: 'duplicate_profile',
        });
    const obsolete = retired.get(node.key);
    if (!obsolete) continue;
    const bindings = [
      ...(node.build ? [node.build] : []),
      ...Object.values(node.profile_selection?.candidates ?? {}).map(
        (candidate) => candidate.build,
      ),
    ];
    node.permissions = retireGrants(node.permissions, obsolete, {
      plugins: [
        ...candidates.flatMap(
          ([
            ,
            {
              profile: { definition },
              build,
            },
          ]) =>
            (
              (definition.execution_binding === 'step' && build.execution_permissions) ||
              definition.permissions
            ).plugins,
        ),
        ...bindings.flatMap((build) => [
          build.plugin,
          ...(build.evidence ?? []).map((evidence) => evidence.plugin),
        ]),
        ...node.outcomes.flatMap((outcome) =>
          outcome.issue_fields ? [outcome.issue_fields.writer] : [],
        ),
        ...(node.action ? [node.action.plugin] : []),
      ],
      executables: bindings.flatMap((build) => [
        build.tool,
        ...(build.result_tool ? [build.result_tool] : []),
        ...(build.evidence ?? []).map((evidence) => evidence.tool),
      ]),
    });
  }
  const obsolete = {
    plugins: [...retired.values()].flatMap((value) => value.plugins),
    executables: [...retired.values()].flatMap((value) => value.executables),
  };
  const retained = {
    plugins: next.root.nodes.flatMap((node) => node.permissions.plugins),
    executables: next.root.nodes.flatMap((node) => node.permissions.executables),
  };
  // Shared requests use the completed node requests, after every selected retirement.
  const replacements = enclosingRepairs.map(({ node, permissions }) => ({
    permissions,
    obsolete: replacedPlugins(next, node, permissions).enclosing.filter(
      (reference) =>
        !retained.plugins.some(
          (required) => sourceReferenceKey(required) === sourceReferenceKey(reference),
        ),
    ),
  }));
  for (const { permissions, obsolete } of replacements) {
    next.root.execution.permissions = replacementPluginRequest(
      next.root.execution.permissions,
      permissions,
      obsolete,
    );
    next.limits.permissions = replacementPluginRequest(
      next.limits.permissions,
      permissions,
      obsolete,
    );
  }
  next.root.execution.permissions = retireGrants(
    next.root.execution.permissions,
    obsolete,
    retained,
  );
  next.limits.permissions = retireGrants(next.limits.permissions, obsolete, retained);
  next.root = followCompletionSchemas(
    draft.root,
    followInputSchemas(draft.root, next.root, true),
    true,
  );
  // Schema/time-only repair preserves requests; executor adoption still reconciles its grants.
  if (executorAdoption) {
    const preserveResources = commandResourceLimits.filter((field) =>
      next.root.nodes.every(
        (node, index) =>
          node.permissions.resources[field] ===
          draft.root.nodes[index]?.permissions.resources[field],
      ),
    );
    const permissions = next.root.nodes.reduce(
      (all, node) => mergePermissions(all, node.permissions, preserveResources),
      next.root.execution.permissions,
    );
    next.root.execution.permissions = permissions;
    next.limits.permissions = mergePermissions(
      next.limits.permissions,
      permissions,
      preserveResources,
    );
  }
  if (
    next.root.nodes.some(
      (node, index) =>
        JSON.stringify(node.budget) !== JSON.stringify(draft.root.nodes[index]?.budget),
    )
  ) {
    const preserveElapsed = next.root.nodes.every(
      (node, index) =>
        node.budget.max_elapsed_millis === draft.root.nodes[index]?.budget.max_elapsed_millis,
    );
    next.root.execution.budget = maximumBudget(
      next.root.execution.budget,
      flowBudget(next.root) ?? next.root.execution.budget,
      preserveElapsed,
    );
    next.limits.budget = maximumBudget(
      next.limits.budget,
      next.root.execution.budget,
      preserveElapsed,
    );
  }
  return { draft: registerFlowSchemas(next, additions, []), problems };
}

/** A sibling's requested revision is not residue of this step in an enclosing request. */
function replacedPlugins(
  draft: DependencyDraft,
  nodeKey: string,
  required: S['FactoryPermissions'] | null | undefined,
) {
  const node = draft.root.nodes.find((node) => node.key === nodeKey)!;
  const siblingRequests = new Set(
    draft.root.nodes
      .filter((node) => node.key !== nodeKey)
      .flatMap((node) => node.permissions.plugins.map(sourceReferenceKey)),
  );
  const enclosing = [draft.root.execution.permissions, draft.limits.permissions]
    .flatMap((request) => request.plugins)
    .filter((reference) => !siblingRequests.has(sourceReferenceKey(reference)));
  const replaced = (references: S['FactoryPermissions']['plugins']) =>
    references.filter(
      (reference) =>
        required?.plugins.some((current) => current.identity === reference.identity) &&
        !required.plugins.some(
          (current) => sourceReferenceKey(current) === sourceReferenceKey(reference),
        ),
    );
  return { step: replaced(node.permissions.plugins), enclosing: replaced(enclosing) };
}

/** Add only replacements for already requested plugins; shared old versions are retired later. */
function replacementPluginRequest(
  requested: S['FactoryPermissions'],
  required: S['FactoryPermissions'],
  obsolete: S['FactoryPermissions']['plugins'],
): S['FactoryPermissions'] {
  return {
    ...requested,
    plugins: [
      ...requested.plugins,
      ...required.plugins.filter(
        (current) =>
          obsolete.some(
            (old) =>
              old.identity === current.identity &&
              requested.plugins.some(
                (reference) => sourceReferenceKey(reference) === sourceReferenceKey(old),
              ),
          ) &&
          !requested.plugins.some(
            (reference) => sourceReferenceKey(reference) === sourceReferenceKey(current),
          ),
      ),
    ],
  };
}

/** Retire only replaced compiler grants; other steps and independent evidence keep theirs. */
function retireGrants(
  value: S['FactoryPermissions'],
  obsolete: Pick<S['FactoryPermissions'], 'plugins' | 'executables'>,
  retained: Pick<S['FactoryPermissions'], 'plugins' | 'executables'>,
): S['FactoryPermissions'] {
  const removed = (kind: 'plugins' | 'executables', ref: S['FactoryImmutableReferenceResource']) =>
    obsolete[kind].some((old) => sourceReferenceKey(old) === sourceReferenceKey(ref)) &&
    !retained[kind].some((current) => sourceReferenceKey(current) === sourceReferenceKey(ref));
  return {
    ...value,
    plugins: value.plugins.filter((ref) => !removed('plugins', ref)),
    executables: value.executables.filter((ref) => !removed('executables', ref)),
    commands: value.commands.filter((command) => !removed('executables', command.executable)),
  };
}

/** Server-qualified executable substitution changes only that request's existing grant and argv. */
function profileRequest(
  profile: S['FactoryRoleProfile'],
  build: S['FactoryFlowBuildBinding'],
): S['FactoryPermissions'] {
  const original = profile.definition.toolchain.executable;
  const request = profile.definition.permissions;
  if (original.identity !== build.tool.identity) return request;
  const substitute = (reference: S['FactoryImmutableReferenceResource']) =>
    sourceReferenceKey(reference) === sourceReferenceKey(original) ? build.tool : reference;
  return {
    ...request,
    executables: request.executables.map(substitute),
    commands: request.commands.map((command) => ({
      ...command,
      executable: substitute(command.executable),
    })),
  };
}
