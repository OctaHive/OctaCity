import { useId } from 'react';
import { useQuery } from '@tanstack/react-query';
import type { components } from '../../../.generated/api/schema';
import { usePresentation } from '../../app/presentation/PresentationProvider';
import { queryKeys } from '../../app/query';
import { QueryFailureNotice } from '../../shared/QueryStateNotice';
import type { RoleServices } from './StageProfiles';

type S = components['schemas'];
export type ProfileExecutionTarget = {
  capability: string;
  contract: S['FactoryExecutionContractReference'];
  resultOutcome: string;
  minimumElapsedMillis?: number;
};

/** The server qualifies each exact profile for this target; names confer no compatibility. */
export function ProfileExecutionOption({
  services: { api, projectId },
  reference,
  name,
  target,
  disabled,
  onSelect,
}: {
  services: RoleServices;
  reference: S['FactoryRoleProfileReference'];
  name: string;
  target: ProfileExecutionTarget;
  disabled: boolean;
  onSelect: () => void;
}) {
  const { t } = usePresentation();
  const descriptionId = useId();
  const check = useQuery({
    queryKey: queryKeys.factoryProfileExecution(projectId, reference, target),
    queryFn: ({ signal }) =>
      api.resolveExecutionBinding(
        projectId,
        {
          profile: reference,
          capability: target.capability,
          result_outcome: target.resultOutcome,
        },
        signal,
      ),
  });
  const profile = useQuery({
    queryKey: queryKeys.factoryRoleProfile(reference),
    queryFn: ({ signal }) => api.getProfile(projectId, reference.id, reference.version, signal),
    enabled: target.minimumElapsedMillis !== undefined,
  });
  const timeLimit = profile.data?.definition.budget.max_elapsed_millis;
  const timeFits =
    target.minimumElapsedMillis === undefined ||
    (timeLimit !== undefined && timeLimit >= target.minimumElapsedMillis);
  const pending =
    check.isFetching ||
    check.isPending ||
    (target.minimumElapsedMillis !== undefined && (profile.isFetching || profile.isPending));
  const failed = check.isError || (target.minimumElapsedMillis !== undefined && profile.isError);
  const result = check.data;
  const contract = result?.build?.execution_contract;
  const matches =
    contract?.identity === target.contract.identity &&
    contract?.major === target.contract.major &&
    contract?.digest === target.contract.digest;
  const compatible =
    check.isSuccess &&
    !pending &&
    !failed &&
    !result?.incompatibility &&
    !!result?.build &&
    matches &&
    timeFits;
  return (
    <>
      <button
        type="button"
        aria-describedby={descriptionId}
        disabled={disabled || !compatible}
        onClick={onSelect}
      >
        {name} · v{reference.version}
      </button>
      <p id={descriptionId}>
        <span>{t('factory.profileIdentity', { id: reference.id })}</span>
        {' · '}
        <span>
          {pending
            ? t('factory.profileChecking')
            : failed
              ? t('factory.profileCheckFailed')
              : compatible
                ? t('factory.profileCompatible')
                : t('factory.profileIncompatible')}
        </span>
      </p>
      {!pending && !failed && timeLimit !== undefined && !timeFits ? (
        <p>
          {t('factory.profileTimeLimit', {
            actual: timeLimit / 1000,
            required: (target.minimumElapsedMillis ?? 0) / 1000,
          })}
        </p>
      ) : null}
      {!pending && !failed && result && !compatible && timeFits ? (
        <p>
          {result.incompatibility === 'profile_incompatible'
            ? t('factory.executorProfileIncompatible')
            : result.incompatibility === 'build_unavailable' || !result.build
              ? t('factory.noInstalledExecutor')
              : t('factory.dependencyReviewChanged')}
        </p>
      ) : null}
      {failed ? (
        <QueryFailureNotice
          title={t('factory.profileCheckFailed')}
          error={check.error ?? profile.error!}
          onRetry={() => {
            void check.refetch();
            if (target.minimumElapsedMillis !== undefined) void profile.refetch();
          }}
        />
      ) : null}
    </>
  );
}
