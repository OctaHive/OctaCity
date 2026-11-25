import type { components } from '../../.generated/api/schema';
import { usePresentation } from '../app/presentation/PresentationProvider';

/** Public immutable policy metadata only; no private task, command arguments or test content. */
export function AccessProfileConflict({
  conflict,
}: {
  conflict: components['schemas']['FactoryAccessProfileConflict'];
}) {
  const { t } = usePresentation();
  return (
    <p>
      {t('factory.accessConflictDetail', {
        profile: conflict.name,
        version: conflict.profile.version,
        category: t(`factory.accessConflictCategory.${conflict.category}`),
        identity: conflict.required.identity,
        dependencyVersion: conflict.required.version,
      })}
    </p>
  );
}
