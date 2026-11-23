import type { MessageKey } from '../app/presentation/messages';

const messages = {
  image_not_cached: 'environmentPreparation.imageNotCached',
  image_registry: 'environmentPreparation.imageRegistry',
  image_integrity: 'environmentPreparation.imageIntegrity',
  image_cache: 'environmentPreparation.imageCache',
  image_preparation: 'environmentPreparation.imagePreparation',
  environment_timeout: 'environmentPreparation.timeout',
} as const satisfies Record<string, MessageKey>;

/** Project closed Agent causes only; native error prose and unknown values stay private. */
export function environmentPreparationMessage(cause: unknown): MessageKey | null {
  return typeof cause === 'string' && Object.hasOwn(messages, cause)
    ? messages[cause as keyof typeof messages]
    : null;
}
