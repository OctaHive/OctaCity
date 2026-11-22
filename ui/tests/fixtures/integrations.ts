import { readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import type { components } from '../../.generated/api/schema';

/** Canonical synthetic examples are validated against OpenAPI by the REST suite. */
export function integrationFixture<Name extends keyof components['schemas']>(
  name: Name,
  index = 0,
): components['schemas'][Name] {
  return JSON.parse(
    readFileSync(
      resolve(
        dirname(fileURLToPath(import.meta.url)),
        '../../../server/api/octacity-server-api-rest/fixtures/v1/integration-contracts.json',
      ),
      'utf8',
    ),
  )[name][index];
}
