import createClient, { type Middleware } from 'openapi-fetch';

import type { components, paths } from '../../.generated/api/schema';

const MANAGEMENT_API_PREFIX = '/api/v1/';
const MAX_ERROR_MESSAGE_LENGTH = 4_096;
const MAX_IDEMPOTENCY_KEY_LENGTH = 128;
const MAX_REQUEST_ID_LENGTH = 128;
const MAX_AUTOMATIC_RETRY_AFTER_SECONDS = 60;

type ManagementErrorCode = components['schemas']['ErrorCode'];
type ManagementFetch = (request: Request) => Promise<Response>;
export type IdempotencyRequestHeaders = Readonly<{ 'Idempotency-Key': string }>;

export const MANAGEMENT_ERROR_CODES = {
  invalid_request: true,
  unsupported_media_type: true,
  unsupported_api_version: true,
  payload_too_large: true,
  invalid_idempotency_key: true,
  idempotency_conflict: true,
  precondition_required: true,
  precondition_failed: true,
  forbidden: true,
  not_found: true,
  conflict: true,
  capability_unavailable: true,
  unavailable: true,
  rate_limited: true,
  internal: true,
} as const satisfies Readonly<Record<ManagementErrorCode, true>>;

export type ManagementApiFailureCode =
  ManagementErrorCode | 'invalid_response' | 'transport_failure';

type FactoryValidationIssue =
  components['schemas']['FactoryValidationDiagnostics']['errors'][number];
export type ManagementValidationIssue = Pick<
  FactoryValidationIssue,
  | 'field'
  | 'code'
  | 'ceiling'
  | 'resource'
  | 'requested'
  | 'maximum'
  | 'node'
  | 'definition'
  | 'issue_slot'
  | 'outcome'
  | 'access_conflict'
>;

interface ManagementApiErrorOptions {
  validationIssues?: readonly ManagementValidationIssue[];
  code: ManagementApiFailureCode;
  message: string;
  requestId: string | null;
  retryAfterMilliseconds: number | null;
  status: number | null;
}

/** Safe, normalized failure exposed by the management API boundary. */
export class ManagementApiError extends Error {
  readonly validationIssues: readonly ManagementValidationIssue[];
  readonly code: ManagementApiFailureCode;
  readonly requestId: string | null;
  readonly retryAfterMilliseconds: number | null;
  readonly status: number | null;

  constructor(options: ManagementApiErrorOptions) {
    super(options.message);
    this.name = 'ManagementApiError';
    this.validationIssues = options.validationIssues ?? [];
    this.code = options.code;
    this.requestId = options.requestId;
    this.retryAfterMilliseconds = options.retryAfterMilliseconds;
    this.status = options.status;
  }
}

/** Retains closed failure/retry metadata while dropping remote text, identities and diagnostics. */
export function redactManagementError(error: unknown, message: string): ManagementApiError {
  return new ManagementApiError({
    code: error instanceof ManagementApiError ? error.code : 'transport_failure',
    status: error instanceof ManagementApiError ? error.status : null,
    retryAfterMilliseconds:
      error instanceof ManagementApiError ? error.retryAfterMilliseconds : null,
    requestId: null,
    message,
  });
}

/** Returns the validated correlation identity attached to a management response. */
export function requestIdFromResponse(response: Response): string | null {
  return boundedVisibleAscii(response.headers.get('x-request-id'), MAX_REQUEST_ID_LENGTH);
}

/** Builds the required replay header for an idempotent management mutation. */
export function idempotencyHeaders(idempotencyKey: string): IdempotencyRequestHeaders {
  if (boundedVisibleAscii(idempotencyKey, MAX_IDEMPOTENCY_KEY_LENGTH) === null) {
    throw new TypeError('Invalid idempotency key');
  }
  return Object.freeze({ 'Idempotency-Key': idempotencyKey });
}

/** Builds replay and strong optimistic-concurrency headers for a versioned mutation. */
export function versionedMutationHeaders(
  idempotencyKey: string,
  version: number,
): Readonly<{ 'Idempotency-Key': string; 'If-Match': string }> {
  return Object.freeze({
    ...idempotencyHeaders(idempotencyKey),
    ...versionPreconditionHeader(version),
  });
}

