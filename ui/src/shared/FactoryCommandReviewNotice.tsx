import type { FetchStatus, RefetchOptions } from '@tanstack/react-query';
import { usePresentation } from '../app/presentation/PresentationProvider';
import { QueryBackgroundNotice } from './QueryStateNotice';

export type CommandRead = {
  label: string;
  ready: boolean;
  fetchStatus: FetchStatus;
  error: Error | null;
  refetch: (options: RefetchOptions) => unknown;
};

/** Explains a blocked factory command while its confirmation owns focus. */
export function FactoryCommandReviewNotice({
  current,
  reads,
}: {
  current: boolean;
  reads: readonly CommandRead[];
}) {
  const { t } = usePresentation();
  if (!current) return <p role="alert">{t('factory.runCommandReviewStale')}</p>;
  const read =
    reads.find(({ error, fetchStatus }) => error !== null && fetchStatus === 'idle') ??
    reads.find(({ fetchStatus }) => fetchStatus === 'paused') ??
    reads.find(({ ready }) => !ready);
  if (!read) return null;
  if (read.fetchStatus === 'paused')
    return <p role="status">{t('factory.runCommandReadPaused')}</p>;
  return (
    <QueryBackgroundNotice
      label={read.label}
      fetching
      error={read.fetchStatus === 'fetching' ? null : read.error}
      onRetry={() => read.refetch({ cancelRefetch: false })}
    />
  );
}
