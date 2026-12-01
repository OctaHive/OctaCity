import { useCallback, useEffect, useRef, useState, type RefObject } from 'react';
import type { QueryClient } from '@tanstack/react-query';
import { Link } from 'react-router-dom';

import { ManagementApiError } from '../api/client';
import { auditRequestPath } from '../app/routes';
import { usePresentation } from '../app/presentation/PresentationProvider';
import {
  type CommandOutcomeKind,
  useNotifications,
} from '../app/notifications/NotificationProvider';
import {
  createConfirmedMutationIntent,
  type ConfirmedMutationAttempt,
  type QueryInvalidation,
} from './confirmedIntent';
import { useDeadline } from './useDeadline';
import { useOverlayFocus } from './useOverlayFocus';
import styles from './ConfirmedCommand.module.css';

interface ConfirmedCommandProps<Request, Result> {
  continuation?: {
    isComplete: (result: Result) => boolean;
    renderPending: (result: Result) => React.ReactNode;
    resumeLabel: string;
  };
  renderReview?: React.ReactNode;
  blockedNotice?: React.ReactNode;
  confirmLabel: string;
  deadline?: number;
  ready?: boolean;
  /** Rechecks live state immediately before creating a new intent. */
  checkReady?: () => boolean;
  consequence: string;
  execute: (attempt: ConfirmedMutationAttempt<Request>) => Promise<Result>;
  fallbackFocusRef?: RefObject<HTMLElement | null>;
  invalidations: readonly QueryInvalidation[];
  onClose: () => void;
  onSucceeded?: (result: Result) => void;
  onRefresh?: () => unknown | Promise<unknown>;
  queryClient: Pick<QueryClient, 'invalidateQueries'>;
  renderSuccess: (result: Result) => React.ReactNode;
  renderFailure?: (error: unknown) => React.ReactNode;
  request: Request;
  returnFocus: HTMLElement;
  title: string;
  version?: number;
}

type CommandPhase<Result> =
  | { kind: 'ready' | 'pending'; result?: never }
  | { kind: 'error'; result?: never }
  | { kind: 'accepted' | 'succeeded'; result: Result };