/** Builds the same strong precondition for validation and mutation requests. */
export function versionPreconditionHeader(version: number): Readonly<{ 'If-Match': string }> {
  if (!Number.isSafeInteger(version) || version <= 0) {
    throw new TypeError('Invalid resource version');
  }
  return { 'If-Match': `"${version}"` };
}

/** Creates the one OpenAPI-typed transport used by console feature code. */
export function createManagementApiClient(fetchImplementation: ManagementFetch = globalThis.fetch) {
  const client = createClient<paths>({
    baseUrl: '',
    credentials: 'omit',
    fetch: fetchImplementation,
    Request: relativeManagementRequest(),
  });
  client.use(managementBoundaryMiddleware);
  return client;
}

const managementBoundaryMiddleware: Middleware = {
  onRequest({ options, request, schemaPath }) {
    const url = new URL(request.url);
    if (
      options.baseUrl !== '' ||
      !isRelativeManagementPath(schemaPath) ||
      url.origin !== managementOrigin() ||
      !url.pathname.startsWith(MANAGEMENT_API_PREFIX)
    ) {
      throw new TypeError('Management API requests must use relative /api/v1 paths');
    }
    if (request.credentials !== 'omit') {
      throw new TypeError("Management API requests must use credentials: 'omit'");
    }
  },
  async onResponse({ response }) {
    if (!response.ok) {
      throw await normalizeErrorResponse(response);
    }
  },
  onError({ error }) {
    if (error instanceof ManagementApiError) {
      return error;
    }
    return new ManagementApiError({
      code: 'transport_failure',
      message: 'The management API could not be reached.',
      requestId: null,
      retryAfterMilliseconds: null,
      status: null,
    });
  },
};

export const managementApi = createManagementApiClient();

/** Rejects an OpenAPI success response that omitted its required body. */
export function requireManagementResponse<T>(data: T | undefined): T {
  if (data === undefined) {
    throw new ManagementApiError({
      code: 'invalid_response',
      message: 'The management API returned an invalid success response.',
      requestId: null,
      retryAfterMilliseconds: null,
      status: null,
    });
  }
  return data;
}

function relativeManagementRequest(): typeof Request {
  const NativeRequest = globalThis.Request;

  return class RelativeManagementRequest extends NativeRequest {
    constructor(input: RequestInfo | URL, init?: RequestInit) {
      if (typeof input !== 'string' || !isRelativeManagementPath(input)) {
        throw new TypeError('Management API requests must use relative /api/v1 paths');
      }
      if (init?.credentials !== undefined && init.credentials !== 'omit') {
        throw new TypeError("Management API requests must use credentials: 'omit'");
      }
      super(new URL(input, managementOrigin()), { ...init, credentials: 'omit' });
    }
  };
}

function managementOrigin(): string {
  if (typeof globalThis.location === 'undefined' || globalThis.location.origin === 'null') {
    throw new TypeError('Management API requests require a same-origin browser location');
  }
  return globalThis.location.origin;
}

function isRelativeManagementPath(value: string): boolean {
  return value.startsWith(MANAGEMENT_API_PREFIX);
}

async function normalizeErrorResponse(response: Response): Promise<ManagementApiError> {
  const headerRequestId = requestIdFromResponse(response);
  let body: unknown;
  try {
    body = await response.clone().json();
  } catch {
    return invalidResponse(response.status, headerRequestId);
  }

  if (!isManagementErrorBody(body)) {
    return invalidResponse(response.status, headerRequestId);
  }
  if (headerRequestId !== null && headerRequestId !== body.request_id) {
    return invalidResponse(response.status, headerRequestId);
  }

  return new ManagementApiError({
    validationIssues: publicValidationIssues('diagnostics' in body ? body.diagnostics : null),
    code: body.code,
    message: body.message,
    requestId: body.request_id,
    retryAfterMilliseconds:
      body.code === 'rate_limited'
        ? retryAfterMilliseconds(response.headers.get('retry-after'))
        : null,
    status: response.status,
  });
}

