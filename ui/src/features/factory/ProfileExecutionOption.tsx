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
  const result = check.data;
  const contract = result?.build?.execution_contract;
  const matches =
    contract?.identity === target.contract.identity &&
    contract?.major === target.contract.major &&
    contract?.digest === target.contract.digest;
  const compatible =
    check.isSuccess && !check.isFetching && !result?.incompatibility && !!result?.build && matches;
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
          {check.isFetching || check.isPending
            ? t('factory.profileChecking')
            : check.isError
              ? t('factory.profileCheckFailed')
              : compatible
                ? t('factory.profileCompatible')
                : t('factory.profileIncompatible')}
        </span>
      </p>
      {!check.isFetching && !check.isError && result && !compatible ? (
        <p>
          {result.incompatibility === 'profile_incompatible'
            ? t('factory.executorProfileIncompatible')
            : result.incompatibility === 'build_unavailable' || !result.build
              ? t('factory.noInstalledExecutor')
              : t('factory.dependencyReviewChanged')}
        </p>
      ) : null}
      {check.isError ? (
        <QueryFailureNotice
          title={t('factory.profileCheckFailed')}
          error={check.error}
          onRetry={() => void check.refetch()}
        />
      ) : null}
    </>
  );
}
