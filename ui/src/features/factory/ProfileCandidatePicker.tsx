import { sameExecutorReference } from './ExecutorPicker';
import { useState } from 'react';
import { usePresentation } from '../../app/presentation/PresentationProvider';
import { queryKeys } from '../../app/query';
import { PagedExplorerBranch, useCursorPage } from '../../shared/PagedExplorerBranch';
import { QueryFailureNotice } from '../../shared/QueryStateNotice';
import { catalogLabels } from './catalogLabels';
import type { RoleServices } from './StageProfiles';
import type { components } from '../../../.generated/api/schema';
import { ProfileExecutionOption, type ProfileExecutionTarget } from './ProfileExecutionOption';
/** Reads authorized exact versions, without evaluating or qualifying a candidate locally. */
export function ProfileCandidatePicker({
  services: { api, projectId },
  onSelect,
  requiredRole,
  executionTarget,
}: {
  requiredRole?: components['schemas']['FactoryRoleReference'];
  executionTarget?: ProfileExecutionTarget | undefined;
  services: RoleServices;
  onSelect: (profile: components['schemas']['FactoryRoleProfile']) => void;
}) {
  const { t } = usePresentation();
  const [role, setRole] = useState(requiredRole?.id ?? '');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<Error | null>(null);
  const roles = useCursorPage(
    queryKeys.factoryRoleCatalog(projectId, 'roles'),
    async (cursor, signal) => {
      const page = await api.listRoles(projectId, cursor, signal);
      return { ...page, items: page.items.map((item) => ({ ...item, id: item.reference.id })) };
    },
    { enabled: !requiredRole },
  );
  return (
    <section>
      {!requiredRole ? (
        <PagedExplorerBranch
          query={roles}
          empty={t('factory.noAgents')}
          labels={catalogLabels(t('factory.agents'))}
        >
          {(items) => (
            <ul>
              {items.map((item) => (
                <li key={item.id}>
                  <button type="button" onClick={() => setRole(item.id)}>
                    {item.name}
                  </button>
                </li>
              ))}
            </ul>
          )}
        </PagedExplorerBranch>
      ) : null}
      {role ? (
        <CandidateProfiles
          key={role}
          project={projectId}
          api={api}
          role={role}
          disabled={busy}
          requiredRole={requiredRole}
          executionTarget={executionTarget}
          onSelect={async (reference) => {
            setBusy(true);
            setError(null);
            try {
              const profile = await api.getProfile(projectId, reference.id, reference.version);
              if (
                !sameExecutorReference(profile.reference, reference) ||
                (requiredRole && !sameExecutorReference(profile.role, requiredRole))
              )
                throw new Error('Selected profile response does not match');
              onSelect(profile);
            } catch (failure) {
              setError(failure instanceof Error ? failure : new Error());
            } finally {
              setBusy(false);
            }
          }}
        />
      ) : null}
      {error ? (
        <QueryFailureNotice
          title={t('factory.profiles')}
          error={error}
          onRetry={() => setError(null)}
        />
      ) : null}
    </section>
  );
}
function CandidateProfiles({
  api,
  project,
  role,
  onSelect,
  disabled,
  requiredRole,
  executionTarget,
}: {
  requiredRole?: components['schemas']['FactoryRoleReference'] | undefined;
  executionTarget?: ProfileExecutionTarget | undefined;
  api: RoleServices['api'];
  project: string;
  role: string;
  disabled: boolean;
  onSelect: (reference: components['schemas']['FactoryRoleProfileReference']) => void;
}) {
  const { t } = usePresentation();
  const profiles = useCursorPage(
    queryKeys.factoryRoleCatalog(project, 'profiles', role),
    async (cursor, signal) => {
      const page = await api.listProfiles(project, role, cursor, signal);
      return { ...page, items: page.items.map((item) => ({ ...item, id: item.reference.id })) };
    },
  );
  return (
    <PagedExplorerBranch
      query={profiles}
      empty={t('factory.noProfiles')}
      labels={catalogLabels(t('factory.profiles'))}
    >
      {(items) => (
        <ul>
          {items
            .filter((item) => !requiredRole || sameExecutorReference(item.role, requiredRole))
            .map((item) => (
              <li key={item.id}>
                {executionTarget ? (
                  <ProfileExecutionOption
                    services={{ api, projectId: project }}
                    reference={item.reference}
                    name={item.name}
                    target={executionTarget}
                    disabled={disabled}
                    onSelect={() => onSelect(item.reference)}
                  />
                ) : (
                  <button
                    type="button"
                    disabled={disabled}
                    onClick={() => onSelect(item.reference)}
                  >
                    {item.name} · v{item.reference.version}
                  </button>
                )}
              </li>
            ))}
        </ul>
      )}
    </PagedExplorerBranch>
  );
}