function publicValidationIssues(value: unknown): readonly ManagementValidationIssue[] {
  if (
    value === null ||
    typeof value !== 'object' ||
    !('errors' in value) ||
    !Array.isArray(value.errors)
  )
    return [];
  return value.errors.slice(0, 64).flatMap((issue: unknown) => {
    if (
      issue === null ||
      typeof issue !== 'object' ||
      !('field' in issue) ||
      typeof issue.field !== 'string' ||
      !/^\/[a-zA-Z0-9_.~/-]{0,512}$/u.test(issue.field) ||
      !('code' in issue)
    )
      return [];
    const code = (
      [
        'invalid_contract',
        'unavailable_reference',
        'unmapped_legacy_policy',
        'launch_policy_denied',
        'permission_exceeds_ceiling',
        'access_profile_conflict',
        'budget_exceeds_ceiling',
        'concurrency_exceeds_ceiling',
        'configuration_size_exceeds_ceiling',
        'flow_size_exceeds_ceiling',
        'ambiguous_issue_presentation_slot',
        'verification_retention_unavailable',
        'execution_contract_unavailable',
        'retained_execution_unavailable',
        'issue_snapshot_missing_value',
        'issue_snapshot_incompatible_value',
        'issue_snapshot_semantic_binding_changed',
        'issue_snapshot_inapplicable',
        'issue_snapshot_evidence_unavailable',
        'issue_snapshot_policy_ineligible',
        'issue_snapshot_encoding_limit_exceeded',
        'issue_snapshot_material_limit_exceeded',
        'issue_snapshot_material_unavailable',
      ] as const
    ).find((code) => code === issue.code);
    if (!code) return [];
    const executionBlocker =
      issue.code === 'access_profile_conflict' ||
      issue.code === 'execution_contract_unavailable' ||
      issue.code === 'retained_execution_unavailable';
    const definition =
      executionBlocker && 'definition' in issue
        ? publicFlowDefinitionReference(issue.definition)
        : undefined;
    const ceiling =
      'ceiling' in issue
        ? (
            [
              'flow_definition',
              'flow_admission',
              'configuration',
              'configuration_wip',
              'configuration_document',
              'flow_document',
              'installation',
              'installed_runtime_policy',
              'project_policy',
            ] as const
          ).find((value) => value === issue.ceiling)
        : undefined;
    const resource =
      'resource' in issue
        ? (
            [
              'attempts',
              'elapsed_time',
              'tokens',
              'cost',
              'output_bytes',
              'active_nodes',
              'document_bytes',
            ] as const
          ).find((value) => value === issue.resource)
        : undefined;
    const accessConflict =
      issue.code === 'access_profile_conflict' && 'access_conflict' in issue
        ? publicAccessConflict(issue.access_conflict)
        : undefined;
    return [
      {
        field: issue.field,
        code,
        ...(accessConflict ? { access_conflict: accessConflict } : {}),
        ...(definition ? { definition } : {}),
        ...(issue.code === 'ambiguous_issue_presentation_slot' &&
        'issue_slot' in issue &&
        typeof issue.issue_slot === 'string' &&
        /^[a-z0-9][a-z0-9_.-]{0,293}$/u.test(issue.issue_slot)
          ? { issue_slot: issue.issue_slot }
          : {}),
        ...((issue.code === 'ambiguous_issue_presentation_slot' || executionBlocker) &&
        'node' in issue &&
        typeof issue.node === 'string' &&
        /^[a-z0-9][a-z0-9_.-]{0,127}$/u.test(issue.node)
          ? { node: issue.node }
          : {}),
        ...(issue.code === 'ambiguous_issue_presentation_slot' &&
        'outcome' in issue &&
        typeof issue.outcome === 'string' &&
        /^[a-z0-9][a-z0-9_.-]{0,127}$/u.test(issue.outcome)
          ? { outcome: issue.outcome }
          : {}),
        ...(ceiling ? { ceiling } : {}),
        ...(resource ? { resource } : {}),
        ...('requested' in issue &&
        typeof issue.requested === 'number' &&
        Number.isSafeInteger(issue.requested) &&
        issue.requested >= 0
          ? { requested: issue.requested }
          : {}),
        ...('maximum' in issue &&
        typeof issue.maximum === 'number' &&
        Number.isSafeInteger(issue.maximum) &&
        issue.maximum >= 0
          ? { maximum: issue.maximum }
          : {}),
      },
    ];
  });
}

