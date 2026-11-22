import type { components } from '../../../.generated/api/schema';
import { usePresentation } from '../../app/presentation/PresentationProvider';
import type { DependencyUse } from './dependencyUpdates';
import layout from './Factory.module.css';
import { flowSchemaChanges } from './flowSchemas';
import { budgetKeys } from './flowRequirements';
import { PermissionEditor, BUDGET_LABELS } from './ResourceEditors';

type S = components['schemas'];
type Draft = S['FactoryFlowDefinitionDraft'];

/** Show contract and authority changes; physical implementation hashes belong to Run details. */
export function DependencyChanges({
  before,
  after,
  uses,
}: {
  before: Draft;
  after: Draft;
  uses: DependencyUse[];
}) {
  const { t } = usePresentation();
  return (
    <>
      {uses.map((use) => {
        const key = use.node;
        const old = before.root.nodes.find((node) => node.key === key)!;
        const next = after.root.nodes.find((node) => node.key === key)!;
        const oldBuild = use.build;
        const newBuild =
          use.candidate !== undefined
            ? next.profile_selection?.candidates[use.candidate]?.build
            : next.build;
        const nextProfile =
          use.candidate !== undefined
            ? next.profile_selection?.candidates[use.candidate]?.profile
            : undefined;
        const profileChanged =
          !!use.profile && JSON.stringify(use.profile) !== JSON.stringify(nextProfile);
        const oldResult = old.outcomes.find((outcome) => outcome.key === oldBuild.result_outcome);
        const newResult = next.outcomes.find((outcome) => outcome.key === newBuild?.result_outcome);
        return (
          <section
            key={JSON.stringify([key, use.candidate])}
            aria-label={`${t('factory.node')} · ${key}`}
          >
            <h4>{t('factory.dependencyBindings')}</h4>
            <dl>
              <dt>{t('factory.dependencyBefore')}</dt>
              <dd>
                <code>{oldBuild.result_output}</code>
              </dd>
              <dt>{t('factory.dependencyAfter')}</dt>
              <dd>
                <code>{newBuild?.result_output}</code>
              </dd>
            </dl>
            <details>
              <summary>{t('factory.dependencySchemas')}</summary>
              {[oldResult, newResult].map((result, index) => (
                <section key={index === 0 ? 'before' : 'after'}>
                  <h5>{t(index === 0 ? 'factory.dependencyBefore' : 'factory.dependencyAfter')}</h5>
                  <pre className={layout.processPreview}>
                    {JSON.stringify(
                      {
                        execution_contract: (index ? newBuild : oldBuild)?.execution_contract,
                        input: (index ? next : old).input_schema,
                        result: result?.schema,
                        evidence: (index ? newBuild : oldBuild)?.evidence ?? [],
                        shape: (index ? after : before).data_schemas.find(
                          (schema) => schema.reference.digest === result?.schema.digest,
                        )?.shape,
                      },
                      null,
                      2,
                    )}
                  </pre>
                </section>
              ))}
            </details>
            {use.profile && !profileChanged ? (
              <p>{t('factory.dependencySettingsUnchanged')}</p>
            ) : null}
            {profileChanged ? (
              <details open>
                <summary>{t('factory.dependencyProfileSettings')}</summary>
                {[use.profile, next.profile_selection?.candidates[use.candidate!]?.profile].map(
                  (profile, index) => {
                    if (!profile) return null;
                    const {
                      build_configuration: _build,
                      toolchain,
                      ...settings
                    } = profile.definition;
                    void _build;
                    return (
                      <section key={index === 0 ? 'before' : 'after'}>
                        <h5>{t(index ? 'factory.dependencyAfter' : 'factory.dependencyBefore')}</h5>
                        <pre className={layout.processPreview}>
                          {JSON.stringify(
                            {
                              reference: profile.reference,
                              ...settings,
                              plugin: toolchain.plugin,
                              model: toolchain.model,
                            },
                            null,
                            2,
                          )}
                        </pre>
                      </section>
                    );
                  },
                )}
              </details>
            ) : null}
            <h4>{t('factory.dependencyAccess')}</h4>
            <fieldset disabled>
              <details>
                <summary>{t('factory.dependencyBefore')}</summary>
                <PermissionEditor
                  label={`${key} · ${t('factory.dependencyBefore')}`}
                  value={old.permissions}
                  ceiling={old.permissions}
                  choices={old.permissions}
                  onChange={() => {}}
                />
              </details>
              <details>
                <summary>{t('factory.dependencyAfter')}</summary>
                <PermissionEditor
                  label={`${key} · ${t('factory.dependencyAfter')}`}
                  value={next.permissions}
                  ceiling={next.permissions}
                  choices={next.permissions}
                  onChange={() => {}}
                />
              </details>
            </fieldset>
          </section>
        );
      })}
    </>
  );
}

