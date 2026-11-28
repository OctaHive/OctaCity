import { environmentPreparationMessage } from './executionPreparation';
import { useEffect, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { Link } from 'react-router-dom';
import { usePresentation } from '../app/presentation/PresentationProvider';
import type { MessageKey, MessageValues } from '../app/presentation/messages';
import { queryKeys } from '../app/query';
import type { JobEventResource, JobEventSource, JobEventTarget } from '../api/jobEvents';
import { QueryContent, QueryFailureNotice } from './QueryStateNotice';
import { formatTimestamp, formatEnumLabel } from './display';
import {
  followJobEvents,
  JobEventHistoryUnavailableError,
  type JobEventFollowerSnapshot,
} from './jobEventFollower';
import styles from './AgentActivity.module.css';

/** Uses the private, independently authorized Job reader, never public Issue facts or developer context. */
export function AgentActivity({
  source,
  jobId,
  detailsHref,
}: {
  source: JobEventSource;
  jobId: string;
  detailsHref: string;
}) {
  const { t } = usePresentation();
  const job = useQuery({
    queryKey: queryKeys.agentJob(jobId),
    queryFn: ({ signal }) => source.getJob(jobId, signal),
    gcTime: 0,
  });
  return (
    <QueryContent query={job} label={t('agentActivity.title')}>
      {(data) => (
        <AgentHistory key={jobId} source={source} initialJob={data} detailsHref={detailsHref} />
      )}
    </QueryContent>
  );
}

function AgentHistory({
  source,
  initialJob,
  detailsHref,
}: {
  source: JobEventSource;
  initialJob: JobEventTarget;
  detailsHref: string;
}) {
  const { t, locale } = usePresentation();
  const [snapshot, setSnapshot] = useState<JobEventFollowerSnapshot | null>(null);
  const [generation, setGeneration] = useState(0);
  const [historyAfter, setHistoryAfter] = useState<number | null>(null);
  const history = useQuery({
    queryKey: queryKeys.agentHistory(initialJob.id, historyAfter),
    enabled: historyAfter !== null,
    queryFn: ({ signal }) =>
      source.getJobEvents(
        initialJob.id,
        { afterSequence: historyAfter ?? 0, waitMilliseconds: 0 },
        signal,
      ),
    gcTime: 0,
  });
  useEffect(() => {
    const controller = new AbortController();
    void followJobEvents({
      initialJob,
      source,
      signal: controller.signal,
      onSnapshot: setSnapshot,
      retainEvent: (event) => activity(event) !== null,
    });
    return () => controller.abort();
  }, [initialJob, source, generation]);
  const events =
    snapshot?.events.flatMap((event) => {
      const value = activity(event);
      const text = activityText(value, t);
      return text === null
        ? []
        : [{ ...event, text, refusal: value?.refusal, command: value?.command }];
    }) ?? [];
  const terminal =
    snapshot && ['succeeded', 'failed', 'cancelled', 'skipped'].includes(snapshot.job.state);
  const latest = events.at(-1);
  const refusal = terminal ? events.filter((event) => event.refusal).at(-1) : undefined;
  return (
    <div className={styles.activity}>
      {snapshot?.error ? (
        <QueryFailureNotice
          title={t('agentActivity.title')}
          error={
            snapshot.error instanceof JobEventHistoryUnavailableError
              ? new Error(t('agentActivity.unavailable'))
              : snapshot.error
          }
          onRetry={() => setGeneration((n) => n + 1)}
        />
      ) : null}
      <div className={styles.current} role="status" aria-label={t('agentActivity.latest')}>
        <strong>{t('agentActivity.latest')}</strong>
        <p>{formatEnumLabel(snapshot?.job.state ?? initialJob.state, t)}</p>
        <p className={styles.message}>
          {latest?.command
            ? latest.text
            : latest
              ? latest.text.trim().split(/\r?\n/u).at(-1)?.trim()
              : t('agentActivity.empty')}
        </p>
        {refusal && refusal !== latest ? <p>{refusal.text}</p> : null}
        {latest ? (
          <time dateTime={formatTimestamp(latest.occurred_at_unix_ms, locale).machine ?? undefined}>
            {formatTimestamp(latest.occurred_at_unix_ms, locale).display}
          </time>
        ) : null}
      </div>
      {snapshot?.discardedEventCount ? (
        <p>
          {t('events.discarded', {
            visible: snapshot.events.length,
            discarded: snapshot.discardedEventCount,
          })}
        </p>
      ) : null}
      <div>
        <button type="button" onClick={() => setHistoryAfter(0)}>
          {t('agentActivity.beginning')}
        </button>
        {historyAfter !== null ? (
          <button type="button" onClick={() => setHistoryAfter(null)}>
            {t('agentActivity.live')}
          </button>
        ) : null}
      </div>
      {historyAfter !== null ? (
        <QueryContent query={history} label={t('agentActivity.history')}>
          {(page) => (
            <>
              <ActivityList events={page.items} />
              <button
                type="button"
                disabled={page.cursor <= historyAfter || page.cursor >= (snapshot?.cursor ?? 0)}
                onClick={() => setHistoryAfter(page.cursor)}
              >
                {t('agentActivity.next')}
              </button>
            </>
          )}
        </QueryContent>
      ) : (
        <ActivityList events={snapshot?.events ?? []} />
      )}
      <Link to={detailsHref}>{t('agentActivity.details')}</Link>
      <Link to={`${detailsHref}#build-artifacts`}>{t('agentActivity.archives')}</Link>
    </div>
  );
}

function ActivityList({ events }: { events: JobEventResource[] }) {
  const { t, locale } = usePresentation();
  return (
    <ol aria-label={t('agentActivity.history')}>
      {events.flatMap((event) => {
        const text = activityText(activity(event), t);
        if (text === null) return [];
        const time = formatTimestamp(event.occurred_at_unix_ms, locale);
        return [
          <li key={event.sequence}>
            <time dateTime={time.machine ?? undefined}>{time.display}</time>
            <p className={styles.message}>{text}</p>
          </li>,
        ];
      })}
    </ol>
  );
}

type Activity = ({ text: string } | { key: MessageKey; values?: MessageValues }) & {
  refusal?: boolean;
  command?: string | undefined;
};
function activityText(
  value: Activity | null,
  t: ReturnType<typeof usePresentation>['t'],
): string | null {
  if (!value) return null;
  const text = 'text' in value ? value.text : t(value.key, value.values);
  return value.command ? `${text}\n${value.command}` : text;
}

function object(value: unknown): Record<string, unknown> | null {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

/** Display reported message/progress text verbatim; never infer activity by parsing prose or stdout. */
function activity(event: JobEventResource): Activity | null {
  const payload = object(event.payload);
  if (payload?.source === 'agent') {
    const event = object(payload.event);
    if (event?.type === 'execution_not_started')
      return {
        key: environmentPreparationMessage(event.reason) ?? 'agentActivity.notStarted',
        refusal: true,
      };
    const phases = {
      preparing: 'agentActivity.preparing',
      running: 'agentActivity.running',
      freezing: 'agentActivity.freezing',
      uploading: 'agentActivity.uploading',
      cleaning: 'agentActivity.cleaning',
      completing: 'agentActivity.completing',
    } as const;
    if (event?.type === 'state_changed') {
      for (const [state, key] of Object.entries(phases)) {
        if (event.state === state) return { key };
      }
    }
    return null;
  }
  if (payload?.source !== 'runner') return null;
  const runner = object(payload.event);
  if (runner?.category !== 'execution') return null;
  const data = object(runner.data);
  if (data?.type !== 'progress') return null;
  const progress = object(data.progress);
  const message =
    typeof progress?.message === 'string' && progress.message.trim() ? progress.message : undefined;
  const retainedMessage =
    typeof progress?.message_id === 'string' && /^[0-9a-f]{64}$/u.test(progress.message_id);
  const observation = object(progress?.observation);
  const operation = object(observation?.operation);
  if (observation?.phase === 'started' || observation?.phase === 'completed') {
    if (operation?.kind === 'command')
      return {
        key:
          observation.phase === 'started'
            ? 'agentActivity.commandStarted'
            : operation.failed === true
              ? 'agentActivity.commandFailed'
              : 'agentActivity.commandFinished',
        // Only retained private activity carries invocation text. Public facts
        // and legacy observations keep their generic translated status.
        command: retainedMessage ? message : undefined,
      };
    if (operation?.kind === 'file' && typeof operation.path === 'string')
      return {
        key:
          observation.phase === 'started'
            ? 'agentActivity.fileStarted'
            : operation.failed === true
              ? 'agentActivity.fileFailed'
              : 'agentActivity.file',
        values: { path: operation.path },
      };
  }
  if (progress?.message_id !== undefined && !retainedMessage) return null;
  return message ? { text: message } : null;
}
