import type { components } from '../../.generated/api/schema';
import { useDraftRowKeys } from './useDraftRowKeys';
import styles from './FactoryPublicCheckDiagnostics.module.css';
import { usePresentation } from '../app/presentation/PresentationProvider';

/** Public, producer-redacted observations. React renders report text without interpreting markup. */
export function FactoryPublicCheckDiagnostics({
  failures,
}: {
  failures?: readonly components['schemas']['FactoryPublicCheckDiagnostic'][] | undefined;
}) {
  const { t } = usePresentation();
  const keys = useDraftRowKeys(failures ?? []);
  if (!failures?.length) return null;
  return (
    <section aria-label={t('factoryActions.checkFailures')}>
      <h4>{t('factoryActions.checkFailures')}</h4>
      <ul>
        {failures.map((failure, index) => (
          <li key={keys[index]} className={styles.entry}>
            <code>{failure.command}</code>
            <p>
              {failure.exit_code === -1
                ? t('factoryActions.checkNotStarted')
                : t('factoryActions.checkExitCode', { code: failure.exit_code })}
            </p>
            {failure.blocker_reason ? (
              <p>{t(`factoryActions.checkBlocker.${failure.blocker_reason}`)}</p>
            ) : null}
            {failure.diagnostic || !failure.blocker_reason ? (
              <p>{failure.diagnostic ?? t('factoryActions.checkExplanationMissing')}</p>
            ) : null}
          </li>
        ))}
      </ul>
    </section>
  );
}
