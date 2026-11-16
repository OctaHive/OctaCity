import { useQueryClient } from '@tanstack/react-query';
import type { RefObject } from 'react';
import { ManagementApiError } from '../../api/client';
import { usePresentation } from '../../app/presentation/PresentationProvider';
import { queryKeys } from '../../app/query';
import { ConfirmedCommand } from '../../shared/ConfirmedCommand';
import { requireVersionedMutationHeaders } from '../../shared/confirmedIntent';
import type { FactoryApi } from './api';

export type FactoryDeletionSelection = {
  projectId: string;
  kind: 'flow' | 'configuration';
  id: string;
  name: string;
  version: number;
  trigger: HTMLElement;
};

/** The review remains mounted while refreshed discovery removes the selected resource. */
export function FactoryDefinitionDeletion({
  selection,
  api,
  fallbackFocusRef,
  onClose,
  onDeleted,
}: {
  selection: FactoryDeletionSelection;
  api: FactoryApi;
  fallbackFocusRef: RefObject<HTMLElement | null>;
  onClose: () => void;
  onDeleted: () => void;
}) {
  const { t } = usePresentation();
  const queryClient = useQueryClient();
  return (
    <ConfirmedCommand
      title={t(
        selection.kind === 'flow' ? 'factory.deletePipeline' : 'factory.deleteConfiguration',
      )}
      confirmLabel={t('factory.confirmDeleteDefinition')}
      consequence={t(
        selection.kind === 'flow'
          ? 'factory.deleteFlowConsequence'
          : 'factory.deleteConfigurationConsequence',
      )}
      renderReview={
        <>
          <p>
            {selection.name} · v{selection.version}
          </p>
          <p>{selection.id}</p>
        </>
      }
      request={{ projectId: selection.projectId, kind: selection.kind, id: selection.id }}
      version={selection.version}
      returnFocus={selection.trigger}
      fallbackFocusRef={fallbackFocusRef}
      queryClient={queryClient}
      invalidations={[{ queryKey: queryKeys.factory() }]}
      execute={({ request, headers }) =>
        api.deleteDefinition(
          request.projectId,
          request.kind,
          request.id,
          requireVersionedMutationHeaders(headers),
        )
      }
      onClose={onClose}
      onSucceeded={onDeleted}
      renderSuccess={() => <p>{t('factory.definitionDeleted')}</p>}
      renderFailure={(error) =>
        selection.kind === 'flow' &&
        error instanceof ManagementApiError &&
        error.code === 'conflict' ? (
          <p>{t('factory.deleteDefinitionConflict')}</p>
        ) : null
      }
    />
  );
}