/** Runs one explicitly confirmed command and retains its identity only for safe transport replay. */
export function ConfirmedCommand<Request, Result>({
  continuation,
  renderReview,
  blockedNotice,
  confirmLabel,
  deadline,
  ready = true,
  checkReady,
  consequence,
  execute,
  fallbackFocusRef,
  invalidations,
  onClose,
  onSucceeded,
  onRefresh,
  queryClient,
  renderSuccess,
  renderFailure,
  request,
  returnFocus,
  title,
  version,
}: ConfirmedCommandProps<Request, Result>) {
  const expired = useDeadline(deadline ?? null);
  const eligible = ready && !expired;
  const { t } = usePresentation();
  const { reportCommandIndeterminate, reportCommandOutcome } = useNotifications();
  const notificationIntentRef = useRef(Symbol('confirmed-command'));
  const dialogRef = useRef<HTMLElement>(null);
  const primaryButtonRef = useRef<HTMLButtonElement>(null);
  const terminalButtonRef = useRef<HTMLButtonElement>(null);
  const continuationButtonRef = useRef<HTMLButtonElement>(null);
  const intentRef = useRef<ReturnType<
    typeof createConfirmedMutationIntent<Request, Result>
  > | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [phase, setPhase] = useState<CommandPhase<Result>>({ kind: 'ready' });
  const phaseRef = useRef(phase.kind);
  phaseRef.current = phase.kind;
  const dismiss = useCallback(() => {
    if (phaseRef.current === 'pending') return;
    intentRef.current?.abandon();
    onClose();
  }, [onClose]);
  const restoreFocus = useCallback(() => {
    const target = returnFocus.isConnected ? returnFocus : fallbackFocusRef?.current;
    target?.focus();
  }, [fallbackFocusRef, returnFocus]);
  useOverlayFocus({
    active: phase.kind !== 'accepted',
    containerRef: dialogRef,
    initialFocusRef: primaryButtonRef,
    onDismiss: dismiss,
    priority: true,
    restoreFocus,
  });

  const submit = async () => {
    if (
      intentRef.current === null &&
      (!eligible || checkReady?.() === false || (deadline !== undefined && Date.now() >= deadline))
    )
      return;
    const intent =
      intentRef.current ??
      createConfirmedMutationIntent({
        execute,
        ...(continuation ? { isComplete: continuation.isComplete } : {}),
        invalidate: invalidations,
        queryClient,
        request,
        ...(version === undefined ? {} : { version }),
      });
    intentRef.current = intent;
    setError(null);
    setPhase({ kind: 'pending' });
    try {
      const result = await intent.submit();
      if (intent.state === 'accepted') {
        setPhase({ kind: 'accepted', result });
      } else {
        reportCommandOutcome(notificationIntentRef.current, title, 'success');
        setPhase({ kind: 'succeeded', result });
        if (dialogRef.current?.isConnected) onSucceeded?.(result);
      }
    } catch (caught) {
      if (isIndeterminateOutcome(caught)) {
        reportCommandIndeterminate(title);
      } else {
        reportCommandOutcome(notificationIntentRef.current, title, commandFailureOutcome(caught));
      }
      setError(caught);
      setPhase({ kind: 'error' });
    }
  };
  const retryable = intentRef.current?.state === 'retryable';
  const staleVersion =
    error instanceof ManagementApiError &&
    (error.code === 'precondition_failed' || error.code === 'conflict');

  useEffect(() => {
    if (phase.kind === 'accepted') {
      continuationButtonRef.current?.focus();
    } else if (phase.kind === 'succeeded' || (phase.kind === 'error' && !retryable)) {
      terminalButtonRef.current?.focus();
    }
  }, [phase.kind, retryable]);

  const refresh = async () => {
    try {
      await onRefresh?.();
    } finally {
      dismiss();
    }
  };

  // A durable preparation receipt releases modal focus so the card remains editable. Its
  // continuation still belongs to this mounted, in-memory confirmation and keeps the same key.
  if (phase.kind === 'accepted' && continuation) {
    return (
      <section aria-label={title} className={styles.dialog}>
        <h2>{title}</h2>
        <div role="status">{continuation.renderPending(phase.result)}</div>
        <div className={styles.actions}>
          <button type="button" ref={continuationButtonRef} onClick={() => void submit()}>
            {continuation.resumeLabel}
          </button>
          <button type="button" onClick={dismiss}>
            {t('command.abandon')}
          </button>
        </div>
      </section>
    );
  }

  return (
    <div className={styles.layer}>
      <button
        aria-label={t('command.closeConfirmation')}
        className={styles.scrim}
        onClick={dismiss}
        tabIndex={-1}
        type="button"
      />
      <section
        aria-labelledby="confirmed-command-title"
        aria-modal="true"
        className={styles.dialog}
        ref={dialogRef}
        role="dialog"
      >
        <h2 id="confirmed-command-title">{title}</h2>
        <p>{consequence}</p>
        {renderReview}
        {phase.kind === 'ready' && !ready ? blockedNotice : null}
        {phase.kind === 'succeeded' ? (
          <div aria-live="polite" className={styles.success} role="status">
            {renderSuccess(phase.result)}
          </div>
        ) : null}
        {phase.kind === 'error' ? (
          <>
            <CommandFailure error={error} retryable={retryable} />
            {renderFailure?.(error)}
          </>
        ) : null}
        <div className={styles.actions}>
          {phase.kind === 'error' && staleVersion && onRefresh !== undefined ? (
            <button onClick={() => void refresh()} ref={terminalButtonRef} type="button">
              {t('command.refreshCurrent')}
            </button>
          ) : null}
          {phase.kind === 'succeeded' || (phase.kind === 'error' && !retryable) ? null : (
            <button
              className={styles.primary}
              disabled={phase.kind === 'pending' || (!eligible && intentRef.current === null)}
              onClick={() => void submit()}
              ref={primaryButtonRef}
              type="button"
            >
              {phase.kind === 'pending'
                ? t('command.submitting')
                : retryable
                  ? t('command.retrySame')
                  : confirmLabel}
            </button>
          )}
          <button
            disabled={phase.kind === 'pending'}
            onClick={dismiss}
            ref={
              phase.kind === 'succeeded' || (phase.kind === 'error' && !staleVersion)
                ? terminalButtonRef
                : undefined
            }
            type="button"
          >
            {phase.kind === 'succeeded' ? t('common.close') : t('command.abandon')}
          </button>
        </div>
      </section>
    </div>
  );
}

function commandFailureOutcome(error: unknown): CommandOutcomeKind {
  if (!(error instanceof ManagementApiError)) return 'failure';
  if (
    error.code === 'conflict' ||
    error.code === 'idempotency_conflict' ||
    error.code === 'precondition_failed' ||
    error.code === 'precondition_required'
  ) {
    return 'conflict';
  }
  return error.status !== null && error.status >= 400 && error.status < 500
    ? 'rejected'
    : 'failure';
}

function isIndeterminateOutcome(error: unknown): boolean {
  return (
    error instanceof ManagementApiError &&
    (error.code === 'transport_failure' ||
      (error.code === 'invalid_response' && error.status !== null && error.status >= 500))
  );
}

function CommandFailure({ error, retryable }: { error: unknown; retryable: boolean }) {
  const { t } = usePresentation();
  if (!(error instanceof ManagementApiError)) {
    return <p className={styles.error}>{t('command.safeFailure')}</p>;
  }
  return (
    <div className={styles.error} role="alert">
      <strong>{error.message}</strong>
      <span>{t('query.errorCode', { code: error.code })}</span>
      {error.requestId === null ? null : (
        <>
          <span>{t('query.requestId', { id: error.requestId })}</span>
          <Link to={auditRequestPath(error.requestId)}>{t('command.viewAudit')}</Link>
        </>
      )}
      <span>{retryable ? t('command.retrySafe') : t('command.reviewRequest')}</span>
    </div>
  );
}