/** Enclosing ceilings are part of the same reviewed transaction, including deliberately manual limits. */
export function DependencyLimits({ before, after }: { before: Draft; after: Draft }) {
  const { t, locale } = usePresentation();
  const format = new Intl.NumberFormat(locale);
  return (
    <details>
      <summary>{t('factory.dependencyLimits')}</summary>
      {(
        [
          {
            key: 'factory.executionBudget',
            before: before.root.execution.budget,
            after: after.root.execution.budget,
          },
          {
            key: 'factory.admissionBudget',
            before: before.limits.budget,
            after: after.limits.budget,
          },
        ] as const
      ).map((scope) => (
        <section key={scope.key}>
          <h4>{t(scope.key)}</h4>
          <dl>
            {budgetKeys.map((key) => (
              <div key={key}>
                <dt>{t(BUDGET_LABELS[key])}</dt>
                <dd>
                  {format.format(scope.before[key])} → {format.format(scope.after[key])}
                </dd>
              </div>
            ))}
          </dl>
        </section>
      ))}
      <fieldset disabled>
        {(
          [
            {
              label: 'factory.executionPermissions',
              old: before.root.execution.permissions,
              current: after.root.execution.permissions,
            },
            {
              label: 'factory.admissionPermissions',
              old: before.limits.permissions,
              current: after.limits.permissions,
            },
          ] as const
        ).map((scope) => (
          <details key={scope.label}>
            <summary>{t(scope.label)}</summary>
            <PermissionEditor
              label={t('factory.dependencyBefore')}
              value={scope.old}
              ceiling={scope.old}
              choices={scope.old}
              onChange={() => {}}
            />
            <PermissionEditor
              label={t('factory.dependencyAfter')}
              value={scope.current}
              ceiling={scope.current}
              choices={scope.current}
              onChange={() => {}}
            />
          </details>
        ))}
      </fieldset>
    </details>
  );
}

/** Review every changed graph contract, including nodes without an upgraded executor. */
export function DependencySchemaChanges({ before, after }: { before: Draft; after: Draft }) {
  const { t } = usePresentation();
  const changes = flowSchemaChanges(before.root, after.root);
  if (!changes.length) return null;
  const labels = {
    input: 'factory.inputSchema',
    output: 'factory.outcomeSchema',
    projection: 'factory.projections',
    terminal: 'factory.terminalSchema',
  } as const;
  const reference = (value: S['FactoryImmutableReferenceResource'] | null) =>
    value ? `${value.identity} · ${value.version} · ${value.digest.slice(0, 12)}` : '—';
  return (
    <section aria-label={t('factory.dependencyConnectedSchemas')}>
      <h4>{t('factory.dependencyConnectedSchemas')}</h4>
      <table>
        <thead>
          <tr>
            <th>{t('factory.schemaName')}</th>
            <th>{t('factory.dependencyBefore')}</th>
            <th>{t('factory.dependencyAfter')}</th>
          </tr>
        </thead>
        <tbody>
          {changes.map((item) => (
            <tr key={JSON.stringify([item.owner, item.field, item.slot])}>
              <th scope="row">
                {item.owner} · {t(labels[item.field])}
                {item.slot ? ` · ${item.slot}` : ''}
              </th>
              <td>
                <code title={item.before?.digest}>{reference(item.before)}</code>
              </td>
              <td>
                <code title={item.schema?.digest}>{reference(item.schema)}</code>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}
