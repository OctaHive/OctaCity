import { useState } from 'react';
import type { components } from '../../../.generated/api/schema';
import { usePresentation } from '../../app/presentation/PresentationProvider';
import { SelectMenu } from '../../shared/SelectMenu';
import { sourceReferenceKey } from '../../shared/sourceReferences';
import { mergePermissions } from './flowRequirements';

type Schema = components['schemas'];
type Node = Schema['FactoryFlowNodeDefinition'];
type Command = Schema['FactoryAuthoringCapabilities']['commands'][number];

function commandChoiceLabel({ alias, execution }: Command) {
  if (execution.execution_contract) {
    const contract = execution.execution_contract;
    return `${alias} · ${contract.identity} · v${contract.major}`;
  }
  const { build_configuration, result_output, tool } = execution;
  return `${alias} · v${build_configuration.version} · ${result_output} · ${tool.identity} ${tool.version}`;
}

/** Keep commands with identical display names individually selectable. */
export function commandOptions(commands: readonly Command[]) {
  const labels = commands.map(commandChoiceLabel);
  return commands.map((command, index) => {
    const label = labels[index]!;
    return {
      value: JSON.stringify(command),
      label:
        labels.indexOf(label) === labels.lastIndexOf(label)
          ? label
          : `${index + 1}. ${(command.execution.execution_contract?.digest ?? command.execution.task_digest).slice(0, 8)} · ${label}`,
    };
  });
}

/** Retains the installed result and evidence contract when binding a logical outcome. */
export function commandBuild(command: Command, outcome: string): Schema['FactoryFlowBuildBinding'] {
  return {
    ...command.execution,
    result_outcome: outcome,
    ...(command.result_tool ? { result_tool: command.result_tool } : {}),
    ...(command.evidence?.length ? { evidence: command.evidence } : {}),
  };
}

/** Chooses a declared ordinary compiler; command arguments and task identity remain installation-owned. */
export function CommandStep({
  node,
  fieldPath,
  commands = [],
  onChange,
}: {
  node: Node;
  fieldPath?: string | undefined;
  commands?: Schema['FactoryAuthoringCapabilities']['commands'];
  onChange: (patch: Partial<Node>, schemas?: Schema['FactoryFlowDataSchema'][]) => void;
}) {
  const { t } = usePresentation();
  const [selected, setSelected] = useState('');
  const [outcomeKey, setOutcomeKey] = useState('');
  if (node.kind === 'reasoning' && !commands.length) return null;
  const command = commands.find((item) => JSON.stringify(item) === selected);
  const definition = command?.output_definition;
  const outcomes = node.outcomes.filter(
    (item) =>
      item.kind === 'success' &&
      (definition ||
        !command?.output_schema ||
        sourceReferenceKey(command.output_schema) === sourceReferenceKey(item.schema)),
  );
  const outcome =
    outcomes.find((item) => item.key === outcomeKey) ??
    (outcomes.length === 1 ? outcomes[0] : undefined);
  return (
    <fieldset data-factory-field={fieldPath} tabIndex={-1}>
      <legend>{t('factory.commandStep')}</legend>
      <p>{t('factory.commandStepHelp')}</p>
      {!commands.length ? <p role="alert">{t('factory.noInstalledCommand')}</p> : null}
      <SelectMenu
        ariaLabel={t('factory.installedCommand')}
        value={command ? selected : ''}
        options={[{ value: '', label: t('factory.chooseInput') }, ...commandOptions(commands)]}
        onValueChange={setSelected}
      />
      {outcomes.length > 1 ? (
        <SelectMenu
          ariaLabel={t('factory.executorResultOutcome')}
          value={outcome?.key ?? ''}
          options={[
            { value: '', label: t('factory.chooseResultOutcome') },
            ...outcomes.map((item) => ({ value: item.key, label: item.key })),
          ]}
          onValueChange={setOutcomeKey}
        />
      ) : null}
      {selected && !command ? <p role="alert">{t('factory.staleExecutorChoice')}</p> : null}
      {!outcomes.length ? <p role="alert">{t('factory.executorNeedsOutcome')}</p> : null}
      {node.build ? <p>{t('factory.commandConfigured')}</p> : null}
      <button
        type="button"
        disabled={!command || !outcome}
        onClick={() => {
          if (command && outcome) {
            const permissions = command.permissions
              ? mergePermissions(node.permissions, command.permissions)
              : node.permissions;
            onChange(
              {
                build: commandBuild(command, outcome.key),
                profile_selection: null,
                permissions,
                budget: {
                  ...node.budget,
                  max_elapsed_millis: Math.max(
                    node.budget.max_elapsed_millis,
                    permissions.resources.elapsed_millis,
                  ),
                  max_output_bytes: Math.max(
                    node.budget.max_output_bytes,
                    permissions.outputs.max_artifact_bytes + permissions.outputs.max_report_bytes,
                  ),
                },
                outcomes: node.outcomes.map((item) =>
                  item === outcome && definition ? { ...item, schema: definition.reference } : item,
                ),
              },
              definition ? [definition] : undefined,
            );
          }
        }}
      >
        {t('factory.useCommand')}
      </button>
    </fieldset>
  );
}