/** Copy only named public policy/dependency metadata; never forward arbitrary nested properties. */
function publicAccessConflict(
  value: unknown,
): FactoryValidationIssue['access_conflict'] | undefined {
  if (
    !value ||
    typeof value !== 'object' ||
    !('profile' in value) ||
    !('name' in value) ||
    !('category' in value) ||
    !('required' in value)
  )
    return undefined;
  const profile = publicFlowDefinitionReference(value.profile);
  const owner = value.profile;
  const name = boundedText(value.name, MAX_ERROR_MESSAGE_LENGTH);
  const required = value.required;
  if (
    !profile ||
    !name ||
    !owner ||
    typeof owner !== 'object' ||
    !('project_id' in owner) ||
    typeof owner.project_id !== 'string' ||
    !/^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/u.test(owner.project_id) ||
    (value.category !== 'plugins' &&
      value.category !== 'executables' &&
      value.category !== 'commands') ||
    !required ||
    typeof required !== 'object' ||
    !('identity' in required) ||
    !('version' in required) ||
    !('digest' in required)
  )
    return undefined;
  const identity = boundedVisibleAscii(required.identity, 128);
  const version = boundedVisibleAscii(required.version, 128);
  if (
    !identity ||
    !version ||
    typeof required.digest !== 'string' ||
    !/^[0-9a-f]{64}$/u.test(required.digest)
  )
    return undefined;
  return {
    profile: { ...profile, project_id: owner.project_id },
    name,
    category: value.category,
    required: { identity, version, digest: required.digest },
  };
}

function invalidResponse(status: number, requestId: string | null): ManagementApiError {
  return new ManagementApiError({
    code: 'invalid_response',
    message: 'The management API returned an invalid error response.',
    requestId,
    retryAfterMilliseconds: null,
    status,
  });
}

function isManagementErrorBody(
  value: unknown,
): value is { code: ManagementErrorCode; message: string; request_id: string } {
  if (typeof value !== 'object' || value === null) {
    return false;
  }
  if (!('code' in value) || !('message' in value) || !('request_id' in value)) {
    return false;
  }
  return (
    isManagementErrorCode(value.code) &&
    boundedText(value.message, MAX_ERROR_MESSAGE_LENGTH) !== null &&
    boundedVisibleAscii(value.request_id, MAX_REQUEST_ID_LENGTH) !== null
  );
}

function isManagementErrorCode(value: unknown): value is ManagementErrorCode {
  return typeof value === 'string' && Object.hasOwn(MANAGEMENT_ERROR_CODES, value);
}

function retryAfterMilliseconds(value: string | null): number | null {
  if (value === null || !/^[1-9][0-9]*$/.test(value)) {
    return null;
  }
  const seconds = Number(value);
  return (
    Math.min(
      Number.isSafeInteger(seconds) ? seconds : MAX_AUTOMATIC_RETRY_AFTER_SECONDS,
      MAX_AUTOMATIC_RETRY_AFTER_SECONDS,
    ) * 1_000
  );
}

function boundedText(value: unknown, maximumLength: number): string | null {
  return typeof value === 'string' &&
    value.length > 0 &&
    value.length <= maximumLength &&
    value.trim() === value &&
    !hasControlCharacters(value)
    ? value
    : null;
}

function boundedVisibleAscii(value: unknown, maximumLength: number): string | null {
  if (typeof value !== 'string') {
    return null;
  }
  return boundedText(value, maximumLength) !== null && /^[\x20-\x7e]+$/.test(value) ? value : null;
}

function hasControlCharacters(value: string): boolean {
  return [...value].some((character) => {
    const codePoint = character.codePointAt(0);
    return (
      codePoint !== undefined && (codePoint <= 0x1f || (codePoint >= 0x7f && codePoint <= 0x9f))
    );
  });
}

/** Keeps only the public immutable location of a bounded execution blocker. */
function publicFlowDefinitionReference(
  value: unknown,
): FactoryValidationIssue['definition'] | undefined {
  if (
    value === null ||
    typeof value !== 'object' ||
    !('id' in value) ||
    !('version' in value) ||
    !('digest' in value) ||
    typeof value.id !== 'string' ||
    !/^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/u.test(value.id) ||
    typeof value.version !== 'number' ||
    !Number.isSafeInteger(value.version) ||
    value.version < 1 ||
    typeof value.digest !== 'string' ||
    !/^[0-9a-f]{64}$/u.test(value.digest)
  )
    return undefined;
  return { id: value.id, version: value.version, digest: value.digest };
}
